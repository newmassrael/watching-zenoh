// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program held back for an answer and puts behind its Final (`AfterAnswer::putting`): none
//! of it is lost for want of room, on whichever thread the answer ends, whatever its congestion
//! control. A put a link has no room for is told so (`FanoutError::ComesBack`), and one made behind it
//! that it is not begun (`FanoutError::NotBegun`); the program's run comes again once the link has,
//! and the same put goes to the links alone that did not take it.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list, a link with no
//! room one whose room the world withholds, so a wait is read off the clock.

use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::NonNull;
use std::collections::VecDeque;
#[cfg(feature = "listen")]
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{AfterAnswer, Awaited, FanoutError, QueryRow, SessionDrive, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
#[cfg(feature = "listen")]
use wz_session_core::WhatAmI;

// `feature = "query"` as the world bounds its streams there (`Sim::bound_streams`).
#[cfg(all(feature = "listen", feature = "query"))]
mod answers;
mod links;

use super::queryable::declare;
#[cfg(feature = "listen")]
use super::sim::StandIn;
use super::sim::{each_seed, IpEngine, Sim, STAND_IN_AT};
use super::{config_zid, CatchAll, Command, Stated, ROUTER_ZID};
use crate::EngineHold;

/// What the program puts on.
const LIVE: &str = "demo/live";
/// The queryable whose answers it holds its puts for.
const HISTORY: &str = "demo/history";

type Told = Result<usize, FanoutError>;

/// A put of the bytes it is handed, and what it is told.
type Putting = Box<dyn Fn(&[u8]) -> Told>;

/// The bytes of a long payload: some batches of a stand-in's link, and a chain it still rejoins.
const LONG: usize = 3_500;
/// More long puts than a link keeps for its peer.
const MANY: u8 = 24;

/// A program that puts `waits`, oldest first, once an answer is over.
struct Program {
    put: Putting,
    waits: RefCell<VecDeque<Vec<u8>>>,
    /// What each put came to, in the order they were made.
    told: RefCell<Vec<(Vec<u8>, Told)>>,
    /// What the put a run makes behind one that comes back is told.
    behind: RefCell<Vec<Told>>,
    runs: Cell<usize>,
}

impl Program {
    /// One on `engine`, holding `waits`, whose puts ride by `congestion`.
    fn holding(
        engine: &EngineHold<IpEngine>,
        waits: impl IntoIterator<Item = Vec<u8>>,
        congestion: CongestionControl,
    ) -> Self {
        let session = EngineHold::downgrade(engine);
        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion);
        Self {
            put: Box::new(move |payload| match session.upgrade() {
                Some(engine) => {
                    engine.publish_on_wire_all(LIVE, &WireKey::literal(), payload, &options)
                }
                None => Err(FanoutError::LinkLost),
            }),
            waits: RefCell::new(waits.into_iter().collect()),
            told: RefCell::default(),
            behind: RefCell::default(),
            runs: Cell::new(0),
        }
    }

    /// The node that runs it.
    fn node(&self) -> AfterAnswer {
        let context = core::ptr::from_ref(self).cast_mut().cast();
        AfterAnswer::awaiting(Self::run, context, Awaited::Over).putting()
    }

    unsafe extern "C" fn run(context: *mut c_void) {
        // SAFETY: the program of a test, which outlives its session.
        let this = unsafe { &*context.cast::<Self>() };
        this.runs.set(this.runs.get() + 1);
        loop {
            let Some(next) = this.waits.borrow().front().cloned() else {
                return;
            };
            let told = (this.put)(&next);
            this.told.borrow_mut().push((next, told));
            if is_back(&told) {
                let behind = (this.put)(b"behind");
                this.behind.borrow_mut().push(behind);
                return;
            }
            this.waits.borrow_mut().pop_front();
        }
    }

    /// What the puts that ended were told, in their order.
    #[cfg(feature = "listen")]
    fn ended(&self) -> Vec<Told> {
        let told = self.told.borrow();
        let ended = told.iter().filter(|(_, told)| !is_back(told));
        ended.map(|(_, told)| *told).collect()
    }

    /// The puts that came back for room.
    fn came_back(&self) -> usize {
        let told = self.told.borrow();
        let back = told.iter().filter(|(_, told)| is_back(told));
        back.count()
    }

    /// That each put ended as sent, in the order of `waits`, and none was made behind one that came
    /// back.
    fn assert_all_sent(&self, waits: &[Vec<u8>]) {
        let told = self.told.borrow();
        let ended: Vec<_> = told.iter().filter(|(_, told)| !is_back(told)).collect();
        assert!(
            ended.iter().all(|(_, told)| told.is_ok()),
            "refused: {:?}",
            ended.iter().map(|(_, told)| told).collect::<Vec<_>>()
        );
        assert!(
            ended.iter().map(|(payload, _)| payload).eq(waits),
            "each put ends once, in its order"
        );
        let behind = self.behind.borrow();
        assert!(behind
            .iter()
            .all(|told| *told == Err(FanoutError::NotBegun)));
        assert_eq!(behind.len(), self.came_back());
        assert_eq!(self.runs.get(), self.came_back() + 1, "a run for each");
    }
}

