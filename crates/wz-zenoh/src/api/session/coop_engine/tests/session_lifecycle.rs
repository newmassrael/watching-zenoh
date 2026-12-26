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
// derivative and a modified one: what is here are this crate's own tests of the lifecycle queries a
// node of the cooperative engine hosts; upstream has no file of them, and none of them is
// upstream's.

//! The lifecycle queries of a node (`Session::host_session_lifecycle`) as its peers ask them: they
//! are answered on the node's own keys, and a peer whose link proves no key commands nothing by the
//! zid it states. The sessions meet in the simulated world (`crate::api::sim_world`), whose links
//! prove none. What a granted commander's command does to the links is the engine's
//! (`wz_capi_coop::lifecycle`), and is tested there.

use wz_host_test_support::seeds::each_seed;
use wz_open_plan::lifecycle_seal::NodeKey;

use super::queries::answers;
use crate::api::{session_lifecycle::LifecyclePolicy, sim_world::World};

/// The declaration of a node commanded by the zid `a2`.
const DECLARATION: &str =
    "[[endpoint]]\nrole = \"commander\"\nzid = \"a2\"\nverbs = \"close, reset, status\"\n";

/// A node that hosts its lifecycle queries lists its verbs to a peer, answers under its own zid and
/// role, refuses the close a peer asks by the zid it states and proved nothing of, and keeps that
/// peer. A second host of them on the node is refused, and the first still answers alone. Turned
/// red by queryables declared on other keys, a requester read off the stated zid, or a second host
/// that answers beside the first.
#[test]
fn a_node_answers_its_lifecycle_queries_and_takes_no_command_by_a_stated_zid() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [node, peer] = world.two_peers([r#"id: "a1""#, r#"id: "a2""#]);
        let verbs = "@/a1/peer/session/verbs";
        assert_eq!(
            answers(&world, &peer, verbs),
            [""; 0],
            "CONTROL: a node that hosts none"
        );
        let policy = LifecyclePolicy::from_declaration(DECLARATION).expect("a declaration");
        let hosted = node.host_session_lifecycle(policy).expect("hosted");
        assert!(
            hosted.key_exprs().iter().any(|key| key == verbs),
            "{hosted:?}"
        );
        assert_eq!(
            hosted.unsealed(),
            Some("the node was given no key of its zid")
        );
        world.turns_to_rest();
        let again = LifecyclePolicy::from_declaration(DECLARATION).expect("a declaration");
        node.host_session_lifecycle(again)
            .expect_err("a second host of the node's queries");
        assert_eq!(
            answers(&world, &peer, verbs),
            [r#"{"verbs":["close","reset","status"]}"#]
        );
        let closed = answers(&world, &peer, "@/a1/peer/session/close/a2");
        let [closed] = closed.as_slice() else {
            panic!("one answer: {closed:?}");
        };
        assert!(
            closed.starts_with(r#"{"verdict":"refused""#),
            "a zid stated is no zid proved: {closed}"
        );
        assert_eq!(world.streams(), (1, 1), "the refused close ends no link");
    });
}

/// A node handed the key of another zid than its own hosts the queries and refuses every sealed
/// command, saying why. Turned red by the key taken as the node's, or by the queries not hosted.
#[test]
fn a_key_of_another_zid_leaves_the_node_with_no_seal() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [node, _peer] = world.two_peers([r#"id: "a1""#, r#"id: "a2""#]);
        let policy = LifecyclePolicy {
            node_key: Some(NodeKey::generate().expect("a key")),
            ..LifecyclePolicy::default()
        };
        let hosted = node.host_session_lifecycle(policy).expect("hosted");
        let why = hosted.unsealed().expect("no seal");
        assert!(why.contains("not the key of its zid"), "{why}");
        assert!(!hosted.key_exprs().is_empty());
    });
}
