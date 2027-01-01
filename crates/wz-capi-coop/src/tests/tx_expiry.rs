// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A blocking put past its deadline under `tx-expiry-keeps-session`: the session is kept, the
//! put that found no room is refused to its caller, and every put answered as sent reaches the
//! peer, the frames the link owed when the put expired among them. Upstream's answer closes the
//! session and tells the sender nothing (`TxQueueConf::expiry_keeps_session`); the policy's tells
//! the sender, so a caller told a put was sent can count on it.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list: a peer that
//! stops reading is a stream whose room the world withholds, and a wait for that room spends its
//! whole bound of the session's clock. A stream link keeps what its stream did not take, so the
//! frames it owes when a put expires are written once the peer reads again.
//!
//! A droppable put that found no room is dropped, whatever the policy of the expiry, and told to
//! its caller where the queue profile tells a drop (`HeldDrop::tells`).

use wz_capi_port::{
    FanoutError, FilterId, FilterPlane, FilteredPut, KeyHold, SessionApi, SessionDrive, WireKey,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::declare_form::InterestAsk;
#[cfg(feature = "link-settings")]
use wz_session_core::link_settings::LinkSettings;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::{HeldDrop, TxQueueConf};

#[cfg(feature = "threads")]
use std::cell::RefCell;
#[cfg(feature = "threads")]
use std::rc::Rc;

use super::sim::{each_seed, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{config_zid, CatchAll, Command, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// How long a blocking put waits for room in all, in microseconds.
const CLOSE_WAIT_US: u64 = 2_000_000;
/// The `tx-no-progress-deadline` window of the tests that set one, in microseconds: shorter than
/// the whole wait, so it is the bound that ends the put.
const NO_PROGRESS_US: u64 = 500_000;
/// How long a droppable put waits for room, in microseconds: shorter than a blocking one's.
const DROP_WAIT_US: u64 = 300_000;
/// The most puts made into the full link before one is refused: the stream takes the
/// first's frame or owes it, and a put after it asks for room it does not find.
const PUT_AT_MOST: usize = 4;
/// The puts made once the peer reads again.
const AFTER: usize = 3;
/// The key every put of these tests is on.
const KEY: &str = "demo/expiry";
/// The key of the droppable put a test makes inside the blocking put's wait, as a second stream's
/// thread puts while the first waits.
#[cfg(feature = "threads")]
const BESIDE_KEY: &str = "demo/beside";
/// The payload of that put.
#[cfg(feature = "threads")]
const BESIDE: &[u8] = b"beside the wait";

/// A blocking put on [`KEY`] with no subscriber of the session to reach.
fn blocking() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block)
}

/// pico's queue profile, as the package library opens its sessions, with
/// `tx-expiry-keeps-session` on, the whole wait [`CLOSE_WAIT_US`], a droppable message's
/// [`DROP_WAIT_US`] and the no-progress window `no_progress_us`. A lane holds one batch, as a link
/// of the arena does whatever its queue says, so [`PUT_AT_MOST`] puts fill a link with lanes of its
/// own (`link-pipeline`) too.
fn keeping(no_progress_us: Option<u64>) -> TxQueueConf {
    TxQueueConf {
        sizes: [1; wz_session_core::qos::Priority::NUM],
        wait_before_close_us: CLOSE_WAIT_US,
        wait_before_drop_us: DROP_WAIT_US,
        no_progress_us,
        expiry_keeps_session: true,
        ..TxQueueConf::pico_of_snapshot(
            &SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        )
    }
}

/// A droppable put with no subscriber of the session to reach.
fn droppable() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Drop)
}

/// A client publisher whose queue is `tx_queue`, dialling a stand-in that listens on TCP at
/// [`STAND_IN_AT`] and holds the router's catch-all subscriber.
fn publisher(sim: &Sim, tx_queue: TxQueueConf) -> EngineHold<IpEngine> {
    tx_queue
        .validate()
        .expect("CONTROL: the queue the tests open with is one a session takes");
    sim.open_ip(
        sim.config()
            .with(|config| CoopConfig { tx_queue, ..config })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xbe),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    )
}

