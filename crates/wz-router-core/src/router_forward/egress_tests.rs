// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The credit-based egress of the router ([`super::egress`]): what a destination that has no room
//! holds, which faces that gates, and when the destination is closed.
//!
//! The destination's link is a driver whose room a test switches, so that every case is decided
//! by what the driver answers and by a clock the test moves, and none by a socket or a sleep.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use wz_host_sync::model::{check, check_with, scope, switch_point, Search};
use wz_host_sync::{Condvar, Mutex};

use super::egress::{message_cost, EgressBudget};
use super::test_engine::{clock_at, TestLocks};
use super::test_session::fixture_session_init_params;
use super::test_session::SessionLinkActions;
use super::test_session::TestRouter as RouterForwarder;
use super::*;
use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};
use wz_session_core::metadata::PushMetadata;
use wz_session_core::push_build::{build_push_literal, build_push_literal_with_meta};
use wz_session_core::qos::CongestionControl;
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::QosLevel;

/// A link whose queue is full or not as the test says, and that keeps the frames it was given.
pub(super) struct RoomLink {
    full: AtomicBool,
    frames: Mutex<Vec<Vec<u8>>>,
    sent: AtomicUsize,
    /// What the router asked to be called when the link makes room, as a real writer's queue
    /// keeps it.
    waker: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Whether an ask that waits (one with a time to wait, of a message that may be dropped or
    /// not) blocks until [`Self::release`], as a writer's queue blocks its sender. An ask that does not wait is answered by `full`, as before.
    stalls: AtomicBool,
    /// Whether an ask is blocked now.
    waiting: AtomicBool,
    /// Whether the control lane has room while the link is full, as a link whose lanes are
    /// queues of their own has: the data lanes are full and the control lane is not.
    control_open: AtomicBool,
    /// Whether the stalled ask may go on, and the signal that says so.
    released: (Mutex<bool>, Condvar),
}

impl RoomLink {
    pub(super) fn new(full: bool) -> Arc<Self> {
        Arc::new(Self {
            full: AtomicBool::new(full),
            frames: Mutex::new(Vec::new()),
            sent: AtomicUsize::new(0),
            waker: Mutex::new(None),
            stalls: AtomicBool::new(false),
            waiting: AtomicBool::new(false),
            control_open: AtomicBool::new(false),
            released: (Mutex::new(false), Condvar::new()),
        })
    }

    /// From now the control lane has room whether the data lanes do or not. Its one test needs
    /// a session that negotiated QoS, so a build without that has no caller.
    #[cfg(feature = "transport-qos")]
    fn open_control_lane(&self) {
        self.control_open.store(true, Ordering::SeqCst);
    }

    /// From now an ask that waits blocks until [`Self::release`].
    fn stall_waits(&self) {
        self.stalls.store(true, Ordering::SeqCst);
    }

    /// Whether an ask that waits is blocked on this link.
    fn is_waiting(&self) -> bool {
        self.waiting.load(Ordering::SeqCst)
    }

    /// Let the blocked ask go on: the link has room.
    fn release(&self) {
        *self.released.0.lock() = true;
        self.released.1.notify_all();
        self.set_full(false);
    }

    /// Whether the router is waiting to be told of room on this link.
    fn is_watched(&self) -> bool {
        self.waker.lock().is_some()
    }

    /// The link makes room, as its writer does when it takes a frame: the queue is no longer full
    /// and whoever asked is called.
    fn make_room(&self) {
        self.set_full(false);
        let waker = self.waker.lock().clone();
        if let Some(waker) = waker {
            waker();
        }
    }

    pub(super) fn set_full(&self, full: bool) {
        self.full.store(full, Ordering::SeqCst);
    }

    pub(super) fn sent(&self) -> usize {
        self.sent.load(Ordering::SeqCst)
    }

    /// Every frame the link was given, in the order it was given.
    pub(super) fn frames(&self) -> Vec<Vec<u8>> {
        self.frames.lock().clone()
    }

    /// Every byte the link was given, in the order it was given.
    pub(super) fn bytes(&self) -> Vec<u8> {
        self.frames.lock().iter().flatten().copied().collect()
    }
}

impl BoxedLinkDriver for RoomLink {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        self.frames.lock().push(bytes.to_vec());
        self.sent.fetch_add(1, Ordering::SeqCst);
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
    fn watch_room(&self, waker: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.waker.lock() = waker;
    }
    fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> RoomAnswer {
        if self.stalls.load(Ordering::SeqCst) && wait.wait_us() > 0 {
            self.waiting.store(true, Ordering::SeqCst);
            let (released, signal) = &self.released;
            let mut released = released.lock();
            while !*released {
                released = signal.wait(released);
            }
            self.waiting.store(false, Ordering::SeqCst);
            return RoomAnswer {
                room: LinkRoom::Free,
                waited_us: 1,
            };
        }
        let control_has_room =
            priority == Priority::Control && self.control_open.load(Ordering::SeqCst);
        RoomAnswer::at_once(if self.full.load(Ordering::SeqCst) && !control_has_room {
            LinkRoom::Congested
        } else {
            LinkRoom::Free
        })
    }
}

pub(super) fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// A client face over `link`, whose remote peer is `peer`.
pub(super) fn client_over(link: &Arc<RoomLink>, peer: Zid) -> Arc<SessionLinkActions> {
    established_face(link.clone(), peer)
}

/// A client face over `driver`, whose remote peer is `peer`, established: a router holds the
/// face of a session that completed its handshake, and a session refuses a data send before
/// that, so what the router forwards to a face reaches its link only once it is established.
pub(super) fn established_face(
    driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
    peer: Zid,
) -> Arc<SessionLinkActions> {
    established_with(driver, peer, fixture_session_init_params())
}

/// [`established_face`] of a session opened with `params`.
fn established_with(
    driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
    peer: Zid,
    params: wz_session_core::session_init_params::SessionInitParams,
) -> Arc<SessionLinkActions> {
    let actions = super::test_session::established_actions(driver, params);
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(peer.as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(0b10));
    actions
}

fn forward_frame(fwd: &RouterForwarder, face: FaceId, messages: Vec<NetworkMessage>) {
    super::route_frame_lent(fwd, face, &messages, true, Priority::DEFAULT);
}

/// `face` subscribes to `demo/x`.
fn subscribe(fwd: &RouterForwarder, face: FaceId) {
    forward_frame(
        fwd,
        face,
        vec![NetworkMessage::Declare(Box::new(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 7,
                mapping_id: 0,
                suffix: Some("demo/x"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back()
            .expect("declare subscriber"),
        ))],
    );
}

/// A Put under `demo/x` that may not be dropped: the kind of message the credit stage holds.
fn blocking_put(payload: &[u8]) -> NetworkMessage {
    let meta = PushMetadata {
        qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block)),
        ..PushMetadata::default()
    };
    NetworkMessage::Push(Box::new(
        build_push_literal_with_meta("demo/x", payload, &meta).expect("build push"),
    ))
}

/// The same Put sent block-first.
fn block_first_put(payload: &[u8]) -> NetworkMessage {
    let meta = PushMetadata {
        qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::BlockFirst)),
        ..PushMetadata::default()
    };
    NetworkMessage::Push(Box::new(
        build_push_literal_with_meta("demo/x", payload, &meta).expect("build push"),
    ))
}

/// The same Put with the default congestion control, which drops.
fn droppable_put(payload: &[u8]) -> NetworkMessage {
    NetworkMessage::Push(Box::new(
        build_push_literal("demo/x", payload).expect("build push"),
    ))
}

const SOURCE: FaceId = FaceId(1);
const OTHER_SOURCE: FaceId = FaceId(3);
const DEST: FaceId = FaceId(2);

/// How many messages of [`filler`] fill a destination's budget in the tests that fill one.
const FILL: usize = 8;

/// A message of a fixed size, so that `FILL` of them cost exactly what a destination may hold.
fn filler(i: usize) -> NetworkMessage {
    blocking_put(format!("m-{i:04}").as_bytes())
}

/// A budget a destination reaches with `FILL` messages of [`filler`], and a pool nothing in the
/// tests reaches unless it is the case under test.
fn filling_budget() -> EgressBudget {
    EgressBudget {
        per_destination_bytes: FILL * message_cost(&filler(0)),
        pool_bytes: usize::MAX / 2,
    }
}

/// `FILL` messages, which fill a destination under [`filling_budget`].
fn a_destinations_worth() -> Vec<NetworkMessage> {
    (0..FILL).map(filler).collect()
}

/// A router with two publishing faces and one face subscribed to `demo/x`, whose link is full or
/// not as the test says. `now` moves the router's clock.
struct Rig {
    fwd: RouterForwarder,
    link: Arc<RoomLink>,
    dest: Arc<SessionLinkActions>,
    now: Arc<LockCell<TestLocks, Duration>>,
    /// Frames the destination's link had been given once the subscription was in place.
    baseline: usize,
}

impl Rig {
    fn new(full: bool) -> Self {
        Self::with_budget(full, EgressBudget::default())
    }

    /// A rig whose destination holds [`FILL`] messages of [`filler`] before its sources are gated.
    fn filling(full: bool) -> Self {
        Self::with_budget(full, filling_budget())
    }

    fn with_budget(full: bool, budget: EgressBudget) -> Self {
        let now = Arc::new(LockCell::<TestLocks, _>::new(Duration::ZERO));
        let fwd = RouterForwarder::with_clock_keyed(
            zid(0x01),
            clock_at(Arc::clone(&now)),
            crate::route_cache::TEST_KEYS,
        )
        .with_egress_budget(budget);
        let link = RoomLink::new(false);
        let dest = client_over(&link, zid(0xCC));
        let quiet = RoomLink::new(false);
        fwd.register(SOURCE, &client_over(&quiet, zid(0xAA)));
        fwd.register(OTHER_SOURCE, &client_over(&quiet, zid(0xAB)));
        fwd.register(DEST, &dest);
        subscribe(&fwd, DEST);
        link.set_full(full);
        let baseline = link.sent();
        Self {
            fwd,
            link,
            dest,
            now,
            baseline,
        }
    }

    fn advance(&self, by: Duration) {
        self.now.set(self.now.get() + by);
    }

    /// Another face subscribed to `demo/x`, whose link is full or not, so that one Put has two
    /// destinations. The link is the test's to switch.
    fn add_destination(&self, face: FaceId, peer: Zid, full: bool) -> Arc<RoomLink> {
        let link = RoomLink::new(false);
        self.fwd.register(face, &client_over(&link, peer));
        subscribe(&self.fwd, face);
        link.set_full(full);
        link
    }
}

