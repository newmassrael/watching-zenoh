// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What reached a node before its link ended is handed to the program, whole and in the order it
//! was sent, before the end is told, however long the program's callback takes: whether the peer
//! ended its stream, closed its session or reset the stream, and where the node itself passed over
//! the link's input as the peer's lease ran out. The sessions run in the simulated world
//! (`tests::sim`), read on the test's own thread, in the forms with a read task and of one thread.

use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionApi, SessionDrive, SubscriberSink, WireKey};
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

/// A session told to hold few datagrams of its `udp/` ports hears every link of them and takes a new
/// peer beside those it has, on each port it listens on. Turned red by a port with no slot past the
/// one it reads into (`Planner::transport`), which hears nobody, or by a source that gives way in the
/// last room though the port may take it at once (`PortRows::give_way`).
#[cfg(feature = "udp-listen")]
#[test]
fn a_port_of_few_slots_hears_its_links_and_takes_a_new_peer() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

    let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    let ports = if cfg!(feature = "listen-set") { 2 } else { 1 };
    let listeners = [7447, 7448].map(|port| SocketAddr::new(SESSION_HOST, port));
    for (slots, ports) in (1..=3).flat_map(|slots| (1..=ports).map(move |ports| (slots, ports))) {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let limits = super::entity_tables::lowered(|l| l.select_udp_port_slots(slots));
            let listen = listeners.iter().take(ports);
            let engine = sim.open_ip(
                super::client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .under(limits)
                    .listen(listen.map(|at| format!("udp/{at}")).collect::<Vec<_>>()),
            );
            let taken: Arc<Mutex<Vec<u8>>> = Arc::default();
            let into = Arc::clone(&taken);
            engine
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().unwrap().push(sample.payload[0]);
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            let mut peers = Vec::new();
            for at in 0..4_u8 {
                let port = listeners[usize::from(at) % ports];
                let peer =
                    sim.udp_stand_in_dialling(host(3 + at), port, 0xc1 + at, WhatAmI::Client);
                let what = format!("the link of peer {at} over {slots} slots and {ports} ports");
                sim.reads_until(&engine, &what, || peer.established());
                peers.push(peer);
            }
            sim.rest(&engine);
            for (peer, value) in peers.iter().zip(&VALUES) {
                peer.push(KEY, core::slice::from_ref(value));
            }
            sim.reads_until(&engine, "a value of each peer", || {
                taken.lock().unwrap().len() == peers.len()
            });
            assert_eq!(engine.faces_up(), peers.len(), "seed {seed:#x}");
        });
    }
}

/// How the reads of [`peers_that_dial_a_port_at_once`] are made.
#[cfg(feature = "udp-listen")]
#[derive(Clone, Copy, Debug, PartialEq)]
enum ReadBy {
    /// On the test's own thread, each read's wait turning the world.
    Test,
    /// By the world, as a read task steps the session.
    World,
}

/// Three peers dial a `udp/` port at the same instant, each asking once, beside `living` links the
/// session holds already, where it takes one handshake at a time: each of the three is answered with
/// the clock standing still, the policies being `policy`'s and the reads made by `read_by`.
#[cfg(feature = "udp-listen")]
fn peers_that_dial_a_port_at_once(
    read_by: ReadBy,
    living: u8,
    policy: fn(&crate::CoopConfig) -> wz_session_core::policy::SessionPolicy,
) {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

    const AT_ONCE: u8 = 3;
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let config = super::client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                accept_pending: 1,
                ..config
            })
            .listen(vec![format!("udp/{listener}")]);
        let policy = policy(&config);
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens");
        let dial =
            |at: u8| sim.udp_stand_in_dialling(host(3 + at), listener, 0xc1 + at, WhatAmI::Client);
        let mut peers = Vec::new();
        for at in 0..living {
            let peer = dial(at);
            sim.reads_until(&engine, "a link before the three", || peer.established());
            peers.push(peer);
        }
        sim.rest(&engine);
        peers.extend((living..living + AT_ONCE).map(dial));
        let what = format!("every peer's link ({read_by:?}, {living} before)");
        let every = || peers.iter().all(StandIn::established);
        match read_by {
            ReadBy::Test => {
                sim.reads_until(&engine, &what, every);
                assert_eq!(engine.faces_up(), peers.len(), "{what} (seed {seed:#x})");
            }
            ReadBy::World => {
                let engine = sim.hand(engine);
                sim.turns_until(&what, every);
                assert_eq!(engine.faces_up(), peers.len(), "{what} (seed {seed:#x})");
            }
        }
    });
}

/// Peers that dial a `udp/` port at the same instant are each answered, though the session takes one
/// handshake at a time: what the ones past it said waits, and is read as the handshake before it
/// ends. Turned red by a port that is not asked again for a source a read took off its socket while
/// the ports were held (`DatagramPort::input_wait`).
#[cfg(feature = "udp-listen")]
#[test]
fn peers_that_dial_a_udp_port_at_once_are_each_answered() {
    for read_by in [ReadBy::Test, ReadBy::World] {
        for living in [0, 1] {
            peers_that_dial_a_port_at_once(read_by, living, crate::engine::resolve_policy);
        }
    }
}

/// [`peers_that_dial_a_udp_port_at_once_are_each_answered`] where reads run beside each other, so a
/// handshake may end in a turn made beside the reader's seat.
#[cfg(all(feature = "udp-listen", wz_leaders, not(wz_owners)))]
#[test]
fn peers_that_dial_a_udp_port_at_once_are_each_answered_beside_other_reads() {
    for read_by in [ReadBy::Test, ReadBy::World] {
        for living in [0, 1] {
            peers_that_dial_a_port_at_once(read_by, living, reading_beside);
        }
    }
}

/// A new source whose `InitSyn` the read of another peer's link took off the port's one socket is
/// answered with the clock standing still, though no wait finds the port for it: the entries the
/// reader's wait keeps name the socket, whose datagram is gone, and are put anew. The session's wait
/// tells of the port to no pass until the link's read took the source
/// (`Takes::ports_kept_out`). CONTROL: the source is off the socket, its peer not answered. Turned
/// red by a pass that does not ask whether what its wait names moved (`Session::take_waits_moved`
/// left out of `Session::pump` or of `Session::lead`).
#[cfg(all(feature = "udp-listen", feature = "std"))]
#[test]
fn a_source_a_links_read_took_is_answered_though_no_wait_finds_the_port() {
    a_source_no_wait_finds_is_answered(crate::engine::resolve_policy);
}

/// [`a_source_a_links_read_took_is_answered_though_no_wait_finds_the_port`] where reads run beside
/// each other.
#[cfg(all(feature = "udp-listen", feature = "std", wz_leaders, not(wz_owners)))]
#[test]
fn a_source_a_links_read_took_is_answered_beside_other_reads() {
    a_source_no_wait_finds_is_answered(reading_beside);
}

