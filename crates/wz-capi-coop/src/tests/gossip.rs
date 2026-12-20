// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's gossip (`gossip`): two peers that each dial a third and nothing else come to hold a
//! face to each other, each dialled at the locator the other's listener is bound to, which the
//! third told it of. The sessions are the engine against itself in the simulated world
//! (`tests::sim`), each handed to the world and stepped by its turns, under each seed of its
//! list. The controls are the same three sessions where gossip does not introduce them: one of the
//! two gossips with nobody, or neither dials a node it is told of; the two then hold their face to
//! the third alone, and what one puts does not reach the other. A peer told of a node at an endpoint
//! it dials itself leaves that dial to its own endpoints, and holds one face to the node.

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
use crate::{CoopConfig, DialSet};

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
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(id),
                gossip,
                ..config
            })
            .dial(
                dial.map(|endpoint| vec![endpoint.to_owned()])
                    .unwrap_or_default(),
            )
            .listen(vec![format!("tcp/{at}:0")]),
    );
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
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

/// B and C each dial the hub alone, and come to hold one face to each other: what the hub tells
/// each of the other names where the other listens, and each dials it there, the two dials
/// crossing. A session that gossips admits its links, as upstream's transport holds one transport
/// to a node (`io/zenoh-transport/src/unicast/manager.rs` @ `self.init_existing_transport_unicast(`),
/// so of the two links between B and C one is kept at both ends. What B puts then reaches C once
/// over that face; the hub holds the two faces it was dialled on and is dialled by neither again,
/// as each already holds it. Turned red by a session that gossips with its links unadmitted, which
/// keeps both crossing links as two faces and carries each put between B and C twice.
#[test]
fn two_peers_that_each_dial_a_hub_come_to_hold_a_face_to_each_other() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, b, c) = hub_and_two(&sim, shipped(), shipped());
        sim.turns_until("B and C to hold a face to each other", || {
            b.faces_up() >= 2 && c.faces_up() >= 2
        });
        sim.turns_to_rest();
        assert_eq!(
            (hub.faces_up(), b.faces_up(), c.faces_up()),
            (2, 2, 2),
            "seed {seed:#x}: one face for each two nodes"
        );
        let heard = hearing(&c);
        sim.turns_to_rest();
        put(&b, b"from-b");
        sim.turns_to_rest();
        assert_eq!(
            heard.lock().unwrap().as_slice(),
            [b"from-b".to_vec()],
            "seed {seed:#x}: what B puts reaches C once"
        );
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

/// A peer that dials a hub and B, a peer of the hub, each named by its own endpoints and each held
/// as a peer of its own, holds one face to each. The hub's list names B at the endpoint the session
/// dials beside the hub anyway, and the gossip leaves that locator to the session's own dial, as
/// upstream's gossip connects to no locator of the endpoints its configuration names
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `.filter(|l| !configured_locators.contains(l))`).
/// The session listens on nothing, so no node is told of it and the faces it holds are its own
/// dials alone. What B puts then reaches it once. Turned red by a gossip that dials a node at an
/// endpoint the session dials itself, which holds two faces to B and hears each of its puts twice.
#[test]
fn a_peer_told_of_a_node_at_an_endpoint_it_dials_holds_one_face_to_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = peer(&sim, 2, 0xa1, None, shipped());
        let (b, b_at) = peer(&sim, 3, 0xb2, Some(&hub_at), shipped());
        sim.turns_until("the hub to hold B", || {
            hub.faces_up() == 1 && b.faces_up() == 1
        });
        let session = sim.hand(
            sim.open_ip_on(
                host(4),
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        zid: config_zid(0xc3),
                        gossip: shipped(),
                        dial_set: DialSet::Every,
                        ..config
                    })
                    .dial(vec![hub_at, b_at]),
            ),
        );
        sim.turns_until("the session to hold the hub and B", || {
            session.faces_up() >= 2
        });
        sim.turns_to_rest();
        assert_eq!(
            (hub.faces_up(), b.faces_up(), session.faces_up()),
            (2, 2, 2),
            "seed {seed:#x}: one face for each two nodes"
        );
        let heard = hearing(&session);
        sim.turns_to_rest();
        put(&b, b"from-b");
        sim.turns_to_rest();
        assert_eq!(
            heard.lock().unwrap().as_slice(),
            [b"from-b".to_vec()],
            "seed {seed:#x}: what B puts reaches the session once"
        );
    });
}

/// What the reads of a listening peer that gossips under `gossip` allocate while the face of a
/// node that announces itself as `whatami` comes up on it, in a world of `seed`. The listener is
/// read on the test's thread, each of its reads counted; the node dialling it is a stand-in of the
/// world, whose work is left out of the count.
fn a_face_counted(seed: u64, whatami: WhatAmI, gossip: Option<GossipPolicy>) -> u64 {
    let sim = Sim::new(seed);
    let at = host(2);
    let listener = sim.open_ip_on(
        at,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa1),
                gossip,
                ..config
            })
            .listen(vec![format!("tcp/{at}:0")]),
    );
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let to: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    let _dialler = sim.tcp_stand_in_dialling(host(3), to, 0xc1, whatami);
    counted(|| {
        sim.reads_until(&listener, "CONTROL: the dialler's face", || {
            listener.faces_up() == 1
        });
    })
}

