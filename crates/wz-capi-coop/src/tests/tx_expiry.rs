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
//! whole bound of the session's clock. The sessions open with the `tx-stream-owed` policy on, so
//! their stream links keep what the stream did not take, and run where the build selects it
//! (`each_owing_seed`).

use wz_capi_port::{
    FanoutError, FilterId, FilterPlane, FilteredPut, FilteredWrite, KeyHold, SessionDrive,
    SessionEngine, WireKey,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;

use super::sim::{each_owing_seed, IpEngine, Sim, StandIn, STAND_IN_AT};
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

/// A blocking put on [`KEY`] with no subscriber of the session to reach.
fn blocking() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block)
}

/// pico's queue profile, as the release library opens its sessions, with
/// `tx-expiry-keeps-session` on, the whole wait [`CLOSE_WAIT_US`] and the no-progress window
/// `no_progress_us`.
fn keeping(no_progress_us: Option<u64>) -> TxQueueConf {
    TxQueueConf {
        wait_before_close_us: CLOSE_WAIT_US,
        no_progress_us,
        expiry_keeps_session: true,
        ..TxQueueConf::pico_of_snapshot(
            &SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        )
    }
}

/// A client publisher whose queue is `tx_queue`, dialling a stand-in that listens on TCP at
/// [`STAND_IN_AT`] and holds the router's catch-all subscriber.
fn publisher(sim: &Sim, tx_queue: TxQueueConf) -> EngineHold<IpEngine> {
    tx_queue
        .validate()
        .expect("CONTROL: the queue the tests open with is one a session takes");
    sim.open_ip_owing(CoopConfig {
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
            false,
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
}

/// A client publisher whose queue keeps its session past an expiry (`keeping(no_progress_us)`)
/// brings its session up with the stand-in, whose link then takes nothing more: blocking puts are
/// made, `declared` saying how, until one is refused, at most [`PUT_AT_MOST`]. The peer then
/// reads again, [`AFTER`] more puts are made, and the session is stepped until it rests.
fn stall_past_the_deadline(seed: u64, no_progress_us: Option<u64>, declared: bool) -> Stalled {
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
    Stalled {
        answered,
        refused,
        closed,
        received,
    }
}

/// What every stall past the deadline holds: the put that found no room is refused, as the
/// transport not available, after the bound that ends it; the session is kept; and the peer
/// receives exactly the puts answered as sent, in order, the frames the link owed when the put
/// was refused and the puts made after it alike.
fn assert_answers_are_deliveries(stalled: Stalled, bound_us: u64) {
    let (refusal, took_us, payload) = stalled
        .refused
        .expect("a blocking put that found no room within its deadline was answered as sent");
    assert_eq!(refusal, FanoutError::Expired);
    assert!(
        took_us >= bound_us,
        "the refused put was refused after {took_us} us, before its {bound_us} us"
    );
    assert!(!stalled.closed, "the policy closed the session");
    assert!(
        !stalled.answered.is_empty(),
        "CONTROL: a put was answered as sent before the link filled"
    );
    assert!(
        !stalled.received.contains(&payload),
        "the refused put reached the peer"
    );
    assert_eq!(
        stalled.received, stalled.answered,
        "the peer did not receive exactly the puts answered as sent"
    );
}

/// With the policy alone, a blocking put by options past `wait_before_close` is refused and the
/// session kept, and every put answered as sent arrives. Turned red by a refusal a publish reads
/// as a link that is down, which answers the dropped put as sent.
#[test]
fn a_blocking_put_past_its_deadline_is_refused_and_every_answered_put_arrives() {
    each_owing_seed(|seed| {
        assert_answers_are_deliveries(stall_past_the_deadline(seed, None, false), CLOSE_WAIT_US);
    });
}

/// The same with `tx-no-progress-deadline` beside it, whose window ends the put first.
#[test]
fn a_blocking_put_past_its_no_progress_window_is_refused_and_every_answered_put_arrives() {
    each_owing_seed(|seed| {
        assert_answers_are_deliveries(
            stall_past_the_deadline(seed, Some(NO_PROGRESS_US), false),
            NO_PROGRESS_US,
        );
    });
}

/// The same for a declared publisher's put with nothing of its own, the way a pico program's
/// `z_publisher_put` puts, under the window and without it.
#[test]
fn a_declared_publishers_blocking_put_past_its_deadline_is_refused() {
    each_owing_seed(|seed| {
        assert_answers_are_deliveries(stall_past_the_deadline(seed, None, true), CLOSE_WAIT_US);
        assert_answers_are_deliveries(
            stall_past_the_deadline(seed, Some(NO_PROGRESS_US), true),
            NO_PROGRESS_US,
        );
    });
}
