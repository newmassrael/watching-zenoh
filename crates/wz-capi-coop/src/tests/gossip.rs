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
use std::sync::Arc;

use wz_capi_port::{SubscriberSink, WireKey};
use wz_codecs::whatami::WhatAmIMatcher;
use wz_host_sync::Mutex;
use wz_router_core::gossip::{GossipPolicy, SCOUTING_DELAY_MS};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::redial_heap::counted;
use super::sim::{each_seed, HandedSession, IpEngine, Sim};
use super::{client_config, config_zid};
use crate::{CoopConfig, DialSet, GossipAsk, InitialFinal};

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// The policy a peer gossips under where its configuration states none of the keys, its open
/// waiting upstream's `scouting/delay` for the nodes the gossip names.
fn shipped() -> Option<GossipAsk> {
    Some(GossipAsk::of(GossipPolicy::shipped(WhatAmI::Peer)))
}

/// [`shipped`], whose open waits for no node it is told of: what a test asserts of a dial after the
/// open asks, as an open under the shipped window returns with the node reached.
fn shipped_with_no_window() -> Option<GossipAsk> {
    shipped().map(|ask| GossipAsk {
        start_window_ms: 0,
        ..ask
    })
}

/// A peer that gossips and dials no node it is told of (an autoconnect that names no role).
fn dialling_nobody() -> Option<GossipAsk> {
    let mut nobody = GossipPolicy::shipped(WhatAmI::Peer);
    nobody.autoconnect = WhatAmIMatcher::empty();
    Some(GossipAsk::of(nobody))
}

/// A peer of the world on the host `10.0.0.{last}`, the node `id`, listening on a port the
/// world's stack picks there, dialling `dial` where it names an endpoint and gossiping under
/// `gossip`: handed to the world, with the endpoint it is bound to.
fn peer(
    sim: &Sim,
    last: u8,
    id: u8,
    dial: Option<&str>,
    gossip: Option<GossipAsk>,
) -> (HandedSession, String) {
    peer_under(sim, last, id, dial, gossip, |tx_queue| tx_queue)
}

/// [`peer`], its links' queues what `queues` makes of the build's.
fn peer_under(
    sim: &Sim,
    last: u8,
    id: u8,
    dial: Option<&str>,
    gossip: Option<GossipAsk>,
    queues: impl FnOnce(TxQueueConf) -> TxQueueConf,
) -> (HandedSession, String) {
    let (session, mut bound) = peer_with(sim, last, id, 1, dial, gossip, queues);
    (session, bound.pop().expect("one port is bound"))
}

/// [`peer`] listening on `ports` ports, with the endpoint of each.
fn peer_on(
    sim: &Sim,
    last: u8,
    id: u8,
    ports: usize,
    dial: Option<&str>,
    gossip: Option<GossipAsk>,
) -> (HandedSession, Vec<String>) {
    peer_with(sim, last, id, ports, dial, gossip, |tx_queue| tx_queue)
}

/// The one body of [`peer`] and its forms: `ports` ports, and the queues `queues` makes of the
/// build's.
fn peer_with(
    sim: &Sim,
    last: u8,
    id: u8,
    ports: usize,
    dial: Option<&str>,
    gossip: Option<GossipAsk>,
    queues: impl FnOnce(TxQueueConf) -> TxQueueConf,
) -> (HandedSession, Vec<String>) {
    let at = host(last);
    let engine = sim.open_ip_on(
        at,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                gossip,
                tx_queue: queues(config.tx_queue),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(id),
                ..asks
            })
            .dial(
                dial.map(|endpoint| vec![endpoint.to_owned()])
                    .unwrap_or_default(),
            )
            .listen(vec![format!("tcp/{at}:0"); ports]),
    );
    let bound = crate::tests::listened(&engine);
    (sim.hand(engine), bound)
}

/// A hub that gossips and two peers, B and C, that each dial it alone and gossip under `b` and
/// `c`, once each holds its face to the hub.
fn hub_and_two(
    sim: &Sim,
    b: Option<GossipAsk>,
    c: Option<GossipAsk>,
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
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// `from` puts `text` on `demo/gossip/x`, remote only.
fn put(from: &IpEngine, text: &[u8]) {
    put_as(from, text, &PublishOptions::put());
}

/// [`put`] under `options`.
fn put_as(from: &IpEngine, text: &[u8], options: &PublishOptions) {
    from.publish_on_wire_all(
        "demo/gossip/x",
        &WireKey::literal(),
        text,
        &options.clone().with_locality(Locality::Remote),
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
            heard.lock().as_slice(),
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
    for (b_gossips, c_gossips, case) in [
        (None, shipped(), "B does not gossip"),
        (
            dialling_nobody(),
            dialling_nobody(),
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
                heard.lock().is_empty(),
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
                        gossip: shipped(),
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xc3),
                        dial_set: DialSet::Every,
                        ..asks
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
            heard.lock().as_slice(),
            [b"from-b".to_vec()],
            "seed {seed:#x}: what B puts reaches the session once"
        );
    });
}

/// A peer told of B, which listens on two ports, dials it at the other where the dial it began
/// ends before the node is reached: here the network cuts the first in its handshake. Where that
/// one is cut too, B named no other, and it is not dialled again until gossip names it anew, as
/// upstream goes through a node's locators once (`zenoh/src/net/runtime/orchestrator.rs` @
/// `for locator in locators {`). The session listens on nothing, so B dials it nowhere. Turned red
/// by a gossip that forgets the node with the dial that ended, or that dials it at every locator
/// again.
#[test]
fn a_node_told_of_is_dialled_at_its_next_locator_once_where_a_dial_ends() {
    each_locator_of_a_node_told_of_is_dialled_once(|config| config);
}