/// The session of a test, closed before what its node runs goes, however the test ends: what waits
/// still runs then.
struct Closes<'a>(&'a EngineHold<IpEngine>);

impl Drop for Closes<'_> {
    fn drop(&mut self) {
        SessionDrive::close(&**self.0);
    }
}

/// A put the program's run comes again for, whether or not a link was asked to take it.
fn is_back(told: &Told) -> bool {
    matches!(told, Err(FanoutError::ComesBack | FanoutError::NotBegun))
}

/// `count` payloads of `len` bytes, each told from the others.
fn payloads(count: u8, len: usize) -> Vec<Vec<u8>> {
    (0..count).map(|n| vec![n; len]).collect()
}

type Kept = Arc<Mutex<Option<QueryRow>>>;

/// A queryable of `engine` on [`HISTORY`] that keeps the query it is asked.
fn keeping(engine: &EngineHold<IpEngine>) -> Kept {
    let kept: Kept = Arc::default();
    let slot = kept.clone();
    declare(engine, HISTORY, move |engine, _query, row| {
        *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
    });
    kept
}

/// The query `kept` holds once it came, `node` waiting for the end of its answer.
///
/// # Safety
/// `node` and what it runs outlive the session.
unsafe fn asked(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    kept: &Kept,
    node: &AfterAnswer,
) -> QueryRow {
    sim.steps_until(engine, 0, "the queryable to be asked", || {
        kept.lock().unwrap().is_some()
    });
    sim.rest(engine);
    let row = kept.lock().unwrap().take().expect("the kept query");
    // SAFETY: the caller's.
    assert_eq!(
        unsafe { engine.after_answer(row, NonNull::from(node)) },
        Ok(())
    );
    row
}

/// A session that dialled the stand-in, whose queryable was asked one query it keeps.
struct Dialled {
    sim: Sim,
    router: super::sim::StandIn,
    engine: EngineHold<IpEngine>,
    kept: Kept,
}

impl Dialled {
    fn new(seed: u64) -> Self {
        Self::opened(seed, Sim::open_ip)
    }

    /// [`Self::new`] of the session `open` opens.
    fn opened(seed: u64, open: impl FnOnce(&Sim, Stated) -> EngineHold<IpEngine>) -> Self {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let config = sim
            .config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xf3),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let engine = open(&sim, config);
        let kept = keeping(&engine);
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|seen| seen.declares) >= 1
        });
        router.send(Command::Query(5, HISTORY));
        Self {
            sim,
            router,
            engine,
            kept,
        }
    }

    /// What the router received of the program's puts.
    fn heard(&self) -> Vec<Vec<u8>> {
        heard(&self.router)
    }

    /// Step the session some, its link taking nothing: a link that owes what it has no room for does
    /// not rest.
    fn steps(&self) {
        for _ in 0..8 {
            SessionDrive::step_once(&*self.engine, 0)
                .expect("a session without its read task steps");
            self.sim.turn();
        }
    }
}

/// What `node` received of the program's puts, in the order they came.
fn heard(node: &super::sim::StandIn) -> Vec<Vec<u8>> {
    node.seen(|seen| {
        let live = seen.samples.iter().filter(|(key, _)| key == LIVE);
        live.map(|(_, payload)| payload.clone()).collect()
    })
}

