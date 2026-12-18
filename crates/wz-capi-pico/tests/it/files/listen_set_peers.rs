// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session that listens on several addresses (`listen-set`), through the exported doors: its
//! config document names them in `listen/endpoints`, as zenoh's does, or gathers them into one
//! listener entry (`zext/listen-entries`), and a peer dials each. Each link comes up, each peer's
//! puts reach the listener and the listener's reach every peer, and once one peer closes the other
//! goes on exchanging.
//!
//! `world`: two `tcp/` addresses, on sessions of the simulated world (`crate::world`) over the
//! streams of the program's transport (`crate::streams`), each address a listener of the streams,
//! so the outcome is the same on every host. `sockets`: the loopback twin over the host's sockets,
//! a `tcp/` and a `udp/` address, and an entry of two `udp/` addresses.
//!
//! ```text
//! cargo test -p wz-capi-pico --features object-pool,listen-set,app-transport,time-base,session-step,config-drive,udp-listen --test wz_capi_pico_it files::listen_set_peers::
//! ```
//!
//! Every test reads the build's `MAX_LISTENS`: a build that admits one address refuses the
//! document, which is what it asserts there.

#![cfg(all(feature = "listen-set", feature = "link-tcp"))]

use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_pico::config_policy::zext_config_apply_document;
use wz_capi_pico::zid::{z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move, z_config_default,
    z_config_loan_mut, z_declare_subscriber, z_keyexpr_as_view_string, z_loaned_sample_t,
    z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_put, z_sample_keyexpr,
    z_session_loan, z_string_data, z_string_len, z_subscriber_move, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan,
    z_view_string_t, ZResult, Z_OK,
};
use wz_session_core::caps::MAX_LISTENS;

/// The key each peer puts on, which the listener's subscriber hears, and the one the listener
/// puts on, which each peer's hears.
const UP_FIRST: &CStr = c"demo/listen/up/first";
const UP_SECOND: &CStr = c"demo/listen/up/second";
const UP: &CStr = c"demo/listen/up/*";
const DOWN: &CStr = c"demo/listen/down";

/// What a subscriber heard, by the key of each sample.
#[derive(Default)]
struct Heard {
    first: AtomicUsize,
    second: AtomicUsize,
    down: AtomicUsize,
}

impl Heard {
    fn first(&self) -> usize {
        self.first.load(Ordering::SeqCst)
    }

    fn second(&self) -> usize {
        self.second.load(Ordering::SeqCst)
    }

    fn down(&self) -> usize {
        self.down.load(Ordering::SeqCst)
    }
}

/// Count a sample by its key.
unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let heard = &*(ctx as *const Heard);
    let mut view: z_view_string_t = std::mem::zeroed();
    if z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view) != Z_OK {
        return;
    }
    let string = z_view_string_loan(&view);
    let (data, len) = (z_string_data(string), z_string_len(string));
    if data.is_null() {
        return;
    }
    let key = std::slice::from_raw_parts(data as *const u8, len);
    let counter = if key == UP_FIRST.to_bytes() {
        &heard.first
    } else if key == UP_SECOND.to_bytes() {
        &heard.second
    } else if key == DOWN.to_bytes() {
        &heard.down
    } else {
        return;
    };
    counter.fetch_add(1, Ordering::SeqCst);
}

/// The context is the test's, which outlives the subscriber.
unsafe extern "C" fn on_drop(_ctx: *mut c_void) {}

/// A subscriber of `session` on `key` that counts into `heard`, which outlives it.
unsafe fn subscribe(
    session: &z_owned_session_t,
    key: &CStr,
    heard: &Heard,
) -> z_owned_subscriber_t {
    let mut closure = std::mem::zeroed();
    let ctx = core::ptr::from_ref(heard).cast_mut().cast::<c_void>();
    assert_eq!(
        z_closure_sample(&mut closure, Some(on_sample), Some(on_drop), ctx),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    subscriber
}

/// A put of one byte on `key` from `session`.
unsafe fn put(session: &z_owned_session_t, key: &CStr) -> ZResult {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut bytes = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, c"x".as_ptr()), Z_OK);
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        z_bytes_move(&mut bytes),
        std::ptr::null(),
    )
}