/// An open waits for the list its hub tells it, dials the node the list names and returns once the
/// node is reached, no time passing: upstream's open adds each node it connects to, and each such a
/// one names, to the conditions it waits for within `scouting/delay`
/// (`zenoh/src/net/protocol/gossip.rs` @
/// `runtime.start_conditions().add_peer_connector_zid(zid);`). An open that states no window waits for
/// no list, and the reads after it dial the node. Turned red by an open that returns before its hub
/// told it, which dialled nobody (`Session::besides_wait_us`), or by one that reads behind the answer
/// with no window stated.
#[test]
fn an_open_returns_with_the_node_its_hub_names_reached_within_its_window() {
    for (gossip, faces, dialled) in [(shipped(), 2, 1), (shipped_with_no_window(), 1, 0)] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_hub, hub_at) = peer(&sim, 2, 0xa1, None, shipped());
            let (b, b_at) = peer(&sim, 3, 0xb2, Some(&hub_at), shipped());
            let b_at: SocketAddr = b_at
                .strip_prefix("tcp/")
                .and_then(|at| at.parse().ok())
                .expect("a tcp address");
            sim.turns_until("B to hold the hub", || b.faces_up() == 1);
            let asked = sim.clock().now_us();
            let session = sim.hand(
                sim.open_ip_on(
                    host(4),
                    client_config()
                        .with(|config| CoopConfig {
                            whatami: WhatAmI::Peer,
                            gossip,
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xc3),
                            ..asks
                        })
                        .dial(vec![hub_at]),
                ),
            );
            assert_eq!(
                (session.faces_up(), sim.dialled(host(4), b_at).made),
                (faces, dialled),
                "the faces the open returned with, and how often it dialled B"
            );
            assert_eq!(sim.clock().now_us(), asked, "no time was waited for");
            sim.turns_until("the session to hold B", || session.faces_up() == 2);
            assert_eq!(sim.dialled(host(4), b_at).made, 1, "B dialled once");
        });
    }
}

/// What [`a_node_told_of_is_dialled_at_its_next_locator_once_where_a_dial_ends`] says of a session,
/// for one whose configuration `stated` states more of. Its open waits for no node it is told of, so
/// the dials it cuts are made after the open.
pub(super) fn each_locator_of_a_node_told_of_is_dialled_once(
    stated: impl Fn(CoopConfig) -> CoopConfig,
) {
    for cuts in [1, 2] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_hub, hub_at) = peer(&sim, 2, 0xa1, None, shipped());
            let (b, b_at) = peer_on(&sim, 3, 0xb2, 2, Some(&hub_at), shipped());
            let b_at: Vec<SocketAddr> = b_at
                .iter()
                .map(|at| at.strip_prefix("tcp/").expect("a tcp endpoint"))
                .map(|at| at.parse().expect("an address"))
                .collect();
            sim.turns_until("B to hold the hub", || b.faces_up() == 1);
            let session = sim.hand(
                sim.open_ip_on(
                    host(4),
                    client_config()
                        .with(|config| {
                            stated(CoopConfig {
                                whatami: WhatAmI::Peer,
                                gossip: shipped_with_no_window(),
                                ..config
                            })
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xc3),
                            ..asks
                        })
                        .dial(vec![hub_at]),
                ),
            );
            let made = || -> Vec<usize> {
                b_at.iter()
                    .map(|at| sim.dialled(host(4), *at).made)
                    .collect()
            };
            let mut cut = Vec::new();
            for dials in 1..=cuts {
                sim.turns_until("the session to dial B", || {
                    made().iter().sum::<usize>() == dials
                });
                assert_eq!(session.faces_up(), 1, "CONTROL: B is not reached yet");
                let at = b_at
                    .iter()
                    .find(|at| !cut.contains(*at) && sim.dialled(host(4), **at).made == 1)
                    .expect("dialled at a locator of its own");
                sim.end_stream_at(sim.dialled_from(host(4), *at).expect("the stream dialled"));
                cut.push(*at);
            }
            if cuts == 1 {
                sim.turns_until("the session to hold B", || {
                    session.faces_up() == 2 && b.faces_up() == 2
                });
            }
            sim.turns_to_rest();
            assert_eq!(made(), [1, 1], "each locator of B's once");
            assert_eq!(session.faces_up(), 3 - cuts, "the hub, and B where reached");
        });
    }
}

/// What the reads of a listening peer that gossips under `gossip` allocate while the face of a
/// node that announces itself as `whatami` comes up on it, in a world of `seed`. The listener is
/// read on the test's thread, each of its reads counted; the node dialling it is a stand-in of the
/// world, whose work is left out of the count.
fn a_face_counted(seed: u64, whatami: WhatAmI, gossip: Option<GossipAsk>) -> u64 {
    let sim = Sim::new(seed);
    let at = host(2);
    let listener = sim.open_ip_on(
        at,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                gossip,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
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
fn an_introduction_counted(seed: u64, gossip: Option<GossipAsk>) -> u64 {
    let sim = Sim::new(seed);
    let (hub, hub_at) = peer(&sim, 2, 0xa1, None, shipped());
    let at = host(3);
    let told = sim.open_ip_on(
        at,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                gossip,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xb2),
                ..asks
            })
            .dial(vec![hub_at.clone()])
            .listen(vec![format!("tcp/{at}:0")]),
    );
    let (other, other_at) = peer(&sim, 4, 0xc3, Some(&hub_at), dialling_nobody());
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

