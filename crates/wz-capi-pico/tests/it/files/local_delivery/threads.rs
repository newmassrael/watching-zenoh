// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's own queryable whose local call runs on a thread of the test's own while the
//! program's thread drops the queryable or closes the session: the drop and the close wait for
//! the call on the other thread. The host's threads, one inside the call and one waiting on it,
//! are what these tests are about, so they run apart from the file's other tests, which call on
//! one thread.

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{get, key, listening_config, Seen};
use wz_capi_pico::query::{
    z_closure_query, z_closure_query_move, z_declare_background_queryable, z_declare_queryable,
    z_loaned_query_t, z_owned_closure_query_t, z_owned_queryable_t, z_queryable_drop,
    z_queryable_move,
};
use wz_capi_pico::{
    z_close, z_config_move, z_open, z_owned_session_t, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_view_keyexpr_loan, Z_OK,
};
use wz_host_test_support::free_port;

/// A session that listens on a port of the host and has no peer, its engine on the host's
/// threads: what it delivers, it delivers to itself, on whichever thread calls it.
pub(super) unsafe fn open_alone() -> z_owned_session_t {
    let endpoint = CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
    let mut cfg = listening_config(&endpoint, c"on");
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK
    );
    session
}

/// What a slow queryable's call did: started, then finished after a pause.
#[derive(Default)]
struct Slow {
    started: AtomicUsize,
    finished: AtomicUsize,
    drops: AtomicUsize,
}

unsafe extern "C" fn answer_slowly(_query: *const z_loaned_query_t, ctx: *mut c_void) {
    let slow = &*(ctx as *const Slow);
    slow.started.fetch_add(1, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(300));
    slow.finished.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn slow_dropped(ctx: *mut c_void) {
    (*(ctx as *const Slow)).drops.fetch_add(1, Ordering::SeqCst);
}

/// Declare a queryable on `keyexpr` whose call is [`answer_slowly`] into `slow`: with a handle
/// written to `queryable`, or in the background when `queryable` is None.
unsafe fn declare_slow(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    slow: &'static Slow,
    queryable: Option<&mut z_owned_queryable_t>,
) {
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut closure,
            Some(answer_slowly),
            Some(slow_dropped),
            slow as *const Slow as *mut c_void
        ),
        Z_OK
    );
    let ke = key(keyexpr);
    let code = match queryable {
        Some(queryable) => z_declare_queryable(
            z_session_loan(session),
            queryable,
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            std::ptr::null(),
        ),
        None => z_declare_background_queryable(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            std::ptr::null(),
        ),
    };
    assert_eq!(code, Z_OK);
}

/// Another thread gets on `keyexpr` of `session`, whose own queryable is then in its call on
/// that thread when this returns.
unsafe fn get_from_another_thread(
    session: &z_owned_session_t,
    keyexpr: &'static std::ffi::CStr,
    slow: &'static Slow,
) -> std::thread::JoinHandle<()> {
    let at = session as *const z_owned_session_t as usize;
    let from = std::thread::spawn(move || {
        let replied: &'static Seen = Box::leak(Box::default());
        get(&*(at as *const z_owned_session_t), keyexpr, replied);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while slow.started.load(Ordering::SeqCst) == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "a get from another thread never reached the session's own queryable"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    from
}

/// zenoh-pico's own test of a queryable's drop (`vendor/zenoh-pico/tests/
/// z_api_callback_drop_on_undeclare_test.c`, its local arm): another thread gets on the key of the
/// session's own queryable, and while the queryable's call runs on that thread its handle is
/// dropped. The drop returns once the call finished and the closure's drop ran. Turned red by a
/// retraction that lets the closure go under a call still running.
#[test]
fn a_queryable_dropped_under_a_local_call_waits_for_it() {
    let _program = crate::programs::admit();
    unsafe {
        let mut session = open_alone();
        let slow: &'static Slow = Box::leak(Box::default());
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        declare_slow(&session, c"demo/local/sq", slow, Some(&mut queryable));
        let from = get_from_another_thread(&session, c"demo/local/sq", slow);
        z_queryable_drop(z_queryable_move(&mut queryable));
        assert_eq!(
            slow.finished.load(Ordering::SeqCst),
            1,
            "the drop returned under the queryable's call"
        );
        assert_eq!(slow.drops.load(Ordering::SeqCst), 1);
        from.join().unwrap();
        z_session_drop(z_session_move(&mut session));
    }
}

/// The background arm of the test above: while the call of the session's own background
/// queryable runs on another thread, the session is closed. The close returns once the call
/// finished and the closure's drop ran, as it does for a queryable with a handle. Turned red by a
/// close that lets a background queryable's closure go under a call still running.
#[test]
fn a_session_closed_under_its_background_queryables_local_call_waits_for_it() {
    let _program = crate::programs::admit();
    unsafe {
        let mut session = open_alone();
        let slow: &'static Slow = Box::leak(Box::default());
        declare_slow(&session, c"demo/local/sb", slow, None);
        let from = get_from_another_thread(&session, c"demo/local/sb", slow);
        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null()),
            Z_OK
        );
        assert_eq!(
            slow.finished.load(Ordering::SeqCst),
            1,
            "the close returned under the background queryable's call"
        );
        assert_eq!(slow.drops.load(Ordering::SeqCst), 1);
        from.join().unwrap();
        z_session_drop(z_session_move(&mut session));
    }
}
