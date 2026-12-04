// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `run_multicast_session` — the synchronous MCU multicast drive loop, written
//! once for every network stack.
//!
//! The MCU analog of
//! `wz_runtime_tokio::multicast_glue::drive_multicast_session`, minus the
//! `tokio::select!`: a cooperative single-task polling loop, the same shape as
//! `session_drive::run_session` (the unicast MCU loop) but driving the
//! engine-free [`MulticastDispatcher`] instead of the unicast FSM engine. Every
//! decision PRIMITIVE is the shared `wz_session_core` SSOT (JOIN encode /
//! decode / validate, the §3.2 peer-table arithmetic, the §2.3 per-channel SN
//! gate); this module is only the loop STRUCTURE that sequences them.
//!
//! ## The stack seam
//!
//! The loop was written against lwIP and named lwIP's types for what it needs of
//! a stack, which is four things: pump the stack's input path, say whether the
//! carrier is up, multicast one datagram to the group, and take one inbound
//! datagram with its source address. [`GroupTransport`] (defined in
//! `wz-runtime-coop`, beside the unicast seam) is those four, and the loop is
//! generic over it, as the unicast loop is over
//! `wz_runtime_coop::session_drive::SessionDatagramLink`. lwIP's implementation
//! is `wz-session-lwip`'s, Zephyr's sockets supply theirs, and a board is not
//! asked to carry the lwIP crate to run a group session over some other stack.
//!
//! ## What it owns (the §3.1 Running parallel concerns, busy-poll form)
//!
//! - **JoinEmit** — multicasts a periodic JOIN beacon every
//!   [`MulticastParams::join_interval_ms`] (the handshake-free transport's
//!   self-advertisement; there is no separate keepalive, so the periodic JOIN
//!   IS the liveness beacon). The MCU mirror of the AP loop's JOIN arm.
//! - **RxDispatch** — classifies each inbound datagram by its transport MID and
//!   attributes it by the datagram SOURCE ADDRESS (Frame / KeepAlive / Close
//!   carry no zid on the wire, exactly like zenoh-pico `_z_find_peer_entry`):
//!   JOIN -> validate + [`MulticastDispatcher::ingest_join`]; Frame -> the
//!   per-peer SN gate + the observer fan; KeepAlive ->
//!   [`MulticastDispatcher::refresh_by_src`]; Close ->
//!   [`MulticastDispatcher::close_by_src`].
//! - **PeerSweep** — evicts peers past their advertised lease at the group's
//!   lease due, the first instant a member was last heard plus its lease, as a
//!   link's lease is judged ([`MulticastDispatcher::sweep_one`]).
//!
//! ## Data plane (Frame -> observer)
//!
//! An inbound `T_MID_FRAME` from a live peer is decoded, admitted against that
//! peer's per-channel SN gate, and its NetworkMessage batch fanned to the
//! caller's `on_event` observer as an [`IterationEvent::Poll`] carrying a
//! `DriverLoopOutcome::FramePayload` — the SAME event shape the unicast
//! `run_session` loop and the AP `drive_multicast_session` loop fan, so one
//! `ApplicationLayerObserver` routes both transports' data identically.
//!
//! ## TX publish seam
//!
//! The `next_tx` pull-seam drains application outbound items each iteration and
//! sends them through the group's transmit state (`GroupTransmit`, or the stage its
//! holder's producers share): Push (`z_put`), the queryable reply chain
//! (`Response` and `ResponseFinal`) and the liveliness `DeclareReply` are numbered
//! and framed by the walk a unicast session writes with, each gated by its TX body
//! codec (the loop's TX gate is their union).
//!
//! ## Observer staging (R311ma liveliness; R311mb queryable; R311md shared SSOT)
//!
//! [`MulticastReplyQueue`] is the no_std MCU
//! [`MulticastReplyEnqueue`]
//! backing for the shared
//! [`MulticastReplySink<Q>`](wz_session_core::multicast_reply_sink::MulticastReplySink)
//! (the wz-session-core SSOT, R311md — the TX-staging twin of `multicast_rx` /
//! `multicast_tx`). The application wraps the backing in that sink
//! (`MulticastReplySink::new(queue.clone())`) and its observer drains its staged
//! replies through the sink — liveliness interest-responses via
//! `flush_declare_replies` (R311ma) and queryable `Response` / `ResponseFinal`
//! via `flush_query_replies` (R311mb) — and the loop's `next_tx` seam drains them
//! back out via [`MulticastReplyQueue::pop`]. So a held-token declarer OR a
//! registered queryable on the MCU auto-replies to an inbound liveliness Interest
//! / Query over the group without the application hand-building the reply items.
//! The `ResponseSink` / `DeclareReplySink` construction lives ONCE in the shared
//! sink (not duplicated AP/MCU; per the R311lq segregation it stubs no
//! `LivelinessGetPrune` — connectionless multicast has no reconnect cache).
//!
//! ## Fragment RX/TX (R311mf — the AP R311kn/R311ko arms, ported)
//!
//! Under `reassembly` the RX path reassembles inbound `T_MID_FRAGMENT` chains
//! through the shared fragment ingest (per-peer SN gate ->
//! per-(slot, channel) chain -> the completed message's records lent as a
//! whole Frame's are), aborts a channel's chain on an
//! out-of-order Frame, and aborts a departing/evicted peer's chains before its
//! slot recycles — identical to the AP loop. Under `transport-fragmentation`
//! (which implies `reassembly`) the transmit state's walk cuts an oversize message
//! into a fragment chain, as it does a unicast session's, so the `next_tx` drain
//! sends the fragments with no loop change. Off both features, Fragment tails drop
//! (pico's "fragmentation deactivated" behaviour) and the TX seam sends whole Frames.
//!
//! ## Stop (R2375)
//!
//! Two ways out, and `run_multicast_session_with_shutdown` is the second:
//! the `max_iters` budget ([`MulticastOutcome::IterationLimit`]), or the caller
//! asking for a graceful `multicast.stop` — the §3.1 Running -> Stopped event
//! ([`MulticastOutcome::Stopped`]). The stop arm multicasts the departing Close
//! (`encode_multicast_close`, the SAME datagram the AP loop sends since
//! R311y782) BEFORE driving the transition, so a group peer frees this member
//! now rather than holding a stale entry until its lease expires.
//!
//! The signal is a `FnMut() -> bool` POLLED once per iteration, not a channel
//! awaited on: the AP twin's `tokio::sync::watch::Receiver` has no `no_std`
//! analogue, and a busy-poll loop has no suspension point to be woken at. A
//! predicate composes with whatever the deploy already has — an ISR-set
//! [`AtomicBool`](core::sync::atomic::AtomicBool), an application `Cell`, a
//! countdown. `run_multicast_session` is that same body with a predicate that
//! never fires.
//!
//! ## Link loss (R2390)
//!
//! The third way out, and until R2390 this loop had no way to reach it: the
//! header here said "the MCU poll loop has no link-loss event (a silent group
//! is an empty receive), so it returns only `Stopped` / `IterationLimit`".
//! The first half of that stays TRUE and is why the answer is not the RX path —
//! a receive that finds nothing is what a quiet group looks like, so no amount
//! of reading it separates a silent group from a dead interface.
//!
//! The CARRIER separates them. lwIP's port contract is that the MAC/PHY driver
//! calls `netif_set_link_up` / `netif_set_link_down` on a carrier change, and
//! `LwipLink::any_link_is_up` reads the `NETIF_FLAG_LINK_UP` bit that writes.
//! Polled once per iteration beside the stop signal ([`GroupTransport::carrier_up`]),
//! it drives §3.1 Running -> Stopped through `notify_link_lost` and returns
//! [`MulticastOutcome::LinkLost`] — the same terminal the AP twin reaches from
//! a socket recv error, off a real stack event rather than a signal the host
//! supplies.
//!
//! It is a READ, not a predicate parameter: a `FnMut() -> bool` would have made
//! the arm reachable only for a deploy that already knew its link state and
//! bothered to say so, and every shipped MCU host in this tree would have
//! passed `|| false` — an arm with a witness and no user.

// `Rc` backs the heap reply queue; the session task is generic over what carries
// the group, so a build without a reply variant names it nowhere.
#[cfg(all(
    not(feature = "session-slot"),
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
use alloc::rc::Rc;
#[cfg(not(feature = "session-slot"))]
use core::mem::MaybeUninit;
pub use wz_runtime_coop::group_transport::GroupTransport;
use wz_session_core::multicast_stats::MulticastStatsRecorder;
#[cfg(feature = "transport-stats")]
use wz_session_core::stats::TransportStats;

#[cfg(feature = "reassembly")]
use wz_runtime_coop::reassembly_rx::{mcu_reassembly, CoopReassembly};
use wz_runtime_coop::{
    yield_now, ClockSource, CoopLocalJoinHandle, CoopLocalSet, CoopRuntime, CoopTime,
};
use wz_runtime_core::TimeSource;
use wz_session_core::driver_loop::IterationEvent;
#[cfg(not(feature = "reassembly"))]
use wz_session_core::group_step::NoChains;
use wz_session_core::group_step::{GroupHost, GroupStep, StepInput, StepParts};
use wz_session_core::link::LostCause;
#[cfg(not(feature = "session-slot"))]
use wz_session_core::multicast_dispatch::MulticastConfig;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::multicast_dispatch::TablePlace;
use wz_session_core::multicast_dispatch::{MulticastDispatcher, TableRef};
use wz_session_core::multicast_params::{MulticastDriveConfig, MulticastOutcome, MulticastParams};
use wz_session_core::policy::SessionPolicy;
// R311mf/R311mh — multicast Fragment RX reassembly: the pump owns only the Router
// (mcu_reassembly over the SCE buffer-pool, the same one run_session drives), which the session
// core's one step body walks a member's chains in. Without `reassembly` the step drops Fragment
// tails (pico's "fragmentation deactivated"). transport-fragmentation implies reassembly, so a
// fragmenting-TX node auto-reassembles inbound.
use wz_session_core::driver_loop::EventSink;
#[cfg(feature = "reassembly")]
use wz_session_core::multicast_rx::GroupResume;
// `MulticastTxOffer` is the unconditional pull-seam item type of the build's profile (an owned
// message on the heap, a borrowed `Put` with no allocator, nothing without a TX body codec), and
// `multicast_tx_offer_encoded` hands it to the group's transmit state either way.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "liveliness-token"
))]
use wz_session_core::multicast_tx::multicast_tx_offer_encoded;
use wz_session_core::multicast_tx::MulticastTxOffer;
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
use wz_session_core::owned_send::OwnedSend;
// R311ma/R311mb/R311md — the no_std multicast reply backing (MulticastReplyQueue,
// below): the observer drains its staged replies through the shared generic
// wz_session_core::multicast_reply_sink::MulticastReplySink<MulticastReplyQueue>,
// which constructs each owned reply and calls this backing's
// MulticastReplyEnqueue::enqueue (push_back); the loop's next_tx seam drains them
// back out via pop(). Backed by alloc (Rc<RefCell<VecDeque>>) rather than a tokio
// mpsc, because the busy-poll loop is single-task (no cross-thread Send). R311md
// folded the ResponseSink / DeclareReplySink construction into the shared sink,
// so this crate names no wz_codecs type and provides ONLY the enqueue backing.
#[cfg(all(
    not(feature = "session-slot"),
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
use alloc::collections::VecDeque;
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
use core::cell::RefCell;
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
use wz_session_core::limits::{MaxMulticastRepliesHeld, SessionLimits};

/// The count `quota` admits at most, `usize::MAX` where it is no bound, the word an unbounded
/// quota is held as.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
const fn quota_count(quota: wz_session_core::limit_binding::Quota) -> usize {
    match quota.most() {
        Some(most) => most,
        None => usize::MAX,
    }
}
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
use wz_session_core::multicast_reply_sink::MulticastReplyEnqueue;

// A group's transmit state with its reply quota, its drops and its JOIN, one body in every profile.
// Total functions in release code (docs/c-abi-architecture.md, P6), as in the session core.
#[cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::arithmetic_side_effects
    )
)]
mod tx_state;
pub use tx_state::{GroupTxAnswers, GroupTxCore, GroupTxCounts, GroupTxPace};
// The stage a host's producers push onto framed and numbered, as the tokio engine's producers push
// onto its group's pipeline: the heap profile's, the transmit state shared with the group's face.
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
#[cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::arithmetic_side_effects
    )
)]
mod stage;
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
pub use stage::{GroupLink, GroupLinkCell, GroupSender, GroupTxStage, HeldDriver};
// A group's send socket as the driver of the link its transmit state sends on: reached through the
// link the group's face shares, or through the transport its holder lends for a call.
mod driver;
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
pub use driver::GroupDriver;
#[cfg(feature = "alloc")]
pub use driver::HeapBytes;
pub use driver::{
    FixedBytes, GroupLinkDriver, GroupPort, GroupSlots, HeldFrame, LentPort, FIXED_DATAGRAM_BYTES,
    FIXED_TX_BYTES,
};
// The transmit state a group's pump keeps by value, the socket lent to its driver for each send.
mod lent_tx;
#[cfg(feature = "session-slot")]
pub use lent_tx::TransmitPlace;
pub use lent_tx::{AtOnce, GroupTransmit, LentCore, LentDriver, LentRuntime, LentSink, LentStore};
// What a group's holder and its session share, made as one value the holder places where the group
// is joined.
mod shared;
pub use shared::{GroupShared, JoinCells};

/// R311ma/R311mb/R311md — the no_std multicast reply backing: the MCU
/// [`MulticastReplyEnqueue`] provider for the shared generic
/// [`MulticastReplySink`](wz_session_core::multicast_reply_sink::MulticastReplySink).
/// An application's observer drains its staged interest / query responses through
/// `MulticastReplySink::new(queue.clone())` — the `on_event` closure drives
/// `ApplicationLayerObserver::flush_declare_replies` (liveliness, where the session core's
/// `interest-answer` is on; the group transport does not bring it) and/or
/// [`flush_query_replies`](wz_session_core::observer::ApplicationLayerObserver::flush_query_replies)
/// (queryable) with that sink; the sink constructs each owned reply ([`OwnedSend`]) and
/// calls this backing's [`MulticastReplyEnqueue::enqueue`], and the loop's
/// `next_tx` seam drains them back out via [`Self::pop`], sending each through
/// the group's transmit state.
///
/// Backed by an `Rc<RefCell<..>>` around a `VecDeque`, not the AP's tokio mpsc:
/// the busy-poll loop is single-task, so the sink (which pushes) and `next_tx`
/// (which pops) run at different points of the SAME iteration on one thread — no
/// cross-thread `Send`, an `Rc<RefCell>` is the single-task analogue of the
/// channel. `Clone` shares the backing store (and the drop count) between the
/// sink clone and the loop's `pop` end.
///
/// It holds at most `MAX_MULTICAST_REPLIES` replies, the bound the fixed form
/// below is sized by, as the creator of the session states it
/// ([`with_limits`](Self::with_limits)): a peer that asks faster than the loop answers would
/// otherwise grow the heap for as long as it kept asking. A reply is what comes
/// in through [`MulticastReplyEnqueue::enqueue`] (what the sink stages for a
/// peer's interest or query, and what a group answers a member's ask with), and
/// it holds its slot until it is drained. The reply past the bound is dropped
/// (which frees what the sink built) and counted in [`dropped`](Self::dropped),
/// as the fixed form does: multicast to a group is best effort, and a querier
/// whose reply never comes asks again or times out.
/// The storage grows on demand up to the bound and is not reserved up front.
///
/// R311md: the `ResponseSink` / `DeclareReplySink` construction (which
/// owned message, the `build_*_reply` + `Box::new`) moved to the shared
/// [`MulticastReplySink<Q>`](wz_session_core::multicast_reply_sink::MulticastReplySink)
/// SSOT, so this backing names no wz_codecs type — the wz-codecs dep R311mb added
/// here is gone, and the duplicated AP/MCU impls collapsed to one. The backing
/// exists when the build frames an owned message a group sends (the codec-push / codec-response /
/// codec-response-final / liveliness-token union): a host that puts its own Push items on the
/// group queues them here beside the replies, so what it sends leaves in the order it was asked
/// for.
///
/// The queue frames nothing and numbers nothing: its items are framed, and given their sequence
/// numbers, as the loop takes them, in the order they were queued. A host whose producers frame
/// and number their own messages against lanes bounded as the tokio engine's group pipeline is
/// pushes them onto a `GroupTxStage` instead, which bounds the replies put on it by the same
/// limit.
#[cfg(all(
    not(feature = "session-slot"),
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
#[derive(Clone, Default)]
pub struct MulticastReplyQueue {
    queue: Rc<RefCell<HeapReplies>>,
    /// The most replies the queue holds (`MAX_MULTICAST_REPLIES`): what the creator of the
    /// session resolved ([`Self::with_limits`]), the build's value for a queue made by
    /// [`Self::new`]. Every clone holds the same.
    quota: MaxMulticastRepliesHeld,
}

