// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close leaves a peer whose stack has every byte and whose program has not read
//! them, where that stack throws them away once the connection is reset, as Windows's does
//! (`Sim::reset_takes_unread`): the close listens to the peer until it ends its stream, or was
//! silent for longer than a live one is, by the session's clock, whichever end dialled.

use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::rc::Rc;

use wz_capi_port::{SessionDrive, WireKey};
use wz_runtime_coop::session_drive::READ_OUT_TICK_US;
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::WhatAmI;

use super::sim::{
    each_seed, speak_beside, turn_beside, IpEngine, Sim, StandIn, SESSION_HOST, STAND_IN_AT,
};
use super::{client_config, config_zid, CatchAll, ROUTER_LEASE_MS, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

const KEY: &str = "demo/close/quiet";

/// The puts the peer has not read as the session closes.
const PUTS: usize = 4;

/// Where a session that listens does, and the host its peer dials from.
const LISTENS_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
const PEER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The one peer of the session.
#[derive(Clone, Copy, Debug)]
enum Peer {
    /// The router the session dialled, of this lease.
    Router { lease_ms: u64 },
    /// A node that calls itself a peer and dialled the session, of this lease.
    Dialled { lease_ms: u64 },
}

/// A session at rest over TCP with `peer`, a stand-in of the world, which then reads nothing and is
/// sent [`PUTS`] puts, and where the peer's end of the stream is.
fn behind(sim: &Sim, peer: Peer) -> (Rc<StandIn>, EngineHold<IpEngine>, SocketAddr) {
    behind_under(sim, peer, |_| {})
}

/// [`behind`], the session opened under the policy `states` leaves of its config's.
fn behind_under(
    sim: &Sim,
    peer: Peer,
    states: impl Fn(&mut SessionPolicy),
) -> (Rc<StandIn>, EngineHold<IpEngine>, SocketAddr) {
    let (stand_in, engine, at) = beside_under(sim, peer, states);
    stand_in.freeze();
    let opts = PublishOptions::put().with_locality(Locality::Remote);
    for n in 0..PUTS {
        let value = [u8::try_from(n).expect("a few puts")];
        engine
            .publish_on_wire_all(KEY, &WireKey::literal(), &value, &opts)
            .expect("the session sends the put");
    }
    (stand_in, engine, at)
}

/// [`behind_under`], its peer reading and sent nothing by the program.
fn beside_under(
    sim: &Sim,
    peer: Peer,
    states: impl Fn(&mut SessionPolicy),
) -> (Rc<StandIn>, EngineHold<IpEngine>, SocketAddr) {
    let open = |config: super::Stated| {
        let mut policy = crate::engine::resolve_policy(&config);
        states(&mut policy);
        sim.open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens")
    };
    sim.reset_takes_unread();
    let (stand_in, engine, at) = match peer {
        Peer::Router { lease_ms } => {
            let router =
                sim.tcp_stand_in_leasing(STAND_IN_AT, ROUTER_ZID, lease_ms, CatchAll::Held);
            let engine = open(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
            (router, engine, STAND_IN_AT)
        }
        Peer::Dialled { lease_ms } => {
            let engine = open(
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        initial_final: crate::InitialFinal::BESIDE_THE_FIRST_TRANSPORT,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xa1),
                        ..asks
                    })
                    .listen(vec![format!("tcp/{LISTENS_AT}")]),
            );
            let dialler = sim.dialler().leasing(lease_ms);
            let stand_in = dialler.tcp(PEER_HOST, LISTENS_AT, 0xc1, WhatAmI::Peer, CatchAll::Held);
            let at = sim
                .dialled_from(PEER_HOST, LISTENS_AT)
                .expect("the peer's stream");
            (stand_in, engine, at)
        }
    };
    let stand_in = Rc::new(stand_in);
    sim.rest(&engine);
    (stand_in, engine, at)
}

/// The puts of [`KEY`] the stand-in read.
fn heard(router: &StandIn) -> usize {
    router.seen(|s| s.samples.iter().filter(|(key, _)| key == KEY).count())
}

