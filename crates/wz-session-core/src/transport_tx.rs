// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one transport transmits with: the conduits its messages are framed in and the sequence
//! numbers its frames carry, which zenoh-pico keeps in the state every transport shares
//! (`_z_transport_common_t`) and sends with by one function whatever the transport
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`).
//!
//! Held apart from the session around it so that a transport that is not a unicast session holds
//! the same state and is written by the same walk. What its emit counts is part of it too: the
//! wire counters, the registry partition its links' cells are in and the refusals of a lend-only
//! send. The link a frame leaves by is not: a session's core is shared by every link of an
//! aggregate, so it cannot own one binding's link, and what a link compresses is the link's. What
//! a send reads of a link is the link's transmit half ([`LinkTx`]), which the link holds, and the
//! walk borrows it with the state for each send ([`TxRoute`]).
//!
//! The conduits' own types are defined here with the state that holds them: the stage of each
//! conduit ([`BatchTx`]), the windows over them, the frame numbers ([`FrameTxConduits`]), the
//! counts of where frames were written, and the values the walk hands between its steps.

use crate::link::SessionRuntime;
use crate::qos::Priority;

// A link's transport as a send place's wire, and the bytes one conduit's batches are written in.
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
mod link_place;
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
pub use link_place::{LinkLend, LinkWire};
// The keepalive reads and clears a link's `spoke` bit in one swap, which a core without
// compare-and-swap (`thumbv6m`) does not have: there it is portable-atomic's, which the crate
// depends on for every core with no 64-bit atomic, and so for that one. Chosen by the target, as
// `session_tables` chooses its counter, so a core with compare-and-swap keeps core's.
#[cfg(all(feature = "transport-keepalive", target_has_atomic = "8"))]
use core::sync::atomic::AtomicBool;
#[cfg(all(feature = "transport-keepalive", not(target_has_atomic = "8")))]
use portable_atomic::AtomicBool;

/// The transmit state of one transport.
pub struct TransportTx<R: SessionRuntime> {
    /// One lock per conduit, and the windows over them. A sender holds its conduit's lock from the
    /// mint of a frame's sequence number to the frame's emit, so the order of the numbers is the
    /// order on the wire, and a fragment chain stays whole on it.
    pub(crate) conduits: TxConduits<R>,
    /// The next sequence number of each conduit and reliability channel. Raw and monotonic: the
    /// wire value is masked to the negotiated ring where it is minted, so the counter's own wrap
    /// is the ring's successor too. The first frame takes the initial number the Open announced.
    pub(crate) frame_sn: FrameTxConduits<R::Word>,
    /// R311y9 — the transport's wire byte and message counters, on the atomics of their own: what
    /// it sends, counted where a frame is handed to its link, and what it receives, counted where
    /// `crate::drive::dispatch_datagram` reads a datagram. Read through
    /// `SessionLinkActions::stats_report`.
    #[cfg(feature = "transport-stats")]
    pub stats: crate::stats::TransportStats,
    /// R2825 — the transport's partition of the node's stats registry: the labelled families the
    /// metrics document is written from, its links' cells among them. Under a lock of its own
    /// ([`crate::link::OwnLocked`]), which a counting call takes alone, whatever holds the rest of
    /// the session: a send counts into it where it hands a frame to its link, the read where it
    /// reads one, and the session's own calls read and reset it, each on its own path. The host
    /// copies it into its registry when it answers a
    /// query and once more when the session closes
    /// ([`crate::stats_registry::StatsRegistry::set_transport_metrics`]), so no message ever
    /// takes a node-wide lock.
    #[cfg(feature = "transport-stats")]
    metrics: R::OwnLock<crate::stats_registry::TransportMetrics>,
    /// Fixed-memory step S4 — the sends a lend-only transport refused for want of a slot
    /// (`TxRefusalCounts::no_slot`) and as past its budget (`TxRefusalCounts::oversize`): a word
    /// each, counted where the refusal is raised and read by a host whenever it asks.
    #[cfg(feature = "tx-lend-only")]
    refused_no_slot: R::Word,
    #[cfg(feature = "tx-lend-only")]
    refused_oversize: R::Word,
    /// R2238 (open-debt item 580) — how many more `T_MID_FRAGMENT` messages
    /// this transport may put on the wire. Each fragment of a chain draws ONE
    /// credit through `Self::take_fragment_credit` as it is emitted;
    /// when the draw fails the chain is abandoned and the send reports
    /// [`crate::send_wire_error::SendWireError::FragmentTxBudgetExhausted`].
    ///
    /// This is wz's answer to the finite batch pool upstream fragments
    /// against (`common/pipeline.rs`, `zgetbatch_rets!`), and the reason wz
    /// needed one at all: with an unbounded writer channel
    /// (`wz-runtime-tokio/src/serial_pipeline.rs`, `link_pipeline.rs` and
    /// their siblings all take `mpsc::unbounded_channel`) and a
    /// build-the-whole-chain-first encoder, there was no state in which some
    /// fragments had been sent and the rest could not be — so there was no
    /// place to report a chain abandon from, whatever the encoder could
    /// spell. The budget is what makes that state REACHABLE, and reaching it
    /// deterministically is what a gate can assert on.
    ///
    /// ⚠ It is a SESSION-wide resource, not a per-chain allowance, and the
    /// distinction is load-bearing rather than stylistic. A per-chain
    /// allowance would be knowable before the walk began, and the honest
    /// implementation of it would be a pre-check that refuses the whole
    /// message and emits nothing — which never reaches the mid-chain state
    /// at all. Shared, the credit another sender takes between two of this
    /// chain's fragments is not predictable from inside the chain, so the
    /// walk must stream and find out, exactly as upstream's does.
    ///
    /// The stop fragment itself does NOT draw a credit: it is the abandon
    /// NOTICE, not chain payload, and a budget that could not afford to say
    /// it had run out would leave the peer holding the buffer this whole
    /// mechanism exists to release. Upstream draws its stop batch outside
    /// the pool for the same reason (`WBatch::new_ephemeral`).
    ///
    /// `usize::MAX` (the default) means "unbounded" and is never decremented,
    /// so a host that never calls
    /// `SessionLinkActions::set_fragment_tx_budget`
    /// keeps the pre-existing behavior byte for byte. A message whose queue does not credit its
    /// fragments (the `tx-fragment-credit` policy off) draws on none of it.
    ///
    /// Under a lock and not an atomic: ARMv6-M has no `target_has_atomic = "ptr"`.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "tx-fragment-credit",
        any(
            feature = "session-unicast",
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    fragment_credit: R::Mutex<usize>,
    /// The shape the transport's links' queues took when it was established
    /// (`SessionInitParams::tx_queue`'s `shape`), which a sender that may not wait asks before it
    /// begins a fragment chain: a chain longer than its lane holds is not begun. `None` until the
    /// transport's send limits are settled, when no data frame is sent. A lock of its own
    /// ([`crate::link::OwnLocked`]): the session settles it where the link is established, and a
    /// send of any thread reads it with only that send's locks held.
    #[cfg(all(
        feature = "alloc",
        feature = "transport-fragmentation",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token"
        )
    ))]
    lanes: R::OwnLock<Option<crate::link::TxQueueShape>>,
}

impl<R: SessionRuntime> TransportTx<R> {
    /// Every conduit empty and its window closed, every channel at `initial_sn`, nothing
    /// counted, and the registry's cells in `metrics`, the partition the transport's first link
    /// was opened in.
    pub fn new(
        initial_sn: u64,
        #[cfg(feature = "transport-stats")] metrics: crate::stats_registry::TransportMetrics,
    ) -> Self {
        Self {
            conduits: TxConduits::new(),
            frame_sn: FrameTxConduits::new(initial_sn),
            #[cfg(feature = "transport-stats")]
            stats: crate::stats::TransportStats::default(),
            #[cfg(feature = "transport-stats")]
            metrics: R::own_lock(metrics),
            #[cfg(feature = "tx-lend-only")]
            refused_no_slot: <R::Word as crate::runtime_cell::WordCell>::new(0),
            #[cfg(feature = "tx-lend-only")]
            refused_oversize: <R::Word as crate::runtime_cell::WordCell>::new(0),
            // Unbounded until a host declares a budget.
            #[cfg(all(
                feature = "transport-fragmentation",
                feature = "tx-fragment-credit",
                any(
                    feature = "session-unicast",
                    feature = "codec-push",
                    feature = "codec-request",
                    feature = "codec-response",
                    feature = "codec-response-final",
                    feature = "declare-keyexpr",
                    feature = "declare-subscriber",
                    feature = "declare-queryable",
                    feature = "declare-token",
                    feature = "declare-interest",
                    feature = "liveliness-token",
                )
            ))]
            fragment_credit: R::new_mutex(usize::MAX),
            #[cfg(all(
                feature = "alloc",
                feature = "transport-fragmentation",
                any(
                    feature = "codec-push",
                    feature = "codec-request",
                    feature = "codec-response",
                    feature = "codec-response-final",
                    feature = "declare-keyexpr",
                    feature = "declare-subscriber",
                    feature = "declare-queryable",
                    feature = "declare-token",
                    feature = "declare-interest",
                    feature = "liveliness-token"
                )
            ))]
            lanes: R::own_lock(None),
        }
    }

    /// Back to the state [`Self::new`] builds, for a session that opens its transport again. A
    /// frame open in a lent slot is given back to its lender by the caller first: the lender is a
    /// link, which this state does not hold. The counters are kept: they are the session's whole
    /// history, which a reopen continues.
    #[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
    pub(crate) fn reset(&self, initial_sn: u64) {
        self.conduits.reset();
        self.frame_sn.reset(initial_sn);
    }

    /// Declare how many more fragments this transport may send, or `usize::MAX` for no bound;
    /// it both sets and refills the credit.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "tx-fragment-credit",
        feature = "session-unicast"
    ))]
    pub(crate) fn set_fragment_credit(&self, fragments: usize) {
        R::with_mutex_mut(&self.fragment_credit, |slot| *slot = fragments);
    }

    /// The fragments this transport may still send, `usize::MAX` when no bound was declared.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "tx-fragment-credit",
        feature = "session-unicast"
    ))]
    pub(crate) fn fragment_credit(&self) -> usize {
        R::with_mutex_mut(&self.fragment_credit, |slot| *slot)
    }

    /// Draw ONE fragment credit, reporting whether it was available. The unbounded default
    /// (`usize::MAX`) always succeeds and is never decremented, so an unconfigured transport can
    /// neither run out nor count itself down into a false exhaustion. Gated as its one caller,
    /// the fragment walk, is: fragmentation with no sender compiles no walk.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "tx-fragment-credit",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    pub(crate) fn take_fragment_credit(&self) -> bool {
        R::with_mutex_mut(&self.fragment_credit, |slot| {
            if *slot == usize::MAX {
                return true;
            }
            if *slot == 0 {
                return false;
            }
            // Not zero, checked above.
            *slot = slot.wrapping_sub(1);
            true
        })
    }

    /// Record the shape the transport's links' queues take, once its send limits are settled.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        feature = "transport-fragmentation",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token"
        )
    ))]
    pub(crate) fn shape_lanes(&self, shape: crate::link::TxQueueShape) {
        R::with_own_lock(&self.lanes, |lanes| *lanes = Some(shape));
    }

    /// The bytes the queue a frame of `priority` goes to holds before it refuses one
    /// ([`crate::link::TxQueueShape::lane_bytes`]); no bound before the shape is recorded.
    #[cfg(all(
        feature = "alloc",
        feature = "transport-fragmentation",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token"
        )
    ))]
    pub(crate) fn lane_bytes(&self, priority: crate::qos::Priority) -> usize {
        R::with_own_lock(&self.lanes, |lanes| {
            lanes.map_or(usize::MAX, |shape| shape.lane_bytes(priority))
        })
    }

    /// The transport's registry partition, lent to `f` under its lock. `f` takes no other lock.
    #[cfg(feature = "transport-stats")]
    #[inline]
    pub(crate) fn metrics<U>(
        &self,
        f: impl FnOnce(&mut crate::stats_registry::TransportMetrics) -> U,
    ) -> U {
        R::with_own_lock(&self.metrics, f)
    }

    /// R2825 — record on `link`'s cells in this transport's partition. A link without a slot
    /// records nothing (see [`LinkTx::stats_slot`]).
    #[cfg(feature = "transport-stats")]
    pub(crate) fn record_on_link(
        &self,
        link: &LinkTx<R>,
        record: impl FnOnce(
            &mut crate::stats_registry::TransportMetrics,
            crate::stats_registry::LinkSlot,
        ),
    ) {
        let Some(slot) = link.stats_slot() else {
            return;
        };
        self.metrics(|metrics| record(metrics, slot));
    }

    /// R2371 / R2825 (`transport-stats`) — charge ONE write handed to `link` to the counters, on
    /// the side the driver's `outcome` puts it: the one definition of a sent write, which the
    /// walk's emit charges for every frame and a group charges for the transport messages it hands
    /// its link past the walk ([`GroupTx::count_control`]).
    ///
    /// A write the driver ACCEPTED is one transport message of `wire_bytes` on the wire, counted
    /// in the wire counters and on the link's registry cells (`bytes`, `transport_message`,
    /// upstream's `LinkStats` pair). A write it REFUSED reached no wire: it charges `n_dropped`
    /// and leaves `bytes` and `t_msgs` alone, and upstream's registry has no family for a
    /// driver's refusal. One write is one transport message in this tree (the `crate::stats`
    /// module docs on `t_msgs`); the bytes travel with a drop because `StatDrop` takes both.
    #[cfg(feature = "transport-stats")]
    #[inline]
    pub(crate) fn count_wire(
        &self,
        link: &LinkTx<R>,
        wire_bytes: usize,
        outcome: crate::link::LinkSendOutcome,
    ) {
        match outcome {
            crate::link::LinkSendOutcome::Sent => {
                self.stats.inc_tx(wire_bytes);
                self.record_on_link(link, |metrics, slot| {
                    let tx = crate::stats_registry::StatsDirection::Tx;
                    metrics.inc_bytes(tx, slot, wire_bytes as u64);
                    metrics.inc_transport_message(tx, slot, 1);
                });
            }
            crate::link::LinkSendOutcome::Dropped(_) => {
                self.stats
                    .inc_tx_drop(crate::stats::StatDrop::Transport, 1, wire_bytes)
            }
        }
    }

    /// R311y205 (transport-multilink IMPL-2b-iii) — emit a wire batch on ONE specific link: mark
    /// THAT link's line as spoken (per-link keepalive suppression), apply the link's
    /// compression, hand the bytes to its driver, and count the write on this transport. The
    /// single seam every send of a session funnels through (the reliability-routed data send and
    /// the per-link keepalive and close), so every TX path stamps the link it actually used.
    ///
    /// R311y516 — the establishment codecs are ROLE-CONJOINED: both funnels into this seam are
    /// themselves role-gated, so an establishment codec with neither unicast role reaches it from
    /// nowhere.
    #[cfg(any(
        all(
            feature = "session-unicast",
            any(
                all(
                    any(feature = "codec-init-body", feature = "codec-open-body"),
                    any(feature = "session-unicast-open", feature = "session-unicast-accept")
                ),
                feature = "codec-close",
                feature = "transport-keepalive",
            )
        ),
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-interest",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "transport-batching",
    ))]
    // Out of line: every send path ends here, and a copy inlined into each of them cost more
    // than the call.
    #[inline(never)]
    pub(crate) fn emit_on_link(
        &self,
        link: &LinkTx<R>,
        bytes: &[u8],
        lent: Option<&mut crate::tx_lease::TxLease<'_, R::Driver>>,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        // The frame carries no sequence number and may overtake what the link has queued
        // (`BoxedLinkDriver::send_urgent`); only the keepalive says so.
        urgent: bool,
    ) -> bool {
        // ARCHITECTURE section 9.1 — when the caller encoded the frame into a
        // slot THIS link lent (`lent`), the frame IS that slot's bytes, `bytes`
        // is empty, and the slot is handed to the link instead of a copy of it.
        // Every other step is shared: the stamp, the compression decision that
        // needs the bytes, the stats and the link-liveness disposition below,
        // which is why the lent send is a parameter of this seam and not a
        // second one that would have to repeat them.
        let frame: &[u8] = match &lent {
            Some(slot) => slot.as_slice(),
            None => bytes,
        };
        // The keepalive asks whether the LINE spoke in its tick. A driver that writes inline
        // spoke at the hand-over, so every frame marks it. A driver with a queue speaks later,
        // when its writer gets to the frame, and says so itself
        // ([`BoxedLinkDriver::ms_since_wire_write`], which `keepalive_wake_deadline` reads):
        // only a control frame marks here, and a data frame waiting in the queue is not activity
        // the peer can hear.
        //
        // A frame of a class the link carries apart ([`BoxedLinkDriver::carries_apart`]) is
        // not the link's line speaking: the peer leases that carriage on its own, the driver
        // reports its writes per class, and a mark here would hold the link's own keepalive
        // back while its streams are silent.
        #[cfg(all(feature = "transport-keepalive", feature = "link-wire-reports"))]
        {
            let facts = link.facts();
            if !facts.carries_apart(reliability)
                && (priority == crate::qos::Priority::Control || !facts.reports_wire_writes())
            {
                link.spoke
                    .store(true, core::sync::atomic::Ordering::Relaxed);
            }
        }
        // Without `link-wire-reports` no driver has a queue or a carriage apart to report, so
        // every frame handed over is the line speaking.
        #[cfg(all(feature = "transport-keepalive", not(feature = "link-wire-reports")))]
        link.spoke
            .store(true, core::sync::atomic::Ordering::Relaxed);

        // Each write handed over is charged on the side its outcome puts it
        // ([`Self::count_wire`]); without `transport-stats` nothing is charged.
        let count_tx_wire = |_wire_bytes: usize, _outcome: crate::link::LinkSendOutcome| {
            #[cfg(feature = "transport-stats")]
            self.count_wire(link, _wire_bytes, _outcome);
        };
        // R2423 (open-debt item 688) — a REFUSED write also has a LIVENESS
        // meaning, and until this round nothing read it. `WriterGone` is
        // produced by SEVEN production drivers — five tokio pipelines
        // (stream, udp, ws, serial, quic-datagram), the accept-side glue, and
        // the lwIP driver; the eighth, `wz-capi-core`'s `InertLinkDriver`, feeds
        // no channel and so has no writer to lose. A send whose link was retired
        // under its half answers `WriterGone` too (`LinkTx::hold`), which is the
        // case that needs this disposition most: a RECONNECTING session is the
        // likeliest one to be holding a dead writer.
        //
        // Every one of those refusals was consumed ONLY by the counter above,
        // which is
        // `transport-stats`-gated. On a DEFAULT build the drop was therefore
        // observed by nothing at all, while
        // [`LinkDropCause::WriterGone`]'s own doc said the writes keep dropping
        // "until the session notices the link is down" — a clause naming a
        // mechanism that did not exist.
        //
        // What that cost: the F2 gate ([`Self::session_send_available`]) exists
        // so a data send "rejects typed rather than vanishing into a dead writer
        // channel", but it reads ESTABLISHMENT state only. A sealed writer
        // (`WriterHandle`'s drop, R2367) is a second way for that channel to die
        // and the gate could not see it, so between the seal and the FSM's
        // terminal every send returned success while reaching no wire —
        // `declare_subscriber` answered `Ok` for a subscription whose `Declare`
        // never left the host. wz's REST bridge then served `200 OK` on an SSE
        // stream that could only ever carry keepalives, which is what a consumer
        // reported against a genuine zenohd on 2026-09-07.
        //
        // The disposition is per-cause and the match is EXHAUSTIVE on purpose: a
        // later variant cannot inherit "counted, then ignored" by default, it has
        // to be decided here (`link_drop_disposition_gate.py` grades that the
        // decision is also WITNESSED, exhaustiveness being a decision and not a
        // proof that either arm fires).
        let dispose = |outcome: crate::link::LinkSendOutcome| {
            let crate::link::LinkSendOutcome::Dropped(cause) = outcome else {
                return;
            };
            // Every cause is a frame the link did not write, whatever it means for the link.
            #[cfg(feature = "link-loss-count")]
            crate::runtime_cell::WordCell::fetch_add(
                &link.lost,
                1,
                core::sync::atomic::Ordering::Relaxed,
            );
            match cause {
                // TERMINAL for this link: the writer task is gone, so every
                // later write drops identically. Closing the per-link F2 gate is
                // what makes the NEXT send reject typed. Per-link, so a
                // `transport-multilink` session fails the send OVER to a
                // surviving link (`session_send_available` ORs the set) instead
                // of emitting into a dead one.
                crate::link::LinkDropCause::WriterGone => {
                    link.transport_available.close();
                }
                // NOT terminal, and deliberately not gated: one frame exceeded
                // what this link can put in a single write. The link is healthy
                // and the next, smaller write succeeds — closing the gate here
                // would turn a single oversize frame into a dead session.
                crate::link::LinkDropCause::Oversize => {}
                // NOT terminal either: the link had no buffer to give for this
                // frame at this moment. Its pool refills as frames are written,
                // so the next send finds a slot; closing the gate would turn a
                // dry pool into a dead session. (The lend-only profile raises
                // this itself, before a write; a driver that can take a write
                // only into a buffer of its own may report it here.)
                crate::link::LinkDropCause::NoTxSlot => {}
                // NOT terminal either: a datagram the link has no room for at this moment is
                // lost, as a datagram is, and the link takes the next one once it has room;
                // closing the gate would turn one full buffer into a dead session.
                crate::link::LinkDropCause::NoRoom => {}
            }
        };
        // transport-compression — once compression is ACTIVE, every
        // post-establishment batch is lz4-wrapped here (the wz analogue of
        // zenoh's finalize-then-write-to-link), and the link layer then
        // length-frames the [BatchHeader][payload] (zenoh's
        // [length][header][payload]). Every condition — negotiated,
        // post-establishment, and NOT on a lean lowlatency link — lives in
        // `compresses_batches`, which the RX un-wrap consults too so the two
        // directions cannot disagree. R311y434 added the lowlatency conjunct: wz
        // used to wrap OUTSIDE the lean encode, which no zenoh peer can read.
        //
        // Fixed-memory step S4 -- the compressed copy of a frame is built in a
        // vector, and the lend-only profile has no heap to build it on and no
        // second slot to build it in: the frame is not sent (the lent slot is
        // dropped unsent when this call returns, which gives it back to its
        // link), counted as a refusal. An image that turns `tx-lend-only` on
        // does not negotiate compression; this arm is what keeps a build that
        // has both honest about it.
        #[cfg(all(feature = "transport-compression", feature = "tx-lend-only"))]
        if link.compresses_batches() {
            // Encoded for the link and not written: lost to it, as well as refused.
            #[cfg(feature = "link-loss-count")]
            crate::runtime_cell::WordCell::fetch_add(
                &link.lost,
                1,
                core::sync::atomic::Ordering::Relaxed,
            );
            let _ = self.refuse(crate::link::LinkDropCause::NoTxSlot);
            return false;
        }
        #[cfg(all(feature = "transport-compression", not(feature = "tx-lend-only")))]
        if link.compresses_batches() {
            // A lent slot is NOT sent here: the wire bytes are the compressed
            // copy, so the slot goes back to its link before the copy is
            // handed over, which a link that copies bytes into a slot of its
            // own may need it for.
            let wrapped = crate::compression::compress_batch(frame);
            if let Some(slot) = lent {
                slot.give_back();
            }
            // transport-stats — count the ACTUAL wire bytes (post-compression).
            let outcome = match link.hold() {
                Some(driver) if urgent => {
                    crate::link::BoxedLinkDriver::send_urgent(&*driver, &wrapped, reliability)
                }
                Some(driver) => crate::link::BoxedLinkDriver::send_prioritized(
                    &*driver,
                    &wrapped,
                    reliability,
                    priority,
                ),
                None => {
                    crate::link::LinkSendOutcome::Dropped(crate::link::LinkDropCause::WriterGone)
                }
            };
            count_tx_wire(wrapped.len(), outcome);
            dispose(outcome);
            return outcome == crate::link::LinkSendOutcome::Sent;
        }
        let wire_len = frame.len();
        let outcome = match lent {
            // The slot the frame was encoded into goes to the link as it is.
            Some(slot) => slot.hand_over(reliability, priority),
            // Resolved per send: a link retired under the half answers as one whose writer is
            // gone, which the disposal below takes as it takes a driver's own.
            None => match link.hold() {
                Some(driver) if urgent => {
                    crate::link::BoxedLinkDriver::send_urgent(&*driver, bytes, reliability)
                }
                Some(driver) => crate::link::BoxedLinkDriver::send_prioritized(
                    &*driver,
                    bytes,
                    reliability,
                    priority,
                ),
                None => {
                    crate::link::LinkSendOutcome::Dropped(crate::link::LinkDropCause::WriterGone)
                }
            },
        };
        count_tx_wire(wire_len, outcome);
        dispose(outcome);
        outcome == crate::link::LinkSendOutcome::Sent
    }

    /// Fixed-memory step S4 — the answer of a lend-only send the link took no slot for: the
    /// cause, counted ([`Self::refusals`]) and, under `transport-stats`, as the dropped
    /// transport message it is, so a dry pool is visible and never silent. Returns `cause` so a
    /// sender hands it on in one expression.
    ///
    /// `WriterGone` is not a refusal the transport raises (a driver's writer is gone: the emit's
    /// disposition closes the gate on it) and is not counted as one.
    #[cfg(all(
        feature = "tx-lend-only",
        any(
            // The session's own sends, and the compression arm of `emit_on_link`, which is
            // compiled where that seam is (its union, which `transport-keepalive` joins).
            all(
                feature = "session-unicast",
                any(
                    all(
                        any(feature = "codec-init-body", feature = "codec-open-body"),
                        any(feature = "session-unicast-open", feature = "session-unicast-accept")
                    ),
                    feature = "codec-close",
                    all(feature = "transport-compression", feature = "transport-keepalive"),
                )
            ),
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
            feature = "transport-batching",
        )
    ))]
    // Out of line, as the emit is: every lend-only refusal reaches it.
    #[inline(never)]
    pub(crate) fn refuse(&self, cause: crate::link::LinkDropCause) -> crate::link::LinkDropCause {
        let word = match cause {
            crate::link::LinkDropCause::NoTxSlot => Some(&self.refused_no_slot),
            crate::link::LinkDropCause::Oversize => Some(&self.refused_oversize),
            // A driver's answers, never a refusal of the session's own.
            crate::link::LinkDropCause::WriterGone | crate::link::LinkDropCause::NoRoom => None,
        };
        if let Some(word) = word {
            crate::runtime_cell::WordCell::fetch_add(
                word,
                1,
                core::sync::atomic::Ordering::Relaxed,
            );
        }
        #[cfg(feature = "transport-stats")]
        self.stats
            .inc_tx_drop(crate::stats::StatDrop::Transport, 1, 0);
        cause
    }

    /// Fixed-memory step S4 — the sends this lend-only transport refused, by cause: see
    /// [`TxRefusalCounts`]. Each count wraps at its width, as a counter a host diffs does.
    #[cfg(feature = "tx-lend-only")]
    pub fn refusals(&self) -> TxRefusalCounts {
        let read = |word: &R::Word| {
            crate::runtime_cell::WordCell::load(word, core::sync::atomic::Ordering::Relaxed) as u32
        };
        TxRefusalCounts {
            no_slot: read(&self.refused_no_slot),
            oversize: read(&self.refused_oversize),
        }
    }
}

/// The transmit half of one link: what a send reads and writes of the link it leaves by. The
/// link holds it (`crate::session_actions::LinkState::tx`) and the walk borrows it alone
/// ([`TxRoute::own`]), so a transport that is not a unicast session makes the transmit half of
/// its link and nothing of a unicast link. zenoh-pico keeps the same beside the transport's
/// state: the link and whether the line spoke
/// (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `volatile bool _transmitted;`).
pub struct LinkTx<R: SessionRuntime> {
    /// The handle on the link this half sends by ([`SessionRuntime::LinkPlace`]), resolved by
    /// each send under the place's hold ([`Self::hold`]): the half keeps no link of its own.
    place: R::LinkPlace,
    /// The facts of the link the session reads ([`crate::link_facts`]), written from the driver
    /// where the link was placed and again by the placement of the next one
    /// ([`Self::place_facts`]); no read of them asks the driver.
    facts: crate::link_facts::PlacedFacts<R>,
    /// F2 — is the transport currently accepting data sends? `false` at
    /// construction: data leaves only over an established link, as upstream's
    /// transport exists only once the Open exchange is over
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs`
    /// @ `let oack_out = step!(fsm.recv_open_ack((&mut link_unicast, &mut state)).await);`
    /// precedes `.init_transport_unicast(`), `false` again when
    /// the FSM releases the link (`release_link`, Closing/Closed entry)
    /// or the reconnect supervisor tears the transport down for re-dial
    /// (`SessionLinkActions::reset_for_reopen`), `true` again when Established
    /// (re-)enters (`SessionLinkActions::enter_established`). The
    /// `SessionLinkActions::dispatch_network_message_at` chokepoint gates on it
    /// so a data send inside the RECONNECTING window rejects typed
    /// ([`crate::send_wire_error::SendWireError::TransportUnavailable`]) instead of silently
    /// vanishing into a dead writer channel — zenoh-pico's tx path fails
    /// on the dead transport's mutex/NULL
    /// (`_Z_ERR_TRANSPORT_NOT_AVAILABLE`); the handshake / CLOSE
    /// transport messages bypass the chokepoint and stay ungated.
    ///
    /// A [`crate::send_gate::SendGate`] and not a lock: every data send reads it, and nothing
    /// reads and writes it in one step.
    pub transport_available: crate::send_gate::SendGate,
    /// Whether the session asked its link to leave every data frame to the link's own writer
    /// ([`crate::link::BoxedLinkDriver::tx_writer_only`]): the ask outlives the link it was made
    /// of, and is made again of each link placed after it.
    writer_only: R::Flag,
    /// Whether the line spoke in the keepalive tick that runs: set by every frame this link
    /// hands its driver as the line's speech (`TransportTx::emit_on_link`) and read and
    /// cleared where the tick ends, which sends a KeepAlive only when it is clear. A bit and not a
    /// stamp: zenoh-pico's `_transmitted` flag (`src/transport/common/tx.c`), so the send path
    /// writes one word and reads no clock.
    #[cfg(feature = "transport-keepalive")]
    pub spoke: AtomicBool,
    /// Whether this link's batches leave compressed and are read so: settled where the link is
    /// established, from the capability its session negotiated, and withdrawn by a reopen
    /// (`SessionLinkActions::compresses_batches`). The link's and not
    /// the session's, as upstream's batch configuration is a link's: a link that joins an
    /// aggregate writes its handshake bare while another link of the session compresses, and a
    /// frame is written as the link it leaves by compresses.
    #[cfg(feature = "transport-compression")]
    compresses: R::Flag,
    /// R2825 (`transport-stats`) — this link's slot in the stats partition of
    /// the core that records on it, or `None` when the driver names no
    /// endpoints (the test doubles, the MCU drivers) and so has no link labels.
    ///
    /// Interior-mutable because the core that records can CHANGE: a link that
    /// joins a multilink aggregate is re-opened in the PRIMARY's partition and
    /// its slot rewritten there, since the slot is an index into one
    /// partition and means nothing in another. A word of the runtime's
    /// (`LinkSlot::word_of`) and not a lock: every send that counts on the link reads it, and it
    /// is written whole where the link is placed or joins an aggregate, so a load serves a send
    /// and no lock is taken for it.
    #[cfg(feature = "transport-stats")]
    stats_slot: R::Word,
    /// R3122 (session-extshm) -- this link's handoff as a SENDER: the counters its Open message
    /// declared to its peer and the chunks kept confirmed against them, or `None` when the
    /// message declared the block `Disabled` (a link that is not reliable, an authenticator that
    /// operates none) or has not been sent. It belongs to the LINK, as upstream's does
    /// (`io/zenoh-transport/src/common/shm/interop.rs` @ `pub struct LinkShmHandoffConfig {`): a
    /// second link of a session declares counters of its own, and what one link is owed is
    /// neither forgotten nor confused by the other's establishment. Replaced by every Open
    /// message the link sends, which drops the previous lease and returns its counters.
    #[cfg(feature = "session-extshm")]
    pub shm_tx: R::Mutex<Option<alloc::sync::Arc<dyn crate::extshm::ShmTxHandoff>>>,
    /// ARCHITECTURE section 9.1 -- the slots THIS link lent for batch frames
    /// still open, one record per TX conduit (the conduit's index). A batching
    /// window opens a conduit's frame in a slot of the link that conduit routes
    /// to; the frame itself, with where the slot's memory is, is the conduit's
    /// (`BatchStage::lent`), so the calls that fill it take no lock of the link's
    /// and ask its driver nothing, and the record here says which link lent it.
    /// Written when the frame opens and cleared before its slot is sent or given
    /// back, so a record that names the slot is what says it is still lent.
    ///
    /// On the LINK and not in the stage, for three reasons that are one: only the
    /// lending driver can send or abort the slot; a record kept where the slot
    /// came from cannot be mistaken for another link's, whatever the link set of
    /// an aggregated session does meanwhile; and when the link itself goes, its
    /// drop gives back whatever it still holds, so no path leaks a slot.
    #[cfg(feature = "transport-tx-lend")]
    pub(crate) batch_slots: [LentRecord<R::Word>; TX_CONDUITS],
    /// The frames the session handed this link that it did not write ([`Self::lost_frames`]),
    /// counted where the emit learns it (`TransportTx::emit_on_link`). The half's and not the
    /// transport's: an aggregate's links lose apart, and a program asks of one link.
    #[cfg(feature = "link-loss-count")]
    lost: R::Word,
}

