// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The QUERYABLE (responder) half of the pico ABI, answered over the wire.
//!
//! Drives the exported `z_declare_queryable` / `z_query_reply` C ABI against a
//! second session that asks with `z_get` over loopback TCP: the listener declares
//! the queryable, the dialer issues a real wire `Request(Query)`, and the test
//! asserts the reply the queryable's callback produced comes back to the dialer's
//! reply closure (`Request(Query)` -> C handler -> `Response(Reply)`).

#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "multi-thread"
))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_query, z_closure_query_move,
    z_closure_reply, z_closure_reply_move, z_config_default, z_config_loan_mut, z_config_move,
    z_declare_queryable, z_get, z_loaned_query_t, z_loaned_reply_t, z_open,
    z_owned_closure_query_t, z_owned_config_t, z_owned_queryable_t, z_owned_session_t,
    z_query_keyexpr, z_query_reply, z_queryable_move, z_queryable_options_default,
    z_queryable_options_t, z_reply_is_ok, z_reply_ok, z_sample_payload, z_session_drop,
    z_session_loan, z_session_loan_mut, z_session_move, z_undeclare_queryable,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};

const KEYEXPR: &str = "demo/q";
const ANSWER: &str = "answer-from-c-queryable";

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
/// Runs on the listener's read task.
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

use wz_runtime_tokio_test_support::free_port;

/// The replies a get of the dialer was answered with, each payload as text.
type Replies = Arc<Mutex<Vec<String>>>;

/// The dialer's reply callback: keep each OK reply's payload.
unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
    let got = &*(ctx as *const Mutex<Vec<String>>);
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

/// The dialer: a session that dials the listener and asks `KEYEXPR` until a reply arrives,
/// bounded. A get is idempotent, so re-asking is how a querier converges on a queryable whose
/// declaration it cannot observe directly; a single get after a fixed sleep would be a bet on
/// scheduler latency. The bound makes a genuine failure fail fast.
fn dialing_querier(endpoint: std::ffi::CString) -> Vec<String> {
    let got: Replies = Arc::new(Mutex::new(Vec::new()));
    // SAFETY: each call is handed what the C API asks of it; the reply context outlives every
    // get, as the session is closed before it is read and dropped.
    unsafe {
        let mut session: Option<z_owned_session_t> = None;
        for _ in 0..250 {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_CONNECT_KEY,
                    endpoint.as_ptr()
                ),
                Z_OK
            );
            let mut opened: z_owned_session_t = std::mem::zeroed();
            if z_open(&mut opened, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
                session = Some(opened);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut session = session.expect("the dialer never opened");
        let ke_str = std::ffi::CString::new(KEYEXPR).unwrap();
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, ke_str.as_ptr()), Z_OK);
        for _ in 0..100 {
            if !got.lock().unwrap().is_empty() {
                break;
            }
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_reply(
                    &mut closure,
                    Some(on_reply),
                    None,
                    Arc::as_ptr(&got) as *mut c_void
                ),
                Z_OK
            );
            assert_eq!(
                z_get(
                    z_session_loan(&session),
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null(),
                    z_closure_reply_move(&mut closure),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut session));
    }
    let replies = got.lock().unwrap().clone();
    replies
}

#[test]
fn c_queryable_answers_a_dialing_querier_over_loopback_tcp() {
    let _program = crate::programs::admit();
    let port = free_port();
    let listen = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let endpoint = listen.clone();

    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_c = seen.clone();

    unsafe {
        // --- the C session: listen + declare the queryable -------------------
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_LISTEN_KEY,
                listen.as_ptr()
            ),
            Z_OK
        );
        let mut zs: z_owned_session_t = std::mem::zeroed();
        // `z_open(listen)` binds and returns with zero peers, so the endpoint is
        // live before the querier dials: no bind race.
        assert_eq!(
            z_open(&mut zs, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );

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
                z_session_loan(&zs),
                &mut qbl,
                z_view_keyexpr_loan(&ke),
                z_closure_query_move(&mut closure),
                &opts
            ),
            Z_OK
        );

        // --- the dialing querier --------------------------------------------
        let replies = std::thread::spawn(move || dialing_querier(endpoint))
            .join()
            .expect("the dialing querier's thread panicked");

        // Convergence may land more than one query before the first reply is
        // observed, so the gate is "every reply is the C queryable's answer",
        // not an exact count — counting would re-introduce the timing bet the
        // convergence loop exists to remove.
        assert!(
            !replies.is_empty(),
            "the dialer must receive the C queryable's reply"
        );
        assert!(
            replies.iter().all(|reply| reply == ANSWER),
            "every reply must be the one the C queryable emitted, got {replies:?}"
        );
        assert!(
            !seen.lock().unwrap().is_empty(),
            "the C query callback must have fired"
        );

        // --- teardown --------------------------------------------------------
        assert_eq!(z_undeclare_queryable(z_queryable_move(&mut qbl)), Z_OK);
        assert_eq!(z_close(z_session_loan_mut(&mut zs), std::ptr::null()), Z_OK);
        z_session_drop(z_session_move(&mut zs));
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
/// face AND per entry). No networking needed beyond the bind.
#[test]
fn c_query_closure_drop_runs_exactly_once() {
    let _program = crate::programs::admit();
    let port = free_port();
    let listen = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let drops = Arc::new(AtomicUsize::new(0));

    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_LISTEN_KEY,
                listen.as_ptr()
            ),
            Z_OK
        );
        let mut zs: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut zs, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );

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
                z_session_loan(&zs),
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

        assert_eq!(z_close(z_session_loan_mut(&mut zs), std::ptr::null()), Z_OK);
        z_session_drop(z_session_move(&mut zs));
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "closing the session must not re-run an already-dropped context"
        );
    }
}