/// A peer that sends a KeepAlive after the close began, and reads only then, reads every put: the
/// close holds the stream while the peer speaks, and returns once the peer read the end. So for the
/// router the session dialled and for a peer that dialled it, of a lease of a second and of the
/// default one. The CONTROL is the peer before the close, which had read none.
/// Turned red by a close that lets go of its peer once the peer's stack has every byte
/// (`StreamFlow::done_by_us` in `wz-runtime-coop`): the KeepAlive is answered with a reset, and
/// the peer's stack throws the puts away.
#[test]
fn a_peer_that_speaks_before_it_reads_loses_no_put_to_the_close() {
    /// The waits of the close before the peer speaks, and before it reads.
    const SPEAKS_AT: usize = 3;
    const READS_AT: usize = 6;
    let each_peer = [
        Peer::Router {
            lease_ms: ROUTER_LEASE_MS,
        },
        Peer::Dialled { lease_ms: 1_000 },
        Peer::Dialled {
            lease_ms: ROUTER_LEASE_MS,
        },
    ];
    each_seed(|seed| {
        for who in each_peer {
            let sim = Sim::new(seed);
            let (router, engine, at) = behind(&sim, who);
            assert_eq!(heard(&router), 0, "CONTROL seed {seed:#x}: nothing is read");
            let (peer, waits) = (Rc::clone(&router), Cell::new(0));
            sim.beside_stream_waits(move || {
                waits.set(waits.get() + 1);
                if waits.get() == SPEAKS_AT {
                    speak_beside(at);
                }
                if waits.get() >= READS_AT {
                    peer.thaw();
                    turn_beside();
                }
            });
            SessionDrive::close(&*engine);
            // A close that did not wait let go of the stream by now.
            speak_beside(at);
            router.thaw();
            sim.turns_to_rest();
            assert_eq!(
                heard(&router),
                PUTS,
                "seed {seed:#x}, {who:?}: every put the session sent reached the peer"
            );
        }
    });
}

/// A peer that lives and is behind reads every put, however few KeepAlives it makes of the lease it
/// said: one of two in a lease that spoke as its tick began, and is silent for the two ticks from
/// there, and one of a tick of nine tenths. It says one KeepAlive at the end of that silence and one
/// a tick after, and reads then. So for a router the session dialled and for a peer that dialled it.
/// The CONTROL is the time the close took, which is the peer's own: past all it said.
/// Turned red by a close that lets go of a peer silent for less than its lease
/// (`StreamFlow::set_lease` in `wz-runtime-coop`).
#[test]
fn a_live_peer_is_heard_out_whatever_it_makes_of_its_lease() {
    const LEASE_MS: u64 = 1_000;
    /// When the peer first speaks after the close began, and its tick from there: where in the
    /// peer's tick the close falls, up to the silence of two ticks where that is within the lease.
    const PACES: [(u64, u64); 9] = [
        (1, 500),
        (250, 500),
        (499, 500),
        (500, 500),
        (750, 500),
        (999, 500),
        (1, 900),
        (450, 900),
        (900, 900),
    ];
    for who in [
        Peer::Router { lease_ms: LEASE_MS },
        Peer::Dialled { lease_ms: LEASE_MS },
    ] {
        for (first_ms, tick_ms) in PACES {
            let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
            let (router, engine, at) = behind(&sim, who);
            let (clock, peer) = (sim.clock(), Rc::clone(&router));
            let passed_ms = Rc::new(Cell::new(0u64));
            let passed = Rc::clone(&passed_ms);
            sim.beside_stream_waits(move || {
                clock.advance_ms(1);
                passed.set(passed.get() + 1);
                let last_ms = first_ms + tick_ms;
                if passed.get() == first_ms || passed.get() == last_ms {
                    speak_beside(at);
                }
                if passed.get() > last_ms {
                    peer.thaw();
                    turn_beside();
                }
            });
            SessionDrive::close(&*engine);
            assert!(
                passed_ms.get() > first_ms + tick_ms,
                "CONTROL {who:?} at {first_ms} ms and a tick of {tick_ms} ms: it ended after {} ms",
                passed_ms.get()
            );
            router.thaw();
            sim.turns_to_rest();
            assert_eq!(
                heard(&router),
                PUTS,
                "{who:?} first heard at {first_ms} ms, then a tick of {tick_ms} ms"
            );
        }
    }
}

/// A peer whose program is in a callback for four seconds, and says nothing meanwhile, reads every
/// put: the close returns once the peer read the end, and no sooner. So for the router the session
/// dialled and for a peer that dialled it, both of the default lease. The CONTROL is the time the
/// close took, which is the callback's.
/// Turned red by a close that lets go of a peer that dialled once its stack has every byte
/// (`StreamState::keep_quiet` in `wz-runtime-coop`): what the peer says next is answered with a
/// reset, and its stack throws the puts away.
#[test]
fn a_close_waits_for_a_peer_whose_callback_is_slow() {
    const CALLBACK_MS: u64 = 4_000;
    const WAIT_MS: u64 = 10;
    for who in [
        Peer::Router {
            lease_ms: ROUTER_LEASE_MS,
        },
        Peer::Dialled {
            lease_ms: ROUTER_LEASE_MS,
        },
    ] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (stand_in, engine, at) = behind(&sim, who);
        let (clock, peer) = (sim.clock(), Rc::clone(&stand_in));
        let passed_ms = Rc::new(Cell::new(0u64));
        let passed = Rc::clone(&passed_ms);
        sim.beside_stream_waits(move || {
            clock.advance_ms(WAIT_MS);
            passed.set(passed.get() + WAIT_MS);
            if passed.get() >= CALLBACK_MS {
                peer.thaw();
                turn_beside();
            }
        });
        SessionDrive::close(&*engine);
        let took_ms = passed_ms.get();
        // A close that did not wait let go of the stream by now.
        speak_beside(at);
        stand_in.thaw();
        sim.turns_to_rest();
        assert_eq!(
            heard(&stand_in),
            PUTS,
            "{who:?}: every put reached the peer"
        );
        assert!(
            (CALLBACK_MS..CALLBACK_MS + 10 * WAIT_MS).contains(&took_ms),
            "CONTROL {who:?}: the close took {took_ms} ms"
        );
    }
}