/// The puts held for an answer whose Final took the link's last room wait for the link and go out
/// once it has room, all of them, in order, under both congestion controls: with the answer ended by
/// the program's thread and by the session's reader, which finds the Final gone. No wait is made of
/// the clock's, none is taken for sent while the link has no room, and what a program puts from its thread
/// meanwhile is behind them in a cache's own order, not the session's. Turned red by a put dropped as
/// its congestion control says, by one refused with no run after it, or by one sent twice.
#[test]
fn puts_held_for_an_answer_wait_for_the_links_room_and_go_in_order() {
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            for by_reader in [false, true] {
                let waits = payloads(MANY, LONG);
                let world = Dialled::new(seed);
                let (sim, engine) = (&world.sim, &world.engine);
                let program = Program::holding(engine, waits.clone(), congestion);
                let node = program.node();
                let _closes = Closes(engine);
                // SAFETY: both stand until the session is closed.
                let row = unsafe { asked(sim, engine, &world.kept, &node) };
                if by_reader {
                    sim.withhold_room(STAND_IN_AT);
                    // What the link keeps for its peer is full, so the Final has no room there.
                    let droppable = PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Drop);
                    // The first that waits found it so.
                    let idle = sim.clock().now_us();
                    while sim.clock().now_us() == idle {
                        let _ = engine.publish_on_wire_all(
                            "demo/other",
                            &WireKey::literal(),
                            &[0; 900],
                            &droppable,
                        );
                    }
                }
                let started = sim.clock().now_us();
                if by_reader {
                    engine.release_query(row);
                    world.steps();
                    assert_eq!(program.runs.get(), 0, "CONTROL: the Final waits");
                    sim.cut_the_next_write(STAND_IN_AT, usize::MAX);
                    sim.give_room(STAND_IN_AT);
                    sim.steps_until(engine, 0, "the Final to leave", || program.runs.get() > 0);
                } else {
                    sim.cut_the_next_write(STAND_IN_AT, usize::MAX);
                    engine.release_query(row);
                    assert_eq!(program.runs.get(), 1, "the answer is over");
                }
                world.steps();
                assert!(program.came_back() >= 1, "CONTROL: the link filled");
                let left = program.waits.borrow().len();
                world.steps();
                assert_eq!(program.waits.borrow().len(), left, "none goes with no room");
                sim.give_room(STAND_IN_AT);
                sim.rest(engine);
                program.assert_all_sent(&waits);
                assert!(world.heard() == waits, "{congestion:?} {by_reader}");
                assert_eq!(sim.clock().now_us(), started, "no wait was made");
                assert!(!SessionDrive::is_closed(&**engine));
            }
        }
    });
}

/// A run makes so many puts and no more, its link with room for all of them, and comes again as the session
/// steps: the thread that ended the answer goes on with what it does, and the puts leave in order, each
/// once, with no wait. The CONTROL is that no put of one run is refused twice. Turned red by a run that
/// goes on while its program has something to put, or by one that stops with no run after it.
#[test]
fn a_run_with_more_to_put_leaves_the_thread_it_is_on() {
    const MOST: usize = 16;
    each_seed(|seed| {
        let waits = payloads(MANY + 16, 8);
        let world = Dialled::new(seed);
        let (sim, engine) = (&world.sim, &world.engine);
        let program = Program::holding(engine, waits.clone(), CongestionControl::Block);
        let node = program.node();
        let _closes = Closes(engine);
        // SAFETY: both stand until the session is closed.
        let row = unsafe { asked(sim, engine, &world.kept, &node) };
        let started = sim.clock().now_us();
        let put = || waits.len() - program.waits.borrow().len();
        engine.release_query(row);
        assert_eq!((put(), program.runs.get()), (MOST, 1), "seed {seed}");
        sim.rest(engine);
        assert_eq!(
            program.came_back(),
            2,
            "seed {seed}: 40 puts are three runs"
        );
        program.assert_all_sent(&waits);
        assert!(world.heard() == waits, "seed {seed}");
        assert_eq!(sim.clock().now_us(), started, "no wait was made");
    });
}