impl<R: SessionRuntime> LinkTx<R> {
    /// The transmit half of a link over `driver` that is not established: its send gate closed,
    /// its line silent, its batches bare, no shared-memory handoff and no slot lent. `stats_slot`
    /// is the link's cells in the partition of the transport that records on it, `None` for a
    /// driver that names no endpoints.
    #[inline]
    pub fn new(
        driver: R::LinkSink,
        #[cfg(feature = "transport-stats")] stats_slot: Option<crate::stats_registry::LinkSlot>,
    ) -> Self {
        Self::over_place(
            R::place_link(driver),
            #[cfg(feature = "transport-stats")]
            stats_slot,
        )
    }

    /// [`Self::new`] over a link already placed: `place`, whose link's facts are written from
    /// the link it holds ([`crate::link_facts::PlacedFacts::placed_in`]).
    #[inline]
    pub fn over_place(
        place: R::LinkPlace,
        #[cfg(feature = "transport-stats")] stats_slot: Option<crate::stats_registry::LinkSlot>,
    ) -> Self {
        let facts = crate::link_facts::PlacedFacts::placed_in(&place);
        Self {
            place,
            facts,
            transport_available: crate::send_gate::SendGate::new(false),
            writer_only: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            #[cfg(feature = "transport-keepalive")]
            spoke: AtomicBool::new(false),
            #[cfg(feature = "transport-compression")]
            compresses: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            #[cfg(feature = "transport-stats")]
            stats_slot: <R::Word as crate::runtime_cell::WordCell>::new(
                crate::stats_registry::LinkSlot::word_of(stats_slot),
            ),
            #[cfg(feature = "session-extshm")]
            shm_tx: R::new_mutex(None),
            #[cfg(feature = "transport-tx-lend")]
            batch_slots: core::array::from_fn(|_| LentRecord::new()),
            #[cfg(feature = "link-loss-count")]
            lost: <R::Word as crate::runtime_cell::WordCell>::new(0),
        }
    }

    /// The frames the session handed this link that it did not write: each write the driver
    /// answered dropped, whatever the cause (a writer gone, a frame past what one write holds, no
    /// buffer to write it in), and each frame a lend-only send gave up after it was encoded for
    /// the link. Kept across a reconnect's placement, as the link's place is. A word wide, so it
    /// does not wrap in any life a link has.
    #[cfg(feature = "link-loss-count")]
    pub fn lost_frames(&self) -> u64 {
        crate::runtime_cell::WordCell::load(&self.lost, core::sync::atomic::Ordering::Relaxed)
    }

    /// The link this half sends by, resolved under its place's hold, which the answer keeps until
    /// it is dropped; `None` once the link was retired, which a send answers as a link whose writer
    /// is gone (`LinkDropCause::WriterGone`).
    #[inline]
    pub fn hold(&self) -> Option<R::LinkHold<'_>> {
        R::hold_link(&self.place)
    }

    /// The handle this half keeps on its link.
    pub fn place(&self) -> &R::LinkPlace {
        &self.place
    }

    /// The scalar facts of the link, as its placement copied them.
    #[inline]
    pub fn facts(&self) -> &crate::link_facts::FactWords<R::Word> {
        self.facts.words()
    }

    /// The link's slot in the registry partition that records on it, `None` where it has none:
    /// one load of its word.
    #[cfg(feature = "transport-stats")]
    #[inline]
    pub(crate) fn stats_slot(&self) -> Option<crate::stats_registry::LinkSlot> {
        crate::stats_registry::LinkSlot::of_word(crate::runtime_cell::WordCell::load(
            &self.stats_slot,
            core::sync::atomic::Ordering::Acquire,
        ))
    }

    /// Write the link's slot, `None` for none: one store of its word. Its one reader is a link
    /// joining a session's aggregate (`SessionLinkActions::add_link`), which reopens the link in the
    /// aggregate's partition.
    #[cfg(all(
        feature = "transport-stats",
        feature = "transport-multilink",
        feature = "storage-profile",
        feature = "session-unicast"
    ))]
    pub(crate) fn set_stats_slot(&self, slot: Option<crate::stats_registry::LinkSlot>) {
        crate::runtime_cell::WordCell::store(
            &self.stats_slot,
            crate::stats_registry::LinkSlot::word_of(slot),
            core::sync::atomic::Ordering::Release,
        );
    }

    /// Take the link's slot out, leaving none: the slot it held, `None` where it held none. One
    /// exchange of its word, so two takes never both answer the slot. Its one reader is a link
    /// leaving a session's aggregate (`SessionLinkActions::del_link`).
    #[cfg(all(
        feature = "transport-stats",
        feature = "transport-multilink",
        feature = "storage-profile",
        feature = "session-unicast"
    ))]
    pub(crate) fn take_stats_slot(&self) -> Option<crate::stats_registry::LinkSlot> {
        use crate::runtime_cell::WordCell;
        use core::sync::atomic::Ordering;
        let mut word = self.stats_slot.load(Ordering::Acquire);
        loop {
            match self
                .stats_slot
                .compare_exchange(word, 0, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(held) => return crate::stats_registry::LinkSlot::of_word(held),
                Err(now) => word = now,
            }
        }
    }

    /// The two ends of the link this half sends by, asked of the link itself under its place's
    /// hold and lent to `read`: `None` for a link that names none
    /// ([`crate::link::BoxedLinkDriver::link_ends`]) and for a place that resolves to no link, one
    /// retired. Asked when read and not copied where the link is placed, since no send reads them
    /// (`crate::link_facts`).
    pub fn with_ends<X>(&self, read: impl FnOnce(Option<crate::link::LinkEnds<'_>>) -> X) -> X {
        match self.hold() {
            Some(link) => read(crate::link::BoxedLinkDriver::link_ends(&*link)),
            None => read(None),
        }
    }

    /// The subject of the link this half sends by, asked of the link itself under its place's hold
    /// and lent to `read`, as its ends are ([`Self::with_ends`]).
    #[cfg(feature = "alloc")]
    pub fn with_subject<X>(&self, read: impl FnOnce(Option<&crate::link::LinkSubject>) -> X) -> X {
        match self.hold() {
            Some(link) => read(crate::link::BoxedLinkDriver::link_subject(&*link)),
            None => read(None),
        }
    }

    /// Write the facts of the link placed in this half's place, the link a reconnect dialled,
    /// from that link: what every read of the facts answers from here on. Called while no frame
    /// is sent on the link, its send gate closed.
    pub fn place_facts(&self) {
        self.facts.place_in(&self.place);
    }

    /// Ask the link this half sends by to leave every data frame to its own writer, and remember
    /// the ask for each link placed after it ([`Self::ask_placed`]).
    pub fn ask_writer_only(&self) {
        crate::runtime_cell::FlagCell::store(
            &self.writer_only,
            true,
            core::sync::atomic::Ordering::Release,
        );
        if let Some(link) = self.hold() {
            crate::link::BoxedLinkDriver::tx_writer_only(&*link);
        }
    }

    /// Ask the link just placed in this half's place what the session asked of the links before
    /// it: to leave its data frames to its writer, once asked.
    pub fn ask_placed(&self) {
        if !crate::runtime_cell::FlagCell::load(
            &self.writer_only,
            core::sync::atomic::Ordering::Acquire,
        ) {
            return;
        }
        if let Some(link) = self.hold() {
            crate::link::BoxedLinkDriver::tx_writer_only(&*link);
        }
    }

    /// Whether this link's batches are compressed (its `compresses`).
    #[cfg(all(
        feature = "transport-compression",
        any(
            feature = "session-unicast",
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
            feature = "transport-batching",
        )
    ))]
    #[inline]
    pub(crate) fn compresses_batches(&self) -> bool {
        crate::runtime_cell::FlagCell::load(&self.compresses, core::sync::atomic::Ordering::Acquire)
    }

    /// Settle whether this link's batches are compressed: at its establishment, and bare again
    /// at a reopen.
    #[cfg(feature = "transport-compression")]
    #[inline]
    pub(crate) fn settle_compression(&self, compresses: bool) {
        crate::runtime_cell::FlagCell::store(
            &self.compresses,
            compresses,
            core::sync::atomic::Ordering::Release,
        );
    }
}

/// ARCHITECTURE section 9.1 -- a link that goes away gives back the batch slots
/// it still holds. A session that is dropped with a batching window open, or a
/// link dropped by its last holder, would otherwise keep those slots out of the
/// driver's pool for good: a held slot has no driver of its own to return to.
#[cfg(feature = "transport-tx-lend")]
impl<R: SessionRuntime> Drop for LinkTx<R> {
    fn drop(&mut self) {
        for record in &self.batch_slots {
            // A link retired before its half went took its slots with it.
            if let (Some(slot), Some(driver)) = (record.take(), self.hold()) {
                crate::link::BoxedLinkDriver::tx_slot_abort(&*driver, slot);
            }
        }
    }
}

/// ARCHITECTURE section 9.1 -- the slot a link lent for one conduit's open
/// batch frame, as the link records it (`LinkTx::batch_slots`): the slot's
/// name, and whether the link holds one for that conduit.
///
/// One word of the runtime's (`W`, `SessionRuntime::Word`): the slot's name plus one, and
/// zero while the link holds none. The runtime's word only so that a shared `&LinkTx` can be
/// written: every write of a conduit's record is made under that conduit's lock (the open, the
/// appends, the flush, the abort of a reopen and the move off a leaving link all hold it), or by
/// the link's drop, which has the link alone. The lock orders them, so they are `Relaxed`: no
/// record is read by a thread that did not take that lock after the last write to it.
#[cfg(feature = "transport-tx-lend")]
pub(crate) struct LentRecord<W: crate::runtime_cell::WordCell> {
    slot: W,
}

#[cfg(feature = "transport-tx-lend")]
impl<W: crate::runtime_cell::WordCell> LentRecord<W> {
    fn new() -> Self {
        Self { slot: W::new(0) }
    }

    /// The word that names `slot` as held.
    fn word_of(slot: crate::link::TxSlot) -> u64 {
        u64::from(slot.0) + 1
    }

    /// Record `slot` as held for the conduit: the open of a batch frame in a lent slot, which
    /// exists where a data send does.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    fn hold(&self, slot: crate::link::TxSlot) {
        self.slot
            .store(Self::word_of(slot), core::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the link holds a slot for the conduit. Read by the send of a link's open batches
    /// alone, which exists where a data send opens windows.
    #[cfg(all(
        feature = "transport-batching",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    pub(crate) fn is_held(&self) -> bool {
        self.slot.load(core::sync::atomic::Ordering::Relaxed) != 0
    }

    /// Whether the link holds exactly `slot` for the conduit.
    #[cfg(all(
        feature = "transport-tx-lend",
        any(
            feature = "transport-batching",
            all(
                feature = "codec-frame",
                any(
                    feature = "codec-push",
                    feature = "codec-request",
                    feature = "codec-response",
                    feature = "codec-response-final",
                    feature = "declare-keyexpr",
                    feature = "declare-subscriber",
                    feature = "declare-queryable",
                    feature = "declare-token",
                    feature = "declare-interest",
                    feature = "liveliness-token",
                )
            )
        )
    ))]
    pub(crate) fn holds(&self, slot: crate::link::TxSlot) -> bool {
        self.slot.load(core::sync::atomic::Ordering::Relaxed) == Self::word_of(slot)
    }

    /// Clear the record, with the slot it held.
    pub(crate) fn take(&self) -> Option<crate::link::TxSlot> {
        // The word is a `u32` name plus one (`Self::word_of`), so the name fits.
        let held = self
            .slot
            .load(core::sync::atomic::Ordering::Relaxed)
            .checked_sub(1)?;
        self.slot.store(0, core::sync::atomic::Ordering::Relaxed);
        Some(crate::link::TxSlot(held as u32))
    }
}

/// One transport's transmit state with the links its frames leave by, borrowed for a send: the
/// routing of the walk is this value's, and the walk is one body a build whatever made it.
///
/// A unicast session makes it of its core's state, its binding's own link and, when it aggregates
/// links, the core's set of them; nothing in it is a session's. No invariant binds the three: each
/// is a borrow its maker holds already, so they are its fields.
pub struct TxRoute<'a, R: SessionRuntime> {
    /// The transmit state the frames are numbered, staged and counted in.
    pub tx: &'a TransportTx<R>,
    /// The transmit half of the link a frame leaves by when no set routes it, and of every
    /// per-link control message's.
    pub own: &'a LinkTx<R>,
    /// An aggregated session's links, from which each conduit's link is chosen
    /// (`TxRoute::select_link`); empty while the session drives one link.
    #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
    pub links: &'a crate::session_actions::LinkSet<R>,
}