/// A close gives up on a silent peer no sooner than an open link does: one that says nothing for less
/// than the lease it said, then speaks and reads, reads every put either way, and one silent for
/// longer than that lease, which its own words call gone, loses what it had not read either way.
/// The CONTROL is the peer before it speaks, which had read none.
/// Turned red by a close that lets go of its peer inside its lease (`StreamState::keep_quiet` in
/// `wz-runtime-coop`), or by an open link that keeps a peer silent for longer than its lease.
#[test]
fn a_close_gives_up_on_a_silent_peer_no_sooner_than_an_open_link() {
    const LEASE_MS: u64 = 1_000;
    const STEP_MS: u32 = 10;
    // An open link looks at its peer's lease at turns of its own and lets go within the lease and
    // not before its half.
    for (silent_ms, reads) in [(LEASE_MS / 2 - 100, PUTS), (3 * LEASE_MS, 0)] {
        for closes in [false, true] {
            let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
            let (peer, engine, at) = behind(&sim, Peer::Dialled { lease_ms: LEASE_MS });
            assert_eq!(heard(&peer), 0, "CONTROL: nothing is read");
            let (clock, from_us) = (sim.clock(), sim.clock().now_us());
            let silent = move || clock.now_us() - from_us < silent_ms * 1_000;
            if closes {
                let (clock, says_nothing) = (sim.clock(), silent.clone());
                let (peer, spoke) = (Rc::clone(&peer), Cell::new(false));
                sim.beside_stream_waits(move || {
                    if says_nothing() {
                        clock.advance_ms(u64::from(STEP_MS));
                    } else if !spoke.replace(true) {
                        speak_beside(at);
                    } else {
                        peer.thaw();
                        turn_beside();
                    }
                });
                SessionDrive::close(&*engine);
                while silent() {
                    sim.clock().advance_ms(u64::from(STEP_MS));
                }
            } else {
                sim.steps_with_time(&engine, STEP_MS, "the peer's silence", || !silent());
            }
            // A close that heard the peer out returned once it had read.
            if heard(&peer) == 0 {
                speak_beside(at);
                peer.thaw();
                sim.turns_to_rest();
            }
            assert_eq!(
                heard(&peer),
                reads,
                "silent for {silent_ms} ms, the session closed: {closes}"
            );
        }
    }
}

/// A peer that is idle ends its stream as it reads the Close, and the close returns with it: within
/// a few waits, in none of which the clock moves. So for the router the session dialled and for a
/// peer that dialled it, both of the default lease. The CONTROL is the puts, which the peer had read
/// before the close.
/// Turned red by a close that waits out a silence beside a peer that ended its stream
/// (`StreamFlow::done_by_us` in `wz-runtime-coop`).
#[test]
fn a_close_beside_an_idle_peer_takes_no_time() {
    const MOST_WAITS: usize = 4;
    for who in [
        Peer::Router {
            lease_ms: ROUTER_LEASE_MS,
        },
        Peer::Dialled {
            lease_ms: ROUTER_LEASE_MS,
        },
    ] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (stand_in, engine, _) = behind(&sim, who);
        stand_in.thaw();
        sim.turns_to_rest();
        assert_eq!(heard(&stand_in), PUTS, "CONTROL {who:?}");
        let waits = Rc::new(Cell::new(0));
        let made = Rc::clone(&waits);
        sim.beside_stream_waits(move || {
            made.set(made.get() + 1);
            turn_beside();
        });
        SessionDrive::close(&*engine);
        assert!(
            waits.get() <= MOST_WAITS,
            "{who:?}: the close made {} waits",
            waits.get()
        );
    }
}

