// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! R311y561 — a `z_source_info_t` set on `z_put_options_t` reaches the wire and
//! surfaces on a real peer's sample, measured between two sessions.
//!
//! ## Why this leg exists
//!
//! R311y559 gave the pico ABI a `z_source_info_t` and the `z_source_info_new` /
//! `z_source_info_id` / `z_source_info_sn` family, and closed the symbol census.
//! What it did NOT do is READ the field: every put/delete fold on this ABI
//! dropped `options->source_info`, with a stated reason — no exported
//! constructor existed, so no C program could build one to pass, and wiring an
//! unbuildable field would have been untestable surface.
//!
//! `z_source_info_new` shipped in that same round. The reason expired with it,
//! and the field stayed unread anyway. That is the class this workspace keeps
//! paying for: a residual is a claim with a date on it, and the date had passed.
//!
//! ## What is measured, and what a green result would mean without the arms
//!
//! ARM 1 sets a source identity a wz session would never mint for itself — zid
//! `0xA1 0xA2 ..`, eid `0x5150`, sn `9001` — and asserts the peer reads back
//! exactly those. Distinctive values are load-bearing: any identity the runtime
//! could plausibly have produced on its own would leave "it arrived" and "we
//! sent it" indistinguishable.
//!
//! ARM 2 is the NEGATIVE arm, and it is what makes ARM 1 a claim about the
//! option rather than about the transport. The same publisher, the same
//! subscriber, one more put with `source_info = NULL` — the sample still
//! arrives, and carries NO source identity. Without it, a build that stamped
//! some source_info on every put unconditionally would pass ARM 1 for the wrong
//! reason.
//!
//! ARM 3 pins pico's own null-value contract: `_z_source_info_null` is all-zero
//! and `_z_source_info_check` rejects it on the zero zid, so an all-zero struct
//! passed by pointer must behave as absent rather than as "a publisher whose
//! zid is 0".
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "unstable-api",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use wz_capi_pico::entity::z_entity_global_id_t;
use wz_capi_pico::zid::z_id_t;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_config_default, z_declare_subscriber,
    z_entity_global_id_new, z_loaned_sample_t, z_owned_config_t, z_owned_session_t,
    z_owned_subscriber_t, z_put, z_put_options_default, z_put_options_t, z_sample_source_info,
    z_session_loan, z_source_info_id, z_source_info_new, z_source_info_sn, z_source_info_t,
    z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// One delivered sample's source identity, or `None` when the sample carried
/// none. Recorded per delivery so the negative arm is a distinct observation
/// rather than the absence of one.
type Seen = Option<([u8; 16], u32, u32)>;

struct Ctx {
    seen: Arc<Mutex<Vec<Seen>>>,
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const Ctx);
    let info = z_sample_source_info(sample);
    let entry = if info.is_null() {
        None
    } else {
        let gid = z_source_info_id(info);
        Some((gid.zid.id, gid.eid, z_source_info_sn(info)))
    };
    ctx.seen.lock().unwrap().push(entry);
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// A session of `world` over `streams` that dials the listener, its link up: a put from a
/// session with no link up is refused.
#[cfg(feature = "link-tcp")]
unsafe fn dial(world: &World, streams: &std::sync::Arc<Streams>) -> Node {
    let dialer = streams.open_dialling(world, &mut config());
    world.until("the dialer's link to come up", || {
        world.faces_up(&dialer) > 0
    });
    dialer
}

/// The program's time in which the calibration's puts still on their way land, so none of
/// them is read as an answer to what follows.
const SETTLE_MS: u64 = 100;

/// One `z_put` on `keyexpr` carrying `source_info` (NULL = the option unset).
unsafe fn put_with_source_info(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    source_info: *mut z_source_info_t,
) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, keyexpr.as_ptr()), Z_OK);
    let mut payload = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_str(&mut payload, c"source-info-probe".as_ptr()),
        Z_OK
    );
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.source_info = source_info;
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut payload),
            &options,
        ),
        Z_OK
    );
}

/// Build the `z_source_info_t` a C program would, through the exported
/// constructors rather than by struct literal — the ABI path is what is under
/// test, not the Rust type.
unsafe fn source_info(zid_bytes: [u8; 16], eid: u32, sn: u32) -> z_source_info_t {
    let zid = z_id_t { id: zid_bytes };
    let mut gid: z_entity_global_id_t = std::mem::zeroed();
    assert_eq!(z_entity_global_id_new(&mut gid, &zid, eid), Z_OK);
    z_source_info_new(&gid, sn)
}

