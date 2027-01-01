// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the other links of a session wait while the callback of a subscriber takes long: one such call,
//! and not those of the batch, or of all that a peer had sent.

use core::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, IpEngine, Sim, StandIn, SESSION_HOST};
use super::{CatchAll, Command};
use crate::{CoopConfig, EngineHold};

const FLOOD: &str = "demo/flood/a";
const THIRD: &str = "demo/third";
const LASTS_MS: u64 = 12;
const LEASE_MS: u64 = 1_000;

/// What the peer that floods has sent by the time the session reads.
#[derive(Clone, Copy, Debug)]
struct Flood {
    values: u8,
    /// How many values lie in a frame.
    per_frame: u8,
    /// Whether the values of a frame are on two keys in turn.
    #[cfg(wz_push_runs)]
    in_turn: bool,
    /// Whether the call of a frame's first value takes no time.
    first_short: bool,
}

impl Flood {
    const fn of(per_frame: u8) -> Self {
        Self {
            values: 200,
            per_frame,
            #[cfg(wz_push_runs)]
            in_turn: false,
            first_short: false,
        }
    }

    fn send(&self, peer: &StandIn) {
        for _ in 0..self.values / self.per_frame {
            #[cfg(wz_push_runs)]
            if self.in_turn {
                peer.send(Command::PushNamed(
                    (0..self.per_frame)
                        .map(|at| (0, Some([FLOOD, "demo/flood/b"][usize::from(at % 2)])))
                        .collect(),
                ));
                continue;
            }
            peer.send(Command::PushBatch(FLOOD, self.per_frame));
        }
    }
}

/// A session of links to two peers, `config` told more of it.
fn beside_two(
    sim: &Sim,
    config: impl FnOnce(CoopConfig) -> CoopConfig,
) -> (EngineHold<IpEngine>, [StandIn; 2]) {
    linked_to(sim, config)
}

/// A session of a link to each of `LINKS` peers, `config` told more of it.
fn linked_to<const LINKS: usize>(
    sim: &Sim,
    config: impl FnOnce(CoopConfig) -> CoopConfig,
) -> (EngineHold<IpEngine>, [StandIn; LINKS]) {
    let hosts: [(SocketAddr, u8); LINKS] = core::array::from_fn(|at| {
        let at = at as u8;
        let host = Ipv4Addr::new(10, 0, 0, 3 + 2 * at);
        (SocketAddr::from((host, 7447)), 0xc1 + at)
    });
    let peers = hosts.map(|(at, zid)| sim.tcp_stand_in(at, zid, CatchAll::None));
    sim.record_writes_from(SESSION_HOST);
    let engine = sim.open_ip(
        sim.config()
            .with(|given| {
                config(CoopConfig {
                    whatami: WhatAmI::Peer,
                    lease_ms: LEASE_MS,
                    ..given
                })
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: crate::DialSet::Every,
                ..asks
            })
            .dial(hosts.map(|(at, _)| format!("tcp/{at}"))),
    );
    sim.steps_until(&engine, 0, "the links", || engine.faces_up() == LINKS);
    (engine, peers)
}

fn subscribe(engine: &IpEngine, key: &str, call: impl Fn(&SampleRef<'_>) + Send + Sync + 'static) {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, SubscriberSink::shared(call)),
        )
        .expect("the session declares the subscriber");
}

/// The longest a value of the third node waited for its callback, in milliseconds, sent one behind the
/// other while the calls of `flood` are made, the session `handed` to the world or stepped by the
/// program. Every value of the flood is handed, both links stand and each hears a KeepAlive in time.
fn waited_ms(seed: u64, flood: Flood, handed: bool) -> u64 {
    let sim = Sim::new(seed);
    let (engine, [flooding, third]) = beside_two(&sim, |config| config);
    let heard = Arc::new(Mutex::new((0, Vec::new())));
    let (into, clock) = (heard.clone(), sim.clock());
    subscribe(&engine, "demo/flood/**", move |_| {
        let mut heard = into.lock().unwrap();
        if !flood.first_short || heard.0 % usize::from(flood.per_frame) != 0 {
            clock.advance_ms(LASTS_MS);
        }
        heard.0 += 1;
    });
    let (into, clock) = (heard.clone(), sim.clock());
    subscribe(&engine, THIRD, move |_| {
        into.lock().unwrap().1.push(clock.now_us());
    });
    sim.rest(&engine);
    let (clock, from_us) = (sim.clock(), sim.clock().now_us());
    flood.send(&flooding);
    let held = handed.then(|| sim.hand(engine.clone()));
    let mut puts = Vec::new();
    for turn in 0.. {
        let (flooded, thirds) = {
            let heard = heard.lock().unwrap();
            (heard.0, heard.1.len())
        };
        if flooded == usize::from(flood.values) && thirds == puts.len() {
            break;
        }
        assert!(
            turn < 20_000,
            "{flood:?}: {flooded} calls, {thirds} of {} values of the third node's",
            puts.len()
        );
        if thirds == puts.len() {
            third.send(Command::Push(THIRD, b"v"));
            puts.push(clock.now_us());
        }
        sim.turn();
        if held.is_none() {
            SessionDrive::step_once(&*engine, 0).expect("the session steps");
        }
    }
    assert_eq!(engine.faces_up(), 2, "{flood:?}");
    for link in [0, 1] {
        sim.keeps_alive(link, from_us, LEASE_MS, LASTS_MS * 1_000);
    }
    let heard = heard.lock().unwrap();
    let late = heard.1.iter().zip(&puts).map(|(at, put)| at - put);
    late.max().expect("the third node put") / 1_000
}