/// The run of [`a_source_a_links_read_took_is_answered_though_no_wait_finds_the_port`], the listener
/// opened under `policy`.
#[cfg(all(feature = "udp-listen", feature = "std"))]
fn a_source_no_wait_finds_is_answered(
    policy: fn(&crate::CoopConfig) -> wz_session_core::policy::SessionPolicy,
) {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::atomic::Ordering;

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let config = super::client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .listen(vec![format!("udp/{listener}")]);
        let policy = policy(&config);
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens");
        let first = sim.udp_stand_in_dialling(host(3), listener, 0xc1, WhatAmI::Client);
        sim.reads_until(&engine, "the first peer's link", || first.established());
        sim.rest(&engine);
        engine.takes.ports_kept_out.store(true, Ordering::SeqCst);
        let second = sim.udp_stand_in_dialling(host(4), listener, 0xc2, WhatAmI::Client);
        second.turn_alone();
        assert!(sim.waiting_for_the_session() > 0, "CONTROL: it asked");
        for _ in 0..8 {
            if sim.waiting_for_the_session() == 0 {
                break;
            }
            let _ = SessionDrive::read(&*engine, false);
        }
        engine.takes.ports_kept_out.store(false, Ordering::SeqCst);
        assert!(
            sim.waiting_for_the_session() == 0 && !second.established(),
            "CONTROL: a link's read took it, and nobody answered (seed {seed:#x})"
        );
        sim.reads_until(&engine, "the second peer's link", || second.established());
        assert_eq!(engine.faces_up(), 2, "seed {seed:#x}");
    });
}

/// A peer whose `InitSyn` waits while the one before it shakes hands is answered with the clock
/// standing still, though a link the session holds already has more to read than the ports have room
/// for: the source stays beside that link's datagrams, which give the room back as they are read.
/// CONTROL: more waits at the session's host than its ports hold at once, and the waiting peer was
/// not answered before the one ahead of it. Turned red by a source shed from the last room as the
/// port is held for the handshake (`PortRows::give_way`), its peer having said its one `InitSyn`.
#[cfg(all(feature = "udp-listen", feature = "std"))]
#[test]
fn a_peer_that_waits_for_a_handshake_is_answered_beside_a_link_with_much_to_read() {
    a_peer_waits_beside_a_busy_link(crate::engine::resolve_policy);
}

/// [`a_peer_that_waits_for_a_handshake_is_answered_beside_a_link_with_much_to_read`] where reads run
/// beside each other.
#[cfg(all(feature = "udp-listen", feature = "std", wz_leaders, not(wz_owners)))]
#[test]
fn a_peer_that_waits_for_a_handshake_is_answered_beside_other_reads() {
    a_peer_waits_beside_a_busy_link(reading_beside);
}

/// The run of [`a_peer_that_waits_for_a_handshake_is_answered_beside_a_link_with_much_to_read`], the
/// listener opened under `policy`.
#[cfg(all(feature = "udp-listen", feature = "std"))]
fn a_peer_waits_beside_a_busy_link(
    policy: fn(&crate::CoopConfig) -> wz_session_core::policy::SessionPolicy,
) {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::{caps, WhatAmI};

    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let config = super::client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                accept_pending: 1,
                ..config
            })
            .listen(vec![format!("udp/{listener}")]);
        let policy = policy(&config);
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens");
        let dial =
            |at: u8| sim.udp_stand_in_dialling(host(3 + at), listener, 0xc1 + at, WhatAmI::Client);
        let busy = dial(0);
        sim.reads_until(&engine, "the busy peer's link", || busy.established());
        sim.rest(&engine);
        let [ahead, waits] = [dial(1), dial(2)];
        for peer in [&ahead, &waits] {
            peer.turn_alone();
        }
        for _ in 0..2 * caps::UDP_PORT_SLOTS {
            busy.push("demo/busy", b"v");
            busy.turn_alone();
        }
        assert!(
            sim.waiting_for_the_session() > caps::UDP_PORT_SLOTS,
            "CONTROL: more waits than the ports hold (seed {seed:#x})"
        );
        sim.reads_until(&engine, "the peer ahead", || {
            assert!(
                ahead.established() || !waits.established(),
                "CONTROL: one handshake at a time, in the order they asked (seed {seed:#x})"
            );
            ahead.established()
        });
        sim.reads_until(&engine, "the peer that waited", || waits.established());
        assert_eq!(engine.faces_up(), 3, "seed {seed:#x}");
    });
}

/// The policies `config` resolves to, with reads run beside each other.
#[cfg(all(feature = "udp-listen", wz_leaders, not(wz_owners)))]
fn reading_beside(config: &crate::CoopConfig) -> wz_session_core::policy::SessionPolicy {
    let mut policy = crate::engine::resolve_policy(config);
    policy
        .select_concurrent_reads(wz_session_core::policy::ConcurrentReads::On)
        .expect("a build carrying concurrent-reads admits it on");
    policy
}

/// A callback that outlasts the lease keeps the port unread, and the read after it tells the peers
/// that spoke meanwhile from the one that did not: the links of the first stand, the last's ends. Turned red by a link judged at its lease before the port is read
/// (`LinkSession::hear_unread`), or put off past the read that found the port empty
/// (`UdpPort::may_hold_for`).
// One thread's: a read of several takes what lies on the socket in the callback's own pass.
#[cfg(all(feature = "udp-listen", not(feature = "threads")))]
#[test]
fn one_read_after_a_long_callback_judges_the_peers_of_a_port() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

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
        let [silent, first, beside] = [(3, 0xc1), (4, 0xc2), (5, 0xc3)].map(|(last, zid)| {
            let peer = sim.udp_stand_in_dialling(host(last), listener, zid, WhatAmI::Client);
            sim.reads_until(&engine, "the peer's link", || peer.established());
            peer
        });
        sim.reads_until(&engine, "every link", || engine.faces_up() == 3);
        let taken: Arc<Mutex<Vec<u8>>> = Arc::default();
        let into = Arc::clone(&taken);
        let clock = sim.clock();
        engine
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let value = sample.payload[0];
                        into.lock().unwrap().push(value);
                        if value == 1 {
                            clock.advance_ms(2 * ROUTER_LEASE_MS);
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.rest(&engine);
        silent.freeze();
        // What the peers send while the callback runs waits behind the value that calls it.
        for (peer, value) in [(&first, &[1]), (&beside, &[2]), (&first, &[3])] {
            peer.push(KEY, value);
            peer.turn_alone();
        }
        first.freeze();
        beside.freeze();
        let handed = || taken.lock().unwrap().len();
        // One unit a read, so what else lies on the socket is unread as the callback returns.
        for _ in 0..8 {
            if handed() == 0 {
                let _ = SessionDrive::read(&*engine, true);
            }
        }
        assert_eq!(handed(), 1, "CONTROL: the callback alone (seed {seed:#x})");
        let reads = sim.reads_until(&engine, "the silent peer's end", || engine.faces_up() < 3);
        assert!(reads <= 3, "judged {reads} reads on (seed {seed:#x})");
        sim.reads_until(&engine, "every value", || handed() == 3);
        assert_eq!(
            engine.faces_up(),
            2,
            "the peers that spoke stand (seed {seed:#x})"
        );
    });
}

