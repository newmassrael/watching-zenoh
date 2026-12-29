// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that takes nothing is waited for once: the answers the session owes it and the puts made
//! to it are bounded by the one rest of that peer, whichever of them finds it over, and each is
//! waited for whole again once the peer took more.

#[cfg(wz_behind_waiters)]
use wz_capi_port::SessionDrive;
use wz_capi_port::{FanoutError, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::sample::QosLevel;
use wz_session_core::session_init_params::TxQueueConf;

use super::super::sim::{each_seed, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::super::{config_zid, CatchAll, Command, ROUTER_ZID};
use super::{declare, heard_of, reply_own};
use crate::{CoopConfig, EngineHold};

/// The session's wait for a peer that takes nothing, well inside its lease.
const WAIT_US: u64 = 200_000;
/// The clock a step moves.
const STEP_MS: u32 = 5;
/// What a wait that is over already may take: a few steps, or a few looks.
const SOON_US: u64 = 4 * STEP_MS as u64 * 1_000;
/// The key of every query.
const ASKED: &str = "demo/stopped/a";

/// A session whose queryable replies once to each query, linked to a peer that holds a subscriber
/// of everything. The session is kept past an expiry where `keeps`, and no stack of the world tells
/// what its peer acknowledged where `uncounted`.
fn answering(seed: u64, keeps: bool, uncounted: bool) -> (Sim, StandIn, EngineHold<IpEngine>) {
    let sim = Sim::new(seed);
    if uncounted {
        sim.count_nothing_of_peers();
    }
    let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let engine = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                zid: config_zid(0xfb),
                tx_queue: TxQueueConf {
                    // The one frame a link of the arena keeps, kept by a lane of its own too.
                    sizes: [1; Priority::NUM],
                    wait_before_close_us: WAIT_US,
                    no_progress_us: None,
                    expiry_keeps_session: keeps,
                    ..config.tx_queue
                },
                ..config
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    // A reply past its wait is refused, and one to a session that closes.
    declare(&engine, "demo/stopped/**", |engine, query, row| {
        let _ = reply_own(engine, query, row, b"one");
    });
    sim.steps_until(&engine, 0, "the peer to see the queryable", || {
        peer.seen(|s| s.declares) >= 1
    });
    sim.rest(&engine);
    (sim, peer, engine)
}

/// The query `rid`, whose answers block, as zenoh-pico's replies always do.
fn asks(peer: &StandIn, rid: u32) {
    let blocking = QosLevel::from_parts(Priority::Data, CongestionControl::Block, false);
    peer.send(Command::QueryOf(rid, ASKED, blocking));
}

/// The clock `engine` is stepped for until `expired` answers of it are past their wait.
fn until_expired(sim: &Sim, engine: &EngineHold<IpEngine>, expired: u64) -> u64 {
    let clock = sim.clock();
    let from_us = clock.now_us();
    sim.steps_with_time(engine, STEP_MS, "an answer's wait to be spent", || {
        engine.answers_expired() >= expired
    });
    clock.now_us() - from_us
}

/// A blocking put by `engine`: what it was answered, and the clock it took.
fn blocking_put(sim: &Sim, engine: &EngineHold<IpEngine>) -> (Result<usize, FanoutError>, u64) {
    let clock = sim.clock();
    let from_us = clock.now_us();
    let answer = engine.publish_on_wire_all(
        "demo/beside",
        &WireKey::literal(),
        b"put",
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Block),
    );
    (answer, clock.now_us() - from_us)
}

/// `engine` owes its peer, which takes nothing, the answers of the query `rid`, their wait begun.
fn owing(sim: &Sim, peer: &StandIn, engine: &EngineHold<IpEngine>, rid: u32) {
    let before = engine.answers_expired();
    sim.withhold_room(STAND_IN_AT);
    asks(peer, rid);
    let mut steps = 0;
    sim.steps_until(engine, 0, "steps with the clock standing still", || {
        steps += 1;
        steps > 20
    });
    assert_eq!(engine.answers_expired(), before, "CONTROL: they wait");
}

/// The answers of a query kept behind a query whose answers spent the wait for a peer that takes
/// nothing wait for nothing more. Once the peer took what it was owed, an answer waits for it whole
/// again. Both hold where the stack counts nothing of its peer. The CONTROL is the first query's
/// wait, whole. Turned red by a wait each answer counts from its own beginning
/// (`Session::owed_until`), or by a rest that outlives what the peer took.
#[test]
fn a_later_answer_to_a_stopped_peer_waits_for_nothing_more() {
    each_seed(|seed| {
        for uncounted in [false, true] {
            let (sim, peer, engine) = answering(seed, true, uncounted);
            for round in 0..2 {
                let of = format!("round {round}, {uncounted}, seed {seed:#x}");
                let (first, later) = (60 + 2 * round, 61 + 2 * round);
                let before = engine.answers_expired();
                sim.withhold_room(STAND_IN_AT);
                asks(&peer, first);
                asks(&peer, later);
                let first_us = until_expired(&sim, &engine, before + 1);
                assert!(
                    (WAIT_US..WAIT_US + SOON_US).contains(&first_us),
                    "CONTROL: {first_us} us, {of}"
                );
                let later_us = until_expired(&sim, &engine, before + 2);
                assert!(later_us <= SOON_US, "{later_us} us, {of}");
                sim.give_room(STAND_IN_AT);
                sim.rest(&engine);
                assert_eq!(
                    [first, later].map(|rid| heard_of(&peer, rid).2),
                    [1, 1],
                    "each query ends, {of}"
                );
            }
        }
    });
}

/// The answers of a query read once a blocking put spent the wait for their peer, which takes
/// nothing, wait for nothing more. The CONTROL is the put's wait, whole. Turned red by a wait for
/// the answers that reads nothing of the put's (`Session::owed_until`).
#[test]
fn an_answer_behind_a_put_that_spent_its_peers_wait_waits_for_nothing_more() {
    each_seed(|seed| {
        for uncounted in [false, true] {
            let of = format!("{uncounted}, seed {seed:#x}");
            let (sim, peer, engine) = answering(seed, true, uncounted);
            sim.withhold_room(STAND_IN_AT);
            asks(&peer, 60);
            sim.turn();
            // The puts that fill the link wait for nothing.
            let (put, put_us) = loop {
                let put = blocking_put(&sim, &engine);
                if put.0.is_err() {
                    break put;
                }
                assert_eq!(put.1, 0, "CONTROL: {of}");
            };
            assert!(
                (WAIT_US..WAIT_US + SOON_US).contains(&put_us),
                "CONTROL: {put_us} us, {put:?}, {of}"
            );
            assert_eq!(engine.answers_expired(), 0, "CONTROL: not read yet, {of}");
            let answer_us = until_expired(&sim, &engine, 1);
            assert!(answer_us <= SOON_US, "{answer_us} us, {of}");
        }
    });
}

/// A blocking put made in the middle of the wait of an answer owed to a peer that takes nothing
/// waits for what is left of it. Turned red by a rest the put counts from its own first look
/// (`Session::progress_left_us`).
#[test]
fn a_put_behind_an_answer_waits_for_what_is_left_of_its_peers_wait() {
    each_seed(|seed| {
        for uncounted in [false, true] {
            let of = format!("{uncounted}, seed {seed:#x}");
            let (sim, peer, engine) = answering(seed, true, uncounted);
            let clock = sim.clock();
            owing(&sim, &peer, &engine, 60);
            let from_us = clock.now_us();
            sim.steps_with_time(&engine, STEP_MS, "half of the wait", || {
                clock.now_us() - from_us >= WAIT_US / 2
            });
            assert_eq!(engine.answers_expired(), 0, "CONTROL: it waits still, {of}");
            let (put, _) = blocking_put(&sim, &engine);
            let waited_us = clock.now_us() - from_us;
            assert!(put.is_err(), "nothing leaves: {put:?}, {of}");
            assert!(
                (WAIT_US..WAIT_US + SOON_US).contains(&waited_us),
                "{waited_us} us since the answer was owed, {of}"
            );
        }
    });
}

/// The wait of an answer on a link that counts nothing of its peer reads the frames the link took under
/// the send place the program's sends number them under, whichever thread makes them. The CONTROL is a
/// put of another thread the link took. Turned red by a read of that count with the place not held
/// (`Session::owed_until`), which the lockset of a debug build stops at.
///
/// The lockset judges the locks each thread takes the count under, whichever came first and however
/// far apart, so one order of the two shows the fault of every order and none is searched. It needs a
/// second thread to take the count, and the put is all of that thread: it alone runs in the model, as
/// the one thread of its run (`simulate`, no preemption), and the session, its answers and their wait
/// are the test's own thread's.
#[cfg(all(feature = "threads", feature = "model"))]
#[test]
fn an_answers_wait_reads_what_the_link_took_under_its_send_place() {
    each_seed(|seed| {
        let (sim, peer, engine) = answering(seed, true, true);
        let beside = engine.clone();
        wz_host_sync::model::simulate(move || {
            let put = beside.publish_on_wire_all(
                "demo/beside",
                &WireKey::literal(),
                b"put",
                &PublishOptions::put().with_locality(Locality::Remote),
            );
            assert!(put.is_ok(), "CONTROL: {put:?}");
        });
        owing(&sim, &peer, &engine, 60);
        let waited_us = until_expired(&sim, &engine, 1);
        assert!(
            (WAIT_US..WAIT_US + SOON_US).contains(&waited_us),
            "{waited_us} us, seed {seed:#x}"
        );
    });
}

/// What became of a session whose answers' wait was found over.
#[cfg(wz_behind_waiters)]
#[derive(Debug, PartialEq)]
struct Settled {
    /// The answers past their wait.
    expired: u64,
    closed: bool,
    /// The first that was told on the link target.
    told: Option<String>,
}

/// Settle the answers of a session whose wait was over before any look at it, by the session's own
/// step or `by_put`, a blocking put of the thread that would step it: what became of it.
#[cfg(wz_behind_waiters)]
fn settled(seed: u64, keeps: bool, by_put: bool) -> Settled {
    use super::super::warnings;
    let of = format!("keeps {keeps}, by a put {by_put}, seed {seed:#x}");
    let (sim, peer, engine) = answering(seed, keeps, false);
    owing(&sim, &peer, &engine, 60);
    sim.clock().advance_ms(WAIT_US / 1_000 + u64::from(STEP_MS));
    warnings::take_of_links();
    assert_eq!(engine.answers_expired(), 0, "CONTROL: none looked, {of}");
    if by_put {
        let (put, put_us) = blocking_put(&sim, &engine);
        assert!(put.is_err(), "nothing leaves: {put:?}, {of}");
        assert!(put_us <= SOON_US, "the put waited {put_us} us, {of}");
    } else {
        sim.steps_until(&engine, 0, "the answers to be settled", || {
            engine.answers_expired() > 0
        });
    }
    let expired = engine.answers_expired();
    let told = warnings::take_of_links().into_iter().next();
    if keeps {
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(heard_of(&peer, 60).2, 1, "the query ends, {of}");
    } else {
        sim.steps_until_closed(&engine, "the policy that closes the session to close it");
    }
    Settled {
        expired,
        closed: SessionDrive::is_closed(&*engine),
        told,
    }
}

/// A blocking put of the thread that reads its session finds the wait of the answers its link owes
/// over, and settles them as the session's read does: as many counted, the session closed or kept by
/// the same policy, and the same told of it. The put itself waits for nothing more. The CONTROL is
/// the read's own settling. Turned red by a put that waits and leaves the answers' wait to a read
/// that does not come (`Session::unread_debts`), or that settles them by a policy of its own.
#[cfg(wz_behind_waiters)]
#[test]
fn a_put_settles_the_answers_it_waits_behind_as_the_read_does() {
    super::super::warnings::keep();
    each_seed(|seed| {
        for (keeps, ends) in [(true, "the session is kept"), (false, "the session closes")] {
            let read = settled(seed, keeps, false);
            assert_eq!((read.expired, read.closed), (1, !keeps), "CONTROL");
            assert!(
                read.told.as_ref().is_some_and(|told| told.ends_with(ends)),
                "CONTROL: {:?}",
                read.told
            );
            assert_eq!(settled(seed, keeps, true), read, "seed {seed:#x}");
        }
    });
}

/// A read asks its link's stack what the peer took as a wait begins and as it ends, and at no step
/// between them: each is a call of the system. The CONTROL is the wait, spent over many steps.
/// Turned red by a wait of the read that asks as a put's does, a few times in its bound
/// (`Session::progress_left_us`).
#[test]
fn a_read_asks_what_its_peer_took_as_a_wait_begins_and_as_it_ends() {
    each_seed(|seed| {
        let (sim, peer, engine) = answering(seed, true, false);
        sim.take_peer_asks();
        owing(&sim, &peer, &engine, 60);
        let waited_us = until_expired(&sim, &engine, 1);
        assert!(waited_us >= WAIT_US, "CONTROL: {waited_us} us");
        assert_eq!(sim.take_peer_asks(), 2, "seed {seed:#x}");
    });
}
