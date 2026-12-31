// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The access control of a session's faces (`CoopConfig::traffic_policy`): a record a face's peer
//! sends that the policy's ingress rules refuse is handed nowhere, and one they allow is handed as
//! before, as upstream's ingress interceptor filters what a transport receives
//! (`zenoh/src/net/routing/interceptor/access_control.rs` @
//! `impl InterceptorTrait for IngressAclEnforcer {`); a message a link sends that the egress rules
//! refuse is sent nowhere, as upstream's egress interceptor filters what a transport sends
//! (`zenoh/src/net/routing/interceptor/access_control.rs` @
//! `impl InterceptorTrait for EgressAclEnforcer {`).
//!
//! The links are the world's streams (`tests::sim`): a listener and a client that dials it and
//! puts, either of which states the policy, under each seed of its list.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use wz_capi_port::{SessionApi, WireKey};
use wz_router_core::interceptor::{
    AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, InterceptorConfig, Permission,
    SubjectSelector, Zid,
};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

use super::client_config;
use super::sim::{each_seed, Sim};
use super::transport_mode::{dialler, hear, listener};
use crate::CoopConfig;

/// The byte the client's zid is made of (`transport_mode::dialler`).
const CLIENT_ZID: u8 = 0xc1;

/// A peer's zid as its Init carries it: four bytes of `byte`.
fn zid(byte: u8) -> Zid {
    Zid::try_from(vec![byte; 4]).expect("a zid")
}

/// The traffic policy of the access control `acl` alone.
pub(super) fn policy_of(acl: AclPolicy) -> InterceptorConfig {
    InterceptorConfig::default().with_acl(acl)
}

/// A policy that allows what no rule names and denies, on ingress, a put from `subject` on a key
/// under `lab/secret/`.
fn denying_secret_puts_of(subject: SubjectSelector) -> AclPolicy {
    denying_secret_puts(subject, AclFlow::Ingress)
}

/// A policy that allows what no rule names and denies, in the direction `flow`, a put on a key
/// under `lab/secret/` of a face whose peer `subject` selects.
fn denying_secret_puts(subject: SubjectSelector, flow: AclFlow) -> AclPolicy {
    denying(subject, flow, AclMessage::Put, "lab/secret/**")
}

/// A policy that allows what no rule names and denies, in the direction `flow`, a `message` on a key
/// `keys` includes of a face whose peer `subject` selects.
pub(super) fn denying(
    subject: SubjectSelector,
    flow: AclFlow,
    message: AclMessage,
    keys: &str,
) -> AclPolicy {
    AclPolicy::new(AclConfig {
        default_permission: Permission::Allow,
        rules: vec![AclRule {
            subject,
            key_exprs: vec![keys.to_owned()],
            messages: vec![message],
            flow,
            permission: Permission::Deny,
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
            usernames: Vec::new(),
            cert_common_names: Vec::new(),
        }],
    })
}

/// The keys a listener that states `policy` hears of two puts of a client that dials it, on
/// `lab/secret/a` and then on `lab/open/a`: read once the second is heard, which the link carries
/// after the first, in its order.
fn keys_heard_under(seed: u64, policy: Option<AclPolicy>) -> Vec<String> {
    keys_heard(seed, policy, None)
}

/// [`keys_heard_under`] with the client stating `at_client` and the listener `at_listener`.
fn keys_heard(
    seed: u64,
    at_listener: Option<AclPolicy>,
    at_client: Option<AclPolicy>,
) -> Vec<String> {
    let sim = Sim::new(seed);
    let (listener, endpoint) = listener(
        &sim,
        client_config().with(|config| CoopConfig {
            traffic_policy: at_listener.map(policy_of),
            ..config
        }),
    );
    let heard = hear(&listener, "lab/**");
    let client = dialler(
        &sim,
        &listener,
        &endpoint,
        client_config().with(|config| CoopConfig {
            traffic_policy: at_client.map(policy_of),
            ..config
        }),
    );
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    for key in ["lab/secret/a", "lab/open/a"] {
        client
            .publish_on_wire_all(key, &WireKey::literal(), b"x", &remote)
            .expect("a put the link carries");
    }
    sim.turns_until("the listener to hear the put on lab/open/a", || {
        heard
            .lock()
            .unwrap()
            .iter()
            .any(|(key, _)| key == "lab/open/a")
    });
    let keys = heard
        .lock()
        .unwrap()
        .iter()
        .map(|(key, _)| key.clone())
        .collect();
    keys
}

