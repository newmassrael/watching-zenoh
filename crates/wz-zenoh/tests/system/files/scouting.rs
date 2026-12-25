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
// src/api/scouting.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of
// a scout on the host's multicast;
// upstream has no file of them, and none of them is upstream's.

//! A scout and the node that answers it, on a group of the host's loopback: who answers and where it
//! listens, that the scout asks again, and that it ends where it is stopped, on either engine. The
//! windows a scout waits in are read on a clock the test moves in `wz-capi-coop`
//! (`scout/survey_tests.rs`).

use std::net::{Ipv4Addr, UdpSocket};
use std::sync::{mpsc, Mutex};

use wz_host_test_support::loopback_group::loopback_group;
use zenoh::{config::WhatAmI, config::ZenohId, scout, Config, Session, Wait};

use super::{opened, reached_at};

/// The group the scouts of these tests ask, each on a port of its own.
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 231);

/// A group of a test's own, so that no scout or node of another answers in it: its address, and the
/// socket that keeps its port the test's.
fn group() -> (String, UdpSocket) {
    let held = loopback_group(GROUP);
    let port = held.local_addr().expect("its address").port();
    (format!("{GROUP}:{port}"), held)
}

/// A configuration that scouts on `group` by the loopback, if `enabled`, beside what `stated` says.
fn scouting_on(group: &str, enabled: bool, stated: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ scouting: {{ multicast: {{ enabled: {enabled}, address: "{group}",
                                        interface: "127.0.0.1" }} }}, {stated} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// A peer that listens on a port of the loopback and answers a Scout sent to `group`.
fn node(group: &str) -> Session {
    let listens = r#"mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] }"#;
    opened(scouting_on(group, true, listens))
}

/// A scout's callback that tells the id of each node that answers.
fn answers() -> (
    impl Fn(zenoh::scouting::Hello) + Send + Sync + 'static,
    mpsc::Receiver<ZenohId>,
) {
    let (told, heard) = mpsc::channel();
    let told = Mutex::new(told);
    let tell = move |hello: zenoh::scouting::Hello| {
        let _ = told.lock().expect("no callback panicked").send(hello.zid());
    };
    (tell, heard)
}

/// A scout is told who answers and where it listens. It reads the group its configuration states and
/// not whether the configuration enables multicast scouting, which is a session's question, as
/// upstream's does. Turned red by a Hello that names another node or place; never answers with a scout
/// that asks nobody.
#[test]
fn a_scout_is_told_who_answers_and_where_it_listens_whatever_a_session_would_do() {
    let (group, _held) = group();
    let found = node(&group);
    let at = reached_at(&found);
    for enabled in [true, false] {
        let hellos = scout(WhatAmI::Peer, scouting_on(&group, enabled, "")).wait();
        let hello = hellos.expect("scouts").recv().expect("the scout is open");
        assert_eq!(hello.zid(), found.zid());
        assert_eq!(hello.whatami(), WhatAmI::Peer);
        let locators: Vec<String> = hello.locators().iter().map(ToString::to_string).collect();
        assert!(locators.contains(&at), "{at} is named: {locators:?}");
    }
}

/// The scout goes on: a Scout leaves in each of its windows and a node answers each, so a callback is
/// called again for the same node, as upstream's is; stopping the scout ends it before the call
/// returns, and the callback is let go of by then, so nothing is handed to it after. Turned red by a
/// stop that leaves the scout's thread running; never answers with a scout that asks once.
#[test]
fn a_scout_asks_again_until_it_is_stopped_and_then_hands_nothing_more() {
    let (group, _held) = group();
    let found = node(&group);
    let (tell, heard) = answers();
    let scouting = scout(WhatAmI::Peer, scouting_on(&group, true, ""))
        .callback(tell)
        .wait()
        .expect("scouts");
    for _ in 0..2 {
        let answered = heard.recv().expect("the scout goes on");
        assert_eq!(answered, found.zid(), "the same node answers each Scout");
    }
    scouting.stop();
    // What it handed before the stop is read off first; then the callback's end is seen.
    while heard.try_recv().is_ok() {}
    assert_eq!(heard.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

/// The first peers of upstream's second regions scenario (`zenoh/tests/regions/scenario2.rs` @
/// `async fn test_regions_scenario2_order1_putsub() {`): three peers of one region, each on a group of
/// its own and told where those before it listen, keep the peers of no region of theirs in their south,
/// and two such peers on the group of the first find it there. The first holds all four. Turned red by
/// an open that refuses a peer that keeps its south apart on a group; never answers with one that does
/// not scout.
#[cfg(feature = "unstable")]
#[test]
fn peers_of_one_region_on_groups_of_their_own_hold_each_other_and_the_peers_of_the_group() {
    let groups = [group(), group(), group()];
    let peer = |group: &str, connect: &[&str], region: &str| {
        let listens = format!(
            r#"mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
               connect: {{ endpoints: {connect:?} }}, {region}"#
        );
        opened(scouting_on(group, true, &listens))
    };
    let main = r#"region_name: "main",
                  gateway: { south: [{ filters: [{ negated: true, region_names: ["main"] }] }] }"#;
    let first = peer(&groups[0].0, &[], main);
    let first_at = reached_at(&first);
    let second = peer(&groups[1].0, &[&first_at], main);
    let third = peer(&groups[2].0, &[&first_at, &reached_at(&second)], main);
    let south = [(); 2].map(|()| peer(&groups[0].0, &[], ""));
    for other in [&second, &third, &south[0], &south[1]] {
        super::until("the first peer holds the other", || {
            first
                .info()
                .peers_zid()
                .wait()
                .any(|zid| zid == other.zid())
        });
    }
}