impl<R: SessionRuntime> TxRoute<'_, R> {
    /// Reliability-routed link selection — the wz mirror of zenoh's per-channel
    /// `select` (`unicast/universal/tx.rs`): pick, among the ALIVE links of the
    /// aggregation set, the one preferring `reliability`'s channel; failing that,
    /// the first alive link (homogeneous / failover). `None` when the set is
    /// EMPTY (a single-link, non-aggregating session — [`Self::send_wire`] then
    /// uses `self.own`) OR when every link is dead (the send then falls through
    /// to `self.own`, whose F2 gate rejects it typed). Reads each link's
    /// `transport_available` (liveness) + its reliability class
    /// (`LinkState::reliability`) under their mutexes.
    ///
    /// R311y205 (slice-1 MF-E) — gated on the EXACT codec union of its sole caller
    /// [`Self::send_wire`]: codec-close + transport-keepalive are EXCLUDED (those
    /// TX paths route through `send_wire_this_link`, not `send_wire`, so a build
    /// with ONLY codec-close / transport-keepalive has no `select_link` caller and
    /// must not carry the dead seam — the same cfg-skew class run-ci caught for
    /// `send_wire`). It names `Reliability` (codec-union-gated import), so a
    /// `transport-multilink`-only build with no data-send codec omits it too.
    #[cfg(all(
        feature = "transport-multilink",
        feature = "session-unicast",
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-interest",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "liveliness-token",
            feature = "transport-batching",
        )
    ))]
    fn select_link(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> Option<R::Shared<crate::session_actions::LinkState<R>>> {
        let links = self
            .links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if links.is_empty() {
            return None;
        }
        // A non-qos build carries no per-link priority band, so selection degrades
        // to the reliability-only 2-tier (byte-identical to pre-y217); `priority`
        // is then unused (workspace warnings=deny).
        #[cfg(not(feature = "transport-qos"))]
        let _ = priority;
        let mut first_alive: Option<&R::Shared<crate::session_actions::LinkState<R>>> = None;
        // partial tier: a reliability-pref match with NO covering priority band
        // (in a non-qos build this IS the pre-y217 "preferred" tier).
        let mut partial: Option<&R::Shared<crate::session_actions::LinkState<R>>> = None;
        // full tier (qos only): reliability-pref match AND the band contains the
        // priority; keep the SMALLEST band (most specific), ties -> first-seen.
        #[cfg(feature = "transport-qos")]
        let mut full: Option<(&R::Shared<crate::session_actions::LinkState<R>>, usize)> = None;
        for l in links.iter() {
            if !l.tx.transport_available.is_open() {
                continue;
            }
            if first_alive.is_none() {
                first_alive = Some(l);
            }
            if l.reliability() != Some(reliability) {
                // Wrong reliability class -> only ever a first-alive fallback,
                // zenoh's concrete-reliability primacy: a non-matching link can
                // never be a full/partial pick. A link with no class at all (a
                // driver that names no kind, nothing declared) lands here too.
                continue;
            }
            // Reliability matches. In a qos build a covering band promotes this
            // link to the full tier.
            #[cfg(feature = "transport-qos")]
            if let Some(band) = R::with_mutex_mut(&l.priority_range, |r| *r) {
                if band.contains(priority) {
                    let width = band.width();
                    // Strict `>` (zenoh tx.rs:56): a later equal-width band does
                    // NOT displace the incumbent, so ties resolve to first-seen =
                    // a stable, non-flapping pin (one-conduit=one-link).
                    if full.is_none_or(|(_, prev)| prev > width) {
                        full = Some((l, width));
                    }
                    continue;
                }
            }
            // partial: reliability matches, no covering band.
            if partial.is_none() {
                partial = Some(l);
            }
        }
        #[cfg(feature = "transport-qos")]
        let selected = full.map(|(l, _)| l).or(partial).or(first_alive);
        #[cfg(not(feature = "transport-qos"))]
        let selected = partial.or(first_alive);
        selected.cloned()
    }

    /// R311kw — the one wire-emit seam: mark the link's line as spoken in its
    /// keepalive tick and forward to the link driver. Every production TX path routes
    /// here (handshake t_msg senders, CLOSE, Frame / Fragment emits, the
    /// batch flush) so the keepalive emitter's idle window sees EVERY
    /// send — zenoh-pico parity: `_z_transport_tx_send_t_msg` /
    /// `_send_n_msg_inner` set `_transmitted = true` for every sender
    /// (common/tx.c:98/153); a TX path that bypassed the seam would
    /// make the emitter inject a redundant KeepAlive after real traffic.
    /// The stamp is read outside the slot closure (R294 discipline) and
    /// the slot guard drops before the blocking send so the
    /// non-reentrant MCU mutex never spans link IO.
    ///
    /// cfg = the union of the routed emit bodies (the `Reliability`
    /// import union above): the handshake / close encoders, the
    /// frame_encode consumer-plane union, the batch flush, and the
    /// keepalive emitter. A build with no active wire-emit body must
    /// not carry the dead seam (CI denies warnings on the minimal MCU
    /// lanes).
    // R311y205 — codec-close / transport-keepalive are NOT in this union: the
    // close + keepalive + link-close TX paths route through
    // [`Self::send_wire_this_link`] (per-link control, not reliability-routed),
    // so a build that enables ONLY codec-close / transport-keepalive (e.g. a
    // bare `transport-multicast` MCU lane) has no `send_wire` caller and must
    // not compile the dead seam. `emit_on_link` keeps the full union (both
    // send_wire and send_wire_this_link funnel through it).
    //
    // R311y516 — the establishment codecs are ROLE-CONJOINED here for the same
    // reason one level over: `codec-init-body` / `codec-open-body` describe a
    // CODEC, not an emit. The four senders that route INIT/OPEN through this
    // seam — `send_init_syn` / `send_open_syn` (`session-unicast-open`) and
    // `send_init_ack_with_cookie` / `send_open_ack`
    // (`session-unicast-accept`) — each carry a role conjunct of their own, so
    // a build with an establishment codec and NEITHER role encodes nothing and
    // must not compile the dead seam (`--features session-extqos,
    // codec-init-body` was the combination that reded `-D warnings`).
    //
    // Fixed-memory step S4 — `not(tx-lend-only)`: the lend-only profile has no
    // byte door for a frame built elsewhere. Every message it sends is written
    // into a slot the link lends and leaves through `emit_on_link` directly (the
    // keep-alive, a one-byte constant, through `send_wire_this_link`).
    #[cfg(all(
        not(feature = "tx-lend-only"),
        any(
            all(
                feature = "session-unicast",
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-interest",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "liveliness-token",
            feature = "transport-batching",
        )
    ))]
    pub(crate) fn send_wire(
        &self,
        bytes: &[u8],
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> bool {
        // R311y205 (transport-multilink IMPL-2b-iii) — reliability-routed data
        // send: an AGGREGATING session (`select_link` -> Some) emits on the
        // reliability-pref link (else first alive = failover) from the shared
        // link set — the wz mirror of zenoh's per-channel `select`; a SINGLE-link
        // session (empty set -> None) and every NON-feature build emit on this
        // route's own link, byte-identical to today. Keepalive / close
        // are per-link and bypass routing ([`Self::send_wire_this_link`]).
        //
        // R311y217 — `priority` is the SECOND routing key: `select_link` pins each
        // `(priority, reliability)` conduit to one link. Callers MUST pass the
        // priority of the FRAME being emitted (for a batch flush that is the open
        // frame's `batch.priority`, NOT the triggering message's priority — else
        // one conduit splits across links and the peer's per-conduit RX SN gate
        // drops the reorder). A non-multilink build never routes, so the key is
        // unused there.
        //
        // R2919 — and in every build it is the key the link's writer orders its
        // queue by (`BoxedLinkDriver::send_prioritized`).
        #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
        if let Some(target) = self.select_link(reliability, priority) {
            return self
                .tx
                .emit_on_link(&target.tx, bytes, None, reliability, priority, false);
        }
        self.tx
            .emit_on_link(self.own, bytes, None, reliability, priority, false)
    }

    /// R311y205 (transport-multilink IMPL-2b-iii) — emit on THIS binding's own
    /// link, bypassing reliability routing. Keepalive and CLOSE are per-link
    /// control (zenoh keepalives each link on its own timer; a link-only close
    /// targets that link), so they must reach the physical link the drive loop
    /// monitors — NOT the reliability-selected data link. At N=1 identical to
    /// [`Self::send_wire`].
    ///
    /// R2919 — `priority` is the lane the link's writer queues the frame on,
    /// and the two callers differ on purpose, as zenoh's do: a keepalive goes
    /// at `crate::qos::Priority::Control` (zenoh's tx task writes it directly, ahead of any
    /// queued batch — `io/zenoh-transport/src/unicast/universal/link.rs`
    /// @ `let n = link.send(&message, Some(Priority::Control)).await?;`), and a
    /// close at `Priority::Background`, BEHIND everything already queued, so
    /// the data a caller sent before closing leaves before the close does
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs`
    /// @ `p.push_transport_message(msg, Priority::Background);`).
    // Fixed-memory step S4 — under `tx-lend-only` a close leaves through
    // `send_control_lent`, so this byte door is the close's alone; the keep-alive
    // leaves through `send_wire_urgent_this_link`.
    // `send_link_close` (multilink) reaches it whichever the profile.
    #[cfg(all(
        feature = "session-unicast",
        feature = "codec-close",
        any(not(feature = "tx-lend-only"), feature = "transport-multilink"),
    ))]
    pub(crate) fn send_wire_this_link(
        &self,
        bytes: &[u8],
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) {
        self.tx
            .emit_on_link(self.own, bytes, None, reliability, priority, false);
    }

    /// `Self::send_wire_this_link` for a message that may overtake what the link has queued
    /// ([`BoxedLinkDriver::send_urgent`](crate::link::BoxedLinkDriver::send_urgent)): the keepalive, which carries no sequence number.
    #[cfg(all(feature = "transport-keepalive", feature = "session-unicast"))]
    pub(crate) fn send_wire_urgent_this_link(
        &self,
        bytes: &[u8],
        reliability: crate::reliability::Reliability,
    ) {
        self.tx.emit_on_link(
            self.own,
            bytes,
            None,
            reliability,
            crate::qos::Priority::Control,
            true,
        );
    }

    /// R2923 — run `f` on the link a `(reliability, priority)` conduit's frames
    /// are written to: the one [`Self::send_wire`] routes them to, so a
    /// question asked of it (is there room, count this message) is asked of
    /// the link the frame will actually take. An aggregating session picks it
    /// from its link set; a single-link session and every non-multilink build
    /// has only its own link.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    pub(crate) fn with_conduit_link<O>(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        f: impl FnOnce(&LinkTx<R>) -> O,
    ) -> O {
        #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
        if let Some(target) = self.select_link(reliability, priority) {
            return f(&target.tx);
        }
        #[cfg(not(all(feature = "transport-multilink", feature = "session-unicast")))]
        let _ = (reliability, priority);
        f(self.own)
    }

    /// Whether [`Self::send_wire`] would put a `(reliability, priority)` frame
    /// on `link`: the same routing, asked as a question.
    #[cfg(all(
        feature = "transport-tx-lend",
        any(
            feature = "transport-batching",
            all(
                feature = "codec-frame",
                any(
                    feature = "codec-push",
                    feature = "codec-request",
                    feature = "codec-response",
                    feature = "codec-response-final",
                    feature = "declare-keyexpr",
                    feature = "declare-subscriber",
                    feature = "declare-queryable",
                    feature = "declare-token",
                    feature = "declare-interest",
                    feature = "liveliness-token",
                )
            )
        )
    ))]
    pub(crate) fn conduit_routes_to(
        &self,
        link: &LinkTx<R>,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> bool {
        #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
        if let Some(target) = self.select_link(reliability, priority) {
            return core::ptr::eq(&target.tx, link);
        }
        #[cfg(not(all(feature = "transport-multilink", feature = "session-unicast")))]
        let _ = (reliability, priority);
        core::ptr::eq(self.own, link)
    }

    /// ARCHITECTURE section 9.1 -- run `f` on the link that records `slot` as
    /// conduit `idx`'s lent batch slot, or on `None` when no link does (the link
    /// that lent it has gone). The record is left as it is: `f` clears it when it
    /// settles the slot.
    ///
    /// The holder is found by WHERE the record is, never by a remembered name: this
    /// binding's own link first, which is one read of its record, then (an
    /// aggregated session) every link of the set, the binding that opened the
    /// frame being free to be another one.
    #[cfg(all(
        feature = "transport-tx-lend",
        any(
            feature = "transport-batching",
            all(
                feature = "codec-frame",
                any(
                    feature = "codec-push",
                    feature = "codec-request",
                    feature = "codec-response",
                    feature = "codec-response-final",
                    feature = "declare-keyexpr",
                    feature = "declare-subscriber",
                    feature = "declare-queryable",
                    feature = "declare-token",
                    feature = "declare-interest",
                    feature = "liveliness-token",
                )
            )
        )
    ))]
    pub(crate) fn with_batch_holder<O>(
        &self,
        idx: usize,
        slot: crate::link::TxSlot,
        f: impl FnOnce(Option<&LinkTx<R>>) -> O,
    ) -> O {
        let own = self.own;
        if own
            .batch_slots
            .get(idx)
            .is_some_and(|record| record.holds(slot))
        {
            return f(Some(own));
        }
        #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
        {
            let found = self
                .links
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .find(|l| {
                    l.tx.batch_slots
                        .get(idx)
                        .is_some_and(|record| record.holds(slot))
                })
                .cloned();
            if let Some(link) = found {
                return f(Some(&link.tx));
            }
        }
        f(None)
    }

    /// ARCHITECTURE section 9.1 -- close the frame open in a lent slot: send the
    /// slot as the frame, on its own conduit (the frame's R flag and the
    /// conduit's band). The flush paths' half of the append that keeps it open.
    #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
    fn close_lent_batch(&self, batch: &mut BatchTx, idx: usize, priority: crate::qos::Priority) {
        batch.stage.count = 0;
        let Some(open) = batch.stage.lent.take() else {
            return;
        };
        let lend = &mut batch.lend;
        self.with_batch_holder(idx, open.slot(), |found| {
            let Some(link) = found else {
                // The link that lent the slot has gone and gave it back as it went.
                lend.lost = lend.lost.wrapping_add(1);
                return;
            };
            let _ = link.batch_slots.get(idx).and_then(LentRecord::take);
            let Some(driver) = link.hold() else {
                // The link was retired with its slots, the frame in this one among them.
                lend.lost = lend.lost.wrapping_add(1);
                return;
            };
            // SAFETY: `link` recorded the slot for this conduit until the line above, and every
            // send or abort of a conduit's lent slot clears the record first, under the
            // conduit's lock, which the caller holds (`batch`).
            let mut slot = unsafe { crate::tx_lease::TxLease::pick_up(&*driver, open) };
            let channel = crate::frame_encode::frame_wire_reliability(slot.as_slice());
            self.send_lent_batch(link, &mut slot, channel, priority, lend);
        });
    }

    /// ARCHITECTURE section 9.1 -- send a closed batch frame that lives in a
    /// slot `link` lent. When the conduit still routes to that link the slot is
    /// handed over as it is (`TransportTx::emit_on_link`, the one emit seam): the flush
    /// copies nothing. When it does not (an aggregated session moved the conduit
    /// to another link meanwhile), the frame is copied out, the slot goes back
    /// to its lender, and the bytes take the route the heap stage's frame would
    /// take (`TxRoute::send_wire`), counted `moved_to_heap`.
    ///
    /// The lease is borrowed and settled here, handed over or given back, so its drop where the
    /// caller picked it up finds nothing to give back. Taken by value it would be copied whole into
    /// a second lease on the send of every message that does not join the open frame.
    #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
    pub(crate) fn send_lent_batch(
        &self,
        link: &LinkTx<R>,
        slot: &mut crate::tx_lease::TxLease<'_, R::Driver>,
        channel: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        lend: &mut BatchLendCounts,
    ) {
        if self.conduit_routes_to(link, channel, priority) {
            self.tx
                .emit_on_link(link, &[], Some(slot), channel, priority, false);
            return;
        }
        // Fixed-memory step S4 — the conduit now routes to another link, which
        // can send only a slot IT lent, and the heap copy that stood in for one is
        // not available under `tx-lend-only`: the frame is given up, counted as
        // lost and as a refusal. (Only an aggregating session gets here, and
        // `transport-multilink` is outside what the lend-only profile covers.)
        #[cfg(feature = "tx-lend-only")]
        {
            slot.give_back();
            lend.lost = lend.lost.wrapping_add(1);
            #[cfg(feature = "link-loss-count")]
            crate::runtime_cell::WordCell::fetch_add(
                &link.lost,
                1,
                core::sync::atomic::Ordering::Relaxed,
            );
            let _ = self.tx.refuse(crate::link::LinkDropCause::NoTxSlot);
            let _ = (channel, priority);
        }
        #[cfg(not(feature = "tx-lend-only"))]
        {
            let bytes = slot.as_slice().to_vec();
            slot.give_back();
            lend.moved_to_heap = lend.moved_to_heap.wrapping_add(1);
            self.send_wire(&bytes, channel, priority);
        }
    }

    /// Send the frame open in one conduit, under that conduit's lock (`batch`): the body of
    /// the walks of `SessionLinkActions::flush_open_batch` and
    /// `SessionLinkActions::try_flush_open_batch`, and of a send that finds a frame open it does
    /// not join. Out of line: that send is every message's, and the frame is open there only
    /// while replies are held or a window is drained.
    #[cfg(feature = "transport-batching")]
    #[inline(never)]
    pub(crate) fn flush_conduit(&self, priority: crate::qos::Priority, batch: &mut BatchTx) {
        // Lowered before the frame is taken, under the lock that keeps a control message from
        // being staged in between: whatever control message the mark stood for leaves here.
        #[cfg(feature = "transport-qos")]
        if TxConduits::<R>::conduit_index(priority)
            == TxConduits::<R>::conduit_index(crate::qos::Priority::Control)
        {
            self.tx.conduits.control_taken();
        }
        // ARCHITECTURE section 9.1 -- a frame open in a lent slot leaves
        // as that slot, with nothing copied.
        //
        // Fixed-memory step S4 — under `tx-lend-only` no frame is staged
        // on the heap, so a conduit with no lent frame open has nothing
        // to drain, and this is all the drain there is.
        #[cfg(feature = "tx-lend-only")]
        if batch.stage.lent.is_some() {
            self.close_lent_batch(batch, TxConduits::<R>::conduit_index(priority), priority);
        }
        #[cfg(all(feature = "transport-tx-lend", not(feature = "tx-lend-only")))]
        if batch.stage.lent.is_some() {
            self.close_lent_batch(batch, TxConduits::<R>::conduit_index(priority), priority);
            return;
        }
        #[cfg(not(feature = "tx-lend-only"))]
        {
            let stage = &mut batch.stage;
            if stage.buf.is_empty() {
                return;
            }
            stage.count = 0;
            let frame = core::mem::take(&mut stage.buf);
            let channel = crate::frame_encode::frame_wire_reliability(&frame);
            // Route each frame by its OWN conduit (y217 #3) — this drain path
            // carries no caller priority, so the band comes from the walk.
            self.send_wire(&frame, channel, priority);
        }
    }

    /// Send the frames open in the conduits whose index `takes` answers `true` for, in
    /// ascending band, each under its own lock: waited for when `wait`, and otherwise taken only
    /// if free. Whether every conduit walked was taken and drained; a conduit whose lock a
    /// sender held is left as it was.
    // One body for every walk: generic over the predicate it was one inlined copy per caller.
    #[cfg(feature = "transport-batching")]
    #[inline(never)]
    pub(crate) fn drain_conduits(&self, takes: &dyn Fn(usize) -> bool, wait: bool) -> bool {
        let mut every_conduit = true;
        for idx in (0..TX_CONDUITS).filter(|&idx| takes(idx)) {
            // The walk is over BANDS, not slots: the index names a priority and
            // the priority selects its conduit, so the drain and the staging
            // seam agree by construction on which conduit is which.
            let priority = TxConduits::<R>::conduit_priority(idx);
            let drain = |batch: &mut BatchTx| self.flush_conduit(priority, batch);
            if wait {
                self.tx.conduits.with_conduit(priority, drain);
            } else {
                // `None`: held by a sender, who will ask again. Nothing is open in this call's
                // view of that conduit that the sender's own call does not own.
                every_conduit &= self.tx.conduits.try_with_conduit(priority, drain).is_some();
            }
        }
        every_conduit
    }

    /// Send the batches open in slots `link` lent, each as its conduit's flush sends it
    /// ([`Self::flush_conduit`]), under that conduit's lock taken only if free: the caller holds
    /// its own conduit's, and a conduit a sender holds is that sender's to send. Whether any
    /// conduit was taken, so a slot may have come back.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-tx-lend",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    fn send_open_lent_batches(&self, link: &LinkTx<R>) -> bool {
        let mut taken = false;
        for (idx, record) in link.batch_slots.iter().enumerate() {
            if !record.is_held() {
                continue;
            }
            let priority = TxConduits::<R>::conduit_priority(idx);
            taken |= self
                .tx
                .conduits
                .try_with_conduit(priority, |batch| self.flush_conduit(priority, batch))
                .is_some();
        }
        taken
    }

    /// ARCHITECTURE section 9.1 -- a slot `link` lends for one frame or control message of this
    /// session, the lend of every message the session encodes into a slot. A conduit keeps the
    /// slot of its open batch across the calls of a window, so a link may find every slot held by
    /// batches that could leave now while another conduit has a frame to open: those batches are
    /// sent first, out of their band's turn (each conduit's frames keep their own SN order), and
    /// the slot that frees is lent. `None` only when the link has none even then, which a link
    /// that lends [`crate::link::SESSION_TX_SLOTS`] of its own never answers.
    #[cfg(all(
        feature = "transport-tx-lend",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
            all(
                feature = "tx-lend-only",
                feature = "session-unicast",
                any(
                    all(
                        any(feature = "codec-init-body", feature = "codec-open-body"),
                        any(feature = "session-unicast-open", feature = "session-unicast-accept")
                    ),
                    feature = "codec-close",
                )
            ),
        )
    ))]
    pub(crate) fn lease_on<'l>(
        &self,
        link: &LinkTx<R>,
        driver: &'l R::Driver,
        want: usize,
        priority: crate::qos::Priority,
    ) -> Option<crate::tx_lease::TxLease<'l, R::Driver>> {
        if let Some(slot) = crate::tx_lease::TxLease::acquire(driver, want, priority) {
            return Some(slot);
        }
        // With one conduit the only batch a link can hold open is the caller's, whose lock it
        // holds: there is nothing else to send. A build that sends no data opens no batch.
        #[cfg(all(
            feature = "transport-batching",
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-response",
                feature = "codec-response-final",
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "declare-interest",
                feature = "liveliness-token",
            )
        ))]
        if TX_CONDUITS > 1 && self.send_open_lent_batches(link) {
            return crate::tx_lease::TxLease::acquire(driver, want, priority);
        }
        #[cfg(not(all(
            feature = "transport-batching",
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-response",
                feature = "codec-response-final",
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "declare-interest",
                feature = "liveliness-token",
            )
        )))]
        let _ = link;
        None
    }

    /// The lend of one transport message written whole into a slot `link` lends, a frame the
    /// batch window never keeps open (a lean frame) or a handshake or close message:
    /// the slot asked for ([`Self::lease_on`]), `write` putting the message into it, and the
    /// slot sent through `TransportTx::emit_on_link`. A link that lent no slot is `Lend::NoSlot`; a
    /// message `write` refused, a slot too short for it among the reasons, is `Lend::Refused`,
    /// and the lease's drop gives the slot back unsent.
    ///
    /// Out of line, with the message's writer a trait object: every such send is this one body,
    /// and none carries the lend, the refusal and the emit again.
    #[cfg(any(
        all(
            feature = "transport-tx-lend",
            feature = "transport-lowlatency",
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-response",
                feature = "codec-response-final",
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "declare-interest",
                feature = "liveliness-token",
            )
        ),
        all(
            feature = "tx-lend-only",
            feature = "session-unicast",
            any(
                all(
                    any(feature = "codec-init-body", feature = "codec-open-body"),
                    any(feature = "session-unicast-open", feature = "session-unicast-accept")
                ),
                feature = "codec-close",
            )
        ),
    ))]
    #[inline(never)]
    pub(crate) fn send_lent_on(
        &self,
        link: &LinkTx<R>,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        want: usize,
        write: &dyn LentWrite,
    ) -> Lend<sce_forge_runtime::codec::CodecError> {
        // Lent from where `acquire` wrote it, as `write_n_msg` lends its slot; the hold the
        // link was resolved under is kept until the slot is sent.
        let held = link.hold();
        let mut lent = held
            .as_deref()
            .and_then(|driver| self.lease_on(link, driver, want, priority));
        let Some(slot) = lent.as_mut() else {
            return Lend::NoSlot;
        };
        if let Err(why) = write.write_lent(slot.frame_mut()) {
            return Lend::Refused(why);
        }
        self.tx
            .emit_on_link(link, &[], Some(slot), reliability, priority, false);
        Lend::Sent
    }

    /// The lend for a path that writes its own frame (a lean frame): the link
    /// `send_wire` would route to lends the slot ([`Self::send_lent_on`]). A `Frame`'s lend is
    /// `Self::write_n_msg`.
    ///
    /// `write` answers whether the slot now holds a frame to send. `Err(why)`
    /// abandons the slot (the lease's drop gives it back) and the caller encodes
    /// on the heap, so the answer is also how a path says "this frame does not
    /// fit, or must be cut up", in its own words (`Lend::Refused`); a link
    /// that lent no slot at all is `Lend::NoSlot`. The decision belongs to the
    /// path, and the slot, the routing and the single send funnel do not.
    #[cfg(all(
        feature = "transport-tx-lend",
        feature = "transport-lowlatency",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    pub(crate) fn send_lent(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        want: usize,
        write: &dyn LentWrite,
    ) -> Lend<sce_forge_runtime::codec::CodecError> {
        self.with_conduit_link(reliability, priority, |link| {
            self.send_lent_on(link, reliability, priority, want, write)
        })
    }

    /// The room the link a frame of `reliability` and `priority` leaves by has within what is
    /// left of `deadline`, which the ask spends: free, full for the whole of it, or gone, the link
    /// retired under the half. A sender that holds the room (`reserved`, see
    /// `DispatchStage::Reserved`) asks nothing and is answered free: asking would count its own
    /// promise against the lane and find it full when it is exactly full enough. One body for every
    /// ask a send makes before its frame takes an SN. A build that lends slots asks it only
    /// where no frame follows the answer (a wait for the conduit's lock); a frame's own ask takes
    /// its slot with its room (`Self::room_lent_within`).
    #[cfg(all(
        any(
            not(feature = "transport-tx-lend"),
            all(feature = "alloc", feature = "tx-held-wait")
        ),
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    pub(crate) fn room_within(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        reserved: bool,
        deadline: &mut crate::tx_deadline::PushDeadline,
    ) -> crate::link::LinkRoom {
        if reserved {
            return crate::link::LinkRoom::Free;
        }
        // The room of the queue this message's class leaves by: a best-effort message on a link
        // that carries it apart never waits for its streams' room.
        let answer = self.with_conduit_link(reliability, priority, |link| {
            match link.hold() {
                Some(driver) => crate::link::BoxedLinkDriver::wait_for_room_for(
                    &*driver,
                    reliability,
                    priority,
                    deadline.ask(),
                ),
                // A retired link has no room to wait for: the send answers that its writer went.
                None => crate::link::RoomAnswer::at_once(crate::link::LinkRoom::Gone),
            }
        });
        deadline.spend(answer.waited_us);
        answer.room
    }

    /// `Self::room_within` with the room taken: the slot the link lent with its answer
    /// (`BoxedLinkDriver::wait_for_room_lent`) comes back held for the frame, whose lease takes
    /// it on that link, and a slot the frame does not take goes back unsent when the hold goes.
    /// A link whose slots a pool lends to other sessions' links too answers so: after a `Free`
    /// that only looked, another link can take the slot before this frame asks for it, and the
    /// frame told it had room is refused for a slot. A sender that holds the room asks nothing,
    /// as there, and holds no slot.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    // Out of line where a slot comes with the room: a frame's ask and each fragment's ask of a
    // chain take their room through this one body.
    #[cfg_attr(feature = "transport-tx-lend", inline(never))]
    pub(crate) fn room_lent_within(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        reserved: bool,
        deadline: &mut crate::tx_deadline::PushDeadline,
    ) -> (crate::link::LinkRoom, RoomLent<'_, R>) {
        #[cfg(not(feature = "transport-tx-lend"))]
        {
            (
                self.room_within(reliability, priority, reserved, deadline),
                RoomLent::none(),
            )
        }
        #[cfg(feature = "transport-tx-lend")]
        {
            if reserved {
                return (crate::link::LinkRoom::Free, RoomLent::none());
            }
            let on = self.conduit_link_on(reliability, priority);
            let (answer, grant) = match on.tx().hold() {
                Some(driver) => crate::link::BoxedLinkDriver::wait_for_room_lent(
                    &*driver,
                    reliability,
                    priority,
                    deadline.ask(),
                ),
                // A retired link has no room to wait for: the send answers that its writer went.
                None => (
                    crate::link::RoomAnswer::at_once(crate::link::LinkRoom::Gone),
                    None,
                ),
            };
            deadline.spend(answer.waited_us);
            (
                answer.room,
                RoomLent {
                    on: Some(on),
                    grant,
                },
            )
        }
    }

    /// The lease of the slot a frame written on `link` takes, through `driver`, the link's held
    /// driver: the slot the link lent with the frame's room (`grant`, `RoomLent::take_on`), or one
    /// of `want` bytes asked for now on the conduit of `priority` (`Self::lease_on`).
    // Out of line: a frame's write and each fragment's write of a chain lease their slot through
    // this one body.
    #[cfg(all(
        feature = "transport-tx-lend",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    #[inline(never)]
    fn lease_with_room<'l>(
        &self,
        link: &LinkTx<R>,
        driver: &'l R::Driver,
        grant: Option<crate::link::TxSlotGrant>,
        want: usize,
        priority: crate::qos::Priority,
    ) -> Option<crate::tx_lease::TxLease<'l, R::Driver>> {
        match grant {
            Some(grant) => crate::tx_lease::TxLease::lent(driver, grant),
            None => self.lease_on(link, driver, want, priority),
        }
    }

    /// The link `Self::with_conduit_link` runs on, kept past the call: the link a slot lent with
    /// a room is given back on.
    #[cfg(all(
        feature = "transport-tx-lend",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    fn conduit_link_on(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> LentOn<'_, R> {
        #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
        if let Some(target) = self.select_link(reliability, priority) {
            return LentOn::Set(target);
        }
        #[cfg(not(all(feature = "transport-multilink", feature = "session-unicast")))]
        let _ = (reliability, priority);
        LentOn::Own(self.own)
    }

    /// The answer of a send whose link is gone ([`Self::room_within`]): nothing is written and
    /// no SN minted, and the link's send gate is closed, as a write its writer refused closes it
    /// (`TransportTx::emit_on_link`), so the next send is refused before its room is asked.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    fn writer_gone(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> crate::send_wire_error::SendWireError {
        self.with_conduit_link(reliability, priority, |link| {
            link.transport_available.close();
        });
        crate::send_wire_error::SendWireError::TransportUnavailable
    }

    /// One message pushed on its conduit, from the take of the conduit's lock to the end of its
    /// write: the one body a link's dispatch and a group's send both end in, as zenoh-pico's sends
    /// of either kind end in one (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_send_n_msg_inner(`). The lock is taken as `take` says;
    /// the frame is written by [`Self::write`] with `emit`, whose deadline is, where a wait for room
    /// behind a holder is compiled (`tx-held-wait`), what that wait left of it.
    ///
    /// A sender holds its conduit's lock across its wait for room, up to `wait_before_close` for a
    /// blocking message, so a droppable one that waited for the lock would wait out a blocking
    /// sender's whole wait; it tries the lock instead, as zenoh-pico's dropping send tries its
    /// transmit lock (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`). It is
    /// dropped only behind another sender: a holder that is not one (the writer's flush of what is
    /// staged) lets go once it has written, and is waited for.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    pub(crate) fn push(
        &self,
        take: ConduitTake,
        on: PushOn,
        emit: FrameEmit,
        body: &dyn crate::tx_buf::WireWrite,
    ) -> Pushed {
        #[cfg(all(feature = "alloc", feature = "tx-held-wait"))]
        let left = core::cell::Cell::new(emit.deadline);
        let write = |batch: &mut BatchTx| {
            #[cfg(all(feature = "alloc", feature = "tx-held-wait"))]
            let emit = FrameEmit {
                deadline: left.get(),
                ..emit
            };
            self.write(batch, on.held, on.priority, on.reserved, emit, body)
        };
        let conduits = &self.tx.conduits;
        // A probe's one try is the first try of a take that tries until the lock is free, through
        // the one body of the try: a try of its own would carry the write inlined once more.
        let held_drop = match take {
            ConduitTake::Wait => {
                return Pushed::Written(conduits.with_conduit(on.priority, write));
            }
            #[cfg(all(feature = "alloc", feature = "session-unicast"))]
            ConduitTake::Once => None,
            ConduitTake::Try(held_drop) => Some(held_drop),
        };
        let mut write = Some(write);
        loop {
            let taken = conduits
                .try_with_conduit(on.priority, |batch| write.take().map(|write| write(batch)));
            match taken {
                Some(Some(pushed)) => return Pushed::Written(pushed),
                // The write runs in the one call that takes the lock.
                Some(None) => return Pushed::Written(Ok(UnicastPush::Congested)),
                None => {}
            }
            // A probe waits for nothing: a held lane has no room for it.
            let Some(held_drop) = held_drop else {
                return Pushed::NotTaken;
            };
            #[cfg(not(all(feature = "alloc", feature = "tx-held-wait")))]
            let _ = held_drop;
            #[cfg(all(feature = "alloc", feature = "tx-held-wait"))]
            if held_drop == crate::session_init_params::HeldDrop::WaitForRoom {
                let mut spent = left.get();
                let reliability =
                    crate::reliability::Reliability::from_reliable_bool(emit.reliable);
                let room = self.room_within(reliability, on.priority, false, &mut spent);
                left.set(spent);
                match room {
                    crate::link::LinkRoom::Free => {}
                    crate::link::LinkRoom::Congested => {
                        return Pushed::Written(Ok(UnicastPush::Congested));
                    }
                    crate::link::LinkRoom::Gone => {
                        return Pushed::Written(Err(self.writer_gone(reliability, on.priority)));
                    }
                }
                core::hint::spin_loop();
                continue;
            }
            if crate::runtime_cell::FlagCell::load(
                self.tx.conduits.sender_flag(on.priority),
                core::sync::atomic::Ordering::Relaxed,
            ) {
                return Pushed::NotTaken;
            }
            core::hint::spin_loop();
        }
    }

    /// One message on the conduit its sender holds (`batch`), from the lock on. The sender is
    /// marked inside the conduit for the whole of it, a wait for room included. One load of the
    /// windows decides whether the message joins the conduit's open frame (`held`: a reply under
    /// the hold of the replies joins it as a message of a window does) and whether a frame it does
    /// not join may be open; such a frame leaves first, so the message's SN follows it on the wire
    /// (an earlier SN sent after it would read as stale to the peer's reliable channel). The frame
    /// is then written by [`Self::write_n_msg`].
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    #[inline]
    pub(crate) fn write(
        &self,
        batch: &mut BatchTx,
        held: bool,
        priority: Priority,
        reserved: bool,
        emit: FrameEmit,
        encode_body: &dyn crate::tx_buf::WireWrite,
    ) -> Result<UnicastPush, crate::send_wire_error::SendWireError> {
        let _sender = SenderInside::mark(self.tx.conduits.sender_flag(priority));
        #[cfg(feature = "transport-batching")]
        let windows = self.tx.conduits.windows();
        #[cfg(feature = "transport-batching")]
        let in_window = window_joins(windows, held);
        #[cfg(feature = "transport-batching")]
        if !in_window && window_may_hold_open(windows) && batch.stage.is_open() {
            self.flush_conduit(priority, batch);
        }
        // A build without batching opens no window and holds no reply.
        #[cfg(not(feature = "transport-batching"))]
        let in_window = {
            let _ = held;
            false
        };
        self.write_n_msg(batch, in_window, priority, reserved, emit, encode_body)
    }

    /// The frame one message goes into, in one body from the open frame to the answer, for every
    /// build. In the batch window (`in_window`) the message first joins the frame its conduit
    /// holds open, in a lent slot or, in a build with a heap, on the heap, which needs no room
    /// check; a frame it does not join, of the other reliability or with no room left for it, is
    /// sent, once, rolled back to the messages it held, and a fresh one opens. To open one, the
    /// conduit's link is asked for room out of `emit`'s deadline (none when the sender holds it,
    /// `reserved`) and, with `transport-tx-lend`, for a slot: of the whole batch budget for a
    /// window's frame and for every frame of a lend-only build, of the message's worst case for a
    /// frame a build with a heap sends whole. The SN is minted once a slot is lent, and the frame
    /// is written into the slot held to the budget, kept open for the messages after it in the
    /// window or sent at once. A message past the budget leaves as a chain of lent fragments. A
    /// frame no slot takes (none lent, one short of the frame, or without fragmentation one past
    /// the budget) is written on the heap by a build that has one, its SN given back and minted
    /// again there, and refused by a lend-only build, which has no answer in the heap; a message
    /// its encoder refuses is refused in either, and an SN minted for a frame that does not leave
    /// is given back.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    #[inline(never)]
    pub(crate) fn write_n_msg(
        &self,
        batch: &mut BatchTx,
        in_window: bool,
        priority: crate::qos::Priority,
        reserved: bool,
        mut emit: FrameEmit,
        encode_body: &dyn crate::tx_buf::WireWrite,
    ) -> Result<UnicastPush, crate::send_wire_error::SendWireError> {
        let reliability = crate::reliability::Reliability::from_reliable_bool(emit.reliable);
        // The frame the conduit holds open in a lent slot takes a message of its reliability while
        // the budget it was held to has room, which it had when it opened. A message of the other
        // reliability, or one the frame has no room left for, sends it, once, rolled back to the
        // messages it held, and opens the next frame below.
        #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
        if in_window {
            if let Some(open_slot) = batch
                .stage
                .lent
                .as_ref()
                .map(crate::tx_lease::OpenSlot::slot)
            {
                let idx = TxConduits::<R>::conduit_index(priority);
                // Found where it was put down, under the conduit's lock the caller holds: no other
                // lock is taken and the driver is asked nothing. Its lender is this binding's own
                // link for every session but an aggregated one whose conduit moved.
                let joined = self.with_batch_holder(idx, open_slot, |found| {
                    let Some(link) = found else {
                        // No link records the slot: the link that lent it has gone and gave it
                        // back as it went, and the open frame with it.
                        batch.stage.lent = None;
                        batch.stage.count = 0;
                        batch.lend.lost = batch.lend.lost.wrapping_add(1);
                        return false;
                    };
                    let Some(open) = batch.stage.lent.as_mut() else {
                        return false;
                    };
                    // SAFETY (the three reads and writes of the open frame below): `link` records
                    // the slot for this conduit, so it lent it, and every send or abort of a
                    // conduit's lent slot clears the record first, under the conduit's lock, which
                    // the caller holds (`batch`): the slot is still lent and unsettled.
                    let open_channel =
                        crate::frame_encode::frame_wire_reliability(unsafe { open.written() });
                    if open_channel == reliability {
                        // The message is written where the frame lies, and kept there.
                        let wpos = open.len();
                        let appended = {
                            let mut sink = crate::tx_buf::TxSink::new(unsafe { open.frame_mut() });
                            encode_body.write_body(&mut sink).is_ok()
                        };
                        if appended {
                            batch.stage.count = batch.stage.count.saturating_add(1);
                            return true;
                        }
                        open.truncate(wpos);
                    }
                    // The frame leaves before the next opens: only now is it taken out of the
                    // stage and picked up to be sent.
                    let Some(open) = batch.stage.lent.take() else {
                        return false;
                    };
                    let _ = link.batch_slots.get(idx).and_then(LentRecord::take);
                    batch.stage.count = 0;
                    let Some(driver) = link.hold() else {
                        // The link was retired with its slots, the frame in this one among them.
                        batch.lend.lost = batch.lend.lost.wrapping_add(1);
                        return false;
                    };
                    // SAFETY: as above; the record is cleared just now, under the same lock.
                    let mut slot = unsafe { crate::tx_lease::TxLease::pick_up(&*driver, open) };
                    self.send_lent_batch(link, &mut slot, open_channel, priority, &mut batch.lend);
                    false
                });
                if joined {
                    return Ok(UnicastPush::Pushed);
                }
            }
        }
        // The same for a frame open on the heap, which a lent slot did not take when it opened.
        // The frame's own R flag names the conduit it leaves on (R311y222): a frame never mixes
        // the two, as zenoh's per-(priority, reliability) frame does not
        // (`zenoh-codec` `CurrentFrame`/`NewFrame`), where zenoh-pico appends a message of either
        // reliability to whatever frame is open (`tx.c` `_z_transport_tx_send_n_msg_inner`).
        #[cfg(all(feature = "transport-batching", not(feature = "tx-lend-only")))]
        if in_window && !batch.stage.buf.is_empty() {
            let stage = &mut batch.stage;
            let open_channel = crate::frame_encode::frame_wire_reliability(&stage.buf);
            if open_channel == reliability {
                let wpos = stage.buf.len();
                let appended = {
                    let mut sink = crate::tx_buf::TxSink::new(&mut stage.buf);
                    encode_body.write_body(&mut sink)
                };
                if let Err(refused) = appended {
                    // The body refused its message: its partial bytes are rolled back and the
                    // frame open before it stays as it was.
                    stage.buf.truncate(wpos);
                    return Err(crate::send_wire_error::SendWireError::Codec(refused));
                }
                if stage.buf.len() <= emit.mtu {
                    // One more message than the frame held, which holds at most a batch.
                    stage.count = stage.count.saturating_add(1);
                    return Ok(UnicastPush::Pushed);
                }
                // Overflow (zenoh-pico's `_z_transport_tx_batch_overflow`): rolled back, and
                // the frame leaves before the next opens.
                stage.buf.truncate(wpos);
            }
            let prev = core::mem::take(&mut stage.buf);
            stage.count = 0;
            self.send_wire(&prev, open_channel, priority);
        }
        // The room comes with the slot its link lent for the frame, which the lease below takes.
        let (room, room_lent) =
            self.room_lent_within(reliability, priority, reserved, &mut emit.deadline);
        match room {
            crate::link::LinkRoom::Free => {}
            crate::link::LinkRoom::Congested => return Ok(UnicastPush::Congested),
            // A retired link takes no frame: the send is refused before an SN is minted for it,
            // rather than written for no link and answered as sent.
            crate::link::LinkRoom::Gone => return Err(self.writer_gone(reliability, priority)),
        }
        #[cfg(feature = "transport-tx-lend")]
        let mut room_lent = room_lent;
        // A build that lends no slot is lent none with its room.
        #[cfg(not(feature = "transport-tx-lend"))]
        let _ = room_lent;
        // A build without batching opens no window, and has no open frame to join.
        #[cfg(not(feature = "transport-batching"))]
        let in_window = {
            let _ = in_window;
            false
        };
        // A build that neither batches nor lends reads it nowhere else.
        #[cfg(not(any(feature = "transport-batching", feature = "transport-tx-lend")))]
        let _ = in_window;
        // Why a window's frame is staged on the heap, counted once it is.
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-tx-lend",
            not(feature = "tx-lend-only")
        ))]
        let mut heap_why = HeapStage::NoSlot;
        // A lend-only build asks for the whole budget for every frame, as zenoh-pico's batch is the
        // budget whatever it carries, so nothing measures a message before it is written; a build
        // with a heap asks that for a window's frame, which grows to it, and the message's worst
        // case for a frame sent whole.
        #[cfg(feature = "tx-lend-only")]
        let want = emit.mtu;
        #[cfg(all(feature = "transport-tx-lend", not(feature = "tx-lend-only")))]
        let want = if in_window {
            emit.mtu
        } else {
            // The widest prefix and a possible ext_qos, as the heap frame reserves.
            emit.worst_case_payload.saturating_add(1 + 10 + 2)
        };
        // A window in its conduit's band, a frame sent whole on the conduit its ext_qos names, as
        // the heap frame's send does.
        #[cfg(feature = "transport-tx-lend")]
        let lend_priority = if in_window {
            priority
        } else {
            emit.ext_qos.unwrap_or(crate::qos::Priority::DEFAULT)
        };
        // The SN is minted where the frame is written, once a slot was lent: a link that lent none
        // leaves it unminted, and a frame that does not leave gives it back below.
        #[cfg(feature = "transport-tx-lend")]
        let mut minted: Option<crate::sn::Sn> = None;
        #[cfg(feature = "transport-tx-lend")]
        let lent = self.with_conduit_link(reliability, lend_priority, |link| {
            use sce_forge_runtime::codec::CodecError;
            // The slot lent with the room, when this link lent it, and asked for here otherwise.
            let grant = room_lent.take_on(link);
            // Lent from where `acquire` wrote it: bound out of its `Option` it would be copied
            // first. A link retired under the half lends nothing, and the heap frame's send
            // answers that its writer went; the slot it lent with the room it gave back as it
            // went.
            let held = link.hold();
            let mut lease = held
                .as_deref()
                .and_then(|driver| self.lease_with_room(link, driver, grant, want, lend_priority));
            let Some(slot) = lease.as_mut() else {
                return FrameLend::Heap;
            };
            // A window's frame grows across calls up to the whole budget, which a shorter slot
            // would close earlier than the budget does: refused before an SN is minted for it.
            if in_window && slot.capacity() < emit.mtu {
                #[cfg(all(feature = "transport-batching", not(feature = "tx-lend-only")))]
                {
                    heap_why = HeapStage::ShortSlot;
                }
                return FrameLend::Heap;
            }
            // Over a slot that holds the whole budget a frame that crosses it is past the budget;
            // over a shorter one the slot is what is short.
            let whole_budget = slot.capacity() >= emit.mtu;
            let sn = self.tx.frame_sn.mint(priority, emit.reliable, emit.sn_mask);
            minted = Some(sn);
            // Held to the budget, so a message past it is refused where it crosses it and its
            // payload is not copied in; a window kept open keeps the hold for what is appended.
            slot.hold_to(emit.mtu);
            let written = crate::frame_encode::encode_frame_envelope_into(
                slot.frame_mut(),
                crate::sn::to_wire(sn),
                crate::frame_encode::frame_flags(emit.reliable),
                emit.ext_qos,
                crate::tx_buf::wire_body(encode_body),
            );
            match written {
                Ok(()) => {}
                Err(CodecError::BufferOverflow) if whole_budget => {
                    // The chain's first fragment is written in this slot again.
                    #[cfg(feature = "transport-fragmentation")]
                    if let Some(lease) = lease.take() {
                        room_lent.keep(link, lease);
                    }
                    return FrameLend::PastMtu;
                }
                Err(CodecError::BufferOverflow) => return FrameLend::Heap,
                // An encoder's refusal in a window's slot takes the oversize path, whose first
                // fragment's write runs the encoder again and answers the refusal there
                // (`send_fragment`).
                Err(_) if in_window => return FrameLend::PastMtu,
                Err(refused) => return FrameLend::Refused(refused),
            }
            #[cfg(feature = "transport-batching")]
            if in_window {
                let idx = TxConduits::<R>::conduit_index(priority);
                if let Some(stale) = link.batch_slots.get(idx).and_then(LentRecord::take) {
                    // A record with no open frame naming it: the stage and the link disagree,
                    // which the shared conduit lock rules out. Give the slot back rather than
                    // lose it, and say so.
                    if let Some(driver) = held.as_deref() {
                        crate::link::BoxedLinkDriver::tx_slot_abort(driver, stale);
                    }
                    batch.lend.lost = batch.lend.lost.wrapping_add(1);
                }
                batch.lend.slot_frames = batch.lend.slot_frames.wrapping_add(1);
                // A link whose slots come from a pool the session's other links share keeps none
                // past this message while the pool has no other free: the frame leaves now with
                // this message alone, as the window's flush would send it, and the next link that
                // asks for a slot finds one.
                #[cfg(feature = "session-unicast-accept")]
                let keeps = held
                    .as_deref()
                    .is_none_or(crate::link::BoxedLinkDriver::tx_slot_spare);
                #[cfg(not(feature = "session-unicast-accept"))]
                let keeps = true;
                if keeps {
                    let open = lease.take().map(crate::tx_lease::TxLease::keep_open);
                    if let (Some(record), Some(open)) = (link.batch_slots.get(idx), open.as_ref()) {
                        record.hold(open.slot());
                    }
                    batch.stage.lent = open;
                    batch.stage.count = 1;
                    return FrameLend::Sent;
                }
                batch.stage.count = 0;
            }
            self.tx
                .emit_on_link(link, &[], Some(slot), reliability, lend_priority, false);
            FrameLend::Sent
        });
        #[cfg(feature = "transport-tx-lend")]
        if let Some(sn) = minted {
            emit.sn = sn;
        }
        // A window counts its own opening (above); a frame sent whole is counted here.
        #[cfg(feature = "transport-tx-lend")]
        if lent == FrameLend::Sent && !in_window {
            batch.frame_lend.slot_frames = batch.frame_lend.slot_frames.wrapping_add(1);
        }
        #[cfg(feature = "tx-lend-only")]
        {
            match lent {
                FrameLend::Sent => Ok(UnicastPush::Pushed),
                #[cfg(feature = "transport-fragmentation")]
                FrameLend::PastMtu => self.emit_fragment_chain(
                    batch,
                    crate::frame_encode::FragmentBody::Encoded(encode_body),
                    emit,
                    room_lent,
                ),
                #[cfg(not(feature = "transport-fragmentation"))]
                FrameLend::PastMtu => {
                    // What only a fragment chain reads is unread here, as in
                    // `emit_frame_or_fragments` without fragmentation.
                    let _ = (
                        emit.sn,
                        emit.sn_mask,
                        emit.max_reassembly_bytes,
                        emit.deadline,
                    );
                    // The frame took the SN it was written with before it crossed the budget:
                    // given back, as a refused encode's is, or the conduit's next frame leaves a
                    // gap in a reliable channel that no frame fills.
                    self.tx.frame_sn.unmint(priority, emit.reliable);
                    Err(crate::send_wire_error::SendWireError::LinkRefused(
                        self.tx.refuse(crate::link::LinkDropCause::Oversize),
                    ))
                }
                // No slot, or one short of the frame. A slot that was lent and then found short
                // took the SN its frame was written with, which is given back, as a refused
                // encode's is, so the conduit's next frame carries it: kept, it would be a gap in a
                // reliable channel that no frame fills. A link that lent none took no SN.
                FrameLend::Heap => {
                    if minted.is_some() {
                        self.tx.frame_sn.unmint(priority, emit.reliable);
                    }
                    Err(crate::send_wire_error::SendWireError::LinkRefused(
                        self.tx.refuse(crate::link::LinkDropCause::NoTxSlot),
                    ))
                }
                // Refused before a byte left: the SN minted for it is given back.
                FrameLend::Refused(refused) => {
                    self.tx.frame_sn.unmint(priority, emit.reliable);
                    Err(crate::send_wire_error::SendWireError::Codec(refused))
                }
            }
        }
        #[cfg(all(feature = "transport-tx-lend", not(feature = "tx-lend-only")))]
        match lent {
            FrameLend::Sent => return Ok(UnicastPush::Pushed),
            #[cfg(feature = "transport-fragmentation")]
            FrameLend::PastMtu => {
                return self.emit_fragment_chain(
                    batch,
                    crate::frame_encode::FragmentBody::Encoded(encode_body),
                    emit,
                    room_lent,
                )
            }
            // Refused before a byte left: the SN minted for it is given back.
            FrameLend::Refused(refused) => {
                self.tx.frame_sn.unmint(priority, emit.reliable);
                return Err(crate::send_wire_error::SendWireError::Codec(refused));
            }
            // Written on the heap below, under the SN given back here, which is the one the heap
            // frame mints: nothing else takes one while the conduit's lock is held.
            _ => {
                if minted.is_some() {
                    self.tx.frame_sn.unmint(priority, emit.reliable);
                }
                if !in_window {
                    batch.frame_lend.heap_frames = batch.frame_lend.heap_frames.wrapping_add(1);
                }
            }
        }
        // The heap frame, for every frame no lent slot took: under the conduit's lock the SN is
        // minted, the frame written and emitted (zenoh-pico's TX mutex, R311kf).
        #[cfg(not(feature = "tx-lend-only"))]
        {
            emit.sn = self.tx.frame_sn.mint(priority, emit.reliable, emit.sn_mask);
            #[cfg(feature = "transport-batching")]
            if in_window {
                let stage = &mut batch.stage;
                // +2 for a possible ext_qos ([0x31][VLE(priority)]) that begin_frame may append
                // (symmetric with encode_frame_envelope).
                stage
                    .buf
                    .reserve(emit.worst_case_payload.saturating_add(1 + 10 + 2));
                let staged = match crate::frame_encode::begin_frame(
                    &mut stage.buf,
                    crate::sn::to_wire(emit.sn),
                    crate::frame_encode::frame_flags(emit.reliable),
                    emit.ext_qos,
                ) {
                    Ok(()) => {
                        let mut sink = crate::tx_buf::TxSink::new(&mut stage.buf);
                        encode_body.write_body(&mut sink)
                    }
                    Err(refused) => Err(refused),
                };
                if let Err(refused) = staged {
                    // The body refused its message: the frame it opened is dropped whole and its
                    // SN given back, before a byte left.
                    stage.buf.clear();
                    stage.count = 0;
                    self.tx.frame_sn.unmint(priority, emit.reliable);
                    return Err(crate::send_wire_error::SendWireError::Codec(refused));
                }
                if stage.buf.len() > emit.mtu {
                    // The message alone is past the budget, which no batch carries: it leaves by
                    // the oversize path, still under the lock, and the stage is left empty, so a
                    // refusal there stages nothing for a later flush to send half of.
                    let frame = core::mem::take(&mut stage.buf);
                    stage.count = 0;
                    return self.emit_frame_or_fragments(batch, &frame, emit);
                }
                stage.count = 1;
                #[cfg(feature = "transport-tx-lend")]
                batch.lend.count_heap(heap_why);
                return Ok(UnicastPush::Pushed);
            }
            let wire = match crate::frame_encode::encode_frame_envelope(
                crate::sn::to_wire(emit.sn),
                crate::frame_encode::frame_flags(emit.reliable),
                emit.worst_case_payload,
                emit.ext_qos,
                crate::tx_buf::wire_body(encode_body),
            ) {
                Ok(wire) => wire,
                // The body refused its message: refused before a byte left, with its SN given
                // back.
                Err(refused) => {
                    self.tx.frame_sn.unmint(priority, emit.reliable);
                    return Err(crate::send_wire_error::SendWireError::Codec(refused));
                }
            };
            self.emit_frame_or_fragments(batch, &wire, emit)
        }
    }

    /// R311jq — terminal emit for one already-encoded outbound frame:
    /// send as-is when it fits `mtu`, else re-frame the network-message
    /// body as a `T_MID_FRAGMENT` chain (zenoh-pico
    /// `_z_transport_tx_send_fragment` parity). Shared by the immediate
    /// path and the batching oversize arm so the fragment decision stays
    /// in one place.
    ///
    /// The FRAME body is the tail after the 1-byte header + `VLE(sn)`;
    /// slice it rather than re-encoding (`vle_width` = base-128 width of
    /// `sn`). The oversize FRAME's already-minted `sn` IS the first
    /// fragment's SN; the chain reserves only the `count - 1` follow-on SNs
    /// (`fragment_body` projects the walk onto the ring of `sn_mask`, R311kb),
    /// so the chunk SNs are ring-consecutive from `sn` with NO skipped SN
    /// (R311y206 — matching zenoh `pipeline.rs` + the
    /// `multicast_frame_or_fragments` twin; the pre-y206 code discarded `sn`
    /// and reserved a fresh block, leaving a 1-SN wire gap). The caller's `sn`
    /// mint and this follow-on reserve both run inside the one conduit-lock
    /// hold, so the split reservation is atomic w.r.t. a concurrent sender
    /// (the reassembly dispatcher aborts a non-consecutive chain).
    ///
    /// Fixed-memory step S4 — the heap frame's terminal emit: under
    /// `tx-lend-only` there is no heap frame to emit, so the function is not
    /// compiled (its callers are the heap arms, which are not either).
    #[cfg(all(
        not(feature = "tx-lend-only"),
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    fn emit_frame_or_fragments(
        &self,
        batch: &mut BatchTx,
        frame: &[u8],
        emit: FrameEmit,
    ) -> Result<UnicastPush, crate::send_wire_error::SendWireError> {
        let FrameEmit {
            ext_qos,
            sn,
            reliable,
            mtu,
            ..
        } = emit;
        let reliability = if reliable {
            crate::reliability::Reliability::Reliable
        } else {
            crate::reliability::Reliability::BestEffort
        };
        #[cfg(feature = "transport-fragmentation")]
        {
            if frame.len() > mtu {
                // R311y215 — strip the frame's own ext_qos (if any) along with the
                // header + VLE(sn): the fragments re-frame their OWN ext_qos,
                // so `body` must be ONLY the NetworkMessage batch (else the stale
                // `[0x31][priority]` prepends to the reassembled batch and breaks
                // the peer's parse_frame_payload).
                let body =
                    crate::frame_encode::frame_wire_body(frame, crate::sn::to_wire(sn), ext_qos);
                return self.emit_fragment_chain(
                    batch,
                    crate::frame_encode::FragmentBody::Bytes(body),
                    emit,
                    RoomLent::none(),
                );
            }
        }
        // Without fragmentation a frame past the budget leaves whole, so what
        // only a chain reads is unread here.
        #[cfg(not(feature = "transport-fragmentation"))]
        let _ = (
            batch,
            sn,
            mtu,
            emit.sn_mask,
            emit.max_reassembly_bytes,
            emit.deadline,
        );
        // The frame's conduit reconstructed from its own ext_qos (`Some(p)` iff
        // `p != DEFAULT`, else `None -> DEFAULT`) — the same key the SN mint used.
        self.send_wire(
            frame,
            reliability,
            ext_qos.unwrap_or(crate::qos::Priority::DEFAULT),
        );
        Ok(UnicastPush::Pushed)
    }

    /// The fragment chain of a message, whichever form the message is in
    /// ([`crate::frame_encode::FragmentBody`]): the bytes of a heap frame, or the
    /// encoder a lent chain re-runs per fragment, each fragment encoded straight
    /// into a slot the conduit's link lends with the encoder keeping only that
    /// fragment's range of the message (`frame_encode::write_fragment`). One walk,
    /// so the two forms cannot differ in anything but where the bytes are written.
    ///
    /// Nothing measures the message first: the first fragment's write runs the
    /// encoder over the whole message, the plan cuts that fragment as every message
    /// past one chunk is cut (`FragmentPlan::measured_by_first`), and the chain is
    /// admitted between that write and its emit. `emit.sn` was minted for the frame
    /// the message did not fit, and every end of the chain before its first fragment
    /// left gives it back.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    // Out of line, so the heap frame's emit and the lent entry share one walk.
    #[cold]
    #[inline(never)]
    fn emit_fragment_chain<'s>(
        &'s self,
        batch: &mut BatchTx,
        body: crate::frame_encode::FragmentBody<'_>,
        emit: FrameEmit,
        mut lent: RoomLent<'s, R>,
    ) -> ChainEnd {
        let FrameEmit {
            ext_qos,
            sn,
            reliable,
            mtu,
            sn_mask,
            deadline,
            ..
        } = emit;
        let reliability = crate::reliability::Reliability::from_reliable_bool(reliable);
        // The conduit the follow-on SNs reserve on IS the frame's conduit:
        // `ext_qos = Some(p)` iff the effective priority `p != DEFAULT`
        // (dispatch_network_message_at), and a DEFAULT frame carries `None`,
        // so `ext_qos.unwrap_or(DEFAULT)` reconstructs the effective
        // priority exactly (no separate param — keeps the arg count sane).
        let priority = ext_qos.unwrap_or(crate::qos::Priority::DEFAULT);
        // R311y215 — a QoS chain carries an ext_qos on every fragment, so
        // the count (which the follow-on SN reserve below must match) uses
        // the same qos budget the `fragment_body` chunker does.
        // R2238 (open-debt item 580) — the chain STREAMS: one fragment
        // is built, paid for out of the session's finite fragment TX
        // budget, and written, and only then is the next one built.
        //
        // The pre-R2238 code reserved `count - 1` follow-on SNs up
        // front and then walked a `Vec` the encoder had already
        // materialised whole. Both halves of that are now per-fragment,
        // and the SN policy is UNCHANGED by it: the oversize frame's
        // already-minted `sn` IS the first fragment's SN and each
        // further fragment reserves exactly one more, so the chain
        // stays ring-consecutive from `sn` with no skipped SN
        // (R311y206; zenoh `io/zenoh-transport/src/common/pipeline.rs`
        // @ `fn on_next_fragment` reuses
        // the frame SN slot and the `multicast_frame_or_fragments`
        // twin does the same). Reserving as we go rather than in
        // advance is not a weakening: the whole walk runs inside the
        // one conduit-lock hold, which is what made the split
        // reservation atomic w.r.t. a concurrent sender in the first
        // place. What it BUYS is that an abandoned chain reserves
        // only the SNs it actually put on the wire, instead of
        // punching a `count`-wide hole in the conduit's ring.
        //
        // R311y215 — every reserve is on the SAME (priority, reliable)
        // conduit the first fragment minted from (the base-mint +
        // reserve MUST share one conduit key, else conduit[priority]
        // under-advances and reuses an SN).
        //
        // ARCHITECTURE section 9.1 — the PLAN walks the chain and each
        // fragment is written by `Self::send_fragment`, into a lent slot
        // where the link lends one and on the heap where it does not.
        let mut plan =
            crate::frame_encode::FragmentPlan::measured_by_first(mtu, sn, sn_mask, ext_qos);
        // A fresh plan opens with its first span.
        let Some(first) = plan.next_span() else {
            return Ok(UnicastPush::Pushed);
        };
        // The chain is admitted by its first fragment's send, between that fragment's write and
        // its emit (`Self::admit_chain`). That fragment is written in the slot lent with the room
        // the frame asked for.
        let on = ChainConduit { reliable, ext_qos };
        let len = match self.send_fragment(batch, &first, body, on, Some(&emit), &mut lent) {
            Ok(len) => len,
            // Nothing of the message left. The conduit's lock has been held since `sn` was
            // minted, so it is still the last one, and the next frame on the channel must
            // carry it again. Left spent it is a 1-SN hole in the reliable ring, which the
            // half-window check of a peer that does not tolerate it (zenoh-pico: the session
            // closes at the next frame) turns into a lost session, while the caller was told
            // only that this one message failed.
            Err(end) => {
                self.tx.frame_sn.unmint(priority, reliable);
                return end;
            }
        };
        plan.measure(len);
        let mut deadline = deadline;
        deadline.next_fragment();
        // A chain abandoned once some of it is on the wire ends in one place: the stop fragment
        // at the SN the abandoned fragment would have had, reserved first unless the fragment
        // reserved it already, and the answer the abandon gives.
        let (stop_sn, reserve_stop, abandoned) = loop {
            // The span is taken before the draw, so its SN names the fragment
            // this iteration is about to send — which is also the SN
            // the stop fragment takes if the draw fails, keeping the
            // conduit's ring gapless across the abandon. The plan is not read
            // again once a draw fails.
            let Some(span) = plan.next_span() else {
                return Ok(UnicastPush::Pushed);
            };
            let this_sn = span.sn;
            // R2926 — each further fragment waits for room against the
            // message's ONE deadline, as upstream's chain waits for a
            // batch per fragment (`io/zenoh-transport/src/common/pipeline.rs`
            // @ `// Otherwise, an ephemeral batch is created to send the stop fragment`).
            // The first fragment's room was asked before its SN was
            // minted. A chain that runs out mid-way is abandoned the way
            // a spent fragment budget abandons it just below: under the
            // `tx-fragment-credit` policy the stop fragment, outside the queue's bound as upstream's
            // ephemeral batch is outside its pool, and the message is a
            // congestion drop. A chain whose every frame's room the sender reserved asks for
            // none: that room is the sender's, and asking would count its own promise.
            if !deadline.is_covered() {
                // A slot still held for the chain goes back before the next is asked for, and
                // the one lent with this room is the fragment's.
                lent.give_back();
                let room;
                (room, lent) = self.room_lent_within(reliability, priority, false, &mut deadline);
                if room == crate::link::LinkRoom::Congested {
                    // (A stop marker the link lends no slot for is lost, and the
                    // peer's staged chain with it: there is nothing more to send
                    // it on a profile that has no heap frame to fall back to.)
                    break (this_sn, true, Ok(UnicastPush::Congested));
                }
            }
            // Fragments are already on the wire and the peer is
            // staging them. Tell it to stop — the marker is the
            // abandon NOTICE, not chain payload, so it is drawn
            // OUTSIDE the budget (upstream's ephemeral stop batch
            // is outside its pool for the same reason). It does
            // spend an SN, which zenoh's receive-side `SeqNum::roll`
            // requires of every accepted transport message.
            #[cfg(feature = "tx-fragment-credit")]
            if deadline.credits_fragments() && !self.tx.take_fragment_credit() {
                break (
                    this_sn,
                    true,
                    Err(crate::send_wire_error::SendWireError::FragmentTxBudgetExhausted),
                );
            }
            self.tx.frame_sn.reserve_next(priority, reliable);
            // Every fragment rides the frame's conduit (`priority`
            // reconstructed above == the SN-mint conduit) so the whole
            // chain pins to one link (y217 one-conduit=one-link).
            // A fragment that does not leave ends the chain after the ones already on the wire,
            // as below: the stop marker on the SN reserved for it, or that SN given back.
            if let Err(end) = self.send_fragment(batch, &span, body, on, None, &mut lent) {
                break (this_sn, false, end);
            }
            deadline.next_fragment();
        };
        #[cfg(feature = "tx-fragment-credit")]
        if deadline.credits_fragments() {
            if reserve_stop {
                self.tx.frame_sn.reserve_next(priority, reliable);
            }
            let _ = self.send_fragment(
                batch,
                &crate::frame_encode::FragmentSpan::stop(stop_sn),
                body,
                on,
                None,
                &mut lent,
            );
            return abandoned;
        }
        // Without the stop fragment (the policy off, or a build without it) the chain ends where
        // it was cut, as zenoh-pico's does when a
        // fragment's write fails: nothing more of it leaves, and the peer lets go of what it
        // staged when the next chain begins. The sequence number of the fragment that did not
        // leave is given back where it was reserved, so the conduit's ring has no gap.
        #[cfg(not(feature = "tx-fragment-credit"))]
        let _ = stop_sn;
        if !reserve_stop {
            self.tx.frame_sn.unmint(priority, reliable);
        }
        abandoned
    }

    /// Put ONE fragment of a chain on its conduit's link: written straight into
    /// a slot that link lends when it lends one that holds the fragment, else
    /// written on the heap and sent through the byte door. The bytes are the
    /// same either way (`frame_encode::write_fragment` writes both); where they
    /// went is counted on the conduit ([`FragmentLendCounts`]). Answers the length
    /// of the message the fragment was cut from, which its write measures.
    ///
    /// The conduit is the frame's: `ext_qos` reconstructs its priority as the
    /// SN mint did, so every fragment of a chain is lent by, and sent on, the
    /// one link the conduit is routed to.
    ///
    /// `admit` is the frame a chain's first fragment is cut from, which the chain is admitted
    /// by between that fragment's write and its emit, with the length the write measured
    /// ([`Self::admit_chain`]): a refusal ends the chain with the fragment unsent (a lent slot
    /// goes back with the lease).
    #[cfg(all(
        feature = "transport-fragmentation",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    // Out of line: the chain writes a fragment from its loop and its stop marker from one body.
    #[inline(never)]
    fn send_fragment(
        &self,
        batch: &mut BatchTx,
        span: &crate::frame_encode::FragmentSpan,
        body: crate::frame_encode::FragmentBody<'_>,
        on: ChainConduit,
        admit: Option<&FrameEmit>,
        lent: &mut RoomLent<'_, R>,
    ) -> Result<usize, ChainEnd> {
        let ChainConduit { reliable, ext_qos } = on;
        let reliability = crate::reliability::Reliability::from_reliable_bool(reliable);
        let priority = ext_qos.unwrap_or(crate::qos::Priority::DEFAULT);
        // A build that lends no slot holds none for the fragment.
        #[cfg(not(feature = "transport-tx-lend"))]
        let _ = lent;
        // The fragment in a slot the conduit's link lends: `Ok` once the slot decided it (sent,
        // or the chain ended by `admit`), `Err(None)` when the link lent none, and
        // `Err(Some(why))` when the write refused the slot it was lent.
        #[cfg(feature = "transport-tx-lend")]
        let lent = self.with_conduit_link(reliability, priority, |link| {
            // The slot lent with the room the fragment asked for, when this link lent it.
            let grant = lent.take_on(link);
            // Lent from where `acquire` wrote it, as `write_n_msg` lends its slot.
            let held = link.hold();
            let mut lease = held.as_deref().and_then(|driver| {
                self.lease_with_room(link, driver, grant, span.wire_bound(), priority)
            });
            let Some(slot) = lease.as_mut() else {
                return Err(None);
            };
            let len = match crate::frame_encode::write_fragment(
                slot.frame_mut(),
                span,
                body,
                reliable,
                ext_qos,
            ) {
                Ok(len) => len,
                Err(why) => return Err(Some(why)),
            };
            if let Some(Err(end)) = admit.map(|emit| self.admit_chain(len, span, emit)) {
                return Ok(Err(end));
            }
            self.tx
                .emit_on_link(link, &[], Some(slot), reliability, priority, false);
            Ok(Ok(len))
        });
        #[cfg(feature = "transport-tx-lend")]
        let short = match lent {
            Ok(answer) => {
                if answer.is_ok() {
                    let counts = &mut batch.frag_lend;
                    counts.slot_fragments = counts.slot_fragments.wrapping_add(1);
                }
                return answer;
            }
            // A refusal that is not for room is the encoder's, which no other buffer would
            // answer otherwise.
            Err(Some(why)) if why != sce_forge_runtime::codec::CodecError::BufferOverflow => {
                return Err(Err(crate::send_wire_error::SendWireError::Codec(why)));
            }
            Err(short) => short.is_some(),
        };
        // Fixed-memory step S4 — under `tx-lend-only` no slot, or one the
        // fragment does not fit, is a refusal, and the fragment is not written on
        // the heap.
        #[cfg(feature = "tx-lend-only")]
        {
            let _ = short;
            Err(Err(crate::send_wire_error::SendWireError::LinkRefused(
                self.tx.refuse(crate::link::LinkDropCause::NoTxSlot),
            )))
        }
        #[cfg(not(feature = "tx-lend-only"))]
        {
            // A fragment the slot cannot hold gave the slot back (the lease's drop) and is
            // written on the heap below.
            #[cfg(feature = "transport-tx-lend")]
            {
                let counts = &mut batch.frag_lend;
                if short {
                    counts.heap_short_slot = counts.heap_short_slot.wrapping_add(1);
                } else {
                    counts.heap_no_slot = counts.heap_no_slot.wrapping_add(1);
                }
            }
            #[cfg(not(feature = "transport-tx-lend"))]
            let _ = batch;
            let mut wire = alloc::vec::Vec::with_capacity(span.wire_bound());
            // The vector refuses no write, but the body can refuse itself (an encoder that composes
            // its message as it writes it), as it does in a slot: refused before a byte leaves.
            let len =
                match crate::frame_encode::write_fragment(&mut wire, span, body, reliable, ext_qos)
                {
                    Ok(len) => len,
                    Err(why) => return Err(Err(crate::send_wire_error::SendWireError::Codec(why))),
                };
            if let Some(Err(end)) = admit.map(|emit| self.admit_chain(len, span, emit)) {
                return Err(end);
            }
            self.send_wire(&wire, reliability, priority);
            Ok(len)
        }
    }

    /// Whether a chain whose first fragment measured its message at `len` bytes may begin: asked
    /// between that fragment's write and its emit, in this order, so a refusal ends the chain
    /// before a byte of it leaves. `first` is that fragment's span and `emit` the frame the
    /// message did not fit.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    fn admit_chain(
        &self,
        len: usize,
        first: &crate::frame_encode::FragmentSpan,
        emit: &FrameEmit,
    ) -> Result<(), ChainEnd> {
        // `len` is EXACTLY what a receiver stages: the chunks carry it and nothing else, and
        // the reassembler rejoins them into it. So it is the right unit to test against the
        // slot cap — the framed message would over-count by the header the fragments strip,
        // and the caller's payload would under-count by the network-message envelope they
        // keep. A message past the cap spends no fragment credit.
        if len > emit.max_reassembly_bytes {
            return Err(Err(
                crate::send_wire_error::SendWireError::ExceedsReassemblyCap,
            ));
        }
        // A sender that may not wait can send a chain only when the lane holds the whole of it
        // at once. A chain is wire-atomic: it is not put down at the fragment the lane fills at
        // and picked up again later, so a chain the lane cannot hold would be begun, abandoned
        // at the same fragment and begun again, for ever, by a sender that asks for room
        // without waiting. Every fragment but the last has to find the lane under its bound
        // with the ones before it queued, and a fragment weighs at most `mtu`. The sender sends
        // it waiting. The chain that fits may still find the lane full and is abandoned and put
        // down for later, which is what a probe does with a frame. A probe exists where the
        // session has its heap (`alloc`).
        #[cfg(feature = "alloc")]
        if emit.deadline.is_probe() {
            let priority = emit.ext_qos.unwrap_or(crate::qos::Priority::DEFAULT);
            let before_last = first.fragments_after(len).saturating_mul(emit.mtu);
            if before_last >= self.tx.lane_bytes(priority) {
                return Err(Ok(UnicastPush::Chain));
            }
        }
        #[cfg(not(feature = "alloc"))]
        let _ = first;
        // Nothing left this session, and nothing has left for THIS message: there is no chain
        // for a peer to be holding, so no marker is due. Upstream's equivalent arm restores the
        // SN and writes nothing (`common/pipeline.rs`, `ext_first.is_some()`), and so does
        // this.
        #[cfg(feature = "tx-fragment-credit")]
        if emit.deadline.credits_fragments() && !self.tx.take_fragment_credit() {
            return Err(Err(
                crate::send_wire_error::SendWireError::FragmentTxBudgetExhausted,
            ));
        }
        Ok(())
    }
}