/// What the heap form's clones share: the queued replies and how many were
/// dropped for want of room.
#[cfg(all(
    not(feature = "session-slot"),
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
#[derive(Default)]
struct HeapReplies {
    items: VecDeque<OwnedSend>,
    dropped: u32,
}

#[cfg(all(
    not(feature = "session-slot"),
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
impl MulticastReplyQueue {
    /// A fresh empty reply queue, held to the build's `MAX_MULTICAST_REPLIES`.
    pub fn new() -> Self {
        Self::default()
    }

    /// A fresh empty reply queue, held to the `MAX_MULTICAST_REPLIES` of `limits`, the
    /// snapshot the creator of the session resolved.
    pub fn with_limits(limits: &SessionLimits) -> Self {
        Self {
            queue: Rc::default(),
            quota: limits.max_multicast_replies_held(),
        }
    }

    /// How many replies the queue holds at most: its `MAX_MULTICAST_REPLIES`, `usize::MAX`
    /// where it holds no bound.
    pub const fn capacity(&self) -> usize {
        quota_count(self.quota.get())
    }

    /// How many replies are waiting.
    pub fn len(&self) -> usize {
        self.queue.borrow().items.len()
    }

    /// Whether no reply is waiting.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many replies were dropped for want of room since the queue was made.
    pub fn dropped(&self) -> u32 {
        self.queue.borrow().dropped
    }

    /// Drain one queued reply for the loop's `next_tx` seam (FIFO order). `None`
    /// when empty — the loop then keeps serving RX + the JOIN beacon.
    pub fn pop(&self) -> Option<OwnedSend> {
        self.queue.borrow_mut().items.pop_front()
    }

    fn push(&self, item: OwnedSend) {
        let refused = {
            let mut queue = self.queue.borrow_mut();
            if self.quota.get().admits(queue.items.len().saturating_add(1)) {
                queue.items.push_back(item);
                None
            } else {
                queue.dropped = queue.dropped.saturating_add(1);
                Some(item)
            }
        };
        // Dropped once the borrow is released, so freeing what the item holds
        // never runs with the queue borrowed.
        drop(refused);
    }
}

// R311md — the single enqueue backing the shared MulticastReplySink<Q> drains
// into. The observer-drain construction (which owned message the staged reply
// becomes, the build_*_reply + Box::new) lives ONCE in
// wz_session_core::multicast_reply_sink; this backing owns only the bounded
// push onto the single-task queue (the MCU analogue of the AP backing's mpsc
// send).
#[cfg(all(
    not(feature = "session-slot"),
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
impl MulticastReplyEnqueue for MulticastReplyQueue {
    fn enqueue(&self, item: OwnedSend) {
        self.push(item);
    }

    // The queue holds owned items: a reply lent for the call is queued as its owned item, and one
    // the wire cannot carry is not queued.
    #[inline(always)]
    fn enqueue_reply(&self, reply: wz_session_core::multicast_reply_sink::MulticastReply<'_>) {
        if let Some(item) = reply.owned() {
            self.push(item);
        }
    }
}

/// Fixed-memory step S9c -- the multicast reply backing of the `session-slot`
/// profile: a queue of at most `MAX_MULTICAST_REPLIES` replies, which REFUSES the reply it
/// has no room for and COUNTS it, as the heap form above does with the same bound. The session
/// that drains it may hold it to fewer ([`limit_to`](MulticastReplyQueue::limit_to)).
///
/// Its entries are reserved once, at the session's open, in the place that lends the session's
/// other rows ([`Self::over`], an [`Arena`](wz_session_core::bounded::Arena) lend of
/// [`Self::ENTRIES`] rows), and each reply is held inline in its entry: queuing a reply and
/// draining it take nothing of the heap, and the reservation is a row of the session's memory
/// like any other table of the profile ([`Self::entries_bytes`]).
///
/// The queue is the seam between the observer that stages a reply and the loop that
/// frames and sends it, and the sender is a pump that gives the thread back
/// between iterations, so a peer that asks faster than the loop answers (a flood of
/// interests or queries on the group) would fill it for as long as it lasted. The
/// reply that does not fit is dropped (the item is dropped
/// with it, which frees what the sink built) and
/// [`dropped`](MulticastReplyQueue::dropped) says how many, the same
/// counted, typed-by-its-counter refusal every other table of the profile makes. A
/// dropped reply is the loss multicast already allows (UDP to a group is best
/// effort, and a querier whose reply never comes retries or times out), and the
/// count is what tells the deployment its declared limit is too small.
///
/// Shared by the sink that fills it (`&'static` is a [`MulticastReplyEnqueue`]) and the loop's
/// `next_tx` that drains it, the queue lying where the session's open put it:
///
/// ```text
/// let entries = arena.lend(MulticastReplyQueue::ENTRIES)?;
/// let replies: &'static MulticastReplyQueue = place(MulticastReplyQueue::over(entries));
/// let sink = MulticastReplySink::new(replies);
/// // next_tx: || replies.pop()
/// ```
///
/// Like the other tables of the profile it is `Sync` by the profile's rule (one
/// cooperative task on one core fills and drains it), with every access inside a
/// critical section.
#[cfg(all(
    feature = "session-slot",
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
pub struct MulticastReplyQueue {
    items: RefCell<
        wz_session_core::bounded::BoundedVec<
            OwnedSend,
            { wz_session_core::caps::MAX_MULTICAST_REPLIES },
            wz_session_core::bounded::Lent,
        >,
    >,
    dropped: core::cell::Cell<u32>,
    /// The most replies the queue holds (`MAX_MULTICAST_REPLIES`), never more than its entries:
    /// what the creator of the session resolved ([`Self::limit_to`]), the build's value until it
    /// does. Held in no byte where the build allows one value, which is then the storage's.
    quota: core::cell::Cell<MaxMulticastRepliesHeld>,
}

// SAFETY: the profile's rule, stated on the type: every access to `items` and
// `dropped` is made inside a critical section, so no two accesses overlap, and the
// items inside are moved in and out by value.
#[cfg(all(
    feature = "session-slot",
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
unsafe impl Sync for MulticastReplyQueue {}

#[cfg(all(
    feature = "session-slot",
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
impl MulticastReplyQueue {
    /// The entries a session's open reserves for the queue: the build's `MAX_MULTICAST_REPLIES`.
    pub const ENTRIES: usize = wz_session_core::caps::MAX_MULTICAST_REPLIES;

    /// The bytes the open reserves for [`Self::ENTRIES`] entries, as its arena lends them: what
    /// the session's statement of its memory counts for the queue. `None` past the address space.
    pub const fn entries_bytes() -> Option<usize> {
        wz_session_core::bounded::Arena::table_bytes::<OwnedSend>(Self::ENTRIES)
    }

    /// An empty queue over `entries`, the rows the session's open reserved for its replies,
    /// held to the build's `MAX_MULTICAST_REPLIES`: a reply past the entries lent, or past the
    /// quota, is refused and counted.
    pub fn over(
        entries: wz_session_core::bounded::BoundedVec<
            OwnedSend,
            { wz_session_core::caps::MAX_MULTICAST_REPLIES },
            wz_session_core::bounded::Lent,
        >,
    ) -> Self {
        Self {
            items: RefCell::new(entries),
            dropped: core::cell::Cell::new(0),
            quota: core::cell::Cell::new(SessionLimits::BUILD.max_multicast_replies_held()),
        }
    }

    /// Hold the queue to the `MAX_MULTICAST_REPLIES` of `limits`, the snapshot the creator of
    /// the session that drains it resolved: a reply past it is dropped and counted, and the
    /// replies queued are kept.
    pub fn limit_to(&self, limits: &SessionLimits) {
        let quota = limits.max_multicast_replies_held();
        wz_runtime_coop::cs::with(|_| self.quota.set(quota));
    }

    /// How many replies the queue holds at most: its `MAX_MULTICAST_REPLIES`, and no more than
    /// the entries its open reserved.
    pub fn capacity(&self) -> usize {
        wz_runtime_coop::cs::with(|_| {
            let items = self.items.borrow();
            quota_count(self.quota.get().get()).min(items.len().saturating_add(items.free_slots()))
        })
    }

    /// How many replies are waiting.
    pub fn len(&self) -> usize {
        wz_runtime_coop::cs::with(|_| self.items.borrow().len())
    }

    /// Whether no reply is waiting.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many replies were dropped for want of room since the queue was made.
    pub fn dropped(&self) -> u32 {
        wz_runtime_coop::cs::with(|_| self.dropped.get())
    }

    /// Drain one queued reply for the loop's `next_tx` seam (FIFO order). `None`
    /// when empty: the loop then keeps serving RX and the JOIN beacon.
    pub fn pop(&self) -> Option<OwnedSend> {
        wz_runtime_coop::cs::with(|_| {
            let mut items = self.items.borrow_mut();
            (!items.is_empty()).then(|| items.remove(0))
        })
    }

    fn push(&self, item: OwnedSend) {
        let refused = wz_runtime_coop::cs::with(|_| {
            let mut items = self.items.borrow_mut();
            let refused = if self.quota.get().admits(items.len().saturating_add(1)) {
                items.push(item).err().map(|full| full.0)
            } else {
                Some(item)
            };
            refused.inspect(|_| self.dropped.set(self.dropped.get().saturating_add(1)))
        });
        // Dropped outside the critical section: what the item holds is freed with it, and freeing
        // has no place in an interrupt-off window.
        drop(refused);
    }
}

/// The sink of the slot profile is built over the queue the session's open placed, so the
/// queue is shared by a reference and the reply it cannot take is counted.
#[cfg(all(
    feature = "session-slot",
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
impl MulticastReplyEnqueue for &'static MulticastReplyQueue {
    fn enqueue(&self, item: OwnedSend) {
        self.push(item);
    }

    // As the heap form's: the reply lent for the call queued as its owned item.
    #[inline(always)]
    fn enqueue_reply(&self, reply: wz_session_core::multicast_reply_sink::MulticastReply<'_>) {
        if let Some(item) = reply.owned() {
            self.push(item);
        }
    }
}

/// The slot profile's reply queue holds its entries where the session's open reserved them and
/// not in itself: the queue is the handle on that table and its counts, whatever an owned
/// message's size, and a reply queued lies in an entry of the reserved rows, taken back out by
/// value. Turned red by a queue whose entries are its own storage (a table in the queue's
/// `static`) or that boxes a reply (`pop` handing back what `push` was not given).
#[cfg(all(
    test,
    feature = "session-slot",
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    )
))]
mod slot_reply_queue_tests {
    use super::MulticastReplyQueue;
    use wz_session_core::bounded::Arena;
    use wz_session_core::owned_send::OwnedSend;

    /// A block of the arena's alignment.
    #[repr(C, align(16))]
    #[derive(Clone, Copy)]
    struct Block([u8; wz_session_core::bounded::ARENA_ALIGN]);

    /// At least `bytes` bytes on the arena's alignment, leaked: the place a test's open lends from.
    fn leaked_aligned(bytes: usize) -> (core::ptr::NonNull<u8>, usize) {
        let blocks = bytes.div_ceil(wz_session_core::bounded::ARENA_ALIGN);
        let memory: &'static mut [Block] =
            alloc::vec![Block([0; wz_session_core::bounded::ARENA_ALIGN]); blocks].leak();
        let len = core::mem::size_of_val(memory);
        (core::ptr::NonNull::from(memory).cast::<u8>(), len)
    }

    #[test]
    fn the_slot_reply_queue_holds_its_replies_in_the_entries_its_open_reserved() {
        // The queue's handle, its bookkeeping words, the drop count and the quota.
        let bookkeeping = 8 * core::mem::size_of::<usize>();
        assert!(
            core::mem::size_of::<MulticastReplyQueue>() <= bookkeeping,
            "{} bytes of queue beside its entries",
            core::mem::size_of::<MulticastReplyQueue>()
        );
        let bytes =
            MulticastReplyQueue::entries_bytes().expect("the entries fit the address space");
        assert!(
            bytes >= MulticastReplyQueue::ENTRIES * core::mem::size_of::<OwnedSend>(),
            "the reservation holds each reply inline"
        );
        let memory = leaked_aligned(bytes);
        // SAFETY: the buffer is aligned to the arena's alignment and leaked, so it outlives every
        // table lent from it, and nothing else reaches it.
        let mut arena = unsafe { Arena::over(memory.0, memory.1) };
        let entries = arena
            .lend(MulticastReplyQueue::ENTRIES)
            .expect("the arena holds the entries");
        let queue = MulticastReplyQueue::over(entries);
        assert_eq!(queue.capacity(), MulticastReplyQueue::ENTRIES);
        assert!(queue.is_empty());
    }
}

/// Drive a multicast session over `transport`: bring the dispatcher up
/// (Idle -> Running), then own the §3.1 Running concerns (periodic JOIN emit,
/// RX classify -> dispatch + the Frame data plane, lease sweep) until the
/// session leaves Running or `cfg.max_iters` is reached.
///
/// Parameters:
/// - `dispatcher` — the engine-free [`MulticastDispatcher`] (the §3.1 session
///   FSM + the §3.2 per-peer table); `MAX_PEERS` is the bounded peer-table
///   capacity.
/// - `cfg` — the shared [`MulticastDriveConfig`] (protocol `params`, the
///   `tick_ms` sweep cadence, the test-only `max_iters` budget).
/// - `policy` — the session's snapshot, which its creator resolved: what the
///   session's reassembly does with a full pool is read from it.
/// - `runtime` — the cooperative runtime pumped each tick
///   (`run_until_idle`). The loop derives its monotonic clock from `runtime`
///   directly: unlike the unicast `run_session` (which takes an
///   external clock so its epoch matches the R263 actions clock-clone), the
///   multicast loop has no actions bundle, so the runtime is its only time
///   source and a separate `clock` parameter would just be a redundant
///   re-derivation of `CoopTime::new(runtime)`.
/// - `transport` — the [`GroupTransport`] (group socket: JOIN/data TX + inbound
///   receive; the stack's input path and carrier).
/// - `on_event` — the per-iteration observer (`Poll` with the decoded
///   `FramePayload` batch the application dispatches).
/// - `next_tx` — the application TX pull-seam (R311ly; variant-complete R311lz):
///   each iteration the loop drains pending outbound items ([`MulticastTxOffer`]
///   — a `z_put` Push, a queryable `Response` / `ResponseFinal`, or a liveliness
///   `DeclareReply`) and sends each through the group's transmit state
///   before the pump, so the datagrams ride the same `run_until_idle` as the
///   JOIN beacon. The MCU mirror of the AP loop's `outbound` mpsc receiver; the
///   busy-poll loop pulls rather than `select!`s. Without a TX body codec the
///   item is uninhabited and the seam is inert (a publish-free / RX-only node
///   passes `|| None`).
#[cfg(not(feature = "session-slot"))]
pub fn run_multicast_session<'g, C, T, F, G, const MAX_PEERS: usize>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS>,
    cfg: MulticastDriveConfig<'_>,
    policy: &SessionPolicy,
    runtime: &CoopRuntime<C>,
    transport: &mut T,
    on_event: F,
    next_tx: G,
) -> MulticastOutcome
where
    C: ClockSource,
    T: GroupTransport,
    F: FnMut(IterationEvent<'_, '_>),
    G: FnMut() -> Option<MulticastTxOffer<'g>>,
{
    run_multicast_session_inner(
        dispatcher, cfg, policy, runtime, transport, on_event, next_tx, None,
    )
}