/// A put on a key the ingress rules deny is handed to no subscriber, and the put after it, on a key
/// no rule names, is handed. The CONTROL is the same pair of puts to a listener that states no
/// policy, which hears both. Turned red by a receive that asks no admission of the records it hands
/// (`DirectSink::judges`), or by a rule judged against a key the face's aliases do not resolve.
#[test]
fn a_put_the_ingress_rules_deny_is_handed_nowhere_and_one_they_allow_is_handed() {
    each_seed(|seed| {
        assert_eq!(
            keys_heard_under(seed, None),
            ["lab/secret/a", "lab/open/a"],
            "CONTROL: no policy"
        );
        assert_eq!(
            keys_heard_under(seed, Some(denying_secret_puts_of(SubjectSelector::Any))),
            ["lab/open/a"]
        );
    });
}

/// A link that answers no Interest is handed one all the same where the session's ingress rules judge
/// what it reads, so the rules see it. The CONTROL is the same Interest to a session that states no
/// policy, whose read passes it in a build that asks for no declaration a link lost. Turned red by a read that passes a judged record
/// (`DirectSink::passes_interests`).
#[cfg(wz_initial_final)]
#[test]
fn an_interest_the_ingress_rules_judge_is_handed_where_no_link_answers_it() {
    use core::sync::atomic::Ordering;
    use wz_session_core::driver_loop::RecordKind;

    use super::sim::STAND_IN_AT;
    use super::{CatchAll, Command, PASSED_AND_HANDED_LOSSY, ROUTER_ZID};

    each_seed(|seed| {
        for (judged, passed_and_handed) in [(false, PASSED_AND_HANDED_LOSSY), (true, (0, 1))] {
            let sim = Sim::new(seed);
            // Announced as a client, so the session asks it nothing and it answers nothing.
            let peer = sim.stand_in_announcing(
                STAND_IN_AT,
                ROUTER_ZID,
                wz_session_core::WhatAmI::Client,
                CatchAll::None,
            );
            let engine = sim.open(sim.config().with(|config| CoopConfig {
                traffic_policy:
                    judged.then(|| policy_of(denying_secret_puts_of(SubjectSelector::Any))),
                ..config
            }));
            peer.send(Command::AskSubscribers(41, "demo/**"));
            let counts = || {
                (
                    engine.takes.interests_passed.load(Ordering::SeqCst),
                    engine.takes.record_hands[RecordKind::Interest as usize].load(Ordering::SeqCst),
                )
            };
            sim.reads_until(&engine, "the Interest to be read", || counts() != (0, 0));
            assert_eq!(counts(), passed_and_handed, "judged: {judged}");
        }
    });
}

/// A rule that names a peer governs that peer's face and no other: a deny naming the client's zid
/// refuses its put, and the same deny naming another node's leaves the face ungoverned. Turned red
/// by a context that names no subject (`FacePeer::peer_zid_routing`), under which a rule
/// naming a peer governs no face.
#[test]
fn a_rule_that_names_a_peer_governs_that_peers_face_alone() {
    each_seed(|seed| {
        assert_eq!(
            keys_heard_under(
                seed,
                Some(denying_secret_puts_of(SubjectSelector::Zid(zid(0xd1))))
            ),
            ["lab/secret/a", "lab/open/a"],
            "CONTROL: a rule naming another node"
        );
        assert_eq!(
            keys_heard_under(
                seed,
                Some(denying_secret_puts_of(SubjectSelector::Zid(zid(
                    CLIENT_ZID
                ))))
            ),
            ["lab/open/a"]
        );
    });
}