/// A message that finds no room is held, whole, and leaves when the destination has room: it is
/// neither dropped nor waited for inside the loop.
#[test]
fn a_blocking_put_that_finds_no_room_is_held_and_leaves_when_there_is_room() {
    let rig = Rig::new(true);
    forward_frame(&rig.fwd, SOURCE, vec![blocking_put(b"first")]);
    assert_eq!(
        rig.link.sent(),
        rig.baseline,
        "nothing left a link that has no room"
    );
    assert_eq!(rig.fwd.egress_held(), 1, "it is held");
    assert_eq!(
        rig.fwd.egress_gated_faces(),
        0,
        "one is far from the credit"
    );

    rig.link.set_full(false);
    rig.fwd.on_tables().drain_egress();
    assert_eq!(
        rig.link.sent(),
        rig.baseline + 1,
        "it left when there was room"
    );
    assert_eq!(rig.fwd.egress_held(), 0);
    assert_eq!(rig.fwd.egress_released(), 1);
    assert_eq!(rig.fwd.egress_abandoned(), 0, "and nothing was lost");
}

/// A block-first Put is held only where its destination's link keeps no such message for its room.
/// Where the link does, the first waits there and the second is dropped, and the face that sent
/// them is owed nothing; the one that waits leaves with the next message once the link has room.
/// Turned red by a block-first Put held where its link would keep it, or sent past the credit stage
/// where it would not.
#[test]
fn a_block_first_put_is_held_only_where_its_link_keeps_none() {
    let keeps = wz_session_core::session_actions::KEEPS_FIRSTS;
    let rig = Rig::new(true);
    let puts = vec![block_first_put(b"first"), block_first_put(b"second")];
    forward_frame(&rig.fwd, SOURCE, puts);
    assert_eq!(rig.link.sent(), rig.baseline, "nothing left a full link");
    assert_eq!(rig.fwd.egress_held(), if keeps { 0 } else { 2 });
    assert_eq!(rig.dest.firsts_wait(), keeps);
    rig.link.set_full(false);
    if keeps {
        forward_frame(&rig.fwd, SOURCE, vec![droppable_put(b"next")]);
    } else {
        rig.fwd.on_tables().drain_egress();
    }
    assert_eq!(rig.link.sent(), rig.baseline + 2);
    assert!(!rig.dest.firsts_wait());
}

/// A frame finds its face by its id once, as it begins, however many Puts it carries and however
/// many destinations take or hold them, and offering the destinations that hold messages room, or
/// releasing none, finds none: each is read where its row lies. Turned red by a leg of a Put's
/// route, a pass over what is held or a gate that looks a face up by its id.
#[test]
fn a_frame_of_puts_finds_its_face_once() {
    let rig = Rig::new(false);
    let full = rig.add_destination(FaceId(4), zid(0xCD), true);
    let found = |of: &dyn Fn()| {
        let before = super::face_table::FACES_FOUND.get();
        of();
        super::face_table::FACES_FOUND.get() - before
    };
    let puts = |n: usize| forward_frame(&rig.fwd, SOURCE, (0..n).map(filler).collect());
    // The first Put of a key names the faces of its route by finding them.
    puts(1);
    assert_eq!(rig.fwd.egress_held(), 1, "one destination holds, one takes");
    assert_eq!(found(&|| puts(1)), 1, "one Put");
    assert_eq!(found(&|| puts(5)), 1, "five Puts of one frame");
    assert_eq!(rig.fwd.egress_held(), 7);
    full.set_full(false);
    assert_eq!(found(&|| rig.fwd.on_tables().drain_egress()), 0, "a pass");
    assert_eq!(rig.fwd.egress_held(), 0, "CONTROL: the pass sent them");
}

/// A Put held at two destinations is held as one counted copy of its bytes that both share, and
/// the copy is let go of once nothing is held; the next held fan-out has a copy of its own. Turned
/// red by a copy made per destination, or one kept after every destination drained.
///
/// With `pubsub-ts-stack` a router records its routing on the message once for each destination
/// (`sends_shared`), so each destination holds a message of its own and the credit keeps no copy
/// at any step; turned red there by a held fan-out that shares one copy.
#[test]
fn a_fan_out_held_at_two_destinations_shares_one_copy_until_both_drain() {
    // The credit and the two held entries keep one copy, where a fan-out is shared.
    let one_copy = (!cfg!(feature = "pubsub-ts-stack")).then_some(3);
    let rig = Rig::new(true);
    let second = rig.add_destination(FaceId(4), zid(0xCD), true);
    assert_eq!(
        rig.fwd.egress_held_copy_keepers(),
        None,
        "nothing held, no copy"
    );

    forward_frame(&rig.fwd, SOURCE, vec![blocking_put(b"shared")]);
    assert_eq!(rig.fwd.egress_held(), 2, "held at both destinations");
    assert_eq!(
        rig.fwd.egress_held_copy_keepers(),
        one_copy,
        "the credit and the two held entries keep one copy"
    );

    rig.link.set_full(false);
    second.set_full(false);
    rig.fwd.on_tables().drain_egress();
    assert_eq!(rig.fwd.egress_held(), 0);
    assert_eq!(
        rig.fwd.egress_held_copy_keepers(),
        None,
        "let go of once nothing is held"
    );

    rig.link.set_full(true);
    second.set_full(true);
    forward_frame(&rig.fwd, SOURCE, vec![blocking_put(b"again")]);
    assert_eq!(
        rig.fwd.egress_held_copy_keepers(),
        one_copy,
        "a copy of its own"
    );
}

/// The view the capacity report reads says what the router holds, in the units the report names,
/// and goes on saying it as the router holds and releases: it is a handle on the router's own
/// counters and not a copy taken when it was made.
#[test]
fn the_egress_view_reads_what_the_router_holds_as_it_holds_and_releases() {
    let rig = Rig::new(true);
    let view = rig.fwd.egress_view();
    let none = wz_session_core::capacity::EgressCounts {
        pool_bytes: EgressBudget::default().pool_bytes,
        ..Default::default()
    };
    assert_eq!(
        view.counts(),
        none,
        "a router that holds nothing says zeros"
    );

    forward_frame(&rig.fwd, SOURCE, vec![blocking_put(b"first")]);
    let held = view.counts();
    assert_eq!(held.held, 1);
    assert_eq!(held.held_bytes, rig.fwd.egress_held_bytes());
    assert!(held.held_bytes > 0, "a held message costs bytes");
    assert_eq!(held.released, 0);

    rig.link.set_full(false);
    rig.fwd.on_tables().drain_egress();
    let after = view.counts();
    assert_eq!((after.held, after.held_bytes), (0, 0));
    assert_eq!(after.released, 1);
    assert_eq!(after.abandoned, 0);
    assert_eq!(
        after.pool_bytes, held.pool_bytes,
        "the budget does not move"
    );
}

/// What a destination holds leaves in the order it arrived, and a message that arrives when the
/// destination has room again still goes behind what it holds: one source's messages to one
/// destination are not reordered by the stage.
#[test]
fn held_messages_leave_in_the_order_they_arrived_and_a_later_one_waits_behind_them() {
    let rig = Rig::new(true);
    forward_frame(
        &rig.fwd,
        SOURCE,
        vec![blocking_put(b"AAAA-1"), blocking_put(b"BBBB-2")],
    );
    rig.link.set_full(false);
    // Room has come back, but nothing has drained yet: the next message must not pass the two.
    forward_frame(&rig.fwd, SOURCE, vec![blocking_put(b"CCCC-3")]);
    rig.fwd.on_tables().drain_egress();
    assert_eq!(rig.fwd.egress_held(), 0);

    let bytes = rig.link.bytes();
    let at = |needle: &[u8]| {
        bytes
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap_or_else(|| panic!("{:?} was sent", String::from_utf8_lossy(needle)))
    };
    assert!(
        at(b"AAAA-1") < at(b"BBBB-2") && at(b"BBBB-2") < at(b"CCCC-3"),
        "in the order they arrived"
    );
}

/// A message routed to a destination whose link told of room since the destination began holding
/// sends what the destination holds first and then leaves itself, in order, within the frame that
/// routes it: a link that was busy for a moment holds back the messages routed in that moment, not
/// the rest of the frame until the loop's next pass.
#[test]
fn a_message_routed_after_its_link_told_of_room_sends_what_is_held_and_then_itself() {
    let rig = Rig::new(true);
    let link = Arc::clone(&rig.link);
    rig.fwd
        .between_hold_and_gate(Box::new(move |_| link.make_room()));
    forward_frame(
        &rig.fwd,
        SOURCE,
        vec![
            blocking_put(b"AAAA-1"),
            blocking_put(b"BBBB-2"),
            blocking_put(b"CCCC-3"),
        ],
    );
    assert_eq!(
        rig.fwd.egress_held(),
        0,
        "nothing is held once the frame ends"
    );
    assert_eq!(
        rig.fwd.egress_released(),
        1,
        "the first was held and sent by the second, which was never held, nor the third"
    );
    assert!(
        !rig.link.is_watched(),
        "a destination that holds nothing asks its link for nothing"
    );

    let bytes = rig.link.bytes();
    let at = |needle: &[u8]| {
        bytes
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap_or_else(|| panic!("{:?} was sent", String::from_utf8_lossy(needle)))
    };
    assert!(
        at(b"AAAA-1") < at(b"BBBB-2") && at(b"BBBB-2") < at(b"CCCC-3"),
        "in the order they arrived"
    );
}

/// The link's notice of room is taken by the one message that offers it: when the room is gone
/// again by then, that message goes behind what is held, and so does the next one until the link
/// tells of room again, whatever room it has; the loop's pass then sends them in order.
#[test]
fn a_notice_of_room_is_offered_once_and_a_link_that_has_none_again_keeps_the_order() {
    let rig = Rig::new(true);
    let link = Arc::clone(&rig.link);
    rig.fwd.between_hold_and_gate(Box::new(move |fwd| {
        link.make_room();
        link.set_full(true);
        // Room again as the second is held, with no notice of it.
        let link = Arc::clone(&link);
        fwd.between_hold_and_gate(Box::new(move |_| link.set_full(false)));
    }));
    forward_frame(
        &rig.fwd,
        SOURCE,
        vec![
            blocking_put(b"AAAA-1"),
            blocking_put(b"BBBB-2"),
            blocking_put(b"CCCC-3"),
        ],
    );
    assert_eq!(
        rig.fwd.egress_held(),
        3,
        "the room was gone when the second offered it, and the third found no notice"
    );
    assert_eq!(rig.link.sent(), rig.baseline, "nothing passed the first");

    rig.fwd.on_tables().drain_egress();
    assert_eq!(rig.fwd.egress_held(), 0);
    let bytes = rig.link.bytes();
    let at = |needle: &[u8]| {
        bytes
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap_or_else(|| panic!("{:?} was sent", String::from_utf8_lossy(needle)))
    };
    assert!(
        at(b"AAAA-1") < at(b"BBBB-2") && at(b"BBBB-2") < at(b"CCCC-3"),
        "in the order they arrived"
    );
}