/// R2375 — `run_multicast_session` plus the GRACEFUL STOP signal: the §3.1
/// `multicast.stop` event (Running -> Stopped), which the MCU loop had no way
/// in for until this round.
///
/// `should_stop` is polled once at the top of every iteration; the first `true`
/// multicasts the departing Close, drives the transition (which clears the peer
/// table) and returns [`MulticastOutcome::Stopped`]. A predicate rather than a
/// channel because this loop is `no_std` and single-task: the AP twin's
/// `tokio::sync::watch::Receiver` has no MCU analogue, while a closure composes
/// with whatever the deploy already has — an ISR-set
/// [`AtomicBool`](core::sync::atomic::AtomicBool), a `Cell` the application
/// writes, a countdown. It is polled, not awaited, because the busy-poll loop
/// has no suspension point to wake from.
///
/// The AP twin additionally treats a CLOSED channel as a stop, which makes its
/// handle an RAII shutdown. There is no analogue here and none is missing: a
/// predicate cannot be "dropped" while the loop still holds it, so the only way
/// to ask is to answer `true`.
///
/// Every other parameter is `run_multicast_session`'s, unchanged — that entry
/// point is this one with a predicate that never fires, and both run ONE body.
#[allow(clippy::too_many_arguments)]
#[cfg(not(feature = "session-slot"))]
pub fn run_multicast_session_with_shutdown<'g, C, T, F, G, H, const MAX_PEERS: usize>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS>,
    cfg: MulticastDriveConfig<'_>,
    policy: &SessionPolicy,
    runtime: &CoopRuntime<C>,
    transport: &mut T,
    on_event: F,
    next_tx: G,
    mut should_stop: H,
) -> MulticastOutcome
where
    C: ClockSource,
    T: GroupTransport,
    F: FnMut(IterationEvent<'_, '_>),
    G: FnMut() -> Option<MulticastTxOffer<'g>>,
    H: FnMut() -> bool,
{
    run_multicast_session_inner(
        dispatcher,
        cfg,
        policy,
        runtime,
        transport,
        on_event,
        next_tx,
        Some(&mut should_stop),
    )
}

/// R2561 — `run_multicast_session_with_shutdown` that RE-JOINS the group
/// after a lost carrier instead of ending the face for the life of the process.
///
/// # What was missing
///
/// The loop above has been able to DETECT a carrier drop since R2390 — it polls
/// [`GroupTransport::carrier_up`] and returns [`MulticastOutcome::LinkLost`] — and
/// nothing acted on it. An interface going down and coming back, the ordinary
/// case this exists for, ended the MCU face permanently. The AP twin got its
/// re-join at R2376; this profile did not, and R2560 measured that no
/// `rejoin` / `rebind` / `reopen` structure existed anywhere in
/// `wz-session-lwip`, `wz-runtime-coop` or `wz-link-lwip`.
///
/// # Why a dispatcher FACTORY and not a `&mut` one
///
/// A re-join needs a FRESH dispatcher, and this is not a workaround for the
/// FSM — it is what the AP twin already does, for a reason that is about the
/// data rather than the state machine:
/// `crates/wz-runtime-tokio/src/multicast_glue.rs` @ `// A FRESH dispatcher per join — see the egress twin: the peer table`
/// says the old peer table "describes members reached over the link that just
/// died". Carrying it across an outage would re-admit peers nobody has heard
/// from on the new link.
///
/// ⚠ IT IS ALSO WHAT MAKES THE RE-JOIN WORK AT ALL, and the first draft of this
/// function got that wrong by reusing one dispatcher. MEASURED: with the socket
/// genuinely re-bound and the carrier back, the second run returned
/// [`MulticastOutcome::Stopped`] immediately, because the loop's first act is
/// `session_state() != Running` and `notify_link_lost` had driven the FSM into
/// `Stopped` — a `<final>` in `sources/session/session_fsm_multicast.scxml`,
/// which cannot carry an outgoing transition. That reading invites adding a
/// resume edge to the statechart and regenerating. The AP twin shows the answer
/// was already settled one crate away: do not resume a session that is over,
/// start a new one. A fresh dispatcher enters at `Running` and needs no edge.
///
/// # Why the transport is taken BY VALUE, and why the drop is explicit
///
/// This is the one part that is not a matter of taste. The transport
/// owns its socket, and lwIP refuses a second bind to a live port:
/// `vendor/lwip/src/core/udp.c` @ `/* port matches that of PCB in list and REUSEADDR not set -> reject */`
/// returns `ERR_USE` unless every PCB on that port sets `SOF_REUSEADDR`, which
/// `wz_link_lwip::LwipUdpSocket::bind` (and `bind_in`) never does. So the tempting shape —
/// hand this function a `&mut` and assign `*transport = rebind()?` — is not merely
/// untidy, it CANNOT WORK: Rust evaluates the new bind while the old PCB is
/// still installed. Taking the transport by value lets the `drop` happen before
/// the re-bind, in that order, visibly. (The finite `MEMP_NUM_UDP_PCB` pool
/// gives the same answer a second way: a transient double occupancy is a
/// `PcbExhausted` risk on a device sized for one.)
///
/// # Why the wait is a poll and not a sleep
///
/// The AP twin races its backoff against a `watch::Receiver` in `select!`. This
/// profile has no suspension point and takes its stop as a PREDICATE, so the
/// wait is a DEADLINE polled beside `should_stop` — the same idiom the pump uses
/// for its beacon and its members' lease (`MulticastPump::next_due_us`). A stop during an
/// outage is therefore observed on the next poll rather than one backoff later,
/// which is the property the AP's `select!` buys and this loop gets from its
/// shape. `run_until_idle` is pumped inside the wait for the same reason the
/// drive loop pumps it: a cooperative executor whose other tasks stop running
/// while one face waits out an outage is a worse failure than the outage.
///
/// # The delay is CONSTANT, and that is the parity answer here
///
/// Not an oversight and not the AP's schedule. The AP faces grow their backoff
/// (zenoh's 1000/4000/x2) because a router holding a group face on a flapping
/// NIC would retry at 1 Hz for the length of the outage. This profile's parity
/// target is pico, whose multicast lease failure arms the same reopen task its
/// unicast failure does and re-arms FLAT:
/// `vendor/zenoh-pico/src/net/session.c` @ `return _z_fut_fn_result_wake_up_after(1000);`.
/// A constant delay is what the upstream this loop mirrors actually does.
///
/// Returns the ORIGINAL loss when the host stops the face while it is down, or
/// when `rebind` gives up by answering `None` — never a re-join it did not make.
///
/// ⚠ `rejoin_delay_ms` is bounded by the CLOCK ADVANCING, because the wait is a
/// poll rather than a sleep. A caller whose [`ClockSource`] does not advance —
/// the `FrozenClock` the tests use — must pass `0`, or the wait
/// never reaches its deadline. That is a property of polling, not a defect to
/// paper over with a spin count: on a device the clock is what moves, and a
/// deadline that never arrives is a stopped clock the face cannot fix.
#[allow(clippy::too_many_arguments)]
#[cfg(not(feature = "session-slot"))]
pub fn run_multicast_session_rejoining<'g, C, T, F, G, H, B, D, const MAX_PEERS: usize>(
    mut new_dispatcher: D,
    cfg: MulticastDriveConfig<'_>,
    policy: &SessionPolicy,
    runtime: &CoopRuntime<C>,
    transport: T,
    mut on_event: F,
    mut next_tx: G,
    mut should_stop: H,
    mut rebind: B,
    rejoin_delay_ms: u64,
) -> MulticastOutcome
where
    C: ClockSource,
    T: GroupTransport,
    F: FnMut(IterationEvent<'_, '_>),
    G: FnMut() -> Option<MulticastTxOffer<'g>>,
    H: FnMut() -> bool,
    B: FnMut() -> Option<T>,
    D: FnMut() -> MulticastDispatcher<MAX_PEERS>,
{
    // `MulticastDriveConfig` is neither `Copy` nor `Clone` and is consumed by
    // each run, so its three fields are lifted out once rather than deriving
    // `Copy` on a shared type for one caller's convenience.
    let params = cfg.params;
    let tick_ms = cfg.tick_ms;
    let max_iters = cfg.max_iters;
    let clock = CoopTime::new(runtime);
    let mut transport = transport;
    loop {
        // A FRESH dispatcher per join, mirroring the AP twin: the previous peer
        // table describes members reached over the link that just died, and the
        // previous session FSM is in its `<final>` state.
        let mut dispatcher = new_dispatcher();
        let outcome = run_multicast_session_with_shutdown(
            &mut dispatcher,
            MulticastDriveConfig {
                params,
                tick_ms,
                max_iters,
            },
            policy,
            runtime,
            &mut transport,
            &mut on_event,
            &mut next_tx,
            &mut should_stop,
        );
        if !outcome.warrants_rejoin() {
            return outcome;
        }
        // The session's `release_multicast_link` closed the transport, which
        // gave an owned socket back; the spent transport goes too, BEFORE the
        // port is asked for again — see the doc above.
        drop(transport);
        let deadline = clock.now_monotonic_ms().saturating_add(rejoin_delay_ms);
        while clock.now_monotonic_ms() < deadline {
            if should_stop() {
                return outcome;
            }
            runtime.run_until_idle();
        }
        match rebind() {
            Some(fresh) => transport = fresh,
            None => return outcome,
        }
    }
}

/// The one drive loop both entry points above run. `should_stop` is the only
/// thing that varies between them, and it is an `Option` rather than two copies
/// of the body — the same call the AP twin made when its shutdown door landed
/// (`multicast_glue::drive_multicast_session_inner`): a duplicated busy-poll
/// would drift at the first arm anyone touches.
///
/// `&mut dyn FnMut` rather than a fourth generic: the predicate is called once
/// per iteration against a loop whose cost is dominated by the stack's pump, and a
/// second monomorphisation of this body is ROM the MCU profile would pay for
/// nothing.
///
/// Open-debt item 900 — the body became [`MulticastPump::step`], so that the
/// same sequence can also run as a task on a [`CoopLocalSet`]
/// (`multicast_session_task`) beside other sessions. This loop drives that step
/// with the executor pass taken INLINE, at the two points this body always took
/// it, so its behaviour is unchanged.
#[allow(clippy::too_many_arguments)]
#[cfg(not(feature = "session-slot"))]
fn run_multicast_session_inner<'g, C, T, F, G, const MAX_PEERS: usize>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS>,
    cfg: MulticastDriveConfig<'_>,
    policy: &SessionPolicy,
    runtime: &CoopRuntime<C>,
    transport: &mut T,
    mut on_event: F,
    mut next_tx: G,
    mut should_stop: Option<&mut dyn FnMut() -> bool>,
) -> MulticastOutcome
where
    C: ClockSource,
    T: GroupTransport,
    F: FnMut(IterationEvent<'_, '_>),
    G: FnMut() -> Option<MulticastTxOffer<'g>>,
{
    let mut pump = MulticastPump::with_pass(
        TableRef::of(dispatcher),
        cfg,
        policy,
        runtime,
        transport,
        ExecutorPass::Inline,
    );
    loop {
        if let Some(outcome) = pump.step(&mut on_event, &mut next_tx, should_stop.as_deref_mut()) {
            return outcome;
        }
    }
}

/// Who takes the cooperative executor's pass while a [`MulticastPump`] runs.
///
/// The unicast twin (`wz_runtime_coop::session_drive::SessionPump`) answers
/// this by never pumping in its step and letting each driver pump once per
/// iteration. This loop cannot simply copy that, because its synchronous form
/// has always taken the pass in the MIDDLE of an iteration (after the TX drain,
/// before the RX read) and after the departing Close; moving it would reorder
/// what the frozen-clock lanes pin. So the position stays where it was and only
/// WHETHER it is taken depends on the driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExecutorPass {
    /// The loop owns the thread (`run_multicast_session` and its siblings):
    /// nothing else drives the runtime, so the step takes the pass itself.
    #[cfg(not(feature = "session-slot"))]
    Inline,
    /// The session is a task inside a [`CoopLocalSet`], which drives the
    /// runtime before it polls its tasks. Pumping from inside the task would
    /// have the session drive the pool that is polling it.
    Hosted,
}

impl ExecutorPass {
    /// Whether the step takes the executor's pass itself.
    fn inline(self) -> bool {
        #[cfg(not(feature = "session-slot"))]
        {
            self == Self::Inline
        }
        #[cfg(feature = "session-slot")]
        {
            let _ = self;
            false
        }
    }
}

/// How a pump keeps its own transmit state: on the heap form in memory of the heap, where
/// `GroupTransmit::new` puts its driver, so that a pump sending through its holder's stage
/// instead (as every pump of the C ABI's group does) carries a pointer, not the whole state.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
type OwnTransmit<C> = alloc::boxed::Box<GroupTransmit<C>>;

/// See the heap form: the fixed-memory profile has no heap and no shared stage, so the pump keeps
/// its own state by value.
#[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
type OwnTransmit<C> = GroupTransmit<C>;

/// The transmit state a pump sends through: its own, or the one its holder's producers share.
/// Either is the group's `GroupTx`; the pump frames nothing itself.
// Where the pump keeps its own state by value (`OwnTransmit`: no heap, or the fixed-memory
// profile), the state is the large variant and `Unmade` carries nothing; clippy weighs that as a
// large difference. The pump holds `Own` for its whole life (`Unmade` is a session lost at its
// open), and boxing the state would put it on a heap those builds do not have.
#[cfg_attr(
    not(all(feature = "alloc", not(feature = "session-slot"))),
    allow(clippy::large_enum_variant)
)]
enum PumpTx<C: ClockSource> {
    /// The pump's own (`OwnTransmit`), the pump's transport lent to its driver for each call
    /// that sends.
    Own(OwnTransmit<C>),
    /// The stage the holder's producers send through too (`GroupTxStage::answers`), whose driver
    /// reaches the transport the group's face shares. The holder places the stage where it keeps
    /// the group's row, for as long as the program runs it, so the pump borrows nothing of it.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "codec-push"
    ))]
    Shared(&'static dyn GroupTxAnswers),
    /// None could be made: the heap refused the driver's buffers or its cell, or the place of
    /// fixed size held another's. The session is lost at its open, before it sends anything.
    Unmade,
}

