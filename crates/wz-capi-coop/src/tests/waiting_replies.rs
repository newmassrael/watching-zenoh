// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A reply its link has no room for, and the session no place to hold: it waits where it is made for the
//! room (`Session::reply_lacks_room`), as long as the link's peer goes on taking what it was sent, and is
//! refused once that stood still for a whole wait. One made in the callback of its query, on the thread
//! that reads the session's links, reads them on meanwhile and hands over nothing of what it reads.

use std::sync::{Arc, Mutex};

use wz_runtime_coop::ClockSource;
use wz_session_core::query_sink::ReplyError;
use wz_session_core::session_init_params::TxQueueConf;

use super::queryable::{declare, heard_of, reply_own};
use super::sim::{
    beside_the_next_withheld_room, each_seed, room_again, room_for_one_write, IpEngine, Sim,
    StandIn, STAND_IN_AT,
};
use super::{config_zid, one_batch_a_lane, CatchAll, Command, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The sessions' wait for room.
const WAIT_US: u64 = 50_000;
/// The wait of a put that may be dropped, well inside it.
#[cfg(all(wz_drop_marks, feature = "link-facts"))]
const DROP_US: u64 = 10_000;
/// The bytes of a reply past what the session holds of them, and of several batches.
const LONG: usize = 3_500;
/// The replies a callback makes: more than the session holds, and more than the link's batches.
const REPLIES: u8 = 12;
/// The query asked.
const RID: u32 = 21;

/// What each reply of a callback came to, and when, in the order they were made.
type Told = Arc<Mutex<Vec<(Result<(), ReplyError>, u64)>>>;

/// [`answering_with`] of [`REPLIES`] replies.
fn answering(sim: &Sim, dial: &[std::net::SocketAddr]) -> (EngineHold<IpEngine>, Told) {
    answering_with(REPLIES, sim, dial)
}

/// [`answering`] of `replies` replies to each query.
fn answering_with(
    replies: u8,
    sim: &Sim,
    dial: &[std::net::SocketAddr],
) -> (EngineHold<IpEngine>, Told) {
    answering_within(WAIT_US, replies, sim, dial)
}

/// The waits for room of a session whose sends wait `wait_us`.
fn waits_of(wait_us: u64) -> impl Fn(TxQueueConf) -> TxQueueConf {
    move |tx_queue| TxQueueConf {
        wait_before_close_us: wait_us,
        ..tx_queue
    }
}

/// [`answering_with`] of a session whose sends wait `wait_us` for room.
fn answering_within(
    wait_us: u64,
    replies: u8,
    sim: &Sim,
    dial: &[std::net::SocketAddr],
) -> (EngineHold<IpEngine>, Told) {
    answering_by(&waits_of(wait_us), replies, sim, dial)
}

/// [`answering_with`] of a session whose sends wait for room as `waits` makes of what its config says.
fn answering_by(
    waits: &dyn Fn(TxQueueConf) -> TxQueueConf,
    replies: u8,
    sim: &Sim,
    dial: &[std::net::SocketAddr],
) -> (EngineHold<IpEngine>, Told) {
    answering_as(dial.len() > 1, waits, replies, sim, dial)
}

/// [`answering_by`] of a peer where `peer`, and of a client otherwise: a client's session ends with its
/// one link where the build dials it no more, and a peer's goes on without it.
fn answering_as(
    peer: bool,
    waits: &dyn Fn(TxQueueConf) -> TxQueueConf,
    replies: u8,
    sim: &Sim,
    dial: &[std::net::SocketAddr],
) -> (EngineHold<IpEngine>, Told) {
    let endpoints: Vec<_> = dial.iter().map(|at| format!("tcp/{at}")).collect();
    answering_in(peer, waits, replies, sim, &endpoints, |_| ())
}

/// [`answering_in`] of a peer where it dials more than one router.
fn answering_under(
    waits: &dyn Fn(TxQueueConf) -> TxQueueConf,
    replies: u8,
    sim: &Sim,
    dial: &[String],
    select: impl FnOnce(&mut wz_session_core::policy::SessionPolicy),
) -> (EngineHold<IpEngine>, Told) {
    answering_in(dial.len() > 1, waits, replies, sim, dial, select)
}

/// A session, a peer's where `peer`, linked to the routers at `dial`, whose sends wait for room as
/// `waits` makes of what its config says and whose policies `select` changed: its queryable answers each
/// query with `replies` replies of [`LONG`] bytes, each of its own number, inside its callback.
fn answering_in(
    peer: bool,
    waits: &dyn Fn(TxQueueConf) -> TxQueueConf,
    replies: u8,
    sim: &Sim,
    dial: &[String],
    select: impl FnOnce(&mut wz_session_core::policy::SessionPolicy),
) -> (EngineHold<IpEngine>, Told) {
    #[cfg(feature = "listen")]
    let several = dial.len() > 1;
    let config = {
        sim.config()
            .with(|config| CoopConfig {
                whatami: if peer {
                    wz_session_core::WhatAmI::Peer
                } else {
                    config.whatami
                },
                tx_queue: waits(TxQueueConf {
                    expiry_keeps_session: true,
                    ..one_batch_a_lane(config.tx_queue)
                }),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xe1),
                #[cfg(feature = "listen")]
                dial_set: if several {
                    crate::DialSet::Every
                } else {
                    asks.dial_set
                },
                ..asks
            })
            .dial(dial.iter().cloned())
    };
    let mut policy = crate::engine::resolve_policy(&config);
    select(&mut policy);
    let engine = sim
        .open_ip_keyed(
            super::sim::SESSION_HOST,
            config,
            policy,
            crate::OpenKeyIds::none(),
        )
        .expect("the session opens");
    sim.steps_until(&engine, 0, "each link to be up", || {
        engine.faces_up() == dial.len()
    });
    // A callback's reply waits for nothing in a step of the program's.
    sim.reads_for_itself(true);
    let told = Told::default();
    let (into, clock) = (told.clone(), sim.clock());
    declare(&engine, "demo/long/**", move |engine, query, row| {
        for number in 0..replies {
            let came = reply_own(engine, query, row, &[number; LONG]);
            into.lock().unwrap().push((came, clock.now_us()));
        }
    });
    (engine, told)
}

/// Have the router ask what the program answers outside its callback: the query kept, whose key is
/// `demo/held/a`.
#[cfg(wz_runtime_link_owes)]
fn keeps_a_query(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    router: &StandIn,
) -> wz_capi_port::QueryRow {
    let kept: Arc<Mutex<Option<wz_capi_port::QueryRow>>> = Arc::default();
    let into = kept.clone();
    declare(engine, "demo/held/**", move |engine, _, row| {
        *into.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
    });
    sim.steps_until(engine, 0, "the router to see each queryable", || {
        router.seen(|s| s.declares) >= 2
    });
    router.send(Command::Query(RID, "demo/held/a"));
    sim.steps_until(engine, 0, "the query to be kept", || {
        kept.lock().unwrap().is_some()
    });
    sim.rest(engine);
    let row = kept.lock().unwrap().take();
    row.expect("the kept query")
}

/// Have the router ask, its link taking nothing, and step the session until its callback returned: the
/// clock as the callback began.
fn asked(sim: &Sim, engine: &EngineHold<IpEngine>, router: &StandIn, told: &Told) -> u64 {
    sim.steps_until(engine, 0, "the router to see the queryable", || {
        router.seen(|s| s.declares) >= 1
    });
    sim.rest(engine);
    sim.withhold_room(STAND_IN_AT);
    let began = sim.clock().now_us();
    router.send(asks(RID, "demo/long/a"));
    sim.steps_until(engine, 0, "the callback to return", || {
        told.lock().unwrap().len() >= usize::from(REPLIES)
    });
    began
}

/// The query `rid` on `key`, whose replies are not to be dropped.
fn asks(rid: u32, key: &'static str) -> Command {
    use wz_session_core::qos::{CongestionControl, Priority};
    let block = wz_session_core::sample::QosLevel::from_parts(
        Priority::Data,
        CongestionControl::Block,
        false,
    );
    Command::QueryOf(rid, key, block)
}

/// The messages the links that are up count lost.
#[cfg(feature = "link-facts")]
fn lost_on_links(engine: &EngineHold<IpEngine>) -> u64 {
    wz_capi_port::SessionApi::session_link_counts(&**engine).messages_lost_this_life
}

/// The messages the session counts lost by its links.
#[cfg(feature = "session-counts")]
fn lost(engine: &EngineHold<IpEngine>) -> u64 {
    wz_capi_port::SessionApi::session_counts(&**engine)
        .expect("an open session reads its counts")
        .messages_lost
}

/// The payloads the router was told for the query, in the order they came.
fn heard(router: &StandIn) -> Vec<Vec<u8>> {
    router.seen(|s| {
        let mine = s.replies.iter().filter(|(id, _)| *id == RID);
        mine.map(|(_, payload)| payload.clone()).collect()
    })
}

/// Give the router's link room for one write in each wait for its room.
fn takes_a_write_a_wait() {
    room_for_one_write(STAND_IN_AT);
    beside_the_next_withheld_room(takes_a_write_a_wait);
}

/// Replies a callback makes one after another on a link that has no room for them wait for it, whether
/// the link takes all it is given from the first wait on or one write in each: every one is told sent,
/// and the router hears each once, whole and in its order, the Final after them. The CONTROL is that a
/// wait was made. Turned red by a reply refused where the session has no place to hold it
/// (`Session::reply_lacks_room`), by one begun again from its first fragment on each pass, or by one
/// its link took counted lost all the same (`SendWait::says_no_leg`).
#[test]
fn replies_made_in_a_callback_wait_for_their_links_room() {
    let gives: [fn(); 2] = [|| room_again(STAND_IN_AT), takes_a_write_a_wait];
    for beside in gives {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let (engine, told) = answering(&sim, &[STAND_IN_AT]);
            let waited = std::rc::Rc::new(std::cell::Cell::new(false));
            let waits = waited.clone();
            sim.beside_withheld_room(move || {
                waits.set(true);
                beside();
            });
            asked(&sim, &engine, &router, &told);
            assert!(waited.get(), "CONTROL: a wait was made");
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            let told: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
            assert_eq!(told, [Ok(()); REPLIES as usize], "seed {seed:#x}");
            assert_eq!(engine.replies_unheld(), 0, "none was refused");
            #[cfg(feature = "session-counts")]
            assert_eq!(lost(&engine), 0, "a link took each, seed {seed:#x}");
            assert_eq!(heard_of(&router, RID), (usize::from(REPLIES), 0, 1));
            let sent = (0..REPLIES).map(|number| vec![number; LONG]);
            assert!(heard(&router).into_iter().eq(sent), "seed {seed:#x}");
        });
    }
}

/// A callback answering a peer that takes nothing is held up for one wait, not for one a reply: the
/// reply that waited is refused with its wait spent, and each after it at once, until the link takes
/// something again. The session stays, and the query ends with an Err before its Final. Turned red by a
/// wait that has no end, or by one made for each reply (`Session::peer_rests`).
#[test]
fn a_callback_waits_once_for_a_peer_that_takes_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, told) = answering(&sim, &[STAND_IN_AT]);
        let began = asked(&sim, &engine, &router, &told);
        let told = told.lock().unwrap().clone();
        let refused: Vec<_> = told.iter().filter(|(came, _)| came.is_err()).collect();
        let (first, last) = (refused[0], refused[refused.len() - 1]);
        assert_eq!(first.0, Err(ReplyError::NoRoom));
        assert!(refused.len() > 1, "CONTROL: more than one was refused");
        let waited = first.1 - began;
        assert!((WAIT_US..=2 * WAIT_US).contains(&waited), "{waited} us");
        assert_eq!(first.1, last.1, "the rest wait for nothing, seed {seed:#x}");
        assert_eq!(engine.faces_up(), 1, "the link stays up");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        let (went, errs, finals) = heard_of(&router, RID);
        assert_eq!((went, errs, finals), (told.len() - refused.len(), 1, 1));
        #[cfg(feature = "session-counts")]
        assert_eq!(lost(&engine), refused.len() as u64, "each, seed {seed:#x}");
    });
}

/// A peer that asks on and takes nothing is waited for once by all its queries: the reply that waited is
/// refused with its wait spent, and from there each query's replies, its Err and its Final are left
/// without a wait, in steps that may wait for nothing. The clock moves by that one wait alone. Once the
/// link has room each query has its end. The queries' ids lie apart, so no two of the ends are one
/// message. Turned red by a wait of the read's own for what the callback left owed.
#[test]
fn the_queries_of_a_peer_that_takes_nothing_wait_once_together() {
    const ASKED: u32 = 200;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, told) = answering(&sim, &[STAND_IN_AT]);
        let began = asked(&sim, &engine, &router, &told);
        let of_one = told.lock().unwrap().len();
        for more in 1..ASKED {
            router.send(asks(RID + 2 * more, "demo/long/a"));
        }
        sim.steps_until(&engine, 0, "each query's callback to return", || {
            told.lock().unwrap().len() == of_one * ASKED as usize
        });
        assert_eq!(sim.clock().now_us() - began, WAIT_US, "seed {seed:#x}");
        let later = told.lock().unwrap().split_off(of_one);
        assert!(later.iter().all(|(came, _)| came.is_err()), "CONTROL");
        assert_eq!(engine.faces_up(), 1, "the link stays up");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        for number in 0..ASKED {
            assert_eq!(
                heard_of(&router, RID + 2 * number).2,
                1,
                "{number}, seed {seed:#x}"
            );
        }
    });
}