/// The faces gated on a destination are released, and woken, by the message that sends what the
/// destination held once its link told of room, routed from whichever face: the release does not
/// wait for the loop's pass either.
#[test]
fn a_message_that_sends_what_was_held_releases_and_wakes_the_faces_gated_on_it() {
    let rig = Rig::filling(true);
    forward_frame(&rig.fwd, SOURCE, a_destinations_worth());
    let gate = rig.fwd.read_gate(SOURCE).expect("the face is gated");

    let link = Arc::clone(&rig.link);
    rig.fwd
        .between_hold_and_gate(Box::new(move |_| link.make_room()));
    forward_frame(&rig.fwd, OTHER_SOURCE, vec![filler(FILL), filler(FILL + 1)]);
    assert!(
        gate.take(Duration::from_secs(1)),
        "the face was released and woken by the other face's message"
    );
    assert!(rig.fwd.read_gate(SOURCE).is_none(), "and is read again");
    assert!(
        rig.fwd.read_gate(OTHER_SOURCE).is_none(),
        "as is the face its own held message gated"
    );
    assert_eq!(rig.fwd.egress_held(), 0, "what was held left");
    assert_eq!(rig.link.sent(), rig.baseline + FILL + 2);
}

/// A destination that holds its credit gates the face that filled it, and only that face; the
/// face is read again when the destination has drained.
#[test]
fn a_destination_at_its_budget_gates_the_face_that_fed_it_and_no_other() {
    let rig = Rig::filling(true);
    forward_frame(&rig.fwd, SOURCE, a_destinations_worth());
    assert_eq!(rig.fwd.egress_held(), FILL);
    assert_eq!(
        rig.fwd.egress_held_bytes(),
        FILL * message_cost(&filler(0)),
        "the pool holds what the messages cost, in bytes"
    );
    assert_eq!(rig.fwd.egress_gated_faces(), 1);
    assert!(
        rig.fwd.read_gate(SOURCE).is_some(),
        "the face that filled the destination is not read"
    );
    assert!(
        rig.fwd.read_gate(OTHER_SOURCE).is_none(),
        "a face that fed nothing is read"
    );
    assert!(
        rig.fwd.read_gate(DEST).is_none(),
        "and so is the destination"
    );

    rig.link.set_full(false);
    assert!(
        rig.fwd.read_gate(SOURCE).is_some(),
        "asking does not drain: the face waits for the pass that offers the destination its room"
    );
    // The loop's answer to the link's notice of room.
    rig.fwd.woken();
    assert!(
        rig.fwd.read_gate(SOURCE).is_none(),
        "the face is read again once the destination has taken what it held"
    );
    assert_eq!(rig.fwd.egress_held(), 0);
    assert_eq!(rig.fwd.egress_held_bytes(), 0, "and the pool is given back");
    assert_eq!(rig.fwd.egress_gated_faces(), 0);
    assert_eq!(rig.link.sent(), rig.baseline + FILL);
}

/// A destination that does not take its oldest message within `wait_before_close` is closed as
/// unresponsive, and its held messages and the gates on it go; before that it is not.
#[test]
fn a_destination_that_does_not_take_its_oldest_message_in_time_is_closed() {
    let rig = Rig::filling(true);
    forward_frame(&rig.fwd, SOURCE, a_destinations_worth());
    let deadline = rig.dest.wait_before_close();

    rig.advance(deadline - Duration::from_millis(1));
    rig.fwd.tick();
    assert!(
        !rig.dest.take_congestion_close(),
        "one millisecond short of the deadline the destination is not closed"
    );
    assert_eq!(rig.fwd.egress_held(), FILL);

    rig.advance(Duration::from_millis(2));
    rig.fwd.tick();
    assert!(
        rig.dest.take_congestion_close(),
        "past the deadline it is closed, as a send that waited that long closes it"
    );
    assert_eq!(rig.fwd.egress_held(), 0);
    assert_eq!(rig.fwd.egress_held_bytes(), 0, "and the pool is given back");
    assert_eq!(rig.fwd.egress_abandoned(), FILL);
    assert_eq!(rig.fwd.egress_destinations_closed(), 1);
    assert!(
        rig.fwd.read_gate(SOURCE).is_none(),
        "and the face it gated is read again"
    );
}

/// A message that may be dropped keeps the send it had: it is not held, so a destination with no
/// room costs the loop no more than it did.
#[test]
fn a_droppable_put_is_not_held() {
    let rig = Rig::new(true);
    forward_frame(&rig.fwd, SOURCE, vec![droppable_put(b"best-effort")]);
    assert_eq!(rig.fwd.egress_held(), 0);
    assert_eq!(
        rig.link.sent(),
        rig.baseline,
        "it was dropped for want of room"
    );
}

/// A held message that the destination's session refuses when it is offered room is dropped, and
/// the face it gated is read again, since the destination no longer holds it. Turned red by a pass
/// that releases the gates only when a held message left.
#[test]
fn a_held_message_its_session_refuses_is_dropped_and_releases_the_face_it_gated() {
    let rig = Rig::filling(true);
    forward_frame(&rig.fwd, SOURCE, a_destinations_worth());
    assert_eq!(rig.fwd.egress_held(), FILL);
    assert!(
        rig.fwd.read_gate(SOURCE).is_some(),
        "the face that filled the destination is not read"
    );

    // The session closes its send gate, as for a link it retires: every send is refused.
    rig.dest.vacate_link();
    rig.link.set_full(false);
    rig.fwd.woken();
    assert_eq!(rig.fwd.egress_held(), 0, "nothing is held");
    assert_eq!(rig.fwd.egress_held_bytes(), 0, "and the pool is given back");
    assert_eq!(
        rig.fwd.egress_abandoned(),
        FILL,
        "every held message was dropped"
    );
    assert_eq!(rig.link.sent(), rig.baseline, "none was written");
    assert_eq!(rig.fwd.egress_gated_faces(), 0);
    assert!(
        rig.fwd.read_gate(SOURCE).is_none(),
        "the face it gated is read again"
    );
}

/// A face that leaves takes what it held, and the faces gated on it are released.
#[test]
fn a_destination_that_leaves_takes_what_it_held_and_releases_the_faces_gated_on_it() {
    let rig = Rig::filling(true);
    forward_frame(&rig.fwd, SOURCE, a_destinations_worth());
    assert_eq!(rig.fwd.egress_gated_faces(), 1);

    rig.fwd.deregister(DEST);
    assert_eq!(rig.fwd.egress_held(), 0);
    assert_eq!(rig.fwd.egress_held_bytes(), 0, "and the pool is given back");
    assert_eq!(rig.fwd.egress_abandoned(), FILL);
    assert_eq!(rig.fwd.egress_gated_faces(), 0);
    assert!(rig.fwd.read_gate(SOURCE).is_none());
}

/// Only a message sent on behalf of a face that can be gated, reliable, with a congestion control
/// that blocks, goes through the stage as data, and a reliable link-state message as control,
/// whoever it is sent for: anything else keeps its send.
#[test]
fn only_a_reliable_blocking_put_from_a_face_or_a_link_state_message_goes_through_the_stage() {
    use super::egress::Lane;

    let rig = Rig::new(false);
    let block = blocking_put(b"x");
    let drop = droppable_put(b"x");
    let oam = || NetworkMessage::Oam(empty_link_state());
    assert_eq!(
        rig.fwd.held_lane(&block, true),
        None,
        "a put with no face behind it cannot gate anything, so it keeps its send"
    );
    assert_eq!(
        rig.fwd.held_lane(&oam(), true),
        Some(Lane::Control),
        "a link-state message needs no face behind it: nobody could be told to slow down for it"
    );
    assert_eq!(
        rig.fwd.held_lane(&oam(), false),
        None,
        "and only a reliable one is held"
    );
    let _routing = rig.fwd.credit.routing_from(SOURCE);
    assert_eq!(rig.fwd.held_lane(&block, true), Some(Lane::Data));
    assert_eq!(
        rig.fwd.held_lane(&block, false),
        None,
        "best effort is droppable"
    );
    assert_eq!(
        rig.fwd.held_lane(&drop, true),
        None,
        "so is congestion control Drop"
    );
}

/// The Final of a query its asker sent with default options goes through the stage as data, so a
/// link with no room, as one is while a joining node's declarations fill it, holds the Final
/// until there is room and the asker is told its query ended. The node writes the Final at the
/// QoS it read off the query's Request, so the asker's default decides. The CONTROL is a query
/// that states `Drop`, whose Final keeps its send and may be dropped. Turned red by a default
/// query asked at the wire's default QoS, which drops.
#[cfg(feature = "codec-response-final")]
#[test]
fn the_final_of_a_default_query_is_held_through_a_burst_and_not_dropped() {
    use super::egress::Lane;
    use wz_session_core::query_options::QueryOptions;

    let rig = Rig::new(false);
    let final_of = |options: &QueryOptions| {
        let request = wz_session_core::request_build::build_request_query_with_meta(
            9,
            wz_session_core::wire_key::WireKey::literal("demo/snapshot").expect("a literal key"),
            &wz_session_core::metadata::QueryMetadata {
                qos: Some(options.effective_qos()),
                ..Default::default()
            },
            wz_session_core::policy::QueryForm::DEFAULT,
        )
        .expect("the Request is built");
        NetworkMessage::ResponseFinal(wz_session_core::response_final_build::build_response_final(
            request.rid,
            wz_session_core::declare_ext_qos::read_request_qos(&request),
        ))
    };
    assert_eq!(
        rig.fwd.held_lane(&final_of(&QueryOptions::get()), true),
        Some(Lane::Data),
        "the Final of a default query is held"
    );
    let dropped = QueryOptions::get().with_congestion_control(CongestionControl::Drop);
    assert_eq!(
        rig.fwd.held_lane(&final_of(&dropped), true),
        None,
        "CONTROL: the Final of a query that states Drop may be dropped"
    );
}

/// A link-state message with nothing in it, which is all these tests need of one.
fn empty_link_state() -> OamOwned {
    wz_session_core::linkstate_oam::build_linkstate_oam_owned(&LinkstateListOwned {
        num_link_states: 0,
        link_states: Default::default(),
    })
    .expect("build an empty link-state message")
}

/// Send `msg` to `DEST` as the router's own egress does, from a change of its tables and so on
/// behalf of no face. Whether it was accepted.
fn egress_to_dest(rig: &Rig, msg: NetworkMessage, priority: Priority) -> bool {
    let on = rig.fwd.on_tables();
    let state = on.tables.faces.get(&DEST).expect("the destination face");
    on.egress_to_face(DEST, state, msg, true, false, priority, None)
}