/// The link of a peer gone silent on a `udp/` port ends soon after its lease though another peer of
/// the port sends without pause, faster than the program takes its values, so the port's socket is
/// never read to its end: within the time the program takes for what that socket's buffer holds.
/// The peer that sends stands, and so does a third that says no more than that it is there, each
/// word of it behind a full buffer. Turned red by a silent link put off for as long as the port is
/// full (`PortRows::may_wait_for`).
#[cfg(feature = "udp-listen")]
#[test]
fn a_silent_peers_link_ends_beside_one_whose_values_outrun_the_program() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

    /// What the program takes for each value, and how many the peer sends meanwhile.
    const VALUE_MS: u64 = 1;
    const EACH_MS: usize = 2;
    static VALUE: [u8; 900] = [7; 900];
    /// More values than the socket's buffer holds, by what a host charges it for each.
    const HELD_MOST: usize = 224 * 1_024 / VALUE.len();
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
        let [silent, busy, quiet] = [(3, 0xc1), (4, 0xc2), (5, 0xc3)].map(|(last, zid)| {
            let peer = sim.udp_stand_in_dialling(host(last), listener, zid, WhatAmI::Client);
            sim.reads_until(&engine, "the peer's link", || peer.established());
            peer
        });
        sim.reads_until(&engine, "every link", || engine.faces_up() == 3);
        let taken: Arc<Mutex<usize>> = Arc::default();
        let into = Arc::clone(&taken);
        let clock = sim.clock();
        engine
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        *into.lock().unwrap() += 1;
                        clock.advance_ms(VALUE_MS);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.rest(&engine);
        silent.freeze();
        // The peer that speaks hears of the session until shortly before the lease ends, as a peer
        // that sends does in time that passes for it and for the session alike.
        for _ in 0..4 {
            sim.advance_ms((ROUTER_LEASE_MS - 100) / 4);
            sim.rest(&engine);
        }
        let started = *taken.lock().unwrap();
        let values = || *taken.lock().unwrap() - started;
        // The socket holds more than the port has room for before the lease ends, and for as long
        // as the peer sends.
        for _ in 0..HELD_MOST {
            busy.push(KEY, &VALUE);
        }
        let floods = |each_ms: usize| {
            let before = values();
            busy.turn_alone();
            quiet.turn_alone();
            let _ = SessionDrive::read(&*engine, false);
            for _ in 0..each_ms * (values() - before) {
                busy.push(KEY, &VALUE);
            }
        };
        while engine.faces_up() == 3 && values() < 100 + 3 * HELD_MOST {
            floods(EACH_MS);
        }
        let after = values();
        assert_eq!(
            engine.faces_up(),
            2,
            "the silent peer's link stands {after} values on (seed {seed:#x})"
        );
        assert!(
            after > 50,
            "CONTROL: the lease had time left (seed {seed:#x})"
        );
        assert!(
            after <= 100 + 2 * HELD_MOST,
            "it ended {after} values on (seed {seed:#x})"
        );
        assert!(busy.established(), "CONTROL: the peer that speaks");
        // The session's own signs of life go out for as long as the values keep it reading.
        let past_a_lease = usize::try_from(ROUTER_LEASE_MS / VALUE_MS).expect("a count") * 5 / 4;
        while values() < past_a_lease && engine.faces_up() == 2 {
            floods(1);
        }
        assert!(
            busy.established() && quiet.established() && engine.faces_up() == 2,
            "a peer that speaks ended {} values on (seed {seed:#x})",
            values()
        );
    });
}

/// A `udp/` port whose network carries every datagram twice hands each value of its two peers once, in
/// the order it was sent, and keeps both links: a number that comes again moves nothing, so it costs
/// no other value. The peers send in turn and more lies on the socket than the port has room for, so
/// each link's read sorts the other's datagrams too and the two copies of one may be taken by two
/// reads. CONTROL: that many datagrams waited. Turned red by a gate that counts a number that comes
/// again as the next one (`RxSnWords::admit_judged`).
#[cfg(feature = "udp-listen")]
#[test]
fn a_datagram_that_arrives_twice_costs_no_other_value() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = doubled_listener(&sim, crate::engine::resolve_policy);
        doubled_values_are_handed_once(&sim, &engine, seed, Reads::Test);
    });
}

/// [`a_datagram_that_arrives_twice_costs_no_other_value`] where reads run beside each other.
#[cfg(all(feature = "udp-listen", wz_leaders, not(wz_owners)))]
#[test]
fn a_datagram_that_arrives_twice_costs_no_other_value_beside_other_reads() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = doubled_listener(&sim, reading_beside);
        doubled_values_are_handed_once(&sim, &engine, seed, Reads::Test);
    });
}

/// [`a_datagram_that_arrives_twice_costs_no_other_value`] where a team of two owners reads.
#[cfg(all(
    feature = "udp-listen",
    wz_owners,
    feature = "driven-reader",
    feature = "std"
))]
#[test]
fn a_datagram_that_arrives_twice_costs_no_other_value_read_by_a_team() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = doubled_listener(&sim, |config| {
            let mut policy = crate::engine::resolve_policy(config);
            policy
                .select_concurrent_reads(wz_session_core::policy::ConcurrentReads::On)
                .expect("a build carrying concurrent-reads admits it on");
            policy
        });
        let team = sim.hand_team(engine, 2);
        doubled_values_are_handed_once(&sim, &team, seed, Reads::Team);
    });
}

/// Who reads the session of a test of a network that doubles.
#[cfg(feature = "udp-listen")]
#[derive(Clone, Copy)]
enum Reads {
    /// The test, on its own thread.
    Test,
    /// A team the world turns (`Sim::hand_team`).
    #[cfg(all(wz_owners, feature = "driven-reader", feature = "std"))]
    Team,
}

/// The `udp/` port of the tests of a network that doubles.
#[cfg(feature = "udp-listen")]
const DOUBLED_PORT: std::net::SocketAddr =
    std::net::SocketAddr::new(super::sim::SESSION_HOST, 7447);

/// A session listening on [`DOUBLED_PORT`] under `policy`.
#[cfg(feature = "udp-listen")]
fn doubled_listener(
    sim: &Sim,
    policy: fn(&crate::CoopConfig) -> wz_session_core::policy::SessionPolicy,
) -> crate::EngineHold<IpEngine> {
    let config = super::client_config()
        .with(|config| crate::CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            ..config
        })
        .listen(vec![format!("udp/{DOUBLED_PORT}")]);
    let policy = policy(&config);
    sim.open_ip_keyed(
        super::sim::SESSION_HOST,
        config,
        policy,
        crate::OpenKeyIds::none(),
    )
    .expect("the session opens")
}

