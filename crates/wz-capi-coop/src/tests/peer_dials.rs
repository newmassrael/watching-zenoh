// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Three peers that each listen and state the other two as endpoints to dial, each a peer of its
//! own (`DialSet::Every`), dialling them again while none has answered: the dials cross, and a
//! node is told of another by the link it dialled and by the one the other dialled. A stated
//! endpoint is dialled until a dial of it is answered, and once more only after the link that dial
//! made is lost, as zenoh's peer connector dials each configured endpoint
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn peers_connector_retry(`) and zenoh-pico's
//! peer adds each connect locator still pending (`vendor/zenoh-pico/src/transport/manager.c` @
//! `static z_result_t _z_add_peers_impl(`). The sessions are the engine against itself in the
//! simulated world (`tests::sim`), under each seed of its list.

use std::net::SocketAddr;

use wz_runtime_coop::ClockSource;
use wz_session_core::policy::{CrossingLinks, SessionPolicy};

use super::config_zid;
use super::listen::{host, world_listener_under};
use super::sim::{each_seed, DialCount, HandedSession, Sim};
use crate::{CoopConfig, DialSet, OpenPersistence, OpenRetry};

/// The hosts of the three nodes, `10.0.0.{last}`.
const HOSTS: [u8; 3] = [3, 4, 5];

/// The lease of every link, short enough that a link the session cut goes within the watch.
const LEASE_MS: u64 = 2_000;

/// The gaps between the opens, in milliseconds of the session's clock: none, and around the
/// first waits between the tries of an endpoint that refused its dial.
const GAPS_MS: [u64; 6] = [0, 50, 100, 150, 250, 500];

/// How long the nodes are watched once all three are open, on the session's clock.
const WATCHED_US: u64 = 5_000_000;

/// The port the node on `10.0.0.{last}` listens on.
fn port_of(last: u8) -> SocketAddr {
    SocketAddr::new(host(last), 7447)
}

/// The default policies with `crossing-links` at `crossing`.
fn crossing(crossing: CrossingLinks) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_crossing_links(crossing)
        .expect("a build that selects policies holds every value of crossing-links");
    policy
}

/// A peer on `10.0.0.{last}` that listens on [`port_of`] as the node `id` under `policy` and
/// dials the two other nodes of [`HOSTS`], each a peer of its own, while `connect` lasts, and
/// again a second after a round of them failed once a link was lost, as a peer of the pico ABI
/// does; handed to the world.
fn node(sim: &Sim, last: u8, id: u8, policy: SessionPolicy, connect: OpenRetry) -> HandedSession {
    let (engine, _) = world_listener_under(
        sim,
        host(last),
        |config: &mut CoopConfig| {
            config.zid = config_zid(id);
            config.listen = vec![format!("tcp/{}", port_of(last))];
            config.endpoints = HOSTS
                .into_iter()
                .filter(|other| *other != last)
                .map(|other| format!("tcp/{}", port_of(other)))
                .collect();
            config.dial_set = DialSet::Every;
            config.persistence = OpenPersistence {
                connect,
                ..OpenPersistence::default()
            };
            config.redial_ms = core::num::NonZeroU64::new(1_000);
            config.lease_ms = LEASE_MS;
        },
        |_| policy,
    );
    sim.hand(engine)
}

/// The dials each node made to each other node, by the hosts' order in [`HOSTS`], once the
/// three opened in that order, `gap_ms` of the clock apart, and the world was watched for
/// [`WATCHED_US`]. A gap near the wait before a dial is tried again has the first node try its
/// endpoints again while the later ones dial it, so the dials cross in their handshakes.
fn three_peers(
    sim: &Sim,
    policy: SessionPolicy,
    connect: OpenRetry,
    gap_ms: u64,
) -> [[DialCount; 3]; 3] {
    let mut nodes: Vec<HandedSession> = Vec::new();
    for (last, id) in HOSTS.into_iter().zip([0x11, 0x55, 0x99]) {
        if !nodes.is_empty() {
            sim.advance_ms(gap_ms);
        }
        nodes.push(node(sim, last, id, policy, connect));
    }
    let since = sim.clock().now_us();
    sim.turns_with_time(10, "the nodes to be watched", || {
        sim.clock().now_us() - since >= WATCHED_US
    });
    let dialled = HOSTS.map(|from| HOSTS.map(|to| sim.dialled(host(from), port_of(to))));
    drop(nodes);
    dialled
}

/// The policies a node may hold two links to one node under.
fn policies() -> Vec<(&'static str, SessionPolicy)> {
    vec![
        ("defaults", SessionPolicy::defaults()),
        ("keep-each", crossing(CrossingLinks::KeepEach)),
        ("tie-by-zid", crossing(CrossingLinks::TieByZid)),
        #[cfg(feature = "link-admission")]
        ("admits", super::admitting()),
    ]
}

/// Three peers that dial each endpoint once at their open, as zenoh-pico's peer does by default,
/// opened one after the other: a node dials each other node once, at its open, whether or not
/// the other listened by then, and never again while it is watched, the links the later nodes
/// dialled to it among what it holds; itself it never dials. Turned red by an endpoint dialled
/// again once the open's dials were over, a node holding the node behind it or not.
#[test]
fn three_peers_that_dial_once_dial_each_endpoint_once() {
    each_seed(|seed| {
        for (named, policy) in policies() {
            for gap_ms in GAPS_MS {
                let sim = Sim::new(seed);
                let dialled = three_peers(&sim, policy, OpenRetry::Once, gap_ms);
                assert!(
                    dialled.iter().flatten().all(|dials| dials.begun <= 1),
                    "seed {seed:#x}, {named}, gap {gap_ms} ms: dials, from by to: {dialled:?}"
                );
            }
        }
    });
}

/// Three peers that dial their endpoints again while none answered, opened one after the
/// other: a node makes at most one link to each other node, whichever answered first, and never
/// another while the link that dial made stands. Turned red by a dial of a stated endpoint made
/// again while the session holds the link its first dial made.
#[test]
fn three_peers_that_dial_until_answered_link_each_endpoint_once() {
    each_seed(|seed| {
        for (named, policy) in policies() {
            for gap_ms in GAPS_MS {
                let sim = Sim::new(seed);
                let dialled = three_peers(&sim, policy, OpenRetry::For { ms: 10_000 }, gap_ms);
                assert!(
                    dialled.iter().flatten().all(|dials| dials.made <= 1),
                    "seed {seed:#x}, {named}, gap {gap_ms} ms: dials, from by to: {dialled:?}"
                );
            }
        }
    });
}
