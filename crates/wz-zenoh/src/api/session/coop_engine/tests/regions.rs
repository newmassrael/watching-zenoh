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
// zenoh/tests/regions/gossip.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of the gossip of a node whose regions are named
// on the cooperative engine, over the cases of upstream's file.

//! Nodes a gateway places by their region's name, on the cooperative engine: each learns the others
//! of its own region from the gateway's gossip and dials them, and none of another region.

use std::time::{Duration, Instant};

use zenoh_core::Wait;

use crate::api::config::Config;

/// The session a node opens on the address `connect` states, stating `node` beside it. The open is
/// made on a thread of its own, so one that never returns is named by this test and not by the
/// bound of its whole run.
fn opened(named: &str, node: &str, connect: Option<&crate::Session>) -> crate::Session {
    let at = connect.map(reached_at).unwrap_or_default();
    let config = Config::from_json5(&format!(
        r#"{{ listen: {{ endpoints: ["tcp/127.0.0.1:0"] }}, connect: {{ endpoints: [{at}] }},
              scouting: {{ multicast: {{ enabled: false }} }}, {node} }}"#
    ))
    .expect("a configuration zenoh reads");
    let (opened, opening) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = opened.send(crate::open(config).wait());
    });
    opening
        .recv_timeout(Duration::from_secs(30))
        .unwrap_or_else(|_| panic!("the open of {named} does not end"))
        .unwrap_or_else(|refused| panic!("{named} does not open: {refused}"))
}

/// Where `session` listens, as a configuration names it.
fn reached_at(session: &crate::Session) -> String {
    let at = session
        .info()
        .locators()
        .wait()
        .into_iter()
        .next()
        .expect("where it listens");
    format!("{:?}", at.to_string())
}

/// The zids of the nodes `session` holds a transport to, in order.
fn reached_by(session: &crate::Session) -> Vec<String> {
    let mut zids: Vec<String> = session
        .info()
        .transports()
        .wait()
        .map(|transport| transport.zid().to_string())
        .collect();
    zids.sort();
    zids
}

/// The zids of `sessions`, in order.
fn zids_of<const N: usize>(sessions: [&crate::Session; N]) -> Vec<String> {
    let mut zids = sessions.map(|session| session.zid().to_string()).to_vec();
    zids.sort();
    zids
}

/// The peers of two regions under one router and of one under another each hold a transport to
/// their router and to the peer of their region, and to no other node. Turned red by an open that
/// waits for a link a gateway's regions never give it, a peer that does not announce the region its
/// document names, or a gossip that names a node to a region it is not of.
#[test]
fn the_peers_of_a_region_reach_each_other_and_none_of_another() {
    let south = |names: &[&str]| {
        let regions: Vec<String> = names
            .iter()
            .map(|name| format!(r#"{{ filters: [{{ region_names: ["{name}"] }}] }}"#))
            .collect();
        format!(
            r#"mode: "router", gateway: {{ south: [{}] }}"#,
            regions.join(",")
        )
    };
    let peer = |region: &str| format!(r#"mode: "peer", region_name: "{region}""#);
    let one = opened("the first router", &south(&["region1", "region2"]), None);
    let two = opened("the second router", &south(&["region3"]), Some(&one));
    let peers = [
        ("region1", &one),
        ("region1", &one),
        ("region2", &one),
        ("region2", &one),
        ("region3", &two),
        ("region3", &two),
    ]
    .map(|(region, router)| opened(region, &peer(region), Some(router)));
    let [a, b, c, d, e, f] = &peers;
    for (peer, reaches) in [
        (a, zids_of([&one, b])),
        (b, zids_of([&one, a])),
        (c, zids_of([&one, d])),
        (d, zids_of([&one, c])),
        (e, zids_of([&two, f])),
        (f, zids_of([&two, e])),
    ] {
        let deadline = Instant::now() + Duration::from_secs(20);
        while reached_by(peer) != reaches && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(reached_by(peer), reaches);
    }
}
