// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What reached a node before its link ended is handed to the program, whole and in the order it
//! was sent, before the end is told, however long the program's callback takes: whether the peer
//! ended its stream, closed its session or reset the stream, and where the node itself passed over
//! the link's input as the peer's lease ran out. The sessions run in the simulated world
//! (`tests::sim`), read on the test's own thread, in the forms with a read task and of one thread.

use std::sync::{Arc, Mutex};

#[cfg(any(not(feature = "threads"), feature = "udp-listen"))]
use wz_capi_port::SessionDrive;
use wz_capi_port::{SessionApi, SubscriberSink, WireKey};
use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, leave_stream_beside, IpEngine, Leaves, Sim, StandIn, STAND_IN_AT};
use super::{CatchAll, ROUTER_LEASE_MS, ROUTER_ZID};

/// The key the peers put on.
const KEY: &str = "demo/heard";

/// How long each callback takes, on the session's clock: past the lease of every link.
const CALLBACK_MS: u64 = ROUTER_LEASE_MS + 1_000;

/// The most values a peer sends, more than one run of a walk takes.
const MOST: usize = 40;

/// The payload of each value a peer sends: its place among them.
static VALUES: [u8; MOST] = {
    let mut values = [0; MOST];
    let mut at = 0;
    while at < MOST {
        values[at] = at as u8;
        at += 1;
    }
    values
};

/// What the program was told, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Told {
    Value(u8),
    Lost,
}

/// A subscriber of `engine` on `pattern` whose callback hands `told` the key and payload of each
/// value and takes [`CALLBACK_MS`].
fn slow_subscriber(
    sim: &Sim,
    engine: &IpEngine,
    pattern: &str,
    told: impl Fn(&str, u8) + Send + Sync + 'static,
) {
    let clock = sim.clock();
    engine
        .declare_entity_on_wire(
            pattern,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    told(sample.keyexpr, sample.payload[0]);
                    clock.advance_ms(CALLBACK_MS);
                }),
            ),
        )
        .expect("the session declares the subscriber");
}

/// Have `peer` put the first `count` of [`VALUES`] on `key`, each at the session's host before the
/// next, and then do nothing more of its own.
fn puts_and_hangs(peer: &StandIn, key: &'static str, count: usize) {
    for at in 0..count {
        peer.push(key, &VALUES[at..=at]);
        peer.turn_alone();
    }
    peer.freeze();
}

/// Every value that reached the node is handed in order and the loss of the link told after the
/// last, though each callback outlasts the lease: by a peer that ends its stream, that closes its
/// session with the stream ended or left open, and that resets the stream, whose failed writes the
/// session finds with the values unread. Turned red by a link ended at a failed write or at its
/// lease before its stream is read to its end (`StreamFlow::receive`, `StreamFlow::fail`), or by a
/// walk that serves the link's time before it takes the unit that waits (`FaceRead::walk`).
#[test]
fn what_reached_the_node_is_handed_before_its_links_end_is_told() {
    each_seed(|seed| {
        for leaves in [
            Leaves::End,
            Leaves::CloseThenEnd,
            Leaves::Close,
            Leaves::ResetBehind,
        ] {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
            sim.rest(&engine);
            let told: Arc<Mutex<Vec<Told>>> = Arc::default();
            let into = Arc::clone(&told);
            slow_subscriber(&sim, &engine, KEY, move |_, value| {
                into.lock().unwrap().push(Told::Value(value));
            });
            let into = Arc::clone(&told);
            SessionApi::watch_faces(
                &*engine,
                FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                    if kind.of_face() && !kind.is_arrival() {
                        into.lock().unwrap().push(Told::Lost);
                    }
                })),
            )
            .expect("an open session watches its faces");
            sim.rest(&engine);
            puts_and_hangs(&peer, KEY, MOST);
            leave_stream_beside(STAND_IN_AT, leaves);
            sim.reads_until(&engine, "the link's end", || {
                told.lock().unwrap().contains(&Told::Lost)
            });
            let expected: Vec<Told> = VALUES
                .iter()
                .map(|value| Told::Value(*value))
                .chain([Told::Lost])
                .collect();
            assert_eq!(
                *told.lock().unwrap(),
                expected,
                "{leaves:?} (seed {seed:#x})"
            );
        }
    });
}

/// The link of a peer gone silent on a `udp/` port ends as its lease does, though a new source's
/// first datagram waits for the port at each look at that lease, as a node started again under the
/// address of the one that hangs sends: what waits is another's, and the reader could read what was
/// the silent peer's. Turned red by a source that waits for the port counted as the silent peer heard
/// (`LinkSession::hear_unread`), which leaves its link a whole lease more each time.
#[cfg(feature = "udp-listen")]
#[test]
fn a_silent_peers_link_ends_at_its_lease_though_new_sources_come() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

    /// The sources that come from the lease's end on, one at each look, and how far apart.
    const SOURCES: u8 = 4;
    const APART_MS: u64 = 10;
    const { assert!(SOURCES as u64 * APART_MS < ROUTER_LEASE_MS / 10) };
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = sim.open_ip(
            super::client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .listen(vec![format!("udp/{listener}")]),
        );
        let silent = sim.udp_stand_in_dialling(host(3), listener, 0xc1, WhatAmI::Client);
        sim.reads_until(&engine, "the peer's link", || {
            engine.faces_up() == 1 && silent.established()
        });
        let lost: Arc<Mutex<usize>> = Arc::default();
        let into = Arc::clone(&lost);
        SessionApi::watch_faces(
            &*engine,
            FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                if kind.of_face() && !kind.is_arrival() {
                    *into.lock().unwrap() += 1;
                }
            })),
        )
        .expect("an open session watches its faces");
        sim.rest(&engine);
        silent.freeze();
        sim.advance_ms(ROUTER_LEASE_MS / 2);
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(*lost.lock().unwrap(), 0, "CONTROL: the lease has time left");
        sim.advance_ms(ROUTER_LEASE_MS / 2 + 1);
        let mut sources = Vec::new();
        for at in 0..SOURCES {
            let source =
                sim.udp_stand_in_dialling(host(4 + at), listener, 0xd0 + at, WhatAmI::Client);
            sim.turn();
            sources.push(source);
            let _ = SessionDrive::read(&*engine, false);
            sim.advance_ms(APART_MS);
        }
        assert_eq!(
            *lost.lock().unwrap(),
            1,
            "the silent peer's link outlived its lease (seed {seed:#x})"
        );
        sim.reads_until(&engine, "CONTROL: each source's link", || {
            sources.iter().all(StandIn::established)
        });
    });
}