/// A third node's value waits for no more than the call under way and one more, whatever a peer had
/// sent whose values' calls take long: one in a frame or 200, on one key or on two in turn, the session
/// stepped by its program or by the world. Turned red by a step that reads on past such a call
/// (`Session::step_ends`), 2.4 s for frames of ten or more, and by a run of repeats handed in one call
/// before any was judged (`RunGoes::One`).
#[test]
fn a_third_nodes_value_waits_for_a_call_and_not_for_a_flood() {
    let floods = [1, 10, 200].map(Flood::of);
    #[cfg(wz_push_runs)]
    let floods = floods.into_iter().chain([10, 200].map(|per_frame| Flood {
        in_turn: true,
        ..Flood::of(per_frame)
    }));
    let floods = Vec::from_iter(floods);
    each_seed(|seed| {
        for &flood in &floods {
            for handed in [false, true] {
                let waited = waited_ms(seed, flood, handed);
                assert!(waited <= 2 * LASTS_MS, "{flood:?}: {waited} ms");
            }
        }
    });
}

/// Calls that take long behind one that did not are judged with the next frame: a third node's value
/// waits for the calls of one frame, and not for those of the frames behind it. Turned red by a step
/// that judges the first of its calls alone (`StepCalls::frame_over`).
#[test]
fn calls_long_behind_a_short_one_hold_a_third_node_for_one_frame() {
    each_seed(|seed| {
        for handed in [false, true] {
            let flood = Flood {
                first_short: true,
                ..Flood::of(10)
            };
            let waited = waited_ms(seed, flood, handed);
            assert!(waited <= 10 * LASTS_MS, "{waited} ms");
        }
    });
}

/// A step that hands the one value there was reads the clock beside another link as often as it does in
/// a session of one link: no input lies behind the call, so nothing ends for it. Turned red by a frame's
/// end that judges its calls (`DirectSink::end_records`).
#[test]
fn a_value_with_nothing_behind_it_is_judged_by_no_reading_of_the_clock() {
    each_seed(|seed| {
        assert_eq!(readings_of::<2>(seed), readings_of::<1>(seed));
    });
}

/// How often the step of each of three values reads the clock, in a session of `LINKS` links, sent by the
/// peer of the last: past another's step the read reads it for the links it goes on to
/// (`Session::step_on`).
fn readings_of<const LINKS: usize>(seed: u64) -> [usize; 3] {
    let sim = Sim::new(seed);
    let (engine, peers) = linked_to::<LINKS>(&sim, |config| config);
    let calls = Arc::new(Mutex::new(0));
    let into = calls.clone();
    subscribe(&engine, FLOOD, move |_| *into.lock().unwrap() += 1);
    sim.rest(&engine);
    [1, 2, 3].map(|handed| {
        peers[LINKS - 1].send(Command::PushBatch(FLOOD, 1));
        sim.turn();
        let before = engine.clock_reads();
        SessionDrive::step_once(&*engine, 0).expect("the session steps");
        let read = engine.clock_reads() - before;
        assert_eq!(*calls.lock().unwrap(), handed, "CONTROL: the step's call");
        sim.rest(&engine);
        read
    })
}

/// A frame of short calls is judged once beside another link, behind the first of its values, so it reads
/// the clock once more than a frame of one value, which is judged by none, and but for what the
/// KeepAlives a read sends itself are looked at by between two calls. Turned red by a reading behind each
/// call (`StepCalls::read_at`).
#[test]
fn a_frame_of_short_calls_reads_the_clock_as_one_value_does() {
    const VALUES: u8 = 32;
    const KEEPERS: &[Option<crate::LeaseBesideRead>] = &[
        None,
        #[cfg(feature = "paced-window")]
        Some(crate::LeaseBesideRead),
    ];
    each_seed(|seed| {
        for beside in KEEPERS {
            let sim = Sim::new(seed);
            let (engine, [flooding, _third]) = beside_two(&sim, |config| CoopConfig {
                lease_beside_read: *beside,
                ..config
            });
            let calls = Arc::new(Mutex::new(0));
            let into = calls.clone();
            subscribe(&engine, FLOOD, move |_| *into.lock().unwrap() += 1);
            sim.rest(&engine);
            let readings = |values: u8| {
                *calls.lock().unwrap() = 0;
                let before = engine.clock_reads();
                flooding.send(Command::PushBatch(FLOOD, values));
                sim.steps_until(&engine, 0, "the frame", || *calls.lock().unwrap() == values);
                let read = engine.clock_reads() - before;
                sim.rest(&engine);
                read
            };
            // The first Push of the key is read whole, as none behind it is.
            readings(1);
            let (one, many) = (readings(1), readings(VALUES));
            let between = if cfg!(wz_keeps_between) && beside.is_none() {
                usize::from(VALUES) - 1
            } else {
                0
            };
            assert!(
                many <= one + 1 + between,
                "{many} readings for {VALUES} values, {one} for one, KeepAlives beside the read: {}",
                beside.is_some()
            );
        }
    });
}
