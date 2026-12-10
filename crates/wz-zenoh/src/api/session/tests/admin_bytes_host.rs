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
// derivative and a modified one: what is here are this crate's own tests of a router's admin
// space over the host's loopback; upstream has no file of them, and none of them is upstream's.

//! The admin space the tokio engine's router answers over the host's loopback, judged against the
//! fixed bytes of `admin_bytes.expected` by the judge the cooperative engine's half in the
//! simulated world reads (`admin_bytes`). The tokio engine runs on the host's sockets and clock
//! alone, so this half has the host as its ground and goes with that engine.

use std::time::{Duration, Instant};

use super::admin_bytes::{
    client_config, declare_three, differs, expected, holds_the_declarations, line_of, named,
    one_byte_changed, router_config, space,
};
use super::*;

/// How long the router is given to hold what the client declared: a guard against a hang.
const WAIT: Duration = Duration::from_secs(10);

/// Each document the router answers its own query on its whole space with, named
/// (`admin_bytes::named`).
fn answered(session: &Session, router_at: &str) -> String {
    let replies = session
        .get(space().as_str())
        .wait()
        .expect("the router asks");
    let mut lines = Vec::new();
    while let Ok(Some(reply)) = replies.recv_timeout(Duration::from_secs(2)) {
        lines.extend(line_of(&reply));
    }
    named(lines, router_at)
}

/// A router of the tokio engine holding one client that declared a subscriber, a queryable and a
/// token answers the expected bytes: its root with the client's session, its metrics, its
/// configuration, each entity with its sources, its graph, its tables' limits and its surface.
/// CONTROL: the same answer against the expected bytes with one byte changed is judged other bytes.
/// Turned red by an answer that adds or drops a document, or another byte of one.
#[test]
fn a_router_answers_its_admin_space_in_the_bytes_of_the_tokio_engine() {
    let router_at = format!("tcp/127.0.0.1:{}", unautoselected_port());
    let router = open(router_config(&router_at))
        .wait()
        .expect("the router opens");
    let client = open(client_config(&router_at))
        .wait()
        .expect("the client opens");
    let _declared = declare_three(&client);
    // The router holds the three once their legs answer; what it answers then is compared.
    let deadline = Instant::now() + WAIT;
    let mut text = answered(&router, &router_at);
    while !holds_the_declarations(&text) {
        assert!(
            Instant::now() < deadline,
            "the router never held the client's declarations:\n{text}"
        );
        std::thread::sleep(Duration::from_millis(200));
        text = answered(&router, &router_at);
    }
    let expected = expected();
    if let Some(difference) = differs(&text, &expected) {
        panic!("the router answered other bytes than the expected.\n{difference}");
    }
    assert!(
        differs(&text, &one_byte_changed(&expected)).is_some(),
        "CONTROL: one byte of the expected changed is judged other bytes"
    );
}