/// A send that may not wait does not wait for a lane either. A blocking send holds its lane's lock
/// across its wait for room (the wait is part of the decision that precedes the sequence number),
/// and a link-state message asked of the same link, from the loop that serves every face, waited
/// for that lock: not for room, so no wait for room was ever seen, and for as long as the put
/// waited, up to `wait_before_close` (5 s, measured as the registration of a face on a node whose
/// own puts kept its link full). It is given back as no room instead, and is held.
///
/// With auto batching a control message is also a barrier for the data staged before it, and drains
/// every lane first, the lane of the waiting put among them: a drain that waited for that lock was
/// the same wait by another name, and a QoS session reaches it where a session with one lane does
/// not (its control message is on the data lane).
fn a_link_state_message_does_not_wait_for_a_lane_a_blocking_put_waits_in(
    qos: bool,
    auto_batching: bool,
) {
    check(move || {
        let rig = Rig::new(true);
        // The negotiated-QoS flag exists only in a build with `transport-qos`; without it a
        // session has the one lane, which is the `false` case below.
        #[cfg(feature = "transport-qos")]
        rig.dest.fact_is_qos(|negotiated| *negotiated = qos);
        #[cfg(not(feature = "transport-qos"))]
        assert!(
            !qos,
            "a session of a build without transport-qos cannot negotiate it"
        );
        rig.dest.set_auto_batching(auto_batching);
        rig.link.stall_waits();
        scope(|threads| {
            threads.spawn(|| {
                let _ = rig.dest.send_network_message_qos(
                    blocking_put(b"waits"),
                    true,
                    false,
                    Priority::DEFAULT,
                );
            });
            // Until the put waits: the clock of a run moves only when every thread does.
            wz_host_sync::sleep_ms(1);
            assert!(
                rig.link.is_waiting(),
                "the blocking put never reached its wait for room"
            );
            let accepted = egress_to_dest(
                &rig,
                NetworkMessage::Oam(empty_link_state()),
                Priority::Control,
            );
            assert!(
                accepted,
                "the link-state message was neither accepted nor held"
            );
            rig.link.release();
        });
        assert_eq!(
            rig.fwd.egress_held(),
            1,
            "it was held, for when its link has room"
        );
    });
}

#[test]
fn a_link_state_message_does_not_wait_for_a_lane_a_blocking_put_waits_in_without_qos() {
    a_link_state_message_does_not_wait_for_a_lane_a_blocking_put_waits_in(false, false);
}

#[cfg(feature = "transport-qos")]
#[test]
fn a_link_state_message_does_not_wait_for_a_lane_a_blocking_put_waits_in_with_qos() {
    a_link_state_message_does_not_wait_for_a_lane_a_blocking_put_waits_in(true, false);
}

#[cfg(feature = "transport-qos")]
#[test]
fn a_link_state_message_does_not_drain_a_lane_a_blocking_put_waits_in() {
    a_link_state_message_does_not_wait_for_a_lane_a_blocking_put_waits_in(true, true);
}

/// A link-state message that finds no room does not wait for it, here, on the loop that serves
/// every face: it is held, whole, and leaves when the destination has room. The wait it would have
/// made was up to `wait_before_close` (5 s, measured), with the tables held for writing.
#[test]
fn a_link_state_message_that_finds_no_room_is_held_and_leaves_when_there_is_room() {
    let rig = Rig::new(true);
    rig.link.stall_waits();
    assert!(
        egress_to_dest(
            &rig,
            NetworkMessage::Oam(empty_link_state()),
            Priority::Control
        ),
        "it is accepted"
    );
    assert!(
        !rig.link.is_waiting(),
        "and nothing waited for the room it did not find"
    );
    assert_eq!(
        rig.link.sent(),
        rig.baseline,
        "nothing left a link with no room"
    );
    assert_eq!(rig.fwd.egress_held(), 1, "it is held");
    assert!(
        rig.link.is_watched(),
        "and the link tells the router when it has room"
    );

    rig.link.set_full(false);
    rig.fwd.on_tables().drain_egress();
    assert_eq!(
        rig.link.sent(),
        rig.baseline + 1,
        "it left when there was room"
    );
    assert_eq!(rig.fwd.egress_held(), 0);
    assert_eq!(rig.fwd.egress_released(), 1);
    assert_eq!(rig.fwd.egress_abandoned(), 0, "and nothing was lost");
    assert!(
        !rig.link.is_watched(),
        "a destination that holds nothing is not watched"
    );
}

/// A control message goes behind what its destination already holds in its own lane, whatever
/// room there is now, as a data message does: one that went past its predecessors would put
/// the router's topology messages to one face out of order.
#[test]
fn a_link_state_message_keeps_its_place_behind_the_one_held_before_it() {
    let rig = Rig::new(true);
    assert!(egress_to_dest(
        &rig,
        NetworkMessage::Oam(empty_link_state()),
        Priority::Control
    ));
    assert_eq!(rig.fwd.egress_held(), 1);

    rig.link.set_full(false);
    assert!(egress_to_dest(
        &rig,
        NetworkMessage::Oam(empty_link_state()),
        Priority::Control
    ));
    assert_eq!(
        (rig.link.sent(), rig.fwd.egress_held()),
        (rig.baseline, 2),
        "the second waits for the first, though the link has room for it"
    );

    rig.fwd.on_tables().drain_egress();
    assert_eq!(
        rig.link.sent(),
        rig.baseline + 2,
        "both left, in the order they came"
    );
    assert_eq!(rig.fwd.egress_held(), 0);
}

/// A control message does not wait behind a data message that its link has no room for: the two
/// lanes are two queues, and the control lane's room is its own.
#[cfg(feature = "transport-qos")]
#[test]
fn a_link_state_message_is_not_held_behind_a_put_the_data_lane_has_no_room_for() {
    let rig = Rig::new(true);
    // Only a session that negotiated QoS routes a message on the lane of its priority; without
    // it every message goes on the one lane, which is the data lane.
    rig.dest.fact_is_qos(|qos| *qos = true);
    forward_frame(&rig.fwd, SOURCE, vec![blocking_put(b"data")]);
    assert_eq!(
        rig.fwd.egress_held(),
        1,
        "the put is held for the data lane"
    );

    rig.link.open_control_lane();
    assert!(egress_to_dest(
        &rig,
        NetworkMessage::Oam(empty_link_state()),
        Priority::Control
    ));
    assert_eq!(
        rig.link.sent(),
        rig.baseline + 1,
        "the link-state message left at once, past the put"
    );
    assert_eq!(rig.fwd.egress_held(), 1, "and the put is still held");
}

/// A control message gates no face, whatever the destination holds of them: topology has to keep
/// flowing, and two routers that each stopped reading the other would wait on each other for
/// ever. The same count of data messages gates the face that fed them.
#[test]
fn a_held_link_state_message_gates_no_face_and_a_held_put_does() {
    let budget = EgressBudget {
        per_destination_bytes: 1,
        pool_bytes: usize::MAX / 2,
    };
    let rig = Rig::with_budget(true, budget);
    {
        let _routing = rig.fwd.credit.routing_from(SOURCE);
        for _ in 0..4 {
            assert!(egress_to_dest(
                &rig,
                NetworkMessage::Oam(empty_link_state()),
                Priority::Control
            ));
        }
    }
    assert_eq!(rig.fwd.egress_held(), 4);
    assert_eq!(
        rig.fwd.egress_gated_faces(),
        0,
        "four control messages are past the budget and gate nothing"
    );

    forward_frame(&rig.fwd, SOURCE, vec![blocking_put(b"data")]);
    assert_eq!(
        rig.fwd.egress_gated_faces(),
        1,
        "one put past the same budget gates the face that fed it"
    );
}

/// A destination that does not take its oldest link-state message in time is closed, as one that
/// does not take a data message is: what bounds the control lane is the age of what it holds.
#[test]
fn a_destination_that_does_not_take_a_link_state_message_in_time_is_closed() {
    let rig = Rig::new(true);
    assert!(egress_to_dest(
        &rig,
        NetworkMessage::Oam(empty_link_state()),
        Priority::Control
    ));
    let deadline = rig.dest.wait_before_close();

    rig.advance(deadline - Duration::from_millis(1));
    rig.fwd.tick();
    assert!(
        !rig.dest.take_congestion_close(),
        "a millisecond short of the deadline it is not"
    );
    assert_eq!(rig.fwd.egress_held(), 1);

    rig.advance(Duration::from_millis(2));
    rig.fwd.tick();
    assert!(
        rig.dest.take_congestion_close(),
        "past it the destination is closed"
    );
    assert_eq!(rig.fwd.egress_held(), 0);
    assert_eq!(rig.fwd.egress_held_bytes(), 0, "and the pool is given back");
    assert_eq!(rig.fwd.egress_abandoned(), 1);
    assert_eq!(rig.fwd.egress_destinations_closed(), 1);
}

/// A destination asks its link to tell the router of room for exactly as long as it holds
/// something, so that a writer whose queue nobody waits on pays nothing for the notice.
#[test]
fn a_destination_asks_its_link_for_room_while_it_holds_and_not_after() {
    let rig = Rig::new(true);
    assert!(
        !rig.link.is_watched(),
        "nothing is held, so nothing is asked"
    );

    forward_frame(&rig.fwd, SOURCE, vec![blocking_put(b"held")]);
    assert!(
        rig.link.is_watched(),
        "a held message asks the link to say when it has room"
    );

    rig.link.set_full(false);
    rig.fwd.on_tables().drain_egress();
    assert_eq!(rig.fwd.egress_held(), 0);
    assert!(
        !rig.link.is_watched(),
        "and the request is withdrawn when nothing is held"
    );

    // The control: a destination whose held messages are dropped with it withdraws it too.
    rig.link.set_full(true);
    forward_frame(&rig.fwd, SOURCE, vec![blocking_put(b"again")]);
    assert!(rig.link.is_watched());
    rig.advance(rig.dest.wait_before_close() + Duration::from_millis(1));
    rig.fwd.tick();
    assert!(
        !rig.link.is_watched(),
        "a destination that was closed for not taking its messages asks for nothing"
    );
}

/// The notice a link gives when it makes room wakes the loop (with a permit, so that a notice
/// raised while it is busy is not lost), and only the loop: the gated face is woken by the pass of
/// the loop that sends what is held and releases it, once, and not by the link before anything
/// left (`docs/router-task-per-face.md`, phase 4b).
#[test]
fn a_links_room_wakes_the_loop_whose_pass_releases_and_wakes_the_gated_face() {
    let rig = Rig::filling(true);
    forward_frame(&rig.fwd, SOURCE, a_destinations_worth());
    let gate = rig.fwd.read_gate(SOURCE).expect("the face is gated");

    // Holding the first message woke the loop once, for room made between the probe and the
    // request for notice. That permit is taken here, so that what follows is the link's.
    let loop_wake = rig.fwd.wake_signal().expect("the router asks to be woken");
    assert!(
        loop_wake.take(Duration::from_secs(1)),
        "holding woke the loop once"
    );
    assert!(
        !loop_wake.take(Duration::from_millis(50)),
        "and once only: nothing else woke it"
    );

    // The link makes room.
    rig.link.make_room();
    assert!(
        loop_wake.take(Duration::from_secs(1)),
        "the loop was woken by the link, and the wake was kept for it"
    );
    assert!(
        !gate.take(Duration::from_millis(50)),
        "the face is not woken by the link: nothing has left yet, so it would only ask again"
    );

    rig.fwd.woken();
    assert!(
        gate.take(Duration::from_secs(1)),
        "the loop's pass released the face and woke it, without a timer"
    );
    assert_eq!(rig.fwd.egress_held(), 0, "what was held left");
    assert_eq!(rig.link.sent(), rig.baseline + FILL);
    assert!(
        rig.fwd.read_gate(SOURCE).is_none(),
        "and the face is read again"
    );
}

