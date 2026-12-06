// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Peers that listen on one UDP multicast group on the loopback, as upstream's runtime joins a
//! multicast locator it listens on (`zenoh-test` @ `open_pairs_multicast`).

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

/// Whether what one member of `endpoint` puts reaches another's subscriber.
fn members_meet(endpoint: &str, key: &str) -> bool {
    let first = member(endpoint);
    let second = member(endpoint);
    let (sender, heard) = std::sync::mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let _subscriber = second
        .declare_subscriber(key)
        .callback(move |_| {
            let _ = sender.lock().unwrap().send(());
        })
        .wait()
        .expect("declares");
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        first.put(key, "hello").wait().expect("puts");
        if heard.recv_timeout(Duration::from_millis(200)).is_ok() {
            return true;
        }
    }
    false
}

/// Two members of an administratively scoped group on a port of their own meet on it. Turned red
/// by a session that does not join a group it listens on.
#[test]
fn members_of_a_scoped_group_on_the_loopback_meet() {
    let endpoint = format!("udp/239.255.77.31:{}#iface=lo", free_port());
    assert!(members_meet(&endpoint, "lab/coop/groups/scoped"));
}

/// A member of a group on the loopback named by its address opens.
#[test]
fn a_member_of_a_group_on_the_loopback_named_by_its_address_opens() {
    let _member = member(&format!(
        "udp/239.255.77.33:{}#iface=127.0.0.1",
        free_port()
    ));
}

/// A member of a group with no interface named opens.
#[test]
fn a_member_of_a_group_with_no_interface_named_opens() {
    let _member = member(&format!("udp/239.255.77.34:{}", free_port()));
}

/// Two members of the all-hosts group on a port of their own meet on it, as upstream's do.
/// Turned red by a session that does not join the all-hosts group, which every host is a member
/// of on each interface that carries multicast.
#[test]
fn members_of_the_all_hosts_group_on_the_loopback_meet() {
    let endpoint = format!("udp/224.0.0.1:{}#iface=lo", free_port());
    assert!(members_meet(&endpoint, "lab/coop/groups/all-hosts"));
}