/// The run of [`a_datagram_that_arrives_twice_costs_no_other_value`] on `engine`.
#[cfg(feature = "udp-listen")]
fn doubled_values_are_handed_once(sim: &Sim, engine: &IpEngine, seed: u64, reads: Reads) {
    use std::net::{IpAddr, Ipv4Addr};
    use wz_session_core::{caps, WhatAmI};

    const { assert!(4 * MOST > caps::UDP_PORT_SLOTS) };
    let rest = || match reads {
        Reads::Test => sim.rest(engine),
        #[cfg(all(wz_owners, feature = "driven-reader", feature = "std"))]
        Reads::Team => sim.turns_to_rest(),
    };
    let peers = [(3, 0xc1, "demo/heard/a"), (4, 0xc2, "demo/heard/b")].map(|(last, zid, key)| {
        let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
        let peer = sim.udp_stand_in_dialling(host, DOUBLED_PORT, zid, WhatAmI::Client);
        let linked = || peer.established();
        match reads {
            Reads::Test => {
                sim.reads_until(engine, "the peer's link", linked);
            }
            #[cfg(all(wz_owners, feature = "driven-reader", feature = "std"))]
            // A source an owner's read took off the port's socket waits in the port's book, on which
            // no wait ends: the seat asks the port for it a look later, on the session's clock.
            Reads::Team => sim.turns_with_time(1, "the peer's link", linked),
        }
        let taken: Arc<Mutex<Vec<u8>>> = Arc::default();
        let into = Arc::clone(&taken);
        engine
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload[0]);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        (peer, key, taken)
    });
    rest();
    sim.double_datagrams();
    for value in VALUES.chunks(1) {
        for (peer, key, _) in &peers {
            peer.push(key, value);
            peer.turn_alone();
        }
    }
    assert!(
        sim.waiting_for_the_session() >= 4 * MOST,
        "CONTROL: every datagram lies there twice (seed {seed:#x})"
    );
    rest();
    for (_, key, taken) in &peers {
        assert_eq!(*taken.lock().unwrap(), VALUES, "{key} (seed {seed:#x})");
    }
    assert_eq!(engine.faces_up(), 2, "both links stand (seed {seed:#x})");
}

/// What two peers said while the program took a value of one of them for longer than the lease is
/// handed whole, and both links stand: what a read finds behind the callback is stamped as it is
/// read, not as the read began. Over the links of one `udp/` port, each of whose reads sorts the
/// other's words too, and over `tcp/`. A word taken in a pass begun before the callback is
/// `quiet_read`'s, by its own scene.
#[cfg(feature = "udp-listen")]
#[test]
fn what_two_peers_said_during_a_long_callback_is_handed() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

    /// How many values the peers say in turn before the one whose callback outlasts the lease, and
    /// how many behind it: more before it than the port has room for has the peers' links read and
    /// sort for each other as it is handed.
    const SAID: [(usize, usize); 6] = [(0, 1), (0, 84), (0, 140), (150, 1), (151, 84), (200, 101)];
    static CALLS: [u8; 1] = [1];
    static BESIDE: [u8; 1] = [2];
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    each_seed(|seed| {
        for (scheme, (before, behind)) in ["udp", "tcp"]
            .into_iter()
            .flat_map(|scheme| SAID.map(move |said| (scheme, said)))
        {
            let sim = Sim::new(seed);
            let engine = sim.open_ip(
                super::client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .listen(vec![format!("{scheme}/{listener}")]),
            );
            let [calls, beside] = [(3, 0xc1), (4, 0xc2)].map(|(last, zid)| {
                let (host, client) = (host(last), WhatAmI::Client);
                let peer = match scheme {
                    "udp" => sim.udp_stand_in_dialling(host, listener, zid, client),
                    _ => sim.tcp_stand_in_dialling(host, listener, zid, client),
                };
                sim.reads_until(&engine, "the peer's link", || peer.established());
                peer
            });
            sim.reads_until(&engine, "both links", || engine.faces_up() == 2);
            let taken: Arc<Mutex<usize>> = Arc::default();
            let into = Arc::clone(&taken);
            let clock = sim.clock();
            engine
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            if sample.payload == CALLS {
                                clock.advance_ms(ROUTER_LEASE_MS * 5 / 4);
                            } else {
                                *into.lock().unwrap() += 1;
                            }
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            sim.rest(&engine);
            // What is said while the callbacks run lies behind the value that calls the first.
            let says = |peer: &StandIn, value: &'static [u8]| {
                peer.push(KEY, value);
                peer.turn_alone();
            };
            for at in 0..before + behind {
                if at == before {
                    says(&calls, &CALLS);
                }
                says(if at % 2 == 0 { &beside } else { &calls }, &BESIDE);
            }
            calls.freeze();
            beside.freeze();
            let handed = || *taken.lock().unwrap();
            for _ in 0..4 * (before + behind) {
                if handed() == before + behind {
                    break;
                }
                let _ = SessionDrive::read(&*engine, false);
            }
            let up = engine.faces_up();
            assert_eq!(
                (handed(), up),
                (before + behind, 2),
                "handed and links up, {before} before and {behind} behind over {scheme} \
                 (seed {seed:#x})"
            );
        }
    });
}

