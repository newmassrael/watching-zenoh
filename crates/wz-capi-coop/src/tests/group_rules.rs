// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's traffic policy held to the multicast groups it joins (`govern-multicast`): off, as
//! upstream installs no interceptor on a multicast transport
//! (`zenoh/src/net/routing/interceptor/access_control.rs` @
//! `fn new_peer_multicast(&self, _transport: &TransportMulticast) -> Option<IngressInterceptor> {`),
//! a member's record is handed whatever the rules say, and the group is sent whatever the egress
//! rules deny; on, a record is judged as the group's, the link the group runs over its subject,
//! with no zid or name of the member's, and so is each message the session sends the group.
//!
//! The members are sessions over the in-memory group of `tests::group_stack`, which joins
//! [`GROUP`] on `lan7`, on the simulated world's clock, each stepped by the test's turns
//! (`group_stack::Turns`).

use std::sync::{Arc, Mutex};
#[cfg(all(feature = "access-acl-multicast", feature = "access-downsampling"))]
use std::time::Duration;

use wz_capi_port::{PeerLists, SessionDrive, SubscriberSink, WireKey};
use wz_router_core::interceptor::{
    AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, InterceptorConfig, Permission,
    SubjectSelector,
};
use wz_session_core::link::InterceptorLink;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

use super::group_stack::{member_config, Network, Turns, WorldMember as Engine, GROUP};
use crate::EngineHold;

/// What a subscriber heard: each sample's key and payload, in order.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// The seed of every world here.
const SEED: u64 = 0x6e0d_7a1e;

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
/// governing the group as `governs` says, stepped by `turns`.
fn member(
    turns: &Turns,
    network: &Arc<Network>,
    member: u8,
    policy: Option<InterceptorConfig>,
    governs: Governs,
) -> EngineHold<Engine> {
    let config = member_config(member, GROUP).with(|config| crate::CoopConfig {
        traffic_policy: policy,
        ..config
    });
    match governs {
        Governs::Default => turns.open(network, member, config),
        #[cfg(feature = "access-acl-multicast")]
        Governs::On => {
            let mut session = crate::engine::resolve_policy(&config);
            session
                .select_govern_multicast(wz_session_core::policy::GovernMulticast::On)
                .expect("a build carrying access-acl-multicast admits it on");
            turns.open_under(network, member, config, session)
        }
    }
    .expect("the member joins")
}

/// Wait until each of `members` lists every other by its zid, made of its byte.
fn until_all_know_each_other(turns: &Turns, members: &[(&Engine, u8)]) {
    turns.until("each member to list every other", || {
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
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                }),
            ),
        )
        .expect("a session with ids left declares");
    heard
}

