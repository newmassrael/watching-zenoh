// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A router and a peer of this library that are nodes (`router-node`) forward between a client of
//! this library and a stock zenohd.
//!
//! The engine's `roles::a_router_hands_what_one_client_puts_to_the_other` holds a node between two
//! clients of this library, which is wz agreeing with itself. Here the far side is a genuine zenohd,
//! which a program that replaces a zenoh node meets: the node is a router to it (a link of two
//! routers carries the link-state a router speaks), or a peer that dials it and relays its own
//! clients.
//!
//! Nothing here scouts, each client dials one endpoint, and each leg asserts the one link its ends
//! hold, so a put that arrived crossed the node and the zenohd.
//!
//! The placement of a remote is not compared with a stock gateway's: a zenohd is a router, which the
//! preset places in the north of a peer. What [`a_stock_peer_in_the_south`] holds is that a stock
//! remote placed in the south is carried.
//!
//! `#[ignore]` (binary-dep e2e): needs `target/zenohd/zenohd` (set `WZ_ZENOHD_BIN` or run
//! `scripts/build-zenohd.sh`). Run via Layer Z / `--ignored`. This file is in wz-capi-c because
//! wz-capi-c is no dependency of `wz-integration-tests`, whose zenoh-pico has its symbols.

use std::ffi::c_void;

use wz_capi_c::abi::{
    z_loaned_query_t, z_moved_closure_query_t, z_moved_querier_t, z_moved_queryable_t,
    z_owned_closure_query_t, z_owned_querier_t, z_owned_queryable_t, z_owned_session_t,
};
use wz_capi_c::matching::{z_matching_status_t, z_querier_get_matching_status};
use wz_capi_c::querier::{z_declare_querier, z_querier_drop, z_querier_loan};
use wz_capi_c::query::{z_closure_query, z_declare_queryable, z_queryable_drop};
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::z_session_loan;
use wz_host_test_support::dial_back::spawn_up;
use wz_host_test_support::stall::until;

use crate::node::{only_link, south_of_clients, Between, Key, Publisher, HERE};
use crate::place::Place;
use crate::session::{a_put_crosses, dialled, listening, locator_of, open, subscriber, zid_of};
use crate::stock::{example, Said};

const KEY: &str = "wz/router-node/zenohd";

