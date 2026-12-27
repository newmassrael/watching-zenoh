// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![cfg(feature = "routing-router-hat")]

//! What a fan-out costs the router when its destinations' links have no room: a Put that may not
//! be dropped, from one face, routed to `K` subscribed faces whose outbound queues are full, so
//! that the router holds it for every one of them; and then what sending what it held costs once
//! the queues are read. The twin of `router_hot_path_cost.rs`, which counts the path where every
//! link has room.
//!
//! A publisher that puts as fast as it can to subscribers slower than the router keeps the
//! destinations' queues full, so this is the path such a fan-out runs on, and not the uncongested
//! one: once a destination holds one message, every later message to it is held behind it until
//! the router's pass offers it room (`egress.rs`). Upstream's router has no such path: the
//! receive task that routes the Put waits on the full destination's queue, and nothing is copied
//! or queued beside the batch (`io/zenoh-transport/src/common/pipeline.rs` @
//! `if !deadline.wait(&self.s_ref)? {`).
//!
//! Counted, as the hot path is, in heap allocations and the bytes they ask for, which are the same
//! on every host and every run; the time of a forward is not read here. The link's own copy of
//! each frame it is handed is taken out of the figures (one allocation of the frame's length,
//! counted where the link makes it), so what remains is the router's and its sessions'.
//!
//! The test is a record, as the hot path's is: each case asserts the exact figures of
//! [`BUDGET`], so a change to the held path reads as a red test that names the new figure, and a
//! figure that fell is recorded in the commit that earned it. On a host that lets `perf` count,
//! or under `valgrind --tool=callgrind`, the instructions of the same cases:
//!
//! ```text
//! cargo test --release -p wz-runtime-tokio --features routing-router-hat --no-run \
//!     --test router_congested_fanout_cost
//! WZ_CONGESTED_N=0   perf stat -e instructions:u <that binary> --exact congested_fan_out_cost
//! WZ_CONGESTED_N=400 perf stat -e instructions:u <that binary> --exact congested_fan_out_cost
//! ```
//!
//! (The difference of the two counts over `WZ_CONGESTED_N`, both cases at once, is the
//! instruction cost of holding and then sending one Put to each case's subscribers.)

use wz_test_panics as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_runtime_tokio::accept_loop::{FaceForwarder, FaceId};
use wz_runtime_tokio::owned_declare::build_declare_subscriber;
use wz_runtime_tokio::router_forward::{router_clock, TokioRouter};
use wz_runtime_tokio::routing_policy::Zid;
use wz_runtime_tokio::session_glue::{
    BoxedLinkDriver, HostSink, IterationEvent, LinkSendOutcome, SessionLinkActions,
};
use wz_runtime_tokio::writer_queue::{outbound_channel_with_capacity, OutboundRx, OutboundTx};
use wz_runtime_tokio::Reliability;
use wz_runtime_tokio_test_support::{established_session_actions, fixture_session_init_params};
use wz_session_core::link::{RoomAnswer, RoomWait};
use wz_session_core::metadata::PushMetadata;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::push_build::build_push_literal_with_meta;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::sample::QosLevel;

/// The system allocator, counting what it is asked for.
struct Counting;

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every method defers to `System` with the arguments it was given; the counters are atomics.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        System.alloc_zeroed(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(new_size, Ordering::Relaxed);
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The allocations and bytes asked for so far.
fn counted() -> (usize, usize) {
    (
        ALLOCATIONS.load(Ordering::Relaxed),
        BYTES.load(Ordering::Relaxed),
    )
}

/// A link with room for everything that keeps nothing: the publisher's, which is sent nothing
/// the cases count.
struct NullLink;

impl BoxedLinkDriver for NullLink {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
}

/// A link over the runtime's real outbound queue: its room answer and its notice of room are the
/// queue's. The frames it was handed, and their bytes, are counted so that the copy it makes of
/// each (`to_vec`, one allocation of the frame's length) is taken out of the router's figures.
struct QueueLink {
    tx: OutboundTx,
    frames: AtomicUsize,
    frame_bytes: AtomicUsize,
}

impl BoxedLinkDriver for QueueLink {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        self.frames.fetch_add(1, Ordering::Relaxed);
        self.frame_bytes.fetch_add(bytes.len(), Ordering::Relaxed);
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

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// A client face over `link`, whose remote peer is `peer`, established.
fn client_over(link: Arc<dyn BoxedLinkDriver + Send + Sync>, peer: Zid) -> Arc<SessionLinkActions> {
    let actions = established_session_actions(link, fixture_session_init_params());
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(peer.as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(0b10));
    actions
}

/// `batch`, the bytes of one frame face `face` received, its records lent through the face's
/// read as the face's receive lends them.
fn read_batch(fwd: &TokioRouter, face: FaceId, batch: &[u8]) {
    let mut on_event = |_: IterationEvent<'_, '_>| {};
    let mut intake = ();
    let mut host = HostSink::new(&mut on_event, &mut intake);
    fwd.read_unit(face, &mut host, &mut |hand| {
        wz_session_core::driver_loop::lend_batch(
            wz_session_core::ext_admit::ChainRules::BUILD,
            batch,
            true,
            0,
            Priority::DEFAULT,
            hand,
        )
        .expect("the frame walks");
    });
}

/// The payload of every Put.
const PAYLOAD: &[u8] = b"payload-0123456789";

/// A Put under `demo/x` that may not be dropped, as `z_pub_thr` sends it.
fn blocking_put() -> Vec<u8> {
    let meta = PushMetadata {
        qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block)),
        ..PushMetadata::default()
    };
    NetworkMessage::Push(Box::new(
        build_push_literal_with_meta("demo/x", PAYLOAD, &meta).expect("build push"),
    ))
    .encode_to_vec()
    .expect("a put encodes")
}