/// How long a session's dial of one endpoint may take, in the tests below: long beside the
/// window its open waits for the nodes its gossip names ([`SCOUTING_DELAY_MS`]).
const DIAL_MS: u64 = 5_000;

/// The hub, B and X, peers that gossip, B and X dialling the hub alone and listening, once B and
/// X hold a face to each other: the hub was told where each listens, and tells a node that comes
/// up on it. With the endpoint each is bound to.
fn hub_b_and_x(sim: &Sim) -> [(HandedSession, String); 3] {
    let (hub, hub_at) = peer(sim, 2, 0xa1, None, shipped());
    let (b, b_at) = peer(sim, 3, 0xb2, Some(&hub_at), shipped());
    let (x, x_at) = peer(sim, 5, 0xd4, Some(&hub_at), shipped());
    sim.turns_until("B and X to hold a face to each other", || {
        b.faces_up() == 2 && x.faces_up() == 2
    });
    [(hub, hub_at), (b, b_at), (x, x_at)]
}

/// The session that gossips under `gossip` and dials the hub and B, each a peer of its own,
/// opened on the world whose waits at rest spend its clock: handed to the world once open, with
/// how long its open took on the world's clock, in milliseconds.
fn opened_beside(
    sim: &Sim,
    hub_at: &str,
    b_at: &str,
    gossip: Option<GossipAsk>,
) -> (HandedSession, u64) {
    sim.spend_idle_waits();
    let since = sim.clock().now_us();
    let engine = sim.open_ip_on(
        host(4),
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                gossip,
                open_timeout_ms: DIAL_MS,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc3),
                dial_set: DialSet::Every,
                ..asks
            })
            .dial(vec![hub_at.to_owned(), b_at.to_owned()]),
    );
    let took_ms = (sim.clock().now_us() - since) / 1_000;
    (sim.hand(engine), took_ms)
}

/// A peer told by the hub of X, a node that reads nothing more, waits for its face to X no
/// longer than `scouting/delay` and returns with the face still in its handshake, as zenoh's
/// open waits for a node its gossip names no longer than that
/// (`zenoh/src/net/runtime/orchestrator.rs` @
/// `&& tokio::time::timeout(delay, self.state.start_conditions.notified())`). The session's own
/// endpoints, the hub and B, are up when it returns. CONTROL: it did wait for X, the window
/// spent. Turned red by an open that counts the face to a node its gossip named among the faces
/// it waits for to their end (`AddedFaces::besides_pending`): it then returns at that face's
/// dial deadline.
#[test]
fn an_open_waits_for_a_node_its_gossip_names_no_longer_than_its_scouting_delay() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let [(_hub, hub_at), (_b, b_at), (mut x, _)] = hub_b_and_x(&sim);
        x.stand_still();
        let (session, took_ms) = opened_beside(&sim, &hub_at, &b_at, shipped());
        assert_eq!(
            session.faces_up(),
            2,
            "seed {seed:#x}: the open returns with the hub and B up, X not"
        );
        assert!(
            took_ms >= SCOUTING_DELAY_MS,
            "seed {seed:#x}: CONTROL: the open waited for X ({took_ms} ms)"
        );
        assert!(
            took_ms < 2 * SCOUTING_DELAY_MS,
            "seed {seed:#x}: the open waited {took_ms} ms for a node its gossip named, past its \
             {SCOUTING_DELAY_MS} ms scouting delay"
        );
    });
}

/// A node the hub tells the peer of that answers within `scouting/delay` is up when the open
/// returns, as zenoh's open returns once the nodes its gossip named are connected, the delay
/// unspent. The session's second endpoint is refused at once, so nothing but the faces its
/// gossip dials, to B and X, holds the open past it. Turned red by an open that does not wait for the faces it dials to the nodes its
/// gossip names (`AddedFaces::told_pending`), which returns with X still in its handshake.
#[test]
fn a_node_its_gossip_names_that_answers_within_the_delay_is_up_when_the_open_returns() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let [(_hub, hub_at), (_b, _), (_x, _)] = hub_b_and_x(&sim);
        let refused = format!("tcp/{}:7447", host(9));
        let (session, took_ms) = opened_beside(&sim, &hub_at, &refused, shipped());
        assert_eq!(
            session.faces_up(),
            3,
            "seed {seed:#x}: the hub, and B and X its gossip named, are up when the open returns"
        );
        assert!(
            took_ms < SCOUTING_DELAY_MS,
            "seed {seed:#x}: the open spent its scouting delay ({took_ms} ms) on a node that answered"
        );
    });
}

/// An open whose hub tells it no list waits for one no longer than `scouting/delay`, and not that
/// long for a hub that ends its declarations, which has nothing more to tell a node that came up; a
/// session that does not gossip waits for neither. Turned red by an open that waits for the hub's
/// list past its window or takes no other word of it (`AddedFaces::connectors_told`).
#[test]
fn an_open_waits_for_a_hub_that_tells_no_list_no_longer_than_its_scouting_delay() {
    for (gossip, ends, waits) in [
        (shipped(), InitialFinal::NO_LINK, true),
        (shipped(), InitialFinal::EVERY_PEER_LINK, false),
        (None, InitialFinal::NO_LINK, false),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let hub = sim.open_ip_on(
                host(2),
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        initial_final: ends,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xa1),
                        ..asks
                    })
                    .listen(vec![format!("tcp/{}:0", host(2))]),
            );
            let hub_at = crate::tests::listened(&hub)
                .pop()
                .expect("one port is bound");
            let _hub = sim.hand(hub);
            sim.spend_idle_waits();
            let since = sim.clock().now_us();
            let session = sim.open_ip_on(
                host(4),
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        gossip,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xc3),
                        ..asks
                    })
                    .dial(vec![hub_at]),
            );
            let took_ms = (sim.clock().now_us() - since) / 1_000;
            let case = format!("seed {seed:#x}, gossips {}, {ends:?}", gossip.is_some());
            assert_eq!(session.faces_up(), 1, "{case}");
            assert_eq!(took_ms >= SCOUTING_DELAY_MS, waits, "{case}: {took_ms} ms");
            assert!(took_ms < 2 * SCOUTING_DELAY_MS, "{case}: {took_ms} ms");
        });
    }
}