/// A link whose read stopped for room behind a reply that waited is judged by its peer's bytes, though
/// the wait read on and keeps what came of the link: it stands for as long as the peer lives, many leases
/// with nothing of it read, and ends within two leases once the peer stopped. So does one a cache's node
/// came to stand for in that callback, whose answers no clock but the lease ends (`Session::owed_until`),
/// so its read stays stopped. The CONTROL is that it does there. Turned red by a lease that hears a peer in what the session keeps of its link (`Session::serve_debts`), which a peer that stopped leaves
/// there for good.
#[cfg(all(wz_runtime_link_owes, feature = "replay-cache"))]
#[test]
fn a_peer_that_asked_on_and_stopped_loses_its_link_by_its_lease() {
    use super::ROUTER_LEASE_MS;
    use wz_capi_port::{AfterLink, Awaited, QueryRow, SessionDrive};
    unsafe extern "C" fn nothing(_: *mut core::ffi::c_void) {}
    /// The node as the callback, which runs on this thread alone, is handed it.
    struct AtNode(*const AfterLink);
    // SAFETY: the session of the test is read by its own thread.
    unsafe impl Send for AtNode {}
    // SAFETY: as above.
    unsafe impl Sync for AtNode {}
    impl AtNode {
        fn node(&self) -> &AfterLink {
            // SAFETY: the node is let go of after the session.
            unsafe { &*self.0 }
        }
    }
    /// The queries asked at once, past what a batch of the session holds.
    const ASKED: u32 = 1_000;
    const STEP_MS: u32 = 500;
    let scene = |seed: u64, stands: bool| {
        // Before the session, which lets go of it as it closes.
        let node = AfterLink::new(nothing, core::ptr::null_mut(), Awaited::Over);
        node.pass_from(1);
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    // Past the test: the peer hears nothing of this session meanwhile.
                    lease_ms: 100 * ROUTER_LEASE_MS,
                    tx_queue: TxQueueConf {
                        wait_before_close_us: WAIT_US,
                        expiry_keeps_session: true,
                        ..one_batch_a_lane(config.tx_queue)
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xe1),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        sim.reads_for_itself(true);
        let told = Told::default();
        let (into, clock) = (told.clone(), sim.clock());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let (held, after) = (kept.clone(), AtNode(&node));
        declare(&engine, "demo/long/**", move |engine, query, row| {
            for number in 0..REPLIES {
                let came = reply_own(engine, query, row, &[number; LONG]);
                into.lock().unwrap().push((came, clock.now_us()));
            }
            if !stands {
                return;
            }
            if let Some(row) = held.lock().unwrap().take() {
                // SAFETY: the node outlives the session, and is handed to it alone.
                let kept = unsafe { engine.after_answer_link(row, after.node().into(), 9) };
                assert_eq!(kept, Ok(()), "CONTROL: the node stands");
            }
        });
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, _, row| {
            *into.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 2
        });
        router.send(Command::Query(RID + 1, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        for nth in 0..ASKED {
            router.send(asks(RID + 2 * nth, "demo/long/a"));
        }
        sim.steps_until(&engine, 0, "the callback to return", || {
            told.lock().unwrap().len() >= usize::from(REPLIES)
        });
        let from_us = sim.clock().now_us();
        sim.steps_with_time(&engine, STEP_MS, "five leases of a peer that lives", || {
            let past_us = sim.clock().now_us() - from_us;
            assert_eq!(
                engine.faces_up(),
                1,
                "its peer lives, {past_us} us, stands {stands}, seed {seed:#x}"
            );
            past_us >= 5 * ROUTER_LEASE_MS * 1_000
        });
        // What is read on, a query a step, says that its peer sent: the read comes to its rest first.
        let (mut heard, mut idle) = (0, 0);
        sim.steps_until(&engine, 0, "the read to come to rest", || {
            let now = told.lock().unwrap().len();
            idle = if now == heard { idle + 1 } else { 0 };
            heard = now;
            idle > 20
        });
        assert_eq!(
            engine.reads_stopped_for_room(),
            stands,
            "CONTROL, seed {seed:#x}"
        );
        router.freeze();
        let from_us = sim.clock().now_us();
        let took_ms = || (sim.clock().now_us() - from_us) / 1_000;
        let most_ms = 2 * ROUTER_LEASE_MS + 2 * u64::from(STEP_MS);
        sim.steps_with_time(
            &engine,
            STEP_MS,
            "two leases of a peer that stopped",
            || engine.faces_up() == 0 || took_ms() > most_ms,
        );
        assert_eq!(
            engine.faces_up(),
            0,
            "its peer stopped, stands {stands}, seed {seed:#x}"
        );
        SessionDrive::close(&*engine);
    };
    for stands in [false, true] {
        each_seed(|seed| scene(seed, stands));
    }
}

/// In a step of the program's a callback's reply waits for nothing, whichever its query asks for: the one
/// its link has no room for is refused at once and each after it, no time spent, and the query ends with
/// an Err before its Final once the link has room. The CONTROL is the same callback in a read of the
/// session's own, which waits. Turned red by a step whose callback waits as a read's does
/// (`Session::steps_for_program`).
#[test]
fn a_callback_in_a_step_of_the_programs_waits_for_nothing() {
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::sample::QosLevel;
    each_seed(|seed| {
        for asks in [CongestionControl::Block, CongestionControl::Drop] {
            for steps in [true, false] {
                let of = format!("{asks:?}, steps {steps}, seed {seed:#x}");
                let sim = Sim::new(seed);
                let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
                let (engine, told) = answering(&sim, &[STAND_IN_AT]);
                sim.reads_for_itself(!steps);
                sim.steps_until(&engine, 0, "the router to see the queryable", || {
                    router.seen(|s| s.declares) >= 1
                });
                sim.rest(&engine);
                sim.withhold_room(STAND_IN_AT);
                let began = sim.clock().now_us();
                let qos = QosLevel::from_parts(Priority::Data, asks, false);
                router.send(Command::QueryOf(RID, "demo/long/a", qos));
                sim.steps_until(&engine, 0, "the callback to return", || {
                    told.lock().unwrap().len() == usize::from(REPLIES)
                });
                let told = told.lock().unwrap().clone();
                let refused = told.iter().filter(|(came, _)| came.is_err()).count();
                assert!(refused > 0, "{of}");
                let at_once = told.iter().all(|(_, at_us)| *at_us == began);
                assert_eq!(at_once, steps, "{told:?}, {of}");
                sim.give_room(STAND_IN_AT);
                sim.rest(&engine);
                assert_eq!(heard_of(&router, RID), (told.len() - refused, 1, 1), "{of}");
                #[cfg(feature = "session-counts")]
                assert_eq!(lost(&engine), refused as u64, "{of}");
            }
        }
    });
}

/// A reply to a query that asked for ones that may be dropped waits in its callback by what the session's
/// queue makes of it: as long as a put that may be dropped where the queue reads the reply's own congestion
/// control, and as long as a blocking one where every answer blocks. It is refused then, and the next at
/// once, as the peer is behind. The session stays, on one an expiry closes too where the reply was
/// droppable, and every reply told sent reaches the peer that asked before the Err and the Final. The
/// CONTROL is that a reply was refused. Turned red by a reply judged apart from its queue
/// (`reply_lacks_room::may_be_dropped`), or by one whose spent wait spends that of those held
/// (`Session::reply_behind_owed`).
#[cfg(all(wz_drop_marks, feature = "link-facts"))]
#[test]
fn a_reply_that_may_be_dropped_waits_as_long_as_such_a_put() {
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::sample::QosLevel;
    each_seed(|seed| {
        for (blocks, keeps) in [(false, true), (false, false), (true, true)] {
            let of = format!("answers block {blocks}, keeps {keeps}, seed {seed:#x}");
            let most_us = if blocks { WAIT_US } else { DROP_US };
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let waits = |tx_queue| TxQueueConf {
                wait_before_close_us: WAIT_US,
                wait_before_drop_us: DROP_US,
                expiry_keeps_session: keeps,
                answers_block: blocks,
                ..tx_queue
            };
            let (engine, told) = answering_by(&waits, REPLIES, &sim, &[STAND_IN_AT]);
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            sim.fill_stack_of(STAND_IN_AT, None);
            let began = sim.clock().now_us();
            let qos = QosLevel::from_parts(Priority::Data, CongestionControl::Drop, false);
            router.send(Command::QueryOf(RID, "demo/long/a", qos));
            sim.steps_until(&engine, 0, "the callback to return", || {
                told.lock().unwrap().len() == usize::from(REPLIES)
            });
            let told = told.lock().unwrap().clone();
            assert_eq!(engine.faces_up(), 1, "the reply ends no link, {of}");
            let refused: Vec<_> = told.iter().filter(|(came, _)| came.is_err()).collect();
            let first = refused.first().expect("CONTROL: a reply was refused");
            assert_eq!(first.0, Err(ReplyError::NoRoom), "{of}");
            let waited = first.1 - began;
            assert!(
                (most_us..2 * most_us).contains(&waited),
                "{waited} us, {of}"
            );
            assert!(
                refused.iter().all(|(_, at)| *at == first.1),
                "{told:?}, {of}"
            );
            sim.read_full_stack_at(Some(1));
            sim.steps_with_time(&engine, 1, "the answer to be read", || {
                assert_eq!(
                    engine.faces_up(),
                    1,
                    "the link stays, {of}: {} us, {} expired",
                    sim.clock().now_us() - began,
                    engine.answers_expired()
                );
                heard_of(&router, RID).2 == 1
            });
            assert_eq!(
                heard_of(&router, RID),
                (told.len() - refused.len(), 1, 1),
                "{of}"
            );
        }
    });
}

/// A callback that waited for the room of a peer behind already with what a droppable put gave up on
/// leaves it behind: the next such put is dropped there at once, whether the link's stack tells what the
/// peer took or not. The CONTROLs are the wait of the first put, none of the one after it, and the
/// callback's own wait. Turned red by the answers' wait that begins anew after the callback and takes the
/// peer for another link's (`DirectFace::mark_owed`).
#[cfg(all(wz_drop_marks, feature = "link-facts"))]
#[test]
fn a_peer_behind_stays_behind_after_a_callback_waited_for_it() {
    use wz_session_core::qos::CongestionControl;
    let put = |sim: &Sim, engine: &EngineHold<IpEngine>| {
        let lost =
            || wz_capi_port::SessionApi::session_link_counts(&**engine).messages_lost_this_life;
        let (from_us, before) = (sim.clock().now_us(), lost());
        // A put its one link drops may be told its caller: what is judged is the link's count.
        let _ = engine.publish_on_wire_all(
            "demo/beside",
            &wz_capi_port::WireKey::literal(),
            &[0x5a; 512],
            &wz_session_core::publish_options::PublishOptions::put()
                .with_locality(wz_session_core::locality::Locality::Remote)
                .with_congestion_control(CongestionControl::Drop),
        );
        (lost() - before, sim.clock().now_us() - from_us)
    };
    each_seed(|seed| {
        for uncounted in [false, true] {
            let of = format!("uncounted {uncounted}, seed {seed:#x}");
            let sim = Sim::new(seed);
            if uncounted {
                sim.count_nothing_of_peers();
            }
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let waits = |tx_queue| TxQueueConf {
                wait_before_close_us: WAIT_US,
                wait_before_drop_us: DROP_US,
                ..tx_queue
            };
            let (engine, told) = answering_by(&waits, REPLIES, &sim, &[STAND_IN_AT]);
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            // A stack that counts what its peer took holds some of it still.
            if uncounted {
                sim.withhold_room(STAND_IN_AT);
            } else {
                sim.fill_stack_of(STAND_IN_AT, None);
            }
            let waited_us = loop {
                let (lost, held_us) = put(&sim, &engine);
                if lost != 0 {
                    break held_us;
                }
            };
            assert!(
                (DROP_US..WAIT_US).contains(&waited_us),
                "CONTROL: {waited_us} us, {of}"
            );
            assert_eq!(put(&sim, &engine), (1, 0), "CONTROL: it is behind, {of}");
            let began = sim.clock().now_us();
            router.send(asks(RID, "demo/long/a"));
            sim.steps_until(&engine, 0, "the callback to return", || {
                told.lock().unwrap().len() == usize::from(REPLIES)
            });
            let ended = told.lock().unwrap().last().map(|(_, at_us)| *at_us);
            assert!(ended > Some(began), "CONTROL: the callback waited, {of}");
            let mut steps = 0;
            sim.steps_until(&engine, 0, "steps with the clock standing still", || {
                steps += 1;
                steps > 20
            });
            assert_eq!(put(&sim, &engine), (1, 0), "{of}");
        }
    });
}

/// A peer that a droppable put waited for in vain is waited for by none again until it took what it was
/// behind with, though a callback waited for it since: the rest of the peer counts anew then, and what
/// it is behind with does not. The CONTROLS are the first put's wait, and the reply refused past its
/// own. Turned red by a read that takes the peer for another link's as its wait begins
/// (`DirectFace::mark_owed`).
#[cfg(all(wz_drop_marks, wz_replies_wait))]
#[test]
fn a_callback_that_waited_leaves_a_droppable_put_no_wait_of_its_own() {
    use wz_session_core::publish_options::PublishOptions;
    /// More puts than a link holds of its own before one waits.
    const MOST: usize = 4_096;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let (engine, told) = answering(&sim, &[STAND_IN_AT]);
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        let clock = sim.clock();
        let held_us = || {
            let from_us = clock.now_us();
            let _ = engine.publish_on_wire_all(
                "demo/beside",
                &wz_capi_port::WireKey::literal(),
                &[0x5a; 512],
                &PublishOptions::put()
                    .with_locality(wz_session_core::locality::Locality::Remote)
                    .with_congestion_control(wz_session_core::qos::CongestionControl::Drop),
            );
            clock.now_us() - from_us
        };
        sim.fill_stack_of(STAND_IN_AT, None);
        assert!(
            (0..MOST).any(|_| held_us() != 0),
            "CONTROL: a put waited, seed {seed:#x}"
        );
        assert_eq!(held_us(), 0, "the next waits for nothing, seed {seed:#x}");
        let began = clock.now_us();
        router.send(asks(RID, "demo/long/a"));
        sim.steps_until(&engine, 0, "the callback to return", || {
            told.lock().unwrap().len() == usize::from(REPLIES)
        });
        let refused = told
            .lock()
            .unwrap()
            .iter()
            .find(|(came, _)| came.is_err())
            .copied();
        let (_, at_us) = refused.expect("CONTROL: a reply was refused");
        assert!(
            at_us - began >= WAIT_US,
            "CONTROL: past its wait, seed {seed:#x}"
        );
        let mut steps = 0;
        sim.steps_with_time(&engine, 1, "the read to go on", || {
            steps += 1;
            steps > 5
        });
        assert_eq!(held_us(), 0, "nor one after the callback, seed {seed:#x}");
    });
}

/// Every reply its program is told went reaches the peer that asked, once and in its order, however long
/// the replies are, whichever way the link came to take no more, however long the peer rests on, and
/// whether or not the session's KeepAlive falls due while the refused one waits: those before the first
/// refused, the Err that says the answer is short, and its Final. The CONTROL is that a reply was
/// refused. Turned red by a reply that takes another with it as it is refused, or by one the session
/// holds let go of past its own wait (`Session::write_owed`).
#[cfg(wz_runtime_link_owes)]
#[test]
fn a_refused_reply_takes_none_told_sent_with_it() {
    use super::queryable::reply_kept;
    use wz_capi_port::QueryRow;
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::sample::QosLevel;
    /// More replies than any form takes before it refuses one, of the shortest.
    const MOST: u16 = 40_000;
    /// How the link takes no more: no write of it does, a stack takes the first bytes, or one with
    /// nothing in it fills.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Link {
        Withheld,
        Full,
        Fills,
    }
    let made = |number: u16, len: usize| {
        let mut payload = vec![0; len];
        payload[..2].copy_from_slice(&number.to_le_bytes());
        payload
    };
    let mut wrong = Vec::new();
    // How long a send waits, and how long the peer rests on once the last reply was refused.
    for ((wait_us, rests_ms), link, asked, outside, len) in
        [(WAIT_US, 0), (WAIT_US, 500), (5_000_000, 0)]
            .into_iter()
            .flat_map(|wait| [Link::Withheld, Link::Full, Link::Fills].map(|link| (wait, link)))
            .flat_map(|(wait, link)| {
                [CongestionControl::Block, CongestionControl::Drop].map(|asked| (wait, link, asked))
            })
            .flat_map(|(wait, link, asked)| [false, true].map(|out| (wait, link, asked, out)))
            .flat_map(|(wait, link, asked, out)| {
                [300, 1_000, 2_100].map(|len| (wait, link, asked, out, len))
            })
    {
        let sim = Sim::new(1);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering_within(wait_us, 0, &sim, &[STAND_IN_AT]);
        let told: Arc<Mutex<Option<(u16, u16)>>> = Arc::default();
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let (into, keeps) = (told.clone(), kept.clone());
        declare(&engine, "demo/short/**", move |engine, query, row| {
            if outside {
                *keeps.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
                return;
            }
            let reply = |number| reply_own(engine, query, row, &made(number, len));
            let went = (0..MOST).take_while(|number| reply(*number).is_ok());
            let went = went.count() as u16;
            let after = (0..3).filter(|_| reply(MOST).is_ok()).count() as u16;
            *into.lock().unwrap() = Some((went, after));
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 2
        });
        sim.rest(&engine);
        match link {
            Link::Withheld => sim.withhold_room(STAND_IN_AT),
            Link::Full => sim.fill_stack_of(STAND_IN_AT, None),
            Link::Fills => {
                sim.fill_stack_of(STAND_IN_AT, Some(1));
                for _ in 0..300 {
                    wz_capi_port::SessionDrive::step_once(&*engine, 1).expect("the session steps");
                    sim.clock().advance_ms(1);
                    sim.turn();
                }
                sim.read_full_stack_at(None);
            }
        }
        let qos = QosLevel::from_parts(Priority::Data, asked, false);
        router.send(Command::QueryOf(RID, "demo/short/a", qos));
        sim.steps_until(&engine, 0, "the callback to return", || {
            told.lock().unwrap().is_some() || kept.lock().unwrap().is_some()
        });
        if let Some(row) = kept.lock().unwrap().take() {
            let reply = |number| reply_kept(&engine, row, "demo/short/a", &made(number, len));
            let went = (0..MOST).take_while(|number| reply(*number).is_ok());
            let went = went.count() as u16;
            let after = (0..3).filter(|_| reply(MOST).is_ok()).count() as u16;
            *told.lock().unwrap() = Some((went, after));
            engine.release_query(row);
        }
        let (went, after) = told.lock().unwrap().take().expect("what it was told");
        assert!(went < MOST, "CONTROL: none of {len} bytes was refused");
        for _ in 0..rests_ms {
            wz_capi_port::SessionDrive::step_once(&*engine, 1).expect("the session steps");
            sim.clock().advance_ms(1);
            sim.turn();
        }
        if link == Link::Withheld {
            sim.give_room(STAND_IN_AT);
        } else {
            sim.read_full_stack_at(Some(1));
            for _ in 0..400 {
                wz_capi_port::SessionDrive::step_once(&*engine, 1).expect("the session steps");
                sim.clock().advance_ms(1);
                sim.turn();
            }
        }
        sim.rest(&engine);
        let came: Vec<u16> = heard(&router)
            .iter()
            .filter(|payload| payload.len() == len)
            .map(|payload| u16::from_le_bytes([payload[0], payload[1]]))
            .collect();
        let (_, errs, finals) = heard_of(&router, RID);
        if !came.iter().copied().eq(0..went) || (after, errs, finals) != (0, 1, 1) {
            let missing: Vec<_> = (0..went).filter(|n| !came.contains(n)).take(4).collect();
            wrong.push(format!(
                "{len} bytes, {asked:?}, {link:?}, outside {outside}, wait {wait_us}, rests \
                 {rests_ms}: told {went} and {after}, came {}, missing {missing:?}, {errs} errs, \
                 {finals} finals, expired {}, unheld {}, faces {}",
                came.len(),
                engine.answers_expired(),
                engine.replies_unheld(),
                engine.faces_up(),
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A reply the session holds past its wait for room, told its maker as sent, holds nothing back: the
/// other link's peer is answered at once and hears of the session within its lease, and a later query of
/// the peer that rests is handed. It leaves once there is room, its Final behind it. The CONTROLS are the
/// wait, spent and counted once, and the reply unheard. Turned red by a reply that still counts as owed
/// (`owed::owes_in`), or by one whose wait begins again.
#[cfg(all(
    wz_runtime_link_owes,
    feature = "listen",
    feature = "push",
    not(feature = "threads")
))]
#[test]
fn a_reply_held_past_its_wait_holds_nothing_back() {
    const LEN: usize = 100;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let other = sim.tcp_stand_in(beside, 0xc9, CatchAll::None);
        let (engine, _) = answering(&sim, &[STAND_IN_AT, beside]);
        let told: Arc<Mutex<Vec<usize>>> = Arc::default();
        let into = told.clone();
        declare(&engine, "demo/short/**", move |engine, query, row| {
            let made = (0..).take_while(|number: &u8| {
                *number < REPLIES && reply_own(engine, query, row, &[*number; LEN]).is_ok()
            });
            into.lock().unwrap().push(made.count());
        });
        let handed = |count: usize| told.lock().unwrap().len() == count;
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(asks(RID, "demo/short/a"));
        sim.steps_with_time(&engine, 1, "the wait to be spent", || {
            handed(1) && engine.answers_expired() > 0
        });
        other.send(asks(RID, "demo/short/b"));
        router.send(asks(RID + 1, "demo/short/c"));
        sim.steps_until(&engine, 0, "each later query to be answered", || {
            handed(3) && heard_of(&other, RID).2 == 1
        });
        assert_eq!(heard_of(&other, RID), (usize::from(REPLIES), 0, 1));
        // Neither peer speaks meanwhile, so for less than the lease that would end its link.
        let lease_ms = super::client_config().lease_ms;
        sim.record_writes_from(super::sim::SESSION_HOST);
        let from = sim.clock().now_us();
        for _ in 0..lease_ms * 3 / 4 {
            wz_capi_port::SessionDrive::step_once(&*engine, 1).expect("the session steps");
            sim.clock().advance_ms(1);
            sim.turn();
        }
        assert_eq!(sim.recorded_writes().len(), 1, "CONTROL: one stream wrote");
        sim.keeps_alive(0, from, lease_ms, 0);
        assert_eq!(engine.faces_up(), 2, "seed {seed:#x}");
        assert_eq!(heard_of(&router, RID), (0, 0, 0), "CONTROL: it rests");
        let went = told.lock().unwrap().clone();
        assert!(went[0] > 1 && went[0] < usize::from(REPLIES), "CONTROL");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(heard_of(&router, RID), (went[0], 1, 1), "seed {seed:#x}");
        assert_eq!(heard_of(&router, RID + 1).2, 1, "seed {seed:#x}");
    });
}

