// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The QUERYABLE (responder) half of the pico ABI, answered over the wire.
//!
//! Drives the exported `z_declare_queryable` / `z_query_reply` C ABI against a
//! second session that asks with `z_get`: the listener declares the queryable, the
//! dialer issues a wire `Request(Query)`, and the test asserts the reply the
//! queryable's callback produced comes back to the dialer's reply closure
//! (`Request(Query)` -> C handler -> `Response(Reply)`).
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_query, z_closure_query_move, z_closure_reply,
    z_closure_reply_move, z_config_default, z_declare_queryable, z_get, z_loaned_query_t,
    z_loaned_reply_t, z_owned_closure_query_t, z_owned_config_t, z_owned_queryable_t,
    z_query_keyexpr, z_query_reply, z_queryable_move, z_queryable_options_default,
    z_queryable_options_t, z_reply_is_ok, z_reply_ok, z_sample_payload, z_session_loan,
    z_undeclare_queryable, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
};

use crate::streams::Streams;
use crate::world::World;

const KEYEXPR: &str = "demo/q";
const ANSWER: &str = "answer-from-c-queryable";

/// World time past a declaration by which the other session holds it: a few turns.
const DECLARED_MS: u64 = 100;

/// Queryable options as a C program fills them: defaulted, then `complete` set.
/// The default writes the fields only some builds have (`allowed_origin`).
unsafe fn queryable_options(complete: bool) -> z_queryable_options_t {
    let mut opts: z_queryable_options_t = std::mem::zeroed();
    z_queryable_options_default(&mut opts);
    opts.complete = complete;
    opts
}

/// Context the C query callback writes into / replies from.
struct QCtx {
    seen: Arc<Mutex<Vec<String>>>,
}

/// The C queryable callback: read the query's keyexpr the pico way and reply.
/// Runs in the listener's step.
unsafe extern "C" fn on_query(query: *const z_loaned_query_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const QCtx);

    let ke = z_query_keyexpr(query);
    assert!(!ke.is_null(), "z_query_keyexpr must borrow the query's key");
    ctx.seen.lock().unwrap().push(ANSWER.to_owned());

    // Reply under the query's own keyexpr, exactly as a pico queryable does.
    let payload_str = std::ffi::CString::new(ANSWER).unwrap();
    let mut payload = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_str(&mut payload, payload_str.as_ptr()),
        Z_OK
    );
    assert_eq!(
        z_query_reply(query, ke, z_bytes_move(&mut payload), std::ptr::null()),
        Z_OK
    );
}

/// The C drop callback: free the boxed context.
unsafe extern "C" fn on_query_drop(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *const QCtx as *mut QCtx));
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// The replies a get of the dialer was answered with, each payload as text.
type Replies = Arc<Mutex<Vec<String>>>;

/// What the dialer's get was told: its replies, and whether it has ended.
struct Asked {
    replies: Replies,
    ended: AtomicBool,
}

/// The dialer's reply callback: keep each OK reply's payload.
unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
    let got = &(*(ctx as *const Asked)).replies;
    if !z_reply_is_ok(reply) {
        return;
    }
    let payload = z_sample_payload(z_reply_ok(reply));
    let mut slice: wz_capi_pico::z_owned_slice_t = std::mem::zeroed();
    if wz_capi_pico::z_bytes_to_slice(payload, &mut slice) == Z_OK {
        let loaned = wz_capi_pico::z_slice_loan(&slice);
        let data = wz_capi_pico::z_slice_data(loaned);
        let len = wz_capi_pico::z_slice_len(loaned);
        if !data.is_null() {
            let text = String::from_utf8_lossy(std::slice::from_raw_parts(data, len));
            got.lock().unwrap().push(text.into_owned());
        }
        wz_capi_pico::z_slice_drop(wz_capi_pico::z_slice_move(&mut slice));
    }
}

/// The end of the dialer's get: the reply closure's drop.
unsafe extern "C" fn on_reply_end(ctx: *mut c_void) {
    (*(ctx as *const Asked)).ended.store(true, Ordering::SeqCst);
}

/// The dialer: a session of `world` that dials the listener and, once the queryable's
/// declaration has crossed its link, asks `KEYEXPR` once; the replies the get was answered
/// with by its end.
#[cfg(feature = "link-tcp")]
fn dialing_querier(world: &World, streams: &Arc<Streams>) -> Vec<String> {
    let asked = Asked {
        replies: Arc::new(Mutex::new(Vec::new())),
        ended: AtomicBool::new(false),
    };
    // SAFETY: each call is handed what the C API asks of it; the reply context outlives the
    // get, which has ended before it is read.
    unsafe {
        let session = streams.open_dialling(world, &mut config());
        world.until("the dialer's link to come up", || {
            world.faces_up(&session) > 0
        });
        // A get asked before the queryable's declaration has arrived ends with nothing.
        world.for_ms(DECLARED_MS);
        let ke_str = std::ffi::CString::new(KEYEXPR).unwrap();
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, ke_str.as_ptr()), Z_OK);
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut closure,
                Some(on_reply),
                Some(on_reply_end),
                &asked as *const Asked as *mut c_void
            ),
            Z_OK
        );
        assert_eq!(
            z_get(
                z_session_loan(&*session),
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
                z_closure_reply_move(&mut closure),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        world.until("the get to end", || asked.ended.load(Ordering::SeqCst));
        world.close(session);
    }
    let replies = asked.replies.lock().unwrap().clone();
    replies
}