/// Put `payload` on `key` from `engine`, for its peers alone, once it is sent: a put the session's
/// queue profile drops at once because another sender held the group's conduit (the member's step
/// answering the group) is put again, as zenoh-pico's caller puts again after its put failed.
fn put(turns: &Turns, engine: &Engine, key: &str, payload: &[u8]) {
    turns.until("the put to be sent", || {
        match engine.publish_on_wire_all(
            key,
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        ) {
            Ok(_) => true,
            Err(wz_capi_port::FanoutError::HeldConduit) => false,
            Err(other) => panic!("a put the group carries: {other:?}"),
        }
    });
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

/// What the open says of a stated policy beside its group, by the decision's inputs: a line
/// naming the way to govern the group where the policy leaves it alone, and nothing where no rule
/// is stated, where no group is joined, or where the group is governed.
#[test]
fn a_policy_left_off_beside_a_group_is_said_once() {
    let stated = member_config(1, GROUP).with(|config| crate::CoopConfig {
        traffic_policy: Some(sending_no_secret(vec![AclMessage::Put])),
        ..config
    });
    let left_off = crate::engine::resolve_policy(&stated);
    let notice = crate::engine::group_policy_notice(&stated, &left_off)
        .expect("a stated policy left off beside a group is said");
    #[cfg(feature = "access-acl-multicast")]
    assert!(notice.contains("govern-multicast"), "{notice}");
    #[cfg(not(feature = "access-acl-multicast"))]
    assert!(notice.contains("access-acl-multicast"), "{notice}");

    let unstated = member_config(1, GROUP);
    assert_eq!(
        crate::engine::group_policy_notice(&unstated, &left_off),
        None,
        "no rule stated, nothing is left outside one"
    );
    let no_group = member_config(1, GROUP)
        .with(|config| crate::CoopConfig {
            traffic_policy: Some(sending_no_secret(vec![AclMessage::Put])),
            ..config
        })
        .joining([]);
    assert_eq!(
        crate::engine::group_policy_notice(&no_group, &left_off),
        None,
        "no group joined, none is left outside the rules"
    );
    #[cfg(feature = "access-acl-multicast")]
    {
        let mut governs = left_off;
        governs
            .select_govern_multicast(wz_session_core::policy::GovernMulticast::On)
            .expect("a build carrying access-acl-multicast admits it on");
        assert_eq!(
            crate::engine::group_policy_notice(&stated, &governs),
            None,
            "a governed group has nothing to be told"
        );
    }
}

/// [`sending_none`] on `lab/secret/**`.
fn sending_no_secret(messages: Vec<AclMessage>) -> InterceptorConfig {
    sending_none("lab/secret/**", messages)
}

/// A rule of the egress flow that denies the messages `messages` on `key` to every face, on every link,
/// in a policy that allows what no rule names.
pub(super) fn sending_none(key: &str, messages: Vec<AclMessage>) -> InterceptorConfig {
    InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
        default_permission: Permission::Allow,
        rules: vec![AclRule {
            subject: SubjectSelector::Any,
            key_exprs: vec![key.to_owned()],
            messages,
            flow: AclFlow::Egress,
            permission: Permission::Deny,
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
            usernames: Vec::new(),
            cert_common_names: Vec::new(),
        }],
    }))
}

/// [`keys_heard_of`] with member 2 stating no policy.
fn keys_heard(policy: Option<InterceptorConfig>, governs: Governs) -> Vec<String> {
    keys_heard_of((policy, governs), (None, Governs::Default))
}

