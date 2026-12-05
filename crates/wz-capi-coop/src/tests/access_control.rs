// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The access control of a session's faces (`CoopConfig::access_control`): a record a face's peer
//! sends that the policy's ingress rules refuse is handed nowhere, and one they allow is handed as
//! before, as upstream's ingress interceptor filters what a transport receives
//! (`zenoh/src/net/routing/interceptor/access_control.rs` @
//! `impl InterceptorTrait for IngressAclEnforcer {`).
//!
//! The links are the world's streams (`tests::sim`): a listener that states the policy and a
//! client that dials it and puts, under each seed of its list.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use wz_capi_port::WireKey;
use wz_router_core::interceptor::{
    AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector, Zid,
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

/// A policy that allows what no rule names and denies, on ingress, a put from `subject` on a key
/// under `lab/secret/`.
fn denying_secret_puts_of(subject: SubjectSelector) -> AclPolicy {
    AclPolicy::new(AclConfig {
        default_permission: Permission::Allow,
        rules: vec![AclRule {
            subject,
            key_exprs: vec!["lab/secret/**".to_owned()],
            messages: vec![AclMessage::Put],
            flow: AclFlow::Ingress,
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
    let sim = Sim::new(seed);
    let (listener, endpoint) = listener(
        &sim,
        CoopConfig {
            access_control: policy,
            ..client_config()
        },
    );
    let heard = hear(&listener, "lab/**");
    let client = dialler(&sim, &listener, &endpoint, client_config());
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

/// A rule that names a peer governs that peer's face and no other: a deny naming the client's zid
/// refuses its put, and the same deny naming another node's leaves the face ungoverned. Turned red
/// by a context that names no subject (`IngressPeer::peer_zid_routing`), under which a rule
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