unsafe extern "C" fn count_peer(_id: *const z_id_t, context: *mut c_void) {
    (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// How many peers `session` lists (`z_info_peers_zid`).
unsafe fn peers(session: &z_owned_session_t) -> usize {
    let peers = AtomicUsize::new(0);
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_zid(
            &mut closure,
            Some(count_peer),
            None,
            core::ptr::from_ref(&peers).cast_mut().cast::<c_void>(),
        ),
        Z_OK
    );
    let _ = z_info_peers_zid(z_session_loan(session), z_closure_zid_move(&mut closure));
    peers.load(Ordering::SeqCst)
}

/// A config at its defaults that `document` states, or the code the document door refused it
/// with.
unsafe fn config_of(document: &str) -> Result<z_owned_config_t, ZResult> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let text = CString::new(document).expect("no NUL in a document");
    match zext_config_apply_document(z_config_loan_mut(&mut cfg), text.as_ptr()) {
        Z_OK => Ok(cfg),
        refused => {
            wz_capi_pico::z_config_drop(wz_capi_pico::z_config_move(&mut cfg));
            Err(refused)
        }
    }
}

/// The listen list `first` and `second`, each an entry of its own, as zenoh's document states
/// it.
fn two_entries(first: &str, second: &str) -> String {
    format!(r#"{{ mode: "peer", listen: {{ endpoints: ["{first}", "{second}"] }} }}"#)
}

/// The listen list of `first` alone, and an entry that gathers `second` under it, its
/// handshakes one at a time.
fn one_entry(first: &str, second: &str) -> String {
    format!(
        r#"{{ mode: "peer", listen: {{ endpoints: ["{first}"] }},
             zext: {{ "listen-entries": [
                 {{ endpoint: "{first}", binds: ["{second}"], "accept-pending": 1 }}
             ] }} }}"#
    )
}

/// The in-process world.
#[cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
mod world {
    use super::*;
    use crate::streams::Streams;
    use crate::world::{Node, World};
    use wz_capi_pico::Z_CONFIG_CONNECT_KEY;

    /// A peer of `world` that dials `locator` over `streams`.
    unsafe fn dialler(world: &World, streams: &std::sync::Arc<Streams>, locator: &CStr) -> Node {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        streams
            .open_with(world, &mut cfg, &[(Z_CONFIG_CONNECT_KEY, locator)])
            .expect("the dialler opens")
    }

    /// Put on `key` from `from` every 20 ms of the world's time until `heard` moves past
    /// `before`.
    unsafe fn until_heard(
        world: &World,
        what: &str,
        from: &Node,
        key: &CStr,
        heard: impl Fn() -> usize,
        before: usize,
    ) {
        world.every_until(
            what,
            20,
            || assert_eq!(put(from, key), Z_OK, "the put is taken"),
            || heard() > before,
        );
    }

    /// A listener of the listen list `document` states, whose two addresses `Streams::at` 7447
    /// and 7448 name, and a peer dialling each: both links come up and the listener lists both
    /// peers; each peer's puts reach the listener and the listener's reach each peer; once the
    /// first peer closes, the listener holds the second's link alone and the two go on
    /// exchanging.
    unsafe fn two_peers_exchange(document: &str) {
        let _program = crate::programs::admit();
        let world = World::new();
        let streams = Streams::new();
        let mut cfg = match config_of(document) {
            Ok(cfg) => cfg,
            Err(refused) => {
                assert!(MAX_LISTENS < 2, "the document is refused: {refused}");
                return;
            }
        };
        assert!(
            MAX_LISTENS >= 2,
            "a build of one address refuses the document"
        );
        streams.carry(&mut cfg);
        let listener = world
            .open(&mut cfg)
            .expect("the listener opens on both addresses");
        let first = dialler(&world, &streams, &Streams::at(7447));
        let second = dialler(&world, &streams, &Streams::at(7448));
        world.until("the listener holds a link to each peer", || {
            world.faces_up(&listener) == 2
        });
        assert_eq!(peers(&listener), 2, "the listener lists both peers");

        let up = Heard::default();
        let down_first = Heard::default();
        let down_second = Heard::default();
        let mut up_subscriber = subscribe(&listener, UP, &up);
        let mut first_subscriber = subscribe(&first, DOWN, &down_first);
        let mut second_subscriber = subscribe(&second, DOWN, &down_second);
        until_heard(
            &world,
            "the first peer's put",
            &first,
            UP_FIRST,
            || up.first(),
            0,
        );
        until_heard(
            &world,
            "the second peer's put",
            &second,
            UP_SECOND,
            || up.second(),
            0,
        );
        world.every_until(
            "the listener's put at each peer",
            20,
            || assert_eq!(put(&listener, DOWN), Z_OK),
            || down_first.down() > 0 && down_second.down() > 0,
        );

        z_undeclare_subscriber(z_subscriber_move(&mut first_subscriber));
        world.close(first);
        world.until("the listener lets the first peer's link go", || {
            world.faces_up(&listener) == 1
        });
        assert_eq!(peers(&listener), 1, "the second peer stays");
        let (heard_up, heard_down) = (up.second(), down_second.down());
        until_heard(
            &world,
            "the second peer's put after the close",
            &second,
            UP_SECOND,
            || up.second(),
            heard_up,
        );
        until_heard(
            &world,
            "the listener's put after the close",
            &listener,
            DOWN,
            || down_second.down(),
            heard_down,
        );

        z_undeclare_subscriber(z_subscriber_move(&mut second_subscriber));
        z_undeclare_subscriber(z_subscriber_move(&mut up_subscriber));
        world.close(second);
        world.close(listener);
    }

