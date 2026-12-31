// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An access rule narrowed by `interfaces` over a link of the host's loopback: the NICs a link
//! sits on are what the host's stack names for its local address, read when the link is made, so
//! a rule narrowed to the loopback NIC governs a face over loopback and one narrowed to another
//! NIC does not. The simulated world's sockets name no NIC (`tests::access_rules` holds the
//! rules that need none). Each session is stepped by its read task, as an ABI's session is.

use std::net::{IpAddr, Ipv4Addr};
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_router_core::interceptor::{
    AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, InterceptorConfig, Permission,
    SubjectSelector,
};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, open_with, Engine};
use crate::{CoopConfig, EngineHold};

/// A session whose read task is running, closed when it is let go of.
struct Stepped(EngineHold<Engine>);

impl Stepped {
    fn new(engine: EngineHold<Engine>) -> Self {
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self(engine)
    }
}

impl Deref for Stepped {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.0
    }
}

impl Drop for Stepped {
    fn drop(&mut self) {
        SessionDrive::close(&*self.0);
    }
}

/// How long a wait may take before the test calls the run stalled: a guard, never a verdict.
const STALL: Duration = Duration::from_secs(20);

type Heard = Arc<Mutex<Vec<String>>>;

/// The keys a subscriber of `engine` on `pattern` hears.
fn hear(engine: &Engine, pattern: &str) -> Heard {
    let heard: Heard = Arc::default();
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            pattern,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.keyexpr.to_owned());
                }),
            ),
        )
        .expect("the session declares");
    heard
}

/// Put on `key` from `from` until `heard` holds it, each put a while after the last.
fn put_until_heard(from: &Engine, key: &str, heard: &Heard) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let stalled = Instant::now() + STALL;
    while !heard.lock().unwrap().iter().any(|at| at == key) {
        assert!(Instant::now() < stalled, "STALL: {key} was not heard");
        from.publish_on_wire_all(key, &WireKey::literal(), b"x", &remote)
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The NICs the host names for its loopback address, as its stack answers a socket bound there.
fn loopback_nics() -> Vec<String> {
    let mut names = Vec::new();
    assert!(
        wz_runtime_posix::interfaces::interface_names_of_address(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            &mut |name: &str| names.push(name.to_owned()),
        ),
        "the host's interface list is read"
    );
    names
}

/// A policy that allows what no rule names and denies, on ingress, a put on a key under
/// `lab/secret/` over a link that sits on one of `interfaces`.
fn denying_secret_puts_on(interfaces: Vec<String>) -> AclPolicy {
    AclPolicy::new(AclConfig {
        default_permission: Permission::Allow,
        rules: vec![AclRule {
            subject: SubjectSelector::Any,
            key_exprs: vec!["lab/secret/**".to_owned()],
            messages: vec![AclMessage::Put],
            flow: AclFlow::Ingress,
            permission: Permission::Deny,
            link_protocols: Vec::new(),
            interfaces,
            usernames: Vec::new(),
            cert_common_names: Vec::new(),
        }],
    })
}

/// The configuration of a peer that listens on `tcp/127.0.0.1:0` and states `policy`.
fn listening_under(policy: AclPolicy) -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            traffic_policy: Some(InterceptorConfig::default().with_acl(policy)),
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(vec!["tcp/127.0.0.1:0".to_owned()])
}

/// The keys a listener on `tcp/127.0.0.1:0` that states `policy` hears of a client that dials
/// it and puts on `lab/secret/a` and then on `lab/open/a`: read once the second is heard, which
/// the link carries after the first, in its order.
fn keys_heard_under(policy: AclPolicy) -> Vec<String> {
    keys_heard_by(listening_under(policy))
}

/// [`keys_heard_under`] of the listener `config` states.
fn keys_heard_by(config: crate::tests::Stated) -> Vec<String> {
    let listener = Stepped::new(open_with(config));
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let heard = hear(&listener, "lab/**");
    let client = Stepped::new(open_with(
        client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![endpoint]),
    ));
    put_until_heard(&client, "lab/first", &heard);
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    client
        .publish_on_wire_all("lab/secret/a", &WireKey::literal(), b"x", &remote)
        .expect("a put the link carries");
    put_until_heard(&client, "lab/open/a", &heard);
    let keys = heard
        .lock()
        .unwrap()
        .iter()
        .filter(|key| *key != "lab/first" && *key != "lab/open/a")
        .cloned()
        .collect();
    keys
}

/// A deny rule narrowed to the loopback NIC refuses a put that comes over loopback, and the same
/// rule narrowed to a NIC the host does not have leaves the face ungoverned, as on the tokio
/// engine. Turned red by a link that names no NIC (its subject undetermined, which every rule
/// narrowed by `interfaces` applies to, so the second deny refuses the put too), or by one that
/// names another NIC than its stack's for its own end (the first deny then lets it through).
#[test]
fn a_rule_narrowed_to_the_loopback_nic_governs_a_face_over_loopback_alone() {
    let loopback = loopback_nics();
    assert!(
        !loopback.is_empty(),
        "CONTROL: the host names a NIC for its loopback address"
    );
    assert_eq!(
        keys_heard_under(denying_secret_puts_on(vec!["wz-no-such-nic".to_owned()])),
        ["lab/secret/a"],
        "a rule narrowed to another NIC is not applied"
    );
    assert!(
        keys_heard_under(denying_secret_puts_on(loopback)).is_empty(),
        "a rule narrowed to the loopback NIC refuses the put over loopback"
    );
}

/// The router node's twin: a node's traffic policy is its router's, which judges a face by the
/// subject of the face's link (`CoopFace::with_link_subject`), so a rule narrowed to the loopback
/// NIC refuses a client's put over loopback before the node's own subscriber hears it, and one
/// narrowed to a NIC the host does not have leaves the face ungoverned. Turned red by a router
/// face that reads no subject of its link (every narrowed rule then applies, the second deny
/// among them).
#[cfg(feature = "router")]
#[test]
fn a_nodes_rule_narrowed_to_the_loopback_nic_governs_a_face_over_loopback_alone() {
    let on_node = |interfaces: Vec<String>| {
        listening_under(denying_secret_puts_on(interfaces)).with(|config| CoopConfig {
            whatami: WhatAmI::Router,
            lease_ms: 60_000,
            node: Some(crate::NodeAsk {
                south: wz_session_core::region_partition::SouthPartition::Auto,
                timestamping: wz_node_time::node_clock::TimestampingEnabled::default(),
                runtime_limits: wz_session_core::limits::RuntimeLimits::BUILD,
                drop_future_timestamp: false,
                interest_timeout: None,
                link_weights: Default::default(),
            }),
            ..config
        })
    };
    let loopback = loopback_nics();
    assert!(
        !loopback.is_empty(),
        "CONTROL: the host names a NIC for its loopback address"
    );
    assert_eq!(
        keys_heard_by(on_node(vec!["wz-no-such-nic".to_owned()])),
        ["lab/secret/a"],
        "a node's rule narrowed to another NIC is not applied"
    );
    assert!(
        keys_heard_by(on_node(loopback)).is_empty(),
        "a node's rule narrowed to the loopback NIC refuses the put over loopback"
    );
}
