// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A listener that admits one handshake at a time (`MAX_ACCEPT_PENDING=1`, the zenoh-pico
//! preset's value) leaves each connection past it on its port until the handshake under way ends,
//! as zenoh-pico's accept task does: it handshakes one link at a time and the next waits in the
//! listen backlog (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
//! `ret = _z_unicast_handshake_listen(&param, ztu->_common._link,`). So peers that dial it at once
//! all open, one after another, and a connection is not closed unread for arriving while the one
//! handshake is held.
//!
//! The first test holds the one handshake with a bare TCP client that sends nothing, and a second
//! one waits behind it; three peers then dial at once. The bare clients are let go well inside the
//! accept timeout, so the peers' handshakes follow at once. The second opens, at once, stable
//! sessions of both modes and sessions that open and close over and over beside them, each with a
//! liveliness token the listener's subscriber is told of, as a long run of a program does: every
//! open succeeds and the listener ends holding each stable session.
//!
//! ```text
//! cargo test -p wz-capi-pico --features object-pool --test wz_capi_pico_it files::coop_accept_backlog::
//! ```
#![cfg(feature = "link-tcp")]
#![cfg(all(feature = "os-host", feature = "peer", feature = "multi-thread"))]

use std::ffi::{c_void, CStr, CString};
use std::io::Read;
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::zid::{
    z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid, z_moved_closure_zid_t,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_loaned_session_t, z_open,
    z_owned_config_t, z_owned_session_t, z_session_drop, z_session_loan, z_session_loan_mut,
    z_session_move, zp_config_insert, ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;
use wz_session_core::caps::PICO_ACCEPT_TIMEOUT_MS;

/// The peers that dial the listener at once.
const DIALLERS: usize = 3;

/// How long the listener is given to take the bare client's connection off its port.
const TAKEN_WITHIN: Duration = Duration::from_millis(100);

/// How long the second bare client waits behind the first before it is judged.
const WAITED: Duration = Duration::from_millis(200);

/// How long the listener is waited for to know every dialler.
const KNOWN_WITHIN: Duration = Duration::from_secs(10);

/// Whether the listener has closed `stream`: a closed link reads end-of-stream (or an error) at
/// once, an open and silent one, or one still waiting on the port, has nothing to read when the
/// short timeout ends.
fn closed(stream: &mut TcpStream) -> bool {
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .expect("a read timeout");
    let mut byte = [0u8; 1];
    match stream.read(&mut byte) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => !matches!(
            e.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
    }
}

/// A session opened in `mode` on `endpoint` under `endpoint_key`, with the limits `limits`
/// states when there are any; what `z_open` answered when it refused.
unsafe fn open(
    mode: &CStr,
    endpoint_key: u8,
    endpoint: &str,
    limits: Option<&str>,
) -> Result<Session, ZResult> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_MODE_KEY,
            mode.as_ptr()
        ),
        Z_OK
    );
    if let Some(limits) = limits {
        let limits = CString::new(limits).unwrap();
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                ZEXT_CONFIG_LIMITS_KEY,
                limits.as_ptr()
            ),
            Z_OK,
            "the build holds the limits {limits:?}"
        );
    }
    let endpoint = CString::new(endpoint).unwrap();
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), endpoint_key, endpoint.as_ptr()),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    match z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) {
        Z_OK => Ok(Session(session)),
        refused => Err(refused),
    }
}

/// An open session, closed and let go of once, when dropped.
struct Session(z_owned_session_t);

// SAFETY: the ABI's handles may be moved to and used from any thread in a multi-threaded build,
// as zenoh-pico's are; each session is let go of once, by its drop.
unsafe impl Send for Session {}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the handle is live: only an open that answered `Z_OK` makes one.
        unsafe {
            let _ = z_close(z_session_loan_mut(&mut self.0), std::ptr::null());
            z_session_drop(z_session_move(&mut self.0));
        }
    }
}

