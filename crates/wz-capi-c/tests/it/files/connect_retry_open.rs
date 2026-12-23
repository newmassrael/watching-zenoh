// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `z_open` follows `connect/timeout_ms`, `connect/exit_on_failure`
//! and `connect/retry` the way a zenoh node does, driven through the exported
//! `z_*` symbols as a C program would.
//!
//! The consumer's measurement was a driver started beside the daemon it dials:
//! dialing at once failed, dialing two seconds later worked, and the config
//! said to retry. Every leg here starts the dial BEFORE anything listens, so a
//! pass cannot be a dial that simply arrived late.
//!
//! The two client legs are a pair on purpose. The first states a budget and
//! must wait for the listener; the second states none and must NOT, because a
//! client's default is one attempt. Either alone could pass with the retry
//! applied everywhere or nowhere.

#![cfg(feature = "peer")]

use crate::opened::Opened;
use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_capi_c::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_moved_config_t,
    z_owned_bytes_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_session_t,
    z_owned_subscriber_t, z_view_keyexpr_t,
};
use wz_capi_c::bytes::z_bytes_copy_from_str;
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::put::z_put;
use wz_capi_c::result::{Z_ENETWORK, Z_OK};
use wz_capi_c::session::{z_close, z_open, z_session_loan, z_session_loan_mut};
use wz_capi_c::sub::{z_closure_sample, z_declare_subscriber};
use wz_host_test_support::free_port;
#[cfg(target_os = "linux")]
use wz_host_test_support::stall::until;

const KEYEXPR: &str = "wz/connect-retry/demo";

/// How long the budget leg lets its dial fail before a listener appears. The leg
/// only needs the first attempt to have been made and refused by then: it asserts
/// that the open did not return before this (`waited`), and a retry reaching the
/// listener afterwards is the thing it measures. The control leg does not use a
/// delay at all: it counts attempts.
const LISTENER_LATE_BY: Duration = Duration::from_millis(400);

/// Open with `entries` inserted as json5 values, returning the result code and
/// the session (in its gravestone state when the code is not `Z_OK`).
unsafe fn open_with(entries: &[(&str, String)]) -> (i8, Opened) {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    // Multicast scouting off unless a leg states otherwise, as zenoh's own tests state it: a
    // session that scouts connects to every zenoh node on the default group, and these are to
    // dial the ports they are given.
    let off_key = CString::new("scouting/multicast/enabled").unwrap();
    let off_value = CString::new("false").unwrap();
    assert_eq!(
        zc_config_insert_json5(
            z_config_loan_mut(&mut cfg),
            off_key.as_ptr(),
            off_value.as_ptr()
        ),
        Z_OK
    );
    for (key, value) in entries {
        let key = CString::new(*key).unwrap();
        let value = CString::new(value.as_str()).unwrap();
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(
        &mut session,
        (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
        std::ptr::null(),
    );
    (rc, Opened::new(session))
}

fn endpoint(port: u16) -> String {
    format!("[\"tcp/127.0.0.1:{port}\"]")
}

unsafe fn close_session(mut session: Opened) {
    let _ = z_close(z_session_loan_mut(&mut *session), std::ptr::null_mut());
    drop(session);
}

/// An owned session moved between threads. The C ABI lets any thread own a
/// session; the wrapper only tells the compiler so.
struct SendSession(Opened);
// SAFETY: the handle is an owned heap pointer with no thread affinity; the
// drive thread behind it is the session's own.
unsafe impl Send for SendSession {}

/// Open a listener on `port` after `delay`, on its own thread, and hand it
/// back through the join handle.
fn listen_later(port: u16, delay: Duration) -> std::thread::JoinHandle<SendSession> {
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        // SAFETY: a fresh config and session, owned by this thread until returned.
        let (rc, session) = unsafe { open_with(&[("listen/endpoints", endpoint(port))]) };
        assert_eq!(rc, Z_OK, "the late listener must bind");
        SendSession(session)
    })
}

