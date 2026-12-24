// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session that listens on several addresses (`listen-set`) over the host's sockets on the
//! loopback, each session driving itself: a `tcp/` and a `udp/` address of zenoh's listen list,
//! and an entry of two `udp/` addresses (`zext/listen-entries`), a peer dialling each. The twin of
//! `listen_set_peers`, whose doors' helpers it reads; here the host's sockets of each kind, and
//! the datagram sockets of one entry sharing the session's book of peers, are the subject.
//!
//! ```text
//! cargo test -p wz-capi-pico --features object-pool,listen-set,udp-listen --test wz_capi_pico_it files::listen_set_sockets::
//! ```
//!
//! Every test reads the build's `MAX_LISTENS`: a build that admits one address refuses the
//! document, which is what it asserts there.

#![cfg(all(
    feature = "listen-set",
    feature = "link-tcp",
    feature = "os-host",
    feature = "multi-thread",
    feature = "link-udp",
    feature = "udp-listen"
))]

use std::ffi::CString;
use std::time::{Duration, Instant};

use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, z_subscriber_move,
    z_undeclare_subscriber, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_OK,
};
use wz_host_test_support::free_port;

use super::listen_set_peers::{
    config_admitted, one_entry, peers, put, subscribe, two_entries, Heard, DOWN, UP, UP_FIRST,
    UP_SECOND,
};

/// How long the sessions are given to open, find each other, carry a put and let a peer go: past
/// the two leases of 10 s at most a listener holds a datagram peer for, whose close says nothing on
/// its link, as zenoh-pico's.
const BOUND: Duration = Duration::from_secs(60);

/// An open session, closed and let go of once, when dropped.
struct Session(z_owned_session_t);

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the handle is live: only an open that answered `Z_OK` makes one.
        unsafe {
            let _ = z_close(z_session_loan_mut(&mut self.0), std::ptr::null());
            z_session_drop(z_session_move(&mut self.0));
        }
    }
}

/// A session opened from `cfg`.
unsafe fn open(mut cfg: z_owned_config_t) -> Session {
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK,
        "the session opens"
    );
    Session(session)
}

/// A peer that dials `endpoint`, dialled again until it opens or the bound passes.
unsafe fn dialler(endpoint: &str) -> Session {
    let endpoint = CString::new(endpoint).expect("no NUL in an endpoint");
    let deadline = Instant::now() + BOUND;
    loop {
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
        let mut session: z_owned_session_t = std::mem::zeroed();
        match z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) {
            Z_OK => return Session(session),
            refused => assert!(
                Instant::now() < deadline,
                "the dial of {endpoint:?} never opened: {refused}"
            ),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether `done` holds by the bound, `act` done first and again every 25 ms.
fn until(what: &str, mut act: impl FnMut(), done: impl Fn() -> bool) {
    let deadline = Instant::now() + BOUND;
    while !done() {
        assert!(Instant::now() < deadline, "STALL: {what} within {BOUND:?}");
        act();
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// As `listen_set_peers`'s exchange of two peers, over the host's sockets: a listener of `document`'s
/// listen list and a peer dialling each of `first` and `second`.
unsafe fn two_peers_exchange(document: &str, first: &str, second: &str) {
    let _program = crate::programs::admit();
    let Some(cfg) = config_admitted(document) else {
        return;
    };
    let listener = open(cfg);
    let up = Heard::default();
    let mut up_subscriber = subscribe(&listener.0, UP, &up);
    let first = dialler(first);
    let second = dialler(second);
    until(
        "the listener lists both peers",
        || {},
        || peers(&listener.0) == 2,
    );

    let down_first = Heard::default();
    let down_second = Heard::default();
    let mut first_subscriber = subscribe(&first.0, DOWN, &down_first);
    let mut second_subscriber = subscribe(&second.0, DOWN, &down_second);
    until(
        "the first peer's put",
        || {
            let _ = put(&first.0, UP_FIRST);
        },
        || up.first() > 0,
    );
    until(
        "the second peer's put",
        || {
            let _ = put(&second.0, UP_SECOND);
        },
        || up.second() > 0,
    );
    until(
        "the listener's put at each peer",
        || {
            let _ = put(&listener.0, DOWN);
        },
        || down_first.down() > 0 && down_second.down() > 0,
    );

    z_undeclare_subscriber(z_subscriber_move(&mut first_subscriber));
    drop(first);
    until(
        "the listener lets the first peer go",
        || {},
        || peers(&listener.0) == 1,
    );
    let (heard_up, heard_down) = (up.second(), down_second.down());
    until(
        "the second peer's put after the close",
        || {
            let _ = put(&second.0, UP_SECOND);
        },
        || up.second() > heard_up,
    );
    until(
        "the listener's put after the close",
        || {
            let _ = put(&listener.0, DOWN);
        },
        || down_second.down() > heard_down,
    );

    z_undeclare_subscriber(z_subscriber_move(&mut second_subscriber));
    z_undeclare_subscriber(z_subscriber_move(&mut up_subscriber));
    drop(second);
    drop(listener);
}

/// A `tcp/` and a `udp/` address of one listen list, a peer on each. Turned red by an
/// open that binds the list's first address alone, or a datagram port of the list laid out
/// as a stream's (`Counted::of`).
#[test]
fn a_tcp_and_a_udp_address_each_hold_a_peer() {
    let _program = crate::programs::admit_sessions(3);
    let first = format!("tcp/127.0.0.1:{}", free_port());
    let second = format!("udp/127.0.0.1:{}", free_port());
    unsafe { two_peers_exchange(&two_entries(&first, &second), &first, &second) };
}

/// One entry of two `udp/` addresses, a peer on each: the entry's sockets share the session's
/// book of datagram peers, each link the socket's it was taken on. Turned red by a bind of
/// the entry handed no port, or a datagram of the second socket read as the first's.
#[test]
fn an_entry_of_two_udp_addresses_holds_a_peer_on_each() {
    let _program = crate::programs::admit_sessions(3);
    let first = format!("udp/127.0.0.1:{}", free_port());
    let second = format!("udp/127.0.0.1:{}", free_port());
    unsafe { two_peers_exchange(&one_entry(&first, &second), &first, &second) };
}