/// A put on a key the egress rules of the session that sends it deny leaves nothing on its link,
/// and the put after it, on a key no rule names, is sent and heard. The CONTROLS are the same pair
/// of puts from a client that states no policy, and from one whose rule governs what it receives
/// alone: the listener hears both. Turned red by a link given no egress gate when it is made
/// (`LinkMaking::tell_made`), by a put that asks no gate, or by a gate built of the ingress rules.
#[test]
fn a_put_the_egress_rules_deny_leaves_nothing_and_one_they_allow_is_heard() {
    each_seed(|seed| {
        assert_eq!(
            keys_heard(seed, None, None),
            ["lab/secret/a", "lab/open/a"],
            "CONTROL: no policy"
        );
        assert_eq!(
            keys_heard(
                seed,
                None,
                Some(denying_secret_puts(SubjectSelector::Any, AclFlow::Ingress))
            ),
            ["lab/secret/a", "lab/open/a"],
            "CONTROL: a rule of what the client receives"
        );
        assert_eq!(
            keys_heard(
                seed,
                None,
                Some(denying_secret_puts(SubjectSelector::Any, AclFlow::Egress))
            ),
            ["lab/open/a"]
        );
    });
}

/// The egress gate is the link's before the link sends anything: a key a listener declared while
/// it held no link is told the client's link by the replay when the link comes up, and the gate,
/// which reads a key a put names by that declaration's id as the literal the link declared it for,
/// admits the put on it. A gate installed after the replay would hold no literal for the id and
/// refuse every put on it, which the client would then never hear. The put on a key the rules
/// deny, named by its own declaration and sent before each admitted one on the same link, is
/// never heard.
#[test]
fn a_key_declared_before_the_link_is_read_by_the_gate_the_link_is_made_with() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = super::transport_mode::listener(
            &sim,
            client_config().with(|config| CoopConfig {
                traffic_policy: Some(policy_of(denying_secret_puts(
                    SubjectSelector::Any,
                    AclFlow::Egress,
                ))),
                ..config
            }),
        );
        assert_eq!(
            listener.faces_up(),
            0,
            "precondition: declared before the link is up"
        );
        let open = listener.acquire_keyexpr("lab/open").expect("a declaration");
        let secret = listener
            .acquire_keyexpr("lab/secret")
            .expect("a declaration");
        let client = dialler(&sim, &listener, &endpoint, client_config());
        let heard = hear(&client, "lab/**");
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        // The listener learns of the client's subscriber over the link: it puts until the client
        // hears one.
        sim.turns_until("the client to hear the put on lab/open/b", || {
            for (key, id) in [
                ("lab/secret/b", crate::tests::held_mapping(&secret)),
                ("lab/open/b", crate::tests::held_mapping(&open)),
            ] {
                let _ = listener.publish_on_wire_all(
                    key,
                    &WireKey::aliased_tail(id, "/b".len()),
                    b"x",
                    &remote,
                );
            }
            !heard.lock().unwrap().is_empty()
        });
        assert!(heard
            .lock()
            .unwrap()
            .iter()
            .all(|(key, _)| key == "lab/open/b"));
    });
}