impl<C: ClockSource> PumpTx<C> {
    /// The pump's own transmit state, framed by the datagram of `transport`.
    #[cfg(not(feature = "session-slot"))]
    fn own<T: GroupTransport>(params: &MulticastParams, transport: &T) -> Self {
        // The driver is placed on a gate of a table of its own, which a heap that cannot make it
        // leaves the pump without.
        let Some(gates) = wz_runtime_coop::gates::new_gates() else {
            return Self::Unmade;
        };
        let own = GroupTransmit::new(params, transport.frame_budget(), &params.limits, &gates);
        // The state goes on the heap its driver went to; a heap that refuses it leaves none, as
        // one that refuses the driver does.
        #[cfg(feature = "alloc")]
        let own = own.and_then(|own| wz_runtime_coop::kept::try_box(own).ok());
        own.map_or(Self::Unmade, Self::Own)
    }

    /// [`Self::own`] with its driver in `place`.
    #[cfg(feature = "session-slot")]
    fn placed<T: GroupTransport>(
        place: &'static TransmitPlace,
        params: &MulticastParams,
        transport: &T,
    ) -> Self {
        GroupTransmit::placed(place, params, transport.frame_budget(), &params.limits)
            .map_or(Self::Unmade, Self::Own)
    }

    /// Whether a transmit state was made.
    fn made(&self) -> bool {
        !matches!(self, Self::Unmade)
    }

    /// Offer the frame the driver holds to the socket again: whether it is still refused.
    fn offer_held<T: GroupTransport>(&self, transport: &mut T) -> bool {
        match self {
            Self::Own(own) => own.offer_held(transport),
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "codec-push"
            ))]
            Self::Shared(stage) => stage.offer_held(),
            Self::Unmade => false,
        }
    }

    /// Whether the driver holds a frame the socket refused.
    fn holds(&self) -> bool {
        match self {
            Self::Own(own) => own.holds(),
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "codec-push"
            ))]
            Self::Shared(stage) => stage.holds(),
            Self::Unmade => false,
        }
    }

    /// How many frames a send the stack failed lost, and how many of what was sent at once were
    /// dropped before they took a number.
    fn lost(&self) -> u32 {
        match self {
            Self::Own(own) => own.lost().saturating_add(own.dropped()),
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "codec-push"
            ))]
            Self::Shared(stage) => stage.lost().saturating_add(stage.dropped()),
            Self::Unmade => 0,
        }
    }

    /// The counters the group's sends and receives are counted into.
    #[cfg(feature = "transport-stats")]
    fn stats(&self) -> Option<&TransportStats> {
        match self {
            Self::Own(own) => Some(own.stats()),
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "codec-push"
            ))]
            Self::Shared(stage) => Some(stage.stats()),
            Self::Unmade => None,
        }
    }

    /// Send the group's JOIN on `transport` by the stack's send, which leaves whatever room the
    /// socket has, advertising the numbers the walk handed over and on the lane of a held frame
    /// that frame's own, and counted where the build counts.
    fn beacon<T: GroupTransport>(&self, transport: &mut T) {
        match self {
            Self::Own(own) => {
                let _ = own.beacon(transport);
            }
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "codec-push"
            ))]
            Self::Shared(stage) => {
                stage.write_join(&mut |join| {
                    transport.send_to_group(join);
                    #[cfg(feature = "transport-stats")]
                    stage.stats().datagram_sent(join.len(), 1);
                    true
                });
            }
            Self::Unmade => {}
        }
    }

    /// Hand every conduit's open frame to the socket, keeping the batch window open.
    #[cfg(feature = "transport-batching")]
    fn batch_flush<T: GroupTransport>(&self, transport: &mut T) {
        match self {
            Self::Own(own) => own.batch_flush(transport),
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "codec-push"
            ))]
            Self::Shared(stage) => stage.batch_flush(),
            Self::Unmade => {}
        }
    }

    /// Send what `next_tx` yields at once, pulled while the state has a reply slot for it: what
    /// stays on the seam waits for a later step.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    fn drain<'g, T, G>(&self, transport: &mut T, next_tx: &mut G)
    where
        T: GroupTransport,
        G: FnMut() -> Option<MulticastTxOffer<'g>>,
    {
        match self {
            Self::Own(own) => own.lend(transport, |state| pull(state, next_tx)),
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "codec-push"
            ))]
            Self::Shared(stage) => pull(&**stage, next_tx),
            Self::Unmade => {}
        }
    }
}

/// Send what `next_tx` yields through `state` at once while it has a reply slot. Each offer is
/// handed on lent, so the encoders of an owned message are compiled with this seam, and with none
/// for a seam that yields nothing.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "liveliness-token"
))]
fn pull<'g, G: FnMut() -> Option<MulticastTxOffer<'g>>>(
    state: &dyn GroupTxAnswers,
    next_tx: &mut G,
) {
    while state.has_reply_slot() {
        let Some(offer) = next_tx() else {
            break;
        };
        let _ = multicast_tx_offer_encoded(&offer, |message| state.admit_reply(message));
    }
}

/// Where the walk of a datagram the transport keeps stopped: a build that reassembles walks one
/// on from where it stopped, one that does not walks each whole.
#[cfg(feature = "reassembly")]
type PumpResume = GroupResume;
/// See the reassembling form.
#[cfg(not(feature = "reassembly"))]
type PumpResume = core::convert::Infallible;

/// What the session core's one step body keeps for the pump between its steps, its due in a word
/// of its own.
type PumpStep = GroupStep<core::cell::Cell<u64>, PumpResume>;

/// A group's transport as the session core's one step body uses it.
struct PumpLink<'a, T>(&'a mut T);

impl<T: GroupTransport> wz_session_core::group_step::GroupLink for PumpLink<'_, T> {
    fn open(&mut self) -> bool {
        self.0.open()
    }

    fn close(&mut self) {
        self.0.close();
    }

    fn service(&self) {
        self.0.service();
    }

    fn carrier_up(&self) -> bool {
        self.0.carrier_up()
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        self.0.send_to_group(datagram);
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], core::net::SocketAddr)) -> bool {
        self.0.recv_with(f)
    }

    fn keeps_input(&self) -> bool {
        self.0.keeps_input()
    }

    fn keep(&mut self) {
        self.0.keep();
    }
}

/// The pump as the host of the one step body: its transmit state, which offers the frame the
/// socket refused, writes the beacon and sends what the pull seam yields; the executor's pass,
/// taken where the synchronous loop took it; and the test budget.
struct PumpHost<'h, 'a, C: ClockSource, G: ?Sized> {
    tx: &'h PumpTx<C>,
    /// The pull seam, of the type the step was handed.
    next_tx: &'h mut G,
    pass: ExecutorPass,
    runtime: &'a CoopRuntime<C>,
    iter: &'h mut usize,
    max_iters: Option<usize>,
}

impl<'g, C, T, G> GroupHost<PumpLink<'_, T>> for PumpHost<'_, '_, C, G>
where
    C: ClockSource,
    T: GroupTransport,
    G: FnMut() -> Option<MulticastTxOffer<'g>> + ?Sized,
{
    fn offer_held<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        link: &mut PumpLink<'_, T>,
        _stats: &R,
    ) -> bool {
        self.tx.offer_held(&mut *link.0)
    }

    // The beacon advertises the numbers the transmit state handed its driver, on the lane of a
    // frame the driver holds that frame's own, so a member that reads it still takes the frame
    // when it leaves; it is written into an array on the stack, so it takes nothing from an
    // allocator on either profile.
    fn write_join<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        link: &mut PumpLink<'_, T>,
        _params: &MulticastParams,
        _stats: &R,
    ) {
        self.tx.beacon(&mut *link.0);
    }

    // What the pull seam yields is sent at once while the transmit state has a reply slot for it;
    // what stays on the seam waits for a later step. With no TX body codec the offer is
    // uninhabited and nothing is pulled.
    fn drain<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        link: &mut PumpLink<'_, T>,
        _full: bool,
        _stats: &R,
    ) {
        #[cfg(any(
            feature = "codec-push",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "liveliness-token"
        ))]
        self.tx.drain(&mut *link.0, &mut self.next_tx);
        #[cfg(not(any(
            feature = "codec-push",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "liveliness-token"
        )))]
        let _ = (link, &self.next_tx);
    }

    // A batch window's open frames and a frame the socket refused leave ahead of the Close, as
    // zenoh-pico sends its batch before a transport message
    // (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_t_msg_inner(`).
    fn flush_before_close<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        link: &mut PumpLink<'_, T>,
        _stats: &R,
    ) {
        #[cfg(feature = "transport-batching")]
        self.tx.batch_flush(&mut *link.0);
        let _ = self.tx.offer_held(&mut *link.0);
    }

    fn pass(&mut self) {
        if self.pass.inline() {
            self.runtime.run_until_idle();
        }
    }

    fn spent(&mut self) -> bool {
        let Some(limit) = self.max_iters else {
            return false;
        };
        if *self.iter >= limit {
            return true;
        }
        *self.iter = self.iter.saturating_add(1);
        false
    }
}

/// One MCU multicast session, ready to be advanced one iteration at a time.
///
/// Open-debt item 900 — one program holding SEVERAL sessions (a client session
/// towards a router plus this group session) needs every session to give the
/// thread back between iterations. `run_multicast_session` never did: it is a
/// loop that returns only when the session ends, and while it ran, a unicast
/// session spawned on a [`CoopLocalSet`] was never polled, because the loop
/// pumped the runtime's shared pool and not the local set. The step below is
/// that loop's body, unchanged, and the two drivers share it: the synchronous
/// loop, and `multicast_session_task`, the `!Send` future a local set hosts.
///
/// `Self::new` builds the HOSTED form: its step does not pump the executor,
/// so a caller that drives it by hand owns that pass, as with the unicast
/// `SessionPump`.
pub struct MulticastPump<'a, C: ClockSource, T: GroupTransport, const MAX_PEERS: usize> {
    /// The group's member table, read while the walk hands its records out and changed only
    /// between two hand-outs ([`TableRef`]).
    dispatcher: TableRef<'a, MAX_PEERS>,
    params: &'a MulticastParams,
    tick_ms: u64,
    max_iters: Option<usize>,
    runtime: &'a CoopRuntime<C>,
    clock: CoopTime<C>,
    transport: &'a mut T,
    pass: ExecutorPass,
    // The group's transmit state: what the pull seam yields is sent through it, its driver holds
    // what the socket refused, and its numbers are what the JOIN advertises.
    tx: PumpTx<C>,
    // What the session core's one step body keeps between steps (`GroupStep`): when the last JOIN
    // left, the group's one due on the clock's epoch, where the walk of a datagram the transport
    // keeps stopped, and whether the last reads ended on their bound. `None` where no transmit
    // state was made, which leaves the session unopened.
    step: Option<PumpStep>,
    // The instant of the last step, which a frame the driver still holds is offered again a
    // `tick_ms` after.
    stepped_ms: u64,
    iter: usize,
    // No transmit state was made, so the session was never opened: the first step reports the
    // loss.
    lost_at_open: bool,
    // R311mf — the per-(slot, channel) reassembly Router for inbound multicast
    // Fragment chains, dimensioned to the MCU pool (mcu_reassembly =
    // ReassemblyDispatcher<4, 4096>, the same Router run_session owns). Only
    // built when `reassembly` is on; otherwise the Fragment arm is a drop.
    #[cfg(feature = "reassembly")]
    reasm: CoopReassembly,
    // The cells of the join whose meter the transport messages the group receives are spaced on;
    // `None` for a holder that keeps none.
    #[cfg(all(feature = "resource-snapshot", not(feature = "session-slot")))]
    meter: Option<GroupShared<'a>>,
}

