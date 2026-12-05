// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The unicast transport a session's links offer (`CoopConfig::transport_mode`): the QoS
//! transport, a conduit for each priority, runs on a link whose two ends both offered it, as
//! upstream's handshake settles it (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs`),
//! and a link whose ends offered different ones runs the universal transport. A mode the build
//! does not carry is refused at the open.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it, under each seed of its list.

#[cfg(all(feature = "listen", feature = "connectivity"))]
use std::net::{IpAddr, Ipv4Addr};
#[cfg(all(feature = "listen", feature = "connectivity"))]
use std::sync::{Arc, Mutex};

#[cfg(all(feature = "listen", feature = "connectivity"))]
use wz_capi_port::{SessionEngine, SubscriberSink, WireKey};
#[cfg(feature = "transport-qos")]
use wz_session_core::transport_mode::{TransportMode, UnsupportedCapability};
#[cfg(all(feature = "listen", feature = "connectivity"))]
use wz_session_core::{
    locality::Locality, publish_options::PublishOptions, qos::Priority, sink::SampleRef, WhatAmI,
};

#[cfg(all(feature = "listen", feature = "connectivity"))]
use super::sim::{each_seed, HandedSession, Sim, SESSION_HOST};
use super::{client_config, open_with_result};
use crate::{CoopConfig, SessionTransport};

/// The client's config, offering `mode`.
fn offering(mode: Option<SessionTransport>) -> CoopConfig {
    CoopConfig {
        transport_mode: mode,
        ..client_config()
    }
}

/// The universal transport, the field's `None`, is every build's: an open of a config that names
/// nothing to dial is refused for that, and for nothing of its transport. Turned red by an
/// admission that refuses it.
#[test]
fn every_build_admits_a_session_on_the_universal_transport() {
    assert!(matches!(
        open_with_result(offering(None)),
        Some(crate::OpenError::NoEndpoint)
    ));
}

/// What the open of `config` was refused with for its transport mode.
#[cfg(feature = "transport-qos")]
fn refused_for_its_mode(config: CoopConfig) -> Option<UnsupportedCapability> {
    match open_with_result(config) {
        Some(crate::OpenError::TransportMode(unsupported)) => Some(unsupported),
        _ => None,
    }
}

/// A build with `transport-qos` admits a session that asks for the QoS transport or names the
/// universal one, and refuses one that asks for the lean transport, which no link of the engine
/// frames, naming the feature that would carry it. Turned red by an admission arm that lets the
/// lean mode through, or refuses one the build carries.
#[cfg(feature = "transport-qos")]
#[test]
fn a_build_with_the_qos_transport_admits_it_and_refuses_the_lean_one() {
    assert_eq!(
        refused_for_its_mode(offering(Some(TransportMode::Qos))),
        None
    );
    assert_eq!(
        refused_for_its_mode(offering(Some(TransportMode::Universal))),
        None
    );
    assert_eq!(
        refused_for_its_mode(offering(Some(TransportMode::LowLatency))),
        Some(UnsupportedCapability {
            capability: "TransportMode::LowLatency",
            feature: "transport-lowlatency",
        })
    );
}

/// A peer offering `mode`, listening on a port the world's stack picks on the session's host,
/// handed to the world, and the endpoint it is bound to.
#[cfg(all(feature = "listen", feature = "connectivity"))]
fn listener(sim: &Sim, mode: Option<SessionTransport>) -> (HandedSession, String) {
    let engine = sim.open_ip_on(
        SESSION_HOST,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: super::config_zid(0xa1),
            listen: vec![format!("tcp/{SESSION_HOST}:0")],
            transport_mode: mode,
            ..client_config()
        },
    );
    let endpoint = engine.listening().pop().expect("one port is bound");
    (sim.hand(engine), endpoint)
}

/// A client on another host of the world offering `mode`, dialling `endpoint`, handed to the
/// world once its face is up at `listener`.
#[cfg(all(feature = "listen", feature = "connectivity"))]
fn dialler(
    sim: &Sim,
    listener: &HandedSession,
    endpoint: &str,
    mode: Option<SessionTransport>,
) -> HandedSession {
    let client = sim.hand(sim.open_ip_on(
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)),
        CoopConfig {
            endpoints: vec![endpoint.to_owned()],
            zid: super::config_zid(0xc1),
            transport_mode: mode,
            ..client_config()
        },
    ));
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == 1
    });
    client
}