/// A client that states a budget and a schedule waits for a listener that
/// comes up after its first attempt.
#[test]
fn a_client_with_a_connect_budget_waits_for_a_late_listener() {
    let port = free_port();
    let listener = listen_later(port, LISTENER_LATE_BY);
    let started = Instant::now();
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("connect/endpoints", endpoint(port)),
            ("connect/timeout_ms", String::from("5000")),
            (
                "connect/retry",
                String::from("{period_init_ms: 100, period_max_ms: 200}"),
            ),
        ])
    };
    let waited = started.elapsed();
    let SendSession(listen) = listener.join().expect("listener thread");
    assert_eq!(rc, Z_OK, "the retry must reach the late listener");
    assert!(
        waited >= LISTENER_LATE_BY,
        "the open returned after {waited:?}, before the listener existed: \
         it did not dial before the listener, so this leg measured nothing"
    );
    // SAFETY: both sessions are live and owned here.
    unsafe {
        close_session(session);
        close_session(listen);
    }
}

/// A client with a budget walks its endpoints in order and retries the first one it does not
/// reach alone until the budget is spent, as zenoh-c's client connect does: the endpoint after it,
/// which a listener serves, is never dialled, and the open fails with the network error once the
/// budget is spent (`zenoh/src/net/runtime/orchestrator.rs` @
/// `.peers_connector_retry(peers_to_retry, false)`).
///
/// # Control
///
/// The same two endpoints with the served one first, which opens.
#[test]
fn a_client_with_a_budget_holds_its_first_endpoint_until_the_budget_is_spent() {
    let live = free_port();
    // SAFETY: fresh config and session.
    let (rc, listen) = unsafe { open_with(&[("listen/endpoints", endpoint(live))]) };
    assert_eq!(rc, Z_OK, "the listener must bind");
    let dead = free_port();
    let client = |first: u16, second: u16| {
        vec![
            ("mode", String::from("\"client\"")),
            (
                "connect/endpoints",
                format!("[\"tcp/127.0.0.1:{first}\", \"tcp/127.0.0.1:{second}\"]"),
            ),
            ("connect/timeout_ms", String::from("600")),
            (
                "connect/retry",
                String::from("{period_init_ms: 100, period_max_ms: 200}"),
            ),
        ]
    };
    let started = Instant::now();
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe { open_with(&client(dead, live)) };
    let waited = started.elapsed();
    // SAFETY: a gravestone drops as a no-op, a live session closes.
    unsafe { close_session(session) };
    assert_eq!(
        rc, Z_ENETWORK,
        "the served endpoint after the one held opened the session"
    );
    assert!(
        waited >= Duration::from_millis(500),
        "the open failed after {waited:?}, before its budget was spent"
    );

    // SAFETY: fresh config and session.
    let (rc, session) = unsafe { open_with(&client(live, dead)) };
    // SAFETY: a gravestone drops as a no-op, a live session closes.
    unsafe {
        close_session(session);
        close_session(listen);
    }
    assert_eq!(rc, Z_OK, "CONTROL: the served endpoint first opens");
}

/// How long the control watches a port after its open has returned, for a
/// second attempt. Longer than upstream's default retry period (one second), so a
/// client that retried at all would have been seen by then.
const RETRY_WATCH: Duration = Duration::from_millis(1500);

