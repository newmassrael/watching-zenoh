//
// Copyright (c) 2024 ZettaScale Technology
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
// tests/acl.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a router's access
// rules between two clients on the cooperative engine, over the cases of upstream's file.

//! The access rules (`access_control`) of a router between two clients of it, on the cooperative
//! engine: a rule that allows a subject hands on what the rule names to the subjects it names and to
//! no other, and a query or a liveliness query refused at the router's ingress is ended for whoever
//! asked, as upstream's demultiplexer ends it (`zenoh/src/net/primitives/demux.rs` @
//! `request was blocked by an interceptor, we need to send response final to avoid timeout error`).
//! The sessions meet in the simulated world (`crate::api::sim_world`); the NIC a link of the host
//! sits on is the host's (`tests/system/files/router_rules.rs`).

use std::sync::Arc;

use zenoh_core::Wait;

use super::heard;
use crate::api::sim_world::{Node, World};

/// The messages of a put, its deletion and the subscriber that hears them.
const PUBSUB: &str = r#""put", "delete", "declare_subscriber""#;

/// Both directions of a face.
const BOTH: &str = r#""ingress", "egress""#;

/// A router that listens on `at` and states `stated` beside it.
fn router(at: &str, stated: &str) -> String {
    format!(
        r#"{{ mode: "router", listen: {{ endpoints: [{at:?}] }},
              scouting: {{ multicast: {{ enabled: false }} }}, {stated} }}"#
    )
}

/// A client that dials `at` and states `stated` beside it.
fn client(at: &str, stated: &str) -> String {
    format!(
        r#"{{ mode: "client", connect: {{ endpoints: [{at:?}] }},
              scouting: {{ multicast: {{ enabled: false }} }}, {stated} }}"#
    )
}

/// Rules that answer `permission` for `messages` on `flows` to the subject `subject` and the other
/// answer for the rest.
fn rules(permission: &str, flows: &str, messages: &str, subject: &str) -> String {
    let rest = if permission == "allow" {
        "deny"
    } else {
        "allow"
    };
    format!(
        r#"access_control: {{
            enabled: true,
            default_permission: "{rest}",
            rules: [{{ id: "rule", permission: "{permission}", flows: [{flows}],
                      messages: [{messages}], key_exprs: ["**"] }}],
            subjects: [{{ id: "subject", {subject} }}],
            policies: [{{ rules: ["rule"], subjects: ["subject"] }}],
        }}"#
    )
}

/// A router and two clients of it, in a world at rest.
struct Between {
    world: Arc<World>,
    _router: Node,
    one: Node,
    other: Node,
}

/// A router stating `at_router` and two clients of it, each stating its own of `at_clients`.
fn between(at_router: &str, at_clients: [&str; 2]) -> Between {
    let world = World::new();
    let at = World::locator(0);
    let router = world.opened(&router(&at, at_router), "the router opens");
    let [one, other] =
        at_clients.map(|stated| world.opened(&client(&at, stated), "a client of it opens"));
    world.turns_to_rest();
    Between {
        world,
        _router: router,
        one,
        other,
    }
}

/// Whether what a get or a liveliness get asked is ended with no reply: its channel is closed and
/// holds none.
fn ended_unanswered<T>(replies: &crate::handlers::FifoChannelHandler<T>) -> bool {
    replies.try_recv().is_err()
}

/// Whether a put of one client, made once the world rests, is heard by the other.
fn hands_on_a_put(between: &Between) -> bool {
    let (callback, received) = heard();
    let _subscriber = between
        .other
        .declare_subscriber("lab/coop/ruled")
        .callback(callback)
        .wait()
        .expect("declares");
    between.world.turns_to_rest();
    between.one.put("lab/coop/ruled", "p").wait().expect("puts");
    between.world.turns_to_rest();
    received.try_recv().is_ok()
}

