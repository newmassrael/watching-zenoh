// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router's egress over this engine's real outbound queue: its room answer, its notice and
//! its frames are the queue's, with nothing standing in for the writer. The router is reached
//! only as the accept loop reaches it, through [`FaceForwarder`].

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::owned_declare::build_declare_subscriber;
use wz_routing_graph::Zid;
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome, RoomAnswer, RoomWait};
use wz_session_core::metadata::PushMetadata;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::push_build::build_push_literal_with_meta;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::sample::QosLevel;

use crate::accept_loop::{FaceForwarder, FaceId};
use crate::router_forward::{router_clock, TokioRouter};
use crate::session_glue::SessionLinkActions;
use crate::test_fixtures::{established_actions, recording_driver};
use crate::Reliability;
use wz_runtime_tokio_test_support::fixture_session_init_params;

const SOURCE: FaceId = FaceId(1);
const DEST: FaceId = FaceId(2);

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// A client face over `driver`, whose remote peer is `peer`, established: a session refuses a
/// data send before its handshake completes, so what the router forwards reaches the link only
/// once it is.
fn established_face(
    driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
    peer: Zid,
) -> Arc<SessionLinkActions> {
    let actions = established_actions(driver, fixture_session_init_params());
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(peer.as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(0b10));
    actions
}

/// A client face whose link takes everything, the source of the puts.
fn quiet_client(peer: Zid) -> Arc<SessionLinkActions> {
    established_face(recording_driver(), peer)
}

/// Route `messages` as one reliable frame `face` received, lent through the face's read as the
/// accept loop lends a frame's records.
fn forward_frame(fwd: &TokioRouter, face: FaceId, messages: Vec<NetworkMessage>) {
    let batch: Vec<u8> = messages
        .iter()
        .flat_map(|message| {
            message
                .encode_to_vec()
                .expect("a message a test writes encodes")
        })
        .collect();
    let mut host = |_: IterationEvent<'_, '_>| {};
    FaceForwarder::read_unit(fwd, face, &mut host, &mut |hand| {
        wz_session_core::driver_loop::lend_batch(
            wz_session_core::ext_admit::ChainRules::BUILD,
            &batch,
            true,
            0,
            Priority::DEFAULT,
            hand,
        )
        .expect("the frame walks");
    });
}

/// A Put under `demo/x` that may not be dropped: the kind of message the router holds.
fn blocking_put(payload: &[u8]) -> NetworkMessage {
    let meta = PushMetadata {
        qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block)),
        ..PushMetadata::default()
    };
    NetworkMessage::Push(Box::new(
        build_push_literal_with_meta("demo/x", payload, &meta).expect("build push"),
    ))
}

/// A link over a REAL outbound queue, the one every unicast driver of the runtime writes
/// through: its room answer, its notice and its frames are the queue's.
struct QueueLink {
    tx: super::OutboundTx,
}

impl BoxedLinkDriver for QueueLink {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        match self.tx.send(Priority::DEFAULT, bytes.to_vec()) {
            Ok(()) => LinkSendOutcome::Sent,
            Err(_) => LinkSendOutcome::Dropped(wz_session_core::link::LinkDropCause::WriterGone),
        }
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
    fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> RoomAnswer {
        self.tx.link_room(priority, wait)
    }
    fn watch_room(&self, waker: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.tx.watch_room(waker)
    }
}

/// A router whose one destination is a session over a real queue of two batches of 65 535 bytes
/// in every lane, and the queue's reading end. The destination is returned to be kept alive: the
/// router holds a face by reference.
fn router_over_a_queue() -> (TokioRouter, impl Sized, super::OutboundRx) {
    let (tx, mut rx) = super::outbound_channel_with_capacity([2; Priority::NUM], 65_535);
    let link = Arc::new(QueueLink { tx });
    let dest = established_face(link, zid(0xCC));
    let fwd = TokioRouter::with_clock(zid(0x01), router_clock());
    fwd.register(SOURCE, &quiet_client(zid(0xAA)));
    fwd.register(DEST, &dest);
    forward_frame(
        &fwd,
        DEST,
        vec![NetworkMessage::Declare(Box::new(
            build_declare_subscriber(
                wz_session_core::policy::DeclareQosExt::Stamped,
                7,
                0,
                Some("demo/x"),
            )
            .expect("declare subscriber"),
        ))],
    );
    while rx.try_recv().is_some() {}
    (fwd, dest, rx)
}

/// A message that is a chain of fragments the lane can hold is not waited for when the lane is
/// full: the router holds it, as it holds a message that is one frame, and goes on.
///
/// Only a chain the lane can NEVER hold has to be sent waiting (the test below). A router that
/// sent every chain waiting would stop its one loop for as long as a stopped subscriber took to
/// be closed, which is what holding messages back exists to prevent.
#[test]
fn a_chain_the_lane_can_hold_is_held_and_not_waited_for_when_the_lane_is_full() {
    // Two fragments of one message: the first of 65 535 bytes and the second the rest. The lane
    // holds two batches, so the first message goes in whole, and the second finds the lane full
    // at its second fragment.
    const PAYLOAD: usize = 100_000;
    let (fwd, _dest, _rx) = router_over_a_queue();
    let started = Instant::now();
    forward_frame(&fwd, SOURCE, vec![blocking_put(&vec![0x5A; PAYLOAD])]);
    assert_eq!(fwd.egress_held(), 0, "the first chain fits the empty lane");
    forward_frame(&fwd, SOURCE, vec![blocking_put(&vec![0x5A; PAYLOAD])]);
    assert_eq!(
        fwd.egress_held(),
        1,
        "the second chain finds the lane full and is held"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the router did not wait for room: {:?}",
        started.elapsed()
    );
}

