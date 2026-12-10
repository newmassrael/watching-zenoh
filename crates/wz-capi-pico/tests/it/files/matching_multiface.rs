// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A matching callback may re-enter its session while the aggregate the
//! listener's watch keeps over every face is held: the lock order the aggregate
//! rests on, exercised rather than argued.
//!
//! The subject is a lock re-taken on the thread that dispatches the callback, and
//! a lock inversion must FAIL, not hang: so the sessions run on threads of their
//! own over the host loopback and the callback's completion is bounded by the
//! wall clock. The verdict across faces itself, a publisher's undeclare and a
//! vanishing peer are `matching_across_faces.rs`'s, in the simulated world.

#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_pico::matching::{
    z_closure_matching_status, z_closure_matching_status_move, z_matching_status_t,
    z_owned_closure_matching_status_t, z_owned_matching_listener_t,
    z_publisher_declare_matching_listener, z_publisher_get_matching_status,
};
use wz_capi_pico::{
    z_close, z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_config_move, z_declare_publisher, z_declare_subscriber, z_loaned_sample_t, z_open,
    z_owned_config_t, z_owned_publisher_t, z_owned_session_t, z_owned_subscriber_t,
    z_publisher_loan, z_publisher_move, z_session_drop, z_session_loan, z_session_loan_mut,
    z_session_move, z_subscriber_move, z_undeclare_publisher, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// How long any barrier below waits before declaring the property unmet. Every
/// wait is a bounded poll ending in an assertion, never an unbounded one: a
/// regression that stalls the read task -- a lock-order inversion holding the
/// registry across a C callback, say -- has to read as a RED with a message,
/// never as a hung suite.
const BARRIER: Duration = Duration::from_secs(10);

unsafe extern "C" fn on_sample_flag(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    (*(ctx as *const AtomicBool)).store(true, Ordering::SeqCst);
}

unsafe extern "C" fn on_flag_drop(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *mut AtomicBool));
}

/// Open a session with `key` set to the loopback `port`.
unsafe fn open_role(port: u16, key: u8, role: &str) -> z_owned_session_t {
    let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK,
        "{role} z_open failed"
    );
    session
}

unsafe fn declare_publisher(session: &z_owned_session_t, keyexpr: &CStr) -> z_owned_publisher_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, keyexpr.as_ptr()), Z_OK);
    let mut pubr: z_owned_publisher_t = std::mem::zeroed();
    assert_eq!(
        z_declare_publisher(
            z_session_loan(session),
            &mut pubr,
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
        ),
        Z_OK
    );
    pubr
}

/// Declare a subscriber whose only job is to EXIST, so the peer's declaration
/// reaches the publisher's session and moves the matching verdict.
unsafe fn declare_flag_sub(
    session: &z_owned_session_t,
    keyexpr: &CStr,
    flag: &Arc<AtomicBool>,
) -> z_owned_subscriber_t {
    // The flag is boxed for C and ALSO held by the caller; the box is what the C
    // drop releases, so the caller's `Arc` clone must not be the box itself.
    let ctx = Box::into_raw(Box::new(AtomicBool::new(false))) as *mut c_void;
    let _ = flag;
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(&mut closure, Some(on_sample_flag), Some(on_flag_drop), ctx),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, keyexpr.as_ptr()), Z_OK);
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut sub,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    sub
}