impl<'a, C: ClockSource, T: GroupTransport, const MAX_PEERS: usize>
    MulticastPump<'a, C, T, MAX_PEERS>
{
    /// Bring the dispatcher up (Idle -> LinkOpening, whose `open_multicast_link`
    /// opens `transport` as the session's link, -> Running) and arm the JOIN and
    /// sweep cadences — everything the synchronous loop does before its first
    /// iteration. A transport that cannot be opened sends nothing: the first
    /// step reports [`MulticastOutcome::LinkLost`]. The step of the pump this
    /// returns does NOT take the executor pass (see [`MulticastPump`]).
    ///
    /// The pump sends through a transmit state of its own (`GroupTransmit`), its driver in a cell
    /// of the heap and `transport` lent to it for each step's sends; a heap that refuses the cell
    /// is a session lost at its open, as a transport that cannot be opened is.
    ///
    /// `policy` is the session's snapshot: the pump reads what it needs of it
    /// here, once, and keeps none of it.
    #[cfg(not(feature = "session-slot"))]
    pub fn new(
        dispatcher: &'a mut MulticastDispatcher<MAX_PEERS>,
        cfg: MulticastDriveConfig<'a>,
        policy: &SessionPolicy,
        runtime: &'a CoopRuntime<C>,
        transport: &'a mut T,
    ) -> Self {
        Self::with_pass(
            TableRef::of(dispatcher),
            cfg,
            policy,
            runtime,
            transport,
            ExecutorPass::Hosted,
        )
    }

    /// [`Self::new`] over a member table its holder shares with readers of its own
    /// ([`TableRef::at`]): the pump changes it only between two hand-outs.
    #[cfg(not(feature = "session-slot"))]
    pub fn over(
        table: TableRef<'a, MAX_PEERS>,
        cfg: MulticastDriveConfig<'a>,
        policy: &SessionPolicy,
        runtime: &'a CoopRuntime<C>,
        transport: &'a mut T,
    ) -> Self {
        Self::with_pass(table, cfg, policy, runtime, transport, ExecutorPass::Hosted)
    }

    /// [`Self::over`] sending through `stage`, which the group's producers send through framed and
    /// numbered (`GroupTxStage::push_encoded`): each JOIN advertises the numbers it handed its
    /// driver, less a frame the driver holds, which each step offers again first; what the pull
    /// seam yields is sent through it as a reply; and what the group sends and receives is counted
    /// into its counters, so that one transmit state numbers and counts everything the group sends.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "codec-push"
    ))]
    pub fn over_shared(
        table: TableRef<'a, MAX_PEERS>,
        cfg: MulticastDriveConfig<'a>,
        policy: &SessionPolicy,
        runtime: &'a CoopRuntime<C>,
        transport: &'a mut T,
        stage: &'static dyn GroupTxAnswers,
    ) -> Self {
        Self::made(
            table,
            cfg,
            policy,
            runtime,
            transport,
            ExecutorPass::Hosted,
            PumpTx::Shared(stage),
        )
    }

    /// [`Self::new`] on the fixed-memory profile: the driver of the pump's transmit state in
    /// `place`, which a cell of the image's table holds beside the pump.
    #[cfg(feature = "session-slot")]
    fn placed(
        dispatcher: &'a mut MulticastDispatcher<MAX_PEERS>,
        cfg: MulticastDriveConfig<'a>,
        policy: &SessionPolicy,
        runtime: &'a CoopRuntime<C>,
        transport: &'a mut T,
        place: &'static TransmitPlace,
    ) -> Self {
        let tx = PumpTx::placed(place, cfg.params, transport);
        Self::made(
            TableRef::of(dispatcher),
            cfg,
            policy,
            runtime,
            transport,
            ExecutorPass::Hosted,
            tx,
        )
    }

    /// Make the JOIN beacon due now: the next step sends it, and the cadence runs from there, as
    /// the AP group loop does when a JOIN is asked of it (`MulticastTxProducer::request_join`,
    /// zenoh-pico's `zp_send_join`).
    pub fn join_now(&mut self) {
        if let Some(step) = &mut self.step {
            step.ask_join();
        }
    }

    /// The counters what the group receives and sends are counted into: the bytes of each
    /// datagram received once, however many steps its walk takes, and each transport message and
    /// network message decoded out of it; and each beacon, Close and frame the transmit state sent,
    /// as the socket took it. `None` where no transmit state was made.
    #[cfg(feature = "transport-stats")]
    pub fn stats(&self) -> Option<&TransportStats> {
        self.tx.stats()
    }

    /// Space on the meter of `shared` ([`JoinCells::meter`]), the cells of the join its holder
    /// keeps and reads, each transport message the group receives, at the seam its counters count
    /// it (`IntervalTap`), whether or not the build counts them.
    #[cfg(all(feature = "resource-snapshot", not(feature = "session-slot")))]
    pub fn attach_meter(&mut self, shared: GroupShared<'a>) {
        self.meter = Some(shared);
    }

    /// The pump with its own transmit state, the executor's pass taken as `pass` says.
    #[cfg(not(feature = "session-slot"))]
    fn with_pass(
        dispatcher: TableRef<'a, MAX_PEERS>,
        cfg: MulticastDriveConfig<'a>,
        policy: &SessionPolicy,
        runtime: &'a CoopRuntime<C>,
        transport: &'a mut T,
        pass: ExecutorPass,
    ) -> Self {
        let tx = PumpTx::own(cfg.params, transport);
        Self::made(dispatcher, cfg, policy, runtime, transport, pass, tx)
    }

    #[cfg_attr(not(feature = "reassembly"), allow(unused_variables))]
    fn made(
        mut dispatcher: TableRef<'a, MAX_PEERS>,
        cfg: MulticastDriveConfig<'a>,
        policy: &SessionPolicy,
        runtime: &'a CoopRuntime<C>,
        transport: &'a mut T,
        pass: ExecutorPass,
        tx: PumpTx<C>,
    ) -> Self {
        // The shared parameter-object SSOT (R311ls/R311lt).
        let MulticastDriveConfig {
            params,
            tick_ms,
            max_iters,
        } = cfg;

        // The loop's monotonic clock, derived from the runtime it pumps (R311ly):
        // the dispatcher's stamps all come from this one source, so there is no
        // external epoch to match (contrast the unicast run_session's R263 clock).
        let clock = CoopTime::new(runtime);

        // Idle -> LinkOpening, whose `open_multicast_link` takes the transport as
        // the session's link, and the machine hears whether it could. A
        // dispatcher already Running (a second drive of the same session) asks
        // for nothing and keeps the link it has. A session with no transmit state opens nothing.
        // The first JOIN beacon is owed at once, and the deadlines are read at the first step.
        let step = tx.made().then(|| {
            // SAFETY: nothing is handed out while the session is brought up.
            let table = unsafe { dispatcher.exclusive() };
            PumpStep::opened(table, &mut PumpLink(&mut *transport), None)
        });
        let lost_at_open = step.is_none();
        let stepped_ms = clock.now_monotonic_ms();
        Self {
            dispatcher,
            params,
            tick_ms,
            max_iters,
            runtime,
            clock,
            transport,
            pass,
            tx,
            step,
            stepped_ms,
            iter: 0,
            lost_at_open,
            #[cfg(feature = "reassembly")]
            reasm: {
                // The group's `transport/link/rx/max_message_size`, as the AP
                // group loop applies it.
                let mut reasm = mcu_reassembly(policy);
                reasm.set_max_message_bytes(params.link_rx.max_message_size);
                reasm
            },
            #[cfg(all(feature = "resource-snapshot", not(feature = "session-slot")))]
            meter: None,
        }
    }

    /// The peer table the pump drives, for a caller that reports its group.
    pub fn dispatcher(&self) -> &MulticastDispatcher<MAX_PEERS> {
        self.dispatcher.get()
    }

    /// When the pump next has work that no datagram brings, as a reading of its runtime's clock
    /// in microseconds: its held due (its JOIN beacon, its members' first lapse, its chains' first
    /// deadline), and a tick past its last step while the socket holds back a datagram of the data
    /// emit, which each step offers again. A host that waits for the group's input waits no longer
    /// than this. A time already passed is a reading at or before the clock's present one: the
    /// pump is due at once.
    pub fn next_due_us(&self) -> u64 {
        // A session never opened is due at once, to report its loss.
        let due_ms = self.step.as_ref().map_or(Some(0), |step| {
            // The datagram the transport keeps is read on at the next step, and no wait on the
            // group's socket would see it.
            if step.resumes() {
                None
            } else {
                // `None` from the step: its deadlines are read anew at the next, due at once.
                Some(step.held_due_ms().unwrap_or(0))
            }
        });
        let Some(due_ms) = due_ms else {
            return self.runtime.clock().now_us();
        };
        let due_ms = if self.tx_held() {
            due_ms.min(self.stepped_ms.saturating_add(self.tick_ms))
        } else {
            due_ms
        };
        // The deadlines are kept on the clock's epoch, so the reading they fall at is known with
        // no reading taken: a holder asks this after every step, a datagram's among them.
        self.clock.us_at_ms(due_ms)
    }

    /// Whether the last step read its one datagram, and not ended on a receive that found none,
    /// on the holder's gate or on a walk the holder had no room to finish: the socket may hold
    /// more, which a holder that waits on it would not wait for.
    pub fn read_to_bound(&self) -> bool {
        self.step.as_ref().is_some_and(PumpStep::read_to_bound)
    }

    /// Whether the transmit state's driver holds a frame the socket refused, which the pump offers
    /// again first at its next step.
    pub fn tx_held(&self) -> bool {
        self.tx.holds()
    }

    /// How many frames of the group were lost since the pump was made: to a send the stack failed,
    /// and of what was sent at once, before it took a number, to the reply quota or a socket with
    /// no room. A frame a full socket refused once it had its number is the transport's drop,
    /// counted where the build counts (`transport-stats`). With a stage, its frames are counted
    /// too, whoever wrote them.
    pub fn tx_lost(&self) -> u32 {
        self.tx.lost()
    }

    /// Advance the session by one iteration. `Some(outcome)` means the session
    /// is finished (left Running, stopped, lost its carrier, or hit the test
    /// budget); `None` means call again.
    ///
    /// At most ONE inbound datagram is handled per step, as the synchronous
    /// loop handled one per iteration. That is what bounds how long a group
    /// under a flood can keep the thread from a sibling session: one datagram,
    /// then the step returns and the task yields.
    ///
    /// The step is the session core's one body of a group's step (`GroupStep::step`), which
    /// the read that steps a group where it lies takes too: the pump lends it the member table,
    /// the transport, its transmit state as the host of what it sends beside the session's
    /// messages (the frame the socket refused, the beacon, the pull seam, the executor's pass and
    /// the test budget) and its members' chains. A stop asked is polled before the budget, so a
    /// caller that asked gets `Stopped` on the iteration its request becomes visible, and a
    /// carrier that went is the link lost (`LostCause::OsError(0)`, as the AP loop reads a socket
    /// that stopped working), before the budget too.
    pub fn step<'s, 'g, F, G>(
        &mut self,
        on_event: &mut F,
        next_tx: &mut G,
        should_stop: Option<&mut (dyn FnMut() -> bool + 's)>,
    ) -> Option<MulticastOutcome>
    where
        F: EventSink,
        G: FnMut() -> Option<MulticastTxOffer<'g>>,
    {
        if core::mem::take(&mut self.lost_at_open) {
            // No transmit state was made, so nothing was opened: reported once, as the lost link
            // it is, with nothing sent.
            return Some(MulticastOutcome::LinkLost(LostCause::OsError(0)));
        }
        let Some(step) = self.step.as_mut() else {
            return Some(MulticastOutcome::Stopped);
        };
        let clock = &self.clock;
        let now = clock.ms_at(self.runtime.clock().now_us());
        self.stepped_ms = now;
        let stop = should_stop.is_some_and(|ask| ask());
        let tx = &self.tx;
        // The transmit state's counters are the group's: its sends are counted there by its walk.
        #[cfg(feature = "transport-stats")]
        let stats = &tx.stats();
        #[cfg(not(feature = "transport-stats"))]
        let stats = &();
        // The low 32 bits of the microsecond clock: the meter reads spans modulo 2^32.
        #[cfg(all(feature = "resource-snapshot", not(feature = "session-slot")))]
        let meter = self.meter.as_ref().map(|shared| shared.meter());
        // The slot profile's holder steps its group itself and keeps no meter.
        #[cfg(all(feature = "resource-snapshot", feature = "session-slot"))]
        let meter = None;
        #[cfg(feature = "resource-snapshot")]
        let tapped = wz_session_core::multicast_stats::IntervalTap::new(stats, meter, || {
            clock.now_monotonic_us() as u32
        });
        #[cfg(feature = "resource-snapshot")]
        let stats = &tapped;
        let mut host = PumpHost {
            tx,
            next_tx,
            pass: self.pass,
            runtime: self.runtime,
            iter: &mut self.iter,
            max_iters: self.max_iters,
        };
        #[cfg(feature = "reassembly")]
        let chains = &mut self.reasm;
        #[cfg(not(feature = "reassembly"))]
        let chains = &mut NoChains;
        step.step(
            StepInput {
                params: self.params,
                now_ms: now,
                most: core::num::NonZeroUsize::MIN,
                stop,
            },
            StepParts {
                table: &mut self.dispatcher,
                link: &mut PumpLink(&mut *self.transport),
                host: &mut host,
                chains,
            },
            on_event,
            stats,
        )
    }
}

/// What a multicast session OWNS when it runs as a task: everything
/// `run_multicast_session_with_shutdown` borrows from its caller's stack,
/// which a detached task cannot do.
///
/// Open-debt item 900. The heap profiles hold this in the task's future, so its
/// memory comes from the image heap and is NOT a per-session budget: the
/// per-session shape that later fixed-memory work keeps is the session's own
/// static pools (the group socket's RX ring is one), not an allocator split.
pub struct MulticastSession<T: GroupTransport, const MAX_PEERS: usize> {
    /// The §3.1 session FSM and the §3.2 peer table.
    pub dispatcher: MulticastDispatcher<MAX_PEERS>,
    /// The group socket, joined at bind, with the stack it is pumped through.
    pub transport: T,
    /// The protocol parameters this session advertises, its own zid among them.
    pub params: MulticastParams,
    /// The value of every policy this session's machines read: the snapshot its creator
    /// resolved for it.
    pub policy: SessionPolicy,
    /// The sweep cadence (see [`MulticastDriveConfig::tick_ms`]).
    pub tick_ms: u64,
    /// The test budget (see [`MulticastDriveConfig::max_iters`]); `None` in
    /// production.
    pub max_iters: Option<usize>,
}

/// The MCU multicast session AS A TASK — the `!Send` future a
/// [`CoopLocalSet`] hosts beside other sessions.
///
/// Open-debt item 900. The multicast twin of
/// `wz_runtime_coop::session_drive::session_task`: it runs
/// [`MulticastPump::step`] once per executor pass and awaits [`yield_now`]
/// between steps, so every other task in the set (a unicast client session,
/// for one) gets a turn each time round. The synchronous
/// `run_multicast_session_with_shutdown` runs the same step and keeps the
/// thread until the session ends, which is why it cannot share a program with
/// a second session.
///
/// `should_stop` is the same graceful-stop predicate the synchronous entry
/// takes; pass `|| false` for a session that runs until its link is lost.
#[cfg(not(feature = "session-slot"))]
pub async fn multicast_session_task<'g, C, T, F, G, H, const MAX_PEERS: usize>(
    runtime: CoopRuntime<C>,
    session: MulticastSession<T, MAX_PEERS>,
    on_event: F,
    next_tx: G,
    should_stop: H,
) -> MulticastOutcome
where
    C: ClockSource,
    T: GroupTransport,
    F: FnMut(IterationEvent<'_, '_>),
    G: FnMut() -> Option<MulticastTxOffer<'g>>,
    H: FnMut() -> bool,
{
    let MulticastSession {
        mut dispatcher,
        transport,
        params,
        policy,
        tick_ms,
        max_iters,
    } = session;
    drive_group_session(
        runtime,
        TableRef::of(&mut dispatcher),
        transport,
        params,
        &policy,
        tick_ms,
        max_iters,
        on_event,
        next_tx,
        should_stop,
        // A session spawned whole has no holder: nothing asks it for a JOIN between its beacons
        // or reads when it is due, and it frames what its pull seam yields.
        GroupHolding::default(),
    )
    .await
}

/// What the holder of a group session shares with the session's task on the heap profile: the
/// cells of its join (the JOIN it asks for between two beacons, where the task says when it is
/// next due, the meter), and the stage its producers push onto. Empty on the slot
/// profile, whose image steps its group itself.
#[derive(Default)]
#[cfg(not(feature = "session-slot"))]
struct GroupHolding {
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    shared: Option<GroupShared<'static>>,
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "codec-push"
    ))]
    tx_stage: Option<&'static dyn GroupTxAnswers>,
}

/// The loop of a multicast session task over a dispatcher it is lent: the part of
/// `multicast_session_task` and `multicast_session_task_seeded` that does not depend on where
/// the dispatcher was built. What `holding` holds is read, and written, around each step.
#[allow(clippy::too_many_arguments)]
#[cfg(not(feature = "session-slot"))]
async fn drive_group_session<'g, C, T, F, G, H, const MAX_PEERS: usize>(
    runtime: CoopRuntime<C>,
    dispatcher: TableRef<'_, MAX_PEERS>,
    mut transport: T,
    params: MulticastParams,
    policy: &SessionPolicy,
    tick_ms: u64,
    max_iters: Option<usize>,
    mut on_event: F,
    mut next_tx: G,
    mut should_stop: H,
    holding: GroupHolding,
) -> MulticastOutcome
where
    C: ClockSource,
    T: GroupTransport,
    F: EventSink,
    G: FnMut() -> Option<MulticastTxOffer<'g>>,
    H: FnMut() -> bool,
{
    let GroupHolding {
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        shared,
        #[cfg(all(
            feature = "alloc",
            not(feature = "session-slot"),
            feature = "codec-push"
        ))]
        tx_stage,
    } = holding;
    let config = MulticastDriveConfig {
        params: &params,
        tick_ms,
        max_iters,
    };
    // A holder whose producers send through a stage of their own has the pump send through it too.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    let mut pump = match tx_stage {
        Some(stage) => {
            MulticastPump::over_shared(dispatcher, config, policy, &runtime, &mut transport, stage)
        }
        None => MulticastPump::over(dispatcher, config, policy, &runtime, &mut transport),
    };
    #[cfg(not(all(feature = "alloc", feature = "codec-push")))]
    let mut pump = MulticastPump::over(dispatcher, config, policy, &runtime, &mut transport);
    #[cfg(all(feature = "resource-snapshot", not(feature = "session-slot")))]
    if let Some(shared) = &shared {
        pump.attach_meter(*shared);
    }
    loop {
        // A JOIN the session's holder asked for is sent at this step.
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        if shared.as_ref().is_some_and(|shared| shared.take_join_ask()) {
            pump.join_now();
        }
        if let Some(outcome) = pump.step(&mut on_event, &mut next_tx, Some(&mut should_stop)) {
            return outcome;
        }
        // The holder waits for the group's input no longer than this.
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        if let Some(shared) = &shared {
            shared.publish_due(pump.next_due_us());
        }
        yield_now().await;
    }
}