/// The open waits for each endpoint of its own to its dial's end whether or not the session
/// gossips: B, one of the endpoints it dials, reads nothing more, and the open returns past twice
/// the gossip's window with B not up, as zenoh-pico's open adds each of its peers before it
/// returns. The form without gossip is the zenoh-pico preset's. Turned red by the gossip's window
/// bounding the wait for the open's own endpoints.
#[test]
fn an_open_waits_for_its_own_endpoints_past_the_gossips_window() {
    for (gossip, case) in [(None, "without gossip"), (shipped(), "with gossip")] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let [(_hub, hub_at), (mut b, b_at), (_x, _)] = hub_b_and_x(&sim);
            b.stand_still();
            let (session, took_ms) = opened_beside(&sim, &hub_at, &b_at, gossip);
            assert!(
                took_ms > 2 * SCOUTING_DELAY_MS,
                "{case}, seed {seed:#x}: the open returned after {took_ms} ms, before B's dial ended"
            );
            assert!(
                session.faces_up() >= 1,
                "{case}, seed {seed:#x}: CONTROL: the hub is up"
            );
        });
    }
}

/// Three peers whose gossip crosses more than one link, each told of every node, none dialling a
/// node it is told of: M, and A up beside it with a subscriber on `demo/gossip/**`, the world at
/// rest; the endpoint M is bound to and where the stream A dialled is bound on A's host.
#[cfg(not(wz_told_at_once))]
struct Told {
    m: HandedSession,
    _a: HandedSession,
    heard: Arc<Mutex<Vec<Vec<u8>>>>,
    m_at: String,
    a_end: SocketAddr,
}

fn told_of_every_node() -> Option<GossipAsk> {
    let mut policy = GossipPolicy::shipped(WhatAmI::Peer);
    policy.multihop = true;
    policy.autoconnect = WhatAmIMatcher::empty();
    Some(GossipAsk::of(policy))
}

/// `tx_queue` with room for one message in each queue and none joined to another's, so that a link
/// is full after a few puts in every build, one whose links keep a queue of batches for each
/// priority too.
#[cfg(not(wz_told_at_once))]
fn one_message(tx_queue: TxQueueConf) -> TxQueueConf {
    TxQueueConf {
        sizes: [1; wz_session_core::qos::Priority::NUM],
        batching: false,
        ..tx_queue
    }
}

/// The most blocking puts made before one waits for room: the stream or the link takes the first,
/// and the ones after it ask for what is left.
#[cfg(all(any(wz_send_waits, wz_plans, feature = "router"), not(wz_told_at_once)))]
const FILL_AT_MOST: usize = 4;

#[cfg(not(wz_told_at_once))]
impl Told {
    fn new(sim: &Sim) -> Self {
        let (m, m_at) = peer_under(sim, 2, 0xa1, None, told_of_every_node(), one_message);
        let (a, _) = peer(sim, 3, 0xb2, Some(&m_at), told_of_every_node());
        sim.turns_until("M to hold A", || m.faces_up() == 1 && a.faces_up() == 1);
        let heard = hearing(&a);
        sim.turns_to_rest();
        let at = m_at.strip_prefix("tcp/").expect("a tcp endpoint");
        let a_end = sim
            .dialled_from(host(3), at.parse().expect("an address"))
            .expect("the stream A dialled");
        // What M writes from here on: A's stream was made first, so it is read first.
        sim.record_writes_from(host(2));
        Self {
            m,
            _a: a,
            heard,
            m_at,
            a_end,
        }
    }

    /// A takes no byte from here on, and M's link to it has no room for what comes after: M makes
    /// blocking puts of `staged` until one waits for room, which the link gives it for that one
    /// write. A link with room left would take a list in its order, with nothing held. How many
    /// puts it made, each of which A hears once it takes bytes again.
    #[cfg(any(wz_send_waits, wz_plans, feature = "router"))]
    fn fill(&self, sim: &Sim) -> usize {
        use wz_session_core::qos::CongestionControl;
        sim.withhold_room(self.a_end);
        let waited = std::rc::Rc::new(std::cell::Cell::new(false));
        sim.beside_withheld_room({
            let (waited, a_end) = (waited.clone(), self.a_end);
            move || {
                waited.set(true);
                super::sim::room_for_one_write(a_end);
            }
        });
        let blocking = PublishOptions::put().with_congestion_control(CongestionControl::Block);
        (1..=FILL_AT_MOST)
            .find(|_| {
                put_as(&self.m, b"staged", &blocking);
                waited.get()
            })
            .expect("CONTROL: a put waited for room")
    }

    /// C, a third peer, begins its dial to M.
    fn joined(&self, sim: &Sim) -> HandedSession {
        peer(sim, 4, C_ZID, Some(&self.m_at), told_of_every_node()).0
    }
}

/// The byte C's zid is four of.
const C_ZID: u8 = 0xc3;

