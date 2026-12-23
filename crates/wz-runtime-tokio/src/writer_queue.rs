// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y519 — the outbound writer's lifecycle: a SEALABLE queue, and the handle
//! that seals it.
//!
//! ## Why this exists
//!
//! Every stream / datagram pipeline hands its outbound frames to a spawned
//! writer task over an unbounded channel, and teardown has to answer one
//! question: *when has the writer finished?* Until R311y519 the answer was a
//! wall-clock budget — `drain_to_close` dropped the `Arc<SessionLinkActions>`
//! holders and awaited the task under a 50 ms timeout.
//!
//! That budget cannot tell a WEDGED peer from a SLOW one. On a loaded host it
//! expires while the writer is still making progress, and the frames still in
//! the channel are discarded — including frames the C ABI's `z_put` already
//! answered `Z_OK` for. That is a data-loss defect, and it is what made
//! `a_put_immediately_before_z_close_is_drained_not_discarded` red on hosted CI
//! while every local run won the race.
//!
//! Awaiting the writer WITHOUT a budget is not the fix on its own, because the
//! channel closes only when the last sender clone drops and on the accept path
//! one survives: `accept_loop::drive_face` drains as soon as the drive loop
//! returns, while the forwarder's `FaceEntry` — which holds a `TokioSession`,
//! hence a clone of the sender — is released later, in the loop's `Step::Driven`
//! arm. Deregistering earlier is not available either: under
//! `transport-multilink` that release is CONDITIONAL, because the session
//! survives while at least one link remains.
//!
//! So the close signal has to stop being sender liveness. A SEAL is that signal:
//!
//! - **Seal** = *finish the queue, then exit*. It closes the receiving half, so
//!   no further enqueue can land and the queue is finite; the writer then drains
//!   what is already in it and terminates on its own — regardless of how many
//!   sender clones the routing lifecycle still holds.
//! - It is deliberately NOT
//!   `BoxedLinkDriver::close`,
//!   whose no-op body documents why *close now* is wrong: it would race
//!   in-flight enqueues. *Finish the queue, then exit* races nothing, which is
//!   the whole reason it can be a new signal rather than a re-use of that one.
//!
//! ## The wedged-peer defence moves, it does not disappear
//!
//! The 50 ms budget was also what stopped a peer that has stopped reading
//! entirely from holding teardown open forever. That defence moves onto ONE
//! write, and is armed only once the queue is sealed — steady state keeps its
//! unbounded await, because there the peer's backpressure IS the flow control
//! and cutting a write short would be the same data loss in a different place.
//! [`OutboundQueue::guarded`] arms the bound even under a write already in
//! flight when the seal lands, since that is precisely the write a wedged peer
//! stalls on. Expiry ends the writer rather than skipping one frame, so a wedged
//! teardown costs [`WRITER_STALL_MS`] once, not once per queued frame.
//!
//! ## Why the handle is the only constructor
//!
//! [`WriterHandle::spawn`] is the sole way to obtain a handle, and it is what
//! builds the queue. A new pipeline therefore cannot spawn a writer that no one
//! can seal — the seal wiring is not a step to remember, it is the only step
//! available.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

// The lanes' lock and the senders' wait for room are the runtime's own (`crate::sync`), so a
// debug build checks them with every other lock of the node: a sender that waits for room while
// it holds another lock (the routing tables) is reported where it waits.
use crate::sync::{NeverPoisoned, PlainCondvar, PlainGuard, PlainMutex, WaitTimeoutResult};
use std::time::{Duration, Instant};

use tokio::sync::{watch, Notify};
use tokio::time::timeout;
use wz_session_core::link::{IdleFlush, RoomWait};
use wz_session_core::qos::Priority;

use crate::runtime_impl::TokioJoinHandle;
use crate::runtime_pool::WzRuntime;

// R3239 — every pooled item below is gated on `runtime-zero-copy` alone: this
// module exists only where some link has a writer queue, and every such link
// owns a pool under the feature (a stream, the serial link, or a datagram link).
#[cfg(feature = "runtime-zero-copy")]
use crate::link_tx_pool::{TxPoolStats, TxPools, TxSlotState};

/// R2919 — the outbound channel between a session's emit and its link's
/// writer: one FIFO LANE per `Priority`, drained in strict ascending priority.
///
/// zenoh's transmission pipeline keeps a queue per priority and its consumer
/// pulls the lowest non-empty one first, so a RealTime batch enqueued behind a
/// backlog of Background batches leaves before them
/// (`io/zenoh-transport/src/common/pipeline.rs` @ `fn get_pending(&self) -> Option<Priority> {`).
/// wz's writer used to read one unbounded FIFO, so a frame's priority decided
/// only the frame header byte, never when the frame left: whatever was queued
/// first went first. Inside a batch window the session already staged per
/// priority, but once a frame was handed to the writer its place was fixed.
///
/// Each lane is FIFO, which is what keeps one conduit's SN order intact: a
/// conduit is one `(priority, reliability)` pair, and both reliabilities of a
/// priority share the lane, in the order they were minted.
///
/// A session that negotiated no QoS sends every data frame at
/// `Priority::DEFAULT`, so its data is one lane and FIFO, as zenoh's
/// single-queue pipeline is for such a transport.
///
/// R2921 — each lane is BOUNDED, at zenoh's defaults
/// ([`DEFAULT_QUEUE_SIZE`] batches of [`BATCH_BYTES`]); see
/// [`outbound_channel_with_capacity`].
pub fn outbound_channel() -> (OutboundTx, OutboundRx) {
    outbound_channel_with_capacity([DEFAULT_QUEUE_SIZE; Priority::NUM], BATCH_BYTES)
}

/// zenoh's default queue size per priority, in batches: 2 for every band
/// (`commons/zenoh-config/src/defaults.rs` @ `impl Default for QueueSizeConf {`).
pub const DEFAULT_QUEUE_SIZE: usize = 2;

/// zenoh's default batch size, the unit a queue size counts in
/// (`BatchSize::MAX`).
///
/// R2925 — only until the session is established: its shape
/// ([`OutboundTx::reshape`]) replaces the unit with the link's negotiated
/// batch MTU, as upstream's pipeline batches are the link's `batch.mtu`.
pub const BATCH_BYTES: usize = u16::MAX as usize;

/// R2921 — [`outbound_channel`] with each lane holding at most
/// `queue_size[priority]` batches of `batch_bytes`.
///
/// zenoh bounds each priority queue by a pool of `queue_size` batches: a
/// producer that finds no free batch waits for the consumer to return one
/// (`io/zenoh-transport/src/common/pipeline.rs` @ `// Wait for an available batch until deadline`).
/// wz hands the writer FRAMES, and outside a batch window every network
/// message is its own frame, where zenoh coalesces a burst of small messages
/// into one batch; counting the bound in frames would therefore congest a
/// burst zenoh absorbs. The bound is counted in BYTES instead —
/// `queue_size * batch_bytes` — which is the room zenoh's batches hold.
///
/// A frame occupies its lane from enqueue until the writer asks for the NEXT
/// frame, which is when the one it was given has been written: zenoh returns
/// a batch to the pool after the tx task writes it, so a batch in flight
/// still counts against the bound.
///
/// Only [`OutboundTx::wait_for_room`] consults the bound. [`OutboundTx::send`]
/// always enqueues: the frames that must never wait (a keepalive, a close)
/// take it as they are, and a sender that must honour congestion asks for
/// room first.
pub fn outbound_channel_with_capacity(
    queue_size: [usize; Priority::NUM],
    batch_bytes: usize,
) -> (OutboundTx, OutboundRx) {
    let shared = Arc::new(Lanes {
        state: PlainMutex::new(LaneState {
            urgent: VecDeque::new(),
            lanes: std::array::from_fn(|_| VecDeque::new()),
            capacity: queue_size.map(|n| n * batch_bytes),
            batch_bytes,
            single_lane: false,
            rule: LaneRule::Pipeline,
            occupied: [0; Priority::NUM],
            reserved: [0; Priority::NUM],
            congested: [false; Priority::NUM],
            block_first: [false; Priority::NUM],
            in_flight: [None; Priority::NUM],
            closed: false,
            senders: 1,
            spare: std::array::from_fn(|_| Vec::new()),
            spare_max: [SPARE_MAX; Priority::NUM],
            spare_keep_max: SPARE_CAPACITY_MAX,
            carry: None,
            next_seq: 0,
            fence: 0,
            opened: 0,
            #[cfg(feature = "runtime-zero-copy")]
            pool: None,
            #[cfg(feature = "runtime-zero-copy")]
            next_batch: 0,
            #[cfg(feature = "runtime-zero-copy")]
            receiver_gone: false,
        }),
        ready: Notify::new(),
        frame_ready: Notify::new(),
        room: RoomSignal::new(),
        idle_hook: PlainMutex::new(None),
        flush_wanted: AtomicBool::new(false),
        staged: AtomicU64::new(0),
        first_staged_ns: AtomicU64::new(0),
        staged_at_flush: AtomicU64::new(0),
        batching_time_limit_us: AtomicU64::new(wz_session_core::link::BATCHING_TIME_LIMIT_US),
        epoch: Instant::now(),
        last_flush_ns: AtomicU64::new(NEVER_FLUSHED),
        last_write_ns: AtomicU64::new(NEVER_FLUSHED),
        inline: std::sync::OnceLock::new(),
        hearing: std::sync::OnceLock::new(),
        heard_at_flush: AtomicU64::new(0),
        writer_only: AtomicBool::new(false),
        role: AtomicBool::new(false),
    });
    (
        OutboundTx {
            shared: shared.clone(),
        },
        OutboundRx {
            shared,
            backoff: Backoff::default(),
        },
    )
}

/// R3239 — [`outbound_channel`] over the link's own TRANSMIT POOL
/// (`sources/network/session_tx_pool_ap.scxml`), ARCHITECTURE section 9.1, for a
/// BYTE-STREAM link (and the serial link): every frame a sender hands this
/// queue, lent or copied, lies in a slot of the pool until the writer has
/// written it, packed behind the frames before it, so the transmit path
/// allocates nothing per frame, in a burst, or for a frame of any size a stream
/// link can carry.
///
/// The lanes, their byte bounds, their priority order and their congestion
/// marks are [`outbound_channel`]'s, unchanged; the pool adds one condition to
/// "room" (a free slot) and is back-pressure when it is dry. The pool is
/// allocated once here, zeroed, about 1 MiB of address space per link.
#[cfg(feature = "runtime-zero-copy")]
pub fn outbound_channel_pooled() -> (OutboundTx, OutboundRx) {
    outbound_channel_pooled_with_capacity([DEFAULT_QUEUE_SIZE; Priority::NUM], BATCH_BYTES)
}

/// R3239 — [`outbound_channel_pooled`] with each lane's bound, as
/// [`outbound_channel_with_capacity`].
#[cfg(feature = "runtime-zero-copy")]
pub fn outbound_channel_pooled_with_capacity(
    queue_size: [usize; Priority::NUM],
    batch_bytes: usize,
) -> (OutboundTx, OutboundRx) {
    with_pools(
        outbound_channel_with_capacity(queue_size, batch_bytes),
        TxPools::stream(),
    )
}

/// R3240 — [`outbound_channel_pooled`] for a DATAGRAM link (UDP, QUIC
/// datagram, websocket, multicast): a datagram is its own boundary, so a slot
/// carries ONE frame and nothing is packed, and the pool has two size classes
/// (`session_tx_pool_ap_small` for the datagrams the sessions send,
/// `session_tx_pool_ap` for the rest). Each class's per-link slot BUDGET follows
/// the queue's shape, which follows the configuration
/// (`link_tx_pool::TxPools::size_budgets`), so it is re-derived whenever the
/// session shapes the queue ([`OutboundTx::reshape`]).
#[cfg(feature = "runtime-zero-copy")]
pub fn outbound_channel_datagram() -> (OutboundTx, OutboundRx) {
    outbound_channel_datagram_with_capacity([DEFAULT_QUEUE_SIZE; Priority::NUM], BATCH_BYTES)
}

/// R3240 — the queue every DATAGRAM write half builds: [`outbound_channel_datagram`]
/// under `runtime-zero-copy`, the heap [`outbound_channel`] otherwise. One
/// constructor, so a datagram pipeline cannot pick the wrong one.
pub fn datagram_outbound_channel() -> (OutboundTx, OutboundRx) {
    #[cfg(feature = "runtime-zero-copy")]
    {
        outbound_channel_datagram()
    }
    #[cfg(not(feature = "runtime-zero-copy"))]
    {
        outbound_channel()
    }
}

/// R3240 — [`outbound_channel_datagram`] with each lane's bound.
#[cfg(feature = "runtime-zero-copy")]
pub fn outbound_channel_datagram_with_capacity(
    queue_size: [usize; Priority::NUM],
    batch_bytes: usize,
) -> (OutboundTx, OutboundRx) {
    with_pools(
        outbound_channel_with_capacity(queue_size, batch_bytes),
        TxPools::datagram(),
    )
}

/// Give a fresh queue its pool, budgets sized from its lanes.
#[cfg(feature = "runtime-zero-copy")]
fn with_pools(channel: (OutboundTx, OutboundRx), pools: TxPools) -> (OutboundTx, OutboundRx) {
    {
        let mut st = channel
            .0
            .shared
            .state
            .lock()
            .expect("outbound lanes poisoned");
        st.pool = Some(pools);
        st.size_budgets();
    }
    channel
}

struct Lanes {
    state: PlainMutex<LaneState>,
    /// Wakes the (single) writer when a frame lands or the last sender goes.
    ready: Notify,
    /// Wakes the writer ONLY for a frame that landed, which is what it waits for while it
    /// backs off (see `Backoff::wait`): `ready` also carries the request to flush
    /// what is staged, which is the very thing that wait is for putting off.
    frame_ready: Notify,
    /// Wakes senders waiting for room when the writer frees some, or the
    /// queue closes.
    room: RoomSignal,
    /// What the writer runs when it has nothing to write and is about to wait: the
    /// session's flush of the batch frames it has staged
    /// ([`OutboundTx::set_idle_hook`]).
    idle_hook: PlainMutex<Option<IdleHook>>,
    /// A sender staged something the hook would flush and has said so
    /// ([`OutboundTx::wake_for_flush`]); the writer clears it just before it runs the
    /// hook. It is what keeps the wake to one per idle spell and not one per message.
    flush_wanted: AtomicBool,
    /// How many messages senders have staged for the hook to flush, ever
    /// ([`OutboundTx::wake_for_flush`] counts each). A writer that is backing off reads it at
    /// each look and flushes when it has not moved since the last one, which is zenoh's
    /// batching backoff (`io/zenoh-transport/src/common/pipeline.rs` @ `fn try_pull_deep(`:
    /// pull once "no new bytes have been written on the batch").
    staged: AtomicU64,
    /// When the first message since the writer's last flush was staged, in nanoseconds from
    /// `epoch`: the open frames' first write, which the batching time limit counts from, as
    /// upstream's counts from its batch's (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `.saturating_sub(self.backoff.atomic.first_write.load(Ordering::Relaxed));`).
    first_staged_ns: AtomicU64,
    /// What [`Self::staged`] stood at when the writer last came to flush: the writer's alone.
    /// The difference at the next flush is how many messages the producers staged in between,
    /// which is what tells a stream from a lone message.
    staged_at_flush: AtomicU64,
    /// The longest the writer lets producers that are still staging keep adding before it
    /// flushes, in microseconds (`Backoff::look`): the session's
    /// `transport/link/tx/queue/batching/time_limit`, handed over with the queue's shape at
    /// Established, and the writer's own bound before then. Written by a reshape, read by the
    /// writer, so it is an atomic beside the lanes and not a field behind their lock.
    batching_time_limit_us: AtomicU64,
    /// The instant this queue was made, which `last_flush_ns` counts from.
    epoch: Instant,
    /// When the last flush ran, in nanoseconds from `epoch`: the writer's or a sender's own.
    /// A sender flushes its own message only when the link has been quiet for a while, which is
    /// what a request and its reply are and a stream is not: a stream's messages come faster
    /// than a flush can be written, and a flush per message would turn them into a system
    /// call each, where the writer coalesces them.
    last_flush_ns: AtomicU64,
    /// When a write of this queue's frames last finished, in nanoseconds from `epoch`:
    /// the writer's or an inline sender's, [`NEVER_FLUSHED`] before the first. The keepalive
    /// emitter reads it, because the line has spoken when bytes left and not when a frame was
    /// queued ([`OutboundTx::ms_since_wire_write`]).
    last_write_ns: AtomicU64,
    /// How a thread other than the writer puts bytes on the link, when the link has a way
    /// ([`OutboundTx::set_inline_write`]). Set once, before the first frame.
    inline: std::sync::OnceLock<Arc<dyn InlineWrite>>,
    /// What the link's reader has taken off the wire, when the link counts it
    /// ([`OutboundTx::set_hearing`]). Set once, before the first frame.
    hearing: std::sync::OnceLock<LinkHearing>,
    /// What [`Self::hearing`] stood at when the last flush ended, the writer's or a sender's
    /// ([`Self::mark_flushed`]).
    heard_at_flush: AtomicU64,
    /// Whether every data frame of this queue is the writer's to write, whatever `inline`
    /// allows ([`OutboundTx::set_writer_only`]).
    writer_only: AtomicBool,
    /// The right to take frames off the lanes and write them to the link. One thread holds
    /// it from the take to the end of the write, so what one thread takes is written before
    /// what another takes after it: the writer, and (on a link with an
    /// `inline`) a sender that flushes its own message. Held across no wait for
    /// work: the writer lets it go before it parks.
    role: AtomicBool,
}

