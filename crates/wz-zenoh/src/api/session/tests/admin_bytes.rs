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
// space; upstream has no file of them, and none of them is upstream's.

//! The admin space a router answers, byte for byte, whichever engine runs it: every document under
//! `@/<zid>/router/**` a router holding one client answers its own query with, as (key, encoding,
//! payload), against the bytes the tokio engine answered (`admin_bytes.expected`). The test runs
//! in a build of either engine, so both are held to the same bytes.
//!
//! The router asks its own space, so no reply waits on a link. The ports the stack hands out are
//! the only bytes no engine chooses, and they and the crate's version are named before the
//! comparison.

use std::time::{Duration, Instant};

use super::*;

/// The router's id, as zenoh prints it.
const ROUTER: &str = "a1b2c3d4e5f60718";
/// The client's id.
const CLIENT: &str = "f1e2d3c4b5a69788";
/// The bytes the tokio engine's router answers, the ports and the version named.
const EXPECTED: &str = include_str!("admin_bytes.expected");
/// How long the router is given to hold what the client declared: a guard against a hang.
const WAIT: Duration = Duration::from_secs(10);

fn router(port: u16) -> Session {
    open(
        Config::from_json5(&format!(
            r#"{{ id: "{ROUTER}", mode: "router",
                  listen: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }},
                  adminspace: {{ enabled: true }} }}"#
        ))
        .expect("a configuration zenoh reads"),
    )
    .wait()
    .expect("the router opens")
}

fn client(port: u16) -> Session {
    open(
        Config::from_json5(&format!(
            r#"{{ id: "{CLIENT}", mode: "client",
                  connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads"),
    )
    .wait()
    .expect("the client opens")
}

/// Each document the router answers its own query on its whole space with, one line each,
/// `key`, encoding and payload separated by a tab, sorted, the ports and the crate's version named.
fn answered(session: &Session, router_port: u16) -> String {
    let space = format!("@/{ROUTER}/router/**");
    let replies = session.get(space.as_str()).wait().expect("the router asks");
    let mut lines = Vec::new();
    while let Ok(Some(reply)) = replies.recv_timeout(Duration::from_secs(2)) {
        let Ok(sample) = reply.result() else {
            continue;
        };
        lines.push(format!(
            "{}\t{}\t{}",
            sample.key_expr(),
            sample.encoding(),
            String::from_utf8_lossy(&sample.payload().to_bytes()),
        ));
    }
    lines.sort();
    name_ports(&(lines.join("\n") + "\n"), router_port)
        .replace(env!("CARGO_PKG_VERSION"), "<version>")
}

/// `text` with the router's port named `<router>` and every other loopback port `<client>`:
/// the router listens on the one, and the client's link comes from a port the stack chose.
fn name_ports(text: &str, router_port: u16) -> String {
    const LOOPBACK: &str = "127.0.0.1:";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(LOOPBACK) {
        let (before, after) = rest.split_at(at + LOOPBACK.len());
        out.push_str(before);
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        match after[..digits].parse::<u16>() {
            Ok(port) if port == router_port => out.push_str("<router>"),
            Ok(_) => out.push_str("<client>"),
            Err(_) => {}
        }
        rest = &after[digits..];
    }
    out.push_str(rest);
    out
}

/// A router holding one client that declared a subscriber, a queryable and a token answers the
/// bytes the tokio engine's router answers: its root with the client's session, its metrics, its
/// configuration, each entity with its sources, its graph, its tables' limits and its surface.
/// Turned red by an engine that answers a document the other does not, or another byte of one.
#[test]
fn a_router_answers_its_admin_space_in_the_bytes_of_the_tokio_engine() {
    let port = unautoselected_port();
    let router = router(port);
    let client = client(port);
    let _subscriber = client
        .declare_subscriber("demo/admin/sub")
        .callback(|_| {})
        .wait()
        .expect("the client subscribes");
    let _queryable = client
        .declare_queryable("demo/admin/qbl")
        .callback(|_| {})
        .wait()
        .expect("the client declares a queryable");
    let _token = client
        .liveliness()
        .declare_token("demo/admin/token")
        .wait()
        .expect("the client declares a token");
    // The router holds the three once their legs answer; what it answers then is compared.
    let deadline = Instant::now() + WAIT;
    let mut text = answered(&router, port);
    while [
        "subscriber/demo/admin/sub",
        "queryable/demo/admin/qbl",
        "token/demo/admin/token",
    ]
    .iter()
    .any(|leg| !text.contains(leg))
    {
        assert!(
            Instant::now() < deadline,
            "the router never held the client's declarations:\n{text}"
        );
        std::thread::sleep(Duration::from_millis(200));
        text = answered(&router, port);
    }
    assert!(
        text == EXPECTED,
        "the router answered other bytes than the tokio engine's.\n--- answered ---\n{text}--- \
         expected ---\n{EXPECTED}--- end ---"
    );
}
