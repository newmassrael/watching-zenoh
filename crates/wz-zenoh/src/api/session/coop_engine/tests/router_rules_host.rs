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

//! The access rules (`access_control`) of a router that allow the NIC its links sit on, on the
//! cooperative engine: the host's stack names the NIC of a link over its loopback, so these run on
//! the host's sockets and clock. What else a router's rules decide is read in the simulated world
//! (`router_rules`).

use std::time::{Duration, Instant};

use zenoh_core::Wait;

use super::access_rules::{client, router, rules, BOTH, PUBSUB};
use super::{free_port, heard, loopback_nics, put_until_heard};
use crate::api::config::Config;

/// The messages of a get, its replies and the queryable that gives them.
const QUERY: &str = r#""query", "reply", "declare_queryable""#;

/// A router that allows `messages` both ways to the links that sit on one of `nics` alone, and two
/// clients of it over the host's loopback.
fn between(messages: &str, nics: &[String]) -> [crate::Session; 3] {
    let on_nics = format!("interfaces: {nics:?}");
    let at = format!("tcp/127.0.0.1:{}", free_port());
    let allowing = router(&at, &rules("allow", BOTH, messages, &on_nics));
    [allowing, client(&at, ""), client(&at, "")].map(|config| {
        let config = Config::from_json5(&config).expect("a configuration zenoh reads");
        crate::open(config).wait().expect("the session opens")
    })
}

/// Whether a put of one client of a router that allows `nics` alone is heard by the other.
fn hands_on_a_put(nics: &[String]) -> bool {
    let [_router, one, other] = between(PUBSUB, nics);
    let (callback, received) = heard();
    let _subscriber = other
        .declare_subscriber("lab/coop/ruled")
        .callback(callback)
        .wait()
        .expect("declares");
    put_until_heard(&one, "lab/coop/ruled", "p", &received).is_some()
}

/// Turned red by a router's hand that asks the session's rules, which never saw the key the put
/// is named by declared, or by a link whose NICs the router's rules are not told.
#[test]
fn a_router_that_allows_its_loopback_nic_alone_hands_on_a_put_over_it() {
    assert!(hands_on_a_put(&loopback_nics()));
}

/// CONTROL of the put: rules that allow a NIC the host does not have hand on nothing.
#[test]
fn a_router_that_allows_another_nic_alone_hands_on_no_put() {
    assert!(!hands_on_a_put(&["wz-no-such-nic".to_owned()]));
}

/// Turned red as the put's is.
#[test]
fn a_router_that_allows_its_loopback_nic_alone_hands_on_a_get_over_it() {
    let [_router, one, other] = between(QUERY, &loopback_nics());
    let _queryable = other
        .declare_queryable("lab/coop/ruled")
        .callback(|query| query.reply("lab/coop/ruled", "r").wait().expect("replies"))
        .wait()
        .expect("declares");
    // A get asked before the queryable's declaration reached the router is ended with no reply,
    // so it is asked again; the deadline is a stall guard alone.
    let stall = Instant::now() + Duration::from_secs(10);
    let mut answered = false;
    while !answered && Instant::now() < stall {
        let replies = one
            .get("lab/coop/ruled")
            .timeout(Duration::from_secs(5))
            .wait()
            .expect("asks");
        answered = replies.iter().any(|reply| reply.into_result().is_ok());
    }
    assert!(answered);
}