/// A publisher declared on [`KEY`] by `publisher` whose put with no options of its own goes the
/// blocking plain way, as a pico program's declared publisher puts: its write filter is named by
/// the key's declaration, the way kept on the filter's row, and the session is stepped until
/// `peer`'s subscriber opened the filter. The hold of the key's declaration is the caller's.
fn declared_publisher(
    sim: &Sim,
    publisher: &EngineHold<IpEngine>,
    peer: &StandIn,
) -> (KeyHold, FilterId) {
    let hold = publisher
        .acquire_keyexpr(KEY)
        .expect("a session with ids left declares");
    let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
    let filter = publisher
        .declare_write_filter(
            FilterPlane::Subscribers,
            KEY,
            &wire,
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(KEY),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let params = blocking()
        .plain_put_params()
        .expect("a put with no options of its own is plain");
    publisher.keep_write_filter_plain(
        filter,
        Some((
            wz_session_core::publish_options::QosLevels::of_plain(&params),
            wire.declared(),
        )),
    );
    peer.send(Command::DeclareSubscriber(1, "demo/**"));
    sim.steps_until(
        publisher,
        0,
        "the peer's subscriber to open the filter",
        || !publisher.write_filter_active(filter),
    );
    (hold, filter)
}

/// How a test puts: by options, as `z_put` does, or through a declared publisher's write filter
/// with nothing of its own, as `z_publisher_put` does.
#[derive(Clone, Copy)]
enum Put {
    Options,
    Declared(FilterId),
}

impl Put {
    /// Put `payload` on `publisher` this way: whether it was answered as sent.
    fn put(self, publisher: &EngineHold<IpEngine>, payload: &[u8]) -> Result<(), FanoutError> {
        match self {
            Self::Options => publisher
                .publish_on_wire_all(KEY, &WireKey::literal(), payload, &blocking())
                .map(drop),
            Self::Declared(filter) => {
                // Riding as declared, and sent with those options where it is not plain here, as
                // pico's publisher's put is.
                match crate::tests::put_by_door(&**publisher, filter, payload, &blocking()).0 {
                    FilteredPut::Sent(sent) => sent.map(drop),
                    FilteredPut::Suppressed | FilteredPut::NotPlain => {
                        panic!("CONTROL: the peer's subscriber opened the filter")
                    }
                }
            }
        }
    }
}

/// What a stall past the deadline came to.
struct Stalled {
    /// The payloads of the puts answered as sent, in the order they were made.
    answered: Vec<Vec<u8>>,
    /// The refusal of the put that found no room, and the session's clock it took.
    refused: Option<(FanoutError, u64, Vec<u8>)>,
    /// Whether the session was closed once the put was refused.
    closed: bool,
    /// The payloads the peer's catch-all subscriber received, in order, once it read again.
    received: Vec<Vec<u8>>,
    /// What the droppable put made inside the first wait for room was answered, where one was.
    #[cfg(feature = "threads")]
    beside: Option<Result<(), FanoutError>>,
    /// Whether the peer received that put.
    #[cfg(feature = "threads")]
    beside_received: bool,
}

/// How a stall past the deadline is made.
#[derive(Clone, Copy)]
struct Stall {
    /// The `tx-no-progress-deadline` window, `None` for the policy off.
    no_progress_us: Option<u64>,
    /// Whether the blocking puts go through a declared publisher.
    declared: bool,
    /// Whether a droppable put is made inside the first blocking put's wait for room: a second
    /// thread's, which only a build of threads has.
    #[cfg(feature = "threads")]
    beside: bool,
}

/// A client publisher whose queue keeps its session past an expiry (`keeping(no_progress_us)`)
/// brings its session up with the stand-in, whose link then takes nothing more: blocking puts are
/// made, `declared` saying how, until one is refused, at most [`PUT_AT_MOST`], a droppable put
/// made inside the first wait for room where `beside` says so. The peer then reads again,
/// [`AFTER`] more puts are made, and the session is stepped until it rests.
fn stall_past_the_deadline(seed: u64, stall: Stall) -> Stalled {
    let Stall {
        no_progress_us,
        declared,
        #[cfg(feature = "threads")]
        beside,
    } = stall;
    let sim = Sim::new(seed);
    let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let publisher = publisher(&sim, keeping(no_progress_us));
    let (_key, put) = if declared {
        let (key, filter) = declared_publisher(&sim, &publisher, &peer);
        (Some(key), Put::Declared(filter))
    } else {
        (None, Put::Options)
    };
    sim.rest(&publisher);
    sim.withhold_room(STAND_IN_AT);
    #[cfg(feature = "threads")]
    let beside_answer: Rc<RefCell<Option<Result<(), FanoutError>>>> = Rc::default();
    #[cfg(feature = "threads")]
    if beside {
        let into = Rc::clone(&beside_answer);
        let beside_publisher = EngineHold::clone(&publisher);
        sim.beside_withheld_room(move || {
            let answer = beside_publisher
                .publish_on_wire_all(BESIDE_KEY, &WireKey::literal(), BESIDE, &droppable())
                .map(drop);
            *into.borrow_mut() = Some(answer);
        });
    }
    let clock = sim.clock();
    let mut answered = Vec::new();
    let mut refused = None;
    for n in 0..PUT_AT_MOST {
        let payload = format!("stalled {n}").into_bytes();
        let started = clock.now_us();
        match put.put(&publisher, &payload) {
            Ok(()) => answered.push(payload),
            Err(refusal) => {
                refused = Some((refusal, clock.now_us() - started, payload));
                break;
            }
        }
    }
    let closed = SessionDrive::is_closed(&*publisher);
    sim.give_room(STAND_IN_AT);
    for n in 0..AFTER {
        let payload = format!("after {n}").into_bytes();
        put.put(&publisher, &payload)
            .expect("CONTROL: a put on a link with room is sent");
        answered.push(payload);
    }
    sim.rest(&publisher);
    let received = peer.seen(|seen| {
        seen.samples
            .iter()
            .filter(|(key, _)| key == KEY)
            .map(|(_, payload)| payload.clone())
            .collect()
    });
    #[cfg(feature = "threads")]
    let beside = beside_answer.borrow_mut().take();
    #[cfg(feature = "threads")]
    let beside_received = peer.seen(|seen| {
        seen.samples
            .iter()
            .any(|(key, payload)| key == BESIDE_KEY && payload == BESIDE)
    });
    Stalled {
        answered,
        refused,
        closed,
        received,
        #[cfg(feature = "threads")]
        beside,
        #[cfg(feature = "threads")]
        beside_received,
    }
}

/// What every stall past the deadline holds: the put that found no room is refused, as the
/// transport not available, once the bound that ends it is spent, and where that bound is a
/// no-progress window, before the whole wait is; the session is kept; and the peer receives
/// exactly the puts answered as sent, in order, the frames the link owed when the put was refused
/// and the puts made after it alike.
fn assert_answers_are_deliveries(stalled: &Stalled, bound_us: u64) {
    let (refusal, took_us, payload) = stalled
        .refused
        .as_ref()
        .expect("a blocking put that found no room within its deadline was answered as sent");
    let took_us = *took_us;
    // A build whose one face's wait is its own answers the wait spent as no room.
    assert!(
        matches!(refusal, FanoutError::Expired | FanoutError::NoRoom),
        "{refusal:?} after {took_us} us"
    );
    assert!(
        took_us >= bound_us,
        "the refused put was refused after {took_us} us, before its {bound_us} us"
    );
    assert!(
        bound_us == CLOSE_WAIT_US || took_us < CLOSE_WAIT_US,
        "the put was refused after {took_us} us, its whole wait, not at its {bound_us} us window"
    );
    assert!(!stalled.closed, "the policy closed the session");
    assert!(
        !stalled.answered.is_empty(),
        "CONTROL: a put was answered as sent before the link filled"
    );
    assert!(
        !stalled.received.contains(payload),
        "the refused put reached the peer"
    );
    assert_eq!(
        stalled.received, stalled.answered,
        "the peer did not receive exactly the puts answered as sent"
    );
}

/// The stall each test makes: the policy's window `no_progress_us`, `declared` saying how the
/// blocking puts are made, and no put beside their wait.
const fn alone(no_progress_us: Option<u64>, declared: bool) -> Stall {
    Stall {
        no_progress_us,
        declared,
        #[cfg(feature = "threads")]
        beside: false,
    }
}

/// With the policy alone, a blocking put by options past `wait_before_close` is refused and the
/// session kept, and every put answered as sent arrives. Turned red by a refusal a publish reads
/// as a link that is down, which answers the dropped put as sent.
#[test]
fn a_blocking_put_past_its_deadline_is_refused_and_every_answered_put_arrives() {
    each_seed(|seed| {
        assert_answers_are_deliveries(
            &stall_past_the_deadline(seed, alone(None, false)),
            CLOSE_WAIT_US,
        );
    });
}

/// A peer that goes on speaking and reads nothing for three of its leases keeps its link: a frame
/// its stream took in part, and each put that waited out a wait shorter than the lease behind it,
/// ends no link, and once the peer reads again it hears every put answered as sent, whole and in
/// order, on the link it had. CONTROLS: the cut took part of a frame, and a put behind it was
/// refused. Turned red by a link that ends for the time its stream took nothing, which its lease
/// alone says of it (`wz_session_core::drive::judge_lease`), or by a rest let go
/// (`StreamFlow::write_owed`).
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_peer_that_speaks_and_reads_nothing_for_three_leases_keeps_its_link_and_hears_every_put() {
    use super::sim::speak_beside;
    const LEASE_MS: u64 = 2_000;
    const WAIT_US: u64 = 500_000;
    const STEP_MS: u32 = 100;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in_leasing(STAND_IN_AT, ROUTER_ZID, LEASE_MS, CatchAll::Held);
        let publisher = publisher(
            &sim,
            TxQueueConf {
                wait_before_close_us: WAIT_US,
                ..keeping(None)
            },
        );
        sim.rest(&publisher);
        sim.cut_the_next_write(STAND_IN_AT, 5);
        let put = |payload: &[u8]| {
            publisher.publish_on_wire_all(KEY, &WireKey::literal(), payload, &blocking())
        };
        // One step of the session, its peer heard in it: the link it had stands.
        let step = || {
            speak_beside(STAND_IN_AT);
            assert!(SessionDrive::step_once(&*publisher, STEP_MS).is_ok());
            assert_eq!(publisher.faces_up(), 1, "the link stands (seed {seed:#x})");
            sim.advance_ms(u64::from(STEP_MS));
        };
        let mut sent = Vec::new();
        let mut refused = 0;
        let clock = sim.clock();
        let from = clock.now_us();
        while clock.now_us() - from < 3 * LEASE_MS * 1_000 {
            let payload = format!("stalled {}", sent.len() + refused).into_bytes();
            match put(&payload) {
                Ok(_) => sent.push(payload),
                Err(_) => refused += 1,
            }
            step();
        }
        assert_eq!(sim.cut_writes().len(), 1, "CONTROL: a part went first");
        assert!(
            !sent.is_empty() && refused > 0,
            "CONTROL: {refused} refused"
        );
        sim.give_room(STAND_IN_AT);
        let from = clock.now_us();
        while clock.now_us() - from < LEASE_MS * 1_000 {
            step();
        }
        put(b"after").expect("a blocking put on a link with room is sent");
        sent.push(b"after".to_vec());
        sim.rest(&publisher);
        let heard = peer.seen(|seen| {
            seen.samples
                .iter()
                .map(|(_, value)| value.clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(heard, sent, "every put answered as sent (seed {seed:#x})");
        assert!(!peer.ended() && !SessionDrive::is_closed(&*publisher));
    });
}

/// A session that bounds how long its peer may take nothing ends the link of one that goes on
/// speaking and takes nothing for that long, no sooner and at most as long again after it, though
/// the peer's lease is shorter and never ran out; a peer that takes some within each bound keeps its
/// link however long its reader is slow. Turned red by a bound no look of the link's deadlines reads
/// (`wz_session_core::transport_timers`), or by one whose time a byte taken does not start again
/// (`StreamFlow::takes_nothing_ms`).
#[cfg(all(feature = "push", feature = "listen", feature = "reader-never-waits"))]
#[test]
fn a_peer_that_speaks_and_takes_nothing_past_the_stated_bound_loses_its_link() {
    use super::sim::speak_beside;
    const LEASE_MS: u64 = 2_000;
    const BOUND_MS: u64 = 3_000;
    const STEP_MS: u32 = 100;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _peer = sim.tcp_stand_in_leasing(STAND_IN_AT, ROUTER_ZID, LEASE_MS, CatchAll::Held);
        let publisher = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    tx_queue: keeping(None),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xbe),
                    ..asks
                })
                .under(super::entity_tables::lowered(|limits| {
                    limits.select_link_tx_no_progress_ms(BOUND_MS as usize)
                }))
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        sim.rest(&publisher);
        let put = |payload: &[u8]| {
            publisher
                .publish_on_wire_all(KEY, &WireKey::literal(), payload, &blocking())
                .expect("a put its stream took a part of is sent")
        };
        // One step of the session, its peer heard in it: whether its link stands.
        let step = || {
            speak_beside(STAND_IN_AT);
            let _ = SessionDrive::step_once(&*publisher, STEP_MS);
            let stands = publisher.faces_up() == 1;
            sim.advance_ms(u64::from(STEP_MS));
            stands
        };
        let clock = sim.clock();
        let since_ms = |from: u64| (clock.now_us() - from) / 1_000;
        for round in 0..4 {
            sim.cut_the_next_write(STAND_IN_AT, 5);
            put(b"slow");
            let from = clock.now_us();
            while since_ms(from) < BOUND_MS - 1_000 {
                assert!(step(), "round {round} (seed {seed:#x})");
            }
            sim.give_room(STAND_IN_AT);
            // A step that finds input reads it before it writes, and its peer speaks beside each: the rest
            // of the cut frame leaves in a later one. The next put is made on a link that owes nothing, as
            // one made while the link still owes that rest has no room and its own wait is spent.
            let mut steps = 0;
            while steps == 0 || publisher.owes_write() {
                assert!(step(), "round {round} (seed {seed:#x})");
                steps += 1;
                assert!(steps < 10, "the rest left with the room (seed {seed:#x})");
            }
        }
        assert_eq!(sim.cut_writes().len(), 4, "CONTROL: a part went each time");
        sim.cut_the_next_write(STAND_IN_AT, 5);
        put(b"never");
        let from = clock.now_us();
        while step() {
            assert!(
                since_ms(from) <= 2 * BOUND_MS + u64::from(STEP_MS),
                "the link still stands (seed {seed:#x})"
            );
        }
        assert!(
            since_ms(from) >= BOUND_MS,
            "ended {} ms after its last byte (seed {seed:#x})",
            since_ms(from)
        );
    });
}

