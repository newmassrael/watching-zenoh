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
// tests/acl.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of
// a router's access rules that name a NIC of the host;
// upstream has no file of them, and none of them is upstream's.

//! The access rules (`access_control`) of a router that allow the NIC its links sit on, on the
//! cooperative engine: the host's stack names the NIC of a link over its loopback. What else a router's
//! rules decide, the rules that allow a NIC no link sits on among it, is read in the simulated world
//! (`coop_engine::tests::router_rules`).

use wz_host_test_support::stall::until;
use zenoh::{Config, Session, Wait};

use super::{loopback_nics, matched, opened, reached_at};

/// A router that allows a put, a get and what each reaches both ways to the links that sit on the
/// host's loopback NIC alone, and two clients of it.
fn between() -> [Session; 3] {
    let stated = |json5: &str| opened(Config::from_json5(json5).expect("a configuration"));
    let router = stated(&format!(
        r#"{{ mode: "router", listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              access_control: {{
                enabled: true,
                default_permission: "deny",
                rules: [{{ id: "rule", permission: "allow", flows: ["ingress", "egress"],
                          messages: ["put", "declare_subscriber",
                                     "query", "reply", "declare_queryable"],
                          key_exprs: ["**"] }}],
                subjects: [{{ id: "subject", interfaces: {:?} }}],
                policies: [{{ rules: ["rule"], subjects: ["subject"] }}],
              }} }}"#,
        loopback_nics()
    ));
    let at = reached_at(&router);
    let client = || {
        stated(&format!(
            r#"{{ mode: "client", connect: {{ endpoints: [{at:?}] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
    };
    let [one, other] = [client(), client()];
    [router, one, other]
}

/// A put and a get of one client are answered by the other's entities across the router, the get to its
/// end. Turned red by a get whose end never comes, which its deadline then ends with an error of its own,
/// as where the answering session's read fails once its callback returned. Never answers
/// with a router's hand that asks the session's rules, which never saw the key the put is named by
/// declared, or with a link whose NICs the router's rules are not told.
#[test]
fn a_router_that_allows_its_loopback_nic_alone_hands_on_a_put_and_a_get_over_it() {
    let [_router, one, other] = between();
    let subscriber = other.declare_subscriber("lab/ruled/put").wait();
    let subscriber = subscriber.expect("declares");
    let publisher = one.declare_publisher("lab/ruled/put").wait();
    let publisher = publisher.expect("declares");
    matched(&publisher);
    publisher.put("p").wait().expect("puts");
    let heard = subscriber.recv().expect("the subscriber stands");
    assert_eq!(heard.payload().to_bytes(), b"p".as_slice());

    let _queryable = other
        .declare_queryable("lab/ruled/get")
        .callback(|query| query.reply("lab/ruled/get", "r").wait().expect("replies"))
        .wait()
        .expect("declares");
    let querier = one.declare_querier("lab/ruled/get").wait();
    let querier = querier.expect("declares");
    until("the queryable reaching the asker", || {
        let status = querier.matching_status().wait();
        status.expect("a matching status").matching()
    });
    let replies = querier.get().wait().expect("asks");
    let answered: Vec<bool> = replies.iter().map(|reply| reply.result().is_ok()).collect();
    assert_eq!(answered, [true], "the reply, and no word of a deadline");
}