/// A link that ends with replies the session holds for it counts each lost once, whether their wait was
/// spent by then or not, as it does those it took and did not write: as many as their maker was told
/// went and the peer never heard. The store takes the next link's. The CONTROL is that none is counted
/// while the link stands. The log's lines say of as many that they never left. Turned red by a held reply
/// let go of with its link and counted nowhere (`Session::went_with_link`), by one counted twice, or by
/// one counted lost and not among those that never left (`Gone::taken`).
///
/// Its maker makes as many as a session before it was told went, so none is refused and no Err is owed.
#[cfg(all(
    wz_runtime_link_owes,
    feature = "listen",
    feature = "push",
    feature = "session-counts"
))]
#[test]
fn a_reply_held_for_a_link_that_ends_is_counted_lost() {
    const LEN: usize = 100;
    /// How many of `most` replies were told as sent, how many came, and what was counted lost while the
    /// link stood and once it ended, of which the log said as much.
    fn ends(seed: u64, most: u8, rests_ms: u64) -> (u64, u64, u64, u64) {
        super::warnings::keep();
        drop(super::warnings::take_of_links());
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        // A peer, whose session outlives its link in every build, so what it counted is read after it.
        let waits = |tx_queue| TxQueueConf {
            wait_before_close_us: WAIT_US,
            ..tx_queue
        };
        let (engine, _) = answering_as(true, &waits, 0, &sim, &[STAND_IN_AT]);
        let told: Arc<Mutex<Option<u64>>> = Arc::default();
        let into = told.clone();
        declare(&engine, "demo/short/**", move |engine, query, row| {
            let made = (0..most)
                .take_while(|number| reply_own(engine, query, row, &[*number; LEN]).is_ok());
            *into.lock().unwrap() = Some(made.count() as u64);
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(RID, "demo/short/a"));
        sim.steps_until(&engine, 0, "the callback to return", || {
            told.lock().unwrap().is_some()
        });
        for _ in 0..rests_ms {
            wz_capi_port::SessionDrive::step_once(&*engine, 1).expect("the session steps");
            sim.clock().advance_ms(1);
            sim.turn();
        }
        let went = told.lock().unwrap().expect("what it was told");
        let lost_while_up = lost(&engine);
        sim.end_stream_at(STAND_IN_AT);
        sim.steps_with_time(&engine, 1, "the link to end", || engine.faces_up() == 0);
        sim.steps_with_time(&engine, 1, "what it was owed to go", || {
            !engine.owes_answers()
        });
        let ended = lost(&engine);
        let lines = super::warnings::take_of_links();
        let said = lines.iter().filter_map(|line| {
            let (messages, _) = line.split_once(" messages of ")?;
            messages.parse::<u64>().ok()
        });
        // A reply its maker was refused is lost, and was never told as sent.
        if went == most.into() {
            assert_eq!(said.sum::<u64>(), ended - lost_while_up, "{lines:?}");
        }
        (went, heard(&router).len() as u64, lost_while_up, ended)
    }
    for rests_ms in [0, 500] {
        each_seed(|seed| {
            let (most, ..) = ends(seed, REPLIES, rests_ms);
            assert!(most > 1 && most < REPLIES.into(), "CONTROL: one refused");
            let (went, came, up, ended) = ends(seed, most as u8, rests_ms);
            assert_eq!((went, came, up), (most, 0, 0), "seed {seed:#x}");
            // The Final of each answer is one message more, however many replies went before it.
            assert_eq!(ended, went + 1, "rests {rests_ms} ms, seed {seed:#x}");
            for fewer in 1..most {
                let (went, _, _, ended) = ends(seed, fewer as u8, rests_ms);
                assert_eq!((went, ended), (fewer, fewer + 1), "rests {rests_ms} ms");
            }
        });
    }
}

/// The frames a full link did not write as it ended are counted lost once each, whether its peer ended
/// the stream or reset it, and a reply made behind them, held or refused for want of room, which no frame
/// took, is a message lost and no frame. CONTROL: the puts alone, which leave the same frames. Turned
/// red by a link that answers room once a write of it failed (`StreamFlow::room_owed`), for which the
/// reply's frame is built and then refused.
#[cfg(all(
    wz_runtime_link_owes,
    feature = "listen",
    feature = "push",
    feature = "session-counts"
))]
#[test]
fn a_reply_held_for_a_link_that_ends_is_no_frame_lost() {
    use super::queryable::reply_kept;
    use super::sim::{leave_stream_beside, Leaves};
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    /// More puts than the link holds.
    const FILLS: usize = 4_096;

    /// The frames and the messages lost by a session whose link ends as `leaves` says, full of puts and
    /// with a reply behind them where `replies`.
    fn ends(seed: u64, leaves: Leaves, replies: bool) -> (u64, u64) {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let waits = |tx_queue| TxQueueConf {
            wait_before_close_us: WAIT_US,
            ..tx_queue
        };
        let (engine, _) = answering_as(true, &waits, 0, &sim, &[STAND_IN_AT]);
        let row = keeps_a_query(&sim, &engine, &router);
        let counts = || {
            engine
                .session_counts()
                .expect("an open session reads its counts")
        };
        assert_eq!(counts().frames_lost, 0, "CONTROL: seed {seed:#x}");
        sim.withhold_room(STAND_IN_AT);
        let put = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Drop);
        for _ in 0..FILLS {
            let _ =
                engine.publish_on_wire_all("demo/fill", &WireKey::literal(), &[0x5a; 600], &put);
            if counts().messages_lost != 0 {
                break;
            }
        }
        assert_ne!(counts().messages_lost, 0, "CONTROL: seed {seed:#x}: full");
        if replies {
            // Held, or its maker's to make again: lost with the link either way.
            let _ = reply_kept(&engine, row, "demo/held/a", &[0x5a; 200]);
        }
        leave_stream_beside(STAND_IN_AT, leaves);
        sim.steps_with_time(&engine, 1, "the link to end", || engine.faces_up() == 0);
        sim.steps_with_time(&engine, 1, "what it was owed to go", || {
            !engine.owes_answers()
        });
        let ended = counts();
        (ended.frames_lost, ended.messages_lost)
    }
    each_seed(|seed| {
        let of = |leaves| [false, true].map(|replies| ends(seed, leaves, replies));
        let (ended, reset) = (of(Leaves::End), of(Leaves::Reset));
        assert_eq!(
            ended, reset,
            "seed {seed:#x}: (frames, messages) by a put, with a reply"
        );
        assert_eq!(ended[0].0, ended[1].0, "seed {seed:#x}: {ended:?}");
        assert!(ended[1].1 > ended[0].1, "seed {seed:#x}: {ended:?}");
    });
}

/// The replies held for a link the session dialled, and the Final behind them, are in what that dial
/// counts lost over its lives, once each, as the link the dial brings up next says: a build that
/// keeps no totals of the session tells a program of them there. The CONTROLS are that none is counted
/// while the link stands, and that the next link lost nothing of its own. Turned red by a held reply let
/// go of with its link and counted on no face (`Session::went_with_link`).
#[cfg(all(
    wz_runtime_link_owes,
    feature = "listen",
    feature = "push",
    feature = "link-facts"
))]
#[test]
fn a_reply_held_for_a_dialled_link_that_ends_is_lost_in_its_lives() {
    const LEN: usize = 100;
    /// How many of `most` replies were told as sent, what the link counted lost over its lives then, and
    /// what the one that came after it counts of its own life and over them.
    fn returns(seed: u64, most: u8, rests_ms: u64) -> (u64, u64, (u64, u64)) {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    redial_ms: core::num::NonZeroU64::new(50),
                    tx_queue: TxQueueConf {
                        expiry_keeps_session: true,
                        wait_before_close_us: WAIT_US,
                        ..one_batch_a_lane(config.tx_queue)
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xe1),
                    ..asks
                })
                .dial([format!("tcp/{STAND_IN_AT}")]),
        );
        sim.steps_until(&engine, 0, "the link to be up", || engine.faces_up() == 1);
        sim.reads_for_itself(true);
        let told: Arc<Mutex<Option<u64>>> = Arc::default();
        let into = told.clone();
        declare(&engine, "demo/short/**", move |engine, query, row| {
            let made = (0..most)
                .take_while(|number| reply_own(engine, query, row, &[*number; LEN]).is_ok());
            *into.lock().unwrap() = Some(made.count() as u64);
        });
        sim.rest(&engine);
        let lost = || {
            let (_, _, facts) = engine.face_link_facts_at(0).expect("the dial's face");
            (
                facts.messages_lost_this_life.expect("a count kept"),
                facts.messages_lost_every_life.expect("a count kept"),
            )
        };
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(RID, "demo/short/a"));
        sim.steps_until(&engine, 0, "the callback to return", || {
            told.lock().unwrap().is_some()
        });
        for _ in 0..rests_ms {
            wz_capi_port::SessionDrive::step_once(&*engine, 1).expect("the session steps");
            sim.clock().advance_ms(1);
            sim.turn();
        }
        let went = told.lock().unwrap().expect("what it was told");
        let (_, while_up) = lost();
        sim.end_stream_at(STAND_IN_AT);
        drop(router);
        sim.steps_with_time(&engine, 1, "the link to end", || engine.faces_up() == 0);
        sim.give_room(STAND_IN_AT);
        let _back = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        sim.steps_with_time(&engine, 1, "the dial's next link", || {
            engine.faces_up() == 1 && !engine.owes_answers()
        });
        (went, while_up, lost())
    }
    for rests_ms in [0, 500] {
        each_seed(|seed| {
            let (most, ..) = returns(seed, REPLIES, rests_ms);
            assert!(most > 1 && most < REPLIES.into(), "CONTROL: one refused");
            assert_eq!(
                returns(seed, most as u8, rests_ms),
                (most, 0, (0, most + 1)),
                "rests {rests_ms} ms, seed {seed:#x}"
            );
        });
    }
}

/// A session whose policy says so holds no callback up for a slow peer: the reply its link has no room
/// for is refused at once, and each after it, no wait for room made and no time spent, and the query ends
/// with an Err before its Final once the link has room, each refused one counted lost, whether the session
/// has that link alone or another. The CONTROL is that the session's policy is on
/// where nothing states it, whose wait the tests beside this one hold. Turned red by a wait made whatever
/// the policy says (`Session::reply_waits`).
#[test]
fn a_session_told_so_refuses_a_callbacks_reply_at_once() {
    use wz_session_core::policy::{CallbackReplyWaits, SessionPolicy};
    assert!(SessionPolicy::defaults().callback_reply_waits(), "CONTROL");
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    let dial = [STAND_IN_AT, beside].map(|at| format!("tcp/{at}"));
    let most = if cfg!(feature = "listen") { 2 } else { 1 };
    for links in 1..=most {
        each_seed(|seed| {
            let of = format!("{links} links, seed {seed:#x}");
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let _other = sim.tcp_stand_in(beside, 0xc9, CatchAll::None);
            let waits = waits_of(WAIT_US);
            let (engine, told) = answering_under(&waits, REPLIES, &sim, &dial[..links], |policy| {
                policy
                    .select_callback_reply_waits(CallbackReplyWaits::Off)
                    .expect("the build's domain holds it");
            });
            let waited = std::rc::Rc::new(std::cell::Cell::new(false));
            let waits = waited.clone();
            sim.beside_withheld_room(move || waits.set(true));
            let began = asked(&sim, &engine, &router, &told);
            assert!(!waited.get(), "no wait was made, {of}");
            let told = told.lock().unwrap().clone();
            let refused = told.iter().filter(|(came, _)| came.is_err()).count();
            assert!(refused > 0, "{of}");
            assert!(told.iter().all(|(_, at_us)| *at_us == began), "{told:?}");
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            let answered = (told.len() - refused, 1, 1);
            assert_eq!(heard_of(&router, RID), answered, "{of}");
            #[cfg(feature = "link-facts")]
            assert_eq!(lost_on_links(&engine), refused as u64, "{of}");
        });
    }
}

/// A cache that answers a query with [`Self::VALUES`] values, oldest first, and goes on by itself from the
/// one its link had no room for, in the runs of a node that waits for the room.
#[cfg(feature = "replay-cache")]
struct Cache {
    session: std::sync::OnceLock<crate::engine::EngineHandle<IpEngine>>,
    node: std::sync::atomic::AtomicPtr<wz_capi_port::AfterAnswer>,
    /// The query it owes the values from `next` on.
    row: Mutex<Option<wz_capi_port::QueryRow>>,
    next: std::sync::atomic::AtomicUsize,
    /// How often its link had no room.
    stops: std::sync::atomic::AtomicUsize,
    /// The words of eight bytes each value has.
    words: usize,
}

#[cfg(feature = "replay-cache")]
impl Cache {
    const KEY: &'static str = "demo/cache/a";
    const VALUES: usize = 600;