/// The query a get of the session's own asks a queryable of its own, kept, `node` waiting for the end of
/// its answer, and what the get comes to.
///
/// # Safety
/// `node` and what it runs outlive the session.
#[cfg(feature = "local-queryable")]
unsafe fn asked_by_itself(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    node: &AfterAnswer,
) -> (QueryRow, Arc<Mutex<super::get::Leg>>) {
    use wz_session_core::query_options::QueryOptions;

    const OWN: &str = "demo/own";
    let kept: Kept = Arc::default();
    let slot = kept.clone();
    super::local_query::declare(
        engine,
        OWN,
        Locality::SessionLocal,
        move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        },
    );
    let to_itself = QueryOptions::get().with_allowed_destination(Locality::SessionLocal);
    let (issued, leg) = super::get::ask(engine, OWN, &to_itself, None);
    assert_eq!(issued, Ok(1));
    // SAFETY: the caller's.
    (unsafe { asked(sim, engine, &kept, node) }, leg)
}

/// The puts held for the answer to the session's own get, over while those of another answer wait for
/// their link's room, go out behind them, once each. The CONTROL is the get, which ended, and no run
/// before the link has room. Turned red by an end only the call that told it knows
/// (`Session::run_answered`), whose puts would wait for the session's close.
#[cfg(feature = "local-queryable")]
#[test]
fn puts_held_for_an_own_get_go_behind_those_that_wait_for_room() {
    use super::sim::SESSION_HOST;

    each_seed(|seed| {
        let world = Dialled::opened(seed, |sim, config| {
            sim.open_delivering_on(SESSION_HOST, config)
        });
        let (sim, engine) = (&world.sim, &world.engine);
        let waits = payloads(MANY, LONG);
        let first = Program::holding(engine, waits.clone(), CongestionControl::Block);
        let own = Program::holding(engine, [b"own".to_vec()], CongestionControl::Block);
        let nodes = [first.node(), own.node()];
        let _closes = Closes(engine);
        // SAFETY: both stand until the session is closed.
        let row = unsafe { asked(sim, engine, &world.kept, &nodes[0]) };
        // SAFETY: as above.
        let (own_row, leg) = unsafe { asked_by_itself(sim, engine, &nodes[1]) };
        sim.cut_the_next_write(STAND_IN_AT, usize::MAX);
        engine.release_query(row);
        assert!(first.came_back() >= 1, "CONTROL: the link filled");
        engine.release_query(own_row);
        assert!(leg.lock().unwrap().ended, "CONTROL: the get is over");
        world.steps();
        assert_eq!(own.runs.get(), 0, "another's turn");
        sim.give_room(STAND_IN_AT);
        sim.rest(engine);
        first.assert_all_sent(&waits);
        own.assert_all_sent(&[b"own".to_vec()]);
        let mut all = waits;
        all.push(b"own".to_vec());
        assert!(world.heard() == all, "in the order of their turns");
    });
}

/// What a run left goes on after the hold of every link's transmit a callback keeps: the callback
/// ends the answer, whose run stops at its most puts, and returns with the hold taken, and the rest
/// is put from the let go on, each once and in order. The CONTROL is that puts were left as the hold was
/// taken. Turned red by a run made under the hold (`Session::run_waiting`), whose puts find every
/// link held by their own thread, or by one no step makes after it (`Session::hold_transmit`).
#[cfg(wz_transmit_hold)]
#[test]
fn puts_left_as_a_callback_keeps_the_hold_go_after_the_let_go() {
    use wz_capi_port::StepRefused;

    /// The queryable whose callback ends the other's answer and keeps the hold.
    const KEEPS: &str = "demo/keeps";
    each_seed(|seed| {
        let waits = payloads(MANY + 16, 8);
        let world = Dialled::new(seed);
        let (sim, engine) = (&world.sim, &world.engine);
        let program = Program::holding(engine, waits.clone(), CongestionControl::Block);
        let node = program.node();
        let _closes = Closes(engine);
        // SAFETY: both stand until the session is closed.
        let row = unsafe { asked(sim, engine, &world.kept, &node) };
        declare(engine, KEEPS, move |engine, _query, _row| {
            engine.release_query(row);
            assert_eq!(SessionDrive::hold_transmit(&**engine, true, 0), Ok(()));
        });
        sim.rest(engine);
        let started = sim.clock().now_us();
        world.router.send(Command::Query(6, KEEPS));
        let refused = (0..1_000).find_map(|_| {
            sim.turn();
            SessionDrive::step_once(&**engine, 0).err()
        });
        assert_eq!(refused, Some(StepRefused::ReadUnderWay), "seed {seed}");
        assert_eq!(program.runs.get(), 1, "seed {seed}: none under the hold");
        assert!(!program.waits.borrow().is_empty(), "CONTROL: puts are left");
        assert_eq!(SessionDrive::hold_transmit(&**engine, false, 0), Ok(()));
        sim.rest(engine);
        program.assert_all_sent(&waits);
        assert!(world.heard() == waits, "seed {seed}");
        assert_eq!(sim.clock().now_us(), started, "no wait was made");
    });
}