/// The keys member 1 hears of the puts member 2 sends on `lab/secret/a` and then on
/// `lab/open/a`, each member stating the policy and governing the group as its pair says, read
/// once member 1 heard the second, which the group carries after the first, in its order. Member 2
/// puts the pair again until then, so a put sent before member 1's subscriber was known to it is
/// not what the answer waits on.
fn keys_heard_of(
    (policy, governs): (Option<InterceptorConfig>, Governs),
    (sender_policy, sender_governs): (Option<InterceptorConfig>, Governs),
) -> Vec<String> {
    let turns = Turns::new(SEED);
    let network = Arc::new(Network::default());
    let first = member(&turns, &network, 1, policy, governs);
    let second = member(&turns, &network, 2, sender_policy, sender_governs);
    until_all_know_each_other(&turns, &[(&first, 1), (&second, 2)]);
    let heard = hear(&first);
    turns.until("member 1 to hear the put on lab/open/a", || {
        put(&turns, &second, "lab/secret/a", b"s");
        put(&turns, &second, "lab/open/a", b"o");
        turns.for_ms(20);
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
        let turns = Turns::new(SEED);
        let network = Arc::new(Network::default());
        let first = member(&turns, &network, 1, Some(one_an_hour()), governs);
        let second = member(&turns, &network, 2, None, Governs::Default);
        let third = member(&turns, &network, 3, None, Governs::Default);
        until_all_know_each_other(&turns, &[(&first, 1), (&second, 2), (&third, 3)]);
        let heard = hear(&first);
        // Each sender's ready put is heard once member 1's subscriber is known to it; its rate put
        // follows on the group in its order, and its end put after that.
        for (sender, ready) in [(&second, "lab/open/ready2"), (&third, "lab/open/ready3")] {
            turns.until("member 1 to hear the sender", || {
                put(&turns, sender, ready, b"r");
                turns.for_ms(20);
                has_heard(&heard, ready)
            });
        }
        put(&turns, &second, "lab/rate/a", b"2");
        put(&turns, &third, "lab/rate/a", b"3");
        put(&turns, &second, "lab/open/end2", b"e");
        put(&turns, &third, "lab/open/end3", b"e");
        turns.until("member 1 to hear both ends", || {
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

/// A governed group is not sent a put on a key the egress rules deny, as a link is not, and is sent
/// the put after it. Turned red by a governed group's put not asked of the egress rules
/// (`GroupTx::publish`), or a refused one written all the same.
#[cfg(feature = "access-acl-multicast")]
#[test]
fn a_governed_group_is_not_sent_a_denied_key() {
    assert_eq!(
        keys_heard_of(
            (None, Governs::Default),
            (Some(sending_no_secret(vec![AclMessage::Put])), Governs::On)
        ),
        ["lab/open/a"]
    );
}

/// A group the session leaves ungoverned, the build's default and the only form a build without
/// `access-acl-multicast` has, is sent a put on a key the session's egress rules deny, as upstream
/// installs no egress interceptor on a multicast transport. Turned red by an ungoverned group's
/// sends asked of the rules (`GroupTx::egress` answering other than `Admit` with no rules
/// written in the join's cells, `RowCells::govern`).
#[test]
fn an_ungoverned_group_is_sent_what_the_egress_rules_deny() {
    assert_eq!(
        keys_heard_of(
            (None, Governs::Default),
            (
                Some(sending_no_secret(vec![AclMessage::Put])),
                Governs::Default
            )
        ),
        ["lab/secret/a", "lab/open/a"]
    );
}

/// A governed group is not told a subscriber on a key the egress rules deny, neither as it is
/// declared nor in the answer to a member's ask: member 1's write filter on that key stays shut,
/// while its filter on the open key opens on the declaration after it. The CONTROL is a group the
/// sender leaves ungoverned, where both open. Turned red by an announcement not asked of the
/// rules (the `Entity` arm of `tell_group`) or a declaration answering an ask not judged
/// (`StageReplies::offer`).
#[cfg(feature = "access-acl-multicast")]
#[test]
fn a_denied_declaration_is_not_told_to_the_group() {
    use wz_capi_port::FilterPlane;

    let secret_told = |governs: Governs| -> bool {
        let turns = Turns::new(SEED);
        let network = Arc::new(Network::default());
        let first = member(&turns, &network, 1, None, Governs::Default);
        let second = member(
            &turns,
            &network,
            2,
            Some(sending_no_secret(vec![AclMessage::DeclareSubscriber])),
            governs,
        );
        until_all_know_each_other(&turns, &[(&first, 1), (&second, 2)]);
        let filter = |key: &str| {
            first
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    key,
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id
        };
        let (secret, open) = (filter("lab/secret/x"), filter("lab/open/x"));
        assert!(
            first.write_filter_active(secret) && first.write_filter_active(open),
            "CONTROL: no member holds a subscriber yet"
        );
        for key in ["lab/secret/x", "lab/open/x"] {
            second
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .expect("a session with ids left declares");
        }
        turns.until("the open subscriber to open member 1's filter", || {
            !first.write_filter_active(open)
        });
        if governs == Governs::Default {
            turns.until("the secret subscriber to open member 1's filter", || {
                !first.write_filter_active(secret)
            });
        }
        let told = !first.write_filter_active(secret);
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
        told
    };
    assert!(
        secret_told(Governs::Default),
        "CONTROL: an ungoverned group"
    );
    assert!(!secret_told(Governs::On), "a governed group");
}

/// A put the egress overwrite rules govern is sent a governed group on the band they give, and the
/// put beside it on a key no rule names on the band it was sent on. The CONTROL is a group the
/// sender leaves ungoverned, which hears neither on the real-time band. Turned red by a put sent
/// without the QoS its verdict gives (`EgressVerdict::AdmitWith` in `GroupTx::publish`).
#[cfg(all(feature = "access-acl-multicast", feature = "access-qos-overwrite"))]
#[test]
fn a_governed_groups_put_leaves_on_the_band_the_overwrite_rules_give() {
    use wz_router_core::interceptor::InterceptorFlow;
    use wz_router_core::interceptor_rules::qos_overwrite::{
        PriorityUpdate, QosFilter, QosOverwriteMessage, QosOverwriteRule, QosOverwrites,
    };
    use wz_session_core::qos::Priority;

    let real_time = || {
        InterceptorConfig::default().with_qos_overwrite(vec![QosOverwriteRule {
            zids: Vec::new(),
            interfaces: Vec::new(),
            link_protocols: Vec::new(),
            messages: vec![QosOverwriteMessage::Put],
            key_exprs: vec!["lab/qos/**".to_owned()],
            overwrite: QosOverwrites {
                priority: Some(PriorityUpdate::Set(Priority::RealTime)),
                ..QosOverwrites::default()
            },
            flows: vec![InterceptorFlow::Egress],
            filter: QosFilter::default(),
            payload_size: None,
        }])
    };
    // The band of the first sample member 1 hears on each key, `None` for one that carried no QoS.
    type Bands = Vec<(String, Option<Priority>)>;
    let bands = |governs: Governs| -> Bands {
        let turns = Turns::new(SEED);
        let network = Arc::new(Network::default());
        let first = member(&turns, &network, 1, None, Governs::Default);
        let second = member(&turns, &network, 2, Some(real_time()), governs);
        until_all_know_each_other(&turns, &[(&first, 1), (&second, 2)]);
        let heard: Arc<Mutex<Bands>> = Arc::default();
        let into = Arc::clone(&heard);
        first
            .declare_entity_on_wire(
                "lab/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push((
                            sample.keyexpr.to_owned(),
                            sample.qos.map(|qos| qos.priority()),
                        ));
                    }),
                ),
            )
            .expect("a session with ids left declares");
        turns.until("member 1 to hear the put on lab/open/a", || {
            put(&turns, &second, "lab/qos/a", b"q");
            put(&turns, &second, "lab/open/a", b"o");
            turns.for_ms(20);
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|(key, _)| key == "lab/open/a")
        });
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
        let mut firsts: Vec<(String, Option<Priority>)> = Vec::new();
        for (key, band) in heard.lock().unwrap().iter() {
            if !firsts.iter().any(|(seen, _)| seen == key) {
                firsts.push((key.clone(), *band));
            }
        }
        firsts
    };
    let control = bands(Governs::Default);
    assert!(
        control
            .iter()
            .all(|(_, band)| *band != Some(Priority::RealTime)),
        "CONTROL: an ungoverned group, {control:?}"
    );
    let plain = control
        .iter()
        .find(|(key, _)| key == "lab/open/a")
        .expect("CONTROL: the put on lab/open/a is heard")
        .1;
    assert_eq!(
        bands(Governs::On),
        [
            ("lab/qos/a".to_owned(), Some(Priority::RealTime)),
            ("lab/open/a".to_owned(), plain),
        ]
    );
}

