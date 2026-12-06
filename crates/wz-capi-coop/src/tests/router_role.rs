// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router role on this engine (`router`): the engine's router over two of its faces, a hub
//! that two clients dial in the simulated world (`tests::sim`), under each seed of its list. What
//! the router is handed of a face is handed here as the face's read will hand it (step R7 of
//! docs/design/t5-router-on-coop.md); what it sends goes through the other face's own send place
//! to the client at its end, whose subscriber hears it.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::declare_build::build_declare_subscriber;
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::push_build::build_push_literal;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, IpEngine, Sim};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// The key the clients' put is routed on.
const KEY: &str = "demo/routed";

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// The zid of the node a test's session `id` is, as its peer's INIT carries it.
fn node(id: u8) -> Vec<u8> {
    config_zid(id).expect("a test's zid").as_slice().to_vec()
}

/// A peer of the world on `10.0.0.2`, listening on a port the world's stack picks there and
/// dialling nothing: handed to the world, with the endpoint it is bound to.
fn hub(sim: &Sim) -> (HandedSession, String) {
    let at = host(2);
    let engine = sim.open_ip_on(
        at,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec![format!("tcp/{at}:0")],
            ..client_config()
        },
    );
    let endpoint = engine.listening().pop().expect("one port is bound");
    (sim.hand(engine), endpoint)
}

/// A client of the world on `10.0.0.{last}`, the node `id`, dialling `hub`.
fn client(sim: &Sim, last: u8, id: u8, hub: &str) -> HandedSession {
    sim.open_handed(
        host(last),
        CoopConfig {
            zid: config_zid(id),
            endpoints: vec![hub.to_owned()],
            ..client_config()
        },
    )
}

/// What `session` hears on [`KEY`], each payload in the order it was handed.
fn hearing(session: &IpEngine) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = heard.clone();
    session
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            },
        )
        .expect("the session declares the subscriber");
    heard
}

/// A subscriber's declaration of [`KEY`], as a face's peer sends it.
fn declares_key() -> NetworkMessage {
    NetworkMessage::Declare(Box::new(
        build_declare_subscriber(0, 0, Some(KEY)).expect("a declaration a test writes"),
    ))
}

/// A put of `payload` on [`KEY`], as a face's peer sends it.
fn puts(payload: &[u8]) -> NetworkMessage {
    NetworkMessage::Push(Box::new(
        build_push_literal(KEY, payload).expect("a put a test writes"),
    ))
}

/// The hub's router holds the two faces the clients dialled it on, and a put the face to B reads
/// reaches C once the face to C declared its key: sent by the router through that face's send
/// place, and heard by C's subscriber. Before the declaration the router sends the put nowhere,
/// which is the control. Turned red by a face whose send lends nothing of the link
/// (`CoopFace::send_network_message_qos` and its tries answering without sending), or a router
/// that holds no face (`CoopEngine::route_faces`).
#[test]
fn a_put_one_face_reads_is_routed_to_the_face_that_declared_its_key() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let _b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        let heard = hearing(&c);
        sim.turns_to_rest();
        assert!(
            !hub.route_as_read(&node(0xb2), &[puts(b"before")]),
            "no router is made before the faces are routed"
        );
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        assert!(hub.route_as_read(&node(0xb2), &[puts(b"unasked")]));
        sim.turns_to_rest();
        assert!(
            heard.lock().unwrap().is_empty(),
            "CONTROL: a put no face declared the key of is sent nowhere"
        );
        assert!(hub.route_as_read(&node(0xc3), &[declares_key()]));
        assert!(hub.route_as_read(&node(0xb2), &[puts(b"routed")]));
        sim.turns_until("C to hear the put the router sent it", || {
            heard.lock().unwrap().iter().any(|got| got == b"routed")
        });
        assert_eq!(
            heard.lock().unwrap().as_slice(),
            [b"routed".to_vec()],
            "C hears the routed put once, and nothing before it"
        );
        assert!(
            !hub.route_as_read(&node(0xee), &[puts(b"nowhere")]),
            "no face reaches a node the hub holds no link to"
        );
    });
}
