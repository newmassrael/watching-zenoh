// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A build whose reader waits (`wz_in_place`, a build without `reader-never-waits`): every send
//! ends in the call that makes it, so what a full link has no room for waits there within the
//! blocking send's bound, and nothing is kept for a later step to send.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use wz_capi_port::SessionDrive;
use wz_runtime_coop::ClockSource;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::sample::QosLevel;
use wz_session_core::session_init_params::TxQueueConf;

use super::queryable::{declare, reply_own};
use super::sim::{each_seed, room_again, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{config_zid, CatchAll, Command, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// How long a message that may not be dropped waits for room, in microseconds: well inside the
/// session's lease.
const WAIT_US: u64 = 50_000;
/// The most a closed link waits for its stream to take what it owes, its Close among it: the
/// keep-alive interval of the lease the tests open with, in microseconds
/// (`TxPipeline::close_wait_us`).
fn drain_us() -> u64 {
    super::client_config().lease_ms * 1_000 / 3
}

/// A client rested on its link to a stand-in, which has room still; a spent wait settled as
/// `keeps` says. A lane of its link holds one batch, as a link of the arena does whatever its queue
/// says, so a blocking send finds no room where a link has lanes of its own (`link-pipeline`) too.
fn opened(sim: &Sim, keeps: bool) -> (StandIn, EngineHold<IpEngine>) {
    opened_holding(sim, keeps, false)
}

/// [`opened`], the replies of an answer held for its Final as `holds` says.
fn opened_holding(sim: &Sim, keeps: bool, holds: bool) -> (StandIn, EngineHold<IpEngine>) {
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let base = sim.config();
    let client = sim.open_ip(
        base.with(|config| CoopConfig {
            tx_queue: TxQueueConf {
                wait_before_close_us: WAIT_US,
                no_progress_us: None,
                expiry_keeps_session: keeps,
                replies_with_final: holds,
                batching: false,
                sizes: [1; wz_session_core::qos::Priority::NUM],
                ..config.tx_queue
            },
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xc1),
            ..asks
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    sim.rest(&client);
    (router, client)
}

/// A queryable on `keyexpr` that answers each query with one reply, and the count of the queries
/// it was handed.
fn answering(sim: &Sim, client: &EngineHold<IpEngine>, keyexpr: &str) -> Arc<Mutex<u8>> {
    let asked: Arc<Mutex<u8>> = Arc::default();
    let count = asked.clone();
    declare(client, keyexpr, move |engine, query, row| {
        *count.lock().unwrap() += 1;
        let _ = reply_own(engine, query, row, b"one");
    });
    sim.rest(client);
    asked
}

/// A frame of more queries than any link's ring holds answers for, read while the link takes
/// nothing: the reply or the Final that finds no room waits in the read that makes it, and once
/// the peer reads again every query has been handed and answered in order, its Final after its
/// reply. CONTROL: one send waited. Turned red by an answer kept for a later step, dropped, or
/// sent out of its turn.
#[test]
fn answers_a_full_link_has_no_room_for_wait_in_the_read_that_makes_them() {
    const QUERIES: u8 = 6;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim, false);
        let asked = answering(&sim, &client, "demo/full/**");
        sim.withhold_room(STAND_IN_AT);
        let waited = Rc::new(Cell::new(false));
        let set = Rc::clone(&waited);
        sim.beside_withheld_room(move || {
            set.set(true);
            room_again(STAND_IN_AT);
        });
        router.send(Command::QueryBatch(41, QUERIES, "demo/full/a"));
        sim.rest(&client);
        assert!(waited.get(), "CONTROL: an answer waited (seed {seed:#x})");
        assert_eq!(*asked.lock().unwrap(), QUERIES, "every query is handed");
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["reply", "final"].repeat(usize::from(QUERIES)),
            "each query's reply and Final in order (seed {seed:#x})"
        );
        assert!(!SessionDrive::is_closed(&*client), "the session is kept");
    });
}

/// A peer that reads nothing has the read that answers it wait no longer than a blocking send's
/// bound, and the expiry policy settles it: the session closes, which the program sees, or the
/// answers that had no room are dropped and the session goes on, a later query answered whole.
/// CONTROL: a wait ran, and the clock moved by no less than the bound. Turned red by a wait with
/// no bound, or by a link that stays up with nothing said where the policy closes it.
#[test]
fn a_peer_that_reads_nothing_holds_the_read_no_longer_than_a_blocking_sends_wait() {
    /// Queries whose answers block, as zenoh-pico's replies always do.
    const QUERIES: u32 = 4;
    let blocking = QosLevel::from_parts(Priority::Data, CongestionControl::Block, false);
    for keeps in [true, false] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (router, client) = opened(&sim, keeps);
            let asked = answering(&sim, &client, "demo/late/**");
            sim.withhold_room(STAND_IN_AT);
            let waited = Rc::new(Cell::new(false));
            let set = Rc::clone(&waited);
            sim.beside_withheld_room(move || set.set(true));
            for id in 0..QUERIES {
                router.send(Command::QueryOf(50 + id, "demo/late/a", blocking));
            }
            let before = sim.clock().now_us();
            if keeps {
                sim.steps_until(&client, 0, "every query to be handed", || {
                    u32::from(*asked.lock().unwrap()) == QUERIES
                });
            } else {
                sim.steps_until_closed(&client, "the expiry to close the session");
            }
            let spent = sim.clock().now_us() - before;
            assert!(waited.get(), "CONTROL: an answer waited (seed {seed:#x})");
            assert!(spent >= WAIT_US, "CONTROL: the wait was spent: {spent} us");
            assert!(
                spent
                    <= if keeps {
                        WAIT_US * u64::from(2 * QUERIES)
                    } else {
                        WAIT_US + drain_us()
                    },
                "each answer waits its own bound, and a link closed for one its drain: {spent} us"
            );
            if !keeps {
                return;
            }
            assert!(!SessionDrive::is_closed(&*client), "the session is kept");
            sim.give_room(STAND_IN_AT);
            sim.rest(&client);
            let before = router.seen(|s| s.answers.len());
            router.send(Command::QueryOf(90, "demo/late/b", blocking));
            sim.rest(&client);
            assert_eq!(
                router.seen(|s| s.answers[before..].to_vec()),
                ["reply", "final"],
                "a later query is answered whole (seed {seed:#x})"
            );
        });
    }
}

