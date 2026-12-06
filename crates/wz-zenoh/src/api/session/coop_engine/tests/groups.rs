// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Peers that listen on one UDP multicast group, as upstream's runtime joins a multicast locator
//! it listens on (`zenoh-test` @ `open_pairs_multicast`), under zenoh's default
//! `transport/multicast/max_sessions` of 1000, which upstream holds in a map of its peers.

use std::time::{Duration, Instant};

use zenoh_core::Wait;

use super::free_port;
use crate::api::config::Config;

/// A peer that looks for nobody by scouting and listens on `endpoint` alone.
fn member(endpoint: &str) -> crate::Session {
    crate::open(
        Config::from_json5(&format!(
            r#"{{ mode: "peer",
                  listen: {{ endpoints: ["{endpoint}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads"),
    )
    .wait()
    .unwrap_or_else(|e| panic!("a member of {endpoint} opens: {e}"))
}

/// Two members of a group on a port of their own on the loopback meet on it: what one puts the
/// other's subscriber hears. Turned red by a session that refuses the group for a member cap
/// above the rows its build fixes, which zenoh's default states.
#[test]
fn members_of_a_group_on_a_port_of_their_own_meet() {
    let endpoint = format!("udp/239.255.77.31:{}#iface=lo", free_port());
    let first = member(&endpoint);
    let second = member(&endpoint);
    let (sender, heard) = std::sync::mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let _subscriber = second
        .declare_subscriber("lab/coop/groups/met")
        .callback(move |_| {
            let _ = sender.lock().unwrap().send(());
        })
        .wait()
        .expect("declares");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut met = false;
    while !met && Instant::now() < deadline {
        first
            .put("lab/coop/groups/met", "hello")
            .wait()
            .expect("puts");
        met = heard.recv_timeout(Duration::from_millis(200)).is_ok();
    }
    assert!(met, "the members of the group met");
}
