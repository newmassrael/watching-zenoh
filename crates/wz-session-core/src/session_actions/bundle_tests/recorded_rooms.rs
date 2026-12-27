// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session asks its link's room for and what it does with the answer, read off a link that
//! answers each ask as the test scripts it: the wait a send asks with, what the fragments of a
//! chain leave of its one deadline, the run of expiries that closes a kept session, the slot of a
//! block-first message, and the queue an established session shapes.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::Mutex;

use super::{params, PlainRuntime, SessionLinkActions, StillClock};
use crate::link::{BoxedLinkDriver, CloseWait, LinkRoom, LinkSendOutcome, RoomAnswer, RoomWait};
use crate::metadata::PushMetadata;
use crate::qos::{CongestionControl, Priority};
use crate::reliability::Reliability;
use crate::sample::QosLevel;
use crate::send_wire_error::SendWireError;
use crate::session_init_params::{SessionInitParams, WAIT_BEFORE_CLOSE_US};

type Session = Arc<SessionLinkActions<PlainRuntime, StillClock>>;

/// What a session did with the slot of a block-first message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Asked(Priority, u64),
    GivenBack(Priority),
}

/// A link that answers each ask for room by the next answer of its script, one of no room after
/// the whole wait it was asked with, and has room once the script ran out.
#[derive(Default)]
struct AskedLink {
    script: Mutex<VecDeque<RoomAnswer>>,
    asked: Mutex<Vec<RoomWait>>,
    frames: Mutex<Vec<Vec<u8>>>,
    /// Whether the slot of a block-first message stays taken.
    slot_taken: bool,
    slots: Mutex<Vec<Slot>>,
}

impl AskedLink {
    fn scripted(script: impl IntoIterator<Item = RoomAnswer>) -> Self {
        Self {
            script: Mutex::new(script.into_iter().collect()),
            ..Self::default()
        }
    }

    fn asked(&self) -> Vec<RoomWait> {
        self.asked.lock().expect("no ask panicked").clone()
    }

    fn frames(&self) -> usize {
        self.frames.lock().expect("no send panicked").len()
    }

    fn slots(&self) -> Vec<Slot> {
        self.slots.lock().expect("no slot panicked").clone()
    }
}

impl BoxedLinkDriver for AskedLink {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        self.frames
            .lock()
            .expect("no send panicked")
            .push(bytes.to_vec());
        LinkSendOutcome::Sent
    }

    fn wait_for_room(&self, _priority: Priority, wait: RoomWait) -> RoomAnswer {
        self.asked.lock().expect("no ask panicked").push(wait);
        let next = self.script.lock().expect("no ask panicked").pop_front();
        let mut answer = next.unwrap_or(RoomAnswer::at_once(LinkRoom::Free));
        if answer.room == LinkRoom::Congested {
            answer.waited_us = wait.wait_us();
        }
        answer
    }

    fn block_first_acquire(&self, priority: Priority, wait_us: u64) -> bool {
        self.slots
            .lock()
            .expect("no slot panicked")
            .push(Slot::Asked(priority, wait_us));
        !self.slot_taken
    }

    fn block_first_release(&self, priority: Priority) {
        self.slots
            .lock()
            .expect("no slot panicked")
            .push(Slot::GivenBack(priority));
    }

    fn open_blocking(&self) {}

    fn close(&self, _: CloseWait) {}
}

/// An established session of `params` over `link`, and the link.
fn session(link: AskedLink, params: SessionInitParams) -> (Session, Arc<AskedLink>) {
    let link = Arc::new(link);
    let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
        link.clone(),
        params,
        StillClock,
    )
    .expect("the heap has room");
    actions.enter_established();
    (actions, link)
}

/// The parameters of a session whose blocking messages wait their total wait alone.
fn waiting() -> SessionInitParams {
    let mut params = params();
    params.tx_queue.no_progress_us = None;
    params
}

fn put(actions: &Session, control: CongestionControl, len: usize) -> Result<(), SendWireError> {
    let meta = PushMetadata {
        qos: Some(QosLevel::DEFAULT.with_congestion(control)),
        ..PushMetadata::default()
    };
    actions.send_push_with_meta_literal("home/room", &alloc::vec![0x5a; len], true, &meta)
}

