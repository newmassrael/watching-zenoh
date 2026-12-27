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
// derivative and a modified one: what is here are this crate's own tests of a client whose one
// link is to a peer; upstream has no file of them, and none of them is upstream's.

//! A client whose one link is to a peer hears what stands beyond that peer, on the cooperative
//! engine: the peer becomes a node with that client (`CoopConfig::node_at_south`). The sessions
//! meet in the simulated world (`crate::api::sim_world`), each test under each seed of the run.

use std::sync::Arc;

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;

use super::heard;
use crate::api::sim_world::{Node, World};

/// A session of `mode`, listening on the world's address `listens` and dialling `dials`; the world
/// at rest.
fn node(world: &Arc<World>, mode: &str, listens: Option<u16>, dials: Option<u16>) -> Node {
    let locator = |n: Option<u16>| {
        n.map(|n| format!("{:?}", World::locator(n)))
            .unwrap_or_default()
    };
    let (listens, dials) = (locator(listens), locator(dials));
    let session = world.opened(
        &format!(
            r#"{{ mode: "{mode}", listen: {{ endpoints: [{listens}] }}, connect: {{ endpoints: [{dials}] }} }}"#
        ),
        mode,
    );
    world.turns_to_rest();
    session
}

/// A client behind a peer hears a token and a publication of the router beyond it, and the token's
/// end, once each, the token declared before the client came and one after; and the peer's own
/// subscriber hears the client's put, as the router's does. Turned red by a peer that joins no two
/// of its faces (`open_plan::becomes_node`).
#[test]
fn a_client_behind_a_peer_hears_what_stands_beyond_it() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(&world, "router", Some(0), None);
        let peer = node(&world, "peer", Some(1), Some(0));
        let alive = |key: &'static str| {
            let token = router.liveliness().declare_token(key).wait();
            token.expect("the token stands")
        };
        let early = alive("through/token/early");
        let (told, at_router) = heard();
        let _router = router
            .declare_subscriber("through/data")
            .callback(told)
            .wait()
            .expect("the router's subscriber stands");
        let (told, at_peer) = heard();
        let _peer = peer
            .declare_subscriber("through/data")
            .callback(told)
            .wait()
            .expect("the peer's subscriber stands");
        world.turns_to_rest();
        let client = node(&world, "client", None, Some(1));

        // Two subscribers of the client's on one key are each told whole.
        let living = || {
            let (told, tokens) = heard();
            let subscriber = client
                .liveliness()
                .declare_subscriber("through/token/*")
                .history(true)
                .callback(told)
                .wait()
                .expect("the liveliness subscriber stands");
            world.turns_to_rest();
            (subscriber, tokens)
        };
        let both = [living(), living()];
        let (told, at_client) = heard();
        let _client = client
            .declare_subscriber("through/data")
            .callback(told)
            .wait()
            .expect("the client's subscriber stands");
        world.turns_to_rest();
        let late = alive("through/token/late");
        world.turns_to_rest();
        for token in [early, late] {
            token.undeclare().wait().expect("the token is undeclared");
            world.turns_to_rest();
        }
        for (_, tokens) in &both {
            assert_eq!(
                tokens.try_iter().collect::<Vec<_>>(),
                [
                    "through/token/early Put ",
                    "through/token/late Put ",
                    "through/token/early Delete ",
                    "through/token/late Delete ",
                ]
            );
        }

        for (from, payload) in [(&router, "beyond"), (&client, "behind")] {
            from.put("through/data", payload)
                .wait()
                .expect("the put is taken");
            world.turns_to_rest();
        }
        for hears in [&at_router, &at_peer, &at_client] {
            assert_eq!(
                hears.try_iter().collect::<Vec<_>>(),
                ["through/data Put beyond", "through/data Put behind"]
            );
        }
    });
}

/// A client behind a peer under a namespace hears a publication of the router beyond it, under the
/// key the router put it at, and the peer's own put under the namespace. Turned red by a peer whose
/// namespace keeps it from routing for its clients (`open_plan::opens_as_node`).
#[test]
fn a_client_behind_a_peer_under_a_namespace_hears_what_stands_beyond_it() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(&world, "router", Some(0), None);
        let peer = world.opened(
            &format!(
                r#"{{ mode: "peer", namespace: "apart", listen: {{ endpoints: [{:?}] }}, connect: {{ endpoints: [{:?}] }} }}"#,
                World::locator(1),
                World::locator(0)
            ),
            "the peer opens",
        );
        world.turns_to_rest();
        let client = node(&world, "client", None, Some(1));
        let (told, at_client) = heard();
        let _client = client
            .declare_subscriber("**")
            .callback(told)
            .wait()
            .expect("the client's subscriber stands");
        world.turns_to_rest();
        for (from, payload) in [(&router, "beyond"), (&peer, "own")] {
            from.put("through/data", payload)
                .wait()
                .expect("the put is taken");
            world.turns_to_rest();
        }
        assert_eq!(
            at_client.try_iter().collect::<Vec<_>>(),
            ["through/data Put beyond", "apart/through/data Put own"]
        );
    });
}
