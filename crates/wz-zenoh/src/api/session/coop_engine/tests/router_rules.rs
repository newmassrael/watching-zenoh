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
//! engine: a rule that allows a subject hands on what the rule names, whatever of the link names the
//! subject (its NIC, the user it authenticated as), and a query or a liveliness query refused at
//! the router's ingress is ended for whoever asked, as upstream's demultiplexer ends it
//! (`zenoh/src/net/primitives/demux.rs` @
//! `request was blocked by an interceptor, we need to send response final to avoid timeout error`).

use std::time::Duration;

use zenoh_core::Wait;

use super::{free_port, heard, loopback_nics, put_until_heard};
use crate::api::config::Config;

/// A router and two clients of it, the router stating `at_router` and each client `at_clients`.
struct Between {
    _router: crate::Session,
    one: crate::Session,
    other: crate::Session,
}

fn between(at_router: &str, at_clients: [&str; 2]) -> Between {
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let open = |config: &str| {
        let config = Config::from_json5(config).expect("a configuration zenoh reads");
        crate::open(config).wait().expect("the session opens")
    };
    let router = open(&format!(
        r#"{{ mode: "router", listen: {{ endpoints: [{endpoint}] }},
              scouting: {{ multicast: {{ enabled: false }} }}, {at_router} }}"#
    ));
    let [one, other] = at_clients.map(|stated| {
        open(&format!(
            r#"{{ mode: "client", connect: {{ endpoints: [{endpoint}] }},
                  scouting: {{ multicast: {{ enabled: false }} }}, {stated} }}"#
        ))
    });
    Between {
        _router: router,
        one,
        other,
    }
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

/// The subject of a link that sits on the host's loopback NIC.
fn on_loopback() -> String {
    format!("interfaces: {:?}", loopback_nics())
}

/// How a get or a liveliness get under a timeout of thirty seconds ended inside five: `true` with
/// no reply, as one a refusal ends does; `false` with a reply, or not at all.
fn ended_unanswered<T>(replies: &crate::handlers::FifoChannelHandler<T>) -> bool {
    replies.recv_timeout(Duration::from_secs(5)).is_err()
}

/// The messages of a put, its deletion and the subscriber that hears them.
const PUBSUB: &str = r#""put", "delete", "declare_subscriber""#;

/// The messages of a get, its replies and the queryable that gives them.
const QUERY: &str = r#""query", "reply", "declare_queryable""#;

/// Both directions of a face.
const BOTH: &str = r#""ingress", "egress""#;

/// A put of one client is heard by the other.
fn hands_on_a_put(between: &Between) -> bool {
    let (callback, received) = heard();
    let _subscriber = between
        .other
        .declare_subscriber("lab/coop/ruled")
        .callback(callback)
        .wait()
        .expect("declares");
    put_until_heard(&between.one, "lab/coop/ruled", "p", &received).is_some()
}

/// A get of one client is answered by the other's queryable.
fn hands_on_a_get(between: &Between) -> bool {
    let _queryable = between
        .other
        .declare_queryable("lab/coop/ruled")
        .callback(|query| query.reply("lab/coop/ruled", "r").wait().expect("replies"))
        .wait()
        .expect("declares");
    std::thread::sleep(Duration::from_millis(500));
    let replies = between
        .one
        .get("lab/coop/ruled")
        .timeout(Duration::from_secs(5))
        .wait()
        .expect("asks");
    let answered = replies.iter().any(|reply| reply.into_result().is_ok());
    answered
}

/// Turned red by a router's hand that asks the session's rules of what its face reads
/// (`FaceRead` judging by its host), which drops the query and ends it for nobody.
#[test]
fn a_query_a_routers_ingress_refuses_ends_its_get_with_no_reply() {
    let between = between(&rules("deny", r#""ingress""#, r#""query""#, ""), ["", ""]);
    let _queryable = between
        .other
        .declare_queryable("lab/coop/ruled")
        .wait()
        .expect("declares");
    std::thread::sleep(Duration::from_millis(500));
    let replies = between
        .one
        .get("lab/coop/ruled")
        .timeout(Duration::from_secs(30))
        .wait()
        .expect("asks");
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
    std::thread::sleep(Duration::from_millis(500));
    let replies = between
        .one
        .liveliness()
        .get("lab/coop/token")
        .timeout(Duration::from_secs(30))
        .wait()
        .expect("asks");
    assert!(ended_unanswered(&replies));
}

/// Turned red by a router's hand that asks the session's rules, which never saw the key the put
/// is named by declared, or by a link whose NICs the router's rules are not told.
#[test]
fn a_router_that_allows_its_loopback_nic_alone_hands_on_a_put_over_it() {
    assert!(hands_on_a_put(&between(
        &rules("allow", BOTH, PUBSUB, &on_loopback()),
        ["", ""]
    )));
}

/// Turned red as the put's is.
#[test]
fn a_router_that_allows_its_loopback_nic_alone_hands_on_a_get_over_it() {
    assert!(hands_on_a_get(&between(
        &rules("allow", BOTH, QUERY, &on_loopback()),
        ["", ""]
    )));
}

/// Turned red by a router's hand that asks the session's rules, or by a link whose user the
/// router's rules are not told.
#[test]
fn a_router_that_allows_two_users_alone_hands_on_the_put_of_one_to_the_other() {
    let users = super::auth::Dictionary::of("router", "alice:wonder\nbob:builder\n");
    let asking = format!(
        "transport: {{ auth: {{ usrpwd: {{ user: \"router\", password: \"r\", dictionary_file: {} }} }} }}, {}",
        users.quoted(),
        rules("allow", BOTH, PUBSUB, r#"usernames: ["alice", "bob"]"#)
    );
    let as_user = |user: &str, password: &str| {
        format!(
            r#"transport: {{ auth: {{ usrpwd: {{ user: "{user}", password: "{password}" }} }} }}"#
        )
    };
    assert!(hands_on_a_put(&between(
        &asking,
        [&as_user("alice", "wonder"), &as_user("bob", "builder")]
    )));
}

/// CONTROL of the allowing tests: rules that allow a NIC the host does not have hand on nothing.
#[test]
fn a_router_that_allows_another_nic_alone_hands_on_no_put() {
    assert!(!hands_on_a_put(&between(
        &rules("allow", BOTH, PUBSUB, r#"interfaces: ["wz-no-such-nic"]"#),
        ["", ""]
    )));
}