/// A peer that hangs with every byte in its stack holds the close for the lease it said, and for no
/// more than the linger, by the session's clock: a platform whose wait of a millisecond takes twelve
/// makes a twelfth of the waits. A peer that dialled the session holds it as long as one the session
/// dialled: one that read the Close and keeps its socket, as zenoh-pico's does, is alike.
/// Turned red by a close that counts each wait as what it asked for (`Session::let_go_links`), which
/// holds the program twelve times as long, by one that listens to a peer that dialled for less than
/// its lease (`StreamState::keep_quiet` in `wz-runtime-coop`), or by one the linger does not bound
/// (`StreamFlow::close_turn` there).
#[test]
fn a_close_over_waits_that_take_long_ends_by_the_sessions_clock() {
    const WAIT_MS: u64 = 12;
    const LINGER_MS: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64 / 1_000;
    let each_hold: [(Peer, u64); 6] = [
        (Peer::Router { lease_ms: 4_000 }, 4_000),
        (Peer::Dialled { lease_ms: 1_000 }, 1_000),
        (Peer::Dialled { lease_ms: 2_001 }, 2_001),
        (Peer::Dialled { lease_ms: 4_000 }, 4_000),
        (
            Peer::Dialled {
                lease_ms: ROUTER_LEASE_MS,
            },
            LINGER_MS,
        ),
        (
            Peer::Dialled {
                lease_ms: 2 * LINGER_MS,
            },
            LINGER_MS,
        ),
    ];
    for (who, held_ms) in each_hold {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (_peer, engine, _) = behind(&sim, who);
        let (clock, waits) = (sim.clock(), Rc::new(Cell::new(0u64)));
        let made = Rc::clone(&waits);
        sim.beside_stream_waits(move || {
            made.set(made.get() + 1);
            clock.advance_ms(WAIT_MS);
        });
        SessionDrive::close(&*engine);
        assert_eq!(waits.get(), held_ms.div_ceil(WAIT_MS), "{who:?}");
    }
}

/// How long each wait of a close takes beside a peer that speaks without pause, in microseconds:
/// what it says ends the wait, a tenth of its bound after it began.
const SPOKEN_US: u64 = 100;
const LINGER_US: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;

/// How long the close of a session took beside a peer that spoke in each of its waits and read
/// nothing, by the waits it made, in microseconds. The session's clock tells that time in steps of
/// `step_us`, or stands still.
fn closed_beside_a_speaker(step_us: Option<u64>) -> u64 {
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (_peer, engine, at) = behind(
        &sim,
        Peer::Router {
            lease_ms: ROUTER_LEASE_MS,
        },
    );
    let (clock, took_us) = (sim.clock(), Rc::new(Cell::new(0u64)));
    let took = Rc::clone(&took_us);
    sim.beside_stream_waits(move || {
        took.set(took.get() + SPOKEN_US);
        speak_beside(at);
        if let Some(step_us) = step_us.filter(|step_us| took.get() % step_us == 0) {
            clock.advance_us(step_us);
        }
    });
    SessionDrive::close(&*engine);
    took_us.get()
}

/// A peer whose word ends each wait of the close early is read for the whole linger of the session's
/// clock, and, by a clock of steps of 10 ms, for all of it but the waits of one step at most.
/// Turned red by a close that counts such a wait as what it asked for (`CloseClock::at` in
/// `wz-runtime-coop`), which lets go of the peer in a tenth of its linger.
#[test]
fn a_close_beside_a_peer_that_ends_each_wait_goes_by_the_sessions_clock() {
    assert_eq!(closed_beside_a_speaker(Some(SPOKEN_US)), LINGER_US);
    const STEP_US: u64 = 10_000;
    let one_step_us = STEP_US / SPOKEN_US * READ_OUT_TICK_US;
    let took_us = closed_beside_a_speaker(Some(STEP_US));
    assert!(
        (LINGER_US - one_step_us..=LINGER_US).contains(&took_us),
        "by a clock of steps of {STEP_US} us: {took_us} us"
    );
}

/// The same close over a clock that stands still, as a program's does that waits in its close,
/// ends after a wait for each tick of its linger. Turned red by a close that reads that clock alone,
/// which never ends.
#[test]
fn a_close_beside_a_peer_that_ends_each_wait_ends_where_the_clock_stands_still() {
    assert_eq!(
        closed_beside_a_speaker(None) / SPOKEN_US,
        LINGER_US / READ_OUT_TICK_US
    );
}