    /// Two addresses of zenoh's listen list, each an entry of its own taking from the session's
    /// handshakes. Turned red by an open that binds the list's first address alone, or refuses
    /// a second as zenoh-pico does (`crate::session::read_open`).
    #[test]
    fn a_peer_on_each_address_of_the_list_exchanges_with_the_listener() {
        unsafe { two_peers_exchange(&two_entries("tcp/192.0.2.1:7447", "tcp/192.0.2.1:7448")) };
    }

    /// The same two addresses gathered into one entry of one handshake at a time: its two links
    /// come up one after the other. Turned red by a bind of the entry handed no port
    /// (`unicast_endpoints`), or a second handshake of the entry never taken.
    #[test]
    fn a_peer_on_each_address_of_one_entry_exchanges_with_the_listener() {
        unsafe { two_peers_exchange(&one_entry("tcp/192.0.2.1:7447", "tcp/192.0.2.1:7448")) };
    }
}

/// The loopback twin over the host's sockets, each session driving itself.
#[cfg(all(
    feature = "os-host",
    feature = "multi-thread",
    feature = "link-udp",
    feature = "udp-listen"
))]
mod sockets {
    use super::*;
    use std::time::{Duration, Instant};
    use wz_capi_pico::{
        z_close, z_config_move, z_open, z_session_drop, z_session_loan_mut, z_session_move,
        zp_config_insert, Z_CONFIG_CONNECT_KEY,
    };
    use wz_host_test_support::free_port;

    /// How long the sessions are given to open, find each other and carry a put.
    const BOUND: Duration = Duration::from_secs(20);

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

    /// As `world::two_peers_exchange`, over the host's sockets: a listener of `document`'s
    /// listen list and a peer dialling each of `first` and `second`.
    unsafe fn two_peers_exchange(document: &str, first: &str, second: &str) {
        let _program = crate::programs::admit();
        let cfg = match config_of(document) {
            Ok(cfg) => cfg,
            Err(refused) => {
                assert!(MAX_LISTENS < 2, "the document is refused: {refused}");
                return;
            }
        };
        assert!(
            MAX_LISTENS >= 2,
            "a build of one address refuses the document"
        );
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
        let first = format!("tcp/127.0.0.1:{}", free_port());
        let second = format!("udp/127.0.0.1:{}", free_port());
        unsafe { two_peers_exchange(&two_entries(&first, &second), &first, &second) };
    }

    /// One entry of two `udp/` addresses, a peer on each: the entry's sockets share the session's
    /// book of datagram peers, each link the socket's it was taken on. Turned red by a bind of
    /// the entry handed no port, or a datagram of the second socket read as the first's.
    #[test]
    fn an_entry_of_two_udp_addresses_holds_a_peer_on_each() {
        let first = format!("udp/127.0.0.1:{}", free_port());
        let second = format!("udp/127.0.0.1:{}", free_port());
        unsafe { two_peers_exchange(&one_entry(&first, &second), &first, &second) };
    }
}