/// What a held message costs is the entry that carries it and its payload, so that two messages of
/// the same kind differ by exactly the bytes of their payloads, and the entry itself is not free.
/// The entry's size is the host's (its message holds words: pointers and lengths), 84 B on a
/// 32-bit one where it is more on a 64-bit one, so it is read from the type and not written down.
#[test]
fn a_messages_cost_is_its_entry_and_its_payload() {
    let entry = std::mem::size_of::<super::egress::Held>();
    let small = message_cost(&blocking_put(&[0u8; 10]));
    let large = message_cost(&blocking_put(&[0u8; 10_010]));
    assert_eq!(large - small, 10_000, "the payload, byte for byte");
    assert_eq!(
        small,
        entry + 10,
        "a message costs the entry that holds it and its payload"
    );
    assert!(small > 10, "and the entry is not free: {small}");
}

/// The budget is bytes and not messages: the number of messages the credit used to gate at, held
/// by a destination, is no reason to gate a face when they are small.
#[test]
fn many_small_messages_are_not_a_destinations_budget() {
    let rig = Rig::new(true);
    let many = 64;
    assert!(
        many * message_cost(&filler(0)) < EgressBudget::DEFAULT_PER_DESTINATION_BYTES,
        "the case under test is small messages"
    );
    forward_frame(&rig.fwd, SOURCE, (0..many).map(filler).collect());
    assert_eq!(rig.fwd.egress_held(), many, "they are all held");
    assert_eq!(
        rig.fwd.egress_gated_faces(),
        0,
        "and the face that sent them is read"
    );
}

/// Phase 5a (`docs/router-task-per-face.md`): a declaration for a destination with no room is held,
/// behind the data the destination already holds, and leaves after it. Sent as it was before, it
/// waited for room on the thread of the face that routed it, and on a link that frees in the
/// order frames were queued, a declaration that could be sent past held data reached the peer
/// before the Put that came first.
#[test]
fn a_declaration_is_held_behind_the_data_its_destination_holds_and_leaves_after_it() {
    let rig = Rig::new(true);
    forward_frame(
        &rig.fwd,
        SOURCE,
        vec![blocking_put(b"the-put-that-came-first")],
    );
    assert_eq!(rig.fwd.egress_held(), 1, "the Put is held");

    let declare = NetworkMessage::Declare(Box::new(
        wz_session_core::lent_control::LentDeclaration::Subscriber {
            id: 9,
            mapping_id: 0,
            suffix: Some("demo/declared-after-the-put"),
        }
        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
        .read_back()
        .expect("declare"),
    ));
    let sent = {
        let on = rig.fwd.on_tables();
        let state = on
            .tables
            .faces
            .get(&DEST)
            .expect("the destination is a face");
        on.egress_to_face(DEST, state, declare, true, false, Priority::Control, None)
    };
    assert!(sent, "a held declaration is on its way, not refused");
    assert_eq!(
        rig.fwd.egress_held(),
        2,
        "the declaration is held behind the Put"
    );
    assert_eq!(
        rig.link.sent(),
        rig.baseline,
        "and nothing left a link with no room"
    );

    rig.link.set_full(false);
    rig.fwd.woken();
    assert_eq!(rig.fwd.egress_held(), 0, "both left");
    let bytes = rig.link.bytes();
    let at = |needle: &[u8]| {
        bytes
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap_or_else(|| panic!("{} is on the link", String::from_utf8_lossy(needle)))
    };
    assert!(
        at(b"the-put-that-came-first") < at(b"demo/declared-after-the-put"),
        "the Put that came first reached the link first"
    );
}

/// `face` declares a queryable of `demo/asked`.
fn offer_answers(fwd: &RouterForwarder, face: FaceId) {
    forward_frame(
        fwd,
        face,
        vec![NetworkMessage::Declare(Box::new(
            wz_session_core::lent_control::LentDeclaration::Queryable {
                id: 11,
                mapping_id: 0,
                suffix: Some("demo/asked"),
                info: wz_session_core::queryable_info::QueryableInfo::DEFAULT,
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back()
            .expect("declare queryable"),
        ))],
    );
}

/// The query `rid` of `demo/asked`, which may not be dropped.
fn blocking_query(rid: wz_session_core::wire_id::RequestId) -> RequestOwned {
    let key = wz_session_core::wire_key::WireKey::literal("demo/asked").expect("a literal key");
    let mut request =
        wz_session_core::request_build::build_request_query(rid, key).expect("request");
    wz_session_core::declare_ext_qos::set_request_qos(
        &mut request,
        QosLevel::DEFAULT.with_congestion(CongestionControl::Block),
    )
    .expect("within the bound");
    request
}

/// `Err rid text` of an error reply and `Reply rid` of any other.
fn reply_word(response: &ResponseOwned) -> String {
    let rid = response.request_id;
    match &response.body {
        wz_session_core::wire::ResponseOwnedVariant::CodecZenohErr(err) => {
            format!(
                "Err {rid} {}",
                String::from_utf8_lossy(err.payload.as_slice())
            )
        }
        _ => format!("Reply {rid}"),
    }
}

/// What an asker whose link was given `frames` was answered, in order: [`reply_word`] of a reply
/// and `Final rid` of an end.
fn answers(frames: &[Vec<u8>]) -> Vec<String> {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    let read = |frame: &Vec<u8>| match parse_inbound(frame) {
        Ok(InboundFrame::Frame { payload, .. }) => {
            wz_session_core::network_message::parse_frame_payload(&payload).expect("a frame")
        }
        _ => Vec::new(),
    };
    let word = |message: NetworkMessage| match message {
        NetworkMessage::Response(response) => Some(reply_word(&response)),
        NetworkMessage::ResponseFinal(end) => Some(format!("Final {}", end.request_id)),
        _ => None,
    };
    frames.iter().flat_map(read).filter_map(word).collect()
}

/// What the node's own session is told from now, in the words of [`answers`].
fn heard_by_the_node(fwd: &RouterForwarder) -> Arc<std::sync::Mutex<Vec<String>>> {
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = Arc::clone(&heard);
    fwd.attach_local_face(Arc::new(move |event| {
        let word = match event {
            LocalFaceEvent::Reply { response, .. } => reply_word(&response),
            LocalFaceEvent::ReplyFinal { request_id } => format!("Final {request_id}"),
            other => panic!("not of a query: {other:?}"),
        };
        kept.lock().unwrap().push(word);
    }));
    heard
}

/// A query of the node's own session waits for room without the tables, as a put does
/// ([`a_local_put_waits_for_room_without_the_tables`]), and reaches the link once it has room.
/// Turned red by a `defers` that leaves the request its send inside the route.
#[test]
fn a_local_query_waits_for_room_without_the_tables() {
    check(|| {
        let rig = Rig::new(false);
        offer_answers(&rig.fwd, DEST);
        rig.link.set_full(true);
        rig.link.stall_waits();
        let baseline = rig.link.sent();
        let query = blocking_query(77);
        scope(|threads| {
            let asker = threads.spawn(|| rig.fwd.local_get(&query));
            // Until the asker waits: the clock of a run moves only when every thread does.
            wz_host_sync::sleep_ms(1);
            assert!(rig.link.is_waiting(), "the asker never waited for room");
            drop(rig.fwd.tables.write());
            rig.link.release();
            asker.join().expect("the query was asked");
        });
        assert_eq!(rig.link.sent(), baseline + 1, "asked once there was room");
        assert_eq!(rig.fwd.pending_len(), 1, "and its answer is awaited");
    });
}

/// A query of the node's own session no link took ends at once, an Err ahead of its end saying why,
/// and one another link took is told the same and waits for that one's answer. Turned red by a
/// branch left open for its timeout, or an end told alone, which reads as nothing there is
/// (`OnTables::let_go_unsent`).
#[test]
fn a_local_query_is_told_at_once_of_a_link_that_never_took_it() {
    for beside in [false, true] {
        let now = Arc::new(LockCell::<TestLocks, _>::new(Duration::ZERO));
        let fwd = RouterForwarder::with_clock(zid(0x01), clock_at(now));
        add_blocked(&fwd, FaceId(1), zid(0xCC), offer_answers);
        if beside {
            fwd.register(FaceId(2), &client_over(&RoomLink::new(false), zid(0xCD)));
            offer_answers(&fwd, FaceId(2));
        }
        let heard = heard_by_the_node(&fwd);
        let own = OwnSends {
            to: None,
            #[cfg(feature = "link-history-gate")]
            goes: None,
            make: None,
            apart: false,
        };
        let sends = fwd.get_own(&blocking_query(77), &own);
        let expired = Some(wz_session_core::send_wire_error::SendWireError::Expired);
        assert_eq!((sends.took, sends.failed), (beside, expired));
        let mut told = vec!["Err 77 Link full"];
        if !beside {
            told.push("Final 77");
        }
        assert_eq!(*heard.lock().unwrap(), told);
        assert_eq!(fwd.pending_len(), usize::from(beside));
    }
}

/// One that makes the sends itself is handed each request with the face it goes to, whose branch
/// stays open until it has it let go of, and the query then ends with nothing else told: what to say
/// is its own. Turned red by a branch the router lets go of beside the one that makes the sends.
#[test]
fn the_maker_of_the_sends_lets_go_of_the_branches_no_link_took() {
    let now = Arc::new(LockCell::<TestLocks, _>::new(Duration::ZERO));
    let fwd = RouterForwarder::with_clock(zid(0x01), clock_at(now));
    add_blocked(&fwd, FaceId(1), zid(0xCC), offer_answers);
    let heard = heard_by_the_node(&fwd);
    let faces = std::cell::RefCell::new(Vec::new());
    let make = |owed: Vec<OwedMessage<super::test_session::TestFace>>, _: &mut PublishSends| {
        faces.borrow_mut().extend(owed.iter().map(|send| send.id));
    };
    let own = OwnSends {
        to: None,
        #[cfg(feature = "link-history-gate")]
        goes: None,
        make: Some(&make),
        apart: true,
    };
    let sends = fwd.get_own(&blocking_query(77), &own);
    assert_eq!(sends, PublishSends::default(), "told where they are made");
    let faces = faces.take();
    assert_eq!(faces, [FaceId(1)]);
    assert_eq!(fwd.pending_len(), 1);
    assert!(heard.lock().unwrap().is_empty());
    fwd.let_go_of_unsent(78, |_| true);
    assert_eq!(fwd.pending_len(), 1, "another query's");
    fwd.let_go_of_unsent(77, |face| faces.contains(&face));
    assert_eq!(*heard.lock().unwrap(), ["Final 77"]);
    assert_eq!(fwd.pending_len(), 0);
}

/// A queryable the node hosts takes a query of its own session as a link does, and what it
/// publishes as it is called is no send of the query. Turned red by a query told to have reached
/// none, or told what the links made of the put (`FaceRouter::asking`).
#[test]
fn a_local_query_its_own_node_answers_was_taken() {
    let now = Arc::new(LockCell::<TestLocks, _>::new(Duration::ZERO));
    let fwd = Arc::new(RouterForwarder::with_clock(zid(0x01), clock_at(now)));
    add_blocked_destination(&fwd, FaceId(1), zid(0xCC));
    let node = Arc::downgrade(&fwd);
    let mut options = PublishOptions::put();
    options.qos = Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block));
    fwd.register_local_queryable(
        1,
        "demo/asked",
        true,
        Box::new(move |_, _, _| {
            let node = node.upgrade().expect("the node calls its queryable");
            let sends = node.publish_with("demo/x", b"inside", &options);
            assert!(sends.expect("the put was built").failed.is_some());
        }),
    );
    let own = OwnSends {
        to: None,
        #[cfg(feature = "link-history-gate")]
        goes: None,
        make: None,
        apart: false,
    };
    let sends = fwd.get_own(&blocking_query(77), &own);
    assert_eq!((sends.took, sends.failed), (true, None));
}