/// The puts held for the answer to the session's own get, over while its thread keeps the hold of every
/// link's transmit, go from the let go on, under both congestion controls. The CONTROL is the get, which
/// ended under the hold. Turned red by a run as the end is told (`Session::run_waiting`), whose droppable
/// put is dropped and whose blocking one waits for its own thread, or by an end forgotten with the call
/// that told it (`AnswerWaits::end_told`), whose puts would wait for the session's close.
#[cfg(all(wz_transmit_hold, feature = "local-queryable"))]
#[test]
fn puts_held_for_an_own_get_ended_under_the_hold_go_after_the_let_go() {
    use super::sim::SESSION_HOST;

    each_seed(|seed| {
        for congestion in [CongestionControl::Drop, CongestionControl::Block] {
            let world = Dialled::opened(seed, |sim, config| {
                sim.open_delivering_on(SESSION_HOST, config)
            });
            let (sim, engine) = (&world.sim, &world.engine);
            let waits = [b"own".to_vec()];
            let program = Program::holding(engine, waits.clone(), congestion);
            let node = program.node();
            let _closes = Closes(engine);
            // SAFETY: both stand until the session is closed.
            let (row, leg) = unsafe { asked_by_itself(sim, engine, &node) };
            assert_eq!(SessionDrive::hold_transmit(&**engine, true, 0), Ok(()));
            engine.release_query(row);
            assert!(leg.lock().unwrap().ended, "CONTROL: the get is over");
            assert_eq!(program.runs.get(), 0, "{congestion:?}: under the hold");
            assert_eq!(SessionDrive::hold_transmit(&**engine, false, 0), Ok(()));
            assert_eq!(program.runs.get(), 1, "{congestion:?}: as it lets go");
            sim.rest(engine);
            program.assert_all_sent(&waits);
            assert!(world.heard() == waits, "{congestion:?}, seed {seed}");
        }
    });
}

/// A put of many fragments goes on from the one the link stopped at, each time the link has room
/// again, and arrives whole, once. Turned red by a chain begun again from its first fragment, which
/// never ends on a link that holds less than the put, or by a chain another send of the run cuts.
#[cfg(all(feature = "listen", feature = "query"))]
#[test]
fn a_long_put_goes_on_from_the_fragment_its_link_stopped_at() {
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let waits = payloads(MANY, LONG);
            let world = Dialled::new(seed);
            let (sim, engine) = (&world.sim, &world.engine);
            let program = Program::holding(engine, waits.clone(), congestion);
            let node = program.node();
            let _closes = Closes(engine);
            // SAFETY: both stand until the session is closed.
            let row = unsafe { asked(sim, engine, &world.kept, &node) };
            sim.bound_streams(1_000);
            engine.release_query(row);
            sim.steps_until(engine, 0, "every put to end", || {
                program.waits.borrow().is_empty()
            });
            sim.rest(engine);
            assert!(
                program.came_back() > waits.len(),
                "CONTROL: the link filled"
            );
            program.assert_all_sent(&waits);
            assert!(world.heard() == waits, "{congestion:?}");
        }
    });
}

