// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that takes nothing is waited for once: the answers the session owes it and the puts made
//! to it are bounded by the one rest of that peer, whichever of them finds it over, and each is
//! waited for whole again once the peer took more.

use std::net::SocketAddr;
use std::sync::Arc;

#[cfg(wz_behind_waiters)]
use wz_capi_port::SessionDrive;
use wz_capi_port::{FanoutError, QueryRow, WireKey};
use wz_host_sync::Mutex;
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::sample::QosLevel;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::WhatAmI;

use super::super::sim::{each_seed, IpEngine, Sim, StandIn, SESSION_HOST, STAND_IN_AT};
use super::super::{config_zid, listened, CatchAll, Command, ROUTER_LEASE_MS, ROUTER_ZID};
use super::{declare, heard_of, lowered, reply_own, Quota};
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
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xfb),
                ..asks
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

/// The rows of the sessions below: what their ends owed fill in a few queries.
const ROWS: usize = 8;

/// A session of [`ROWS`] rows kept past an expiry, linked to a peer that takes nothing from here
/// on: every query handed to its callback, which keeps the first `keeps` and answers the others.
struct Filled {
    sim: Sim,
    peer: StandIn,
    /// Where the peer's end of the link is.
    at: SocketAddr,
    engine: EngineHold<IpEngine>,
    handed: Arc<Mutex<Vec<u32>>>,
    kept: Arc<Mutex<Vec<QueryRow>>>,
    /// The queries the peer asked.
    asked: Vec<u32>,
}

impl Filled {
    /// Over a link the session dials, or, where it `listens`, over one its peer dials; its program
    /// answers with no reply the queries of the numbers that are `silent`, ended alone.
    fn open(
        seed: u64,
        keeps: usize,
        listens: bool,
        silent: impl Fn(u32) -> bool + Send + Sync + 'static,
    ) -> Self {
        let sim = Sim::new(seed);
        let dialled = (!listens).then(|| sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held));
        let (dials, port) = if listens {
            (None, Some(format!("tcp/{SESSION_HOST}:0")))
        } else {
            (Some(format!("tcp/{STAND_IN_AT}")), None)
        };
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    // Past every span of the tests: the peer hears nothing while it reads nothing.
                    lease_ms: 100 * ROUTER_LEASE_MS,
                    tx_queue: TxQueueConf {
                        sizes: [1; Priority::NUM],
                        wait_before_close_us: WAIT_US,
                        no_progress_us: None,
                        expiry_keeps_session: true,
                        ..config.tx_queue
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xfc),
                    ..asks
                })
                .with(|config| CoopConfig {
                    whatami: if listens {
                        WhatAmI::Peer
                    } else {
                        config.whatami
                    },
                    ..config
                })
                .under(lowered(|l| {
                    l.select_max_pending_finals(Quota::at_most(ROWS))
                }))
                .dial(dials)
                .listen(port),
        );
        let handed: Arc<Mutex<Vec<u32>>> = Arc::default();
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let (into, slot) = (handed.clone(), kept.clone());
        declare(&engine, "demo/stopped/**", move |engine, query, row| {
            let nth = {
                let mut handed = into.lock();
                handed.push(row.rid);
                handed.len()
            };
            if nth <= keeps {
                let row = engine.keep_query(row).expect("room to keep the query");
                slot.lock().extend(row);
            } else if !silent(row.rid) {
                // A reply past its wait is refused.
                let _ = reply_own(engine, query, row, &[0x5a; 300]);
            }
        });
        let (peer, at) = dialled.map_or_else(
            || {
                let port = listened(&engine).pop().expect("one port is bound");
                let port = port
                    .trim_start_matches("tcp/")
                    .parse()
                    .expect("its address");
                let host = STAND_IN_AT.ip();
                let peer = sim.tcp_stand_in_dialling_with(
                    host,
                    port,
                    ROUTER_ZID,
                    WhatAmI::Peer,
                    CatchAll::Held,
                );
                let at = sim.dialled_from(host, port).expect("the peer dials");
                (peer, at)
            },
            |peer| (peer, STAND_IN_AT),
        );
        sim.steps_until(&engine, 0, "the peer to see the queryable", || {
            peer.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(at);
        Self {
            sim,
            at,
            peer,
            engine,
            handed,
            kept,
            asked: Vec::new(),
        }
    }

    /// The query `rid` comes, and is read or left where the link holds it.
    fn ask(&mut self, rid: u32) {
        asks(&self.peer, rid);
        self.sim.turn();
        self.asked.push(rid);
        self.sim
            .steps_until(&self.engine, 0, "the query to be read or left", || {
                self.sim.waiting_for_the_session() == 0 || self.engine.reads_stopped_for_room()
            });
    }

    /// The program lets go of `many` of the queries it keeps, the first kept first.
    fn let_go(&self, many: usize) {
        let gone: Vec<QueryRow> = self.kept.lock().drain(..many).collect();
        for row in gone {
            self.engine.release_query(row);
        }
    }

    /// The session is stepped for `us` of its clock.
    fn pass(&self, us: u64) {
        let clock = self.sim.clock();
        let from_us = clock.now_us();
        self.sim
            .steps_with_time(&self.engine, STEP_MS, "a pause", || {
                clock.now_us() - from_us >= us
            });
    }

    /// How often each query asked was ended, in the order asked.
    fn ends(&self) -> Vec<usize> {
        let ends = |&rid: &u32| heard_of(&self.peer, rid).2;
        self.asked.iter().map(ends).collect()
    }

    /// The peer takes what it is sent again: each query it asked is handed, in the order asked, or
    /// refused, and each ends once.
    fn ends_each(&self, of: &str) {
        self.sim.give_room(self.at);
        self.sim.rest(&self.engine);
        assert_eq!(
            self.ends(),
            vec![1; self.asked.len()],
            "each ends once, {of}"
        );
        let handed = self.handed.lock().clone();
        let mut in_order = self.asked.iter();
        assert!(
            handed.iter().all(|rid| in_order.any(|asked| asked == rid)),
            "handed {handed:?} in the order asked, {of}"
        );
        assert_eq!(
            handed.len() as u64 + self.engine.queries_refused(),
            self.asked.len() as u64,
            "each handed or refused, {of}"
        );
        assert_eq!(self.engine.faces_up(), 1, "the link stays up, {of}");
    }
}