/// A blocking put lost as its wait for room ends is told once on the link target, with what becomes
/// of its session: closed, with no Close written to the peer, which reads again before the session
/// takes the close, as upstream deletes the transport and queues no frame
/// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `tl.pipeline.mark_disabled();`), or kept
/// under `tx-expiry-keeps-session`. CONTROL: nothing is told before the puts. Turned red by an
/// expiry that settles in silence (`SessionLinkActions::settle_blocking_expiry`), or by a Close
/// sent behind it.
#[test]
fn a_blocking_put_lost_for_want_of_room_is_told_on_the_link_target() {
    use super::warnings;
    warnings::keep();
    each_seed(|seed| {
        for (keeps, ends) in [(false, "the session closes"), (true, "the session is kept")] {
            // The end of the links of a world before this one is told of too.
            warnings::take_of_links();
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let publisher = publisher(
                &sim,
                TxQueueConf {
                    expiry_keeps_session: keeps,
                    ..keeping(None)
                },
            );
            sim.rest(&publisher);
            assert_eq!(
                warnings::take_of_links(),
                [""; 0],
                "CONTROL (keeps: {keeps})"
            );
            sim.withhold_room(STAND_IN_AT);
            let mut told = Vec::new();
            for _ in 0..PUT_AT_MOST {
                let _ = publisher.publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    b"stalled",
                    &blocking(),
                );
                told = warnings::take_of_links();
                if !told.is_empty() {
                    break;
                }
            }
            assert!(
                matches!(told.as_slice(), [text] if text.ends_with(ends)),
                "one warning that says {ends:?}: {told:?}"
            );
            if keeps {
                assert!(!SessionDrive::is_closed(&*publisher), "the session is kept");
                continue;
            }
            // Room is back before the close is taken, so a Close sent behind it would be read.
            sim.give_room(STAND_IN_AT);
            sim.steps_until_closed(&publisher, "the expiry to close the session");
            sim.turns_to_rest();
            assert!(!peer.read_a_close(), "the peer read a Close");
        }
    });
}

/// Droppable puts on a link that takes nothing more: the one whose wait for room is spent is
/// dropped, the session kept. pico's queue tells its caller, so every put answered as sent is
/// received; zenoh's answers it as sent, as zenoh answers a congestion drop, and what the program
/// sees of it is the drop counted (`transport-stats`), as under pico's. Turned red by a drop for
/// want of room answered as sent under pico's queue, or told under zenoh's, or counted by neither.
#[test]
fn a_droppable_put_with_no_room_is_told_by_picos_queue_and_counted_by_every_one() {
    each_seed(|seed| {
        for held_drop in [keeping(None).held_drop, HeldDrop::WaitForRoom] {
            let tells = held_drop.tells();
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let publisher = publisher(
                &sim,
                TxQueueConf {
                    held_drop,
                    ..keeping(None)
                },
            );
            sim.rest(&publisher);
            let put = |payload: &[u8]| {
                publisher
                    .publish_on_wire_all(KEY, &WireKey::literal(), payload, &droppable())
                    .map(|_| ())
            };
            #[cfg(feature = "transport-stats")]
            let before = publisher.transport_stats().tx.n_dropped;
            sim.withhold_room(STAND_IN_AT);
            let clock = sim.clock();
            let mut taken = Vec::new();
            let mut dropped = None;
            for n in 0..PUT_AT_MOST {
                let payload = format!("stalled {n}").into_bytes();
                let started = clock.now_us();
                let answer = put(&payload);
                if clock.now_us() - started >= DROP_WAIT_US {
                    dropped = Some(answer);
                    break;
                }
                answer.expect("a put its link took at once is answered as sent");
                taken.push(payload);
            }
            let told = if tells {
                Err(FanoutError::HeldConduit)
            } else {
                Ok(())
            };
            assert_eq!(dropped, Some(told), "the put its wait ran out on: {tells}");
            #[cfg(feature = "transport-stats")]
            assert_eq!(
                publisher.transport_stats().tx.n_dropped - before,
                1,
                "one drop, counted: {tells}"
            );
            assert!(!SessionDrive::is_closed(&*publisher), "a drop closes none");
            sim.give_room(STAND_IN_AT);
            put(b"after").expect("CONTROL: a put on a link with room is sent");
            taken.push(b"after".to_vec());
            sim.rest(&publisher);
            let received: Vec<Vec<u8>> = peer.seen(|seen| {
                seen.samples
                    .iter()
                    .filter(|(key, _)| key == KEY)
                    .map(|(_, payload)| payload.clone())
                    .collect()
            });
            assert_eq!(received, taken, "all but the drop: {tells}");
        }
    });
}

/// A put that may be dropped and that its link has no room for keeps its caller as long as the lease
/// leaves the link's KeepAlive, where the session's queue gives it the wait of one that may not be:
/// under a lease shorter than that wait, at the session's default times, and under a wait shorter
/// than what the lease leaves. One that may not be dropped is given up at the same time, or, where it
/// waits for as long as its peer reads (`Session::progress_left_us`), at its wait whole, which no
/// lease bounds: the links are kept meanwhile (`Session::keep_in_wait`). The session is kept. Turned red by a droppable put's wait that reads
/// its queue's wait and not the lease, which keeps the link of a one-thread session silent past a
/// lease of a second.
#[test]
fn a_droppable_put_keeps_its_caller_no_longer_than_a_blocking_one() {
    use wz_session_core::caps::PICO_LEASE_MS;
    use wz_session_core::session_init_params::{KeepAliveConf, WAIT_BEFORE_CLOSE_US};
    /// The most the clock's looks beside the wait add to it, in microseconds.
    const LOOKS_US: u64 = 10_000;
    for (lease_ms, wait_us) in [
        (1_000, WAIT_BEFORE_CLOSE_US),
        (PICO_LEASE_MS as u64, WAIT_BEFORE_CLOSE_US),
        (PICO_LEASE_MS as u64, 1_000_000),
    ] {
        let queue = TxQueueConf {
            wait_before_close_us: wait_us,
            wait_before_drop_us: wait_us,
            ..keeping(None)
        };
        each_seed(|seed| {
            for (options, drops) in [(blocking(), false), (droppable(), true)] {
                let sim = Sim::new(seed);
                let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let config = sim
                    .config()
                    .with(|config| CoopConfig {
                        lease_ms,
                        tx_queue: queue,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xbe),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]);
                let pace = crate::engine::resolve_policy(&config).keep_alive_pace();
                let left_us = KeepAliveConf::default().lease_left_us(lease_ms, pace);
                let publisher = sim.open_ip(config);
                sim.rest(&publisher);
                sim.withhold_room(STAND_IN_AT);
                // Nor does it end the link over a session it hears nothing of.
                peer.freeze();
                let (refusal, waited_us, _) = refused_put_of(&sim, &publisher, &options);
                let told = match refusal {
                    FanoutError::HeldConduit => drops,
                    FanoutError::Expired | FanoutError::NoRoom => !drops,
                    _ => false,
                };
                assert!(told, "a lease of {lease_ms} ms: {refusal:?}");
                let waits_us = if cfg!(wz_peer_progress) && !drops {
                    wait_us
                } else {
                    left_us.min(wait_us)
                };
                assert!(
                    (waits_us..=waits_us + LOOKS_US).contains(&waited_us),
                    "{refusal:?} under a lease of {lease_ms} ms: kept its caller {waited_us} us and \
                     not {waits_us} (seed {seed:#x})"
                );
                assert!(!SessionDrive::is_closed(&*publisher), "a put closes none");
            }
        });
    }
}

