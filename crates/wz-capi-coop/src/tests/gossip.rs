// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's gossip (`gossip`): two peers that each dial a third and nothing else come to hold a
//! face to each other, each dialled at the locator the other's listener is bound to, which the
//! third told it of. The sessions are the engine against itself in the simulated world
//! (`tests::sim`), each handed to the world and stepped by its turns, under each seed of its
//! list. The controls are the same three sessions where gossip does not introduce them: one of the
//! two gossips with nobody, or neither dials a node it is told of; the two then hold their face to
//! the third alone, and what one puts does not reach the other.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_codecs::whatami::WhatAmIMatcher;
use wz_router_core::gossip::GossipPolicy;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::redial_heap::counted;
use super::sim::{each_seed, HandedSession, IpEngine, Sim};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// The policy a peer gossips under where its configuration states none of the keys.
fn shipped() -> Option<GossipPolicy> {
    Some(GossipPolicy::shipped(WhatAmI::Peer))
}

/// A peer of the world on the host `10.0.0.{last}`, the node `id`, listening on a port the
/// world's stack picks there, dialling `dial` where it names an endpoint and gossiping under
/// `gossip`: handed to the world, with the endpoint it is bound to.
fn peer(
    sim: &Sim,
    last: u8,
    id: u8,
    dial: Option<&str>,
    gossip: Option<GossipPolicy>,
) -> (HandedSession, String) {
    let at = host(last);
    let engine = sim.open_ip_on(
        at,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(id),
            listen: vec![format!("tcp/{at}:0")],
            endpoints: dial
                .map(|endpoint| vec![endpoint.to_owned()])
                .unwrap_or_default(),
            gossip,
            ..client_config()
        },
    );
    let endpoint = engine.listening().pop().expect("one port is bound");
    (sim.hand(engine), endpoint)
}

/// A hub that gossips and two peers, B and C, that each dial it alone and gossip under `b` and
/// `c`, once each holds its face to the hub.
fn hub_and_two(
    sim: &Sim,
    b: Option<GossipPolicy>,
    c: Option<GossipPolicy>,
) -> (HandedSession, HandedSession, HandedSession) {
    let (hub, hub_at) = peer(sim, 2, 0xa1, None, shipped());
    let (b, _) = peer(sim, 3, 0xb2, Some(&hub_at), b);
    let (c, _) = peer(sim, 4, 0xc3, Some(&hub_at), c);
    sim.turns_until("the hub to hold B and C", || {
        hub.faces_up() == 2 && b.faces_up() >= 1 && c.faces_up() >= 1
    });
    (hub, b, c)
}

/// A subscriber on `demo/gossip/**` of `session`, and what it has heard.
fn hearing(session: &IpEngine) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = heard.clone();
    session
        .declare_entity_on_wire(
            "demo/gossip/**",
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

/// `from` puts `text` on `demo/gossip/x`, remote only.
fn put(from: &IpEngine, text: &[u8]) {
    from.publish_on_wire_all(
        "demo/gossip/x",
        &WireKey::literal(),
        text,
        &PublishOptions::put().with_locality(Locality::Remote),
    )
    .expect("a put the links carry");
}

/// B and C each dial the hub alone, and come to hold a face to each other: what the hub tells
/// each of the other names where the other listens, and each dials it there. What B puts then
/// reaches C over that face; the hub holds the two faces it was dialled on and is dialled by
/// neither again, as each already holds it.
#[test]
fn two_peers_that_each_dial_a_hub_come_to_hold_a_face_to_each_other() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, b, c) = hub_and_two(&sim, shipped(), shipped());
        sim.turns_until("B and C to hold a face to each other", || {
            b.faces_up() >= 2 && c.faces_up() >= 2
        });
        sim.turns_to_rest();
        assert_eq!(hub.faces_up(), 2, "the hub is dialled by neither again");
        let heard = hearing(&c);
        sim.turns_to_rest();
        put(&b, b"from-b");
        sim.turns_until("C to hear B", || {
            heard.lock().unwrap().iter().any(|got| got == b"from-b")
        });
    });
}

/// B and C stay apart where gossip introduces neither to the other: B gossips with nobody (no
/// policy, so it sends no list and dials no node), or both gossip and neither dials a node it is
/// told of (an autoconnect that names no role). Each then holds its face to the hub alone once the
/// world rests, and what B puts does not reach C: the hub, a peer, passes on no sample, so C hears
/// B only over a face of their own.
#[test]
fn two_peers_stay_apart_where_gossip_introduces_neither() {
    let mut nobody = GossipPolicy::shipped(WhatAmI::Peer);
    nobody.autoconnect = WhatAmIMatcher::empty();
    for (b_gossips, c_gossips, case) in [
        (None, shipped(), "B does not gossip"),
        (
            Some(nobody),
            Some(nobody),
            "neither dials a node it is told of",
        ),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, b, c) = hub_and_two(&sim, b_gossips, c_gossips);
            let heard = hearing(&c);
            sim.turns_to_rest();
            assert_eq!(
                (hub.faces_up(), b.faces_up(), c.faces_up()),
                (2, 1, 1),
                "{case}: each holds its face to the hub alone"
            );
            put(&b, b"from-b");
            sim.turns_to_rest();
            assert!(
                heard.lock().unwrap().is_empty(),
                "{case}: what B puts does not reach C"
            );
        });
    }
}

/// What the reads of a listening peer that gossips under `gossip` allocate while a client's face
/// comes up on it, in a world of `seed`. The listener is read on the test's thread, each of its
/// reads counted; the client dialling it is a stand-in of the world, whose work is left out of the
/// count.
fn a_clients_face_counted(seed: u64, gossip: Option<GossipPolicy>) -> u64 {
    let sim = Sim::new(seed);
    let at = host(2);
    let listener = sim.open_ip_on(
        at,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec![format!("tcp/{at}:0")],
            gossip,
            ..client_config()
        },
    );
    let endpoint = listener.listening().pop().expect("one port is bound");
    let to: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    let _client = sim.tcp_stand_in_dialling(host(3), to, 0xc1, WhatAmI::Client);
    counted(|| {
        sim.reads_until(&listener, "CONTROL: the client's face", || {
            listener.faces_up() == 1
        });
    })
}

/// A peer that gossips takes a client's face with no more of the heap than a peer that gossips
/// with nobody: a client's face is not gossip's (`GossipCore::takes_face_of`), so nothing of it
/// is built or held for gossip. CONTROL: the client's face comes up within the counted reads of
/// either. Turned red by a face coming up that builds its far end's identity or the session's
/// locators for gossip, or by a core that holds a client's face.
#[test]
fn a_peer_that_gossips_takes_a_clients_face_with_nothing_allocated_for_gossip() {
    each_seed(|seed| {
        let without = a_clients_face_counted(seed, None);
        let with = a_clients_face_counted(seed, shipped());
        assert_eq!(
            with, without,
            "a client's face coming up on a peer that gossips takes nothing of the heap for \
             gossip ({with} allocations with gossip, {without} without)"
        );
    });
}
