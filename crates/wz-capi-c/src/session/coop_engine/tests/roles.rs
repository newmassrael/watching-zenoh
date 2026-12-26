// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session is by the role and the endpoints its config states: whether its open answers, and
//! whom it serves. The sessions meet in the simulated world (`crate::sim_world`), and one that
//! names no endpoint is opened in it over no transport.

#[cfg(feature = "router-node")]
use super::pair::two_clients_of;
use super::pair::{met, publisher_of, subscriber_of, undeclare_publisher, undeclare_subscriber};
use super::pair::{Sender, BOTH_PATHS};
use super::*;
use std::sync::atomic::Ordering::SeqCst;

use crate::sim_world::World;

const ON: &str = "wz/coop/roles/told";

/// A south kept apart by the role of what dials in.
const SOUTH_OF_PEERS: &str = r#"{ south: [ { filters: [ { modes: ["peer"] } ] } ] }"#;

/// How many of one put by `from` on [`ON`] a subscriber of `to` is handed, each step carried through
/// before the next.
#[cfg(feature = "router-node")]
fn crossing(world: &World, from: &z_owned_session_t, to: &z_owned_session_t) -> usize {
    let heard: &'static Heard = Box::leak(Box::default());
    let subscriber = subscriber_of(to, ON, heard);
    world.turns_to_rest();
    let sender = Sender::new(from, BOTH_PATHS[0], ON);
    sender.put(5);
    world.turns_to_rest();
    sender.end();
    undeclare_subscriber(subscriber);
    world.turns_to_rest();
    heard.samples.load(SeqCst)
}

/// The entries of a node of `mode` that listens on the world's first locator, and `more`.
fn listening_as(mode: &str, more: &[(&'static str, String)]) -> Vec<(&'static str, String)> {
    let mut entries = vec![
        ("mode", format!("\"{mode}\"")),
        ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
    ];
    entries.extend_from_slice(more);
    entries
}

/// The roles a session may have with nothing to dial: a peer's, and a router's where the build has
/// one.
#[cfg(all(
    feature = "time-base",
    any(feature = "local-subscriber", not(feature = "listen-in-background"))
))]
const THAT_DIAL_NOBODY: &[&str] = if cfg!(feature = "router-node") {
    &["peer", "router"]
} else {
    &["peer"]
};

/// A peer or a router that states no endpoint opens under the `listen-in-background` policy, alone,
/// and hears its own puts, as zenoh starts one. Turned red by an open refused for want of an
/// endpoint.
#[cfg(all(
    feature = "listen-in-background",
    feature = "local-subscriber",
    feature = "time-base"
))]
#[test]
fn a_peer_or_a_router_that_states_no_endpoint_opens_alone_and_hears_itself() {
    for mode in THAT_DIAL_NOBODY {
        // The router's open is held its delay, whatever it found: each look is a tenth of it.
        let world = World::timed_by_looks(50);
        let (code, session) = world.open_apart(&[
            ("mode", format!("\"{mode}\"")),
            ("listen/endpoints", "[]".to_owned()),
        ]);
        assert_eq!(code, Z_OK, "{mode}");
        let heard: &'static Heard = Box::leak(Box::default());
        let subscriber = subscriber_of(&session, ON, heard);
        let sender = Sender::new(&session, BOTH_PATHS[0], ON);
        sender.put(5);
        assert_eq!(heard.samples.load(SeqCst), 1, "{mode}: inside the call");
        sender.end();
        undeclare_subscriber(subscriber);
        world.end([session]);
    }
}

/// A peer or a router with nothing to listen on, dial or scout, in a build without the
/// `listen-in-background` policy, ends its open with `Z_ENETWORK`, as zenoh-pico's open fails when
/// it is left with nothing to open (`vendor/zenoh-pico/src/net/session.c` @
/// `_Z_ERROR("Failed to establish primary transport via listen or connect locators");`). Turned red
/// by an open that starts it alone, a session no node can reach.
#[cfg(all(feature = "time-base", not(feature = "listen-in-background")))]
#[test]
fn a_peer_or_a_router_with_nothing_to_open_ends_its_open_without_listen_in_background() {
    for mode in THAT_DIAL_NOBODY {
        let world = World::timed_by_looks(50);
        let (code, refused) = world.open_apart(&[
            ("mode", format!("\"{mode}\"")),
            ("listen/endpoints", "[]".to_owned()),
        ]);
        assert_eq!(code, crate::result::Z_ENETWORK, "{mode}");
        world.end([refused]);
    }
}

