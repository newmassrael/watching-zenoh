// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a session holds the endpoints it dials (`CoopConfig::dial_set`): as alternatives, the
//! first that answers its dial role's link, or each as a peer of its own, the others dialled once
//! as faces beside the dial role's once its link is up (`DialSet::Every`).
//!
//! The tests of two answering nodes run in the simulated world (`tests::sim`) under each seed of
//! its list, its two nodes the world's stand-ins; the test of an endpoint that refuses its dial
//! runs over the host's loopback, whose refused connect is the host's own.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use super::sim::{each_seed, Sim, STAND_IN_AT};
use super::{config, open_with, CatchAll, Router, LOOPBACK};
use crate::{CoopConfig, DialSet};
use wz_session_core::WhatAmI;

/// The second node is another node: a session holds one face for each zid.
const SECOND_ZID: u8 = 0xc5;

/// Where the world's second stand-in accepts, beside the first's address.
const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

/// A peer's config in the world that dials both stand-ins, the first first, held as `dial_set`.
fn both(sim: &Sim, dial_set: DialSet) -> CoopConfig {
    CoopConfig {
        endpoints: vec![format!("udp/{STAND_IN_AT}"), format!("udp/{SECOND_AT}")],
        dial_set,
        whatami: WhatAmI::Peer,
        ..sim.config()
    }
}

/// A peer that holds each endpoint as a peer of its own opens with a face up to each: the open
/// returns once the face dialled beside the dial role's answered, as zenoh-pico's peer open adds
/// each peer before it returns. Turned red by an open that dials the first endpoint alone, or one
/// that returns before the endpoint dialled beside it answered.
#[test]
fn a_peer_opens_with_a_face_up_to_each_endpoint_it_dials() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open(both(&sim, DialSet::Every));
        assert_eq!(engine.faces_up(), 2, "seed {seed:#x}");
    });
}

/// Alternatives open to the first that answers and dial no other, whatever the session steps
/// after: the CONTROL of the test above, and a client's endpoints. Turned red by alternatives
/// dialled as peers of their own.
#[test]
fn alternatives_open_to_the_first_that_answers_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open(both(&sim, DialSet::FirstAnswering));
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}");
        sim.rest(&engine);
        assert_eq!(
            engine.faces_up(),
            1,
            "seed {seed:#x}: no endpoint is dialled after"
        );
    });
}

/// A session whose open only begins its dial (`OpenUntil::DialBegun`) dials the endpoints beside
/// the dial role's from the step whose look brought that link up: no face is up at the open, and
/// the steps bring one up to each. Turned red by a read that leaves the endpoints besides it owed.
#[test]
fn a_session_stepped_from_its_first_dial_adds_the_others_once_its_link_is_up() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open_begun(both(&sim, DialSet::Every));
        assert_eq!(engine.faces_up(), 0, "CONTROL: the open waited for no link");
        sim.steps_until(&engine, 0, "a face up to each endpoint", || {
            engine.faces_up() == 2
        });
    });
}

/// A session that admits no face beside its dial role's opens to the first endpoint that answers
/// and passes the others over: the face each would take is refused as one past `max_faces`, and
/// the open goes on. Turned red by an open that fails on a face it could not add.
#[test]
fn a_peer_with_no_face_to_spare_opens_on_its_dial_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open(CoopConfig {
            max_faces: 0,
            ..both(&sim, DialSet::Every)
        });
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}");
    });
}

/// An endpoint that refuses its dial is passed over twice: the dial role's link goes on to the
/// next endpoint, and the refused one, dialled again beside it once that link is up, as
/// zenoh-pico's peer adds every connect locator still pending, takes its face with its refusal
/// and the open returns on the one face up. Turned red by an open that fails, or waits on, an
/// endpoint dialled beside the dial role's that does not answer.
#[test]
fn an_endpoint_that_refuses_its_dial_is_passed_over_and_the_open_goes_on() {
    let refused = std::net::TcpListener::bind(SocketAddr::from((LOOPBACK, 0)))
        .and_then(|taken| taken.local_addr())
        .expect("a free loopback port")
        .port();
    let router = Router::start(CatchAll::None);
    let engine = open_with(CoopConfig {
        endpoints: vec![format!("tcp/127.0.0.1:{refused}"), router.endpoint()],
        dial_set: DialSet::Every,
        whatami: WhatAmI::Peer,
        ..config(&router)
    });
    assert_eq!(engine.faces_up(), 1);
}