/// The zid byte of A, the face M holds before C's.
#[cfg(all(feature = "threads", feature = "model", not(wz_told_at_once)))]
const A_ZID: u8 = 0xb2;

/// Where `bytes` first stand in `written`.
fn first_of(written: &[u8], bytes: &[u8]) -> Option<usize> {
    written.windows(bytes.len()).position(|at| at == bytes)
}

/// A face whose peer takes nothing holds back no other face's open, and is told of the new node
/// before anything sent to it once its peer takes bytes again: C comes up on M with the clock
/// standing still while A takes no byte, so nothing waited for A, and M's first put after A reads
/// again, made before M's own turn, stands behind the list that names C. Turned red by a new face
/// held until every list was sent (the clock does not move, so the turns run out), by a list
/// dropped for want of room, or by a put written to a face that is owed one.
#[cfg(not(wz_told_at_once))]
#[test]
fn a_face_that_takes_nothing_holds_back_no_other_and_hears_the_list_first() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let told = Told::new(&sim);
        sim.withhold_room(told.a_end);
        let c = told.joined(&sim);
        sim.turns_until("C to come up while A takes nothing", || {
            told.m.faces_up() == 2 && c.faces_up() == 1
        });
        assert_eq!(
            sim.recorded_writes().len(),
            1,
            "seed {seed:#x}: CONTROL: M wrote to C alone"
        );
        super::sim::room_again(told.a_end);
        put(&told.m, b"after-room");
        sim.turns_until("A to hear the put", || !told.heard.lock().is_empty());
        let written = sim.recorded_writes();
        assert_eq!(written.len(), 2, "seed {seed:#x}: A's stream and C's");
        let list = first_of(&written[0], &[C_ZID; 4]).expect("A is told of C");
        let data = first_of(&written[0], b"after-room").expect("A is sent the put");
        assert!(
            list < data,
            "seed {seed:#x}: the put at byte {data} overtook the list at {list}"
        );
        sim.turns_to_rest();
        assert_eq!(
            told.heard.lock().as_slice(),
            [b"after-room".to_vec()],
            "seed {seed:#x}: once"
        );
    });
}

/// A new face hears the list before what the session tells it, its declarations first of all: M
/// holds A and a subscriber when C comes up, and M's stream to C names A before the subscriber's
/// key. Turned red by a look that leaves the list for the session's next turn, past the replay it
/// makes itself (`Session::carry_lists`), or by a replay written ahead of the list
/// (`Replays::tell_owed`).
#[test]
fn a_new_face_hears_the_list_before_the_sessions_declarations() {
    const A_ZID: u8 = 0xb2;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (m, m_at) = peer(&sim, 2, 0xa1, None, told_of_every_node());
        hearing(&m);
        let (_a, _) = peer(&sim, 3, A_ZID, Some(&m_at), told_of_every_node());
        sim.turns_until("M to hold A", || m.faces_up() == 1);
        sim.turns_to_rest();
        sim.record_writes_from(host(2));
        let (_c, _) = peer(&sim, 4, C_ZID, Some(&m_at), told_of_every_node());
        sim.turns_until("M to hold C", || m.faces_up() == 2);
        sim.turns_to_rest();
        let written = sim.recorded_writes();
        // A's stream was made first, so C's is the last.
        let to_c = written.last().expect("M wrote to C");
        let list = first_of(to_c, &[A_ZID; 4]).expect("C is told of A");
        let declared = first_of(to_c, b"demo/gossip/**").expect("C is told of the subscriber");
        assert!(
            list < declared,
            "seed {seed:#x}: the subscriber at byte {declared} overtook the list at {list}"
        );
    });
}

/// A put that waits for the room of a face owed a list writes the list once the link has room and
/// goes behind it, in the wait and not once the wait is spent: A takes no byte until M's put, which
/// blocks, waits for it. M is turned no more by then, so no read of its own writes the list. Turned
/// red by a list passed over for the send that waits behind it (`Session::write_told_of`), or by a
/// wait whose passes ask for the room alone (`Session::passes_until_room`).
#[cfg(all(wz_send_waits, not(wz_told_at_once)))]
#[test]
fn a_put_that_waits_for_room_goes_behind_the_list_it_writes() {
    use wz_session_core::qos::CongestionControl;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut told = Told::new(&sim);
        let staged = told.fill(&sim);
        let _c = told.joined(&sim);
        sim.turns_until("M to hold C", || told.m.faces_up() == 2);
        told.m.stand_still();
        let given_ms = Arc::new(Mutex::new(None));
        sim.beside_withheld_room({
            let (a_end, given_ms, clock) = (told.a_end, Arc::clone(&given_ms), sim.clock());
            move || {
                super::sim::room_again(a_end);
                *given_ms.lock() = Some(clock.now_us() / 1000);
            }
        });
        let blocking = PublishOptions::put().with_congestion_control(CongestionControl::Block);
        put_as(&told.m, b"waited", &blocking);
        let ended_ms = sim.clock().now_us() / 1000;
        let given_ms = given_ms.lock().take();
        let given_ms = given_ms.expect("CONTROL: the put waited for room");
        assert!(
            ended_ms - given_ms < 100,
            "seed {seed:#x}: the put went {} ms after its link had room",
            ended_ms - given_ms
        );
        let written = sim.recorded_writes();
        let list = first_of(&written[0], &[C_ZID; 4]).expect("A is told of C");
        let data = first_of(&written[0], b"waited").expect("A is sent the put");
        assert!(
            list < data,
            "seed {seed:#x}: the put at byte {data} overtook the list at {list}"
        );
        sim.turns_to_rest();
        let mut each = vec![b"staged".to_vec(); staged];
        each.push(b"waited".to_vec());
        assert_eq!(*told.heard.lock(), each, "seed {seed:#x}: each once");
    });
}