/// The same with `tx-no-progress-deadline` beside it, whose window ends the put first: refused
/// once the window is spent and before the whole wait is. Turned red by a blocking put's wait that
/// reads the whole wait alone and not the window.
#[test]
fn a_blocking_put_past_its_no_progress_window_is_refused_and_every_answered_put_arrives() {
    each_seed(|seed| {
        assert_answers_are_deliveries(
            &stall_past_the_deadline(seed, alone(Some(NO_PROGRESS_US), false)),
            NO_PROGRESS_US,
        );
    });
}

/// The same for a declared publisher's put with nothing of its own, the way a pico program's
/// `z_publisher_put` puts, under the window and without it.
#[test]
fn a_declared_publishers_blocking_put_past_its_deadline_is_refused() {
    each_seed(|seed| {
        assert_answers_are_deliveries(
            &stall_past_the_deadline(seed, alone(None, true)),
            CLOSE_WAIT_US,
        );
        assert_answers_are_deliveries(
            &stall_past_the_deadline(seed, alone(Some(NO_PROGRESS_US), true)),
            NO_PROGRESS_US,
        );
    });
}

/// A chain whose link has no room for a fragment past its first goes on from that fragment once
/// the peer reads again within the message's wait, whichever its congestion control: the peer
/// rejoins it once, the put is answered as sent and the session stays open. CONTROL: the put
/// waited for that room. Turned red by a chain cut at its link's first want of room
/// (`PushDeadline::keeps_chain`), or begun again by the ask after the wait.
#[test]
fn a_chain_goes_on_once_its_links_room_is_back_within_its_wait() {
    // Past a batch, so it leaves as a chain, and past the lane of two batches the link holds.
    static CHAIN: [u8; 3_500] = [b'c'; 3_500];
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let lanes = TxQueueConf {
                sizes: [2; wz_session_core::qos::Priority::NUM],
                ..keeping(None)
            };
            let publisher = publisher(&sim, lanes);
            sim.rest(&publisher);
            sim.withhold_room(STAND_IN_AT);
            let waited = std::rc::Rc::new(core::cell::Cell::new(false));
            let into = std::rc::Rc::clone(&waited);
            sim.beside_withheld_room(move || {
                into.set(true);
                super::sim::room_again(STAND_IN_AT);
            });
            let options = blocking().with_congestion_control(congestion);
            let sent = publisher
                .publish_on_wire_all(KEY, &WireKey::literal(), &CHAIN, &options)
                .map(drop);
            sim.give_room(STAND_IN_AT);
            sim.rest(&publisher);
            let heard = peer.seen(|seen| {
                seen.samples
                    .iter()
                    .filter(|(_, payload)| payload.as_slice() == CHAIN.as_slice())
                    .count()
            });
            assert!(waited.get(), "CONTROL: the put waited for its link's room");
            assert_eq!(
                (sent, heard, SessionDrive::is_closed(&*publisher)),
                (Ok(()), 1, false),
                "{congestion:?}: sent, rejoined once, the session open"
            );
        }
    });
}

/// A droppable put made inside a blocking put's wait for room, as a second stream's thread puts
/// while the first waits, leaves every blocking put answered as sent delivered, under the window
/// and without it, and is itself delivered exactly when it is answered as sent. Turned red by a
/// droppable send that takes or gives back the room or the slot the waiting put's link lent, so
/// that a frame answered as sent never leaves. A build of one thread has no second thread to put
/// while a put waits: every call runs on the thread that steps the session, which is inside the
/// put, so the interleaving is not one it can reach.
#[cfg(feature = "threads")]
#[test]
fn a_droppable_put_beside_the_wait_loses_no_answered_blocking_put() {
    each_seed(|seed| {
        for (no_progress_us, bound_us) in [
            (None, CLOSE_WAIT_US),
            (Some(NO_PROGRESS_US), NO_PROGRESS_US),
        ] {
            for declared in [false, true] {
                let stalled = stall_past_the_deadline(
                    seed,
                    Stall {
                        no_progress_us,
                        declared,
                        beside: true,
                    },
                );
                assert_answers_are_deliveries(&stalled, bound_us);
                let answer = stalled
                    .beside
                    .expect("CONTROL: the droppable put ran inside the blocking put's wait");
                assert_eq!(
                    answer.is_ok(),
                    stalled.beside_received,
                    "the droppable put was answered {answer:?} and received: {}",
                    stalled.beside_received
                );
            }
        }
    });
}

/// Where the second face's peer accepts, beside the first stand-in's address.
#[cfg(feature = "listen")]
const SECOND_AT: std::net::SocketAddr = std::net::SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
    7447,
);

/// A blocking put that leaves as a chain of fragments longer than a lane of two batches, on each
/// face.
#[cfg(feature = "listen")]
static CHAIN: [u8; 8_000] = [b'c'; 8_000];

/// How far into the put's wait the second face's peer reads one write: within the window.
#[cfg(feature = "listen")]
const SECOND_READS_AT_US: u64 = 300_000;

/// A publisher with two faces, each a stream whose peer reads nothing, makes a blocking put that
/// leaves as a chain on each, under a no-progress window. The first face's link took one write
/// more before the put, so its chain is kept further than the second's; inside the window the
/// second face's peer reads one write, and only the second face's chain goes on. The put is
/// refused a whole window after that and not before, and before its whole wait is spent, the
/// session kept. CONTROL: the second face's peer read its write within the put's wait. Turned red
/// by a wait that reads the window off the furthest chain alone, by a call site that does not
/// tell the wait what its face's link made of the send (`SendWait::answered`), or, in a build of
/// one thread, whose wait is the window whole, by a wait for room on the first face's link alone,
/// each of which ends the put at the window counted from its first wait.
#[cfg(feature = "listen")]
#[test]
fn a_blocking_chain_whose_second_face_alone_goes_on_is_refused_a_window_after_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let _second = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
        let publisher = publisher(
            &sim,
            TxQueueConf {
                sizes: [2; wz_session_core::qos::Priority::NUM],
                batching: false,
                ..keeping(Some(NO_PROGRESS_US))
            },
        );
        publisher
            .attach_face(&format!("tcp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.steps_until(&publisher, 0, "both faces to be up", || {
            publisher.faces_up() == 2
        });
        sim.rest(&publisher);
        sim.withhold_room(STAND_IN_AT);
        sim.withhold_room(SECOND_AT);
        super::sim::room_for_one_write(STAND_IN_AT);
        let clock = sim.clock();
        let started = clock.now_us();
        let read_us = SECOND_READS_AT_US;
        sim.room_for_one_write_at(SECOND_AT, started + read_us);
        let answer = publisher
            .publish_on_wire_all(KEY, &WireKey::literal(), &CHAIN, &blocking())
            .map(drop);
        let took_us = clock.now_us() - started;
        assert_eq!(
            sim.rooms_on_the_clock(),
            0,
            "CONTROL: the second face's peer read a write within the put's wait"
        );
        assert_eq!(answer, Err(FanoutError::Expired), "took {took_us} us");
        assert!(
            took_us >= read_us + NO_PROGRESS_US,
            "the put was refused after {took_us} us, less than a window after the second face \
             went on at {read_us} us"
        );
        assert!(
            took_us < CLOSE_WAIT_US,
            "the put was refused after {took_us} us, its whole wait"
        );
        assert!(
            !SessionDrive::is_closed(&*publisher),
            "the policy closed the session"
        );
    });
}