/// Of two peers of a `udp/` port the one gone silent ends at its lease and the one that speaks
/// stands, while new sources ask without end and hang, more than the port has room for, and one
/// handshake at a time is admitted, so the rest wait for the port. Turned red by a source that
/// waits for the port in the last room its links are read into (`PortRows::give_way`), which
/// leaves the silent peer's lease unjudged for as long as they wait, and by a held port that tells its links of its sources
/// (`UdpPort::hold`), whose wait then names nothing.
#[cfg(feature = "udp-listen")]
#[test]
fn sources_that_fill_a_port_end_the_silent_peers_link_alone() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::{caps, WhatAmI};

    /// The clock moves by this much between looks, less than a peer's KeepAlives are apart.
    const STEP_MS: u64 = ROUTER_LEASE_MS / 16;
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = sim.open_ip(
            super::client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    accept_pending: 1,
                    ..config
                })
                .listen(vec![format!("udp/{listener}")]),
        );
        let [silent, living] = [(3, 0xc1), (4, 0xc2)].map(|(last, zid)| {
            let peer = sim.udp_stand_in_dialling(host(last), listener, zid, WhatAmI::Client);
            let what = format!("the link of the peer {zid:#x}");
            sim.reads_until(&engine, &what, || peer.established());
            peer
        });
        sim.reads_until(&engine, "both links", || engine.faces_up() == 2);
        sim.rest(&engine);
        silent.freeze();
        let mut sources = Vec::new();
        let mut asks = |count: usize| {
            for _ in 0..count {
                let source = sim.udp_stand_in_dialling(host(5), listener, 0xd0, WhatAmI::Client);
                sim.turn();
                source.freeze();
                sources.push(source);
            }
        };
        asks(caps::UDP_PORT_SLOTS + 2);
        for step in 1..=40 {
            asks(1);
            sim.advance_ms(STEP_MS);
            sim.turn();
            for _ in 0..4 {
                let _ = SessionDrive::read(&*engine, false);
            }
            assert!(
                living.established(),
                "the living peer's link ended by step {step} (seed {seed:#x})"
            );
            if step < 15 {
                assert_eq!(engine.faces_up(), 2, "step {step} (seed {seed:#x})");
            }
            if step > 17 {
                assert_eq!(
                    engine.faces_up(),
                    1,
                    "the silent peer's link alone ends at its lease, step {step} (seed {seed:#x})"
                );
            }
        }
    });
}

/// A read asked for one unit of input serves the time of the links it passes over, and ends none
/// of them at its lease while their input waits unread: two peers' values are each handed in order,
/// though the callback of one outlasts the lease of the other. CONTROL: once everything is read,
/// the silent peers' leases end both links. Turned red by a step that hands a link it does not read
/// its time and asks nothing of what waits there (`Session::step_front`).
#[cfg(not(feature = "threads"))]
#[test]
fn a_read_of_one_unit_ends_no_link_whose_input_it_passed_over() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

    /// The values each peer sends.
    const EACH: usize = 4;
    const KEYS: [&str; 2] = ["demo/heard/first", "demo/heard/second"];
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = sim.open_ip(
            super::client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .listen(vec![format!("tcp/{listener}")]),
        );
        let peers = [(3, 0xc1), (4, 0xc2)].map(|(last, zid)| {
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
            sim.tcp_stand_in_dialling(host, listener, zid, WhatAmI::Client)
        });
        sim.reads_until(&engine, "both peers' links", || {
            engine.faces_up() == 2 && peers.iter().all(StandIn::established)
        });
        let told: Arc<Mutex<Vec<(String, u8)>>> = Arc::default();
        let into = Arc::clone(&told);
        slow_subscriber(&sim, &engine, "demo/heard/**", move |key, value| {
            into.lock().unwrap().push((key.to_owned(), value));
        });
        sim.rest(&engine);
        for (peer, key) in peers.iter().zip(KEYS) {
            puts_and_hangs(peer, key, EACH);
        }
        for _ in 0..8 * EACH {
            if told.lock().unwrap().len() == 2 * EACH {
                break;
            }
            let _ = SessionDrive::read(&*engine, true);
        }
        for key in KEYS {
            let heard: Vec<u8> = told
                .lock()
                .unwrap()
                .iter()
                .filter(|(of, _)| of == key)
                .map(|(_, value)| *value)
                .collect();
            assert_eq!(heard, VALUES[..EACH], "{key} (seed {seed:#x})");
        }
        sim.advance_ms(CALLBACK_MS);
        sim.reads_until(&engine, "CONTROL: the silent peers' links to end", || {
            engine.faces_up() == 0
        });
    });
}