/// A client of a node that states `node` and a client of the zenohd it dials hear each other's puts,
/// and neither holds a link past the one it dialled.
fn the_client_of_each_hears_the_other(node: &[(&'static str, String)]) {
    let between = Between::open(node);
    let at_the_node = dialled(&locator_of(&between.node), &[]);
    a_put_crosses(&at_the_node, &between.beyond, KEY, 1);
    a_put_crosses(&between.beyond, &at_the_node, KEY, 2);
    let node = zid_of(&between.node);
    assert_eq!(only_link(&at_the_node), node);
    assert_ne!(only_link(&between.beyond), node, "a client of the zenohd");
}

/// A router of this library and a zenohd are two routers with one link between them. Turned red by a
/// router that forwards nothing between its faces: the test then waits for the put.
#[test]
#[ignore = "binary-dep e2e (a router opened through z_open beside a real zenohd); Layer Z runs via --ignored"]
fn a_router_node_and_a_zenohd_forward_between_the_clients_of_each() {
    the_client_of_each_hears_the_other(&[("mode", "\"router\"".to_owned())]);
}

/// A peer of this library dials a zenohd as its router, and relays the clients of the south it keeps.
/// Turned red by a peer that keeps no south: it relays nothing.
#[test]
#[ignore = "binary-dep e2e (a peer node opened through z_open beside a real zenohd); Layer Z runs via --ignored"]
fn a_peer_node_that_keeps_a_south_relays_between_its_client_and_zenohd() {
    the_client_of_each_hears_the_other(&[south_of_clients()]);
}

/// A querier, let go of when this is dropped.
struct Querier(z_owned_querier_t);

impl Querier {
    fn of(session: &z_owned_session_t, key: &str) -> Self {
        let key = Key::of(key);
        // SAFETY: the querier is a local the door writes, and the session and the key stand for the
        // call.
        unsafe {
            let mut declared: z_owned_querier_t = std::mem::zeroed();
            let session = z_session_loan(session);
            let none = std::ptr::null_mut();
            let answered = z_declare_querier(session, &mut declared, key.loan(), none);
            assert_eq!(answered, Z_OK);
            Self(declared)
        }
    }

    fn matches(&self) -> bool {
        // SAFETY: the querier is live, and the status is a local the door writes.
        unsafe {
            let mut status: z_matching_status_t = std::mem::zeroed();
            let answered = z_querier_get_matching_status(z_querier_loan(&self.0), &mut status);
            assert_eq!(answered, Z_OK);
            status.matching
        }
    }
}

impl Drop for Querier {
    fn drop(&mut self) {
        // SAFETY: the querier this owns, let go of once.
        unsafe { z_querier_drop((&raw mut self.0).cast::<z_moved_querier_t>()) };
    }
}

/// A queryable that answers nothing, undeclared when this is dropped: a querier matches the
/// declaration.
struct Queryable(z_owned_queryable_t);

unsafe extern "C" fn answer_nothing(_query: *mut z_loaned_query_t, _context: *mut c_void) {}

impl Queryable {
    fn of(session: &z_owned_session_t, key: &str) -> Self {
        let key = Key::of(key);
        // SAFETY: the closure and the queryable are locals the doors write and are handed on by
        // move, and the session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_query_t = std::mem::zeroed();
            z_closure_query(
                &mut closure,
                Some(answer_nothing),
                None,
                std::ptr::null_mut(),
            );
            let mut declared: z_owned_queryable_t = std::mem::zeroed();
            let answered = z_declare_queryable(
                z_session_loan(session),
                &mut declared,
                key.loan(),
                (&raw mut closure).cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            );
            assert_eq!(answered, Z_OK);
            Self(declared)
        }
    }
}

impl Drop for Queryable {
    fn drop(&mut self) {
        // SAFETY: the queryable this owns, let go of once.
        unsafe { z_queryable_drop((&raw mut self.0).cast::<z_moved_queryable_t>()) };
    }
}

/// The publishers and the querier of a peer below a zenohd learn of what a client beyond it
/// declares, each of its own key and kind alone. A zenohd tells a peer below it a declaration only
/// for an interest the peer declared, and the publishers and the querier are declared first, so each
/// is told by its own. The client's declarations are told in the order it made them, so once the
/// last is known what the one before it did not match is matched by nothing. Turned red by a
/// publisher, or a querier, that declares no interest: the test then waits for its match.
#[test]
#[ignore = "binary-dep e2e (a peer node's matching below a real zenohd); Layer Z runs via --ignored"]
fn a_node_below_a_zenohd_learns_of_the_subscriber_and_queryable_beyond_it() {
    const ELSEWHERE: &str = "wz/router-node/elsewhere";

    let between = Between::open(&[south_of_clients()]);
    let publisher = Publisher::of(&between.node, KEY);
    let apart = Publisher::of(&between.node, ELSEWHERE);
    let querier = Querier::of(&between.node, KEY);

    let _elsewhere = subscriber(&between.beyond, ELSEWHERE);
    until("the subscriber of the other key", || apart.matches());
    assert!(!publisher.matches(), "a subscriber of another key");
    assert!(!querier.matches(), "nothing answers yet");

    let _subscriber = subscriber(&between.beyond, KEY);
    until("the subscriber beyond the zenohd", || publisher.matches());
    assert!(!querier.matches(), "a subscriber answers no query");

    let _queryable = Queryable::of(&between.beyond, KEY);
    until("the queryable beyond the zenohd", || querier.matches());
}

/// The advanced publisher, the advanced subscriber and the group of a peer node, with the other end
/// a client beyond the zenohd: a put, the cache's query and its replies, the `@adv` token, the
/// group's events and the record of a member all cross a genuine router's tables.
#[cfg(all(
    feature = "advanced",
    feature = "group",
    not(feature = "zenoh-c-no-unstable-api")
))]
mod advanced_and_group {
    use super::*;

    use std::ffi::CString;

    use wz_capi_c::abi::{
        z_moved_bytes_t, z_moved_closure_sample_t, z_owned_bytes_t, z_owned_session_t as Session,
    };
    use wz_capi_c::advanced::{
        ze_advanced_publisher_loan, ze_advanced_publisher_options_default,
        ze_advanced_publisher_options_t, ze_advanced_publisher_put,
        ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        ze_declare_advanced_publisher, ze_declare_advanced_subscriber,
        ze_moved_advanced_publisher_t, ze_moved_advanced_subscriber_t,
        ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
    };
    use wz_capi_c::bytes::z_bytes_copy_from_str;