/// A get asked on two faces, the first a stream whose peer reads nothing more, returns as the wait for
/// that face's room is over and no later, the second face's peer asked: a query's and a
/// snapshot's. CONTROL: a get waited, and those before it took no time. Turned red by a call that
/// waits on past the end of its wait for room.
#[cfg(all(feature = "listen", feature = "query"))]
#[test]
fn a_get_one_face_has_no_room_for_returns_as_its_wait_ends() {
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};

    let ask = |publisher: &IpEngine, tokens: bool| {
        let opts = super::get::remote_get();
        let of = if tokens {
            GetOf::tokens(0)
        } else {
            GetOf::Query(opts.ask())
        };
        publisher.issue_get(
            &GetOrder::plain(KEY, &WireKey::literal(), of),
            None,
            ReplyCallback::shared(|_: &wz_session_core::reply_sink::ReplyRef<'_>| {}),
        )
    };
    for tokens in [false, cfg!(feature = "liveliness-get")] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _stalled = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let _reading = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
            let asker = publisher(&sim, keeping(None));
            asker
                .attach_face(&format!("tcp/{SECOND_AT}"))
                .expect("the second stand-in is dialled");
            sim.steps_until(&asker, 0, "both faces to be up", || asker.faces_up() == 2);
            sim.rest(&asker);
            sim.withhold_room(STAND_IN_AT);
            let clock = sim.clock();
            let mut waited = false;
            for n in 0..PUT_AT_MOST {
                let _before = sim.take_waits();
                let started = clock.now_us();
                let answer = ask(&asker, tokens);
                let took_us = clock.now_us() - started;
                let waits = sim.take_waits();
                if took_us != 0 {
                    assert_eq!(answer, Ok(1), "the second face's peer is asked");
                    assert_eq!(
                        took_us, CLOSE_WAIT_US,
                        "get {n}, tokens {tokens}: {waits:?}"
                    );
                    waited = true;
                    break;
                }
            }
            assert!(waited, "CONTROL: a get waited for the first face");
        });
    }
}

/// A publisher with two faces, the first a stream whose peer reads nothing more, makes blocking
/// puts until one has waited its whole wait on the first face: that one is told as taken in part
/// and each before it is answered as sent, the second face's link having taken every one, and each
/// reaches the session's own subscriber where the build carries that delivery. zenoh-pico writes a
/// put to each peer of its transport and answers it by none of their writes, which hides from the
/// caller a peer that never reads a put it may not lose
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_flush_buffer(_z_transport_common_t *ztc, _z_transport_peer_unicast_slist_t *peers) {`),
/// then hands its own subscribers what it sent
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (ret == _Z_RES_OK && _z_locality_allows_local(allowed_destination)) {`): its put fails only
/// where it wrote the message to no peer. CONTROL: a put waited the whole wait, and the first
/// face's peer, reading again, was sent fewer puts than the second's. Turned red by a link's
/// expiry another link's taking hides (`SendWait::answer`).
#[cfg(feature = "listen")]
#[test]
fn a_blocking_put_one_face_took_is_told_that_another_faces_wait_was_spent() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use wz_capi_port::SubscriberSink;
    use wz_session_core::sample::SampleKind;
    use wz_session_core::sink::SampleRef;

    let writes = [
        (SampleKind::Put, 0),
        (SampleKind::Del, 0),
        // Past a batch, so each leaves as a chain of fragments.
        (SampleKind::Put, 3_500),
    ];
    let each = |of: &dyn Fn(u64, SampleKind, usize)| {
        each_seed(|seed| {
            writes
                .iter()
                .for_each(|&(kind, longer)| of(seed, kind, longer))
        });
    };
    each(&|seed, kind, longer| {
        let sim = Sim::new(seed);
        let stalled = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let reading = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
        let config = sim
            .config()
            .with(|config| CoopConfig {
                tx_queue: keeping(None),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xbe),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]);
        #[cfg(feature = "local-subscriber")]
        let publisher = {
            let policy = super::delivering_locally(&config);
            sim.open_ip_under(config, policy)
        };
        #[cfg(not(feature = "local-subscriber"))]
        let publisher = sim.open_ip(config);
        let own = Arc::new(AtomicUsize::new(0));
        let heard = Arc::clone(&own);
        publisher
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        heard.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares its own subscriber");
        publisher
            .attach_face(&format!("tcp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.steps_until(&publisher, 0, "both faces to be up", || {
            publisher.faces_up() == 2
        });
        sim.rest(&publisher);
        sim.withhold_room(STAND_IN_AT);
        let clock = sim.clock();
        let mut sent = Vec::new();
        let mut waited = false;
        while !waited && sent.len() < PUT_AT_MOST {
            let mut payload = format!("one face {}", sent.len()).into_bytes();
            payload.resize(payload.len() + longer, b'c');
            if kind == SampleKind::Del {
                payload.clear();
            }
            let started = clock.now_us();
            let answer = publisher
                .publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    &payload,
                    &PublishOptions::put()
                        .with_kind(kind)
                        .with_congestion_control(CongestionControl::Block),
                )
                .map(drop);
            waited = clock.now_us() - started >= CLOSE_WAIT_US;
            let expected = if waited {
                Err(FanoutError::TookInPart)
            } else {
                Ok(())
            };
            assert_eq!(
                answer,
                expected,
                "{kind:?} {} of {longer} more, waited: {waited}",
                sent.len()
            );
            sent.push(payload);
        }
        assert!(
            waited,
            "CONTROL: a put waited its whole wait on the first face"
        );
        #[cfg(feature = "link-facts")]
        assert_eq!(
            SessionApi::session_link_counts(&*publisher).messages_lost_this_life,
            1,
            "lost on the first face's link alone"
        );
        sim.give_room(STAND_IN_AT);
        sim.rest(&publisher);
        assert_eq!(
            received_by(&reading),
            sent,
            "the face whose link had room was sent every put"
        );
        assert!(
            received_by(&stalled).len() < sent.len(),
            "CONTROL: the first face's link was sent fewer"
        );
        #[cfg(feature = "local-subscriber")]
        assert_eq!(
            own.load(Ordering::SeqCst),
            sent.len(),
            "each put a link took reached the session's own subscriber"
        );
        #[cfg(not(feature = "local-subscriber"))]
        let _ = own;
        assert!(
            !SessionDrive::is_closed(&*publisher),
            "the policy closed the session"
        );
    });
}

/// A blocking put of many fragments waits for as long as its peer reads what its stack holds, however
/// far apart the stack has room and however long the put waits in all: its stack has room again at
/// 1.3 s, and each piece leaves. The CONTROL is the put, longer than twice the longest rest of a peer
/// that a put waits for. Turned red by a wait bounded in all by `wait_before_close` or by the lease,
/// and not by the rest of the peer (`Session::progress_left_us`).
#[cfg(all(feature = "listen", wz_owes_answers, wz_peer_progress))]
#[test]
fn a_blocking_put_waits_for_as_long_as_its_peer_reads() {
    const LONG: usize = 300_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let publisher = publisher(&sim, keeping(None));
        sim.rest(&publisher);
        sim.fill_stack_in_lumps_of(STAND_IN_AT, Some(15));
        let clock = sim.clock();
        let started = clock.now_us();
        let answer = Put::Options.put(&publisher, &vec![b'c'; LONG]);
        let took_us = clock.now_us() - started;
        assert_eq!(answer, Ok(()), "after {took_us} us, seed {seed:#x}");
        assert!(took_us > 2 * CLOSE_WAIT_US, "CONTROL: {took_us} us");
        assert_eq!(publisher.faces_up(), 1, "the link stands");
    });
}

/// A session of [`keeping`]'s queue with a link to a peer at each of [`STAND_IN_AT`] and
/// [`SECOND_AT`], of which the first reads nothing from now on: the world, the two peers and the
/// session. No stack of the world tells what its peer acknowledged where `uncounted`.
#[cfg(all(feature = "listen", wz_peer_progress))]
fn one_stopped_of_two(
    seed: u64,
    uncounted: bool,
    lease_ms: u64,
) -> (Sim, [StandIn; 2], EngineHold<IpEngine>) {
    let sim = Sim::new(seed);
    if uncounted {
        sim.count_nothing_of_peers();
    }
    sim.record_writes_from(super::sim::SESSION_HOST);
    let peers = [(STAND_IN_AT, ROUTER_ZID), (SECOND_AT, 0xc8)]
        .map(|(at, zid)| sim.tcp_stand_in(at, zid, CatchAll::Held));
    let publisher = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                tx_queue: keeping(None),
                lease_ms,
                whatami: wz_session_core::WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xbe),
                dial_set: crate::DialSet::Every,
                ..asks
            })
            .dial([STAND_IN_AT, SECOND_AT].map(|at| format!("tcp/{at}"))),
    );
    sim.steps_until(&publisher, 0, "both faces to be up", || {
        publisher.faces_up() == 2
    });
    sim.rest(&publisher);
    sim.withhold_room(STAND_IN_AT);
    peers[0].freeze();
    (sim, peers, publisher)
}