/// A list whose link had no room for it holds back the link's other sends from the moment its write
/// lets go of the face's place: a put that a put before it prepared takes that place and nothing of
/// the session, so it may come there before the faces are noted again. Once the link has room the
/// list goes, and nothing is held. Turned red by sends let go for the list and not held again where
/// the link had no room for it (`replay::Reach::send_ahead`).
#[cfg(all(wz_plans, not(wz_told_at_once)))]
#[test]
fn a_list_refused_for_room_holds_its_link_as_its_write_ends() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let told = Told::new(&sim);
        told.fill(&sim);
        let _c = told.joined(&sim);
        sim.turns_until("M to hold C", || told.m.faces_up() == 2);
        assert_eq!(
            told.m.held_behind_a_write_of_all_owed(),
            Some(1),
            "seed {seed:#x}: A's link alone"
        );
        super::sim::room_again(told.a_end);
        assert_eq!(
            told.m.held_behind_a_write_of_all_owed(),
            Some(0),
            "seed {seed:#x}: the list went"
        );
        let written = sim.recorded_writes();
        assert!(
            first_of(&written[0], &[C_ZID; 4]).is_some(),
            "seed {seed:#x}: A is told of C"
        );
    });
}

/// A write that ends at a list its link had no room for is counted as a reach of its face, as a
/// declaration the link took is not: M declares while A, which takes no byte, is owed the list that
/// names C. The CONTROL is what A hears once it reads again, the list and then the declaration.
/// Turned red by a write that leaves at the list and counts nothing (`Replays::tell_owed`).
#[cfg(all(any(wz_send_waits, wz_plans, feature = "router"), not(wz_told_at_once)))]
#[test]
fn a_write_that_leaves_a_list_owed_is_counted_and_one_the_link_took_is_not() {
    /// [`hearing`]'s key, which M declares and A did before it.
    const DECLARED: &[u8] = b"demo/gossip/**";
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let told = Told::new(&sim);
        let moves = told.m.link_moves();
        put(&told.m, b"taken");
        let _heard = hearing(&told.m);
        assert_eq!(
            told.m.link_moves(),
            moves,
            "seed {seed:#x}: the link took it"
        );
        sim.turns_to_rest();
        told.fill(&sim);
        let _c = told.joined(&sim);
        sim.turns_until("M to hold C", || told.m.faces_up() == 2);
        let before = sim.recorded_writes()[0].len();
        let moves = told.m.link_moves();
        let _heard = hearing(&told.m);
        assert_ne!(
            told.m.link_moves(),
            moves,
            "seed {seed:#x}: the list is left"
        );
        assert_eq!(
            sim.recorded_writes()[0].len(),
            before,
            "seed {seed:#x}: CONTROL: A was written nothing"
        );
        super::sim::room_again(told.a_end);
        sim.turns_to_rest();
        let written = &sim.recorded_writes()[0][before..];
        let list = first_of(written, &[C_ZID; 4]).expect("A is told of C");
        if let Some(declared) = first_of(written, DECLARED) {
            assert!(
                list < declared,
                "seed {seed:#x}: the subscriber at byte {declared} overtook the list at {list}"
            );
        }
    });
}

/// A list told on a face whose paced replay waits for its next turn takes none of the replay's: with
/// the clock standing still A, told one of M's three subscribers, is told of C and of no other
/// subscriber, and of the next one where its turn is due. Turned red by a list that waits for the
/// replay's turn (`Replays::owing_faces`), or by a write that goes on from the list into a turn that
/// is not due (`Replay::budget`).
#[cfg(not(wz_told_at_once))]
#[test]
fn a_list_told_beside_a_paced_replay_takes_no_turn_of_it() {
    use super::declaration_pace::{snapshots, INTERVAL_MS};
    use super::CatchAll;
    use wz_session_core::policy::{DeclarationSyncFinalInBurst, DeclarationSyncPacing};
    let (policy, limits) = snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::Off);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                gossip: told_of_every_node(),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            });
        let config = config.listen(vec![format!("tcp/{}:0", host(2))]);
        let m = sim.open_handed_under(host(2), config.under(limits), policy);
        for _ in 0..3 {
            hearing(&m);
        }
        let m_at = crate::tests::listened(&m).pop().expect("one port is bound");
        let m_at = m_at.strip_prefix("tcp/").expect("a tcp endpoint");
        let m_at = m_at.parse().expect("an address");
        let peer_of_m = |last, zid| {
            sim.tcp_stand_in_dialling_with(host(last), m_at, zid, WhatAmI::Peer, CatchAll::None)
        };
        let a = peer_of_m(3, 0xb2);
        let told = || a.seen(|seen| seen.subscribers.len());
        sim.turns_until("M to hold A", || m.faces_up() == 1);
        sim.turns_to_rest();
        assert_eq!(told(), 1, "seed {seed:#x}: CONTROL: the replay is paced");
        sim.record_writes_from(host(2));
        let _c = peer_of_m(4, C_ZID);
        sim.turns_until("M to hold C", || m.faces_up() == 2);
        sim.turns_to_rest();
        assert!(
            first_of(&sim.recorded_writes()[0], &[C_ZID; 4]).is_some(),
            "seed {seed:#x}: A is told of C at once"
        );
        assert_eq!(told(), 1, "seed {seed:#x}: and of nothing before its turn");
        sim.advance_ms(INTERVAL_MS);
        sim.turns_to_rest();
        assert_eq!(told(), 2, "seed {seed:#x}: the next in its turn");
    });
}