    fn new(words: usize) -> Arc<Self> {
        Arc::new(Self {
            words,
            session: std::sync::OnceLock::new(),
            node: std::sync::atomic::AtomicPtr::new(core::ptr::null_mut()),
            row: Mutex::new(None),
            next: std::sync::atomic::AtomicUsize::new(0),
            stops: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// The value `number`.
    fn value(&self, number: usize) -> Vec<u8> {
        (number as u64).to_le_bytes().repeat(self.words)
    }

    /// Answer the query `row` names as far as its link has room: whether the last value went.
    fn sends(&self, engine: &IpEngine, row: wz_capi_port::QueryRow) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        use wz_session_core::query_sink::{AnswerParts, ReplyFrom};
        for number in self.next.load(Relaxed)..Self::VALUES {
            let value = self.value(number);
            let parts = AnswerParts::keyed(Self::KEY, &value);
            let from = ReplyFrom {
                goes_on: true,
                ..ReplyFrom::default()
            };
            if let Err(refused) = engine.reply_query(row, Self::KEY, &(&parts).into(), from) {
                assert_eq!(refused, ReplyError::NoRoom);
                self.stops.fetch_add(1, Relaxed);
                return false;
            }
            self.next.store(number + 1, Relaxed);
        }
        true
    }

    /// Have the node run once the link of the kept query `row` names has room.
    fn waits(&self, engine: &IpEngine, row: wz_capi_port::QueryRow) {
        let node = self.node.load(std::sync::atomic::Ordering::Relaxed);
        let node = core::ptr::NonNull::new(node).expect("the test's node");
        *self.row.lock().unwrap() = Some(row);
        // SAFETY: the test's node, which outlives its session.
        let kept = unsafe { wz_capi_port::SessionApi::after_answer(engine, row, node) };
        assert_eq!(kept, Ok(()));
    }

    unsafe extern "C" fn run(context: *mut core::ffi::c_void) {
        use wz_capi_port::SessionApi;
        // SAFETY: the cache of a test, which outlives its session, as its node does.
        let this = unsafe { &*context.cast::<Self>() };
        let engine = this.session.get().and_then(|session| session.upgrade());
        let row = this.row.lock().unwrap().take();
        let (Some(engine), Some(row)) = (engine, row) else {
            return;
        };
        let engine: &IpEngine = &engine;
        let mut over = false;
        SessionApi::answer_kept(engine, row, &mut || over = this.sends(engine, row));
        if over {
            SessionApi::release_query(engine, row);
        } else {
            this.waits(engine, row);
        }
    }
}

/// A cache that answers with far more values than its link takes, and goes on by itself from each its link
/// had no room for, is held up in no reply: its callback returns with the link full, no run of it waits
/// either, and the slow asker is told every value once and in order, the Final after them and no Err. The
/// CONTROLS are that the callback was stopped before its last value and that its runs were stopped too.
/// Turned red by a wait made for such a reply (`Session::reply_waits`), which its maker would make with its
/// memory's lock held, or by a value passed over for want of room.
#[cfg(feature = "replay-cache")]
#[test]
fn a_cache_that_goes_on_by_itself_waits_in_none_of_its_replies() {
    use std::sync::atomic::Ordering::Relaxed;
    each_seed(|seed| {
        let cache = Cache::new(200);
        let context = Arc::as_ptr(&cache).cast_mut().cast();
        let mut node =
            wz_capi_port::AfterAnswer::awaiting(Cache::run, context, wz_capi_port::Awaited::Room);
        cache.node.store(&raw mut node, Relaxed);
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering_with(0, &sim, &[STAND_IN_AT]);
        let handed = cache.session.set(EngineHold::downgrade(&engine));
        assert!(handed.is_ok(), "the cache is of one session");
        let answers = cache.clone();
        declare(&engine, "demo/cache/**", move |engine, _query, row| {
            assert!(!answers.sends(engine, row), "CONTROL: its link filled");
            let kept = wz_capi_port::SessionApi::keep_query(&**engine, row);
            let row = kept.expect("room to keep the query");
            answers.waits(engine, row.expect("a query of a link"));
        });
        sim.steps_until(&engine, 0, "the router to see both queryables", || {
            router.seen(|s| s.declares) >= 2
        });
        sim.rest(&engine);
        let waited = std::rc::Rc::new(std::cell::Cell::new(false));
        let waits = waited.clone();
        sim.beside_withheld_room(move || waits.set(true));
        sim.withhold_room(STAND_IN_AT);
        let began = sim.clock().now_us();
        router.send(asks(RID, Cache::KEY));
        sim.steps_until(&engine, 0, "the callback to return", || {
            cache.row.lock().unwrap().is_some()
        });
        assert_eq!(cache.stops.load(Relaxed), 1, "seed {seed:#x}");
        sim.steps_until(&engine, 0, "the whole answer", || {
            room_for_one_write(STAND_IN_AT);
            heard_of(&router, RID).2 == 1
        });
        assert!(!waited.get(), "no wait was made, seed {seed:#x}");
        assert_eq!(sim.clock().now_us(), began, "nor any time spent");
        assert!(cache.stops.load(Relaxed) > 1, "CONTROL: its runs stopped");
        assert_eq!(heard_of(&router, RID), (Cache::VALUES, 0, 1));
        let values = (0..Cache::VALUES).map(|number| cache.value(number));
        assert!(heard(&router).into_iter().eq(values), "seed {seed:#x}");
        #[cfg(feature = "session-counts")]
        assert_eq!(lost(&engine), 0, "a link took each, seed {seed:#x}");
    });
}

/// While a cache's answer waits for its link's room, the link keeping a chain of it, a query read behind it
/// brings no turn: each step sleeps its whole bound, however many wait, and a query of another link is
/// answered meanwhile. A peer that reads slowly brings a turn for each room it gives and no more. Once the
/// link takes writes again the answer goes on with no time spent, and each query is ended behind the whole
/// of it, in the order asked. The CONTROLS are the steps with no query behind, which sleep as well, that the
/// cache was stopped and that the queries wait. Turned red by a reader woken for the queries kept by a run
/// that left its answer waiting for the room again (`Session::wake_kept`), whose look runs the cache once
/// more.
#[cfg(all(feature = "replay-cache", feature = "listen"))]
#[test]
fn queries_behind_a_cache_that_waits_for_room_bring_no_turn() {
    for behind in [0, 1, 24] {
        each_seed(|seed| stands_still_behind_a_cache(seed, behind));
    }
}

/// [`queries_behind_a_cache_that_waits_for_room_bring_no_turn`] of `behind` queries behind the cache's.
#[cfg(all(feature = "replay-cache", feature = "listen"))]
fn stands_still_behind_a_cache(seed: u64, behind: u32) {
    use std::sync::atomic::Ordering::Relaxed;
    /// The steps made for each room of the link, of a millisecond at most.
    const STEPS: usize = 20;
    /// The rooms of one write each that the slow peer gives.
    const ROOMS: usize = 8;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    // Values longer than a batch, so the link keeps the chain of the one it had no room for.
    let cache = Cache::new(LONG / 8);
    let context = Arc::as_ptr(&cache).cast_mut().cast();
    let mut node =
        wz_capi_port::AfterAnswer::awaiting(Cache::run, context, wz_capi_port::Awaited::Room);
    cache.node.store(&raw mut node, Relaxed);
    let sim = Sim::new(seed);
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let other = sim.tcp_stand_in(beside, 0xc9, CatchAll::None);
    let (engine, _) = answering_with(0, &sim, &[STAND_IN_AT, beside]);
    let handed = cache.session.set(EngineHold::downgrade(&engine));
    assert!(handed.is_ok(), "the cache is of one session");
    let answers = cache.clone();
    declare(&engine, "demo/cache/**", move |engine, _query, row| {
        assert!(!answers.sends(engine, row), "CONTROL: its link filled");
        let kept = wz_capi_port::SessionApi::keep_query(&**engine, row);
        let row = kept.expect("room to keep the query");
        answers.waits(engine, row.expect("a query of a link"));
    });
    sim.steps_until(&engine, 0, "the routers to see both queryables", || {
        let sees = |peer: &StandIn| peer.seen(|s| s.declares) >= 2;
        sees(&router) && sees(&other)
    });
    sim.rest(&engine);
    // The time slept in steps of `most_ms` at most.
    let steps = |most_ms: u32| {
        let began = sim.clock().now_us();
        for _ in 0..STEPS {
            engine
                .step_once(most_ms)
                .expect("a session of its program's");
            sim.turn();
        }
        sim.clock().now_us() - began
    };
    sim.withhold_room(STAND_IN_AT);
    router.send(asks(RID, Cache::KEY));
    sim.steps_until(&engine, 0, "the callback to return", || {
        cache.row.lock().unwrap().is_some()
    });
    // The first part of a value went, whose rest is a chain the link keeps.
    room_for_one_write(STAND_IN_AT);
    steps(0);
    let behind = RID + 1..=RID + behind;
    for rid in behind.clone() {
        router.send(asks(rid, "demo/long/a"));
    }
    steps(0);
    assert!(cache.stops.load(Relaxed) > 1, "CONTROL: its runs stopped");
    sim.spend_idle_waits();
    sim.waits_block();
    let whole = STEPS as u64 * 1_000;
    assert_eq!(steps(1), whole, "no room, {behind:?}, seed {seed:#x}");
    for room in 0..ROOMS {
        room_for_one_write(STAND_IN_AT);
        let slept_us = steps(1);
        let most = whole - 2_000;
        assert!(slept_us >= most, "{slept_us}, room {room}, seed {seed:#x}");
    }
    let ended = |rid| heard_of(&router, rid).2;
    assert!(behind.clone().all(|rid| ended(rid) == 0), "CONTROL");
    let began = sim.clock().now_us();
    other.send(asks(RID, "demo/long/b"));
    sim.steps_until(&engine, 0, "the other link's answer", || {
        heard_of(&other, RID).2 == 1
    });
    sim.steps_until(&engine, 0, "every answer", || {
        room_for_one_write(STAND_IN_AT);
        ended(*behind.end()) == 1
    });
    assert_eq!(sim.clock().now_us(), began, "no time spent");
    assert_eq!(heard_of(&router, RID), (Cache::VALUES, 0, 1));
    let ids = router.seen(|s| s.answer_ids.clone());
    let (whole, after) = ids.split_at(ids.len() - behind.clone().count());
    assert!(whole.iter().all(|id| *id == RID), "seed {seed:#x}");
    assert!(after.iter().copied().eq(behind), "seed {seed:#x}");
}

/// Where the session has another link and no thread but the one in the callback to read it, a reply
/// waits all the same and reads that link meanwhile: every reply is told sent, and what the other peer
/// asked during the wait is answered once the callback returned, never inside it. The CONTROLS are that
/// the other link is up and that a wait was made. Turned red by a reply refused at once beside another
/// link (`Session::leaves_reads`), or by a query of the other link's handed over inside the callback.
#[cfg(all(feature = "listen", wz_runtime_link_owes))]
#[test]
fn a_reply_waits_beside_another_link_and_reads_it() {
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let other = std::rc::Rc::new(sim.tcp_stand_in(beside, 0xc9, CatchAll::None));
        let (engine, told) = answering(&sim, &[STAND_IN_AT, beside]);
        assert_eq!(engine.faces_up(), 2, "CONTROL");
        let second = other.clone();
        let made = std::rc::Rc::new(std::cell::Cell::new(None));
        let (waits, by_then) = (made.clone(), told.clone());
        sim.beside_withheld_room(move || {
            second.send(asks(RID, "demo/long/b"));
            second.turn_alone();
            beside_the_next_withheld_room(move || {
                waits.set(Some(by_then.lock().unwrap().len()));
                room_again(STAND_IN_AT);
            });
        });
        asked(&sim, &engine, &router, &told);
        let inside = made.get().expect("CONTROL: a wait was made");
        assert!(inside < usize::from(REPLIES), "{inside}, seed {seed:#x}");
        sim.give_room(STAND_IN_AT);
        sim.steps_until(&engine, 0, "the other's answer", || {
            heard_of(&other, RID).2 == 1 && heard_of(&router, RID).2 == 1
        });
        let came: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
        assert_eq!(came, [Ok(()); 2 * REPLIES as usize], "seed {seed:#x}");
        for peer in [&router, &*other] {
            assert_eq!(heard_of(peer, RID), (usize::from(REPLIES), 0, 1));
        }
        assert_eq!(engine.faces_up(), 2, "both links stay");
    });
}

/// The bytes of input the session keeps beside the links' own buffers.
#[cfg(all(feature = "listen", wz_reads_on))]
const KEPT: usize = wz_session_core::caps::PICO_UNICAST_BATCH_BYTES;

/// The values the other peer puts while a reply waits, each of its own number: four dozen of them are more
/// than a link's buffer holds, and no more than it and what is kept beside it do.
#[cfg(all(feature = "listen", wz_reads_on))]
const VALUE: usize = KEPT / 64;

/// The `number`th of the values [`VALUE`] bytes long.
#[cfg(all(feature = "listen", wz_reads_on))]
fn value(number: usize) -> &'static [u8] {
    static VALUES: std::sync::OnceLock<Vec<[u8; VALUE]>> = std::sync::OnceLock::new();
    let values = VALUES.get_or_init(|| {
        let made = |number: u16| {
            let mut value = [0; VALUE];
            value[..2].copy_from_slice(&number.to_le_bytes());
            value
        };
        (0..1_024).map(made).collect()
    });
    &values[number]
}

/// The numbers of the values the session's subscriber on `demo/beside/**` heard, in order, and the
/// subscriber's row.
#[cfg(all(feature = "listen", wz_reads_on))]
fn values_heard(
    engine: &EngineHold<IpEngine>,
) -> (Arc<Mutex<Vec<usize>>>, wz_capi_port::EntityRow) {
    use wz_capi_port::{ListenerAsk, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    let heard = Arc::<Mutex<Vec<usize>>>::default();
    let into = heard.clone();
    let hears = SubscriberSink::shared(move |sample: &wz_session_core::sink::SampleRef<'_>| {
        let value = sample.payload.to_vec();
        assert_eq!(value.len(), VALUE);
        let number = u16::from_le_bytes([value[0], value[1]]);
        into.lock().unwrap().push(usize::from(number));
    });
    let declared = engine
        .declare_entity_on_wire(
            "demo/beside/**",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, hears),
        )
        .expect("the session declares the subscriber");
    (heard, declared.id)
}