/// A governed group is not asked for its members' tokens on a key the egress rules deny: the get
/// issues no leg to it and is over before it returns, and the get on the open key after it is
/// answered. The CONTROL is a group the session leaves ungoverned, asked on both. Turned red by an
/// Interest not asked of the rules (`GroupFace::ask_tokens`), or by the unsent group's Finals left
/// owed.
#[cfg(all(feature = "access-acl-multicast", feature = "liveliness-get"))]
#[test]
fn a_governed_group_is_not_asked_for_tokens_on_a_denied_key() {
    use super::snapshot::{ask, keys};

    for (governs, secret_legs, secret_keys) in [
        (Governs::Default, 1, &["lab/secret/a"][..]),
        (Governs::On, 0, &[]),
    ] {
        let turns = Turns::new(SEED);
        let network = Arc::new(Network::default());
        let first = member(
            &turns,
            &network,
            1,
            Some(sending_no_secret(vec![AclMessage::LivelinessQuery])),
            governs,
        );
        let second = member(&turns, &network, 2, None, Governs::Default);
        let third = member(&turns, &network, 3, None, Governs::Default);
        for key in ["lab/secret/a", "lab/open/a"] {
            second
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
        }
        until_all_know_each_other(&turns, &[(&first, 1), (&second, 2), (&third, 3)]);

        let (issued, secret) = ask(&first, "lab/secret/a", 0, None);
        assert_eq!(issued, Ok(secret_legs), "the legs on the denied key");
        if secret_legs == 0 {
            assert!(
                secret.lock().ended,
                "owed no Final of either member, with no turn of theirs"
            );
        }
        let (issued, open) = ask(&first, "lab/open/a", 0, None);
        assert_eq!(issued, Ok(1), "one leg, the group's");
        turns.until("both gets to end", || {
            open.lock().ended && secret.lock().ended
        });
        assert_eq!(keys(&open), ["lab/open/a"]);
        assert_eq!(keys(&secret), secret_keys);
        SessionDrive::close(&*third);
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    }
}