/// While its peer takes nothing, the ends the session owes it fill every row, their wait spent. The
/// queries that come then, one or more than a read's run of them, are handed as those before them
/// were, and each ends once the peer reads: whether they came before the wait was spent, after it, or
/// after the peer read again, and whether the rows were short of full, full, or filled many times
/// over. The CONTROL is that the peer hears no end while it takes nothing. Turned red by an end let
/// go of once its wait is spent (`Session::write_owed`), or by a query refused for the rows that ends
/// alone hold (`wz_session_core::query_rows::FinalHolds::arrive_answering`).
#[test]
fn queries_behind_more_ends_than_the_rows_hold_are_handed_and_each_ends() {
    each_seed(|seed| {
        for before in [ROWS - 1, ROWS, ROWS + 1, 5 * ROWS] {
            for behind in [1, 40] {
                for (spent, reads_first) in [(true, false), (false, false), (true, true)] {
                    let of = format!(
                        "{before} before, {behind} behind, wait spent {spent}, reads first \
                         {reads_first}, seed {seed:#x}"
                    );
                    let mut filled = Filled::open(seed, 0, false, |_| false);
                    for rid in 1..=before as u32 {
                        filled.ask(rid);
                    }
                    if spent {
                        filled.pass(2 * WAIT_US);
                    }
                    assert_eq!(filled.ends(), vec![0; before], "CONTROL: {of}");
                    if reads_first {
                        filled.sim.give_room(filled.at);
                    }
                    for nth in 0..behind {
                        filled.ask((before + 1 + nth) as u32);
                    }
                    if !reads_first {
                        filled.pass(2 * WAIT_US);
                    }
                    filled.ends_each(&of);
                    assert_eq!(filled.engine.queries_refused(), 0, "each is handed, {of}");
                }
            }
        }
    });
}

