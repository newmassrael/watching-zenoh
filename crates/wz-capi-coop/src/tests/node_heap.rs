// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session takes of the heap as it becomes a node after its open (`Session::route_faces`):
//! the router itself, then what each face it takes over and each declaration it is told adds. The
//! readings are the figures of `docs/design/node-on-first-client.md`, printed for each count, so
//! the plan of the memory a node is given at its open is made from what the router takes.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_session_core::policy::InterestAnswer;
use wz_session_core::WhatAmI;

use super::redial_heap::{counted, held_after, uncounted};
use super::sim::{IpEngine, Sim};
use super::{client_config, config_zid};
use crate::{CoopConfig, EngineHold};

/// The faces the readings are taken at.
const FACES: [u8; 4] = [0, 1, 2, 8];

/// What a session may say of its peers' Interests in this build: none is answered, or each is.
const ANSWERS: &[InterestAnswer] = if cfg!(feature = "interest-answer") {
    &[InterestAnswer::Off, InterestAnswer::On]
} else {
    &[InterestAnswer::Off]
};

/// The blocks of the heap a node that answers no Interest takes for its first client: two for
/// each kind of declaration it tells the client unasked (the client's entry among the faces told
/// so, and the first leaf of them), and one for the interest in every key it is held as having.
/// They are made as the client comes, since the tables of what faces ask for have no room made
/// with the router (`docs/design/node-on-first-client.md`, section 10).
const TOLD_UNASKED: u64 = if cfg!(feature = "liveliness") { 7 } else { 5 };

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// A listening peer that is no node, holding `faces` links of nodes of the role `role`, which
/// becomes one at its first link to a remote south of it where `becomes`, and answers its peers'
/// Interests as `answer` says.
fn peer_holding(
    sim: &Sim,
    faces: u8,
    role: WhatAmI,
    becomes: bool,
    answer: InterestAnswer,
) -> (EngineHold<IpEngine>, Vec<super::sim::StandIn>) {
    let at = host(2);
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            node_at_south: becomes.then(super::router_role::node_ask),
            ..config
        })
        .listen(vec![format!("tcp/{at}:0")]);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_interest_answer(answer)
        .expect("the build carries the answer");
    let peer = sim
        .open_ip_keyed(at, config, policy, crate::OpenKeyIds::none())
        .expect("the session opens");
    let to: SocketAddr = crate::tests::listened(&peer)
        .pop()
        .expect("one port is bound")
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    let mut ends = Vec::new();
    for n in 0..faces {
        ends.push(sim.tcp_stand_in_dialling(host(10 + n), to, 0x10 + n, role));
        sim.reads_until(&peer, "the face", || {
            sim.turn();
            peer.faces_up() == usize::from(n) + 1
        });
    }
    (peer, ends)
}

/// The blocks and the bytes of the heap a listening peer takes as it becomes a node, holding each
/// of [`FACES`] links: the first row is the router alone, and what a row adds over it is what the
/// faces take. The CONTROL is that the call holds every face in the router. Turned red by a node
/// made of no router, or by a face left out of it.
#[test]
fn what_becoming_a_node_takes_of_the_heap_by_its_faces() {
    for role in [WhatAmI::Client, WhatAmI::Peer] {
        for faces in FACES {
            let read = |bytes: bool| {
                let sim = Sim::new(1);
                let (peer, ends) = peer_holding(&sim, faces, role, false, InterestAnswer::Off);
                let mut routed = 0;
                let taken = if bytes {
                    held_after(|| routed = peer.route_faces())
                } else {
                    i64::try_from(counted(|| routed = peer.route_faces())).unwrap_or(i64::MAX)
                };
                assert_eq!(
                    routed,
                    usize::from(faces),
                    "CONTROL: the router holds each face"
                );
                uncounted(|| drop(ends));
                taken
            };
            println!(
                "node of {faces} {role:?} face(s): {} allocations, {} bytes held",
                read(false),
                read(true)
            );
        }
    }
}

/// A listening peer that becomes a node with its first client has its router from its open, so that
/// becoming one with no face takes nothing of the heap. The CONTROL is a peer that states no node,
/// whose router is made as it is asked for. Turned red by a router made at the first client
/// (`Session::ports_bound`).
#[test]
fn a_peer_becomes_a_node_with_the_router_of_its_open() {
    let taken = |becomes: bool| {
        let sim = Sim::new(1);
        let (peer, _ends) = peer_holding(&sim, 0, WhatAmI::Peer, becomes, InterestAnswer::Off);
        assert!(!peer.router_made(), "CONTROL: it is no node yet");
        let taken = counted(|| {
            peer.route_faces();
        });
        assert!(peer.router_made());
        taken
    };
    assert_ne!(taken(false), 0, "CONTROL: a router takes of the heap");
    assert_eq!(taken(true), 0, "and none once a session becomes a node");
}

/// What a listening peer takes of the heap as its first client comes, beside each of [`FACES`]
/// peers it holds: printed, over what the same client costs a peer that becomes no node, and no
/// more than that where it holds no peer and answers its faces' Interests. One that answers none
/// takes [`TOLD_UNASKED`] more. The CONTROL is that it is a node by then. Turned red by a place of
/// the first face, or a list of the faces taken over, that is made as the client comes, and by one
/// more block for what the client is told unasked.
#[test]
fn what_a_first_client_takes_of_the_heap_by_the_peers_beside_it() {
    for &answer in ANSWERS {
        for faces in FACES {
            let read = |becomes: bool| {
                let sim = Sim::new(1);
                let (peer, _ends) = peer_holding(&sim, faces, WhatAmI::Peer, becomes, answer);
                let to: SocketAddr = crate::tests::listened(&peer)[0]
                    .trim_start_matches("tcp/")
                    .parse()
                    .expect("a tcp endpoint names an address");
                let client = sim.tcp_stand_in_dialling(host(9), to, 0x9, WhatAmI::Client);
                let mut held = 0;
                let blocks = counted(|| {
                    held = held_after(|| {
                        sim.reads_until(&peer, "the client", || {
                            uncounted(|| sim.turn());
                            peer.faces_up() == usize::from(faces) + 1 && client.established()
                        });
                        // The node is made by the session's own entry, due at once after the link.
                        let _ = wz_capi_port::SessionDrive::read(&*peer, false);
                    });
                });
                assert_eq!(peer.router_made(), becomes);
                (blocks, held)
            };
            let (node, none) = (read(true), read(false));
            println!(
                "first client beside {faces} peer(s), answer {answer:?}: {node:?} blocks and bytes, \
                 {none:?} of no node"
            );
            let unasked = match answer {
                InterestAnswer::Off => TOLD_UNASKED,
                InterestAnswer::On => 0,
            };
            assert!(
                faces > 0 || node.0 == none.0 + unasked,
                "answer {answer:?}: {node:?} against {none:?}"
            );
        }
    }
}