/// A message that may be dropped asks for the wait its queue states for a drop, and one that may
/// not for its queue's `wait_before_close` where the lease leaves the link's KeepAlive that much,
/// and for what the lease leaves where it is less. Turned red by a wait read off the build's
/// default and not the session's queue, or by one that reads the queue or the lease alone.
#[test]
fn a_send_asks_with_the_wait_its_queue_states_within_what_the_lease_leaves() {
    for (lease_ms, close_us, bound_by_lease) in [
        (10_000, WAIT_BEFORE_CLOSE_US, true),
        (60_000, WAIT_BEFORE_CLOSE_US, false),
        (10_000, 4_242, false),
    ] {
        let mut params = waiting();
        params.lease_ms = lease_ms;
        params.tx_queue.wait_before_drop_us = 42;
        params.tx_queue.wait_before_close_us = close_us;
        let (actions, link) = session(AskedLink::default(), params);
        let left_us = actions.lease_left_us();
        assert_eq!(left_us < close_us, bound_by_lease, "CONTROL");
        for control in [CongestionControl::Drop, CongestionControl::Block] {
            assert_eq!(put(&actions, control, 1), Ok(()));
        }
        let wait_us = close_us.min(left_us);
        assert_eq!(
            link.asked(),
            [RoomWait::Drop { wait_us: 42 }, RoomWait::Block { wait_us }],
            "a lease of {lease_ms} ms, {close_us} us stated"
        );
    }
}

/// The fragments of a chain ask for room under the one deadline of their message, less what the
/// asks before them waited: a droppable message's grows by an increment that doubles with each
/// fragment out, as upstream's `WaitTime::advance` extends it, and a blocking one's by none, so
/// that a chain whose room runs out closes a session its expiry closes. Turned red by a deadline
/// made anew for each fragment, or one a wait takes nothing off.
#[cfg(feature = "transport-fragmentation")]
#[test]
fn the_fragments_of_a_chain_ask_under_the_one_deadline_of_their_message() {
    let waited = |waited_us| RoomAnswer {
        room: LinkRoom::Free,
        waited_us,
    };
    let chained = |script: Vec<RoomAnswer>, control| {
        let mut params = waiting();
        params.batch_size = 64;
        params.tx_queue.wait_before_drop_us = 1_000;
        params.tx_queue.expiry_keeps_session = false;
        let (actions, link) = session(AskedLink::scripted(script), params);
        assert_eq!(put(&actions, control, 300), Ok(()));
        (actions, link)
    };

    let (actions, link) = chained(alloc::vec![waited(400)], CongestionControl::Drop);
    let asked = link.asked();
    assert!(asked.len() >= 4, "a chain: {asked:?}");
    assert_eq!(asked.len(), link.frames(), "one ask for each fragment");
    assert!(asked.iter().all(|wait| wait.is_droppable()));
    let waits: Vec<u64> = asked.iter().take(4).map(|wait| wait.wait_us()).collect();
    assert_eq!(waits, [1_000, 2_600, 6_600, 14_600]);
    assert!(!actions.take_congestion_close());

    let script = alloc::vec![
        waited(1_000),
        waited(2_000),
        RoomAnswer::at_once(LinkRoom::Congested),
    ];
    let (actions, link) = chained(script, CongestionControl::Block);
    let whole = actions.lease_left_us().min(WAIT_BEFORE_CLOSE_US);
    let asks = [0, 1_000, 3_000].map(|spent| RoomWait::Block {
        wait_us: whole - spent,
    });
    assert_eq!(link.asked(), asks);
    assert!(actions.take_congestion_close(), "and its expiry closes");
}

/// A session its expiries keep is closed by the run of them its snapshot's `TX_EXPIRY_CLOSE_AFTER`
/// states, which a message with room ends, and by none where it states no count; the sender of
/// each message is told its expiry. Turned red by a run no push ends, a run that closes one
/// expiry late, or an expiry answered as sent. A build whose domain of the limit is one value
/// refuses the statement.
#[cfg(feature = "tx-expiry-run")]
#[test]
fn a_kept_session_closes_at_the_run_of_expiries_its_snapshot_states() {
    use crate::limit_binding::Quota;
    let (full, free) = (LinkRoom::Congested, LinkRoom::Free);
    for (count, closes) in [(Quota::at_most(2), true), (Quota::UNBOUNDED, false)] {
        let mut params = waiting();
        params.tx_queue.expiry_keeps_session = true;
        if let Err(refused) = params.limits.select_tx_expiry_close_after(count) {
            assert!(refused.domain.is_singleton(), "{}", refused.limit);
            continue;
        }
        let rooms = [full, free, full, full];
        let script = rooms.map(RoomAnswer::at_once);
        let (actions, link) = session(AskedLink::scripted(script), params);
        for (at, room) in rooms.into_iter().enumerate() {
            let answer = put(&actions, CongestionControl::Block, 1);
            let expired = room == LinkRoom::Congested;
            let told = if expired {
                Err(SendWireError::Expired)
            } else {
                Ok(())
            };
            assert_eq!(answer, told, "message {at}");
            let last = at + 1 == rooms.len();
            assert_eq!(
                actions.take_congestion_close(),
                closes && last,
                "message {at}"
            );
        }
        assert_eq!(link.frames(), 1, "the one message that found room");
    }
}