/// The links of a `udp/` port, though more came while a callback ran than the port's socket holds,
/// so the host lost some of each peer's and the next frame of each is numbered past them. Under
/// `until-declarations-synced` every link stands, a client's and a peer's, before its initial
/// declarations, among them and once they are over, and what came after the loss is heard there.
/// The CONTROL is `always`, under which every link ends. Turned red by a jump of a datagram link
/// judged as one of a link that brings each message once (`sn::on_gap`).
#[cfg(feature = "udp-listen")]
#[test]
fn what_a_port_had_no_room_for_ends_no_link_whose_peers_sync_is_over() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::policy::ReliableGapReconnect as Gap;
    use wz_session_core::WhatAmI::{Client, Peer};

    /// How long the first value's callback takes, far inside every lease.
    const CALLBACK_MS: u64 = 50;
    /// How long the links stood before it where they did, past the wait for a peer's sync.
    const STOOD_MS: u64 = 5_000;
    const { assert!((STOOD_MS + CALLBACK_MS) * 3 / 2 < ROUTER_LEASE_MS) };
    const PEERS: usize = 3;
    /// What each peer sends as the callback runs, and what the socket holds of it all.
    const EACH: usize = 100;
    const HELD: usize = 200;
    const LAST: u8 = 9;
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    // What each peer sends of its initial declarations as its link comes up.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Tells {
        Nothing,
        ADeclaration,
        ADeclarationAndTheEnd,
    }
    use Tells::{ADeclaration, ADeclarationAndTheEnd, Nothing};
    each_seed(|seed| {
        for (gap, whatami, tells, stood_ms, stands) in [
            (Gap::Off, Peer, Nothing, 0, true),
            (Gap::UntilDeclarationsSynced, Client, Nothing, 0, true),
            (Gap::UntilDeclarationsSynced, Client, ADeclaration, 0, true),
            (
                Gap::UntilDeclarationsSynced,
                Client,
                Nothing,
                STOOD_MS,
                true,
            ),
            (
                Gap::UntilDeclarationsSynced,
                Peer,
                ADeclarationAndTheEnd,
                0,
                true,
            ),
            (
                Gap::UntilDeclarationsSynced,
                Peer,
                ADeclarationAndTheEnd,
                STOOD_MS,
                true,
            ),
            (Gap::UntilDeclarationsSynced, Peer, Nothing, 0, true),
            (Gap::UntilDeclarationsSynced, Peer, Nothing, STOOD_MS, true),
            (Gap::UntilDeclarationsSynced, Peer, ADeclaration, 0, true),
            (
                Gap::UntilDeclarationsSynced,
                Peer,
                ADeclaration,
                STOOD_MS,
                true,
            ),
            (Gap::Always, Client, Nothing, STOOD_MS, false),
        ] {
            let sim = Sim::new(seed);
            let config = super::client_config()
                .with(|config| CoopConfig {
                    whatami: Peer,
                    ..config
                })
                .listen(vec![format!("udp/{listener}")]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_reliable_gap_reconnect(gap)
                .expect("a test build carries every value");
            let engine = sim
                .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
                .expect("the session opens");
            let peers: [StandIn; PEERS] = [(3, 0xc1), (4, 0xc2), (5, 0xc3)].map(|(last, zid)| {
                let peer = sim.udp_stand_in_dialling(host(last), listener, zid, whatami);
                sim.reads_until(&engine, "the peer's link", || peer.established());
                peer
            });
            sim.reads_until(&engine, "every link", || engine.faces_up() == PEERS);
            let taken: Arc<Mutex<Vec<u8>>> = Arc::default();
            let into = Arc::clone(&taken);
            let clock = sim.clock();
            engine
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            let mut taken = into.lock().unwrap();
                            taken.push(sample.payload[0]);
                            if taken.len() == 1 {
                                clock.advance_ms(CALLBACK_MS);
                            }
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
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
            for peer in &peers {
                if tells != Nothing {
                    peer.send(super::Command::DeclareSubscriber(1, "demo/other"));
                }
                if tells == ADeclarationAndTheEnd {
                    peer.send(super::Command::FinishInitial);
                }
            }
            sim.rest(&engine);
            sim.advance_ms(stood_ms);
            sim.hold_at_most(listener, HELD);
            for _ in 0..EACH {
                for peer in &peers {
                    peer.push(KEY, &[1]);
                    peer.turn_alone();
                }
            }
            let handed = |value| {
                taken
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|it| **it == value)
                    .count()
            };
            sim.reads_until(&engine, "what the socket held", || handed(1) == HELD);
            for peer in &peers {
                peer.push(KEY, &[LAST]);
                peer.turn_alone();
            }
            sim.rest(&engine);
            let kept = if stands { PEERS } else { 0 };
            assert_eq!(
                (
                    handed(1),
                    handed(LAST),
                    *lost.lock().unwrap(),
                    engine.faces_up()
                ),
                (HELD, kept, PEERS - kept, kept),
                "{gap:?}, {whatami:?}s that told {tells:?} {stood_ms} ms before: heard before and \
                 after the loss, links lost and up (seed {seed:#x})"
            );
        }
    });
}

