// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a router's fan-out is written: by each destination's own writer, in batches, and never
//! on the thread that routes it (`docs/router-fanout-cost.md`, row 1).
//!
//! Each face is a session over the production stream driver and its queue, wired as a TCP face
//! is (`crate::link_pipeline::wire_tcp_stream_with_lowlatency`), with the two ways the queue puts
//! bytes on the link replaced by recorders: the sender's own write ([`InlineWrite`]) and the
//! write half of the face's writer task.

use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use crate::owned_declare::build_declare_subscriber;
use tokio::io::AsyncWrite;
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::link::LinkSubject;
use wz_session_core::metadata::PushMetadata;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::push_build::build_push_literal_with_meta;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::sample::QosLevel;

use crate::accept_loop::{FaceForwarder, FaceId};
use crate::router_forward::{router_clock, TokioRouter};
use crate::session_glue::SessionLinkActions;
use crate::stream_link::{stream_outbound_channel, writer_task, StreamWriteDriver};
use crate::writer_queue::{InlineWrite, OutboundRx, WriterHandle};
use wz_routing_graph::{WhatAmI, Zid};

/// The payload of every put, counted in what reaches a link to tell how many puts did.
const MARK: &[u8] = b"fan-out-burst-put";

const PUBLISHER: FaceId = FaceId(1);

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// How many puts `bytes` carry.
fn puts_in(bytes: &[u8]) -> usize {
    bytes.windows(MARK.len()).filter(|w| *w == MARK).count()
}

/// The sender's own write on a face's link: what it was asked to write, from whichever thread.
#[derive(Default)]
struct SenderWrite {
    writes: AtomicUsize,
    bytes: Mutex<Vec<u8>>,
}

impl SenderWrite {
    fn writes(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }

    fn puts(&self) -> usize {
        puts_in(&self.bytes.lock().expect("sender bytes"))
    }
}

impl InlineWrite for SenderWrite {
    fn try_write(&self, buf: &[u8]) -> io::Result<usize> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.bytes
            .lock()
            .expect("sender bytes")
            .extend_from_slice(buf);
        Ok(buf.len())
    }
}

/// What a face's writer wrote: how many writes, and the bytes.
#[derive(Default)]
struct Wire {
    writes: AtomicUsize,
    bytes: Mutex<Vec<u8>>,
}

impl Wire {
    fn writes(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }

    fn puts(&self) -> usize {
        puts_in(&self.bytes.lock().expect("wire bytes"))
    }
}

/// The write half a face's writer task writes to.
struct WriteHalf(Arc<Wire>);

impl AsyncWrite for WriteHalf {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.0.writes.fetch_add(1, Ordering::SeqCst);
        self.0
            .bytes
            .lock()
            .expect("wire bytes")
            .extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// A session of a client `peer` over a stream driver and its queue, whose sender's own write
/// is `sender`, and the reading end of the queue.
fn face_over(sender: &Arc<SenderWrite>, peer: Zid) -> (Arc<SessionLinkActions>, OutboundRx) {
    let (tx, rx) = stream_outbound_channel();
    tx.set_inline_write(sender.clone());
    let driver = Arc::new(StreamWriteDriver::new(
        tx,
        Arc::new(AtomicBool::new(false)),
        LinkSubject::UNKNOWN,
        None,
    ));
    let actions = crate::test_fixtures::established_actions(
        driver,
        wz_runtime_tokio_test_support::fixture_session_init_params(),
    );
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(peer.as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(0b10));
    (actions, rx)
}

/// The writer task of a face over `rx`, on `rt`; what it writes is recorded in the wire
/// returned. The handle keeps the queue open while it is held.
fn writer_of(rt: &tokio::runtime::Runtime, rx: OutboundRx) -> (Arc<Wire>, WriterHandle) {
    let wire = Arc::new(Wire::default());
    let half = WriteHalf(Arc::clone(&wire));
    let writer = WriterHandle::spawn_on(rt.handle().clone(), rx, move |queue| {
        writer_task(half, queue)
    });
    (wire, writer)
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

/// A put that may not be dropped, as the throughput publisher of the router cells sends.
fn blocking_put() -> NetworkMessage {
    let meta = PushMetadata {
        qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block)),
        ..PushMetadata::default()
    };
    NetworkMessage::Push(Box::new(
        build_push_literal_with_meta("demo/x", MARK, &meta).expect("build push"),
    ))
}

