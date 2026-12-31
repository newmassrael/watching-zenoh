// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two nodes that dial each other, where one's dial role reaches the other while the other
//! already holds a link to it: the session with that node is up, so the dial role's new link is
//! a second link to a node the session holds. The dial role closes it in its handshake, at the
//! InitAck that names the node, and stands by for the node; it dials again only once no face
//! holds the node, the session with it lost. The sessions are the engine against itself in the
//! simulated world (`tests::sim`), under each seed of its list, each pair under every mix of
//! `crossing-links` and `link-admission` its two nodes may state. A build without
//! `link-admission` asks no link anything in its handshake: there the dial role's link comes up
//! and is cut by a node that holds another, and the dial role stands by from `Up` all the same.

use std::net::SocketAddr;

use wz_runtime_coop::ClockSource;
#[cfg(feature = "link-admission")]
use wz_session_core::policy::LinkAdmission;
use wz_session_core::policy::{CrossingLinks, SessionPolicy};
use wz_session_core::WhatAmI;

use super::listen::{host, world_listener_under};
use super::sim::{each_seed, HandedSession, Sim};
use super::{client_config, config_zid};
use crate::{CoopConfig, OpenPersistence, OpenRetry};

/// How long the dial role waits between two rounds of its endpoints once its link was lost.
const REDIAL_MS: u64 = 500;

/// How long the pair is watched once both are open, on the session's clock.
const WATCHED_US: u64 = 5_000_000;

/// What a node states of how it holds two links to one node.
#[derive(Clone, Copy, Debug)]
enum Holds {
    /// `crossing-links` `keep-each`, the admission off: zenoh-pico's peer.
    KeepEach,
    /// `crossing-links` `tie-by-zid`, the admission off: the build's default.
    TieByZid,
    /// `link-admission` on: zenoh's and zenoh-c's sessions.
    #[cfg(feature = "link-admission")]
    Admits,
}

impl Holds {
    fn policy(self) -> SessionPolicy {
        let mut policy = SessionPolicy::defaults();
        match self {
            Self::KeepEach => policy
                .select_crossing_links(CrossingLinks::KeepEach)
                .expect("a build that selects policies holds every value of crossing-links"),
            Self::TieByZid => policy
                .select_crossing_links(CrossingLinks::TieByZid)
                .expect("a build that selects policies holds every value of crossing-links"),
            #[cfg(feature = "link-admission")]
            Self::Admits => policy
                .select_link_admission(LinkAdmission::On)
                .expect("a build carrying link-admission admits it on"),
        }
        policy
    }
}

/// The port the node on `10.0.0.{last}` listens on, fixed so that a node can come back to it.
fn port_of(last: u8) -> SocketAddr {
    SocketAddr::new(host(last), 7447)
}

/// A peer of the world on `10.0.0.{last}` listening on [`port_of`] as the node `id` under
/// `holds`, dialling `dials` as its dial role, again [`REDIAL_MS`] after a round of it failed
/// once its link was lost, handed to the world.
fn node(sim: &Sim, last: u8, id: u8, holds: Holds, dials: Option<u8>) -> HandedSession {
    let (engine, _) = world_listener_under(
        sim,
        host(last),
        |config: &mut crate::tests::Stated| {
            config.asks.zid = config_zid(id);
            config.set_listen(vec![format!("tcp/{}", port_of(last))]);
            if let Some(to) = dials {
                config.set_dial(vec![format!("tcp/{}", port_of(to))]);
                config.redial_ms = core::num::NonZeroU64::new(REDIAL_MS);
            }
        },
        |_| holds.policy(),
    );
    sim.hand(engine)
}

/// What the pair did while it was watched: the links each node dialled to the other, the most
/// faces each held at once, and the faces each holds at the end.
#[derive(Debug, PartialEq, Eq)]
struct Watched {
    dialled: [usize; 2],
    most_faces: [usize; 2],
    faces: [usize; 2],
}

