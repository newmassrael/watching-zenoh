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
/// wait that has no end, or by one made for each reply (`Session::replies_stopped`).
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
    });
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
        let asks = other.clone();
        let made = std::rc::Rc::new(std::cell::Cell::new(None));
        let (waits, by_then) = (made.clone(), told.clone());
        sim.beside_withheld_room(move || {
            asks.send(Command::Query(RID, "demo/long/b"));
            asks.turn_alone();
            beside_the_next_withheld_room(move || {
                waits.set(Some(by_then.lock().unwrap().len()));
                room_again(STAND_IN_AT);
            });
        });
        asked(&sim, &engine, &router, &told);
        let inside = made.get().expect("CONTROL: a wait was made");
        assert!(inside < usize::from(REPLIES), "{inside}, seed {seed:#x}");
        let came: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
        assert_eq!(came, [Ok(()); REPLIES as usize], "seed {seed:#x}");
        sim.give_room(STAND_IN_AT);
        sim.steps_until(&engine, 0, "the other's answer", || {
            heard_of(&other, RID).2 == 1 && heard_of(&router, RID).2 == 1
        });
        for peer in [&router, &*other] {
            assert_eq!(heard_of(peer, RID), (usize::from(REPLIES), 0, 1));
        }
        assert_eq!(engine.faces_up(), 2, "both links stay");
    });
}

/// Replies whose peer reads slowly wait in their callback for as long as it reads, past the lease and
/// past every wait for room: each is told sent, the link stays, and the peer has them whole. The
/// CONTROL is the time the callback took. Turned red by a wait bounded by the clock and not by what the
/// peer took (`Session::reply_left_us`), or by a lease that ends the link its own reader could not read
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
/// Err that says the answer is short and its Final after them. The next reply waits as the first did,
/// so none was lost before it. The CONTROLS are the replies held and the wait made. Turned red by a
/// last ask that spends what the link is owed with the reply (`Session::reply_behind_owed`), or by a form
/// that writes no plan and refuses the reply at once (`Session::reply_waits`).
#[test]
fn a_reply_whose_wait_is_spent_is_refused_alone() {
    use super::queryable::reply_kept;
    use wz_capi_port::QueryRow;
    /// The replies the callback makes: past the batch of the link, within what the session holds.
    const HELD: usize = 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering(&sim, &[STAND_IN_AT]);
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, query, row| {
            for _ in 0..HELD {
                reply_own(engine, query, row, &[0x5a; 512]).expect("held for the link");
            }
            let row = engine.keep_query(row).expect("room to keep the query");
            into.lock().unwrap().extend(row);
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 2
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(RID, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            !kept.lock().unwrap().is_empty()
        });
        let row = kept.lock().unwrap()[0];
        assert_eq!(heard_of(&router, RID), (0, 0, 0), "CONTROL: none left");
        for made in 1..=2 {
            let began = sim.clock().now_us();
            let spent = reply_kept(&engine, row, "demo/held/a", &[0xa5; LONG]);
            assert_eq!(spent, Err(ReplyError::NoRoom), "seed {seed:#x}");
            let waited = sim.clock().now_us() - began;
            assert!(waited >= WAIT_US / 2, "CONTROL: {waited} us, reply {made}");
        }
        assert_eq!(engine.answers_expired(), 0, "seed {seed:#x}");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        engine.release_query(row);
        sim.rest(&engine);
        assert_eq!(heard_of(&router, RID), (HELD, 1, 1), "seed {seed:#x}");
    });
}

/// Replies the program makes outside a callback wait for as long as their peer reads, past the lease and
/// past every wait for room: each is told sent, the link stays, and the peer has them whole. Where the
/// thread that waits is the build's one, the session's other link hears its KeepAlives meanwhile. The
/// CONTROL is the time the replies took. Turned red by a reply refused at once, by a wait bounded by the
/// clock (`Session::reply_left_us`), or by one that leaves the other link silent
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
            /// A `KeepAlive` as a stream carries it, behind its length.
            const KEEP_ALIVE: [u8; 3] = [1, 0, 0x04];
            let streams = sim.recorded_writes();
            let alive = |stream: &Vec<u8>| {
                let batches = stream.windows(KEEP_ALIVE.len());
                batches.filter(|batch| *batch == KEEP_ALIVE).count() as u64
            };
            let told = streams.last().map_or(0, alive);
            assert!(
                told * super::ROUTER_LEASE_MS > took_ms,
                "the other link heard {told} in {took_ms} ms, seed {seed:#x}"
            );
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