/// A peer that speaks without pause and reads only nine seconds into the close reads every put. So
/// for the router the session dialled and for a peer that dialled it. The CONTROL is the time the
/// close took, which is the peer's own.
/// Turned red by a close that counts a wait the peer ended as what it asked for
/// (`CloseClock::at` in `wz-runtime-coop`): it lets go of the stream after one second, and the
/// peer's stack throws the puts away.
#[test]
fn a_peer_that_speaks_without_pause_and_reads_late_loses_no_put_to_the_close() {
    const READS_AT_US: u64 = 9_000_000;
    for who in [
        Peer::Router {
            lease_ms: ROUTER_LEASE_MS,
        },
        Peer::Dialled {
            lease_ms: ROUTER_LEASE_MS,
        },
    ] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (stand_in, engine, at) = behind(&sim, who);
        let (clock, peer) = (sim.clock(), Rc::clone(&stand_in));
        let from_us = clock.now_us();
        let beside = clock.clone();
        sim.beside_stream_waits(move || {
            beside.advance_us(SPOKEN_US);
            speak_beside(at);
            if beside.now_us() - from_us >= READS_AT_US {
                peer.thaw();
                turn_beside();
            }
        });
        SessionDrive::close(&*engine);
        let took_us = clock.now_us() - from_us;
        // A close that let go of the stream by now has it reset.
        speak_beside(at);
        stand_in.thaw();
        sim.turns_to_rest();
        assert_eq!(
            heard(&stand_in),
            PUTS,
            "{who:?}: every put reached the peer"
        );
        assert!(
            (READS_AT_US..LINGER_US).contains(&took_us),
            "CONTROL {who:?}: the close took {took_us} us"
        );
    }
}

/// How long the close of `engine` took, in milliseconds, one for each wait it made, beside the peer
/// that dialled it from `at` and does with its socket as zenoh-pico's does
/// ([`Sim::keeps_its_socket`]): that peer has its turn in each wait from `reads_at_ms` on, behind
/// `reads`.
#[cfg(feature = "query")]
fn closed_beside_a_kept_socket(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    at: SocketAddr,
    reads_at_ms: u64,
    reads: impl Fn() + 'static,
) -> u64 {
    sim.keeps_its_socket(at);
    let (clock, waited_ms) = (sim.clock(), Rc::new(Cell::new(0u64)));
    let waited = Rc::clone(&waited_ms);
    sim.beside_stream_waits(move || {
        clock.advance_ms(1);
        waited.set(waited.get() + 1);
        if waited.get() >= reads_at_ms {
            reads();
            turn_beside();
        }
    });
    SessionDrive::close(&**engine);
    assert_eq!(
        sim.dialled_from(PEER_HOST, LISTENS_AT),
        Some(at),
        "CONTROL: the peer holds its socket yet"
    );
    waited_ms.get()
}

/// The most waits a close makes of a peer that answers what it asked: the peer's turn, and the read.
#[cfg(feature = "query")]
const ROUND_TRIP_MS: u64 = 4;

/// The default lease, as zenoh-pico's peer states it, which is as long as the close's linger.
#[cfg(feature = "query")]
const PICO: Peer = Peer::Dialled {
    lease_ms: ROUTER_LEASE_MS,
};

/// Have the session ask its peer, as it closes, what it read (`close-confirm`).
#[cfg(all(feature = "close-tells-peers", feature = "query"))]
fn asking(policy: &mut SessionPolicy) {
    policy
        .select_close_confirm(wz_session_core::policy::CloseConfirm::Query)
        .expect("a host build allows every value");
}

/// A peer that read every put and holds its socket past its session, as zenoh-pico's does whose
/// session dialled, is let go of a round trip after the close began: it answered what the close asked
/// it behind the last put. The CONTROL is the puts, read before the close.
/// Turned red by a close that waits for the end of the stream alone (`SessionLinkActions::end_question`),
/// which that peer never writes: it takes the whole linger.
#[cfg(all(feature = "close-tells-peers", feature = "query"))]
#[test]
fn a_close_beside_a_peer_that_read_all_and_keeps_its_socket_takes_a_round_trip() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (stand_in, engine, at) = behind_under(&sim, PICO, asking);
        stand_in.thaw();
        sim.turns_to_rest();
        assert_eq!(heard(&stand_in), PUTS, "CONTROL seed {seed:#x}");
        let took_ms = closed_beside_a_kept_socket(&sim, &engine, at, 0, || {});
        assert!(
            took_ms <= ROUND_TRIP_MS,
            "seed {seed:#x}: the close took {took_ms} ms"
        );
    });
}

/// A peer that holds its socket and reads only three seconds into the close loses no put, and the
/// close returns a round trip after the peer read.
/// Turned red by a close that waits for the end of the stream alone, which takes the whole linger, or
/// by one that lets go of the peer before its answer, whose stack then throws the puts away.
#[cfg(all(feature = "close-tells-peers", feature = "query"))]
#[test]
fn a_close_waits_until_a_peer_that_keeps_its_socket_has_read_all() {
    const READS_AT_MS: u64 = 3_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (stand_in, engine, at) = behind_under(&sim, PICO, asking);
        let peer = Rc::clone(&stand_in);
        let took_ms =
            closed_beside_a_kept_socket(&sim, &engine, at, READS_AT_MS, move || peer.thaw());
        speak_beside(at);
        sim.turns_to_rest();
        assert_eq!(heard(&stand_in), PUTS, "seed {seed:#x}: every put is read");
        assert!(
            (READS_AT_MS..=READS_AT_MS + ROUND_TRIP_MS).contains(&took_ms),
            "seed {seed:#x}: the close took {took_ms} ms"
        );
    });
}