/// How a chain ends before its walk is done: the answer the push gives, a refusal among them.
#[cfg(all(
    feature = "transport-fragmentation",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
type ChainEnd = Result<UnicastPush, crate::send_wire_error::SendWireError>;

/// The limits a group's frames are cut, numbered and waited for by, settled when the group is
/// joined: a group has no handshake, so its terms are its own and every member's
/// (`crate::multicast_params::MulticastParams`), where a link's are settled by its establishment.
#[derive(Debug, Clone)]
pub struct GroupTxLimits {
    /// The bytes one frame may fill; a message past it leaves as a fragment chain.
    pub frame_budget: usize,
    /// The sequence number ring every frame of the group is numbered in.
    pub sn_mask: crate::sn::Sn,
    /// The longest chain a member of this profile can rejoin; a longer message is refused.
    pub max_reassembly_bytes: usize,
    /// Whether the group runs a conduit per priority and its frames carry their priority. Read
    /// only where the build has the per-priority conduits (`transport-qos`): without them the
    /// group has one conduit, as zenoh-pico's multicast transport does.
    pub qos: bool,
    /// Whether the group's batches are compressed. Read only where the build compresses
    /// (`transport-compression`).
    pub compresses: bool,
    /// The waits a message may spend for room, by whether it may be dropped.
    pub tx_queue: crate::session_init_params::TxQueueConf,
}