/// A rig whose destination has no room and holds the query 5 of a face, and the link that face
/// asked it over.
fn a_query_held() -> (Rig, Arc<RoomLink>) {
    let rig = Rig::new(false);
    offer_answers(&rig.fwd, DEST);
    let asker = RoomLink::new(false);
    let face = FaceId(4);
    rig.fwd.register(face, &client_over(&asker, zid(0xAC)));
    rig.link.set_full(true);
    let query = NetworkMessage::Request(Box::new(blocking_query(5)));
    forward_frame(&rig.fwd, face, vec![query]);
    assert_eq!(rig.fwd.egress_held(), 1, "CONTROL: it is held");
    assert_eq!(answers(&asker.frames()), Vec::<String>::new());
    (rig, asker)
}

/// A query held for a destination whose session then refuses it is answered at once with an Err
/// that says so and its end. Turned red by a held request dropped with its branch left open, which
/// the asker waits out (`OnTables::drain_queue`).
#[test]
fn a_held_query_its_destinations_session_refuses_is_ended_with_an_error() {
    let (rig, asker) = a_query_held();
    rig.dest.vacate_link();
    rig.link.set_full(false);
    rig.fwd.woken();
    assert_eq!(rig.fwd.egress_abandoned(), 1);
    assert_eq!(answers(&asker.frames()), ["Err 5 Link full", "Final 5"]);
    assert_eq!(rig.fwd.pending_len(), 0);
}

/// A query dropped with what a destination that takes nothing held is answered the same way, though
/// its face stays. Turned red by a sweep that drops a held request and no branch
/// (`OnTables::sweep_egress`).
#[test]
fn a_query_swept_with_what_its_destination_held_is_ended_with_an_error() {
    let (rig, asker) = a_query_held();
    rig.advance(rig.dest.wait_before_close());
    rig.fwd.on_tables().sweep_egress();
    assert_eq!(rig.fwd.egress_held(), 0, "CONTROL: it was dropped");
    assert_eq!(answers(&asker.frames()), ["Err 5 Link full", "Final 5"]);
    assert_eq!(rig.fwd.pending_len(), 0);
}

/// A query past its destination's batch goes as a chain off the router's threads, and one whose
/// session refuses it there is answered the same way by the pass the chain's end wakes. Turned red
/// by a chain that takes its branch with it (`FaceRouter::send_chain_off_thread`).
#[cfg(feature = "transport-fragmentation")]
#[test]
fn a_query_lost_as_a_chain_is_ended_with_an_error() {
    let offloads = super::kept_offloads::KeptOffloads::begin();
    let rig = Rig::new(false);
    offer_answers(&rig.fwd, DEST);
    let asker = RoomLink::new(false);
    rig.fwd.register(FaceId(4), &client_over(&asker, zid(0xAC)));
    let key = wz_session_core::wire_key::WireKey::literal("demo/asked").expect("a literal key");
    let mut query = wz_session_core::request_build::build_request_query_with_attachment(
        5,
        key,
        &vec![0x5A; 200_000],
    )
    .expect("request");
    wz_session_core::declare_ext_qos::set_request_qos(
        &mut query,
        QosLevel::DEFAULT.with_congestion(CongestionControl::Block),
    )
    .expect("within the bound");
    let query = NetworkMessage::Request(Box::new(query));
    forward_frame(&rig.fwd, FaceId(4), vec![query]);
    rig.dest.vacate_link();
    assert_eq!(offloads.run(), 1, "CONTROL: it went as a chain");
    assert_eq!(answers(&asker.frames()), Vec::<String>::new());
    rig.fwd.woken();
    assert_eq!(answers(&asker.frames()), ["Err 5 Link full", "Final 5"]);
    assert_eq!(rig.fwd.pending_len(), 0);
}

/// Phase 5b: a query that may not be dropped, routed from a face to a destination with no room, is
/// held behind the data the destination holds, as a Put is, and reaches the link after it. It was
/// sent with a wait for room on the routing face's thread.
#[test]
fn a_query_routed_from_a_face_is_held_behind_the_data_its_destination_holds() {
    let rig = Rig::new(false);
    offer_answers(&rig.fwd, DEST);
    rig.link.set_full(true);
    let baseline = rig.link.sent();
    forward_frame(
        &rig.fwd,
        SOURCE,
        vec![
            blocking_put(b"the-put-that-came-first"),
            NetworkMessage::Request(Box::new(blocking_query(5))),
        ],
    );
    assert_eq!(
        rig.fwd.egress_held(),
        2,
        "the Put and the query are held for the destination"
    );
    assert_eq!(
        rig.link.sent(),
        baseline,
        "nothing left a link with no room"
    );

    rig.link.set_full(false);
    rig.fwd.woken();
    assert_eq!(rig.fwd.egress_held(), 0, "both left");
    let bytes = rig.link.bytes();
    let at = |needle: &[u8]| {
        bytes
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap_or_else(|| panic!("{} is on the link", String::from_utf8_lossy(needle)))
    };
    assert!(
        at(b"the-put-that-came-first") < at(b"demo/asked"),
        "the Put that came first reached the link first"
    );
}

/// Phase 5b: a request and a response are probed. To a link with no room each stays the caller's,
/// with nothing written; to one with room each leaves. Only a probe answers `NoRoom`, and the link
/// does not stall a wait, so a send that waited fails the test and does not hang it.
#[test]
fn a_request_and_a_response_are_probed_and_come_back_whole_when_there_is_no_room() {
    use wz_session_core::request_build::build_request_query;
    use wz_session_core::response_build::build_response_reply;
    use wz_session_core::session_actions::Unsent;

    let messages = || {
        vec![
            NetworkMessage::Request(Box::new(
                build_request_query(
                    5,
                    wz_session_core::wire_key::WireKey::literal("demo/asked")
                        .expect("a literal key"),
                )
                .expect("request"),
            )),
            NetworkMessage::Response(Box::new(
                build_response_reply(
                    5,
                    wz_session_core::wire_key::WireKey::literal("demo/asked")
                        .expect("a literal key"),
                    b"answer",
                )
                .expect("response"),
            )),
        ]
    };
    for message in messages() {
        let kind = format!("{message:?}").chars().take(16).collect::<String>();
        let full = RoomLink::new(true);
        let actions = client_over(&full, zid(0xCC));
        let outcome =
            actions.try_send_network_message_qos(&message, true, false, Priority::DEFAULT);
        assert!(
            matches!(&outcome, Err(Unsent::NoRoom)),
            "{kind}: a message that finds no room is the caller's again, got {outcome:?}"
        );
        assert_eq!(full.sent(), 0, "{kind}: nothing was written");
    }
    for message in messages() {
        let open = RoomLink::new(false);
        let actions = client_over(&open, zid(0xCD));
        let outcome =
            actions.try_send_network_message_qos(&message, true, false, Priority::DEFAULT);
        assert!(outcome.is_ok(), "a link with room is given the message");
        assert!(open.sent() > 0, "and it was written");
    }
}

/// A message larger than the whole budget of a destination is held, alone: a queue that refused it
/// could never send it. It gates the face that sent it all the same, and when there is room it is
/// offered the link, which takes it as a chain of fragments, or, in a build without them, refuses
/// it as larger than a batch; either way the destination is drained and the face is read again. The
/// thread that sends the chain is waited for, and in which order it runs beside this one is no
/// question here, so neither is made to give way.
#[test]
fn a_message_larger_than_a_destinations_whole_budget_is_held_alone_and_gates_its_face() {
    let none_gives_way = Search {
        preemptions: 0,
        ..Search::default()
    };
    check_with(none_gives_way, || {
        let rig = Rig::new(true);
        let size = EgressBudget::DEFAULT_PER_DESTINATION_BYTES + 1;
        forward_frame(&rig.fwd, SOURCE, vec![blocking_put(&vec![0xAB; size])]);
        assert_eq!(
            rig.fwd.egress_held(),
            1,
            "held, though it is more than the budget"
        );
        assert!(rig.fwd.egress_held_bytes() > size);
        assert_eq!(
            rig.fwd.egress_gated_faces(),
            1,
            "one message was enough to gate its face"
        );
        assert!(rig.fwd.read_gate(SOURCE).is_some());

        rig.link.set_full(false);
        rig.fwd.woken();
        assert!(
            rig.fwd.read_gate(SOURCE).is_none(),
            "when the destination has room the message is offered it and the face is read"
        );
        assert_eq!(rig.fwd.egress_held(), 0);
        assert_eq!(rig.fwd.egress_held_bytes(), 0);
        // No frame of a session without fragmentation carries more than a batch, and the payload is
        // larger than one, so the session refuses the message and it is dropped.
        #[cfg(not(feature = "transport-fragmentation"))]
        {
            assert_eq!(rig.fwd.egress_abandoned(), 1, "the session refused it");
            assert_eq!(rig.link.sent(), rig.baseline, "and none of it was written");
        }
        // A message this large leaves as a chain of fragments, sent off the router's threads, so it
        // is written after the pass that let it go: once the thread that sends it has ended, which
        // the clock of a run waits for, every byte of the payload is on the link.
        #[cfg(feature = "transport-fragmentation")]
        {
            wz_host_sync::sleep_ms(1);
            assert!(rig.link.sent() > rig.baseline, "it was written");
            let written = rig.link.bytes().len();
            assert!(
                written > size,
                "all of it: {written} bytes written for a payload of {size}"
            );
        }
    });
}

/// A link whose lane holds `DEPTH` frames, with its writer in it: an ask that may wait finds the
/// lane full and has the writer take one frame, as a wait on a real lane ends, and one that may not
/// is told there is no room.
#[cfg(feature = "transport-fragmentation")]
#[derive(Default)]
struct LaneLink {
    /// The frames in the lane now.
    lane: AtomicUsize,
    /// The asks that waited for the writer.
    waits: AtomicUsize,
    /// Every frame the link was given, in order.
    frames: Mutex<Vec<Vec<u8>>>,
}

