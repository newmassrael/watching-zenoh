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
//! over a link gossip made.

use std::time::{Duration, Instant};

use zenoh_core::Wait;

use super::{free_port, heard};
use crate::api::config::Config;

/// A peer that looks for nobody by multicast, listening on `listen`, dialling `connect`, and
/// gossiping as `gossip` states (a json5 object, `{}` for upstream's defaults).
fn node(listen: &str, connect: &str, gossip: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }},
              scouting: {{ multicast: {{ enabled: false }}, gossip: {gossip} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// A hub that listens and gossips as `hub_gossip` states, and two leaves that each dial it and
/// nothing else: the leaf that subscribes to `key` listens on a port of its own, the one that
/// puts on it listens nowhere. Whether a put of the silent leaf reached the other within
/// `within`, which it can only over a link the silent leaf dialled to where the hub told it the
/// other listens.
fn leaves_meet(key: &str, hub_gossip: &str, within: Duration) -> bool {
    let hub_at = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let leaf_at = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let _hub = crate::open(node(&hub_at, "", hub_gossip))
        .wait()
        .expect("the hub opens");
    let listening = crate::open(node(&leaf_at, &hub_at, "{}"))
        .wait()
        .expect("the leaf that listens opens");
    let silent = crate::open(node("", &hub_at, "{}"))
        .wait()
        .expect("the leaf that listens nowhere opens");
    let (callback, received) = heard();
    let _subscriber = listening
        .declare_subscriber(key)
        .callback(callback)
        .wait()
        .expect("declares");
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        silent.put(key, "met").wait().expect("puts");
        if received.recv_timeout(Duration::from_millis(100)).is_ok() {
            return true;
        }
    }
    false
}

/// THE CONTROL of the introduction below: the same three sessions with the hub's gossip off, so
/// nothing tells the silent leaf where the other listens, and none of its puts arrives. Turned red
/// by a path between the leaves that is not gossip (a hub that forwards between its peers), or a
/// hub that gossips whatever its configuration says.
#[test]
fn a_hub_whose_gossip_is_off_introduces_no_one() {
    assert!(
        !leaves_meet(
            "lab/coop/gossip/hub-off",
            "{ enabled: false }",
            Duration::from_secs(3)
        ),
        "the hub's gossip is off and the leaves met anyway"
    );
}

/// Two leaves that each dial a hub and nothing else are introduced by it under upstream's default
/// gossip: the silent leaf is told where the other listens, dials it, and the other hears its put.
/// Turned red by an engine built without gossip, whose peers gossip with nobody, or a session
/// whose told node is not dialled.
#[test]
fn a_leaf_is_introduced_to_another_by_the_hub_both_dialled() {
    assert!(
        leaves_meet("lab/coop/gossip/introduced", "{}", Duration::from_secs(10)),
        "the leaf that listens nowhere never reached the one that listens: the hub did not tell \
         it where the other is, or it did not dial it"
    );
}

/// A peer whose gossip target names clients fails its open in upstream's words
/// (`zenoh/src/net/routing/hat/peer/mod.rs` @ `"\"client\" is not allowed as gossip target"`).
/// Turned red by an engine that opens it, or refuses it by the key alone as a build without
/// gossip does.
#[test]
fn a_peer_whose_gossip_target_names_clients_is_refused_in_upstreams_words() {
    let refused = crate::open(node("", "", r#"{ target: ["peer", "client"] }"#))
        .wait()
        .map(|_| ())
        .expect_err("a target that names clients does not open");
    assert!(
        refused
            .to_string()
            .contains("\"client\" is not allowed as gossip target"),
        "{refused}"
    );
}