#[test]
#[cfg(feature = "link-tcp")]
fn put_options_source_info_crosses_the_wire_and_null_leaves_it_absent() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    // A zid no wz session would mint for itself, so "it arrived" and "we sent
    // it" cannot be confused.
    let mut probe_zid = [0u8; 16];
    for (i, b) in probe_zid.iter_mut().enumerate() {
        *b = 0xA1 + i as u8;
    }
    const PROBE_EID: u32 = 0x5150;
    const PROBE_SN: u32 = 9001;

    unsafe {
        let listener = streams.open_listening(&world, &mut config());

        let seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
        let ctx = Box::into_raw(Box::new(Ctx { seen: seen.clone() })) as *mut c_void;
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), None, ctx),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, c"demo/si".as_ptr()), Z_OK);
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*listener),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let dialer = dial(&world, &streams);

        // ARM 1 — the option is SET. Put again every 20 ms of the program's time until the
        // declaration has reached the dialer.
        let mut si = source_info(probe_zid, PROBE_EID, PROBE_SN);
        world.every_until(
            "CALIBRATION: a sample crosses the wire, or nothing below measures the source_info \
             option",
            20,
            || put_with_source_info(&dialer, c"demo/si", &mut si),
            || !seen.lock().unwrap().is_empty(),
        );
        world.for_ms(SETTLE_MS);
        let first = seen.lock().unwrap().first().copied().expect(
            "CALIBRATION FAILED: no sample crossed the wire at all, so \
                     nothing below measures the source_info option",
        );
        assert_eq!(
            first,
            Some((probe_zid, PROBE_EID, PROBE_SN)),
            "z_put_options_t::source_info must reach the peer intact — zid all \
             16 bytes, eid and sn. R311y559 dropped this field on every pico \
             put/delete fold"
        );

        // ARM 2 — the NEGATIVE arm. The option UNSET on the same publisher and
        // subscriber: the sample still arrives, carrying no source identity.
        // Without this, a build stamping some source_info on every put would
        // pass ARM 1 for the wrong reason.
        // The subscription has reached the dialer, so one put is delivered.
        let before = seen.lock().unwrap().len();
        put_with_source_info(&dialer, c"demo/si", std::ptr::null_mut());
        world.until("the sample put with no source_info", || {
            seen.lock().unwrap().len() > before
        });
        let null_seen = seen.lock().unwrap().get(before).copied();
        assert_eq!(
            null_seen,
            Some(None),
            "with source_info NULL the sample must still arrive and carry NO \
             source identity — the delivery proves the arm ran, the None proves \
             the identity in ARM 1 came from the option"
        );

        // ARM 3 — pico's own null value. `_z_source_info_null` is all-zero and
        // `_z_source_info_check` rejects it on the zero zid, so an all-zero
        // struct passed BY POINTER must read as absent, not as a publisher
        // whose zid is 0.
        let before = seen.lock().unwrap().len();
        let mut zero_si = source_info([0u8; 16], 0, 0);
        put_with_source_info(&dialer, c"demo/si", &mut zero_si);
        world.until("the sample put with an all-zero source_info", || {
            seen.lock().unwrap().len() > before
        });
        let zero_seen = seen.lock().unwrap().get(before).copied();
        assert_eq!(
            zero_seen,
            Some(None),
            "an all-zero z_source_info_t is pico's NULL value and must read as \
             absent (_z_source_info_check is a zero-zid test), not as a source \
             identity of zid 0"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        world.close(dialer);
        world.close(listener);
        drop(Box::from_raw(ctx as *mut Ctx));
    }
}