/// The node `a` on `10.0.0.3` dials the node `b` on `10.0.0.4` and holds a link to it; `b`
/// goes, and `a`'s dial role dials it again every [`REDIAL_MS`] while nothing answers; `b` comes
/// back dialling `a`, whose dial role then reaches a node the session holds a link to. The pair
/// is watched for [`WATCHED_US`] from `b`'s open, turned 10 ms of the clock at a time.
fn redial_meets_a_held_node(sim: &Sim, a: (u8, Holds), b: (u8, Holds)) -> Watched {
    let first = node(sim, 4, b.0, b.1, None);
    let dialler = node(sim, 3, a.0, a.1, Some(4));
    sim.turns_until("the dial role's link up", || dialler.faces_up() == 1);
    drop(first);
    sim.turns_until("the dial role's link lost", || dialler.faces_up() == 0);
    sim.advance_ms(100);
    let back = node(sim, 4, b.0, b.1, Some(3));
    let before = [sim.addressed_to(port_of(4)), sim.addressed_to(port_of(3))];
    let since = sim.clock().now_us();
    let mut most_faces = [0, 0];
    sim.turns_with_time(10, "the pair to be watched", || {
        most_faces[0] = most_faces[0].max(dialler.faces_up());
        most_faces[1] = most_faces[1].max(back.faces_up());
        sim.clock().now_us() - since >= WATCHED_US
    });
    Watched {
        dialled: [
            sim.addressed_to(port_of(4)) - before[0],
            sim.addressed_to(port_of(3)) - before[1],
        ],
        most_faces,
        faces: [dialler.faces_up(), back.faces_up()],
    }
}

/// Under every mix of the two nodes' policies, and whichever has the lower zid, the dial role
/// that reaches a node holding a link to it dials it once and does not hold that link: it is
/// closed in its handshake at both ends, so neither node holds two faces at any time, and the
/// node that came back does not dial again either. Each ends with the one face it holds.
/// Turned red by a dial role that sends its OpenSyn to a node the session holds and dials it
/// again each time that node cuts the link (`LinkSupervisor::read_node` answering a cut
/// handshake under `keep-each` with no stand-by, or the dial role's link given no place in the
/// admission while the policy is off): a link made at every redial, at once or every
/// [`REDIAL_MS`].
#[cfg(feature = "link-admission")]
#[test]
fn a_dial_role_that_reaches_a_node_it_holds_dials_it_once() {
    let mixes = [
        (Holds::KeepEach, Holds::Admits),
        (Holds::KeepEach, Holds::TieByZid),
        (Holds::TieByZid, Holds::KeepEach),
        (Holds::KeepEach, Holds::KeepEach),
        (Holds::TieByZid, Holds::TieByZid),
        (Holds::Admits, Holds::KeepEach),
        (Holds::Admits, Holds::Admits),
    ];
    each_seed(|seed| {
        for (holds_a, holds_b) in mixes {
            for (zid_a, zid_b) in [(0x11, 0x99), (0x99, 0x11)] {
                let sim = Sim::new(seed);
                let watched = redial_meets_a_held_node(&sim, (zid_a, holds_a), (zid_b, holds_b));
                let said = format!(
                    "seed {seed:#x}, a {holds_a:?} {zid_a:#x}, b {holds_b:?} {zid_b:#x}: {watched:?}"
                );
                assert!(
                    watched.dialled[0] <= 1,
                    "the dial role dialled the node it holds more than once: {said}"
                );
                assert_eq!(
                    watched.dialled[1], 0,
                    "the node that came back dialled again: {said}"
                );
                assert_eq!(
                    watched.most_faces,
                    [1, 1],
                    "a second link to the node came up: {said}"
                );
                assert_eq!(watched.faces, [1, 1], "the faces each holds: {said}");
            }
        }
    });
}