/// The control: a client that states no budget keeps upstream's client
/// default, `timeout_ms: 0`, and fails on its one attempt.
///
/// The attempts are COUNTED, not inferred from timing. The first version of this
/// leg started a listener a fixed time after the dial and read an open that
/// returned `Z_OK` as a retry; hosted runs showed the other reading, twice: a
/// Windows stack that keeps one connect outstanding across SYN retransmits for two
/// seconds, and, on a loaded Linux runner (hosted CI run 38523826786, Layer C1,
/// `0` where `-4` was expected), a client whose one attempt simply came later than
/// the listener's delay. Both are an open that succeeded without wz retrying
/// anything, and a leg that decides by "did the listener exist yet" cannot tell
/// them from a retry. Here the port accepts every connection and hangs up, and
/// the listener counts: one connection is one attempt, however slow the host is
/// to start it, and a second one is a retry.
///
/// Two ports, two questions. Nobody listening is a refusal, and the open reports
/// it as the network error. A port that accepts and hangs up is an attempt that
/// reached something, and the open must not try again.
#[test]
fn a_client_without_a_connect_budget_fails_on_its_one_attempt() {
    // 1. Nothing listens: the one attempt is refused and the open says so.
    let dead = free_port();
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("connect/endpoints", endpoint(dead)),
        ])
    };
    assert_eq!(rc, Z_ENETWORK, "a client's default is one attempt");
    // SAFETY: the failed open left a gravestone, which drops as a no-op.
    unsafe { close_session(session) };

    // 2. A port that takes a connection and drops it, counting them.
    let acceptor = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a loopback port");
    let port = acceptor.local_addr().expect("its address").port();
    acceptor
        .set_nonblocking(true)
        .expect("a non-blocking acceptor");
    let attempts = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let counter = {
        let (attempts, done) = (Arc::clone(&attempts), Arc::clone(&done));
        std::thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                match acceptor.accept() {
                    Ok((stream, _)) => {
                        attempts.fetch_add(1, Ordering::SeqCst);
                        drop(stream);
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(2)),
                }
            }
        })
    };
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("connect/endpoints", endpoint(port)),
        ])
    };
    assert_ne!(rc, Z_OK, "a connection that is hung up on is not an open");
    let at_return = attempts.load(Ordering::SeqCst);
    std::thread::sleep(RETRY_WATCH);
    done.store(true, Ordering::SeqCst);
    counter.join().expect("the counting thread");
    let total = attempts.load(Ordering::SeqCst);
    assert_eq!(
        (at_return, total),
        (1, 1),
        "a client without a budget makes ONE attempt: {at_return} when the open returned, \
         {total} after watching {RETRY_WATCH:?} more"
    );
    // SAFETY: the failed open left a gravestone, which drops as a no-op.
    unsafe { close_session(session) };
}

/// A stated budget is a bound: with nothing ever listening, the open gives
/// up once it is spent, and not before.
#[test]
fn a_spent_connect_budget_fails_the_open() {
    let port = free_port();
    let started = Instant::now();
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("connect/endpoints", endpoint(port)),
            ("connect/timeout_ms", String::from("600")),
            ("connect/retry", String::from("{period_init_ms: 100}")),
        ])
    };
    let waited = started.elapsed();
    assert_eq!(rc, Z_ENETWORK);
    assert!(
        waited >= Duration::from_millis(600) && waited < Duration::from_secs(5),
        "the budget was 600 ms and the open gave up after {waited:?}"
    );
    // SAFETY: a gravestone drops as a no-op.
    unsafe { close_session(session) };
}

/// A client is never released before its peer, whatever `exit_on_failure`
/// says: upstream's client connect never reads that key and fails its open
/// when no endpoint connected. (R2942 — R2936 released such a client.)
#[test]
fn a_client_that_states_exit_on_failure_false_still_fails_its_open() {
    let port = free_port();
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("connect/endpoints", endpoint(port)),
            ("connect/exit_on_failure", String::from("false")),
        ])
    };
    assert_eq!(rc, Z_ENETWORK, "a client's open waits for its one peer");
    // SAFETY: a gravestone drops as a no-op.
    unsafe { close_session(session) };
}

