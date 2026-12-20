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
pub(super) const WAIT_US: u64 = 50_000;
/// The most a closed link waits for its stream to take what it owes, its Close among it: the
/// keep-alive interval of the lease the tests open with, in microseconds
/// (`TxPipeline::close_wait_us`).
pub(super) fn drain_us() -> u64 {
    super::client_config().lease_ms * 1_000 / 3
}

/// A client rested on its link to a stand-in, which has room still; a spent wait settled as
/// `keeps` says. A lane of its link holds one batch, as a link of the arena does whatever its queue
/// says, so a blocking send finds no room where a link has lanes of its own (`link-pipeline`) too.
pub(super) fn opened(sim: &Sim, keeps: bool) -> (StandIn, EngineHold<IpEngine>) {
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

/// A KeepAlive that falls due while the program's put waits for a peer's room is not sent beside
/// that put, which holds the send lock, and the read it is due in goes on; it leaves once the put
/// lets go, and the session's other peer hears from the session within its lease. CONTROL: the put
/// waited its whole bound. Turned red by a read that waits for the put (`DirectSink::sends`
/// waiting where it is asked to try), by a KeepAlive written beside it (`sends` taking no lock),
/// or by one refused the lock and not owed.
#[cfg(all(wz_send_lock, feature = "listen", not(wz_runtime_link_owes)))]
#[test]
fn a_keep_alive_pushed_back_by_a_put_that_waits_reaches_the_other_peer_within_the_lease() {
    use super::sim::{Sim, SESSION_HOST};
    use std::time::{Duration, Instant};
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
    /// How long a read that waits for no send is given to return in, of the host's time.
    const STALL: Duration = Duration::from_secs(2);
    let lease_us = super::client_config().lease_ms * 1_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.record_writes_from(SESSION_HOST);
        let _full = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        // It subscribes to nothing, so the put is not for it and the KeepAlive is all it hears.
        let _beside = sim.tcp_stand_in(BESIDE_AT, 0xc8, CatchAll::None);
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
        let went_on = Rc::new(Cell::new(false));
        let in_wait = Rc::new(Cell::new(None));
        let (returned, read, seen) = (Rc::clone(&went_on), session.clone(), Rc::clone(&in_wait));
        sim.beside_withheld_room(move || {
            let thread = std::thread::spawn(move || {
                SessionDrive::step_once(&*read, 0).expect("the session stands");
            });
            let deadline = Instant::now() + STALL;
            while Instant::now() < deadline && !thread.is_finished() {
                std::thread::yield_now();
            }
            returned.set(thread.is_finished());
            seen.set(Some(super::sim::recorded_beside()[1].len()));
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
        assert!(
            went_on.get(),
            "the read returns while the put waits (seed {seed:#x})"
        );
        assert_eq!(
            in_wait.get(),
            Some(written),
            "nothing is written beside the put while it waits (seed {seed:#x})"
        );
        assert_eq!(
            sim.clock().now_us() - from,
            WAIT_BEFORE_CLOSE_US,
            "CONTROL: the put waited its whole bound"
        );
        SessionDrive::step_once(&*session, 0).expect("the session stands");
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

/// Two sessions whose puts fill each other's stream, each put holding its session's send lock for
/// the room only the other's read makes, while each session's other peer is owed a KeepAlive: both
/// reads go on, so each put has its room and neither waits its bound. CONTROL: each put waited for
/// room, the clock stood, and each KeepAlive reaches its peer once the puts are made. Turned red by a
/// read that waits for the send lock to send its KeepAlive: each read stands behind its own
/// session's put, which stands for the other's read.
#[cfg(all(
    wz_send_lock,
    feature = "push",
    feature = "listen",
    feature = "query",
    not(wz_runtime_link_owes)
))]
#[test]
fn two_sessions_whose_puts_fill_each_others_stream_both_go_on_reading_past_a_due_keep_alive() {
    use super::sim::{beside_the_next_withheld_room, unbound_streams, Sim};
    use std::cell::Cell;
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::{Duration, Instant};
    use wz_capi_port::{FilterPlane, SubscriberSink, WireKey};
    use wz_session_core::declare_form::InterestAsk;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;
    /// The most a stream end holds unread, less than a put and more than half of one.
    const WINDOW: usize = 2_048;
    const PAYLOAD: usize = 3_000;
    /// How long a read that waits for no send is given to return in, of the host's time.
    const STALL: Duration = Duration::from_secs(2);
    /// The steps a read makes to empty what its stream holds.
    const STEPS: usize = 16;
    let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    let put = |session: &IpEngine| {
        session.publish_on_wire_all(
            "demo/mutual",
            &WireKey::literal(),
            &[0x5a; PAYLOAD],
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        )
    };
    let interval_ms = super::client_config().lease_ms / 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.bound_streams(WINDOW);
        sim.record_writes_from(host(2));
        let heard: [Arc<Mutex<Vec<usize>>>; 2] = Default::default();
        let open =
            |last: u8, id: u8, whatami, dial: Vec<String>, heard: &Arc<Mutex<Vec<usize>>>| {
                let engine = sim.open_ip_on(
                    host(last),
                    super::client_config()
                        .with(|config| CoopConfig {
                            whatami,
                            zid: config_zid(id),
                            dial_set: crate::DialSet::Every,
                            ..config
                        })
                        .dial(dial)
                        .listen(vec![format!("tcp/{}:0", host(last))]),
                );
                let heard = heard.clone();
                engine
                    .declare_entity_on_wire(
                        "demo/mutual",
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                                heard.lock().unwrap().push(sample.payload.len());
                            }),
                        ),
                    )
                    .expect("the session declares its subscriber");
                // A peer names its subscribers to one that asks, so a put is sent to the other session
                // alone.
                let filter = engine
                    .declare_write_filter(
                        FilterPlane::Subscribers,
                        "demo/mutual",
                        &WireKey::literal(),
                        Some(InterestAsk {
                            mapping_id: 0,
                            suffix: Some("demo/mutual"),
                            aggregate: false,
                        }),
                        Locality::Remote,
                        None,
                    )
                    .expect("the session asks for the subscribers")
                    .id;
                (engine, filter)
            };
        let (a, a_filter) = open(2, 0xa1, WhatAmI::Peer, Vec::new(), &heard[0]);
        let a_at = crate::tests::listened(&a).pop().expect("one port is bound");
        let a_turned = sim.beside(&a);
        let _d = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (b, b_filter) = open(
            3,
            0xb2,
            WhatAmI::Client,
            vec![a_at.clone(), format!("tcp/{STAND_IN_AT}")],
            &heard[1],
        );
        let b_turned = sim.beside(&b);
        sim.turns_until("the two to hold their face", || a.faces_up() == 1);
        let _c = sim.tcp_stand_in_dialling(
            host(9),
            a_at.trim_start_matches("tcp/").parse().expect("an address"),
            0xd4,
            WhatAmI::Client,
        );
        sim.turns_until("each to hold both of its faces", || {
            a.faces_up() == 2 && b.faces_up() == 2
        });
        // Past a tick no session spoke in, so the next tick of every link ends silent.
        let silent_at = sim.clock().now_us() + 3 * interval_ms * 1_000;
        sim.turns_with_time(100, "each link to be silent for a tick", || {
            sim.clock().now_us() >= silent_at
        });
        // Stepped from here on by the threads that stand for their read tasks alone.
        drop((a_turned, b_turned));
        sim.advance_ms(interval_ms);
        assert_eq!(
            [(&a, a_filter), (&b, b_filter)]
                .map(|(session, filter)| (session.faces_up(), session.write_filter_active(filter))),
            [(2, false); 2],
            "CONTROL: each holds both faces and knows the other's subscriber (seed {seed:#x})"
        );
        let written_beside = {
            let sim = &sim;
            move || sim.recorded_writes()[1].len()
        };
        let written = written_beside();

        let stalled = Rc::new(Cell::new(None));
        let others = Rc::new(Cell::new(None));
        let (begun, sent) = (Rc::clone(&stalled), Rc::clone(&others));
        let (read_a, read_b) = (a.clone(), b.clone());
        sim.beside_withheld_room(move || {
            let putting = read_b.clone();
            beside_the_next_withheld_room(move || {
                let reads = [read_a, read_b].map(|session| {
                    std::thread::spawn(move || {
                        for _ in 0..STEPS {
                            SessionDrive::step_once(&*session, 0).expect("the session stands");
                        }
                    })
                });
                let deadline = Instant::now() + STALL;
                while Instant::now() < deadline && reads.iter().any(|read| !read.is_finished()) {
                    std::thread::yield_now();
                }
                let stood = reads.iter().filter(|read| !read.is_finished()).count();
                // The stand-ins are sent the puts too and read nothing while a put waits: their
                // streams take the rest once the two reads are judged.
                if stood == 0 {
                    unbound_streams();
                }
                begun.set(Some(stood));
            });
            sent.set(put(&putting).ok());
        });
        let from = sim.clock().now_us();
        let made = put(&a);
        let waited_us = sim.clock().now_us() - from;
        assert_eq!(
            (stalled.get(), waited_us),
            (Some(0), 0),
            "the reads that stood behind their session's put, and what the puts waited of their \
             bound (seed {seed:#x})"
        );
        assert!(
            others.get().is_some() && made.is_ok(),
            "each put is sent (seed {seed:#x})"
        );
        for _ in 0..STEPS {
            SessionDrive::step_once(&*a, 0).expect("a stands");
            SessionDrive::step_once(&*b, 0).expect("b stands");
        }
        for (at, heard) in heard.iter().enumerate() {
            assert_eq!(
                *heard.lock().unwrap(),
                [PAYLOAD],
                "session {at} hears the other's put whole (seed {seed:#x})"
            );
        }
        assert!(
            written_beside() > written,
            "a's other peer is spoken to (seed {seed:#x})"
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