/// A close hears its peer's answer while no receive buffer of the session is free: the program keeps a
/// value in each but one, which holds the first bytes of a batch another peer has yet to send whole,
/// and does once the close began. The CONTROL is the values kept in their buffers. Turned red by a close
/// that reads its peer's answer in a buffer of the pool alone (`StreamFlow::read_answer` in
/// `wz-runtime-coop`): it passes over the answer and takes the linger.
// A payload's buffer is kept by a count another thread may let go of, so by a program of several alone.
#[cfg(all(
    feature = "close-tells-peers",
    feature = "query",
    feature = "threads",
    wz_links_lent
))]
#[test]
fn a_close_hears_its_answer_with_no_receive_buffer_free() {
    use crate::arena::LinkCellFlag;
    use std::sync::{Arc, Mutex};
    use wz_capi_port::SubscriberSink;
    use wz_session_core::byte_cells::{CellFlag, CellHead, CountCell};
    use wz_session_core::sink::SampleRef;
    type Head = CellHead<<LinkCellFlag as CellFlag>::Count>;
    const TOLD: &str = "demo/close/told";
    const OTHER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));
    /// What the other peer sent of a KeepAlive before the close, the length of its batch.
    const CUT_AT: usize = 2;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (stand_in, engine, at) = behind_under(&sim, PICO, asking);
        let dialler = sim.dialler().leasing(ROUTER_LEASE_MS);
        let other = dialler.tcp(OTHER_HOST, LISTENS_AT, 0xc2, WhatAmI::Peer, CatchAll::Held);
        let other_at = sim
            .dialled_from(OTHER_HOST, LISTENS_AT)
            .expect("the other peer's stream");
        // The buffer each value was kept in, or none for one no other buffer was free beside.
        let kept: Arc<Mutex<Vec<Option<usize>>>> = Arc::default();
        let into = Arc::clone(&kept);
        let keeps = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            let at = sample.payload.as_ptr();
            let head = sample.payload_cell.and_then(|cell| {
                // SAFETY: the flag of the session's pool, which the cell names.
                unsafe { cell.head::<LinkCellFlag>(at) }
            });
            if let Some(head) = head {
                // SAFETY: the read that lent the payload holds its buffer.
                unsafe { head.as_ref() }.refs.add();
            }
            let head = head.map(|head| head.as_ptr() as usize);
            into.lock().unwrap().push(head);
        });
        let ask = wz_capi_port::ListenerAsk::subscriber(Locality::Any, keeps);
        engine
            .declare_entity_on_wire(TOLD, WireKey::literal(), None, ask)
            .expect("the session declares the subscriber");
        sim.rest(&engine);
        stand_in.thaw();
        for pushed in 1.. {
            stand_in.push(TOLD, b"kept");
            sim.reads_until(&engine, "the value", || {
                kept.lock().unwrap().len() == pushed
            });
            if kept.lock().unwrap().last() == Some(&None) {
                break;
            }
        }
        let heads: Vec<usize> = kept.lock().unwrap().iter().flatten().copied().collect();
        assert!(!heads.is_empty(), "CONTROL seed {seed:#x}: values are kept");
        sim.rest(&engine);
        other.freeze();
        let (cut, rest) = super::sim::SPOKEN_KEEP_ALIVE.split_at(CUT_AT);
        assert_eq!(super::sim::write_beside(other_at, cut), cut.len());
        sim.rest(&engine);

        sim.keeps_its_socket(other_at);
        let ends = Cell::new(false);
        let took_ms = closed_beside_a_kept_socket(&sim, &engine, at, 0, move || {
            if !ends.replace(true) {
                super::sim::write_beside(other_at, rest);
                other.thaw();
            }
        });
        for head in heads {
            // SAFETY: a head of the session's table, by the count this test took of it above.
            unsafe { &*(head as *const Head) }.refs.sub();
        }
        assert!(
            took_ms <= 2 * ROUND_TRIP_MS,
            "seed {seed:#x}: the close took {took_ms} ms"
        );
    });
}

