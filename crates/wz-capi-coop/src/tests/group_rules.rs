// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's traffic policy held to the multicast groups it joins (`govern-multicast`): off, as
//! upstream installs no interceptor on a multicast transport
//! (`zenoh/src/net/routing/interceptor/access_control.rs` @
//! `fn new_peer_multicast(&self, _transport: &TransportMulticast) -> Option<IngressInterceptor> {`),
//! a member's record is handed whatever the rules say; on, it is judged as the group's, the link the
//! group runs over its subject, with no zid or name of the member's.
//!
//! The members are sessions over the in-memory group of `tests::group_stack`, which joins
//! [`GROUP`] on `lan7`, each stepped by its read task.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{PeerLists, SessionDrive, SubscriberSink, WireKey};
use wz_router_core::interceptor::{
    AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, InterceptorConfig, Permission,
    SubjectSelector,
};
use wz_session_core::link::InterceptorLink;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

#[cfg(feature = "access-acl-multicast")]
use super::group_stack::open_member_under;
use super::group_stack::{member_config, open_member, Engine, Network, GROUP};
use crate::EngineHold;

/// What a subscriber heard: each sample's key and payload, in order.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// Wait, for at most five seconds, until `done`.
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// How a member states the group's governance.
#[derive(Clone, Copy, PartialEq)]
enum Governs {
    /// `govern-multicast` left as the build's default: off.
    Default,
    /// `govern-multicast` stated on.
    #[cfg(feature = "access-acl-multicast")]
    On,
}

/// Member `member` of the group over `network`, stating the traffic policy `policy` and
/// governing the group as `governs` says, stepped by its read task.
fn member(
    network: &Arc<Network>,
    member: u8,
    policy: Option<InterceptorConfig>,
    governs: Governs,
) -> EngineHold<Engine> {
    let config = crate::CoopConfig {
        traffic_policy: policy,
        ..member_config(member, GROUP)
    };
    let engine = match governs {
        Governs::Default => open_member(network, member, config),
        #[cfg(feature = "access-acl-multicast")]
        Governs::On => {
            let mut session = crate::engine::resolve_policy(&config);
            session
                .select_govern_multicast(wz_session_core::policy::GovernMulticast::On)
                .expect("a build carrying access-acl-multicast admits it on");
            open_member_under(network, member, config, session)
        }
    }
    .expect("the member joins");
    SessionDrive::start_read_task(&*engine).expect("its read task starts");
    engine
}

/// Wait until each of `members` lists every other by its zid, made of its byte.
fn until_all_know_each_other(members: &[(&Engine, u8)]) {
    eventually("each member to list every other", || {
        members.iter().all(|(engine, own)| {
            let mut listed = engine.group_member_zids();
            listed.sort();
            let mut others: Vec<Vec<u8>> = members
                .iter()
                .filter(|(_, other)| other != own)
                .map(|(_, other)| vec![*other; 4])
                .collect();
            others.sort();
            listed == others
        })
    });
}

/// Declare a subscriber on `lab/**` of `engine`, and what it is handed.
fn hear(engine: &Engine) -> Heard {
    let heard: Heard = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            "lab/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                }),
            },
        )
        .expect("a session with ids left declares");
    heard
}

/// Put `payload` on `key` from `engine`, for its peers alone.
fn put(engine: &Engine, key: &str, payload: &[u8]) {
    engine
        .publish_on_wire_all(
            key,
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the group carries");
}

/// Whether `heard` holds a sample on `key`.
fn has_heard(heard: &Heard, key: &str) -> bool {
    heard.lock().unwrap().iter().any(|(at, _)| at == key)
}

/// A rule of the ingress flow that denies a put on `lab/secret/**` of a face `subject` selects,
/// narrowed to the links that speak one of `link_protocols` and sit on one of `interfaces` (any,
/// for none), in a policy that allows what no rule names.
fn denying_secret_puts(
    subject: SubjectSelector,
    link_protocols: Vec<InterceptorLink>,
    interfaces: Vec<String>,
) -> InterceptorConfig {
    InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
        default_permission: Permission::Allow,
        rules: vec![AclRule {
            subject,
            key_exprs: vec!["lab/secret/**".to_owned()],
            messages: vec![AclMessage::Put],
            flow: AclFlow::Ingress,
            permission: Permission::Deny,
            link_protocols,
            interfaces,
            usernames: Vec::new(),
            cert_common_names: Vec::new(),
        }],
    }))
}

/// [`denying_secret_puts`] of every face, on every link.
fn denying_every_secret_put() -> InterceptorConfig {
    denying_secret_puts(SubjectSelector::Any, Vec::new(), Vec::new())
}

/// The keys member 1, stating `policy` and governing the group as `governs` says, hears of the
/// puts member 2 sends on `lab/secret/a` and then on `lab/open/a`, read once it heard the second,
/// which the group carries after the first, in its order. Member 2 puts the pair again until then,
/// so a put sent before member 1's subscriber was known to it is not what the answer waits on.
fn keys_heard(policy: Option<InterceptorConfig>, governs: Governs) -> Vec<String> {
    let network = Arc::new(Network::default());
    let first = member(&network, 1, policy, governs);
    let second = member(&network, 2, None, Governs::Default);
    until_all_know_each_other(&[(&first, 1), (&second, 2)]);
    let heard = hear(&first);
    eventually("member 1 to hear the put on lab/open/a", || {
        put(&second, "lab/secret/a", b"s");
        put(&second, "lab/open/a", b"o");
        std::thread::sleep(Duration::from_millis(20));
        has_heard(&heard, "lab/open/a")
    });
    SessionDrive::close(&*second);
    SessionDrive::close(&*first);
    // Each key once, in the order first heard: a pair put again may be heard after the close.
    let mut keys: Vec<String> = Vec::new();
    for (key, _) in heard.lock().unwrap().iter() {
        if !keys.contains(key) {
            keys.push(key.clone());
        }
    }
    keys
}