/// While its peer takes nothing and the ends of queries far apart in number fill every row, their
/// wait spent, a query numbered next behind one of them, next before one or next to none is handed or
/// refused, and ends once as the peer reads, whichever of the three came first and however many come
/// behind it. The CONTROL is that every row's end is owed. Turned red by a refused query's end let go
/// of where no row takes it (`Session::write_owed`).
#[test]
fn a_query_behind_ends_that_do_not_follow_one_another_still_ends() {
    /// The first is 10, and each is as far from the next.
    const APART: u32 = 10;
    let next_to = [2 * APART + 1, APART - 1, 3 * APART + 5];
    each_seed(|seed| {
        for first in 0..next_to.len() {
            for behind in [0, 12] {
                let of = format!("the {first}th first, {behind} behind, seed {seed:#x}");
                let mut filled = Filled::open(seed, 0, false, |_| false);
                for nth in 1..=ROWS as u32 {
                    filled.ask(nth * APART);
                }
                filled.pass(2 * WAIT_US);
                assert_eq!(filled.ends(), vec![0; ROWS], "CONTROL: {of}");
                for nth in 0..next_to.len() {
                    filled.ask(next_to[(first + nth) % next_to.len()]);
                    filled.pass(2 * WAIT_US);
                }
                for nth in 0..behind {
                    filled.ask(1_000 + nth);
                }
                filled.pass(2 * WAIT_US);
                filled.ends_each(&of);
            }
        }
    });
}

/// While its peer takes nothing, the read goes on over queries whose answers were cut and queries whose
/// answers are whole, asked one and one, many times the rows where their numbers follow one another and
/// some times where they lie a few apart, as a row says how each of a few numbers ends: each is handed or refused, and ends once as the peer reads, no whole answer said to be cut and
/// no cut one said to be whole. The CONTROL is that the peer hears no end while it takes nothing.
/// Turned red by ends that share a row only where they are alike
/// (`wz_session_core::query_rows::FinalHolds::join_ends`), or by a last row a query takes from the ends
/// of those refused behind it (`FinalHolds::arrive_answering`).
#[test]
fn a_read_goes_on_over_ends_of_every_kind() {
    each_seed(|seed| {
        for (apart, times) in [(1, 12), (2, 4), (3, 2)] {
            let of = format!("{apart} apart, seed {seed:#x}");
            let mut filled = Filled::open(seed, 0, false, move |rid| (rid - 1) / apart % 2 == 0);
            for nth in 0..times * ROWS as u32 {
                filled.ask(1 + nth * apart);
                if nth == 1 {
                    filled.pass(2 * WAIT_US);
                }
            }
            filled.pass(2 * WAIT_US);
            assert_eq!(filled.ends(), vec![0; filled.asked.len()], "CONTROL: {of}");
            assert!(!filled.engine.reads_stopped_for_room(), "{of}");
            assert_eq!(filled.sim.waiting_for_the_session(), 0, "all read, {of}");
            filled.ends_each(&of);
            let handed = filled.handed.lock().clone();
            for (nth, rid) in filled.asked.iter().enumerate() {
                let (replies, errs, _) = heard_of(&filled.peer, *rid);
                let whole = nth % 2 == 0 && handed.contains(rid);
                assert_eq!(replies + errs == 0, whole, "query {rid}, {of}");
            }
        }
    });
}