/// A put M's own reader makes, from a callback of the sample it read, waits for no room and yet
/// goes behind the list A is owed: it writes the list and asks again, since the reader that would
/// write it is the one that waits. Turned red by a send of the reader refused before the list is
/// written (`Session::passes_until_room`): A never hears the answer.
#[cfg(all(wz_send_waits, not(wz_told_at_once)))]
#[test]
fn a_put_the_reader_makes_goes_behind_the_list_it_writes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let told = Told::new(&sim);
        let session = crate::EngineHold::downgrade(told.m.holder());
        let a_end = told.a_end;
        told.m
            .declare_entity_on_wire(
                "demo/gossip/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let m = session.upgrade().expect("the session reading the sample");
                        super::sim::room_again(a_end);
                        put(&m, b"answered");
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.turns_to_rest();
        told.fill(&sim);
        let _c = told.joined(&sim);
        sim.turns_until("M to hold C", || told.m.faces_up() == 2);
        let a_was_told = || {
            let written = sim.recorded_writes();
            let list = first_of(&written[0], &[C_ZID; 4]);
            list.zip(first_of(&written[0], b"answered"))
        };
        assert_eq!(a_was_told(), None, "seed {seed:#x}: CONTROL: A is owed it");
        put(&told._a, b"up");
        sim.turns_until("A to hear the answer", || {
            told.heard.lock().contains(&b"answered".to_vec())
        });
        let (list, data) = a_was_told().expect("A is told of C and sent the answer");
        assert!(
            list < data,
            "seed {seed:#x}: the put at byte {data} overtook the list at {list}"
        );
    });
}

/// A put M's own reader makes that finds A's link held behind a list another thread writes before the
/// reader looks for it goes out behind that list: the link has the room the put was held back from,
/// though no list is left to write. Turned red by a send of the reader refused where it wrote no
/// list itself (`Session::passes_until_room`): A never hears the answer.
#[cfg(all(wz_send_waits, not(wz_told_at_once)))]
#[test]
fn a_put_the_reader_makes_goes_behind_the_list_another_thread_writes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let told = Told::new(&sim);
        let session = crate::EngineHold::downgrade(told.m.holder());
        let a_end = told.a_end;
        told.m
            .declare_entity_on_wire(
                "demo/gossip/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let m = session.upgrade().expect("the session reading the sample");
                        super::sim::room_again(a_end);
                        let writer = session;
                        m.takes.found_no_room.set(Box::new(move || {
                            let m = writer.upgrade().expect("the session reading the sample");
                            put(&m, b"beside");
                        }));
                        put(&m, b"answered");
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.turns_to_rest();
        told.fill(&sim);
        let _c = told.joined(&sim);
        sim.turns_until("M to hold C", || told.m.faces_up() == 2);
        put(&told._a, b"up");
        sim.turns_to_rest();
        let heard = told.heard.lock().clone();
        let at = |text: &[u8]| heard.iter().position(|one| one == text);
        let beside = at(b"beside").expect("CONTROL: the list was written before the answer looked");
        let answered = at(b"answered").expect("A hears the answer");
        assert!(beside < answered, "seed {seed:#x}: {heard:?}");
    });
}

/// A router made while a face is owed a list holds back no send of the router's behind it: the
/// session's gossip speaks no more, so the list it owed A is no one's to write. Turned red by a
/// list left owed as the router is made (`Replays::quiet_replays`), or by a link left held for one
/// (`Session::note_owing` left out there): A never hears the put.
#[cfg(all(feature = "router", not(wz_told_at_once)))]
#[test]
fn a_router_made_while_a_list_is_owed_holds_back_nothing_it_sends() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let told = Told::new(&sim);
        told.fill(&sim);
        let _c = told.joined(&sim);
        sim.turns_until("M to hold C", || told.m.faces_up() == 2);
        assert_eq!(
            first_of(&sim.recorded_writes()[0], &[C_ZID; 4]),
            None,
            "seed {seed:#x}: CONTROL: A is owed the list"
        );
        assert_eq!(told.m.route_faces(), 2, "the router holds both faces");
        super::sim::room_again(told.a_end);
        put(&told.m, b"routed");
        sim.turns_until("A to hear the put the router sent it", || {
            told.heard.lock().contains(&b"routed".to_vec())
        });
    });
}

/// A put on another thread beside the turns that bring C up on M, in every order they meet in.
#[cfg(all(feature = "threads", feature = "model", not(wz_told_at_once)))]
mod searches {
    use super::super::sim::{every_schedule, recorded_beside, StandIn};
    use super::super::CatchAll;
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wz_host_sync::model::scope;
    use wz_host_sync::Parker;

    /// M, and A up beside it, what M writes recorded from here on: A's stream is made first, so it
    /// is read first. With the endpoint M is bound to.
    fn m_and_a(sim: &Sim) -> (HandedSession, StandIn, SocketAddr) {
        let (m, m_at) = peer(sim, 2, 0xa1, None, told_of_every_node());
        let m_at = m_at.strip_prefix("tcp/").expect("a tcp endpoint");
        let m_at = m_at.parse().expect("an address");
        let a = dialling(sim, 3, A_ZID, m_at);
        sim.turns_until("M to hold A", || m.faces_up() == 1);
        sim.turns_to_rest();
        sim.record_writes_from(host(2));
        (m, a, m_at)
    }