/// A member's put on a key the ingress rules deny is handed to the subscriber all the same where
/// the session leaves its groups ungoverned, the build's default and the only form a build without
/// `access-acl-multicast` has: upstream's. Under that feature, a session that governs its groups
/// hands it nowhere and still hands the put after it. Turned red by a group's records judged
/// whatever the policy says (`DirectSink::judges`), or by a governed group's left unjudged.
#[test]
fn a_policy_does_not_govern_a_group_unless_the_session_asks() {
    let both = ["lab/secret/a", "lab/open/a"];
    assert_eq!(
        keys_heard(None, Governs::Default),
        both,
        "CONTROL: no policy"
    );
    assert_eq!(
        keys_heard(Some(denying_every_secret_put()), Governs::Default),
        both,
        "a policy the session does not hold its group to"
    );
    #[cfg(feature = "access-acl-multicast")]
    assert_eq!(
        keys_heard(Some(denying_every_secret_put()), Governs::On),
        ["lab/open/a"],
        "a governed group"
    );
}

/// A governed group is judged as a UDP link on the NIC its `#iface=` names, `lan7`, with no zid:
/// a rule narrowed to UDP or to `lan7` holds it, one narrowed to TCP or to another NIC does not,
/// and one naming a member's zid never matches it, the zid its JOIN states being a claim. Turned
/// red by a group judged on no subject (every narrowed rule would hold it), by a member's JOIN zid
/// read as its subject, or by a subject not made from the group's locator.
#[cfg(feature = "access-acl-multicast")]
#[test]
fn a_governed_group_is_judged_as_its_link_and_never_by_a_members_zid() {
    let denied = ["lab/open/a"];
    let both = ["lab/secret/a", "lab/open/a"];
    let cases: [(&str, InterceptorConfig, &[&str]); 5] = [
        (
            "a rule narrowed to UDP",
            denying_secret_puts(SubjectSelector::Any, vec![InterceptorLink::Udp], Vec::new()),
            &denied,
        ),
        (
            "a rule narrowed to TCP",
            denying_secret_puts(SubjectSelector::Any, vec![InterceptorLink::Tcp], Vec::new()),
            &both,
        ),
        (
            "a rule narrowed to the group's NIC",
            denying_secret_puts(SubjectSelector::Any, Vec::new(), vec!["lan7".to_owned()]),
            &denied,
        ),
        (
            "a rule narrowed to another NIC",
            denying_secret_puts(SubjectSelector::Any, Vec::new(), vec!["eth9".to_owned()]),
            &both,
        ),
        (
            "a rule naming the sending member's zid",
            denying_secret_puts(
                SubjectSelector::Zid(
                    wz_router_core::interceptor::Zid::try_from(vec![2u8; 4]).expect("a zid"),
                ),
                Vec::new(),
                Vec::new(),
            ),
            &both,
        ),
    ];
    for (what, policy, expected) in cases {
        assert_eq!(keys_heard(Some(policy), Governs::On), expected, "{what}");
    }
}

/// The rate limits of a governed group are one chain for the group, not one per member: of two
/// members' puts inside one interval, the group hands the first. The CONTROL is the same puts to a
/// session that leaves the group ungoverned, which hands both. Turned red by a chain kept per
/// member, or by a governed group's records not asked of the rate limits.
#[cfg(all(feature = "access-acl-multicast", feature = "access-downsampling"))]
#[test]
fn a_governed_groups_rate_limit_is_the_groups_not_each_members() {
    use wz_router_core::interceptor::InterceptorFlow;
    use wz_router_core::interceptor_rules::downsampling::{DownsamplingMessage, DownsamplingRule};

    let one_an_hour = || {
        InterceptorConfig::default().with_downsampling(vec![DownsamplingRule {
            key_exprs: vec!["lab/rate/**".to_owned()],
            min_interval: Duration::from_secs(3600),
            messages: vec![DownsamplingMessage::Put],
            flows: vec![InterceptorFlow::Ingress],
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
        }])
    };
    let rate_heard = |governs: Governs| -> usize {
        let network = Arc::new(Network::default());
        let first = member(&network, 1, Some(one_an_hour()), governs);
        let second = member(&network, 2, None, Governs::Default);
        let third = member(&network, 3, None, Governs::Default);
        until_all_know_each_other(&[(&first, 1), (&second, 2), (&third, 3)]);
        let heard = hear(&first);
        // Each sender's ready put is heard once member 1's subscriber is known to it; its rate put
        // follows on the group in its order, and its end put after that.
        for (sender, ready) in [(&second, "lab/open/ready2"), (&third, "lab/open/ready3")] {
            eventually("member 1 to hear the sender", || {
                put(sender, ready, b"r");
                std::thread::sleep(Duration::from_millis(20));
                has_heard(&heard, ready)
            });
        }
        put(&second, "lab/rate/a", b"2");
        put(&third, "lab/rate/a", b"3");
        put(&second, "lab/open/end2", b"e");
        put(&third, "lab/open/end3", b"e");
        eventually("member 1 to hear both ends", || {
            has_heard(&heard, "lab/open/end2") && has_heard(&heard, "lab/open/end3")
        });
        let count = heard
            .lock()
            .unwrap()
            .iter()
            .filter(|(key, _)| key == "lab/rate/a")
            .count();
        for engine in [&third, &second, &first] {
            SessionDrive::close(&**engine);
        }
        count
    };
    assert_eq!(
        rate_heard(Governs::Default),
        2,
        "CONTROL: an ungoverned group"
    );
    assert_eq!(rate_heard(Governs::On), 1);
}