/// The answers one callback makes to a query whose link takes nothing while the first are made.
struct Answers {
    replies: usize,
    /// The reply the stream takes bytes again before.
    room_at: usize,
    /// The payload of the first reply, and of each after it.
    lens: (usize, usize),
    /// Each is an Err of the query.
    errs: bool,
    /// The stream takes one write first: the first fragment of a reply longer than a batch.
    one_write: bool,
}

/// No get ends as answered while a reply its queryable was answered `Ok` for is missing: the
/// stream takes nothing while the first answers are made, each a message its whole wait lets go of,
/// and takes all again before the rest, whose Final then leaves behind an Err that says the answer was
/// cut. Each answer its link let go of is
/// refused to the callback in the call that makes it, a reply, an Err and a reply cut after its
/// first fragment alike, and each after it is heard, though the numbers of the lost are never seen.
/// CONTROL: an answer was lost. Turned red by an answer its link let go of answered `Ok` with the
/// Final sent behind it, or by a Final read as the end of the whole.
#[test]
fn no_final_follows_a_lost_reply_answered_as_sent() {
    let long = 2 * usize::from(super::client_config().batch_size) + 100;
    let small = Answers {
        replies: 3,
        room_at: 1,
        lens: (64, 64),
        errs: false,
        one_write: false,
    };
    for case in [
        Answers {
            errs: true,
            ..small
        },
        Answers {
            lens: (long, 64),
            one_write: true,
            ..small
        },
        // More than a batch together.
        Answers {
            replies: 200,
            room_at: 130,
            lens: (1024, 1024),
            ..small
        },
        small,
    ] {
        answered_through_a_loss(&case);
    }
}

fn answered_through_a_loss(case: &Answers) {
    use wz_session_core::query_sink::{ErrParts, ReplyError, ReplyFrom};
    let Answers {
        replies,
        room_at,
        lens,
        errs,
        one_write,
    } = *case;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim, true);
        let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
        let into = made.clone();
        declare(&client, "demo/lost/**", move |engine, query, row| {
            for n in 0..replies {
                if n == room_at {
                    room_again(STAND_IN_AT);
                }
                // Each its own: one that went is read as the one refused made again where the two are
                // alike (`FinalHolds::reply_went`).
                let mut payload = vec![0x5a; if n == 0 { lens.0 } else { lens.1 }];
                payload[0] = n as u8;
                let answer = if errs {
                    let err = ErrParts::new(None, None, &payload);
                    engine.reply_query(row, query.keyexpr, &(&err).into(), ReplyFrom::default())
                } else {
                    reply_own(engine, query, row, &payload)
                };
                into.lock().unwrap().push(answer);
            }
        });
        sim.rest(&client);
        sim.withhold_room(STAND_IN_AT);
        if one_write {
            super::sim::room_for_one_write(STAND_IN_AT);
        }
        router.send(Command::Query(70, "demo/lost/a"));
        sim.steps_until(&client, 0, "every reply to be made", || {
            made.lock().unwrap().len() == replies
        });
        sim.rest(&client);
        assert!(!SessionDrive::is_closed(&*client), "the session is kept");
        let made = made.lock().unwrap().clone();
        let (heard, finals) = router.seen(|s| {
            let of = |kind: &str| s.answers.iter().filter(|a| **a == kind).count();
            (of("reply"), of("final"))
        });
        let told = made.iter().filter(|answer| answer.is_ok()).count();
        assert!(told < replies, "CONTROL: an answer was lost");
        assert_eq!(
            (heard, finals),
            (told + 1, 1),
            "{replies} answers of {lens:?} B: the answers told as sent, an Err that says the \
             answer was cut, and the Final"
        );
        let last = router.seen(|s| s.responses.last().cloned().flatten());
        let cut = wz_session_core::reply_stage::ReplyParts::CUT_PAYLOAD;
        assert_eq!(last.as_deref(), Some(cut), "the Err last");
        let lost = Err(ReplyError::NoRoom);
        assert!(
            made.iter().take(room_at).all(|answer| *answer == lost),
            "each made while the link took nothing is refused: {made:?}"
        );
    });
}