/// A node that keeps each link and one that judges two links to a node by the zids, whichever
/// dials and whichever has the lower zid, with or without `link-admission`: the dial role's link
/// to the node that came back comes up there, or the node's own link to it does, and the node
/// that judges by the zids cuts the one it does not keep, up or in its handshake. A dial role
/// whose link is cut so, while the session holds the node by the other link, stands by for it
/// and dials it no more, and the pair ends with one face each. Turned red by a dial role whose
/// link up is read as lost wherever another face holds its node (`LinkSupervisor::read_node`,
/// `link.held` of `sources/session/unicast_link.scxml`): it dials the node again at once each
/// time the node cuts that link, which a build without `link-admission` asks nothing of in its
/// handshake.
#[test]
fn a_dial_role_whose_link_up_is_cut_at_a_held_node_dials_it_no_more() {
    let mixes = [
        (Holds::KeepEach, Holds::TieByZid),
        (Holds::TieByZid, Holds::KeepEach),
    ];
    each_seed(|seed| {
        for (holds_a, holds_b) in mixes {
            for (zid_a, zid_b) in [(0x11, 0x99), (0x99, 0x11)] {
                let sim = Sim::new(seed);
                let watched = redial_meets_a_held_node(&sim, (zid_a, holds_a), (zid_b, holds_b));
                let said = format!(
                    "seed {seed:#x}, a {holds_a:?} {zid_a:#x}, b {holds_b:?} {zid_b:#x}: {watched:?}"
                );
                assert!(
                    watched.dialled[0] <= 1,
                    "the dial role dialled the node it holds more than once: {said}"
                );
                assert_eq!(
                    watched.dialled[1], 0,
                    "the node that came back dialled again: {said}"
                );
                assert_eq!(watched.faces, [1, 1], "the faces each holds: {said}");
            }
        }
    });
}

/// The CONTROL of [`a_dial_role_that_reaches_a_node_it_holds_dials_it_once`]: the session with the
/// node is what the dial role dials again for. Once the dial role stood by for the node that came
/// back, that node goes again; with no face holding it, the dial role dials it once more and
/// reaches it when it is back. Turned red by a stand-by that outlives the session it stood by for.
#[test]
fn a_dial_role_that_stood_by_dials_again_once_the_session_is_lost() {
    each_seed(|seed| {
        for holds in [
            Holds::KeepEach,
            Holds::TieByZid,
            #[cfg(feature = "link-admission")]
            Holds::Admits,
        ] {
            let sim = Sim::new(seed);
            let first = node(&sim, 4, 0x99, holds, None);
            let dialler = node(&sim, 3, 0x11, holds, Some(4));
            sim.turns_until("the dial role's link up", || dialler.faces_up() == 1);
            drop(first);
            sim.turns_until("the dial role's link lost", || dialler.faces_up() == 0);
            let back = node(&sim, 4, 0x99, holds, Some(3));
            sim.turns_with_time(10, "the pair to hold each other", || {
                dialler.faces_up() >= 1 && back.faces_up() >= 1
            });
            drop(back);
            sim.turns_until("the session with the node lost", || dialler.faces_up() == 0);
            let again = node(&sim, 4, 0x99, holds, None);
            sim.turns_with_time(10, "the dial role to reach the node again", || {
                dialler.faces_up() == 1 && again.faces_up() == 1
            });
            assert_eq!(
                (dialler.faces_up(), again.faces_up()),
                (1, 1),
                "seed {seed:#x}, {holds:?}: the faces once the dial role reached the node again"
            );
        }
    });
}

/// A dial role that stands by for a node another face holds is looked at when the session's links
/// move and not again: with the world at rest and its clock standing still, a turn of the session
/// looks at no life. Turned red by a look at a life standing by that counts as a move of the links
/// (`Session::look_life`), after which each pass wakes that life and looks at it again: a session
/// that never waits.
#[test]
fn a_dial_role_standing_by_is_looked_at_once_a_move_of_the_links() {
    let mixes = [
        (Holds::KeepEach, Holds::TieByZid),
        (Holds::TieByZid, Holds::KeepEach),
        #[cfg(feature = "link-admission")]
        (Holds::Admits, Holds::Admits),
    ];
    each_seed(|seed| {
        for (holds_a, holds_b) in mixes {
            for (zid_a, zid_b) in [(0x11, 0x99), (0x99, 0x11)] {
                let sim = Sim::new(seed);
                let first = node(&sim, 4, zid_b, holds_b, None);
                let dialler = node(&sim, 3, zid_a, holds_a, Some(4));
                sim.turns_until("the dial role's link up", || dialler.faces_up() == 1);
                drop(first);
                sim.turns_until("the dial role's link lost", || dialler.faces_up() == 0);
                sim.advance_ms(100);
                let back = node(&sim, 4, zid_b, holds_b, Some(3));
                let from_us = sim.clock().now_us();
                sim.turns_with_time(10, "the dial role to meet the node held", || {
                    sim.clock().now_us() - from_us >= WATCHED_US
                });
                sim.turns_to_rest();
                let polls = [dialler.link_polls(), back.link_polls()];
                sim.turns_to_rest();
                let said =
                    format!("seed {seed:#x}, a {holds_a:?} {zid_a:#x}, b {holds_b:?} {zid_b:#x}");
                assert_eq!(
                    [dialler.link_polls(), back.link_polls()],
                    polls,
                    "looks at a life with nothing moved: {said}"
                );
                assert_eq!(
                    [dialler.faces_up(), back.faces_up()],
                    [1, 1],
                    "CONTROL: the pair holds each other: {said}"
                );
            }
        }
    });
}