unsafe extern "C" fn count_peer(_id: *const z_id_t, context: *mut c_void) {
    (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// One of the pico API's lists of the remote sessions a session is connected to
/// (`z_info_peers_zid`, `z_info_routers_zid`).
type Enumerate =
    unsafe extern "C" fn(*const z_loaned_session_t, *mut z_moved_closure_zid_t) -> ZResult;

/// How many peers `session` lists (`z_info_peers_zid`).
unsafe fn peers(session: &Session) -> usize {
    listed(session, z_info_peers_zid)
}

/// How many remote sessions `session` lists through `enumerate`.
unsafe fn listed(session: &Session, enumerate: Enumerate) -> usize {
    let peers = AtomicUsize::new(0);
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_zid(
            &mut closure,
            Some(count_peer),
            None,
            &peers as *const AtomicUsize as *mut c_void,
        ),
        Z_OK
    );
    let _ = enumerate(z_session_loan(&session.0), z_closure_zid_move(&mut closure));
    peers.load(Ordering::SeqCst)
}

#[test]
fn peers_that_dial_a_listener_of_one_handshake_at_once_all_open() {
    let _program = crate::programs::admit();
    let port = free_port();
    let endpoint = format!("tcp/127.0.0.1:{port}");
    // SAFETY: the session is let go of once, by its drop.
    let listener = match unsafe {
        open(
            c"peer",
            Z_CONFIG_LISTEN_KEY,
            &endpoint,
            Some("MAX_ACCEPT_PENDING=1"),
        )
    } {
        Ok(listener) => listener,
        Err(rc) => panic!("the listener opens on {endpoint}: {rc}"),
    };
    let bound = Duration::from_millis(PICO_ACCEPT_TIMEOUT_MS as u64);
    let started = Instant::now();

    let mut held = TcpStream::connect(("127.0.0.1", port)).expect("the port takes a connection");
    std::thread::sleep(TAKEN_WITHIN);
    let mut waiting = TcpStream::connect(("127.0.0.1", port)).expect("the port takes another");
    let diallers: Vec<_> = (0..DIALLERS)
        .map(|at| {
            let endpoint = endpoint.clone();
            std::thread::Builder::new()
                .name(format!("backlog-dial{at}"))
                // SAFETY: the session is let go of once, by its drop.
                .spawn(move || unsafe { open(c"peer", Z_CONFIG_CONNECT_KEY, &endpoint, None) })
                .expect("a dialler's thread")
        })
        .collect();
    std::thread::sleep(WAITED);
    assert!(
        !closed(&mut held),
        "CONTROL: the silent link is in its handshake, inside the {bound:?} accept timeout"
    );
    assert!(
        !closed(&mut waiting),
        "a connection that arrived while the one handshake was held is not closed unread"
    );
    assert!(
        started.elapsed() < bound,
        "the links were judged {:?} after the first dialled, past the {bound:?} accept timeout",
        started.elapsed()
    );
    // Both let go: the listener reads their end and takes the next connection off its port.
    drop(held);
    drop(waiting);

    let sessions: Vec<Session> = diallers
        .into_iter()
        .enumerate()
        .map(
            |(at, thread)| match thread.join().expect("the dialler returns") {
                Ok(session) => session,
                Err(rc) => panic!("dialler {at} opens on {endpoint}: {rc}"),
            },
        )
        .collect();
    let deadline = Instant::now() + KNOWN_WITHIN;
    // SAFETY: the listener is open.
    while unsafe { peers(&listener) } < DIALLERS && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        // SAFETY: the listener is open.
        unsafe { peers(&listener) },
        DIALLERS,
        "the listener holds every dialler"
    );
    // The diallers first, then the listener.
    drop(sessions);
    drop(listener);
}

/// Stable sessions of both modes and sessions that open and close over and over, dialling one
/// listener at once, as a long run of a program has them.
#[cfg(feature = "liveliness")]
mod churn {
    use super::*;

    use std::sync::{Arc, Barrier, Mutex};

