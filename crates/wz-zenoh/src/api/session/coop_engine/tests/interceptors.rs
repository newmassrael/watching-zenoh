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
//! `impl InterceptorTrait for LowPassFilterInterceptor {`) and the QoS overwrite (`qos/network`,
//! `zenoh/src/net/routing/interceptor/qos_overwrite.rs` @ `if let Some(e) = self.overwrite.express {`).
//! Each is stated by one end of a link between two peers, and the other end hears what upstream's
//! would.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use zenoh_core::Wait;

use super::{free_port, heard, loopback_nics, put_until_heard};
use crate::api::config::Config;
use crate::qos::Priority;

/// A peer that looks for nobody, listening on `listen` and dialling `connect`, stating the
/// members `stated` beside them.
fn peer(listen: &str, connect: &str, stated: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              {stated} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// The key a link carries after the puts a test reads, which no rule governs.
const END: &str = "lab/coop/end";

/// What `received` heard before the put on [`END`], past the puts on `lab/coop/ready` that found
/// its subscriber, waiting up to five seconds for the put on [`END`].
fn heard_before_the_end<T>(received: &Receiver<T>, key_of: impl Fn(&T) -> &str) -> Vec<T> {
    let mut before = Vec::new();
    while let Ok(heard) = received.recv_timeout(Duration::from_secs(5)) {
        let key = key_of(&heard);
        if key == END {
            return before;
        }
        if key != "lab/coop/ready" {
            before.push(heard);
        }
    }
    panic!("the put on {END} was not heard");
}

/// The samples a listener stating `at_listener` hears on `lab/coop/**` of the puts `puts` of a
/// peer that dials it stating `at_dialler`, each as `<key> Put <payload>`, in the order heard.
fn heard_of(at_listener: &str, at_dialler: &str, puts: &[(&str, &str)]) -> Vec<String> {
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let listener = crate::open(peer(&endpoint, "", at_listener))
        .wait()
        .expect("the listening peer opens");
    let dialler = crate::open(peer("", &endpoint, at_dialler))
        .wait()
        .expect("the dialling peer opens");
    let (callback, received) = heard();
    let _subscriber = listener
        .declare_subscriber("lab/coop/**")
        .callback(callback)
        .wait()
        .expect("declares");
    assert!(
        put_until_heard(&dialler, "lab/coop/ready", "r", &received).is_some(),
        "the listener hears the dialler"
    );
    for (key, payload) in puts {
        dialler.put(*key, *payload).wait().expect("puts");
    }
    dialler.put(END, "e").wait().expect("puts");
    heard_before_the_end(&received, |heard| {
        heard.split(' ').next().expect("a key first")
    })
}

/// A put on a key the listener's ingress rules deny is handed to no subscriber, and the put after
/// it, on a key no rule names, is handed. The CONTROL is the same puts to a listener that states no
/// rule, which hears both. Turned red by a build whose cooperative engine carries no access
/// control, which refuses the document by the key, or by a receive that asks no rule.
#[test]
fn a_put_the_access_rules_deny_is_handed_nowhere() {
    let puts = [("lab/coop/secret", "s"), ("lab/coop/open", "o")];
    assert_eq!(
        heard_of("", "", &puts),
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
    assert_eq!(heard_of(denying, "", &puts), ["lab/coop/open Put o"]);
}

/// The access rules of a listener that deny, on ingress, a put on `lab/coop/secret` over a link
/// that sits on one of `interfaces`, the NICs its subject is narrowed to.
fn denying_the_secret_on(interfaces: &[String]) -> String {
    let names: Vec<String> = interfaces.iter().map(|name| format!("{name:?}")).collect();
    format!(
        r#"access_control: {{
        enabled: true,
        default_permission: "allow",
        rules: [{{ id: "secret", messages: ["put"], flows: ["ingress"], permission: "deny",
                  key_exprs: ["lab/coop/secret"] }}],
        subjects: [{{ id: "nic", interfaces: [{}] }}],
        policies: [{{ rules: ["secret"], subjects: ["nic"] }}],
    }}"#,
        names.join(", ")
    )
}