    use crate::group::{Beacon, Joined};
    use crate::session::Heard;

    const ADVANCED: &str = "wz/router-node/zenohd/advanced";

    /// An advanced publisher of [`ADVANCED`] that keeps its last eight samples, numbers them and
    /// has a token that names it.
    struct Keeps(ze_owned_advanced_publisher_t);

    impl Keeps {
        fn on(session: &Session) -> Self {
            let key = Key::of(ADVANCED);
            // SAFETY: the options and the publisher are locals the doors write, and the session and
            // the key stand for the call.
            unsafe {
                let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
                ze_advanced_publisher_options_default(&mut options);
                options.cache.is_enabled = true;
                options.cache.max_samples = 8;
                options.sample_miss_detection.is_enabled = true;
                options.publisher_detection = true;
                let mut declared: ze_owned_advanced_publisher_t = std::mem::zeroed();
                let answered = ze_declare_advanced_publisher(
                    z_session_loan(session),
                    &mut declared,
                    key.loan(),
                    &mut options,
                );
                assert_eq!(answered, Z_OK);
                Self(declared)
            }
        }

        fn put(&self, len: usize) {
            let text = CString::new("p".repeat(len)).unwrap();
            // SAFETY: the payload is a local moved in, and the publisher is live.
            unsafe {
                let mut payload: z_owned_bytes_t = std::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
                let answered = ze_advanced_publisher_put(
                    ze_advanced_publisher_loan(&self.0),
                    (&raw mut payload).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                );
                assert_eq!(answered, Z_OK);
            }
        }
    }

    impl Drop for Keeps {
        fn drop(&mut self) {
            let moved = (&raw mut self.0).cast::<ze_moved_advanced_publisher_t>();
            // SAFETY: the publisher this owns, undeclared once.
            unsafe { ze_undeclare_advanced_publisher(moved) };
        }
    }

    /// An advanced subscriber of [`ADVANCED`] that asks each publisher it learns of for its
    /// history.
    struct Replays {
        heard: Heard,
        declared: ze_owned_advanced_subscriber_t,
    }

    impl Replays {
        fn on(session: &Session) -> Self {
            let key = Key::of(ADVANCED);
            let heard = Heard::default();
            let mut closure = heard.closure();
            // SAFETY: the options, the closure and the subscriber are locals the doors write or are
            // handed by move, and the session and the key stand for the call.
            unsafe {
                let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
                ze_advanced_subscriber_options_default(&mut options);
                options.history.is_enabled = true;
                options.history.detect_late_publishers = true;
                let mut declared: ze_owned_advanced_subscriber_t = std::mem::zeroed();
                let answered = ze_declare_advanced_subscriber(
                    z_session_loan(session),
                    &mut declared,
                    key.loan(),
                    (&raw mut closure).cast::<z_moved_closure_sample_t>(),
                    &mut options,
                );
                assert_eq!(answered, Z_OK);
                Self { heard, declared }
            }
        }
    }

    impl Drop for Replays {
        fn drop(&mut self) {
            let moved = (&raw mut self.declared).cast::<ze_moved_advanced_subscriber_t>();
            // SAFETY: the subscriber this owns, undeclared once.
            unsafe { ze_undeclare_advanced_subscriber(moved) };
        }
    }

    /// A subscriber of `reads` hears the three samples a publisher of `owns` put before it was
    /// declared, each once and in their order, and then what is put after.
    fn the_history_and_what_follows_it_arrive(owns: &Session, reads: &Session) {
        let publisher = Keeps::on(owns);
        for len in 1..=3 {
            publisher.put(len);
        }
        let subscriber = Replays::on(reads);
        until("the publisher's history", || {
            subscriber.heard.lens().len() >= 3
        });
        assert_eq!(subscriber.heard.lens(), [1, 2, 3]);
        until("a put behind the history", || {
            publisher.put(4);
            subscriber.heard.lens().contains(&4)
        });
    }

    /// Turned red by a node whose cache answers no query: the test then waits for the history.
    #[test]
    #[ignore = "binary-dep e2e (a node's advanced publisher below a real zenohd); Layer Z runs via --ignored"]
    fn the_cache_of_a_nodes_advanced_publisher_crosses_a_zenohd_to_a_client() {
        let between = Between::open(&[south_of_clients()]);
        the_history_and_what_follows_it_arrive(&between.node, &between.beyond);
        between.meet_at_the_zenohd_alone();
    }