/// A client with nothing to dial fails its open whether or not it states a listener, as zenoh's
/// `start_client` bails once scouting is off and no peer is stated. Turned red by a client that
/// opens on its listener alone.
#[test]
fn a_client_with_nothing_to_dial_fails_its_open_listener_or_not() {
    let world = World::new();
    let (code, listening) = world.open(&listening_as("client", &[]));
    assert_eq!(code, crate::result::Z_ENETWORK, "a client with a listener");
    let (code, bare) = world.open_apart(&[("mode", "\"client\"".to_owned())]);
    assert_eq!(code, crate::result::Z_ENETWORK, "a client with no endpoint");
    world.end([listening, bare]);
}

/// A build without `router-node` has no router to open and no south to keep apart: the role and the
/// `gateway` are each refused (`Z_EINVAL`), and not opened as a session that announces them and
/// forwards nothing. The CONTROLs are a peer of the same document, and one that states the preset.
/// Turned red by an open that drops either.
#[cfg(not(feature = "router-node"))]
#[test]
fn a_build_without_the_router_node_refuses_a_router_and_a_south_of_its_own() {
    // A router stamps by default, which a build without a clock refuses first.
    let unstamped = ("timestamping/enabled", "false".to_owned());
    let south = ("gateway", SOUTH_OF_PEERS.to_owned());
    let preset = ("gateway", r#"{ south: "auto" }"#.to_owned());
    for (mode, more, answers) in [
        ("router", vec![unstamped.clone()], Z_EINVAL),
        ("peer", vec![unstamped], Z_OK),
        ("peer", vec![south], Z_EINVAL),
        ("peer", vec![preset], Z_OK),
    ] {
        let world = World::new();
        let (code, session) = world.open(&listening_as(mode, &more));
        assert_eq!(code, answers, "{mode} with {more:?}");
        world.end([session]);
    }
}

/// A peer or a router that keeps a south apart, or states the preset, is a session with an id of
/// its own, open until it is closed. Turned red by a session of a node whose id or whose closing is
/// not answered.
#[cfg(feature = "router-node")]
#[test]
fn a_peer_or_a_router_that_keeps_a_south_of_its_own_is_a_session() {
    for mode in ["peer", "router"] {
        for gateway in [SOUTH_OF_PEERS, r#"{ south: "auto" }"#] {
            let world = World::new();
            let mut session = world.opened(
                &listening_as(mode, &[("gateway", gateway.to_owned())]),
                gateway,
            );
            let closed = |session: &z_owned_session_t| {
                // SAFETY: a session of the test's, live for the call.
                unsafe { z_session_is_closed(z_session_loan(session)) }
            };
            // SAFETY: as above.
            let id = unsafe { crate::zid::z_info_zid(z_session_loan(&*session)) }.id;
            assert_ne!(id, [0; 16], "{mode}: {gateway}");
            assert!(!closed(&session), "{mode}: {gateway}");
            assert_eq!(world.close(&mut session), Z_OK, "{mode}: {gateway}");
            assert!(closed(&session), "{mode}: {gateway}");
            world.end([session]);
        }
    }
}

/// A client that names no router scouts for one, which no node that keeps a south apart does: it is
/// refused by the key. Turned red by a client opened with a south that is dropped.
#[cfg(all(feature = "router-node", feature = "scout"))]
#[test]
fn a_client_that_scouts_keeps_no_south_of_its_own() {
    let world = World::new();
    let (code, refused) = world.open_apart(&[
        ("mode", "\"client\"".to_owned()),
        ("scouting/multicast/enabled", "true".to_owned()),
        ("scouting/multicast/interface", NO_INTERFACE.to_owned()),
        ("gateway", SOUTH_OF_PEERS.to_owned()),
    ]);
    assert_eq!(code, Z_EINVAL);
    world.end([refused]);
}

/// An interface no host has, for a config that scouts where the test reaches no scout.
#[cfg(all(feature = "router-node", feature = "scout"))]
const NO_INTERFACE: &str = "\"no-such-interface\"";

/// A router hands what one of its clients puts to the other, which no link of theirs would carry;
/// so does a peer, whether it states its south or not, as zenoh's holds every client in a region of
/// its south (`zenoh/src/net/runtime/region.rs` @ `fn compute_auto_region`) whose broker routes to
/// each face of it (`zenoh/src/net/routing/hat/broker/pubsub.rs` @
/// `for ctx in self.owned_face_contexts(&mres) {`). The CONTROL is a peer that answers no Interest,
/// which the router would answer (`SessionPolicy::kept_from_node`): it hands on neither's. A build
/// that leaves the answer out has no such policy to state, and its peer that states no south is the
/// CONTROL. Turned red by a peer that becomes no node, or by one that becomes one under a policy its
/// router does not do.
#[cfg(feature = "router-node")]
#[test]
fn a_router_hands_what_one_client_puts_to_the_other() {
    let south = super::pair::SOUTH_OF_CLIENTS;
    let answers = usize::from(cfg!(feature = "interest-answer"));
    for (which, at_node, handed) in [
        ("a router", vec![("mode", "\"router\"".to_owned())], 1),
        (
            "a peer with a south",
            vec![("gateway", south.to_owned())],
            1,
        ),
        (
            "a peer that states no south",
            vec![],
            usize::from(cfg!(feature = "interest-answer")),
        ),
        #[cfg(feature = "interest-answer")]
        (
            "a peer that answers no Interest",
            vec![(
                "zext",
                r#"{ policies: { "interest-answer": "off" } }"#.to_owned(),
            )],
            0,
        ),
    ] {
        let (world, node, [one, other]) = two_clients_of(&at_node);
        assert_eq!(crossing(&world, &one, &other), handed, "{which}");
        assert_eq!(crossing(&world, &other, &one), handed, "{which}");
        world.end([other, one, node]);
    }
}

/// A router that listens nowhere opens and serves the peer it dials, as zenoh's router opens on no
/// listener and connects to the peers it is told of (`zenoh/src/net/runtime/orchestrator.rs` @
/// `self.connect_peers(&peers, false).await?;`). Turned red by an open that refuses a router with no
/// listener while it has an endpoint to dial, or a dial that makes no face.
#[cfg(feature = "router-node")]
#[test]
fn a_router_that_listens_nowhere_serves_the_peer_it_dials() {
    let (world, peer, router) = met(
        &[],
        &[
            ("mode", "\"router\"".to_owned()),
            ("listen/endpoints", "[]".to_owned()),
        ],
    );
    assert_eq!(crossing(&world, &peer, &router), 1);
    assert_eq!(crossing(&world, &router, &peer), 1);
    world.end([router, peer]);
}

/// A session told to aggregate its declarations tells the one that dialled it of a subscriber by the
/// aggregate its key lies in, a router as a peer: that one's publisher on another key of the
/// aggregate is matched. Without the key, the CONTROL, it is not. Turned red by an open that refuses
/// or drops the key.
#[test]
fn a_session_told_to_aggregate_declares_its_subscriber_by_the_aggregate() {
    let modes: &[&str] = if cfg!(feature = "router-node") {
        &["peer", "router"]
    } else {
        &["peer"]
    };
    for mode in modes {
        for aggregates in [true, false] {
            let mut at_listener = vec![("mode", format!("\"{mode}\""))];
            if aggregates {
                let within = r#"{ subscribers: ["wz/coop/roles/**"] }"#;
                at_listener.push(("aggregation", within.to_owned()));
            }
            let (world, listener, client) = met(&at_listener, &[]);
            let heard: &'static Heard = Box::leak(Box::default());
            let subscriber = subscriber_of(&listener, ON, heard);
            let beside = publisher_of(&client, "wz/coop/roles/beside");
            world.turns_to_rest();
            assert_eq!(
                super::matching::publisher_matches(&beside),
                aggregates,
                "{mode}"
            );
            undeclare_publisher(beside);
            undeclare_subscriber(subscriber);
            world.end([client, listener]);
        }
    }
}

/// A client that states a listener binds it and serves nobody on it: what a peer that dials it puts
/// reaches no subscriber of the client's. The CONTROL is a peer in the client's place, which is
/// handed it in as many turns. Turned red by a client whose listener makes a face.
#[test]
fn a_client_binds_its_listener_and_serves_nobody_on_it() {
    /// Turns enough for a dial to come up and for a put to cross, as the CONTROL shows. The world of
    /// a client that leaves what it is sent unread does not rest.
    const ENOUGH: usize = 64;

    for (mode, handed) in [("client", 0), ("peer", 1)] {
        let (world, node, listening) = met(
            &[],
            &[
                ("mode", format!("\"{mode}\"")),
                ("listen/endpoints", format!("[\"{}\"]", World::locator(1))),
            ],
        );
        assert_eq!(world.asks(1), 1, "{mode}: binds its listener");
        let heard: &'static Heard = Box::leak(Box::default());
        let subscriber = subscriber_of(&listening, ON, heard);
        world.turns_to_rest();
        let stranger = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", "[]".to_owned()),
                ("connect/endpoints", format!("[\"{}\"]", World::locator(1))),
            ],
            "a peer that dials it opens, its dial behind it",
        );
        world.turns(ENOUGH);
        assert!(world.dials(1) >= 1, "{mode}: was dialled");
        let sender = Sender::new(&stranger, BOTH_PATHS[0], ON);
        sender.put(5);
        world.turns(ENOUGH);
        assert_eq!(heard.samples.load(SeqCst), handed, "{mode}");
        sender.end();
        undeclare_subscriber(subscriber);
        world.end([stranger, listening, node]);
    }
}
