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
// zenoh/tests/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of the puts of two peers of one UDP group
// on the cooperative engine, over the cases of upstream's file.

//! What a peer puts on a UDP group it joined reaches the other peer of it, on the cooperative
//! engine: one that fits a datagram and one that takes many.

use std::time::Duration;

use zenoh_core::Wait;

use crate::api::config::Config;

/// A peer that joined the group `at` and looks for nobody.
fn joined(at: &str) -> crate::Session {
    let config = Config::from_json5(&format!(
        r#"{{ mode: "peer", listen: {{ endpoints: ["{at}"] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    crate::open(config).wait().expect("the peer opens")
}

/// The second peer joins the port the first was given. Turned red by a group joined on port 0
/// whose session does not say the port it was given, by a put whose fragments the group's other
/// end does not put together, or by one that reads a datagram into less than the group's batch.
#[test]
fn a_put_of_a_datagram_and_one_of_many_each_cross_a_group() {
    let putting_to = joined("udp/224.0.0.1:0");
    let group = putting_to
        .info()
        .locators()
        .wait()
        .into_iter()
        .map(|locator| locator.to_string())
        .find(|locator| locator.starts_with("udp/"))
        .expect("the group it joined");
    let putting = joined(&group);
    for size in [1_024, 100_000] {
        let (sender, received) = std::sync::mpsc::channel();
        let subscriber = putting_to
            .declare_subscriber("lab/coop/group")
            .callback(move |sample| {
                let _ = sender.send(sample.payload().len());
            })
            .wait()
            .expect("declares");
        std::thread::sleep(Duration::from_millis(500));
        putting
            .put("lab/coop/group", vec![0u8; size])
            .congestion_control(crate::qos::CongestionControl::Block)
            .wait()
            .expect("puts");
        assert_eq!(
            received.recv_timeout(Duration::from_secs(10)).ok(),
            Some(size)
        );
        subscriber.undeclare().wait().expect("undeclares");
        std::thread::sleep(Duration::from_millis(500));
    }
}
