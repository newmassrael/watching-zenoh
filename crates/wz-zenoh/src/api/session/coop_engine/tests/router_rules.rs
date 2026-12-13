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
// zenoh/tests/acl.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a router's access
// rules between two clients on the cooperative engine, over the cases of upstream's file.

//! The access rules (`access_control`) of a router between two clients of it, on the cooperative
//! engine: a rule that allows a subject hands on what the rule names to the subjects it names and to
//! no other, and a query or a liveliness query refused at the router's ingress is ended for whoever
//! asked, as upstream's demultiplexer ends it (`zenoh/src/net/primitives/demux.rs` @
//! `request was blocked by an interceptor, we need to send response final to avoid timeout error`).
//! The sessions meet in the simulated world (`crate::api::sim_world`); the NIC a link of the host
//! sits on is the host's (`router_rules_host`).

use std::sync::Arc;

use zenoh_core::Wait;

use super::access_rules::{client, router, rules, BOTH, PUBSUB};
use super::heard;
use crate::api::sim_world::{Node, World};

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
