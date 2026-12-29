// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The callbacks of what one read holds count against no link: between two of them the session
//! sends each link the KeepAlive it owes by then (`Session::keep_links`), and what is read behind
//! one is stamped when it is read (`Session::step_on`, `EventSink::goes_on`). A step of one sample
//! reads the clock no more for either. No thread sends the KeepAlives beside the read here. The
//! sessions run in the simulated world (`tests::sim`), read on the test's own thread, whose peers
//! are turned inside the callbacks and judge the session's lease themselves.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, turn_beside, IpEngine, Sim, StandIn, SESSION_HOST};
use super::{Command, ROUTER_LEASE_MS};
use crate::{CoopConfig, EngineHold};

/// The key the peers put on.
const KEY: &str = "demo/kept";

/// The most values a peer sends.
const MOST: usize = 200;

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

/// `test` under each seed, for a session whose reads are one at a time and, in a build that carries
/// both, for one whose reads lead and follow each other (`concurrent-reads`): the two go over a
/// session's faces by walks of their own.
fn each_way_to_read(test: impl Fn(u64, bool)) {
    each_seed(|seed| {
        test(seed, false);
        #[cfg(wz_leaders)]
        test(seed, true);
    });
}

/// A session that advertises `lease_ms` and listens, read by several threads or by one
/// (`several`), with two peers' links up.
fn between_two_peers(
    sim: &Sim,
    several: bool,
    lease_ms: u64,
) -> (EngineHold<IpEngine>, [StandIn; 2]) {
    beside_peers(sim, several, lease_ms, |_, _| {}, [(3, 0xc1), (4, 0xc2)])
}

/// [`between_two_peers`], its peers those of the hosts and the numbers `peers`, and what its
/// config and its policies state changed by `tune`.
fn beside_peers<const COUNT: usize>(
    sim: &Sim,
    several: bool,
    lease_ms: u64,
    tune: impl FnOnce(&mut CoopConfig, &mut SessionPolicy),
    peers: [(u8, u8); COUNT],
) -> (EngineHold<IpEngine>, [StandIn; COUNT]) {
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let mut config = super::client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            lease_ms,
            ..config
        })
        .listen(vec![format!("tcp/{listener}")]);
    let mut policy = crate::engine::resolve_policy(&config);
    #[cfg(not(wz_leaders))]
    assert!(!several, "a build whose reads are one at a time");
    #[cfg(wz_leaders)]
    {
        use wz_session_core::policy::ConcurrentReads;
        policy
            .select_concurrent_reads(if several {
                ConcurrentReads::On
            } else {
                ConcurrentReads::Off
            })
            .expect("a build with concurrent reads admits either");
    }
    tune(&mut config, &mut policy);
    let engine = sim.open_ip_under(config, policy);
    let peers = peers.map(|(last, zid)| {
        let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
        sim.tcp_stand_in_dialling(host, listener, zid, WhatAmI::Client)
    });
    sim.reads_until(&engine, "both peers' links", || {
        engine.faces_up() == COUNT && peers.iter().all(StandIn::established)
    });
    (engine, peers)
}