#[test]
#[cfg(feature = "link-tcp")]
fn c_queryable_answers_a_dialing_querier() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_c = seen.clone();

    unsafe {
        // --- the C session: listen + declare the queryable -------------------
        // A listener's open returns with zero peers, so it listens before the querier dials.
        let mut zs = streams.open_listening(&world, &mut config());

        let ctx = Box::into_raw(Box::new(QCtx { seen: seen_c })) as *mut c_void;
        let mut closure: z_owned_closure_query_t = std::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut closure, Some(on_query), Some(on_query_drop), ctx),
            Z_OK
        );

        let ke_str = std::ffi::CString::new(KEYEXPR).unwrap();
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, ke_str.as_ptr()), Z_OK);

        let mut qbl: z_owned_queryable_t = std::mem::zeroed();
        let opts = queryable_options(true);
        // Declared BEFORE any peer connects: the session tells it to each face
        // as it comes up (pico's declare-before-peer).
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*zs),
                &mut qbl,
                z_view_keyexpr_loan(&ke),
                z_closure_query_move(&mut closure),
                &opts
            ),
            Z_OK
        );

        // --- the dialing querier --------------------------------------------
        let replies = dialing_querier(&world, &streams);

        // One get to one queryable: one reply, the one the C queryable emitted.
        assert_eq!(
            replies,
            [ANSWER],
            "the dialer receives the C queryable's reply"
        );
        assert_eq!(
            *seen.lock().unwrap(),
            [ANSWER],
            "the C query callback fired once"
        );

        // --- teardown --------------------------------------------------------
        assert_eq!(z_undeclare_queryable(z_queryable_move(&mut qbl)), Z_OK);
        assert_eq!(world.close_keeping(&mut zs), Z_OK);
        World::release(zs);
    }
}

/// Context whose drop bumps a shared counter.
struct DropCtx {
    drops: Arc<AtomicUsize>,
}

unsafe extern "C" fn counting_on_query(_query: *const z_loaned_query_t, _ctx: *mut c_void) {}

unsafe extern "C" fn counting_on_drop(ctx: *mut c_void) {
    let ctx = Box::from_raw(ctx as *mut DropCtx);
    ctx.drops.fetch_add(1, Ordering::SeqCst);
}

/// The C `drop(context)` fires EXACTLY ONCE per declared queryable — the
/// property the `Arc<CQueryClosure>` fan-out exists to guarantee.
///
/// A listener with no peer is the sharp case: the registry's SSOT entry then
/// holds the LAST reference, so the drop runs from `undeclare_queryable`'s
/// entry removal rather than from a face's queryable teardown. Getting that
/// wrong leaks the context (drop never runs) or double-frees it (drop runs per
/// face AND per entry). No peer is needed beyond the listener.
#[test]
fn c_query_closure_drop_runs_exactly_once() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let drops = Arc::new(AtomicUsize::new(0));

    unsafe {
        let mut zs = streams.open_listening(&world, &mut config());

        let ctx = Box::into_raw(Box::new(DropCtx {
            drops: drops.clone(),
        })) as *mut c_void;
        let mut closure: z_owned_closure_query_t = std::mem::zeroed();
        assert_eq!(
            z_closure_query(
                &mut closure,
                Some(counting_on_query),
                Some(counting_on_drop),
                ctx
            ),
            Z_OK
        );

        let ke_str = std::ffi::CString::new(KEYEXPR).unwrap();
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, ke_str.as_ptr()), Z_OK);

        let mut qbl: z_owned_queryable_t = std::mem::zeroed();
        let opts = queryable_options(false);
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*zs),
                &mut qbl,
                z_view_keyexpr_loan(&ke),
                z_closure_query_move(&mut closure),
                &opts
            ),
            Z_OK
        );
        assert_eq!(
            drops.load(Ordering::SeqCst),
            0,
            "a live queryable must not have dropped its context"
        );

        assert_eq!(z_undeclare_queryable(z_queryable_move(&mut qbl)), Z_OK);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "undeclare must run the C drop exactly once"
        );

        // A defensive second undeclare on the now-nulled handle is a safe
        // no-op (pico's consume-and-null contract), and must not re-drop. It
        // answers the entity unknown, as pico's does for a null queryable.
        assert_eq!(
            z_undeclare_queryable(z_queryable_move(&mut qbl)),
            wz_capi_pico::result::Z_ERR_ENTITY_UNKNOWN
        );
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "a second undeclare must not re-run the C drop"
        );

        assert_eq!(world.close_keeping(&mut zs), Z_OK);
        World::release(zs);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "closing the session must not re-run an already-dropped context"
        );
    }
}