/// R2950 — a PEER connects to EVERY endpoint, each as a face of its own:
/// a put from either listener reaches the peer's one subscription.
#[test]
fn a_peer_connects_to_every_endpoint() {
    let (port_a, port_b) = (free_port(), free_port());
    let SendSession(a) = listen_later(port_a, Duration::ZERO)
        .join()
        .expect("listener a");
    let SendSession(b) = listen_later(port_b, Duration::ZERO)
        .join()
        .expect("listener b");
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            (
                "connect/endpoints",
                format!("[\"tcp/127.0.0.1:{port_a}\", \"tcp/127.0.0.1:{port_b}\"]"),
            ),
        ])
    };
    assert_eq!(rc, Z_OK);
    // SAFETY: the session is live.
    let (hits, ctx) = unsafe { count_samples(&session) };
    // SAFETY: listener a is live.
    assert!(
        unsafe { put_until_it_arrives(&a, &hits) },
        "endpoint a carried nothing"
    );
    hits.store(0, Ordering::SeqCst);
    // SAFETY: listener b is live.
    assert!(
        unsafe { put_until_it_arrives(&b, &hits) },
        "endpoint b carried nothing: the peer held one face, not one per endpoint"
    );
    // SAFETY: all three sessions are live; `ctx` is freed after its session.
    unsafe {
        close_session(session);
        close_session(a);
        close_session(b);
        drop(Box::from_raw(ctx));
    }
}

/// R2950 — an endpoint's `#exit_on_failure=true` tail makes ITS failure end a
/// peer's open, over the peer's default `false`. The same endpoint without the
/// tail is stepped over and the open comes up. `timeout_ms: 0` makes each one
/// attempt, so the arm the tail picks is the whole difference.
#[test]
fn an_endpoint_exit_on_failure_tail_decides_a_peer_open() {
    let port = free_port();
    // SAFETY: fresh configs and sessions.
    let (strict, s) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            (
                "connect/endpoints",
                format!("[\"tcp/127.0.0.1:{port}#exit_on_failure=true\"]"),
            ),
            ("connect/timeout_ms", String::from("0")),
        ])
    };
    let (lenient, l) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("connect/endpoints", endpoint(port)),
            ("connect/timeout_ms", String::from("0")),
        ])
    };
    assert_eq!(
        strict, Z_ENETWORK,
        "the tail made this endpoint's failure fatal"
    );
    assert_eq!(
        lenient, Z_OK,
        "without the tail a peer steps over the failure"
    );
    // SAFETY: a gravestone and a live session, both owned here.
    unsafe {
        close_session(s);
        close_session(l);
    }
}

/// R2950 — the start window is CONFIG: `connect_scouted: false` returns the
/// open at once, and `scouting/delay` sets how long it waits otherwise.
#[test]
fn the_start_window_follows_the_config() {
    let port = free_port();
    let started = Instant::now();
    // SAFETY: fresh config and session.
    let (rc, no_wait) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("connect/endpoints", endpoint(port)),
            (
                "open/return_conditions/connect_scouted",
                String::from("false"),
            ),
        ])
    };
    assert_eq!(rc, Z_OK);
    assert!(
        started.elapsed() < Duration::from_millis(300),
        "connect_scouted false must not wait: {:?}",
        started.elapsed()
    );
    let started = Instant::now();
    // SAFETY: fresh config and session.
    let (rc, long_wait) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("connect/endpoints", endpoint(port)),
            ("scouting/delay", String::from("1200")),
        ])
    };
    assert_eq!(rc, Z_OK);
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_millis(1150) && waited < Duration::from_secs(4),
        "scouting/delay 1200 must set the window: {waited:?}"
    );
    // SAFETY: both sessions are live and owned here.
    unsafe {
        close_session(no_wait);
        close_session(long_wait);
    }
}

/// R2948 — a config naming no `mode` is a PEER, zenoh's default: with nothing
/// listening it opens after the start window rather than failing on one
/// attempt as a client would.
#[test]
fn a_config_without_a_mode_opens_as_a_peer() {
    let port = free_port();
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe { open_with(&[("connect/endpoints", endpoint(port))]) };
    assert_eq!(
        rc, Z_OK,
        "an unnamed mode is zenoh's peer, whose open comes up anyway"
    );
    // SAFETY: the session is live and owned here.
    unsafe { close_session(session) };
}

