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

/// A session linked to the router, whose queryable answers each query with `replies` replies of
/// [`LONG`] bytes, each of its own number, inside its callback.
fn answering_with(
    replies: u8,
    sim: &Sim,
    dial: &[std::net::SocketAddr],
) -> (EngineHold<IpEngine>, Told) {
    answering_within(WAIT_US, replies, sim, dial)
}

/// [`answering_with`] of a session whose sends wait `wait_us` for room.
fn answering_within(
    wait_us: u64,
    replies: u8,
    sim: &Sim,
    dial: &[std::net::SocketAddr],
) -> (EngineHold<IpEngine>, Told) {
    let waits = |tx_queue| TxQueueConf {
        wait_before_close_us: wait_us,
        ..tx_queue
    };
    answering_by(&waits, replies, sim, dial)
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
    #[cfg(feature = "listen")]
    let several = dial.len() > 1;
    let engine = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                zid: config_zid(0xe1),
                whatami: if peer {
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
                    expiry_keeps_session: true,
                    ..waits(config.tx_queue)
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
            router.send(Command::Query(RID, "demo/long/a"));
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
        router.send(Command::Query(RID, "demo/long/a"));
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
        router.send(Command::Query(RID, "demo/short/a"));
        sim.steps_with_time(&engine, 1, "the wait to be spent", || {
            handed(1) && engine.answers_expired() > 0
        });
        other.send(Command::Query(RID, "demo/short/b"));
        router.send(Command::Query(RID + 1, "demo/short/c"));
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
        sim.keeps_alive(0, from, lease_ms);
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
/// while the link stands. Turned red by a held reply let go of with its link and counted nowhere
/// (`Session::replies_gone`), or by one counted twice.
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
    /// link stood and once it ended.
    fn ends(seed: u64, most: u8, rests_ms: u64) -> (u64, u64, u64, u64) {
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
        (
            went,
            heard(&router).len() as u64,
            lost_while_up,
            lost(&engine),
        )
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
        // Another link has the callbacks wait for no room (`Session::leaves_reads`): what they answer is
        // held. The world turns the reader inside the reply's wait, so a callback that waited behind that
        // reply in the line would stand on the thread it waits for.
        let beside_at = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
        let _other = sim.tcp_stand_in(beside_at, 0xc9, CatchAll::None);
        let (engine, told) = answering_with(1, &sim, &[STAND_IN_AT, beside_at]);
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
        // Another link has the callbacks hold what they answer.
        let beside_at = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
        let _other = sim.tcp_stand_in(beside_at, 0xc9, CatchAll::None);
        let (engine, _) = answering_with(1, &sim, &[STAND_IN_AT, beside_at]);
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

/// The program's blocking puts behind an answer its link refused: once the link has room they go, each to
/// every peer, and the answer's end with them, the session owing nothing with no time passed. Turned red by
/// a read left to wait for a send that is over.
#[cfg(all(feature = "listen", feature = "threads", wz_runtime_link_owes))]
#[test]
fn an_answers_end_leaves_as_the_puts_beside_it_do() {
    use std::time::{Duration, Instant};
    use wz_capi_port::WireKey;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::WhatAmI;
    /// More of them than a link with no room takes.
    const PUTS: u8 = 64;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    each_seed(|seed| {
        for round in 0..8 {
            let sim = Sim::new(seed);
            let peer =
                |at, zid| sim.tcp_stand_in_announcing(at, zid, WhatAmI::Peer, CatchAll::Held);
            let (asker, other) = (peer(STAND_IN_AT, ROUTER_ZID), peer(beside, 0xc9));
            let (engine, told) = answering(&sim, &[STAND_IN_AT, beside]);
            asked(&sim, &engine, &asker, &told);
            let puts = engine.clone();
            let program = std::thread::spawn(move || {
                let opts = PublishOptions::put().with_congestion_control(CongestionControl::Block);
                (0..PUTS)
                    .map(|number| {
                        let value = [number; LONG];
                        puts.publish_on_wire_all("demo/down", &WireKey::literal(), &value, &opts)
                    })
                    .all(|made| made.is_ok())
            });
            let step = || {
                wz_capi_port::SessionDrive::step_once(&*engine, 0).expect("the session steps");
                sim.turn();
            };
            // The read turns while the program's thread waits for the link, then while it has room.
            let steps_while = |on: &dyn Fn() -> bool| {
                let bound = Instant::now() + Duration::from_secs(5);
                while on() && Instant::now() < bound {
                    step();
                    std::thread::yield_now();
                }
                assert!(!on(), "round {round}, seed {seed:#x}");
            };
            steps_while(&|| other.seen(|s| s.samples.is_empty()));
            for _ in 0..20 {
                step();
            }
            sim.give_room(STAND_IN_AT);
            steps_while(&|| !program.is_finished());
            assert!(
                program.join().expect("the program's thread ends"),
                "seed {seed:#x}"
            );
            sim.rest(&engine);
            assert_eq!(heard_of(&asker, RID).2, 1, "round {round}, seed {seed:#x}");
            for peer in [&asker, &other] {
                let heard = peer.seen(|s| s.samples.clone());
                let heard = heard.iter().map(|(_, value)| value[0]);
                assert!(heard.eq(0..PUTS), "round {round}, seed {seed:#x}");
            }
        }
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
        router.send(Command::Query(RID + 1, "demo/long/a"));
        sim.steps_until(&engine, 0, "the callback to answer", || {
            !told.lock().unwrap().is_empty()
        });
        assert!(engine.owes_answers(), "CONTROL: the link is owed an answer");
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