impl Lanes {
    /// Nanoseconds since the queue was made.
    fn now_ns(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    /// Microseconds since the first message the open frames hold was staged
    /// ([`Self::first_staged_ns`]).
    fn open_us(&self) -> u64 {
        self.now_ns()
            .saturating_sub(self.first_staged_ns.load(Ordering::Relaxed))
            / 1_000
    }

    /// A write of this queue's frames has finished: the line has spoken now.
    fn note_wire_write(&self) {
        self.last_write_ns.store(self.now_ns(), Ordering::Relaxed);
    }

    /// Milliseconds since [`Self::note_wire_write`] last ran, `None` before the first.
    fn ms_since_wire_write(&self) -> Option<u64> {
        let last = self.last_write_ns.load(Ordering::Relaxed);
        (last != NEVER_FLUSHED).then(|| self.now_ns().saturating_sub(last) / 1_000_000)
    }

    /// A frame landed in a lane: wake the writer, and tell a writer that is letting producers
    /// finish that one did.
    ///
    /// Not when the thread that did it is the one that writes it: a sender flushing its own
    /// message (`flush_inline`) takes what lands before it lets go of the role,
    /// and waking the writer for it is the thread hop that flush exists to save.
    ///
    /// On a datagram link a frame that lands may be written by the thread that landed it
    /// (`Self::write_landed_datagram`), and then nobody is woken.
    fn frame_landed(self: &Arc<Self>) {
        if INLINE_STEP.with(std::cell::Cell::get) {
            return;
        }
        if self.write_landed_datagram() {
            return;
        }
        self.ready.notify_one();
        self.frame_ready.notify_one();
    }

    /// Take the role, waiting for the thread that holds it. It is held for the length of a
    /// non-blocking write, so the wait is a few microseconds, spun and then yielded.
    fn acquire_role(self: &Arc<Self>) -> RoleGuard {
        let mut spins = 0u32;
        while self
            .role
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            spins += 1;
            if spins < 64 {
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
        RoleGuard(Arc::clone(self))
    }

    /// Take the role if it is free.
    fn try_acquire_role(self: &Arc<Self>) -> Option<RoleGuard> {
        self.role
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| RoleGuard(Arc::clone(self)))
    }

    /// The handle on what `take_next` took.
    fn make_wire(self: &Arc<Self>, out: Out) -> WireFrame {
        match out {
            Out::Heap(bytes, lane) => WireFrame(Wire::Heap(bytes, Some(lane)), None),
            #[cfg(feature = "runtime-zero-copy")]
            Out::Slot {
                class,
                idx,
                base,
                len,
            } => WireFrame(
                Wire::Slot(SlotWire {
                    home: Arc::clone(self),
                    class,
                    idx,
                    base,
                    len,
                    started: false,
                    written: false,
                }),
                None,
            ),
        }
    }

    /// Take what is queued, in the writer's order and the writer's packing, and write it
    /// through `sink` until the queue is empty or the link takes no more. The caller holds the
    /// role. Answers whether the rest of a frame was left in the carry.
    fn write_inline(self: &Arc<Self>, sink: &dyn InlineWrite) -> bool {
        self.write_inline_scope(sink, InlineScope::All)
    }

    /// [`Self::write_inline`] over `scope`: everything queued, or the urgent frames alone.
    fn write_inline_scope(self: &Arc<Self>, sink: &dyn InlineWrite, scope: InlineScope) -> bool {
        // A datagram link takes its frames one by one, as its writer does: each frame is a
        // datagram of its own, and two packed into one write would be one datagram.
        let datagrams = sink.datagrams();
        loop {
            let (carried, taken, freed) = {
                let mut st = self.state.lock().expect("outbound lanes poisoned");
                match st.carry.take() {
                    Some(carried) => (Some(carried), Taken::Empty, false),
                    None => match scope {
                        InlineScope::All if datagrams => {
                            let (taken, freed) = st.take_next();
                            (None, taken, freed)
                        }
                        InlineScope::All => {
                            let budget = st.batch_bytes.max(1);
                            let (taken, freed) = st.take_next_packed(budget);
                            (None, taken, freed)
                        }
                        InlineScope::Urgent => {
                            let (taken, freed) = st.take_urgent_only();
                            (None, taken, freed)
                        }
                    },
                }
            };
            if freed {
                self.room.notify_all();
            }
            let (priority, mut wire) = match (carried, taken) {
                (Some(carried), _) => carried,
                (None, Taken::Frame(priority, out)) => (priority, self.make_wire(out)),
                _ => return false,
            };
            wire.begin_write();
            let total = wire.len();
            let mut at = 0usize;
            while at < total {
                match sink.try_write(&wire[at..]) {
                    Ok(n) if n > 0 => at += n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    // The link took none of it now (or failed: the writer will meet the
                    // same failure and end the link as it does for any write).
                    _ => {
                        wire.advance(at);
                        self.keep_carry(priority, wire);
                        return true;
                    }
                }
            }
            sink.wrote(priority, total);
            self.recycle_wire(wire);
        }
    }

    /// Whether a sender may write its own message on its own thread now, as far as the link's
    /// timing says: the rule both of a sender's own writes keep (`OutboundTx::flush_inline`,
    /// [`Self::write_landed_datagram`]).
    ///
    /// A flush that ran a moment ago (inside [`INLINE_MIN_QUIET_NS`]) says the messages come
    /// faster than a flush is written, which is a stream, and the writer coalesces them. Past
    /// that floor, a queue that knows what its link hears ([`OutboundTx::set_hearing`]) also
    /// asks for one of two things: the link heard something since the last flush, which is a
    /// turn of a conversation (a reply to a request, the next request after a reply), or the
    /// link has been quiet for the batching time limit, the longest a batch would wait anyway.
    /// A sender of a one-way stream has neither, however slowly it makes each message, so its
    /// messages are the writer's and leave in batches; measured on wz's C ABI, an unoptimised
    /// build wrote a burst of 4,000 puts one put a batch under the floor alone.
    fn a_sender_may_write(&self) -> bool {
        let last = self.last_flush_ns.load(Ordering::Relaxed);
        if last == NEVER_FLUSHED {
            return true;
        }
        let quiet_ns = self.now_ns().saturating_sub(last);
        if quiet_ns < INLINE_MIN_QUIET_NS {
            return false;
        }
        let Some(hearing) = self.hearing.get() else {
            return true;
        };
        let limit_ns = self
            .batching_time_limit_us
            .load(Ordering::Relaxed)
            .saturating_mul(1_000);
        quiet_ns >= limit_ns || hearing.count() != self.heard_at_flush.load(Ordering::Relaxed)
    }

    /// The bookkeeping every flush ends with, the writer's or a sender's: when it ran, and what
    /// the link had heard by then.
    fn mark_flushed(&self) {
        self.last_flush_ns.store(self.now_ns(), Ordering::Relaxed);
        if let Some(hearing) = self.hearing.get() {
            self.heard_at_flush
                .store(hearing.count(), Ordering::Relaxed);
        }
    }

    /// A frame landed on a DATAGRAM link that has an inline write ([`InlineWrite::datagrams`]):
    /// write it from this thread, as zenoh-pico writes each batch on the thread that sends it
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`),
    /// and answer whether this thread took the frame on. Waking the writer instead costs a
    /// thread hop and the writer's wake-up for every datagram, in both directions of a round
    /// trip.
    ///
    /// The rules of a sender's own flush (`OutboundTx::flush_inline`), in the shape a datagram
    /// link needs: only when no write ran a moment ago (datagrams that come faster than a write
    /// are a stream, which the writer takes on another thread while the producer builds the
    /// next), only when the role is free (a writer mid-write keeps what it has), and never for
    /// a stream link, whose frames are coalesced by its flush and not written one by one. A
    /// datagram the link does not take now is left in the carry for the writer, who is woken.
    fn write_landed_datagram(self: &Arc<Self>) -> bool {
        let Some(sink) = self.inline.get() else {
            return false;
        };
        if !sink.datagrams() || self.writer_only.load(Ordering::Relaxed) {
            return false;
        }
        if !self.a_sender_may_write() {
            return false;
        }
        let Some(role) = self.try_acquire_role() else {
            return false;
        };
        if self.state.lock().expect("outbound lanes poisoned").closed {
            return false;
        }
        let step = InlineStep::enter();
        let left = self.write_inline(sink.as_ref());
        drop(step);
        drop(role);
        self.mark_flushed();
        // Work the writer must see: a datagram the link would not take now, or a frame that
        // landed behind this take.
        if left || self.has_queued() {
            self.ready.notify_one();
        }
        true
    }

    /// Keep the rest of a frame for the next thread that holds the role. Dropped when the
    /// queue is closed, outside the lock.
    fn keep_carry(&self, priority: Priority, wire: WireFrame) {
        let refused = {
            let mut st = self.state.lock().expect("outbound lanes poisoned");
            if st.closed {
                Some(wire)
            } else {
                st.carry = Some((priority, wire));
                None
            }
        };
        drop(refused);
    }

    /// Whether anything is waiting for a thread that holds the role: a frame on a lane, or the
    /// rest of one.
    fn has_queued(&self) -> bool {
        let st = self.state.lock().expect("outbound lanes poisoned");
        st.carry.is_some() || !st.urgent.is_empty() || st.lanes.iter().any(|lane| !lane.is_empty())
    }

    /// The thread that wrote `wire` out is done with it: what [`OutboundRx::recycle_wire`] does.
    fn recycle_wire(&self, wire: WireFrame) {
        self.note_wire_write();
        match wire.0 {
            Wire::Heap(bytes, Some(lane)) => self
                .state
                .lock()
                .expect("outbound lanes poisoned")
                .give_spare(lane, bytes),
            Wire::Heap(_, None) => {}
            #[cfg(feature = "runtime-zero-copy")]
            Wire::Slot(mut slot) => slot.written = true,
        }
    }
}

/// What an inline write takes off the lanes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InlineScope {
    /// Whatever is queued, in the writer's order and packing.
    All,
    /// The urgent frames alone.
    Urgent,
}

thread_local! {
    /// Whether this thread is in the middle of flushing its own message
    /// (`flush_inline`).
    static INLINE_STEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A way to put bytes on a link from any thread, without waiting: what a sender that
/// flushes its own message writes with.
pub trait InlineWrite: Send + Sync {
    /// Write as much of `buf` as the link takes now. `WouldBlock` is "none of it now", and any
    /// other error is the writer's to find: the bytes are left for it.
    fn try_write(&self, buf: &[u8]) -> std::io::Result<usize>;

    /// Whether each frame is a datagram of its own, written whole or not at all: a write then
    /// takes one frame and never packs two, and a frame that lands on the queue may be written
    /// by the thread that put it there (`Lanes::write_landed_datagram`). The default is a byte
    /// stream, whose frames a sender writes only through its own flush.
    fn datagrams(&self) -> bool {
        false
    }

    /// The frame taken at `priority`, `len` bytes, was written through [`Self::try_write`] in
    /// whole: what the link's own writer notes after each write it makes, noted for a write
    /// made from another thread. The default notes nothing.
    fn wrote(&self, priority: Priority, len: usize) {
        let _ = (priority, len);
    }
}

/// This thread is flushing its own message (`flush_inline`) from `enter` to drop.
struct InlineStep;

impl InlineStep {
    fn enter() -> Self {
        INLINE_STEP.with(|step| step.set(true));
        Self
    }
}

impl Drop for InlineStep {
    fn drop(&mut self) {
        INLINE_STEP.with(|step| step.set(false));
    }
}

/// The role (`Lanes::role`) held; let go on drop.
struct RoleGuard(Arc<Lanes>);

impl Drop for RoleGuard {
    fn drop(&mut self) {
        self.0.role.store(false, Ordering::Release);
    }
}

/// The writer's idle hook: the session's flush of its open batch frames, answering whether a
/// producer held one of them ([`IdleFlush`]).
type IdleHook = Arc<dyn Fn() -> IdleFlush + Send + Sync>;

/// The writer's batching backoff, upstream's (`io/zenoh-transport/src/common/pipeline.rs` @
/// `fn try_pull_deep(`): entered when the idle flush found a producer holding an open frame
/// ([`IdleFlush::SenderHeld`]), left when a flush finds none or a whole frame is taken.
#[derive(Clone, Copy, Debug, Default)]
struct Backoff {
    /// The writer is backing off: it looks again before it flushes.
    active: bool,
    /// [`Lanes::staged`] at the writer's last look. Unchanged at the next one, the producers
    /// have stopped adding, and the open frames go.
    seen: u64,
}

impl Backoff {
    /// The writer's look while it backs off: `None` to flush the open frames now, `Some(us)`
    /// to wait that many microseconds, or for a frame to land, and look again.
    ///
    /// Upstream's backoff (`io/zenoh-transport/src/common/pipeline.rs` @ `fn try_pull_deep(`):
    /// a writer that is not backing off flushes at once; one that is flushes when no message
    /// was staged since its last look, or when the open frames' first message was staged the
    /// limit ago (`if diff >= self.backoff.threshold {`), and otherwise waits for what is left
    /// of the limit. While it waits a producer that stages does not wake it: the request to
    /// flush stands, so a sender's wake finds it raised.
    ///
    /// The backoff is entered only when the flush found a producer holding an open frame
    /// ([`IdleFlush::SenderHeld`]), which is what upstream reads off its batch's lock, and it
    /// is entered with a wait ([`Self::wait`]), so every look compares the staged count across
    /// a wait and never across a yield: a producer that lost its CPU for a moment makes no
    /// progress in a moment, and would read as one that stopped.
    fn look(&mut self, shared: &Lanes) -> Option<u64> {
        let limit_us = shared.batching_time_limit_us.load(Ordering::Relaxed);
        if !self.active || limit_us == 0 {
            return None;
        }
        let staged = shared.staged.load(Ordering::Relaxed);
        let moved = staged != self.seen;
        self.seen = staged;
        if !moved {
            return None;
        }
        let open_us = shared.open_us();
        limit_us.checked_sub(open_us).filter(|&left| left > 0)
    }

    /// Wait `us` microseconds, or until a frame lands, whichever is first. After a yield, as
    /// upstream's writer yields before its wait (`tokio::task::yield_now().await;`): the
    /// producer it backs off for may be waiting for the CPU this task holds.
    async fn wait(shared: &Lanes, us: u64) {
        tokio::task::yield_now().await;
        tokio::select! {
            _ = shared.frame_ready.notified() => {}
            _ = tokio::time::sleep(Duration::from_micros(us)) => {}
        }
    }
}

/// How many messages the producers staged between two flushes for the writer to call it a
/// stream and give up the CPU once before it flushes (`OutboundRx::note_flush`).
/// A request and its reply are one message per flush, a burst of a few are a few; a producer
/// that fills the writer's time is hundreds.
const STREAM_STAGED_MIN: u64 = 32;

/// How many messages staged since the last flush still make a lone message or a pair, which a
/// sender may flush on its own thread (`flush_inline`).
const LONE_STAGED_MAX: u64 = 2;

/// How long no flush may have run for a sender to flush its own message (`flush_inline`): a
/// request and its reply are a round trip apart, tens of microseconds, and a stream's messages
/// are well inside this on a fast build. It is a floor and not the whole rule: a sender whose
/// messages take longer than this to make (an unoptimised build, a slow core, a contended host)
/// finds every gap of its own stream past it, so a queue that knows what its link hears also
/// asks for a turn of the conversation (`Lanes::a_sender_may_write`).
const INLINE_MIN_QUIET_NS: u64 = wz_session_core::link::SENDER_QUIET_FLOOR_US * 1_000;

/// What a link's reader has taken off the wire, counted one per frame: shared by the reader,
/// which counts, and the link's outbound queue ([`OutboundTx::set_hearing`]), which reads it to
/// tell a sender that answers what it heard from a sender of a stream.
#[derive(Clone, Default)]
pub(crate) struct LinkHearing(Arc<AtomicU64>);

impl LinkHearing {
    /// The reader took a frame off the wire. Its one reader is the TCP link's
    /// ([`crate::stream_link`]); the tests drive it by hand.
    #[cfg(any(feature = "transport-link-tcp", test))]
    pub(crate) fn heard(&self) {
        self.0.fetch_add(1, Ordering::Release);
    }

    fn count(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

/// How many frames of the head's size one write may carry, whatever the batch of the link: the
/// frames queued behind a write under way are joined into the next one
/// ([`LaneState::take_next_packed`]), and a write is never bounded to fewer than this many.
///
/// The batch of a link bounds one FRAME, and every frame already respects it; a stream carries
/// frames back to back, so how many leave in one `write` is invisible to the peer. Bounding the
/// write by the batch made it degenerate for a frame that is a large part of it: a link to a
/// zenoh-pico peer (a batch of 2,048 bytes) wrote each 1 KiB frame (1,037 bytes) by itself, two of
/// them being 26 bytes over, in a lane that holds four. That was one system call a frame, which
/// was most of what a frame cost (the writer's time was 91 percent in the kernel).
///
/// A frame small against the batch is left as it was: its writes already carry a score of frames,
/// there is no measurement that a wider write helps it, and a wider write holds more of the lane
/// while it is written.
const MIN_FRAMES_PER_WRITE: usize = 4;

/// The most one write is widened to for [`MIN_FRAMES_PER_WRITE`]: what a length prefix can name,
/// and what zenoh's own TCP batch is. A batch larger than this stands as it is.
const WRITE_PACK_BYTES: usize = 64 * 1024;

/// The bytes one write may take when its first frame is `head` bytes long on a link whose batch is
/// `batch`: the batch, or [`MIN_FRAMES_PER_WRITE`] frames of the head's size (up to
/// [`WRITE_PACK_BYTES`]) when that is more.
fn write_bound(batch: usize, head: usize) -> usize {
    batch.max(
        head.saturating_mul(MIN_FRAMES_PER_WRITE)
            .min(WRITE_PACK_BYTES),
    )
}

/// `last_flush_ns` of a queue that has not flushed yet: it has been quiet for as long as it has
/// lived.
const NEVER_FLUSHED: u64 = u64::MAX;

/// The senders' wait for room: a `Condvar` that is notified only while
/// someone waits on it.
///
/// `std`'s futex condvar makes a system call on EVERY notify, waiter or not, and
/// the writer notifies after every frame it takes. A sender that never waits
/// (the usual case: the lane has room) paid for that call per message, in a
/// process whose only job is to move messages.
///
/// A waiter counts itself in while it holds the lanes' lock and before the wait
/// gives the lock up; a notifier changed the state under that same lock before
/// it asks. So either the waiter's check saw the change, or the count the
/// notifier reads includes the waiter: a wake-up cannot be lost.
///
/// A sender that does not wait on a thread but HOLDS its messages for a full lane and goes on
/// when there is room (the router's credit stage) leaves a `watcher`, which is called on the
/// notifying thread. It is read behind its own flag, so a queue nobody watches pays one atomic
/// read per notice, which is what the waiter count costs.
struct RoomSignal {
    cv: PlainCondvar,
    waiters: AtomicUsize,
    /// Whether a watcher is set. Read before the watcher's lock is taken.
    watched: AtomicBool,
    watcher: PlainMutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// The tasks waiting for room by waker ([`OutboundTx::poll_reserve`]): each is woken once,
    /// by the next notice, and asks again. Whether any is set is read before the lock is taken.
    waiting: AtomicBool,
    wakers: PlainMutex<Vec<std::task::Waker>>,
}

impl RoomSignal {
    fn new() -> Self {
        Self {
            cv: PlainCondvar::new(),
            waiters: AtomicUsize::new(0),
            watched: AtomicBool::new(false),
            watcher: PlainMutex::new(None),
            waiting: AtomicBool::new(false),
            wakers: PlainMutex::new(Vec::new()),
        }
    }

    /// Have `waker` woken by the next notice, replacing one the same task registered before.
    /// Call it holding the lanes' lock, after the room was found missing: a notice changes the
    /// state under that lock before it asks, so either the check saw the change or the waker
    /// is in the list when the notice reads it, and a wake-up cannot be lost.
    fn register(&self, waker: &std::task::Waker) {
        let mut wakers = self.wakers.lock().unwrap_or_else(|e| e.into_inner());
        if !wakers.iter().any(|known| known.will_wake(waker)) {
            wakers.push(waker.clone());
        }
        self.waiting.store(true, Ordering::SeqCst);
    }

    /// Call `watcher` at every notice from now on, or stop calling the one there is. One
    /// watcher at a time: a second replaces the first.
    fn watch(&self, watcher: Option<Arc<dyn Fn() + Send + Sync>>) {
        let on = watcher.is_some();
        *self.watcher.lock().unwrap_or_else(|e| e.into_inner()) = watcher;
        self.watched.store(on, Ordering::SeqCst);
    }

    /// Only the pooled queue waits without a bound (for a free slot).
    #[cfg(feature = "runtime-zero-copy")]
    #[cfg_attr(debug_assertions, track_caller)]
    #[allow(clippy::type_complexity)]
    fn wait<'a>(
        &self,
        guard: PlainGuard<'a, LaneState>,
    ) -> Result<PlainGuard<'a, LaneState>, NeverPoisoned<PlainGuard<'a, LaneState>>> {
        self.waiters.fetch_add(1, Ordering::SeqCst);
        let woken = self.cv.wait(guard);
        self.waiters.fetch_sub(1, Ordering::SeqCst);
        woken
    }

    #[cfg_attr(debug_assertions, track_caller)]
    #[allow(clippy::type_complexity)]
    fn wait_timeout<'a>(
        &self,
        guard: PlainGuard<'a, LaneState>,
        limit: Duration,
    ) -> Result<
        (PlainGuard<'a, LaneState>, WaitTimeoutResult),
        NeverPoisoned<(PlainGuard<'a, LaneState>, WaitTimeoutResult)>,
    > {
        self.waiters.fetch_add(1, Ordering::SeqCst);
        let woken = self.cv.wait_timeout(guard, limit);
        self.waiters.fetch_sub(1, Ordering::SeqCst);
        woken
    }

    /// Wake the waiters, if there are any. Call after the state they wait on
    /// changed under the lanes' lock.
    fn notify_all(&self) {
        if self.waiters.load(Ordering::SeqCst) > 0 {
            self.cv.notify_all();
        }
        if self.waiting.load(Ordering::SeqCst) {
            // Taken out of the lock before any is woken: a waker may run its task at once.
            let woken = {
                let mut wakers = self.wakers.lock().unwrap_or_else(|e| e.into_inner());
                self.waiting.store(false, Ordering::SeqCst);
                std::mem::take(&mut *wakers)
            };
            for waker in woken {
                waker.wake();
            }
        }
        if self.watched.load(Ordering::SeqCst) {
            // Cloned out of the lock, so that the call is made holding nothing of this queue's.
            let watcher = self
                .watcher
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(watcher) = watcher {
                watcher();
            }
        }
    }
}

struct LaneState {
    /// Transport messages that carry no sequence number and may pass whatever the lanes hold:
    /// the keepalive ([`OutboundTx::send_urgent`]). Each is a whole wire frame, taken before
    /// any lane's at the next frame boundary. Not counted against a lane's bound: a keepalive
    /// is a few bytes, and refusing one on a full lane is how a peer's lease is lost.
    urgent: VecDeque<Vec<u8>>,
    /// Each lane's frames, each with the priority it was sent at.
    lanes: [VecDeque<Entry>; Priority::NUM],
    /// Each lane's bound, in bytes.
    capacity: [usize; Priority::NUM],
    /// The bytes one batch holds, the unit a queue size counts in.
    batch_bytes: usize,
    /// R2924 — every frame goes to one lane: the session negotiated no QoS, and
    /// zenoh gives such a transport one queue. Which lane that is, and whether
    /// the queue starts that way, is [`Self::rule`]'s to say.
    single_lane: bool,
    /// What a lane stands for: a priority of the transmission pipeline, or a
    /// stream of the link ([`LaneRule`]).
    rule: LaneRule,
    /// Each lane's bytes queued or in flight.
    occupied: [usize; Priority::NUM],
    /// Each lane's bytes PROMISED to a sender that holds a [`Permit`] and has not yet sent its
    /// frame: room that is spoken for and not yet used. A lane has room for another permit
    /// while `occupied + reserved` is under its bound ([`LaneState::has_room`]), which is what
    /// lets a sender that waits for room and a sender that already has it never be given the
    /// same room twice.
    reserved: [usize; Priority::NUM],
    /// R2923 — each lane's CONGESTED mark, zenoh's per-priority
    /// `set_congested`: raised when a wait for room on the lane runs out,
    /// lowered when the writer frees some of it (zenoh's `refill`) or a later
    /// wait finds room. While it stands a droppable message is dropped without
    /// waiting.
    congested: [bool; Priority::NUM],
    /// R2952 (open-debt item 835) — each priority's BLOCK-FIRST slot, zenoh's
    /// per-link `block_first_waiters`: taken while a block-first message is
    /// being pushed in the background, so a second one at the same priority
    /// waits `wait_before_drop` for it and is dropped if it stays taken.
    /// Indexed by the message's own priority, as zenoh indexes it — not by
    /// lane, which a no-QoS session collapses to one.
    block_first: [bool; Priority::NUM],
    /// The bytes the writer holds in each lane, `None` where it holds none:
    /// still occupying the lane until the writer asks for the next item.
    ///
    /// R3366 — one entry per lane and not one frame, because a stream writer
    /// takes everything that is queued as one buffer ([`LaneState::take_next_packed`]),
    /// and that buffer holds frames of several lanes.
    in_flight: [Option<usize>; Priority::NUM],
    /// No further enqueue lands — set by the receiver's `close` (the seal).
    closed: bool,
    /// Live `OutboundTx` clones; the queue is finished once this reaches 0
    /// and the lanes are empty.
    senders: usize,
    /// ARCHITECTURE section 9.1 — frame buffers the writer is done with, kept to
    /// be lent again so a link in steady state allocates none. Bounded in count
    /// and in size (`spare_max`, `spare_keep_max`) so a burst of large
    /// frames cannot make a link hoard memory.
    ///
    /// Open-debt item 952 — one pool PER LANE, as upstream's stage keeps a refill ring per
    /// priority: a buffer comes back to the lane it was lent for, and a lane lends only its
    /// own. With one pool for every lane, a lazy queue's data lane was lent the buffers the
    /// handshake's control lane had made, and made none of its own when traffic wanted them,
    /// where upstream's makes them (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `None if self.batch_allocs < self.batch_config.0 => {`).
    spare: [Vec<Vec<u8>>; Priority::NUM],
    /// The most buffers each lane keeps spare: [`SPARE_MAX`] until the session's shape, then
    /// the lane's queue size in batches, the most upstream's stage of that priority ever makes
    /// (`reshape`). An `init` shape fills each lane to it up front (`allocate_batches`), and
    /// the buffers are kept for as long as the queue lives, as upstream keeps an `init`
    /// pipeline's.
    spare_max: [usize; Priority::NUM],
    /// The largest buffer kept spare: [`SPARE_CAPACITY_MAX`] until a sender asks for a buffer
    /// of the size the session builds its frames in (a batch), then that size up to
    /// [`SPARE_CAPACITY_CEIL`]. A buffer the link itself asked for is the one it will ask for
    /// again, and freeing it on the way back made every frame a fresh allocation of a batch.
    spare_keep_max: usize,
    /// The rest of a frame that a sender flushing its own message could not write all of
    /// (the link took part and would take no more), with its priority: the next thread
    /// that holds the role writes it before it takes anything else, so the bytes of the
    /// stream stay in order. Always `None` on a link with no inline write.
    carry: Option<(Priority, WireFrame)>,
    /// The number the next entry put on a lane is given: entries are numbered in the order they
    /// were queued, across lanes, so "queued before" is a comparison of two numbers.
    next_seq: u64,
    /// The FENCE ([`OutboundTx::fence`]): while a lane that is not the control lane holds an
    /// entry numbered below this, no entry numbered at or above it leaves, and those below it
    /// keep the order of control frames and data ([`Self::leaves_before`]). `0` is no fence,
    /// and an entry numbered below a fence that has been passed never comes back.
    fence: u64,
    /// The number the next entry had when the session was established ([`Self::reshape`]): an
    /// entry numbered below it is a step of the handshake, which leaves before anything the open
    /// session sends ([`Self::take_opening`]). `0` once none is queued.
    opened: u64,
    /// R3239 — ARCHITECTURE section 9.1 under `runtime-zero-copy`: the link's
    /// transmit pool, on a queue built by [`outbound_channel_pooled`] or
    /// [`outbound_channel_datagram`]. While it is here every frame a sender
    /// hands this queue lies in one of its slots ([`Entry::Batch`]), and a dry
    /// pool is back-pressure.
    #[cfg(feature = "runtime-zero-copy")]
    pool: Option<TxPools>,
    /// The id the next batch is given, so a lend can find its batch again.
    #[cfg(feature = "runtime-zero-copy")]
    next_batch: u64,
    /// The receiving half has been DROPPED (not merely sealed): nothing will
    /// ever write what is queued, so a batch a lend gives back goes home
    /// whatever it holds.
    #[cfg(feature = "runtime-zero-copy")]
    receiver_gone: bool,
}

/// One queued item of a lane.
enum Entry {
    /// A frame in a vector of its own, with the priority it was sent at and the number it was
    /// queued under ([`LaneState::next_seq`]).
    Heap(Priority, Vec<u8>, u64),
    /// R3239 — a slot of the link's transmit pool: frames back to back on a
    /// stream link, one datagram on a datagram link.
    #[cfg(feature = "runtime-zero-copy")]
    Batch(Batch),
}

impl Entry {
    /// The number this entry was queued under ([`LaneState::next_seq`]).
    fn seq(&self) -> u64 {
        match self {
            Entry::Heap(_, _, seq) => *seq,
            #[cfg(feature = "runtime-zero-copy")]
            Entry::Batch(batch) => batch.seq,
        }
    }

    /// A slot a lend opened and has written no frame into: nothing for the writer yet.
    fn holds_nothing_yet(&self) -> bool {
        match self {
            Entry::Heap(..) => false,
            #[cfg(feature = "runtime-zero-copy")]
            Entry::Batch(batch) => batch.lent && batch.fill == 0,
        }
    }
}

/// R3239 — a slot of a pooled queue while it is on its lane: the frames
/// written into it so far, and whether a lend is writing the next one.
///
/// On a stream link a sender appends to its lane's NEWEST batch while it has
/// room, no lend is in it and no fence ([`OutboundTx::fence`]) was raised after
/// it was queued, so frames pack into few slots and a slot is written by one
/// write; on a byte stream the concatenation is the wire. On a datagram
/// link a batch is one datagram. The slot is cpu-mut for as long as it is here,
/// which is the state the generated lifecycle gives a slot the CPU is still
/// writing.
#[cfg(feature = "runtime-zero-copy")]
struct Batch {
    /// The priority of the first frame in it (all of them, on a QoS lane).
    priority: Priority,
    /// The number the slot was queued under ([`LaneState::next_seq`]): that of its first frame,
    /// which later frames written into it do not change.
    seq: u64,
    id: u64,
    /// The size class and the slot's index in it.
    class: usize,
    idx: usize,
    /// The slot's bytes.
    cap: usize,
    /// First byte of the slot, from the pool.
    base: usize,
    /// R3264 — where the first frame starts in the slot: 0, except for a frame
    /// a link framed around its message in place ([`OutboundTx::commit_from`]),
    /// which starts where its header begins. Only a non-packing batch has any.
    offset: usize,
    /// Bytes of whole frames written into it, from `offset`.
    fill: usize,
    /// A lend is encoding a frame at `fill`: nothing else may write the slot,
    /// and the writer may not take it until the lend is committed or given back.
    lent: bool,
}

/// What a lane of a queue stands for, which decides the lane a frame takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LaneRule {
    /// A priority of the transmission pipeline: a lane per priority from the
    /// start, and a session that negotiated no QoS folds every priority onto the
    /// `Priority::DEFAULT` lane. Every link has one byte stream, or datagrams,
    /// so what a lane is decides only the order frames leave in.
    Pipeline,
    /// A STREAM of the link, for a link with one stream per priority: the
    /// Control lane is the stream the link opened with, and each other lane is
    /// its priority's own. Every frame takes the Control lane until a shape says
    /// the session negotiated QoS, and the whole session's when it did not.
    ///
    /// This is upstream's multistream QUIC link: its handshake reads and writes
    /// the bidirectional stream alone, and once established its pipeline writes
    /// each priority's queue on that priority's stream, where a non-QoS
    /// pipeline's one queue is index 0, `Priority::Control`, and so the
    /// bidirectional stream (`io/zenoh-transport/src/unicast/universal/link.rs`
    /// @ `Some(pipeline.priority()),` and `io/zenoh-transport/src/common/pipeline.rs`
    /// @ `priority: Priority::try_from(prio as u8).unwrap(),`). A frame keeps the
    /// lane it was queued on through a reshape, so the stream it leaves on is
    /// decided when it is queued, and a handshake frame the writer drains after
    /// the session's shape still leaves on the stream the peer reads it from.
    Streams,
}

/// What [`LaneState::take_next`] found.
enum Taken {
    /// A frame (or a batch of frames) for the writer, with its priority.
    Frame(Priority, Out),
    /// The highest lane with anything in it is waiting on a lend in progress.
    #[cfg(feature = "runtime-zero-copy")]
    Blocked,
    /// Nothing is queued.
    Empty,
}

impl Taken {
    /// The take, answered with the priority of `lane` in place of its first
    /// frame's: under [`LaneRule::Streams`] the lane is the stream the take is
    /// written on, which is not the frames' own priority for a frame queued
    /// before the session's shape or by a session without QoS.
    fn on_lane(self, lane: usize) -> Taken {
        match self {
            Taken::Frame(_, out) => Taken::Frame(Priority::from_wire(lane as u8), out),
            other => other,
        }
    }
}

/// The parts of a taken item; [`OutboundRx`] makes the [`WireFrame`].
enum Out {
    /// A frame in a vector, with the lane whose spare pool its buffer goes back to
    /// ([`LaneState::spare`]).
    Heap(Vec<u8>, usize),
    #[cfg(feature = "runtime-zero-copy")]
    Slot {
        class: usize,
        idx: usize,
        base: usize,
        len: usize,
    },
}

/// How many spare frame buffers a lane set keeps.
const SPARE_MAX: usize = 4;

/// The largest buffer worth keeping spare before the link has said what size it works in. A
/// frame buffer past it is freed instead, so the pool's worst case is
/// `SPARE_MAX * SPARE_CAPACITY_MAX` bytes per link, until [`OutboundTx::take_buffer`] is
/// asked for more (below).
const SPARE_CAPACITY_MAX: usize = 16 * 1024;

/// The most a link's own buffer size can raise the bound to: the largest frame the byte door
/// accepts (`u16::MAX`) and its length prefix. A request past it is not a size a frame has.
const SPARE_CAPACITY_CEIL: usize = u16::MAX as usize + 8;

impl LaneState {
    /// A spare buffer of `lane` with room for `min` bytes, if the lane keeps one: the smallest
    /// that fits, so a small frame does not take the one a large frame needs.
    fn take_spare(&mut self, lane: usize, min: usize) -> Option<Vec<u8>> {
        let pool = &mut self.spare[lane];
        let best = pool
            .iter()
            .enumerate()
            .filter(|(_, buf)| buf.capacity() >= min)
            .min_by_key(|(_, buf)| buf.capacity())
            .map(|(i, _)| i)?;
        Some(pool.swap_remove(best))
    }

    /// Keep `buf` to be lent again by `lane`, emptied, unless the lane's pool is full, the
    /// buffer is not worth keeping, or no frame can take the lane any more (a session without
    /// QoS has one lane, and the handshake's buffers coming back to another are freed).
    fn give_spare(&mut self, lane: usize, mut buf: Vec<u8>) {
        if buf.capacity() == 0
            || buf.capacity() > self.spare_keep_max
            || !self.reaches(lane)
            || self.spare[lane].len() >= self.spare_max[lane]
        {
            return;
        }
        buf.clear();
        self.spare[lane].push(buf);
    }

    /// Whether a frame queued from now on can take `lane`: every lane, except under a session
    /// that runs no QoS, whose frames all take its one lane.
    fn reaches(&self, lane: usize) -> bool {
        !self.single_lane || lane == self.single_lane_index()
    }

    /// R2924 — the lane a frame of `priority` takes: its own, or the one lane
    /// a non-QoS session has.
    fn lane_of(&self, priority: Priority) -> usize {
        if self.single_lane {
            self.single_lane_index()
        } else {
            priority.wire_byte() as usize
        }
    }

    /// The lane every frame takes while the queue has one: `Priority::DEFAULT`'s
    /// for the pipeline, whose one queue is sized as that priority's, and the
    /// Control lane when a lane is a stream, because the one stream such a link
    /// writes a non-QoS session on is the one it opened with.
    fn single_lane_index(&self) -> usize {
        match self.rule {
            LaneRule::Pipeline => Priority::DEFAULT.wire_byte() as usize,
            LaneRule::Streams => Priority::Control.wire_byte() as usize,
        }
    }

    /// R2924 — take the shape an established session gives its link. Frames
    /// already queued keep their lanes and drain as before; only the bounds
    /// and where new frames go change. What is queued now is the handshake's, which the
    /// session's urgent frames stay behind ([`Self::take_opening`]).
    fn reshape(&mut self, shape: wz_session_core::link::TxQueueShape) {
        self.opened = self.next_seq;
        self.single_lane = !shape.qos;
        self.batch_bytes = shape.batch_bytes;
        // A lane is bounded in the configured unit, not in the batch the link
        // sends (`TxQueueShape::queue_unit_bytes` says why).
        self.capacity = shape.sizes.map(|n| n * shape.queue_unit_bytes);
        if self.single_lane {
            // zenoh sizes a non-QoS transport's one queue by the DEFAULT
            // priority's size.
            let default = Priority::DEFAULT.wire_byte() as usize;
            self.capacity = [self.capacity[default]; Priority::NUM];
        }
        // Each lane keeps no more spare buffers than its queue holds batches, the most upstream's
        // stage of that priority makes; the lanes no frame can take any more keep none.
        for lane in 0..Priority::NUM {
            if self.reaches(lane) {
                self.spare_max[lane] = if self.single_lane {
                    shape.sizes[Priority::DEFAULT.wire_byte() as usize]
                } else {
                    shape.sizes[lane]
                };
                self.spare[lane].truncate(self.spare_max[lane]);
            } else {
                self.spare[lane] = Vec::new();
            }
        }
        // A pooled queue's slots were allocated with the queue, which is the `init` mode
        // already; a heap queue takes its batches now when the shape asks for them up front.
        #[cfg(feature = "runtime-zero-copy")]
        let pooled = self.pool.is_some();
        #[cfg(not(feature = "runtime-zero-copy"))]
        let pooled = false;
        if shape.pipeline.allocation == wz_session_core::link::QueueAllocation::Init && !pooled {
            self.allocate_batches(&shape);
        }
        #[cfg(feature = "runtime-zero-copy")]
        self.size_budgets();
    }

    /// Allocate, and keep spare, every batch the lanes a frame can reach may hold under
    /// `shape`: upstream's `init` mode, which fills each priority's refill ring with its size's
    /// worth of batches when the pipeline is made (`io/zenoh-transport/src/common/pipeline.rs`
    /// @ `for _ in 0..*num {`). A session that runs no QoS has the one lane its DEFAULT
    /// priority sizes, as upstream's non-QoS pipeline has one queue. Each buffer holds a batch
    /// and the length prefix of a stream frame, the size the session asks for when it builds
    /// a frame ([`OutboundTx::take_buffer`]), so its first frames allocate nothing.
    ///
    /// Each lane's batches are its own ([`LaneState::spare`]): `reshape` has set each reachable
    /// lane's bound to its size, and this fills it.
    fn allocate_batches(&mut self, shape: &wz_session_core::link::TxQueueShape) {
        let capacity = shape
            .batch_bytes
            .saturating_add(SPARE_CAPACITY_CEIL - u16::MAX as usize)
            .min(SPARE_CAPACITY_CEIL);
        self.spare_keep_max = self.spare_keep_max.max(capacity);
        for lane in 0..Priority::NUM {
            if !self.reaches(lane) {
                continue;
            }
            while self.spare[lane].len() < self.spare_max[lane] {
                self.spare[lane].push(Vec::with_capacity(capacity));
            }
        }
    }

    /// R3239 — size the pool's per-link slot budgets from the lanes this queue
    /// has now: one lane's bound when the session runs no QoS, every lane's
    /// otherwise (`link_tx_pool::TxPools::size_budgets` has the rule).
    #[cfg(feature = "runtime-zero-copy")]
    fn size_budgets(&mut self) {
        let lanes = if self.single_lane { 1 } else { Priority::NUM };
        let default = Priority::DEFAULT.wire_byte() as usize;
        let mut bounds = [0usize; Priority::NUM];
        for (i, bound) in bounds.iter_mut().take(lanes).enumerate() {
            *bound = if self.single_lane {
                self.capacity[default]
            } else {
                self.capacity[i]
            };
        }
        if let Some(pool) = self.pool.as_mut() {
            pool.size_budgets(&bounds[..lanes]);
        }
        self.reserve_lanes_for_the_pool();
    }

    /// R3247 — give every lane a frame can be queued on room for as many
    /// entries as the pool lets this link hold slots (`TxPools::budget`), so
    /// queueing a slot never grows a lane. A pooled lane's entries are its
    /// slots, one each, and any one lane may hold every slot the link may take,
    /// so that budget is the most entries a lane can have: reserved here, the
    /// lend and the byte door push onto a lane that never reallocates. Left to
    /// grow, a lane reallocated the first time a slower writer let it reach a
    /// depth it had not reached before, which is an allocation on the transmit
    /// path at the moment of a burst (measured: one in a burst past the slot
    /// budget, at the lane's first push past four entries).
    ///
    /// Run whenever the budgets are sized (at the pool's arrival and at every
    /// reshape), so the room follows the budget. A lane no frame can reach any
    /// more (the others, once the session runs one lane) keeps only what it
    /// still holds. A heap frame on a pooled queue (`send`, the websocket byte
    /// door) is outside this bound: it is an allocation of its own already.
    #[cfg(feature = "runtime-zero-copy")]
    fn reserve_lanes_for_the_pool(&mut self) {
        let Some(budget) = self.pool.as_ref().map(TxPools::budget) else {
            return;
        };
        let single_lane = self.single_lane;
        let single = self.single_lane_index();
        for (i, lane) in self.lanes.iter_mut().enumerate() {
            let reachable = !single_lane || i == single;
            let room = if reachable { budget } else { 0 };
            let want = room.max(lane.len());
            if lane.capacity() < want {
                lane.reserve_exact(want - lane.len());
            } else {
                lane.shrink_to(want);
            }
        }
    }

    /// Each lane's room for entries, for a test to see that queueing up to the
    /// pool's budget does not grow it.
    #[cfg(all(test, feature = "runtime-zero-copy"))]
    fn lane_capacities(&self) -> [usize; Priority::NUM] {
        std::array::from_fn(|i| self.lanes[i].capacity())
    }

    /// Take the next frame, highest priority first, after releasing the one
    /// the writer held. Returns whether room was freed, so the caller wakes
    /// senders waiting for it.
    ///
    /// R2929 — the frame comes with the priority it was sent at, which is not
    /// its lane's when the lanes are one.
    fn take_next(&mut self) -> (Taken, bool) {
        let freed = self.release_in_flight();
        // A keepalive passes every lane, at this frame boundary: zenoh's tx task writes it
        // between batches, and a lane it queued behind would hold it as long as the data.
        if let Some(first) = self.take_opening_or_urgent() {
            return (first, freed);
        }
        let before = self.leaves_before();
        for lane in 0..Priority::NUM {
            // While the fence holds, a frame queued after it waits with the control frame, which
            // strict priority sends ahead of it once the fence is passed: a lane above the one the
            // fence is owed would otherwise pass the control frame with frames sent after it.
            if !self.queued_before(lane, before) {
                continue;
            }
            match self.take_from(lane) {
                Taken::Empty => continue,
                taken => return (taken, freed),
            }
        }
        (Taken::Empty, freed)
    }

    /// The number for the entry about to be put on a lane.
    fn number(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        seq
    }

    /// The lane the control frames are on: its own, or the one lane of a session with no QoS.
    fn control_lane(&self) -> usize {
        self.lane_of(Priority::Control)
    }

    /// The number the next take stays below: no entry numbered at or above it may leave now.
    /// `u64::MAX`, which bounds nothing, unless the fence ([`OutboundTx::fence`]) holds, which
    /// it does while a lane that is not the control lane still has an entry queued before it was
    /// raised.
    ///
    /// While it holds, the control lane and the others leave in the order they were queued in,
    /// because one number stands for every fence that was raised: the data queued before the
    /// oldest control frame, that control frame ahead of the data queued after it (the puts on
    /// an alias it declares), and so on to the fence. So whichever side has the older front is
    /// bounded by the other's, and the side that waits has no entry below the bound.
    ///
    /// Lanes are FIFO, so a lane's first entry is its oldest. A fence that is found passed is
    /// dropped, so the common case, no fence, costs one compare.
    fn leaves_before(&mut self) -> u64 {
        if self.fence == 0 {
            return u64::MAX;
        }
        let control = self.control_lane();
        let data = (0..Priority::NUM)
            .filter(|&lane| lane != control)
            .filter_map(|lane| self.front(lane))
            .min()
            .filter(|&oldest| oldest < self.fence);
        let Some(data) = data else {
            self.fence = 0;
            return u64::MAX;
        };
        match self.front(control) {
            Some(control) if control < data => data,
            Some(control) => control.min(self.fence),
            None => self.fence,
        }
    }

    /// The number of the oldest frame of `lane`. A slot a lend has opened and written nothing
    /// into holds no frame yet (the session lends under the lock of the conduit it sends on, and
    /// raises the fence only after it has taken every conduit's lock, so no lend that matters is
    /// open); it is passed over as `take_from` passes it over, since waiting for it would be
    /// waiting for a commit or a give-back that wakes no one.
    fn front(&self, lane: usize) -> Option<u64> {
        self.lanes[lane]
            .iter()
            .find(|entry| !entry.holds_nothing_yet())
            .map(Entry::seq)
    }

    /// Whether the oldest frame of `lane` was queued before the entry numbered `before`. Lanes
    /// are FIFO, so the frames of a lane queued before it are the front of it.
    fn queued_before(&self, lane: usize, before: u64) -> bool {
        self.front(lane).is_some_and(|oldest| oldest < before)
    }

    /// The oldest step of the handshake still queued when the session was established, the
    /// acceptor's OpenAck, `None` when none is left. The peer awaits it and ends the
    /// establishment on any other message
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `"Received an invalid message in response to an OpenSyn on {}: {:?}",`), so neither the
    /// keepalive due at the establishment nor data a fence is owed goes ahead of it.
    fn take_opening(&mut self) -> Option<Taken> {
        if self.opened == 0 {
            return None;
        }
        let opened = self.opened;
        let Some(lane) = (0..Priority::NUM).find(|&lane| self.queued_before(lane, opened)) else {
            self.opened = 0;
            return None;
        };
        Some(self.take_from(lane).on_lane(lane))
    }

    /// What every take asks before the lanes: the handshake's last step, then the next urgent
    /// frame, the keepalive that passes the lanes. The step goes ahead only of what would pass it,
    /// an urgent frame: the lanes take it first otherwise, ahead of the data a fence is owed too
    /// ([`Self::leaves_before`]), and pack what is queued behind it.
    fn take_opening_or_urgent(&mut self) -> Option<Taken> {
        if !self.urgent.is_empty() {
            if let Some(opening) = self.take_opening() {
                return Some(opening);
            }
        }
        let home = self.lane_of(Priority::Control);
        self.urgent
            .pop_front()
            .map(|frame| Taken::Frame(Priority::Control, Out::Heap(frame, home)))
    }

    /// The urgent frames alone, made the taker's: what a thread that carries only the
    /// session's liveness takes ([`OutboundTx::send_urgent`]), so that it writes a keepalive,
    /// and the handshake's step it must follow, and never someone's data.
    fn take_urgent_only(&mut self) -> (Taken, bool) {
        let freed = self.release_in_flight();
        // With no urgent frame waiting, a step of the handshake is the writer's.
        if self.urgent.is_empty() {
            return (Taken::Empty, freed);
        }
        (self.take_opening_or_urgent().unwrap_or(Taken::Empty), freed)
    }

    /// The next item of `lane`, made the writer's.
    ///
    /// R3239 — on a pooled queue a batch a lend is writing into is not the
    /// writer's yet. One with nothing committed holds no frame, so the items
    /// behind it are taken past it (they are other conduits' frames: the lend's
    /// own conduit cannot have a later frame while its lend is open). One that
    /// already holds frames is waited for, because a later item of the lane may
    /// be a later frame of a conduit whose earlier one is in it.
    fn take_from(&mut self, lane: usize) -> Taken {
        #[cfg(feature = "runtime-zero-copy")]
        let at = {
            let mut at = None;
            for (i, entry) in self.lanes[lane].iter().enumerate() {
                match entry {
                    Entry::Batch(batch) if batch.lent && batch.fill == 0 => continue,
                    Entry::Batch(batch) if batch.lent => return Taken::Blocked,
                    _ => {
                        at = Some(i);
                        break;
                    }
                }
            }
            match at {
                Some(i) => i,
                None => return Taken::Empty,
            }
        };
        #[cfg(not(feature = "runtime-zero-copy"))]
        let at = 0;
        let Some(entry) = self.lanes[lane].remove(at) else {
            return Taken::Empty;
        };
        match entry {
            Entry::Heap(priority, frame, _) => {
                self.in_flight[lane] = Some(frame.len());
                Taken::Frame(priority, Out::Heap(frame, lane))
            }
            #[cfg(feature = "runtime-zero-copy")]
            Entry::Batch(batch) => {
                let pool = self
                    .pool
                    .as_mut()
                    .expect("a batch is queued only on a pooled queue");
                // Off its lane: no sender may write it again. Cpu-mut to
                // dma-armed-tx, and its address is the pool's own answer for an
                // armed slot.
                let base = pool
                    .class(batch.class)
                    .arm(batch.idx)
                    .expect("a queued batch is the CPU's, so it arms");
                self.in_flight[lane] = Some(batch.fill);
                Taken::Frame(
                    batch.priority,
                    Out::Slot {
                        class: batch.class,
                        idx: batch.idx,
                        base: base as usize + batch.offset,
                        len: batch.fill,
                    },
                )
            }
        }
    }

    /// R3239 — whether a frame could be given a slot: always on a heap queue;
    /// on a pooled one, while some class of the pool has a slot this link may
    /// take (free, and under its budget). Conservative by design: a frame that
    /// would have fit behind the newest batch is told "no room" too when the
    /// pool is out, because the answer is given before the frame's size is known.
    fn slot_room(&self) -> bool {
        #[cfg(feature = "runtime-zero-copy")]
        if let Some(pool) = self.pool.as_ref() {
            return pool.has_room();
        }
        true
    }

    /// R3264 — [`Self::slot_room`] once the frame's size is known: a slot of a
    /// class that holds `need` bytes, which is what a sender that is already
    /// waiting for a slot of its own must see before it goes on. Asking the
    /// question for ANY class here let a sender that needs the large class
    /// stop waiting because the small one had a slot, find none large, and go
    /// round again at full speed.
    #[cfg(feature = "runtime-zero-copy")]
    fn slot_room_for(&self, need: usize) -> bool {
        match self.pool.as_ref() {
            Some(pool) => pool.has_room_for(need),
            None => true,
        }
    }

    /// R2923 — the answer to `wait` on `lane` if it needs no waiting: the
    /// queue is closed, a droppable message meets the congested mark, the
    /// lane has room, or the request may not wait at all. `None` means the
    /// caller has to wait for the writer.
    /// Whether `lane` has room for one more frame: what it holds, and what is promised to a
    /// sender that has not sent yet, is under its bound, and a pooled queue has a slot. The one
    /// definition of room, asked by a sender that waits on a thread and by one that waits on a
    /// waker alike.
    fn has_room(&self, lane: usize) -> bool {
        self.occupied[lane] + self.reserved[lane] < self.capacity[lane] && self.slot_room()
    }

    fn room_at_once(&mut self, lane: usize, wait: RoomWait) -> Option<Room> {
        use wz_session_core::link::{lane_room_at_once, LinkRoom};
        if self.closed {
            return Some(Room::Closed);
        }
        // The mark and the room are the session core's rule, which the cooperative engine's group
        // queue reads too.
        let has_room = self.has_room(lane);
        lane_room_at_once(&mut self.congested[lane], has_room, wait).map(|room| match room {
            LinkRoom::Free => Room::Free,
            LinkRoom::Congested => Room::Congested,
            LinkRoom::Gone => Room::Closed,
        })
    }

    fn release_in_flight(&mut self) -> bool {
        let mut freed = false;
        for lane in 0..Priority::NUM {
            if let Some(bytes) = self.in_flight[lane].take() {
                self.occupied[lane] = self.occupied[lane].saturating_sub(bytes);
                // zenoh lowers the mark when a written batch returns to its
                // priority's pool (`fn refill(`), room or not.
                self.congested[lane] = false;
                freed = true;
            }
        }
        freed
    }

    /// R3366 — [`Self::take_next`] for a BYTE-STREAM writer: everything queued, up
    /// to `budget` bytes, as ONE buffer, in exactly the order `take_next` would
    /// have handed the frames out one by one.
    ///
    /// # Why this exists
    ///
    /// A writer that takes a frame, writes it and asks for the next pays one
    /// system call, one lock round and one wake-up per frame. Measured against
    /// the reference library on a small-message stream (8-byte payloads, a
    /// loopback link), that was one write of 30 bytes per message where the
    /// reference writes 8 KiB, and a publish rate fifty times lower. zenoh's
    /// transmission pipeline coalesces a burst of messages into a batch; this is
    /// that, at the queue.
    ///
    /// # Why it is correct on a byte stream
    ///
    /// Each frame is already the bytes the peer reads (its length prefix
    /// included), and a stream carries them back to back, so the concatenation of
    /// frames IS the wire the frames written one by one would have made. Nothing
    /// is added, reordered or split: a lane stays FIFO (a conduit's sequence
    /// numbers keep their order), the lanes are drained in the priority order
    /// `take_next` uses, and a frame that does not fit the budget stays queued for
    /// the next take whole. A DATAGRAM link must not use this (one frame is one
    /// datagram there), which is why it is a separate door and not a change to
    /// `take_next`.
    ///
    /// # No added latency
    ///
    /// It never waits for more to arrive: it takes what is queued when the writer
    /// asks, so a lone frame leaves at once and, being alone, is handed over
    /// as it is, without a copy. Frames pile up behind a write that is under
    /// way, and that backlog is what the next take packs.
    ///
    /// The bound's accounting is `take_next`'s: every packed frame stays in its
    /// lane's occupancy until the writer asks again.
    ///
    /// A pooled queue packs frames into its own batches already, so it is taken
    /// as `take_next` takes it.
    fn take_next_packed(&mut self, budget: usize) -> (Taken, bool) {
        #[cfg(feature = "runtime-zero-copy")]
        if self.pool.is_some() {
            return self.take_next();
        }
        let freed = self.release_in_flight();
        // The keepalive leaves alone, ahead of the lanes (see `take_next`).
        if let Some(first) = self.take_opening_or_urgent() {
            return (first, freed);
        }
        // Asked once, before any frame is taken: the take packs what may leave before the frames
        // that wait for it (see `leaves_before`) and none of those.
        let before = self.leaves_before();
        let lanes = 0..Priority::NUM;
        (self.pack_heap(lanes, budget, before), freed)
    }

    /// [`Self::take_next_packed`] for a writer that writes each lane on a stream
    /// of its own ([`LaneRule::Streams`]): the frames of ONE lane, packed as that
    /// method packs them, never joined to another lane's, because the two would
    /// be bytes of two streams. The lanes are visited in the same priority
    /// order, the keepalive still leaves first, and the fence still holds the
    /// control lane, so the order frames are taken in is `take_next`'s.
    ///
    /// The take is answered with its LANE's priority ([`Taken::on_lane`]), which
    /// is the stream it is written on. A keepalive is answered with
    /// `Priority::Control`, the stream upstream writes it on
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `let n = link.send(&message, Some(Priority::Control)).await?;`).
    ///
    /// A pooled queue's batches each hold one lane's frames already, so its lane
    /// is taken as `take_next` takes it.
    fn take_lane_packed(&mut self, budget: usize) -> (Taken, bool) {
        let freed = self.release_in_flight();
        if let Some(first) = self.take_opening_or_urgent() {
            return (first, freed);
        }
        let before = self.leaves_before();
        for lane in 0..Priority::NUM {
            if !self.queued_before(lane, before) {
                continue;
            }
            #[cfg(feature = "runtime-zero-copy")]
            let taken = if self.pool.is_some() {
                self.take_from(lane)
            } else {
                self.pack_heap(std::iter::once(lane), budget, before)
            };
            #[cfg(not(feature = "runtime-zero-copy"))]
            let taken = self.pack_heap(std::iter::once(lane), budget, before);
            match taken {
                Taken::Empty => continue,
                taken => return (taken.on_lane(lane), freed),
            }
        }
        (Taken::Empty, freed)
    }

    /// The heap frames at the front of `lanes`, in that order, as one buffer of
    /// at most `budget` bytes (`write_bound` for the first frame's size): the
    /// packing [`Self::take_next_packed`] and [`Self::take_lane_packed`] share.
    /// A frame that does not fit stays queued whole for the next take, and so
    /// does every frame of a later lane, so the lanes keep their order. A frame
    /// numbered `before` or later stays queued too, and with it the rest of its
    /// lane: the frames a held fence keeps behind its control frame.
    fn pack_heap(
        &mut self,
        lanes: impl Iterator<Item = usize>,
        budget: usize,
        before: u64,
    ) -> Taken {
        // What is queued now: the occupancy minus nothing, the previous take
        // having just been released by the caller.
        let queued: usize = self.occupied.iter().sum();
        // The first frame with the lane it was queued on, whose pool the take's buffer goes
        // back to: the first frame's own, or the joined one built for it.
        let mut first: Option<(Priority, usize, Vec<u8>)> = None;
        let mut joined: Option<Vec<u8>> = None;
        // What this take may weigh: the batch until the first frame is known, then
        // `write_bound` for its size (kept here, because the first frame's buffer is
        // emptied when the second is joined to it).
        let mut bound = budget;
        'lanes: for lane in lanes {
            while let Some(Entry::Heap(_, frame, seq)) = self.lanes[lane].front() {
                if *seq >= before {
                    continue 'lanes;
                }
                if let Some((_, _, head)) = first.as_ref() {
                    let so_far = joined.as_ref().map_or(head.len(), Vec::len);
                    if so_far.saturating_add(frame.len()) > bound {
                        break 'lanes;
                    }
                }
                let Some(Entry::Heap(priority, frame, _)) = self.lanes[lane].pop_front() else {
                    break;
                };
                self.in_flight[lane] = Some(self.in_flight[lane].unwrap_or(0) + frame.len());
                if first.is_none() {
                    // The first frame of the take: held as it is, in case it is
                    // the only one.
                    bound = write_bound(budget, frame.len());
                    first = Some((priority, lane, frame));
                    continue;
                }
                // A joined frame's buffer goes back to the lane it was queued on.
                if let Some(buffer) = joined.as_mut() {
                    buffer.extend_from_slice(&frame);
                    self.give_spare(lane, frame);
                    continue;
                }
                // The second frame: only now is there something to join.
                let (_, head_lane, head) = first.as_mut().expect("the first frame was held above");
                let head_lane = *head_lane;
                let mut buffer =
                    Vec::with_capacity(queued.min(bound).max(head.len() + frame.len()));
                buffer.extend_from_slice(head);
                buffer.extend_from_slice(&frame);
                let head = std::mem::take(head);
                self.give_spare(head_lane, head);
                self.give_spare(lane, frame);
                joined = Some(buffer);
            }
        }
        match (first, joined) {
            (None, _) => Taken::Empty,
            (Some((priority, lane, _)), Some(buffer)) => {
                Taken::Frame(priority, Out::Heap(buffer, lane))
            }
            (Some((priority, lane, frame)), None) => Taken::Frame(priority, Out::Heap(frame, lane)),
        }
    }
}

/// How many senders may be parked waiting for room at once, each on a thread the runtime handed
/// over for it (`block_in_place`): the bulkhead between a stopped reader and everyone else.
///
/// A parked sender's wait releases its worker, and the release is paid out of the runtime's
/// `max_blocking_threads` (50 in the wz pool, upstream's default; 512 in a plain tokio runtime).
/// Past that number the surplus holds workers again and starves the faces that share them
/// (measured: 24 parked senders on a cap of 8 cost an unrelated timer 1.18 s). A node therefore
/// does not let more park than it can release: a sender that finds the budget spent is answered
/// as congested at once, which for a message that may not be dropped is upstream's own verdict
/// for a lane that stays full (the session whose lane it is closes as unresponsive), reached
/// earlier and without a thread. The count of those refusals is [`ParkStats::refused`].
///
/// 32 is below both caps with room for the blocking tasks the runtime has besides: a host that
/// runs the faces on a runtime capped lower sets it lower ([`set_park_budget`]).
pub const DEFAULT_PARK_BUDGET: usize = 32;

/// The bulkhead's counts. One per node ([`NODE_PARK_BUDGET`]); a value of its own for a test.
pub struct ParkBudget {
    limit: AtomicUsize,
    parked: AtomicUsize,
    refused: AtomicU64,
}

/// What a [`ParkBudget`] holds now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParkStats {
    /// Senders that may park at once.
    pub limit: usize,
    /// Senders parked now.
    pub parked: usize,
    /// Senders turned away because the budget was spent, since the process started.
    pub refused: u64,
}

/// A parked sender's place in the budget; released when it stops waiting.
struct ParkPermit<'a>(&'a ParkBudget);

impl Drop for ParkPermit<'_> {
    fn drop(&mut self) {
        self.0.parked.fetch_sub(1, Ordering::AcqRel);
    }
}

impl ParkBudget {
    /// A budget of `limit` parked senders.
    pub const fn new(limit: usize) -> Self {
        Self {
            limit: AtomicUsize::new(limit),
            parked: AtomicUsize::new(0),
            refused: AtomicU64::new(0),
        }
    }

    /// Take a place, or count the refusal and say there is none.
    fn try_park(&self) -> Option<ParkPermit<'_>> {
        let limit = self.limit.load(Ordering::Acquire);
        let took = self
            .parked
            .try_update(Ordering::AcqRel, Ordering::Acquire, |parked| {
                (parked < limit).then_some(parked + 1)
            })
            .is_ok();
        if took {
            Some(ParkPermit(self))
        } else {
            self.refused.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    /// The budget's counts now.
    pub fn stats(&self) -> ParkStats {
        ParkStats {
            limit: self.limit.load(Ordering::Acquire),
            parked: self.parked.load(Ordering::Acquire),
            refused: self.refused.load(Ordering::Relaxed),
        }
    }
}

/// The node's bulkhead, read by every [`OutboundTx::link_room`] of the process.
pub static NODE_PARK_BUDGET: ParkBudget = ParkBudget::new(DEFAULT_PARK_BUDGET);

/// How many senders may park at once on this node. Zero turns every wait that would park into an
/// immediate congested answer.
pub fn set_park_budget(limit: usize) {
    NODE_PARK_BUDGET.limit.store(limit, Ordering::Release);
}

/// The node's bulkhead now: what the capacity report says about parked senders.
pub fn park_stats() -> ParkStats {
    NODE_PARK_BUDGET.stats()
}

/// R2921 — what [`OutboundTx::wait_for_room`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    /// The lane has room; the frame may be enqueued.
    Free,
    /// The lane stayed full for the whole wait.
    Congested,
    /// The queue is closed; nothing more will be written.
    Closed,
}

/// The receiver half of [`outbound_channel`] was closed (the queue sealed),
/// or dropped; the frame was not enqueued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundClosed(pub Vec<u8>);

impl std::fmt::Display for OutboundClosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "outbound queue closed")
    }
}

/// The sending half of [`outbound_channel`]. Cloneable; the queue ends when
/// every clone has dropped (or the receiver sealed it).
pub struct OutboundTx {
    shared: Arc<Lanes>,
}

/// Why a reservation was not given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReserveError {
    /// The lane has no room now. [`OutboundTx::try_reserve`] answers it at once;
    /// [`OutboundTx::poll_reserve`] waits for the room instead.
    Full,
    /// The queue is closed: nothing more will be written on this link.
    Closed,
}

/// Room on a lane, promised to one sender: the right to enqueue one frame without asking again.
///
/// This is the reservation of a bounded channel (Tokio's `mpsc::Sender::reserve`, a `Sink`'s
/// `poll_ready` before `start_send`). Asking for room and using it are two steps so that a
/// sender can wait for the first WITHOUT holding what the second needs: a session takes its
/// conduit's lock, mints a sequence number and emits under it, and cannot wait for room under
/// that lock on a thread that has to go on, so it gets its [`Permit`] first and sends under
/// the lock with nothing left to wait for.
///
/// The lane counts what a permit promises as occupied until it is used or dropped
/// (`LaneState::has_room`), by the unit the lane was shaped in when the permit was given, so
/// that what is given back is what was taken whatever the queue is reshaped to meanwhile.
/// Dropping an unused permit returns the room and wakes whoever waits for it.
#[must_use = "a permit that is dropped at once promises nothing: send with it, or do not ask"]
pub struct Permit {
    shared: Arc<Lanes>,
    lane: usize,
    unit: usize,
}

impl Drop for Permit {
    fn drop(&mut self) {
        // A destructor that panics while a test unwinds aborts the process: no `expect`.
        if let Ok(mut st) = self.shared.state.lock() {
            st.reserved[self.lane] = st.reserved[self.lane].saturating_sub(self.unit);
        }
        self.shared.room.notify_all();
    }
}

impl OutboundTx {
    /// Promise one frame of room on `priority`'s lane if there is some now, without waiting.
    pub fn try_reserve(&self, priority: Priority) -> Result<Permit, ReserveError> {
        let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
        self.reserve_in(&mut st, priority)
    }

    /// [`Self::try_reserve`] as the seam a session reserves through
    /// (`BoxedLinkDriver::try_reserve_room`, which every write driver over this queue answers
    /// with): the room is promised until the returned permit drops, a lane with no room and a
    /// closed queue are both `None`, and the lane is not marked congested by the question.
    ///
    /// The frame sent under the permit goes through the queue's ordinary doors while the permit
    /// is held, and the permit's drop gives the promise back after it: for that interval the lane
    /// counts the frame and the promise both, which can only make it look fuller than it is.
    pub fn try_reserve_room(
        &self,
        priority: Priority,
    ) -> Option<wz_session_core::link::RoomPermit> {
        self.try_reserve(priority)
            .ok()
            .map(wz_session_core::link::RoomPermit::held)
    }

    /// [`Self::try_reserve`], and when there is no room, the waker of `cx` is woken when there
    /// may be, which is when the writer takes a frame, a permit is dropped, or the queue closes.
    /// The task then asks again: a wake-up is a reason to ask and not a grant, since another
    /// sender may have taken the room first.
    ///
    /// The deadline is the caller's. A link that decided how long a message may wait would have
    /// to know whether the message may be dropped and whether it is the first of a chain; the
    /// caller knows both and wraps this in the timeout it has (`tokio::time::timeout`, or a
    /// blocking adapter's own).
    pub fn poll_reserve(
        &self,
        cx: &mut std::task::Context<'_>,
        priority: Priority,
    ) -> std::task::Poll<Result<Permit, ReserveError>> {
        let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
        match self.reserve_in(&mut st, priority) {
            Err(ReserveError::Full) => {
                // Registered under the lock the room was found missing under, which is what
                // keeps a notice from slipping between the check and the registration.
                self.shared.room.register(cx.waker());
                std::task::Poll::Pending
            }
            other => std::task::Poll::Ready(other),
        }
    }

    fn reserve_in(&self, st: &mut LaneState, priority: Priority) -> Result<Permit, ReserveError> {
        if st.closed {
            return Err(ReserveError::Closed);
        }
        let lane = st.lane_of(priority);
        if !st.has_room(lane) {
            return Err(ReserveError::Full);
        }
        // One batch is what a frame may carry; it is what the lane's bound is counted in.
        let unit = st.batch_bytes.max(1);
        st.reserved[lane] += unit;
        // As a wait that finds room lowers the mark (zenoh's `refill`).
        st.congested[lane] = false;
        Ok(Permit {
            shared: Arc::clone(&self.shared),
            lane,
            unit,
        })
    }

    /// Enqueue `frame` on `priority`'s lane with the room `permit` promised, which turns from
    /// promised into occupied. A closed queue gives the frame back, and the permit is returned
    /// with it dropped.
    pub fn send_reserved(
        &self,
        mut permit: Permit,
        priority: Priority,
        frame: Vec<u8>,
    ) -> Result<(), OutboundClosed> {
        debug_assert!(
            Arc::ptr_eq(&permit.shared, &self.shared),
            "a permit is for the queue that gave it"
        );
        let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
        // What was promised is given back in the same step as what is used is counted, under
        // one lock, so that no one sees the room twice or not at all. The permit then holds
        // nothing, and its `Drop`, which runs when this function ends and the lock is let go,
        // gives back nothing.
        let unit = std::mem::take(&mut permit.unit);
        st.reserved[permit.lane] = st.reserved[permit.lane].saturating_sub(unit);
        if st.closed {
            return Err(OutboundClosed(frame));
        }
        let lane = st.lane_of(priority);
        st.occupied[lane] += frame.len();
        let seq = st.number();
        st.lanes[lane].push_back(Entry::Heap(priority, frame, seq));
        drop(st);
        self.shared.frame_landed();
        Ok(())
    }

    /// Whether `priority`'s lane is marked congested (R2923): a wait for room on it ran out and
    /// the writer has not freed any since. A sender that owns its deadline asks, for a message
    /// that may be dropped, before it waits at all, as zenoh does.
    pub fn is_congested(&self, priority: Priority) -> bool {
        let st = self.shared.state.lock().expect("outbound lanes poisoned");
        st.congested[st.lane_of(priority)]
    }

    /// Mark `priority`'s lane congested: a wait the caller owns ran out. The writer freeing room,
    /// or a later reservation, lowers it.
    pub fn mark_congested(&self, priority: Priority) {
        let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
        let lane = st.lane_of(priority);
        st.congested[lane] = true;
    }

    /// An empty buffer with room for at least `min_capacity` bytes, to build a
    /// frame in: one the writer has finished with when the lane a frame of `priority` takes
    /// keeps one that fits, a fresh allocation otherwise. A lane lends only the buffers that
    /// came back to it (open-debt item 952), as upstream's stage of a priority refills from
    /// its own ring.
    pub fn take_buffer(&self, priority: Priority, min_capacity: usize) -> Vec<u8> {
        let spare = {
            let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
            // The size asked for is the size the session builds its frames in, and the
            // buffer comes back to the pool at that size: keep what is asked for.
            st.spare_keep_max = st.spare_keep_max.max(min_capacity.min(SPARE_CAPACITY_CEIL));
            let lane = st.lane_of(priority);
            st.take_spare(lane, min_capacity)
        };
        spare.unwrap_or_else(|| Vec::with_capacity(min_capacity))
    }

    /// Give back a buffer that was taken with [`Self::take_buffer`] for `priority` and never
    /// sent (a lend that was abandoned), so its lane lends it again and it is not freed.
    pub fn return_buffer(&self, priority: Priority, buf: Vec<u8>) {
        let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
        let lane = st.lane_of(priority);
        st.give_spare(lane, buf);
    }

    /// How many spare buffers are kept, over every lane. For a test to wait until the writer
    /// has given one back.
    #[cfg(test)]
    pub(crate) fn spare_count(&self) -> usize {
        self.shared
            .state
            .lock()
            .expect("outbound lanes poisoned")
            .spare
            .iter()
            .map(Vec::len)
            .sum()
    }

    /// Have the writer run `hook` whenever it is about to wait with nothing queued: the
    /// session's flush of the batch frames it holds, which hands them to this queue.
    ///
    /// The writer holds nothing of the queue's while it runs the hook, so the hook may send
    /// into the queue. A second call replaces the first (a link that is swapped under a live
    /// session installs the new session's hook).
    pub fn set_idle_hook(&self, hook: IdleHook) {
        *self.shared.idle_hook.lock().expect("idle hook poisoned") = Some(hook);
    }

    /// Tell the writer that the hook has something to flush, once per spell in which it is
    /// asleep or busy: while the flag stands, a sender that stages another message finds it
    /// set and costs one load. The writer clears it just before it runs the hook, so a
    /// message staged after that wakes it again.
    ///
    /// On a link with an inline write ([`Self::set_inline_write`]), a lone message is not left
    /// to the writer: see `flush_inline`.
    pub fn wake_for_flush(&self) {
        let staged = self
            .shared
            .staged
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        if !self.shared.flush_wanted.load(Ordering::Relaxed)
            && !self.shared.flush_wanted.swap(true, Ordering::SeqCst)
        {
            // The first message staged since the writer's last flush: the open frames' first
            // write, which the batching time limit counts from.
            self.shared
                .first_staged_ns
                .store(self.shared.now_ns(), Ordering::Relaxed);
            if !self.flush_inline(staged) {
                self.shared.ready.notify_one();
            }
        }
    }

    /// Give the queue a way to put bytes on the link from the thread of a sender
    /// ([`InlineWrite`]). Once, before the first frame; a second call is ignored.
    pub fn set_inline_write(&self, sink: Arc<dyn InlineWrite>) {
        let _ = self.shared.inline.set(sink);
    }

    /// Give the queue its link's count of what the link's reader took off the wire
    /// ([`LinkHearing`]), by which a sender's own write tells a turn of a conversation from a
    /// stream. Once, before the first frame; a second call is ignored. Its one caller is the
    /// TCP link's pipeline (`crate::link_pipeline`); the tests set it by hand.
    #[cfg(any(feature = "transport-link-tcp", test))]
    pub(crate) fn set_hearing(&self, hearing: LinkHearing) {
        let _ = self.shared.hearing.set(hearing);
    }

    /// Leave every data frame of this queue to its writer from now on: a sender stages and wakes
    /// the writer, and writes neither its own lone message (`flush_inline`) nor a datagram it
    /// lands on its own thread. What a router asks of the link of each face it routes to
    /// ([`wz_session_core::link::BoxedLinkDriver::tx_writer_only`]). An urgent frame is still
    /// written from the thread that sends it ([`Self::send_urgent`]): that thread carries
    /// liveness and no data.
    pub fn set_writer_only(&self) {
        self.shared.writer_only.store(true, Ordering::Relaxed);
    }

    /// Flush the message this sender has just staged, and write it, on the sender's own
    /// thread: the writer is a thread asleep in the runtime, and waking it, running its task
    /// and handing the frame over cost two thread hops and a system call per message in
    /// the round trip of a request and its reply. Answers whether it did; when it did not, the
    /// caller wakes the writer as it always did, and nothing has been taken.
    ///
    /// Only for a message that is alone: `staged` is the count with this message in it, and
    /// when more than a couple were staged since the last flush the traffic is a stream, which
    /// the writer coalesces into large writes and a flush per message would turn into a system
    /// call per message. Only when the role is free (`Lanes::role`): a writer that is mid-write
    /// finds the flush request this sender raised when it looks for work. Only on a link that
    /// has an inline write, which writes without waiting; a write the link takes part of
    /// leaves the rest in the queue's carry for the writer, who is woken. Never on a queue whose
    /// data is its writer's alone ([`Self::set_writer_only`]), whatever the timing.
    fn flush_inline(&self, staged: u64) -> bool {
        let shared = &self.shared;
        let Some(sink) = shared.inline.get() else {
            return false;
        };
        if shared.writer_only.load(Ordering::Relaxed) {
            return false;
        }
        let since = staged.wrapping_sub(shared.staged_at_flush.load(Ordering::Relaxed));
        if since > LONE_STAGED_MAX {
            return false;
        }
        // Counting what was staged is not enough to tell a lone message from a stream: one
        // sender of a stream always finds just its own message staged since the last flush.
        if !shared.a_sender_may_write() {
            return false;
        }
        let Some(role) = shared.try_acquire_role() else {
            return false;
        };
        if shared.state.lock().expect("outbound lanes poisoned").closed {
            return false;
        }
        shared.staged_at_flush.store(staged, Ordering::Relaxed);
        // This flush answers the request that brought us here, and a message staged while it
        // runs raises the flag again for the writer.
        shared.flush_wanted.store(false, Ordering::SeqCst);
        let step = InlineStep::enter();
        let hook = shared.idle_hook.lock().expect("idle hook poisoned").clone();
        if let Some(hook) = hook {
            hook();
        }
        let left = shared.write_inline(sink.as_ref());
        drop(step);
        drop(role);
        shared.mark_flushed();
        // Work the writer must see: the rest of a frame, a frame a lend completed behind our
        // take, a request raised while we held the role.
        if left || shared.has_queued() || shared.flush_wanted.load(Ordering::SeqCst) {
            shared.ready.notify_one();
        }
        true
    }

    /// Queue `frame` as an URGENT frame: a whole wire frame that carries no sequence number (the
    /// keepalive), which the writer takes ahead of every lane at its next frame boundary, as
    /// zenoh's tx task writes a keepalive between batches. Only what was queued before the link
    /// took its established shape ([`Self::reshape`]), the handshake, leaves before it. It is
    /// not counted against a lane's bound and is never refused for room.
    ///
    /// The writer of a link whose runtime is short of CPU may not run for seconds, and a
    /// keepalive that waits for it is a peer's lease spent for nothing; so on a link that can be
    /// written from another thread ([`InlineWrite`]) it is written from the calling thread now,
    /// when the writer does not hold the role mid-write. When it cannot be, it stays queued
    /// and the writer, woken here, takes it first.
    pub fn send_urgent(&self, frame: Vec<u8>) -> Result<(), OutboundClosed> {
        {
            let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
            if st.closed {
                return Err(OutboundClosed(frame));
            }
            st.urgent.push_back(frame);
        }
        self.shared.frame_landed();
        self.flush_urgent_inline();
        Ok(())
    }

    /// Write the urgent frames on THIS thread, and only them: the thread that does it carries
    /// session liveness and never takes on data. A write the link takes part of leaves the
    /// rest in the carry, which the writer finishes first and is woken to.
    fn flush_urgent_inline(&self) {
        let shared = &self.shared;
        let Some(sink) = shared.inline.get() else {
            return;
        };
        let Some(role) = shared.try_acquire_role() else {
            return;
        };
        if shared.state.lock().expect("outbound lanes poisoned").closed {
            return;
        }
        let left = shared.write_inline_scope(sink.as_ref(), InlineScope::Urgent);
        drop(role);
        // The writer is owed a wake for what this left (the rest of a frame, an urgent frame the
        // link would not take), not for the data it was woken for when that was queued.
        let urgent_left = !shared
            .state
            .lock()
            .expect("outbound lanes poisoned")
            .urgent
            .is_empty();
        if left || urgent_left {
            shared.ready.notify_one();
        }
    }

    /// How long ago, in milliseconds, a write of this queue's frames last finished, or `None`
    /// when none has. A frame still queued has not been written: this is when the LINE last
    /// spoke, which is what a keepalive must measure and the time a frame was enqueued is not
    /// ([`wz_session_core::link::BoxedLinkDriver::ms_since_wire_write`]).
    pub fn ms_since_wire_write(&self) -> Option<u64> {
        self.shared.ms_since_wire_write()
    }

    /// Enqueue `frame` on `priority`'s lane, whatever the lane holds.
    pub fn send(&self, priority: Priority, frame: Vec<u8>) -> Result<(), OutboundClosed> {
        let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
        if st.closed {
            return Err(OutboundClosed(frame));
        }
        let lane = st.lane_of(priority);
        st.occupied[lane] += frame.len();
        let seq = st.number();
        st.lanes[lane].push_back(Entry::Heap(priority, frame, seq));
        drop(st);
        self.shared.frame_landed();
        Ok(())
    }

    /// Raise the FENCE: what is on the lanes now leaves before any control frame queued from now
    /// on, however full the other lanes are, and keeps its order with the control frames already
    /// queued: a declaration still on its lane leaves ahead of the puts that were queued after it.
    ///
    /// The lanes are served in strict priority, so a control frame (a declaration, its
    /// retraction) leaves ahead of every data frame that is queued, including the ones that were
    /// queued first. For a declaration that is what is wanted; for a retraction it is a break
    /// of order: the peer reads "the alias is gone" before the puts that name it, and drops
    /// them as sent on an alias it does not know (measured against zenoh-c, which logs
    /// `Route data with unknown scope`). The session raises the fence when it hands a control
    /// message to the link, after it has handed over everything it staged before it, which makes
    /// a control message a barrier in the order of the wire as it already is in the order of
    /// the conduits.
    ///
    /// Only a data frame QUEUED BEFORE the fence is waited for, so the wait is bounded by what
    /// the lanes held at that instant and no data queued later can prolong it. Data queued
    /// later waits with the control frame instead, whatever its priority, and is not packed
    /// into a buffer or a slot that was queued before the fence: the session's barrier sends a
    /// declaration ahead of the puts that name it, and a put that left first would reach a peer
    /// that cannot resolve its key. The keepalive
    /// ([`Self::send_urgent`]) is not held, and a session with no QoS has one lane, which is a
    /// FIFO already.
    pub fn fence(&self) {
        let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
        st.fence = st.next_seq;
    }

    /// R2921 — wait for `priority`'s lane to have room, zenoh's "wait for an
    /// available batch until deadline". A lane has room while what it holds is
    /// under its bound; a frame then takes it even if it carries the lane past
    /// the bound, as a batch that exists is filled whole. A wait of zero asks
    /// without waiting.
    ///
    /// R2923 — and the lane's congested mark decides whether a droppable
    /// message waits at all, as zenoh's does
    /// (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `if msg.is_droppable() && self.status.is_congested(priority) {`): while
    /// the mark stands it is answered `Congested` at once. A wait that runs
    /// out raises the mark, whichever kind of message it was; one that finds
    /// room lowers it.
    pub fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> Room {
        let deadline = Instant::now() + Duration::from_micros(wait.wait_us());
        let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
        let lane = st.lane_of(priority);
        if let Some(room) = st.room_at_once(lane, wait) {
            return room;
        }
        // Waiting now: the mark is consulted once, on entry, as zenoh consults
        // it before it waits and not while it does.
        loop {
            if st.closed {
                return Room::Closed;
            }
            if st.has_room(lane) {
                st.congested[lane] = false;
                return Room::Free;
            }
            let now = Instant::now();
            if now >= deadline {
                st.congested[lane] = true;
                return Room::Congested;
            }
            st = self
                .shared
                .room
                .wait_timeout(st, deadline - now)
                .expect("outbound lanes poisoned")
                .0;
        }
    }

    /// R2952 (open-debt item 835) — take `priority`'s block-first slot, waiting
    /// up to `wait_us` for it, as zenoh's
    /// `block_first_waiters[priority].wait_timeout(wait_before_drop)` does.
    /// `false` when it stays taken or the queue closes.
    ///
    /// The wait releases a multi-thread runtime's worker exactly as
    /// [`Self::link_room`] does, and for the same reason: the background push
    /// that would free the slot may be queued behind the waiter.
    pub fn block_first_acquire(&self, priority: Priority, wait_us: u64) -> bool {
        let slot = usize::from(priority.wire_byte());
        let take = || {
            let deadline = Instant::now() + Duration::from_micros(wait_us);
            let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
            loop {
                if st.closed {
                    return false;
                }
                if !st.block_first[slot] {
                    st.block_first[slot] = true;
                    return true;
                }
                let now = Instant::now();
                if now >= deadline {
                    return false;
                }
                st = self
                    .shared
                    .room
                    .wait_timeout(st, deadline - now)
                    .expect("outbound lanes poisoned")
                    .0;
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(take)
            }
            _ => take(),
        }
    }

    /// R2952 — give `priority`'s block-first slot back and wake whoever waits
    /// for it: zenoh's `block_first_notifier.notify()`.
    pub fn block_first_release(&self, priority: Priority) {
        let slot = usize::from(priority.wire_byte());
        let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
        st.block_first[slot] = false;
        drop(st);
        self.shared.room.notify_all();
    }

    /// [`Self::wait_for_room`] in the terms of the session's link seam
    /// (`BoxedLinkDriver::wait_for_room`), which every write driver over this
    /// queue answers with.
    ///
    /// R2926 — with how long the ask waited, measured here, where the waiting
    /// is done.
    pub fn link_room(
        &self,
        priority: Priority,
        wait: RoomWait,
    ) -> wz_session_core::link::RoomAnswer {
        self.link_room_in(&NODE_PARK_BUDGET, priority, wait)
    }

    /// [`Self::link_room`] with the bulkhead `budget` instead of the node's.
    pub fn link_room_in(
        &self,
        budget: &ParkBudget,
        priority: Priority,
        wait: RoomWait,
    ) -> wz_session_core::link::RoomAnswer {
        use wz_session_core::link::{LinkRoom, RoomAnswer};
        let started = Instant::now();
        // R2923 — a sender that has to WAIT is usually on a runtime worker, and
        // the writer that would free the lane may be queued behind it on that
        // same worker. On a multi-thread runtime the wait therefore releases
        // the worker (`block_in_place`), as zenoh's blocking put does; a request
        // the lane can answer at once never leaves it. A current-thread runtime
        // has no second worker to hand the task to, so there the wait runs to
        // its deadline — the congestion verdict it was asked for.
        let at_once = {
            let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
            let lane = st.lane_of(priority);
            st.room_at_once(lane, wait)
        };
        let room = match at_once {
            Some(room) => room,
            None => {
                let wait = || self.wait_for_room(priority, wait);
                match tokio::runtime::Handle::try_current() {
                    Ok(handle)
                        if handle.runtime_flavor()
                            == tokio::runtime::RuntimeFlavor::MultiThread =>
                    {
                        // The release is paid from the runtime's blocking threads, so it is
                        // rationed: a sender that finds none left is answered congested now.
                        match budget.try_park() {
                            Some(_place) => tokio::task::block_in_place(wait),
                            None => Room::Congested,
                        }
                    }
                    _ => wait(),
                }
            }
        };
        let room = match room {
            Room::Free => LinkRoom::Free,
            Room::Congested => LinkRoom::Congested,
            Room::Closed => LinkRoom::Gone,
        };
        RoomAnswer {
            room,
            waited_us: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
        }
    }

    /// Have `waker` called whenever room is made on this queue (the writer took a frame, or the
    /// queue was reshaped or closed), or stop calling the one there is when given `None`
    /// (`BoxedLinkDriver::watch_room`, which every write driver over this queue answers with).
    /// The call is made on the thread that made the room, holding nothing of the queue's.
    pub fn watch_room(&self, waker: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.shared.room.watch(waker);
    }

    /// R2924 — give the queue the shape its established session needs
    /// (`BoxedLinkDriver::shape_tx_queue`), which every write driver over this
    /// queue answers with. Senders waiting for room re-read the new bounds.
    pub fn reshape(&self, shape: wz_session_core::link::TxQueueShape) {
        self.shared
            .batching_time_limit_us
            .store(shape.pipeline.batching_time_limit_us, Ordering::Relaxed);
        self.shared
            .state
            .lock()
            .expect("outbound lanes poisoned")
            .reshape(shape);
        self.shared.room.notify_all();
    }

    /// Whether the receiving side has closed the queue.
    pub fn is_closed(&self) -> bool {
        self.shared
            .state
            .lock()
            .expect("outbound lanes poisoned")
            .closed
    }
}

/// R3239 — why a pooled queue refused a frame.
#[cfg(feature = "runtime-zero-copy")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PooledSendError {
    /// The queue is closed (sealed or its receiver gone): nothing more is
    /// written.
    Closed,
    /// The frame is larger than the pool's largest slot. A stream frame never
    /// is (that slot holds the largest one, `link_tx_pool::MAX_STREAM_FRAME`),
    /// nor is a datagram, so this is a caller that bypassed the write half's own
    /// length guard.
    TooLarge,
    /// The link's encoder could not write the frame (`OutboundTx::send_encoded`);
    /// nothing was queued.
    Unencodable,
}

#[cfg(feature = "runtime-zero-copy")]
impl std::fmt::Display for PooledSendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => write!(f, "outbound queue closed"),
            Self::TooLarge => write!(f, "frame larger than a transmit slot"),
            Self::Unencodable => write!(f, "frame could not be encoded"),
        }
    }
}

/// R3239 — the part of a pooled lane's slot a sender has been lent to encode
/// one frame into. Consumed by [`OutboundTx::commit`] or
/// [`OutboundTx::abort_lend`]; until one of them runs, nothing else writes those
/// bytes and the writer does not take the slot.
#[cfg(feature = "runtime-zero-copy")]
#[derive(Debug)]
pub struct TxLend {
    lane: usize,
    batch: u64,
    base: usize,
    cap: usize,
}

#[cfg(feature = "runtime-zero-copy")]
impl TxLend {
    /// The first byte the frame may be written at.
    pub fn base(&self) -> *mut u8 {
        self.base as *mut u8
    }

    /// How many bytes may be written from [`Self::base`].
    pub fn capacity(&self) -> usize {
        self.cap
    }
}

/// R3239 — the pooled queue's sender side. Every method here is for a queue
/// built by [`outbound_channel_pooled`]; on a heap queue they answer as a link
/// that lends nothing.
#[cfg(feature = "runtime-zero-copy")]
impl OutboundTx {
    /// Whether this queue keeps its frames in a transmit pool.
    pub fn is_pooled(&self) -> bool {
        self.shared
            .state
            .lock()
            .expect("outbound lanes poisoned")
            .pool
            .is_some()
    }

    /// What the pool has done, and how many of its slots are free now, by the
    /// pool's own count, over every class. `None` on a heap queue.
    pub fn tx_pool_stats(&self) -> Option<(TxPoolStats, usize)> {
        let st = self.shared.state.lock().expect("outbound lanes poisoned");
        st.pool
            .as_ref()
            .map(|pool| (pool.stats(), pool.free_count()))
    }

    /// Each lane's room for entries, read under the lock (a test's view of
    /// `LaneState::reserve_lanes_for_the_pool`).
    #[cfg(test)]
    pub(crate) fn lane_capacities(&self) -> [usize; Priority::NUM] {
        self.shared
            .state
            .lock()
            .expect("outbound lanes poisoned")
            .lane_capacities()
    }

    /// Slots in the pool, over every class. `None` on a heap queue.
    pub fn tx_pool_capacity(&self) -> Option<usize> {
        let st = self.shared.state.lock().expect("outbound lanes poisoned");
        st.pool.as_ref().map(TxPools::capacity)
    }

    /// Class `class`'s counters, free slots and budget. `None` on a heap queue
    /// or past the classes.
    pub fn tx_class_stats(&self, class: usize) -> Option<(TxPoolStats, usize, usize)> {
        let st = self.shared.state.lock().expect("outbound lanes poisoned");
        let pool = st.pool.as_ref()?;
        (class < pool.classes()).then(|| {
            let c = pool.class_ref(class);
            (c.stats(), c.free_count(), c.budget())
        })
    }

    /// The lifecycle state the pool's emit records for slot `idx` of class
    /// `class`.
    pub fn tx_slot_state(&self, class: usize, idx: usize) -> Option<TxSlotState> {
        let st = self.shared.state.lock().expect("outbound lanes poisoned");
        let pool = st.pool.as_ref()?;
        (class < pool.classes())
            .then(|| pool.class_ref(class).slot_state(idx))
            .flatten()
    }

    /// Enqueue the frame `prefix` + `payload` on `priority`'s lane by COPYING it
    /// into a slot: on a stream pool behind the frames of the lane's newest batch
    /// when it has room and no lend is in it, else (and always on a datagram
    /// pool) into a fresh slot of the smallest class that holds it. This is the byte door
    /// of a pooled queue, and like [`Self::send`] it does not ask for room: a
    /// frame that must not wait for room (a keep-alive, a close) is taken as it
    /// is. When the pool is dry it waits for the writer to free a slot, as
    /// upstream's transport messages wait for a batch, and gives up only when
    /// the queue closes.
    pub fn send_framed(
        &self,
        priority: Priority,
        prefix: &[u8],
        payload: &[u8],
    ) -> Result<(), PooledSendError> {
        let need = prefix.len() + payload.len();
        self.send_encoded(priority, need, |dst| {
            dst[..prefix.len()].copy_from_slice(prefix);
            dst[prefix.len()..need].copy_from_slice(payload);
            Some(need)
        })
    }

    /// R3239 — [`Self::send_framed`] for a frame the LINK encodes: `encode` is
    /// handed `room` bytes of a slot (behind the lane's newest batch when they
    /// are free, else a fresh slot) and answers how many it wrote, or `None` when
    /// the frame cannot be encoded, which queues nothing and gives back a slot
    /// taken for it. The serial link's COBS framing is the case: the stuffed
    /// length is known only once it is written, and is at most `room`.
    ///
    /// On a heap queue the frame is encoded into a vector of its own.
    pub fn send_encoded(
        &self,
        priority: Priority,
        room: usize,
        encode: impl FnOnce(&mut [u8]) -> Option<usize>,
    ) -> Result<(), PooledSendError> {
        if self.max_frame().is_some_and(|max| room > max) {
            return Err(PooledSendError::TooLarge);
        }
        let mut encode = Some(encode);
        loop {
            {
                let mut guard = self.shared.state.lock().expect("outbound lanes poisoned");
                if guard.closed {
                    return Err(PooledSendError::Closed);
                }
                let lane = guard.lane_of(priority);
                let st = &mut *guard;
                let Some(pool) = st.pool.as_mut() else {
                    drop(guard);
                    let encode = encode.take().expect("encoded once");
                    let mut frame = vec![0u8; room];
                    let written = encode(&mut frame).ok_or(PooledSendError::Unencodable)?;
                    frame.truncate(written.min(room));
                    return self
                        .send(priority, frame)
                        .map_err(|_| PooledSendError::Closed);
                };
                let behind = pool.packs()
                    && matches!(
                        st.lanes[lane].back(),
                        Some(Entry::Batch(batch)) if !batch.lent
                            && batch.cap - batch.fill >= room
                            && batch.seq >= st.fence
                    );
                let written = if behind {
                    let Some(Entry::Batch(batch)) = st.lanes[lane].back_mut() else {
                        unreachable!("checked directly above");
                    };
                    // SAFETY: `[fill, fill + room)` lies in this batch's slot
                    // (checked), and the batch is cpu-mut on its lane with no lend
                    // in it, so nothing else reads or writes those bytes while the
                    // lanes are locked here.
                    let dst = unsafe {
                        std::slice::from_raw_parts_mut((batch.base + batch.fill) as *mut u8, room)
                    };
                    let encode = encode.take().expect("encoded once");
                    let written = encode(dst).ok_or(PooledSendError::Unencodable)?.min(room);
                    batch.fill += written;
                    pool.class(batch.class).note_copied();
                    written
                } else {
                    let Some((class, idx, base)) = pool.acquire(room) else {
                        drop(guard);
                        if !self.wait_for_slot(room) {
                            return Err(PooledSendError::Closed);
                        }
                        continue;
                    };
                    let cap = pool.slot_size(class);
                    let base = base as usize;
                    // SAFETY: a fresh slot of `cap >= room` bytes (the class was
                    // chosen to hold it), held by this call alone until it is on
                    // the lane.
                    let dst = unsafe { std::slice::from_raw_parts_mut(base as *mut u8, room) };
                    let encode = encode.take().expect("encoded once");
                    let Some(written) = encode(dst) else {
                        pool.class(class).give_back(idx);
                        drop(guard);
                        self.shared.room.notify_all();
                        return Err(PooledSendError::Unencodable);
                    };
                    let written = written.min(room);
                    pool.class(class).note_copied();
                    let id = st.next_batch;
                    st.next_batch += 1;
                    let seq = st.number();
                    st.lanes[lane].push_back(Entry::Batch(Batch {
                        priority,
                        seq,
                        id,
                        class,
                        idx,
                        cap,
                        base,
                        offset: 0,
                        fill: written,
                        lent: false,
                    }));
                    written
                };
                st.occupied[lane] += written;
            }
            self.shared.frame_landed();
            return Ok(());
        }
    }

    /// Lend the sender `need` bytes of `priority`'s lane to encode one frame
    /// into: the room behind the newest batch's frames when it has that much and
    /// no lend is in it, else a fresh slot. `None` when the queue is closed or
    /// `need` is larger than a slot; on a heap queue, always. When the pool is
    /// dry this WAITS for the writer to free a slot: the session asks for room
    /// before it mints the frame's sequence number, and room on a pooled queue
    /// includes a free slot, so the wait is the window between that answer and
    /// this call, and it ends when the writer frees one or the queue closes.
    pub fn lend(&self, priority: Priority, need: usize) -> Option<TxLend> {
        if need > self.max_frame()? {
            return None;
        }
        loop {
            {
                let mut guard = self.shared.state.lock().expect("outbound lanes poisoned");
                if guard.closed {
                    return None;
                }
                let lane = guard.lane_of(priority);
                let st = &mut *guard;
                let pool = st.pool.as_mut()?;
                if pool.packs() {
                    if let Some(Entry::Batch(batch)) = st.lanes[lane].back_mut() {
                        if !batch.lent && batch.cap - batch.fill >= need && batch.seq >= st.fence {
                            batch.lent = true;
                            return Some(TxLend {
                                lane,
                                batch: batch.id,
                                base: batch.base + batch.fill,
                                cap: batch.cap - batch.fill,
                            });
                        }
                    }
                }
                if let Some((class, idx, base)) = pool.acquire(need) {
                    let cap = pool.slot_size(class);
                    let base = base as usize;
                    let id = st.next_batch;
                    st.next_batch += 1;
                    let seq = st.number();
                    // On the lane at once, so its place in the lane's order is
                    // the order the frame was lent in.
                    st.lanes[lane].push_back(Entry::Batch(Batch {
                        priority,
                        seq,
                        id,
                        class,
                        idx,
                        cap,
                        base,
                        offset: 0,
                        fill: 0,
                        lent: true,
                    }));
                    return Some(TxLend {
                        lane,
                        batch: id,
                        base,
                        cap,
                    });
                }
            }
            if !self.wait_for_slot(need) {
                return None;
            }
        }
    }

    /// The sender wrote a frame of `len` bytes (its prefix included) at the
    /// start of `lend`: it is queued behind the batch's earlier frames. Refused
    /// when the queue has closed since the lend, as [`Self::send`] refuses; the
    /// slot then goes home if nothing else is in it.
    pub fn commit(&self, lend: TxLend, len: usize) -> Result<(), PooledSendError> {
        self.commit_at(lend, 0, len)
    }

    /// R3264 — [`Self::commit`] for a frame that starts `start` bytes into the
    /// lend instead of at its first byte: a link that frames a message around
    /// its payload in place (the WebSocket link writes the RFC 6455 header just
    /// before the payload the session encoded, so the slot IS the wire frame)
    /// queues what lies in `[start, start + len)`. Datagram pools only, where a
    /// slot holds one frame; a packing pool's frames follow one another from
    /// the batch's start.
    pub fn commit_from(
        &self,
        lend: TxLend,
        start: usize,
        len: usize,
    ) -> Result<(), PooledSendError> {
        self.commit_at(lend, start, len)
    }

    fn commit_at(&self, lend: TxLend, start: usize, len: usize) -> Result<(), PooledSendError> {
        debug_assert!(
            start + len <= lend.cap,
            "a lent frame stays inside its lend"
        );
        let (result, freed) = {
            let mut guard = self.shared.state.lock().expect("outbound lanes poisoned");
            let st = &mut *guard;
            let closed = st.closed;
            let Some(at) = st.find_batch(lend.lane, lend.batch) else {
                debug_assert!(
                    false,
                    "a lend's batch stays on its lane until it is settled"
                );
                return Err(PooledSendError::Closed);
            };
            let Some(Entry::Batch(batch)) = st.lanes[lend.lane].get_mut(at) else {
                unreachable!("find_batch answers the index of a batch");
            };
            batch.lent = false;
            if closed {
                let goes_home = batch.fill == 0 || st.receiver_gone;
                if goes_home {
                    st.unqueue_batch(lend.lane, at);
                }
                (Err(PooledSendError::Closed), goes_home)
            } else {
                if start > 0 {
                    debug_assert!(
                        batch.fill == 0 && lend.base == batch.base,
                        "only a slot's one frame starts past the slot's first byte"
                    );
                    batch.offset = start;
                }
                batch.fill += len;
                let class = batch.class;
                st.occupied[lend.lane] += len;
                if let Some(pool) = st.pool.as_mut() {
                    pool.class(class).note_lent();
                }
                (Ok(()), false)
            }
        };
        self.shared.frame_landed();
        if freed {
            self.shared.room.notify_all();
        }
        result
    }

    /// The sender is not sending what it was lent: the bytes are not a frame,
    /// and a slot that holds no frame goes home.
    pub fn abort_lend(&self, lend: TxLend) {
        let freed = {
            let mut guard = self.shared.state.lock().expect("outbound lanes poisoned");
            let st = &mut *guard;
            let Some(at) = st.find_batch(lend.lane, lend.batch) else {
                debug_assert!(
                    false,
                    "a lend's batch stays on its lane until it is settled"
                );
                return;
            };
            let Some(Entry::Batch(batch)) = st.lanes[lend.lane].get_mut(at) else {
                unreachable!("find_batch answers the index of a batch");
            };
            batch.lent = false;
            let goes_home = batch.fill == 0 || st.receiver_gone;
            if goes_home {
                st.unqueue_batch(lend.lane, at);
            }
            goes_home
        };
        // The writer may be waiting on this lend.
        self.shared.frame_landed();
        if freed {
            self.shared.room.notify_all();
        }
    }

    /// Wait until the pool has a free slot for a frame of `need` bytes (`true`)
    /// or the queue closes (`false`). On a multi-thread runtime the wait
    /// releases the worker, as [`Self::link_room`]'s does and for the same
    /// reason: the writer that frees the slot may be queued behind the waiter.
    fn wait_for_slot(&self, need: usize) -> bool {
        let wait = || {
            let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
            loop {
                if st.closed {
                    return false;
                }
                if st.slot_room_for(need) {
                    return true;
                }
                st = self.shared.room.wait(st).expect("outbound lanes poisoned");
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(wait)
            }
            _ => wait(),
        }
    }

    /// The largest frame a slot of this queue's pool holds; `None` on a heap
    /// queue.
    pub fn max_frame(&self) -> Option<usize> {
        let st = self.shared.state.lock().expect("outbound lanes poisoned");
        st.pool.as_ref().map(TxPools::max_frame)
    }
}

/// R3240 — the slots a write half has LENT the session and not yet taken back
/// (`BoxedLinkDriver::tx_slot_acquire`), by slot number: an occupied entry is a
/// lend the session is encoding into, and a free number is reused. Shared by the
/// datagram write halves, which lend with no headroom (a datagram has no
/// framing prefix), so each is the same four lines over this.
#[cfg(feature = "runtime-zero-copy")]
#[derive(Default)]
pub struct LendTable {
    lent: PlainMutex<(Vec<Option<TxLend>>, Vec<u32>)>,
}

#[cfg(feature = "runtime-zero-copy")]
impl LendTable {
    /// Lend the session a slot of `tx`'s pool for a frame of up to `want`
    /// bytes, capped at `max` (the link's own limit on a frame). `None` on a
    /// heap queue, a closed one, or a frame no class holds.
    pub fn acquire(
        &self,
        tx: &OutboundTx,
        want: usize,
        max: usize,
        priority: Priority,
    ) -> Option<wz_session_core::link::TxSlotGrant> {
        self.acquire_with_headroom(tx, want, max, 0, priority)
    }

    /// R3264 — [`Self::acquire`] for a link that frames each message in place:
    /// the lend is `headroom` bytes longer, and the grant says the message
    /// starts that far into the slot, so the link can write its header in front
    /// of it ([`OutboundTx::commit_from`]). `max` is the most the MESSAGE may be.
    pub fn acquire_with_headroom(
        &self,
        tx: &OutboundTx,
        want: usize,
        max: usize,
        headroom: usize,
        priority: Priority,
    ) -> Option<wz_session_core::link::TxSlotGrant> {
        let lend = tx.lend(priority, headroom + want.min(max))?;
        let mut table = self.lent.lock().expect("lent slots poisoned");
        let (slots, free) = &mut *table;
        let number = match free.pop() {
            Some(number) => number,
            None => {
                slots.push(None);
                (slots.len() - 1) as u32
            }
        };
        slots[number as usize] = Some(lend);
        Some(wz_session_core::link::TxSlotGrant {
            slot: wz_session_core::link::TxSlot(number),
            headroom,
        })
    }

    /// Where lent slot `slot` is, and how many bytes it holds.
    pub fn storage(&self, slot: wz_session_core::link::TxSlot) -> (*mut u8, usize) {
        let table = self.lent.lock().expect("lent slots poisoned");
        let lend = table.0[slot.0 as usize]
            .as_ref()
            .expect("a slot the session names is a slot this link lent");
        (lend.base(), lend.capacity())
    }

    /// Take lent slot `slot` back out of the table.
    pub fn take(&self, slot: wz_session_core::link::TxSlot) -> TxLend {
        let mut table = self.lent.lock().expect("lent slots poisoned");
        let (slots, free) = &mut *table;
        let lend = slots[slot.0 as usize]
            .take()
            .expect("a slot the session names is a slot this link lent");
        free.push(slot.0);
        lend
    }

    /// The session wrote a datagram of `len` bytes at the start of lent slot
    /// `slot`: queue it. `len` past `max` is refused as oversize and the slot
    /// goes home.
    pub fn send(
        &self,
        tx: &OutboundTx,
        slot: wz_session_core::link::TxSlot,
        start: usize,
        len: usize,
        max: usize,
    ) -> wz_session_core::link::LinkSendOutcome {
        use wz_session_core::link::{LinkDropCause, LinkSendOutcome};
        let lend = self.take(slot);
        debug_assert_eq!(start, 0, "a datagram lend has no headroom");
        if len > max || start != 0 {
            tx.abort_lend(lend);
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        }
        match tx.commit(lend, len) {
            Ok(()) => LinkSendOutcome::Sent,
            Err(_) => LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
        }
    }

    /// The session is not sending what it was lent.
    pub fn abort(&self, tx: &OutboundTx, slot: wz_session_core::link::TxSlot) {
        tx.abort_lend(self.take(slot));
    }
}

#[cfg(feature = "runtime-zero-copy")]
impl LaneState {
    /// Where batch `id` is on `lane`.
    fn find_batch(&self, lane: usize, id: u64) -> Option<usize> {
        self.lanes[lane]
            .iter()
            .position(|entry| matches!(entry, Entry::Batch(batch) if batch.id == id))
    }

    /// Take the batch at `at` off `lane` and give its slot back to the pool
    /// (cpu-mut to free): it will never be written.
    fn unqueue_batch(&mut self, lane: usize, at: usize) {
        if let Some(Entry::Batch(batch)) = self.lanes[lane].remove(at) {
            if let Some(pool) = self.pool.as_mut() {
                pool.class(batch.class).give_back(batch.idx);
            }
        }
    }

    /// The receiving half is gone: every batch no lend is writing into goes
    /// home now, and one a lend is writing into goes home when the lend is
    /// settled (see `receiver_gone`). Heap frames are dropped with the queue.
    fn release_unwritten(&mut self) {
        self.receiver_gone = true;
        let Some(pool) = self.pool.as_mut() else {
            return;
        };
        for lane in self.lanes.iter_mut() {
            let mut kept = VecDeque::new();
            for entry in lane.drain(..) {
                match entry {
                    Entry::Batch(batch) if batch.lent => kept.push_back(Entry::Batch(batch)),
                    Entry::Batch(batch) => {
                        pool.class(batch.class).give_back(batch.idx);
                    }
                    Entry::Heap(..) => {}
                }
            }
            *lane = kept;
        }
    }
}

impl Clone for OutboundTx {
    fn clone(&self) -> Self {
        self.shared
            .state
            .lock()
            .expect("outbound lanes poisoned")
            .senders += 1;
        Self {
            shared: self.shared.clone(),
        }
    }
}

impl Drop for OutboundTx {
    fn drop(&mut self) {
        let last = {
            let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
            st.senders -= 1;
            st.senders == 0
        };
        if last {
            self.shared.ready.notify_one();
        }
    }
}

/// How a writer takes the queue: what one take may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TakeMode {
    /// One frame (a batch, on a pooled queue): a datagram writer's take.
    One,
    /// Everything queued up to a batch, across lanes: a byte-stream writer's.
    Packed,
    /// One lane's frames up to a batch: the take of a writer with a stream per lane.
    ByLane,
}

/// The receiving half of [`outbound_channel`].
pub struct OutboundRx {
    shared: Arc<Lanes>,
    /// The writer's batching backoff: the writer's alone.
    backoff: Backoff,
}

impl OutboundRx {
    /// How many senders wait for room on this queue right now, each on its own thread
    /// ([`OutboundTx::link_room`]). A sender counts itself in under the lanes' lock before its
    /// wait gives the lock up, so a reader that sees it counted knows it waits or is about to: what
    /// a test reads to know that a sender is held by a full lane, with no clock to read.
    pub fn room_waiters(&self) -> usize {
        self.shared.room.waiters.load(Ordering::SeqCst)
    }

    /// The writer is done with `frame`, which it received with `priority`
    /// ([`Self::recv_tagged`]): keep its buffer for that priority's lane to lend again. Called
    /// after the bytes are written, never before — the buffer is overwritten by the
    /// next frame built in it.
    pub fn recycle(&self, priority: Priority, frame: Vec<u8>) {
        let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
        let lane = st.lane_of(priority);
        st.give_spare(lane, frame);
    }

    /// R3264 — the pool's counters, its free slots and its capacity, by the
    /// pool's own count, read from the receiving half; `None` on a heap queue.
    #[cfg(feature = "runtime-zero-copy")]
    pub fn tx_pool_stats(&self) -> Option<(TxPoolStats, usize, usize)> {
        let st = self.shared.state.lock().expect("outbound lanes poisoned");
        st.pool
            .as_ref()
            .map(|pool| (pool.stats(), pool.free_count(), pool.capacity()))
    }

    /// R3264 — the writer has written `wire` out: a heap frame's buffer is kept
    /// for the lane it was taken from to lend again; a pooled frame's slot goes home
    /// through the completion edge, counted as written. For a writer that holds
    /// the receiving half itself (the multicast transmit task) as well as for
    /// [`OutboundQueue::recycle_wire`].
    pub fn recycle_wire(&self, wire: WireFrame) {
        self.shared.recycle_wire(wire);
    }

    /// The next frame, highest priority first; `None` once the queue is
    /// finished — closed or sender-less, and empty.
    ///
    /// Asking for the next frame is also what says the previous one has been
    /// written: its bytes leave the lane's bound here.
    pub async fn recv(&mut self) -> Option<Vec<u8>> {
        self.recv_tagged().await.map(|(_, frame)| frame)
    }

    /// R2929 — [`Self::recv`], with the priority the frame was sent at: a
    /// writer that reports back what it wrote can say which sender's frame it
    /// was, even when the lanes are one.
    pub async fn recv_tagged(&mut self) -> Option<(Priority, Vec<u8>)> {
        self.recv_wire_tagged()
            .await
            .map(|(priority, wire)| (priority, wire.into_vec()))
    }

    /// R3239 — [`Self::recv`] as the [`WireFrame`] the queue holds: on a pooled
    /// queue, a slot of the link's transmit pool armed for the write, which the
    /// writer starts, writes and hands back ([`OutboundQueue::recycle_wire`]).
    pub async fn recv_wire(&mut self) -> Option<WireFrame> {
        self.recv_wire_tagged().await.map(|(_, wire)| wire)
    }

    /// R3239 — [`Self::recv_wire`], with the priority the frame was sent at (a
    /// batch's: the priority of the first frame in it).
    pub async fn recv_wire_tagged(&mut self) -> Option<(Priority, WireFrame)> {
        self.recv_wire_tagged_with(TakeMode::One).await
    }

    /// R3366 — [`Self::recv_wire`] for a BYTE-STREAM writer: all that is queued, up
    /// to the queue's batch size, as one buffer in the order the frames would
    /// have been taken one by one. See `LaneState::take_next_packed` for why
    /// that is the same wire, and why a datagram writer must not use it.
    pub async fn recv_wire_packed(&mut self) -> Option<WireFrame> {
        self.recv_wire_tagged_with(TakeMode::Packed)
            .await
            .map(|(_, wire)| wire)
    }

    /// [`Self::recv_wire_packed`] for a writer that writes each lane on a byte
    /// stream of its own, on a queue made with [`Self::with_stream_lanes`]: one
    /// lane's frames as one buffer, with the priority of the LANE, which names
    /// the stream to write them on. See `LaneState::take_lane_packed`.
    pub async fn recv_wire_by_lane(&mut self) -> Option<(Priority, WireFrame)> {
        self.recv_wire_tagged_with(TakeMode::ByLane).await
    }

    /// This fresh queue, with each lane a STREAM of its link rather than a
    /// priority of one stream: for a link that writes each priority on a stream
    /// of its own and takes the queue with [`Self::recv_wire_by_lane`]. Every
    /// frame takes the Control lane until the session's shape says it
    /// negotiated QoS, which is where the link's handshake must be read; see
    /// `LaneRule::Streams` for the rule and for why a frame keeps its lane.
    ///
    /// Made when the queue is, before any frame is on it: a frame already on a
    /// priority's lane would leave on that priority's stream before the peer
    /// reads any but the first.
    pub fn with_stream_lanes(self) -> Self {
        {
            let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
            debug_assert!(
                st.lanes.iter().all(VecDeque::is_empty),
                "a queue takes its lane rule before its first frame"
            );
            st.rule = LaneRule::Streams;
            st.single_lane = true;
            // The pool's per-link budgets follow the lanes a frame can reach.
            #[cfg(feature = "runtime-zero-copy")]
            st.size_budgets();
        }
        self
    }

    /// The bookkeeping of a flush the writer is about to run, answering [`Lanes::staged`] as it
    /// stands, which a backoff that follows compares its next look with.
    ///
    /// A stream: the producers staged many messages since the last flush, so the writer is
    /// being woken to write a few hundred bytes at a time. When a producer shares the writer's
    /// CPU the wake preempted it, and the flush now would take the CPU back from it again and
    /// again; give the CPU up once, so that the producer fills what it can first. With a CPU of
    /// its own the producer is not waiting for this, and the call returns at once.
    fn note_flush(&self) -> u64 {
        let staged = self.shared.staged.load(Ordering::Relaxed);
        let since_flush = staged.wrapping_sub(self.shared.staged_at_flush.load(Ordering::Relaxed));
        if since_flush >= STREAM_STAGED_MIN {
            std::thread::yield_now();
        }
        let staged = self.shared.staged.load(Ordering::Relaxed);
        self.shared.staged_at_flush.store(staged, Ordering::Relaxed);
        self.shared.mark_flushed();
        staged
    }

    async fn recv_wire_tagged_with(&mut self, mode: TakeMode) -> Option<(Priority, WireFrame)> {
        // The idle hook runs once per call: if it flushed something the next take finds it,
        // and if it did not there is nothing more to ask before waiting.
        let mut idle_hook_ran = false;
        // On a link whose senders may write their own messages ([`InlineWrite`]) the writer
        // takes frames only while it holds the role, which it keeps until the frame it
        // takes is written (it travels with the frame) and lets go of before it waits.
        let inline = self.shared.inline.get().is_some();
        loop {
            let notified = self.shared.ready.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let role = if inline {
                Some(self.shared.acquire_role())
            } else {
                None
            };
            {
                // The lock is held in a block of its own, so that the guard is plainly gone
                // before the wait below (a `drop` is not enough for the compiler to see that
                // the future holds no guard across an await, and the writer's future must be
                // `Send`).
                let (carried, taken, freed, finished) = {
                    let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
                    // A carry is left only by an inline write, which a link with
                    // a stream per lane does not have, so it is never on the
                    // by-lane path.
                    if let Some(carried) = st.carry.take() {
                        // What a sender left half written goes first: the bytes of the
                        // stream stay in order.
                        (Some(carried), Taken::Empty, false, false)
                    } else {
                        let budget = st.batch_bytes.max(1);
                        let (taken, freed) = match mode {
                            TakeMode::One => st.take_next(),
                            TakeMode::Packed => st.take_next_packed(budget),
                            TakeMode::ByLane => st.take_lane_packed(budget),
                        };
                        let finished =
                            matches!(taken, Taken::Empty) && (st.closed || st.senders == 0);
                        (None, taken, freed, finished)
                    }
                };
                if freed {
                    self.shared.room.notify_all();
                }
                if let Some((priority, wire)) = carried {
                    return Some((priority, wire.holding(role)));
                }
                match taken {
                    Taken::Frame(priority, out) => {
                        // A whole frame ends a backoff, as upstream's pull of a full batch does
                        // (`io/zenoh-transport/src/common/pipeline.rs` @ `fn try_pull(`).
                        self.backoff.active = false;
                        return Some((priority, self.wire(out).holding(role)));
                    }
                    Taken::Empty if finished => return None,
                    // Nothing queued and the writer is about to wait: this is the moment
                    // the session's staged batch frames are owed a write. Cleared BEFORE
                    // the hook runs, so a message staged while it runs raises the flag
                    // again and wakes the next wait.
                    Taken::Empty if !idle_hook_ran => {
                        let hook = self
                            .shared
                            .idle_hook
                            .lock()
                            .expect("idle hook poisoned")
                            .clone();
                        if let Some(hook) = hook {
                            idle_hook_ran = true;
                            // Cleared before the hook runs, and only a flag that stood means
                            // something was staged since the last flush: no backoff for a
                            // writer that is merely going to sleep.
                            if !self.shared.flush_wanted.swap(false, Ordering::SeqCst) {
                                let _ = hook();
                                continue;
                            }
                            if let Some(us) = self.backoff.look(&self.shared) {
                                // Backing off, the producers still adding: wait, then look
                                // again, the request standing.
                                Backoff::wait(&self.shared, us).await;
                                idle_hook_ran = false;
                                self.shared.flush_wanted.store(true, Ordering::SeqCst);
                                continue;
                            }
                            let seen = self.note_flush();
                            let limit_us =
                                self.shared.batching_time_limit_us.load(Ordering::Relaxed);
                            let open_us = self.shared.open_us();
                            if hook() == IdleFlush::SenderHeld && open_us < limit_us {
                                // A producer is adding to a frame the flush had to leave open:
                                // back off, as upstream's writer does when it cannot take its
                                // batch's lock, waiting before it looks again. Past the limit
                                // it does not: a sender that still holds its frame then is the
                                // one to wake the writer when it lets go (`tx_staged`), and a
                                // writer that looked again and again would only spin.
                                self.backoff = Backoff { active: true, seen };
                                Backoff::wait(&self.shared, limit_us - open_us).await;
                                idle_hook_ran = false;
                                self.shared.flush_wanted.store(true, Ordering::SeqCst);
                                continue;
                            }
                            self.backoff.active = false;
                            continue;
                        }
                    }
                    // Empty and not finished, or a lend in progress at the head
                    // of the highest lane: a send, a commit, an abort or the
                    // last sender's drop notifies.
                    _ => {}
                }
            }
            // About to wait for work: the role is not held across the wait, so a sender
            // that stages a lone message can flush it itself.
            drop(role);
            notified.await;
            // Woken: something was sent, staged or closed, and the hook is owed a run
            // before the writer waits again. Left set, it would let a message staged
            // after the first idle spell sit unflushed until the next unrelated wake.
            idle_hook_ran = false;
        }
    }

    /// The next frame if one is queued right now, highest priority first.
    pub fn try_recv(&mut self) -> Option<Vec<u8>> {
        self.try_recv_tagged().map(|(_, frame)| frame)
    }

    /// R2937 — [`Self::try_recv`], with the priority the frame was sent at.
    pub fn try_recv_tagged(&mut self) -> Option<(Priority, Vec<u8>)> {
        self.try_recv_wire_tagged()
            .map(|(priority, wire)| (priority, wire.into_vec()))
    }

    /// R3239 — [`Self::try_recv_tagged`] as the [`WireFrame`] the queue holds.
    pub fn try_recv_wire_tagged(&mut self) -> Option<(Priority, WireFrame)> {
        let (taken, freed) = self
            .shared
            .state
            .lock()
            .expect("outbound lanes poisoned")
            .take_next();
        if freed {
            self.shared.room.notify_all();
        }
        match taken {
            Taken::Frame(priority, out) => Some((priority, self.wire(out))),
            _ => None,
        }
    }

    /// R3366 — [`Self::recv_wire_packed`] when something is queued right now. For
    /// a test that must ask without waiting.
    #[cfg(test)]
    pub(crate) fn try_recv_wire_packed(&mut self) -> Option<WireFrame> {
        let (taken, freed) = {
            let mut st = self.shared.state.lock().expect("outbound lanes poisoned");
            let budget = st.batch_bytes.max(1);
            st.take_next_packed(budget)
        };
        if freed {
            self.shared.room.notify_all();
        }
        match taken {
            Taken::Frame(_, out) => Some(self.wire(out)),
            _ => None,
        }
    }

    /// The writer's handle on what [`LaneState::take_next`] took.
    fn wire(&self, out: Out) -> WireFrame {
        self.shared.make_wire(out)
    }

    /// Stop accepting frames; the ones already queued stay to be received.
    /// A sender waiting for room is told the queue is closed.
    pub fn close(&mut self) {
        self.shared
            .state
            .lock()
            .expect("outbound lanes poisoned")
            .closed = true;
        self.shared.room.notify_all();
    }
}

impl Drop for OutboundRx {
    fn drop(&mut self) {
        // `close`, without its poisoned-lock panic: a destructor that panics
        // while a test unwinds aborts the process.
        if let Ok(mut st) = self.shared.state.lock() {
            st.closed = true;
        }
        self.shared.room.notify_all();
        // R3239 — nothing will write what is still queued, so a pooled queue's
        // slots go home now rather than when the last sender lets go: a closing
        // connection returns its slots.
        #[cfg(feature = "runtime-zero-copy")]
        {
            if let Ok(mut st) = self.shared.state.lock() {
                st.release_unwritten();
            }
            self.shared.room.notify_all();
        }
        // What a sender left half written: dropped outside the lock, because a pooled frame's
        // drop takes it, and a frame that holds its queue must not be kept by it.
        let carried = self
            .shared
            .state
            .lock()
            .ok()
            .and_then(|mut st| st.carry.take());
        drop(carried);
    }
}

/// R3239 — what the writer is handed: a frame (or, on a pooled queue, a run of
/// frames packed into one slot), readable as bytes.
///
/// A heap queue hands over the vector the sender enqueued, as it always did. A
/// pooled queue hands over a SLOT of the link's transmit pool, armed for the
/// write: [`Self::begin_write`] starts it, and the slot goes home through the
/// generated pool's completion edge when the frame is handed back with
/// [`OutboundQueue::recycle_wire`] or dropped, so no path out of a writer can
/// keep it.
///
/// The second field is the role (`Lanes::role`) the thread that took it holds until it has
/// written it: dropped with the frame, so no way out of a writer keeps it.
pub struct WireFrame(Wire, Option<RoleGuard>);

enum Wire {
    /// A frame in a vector, with the lane whose spare pool its buffer goes back to when it has
    /// been written; `None` for a vector the queue never lent ([`From<Vec<u8>>`]), which is
    /// freed.
    Heap(Vec<u8>, Option<usize>),
    #[cfg(feature = "runtime-zero-copy")]
    Slot(SlotWire),
}

impl WireFrame {
    /// The frame as an owned vector: the vector itself for a heap frame, a copy
    /// of the slot's bytes for a pooled one (whose slot then goes home as a
    /// write that never began). For a reader that needs ownership, which no
    /// production writer of a pooled queue is.
    pub fn into_vec(self) -> Vec<u8> {
        match self.0 {
            Wire::Heap(bytes, _) => bytes,
            #[cfg(feature = "runtime-zero-copy")]
            Wire::Slot(slot) => slot.as_bytes().to_vec(),
        }
    }

    /// Whether the bytes lie in a slot of the link's transmit pool.
    pub fn is_pooled(&self) -> bool {
        !matches!(self.0, Wire::Heap(..))
    }

    /// The slot of the link's transmit pool the bytes lie in, if they do.
    pub fn slot_index(&self) -> Option<usize> {
        match &self.0 {
            Wire::Heap(..) => None,
            #[cfg(feature = "runtime-zero-copy")]
            Wire::Slot(slot) => Some(slot.idx),
        }
    }

    /// The size class of that slot (0 the smallest), if the bytes lie in one.
    pub fn slot_class(&self) -> Option<usize> {
        match &self.0 {
            Wire::Heap(..) => None,
            #[cfg(feature = "runtime-zero-copy")]
            Wire::Slot(slot) => Some(slot.class),
        }
    }

    /// R3240 — the frame as `bytes::Bytes` for a library that takes
    /// ownership of the buffer it sends (quinn's `send_datagram`). A heap
    /// frame's vector moves in; a pooled frame's SLOT moves in as the `Bytes`' owner
    /// (`Bytes::from_owner`), so the library reads the slot in place and the
    /// slot goes home through the completion edge when the library drops the
    /// last clone: the write ended when the library has done with the bytes,
    /// which for quinn is after it has packetised them. The write is started
    /// here and counted as written, since the library has accepted the bytes.
    ///
    /// The one allocation this costs is the library's, not a copy: `from_owner`
    /// boxes its owner (bytes 1.11 `Bytes::from_owner`), one small allocation
    /// per frame and no copy of the frame's bytes.
    #[cfg(feature = "transport-link-quic-datagram")]
    pub fn into_bytes(mut self) -> bytes::Bytes {
        self.begin_write();
        match self.0 {
            Wire::Heap(bytes, _) => bytes::Bytes::from(bytes),
            #[cfg(feature = "runtime-zero-copy")]
            Wire::Slot(mut slot) => {
                slot.written = true;
                bytes::Bytes::from_owner(SlotBytes(slot))
            }
        }
    }
}

/// R3240 — a writer's slot as the owner of a `bytes::Bytes`.
#[cfg(all(
    feature = "runtime-zero-copy",
    feature = "transport-link-quic-datagram"
))]
struct SlotBytes(SlotWire);

#[cfg(all(
    feature = "runtime-zero-copy",
    feature = "transport-link-quic-datagram"
))]
impl AsRef<[u8]> for SlotBytes {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl WireFrame {
    /// The writer is about to write this frame: a pooled slot moves from armed
    /// to busy. Idempotent, and a no-op for a heap frame.
    pub fn begin_write(&mut self) {
        #[cfg(feature = "runtime-zero-copy")]
        if let Wire::Slot(slot) = &mut self.0 {
            slot.begin();
        }
    }

    /// The first `n` bytes are written: what is left is the frame. A heap frame moves its tail
    /// down; a pooled one moves where its bytes start, and goes home whole as it always does.
    fn advance(&mut self, n: usize) {
        match &mut self.0 {
            Wire::Heap(bytes, _) => {
                bytes.drain(..n);
            }
            #[cfg(feature = "runtime-zero-copy")]
            Wire::Slot(slot) => {
                slot.base += n;
                slot.len -= n;
            }
        }
    }

    /// The same frame, with the role its taker holds (`Lanes::role`) kept until it drops.
    fn holding(mut self, role: Option<RoleGuard>) -> Self {
        self.1 = role;
        self
    }
}

impl std::ops::Deref for WireFrame {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match &self.0 {
            Wire::Heap(bytes, _) => bytes,
            #[cfg(feature = "runtime-zero-copy")]
            Wire::Slot(slot) => slot.as_bytes(),
        }
    }
}

impl AsRef<[u8]> for WireFrame {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl From<Vec<u8>> for WireFrame {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Wire::Heap(bytes, None), None)
    }
}

impl std::fmt::Debug for WireFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireFrame")
            .field("pooled", &self.is_pooled())
            .field("bytes", &&self[..])
            .finish()
    }
}

impl PartialEq for WireFrame {
    fn eq(&self, other: &Self) -> bool {
        self[..] == other[..]
    }
}

impl PartialEq<[u8]> for WireFrame {
    fn eq(&self, other: &[u8]) -> bool {
        self[..] == *other
    }
}

impl PartialEq<Vec<u8>> for WireFrame {
    fn eq(&self, other: &Vec<u8>) -> bool {
        self[..] == other[..]
    }
}

impl<const N: usize> PartialEq<[u8; N]> for WireFrame {
    fn eq(&self, other: &[u8; N]) -> bool {
        self[..] == other[..]
    }
}

/// R3239 — one slot of a pooled queue, in the writer's hands.
///
/// Armed when the writer took it off its lane; busy once [`Self::begin`] ran.
/// Its `Drop` is the way home in every case, by the edge the state names: a
/// busy slot's write has ended (written, failed, or the writer was stopped in
/// it), so it takes the completion edge; an armed one was never started, so it
/// is un-armed and returned. Holding the queue's shared state is what keeps the
/// pool, and so the slot's bytes, alive while the writer reads them.
#[cfg(feature = "runtime-zero-copy")]
struct SlotWire {
    home: Arc<Lanes>,
    /// The size class and the slot's index in it.
    class: usize,
    idx: usize,
    /// First byte of the slot, by the pool's own answer for an armed slot.
    base: usize,
    len: usize,
    started: bool,
    /// The write ended with every byte written (`recycle_wire`), as opposed to
    /// a failed or abandoned one; only the counters read it.
    written: bool,
}

#[cfg(feature = "runtime-zero-copy")]
impl SlotWire {
    fn as_bytes(&self) -> &[u8] {
        // SAFETY: `base` is the first byte of a slot of the pool `home` owns,
        // which stays boxed and alive while `home` is held; `len` bytes of it
        // were written by the lane before the writer took it (armed), and an
        // armed or busy slot has no writer on the CPU side, so a shared view of
        // it is sound for as long as this handle lives.
        unsafe { std::slice::from_raw_parts(self.base as *const u8, self.len) }
    }

    fn begin(&mut self) {
        if self.started {
            return;
        }
        let started = {
            let mut st = self.home.state.lock().expect("outbound lanes poisoned");
            st.pool
                .as_mut()
                .map(|pool| pool.class(self.class).start(self.idx))
        };
        self.started = started == Some(true);
        // With the lock released, for the reason `Drop` gives.
        debug_assert!(started != Some(false), "the slot the writer took is armed");
    }
}

#[cfg(feature = "runtime-zero-copy")]
impl Drop for SlotWire {
    fn drop(&mut self) {
        // A poisoned lock forfeits the slot, as `LinkRxFrame` forfeits one: the
        // code under this lock does bookkeeping that cannot panic, so poisoning
        // means a thread died where a destructor cannot repair it.
        let home = {
            let Ok(mut st) = self.home.state.lock() else {
                return;
            };
            match st.pool.as_mut() {
                Some(pool) if self.started => {
                    pool.class(self.class).complete(self.idx, self.written)
                }
                Some(pool) => pool.class(self.class).unarm(self.idx),
                None => true,
            }
        };
        // A freed slot is room: a sender waiting for one may go on.
        self.home.room.notify_all();
        // Checked with the lock released, so a failed check does not poison the
        // queue for every other holder, and not while unwinding, where a second
        // panic in a destructor aborts the process and hides which test failed.
        debug_assert!(
            home || std::thread::panicking(),
            "a slot in the writer's hands goes home once"
        );
    }
}

/// Bound on a SINGLE outbound write once the queue is sealed — the wedged-peer
/// defence that the wall-clock drain budget used to provide, at the one place
/// that can distinguish "the peer is not reading" from "the drain is taking a
/// while".
///
/// It has to outlast a LEGITIMATE peer-side stall, because a peer that is merely
/// slow must still be delivered to: a subscriber callback that blocks its drive
/// task stops the peer reading, fills its receive buffer, fills this side's send
/// buffer behind it, and blocks the write for as long as the callback runs. The
/// `wz-capi-pico` teardown fixture reproduces exactly that with a 200 ms
/// callback, so the bound carries an order of magnitude over it rather than a
/// margin that a loaded CI host can eat.
///
/// Note the granularity is one `write_all`, not one byte: bounding partial
/// writes instead would buy nothing here, because a peer that is not reading
/// stalls a one-byte write exactly as long as a whole-frame one.
pub const WRITER_STALL_MS: u64 = 2_000;

/// The receiving half of a writer's outbound channel, plus the seal that ends
/// it. Constructed by [`WriterHandle::spawn`] and consumed by a writer task.
pub struct OutboundQueue {
    rx: OutboundRx,
    /// `None` once the queue has been sealed — by an explicit
    /// [`WriterHandle::drain`], or by the handle being DROPPED, which R2367
    /// made the same signal. See [`WriterHandle`] for why the two had to
    /// converge once the writer stopped living on its owner's runtime.
    seal: Option<watch::Receiver<bool>>,
    sealed: bool,
}

impl OutboundQueue {
    /// The writer is done with `frame`, which it took with `priority` and has written out:
    /// keep its buffer to be lent again (see [`OutboundRx::recycle`]).
    pub fn recycle(&self, priority: Priority, frame: Vec<u8>) {
        self.rx.recycle(priority, frame);
    }

    /// R3239 — the writer has written `wire` out: a heap frame's buffer is kept
    /// to be lent again ([`Self::recycle`]); a pooled frame's slot goes home
    /// through the completion edge, counted as written.
    pub fn recycle_wire(&self, wire: WireFrame) {
        self.rx.recycle_wire(wire);
    }

    /// Take the next frame, or `None` once the queue is finished.
    ///
    /// Before the seal this is the plain channel receive. After it, the channel
    /// is closed, so the remaining frames are handed over and then `None`
    /// arrives — deterministically, with no dependence on who still holds a
    /// sender.
    pub async fn next(&mut self) -> Option<Vec<u8>> {
        self.next_wire().await.map(WireFrame::into_vec)
    }

    /// R3239 — [`Self::next`] as the [`WireFrame`] the queue holds, which is
    /// what a writer of a pooled queue takes: it starts the frame
    /// ([`WireFrame::begin_write`]), writes it, and hands it back
    /// ([`Self::recycle_wire`]) or drops it.
    pub async fn next_wire(&mut self) -> Option<WireFrame> {
        self.next_wire_with(TakeMode::One)
            .await
            .map(|(_, wire)| wire)
    }

    /// R3366 — [`Self::next_wire`] for a BYTE-STREAM writer: what is queued, up
    /// to a batch, as one buffer ([`OutboundRx::recv_wire_packed`]). The seal
    /// behaves exactly as it does there.
    pub async fn next_wire_packed(&mut self) -> Option<WireFrame> {
        self.next_wire_with(TakeMode::Packed)
            .await
            .map(|(_, wire)| wire)
    }

    /// [`Self::next_wire_packed`] for a writer with a byte stream per lane: one
    /// lane's frames, with the priority of the lane, which names the stream
    /// ([`OutboundRx::recv_wire_by_lane`]). The seal behaves exactly as it does
    /// there.
    pub async fn next_wire_by_lane(&mut self) -> Option<(Priority, WireFrame)> {
        self.next_wire_with(TakeMode::ByLane).await
    }

    async fn next_wire_with(&mut self, mode: TakeMode) -> Option<(Priority, WireFrame)> {
        loop {
            if self.sealed || self.seal.is_none() {
                return self.rx.recv_wire_tagged_with(mode).await;
            }
            let seal = self.seal.as_mut().expect("checked directly above");
            let mut sealed_now = false;
            let frame = tokio::select! {
                biased;
                frame = self.rx.recv_wire_tagged_with(mode) => Some(frame),
                changed = seal.changed() => {
                    sealed_now = match changed {
                        Ok(()) => *seal.borrow_and_update(),
                        // The handle is GONE, so no one can ever seal this
                        // queue: its disappearance IS the seal (R2367).
                        Err(_) => true,
                    };
                    None
                }
            };
            if let Some(frame) = frame {
                return frame;
            }
            if sealed_now {
                self.apply_seal();
            }
        }
    }

    /// Run ONE outbound write under the teardown bound.
    ///
    /// Steady state is an unbounded await — the peer's backpressure is the flow
    /// control there, and a bound would drop frames a caller was told were sent.
    /// Once the queue is sealed the write is bounded by [`WRITER_STALL_MS`]. The
    /// seal is watched CONCURRENTLY with the write rather than checked before
    /// it, so a write already blocked on a wedged peer when teardown lands still
    /// gets the bound armed under it; checking first would leave exactly that
    /// write unbounded, which is the one that hangs.
    ///
    /// `None` means the bound expired. Callers end the writer on it rather than
    /// moving to the next frame: a wedged peer does not un-wedge for frame N+1,
    /// and retrying would multiply one bound by the queue depth.
    pub async fn guarded<F>(&mut self, write: F) -> Option<F::Output>
    where
        F: Future,
    {
        tokio::pin!(write);
        while !self.sealed {
            let Some(seal) = self.seal.as_mut() else {
                return Some(write.await);
            };
            let mut sealed_now = false;
            let out = tokio::select! {
                biased;
                out = &mut write => Some(out),
                changed = seal.changed() => {
                    sealed_now = match changed {
                        Ok(()) => *seal.borrow_and_update(),
                        // Same as `next`: a vanished handle seals (R2367), so
                        // the wedged-peer bound arms here too.
                        Err(_) => true,
                    };
                    None
                }
            };
            if let Some(out) = out {
                return Some(out);
            }
            if sealed_now {
                self.apply_seal();
            }
        }
        timeout(Duration::from_millis(WRITER_STALL_MS), write)
            .await
            .ok()
    }

    /// Whether the queue has been sealed — true once teardown has asked the
    /// writer to finish what it holds and exit.
    pub fn is_sealed(&self) -> bool {
        self.sealed
    }

    /// Close the receiving half: no further enqueue can land, so what is already
    /// buffered is a FINITE set the writer can drain to the end. Already-sent
    /// frames survive `close` — that is what makes this "finish the queue" and
    /// not "drop the queue".
    fn apply_seal(&mut self) {
        self.sealed = true;
        self.seal = None;
        self.rx.close();
    }

    /// Wait `wait` before the next write, as a pacing writer does between datagrams. A queue
    /// that is sealed, or is sealed while the writer waits, does not wait out the rest: teardown
    /// drains what is queued without delay, and a pace is not a reason to hold it. The seal is
    /// applied here as [`Self::next_wire`] applies it.
    pub async fn pause(&mut self, wait: std::time::Duration) {
        if self.sealed {
            return;
        }
        let Some(seal) = self.seal.as_mut() else {
            tokio::time::sleep(wait).await;
            return;
        };
        let sealed_now = tokio::select! {
            biased;
            changed = seal.changed() => match changed {
                Ok(()) => *seal.borrow_and_update(),
                // The handle is gone: its disappearance is the seal (R2367).
                Err(_) => true,
            },
            () = tokio::time::sleep(wait) => false,
        };
        if sealed_now {
            self.apply_seal();
        }
    }
}

/// A spawned writer task's lifecycle handle: the join handle, plus the seal that
/// lets teardown end the task without depending on sender liveness.
///
/// Dropping it SEALS the queue (R2367): the writer finishes what is already
/// buffered and exits. It is therefore the RAII form of [`Self::drain`] — the
/// same terminal meaning, without the await.
///
/// It used to DETACH instead, falling back to sender liveness, and that was
/// defensible only while [`Self::spawn`] used the ambient runtime: the writer
/// then died with its owner's runtime whatever the senders did, so "detach" had
/// a floor under it. R2366 moved every writer onto the process-wide
/// [`WzRuntime::Tx`] subsystem and removed that floor without noticing —
/// a detached writer now outlives its owner's runtime, and an outstanding sender
/// clone pins it FOREVER, holding the link's write half open. The socket then
/// never closes, so the peer never sees the FIN that tells it the session is
/// gone: measured as `a_vanishing_peer_is_purged_from_the_matching_aggregate`
/// going red, where a peer that had vanished was still credited with a matching
/// subscriber on the far side.
///
/// zenoh reaches the same conclusion at the same seam and for the same reason.
/// Its `tx_task` also runs on a process-wide transmit runtime
/// (`io/zenoh-transport/src/unicast/universal/link.rs`
/// @ `ZRuntime::TX.spawn(async move {`), and link close terminates it EXPLICITLY
/// through a cancellation token rather than by letting a runtime fall
/// (`io/zenoh-transport/src/unicast/universal/link.rs`
/// @ `self.task_controller.terminate_all_async().await;`). A shared TX pool and
/// an implicit close signal do not go together in either implementation.
pub struct WriterHandle {
    join: TokioJoinHandle<()>,
    seal: watch::Sender<bool>,
}

impl WriterHandle {
    /// Wire an outbound channel's receiving half into a sealable queue, spawn
    /// `task` over it, and return the handle that owns both ends of teardown.
    ///
    /// Taking the receiver rather than a ready-made queue is deliberate: it
    /// makes this the only route from a channel to a running writer, so a
    /// pipeline cannot end up with a task no one can seal.
    ///
    /// The writer lands on the TRANSMIT subsystem
    /// ([`WzRuntime::Tx`](crate::runtime_pool::WzRuntime)), which is what makes
    /// this one call the whole of wz's TX partition: every stream and datagram
    /// pipeline reaches its writer through here, so an operator lowering
    /// `tx:worker_threads` narrows all ten of them at once. zenoh names the same
    /// subsystem at the same seam — `ZRuntime::TX.spawn` around the unicast
    /// `tx_task` (`io/zenoh-transport/src/unicast/universal/link.rs`
    /// @ `ZRuntime::TX.spawn(async move {`) and around the multicast one
    /// (`io/zenoh-transport/src/multicast/link.rs`
    /// @ `ZRuntime::TX.spawn(async move {`).
    pub fn spawn<F, Fut>(rx: OutboundRx, task: F) -> Self
    where
        F: FnOnce(OutboundQueue) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        Self::spawn_on(WzRuntime::Tx.handle().clone(), rx, task)
    }

    /// [`Self::spawn`] onto a NAMED tokio runtime rather than the TX subsystem.
    ///
    /// The general form, and the escape a caller needs when the writer must
    /// share a runtime with whoever is observing it. That is not a niche:
    /// tokio's paused clock is per-runtime, so a test that advances time and a
    /// writer on another runtime are measuring two different clocks — the
    /// [`WRITER_STALL_MS`] bound would then be spent in real seconds while the
    /// test believes it moved instantly. A host embedding wz inside its own
    /// reactor has the same need for the same reason.
    pub fn spawn_on<F, Fut>(handle: tokio::runtime::Handle, rx: OutboundRx, task: F) -> Self
    where
        F: FnOnce(OutboundQueue) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let (seal, seal_rx) = watch::channel(false);
        let queue = OutboundQueue {
            rx,
            seal: Some(seal_rx),
            sealed: false,
        };
        WriterHandle {
            join: TokioJoinHandle::from_tokio(
                handle.spawn(crate::runtime_pool::in_caller_span(task(queue))),
            ),
            seal,
        }
    }

    /// Terminal drain: seal the queue, then await the writer to COMPLETION.
    ///
    /// The await is unbounded on purpose and is safe to be: the seal makes the
    /// queue finite and [`OutboundQueue::guarded`] bounds the one write a wedged
    /// peer can stall on, so the task terminates in bounded time without a
    /// wall-clock budget that would cut a writer still making progress.
    pub async fn drain(self) {
        let _ = self.seal.send(true);
        let _ = self.join.await;
    }

    /// Abort the writer where it stands, dropping whatever it still holds. The
    /// deliberate opposite of [`Self::drain`] — for callers tearing down a
    /// session whose link is already gone.
    pub fn abort(&self) {
        self.join.abort();
    }

    /// Release the join handle alone, dropping the seal — which, since R2367,
    /// seals the queue. For callers that have already released every sender and
    /// want the raw join: there the queue is finite either way, so this stays
    /// the await-the-tail form of [`Self::drain`] rather than a weaker one.
    pub fn into_join(self) -> TokioJoinHandle<()> {
        self.join
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// A link a test writes through ([`InlineWrite`]): it takes at most `chunk` bytes of a
    /// write, answers `WouldBlock` to every `block_every`th call (never when that is 0), and
    /// keeps what it took, in the order it took it.
    struct FakeLink {
        taken: PlainMutex<Vec<u8>>,
        calls: AtomicUsize,
        chunk: usize,
        block_every: usize,
    }

    impl FakeLink {
        fn new(chunk: usize, block_every: usize) -> Arc<Self> {
            Arc::new(Self {
                taken: PlainMutex::new(Vec::new()),
                calls: AtomicUsize::new(0),
                chunk,
                block_every,
            })
        }

        fn bytes(&self) -> Vec<u8> {
            self.taken.lock().expect("fake link").clone()
        }
    }

    impl InlineWrite for FakeLink {
        fn try_write(&self, buf: &[u8]) -> std::io::Result<usize> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            if self.block_every != 0 && call.is_multiple_of(self.block_every) {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            let take = buf.len().min(self.chunk);
            self.taken
                .lock()
                .expect("fake link")
                .extend_from_slice(&buf[..take]);
            Ok(take)
        }
    }

    /// A datagram link a test writes through ([`InlineWrite`] with `datagrams`): it keeps each
    /// datagram it takes and each one it is told was written, and answers `WouldBlock` to every
    /// write while `refusing` stands.
    struct DatagramLink {
        sent: PlainMutex<Vec<Vec<u8>>>,
        noted: PlainMutex<Vec<(Priority, usize)>>,
        refusing: std::sync::atomic::AtomicBool,
    }

    impl DatagramLink {
        fn new(refusing: bool) -> Arc<Self> {
            Arc::new(Self {
                sent: PlainMutex::new(Vec::new()),
                noted: PlainMutex::new(Vec::new()),
                refusing: std::sync::atomic::AtomicBool::new(refusing),
            })
        }

        fn sent(&self) -> Vec<Vec<u8>> {
            self.sent.lock().expect("datagram link").clone()
        }

        fn noted(&self) -> Vec<(Priority, usize)> {
            self.noted.lock().expect("datagram link").clone()
        }
    }

    impl InlineWrite for DatagramLink {
        fn try_write(&self, buf: &[u8]) -> std::io::Result<usize> {
            if self.refusing.load(Ordering::SeqCst) {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            self.sent.lock().expect("datagram link").push(buf.to_vec());
            Ok(buf.len())
        }

        fn datagrams(&self) -> bool {
            true
        }

        fn wrote(&self, priority: Priority, len: usize) {
            self.noted
                .lock()
                .expect("datagram link")
                .push((priority, len));
        }
    }

    /// A datagram that lands on a datagram link with an inline write is written by the thread
    /// that sends it, whole, and noted as written; nothing is left for the writer, which is
    /// therefore not woken for it.
    #[test]
    fn a_lone_datagram_is_written_by_the_thread_that_sends_it() {
        let (tx, rx) = datagram_outbound_channel();
        let link = DatagramLink::new(false);
        tx.set_inline_write(link.clone());

        tx.send(Priority::Data, b"datagram".to_vec()).expect("open");

        assert_eq!(link.sent(), vec![b"datagram".to_vec()], "written whole");
        assert_eq!(
            link.noted(),
            vec![(Priority::Data, 8)],
            "and noted with its priority and size"
        );
        assert!(!rx.shared.has_queued(), "nothing is left for the writer");
    }

    /// While the writer holds the role (it is mid-write) a datagram that lands stays on the
    /// queue for it, and is not written past the one being written.
    #[test]
    fn a_datagram_landing_while_the_writer_writes_is_left_to_the_writer() {
        let (tx, rx) = datagram_outbound_channel();
        let link = DatagramLink::new(false);
        tx.set_inline_write(link.clone());
        let role = rx.shared.try_acquire_role().expect("the role is free");

        tx.send(Priority::Data, b"datagram".to_vec()).expect("open");

        assert!(
            link.sent().is_empty(),
            "not written from the sending thread"
        );
        assert!(rx.shared.has_queued(), "the writer's to write");
        drop(role);
    }

    /// A STREAM link's frames are not written by the thread that lands them: a stream sender
    /// writes only through its own flush, which coalesces.
    #[test]
    fn a_frame_landing_on_a_stream_link_is_left_to_the_writer() {
        let (tx, rx) = outbound_channel();
        let link = FakeLink::new(usize::MAX, 0);
        tx.set_inline_write(link.clone());

        tx.send(Priority::Data, b"frame".to_vec()).expect("open");

        assert!(
            link.bytes().is_empty(),
            "nothing written from the sending thread"
        );
        assert!(rx.shared.has_queued(), "the writer's to write");
    }

    /// A datagram the link does not take now is left to the writer whole, and noted by nobody
    /// until it is written.
    #[tokio::test]
    async fn a_datagram_the_link_refuses_now_is_the_writers_whole() {
        let (tx, mut rx) = datagram_outbound_channel();
        let link = DatagramLink::new(true);
        tx.set_inline_write(link.clone());

        tx.send(Priority::Data, b"datagram".to_vec()).expect("open");

        assert!(link.noted().is_empty(), "not written, so not noted");
        assert_eq!(
            rx.recv().await.expect("the datagram"),
            b"datagram",
            "the writer takes it whole"
        );
    }

    /// The line has spoken when a write FINISHES, not when a frame is queued: a queue that has
    /// had frames handed to it and written none reports no write, and one the writer has
    /// finished with reports the time since.
    #[tokio::test]
    async fn the_write_report_moves_when_the_writer_finishes_and_not_when_a_frame_is_queued() {
        let (tx, mut rx) = outbound_channel();
        assert_eq!(tx.ms_since_wire_write(), None, "nothing written yet");

        tx.send(Priority::Data, b"frame".to_vec()).expect("open");
        assert_eq!(
            tx.ms_since_wire_write(),
            None,
            "a queued frame has not been written"
        );

        let wire = rx.recv_wire().await.expect("the frame");
        assert_eq!(
            tx.ms_since_wire_write(),
            None,
            "a frame the writer has taken but not finished has not been written"
        );
        rx.recycle_wire(wire);
        let ago = tx
            .ms_since_wire_write()
            .expect("the writer finished a write");
        assert!(ago < 1_000, "the report is the time since: {ago} ms");
    }

    /// The thread that carries session liveness writes a keepalive without the writer, and takes
    /// nothing but it: the data queued beside it stays for the writer. The queue puts every
    /// frame in one lane (no QoS), which is the case that has no control lane to take from.
    #[tokio::test]
    async fn an_urgent_frame_is_written_inline_ahead_of_the_data() {
        let (tx, rx) = outbound_channel();
        rx.shared.state.lock().expect("lanes").single_lane = true;
        let link = FakeLink::new(usize::MAX, 0);
        tx.set_inline_write(link.clone());
        tx.send(Priority::Control, b"data".to_vec()).expect("open");

        tx.send_urgent(b"keepalive".to_vec()).expect("open");

        assert_eq!(link.bytes(), b"keepalive", "only the urgent frame left");
        assert!(rx.shared.has_queued(), "the data is still the writer's");
        assert!(
            tx.ms_since_wire_write().is_some(),
            "a finished urgent write is the line speaking"
        );
    }

    /// What the link queued before its established shape is the handshake, and an urgent frame
    /// stays behind it: the thread that sends the keepalive writes the OpenAck the writer has not
    /// reached, then the keepalive, and leaves the data to the writer. With one lane and with a
    /// lane per priority alike, since the handshake was queued before either.
    #[tokio::test]
    async fn an_urgent_frame_written_inline_stays_behind_the_handshake() {
        for qos in [false, true] {
            let (tx, mut rx) = outbound_channel();
            let link = FakeLink::new(usize::MAX, 0);
            tx.set_inline_write(link.clone());
            tx.send(Priority::Control, b"openack,".to_vec())
                .expect("open");
            tx.reshape(session_shape(qos));
            tx.send(Priority::Data, b"data".to_vec()).expect("open");

            tx.send_urgent(b"keepalive".to_vec()).expect("open");

            assert_eq!(link.bytes(), b"openack,keepalive", "qos {qos}");
            assert_eq!(rx.try_recv(), Some(b"data".to_vec()), "qos {qos}");
        }
    }

    /// The writer keeps the same order in each way it takes frames: the handshake, the urgent
    /// frame, the data. Once the handshake has left, an urgent frame passes every lane.
    #[tokio::test]
    async fn an_urgent_frame_the_writer_takes_stays_behind_the_handshake() {
        for mode in ["one", "packed", "by lane"] {
            let (tx, rx) = outbound_channel();
            let mut rx = if mode == "by lane" {
                rx.with_stream_lanes()
            } else {
                rx
            };
            tx.send(Priority::Control, b"openack".to_vec())
                .expect("open");
            tx.reshape(session_shape(true));
            tx.send(Priority::Control, b"ctl".to_vec()).expect("open");
            tx.send_urgent(b"ka-1".to_vec()).expect("open");
            let mut order = Vec::new();
            for turn in 0..4 {
                let wire = match mode {
                    "one" => rx.recv_wire().await,
                    "packed" => rx.recv_wire_packed().await,
                    _ => rx.recv_wire_by_lane().await.map(|(_, wire)| wire),
                };
                order.push(wire.expect("a frame").into_vec());
                if turn == 1 {
                    tx.send_urgent(b"ka-2".to_vec()).expect("open");
                }
            }
            assert_eq!(
                order,
                [
                    b"openack".to_vec(),
                    b"ka-1".to_vec(),
                    b"ka-2".to_vec(),
                    b"ctl".to_vec()
                ],
                "{mode}"
            );
        }
    }

    /// On a pooled queue the handshake lies in a slot, and an urgent frame stays behind it too.
    #[cfg(feature = "runtime-zero-copy")]
    #[test]
    fn an_urgent_frame_stays_behind_the_handshake_in_a_slot() {
        let (tx, mut rx) = outbound_channel_pooled();
        tx.send_framed(Priority::Control, b"", b"openack")
            .expect("a slot");
        tx.reshape(session_shape(true));
        tx.send_framed(Priority::Data, b"", b"data")
            .expect("a slot");
        tx.send_urgent(b"keepalive".to_vec()).expect("open");

        assert_eq!(rx.try_recv(), Some(b"openack".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"keepalive".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"data".to_vec()));
    }

    /// Without a way to write from another thread an urgent frame waits for the writer, which
    /// takes it before every lane at its next frame boundary, whatever the lanes hold.
    #[tokio::test]
    async fn an_urgent_frame_is_the_writers_next_frame_whatever_the_lanes_hold() {
        let (tx, mut rx) = outbound_channel();
        tx.send(Priority::Data, b"first".to_vec()).expect("open");
        tx.send(Priority::Data, b"second".to_vec()).expect("open");
        tx.send_urgent(b"keepalive".to_vec()).expect("open");

        assert_eq!(rx.recv().await.expect("a frame"), b"keepalive");
        assert_eq!(rx.recv().await.expect("a frame"), b"first");
        assert_eq!(rx.recv().await.expect("a frame"), b"second");
    }

    /// The keepalive due at the establishment does not pass the handshake's last step, which the
    /// writer had not written when the session was established: the peer ends the establishment
    /// on any message but the OpenAck it awaits. It still passes the data queued behind it. Held
    /// for every take of the queue, over a session with QoS and one without. Turned red by
    /// `take_opening_or_urgent` taking the urgent frame first.
    #[test]
    fn a_keepalive_at_the_establishment_follows_the_handshakes_last_step() {
        type Take = fn(&mut LaneState) -> (Taken, bool);
        let takes: [(&str, Take); 3] = [
            ("one", |st| st.take_next()),
            ("packed", |st| st.take_next_packed(BATCH_BYTES)),
            ("by lane", |st| st.take_lane_packed(BATCH_BYTES)),
        ];
        for qos in [true, false] {
            for (name, take) in takes {
                let (tx, rx) = outbound_channel();
                tx.send(Priority::Control, b"open-ack".to_vec())
                    .expect("open");
                tx.reshape(established_shape(qos));
                tx.send(Priority::Data, b"put".to_vec()).expect("open");
                tx.send_urgent(b"keepalive".to_vec()).expect("open");

                let mut st = rx.shared.state.lock().expect("lanes");
                let order: Vec<Vec<u8>> = std::iter::from_fn(|| match take(&mut st).0 {
                    Taken::Frame(_, Out::Heap(frame, _)) => Some(frame),
                    _ => None,
                })
                .collect();
                assert_eq!(
                    order,
                    [&b"open-ack"[..], b"keepalive", b"put"],
                    "{name}, qos {qos}"
                );
            }
        }
    }

    /// The thread that sends the keepalive writes the handshake's step ahead of it itself, so a
    /// starved writer holds neither, and leaves the data to the writer. Turned red by
    /// `take_urgent_only` taking the urgent frame alone.
    #[test]
    fn an_inline_keepalive_writes_the_handshakes_last_step_ahead_of_it() {
        let (tx, rx) = outbound_channel();
        let link = FakeLink::new(usize::MAX, 0);
        tx.set_inline_write(link.clone());
        tx.send(Priority::Control, b"open-ack,".to_vec())
            .expect("open");
        tx.reshape(established_shape(true));
        tx.send(Priority::Data, b"put".to_vec()).expect("open");

        tx.send_urgent(b"keepalive".to_vec()).expect("open");

        assert_eq!(link.bytes(), b"open-ack,keepalive");
        assert!(rx.shared.has_queued(), "the put is still the writer's");
    }

    /// A fence raised once the session is open does not hold the handshake's last step behind
    /// the data the fence is owed. Turned red by `take_opening` not asked before the lanes.
    #[test]
    fn a_fence_does_not_hold_the_handshakes_last_step() {
        let (tx, mut rx) = outbound_channel();
        tx.send(Priority::Control, b"open-ack".to_vec())
            .expect("open");
        tx.reshape(established_shape(true));
        tx.send(Priority::Data, b"put".to_vec()).expect("open");
        tx.fence();
        tx.send(Priority::Control, b"undeclare".to_vec())
            .expect("open");

        assert_eq!(rx.try_recv(), Some(b"open-ack".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"put".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"undeclare".to_vec()));
    }

    /// The shape an established session gives its link's queue, with or without QoS.
    fn established_shape(qos: bool) -> wz_session_core::link::TxQueueShape {
        wz_session_core::link::TxQueueShape {
            sizes: [DEFAULT_QUEUE_SIZE; Priority::NUM],
            qos,
            batch_bytes: BATCH_BYTES,
            queue_unit_bytes: BATCH_BYTES,
            pipeline: wz_session_core::link::TxPipeline::DEFAULT,
        }
    }

    /// An urgent frame is never refused for room: a full lane is where a keepalive is most
    /// needed, and the lane's bound does not count it.
    #[tokio::test]
    async fn an_urgent_frame_is_not_counted_against_a_lane() {
        let (tx, rx) = outbound_channel_with_capacity([1; Priority::NUM], 1);
        tx.send(Priority::Data, vec![0u8; 64]).expect("open");
        let occupied = rx.shared.state.lock().expect("lanes").occupied;

        tx.send_urgent(b"keepalive".to_vec()).expect("open");

        assert_eq!(
            rx.shared.state.lock().expect("lanes").occupied,
            occupied,
            "no lane's bytes moved"
        );
    }

    /// An urgent frame does not start past the rest of a partly written one: the carry goes
    /// first, so the bytes of two frames never interleave.
    #[tokio::test]
    async fn an_urgent_frame_waits_for_the_carried_rest_of_a_frame() {
        let (tx, rx) = outbound_channel();
        // Takes three bytes a call, and blocks on every second call.
        let link = FakeLink::new(3, 2);
        tx.set_inline_write(link.clone());
        tx.send(Priority::Data, b"abcdef".to_vec()).expect("open");
        // The writer's own inline write takes "abc" and leaves "def" in the carry.
        assert!(rx.shared.write_inline(link.as_ref()), "the rest is carried");
        assert_eq!(link.bytes(), b"abc", "the link took part of the frame");

        tx.send_urgent(b"KA".to_vec()).expect("open");

        assert_eq!(
            link.bytes(),
            b"abcdef",
            "the carried rest is written first; the keepalive after it, not inside it"
        );
        assert!(rx.shared.has_queued(), "the keepalive waits in the carry");
    }

    /// A lone message staged on a link that can be written from a sender's thread is flushed,
    /// written and finished by that thread, and the writer is not woken for it: nothing is
    /// queued and no wake-up is waiting.
    #[tokio::test]
    async fn a_lone_message_is_flushed_by_its_sender_and_the_writer_is_not_woken() {
        let (tx, rx) = outbound_channel();
        let link = FakeLink::new(usize::MAX, 0);
        tx.set_inline_write(link.clone());
        let hook_tx = tx.clone();
        tx.set_idle_hook(Arc::new(move || {
            let _ = hook_tx.send(Priority::DEFAULT, b"frame".to_vec());
            IdleFlush::Drained
        }));

        tx.wake_for_flush();

        assert_eq!(link.bytes(), b"frame", "the sender wrote its own message");
        assert!(
            !rx.shared.has_queued(),
            "and nothing is left for the writer"
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(30), rx.shared.ready.notified())
                .await
                .is_err(),
            "the writer was not woken: the flush did not hand it a frame"
        );
    }

    /// A write the link takes part of leaves the rest in the carry for the writer, who writes
    /// it before anything staged after it, and is woken to.
    #[tokio::test]
    async fn the_rest_of_a_partly_written_frame_goes_to_the_writer_first() {
        let (tx, mut rx) = outbound_channel();
        // Three bytes, then the link blocks.
        let link = FakeLink::new(3, 2);
        tx.set_inline_write(link.clone());
        let hook_tx = tx.clone();
        tx.set_idle_hook(Arc::new(move || {
            let _ = hook_tx.send(Priority::DEFAULT, b"abcdefgh".to_vec());
            IdleFlush::Drained
        }));

        tx.wake_for_flush();

        assert_eq!(link.bytes(), b"abc", "the link took three bytes of it");
        assert!(
            tokio::time::timeout(Duration::from_secs(5), rx.shared.ready.notified())
                .await
                .is_ok(),
            "the writer is woken for the rest"
        );
        // Staged after the part write, so it must come after the rest.
        tx.send(Priority::DEFAULT, b"next".to_vec()).expect("send");
        let rest = rx.recv_wire_packed().await.expect("the carried rest");
        assert_eq!(
            &*rest, b"defgh",
            "the rest comes first, from where the link stopped"
        );
        rx.recycle_wire(rest);
        let next = rx.recv_wire_packed().await.expect("the frame behind it");
        assert_eq!(&*next, b"next");
        rx.recycle_wire(next);
    }

    /// A stream is not flushed message by message by its senders: when many messages were
    /// staged since the last flush the writer coalesces them, and a sender that wrote its own
    /// would make a system call of each.
    #[tokio::test]
    async fn a_stream_is_left_to_the_writer() {
        let (tx, rx) = outbound_channel();
        let link = FakeLink::new(usize::MAX, 0);
        tx.set_inline_write(link.clone());
        tx.shared.staged.fetch_add(10, Ordering::Relaxed);

        tx.wake_for_flush();

        assert!(link.bytes().is_empty(), "no sender wrote anything");
        assert!(
            tokio::time::timeout(Duration::from_secs(5), rx.shared.ready.notified())
                .await
                .is_ok(),
            "the writer is woken to flush, as it always was"
        );
    }

    /// A queue shaped with the batching bound `limit_us`, whose idle hook answers `answer` and
    /// keeps the instant of every call, a frame handed to the queue on each `Drained`.
    fn shaped_with_hook(
        limit_us: u64,
        answer: impl Fn(usize) -> IdleFlush + Send + Sync + 'static,
    ) -> (OutboundTx, OutboundRx, Arc<std::sync::Mutex<Vec<Instant>>>) {
        use wz_session_core::link::{TxPipeline, TxQueueShape};
        let (tx, rx) = outbound_channel();
        tx.reshape(TxQueueShape {
            sizes: [DEFAULT_QUEUE_SIZE; Priority::NUM],
            qos: true,
            batch_bytes: BATCH_BYTES,
            queue_unit_bytes: BATCH_BYTES,
            pipeline: TxPipeline {
                batching_time_limit_us: limit_us,
                ..TxPipeline::DEFAULT
            },
        });
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let hook_calls = calls.clone();
        let hook_tx = tx.clone();
        tx.set_idle_hook(Arc::new(move || {
            let mut calls = hook_calls.lock().expect("hook calls");
            calls.push(Instant::now());
            let said = answer(calls.len());
            if said == IdleFlush::Drained {
                let _ = hook_tx.send(Priority::DEFAULT, b"flushed".to_vec());
            }
            said
        }));
        (tx, rx, calls)
    }

    /// A producer thread that stages until told to stop, on `tx`'s count.
    fn staging_producer(tx: &OutboundTx) -> (Arc<AtomicBool>, std::thread::JoinHandle<()>) {
        let stop = Arc::new(AtomicBool::new(false));
        let shared = tx.shared.clone();
        let flag = stop.clone();
        let producer = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                shared.staged.fetch_add(1, Ordering::Relaxed);
                std::hint::spin_loop();
            }
        });
        (stop, producer)
    }

    /// `transport/link/tx/queue/batching/time_limit`, upstream's backoff threshold: a writer whose
    /// flush finds a producer holding an open frame looks again, and holds the frames back while
    /// the producers keep staging until the bound has passed since the first of them, and no
    /// longer. Past the bound a sender that still holds its frame is the one to wake the writer,
    /// so the writer does not keep looking.
    #[tokio::test]
    async fn a_writer_told_a_sender_held_a_frame_backs_off_for_the_bound_and_no_longer() {
        const LIMIT: Duration = Duration::from_millis(50);
        let (tx, mut rx, calls) =
            shaped_with_hook(LIMIT.as_micros() as u64, |_| IdleFlush::SenderHeld);
        let (stop, producer) = staging_producer(&tx);
        let staged_at = Instant::now();
        tx.wake_for_flush();
        let writer = tokio::spawn(async move { rx.recv_wire_packed().await.is_some() });
        tokio::time::sleep(LIMIT * 4).await;
        stop.store(true, Ordering::Relaxed);
        producer.join().expect("the producer thread");
        writer.abort();
        let calls = calls.lock().expect("hook calls").clone();
        assert!(calls.len() >= 2, "the writer backed off and looked again");
        for (n, call) in calls.iter().enumerate().skip(1) {
            let at = call.duration_since(staged_at);
            assert!(
                at >= LIMIT,
                "flush {n} came {at:?} after the first message, inside the bound"
            );
        }
        let second = calls[1].duration_since(staged_at);
        assert!(
            second < LIMIT + Duration::from_millis(150),
            "the second flush came {second:?} after the first message, long past the bound"
        );
        // Past the bound the writer does not look again for a held frame: a third call is the
        // idle run it makes on any wake (the request's own notice, still stored), not a spin.
        assert!(
            calls.len() <= 3,
            "{} flushes: past the bound the writer kept looking",
            calls.len()
        );
    }

    /// A bound of nothing holds nothing back: a writer whose flush finds a producer holding a
    /// frame does not look again, as upstream's backoff with a zero threshold pulls at its first
    /// look. The control is the test above, the same producer and hook under a bound of 50 ms.
    #[tokio::test]
    async fn a_zero_batching_bound_never_backs_off() {
        let (tx, mut rx, calls) = shaped_with_hook(0, |_| IdleFlush::SenderHeld);
        let (stop, producer) = staging_producer(&tx);
        tx.wake_for_flush();
        let writer = tokio::spawn(async move { rx.recv_wire_packed().await.is_some() });
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop.store(true, Ordering::Relaxed);
        producer.join().expect("the producer thread");
        writer.abort();
        assert_eq!(calls.lock().expect("hook calls").len(), 1);
    }

    /// A flush that found no producer holding a frame leaves at once, whatever the bound and
    /// however fast the producers stage: the writer holds back only for a producer caught in the
    /// middle of adding, which is upstream's rule, and never for the count moving.
    #[tokio::test]
    async fn a_flush_that_found_no_sender_holding_leaves_at_once_under_a_long_bound() {
        let (tx, mut rx, calls) = shaped_with_hook(10_000_000, |_| IdleFlush::Drained);
        let (stop, producer) = staging_producer(&tx);
        tx.wake_for_flush();
        let frame = tokio::time::timeout(Duration::from_secs(5), rx.recv_wire_packed())
            .await
            .expect("the flush left well inside the bound")
            .expect("a frame");
        stop.store(true, Ordering::Relaxed);
        producer.join().expect("the producer thread");
        assert_eq!(&*frame, b"flushed");
        assert_eq!(calls.lock().expect("hook calls").len(), 1);
    }

    /// A queue that has not been shaped yet holds a stream back for the writer's own bound,
    /// and a shape replaces it with the session's.
    #[test]
    fn a_shape_hands_the_writer_its_batching_bound() {
        use wz_session_core::link::{TxPipeline, TxQueueShape, BATCHING_TIME_LIMIT_US};
        let (tx, _rx) = outbound_channel();
        assert_eq!(
            tx.shared.batching_time_limit_us.load(Ordering::Relaxed),
            BATCHING_TIME_LIMIT_US
        );
        tx.reshape(TxQueueShape {
            sizes: [DEFAULT_QUEUE_SIZE; Priority::NUM],
            qos: false,
            batch_bytes: BATCH_BYTES,
            queue_unit_bytes: BATCH_BYTES,
            pipeline: TxPipeline {
                batching_time_limit_us: 7_000,
                ..TxPipeline::DEFAULT
            },
        });
        assert_eq!(
            tx.shared.batching_time_limit_us.load(Ordering::Relaxed),
            7_000
        );
    }

    /// `transport/link/tx/queue/allocation/mode`, read off the buffers a queue holds before its
    /// first frame: an `init` shape allocates every batch its reachable lanes may hold (all of
    /// them with QoS, the DEFAULT lane's without), hands the session one of them for its first
    /// frame, and keeps them all when they come back; a `lazy` shape, upstream's default,
    /// allocates none until a frame wants one and keeps no more than the spare bound.
    #[test]
    fn an_init_queue_holds_its_batches_before_the_first_frame_and_a_lazy_one_none() {
        use wz_session_core::link::{QueueAllocation, TxPipeline, TxQueueShape};
        const BATCH: usize = 1_024;
        let shaped = |allocation: QueueAllocation, qos: bool| {
            let (tx, rx) = outbound_channel();
            tx.reshape(TxQueueShape {
                sizes: [3; Priority::NUM],
                qos,
                batch_bytes: BATCH,
                queue_unit_bytes: BATCH,
                pipeline: TxPipeline {
                    allocation,
                    ..TxPipeline::DEFAULT
                },
            });
            (tx, rx)
        };

        let (tx, _rx) = shaped(QueueAllocation::Init, true);
        let all = 3 * Priority::NUM;
        assert_eq!(
            tx.spare_count(),
            all,
            "every lane's batches, before any frame"
        );
        let first = tx.take_buffer(Priority::DEFAULT, BATCH + 2);
        assert!(
            first.capacity() >= BATCH + 2,
            "a whole batch and its prefix"
        );
        assert_eq!(
            tx.spare_count(),
            all - 1,
            "the first frame is built in one of them"
        );
        // Each lane lends its own three, and a fourth on a lane is a fresh one.
        let mut rest: Vec<(Priority, Vec<u8>)> = Vec::new();
        for wire in 0..Priority::NUM as u8 {
            let priority = Priority::from_wire(wire);
            let own = if priority == Priority::DEFAULT { 2 } else { 3 };
            for _ in 0..own {
                rest.push((priority, tx.take_buffer(priority, BATCH + 2)));
            }
        }
        assert_eq!(tx.spare_count(), 0);
        tx.return_buffer(Priority::DEFAULT, first);
        for (priority, buf) in rest {
            tx.return_buffer(priority, buf);
        }
        assert_eq!(
            tx.spare_count(),
            all,
            "and every one is kept when it comes back"
        );

        let (tx, _rx) = shaped(QueueAllocation::Init, false);
        assert_eq!(
            tx.spare_count(),
            3,
            "a session without QoS has the one lane"
        );
        let other = tx.take_buffer(Priority::Control, BATCH + 2);
        assert_eq!(
            tx.spare_count(),
            2,
            "every priority takes the one lane, and lends its batches"
        );
        tx.return_buffer(Priority::Control, other);
        assert_eq!(tx.spare_count(), 3);

        // CONTROL: the lazy shape, which the same sizes leave with nothing taken up front.
        let (tx, _rx) = shaped(QueueAllocation::Lazy, true);
        assert_eq!(
            tx.spare_count(),
            0,
            "a lazy queue takes nothing until a frame wants it"
        );
    }

    /// Open-debt item 952 — a lane lends only the buffers that came back to it, as upstream's
    /// stage of a priority refills from its own ring: the buffers the handshake built on the
    /// control lane are not the data lane's, so a lazy queue's data lane makes its own when
    /// traffic wants them (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `None if self.batch_allocs < self.batch_config.0 => {`). Once a session without QoS has
    /// its one lane, a buffer coming back to another is freed, and each lane keeps no more than
    /// its queue's size.
    #[test]
    fn a_lane_lends_only_its_own_buffers_and_a_lane_no_frame_takes_keeps_none() {
        use wz_session_core::link::{QueueAllocation, TxPipeline, TxQueueShape};
        const BATCH: usize = 1_024;
        let shape = |qos: bool| TxQueueShape {
            sizes: [2; Priority::NUM],
            qos,
            batch_bytes: BATCH,
            queue_unit_bytes: BATCH,
            pipeline: TxPipeline {
                allocation: QueueAllocation::Lazy,
                ..TxPipeline::DEFAULT
            },
        };

        // The handshake's frame, built and written on the control lane before the shape.
        let (tx, rx) = outbound_channel();
        let handshake = tx.take_buffer(Priority::Control, BATCH + 2);
        let handshake_at = handshake.as_ptr();
        rx.recycle(Priority::Control, handshake);
        assert_eq!(tx.spare_count(), 1, "CONTROL: the control lane keeps it");
        tx.reshape(shape(true));
        let data = tx.take_buffer(Priority::DEFAULT, BATCH + 2);
        assert!(
            data.as_ptr() != handshake_at,
            "the data lane makes its own buffer, not the control lane's"
        );
        assert_eq!(tx.spare_count(), 1, "the control lane still keeps its own");
        let control = tx.take_buffer(Priority::Control, BATCH + 2);
        assert_eq!(
            control.as_ptr(),
            handshake_at,
            "CONTROL: its own lane lends it"
        );

        // A session without QoS: every frame takes the DEFAULT lane, so the control lane's
        // buffer is freed when the shape comes, and so is the handshake's frame the writer
        // took from the control lane and gives back after the shape.
        let (tx, mut rx) = outbound_channel();
        rx.recycle(Priority::Control, Vec::with_capacity(BATCH + 2));
        rx.recycle(Priority::Control, Vec::with_capacity(BATCH + 2));
        let mut frame = tx.take_buffer(Priority::Control, BATCH + 2);
        assert_eq!(
            tx.spare_count(),
            1,
            "CONTROL: the control lane keeps the other"
        );
        frame.extend_from_slice(b"handshake");
        tx.send(Priority::Control, frame).expect("queued");
        let (_, wire) = rx.try_recv_wire_tagged().expect("the handshake's frame");
        tx.reshape(shape(false));
        assert_eq!(
            tx.spare_count(),
            0,
            "the shape frees the lane no frame takes"
        );
        rx.recycle_wire(wire);
        assert_eq!(tx.spare_count(), 0, "and the frame written from it");
        rx.recycle(Priority::Control, Vec::with_capacity(BATCH));
        assert_eq!(
            tx.spare_count(),
            1,
            "CONTROL: a frame of any priority now takes, and gives back to, the one lane"
        );

        // Each lane keeps no more than its queue's size.
        let (tx, rx) = outbound_channel();
        tx.reshape(shape(true));
        let held: Vec<Vec<u8>> = (0..4)
            .map(|_| tx.take_buffer(Priority::DEFAULT, BATCH + 2))
            .collect();
        for buf in held {
            rx.recycle(Priority::DEFAULT, buf);
        }
        assert_eq!(tx.spare_count(), 2, "the DEFAULT lane's size");
    }

    /// A sender that finds a flush has just run does not flush its own message, however few
    /// were staged since: one sender of a stream always finds only its own, and a flush per
    /// message would turn the stream into a system call each. The last flush is put in the
    /// future so that no clock can make this pass by chance.
    #[tokio::test]
    async fn a_message_right_after_a_flush_is_left_to_the_writer() {
        let (tx, rx) = outbound_channel();
        let link = FakeLink::new(usize::MAX, 0);
        tx.set_inline_write(link.clone());
        let hook_tx = tx.clone();
        tx.set_idle_hook(Arc::new(move || {
            let _ = hook_tx.send(Priority::DEFAULT, b"frame".to_vec());
            IdleFlush::Drained
        }));
        let in_a_minute = tx.shared.now_ns() + 60_000_000_000;
        tx.shared
            .last_flush_ns
            .store(in_a_minute, Ordering::Relaxed);

        tx.wake_for_flush();

        assert!(link.bytes().is_empty(), "no sender wrote anything");
        assert!(
            tokio::time::timeout(Duration::from_secs(5), rx.shared.ready.notified())
                .await
                .is_ok(),
            "the writer is woken to flush, as it always was"
        );

        // And the same queue, quiet again, is flushed by its sender.
        tx.shared
            .last_flush_ns
            .store(NEVER_FLUSHED, Ordering::Relaxed);
        tx.shared.flush_wanted.store(false, Ordering::SeqCst);
        tx.wake_for_flush();
        assert_eq!(
            link.bytes(),
            b"frame",
            "a quiet link's message is flushed inline"
        );
    }

    /// On a queue that knows what its link hears, a sender past the quiet floor writes its own
    /// message only as a turn of a conversation (the link heard something since the last flush)
    /// or after the batching time limit; a sender of a one-way stream, however slowly it makes
    /// each message, leaves it to the writer. Measured before this rule on wz's C ABI: an
    /// unoptimised build wrote a burst of 4,000 puts one put a batch.
    #[tokio::test]
    async fn a_one_way_stream_slower_than_the_floor_is_left_to_the_writer() {
        let (tx, rx) = outbound_channel();
        let link = FakeLink::new(usize::MAX, 0);
        let hearing = LinkHearing::default();
        tx.set_hearing(hearing.clone());
        tx.set_inline_write(link.clone());
        let hook_tx = tx.clone();
        tx.set_idle_hook(Arc::new(move || {
            let _ = hook_tx.send(Priority::DEFAULT, b"frame".to_vec());
            IdleFlush::Drained
        }));
        // Room on the queue's clock to place a flush in the past.
        std::thread::sleep(Duration::from_millis(5));
        let limit_ns = wz_session_core::link::BATCHING_TIME_LIMIT_US * 1_000;
        let past_the_floor = || tx.shared.now_ns() - (INLINE_MIN_QUIET_NS + limit_ns) / 2;
        tx.shared
            .last_flush_ns
            .store(past_the_floor(), Ordering::Relaxed);

        tx.wake_for_flush();

        assert!(
            link.bytes().is_empty(),
            "a message past the floor but inside the time limit, with nothing heard, is not \
             written by its sender"
        );
        assert!(
            tokio::time::timeout(Duration::from_secs(5), rx.shared.ready.notified())
                .await
                .is_ok(),
            "the writer is woken to flush it"
        );

        // The link hears a frame: the next message is a turn of a conversation.
        hearing.heard();
        tx.shared
            .last_flush_ns
            .store(past_the_floor(), Ordering::Relaxed);
        tx.shared.flush_wanted.store(false, Ordering::SeqCst);
        tx.wake_for_flush();
        assert_eq!(
            link.bytes(),
            b"frame",
            "a message after the link heard something is written by its sender"
        );
    }

    /// A queue nothing will read is not written through: its senders flush nothing.
    #[tokio::test]
    async fn a_closed_queue_is_not_written_through() {
        let (tx, rx) = outbound_channel();
        let link = FakeLink::new(usize::MAX, 0);
        tx.set_inline_write(link.clone());
        let hook_tx = tx.clone();
        tx.set_idle_hook(Arc::new(move || {
            let _ = hook_tx.send(Priority::DEFAULT, b"late".to_vec());
            IdleFlush::Drained
        }));
        drop(rx);

        tx.wake_for_flush();

        assert!(link.bytes().is_empty(), "a closed queue wrote nothing");
    }

    /// A queue whose data is its writer's alone is not written through by a sender, however
    /// quiet the link: the lone message stays staged, and the writer is woken to flush it. The
    /// same queue without the mark is flushed by its sender
    /// (`a_message_right_after_a_flush_is_left_to_the_writer`, its second half).
    #[tokio::test]
    async fn a_writer_only_queue_leaves_a_lone_message_to_the_writer() {
        let (tx, rx) = outbound_channel();
        let link = FakeLink::new(usize::MAX, 0);
        tx.set_inline_write(link.clone());
        let hook_tx = tx.clone();
        tx.set_idle_hook(Arc::new(move || {
            let _ = hook_tx.send(Priority::DEFAULT, b"frame".to_vec());
            IdleFlush::Drained
        }));
        tx.set_writer_only();

        tx.wake_for_flush();

        assert!(link.bytes().is_empty(), "no sender wrote anything");
        assert!(!rx.shared.has_queued(), "the message is still staged");
        assert!(
            tokio::time::timeout(Duration::from_secs(5), rx.shared.ready.notified())
                .await
                .is_ok(),
            "the writer is woken to flush it"
        );
    }

    /// On a datagram link whose data is its writer's alone, a datagram that lands is left on
    /// the queue for the writer, where an unmarked one is written by the thread that sends it
    /// (`a_lone_datagram_is_written_by_the_thread_that_sends_it`).
    #[test]
    fn a_writer_only_datagram_link_leaves_a_landed_datagram_to_the_writer() {
        let (tx, rx) = datagram_outbound_channel();
        let link = DatagramLink::new(false);
        tx.set_inline_write(link.clone());
        tx.set_writer_only();

        tx.send(Priority::Data, b"datagram".to_vec()).expect("open");

        assert!(
            link.sent().is_empty(),
            "not written from the sending thread"
        );
        assert!(rx.shared.has_queued(), "the writer's to write");
    }

    /// The mark keeps data off the sender's thread and nothing else: a keepalive is still
    /// written by the thread that sends it, which carries liveness and no data.
    #[tokio::test]
    async fn a_writer_only_queue_still_writes_its_keepalive_inline() {
        let (tx, rx) = outbound_channel();
        let link = FakeLink::new(usize::MAX, 0);
        tx.set_inline_write(link.clone());
        tx.set_writer_only();

        tx.send_urgent(b"keepalive".to_vec()).expect("open");

        assert_eq!(link.bytes(), b"keepalive", "the urgent frame left inline");
        assert!(!rx.shared.has_queued(), "nothing is left for the writer");
    }

    /// Several senders flushing their own messages, and a writer, over a link that takes a
    /// few bytes at a time and sometimes none: whichever thread takes a frame writes it before
    /// another thread takes the next, and what a sender could not finish the writer does first.
    /// The bytes that reach the link are every frame, once, in each sender's order, and no
    /// frame is cut by another's. Run over fresh queues, since what it looks for is a race
    /// that one run may not meet: at least 25 rounds, and more until enough of them have
    /// reached a sender's own flush, because how often the role is won depends on how many
    /// cores the machine leaves the five threads (a loaded runner won it 90 times in 25).
    #[test]
    fn senders_that_write_their_own_messages_and_the_writer_keep_the_stream_in_order() {
        const MIN_ROUNDS: usize = 25;
        const MAX_ROUNDS: usize = 400;
        // Most attempts find the role held (four senders and a writer contend for it); a few
        // hundred that get it are each a flush whose rest the writer must finish.
        const ENOUGH_INLINE_FLUSHES: usize = 100;
        let mut inline_flushes = 0;
        let mut rounds = 0;
        while rounds < MIN_ROUNDS
            || (inline_flushes <= ENOUGH_INLINE_FLUSHES && rounds < MAX_ROUNDS)
        {
            inline_flushes += one_race_of_senders_and_the_writer();
            rounds += 1;
        }
        assert!(
            inline_flushes > ENOUGH_INLINE_FLUSHES,
            "the race must reach the senders' own flush ({inline_flushes} in {rounds} rounds)"
        );
    }

    /// One run of the race described above; how many messages a sender flushed itself.
    fn one_race_of_senders_and_the_writer() -> usize {
        const SENDERS: u8 = 4;
        const EACH: u32 = 3000;
        const FRAME: usize = 6;
        let (tx, mut rx) = outbound_channel();
        // Five bytes at a time, against six-byte frames, with every third write refused.
        let link = FakeLink::new(5, 3);
        tx.set_inline_write(link.clone());

        let writer_link = link.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let writer = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime");
            runtime.block_on(async move {
                while let Some(mut wire) = rx.recv_wire_packed().await {
                    wire.begin_write();
                    let mut at = 0;
                    while at < wire.len() {
                        match writer_link.try_write(&wire[at..]) {
                            Ok(n) if n > 0 => at += n,
                            _ => tokio::task::yield_now().await,
                        }
                    }
                    rx.recycle_wire(wire);
                }
            });
            let _ = done_tx.send(());
        });

        let hits = Arc::new(AtomicUsize::new(0));
        let senders: Vec<_> = (0..SENDERS)
            .map(|sender| {
                let tx = tx.clone();
                let hits = hits.clone();
                std::thread::spawn(move || {
                    for seq in 0..EACH {
                        let s = seq.to_le_bytes();
                        let frame = vec![sender, s[0], s[1], s[2], s[3], sender ^ s[0] ^ s[3]];
                        tx.send(Priority::DEFAULT, frame).expect("send");
                        if seq % 2 == 0 {
                            // As a sender of a lone message finds the queue: nothing staged
                            // since the last flush. Asked directly, so that the race does not
                            // depend on the flush-wanted flag the writer clears.
                            let staged = tx.shared.staged.fetch_add(1, Ordering::Relaxed) + 1;
                            tx.shared
                                .staged_at_flush
                                .store(staged - 1, Ordering::Relaxed);
                            tx.shared
                                .last_flush_ns
                                .store(NEVER_FLUSHED, Ordering::Relaxed);
                            if tx.flush_inline(staged) {
                                hits.fetch_add(1, Ordering::Relaxed);
                            } else {
                                tx.shared.ready.notify_one();
                            }
                        } else {
                            tx.wake_for_flush();
                        }
                    }
                })
            })
            .collect();
        for sender in senders {
            sender.join().expect("a sender thread");
        }
        drop(tx);
        done_rx
            .recv_timeout(Duration::from_secs(60))
            .expect("the writer never finished: a wake-up was lost");
        writer.join().expect("the writer thread");

        let bytes = link.bytes();
        assert_eq!(
            bytes.len(),
            SENDERS as usize * EACH as usize * FRAME,
            "every frame arrived once"
        );
        let mut next = [0u32; SENDERS as usize];
        let (frames, cut) = bytes.as_chunks::<FRAME>();
        assert!(cut.is_empty(), "a frame cut short: {cut:?}");
        for frame in frames {
            let sender = frame[0] as usize;
            assert!(
                sender < SENDERS as usize,
                "a frame cut by another's: {frame:?}"
            );
            assert_eq!(
                frame[5],
                frame[0] ^ frame[1] ^ frame[4],
                "a frame cut by another's: {frame:?}"
            );
            let seq = u32::from_le_bytes([frame[1], frame[2], frame[3], frame[4]]);
            assert_eq!(seq, next[sender], "sender {sender}'s frames out of order");
            next[sender] += 1;
        }
        assert!(next.iter().all(|n| *n == EACH));
        hits.load(Ordering::Relaxed)
    }

    /// A buffer of exactly `capacity` bytes, its address recorded by the caller.
    fn buffer_of(capacity: usize) -> Vec<u8> {
        let mut b = Vec::with_capacity(capacity);
        b.extend_from_slice(b"stale frame bytes");
        b
    }

    /// ARCHITECTURE section 9.1 — a buffer the writer is done with is the next
    /// one lent, emptied, so a link in steady state builds its frames in memory it
    /// already has.
    #[test]
    fn a_recycled_buffer_is_lent_again_emptied() {
        let (tx, rx) = outbound_channel();
        let mut b = tx.take_buffer(Priority::DEFAULT, 100);
        b.extend_from_slice(b"the previous frame");
        let at = b.as_ptr();
        rx.recycle(Priority::DEFAULT, b);
        let again = tx.take_buffer(Priority::DEFAULT, 100);
        assert_eq!(again.as_ptr(), at, "the buffer comes back, not a new one");
        assert!(
            again.is_empty(),
            "and the old bytes are not the next frame's"
        );
        assert!(again.capacity() >= 100);
    }

    /// The pool is bounded in count, so a burst cannot make a link hoard buffers.
    #[test]
    fn the_spare_pool_keeps_no_more_than_its_bound() {
        let (tx, rx) = outbound_channel();
        // Measured on the pool itself: comparing addresses would be fooled by the
        // allocator handing a freed buffer's address to the next allocation.
        let held: Vec<Vec<u8>> = (0..SPARE_MAX + 3)
            .map(|_| tx.take_buffer(Priority::DEFAULT, 64))
            .collect();
        assert_eq!(tx.spare_count(), 0, "CONTROL: nothing kept yet");
        for (i, b) in held.into_iter().enumerate() {
            rx.recycle(Priority::DEFAULT, b);
            assert_eq!(
                tx.spare_count(),
                (i + 1).min(SPARE_MAX),
                "after {} given",
                i + 1
            );
        }
    }

    /// A buffer past the size bound is freed, not kept: a rare large frame must not
    /// pin its memory for the life of the link.
    #[test]
    fn a_buffer_past_the_size_bound_is_not_kept() {
        let (tx, rx) = outbound_channel();
        rx.recycle(Priority::DEFAULT, buffer_of(SPARE_CAPACITY_MAX + 1));
        assert_eq!(tx.spare_count(), 0);
        rx.recycle(Priority::DEFAULT, buffer_of(SPARE_CAPACITY_MAX));
        assert_eq!(tx.spare_count(), 1, "CONTROL: one at the bound is kept");
    }

    /// A link that asks for a batch-sized buffer gets that buffer back: the session builds
    /// every frame in one of a batch's size, so freeing it on the way back (it is past the
    /// default bound) made each frame a fresh allocation of a batch.
    #[test]
    fn a_buffer_of_the_size_the_link_asked_for_is_kept_and_lent_again() {
        let batch = 49_154;
        let (tx, rx) = outbound_channel();
        // CONTROL: before the link has asked for that size, a buffer of it is freed.
        rx.recycle(Priority::DEFAULT, buffer_of(batch));
        assert_eq!(tx.spare_count(), 0, "CONTROL: past the default bound");
        let first = tx.take_buffer(Priority::DEFAULT, batch);
        let at = first.as_ptr();
        rx.recycle(Priority::DEFAULT, first);
        assert_eq!(tx.spare_count(), 1, "the buffer the link asked for is kept");
        let again = tx.take_buffer(Priority::DEFAULT, batch);
        assert_eq!(again.as_ptr(), at, "and it is the one lent again");
        assert!(again.is_empty());
    }

    /// What a link asks for raises the bound only to the largest frame there is.
    #[test]
    fn a_request_past_the_largest_frame_does_not_raise_the_bound_past_it() {
        let (tx, rx) = outbound_channel();
        let huge = tx.take_buffer(Priority::DEFAULT, SPARE_CAPACITY_CEIL * 4);
        rx.recycle(Priority::DEFAULT, huge);
        assert_eq!(tx.spare_count(), 0, "a buffer past the ceiling is freed");
        rx.recycle(Priority::DEFAULT, buffer_of(SPARE_CAPACITY_CEIL));
        assert_eq!(tx.spare_count(), 1, "CONTROL: one at the ceiling is kept");
    }

    /// The smallest buffer that fits is the one lent, so a small frame does not
    /// take the large buffer a large frame needs.
    #[test]
    fn the_smallest_buffer_that_fits_is_lent() {
        let (tx, rx) = outbound_channel();
        let (small, large) = (buffer_of(1000), buffer_of(4000));
        let (small_at, large_at) = (small.as_ptr(), large.as_ptr());
        rx.recycle(Priority::DEFAULT, large);
        rx.recycle(Priority::DEFAULT, small);
        // Each taken buffer is HELD, so the next take cannot be handed the same
        // address back by the allocator and pass for a recycled one.
        let first = tx.take_buffer(Priority::DEFAULT, 500);
        assert_eq!(first.as_ptr(), small_at, "the smaller one that fits");
        let second = tx.take_buffer(Priority::DEFAULT, 500);
        assert_eq!(second.as_ptr(), large_at, "the other, next");
        let third = tx.take_buffer(Priority::DEFAULT, 500);
        assert!(third.capacity() >= 500, "and a fresh one when none is kept");
        assert!(third.as_ptr() != small_at && third.as_ptr() != large_at);
    }

    /// R2952 (open-debt item 835) — the block-first slot: one per priority;
    /// a second ask at the same priority waits its full `wait_us` and is
    /// refused, another priority is free, and a release wakes a waiter.
    #[test]
    fn the_block_first_slot_is_one_per_priority_and_a_release_wakes_a_waiter() {
        let (tx, _rx) = outbound_channel();
        assert!(tx.block_first_acquire(Priority::Data, 0));
        let started = Instant::now();
        assert!(
            !tx.block_first_acquire(Priority::Data, 20_000),
            "the slot is taken, so the ask runs out"
        );
        assert!(
            started.elapsed() >= Duration::from_millis(20),
            "and it waited"
        );
        assert!(
            tx.block_first_acquire(Priority::RealTime, 0),
            "another priority has its own slot"
        );

        let waiter = tx.clone();
        let handle =
            std::thread::spawn(move || waiter.block_first_acquire(Priority::Data, 2_000_000));
        std::thread::sleep(Duration::from_millis(20));
        tx.block_first_release(Priority::Data);
        assert!(
            handle.join().expect("waiter"),
            "the release woke it and it took the slot"
        );
    }

    /// R3052 -- THE ORDER A HANDSHAKE MESSAGE'S LANE IS CHOSEN FOR. The `Control`
    /// lane leaves before any other lane however late its frame was queued, and a
    /// lane is FIFO. So an OpenAck queued on `Control` leaves before a Declare
    /// queued on `Control` after it, and before everything else; the same OpenAck on
    /// `Data` leaves AFTER a Declare queued on `Control` behind it, which is the
    /// overtaking a C subscriber replaying its declarations lost one connection in
    /// twenty to. The second half is the control: it shows the lanes DO reorder, so
    /// the first half is the lane choice doing its work and not a queue that never
    /// reorders anything.
    #[test]
    fn the_control_lane_leaves_first_and_a_lane_is_fifo() {
        let drain = |lane_of_the_ack: Priority| {
            let (tx, mut rx) = outbound_channel();
            tx.send(lane_of_the_ack, b"OpenAck".to_vec())
                .expect("queue the OpenAck");
            tx.send(Priority::Control, b"Declare".to_vec())
                .expect("queue the Declare");
            let mut order = Vec::new();
            while let Some(frame) = rx.try_recv() {
                order.push(String::from_utf8(frame).expect("ascii"));
            }
            order
        };
        assert_eq!(
            drain(Priority::Control),
            ["OpenAck", "Declare"],
            "one lane is FIFO, and the OpenAck was queued first"
        );
        assert_eq!(
            drain(Priority::Data),
            ["Declare", "OpenAck"],
            "a lower lane leaves after a Control frame queued behind it"
        );
    }

    /// The seal ends the writer even though a sender clone is still ALIVE.
    ///
    /// This is the accept-path shape in miniature: the routing registry holds a
    /// `TokioSession`, hence a clone of the outbound sender, past the drain. Under
    /// the pre-R311y519 close signal (sender liveness) the drain could only ever
    /// end on its wall clock; here it ends because the queue was sealed, and the
    /// surviving sender is held to the end of the test to prove it.
    #[tokio::test]
    async fn a_seal_ends_the_writer_while_a_sender_clone_survives() {
        let (tx, rx) = outbound_channel();
        let seen = Arc::new(AtomicUsize::new(0));
        let seen_task = seen.clone();
        let handle = WriterHandle::spawn(rx, move |mut queue| async move {
            while let Some(frame) = queue.next().await {
                seen_task.fetch_add(frame.len(), Ordering::SeqCst);
            }
        });

        tx.send(Priority::DEFAULT, vec![0u8; 3]).expect("enqueue");
        tx.send(Priority::DEFAULT, vec![0u8; 4]).expect("enqueue");

        // The clone that the drain cannot make go away.
        let survivor = tx.clone();
        handle.drain().await;

        assert_eq!(
            seen.load(Ordering::SeqCst),
            7,
            "the sealed writer must hand over every frame that was already queued"
        );
        assert!(
            survivor.send(Priority::DEFAULT, vec![0u8; 5]).is_err(),
            "the seal must CLOSE the channel, so a surviving sender cannot enqueue \
             behind the drain"
        );
        drop(tx);
    }

    /// R2367 — DROPPING the handle ends the writer while a sender clone
    /// survives, exactly as [`WriterHandle::drain`] does.
    ///
    /// The sibling above proves the EXPLICIT seal; this proves the implicit one,
    /// and the surviving sender is what makes them the same claim. Without it
    /// the writer would wait on sender liveness, and since R2366 put every
    /// writer on the process-wide TX subsystem that wait no longer has a
    /// runtime-shaped floor under it — the task would hold the link's write half
    /// for the life of the PROCESS, so the socket never closes and the peer
    /// never learns the session is gone.
    ///
    /// The assertion is the task's own exit, observed through the join handle:
    /// `into_join` releases the seal (which is the drop under test) and hands
    /// back the tail to await.
    ///
    /// That await is BOUNDED, and the bound is the reason this reads as a test
    /// rather than as a hang. Measured with the pre-R2367 detach restored, the
    /// unbounded form did not fail — it stopped, because "the writer never ends"
    /// has no timeout of its own, and a control probe whose red is a job-level
    /// timeout costs the run its budget instead of naming the defect. The bound
    /// is orders of magnitude over a drain of two queued frames, so it can only
    /// expire on the property this test is about.
    #[tokio::test]
    async fn dropping_the_handle_ends_the_writer_while_a_sender_clone_survives() {
        let (tx, rx) = outbound_channel();
        let seen = Arc::new(AtomicUsize::new(0));
        let seen_task = seen.clone();
        let handle = WriterHandle::spawn(rx, move |mut queue| async move {
            while let Some(frame) = queue.next().await {
                seen_task.fetch_add(frame.len(), Ordering::SeqCst);
            }
        });

        tx.send(Priority::DEFAULT, vec![0u8; 3]).expect("enqueue");
        tx.send(Priority::DEFAULT, vec![0u8; 4]).expect("enqueue");

        // Held to the END of the test: it is the whole point that the writer
        // ends anyway. A `drop(tx)` before the await would prove nothing.
        let survivor = tx.clone();

        // The drop under test, and then the tail.
        let join = handle.into_join();
        timeout(Duration::from_millis(WRITER_STALL_MS), join)
            .await
            .expect(
                "a dropped handle must END the writer; without the seal it waits on the \
                 surviving sender forever, holding the link's write half open for the \
                 life of the process",
            )
            .expect("the writer task itself must not panic");

        assert_eq!(
            seen.load(Ordering::SeqCst),
            7,
            "a dropped handle must SEAL — finish the queue — not discard it"
        );
        assert!(
            survivor.send(Priority::DEFAULT, vec![0u8; 5]).is_err(),
            "the dropped handle must close the channel, so a surviving sender \
             cannot enqueue behind a writer that has already exited"
        );
        drop(tx);
    }

    /// A write that is already blocked when the seal lands is bounded, not left
    /// to hang — the wedged-peer case the wall-clock budget used to cover.
    ///
    /// The bound is exercised through a pending-forever future, so the test
    /// measures the arming of the bound rather than a real socket.
    ///
    /// [`WriterHandle::spawn_on`] with THIS runtime's handle, not
    /// [`WriterHandle::spawn`]: the paused clock belongs to the test's runtime,
    /// and a writer on the TX subsystem would spend the bound in two real
    /// seconds of wall clock while `start_paused` reported instants.
    #[tokio::test(start_paused = true)]
    async fn a_write_in_flight_when_the_seal_lands_is_bounded() {
        let (tx, rx) = outbound_channel();
        let bailed = Arc::new(AtomicUsize::new(0));
        let bailed_task = bailed.clone();
        let handle = WriterHandle::spawn_on(
            tokio::runtime::Handle::current(),
            rx,
            move |mut queue| async move {
                while let Some(_frame) = queue.next().await {
                    if queue.guarded(std::future::pending::<()>()).await.is_none() {
                        bailed_task.fetch_add(1, Ordering::SeqCst);
                        return;
                    }
                }
            },
        );

        tx.send(Priority::DEFAULT, vec![0u8; 1]).expect("enqueue");
        // Let the writer reach the wedged write before teardown lands.
        tokio::task::yield_now().await;
        handle.drain().await;

        assert_eq!(
            bailed.load(Ordering::SeqCst),
            1,
            "a write still in flight at seal time must inherit the {WRITER_STALL_MS} ms \
             bound; without it the drain's unbounded await never returns"
        );
    }

    /// [`WriterHandle::into_join`] under its DOCUMENTED precondition — every
    /// sender released — hands over what was already queued and joins.
    ///
    /// R2367 rewrote this test twice over. It used to assert that releasing the
    /// handle "leaves sender liveness as the close signal", which is the
    /// contract that same round removed; the outcome it checks is unchanged
    /// because with no sender left the two signals agree, but the claim in the
    /// name was no longer one this file makes.
    ///
    /// The enqueue also had to move ABOVE the release. It sat below, which was
    /// safe only while `spawn` used the ambient current-thread test runtime and
    /// the writer therefore could not run until the test awaited. R2366 put the
    /// writer on the multi-threaded TX subsystem, so it can now reach the seal's
    /// `rx.close()` before the test's next line — and the send would then fail
    /// its `expect`. That race was latent from R2366 and armed by this round's
    /// seal-on-drop; ordering the two removes it rather than widening a window.
    #[tokio::test]
    async fn a_released_handle_hands_over_what_was_already_queued() {
        let (tx, rx) = outbound_channel();
        let seen = Arc::new(AtomicUsize::new(0));
        let seen_task = seen.clone();
        let handle = WriterHandle::spawn(rx, move |mut queue| async move {
            while let Some(frame) = queue.next().await {
                seen_task.fetch_add(frame.len(), Ordering::SeqCst);
            }
        });

        tx.send(Priority::DEFAULT, vec![0u8; 2]).expect("enqueue");
        drop(tx);
        let join = handle.into_join();
        join.await
            .expect("the writer joins once the handle is released");

        assert_eq!(seen.load(Ordering::SeqCst), 2);
    }

    /// R2919 — frames already queued leave in strict ascending priority, not
    /// in arrival order: a RealTime frame enqueued behind a Background backlog
    /// overtakes it, and Control overtakes both (zenoh's consumer pulls the
    /// lowest non-empty priority queue first).
    #[tokio::test]
    async fn queued_frames_leave_highest_priority_first() {
        let (tx, mut rx) = outbound_channel();
        tx.send(Priority::Background, b"bg-1".to_vec())
            .expect("enqueue");
        tx.send(Priority::Background, b"bg-2".to_vec())
            .expect("enqueue");
        tx.send(Priority::Data, b"data".to_vec()).expect("enqueue");
        tx.send(Priority::RealTime, b"rt".to_vec())
            .expect("enqueue");
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        drop(tx);

        let mut order = Vec::new();
        while let Some(frame) = rx.recv().await {
            order.push(String::from_utf8(frame).expect("ascii"));
        }
        assert_eq!(order, ["ctl", "rt", "data", "bg-1", "bg-2"]);
    }

    /// A control frame behind a fence leaves after every frame that was queued before the fence,
    /// and every frame queued after the fence leaves after the control frame, however high its
    /// priority: the undeclaration of an alias does not reach the peer ahead of the puts sent on
    /// it before, and the puts on an alias sent after its declaration do not reach the peer ahead
    /// of the declaration.
    #[tokio::test]
    async fn a_fenced_control_frame_leaves_after_the_frames_queued_before_the_fence() {
        let (tx, mut rx) = outbound_channel();
        tx.send(Priority::Background, b"bg-1".to_vec())
            .expect("enqueue");
        tx.send(Priority::Data, b"data".to_vec()).expect("enqueue");
        tx.fence();
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        tx.send(Priority::RealTime, b"rt".to_vec())
            .expect("enqueue");
        drop(tx);

        let mut order = Vec::new();
        while let Some(frame) = rx.recv().await {
            order.push(String::from_utf8(frame).expect("ascii"));
        }
        assert_eq!(order, ["data", "bg-1", "ctl", "rt"]);
    }

    /// Control frames and data fenced in turn leave in the order they were queued: the fence a
    /// later control frame raises does not hold back an earlier one, whose declaration the data
    /// between the two is sent on. In each way a writer takes frames.
    #[tokio::test]
    async fn control_frames_and_data_fenced_in_turn_leave_in_the_order_queued() {
        for mode in ["one", "packed", "by lane"] {
            let (tx, rx) = outbound_channel();
            let mut rx = if mode == "by lane" {
                rx.with_stream_lanes()
            } else {
                rx
            };
            tx.reshape(session_shape(true));
            let mut queued = Vec::new();
            for (priority, frame) in [
                (Priority::Control, "declare-1"),
                (Priority::Data, "put-1"),
                (Priority::Control, "declare-2"),
                (Priority::RealTime, "put-2"),
                (Priority::Control, "undeclare-1"),
            ] {
                if priority == Priority::Control {
                    tx.fence();
                }
                tx.send(priority, frame.as_bytes().to_vec())
                    .expect("enqueue");
                queued.push(frame);
            }
            drop(tx);

            let mut left = Vec::new();
            while let Some(wire) = match mode {
                "one" => rx.recv_wire().await,
                "packed" => rx.recv_wire_packed().await,
                _ => rx.recv_wire_by_lane().await.map(|(_, wire)| wire),
            } {
                left.push(String::from_utf8(wire.into_vec()).expect("ascii"));
            }
            assert_eq!(left, queued, "{mode}");
        }
    }

    /// The same order on a pooled queue, whose slots are numbered as heap frames are.
    #[cfg(feature = "runtime-zero-copy")]
    #[test]
    fn slots_of_control_frames_and_data_fenced_in_turn_leave_in_the_order_queued() {
        let (tx, mut rx) = outbound_channel_pooled();
        for (priority, frame) in [
            (Priority::Control, b"declare-1"),
            (Priority::Data, b"put-on-1."),
            (Priority::Control, b"declare-2"),
        ] {
            if priority == Priority::Control {
                tx.fence();
            }
            tx.send_framed(priority, b"", frame).expect("a slot");
        }

        assert_eq!(rx.try_recv(), Some(b"declare-1".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"put-on-1.".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"declare-2".to_vec()));
        assert_eq!(rx.try_recv(), None);
    }

    /// A fence waits for what was queued before it and for nothing queued later: once those
    /// frames have left, a control frame passes data that arrived after the fence, as it always
    /// did.
    #[tokio::test]
    async fn a_passed_fence_holds_nothing() {
        let (tx, mut rx) = outbound_channel();
        tx.send(Priority::Data, b"before".to_vec())
            .expect("enqueue");
        tx.fence();
        assert_eq!(rx.try_recv(), Some(b"before".to_vec()));
        tx.send(Priority::Background, b"after".to_vec())
            .expect("enqueue");
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        assert_eq!(rx.try_recv(), Some(b"ctl".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"after".to_vec()));
    }

    /// A fence with nothing queued before it holds nothing either.
    #[tokio::test]
    async fn a_fence_over_empty_lanes_holds_nothing() {
        let (tx, mut rx) = outbound_channel();
        tx.fence();
        tx.send(Priority::Data, b"data".to_vec()).expect("enqueue");
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        assert_eq!(rx.try_recv(), Some(b"ctl".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"data".to_vec()));
    }

    /// The keepalive passes the lanes, the fence or not: a lease is not spent waiting for data.
    #[tokio::test]
    async fn a_keepalive_passes_the_fence() {
        let (tx, mut rx) = outbound_channel();
        tx.send(Priority::Data, b"data".to_vec()).expect("enqueue");
        tx.fence();
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        tx.send_urgent(b"ka".to_vec()).expect("enqueue");
        assert_eq!(rx.try_recv(), Some(b"ka".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"data".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"ctl".to_vec()));
    }

    /// The slots of a pooled queue are numbered as a heap frame is: a datagram queued before the
    /// fence leaves before the control datagram queued behind it.
    #[cfg(feature = "runtime-zero-copy")]
    #[test]
    fn a_fenced_control_datagram_leaves_after_the_slots_queued_before_the_fence() {
        let (tx, mut rx) = outbound_channel_datagram();
        let put = |priority: Priority, bytes: &'static [u8]| {
            tx.send_encoded(priority, bytes.len(), |dst| {
                dst[..bytes.len()].copy_from_slice(bytes);
                Some(bytes.len())
            })
            .expect("a slot");
        };
        put(Priority::Background, b"bg");
        put(Priority::Data, b"data");
        tx.fence();
        put(Priority::Control, b"ctl");
        put(Priority::RealTime, b"rt");

        let mut order = Vec::new();
        while let Some(frame) = rx.try_recv() {
            order.push(String::from_utf8(frame).expect("ascii"));
        }
        assert_eq!(order, ["data", "bg", "ctl", "rt"]);
    }

    /// A session with no QoS has one lane, which is a FIFO: the fence changes nothing there.
    #[tokio::test]
    async fn a_fence_on_one_lane_keeps_arrival_order() {
        let (tx, mut rx) = outbound_channel();
        rx.shared.state.lock().expect("lanes").single_lane = true;
        tx.send(Priority::Data, b"data".to_vec()).expect("enqueue");
        tx.fence();
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        assert_eq!(rx.try_recv(), Some(b"data".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"ctl".to_vec()));
    }

    /// The byte-stream writer packs what it takes into one buffer and holds the control lane
    /// the same way: the frames queued before the fence leave in one buffer, the control frame
    /// in the next.
    #[tokio::test]
    async fn a_stream_writer_packs_around_a_fenced_control_frame() {
        let (tx, mut rx) = outbound_channel();
        tx.send(Priority::Background, b"bg-1".to_vec())
            .expect("enqueue");
        tx.send(Priority::Data, b"data".to_vec()).expect("enqueue");
        tx.fence();
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        drop(tx);

        assert_eq!(
            rx.recv_wire_packed().await.expect("a buffer").into_vec(),
            b"databg-1"
        );
        assert_eq!(
            rx.recv_wire_packed().await.expect("a buffer").into_vec(),
            b"ctl"
        );
        assert!(rx.recv_wire_packed().await.is_none());
    }

    /// The byte-stream writer packs no frame queued after the fence into the buffer that carries
    /// the frames queued before it, on their lane or on a lane above it: those wait for the
    /// control frame and leave behind it, in the next buffer. Packed with the frames before the
    /// fence, the puts on an alias would reach the peer ahead of the alias's declaration.
    #[tokio::test]
    async fn a_stream_writer_packs_nothing_queued_after_the_fence_ahead_of_its_control_frame() {
        let (tx, mut rx) = outbound_channel();
        tx.send(Priority::Data, b"before".to_vec())
            .expect("enqueue");
        tx.fence();
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        tx.send(Priority::RealTime, b"rt".to_vec())
            .expect("enqueue");
        tx.send(Priority::Data, b"after".to_vec()).expect("enqueue");
        drop(tx);

        assert_eq!(
            rx.recv_wire_packed().await.expect("a buffer").into_vec(),
            b"before",
            "only what was queued before the fence"
        );
        assert_eq!(
            rx.recv_wire_packed().await.expect("a buffer").into_vec(),
            b"ctlrtafter",
            "the control frame, then what was queued after it by priority"
        );
        assert!(rx.recv_wire_packed().await.is_none());
    }

    /// R3366 — a byte-stream writer takes everything that is queued as ONE buffer,
    /// and that buffer is the frames in exactly the order they would have left one
    /// by one (the test above), so the wire it makes is the same wire.
    #[tokio::test]
    async fn a_stream_writer_takes_what_is_queued_as_one_buffer_in_the_one_by_one_order() {
        let (tx, mut rx) = outbound_channel();
        tx.send(Priority::Background, b"bg-1".to_vec())
            .expect("enqueue");
        tx.send(Priority::Background, b"bg-2".to_vec())
            .expect("enqueue");
        tx.send(Priority::Data, b"data".to_vec()).expect("enqueue");
        tx.send(Priority::RealTime, b"rt".to_vec())
            .expect("enqueue");
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        drop(tx);

        let wire = rx.recv_wire_packed().await.expect("a buffer").into_vec();
        assert_eq!(wire, b"ctlrtdatabg-1bg-2");
        assert!(
            rx.recv_wire_packed().await.is_none(),
            "all of it left in the one take"
        );
    }

    /// R3366 — a frame that is alone is handed over as it is: no copy, and so no
    /// cost for the link that is never busy. Packing only ever starts at the second
    /// frame.
    #[tokio::test]
    async fn a_lone_queued_frame_is_taken_whole_and_uncopied() {
        let (tx, mut rx) = outbound_channel();
        let frame = b"only".to_vec();
        let at = frame.as_ptr();
        tx.send(Priority::Data, frame).expect("enqueue");

        let wire = rx.recv_wire_packed().await.expect("a frame").into_vec();
        assert_eq!(wire, b"only");
        assert_eq!(wire.as_ptr(), at, "the buffer itself, not a copy of it");
    }

    /// R3366 — the take stops at the write bound and splits no frame: what does not
    /// fit stays queued, whole, for the next take; and a frame larger than the
    /// bound is still taken (alone), because a frame is the unit and a bound
    /// cannot make it smaller.
    #[tokio::test]
    async fn the_packed_take_stops_at_the_write_bound_and_splits_no_frame() {
        let part = WRITE_PACK_BYTES / 2 - 1;
        let (tx, mut rx) = outbound_channel_with_capacity([8; Priority::NUM], WRITE_PACK_BYTES);
        for fill in *b"abc" {
            tx.send(Priority::Data, vec![fill; part]).expect("enqueue");
        }
        let first = rx.recv_wire_packed().await.expect("a buffer").into_vec();
        assert_eq!(
            first.len(),
            2 * part,
            "two of the three, the third would pass the bound"
        );
        assert!(
            first[..part].iter().all(|b| *b == b'a') && first[part..].iter().all(|b| *b == b'b'),
            "in the order they were queued"
        );
        let second = rx.recv_wire_packed().await.expect("a buffer").into_vec();
        assert_eq!(
            second,
            vec![b'c'; part],
            "the frame that did not fit, whole"
        );

        let past = vec![7u8; WRITE_PACK_BYTES + 25];
        tx.send(Priority::Data, past.clone()).expect("enqueue");
        tx.send(Priority::Data, b"after".to_vec()).expect("enqueue");
        let big = rx.recv_wire_packed().await.expect("a frame").into_vec();
        assert_eq!(big, past, "past the bound, taken alone");
        let after = rx.recv_wire_packed().await.expect("a frame").into_vec();
        assert_eq!(after, b"after");
    }

    /// The batch of a link bounds one FRAME, not one write: frames that are each inside it leave
    /// together. Three frames of 1,037 bytes on a link whose batch is 2,048 (a zenoh-pico peer's)
    /// are one write of 3,111, where bounding the write by the batch wrote each by itself, two of
    /// them being 26 bytes over.
    #[tokio::test]
    async fn a_stream_writer_packs_past_the_batch_size_of_its_link() {
        let (tx, mut rx) = outbound_channel_with_capacity([4; Priority::NUM], 2_048);
        let frame = vec![9u8; 1_037];
        for _ in 0..3 {
            tx.send(Priority::Data, frame.clone()).expect("enqueue");
        }

        let wire = rx.recv_wire_packed().await.expect("a buffer").into_vec();

        assert_eq!(wire.len(), 3 * 1_037, "all three in one write");
    }

    /// A frame that is small against the batch is bounded by the batch, as it always was: its
    /// writes already carry a score of frames, and a wider write would hold more of the lane
    /// while it is written. Thirty frames of 100 bytes on a link whose batch is 2,048 leave as a
    /// write of twenty (2,000), the twenty-first being 52 bytes over.
    #[tokio::test]
    async fn a_small_frame_is_still_bounded_by_the_batch_of_its_link() {
        let (tx, mut rx) = outbound_channel_with_capacity([8; Priority::NUM], 2_048);
        for _ in 0..30 {
            tx.send(Priority::Data, vec![5u8; 100]).expect("enqueue");
        }

        let first = rx.recv_wire_packed().await.expect("a buffer").into_vec();
        let second = rx.recv_wire_packed().await.expect("a buffer").into_vec();

        assert_eq!(first.len(), 2_000, "twenty frames, the batch not passed");
        assert_eq!(second.len(), 1_000, "the ten that were left, whole");
    }

    /// R3366 — every frame of a packed take stays in its lane's occupancy until the
    /// writer asks for the next item, as one frame being written always has: the
    /// bound a sender waits on is not lowered by the take, only by the write that
    /// the next ask says is over. Two lanes are packed here, so the release has to
    /// reach both.
    #[test]
    fn a_packed_take_holds_each_lanes_bytes_until_the_next_ask() {
        let (tx, mut rx) = outbound_channel_with_capacity([2; Priority::NUM], 6);
        tx.send(Priority::Control, b"abc".to_vec())
            .expect("enqueue");
        tx.send(Priority::RealTime, b"def".to_vec())
            .expect("enqueue");
        let occupied = |rx: &OutboundRx| {
            let st = rx.shared.state.lock().expect("lanes");
            (
                st.occupied[Priority::Control.wire_byte() as usize],
                st.occupied[Priority::RealTime.wire_byte() as usize],
            )
        };
        assert_eq!(occupied(&rx), (3, 3), "queued");

        let wire = rx.try_recv_wire_packed().expect("a buffer").into_vec();
        assert_eq!(wire, b"abcdef", "both lanes in one buffer");
        assert_eq!(occupied(&rx), (3, 3), "still held while it is written");

        assert!(rx.try_recv_wire_packed().is_none(), "nothing more queued");
        assert_eq!(occupied(&rx), (0, 0), "released by the next ask, in both");
    }

    /// R2921 — a lane is bounded, the bound is its own, and a frame keeps its
    /// place in the bound until the writer asks for the next one (zenoh returns
    /// a batch to the pool only after writing it).
    /// A blocking message's request, waiting up to `wait`.
    fn block(wait: Duration) -> RoomWait {
        RoomWait::Block {
            wait_us: wait.as_micros() as u64,
        }
    }

    /// A droppable message's request, waiting up to `wait`.
    fn droppable(wait: Duration) -> RoomWait {
        RoomWait::Drop {
            wait_us: wait.as_micros() as u64,
        }
    }

    #[test]
    fn a_full_lane_has_room_again_only_once_its_frame_is_written() {
        let (tx, mut rx) = outbound_channel_with_capacity([1; Priority::NUM], 10);
        assert_eq!(
            tx.wait_for_room(Priority::Data, block(Duration::ZERO)),
            Room::Free
        );
        tx.send(Priority::Data, vec![0u8; 10]).expect("enqueue");
        assert_eq!(
            tx.wait_for_room(Priority::Data, block(Duration::ZERO)),
            Room::Congested,
            "the lane holds its whole bound"
        );
        assert_eq!(
            tx.wait_for_room(Priority::RealTime, block(Duration::ZERO)),
            Room::Free,
            "another lane's bound is its own"
        );
        assert!(rx.try_recv().is_some(), "the writer takes the frame");
        assert_eq!(
            tx.wait_for_room(Priority::Data, block(Duration::ZERO)),
            Room::Congested,
            "a frame being written still counts"
        );
        assert!(rx.try_recv().is_none(), "the writer asks for the next");
        assert_eq!(
            tx.wait_for_room(Priority::Data, block(Duration::ZERO)),
            Room::Free
        );
    }

    /// A sender that holds its messages for a full lane, in place of waiting on a thread, is told
    /// when room is made: the watcher is called when the writer takes a frame and again when it
    /// asks for the next (which is when the lane is free), not before and not after it was
    /// cleared. A queue nobody watches calls nothing.
    #[test]
    fn a_watcher_is_called_when_room_is_made_and_only_while_it_is_set() {
        let (tx, mut rx) = outbound_channel_with_capacity([1; Priority::NUM], 4);
        let called = Arc::new(AtomicUsize::new(0));
        let waker: Arc<dyn Fn() + Send + Sync> = {
            let called = Arc::clone(&called);
            Arc::new(move || {
                called.fetch_add(1, Ordering::SeqCst);
            })
        };
        tx.send(Priority::Data, vec![1u8; 4]).expect("enqueue");
        tx.send(Priority::Data, vec![2u8; 4]).expect("enqueue");

        // Not set yet: the writer taking a frame calls nobody.
        assert!(rx.try_recv().is_some());
        assert_eq!(called.load(Ordering::SeqCst), 0, "nothing was watching");

        tx.watch_room(Some(Arc::clone(&waker)));
        assert!(
            rx.try_recv().is_some(),
            "the writer asks for the next frame"
        );
        assert!(
            called.load(Ordering::SeqCst) >= 1,
            "the lane's first frame was written, which is room, and the watcher was told"
        );

        let before = called.load(Ordering::SeqCst);
        tx.watch_room(None);
        tx.send(Priority::Data, vec![3u8; 4]).expect("enqueue");
        assert!(rx.try_recv().is_some());
        assert!(rx.try_recv().is_none());
        assert_eq!(
            called.load(Ordering::SeqCst),
            before,
            "a cleared watcher is not called"
        );
    }

    /// A waker that counts how many times it was woken, for a test that polls by hand.
    struct CountingWake(AtomicUsize);

    impl std::task::Wake for CountingWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn counting_waker() -> (Arc<CountingWake>, std::task::Waker) {
        let counter = Arc::new(CountingWake(AtomicUsize::new(0)));
        let waker = std::task::Waker::from(Arc::clone(&counter));
        (counter, waker)
    }

    fn polled(
        tx: &OutboundTx,
        waker: &std::task::Waker,
    ) -> std::task::Poll<Result<Permit, ReserveError>> {
        let mut cx = std::task::Context::from_waker(waker);
        tx.poll_reserve(&mut cx, Priority::Data)
    }

    /// A lane of two batches of four bytes: two permits fit and a third does not. The promise
    /// counts against room as a frame does, and the other way: a wait that asks the old way
    /// finds a lane full of promises full, so that the two kinds of sender are never given the
    /// same room.
    #[test]
    fn a_permit_takes_room_that_a_waiting_sender_would_have_been_given() {
        let (tx, _rx) = outbound_channel_with_capacity([2; Priority::NUM], 4);
        let first = tx.try_reserve(Priority::Data).expect("the first fits");
        let second = tx.try_reserve(Priority::Data).expect("the second fits");
        assert_eq!(
            tx.try_reserve(Priority::Data).err(),
            Some(ReserveError::Full),
            "two batches are promised"
        );
        assert_eq!(
            tx.wait_for_room(Priority::Data, block(Duration::ZERO)),
            Room::Congested,
            "and a sender that asks for room the other way is told so"
        );
        assert!(
            tx.try_reserve(Priority::RealTime).is_ok(),
            "another lane's room is its own"
        );
        drop(second);
        assert_eq!(
            tx.wait_for_room(Priority::Data, block(Duration::ZERO)),
            Room::Free,
            "a permit that is dropped unused gives its room back"
        );
        drop(first);
    }

    /// The reservation a session makes through the seam is the queue's own: a lane of two batches
    /// gives two permits and then none, the question marks no lane congested (it is a probe, not
    /// a wait that ran out), a permit that drops gives its room back, and another lane's room is
    /// its own. A second sender cannot take room that is promised, which is what makes the
    /// promise worth asking for.
    #[test]
    fn a_room_permit_promises_the_lane_until_it_drops_and_a_full_lane_gives_none() {
        let (tx, _rx) = outbound_channel_with_capacity([2; Priority::NUM], 4);
        let first = tx
            .try_reserve_room(Priority::Data)
            .expect("the first batch fits");
        assert!(first.is_held(), "a queue's permit holds room");
        let second = tx
            .try_reserve_room(Priority::Data)
            .expect("the second batch fits");
        assert!(
            tx.try_reserve_room(Priority::Data).is_none(),
            "a lane at its bound after two promises refuses a third"
        );
        assert!(
            !tx.is_congested(Priority::Data),
            "a refused reservation does not mark the lane congested"
        );
        assert_eq!(
            tx.wait_for_room(Priority::Data, droppable(Duration::ZERO)),
            Room::Congested,
            "a sender that asks for room the old way cannot take promised room either"
        );
        assert!(
            tx.try_reserve_room(Priority::RealTime).is_some(),
            "another lane's room is its own"
        );
        drop(second);
        assert!(
            tx.try_reserve_room(Priority::Data).is_some(),
            "a permit that drops gives its room back"
        );
        drop(first);
    }

    /// A queue that is closed has nothing left to promise, and a permit given before the close is
    /// still dropped without trouble.
    #[test]
    fn a_closed_queue_gives_no_room_permit() {
        let (tx, mut rx) = outbound_channel_with_capacity([2; Priority::NUM], 4);
        let before = tx.try_reserve_room(Priority::Data).expect("open");
        rx.close();
        assert!(tx.try_reserve_room(Priority::Data).is_none());
        assert!(tx.try_reserve_room(Priority::Control).is_none());
        drop(before);
    }

    /// The frame sent under a permit is counted beside the promise while the permit is held and
    /// alone after it drops: the lane reads fuller than it is for the interval, and never
    /// emptier, so a promised room is never given to anyone else before the frame is on the lane.
    #[test]
    fn a_frame_sent_under_a_room_permit_counts_beside_the_promise_and_alone_after_it() {
        let (tx, mut rx) = outbound_channel_with_capacity([2; Priority::NUM], 4);
        let permit = tx.try_reserve_room(Priority::Data).expect("room");
        tx.send(Priority::Data, vec![1u8; 4]).expect("open");
        assert!(
            tx.try_reserve_room(Priority::Data).is_none(),
            "the frame and the promise fill both batches"
        );
        drop(permit);
        let next = tx
            .try_reserve_room(Priority::Data)
            .expect("the promise is gone: one batch is the frame's and one is free");
        assert!(
            tx.try_reserve_room(Priority::Data).is_none(),
            "the frame still holds its own batch"
        );
        drop(next);
        assert_eq!(
            rx.try_recv(),
            Some(vec![1u8; 4]),
            "the frame is the writer's"
        );
    }

    /// A sender blocked on the lane's condition is woken by the room a dropped permit gives back,
    /// as it is by a permit of the older door: the release notifies.
    #[test]
    fn a_sender_waiting_for_room_is_woken_by_a_room_permit_that_drops() {
        let (tx, _rx) = outbound_channel_with_capacity([1; Priority::NUM], 4);
        let held = tx.try_reserve_room(Priority::Data).expect("room");
        let waiting = tx.clone();
        let handle = std::thread::spawn(move || {
            waiting.wait_for_room(Priority::Data, block(Duration::from_secs(10)))
        });
        // The waiter has to be in its wait before the room is given back for the wake-up to be
        // what frees it; a short pause is enough and a late waiter finds the room at once.
        std::thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        drop(held);
        assert_eq!(handle.join().expect("the waiter ends"), Room::Free);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "woken by the release, not by its deadline"
        );
    }

    /// Sending with a permit turns the promise into a frame, exactly once: the lane holds one
    /// frame and no promise, so the room is neither counted twice nor lost, and the frame is
    /// the writer's.
    #[test]
    fn sending_with_a_permit_turns_the_promise_into_the_frame_and_nothing_stays_promised() {
        let (tx, mut rx) = outbound_channel_with_capacity([2; Priority::NUM], 4);
        let permit = tx.try_reserve(Priority::Data).expect("room");
        tx.send_reserved(permit, Priority::Data, vec![7u8; 4])
            .expect("the queue is open");
        let second = tx
            .try_reserve(Priority::Data)
            .expect("one batch is held, one is free");
        assert_eq!(
            tx.try_reserve(Priority::Data).err(),
            Some(ReserveError::Full),
            "one frame and one promise fill two batches, and the sent permit promises nothing more"
        );
        drop(second);
        assert_eq!(
            rx.try_recv(),
            Some(vec![7u8; 4]),
            "the frame is the writer's"
        );
        assert!(rx.try_recv().is_none(), "and the writer asks for the next");
        assert!(
            tx.try_reserve(Priority::Data).is_ok() && tx.try_reserve(Priority::Data).is_ok(),
            "the lane is empty and promised nothing: both batches are free again"
        );
    }

    /// Sending with one permit gives back that permit's room and no other's: while another sender
    /// still holds its promise, the lane stays as full as the two of them make it. With only one
    /// permit out a double release would be hidden (the count cannot go below zero), so the case
    /// is made with two.
    #[test]
    fn sending_with_a_permit_does_not_give_back_the_room_another_still_holds() {
        let (tx, _rx) = outbound_channel_with_capacity([2; Priority::NUM], 4);
        let other = tx.try_reserve(Priority::Data).expect("room");
        let mine = tx.try_reserve(Priority::Data).expect("room");
        tx.send_reserved(mine, Priority::Data, vec![1u8; 4])
            .expect("open");
        assert_eq!(
            tx.try_reserve(Priority::Data).err(),
            Some(ReserveError::Full),
            "one promise and one frame fill two batches, whatever was given back for the frame"
        );
        drop(other);
        assert!(
            tx.try_reserve(Priority::Data).is_ok(),
            "and the promise that is dropped is the room that comes back"
        );
    }

    /// A sender that finds no room is woken when there is some, once, and has to ask again: the
    /// writer taking a frame is room, a permit being dropped is room, and the queue closing is an
    /// answer. Each is a separate case because each is a different notice.
    #[test]
    fn a_task_waiting_for_a_permit_is_woken_by_each_way_room_is_made() {
        // The writer takes a frame.
        let (tx, mut rx) = outbound_channel_with_capacity([1; Priority::NUM], 4);
        tx.send(Priority::Data, vec![1u8; 4])
            .expect("fills the lane");
        let (woken, waker) = counting_waker();
        assert!(polled(&tx, &waker).is_pending(), "no room");
        assert_eq!(woken.0.load(Ordering::SeqCst), 0, "and not woken yet");
        assert!(rx.try_recv().is_some());
        assert!(
            rx.try_recv().is_none(),
            "the writer asks for the next: that frees the lane"
        );
        assert_eq!(
            woken.0.load(Ordering::SeqCst),
            1,
            "woken by the writer, once"
        );
        assert!(matches!(polled(&tx, &waker), std::task::Poll::Ready(Ok(_))));

        // A permit is dropped.
        let (tx, _rx) = outbound_channel_with_capacity([1; Priority::NUM], 4);
        let held = tx.try_reserve(Priority::Data).expect("room");
        let (woken, waker) = counting_waker();
        assert!(polled(&tx, &waker).is_pending());
        drop(held);
        assert_eq!(
            woken.0.load(Ordering::SeqCst),
            1,
            "woken by the room a permit gave back"
        );
        assert!(matches!(polled(&tx, &waker), std::task::Poll::Ready(Ok(_))));

        // The queue closes.
        let (tx, mut rx) = outbound_channel_with_capacity([1; Priority::NUM], 4);
        tx.send(Priority::Data, vec![1u8; 4])
            .expect("fills the lane");
        let (woken, waker) = counting_waker();
        assert!(polled(&tx, &waker).is_pending());
        rx.close();
        assert_eq!(woken.0.load(Ordering::SeqCst), 1, "woken by the close");
        assert!(matches!(
            polled(&tx, &waker),
            std::task::Poll::Ready(Err(ReserveError::Closed))
        ));
    }

    /// The same task polled twice while it waits is registered once, and a task that was woken and
    /// asked again by someone else first waits again: a wake-up is a reason to ask and not a grant.
    #[test]
    fn a_waiting_task_is_registered_once_and_waits_again_when_the_room_was_taken() {
        let (tx, _rx) = outbound_channel_with_capacity([1; Priority::NUM], 4);
        let held = tx.try_reserve(Priority::Data).expect("room");
        let (woken, waker) = counting_waker();
        assert!(polled(&tx, &waker).is_pending());
        assert!(polled(&tx, &waker).is_pending());
        assert!(polled(&tx, &waker).is_pending());
        drop(held);
        assert_eq!(
            woken.0.load(Ordering::SeqCst),
            1,
            "three polls of one task, one wake-up"
        );
        // Another sender takes the room before the woken task asks again.
        let thief = tx
            .try_reserve(Priority::Data)
            .expect("the room is free for anyone");
        assert!(
            polled(&tx, &waker).is_pending(),
            "the woken task finds it taken and waits again"
        );
        drop(thief);
        assert_eq!(woken.0.load(Ordering::SeqCst), 2, "and is woken again");
    }

    /// The mark of R2923 is the caller's to read and raise, because the deadline is the caller's:
    /// a sender that waited its own time out marks the lane, a droppable sender asks before it
    /// waits, and a later reservation lowers it.
    #[test]
    fn the_congested_mark_is_the_callers_to_raise_and_a_reservation_lowers_it() {
        let (tx, _rx) = outbound_channel_with_capacity([1; Priority::NUM], 4);
        assert!(!tx.is_congested(Priority::Data));
        tx.mark_congested(Priority::Data);
        assert!(tx.is_congested(Priority::Data));
        assert!(
            !tx.is_congested(Priority::RealTime),
            "the mark is the lane's own"
        );
        let permit = tx.try_reserve(Priority::Data).expect("there is room");
        assert!(
            !tx.is_congested(Priority::Data),
            "a reservation that found room lowers the mark, as a wait that finds room does"
        );
        drop(permit);
    }

    /// Many tasks on a multi-thread runtime reserve and send through a lane of two batches while one
    /// thread writes: every frame arrives, nothing is promised at the end, and no task is left
    /// waiting for a wake-up that was lost. The bound on time is the test's: a lost wake-up would
    /// hang it, and a leaked promise would leave the lane full.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn many_tasks_reserving_and_sending_lose_no_frame_no_wakeup_and_no_room() {
        const TASKS: usize = 32;
        const PER_TASK: usize = 200;
        let (tx, mut rx) = outbound_channel_with_capacity([2; Priority::NUM], 4);
        let received = Arc::new(AtomicUsize::new(0));
        let writer = {
            let received = Arc::clone(&received);
            std::thread::spawn(move || {
                while received.load(Ordering::SeqCst) < TASKS * PER_TASK {
                    match rx.try_recv() {
                        Some(_) => {
                            received.fetch_add(1, Ordering::SeqCst);
                        }
                        None => std::thread::yield_now(),
                    }
                }
                rx
            })
        };
        let mut tasks = Vec::new();
        for _ in 0..TASKS {
            let tx = tx.clone();
            tasks.push(tokio::spawn(async move {
                for _ in 0..PER_TASK {
                    let permit = std::future::poll_fn(|cx| tx.poll_reserve(cx, Priority::Data))
                        .await
                        .expect("the queue stays open");
                    tx.send_reserved(permit, Priority::Data, vec![1u8; 4])
                        .expect("open");
                }
            }));
        }
        let all = async {
            for task in tasks {
                task.await.expect("a sending task");
            }
        };
        tokio::time::timeout(Duration::from_secs(60), all)
            .await
            .expect("every task finished: no wake-up was lost");
        let mut rx = writer.join().expect("the writer thread");
        assert_eq!(received.load(Ordering::SeqCst), TASKS * PER_TASK);
        assert!(rx.try_recv().is_none(), "nothing is left queued");
        assert_eq!(
            tx.wait_for_room(Priority::Data, block(Duration::ZERO)),
            Room::Free,
            "and nothing is promised: the lane is empty"
        );
        let first = tx
            .try_reserve(Priority::Data)
            .expect("both batches are free");
        let second = tx
            .try_reserve(Priority::Data)
            .expect("both batches are free");
        drop((first, second));
    }

    /// R2923 — once a wait on a lane runs out the lane is marked congested,
    /// and while the mark stands a DROPPABLE message is answered at once
    /// instead of spending its wait; a blocking one still waits. The writer
    /// freeing the lane lowers the mark (zenoh's `set_congested` / `refill`).
    #[test]
    fn a_congested_lane_answers_a_droppable_message_at_once_until_the_writer_frees_it() {
        let (tx, mut rx) = outbound_channel_with_capacity([1; Priority::NUM], 4);
        tx.send(Priority::Data, vec![1u8; 4]).expect("enqueue");
        assert_eq!(
            tx.wait_for_room(Priority::Data, droppable(Duration::from_millis(20))),
            Room::Congested,
            "the first droppable message waits its deadline out and finds none"
        );

        let started = Instant::now();
        assert_eq!(
            tx.wait_for_room(Priority::Data, droppable(Duration::from_secs(10))),
            Room::Congested
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "a droppable message on a marked lane must not wait: it waited {:?}",
            started.elapsed()
        );
        assert_eq!(
            tx.wait_for_room(Priority::RealTime, droppable(Duration::ZERO)),
            Room::Free,
            "the mark is the lane's own"
        );

        let started = Instant::now();
        assert_eq!(
            tx.wait_for_room(Priority::Data, block(Duration::from_millis(30))),
            Room::Congested
        );
        assert!(
            started.elapsed() >= Duration::from_millis(30),
            "a blocking message waits whatever the mark says"
        );

        assert!(rx.try_recv().is_some(), "the writer takes the frame");
        assert!(
            rx.try_recv().is_none(),
            "and asks for the next: it is written"
        );
        assert_eq!(
            tx.wait_for_room(Priority::Data, droppable(Duration::ZERO)),
            Room::Free,
            "the freed lane is no longer marked"
        );
    }

    /// A sender waiting for room is woken by the writer freeing it, well inside
    /// its wait; one whose wait runs out is told the lane is congested; and
    /// one waiting when the queue closes is told so.
    #[test]
    fn a_waiting_sender_is_woken_by_room_and_released_by_its_deadline() {
        let (tx, mut rx) = outbound_channel_with_capacity([1; Priority::NUM], 4);
        tx.send(Priority::Data, vec![1u8; 4]).expect("enqueue");

        let started = Instant::now();
        assert_eq!(
            tx.wait_for_room(Priority::Data, block(Duration::from_millis(30))),
            Room::Congested
        );
        assert!(started.elapsed() >= Duration::from_millis(30), "it waited");

        let waiter = {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let started = Instant::now();
                let room = tx.wait_for_room(Priority::Data, block(Duration::from_secs(10)));
                (room, started.elapsed())
            })
        };
        std::thread::sleep(Duration::from_millis(20));
        assert!(rx.try_recv().is_some());
        assert!(
            rx.try_recv().is_none(),
            "the written frame leaves the bound"
        );
        let (room, waited) = waiter.join().expect("waiter");
        assert_eq!(room, Room::Free);
        assert!(waited < Duration::from_secs(5), "woken, not timed out");

        tx.send(Priority::Data, vec![1u8; 4]).expect("enqueue");
        let waiter = {
            let tx = tx.clone();
            std::thread::spawn(move || {
                tx.wait_for_room(Priority::Data, block(Duration::from_secs(10)))
            })
        };
        std::thread::sleep(Duration::from_millis(20));
        rx.close();
        assert_eq!(waiter.join().expect("waiter"), Room::Closed);
    }

    /// How a test sender asks for room.
    type Through = Arc<dyn Fn(&OutboundTx, RoomWait) -> Room + Send + Sync>;

    /// The session's seam, [`OutboundTx::link_room_in`], under `budget`, its answer mapped back
    /// to [`Room`] for the comparison.
    fn through_link_room(budget: Arc<ParkBudget>) -> Through {
        Arc::new(
            move |tx, w| match tx.link_room_in(&budget, Priority::Data, w).room {
                wz_session_core::link::LinkRoom::Free => Room::Free,
                wz_session_core::link::LinkRoom::Congested => Room::Congested,
                wz_session_core::link::LinkRoom::Gone => Room::Closed,
            },
        )
    }

    /// The longest an unrelated 20 ms timer on a two-worker runtime was served late while
    /// `waiters` tasks each waited `wait` for room on a lane that never frees, `through` being
    /// how a task waits. A face whose peer stopped reading, with publishers that may not drop,
    /// is exactly this: many senders parked on a full lane. The question is whether the other
    /// faces' tasks, which share the workers, feel it.
    ///
    /// `blocking_cap` is the runtime's `max_blocking_threads`, which is what bounds how many
    /// waits can release a worker at once: the pool's own default is 50 (upstream's).
    fn timer_lateness_under_waiters(
        waiters: usize,
        blocking_cap: usize,
        wait: Duration,
        through: Through,
    ) -> (Duration, Vec<Room>) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(blocking_cap)
            .enable_time()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let (tx, _rx) = outbound_channel_with_capacity([1; Priority::NUM], 10);
            tx.send(Priority::Data, vec![0u8; 10]).expect("fill");
            let handles: Vec<_> = (0..waiters)
                .map(|_| {
                    let tx = tx.clone();
                    let through = Arc::clone(&through);
                    tokio::spawn(async move { through(&tx, block(wait)) })
                })
                .collect();
            // The timer starts once the waiters are queued, and runs for the whole wait.
            let mut worst = Duration::ZERO;
            let ends = Instant::now() + wait;
            while Instant::now() < ends {
                let planned = Duration::from_millis(20);
                let before = Instant::now();
                tokio::time::sleep(planned).await;
                worst = worst.max(before.elapsed().saturating_sub(planned));
            }
            let mut rooms = Vec::new();
            for h in handles {
                rooms.push(h.await.expect("waiter"));
            }
            (worst, rooms)
        })
    }

    /// A stopped reader with many blocking senders does not cost the node's other tasks the
    /// runtime: the wait releases its worker (`link_room`'s `block_in_place`), so an unrelated
    /// timer is served on time while eight senders are parked on a lane that will not free.
    /// And the measure is sensitive: the same eight senders waiting WITHOUT releasing the
    /// worker (`wait_for_room` called directly, on a two-worker runtime) starve the timer for
    /// about the whole wait.
    #[test]
    fn senders_parked_on_a_full_lane_do_not_starve_the_runtime_that_releases_its_worker() {
        let wait = Duration::from_millis(600);
        let (worst, rooms) = timer_lateness_under_waiters(
            8,
            64,
            wait,
            through_link_room(Arc::new(ParkBudget::new(DEFAULT_PARK_BUDGET))),
        );
        assert!(
            rooms.iter().all(|r| *r == Room::Congested),
            "every sender waited out its deadline: {rooms:?}"
        );
        eprintln!("timer lateness with 8 senders parked, worker released: {worst:?}");
        assert!(
            worst < Duration::from_millis(250),
            "an unrelated timer was served {worst:?} late while senders were parked"
        );

        // The control: the same wait that keeps its worker.
        let (starved, rooms) = timer_lateness_under_waiters(
            8,
            64,
            wait,
            Arc::new(|tx, w| tx.wait_for_room(Priority::Data, w)),
        );
        assert!(rooms.iter().all(|r| *r == Room::Congested));
        eprintln!("timer lateness with 8 senders parked, worker kept: {starved:?}");
        assert!(
            starved >= Duration::from_millis(300),
            "without the release the timer should be starved for most of the wait, saw {starved:?}"
        );
    }

    /// The release has a limit, the runtime's `max_blocking_threads`: with more senders parked than
    /// that, the surplus holds workers and starves the unrelated timer. The bulkhead keeps the
    /// node inside it. On a runtime capped at 8, 24 senders with no bulkhead starve the timer
    /// (1.18 s measured); the same 24 under a budget of 6 leave it on time, the 6 that parked wait
    /// out their deadline, and the 18 that found the budget spent are answered congested at
    /// once, counted, and the budget is empty again afterwards.
    #[test]
    fn the_bulkhead_keeps_parked_senders_inside_the_blocking_thread_cap() {
        let wait = Duration::from_millis(600);
        // No bulkhead (a budget no smaller than the senders): the surplus over the cap starves.
        let (over, _) = timer_lateness_under_waiters(
            24,
            8,
            wait,
            through_link_room(Arc::new(ParkBudget::new(1_000))),
        );
        // The bulkhead, inside the cap.
        let budget = Arc::new(ParkBudget::new(6));
        let (held, rooms) =
            timer_lateness_under_waiters(24, 8, wait, through_link_room(Arc::clone(&budget)));
        eprintln!("timer lateness, 24 senders on a cap of 8: {over:?} without a bulkhead, {held:?} with a budget of 6");
        assert!(
            over >= Duration::from_millis(300),
            "without it the surplus holds workers: {over:?}"
        );
        assert!(
            held < Duration::from_millis(250),
            "with it the timer is on time: {held:?}"
        );
        assert!(rooms.iter().all(|r| *r == Room::Congested));
        let stats = budget.stats();
        assert_eq!(stats.refused, 18, "24 senders, 6 places");
        assert_eq!(stats.parked, 0, "every place was given back");
    }

    /// A place is taken and given back, and a budget of zero parks nobody.
    #[test]
    fn a_park_budget_counts_its_places_and_gives_them_back() {
        let budget = ParkBudget::new(2);
        let first = budget.try_park().expect("first place");
        let _second = budget.try_park().expect("second place");
        assert!(budget.try_park().is_none(), "no third place");
        assert_eq!(
            budget.stats(),
            ParkStats {
                limit: 2,
                parked: 2,
                refused: 1
            }
        );
        drop(first);
        assert!(budget.try_park().is_some(), "a returned place is reusable");
        assert!(ParkBudget::new(0).try_park().is_none());
    }

    /// R2924 — a session that negotiated no QoS has ONE queue, as zenoh's
    /// non-QoS transport does: a keepalive at `Priority::Control` queued behind
    /// data leaves behind it, and every priority draws on the one bound, sized
    /// by the `Priority::DEFAULT` entry.
    #[test]
    fn a_non_qos_shape_is_one_fifo_queue_sized_by_the_default_priority() {
        use wz_session_core::link::TxQueueShape;
        let (tx, mut rx) = outbound_channel_with_capacity([4; Priority::NUM], 4);
        let mut sizes = [16; Priority::NUM];
        sizes[Priority::DEFAULT.wire_byte() as usize] = 1;
        tx.reshape(TxQueueShape {
            sizes,
            qos: false,
            batch_bytes: 4,
            queue_unit_bytes: 4,
            pipeline: wz_session_core::link::TxPipeline::DEFAULT,
        });

        tx.send(Priority::DEFAULT, b"data".to_vec())
            .expect("enqueue");
        assert_eq!(
            tx.wait_for_room(Priority::Control, block(Duration::ZERO)),
            Room::Congested,
            "a Control frame draws on the one queue, which one batch fills"
        );
        tx.send(Priority::Control, b"ka".to_vec()).expect("enqueue");
        assert_eq!(rx.try_recv(), Some(b"data".to_vec()), "arrival order holds");
        assert_eq!(rx.try_recv(), Some(b"ka".to_vec()));
    }

    /// R2924 — a QoS shape bounds each priority by its own size. R2925 — in
    /// batches of the SHAPE's size, the link's negotiated MTU, not the size
    /// the channel was built with.
    #[test]
    fn a_qos_shape_bounds_each_priority_by_its_own_size() {
        use wz_session_core::link::TxQueueShape;
        let (tx, mut rx) = outbound_channel_with_capacity([1; Priority::NUM], 1_000);
        let mut sizes = [1; Priority::NUM];
        sizes[Priority::Data.wire_byte() as usize] = 3;
        tx.reshape(TxQueueShape {
            sizes,
            qos: true,
            batch_bytes: 4,
            queue_unit_bytes: 4,
            pipeline: wz_session_core::link::TxPipeline::DEFAULT,
        });

        tx.send(Priority::RealTime, vec![0u8; 4]).expect("enqueue");
        tx.send(Priority::Data, vec![0u8; 4]).expect("enqueue");
        assert_eq!(
            tx.wait_for_room(Priority::RealTime, block(Duration::ZERO)),
            Room::Congested,
            "one batch fills a size-1 queue"
        );
        assert_eq!(
            tx.wait_for_room(Priority::Data, block(Duration::ZERO)),
            Room::Free,
            "a size-3 queue still has two"
        );
        assert_eq!(rx.try_recv(), Some(vec![0u8; 4]), "RealTime still first");
    }

    /// The lane's bound is counted in the shape's `queue_unit_bytes`, not in
    /// the batch the link sends. A datagram link sends 1450 bytes; with the
    /// default size of two, counting in that batch bounds the lane at 2,900
    /// bytes, three replies of 1 KiB fill it, and the fourth, a droppable
    /// message that waits `wait_before_drop`, is dropped. Counted in the
    /// configured 65,535 it finds room. The control is the same four frames
    /// under the datagram unit, which refuse the fourth.
    #[test]
    fn a_datagram_link_does_not_shrink_a_lane_to_two_datagrams() {
        use wz_session_core::link::TxQueueShape;
        const REPLY: usize = 1066;
        let four_replies = |unit: usize| {
            let (tx, _rx) = outbound_channel_with_capacity([2; Priority::NUM], 65_535);
            tx.reshape(TxQueueShape {
                sizes: [2; Priority::NUM],
                qos: false,
                batch_bytes: 1450,
                queue_unit_bytes: unit,
                pipeline: wz_session_core::link::TxPipeline::DEFAULT,
            });
            for _ in 0..3 {
                tx.send(Priority::DEFAULT, vec![0u8; REPLY])
                    .expect("enqueue");
            }
            tx.wait_for_room(Priority::DEFAULT, droppable(Duration::ZERO))
        };
        assert_eq!(
            four_replies(65_535),
            Room::Free,
            "a lane counted in the configured batch has room for a fourth reply"
        );
        assert_eq!(
            four_replies(1450),
            Room::Congested,
            "counted in the datagram, the same lane is full after three"
        );
    }

    /// Within one priority the lane is FIFO: two conduits' frames minted in SN
    /// order at one priority must reach the wire in that order, or the peer's
    /// per-conduit SN gate drops the later-minted one as stale.
    #[tokio::test]
    async fn one_priority_lane_keeps_arrival_order() {
        let (tx, mut rx) = outbound_channel();
        for i in 0u8..5 {
            tx.send(Priority::Data, vec![i]).expect("enqueue");
        }
        assert_eq!(rx.try_recv(), Some(vec![0]));
        drop(tx);
        let mut rest = Vec::new();
        while let Some(frame) = rx.recv().await {
            rest.push(frame[0]);
        }
        assert_eq!(rest, [1, 2, 3, 4]);
    }

    /// The CPU time a thread of this process has used, in clock ticks, read off
    /// its own `/proc` entry.
    #[cfg(all(feature = "runtime-zero-copy", target_os = "linux"))]
    fn thread_cpu_ticks(tid: u32) -> u64 {
        let stat = std::fs::read_to_string(format!("/proc/self/task/{tid}/stat"))
            .expect("the thread's stat");
        // The command name is parenthesised and may hold spaces; the fields
        // after it start at the state, which is field 3, so utime and stime
        // (fields 14 and 15) are the 12th and 13th after the closing bracket.
        let after = &stat[stat.rfind(')').expect("the comm field ends") + 2..];
        let field = |n: usize| -> u64 {
            after
                .split_whitespace()
                .nth(n)
                .and_then(|f| f.parse().ok())
                .expect("a numeric stat field")
        };
        field(11) + field(12)
    }

    /// A sender that needs a slot of a class whose budget is spent WAITS for the
    /// writer, as it waits when the whole pool is spent: it does not poll.
    ///
    /// The wait used to ask "does ANY class have a slot to take", and the small
    /// class always did, so a frame that only the large class holds found the
    /// wait over at once, found no large slot, and went round again: a thread
    /// spinning at full CPU until the writer happened to free a large slot.
    /// Measured here as the waiter's own CPU time while it waits, which is
    /// near nothing parked and most of the interval spinning.
    #[cfg(all(feature = "runtime-zero-copy", target_os = "linux"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads /proc/thread-self, a host file the interpreter keeps from \
                  its run"
    )]
    fn a_lend_for_a_spent_class_parks_instead_of_spinning() {
        use std::sync::mpsc;
        use std::time::Duration;

        let (tx, mut rx) = outbound_channel_datagram_with_capacity([2; Priority::NUM], 1450);
        let past_small = TxPools::datagram().slot_size(0) + 1;
        let mut held = 0;
        while tx
            .tx_class_stats(1)
            .is_some_and(|(_, free, budget)| free > 0 && held < budget)
        {
            let lend = tx
                .lend(Priority::DEFAULT, past_small)
                .expect("a large slot");
            tx.commit(lend, 1).expect("queued");
            held += 1;
        }
        assert!(held > 0, "CONTROL: the large class was spent by lends");
        assert!(
            tx.tx_class_stats(0).is_some_and(|(_, free, _)| free > 0),
            "CONTROL: the small class still has a slot, which is what fooled the wait"
        );

        let waiter_tx = tx.clone();
        let (tid_tx, tid_rx) = mpsc::channel();
        let waiter = std::thread::spawn(move || {
            let tid = std::fs::read_link("/proc/thread-self")
                .expect("this thread's proc entry")
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.parse::<u32>().ok())
                .expect("a tid");
            tid_tx.send(tid).expect("main is listening");
            let lend = waiter_tx.lend(Priority::DEFAULT, past_small);
            let got = lend.is_some();
            if let Some(lend) = lend {
                waiter_tx.abort_lend(lend);
            }
            got
        });
        let tid = tid_rx.recv_timeout(Duration::from_secs(10)).expect("a tid");
        let start = thread_cpu_ticks(tid);
        std::thread::sleep(Duration::from_millis(400));
        let spent = thread_cpu_ticks(tid) - start;
        assert!(!waiter.is_finished(), "the lend waits for a large slot");
        // At 100 ticks a second a spinning thread uses about 40 of these.
        assert!(
            spent <= 4,
            "the waiting lend used {spent} ticks of CPU in 400 ms"
        );

        // The writer takes one large frame and is done with it: the waiter lends.
        drop(rx.try_recv_wire_tagged().expect("a queued frame").1);
        assert!(
            waiter.join().expect("the waiter ends"),
            "it was lent a slot"
        );
    }

    /// The shape an established session gives its link, with or without QoS.
    fn session_shape(qos: bool) -> wz_session_core::link::TxQueueShape {
        use wz_session_core::link::{TxPipeline, TxQueueShape};
        TxQueueShape {
            sizes: [DEFAULT_QUEUE_SIZE; Priority::NUM],
            qos,
            batch_bytes: BATCH_BYTES,
            queue_unit_bytes: BATCH_BYTES,
            pipeline: TxPipeline::DEFAULT,
        }
    }

    /// Every take of a finished queue a writer with a stream per lane makes, as
    /// the stream's priority and the bytes written on it.
    async fn takes_by_lane(rx: &mut OutboundRx) -> Vec<(Priority, Vec<u8>)> {
        let mut takes = Vec::new();
        while let Some((stream, wire)) = rx.recv_wire_by_lane().await {
            takes.push((stream, wire.into_vec()));
        }
        takes
    }

    /// Before the session's shape a queue whose lanes are streams has ONE lane,
    /// the Control lane, so the handshake leaves on the stream the peer reads it
    /// from whatever priority it was sent at.
    #[tokio::test]
    async fn a_stream_lane_queue_writes_everything_on_the_control_stream_before_its_shape() {
        let (tx, rx) = outbound_channel();
        let mut rx = rx.with_stream_lanes();
        tx.send(Priority::Data, b"init".to_vec()).expect("enqueue");
        tx.send(Priority::RealTime, b"open".to_vec())
            .expect("enqueue");
        drop(tx);

        assert_eq!(
            takes_by_lane(&mut rx).await,
            vec![(Priority::Control, b"initopen".to_vec())],
            "one lane, in the order sent, on the Control stream"
        );
    }

    /// Once the shape says QoS, each priority has its stream: a take holds one
    /// lane's frames and is answered with that lane's priority. A frame queued
    /// before the shape keeps the Control lane, so it is not moved onto the
    /// stream of the priority it was sent at when the writer reaches it later.
    #[tokio::test]
    async fn a_qos_shape_gives_each_priority_its_stream_and_a_queued_frame_keeps_its_own() {
        let (tx, rx) = outbound_channel();
        let mut rx = rx.with_stream_lanes();
        tx.send(Priority::Data, b"ack".to_vec()).expect("enqueue");
        tx.reshape(session_shape(true));
        tx.send(Priority::Data, b"d1".to_vec()).expect("enqueue");
        tx.send(Priority::RealTime, b"rt".to_vec())
            .expect("enqueue");
        tx.send(Priority::Data, b"d2".to_vec()).expect("enqueue");
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        drop(tx);

        assert_eq!(
            takes_by_lane(&mut rx).await,
            vec![
                (Priority::Control, b"ackctl".to_vec()),
                (Priority::RealTime, b"rt".to_vec()),
                (Priority::Data, b"d1d2".to_vec()),
            ],
            "per lane, highest first, never joined across lanes"
        );
    }

    /// A writer with a stream per lane holds what is queued after the fence as the byte-stream
    /// writer does: the frames before the fence leave, then the control frame, then the rest by
    /// priority, and no take of a lane joins a frame from after the fence to one from before it.
    #[tokio::test]
    async fn a_stream_lane_writer_holds_what_is_queued_after_the_fence_behind_its_control_frame() {
        let (tx, rx) = outbound_channel();
        let mut rx = rx.with_stream_lanes();
        tx.reshape(session_shape(true));
        tx.send(Priority::Data, b"before".to_vec())
            .expect("enqueue");
        tx.fence();
        tx.send(Priority::Control, b"ctl".to_vec())
            .expect("enqueue");
        tx.send(Priority::RealTime, b"rt".to_vec())
            .expect("enqueue");
        tx.send(Priority::Data, b"after".to_vec()).expect("enqueue");
        drop(tx);

        assert_eq!(
            takes_by_lane(&mut rx).await,
            vec![
                (Priority::Data, b"before".to_vec()),
                (Priority::Control, b"ctl".to_vec()),
                (Priority::RealTime, b"rt".to_vec()),
                (Priority::Data, b"after".to_vec()),
            ]
        );
    }

    /// A session without QoS writes every priority on the Control stream, as
    /// upstream's single queue is written on the bidirectional stream.
    #[tokio::test]
    async fn a_session_without_qos_writes_every_priority_on_the_control_stream() {
        let (tx, rx) = outbound_channel();
        let mut rx = rx.with_stream_lanes();
        tx.reshape(session_shape(false));
        tx.send(Priority::Data, b"data".to_vec()).expect("enqueue");
        tx.send(Priority::Background, b"bg".to_vec())
            .expect("enqueue");
        tx.send(Priority::RealTime, b"rt".to_vec())
            .expect("enqueue");
        drop(tx);

        assert_eq!(
            takes_by_lane(&mut rx).await,
            vec![(Priority::Control, b"databgrt".to_vec())],
            "one lane, FIFO, on the Control stream"
        );
    }

    /// The keepalive passes every lane and leaves on the Control stream, alone.
    #[tokio::test]
    async fn a_keepalive_leaves_first_and_on_the_control_stream() {
        let (tx, rx) = outbound_channel();
        let mut rx = rx.with_stream_lanes();
        tx.reshape(session_shape(true));
        tx.send(Priority::Data, b"data".to_vec()).expect("enqueue");
        tx.send_urgent(b"ka".to_vec()).expect("enqueue");
        drop(tx);

        assert_eq!(
            takes_by_lane(&mut rx).await,
            vec![
                (Priority::Control, b"ka".to_vec()),
                (Priority::Data, b"data".to_vec()),
            ]
        );
    }

    /// A queue that is not made with stream lanes keeps the pipeline's rule: a
    /// session without QoS folds onto the `Priority::DEFAULT` lane.
    #[test]
    fn a_pipeline_queue_without_qos_keeps_the_default_lane() {
        let (tx, rx) = outbound_channel();
        tx.reshape(session_shape(false));
        let st = rx.shared.state.lock().expect("lanes");
        assert_eq!(
            st.lane_of(Priority::RealTime),
            Priority::DEFAULT.wire_byte() as usize
        );
    }

    /// A pooled queue with stream lanes: its batches pack one lane each, and a
    /// Control frame queued after the shape joins the handshake's batch, which
    /// is on the same stream.
    #[cfg(feature = "runtime-zero-copy")]
    #[tokio::test]
    async fn a_pooled_stream_lane_queue_takes_one_lane_per_batch() {
        let (tx, rx) = outbound_channel_pooled();
        let mut rx = rx.with_stream_lanes();
        tx.send_framed(Priority::Data, b"", b"hs").expect("a slot");
        tx.reshape(session_shape(true));
        tx.send_framed(Priority::Data, b"", b"d1").expect("a slot");
        tx.send_framed(Priority::Control, b"", b"c")
            .expect("a slot");
        drop(tx);

        assert_eq!(
            takes_by_lane(&mut rx).await,
            vec![
                (Priority::Control, b"hsc".to_vec()),
                (Priority::Data, b"d1".to_vec()),
            ]
        );
    }

    /// On a pooled stream queue a frame copied in after the fence does not join the slot its lane
    /// queued before the fence, which leaves ahead of the control frame: it opens a slot of its
    /// own, which leaves behind the control frame.
    #[cfg(feature = "runtime-zero-copy")]
    #[test]
    fn a_frame_copied_in_after_the_fence_opens_a_slot_of_its_own() {
        let (tx, mut rx) = outbound_channel_pooled();
        tx.send_framed(Priority::Data, b"", b"before")
            .expect("a slot");
        tx.fence();
        tx.send_framed(Priority::Control, b"", b"ctl")
            .expect("a slot");
        tx.send_framed(Priority::Data, b"", b"after")
            .expect("a slot");

        assert_eq!(rx.try_recv(), Some(b"before".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"ctl".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"after".to_vec()));
        assert_eq!(rx.try_recv(), None);
    }

    /// A lend made after the fence is not lent the room behind its lane's slot queued before the
    /// fence either, and a frame copied in after it packs behind the lent one, both behind the
    /// control frame.
    #[cfg(feature = "runtime-zero-copy")]
    #[test]
    fn a_lend_made_after_the_fence_opens_a_slot_of_its_own() {
        let (tx, mut rx) = outbound_channel_pooled();
        tx.send_framed(Priority::Data, b"", b"before")
            .expect("a slot");
        tx.fence();
        tx.send_framed(Priority::Control, b"", b"ctl")
            .expect("a slot");
        let lend = tx.lend(Priority::Data, 4).expect("a slot");
        // SAFETY: the lend is this test's alone until it is committed, and holds at least the
        // four bytes it was asked for, from its base.
        let dst = unsafe { std::slice::from_raw_parts_mut(lend.base(), 4) };
        dst.copy_from_slice(b"lent");
        tx.commit(lend, 4).expect("queued");
        tx.send_framed(Priority::Data, b"", b"after")
            .expect("a slot");

        assert_eq!(rx.try_recv(), Some(b"before".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"ctl".to_vec()));
        assert_eq!(rx.try_recv(), Some(b"lentafter".to_vec()));
        assert_eq!(rx.try_recv(), None);
    }
}

#[cfg(all(test, feature = "routing-router-hat"))]
mod router_egress_tests;