/// A peer that stopped holds a session's callbacks up once, for the session's wait before close and an
/// eighth of it at most, whichever congestion control its query asked for: the reply that waited is refused,
/// and each after it at once, those of the next callback too. The other link is read meanwhile: what its peer
/// put is off the link inside the wait, and heard once the callback returned. The CONTROLS are the wait and
/// that the value was put in it. Turned red by a wait for each reply, by one as long as a reply made outside
/// a callback waits (`Session::rest_bound_us`), or by a link left to its stack (`Session::read_on`).
#[cfg(all(feature = "listen", wz_reads_on))]
#[test]
fn a_stopped_peer_holds_callbacks_up_once_and_no_other_link() {
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::sample::QosLevel;
    /// The wait before close of a program that states half a second.
    const HALF_US: u64 = 500_000;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    let all = |asks| QosLevel::from_parts(Priority::Data, asks, false);
    each_seed(|seed| {
        for asks in [CongestionControl::Block, CongestionControl::Drop] {
            let of = format!("{asks:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let stops = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let other = std::rc::Rc::new(sim.tcp_stand_in(beside, 0xc9, CatchAll::None));
            let waits = |tx_queue| TxQueueConf {
                wait_before_close_us: HALF_US,
                answers_block: true,
                ..tx_queue
            };
            let (engine, told) = answering_by(&waits, REPLIES, &sim, &[STAND_IN_AT, beside]);
            // The next callback, of the same query: the peer is read no further once it is owed. Its replies
            // are others: two of the same bytes are one made twice (`FinalHolds::say_refused`).
            let (into, clock) = (told.clone(), sim.clock());
            declare(&engine, "demo/long/*", move |engine, query, row| {
                for number in REPLIES..2 * REPLIES {
                    let came = reply_own(engine, query, row, &[number; LONG]);
                    into.lock().unwrap().push((came, clock.now_us()));
                }
            });
            let heard = values_heard(&engine).0;
            sim.steps_until(&engine, 0, "the peer to see each declaration", || {
                stops.seen(|s| s.declares) >= 3
            });
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            let unread = std::rc::Rc::new(std::cell::Cell::new(None));
            let (puts, looks) = (other.clone(), unread.clone());
            sim.beside_withheld_room(move || {
                puts.push("demo/beside/a", value(0));
                puts.turn_alone();
                let put = super::sim::unread_from(beside);
                beside_the_next_withheld_room(move || {
                    looks.set(Some((put > 0, super::sim::unread_from(beside))));
                });
            });
            let began = sim.clock().now_us();
            stops.send(Command::QueryOf(RID, "demo/long/a", all(asks)));
            sim.steps_until(&engine, 0, "each callback to return", || {
                told.lock().unwrap().len() == 2 * usize::from(REPLIES)
            });
            assert_eq!(unread.get(), Some((true, 0)), "read in the wait, {of}");
            let told = told.lock().unwrap().clone();
            let refused: Vec<_> = told.iter().filter(|(came, _)| came.is_err()).collect();
            assert!(refused.len() > usize::from(REPLIES), "{told:?}, {of}");
            let stood = refused[0].1 - began;
            assert!(
                (HALF_US..=HALF_US + HALF_US / 8).contains(&stood),
                "{stood} us, {of}"
            );
            assert!(
                refused.iter().all(|(_, at)| *at == refused[0].1),
                "{told:?}, {of}"
            );
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            #[cfg(feature = "link-facts")]
            assert_eq!(lost_on_links(&engine), refused.len() as u64, "{of}");
            assert_eq!(*heard.lock().unwrap(), [0], "{of}");
            let (_, errs, finals) = heard_of(&stops, RID);
            assert_eq!((errs, finals), (1, 1), "{of}");
            assert_eq!(engine.faces_up(), 2, "{of}");
        }
    });
}

/// What the other peer puts while a reply waits, more than its link's buffer holds, is read off its
/// link all the same, over a stream and as datagrams, until the session has no room for more: none of it
/// is handed over inside the callback, and all of it once the callback returned, in the order it was put.
/// Where the peer closes its session behind what it put, the link ends once all of that was heard. The
/// CONTROLS are the wait, and that the peer put as much as the session had room for. Turned red by a link
/// that is left to its stack once its own buffer is full (`parked::KeptRecords::keep_input`), by one
/// whose stack is read before what was kept of it, or by one that ends with values yet to hand over.
#[cfg(all(feature = "listen", wz_reads_on))]
#[test]
fn what_another_link_brings_beside_a_waiting_reply_is_kept_in_order() {
    /// The values put before each look of the wait.
    const EACH: usize = 16;
    /// The values the peer puts before its Close: past a link's buffer, within what is kept beside it.
    const CLOSES_AT: usize = 40;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    /// The other peer of a run, and how it goes on.
    #[derive(Clone)]
    struct Puts {
        by: std::rc::Rc<StandIn>,
        at: std::net::SocketAddr,
        closes: bool,
        made: std::rc::Rc<std::cell::Cell<usize>>,
        heard: Arc<Mutex<Vec<usize>>>,
    }
    fn put_more(puts: Puts) {
        assert!(puts.heard.lock().unwrap().is_empty(), "inside the callback");
        let made = puts.made.get();
        let closes = puts.closes && made >= CLOSES_AT;
        if closes {
            puts.by.send(Command::Close);
        }
        if closes || super::sim::unread_from(puts.at) > 0 {
            puts.by.turn_alone();
            beside_the_next_withheld_room(|| room_again(STAND_IN_AT));
            return;
        }
        for number in made..made + EACH {
            puts.by.push("demo/beside/a", value(number));
            puts.by.turn_alone();
        }
        puts.made.set(made + EACH);
        beside_the_next_withheld_room(move || put_more(puts));
    }
    for (stream, closes) in [(true, false), (true, true), (false, false)] {
        each_seed(|seed| {
            let of = format!("a stream {stream}, closes {closes}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let other = match stream {
                true => sim.tcp_stand_in(beside, 0xc9, CatchAll::None),
                false => sim.stand_in_as(beside, 0xc9, CatchAll::None),
            };
            let scheme = if stream { "tcp" } else { "udp" };
            let dial = [format!("tcp/{STAND_IN_AT}"), format!("{scheme}/{beside}")];
            let (engine, told) = answering_under(&waits_of(WAIT_US), REPLIES, &sim, &dial, |_| ());
            let puts = Puts {
                by: std::rc::Rc::new(other),
                at: beside,
                closes,
                made: std::rc::Rc::default(),
                heard: values_heard(&engine).0,
            };
            let of_puts = puts.clone();
            sim.beside_withheld_room(move || put_more(of_puts));
            asked(&sim, &engine, &router, &told);
            let made = puts.made.get();
            assert!(made > EACH, "CONTROL: {made} values, {of}");
            let came: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
            assert_eq!(came, [Ok(()); REPLIES as usize], "{of}");
            sim.give_room(STAND_IN_AT);
            sim.steps_until(&engine, 0, "every value to be heard", || {
                puts.heard.lock().unwrap().len() >= made && heard_of(&router, RID).2 == 1
            });
            let heard = puts.heard.lock().unwrap().clone();
            assert!(heard.into_iter().eq(0..made), "{of}");
            sim.rest(&engine);
            let up = if closes { 1 } else { 2 };
            assert_eq!(engine.faces_up(), up, "{of}");
        });
    }
}

/// A wait for a reply's room ends within a look at what another link brings, that link's own buffer full
/// already and the session's store taking the rest: neither the room it waits for nor the end of its
/// bound comes before. The CONTROL is that the buffer was full. Turned red by a wait that listens to a
/// link for as long as its buffer has room alone (`LinkSupervisor::owing_waits`).
#[cfg(all(feature = "listen", wz_reads_on))]
#[test]
fn a_waiting_reply_wakes_for_a_link_whose_buffer_is_full() {
    /// The values that fill the link's buffer and go on into the store.
    const FILLS: usize = 32;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let other = std::rc::Rc::new(sim.tcp_stand_in(beside, 0xc9, CatchAll::None));
        let (engine, told) = answering(&sim, &[STAND_IN_AT, beside]);
        let (heard, _row) = values_heard(&engine);
        let looked = std::rc::Rc::new(std::cell::Cell::new(None));
        let (puts, looks, clock) = (other.clone(), looked.clone(), sim.clock());
        sim.beside_withheld_room(move || {
            for number in 0..FILLS {
                puts.push("demo/beside/a", value(number));
                puts.turn_alone();
            }
            beside_the_next_withheld_room(move || {
                assert_eq!(super::sim::unread_from(beside), 0, "CONTROL: all read");
                let from_us = clock.now_us();
                puts.push("demo/beside/a", value(FILLS));
                puts.turn_alone();
                beside_the_next_withheld_room(move || {
                    let left = super::sim::unread_from(beside);
                    looks.set(Some((clock.now_us() - from_us, left)));
                    room_again(STAND_IN_AT);
                });
            });
        });
        asked(&sim, &engine, &router, &told);
        let (took_us, left) = looked.get().expect("CONTROL: three waits were made");
        assert!(took_us <= 1_000, "{took_us} us, seed {seed:#x}");
        assert_eq!(left, 0, "seed {seed:#x}");
        sim.give_room(STAND_IN_AT);
        sim.steps_until(&engine, 0, "every value to be heard", || {
            heard.lock().unwrap().len() > FILLS
        });
        assert!(heard.lock().unwrap().iter().copied().eq(0..=FILLS));
    });
}

/// A session closed, or the subscriber undeclared, while a reply waits in a callback with values of
/// another link's kept: none of them reaches the subscriber then. The close ends the wait, the replies
/// behind it refused, with no wait for room spent, and the callback returns to a session that is
/// closed; the subscriber's end leaves every reply told sent. The CONTROL is that values were put
/// before. Turned red by what was kept handed to a subscriber that is gone, or by a wait that goes on
/// past the end of its session.
#[cfg(all(feature = "listen", wz_reads_on))]
#[test]
fn an_end_beside_a_waiting_reply_hands_over_nothing_kept() {
    use wz_capi_port::SessionDrive;
    /// The values put before the end: past a link's buffer, within what is kept beside it.
    const PUT: usize = 48;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    for closes in [true, false] {
        each_seed(|seed| {
            let of = format!("closes {closes}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let other = std::rc::Rc::new(sim.tcp_stand_in(beside, 0xc9, CatchAll::None));
            let (engine, told) = answering(&sim, &[STAND_IN_AT, beside]);
            let (heard, row) = values_heard(&engine);
            let ended_us = std::rc::Rc::new(std::cell::Cell::new(None));
            let (puts, ends, at_us, clock) =
                (other.clone(), engine.clone(), ended_us.clone(), sim.clock());
            sim.beside_withheld_room(move || {
                for number in 0..PUT {
                    puts.push("demo/beside/a", value(number));
                    puts.turn_alone();
                }
                beside_the_next_withheld_room(move || {
                    assert_eq!(super::sim::unread_from(beside), 0, "CONTROL: all read");
                    if closes {
                        SessionDrive::close(&*ends);
                    } else {
                        let _ = ends.undeclare_entity(row);
                        room_again(STAND_IN_AT);
                    }
                    // The close's own drain waits for the peer first.
                    at_us.set(Some(clock.now_us()));
                });
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            router.send(asks(RID, "demo/long/a"));
            if closes {
                sim.steps_until_closed(&engine, "the close");
            } else {
                sim.steps_until(&engine, 0, "the callback to return", || {
                    told.lock().unwrap().len() >= usize::from(REPLIES)
                });
                sim.give_room(STAND_IN_AT);
                sim.rest(&engine);
            }
            let ended_us = ended_us.get().expect("CONTROL: a wait was made");
            let told = told.lock().unwrap().clone();
            assert_eq!(
                told.len(),
                usize::from(REPLIES),
                "the callback returned, {of}"
            );
            let (last, last_us) = told[told.len() - 1];
            assert_eq!(last.is_err(), closes, "{of}");
            if closes {
                assert!(
                    last_us - ended_us < WAIT_US,
                    "{last_us} from {ended_us}, {of}"
                );
            }
            assert!(heard.lock().unwrap().is_empty(), "{of}");
        });
    }
}

/// A queryable undeclared while a reply of its own callback waits is let go of with nothing taken from
/// under the callback: every reply is told sent and heard, the query ends once, and no query after it is
/// answered. The CONTROL is that a wait was made. Turned red by an undeclare that ends the query the
/// callback still answers, or that waits for the callback it is made in.
#[cfg(all(feature = "listen", wz_reads_on))]
#[test]
fn a_queryable_undeclared_beside_its_own_waiting_reply_answers_to_its_end() {
    use wz_capi_port::{ListenerAsk, QueryableSink, WireKey};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.steps_until(&engine, 0, "the link to be up", || engine.faces_up() == 1);
        let told = Told::default();
        let (into, clock) = (told.clone(), sim.clock());
        sim.reads_for_itself(true);
        let session = EngineHold::downgrade(&engine);
        let answers = QueryableSink::shared(move |query, row, _queryable| {
            let engine = session.upgrade().expect("the session answering its query");
            for number in 0..REPLIES {
                let came = reply_own(&engine, query, row, &[number; LONG]);
                into.lock().unwrap().push((came, clock.now_us()));
            }
        });
        let ask = ListenerAsk::queryable(
            wz_session_core::locality::Locality::Remote,
            false,
            false,
            answers,
        );
        let row = engine
            .declare_entity_on_wire("demo/long/**", WireKey::literal(), None, ask)
            .expect("the session declares the queryable")
            .id;
        let waited = std::rc::Rc::new(std::cell::Cell::new(false));
        let (ends, waits) = (engine.clone(), waited.clone());
        sim.beside_withheld_room(move || {
            waits.set(true);
            let _ = ends.undeclare_entity(row);
            room_again(STAND_IN_AT);
        });
        asked(&sim, &engine, &router, &told);
        assert!(waited.get(), "CONTROL: a wait was made");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        let came: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
        assert_eq!(came, [Ok(()); REPLIES as usize], "seed {seed:#x}");
        assert_eq!(heard_of(&router, RID), (usize::from(REPLIES), 0, 1));
        router.send(asks(RID + 1, "demo/long/a"));
        sim.rest(&engine);
        assert_eq!(heard_of(&router, RID + 1), (0, 0, 1), "seed {seed:#x}");
        assert_eq!(told.lock().unwrap().len(), usize::from(REPLIES));
    });
}

/// Two sessions that each answer the other's get inside a callback, more than the streams between them
/// hold, each wait for the other to read: the wait of each reads its own link on, which is the room the
/// other waits for, so every reply of both is told sent and comes whole, with no wait spent. Answers
/// longer than what each may keep of the other's stand still, and end at the bound of a wait: some are
/// refused, both gets end, and the link stays. Alike whichever callback begins first. The CONTROL is that
/// both callbacks were under way at once.
/// Turned red by a wait that reads nothing of its link (`Session::read_on`), after which each waits for a
/// peer that waits for it.
#[cfg(all(feature = "listen", feature = "query", wz_reads_on))]
#[test]
fn two_sessions_that_answer_each_other_in_their_callbacks_make_each_others_room() {
    use super::get::{ask, remote_get};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    /// The replies of each answer that a session takes off its link beside its own, and more than it does.
    const FIT: u8 = if KEPT < 16_384 { 1 } else { REPLIES };
    const PAST: u8 = 48;
    /// Of the two answers, a part shorter than one reply lies between the sessions at once.
    const WINDOW: usize = 1_024;
    /// More steps than both answers take.
    const STEPS: usize = 4_096;
    /// A session and whether its callback is under way.
    type End = (EngineHold<IpEngine>, Arc<AtomicBool>);
    /// What the threads of both sessions do beside a wait of one of them: one inside its callback waits
    /// too, reading on, and one outside steps, which is where its own callback begins.
    fn both_go_on(ends: [End; 2], waits: Rc<Cell<usize>>) {
        waits.set(waits.get() + 1);
        let (next, count) = (ends.clone(), waits.clone());
        beside_the_next_withheld_room(move || both_go_on(next, count));
        for (engine, inside) in &ends {
            if inside.load(Ordering::SeqCst) {
                engine.reads_on_beside();
            } else {
                super::sim::step_beside(engine);
            }
        }
    }
    let far = std::net::IpAddr::from([10, 0, 0, 3]);
    let answers = |replies: u8, far_first: bool| {
        move |seed: u64| {
            let sim = Sim::new(seed);
            sim.reads_for_itself(true);
            let at = std::net::SocketAddr::new(super::sim::SESSION_HOST, 7447);
            let of = |zid, whatami| {
                super::client_config()
                    .with(|config| CoopConfig {
                        whatami,
                        tx_queue: TxQueueConf {
                            wait_before_close_us: WAIT_US,
                            expiry_keeps_session: true,
                            ..one_batch_a_lane(config.tx_queue)
                        },
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(zid),
                        ..asks
                    })
            };
            let near_config = of(0xa1, wz_session_core::WhatAmI::Peer);
            let near = sim.open_ip_on(
                super::sim::SESSION_HOST,
                near_config.listen(vec![format!("tcp/{at}")]),
            );
            let far = {
                let _near_turned = sim.beside(&near);
                let config = of(0xc1, wz_session_core::WhatAmI::Client);
                sim.open_ip_on(far, config.dial(vec![format!("tcp/{at}")]))
            };
            let [near_inside, far_inside] = [(); 2].map(|()| Arc::<AtomicBool>::default());
            let both = Arc::<AtomicBool>::default();
            let refused = Arc::<AtomicUsize>::default();
            for (engine, key, own, other) in [
                (&near, "demo/near", &near_inside, &far_inside),
                (&far, "demo/far", &far_inside, &near_inside),
            ] {
                let (own, other, both) = (own.clone(), other.clone(), both.clone());
                let refused = refused.clone();
                declare(engine, key, move |engine, query, row| {
                    own.store(true, Ordering::SeqCst);
                    both.fetch_or(other.load(Ordering::SeqCst), Ordering::SeqCst);
                    for number in 0..replies {
                        if reply_own(engine, query, row, &[number; LONG]).is_err() {
                            refused.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    own.store(false, Ordering::SeqCst);
                });
            }
            {
                let _far_turned = sim.beside(&far);
                sim.steps_until(&near, 0, "the sessions' link", || near.faces_up() == 1);
                sim.rest(&near);
            }
            sim.bound_streams(WINDOW);
            let waits = Rc::<Cell<usize>>::default();
            let (ends, counts) = (
                [(near.clone(), near_inside), (far.clone(), far_inside)],
                waits.clone(),
            );
            sim.beside_withheld_room(move || both_go_on(ends, counts));
            let began = sim.clock().now_us();
            let opts = remote_get()
                .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
            let legs = [(&far, "demo/near"), (&near, "demo/far")].map(|(engine, key)| {
                let (asked, leg) = ask(&**engine, key, &opts, None);
                asked.expect("the get is sent");
                leg
            });
            // Each in its turn, and never handed to the world, whose turns come inside the socket wait of
            // the one stepped: that one could read nothing until the other's callback was over, where a
            // reader asleep on its socket wakes with the first byte that callback sends.
            let ended = || legs.iter().all(|leg| leg.lock().unwrap().ended);
            let mut turns = [&near, &far];
            turns.rotate_left(usize::from(far_first));
            for engine in turns.into_iter().cycle().take(STEPS) {
                if ended() {
                    break;
                }
                super::sim::step_beside(engine);
            }
            assert!(ended(), "both gets end, seed {seed:#x}");
            beside_the_next_withheld_room(|| ());
            assert!(waits.get() > 0, "CONTROL: a wait was made");
            assert!(both.load(Ordering::SeqCst), "CONTROL, seed {seed:#x}");
            let refused = refused.load(Ordering::SeqCst);
            let waited_us = sim.clock().now_us() - began;
            if replies > FIT {
                assert!(refused > 0, "seed {seed:#x}");
                assert!(waited_us <= 3 * WAIT_US, "{waited_us} us, seed {seed:#x}");
                assert_eq!(near.faces_up(), 1, "the link stays, seed {seed:#x}");
                return;
            }
            assert_eq!(refused, 0, "seed {seed:#x}");
            assert!(waited_us < WAIT_US, "{waited_us} us, seed {seed:#x}");
            for leg in &legs {
                assert_eq!(leg.lock().unwrap().replies.len(), usize::from(replies));
            }
        }
    };
    for far_first in [false, true] {
        each_seed(answers(FIT, far_first));
        each_seed(answers(PAST, far_first));
    }
}

/// Replies whose peer reads slowly wait in their callback for as long as it reads, past the lease and
/// past every wait for room: each is told sent, the link stays, and the peer has them whole. The
/// session's other link stays too, its peer told KeepAlives meanwhile and heard by those it sent. The
/// CONTROL is the time the callback took. Turned red by a wait bounded by the clock and not by what the
/// peer took (`Session::progress_left_us`), by a lease that ends the link its own reader could not read
/// meanwhile, or by a wait that leaves the other link silent (`Session::keep_links`).
#[cfg(wz_runtime_link_owes)]
#[test]
fn a_callback_waits_past_the_lease_for_a_peer_that_reads() {
    /// At this pace the peer takes a reply within the time the stand-in keeps a message's fragments,
    /// and what the callback answers in more than its lease.
    const US_A_BYTE: u64 = 100;
    const REPLIES: u8 = 32;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    let dial: &[_] = if cfg!(all(feature = "listen", wz_reads_on)) {
        &[STAND_IN_AT, beside]
    } else {
        &[STAND_IN_AT]
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let _other = sim.tcp_stand_in(beside, 0xc9, CatchAll::None);
        let (engine, told) = answering_with(REPLIES, &sim, dial);
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        #[cfg(all(feature = "listen", wz_reads_on))]
        sim.record_writes_from(super::sim::SESSION_HOST);
        sim.fill_stack_of(STAND_IN_AT, Some(US_A_BYTE));
        let began = sim.clock().now_us();
        router.send(asks(RID, "demo/long/a"));
        sim.steps_until(&engine, 0, "the callback to return", || {
            told.lock().unwrap().len() == usize::from(REPLIES)
        });
        let took_ms = (sim.clock().now_us() - began) / 1_000;
        assert!(took_ms > super::ROUTER_LEASE_MS, "CONTROL: {took_ms} ms");
        let came: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
        assert_eq!(came, [Ok(()); REPLIES as usize], "seed {seed:#x}");
        #[cfg(all(feature = "listen", wz_reads_on))]
        {
            let streams = sim.recorded_writes().len();
            assert!(streams > 0, "the other link heard nothing, seed {seed:#x}");
            sim.keeps_alive(streams - 1, began, super::client_config().lease_ms, 0);
        }
        sim.read_full_stack_at(Some(1));
        sim.steps_with_time(&engine, 1, "the answer to be read", || {
            assert_eq!(engine.faces_up(), dial.len(), "each stays, seed {seed:#x}");
            heard_of(&router, RID).2 == 1
        });
        let came: Vec<_> = heard(&router)
            .iter()
            .map(|payload| (payload[0], payload.len()))
            .collect();
        let sent: Vec<_> = (0..REPLIES).map(|number| (number, LONG)).collect();
        let lost = (engine.answers_expired(), engine.replies_unheld());
        assert_eq!((came, lost), (sent, (0, 0)), "seed {seed:#x}");
        assert_eq!(heard_of(&router, RID), (usize::from(REPLIES), 0, 1));
    });
}

/// A reply the program makes outside a callback, its wait for room spent, is refused alone: those the
/// session holds of the same answer, each told as sent, reach the router once the link has room, the
/// Err that says the answer is short and its Final after them. The next reply waits for nothing, as the
/// peer took nothing since. The CONTROLS are the replies held and the wait made. Turned red by a
/// last ask that spends what the link is owed with the reply (`Session::reply_behind_owed`), by a form
/// that writes no plan and refuses the reply at once (`Session::reply_waits`), or by a refusal no
/// link counts (`Session::refused_reply_lost`).
#[test]
fn a_reply_whose_wait_is_spent_is_refused_alone() {
    use super::queryable::reply_kept;
    use wz_capi_port::QueryRow;
    /// More replies than any form's link takes before the session holds one.
    const MOST: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering(&sim, &[STAND_IN_AT]);
        let kept: Arc<Mutex<Option<(QueryRow, usize)>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, query, row| {
            // How much the link takes itself is its form's.
            let mut made = 0;
            while !engine.owes_answers() && made < MOST {
                reply_own(engine, query, row, &[0x5a; 512]).expect("taken, or held for the link");
                made += 1;
            }
            let row = engine.keep_query(row).expect("room to keep the query");
            *into.lock().unwrap() = row.map(|row| (row, made));
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 2
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(asks(RID, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            kept.lock().unwrap().is_some()
        });
        let (row, held) = kept.lock().unwrap().take().expect("the kept query");
        assert!(engine.owes_answers(), "CONTROL: held none of {held}");
        assert_eq!(heard_of(&router, RID), (0, 0, 0), "CONTROL: none left");
        for made in 1..=2 {
            let began = sim.clock().now_us();
            let spent = reply_kept(&engine, row, "demo/held/a", &[made; LONG]);
            assert_eq!(spent, Err(ReplyError::NoRoom), "seed {seed:#x}");
            let waited = sim.clock().now_us() - began;
            assert_eq!(
                waited >= WAIT_US / 2,
                made == 1,
                "{waited} us, reply {made}"
            );
        }
        assert_eq!(engine.answers_expired(), 0, "seed {seed:#x}");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        engine.release_query(row);
        sim.rest(&engine);
        assert_eq!(heard_of(&router, RID), (held, 1, 1), "seed {seed:#x}");
        #[cfg(feature = "session-counts")]
        assert_eq!(lost(&engine), 2, "each refused, seed {seed:#x}");
    });
}

/// The replies a program's callback is refused for want of room are counted lost on their link as the
/// answer ends, each once, whoever drives the session, and the answer ends once the link has room. Turned red
/// by a session its program drives that counts none of them (`Session::refused_reply_lost`), or whose Err
/// and Final stay behind the chain of a reply it was refused (`Session::reply_lacks_room`).
#[cfg(all(feature = "app-transport", feature = "link-facts"))]
#[test]
fn the_replies_a_step_is_refused_are_counted_whoever_drives_the_session() {
    for driven in [false, true] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let (engine, told) = answering(&sim, &[STAND_IN_AT]);
            sim.reads_for_itself(false);
            if driven {
                engine.driven_by_program();
            }
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            let from_us = sim.clock().now_us();
            router.send(asks(RID, "demo/long/a"));
            sim.steps_until(&engine, 0, "the callback to return", || {
                told.lock().unwrap().len() == usize::from(REPLIES)
            });
            let refused = {
                let told = told.lock().unwrap();
                assert!(told.iter().all(|(_, at_us)| *at_us == from_us), "a wait");
                told.iter().filter(|(came, _)| came.is_err()).count()
            };
            assert!(refused > 1, "CONTROL: {refused} refused, seed {seed:#x}");
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            let went = usize::from(REPLIES) - refused;
            assert_eq!(heard_of(&router, RID), (went, 1, 1), "seed {seed:#x}");
            assert_eq!(
                lost_on_links(&engine),
                refused as u64,
                "{driven}, seed {seed:#x}"
            );
        });
    }
}

