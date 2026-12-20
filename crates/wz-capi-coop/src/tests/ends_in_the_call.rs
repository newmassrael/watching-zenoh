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

/// The stand-in beside the one at [`STAND_IN_AT`].
#[cfg(feature = "listen")]
const BESIDE_AT: std::net::SocketAddr = std::net::SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
    7447,
);

/// A peer whose config is the tests' own but for its keep-alive, linked to two stand-ins: the one
/// at [`STAND_IN_AT`], whose subscriber takes every put, and the one at [`BESIDE_AT`], which holds
/// none, so nothing but the peer's keep-alives reaches it. The world records what the peer writes,
/// its links' streams in the order it dialled them ([`Sim::recorded_writes`]).
#[cfg(feature = "listen")]
fn two_linked(
    sim: &Sim,
    keep_alive: wz_session_core::session_init_params::KeepAliveConf,
) -> (StandIn, StandIn, EngineHold<IpEngine>) {
    sim.record_writes_from(super::sim::SESSION_HOST);
    let stalled = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let beside = sim.tcp_stand_in(BESIDE_AT, 0xc8, CatchAll::None);
    let publisher = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                zid: config_zid(0xc2),
                whatami: wz_session_core::WhatAmI::Peer,
                dial_set: crate::DialSet::Every,
                keep_alive,
                ..config
            })
            .dial([STAND_IN_AT, BESIDE_AT].map(|at| format!("tcp/{at}"))),
    );
    sim.steps_until(&publisher, 0, "both links to be up", || {
        publisher.faces_up() == 2
    });
    sim.rest(&publisher);
    (stalled, beside, publisher)
}

/// How many bytes the peer of [`two_linked`] wrote to the stand-in at [`BESIDE_AT`].
#[cfg(feature = "listen")]
fn written_beside(sim: &Sim) -> usize {
    let streams = sim.recorded_writes();
    assert_eq!(streams.len(), 2, "a stream to each stand-in");
    streams[1].len()
}

/// A blocking put on both links of `publisher`, the one at [`STAND_IN_AT`] first: how long it held its
/// caller on the world's clock, in microseconds.
#[cfg(feature = "listen")]
fn held_by_a_put(sim: &Sim, publisher: &EngineHold<IpEngine>) -> u64 {
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    let before = sim.clock().now_us();
    let _ = publisher.publish_on_wire_all(
        "demo/stall",
        &WireKey::literal(),
        b"blocking",
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Block),
    );
    sim.clock().now_us() - before
}

/// A blocking put that waits on a link whose peer reads nothing, under the waits and the lease a
/// session opens with by default, leaves the session's other link silent for less than the lease its
/// peer gives it, wherever in that link's keep-alive ticks it begins: its bound leaves the link the
/// two intervals it may be silent (`blocking_wait_us`), what the link is sent next waiting behind it.
/// CONTROL: the put waited its whole bound, and at the worst moment the whole `wait_before_close`
/// would have passed the lease. Turned red by a wait bounded by `wait_before_close` and the lease
/// alone.
#[cfg(feature = "listen")]
#[test]
fn a_put_a_stalled_link_holds_leaves_the_other_link_within_its_peers_lease() {
    use wz_session_core::session_init_params::{KeepAliveConf, WAIT_BEFORE_CLOSE_US};
    /// How far apart the moments of the keep-alive's ticks are at which the put is made.
    const APART_MS: u64 = 500;
    /// How far the clock moves at a step before the put.
    const STEP_MS: u32 = 100;
    let lease_us = super::client_config().lease_ms * 1_000;
    let interval_ms = KeepAliveConf::PICO.interval_ms(lease_us / 1_000, lease_us / 1_000);
    let longest_us = Cell::new(0);
    for after_ms in (0..2 * interval_ms).step_by(APART_MS as usize) {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_stalled, _beside, publisher) = two_linked(&sim, KeepAliveConf::PICO);
            sim.withhold_room(STAND_IN_AT);
            assert_eq!(
                held_by_a_put(&sim, &publisher),
                0,
                "CONTROL: the stream takes the first's frame or the link keeps it"
            );
            let (mut written, mut spoke_us) = (written_beside(&sim), sim.clock().now_us());
            let put_at_us = spoke_us + after_ms * 1_000;
            sim.steps_with_time(&publisher, STEP_MS, "the put's moment", || {
                let now_us = sim.clock().now_us();
                let so_far = written_beside(&sim);
                if so_far > written {
                    (written, spoke_us) = (so_far, now_us);
                }
                now_us >= put_at_us
            });
            longest_us.set(longest_us.get().max(sim.clock().now_us() - spoke_us));
            assert_eq!(
                held_by_a_put(&sim, &publisher),
                lease_us - 2 * interval_ms * 1_000,
                "CONTROL: the put waited its whole bound (seed {seed:#x})"
            );
            assert!(
                written_beside(&sim) > written,
                "the put went on to the other link"
            );
            let silent_us = sim.clock().now_us() - spoke_us;
            assert!(
                silent_us < lease_us,
                "a put {after_ms} ms on left the other link silent for {silent_us} us \
                 (seed {seed:#x})"
            );
        });
    }
    assert!(
        longest_us.get() + WAIT_BEFORE_CLOSE_US > lease_us,
        "CONTROL: a put was made after {} us of silence",
        longest_us.get()
    );
}

/// Two keep-alives in a lease leave a put no wait beside the session's other links: a link with no
/// room is asked once and its caller held for nothing. CONTROL: with three the same put is held.
/// Turned red by a wait of the lease.
#[cfg(feature = "listen")]
#[test]
fn a_put_the_keep_alives_leave_no_wait_asks_its_link_once() {
    use wz_session_core::session_init_params::KeepAliveConf;
    each_seed(|seed| {
        for (per_lease, held) in [(2, false), (3, true)] {
            let sim = Sim::new(seed);
            let (_stalled, _beside, publisher) = two_linked(&sim, KeepAliveConf::pico(per_lease));
            sim.withhold_room(STAND_IN_AT);
            let filled_us = held_by_a_put(&sim, &publisher);
            assert_eq!(filled_us, 0, "CONTROL: the link had room");
            assert_eq!(
                held_by_a_put(&sim, &publisher) > 0,
                held,
                "{per_lease} keep-alives in a lease (seed {seed:#x})"
            );
        }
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
/// or by a get that outlives its deadline.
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
        sim.turns_until("the link to close", || {
            a.faces_up() == 0 && b.faces_up() == 0
        });
        let spent = sim.clock().now_us() - asked;
        assert!(
            (WAIT_US..=2 * WAIT_US + drain_us()).contains(&spent),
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
