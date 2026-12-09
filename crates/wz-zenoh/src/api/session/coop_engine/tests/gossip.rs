//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a peer's gossip on the
// cooperative engine; upstream has no file of them, and none of them is upstream's.

//! A peer's gossip on the cooperative engine, as upstream's peer runs it by default
//! (`DEFAULT_CONFIG.json5` @ `target: { router: ["router", "peer"], peer: ["router", "peer"]},`):
//! a node a peer holds a link to is told of the nodes the peer knows and dials the ones it can
//! reach, so two peers that each dial a third come to hold a link to each other. A peer forwards
//! nothing it hears from one peer to another, so the sample of one leaf reaches the other only
//! over a link gossip made. The peers meet in the simulated world (`crate::api::sim_world`).

use zenoh_core::Wait;

use super::heard;
use crate::api::sim_world::World;

/// A peer listening on `listen` and dialling `connect` (each a list of the world's locators, or
/// empty), gossiping as `gossip` states (a json5 object, `{}` for upstream's defaults).
fn node(listen: &str, connect: &str, gossip: &str) -> String {
    format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }},
              transport: {{ link: {{ tx: {{ queue: {{ batching: {{ time_limit: 0 }} }} }} }} }},
              scouting: {{ gossip: {gossip} }} }}"#
    )
}

/// A hub that listens and gossips as `hub_gossip` states, and two leaves that each dial it and
/// nothing else: the leaf that subscribes to `key` listens on a locator of its own, the one that
/// puts on it listens nowhere. Whether a put of the silent leaf, made once the world rests, reached
/// the other, which it can only over a link the silent leaf dialled to where the hub told it the
/// other listens.
fn leaves_meet(key: &str, hub_gossip: &str) -> Result<(), String> {
    let world = World::new();
    let hub_at = format!(r#""{}""#, World::locator(0));
    let leaf_at = format!(r#""{}""#, World::locator(1));
    let _hub = world.opened(&node(&hub_at, "", hub_gossip), "the hub opens");
    let listening = world.opened(
        &node(&leaf_at, &hub_at, "{}"),
        "the leaf that listens opens",
    );
    let silent = world.opened(
        &node("", &hub_at, "{}"),
        "the leaf that listens nowhere opens",
    );
    let (callback, received) = heard();
    let _subscriber = listening
        .declare_subscriber(key)
        .callback(callback)
        .wait()
        .expect("declares");
    world.turns_to_rest();
    silent.put(key, "met").wait().expect("puts");
    world.turns_to_rest();
    if received.try_recv().is_ok() {
        return Ok(());
    }
    let peers = |session: &crate::Session| session.info().peers_zid().wait().count();
    Err(format!(
        "the leaves hold {} and {} peers ({})",
        peers(&listening),
        peers(&silent),
        world.reading()
    ))
}

/// THE CONTROL of the introduction below: the same three sessions with the hub's gossip off, so
/// nothing tells the silent leaf where the other listens, and its put arrives nowhere. Turned red
/// by a path between the leaves that is not gossip (a hub that forwards between its peers), or a
/// hub that gossips whatever its configuration says.
#[test]
fn a_hub_whose_gossip_is_off_introduces_no_one() {
    assert!(
        leaves_meet("lab/coop/gossip/hub-off", "{ enabled: false }").is_err(),
        "the hub's gossip is off and the leaves met anyway"
    );
}

/// Two leaves that each dial a hub and nothing else are introduced by it under upstream's default
/// gossip: the silent leaf is told where the other listens, dials it, and the other hears its put.
/// Turned red by an engine built without gossip, whose peers gossip with nobody, or a session
/// whose told node is not dialled.
#[test]
fn a_leaf_is_introduced_to_another_by_the_hub_both_dialled() {
    if let Err(apart) = leaves_meet("lab/coop/gossip/introduced", "{}") {
        panic!(
            "the leaf that listens nowhere never reached the one that listens: the hub did not \
             tell it where the other is, or it did not dial it; {apart}"
        );
    }
}

/// A peer whose gossip target names clients fails its open in upstream's words
/// (`zenoh/src/net/routing/hat/peer/mod.rs` @ `"\"client\" is not allowed as gossip target"`).
/// Turned red by an engine that opens it, or refuses it by the key alone as a build without
/// gossip does.
#[test]
fn a_peer_whose_gossip_target_names_clients_is_refused_in_upstreams_words() {
    let config =
        crate::api::config::Config::from_json5(&node("", "", r#"{ target: ["peer", "client"] }"#))
            .expect("a configuration zenoh reads");
    let refused = World::new()
        .open(config)
        .map(|_| ())
        .expect_err("a target that names clients does not open");
    assert!(
        refused
            .to_string()
            .contains("\"client\" is not allowed as gossip target"),
        "{refused}"
    );
}