/// R2948 — and a peer whose peer IS listening answers the open from the
/// handshake, inside the start window, not after it.
#[test]
fn a_peer_with_its_peer_up_opens_on_the_handshake() {
    let port = free_port();
    let SendSession(listen) = listen_later(port, Duration::ZERO)
        .join()
        .expect("listener thread");
    let started = Instant::now();
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("connect/endpoints", endpoint(port)),
        ])
    };
    let waited = started.elapsed();
    assert_eq!(rc, Z_OK);
    assert!(
        waited < Duration::from_millis(450),
        "the peer was up, yet the open took {waited:?}: it waited out the window"
    );
    // SAFETY: both sessions are live and owned here.
    unsafe {
        close_session(session);
        close_session(listen);
    }
}

struct CountCtx {
    hits: Arc<AtomicUsize>,
}

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    (*(ctx as *const CountCtx))
        .hits
        .fetch_add(1, Ordering::SeqCst);
}

unsafe fn put_once(session: &z_owned_session_t) {
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    let text = CString::new("late").unwrap();
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&view),
            (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
}

/// A peer's default is `exit_on_failure: false`: upstream's open returns
/// without waiting for its peer and the connector keeps dialing behind it.
/// So the open succeeds with nothing listening, a subscription declared then
/// reaches the peer once the listener comes up, and a put from the listener
/// arrives.
#[test]
fn a_peer_opens_at_once_and_connects_behind_the_open() {
    let port = free_port();
    let started = Instant::now();
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("connect/endpoints", endpoint(port)),
            ("connect/retry", String::from("{period_init_ms: 100}")),
        ])
    };
    let opened_after = started.elapsed();
    assert_eq!(
        rc, Z_OK,
        "a peer's open does not wait for ever for its peer"
    );
    // R2948 — it waits upstream's start window (`scouting/delay`, 500 ms) for
    // the peer, then returns without it; it does not return at once, and it
    // does not wait for the dial to give up.
    assert!(
        opened_after >= Duration::from_millis(450) && opened_after < Duration::from_secs(3),
        "the open returned after {opened_after:?}; the start window is 500 ms"
    );

    // SAFETY: the session is live.
    let (hits, ctx) = unsafe { count_samples(&session) };
    let SendSession(listen) = listen_later(port, LISTENER_LATE_BY)
        .join()
        .expect("listener thread");
    // SAFETY: the listener is live.
    let arrived = unsafe { put_until_it_arrives(&listen, &hits) };
    assert!(arrived, "the peer never connected behind its open");
    // SAFETY: both sessions are live; the subscriber's callback context is
    // freed only after its session has closed.
    unsafe {
        close_session(session);
        close_session(listen);
        drop(Box::from_raw(ctx));
    }
}

/// A loopback port that neither takes nor refuses a connection: its backlog is full, so the
/// connects past it are left unanswered. The one it holds keeps it so.
#[cfg(target_os = "linux")]
struct UnansweringPort {
    listener: std::net::TcpListener,
    _held: std::net::TcpStream,
}