impl GroupTxLimits {
    /// The limits of the group `params` describes, which its JOIN states and every member frames
    /// by: its frames cut to the group's frame budget and numbered on its ring, its conduits and
    /// compression as it runs them, the waits of its queue, and no bound on a chain, since a
    /// member's reassembly cap is its own.
    pub fn of_group(params: &crate::multicast_params::MulticastParams) -> Self {
        Self {
            frame_budget: params.frame_budget(),
            sn_mask: crate::sn::mask_from_res(params.seq_num_res),
            max_reassembly_bytes: usize::MAX,
            qos: params.is_qos,
            compresses: params.compression,
            tx_queue: params.tx_queue,
        }
    }

    /// The conduit a message of `priority` rides: its own where the group runs QoS, the group's
    /// one conduit otherwise, as zenoh's one pipeline maps every message by the stages its
    /// transport was built with
    /// (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `// If the queue is not QoS, it means that we only have one priority with index 0.`).
    pub fn conduit_of(&self, priority: Priority) -> Priority {
        #[cfg(feature = "transport-qos")]
        {
            if self.qos {
                priority
            } else {
                Priority::DEFAULT
            }
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            let _ = priority;
            Priority::DEFAULT
        }
    }
}

/// The conduit a network message rides: its priority and whether its reliable channel. Two bytes,
/// passed in a register.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conduit {
    /// The priority the message is sent at, before its transport maps it to a conduit it runs.
    pub priority: Priority,
    /// Whether it rides the reliable channel.
    pub reliable: bool,
    /// A reply that may wait in its conduit's open frame while a link's read holds its replies, so
    /// that it leaves with the `Final` after it. A group holds none.
    #[cfg(feature = "transport-batching")]
    pub held: bool,
}

#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
impl Conduit {
    /// The conduit of a message that is not held.
    pub fn new(priority: Priority, reliable: bool) -> Self {
        Self {
            priority,
            reliable,
            #[cfg(feature = "transport-batching")]
            held: false,
        }
    }
}

/// What a send tells its transport of the bytes its message encodes to: a heap frame is reserved
/// by it, and a link that sizes its slot by the ask is asked for it. A lend-only build has neither:
/// each of its frames asks for the whole batch budget, as zenoh-pico's batch is the budget whatever
/// it carries, so its sends measure nothing and the hint is nothing.
#[cfg(all(
    not(feature = "tx-lend-only"),
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
pub type SizeHint = usize;

/// [`SizeHint`] of a lend-only build: nothing.
#[cfg(all(
    feature = "tx-lend-only",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeHint;

/// The hint of a message `measure` sizes, measured only where a frame is sized by it.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
#[inline(always)]
pub fn size_hint(measure: impl FnOnce() -> usize) -> SizeHint {
    #[cfg(not(feature = "tx-lend-only"))]
    {
        measure()
    }
    #[cfg(feature = "tx-lend-only")]
    {
        let _ = measure;
        SizeHint
    }
}

/// One network message a transport sends, before its body: the conduit it rides, its own QoS
/// (whose congestion control says whether it may be dropped and whose express flag whether it
/// leaves at once) and the bound of its body. What the counters take it as is counted where the
/// message is pushed, beside it, and is no part of how it is sent. The same value
/// whatever the transport: a link's dispatch and a group's transmit state read it alike, as
/// zenoh-pico's one send reads one `_z_network_message_t` for either
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `z_result_t _z_send_n_msg(`).
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outbound {
    /// The conduit and channel the message rides.
    pub conduit: Conduit,
    /// The message's own QoS.
    pub qos: crate::sample::QosLevel,
    /// The most its body encodes to.
    pub size: SizeHint,
}

#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
impl Outbound {
    /// A publication: on the band its publisher chose, on its channel, by its own QoS.
    pub fn publication(
        priority: Priority,
        reliable: bool,
        qos: crate::sample::QosLevel,
        size: SizeHint,
    ) -> Self {
        Self {
            conduit: Conduit::new(priority, reliable),
            qos,
            size,
        }
    }

    /// A message whose own QoS names its band: a query, a reply, the final of a query's replies
    /// (`commons/zenoh-protocol/src/network/mod.rs` @
    /// `NetworkBodyRef::Response(msg) => msg.ext_qos.get_priority(),`).
    pub fn own_band(qos: crate::sample::QosLevel, reliable: bool, size: SizeHint) -> Self {
        Self {
            conduit: Conduit::new(qos.priority(), reliable),
            qos,
            size,
        }
    }

    /// A control message, a declaration, an interest or an OAM: on the Control band, by its own
    /// QoS's congestion control and express flag.
    pub fn control(qos: crate::sample::QosLevel, reliable: bool, size: SizeHint) -> Self {
        Self {
            conduit: Conduit::new(Priority::Control, reliable),
            qos,
            size,
        }
    }

    /// Whether the message may be dropped when its conduit's link has no room within its wait:
    /// zenoh's `is_droppable`, a best-effort message or one whose congestion control drops
    /// (`commons/zenoh-protocol/src/network/mod.rs` @ `!self.is_reliable() || self.congestion_control() == CongestionControl::Drop`).
    pub fn droppable(&self) -> bool {
        !self.conduit.reliable || self.qos.congestion() == crate::qos::CongestionControl::Drop
    }

    /// Whether the message leaves at once, with what its conduit and the more urgent ones hold.
    pub fn express(&self) -> bool {
        self.qos.is_express()
    }
}

/// What the network counters take of a message once it is pushed: its class, taken before the
/// push, which consumes the body. The band it is counted on is not the message's: the statistics
/// describe the transport, so every message, a link's or a group's, is counted on the band of the
/// conduit its frame rides, which the transport reads where it counts. Without `transport-stats`
/// there is nothing to count and it holds nothing.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
#[derive(Clone, Copy)]
pub struct TxCount {
    #[cfg(feature = "transport-stats")]
    class: crate::stats::NetworkStatsClass,
}

#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
impl TxCount {
    /// A message of `class`. A sender of a build without `transport-stats` hands
    /// `NetworkStatsClass::unread`, which is not kept.
    pub fn new(class: crate::stats::NetworkStatsClass) -> Self {
        #[cfg(feature = "transport-stats")]
        {
            Self { class }
        }
        #[cfg(not(feature = "transport-stats"))]
        {
            let _ = class;
            Self {}
        }
    }

    /// The message's class.
    #[cfg(feature = "transport-stats")]
    pub fn class(&self) -> &crate::stats::NetworkStatsClass {
        &self.class
    }
}

/// One network message a transport sends, lent for the call: the message before its body
/// ([`Outbound`]), what the counters take of it once pushed ([`TxCount`]) and the encoder that
/// writes its body where the frame is built. A message written from borrowed parts is sent as this
/// and is never an owned message, so it costs no allocation of its own.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
#[derive(Clone, Copy)]
pub struct OutboundMessage<'a> {
    /// Its conduit and channel, its own QoS and the bound of its body.
    pub outbound: Outbound,
    /// What the counters take of it once it is pushed.
    pub count: TxCount,
    /// The encoder of the network message the frame carries.
    pub body: &'a (dyn crate::tx_buf::WireWrite + 'a),
}

#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
impl<'a> OutboundMessage<'a> {
    /// `outbound`, of `class`, written by `body`: the one way a message a link or a group sends is
    /// made.
    pub fn new(
        outbound: Outbound,
        class: crate::stats::NetworkStatsClass,
        body: &'a (dyn crate::tx_buf::WireWrite + 'a),
    ) -> Self {
        Self {
            outbound,
            count: TxCount::new(class),
            body,
        }
    }

    /// A publication: on the band its publisher chose and its channel, by its own QoS.
    pub fn publication(
        priority: Priority,
        reliable: bool,
        qos: crate::sample::QosLevel,
        size: SizeHint,
        class: crate::stats::NetworkStatsClass,
        body: &'a (dyn crate::tx_buf::WireWrite + 'a),
    ) -> Self {
        Self::new(
            Outbound::publication(priority, reliable, qos, size),
            class,
            body,
        )
    }

    /// A query, on the band its own QoS names.
    pub fn query(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        class: crate::stats::NetworkStatsClass,
        body: &'a (dyn crate::tx_buf::WireWrite + 'a),
    ) -> Self {
        Self::new(Outbound::own_band(qos, reliable, size), class, body)
    }

    /// A reply to a query, on the band its own QoS names.
    pub fn reply(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        class: crate::stats::NetworkStatsClass,
        body: &'a (dyn crate::tx_buf::WireWrite + 'a),
    ) -> Self {
        Self::new(Outbound::own_band(qos, reliable, size), class, body)
    }

    /// The final of a query's replies, on the band of the query's QoS as its replies ride: a pure
    /// correlation marker, no key and no payload, so control plane though it closes a data-plane
    /// exchange.
    pub fn response_final(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        body: &'a (dyn crate::tx_buf::WireWrite + 'a),
    ) -> Self {
        Self::new(
            Outbound::own_band(qos, reliable, size),
            crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::ResponseFinal),
            body,
        )
    }

    /// A declaration: on the Control band, zenoh's `QoSType::DECLARE`, counted on no payload cell.
    pub fn declaration(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        body: &'a (dyn crate::tx_buf::WireWrite + 'a),
    ) -> Self {
        Self::new(
            Outbound::control(qos, reliable, size),
            crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::Declare),
            body,
        )
    }

    /// An interest: on the Control band, as zenoh's interests ride.
    pub fn interest(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        body: &'a (dyn crate::tx_buf::WireWrite + 'a),
    ) -> Self {
        Self::new(
            Outbound::control(qos, reliable, size),
            crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::Interest),
            body,
        )
    }

    /// An OAM: on the Control band, zenoh's `QoSType::OAM`.
    pub fn oam(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        body: &'a (dyn crate::tx_buf::WireWrite + 'a),
    ) -> Self {
        Self::new(
            Outbound::control(qos, reliable, size),
            crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::Oam),
            body,
        )
    }

    /// The message on `conduit` instead of the one its kind names: a transport that holds a
    /// conduit's frame open for a reason of its own (a face's held replies) marks it so.
    pub fn on(mut self, conduit: Conduit) -> Self {
        self.outbound.conduit = conduit;
        self
    }
}

/// The transmit state of a multicast group: the conduits and frame numbers of a transport, over
/// the transmit half of the one link it sends on, the group's send socket as a driver. A group
/// writes its messages with the walk a unicast session writes with (`TxRoute::write`), compiled
/// once a build, as zenoh-pico's multicast transport sends with the function its unicast one
/// does (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_send_n_msg_inner(`). Its JOIN advertises the numbers the
/// walk has handed its link ([`Self::next_sn`]).
pub struct GroupTx<R: SessionRuntime> {
    tx: TransportTx<R>,
    link: LinkTx<R>,
    limits: GroupTxLimits,
    /// The set an aggregated unicast session routes by: a group sends on its one link, so the set
    /// is empty and every frame leaves by `link`.
    #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
    no_links: crate::session_actions::LinkSet<R>,
}

impl<R: SessionRuntime> GroupTx<R> {
    /// The transmit state of a group that sends on `driver`, every conduit and channel at
    /// `initial_sn`, framed by `limits`. Its send gate is open at once: the limits a link waits
    /// for its establishment to settle are the group's from the start. Its link has no cells in a
    /// registry partition: what it hands over is counted in its wire counters alone.
    pub fn new(driver: R::LinkSink, initial_sn: u64, limits: GroupTxLimits) -> Self {
        Self::made(
            R::place_link(driver),
            initial_sn,
            limits,
            #[cfg(feature = "transport-stats")]
            crate::stats_registry::TransportMetrics::default(),
            #[cfg(feature = "transport-stats")]
            None,
        )
    }

    /// [`Self::new`] counting into the group's registry partition `metrics`, in which its link's
    /// cells are `slot`: the walk counts there each frame it hands the link, as it counts a
    /// unicast link's, until the partition is taken back ([`Self::take_partition`]).
    #[cfg(feature = "transport-stats")]
    pub fn with_partition(
        driver: R::LinkSink,
        initial_sn: u64,
        limits: GroupTxLimits,
        metrics: crate::stats_registry::TransportMetrics,
        slot: crate::stats_registry::LinkSlot,
    ) -> Self {
        Self::made(
            R::place_link(driver),
            initial_sn,
            limits,
            metrics,
            Some(slot),
        )
    }