/// Wait for the delivered sequence to equal `want`, then assert it. On timeout
/// the panic names what actually arrived, so an over- or under-delivering build
/// is diagnosed from the message rather than from a bare timeout.
fn await_log(seen: &Arc<Mutex<Vec<bool>>>, want: &[bool], what: &str) {
    let deadline = Instant::now() + BARRIER;
    while Instant::now() < deadline {
        if *seen.lock().unwrap() == want {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "matching verdicts were {:?}, expected {want:?} ({what})",
        seen.lock().unwrap()
    );
}

unsafe fn close_session(session: &mut z_owned_session_t) {
    z_close(z_session_loan_mut(session), std::ptr::null());
    z_session_drop(z_session_move(session));
}

/// Thin wrapper so the test body reads in pico's own vocabulary.
unsafe fn z_undeclare_matching(listener: &mut z_owned_matching_listener_t) {
    use wz_capi_pico::matching::{z_matching_listener_move, z_undeclare_matching_listener};
    assert_eq!(
        z_undeclare_matching_listener(z_matching_listener_move(listener)),
        Z_OK
    );
}

/// Re-entrancy context: the session and publisher the matching callback calls
/// back into, carried as addresses because a raw pointer is not `Send` and the
/// callback runs on the read task.
struct ReentrantCtx {
    publisher: usize,
    polled: Arc<Mutex<Vec<bool>>>,
}

unsafe extern "C" fn on_matching_reenter(status: *const z_matching_status_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const ReentrantCtx);
    // Re-enter the session from INSIDE the matching callback, holding the
    // aggregate mutex. This deadlocks the read task if any path ever takes
    // the registry lock before an aggregate mutex.
    let pubr = ctx.publisher as *const z_owned_publisher_t;
    let mut poll = z_matching_status_t { matching: false };
    let _ = z_publisher_get_matching_status(z_publisher_loan(&*pubr), &mut poll);
    ctx.polled.lock().unwrap().push((*status).matching);
}

unsafe extern "C" fn on_reentrant_drop(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *mut ReentrantCtx));
}

#[test]
fn a_matching_callback_may_reenter_the_session_while_the_aggregate_is_held() {
    let _program = crate::programs::admit();
    // The lock order the aggregate rests on, exercised rather than argued.
    //
    // The listener's row makes its C calls one at a time, and no path makes one
    // while holding the registry lock. A C callback re-entering the session
    // takes the registry from inside its call and must complete. A regression
    // that made a call under the registry in `face_down` or the declare path stalls the
    // read task here, and the bounded barrier turns that stall into a RED
    // with a message instead of a hung suite.
    let port = free_port();
    let polled = Arc::new(Mutex::new(Vec::new()));
    let flag = Arc::new(AtomicBool::new(false));

    unsafe {
        let mut listener = open_role(port, Z_CONFIG_LISTEN_KEY, "listener");
        let pubr = Box::new(declare_publisher(&listener, c"reenter/data"));
        let pub_addr = (&*pubr) as *const z_owned_publisher_t as usize;

        let ctx = Box::into_raw(Box::new(ReentrantCtx {
            publisher: pub_addr,
            polled: polled.clone(),
        })) as *mut c_void;
        let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
        assert_eq!(
            z_closure_matching_status(
                &mut closure,
                Some(on_matching_reenter),
                Some(on_reentrant_drop),
                ctx
            ),
            Z_OK
        );
        let mut mlistener: z_owned_matching_listener_t = std::mem::zeroed();
        assert_eq!(
            z_publisher_declare_matching_listener(
                z_publisher_loan(&*pubr),
                &mut mlistener,
                z_closure_matching_status_move(&mut closure),
            ),
            Z_OK
        );

        let mut dialer = open_role(port, Z_CONFIG_CONNECT_KEY, "dialer");
        let mut sub = declare_flag_sub(&dialer, c"reenter/**", &flag);
        await_log(
            &polled,
            &[true],
            "the re-entrant callback did not complete -- the read task is \
             likely deadlocked on a registry/aggregate lock inversion",
        );

        z_undeclare_subscriber(z_subscriber_move(&mut sub));
        close_session(&mut dialer);
        await_log(
            &polled,
            &[true, false],
            "the departure edge's re-entrant callback did not complete",
        );

        z_undeclare_matching(&mut mlistener);
        let mut owned = *pubr;
        z_undeclare_publisher(z_publisher_move(&mut owned));
        close_session(&mut listener);
    }
}