/// A multicast session before its dispatcher exists: what [`MulticastSession`] holds apart from
/// the dispatcher, and the config the dispatcher is built over.
///
/// The dispatcher is the session's one large value (its machine and `MAX_PEERS` peer slots, 7.7 KB
/// at four peers on a 32-bit target). A [`MulticastSession`] holds it, so a caller builds it on
/// its own stack, moves it into the session and moves the session into the task: the caller's
/// frame held two of it at once in the two-session image (16,208 bytes against a budget of 16,384).
/// The seed is small, so the task is spawned from a few hundred bytes and
/// `multicast_session_task_seeded` builds the dispatcher where the task keeps it.
#[cfg(not(feature = "session-slot"))]
pub struct MulticastSessionSeed<T: GroupTransport, const MAX_PEERS: usize> {
    config: MulticastConfig,
    transport: T,
    params: MulticastParams,
    policy: SessionPolicy,
    tick_ms: u64,
    max_iters: Option<usize>,
    /// What the session's holder shares with it ([`Self::with_shared`], [`Self::with_tx_stage`]).
    holding: GroupHolding,
}

#[cfg(not(feature = "session-slot"))]
impl<T: GroupTransport, const MAX_PEERS: usize> MulticastSessionSeed<T, MAX_PEERS> {
    /// A seed over the group `transport`, with the same parameters, snapshot and cadence as the
    /// fields of [`MulticastSession`] of those names, and no test budget.
    pub fn new(
        config: MulticastConfig,
        transport: T,
        params: MulticastParams,
        policy: SessionPolicy,
        tick_ms: u64,
    ) -> Self {
        Self {
            config,
            transport,
            params,
            policy,
            tick_ms,
            max_iters: None,
            holding: GroupHolding::default(),
        }
    }

    /// The test budget (see [`MulticastDriveConfig::max_iters`]); `None` in production.
    pub fn with_max_iters(mut self, max_iters: Option<usize>) -> Self {
        self.max_iters = max_iters;
        self
    }

    /// The session shares the cells of its join with its holder, who keeps the value typed
    /// ([`JoinCells`], reached through a [`GroupShared`]): it sends its JOIN at the step after the
    /// holder asks for one ([`JoinCells::ask_join`]), as well as on its cadence; it publishes there,
    /// after each of its steps, when it is next due with nothing arriving on it
    /// ([`JoinCells::due_us`]), which
    /// the holder waits for the group's input no longer than; and, with `resource-snapshot`, it
    /// spaces each transport message it receives on the value's meter
    /// (`MulticastPump::attach_meter`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub fn with_shared(mut self, shared: GroupShared<'static>) -> Self {
        self.holding.shared = Some(shared);
        self
    }

    /// The session reads `stage`, which the holder's producers send through framed and numbered
    /// ([`MulticastPump::over_shared`]): the holder keeps the stage and sends through it.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "codec-push"
    ))]
    pub fn with_tx_stage(mut self, stage: &'static dyn GroupTxAnswers) -> Self {
        self.holding.tx_stage = Some(stage);
        self
    }
}

/// A dispatcher built inside a slot its owner keeps, and dropped there: the guard that makes
/// [`MulticastDispatcher::new_in_place`] usable for a value that must be dropped, which a bare
/// `MaybeUninit` is not.
#[cfg(not(feature = "session-slot"))]
struct Placed<'s, const MAX_PEERS: usize>(&'s mut MaybeUninit<MulticastDispatcher<MAX_PEERS>>);

#[cfg(not(feature = "session-slot"))]
impl<'s, const MAX_PEERS: usize> Placed<'s, MAX_PEERS> {
    /// The dispatcher over `config`, written into `slot`, which may be uninitialised.
    fn build(
        slot: &'s mut MaybeUninit<MulticastDispatcher<MAX_PEERS>>,
        config: MulticastConfig,
    ) -> Self {
        MulticastDispatcher::new_in_place(slot, config);
        Self(slot)
    }

    fn get(&mut self) -> &mut MulticastDispatcher<MAX_PEERS> {
        // SAFETY: `build` is the only way to make a `Placed`, and it wrote the dispatcher whole.
        unsafe { self.0.assume_init_mut() }
    }
}

#[cfg(not(feature = "session-slot"))]
impl<const MAX_PEERS: usize> Drop for Placed<'_, MAX_PEERS> {
    fn drop(&mut self) {
        // SAFETY: as in `get`, the slot holds a dispatcher, and nothing else drops it.
        unsafe { self.0.assume_init_drop() }
    }
}

/// `multicast_session_task` from a `MulticastSessionSeed`: the same task, with the dispatcher
/// built inside the future's own state when the task first runs, and not moved into it.
#[cfg(not(feature = "session-slot"))]
pub async fn multicast_session_task_seeded<'g, C, T, F, G, H, const MAX_PEERS: usize>(
    runtime: CoopRuntime<C>,
    seed: MulticastSessionSeed<T, MAX_PEERS>,
    on_event: F,
    next_tx: G,
    should_stop: H,
) -> MulticastOutcome
where
    C: ClockSource,
    T: GroupTransport,
    F: EventSink,
    G: FnMut() -> Option<MulticastTxOffer<'g>>,
    H: FnMut() -> bool,
{
    let MulticastSessionSeed {
        config,
        transport,
        params,
        policy,
        tick_ms,
        max_iters,
        holding,
    } = seed;
    // A local that lives across the await below lies in the future's state, so this slot is
    // where the dispatcher is stored for as long as the task runs.
    let mut slot = MaybeUninit::uninit();
    let mut dispatcher = Placed::<MAX_PEERS>::build(&mut slot, config);
    drive_group_session(
        runtime,
        TableRef::of(dispatcher.get()),
        transport,
        params,
        &policy,
        tick_ms,
        max_iters,
        on_event,
        next_tx,
        should_stop,
        holding,
    )
    .await
}

/// Spawn one MCU multicast session onto `local` and return its join handle —
/// `multicast_session_task` on the local set's own runtime, so the session
/// cannot ride a different runtime from the one the set pumps. The multicast
/// twin of `spawn_session` (absent under `session-slot`).
///
/// Absent under `session-slot`: it builds the session inside the task's future,
/// where a task cell of the runtime's fixed size cannot hold a peer table and a
/// reassembly router. The slot profile's form is a cell of `MulticastSlots` and
/// `spawn_multicast_pump`.
#[cfg(not(feature = "session-slot"))]
pub fn spawn_multicast_session<C, T, F, G, H, const MAX_PEERS: usize>(
    local: &CoopLocalSet<C>,
    session: MulticastSession<T, MAX_PEERS>,
    on_event: F,
    next_tx: G,
    should_stop: H,
) -> CoopLocalJoinHandle<MulticastOutcome>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    F: FnMut(IterationEvent<'_, '_>) + 'static,
    G: FnMut() -> Option<MulticastTxOffer<'static>> + 'static,
    H: FnMut() -> bool + 'static,
{
    local.spawn_local(multicast_session_task(
        local.runtime().clone(),
        session,
        on_event,
        next_tx,
        should_stop,
    ))
}

/// [`spawn_multicast_session`] from a `MulticastSessionSeed`: the dispatcher is built in the
/// task and not on the caller's stack, which is what keeps a caller's frame small when it spawns
/// the group session beside others (absent under `session-slot`, for the reason above).
#[cfg(not(feature = "session-slot"))]
pub fn spawn_multicast_session_seeded<C, T, F, G, H, const MAX_PEERS: usize>(
    local: &CoopLocalSet<C>,
    seed: MulticastSessionSeed<T, MAX_PEERS>,
    on_event: F,
    next_tx: G,
    should_stop: H,
) -> CoopLocalJoinHandle<MulticastOutcome>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    F: EventSink + 'static,
    G: FnMut() -> Option<MulticastTxOffer<'static>> + 'static,
    H: FnMut() -> bool + 'static,
{
    local.spawn_local(multicast_session_task_seeded(
        local.runtime().clone(),
        seed,
        on_event,
        next_tx,
        should_stop,
    ))
}

/// [`spawn_multicast_session_seeded`], or why the runtime's task table refused the task: a table
/// reserved when its session opened has a cell for each task the session may run, and a group's
/// task past them is told to the caller, which opened the group for nothing, rather than read as
/// a session that ended. The task is made in its cell, so the seed is not moved through this
/// frame again; a refusal drops it, which closes its group socket.
#[cfg(not(feature = "session-slot"))]
pub fn try_spawn_multicast_session_seeded<C, T, F, G, H, const MAX_PEERS: usize>(
    local: &CoopLocalSet<C>,
    seed: MulticastSessionSeed<T, MAX_PEERS>,
    on_event: F,
    next_tx: G,
    should_stop: H,
) -> Result<CoopLocalJoinHandle<MulticastOutcome>, wz_runtime_coop::executor::SpawnRefusal>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    F: EventSink + 'static,
    G: FnMut() -> Option<MulticastTxOffer<'static>> + 'static,
    H: FnMut() -> bool + 'static,
{
    let runtime = local.runtime().clone();
    local.spawn_local_with(move || {
        multicast_session_task_seeded(runtime, seed, on_event, next_tx, should_stop)
    })
}

/// [`multicast_session_task_seeded`] over a member table its holder keeps for as long as the group
/// lives ([`TablePlace`]) where it keeps the group's row: the task builds the table there at the
/// group's first session and renews it at each after ([`TablePlace::prepare`]), and steps it
/// through a handle ([`MulticastPump::over`]), so the holder reads the members, and the departures
/// held untold, off the same table between the task's steps and once the task has ended.
///
/// # Safety
///
/// The place lies whole at `table` and neither moves nor goes while the task lives: its holder
/// runs the task to its end, or drops it unpolled, before it lets the place go. Every other
/// reference to the place is a shared one, made under the lock the holder runs the task's passes
/// under (`TablePlace::read`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub async unsafe fn multicast_session_task_over<'g, C, T, F, G, H, const MAX_PEERS: usize>(
    runtime: CoopRuntime<C>,
    seed: MulticastSessionSeed<T, MAX_PEERS>,
    table: core::ptr::NonNull<TablePlace<MAX_PEERS>>,
    on_event: F,
    next_tx: G,
    should_stop: H,
) -> MulticastOutcome
where
    C: ClockSource,
    T: GroupTransport,
    F: EventSink,
    G: FnMut() -> Option<MulticastTxOffer<'g>>,
    H: FnMut() -> bool,
{
    let MulticastSessionSeed {
        config,
        transport,
        params,
        policy,
        tick_ms,
        max_iters,
        holding,
    } = seed;
    // SAFETY: the place lies whole at `table` for as long as the task lives, reached elsewhere
    // through shared references alone (the contract of this function).
    let table = unsafe { table.as_ref() };
    // SAFETY: the task's first step runs where its holder runs its tasks, with no other step of
    // the table under way (the session before ended before this one was spawned) and no reader of
    // the holder's reaching it, as the holder reads it only between the passes of its tasks.
    unsafe { table.prepare(config) };
    // SAFETY: the holder reads the table only between the passes of its tasks, under the lock it
    // runs them under, and the pump changes it only between two hand-outs.
    let Some(handle) = (unsafe { table.handle() }) else {
        return MulticastOutcome::Stopped;
    };
    drive_group_session(
        runtime,
        handle,
        transport,
        params,
        &policy,
        tick_ms,
        max_iters,
        on_event,
        next_tx,
        should_stop,
        holding,
    )
    .await
}

/// [`try_spawn_multicast_session_seeded`] over the member table placed at `table`, which the
/// holder keeps for as long as the group lives ([`multicast_session_task_over`]).
///
/// # Safety
///
/// As for [`multicast_session_task_over`]: the place lies whole at `table` and neither moves nor
/// goes while the task lives (its holder runs the task to its end, or drops it unpolled, before it
/// lets the place go), and every other reference to it is a shared one, made under the lock the
/// holder runs the task's passes under (`TablePlace::read`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub unsafe fn try_spawn_multicast_session_over<C, T, F, G, H, const MAX_PEERS: usize>(
    local: &CoopLocalSet<C>,
    seed: MulticastSessionSeed<T, MAX_PEERS>,
    table: core::ptr::NonNull<TablePlace<MAX_PEERS>>,
    on_event: F,
    next_tx: G,
    should_stop: H,
) -> Result<CoopLocalJoinHandle<MulticastOutcome>, wz_runtime_coop::executor::SpawnRefusal>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    F: EventSink + 'static,
    G: FnMut() -> Option<MulticastTxOffer<'static>> + 'static,
    H: FnMut() -> bool + 'static,
{
    let runtime = local.runtime().clone();
    local.spawn_local_with(move || {
        // SAFETY: the caller's contract is the task's.
        unsafe { multicast_session_task_over(runtime, seed, table, on_event, next_tx, should_stop) }
    })
}

// ─────────── the multicast pump in a cell of a table the image declares ───────────
//
// Fixed-memory step S9c. The multicast session is the peer table (`MAX_PEERS`
// members), the group socket, the parameters it advertises and, with `reassembly`,
// the router that stages a fragment chain per member. Built into a future by
// `multicast_session_task` it lives wherever that future is spawned, which on the
// slot profile is a task cell of the runtime's fixed size; here it lives in a CELL of
// a table the image declares, as the unicast pump does (`PumpSlots`), and the task
// that drives it holds a reference to the cell.

/// Why a multicast pump could not be put in a cell, or its task could not be spawned.
#[cfg(feature = "session-slot")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MulticastSpawnRefused {
    /// Every cell of the multicast table is taken. Counted by the table
    /// ([`MulticastSlots::refused`]); the session offered is dropped, which closes
    /// its group socket and gives it back to its pool.
    NoCell,
    /// The runtime's task table refused the task.
    Task(wz_runtime_coop::executor::SpawnRefusal),
}

/// One cell of a [`MulticastSlots`] table: the session, the runtime handle the pump
/// reads time from, and the pump, which borrows both for as long as the cell is
/// taken.
#[cfg(feature = "session-slot")]
struct MulticastCell<C: ClockSource + 'static, T: GroupTransport + 'static, const MAX_PEERS: usize>
{
    taken: core::cell::Cell<bool>,
    /// The JOINs the peer table of the pump in this cell has turned away, as of the last step: the
    /// pump owns the table, and this is the one number of it that is read from outside the cell, so
    /// it is kept where a reader needs no reference into the pump.
    join_refusals: core::cell::Cell<u32>,
    session: core::cell::UnsafeCell<core::mem::MaybeUninit<MulticastSession<T, MAX_PEERS>>>,
    runtime: core::cell::UnsafeCell<core::mem::MaybeUninit<CoopRuntime<C>>>,
    pump: core::cell::UnsafeCell<core::mem::MaybeUninit<MulticastPump<'static, C, T, MAX_PEERS>>>,
    /// Where the driver of the pump's transmit state lies: placed when the pump is made, and given
    /// back when the pump, which holds the last sink of it, is dropped.
    transmit: TransmitPlace,
}

#[cfg(feature = "session-slot")]
impl<C: ClockSource + 'static, T: GroupTransport + 'static, const MAX_PEERS: usize>
    MulticastCell<C, T, MAX_PEERS>
{
    const fn new() -> Self {
        Self {
            taken: core::cell::Cell::new(false),
            join_refusals: core::cell::Cell::new(0),
            session: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
            runtime: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
            pump: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
            transmit: TransmitPlace::new(),
        }
    }
}

/// The multicast table an image declares: `N` cells, each holding one multicast
/// session and its pump, in a `static`. The counterpart of
/// [`wz_runtime_coop::session_drive::PumpSlots`], declared the same way:
///
/// ```text
/// static GROUPS: MulticastSlots<BoardClock, BoardGroup, 4, 1> = MulticastSlots::new();
/// let pump = GROUPS.claim(runtime.clone(), session)?;
/// spawn_multicast_pump(&local, pump, on_event, || REPLIES.pop(), || false)?;
/// ```
///
/// [`claim`](MulticastSlots::claim) builds the pump IN a free cell, or refuses and
/// counts. The cell is freed (the pump dropped in place, then the runtime handle and
/// the session, so the group socket goes home to its pool) when its
/// [`MulticastRef`] is dropped, which is when the task that drives it ends or is
/// swept.
///
/// Like the other tables of the profile it is `Sync` by the profile's rule (one
/// cooperative task on one core drives the pump; claiming and freeing are critical
/// sections), not by anything a compiler can check.
#[cfg(feature = "session-slot")]
pub struct MulticastSlots<
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    const MAX_PEERS: usize,
    const N: usize,