/// Which of two nodes that dial each other opens first, by its zid.
#[derive(Clone, Copy, Debug)]
enum First {
    Low,
    High,
    /// Neither: the two open with no turn of the world between them.
    Both,
}

/// How long the node that opens first is alone, on the session's clock.
const ALONE_US: u64 = 500_000;

/// Two nodes that listen and dial each other, each dialling again without end until its dial
/// stands (`OpenRetry::Endless`), rest once their links stand: with the world at rest and its
/// clock standing still neither is due now, whichever way the two hold their links and whichever
/// opened first. The dial role of the node that opened first is still at its tries as the other's
/// link comes up, and finds its node held. Every pair that does not rest is named at once. Turned
/// red by a session that owes itself a look at a dial role standing by each time it looked at it
/// (`Session::look_life`): it is due now for as long as the other link stands.
#[test]
fn a_pair_that_dials_each_other_rests_once_its_links_stand() {
    const LOW: (u8, u8) = (3, 0x11);
    const HIGH: (u8, u8) = (4, 0x99);
    let rules = [
        Holds::KeepEach,
        Holds::TieByZid,
        #[cfg(feature = "link-admission")]
        Holds::Admits,
    ];
    each_seed(|seed| {
        let mut restless = Vec::new();
        for (low, high) in rules.iter().flat_map(|low| rules.map(|high| (*low, high))) {
            for first in [First::Low, First::High, First::Both] {
                let sim = Sim::new(seed);
                let open = |(last, id): (u8, u8), holds: Holds, (to, _): (u8, u8)| {
                    let mut config = client_config()
                        .with(|config| CoopConfig {
                            whatami: WhatAmI::Peer,
                            redial_ms: core::num::NonZeroU64::new(REDIAL_MS),
                            persistence: OpenPersistence {
                                connect: OpenRetry::Endless,
                                ..config.persistence
                            },
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(id),
                            ..asks
                        })
                        .listen(vec![format!("tcp/{}", port_of(last))]);
                    config.set_dial(vec![format!("tcp/{}", port_of(to))]);
                    sim.hand(sim.open_ip_begun_on(host(last), config, holds.policy()))
                };
                let pass = |us: u64| {
                    let since = sim.clock().now_us();
                    sim.turns_with_time(10, "the clock to move on", || {
                        sim.clock().now_us() - since >= us
                    });
                };
                let mut nodes = match first {
                    First::Low => {
                        let low = open(LOW, low, HIGH);
                        pass(ALONE_US);
                        [low, open(HIGH, high, LOW)]
                    }
                    First::High => {
                        let high = open(HIGH, high, LOW);
                        pass(ALONE_US);
                        [open(LOW, low, HIGH), high]
                    }
                    First::Both => [open(LOW, low, HIGH), open(HIGH, high, LOW)],
                };
                pass(WATCHED_US);
                sim.turns_to_rest();
                let said = format!("low {low:?}, high {high:?}, first {first:?}");
                let faces = [nodes[0].faces_up(), nodes[1].faces_up()];
                assert!(
                    faces[0] >= 1 && faces[0] == faces[1],
                    "CONTROL: the pair holds each other: seed {seed:#x}, {said}, faces {faces:?}"
                );
                // Stepped by the test from here: a session the world turns is not.
                nodes.iter_mut().for_each(HandedSession::stand_still);
                let due_ms = [0, 1].map(|at| {
                    nodes[at]
                        .step_reported(0)
                        .expect("a session that is open steps")
                        .next_due_ms
                });
                if due_ms.contains(&0) {
                    restless.push(format!("{said}: faces {faces:?}, due in {due_ms:?} ms"));
                }
            }
        }
        assert!(
            restless.is_empty(),
            "seed {seed:#x}: due now with nothing to do:\n{}",
            restless.join("\n")
        );
    });
}