/// A listener the program does not read for past the bound an accept is given takes the peer all the
/// same, wherever in the handshake its reads stopped: what the peer said meanwhile is read before its
/// time is judged. Turned red by a bound counted from when the connection was taken, whose first
/// late read closes the link with the peer's word unread on it: over TCP the peer's open then ends
/// on a reset.
#[test]
fn a_listener_read_late_takes_the_peer_that_spoke_meanwhile() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::session_timeouts::SessionTimeouts;
    use wz_session_core::WhatAmI;

    /// Where the reads stop: past every read the exchange takes in this world.
    const PLACES: usize = 12;
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
    let late_ms = 3 * SessionTimeouts::spec_defaults().accepting_inactivity_ms;
    let schemes = ["tcp", "udp"];
    let built = if cfg!(feature = "udp-listen") { 2 } else { 1 };
    each_seed(|seed| {
        for (scheme, place) in (0..PLACES).flat_map(|place| {
            schemes
                .iter()
                .take(built)
                .map(move |scheme| (scheme, place))
        }) {
            let sim = Sim::new(seed);
            let engine = sim.open_ip(
                super::client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .listen(vec![format!("{scheme}/{listener}")]),
            );
            let peer = match *scheme {
                #[cfg(feature = "udp-listen")]
                "udp" => sim.udp_stand_in_dialling(host, listener, 0xc1, WhatAmI::Client),
                _ => sim.tcp_stand_in_dialling(host, listener, 0xc1, WhatAmI::Client),
            };
            for _ in 0..place {
                let _ = SessionDrive::read(&*engine, false);
            }
            // The peer says what it can before the time passes, as one the listener's stop does
            // not touch.
            sim.turn();
            sim.advance_ms(late_ms);
            let what = format!("the {scheme} link of a peer unread after {place} reads");
            sim.reads_until(&engine, &what, || {
                engine.faces_up() == 1 && peer.established()
            });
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

/// Links that lost a frame of their peer's reliable channel under `until-declarations-synced`.
#[cfg(feature = "udp-listen")]
mod after_a_loss {
    #[cfg(all(feature = "lost-declarations-asked", feature = "liveliness"))]
    mod asked_again;
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "push",
        feature = "declare",
        feature = "query",
        feature = "queryable",
        feature = "liveliness",
        feature = "liveliness-get",
        feature = "connectivity"
    ))]
    mod by_a_number;
    #[cfg(all(
        feature = "lost-declarations-asked",
        feature = "liveliness",
        feature = "interest-answer"
    ))]
    mod last_word;
    #[cfg(all(
        feature = "lost-declarations-asked",
        feature = "shared-key-ids",
        feature = "push",
        feature = "declare",
        feature = "query",
        feature = "queryable",
        feature = "liveliness",
        feature = "liveliness-get",
        feature = "connectivity"
    ))]
    mod lost_number;
    #[cfg(all(
        not(feature = "lost-declarations-asked"),
        feature = "shared-key-ids",
        feature = "push",
        feature = "declare",
        feature = "query",
        feature = "queryable",
        feature = "liveliness",
        feature = "liveliness-get",
        feature = "connectivity"
    ))]
    mod unasked;

    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use wz_capi_port::{FilterPlane, FilteredPut, FilteredWrite, MatchingSink};
    use wz_session_core::declare_form::InterestAsk;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::policy::{ReliableGapReconnect, SessionPolicy};
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::WhatAmI;

    use super::super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::super::{client_config, CatchAll, Command, ROUTER_ZID};
    use super::*;
    use crate::EngineHold;

    /// A session that listens over `scheme` under `until-declarations-synced` and awaits the end of a
    /// peer's sync for ever, and the stand-in of `whatami` that dialled it.
    fn dialled_by(
        seed: u64,
        scheme: &str,
        whatami: WhatAmI,
    ) -> (Sim, EngineHold<IpEngine>, StandIn) {
        let gap = ReliableGapReconnect::UntilDeclarationsSynced;
        dialled_by_under(gap, seed, scheme, whatami)
    }

    /// [`dialled_by`], the session under `gap`.
    fn dialled_by_under(
        gap: ReliableGapReconnect,
        seed: u64,
        scheme: &str,
        whatami: WhatAmI,
    ) -> (Sim, EngineHold<IpEngine>, StandIn) {
        dialled_by_keyed(
            policy_of(gap),
            crate::OpenKeyIds::none(),
            seed,
            scheme,
            whatami,
        )
    }

    /// The defaults under `gap`.
    fn policy_of(gap: ReliableGapReconnect) -> SessionPolicy {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_reliable_gap_reconnect(gap)
            .expect("a test build carries every value");
        policy
    }

    /// Where the stand-in that dials the session is.
    const DIALLER: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

    /// Where the session listens.
    const LISTENER: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

    /// [`dialled_by`], the session under `policy` and holding `ids`.
    fn dialled_by_keyed(
        policy: SessionPolicy,
        ids: crate::OpenKeyIds,
        seed: u64,
        scheme: &str,
        whatami: WhatAmI,
    ) -> (Sim, EngineHold<IpEngine>, StandIn) {
        dialled_by_stated(client_config(), policy, ids, seed, scheme, whatami)
    }

    /// [`dialled_by_keyed`], the session stated by `stated`.
    fn dialled_by_stated(
        stated: super::super::Stated,
        policy: SessionPolicy,
        ids: crate::OpenKeyIds,
        seed: u64,
        scheme: &str,
        whatami: WhatAmI,
    ) -> (Sim, EngineHold<IpEngine>, StandIn) {
        let mut limits = SessionLimits::defaults();
        limits
            .select_declaration_sync_final_timeout_ms(u32::MAX as usize)
            .expect("a test build's domain holds every wait");
        let sim = Sim::new(seed);
        let config = stated
            .with(|config| crate::CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .listen(vec![format!("{scheme}/{LISTENER}")])
            .under(limits);
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, ids)
            .expect("the session opens");
        let peer = dials(&sim, &engine, scheme, whatami);
        (sim, engine, peer)
    }

    /// The stand-in of `whatami` dials `engine` over `scheme`: its link is up.
    fn dials(sim: &Sim, engine: &IpEngine, scheme: &str, whatami: WhatAmI) -> StandIn {
        let peer = match scheme {
            "udp" => sim.udp_stand_in_dialling(DIALLER, LISTENER, 0xc1, whatami),
            _ => sim.tcp_stand_in_dialling(DIALLER, LISTENER, 0xc1, whatami),
        };
        sim.reads_until(engine, "the stand-in's link", || {
            peer.established() && engine.faces_up() == 1
        });
        peer
    }

    /// A client under `gap` of a router it dialled over `scheme`, and that router.
    fn client_under(
        gap: ReliableGapReconnect,
        seed: u64,
        scheme: &str,
    ) -> (Sim, EngineHold<IpEngine>, StandIn) {
        let policy = policy_of(gap);
        let sim = Sim::new(seed);
        let router = match scheme {
            "udp" => sim.stand_in(CatchAll::None),
            _ => sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None),
        };
        let config = client_config().dial(vec![format!("{scheme}/{STAND_IN_AT}")]);
        let engine = sim.open_ip_under(config, policy);
        sim.rest(&engine);
        (sim, engine, router)
    }

    /// While a peer has not ended its initial declarations, a jump of its reliable channel ends the
    /// link where the link brings each message once, the frame that showed it dropped with it, and no
    /// datagram link, whose jump is the network's: the push past it is heard there. Turned red by a
    /// jump judged by the sync alone (`sn::on_gap`).
    #[test]
    fn a_jump_while_a_peer_declares_ends_a_streamed_link_alone() {
        for (scheme, stays) in [("tcp", false), ("udp", true)] {
            let (sim, engine, peer) = dialled_by(7, scheme, WhatAmI::Peer);
            let heard = Arc::new(AtomicUsize::new(0));
            let count = heard.clone();
            engine
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            count.fetch_add(1, Ordering::SeqCst);
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            peer.send(Command::DeclareSubscriber(1, "demo/other"));
            peer.send(Command::SkipReliable);
            peer.send(Command::Push(KEY, b"x"));
            sim.rest(&engine);
            let stands = usize::from(stays);
            assert_eq!(
                (heard.load(Ordering::SeqCst), engine.faces_up()),
                (stands, stands),
                "over {scheme}: pushes heard past the jump and links up"
            );
            SessionDrive::close(&*engine);
        }
    }

    /// A peer that ended its initial declarations and whose later ones a datagram link lost, one or
    /// all of them, with nothing after them to show it, is sent every put, and a querier's filter
    /// holds no get back from it, whether it ended its answer to the filters' Interests too or
    /// answers none, whatever the session does at a gap, and whether it is a peer or a client of the
    /// node; no matching listener is told of a match.
    /// CONTROL: over a stream, which loses nothing, the same node declared nothing, and every put is
    /// held back. Turned red by a `registry::face_told_all` that reads either end over a link that
    /// may lose a declaration, or by a link that is not said to (`FaceRow::loses_unseen`).
    #[test]
    fn a_silent_peer_whose_last_declarations_were_lost_is_sent_every_put() {
        const PUTS: usize = 90;
        let ask = || InterestAsk {
            mapping_id: 0,
            suffix: Some(KEY),
            aggregate: false,
        };
        let gaps = [
            ReliableGapReconnect::Off,
            ReliableGapReconnect::UntilDeclarationsSynced,
        ];
        for (gap, (scheme, sent)) in gaps
            .into_iter()
            .flat_map(|gap| [("udp", PUTS), ("tcp", 0)].map(|link| (gap, link)))
        {
            for (own, lost, answers) in [
                (WhatAmI::Peer, 1, true),
                (WhatAmI::Peer, 1, false),
                (WhatAmI::Peer, PUTS, true),
                (WhatAmI::Peer, PUTS, false),
                (WhatAmI::Client, 1, true),
                (WhatAmI::Client, 1, false),
                (WhatAmI::Client, PUTS, true),
                (WhatAmI::Client, PUTS, false),
            ] {
                let what = format!(
                    "{own:?} under {gap:?}, over {scheme}, {lost} lost, answers: {answers}"
                );
                let (sim, engine, peer) = match own {
                    WhatAmI::Client => client_under(gap, 11, scheme),
                    _ => dialled_by_under(gap, 11, scheme, WhatAmI::Peer),
                };
                if !answers {
                    peer.send(Command::MuteInterests);
                }
                let [filter, queryables] = [
                    FilterPlane::Subscribers,
                    FilterPlane::Queryables {
                        complete_required: false,
                    },
                ]
                .map(|plane| {
                    engine
                        .declare_write_filter(
                            plane,
                            KEY,
                            &WireKey::literal(),
                            Some(ask()),
                            Locality::Remote,
                            None,
                        )
                        .expect("a session with ids left declares")
                        .id
                });
                let told: Arc<Mutex<Vec<bool>>> = Arc::default();
                let into = Arc::clone(&told);
                engine
                    .declare_filter_matching_listener(
                        filter,
                        MatchingSink::shared(move |matching: bool| {
                            into.lock().unwrap().push(matching)
                        }),
                    )
                    .expect("a row is free");
                peer.send(Command::FinishInitial);
                sim.rest(&engine);
                for _ in 0..lost {
                    peer.send(Command::SkipReliable);
                }
                sim.rest(&engine);
                let before = peer.seen(|seen| seen.pushes);
                for _ in 0..PUTS {
                    let _ = engine.publish_filtered(
                        filter,
                        b"x",
                        FilteredWrite::Options(&PublishOptions::put()),
                    );
                    sim.rest(&engine);
                }
                assert_eq!(
                    (
                        peer.seen(|seen| seen.pushes) - before,
                        engine.holds_back(queryables),
                        engine.faces_up(),
                    ),
                    (sent, sent == 0, 1),
                    "puts the node was sent, whether a get is held back and links up, {what}"
                );
                assert_eq!(
                    *told.lock().unwrap(),
                    [] as [bool; 0],
                    "nothing is known to match, {what}"
                );
                SessionDrive::close(&*engine);
            }
        }
    }

    /// A subscriber whose declaration a datagram link lost is sent the puts after the loss: the
    /// session, which cannot know what the lost numbers carried, reads the node as one that may want
    /// any key, tells the matching listener so and keeps the link. Whether the node ended its initial
    /// declarations before the loss, never does, answers no Interest, or is a client. CONTROL: before
    /// the loss the node that ended them is known to want nothing, and the listener is told nothing.
    /// Turned red by a jump the session is told nothing of (`IterationEvent::DeclarationsMissed`), or
    /// one that leaves the peer's rows as they were (`SlotObserverOf::miss_declarations_among`).
    #[test]
    fn a_subscriber_whose_declaration_the_link_lost_is_sent_the_puts_after_it() {
        each_seed(|seed| {
            for (whatami, ends, answers) in [
                (WhatAmI::Peer, true, true),
                (WhatAmI::Peer, true, false),
                (WhatAmI::Peer, false, false),
                (WhatAmI::Client, false, true),
                (WhatAmI::Client, false, false),
            ] {
                let what =
                    format!("{whatami:?}, ends: {ends}, answers: {answers} (seed {seed:#x})");
                let (sim, engine, peer) = dialled_by(seed, "udp", whatami);
                if !answers {
                    peer.send(Command::MuteInterests);
                }
                peer.send(Command::DeclareSubscriber(1, "demo/other"));
                if ends {
                    peer.send(Command::FinishInitial);
                }
                sim.rest(&engine);
                let filter = engine
                    .declare_write_filter(
                        FilterPlane::Subscribers,
                        KEY,
                        &WireKey::literal(),
                        Some(InterestAsk {
                            mapping_id: 0,
                            suffix: Some(KEY),
                            aggregate: false,
                        }),
                        Locality::Remote,
                        None,
                    )
                    .expect("a session with ids left declares")
                    .id;
                let told: Arc<Mutex<Vec<bool>>> = Arc::default();
                let into = Arc::clone(&told);
                engine
                    .declare_filter_matching_listener(
                        filter,
                        MatchingSink::shared(move |matching: bool| {
                            into.lock().unwrap().push(matching)
                        }),
                    )
                    .expect("a row is free");
                sim.rest(&engine);
                assert_eq!(
                    *told.lock().unwrap(),
                    [] as [bool; 0],
                    "CONTROL: nothing matches, {what}"
                );
                // The frame of the lost declaration is numbered and never sent; the next shows it.
                peer.send(Command::SkipReliable);
                peer.send(Command::DeclareSubscriber(3, "demo/another"));
                sim.rest(&engine);
                assert_eq!(*told.lock().unwrap(), [true], "a match may be, {what}");
                let before = peer.seen(|seen| seen.pushes);
                assert!(
                    matches!(
                        engine.publish_filtered(
                            filter,
                            b"x",
                            FilteredWrite::Options(&PublishOptions::put()),
                        ),
                        FilteredPut::Sent(Ok(_))
                    ),
                    "the put is let through, {what}"
                );
                sim.rest(&engine);
                assert_eq!(
                    (peer.seen(|seen| seen.pushes) - before, engine.faces_up()),
                    (1, 1),
                    "puts the node was sent and links up, {what}"
                );
                SessionDrive::close(&*engine);
            }
        });
    }
}

