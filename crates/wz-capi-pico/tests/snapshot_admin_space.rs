// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The resource snapshot a program has taken is a document of its admin space, asked by a peer
//! (the sampled snapshot of the observation plane).
//!
//! One test, in a process of its own, because the sampler is the process's and a snapshot taken
//! here would show in any admin space of the same process. The listener starts its admin space; a
//! dialling session asks `@/<listener zid>/pico/**` before the program has taken a snapshot and
//! then for `zext/@/<listener zid>/snapshot` after. Before, the other documents answer and this
//! one does not: the negative arm beside a positive one on the same pair of sessions. Each get is
//! read once it has ended, so an absent reply is the get's whole answer and not an impatience.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "resource-snapshot",
    feature = "admin-space",
    feature = "peer",
    feature = "query",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use wz_test_panics as _;

#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use wz_capi_pico::admin_space::zp_start_admin_space;
use wz_capi_pico::snapshot::{
    zext_resource_reading_t, zext_snapshot_poll, zext_snapshot_set_source, ZEXT_SNAPSHOT_HAS_CPU,
    ZEXT_SNAPSHOT_HAS_HEAP, ZEXT_SNAPSHOT_HAS_TASKS,
};
use wz_capi_pico::zid::{z_id_to_string, z_info_zid};
use wz_capi_pico::{
    z_bytes_to_string, z_closure_reply, z_closure_reply_move, z_config_default,
    z_encoding_to_string, z_get, z_get_options_default, z_get_options_t, z_keyexpr_as_view_string,
    z_loaned_reply_t, z_loaned_string_t, z_owned_config_t, z_owned_session_t, z_owned_string_t,
    z_reply_is_ok, z_reply_ok, z_sample_encoding, z_sample_keyexpr, z_sample_payload,
    z_session_loan, z_session_loan_mut, z_string_data, z_string_drop, z_string_len, z_string_loan,
    z_string_move, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    z_view_string_loan, z_view_string_t, Z_OK,
};

use streams::Streams;
use world::World;

/// World time past a declaration by which the other session holds it: a few turns.
const DECLARED_MS: u64 = 100;

/// One reply as the C side read it: key, payload, encoding.
type Reply = (String, String, String);

/// What the reply callback saw. Failures inside the callback are recorded, not asserted: a panic
/// there is caught at the ABI boundary and would read as "no reply arrived".
#[derive(Default)]
struct Probe {
    replies: Mutex<Vec<Reply>>,
    errors: Mutex<Vec<String>>,
    /// The gets that have ended: each one's reply closure is dropped once it has its last reply.
    ended: AtomicUsize,
}

unsafe fn text(string: *const z_loaned_string_t) -> String {
    let data = z_string_data(string);
    if data.is_null() {
        return String::new();
    }
    let bytes = std::slice::from_raw_parts(data.cast::<u8>(), z_string_len(string));
    String::from_utf8_lossy(bytes).into_owned()
}

unsafe fn take_text(owned: &mut z_owned_string_t) -> String {
    let read = text(z_string_loan(owned));
    z_string_drop(z_string_move(owned));
    read
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
    let probe = &*(ctx as *const Probe);
    let fail = |msg: &str| probe.errors.lock().unwrap().push(msg.to_owned());
    if !z_reply_is_ok(reply) {
        fail("an admin space reply was not a data reply");
        return;
    }
    let sample = z_reply_ok(reply);
    let mut view: z_view_string_t = std::mem::zeroed();
    if z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view) != Z_OK {
        fail("z_keyexpr_as_view_string failed on the reply key");
        return;
    }
    let key = text(z_view_string_loan(&view));
    let mut payload: z_owned_string_t = std::mem::zeroed();
    if z_bytes_to_string(z_sample_payload(sample), &mut payload) != Z_OK {
        fail("z_bytes_to_string failed on the reply payload");
        return;
    }
    let payload = take_text(&mut payload);
    let mut encoding: z_owned_string_t = std::mem::zeroed();
    if z_encoding_to_string(z_sample_encoding(sample), &mut encoding) != Z_OK {
        fail("z_encoding_to_string failed on the reply encoding");
        return;
    }
    let encoding = take_text(&mut encoding);
    probe.replies.lock().unwrap().push((key, payload, encoding));
}

/// The reply closure's drop: the get it was given to has ended.
unsafe extern "C" fn on_ended(ctx: *mut c_void) {
    let probe = &*(ctx as *const Probe);
    probe.ended.fetch_add(1, Ordering::SeqCst);
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

unsafe fn zid_of(session: &z_owned_session_t) -> String {
    let id = z_info_zid(z_session_loan(session));
    let mut owned: z_owned_string_t = std::mem::zeroed();
    assert_eq!(z_id_to_string(&id, &mut owned), Z_OK);
    take_text(&mut owned)
}

/// Issue one `z_get` on `keyexpr` from `session`, its replies read into `probe`.
unsafe fn get_once(session: &z_owned_session_t, keyexpr: &CStr, probe: &Probe) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, keyexpr.as_ptr()), Z_OK);
    let mut closure = std::mem::zeroed();
    let ctx = probe as *const Probe as *mut c_void;
    assert_eq!(
        z_closure_reply(&mut closure, Some(on_reply), Some(on_ended), ctx),
        Z_OK
    );
    let mut options: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut options);
    assert_eq!(
        z_get(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
            z_closure_reply_move(&mut closure),
            &mut options,
        ),
        Z_OK
    );
}