/// The OTHER THREE folds — `z_delete`, `z_publisher_put`, `z_publisher_delete`.
///
/// Four separate functions read `options->source_info` on this ABI, each with
/// its own options struct, and the round that wired them wired all four at once.
/// A test that drove only `z_put` would leave three of them proven by the shape
/// of the diff rather than by measurement — which is the same "both halves were
/// built and no slot joined them" failure this workspace has hit before. So each
/// entry point carries its OWN distinctive sn, and the assertion is on the SET
/// of `(sn, kind)` pairs the peer saw: a fold that dropped the field contributes
/// a `None` and the set no longer matches, and a fold wired to the wrong
/// entry point shows up as a duplicated or missing sn rather than as a pass.
#[test]
#[cfg(feature = "link-tcp")]
fn source_info_reaches_the_wire_from_delete_and_both_publisher_paths() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    let mut probe_zid = [0u8; 16];
    for (i, b) in probe_zid.iter_mut().enumerate() {
        *b = 0xC0 + i as u8;
    }
    // One sn per entry point, so each fold is individually identifiable.
    const SN_SESSION_DELETE: u32 = 7001;
    const SN_PUBLISHER_PUT: u32 = 7002;
    const SN_PUBLISHER_DELETE: u32 = 7003;

    unsafe {
        let listener = streams.open_listening(&world, &mut config());

        let seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
        let ctx = Box::into_raw(Box::new(Ctx { seen: seen.clone() })) as *mut c_void;
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), None, ctx),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, c"demo/si2".as_ptr()), Z_OK);
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*listener),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let dialer = dial(&world, &streams);

        // Wait for the remote declaration to land before the measured puts, so
        // the retry loop does not pollute the observed set with duplicates.
        let mut warmup = source_info(probe_zid, 1, 1);
        world.every_until(
            "CALIBRATION: a sample crosses the wire during warm-up",
            20,
            || put_with_source_info(&dialer, c"demo/si2", &mut warmup),
            || !seen.lock().unwrap().is_empty(),
        );
        world.for_ms(SETTLE_MS);
        seen.lock().unwrap().clear();

        // --- z_delete (z_delete_options_t) ---
        let mut si_del = source_info(probe_zid, 11, SN_SESSION_DELETE);
        let mut del_ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut del_ke, c"demo/si2".as_ptr()),
            Z_OK
        );
        let mut del_opts: wz_capi_pico::z_delete_options_t = std::mem::zeroed();
        wz_capi_pico::z_delete_options_default(&mut del_opts);
        del_opts.source_info = &mut si_del;
        assert_eq!(
            wz_capi_pico::z_delete(
                z_session_loan(&*dialer),
                z_view_keyexpr_loan(&del_ke),
                &del_opts,
            ),
            Z_OK
        );

        // --- z_publisher_put / z_publisher_delete ---
        let mut publisher: wz_capi_pico::z_owned_publisher_t = std::mem::zeroed();
        let mut pub_ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut pub_ke, c"demo/si2".as_ptr()),
            Z_OK
        );
        assert_eq!(
            wz_capi_pico::z_declare_publisher(
                z_session_loan(&*dialer),
                &mut publisher,
                z_view_keyexpr_loan(&pub_ke),
                std::ptr::null(),
            ),
            Z_OK
        );

        let mut si_pput = source_info(probe_zid, 12, SN_PUBLISHER_PUT);
        let mut payload = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_str(&mut payload, c"publisher-put".as_ptr()),
            Z_OK
        );
        let mut pput_opts: wz_capi_pico::z_publisher_put_options_t = std::mem::zeroed();
        wz_capi_pico::z_publisher_put_options_default(&mut pput_opts);
        pput_opts.source_info = &mut si_pput;
        assert_eq!(
            wz_capi_pico::z_publisher_put(
                wz_capi_pico::z_publisher_loan(&publisher),
                z_bytes_move(&mut payload),
                &pput_opts,
            ),
            Z_OK
        );

        let mut si_pdel = source_info(probe_zid, 13, SN_PUBLISHER_DELETE);
        let mut pdel_opts: wz_capi_pico::z_publisher_delete_options_t = std::mem::zeroed();
        wz_capi_pico::z_publisher_delete_options_default(&mut pdel_opts);
        pdel_opts.source_info = &mut si_pdel;
        assert_eq!(
            wz_capi_pico::z_publisher_delete(
                wz_capi_pico::z_publisher_loan(&publisher),
                &pdel_opts,
            ),
            Z_OK
        );

        world.until("the three samples", || seen.lock().unwrap().len() >= 3);
        let mut got: Vec<Option<u32>> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|e| e.map(|(_, _, sn)| sn))
            .collect();
        got.sort();
        assert_eq!(
            got,
            vec![
                Some(SN_SESSION_DELETE),
                Some(SN_PUBLISHER_PUT),
                Some(SN_PUBLISHER_DELETE),
            ],
            "each of z_delete / z_publisher_put / z_publisher_delete must carry \
             its own source_info to the peer; a fold that still drops the field \
             contributes a None here"
        );

        wz_capi_pico::z_undeclare_publisher(wz_capi_pico::z_publisher_move(&mut publisher));
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        world.close(dialer);
        world.close(listener);
        drop(Box::from_raw(ctx as *mut Ctx));
    }
}