    /// Turned red by a node whose query reaches no face: the test then waits for the history.
    #[test]
    #[ignore = "binary-dep e2e (a node's advanced subscriber below a real zenohd); Layer Z runs via --ignored"]
    fn a_nodes_advanced_subscriber_replays_the_history_of_a_client_beyond_a_zenohd() {
        let between = Between::open(&[south_of_clients()]);
        the_history_and_what_follows_it_arrive(&between.beyond, &between.node);
        between.meet_at_the_zenohd_alone();
    }

    /// A node and a client beyond the zenohd that join one group each come to hold the other: the
    /// events travel on the group's key, and the record of a member known by its keep-alive alone
    /// is asked for. Turned red by a member that answers no query for its record.
    #[test]
    #[ignore = "binary-dep e2e (a node's group below a real zenohd); Layer Z runs via --ignored"]
    fn a_node_and_a_client_beyond_a_zenohd_find_each_other_in_a_group() {
        const GROUP: &str = "wz/router-node/zenohd/group";
        const NODE: &str = "a-node";
        const CLIENT: &str = "z-client";

        let between = Between::open(&[south_of_clients()]);
        let node = Joined::by(&between.node, GROUP, NODE, Beacon::Often);
        let client = Joined::by(&between.beyond, GROUP, CLIENT, Beacon::Often);
        for member in [&node, &client] {
            until("a member to find the other", || {
                member.ids() == [NODE, CLIENT]
            });
        }
        between.meet_at_the_zenohd_alone();
    }
}

/// A stock peer a node dials and places in a subregion of its south.
mod a_stock_peer_in_the_south {
    use super::*;

    /// The south of the node: the stock peer by its zid, any other peer by its role.
    const SOUTH: &str = r#"{ south: [ { filters: [ { zids: ["a1b2c1"] } ] },
                                       { filters: [ { modes: ["peer"] } ] } ] }"#;

    /// What the stock publisher prints when it learns of the first subscriber it reaches.
    // barrier-origin: zenoh "Publisher has matching subscribers." -- `examples/examples/z_pub.rs` @ `Publisher has matching subscribers.`
    const MATCHES: &str = "Publisher has matching subscribers.";

    /// The pinned zenoh's `z_pub` and a peer of this library listen, both with gossip off, and a peer
    /// node that accepts no session dials the two and places each in a subregion of its south. The
    /// put of the stock peer reaches the subscriber of the other, which holds no link but the node's,
    /// and the stock publisher is told of that subscriber, which only the node can tell it. Turned
    /// red by a node that keeps no south: it relays nothing between its peers.
    #[test]
    #[ignore = "binary-dep e2e (a stock peer in the south of a node opened through z_open); Layer Z runs via --ignored"]
    fn a_peer_node_carries_the_put_of_a_stock_peer_it_placed_in_its_south() {
        let at = Place::new();
        let mut publisher = example(
            "WZ_ZENOH_CORE_EXAMPLES_DIR",
            "zenoh_z_pub",
            &[
                "--mode",
                "peer",
                "-l",
                &at.locator(),
                "--cfg",
                "id:\"a1b2c1\"",
                "--cfg",
                "scouting/gossip/enabled:false",
                "-k",
                KEY,
                "--add-matching-listener",
            ],
        );
        let mut publisher = spawn_up("the stock publisher", &mut publisher);
        let mut said = Said::by(publisher.child_mut());

        let quiet = ("scouting/gossip/enabled", "false".to_owned());
        let taker = listening(HERE, std::slice::from_ref(&quiet));
        let subscriber = subscriber(&taker, KEY);
        let (code, node) = open(&[
            ("mode", "\"peer\"".to_owned()),
            quiet,
            ("listen/endpoints", "[]".to_owned()),
            (
                "connect/endpoints",
                format!("[{:?}, {:?}]", at.locator(), locator_of(&taker)),
            ),
            ("gateway", SOUTH.to_owned()),
        ]);
        assert_eq!(code, Z_OK, "the node opens");

        said.until_said(MATCHES);
        until("the stock publisher's put", || {
            !subscriber.lens().is_empty()
        });
        assert_eq!(only_link(&taker), zid_of(&node));
    }
}