/// A peer that reads nothing costs the program one wait however many blocking puts it makes: ten of
/// them to it and to a peer that reads take `wait_before_close` in all, each past it told as taken in
/// part at once, and the other peer is sent every one. Once the stopped peer read, a put waits for it
/// as the first did. Both hold where the stack counts nothing of its peer. The CONTROL is the wait
/// made, whole. Turned red by a rest that each put counts anew, or that outlives what the peer reads
/// (`Session::progress_left_us`), or by a stack that counts nothing read as a peer that takes nothing
/// (`SessionLinkActions::frames_numbered`).
#[cfg(all(feature = "listen", wz_peer_progress))]
#[test]
fn a_stopped_peer_costs_ten_blocking_puts_one_wait() {
    const PIECES: usize = 10;
    each_seed(|seed| {
        for uncounted in [false, true] {
            let (sim, [stopped, reading], publisher) = one_stopped_of_two(seed, uncounted, 60_000);
            let clock = sim.clock();
            let mut sent = Vec::new();
            for round in 0..2 {
                let started = clock.now_us();
                let mut in_part = 0;
                for piece in 0..PIECES {
                    let payload = format!("piece {round} {piece}").into_bytes();
                    match Put::Options.put(&publisher, &payload) {
                        Ok(()) => assert_eq!(in_part, 0, "{piece}, {uncounted}, {seed:#x}"),
                        Err(refusal) => {
                            assert_eq!(refusal, FanoutError::TookInPart, "{uncounted}");
                            in_part += 1;
                        }
                    }
                    sent.push(payload);
                }
                let took_us = clock.now_us() - started;
                assert!(
                    (CLOSE_WAIT_US..CLOSE_WAIT_US + 10_000).contains(&took_us),
                    "round {round}: {took_us} us, {uncounted}, {seed:#x}"
                );
                assert!(
                    in_part > 1,
                    "CONTROL: {in_part} puts of the round came past it"
                );
                sim.give_room(STAND_IN_AT);
                stopped.thaw();
                sim.rest(&publisher);
                assert_eq!(publisher.faces_up(), 2, "both links stand");
                let last = format!("read {round}").into_bytes();
                assert_eq!(Put::Options.put(&publisher, &last), Ok(()));
                sent.push(last);
                sim.rest(&publisher);
                sim.withhold_room(STAND_IN_AT);
                stopped.freeze();
            }
            assert_eq!(received_by(&reading), sent, "{uncounted}, {seed:#x}");
        }
    });
}

/// While a blocking put waits for a peer that reads nothing, longer than the lease of the session,
/// the session goes on saying to its other peers that it lives, once an interval and none later by more
/// than a look of the wait: no lease bounds the wait. The CONTROL is the put, refused past the lease.
/// Turned red by a wait that sends no KeepAlive, or sends one late (`Session::keep_in_wait`).
#[cfg(all(feature = "listen", wz_peer_progress))]
#[test]
fn a_blocking_put_that_waits_keeps_the_other_links_alive() {
    const LEASE_MS: u64 = 500;
    each_seed(|seed| {
        let (sim, [_stopped, reading], publisher) = one_stopped_of_two(seed, false, LEASE_MS);
        let clock = sim.clock();
        // The puts that fill the first link wait for nothing.
        let (started, took_us) = loop {
            let started = clock.now_us();
            if Put::Options.put(&publisher, b"stalled").is_err() {
                break (started, clock.now_us() - started);
            }
        };
        assert!(took_us > 2_000 * LEASE_MS, "CONTROL: {took_us} us");
        assert!(reading.established(), "seed {seed:#x}");
        sim.keeps_alive(1, started, LEASE_MS, 0);
    });
}

/// How long the first link's statement has a blocking put wait for its room, in milliseconds:
/// shorter than the session's whole wait.
#[cfg(feature = "link-times")]
const SHORT_WAIT_MS: u64 = 150;

/// How long a link's statement has one wait past the session's whole wait, in milliseconds: within
/// what the lease a stand-in announces leaves the link's KeepAlive, which bounds a wait made in the
/// send itself (`SessionLinkActions::lease_left_us`).
#[cfg(feature = "link-times")]
const LONG_WAIT_MS: u64 = 3_000;

/// A publisher whose queue is [`keeping`]'s with no window, dialling every one of `links`, each a
/// stand-in's address and how long its statement says a blocking put waits for its room, in
/// milliseconds, `None` for one that states nothing: one link in a build without `listen`, whose
/// session dials no second. Its lease is longer than every wait.
#[cfg(feature = "link-times")]
fn publisher_stating(
    sim: &Sim,
    links: &[(std::net::SocketAddr, Option<u64>)],
) -> EngineHold<IpEngine> {
    let stated: Vec<_> = (links.iter())
        .map(|(at, send_ms)| (*at, send_ms.map(waiting)))
        .collect();
    publisher_of(sim, 60_000, &stated)
}

/// The statement of a link on which a blocking put waits `send_ms` for its room.
#[cfg(feature = "link-times")]
fn waiting(send_ms: u64) -> LinkSettings {
    LinkSettings::default().with_send_ms(Some(send_ms))
}

/// The statement of a link that advertises the lease `lease_ms`.
#[cfg(feature = "link-settings")]
fn leased(lease_ms: u64) -> LinkSettings {
    LinkSettings::default().with_lease_ms(Some(lease_ms))
}

/// A publisher whose queue is [`keeping`]'s with no window and whose lease is `lease_ms`, dialling
/// every one of `links`, each a stand-in's address and its statement, `None` for one that states
/// nothing: a client of its one link, whose droppable put is told of its drop, and a peer of several.
#[cfg(feature = "link-settings")]
fn publisher_of(
    sim: &Sim,
    lease_ms: u64,
    links: &[(std::net::SocketAddr, Option<LinkSettings>)],
) -> EngineHold<IpEngine> {
    let mut statements = wz_session_core::link_settings::LinkStatements::new();
    for (at, stated) in links {
        if let Some(stated) = stated {
            statements
                .state(&format!("tcp/{at}"), *stated)
                .expect("a time of at least a millisecond");
        }
    }
    sim.open_ip_stating(
        sim.config()
            .with(|config| CoopConfig {
                tx_queue: keeping(None),
                lease_ms,
                whatami: if links.len() == 1 {
                    wz_session_core::WhatAmI::Client
                } else {
                    wz_session_core::WhatAmI::Peer
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xbe),
                #[cfg(feature = "listen")]
                dial_set: crate::DialSet::Every,
                ..asks
            })
            .dial(links.iter().map(|(at, _)| format!("tcp/{at}"))),
        statements,
    )
}

/// Blocking puts by `publisher`, whose links take nothing more, until one is refused, at most
/// [`PUT_AT_MOST`]: the refusal, how long that put took on the world's clock, and its payload.
#[cfg(feature = "link-times")]
fn refused_put(sim: &Sim, publisher: &EngineHold<IpEngine>) -> (FanoutError, u64, Vec<u8>) {
    refused_put_of(sim, publisher, &blocking())
}

/// Puts by `publisher` with `options` until one is refused, as [`refused_put`] makes blocking ones.
fn refused_put_of(
    sim: &Sim,
    publisher: &EngineHold<IpEngine>,
    options: &PublishOptions<'static>,
) -> (FanoutError, u64, Vec<u8>) {
    let clock = sim.clock();
    for n in 0..PUT_AT_MOST {
        let payload = format!("stalled {n}").into_bytes();
        let started = clock.now_us();
        let sent = publisher.publish_on_wire_all(KEY, &WireKey::literal(), &payload, options);
        if let Err(refusal) = sent {
            return (refusal, clock.now_us() - started, payload);
        }
    }
    panic!("every put was answered as sent on a link that takes nothing");
}