/// One subscriber: its link, and the reading end of the link's queue.
struct Subscriber {
    link: Arc<QueueLink>,
    rx: OutboundRx,
}

impl Subscriber {
    /// What the link was handed so far: frames and their bytes.
    fn handed(&self) -> (usize, usize) {
        (
            self.link.frames.load(Ordering::Relaxed),
            self.link.frame_bytes.load(Ordering::Relaxed),
        )
    }

    /// Read everything the queue holds, as the link's writer would: room again. How many of the
    /// frames read carry the Puts' payload.
    fn read_all(&mut self) -> usize {
        let mut puts = 0;
        while let Some(frame) = self.rx.try_recv() {
            if frame.windows(PAYLOAD.len()).any(|w| w == PAYLOAD) {
                puts += 1;
            }
        }
        puts
    }
}

/// What one cycle cost: the allocations and bytes of the router and its sessions in holding `n`
/// Puts for every subscriber, and in sending them once the queues are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cycle {
    hold_allocations: usize,
    hold_bytes: usize,
    release_allocations: usize,
    release_bytes: usize,
}

/// `n` Puts routed to every subscriber while every queue is full, and then sent as the queues
/// are read, each read followed by the router's pass.
fn cycle(
    case: &str,
    fwd: &TokioRouter,
    publisher: FaceId,
    subscribers: &mut [Subscriber],
    batches: &[Vec<u8>],
) -> Cycle {
    let n = batches.len();
    let k = subscribers.len();
    let handed = |subscribers: &[Subscriber]| {
        subscribers.iter().fold((0, 0), |(f, b), s| {
            let (sf, sb) = s.handed();
            (f + sf, b + sb)
        })
    };

    let (frames_before, _) = handed(subscribers);
    let (allocations, bytes) = counted();
    for batch in batches {
        read_batch(fwd, publisher, batch);
    }
    let (hold_allocations, hold_bytes) = (counted().0 - allocations, counted().1 - bytes);
    assert_eq!(
        handed(subscribers).0,
        frames_before,
        "{case}: no subscriber's link took a frame while its queue was full"
    );
    assert_eq!(
        fwd.egress_held(),
        n * k,
        "{case}: every Put was held for every subscriber"
    );

    let (frames_before, frame_bytes_before) = handed(subscribers);
    let (allocations, bytes) = counted();
    // Each read leaves room for one frame on each queue, and the router's pass sends what it held
    // into it, oldest first. A pass that sent nothing would leave the loop at its bound.
    // Each queue holds one Put when the cycle begins and one when it ends, so the reads take `n`
    // Puts from each.
    let mut passes = 0;
    let mut read = 0;
    while fwd.egress_held() > 0 && passes <= n {
        for subscriber in subscribers.iter_mut() {
            read += subscriber.read_all();
        }
        fwd.woken();
        passes += 1;
    }
    let (release_allocations, release_bytes) = (counted().0 - allocations, counted().1 - bytes);
    let (frames, frame_bytes) = handed(subscribers);
    let (frames, frame_bytes) = (frames - frames_before, frame_bytes - frame_bytes_before);
    assert_eq!(
        fwd.egress_held(),
        0,
        "{case}: everything held was sent within {passes} passes"
    );
    assert_eq!(
        frames,
        n * k,
        "{case}: every subscriber was sent every Put it was held"
    );
    assert_eq!(
        read,
        n * k,
        "{case}: what every subscriber read carries the Put's payload"
    );
    Cycle {
        hold_allocations,
        hold_bytes,
        release_allocations: release_allocations - frames,
        release_bytes: release_bytes - frame_bytes,
    }
}