/// A reply refused to a program that drives its session is lost where the program lets the query go
/// without it, and not where it makes it again and it goes. Turned red by a refusal counted as it is
/// told (`FinalHolds::say_refused`), or by one a driven session counts nowhere.
#[cfg(all(
    feature = "app-transport",
    feature = "link-facts",
    wz_runtime_link_owes
))]
#[test]
fn a_reply_a_driving_program_makes_again_is_not_lost() {
    use super::queryable::reply_kept;
    for again in [false, true] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let (engine, _) = answering(&sim, &[STAND_IN_AT]);
            sim.reads_for_itself(false);
            let row = keeps_a_query(&sim, &engine, &router);
            engine.driven_by_program();
            sim.withhold_room(STAND_IN_AT);
            let reply = |number| reply_kept(&engine, row, "demo/held/a", &[number; LONG]);
            let went = (0..REPLIES).take_while(|number| reply(*number).is_ok());
            let went = went.count();
            assert!(went < usize::from(REPLIES), "CONTROL: none was refused");
            assert_eq!(lost_on_links(&engine), 0, "one may still be made again");
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            if again {
                assert_eq!(reply(went as u8), Ok(()), "seed {seed:#x}");
            }
            engine.release_query(row);
            sim.rest(&engine);
            let (came, short) = (went + usize::from(again), usize::from(!again));
            assert_eq!(heard_of(&router, RID), (came, short, 1), "seed {seed:#x}");
            assert_eq!(
                lost_on_links(&engine),
                short as u64,
                "again {again}, seed {seed:#x}"
            );
        });
    }
}

/// Scene C of a close behind a full link: the close of a session over the host's stream writes each reply
/// that was told taken, and the end of the answer, whoever drives the session: a stream full as it
/// begins takes them once its peer reads again, long past a send's wait for room. One whose peer reads
/// no more holds the close for a link's linger at most, once, and is waited for no more, and each reply
/// it never took is counted lost. Turned red by a close that offers such a link what it holds once
/// (`Session::room_comes`, `Session::drain_links`) or for as long as a send waits
/// (`Session::close_wait_us`), that leaves what it is owed past that, or that counts none of it
/// (`Session::leave_unwritten`).
#[cfg(all(
    feature = "app-transport",
    feature = "link-facts",
    wz_runtime_link_owes
))]
#[test]
fn a_close_waits_for_a_hosts_full_link_and_writes_every_reply_it_took() {
    use super::queryable::reply_kept;
    /// The bytes of a reply a batch holds several of, so a full link takes some.
    const SHORT: usize = 300;
    const LINGER_US: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;
    // How long a send waits, and when the peer reads again, where it does.
    let peers = [
        (WAIT_US, Some(40 * WAIT_US)),
        (500_000, Some(3_000_000)),
        (WAIT_US, None),
    ];
    for (peer, driven) in peers.iter().flat_map(|peer| [(peer, false), (peer, true)]) {
        let &(wait_us, reads_us) = peer;
        let reads_again = reads_us.is_some();
        each_seed(|seed| {
            let case = format!("driven {driven}, reads again {reads_us:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let (engine, _) = answering_within(wait_us, REPLIES, &sim, &[STAND_IN_AT]);
            sim.reads_for_itself(false);
            let row = keeps_a_query(&sim, &engine, &router);
            if driven {
                engine.driven_by_program();
            }
            sim.withhold_room(STAND_IN_AT);
            let reply = |number| reply_kept(&engine, row, "demo/held/a", &[number; SHORT]);
            let (mut took, mut refused) = (0, 0);
            for number in 0..u8::MAX {
                let made_us = sim.clock().now_us();
                match reply(number) {
                    Ok(()) => took += 1,
                    Err(_) => refused += 1,
                }
                if refused != 0 || sim.clock().now_us() != made_us {
                    break;
                }
            }
            assert_ne!(took, 0, "CONTROL: {case}");
            engine.release_query(row);
            // The close's looks for room pass the time, at whose end the peer reads.
            sim.spend_idle_waits();
            let from_us = sim.clock().now_us();
            if let Some(reads_us) = reads_us {
                sim.room_again_at(STAND_IN_AT, from_us + reads_us);
            } else {
                // It hangs, and so does not end the link once the session's own lease is over.
                router.freeze();
            }
            super::warnings::keep();
            let _ = super::warnings::take_of_links();
            wz_capi_port::SessionDrive::close(&*engine);
            let told = super::warnings::take_of_links();
            let spent_us = sim.clock().now_us() - from_us;
            for _ in 0..=took {
                sim.turn();
            }
            let (heard, ends) = if reads_again { (took, 1) } else { (0, 0) };
            let (came, _, ended) = heard_of(&router, RID);
            let counted = engine.messages_lost_on_the_books();
            let of = (took, refused, spent_us, counted);
            assert_eq!((came, ended), (heard, ends), "{case}: {of:?}");
            let least_us = reads_us.unwrap_or(WAIT_US);
            let waited = least_us..=LINGER_US + WAIT_US;
            assert!(waited.contains(&spent_us), "{case}: {spent_us}");
            // The Final of the answer is one message more.
            let unended = usize::from(!reads_again);
            let lost = (took - heard + refused + unended) as u64;
            assert_eq!(counted, lost, "{case}: {of:?}");
            if reads_again {
                assert_eq!(told, Vec::<String>::new(), "{case}");
            } else {
                let line = format!("{} messages of ", took + 1);
                assert!(
                    told.len() == 1 && told[0].contains(&line),
                    "{case}: {told:?}"
                );
            }
        });
    }
}

/// A blocking put its program gave up partway holds nothing of its link up, whichever channel and
/// priority it rode: once the peer reads again the end of an answer its link was owed leaves in the next
/// step, the program sending nothing more, and so does a declaration, and a reliable put is taken. So it is
/// where the program drives the session, whose put is refused at once, and where the library does, whose
/// put waited. The CONTROLS are that the put was refused with a part of it written, and that the answer's
/// end was held up while the peer read nothing. Turned red by a chain kept for a program that may not come
/// back (`wz_session_core::tx_deadline::waits_for_no_maker`).
#[cfg(all(feature = "app-transport", wz_runtime_link_owes))]
#[test]
fn a_put_the_program_gave_up_holds_nothing_of_its_link_up() {
    use wz_capi_port::{SessionDrive, WireKey};
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::reliability::Reliability;
    /// Far more than the link's own buffers hold.
    const GIVEN_UP: usize = 200_000;
    #[derive(Clone, Copy, Debug)]
    enum After {
        End,
        Put,
        Declaration,
    }
    let given_up = |driven: bool, reliability, priority, after| {
        let of = format!("driven {driven}, {reliability:?}, {priority:?}, {after:?}");
        let sim = Sim::new(1);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let config = sim
            .config()
            .with(|config| CoopConfig {
                tx_queue: waits_of(WAIT_US)(TxQueueConf {
                    expiry_keeps_session: true,
                    ..config.tx_queue
                }),
                ..config
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let engine = match driven {
            true => sim.open_ip_begun(config),
            false => sim.open_ip(config),
        };
        sim.steps_until(&engine, 0, "the link to be up", || engine.faces_up() == 1);
        let kept: Arc<Mutex<Option<wz_capi_port::QueryRow>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, _, row| {
            *into.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(RID, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        let put = |payload: &[u8], priority, reliability| {
            let options = PublishOptions::put()
                .with_priority(priority)
                .with_reliability(reliability)
                .with_congestion_control(CongestionControl::Block);
            engine
                .publish_on_wire_all("demo/down", &WireKey::literal(), payload, &options)
                .is_ok()
        };
        sim.cut_the_next_write(STAND_IN_AT, 194);
        assert!(!put(&[7; GIVEN_UP], priority, reliability), "CONTROL: {of}");
        assert_eq!(sim.cut_writes().len(), 1, "CONTROL: {of}");
        let declares = router.seen(|s| s.declares);
        match after {
            After::End => {
                let row = kept.lock().unwrap().take().expect("the kept query");
                engine.release_query(row);
            }
            After::Put => {}
            After::Declaration => declare(&engine, "demo/after/**", |_, _, _| ()),
        }
        for _ in 0..4 {
            SessionDrive::step_once(&*engine, 0).expect("the session steps");
            sim.turn();
        }
        assert_eq!(heard_of(&router, RID).2, 0, "CONTROL: {of}");
        sim.give_room(STAND_IN_AT);
        SessionDrive::step_once(&*engine, 0).expect("the session steps");
        sim.turn();
        match after {
            After::End => assert_eq!(heard_of(&router, RID), (0, 0, 1), "{of}"),
            After::Put => {
                assert!(put(b"after", Priority::Data, Reliability::Reliable), "{of}");
                sim.rest(&engine);
                let heard = router.seen(|s| s.samples.clone());
                assert_eq!(heard, [("demo/down".into(), b"after".to_vec())], "{of}");
            }
            After::Declaration => {
                assert_eq!(router.seen(|s| s.declares), declares + 1, "{of}");
            }
        }
        assert_eq!(engine.faces_up(), 1, "{of}");
        assert!(!router.ended(), "{of}");
    };
    for driven in [true, false] {
        for reliability in [Reliability::Reliable, Reliability::BestEffort] {
            for priority in [Priority::RealTime, Priority::Data, Priority::Background] {
                for after in [After::End, After::Put, After::Declaration] {
                    given_up(driven, reliability, priority, after);
                }
            }
        }
    }
}

/// An answer short of replies refused for want of room is told so, by one Err ahead of its Final, however
/// many others go after them, and the link counts each of those refused lost once. The CONTROL is as
/// many refused as the query remembers, each made again once the others went: the answer is whole, and
/// none is lost. Those refused cross in fragments, the others in a frame each. Turned red by a refused
/// reply taken for made again as another goes, or for another refused
/// (`FinalHolds::reply_went`, `FinalHolds::say_refused`).
#[cfg(all(
    feature = "app-transport",
    feature = "link-facts",
    wz_runtime_link_owes
))]
#[test]
fn an_answer_short_of_a_reply_is_told_so_whatever_goes_after_it() {
    use super::queryable::reply_kept;
    const OTHERS: usize = 5_000;
    // Numbers from each of these: the second and the third refuse one reply that agrees with one of the
    // others in fifteen bits of a hash of 64 (FNV-1a, folded).
    for (from, refuses, again) in [
        (0, 4, true),
        (4_000_000, 1, false),
        (7_000_000, 1, false),
        (3_000_000, 1_507, false),
    ] {
        let sim = Sim::new(1);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering(&sim, &[STAND_IN_AT]);
        sim.reads_for_itself(false);
        let row = keeps_a_query(&sim, &engine, &router);
        engine.driven_by_program();
        sim.withhold_room(STAND_IN_AT);
        let reply = |number: usize, len| {
            let mut value = vec![0; len];
            value[..8].copy_from_slice(&(number as u64).to_le_bytes());
            reply_kept(&engine, row, "demo/held/a", &value)
        };
        let mut numbers = from..;
        let mut refused = Vec::new();
        let mut went = 0;
        for number in numbers.by_ref() {
            match reply(number, LONG) {
                Ok(()) => went += 1,
                told => {
                    assert_eq!(told, Err(ReplyError::NoRoom));
                    refused.push(number);
                }
            }
            if refused.len() == refuses {
                break;
            }
        }
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        for number in numbers.take(OTHERS) {
            assert_eq!(reply(number, 16), Ok(()), "from {from}");
            sim.rest(&engine);
        }
        if again {
            for number in refused.drain(..).rev() {
                assert_eq!(reply(number, LONG), Ok(()), "from {from}");
                sim.rest(&engine);
                went += 1;
            }
        }
        engine.release_query(row);
        sim.rest(&engine);
        let short = usize::from(!refused.is_empty());
        assert_eq!(
            (lost_on_links(&engine), heard_of(&router, RID)),
            (refused.len() as u64, (went + OTHERS, short, 1)),
            "from {from}"
        );
    }
}

/// A reply the program makes outside a callback on a link that still owes its peer declarations, which
/// leave before it, is refused once its wait is spent, and lost on that link once. The CONTROL is that
/// the declarations were owed throughout: the router hears them once the link has room. Turned red by
/// the last pass over such a link, which hands it no reply to refuse (`OwnMsg::passed_over`).
#[cfg(all(wz_plans, feature = "session-counts"))]
#[test]
fn a_reply_refused_behind_declarations_owed_is_lost_once() {
    use super::queryable::reply_kept;
    use wz_capi_port::QueryRow;
    const DECLARED: usize = 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering(&sim, &[STAND_IN_AT]);
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, _, row| {
            let row = engine.keep_query(row).expect("room to keep the query");
            into.lock().unwrap().extend(row);
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 2
        });
        router.send(Command::Query(RID, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            !kept.lock().unwrap().is_empty()
        });
        sim.rest(&engine);
        let row = kept.lock().unwrap()[0];
        let before = router.seen(|s| s.declares);
        sim.withhold_room(STAND_IN_AT);
        for number in 0..DECLARED {
            declare(&engine, &format!("demo/beside/{number}"), |_, _, _| {});
        }
        assert_eq!(lost(&engine), 0, "CONTROL, seed {seed:#x}");
        let spent = reply_kept(&engine, row, "demo/held/a", &[0xa5; 512]);
        assert_eq!(spent, Err(ReplyError::NoRoom), "seed {seed:#x}");
        assert_eq!(router.seen(|s| s.declares), before, "CONTROL: owed");
        sim.give_room(STAND_IN_AT);
        engine.release_query(row);
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.declares), before + DECLARED, "CONTROL");
        assert_eq!(heard_of(&router, RID), (0, 1, 1), "seed {seed:#x}");
        assert_eq!(lost(&engine), 1, "seed {seed:#x}");
    });
}

