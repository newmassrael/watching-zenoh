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
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let base = sim.config();
    let client = sim.open_ip(
        base.with(|config| CoopConfig {
            zid: config_zid(0xc1),
            tx_queue: TxQueueConf {
                wait_before_close_us: WAIT_US,
                no_progress_us: None,
                expiry_keeps_session: keeps,
                batching: false,
                sizes: [1; wz_session_core::qos::Priority::NUM],
                ..config.tx_queue
            },
            ..config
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

/// A close made on one thread while another's put waits for its link's room waits behind that put,
/// which holds the send lock the Close is written under, as zenoh-pico's waits for its transmit lock
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `ret = _z_transport_tx_send_t_msg(&ztu->_common, &cm, NULL);`): for what is left of the put's
/// bound, and the stream the put found full takes its Close at once or not at all. So a program's
/// close returns within one send's bound and the close's own drain. CONTROL: the put waited its
/// whole bound. Turned red by a Close written beside the put's frame, or by a close that waits for
/// the stream's room a second time.
#[cfg(all(wz_send_lock, not(wz_runtime_link_owes)))]
#[test]
fn a_close_beside_a_put_that_waits_is_held_no_longer_than_the_puts_bound() {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    /// The most the closing thread is waited for before the test fails rather than hangs.
    const STALL: Duration = Duration::from_secs(30);
    /// The turns a close that waits for nothing is given to return in.
    const TURNS: usize = 1_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, client) = opened(&sim, true);
        sim.withhold_room(STAND_IN_AT);
        let closer = Rc::new(RefCell::new(None));
        let (begun, session, clock) = (Rc::clone(&closer), client.clone(), sim.clock());
        sim.beside_withheld_room(move || {
            let closing = session.clone();
            let thread = std::thread::spawn(move || {
                SessionDrive::close(&*closing);
                clock.now_us()
            });
            let deadline = Instant::now() + STALL;
            while !SessionDrive::is_closed(&*session) {
                assert!(Instant::now() < deadline, "the close never began");
                std::thread::yield_now();
            }
            (0..TURNS).for_each(|_| std::thread::yield_now());
            assert!(!thread.is_finished(), "the close waits behind the put");
            *begun.borrow_mut() = Some(thread);
        });
        let from = sim.clock().now_us();
        let _ = client.publish_on_wire_all(
            "demo/stall",
            &WireKey::literal(),
            b"blocking",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        let put_us = sim.clock().now_us() - from;
        assert_eq!(put_us, WAIT_US, "CONTROL: the put's bound (seed {seed:#x})");
        let closed_at = closer
            .borrow_mut()
            .take()
            .expect("CONTROL: the close was made inside the put's wait")
            .join()
            .expect("the close returns");
        let held_us = closed_at - from;
        assert!(
            (WAIT_US..=WAIT_US + drain_us()).contains(&held_us),
            "the close returned {held_us} us after the put began (seed {seed:#x})"
        );
    });
}

/// A peer that asks and then reads nothing costs the session's other peer no more than one wait:
/// the answers behind the first find the stream that took nothing since and wait for none, so the
/// session's KeepAlive reaches the other peer within the lease. CONTROL: an answer waited its whole
/// wait, and a wait made for each answer would pass the lease; the link stands, as the expiry policy
/// keeps it. Turned red by a wait made again on a stream that took nothing since.
#[cfg(all(feature = "listen", not(wz_runtime_link_owes)))]
#[test]
fn a_peer_that_reads_nothing_leaves_the_sessions_other_peer_its_keep_alives() {
    use super::sim::{Sim, SESSION_HOST};
    use wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US;
    /// The peer beside the one at [`STAND_IN_AT`], which asks nothing.
    const BESIDE_AT: std::net::SocketAddr = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    const QUERIES: u8 = 2;
    /// How far the clock moves at a step.
    const STEP_MS: u32 = 100;
    let lease_us = super::client_config().lease_ms * 1_000;
    assert!(
        2 * u64::from(QUERIES) * WAIT_BEFORE_CLOSE_US > lease_us,
        "CONTROL"
    );
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.record_writes_from(SESSION_HOST);
        let asker = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let _beside = sim.tcp_stand_in(BESIDE_AT, 0xc8, CatchAll::None);
        let answerer = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    zid: config_zid(0xc2),
                    whatami: wz_session_core::WhatAmI::Peer,
                    dial_set: crate::DialSet::Every,
                    ..config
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
        assert!(
            silent_us >= WAIT_BEFORE_CLOSE_US,
            "CONTROL: an answer waited"
        );
        assert!(
            silent_us < lease_us,
            "the other peer heard nothing for {silent_us} us (seed {seed:#x})"
        );
        assert_eq!(answerer.faces_up(), 2, "each link stands");
    });
}

