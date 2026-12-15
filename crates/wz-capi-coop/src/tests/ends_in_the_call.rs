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
/// `keeps` says.
fn opened(sim: &Sim, keeps: bool) -> (StandIn, EngineHold<IpEngine>) {
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let base = sim.config();
    let client = sim.open_ip(CoopConfig {
        zid: config_zid(0xc1),
        endpoints: vec![format!("tcp/{STAND_IN_AT}")],
        tx_queue: TxQueueConf {
            wait_before_close_us: WAIT_US,
            no_progress_us: None,
            expiry_keeps_session: keeps,
            batching: false,
            ..base.tx_queue
        },
        ..base
    });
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

/// A blocking put that waits in its call for the room of a full stream while the session's read
/// finds the link's stream ended by its peer: the read's look takes nothing the put holds, and
/// ends the link's own stream through the read's handle, so the put's wait ends at once and the
/// put answers the link's end rather than spending its bound. CONTROL: the put waited, and the read
/// lost the link inside that wait. Turned red by a loss that leaves the sender holding the face's
/// place to wait out its bound (`DirectFace::drop_link`).
#[cfg(feature = "threads")]
#[test]
fn a_put_waiting_for_room_answers_the_loss_its_read_finds_inside_the_wait() {
    use super::sim::end_stream_beside;
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    /// The most blocking puts made before one waits, as in the test of a put's wait above.
    const FILL_AT_MOST: usize = 8;
    /// The most steps of the read made inside the wait before the link is lost.
    const READS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, client) = opened(&sim, false);
        sim.withhold_room(STAND_IN_AT);
        let lost_at = Rc::new(Cell::new(None));
        let set = Rc::clone(&lost_at);
        let session = EngineHold::clone(&client);
        let clock = sim.clock();
        sim.beside_withheld_room(move || {
            // The peer's end of the stream goes, which wakes no writer waiting for its room.
            end_stream_beside(STAND_IN_AT);
            for _ in 0..READS {
                if session.faces_up() == 0 {
                    break;
                }
                let _ = SessionDrive::step_once(&*session, 0);
            }
            if session.faces_up() == 0 {
                set.set(Some(clock.now_us()));
            }
        });
        for _ in 0..FILL_AT_MOST {
            let answer = client.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                b"blocking",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            );
            let Some(at) = lost_at.get() else {
                continue;
            };
            let spent = sim.clock().now_us() - at;
            assert!(
                spent < WAIT_US,
                "the put ended {spent} us after its read lost the link, not within its bound \
                 {WAIT_US} us (seed {seed:#x})"
            );
            assert!(
                answer.is_err(),
                "the put answers the link's end: {answer:?} (seed {seed:#x})"
            );
            return;
        }
        panic!("CONTROL: a blocking put waited, and its read lost the link inside the wait");
    });
}

/// Two sessions that each ask the other gets whose replies fill the stream between them, each
/// stream end holding a few kilobytes unread: each read waits for room only the other's read
/// makes, and the cycle ends once a wait is spent, by the expiry policy that closes the link. No
/// get is left waiting: each ends with its link. CONTROL: each callback answers, and the clock
/// stood until a wait was spent. Turned red by a wait with no bound, or by a get whose link went
/// unsaid. `reader-never-waits` is the build in which both finish
/// (`two_sessions_that_fill_each_others_stream_with_answers_both_finish`).
#[cfg(all(feature = "listen", feature = "query"))]
#[test]
fn two_sessions_that_fill_each_others_stream_are_ended_by_the_bound() {
    use super::get::{ask, remote_get, Leg};
    use std::net::{IpAddr, Ipv4Addr};
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::WhatAmI;
    /// The most a stream end holds unread: a few of the sessions' batches.
    const WINDOW: usize = 4096;
    /// The gets each session asks of the other at once.
    const GETS: usize = 6;
    /// The replies each query is answered with, and the payload of each: together past the window.
    const REPLIES: usize = 4;
    const PAYLOAD: usize = 768;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.bound_streams(WINDOW);
        let made: [Arc<Mutex<usize>>; 2] = Default::default();
        let open = |last: u8, id: u8, dial: Option<String>, key: &str, made: &Arc<Mutex<usize>>| {
            let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
            let base = super::client_config();
            let engine = sim.open_ip_on(
                at,
                CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(id),
                    listen: vec![format!("tcp/{at}:0")],
                    endpoints: dial.into_iter().collect(),
                    tx_queue: TxQueueConf {
                        wait_before_close_us: WAIT_US,
                        expiry_keeps_session: false,
                        ..base.tx_queue
                    },
                    ..base
                },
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
        let a_at = a.listening().pop().expect("one port is bound");
        let b = open(3, 0xb2, Some(a_at), "demo/mutual/b/**", &made[1]);
        sim.turns_until("each session to hold its face to the other", || {
            a.faces_up() == 1 && b.faces_up() == 1
        });
        sim.turns_to_rest();
        let opts = remote_get().with_consolidation(ConsolidationMode::None);
        let mut legs: Vec<Arc<Mutex<Leg>>> = Vec::new();
        for _ in 0..GETS {
            legs.push(ask(&*a, "demo/mutual/b/x", &opts, None).1);
            legs.push(ask(&*b, "demo/mutual/a/x", &opts, None).1);
        }
        let before = sim.clock().now_us();
        sim.turns_until("every get to end", || {
            legs.iter().all(|leg| leg.lock().unwrap().ended)
        });
        let spent = sim.clock().now_us() - before;
        assert_eq!((a.faces_up(), b.faces_up()), (0, 0), "the link is closed");
        assert!(
            made.iter().any(|made| *made.lock().unwrap() > 0),
            "CONTROL: a callback answers"
        );
        assert!(
            (WAIT_US..=2 * WAIT_US + drain_us()).contains(&spent),
            "one wait of each session at most ends it, and the close's drain: {spent} us (seed \
             {seed:#x})"
        );
    });
}