/// Replies the program makes outside a callback wait for as long as their peer reads, past the lease and
/// past every wait for room: each is told sent, the link stays, and the peer has them whole. Where the
/// thread that waits is the build's one, the session's other link hears its KeepAlives meanwhile. The
/// CONTROL is the time the replies took. Turned red by a reply refused at once, by a wait bounded by the
/// clock (`Session::progress_left_us`), or by one that leaves the other link silent
/// (`Session::keep_links`).
#[cfg(wz_runtime_link_owes)]
#[test]
fn replies_made_outside_a_callback_wait_for_a_peer_that_reads_slowly() {
    use super::queryable::reply_kept;
    /// At this pace the peer takes a reply within the time the stand-in keeps a message's fragments,
    /// and the replies together in more than its lease.
    const US_A_BYTE: u64 = 100;
    const REPLIES: u8 = 32;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    let dial: &[_] = if cfg!(all(feature = "listen", not(feature = "threads"))) {
        &[STAND_IN_AT, beside]
    } else {
        &[STAND_IN_AT]
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let _other = sim.tcp_stand_in(beside, 0xc9, CatchAll::None);
        let (engine, _) = answering(&sim, dial);
        let row = keeps_a_query(&sim, &engine, &router);
        #[cfg(all(feature = "listen", not(feature = "threads")))]
        sim.record_writes_from(super::sim::SESSION_HOST);
        sim.fill_stack_of(STAND_IN_AT, Some(US_A_BYTE));
        let began = sim.clock().now_us();
        for number in 0..REPLIES {
            let came = reply_kept(&engine, row, "demo/held/a", &[number; LONG]);
            assert_eq!(came, Ok(()), "reply {number}, seed {seed:#x}");
        }
        let took_ms = (sim.clock().now_us() - began) / 1_000;
        assert!(took_ms > super::ROUTER_LEASE_MS, "CONTROL: {took_ms} ms");
        #[cfg(all(feature = "listen", not(feature = "threads")))]
        {
            let streams = sim.recorded_writes().len();
            assert!(streams > 0, "the other link heard nothing, seed {seed:#x}");
            sim.keeps_alive(streams - 1, began, super::client_config().lease_ms, 0);
        }
        engine.release_query(row);
        sim.read_full_stack_at(Some(1));
        sim.steps_with_time(&engine, 1, "the answer to be read", || {
            assert_eq!(engine.faces_up(), dial.len(), "seed {seed:#x}");
            heard_of(&router, RID).2 == 1
        });
        let came: Vec<_> = heard(&router)
            .iter()
            .map(|payload| (payload[0], payload.len()))
            .collect();
        let sent: Vec<_> = (0..REPLIES).map(|number| (number, LONG)).collect();
        let lost = (engine.answers_expired(), engine.replies_unheld());
        assert_eq!((came, lost), (sent, (0, 0)), "seed {seed:#x}");
        assert_eq!(heard_of(&router, RID), (usize::from(REPLIES), 0, 1));
    });
}

/// A session linked to the router at [`STAND_IN_AT`] whose callbacks wait for no room: what its link
/// takes no more of their `replies` replies is held.
#[cfg(all(
    wz_behind_waiters,
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
fn holding(replies: u8, sim: &Sim) -> (EngineHold<IpEngine>, Told) {
    use wz_session_core::policy::CallbackReplyWaits;
    let dial = [format!("tcp/{STAND_IN_AT}")];
    answering_under(&waits_of(WAIT_US), replies, sim, &dial, |policy| {
        policy
            .select_callback_reply_waits(CallbackReplyWaits::Off)
            .expect("the build's domain holds it");
    })
}

/// A peer that never stops reading, and whose host says so a lump at a time, is given up by no reply
/// made outside a callback, though its lumps lie four seconds apart and the session's messages wait half
/// a second: every one is told sent, and the router hears each. The CONTROLS are the longest call and
/// more than one lump read. Turned red by such a reply given up by the session's wait
/// (`SendWait::of_a_late_answer`).
#[cfg(all(feature = "listen", wz_runtime_link_owes))]
#[test]
fn a_reply_made_outside_a_callback_waits_for_a_peer_that_reads_in_lumps() {
    use super::queryable::reply_kept;
    /// The stack tells of 87,381 bytes at a time, so of a lump each 4.02 s.
    const US_A_BYTE: u64 = 46;
    const LUMP_US: u64 = 4_000_000;
    const PUT_US: u64 = 500_000;
    const REPLIES: u8 = 100;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering_within(PUT_US, 0, &sim, &[STAND_IN_AT]);
        let row = keeps_a_query(&sim, &engine, &router);
        sim.fill_stack_in_lumps_of(STAND_IN_AT, Some(US_A_BYTE));
        let (mut longest_us, mut waits) = (0, 0);
        for number in 0..REPLIES {
            let from_us = sim.clock().now_us();
            let came = reply_kept(&engine, row, "demo/held/a", &[number; LONG]);
            let took_us = sim.clock().now_us() - from_us;
            assert_eq!(came, Ok(()), "reply {number}, {took_us} us, seed {seed:#x}");
            longest_us = longest_us.max(took_us);
            waits += u32::from(took_us > PUT_US);
        }
        let read = (longest_us, waits);
        assert!(longest_us > LUMP_US, "CONTROL: {read:?}, seed {seed:#x}");
        assert!(waits > 1, "CONTROL: {read:?}, seed {seed:#x}");
        engine.release_query(row);
        sim.read_full_stack_at(Some(1));
        sim.steps_with_time(&engine, 1, "the answer to be read", || {
            heard_of(&router, RID).2 == 1
        });
        let lost = (engine.answers_expired(), engine.replies_unheld());
        assert_eq!(lost, (0, 0), "seed {seed:#x}");
        assert_eq!(heard_of(&router, RID), (usize::from(REPLIES), 0, 1));
    });
}

/// A peer that stopped has a blocking put wait what the session states, and a reply made outside a
/// callback five seconds, counted from the last the peer took and not from the call: a reply after the
/// put waits what is left of them, and whatever comes after that reply is refused at once. Turned red by
/// a put given the wait of a reply, or by a peer waited for anew by each (`Session::progress_left_us`).
#[cfg(all(feature = "listen", wz_runtime_link_owes))]
#[test]
fn a_stopped_peer_is_waited_for_once_by_the_replies_and_puts_made_to_it() {
    use super::queryable::reply_kept;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::{locality::Locality, publish_options::PublishOptions};
    const PUT_US: u64 = 500_000;
    const REPLY_US: u64 = 5_000_000;
    // What a peer took is found up to a reading of the wait late.
    let within = |wait_us: u64| wait_us..=wait_us + wait_us / 8 + 1_000;
    for puts_first in [false, true] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let (engine, _) = answering_within(PUT_US, 0, &sim, &[STAND_IN_AT]);
            let row = keeps_a_query(&sim, &engine, &router);
            let clock = sim.clock();
            let put = || {
                let from_us = clock.now_us();
                let _ = engine.publish_on_wire_all(
                    "demo/beside",
                    &wz_capi_port::WireKey::literal(),
                    &[0x5a; LONG],
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Block),
                );
                clock.now_us() - from_us
            };
            let reply = || {
                let from_us = clock.now_us();
                let came = reply_kept(&engine, row, "demo/held/a", &[0x5a; LONG]);
                (came, clock.now_us() - from_us)
            };
            sim.fill_stack_in_lumps_of(STAND_IN_AT, None);
            router.freeze();
            let from_us = clock.now_us();
            if puts_first {
                let mut made = 0;
                let waited_us = loop {
                    let took_us = put();
                    if took_us > 0 {
                        break took_us;
                    }
                    made += 1;
                    assert!(made < 1_000, "CONTROL: the link fills");
                };
                assert!(
                    within(PUT_US).contains(&waited_us),
                    "a put, {waited_us} us, {seed:#x}"
                );
            }
            let mut made = 0;
            while reply().0.is_ok() {
                made += 1;
                assert!(made < 1_000, "CONTROL: the link fills");
            }
            let waited_us = clock.now_us() - from_us;
            assert!(
                within(REPLY_US).contains(&waited_us),
                "replies, {waited_us} us, {puts_first}, {seed:#x}"
            );
            assert_eq!(reply(), (Err(ReplyError::NoRoom), 0), "seed {seed:#x}");
            assert_eq!(put(), 0, "a put after it, seed {seed:#x}");
            assert_eq!(engine.faces_up(), 1, "CONTROL: the link stands");
        });
    }
}

/// A reply the program makes outside a callback, on a link its session's callbacks keep full with their
/// own, takes its turn at the room the link's peer makes: it leaves after a few of the writes the peer
/// takes, and not once the callbacks have nothing more to say. The CONTROLS are that the link owed
/// answers as the reply was made, and that the callbacks went on answering after it. Turned red by a reader
/// whose answers take each room before a send that waited for it (`Session::passes_over`).
#[cfg(all(
    wz_behind_waiters,
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_reply_that_waits_takes_its_turn_beside_the_callbacks_answers() {
    use super::queryable::reply_kept;
    use std::cell::Cell;
    use std::rc::Rc;
    /// The writes the peer takes while the callbacks go on answering.
    const MOST: u32 = 200;
    /// The most of them that may go before the waiting reply: the answers owed as it was made, and those of
    /// a turn of the callbacks.
    const TURN: u32 = 24;
    /// Turn the world, and so the session's read, at this wait for room and at each after it.
    fn turns_a_wait() {
        super::sim::turn_beside();
        beside_the_next_withheld_room(turns_a_wait);
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = Rc::new(sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None));
        // The world turns the reader inside the reply's wait, so a callback that waited behind that reply in
        // the line would stand on the thread it waits for.
        let (engine, told) = holding(1, &sim);
        let row = keeps_a_query(&sim, &engine, &router);
        sim.withhold_room(STAND_IN_AT);
        let mut rid = RID;
        while !engine.owes_answers() {
            rid += 1;
            router.send(Command::Query(rid, "demo/long/a"));
            sim.steps_until(&engine, 0, "the callback to answer", || {
                told.lock().unwrap().len() == (rid - RID) as usize
            });
        }
        let engine = sim.hand(engine);
        let takes = Rc::new(Cell::new(0));
        let (count, asks) = (takes.clone(), router.clone());
        let beside = sim.beside_each_turn(move || {
            let taken = count.get() + 1;
            count.set(taken);
            if taken < MOST {
                asks.send(Command::Query(rid + taken, "demo/long/a"));
                room_for_one_write(STAND_IN_AT);
            } else {
                room_again(STAND_IN_AT);
            }
        });
        sim.beside_withheld_room(turns_a_wait);
        let before = told.lock().unwrap().len();
        let came = reply_kept(&engine, row, "demo/held/a", b"kept");
        let taken = takes.get();
        while told.lock().unwrap().len() == before && takes.get() < MOST {
            super::sim::turn_beside();
        }
        let answers = told.lock().unwrap().len() - before;
        drop(beside);
        assert_eq!(came, Ok(()), "after {taken} writes, seed {seed:#x}");
        assert!(taken <= TURN, "after {taken} writes, seed {seed:#x}");
        assert!(
            answers > 0 && takes.get() < MOST,
            "CONTROL: {answers} answers, {} writes",
            takes.get()
        );
    });
}