/// Whether each face `engine` stands on runs the QoS transport, in the order it lists them.
#[cfg(all(feature = "listen", feature = "connectivity"))]
fn qos_of_faces(engine: &HandedSession) -> Vec<bool> {
    engine
        .face_snapshots()
        .iter()
        .map(|face| face.is_qos)
        .collect()
}

/// What a subscriber of `engine` on `pattern` hears, each sample's key and payload.
#[cfg(all(feature = "listen", feature = "connectivity"))]
fn hear(engine: &HandedSession, pattern: &str) -> Arc<Mutex<Vec<(String, Vec<u8>)>>> {
    let heard: Arc<Mutex<Vec<(String, Vec<u8>)>>> = Arc::default();
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            pattern,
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
        .expect("the session declares");
    heard
}

/// A listener offering `at_listener` and a client offering `at_client` exchange puts both ways
/// over their link: from the client a put of the default priority, one of another and one of many
/// bytes, all three heard by the listener, and from the listener puts the client hears. Each end
/// reports the QoS transport on its face exactly when `qos` says the link runs it.
#[cfg(all(feature = "listen", feature = "connectivity"))]
fn two_sessions_exchange_puts(
    at_listener: Option<SessionTransport>,
    at_client: Option<SessionTransport>,
    qos: bool,
) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, at_listener);
        let at_lab = hear(&listener, "lab/**");
        let client = dialler(&sim, &listener, &endpoint, at_client);
        let back = hear(&client, "back/**");
        assert_eq!(qos_of_faces(&listener), [qos], "the listener's face");
        assert_eq!(qos_of_faces(&client), [qos], "the client's face");
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        let many = vec![0x5Au8; 600];
        client
            .publish_on_wire_all("lab/rig", &WireKey::literal(), b"plain", &remote)
            .expect("a put of the default priority the link carries");
        client
            .publish_on_wire_all(
                "lab/rig",
                &WireKey::literal(),
                b"urgent",
                &remote.clone().with_priority(Priority::RealTime),
            )
            .expect("a put of another priority the link carries");
        client
            .publish_on_wire_all("lab/many", &WireKey::literal(), &many, &remote)
            .expect("a put of many bytes the link carries");
        sim.turns_until("the listener to hear the three puts", || {
            at_lab.lock().unwrap().len() == 3
        });
        let mut payloads: Vec<(String, Vec<u8>)> = at_lab.lock().unwrap().clone();
        // Two conduits are two streams of sequence numbers: the order the puts arrive in is the
        // link's, not the test's.
        payloads.sort();
        assert_eq!(
            payloads,
            [
                ("lab/many".to_owned(), many.clone()),
                ("lab/rig".to_owned(), b"plain".to_vec()),
                ("lab/rig".to_owned(), b"urgent".to_vec()),
            ]
        );
        // The listener learns of the client's subscriber over the link: it puts until the client
        // hears one.
        sim.turns_until("the client to hear the listener's put", || {
            let _ =
                listener.publish_on_wire_all("back/rig", &WireKey::literal(), b"reply", &remote);
            !back.lock().unwrap().is_empty()
        });
        assert!(back
            .lock()
            .unwrap()
            .iter()
            .all(|(key, payload)| key == "back/rig" && payload == b"reply"));
    });
}

/// The CONTROL of the tests of each transport: the same sessions and puts over the universal
/// transport, which every build carries.
#[cfg(all(feature = "listen", feature = "connectivity"))]
#[test]
fn two_sessions_on_the_universal_transport_exchange_puts() {
    two_sessions_exchange_puts(None, None, false);
}

/// Two sessions that both offer the QoS transport run it on their link, and a put of each priority
/// rides that priority's conduit to the other end. Turned red by a transport that does not stage
/// the session's offer on a link's actions.
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn two_sessions_that_offer_the_qos_transport_run_it_on_their_link() {
    two_sessions_exchange_puts(Some(TransportMode::Qos), Some(TransportMode::Qos), true);
}

/// A link runs the QoS transport only when both ends offered it: a client that offers the
/// universal transport to a listener that offers QoS runs the universal one, at both ends, and
/// the puts go on. Turned red by a transport that reports the session's offer rather than what the
/// handshake settled.
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn a_link_runs_the_qos_transport_only_when_both_ends_offer_it() {
    two_sessions_exchange_puts(Some(TransportMode::Qos), None, false);
}
