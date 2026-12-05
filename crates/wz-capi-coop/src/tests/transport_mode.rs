// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The unicast transport a session's links offer (`CoopConfig::transport_mode`): the QoS
//! transport, a conduit for each priority, runs on a link whose two ends both offered it, as
//! upstream's handshake settles it (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs`),
//! and a mode the build does not carry is refused at the open.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it, under each seed of its list.

#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
use std::net::{IpAddr, Ipv4Addr};
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
use std::sync::{Arc, Mutex};

#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
use wz_capi_port::{SessionEngine, SubscriberSink, WireKey};
use wz_session_core::transport_mode::{TransportMode, UnsupportedCapability};
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
use wz_session_core::{
    locality::Locality, publish_options::PublishOptions, qos::Priority, sink::SampleRef, WhatAmI,
};

#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
use super::sim::{each_seed, HandedSession, Sim, SESSION_HOST};
use super::{client_config, open_with_result};
use crate::{CoopConfig, OpenError};

/// The client's config, offering `mode`.
fn offering(mode: TransportMode) -> CoopConfig {
    CoopConfig {
        transport_mode: mode,
        ..client_config()
    }
}

/// Whether the open of `config` was refused for its transport mode.
fn refused_for_its_mode(config: CoopConfig) -> Option<UnsupportedCapability> {
    match open_with_result(config) {
        Some(OpenError::TransportMode(unsupported)) => Some(unsupported),
        _ => None,
    }
}

/// The lean transport is refused in every build, before anything is bound or dialled: its stream
/// framing is one no link of this engine writes. The CONTROL is the universal transport, which no
/// build refuses. Turned red by an open that admits the lean mode.
#[test]
fn a_session_that_asks_for_the_lean_transport_is_refused() {
    assert_eq!(
        refused_for_its_mode(offering(TransportMode::LowLatency)),
        Some(UnsupportedCapability {
            capability: "TransportMode::LowLatency",
            feature: "transport-lowlatency",
        })
    );
    assert_eq!(
        refused_for_its_mode(offering(TransportMode::Universal)),
        None,
        "CONTROL: the universal transport is every build's"
    );
}

/// A build without `transport-qos` refuses a session that asks for the QoS transport, naming the
/// feature, rather than opening links that offer none of it. Turned red by an admission that lets
/// the mode through without the feature.
#[cfg(not(feature = "transport-qos"))]
#[test]
fn a_build_without_the_qos_transport_refuses_a_session_that_asks_for_it() {
    assert_eq!(
        refused_for_its_mode(offering(TransportMode::Qos)),
        Some(UnsupportedCapability {
            capability: "TransportMode::Qos",
            feature: "transport-qos",
        })
    );
}

/// A build with `transport-qos` admits a session that asks for the QoS transport. Turned red by
/// the admission's arm of the mode.
#[cfg(feature = "transport-qos")]
#[test]
fn a_build_with_the_qos_transport_admits_a_session_that_asks_for_it() {
    assert_eq!(refused_for_its_mode(offering(TransportMode::Qos)), None);
}

/// A peer offering `mode`, listening on a port the world's stack picks on the session's host,
/// handed to the world, and the endpoint it is bound to.
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
fn listener(sim: &Sim, mode: TransportMode) -> (HandedSession, String) {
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
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
fn dialler(
    sim: &Sim,
    listener: &HandedSession,
    endpoint: &str,
    mode: TransportMode,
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
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
fn qos_of_faces(engine: &HandedSession) -> Vec<bool> {
    engine
        .face_snapshots()
        .iter()
        .map(|face| face.is_qos)
        .collect()
}

/// Two sessions that both offer `mode` run it on their link, each end reporting whether it is the
/// QoS transport, and a put of the default priority and one of another both reach the other end.
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
fn two_sessions_carry_puts_of_two_priorities(mode: TransportMode) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, mode);
        let heard: Arc<Mutex<Vec<(String, Vec<u8>)>>> = Arc::default();
        let into = heard.clone();
        listener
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
            .expect("the listener declares");
        let client = dialler(&sim, &listener, &endpoint, mode);
        let qos = mode == TransportMode::Qos;
        assert_eq!(qos_of_faces(&listener), [qos], "the listener's face");
        assert_eq!(qos_of_faces(&client), [qos], "the client's face");
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        client
            .publish_on_wire_all("lab/rig", &WireKey::literal(), b"plain", &remote)
            .expect("a put of the default priority the link carries");
        client
            .publish_on_wire_all(
                "lab/rig",
                &WireKey::literal(),
                b"urgent",
                &remote.with_priority(Priority::RealTime),
            )
            .expect("a put of another priority the link carries");
        sim.turns_until("the listener to hear both puts", || {
            heard.lock().unwrap().len() == 2
        });
        let mut payloads: Vec<(String, Vec<u8>)> = heard.lock().unwrap().clone();
        // Two conduits are two streams of sequence numbers: the order the two arrive in is the
        // link's, not the test's.
        payloads.sort();
        assert_eq!(
            payloads,
            [
                ("lab/rig".to_owned(), b"plain".to_vec()),
                ("lab/rig".to_owned(), b"urgent".to_vec()),
            ]
        );
    });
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
    two_sessions_carry_puts_of_two_priorities(TransportMode::Qos);
}

/// The CONTROL of [`two_sessions_that_offer_the_qos_transport_run_it_on_their_link`]: the same
/// sessions and puts over the universal transport, one conduit.
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn two_sessions_on_the_universal_transport_carry_the_same_puts() {
    two_sessions_carry_puts_of_two_priorities(TransportMode::Universal);
}

/// A link runs the QoS transport only when both ends offered it: a client that offers the
/// universal transport to a listener that offers QoS runs the universal one, at both ends. The
/// CONTROL of [`two_sessions_that_offer_the_qos_transport_run_it_on_their_link`]. Turned red by a
/// transport that reports the session's offer rather than what the handshake settled.
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn a_link_runs_the_qos_transport_only_when_both_ends_offer_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, TransportMode::Qos);
        let client = dialler(&sim, &listener, &endpoint, TransportMode::Universal);
        assert_eq!(qos_of_faces(&listener), [false], "the listener's face");
        assert_eq!(qos_of_faces(&client), [false], "the client's face");
    });
}