/// A peer whose batch comes in parts, over a time longer than its lease, is heard by each: its link
/// stands, reads the batch once it is whole, and ends a lease after the last byte of a batch the
/// peer stopped in. Turned red by a lease that whole batches alone put off
/// (`LinkSession::take_input_now`), and by one that a part held still puts off
/// (`Behind::PartCame` in `wz-runtime-coop`).
#[test]
fn a_peer_is_heard_by_the_parts_of_a_batch() {
    use super::sim::SESSION_HOST;
    use wz_codecs::wire_const::T_MID_KEEP_ALIVE;

    const STEPS_A_LEASE: usize = 8;
    /// A batch of as many KeepAlives as bytes, one byte each half of the lease.
    const BATCH: [u8; 8] = [T_MID_KEEP_ALIVE; 8];
    const APART: usize = STEPS_A_LEASE / 2;
    const HEAD: [u8; 2] = (BATCH.len() as u16).to_le_bytes();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&engine);
        let at = sim
            .dialled_from(SESSION_HOST, STAND_IN_AT)
            .expect("the session dialled the router");
        peer.freeze();
        let step = || {
            sim.advance_ms(ROUTER_LEASE_MS / STEPS_A_LEASE as u64);
            for _ in 0..4 {
                let _ = SessionDrive::read(&*engine, false);
            }
        };
        sim.write_into(at, &HEAD);
        for byte in 0..BATCH.len() {
            for _ in 0..APART {
                step();
            }
            assert_eq!(engine.faces_up(), 1, "byte {byte} (seed {seed:#x})");
            sim.write_into(at, &BATCH[byte..=byte]);
        }
        step();
        sim.write_into(at, &[HEAD[0], HEAD[1], BATCH[0]]);
        // Read at the first of these, from when the lease runs.
        for after in 0..STEPS_A_LEASE {
            step();
            assert_eq!(engine.faces_up(), 1, "{after} after (seed {seed:#x})");
        }
        step();
        step();
        assert_eq!(engine.faces_up(), 0, "a lease after (seed {seed:#x})");
    });
}

