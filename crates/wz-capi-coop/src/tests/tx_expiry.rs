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

use wz_capi_port::{
    FanoutError, FilterId, FilterPlane, FilteredPut, FilteredWrite, KeyHold, SessionApi,
    SessionDrive, WireKey,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;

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
/// The most blocking puts made into the full link before one is refused: the stream takes the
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

/// pico's queue profile, as the release library opens its sessions, with
/// `tx-expiry-keeps-session` on, the whole wait [`CLOSE_WAIT_US`] and the no-progress window
/// `no_progress_us`. A lane holds one batch, as a link of the arena does whatever its queue says, so
/// [`PUT_AT_MOST`] puts fill a link with lanes of its own (`link-pipeline`) too.
fn keeping(no_progress_us: Option<u64>) -> TxQueueConf {
    TxQueueConf {
        sizes: [1; wz_session_core::qos::Priority::NUM],
        wait_before_close_us: CLOSE_WAIT_US,
        no_progress_us,
        expiry_keeps_session: true,
        ..TxQueueConf::pico_of_snapshot(
            &SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        )
    }
}

/// A droppable put on [`BESIDE_KEY`] with no subscriber of the session to reach.
#[cfg(feature = "threads")]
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
    sim.open_ip(CoopConfig {
        zid: config_zid(0xbe),
        tx_queue,
        endpoints: vec![format!("tcp/{STAND_IN_AT}")],
        ..sim.config()
    })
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
    let wire = WireKey::aliased(hold.mapping_id(), None).at_row(hold.row());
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
    publisher.keep_write_filter_plain(filter, Some((params, wire.declared())));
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
                let bare = FilteredWrite::Bare(wz_capi_port::BareWrite {
                    reliable: true,
                    congestion: CongestionControl::Block,
                });
                let sent = match publisher.publish_filtered(filter, payload, bare) {
                    // Sent again the general way, with the options it was declared with, as
                    // pico's publisher does.
                    FilteredPut::NotPlain => {
                        let options = blocking();
                        let again = FilteredWrite::Options(&options);
                        publisher.publish_filtered(filter, payload, again)
                    }
                    sent => sent,
                };
                match sent {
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
    assert_eq!(*refusal, FanoutError::Expired);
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