/// A link whose statement names its wait for room is waited on for that and not for the
/// session's whole wait, whether it is the shorter or the longer of the two, and its put is
/// refused as any past its deadline, the session kept. CONTROL: a link that states none is waited
/// on for the session's. Turned red by a wait that reads the session's queue alone.
#[cfg(feature = "link-times")]
#[test]
fn a_links_own_wait_for_room_ends_its_blocking_put() {
    each_seed(|seed| {
        for (stated, least_us, most_us) in [
            (Some(SHORT_WAIT_MS), SHORT_WAIT_MS * 1_000, CLOSE_WAIT_US),
            (Some(LONG_WAIT_MS), LONG_WAIT_MS * 1_000, u64::MAX),
            (None, CLOSE_WAIT_US, LONG_WAIT_MS * 1_000),
        ] {
            let sim = Sim::new(seed);
            let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let publisher = publisher_stating(&sim, &[(STAND_IN_AT, stated)]);
            sim.rest(&publisher);
            sim.withhold_room(STAND_IN_AT);
            let (refusal, took_us, _) = refused_put(&sim, &publisher);
            assert_eq!(refusal, FanoutError::Expired, "{stated:?}");
            assert!(
                (least_us..most_us).contains(&took_us),
                "a link stated {stated:?} refused its put after {took_us} us"
            );
            assert!(
                !SessionDrive::is_closed(&*publisher),
                "the policy closed the session"
            );
        }
    });
}

/// The wait a link's statement names bounds its droppable put's: a link that states a shorter one
/// than the queue's `wait_before_drop` has its put dropped and told by then, and one that states a
/// longer one has it dropped no later than one that states none. Where a write ends in its call,
/// the first put a stream takes nothing of waits in its write for as long as the link's writes do,
/// as zenoh-pico's waits in its socket's, and no longer. Turned red by a droppable put's wait that
/// reads the session's queue alone, or one the link's statement lengthens.
#[cfg(feature = "link-times")]
#[test]
fn a_links_own_wait_for_room_bounds_its_droppable_put() {
    /// The first wait past every one of a link whose writes wait `write_us`.
    const fn most(write_us: u64) -> u64 {
        if cfg!(wz_runtime_link_owes) {
            CLOSE_WAIT_US
        } else {
            write_us + 1
        }
    }
    each_seed(|seed| {
        for (stated, least_us, most_us) in [
            (Some(SHORT_WAIT_MS), SHORT_WAIT_MS * 1_000, DROP_WAIT_US),
            (Some(LONG_WAIT_MS), DROP_WAIT_US, most(LONG_WAIT_MS * 1_000)),
            (None, DROP_WAIT_US, most(CLOSE_WAIT_US)),
        ] {
            let sim = Sim::new(seed);
            let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let publisher = publisher_stating(&sim, &[(STAND_IN_AT, stated)]);
            sim.rest(&publisher);
            sim.withhold_room(STAND_IN_AT);
            let (refusal, took_us, _) = refused_put_of(&sim, &publisher, &droppable());
            assert_eq!(refusal, FanoutError::HeldConduit, "{stated:?}");
            assert!(
                (least_us..most_us).contains(&took_us),
                "a link stated {stated:?} dropped its put after {took_us} us"
            );
            assert!(!SessionDrive::is_closed(&*publisher), "a drop closes none");
        }
    });
}

/// A lease shorter than either of a queue's waits here, in milliseconds: what it leaves a send is
/// shorter still, at either pace of the KeepAlives.
#[cfg(feature = "link-settings")]
const SHORT_LEASE_MS: u64 = 300;

/// A put waits for a link's room within what the lease that link advertises leaves its KeepAlive
/// (`SessionLinkActions::lease_left_us`), and not what the session's would: a link of the shorter
/// lease has its put refused or dropped before the queue's wait is spent, and one of the longer
/// lease is waited on for the whole of it. CONTROL: a link that states none is waited on for the
/// queue's, and so is one of the shorter lease by a put that may not be dropped and waits for as long
/// as its peer reads (`Session::progress_left_us`). Turned red by a wait that reads the session's
/// lease.
#[cfg(feature = "link-settings")]
#[test]
fn a_links_own_lease_bounds_a_puts_wait_for_its_room() {
    each_seed(|seed| {
        for (options, refused, wait_us) in [
            (blocking(), FanoutError::Expired, CLOSE_WAIT_US),
            (droppable(), FanoutError::HeldConduit, DROP_WAIT_US),
        ] {
            let rests = cfg!(wz_peer_progress) && refused == FanoutError::Expired;
            for (session_ms, link_ms, whole) in [
                (60_000, Some(SHORT_LEASE_MS), rests),
                (SHORT_LEASE_MS, Some(60_000), true),
                (60_000, None, true),
            ] {
                let sim = Sim::new(seed);
                let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let publisher =
                    publisher_of(&sim, session_ms, &[(STAND_IN_AT, link_ms.map(leased))]);
                sim.rest(&publisher);
                sim.withhold_room(STAND_IN_AT);
                // Nor does it end the link over a session it hears nothing of.
                peer.freeze();
                let (refusal, took_us, _) = refused_put_of(&sim, &publisher, &options);
                assert_eq!(refusal, refused, "{session_ms} {link_ms:?}");
                assert_eq!(
                    took_us >= wait_us,
                    whole,
                    "a session of the lease {session_ms} on a link of {link_ms:?}: {refused:?} \
                     after {took_us} us"
                );
            }
        }
    });
}

/// The payloads of [`KEY`] the stand-in `peer` received.
#[cfg(feature = "listen")]
fn received_by(peer: &StandIn) -> Vec<Vec<u8>> {
    peer.seen(|seen| {
        seen.samples
            .iter()
            .filter(|(key, _)| key == KEY)
            .map(|(_, payload)| payload.clone())
            .collect()
    })
}

/// Blocking puts by `publisher`, whose links take nothing more, until one waits for room, at
/// most [`PUT_AT_MOST`]: what that put was answered, how long it took on the world's clock, and
/// its payload. The puts that fill the links wait for nothing, so the clock stands until one
/// waits.
#[cfg(all(feature = "link-settings", feature = "listen"))]
fn waited_put(
    sim: &Sim,
    publisher: &EngineHold<IpEngine>,
) -> (Result<(), FanoutError>, u64, Vec<u8>) {
    let clock = sim.clock();
    for n in 0..PUT_AT_MOST {
        let payload = format!("stalled {n}").into_bytes();
        let started = clock.now_us();
        let answer = Put::Options.put(publisher, &payload);
        let took_us = clock.now_us() - started;
        if took_us > 0 {
            return (answer, took_us, payload);
        }
    }
    panic!("no put waited on links that take nothing");
}

/// A blocking put on two links that take nothing waits on each for the wait of that link: the
/// link whose wait is spent first is refused the put then, and the put goes on waiting on the
/// other, whose peer reads again later and is sent it. With the first link's wait the shorter by
/// its statement, the put ends once the second took it, before the session's whole wait; with the
/// second's the longer by its statement, the second takes it after the session's whole wait was
/// spent on the first. A link whose wait is the shorter by the lease it states ends as one whose
/// wait is stated does, where the lease bounds it: where the put waits for as long as a peer reads
/// (`Session::progress_left_us`) it is waited on for the session's. The caller is told that a link was owed the put and missed it
/// (`SendWait::answer`). Turned red by one wait for every link, by a wait that ends every link
/// at the first one's, or by a last pass that asks a link whose wait is not spent as one whose
/// wait is.
#[cfg(all(feature = "link-settings", feature = "listen"))]
#[test]
fn a_blocking_put_waits_on_each_link_for_that_links_wait() {
    each_seed(|seed| {
        // How long the put waits on the first link alone, where nothing but its lease is stated.
        let by_lease = if cfg!(wz_peer_progress) {
            CLOSE_WAIT_US..CLOSE_WAIT_US + 10_000
        } else {
            1_000_000..CLOSE_WAIT_US
        };
        let stated = [
            (Some(leased(SHORT_LEASE_MS)), None, 1_000_000, by_lease),
            #[cfg(feature = "link-times")]
            (
                Some(waiting(SHORT_WAIT_MS)),
                None,
                1_000_000,
                1_000_000..CLOSE_WAIT_US,
            ),
            #[cfg(feature = "link-times")]
            (
                None,
                Some(waiting(LONG_WAIT_MS)),
                2_500_000,
                2_500_000..LONG_WAIT_MS * 1_000,
            ),
        ];
        for (first, second, reads_at_us, ends_us) in stated {
            let sim = Sim::new(seed);
            let gone = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let reading = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
            let links = [(STAND_IN_AT, first), (SECOND_AT, second)];
            let publisher = publisher_of(&sim, 60_000, &links);
            sim.steps_until(&publisher, 0, "both faces to be up", || {
                publisher.faces_up() == 2
            });
            sim.rest(&publisher);
            sim.withhold_room(STAND_IN_AT);
            sim.withhold_room(SECOND_AT);
            sim.room_again_at(SECOND_AT, sim.clock().now_us() + reads_at_us);
            // Nor does it end the link over a session it hears nothing of.
            gone.freeze();
            let (answer, took_us, payload) = waited_put(&sim, &publisher);
            gone.thaw();
            assert_eq!(
                answer,
                Err(FanoutError::TookInPart),
                "the second link took it, and the first is owed it"
            );
            assert!(
                ends_us.contains(&took_us),
                "links stated {links:?}: the put ended after {took_us} us"
            );
            assert!(
                !SessionDrive::is_closed(&*publisher),
                "the policy closed the session"
            );
            sim.give_room(STAND_IN_AT);
            sim.rest(&publisher);
            assert!(
                received_by(&reading).contains(&payload),
                "the link that went on waiting was sent the put"
            );
            assert!(
                !received_by(&gone).contains(&payload),
                "the link whose wait was spent was not"
            );
        }
    });
}