/// A run that comes again and makes no put leaves the link to the others: what the link kept of the
/// long put is no one's, and the next put of the program goes out whole. Turned red by a kept part
/// that refuses every other sender for good (`Session::leave_puts`).
#[cfg(all(feature = "listen", feature = "query"))]
#[test]
fn a_put_given_up_leaves_its_link_to_the_others() {
    each_seed(|seed| {
        // Chains of three fragments and of four: the link fills inside one of the two.
        for len in [LONG - 1_000, LONG] {
            let waits = payloads(MANY, len);
            let world = Dialled::new(seed);
            let (sim, engine) = (&world.sim, &world.engine);
            let program = Program::holding(engine, waits.clone(), CongestionControl::Block);
            let node = program.node();
            let _closes = Closes(engine);
            // SAFETY: both stand until the session is closed.
            let row = unsafe { asked(sim, engine, &world.kept, &node) };
            sim.bound_streams(1_000);
            engine.release_query(row);
            assert_eq!(program.came_back(), 1, "CONTROL: the link filled");
            let went = waits.len() - program.waits.borrow().len();
            program.waits.borrow_mut().clear();
            sim.steps_until(engine, 0, "the run to come again", || {
                program.runs.get() == 2
            });
            sim.rest(engine);
            let other = Program::holding(engine, [], CongestionControl::Drop);
            assert!((other.put)(b"other").is_ok());
            sim.rest(engine);
            let heard = world.heard();
            assert!(heard[..went] == waits[..went]);
            assert_eq!(heard[went..], [b"other"], "{len}");
        }
    });
}

/// The session's close ends what waits: the run comes once more, each put refused and told so, none
/// left to wait. Turned red by a held put that waits for a link of a closed session, or whose
/// program is told nothing.
#[test]
fn puts_that_wait_as_the_session_closes_are_refused_and_told() {
    each_seed(|seed| {
        let waits = payloads(MANY, LONG);
        let world = Dialled::new(seed);
        let (sim, engine) = (&world.sim, &world.engine);
        let program = Program::holding(engine, waits.clone(), CongestionControl::Block);
        let node = program.node();
        let _closes = Closes(engine);
        // SAFETY: both stand until the session is closed.
        let row = unsafe { asked(sim, engine, &world.kept, &node) };
        sim.cut_the_next_write(STAND_IN_AT, usize::MAX);
        engine.release_query(row);
        assert!(program.came_back() >= 1, "CONTROL: the link filled");
        let left = program.waits.borrow().len();
        assert!(left >= 1);
        SessionDrive::close(&**engine);
        assert!(program.waits.borrow().is_empty(), "none waits");
        let told = program.told.borrow();
        let (_, last) = told.split_at(told.len() - left);
        assert!(
            last.iter().all(|(_, told)| told.is_err() && !is_back(told)),
            "{last:?}"
        );
        assert_eq!(program.runs.get(), 2, "one run as the session closed");
        drop(told);
    });
}