/// The first byte of each value `engine` hears on [`KEY`], in order, `takes` run inside the
/// callback of each once it is noted.
fn heard_by(
    engine: &IpEngine,
    takes: impl Fn(usize) + Send + Sync + 'static,
) -> Arc<Mutex<Vec<u8>>> {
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
                    let count = {
                        let mut heard = into.lock().unwrap();
                        heard.push(sample.payload[0]);
                        heard.len()
                    };
                    takes(count);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// However many values a read holds, a callback shorter than what the lease leaves past a
/// KeepAlive ends no link: every value is handed in order, and neither the peer that sent them nor
/// one that sent none finds the session's lease run out, though the callbacks together outlast it
/// many times. The values lie in one frame, handed by one walk, and then in a datagram each, read
/// by one walk of the link. Turned red by a walk that sends nothing between two callbacks
/// (`Session::keep_links` asked nowhere), or that asks of the link it reads alone.
#[test]
fn no_link_ends_for_the_callbacks_of_what_a_read_holds() {
    each_way_to_read(|seed, several| {
        for (count, callback_ms, lease_ms) in [(200, 150, 10_000), (40, 400, 1_000)] {
            for one_frame in [true, false] {
                let sim = Sim::new(seed);
                let (engine, peers) = between_two_peers(&sim, several, lease_ms);
                let clock = sim.clock();
                let heard = heard_by(&engine, move |_| {
                    clock.advance_ms(callback_ms);
                    turn_beside();
                });
                sim.rest(&engine);
                if one_frame {
                    peers[0].send(Command::PushBatch(KEY, count));
                    peers[0].turn_alone();
                } else {
                    for at in 0..usize::from(count) {
                        peers[0].push(KEY, &VALUES[at..=at]);
                        peers[0].turn_alone();
                    }
                }
                sim.reads_until(&engine, "every value", || {
                    heard.lock().unwrap().len() == usize::from(count)
                });
                sim.rest(&engine);
                let shape = format!(
                    "{count} of {callback_ms} ms, a lease of {lease_ms} ms, one frame: \
                     {one_frame}, read by several: {several} (seed {seed:#x})"
                );
                assert_eq!(
                    *heard.lock().unwrap(),
                    VALUES[..usize::from(count)],
                    "{shape}"
                );
                assert_eq!(engine.faces_up(), 2, "{shape}");
                assert!(
                    !peers.iter().any(StandIn::ended),
                    "a peer found the session silent past its lease: {shape}"
                );
                SessionDrive::close(&*engine);
            }
        }
    });
}

/// Values that come one to a read, each callback shorter than what the lease leaves past a
/// KeepAlive, end no link either: what came due in the callback of one read leaves before the next
/// read hands its value, not behind it. The session sends two KeepAlives in a lease, each paced
/// after its last send. The first value comes at any place in the keep-alive's interval, and the session has the link the values come on alone, or a silent one beside it.
/// CONTROL: a callback longer than the lease ends the links. Turned red by a pass that begins with
/// no look at the KeepAlives where it found input to read (`Session::keep_links_at`).
#[cfg(feature = "keep-alive-after-send")]
#[test]
fn no_link_ends_for_callbacks_of_a_read_each() {
    use wz_session_core::policy::KeepAlivePace;
    use wz_session_core::session_init_params::KeepAliveConf;

    /// How the test has the session read.
    #[derive(Clone, Copy, Debug)]
    enum Read {
        Step,
        All,
        One,
    }

    fn heard_in_time<const COUNT: usize>(
        (seed, several): (u64, bool),
        (first_ms, callback_ms, ahead, by): (u64, u64, usize, Read),
        peers: [(u8, u8); COUNT],
    ) -> bool {
        const VALUES_SENT: usize = 20;
        const LEASE_MS: u64 = 1_000;
        let sim = Sim::new(seed);
        let after_last_send = |config: &mut CoopConfig, policy: &mut SessionPolicy| {
            config.keep_alive = KeepAliveConf::new(2);
            policy
                .select_keep_alive_pace(KeepAlivePace::AfterLastSend)
                .expect("a build of keep-alive-after-send holds after-last-send");
        };
        let (engine, peers) = beside_peers(&sim, several, LEASE_MS, after_last_send, peers);
        let clock = sim.clock();
        let heard = heard_by(&engine, move |_| {
            turn_beside();
            clock.advance_ms(callback_ms);
            turn_beside();
        });
        sim.rest(&engine);
        sim.advance_ms(first_ms);
        sim.rest(&engine);
        let mut sent = 0;
        while heard.lock().unwrap().len() < VALUES_SENT && !peers.iter().any(StandIn::ended) {
            while sent < VALUES_SENT.min(heard.lock().unwrap().len() + ahead) {
                peers[0].push(KEY, &VALUES[sent..=sent]);
                peers[0].turn_alone();
                sent += 1;
            }
            match by {
                Read::Step => drop(SessionDrive::step_once(&*engine, 0)),
                Read::All => drop(SessionDrive::read(&*engine, false)),
                Read::One => drop(SessionDrive::read(&*engine, true)),
            }
        }
        let stand = !peers.iter().any(StandIn::ended);
        SessionDrive::close(&*engine);
        stand
    }
    each_way_to_read(|seed, several| {
        for (first_ms, callback_ms) in [
            (0, 400),
            (100, 400),
            (200, 400),
            (300, 400),
            (400, 400),
            (0, 1_100),
        ] {
            for ahead in 1..=3 {
                for by in [Read::Step, Read::All, Read::One] {
                    let run = (seed, several);
                    let shape = (first_ms, callback_ms, ahead, by);
                    let alone = heard_in_time(run, shape, [(3, 0xc1)]);
                    let beside = heard_in_time(run, shape, [(3, 0xc1), (4, 0xc2)]);
                    assert_eq!(
                        [alone, beside],
                        [callback_ms < 500; 2],
                        "a callback of {callback_ms} ms a value, the first {first_ms} ms after \
                         the link was heard, {ahead} waiting at a read, by {by:?}, read by \
                         several: {several} (seed {seed:#x})"
                    );
                }
            }
        }
    });
}

/// What a pass reads behind a callback longer than a peer's lease is stamped when it is read: the
/// links whose peers' data it reads then stand at the passes after, which find nothing to read and
/// judge their leases. The data is another link's, one value a peer, where the peer of the callback's
/// own value, heard before it alone, is let go of; and then lies behind it in its own link too, two
/// values a peer. CONTROL: the peers that stand, which send no more, are ended a lease later. Turned
/// red by a pass that stamps what it reads with the time it began at, in the walk of a session whose
/// reads are one at a time or of one several threads read.
#[test]
fn what_is_read_behind_a_callback_is_stamped_when_it_is_read() {
    each_way_to_read(|seed, several| {
        for (each, stand) in [(1, 1), (2, 2)] {
            let sim = Sim::new(seed);
            let (engine, peers) = between_two_peers(&sim, several, ROUTER_LEASE_MS);
            let clock = sim.clock();
            let heard = heard_by(&engine, move |count| {
                if count == 1 {
                    clock.advance_ms(ROUTER_LEASE_MS + 2_000);
                }
            });
            sim.rest(&engine);
            for peer in &peers {
                for at in 0..each {
                    peer.push(KEY, &VALUES[at..=at]);
                    peer.turn_alone();
                }
                peer.freeze();
            }
            sim.reads_until(&engine, "every value", || {
                heard.lock().unwrap().len() == 2 * each
            });
            sim.rest(&engine);
            assert_eq!(
                engine.faces_up(),
                stand,
                "the peers heard after the callback, of {each} value(s) each, read by several: \
                 {several} (seed {seed:#x})"
            );
            sim.advance_ms(ROUTER_LEASE_MS + 1_000);
            sim.reads_until(&engine, "CONTROL: the silent peers' links to end", || {
                engine.faces_up() == 0
            });
        }
    });
}

/// A link's last receipt never goes back: a Frame behind a KeepAlive of its own datagram, itself
/// behind a callback longer than the peer's lease, leaves the link standing, where the KeepAlive
/// was stamped after the callback. Turned red by a datagram whose every Frame is stamped with the
/// time its first was read at (`dispatch_datagram_in`).
#[test]
fn a_frame_behind_a_keep_alive_of_its_datagram_takes_no_receipt_back() {
    each_way_to_read(|seed, several| {
        let sim = Sim::new(seed);
        let (engine, peers) = between_two_peers(&sim, several, ROUTER_LEASE_MS);
        let clock = sim.clock();
        let heard = heard_by(&engine, move |count| {
            if count == 1 {
                clock.advance_ms(ROUTER_LEASE_MS + 2_000);
            }
        });
        sim.rest(&engine);
        peers[0].send(Command::DeclarePushKeepAlivePush(5, KEY, b"1", b"2"));
        peers[0].turn_alone();
        for peer in &peers {
            peer.freeze();
        }
        sim.reads_until(&engine, "both values", || heard.lock().unwrap().len() == 2);
        sim.rest(&engine);
        assert_eq!(
            engine.faces_up(),
            1,
            "the peer heard after the callback stands, and the silent one does not \
             (seed {seed:#x})"
        );
    });
}

/// The step that hands one value reads the clock as often as before there was a next one to look
/// at the links for, and each further value of its frame costs one reading. Turned red by a look
/// at the KeepAlives behind a frame's last value, or by two looks between two values.
#[test]
fn a_look_at_the_keep_alives_reads_the_clock_once_for_each_further_value() {
    each_way_to_read(|seed, several| {
        let reads_of = |count: u8| {
            let sim = Sim::new(seed);
            let (engine, peers) = between_two_peers(&sim, several, ROUTER_LEASE_MS);
            let heard = heard_by(&engine, |_| {});
            sim.rest(&engine);
            peers[0].send(Command::PushBatch(KEY, count));
            peers[0].turn_alone();
            let before = engine.clock_reads();
            let _ = SessionDrive::read(&*engine, false);
            let reads = engine.clock_reads() - before;
            assert_eq!(
                *heard.lock().unwrap(),
                VALUES[..usize::from(count)],
                "one read handed the frame (seed {seed:#x})"
            );
            reads
        };
        assert_eq!(reads_of(5), reads_of(1) + 4, "seed {seed:#x}");
    });
}