/// Queries and their replies over a governed group, the member asking the session stating the
/// egress rules.
#[cfg(all(
    feature = "access-acl-multicast",
    feature = "query",
    feature = "queryable"
))]
mod asked {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use wz_capi_port::{Refusal, ReplyCallback};
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyRef;

    /// What a get saw: the key of each reply, and whether its callback is gone, which is when the
    /// get is over.
    #[derive(Default)]
    struct Seen {
        replies: Vec<String>,
        ended: bool,
    }

    /// Owned by the get's callback: the get is over when it is dropped.
    struct Ends(Arc<Mutex<Seen>>);

    impl Drop for Ends {
        fn drop(&mut self) {
            self.0.lock().unwrap().ended = true;
        }
    }

    /// Ask the peers of `engine` on `keyexpr`, with a deadline long past the test's waits.
    fn ask(engine: &Engine, keyexpr: &str) -> (Result<usize, Refusal>, Arc<Mutex<Seen>>) {
        let mut opts = QueryOptions::get();
        opts.allowed_destination = Locality::Remote;
        opts.timeout_ms = 3_000;
        let seen = Arc::new(Mutex::new(Seen::default()));
        let ends = Ends(Arc::clone(&seen));
        let callback = ReplyCallback::shared(move |view: &ReplyRef<'_>| {
            ends.0.lock().unwrap().replies.push(view.keyexpr.to_owned());
        });
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                keyexpr,
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(opts.ask()),
            ),
            None,
            callback,
        );
        (issued, seen)
    }

    /// Declare a queryable on `lab/**` of `engine` that answers each query on its own key and
    /// counts it in `asked`.
    fn serve(engine: &EngineHold<Engine>, asked: Arc<AtomicUsize>) {
        engine
            .declare_entity_on_wire(
                "lab/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(engine, move |query, out| {
                        asked.fetch_add(1, SeqCst);
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            query.keyexpr,
                            b"r",
                        ))
                        .expect("a reply on the query's own key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
    }

    /// A governed group is not asked a query on a key the egress rules deny: the get issues no leg
    /// to it, ends before it returns though the group's two members were owed a Final each, and the
    /// member's queryable is asked nothing, while the get on the open key after it is answered.
    /// Turned red by a governed group's query not asked of the rules (`GroupFace::ask`), or by the
    /// unsent group's Finals not all taken back (`members` in `Session::issue_order`): the get stands
    /// until its deadline.
    #[test]
    fn a_governed_group_is_not_asked_a_denied_query() {
        let turns = Turns::new(SEED);
        let network = Arc::new(Network::default());
        let first = member(
            &turns,
            &network,
            1,
            Some(sending_no_secret(vec![AclMessage::Query])),
            Governs::On,
        );
        let second = member(&turns, &network, 2, None, Governs::Default);
        let third = member(&turns, &network, 3, None, Governs::Default);
        let asked = Arc::new(AtomicUsize::new(0));
        serve(&second, Arc::clone(&asked));
        until_all_know_each_other(&turns, &[(&first, 1), (&second, 2), (&third, 3)]);

        let (issued, seen) = ask(&first, "lab/secret/a");
        assert_eq!(issued, Ok(0), "no leg to the group");
        assert!(
            seen.lock().unwrap().ended,
            "owed no Final of either member, with no turn of theirs"
        );
        let (issued, open) = ask(&first, "lab/open/a");
        assert_eq!(issued, Ok(1), "CONTROL: one leg, the group's");
        turns.until("the open get to end", || open.lock().unwrap().ended);
        assert_eq!(open.lock().unwrap().replies, ["lab/open/a"]);
        assert!(seen.lock().unwrap().replies.is_empty());
        assert_eq!(
            asked.load(SeqCst),
            1,
            "the member was asked the open query alone"
        );
        SessionDrive::close(&*third);
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    }

    /// A get's report notes a governed group whose rules deny the query as refused by its gate, as a
    /// link whose gate refused it is noted. CONTROL: the open key's query, sent. Turned red by a
    /// denial read as a group with no room (`GroupAsked` in `Session::issue_order`).
    #[cfg(feature = "link-report")]
    #[test]
    fn a_denied_query_is_reported_refused_by_the_groups_gate() {
        use wz_session_core::link_report::{LinkOutcome, LinkRefusal};
        let turns = Turns::new(SEED);
        let network = Arc::new(Network::default());
        let denies = Some(sending_no_secret(vec![AclMessage::Query]));
        let first = member(&turns, &network, 1, denies, Governs::On);
        let second = member(&turns, &network, 2, None, Governs::Default);
        until_all_know_each_other(&turns, &[(&first, 1), (&second, 2)]);
        for (key, outcome) in [
            ("lab/secret/a", LinkOutcome::Refused(LinkRefusal::Gate)),
            ("lab/open/a", LinkOutcome::Sent),
        ] {
            let report = crate::tests::Reported::with_room(2);
            let mut opts: wz_session_core::query_options::QueryOptionsOf<'_> = QueryOptions::get();
            opts.allowed_destination = Locality::Remote;
            opts.timeout_ms = 3_000;
            let opts = opts.with_link_report(&report);
            first
                .issue_get(
                    &wz_capi_port::GetOrder::plain(
                        key,
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(opts.ask()),
                    ),
                    None,
                    ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
                )
                .expect("the get is asked");
            let noted: Vec<_> = report.entries().iter().map(|entry| entry.2).collect();
            assert_eq!(noted, [outcome], "{key}");
        }
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    }

    /// A governed group is not sent a reply on a key the egress rules deny: the asking member's get
    /// on that key ends with the Final and no reply, while its get on the open key is answered.
    /// Turned red by a governed group's reply not asked of the rules (`StageReplies::offer`), or a
    /// Final held back with the reply it follows.
    #[test]
    fn a_reply_on_a_denied_key_is_not_sent_to_the_group() {
        let turns = Turns::new(SEED);
        let network = Arc::new(Network::default());
        let first = member(&turns, &network, 1, None, Governs::Default);
        let second = member(
            &turns,
            &network,
            2,
            Some(sending_no_secret(vec![AclMessage::Reply])),
            Governs::On,
        );
        let asked = Arc::new(AtomicUsize::new(0));
        serve(&second, Arc::clone(&asked));
        until_all_know_each_other(&turns, &[(&first, 1), (&second, 2)]);

        let (issued, secret) = ask(&first, "lab/secret/a");
        assert_eq!(issued, Ok(1), "one leg, the group's");
        turns.until("the secret get to end", || secret.lock().unwrap().ended);
        assert!(
            secret.lock().unwrap().replies.is_empty(),
            "the reply on the denied key"
        );
        let (_, open) = ask(&first, "lab/open/a");
        turns.until("the open get to end", || open.lock().unwrap().ended);
        assert_eq!(open.lock().unwrap().replies, ["lab/open/a"], "CONTROL");
        assert_eq!(asked.load(SeqCst), 2, "the member was asked both");
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    }
}