/// A block-first message takes the slot of its own priority within `wait_before_drop` and is
/// handed off: its sender asks its link for no room, the hand-off's push waits as a blocking
/// message does and gives the slot back, and a message whose slot stays taken is a drop that closes
/// nothing. Every message is scheduled so, a query's `Final` as a put. The CONTROL is a blocking
/// put, which asks for no slot and leaves in its call. Turned red by a sender that pushes the
/// message itself, a slot asked at another priority, or one not given back.
#[test]
fn a_block_first_message_leaves_by_the_hand_off_under_its_slot() {
    type Send = fn(&Session, QosLevel);
    let sends: &[Send] = &[
        |actions, qos| {
            let meta = PushMetadata {
                qos: Some(qos),
                ..PushMetadata::default()
            };
            let sent = actions.send_push_with_meta_literal("home/room", b"v", true, &meta);
            assert_eq!(sent, Ok(()));
        },
        #[cfg(feature = "codec-response-final")]
        |actions, qos| actions.send_response_final(9, qos),
    ];
    let band = Priority::InteractiveHigh;
    let first = QosLevel::DEFAULT
        .with_congestion(CongestionControl::BlockFirst)
        .with_priority(band);
    for (send, slot_taken) in sends.iter().flat_map(|send| [(send, false), (send, true)]) {
        let mut params = waiting();
        params.tx_queue.wait_before_drop_us = 42;
        params.tx_queue.wait_before_close_us = 4_242;
        let link = AskedLink {
            slot_taken,
            ..AskedLink::default()
        };
        let (actions, link) = session(link, params);
        let jobs = Arc::new(Mutex::new(Vec::new()));
        let handed = Arc::clone(&jobs);
        actions.install_block_first_handoff(alloc::boxed::Box::new(move |job| {
            handed.lock().expect("no hand-off panicked").push(job);
        }));

        send(&actions, first);
        assert_eq!(link.slots(), [Slot::Asked(band, 42)]);
        assert!(link.asked().is_empty(), "the sender asks for no room");
        assert_eq!(link.frames(), 0, "and pushes nothing");
        let job = jobs.lock().expect("no hand-off panicked").pop();
        assert_eq!(job.is_none(), slot_taken);
        let Some(job) = job else {
            assert!(!actions.take_congestion_close(), "a drop closes nothing");
            continue;
        };
        actions.run_block_first_job(job);
        assert_eq!(link.asked(), [RoomWait::Block { wait_us: 4_242 }]);
        assert_eq!(link.frames(), 1);
        assert_eq!(
            link.slots(),
            [Slot::Asked(band, 42), Slot::GivenBack(band)],
            "given back once pushed"
        );
    }

    let (actions, link) = session(AskedLink::default(), waiting());
    assert_eq!(put(&actions, CongestionControl::Block, 1), Ok(()));
    assert!(link.slots().is_empty(), "CONTROL: a blocking put");
    assert_eq!(link.frames(), 1);
}

/// The queue an established link is told has a lane for each priority where the handshake
/// settled QoS and one lane where the peer did not offer it, of the sizes the session's queue
/// states. Turned red by a shape that reads the session's own offer, or the build's sizes.
#[cfg(feature = "transport-qos")]
#[test]
fn an_established_queue_has_a_lane_for_each_priority_where_both_sides_offer_qos() {
    for peer_offers in [false, true] {
        let mut params = waiting();
        params.tx_queue.sizes[usize::from(Priority::RealTime.wire_byte())] = 7;
        let sizes = params.tx_queue.sizes;
        let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
            Arc::new(AskedLink::default()),
            params,
            StillClock,
        )
        .expect("the heap has room");
        assert!(actions.set_qos_offer(true), "the offer applies");
        actions.negotiate_qos_against_peer(peer_offers);
        actions.enter_established();
        let shape = actions.tx_queue_shape();
        assert_eq!((shape.qos, shape.sizes), (peer_offers, sizes));
    }
}