    /// [`Self::new`] over a link its holder placed already: `place`, the handle the group's
    /// transmit half keeps on the link, which a holder that keeps the link in a row of its own
    /// made, and lets go of after the group's state.
    pub fn placed(place: R::LinkPlace, initial_sn: u64, limits: GroupTxLimits) -> Self {
        Self::made(
            place,
            initial_sn,
            limits,
            #[cfg(feature = "transport-stats")]
            crate::stats_registry::TransportMetrics::default(),
            #[cfg(feature = "transport-stats")]
            None,
        )
    }

    /// [`Self::with_partition`] over a link its holder placed already ([`Self::placed`]).
    #[cfg(feature = "transport-stats")]
    pub fn placed_with_partition(
        place: R::LinkPlace,
        initial_sn: u64,
        limits: GroupTxLimits,
        metrics: crate::stats_registry::TransportMetrics,
        slot: crate::stats_registry::LinkSlot,
    ) -> Self {
        Self::made(place, initial_sn, limits, metrics, Some(slot))
    }

    fn made(
        place: R::LinkPlace,
        initial_sn: u64,
        limits: GroupTxLimits,
        #[cfg(feature = "transport-stats")] metrics: crate::stats_registry::TransportMetrics,
        #[cfg(feature = "transport-stats")] slot: Option<crate::stats_registry::LinkSlot>,
    ) -> Self {
        let link = LinkTx::over_place(
            place,
            #[cfg(feature = "transport-stats")]
            slot,
        );
        #[cfg(feature = "transport-compression")]
        link.settle_compression(limits.compresses);
        link.transport_available.open();
        Self {
            tx: TransportTx::new(
                initial_sn,
                #[cfg(feature = "transport-stats")]
                metrics,
            ),
            link,
            limits,
            #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
            no_links: crate::session_actions::LinkSet::<R>::default(),
        }
    }

    /// The borrow a send of the group is made with: its transmit state and its one link.
    pub fn route(&self) -> TxRoute<'_, R> {
        TxRoute {
            tx: &self.tx,
            own: &self.link,
            #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
            links: &self.no_links,
        }
    }

    /// The sequence number the next frame of `priority`'s conduit on `reliable`'s channel
    /// takes, in the group's ring: what the group's JOIN advertises. A frame the walk handed its
    /// link is behind it, whether or not the socket has written it yet.
    pub fn next_sn(&self, priority: Priority, reliable: bool) -> crate::sn::Sn {
        crate::sn::from_wire(self.tx.frame_sn.next(priority, reliable)) & self.limits.sn_mask
    }

    /// Start every conduit and channel at `initial_sn`, the origin stated for the group's link, in
    /// place of the number the state was made with, so its first JOIN states it as each conduit's
    /// next number. Called before the group's first send: a later call would number its frames
    /// back.
    pub fn start_at(&self, initial_sn: u64) {
        self.tx.frame_sn.reset(initial_sn);
    }

    /// The counters the group's sends are counted into: the walk's emit counts each frame it
    /// handed the group's link here, as a unicast session's sends are counted into its transmit
    /// state's.
    #[cfg(feature = "transport-stats")]
    pub fn stats(&self) -> &crate::stats::TransportStats {
        &self.tx.stats
    }

    /// The group's registry partition and its link's cells in it, `None` for a group made with
    /// none ([`Self::new`]), lent to `f` under the partition's lock, which each count of a send
    /// takes too. `f` takes no other lock.
    #[cfg(feature = "transport-stats")]
    pub fn partition<U>(
        &self,
        f: impl FnOnce(
            &mut crate::stats_registry::TransportMetrics,
            Option<crate::stats_registry::LinkSlot>,
        ) -> U,
    ) -> U {
        let slot = self.link.stats_slot();
        self.tx.metrics(|metrics| f(metrics, slot))
    }

    /// Take the group's registry partition back, leaving an empty one: what the holder of the
    /// partition does once nothing sends on the group any more, so that its counts go on in the
    /// next transmit state it lends the partition to.
    #[cfg(feature = "transport-stats")]
    pub fn take_partition(&self) -> crate::stats_registry::TransportMetrics {
        self.tx.metrics(core::mem::take)
    }

    /// Count a transport message of `bytes` (a JOIN, a Close) that the group's holder handed the
    /// group's link past the walk, as the walk counts each frame it hands over
    /// (`TransportTx::count_wire`): sent when the link took it, a dropped write otherwise.
    #[cfg(feature = "transport-stats")]
    pub fn count_control(&self, bytes: usize, outcome: crate::link::LinkSendOutcome) {
        self.tx.count_wire(&self.link, bytes, outcome);
    }

    /// Send `message`, whose body `body` writes, as a unicast session's dispatch does from its
    /// conduit's lock on: the conduit locked, the frame opened or joined, its room asked within
    /// the message's wait, its sequence number minted and the frame handed to the group's link,
    /// or cut into a chain past the frame budget. A message that may be dropped and finds its
    /// conduit held by another sender does what the queue profile of the group's limits says
    /// (`TxQueueConf::held_drop`): zenoh's asks the link for room within its wait, pico's drops it
    /// at once (`PushOutcome::Held`), as zenoh-pico's dropping send fails its try of the transmit
    /// lock; one that may not be dropped waits for the lock. A control message is sent behind what
    /// the link holds. A body the codec refuses is `PushOutcome::Refused`; a group whose link's
    /// writer is gone, or a send the link refused, is the error.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    pub fn send(
        &self,
        message: Outbound,
        body: &dyn crate::tx_buf::WireWrite,
    ) -> Result<crate::tx_deadline::PushOutcome, crate::send_wire_error::SendWireError> {
        self.send_within(
            message,
            body,
            &self.limits.tx_queue,
            message.droppable(),
            false,
        )
    }

    /// [`Self::send`] of a message that may not wait, whatever its congestion control: its room is
    /// asked with a wait of zero, and a conduit another sender holds drops it at once
    /// (`PushOutcome::Held`), whatever the queue profile says. What the group's own step sends (a
    /// reply its dispatch answers) runs inside the wait a sender of the group waits with, so a
    /// wait of its own could only wait on itself.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    pub fn send_at_once(
        &self,
        message: Outbound,
        body: &dyn crate::tx_buf::WireWrite,
    ) -> Result<crate::tx_deadline::PushOutcome, crate::send_wire_error::SendWireError> {
        let at_once = crate::session_init_params::TxQueueConf {
            wait_before_drop_us: 0,
            max_wait_before_drop_fragments_us: 0,
            wait_before_close_us: 0,
            no_progress_us: None,
            held_drop: crate::session_init_params::HeldDrop::DropAtOnce,
            ..self.limits.tx_queue
        };
        self.send_within(message, body, &at_once, true, false)
    }

    /// Promise the group's link the room of `frames` frames of `message` now, on the conduit and
    /// channel it rides, without waiting and without marking the link congested: what a sender that
    /// must reach every destination or none takes before it sends on any. `None` is a link that
    /// cannot take them all now, and nothing is held; a group whose link's writer is gone is the
    /// error, as its send is. The message is then sent under the promise
    /// ([`Self::send_reserved`]) while the permit lives.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn try_reserve(
        &self,
        message: Outbound,
        frames: usize,
    ) -> Result<Option<crate::link::RoomPermit>, crate::send_wire_error::SendWireError> {
        if !self.link.transport_available.is_open() {
            return Err(crate::send_wire_error::SendWireError::TransportUnavailable);
        }
        // A link retired under the group promises nothing it could not keep: its send answers
        // that its writer went.
        let Some(driver) = self.link.hold() else {
            return Ok(Some(crate::link::RoomPermit::trivial()));
        };
        Ok(crate::link::BoxedLinkDriver::try_reserve_rooms_for(
            &*driver,
            crate::reliability::Reliability::from_reliable_bool(message.conduit.reliable),
            self.conduit_of(message.conduit.priority),
            frames,
        ))
    }

    /// [`Self::send`] of a message whose sender holds the room of every frame it leaves in
    /// ([`Self::try_reserve`]): no frame of it asks the link for room, so none counts the sender's
    /// own promise against the link, and it waits for its conduit's lock where a droppable send
    /// would give up, since a promise that a held conduit could drop would break what it was taken
    /// for.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn send_reserved(
        &self,
        message: Outbound,
        body: &dyn crate::tx_buf::WireWrite,
    ) -> Result<crate::tx_deadline::PushOutcome, crate::send_wire_error::SendWireError> {
        self.send_within(message, body, &self.limits.tx_queue, false, true)
    }

    /// Write into `on` the next number of every conduit and channel: what a JOIN the group sends
    /// next advertises. Each conduit is read under its lock, after the frame a batch window holds
    /// open there is handed to the link, and the link is then told that what it holds leaves before
    /// the Control message handed to it next, which the JOIN is. So no frame the JOIN can pass
    /// carries a number below what it advertises, and a frame numbered after the read carries that
    /// number or one past it, wherever it leaves.
    pub fn advertise(&self, on: &mut crate::sn::MulticastTxConduits) {
        for wire in 0..Priority::NUM {
            let priority = Priority::from_wire(wire as u8);
            self.tx
                .conduits
                .with_conduit(priority, |_batch: &mut BatchTx| {
                    #[cfg(feature = "transport-batching")]
                    self.route().flush_conduit(priority, _batch);
                    for reliable in [true, false] {
                        on.set_next(priority, reliable, self.next_sn(priority, reliable));
                    }
                });
        }
        if let Some(driver) = self.link.hold() {
            crate::link::BoxedLinkDriver::tx_fence(&*driver);
        }
    }

    /// The conduit a message of `priority` rides in this group ([`GroupTxLimits::conduit_of`]):
    /// what a message's drop is counted against.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    pub fn conduit_of(&self, priority: Priority) -> Priority {
        self.limits.conduit_of(priority)
    }

    /// The one body of the group's sends: `message` written within the waits of `conf`, its
    /// conduit's lock tried (`try_lock`) or waited for, and its room asked for or, where its
    /// sender holds it (`reserved`), not.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    fn send_within(
        &self,
        message: Outbound,
        body: &dyn crate::tx_buf::WireWrite,
        conf: &crate::session_init_params::TxQueueConf,
        try_lock: bool,
        reserved: bool,
    ) -> Result<crate::tx_deadline::PushOutcome, crate::send_wire_error::SendWireError> {
        use crate::tx_deadline::{PushDeadline, PushOutcome};
        if !self.link.transport_available.is_open() {
            return Err(crate::send_wire_error::SendWireError::TransportUnavailable);
        }
        let priority = self.conduit_of(message.conduit.priority);
        // A frame of the default priority carries no QoS extension, as a unicast frame does not.
        #[cfg(feature = "transport-qos")]
        let ext_qos = (priority != Priority::DEFAULT).then_some(priority);
        #[cfg(not(feature = "transport-qos"))]
        let ext_qos = None;
        // A control message is a barrier, as the unicast dispatch makes it on its link: what the
        // link holds leaves before it, so a retraction never overtakes data sent before it that
        // still names what it retracts.
        if priority == Priority::Control {
            if let Some(driver) = self.link.hold() {
                crate::link::BoxedLinkDriver::tx_fence(&*driver);
            }
        }
        let deadline = if reserved {
            PushDeadline::covered(message.droppable(), conf)
        } else {
            PushDeadline::new(message.droppable(), conf)
        };
        let route = self.route();
        let take = if try_lock {
            ConduitTake::Try(conf.held_drop)
        } else {
            ConduitTake::Wait
        };
        let pushed = match route.push(
            take,
            PushOn {
                priority,
                held: false,
                reserved,
            },
            FrameEmit {
                ext_qos,
                sn: 0,
                reliable: message.conduit.reliable,
                mtu: self.limits.frame_budget,
                sn_mask: self.limits.sn_mask,
                max_reassembly_bytes: self.limits.max_reassembly_bytes,
                deadline,
                #[cfg(not(feature = "tx-lend-only"))]
                worst_case_payload: message.size,
            },
            body,
        ) {
            Pushed::Written(pushed) => pushed,
            Pushed::NotTaken => return Ok(PushOutcome::Held),
        };
        // An express message takes what its conduit and the more urgent ones hold open with it.
        #[cfg(feature = "transport-batching")]
        if message.express() {
            let band = TxConduits::<R>::conduit_index(priority);
            route.drain_conduits(&|idx| idx <= band, true);
        }
        match pushed {
            Ok(UnicastPush::Pushed) => Ok(PushOutcome::Pushed),
            Ok(UnicastPush::Congested) => Ok(PushOutcome::Congested),
            // A chain is refused so only to a probe, which a group's sender is not.
            #[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
            Ok(UnicastPush::Chain) => Ok(PushOutcome::Congested),
            Err(crate::send_wire_error::SendWireError::Codec(error)) => {
                Ok(PushOutcome::Refused(error))
            }
            Err(error) => Err(error),
        }
    }

    /// Whether a sender holds one of the group's conduits now: staging its message, writing its
    /// frame or waiting for room for it. A message the group's own dispatch answered meanwhile on
    /// the same task would take a conduit a second time, which no lock of a cooperative runtime
    /// allows, so a task that steps the group beside its senders reads no input while this answers
    /// `true` and leaves the input in the socket for its next step.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    pub fn sending(&self) -> bool {
        self.tx.conduits.sending.iter().any(|flag| {
            crate::runtime_cell::FlagCell::load(flag, core::sync::atomic::Ordering::Relaxed)
        })
    }

    /// Open the batch window (zenoh-pico `zp_batch_start` on a multicast transport): a message
    /// joins its conduit's open frame until the frame fills, an express message takes it, or the
    /// window is flushed or stopped.
    #[cfg(feature = "transport-batching")]
    pub fn batch_start(&self) {
        self.tx.conduits.set_active(true);
    }

    /// Hand every conduit's open frame to the link, the most urgent first, and keep the window
    /// open (zenoh-pico `zp_batch_flush`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_flush(&self) {
        self.route().drain_conduits(&|_| true, true);
    }

    /// Close the batch window and hand every conduit's open frame to the link (zenoh-pico
    /// `zp_batch_stop`), closed first, so a send racing the stop leaves alone.
    #[cfg(feature = "transport-batching")]
    pub fn batch_stop(&self) {
        self.tx.conduits.close_and_drain(WINDOW_CALLER, || {
            self.route().drain_conduits(&|_| true, true);
        });
    }
}

impl<R: SessionRuntime> core::fmt::Debug for TransportTx<R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TransportTx")
            .field("conduits", &self.conduits)
            .finish_non_exhaustive()
    }
}

/// R311jp — TX batching accumulator state (zenoh-pico
/// `_z_transport_common_t::{_batch_state,_batch_count}` plus the shared TX
/// `_wbuf`, `Z_FEATURE_BATCHING` parity). `active == false` (the default)
/// preserves the pre-A3 per-message flush behavior. While active, `buf`
/// holds the OPEN outbound `T_MID_FRAME` — transport header byte +
/// `VLE(sn)` + N appended network-message bodies; an empty `buf` means no
/// frame is open yet. `count` mirrors pico's batch counter for
/// observability and tests; the flush trigger is the byte budget
/// (`params.batch_size`), never the count.
///
/// R311kf — the struct (and the lock around it) is UNGATED: the lock
/// doubles as the TX-ORDER serialization lock (pico holds its TX mutex
/// across SN mint + wire write for every sender, common/tx.c:273-305),
/// which every build needs — with `transport-batching` off only the lock
/// role remains (as of R311y835 that is ALL that remains — the staging
/// buffer used to ride the OFF build too, at three words).
///
/// R311y835 — the single open frame became one stage per `Priority` conduit,
/// and the drain walks them in ASCENDING priority. See
/// `TxConduits::conduit` for why that is the whole of temporal priority.
///
/// R2920 — ONE conduit's TX state, and its lock is that conduit's TX-ORDER
/// lock. It used to be the whole session's: one `tx_mutex` guarded every
/// priority's stage and serialized every sender, so a sender held on one
/// conduit held every other conduit with it. zenoh locks per priority
/// (`io/zenoh-transport/src/common/pipeline.rs`
/// @ `// Each priority queue has its own Mutex`), and nothing needs more: a
/// conduit's SN ring, its open frame and its fragment chains are its own,
/// and no invariant spans two conduits. That independence is what lets a
/// congested low-priority conduit wait for its link without stalling a
/// higher-priority one.
#[derive(Debug, Default)]
pub struct BatchTx {
    /// This conduit's open frame. Without `transport-batching` nothing stages
    /// and the field is gone, leaving `BatchTx` its TX-ORDER lock role alone.
    #[cfg(feature = "transport-batching")]
    pub(crate) stage: BatchStage,
    /// Where this conduit's batch frames were staged, counted. Cumulative: a
    /// reopen resets the stage and keeps these, as it keeps the action trace.
    #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
    pub(crate) lend: BatchLendCounts,
    /// Where this conduit's fragments were written, counted. Cumulative, as
    /// `lend` is.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "transport-tx-lend",
        any(
            feature = "session-unicast",
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    pub(crate) frag_lend: FragmentLendCounts,
    /// Where this conduit's frames sent whole, outside a batch window, were
    /// written, counted. Cumulative, as `lend` is.
    #[cfg(all(
        feature = "transport-tx-lend",
        any(
            feature = "session-unicast",
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    pub(crate) frame_lend: FrameLendCounts,
}

impl BatchTx {
    /// The stage back to its initial state, the counts kept. The reopen
    /// path's, and gated as it is.
    #[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
    fn reset(&mut self) {
        #[cfg(feature = "transport-batching")]
        {
            self.stage = BatchStage::default();
        }
    }
}

/// ARCHITECTURE section 9.1 -- where a session's batch frames were staged, by
/// count of frames opened (the answer of
/// `SessionLinkActions::batch_lend_counts`).
///
/// With `transport-tx-lend` a batch frame is opened in a slot its conduit's link
/// lends, held across the calls of the window and sent as that slot, so a flush
/// copies nothing. When the link lends no slot that can hold a whole batch, the
/// frame is staged on the heap exactly as without the feature, and the reason is
/// counted here, so a link that never lends, a pool that has run dry and a slot
/// too small for the negotiated batch are each visible and none is silent.
#[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatchLendCounts {
    /// Batch frames opened in a lent slot and sent as that slot.
    pub slot_frames: u32,
    /// Batch frames staged on the heap because the link lent no slot: it lends
    /// none (every driver that has not opted in), or every slot is out.
    pub heap_no_slot: u32,
    /// Batch frames staged on the heap because the slot lent could not hold the
    /// negotiated batch budget, so a frame built in it would close earlier than
    /// the heap frame and put different bytes on the wire.
    pub heap_short_slot: u32,
    /// Open frames copied out of their slot onto the heap because the conduit
    /// stopped routing to the link that lent it (an aggregated session moved the
    /// conduit to another link, or the lender left the link set).
    pub moved_to_heap: u32,
    /// Open frames lost because the slot holding them could no longer be found
    /// on the link that lent it (the link went while the frame was open), or,
    /// on a lend-only session, could not follow its conduit to another link.
    pub lost: u32,
}

/// Fixed-memory step S4 -- the sends a LEND-ONLY session (`tx-lend-only`)
/// refused, by [`LinkDropCause`](crate::link::LinkDropCause) (the answer of
/// `SessionLinkActions::tx_refusals`).
///
/// The profile has no heap frame to fall back on, so a send for which the link
/// lends no usable slot does not happen, and the session says so here instead
/// of being silent: the count is the signal a dry pool has no other way to give.
/// Each is one message (a handshake message, a close, a data frame, a fragment)
/// that never reached the wire.
#[cfg(feature = "tx-lend-only")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TxRefusalCounts {
    /// The link lent no slot for the frame: both of the driver's slots were out,
    /// its pool was dry, or the slot it lent was shorter than the frame
    /// ([`LinkDropCause::NoTxSlot`](crate::link::LinkDropCause::NoTxSlot)).
    pub no_slot: u32,
    /// The frame is past the link's budget and, there being no heap to cut it up
    /// in (or fragmentation being off), cannot leave
    /// ([`LinkDropCause::Oversize`](crate::link::LinkDropCause::Oversize)).
    pub oversize: u32,
}

/// ARCHITECTURE section 9.1 -- where a session's FRAGMENTS were written, by
/// count of fragments sent (the answer of
/// `SessionLinkActions::fragment_lend_counts`).
///
/// With `transport-tx-lend` a message past the batch budget is cut into a
/// chain whose fragments are each encoded straight into a slot the conduit's
/// link lends, one fragment per slot: the message is never written out whole.
/// A fragment for which the link lends no usable slot is written on the heap
/// and sent through the byte door, the same bytes, and the reason is counted
/// here, so a dry pool is visible and never silent.
#[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FragmentLendCounts {
    /// Fragments (the stop fragment included) written into a lent slot and
    /// sent as that slot.
    pub slot_fragments: u32,
    /// Fragments written on the heap because the link lent no slot: it lends
    /// none, or every slot is out.
    pub heap_no_slot: u32,
    /// Fragments written on the heap because the slot lent could not hold the
    /// fragment.
    pub heap_short_slot: u32,
}

#[cfg(all(
    feature = "transport-fragmentation",
    feature = "transport-tx-lend",
    feature = "session-unicast"
))]
impl FragmentLendCounts {
    fn add(&mut self, other: &Self) {
        self.slot_fragments = self.slot_fragments.wrapping_add(other.slot_fragments);
        self.heap_no_slot = self.heap_no_slot.wrapping_add(other.heap_no_slot);
        self.heap_short_slot = self.heap_short_slot.wrapping_add(other.heap_short_slot);
    }
}

/// ARCHITECTURE section 9.1 -- where a session's frames sent whole were written,
/// by count of frames (the answer of `SessionLinkActions::frame_lend_counts`).
///
/// A message that no batch window takes (the window is closed, or batching is
/// off) leaves as a frame of its own, and with `transport-tx-lend` that frame is
/// encoded straight into a slot the conduit's link lends. When the link lends no
/// slot that holds it, the frame is built on the heap as without the feature,
/// and that is counted here beside the frames that left as a slot, so a send
/// path that never lends is visible as the batch and fragment paths are.
#[cfg(feature = "transport-tx-lend")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameLendCounts {
    /// Frames encoded into a lent slot and sent as that slot.
    pub slot_frames: u32,
    /// Frames built on the heap: the link lent no slot, every slot was out, the
    /// slot was short, or (without fragmentation) the frame is past the budget.
    /// Always zero under `tx-lend-only`, which refuses such a send instead.
    pub heap_frames: u32,
}

#[cfg(all(feature = "transport-tx-lend", feature = "session-unicast"))]
impl FrameLendCounts {
    fn add(&mut self, other: &Self) {
        self.slot_frames = self.slot_frames.wrapping_add(other.slot_frames);
        self.heap_frames = self.heap_frames.wrapping_add(other.heap_frames);
    }
}

/// What one lend came to (`SessionLinkActions::send_lent_on`): the message left
/// as the slot, the link lent no slot, or the writer refused the slot it was lent
/// for a reason of its own.
#[cfg(any(
    all(
        feature = "transport-tx-lend",
        feature = "transport-lowlatency",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ),
    all(
        feature = "tx-lend-only",
        feature = "session-unicast",
        any(
            all(
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            feature = "codec-close",
        )
    ),
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lend<E> {
    /// Sent as the slot.
    Sent,
    /// No slot was lent.
    NoSlot,
    /// A slot was lent and given back unsent, for this reason.
    Refused(E),
}

/// What writes one message into the slot a lend is given (`TxRoute::send_lent_on`),
/// handed over as a trait object so the lend is one body whatever the message. A trait of its
/// own and not `dyn Fn`: a closure's `dyn Fn` table also holds its `FnOnce` shim, which
/// carries a second copy of the writer's body.
#[cfg(any(
    all(
        feature = "transport-tx-lend",
        feature = "transport-lowlatency",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ),
    all(
        feature = "tx-lend-only",
        feature = "session-unicast",
        any(
            all(
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            feature = "codec-close",
        )
    ),
))]
pub(crate) trait LentWrite {
    /// Write the message into `buf`, or refuse it.
    fn write_lent(
        &self,
        buf: &mut crate::tx_buf::EncodeBuf<'_>,
    ) -> Result<(), sce_forge_runtime::codec::CodecError>;
}

#[cfg(any(
    all(
        feature = "transport-tx-lend",
        feature = "transport-lowlatency",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ),
    all(
        feature = "tx-lend-only",
        feature = "session-unicast",
        any(
            all(
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            feature = "codec-close",
        )
    ),
))]
impl<F> LentWrite for F
where
    F: Fn(&mut crate::tx_buf::EncodeBuf<'_>) -> Result<(), sce_forge_runtime::codec::CodecError>,
{
    fn write_lent(
        &self,
        buf: &mut crate::tx_buf::EncodeBuf<'_>,
    ) -> Result<(), sce_forge_runtime::codec::CodecError> {
        self(buf)
    }
}

/// `write` as a [`LentWrite`]: a closure handed to a lend is written here, where its argument's
/// type comes from the bound, and not where a `dyn LentWrite` is expected, which names none.
#[cfg(any(
    all(
        feature = "transport-tx-lend",
        feature = "transport-lowlatency",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ),
    all(
        feature = "tx-lend-only",
        feature = "session-unicast",
        any(
            all(
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            feature = "codec-close",
        )
    ),
))]
pub(crate) fn lent_write<F>(write: F) -> F
where
    F: Fn(&mut crate::tx_buf::EncodeBuf<'_>) -> Result<(), sce_forge_runtime::codec::CodecError>,
{
    write
}

/// What putting one frame into a slot its link lends came to
/// (`TxRoute::write_n_msg`).
#[cfg(all(
    feature = "transport-tx-lend",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameLend {
    /// The frame left as the slot.
    Sent,
    /// The frame is past the batch budget: nothing was sent and the slot is
    /// back. With fragmentation the message leaves as a chain of lent
    /// fragments; without it, as one frame from the heap.
    PastMtu,
    /// Nothing was sent: no slot, or a slot too short to say; encode on the
    /// heap as before.
    Heap,
    /// Nothing was sent: the message's own encoder refused it, which no other
    /// buffer would answer otherwise.
    Refused(sce_forge_runtime::codec::CodecError),
}

/// The link a slot lent with a room was lent by, kept as the routing gave it: a session's own link
/// by its borrow, a link of an aggregated session's set by its share.
#[cfg(all(
    feature = "transport-tx-lend",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
enum LentOn<'a, R: SessionRuntime> {
    Own(&'a LinkTx<R>),
    #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
    Set(R::Shared<crate::session_actions::LinkState<R>>),
}

#[cfg(all(
    feature = "transport-tx-lend",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
impl<R: SessionRuntime> LentOn<'_, R> {
    fn tx(&self) -> &LinkTx<R> {
        match self {
            LentOn::Own(link) => link,
            #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
            LentOn::Set(link) => &link.tx,
        }
    }
}

/// The room a send asked for, held until its frame is written (`TxRoute::room_lent_within`): the
/// slot its link lent with the answer, which the frame's lease takes on that link, and which goes
/// back unsent with this value when the frame did not take it. A build that lends no slot holds
/// nothing in it.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
pub(crate) struct RoomLent<'a, R: SessionRuntime> {
    #[cfg(feature = "transport-tx-lend")]
    on: Option<LentOn<'a, R>>,
    #[cfg(feature = "transport-tx-lend")]
    grant: Option<crate::link::TxSlotGrant>,
    #[cfg(not(feature = "transport-tx-lend"))]
    _route: core::marker::PhantomData<&'a LinkTx<R>>,
}

