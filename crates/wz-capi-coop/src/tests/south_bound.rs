// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bound a node's links announce for each peer on their Open, from how the node keeps its
//! south apart (`NodeAsk::south`): a router whose one subregion takes every remote places a
//! client that dials it south of itself and tells the client so (`south-bound`), as upstream's
//! router tells it from `gateway/south` (`zenoh/src/net/runtime/region.rs` @
//! `pub(crate) fn compute_transient_bound_of(`). A router on the preset tells it nothing, and in a
//! build without `south-bound` no link is told the partition, so none announces a bound.
//!
//! The client reads what it was told off the facts its link came up with
//! (`Session::announced_bounds`), which a build with `gossip` keeps and `connectivity` reads.

use std::net::{IpAddr, Ipv4Addr};

use wz_session_core::extbound::Bound;
use wz_session_core::region_partition::{SouthPartition, SouthSubregion};
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// The south of a node whose one subregion takes every remote.
fn one_subregion() -> SouthPartition {
    SouthPartition::Custom(vec![SouthSubregion { filters: None }])
}

/// The bound a client that dials a router node keeping its south as `south` was told on the
/// node's Open in the world of `seed`, `None` for none.
fn told(seed: u64, south: SouthPartition) -> Option<Bound> {
    let sim = Sim::new(seed);
    let node = sim.open_handed(
        SESSION_HOST,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Router,
                zid: config_zid(0xa1),
                lease_ms: 60_000,
                node: Some(crate::NodeAsk {
                    south,
                    timestamping: wz_node_time::node_clock::TimestampingEnabled::default(),
                    runtime_limits: wz_session_core::limits::RuntimeLimits::BUILD,
                    drop_future_timestamp: false,
                    interest_timeout: None,
                    link_weights: Default::default(),
                }),
                ..config
            })
            .listen(vec![format!("tcp/{SESSION_HOST}:0")]),
    );
    let bound = crate::tests::listened(&node)
        .pop()
        .expect("one port is bound");
    let client = sim.open_handed(
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)),
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(0xb2),
                lease_ms: 60_000,
                ..config
            })
            .dial(vec![bound]),
    );
    sim.turns_until("the client's link to the node to come up", || {
        node.faces_up() >= 1 && client.faces_up() >= 1
    });
    match client.announced_bounds().as_slice() {
        [(_, bound)] => *bound,
        listed => panic!("the client stands on one face, listed {}", listed.len()),
    }
}

/// A router on the preset places a client by the two roles alone and announces no bound for it,
/// in every build. Turned red by a link that announces a bound its node's partition gives none.
#[test]
fn a_router_on_the_preset_announces_no_bound() {
    each_seed(|seed| assert_eq!(told(seed, SouthPartition::Auto), None));
}

/// A router whose subregion takes the client tells the client it lies south. Turned red by a
/// transport that does not hand its links the node's partition (`TransportState::south`), whose
/// Open then carries no bound.
#[cfg(feature = "south-bound")]
#[test]
fn a_router_that_places_a_client_south_tells_it_so() {
    each_seed(|seed| assert_eq!(told(seed, one_subregion()), Some(Bound::South)));
}

/// Without `south-bound` a router still places its faces by its partition, and no link it holds
/// announces a bound. Turned red by a link of the build told the partition anyway.
#[cfg(not(feature = "south-bound"))]
#[test]
fn a_build_without_the_bound_announces_none_whatever_the_partition() {
    each_seed(|seed| assert_eq!(told(seed, one_subregion()), None));
}