/// The replies of one query leave in the order they were made, and its Final last, where its callback
/// made the first of them, held for the link's room, and a thread of the program the others, each of
/// which waits in the link's line while the callbacks of other queries go on answering. The CONTROL is
/// that the callback's were held. Turned red by a reply of the line's turn sent before those held of its
/// own query (`Session::reply_behind_owed`), or by a Final its turn sends before them.
#[cfg(all(
    wz_replies_in_line,
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn the_replies_of_a_query_keep_their_order_beside_a_links_line() {
    use super::queryable::reply_kept;
    use wz_capi_port::QueryRow;
    /// More replies than any form's link takes before the session holds one.
    const MOST: usize = 64;
    /// The replies made past the callback.
    const LATER: [u8; 3] = [1, 2, 3];
    const BYTES: usize = 512;
    /// Turn the world, and so the session's read, at this wait for room and at each after it.
    fn turns_a_wait() {
        super::sim::turn_beside();
        beside_the_next_withheld_room(turns_a_wait);
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = std::rc::Rc::new(sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None));
        let (engine, _) = holding(1, &sim);
        let kept: Arc<Mutex<Option<(QueryRow, usize)>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, query, row| {
            // How much the link takes itself is its form's.
            let mut made = 0;
            while !engine.owes_answers() && made < MOST {
                reply_own(engine, query, row, &[0; BYTES]).expect("taken, or held for the link");
                made += 1;
            }
            let row = engine.keep_query(row).expect("room to keep the query");
            *into.lock().unwrap() = row.map(|row| (row, made));
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 2
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(RID, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            kept.lock().unwrap().is_some()
        });
        let (row, held) = kept.lock().unwrap().take().expect("the kept query");
        assert!(engine.owes_answers(), "CONTROL: held none of {held}");
        let engine = sim.hand(engine);
        let asks = router.clone();
        let rid = std::cell::Cell::new(RID);
        let beside = sim.beside_each_turn(move || {
            rid.set(rid.get() + 1);
            asks.send(Command::Query(rid.get(), "demo/long/a"));
            room_for_one_write(STAND_IN_AT);
        });
        sim.beside_withheld_room(turns_a_wait);
        for number in LATER {
            let came = reply_kept(&engine, row, "demo/held/a", &[number; BYTES]);
            assert_eq!(came, Ok(()), "reply {number}, seed {seed:#x}");
        }
        engine.release_query(row);
        drop(beside);
        sim.give_room(STAND_IN_AT);
        sim.turns_until("the answer to be read", || heard_of(&router, RID).2 == 1);
        let sent: Vec<_> = std::iter::repeat_n(0, held).chain(LATER).collect();
        let came: Vec<_> = heard(&router).iter().map(|payload| payload[0]).collect();
        assert_eq!(came, sent, "seed {seed:#x}");
        assert_eq!(heard_of(&router, RID), (sent.len(), 0, 1), "seed {seed:#x}");
    });
}

/// A reply a callback waits with stands in its link's line behind the one a thread of the program waits
/// with there, though the link has room again: it looks at the link only once its own wait is spent, as
/// the other cannot go on while the world runs this callback inside its wait. Turned
/// red by a callback's reply that takes the room before the line (`Session::reads_past_the_lines`). A
/// session that plans no write holds a thread's reply too, and runs no callback for a link that owes any.
#[cfg(all(wz_plans, feature = "listen", feature = "query", feature = "queryable"))]
#[test]
fn a_callbacks_reply_waits_behind_the_one_already_in_the_line() {
    use super::queryable::reply_kept;
    use wz_capi_port::QueryRow;
    /// More replies than any form's link takes before one waits.
    const MOST: usize = 64;
    /// What the callback's reply was answered, and how long it waited, once it has.
    type Came = Arc<Mutex<Option<(Result<(), ReplyError>, u64)>>>;
    /// Turn the world, and so the session's read, at this wait for room and at each after it.
    fn turns_a_wait() {
        super::sim::turn_beside();
        beside_the_next_withheld_room(turns_a_wait);
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering_with(1, &sim, &[STAND_IN_AT]);
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, _, row| {
            *into.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        let told = Came::default();
        let (into, clock) = (told.clone(), sim.clock());
        declare(&engine, "demo/behind/**", move |engine, query, row| {
            room_again(STAND_IN_AT);
            let began = clock.now_us();
            let came = reply_own(engine, query, row, &[2; LONG]);
            *into.lock().unwrap() = Some((came, clock.now_us() - began));
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 3
        });
        router.send(Command::Query(RID, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        let row = kept.lock().unwrap().take().expect("the kept query");
        sim.withhold_room(STAND_IN_AT);
        let engine = sim.hand(engine);
        // Read inside the wait of the first that waits.
        router.send(Command::Query(RID + 1, "demo/behind/a"));
        sim.beside_withheld_room(turns_a_wait);
        // What the link takes itself before one waits is its form's.
        for made in 0..MOST {
            let came = reply_kept(&engine, row, "demo/held/a", &[1; 512]);
            // The callback spent the wait of the one it ran inside as well as its own.
            if told.lock().unwrap().is_some() {
                break;
            }
            assert_eq!(came, Ok(()), "reply {made}, seed {seed:#x}");
        }
        let (behind, waited) = told.lock().unwrap().take().expect("the callback answered");
        assert_eq!(behind, Ok(()), "seed {seed:#x}");
        assert!(waited >= WAIT_US / 2, "{waited} us, seed {seed:#x}");
        engine.release_query(row);
    });
}

/// While the turn at a link's room is that of its line, the read that owes the link an answer sleeps,
/// though the link has room: once nothing else comes each read waits, and none ends on that room until
/// the line's sender ran. That sender's end wakes it, and the answer reaches the router with no wait's
/// bound spent. The CONTROLS are that the answer is owed and unheard meanwhile. Turned red by a read that
/// waits for the room behind the line (`DebtsLeft::behind_line`), or by a line whose end wakes no read
/// (`Session::wake_owed_after`).
#[cfg(all(
    wz_plans,
    wz_place_waits,
    feature = "std",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn the_read_sleeps_while_a_links_line_has_the_turn() {
    use super::queryable::{reply_kept, READS};
    use wz_capi_port::{QueryRow, SessionDrive};
    /// The reads made once one slept.
    const QUIET: usize = 3;
    /// A wait past the sleeps of them all: what the link owes past its own takes no turn.
    const PATIENT_US: u64 = 5_000_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = std::rc::Rc::new(sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None));
        // Another link has the callbacks hold what they answer.
        let beside_at = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
        let _other = sim.tcp_stand_in(beside_at, 0xc9, CatchAll::None);
        let (engine, told) = answering_within(PATIENT_US, 1, &sim, &[STAND_IN_AT, beside_at]);
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, _, row| {
            *into.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        let short = told.clone();
        let clock = sim.clock();
        declare(&engine, "demo/short/**", move |engine, query, row| {
            let came = reply_own(engine, query, row, &[2; 100]);
            short.lock().unwrap().push((came, clock.now_us()));
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 3
        });
        router.send(Command::Query(RID, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        let row = kept.lock().unwrap().take().expect("the kept query");
        sim.withhold_room(STAND_IN_AT);
        let from_us = sim.clock().now_us();
        router.send(Command::Query(RID + 1, "demo/short/b"));
        sim.steps_until(&engine, 0, "the callback to answer", || {
            !told.lock().unwrap().is_empty()
        });
        assert!(engine.owes_answers(), "CONTROL: the link is owed an answer");
        let held = told.lock().unwrap()[0];
        assert_eq!(held, (Ok(()), from_us), "CONTROL: the peer's wait is whole");
        sim.waits_block();
        let turned = std::rc::Rc::new(std::cell::Cell::new(None));
        {
            let (turned, asks) = (turned.clone(), router.clone());
            let (session, clock) = (EngineHold::downgrade(&engine), sim.clock());
            sim.beside_withheld_room(move || {
                let engine = session.upgrade().expect("the session, in its reply's wait");
                let read = || {
                    let _ = SessionDrive::read(&*engine, false);
                };
                // What was held goes first, and then the turn is the line's.
                room_again(STAND_IN_AT);
                for _ in 0..READS {
                    if !engine.owes_answers() {
                        break;
                    }
                    read();
                }
                assert!(!engine.owes_answers(), "CONTROL: what was held left");
                asks.send(Command::Query(RID + 2, "demo/short/a"));
                for _ in 0..READS {
                    if told.lock().unwrap().len() == 2 {
                        break;
                    }
                    read();
                }
                let short = told.lock().unwrap().get(1).map(|(came, _)| *came);
                assert_eq!(short, Some(Ok(())), "CONTROL: held for the link");
                assert!(engine.owes_answers(), "CONTROL: and owed");
                let at_once = || {
                    let from_us = clock.now_us();
                    read();
                    clock.now_us() == from_us
                };
                // What the other link's peer sends meanwhile ends a read as well, until all of it came.
                let first = (0..READS).take_while(|_| at_once()).count();
                let then = (0..QUIET).filter(|_| at_once()).count();
                assert_eq!(heard_of(&asks, RID + 2), (0, 0, 0), "CONTROL: unheard");
                turned.set(Some((first, then)));
            });
        }
        let came = reply_kept(&engine, row, "demo/held/a", b"kept");
        assert_eq!(came, Ok(()), "seed {seed:#x}");
        let turned = turned.get().expect("CONTROL: the reply waited for room");
        assert!(
            turned.0 < READS && turned.1 == 0,
            "{turned:?} reads ended at once, seed {seed:#x}"
        );
        let ended_us = sim.clock().now_us();
        // A read's wait spends its bound once the world rests: by then the peer has heard it.
        let came_us = std::rc::Rc::new(std::cell::Cell::new(None));
        let heard = {
            let router = router.clone();
            move || heard_of(&router, RID + 2) == (1, 0, 1)
        };
        let (into, clock) = (came_us.clone(), sim.clock());
        sim.beside_idle_wait(heard.clone(), move || into.set(Some(clock.now_us())));
        sim.reads_until(&engine, "the answer held behind the line", heard);
        assert_eq!(came_us.get(), Some(ended_us), "woken, seed {seed:#x}");
        engine.release_query(row);
    });
}

/// A reply a callback makes on a link a cache's node stands for waits for no room: it is refused at once,
/// for the node's run to come back with. The CONTROL is the same reply with no node there, which waits.
/// Turned red by a wait that asks nothing of the nodes (`Session::reply_waits`).
#[cfg(feature = "replay-cache")]
#[test]
fn a_reply_on_a_link_a_caches_node_stands_for_waits_for_nothing() {
    use wz_capi_port::{AfterLink, Awaited, QueryRow, SessionDrive};
    unsafe extern "C" fn nothing(_: *mut core::ffi::c_void) {}
    for stands in [true, false] {
        each_seed(|seed| {
            // Before the session, which lets go of it as it closes.
            let node = AfterLink::new(nothing, core::ptr::null_mut(), Awaited::Over);
            node.pass_from(1);
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let (engine, told) = answering_with(1, &sim, &[STAND_IN_AT]);
            let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
            let into = kept.clone();
            declare(&engine, "demo/held/**", move |engine, _, row| {
                *into.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
            });
            sim.steps_until(&engine, 0, "the router to see each queryable", || {
                router.seen(|s| s.declares) >= 2
            });
            router.send(Command::Query(RID, "demo/held/a"));
            sim.steps_until(&engine, 0, "the query to be kept", || {
                kept.lock().unwrap().is_some()
            });
            sim.rest(&engine);
            let row = kept.lock().unwrap().take().expect("the kept query");
            if stands {
                // SAFETY: the node outlives the session, and is handed to it alone.
                let kept = unsafe { engine.after_answer_link(row, (&node).into(), 9) };
                assert_eq!(kept, Ok(()), "CONTROL: the node stands");
            }
            sim.withhold_room(STAND_IN_AT);
            router.send(Command::Query(RID + 1, "demo/long/a"));
            let began = sim.clock().now_us();
            sim.steps_until(&engine, 0, "the callback to return", || {
                !told.lock().unwrap().is_empty()
            });
            let (came, at) = told.lock().unwrap()[0];
            assert_eq!(
                came,
                Err(ReplyError::NoRoom),
                "stands {stands}, seed {seed:#x}"
            );
            assert_eq!(
                at - began >= WAIT_US / 2,
                !stands,
                "{} us, stands {stands}, seed {seed:#x}",
                at - began
            );
            assert!(!stands || at == began, "seed {seed:#x}");
            SessionDrive::close(&*engine);
        });
    }
}

/// A read whose link is owed an answer sleeps behind a send that holds the link's place, past the end of
/// the answer's wait too: that send wakes the read as it lets go, so no read is made at once, or a look at
/// a time, until it does. On a stack that tells what its peer took the wait ends behind the holder, and
/// what is owed waits for the place alone; on one that tells nothing the holder keeps the count that says
/// whether it ended. So it is beside one that holds the place alone, the session's send lock let go of,
/// whose link's peer reads again: the room that comes is the holder's, and ends no wait of the read's. The
/// CONTROLS are that an answer is owed and left to the holder. Turned red by a wait that ended due at once
/// beside a holder (`Session::debts_left`), by one due a look later where the count could not be read
/// (`DirectFace::mark_owed`), and by a read that asks the send lock alone for the holder
/// (`Session::waits_holder`). Where a link keeps no batch it had no room for: each step offers a kept one,
/// which waits for the place and not for what the holder counts.
#[cfg(all(
    wz_peer_progress,
    wz_runtime_link_owes,
    wz_place_waits,
    not(wz_dial_alone),
    feature = "tx-lend-only"
))]
#[test]
fn an_answer_owed_behind_a_held_place_is_looked_at_as_the_holder_leaves() {
    use wz_capi_port::SessionDrive;

    /// The bytes of a reply, which one batch carries.
    const REPLY: usize = 100;
    /// More replies than the link takes and keeps before the session is owed one.
    const MOST: usize = 2_000;
    /// The most reads that sleep past the answer's wait and as long again: a few before each sleep, which
    /// find what the turn before left, and fewer than a look at a time makes.
    const SLEEPS: usize = 16;

    each_seed(|seed| {
        for (counts, alone) in [(true, false), (false, false), (true, true), (false, true)] {
            let of = format!("the stack counts {counts}, place alone {alone}, seed {seed:#x}");
            let sim = Sim::new(seed);
            if !counts {
                sim.count_nothing_of_peers();
            }
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let (engine, _) = answering_with(0, &sim, &[STAND_IN_AT]);
            let asked: Arc<Mutex<Option<bool>>> = Arc::default();
            let into = asked.clone();
            declare(&engine, "demo/short/**", move |engine, query, row| {
                let mut told = (0..MOST)
                    .take_while(|_| !engine.face_owes(0))
                    .map(|_| reply_own(engine, query, row, &[7; REPLY]));
                *into.lock().unwrap() = Some(told.all(|came| came.is_ok()));
            });
            sim.steps_until(&engine, 0, "the router to see each queryable", || {
                router.seen(|s| s.declares) >= 2
            });
            sim.rest(&engine);
            sim.spend_idle_waits();
            sim.fill_stack_of(STAND_IN_AT, None);
            router.send(asks(RID, "demo/short/a"));
            sim.steps_until(&engine, 0, "the callback to return", || {
                asked.lock().unwrap().is_some()
            });
            assert_eq!(*asked.lock().unwrap(), Some(true), "CONTROL: {of}");
            assert!(engine.face_owes(0), "CONTROL: nothing owed, {of}");
            let clock = sim.clock();
            let from_us = clock.now_us();
            let mut reads = 0;
            if alone {
                sim.read_full_stack_at(Some(1));
            }
            engine.with_place_held(0, alone, || {
                while clock.now_us() < from_us + 2 * WAIT_US && reads <= SLEEPS {
                    let _ = SessionDrive::read(&*engine, false);
                    reads += 1;
                }
                assert!(
                    engine.face_waits_for_place(0),
                    "CONTROL: the answer was not left to the holder, {of}"
                );
            });
            assert!(
                reads <= SLEEPS,
                "{reads} reads came to {} us of {} beside the holder, {of}",
                clock.now_us() - from_us,
                2 * WAIT_US
            );
        }
    });
}