#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
impl<R: SessionRuntime> RoomLent<'_, R> {
    /// No room held: a send that asked for none.
    pub(crate) fn none() -> Self {
        Self {
            #[cfg(feature = "transport-tx-lend")]
            on: None,
            #[cfg(feature = "transport-tx-lend")]
            grant: None,
            #[cfg(not(feature = "transport-tx-lend"))]
            _route: core::marker::PhantomData,
        }
    }

    /// The slot held for a frame written on `link`, when `link` lent it with the room. A slot
    /// another link lent (the routing moved between the ask and the write) goes back first, so
    /// the frame's own acquire finds the pool as the room left it.
    #[cfg(feature = "transport-tx-lend")]
    fn take_on(&mut self, link: &LinkTx<R>) -> Option<crate::link::TxSlotGrant> {
        if self.lent_by(link) {
            return self.grant.take();
        }
        self.give_back();
        None
    }

    #[cfg(feature = "transport-tx-lend")]
    fn lent_by(&self, link: &LinkTx<R>) -> bool {
        self.on
            .as_ref()
            .is_some_and(|on| core::ptr::eq(on.tx(), link))
    }

    /// Hold the slot of a lease its frame did not leave in, written on `link`, as the room of
    /// the frame that follows on that link: a message past the budget is cut into a chain whose
    /// first fragment is written in this slot again from its front, rather than left to find it
    /// taken by another link of the pool. A lease of another link, or one past a slot already
    /// held, goes back.
    #[cfg(all(feature = "transport-tx-lend", feature = "transport-fragmentation"))]
    fn keep(&mut self, link: &LinkTx<R>, lease: crate::tx_lease::TxLease<'_, R::Driver>) {
        if self.grant.is_none() && self.lent_by(link) {
            self.grant = Some(lease.into_grant());
        }
    }

    /// Give the held slot back unsent, on the link that lent it. A link retired since gave back
    /// what it lent as it went.
    #[cfg(any(feature = "transport-tx-lend", feature = "transport-fragmentation"))]
    pub(crate) fn give_back(&mut self) {
        #[cfg(feature = "transport-tx-lend")]
        if let (Some(on), Some(grant)) = (self.on.as_ref(), self.grant.take()) {
            if let Some(driver) = on.tx().hold() {
                crate::link::BoxedLinkDriver::tx_slot_abort(&*driver, grant.slot);
            }
        }
    }
}

#[cfg(all(
    feature = "transport-tx-lend",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
impl<R: SessionRuntime> Drop for RoomLent<'_, R> {
    fn drop(&mut self) {
        self.give_back();
    }
}

/// The conduit every fragment of one chain rides: the reliability of the frame it was cut from
/// and the `ext_qos` that frame carried, which names its priority.
#[cfg(all(
    feature = "transport-fragmentation",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
#[derive(Clone, Copy)]
struct ChainConduit {
    reliable: bool,
    ext_qos: Option<crate::qos::Priority>,
}

#[cfg(all(
    feature = "transport-batching",
    feature = "transport-tx-lend",
    feature = "session-unicast"
))]
impl BatchLendCounts {
    fn add(&mut self, other: &Self) {
        self.slot_frames = self.slot_frames.wrapping_add(other.slot_frames);
        self.heap_no_slot = self.heap_no_slot.wrapping_add(other.heap_no_slot);
        self.heap_short_slot = self.heap_short_slot.wrapping_add(other.heap_short_slot);
        self.moved_to_heap = self.moved_to_heap.wrapping_add(other.moved_to_heap);
        self.lost = self.lost.wrapping_add(other.lost);
    }
}

/// The caller's window, `zp_batch_start` .. `zp_batch_stop` (`_Z_BATCHING_ACTIVE` /
/// `_Z_BATCHING_IDLE`): a bit of [`TxConduits`]'s word of windows.
#[cfg(feature = "transport-batching")]
pub(crate) const WINDOW_CALLER: u64 = 1;
/// The link's writer pulls what the conduits stage ([`BoxedLinkDriver::set_idle_flush`](crate::link::BoxedLinkDriver::set_idle_flush)), so its
/// window is open for as long as the session lives and no caller opens or closes it. A bit of its
/// own: `zp_batch_stop` closes the window the caller opened and must not close this one.
#[cfg(all(
    feature = "transport-batching",
    any(
        feature = "session-unicast",
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
const WINDOW_LINK: u64 = 1 << 1;
/// The face's read holds the replies it sends in their conduits' open frames
/// (`SessionLinkActions::hold_replies`). Joined by replies alone: every other message is sent
/// at once, after what the replies left open, so a hold opens no window for them.
#[cfg(all(
    feature = "transport-batching",
    any(
        feature = "session-unicast",
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
pub(crate) const WINDOW_REPLIES: u64 = 1 << 2;
/// Whether a face's read holds its replies at all (`query-replies-with-final`): read as a constant,
/// so a build without it raises no hold and its replies' conduits are never held.
#[cfg(all(feature = "transport-batching", feature = "session-unicast"))]
pub(crate) const REPLIES_HOLD: bool = cfg!(feature = "query-replies-with-final");
/// One drain under way of a window just closed, counted above the window bits: while one is, a
/// frame the window left open may still stand in a conduit the drain has not reached.
#[cfg(feature = "transport-batching")]
const WINDOW_DRAINING: u64 = 1 << 3;

/// Whether a message joins its conduit's open frame under `windows` (one read of the word):
/// inside the caller's or the link's window, or, for a `reply`, inside the hold of the replies.
/// Gated as the emit chokepoint that reads it.
#[cfg(all(
    feature = "transport-batching",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
fn window_joins(windows: u64, reply: bool) -> bool {
    windows & (WINDOW_CALLER | WINDOW_LINK) != 0 || (reply && windows & WINDOW_REPLIES != 0)
}

/// Whether a conduit may hold a frame open under `windows` that a message joining none sends
/// before itself: a window is open, or the drain of one just closed is under way. With none, no
/// conduit holds a frame open, so such a message reads no conduit's frame for it.
#[cfg(all(
    feature = "transport-batching",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
fn window_may_hold_open(windows: u64) -> bool {
    windows != 0
}

/// Open (`open`) or close the window `bit` of `word`, leaving the others as they are: whether
/// this call changed it, so of two that open it at once one is told it did. Out of line, as
/// [`begin_drain`] is.
#[cfg(feature = "transport-batching")]
#[inline(never)]
fn set_window<W: crate::runtime_cell::WordCell>(word: &W, bit: u64, open: bool) -> bool {
    let mut seen = word.load(core::sync::atomic::Ordering::SeqCst);
    loop {
        if (seen & bit != 0) == open {
            return false;
        }
        let next = if open { seen | bit } else { seen & !bit };
        match word.compare_exchange(
            seen,
            next,
            core::sync::atomic::Ordering::SeqCst,
            core::sync::atomic::Ordering::SeqCst,
        ) {
            Ok(_) => return true,
            Err(now) => seen = now,
        }
    }
}

/// Close the window `bit` of `word` and count a drain under way, in one write, so a message
/// that reads the window closed reads the drain too, and sends a frame the drain has not reached
/// before itself. The drain's end is [`end_drain`]. Out of line: every closer of a window calls
/// it, and a copy of its loop in each cost more than the call.
#[cfg(feature = "transport-batching")]
#[inline(never)]
fn begin_drain<W: crate::runtime_cell::WordCell>(word: &W, bit: u64) {
    let mut seen = word.load(core::sync::atomic::Ordering::SeqCst);
    loop {
        let next = (seen & !bit).wrapping_add(WINDOW_DRAINING);
        match word.compare_exchange(
            seen,
            next,
            core::sync::atomic::Ordering::SeqCst,
            core::sync::atomic::Ordering::SeqCst,
        ) {
            Ok(_) => return,
            Err(now) => seen = now,
        }
    }
}

/// End a drain [`begin_drain`] counted.
#[cfg(feature = "transport-batching")]
fn end_drain<W: crate::runtime_cell::WordCell>(word: &W) {
    word.fetch_sub(WINDOW_DRAINING, core::sync::atomic::Ordering::SeqCst);
}

/// Close the window `bit` of `word` and run `drain`, which sends what it left open, counted as
/// a drain under way from the close to the drain's end.
#[cfg(feature = "transport-batching")]
fn close_and_drain<W: crate::runtime_cell::WordCell>(word: &W, bit: u64, drain: impl FnOnce()) {
    begin_drain(word, bit);
    drain();
    end_drain(word);
}

/// R2920 — the session's TX conduits: one [`BatchTx`] behind its own lock
/// per priority (one in all, without `transport-qos`), and the batching
/// windows they share.
pub struct TxConduits<R: SessionRuntime> {
    /// The face's send windows, a bit each in one word, so a message's send reads every one of
    /// them with one load: the caller's ([`WINDOW_CALLER`]), the link's writer's
    /// (`WINDOW_LINK`) and the hold of the replies (`WINDOW_REPLIES`), with the drains under
    /// way of a window just closed counted above them ([`WINDOW_DRAINING`]). The runtime's word
    /// rather than a field of a conduit, because a window spans every conduit and no conduit's
    /// lock may stand for the others.
    #[cfg(feature = "transport-batching")]
    window: R::Word,
    /// A control message was left in the Control conduit's open frame, for the control messages
    /// after it to join, and a message staged on another conduit is to follow that frame out.
    /// Raised by the sender of the control message once it has staged it, lowered under the
    /// Control conduit's lock when that frame is taken: raised with nothing open costs the next
    /// sender one flush of an empty conduit, while lowered with a frame open would let data pass
    /// a declaration staged before it, which is the order this is kept for.
    #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
    control_open: R::Flag,
    /// Each behind a lock of its own (`SessionRuntime::OwnLock`), whatever holds the rest of the
    /// session: a send, the link's writer and the read's own sends each reach a conduit on a path
    /// of their own, and a dropping send reads a failed try of it.
    conduits: [R::OwnLock<BatchTx>; TX_CONDUITS],
    /// Per conduit, whether a SENDER holds it: one staging its message, writing its frame or
    /// waiting for room for it ([`SenderInside`]). A conduit is also held by what is not a
    /// sender (the writer's flush of what is staged, a drain), and that holder lets go once it
    /// has written. zenoh-pico's dropping send gives up only on a transmit lock another send
    /// holds (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`), so a
    /// profile that drops at once (`HeldDrop::DropAtOnce`) reads this to tell the two apart.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    sending: [R::Flag; TX_CONDUITS],
}

/// A sender inside its conduit, marked for as long as this lives: set when the sender has taken
/// the conduit's lock, cleared when it lets go, also when its staging unwinds.
///
/// Both stores and the one load are `Relaxed`. The flag carries no data: its one reader, a
/// droppable send whose try of the conduit's lock just failed, reads nothing else through it, and
/// what it does next (drop the message, or try the lock again) reads the conduit only under the
/// lock, whose own acquire and release order that. The flag's place in the holding is kept by the
/// lock too: the mark is made after the lock is taken and the clear before it is let go, so the
/// lock's acquire keeps the mark after the previous holder's clear, and its release keeps the
/// clear before the next holder's mark. A reader that sees the flag late spins once more, or drops
/// the message as zenoh-pico's try-lock does when it loses to a sender that is just leaving, and
/// a stronger ordering would change neither: no ordering makes a store visible sooner. The flag
/// is the runtime's (`R::Flag`): a cell where the senders are one task, which orders nothing.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
struct SenderInside<'a, F: crate::runtime_cell::FlagCell>(&'a F);

#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
impl<'a, F: crate::runtime_cell::FlagCell> SenderInside<'a, F> {
    fn mark(flag: &'a F) -> Self {
        flag.store(true, core::sync::atomic::Ordering::Relaxed);
        Self(flag)
    }
}

#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
impl<F: crate::runtime_cell::FlagCell> Drop for SenderInside<'_, F> {
    fn drop(&mut self) {
        self.0.store(false, core::sync::atomic::Ordering::Relaxed);
    }
}

/// The number of TX conduits, sized by the build's priority space.
/// `transport-qos` is `alloc`-required by construction (a host/AP knob, never
/// an MCU no-alloc one); the OFF build keeps the single conduit it always had.
/// Named where a link reads it too ([`crate::link::SESSION_TX_SLOTS`]).
pub(crate) const TX_CONDUITS: usize = crate::link::SESSION_TX_CONDUITS;

// The Control barrier of the send and its `control_open` mark are compiled with `transport-qos`
// alone: on one conduit a control message and the data staged around it share one frame order,
// so there is no other conduit to drain ahead of it and no frame of its own to follow out.
#[cfg(not(feature = "transport-qos"))]
const _: () = assert!(TX_CONDUITS == 1);

/// The entry of `rows`, one per conduit, that `priority` rides: its own under `transport-qos`,
/// where the wire priority is the conduit, and the single one otherwise.
fn conduit_row<T>(rows: &[T; TX_CONDUITS], priority: Priority) -> &T {
    #[cfg(feature = "transport-qos")]
    {
        priority.of(rows)
    }
    #[cfg(not(feature = "transport-qos"))]
    {
        let _ = priority;
        let [only] = rows;
        only
    }
}

impl<R: SessionRuntime> TxConduits<R> {
    fn new() -> Self {
        Self {
            #[cfg(feature = "transport-batching")]
            window: <R::Word as crate::runtime_cell::WordCell>::new(0),
            #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
            control_open: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            // A blocking sender keeps its conduit while it waits for room (a chain's fragments
            // keep their sequence numbers), and a probe takes it without waiting
            // (`DispatchStage::Probe`): the lock is one held across a wait for an event, which
            // the conduit's own lock is (`SessionRuntime::OwnLock`).
            conduits: core::array::from_fn(|_| R::own_lock(BatchTx::default())),
            #[cfg(any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-response",
                feature = "codec-response-final",
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "declare-interest",
                feature = "liveliness-token",
            ))]
            sending: core::array::from_fn(|_| {
                <R::Flag as crate::runtime_cell::FlagCell>::new(false)
            }),
        }
    }

    /// Whether a sender holds the conduit `priority` rides: the conduit's `sending` flag.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    pub(crate) fn sender_flag(&self, priority: Priority) -> &R::Flag {
        conduit_row(&self.sending, priority)
    }

    /// Run `f` on the conduit `priority` rides, under its lock, waiting for a holder: one of the
    /// two takes of a conduit, so whatever a conduit's lock becomes (a lock, or the send place of
    /// the face that holds the session, `docs/design/u1-one-session-core.md` TL4) is chosen here
    /// alone. See [`Self::conduit_of`] for which conduit that is.
    #[inline(always)]
    pub(crate) fn with_conduit<U>(
        &self,
        priority: Priority,
        f: impl FnOnce(&mut BatchTx) -> U,
    ) -> U {
        R::with_own_lock(Self::conduit_of(&self.conduits, priority), f)
    }

    /// [`Self::with_conduit`] that waits for no holder: `None`, and `f` not run, where another
    /// holds the conduit now. Its takers are a send of a network message and a batch's drain.
    #[cfg(any(
        feature = "transport-batching",
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    #[inline(always)]
    pub(crate) fn try_with_conduit<U>(
        &self,
        priority: Priority,
        f: impl FnOnce(&mut BatchTx) -> U,
    ) -> Option<U> {
        R::try_with_own_lock(Self::conduit_of(&self.conduits, priority), f)
    }

    /// The conduit `priority` rides. With `transport-qos` this is zenoh's
    /// `TransmissionPipeline::stage_in[priority]`
    /// (`io/zenoh-transport/src/common/pipeline.rs`) — each priority
    /// accumulates INDEPENDENTLY, which is what makes the drain order a real
    /// scheduling decision rather than arrival order. Before R311y835 wz held
    /// one frame and flushed it whenever the priority changed, so a Background
    /// message staged first left the link BEFORE a RealTime message staged
    /// second: the wire carried the ext_qos band while the schedule ignored it.
    ///
    /// Without `transport-qos` there is one conduit and every priority indexes
    /// it. The same holds inside a `transport-qos` build on a session that did
    /// NOT negotiate QoS, because `SessionLinkActions::dispatch_network_message_at`
    /// forces `Priority::DEFAULT` there before reaching this seam.
    ///
    /// Read by every build: a group's JOIN reads each conduit under its lock
    /// (`GroupTx::advertise`) whether or not the build sends a network message.
    #[inline(always)]
    fn conduit_of(
        conduits: &[R::OwnLock<BatchTx>; TX_CONDUITS],
        priority: Priority,
    ) -> &R::OwnLock<BatchTx> {
        conduit_row(conduits, priority)
    }

    /// `priority` -> conduit index. The wire priority byte IS the index under
    /// `transport-qos` (`Priority::wire_byte`, 0..=7 ascending from `Control`),
    /// so index order IS wire-priority order and the ascending walk in
    /// `SessionLinkActions::flush_open_batch` is zenoh's strict-priority
    /// drain (`pipeline.rs` pulls `for prio in 0..NUM_PRIO`). Off the feature
    /// every priority collapses onto the single conduit.
    // Its readers are the batching paths of a build that sends network messages (the dispatch and
    // `write_n_msg`, under the one list of message features both read, and the express flush
    // within it), and `flush_conduit`'s Control mark under `transport-qos` and its close of a lent
    // frame under `transport-tx-lend`.
    #[cfg(all(
        feature = "transport-batching",
        any(
            feature = "transport-qos",
            feature = "transport-tx-lend",
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    pub(crate) const fn conduit_index(priority: Priority) -> usize {
        #[cfg(feature = "transport-qos")]
        {
            priority.wire_byte() as usize
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            let _ = priority;
            0
        }
    }

    /// The `Priority` conduit index `idx` carries — the inverse of
    /// `Self::conduit_index`, used by the drain to route each flushed frame by
    /// its OWN conduit (y217 #3: splitting one conduit across links would trip
    /// the peer's per-conduit RX SN gate).
    #[cfg(feature = "transport-batching")]
    pub(crate) const fn conduit_priority(idx: usize) -> Priority {
        #[cfg(feature = "transport-qos")]
        {
            Priority::from_wire(idx as u8)
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            let _ = idx;
            Priority::DEFAULT
        }
    }

    /// Read by the emit chokepoint's window arm only, so gated as it is.
    #[cfg(all(
        feature = "transport-batching",
        feature = "session-unicast",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    pub(crate) fn is_active(&self) -> bool {
        self.windows() & (WINDOW_CALLER | WINDOW_LINK) != 0
    }

    /// The face's windows as they stand (the `window` field), in one load.
    #[cfg(all(
        feature = "transport-batching",
        any(
            feature = "session-unicast",
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    fn windows(&self) -> u64 {
        crate::runtime_cell::WordCell::load(&self.window, core::sync::atomic::Ordering::SeqCst)
    }

    /// Open (`open`) or close the window `bit`, the others left as they are: whether this call
    /// changed it.
    #[cfg(feature = "transport-batching")]
    pub(crate) fn set_window(&self, bit: u64, open: bool) -> bool {
        set_window(&self.window, bit, open)
    }

    /// Close the window `bit` and run `drain`, which sends what it left open, counted as a drain
    /// under way from the close to the drain's end.
    #[cfg(feature = "transport-batching")]
    pub(crate) fn close_and_drain(&self, bit: u64, drain: impl FnOnce()) {
        close_and_drain(&self.window, bit, drain);
    }

    #[cfg(feature = "transport-batching")]
    pub(crate) fn set_active(&self, active: bool) {
        self.set_window(WINDOW_CALLER, active);
    }

    /// The link pulls the staged frames itself ([`WINDOW_LINK`]). Read where
    /// `Self::is_active` is, by the emit chokepoint, and by the caller's stop
    /// (`SessionLinkActions::batch_stop`), which asks such a link for the flush.
    #[cfg(all(feature = "transport-batching", feature = "session-unicast"))]
    pub(crate) fn is_auto(&self) -> bool {
        self.windows() & WINDOW_LINK != 0
    }

    #[cfg(all(feature = "transport-batching", feature = "session-unicast"))]
    pub(crate) fn set_auto(&self, auto: bool) {
        self.set_window(WINDOW_LINK, auto);
    }

    /// Whether the face's read holds its replies ([`WINDOW_REPLIES`]). Gated as the conduit of a
    /// reply that reads it (`SessionLinkActions::reply_conduit`).
    #[cfg(all(
        feature = "transport-batching",
        feature = "session-unicast",
        any(
            feature = "codec-response-final",
            all(
                feature = "codec-response",
                any(feature = "storage-profile", feature = "alloc")
            )
        )
    ))]
    pub(crate) fn replies_held(&self) -> bool {
        self.windows() & WINDOW_REPLIES != 0
    }

    /// The caller's window alone (`zp_batch_start` .. `zp_batch_stop`), without the link's.
    /// While it is open the conduits hold what they stage until it is drained the ways pico
    /// drains it: an overflow, an express message, a transport message such as a keepalive,
    /// or the caller's flush or stop (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_send_n_msg_inner(`). The writer's flush at idle is
    /// not one of them, so the writer reads this to know when to stay its hand.
    #[cfg(all(feature = "transport-batching", feature = "session-unicast"))]
    pub(crate) fn caller_window_open(&self) -> bool {
        self.windows() & WINDOW_CALLER != 0
    }

    /// Raise the `control_open` mark: read and raised where `Self::is_auto` is read, by the
    /// emit chokepoint only, and lowered by the drain of the Control conduit.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-qos",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    pub(crate) fn leave_control_open(&self) {
        crate::runtime_cell::FlagCell::store(
            &self.control_open,
            true,
            core::sync::atomic::Ordering::SeqCst,
        );
    }

    /// Whether a control message may still be in the Control conduit's open frame (the
    /// `control_open` mark).
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-qos",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "declare-interest",
            feature = "liveliness-token",
        )
    ))]
    pub(crate) fn control_left_open(&self) -> bool {
        crate::runtime_cell::FlagCell::load(
            &self.control_open,
            core::sync::atomic::Ordering::SeqCst,
        )
    }

    /// Lower the `control_open` mark: called with the Control conduit's lock held, as its open
    /// frame is taken.
    #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
    fn control_taken(&self) {
        crate::runtime_cell::FlagCell::store(
            &self.control_open,
            false,
            core::sync::atomic::Ordering::SeqCst,
        );
    }

    /// Every conduit back to its initial state, the window closed. The
    /// reopen path's (`reset_for_reopen`), and gated as that arm is.
    #[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
    fn reset(&self) {
        #[cfg(feature = "transport-batching")]
        self.set_active(false);
        for conduit in &self.conduits {
            R::with_own_lock(conduit, BatchTx::reset);
        }
        #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
        self.control_taken();
    }

    /// Where the conduits' batch frames were staged, summed over them: in a lent slot, or on the
    /// heap and why.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-tx-lend",
        feature = "session-unicast"
    ))]
    pub(crate) fn batch_lend_counts(&self) -> BatchLendCounts {
        let mut sum = BatchLendCounts::default();
        for conduit in &self.conduits {
            R::with_own_lock(conduit, |batch| sum.add(&batch.lend));
        }
        sum
    }

    /// Where the conduits' fragments were written, summed over them: in a lent slot, or on the
    /// heap and why.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "transport-tx-lend",
        feature = "session-unicast"
    ))]
    pub(crate) fn fragment_lend_counts(&self) -> FragmentLendCounts {
        let mut sum = FragmentLendCounts::default();
        for conduit in &self.conduits {
            R::with_own_lock(conduit, |batch| sum.add(&batch.frag_lend));
        }
        sum
    }

    /// Where the conduits' frames sent whole, outside a batch window, were written, summed over
    /// them: in a lent slot, or on the heap.
    #[cfg(all(feature = "transport-tx-lend", feature = "session-unicast"))]
    pub(crate) fn frame_lend_counts(&self) -> FrameLendCounts {
        let mut sum = FrameLendCounts::default();
        for conduit in &self.conduits {
            R::with_own_lock(conduit, |batch| sum.add(&batch.frame_lend));
        }
        sum
    }
}

impl<R: SessionRuntime> core::fmt::Debug for TxConduits<R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TxConduits")
            .field("conduits", &self.conduits.len())
            .finish_non_exhaustive()
    }
}

/// R311y835 — ONE priority conduit's staged outbound frame: the transport
/// header byte + `VLE(sn)` + N appended network-message bodies, plus pico's
/// batch counter for observability. An empty `buf` means no frame is open on
/// this conduit. Was `BatchTx`'s inline `buf` / `count` pair, lifted into a
/// value so the eight conduits can be an array rather than eight fields.
#[cfg(feature = "transport-batching")]
#[derive(Debug, Default)]
pub(crate) struct BatchStage {
    /// The open outbound frame bytes when the frame is staged on the heap
    /// (empty = no heap frame open). Fixed-memory step S4 -- absent under
    /// `tx-lend-only`, where no frame is ever staged on the heap: the open
    /// frame is in a lent slot or there is none.
    #[cfg(not(feature = "tx-lend-only"))]
    pub(crate) buf: alloc::vec::Vec<u8>,
    /// Network messages absorbed into the open frame. The flush trigger is
    /// the byte budget (`params.batch_size`), never this count.
    pub(crate) count: usize,
    /// ARCHITECTURE section 9.1 -- the open frame, when it lives in a slot a link
    /// lent rather than in `buf` (which is then empty): the slot with where its
    /// memory is, kept here between the calls that fill it, so an append takes no
    /// other lock and asks the driver nothing. Which link lent it is recorded on
    /// that link (`LinkTx::batch_slots`, at this conduit's index), because only
    /// that link can send or abort it, a record kept there is found by where it
    /// is and not by a name that could come to mean another link, and a link that
    /// goes gives back what it still records. The two are set and cleared
    /// together, under this conduit's lock, and the record is what says the slot
    /// here is still lent ([`crate::tx_lease::TxLease::pick_up`]).
    #[cfg(feature = "transport-tx-lend")]
    pub(crate) lent: Option<crate::tx_lease::OpenSlot>,
}

#[cfg(feature = "transport-batching")]
impl BatchStage {
    /// Whether a frame is open on this conduit, in a lent slot or on the heap. Read where a
    /// message that joins no window may find one open (`window_may_hold_open`), and compiled
    /// where that is.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    ))]
    fn is_open(&self) -> bool {
        #[cfg(feature = "transport-tx-lend")]
        if self.lent.is_some() {
            return true;
        }
        #[cfg(not(feature = "tx-lend-only"))]
        if !self.buf.is_empty() {
            return true;
        }
        false
    }
}

/// Why a batch frame was opened on the heap and not in a lent slot (the
/// heap-stage reasons of [`BatchLendCounts`]). Gated, as the item below is, on the data path
/// that opens a batch frame on the heap, which a lend-only build has none of.
#[cfg(all(
    feature = "transport-batching",
    feature = "transport-tx-lend",
    not(feature = "tx-lend-only"),
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeapStage {
    /// The link lent no slot.
    NoSlot,
    /// The slot lent was smaller than the batch budget.
    ShortSlot,
}