/// A get the egress rules deny is answered at once, as upstream answers a request its egress
/// interceptor refuses with its Final and rejects a current Interest it refuses
/// (`zenoh/src/net/primitives/mux.rs` @ `face.reject_interest(interest_id);`): its leg ends with
/// no reply and the deadline is not waited for.
#[cfg(feature = "query")]
mod refused_asks {
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{GetOf, Refusal, ReplyCallback, WireKey};
    use wz_router_core::interceptor::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
    };
    use wz_session_core::reply_sink::ReplyRef;

    use super::super::get::{remote_get, settle};
    use super::super::sim::{each_seed, Sim, SimEngine, StandIn};
    use super::super::{CatchAll, Command};
    use super::policy_of;
    use crate::{CoopConfig, EngineHold};

    /// What a get's callback saw: the count of replies, and whether it was dropped, which is the
    /// get's end.
    #[derive(Default)]
    struct Heard {
        replies: usize,
        ended: bool,
    }

    /// Owned by the get's callback, so the get is marked ended when the callback is dropped.
    struct Ends(Arc<Mutex<Heard>>);

    impl Drop for Ends {
        fn drop(&mut self) {
            self.0.lock().unwrap().ended = true;
        }
    }

    /// A policy that allows what no rule names and denies, on egress, a query and a liveliness
    /// get on a key under `lab/secret/`.
    fn denying_secret_asks() -> AclPolicy {
        AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec!["lab/secret/**".to_owned()],
                messages: vec![AclMessage::Query, AclMessage::LivelinessQuery],
                flow: AclFlow::Egress,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        })
    }

    /// A session under [`denying_secret_asks`] dialling a stand-in that answers no query.
    fn opened(sim: &Sim) -> (StandIn, EngineHold<SimEngine>) {
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            traffic_policy: Some(policy_of(denying_secret_asks())),
            ..config
        }));
        settle(sim, &router, &engine, Command::Silence);
        (router, engine)
    }

    /// Ask `engine` the get `of` on `keyexpr`, what its callback sees kept in what is returned.
    fn ask(
        engine: &SimEngine,
        keyexpr: &str,
        of: GetOf<'_>,
    ) -> (Result<usize, Refusal>, Arc<Mutex<Heard>>) {
        let heard = Arc::new(Mutex::new(Heard::default()));
        let ends = Ends(heard.clone());
        let callback = ReplyCallback::shared(move |_: &ReplyRef<'_>| {
            ends.0.lock().unwrap().replies += 1;
        });
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(keyexpr, &WireKey::literal(), of),
            None,
            callback,
        );
        (issued, heard)
    }

    /// A query the egress rules deny leaves nothing on the link and ends with no reply as the
    /// session comes to rest, the clock standing still, long before its deadline. The CONTROL is
    /// a query on a key they allow, which reaches the peer and stands, no answer coming. Turned
    /// red by a refused query consumed as one sent (`SessionLinkActions::send_get_parts`), whose
    /// leg waits for its deadline, or by a leg the refusal ends as a link's refusal, which ends
    /// the get with an error.
    #[test]
    fn a_query_the_egress_rules_deny_ends_at_once_with_no_reply() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            let mut opts = remote_get();
            opts.timeout_ms = 300_000;

            let (issued, allowed) = ask(&engine, "lab/open/a", GetOf::Query(opts.ask()));
            assert_eq!(issued, Ok(1), "CONTROL: asked of the peer");
            sim.rest(&engine);
            assert_eq!(router.seen(|s| s.queries), 1, "CONTROL: the query went out");
            assert!(!allowed.lock().unwrap().ended, "CONTROL: it stands");

            let (issued, denied) = ask(&engine, "lab/secret/a", GetOf::Query(opts.ask()));
            assert_eq!(issued, Ok(1), "the denied query is issued");
            sim.rest(&engine);
            assert_eq!(router.seen(|s| s.queries), 1, "nothing went out");
            let denied = denied.lock().unwrap();
            assert!(denied.ended, "ended before its deadline");
            assert_eq!(denied.replies, 0, "with no reply, not even a timeout's");
        });
    }

    /// A liveliness get the egress rules deny sends no Interest and ends with no reply as the
    /// session comes to rest, the clock standing still, long before its deadline. The CONTROL is
    /// one on a key they allow, whose Interest reaches the peer. Turned red by a refused Interest
    /// consumed as one sent (`SessionLinkActions::send_interest_liveliness_get`), whose leg
    /// waits for its deadline.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_liveliness_get_the_egress_rules_deny_ends_at_once_with_no_reply() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            let tokens = || GetOf::tokens(300_000);
            let before = router.seen(|s| s.interests);

            let (issued, _allowed) = ask(&engine, "lab/open/a", tokens());
            assert_eq!(issued, Ok(1), "CONTROL: asked of the peer");
            sim.rest(&engine);
            let sent = router.seen(|s| s.interests);
            assert_eq!(sent, before + 1, "CONTROL: its Interest went out");

            let (issued, denied) = ask(&engine, "lab/secret/a", tokens());
            assert_eq!(issued, Ok(1), "the denied get is issued");
            sim.rest(&engine);
            assert_eq!(router.seen(|s| s.interests), sent, "nothing went out");
            let denied = denied.lock().unwrap();
            assert!(denied.ended, "ended before its deadline");
            assert_eq!(denied.replies, 0, "with no reply, not even a timeout's");
        });
    }
}