/// What becomes of one answer whose replies are held for its Final.
#[cfg(feature = "query-replies-with-final")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loses {
    /// Nothing: the stream takes every byte.
    Nothing,
    /// The one frame of it, as the hold ends.
    AtTheEnd,
    /// A frame a reply filled, the stream taking bytes again before the last reply.
    AFullFrame,
    /// The open frame, which a put made between two replies sends ahead of itself, the stream
    /// taking bytes again before the reply after it.
    BeforeAPut,
}

/// Where the replies of an answer are held for its Final, a held frame its link let go of carried
/// replies already told as sent: the query then ends with an Err before its Final, or with neither
/// where the link took nothing as it ended, so its requester never takes a short answer for a whole
/// one, and each reply after the loss is refused, one made later of a kept
/// query among them. The query after it is answered whole. CONTROL: an answer that loses nothing is
/// heard whole, its Final after it. Turned red by a Final sent behind a lost frame with nothing said, by a reply
/// taken after one, or by a mark that outlives the query.
#[cfg(feature = "query-replies-with-final")]
#[test]
fn an_error_precedes_the_final_of_a_held_reply_that_was_lost() {
    for (loses, keeps_query) in [
        (Loses::Nothing, false),
        (Loses::Nothing, true),
        (Loses::AtTheEnd, false),
        (Loses::AtTheEnd, true),
        (Loses::AFullFrame, false),
        (Loses::BeforeAPut, false),
        (Loses::BeforeAPut, true),
    ] {
        each_seed(|_| held_through_a_loss(loses, keeps_query));
    }
}

#[cfg(feature = "query-replies-with-final")]
fn held_through_a_loss(loses: Loses, keeps_query: bool) {
    use wz_capi_port::{QueryRow, WireKey};
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::query_sink::{AnswerParts, ReplyError, ReplyFrom};
    let batch = usize::from(super::client_config().batch_size);
    // More than one batch together where a reply is to fill one, none of them a chain of its own.
    let (replies, len) = match loses {
        Loses::AFullFrame => (batch / 256 + 4, 256),
        _ => (3, 64),
    };
    let sim = Sim::new(1);
    let (router, client) = opened_holding(&sim, true, true);
    let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
    let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
    let (into, slot) = (made.clone(), kept.clone());
    declare(&client, "demo/held/**", move |engine, query, row| {
        if keeps_query {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        }
        for n in 0..replies {
            if loses == Loses::BeforeAPut && n == 1 {
                let _ = engine.publish_on_wire_all(
                    "demo/beside",
                    &WireKey::literal(),
                    b"beside",
                    &PublishOptions::put().with_congestion_control(CongestionControl::Block),
                );
            }
            if (loses == Loses::BeforeAPut && n == 1)
                || (loses == Loses::AFullFrame && n + 1 == replies)
            {
                room_again(STAND_IN_AT);
            }
            let answer = reply_own(engine, query, row, &vec![0x5a; len]);
            into.lock().unwrap().push(answer);
        }
    });
    sim.rest(&client);
    if loses != Loses::Nothing {
        sim.withhold_room(STAND_IN_AT);
    }
    router.send(Command::Query(70, "demo/held/a"));
    sim.steps_until(&client, 0, "every reply to be made", || {
        made.lock().unwrap().len() == replies
    });
    sim.rest(&client);
    sim.give_room(STAND_IN_AT);
    if let Some(row) = kept.lock().unwrap().take() {
        let key = "demo/held/a";
        let late = client.reply_query(
            row,
            key,
            &(&AnswerParts::keyed(key, b"late")).into(),
            ReplyFrom::default(),
        );
        made.lock().unwrap().push(late);
        client.release_query(row);
    }
    sim.rest(&client);
    assert!(!SessionDrive::is_closed(&*client), "the session is kept");
    let heard = |of: u32| super::queryable::heard_of(&router, of);
    let made = made.lock().unwrap().clone();
    let told = made.iter().filter(|answer| answer.is_ok()).count();
    let what = format!("{loses:?}, kept: {keeps_query}: {made:?}");
    if loses == Loses::Nothing {
        assert_eq!(told, made.len(), "CONTROL: {what}");
        assert_eq!(heard(70), (told, 0, 1), "CONTROL: {what}");
    } else {
        assert!(
            heard(70).0 < told,
            "CONTROL: a reply told as sent was lost: {what}"
        );
        // Ended while the link took nothing: neither found room.
        let ends = usize::from(loses != Loses::AtTheEnd || keeps_query);
        assert_eq!(
            (heard(70).1, heard(70).2),
            (ends, ends),
            "an Err first: {what}"
        );
        let lost = Err(ReplyError::NoRoom);
        let last = made.last().copied();
        if loses == Loses::AtTheEnd && !keeps_query {
            assert_eq!(told, replies, "CONTROL: each joined the one frame: {what}");
        } else {
            assert_eq!(last, Some(lost), "a reply after the loss: {what}");
        }
    }
    // Whole again, and the put of its own that loses nothing this time is not the answer's.
    let before = router.seen(|s| s.answers.len());
    router.send(Command::Query(71, "demo/held/b"));
    sim.rest(&client);
    if let Some(row) = kept.lock().unwrap().take() {
        client.release_query(row);
        sim.rest(&client);
    }
    assert!(router.seen(|s| s.answers.len()) > before, "{what}");
    assert_eq!(heard(71), (replies, 0, 1), "the query after it: {what}");
}