#[cfg(feature = "transport-fragmentation")]
impl LaneLink {
    const DEPTH: usize = 2;

    /// The writer takes all the lane holds.
    fn write_out(&self) {
        self.lane.store(0, Ordering::SeqCst);
    }

    /// How many bytes `byte` the link was given.
    fn count_of(&self, byte: u8) -> usize {
        self.frames
            .lock()
            .iter()
            .flatten()
            .filter(|b| **b == byte)
            .count()
    }
}

#[cfg(feature = "transport-fragmentation")]
impl BoxedLinkDriver for LaneLink {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        let held = self.lane.fetch_add(1, Ordering::SeqCst);
        assert!(held < Self::DEPTH, "a frame written to a full lane");
        self.frames.lock().push(bytes.to_vec());
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
    fn wait_for_room(&self, _priority: Priority, wait: RoomWait) -> RoomAnswer {
        if self.lane.load(Ordering::SeqCst) < Self::DEPTH {
            return RoomAnswer::at_once(LinkRoom::Free);
        }
        if wait.wait_us() == 0 {
            return RoomAnswer::at_once(LinkRoom::Congested);
        }
        self.lane.fetch_sub(1, Ordering::SeqCst);
        self.waits.fetch_add(1, Ordering::SeqCst);
        RoomAnswer {
            room: LinkRoom::Free,
            waited_us: 1,
        }
    }
}

/// A chain of fragments longer than the lane that carries it is delivered whole and once: its send,
/// off the router's threads, waits for the room of each fragment, and the router's own thread
/// neither writes nor waits. What is routed to the destination meanwhile is held behind it, a chain
/// too, and leaves the same way after it. Turned red by a chain sent where it is routed, one begun
/// with no wait and given up when the lane fills (it would be begun again at every notice of room),
/// or a message that goes past the chain before it.
#[cfg(feature = "transport-fragmentation")]
#[test]
fn a_chain_longer_than_its_lane_is_sent_whole_off_the_routers_thread_and_holds_what_follows() {
    const PAYLOAD: usize = 600_000;
    let offloads = super::kept_offloads::KeptOffloads::begin();
    let link = Arc::new(LaneLink::default());
    let dest = established_face(link.clone(), zid(0xCC));
    let now = Arc::new(LockCell::<TestLocks, _>::new(Duration::ZERO));
    let fwd = RouterForwarder::with_clock(zid(0x01), clock_at(now));
    fwd.register(SOURCE, &client_over(&RoomLink::new(false), zid(0xAA)));
    fwd.register(DEST, &dest);
    subscribe(&fwd, DEST);
    link.write_out();

    forward_frame(&fwd, SOURCE, vec![blocking_put(&vec![0x5A; PAYLOAD])]);
    forward_frame(&fwd, SOURCE, vec![blocking_put(&vec![0xA5; PAYLOAD])]);
    assert_eq!(fwd.egress_held(), 1, "the second waits behind the first");
    assert!(
        link.count_of(0x5A) < PAYLOAD,
        "the routing thread wrote no chain"
    );
    assert_eq!(link.waits.load(Ordering::SeqCst), 0, "nor waited for room");

    for (byte, name) in [(0x5A, "the first"), (0xA5, "the second")] {
        assert_eq!(offloads.run(), 1, "{name} is one send");
        let written = link.count_of(byte);
        assert!(
            (PAYLOAD..PAYLOAD + PAYLOAD / 2).contains(&written),
            "{name} is written once and whole: {written} of its {PAYLOAD} bytes"
        );
        assert!(
            link.waits.swap(0, Ordering::SeqCst) > 0,
            "CONTROL: {name} is longer than its lane"
        );
        link.write_out();
        fwd.woken();
    }
    assert_eq!(offloads.run(), 0, "nothing is sent again");
    assert_eq!(fwd.egress_held(), 0);
    assert_eq!(fwd.egress_abandoned(), 0, "and nothing was lost");
}

/// The router's pool is a budget of its own: destinations that are each under their budget, but
/// hold together as much as the pool, gate the faces that feed them, including a face that
/// feeds a destination nothing is held for yet, until the pool is down.
#[test]
fn the_pool_gates_faces_when_destinations_are_each_under_their_budget() {
    let rig = Rig::with_budget(
        true,
        EgressBudget {
            per_destination_bytes: usize::MAX / 2,
            pool_bytes: FILL * message_cost(&filler(0)),
        },
    );
    let second = rig.add_destination(FaceId(4), zid(0xCD), true);

    // Four puts, each to two destinations: eight held, which is the whole pool.
    forward_frame(&rig.fwd, SOURCE, (0..FILL / 2).map(filler).collect());
    assert_eq!(rig.fwd.egress_held(), FILL);
    assert_eq!(rig.fwd.egress_held_bytes(), FILL * message_cost(&filler(0)));
    assert_eq!(
        rig.fwd.egress_gated_faces(),
        1,
        "the face that filled the pool"
    );
    assert!(rig.fwd.read_gate(SOURCE).is_some());
    assert!(
        rig.fwd.read_gate(OTHER_SOURCE).is_none(),
        "a face that has sent nothing is read"
    );

    // With the pool full, another source's message is gated as well: that face adds to what the
    // router holds.
    forward_frame(&rig.fwd, OTHER_SOURCE, vec![filler(99)]);
    assert_eq!(rig.fwd.egress_gated_faces(), 2);

    rig.link.set_full(false);
    second.set_full(false);
    rig.fwd.woken();
    assert!(
        rig.fwd.read_gate(SOURCE).is_none(),
        "released once the pool is given back"
    );
    assert!(rig.fwd.read_gate(OTHER_SOURCE).is_none());
    assert_eq!(rig.fwd.egress_held(), 0);
    assert_eq!(rig.fwd.egress_held_bytes(), 0);
    assert_eq!(rig.fwd.egress_gated_faces(), 0);
}

/// A face gated on two destinations is woken by the pass that takes its last gate away, and not by
/// one before: a pass that drains one of them leaves it gated, and waking it would only have it ask
/// again and wait again (`docs/router-task-per-face.md`, phase 4b).
#[test]
fn a_face_is_woken_by_the_pass_that_takes_its_last_gate_and_not_by_one_before() {
    let rig = Rig::filling(true);
    let second = rig.add_destination(FaceId(4), zid(0xCD), true);
    forward_frame(&rig.fwd, SOURCE, a_destinations_worth());
    let gate = rig.fwd.read_gate(SOURCE).expect("the face is gated");

    rig.link.set_full(false);
    rig.fwd.woken();
    assert!(
        rig.fwd.read_gate(SOURCE).is_some(),
        "the second destination still holds its budget"
    );
    assert!(
        !gate.take(Duration::from_millis(50)),
        "and the face was not woken to ask for nothing"
    );

    second.set_full(false);
    rig.fwd.woken();
    assert!(
        gate.take(Duration::from_secs(1)),
        "the pass that took its last gate woke it"
    );
    assert!(rig.fwd.read_gate(SOURCE).is_none());
}

/// A gated face that leaves wakes whoever waits at its gate, which is its seat's: one that waited on
/// would take the wake meant for the face that comes to the seat next. Turned red by a face that
/// leaves its gate as it was.
#[test]
fn a_gated_face_that_leaves_wakes_its_gate() {
    let rig = Rig::filling(true);
    forward_frame(&rig.fwd, SOURCE, a_destinations_worth());
    let gate = rig.fwd.read_gate(SOURCE).expect("the face is gated");
    rig.fwd.deregister(SOURCE);
    assert!(
        gate.take(Duration::from_secs(1)),
        "the drive that waited is let go"
    );
    assert!(rig.fwd.read_gate(SOURCE).is_none(), "no such face");
}

/// A gate asserted after another face's thread drained the destination it is asserted on is
/// released at once (phase 4b). The gate is asserted from what the queue held when it was let go;
/// a pass that drained the queue in between found no gate to release, and a router that then holds
/// nothing runs no pass that could release it later, so the face would wait for ever. The drain is
/// put in that window here, as a face's thread on another core puts it there by chance.
#[test]
fn a_gate_asserted_after_its_destination_was_drained_is_released_at_once() {
    let rig = Rig::filling(true);
    forward_frame(&rig.fwd, SOURCE, (0..FILL - 1).map(filler).collect());
    assert_eq!(
        rig.fwd.egress_gated_faces(),
        0,
        "one message short of the budget"
    );

    let link = Arc::clone(&rig.link);
    rig.fwd.between_hold_and_gate(Box::new(move |fwd| {
        link.set_full(false);
        fwd.woken();
    }));
    forward_frame(&rig.fwd, SOURCE, vec![filler(FILL)]);
    assert_eq!(
        rig.fwd.egress_held(),
        0,
        "the drain in the window took everything, the message that filled the budget too"
    );
    assert_eq!(
        rig.fwd.egress_gated_faces(),
        0,
        "and the gate asserted after it was released by the face that asserted it"
    );
    assert!(rig.fwd.read_gate(SOURCE).is_none());
}

/// The credit stage is what many faces' tasks reach at once (`docs/router-task-per-face.md`,
/// phase 3), and the handle the capacity report reads it through is read from another thread: both
/// are `Send + Sync`. The proof is the compile.
#[test]
fn the_credit_stage_and_its_view_can_be_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<super::egress::Credit<TestLocks>>();
    shared::<EgressView<TestLocks>>();
    shared::<
        <TestLocks as wz_session_core::plane_lock::LockFamily>::Lock<super::egress::EgressQueue>,
    >();
}

/// A put of the node's own session waits for room without the tables, one that may be dropped as one
/// that may not. The route is made with the tables read, and while a publisher waits inside it (up
/// to `wait_before_close`, or for each fragment of a droppable chain) nothing can take the tables
/// for writing: a face cannot come up, a topology list cannot be taken in, a dial that has
/// completed cannot be registered. Turned red by a `defers` that leaves either put its send
/// inside the route.
#[test]
fn a_local_put_waits_for_room_without_the_tables() {
    for congestion in [CongestionControl::Block, CongestionControl::Drop] {
        a_put_waits_for_room_without_the_tables(congestion);
    }
}

fn a_put_waits_for_room_without_the_tables(congestion: CongestionControl) {
    check(move || {
        let rig = Rig::new(true);
        rig.link.stall_waits();
        let mut options = PublishOptions::put();
        options.qos = Some(QosLevel::DEFAULT.with_congestion(congestion));
        scope(|threads| {
            let publisher = threads.spawn(|| rig.fwd.publish_with("demo/x", b"waited", &options));
            // Until the publisher waits: the clock of a run moves only when every thread does.
            wz_host_sync::sleep_ms(1);
            assert!(
                rig.link.is_waiting(),
                "the publisher never waited for room ({congestion:?})"
            );
            // A write is taken here, as a tick takes one only where a tree is due: one that waits
            // for the publisher is a deadlock.
            drop(rig.fwd.tables.write());
            rig.link.release();
            publisher.join().expect("the put was built");
        });
        assert!(
            rig.link.sent() > rig.baseline,
            "the put left once the link had room: the wait was moved, not dropped ({congestion:?})"
        );
    });
}