/// A deny rule whose subject is narrowed to the loopback NIC refuses a put that comes over
/// loopback, and the same rule narrowed to a NIC the host does not have leaves the put heard: a
/// subject's `interfaces` is matched against the NICs the link's local address sits on, which
/// the link keeps from its making. The CONTROL is the host naming a NIC for its loopback address.
/// Turned red by a link that names no NIC (its subject undetermined, which every rule narrowed by
/// `interfaces` applies to, so the rule narrowed to another NIC denies the put too), or by one
/// that names another NIC than its stack's (the rule narrowed to the loopback then lets it
/// through).
#[test]
fn a_rule_narrowed_to_the_loopback_nic_governs_a_put_over_loopback_alone() {
    let loopback = loopback_nics();
    assert!(
        !loopback.is_empty(),
        "CONTROL: the host names a NIC for its loopback address"
    );
    let puts = [("lab/coop/secret", "s"), ("lab/coop/open", "o")];
    assert_eq!(
        heard_of(
            &denying_the_secret_on(&["wz-no-such-nic".to_owned()]),
            "",
            &puts
        ),
        ["lab/coop/secret Put s", "lab/coop/open Put o"],
        "a rule narrowed to another NIC is not applied"
    );
    assert_eq!(
        heard_of(&denying_the_secret_on(&loopback), "", &puts),
        ["lab/coop/open Put o"],
        "a rule narrowed to the loopback NIC refuses the put over loopback"
    );
}

/// Three puts of a key inside one interval of the dialler's egress downsampling leave its link
/// once, the first, as upstream's downsampler admits one message per interval. The CONTROL is the
/// same puts from a dialler that states no downsampling, all three heard. Turned red by a build
/// whose cooperative engine carries no rate limit, which refuses the document by the key, or by a
/// gate that leaves the limits out.
#[test]
fn puts_inside_one_interval_of_a_downsampling_leave_once() {
    let puts = [
        ("lab/coop/rate", "1"),
        ("lab/coop/rate", "2"),
        ("lab/coop/rate", "3"),
    ];
    assert_eq!(
        heard_of("", "", &puts),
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
    assert_eq!(heard_of("", downsampling, &puts), ["lab/coop/rate Put 1"]);
}

/// A put whose payload is above the dialler's egress size limit leaves nothing on its link, and
/// one at the limit, which upstream's filter holds inclusive, is heard. The CONTROL is the same
/// puts from a dialler that states no limit, both heard. Turned red by a build whose cooperative
/// engine carries no size limit, which refuses the document by the key, or by a limit read as
/// exclusive.
#[test]
fn a_put_above_the_size_limit_leaves_nothing_and_one_at_it_is_heard() {
    let puts = [("lab/coop/size", "12345"), ("lab/coop/size", "1234")];
    assert_eq!(
        heard_of("", "", &puts),
        ["lab/coop/size Put 12345", "lab/coop/size Put 1234"],
        "CONTROL: no limit"
    );
    let limited = r#"low_pass_filter: [{
        flows: ["egress"],
        messages: ["put"],
        key_exprs: ["lab/coop/size"],
        size_limit: 4,
    }]"#;
    assert_eq!(heard_of("", limited, &puts), ["lab/coop/size Put 1234"]);
}

/// The key and the priority of each sample a listener hears on `lab/coop/**` of a put on
/// `lab/coop/qos` and one on `lab/coop/open` from a peer that dials it stating `at_dialler`.
fn priorities_heard(at_dialler: &str) -> Vec<(String, Priority)> {
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let listener = crate::open(peer(&endpoint, "", ""))
        .wait()
        .expect("the listening peer opens");
    let dialler = crate::open(peer("", &endpoint, at_dialler))
        .wait()
        .expect("the dialling peer opens");
    let (callback, ready) = heard();
    let _ready = listener
        .declare_subscriber("lab/coop/ready")
        .callback(callback)
        .wait()
        .expect("declares");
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
    assert!(
        put_until_heard(&dialler, "lab/coop/ready", "r", &ready).is_some(),
        "the listener hears the dialler"
    );
    for key in ["lab/coop/qos", "lab/coop/open"] {
        dialler.put(key, "q").wait().expect("puts");
    }
    dialler.put(END, "e").wait().expect("puts");
    heard_before_the_end(&received, |(key, _)| key.as_str())
}

/// A put the dialler's egress QoS overwrite governs is heard on the real-time priority, and the
/// put beside it, on a key no rule names, on the priority it was put with. The CONTROL is the same
/// puts under no overwrite, neither heard on the real-time priority. Turned red by a build whose
/// cooperative engine carries no QoS overwrite, which refuses the document by the key, or by a
/// gate that admits a put without the QoS it gives.
#[test]
fn a_put_the_qos_overwrite_governs_is_heard_on_the_priority_it_gives() {
    let plain = Priority::default();
    assert_ne!(plain, Priority::RealTime, "precondition: another priority");
    assert_eq!(
        priorities_heard(""),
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
        priorities_heard(overwriting),
        [
            ("lab/coop/qos".to_owned(), Priority::RealTime),
            ("lab/coop/open".to_owned(), plain)
        ]
    );
}
