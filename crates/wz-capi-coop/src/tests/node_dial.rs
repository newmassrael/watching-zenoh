// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link dialled for a node: the session's own endpoints where its walk looked them up as one's
//! ([`crate::DialFrom::LookedUp`], `tests::walk_lookup`), and a face attached for one
//! (`crate::Session::attach_face_for`, `listen`). Its link comes up only to the node it
//! names, as upstream's dial of a node it scouted (`zenoh/src/net/runtime/orchestrator.rs` @
//! `match manager.open_transport_unicast_with_zid(endpoint, zid).await {`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_runtime_coop::faces::NodeZid;

use super::sim::Sim;
use super::CatchAll;
use crate::CoopConfig;

/// The simulation's seed: the session draws nothing the test reads.
const SEED: u64 = 0xd4;

/// Where the second stand-in accepts, beside the first's address.
const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), 7447);

/// Where the third stand-in accepts.
const THIRD_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 6)), 7447);

/// The second stand-in's node, four bytes of it.
const SECOND_ZID: u8 = 0xc7;

/// The third stand-in's node, four bytes of it.
const THIRD_ZID: u8 = 0xc8;

/// The sixteen-byte zid of a stand-in that is the node `zid` (four bytes of it).
fn node(zid: u8) -> NodeZid {
    let mut node = [0u8; 16];
    node[..4].fill(zid);
    node
}

/// A face dialled for another node than the one that answers at its endpoint never comes up,
/// and one dialled the same way for the node that answers at its endpoint does (at a stand-in of
/// its own: a stand-in serves the one session its first handshake starts). Turned red by a
/// dial that drops the node it was made for (`DialNamed::for_node` read as `apart`), or a link
/// whose handshake is never told it (`expect_peer_zid` left out of the wire's making).
#[test]
fn a_face_dialled_for_a_node_comes_up_to_that_node_alone() {
    let sim = Sim::new(SEED);
    let _first = sim.stand_in(CatchAll::None);
    let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
    let _third = sim.stand_in_as(THIRD_AT, THIRD_ZID, CatchAll::None);
    let engine = sim.open(sim.config().with(|config| CoopConfig {
        max_faces: 3,
        ..config
    }));
    sim.steps_until(&engine, 0, "the dial role's face to be up", || {
        engine.faces_up() == 1
    });
    engine
        .attach_face_for(&format!("udp/{SECOND_AT}"), node(THIRD_ZID))
        .expect("the dial is begun");
    sim.rest(&engine);
    assert_eq!(
        engine.faces_up(),
        1,
        "a face up to a node it was not dialled for"
    );

    engine
        .attach_face_for(&format!("udp/{THIRD_AT}"), node(THIRD_ZID))
        .expect("the dial is begun");
    sim.steps_until(
        &engine,
        0,
        "the face for the node that answers to be up",
        || engine.faces_up() == 2,
    );
}