/// A blocking get asked while two links take nothing waits on each for that link's wait as a put
/// does: it ends once the second link's peer reads again, before the session's whole wait, the
/// first link's own having ended its leg. CONTROL: the second's peer read again inside the get's
/// wait. Turned red by a pass for the link whose wait is spent that writes the other's leg as
/// one whose wait is (`Again::leaves`), by one wait for every leg of the operation, or by a build
/// that asks a link for the get's room once and refuses the get where it had none (a form missing
/// from `wz_request_passes` and `wz_request_after_take`).
#[cfg(all(feature = "link-times", feature = "listen", feature = "query"))]
#[test]
fn a_get_waits_on_each_link_for_that_links_wait() {
    use super::get::{ask, remote_get};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let gone = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let reading = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
        let publisher = publisher_stating(
            &sim,
            &[(STAND_IN_AT, Some(SHORT_WAIT_MS)), (SECOND_AT, None)],
        );
        sim.steps_until(&publisher, 0, "both faces to be up", || {
            publisher.faces_up() == 2
        });
        sim.rest(&publisher);
        sim.withhold_room(STAND_IN_AT);
        sim.withhold_room(SECOND_AT);
        let clock = sim.clock();
        let started = clock.now_us();
        sim.room_again_at(SECOND_AT, started + 1_000_000);
        let options = remote_get().with_congestion_control(CongestionControl::Block);
        let mut asked = 0;
        // The links take the first gets' frames; one past them waits.
        while clock.now_us() == started && asked < PUT_AT_MOST {
            let _ = ask(&*publisher, KEY, &options, None);
            asked += 1;
        }
        let took_us = clock.now_us() - started;
        assert_eq!(
            sim.rooms_on_the_clock(),
            0,
            "CONTROL: the second peer read again within the get's wait, {took_us} us over {asked} gets"
        );
        assert!(
            (1_000_000..CLOSE_WAIT_US).contains(&took_us),
            "the get was asked after {took_us} us"
        );
        sim.give_room(STAND_IN_AT);
        sim.rest(&publisher);
        let heard = |peer: &StandIn| peer.seen(|seen| seen.request_wire.len());
        assert_eq!(heard(&reading), asked, "the second was asked every get");
        // A leg refused for want of room may take the face out of the view with what its link
        // owed (`declaration-refusal-excludes`).
        assert!(heard(&gone) < asked, "the first was not asked the last");
    });
}

/// A put to a set of nodes goes to all of them or to none, so the first link whose own wait is
/// spent ends the wait on every other: the put is refused at that wait, before the second's
/// peer reads again, and neither is sent it. Turned red by a set's wait split by link
/// (`SendWait::every_face_or_none`), which waits on for the second's room.
#[cfg(all(
    feature = "link-times",
    feature = "listen",
    feature = "publish-targets"
))]
#[test]
fn a_put_to_a_set_ends_at_the_first_wait_spent() {
    use wz_session_core::peer_target::{TargetNodes, MAX_PEER_ID_BYTES};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let gone = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let reading = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
        let publisher = publisher_stating(
            &sim,
            &[(STAND_IN_AT, Some(SHORT_WAIT_MS)), (SECOND_AT, None)],
        );
        sim.steps_until(&publisher, 0, "both faces to be up", || {
            publisher.faces_up() == 2
        });
        sim.rest(&publisher);
        let set = [ROUTER_ZID, 0xc8].map(|byte| {
            let mut id = [0_u8; MAX_PEER_ID_BYTES];
            let zid = config_zid(byte).expect("the peer's id");
            id[..zid.len()].copy_from_slice(&zid);
            id
        });
        sim.withhold_room(STAND_IN_AT);
        sim.withhold_room(SECOND_AT);
        let clock = sim.clock();
        sim.room_again_at(SECOND_AT, clock.now_us() + 1_000_000);
        let refused = (0..PUT_AT_MOST).find_map(|n| {
            let payload = format!("set {n}").into_bytes();
            let started = clock.now_us();
            publisher
                .publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    &payload,
                    &blocking().with_target_nodes(TargetNodes::new(&set).expect("a set of nodes")),
                )
                .err()
                .map(|refusal| (refusal, clock.now_us() - started, payload))
        });
        let (refusal, took_us, payload) = refused.expect("links that take nothing refuse one");
        assert_eq!(refusal, FanoutError::Expired);
        assert!(
            (SHORT_WAIT_MS * 1_000..1_000_000).contains(&took_us),
            "the set waited {took_us} us"
        );
        sim.give_room(STAND_IN_AT);
        sim.give_room(SECOND_AT);
        sim.rest(&publisher);
        for peer in [&gone, &reading] {
            assert!(!received_by(peer).contains(&payload), "a node was sent it");
        }
    });
}

/// A client's declarations made while its one link takes nothing are answered as its blocking puts
/// are: none answered as made is lost, and where the session keeps nothing of what its peer was
/// told (`wz_told_at_once`) the first its link has no room for within the whole wait is refused
/// whole and its session kept, as zenoh-pico's client takes back a subscription its transport
/// refused and answers the failed send (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_unregister_subscription(_Z_RC_IN_VAL(zn), _Z_SUBSCRIBER_KIND_SUBSCRIBER, &sp_s);`) and ends
/// no link for it. Once the link takes bytes again the peer is told every declaration answered as
/// made and the one made after, and never a refused one. Where a refusal excludes its link
/// (`declaration-refusal-excludes`) the client's one face leaves the view, which ends its session
/// by that feature's meaning. Turned red by a declaration answered as made that its link never
/// carries, a refused one that ends its link or its session, or one its link sends after all.
#[cfg(not(feature = "declaration-refusal-excludes"))]
#[test]
fn a_declaration_its_stalled_link_refuses_fails_whole_and_the_session_is_kept() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        // Each declaration its own write, so the link owes the first and has no room for the next.
        let client = publisher(
            &sim,
            TxQueueConf {
                batching: false,
                ..keeping(None)
            },
        );
        sim.rest(&client);
        let declare = |key: &str| {
            client
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        wz_capi_port::SubscriberSink::shared(
                            |_: &wz_session_core::sink::SampleRef<'_>| {},
                        ),
                    ),
                )
                .map(drop)
        };
        let before = peer.seen(|seen| seen.subscribers.len());
        sim.withhold_room(STAND_IN_AT);
        let mut made = 0;
        let mut refused = None;
        for n in 0..PUT_AT_MOST {
            match declare(&format!("demo/expiry/stalled/{n}")) {
                Ok(()) => made += 1,
                Err(refusal) => {
                    refused = Some(refusal);
                    break;
                }
            }
        }
        #[cfg(wz_told_at_once)]
        assert!(
            refused.is_some(),
            "CONTROL: a declaration of {PUT_AT_MOST} found the link without room"
        );
        assert!(
            !SessionDrive::is_closed(&*client),
            "the stall ({refused:?} after {made} made) ended the session"
        );
        sim.give_room(STAND_IN_AT);
        sim.rest(&client);
        assert!(
            !wz_capi_port::PeerLists::peer_identities(&*client).is_empty(),
            "the stall ({refused:?} after {made} made) ended the client's link"
        );
        let after = declare("demo/expiry/after");
        sim.rest(&client);
        assert_eq!(
            after,
            Ok(()),
            "CONTROL: a declaration on a link with room is made"
        );
        assert_eq!(
            peer.seen(|seen| seen.subscribers.len()) - before,
            made + 1,
            "the peer is told the {made} declaration(s) answered as made in the stall and the one \
             after, and not {refused:?}"
        );
    });
}