/// A KeepAlive that falls due while the program's put waits for a peer's room waits behind that
/// put, which holds the send lock the read sends it under, and the session's other peer still hears
/// from the session within its lease: the line's silence of one interval and the put's whole wait,
/// the session's own bound, come to less. CONTROL: the read stood behind the put until it ended, and
/// the put waited its whole bound. Turned red by a KeepAlive written beside the put (`DirectSink::sends`
/// taking no lock), or by a put whose bound with an interval passes the lease.
#[cfg(all(wz_send_lock, feature = "listen", not(wz_runtime_link_owes)))]
#[test]
fn a_keep_alive_pushed_back_by_a_put_that_waits_reaches_the_other_peer_within_the_lease() {
    use super::sim::{Sim, SESSION_HOST};
    use std::cell::RefCell;
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US;
    /// The peer beside the one at [`STAND_IN_AT`], which reads all along.
    const BESIDE_AT: std::net::SocketAddr = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    /// How far the clock moves at a step.
    const STEP_MS: u32 = 100;
    /// The turns a read that waits for nothing is given to return in.
    const TURNS: usize = 1_000;
    let lease_us = super::client_config().lease_ms * 1_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.record_writes_from(SESSION_HOST);
        let _full = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let _beside = sim.tcp_stand_in(BESIDE_AT, 0xc8, CatchAll::Held);
        let session = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    zid: config_zid(0xc2),
                    whatami: wz_session_core::WhatAmI::Peer,
                    dial_set: crate::DialSet::Every,
                    ..config
                })
                .dial([STAND_IN_AT, BESIDE_AT].map(|at| format!("tcp/{at}"))),
        );
        sim.steps_until(&session, 0, "both links to be up", || {
            session.faces_up() == 2
        });
        sim.rest(&session);
        let written_beside = || sim.recorded_writes()[1].len();
        // A KeepAlive ends the tick before the silence measured: the next is due an interval on.
        let written = written_beside();
        sim.steps_with_time(&session, STEP_MS, "a KeepAlive to the other peer", || {
            written_beside() > written
        });
        let (written, spoke_us) = (written_beside(), sim.clock().now_us());
        sim.advance_ms(lease_us / 3_000);
        sim.withhold_room(STAND_IN_AT);
        let reader = Rc::new(RefCell::new(None));
        let (begun, read) = (Rc::clone(&reader), session.clone());
        sim.beside_withheld_room(move || {
            let thread = std::thread::spawn(move || {
                SessionDrive::step_once(&*read, 0).expect("the session stands");
            });
            (0..TURNS).for_each(|_| std::thread::yield_now());
            assert!(
                !thread.is_finished(),
                "CONTROL: the KeepAlive waits behind the put"
            );
            *begun.borrow_mut() = Some(thread);
        });
        let from = sim.clock().now_us();
        let _ = session.publish_on_wire_all(
            "demo/stall",
            &WireKey::literal(),
            b"blocking",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        reader
            .borrow_mut()
            .take()
            .expect("CONTROL: the read was made inside the put's wait")
            .join()
            .expect("the read returns");
        assert_eq!(
            sim.clock().now_us() - from,
            WAIT_BEFORE_CLOSE_US,
            "CONTROL: the put waited its whole bound"
        );
        assert!(
            written_beside() > written,
            "the other peer is spoken to once the put lets go (seed {seed:#x})"
        );
        let silent_us = sim.clock().now_us() - spoke_us;
        assert!(
            silent_us < lease_us,
            "the other peer heard nothing for {silent_us} us (seed {seed:#x})"
        );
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
                zid: config_zid(id),
                tx_queue: TxQueueConf {
                    wait_before_close_us: WAIT_US,
                    expiry_keeps_session: false,
                    ..config.tx_queue
                },
                ..config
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
/// link, as a build that names the faces each get's Finals are owed by ends a face's legs with it
/// (`get-legs-by-face`). CONTROL: each callback answers, and the clock stood until a wait was
/// spent. Turned red by a wait with no bound, or by a get whose link went unsaid.
/// `reader-never-waits` is the build in which both finish
/// (`two_sessions_that_fill_each_others_stream_with_answers_both_finish`).
#[cfg(all(feature = "listen", feature = "query", feature = "get-legs-by-face"))]
#[test]
fn two_sessions_that_fill_each_others_stream_are_ended_by_the_bound() {
    use super::get::remote_get;
    use wz_session_core::query_mode::ConsolidationMode;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let opts = remote_get().with_consolidation(ConsolidationMode::None);
        let Filling { a, b, legs, made } = fill_each_other(&sim, &opts);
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

/// Two sessions that fill each other's stream ([`fill_each_other`]) in a build that counts each
/// get's Finals, as zenoh-pico's pending query counts them: the bound ends the cycle and closes the
/// link as it does where a get's legs name their faces, and a get the link left unanswered, whose
/// count names no face, stands past the loss until its deadline ends it. CONTROL: each callback
/// answers, the link closes within one wait of each session and the close's drain, and a get
/// stands once it closed. Turned red by a wait with no bound, by a loss that ends a counted get,
/// or by a get that outlives its deadline. A link that keeps no rest ends at a reply its stream
/// took in part, which its session finds at its next keep-alive's tick where nothing wakes it.
#[cfg(all(
    feature = "listen",
    feature = "query",
    not(feature = "get-legs-by-face")
))]
#[test]
fn two_sessions_that_fill_each_others_stream_are_ended_by_the_bound_and_their_gets_by_the_deadline()
{
    use super::get::remote_get;
    use wz_session_core::query_mode::ConsolidationMode;
    /// Each get's deadline, past the bound and the close's drain.
    const DEADLINE_MS: u32 = 10_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut opts = remote_get().with_consolidation(ConsolidationMode::None);
        opts.timeout_ms = DEADLINE_MS;
        assert!(
            2 * WAIT_US + drain_us() < u64::from(DEADLINE_MS) * 1_000,
            "CONTROL: the deadline lies past the bound"
        );
        let asked = sim.clock().now_us();
        let Filling { a, b, legs, made } = fill_each_other(&sim, &opts);
        let closed = || a.faces_up() == 0 && b.faces_up() == 0;
        let mut unseen_us = 0;
        if cfg!(wz_runtime_link_owes) {
            sim.turns_until("the link to close", closed);
        } else {
            // A keep-alive's interval, which the drain's bound is as well.
            unseen_us = drain_us();
            sim.turns_with_time(10, "the link to close", closed);
        }
        let spent = sim.clock().now_us() - asked;
        assert!(
            (WAIT_US..=2 * WAIT_US + drain_us() + unseen_us).contains(&spent),
            "one wait of each session at most ends it, and the close's drain: {spent} us (seed \
             {seed:#x})"
        );
        assert!(
            made.iter().any(|made| *made.lock().unwrap() > 0),
            "CONTROL: a callback answers"
        );
        assert!(
            legs.iter().any(|leg| !leg.lock().unwrap().ended),
            "CONTROL: a get stands once the link closed (seed {seed:#x})"
        );
        sim.turns_with_time(10, "every get to end", || {
            legs.iter().all(|leg| leg.lock().unwrap().ended)
        });
        let lived = sim.clock().now_us() - asked;
        assert!(
            lived >= u64::from(DEADLINE_MS) * 1_000,
            "a get ended by its deadline, not by the loss: {lived} us (seed {seed:#x})"
        );
    });
}
