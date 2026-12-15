// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session does when the network fails one of its links under it, end to end: a listener
//! and a client that dials it, the engine at both ends over a stream of the simulated world
//! (`tests::sim`), each handed to the world, under each seed of its list. The world breaks a
//! port, fails a stream's writes while its reads go on, or hands a stream bytes no session wrote;
//! what is asserted is what each end then does to its faces, its links and its dials.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, DialCount, HandedSession, IpEngine, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// Where the listener takes its peers.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host the client dials from.
const DIALLER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The key every put here is made on, which each end's subscriber matches.
const KEY: &str = "demo/fault/x";

/// A peer of the world that listens at [`LISTENER_AT`] and dials nothing, handed to the world.
fn listening(sim: &Sim) -> HandedSession {
    let config = CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec![format!("tcp/{LISTENER_AT}")],
        ..client_config()
    };
    sim.open_handed(SESSION_HOST, config)
}

/// A client of the world that dials the listener, handed to the world: it dials a lost link
/// again at once (`client_config`), and again 50 ms after a round no one answered, where without a
/// redial wait it would end with its link.
fn dialling(sim: &Sim) -> HandedSession {
    let config = CoopConfig {
        endpoints: vec![format!("tcp/{LISTENER_AT}")],
        zid: config_zid(0xc1),
        redial_ms: core::num::NonZeroU64::new(50),
        ..client_config()
    };
    sim.open_handed(DIALLER_HOST, config)
}

/// A subscriber of `session` on every key here, and the payload of each sample it was handed, in
/// the order it was handed them.
fn hearing(session: &IpEngine) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = heard.clone();
    session
        .declare_entity_on_wire(
            "demo/fault/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// `session` puts `payload` on [`KEY`], to its peers alone, and what the put answered.
fn put(session: &IpEngine, payload: &[u8]) -> Result<(), wz_capi_port::FanoutError> {
    session
        .publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .map(|_| ())
}

/// Whether each end holds its one face.
fn both_up(listener: &IpEngine, client: &IpEngine) -> bool {
    listener.faces_up() == 1 && client.faces_up() == 1
}

/// A listener and a client of a world of `seed`, the client's link up and the world at rest,
/// each end's subscriber declared to the other before the link came up: the world, the listener
/// and what it heard, the client and what it heard, and where the client's stream is bound on its
/// host.
#[allow(clippy::type_complexity)]
fn linked(
    seed: u64,
) -> (
    Sim,
    (HandedSession, Arc<Mutex<Vec<Vec<u8>>>>),
    (HandedSession, Arc<Mutex<Vec<Vec<u8>>>>),
    SocketAddr,
) {
    let sim = Sim::new(seed);
    let listener = listening(&sim);
    let listener_heard = hearing(&listener);
    let client = dialling(&sim);
    let client_heard = hearing(&client);
    sim.turns_until("the client's link to come up", || {
        both_up(&listener, &client)
    });
    sim.turns_to_rest();
    let at = sim
        .dialled_from(DIALLER_HOST, LISTENER_AT)
        .expect("the client dialled the listener");
    (sim, (listener, listener_heard), (client, client_heard), at)
}

/// The payloads `heard` holds.
fn heard_of(heard: &Mutex<Vec<Vec<u8>>>) -> Vec<Vec<u8>> {
    heard.lock().unwrap().clone()
}

/// The clock of `sim` in milliseconds.
fn now_ms(sim: &Sim) -> u64 {
    sim.clock().now_us() / 1_000
}

/// Turn `sim` with the clock moving 100 ms a turn until three of the client's leases passed.
fn three_leases(sim: &Sim) {
    let until = now_ms(sim) + 3 * client_config().lease_ms;
    sim.turns_with_time(100, "three of the client's leases to pass", || {
        now_ms(sim) >= until
    });
}

/// A listener whose port breaks for good once it took a client keeps the client's face: the
/// face's link stays the one the client dialled, its lease is kept over three of the client's
/// leases on the moving clock, and a put after the loss is heard. The CONTROL is the put before
/// the loss, heard over the same link, and the port listening until it broke. Turned red by a
/// broken port whose loss ends the session or its faces (`LinkSupervisor::accept_at` answering
/// `Accepted::Broken`, `TransportState::next_accepted`), or by a face whose lease is no longer
/// kept once its port went.
#[test]
fn an_accepted_face_outlives_the_port_it_came_in_on() {
    each_seed(|seed| {
        let (sim, (listener, _), (client, heard), _) = linked(seed);
        assert_eq!(put(&listener, b"before"), Ok(()));
        sim.turns_until(
            "CONTROL: the client to hear the put before the loss",
            || heard_of(&heard).len() == 1,
        );
        assert_eq!(
            listener.listening().len(),
            1,
            "CONTROL: seed {seed:#x}: the port listens"
        );
        sim.break_port_at(LISTENER_AT);
        sim.turns_until("the listener to let its broken port go", || {
            listener.listening().is_empty()
        });
        three_leases(&sim);
        assert!(
            both_up(&listener, &client),
            "seed {seed:#x}: the accepted face and the client's link stand"
        );
        assert_eq!(
            sim.dialled(DIALLER_HOST, LISTENER_AT),
            DialCount {
                begun: 1,
                made: 1,
                after_made: 0
            },
            "seed {seed:#x}: the link was never dialled again"
        );
        assert_eq!(put(&listener, b"after"), Ok(()));
        sim.turns_until("the client to hear the put after the loss", || {
            heard_of(&heard).len() == 2
        });
        assert_eq!(
            heard_of(&heard),
            vec![b"before".to_vec(), b"after".to_vec()],
            "seed {seed:#x}"
        );
    });
}