/// While its peer takes nothing and the program keeps the query of every row, a query is refused, and
/// those behind it wait where the link holds them for as long as that stands, many leases of a peer
/// that lives: the link stays up. Once the program lets two of its queries go the read goes on, though
/// the peer takes nothing still, and each query is refused and ends once the peer reads. The CONTROL
/// is the read of a session whose program leaves a row to the query being answered and one to the ends
/// of each kind, which does not stay stopped. Turned red by a refused query's end let go of once its wait is spent
/// (`Session::write_owed`), by a read no row that came free starts again (`Session::owed_until`), or
/// by a lease that ends the link meanwhile.
#[cfg(wz_runtime_link_owes)]
#[test]
fn queries_wait_unread_only_while_the_program_keeps_every_row() {
    /// The queries behind those the program keeps.
    const BEHIND: u32 = 12;
    each_seed(|seed| {
        for keeps in [ROWS - 3, ROWS] {
            let of = format!("{keeps} kept, seed {seed:#x}");
            let mut filled = Filled::open(seed, keeps, false, |_| false);
            for rid in 1..=keeps as u32 {
                filled.ask(rid);
            }
            let full = keeps == ROWS;
            if full {
                filled.ask(100);
            }
            filled.pass(2 * WAIT_US);
            for nth in 1..=BEHIND {
                filled.ask(100 + nth);
            }
            let clock = filled.sim.clock();
            let from_us = clock.now_us();
            filled
                .sim
                .steps_with_time(&filled.engine, 500, "three leases of the peer", || {
                    clock.now_us() - from_us >= 3 * ROUTER_LEASE_MS * 1_000
                });
            assert_eq!(filled.engine.faces_up(), 1, "{of}");
            let stopped = filled.engine.reads_stopped_for_room();
            assert_eq!(stopped, full, "{of}");
            if full {
                assert!(
                    filled.sim.waiting_for_the_session() > 0,
                    "left unread, {of}"
                );
                assert_eq!(filled.engine.queries_refused(), 1, "{of}");
                filled.let_go(2);
                filled.pass(2 * WAIT_US);
                assert!(!filled.engine.reads_stopped_for_room(), "{of}");
            }
            // What came as the clock last moved is read with no more of it.
            filled
                .sim
                .steps_until(&filled.engine, 0, "each to be read", || {
                    filled.sim.waiting_for_the_session() == 0
                });
            let left = filled.kept.lock().len();
            filled.let_go(left);
            filled.ends_each(&of);
        }
    });
}

/// The queries a link's read took while its peer takes nothing are handed in the order they came once
/// the link ends, by its peer's Close or by the end of what its peer sends, before the program is told
/// that the link went, and take none of the clock: nothing they are answered waits for a link that is over.
/// The puts between them are heard in their order. The CONTROL is that they were read and not handed
/// while the link stood. Turned red by a query kept that goes with its link
/// (`Session::row_turn`), by one refused a row that the ends of the link gone hold
/// (`DirectSink::hand_kept`), or by a look at the link's life before them.
#[cfg(feature = "connectivity")]
#[test]
fn queries_read_before_their_links_end_are_handed_before_it_is_told() {
    queries_kept_as_their_link_ends(false);
}

/// [`queries_read_before_their_links_end_are_handed_before_it_is_told`], of queries the program makes
/// no reply to: the first one's end alone has no room, and holds the others back.
#[cfg(feature = "connectivity")]
#[test]
fn queries_behind_an_end_alone_are_handed_before_their_links_end_is_told() {
    queries_kept_as_their_link_ends(true);
}