/// A put a subscriber of the session makes as it is handed a put of the run is none of that run's: a
/// link with no room for it drops it by its own congestion control, and it comes back for nothing. So
/// for a run's put handed over as its bytes and for one handed over as its buffer of shared memory. The
/// CONTROL is the run's own put after it, which does come back for that link. Turned red by a put handed
/// to the session's own subscribers once the run was told how it ended.
#[cfg(feature = "local-subscriber")]
#[test]
fn a_put_of_an_own_subscriber_is_none_of_the_run_that_called_it() {
    use super::sim::SESSION_HOST;
    use wz_capi_port::{ListenerAsk, SubscriberSink};
    use wz_session_core::sink::SampleRef;

    const OWN: &str = "demo/own";
    each_seed(|seed| {
        for by_buffer in [false, true] {
            let world = Dialled::opened(seed, |sim, config| {
                sim.open_delivering_on(SESSION_HOST, config)
            });
            let (sim, engine) = (&world.sim, &world.engine);
            let nested: Arc<Mutex<Vec<Told>>> = Arc::default();
            let (told, session) = (nested.clone(), EngineHold::downgrade(engine));
            engine
                .declare_entity_on_wire(
                    OWN,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(
                        Locality::SessionLocal,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            let Some(engine) = session.upgrade() else {
                                return;
                            };
                            let droppable = PublishOptions::put()
                                .with_locality(Locality::Remote)
                                .with_congestion_control(CongestionControl::Drop);
                            let wire = WireKey::literal();
                            for _ in 0..MANY {
                                let sent = engine.publish_on_wire_all(
                                    "demo/other",
                                    &wire,
                                    &[0; LONG],
                                    &droppable,
                                );
                                told.lock().unwrap().push(sent);
                            }
                        }),
                    ),
                )
                .expect("a session with ids left declares");
            let waits: Vec<_> = core::iter::once(b"own".to_vec())
                .chain(payloads(MANY, LONG))
                .collect();
            let mut program = Program::holding(engine, waits.clone(), CongestionControl::Block);
            let (remote, session) = (program.put, EngineHold::downgrade(engine));
            program.put = Box::new(move |payload| {
                if payload != b"own" {
                    return remote(payload);
                }
                let engine = session.upgrade().expect("the session of the run");
                let own = PublishOptions::put().with_locality(Locality::SessionLocal);
                #[cfg(feature = "transport-shm")]
                if by_buffer {
                    use wz_shm_host::shm_buffer::IssuedBuffer;
                    let mut buffer = IssuedBuffer::alloc(3).expect("the host gives a buffer");
                    buffer.write(payload);
                    return engine.publish_shm_on_wire_all(
                        OWN,
                        &WireKey::literal(),
                        IssuedBuffer::into_send_handle(Arc::new(buffer)),
                        &own,
                    );
                }
                let _ = by_buffer;
                engine.publish_on_wire_all(OWN, &WireKey::literal(), payload, &own)
            });
            let node = program.node();
            let _closes = Closes(engine);
            // SAFETY: both stand until the session is closed.
            let row = unsafe { asked(sim, engine, &world.kept, &node) };
            sim.cut_the_next_write(STAND_IN_AT, usize::MAX);
            engine.release_query(row);
            world.steps();
            assert!(program.came_back() >= 1, "CONTROL: the link filled");
            let made = nested.lock().unwrap().clone();
            assert_eq!(made.len(), usize::from(MANY), "handed once");
            assert!(
                !made.iter().any(is_back),
                "by its buffer {by_buffer}, seed {seed:#x}: {made:?}"
            );
            sim.give_room(STAND_IN_AT);
            sim.rest(engine);
            program.assert_all_sent(&waits);
            assert!(world.heard() == waits[1..], "by its buffer {by_buffer}");
        }
    });
}

/// The host whose last number is `last`.
#[cfg(feature = "listen")]
const fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// A listening session, the two nodes that dialled it and where each one's stream is bound, its
/// queryable asked by the second.
#[cfg(feature = "listen")]
fn listening(sim: &Sim) -> (EngineHold<IpEngine>, [(StandIn, SocketAddr); 2], Kept) {
    let to = SocketAddr::new(host(2), 7447);
    let listener = sim.open_ip_on(
        host(2),
        super::client_config()
            .with(|config| crate::CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa3),
                ..asks
            })
            .listen(vec![format!("tcp/{to}")]),
    );
    let kept = keeping(&listener);
    let nodes = [(3, 0xb1), (4, 0xb2)].map(|(last, zid)| {
        let node =
            sim.tcp_stand_in_dialling_with(host(last), to, zid, WhatAmI::Client, CatchAll::Held);
        sim.steps_until(&listener, 0, "the node to see the queryable", || {
            node.seen(|seen| seen.declares) >= 1
        });
        let at = sim.dialled_from(host(last), to).expect("the node dialled");
        (node, at)
    });
    sim.rest(&listener);
    assert_eq!(listener.faces_up(), 2, "CONTROL: both faces");
    nodes[1].0.send(Command::Query(6, HISTORY));
    (listener, nodes, kept)
}