/// While a program's blocking put waits for its link's room, the session's own lock is free, so
/// the read of the session's other links goes on. CONTROL: the put waited. Turned red by a put
/// that waits with the session held.
#[cfg(wz_send_lock)]
#[test]
fn a_put_that_waits_for_room_holds_no_reader_from_the_session() {
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    /// The most blocking puts made before one waits: the stream takes the first's frame or owes
    /// it, and the one after it asks for room.
    const FILL_AT_MOST: usize = 4;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, client) = opened(&sim, true);
        sim.withhold_room(STAND_IN_AT);
        let free = Rc::new(Cell::new(None));
        let set = Rc::clone(&free);
        let session = EngineHold::clone(&client);
        sim.beside_withheld_room(move || {
            set.set(Some(session.lock_is_free()));
            room_again(STAND_IN_AT);
        });
        for _ in 0..FILL_AT_MOST {
            let _ = client.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                b"blocking",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            );
        }
        assert_eq!(
            free.get(),
            Some(true),
            "a put waited with the session's lock free (seed {seed:#x})"
        );
    });
}

/// A blocking put whose link takes nothing waits in the call that makes it, sent by the one body
/// every put takes (`SessionLinkActions::send_put`), and each wait ends at a blocking send's bound;
/// with the session kept, a put made once the peer reads again reaches it. CONTROL: a put waited,
/// and the clock moved by no less than the bound. Turned red by a put answered at once with
/// nothing sent, as a build whose reader never waits answers it, or by a wait with no bound.
#[test]
fn a_blocking_put_waits_for_room_in_its_call_no_longer_than_the_bound() {
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    /// The most blocking puts made before one waits: the stream takes the first's frame or owes
    /// it, and the one after it asks for room.
    const FILL_AT_MOST: usize = 4;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim, true);
        let put = |payload: &[u8]| {
            client.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                payload,
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            )
        };
        sim.withhold_room(STAND_IN_AT);
        let waited = Rc::new(Cell::new(false));
        let set = Rc::clone(&waited);
        sim.beside_withheld_room(move || set.set(true));
        let before = sim.clock().now_us();
        for _ in 0..FILL_AT_MOST {
            let _ = put(b"blocking");
        }
        let spent = sim.clock().now_us() - before;
        assert!(waited.get(), "CONTROL: a put waited (seed {seed:#x})");
        assert!(spent >= WAIT_US, "CONTROL: the wait was spent: {spent} us");
        assert!(
            spent <= WAIT_US * FILL_AT_MOST as u64,
            "each put waits its own bound at most: {spent} us (seed {seed:#x})"
        );
        assert!(!SessionDrive::is_closed(&*client), "the session is kept");
        sim.give_room(STAND_IN_AT);
        sim.rest(&client);
        let _ = put(b"after");
        sim.rest(&client);
        assert!(
            router.seen(|s| s.samples.iter().any(|(_, value)| value == b"after")),
            "a put made once the peer reads again reaches it (seed {seed:#x})"
        );
    });
}

/// The step that finds a lease ended drops the link before it returns, so the put after it is
/// answered the link lost and not the wait it would spend on a link whose peer is gone. A link of
/// one thread rests on it: its sends do not ask whether its peer is gone (`StreamState::TOLD_BESIDE`
/// of the stream link). CONTROL: within the lease a step keeps the link, and a put on it spends its
/// wait. Turned red by a step that tells the link its peer is gone and leaves it up.
#[test]
fn the_step_that_ends_a_lease_leaves_no_put_the_link() {
    use wz_capi_port::{FanoutError, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    /// The most blocking puts made before one waits: the stream takes the first's frame or owes
    /// it, and the one after it asks for room.
    const FILL_AT_MOST: usize = 4;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim, true);
        let put = || {
            client.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                b"blocking",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            )
        };
        let step = || SessionDrive::step_once(&*client, 0).expect("the session steps");
        router.freeze();
        sim.withhold_room(STAND_IN_AT);
        let spent = (0..FILL_AT_MOST).map(|_| put()).find(Result::is_err);
        assert_eq!(spent, Some(Err(FanoutError::Expired)), "CONTROL");
        step();
        assert_eq!(client.faces_up(), 1, "CONTROL: within the lease");
        sim.advance_ms(super::client_config().lease_ms);
        step();
        assert_eq!(put(), Err(FanoutError::LinkLost), "seed {seed:#x}");
    });
}