    /// A peer that runs no engine, whose steps the search would order too, dialling `to`.
    fn dialling(sim: &Sim, last: u8, zid: u8, to: SocketAddr) -> StandIn {
        sim.tcp_stand_in_dialling_with(host(last), to, zid, WhatAmI::Peer, CatchAll::Held)
    }

    /// Wherever the put reaches C, which it does only once M holds C's face up, A was told of C
    /// before it: on A's own link, and before any byte of the put went to C, whose node may pass it
    /// on to A at once. The put sleeps until C answered M's first message, the last M waits for, so the
    /// schedules searched are those in which M takes C's face up and tells A. The CONTROL is that
    /// among the schedules the put reached C and that it missed it.
    /// Turned red by a face up before the lists its coming up makes are its neighbours' debts
    /// (`Session::gossip_owes_faces` left to a later hold of the session), and by a look that tells
    /// C all it is owed and leaves A's list to A's next turn (`Session::tell_older_lists`).
    #[test]
    fn a_put_that_meets_a_new_face_stands_behind_the_list_that_names_it() {
        let seen: Arc<[AtomicUsize; 2]> = Arc::default();
        let counted = Arc::clone(&seen);
        every_schedule(move |sim| {
            let (m, _a, m_at) = m_and_a(sim);
            let m: &IpEngine = &m;
            let answered = Arc::new(Parker::new());
            let mut since_m_spoke = 0;
            sim.beside_stream_writes({
                let answered = Arc::clone(&answered);
                move || {
                    if !recorded_beside().is_empty() {
                        since_m_spoke += 1;
                    }
                    if since_m_spoke == 2 {
                        answered.unpark();
                    }
                }
            });
            let _c = scope(|threads| {
                let putting = threads.spawn(move || {
                    answered.park();
                    put(m, b"beside");
                });
                let c = dialling(sim, 4, C_ZID, m_at);
                sim.turns_until("M to hold C beside the put", || m.faces_up() == 2);
                putting.join();
                c
            });
            sim.turns_to_rest();
            let written = sim.recorded_writes();
            let reached_c = first_of(&written[1], b"beside").is_some();
            counted[usize::from(reached_c)].fetch_add(1, Ordering::Relaxed);
            let list = first_of(&written[0], &[C_ZID; 4]).expect("A is told of C");
            let data = first_of(&written[0], b"beside").expect("A is sent the put");
            assert!(
                !reached_c || list < data,
                "the put at byte {data} overtook the list at {list}"
            );
            let writes = sim.recorded_in_order();
            let wrote = |stream: usize, bytes: &[u8]| {
                writes
                    .iter()
                    .position(|(to, written)| *to == stream && first_of(written, bytes).is_some())
            };
            let (told_a, sent_c) = (wrote(0, &[C_ZID; 4]), wrote(1, b"beside"));
            assert_told_oldest_first(&writes);
            assert!(
                sent_c.is_none_or(|sent| told_a.is_some_and(|told| told < sent)),
                "the put went to C by write {sent_c:?}, A was told of C by write {told_a:?}"
            );
        });
        for (at, reached) in ["missed C", "reached C"].iter().enumerate() {
            assert!(
                seen[at].load(Ordering::Relaxed) > 0,
                "CONTROL: a schedule's put {reached}"
            );
        }
    }

    /// Of M's writes, A's list goes before C's own, which opens C's face to every send: a send of
    /// any thread that finds C open finds A told of C.
    fn assert_told_oldest_first(writes: &[(usize, Vec<u8>)]) {
        let told = |stream: usize, of: u8| {
            writes
                .iter()
                .position(|(to, bytes)| *to == stream && first_of(bytes, &[of; 4]).is_some())
        };
        let a = told(0, C_ZID).expect("A is told of C");
        let c = told(1, A_ZID).expect("C is told of A");
        assert!(a < c, "C's list was write {c}, A's was write {a}");
    }

    /// A declaration writes the faces what they are owed before its own message, their lists too,
    /// and wherever it meets C's face C is told no list before A is. The CONTROL is that a schedule
    /// decided the declaration with C's face up and its list still owed. Turned red by a plan's
    /// decision that writes the list of a face whose place is free while another send holds an
    /// older face's (`Session::write_told_decided`).
    #[cfg(wz_plans)]
    #[test]
    fn a_declaration_that_meets_a_new_face_tells_no_list_before_the_older_faces() {
        let met = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&met);
        every_schedule(move |sim| {
            let (m, _a, m_at) = m_and_a(sim);
            let m: &IpEngine = &m;
            let answered = Arc::new(Parker::new());
            let mut since_m_spoke = 0;
            sim.beside_stream_writes({
                let answered = Arc::clone(&answered);
                move || {
                    if !recorded_beside().is_empty() {
                        since_m_spoke += 1;
                    }
                    if since_m_spoke == 2 {
                        answered.unpark();
                    }
                }
            });
            let counted = &counted;
            let (_c, _heard) = scope(|threads| {
                let declaring = threads.spawn(move || {
                    answered.park();
                    if m.lists_owed() == 2 {
                        counted.fetch_add(1, Ordering::Relaxed);
                    }
                    hearing(m)
                });
                let c = dialling(sim, 4, C_ZID, m_at);
                sim.turns_until("M to hold C beside the declaration", || m.faces_up() == 2);
                (c, declaring.join())
            });
            sim.turns_to_rest();
            assert_told_oldest_first(&sim.recorded_in_order());
        });
        assert!(
            met.load(Ordering::Relaxed) > 0,
            "CONTROL: a schedule declares while both lists are owed"
        );
    }
}