/// A peer that lost its link and comes back on a new one speaks after itself: what the old link
/// still holds unread is handed before anything the new link carries, though the peer dials, ends
/// its handshake and puts while the old values are read. Read by one thread, by several where the
/// build has both, and in a build of one thread by reads of one unit too. Turned red by a session
/// that reads a link of a node while an ended one of the same node still holds input.
#[test]
fn a_peers_new_link_speaks_after_what_its_old_one_left() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_capi_port::SessionDrive;
    use wz_session_core::WhatAmI;

    /// The values the old link holds, more than several passes take, and the new link's.
    const OLD: usize = 200;
    const NEW: usize = 40;
    static NUMBERED: [u8; OLD + NEW] = {
        let mut values = [0; OLD + NEW];
        let mut at = 0;
        while at < OLD + NEW {
            values[at] = at as u8;
            at += 1;
        }
        values
    };
    const PEER: u8 = 0xc1;
    let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let ways: &[(bool, bool)] = if cfg!(wz_leaders) {
        &[(false, false), (true, false)]
    } else if cfg!(feature = "threads") {
        &[(false, false)]
    } else {
        &[(false, false), (false, true)]
    };
    each_seed(|seed| {
        for &(several, one_unit) in ways {
            for leaves in [Leaves::End, Leaves::CloseThenEnd, Leaves::ResetBehind] {
                let sim = Sim::new(seed);
                let config = super::client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .listen(vec![format!("tcp/{listener}")]);
                #[cfg(not(wz_leaders))]
                let engine = sim.open_ip(config);
                #[cfg(wz_leaders)]
                let engine = {
                    use wz_session_core::policy::ConcurrentReads;
                    let mut policy = crate::engine::resolve_policy(&config);
                    policy
                        .select_concurrent_reads(if several {
                            ConcurrentReads::On
                        } else {
                            ConcurrentReads::Off
                        })
                        .expect("a build with concurrent reads admits either");
                    sim.open_ip_under(config, policy)
                };
                let old = sim.tcp_stand_in_dialling(host, listener, PEER, WhatAmI::Client);
                sim.reads_until(&engine, "the peer's first link", || {
                    engine.faces_up() == 1 && old.established()
                });
                let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
                let into = Arc::clone(&heard);
                engine
                    .declare_entity_on_wire(
                        KEY,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                                into.lock().unwrap().push(sample.payload[0]);
                            }),
                        ),
                    )
                    .expect("the session declares the subscriber");
                sim.rest(&engine);
                for at in 0..OLD {
                    old.push(KEY, &NUMBERED[at..=at]);
                    old.turn_alone();
                }
                old.freeze();
                let bound = sim
                    .dialled_from(host, listener)
                    .expect("the peer dialled from its host");
                leave_stream_beside(bound, leaves);
                let new = sim.tcp_stand_in_dialling(host, listener, PEER, WhatAmI::Client);
                let mut put = false;
                let mut held_at_put = 0;
                for _ in 0..4 * (OLD + NEW) {
                    if heard.lock().unwrap().len() == OLD + NEW {
                        break;
                    }
                    if !put && new.established() {
                        put = true;
                        held_at_put = OLD.saturating_sub(heard.lock().unwrap().len());
                        for at in OLD..OLD + NEW {
                            new.push(KEY, &NUMBERED[at..=at]);
                            new.turn_alone();
                        }
                    }
                    let _ = SessionDrive::read(&*engine, one_unit);
                    super::sim::turn_beside();
                }
                assert_eq!(
                    *heard.lock().unwrap(),
                    NUMBERED,
                    "{leaves:?}, read by several: {several}, of one unit: {one_unit}, \
                     {held_at_put} of the old link's unread as the new one spoke (seed {seed:#x})"
                );
                SessionDrive::close(&*engine);
            }
        }
    });
}

/// A new link of a peer whose older one stands is read at once where the older one holds nothing, and
/// where that one is never read dry it is read once its own lease ran, and no later for good. Turned
/// red by a hold of the new link with no bound (`Session::waits_for_older`), by one that lasts a
/// lease whatever the older link holds, and, in the busy case, by no hold at all.
#[test]
fn a_new_link_waits_for_an_older_one_that_is_never_dry_a_lease_at_most() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::SESSION_HOST;
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

    const PEER: u8 = 0xc1;
    const STEPS_A_LEASE: u64 = 8;
    /// The values the older link holds before each step, more than a step of no wait takes where the
    /// callbacks of a socket's worth, each as long as this, take more than its millisecond
    /// (`Session::read_what_is_there`).
    const FEED: usize = 2 * (256 + MOST);
    const CALL_US: u64 = 10;
    const OLD: u8 = 1;
    const NEW: u8 = 2;
    let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    each_seed(|seed| {
        for busy in [false, true] {
            let sim = Sim::new(seed);
            let engine = sim.open_ip(
                super::client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .listen(vec![format!("tcp/{listener}")]),
            );
            let old = sim.tcp_stand_in_dialling(host, listener, PEER, WhatAmI::Client);
            sim.reads_until(&engine, "the peer's first link", || {
                engine.faces_up() == 1 && old.established()
            });
            let heard: Arc<Mutex<[usize; 3]>> = Arc::default();
            let (into, clock) = (Arc::clone(&heard), sim.clock());
            engine
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            clock.advance_us(CALL_US);
                            into.lock().unwrap()[usize::from(sample.payload[0])] += 1;
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            sim.rest(&engine);
            let fed = std::cell::Cell::new(0);
            let feed = || {
                let held = fed.get() - heard.lock().unwrap()[usize::from(OLD)];
                for _ in held..FEED {
                    old.push(KEY, &[OLD]);
                    old.turn_alone();
                }
                fed.set(fed.get() + FEED - held);
            };
            if busy {
                feed();
            }
            let new = sim.tcp_stand_in_dialling(host, listener, PEER, WhatAmI::Client);
            for _ in 0..4 * MOST {
                if new.established() {
                    break;
                }
                if busy {
                    feed();
                }
                let _ = SessionDrive::step_once(&*engine, 0);
                super::sim::turn_beside();
            }
            assert!(new.established(), "busy: {busy} (seed {seed:#x})");
            new.push(KEY, &[NEW]);
            new.turn_alone();
            if !busy {
                for _ in 0..4 {
                    let _ = SessionDrive::read(&*engine, false);
                }
                assert_eq!(heard.lock().unwrap()[usize::from(NEW)], 1, "seed {seed:#x}");
                assert_eq!(engine.faces_up(), 2, "CONTROL (seed {seed:#x})");
                continue;
            }
            let mut steps = 0;
            while heard.lock().unwrap()[usize::from(NEW)] == 0 && steps < 4 * STEPS_A_LEASE {
                feed();
                let _ = SessionDrive::step_once(&*engine, 0);
                assert!(
                    heard.lock().unwrap()[usize::from(OLD)] < fed.get(),
                    "CONTROL"
                );
                sim.advance_ms(ROUTER_LEASE_MS / STEPS_A_LEASE);
                steps += 1;
            }
            let [_, olds, news] = *heard.lock().unwrap();
            assert!(
                news == 1 && (STEPS_A_LEASE - 1..=2 * STEPS_A_LEASE).contains(&steps),
                "{news} heard after {steps} steps, {olds} of the older link's (seed {seed:#x})"
            );
            assert_eq!(engine.faces_up(), 2, "both stand (seed {seed:#x})");
        }
    });
}