/// What a cycle of `n` Puts to `subscribers` faces costs, read from the second of two cycles (the
/// first grows what the router keeps between cycles: its queues and sets). `None` for
/// `WZ_CONGESTED_N=0`, which sets up and measures nothing.
fn measure(case: &str, subscribers: usize, n: usize) -> Option<Cycle> {
    let fwd = TokioRouter::with_clock(zid(0x01), router_clock());
    let publisher = FaceId(1);
    fwd.register(publisher, &client_over(Arc::new(NullLink), zid(0xAA)));
    let mut faces = Vec::new();
    for i in 0..subscribers {
        // A lane that holds one frame: any frame fills it.
        let (tx, rx) = outbound_channel_with_capacity([1; Priority::NUM], 4);
        let link = Arc::new(QueueLink {
            tx,
            frames: AtomicUsize::new(0),
            frame_bytes: AtomicUsize::new(0),
        });
        let face = FaceId(100 + i as u64);
        let actions = client_over(link.clone(), zid(0xB0 + i as u8));
        fwd.register(face, &actions);
        let declare = NetworkMessage::Declare(Box::new(
            build_declare_subscriber(
                wz_session_core::policy::DeclareQosExt::Stamped,
                7,
                0,
                Some("demo/x"),
            )
            .expect("declare subscriber"),
        ))
        .encode_to_vec()
        .expect("a declaration encodes");
        read_batch(&fwd, face, &declare);
        let mut subscriber = Subscriber { link, rx };
        subscriber.read_all();
        faces.push((actions, subscriber));
    }
    let (_sessions, mut subscribers): (Vec<_>, Vec<_>) = faces.into_iter().unzip();
    // What the router told the subscribers of one another's declarations is sent and read, so
    // that it holds nothing when the Puts come.
    let mut passes = 0;
    while fwd.egress_held() > 0 && passes < 64 {
        for subscriber in subscribers.iter_mut() {
            subscriber.read_all();
        }
        fwd.woken();
        passes += 1;
    }
    for subscriber in subscribers.iter_mut() {
        subscriber.read_all();
    }
    assert_eq!(fwd.egress_held(), 0, "{case}: the set-up left nothing held");
    // The first Put fills the route memo and every queue: what follows it is held.
    read_batch(&fwd, publisher, &blocking_put());
    if n == 0 {
        return None;
    }
    let batches: Vec<Vec<u8>> = (0..n).map(|_| blocking_put()).collect();
    let first = cycle(case, &fwd, publisher, &mut subscribers, &batches);
    let second = cycle(case, &fwd, publisher, &mut subscribers, &batches);
    eprintln!("CONGESTED case={case} first_cycle={first:?} second_cycle={second:?}");
    Some(second)
}

/// The cases and what a cycle of [`PUTS`] Puts costs in each, as of the commit that recorded
/// them: `(case, subscribers, hold allocations, hold bytes, release allocations, release bytes)`.
/// A cycle and not one Put, because the first Put a destination holds in a cycle costs what the
/// later ones do not (it asks the link to tell it of room). Measured on a build host with
/// `routing-router-hat` alone, and with `pubsub-ts-stack` beside it.
///
/// A build with the timestamp stack records the router's hop in it, and each destination's Put is
/// then its own bytes: a held Put is built and kept once for each destination, not once for all of
/// them, which is the cost of the record and not of the hold.
const BUDGET: [(&str, usize, usize, usize, usize, usize); 2] = if cfg!(feature = "pubsub-ts-stack")
{
    [
        ("block_k1", 1, 704, 63_104, 0, 0),
        ("block_k16", 16, 5_504, 497_024, 0, 0),
    ]
} else {
    [
        ("block_k1", 1, 192, 9_280, 0, 0),
        ("block_k16", 16, 192, 9_280, 0, 0),
    ]
};

/// Puts per cycle. The figures are exact, not means.
const PUTS: usize = 64;

#[test]
fn congested_fan_out_cost() {
    // Another count than [`PUTS`] is for the instruction difference of the module doc, and is
    // printed and not held to the record.
    let n: usize = std::env::var("WZ_CONGESTED_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(PUTS);
    let mut off = Vec::new();
    for (case, subscribers, hold_a, hold_b, release_a, release_b) in BUDGET {
        let Some(got) = measure(case, subscribers, n) else {
            continue;
        };
        let per = |total: usize| total as f64 / n as f64;
        eprintln!(
            "CONGESTED case={case} subscribers={subscribers} puts={n} \
             hold_allocations_per_forward={:.2} hold_bytes_per_forward={:.1} \
             release_allocations_per_forward={:.2} release_bytes_per_forward={:.1}",
            per(got.hold_allocations),
            per(got.hold_bytes),
            per(got.release_allocations),
            per(got.release_bytes)
        );
        let recorded = Cycle {
            hold_allocations: hold_a,
            hold_bytes: hold_b,
            release_allocations: release_a,
            release_bytes: release_b,
        };
        if n == PUTS && got != recorded {
            off.push(format!(
                "{case}: a cycle cost {got:?}, recorded {recorded:?}"
            ));
        }
    }
    assert!(
        off.is_empty(),
        "the router's congested fan-out costs what it did not cost: {off:#?}\n\
         If the new figure is what the change should cost, record it in BUDGET in this commit."
    );
}
