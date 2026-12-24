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
// derivative and a modified one: what is here are this crate's own tests of a session's
// interceptors on the cooperative engine; upstream has no file of them, and none of them is
// upstream's.

//! The interceptors a document states for a session's links on the cooperative engine, as
//! upstream's default build runs them: the access control (`access_control`,
//! `zenoh/src/net/routing/interceptor/access_control.rs` @
//! `impl InterceptorTrait for IngressAclEnforcer {`), the downsampling (`downsampling`, one
//! message of a key per interval on each link, `zenoh/src/net/routing/interceptor/downsampling.rs`
//! @ `*latest_message_timestamp = timestamp;`), the size limit (`low_pass_filter`,
//! `zenoh/src/net/routing/interceptor/low_pass.rs` @
//! `impl InterceptorTrait for LowPassInterceptor {`) and the QoS overwrite (`qos/network`,
//! `zenoh/src/net/routing/interceptor/qos_overwrite.rs` @ `if let Some(e) = self.overwrite.express {`).
//! Each is stated by one end of a link between two peers, and the other end hears what upstream's
//! would. The sessions meet in the simulated world (`crate::api::sim_world`), each test under each
//! seed of the run, so what is not heard once the world rests was refused.
//!
//! A rule narrowed to a NIC is the engine's to judge on a link its host's stack names
//! (`wz-capi-coop`, `tests/access_rules_host.rs`).

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;

use super::heard;
use super::two_peers::told;
use crate::api::sim_world::World;
use crate::qos::Priority;

/// The samples a listener stating `at_listener` hears on `lab/coop/**` of the puts `puts` of a
/// peer that dials it stating `at_dialler`, each as `<key> Put <payload>`, in the order heard, in a
/// world of `seed`.
fn heard_of(seed: u64, at_listener: &str, at_dialler: &str, puts: &[(&str, &str)]) -> Vec<String> {
    let world = World::seeded(seed);
    let [listener, dialler] = world.two_peers([at_listener, at_dialler]);
    let (callback, received) = heard();
    let _subscriber = listener
        .declare_subscriber("lab/coop/**")
        .callback(callback)
        .wait()
        .expect("declares");
    world.turns_to_rest();
    for (key, payload) in puts {
        dialler.put(*key, *payload).wait().expect("puts");
    }
    world.turns_to_rest();
    told(&received)
}

/// A put on a key the listener's ingress rules deny is handed to no subscriber, and the put after
/// it, on a key no rule names, is handed. The CONTROL is the same puts to a listener that states no
/// rule, which hears both. Turned red by a build whose cooperative engine carries no access
/// control, which refuses the document by the key, or by a receive that asks no rule.
#[test]
fn a_put_the_access_rules_deny_is_handed_nowhere() {
    each_seed(|seed| {
        let puts = [("lab/coop/secret", "s"), ("lab/coop/open", "o")];
        assert_eq!(
            heard_of(seed, "", "", &puts),
            ["lab/coop/secret Put s", "lab/coop/open Put o"],
            "CONTROL: no rule"
        );
        let denying = r#"access_control: {
        enabled: true,
        default_permission: "allow",
        rules: [{ id: "secret", messages: ["put"], flows: ["ingress"], permission: "deny",
                  key_exprs: ["lab/coop/secret"] }],
        subjects: [{ id: "anyone" }],
        policies: [{ rules: ["secret"], subjects: ["anyone"] }],
    }"#;
        assert_eq!(heard_of(seed, denying, "", &puts), ["lab/coop/open Put o"]);
    });
}