/// The queries kept behind the first as their link ends, the program making no reply where `silent`.
#[cfg(feature = "connectivity")]
fn queries_kept_as_their_link_ends(silent: bool) {
    use wz_capi_port::{ListenerAsk, SessionApi, SubscriberSink};
    use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
    use wz_session_core::sink::SampleRef;
    /// The queries behind the first, whose answer the link has no room for: more than the rows.
    const BEHIND: u32 = 5 * ROWS as u32;
    static NUMBERS: [u8; 64] = {
        let mut numbers = [0; 64];
        let mut at = 0;
        while at < numbers.len() {
            numbers[at] = at as u8;
            at += 1;
        }
        numbers
    };
    each_seed(|seed| {
        for case in 0..4 {
            let [closes, listens] = [1, 2].map(|bit| case & bit != 0);
            let of = format!(
                "its peer closes {closes}, no reply {silent}, its peer dials {listens}, seed \
                 {seed:#x}"
            );
            let mut filled = Filled::open(seed, 0, listens, move |_| silent);
            let own = if listens {
                let port = listened(&filled.engine).pop().expect("one port is bound");
                port.trim_start_matches("tcp/")
                    .parse()
                    .expect("its address")
            } else {
                let own = filled.sim.dialled_from(SESSION_HOST, STAND_IN_AT);
                own.expect("the session dials")
            };
            let puts: Arc<Mutex<Vec<u32>>> = Arc::default();
            let into = Arc::clone(&puts);
            filled
                .engine
                .declare_entity_on_wire(
                    "demo/numbered",
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().push(sample.payload[0].into());
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            let told: Arc<Mutex<Vec<usize>>> = Arc::default();
            let (into, handed) = (Arc::clone(&told), Arc::clone(&filled.handed));
            SessionApi::watch_faces(
                &*filled.engine,
                FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                    if kind.of_face() && !kind.is_arrival() {
                        into.lock().push(handed.lock().len());
                    }
                })),
            )
            .expect("an open session watches its faces");
            filled.ask(1);
            for rid in 2..=1 + BEHIND {
                let number = rid as usize;
                asks(&filled.peer, rid);
                filled.peer.push("demo/numbered", &NUMBERS[number..=number]);
            }
            filled.sim.turn();
            filled
                .sim
                .steps_until(&filled.engine, 0, "each to be read", || {
                    filled.sim.waiting_for_the_session() == 0
                });
            assert_eq!(*filled.handed.lock(), [1], "CONTROL: {of}");
            let from_us = filled.sim.clock().now_us();
            if closes {
                filled.peer.send(Command::Close);
                filled.sim.turn();
            }
            // The session reads its peer's end and is told by no write that failed.
            filled.sim.end_sends_to(own);
            // A session that dialled its one link is over with it.
            if listens {
                filled
                    .sim
                    .steps_until(&filled.engine, 0, "the link's end to be told", || {
                        !told.lock().is_empty()
                    });
            } else {
                filled
                    .sim
                    .steps_until_closed(&filled.engine, "the session's one link to end");
            }
            let all = Vec::from_iter(1..=1 + BEHIND);
            assert_eq!(*filled.handed.lock(), all, "each in order, {of}");
            assert_eq!(*puts.lock(), all[1..], "each put, {of}");
            assert_eq!(*told.lock(), [all.len()], "the end last, {of}");
            assert_eq!(filled.engine.queries_refused(), 0, "{of}");
            assert_eq!(filled.sim.clock().now_us(), from_us, "no wait, {of}");
        }
    });
}