/// A peer that asks and then reads nothing costs the session's other peer no more than one wait:
/// the answers behind the first find the stream that took nothing since and wait for none, so the
/// session's KeepAlive reaches the other peer within the lease. CONTROL: an answer waited its whole
/// wait (`SessionLinkActions::blocking_wait_us`), and a wait made for each answer would pass the lease; the link
/// stands, as the expiry policy keeps it. Turned red by a wait made again on a stream that took
/// nothing since.
#[cfg(all(feature = "listen", not(wz_runtime_link_owes)))]
#[test]
fn a_peer_that_reads_nothing_leaves_the_sessions_other_peer_its_keep_alives() {
    use super::sim::{Sim, SESSION_HOST};
    /// The peer beside the one at [`STAND_IN_AT`], which asks nothing.
    const BESIDE_AT: std::net::SocketAddr = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    const QUERIES: u8 = 2;
    /// How far the clock moves at a step.
    const STEP_MS: u32 = 100;
    let config = super::client_config();
    let lease_us = config.lease_ms * 1_000;
    // The wait an answer has on a link held for the session's lease (`SessionLinkActions::blocking_wait_us`).
    let wait_us = config
        .tx_queue
        .wait_before_close_us
        .min(config.keep_alive.lease_left_us(
            config.lease_ms,
            crate::engine::resolve_policy(&config).keep_alive_pace(),
        ));
    assert!(2 * u64::from(QUERIES) * wait_us > lease_us, "CONTROL");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.record_writes_from(SESSION_HOST);
        let asker = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let _beside = sim.tcp_stand_in(BESIDE_AT, 0xc8, CatchAll::None);
        let answerer = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc2),
                    dial_set: crate::DialSet::Every,
                    ..asks
                })
                .dial([STAND_IN_AT, BESIDE_AT].map(|at| format!("tcp/{at}"))),
        );
        sim.steps_until(&answerer, 0, "both links to be up", || {
            answerer.faces_up() == 2
        });
        let asked = answering(&sim, &answerer, "demo/full/**");
        let written_beside = || sim.recorded_writes()[1].len();
        let (written, spoke_us) = (written_beside(), sim.clock().now_us());
        sim.withhold_room(STAND_IN_AT);
        asker.send(Command::QueryBatch(41, QUERIES, "demo/full/a"));
        sim.steps_with_time(&answerer, STEP_MS, "the other peer to be spoken to", || {
            written_beside() > written
        });
        let silent_us = sim.clock().now_us() - spoke_us;
        assert_eq!(
            *asked.lock().unwrap(),
            QUERIES,
            "CONTROL: every query is handed"
        );
        assert!(silent_us >= wait_us, "CONTROL: an answer waited");
        assert!(
            silent_us < lease_us,
            "the other peer heard nothing for {silent_us} us (seed {seed:#x})"
        );
        assert_eq!(answerer.faces_up(), 2, "each link stands");
    });
}

/// The read waits for no room to send the KeepAlive a link owes: with one peer's stream full from the
/// start, each step of two keep-alive intervals spends no time, the other peer is spoken to within
/// them, and the full link's own KeepAlive stays owed and goes once its stream has room. CONTROL:
/// nothing went on the full stream before. Turned red by a KeepAlive that waits for its link's room
/// (`SessionLinkActions::send_owed_keep_alive`).
#[cfg(all(feature = "listen", not(wz_runtime_link_owes)))]
#[test]
fn a_keep_alive_a_full_link_owes_holds_the_read_of_no_other() {
    use super::sim::SESSION_HOST;
    /// The peer beside the one at [`STAND_IN_AT`], whose stream has room.
    const BESIDE_AT: std::net::SocketAddr = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    /// How far the clock moves between two steps.
    const STEP_MS: u64 = 100;
    let config = super::client_config();
    let interval_ms = config.keep_alive.interval_ms(config.lease_ms);
    assert!(3 * interval_ms <= config.lease_ms, "CONTROL");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.record_writes_from(SESSION_HOST);
        let _full = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let _beside = sim.tcp_stand_in(BESIDE_AT, 0xc8, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc2),
                    dial_set: crate::DialSet::Every,
                    ..asks
                })
                .dial([STAND_IN_AT, BESIDE_AT].map(|at| format!("tcp/{at}"))),
        );
        sim.steps_until(&engine, 0, "both links to be up", || engine.faces_up() == 2);
        sim.rest(&engine);
        let written = || -> Vec<usize> { sim.recorded_writes().iter().map(Vec::len).collect() };
        let before = written();
        sim.withhold_room(STAND_IN_AT);
        // One step more than two intervals, so each link's tick ends within them.
        for _ in 0..=2 * interval_ms / STEP_MS {
            sim.advance_ms(STEP_MS);
            let from_us = sim.clock().now_us();
            SessionDrive::step_once(&*engine, 0).expect("the session steps");
            assert_eq!(
                sim.clock().now_us(),
                from_us,
                "the read waited (seed {seed:#x})"
            );
            sim.turn();
        }
        let now = written();
        assert_eq!(now[0], before[0], "CONTROL: the full stream took nothing");
        assert!(
            now[1] > before[1],
            "the other peer was spoken to (seed {seed:#x})"
        );
        room_again(STAND_IN_AT);
        sim.steps_with_time(&engine, 100, "the KeepAlive the full link owed", || {
            written()[0] > before[0]
        });
        assert_eq!(engine.faces_up(), 2, "each link stands (seed {seed:#x})");
    });
}

/// Two sessions, each handed to the world, whose gets fill the stream between them
/// ([`fill_each_other`]).
#[cfg(all(feature = "listen", feature = "query"))]
struct Filling {
    a: super::sim::HandedSession,
    b: super::sim::HandedSession,
    /// The gets' legs, in the order they were asked.
    legs: Vec<Arc<Mutex<super::get::Leg>>>,
    /// How many replies each session's queryable made.
    made: [Arc<Mutex<usize>>; 2],
}