/// A peer that gossips takes a client's face with no more of the heap than a peer that gossips
/// with nobody: a client's face is not gossip's (`takes_face_of`), so nothing of it
/// is built or held for gossip. CONTROL: the client's face comes up within the counted reads of
/// either. Turned red by a face coming up that builds its far end's identity or the session's
/// locators for gossip, or by a table that holds a client's face.
#[test]
fn a_peer_that_gossips_takes_a_clients_face_with_nothing_allocated_for_gossip() {
    each_seed(|seed| {
        let without = a_face_counted(seed, WhatAmI::Client, None);
        let with = a_face_counted(seed, WhatAmI::Client, shipped());
        assert_eq!(
            with, without,
            "a client's face coming up on a peer that gossips takes nothing of the heap for \
             gossip ({with} allocations with gossip, {without} without)"
        );
    });
}

/// A peer that gossips, in a build that holds what its peers add to the rows it fixed
/// (`crate::PeerGrowth`), takes a peer's face with no more of the heap than a peer that gossips
/// with nobody: the face, the node at its far end and the list the face is told are held in the
/// memory the session's open reserved. CONTROL: the peer's face comes up within the counted
/// reads of either. Turned red by a face coming up whose identity, whose row among the gossip's
/// faces, whose node, or whose list is taken of the allocator.
#[cfg(not(feature = "grow-with-peers"))]
#[test]
fn a_peer_that_gossips_takes_a_peers_face_with_nothing_allocated_for_gossip() {
    each_seed(|seed| {
        let without = a_face_counted(seed, WhatAmI::Peer, None);
        let with = a_face_counted(seed, WhatAmI::Peer, shipped());
        assert_eq!(
            with, without,
            "a peer's face coming up on a peer that gossips takes nothing of the heap for \
             gossip ({with} allocations with gossip, {without} without)"
        );
    });
}

/// What the reads of a peer allocate from where it holds its face to a hub alone to where it
/// holds one to a second peer of the hub too, in a world of `seed`. Under `gossip` the hub's
/// list names the second peer and the session dials it; with none the test dials it, as a
/// program that attaches a face does (`Session::attach_face`, which takes nothing of the
/// heap), so the two differ by what gossip itself takes: the lists the session hears and sends,
/// the nodes and locators it keeps of them, and the dial it is named. The hub and the second
/// peer are the world's, handed to it, their work left out of the count; the second peer dials
/// nobody it is told of, so the face between the two is the counted session's dial alone.
#[cfg(not(feature = "grow-with-peers"))]
fn an_introduction_counted(seed: u64, gossip: Option<GossipPolicy>) -> u64 {
    let sim = Sim::new(seed);
    let (hub, hub_at) = peer(&sim, 2, 0xa1, None, shipped());
    let at = host(3);
    let told = sim.open_ip_on(
        at,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xb2),
                gossip,
                ..config
            })
            .dial(vec![hub_at.clone()])
            .listen(vec![format!("tcp/{at}:0")]),
    );
    let mut nobody = GossipPolicy::shipped(WhatAmI::Peer);
    nobody.autoconnect = WhatAmIMatcher::empty();
    let (other, other_at) = peer(&sim, 4, 0xc3, Some(&hub_at), Some(nobody));
    sim.turns_until("the hub to hold both", || {
        hub.faces_up() == 2 && other.faces_up() == 1
    });
    assert_eq!(
        told.faces_up(),
        1,
        "CONTROL: the session holds its face to the hub alone"
    );
    counted(|| {
        if gossip.is_none() {
            told.attach_face(&other_at)
                .expect("CONTROL: the session dials the second peer");
        }
        sim.reads_until(&told, "the face to the second peer", || {
            told.faces_up() == 2
        });
    })
}

/// A peer that gossips, in a build that holds what its peers add to the rows it fixed, is told
/// of a node by the hub it dialled and dials it with no more of the heap than a peer that
/// gossips with nobody and dials the node itself: what it hears, keeps and sends for gossip lies
/// in the memory its open reserved. CONTROL: the face to the second peer comes up within the
/// counted reads of either. Turned red by a list heard in an owned copy, a node or a locator
/// kept on the allocator, a list built there, or a dial named in a text of the heap.
#[cfg(not(feature = "grow-with-peers"))]
#[test]
fn a_peer_told_of_a_node_dials_it_with_nothing_allocated_for_gossip() {
    each_seed(|seed| {
        let without = an_introduction_counted(seed, None);
        let with = an_introduction_counted(seed, shipped());
        assert_eq!(
            with, without,
            "a peer told of a node and dialling it takes nothing of the heap for gossip \
             ({with} allocations with gossip, {without} without)"
        );
    });
}