/// A message that is a chain of fragments, longer than the lane that carries it, is delivered
/// whole through a real queue whose writer takes what is there between the router's tries.
///
/// A chain is wire-atomic: it cannot be put down half way and picked up again, because the peer
/// has to be told to drop what it staged. A router that tried each fragment without waiting would
/// put two fragments in a lane of two batches, find it full at the third, abandon the chain and
/// try the whole message again at the next notice, for ever: every try gets as far as the lane is
/// deep and no further. The router has to leave a message that is a chain to the send that waits
/// for room under the chain's own lock, as it did before it held anything back.
#[test]
#[cfg_attr(
    miri,
    ignore = "the threads contend on parking_lot's lock, whose word lock keeps a queue pointer in an integer, which strict provenance refuses"
)]
fn a_message_longer_than_the_lane_is_delivered_whole_through_a_real_queue() {
    use wz_session_core::put_payload::payload_len;
    const PAYLOAD: usize = 600_000;
    let (fwd, _dest, mut rx) = router_over_a_queue();

    // The link's writer is a thread of its own, as it is in the runtime: a send that waits for
    // room waits for it, and a test that drained on the thread that sends would wait out the
    // deadline for a writer that is itself. It is SLOWER than the sender, as a socket is slower
    // than a memory copy: a writer that kept up would take every fragment as it was queued, and
    // a sender that never waits would then get a chain through by luck.
    let written = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let (written, stop) = (Arc::clone(&written), Arc::clone(&stop));
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match rx.try_recv() {
                    Some(frame) => {
                        written.fetch_add(frame.len(), Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    None => std::thread::yield_now(),
                }
            }
            while let Some(frame) = rx.try_recv() {
                written.fetch_add(frame.len(), Ordering::SeqCst);
            }
        })
    };

    let message = blocking_put(&vec![0x5A; PAYLOAD]);
    let NetworkMessage::Push(push) = &message else {
        unreachable!("built as a Push");
    };
    let wz_session_core::wire::PushOwnedVariant::CodecZenohMsgPut(put) = &push.body else {
        unreachable!("built as a Put");
    };
    assert_eq!(
        payload_len(put),
        PAYLOAD,
        "the case under test is a long message"
    );
    forward_frame(&fwd, SOURCE, vec![message]);

    // The router is told as its loop is, and tries what it holds, until the writer has taken the
    // message or a generous time is up. A router that gets nowhere gets nowhere however long.
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10)
        && !(fwd.egress_held() == 0 && written.load(Ordering::SeqCst) >= PAYLOAD)
    {
        fwd.woken();
        std::thread::yield_now();
    }
    stop.store(true, Ordering::SeqCst);
    writer.join().expect("the writer thread");
    let written = written.load(Ordering::SeqCst);
    assert_eq!(fwd.egress_held(), 0, "nothing is left held");
    assert!(
        (PAYLOAD..2 * PAYLOAD).contains(&written),
        "the message arrived once, in {written} bytes of frames for a payload of {PAYLOAD}: a chain \
         that is begun and abandoned and begun again writes the same fragments many times over"
    );
}

/// The whole path, with nothing standing in for the writer's queue: a message that finds the
/// queue full is held, the queue's writer taking a frame is what tells the router, and the router
/// then sends what it held, in the queue.
#[tokio::test(flavor = "current_thread")]
async fn a_real_write_queue_tells_the_router_when_its_writer_makes_room() {
    // A lane that holds one frame: any frame fills it.
    let (tx, mut rx) = super::outbound_channel_with_capacity([1; Priority::NUM], 4);
    let link = Arc::new(QueueLink { tx });
    let dest = established_face(link, zid(0xCC));
    let fwd = TokioRouter::with_clock(zid(0x01), router_clock());
    fwd.register(SOURCE, &quiet_client(zid(0xAA)));
    fwd.register(DEST, &dest);
    forward_frame(
        &fwd,
        DEST,
        vec![NetworkMessage::Declare(Box::new(
            build_declare_subscriber(
                wz_session_core::policy::DeclareQosExt::Stamped,
                7,
                0,
                Some("demo/x"),
            )
            .expect("declare subscriber"),
        ))],
    );
    // Whatever the router said to the destination while it was set up is read off the queue,
    // so that what follows is the puts.
    while rx.try_recv().is_some() {}

    forward_frame(&fwd, SOURCE, vec![blocking_put(b"first-put")]);
    forward_frame(&fwd, SOURCE, vec![blocking_put(b"second-put")]);
    assert_eq!(
        fwd.egress_held(),
        1,
        "the first fills the queue and the second is held"
    );
    let loop_wake = fwd.wake_signal().expect("the router asks to be woken");
    // The permit raised when the second was held, which the link did not give.
    tokio::time::timeout(Duration::from_secs(1), loop_wake.notified())
        .await
        .expect("holding woke the loop once");

    // The writer takes the first frame, and asks for the next: that is room.
    assert!(rx.try_recv().is_some(), "the writer takes the first put");
    assert!(rx.try_recv().is_none(), "and finds nothing more queued");
    tokio::time::timeout(Duration::from_secs(1), loop_wake.notified())
        .await
        .expect("the queue told the router, with nothing but its own notice");

    fwd.woken();
    assert_eq!(fwd.egress_held(), 0, "what was held left");
    let frame = rx.try_recv().expect("the held put is in the queue now");
    assert!(
        frame
            .windows(b"second-put".len())
            .any(|w| w == b"second-put"),
        "and it is the second put"
    );
}