/// Two sessions that each ask the other gets whose replies fill the stream between them, each
/// stream end holding a few kilobytes unread, asked with `opts` once both are at rest: each read
/// waits for room only the other's read makes.
#[cfg(all(feature = "listen", feature = "query"))]
fn fill_each_other(sim: &Sim, opts: &wz_session_core::query_options::QueryOptions) -> Filling {
    use super::get::ask;
    use std::net::{IpAddr, Ipv4Addr};
    use wz_session_core::WhatAmI;
    /// The most a stream end holds unread: a few of the sessions' batches.
    const WINDOW: usize = 4096;
    /// The gets each session asks of the other at once.
    const GETS: usize = 6;
    /// The replies each query is answered with, and the payload of each: together past the window.
    const REPLIES: usize = 4;
    const PAYLOAD: usize = 768;
    sim.bound_streams(WINDOW);
    let made: [Arc<Mutex<usize>>; 2] = Default::default();
    let open = |last: u8, id: u8, dial: Option<String>, key: &str, made: &Arc<Mutex<usize>>| {
        let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
        let base = super::client_config();
        let engine = sim.open_ip_on(
            at,
            base.with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                tx_queue: TxQueueConf {
                    wait_before_close_us: WAIT_US,
                    expiry_keeps_session: false,
                    ..config.tx_queue
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(id),
                ..asks
            })
            .dial(dial)
            .listen(vec![format!("tcp/{at}:0")]),
        );
        let made = made.clone();
        declare(&engine, key, move |engine, query, row| {
            for _ in 0..REPLIES {
                if reply_own(engine, query, row, &[0x5a; PAYLOAD]).is_ok() {
                    *made.lock().unwrap() += 1;
                }
            }
        });
        sim.hand(engine)
    };
    let a = open(2, 0xa1, None, "demo/mutual/a/**", &made[0]);
    let a_at = crate::tests::listened(&a).pop().expect("one port is bound");
    let b = open(3, 0xb2, Some(a_at), "demo/mutual/b/**", &made[1]);
    sim.turns_until("each session to hold its face to the other", || {
        a.faces_up() == 1 && b.faces_up() == 1
    });
    sim.turns_to_rest();
    let mut legs: Vec<Arc<Mutex<super::get::Leg>>> = Vec::new();
    for _ in 0..GETS {
        legs.push(ask(&*a, "demo/mutual/b/x", opts, None).1);
        legs.push(ask(&*b, "demo/mutual/a/x", opts, None).1);
    }
    Filling { a, b, legs, made }
}

/// Two sessions that fill each other's stream ([`fill_each_other`]): the cycle ends once a wait
/// is spent, by the expiry policy that closes the link. No get is left waiting: each ends with its
/// link, which takes the legs of its face. CONTROL: each callback answers, and the clock stood until
/// a wait was spent. Turned red by a wait with no bound, or by a get whose link went unsaid. A link
/// that keeps no rest ends at a reply its stream took in part, which its session finds at its next
/// keep-alive's tick where nothing wakes it. `reader-never-waits` is the build in which both finish
/// (`two_sessions_that_fill_each_others_stream_with_answers_both_finish`).
#[cfg(all(feature = "listen", feature = "query"))]
#[test]
fn two_sessions_that_fill_each_others_stream_are_ended_by_the_bound() {
    use super::get::remote_get;
    use wz_session_core::query_mode::ConsolidationMode;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let opts = remote_get().with_consolidation(ConsolidationMode::None);
        let Filling { a, b, legs, made } = fill_each_other(&sim, &opts);
        let before = sim.clock().now_us();
        let ended = || legs.iter().all(|leg| leg.lock().unwrap().ended);
        let mut unseen_us = 0;
        if cfg!(wz_runtime_link_owes) {
            sim.turns_until("every get to end", ended);
        } else {
            // A keep-alive's interval, which the drain's bound is as well.
            unseen_us = drain_us();
            sim.turns_with_time(10, "every get to end", ended);
        }
        let spent = sim.clock().now_us() - before;
        assert_eq!((a.faces_up(), b.faces_up()), (0, 0), "the link is closed");
        assert!(
            made.iter().any(|made| *made.lock().unwrap() > 0),
            "CONTROL: a callback answers"
        );
        assert!(
            (WAIT_US..=2 * WAIT_US + drain_us() + unseen_us).contains(&spent),
            "one wait of each session at most ends it, and the close's drain: {spent} us (seed \
             {seed:#x})"
        );
    });
}

/// A program's close made on one thread while a send of another's waits for its link's room in its
/// own call, holding the send lock the links' Close is written under. The two are threads of the model
/// checker's run and take their turns in one order: the close goes on until it waits, and then the send.
#[cfg(all(
    feature = "listen",
    feature = "model",
    wz_send_lock,
    not(wz_runtime_link_owes)
))]
mod beside_a_close {
    use std::cell::RefCell;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use wz_capi_port::FanoutError;
    use wz_host_sync::model::{stand_back_after, switch_point};
    use wz_host_sync::spawn_fn;
    use wz_runtime_coop::session_drive::LOOK_US;

    use super::super::sim::in_one_order_of;
    use super::*;