/// A link-state message can be probed: the flood a router makes when a face comes up goes out
/// inside its tables, and a send that waits there for a full queue held everything that needs them
/// for as long as it waited (up to 5 s, measured). Sent to a link with no room it stays the
/// caller's and nothing is written; sent to one with room it leaves.
#[test]
fn a_link_state_message_is_probed_and_comes_back_whole_when_there_is_no_room() {
    use wz_session_core::session_actions::Unsent;

    let oam = empty_link_state;

    let full = RoomLink::new(true);
    let actions = client_over(&full, zid(0xCC));
    full.stall_waits();
    let outcome = actions.try_send_network_message_qos(
        &NetworkMessage::Oam(oam()),
        true,
        false,
        Priority::DEFAULT,
    );
    assert!(
        matches!(&outcome, Err(Unsent::NoRoom)),
        "a link-state message that finds no room is the caller's again"
    );
    assert!(
        !full.is_waiting(),
        "the probe asked once and did not wait for room"
    );
    assert_eq!(full.sent(), 0, "nothing was written to a link with no room");

    let open = RoomLink::new(false);
    let actions = client_over(&open, zid(0xCD));
    let outcome = actions.try_send_network_message_qos(
        &NetworkMessage::Oam(oam()),
        true,
        false,
        Priority::DEFAULT,
    );
    assert!(outcome.is_ok(), "a link with room is given the message");
    assert!(open.sent() > 0, "and it was written");
}

/// Phase 5a: a declaration, an interest and the final of a query are probed as a link-state
/// message is. To a link with no room each stays the caller's, with nothing written; to one with
/// room each leaves. Before, each was sent with a wait for room, which is the thread of a face
/// parked. Only a probe answers `NoRoom`, so the answer is the proof that no wait was asked for;
/// the link does not stall a wait here, so that a send that did wait fails the test and does not
/// hang it.
#[test]
fn a_declaration_an_interest_and_a_final_are_probed_and_come_back_whole_when_there_is_no_room() {
    use wz_session_core::interest_build::build_interest_subscribers;
    use wz_session_core::session_actions::Unsent;

    let messages = || {
        let messages = vec![
            NetworkMessage::Declare(Box::new(
                wz_session_core::lent_control::LentDeclaration::Subscriber {
                    id: 9,
                    mapping_id: 0,
                    suffix: Some("demo/x"),
                }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back()
                .expect("declare"),
            )),
            NetworkMessage::Interest(
                build_interest_subscribers(9001, false, true, 0, Some("**")).expect("interest"),
            ),
        ];
        #[cfg(feature = "codec-response-final")]
        let messages = {
            let mut messages = messages;
            messages.push(NetworkMessage::ResponseFinal(
                wz_session_core::response_final_build::build_response_final(7, QosLevel::DEFAULT),
            ));
            messages
        };
        messages
    };
    for message in messages() {
        let kind = format!("{message:?}").chars().take(16).collect::<String>();
        let full = RoomLink::new(true);
        let actions = client_over(&full, zid(0xCC));
        let outcome =
            actions.try_send_network_message_qos(&message, true, false, Priority::Control);
        assert!(
            matches!(&outcome, Err(Unsent::NoRoom)),
            "{kind}: a message that finds no room is the caller's again, got {outcome:?}"
        );
        assert_eq!(full.sent(), 0, "{kind}: nothing was written");
    }
    for message in messages() {
        let open = RoomLink::new(false);
        let actions = client_over(&open, zid(0xCD));
        let outcome =
            actions.try_send_network_message_qos(&message, true, false, Priority::Control);
        assert!(outcome.is_ok(), "a link with room is given the message");
        assert!(open.sent() > 0, "and it was written");
    }
}

/// A put that finds room does not wait at all, and the same put to a link that is full and does
/// not stall (the answer of a probe) is still sent: the deferral is only for what would wait.
#[test]
fn a_blocking_local_put_that_finds_room_leaves_at_once() {
    let rig = Rig::new(false);
    let mut options = PublishOptions::put();
    options.qos = Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block));
    rig.fwd
        .publish_with("demo/x", b"at once", &options)
        .expect("the put was built");
    assert!(
        rig.link.sent() > rig.baseline,
        "a link with room is given the put before the call returns"
    );
}

/// A face of the peer `peer` over a link that has no room and never makes any, its session kept
/// through a put it could not take, that subscribes to `demo/x`.
fn add_blocked_destination(fwd: &RouterForwarder, face: FaceId, peer: Zid) {
    add_blocked(fwd, face, peer, subscribe);
}

/// [`add_blocked_destination`] of a face that `declares` what it says.
fn add_blocked(
    fwd: &RouterForwarder,
    face: FaceId,
    peer: Zid,
    declares: fn(&RouterForwarder, FaceId),
) {
    let link = RoomLink::new(false);
    let mut params = fixture_session_init_params();
    params.tx_queue.expiry_keeps_session = true;
    fwd.register(face, &established_with(link.clone(), peer, params));
    declares(fwd, face);
    link.set_full(true);
}

/// What the links of its destinations made of a put that may not be dropped comes back to the
/// publisher, the sends that waited included: no one else says that one of them never got it.
/// Turned red by `OwedMessage::send` keeping its link's answer to itself, and by the sends that left
/// inside the route left out.
#[test]
fn a_blocking_local_put_tells_what_its_destinations_links_made_of_it() {
    use wz_session_core::send_wire_error::SendWireError;

    let mut options = PublishOptions::put();
    options.qos = Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block));
    let expired = Some(SendWireError::Expired);
    for (open, blocked, took, failed) in [
        (false, false, false, None),
        (true, false, true, None),
        (false, true, false, expired),
        (true, true, true, expired),
    ] {
        let now = Arc::new(LockCell::<TestLocks, _>::new(Duration::ZERO));
        let fwd = RouterForwarder::with_clock_keyed(
            zid(0x01),
            clock_at(now),
            crate::route_cache::TEST_KEYS,
        );
        if blocked {
            add_blocked_destination(&fwd, FaceId(1), zid(0xCC));
        }
        if open {
            fwd.register(FaceId(2), &client_over(&RoomLink::new(false), zid(0xCD)));
            subscribe(&fwd, FaceId(2));
        }
        assert_eq!(
            fwd.publish_with("demo/x", b"told", &options),
            Ok(PublishSends { took, failed }),
            "open {open}, blocked {blocked}"
        );
    }
}

/// The same of a put whose payload lies in shared memory, mapped for each destination as it is
/// routed. Turned red by a put of it no span defers (`local_publish::defers`), whose link's answer no
/// one is told.
#[cfg(all(feature = "transport-shm", target_os = "linux"))]
#[test]
fn a_blocking_local_put_of_shared_memory_tells_what_its_destinations_link_made_of_it() {
    let now = Arc::new(LockCell::<TestLocks, _>::new(Duration::ZERO));
    let fwd =
        RouterForwarder::with_clock_keyed(zid(0x01), clock_at(now), crate::route_cache::TEST_KEYS);
    let mut options = PublishOptions::put();
    options.qos = Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block));
    let mut chunk = wz_shm_host::shm_buffer::IssuedBuffer::alloc(4).expect("a POSIX segment");
    chunk.write(b"told");
    let chunk = Arc::new(chunk);
    let put = || fwd.publish_shm_with("demo/x", chunk.send_handle(), &options);

    fwd.register(FaceId(1), &client_over(&RoomLink::new(false), zid(0xCD)));
    subscribe(&fwd, FaceId(1));
    let sends = put().expect("the put was built");
    assert_eq!((sends.took, sends.failed), (true, None));

    add_blocked_destination(&fwd, FaceId(2), zid(0xCC));
    let sends = put().expect("the put was built");
    let expired = Some(wz_session_core::send_wire_error::SendWireError::Expired);
    assert_eq!((sends.took, sends.failed), (true, expired));
}

/// A put its session's own subscriber makes as it is called is no send of the put it was called
/// for: that one tells what its own destinations' links made of it. Turned red by what a route
/// owes and tells taken once the callbacks ran (`FaceRouter::publishing`).
#[test]
fn a_put_made_in_a_callback_is_no_send_of_the_put_that_called_it() {
    let now = Arc::new(LockCell::<TestLocks, _>::new(Duration::ZERO));
    let fwd = Arc::new(RouterForwarder::with_clock_keyed(
        zid(0x01),
        clock_at(now),
        crate::route_cache::TEST_KEYS,
    ));
    add_blocked_destination(&fwd, FaceId(1), zid(0xCC));
    let mut options = PublishOptions::put();
    options.qos = Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block));
    let (node, inside) = (Arc::downgrade(&fwd), options.clone());
    let called = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&called);
    fwd.register_local_subscriber(
        1,
        "demo/outer",
        Box::new(move |_: &SampleRef<'_>| {
            let node = node.upgrade().expect("the node calls its callback");
            let _ = node.publish_with("demo/x", b"inside", &inside);
            counted.fetch_add(1, Ordering::SeqCst);
        }),
    );
    assert_eq!(
        fwd.publish_with("demo/outer", b"outer", &options),
        Ok(PublishSends::default()),
        "no face heard the outer put"
    );
    assert_eq!(called.load(Ordering::SeqCst), 1);
}

/// The face whose frame is being routed belongs to the call that routes it and to the thread that
/// runs it: another thread that routes another face at the same moment sees its own, a credit stage
/// that is not the one being routed for sees none, and a routing that ends gives back what was being
/// routed before it.
#[test]
fn the_face_being_routed_is_the_threads_own_for_this_credit_stage_and_is_put_back() {
    let credit = super::egress::Credit::<TestLocks>::default();
    let other_credit = super::egress::Credit::<TestLocks>::default();
    assert_eq!(credit.source(), None);
    let outer = credit.routing_from(FaceId(1));
    assert_eq!(credit.source(), Some(FaceId(1)));
    assert_eq!(
        other_credit.source(),
        None,
        "a credit stage that is not the one routed for has no face being routed"
    );
    {
        let _inner = credit.routing_from(FaceId(2));
        assert_eq!(credit.source(), Some(FaceId(2)));
    }
    assert_eq!(
        credit.source(),
        Some(FaceId(1)),
        "the routing that ended gave back the one it interrupted"
    );

    drop(outer);
    assert_eq!(credit.source(), None);

    check(|| {
        let credit = super::egress::Credit::<TestLocks>::default();
        let routes_its_own = |face: FaceId| {
            assert_eq!(credit.source(), None, "this thread routes nothing yet");
            let _mine = credit.routing_from(face);
            switch_point();
            assert_eq!(
                credit.source(),
                Some(face),
                "the face another thread is routing is not this thread's"
            );
        };
        scope(|threads| {
            threads.spawn(|| routes_its_own(FaceId(9)));
            routes_its_own(FaceId(1));
        });
    });
}