/// Three puts of a key inside one interval of the dialler's egress downsampling leave its link
/// once, the first, as upstream's downsampler admits one message per interval. The CONTROL is the
/// same puts from a dialler that states no downsampling, all three heard. Turned red by a build
/// whose cooperative engine carries no rate limit, which refuses the document by the key, or by a
/// gate that leaves the limits out.
#[test]
fn puts_inside_one_interval_of_a_downsampling_leave_once() {
    each_seed(|seed| {
        let puts = [
            ("lab/coop/rate", "1"),
            ("lab/coop/rate", "2"),
            ("lab/coop/rate", "3"),
        ];
        assert_eq!(
            heard_of(seed, "", "", &puts),
            [
                "lab/coop/rate Put 1",
                "lab/coop/rate Put 2",
                "lab/coop/rate Put 3"
            ],
            "CONTROL: no downsampling"
        );
        // One message every thousand seconds: no test reaches the second.
        let downsampling = r#"downsampling: [{
        flows: ["egress"],
        messages: ["put"],
        rules: [{ key_expr: "lab/coop/rate", freq: 0.001 }],
    }]"#;
        assert_eq!(
            heard_of(seed, "", downsampling, &puts),
            ["lab/coop/rate Put 1"]
        );
    });
}

/// A put whose payload is above the dialler's egress size limit leaves nothing on its link, and
/// one at the limit, which upstream's filter holds inclusive, is heard. The CONTROL is the same
/// puts from a dialler that states no limit, both heard. Turned red by a build whose cooperative
/// engine carries no size limit, which refuses the document by the key, or by a limit read as
/// exclusive.
#[test]
fn a_put_above_the_size_limit_leaves_nothing_and_one_at_it_is_heard() {
    each_seed(|seed| {
        let puts = [("lab/coop/size", "12345"), ("lab/coop/size", "1234")];
        assert_eq!(
            heard_of(seed, "", "", &puts),
            ["lab/coop/size Put 12345", "lab/coop/size Put 1234"],
            "CONTROL: no limit"
        );
        let limited = r#"low_pass_filter: [{
        flows: ["egress"],
        messages: ["put"],
        key_exprs: ["lab/coop/size"],
        size_limit: 4,
    }]"#;
        assert_eq!(
            heard_of(seed, "", limited, &puts),
            ["lab/coop/size Put 1234"]
        );
    });
}

/// The key and the priority of each sample a listener hears on `lab/coop/**` of a put on
/// `lab/coop/qos` and one on `lab/coop/open` from a peer that dials it stating `at_dialler`, in a
/// world of `seed`.
fn priorities_heard(seed: u64, at_dialler: &str) -> Vec<(String, Priority)> {
    let world = World::seeded(seed);
    let [listener, dialler] = world.two_peers(["", at_dialler]);
    let (sender, received) = std::sync::mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let _subscriber = listener
        .declare_subscriber("lab/coop/**")
        .callback(move |sample: crate::sample::Sample| {
            let _ = sender
                .lock()
                .unwrap()
                .send((sample.key_expr().as_str().to_owned(), sample.priority()));
        })
        .wait()
        .expect("declares");
    world.turns_to_rest();
    for key in ["lab/coop/qos", "lab/coop/open"] {
        dialler.put(key, "q").wait().expect("puts");
    }
    world.turns_to_rest();
    told(&received)
}

/// A put the dialler's egress QoS overwrite governs is heard on the real-time priority, and the
/// put beside it, on a key no rule names, on the priority it was put with. The CONTROL is the same
/// puts under no overwrite, neither heard on the real-time priority. Turned red by a build whose
/// cooperative engine carries no QoS overwrite, which refuses the document by the key, or by a
/// gate that admits a put without the QoS it gives.
#[test]
fn a_put_the_qos_overwrite_governs_is_heard_on_the_priority_it_gives() {
    each_seed(|seed| {
        let plain = Priority::default();
        assert_ne!(plain, Priority::RealTime, "precondition: another priority");
        assert_eq!(
            priorities_heard(seed, ""),
            [
                ("lab/coop/qos".to_owned(), plain),
                ("lab/coop/open".to_owned(), plain)
            ],
            "CONTROL: no overwrite"
        );
        let overwriting = r#"qos: { network: [{
        flows: ["egress"],
        messages: ["put"],
        key_exprs: ["lab/coop/qos"],
        overwrite: { priority: "real_time" },
    }] }"#;
        assert_eq!(
            priorities_heard(seed, overwriting),
            [
                ("lab/coop/qos".to_owned(), Priority::RealTime),
                ("lab/coop/open".to_owned(), plain)
            ]
        );
    });
}