> {
    cells: [MulticastCell<C, T, MAX_PEERS>; N],
    refused: core::cell::Cell<u32>,
}

// SAFETY: the profile's rule, stated on the type. A cell's `taken` flag is set and
// cleared inside a critical section, the cell's contents are written by its one
// claimant and reached only through that claimant's `MulticastRef`.
#[cfg(feature = "session-slot")]
unsafe impl<
        C: ClockSource + 'static,
        T: GroupTransport + 'static,
        const MAX_PEERS: usize,
        const N: usize,
    > Sync for MulticastSlots<C, T, MAX_PEERS, N>
{
}

#[cfg(feature = "session-slot")]
impl<
        C: ClockSource + 'static,
        T: GroupTransport + 'static,
        const MAX_PEERS: usize,
        const N: usize,
    > MulticastSlots<C, T, MAX_PEERS, N>
{
    /// A table of free cells.
    pub const fn new() -> Self {
        Self {
            cells: [const { MulticastCell::new() }; N],
            refused: core::cell::Cell::new(0),
        }
    }

    /// How many cells the table has.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// How many cells hold a session.
    pub fn in_use(&self) -> usize {
        wz_runtime_coop::cs::with(|_| self.cells.iter().filter(|cell| cell.taken.get()).count())
    }

    /// How many claims were refused for want of a free cell.
    pub fn refused(&self) -> u32 {
        wz_runtime_coop::cs::with(|_| self.refused.get())
    }

    /// How many JOINs the peer tables of the sessions the cells hold now have turned away for want
    /// of a free row ([`MulticastDispatcher::join_refusals`]), as of each pump's last step. A
    /// session that ended takes its count with it, as it takes its members.
    pub fn join_refusals(&self) -> u32 {
        wz_runtime_coop::cs::with(|_| {
            self.cells
                .iter()
                .filter(|cell| cell.taken.get())
                .fold(0u32, |sum, cell| {
                    sum.saturating_add(cell.join_refusals.get())
                })
        })
    }

    /// The bytes this table takes in the image's `.bss`, with each cell's session and
    /// pump (and, with `reassembly`, the router's staging).
    pub const fn size_bytes() -> usize {
        core::mem::size_of::<Self>()
    }

    /// Put `session` and its pump in a free cell: the dispatcher comes up (Idle to
    /// Running) and the JOIN and sweep cadences are armed, as
    /// `MulticastPump::new` does. Nothing of that is done when no cell is free: the
    /// session offered is dropped (its socket goes back to its pool) and the refusal
    /// is counted.
    pub fn claim(
        &'static self,
        runtime: CoopRuntime<C>,
        session: MulticastSession<T, MAX_PEERS>,
    ) -> Result<MulticastRef<C, T, MAX_PEERS>, MulticastSpawnRefused> {
        let cell =
            wz_runtime_coop::cs::with(|_| self.cells.iter().find(|cell| !cell.taken.replace(true)));
        let Some(cell) = cell else {
            wz_runtime_coop::cs::with(|_| self.refused.set(self.refused.get().saturating_add(1)));
            return Err(MulticastSpawnRefused::NoCell);
        };
        // A new session's table has turned nobody away, whatever the cell's last one did.
        wz_runtime_coop::cs::with(|_| cell.join_refusals.set(0));
        // SAFETY: the cell is `taken` by this call alone, so nothing else reaches its
        // three places, and each is uninitialised: it was never written, or the
        // `MulticastRef` that freed the cell dropped what it held. The session and
        // the runtime handle are written before the pump borrows them, the borrows
        // are `'static` because the cell is (it lies in `self`), and `Drop for
        // MulticastRef` ends the pump before either.
        unsafe {
            let session_place = (*cell.session.get()).write(session);
            let runtime_place = (*cell.runtime.get()).write(runtime);
            let MulticastSession {
                dispatcher,
                transport,
                params,
                policy,
                tick_ms,
                max_iters,
            } = session_place;
            let pump = MulticastPump::placed(
                dispatcher,
                MulticastDriveConfig {
                    params: &*params,
                    tick_ms: *tick_ms,
                    max_iters: *max_iters,
                },
                policy,
                runtime_place,
                transport,
                &cell.transmit,
            );
            (*cell.pump.get()).write(pump);
        }
        Ok(MulticastRef { cell })
    }
}

#[cfg(feature = "session-slot")]
impl<
        C: ClockSource + 'static,
        T: GroupTransport + 'static,
        const MAX_PEERS: usize,
        const N: usize,
    > Default for MulticastSlots<C, T, MAX_PEERS, N>
{
    fn default() -> Self {
        Self::new()
    }
}

/// The exclusive handle to a multicast pump in its cell. Dropping it drops the pump,
/// then the runtime handle and the session, in that order, and frees the cell. The
/// task that drives a pump ([`multicast_pump_task`]) owns it.
#[cfg(feature = "session-slot")]
pub struct MulticastRef<
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    const MAX_PEERS: usize,
> {
    cell: &'static MulticastCell<C, T, MAX_PEERS>,
}

#[cfg(feature = "session-slot")]
impl<C: ClockSource + 'static, T: GroupTransport + 'static, const MAX_PEERS: usize>
    MulticastRef<C, T, MAX_PEERS>
{
    /// The session's peer table, for a firmware that reports its group. Read through
    /// the pump that holds the table, which is the one place a reference to it is
    /// made.
    pub fn dispatcher(&self) -> &MulticastDispatcher<MAX_PEERS> {
        // SAFETY: a `MulticastRef` exists only for a cell whose pump was written by
        // `claim` and not yet dropped, and `&self` allows no step of that pump to
        // run while the borrow lasts.
        unsafe { (*self.cell.pump.get()).assume_init_ref().dispatcher() }
    }

    fn pump(&mut self) -> &mut MulticastPump<'static, C, T, MAX_PEERS> {
        // SAFETY: as for `dispatcher`, and `&mut self` is the cell's one reference.
        unsafe { (*self.cell.pump.get()).assume_init_mut() }
    }

    /// How many frames of the session were lost ([`MulticastPump::tx_lost`]).
    pub fn tx_lost(&mut self) -> u32 {
        self.pump().tx_lost()
    }

    /// Copy the peer table's count of turned-away JOINs to where the table's owner reads it
    /// ([`MulticastSlots::join_refusals`]); a step changes it by at most one datagram's worth, so
    /// the copy is made after each step and takes the critical section only when the count moved.
    fn publish_join_refusals(&mut self) {
        let count = self.dispatcher().join_refusals();
        if count != self.cell.join_refusals.get() {
            wz_runtime_coop::cs::with(|_| self.cell.join_refusals.set(count));
        }
    }

    /// Advance the pump by one iteration, for a firmware (or a test) that drives it
    /// by hand instead of as a task; [`MulticastPump::step`] with the pump this
    /// handle holds.
    pub fn step<'s, 'g, F, G>(
        &mut self,
        on_event: &mut F,
        next_tx: &mut G,
        should_stop: Option<&mut (dyn FnMut() -> bool + 's)>,
    ) -> Option<MulticastOutcome>
    where
        F: FnMut(IterationEvent<'_, '_>),
        G: FnMut() -> Option<MulticastTxOffer<'g>>,
    {
        let outcome = self.pump().step(on_event, next_tx, should_stop);
        self.publish_join_refusals();
        outcome
    }
}

#[cfg(feature = "session-slot")]
impl<C: ClockSource + 'static, T: GroupTransport + 'static, const MAX_PEERS: usize> Drop
    for MulticastRef<C, T, MAX_PEERS>
{
    fn drop(&mut self) {
        // SAFETY: the cell holds this handle's pump, runtime handle and session,
        // written by `claim` and dropped only here, the pump first because it
        // borrows the other two; the flag is cleared after, so no claim can write
        // over them first.
        unsafe {
            (*self.cell.pump.get()).assume_init_drop();
            (*self.cell.runtime.get()).assume_init_drop();
            (*self.cell.session.get()).assume_init_drop();
        }
        wz_runtime_coop::cs::with(|_| self.cell.taken.set(false));
    }
}

/// The multicast session AS A TASK over a pump in a cell: the multicast twin of
/// [`wz_runtime_coop::session_drive::pump_task`]. It runs [`MulticastPump::step`]
/// once per executor pass and awaits [`yield_now`] between steps; the future is the
/// cell's handle and the observer's and the loop's state.
///
/// A function that returns an `async` block and not an `async fn`, as the session's task is
/// ([`wz_runtime_coop::session_drive::pump_task`], whose comment gives the reason): an `async fn`
/// holds each by-value argument twice in its future, once as it was given and once as the local its
/// body moves it into, and the callbacks here carry the node's state. A block uses what it captured
/// where it was put. (Clippy's `manual_async_fn` would write it back as an `async fn`.)
#[cfg(feature = "session-slot")]
#[allow(clippy::manual_async_fn)]
pub fn multicast_pump_task<'g, C, T, F, G, H, const MAX_PEERS: usize>(
    mut pump: MulticastRef<C, T, MAX_PEERS>,
    mut on_event: F,
    mut next_tx: G,
    mut should_stop: H,
) -> impl core::future::Future<Output = MulticastOutcome> + 'g
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    F: FnMut(IterationEvent<'_, '_>) + 'g,
    G: FnMut() -> Option<MulticastTxOffer<'g>> + 'g,
    H: FnMut() -> bool + 'g,
{
    async move {
        loop {
            let outcome = pump
                .pump()
                .step(&mut on_event, &mut next_tx, Some(&mut should_stop));
            pump.publish_join_refusals();
            if let Some(outcome) = outcome {
                return outcome;
            }
            yield_now().await;
        }
    }
}

/// Host the pump in `pump` as a task of `local`: the answer is the task's handle,
/// or why the runtime's task table refused it (counted by that table; the pump, which
/// this call owns, is dropped with its cell and its group socket).
#[cfg(feature = "session-slot")]
pub fn spawn_multicast_pump<C, T, F, G, H, const MAX_PEERS: usize>(
    local: &CoopLocalSet<C>,
    pump: MulticastRef<C, T, MAX_PEERS>,
    on_event: F,
    next_tx: G,
    should_stop: H,
) -> Result<CoopLocalJoinHandle<MulticastOutcome>, MulticastSpawnRefused>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    F: FnMut(IterationEvent<'_, '_>) + 'static,
    G: FnMut() -> Option<MulticastTxOffer<'static>> + 'static,
    H: FnMut() -> bool + 'static,
{
    // Made in the cell: a future passed by value through the spawn is that size on the stack.
    local
        .spawn_local_with(move || multicast_pump_task(pump, on_event, next_tx, should_stop))
        .map_err(MulticastSpawnRefused::Task)
}

#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-push",
    not(feature = "session-slot")
))]
mod tests {
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use core::net::SocketAddr;

    use wz_runtime_coop::{ClockSource, CoopRuntime};
    use wz_session_core::driver_loop::IterationEvent;
    use wz_session_core::multicast_dispatch::{MulticastConfig, MulticastDispatcher};
    use wz_session_core::multicast_join::{encode_join_into_slice, JOIN_MAX_BYTES};
    use wz_session_core::multicast_params::{GroupJoinRule, MulticastDriveConfig, MulticastParams};
    use wz_session_core::multicast_tx::multicast_put_literal;
    use wz_session_core::owned_send::OwnedSend;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
    use wz_session_core::sn::{mask_from_res, MulticastTxConduits};
    use wz_session_core::wire_const::T_MID_JOIN;
    use wz_session_core::WhatAmI;

    use wz_session_core::multicast_reply_sink::MulticastReplyEnqueue;
    use wz_session_core::qos::Priority;

    use wz_runtime_coop::group_transport::GroupSend;

    use super::{GroupTransport, MulticastPump, MulticastReplyQueue};

    /// A clock that never moves: the beacon, due at every step, is what moves the test.
    #[derive(Clone, Default)]
    struct Frozen;

    impl ClockSource for Frozen {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// The payloads the test puts on the group, by which a datagram is told apart.
    const PAYLOADS: [&str; 4] = ["first", "second", "third", "fourth"];

    /// What the group's socket took, in order, and what it takes next.
    #[derive(Default)]
    struct Wire {
        seen: Vec<Vec<u8>>,
        /// How many more datagrams it takes before it is full.
        room: usize,
        /// The next datagram offered fails.
        fail: bool,
        /// What the group's members sent, read a datagram a step.
        inbound: VecDeque<Vec<u8>>,
    }

    struct Socket(Rc<RefCell<Wire>>);

    impl GroupTransport for Socket {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        // The beacon leaves this way, whatever room there is: where it falls among the data is
        // what is read.
        fn send_to_group(&mut self, datagram: &[u8]) {
            self.0.borrow_mut().seen.push(datagram.to_vec());
        }

        fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
            let mut wire = self.0.borrow_mut();
            if core::mem::take(&mut wire.fail) {
                return GroupSend::Failed;
            }
            if wire.room == 0 {
                return GroupSend::Full;
            }
            wire.room -= 1;
            wire.seen.push(datagram.to_vec());
            GroupSend::Sent
        }

        fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            let next = self.0.borrow_mut().inbound.pop_front();
            match next {
                Some(datagram) => {
                    f(&datagram, SocketAddr::from(([192, 0, 2, 7], 7447)));
                    true
                }
                None => false,
            }
        }
    }

    /// A group whose beacon is due at every step.
    fn params() -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: wz_session_core::session_zid::SessionZid::from_array([0xAA, 0xBB, 0xCC, 0xDD]),
            lease_ms: 5_000,
            join_interval_ms: 0,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: LinkRxConf::default(),
            join_rule: GroupJoinRule::Pico,
            max_sessions: None,
            policy: SessionPolicy::defaults(),
            limits: wz_session_core::limits::SessionLimits::BUILD,
        }
    }

    fn put(payload: &str) -> OwnedSend {
        multicast_put_literal("demo/backlog", payload.as_bytes()).expect("a put")
    }

    /// What the socket took, each as `join` or the payload of the put it carried.
    fn taken(wire: &RefCell<Wire>) -> Vec<&'static str> {
        wire.borrow()
            .seen
            .iter()
            .map(|datagram| {
                if datagram.first().is_some_and(|h| h & 0x1f == T_MID_JOIN) {
                    return "join";
                }
                PAYLOADS
                    .into_iter()
                    .find(|payload| datagram.ends_with(payload.as_bytes()))
                    .unwrap_or("other")
            })
            .collect()
    }

    /// The pump made with `params` over `socket`.
    fn pump<'a>(
        dispatcher: &'a mut MulticastDispatcher<4>,
        params: &'a MulticastParams,
        runtime: &'a CoopRuntime<Frozen>,
        socket: &'a mut Socket,
    ) -> MulticastPump<'a, Frozen, Socket, 4> {
        MulticastPump::new(
            dispatcher,
            MulticastDriveConfig {
                params,
                tick_ms: 5,
                max_iters: None,
            },
            &SessionPolicy::defaults(),
            runtime,
            socket,
        )
    }

    /// With the hold a frame the socket has no room for is held by the transmit state's driver
    /// and offered again at the next step, ahead of everything, and the beacon waits behind it; a
    /// frame whose send fails is lost and counted, and not offered again. Turned red by a pump
    /// that frames outside its transmit state (nothing would be held), a held frame overtaken by
    /// the beacon, or a failed send not counted.
    #[cfg(feature = "multicast-send-hold")]
    #[test]
    fn a_frame_the_socket_has_no_room_for_is_held_and_the_beacon_waits_behind_it() {
        let wire = Rc::new(RefCell::new(Wire {
            room: 1,
            ..Wire::default()
        }));
        let mut socket = Socket(Rc::clone(&wire));
        let params = params();
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let queue: RefCell<VecDeque<OwnedSend>> =
            RefCell::new(PAYLOADS[..2].iter().copied().map(put).collect());
        let mut next_tx = || queue.borrow_mut().pop_front();
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let mut pump = pump(&mut dispatcher, &params, &runtime, &mut socket);

        // The beacon, then the first put, which takes the room there is; the second finds none
        // and is held.
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(taken(&wire), ["join", "first"]);
        assert!(pump.tx_held());

        // Still no room: the beacon that is due waits behind the frame held.
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(taken(&wire), ["join", "first"]);

        // Room: the held frame leaves first, then the beacon.
        wire.borrow_mut().room = 8;
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(taken(&wire), ["join", "first", "second", "join"]);
        assert!(!pump.tx_held());
        assert_eq!(pump.tx_lost(), 0, "nothing was lost to a full socket");

        // A send the stack fails loses its frame: counted, and not offered again.
        queue.borrow_mut().push_back(put("fourth"));
        wire.borrow_mut().fail = true;
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(pump.tx_lost(), 1);
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(
            taken(&wire),
            ["join", "first", "second", "join", "join", "join"]
        );
    }

    /// Without the hold a frame the socket has no room for is not waited for: the pump's sends wait
    /// for nothing, so the frame is the transport's drop once it has its number, nothing is held,
    /// and what the seam yields is taken from it; a frame whose send fails is lost and counted.
    /// Turned red by a pump that keeps a refused frame of its own, waits on the socket inside its
    /// step, or leaves a failed send uncounted.
    #[cfg(not(feature = "multicast-send-hold"))]
    #[test]
    fn a_frame_the_socket_has_no_room_for_is_not_waited_for() {
        let wire = Rc::new(RefCell::new(Wire {
            room: 1,
            ..Wire::default()
        }));
        let mut socket = Socket(Rc::clone(&wire));
        let params = params();
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let queue: RefCell<VecDeque<OwnedSend>> =
            RefCell::new(PAYLOADS[..2].iter().copied().map(put).collect());
        let mut next_tx = || queue.borrow_mut().pop_front();
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let mut pump = pump(&mut dispatcher, &params, &runtime, &mut socket);

        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(taken(&wire), ["join", "first"]);
        assert!(queue.borrow().is_empty(), "the seam was drained");
        assert!(!pump.tx_held(), "nothing is held");

        wire.borrow_mut().room = 8;
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(taken(&wire), ["join", "first", "join"]);
        assert_eq!(pump.tx_lost(), 0);

        queue.borrow_mut().push_back(put("fourth"));
        wire.borrow_mut().fail = true;
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(pump.tx_lost(), 1);
        assert_eq!(taken(&wire), ["join", "first", "join", "join"]);
    }

    /// The reply queue the loop pulls from hands its items out in the order they were queued,
    /// whatever their band: it frames nothing and numbers nothing, which the loop does as it takes
    /// each.
    #[test]
    fn the_reply_queue_hands_out_its_items_in_the_order_they_were_queued() {
        let queue = MulticastReplyQueue::new();
        let mut urgent = put("second");
        urgent.priority = Priority::RealTime;
        queue.enqueue(put("first"));
        queue.enqueue(urgent);
        queue.enqueue(put("third"));
        let mut order = Vec::new();
        while let Some(item) = queue.pop() {
            order.push(item.priority);
        }
        assert_eq!(
            order,
            [Priority::DEFAULT, Priority::RealTime, Priority::DEFAULT]
        );
    }

    /// The queue holds at most `MAX_MULTICAST_REPLIES` replies: the reply past them is dropped
    /// and counted in `dropped`, and what was queued keeps its order; a reply drained frees its
    /// slot.
    #[test]
    fn a_reply_past_the_limit_is_dropped_and_counted() {
        use wz_session_core::caps::MAX_MULTICAST_REPLIES;

        let queue = MulticastReplyQueue::new();
        let sink = queue.clone();
        assert_eq!(queue.capacity(), MAX_MULTICAST_REPLIES);

        for _ in 0..MAX_MULTICAST_REPLIES {
            sink.enqueue(put("first"));
        }
        assert_eq!((queue.len(), queue.dropped()), (MAX_MULTICAST_REPLIES, 0));

        sink.enqueue(put("second"));
        assert_eq!(
            (queue.len(), queue.dropped()),
            (MAX_MULTICAST_REPLIES, 1),
            "the reply past the limit is dropped and counted"
        );

        // The reply let on once a slot is free is told apart by its band.
        let mut third = put("third");
        third.priority = Priority::RealTime;
        assert!(queue.pop().is_some());
        sink.enqueue(third);
        assert_eq!(
            (queue.len(), queue.dropped()),
            (MAX_MULTICAST_REPLIES, 1),
            "a reply drained frees its slot"
        );

        let mut last = None;
        while let Some(item) = queue.pop() {
            last = Some(item);
        }
        assert!(queue.is_empty());
        assert!(
            last.is_some_and(|send| send.priority == Priority::RealTime),
            "the reply let on after the drop is queued behind the others"
        );
    }

    /// The pump is due at its beacon, at its members' first lapse, as a link's lease is due a whole
    /// lease after its peer was heard, and on its tick only while the socket holds back a datagram
    /// of the data emit. Read on a clock that stands at 0, so the reading is what is left. Turned
    /// red by a pump that sweeps on a tick of its own (`MulticastPump::next_due_us`), or that
    /// leaves the members' lapse out of its due.
    #[test]
    fn the_pump_is_due_at_its_beacon_at_its_members_lapse_and_on_its_tick_with_a_held_datagram() {
        let wire = Rc::new(RefCell::new(Wire::default()));
        let mut socket = Socket(Rc::clone(&wire));
        let mut params = params();
        params.join_interval_ms = 10_000;
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let queue: RefCell<VecDeque<OwnedSend>> = RefCell::new(VecDeque::new());
        let mut next_tx = || queue.borrow_mut().pop_front();
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let mut pump = MulticastPump::new(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params,
                tick_ms: 5,
                max_iters: None,
            },
            &SessionPolicy::defaults(),
            &runtime,
            &mut socket,
        );

        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(
            pump.next_due_us(),
            10_000_000,
            "no member: the beacon, ten seconds on"
        );

        // With the hold a put the socket has no room for is held, and the tick offers it again;
        // without it nothing is held and nothing is due on the tick.
        queue.borrow_mut().push_back(put("first"));
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        #[cfg(feature = "multicast-send-hold")]
        {
            assert!(pump.tx_held());
            assert_eq!(pump.next_due_us(), 5_000);
            wire.borrow_mut().room = 1;
            assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        }
        assert!(!pump.tx_held());
        assert_eq!(pump.next_due_us(), 10_000_000, "CONTROL: nothing held");

        // A member's JOIN admits it, and its lease is the pump's due: heard at 0, held 5 s.
        let mut theirs = params.clone();
        theirs.zid = wz_session_core::session_zid::SessionZid::from_array([0x01, 0x02, 0x03, 0x04]);
        let mut join = [0u8; JOIN_MAX_BYTES];
        let len = encode_join_into_slice(
            &theirs,
            &MulticastTxConduits::new(mask_from_res(theirs.seq_num_res)),
            &mut join,
        )
        .expect("a JOIN");
        wire.borrow_mut().inbound.push_back(join[..len].to_vec());
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(pump.dispatcher().active_peers(), 1, "the member admitted");
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(pump.next_due_us(), 5_001_000, "the member's first lapse");
    }

    /// Each transport message the group receives is spaced on the meter its holder attached, a
    /// build without the counters too. Turned red by a pump that leaves the meter out of the
    /// recorder its receive counts on.
    #[cfg(feature = "resource-snapshot")]
    #[test]
    fn what_the_group_receives_is_spaced_on_the_meter_its_holder_attached() {
        let wire = Rc::new(RefCell::new(Wire::default()));
        let mut socket = Socket(Rc::clone(&wire));
        let params = params();
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let queue: RefCell<VecDeque<OwnedSend>> = RefCell::new(VecDeque::new());
        let mut next_tx = || queue.borrow_mut().pop_front();
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let cells = super::JoinCells::new(());
        let mut pump = MulticastPump::new(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params,
                tick_ms: 5,
                max_iters: None,
            },
            &SessionPolicy::defaults(),
            &runtime,
            &mut socket,
        );
        pump.attach_meter(super::GroupShared::of(&cells).unnamed());
        let meter = cells.meter();
        assert_eq!(meter.reading().messages, 0, "nothing received yet");

        let mut theirs = params.clone();
        theirs.zid = wz_session_core::session_zid::SessionZid::from_array([0x01, 0x02, 0x03, 0x04]);
        let mut join = [0u8; JOIN_MAX_BYTES];
        let len = encode_join_into_slice(
            &theirs,
            &MulticastTxConduits::new(mask_from_res(theirs.seq_num_res)),
            &mut join,
        )
        .expect("a JOIN");
        wire.borrow_mut().inbound.push_back(join[..len].to_vec());
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(
            meter.reading().messages,
            1,
            "the member's JOIN is a transport message the group received"
        );
    }

    /// What the group receives and sends is counted into the counters of the pump's transmit
    /// state: each datagram's bytes and each transport message decoded out of it, the network
    /// message a member's frame carried once the member's JOIN admitted it, and each beacon and
    /// frame as the socket takes it. Turned red by a pump that counts its receives apart from its
    /// sends, or a beacon or frame the counters miss.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn what_the_group_receives_and_sends_is_counted_into_the_pumps_counters() {
        use wz_session_core::frame_encode::encode_frame_with_push;
        use wz_session_core::push_build::build_push_literal;
        use wz_session_core::stats::StatMedium;

        let wire = Rc::new(RefCell::new(Wire {
            room: 1,
            ..Wire::default()
        }));
        let mut socket = Socket(Rc::clone(&wire));
        let params = params();
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let queue: RefCell<VecDeque<OwnedSend>> = RefCell::new(VecDeque::new());
        let mut next_tx = || queue.borrow_mut().pop_front();
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let mut pump = pump(&mut dispatcher, &params, &runtime, &mut socket);

        let mut theirs = params.clone();
        theirs.zid = wz_session_core::session_zid::SessionZid::from_array([0x01, 0x02, 0x03, 0x04]);
        let mut join = [0u8; JOIN_MAX_BYTES];
        let len = encode_join_into_slice(
            &theirs,
            &MulticastTxConduits::new(mask_from_res(theirs.seq_num_res)),
            &mut join,
        )
        .expect("a JOIN");
        wire.borrow_mut().inbound.push_back(join[..len].to_vec());
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        let joined = pump.stats().expect("the pump's counters").report().rx;
        assert_eq!(
            (joined.bytes, joined.t_msgs, joined.n_msgs_total()),
            (len, 1, 0),
            "the JOIN is a transport message and carries no network message"
        );

        let frame = encode_frame_with_push(
            0,
            build_push_literal("demo/stats", b"x").expect("a put"),
            true,
        );
        wire.borrow_mut().inbound.push_back(frame.clone());
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        let report = pump.stats().expect("the pump's counters").report();
        assert_eq!(report.rx.bytes, len + frame.len());
        assert_eq!(report.rx.t_msgs, 2);
        assert_eq!(
            report.rx.n_msgs_on(StatMedium::Net),
            1,
            "the member's put, counted once"
        );

        // The counters against what the socket took: its bytes and its datagrams, the beacons and
        // the put the transmit state's walk handed over.
        assert_eq!(taken(&wire), ["join", "join"]);
        queue.borrow_mut().push_back(put("first"));
        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(taken(&wire), ["join", "join", "join", "first"]);
        let sent = pump.stats().expect("the pump's counters").report().tx;
        let wire = wire.borrow();
        let bytes: usize = wire.seen.iter().map(Vec::len).sum();
        assert_eq!((sent.bytes, sent.t_msgs), (bytes, wire.seen.len()));
    }

    /// A clock that stands at one reading past its zero and counts how often it is read.
    #[derive(Clone, Default)]
    struct Counted;

    static COUNTED_READS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    impl ClockSource for Counted {
        fn now_us(&self) -> u64 {
            COUNTED_READS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            7_250
        }
    }

    /// A JOIN of the member whose zid is `01 02 03 04`, as it sends it.
    fn their_join(params: &MulticastParams) -> Vec<u8> {
        let mut theirs = params.clone();
        theirs.zid = wz_session_core::session_zid::SessionZid::from_array([0x01, 0x02, 0x03, 0x04]);
        let mut join = [0u8; JOIN_MAX_BYTES];
        let len = encode_join_into_slice(
            &theirs,
            &MulticastTxConduits::new(mask_from_res(theirs.seq_num_res)),
            &mut join,
        )
        .expect("a JOIN");
        join[..len].to_vec()
    }

    /// The pump says when it is next due with no reading of its clock, its deadlines being kept on
    /// the clock's epoch: the beacon a second past the reading the pump was made at, on a clock
    /// that does not stand at zero. Turned red by a `next_due_us` that reads the clock, or one
    /// that leaves the epoch out.
    #[test]
    fn the_pump_says_when_it_is_next_due_with_no_reading_of_its_clock() {
        use core::sync::atomic::Ordering::Relaxed;

        let wire = Rc::new(RefCell::new(Wire::default()));
        let mut socket = Socket(Rc::clone(&wire));
        let mut params = params();
        params.join_interval_ms = 1_000;
        let runtime = CoopRuntime::try_new(Counted).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut next_tx = || None::<OwnedSend>;
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let mut pump = MulticastPump::new(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params,
                tick_ms: 5,
                max_iters: None,
            },
            &SessionPolicy::defaults(),
            &runtime,
            &mut socket,
        );

        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert_eq!(taken(&wire), ["join"], "the first beacon");
        let reads = COUNTED_READS.load(Relaxed);
        assert_eq!(pump.next_due_us(), 7_250 + 1_000_000, "the next beacon");
        assert_eq!(COUNTED_READS.load(Relaxed), reads, "no reading taken");
    }

    /// The pump says whether its last step read its one datagram, where the socket may hold more,
    /// as the one step body marks it: a step that read one did, one whose receive found none did
    /// not. The CONTROL is the pump before any step. Turned red by a `read_to_bound` that reads
    /// anything but the step body's mark, or one set on every step.
    #[test]
    fn the_pump_says_whether_its_step_read_its_one_datagram() {
        let wire = Rc::new(RefCell::new(Wire::default()));
        let mut socket = Socket(Rc::clone(&wire));
        let params = params();
        let join = their_join(&params);
        wire.borrow_mut().inbound = core::iter::repeat_n(join, 1).collect();
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut next_tx = || None::<OwnedSend>;
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let mut pump = MulticastPump::new(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params,
                tick_ms: 5,
                max_iters: None,
            },
            &SessionPolicy::defaults(),
            &runtime,
            &mut socket,
        );
        assert!(!pump.read_to_bound(), "CONTROL: no step yet");

        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert!(pump.read_to_bound(), "the step read its one");
        assert_eq!(
            pump.dispatcher().active_peers(),
            1,
            "the member's JOIN read"
        );

        assert!(pump.step(&mut quiet, &mut next_tx, None).is_none());
        assert!(!pump.read_to_bound(), "a step whose receive found none");
    }
}
