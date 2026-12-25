// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session takes of the heap as it becomes a node after its open (`Session::route_faces`):
//! the router itself, then what each face it takes over and each declaration it is told adds. The
//! readings are the figures of `docs/design/node-on-first-client.md`, printed for each count, so
//! the plan of the memory a node is given at its open is made from what the router takes.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_session_core::WhatAmI;

use super::redial_heap::{counted, held_after, uncounted};
use super::sim::{IpEngine, Sim};
use super::{client_config, config_zid};
use crate::{CoopConfig, EngineHold};

/// The faces the readings are taken at.
const FACES: [u8; 4] = [0, 1, 2, 8];

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// A listening peer that is no node, holding `faces` links of nodes of the role `role`.
fn peer_holding(
    sim: &Sim,
    faces: u8,
    role: WhatAmI,
) -> (EngineHold<IpEngine>, Vec<super::sim::StandIn>) {
    let at = host(2);
    let peer = sim.open_ip_on(
        at,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa1),
                ..config
            })
            .listen(vec![format!("tcp/{at}:0")]),
    );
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
                let (peer, ends) = peer_holding(&sim, faces, role);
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