/// A peer that reads all and answers no query, as a zenoh-pico built without queryables, is waited for
/// as one that says nothing: for the linger of the close, and no longer.
#[cfg(all(feature = "close-tells-peers", feature = "query"))]
#[test]
fn a_close_beside_a_peer_that_answers_no_query_takes_its_linger() {
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (stand_in, engine, at) = behind_under(&sim, PICO, asking);
    stand_in.thaw();
    stand_in.send(super::Command::Silence);
    sim.turns_to_rest();
    let took_ms = closed_beside_a_kept_socket(&sim, &engine, at, 0, || {});
    assert_eq!(heard(&stand_in), PUTS, "CONTROL");
    assert_eq!(took_ms * 1_000, LINGER_US);
}

/// A session whose stream takes nothing as it closes keeps what it asks its peer beside the Close, and
/// is answered a round trip after the stream takes again and the peer read all it was sent. The
/// CONTROL is the write the stream refused before the close.
/// Turned red by a link that keeps no question it has no room for (`StreamFlow::tx_last` in
/// `wz-runtime-coop`): the peer is then waited for for the whole linger.
#[cfg(all(feature = "close-tells-peers", feature = "query"))]
#[test]
fn a_close_over_a_stream_that_takes_nothing_asks_once_it_does() {
    const TAKES_AFTER_US: u64 = 50_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (stand_in, engine, at) = behind_under(&sim, PICO, asking);
        sim.withhold_room(at);
        let opts = PublishOptions::put().with_locality(Locality::Remote);
        for _ in 0..PUTS {
            let _ = engine.publish_on_wire_all(KEY, &WireKey::literal(), &[0xff], &opts);
        }
        sim.turns_to_rest();
        assert_eq!(heard(&stand_in), 0, "CONTROL seed {seed:#x}");
        stand_in.thaw();
        sim.turns_to_rest();
        assert_eq!(heard(&stand_in), PUTS, "CONTROL seed {seed:#x}: none since");
        let began_us = sim.clock().now_us();
        sim.room_again_at(at, began_us + TAKES_AFTER_US);
        closed_beside_a_kept_socket(&sim, &engine, at, 0, || {});
        let took_us = sim.clock().now_us() - began_us;
        assert!(
            (TAKES_AFTER_US..=TAKES_AFTER_US + ROUND_TRIP_MS * 1_000).contains(&took_us),
            "seed {seed:#x}: the close took {took_us} us"
        );
    });
}

/// How long, in milliseconds, the close of a session under the policy `states` leaves of its config's
/// took beside a peer that read all and holds its socket, as zenoh-pico's does.
#[cfg(feature = "query")]
fn closed_beside_a_peer_that_read_all(states: impl Fn(&mut SessionPolicy)) -> u64 {
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (stand_in, engine, at) = behind_under(&sim, PICO, states);
    stand_in.thaw();
    sim.turns_to_rest();
    let took_ms = closed_beside_a_kept_socket(&sim, &engine, at, 0, || {});
    assert_eq!(heard(&stand_in), PUTS, "CONTROL");
    took_ms
}

/// A session that waits alone (`close-confirm` `wait`) asks the peer nothing, as zenoh-pico's, so one
/// that read all and holds its socket is waited for for the linger, as one that says nothing: under
/// whichever value the build's sessions state nothing for.
/// Turned red by a question asked under either value (`SessionLinkActions::end_question`).
#[cfg(feature = "query")]
#[test]
fn a_close_that_waits_alone_beside_such_a_peer_takes_its_linger() {
    let took_ms = closed_beside_a_peer_that_read_all(|policy| {
        policy
            .select_close_confirm(wz_session_core::policy::CloseConfirm::Wait)
            .expect("a host build allows every value");
    });
    assert_eq!(took_ms * 1_000, LINGER_US);
}

/// A session that states nothing of `close-confirm` closes as its build says: after the linger, as
/// zenoh-pico's, where that is `wait`, and at the peer's answer where it is `query`.
/// Turned red by a close that asks, or waits alone, whatever its session's policy says
/// (`SessionLinkActions::asks_at_end`).
#[cfg(feature = "query")]
#[test]
fn a_close_with_nothing_stated_ends_as_its_build_says() {
    let took_ms = closed_beside_a_peer_that_read_all(|_| {});
    let build = wz_session_core::policy::CloseConfirm::default();
    let asks = build == wz_session_core::policy::CloseConfirm::Query;
    if cfg!(feature = "close-tells-peers") && asks {
        assert!(took_ms <= ROUND_TRIP_MS, "the close took {took_ms} ms");
    } else {
        assert_eq!(took_ms * 1_000, LINGER_US, "{build:?}");
    }
}