/// Two sessions that each ask the other many gets at once, some answered with a long reply, some with
/// none and some by a queryable of the asker's own, so the queries of a link that end alike lie apart
/// in number, many times the rows a session has for them: each reads on while its peer owes it, so
/// both links stay up and each get ends once. The CONTROL is that answers were refused for want of
/// room, and that the link stands with rows enough for the ends. Turned red by a read that stops at an
/// end no row has a place for (`wz_session_core::query_rows::FinalHolds::keep_end`): both stop,
/// neither's stream moves, and the lease ends the link of two that live.
#[cfg(all(feature = "query", feature = "queryable", feature = "local-queryable"))]
#[test]
fn two_sessions_that_ask_each_other_for_answers_of_every_kind_keep_their_link() {
    use super::super::get::{ask, remote_get};
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::query_mode::ConsolidationMode;
    /// The most a stream end holds unread.
    const WINDOW: usize = 16_384;
    /// The gets each session asks at once, those it answers itself among them.
    const GETS: usize = 240;
    /// The lease of each session, many of its waits for room.
    const LEASE_MS: u64 = 2_000;
    each_seed(|seed| {
        for rows in [8 * ROWS, ROWS] {
            let sim = Sim::new(seed);
            sim.bound_streams(WINDOW);
            let open = |last: u8, id: u8, dial: Option<String>, node: &str| {
                let at = std::net::Ipv4Addr::new(10, 0, 0, last);
                let engine = sim.open_ip_on(
                    at.into(),
                    super::super::client_config()
                        .with(|config| CoopConfig {
                            whatami: WhatAmI::Peer,
                            // Well inside a get's own bound.
                            lease_ms: LEASE_MS,
                            tx_queue: TxQueueConf {
                                wait_before_close_us: WAIT_US,
                                no_progress_us: None,
                                expiry_keeps_session: true,
                                ..config.tx_queue
                            },
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(id),
                            ..asks
                        })
                        .under(lowered(|l| {
                            l.select_max_pending_finals(Quota::at_most(rows))
                        }))
                        .dial(dial)
                        .listen(vec![format!("tcp/{at}:0")]),
                );
                declare(
                    &engine,
                    &format!("demo/{node}/said"),
                    |engine, query, row| {
                        let _ = reply_own(engine, query, row, &[0x5a; 768]);
                    },
                );
                declare(&engine, &format!("demo/{node}/silent"), |_, _, _| {});
                let own = wz_capi_port::ListenerAsk::queryable(
                    Locality::SessionLocal,
                    false,
                    false,
                    wz_capi_port::QueryableSink::shared(|_, _, _| {}),
                );
                engine
                    .declare_entity_on_wire(
                        &format!("demo/{node}/own"),
                        WireKey::literal(),
                        None,
                        own,
                    )
                    .expect("the session's own queryable is declared");
                // Read while a callback runs, so none waits for its link's room.
                let other = super::give_another_link(&sim, &engine, last);
                (sim.hand(engine), other)
            };
            let (a, _beside_a) = open(2, 0xa5, None, "a");
            let a_at = listened(&a).pop().expect("one port is bound");
            let (b, _beside_b) = open(3, 0xb6, Some(a_at), "b");
            sim.turns_until("each session to hold its faces", || {
                a.faces_up() == 2 && b.faces_up() == 2
            });
            sim.turns_to_rest();
            let far = remote_get().with_consolidation(ConsolidationMode::None);
            let mut own = far.clone();
            own.allowed_destination = Locality::SessionLocal;
            let mut legs = Vec::new();
            for nth in 0..GETS {
                for (asker, here, there) in [(&a, "a", "b"), (&b, "b", "a")] {
                    let (key, opts) = match nth % 4 {
                        0 | 3 => (format!("demo/{there}/said"), &far),
                        1 => (format!("demo/{there}/silent"), &far),
                        _ => (format!("demo/{here}/own"), &own),
                    };
                    let (asked, leg) = ask(&**asker, &key, opts, None);
                    asked.expect("the get is asked");
                    legs.push(leg);
                }
            }
            sim.turns_with_time(20, "every get to end", || {
                legs.iter().all(|leg| leg.lock().unwrap().ended)
            });
            let of = format!(
            "{} us, stopped {:?}, waiting {}, expired {:?}, refused {:?}, {rows} rows, seed {seed:#x}",
            sim.clock().now_us(),
            [&a, &b].map(|node| node.reads_stopped_for_room()),
            sim.waiting_for_the_session(),
            [&a, &b].map(|node| node.answers_expired()),
            [&a, &b].map(|node| node.queries_refused()),
        );
            assert_eq!(
                (a.faces_up(), b.faces_up()),
                (2, 2),
                "both links stay up, {of}"
            );
            let whole = legs
                .iter()
                .filter(|leg| {
                    let leg = leg.lock().unwrap();
                    leg.replies.iter().any(|reply| reply.2.len() == 768)
                })
                .count();
            assert!(whole < GETS, "CONTROL: {whole} answers went, {of}");
        }
    });
}

