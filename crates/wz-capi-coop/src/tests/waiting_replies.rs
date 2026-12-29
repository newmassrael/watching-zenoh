// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A reply its link has no room for, and the session no place to hold: it waits where it is made for the
//! room (`Session::reply_lacks_room`), as long as the link's peer goes on taking what it was sent, and is
//! refused once that stood still for a whole wait. One made in the callback of its query is refused at
//! once where the wait would leave a link of the session with no one to read it.

use std::sync::{Arc, Mutex};

use wz_runtime_coop::ClockSource;
use wz_session_core::query_sink::ReplyError;
use wz_session_core::session_init_params::TxQueueConf;

use super::queryable::{declare, heard_of, reply_own};
use super::sim::{
    beside_the_next_withheld_room, each_seed, room_again, room_for_one_write, IpEngine, Sim,
    StandIn, STAND_IN_AT,
};
use super::{config_zid, CatchAll, Command, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The sessions' wait for room.
const WAIT_US: u64 = 50_000;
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

/// A session linked to the router, whose queryable answers each query with `replies` replies of
/// [`LONG`] bytes, each of its own number, inside its callback.
fn answering_with(
    replies: u8,
    sim: &Sim,
    dial: &[std::net::SocketAddr],
) -> (EngineHold<IpEngine>, Told) {
    let several = dial.len() > 1;
    let engine = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                zid: config_zid(0xe1),
                whatami: if several {
                    wz_session_core::WhatAmI::Peer
                } else {
                    config.whatami
                },
                #[cfg(feature = "listen")]
                dial_set: if several {
                    crate::DialSet::Every
                } else {
                    config.dial_set
                },
                tx_queue: TxQueueConf {
                    wait_before_close_us: WAIT_US,
                    expiry_keeps_session: true,
                    ..config.tx_queue
                },
                ..config
            })
            .dial(dial.iter().map(|at| format!("tcp/{at}"))),
    );
    sim.steps_until(&engine, 0, "each link to be up", || {
        engine.faces_up() == dial.len()
    });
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

/// Have the router ask, its link taking nothing, and step the session until its callback returned: the
/// clock as the callback began.
fn asked(sim: &Sim, engine: &EngineHold<IpEngine>, router: &StandIn, told: &Told) -> u64 {
    sim.steps_until(engine, 0, "the router to see the queryable", || {
        router.seen(|s| s.declares) >= 1
    });
    sim.rest(engine);
    sim.withhold_room(STAND_IN_AT);
    let began = sim.clock().now_us();
    router.send(Command::Query(RID, "demo/long/a"));
    sim.steps_until(engine, 0, "the callback to return", || {
        told.lock().unwrap().len() == usize::from(REPLIES)
    });
    began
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

/// Where the session has another link and no thread but the one in the callback to read it, a reply
/// waits for nothing: it is refused at once, and the other link's peer is answered in the same turns.
/// The CONTROL is that the other link is up. Turned red by a wait that leaves a link with no one to
/// read it (`Session::leaves_reads`).
#[cfg(feature = "listen")]
#[test]
fn a_reply_waits_for_nothing_where_another_link_would_go_unread() {
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let other = sim.tcp_stand_in(beside, 0xc9, CatchAll::None);
        let (engine, told) = answering(&sim, &[STAND_IN_AT, beside]);
        assert_eq!(engine.faces_up(), 2, "CONTROL");
        let began = asked(&sim, &engine, &router, &told);
        let refused = told
            .lock()
            .unwrap()
            .iter()
            .filter(|(came, _)| came.is_err())
            .count();
        assert!(refused > 0, "past what the session holds, seed {seed:#x}");
        assert_eq!(sim.clock().now_us(), began, "no wait was made");
        other.send(Command::Query(RID, "demo/long/b"));
        sim.steps_until(&engine, 0, "the other's answer", || {
            heard_of(&other, RID).2 == 1
        });
        assert_eq!(heard_of(&other, RID), (usize::from(REPLIES), 0, 1));
        assert_eq!(sim.clock().now_us(), began);
    });
}

/// Replies whose peer reads slowly wait in their callback for as long as it reads, past the lease and
/// past every wait for room: each is told sent, the link stays, and the peer has them whole. The
/// CONTROL is the time the callback took. Turned red by a wait bounded by the clock and not by what the
/// peer took (`Session::progress_left_us`), or by a lease that ends the link its own reader could not read
/// meanwhile.
#[cfg(wz_runtime_link_owes)]
#[test]
fn a_callback_waits_past_the_lease_for_a_peer_that_reads() {
    /// At this pace the peer takes a reply within the time the stand-in keeps a message's fragments,
    /// and what the callback answers in more than its lease.
    const US_A_BYTE: u64 = 100;
    const REPLIES: u8 = 32;
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::sample::QosLevel;
    each_seed(|seed| {
        for asked in [CongestionControl::Block, CongestionControl::Drop] {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let (engine, told) = answering_with(REPLIES, &sim, &[STAND_IN_AT]);
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            sim.fill_stack_of(STAND_IN_AT, Some(US_A_BYTE));
            let began = sim.clock().now_us();
            let qos = QosLevel::from_parts(Priority::Data, asked, false);
            router.send(Command::QueryOf(RID, "demo/long/a", qos));
            sim.steps_until(&engine, 0, "the callback to return", || {
                told.lock().unwrap().len() == usize::from(REPLIES)
            });
            let took_ms = (sim.clock().now_us() - began) / 1_000;
            assert!(took_ms > super::ROUTER_LEASE_MS, "CONTROL: {took_ms} ms");
            let came: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
            assert_eq!(came, [Ok(()); REPLIES as usize], "seed {seed:#x}");
            sim.read_full_stack_at(Some(1));
            sim.steps_with_time(&engine, 1, "the answer to be read", || {
                assert_eq!(engine.faces_up(), 1, "the link stays, seed {seed:#x}");
                heard_of(&router, RID).2 == 1
            });
            let came: Vec<_> = heard(&router)
                .iter()
                .map(|payload| (payload[0], payload.len()))
                .collect();
            let sent: Vec<_> = (0..REPLIES).map(|number| (number, LONG)).collect();
            let lost = (engine.answers_expired(), engine.replies_unheld());
            assert_eq!((came, lost), (sent, (0, 0)), "{asked:?}, seed {seed:#x}");
            assert_eq!(heard_of(&router, RID), (usize::from(REPLIES), 0, 1));
        }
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
        router.send(Command::Query(RID, "demo/held/a"));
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
    use wz_capi_port::QueryRow;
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
        #[cfg(all(feature = "listen", not(feature = "threads")))]
        sim.record_writes_from(super::sim::SESSION_HOST);
        sim.fill_stack_of(STAND_IN_AT, Some(US_A_BYTE));
        let row = kept.lock().unwrap().take().expect("the kept query");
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
            sim.keeps_alive(streams - 1, began, super::client_config().lease_ms);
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

/// A reply the program makes outside a callback, on a link its session's callbacks keep full with their
/// own, takes its turn at the room the link's peer makes: it leaves after a few of the writes the peer
/// takes, and not once the callbacks have nothing more to say. The CONTROLS are that the link owed
/// answers as the reply was made, and that the callbacks answered all along. Turned red by a reader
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
    use wz_capi_port::QueryRow;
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
        let (taken, answered) = (takes.get(), told.lock().unwrap().len() - before);
        drop(beside);
        assert_eq!(came, Ok(()), "after {taken} writes, seed {seed:#x}");
        assert!(taken <= TURN, "after {taken} writes, seed {seed:#x}");
        assert!(answered > 0, "CONTROL: the callbacks went on");
    });
}