/// Sixteen client faces subscribed and one publishing, and a burst of puts routed on this
/// thread. The routing thread writes to none of the faces: every put reaches each subscriber's
/// link through that face's writer, and a subscriber is written far fewer times than it is sent
/// puts, because its writer takes what was staged for it at once.
///
/// The writers run on a runtime of this thread, and so only once the burst is routed and the test
/// turns it. The routing thread is then the first to reach every quiet link, so a router that let a
/// sender write its own message wrote there, and a writer cannot take the puts one by one by
/// keeping pace with it.
#[test]
fn a_router_fan_out_is_written_by_the_faces_writers_and_not_by_the_routing_thread() {
    const SUBSCRIBERS: usize = 16;
    const BURST: usize = 64;
    // Every writer is ready from its first turn and writes until its queue is empty: a turn is
    // more than each needs, and the rest are for one that yields between its writes.
    const TURNS: usize = BURST;
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let sender = Arc::new(SenderWrite::default());
    let fwd = TokioRouter::with_clock(zid(0x01), router_clock());

    // Every session and writer stays alive to the end: a writer's handle dropped seals its queue.
    let mut held = Vec::new();
    let (publisher, rx) = face_over(&sender, zid(0xAA));
    let (_, writer) = writer_of(&rt, rx);
    fwd.register(PUBLISHER, &publisher);
    held.push((publisher, writer));

    let mut wires = Vec::new();
    for i in 0..SUBSCRIBERS {
        let (actions, rx) = face_over(&sender, zid(0xB0 + i as u8));
        let (wire, writer) = writer_of(&rt, rx);
        let face = FaceId(100 + i as u64);
        fwd.register(face, &actions);
        forward_frame(
            &fwd,
            face,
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
        wires.push(wire);
        held.push((actions, writer));
    }

    for _ in 0..BURST {
        forward_frame(&fwd, PUBLISHER, vec![blocking_put()]);
    }
    assert!(
        wires.iter().all(|wire| wire.writes() == 0),
        "CONTROL: no writer ran beside the routing thread"
    );
    rt.block_on(async {
        for _ in 0..TURNS {
            tokio::task::yield_now().await;
        }
    });

    assert_eq!(
        sender.writes(),
        0,
        "the routing thread wrote to a face's link itself"
    );
    for (i, wire) in wires.iter().enumerate() {
        assert_eq!(
            wire.puts(),
            BURST,
            "subscriber {i} was written each put once"
        );
        assert!(
            wire.writes() * 8 <= BURST,
            "subscriber {i} took {} writes for {BURST} puts: its writer did not batch them",
            wire.writes()
        );
    }
    drop(held);
}

/// The rule the fan-out rests on, by the role of the node: a router takes the sender's own
/// write from each face it holds, and a peer or a client node leaves it, so that a lone put on
/// a quiet link, which is what that write is for, is written by the thread that sends it.
#[test]
fn only_a_router_takes_the_senders_own_write_from_the_faces_it_holds() {
    for (role, mode, written_by_sender) in [
        ("router", WhatAmI::Router, false),
        ("peer", WhatAmI::Peer, true),
        ("client", WhatAmI::Client, true),
    ] {
        let sender = Arc::new(SenderWrite::default());
        let (actions, mut rx) = face_over(&sender, zid(0xB0));
        let fwd = TokioRouter::for_node_with_clock(
            mode,
            zid(0x01),
            router_clock(),
            wz_node_time::node_clock::TimestampingEnabled::default(),
            &wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::Zenoh,
            ),
            &wz_session_core::limits::RuntimeLimits::BUILD,
        );
        // The node holds the face as it holds every face it is given; what it tells the face
        // as it does is no put, and is read off before the put is sent.
        fwd.register(FaceId(1), &actions);
        while rx.try_recv().is_some() {}
        let before = sender.writes();

        actions
            .send_push_literal("demo/x", MARK, true)
            .expect("push");

        if written_by_sender {
            assert_eq!(
                sender.writes() - before,
                1,
                "{role}: the sender wrote its put"
            );
            assert_eq!(sender.puts(), 1, "{role}: the write carried the put");
            assert!(rx.try_recv().is_none(), "{role}: nothing is left");
        } else {
            assert_eq!(sender.writes(), before, "{role}: the sender wrote nothing");
            assert!(
                rx.try_recv().is_none(),
                "{role}: the put waits for the writer's flush"
            );
            let _ = actions.flush_staged();
            let frame = rx
                .try_recv()
                .expect("the writer's flush hands the put over");
            assert_eq!(puts_in(&frame), 1, "{role}: the frame carries the put");
        }
    }
}