/// Ask `keyexpr` once and turn the world until the get has ended: every reply it was answered
/// with, which the probe kept.
unsafe fn ask(
    world: &World,
    session: &z_owned_session_t,
    keyexpr: &CStr,
    probe: &Probe,
) -> Vec<Reply> {
    probe.replies.lock().unwrap().clear();
    let before = probe.ended.load(Ordering::SeqCst);
    get_once(session, keyexpr, probe);
    world.until(&format!("the get on {keyexpr:?} to end"), || {
        probe.ended.load(Ordering::SeqCst) > before
    });
    let replies = probe.replies.lock().unwrap().clone();
    replies
}

unsafe extern "C" fn platform(out: *mut zext_resource_reading_t, _context: *mut c_void) -> i8 {
    // A source writes no byte past the size the library hands it; one too short to hold the
    // readings answers nothing.
    if (*out).struct_size < std::mem::size_of::<zext_resource_reading_t>() {
        return -1;
    }
    *out = zext_resource_reading_t {
        available: ZEXT_SNAPSHOT_HAS_CPU | ZEXT_SNAPSHOT_HAS_HEAP | ZEXT_SNAPSHOT_HAS_TASKS,
        cpu_permille: 420,
        tasks: 7,
        heap_in_use: 10_000,
        heap_high_water: 12_000,
        ..Default::default()
    };
    0
}

#[test]
fn a_peer_reads_the_snapshot_once_the_program_has_taken_one() {
    let world = World::new();
    let streams = Streams::new();
    let probe = Probe::default();

    // SAFETY: fresh configs and sessions, each closed before the function returns; the probe
    // outlives every get, each of which has ended before it is read.
    unsafe {
        let mut listener = streams.open_listening(&world, &mut config());
        let dialer = streams.open_dialling(&world, &mut config());
        world.until("the dialer's link to come up", || {
            world.faces_up(&dialer) > 0
        });
        let listener_zid = zid_of(&listener);
        let everything = CString::new(format!("@/{listener_zid}/pico/**")).unwrap();
        let root = format!("@/{listener_zid}/pico");
        // Under the extension root, as the hosted admin space serves its own, and not inside pico's
        // tree at `@/<zid>/pico`.
        let key = wz_session_core::wz_root::snapshot_key(&listener_zid);
        let after_key = CString::new(key.clone()).unwrap();
        assert_eq!(
            zp_start_admin_space(z_session_loan_mut(&mut *listener)),
            Z_OK
        );
        world.for_ms(DECLARED_MS);

        // Before a snapshot: the admin space answers with pico's documents, and the snapshot's key
        // answers nothing, since nobody took one.
        let before = ask(&world, &dialer, &everything, &probe);
        assert!(
            before.iter().any(|(reply_key, _, _)| *reply_key == root),
            "no reply on `{root}` arrived; replies seen: {before:?}"
        );
        let unasked = ask(&world, &dialer, &after_key, &probe);
        assert!(
            unasked.is_empty(),
            "a snapshot nobody took is not a document: {unasked:?}"
        );

        // After: the document is the snapshot, as JSON, with what the source answered.
        assert_eq!(
            zext_snapshot_set_source(Some(platform), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut taken = false;
        assert_eq!(
            zext_snapshot_poll(z_session_loan(&*listener), &mut taken),
            Z_OK
        );
        assert!(taken, "the first poll takes one");
        let replies = ask(&world, &dialer, &after_key, &probe);
        assert!(probe.errors.lock().unwrap().is_empty());
        let (_, document, encoding) = replies
            .iter()
            .find(|(reply_key, _, _)| *reply_key == key)
            .unwrap_or_else(|| panic!("no reply on `{key}` arrived; replies seen: {replies:?}"));
        assert_eq!(encoding, "application/json");
        for part in [
            "\"version\":1",
            "\"sequence\":0",
            "\"cpu_permille\":420",
            "\"tasks\":7",
            "\"heap\":{\"in_use\":10000,\"high_water\":12000}",
            "\"resource-snapshot\"",
            "\"messages\":",
            "\"intervals\":[",
        ] {
            assert!(document.contains(part), "`{part}` is not in {document}");
        }

        // The property the extension root exists for: a query for pico's own documents, asked now
        // that a snapshot exists, still meets exactly the documents pico has and not this one.
        let pico_documents = ask(&world, &dialer, &everything, &probe);
        assert!(
            pico_documents
                .iter()
                .any(|(reply_key, _, _)| *reply_key == root),
            "no reply on `{root}` arrived; replies seen: {pico_documents:?}"
        );
        assert!(
            pico_documents
                .iter()
                .all(|(reply_key, _, _)| reply_key.starts_with(&format!("@/{listener_zid}/pico"))),
            "pico's tree holds only pico's documents: {pico_documents:?}"
        );

        world.close(dialer);
        world.close(listener);
    }
}