#[cfg(all(
    feature = "transport-batching",
    feature = "transport-tx-lend",
    not(feature = "tx-lend-only"),
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
impl BatchLendCounts {
    /// Count a batch frame staged on the heap.
    fn count_heap(&mut self, why: HeapStage) {
        match why {
            HeapStage::NoSlot => self.heap_no_slot = self.heap_no_slot.wrapping_add(1),
            HeapStage::ShortSlot => self.heap_short_slot = self.heap_short_slot.wrapping_add(1),
        }
    }
}

/// R311y214 — the unicast outbound Frame SN generator, SPLIT per
/// reliability channel: the shared twin of the plain-`u64` multicast
/// [`crate::sn::TxSn`] (which the single-task multicast drive loop mints
/// under no lock), over the runtime's word (`W`, `SessionRuntime::Word`):
/// atomic where the senders are threads, a cell where they are one task.
/// Both zenoh and zenoh-pico split the TX SN by
/// reliability even at one priority conduit: zenoh's non-QoS
/// `TransportPriorityTx { reliable, best_effort }` still holds two
/// generators (`io/zenoh-transport/src/common/priority.rs`), and pico's
/// `_z_transport_tx_get_sn(ztc, reliability)` mints from
/// `_sn_tx_reliable` / `_sn_tx_best_effort` (`src/transport/common/tx.c:52-59`).
/// wz's prior single shared `AtomicU64` was a divergence from BOTH: a
/// reliable and a best-effort Frame drew from ONE ring, so each channel
/// saw a gapped (but forward) SN cadence the peer's per-channel
/// `_z_sn_precedes` gate merely tolerated. Splitting makes each channel a
/// contiguous ring from `initial_sn`, matching pico exactly. Both channels
/// seed from the one `params.initial_sn` (the OpenSyn/OpenAck origin) and
/// share the negotiated ring mask. The mint stays lock-free (every mint
/// site already runs under its conduit's TX lock; the atomic additionally keeps a
/// straggling reset from reordering — the SeqCst contract the reset store
/// pairs with). R311y215 arrays this per `Priority` conduit behind
/// `transport-qos`.
#[derive(Debug)]
pub struct ConduitTxSn<W: crate::runtime_cell::WordCell> {
    /// Next SN for the reliable channel (pico `_sn_tx_reliable`).
    reliable: W,
    /// Next SN for the best-effort channel (pico `_sn_tx_best_effort`).
    best_effort: W,
}

impl<W: crate::runtime_cell::WordCell> ConduitTxSn<W> {
    /// Seed both channels at `initial_sn` (the OpenSyn/OpenAck origin) so
    /// the first Frame on either channel is exactly `initial_sn` — the peer
    /// seeds its per-channel RX gate one before this ([`crate::sn::RxSn::seed`]).
    pub fn new(initial_sn: u64) -> Self {
        Self {
            reliable: W::new(initial_sn),
            best_effort: W::new(initial_sn),
        }
    }

    /// Mint the next SN on `reliable`'s channel as a ring position of
    /// `mask`, advancing that channel one step (the shared twin of
    /// [`crate::sn::TxSn::mint`]). Masking a raw monotonic `fetch_add` IS
    /// the ring walk — `(n + 1) & mask` is the ring successor of `n & mask`
    /// across the `u64` boundary too, and the low bits of the count
    /// ([`crate::sn::from_wire`]) hold every ring the build runs.
    pub fn mint(&self, reliable: bool, mask: crate::sn::Sn) -> crate::sn::Sn {
        let slot = if reliable {
            &self.reliable
        } else {
            &self.best_effort
        };
        crate::sn::from_wire(slot.fetch_add(1, core::sync::atomic::Ordering::SeqCst)) & mask
    }

    /// Reserve (burn) one SN on `reliable`'s channel WITHOUT returning it —
    /// the fragment-chain follow-on walk reserves `count - 1` SNs after the
    /// first fragment's already-minted `sn` so the chain is ring-consecutive
    /// on its own channel (R311y206).
    pub fn reserve_next(&self, reliable: bool) {
        let slot = if reliable {
            &self.reliable
        } else {
            &self.best_effort
        };
        slot.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    /// Give back the SN the LAST mint on `reliable`'s channel handed out, for a
    /// send that was refused before any byte of it left: the channel's next
    /// frame then carries that SN again, and the peer sees no gap.
    ///
    /// Only correct for the caller that minted it and still holds the conduit's
    /// TX lock, so no other mint can have followed; every mint site does, and
    /// this is called nowhere else. Upstream does the same when a message gives
    /// up before its first fragment: it restores the SN and writes nothing.
    pub fn unmint(&self, reliable: bool) {
        let slot = if reliable {
            &self.reliable
        } else {
            &self.best_effort
        };
        slot.fetch_sub(1, core::sync::atomic::Ordering::SeqCst);
    }

    /// The SN the next mint on `reliable`'s channel takes, raw: the count the mint masks.
    pub fn next(&self, reliable: bool) -> u64 {
        let slot = if reliable {
            &self.reliable
        } else {
            &self.best_effort
        };
        slot.load(core::sync::atomic::Ordering::SeqCst)
    }

    /// Re-seed BOTH channels to `initial_sn` on reopen (the fresh-rebuild
    /// path). SeqCst pairs with `mint` / `reserve_next` so the store cannot
    /// reorder against a straggling in-flight mint.
    pub fn reset(&self, initial_sn: u64) {
        self.reliable
            .store(initial_sn, core::sync::atomic::Ordering::SeqCst);
        self.best_effort
            .store(initial_sn, core::sync::atomic::Ordering::SeqCst);
    }
}

/// R311y215 (transport-qos) — the outbound Frame SN generators: ONE
/// [`ConduitTxSn`] per `Priority` conduit when `transport-qos` compiles (zenoh
/// `priority_tx: Arc<[TransportPriorityTx]>`, `universal/transport.rs`), else the
/// single R311y214 conduit. The array SHAPE is compile-time behind the feature
/// so an MCU no-alloc build never sizes a heap array by the runtime `is_qos`
/// flag; at runtime a non-QoS session mints only `conduit[Priority::DEFAULT]`
/// (the send seam forces `priority = Data` when `!is_qos()`), leaving the other
/// conduits idle. Every conduit is seeded from the one `initial_sn` (zenoh seeds
/// each `TransportPriorityTx` from the single `config.tx_initial_sn`).
///
/// The one-conduit-per-`(priority,reliability)` gate is what makes a multilink
/// priority-select SAFE (R311y216): `select_link` pins one conduit to one link,
/// so a reliable+high and a reliable+low Frame ride SEPARATE SN rings gated on
/// SEPARATE RX conduits — no cross-link stale-drop. Splitting ONE conduit across
/// links (a load-balancer) would reintroduce the hazard and is forbidden.
pub struct FrameTxConduits<W: crate::runtime_cell::WordCell> {
    #[cfg(feature = "transport-qos")]
    conduits: [ConduitTxSn<W>; Priority::NUM],
    #[cfg(not(feature = "transport-qos"))]
    conduit: ConduitTxSn<W>,
}

impl<W: crate::runtime_cell::WordCell> FrameTxConduits<W> {
    /// Seed every conduit at `initial_sn` (the OpenSyn/OpenAck origin).
    pub fn new(initial_sn: u64) -> Self {
        Self {
            #[cfg(feature = "transport-qos")]
            conduits: core::array::from_fn(|_| ConduitTxSn::new(initial_sn)),
            #[cfg(not(feature = "transport-qos"))]
            conduit: ConduitTxSn::new(initial_sn),
        }
    }

    /// The `(priority)` conduit — `conduits[priority]` under `transport-qos`,
    /// the single conduit otherwise (priority ignored, no cfg-skew).
    #[inline]
    fn select(&self, _priority: Priority) -> &ConduitTxSn<W> {
        #[cfg(feature = "transport-qos")]
        {
            _priority.of(&self.conduits)
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            &self.conduit
        }
    }

    /// Mint the next SN for `(priority, reliable)` — see [`ConduitTxSn::mint`].
    pub fn mint(&self, priority: Priority, reliable: bool, mask: crate::sn::Sn) -> crate::sn::Sn {
        self.select(priority).mint(reliable, mask)
    }

    /// Reserve one follow-on SN on `(priority, reliable)` — the fragment walk.
    pub fn reserve_next(&self, priority: Priority, reliable: bool) {
        self.select(priority).reserve_next(reliable);
    }

    /// Give back the SN the last mint on `(priority, reliable)` handed out, for a
    /// send refused before any byte of it left — see [`ConduitTxSn::unmint`].
    pub fn unmint(&self, priority: Priority, reliable: bool) {
        self.select(priority).unmint(reliable);
    }

    /// The raw SN the next mint on `(priority, reliable)` takes — see [`ConduitTxSn::next`].
    pub fn next(&self, priority: Priority, reliable: bool) -> u64 {
        self.select(priority).next(reliable)
    }

    /// Re-seed EVERY conduit to `initial_sn` on reopen.
    pub fn reset(&self, initial_sn: u64) {
        #[cfg(feature = "transport-qos")]
        for c in &self.conduits {
            c.reset(initial_sn);
        }
        #[cfg(not(feature = "transport-qos"))]
        self.conduit.reset(initial_sn);
    }
}

/// R2923 / R2926 — what the unicast dispatch found when it put a message on its conduit's link:
/// the message is on the link's queue, or no room was found within its deadline (a congestion
/// drop), or it is a chain of fragments that the sender asked not to wait for.
///
/// The multicast queue's own [`crate::tx_deadline::PushOutcome`] has the first two and cannot
/// meet the third, which is why the third is not there: a result a caller of the multicast
/// queue could be handed and never is would be an arm each of them has to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
pub(crate) enum UnicastPush {
    /// The message is on the link's queue.
    Pushed,
    /// No room was found within the message's deadline.
    Congested,
    /// The message is a chain of fragments and the sender asked not to wait
    /// (`PushDeadline::probe`): nothing was sent, and the sequence number the message took was
    /// given back.
    ///
    /// A chain is wire-atomic, so it cannot be put down half way and picked up again: the peer is
    /// told to drop what it staged. A sender that may not wait for room between two fragments
    /// would send the first of them, find the lane full at the next, abandon the chain and begin
    /// it again at the next notice, for ever, if the lane cannot hold the chain whole, since
    /// every try gets as far as the lane is deep and no further. Such a message is the caller's
    /// to send with a wait; a chain the lane can hold whole is probed like a frame.
    ///
    /// Only a build that fragments has a chain to refuse, and only one with its heap (`alloc`) has
    /// a sender that may not wait (`PushDeadline::probe`).
    #[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
    Chain,
}

/// How a sender takes the lock of the conduit its message rides ([`TxRoute::push`]).
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
#[derive(Clone, Copy)]
pub(crate) enum ConduitTake {
    /// Wait for the lock: a message that may not be dropped, or one under room its sender holds.
    Wait,
    /// Try the lock until it is free. Behind another sender the message is not written, or, under
    /// a queue profile that waits for room (`HeldDrop::WaitForRoom`, a build with the heap and
    /// `tx-held-wait`), the link is asked for room within the message's deadline while the holder
    /// writes: none is a congestion drop.
    Try(crate::session_init_params::HeldDrop),
    /// Try the lock once: a probe, which waits for nothing, so a held lane has no room for it.
    /// Only a link's dispatch probes, so only a build with probes (`alloc`) and links has the
    /// arm: a group's send never takes it.
    #[cfg(all(feature = "alloc", feature = "session-unicast"))]
    Once,
}

/// The conduit a message is pushed on and how it joins it ([`TxRoute::push`]): its priority,
/// whether it joins the conduit's open frame as a message of a window does (`held`), and whether
/// its sender holds the room of its frames (`reserved`).
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
#[derive(Clone, Copy)]
pub(crate) struct PushOn {
    pub(crate) priority: Priority,
    pub(crate) held: bool,
    pub(crate) reserved: bool,
}

/// What a push came to ([`TxRoute::push`]).
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
pub(crate) enum Pushed {
    /// The conduit's lock was taken and the message's write ran under it.
    Written(Result<UnicastPush, crate::send_wire_error::SendWireError>),
    /// The lock was not taken and nothing was written: another sender held it, or, for a probe,
    /// anyone did.
    NotTaken,
}

/// The per-frame context `TxRoute::emit_frame_or_fragments`
/// needs to decide between one frame and a fragment chain, and to route
/// whichever it emits.
///
/// Grouped rather than passed as six positional arguments: they are ONE
/// decision's inputs, they are resolved together at the top of
/// `dispatch_network_message_at` (before the conduit lock is taken), and they travel
/// together to both call sites. All `Copy`, so the grouping is free.
///
/// Carries the SAME feature gate as
/// `TxRoute::emit_frame_or_fragments`, its only consumer: a
/// build with none of these codecs (the lwIP MCU profiles reach it) emits
/// no network message at all, and an ungated struct is dead code the
/// workspace's `-D warnings` rejects.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "liveliness-token",
))]
#[derive(Clone, Copy)]
pub(crate) struct FrameEmit {
    /// The frame's own `ext_qos` — `Some(p)` iff the effective priority is
    /// non-DEFAULT, which is also how the emit reconstructs the SN conduit.
    pub(crate) ext_qos: Option<Priority>,
    /// The already-minted Frame SN. A fragment chain reuses it as the FIRST
    /// fragment's SN (R311y206) rather than re-minting a block.
    pub(crate) sn: crate::sn::Sn,
    /// Reliable vs best-effort — selects the conduit and the frame's R flag.
    pub(crate) reliable: bool,
    /// The outbound budget one frame may occupy; over it, the message
    /// fragments (or is emitted as-is when fragmentation is compiled out).
    pub(crate) mtu: usize,
    /// The negotiated SN ring the chain's follow-on SNs walk.
    pub(crate) sn_mask: crate::sn::Sn,
    /// This profile's reassembly cap — a chain longer than this is refused,
    /// because no same-profile peer could rejoin it. `usize::MAX` = no cap.
    pub(crate) max_reassembly_bytes: usize,
    /// R2926 — the message's congestion deadline, what is left of it after the
    /// ask for the first frame's room: a fragment chain asks again before each
    /// further fragment, against the same deadline.
    pub(crate) deadline: crate::tx_deadline::PushDeadline,
    /// The bound the message's codec gives its bytes: a heap frame reserves it, and a frame
    /// sent whole asks a slot of it. A lend-only build measures nothing.
    #[cfg(not(feature = "tx-lend-only"))]
    pub(crate) worst_case_payload: usize,
}
#[cfg(test)]
mod conduit_tx_sn_tests {
    use super::ConduitTxSn;
    use crate::sn::{mask_from_res, to_wire};
    use core::cell::Cell;

    /// A channel's count runs past 32 bits on a long session, and what it mints is still the
    /// count's position on the ring in either word: the 28-bit ring wraps to 0 where the count
    /// crosses 2^32, and the channel steps on from there.
    #[test]
    fn a_count_past_32_bits_mints_its_ring_position_in_either_word() {
        let mask = mask_from_res(0x02);
        let tx = ConduitTxSn::<Cell<u64>>::new(u64::from(u32::MAX));
        assert_eq!(to_wire(tx.mint(true, mask)), 0x0FFF_FFFF);
        assert_eq!(
            to_wire(tx.mint(true, mask)),
            0,
            "the count crossed 2^32 at the seam"
        );
        assert_eq!(to_wire(tx.mint(true, mask)), 1);
        assert_eq!(
            to_wire(tx.mint(false, mask)),
            0x0FFF_FFFF,
            "the other channel did not move"
        );
    }
}

#[cfg(all(
    test,
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
mod sender_inside_tests {
    use super::SenderInside;
    use core::sync::atomic::{AtomicBool, Ordering};

    /// The flag is raised for exactly as long as the sender is inside: what a droppable send that
    /// finds the conduit held reads to tell a sender from the writer's flush.
    #[test]
    fn the_flag_is_raised_while_a_sender_is_inside_and_lowered_when_it_leaves() {
        let flag = AtomicBool::new(false);
        {
            let _inside = SenderInside::mark(&flag);
            assert!(flag.load(Ordering::Relaxed), "raised inside");
        }
        assert!(!flag.load(Ordering::Relaxed), "lowered once it leaves");
    }

    /// A staging that unwinds lowers the flag too: a sender that panicked inside its conduit does
    /// not leave every later droppable send dropped behind a sender that is gone.
    #[test]
    fn a_sender_that_unwinds_lowers_the_flag() {
        let flag = AtomicBool::new(false);
        let unwound = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
            let _inside = SenderInside::mark(&flag);
            assert!(flag.load(Ordering::Relaxed));
            panic!("the staging unwinds");
        }));
        assert!(unwound.is_err(), "CONTROL: the staging did unwind");
        assert!(!flag.load(Ordering::Relaxed), "lowered on the unwind");
    }

    /// The flag of a runtime of one task, a cell, is raised and lowered as the atomic one is.
    #[test]
    fn a_cell_flag_is_raised_while_a_sender_is_inside_and_lowered_when_it_leaves() {
        let flag = core::cell::Cell::new(false);
        {
            let _inside = SenderInside::mark(&flag);
            assert!(flag.get(), "raised inside");
        }
        assert!(!flag.get(), "lowered once it leaves");
    }
}

#[cfg(all(
    test,
    feature = "transport-batching",
    any(
        feature = "session-unicast",
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
mod window_word_tests {
    use super::{close_and_drain, set_window, WINDOW_CALLER, WINDOW_DRAINING, WINDOW_REPLIES};
    use core::sync::atomic::{AtomicU64, Ordering};

    /// A window opens once and closes once, and the others stand as they were: of two that open it
    /// at once one is told it did, so a hold is let go of by the one that raised it. Turned red by
    /// a change that answers it changed the bit when it was already so, or one that writes over
    /// another bit.
    #[test]
    fn a_window_opens_and_closes_once_beside_the_others() {
        let word = AtomicU64::new(WINDOW_CALLER);
        assert!(set_window(&word, WINDOW_REPLIES, true), "opened");
        assert!(!set_window(&word, WINDOW_REPLIES, true), "open already");
        assert_eq!(word.load(Ordering::SeqCst), WINDOW_CALLER | WINDOW_REPLIES);
        assert!(set_window(&word, WINDOW_REPLIES, false), "closed");
        assert!(!set_window(&word, WINDOW_REPLIES, false), "closed already");
        assert_eq!(
            word.load(Ordering::SeqCst),
            WINDOW_CALLER,
            "the caller's window stands"
        );
    }

    /// While a closed window is drained, the word reads the window closed and a drain under way,
    /// so a message joining no window still finds a frame may be open; once the drain ends the word
    /// reads nothing open. Turned red by a close that does not count its drain, or a drain that is
    /// never taken off the count.
    #[test]
    fn a_drain_is_counted_from_the_close_to_its_end() {
        let word = AtomicU64::new(WINDOW_REPLIES);
        let during = core::cell::Cell::new(0);
        close_and_drain(&word, WINDOW_REPLIES, || {
            during.set(word.load(Ordering::SeqCst));
        });
        assert_eq!(
            during.get(),
            WINDOW_DRAINING,
            "closed, with its drain counted"
        );
        assert_eq!(word.load(Ordering::SeqCst), 0, "nothing open once drained");
    }

    /// Two drains under way at once are two counts, and the first to end leaves the second's: a
    /// frame the second has not reached is still sent first. Turned red by a count of one bit.
    #[test]
    fn two_drains_under_way_are_counted_apart() {
        let word = AtomicU64::new(WINDOW_CALLER | WINDOW_REPLIES);
        let inner = core::cell::Cell::new(0);
        close_and_drain(&word, WINDOW_CALLER, || {
            close_and_drain(&word, WINDOW_REPLIES, || {
                inner.set(word.load(Ordering::SeqCst));
            });
        });
        assert_eq!(inner.get(), 2 * WINDOW_DRAINING, "both drains counted");
        assert_eq!(word.load(Ordering::SeqCst), 0);
    }

    /// The word of a runtime of one task, a cell, opens, closes and counts as the atomic one does.
    #[test]
    fn a_cell_word_keeps_its_windows_as_the_atomic_one() {
        let word = core::cell::Cell::new(0u64);
        assert!(set_window(&word, WINDOW_CALLER, true));
        let during = core::cell::Cell::new(0);
        close_and_drain(&word, WINDOW_CALLER, || during.set(word.get()));
        assert_eq!(during.get(), WINDOW_DRAINING);
        assert_eq!(word.get(), 0);
    }
}

#[cfg(all(
    test,
    feature = "transport-batching",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-interest",
        feature = "liveliness-token",
    )
))]
mod window_join_tests {
    use super::{
        window_joins, window_may_hold_open, WINDOW_CALLER, WINDOW_DRAINING, WINDOW_LINK,
        WINDOW_REPLIES,
    };

    /// Every message joins the caller's and the link's window; the hold of the replies is joined
    /// by a reply alone; with nothing open nothing joins. Turned red by a hold that a message which
    /// is not a reply joins, or a window a message does not join.
    #[test]
    fn a_message_joins_the_windows_it_belongs_to() {
        for open in [WINDOW_CALLER, WINDOW_LINK] {
            assert!(window_joins(open, false), "any message joins {open}");
            assert!(window_joins(open, true), "a reply joins {open}");
        }
        assert!(window_joins(WINDOW_REPLIES, true), "a reply joins the hold");
        assert!(
            !window_joins(WINDOW_REPLIES, false),
            "what is not a reply does not"
        );
        assert!(!window_joins(0, true), "nothing open, nothing joined");
        assert!(
            !window_joins(WINDOW_DRAINING, true),
            "a drain is no window to join"
        );
    }

    /// A frame may be open while any window is or a drain is under way, and only then: with the
    /// word clear a message reads no conduit's frame. Turned red by a word that reads clear with a
    /// drain under way.
    #[test]
    fn a_frame_may_be_open_only_while_a_window_or_a_drain_is() {
        assert!(!window_may_hold_open(0), "nothing open");
        for word in [WINDOW_CALLER, WINDOW_LINK, WINDOW_REPLIES, WINDOW_DRAINING] {
            assert!(window_may_hold_open(word), "{word} may leave a frame open");
        }
    }
}

#[cfg(test)]
mod group_conduit_tests {
    use super::{GroupTxLimits, Priority};

    fn limits(qos: bool) -> GroupTxLimits {
        GroupTxLimits {
            frame_budget: 1024,
            sn_mask: crate::sn::mask_from_res(2),
            max_reassembly_bytes: usize::MAX,
            qos,
            compresses: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
        }
    }

    /// A group sends a message on the conduit of its own band only where it runs QoS and the build
    /// has a conduit per priority, and on its one DEFAULT conduit otherwise: the conduit its frame
    /// is numbered on and its drop is counted against. Turned red by a mapping that keeps the band
    /// on a group that runs no QoS, or drops it on one that does.
    #[test]
    fn a_group_maps_a_band_by_the_conduits_it_runs() {
        for band in [Priority::Control, Priority::DataHigh, Priority::DEFAULT] {
            assert_eq!(
                limits(false).conduit_of(band),
                Priority::DEFAULT,
                "{band:?}"
            );
        }
        #[cfg(feature = "transport-qos")]
        let expected = Priority::DataHigh;
        #[cfg(not(feature = "transport-qos"))]
        let expected = Priority::DEFAULT;
        assert_eq!(limits(true).conduit_of(Priority::DataHigh), expected);
    }
}

#[cfg(all(test, feature = "transport-stats", feature = "codec-push"))]
mod outbound_message_tests {
    use super::{size_hint, Outbound, OutboundMessage, Priority};
    use crate::sample::QosLevel;
    use crate::stats::{MessageLabel, NetworkStatsClass};

    /// The one constructor of a message keeps what the message is before its body and its class,
    /// whichever kind it frames: its band is the transport's to read where it counts. Turned red by
    /// a constructor that rewrites the framing or drops the class (`OutboundMessage::new`).
    #[test]
    fn a_message_keeps_its_framing_and_its_class() {
        let body = |_: &mut crate::tx_buf::TxSink<'_>| -> Result<(), sce_forge_runtime::codec::CodecError> {
            Ok(())
        };
        let class = NetworkStatsClass::control(MessageLabel::Interest);
        for outbound in [
            Outbound::control(QosLevel::DEFAULT, true, size_hint(|| 0)),
            Outbound::publication(
                Priority::DataHigh,
                false,
                QosLevel::DEFAULT,
                size_hint(|| 0),
            ),
        ] {
            let message = OutboundMessage::new(outbound, class, &body);
            assert_eq!(message.outbound, outbound);
            assert_eq!(*message.count.class(), class);
        }
    }
    /// Each kind of message is framed and labelled by its one constructor, whichever transport
    /// sends it: a declaration, an interest and an OAM on the Control band with their control
    /// class, a query, a reply and a final on the band of their own QoS, a publication on its
    /// publisher's band; and a conduit a transport holds open replaces the kind's. Turned red by a
    /// constructor that frames a kind on another band or labels it as another kind.
    #[test]
    fn each_kind_is_framed_and_labelled_by_its_one_constructor() {
        use crate::qos::CongestionControl;
        let body = |_: &mut crate::tx_buf::TxSink<'_>| -> Result<(), sce_forge_runtime::codec::CodecError> {
            Ok(())
        };
        let qos = QosLevel::from_parts(Priority::DataHigh, CongestionControl::Drop, false);
        let none = size_hint(|| 0);
        let data = NetworkStatsClass::control(MessageLabel::Put);
        let control = |message: OutboundMessage<'_>, label| {
            assert_eq!(
                message.outbound,
                Outbound::control(qos, true, none),
                "{label:?}"
            );
            assert_eq!(*message.count.class(), NetworkStatsClass::control(label));
        };
        control(
            OutboundMessage::declaration(qos, true, none, &body),
            MessageLabel::Declare,
        );
        control(
            OutboundMessage::interest(qos, true, none, &body),
            MessageLabel::Interest,
        );
        control(
            OutboundMessage::oam(qos, true, none, &body),
            MessageLabel::Oam,
        );
        for message in [
            OutboundMessage::query(qos, true, none, data, &body),
            OutboundMessage::reply(qos, true, none, data, &body),
        ] {
            assert_eq!(message.outbound, Outbound::own_band(qos, true, none));
            assert_eq!(*message.count.class(), data);
        }
        let last = OutboundMessage::response_final(qos, true, none, &body);
        assert_eq!(last.outbound, Outbound::own_band(qos, true, none));
        assert_eq!(
            *last.count.class(),
            NetworkStatsClass::control(MessageLabel::ResponseFinal)
        );
        let put = OutboundMessage::publication(Priority::Background, false, qos, none, data, &body);
        assert_eq!(
            put.outbound,
            Outbound::publication(Priority::Background, false, qos, none)
        );
        let moved = put.on(super::Conduit::new(Priority::Control, true));
        assert_eq!(
            moved.outbound.conduit,
            super::Conduit::new(Priority::Control, true)
        );
        assert_eq!(*moved.count.class(), data);
    }
}