    use wz_capi_pico::liveliness::{
        z_liveliness_declare_subscriber, z_liveliness_declare_token,
        z_liveliness_subscriber_options_default, z_liveliness_subscriber_options_t,
        z_liveliness_token_drop, z_liveliness_token_move, z_liveliness_undeclare_token,
        z_owned_liveliness_token_t,
    };
    use wz_capi_pico::zid::z_info_routers_zid;
    use wz_capi_pico::{
        z_closure_sample, z_closure_sample_move, z_loaned_sample_t, z_owned_subscriber_t,
        z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t,
    };

    /// The sessions that stay open, clients and peers in turn.
    const STABLE: usize = 4;

    /// The threads that open a session, declare a token on it and close it, over and over.
    const CHURNERS: usize = 2;

    /// The sessions each of those threads opens.
    const CYCLES: usize = 12;

    /// What the listener's liveliness subscriber hears: the churned sessions' tokens.
    const TOKENS: &CStr = c"accept/churn/**";

    /// The changes of the churned sessions' tokens the listener heard.
    static HEARD: AtomicUsize = AtomicUsize::new(0);

    /// The mode of the session numbered `at`: odd ones clients, even ones peers.
    fn mode(at: usize) -> &'static CStr {
        if at % 2 == 1 {
            c"client"
        } else {
            c"peer"
        }
    }

    unsafe extern "C" fn heard(_sample: *const z_loaned_sample_t, _context: *mut c_void) {
        HEARD.fetch_add(1, Ordering::SeqCst);
    }

    /// How many remote sessions `session` lists over both of the pico API's lists: a client's
    /// listener may be named in either.
    unsafe fn connections(session: &Session) -> usize {
        listed(session, z_info_peers_zid) + listed(session, z_info_routers_zid)
    }

    /// A view of `key`, which borrows it.
    unsafe fn view(key: &CStr) -> z_view_keyexpr_t {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        ke
    }

    /// One churned session: opened on `endpoint` in `mode`, a token declared on it under
    /// `key`, held for `held`, and closed, its token undeclared before the close when
    /// `undeclare` and dropped after it otherwise. What `z_open` answered when it refused.
    unsafe fn churn_once(
        endpoint: &str,
        mode: &CStr,
        key: &CStr,
        held: Duration,
        undeclare: bool,
    ) -> Result<(), ZResult> {
        let session = open(mode, Z_CONFIG_CONNECT_KEY, endpoint, None)?;
        let ke = view(key);
        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_token(
                z_session_loan(&session.0),
                &mut token,
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
            ),
            Z_OK,
            "a token on a fresh session"
        );
        std::thread::sleep(held);
        if undeclare {
            assert_eq!(
                z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
                Z_OK
            );
            drop(session);
        } else {
            drop(session);
            z_liveliness_token_drop(z_liveliness_token_move(&mut token));
        }
        Ok(())
    }

    /// A listener of one handshake at a time and as many faces as zenoh-pico's peer holds
    /// (`MAX_ACCEPT_PENDING=1`, `MAX_FACES=10`) is dialled at once by stable sessions and by
    /// threads that open and close sessions over and over: every open succeeds, and once the
    /// churn ends the listener holds each stable session and each holds the listener. The
    /// CONTROL is the listener's liveliness subscriber, which hears the churned sessions' tokens,
    /// so the churned sessions did reach it. Turned red by a listener that closes a connection it
    /// cannot take yet, or that leaves its port held after a handshake ends.
    #[test]
    fn stable_and_churned_sessions_dialling_a_listener_of_one_handshake_all_open() {
        let _program = crate::programs::admit_sessions(1 + STABLE + CHURNERS);
        let port = free_port();
        let endpoint = format!("tcp/127.0.0.1:{port}");
        let limits = Some("MAX_ACCEPT_PENDING=1,MAX_FACES=10");
        // SAFETY: the session is let go of once, by its drop.
        let listener = match unsafe { open(c"peer", Z_CONFIG_LISTEN_KEY, &endpoint, limits) } {
            Ok(listener) => listener,
            Err(rc) => panic!("the listener opens on {endpoint}: {rc}"),
        };
        let mut subscriber: z_owned_subscriber_t = unsafe { std::mem::zeroed() };
        // SAFETY: the listener is open; the view borrows a static key.
        unsafe {
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(heard), None, std::ptr::null_mut()),
                Z_OK
            );
            let mut options: z_liveliness_subscriber_options_t = std::mem::zeroed();
            assert_eq!(z_liveliness_subscriber_options_default(&mut options), Z_OK);
            let ke = view(TOKENS);
            assert_eq!(
                z_liveliness_declare_subscriber(
                    z_session_loan(&listener.0),
                    &mut subscriber,
                    z_view_keyexpr_loan(&ke),
                    z_closure_sample_move(&mut closure),
                    &mut options,
                ),
                Z_OK
            );
        }

        let start = Arc::new(Barrier::new(STABLE + CHURNERS));
        let refused = Arc::new(Mutex::new(Vec::new()));
        let stable: Vec<_> = (1..=STABLE)
            .map(|at| {
                let (endpoint, start) = (endpoint.clone(), Arc::clone(&start));
                std::thread::Builder::new()
                    .name(format!("stable-{at}"))
                    .spawn(move || {
                        start.wait();
                        // SAFETY: the session is let go of once, by its drop.
                        unsafe { open(mode(at), Z_CONFIG_CONNECT_KEY, &endpoint, None) }
                    })
                    .expect("a stable session's thread")
            })
            .collect();
        let churners: Vec<_> = (1..=CHURNERS)
            .map(|at| {
                let (endpoint, start) = (endpoint.clone(), Arc::clone(&start));
                let refused = Arc::clone(&refused);
                std::thread::Builder::new()
                    .name(format!("churn-{at}"))
                    .spawn(move || {
                        let key = CString::new(format!("accept/churn/s{at}")).unwrap();
                        start.wait();
                        for cycle in 0..CYCLES {
                            let mode = mode(cycle + 1);
                            let held =
                                Duration::from_millis((10 + (at * 7 + cycle * 13) % 40) as u64);
                            // SAFETY: each session is let go of once, by its drop.
                            if let Err(rc) =
                                unsafe { churn_once(&endpoint, mode, &key, held, cycle % 2 == 0) }
                            {
                                refused
                                    .lock()
                                    .unwrap()
                                    .push(format!("S{at} cycle {cycle} ({mode:?}): {rc}"));
                            }
                        }
                    })
                    .expect("a churning thread")
            })
            .collect();

        let mut sessions = Vec::new();
        for (at, thread) in (1..=STABLE).zip(stable) {
            match thread.join().expect("a stable session's thread returns") {
                Ok(session) => sessions.push(session),
                Err(rc) => refused
                    .lock()
                    .unwrap()
                    .push(format!("D{at} ({:?}): {rc}", mode(at))),
            }
        }
        for thread in churners {
            thread.join().expect("a churning thread returns");
        }
        let refused = refused.lock().unwrap().clone();
        assert!(
            refused.is_empty(),
            "every open succeeds; refused: {refused:?}"
        );
        assert!(
            HEARD.load(Ordering::SeqCst) > 0,
            "CONTROL: the listener heard the churned sessions' tokens"
        );

        let deadline = Instant::now() + KNOWN_WITHIN;
        // SAFETY: every session is open.
        let settled = || unsafe {
            connections(&listener) == STABLE && sessions.iter().all(|s| connections(s) == 1)
        };
        while !settled() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: every session is open.
        let (held, each) = unsafe {
            (
                connections(&listener),
                sessions.iter().map(|s| connections(s)).collect::<Vec<_>>(),
            )
        };
        assert_eq!(held, STABLE, "the listener holds each stable session");
        assert_eq!(
            each,
            vec![1; STABLE],
            "each stable session holds the listener"
        );

        // SAFETY: the subscriber was declared on the open listener.
        assert_eq!(
            unsafe { z_undeclare_subscriber(z_subscriber_move(&mut subscriber)) },
            Z_OK
        );
        drop(sessions);
        drop(listener);
    }
}