/// A peer asks many queries, each with a small put behind it in a frame of its own, and takes none of
/// the answers until it asked them all, or until the session reads no more of them; and reads then, at
/// once or once the wait for its room is long over. Read at once, no query is handed to the program
/// before the answers to those before it left, so each is answered whole, in the order asked, and the end
/// of one goes before the reply to the next. Read late, the queries that waited were handed with the link
/// as full as before: they are handed in the order asked and each ends once, with its one reply, or with
/// an Err where that reply was refused. Nothing is said then of the order between two queries' answers.
/// The CONTROL is that some query waits while the peer takes nothing, and that some reply is refused
/// where it is late. Turned red by a query handed before the wait for room is spent
/// (`owed::Debts::requests_wait`), or by a refused reply whose get ends with no Err.
#[test]
fn every_query_of_a_peer_that_reads_late_is_handed_in_order_and_ends_once() {
    /// As many as any queue between the two could hide.
    const ASKED_IN_ALL: u32 = 5_000;
    const REPLY: usize = 1_500;
    for late_us in [0, 3 * WAIT_US] {
        let seed = 0x5eed;
        let of = format!("read {late_us} us late");
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    lease_ms: 100 * ROUTER_LEASE_MS,
                    tx_queue: TxQueueConf {
                        wait_before_close_us: WAIT_US,
                        no_progress_us: None,
                        expiry_keeps_session: true,
                        ..config.tx_queue
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xfd),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let refused: Arc<Mutex<Vec<u32>>> = Arc::default();
        let handed: Arc<Mutex<Vec<u32>>> = Arc::default();
        let (into, asked) = (refused.clone(), handed.clone());
        declare(&engine, "demo/stopped/**", move |engine, query, row| {
            asked.lock().push(row.rid);
            if reply_own(engine, query, row, &[0x5a; REPLY]).is_err() {
                into.lock().push(row.rid);
            }
        });
        sim.steps_until(&engine, 0, "the peer to see the queryable", || {
            peer.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        let ask = |rid| {
            asks(&peer, rid);
            peer.send(Command::Push("demo/seen", b"put"));
            sim.turn();
        };
        let mut rid = 0;
        while rid < ASKED_IN_ALL {
            rid += 1;
            ask(rid);
            sim.steps_until(&engine, 0, "the query to be read or left", || {
                sim.waiting_for_the_session() == 0
                    || engine.reads_stopped_for_room()
                    || engine.leaves_a_record()
            });
            if engine.reads_stopped_for_room() || engine.leaves_a_record() {
                break;
            }
        }
        let read_to = rid;
        assert!(
            handed.lock().len() < read_to as usize,
            "CONTROL: a query waits of {read_to}, {of}"
        );
        let clock = sim.clock();
        let from_us = clock.now_us();
        sim.steps_with_time(&engine, STEP_MS, "the peer to be late", || {
            clock.now_us() - from_us >= late_us
        });
        let short = refused.lock().clone();
        assert_eq!(short.is_empty(), late_us == 0, "{short:?} refused, {of}");
        sim.give_room(STAND_IN_AT);
        for rid in read_to + 1..=ASKED_IN_ALL {
            ask(rid);
        }
        sim.rest(&engine);
        assert_eq!(*refused.lock(), short, "none refused as it reads, {of}");
        let in_order: Vec<u32> = (1..=ASKED_IN_ALL).collect();
        assert_eq!(*handed.lock(), in_order, "each handed in order, {of}");
        assert_eq!(engine.faces_up(), 1, "the link stays up, {of}");
        if late_us != 0 {
            for rid in 1..=read_to {
                let due = if short.contains(&rid) {
                    (0, 1, 1)
                } else {
                    (1, 0, 1)
                };
                assert_eq!(heard_of(&peer, rid), due, "query {rid}, {of}");
            }
            let finals = peer.seen(|s| s.answers.iter().filter(|kind| **kind == "final").count());
            assert_eq!(finals, ASKED_IN_ALL as usize, "each ends once, {of}");
            continue;
        }
        let heard: Vec<(&str, u32)> = peer.seen(|s| {
            let ids = s.answer_ids.iter().copied();
            s.answers.iter().map(|kind| &**kind).zip(ids).collect()
        });
        let whole: Vec<(&str, u32)> = (1..=ASKED_IN_ALL)
            .flat_map(|rid| [("reply", rid), ("final", rid)])
            .collect();
        let first = heard.iter().zip(&whole).position(|(is, due)| is != due);
        assert_eq!((heard.len(), first), (whole.len(), None), "{of}");
    }
}
