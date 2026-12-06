// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router role on this engine (`router`): the engine's router over two of its faces, a hub
//! that two clients dial in the simulated world (`tests::sim`), under each seed of its list. What
//! a client sends reaches the router through the read of the hub's face to it, and what the
//! router sends goes through the other face's own send place to the client at its end, whose
//! subscriber hears it.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, IpEngine, Sim};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// The key the clients' put is routed on.
const KEY: &str = "demo/routed";

/// The key the clients put on before the hub routes.
const KEY_BEFORE: &str = "demo/unrouted";

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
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

/// What `session` hears on `key`, each payload in the order it was handed.
fn hearing(session: &IpEngine, key: &str) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = heard.clone();
    session
        .declare_entity_on_wire(
            key,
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

/// `from` puts `payload` on `key` to its links.
fn put(from: &IpEngine, key: &str, payload: &[u8]) {
    from.publish_on_wire_all(
        key,
        &WireKey::literal(),
        payload,
        &PublishOptions::put().with_locality(Locality::Remote),
    )
    .expect("a put the links carry");
}

/// The hub's router holds the two faces the clients dialled it on, and a put B sends reaches C
/// once C declared its key: read off the hub's face to B by the walk of that face, routed by the
/// router, sent through the face to C's send place, and heard by C's subscriber. Before the hub
/// routes, what B puts on a key C declared reaches C not at all, which is the control. Turned red
/// by a walk that hands a routed face's records to the session and not the router
/// (`CoopEngine::walk`), or a look that hands the router no link (`CoopEngine::hold_in_router`).
#[test]
fn a_put_one_face_reads_is_routed_to_the_face_that_declared_its_key() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        let unrouted = hearing(&c, KEY_BEFORE);
        sim.turns_to_rest();
        put(&b, KEY_BEFORE, b"unrouted");
        sim.turns_to_rest();
        assert!(
            unrouted.lock().unwrap().is_empty(),
            "CONTROL: a hub that routes nothing forwards nothing"
        );
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        let heard = hearing(&c, KEY);
        sim.turns_to_rest();
        put(&b, KEY, b"routed");
        sim.turns_until("C to hear the put the router sent it", || {
            heard.lock().unwrap().iter().any(|got| got == b"routed")
        });
        sim.turns_to_rest();
        assert_eq!(
            heard.lock().unwrap().as_slice(),
            [b"routed".to_vec()],
            "C hears the routed put once"
        );
    });
}