/// A put that one link takes and another has no room for comes back for that one alone: each node
/// receives every put once, in order, the one whose link had room without waiting for the other's of
/// the same put. Turned red by a run that sends its put to every link again, or by one that takes
/// the first link's taking it for the whole.
#[cfg(feature = "listen")]
#[test]
fn a_put_comes_back_for_the_link_alone_that_did_not_take_it() {
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let waits = payloads(MANY, LONG);
            let sim = Sim::new(seed);
            let (engine, [slow, asker], kept) = listening(&sim);
            let program = Program::holding(&engine, waits.clone(), congestion);
            let node = program.node();
            let _closes = Closes(&engine);
            // SAFETY: both stand until the session is closed.
            let row = unsafe { asked(&sim, &engine, &kept, &node) };
            sim.withhold_room(slow.1);
            engine.release_query(row);
            for _ in 0..8 {
                SessionDrive::step_once(&*engine, 0)
                    .expect("a session without its read task steps");
                sim.turn();
            }
            let came = program.came_back();
            assert!(came >= 1, "CONTROL: one link has no room");
            let taken = heard(&asker.0);
            assert!(!taken.is_empty(), "the other link took the put");
            assert!(waits.starts_with(&taken));
            sim.give_room(slow.1);
            sim.rest(&engine);
            program.assert_all_sent(&waits);
            assert!(heard(&slow.0) == waits, "{congestion:?}: the slow link");
            assert!(heard(&asker.0) == waits, "{congestion:?}: the asker's");
        }
    });
}

/// A link that goes while a put waits for it is waited for no more: the run comes again, and what is
/// left goes to the links that stand, each once. Turned red by a put that waits for a link that is
/// gone, or by one the standing link is sent twice.
#[cfg(feature = "listen")]
#[test]
fn a_link_lost_while_a_put_waits_for_it_holds_the_rest_no_longer() {
    each_seed(|seed| {
        let waits = payloads(MANY, LONG);
        let sim = Sim::new(seed);
        let (engine, [slow, asker], kept) = listening(&sim);
        let program = Program::holding(&engine, waits.clone(), CongestionControl::Block);
        let node = program.node();
        let _closes = Closes(&engine);
        // SAFETY: both stand until the session is closed.
        let row = unsafe { asked(&sim, &engine, &kept, &node) };
        sim.withhold_room(slow.1);
        engine.release_query(row);
        for _ in 0..8 {
            SessionDrive::step_once(&*engine, 0).expect("a session without its read task steps");
            sim.turn();
        }
        assert!(!program.waits.borrow().is_empty(), "CONTROL: one waits");
        sim.end_stream_at(slow.1);
        sim.steps_until(&engine, 0, "the lost link's face to go", || {
            engine.faces_up() == 1
        });
        sim.rest(&engine);
        program.assert_all_sent(&waits);
        assert!(heard(&asker.0) == waits);
    });
}

/// A peer whose links all went while a put waited for them tells its program that each put behind it
/// went nowhere, though its transport stands and answers a put made by itself as sent,
/// which is the CONTROL. Turned red by a held put told sent that no link took.
#[cfg(feature = "listen")]
#[test]
fn puts_whose_links_all_went_as_they_waited_are_told_lost() {
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let waits = payloads(MANY, LONG);
            let sim = Sim::new(seed);
            let (engine, [other, asker], kept) = listening(&sim);
            let program = Program::holding(&engine, waits.clone(), congestion);
            let node = program.node();
            let _closes = Closes(&engine);
            // SAFETY: both stand until the session is closed.
            let row = unsafe { asked(&sim, &engine, &kept, &node) };
            sim.withhold_room(other.1);
            sim.cut_the_next_write(asker.1, usize::MAX);
            engine.release_query(row);
            for _ in 0..8 {
                SessionDrive::step_once(&*engine, 0)
                    .expect("a session without its read task steps");
                sim.turn();
            }
            assert!(program.came_back() >= 1, "CONTROL: no link has room");
            let went = program.ended();
            assert!(went.iter().all(Told::is_ok), "CONTROL: {went:?}");
            sim.end_stream_at(other.1);
            sim.end_stream_at(asker.1);
            sim.steps_until(&engine, 0, "the lost links' faces to go", || {
                engine.faces_up() == 0
            });
            sim.rest(&engine);
            let ended = program.ended();
            assert_eq!(ended.len(), waits.len(), "each put ends once");
            // The first may have a link that took it before the links went.
            let lost = &ended[went.len() + 1..];
            assert!(!lost.is_empty(), "CONTROL: more than one waited");
            assert!(
                lost.iter().all(|told| *told == Err(FanoutError::LinkLost)),
                "{congestion:?}: {lost:?}"
            );
            assert!((program.put)(b"alone").is_ok(), "CONTROL: a put by itself");
        }
    });
}