#[cfg(target_os = "linux")]
impl UnansweringPort {
    fn new() -> Self {
        use std::os::fd::AsRawFd;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a loopback port");
        // SAFETY: the descriptor is the live listener's; a second `listen` sets its backlog anew.
        let set = unsafe { libc::listen(listener.as_raw_fd(), 0) };
        assert_eq!(set, 0, "the shortest backlog");
        let address = listener.local_addr().expect("its address");
        // Linux takes one connection past a backlog of nothing, and drops the SYN of each after it
        // for as long as that one is not accepted.
        let held = std::net::TcpStream::connect(address).expect("the one the backlog takes");
        until("the held connection in the backlog", || {
            let mut fd = libc::pollfd {
                fd: listener.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one descriptor of the live listener's, and no wait.
            unsafe { libc::poll(&mut fd, 1, 0) == 1 }
        });
        Self {
            listener,
            _held: held,
        }
    }

    fn port(&self) -> u16 {
        self.listener.local_addr().expect("its address").port()
    }
}

/// A peer's open returns over a connect the host leaves unanswered, with its start window and
/// without one. Turned red, as a stall, by an open or a dial that waits for that connect to end. That
/// the open takes no time of its own is the simulated world's to say
/// (`wz-capi-coop`'s `a_session_that_dials_behind_its_open_opens_with_no_link`): how long it took
/// here is the host's.
#[cfg(target_os = "linux")]
#[test]
fn a_peer_opens_while_its_endpoint_answers_no_connect() {
    let silent = UnansweringPort::new();
    for scouted in ["false", "true"] {
        let entries = [
            ("mode", String::from("\"peer\"")),
            ("connect/endpoints", endpoint(silent.port())),
            (
                "open/return_conditions/connect_scouted",
                String::from(scouted),
            ),
        ];
        let opening = std::thread::spawn(move || {
            // SAFETY: a fresh config and session, owned by this thread until returned.
            let (rc, session) = unsafe { open_with(&entries) };
            (rc, SendSession(session))
        });
        until(
            format_args!("the open with connect_scouted {scouted}"),
            || opening.is_finished(),
        );
        let (rc, SendSession(session)) = opening.join().expect("the opening thread");
        assert_eq!(rc, Z_OK, "connect_scouted {scouted}");
        // SAFETY: the session is live and owned here.
        unsafe { close_session(session) };
    }
}

/// R2948 — a session whose link is LOST re-dials, as zenoh re-dials a closed
/// session's configured endpoints: the listener goes away, a new one binds the
/// same port, and a put from the new one reaches a subscription declared
/// before the loss (`face_up` replays it onto the re-dialled link).
#[test]
fn a_session_that_loses_its_link_redials_it() {
    let port = free_port();
    let SendSession(first) = listen_later(port, Duration::ZERO)
        .join()
        .expect("listener thread");
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("connect/endpoints", endpoint(port)),
            (
                "connect/retry",
                String::from("{period_init_ms: 100, period_max_ms: 200}"),
            ),
        ])
    };
    assert_eq!(rc, Z_OK);
    // SAFETY: the session is live.
    let (hits, ctx) = unsafe { count_samples(&session) };
    // SAFETY: the first listener is live.
    assert!(
        unsafe { put_until_it_arrives(&first, &hits) },
        "the first link never carried a put"
    );
    // SAFETY: the first listener is live and owned here.
    unsafe { close_session(first) };
    hits.store(0, Ordering::SeqCst);
    let SendSession(second) = listen_later(port, LISTENER_LATE_BY)
        .join()
        .expect("listener thread");
    // SAFETY: the second listener is live.
    let arrived = unsafe { put_until_it_arrives(&second, &hits) };
    assert!(
        arrived,
        "the session never re-dialled after its link was lost"
    );
    // SAFETY: both sessions are live; `ctx` is freed after its session closed.
    unsafe {
        close_session(session);
        close_session(second);
        drop(Box::from_raw(ctx));
    }
}

/// Declare a subscriber on [`KEYEXPR`] that counts its samples. The returned
/// context must outlive `session` and be freed by the caller after it closes.
unsafe fn count_samples(session: &z_owned_session_t) -> (Arc<AtomicUsize>, *mut CountCtx) {
    let hits = Arc::new(AtomicUsize::new(0));
    let ctx = Box::into_raw(Box::new(CountCtx { hits: hits.clone() }));
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, Some(on_sample), None, ctx.cast());
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut sub,
            z_view_keyexpr_loan(&view),
            (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    (hits, ctx)
}

/// Put from `publisher` every 50 ms until a sample is counted, for up to 10 s.
unsafe fn put_until_it_arrives(publisher: &z_owned_session_t, hits: &Arc<AtomicUsize>) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while hits.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        put_once(publisher);
        std::thread::sleep(Duration::from_millis(50));
    }
    hits.load(Ordering::SeqCst) > 0
}