    /// How long a send that may not be dropped waits for room in the tests of a close beside it, in
    /// microseconds: three times the close's own ten seconds, within the lease they open with.
    const LONG_WAIT_US: u64 = 3 * CLOSE_US;
    /// The most a program's close waits, whatever the session's sends may: the limit it is told of
    /// (`LINK_CLOSE_LINGER_US`), in microseconds.
    const CLOSE_US: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;

    /// A session rested on its links to stand-ins listening on TCP at `ats`, whose sends may wait
    /// [`LONG_WAIT_US`] for room, and the stand-ins.
    fn opened_waiting(sim: &Sim, ats: &[SocketAddr]) -> (Vec<StandIn>, EngineHold<IpEngine>) {
        const LEASE_MS: u64 = 12 * CLOSE_US / 1_000;
        let peers = (ats.iter().zip(ROUTER_ZID..))
            .map(|(&at, zid)| sim.tcp_stand_in_leasing(at, zid, LEASE_MS, CatchAll::Held))
            .collect();
        let client = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    lease_ms: LEASE_MS,
                    tx_queue: TxQueueConf {
                        wait_before_close_us: LONG_WAIT_US,
                        no_progress_us: None,
                        expiry_keeps_session: true,
                        batching: false,
                        sizes: [1; wz_session_core::qos::Priority::NUM],
                        ..config.tx_queue
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    dial_set: crate::DialSet::Every,
                    ..asks
                })
                .dial(ats.iter().map(|at| format!("tcp/{at}"))),
        );
        sim.steps_until(&client, 0, "every link to be up", || {
            client.faces_up() == ats.len()
        });
        sim.rest(&client);
        (peers, client)
    }

    /// Run `test` in a world of each seed, its threads' turns in the one order it names.
    fn each_seed_in_one_order(test: impl Fn(&Sim, u64) + Copy + Send + 'static) {
        each_seed(|seed| in_one_order_of(seed, move |sim| test(sim, seed)));
    }

    /// Run `send`, and close `client` on another thread inside the first wait for room it makes,
    /// `after_us` of that wait spent: what `send` came to, and how long the close took by the world's
    /// clock, in microseconds. CONTROL: a wait was made, and the close waited behind it.
    fn closed_inside_the_wait_of<T>(
        sim: &Sim,
        client: &EngineHold<IpEngine>,
        after_us: u64,
        send: impl FnOnce() -> T,
    ) -> (T, u64) {
        let closer = Rc::new(RefCell::new(None));
        let held_us = Arc::<Mutex<Option<u64>>>::default();
        let (begun, session, clock) = (Rc::clone(&closer), client.clone(), sim.clock());
        let took = Arc::clone(&held_us);
        sim.beside_withheld_room(move || {
            clock.advance_us(after_us);
            let (closing, from_us) = (session.clone(), clock.now_us());
            let returned = Arc::clone(&took);
            let thread = spawn_fn(move || {
                SessionDrive::close(&*closing);
                *returned.lock().unwrap() = Some(clock.now_us() - from_us);
            });
            // The close goes on until it waits or returned.
            stand_back_after(0, 0);
            switch_point();
            assert!(SessionDrive::is_closed(&*session), "the close began");
            assert_eq!(*took.lock().unwrap(), None, "it waits behind the send");
            *begun.borrow_mut() = Some(thread.expect("the run starts a thread"));
        });
        let sent = send();
        let closer = closer.borrow_mut().take();
        let closer = closer.expect("CONTROL: the close was made inside a wait");
        closer.join();
        let held_us = held_us.lock().unwrap().take();
        (sent, held_us.expect("the close returns"))
    }

    /// A blocking put of `payload` to the session's peers alone.
    fn blocking_put(client: &EngineHold<IpEngine>, payload: &[u8]) -> Result<usize, FanoutError> {
        use wz_session_core::publish_options::PublishOptions;
        client.publish_on_wire_all(
            "demo/stall",
            &wz_capi_port::WireKey::literal(),
            payload,
            &PublishOptions::put()
                .with_locality(wz_session_core::locality::Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        )
    }

    /// A close returns within its ten seconds though a put of the program's waits for its link's room
    /// in its own call, however long that put may wait and however far into its wait the close is made:
    /// the put gives its wait up as the close's time ends, and is told the session closed. Turned red
    /// by a send whose wait reads no close, or that reads it as its wait starts alone.
    #[test]
    fn a_close_beside_a_put_in_its_call_ends_within_its_ten_seconds() {
        for after_us in [0, CLOSE_US * 7 / 10] {
            each_seed_in_one_order(move |sim, seed| {
                let (_peers, client) = opened_waiting(sim, &[STAND_IN_AT]);
                sim.withhold_room(STAND_IN_AT);
                let (sent, held_us) = closed_inside_the_wait_of(sim, &client, after_us, || {
                    blocking_put(&client, b"blocking")
                });
                assert!(
                held_us <= CLOSE_US,
                "the close took {held_us} us, {after_us} us into the put's wait (seed {seed:#x})"
            );
                assert_eq!(
                    sent,
                    Err(FanoutError::SessionClosed),
                    "{after_us} us into the put's wait (seed {seed:#x})"
                );
            });
        }
    }

    /// A put whose own wait ends first holds the close, which waits behind it for the send lock the
    /// Close is written under, as zenoh-pico's waits for its transmit lock
    /// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `ret = _z_transport_tx_send_t_msg(&ztu->_common, &cm, NULL);`), and is taken off the close's
    /// ten seconds, which a close beside a peer that does not end the stream takes whole. CONTROL: the
    /// put waited its whole bound. Turned red by a close that counts its time from the put's end.
    #[test]
    fn a_close_beside_a_put_that_waits_takes_the_puts_wait_off_its_own_time() {
        each_seed_in_one_order(|sim, seed| {
            let (_router, client) = opened(sim, true);
            sim.withhold_room(STAND_IN_AT);
            let from = sim.clock().now_us();
            let (put_us, held_us) = closed_inside_the_wait_of(sim, &client, 0, || {
                let _ = blocking_put(&client, b"blocking");
                sim.clock().now_us() - from
            });
            // The close goes on as the put lets go of the send lock, and may look once at the link
            // before this thread reads the clock.
            assert!(
                (WAIT_US..=WAIT_US + LOOK_US).contains(&put_us),
                "CONTROL: the put's bound: {put_us} us (seed {seed:#x})"
            );
            assert_eq!(held_us, CLOSE_US, "the close's one time (seed {seed:#x})");
        });
    }

    /// A peer that takes a little of a long put now and then gives that put its whole wait again each
    /// time, and the close beside it no second more than its ten. CONTROL: the stream took a write
    /// before the close's time ended. Turned red by a close's time counted anew from a byte taken.
    #[test]
    fn a_peer_that_reads_a_little_at_a_time_keeps_no_close_past_its_ten_seconds() {
        /// Fragments the put leaves in, one a write.
        const WRITES: usize = 8;
        const TAKES_EVERY_US: u64 = CLOSE_US * 2 / 5;
        each_seed_in_one_order(|sim, seed| {
            let (_peers, client) = opened_waiting(sim, &[STAND_IN_AT]);
            sim.withhold_room(STAND_IN_AT);
            let from_us = sim.clock().now_us();
            for write in 1..=WRITES as u64 {
                sim.room_for_one_write_at(STAND_IN_AT, from_us + write * TAKES_EVERY_US);
            }
            let given = sim.rooms_on_the_clock();
            let long = vec![0x5a; WRITES * usize::from(super::super::client_config().batch_size)];
            let (sent, held_us) =
                closed_inside_the_wait_of(sim, &client, 0, || blocking_put(&client, &long));
            assert!(sim.rooms_on_the_clock() < given, "CONTROL");
            assert!(
                held_us <= CLOSE_US,
                "the close took {held_us} us (seed {seed:#x})"
            );
            assert_eq!(sent, Err(FanoutError::SessionClosed), "seed {seed:#x}");
        });
    }

    /// The waits of one put on several links that take nothing are no longer together than the close's
    /// ten seconds. Turned red by a time counted for each link from its own wait's start.
    #[test]
    fn the_waits_of_several_links_are_one_ten_seconds_of_the_close() {
        const BESIDE_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);
        each_seed_in_one_order(|sim, seed| {
            let ats = [STAND_IN_AT, BESIDE_AT];
            let (_peers, client) = opened_waiting(sim, &ats);
            ats.iter().for_each(|&at| sim.withhold_room(at));
            let (sent, held_us) =
                closed_inside_the_wait_of(sim, &client, 0, || blocking_put(&client, b"blocking"));
            assert!(
                held_us <= CLOSE_US,
                "the close took {held_us} us (seed {seed:#x})"
            );
            assert_eq!(sent, Err(FanoutError::SessionClosed), "seed {seed:#x}");
        });
    }

    /// The wait of an answer the read makes ends with the close's ten seconds as a put's does, and no
    /// answer after it is told as sent. Turned red by a reader's send whose wait reads no close.
    #[test]
    fn a_close_beside_an_answer_the_read_makes_ends_within_its_ten_seconds() {
        const REPLIES: usize = 3;
        let blocking = QosLevel::from_parts(Priority::Data, CongestionControl::Block, false);
        each_seed_in_one_order(move |sim, seed| {
            let (peers, client) = opened_waiting(sim, &[STAND_IN_AT]);
            let made: Arc<Mutex<Vec<bool>>> = Arc::default();
            let into = made.clone();
            declare(&client, "demo/late/**", move |engine, query, row| {
                for _ in 0..REPLIES {
                    let sent = reply_own(engine, query, row, b"one").is_ok();
                    into.lock().unwrap().push(sent);
                }
            });
            sim.rest(&client);
            sim.withhold_room(STAND_IN_AT);
            peers[0].send(Command::QueryOf(50, "demo/late/a", blocking));
            let ((), held_us) = closed_inside_the_wait_of(sim, &client, 0, || {
                while made.lock().unwrap().is_empty() {
                    sim.turn();
                    let _ = SessionDrive::step_once(&*client, 0);
                }
            });
            assert!(
                held_us <= CLOSE_US,
                "the close took {held_us} us (seed {seed:#x})"
            );
            assert_eq!(
                *made.lock().unwrap(),
                [false; REPLIES],
                "no answer of a link that took nothing is told as sent (seed {seed:#x})"
            );
        });
    }
}