/// The get is ended well inside its timeout of thirty seconds, in the second of the world's time
/// the world settles in. Turned red by a router's hand that asks the session's rules of what its
/// face reads (`FaceRead` judging by its host), which drops the query and ends it for nobody.
#[test]
fn a_query_a_routers_ingress_refuses_ends_its_get_with_no_reply() {
    let between = between(&rules("deny", r#""ingress""#, r#""query""#, ""), ["", ""]);
    let _queryable = between
        .other
        .declare_queryable("lab/coop/ruled")
        .wait()
        .expect("declares");
    between.world.turns_to_rest();
    let replies = between
        .one
        .get("lab/coop/ruled")
        .timeout(std::time::Duration::from_secs(30))
        .wait()
        .expect("asks");
    between.world.turns_to_rest();
    assert!(ended_unanswered(&replies));
}

/// Turned red as the get's is.
#[test]
fn a_liveliness_query_a_routers_ingress_refuses_ends_its_get_with_no_reply() {
    let between = between(
        &rules("deny", r#""ingress""#, r#""liveliness_query""#, ""),
        ["", ""],
    );
    let _token = between
        .other
        .liveliness()
        .declare_token("lab/coop/token")
        .wait()
        .expect("declares");
    between.world.turns_to_rest();
    let replies = between
        .one
        .liveliness()
        .get("lab/coop/token")
        .timeout(std::time::Duration::from_secs(30))
        .wait()
        .expect("asks");
    between.world.turns_to_rest();
    assert!(ended_unanswered(&replies));
}

/// Whether a put of the user alice is heard by the user bob through a router that asks both for
/// their passwords and allows `subject` alone; `named` names the router's dictionary file apart.
fn two_users_meet(named: &str, subject: &str) -> bool {
    let users = super::auth::Dictionary::of(named, "alice:wonder\nbob:builder\n");
    let asking = format!(
        "transport: {{ auth: {{ usrpwd: {{ user: \"router\", password: \"r\", dictionary_file: {} }} }} }}, {}",
        users.quoted(),
        rules("allow", BOTH, PUBSUB, subject)
    );
    let as_user = |user: &str, password: &str| {
        format!(
            r#"transport: {{ auth: {{ usrpwd: {{ user: "{user}", password: "{password}" }} }} }}"#
        )
    };
    hands_on_a_put(&between(
        &asking,
        [&as_user("alice", "wonder"), &as_user("bob", "builder")],
    ))
}

/// Turned red by a router's hand that asks the session's rules, or by a link whose user the
/// router's rules are not told.
#[test]
fn a_router_that_allows_two_users_alone_hands_on_the_put_of_one_to_the_other() {
    assert!(two_users_meet(
        "two-users",
        r#"usernames: ["alice", "bob"]"#
    ));
}

/// CONTROL of the allowing test: rules that allow neither client's user hand on nothing.
#[test]
fn a_router_that_allows_another_user_alone_hands_on_no_put() {
    assert!(!two_users_meet("other-user", r#"usernames: ["carol"]"#));
}

/// Rules that allow a NIC neither client's link sits on hand on nothing; rules that name no NIC do
/// (the CONTROL). The NIC a link of the host does sit on is the host's to name
/// (`tests/system/files/router_rules.rs`). Turned red by a rule read without its NICs.
#[test]
fn a_router_that_allows_another_nic_alone_hands_on_no_put() {
    let allowing = |subject: &str| rules("allow", BOTH, PUBSUB, subject);
    assert!(hands_on_a_put(&between(&allowing(""), ["", ""])));
    let elsewhere = allowing(r#"interfaces: ["wz-no-such-nic"]"#);
    assert!(!hands_on_a_put(&between(&elsewhere, ["", ""])));
}

/// A node that denies `secret/**` tells a client of it of the token another holds on an allowed key,
/// by its liveliness get and its subscriber's history alike, and of none on a denied one, in either
/// role. Turned red by a peer whose rules keep it
/// from routing for its clients (`open_plan::opens_as_node`), or by a node that hands a denied token on.
#[test]
fn a_node_that_denies_a_key_tells_of_the_tokens_on_the_others() {
    const TOKENS: &str =
        r#""liveliness_token", "declare_liveliness_subscriber", "liveliness_query""#;
    let denying = format!(
        r#"access_control: {{
            enabled: true,
            default_permission: "allow",
            rules: [{{ id: "denied", permission: "deny", flows: [{BOTH}],
                      messages: [{TOKENS}], key_exprs: ["secret/**"] }}],
            subjects: [{{ id: "anyone" }}],
            policies: [{{ rules: ["denied"], subjects: ["anyone"] }}],
        }}"#
    );
    for mode in ["router", "peer"] {
        let world = World::new();
        let at = World::locator(0);
        let stated = router(&at, &denying).replacen("router", mode, 1);
        let _node = world.opened(&stated, "the node opens");
        let [holder, asker] =
            ["the holder", "the asker"].map(|named| world.opened(&client(&at, ""), named));
        world.turns_to_rest();
        let _tokens = ["secret/alive", "public/alive"].map(|key| {
            holder
                .liveliness()
                .declare_token(key)
                .wait()
                .expect("declares")
        });
        world.turns_to_rest();
        let (told, heard) = heard();
        let _subscriber = asker
            .liveliness()
            .declare_subscriber("**")
            .history(true)
            .callback(told)
            .wait()
            .expect("subscribes");
        let replies = asker.liveliness().get("**").wait().expect("asks");
        world.turns_to_rest();
        let answered: Vec<String> = replies
            .try_iter()
            .map(|reply| {
                let sample = reply.into_result().expect("a token");
                sample.key_expr().to_string()
            })
            .collect();
        assert_eq!(
            answered,
            ["public/alive"],
            "the get of a client of a {mode}"
        );
        assert_eq!(
            heard.try_iter().collect::<Vec<_>>(),
            ["public/alive Put "],
            "the subscriber of a client of a {mode}"
        );
    }
}