/// The close of a session waits for no peer whose link carried none of the program's messages, and asks
/// it nothing, whatever `close-confirm` says: there is nothing of the program's the peer may not have
/// read. The link carried the session's own end of its declarations, which is the CONTROL. A peer told a
/// subscriber of the program's is waited for.
/// Turned red by a close that waits for every peer that keeps its socket
/// (`SessionLinkActions::carried_for_the_program`), one that takes the session's own end for a message
/// of the program's, or one that takes a declaration for the session's.
#[cfg(all(feature = "close-tells-peers", feature = "query", wz_initial_final))]
#[test]
fn a_close_waits_for_no_peer_it_carried_nothing_of_the_programs_to() {
    use wz_session_core::policy::CloseConfirm;
    for confirm in [CloseConfirm::Wait, CloseConfirm::Query] {
        for declares in [false, true] {
            let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
            let (stand_in, engine, at) = beside_under(&sim, PICO, |policy| {
                policy
                    .select_close_confirm(confirm)
                    .expect("a host build allows every value");
            });
            if declares {
                engine
                    .declare_entity_on_wire(
                        KEY,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::subscriber(
                            Locality::Any,
                            wz_capi_port::SubscriberSink::shared(
                                |_: &wz_session_core::sink::SampleRef<'_>| {},
                            ),
                        ),
                    )
                    .expect("a session with ids left declares");
            }
            sim.turns_to_rest();
            let ends = stand_in.seen(|s| s.interest_finals.len());
            assert_eq!(ends, 1, "CONTROL {confirm:?}");
            let asked = stand_in.seen(|s| s.request_wire.len());
            let took_ms = closed_beside_a_kept_socket(&sim, &engine, at, 0, || {});
            sim.turns_to_rest();
            let asks = stand_in.seen(|s| s.request_wire.len()) - asked;
            match (declares, confirm) {
                (false, _) => {
                    assert!(took_ms <= ROUND_TRIP_MS, "{confirm:?}: {took_ms} ms");
                    assert_eq!(asks, 0, "{confirm:?}");
                }
                (true, CloseConfirm::Wait) => assert_eq!(took_ms * 1_000, LINGER_US),
                (true, _) => {
                    assert!(took_ms <= ROUND_TRIP_MS, "{took_ms} ms");
                    assert_eq!(asks, 1);
                }
            }
        }
    }
}

/// A peer whose queryables hold every query they were handed, one of them on every key, answers what
/// the close asks at once: its key is no queryable's, so the answer waits for none of them. The
/// CONTROL is the queries the queryables hold, those of the session's gets and no other.
/// Turned red by a question asked on a key that `**` meets (`wz_root::CLOSE_KEY`), which the peer's
/// program is handed and answers when it likes.
#[cfg(all(
    feature = "close-tells-peers",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_question_of_the_close_reaches_no_queryable_and_waits_for_none() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
    use wz_session_core::query_parts::QueryAsk;
    const HELD: usize = 4;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.reset_takes_unread();
        let listens = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{LISTENS_AT}")]);
        let mut policy = crate::engine::resolve_policy(&listens);
        asking(&mut policy);
        let engine = sim
            .open_ip_keyed(SESSION_HOST, listens, policy, crate::OpenKeyIds::none())
            .expect("the session opens");
        let turned = sim.beside(&engine);
        let dials = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![format!("tcp/{LISTENS_AT}")]);
        let peer = sim.open_ip_on(PEER_HOST, dials);
        let kept: Arc<Mutex<Vec<String>>> = Arc::default();
        for key in ["**", "**/close", "*/close", "demo/late/*"] {
            let into = Arc::clone(&kept);
            super::queryable::declare(&peer, key, move |peer, query, row| {
                let _ = peer.keep_query(row).expect("room to keep the query");
                into.lock().unwrap().push(query.keyexpr.to_owned());
            });
        }
        let _beside = sim.beside(&peer);
        sim.turns_to_rest();
        drop(turned);
        let wire = WireKey::literal();
        for n in 0..HELD {
            let key = format!("demo/late/{n}");
            let order = GetOrder::plain(&key, &wire, GetOf::Query(QueryAsk::PLAIN));
            engine
                .issue_get(&order, None, ReplyCallback::shared(|_| {}))
                .expect("a get the link carries");
        }
        sim.rest(&engine);
        let held = kept.lock().unwrap().len();
        assert!(held >= HELD, "CONTROL seed {seed:#x}: {held} held");
        let at = sim
            .dialled_from(PEER_HOST, LISTENS_AT)
            .expect("the peer's stream");
        let took_ms = closed_beside_a_kept_socket(&sim, &engine, at, 0, || {});
        assert!(
            took_ms <= ROUND_TRIP_MS,
            "seed {seed:#x}: the close took {took_ms} ms"
        );
        let asked = kept.lock().unwrap();
        assert_eq!(asked.len(), held, "seed {seed:#x}: {asked:?}");
    });
}
