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
//! conduit ([`BatchTx`]), the windows over them, each conduit's frame numbers ([`crate::sn::ConduitSn`]), the
//! counts of where frames were written, and the values the walk hands between its steps.

use crate::link::SessionRuntime;
use crate::qos::Priority;
#[cfg(feature = "transport-batching")]
use crate::send_place::{BatchWait, WindowSent};

// A link's transport as a send place's wire, and the bytes one conduit's batches are written in.
#[cfg(wz_data_send)]
mod link_place;
#[cfg(wz_ring_place)]
mod ring_lend;
#[cfg(all(wz_data_send, not(wz_ring_place)))]
pub use link_place::LinkLend;
#[cfg(wz_data_send)]
pub use link_place::LinkWire;
#[cfg(wz_ring_place)]
pub use ring_lend::RingLend;

/// The lender of a link's send place: the link's ring where the build's links hold one record
/// (`wz_ring_place`), whose batch is that record, and the slot lend otherwise.
#[cfg(wz_ring_place)]
pub type PlaceLend = RingLend;
/// The lender of a link's send place: the link's ring where the build's links hold one record
/// (`wz_ring_place`), whose batch is that record, and the slot lend otherwise.
#[cfg(all(wz_data_send, not(wz_ring_place)))]
pub type PlaceLend = LinkLend;
// The keepalive reads and clears a link's transmitted mark in one swap (`FlagCell::reset`), which
// a core without compare-and-swap (`thumbv6m`) does not have: there it is portable-atomic's, which
// the crate depends on for every core with no 64-bit atomic, and so for that one. Chosen by the
// target, as `session_tables` chooses its counter, so a core with compare-and-swap keeps core's.
#[cfg(all(feature = "transport-keepalive", target_has_atomic = "8"))]
use core::sync::atomic::AtomicBool;
#[cfg(all(feature = "transport-keepalive", not(target_has_atomic = "8")))]
use portable_atomic::AtomicBool;
// A turn of a sender's wait for a held conduit, which in the model checker's search gives way to
// the thread that holds it.
#[cfg(all(wz_data_send, not(feature = "model")))]
use core::hint::spin_loop;
#[cfg(all(wz_data_send, feature = "model"))]
use wz_host_sync::spin_loop;

/// The transmit state of one transport.
///
/// Laid out as declared (`repr(C)`), the conduits every send is framed in last (`peer_row`, "Lines").
#[repr(C)]
pub struct TransportTx<R: SessionRuntime> {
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
    /// takes a node-wide lock. `None` for a session whose host keeps no registry
    /// (`crate::session_actions::MadeIn::unregistered`): a link it opens takes no memory here, and
    /// no count takes a lock to find that nothing is kept.
    #[cfg(feature = "transport-stats")]
    metrics: Option<R::OwnLock<crate::stats_registry::TransportMetrics>>,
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
        any(feature = "session-unicast", wz_data_send)
    ))]
    fragment_credit: R::Mutex<usize>,
    /// The bytes each priority's lane holds before it refuses a frame, by `Priority` wire byte,
    /// as the queue shape the established transport's links took bounds it
    /// ([`crate::link::TxQueueShape::lane_bytes`]): what a sender that may not wait asks before
    /// it begins a fragment chain, which is not begun where its lane cannot hold it. No bound
    /// until the transport's send limits are settled, when no data frame is sent. A word each:
    /// the session settles them where the link is established, and a send of any thread reads
    /// its own lane's with only that send's locks held.
    #[cfg(all(feature = "alloc", feature = "transport-fragmentation", wz_data_send))]
    lanes: [R::Word; crate::qos::Priority::NUM],
    /// Fixed-memory step S4 — the sends a lend-only transport refused for want of a slot
    /// (`TxRefusalCounts::no_slot`) and as past its budget (`TxRefusalCounts::oversize`): a word
    /// each, counted where the refusal is raised and read by a host whenever it asks.
    #[cfg(feature = "tx-lend-only")]
    refused_no_slot: R::Word,
    #[cfg(feature = "tx-lend-only")]
    refused_oversize: R::Word,
    /// One lock per conduit, and the windows over them. A sender holds its conduit's lock from the
    /// mint of a frame's sequence number to the frame's emit, so the order of the numbers is the
    /// order on the wire, and a fragment chain stays whole on it. Each conduit's next numbers are
    /// its own, under that lock ([`BatchTx::sn`]).
    pub(crate) conduits: TxConduits<R>,
}

impl<R: SessionRuntime> TransportTx<R> {
    /// Every conduit empty and its window closed, every channel at `initial_sn`, nothing
    /// counted, and the registry's cells in `metrics`, the partition the transport's first link
    /// was opened in, or none where its host keeps no registry.
    pub fn new(
        initial_sn: u64,
        #[cfg(feature = "transport-stats")] metrics: Option<
            crate::stats_registry::TransportMetrics,
        >,
    ) -> Self {
        Self {
            conduits: TxConduits::new(initial_sn),
            #[cfg(feature = "transport-stats")]
            stats: crate::stats::TransportStats::default(),
            #[cfg(feature = "transport-stats")]
            metrics: metrics.map(R::own_lock),
            #[cfg(feature = "tx-lend-only")]
            refused_no_slot: <R::Word as crate::runtime_cell::WordCell>::new(0),
            #[cfg(feature = "tx-lend-only")]
            refused_oversize: <R::Word as crate::runtime_cell::WordCell>::new(0),
            // Unbounded until a host declares a budget.
            #[cfg(all(
                feature = "transport-fragmentation",
                feature = "tx-fragment-credit",
                any(feature = "session-unicast", wz_data_send)
            ))]
            fragment_credit: R::new_mutex(usize::MAX),
            #[cfg(all(feature = "alloc", feature = "transport-fragmentation", wz_data_send))]
            lanes: core::array::from_fn(|_| {
                <R::Word as crate::runtime_cell::WordCell>::new(u64::MAX)
            }),
        }
    }

    /// Back to the state [`Self::new`] builds, for a session that opens its transport again. A
    /// frame open in a lent slot is given back to its lender by the caller first: the lender is a
    /// link, which this state does not hold. The counters are kept: they are the session's whole
    /// history, which a reopen continues.
    #[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
    pub(crate) fn reset(&self, initial_sn: u64) {
        self.conduits.reset(initial_sn);
    }

    /// Start every conduit and channel at `initial_sn`, each under its conduit's lock: the origin
    /// the Open derived, or the one stated for a group's link.
    pub(crate) fn start_at(&self, initial_sn: u64) {
        self.conduits.start_at(initial_sn);
    }

    /// Mint the next number of `priority`'s conduit on `reliable`'s channel on the ring of
    /// `mask`, under the conduit's lock: a unicast session's door to its numbers.
    #[cfg(feature = "session-unicast")]
    pub(crate) fn mint(
        &self,
        priority: Priority,
        reliable: bool,
        mask: crate::sn::Sn,
    ) -> crate::sn::Sn {
        self.conduits.with_conduit(priority, |batch| {
            batch.numbers_mut().mint_on(priority, reliable, mask)
        })
    }

    /// The number of a frame of `priority`'s conduit on `reliable`'s channel sent behind what its send
    /// place holds, on the ring of `mask`, minted by nothing: that of a link's last frame, which no
    /// other follows.
    #[cfg(wz_close_asks)]
    pub(crate) fn next_number(
        &self,
        priority: Priority,
        reliable: bool,
        mask: crate::sn::Sn,
    ) -> crate::sn::Sn {
        self.conduits
            .with_conduit(priority, |batch| batch.place.next_behind(mask, reliable))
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
        wz_data_send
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

    /// Record what each lane of the queue shape the transport's links take holds, once its send
    /// limits are settled.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        feature = "transport-fragmentation",
        wz_data_send
    ))]
    pub(crate) fn shape_lanes(&self, shape: crate::link::TxQueueShape) {
        for (wire, lane) in (0..).zip(&self.lanes) {
            let bytes = shape.lane_bytes(crate::qos::Priority::from_wire(wire));
            crate::runtime_cell::WordCell::store(
                lane,
                bytes as u64,
                core::sync::atomic::Ordering::Relaxed,
            );
        }
    }

    /// The bytes the queue a frame of `priority` goes to holds before it refuses one
    /// (`Self::shape_lanes`); no bound before they are recorded.
    #[cfg(all(feature = "alloc", feature = "transport-fragmentation", wz_data_send))]
    pub(crate) fn lane_bytes(&self, priority: crate::qos::Priority) -> usize {
        let bytes = crate::runtime_cell::WordCell::load(
            priority.of(&self.lanes),
            core::sync::atomic::Ordering::Relaxed,
        );
        usize::try_from(bytes).unwrap_or(usize::MAX)
    }

    /// The transport's registry partition, lent to `f` under its lock, or `None` where it keeps
    /// none. `f` takes no other lock.
    #[cfg(feature = "transport-stats")]
    #[inline]
    pub(crate) fn metrics<U>(
        &self,
        f: impl FnOnce(&mut crate::stats_registry::TransportMetrics) -> U,
    ) -> Option<U> {
        let metrics = self.metrics.as_ref()?;
        Some(R::with_own_lock(metrics, f))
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
    /// module docs on `t_msgs`); the bytes travel with a drop because `StatDrop` takes both. A
    /// frame let go for want of room is not charged here but by its sender, and a chain's stop its
    /// link refused is not at all (`Self::told`), so one message is one drop.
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
    /// What the sender's place makes of what the link made of the frame ([`Self::told`]), or
    /// `None` where a frame in `lent` could not begin yet ([`crate::tx_lease::TxLease::offer`]),
    /// the slot still the lease's, or one handed over as bytes to begin only now
    /// ([`Handover::Offered`]) or ahead of the queue ([`Handover::Urgent`]) could not: nothing of it
    /// read or counted.
    ///
    /// R311y516 — the establishment codecs are ROLE-CONJOINED: both funnels into this seam are
    /// themselves role-gated, so an establishment codec with neither unicast role reaches it from
    /// nowhere.
    #[cfg(wz_emits_bytes)]
    // Out of line: every send path ends here, and a copy inlined into each of them cost more
    // than the call.
    #[inline(never)]
    // The seam takes what each of its callers knows apart: the frame, its lane, how it is handed
    // over and who counts a room drop of it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_on_link(
        &self,
        link: &LinkTx<R>,
        bytes: &[u8],
        lent: Option<&mut dyn LentFrame>,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        hand: Handover,
        group: RouteGroup,
    ) -> Option<Took> {
        // ARCHITECTURE section 9.1 — when the caller encoded the frame into a
        // slot THIS link lent (`lent`), the frame IS that slot's bytes, `bytes`
        // is empty, and the slot is handed to the link instead of a copy of it.
        // Every other step is shared: the stamp, the compression decision that
        // needs the bytes, the stats and the link-liveness disposition below,
        // which is why the lent send is a parameter of this seam and not a
        // second one that would have to repeat them.
        #[cfg(all(feature = "transport-compression", not(feature = "tx-lend-only")))]
        let frame: &[u8] = match &lent {
            Some(slot) => slot.bytes(),
            None => bytes,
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
            link.count_lost_frame();
            let _ = self.refuse(crate::link::LinkDropCause::NoTxSlot);
            return Some(Took::Lost);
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
                Some(driver) => hand.to(&*driver, &wrapped, reliability, priority)?,
                None => {
                    crate::link::LinkSendOutcome::Dropped(crate::link::LinkDropCause::WriterGone)
                }
            };
            let carried = hand.carried();
            let sent = (wrapped.len(), carried);
            let took = self.told(link, sent, outcome, reliability, priority, group);
            return Some(link.lost_unless(took, carried));
        }
        let wire_len = lent.as_ref().map_or(bytes.len(), |slot| slot.wire_len());
        let outcome = match lent {
            // The slot the frame was encoded into goes to the link as it is: a send place's
            // batch where the link can begin it now, any other frame to wait in the link.
            #[cfg(wz_link_offers)]
            Some(slot) if matches!(hand, Handover::Offered(_)) => {
                slot.offer(reliability, priority)?
            }
            Some(slot) => slot.hand_over(reliability, priority),
            // Resolved per send: a link retired under the half answers as one whose writer is
            // gone, which the disposal below takes as it takes a driver's own.
            None => match link.hold() {
                Some(driver) => hand.to(&*driver, bytes, reliability, priority)?,
                None => {
                    crate::link::LinkSendOutcome::Dropped(crate::link::LinkDropCause::WriterGone)
                }
            },
        };
        let carried = hand.carried();
        let sent = (wire_len, carried);
        let took = self.told(link, sent, outcome, reliability, priority, group);
        Some(link.lost_unless(took, carried))
    }

    /// What the link made of a frame of `wire_len` bytes that holds `carried`, handed to it: charged on the side the
    /// outcome puts it, a frame it took marked as the line's speech for the keepalive's tick, and a
    /// link whose writer went closed to the sends behind. What the sender's place makes of it: sent, lost to the
    /// link, or, let go for a cause its route reads as want of room
    /// ([`RouteGroup::gives_up`]), given up as one the place found no room for, which is charged
    /// message by message, by the sender its push answers congested and by the place for the rest,
    /// so one message is one drop. The stop of a chain that was cut holds no message: refused, it is
    /// charged as none, its chain's message being charged where the chain was cut.
    #[cfg(any(wz_emits_bytes, wz_ring_place))]
    fn told(
        &self,
        link: &LinkTx<R>,
        (wire_len, carried): (usize, crate::link::Carried),
        outcome: crate::link::LinkSendOutcome,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        group: RouteGroup,
    ) -> Took {
        #[cfg(not(feature = "transport-keepalive"))]
        let _ = (reliability, priority);
        let given_up = matches!(
            outcome,
            crate::link::LinkSendOutcome::Dropped(cause)
                if group.gives_up(cause, R::SENDS_END_IN_CALL)
        );
        #[cfg(not(any(feature = "transport-stats", wz_room_let_go)))]
        let _ = given_up;
        #[cfg(feature = "transport-stats")]
        if !given_up && (outcome == crate::link::LinkSendOutcome::Sent || !carried.is_stop()) {
            self.count_wire(link, wire_len, outcome);
        }
        #[cfg(not(feature = "transport-stats"))]
        let _ = (wire_len, carried);
        // R2423 (open-debt item 688) — a REFUSED write also has a LIVENESS
        // meaning, and until this round nothing read it. `WriterGone` is
        // produced by SEVEN production drivers — five tokio pipelines
        // (stream, udp, ws, serial, quic-datagram), the accept-side glue, and
        // the lwIP driver. A send whose link was retired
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
        {
            let crate::link::LinkSendOutcome::Dropped(cause) = outcome else {
                // The keepalive asks whether the LINE spoke in its tick ([`LinkTx::speaks`]): a
                // frame the link did not take is heard by no peer, whose lease runs on beside it.
                #[cfg(feature = "transport-keepalive")]
                if link.speaks(reliability, priority) {
                    link.transmitted.mark();
                }
                return Took::Sent;
            };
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
                //
                // Either way the message never reached the wire for want of a
                // slot, which a lend-only session counts as its refusal
                // (`TxRefusalCounts::no_slot`): a frame handed over as bytes,
                // such as the Close a datagram link copies into one of its slots,
                // finds them out only in the link. The drop itself is charged
                // above (`count_tx_wire`), so only the refusal is counted here.
                crate::link::LinkDropCause::NoTxSlot => {
                    #[cfg(feature = "tx-lend-only")]
                    crate::runtime_cell::WordCell::fetch_add(
                        &self.refused_no_slot,
                        1,
                        core::sync::atomic::Ordering::Relaxed,
                    );
                }
                // NOT terminal either: a datagram the link has no room for at this moment is
                // lost, as a datagram is, and the link takes the next one once it has room;
                // closing the gate would turn one full buffer into a dead session.
                crate::link::LinkDropCause::NoRoom => {}
                // NOT terminal either: the host refused one datagram for a reason of its own (a
                // filter, a route), which the next one may not meet. A group's holder asks what
                // became of the interface it was to leave by.
                crate::link::LinkDropCause::Refused => {
                    #[cfg(feature = "session-multicast")]
                    crate::runtime_cell::FlagCell::store(
                        &link.refused,
                        true,
                        core::sync::atomic::Ordering::Release,
                    );
                }
            }
        }
        #[cfg(wz_room_let_go)]
        if given_up {
            #[cfg(feature = "call-cause")]
            crate::write_failure::gave_up();
            return Took::GivenUp;
        }
        Took::Lost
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
            // A transport message's lent sends (`TxRoute::send_lent_on`).
            all(
                feature = "session-unicast",
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            // The compression arm of `emit_on_link`, compiled where that seam is. A Close is
            // handed to its link as bytes and refuses nothing of its own (`tx_last`).
            all(
                feature = "session-unicast",
                feature = "transport-compression",
                any(feature = "codec-close", feature = "transport-keepalive")
            ),
            // The data sends, through a link's send place (`LinkLend`).
            wz_data_send
        )
    ))]
    // Out of line, as the emit is: every lend-only refusal reaches it.
    #[inline(never)]
    pub(crate) fn refuse(&self, cause: crate::link::LinkDropCause) -> crate::link::LinkDropCause {
        let word = match cause {
            crate::link::LinkDropCause::NoTxSlot => Some(&self.refused_no_slot),
            crate::link::LinkDropCause::Oversize => Some(&self.refused_oversize),
            // A driver's answers, never a refusal of the session's own.
            crate::link::LinkDropCause::WriterGone
            | crate::link::LinkDropCause::NoRoom
            | crate::link::LinkDropCause::Refused => None,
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

/// A frame written in memory its link lent, handed to that link as the memory it lies in: what
/// the emit seam sends in place of bytes (`TransportTx::emit_on_link`). A lease of a lent slot is
/// one, and so is a record of the link's ring (`RingFrame`).
#[cfg(wz_emits_bytes)]
pub(crate) trait LentFrame {
    /// The frame's length on the wire.
    fn wire_len(&self) -> usize;

    /// The frame's bytes, for the emit that sends a compressed copy of them.
    #[cfg(all(feature = "transport-compression", not(feature = "tx-lend-only")))]
    fn bytes(&self) -> &[u8];

    /// Hand the frame to its link, whose it is from this call on, with the link's outcome.
    fn hand_over(
        &mut self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> crate::link::LinkSendOutcome;

    /// [`Self::hand_over`] where the link can begin the frame now, `None` where it cannot, the
    /// frame still the caller's.
    #[cfg(wz_link_offers)]
    fn offer(
        &mut self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> Option<crate::link::LinkSendOutcome>;

    /// Give the memory back to its link unsent, once.
    #[cfg(all(feature = "transport-compression", not(feature = "tx-lend-only")))]
    fn give_back(&mut self);
}

#[cfg(wz_emits_bytes)]
impl<D: crate::link::BoxedLinkDriver + ?Sized> LentFrame for crate::tx_lease::TxLease<'_, D> {
    fn wire_len(&self) -> usize {
        self.len()
    }

    #[cfg(all(feature = "transport-compression", not(feature = "tx-lend-only")))]
    fn bytes(&self) -> &[u8] {
        self.as_slice()
    }

    fn hand_over(
        &mut self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> crate::link::LinkSendOutcome {
        crate::tx_lease::TxLease::hand_over(self, reliability, priority)
    }

    #[cfg(wz_link_offers)]
    fn offer(
        &mut self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> Option<crate::link::LinkSendOutcome> {
        crate::tx_lease::TxLease::offer(self, reliability, priority)
    }

    #[cfg(all(feature = "transport-compression", not(feature = "tx-lend-only")))]
    fn give_back(&mut self) {
        crate::tx_lease::TxLease::give_back(self);
    }
}

/// The transmit half of one link: what a send reads and writes of the link it leaves by. The
/// link holds it (`crate::session_actions::LinkState::tx`) and the walk borrows it alone
/// ([`TxRoute::own`]), so a transport that is not a unicast session makes the transmit half of
/// its link and nothing of a unicast link. zenoh-pico keeps the same beside the transport's
/// state: the link and whether the line spoke
/// (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `volatile bool _transmitted;`).
///
/// Laid out as declared (`repr(C)`), what every send reads and writes first (`peer_row`, "Lines").
#[repr(C)]
pub struct LinkTx<R: SessionRuntime> {
    /// The handle on the link this half sends by ([`SessionRuntime::LinkPlace`]), resolved by
    /// each send under the place's hold ([`Self::hold`]): the half keeps no link of its own.
    place: R::LinkPlace,
    /// The limits the link's frames are cut and numbered by ([`TxLimits`]): written where the
    /// link is settled, and read by each send through the link it leaves by ([`TxRoute::own`]).
    #[cfg(wz_data_send)]
    pub(crate) limits: TxLimits,
    /// When the line last spoke, on the session's clock, where the session may pace its
    /// keep-alives after the last send (`keep-alive-pace`): stamped by every frame that marks
    /// [`Self::transmitted`] where its route keeps a clock (`TxRoute::stamp_taken`), the KeepAlive
    /// among them. A word of the stamp form (`crate::session_actions::stamp_word`), no stamp before
    /// the first.
    #[cfg(feature = "carries-keep-alive-after-send")]
    sent_at: R::Word,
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
    /// `SessionLinkActions::dispatch_network_message_of` chokepoint gates on it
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
    /// Whether the host refused the link a datagram since it was last asked
    /// (`SessionLinkActions::take_refused_send`).
    #[cfg(feature = "session-multicast")]
    pub(crate) refused: R::Flag,
    /// Whether the line spoke in the keepalive tick that runs: marked by every frame this link's
    /// driver took that is the line's speech (`TransportTx::told`) and read and
    /// cleared where the tick ends, which sends a KeepAlive only when it is clear: the one column
    /// and rule a group's transmit state keeps too ([`crate::transmitted`]).
    #[cfg(feature = "transport-keepalive")]
    pub transmitted: crate::transmitted::Transmitted<AtomicBool>,
    /// Whether a KeepAlive is owed: its tick ended with the line silent, and it is sent in the turn
    /// that ended it, or at the link's next turns while it has no room, unless the line spoke first
    /// (`SessionLinkActions::send_owed_keep_alive`).
    #[cfg(feature = "transport-keepalive")]
    pub keep_alive_owed: R::Flag,
    /// Whether the KeepAlive owed was kept out by another send's hold of the link when it was last
    /// tried, and not for want of room: it is asked for at once, as that hold ends with no word of
    /// the link's, where one that waits for room is not
    /// (`SessionLinkActions::keep_alive_kept_out`).
    #[cfg(feature = "transport-keepalive")]
    pub(crate) keep_alive_kept_out: R::Flag,
    /// Whether the session asked its link to leave every data frame to the link's own writer
    /// ([`crate::link::BoxedLinkDriver::tx_writer_only`]): the ask outlives the link it was made
    /// of, and is made again of each link placed after it.
    writer_only: R::Flag,
    /// Whether the link keeps frames it writes by the time the session tells it
    /// ([`crate::link::BoxedLinkDriver::pace_fragments`]): set where the link is placed, and
    /// again where it is established.
    #[cfg(feature = "fragment-pacing")]
    paced: R::Flag,
    /// Whether this link's batches leave compressed and are read so: settled where the link is
    /// established, from the capability its session negotiated, and withdrawn by a reopen
    /// (`SessionLinkActions::compresses_batches`). The link's and not
    /// the session's, as upstream's batch configuration is a link's: a link that joins an
    /// aggregate writes its handshake bare while another link of the session compresses, and a
    /// frame is written as the link it leaves by compresses.
    #[cfg(feature = "transport-compression")]
    compresses: R::Flag,
    /// The facts of the link the session reads ([`crate::link_facts`]), written from the driver
    /// where the link was placed and again by the placement of the next one
    /// ([`Self::place_facts`]); no read of them asks the driver.
    facts: crate::link_facts::PlacedFacts<R>,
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
    ///
    /// A lock of its own ([`crate::link::OwnLocked`]): the handshake sets it from the read's
    /// step, and a send of a buffer reads it from whichever of the link's holders sends, the face's
    /// send place or the session's lock, which share no lock where several threads drive the
    /// faces.
    #[cfg(feature = "session-extshm")]
    pub(crate) shm_tx: R::OwnLock<ShmTxSlot>,
    /// ARCHITECTURE section 9.1 -- the slots THIS link lent for batch frames
    /// still open, one record per TX conduit (the conduit's index). A batching
    /// window opens a conduit's frame in a slot of the link that conduit routes
    /// to; the frame itself, with where the slot's memory is, is the conduit's
    /// (its send place's [`LinkLend`]), so the calls that fill it take no lock of the link's
    /// and ask its driver nothing, and the record here says which link lent it.
    /// Written when the frame opens and cleared before its slot is sent or given
    /// back, so a record that names the slot is what says it is still lent.
    ///
    /// On the LINK and not in the stage, for three reasons that are one: only the
    /// lending driver can send or abort the slot; a record kept where the slot
    /// came from cannot be mistaken for another link's, whatever the link set of
    /// an aggregated session does meanwhile; and when the link itself goes, its
    /// drop gives back whatever it still holds, so no path leaks a slot.
    #[cfg(all(feature = "transport-tx-lend", not(wz_ring_place)))]
    pub(crate) batch_slots: [LentRecord<R::Word>; TX_CONDUITS],
    /// The frames the session handed this link that it did not write ([`Self::lost_frames`]),
    /// counted where the emit learns it (`TransportTx::emit_on_link`). The half's and not the
    /// transport's: an aggregate's links lose apart, and a program asks of one link.
    #[cfg(feature = "link-loss-count")]
    lost: R::Word,
    /// The network messages the session accepted for this link that did not reach the wire in
    /// the link's current life ([`Self::messages_lost_this_life`]).
    #[cfg(feature = "link-loss-count")]
    lost_messages: R::Word,
    /// The data messages lost after a frame took them, in the link's current life
    /// ([`Self::framed_data_lost_this_life`]).
    #[cfg(feature = "link-loss-detail")]
    framed_data_lost: R::Word,
    /// Of those messages, the ones answered as sent that a link's end left behind, and their bytes,
    /// since they were last taken ([`Self::take_never_left`]).
    #[cfg(feature = "link-loss-count")]
    never_left: [R::Word; 2],
    /// Whether what is sent on this half is counted as never left and goes nowhere
    /// ([`Self::sends_nowhere`]), or would be, was the link gone ([`Self::sends_told`]).
    #[cfg(feature = "link-loss-count")]
    nowhere: R::Flag,
}

/// The limits one link's frames are cut and numbered by: the frame budget of each reliability
/// class and the sequence number ring. A link's own, as
/// its batch and its peer's ring are: settled when the link is established (a group's when it is
/// made), and read by every send that leaves by the link with no lock, so a session of several
/// links frames each send by the link it leaves by, and a link that goes takes its limits with it.
///
/// The classes' budgets and the ring they share are held in 8 bytes on every target (`LinkWords`),
/// each budget held to 65535 (the batch advertisements are `u16`). A frame reads its class's
/// budget and the ring with one load, so it is never cut by one establishment's budget and
/// numbered on another's ring, and no target takes a lock to read it. They are published by the
/// link's send gate ([`LinkTx::transport_available`]): the link is settled while its gate is
/// shut, and the gate's opening (a release) is what a send's pass through it (an acquire) reads
/// them after, so the words themselves are read and written relaxed. A send that passed the gate
/// before a reopen shut it reads the word of the last life or of the next, whole either way.
#[cfg(wz_data_send)]
#[derive(Debug)]
pub(crate) struct TxLimits {
    words: <crate::sn::Sn as LinkWords>::Words,
}

/// How a link's two budgets and its ring are held, by the build's sequence-number word
/// ([`crate::sn::Sn`]): one 64-bit word with the ring mask itself where the target has 64-bit
/// atomics and the mask fits beside both budgets, so a frame rebuilds no ring; elsewhere a 32-bit
/// word a class, its budget beside how many high bits of the sequence-number word the ring leaves
/// clear (a ring mask is every bit below its width). Both are 8 bytes.
#[cfg(wz_data_send)]
trait LinkWords: Sized {
    /// The words: zero is a link not settled.
    type Words: Default + core::fmt::Debug;
    /// Hold the budget of each class, `[best effort, reliable]` as [`FrameClass::index`] orders
    /// them, and the ring `mask`.
    fn settle(words: &Self::Words, budgets: [u16; 2], mask: Self);
    /// The `(budget, ring mask)` a frame of `class` is cut and numbered by.
    fn frame(words: &Self::Words, class: FrameClass) -> (usize, Self);
}

// A link's limits take what the two 32-bit class words took, in every form.
#[cfg(wz_data_send)]
const _: () = assert!(
    core::mem::size_of::<<crate::sn::Sn as LinkWords>::Words>() == 8,
    "a link's limits grew past 8 bytes"
);

/// A 32-bit ring where the target has 64-bit atomics: the mask in the high half, each class's
/// budget in the 16 bits of the low half at the class's bit ([`FrameClass::shift`]).
#[cfg(all(wz_data_send, target_has_atomic = "64"))]
impl LinkWords for u32 {
    type Words = core::sync::atomic::AtomicU64;

    #[inline(always)]
    fn settle(words: &Self::Words, budgets: [u16; 2], mask: u32) {
        let [best_effort, reliable] = budgets;
        words.store(
            (u64::from(mask) << 32) | (u64::from(reliable) << 16) | u64::from(best_effort),
            core::sync::atomic::Ordering::Relaxed,
        );
    }

    #[inline(always)]
    fn frame(words: &Self::Words, class: FrameClass) -> (usize, u32) {
        let word = words.load(core::sync::atomic::Ordering::Relaxed);
        (
            usize::from((word >> class.shift()) as u16),
            (word >> 32) as u32,
        )
    }
}

/// A word a class, at the class's place ([`FrameClass::index`]): its budget in bits 0-15 and in bits 16-23 the count of
/// the high bits the ring leaves clear. The form of a 64-bit ring, whose mask leaves no room for
/// the budgets, and of any ring where the target has no 64-bit atomics.
#[cfg(wz_data_send)]
macro_rules! cleared_bits_link_words {
    ($sn:ty) => {
        impl LinkWords for $sn {
            type Words = [core::sync::atomic::AtomicU32; 2];

            #[inline(always)]
            fn settle(words: &Self::Words, budgets: [u16; 2], mask: $sn) {
                for (word, budget) in words.iter().zip(budgets) {
                    word.store(
                        (mask.leading_zeros() << 16) | u32::from(budget),
                        core::sync::atomic::Ordering::Relaxed,
                    );
                }
            }

            #[inline(always)]
            fn frame(words: &Self::Words, class: FrameClass) -> (usize, $sn) {
                // Every place of a class is an index of the words: the lookup is total.
                words.get(class.index()).map_or((0, 0), |word| {
                    let word = word.load(core::sync::atomic::Ordering::Relaxed);
                    // The count of clear bits is below the width of the word: a mask is never 0.
                    (usize::from(word as u16), <$sn>::MAX >> (word >> 16))
                })
            }
        }
    };
}

#[cfg(all(wz_data_send, not(target_has_atomic = "64")))]
cleared_bits_link_words!(u32);
#[cfg(wz_data_send)]
cleared_bits_link_words!(u64);

#[cfg(wz_data_send)]
impl TxLimits {
    /// Limits not settled.
    fn new() -> Self {
        Self {
            words: Default::default(),
        }
    }

    /// Settle the link at `best_effort` and `reliable` bytes a frame of each class, its frames
    /// numbered on the ring `mask`. Called while the link's send gate is shut, before it opens.
    pub(crate) fn settle(&self, best_effort: usize, reliable: usize, mask: crate::sn::Sn) {
        debug_assert!(
            mask != 0 && (mask & mask.wrapping_add(1)) == 0,
            "a ring mask is every bit below its width"
        );
        let budget = |bytes: usize| u16::try_from(bytes).unwrap_or(u16::MAX);
        <crate::sn::Sn as LinkWords>::settle(
            &self.words,
            [budget(best_effort), budget(reliable)],
            mask,
        );
    }

    /// The `(budget, ring mask)` a frame of `class` is cut and numbered by, read by a send its
    /// link's gate let through.
    #[inline(always)]
    pub(crate) fn frame(&self, class: FrameClass) -> (usize, crate::sn::Sn) {
        <crate::sn::Sn as LinkWords>::frame(&self.words, class)
    }

    /// Settle every class as a group's `limits` frame it: a group has no handshake, so its
    /// limits are its own from the start.
    fn settle_group(&self, limits: &GroupTxLimits) {
        self.settle(limits.frame_budget, limits.frame_budget, limits.sn_mask);
    }
}

/// What a link keeps as a sender of shared memory ([`LinkTx::shm_handoff`]).
#[cfg(feature = "session-extshm")]
pub type ShmTxSlot = Option<alloc::sync::Arc<dyn crate::extshm::ShmTxHandoff>>;

#[cfg(feature = "session-extshm")]
impl<R: SessionRuntime> LinkTx<R> {
    /// The handoff this link keeps as a sender, `None` where its Open message declared none.
    pub fn shm_handoff(&self) -> ShmTxSlot {
        R::with_own_lock(&self.shm_tx, |slot| slot.clone())
    }

    /// Keep `tx` as this link's handoff, and hand back the one it kept, which the caller drops
    /// with no lock held: a handoff that drops gives its counters back.
    pub(crate) fn replace_shm_handoff(&self, tx: ShmTxSlot) -> ShmTxSlot {
        R::with_own_lock(&self.shm_tx, |slot| core::mem::replace(slot, tx))
    }
}

/// Whether the link in `place`, just placed, keeps frames before its session's policy says
/// whether it paces: one that keeps what its socket had no room for, the messages of its handshake
/// among them.
#[cfg(feature = "fragment-pacing")]
fn keeps_frames<R: SessionRuntime>(place: &R::LinkPlace) -> bool {
    R::hold_link(place)
        .is_some_and(|link| crate::link::BoxedLinkDriver::pace_fragments(&*link, None))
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
        // Past the link's place, what every send reads and writes is less than a line.
        const {
            assert!(
                core::mem::offset_of!(Self, facts)
                    <= core::mem::size_of::<R::LinkPlace>().saturating_add(40)
            );
        }
        let facts = crate::link_facts::PlacedFacts::placed_in(&place);
        #[cfg(feature = "fragment-pacing")]
        let paced = keeps_frames::<R>(&place);
        Self {
            place,
            facts,
            transport_available: crate::send_gate::SendGate::new(false),
            #[cfg(feature = "session-multicast")]
            refused: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            writer_only: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            #[cfg(feature = "fragment-pacing")]
            paced: <R::Flag as crate::runtime_cell::FlagCell>::new(paced),
            #[cfg(feature = "transport-keepalive")]
            transmitted: crate::transmitted::Transmitted::default(),
            #[cfg(feature = "transport-keepalive")]
            keep_alive_owed: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            #[cfg(feature = "transport-keepalive")]
            keep_alive_kept_out: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            #[cfg(feature = "carries-keep-alive-after-send")]
            sent_at: <R::Word as crate::runtime_cell::WordCell>::new(
                crate::session_actions::stamp_word(None),
            ),
            #[cfg(feature = "transport-compression")]
            compresses: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            #[cfg(feature = "transport-stats")]
            stats_slot: <R::Word as crate::runtime_cell::WordCell>::new(
                crate::stats_registry::LinkSlot::word_of(stats_slot),
            ),
            #[cfg(feature = "session-extshm")]
            shm_tx: R::own_lock(None),
            #[cfg(all(feature = "transport-tx-lend", not(wz_ring_place)))]
            batch_slots: core::array::from_fn(|_| LentRecord::new()),
            #[cfg(feature = "link-loss-count")]
            lost: <R::Word as crate::runtime_cell::WordCell>::new(0),
            #[cfg(feature = "link-loss-count")]
            lost_messages: <R::Word as crate::runtime_cell::WordCell>::new(0),
            #[cfg(feature = "link-loss-detail")]
            framed_data_lost: <R::Word as crate::runtime_cell::WordCell>::new(0),
            #[cfg(feature = "link-loss-count")]
            never_left: core::array::from_fn(|_| {
                <R::Word as crate::runtime_cell::WordCell>::new(0)
            }),
            #[cfg(feature = "link-loss-count")]
            nowhere: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            #[cfg(wz_data_send)]
            limits: TxLimits::new(),
        }
    }

    /// Whether a frame of `reliability` and `priority` this link took is its line speaking,
    /// which the keepalive reads (`TransportTx::told` marks it, a route that paces after
    /// the last send stamps it). A driver that writes inline spoke as it took the frame, so every
    /// frame it took is. A driver with a queue speaks later, when its writer gets to the frame, and
    /// says so itself ([`BoxedLinkDriver::ms_since_wire_write`], which `keepalive_wake_deadline`
    /// reads): only a control frame is, and a data frame waiting in the queue is not activity the
    /// peer can hear. A frame of a class the link carries apart
    /// ([`BoxedLinkDriver::carries_apart`]) is not: the peer leases that carriage on its own, the
    /// driver reports its writes per class, and a mark would hold the link's own keepalive back
    /// while its streams are silent. Nor is one that shows no loss of the peer's declarations, where
    /// the keep-alives tell of one (`FactWords::numbered_lane`): a line that speaks on another
    /// lane alone would keep them quiet for as long.
    #[cfg(feature = "transport-keepalive")]
    #[inline]
    pub(crate) fn speaks(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> bool {
        #[cfg(all(feature = "codec-frame", wz_data_send))]
        if crate::sn::GAPS_ARE_REACTED_TO {
            use crate::qos::Priority;
            if let Some(lane) = self.facts().numbered_lane() {
                return reliability == crate::reliability::Reliability::Reliable
                    && (lane == Priority::DEFAULT || priority == Priority::Control);
            }
        }
        #[cfg(feature = "link-wire-reports")]
        {
            let facts = self.facts();
            !facts.carries_apart(reliability)
                && (priority == crate::qos::Priority::Control || !facts.reports_wire_writes())
        }
        // Without `link-wire-reports` no driver has a queue or a carriage apart to report.
        #[cfg(not(feature = "link-wire-reports"))]
        {
            let _ = (reliability, priority);
            true
        }
    }

    /// Stamp the line as having spoken at the time the stamp `word` holds: the later of it and the
    /// stamp the line holds, so a sender that read the clock before another and stamps after it moves
    /// nothing back, and the word of no stamp moves nothing at all.
    #[cfg(feature = "carries-keep-alive-after-send")]
    fn stamp_sent(&self, word: u64) {
        use crate::runtime_cell::WordCell;
        use core::sync::atomic::Ordering;
        let mut seen = self.sent_at.load(Ordering::Acquire);
        while crate::session_actions::is_later(word, seen) {
            match self
                .sent_at
                .compare_exchange(seen, word, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return,
                Err(now) => seen = now,
            }
        }
    }

    /// The word of the line's last speech ([`Self::stamp_sent`]).
    #[cfg(feature = "carries-keep-alive-after-send")]
    pub(crate) fn sent_word(&self) -> u64 {
        crate::runtime_cell::WordCell::load(&self.sent_at, core::sync::atomic::Ordering::Acquire)
    }

    /// Take the keep-alive due by the line's speech a judge read in the word `read`
    /// ([`Self::sent_word`]), stamping the line at `now_ms` for the KeepAlive about to leave:
    /// `false`, and nothing written, when the line spoke since or another judge took it first, so
    /// two judges of one due send one KeepAlive.
    #[cfg(feature = "carries-keep-alive-after-send")]
    pub(crate) fn take_sent_due(&self, read: u64, now_ms: u64) -> bool {
        crate::runtime_cell::WordCell::compare_exchange(
            &self.sent_at,
            read,
            crate::session_actions::stamp_word(Some(now_ms)),
            core::sync::atomic::Ordering::AcqRel,
            core::sync::atomic::Ordering::Acquire,
        )
        .is_ok()
    }

    /// The frames the session handed this link that it did not write, its handshake's messages,
    /// KeepAlives and Close, which carry nothing of a message, apart: each write the driver
    /// answered dropped, whatever the cause (a writer gone, a frame past what one write holds, no
    /// buffer to write it in, a socket with no room, whose message may leave in a later one), and each
    /// frame a lend-only send gave up after it was encoded for the link; and each it answered sent and dropped unwritten, as a link that ends holding what
    /// its wire had not taken does (`Self::count_unwritten`). Kept across a reconnect's placement,
    /// as the link's place is. A word wide, so it does not wrap in any life a link has.
    #[cfg(feature = "link-loss-count")]
    pub fn lost_frames(&self) -> u64 {
        self.count_unwritten();
        crate::runtime_cell::WordCell::load(&self.lost, core::sync::atomic::Ordering::Relaxed)
    }

    /// The network messages sent for this link that did not reach the wire in the link's current
    /// life, whatever their senders were told: every message of a batch its send place gave up (a
    /// frame the link did not write among them) or its link answered sent and dropped unwritten, the
    /// one message of a chain of fragments once any of them was lost, and a message dropped for want of room before it entered a frame. Unlike
    /// [`Self::lost_frames`] it starts again at zero where a reconnect places the next link in
    /// this half's place (`Self::begin_life`).
    #[cfg(feature = "link-loss-count")]
    pub fn messages_lost_this_life(&self) -> u64 {
        self.count_unwritten();
        crate::runtime_cell::WordCell::load(
            &self.lost_messages,
            core::sync::atomic::Ordering::Relaxed,
        )
    }

    /// The data messages (a publication, a query, a reply, the final of a query's replies) lost in
    /// the link's current life after a frame had taken them: every data message of a batch its
    /// send place gave up or its link dropped unwritten, and the one message of a chain of fragments once any of them was lost,
    /// or once the chain was cut with some of it gone. Of [`Self::messages_lost_this_life`]'s it
    /// leaves out what was dropped for want of room, before a frame took any of it or with its own
    /// datagram given up, and every control message (a declaration, an interest).
    #[cfg(feature = "link-loss-detail")]
    pub fn framed_data_lost_this_life(&self) -> u64 {
        self.count_unwritten();
        crate::runtime_cell::WordCell::load(
            &self.framed_data_lost,
            core::sync::atomic::Ordering::Relaxed,
        )
    }

    /// Count `messages` more data messages lost after a frame took them
    /// ([`Self::framed_data_lost_this_life`]).
    #[cfg(all(feature = "link-loss-detail", wz_data_send))]
    pub(crate) fn count_framed_data_lost(&self, messages: u64) {
        crate::runtime_cell::WordCell::fetch_add(
            &self.framed_data_lost,
            messages,
            core::sync::atomic::Ordering::Relaxed,
        );
    }

    /// Count one frame more that this link did not write ([`Self::lost_frames`]).
    #[cfg(all(feature = "link-loss-count", any(wz_emits_bytes, wz_ring_place)))]
    pub(crate) fn count_lost_frame(&self) {
        crate::runtime_cell::WordCell::fetch_add(
            &self.lost,
            1,
            core::sync::atomic::Ordering::Relaxed,
        );
    }

    /// `took`, what became of a frame handed to this link, counted lost where the link did not take
    /// it, whatever that means for the link, unless it `carried` nothing of a message.
    #[cfg(any(wz_emits_bytes, wz_ring_place))]
    #[inline]
    fn lost_unless(&self, took: Took, carried: crate::link::Carried) -> Took {
        #[cfg(feature = "link-loss-count")]
        if took != Took::Sent && carried != crate::link::Carried::NONE {
            self.count_lost_frame();
        }
        #[cfg(not(feature = "link-loss-count"))]
        let _ = carried;
        took
    }

    /// Count `messages` more lost in this link's life ([`Self::messages_lost_this_life`]): what
    /// a data send tells, and the session of one it dropped before the link was asked.
    #[cfg(feature = "link-loss-count")]
    pub fn count_lost_messages(&self, messages: u64) {
        crate::runtime_cell::WordCell::fetch_add(
            &self.lost_messages,
            messages,
            core::sync::atomic::Ordering::Relaxed,
        );
    }

    /// Of the messages counted lost since the count stood at `before`
    /// ([`Self::messages_lost_this_life`]), `messages` a send of this half was refused are its
    /// session's to tell still, so they are no loss: each is counted once, where the session lets go
    /// of it ([`Self::sends_nowhere`]). Under the lock the send was made under.
    #[cfg(feature = "link-loss-count")]
    #[cold]
    pub fn owes_still(&self, before: u64, messages: u64) {
        let counted = self.messages_lost_this_life().saturating_sub(before);
        crate::runtime_cell::WordCell::fetch_sub(
            &self.lost_messages,
            messages.min(counted),
            core::sync::atomic::Ordering::Relaxed,
        );
    }

    /// Count `messages`, what a batch given up on this link lost. What a batch open as its link
    /// ended held was answered as sent, and is told as never left ([`Self::count_never_left`]), the one
    /// whose send gave it up among it where its sender was told it went before ([`Self::sends_told`]).
    #[cfg(all(feature = "link-loss-count", wz_data_send))]
    pub(crate) fn count_lost_batch(&self, messages: crate::send_place::LostMessages) {
        let own = if self.goes_nowhere() { 0 } else { messages.own };
        let answered = messages.all.saturating_sub(own);
        if self.transport_available.is_open() || answered == 0 {
            self.count_lost_messages(u64::from(messages.all));
        } else {
            self.count_lost_messages(u64::from(own));
            self.count_never_left(answered, messages.bytes as u64);
        }
        #[cfg(feature = "link-loss-detail")]
        self.count_framed_data_lost(u64::from(messages.framed_data));
    }

    /// Count lost what the link answered sent and dropped unwritten since this was last asked
    /// ([`BoxedLinkDriver::take_unwritten`](crate::link::BoxedLinkDriver::take_unwritten)): a link
    /// that ended with frames its wire had not taken, the messages of a put answered as sent among
    /// them. Asked by every read of the counts, and before the link is retired under this half,
    /// after which nothing is left to ask.
    #[cfg(feature = "link-loss-count")]
    pub fn count_unwritten(&self) {
        self.count_held_unwritten(false);
    }

    /// [`Self::count_unwritten`], and of a link its session has `given_up`, which stands maybe and has
    /// no step left to write what it holds.
    #[cfg(feature = "link-loss-count")]
    fn count_held_unwritten(&self, given_up: bool) {
        use crate::runtime_cell::WordCell;
        use core::sync::atomic::Ordering::Relaxed;

        let Some(driver) = self.hold() else {
            return;
        };
        let unwritten = crate::link::BoxedLinkDriver::take_unwritten(&*driver, given_up);
        if unwritten == crate::link::LostFrames::NONE {
            return;
        }
        WordCell::fetch_add(&self.lost, u64::from(unwritten.frames), Relaxed);
        self.count_never_left(unwritten.messages, unwritten.bytes);
        #[cfg(feature = "link-loss-detail")]
        WordCell::fetch_add(
            &self.framed_data_lost,
            u64::from(unwritten.framed_data),
            Relaxed,
        );
    }

    /// Count `messages` of `bytes` lost that were answered as sent and never left, for the link ended
    /// or its session let go of them: among the lost ones, and apart for the log to say as the link
    /// ends ([`Self::take_never_left`]).
    #[cfg(feature = "link-loss-count")]
    pub fn count_never_left(&self, messages: u32, bytes: u64) {
        use crate::runtime_cell::WordCell;
        use core::sync::atomic::Ordering::Relaxed;

        self.count_lost_messages(u64::from(messages));
        let [said, of] = &self.never_left;
        WordCell::fetch_add(said, u64::from(messages), Relaxed);
        WordCell::fetch_add(of, bytes, Relaxed);
    }

    /// What was counted as never left since this was last asked ([`Self::count_never_left`]), what
    /// the link dropped unwritten among it, and what of the rest its peer's host had not acknowledged as
    /// its close gave up on it.
    #[cfg(feature = "link-loss-count")]
    pub fn take_never_left(&self) -> crate::link::NeverLeft {
        use crate::runtime_cell::WordCell;
        use core::sync::atomic::Ordering::Relaxed;

        self.count_unwritten();
        let unacknowledged = (self.hold()).map_or(crate::link::Unacknowledged::NONE, |driver| {
            crate::link::BoxedLinkDriver::take_unacknowledged(&*driver)
        });
        let [messages, bytes] = self.never_left.each_ref().map(|word| {
            let counted = WordCell::load(word, Relaxed);
            WordCell::fetch_sub(word, counted, Relaxed);
            counted
        });
        crate::link::NeverLeft {
            messages: u32::try_from(messages).unwrap_or(u32::MAX),
            bytes,
            unacknowledged,
        }
    }

    /// Run `sends`, what its session holds still for this half's link, which ended or which the
    /// session gives up on: each message sent in it is answered as sent and counted as never left
    /// ([`Self::count_never_left`]), as it would have been written, and none reaches the link. What the
    /// link was handed before and holds unwritten is counted so too, that of a link which may stand where
    /// its session has `given_up` on it: the caller holds the link's send place then, so no other thread
    /// sends in it. The link's send gate is closed from here on.
    #[cfg(feature = "link-loss-count")]
    pub fn sends_nowhere(&self, given_up: bool, sends: impl FnOnce()) {
        use crate::runtime_cell::FlagCell;
        use core::sync::atomic::Ordering::Relaxed;

        self.transport_available.close();
        FlagCell::store(&self.nowhere, true, Relaxed);
        self.count_held_unwritten(given_up);
        sends();
        FlagCell::store(&self.nowhere, false, Relaxed);
    }

    /// Run `send`, of a message its session held for this half's link and told its maker went: sent as
    /// any is while the link stands, and otherwise answered as sent and counted as never left
    /// ([`Self::count_never_left`]), as the end of the link counts those it finds held. The caller holds
    /// the link's send place, so no other thread sends in it.
    #[cfg(feature = "link-loss-count")]
    pub fn sends_told<T>(&self, send: impl FnOnce() -> T) -> T {
        use crate::runtime_cell::FlagCell;
        use core::sync::atomic::Ordering::Relaxed;

        let before = FlagCell::load(&self.nowhere, Relaxed);
        FlagCell::store(&self.nowhere, true, Relaxed);
        let sent = send();
        FlagCell::store(&self.nowhere, before, Relaxed);
        sent
    }

    /// Whether a message its link cannot take now goes nowhere ([`Self::sends_nowhere`],
    /// [`Self::sends_told`]), rather than being refused its sender.
    #[cfg(all(feature = "link-loss-count", wz_data_send))]
    pub(crate) fn goes_nowhere(&self) -> bool {
        use crate::runtime_cell::FlagCell;
        FlagCell::load(&self.nowhere, core::sync::atomic::Ordering::Relaxed)
    }

    /// A new life of the link in this half's place: its lost messages start again at zero.
    #[cfg(feature = "link-loss-count")]
    pub(crate) fn begin_life(&self) {
        crate::runtime_cell::WordCell::store(
            &self.lost_messages,
            0,
            core::sync::atomic::Ordering::Relaxed,
        );
        #[cfg(feature = "link-loss-detail")]
        crate::runtime_cell::WordCell::store(
            &self.framed_data_lost,
            0,
            core::sync::atomic::Ordering::Relaxed,
        );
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

    /// Whether a message the calling thread sends on the link waits for the program's next step
    /// ([`crate::link::BoxedLinkDriver::left_to_step`]): one load of the link's facts where no
    /// program steps it.
    #[cfg(all(feature = "app-link", feature = "transport-batching"))]
    #[inline]
    pub(crate) fn left_to_step(&self) -> bool {
        self.facts().is_stepped()
            && self
                .hold()
                .is_some_and(|link| crate::link::BoxedLinkDriver::left_to_step(&*link))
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

    /// Write the link's slot, `None` for none: one store of its word. Its readers are a link
    /// joining a session's aggregate (`SessionLinkActions::add_link`), which reopens the link in the
    /// aggregate's partition, and a link to a group, reopened under the group's labels
    /// (`SessionLinkActions::count_link_as`).
    #[cfg(all(
        feature = "transport-stats",
        feature = "storage-profile",
        feature = "session-unicast",
        any(feature = "session-multicast", feature = "transport-multilink")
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
        #[cfg(feature = "fragment-pacing")]
        self.set_paced(keeps_frames::<R>(&self.place));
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

    /// Whether the link keeps frames it writes by the time its session tells it: what the link
    /// answered where it was placed, and again, by the session's policy, where it was established
    /// ([`crate::link::BoxedLinkDriver::pace_fragments`]).
    #[cfg(feature = "fragment-pacing")]
    #[inline]
    pub fn is_paced(&self) -> bool {
        crate::runtime_cell::FlagCell::load(&self.paced, core::sync::atomic::Ordering::Acquire)
    }

    /// Note whether the link in this half's place keeps frames it writes by the time it is told.
    #[cfg(feature = "fragment-pacing")]
    pub(crate) fn set_paced(&self, paced: bool) {
        crate::runtime_cell::FlagCell::store(
            &self.paced,
            paced,
            core::sync::atomic::Ordering::Release,
        );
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
            wz_data_send,
            feature = "transport-batching"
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
#[cfg(all(feature = "transport-tx-lend", not(wz_ring_place)))]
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
#[cfg(all(feature = "transport-tx-lend", not(wz_ring_place)))]
pub(crate) struct LentRecord<W: crate::runtime_cell::WordCell> {
    slot: W,
}

#[cfg(all(feature = "transport-tx-lend", not(wz_ring_place)))]
impl<W: crate::runtime_cell::WordCell> LentRecord<W> {
    fn new() -> Self {
        Self { slot: W::new(0) }
    }

    /// The word that names `slot` as held: read where a slot is recorded (`Self::hold`) or
    /// compared (`Self::holds`).
    #[cfg(wz_data_send)]
    fn word_of(slot: crate::link::TxSlot) -> u64 {
        u64::from(slot.0) + 1
    }

    /// Record `slot` as held for the conduit: the open of a batch frame in a lent slot, which
    /// exists where a data send does.
    #[cfg(wz_data_send)]
    fn hold(&self, slot: crate::link::TxSlot) {
        self.slot
            .store(Self::word_of(slot), core::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the link holds a slot for the conduit. Read by the send of a link's open batches
    /// alone, which exists where a data send opens windows.
    #[cfg(all(feature = "transport-batching", wz_data_send))]
    pub(crate) fn is_held(&self) -> bool {
        self.slot.load(core::sync::atomic::Ordering::Relaxed) != 0
    }

    /// Whether the link holds exactly `slot` for the conduit.
    #[cfg(all(feature = "transport-tx-lend", wz_data_send))]
    pub(crate) fn holds(&self, slot: crate::link::TxSlot) -> bool {
        self.slot.load(core::sync::atomic::Ordering::Relaxed) == Self::word_of(slot)
    }

    /// Clear the record, with the slot it held.
    pub(crate) fn take(&self) -> Option<crate::link::TxSlot> {
        // The word is a `u32` name plus one, so the name fits.
        let held = self
            .slot
            .load(core::sync::atomic::Ordering::Relaxed)
            .checked_sub(1)?;
        self.slot.store(0, core::sync::atomic::Ordering::Relaxed);
        Some(crate::link::TxSlot(held as u32))
    }
}

/// What a send place makes of what a link made of a frame handed to it ([`TransportTx::told`]):
/// sent, lost to the link, or given up as one the place found no room for. A build with no route that
/// gives one up (`wz_room_let_go`) has an answer of two, as whether the link took the frame is.
#[cfg(any(wz_emits_bytes, wz_ring_place))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Took {
    /// The link took the frame.
    Sent,
    /// The link did not, and the frame is lost to it.
    Lost,
    /// A frame its link let go for want of room ([`RouteGroup::gives_up`]).
    #[cfg(wz_room_let_go)]
    GivenUp,
}

#[cfg(any(wz_data_send, wz_ring_place))]
impl Took {
    /// The answer as the place's offer of the frame.
    #[inline(always)]
    pub(crate) const fn offer(self) -> crate::send_place::PlaceOffer {
        match self {
            Self::Sent => crate::send_place::PlaceOffer::Sent,
            Self::Lost => crate::send_place::PlaceOffer::Failed,
            #[cfg(wz_room_let_go)]
            Self::GivenUp => crate::send_place::PlaceOffer::NoRoom,
        }
    }
}

/// What a route's frames are to a group: none of a group's (a unicast session's, the default), a
/// group's sent by its own drive ([`Self::GROUP`]), or a group's message dispatched under its own
/// place alone, whose link waits for its room in place whatever the runtime's links do
/// (`DispatchStage::of_group`, [`Self::of_message`]). A group's send place gives up a frame its
/// link let go for want of room, as one it found no room for (`send_place::PlaceOffer::NoRoom`),
/// which the push that sent it answers congested and its sender counts, and the place charges each
/// other message of it: a group's send never closes for room. A unicast session's place gives it up
/// so too over a host's sockets (`wz_unicast_lets_go`), but where each send ends in its call
/// (`SessionRuntime::SENDS_END_IN_CALL`): there the frame is lost to its link, its loss settled by
/// its session. A build that sends to no group holds nothing here; one whose routes hand no frame to
/// a link or a ring's record has no reading of it, nor a route this.
#[cfg(any(wz_emits_bytes, wz_ring_place))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct RouteGroup {
    #[cfg(feature = "session-multicast")]
    of: GroupWay,
}

/// The ways a group's frames go out ([`RouteGroup`]); the numbers are the route's one byte, a
/// group's message made of whether it is one.
#[cfg(all(feature = "session-multicast", any(wz_emits_bytes, wz_ring_place)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
enum GroupWay {
    #[default]
    Not = 0,
    #[cfg(all(feature = "session-unicast", feature = "alloc", wz_data_send))]
    InPlace = 1,
    AtOnce = 2,
    #[cfg(all(feature = "session-unicast", feature = "alloc", wz_data_send))]
    Tried = 3,
}

#[cfg(any(wz_emits_bytes, wz_ring_place))]
impl RouteGroup {
    /// A group's route, its sends made by its own drive; one that is nothing to a group in a
    /// build that sends to none.
    pub(crate) const GROUP: Self = Self {
        #[cfg(feature = "session-multicast")]
        of: GroupWay::AtOnce,
    };

    /// The route of a message dispatched as a group's where `group`, else a unicast session's, which
    /// `tries` for its room and is offered again where there was none: a unicast session's dispatch is
    /// its one caller.
    #[cfg(all(
        feature = "session-multicast",
        feature = "session-unicast",
        feature = "alloc",
        wz_data_send
    ))]
    pub(crate) const fn of_message(group: bool, tries: bool) -> Self {
        Self {
            of: match (group, tries) {
                (true, false) => GroupWay::InPlace,
                (true, true) => GroupWay::Tried,
                (false, _) => GroupWay::Not,
            },
        }
    }

    /// Whether the route's send places give up, as one they found no room for, a frame their link
    /// let go for `cause`, in a session whose sends end in their call or not (`ends_in_call`): a
    /// group's do for want of room, and where its host refused the one datagram, whose message its
    /// sender then owes. A message offered again until there is room is lost where its host refused
    /// it, since no wait has the host take it. A unicast session's do for want of room alone, its
    /// message offered again within its wait, where its sends do not end in their call.
    #[cfg(any(wz_emits_bytes, wz_ring_place))]
    #[inline(always)]
    pub(crate) const fn gives_up(
        self,
        cause: crate::link::LinkDropCause,
        ends_in_call: bool,
    ) -> bool {
        use crate::link::LinkDropCause;
        let unicast =
            cfg!(wz_unicast_lets_go) && !ends_in_call && matches!(cause, LinkDropCause::NoRoom);
        #[cfg(feature = "session-multicast")]
        {
            match self.of {
                GroupWay::Not => unicast,
                #[cfg(all(feature = "session-unicast", feature = "alloc", wz_data_send))]
                GroupWay::Tried => matches!(cause, LinkDropCause::NoRoom),
                _ => matches!(cause, LinkDropCause::NoRoom | LinkDropCause::Refused),
            }
        }
        #[cfg(not(feature = "session-multicast"))]
        {
            unicast
        }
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
    /// What the route's frames are to a group, if anything ([`RouteGroup`]).
    #[cfg(any(wz_emits_bytes, wz_ring_place))]
    pub(crate) group: RouteGroup,
    /// What a link that paces its fragments is told the time by, and the state whose due its
    /// next fragment is held in: a unicast session's, whose own link is established as one that
    /// paces; `None` for every other route.
    #[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
    pub pacing: Option<RoutePacing<'a, R>>,
    /// The session's clock, which each frame handed to a link stamps that link's last send with
    /// where the session may pace its keep-alives after it (`keep-alive-pace`); `None` for a
    /// route whose keep-alive is kept elsewhere (a group's).
    #[cfg(feature = "carries-keep-alive-after-send")]
    pub clock: Option<SendClock<'a>>,
    /// The link one message's frames leave by, chosen once for the message where its frame is
    /// written ([`Self::push`]); `None` on every route a frame of no one message is written
    /// by (a flush, a drain), which chooses each frame's link as it hands it over.
    #[cfg(all(
        feature = "transport-multilink",
        feature = "session-unicast",
        any(
            all(
                not(feature = "tx-lend-only"),
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            wz_data_send
        )
    ))]
    pub(crate) chosen: Option<ChosenLink<'a, R>>,
}

/// The link [`TxRoute::select_link`] chose for the frames of one reliability and priority:
/// one of an aggregated session's set, or `None` for the route's own link, which a session
/// whose set is empty sends by.
#[cfg(all(
    feature = "transport-multilink",
    feature = "session-unicast",
    any(
        all(
            not(feature = "tx-lend-only"),
            any(feature = "codec-init-body", feature = "codec-open-body"),
            any(feature = "session-unicast-open", feature = "session-unicast-accept")
        ),
        wz_data_send
    )
))]
pub(crate) struct ChosenLink<'a, R: SessionRuntime> {
    /// The channel the link was chosen for.
    pub(crate) reliability: crate::reliability::Reliability,
    /// The conduit the link was chosen for.
    pub(crate) priority: crate::qos::Priority,
    /// The link chosen, `None` for the route's own.
    pub(crate) link: Option<&'a LinkTx<R>>,
}

#[cfg(all(
    feature = "transport-multilink",
    feature = "session-unicast",
    any(
        all(
            not(feature = "tx-lend-only"),
            any(feature = "codec-init-body", feature = "codec-open-body"),
            any(feature = "session-unicast-open", feature = "session-unicast-accept")
        ),
        wz_data_send
    )
))]
impl<R: SessionRuntime> Clone for ChosenLink<'_, R> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(all(
    feature = "transport-multilink",
    feature = "session-unicast",
    any(
        all(
            not(feature = "tx-lend-only"),
            any(feature = "codec-init-body", feature = "codec-open-body"),
            any(feature = "session-unicast-open", feature = "session-unicast-accept")
        ),
        wz_data_send
    )
))]
impl<R: SessionRuntime> Copy for ChosenLink<'_, R> {}

// How many times this thread's routes chose a link (`TxRoute::select_link`): what a test of a
// send holds to one choice a message reads.
#[cfg(all(
    test,
    feature = "transport-multilink",
    feature = "session-unicast",
    any(
        all(
            not(feature = "tx-lend-only"),
            any(feature = "codec-init-body", feature = "codec-open-body"),
            any(feature = "session-unicast-open", feature = "session-unicast-accept")
        ),
        wz_data_send
    )
))]
std::thread_local! {
    pub(crate) static LINKS_CHOSEN: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

#[cfg(all(
    feature = "transport-multilink",
    feature = "session-unicast",
    any(
        all(
            not(feature = "tx-lend-only"),
            any(feature = "codec-init-body", feature = "codec-open-body"),
            any(feature = "session-unicast-open", feature = "session-unicast-accept")
        ),
        wz_data_send
    )
))]
impl<'a, R: SessionRuntime> TxRoute<'a, R> {
    /// The link chosen for the message this route writes, where a frame of `reliability` and
    /// `priority` is one of its frames: `Some(None)` for the route's own link. `None` where the
    /// route chose for no message, or for another channel than this frame's, whose link is
    /// chosen as it is handed over. A build without the per-priority conduits chooses by the
    /// reliability alone ([`Self::select_link`]), so the priority is not compared there.
    #[inline]
    fn chosen_for(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> Option<Option<&'a LinkTx<R>>> {
        let chosen = self.chosen?;
        #[cfg(feature = "transport-qos")]
        if chosen.priority != priority {
            return None;
        }
        #[cfg(not(feature = "transport-qos"))]
        let _ = (priority, chosen.priority);
        (chosen.reliability == reliability).then_some(chosen.link)
    }

    /// This route, the frames of `chosen`'s channel handed to the link chosen for them.
    #[cfg(wz_data_send)]
    pub(crate) fn choosing<'p>(&'p self, chosen: ChosenLink<'p, R>) -> TxRoute<'p, R> {
        TxRoute {
            tx: self.tx,
            own: self.own,
            links: self.links,
            #[cfg(any(wz_emits_bytes, wz_ring_place))]
            group: self.group,
            #[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
            pacing: self.pacing,
            #[cfg(feature = "carries-keep-alive-after-send")]
            clock: self.clock,
            chosen: Some(chosen),
        }
    }
}

crate::thin_fn! {
    /// The reading a send stamps its link's line with: the session's monotonic clock now, in
    /// milliseconds, as a receipt stamps the peer heard.
    pub struct SendClock: Fn() -> u64;
}

/// The session's clock and its link's state, as a route tells a link that paces its fragments
/// the time ([`crate::link::BoxedLinkDriver::pace_to`]) and holds the due of what it keeps.
#[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
pub struct RoutePacing<'a, R: SessionRuntime> {
    /// The session's clock.
    pub clock: crate::fragment_pacing::PaceClock<'a>,
    /// The state of the route's own link, whose due word the link's next due is brought to.
    pub state: &'a crate::session_actions::LinkState<R>,
}

#[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
impl<R: SessionRuntime> Clone for RoutePacing<'_, R> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
impl<R: SessionRuntime> Copy for RoutePacing<'_, R> {}

impl<R: SessionRuntime> TxRoute<'_, R> {
    /// Hand a frame to `link` by this route ([`TransportTx::emit_on_link`]), and stamp the link's
    /// last send with one it took ([`Self::stamp_taken`]).
    #[cfg(wz_emits_bytes)]
    #[inline]
    pub(crate) fn emit(
        &self,
        link: &LinkTx<R>,
        bytes: &[u8],
        lent: Option<&mut dyn LentFrame>,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        hand: Handover,
    ) -> Option<Took> {
        #[cfg(feature = "carries-keep-alive-after-send")]
        let leaves = self.send_time(link, reliability, priority);
        let took =
            (self.tx).emit_on_link(link, bytes, lent, reliability, priority, hand, self.group);
        #[cfg(feature = "carries-keep-alive-after-send")]
        Self::stamp_taken(link, took, leaves);
        took
    }

    /// The time of a frame about to be handed to `link`, as the word of a stamp: the word of none
    /// where the route keeps no clock (`keep-alive-pace`'s `after-last-send`) or the frame is not
    /// the line speaking ([`LinkTx::speaks`]). Read ahead of the hand-over: one read behind it is
    /// later than the frame by however long the thread was kept from running, and a session silent
    /// past its lease by then would take itself for heard.
    #[cfg(all(
        feature = "carries-keep-alive-after-send",
        any(wz_emits_bytes, wz_ring_place)
    ))]
    #[inline]
    fn send_time(
        &self,
        link: &LinkTx<R>,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> u64 {
        use crate::session_actions::{clock_word, stamp_word};
        match self.clock {
            Some(clock) if link.speaks(reliability, priority) => clock_word(clock.call()),
            _ => {
                core::hint::cold_path();
                stamp_word(None)
            }
        }
    }

    /// Stamp `link`'s last send with the time `leaves` ([`Self::send_time`]) where the link
    /// `took` the frame: upstream starts its keep-alive anew behind a write that ended well
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `keep_alive_tracker.reset();`).
    #[cfg(all(
        feature = "carries-keep-alive-after-send",
        any(wz_emits_bytes, wz_ring_place)
    ))]
    #[inline]
    fn stamp_taken(link: &LinkTx<R>, took: Option<Took>, leaves: u64) {
        if took == Some(Took::Sent) {
            link.stamp_sent(leaves);
        }
    }

    /// Tell `driver`, the held driver of `link`, the time, where the route paces and the link
    /// paces its fragments: what it keeps and has come due is written first, and what is handed to
    /// it or asked of it next is judged at that time.
    #[cfg(all(
        feature = "fragment-pacing",
        feature = "session-unicast",
        any(
            wz_data_send,
            all(
                feature = "session-unicast",
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            all(
                feature = "session-unicast",
                any(feature = "transport-keepalive", feature = "codec-close")
            )
        )
    ))]
    pub(crate) fn tell_time<D: crate::link::BoxedLinkDriver + ?Sized>(
        &self,
        link: &LinkTx<R>,
        driver: &D,
    ) {
        if let Some(pacing) = self.pacing.filter(|_| link.is_paced()) {
            driver.pace_to(pacing.clock.call());
        }
    }

    /// [`Self::tell_time`] of the route's own link, held for the call: what a batch handed over
    /// as bytes is preceded by.
    #[cfg(all(
        feature = "fragment-pacing",
        feature = "session-unicast",
        any(
            all(
                not(feature = "tx-lend-only"),
                any(
                    wz_data_send,
                    all(
                        feature = "session-unicast",
                        any(feature = "codec-init-body", feature = "codec-open-body"),
                        any(feature = "session-unicast-open", feature = "session-unicast-accept")
                    )
                )
            ),
            all(
                feature = "session-unicast",
                any(feature = "transport-keepalive", feature = "codec-close")
            )
        )
    ))]
    pub(crate) fn tell_own_time(&self) {
        if self.pacing.is_some() && self.own.is_paced() {
            if let Some(driver) = self.own.hold() {
                self.tell_time(self.own, &*driver);
            }
        }
    }

    /// [`Self::hold_paced_due`] of the route's own link, held for the call.
    #[cfg(all(
        feature = "fragment-pacing",
        feature = "session-unicast",
        any(
            all(
                not(feature = "tx-lend-only"),
                any(
                    wz_data_send,
                    all(
                        feature = "session-unicast",
                        any(feature = "codec-init-body", feature = "codec-open-body"),
                        any(feature = "session-unicast-open", feature = "session-unicast-accept")
                    )
                )
            ),
            all(
                feature = "session-unicast",
                any(feature = "transport-keepalive", feature = "codec-close")
            )
        )
    ))]
    pub(crate) fn hold_own_paced_due(&self) {
        if self.pacing.is_some() && self.own.is_paced() {
            if let Some(driver) = self.own.hold() {
                self.hold_paced_due(self.own, &*driver);
            }
        }
    }

    /// Bring the route's link's due to when the first frame `driver`, the held driver of
    /// `link`, keeps for its pacing is due: a frame a send left waiting is written at that due by
    /// whoever drives the link, whose wait may have been read before it.
    #[cfg(all(
        feature = "fragment-pacing",
        feature = "session-unicast",
        any(
            wz_data_send,
            all(
                feature = "session-unicast",
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            all(
                feature = "session-unicast",
                any(feature = "transport-keepalive", feature = "codec-close")
            )
        )
    ))]
    pub(crate) fn hold_paced_due<D: crate::link::BoxedLinkDriver + ?Sized>(
        &self,
        link: &LinkTx<R>,
        driver: &D,
    ) {
        if let Some(pacing) = self.pacing.filter(|_| link.is_paced()) {
            if let Some(due_us) = driver.paced_due_us() {
                pacing.state.lower_due(due_us.div_ceil(1_000));
            }
        }
    }

    /// Reliability-routed link selection — the wz mirror of zenoh's per-channel
    /// `select` (`unicast/universal/tx.rs`): pick, among the ALIVE links of the
    /// aggregation set, the one preferring `reliability`'s channel; failing that,
    /// the first alive link (homogeneous / failover). `None` when the set is
    /// EMPTY (a single-link, non-aggregating session — [`Self::send_wire`] then
    /// uses `self.own`) OR when every link is dead (the send then falls through
    /// to `self.own`, whose F2 gate rejects it typed). Reads each link's
    /// `transport_available` (liveness) + its reliability class
    /// (`LinkState::reliability`) with no lock of that link's.
    ///
    /// R311y205 (slice-1 MF-E) — gated on the EXACT codec union of its sole caller
    /// [`Self::send_wire`]: codec-close + transport-keepalive are EXCLUDED (those
    /// TX paths route through `send_unframed`, not `send_wire`, so a build
    /// with ONLY codec-close / transport-keepalive has no `select_link` caller and
    /// must not carry the dead seam — the same cfg-skew class run-ci caught for
    /// `send_wire`). It names `Reliability` (codec-union-gated import), so a
    /// `transport-multilink`-only build with no data-send codec omits it too. An
    /// establishment codec reaches it through `send_wire` alone, so only where
    /// `send_wire` takes one: with a role that sends it and the byte door.
    #[cfg(all(
        feature = "transport-multilink",
        feature = "session-unicast",
        any(
            all(
                not(feature = "tx-lend-only"),
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            wz_data_send
        )
    ))]
    pub(crate) fn select_link(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> Option<R::Shared<crate::session_actions::LinkState<R>>> {
        #[cfg(test)]
        LINKS_CHOSEN.with(|chosen| chosen.set(chosen.get().wrapping_add(1)));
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
            if let Some(band) = l.class.band() {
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

    /// R311kw — the one wire-emit seam: forward to the link driver and mark the link's line as
    /// spoken in its keepalive tick by a frame it took. Every production TX path routes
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
    /// Handed over as `hand` says: whether the link wrote the frame, or `None` where one
    /// offered ([`Handover::Offered`]) was not begun ([`TransportTx::emit_on_link`]).
    ///
    /// cfg = the union of the routed emit bodies (the `Reliability`
    /// import union above): the handshake / close encoders, the
    /// frame_encode consumer-plane union, whose send places flush their
    /// batches through it. A build with no active wire-emit body must
    /// not carry the dead seam (CI denies warnings on the minimal MCU
    /// lanes).
    // R311y205 — codec-close / transport-keepalive are NOT in this union: the
    // close + keepalive + link-close TX paths route through
    // [`Self::send_unframed`] (per-link control, not reliability-routed),
    // so a build that enables ONLY codec-close / transport-keepalive (e.g. a
    // bare `transport-multicast` MCU lane) has no `send_wire` caller and must
    // not compile the dead seam. `emit_on_link` keeps the full union (both
    // send_wire and send_unframed funnel through it).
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
    // keep-alive, a one-byte constant, through `send_unframed`).
    #[cfg(all(
        not(feature = "tx-lend-only"),
        any(
            all(
                feature = "session-unicast",
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            wz_data_send
        )
    ))]
    pub(crate) fn send_wire(
        &self,
        bytes: &[u8],
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        hand: Handover,
    ) -> Option<Took> {
        // R311y205 (transport-multilink IMPL-2b-iii) — reliability-routed data
        // send: an AGGREGATING session (`select_link` -> Some) emits on the
        // reliability-pref link (else first alive = failover) from the shared
        // link set — the wz mirror of zenoh's per-channel `select`; a SINGLE-link
        // session (empty set -> None) and every NON-feature build emit on this
        // route's own link, byte-identical to today. Keepalive / close
        // are per-link and bypass routing ([`Self::send_unframed`]).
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
        match self.chosen_for(reliability, priority) {
            Some(Some(link)) => return self.emit(link, bytes, None, reliability, priority, hand),
            Some(None) => {}
            None => {
                if let Some(target) = self.select_link(reliability, priority) {
                    return self.emit(&target.tx, bytes, None, reliability, priority, hand);
                }
            }
        }
        #[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
        self.tell_own_time();
        let sent = self.emit(self.own, bytes, None, reliability, priority, hand);
        #[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
        self.hold_own_paced_due();
        sent
    }

    /// Write into `on` the number each conduit and channel takes next in the ring of `sn_mask`:
    /// what a JOIN sent next advertises. Each conduit is read under its lock, after the frame a
    /// batch window holds open there is handed to the link, one the link has no room for keeping the
    /// number stated, and the link is then told that what it
    /// holds leaves before the Control message handed to it next, which the JOIN is. So no frame
    /// the JOIN can pass carries a number below what it advertises.
    pub(crate) fn advertise(
        &self,
        sn_mask: crate::sn::Sn,
        on: &mut crate::sn::MulticastTxConduits,
    ) {
        for wire in 0..Priority::NUM {
            let priority = Priority::from_wire(wire as u8);
            self.tx
                .conduits
                .with_conduit(priority, |batch: &mut BatchTx| {
                    #[cfg(feature = "transport-batching")]
                    let _ = self.flush_conduit(priority, batch, &mut BatchWait::keep());
                    for reliable in [true, false] {
                        let next = batch.numbers().count(priority, reliable);
                        on.set_next(priority, reliable, next & sn_mask);
                    }
                });
        }
        if let Some(driver) = self.own.hold() {
            crate::link::BoxedLinkDriver::tx_fence(&*driver);
        }
    }

    /// Lay `join`, a JOIN that states what [`Self::advertise`] read, ahead of the next message pushed on
    /// `priority`'s conduit and the channel of `class`, in one datagram with it
    /// (`SendPlace::lay_ahead`): whether it lies there. Under a hold of the conduit of its own, as its
    /// sender holds the group's sends from the read of the numbers to that message's own.
    #[cfg(wz_lays_ahead)]
    pub(crate) fn lay_ahead(&self, priority: Priority, class: FrameClass, join: &[u8]) -> bool {
        let (budget, ring) = self.own.limits.frame(class);
        (self.tx.conduits).with_conduit(priority, |batch: &mut BatchTx| {
            let place = &mut batch.place;
            place.frame_by(budget, ring);
            let wire = LinkWire::new(self);
            place.lay_ahead(&wire, priority, class.is_reliable(), join)
        })
    }

    /// Whether nothing of a message stands open in `priority`'s conduit, nor a window its sender says
    /// again whole: where one does, a JOIN ahead of the next message would part the two. The sender of
    /// such a window has its first message go behind one (`begins`), where it refuses none yet.
    #[cfg(wz_lays_ahead)]
    pub(crate) fn lays_ahead(&self, priority: Priority, begins: bool) -> bool {
        #[cfg(wz_told_window)]
        {
            let bars = if begins { TOLD_REFUSED } else { WINDOW_TOLD };
            if self.tx.conduits.windows() & bars != 0 {
                return false;
            }
        }
        #[cfg(not(wz_told_window))]
        let _ = begins;
        (self.tx.conduits).with_conduit(priority, |batch: &mut BatchTx| batch.place.is_empty())
    }

    /// Take back from `priority`'s conduit what [`Self::lay_ahead`] laid, where no message took it.
    #[cfg(wz_lays_ahead)]
    pub(crate) fn take_back_ahead(&self, priority: Priority) {
        (self.tx.conduits).with_conduit(priority, |batch: &mut BatchTx| {
            batch.place.take_back_ahead(&LinkWire::new(self));
        });
    }

    /// Send `bytes`, a transport message of this link that no frame carries, on this binding's
    /// own link: a link's own message goes through the link's door, data through the conduits'
    /// send places. A KeepAlive and a Close speak for their link (zenoh keepalives each link on its
    /// own timer; a link-only close targets that link), so neither takes the link a conduit
    /// routes to, and neither takes a conduit's lock: a sender may hold one while it waits for
    /// room, and the KeepAlive is what the peer's lease judges. A caller that drains the open
    /// batches first drains them through their places (`TxRoute::drain_conduits`). Whether the
    /// link took it.
    #[cfg(all(
        feature = "session-unicast",
        any(feature = "transport-keepalive", feature = "codec-close")
    ))]
    pub(crate) fn send_unframed(&self, bytes: &[u8], message: Unframed) -> bool {
        let (reliability, priority) = match message {
            #[cfg(feature = "transport-keepalive")]
            Unframed::KeepAlive(class) => (class, crate::qos::Priority::Control),
            #[cfg(feature = "codec-close")]
            Unframed::Close => (
                crate::reliability::Reliability::Reliable,
                crate::qos::Priority::Background,
            ),
            #[cfg(all(feature = "codec-close", feature = "transport-keepalive"))]
            Unframed::CloseAtOnce => (
                crate::reliability::Reliability::Reliable,
                crate::qos::Priority::Control,
            ),
        };
        // Where the link lends its ring's record for every frame, its own messages are written in
        // that record and committed from it as every frame is, as zenoh-pico encodes each transport
        // message into its one write buffer and sends it from there
        // (`vendor/zenoh-pico/src/transport/common/tx.c` @
        // `static z_result_t _z_transport_tx_send_t_msg_inner(`). Not where the link paces its
        // fragments, which writes what it kept before a Close, nor where a Close the record has no
        // room for is kept by the link for its close (`carries-close-tells-peers`).
        #[cfg(all(
            wz_ring_place,
            any(feature = "codec-init-body", feature = "codec-open-body"),
            any(feature = "session-unicast-open", feature = "session-unicast-accept"),
            not(feature = "fragment-pacing"),
            not(feature = "carries-close-tells-peers")
        ))]
        {
            let write = lent_write(|room: &mut [u8]| {
                let to = room
                    .get_mut(..bytes.len())
                    .ok_or(sce_forge_runtime::codec::CodecError::BufferOverflow)?;
                to.copy_from_slice(bytes);
                Ok(bytes.len())
            });
            matches!(
                self.send_lent_on(self.own, reliability, priority, bytes.len(), &write),
                Lend::Sent
            )
        }
        #[cfg(not(all(
            wz_ring_place,
            any(feature = "codec-init-body", feature = "codec-open-body"),
            any(feature = "session-unicast-open", feature = "session-unicast-accept"),
            not(feature = "fragment-pacing"),
            not(feature = "carries-close-tells-peers")
        )))]
        {
            let hand = match message {
                #[cfg(feature = "transport-keepalive")]
                Unframed::KeepAlive(_) => Handover::Urgent,
                #[cfg(feature = "codec-close")]
                Unframed::Close => Handover::Last,
                #[cfg(all(feature = "codec-close", feature = "transport-keepalive"))]
                Unframed::CloseAtOnce => Handover::LastAtOnce,
            };
            #[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
            self.tell_own_time();
            let sent = self.emit(self.own, bytes, None, reliability, priority, hand);
            #[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
            self.hold_own_paced_due();
            sent == Some(Took::Sent)
        }
    }

    /// R2923 — run `f` on the link a `(reliability, priority)` conduit's frames
    /// are written to: the one [`Self::send_wire`] routes them to, so a
    /// question asked of it (is there room, count this message) is asked of
    /// the link the frame will actually take. An aggregating session picks it
    /// from its link set; a single-link session and every non-multilink build
    /// has only its own link.
    #[cfg(wz_data_send)]
    pub(crate) fn with_conduit_link<O>(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        f: impl FnOnce(&LinkTx<R>) -> O,
    ) -> O {
        #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
        match self.chosen_for(reliability, priority) {
            Some(Some(link)) => return f(link),
            Some(None) => {}
            None => {
                if let Some(target) = self.select_link(reliability, priority) {
                    return f(&target.tx);
                }
            }
        }
        #[cfg(not(all(feature = "transport-multilink", feature = "session-unicast")))]
        let _ = (reliability, priority);
        f(self.own)
    }

    /// Whether [`Self::send_wire`] would put a `(reliability, priority)` frame
    /// on `link`: the same routing, asked as a question.
    #[cfg(all(feature = "transport-tx-lend", wz_data_send))]
    #[cfg(not(wz_ring_place))]
    fn conduit_routes_to(
        &self,
        link: &LinkTx<R>,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> bool {
        #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
        match self.chosen_for(reliability, priority) {
            Some(Some(chosen)) => return core::ptr::eq(chosen, link),
            Some(None) => {}
            None => {
                if let Some(target) = self.select_link(reliability, priority) {
                    return core::ptr::eq(&target.tx, link);
                }
            }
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
    #[cfg(all(feature = "transport-tx-lend", wz_data_send, not(wz_ring_place)))]
    fn with_batch_holder<O>(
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

    /// Send the frame open in one conduit, under that conduit's lock (`batch`): the body of
    /// the walks of `SessionLinkActions::flush_open_batch` and
    /// `SessionLinkActions::try_flush_open_batch`, and of a send that finds a frame open it does
    /// not join. A frame in a slot its link lent leaves as that slot, with nothing copied
    /// ([`LinkLend`]). Out of line: that send is every message's, and the frame is open there
    /// only while replies are held or a window is drained. What became of the frame, one its link has
    /// no room for waited for as `wait` says ([`crate::send_place::SendPlace::flush_within`]).
    #[cfg(feature = "transport-batching")]
    #[inline(never)]
    pub(crate) fn flush_conduit(
        &self,
        priority: crate::qos::Priority,
        batch: &mut BatchTx,
        wait: &mut BatchWait,
    ) -> WindowSent {
        // A build that sends no network message opens no frame.
        #[cfg(wz_data_send)]
        let flushed = batch.place.flush_within(&LinkWire::new(self), wait);
        #[cfg(not(wz_data_send))]
        let flushed = {
            let _ = (batch, wait);
            WindowSent::WHOLE
        };
        // Lowered under the lock that keeps a control message from being staged meanwhile:
        // whatever control message the mark stood for is gone, unless its frame stays open.
        #[cfg(feature = "transport-qos")]
        if flushed.keeps() {
            self.tx.conduits.set_window(LEFT_OPEN, true);
        } else if TxConduits::<R>::conduit_index(priority)
            == TxConduits::<R>::conduit_index(crate::qos::Priority::Control)
        {
            self.tx.conduits.control_taken();
        }
        #[cfg(not(feature = "transport-qos"))]
        let _ = priority;
        flushed
    }

    /// Send the frames open in the conduits whose index `takes` answers `true` for, in
    /// ascending band, each under its own lock: waited for when `wait`, and otherwise taken only
    /// if free. A conduit whose lock a sender held is left as it was. A frame its link has no room for
    /// is waited for as `batch` says, which the walk spends.
    // One body for every walk: generic over the predicate it was one inlined copy per caller.
    #[cfg(feature = "transport-batching")]
    #[inline(never)]
    pub(crate) fn drain_conduits(
        &self,
        takes: &dyn Fn(usize) -> bool,
        wait: bool,
        batch: &mut BatchWait,
    ) -> Drained {
        let mut drained = Drained {
            every: true,
            ..Drained::default()
        };
        for idx in (0..TX_CONDUITS).filter(|&idx| takes(idx)) {
            // The walk is over BANDS, not slots: the index names a priority and
            // the priority selects its conduit, so the drain and the staging
            // seam agree by construction on which conduit is which.
            let priority = TxConduits::<R>::conduit_priority(idx);
            let drain = |open: &mut BatchTx| self.flush_conduit(priority, open, &mut *batch);
            let flushed = if wait {
                Some(self.tx.conduits.with_conduit(priority, drain))
            } else {
                // `None`: held by a sender, who will ask again. Nothing is open in this call's
                // view of that conduit that the sender's own call does not own.
                self.tx.conduits.try_with_conduit(priority, drain)
            };
            drained.every &= flushed.is_some();
            drained.sent = drained.sent.with(flushed.unwrap_or_default());
        }
        drained
    }

    /// Send what the conduits more urgent than `priority`'s hold open, in ascending band, ahead of
    /// an express message of `priority`: that walk is the whole of the session's temporal priority
    /// ([`crate::session_actions::SessionLinkActions::batch_flush`]), and the message leaves its own
    /// batch in the push that writes it. Upstream moves only that batch out of its stage
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `if !self.batching || $msg.is_express()`), and
    /// so a less urgent conduit keeps batching across it. Where no conduit may hold a frame open
    /// none is asked. The locks and the frames' room are waited for as [`Self::drain_conduits`]
    /// says.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-qos",
        wz_data_send
    ))]
    pub(crate) fn drain_ahead_of_express(
        &self,
        priority: crate::qos::Priority,
        locks: bool,
        wait: &mut BatchWait,
    ) -> Drained {
        if !self.tx.conduits.may_hold_open() {
            return Drained::default();
        }
        let band = TxConduits::<R>::conduit_index(priority);
        self.drain_conduits(&|idx| idx < band, locks, wait)
    }

    /// Send the open batches of the conduits less urgent than `priority`'s while a frame waits
    /// behind one of them in the link that takes `priority`'s, in ascending band, each conduit's
    /// lock taken as [`Self::drain_conduits`] takes it. A link's ring sends its records in the order
    /// they were lent, so a batch another window holds open stands before a frame lent after it, and
    /// neither upstream's pipeline (a stage for each priority,
    /// `io/zenoh-transport/src/common/pipeline.rs` @ `zlock!(self.stage_in[idx])`) nor zenoh-pico's one
    /// buffer (`vendor/zenoh-pico/src/transport/common/tx.c` @ `// Send immediately`) makes an
    /// urgent message wait for a window. The batch in front leaves first, as zenoh-pico's does.
    ///
    /// A caller that holds its own conduit's lock asks with `wait` false.
    #[cfg(wz_bands_share_ring)]
    #[inline(never)]
    pub(crate) fn send_batches_before(
        &self,
        priority: crate::qos::Priority,
        wait: bool,
    ) -> Drained {
        use crate::reliability::Reliability::{BestEffort, Reliable};
        let band = TxConduits::<R>::conduit_index(priority);
        let held_back = || {
            [Reliable, BestEffort].into_iter().any(|reliability| {
                self.with_conduit_link(reliability, priority, |link| {
                    link.hold()
                        .is_some_and(|driver| crate::link::BoxedLinkDriver::tx_held_back(&*driver))
                })
            })
        };
        self.drain_conduits(
            &|idx| idx > band && held_back(),
            wait,
            &mut BatchWait::keep(),
        )
    }

    /// Offer again, in ascending band, each conduit's batch its link had no room to begin
    /// ([`crate::send_place::SendPlace::offer_held`]), under that conduit's lock taken only if
    /// free: the step of the drive once its link may have written what stood in the way. A
    /// conduit a sender holds is that sender's: its push offers the kept batch before anything of
    /// its own. Walks only where a link answered that it had no room since the last walk.
    ///
    /// The same step tells the peer of a chain a conduit cut short
    /// ([`crate::send_place::SendPlace::tell_cut_end`]), so the next message there finds the room
    /// that would take.
    #[cfg(wz_step_offers)]
    #[inline(never)]
    pub(crate) fn offer_kept(&self) {
        if !self.tx.conduits.take_kept() {
            return;
        }
        let mut kept = false;
        let mut owes = false;
        for idx in 0..TX_CONDUITS {
            let priority = TxConduits::<R>::conduit_priority(idx);
            let left = self.tx.conduits.try_with_conduit(priority, |batch| {
                let wire = LinkWire::new(self);
                #[cfg(wz_link_keeps)]
                let kept = batch.place.offer_held(&wire);
                #[cfg(not(wz_link_keeps))]
                let kept = false;
                #[cfg(wz_tells_cut)]
                let owes = !R::SENDS_END_IN_CALL && batch.place.tell_cut_end(&wire, priority);
                #[cfg(not(wz_tells_cut))]
                let owes = false;
                (kept, owes)
            });
            let (keeps, tells) = left.unwrap_or((true, true));
            kept |= keeps;
            owes |= tells;
        }
        if kept || owes {
            self.tx.conduits.keeps_batch();
        }
        // What the link holds back to write last may go now: a chain's end its peer is not told
        // of yet is told by the Close as well.
        #[cfg(wz_link_keeps)]
        if let Some(driver) = (!kept).then(|| self.own.hold()).flatten() {
            crate::link::BoxedLinkDriver::tx_kept_none(&*driver);
        }
    }

    /// Send the frames the window answered as one left open in the conduits, in ascending band, and
    /// close it: whether the link failed one, and whether every message of the window left, none of its
    /// batches given up for want of room.
    #[cfg(wz_told_window)]
    #[inline(never)]
    pub(crate) fn end_told(&self) -> (bool, bool) {
        use crate::tx_deadline::PushOutcome;
        let conduits = &self.tx.conduits;
        let mut lost = false;
        let mut left = !conduits.told_refused();
        // Refused from its first message, it holds nothing: what is open is of the windows before it.
        if !conduits.told_open() {
            conduits.set_window(TOLD_REFUSED, false);
            return (lost, left);
        }
        for idx in 0..TX_CONDUITS {
            let priority = TxConduits::<R>::conduit_priority(idx);
            let sent = conduits.with_conduit(priority, |batch| {
                batch.place.flush_told(&LinkWire::new(self))
            });
            lost |= sent == PushOutcome::Lost;
            left &= sent != PushOutcome::Congested;
        }
        conduits.set_window(TOLD_REFUSED, false);
        conduits.set_window(WINDOW_TOLD | TOLD_TURN, false);
        (lost, left)
    }

    /// Send the batches open in slots `link` lent, each as its conduit's flush sends it
    /// ([`Self::flush_conduit`]), under that conduit's lock taken only if free: the caller holds
    /// its own conduit's, and a conduit a sender holds is that sender's to send. Whether any
    /// conduit was taken, so a slot may have come back.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-tx-lend",
        wz_data_send
    ))]
    #[cfg(not(wz_ring_place))]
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
                .try_with_conduit(priority, |batch| {
                    self.flush_conduit(priority, batch, &mut BatchWait::keep())
                })
                .is_some_and(|flushed| !flushed.keeps());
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
            wz_data_send,
            all(
                feature = "tx-lend-only",
                feature = "session-unicast",
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            )
        )
    ))]
    #[cfg(not(wz_ring_place))]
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
        #[cfg(all(feature = "transport-batching", wz_data_send))]
        if TX_CONDUITS > 1 && self.send_open_lent_batches(link) {
            return crate::tx_lease::TxLease::acquire(driver, want, priority);
        }
        #[cfg(not(all(feature = "transport-batching", wz_data_send)))]
        let _ = link;
        None
    }

    /// The lend of one transport message written whole into a slot `link` lends: the slot asked for
    /// ([`Self::lease_on`]), `write` putting the message into it, and the slot sent through
    /// `TransportTx::emit_on_link`. A link that lent no slot, and one whose slot `write` refused, a
    /// slot too short for the message among the reasons, are `Lend::Refused`, counted here
    /// ([`TransportTx::refuse`]) for every sender, a Close's among them, which hands its caller no
    /// cause; the lease's drop gives the slot back unsent. A record of the link's ring the link let
    /// go of unwritten is `Lend::Dropped`.
    ///
    /// Out of line, with the message's writer a trait object: every such send is this one body,
    /// and none carries the lend, the refusal and the emit again.
    #[cfg(all(
        feature = "tx-lend-only",
        feature = "session-unicast",
        any(feature = "codec-init-body", feature = "codec-open-body"),
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    #[inline(never)]
    pub(crate) fn send_lent_on(
        &self,
        link: &LinkTx<R>,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        want: usize,
        write: &dyn LentWrite,
    ) -> Lend {
        // A link's ring: the record is claimed as a batch's is, with no room asked (the message is
        // the session's own, sent outside the data's room), written where it lies and committed
        // from there.
        #[cfg(wz_ring_place)]
        {
            // This binding's own link, which every lend of the build is of.
            let _ = link;
            let wire = LinkWire::new(self);
            let mut record = RingLend::new();
            let reliable = reliability == crate::reliability::Reliability::Reliable;
            let what = crate::send_place::BatchFor {
                priority,
                reliable,
                kind: crate::send_place::BatchKind::Frame,
                #[cfg(feature = "room-promises")]
                promised: false,
            };
            let written = crate::send_place::BatchLend::claim(&mut record, &wire, want, what)
                .then(|| write.write_lent(crate::send_place::BatchBytes::bytes(&mut record)));
            if let Some(Ok(len)) = written {
                return match crate::send_place::BatchLend::offer(
                    &mut record,
                    &wire,
                    len,
                    priority,
                    reliable,
                ) {
                    crate::send_place::PlaceOffer::Sent => Lend::Sent,
                    _ => Lend::Dropped,
                };
            }
            // Nothing where none was claimed.
            crate::send_place::BatchLend::release(&mut record, &wire);
        }
        #[cfg(not(wz_ring_place))]
        {
            // Lent from where `acquire` wrote it, as a frame's claim lends its slot; the hold the
            // link was resolved under is kept until the slot is sent.
            let held = link.hold();
            #[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
            if let Some(driver) = held.as_deref() {
                self.tell_time(link, driver);
            }
            let mut lent = held
                .as_deref()
                .and_then(|driver| self.lease_on(link, driver, want, priority));
            let written = lent
                .as_mut()
                .and_then(|slot| Some((write.write_lent(slot.rest_mut()).ok()?, slot)));
            if let Some((written, slot)) = written {
                slot.advance(written);
                // Handed to the link to wait behind what it is writing, as a frame of bytes waits.
                self.emit(
                    link,
                    &[],
                    Some(slot as &mut dyn LentFrame),
                    reliability,
                    priority,
                    Handover::Queued(crate::link::Carried::NONE),
                );
                #[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
                if let Some(driver) = held.as_deref() {
                    self.hold_paced_due(link, driver);
                }
                return Lend::Sent;
            }
        }
        let _ = self.tx.refuse(crate::link::LinkDropCause::NoTxSlot);
        Lend::Refused
    }

    /// Hand the record `claim` holds, taken from it, `len` bytes of a frame written in it, to the
    /// binding's link `driver` is, as `hand` says.
    /// What the place makes of what the link made of it ([`TransportTx::told`]), or none where the link
    /// has no room for an offered one, which the claim holds still; a claim that holds
    /// none commits nothing, and its frame is lost.
    // Inlined in its one caller, which is out of line.
    #[cfg(wz_ring_place)]
    #[inline(always)]
    fn commit_record(
        &self,
        driver: &R::Driver,
        claim: &mut Option<crate::link::RingRecord>,
        len: usize,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
        hand: ring_lend::RecordHand,
    ) -> Option<Took> {
        let link = self.own;
        // The compressed copy of a frame has no heap to be built on here: the frame is refused.
        #[cfg(feature = "transport-compression")]
        if link.compresses_batches() {
            let Some(record) = claim.take() else {
                return Some(Took::Lost);
            };
            crate::link::BoxedLinkDriver::ring_abort(driver, record);
            #[cfg(feature = "link-loss-count")]
            link.count_lost_frame();
            let _ = self.tx.refuse(crate::link::LinkDropCause::NoTxSlot);
            return Some(Took::Lost);
        }
        // Borrowed ahead of the clock's call, so that what was found is not looked for again behind it.
        #[cfg(wz_ring_offers)]
        let Some(record) = claim.as_ref() else {
            return Some(Took::Lost);
        };
        // Ahead of the take, whose record this frame would keep across the clock's call.
        #[cfg(feature = "carries-keep-alive-after-send")]
        let leaves = self.send_time(link, reliability, priority);
        #[cfg(wz_ring_offers)]
        let (outcome, carried) = {
            let outcome = crate::link::BoxedLinkDriver::ring_offer(
                driver,
                record,
                len,
                reliability,
                priority,
                hand.parks,
                hand.keeps,
            )?;
            // The link's now: nothing is given back by it. What it carried is read here and not kept
            // across the offer, under which this frame lies.
            let carried = claim
                .take()
                .map_or(crate::link::Carried::NONE, |record| record.carried());
            (outcome, carried)
        };
        #[cfg(not(wz_ring_offers))]
        let (outcome, carried) = {
            let _ = hand;
            let Some(record) = claim.take() else {
                return Some(Took::Lost);
            };
            let carried = record.carried();
            let outcome = crate::link::BoxedLinkDriver::ring_commit(
                driver,
                record,
                len,
                reliability,
                priority,
            );
            (outcome, carried)
        };
        let sent = (len, carried);
        let took = (self.tx).told(link, sent, outcome, reliability, priority, self.group);
        let took = Some(link.lost_unless(took, carried));
        #[cfg(feature = "carries-keep-alive-after-send")]
        Self::stamp_taken(link, took, leaves);
        took
    }

    /// Whether the link a frame of this route leaves by waits for its room in place: as the
    /// runtime's links do, or as a group's message dispatched under its own place does
    /// ([`RouteGroup`]).
    #[cfg(wz_data_send)]
    #[inline(always)]
    pub(crate) fn links_wait(&self) -> bool {
        #[cfg(all(
            feature = "session-multicast",
            feature = "session-unicast",
            feature = "alloc"
        ))]
        if matches!(self.group.of, GroupWay::InPlace | GroupWay::Tried) {
            return true;
        }
        R::LINKS_WAIT_FOR_ROOM
    }

    /// The room the link a frame of `reliability` and `priority` leaves by has within what is
    /// left of `deadline`, which the ask spends: free, full for the whole of it, or gone, the link
    /// retired under the half. A sender that holds the room (`reserved`, see
    /// `DispatchStage::RESERVED`) asks nothing and is answered free: asking would count its own
    /// promise against the lane and find it full when it is exactly full enough. Asked only where
    /// no frame follows the answer: by a held send waiting for the conduit's lock, and by a
    /// blocking sender waiting with nothing held before its send
    /// (`SessionLinkActions::wait_for_wire_room`); a frame's own ask is its link's, made by its
    /// send place ([`LinkWire`]).
    #[cfg(all(
        feature = "alloc",
        wz_data_send,
        any(
            feature = "tx-held-wait",
            all(feature = "codec-push", feature = "session-unicast")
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
                    deadline.ask().for_links(self.links_wait()),
                ),
                // A retired link has no room to wait for: the send answers that its writer went.
                None => crate::link::RoomAnswer::at_once(crate::link::LinkRoom::Gone),
            }
        });
        deadline.spend(answer.waited_us);
        answer.room
    }

    /// The lease of the slot a frame written on `link` takes, through `driver`, the link's held
    /// driver: the slot the link lent with the frame's room (`lent`), or one of `want` bytes the
    /// conduit of `priority` is asked for at the write (`Self::lease_on`).
    // Out of line: a frame's write and each fragment's write of a chain lease their slot through
    // this one body.
    #[cfg(all(feature = "transport-tx-lend", wz_data_send))]
    #[inline(never)]
    #[cfg(not(wz_ring_place))]
    fn lease_with_room<'l>(
        &self,
        link: &LinkTx<R>,
        driver: &'l R::Driver,
        lent: Option<crate::link::TxLent>,
        want: usize,
        priority: crate::qos::Priority,
    ) -> Option<crate::tx_lease::TxLease<'l, R::Driver>> {
        match lent {
            // SAFETY: `driver` is the held driver of `link`, which lent the slot with its room
            // under this same hold (`LinkWire::lend_slot`), and the slot was neither sent nor
            // aborted since: it was held for this frame alone.
            Some(lent) => Some(unsafe { crate::tx_lease::TxLease::lent(driver, lent) }),
            None => self.lease_on(link, driver, want, priority),
        }
    }

    /// The link `Self::with_conduit_link` runs on, kept past the call: the link a slot lent with
    /// a room is given back on.
    #[cfg(all(feature = "transport-tx-lend", wz_data_send))]
    #[cfg(not(wz_ring_place))]
    fn conduit_link_on(
        &self,
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> LentOn<'_, R> {
        #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
        match self.chosen_for(reliability, priority) {
            Some(Some(link)) => return LentOn::Own(link),
            Some(None) => {}
            None => {
                if let Some(target) = self.select_link(reliability, priority) {
                    return LentOn::Set(target);
                }
            }
        }
        #[cfg(not(all(feature = "transport-multilink", feature = "session-unicast")))]
        let _ = (reliability, priority);
        LentOn::Own(self.own)
    }

    /// Whether a message of `priority` sent now on `link`, which a program steps, stays in `batch`,
    /// its conduit's, for the program's next step ([`LinkTx::left_to_step`]): not on a link whose
    /// every message is a frame of its own. The batch of another conduit stands in front of this
    /// one's in the ring, whoever sends, so it leaves first where this one's is to open.
    // Out of line: a send on a link any thread writes tests one bit of the link's facts, and keeps
    // nothing on its frame for this.
    #[cfg(all(feature = "app-link", feature = "transport-batching", wz_data_send))]
    #[cold]
    #[inline(never)]
    fn leaves_to_step(
        &self,
        link: &LinkTx<R>,
        priority: crate::qos::Priority,
        batch: &BatchTx,
    ) -> bool {
        #[cfg(feature = "link-settings")]
        let batched = !self.tx.conduits.unbatched();
        #[cfg(not(feature = "link-settings"))]
        let batched = true;
        let left = batched && link.left_to_step();
        #[cfg(wz_bands_share_ring)]
        if !batch.place.holds_batch() {
            let own = TxConduits::<R>::conduit_index(priority);
            let _ = self.drain_conduits(&|idx| idx != own, false, &mut BatchWait::keep());
        }
        #[cfg(not(wz_bands_share_ring))]
        let _ = (priority, batch);
        left
    }

    /// The answer of a send whose link is gone ([`Self::room_within`]): nothing is written and
    /// no SN minted, and the link's send gate is closed, as a write its writer refused closes it
    /// (`TransportTx::emit_on_link`), so the next send is refused before its room is asked.
    #[cfg(wz_data_send)]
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
    /// `static z_result_t _z_transport_tx_send_n_msg_inner(`). The lock is taken as `take` says,
    /// in one call whether it waits or tries ([`TxConduits::take_conduit`]), so the write below is
    /// compiled once, in this body; `deadline` is the message's, made where something first waits by
    /// it ([`crate::tx_deadline::SenderDeadline`]) and spent where it lies, by a wait for room behind a
    /// holder (`tx-held-wait`) and by the write, each frame and fragment asking against what is left
    /// of it. `size` is the bound the message's codec
    /// gives its bytes, which a frame sent whole asks a slot of.
    ///
    /// A sender holds its conduit's lock across its wait for room, up to `wait_before_close` for a
    /// blocking message, so a droppable one that waited for the lock would wait out a blocking
    /// sender's whole wait; it tries the lock instead, as zenoh-pico's dropping send tries its
    /// transmit lock (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`). It is
    /// dropped only behind another sender: a holder that is not one (the writer's flush of what is
    /// staged) lets go once it has written, and is waited for.
    ///
    /// Under the lock, the message is written by the
    /// conduit's send place over the wire of this route ([`LinkWire`]). The sender is marked
    /// inside the conduit for the whole of it, a wait for room included. One load of the windows
    /// decides whether the message joins the conduit's open frame (`held`: a reply under the hold
    /// of the replies joins it as a message of a window does). A frame it does not join leaves
    /// first, sent by the place, so the message's SN follows it on the wire (an earlier SN sent
    /// after it would read as stale to the peer's reliable channel).
    ///
    /// The place asks the conduit's link for room before a frame opens (none when the sender
    /// holds it, `reserved`), writes the frame where the link lends a slot for it and numbers it
    /// once it is written, keeps it open for the messages after it in the window or sends it at
    /// once, and cuts a message past the budget into a chain. An express message leaves with the
    /// frame it joined, behind what its sender drained of the more urgent conduits first
    /// ([`Self::drain_ahead_of_express`]).
    /// The place's answer is the sender's, but for a chain the wire put down for a sender that may
    /// not wait ([`Pushed::ChainPutDown`]), which the place answers congested.
    // Compiled into its sender: an image holds one of the two, a link's dispatch or a group's send,
    // and a message's facts reach the write in registers and not through a record of them.
    #[cfg(wz_data_send)]
    #[inline(always)]
    pub(crate) fn push<D: crate::tx_deadline::SenderDeadline>(
        &self,
        take: ConduitTake,
        on: PushOn,
        size: SizeHint,
        deadline: &mut D,
        body: crate::tx_buf::WireWriter<'_>,
    ) -> Pushed {
        use crate::send_place::{PlaceMessage, PlaceRide};
        // Nothing of a lend-only build, whose frames each ask for the batch.
        #[cfg(feature = "tx-lend-only")]
        let SizeHint = size;
        let class = on.class;
        // The deadline is the sender's, made and written where it lies: the write spends it, and so
        // does a wait for the lock behind a holder (`tx-held-wait`) between two takes.
        let write = |batch: &mut BatchTx, deadline: &mut D| -> Pushed {
            let PushOn {
                priority,
                rides,
                reserved,
                ..
            } = on;
            // Read only by a sender that tries the conduit's lock.
            let _sender = (!R::SENDS_END_IN_CALL)
                .then(|| SenderInside::mark(self.tx.conduits.sender_flag(priority)));
            #[cfg(feature = "transport-batching")]
            let windows = self.tx.conduits.windows();
            #[cfg(feature = "transport-batching")]
            let in_window = window_joins(windows, rides);
            #[cfg(wz_told_window)]
            if windows & WINDOW_TOLD != 0 {
                deadline.made().rides_told(windows & TOLD_TURN != 0);
            }
            // A build without batching opens no window and holds no reply.
            #[cfg(not(feature = "transport-batching"))]
            let in_window = false;
            // Framed by the limits of the link the conduit routes to, settled on it once: the place
            // is the conduit's, which the links of an aggregated session share. An aggregated
            // session chooses that link once for the message, and its frames are handed to the link
            // chosen (`ChosenLink`).
            #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
            let (target, choosing);
            #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
            let (route, link) = match self.chosen_for(class.reliability(), priority) {
                // Chosen by the sender, which counts the message on the same link.
                Some(link) => (self, link.unwrap_or(self.own)),
                None => {
                    target = self.select_link(class.reliability(), priority);
                    choosing = self.choosing(ChosenLink {
                        reliability: class.reliability(),
                        priority,
                        link: target.as_ref().map(|target| &target.tx),
                    });
                    (
                        &choosing,
                        target.as_ref().map_or(self.own, |target| &target.tx),
                    )
                }
            };
            #[cfg(not(all(feature = "transport-multilink", feature = "session-unicast")))]
            let (route, link) = (self, self.own);
            // What may not be written on this thread is a message of a window the program's next step
            // closes: it fills the batch the link holds for that step, however urgent it is, as
            // nothing leaves sooner.
            #[cfg(all(feature = "app-link", feature = "transport-batching"))]
            let left_to_step =
                link.facts().is_stepped() && self.leaves_to_step(link, priority, batch);
            #[cfg(all(feature = "app-link", feature = "transport-batching"))]
            let in_window = in_window || left_to_step;
            #[cfg(not(all(feature = "app-link", feature = "transport-batching")))]
            let left_to_step = false;
            let (budget, ring) = link.limits.frame(class);
            let place = &mut batch.place;
            place.frame_by(budget, ring);
            #[cfg(not(feature = "tx-lend-only"))]
            place.lend_mut().size_next_frame(size);
            let wire = LinkWire::new(route);
            let message = PlaceMessage {
                priority,
                reliable: class.is_reliable(),
                express: on.express && !left_to_step,
                droppable: deadline.droppable(),
                #[cfg(feature = "link-loss-detail")]
                control: on.control,
                rides,
            };
            // A lean message is a batch of its own, which leaves no frame open behind it.
            #[cfg(feature = "transport-lowlatency")]
            if on.lean {
                let pushed = place.push_lean(&wire, message, body, reserved, deadline.made());
                return Pushed::Written(pushed);
            }
            let ride = PlaceRide {
                in_window,
                reserved,
            };
            match place.push_riding(&wire, message, body, ride, deadline) {
                #[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
                Ok(crate::tx_deadline::PushOutcome::Congested)
                    if !R::SENDS_END_IN_CALL && wire.put_chain_down() =>
                {
                    Pushed::ChainPutDown
                }
                pushed => {
                    // A push that left its message whole left no chain short.
                    #[cfg(wz_tells_cut)]
                    if !R::SENDS_END_IN_CALL
                        && !matches!(pushed, Ok(crate::tx_deadline::PushOutcome::Pushed))
                        && place.owes_cut_end()
                    {
                        self.tx.conduits.keeps_batch();
                    }
                    Pushed::Written(pushed)
                }
            }
        };
        let conduits = &self.tx.conduits;
        // A send that ends in its call is made under its transport's lock: no other sender is
        // inside the conduit, and a flush that is lets go once it has written. It takes the
        // conduit by the call that answers no refusal, so its build compiles no second try.
        if R::SENDS_END_IN_CALL {
            return conduits.with_conduit(on.priority, |batch| write(batch, deadline));
        }
        // A probe's one try is the first try of a take that tries until the lock is free.
        let wait = matches!(take, ConduitTake::Wait);
        let held_drop = match take {
            ConduitTake::Try(held_drop) => Some(held_drop),
            _ => None,
        };
        loop {
            let deadline = &mut *deadline;
            // The one take and the one call of the write, which is compiled here for it.
            let taken = conduits.take_conduit(on.priority, wait, |batch| write(batch, deadline));
            if let Some(pushed) = taken {
                return pushed;
            }
            // A probe waits for nothing: a held lane has no room for it.
            let Some(held_drop) = held_drop else {
                return Pushed::NotTaken;
            };
            #[cfg(not(all(feature = "alloc", feature = "tx-held-wait")))]
            let _ = held_drop;
            #[cfg(all(feature = "alloc", feature = "tx-held-wait"))]
            if held_drop.waits() {
                let room =
                    self.room_within(class.reliability(), on.priority, false, deadline.made());
                match room {
                    crate::link::LinkRoom::Free => {}
                    crate::link::LinkRoom::Congested => {
                        return Pushed::Written(Ok(crate::tx_deadline::PushOutcome::Congested));
                    }
                    crate::link::LinkRoom::Gone => {
                        return Pushed::Written(Err(
                            self.writer_gone(class.reliability(), on.priority)
                        ));
                    }
                }
                spin_loop();
                continue;
            }
            if crate::runtime_cell::FlagCell::load(
                self.tx.conduits.sender_flag(on.priority),
                core::sync::atomic::Ordering::Relaxed,
            ) {
                return Pushed::NotTaken;
            }
            spin_loop();
        }
    }
}

/// What a walk that sends the conduits' open frames came to (`TxRoute::drain_conduits`).
#[cfg(feature = "transport-batching")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Drained {
    /// Whether every conduit walked was taken.
    pub(crate) every: bool,
    /// What the frames of those taken came to.
    pub(crate) sent: WindowSent,
}

/// The limits a group's frames are cut and numbered by, settled when the group is joined: a
/// group has no handshake, so its terms are its own and every member's
/// (`crate::multicast_params::MulticastParams`), where a link's are settled by its establishment.
#[derive(Debug, Clone)]
pub struct GroupTxLimits {
    /// The bytes one frame may fill; a message past it leaves as a fragment chain.
    pub frame_budget: usize,
    /// The sequence number ring every frame of the group is numbered in.
    pub sn_mask: crate::sn::Sn,
    /// Whether the group runs a conduit per priority and its frames carry their priority. Read
    /// only where the build has the per-priority conduits (`transport-qos`): without them the
    /// group has one conduit, as zenoh-pico's multicast transport does.
    pub qos: bool,
    /// Whether the group's batches are compressed. Read only where the build compresses
    /// (`transport-compression`).
    pub compresses: bool,
}

impl GroupTxLimits {
    /// The limits of the group `params` describes over a link whose datagram carries `datagram`
    /// bytes: its frames cut to the group's frame budget on that link
    /// (`MulticastParams::frame_budget`) and numbered on its ring, its conduits and
    /// compression as it runs them. The waits of its queue are its sender's
    /// (`MulticastParams::tx_queue`).
    pub fn of_group(params: &crate::multicast_params::MulticastParams, datagram: u16) -> Self {
        Self {
            frame_budget: params.frame_budget(datagram),
            sn_mask: crate::sn::mask_from_res(params.seq_num_res),
            qos: params.is_qos,
            compresses: params.compression,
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

/// The conduit a network message rides: its priority, whether its reliable channel, and how it rides
/// the frame. Three bytes, passed in a register. The channel and the ride come first, in the order
/// they are handed on in (`PushOn`), so a sender takes the two on as one word.
#[cfg(wz_data_send)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Conduit {
    /// Whether it rides the reliable channel.
    pub reliable: bool,
    /// How it rides its conduit's frame.
    pub rides: crate::send_place::Rides,
    /// The priority the message is sent at, before its transport maps it to a conduit it runs.
    pub priority: Priority,
}

#[cfg(wz_data_send)]
impl Conduit {
    /// The conduit of one message that is not held.
    pub fn new(priority: Priority, reliable: bool) -> Self {
        Self {
            priority,
            reliable,
            rides: crate::send_place::Rides::Alone,
        }
    }
}

/// What a send tells its transport of the bytes its message encodes to: a heap frame is reserved
/// by it, and a link that sizes its slot by the ask is asked for it. A lend-only build has neither:
/// each of its frames asks for the whole batch budget, as zenoh-pico's batch is the budget whatever
/// it carries, so its sends measure nothing and the hint is nothing.
#[cfg(all(not(feature = "tx-lend-only"), wz_data_send))]
pub type SizeHint = usize;

/// [`SizeHint`] of a lend-only build: nothing.
#[cfg(all(feature = "tx-lend-only", wz_data_send))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeHint;

/// The hint of a message `measure` sizes, measured only where a frame is sized by it.
#[cfg(wz_data_send)]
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
#[cfg(wz_data_send)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outbound {
    /// The conduit and channel the message rides.
    pub conduit: Conduit,
    /// The message's own QoS.
    pub qos: crate::sample::QosLevel,
    /// The most its body encodes to.
    pub size: SizeHint,
}

#[cfg(wz_data_send)]
impl Outbound {
    /// A publication: on the band and the channel `send` says, by its own QoS. Whether it is express is
    /// its sender's word (`send`): the QoS it is written with may not say it, as in a build whose
    /// publications carry none (`pubsub-qos`), and one left in a window its sender asked it past would be
    /// answered as sent with nothing to send it.
    pub fn publication(
        send: crate::send_as::SendAs,
        qos: crate::sample::QosLevel,
        size: SizeHint,
    ) -> Self {
        Self {
            conduit: Conduit::new(send.priority, send.reliable),
            qos: qos.with_express(send.express),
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

    /// Whether the message may be dropped when its conduit's link has no room within its wait, by
    /// the `droppable` policy of the queue it is sent through (`TxQueueConf::drops`).
    pub fn droppable(&self, queue: &crate::session_init_params::TxQueueConf) -> bool {
        queue.drops(self.conduit.reliable, self.qos.congestion())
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
#[cfg(wz_data_send)]
#[derive(Clone, Copy)]
pub struct TxCount {
    #[cfg(feature = "transport-stats")]
    class: crate::stats::NetworkStatsClass,
    /// How many changes of the session's declarations it tells a group of ([`Self::changing`]).
    #[cfg(feature = "session-multicast")]
    changes: u8,
}

#[cfg(wz_data_send)]
impl TxCount {
    /// A message of `class`. A sender of a build without `transport-stats` hands
    /// `NetworkStatsClass::unread`, which is not kept.
    pub fn new(class: crate::stats::NetworkStatsClass) -> Self {
        #[cfg(not(feature = "transport-stats"))]
        let _ = class;
        Self {
            #[cfg(feature = "transport-stats")]
            class,
            #[cfg(feature = "session-multicast")]
            changes: 0,
        }
    }

    /// The same of a message that tells `changes` of the session's declarations: each it makes or
    /// takes back in an envelope that answers no Interest, which is what a JOIN counts
    /// (`crate::multicast_join::JoinLife`).
    #[cfg(feature = "session-multicast")]
    pub fn changing(mut self, changes: u8) -> Self {
        self.changes = changes;
        self
    }

    /// How many changes the message tells ([`Self::changing`]).
    #[cfg(feature = "session-multicast")]
    pub fn changes(&self) -> u32 {
        u32::from(self.changes)
    }

    /// The message's class.
    #[cfg(feature = "transport-stats")]
    pub fn class(&self) -> &crate::stats::NetworkStatsClass {
        &self.class
    }
}

/// What the sender of a message is told where its link did not take it: its frame failed with the
/// link, or its wait for room was spent on a session that expiry closes.
#[cfg(wz_data_send)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LossAnswer {
    /// Nothing: no caller waits for an answer of it.
    Untold,
    /// The loss of its link, in a session that answers a write its link failed
    /// ([`crate::policy::SendWithoutLink::refuses_unlinked`]).
    ByPolicy,
    /// [`Self::ByPolicy`] in a client's session, and nothing in any other: what a peer asks,
    /// answers or declares is not failed by one link's loss, as zenoh-pico's peer answers what it
    /// sends whatever each socket's write came to
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`).
    ToClient,
    /// Either, whatever the session says of its other writes: a queryable's reply, which a get
    /// waits for and which its program is told went nowhere.
    Always,
}

/// One network message a transport sends, lent for the call: the message before its body
/// ([`Outbound`]), what the counters take of it once pushed ([`TxCount`]) and the encoder that
/// writes its body where the frame is built. A message written from borrowed parts is sent as this
/// and is never an owned message, so it costs no allocation of its own.
#[cfg(wz_data_send)]
#[derive(Clone, Copy)]
pub struct OutboundMessage<'a> {
    /// Its conduit and channel, its own QoS and the bound of its body.
    pub outbound: Outbound,
    /// What the counters take of it once it is pushed.
    pub count: TxCount,
    /// What its sender is told where its link did not take it: a publication's as the session's
    /// policy says; a query's, a relayed reply's, a declaration's or its retraction's, and an
    /// interest's so in a client's session alone; and always a queryable's own reply's. No other
    /// message has a caller that waits for the answer.
    pub told: LossAnswer,
    /// Whether its keys are written whole under the namespace of its session, which then writes them
    /// so no more: a body of several messages is, as only one is read back to be decorated.
    #[cfg(feature = "routing-namespace")]
    pub under_namespace: bool,
    /// The encoder of the network message the frame carries.
    pub body: crate::tx_buf::WireWriter<'a>,
}

#[cfg(wz_data_send)]
impl<'a> OutboundMessage<'a> {
    /// `outbound`, of `class`, written by `body`: the one way a message a link or a group sends is
    /// made.
    pub fn new(
        outbound: Outbound,
        class: crate::stats::NetworkStatsClass,
        body: crate::tx_buf::WireWriter<'a>,
    ) -> Self {
        Self::made(outbound, class, LossAnswer::Untold, body)
    }

    /// [`Self::new`], its sender told of its loss as `told` says (`Self::told`): made whole, so no
    /// message is made and then copied to set it.
    #[inline(always)]
    fn made(
        outbound: Outbound,
        class: crate::stats::NetworkStatsClass,
        told: LossAnswer,
        body: crate::tx_buf::WireWriter<'a>,
    ) -> Self {
        Self {
            outbound,
            count: TxCount::new(class),
            told,
            #[cfg(feature = "routing-namespace")]
            under_namespace: false,
            body,
        }
    }

    /// A publication, sent as `send` says and by its own QoS ([`Outbound::publication`]).
    pub fn publication(
        send: crate::send_as::SendAs,
        qos: crate::sample::QosLevel,
        size: SizeHint,
        class: crate::stats::NetworkStatsClass,
        body: crate::tx_buf::WireWriter<'a>,
    ) -> Self {
        Self::made(
            Outbound::publication(send, qos, size),
            class,
            LossAnswer::ByPolicy,
            body,
        )
    }

    /// A query, on the band its own QoS names.
    pub fn query(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        class: crate::stats::NetworkStatsClass,
        body: crate::tx_buf::WireWriter<'a>,
    ) -> Self {
        let outbound = Outbound::own_band(qos, reliable, size);
        Self::made(outbound, class, LossAnswer::ToClient, body)
    }

    /// A reply to a query, on the band its own QoS names: one relayed, or held for its link after
    /// its queryable was answered.
    pub fn reply(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        class: crate::stats::NetworkStatsClass,
        body: crate::tx_buf::WireWriter<'a>,
    ) -> Self {
        let outbound = Outbound::own_band(qos, reliable, size);
        Self::made(outbound, class, LossAnswer::ToClient, body)
    }

    /// [`Self::reply`] a queryable makes now, which is always told where its link did not take it.
    pub fn own_reply(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        class: crate::stats::NetworkStatsClass,
        body: crate::tx_buf::WireWriter<'a>,
    ) -> Self {
        let outbound = Outbound::own_band(qos, reliable, size);
        Self::made(outbound, class, LossAnswer::Always, body)
    }

    /// The final of a query's replies, on the band of the query's QoS as its replies ride: a pure
    /// correlation marker, no key and no payload, so control plane though it closes a data-plane
    /// exchange.
    pub fn response_final(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        body: crate::tx_buf::WireWriter<'a>,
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
        body: crate::tx_buf::WireWriter<'a>,
    ) -> Self {
        Self::made(
            Outbound::control(qos, reliable, size),
            crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::Declare),
            LossAnswer::ToClient,
            body,
        )
    }

    /// An interest: on the Control band, as zenoh's interests ride, and waiting for room whatever
    /// its own QoS says. zenoh-pico sends its interests so, and writes no `ext_qos` on most of them
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `if (_z_send_n_msg(zn, &n_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`).
    /// A message with none reads as droppable, which would leave a liveliness get's ask to the
    /// short wait of a put that may be lost.
    pub fn interest(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        body: crate::tx_buf::WireWriter<'a>,
    ) -> Self {
        Self::made(
            Outbound::control(
                qos.with_congestion(crate::qos::CongestionControl::Block),
                reliable,
                size,
            ),
            crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::Interest),
            LossAnswer::ToClient,
            body,
        )
    }

    /// An OAM: on the Control band, zenoh's `QoSType::OAM`.
    pub fn oam(
        qos: crate::sample::QosLevel,
        reliable: bool,
        size: SizeHint,
        body: crate::tx_buf::WireWriter<'a>,
    ) -> Self {
        Self::new(
            Outbound::control(qos, reliable, size),
            crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::Oam),
            body,
        )
    }
}

/// The transmit state of a multicast group: the conduits and frame numbers of a transport, over
/// the transmit half of the one link it sends on, the group's send socket as a driver. A group
/// writes its messages with the walk a unicast session writes with (`TxRoute::push`), compiled
/// once a build, as zenoh-pico's multicast transport sends with the function its unicast one
/// does (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_send_n_msg_inner(`). Its JOIN advertises the numbers the
/// walk has handed its link ([`Self::next_sn`]).
pub struct GroupTx<R: SessionRuntime> {
    tx: TransportTx<R>,
    link: LinkTx<R>,
    limits: GroupTxLimits,
    /// The waits a message of the group may spend for room, by whether it may be dropped. A
    /// build that sends no network message sends nothing that waits.
    #[cfg(wz_data_send)]
    tx_queue: crate::session_init_params::TxQueueConf,
    /// The set an aggregated unicast session routes by: a group sends on its one link, so the set
    /// is empty and every frame leaves by `link`.
    #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
    no_links: crate::session_actions::LinkSet<R>,
}

impl<R: SessionRuntime> GroupTx<R> {
    /// The transmit state of a group that sends on `driver`, every conduit and channel at
    /// `initial_sn`, framed by `limits`, its messages waiting for room as `tx_queue` says. Its
    /// send gate is open at once: the limits a link waits for its establishment to settle are the
    /// group's from the start. Its link has no cells in a registry partition: what it hands over
    /// is counted in its wire counters alone.
    pub fn new(
        driver: R::LinkSink,
        initial_sn: u64,
        limits: GroupTxLimits,
        tx_queue: crate::session_init_params::TxQueueConf,
    ) -> Self {
        Self::made(
            R::place_link(driver),
            initial_sn,
            limits,
            tx_queue,
            #[cfg(feature = "transport-stats")]
            None,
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
        tx_queue: crate::session_init_params::TxQueueConf,
        metrics: crate::stats_registry::TransportMetrics,
        slot: crate::stats_registry::LinkSlot,
    ) -> Self {
        Self::made(
            R::place_link(driver),
            initial_sn,
            limits,
            tx_queue,
            Some(metrics),
            Some(slot),
        )
    }

    /// [`Self::new`] over a link its holder placed already: `place`, the handle the group's
    /// transmit half keeps on the link, which a holder that keeps the link in a row of its own
    /// made, and lets go of after the group's state.
    pub fn placed(
        place: R::LinkPlace,
        initial_sn: u64,
        limits: GroupTxLimits,
        tx_queue: crate::session_init_params::TxQueueConf,
    ) -> Self {
        Self::made(
            place,
            initial_sn,
            limits,
            tx_queue,
            #[cfg(feature = "transport-stats")]
            None,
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
        tx_queue: crate::session_init_params::TxQueueConf,
        metrics: crate::stats_registry::TransportMetrics,
        slot: crate::stats_registry::LinkSlot,
    ) -> Self {
        Self::made(
            place,
            initial_sn,
            limits,
            tx_queue,
            Some(metrics),
            Some(slot),
        )
    }

    fn made(
        place: R::LinkPlace,
        initial_sn: u64,
        limits: GroupTxLimits,
        tx_queue: crate::session_init_params::TxQueueConf,
        #[cfg(feature = "transport-stats")] metrics: Option<
            crate::stats_registry::TransportMetrics,
        >,
        #[cfg(feature = "transport-stats")] slot: Option<crate::stats_registry::LinkSlot>,
    ) -> Self {
        #[cfg(not(wz_data_send))]
        let _ = tx_queue;
        let link = LinkTx::over_place(
            place,
            #[cfg(feature = "transport-stats")]
            slot,
        );
        #[cfg(feature = "transport-compression")]
        link.settle_compression(limits.compresses);
        #[cfg(wz_data_send)]
        link.limits.settle_group(&limits);
        link.transport_available.open();
        Self {
            tx: TransportTx::new(
                initial_sn,
                #[cfg(feature = "transport-stats")]
                metrics,
            ),
            link,
            limits,
            #[cfg(wz_data_send)]
            tx_queue,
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
            #[cfg(any(wz_emits_bytes, wz_ring_place))]
            group: RouteGroup::GROUP,
            // A group's link paces in its own stage, on the clock its engine lends it.
            #[cfg(all(feature = "fragment-pacing", feature = "session-unicast"))]
            pacing: None,
            // A group's keep-alive is its own tick (`crate::transmitted`).
            #[cfg(feature = "carries-keep-alive-after-send")]
            clock: None,
            #[cfg(all(
                feature = "transport-multilink",
                feature = "session-unicast",
                any(
                    all(
                        not(feature = "tx-lend-only"),
                        any(feature = "codec-init-body", feature = "codec-open-body"),
                        any(feature = "session-unicast-open", feature = "session-unicast-accept")
                    ),
                    wz_data_send
                )
            ))]
            chosen: None,
        }
    }

    /// The sequence number the next frame of `priority`'s conduit on `reliable`'s channel
    /// takes, in the group's ring: what the group's JOIN advertises. A frame the walk handed its
    /// link is behind it, whether or not the socket has written it yet.
    pub fn next_sn(&self, priority: Priority, reliable: bool) -> crate::sn::Sn {
        self.tx
            .conduits
            .with_conduit(priority, |batch| self.sn_of(batch, priority, reliable))
    }

    /// The number the next frame of `(priority, reliable)`'s channel on the conduit `batch` takes,
    /// in the group's ring, read by the holder of the conduit's lock.
    fn sn_of(&self, batch: &BatchTx, priority: Priority, reliable: bool) -> crate::sn::Sn {
        batch.numbers().count(priority, reliable) & self.limits.sn_mask
    }

    /// Start every conduit and channel at `initial_sn`, the origin stated for the group's link, in
    /// place of the number the state was made with, so its first JOIN states it as each conduit's
    /// next number. Called before the group's first send: a later call would number its frames
    /// back.
    pub fn start_at(&self, initial_sn: u64) {
        self.tx.start_at(initial_sn);
    }

    /// The counters the group's sends are counted into: the walk's emit counts each frame it
    /// handed the group's link here, as a unicast session's sends are counted into its transmit
    /// state's.
    #[cfg(feature = "transport-stats")]
    pub fn stats(&self) -> &crate::stats::TransportStats {
        &self.tx.stats
    }

    /// The group's registry partition and its link's cells in it, lent to `f` under the
    /// partition's lock, which each count of a send takes too; `None` for a group made with none
    /// ([`Self::new`]), which has no such lock. `f` takes no other lock.
    #[cfg(feature = "transport-stats")]
    pub fn partition<U>(
        &self,
        f: impl FnOnce(
            Option<(
                &mut crate::stats_registry::TransportMetrics,
                crate::stats_registry::LinkSlot,
            )>,
        ) -> U,
    ) -> U {
        match (self.tx.metrics.as_ref(), self.link.stats_slot()) {
            (Some(metrics), Some(slot)) => {
                R::with_own_lock(metrics, |metrics| f(Some((metrics, slot))))
            }
            _ => f(None),
        }
    }

    /// Take the group's registry partition back, leaving an empty one: what the holder of the
    /// partition does once nothing sends on the group any more, so that its counts go on in the
    /// next transmit state it lends the partition to.
    #[cfg(feature = "transport-stats")]
    pub fn take_partition(&self) -> crate::stats_registry::TransportMetrics {
        self.tx.metrics(core::mem::take).unwrap_or_default()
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
    /// conduit held by another sender does what the group's queue profile says
    /// (`TxQueueConf::held_drop`): zenoh's asks the link for room within its wait, pico's drops it
    /// at once (`PushOutcome::Held`), as zenoh-pico's dropping send fails its try of the transmit
    /// lock; one that may not be dropped waits for the lock. A control message is sent behind what
    /// the link holds. A body the codec refuses is `PushOutcome::Refused`; a group whose link's
    /// writer is gone, or a send the link refused, is the error.
    #[cfg(wz_data_send)]
    pub fn send(
        &self,
        message: Outbound,
        body: crate::tx_buf::WireWriter<'_>,
    ) -> Result<crate::tx_deadline::PushOutcome, crate::send_wire_error::SendWireError> {
        // A message that may be dropped tries the conduit's lock, as zenoh-pico's dropping send
        // tries the transmit lock.
        let try_lock = message.droppable(&self.tx_queue);
        self.send_within(message, body, &self.tx_queue, try_lock, false)
    }

    /// [`Self::send`] of a message that may not wait, whatever its congestion control: its room is
    /// asked with a wait of zero, and a conduit another sender holds drops it at once
    /// (`PushOutcome::Held`), whatever the queue profile says. What the group's own step sends (a
    /// reply its dispatch answers) runs inside the wait a sender of the group waits with, so a
    /// wait of its own could only wait on itself.
    #[cfg(wz_data_send)]
    pub fn send_at_once(
        &self,
        message: Outbound,
        body: crate::tx_buf::WireWriter<'_>,
    ) -> Result<crate::tx_deadline::PushOutcome, crate::send_wire_error::SendWireError> {
        let at_once = crate::session_init_params::TxQueueConf {
            wait_before_drop_us: 0,
            max_wait_before_drop_fragments_us: 0,
            wait_before_close_us: 0,
            no_progress_us: None,
            held_drop: crate::session_init_params::HeldDrop::DropAtOnce,
            ..self.tx_queue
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
        body: crate::tx_buf::WireWriter<'_>,
    ) -> Result<crate::tx_deadline::PushOutcome, crate::send_wire_error::SendWireError> {
        self.send_within(message, body, &self.tx_queue, false, true)
    }

    /// Write into `on` the next number of every conduit and channel: what a JOIN the group sends
    /// next advertises. Each conduit is read under its lock, after the frame a batch window holds
    /// open there is handed to the link, and the link is then told that what it holds leaves before
    /// the Control message handed to it next, which the JOIN is. So no frame the JOIN can pass
    /// carries a number below what it advertises, and a frame numbered after the read carries that
    /// number or one past it, wherever it leaves.
    pub fn advertise(&self, on: &mut crate::sn::MulticastTxConduits) {
        self.route().advertise(self.limits.sn_mask, on);
    }

    /// The conduit a message of `priority` rides in this group ([`GroupTxLimits::conduit_of`]):
    /// what a message's drop is counted against.
    #[cfg(wz_data_send)]
    pub fn conduit_of(&self, priority: Priority) -> Priority {
        self.limits.conduit_of(priority)
    }

    /// The one body of the group's sends: `message` written within the waits of `conf`, its
    /// conduit's lock tried (`try_lock`) or waited for, and its room asked for or, where its
    /// sender holds it (`reserved`), not.
    #[cfg(wz_data_send)]
    fn send_within(
        &self,
        message: Outbound,
        body: crate::tx_buf::WireWriter<'_>,
        conf: &crate::session_init_params::TxQueueConf,
        try_lock: bool,
        reserved: bool,
    ) -> Result<crate::tx_deadline::PushOutcome, crate::send_wire_error::SendWireError> {
        use crate::tx_deadline::{PushDeadline, PushOutcome};
        if !self.link.transport_available.is_open() {
            return Err(crate::send_wire_error::SendWireError::TransportUnavailable);
        }
        let priority = self.conduit_of(message.conduit.priority);
        // A control message is a barrier, as the unicast dispatch makes it on its link: what the
        // link holds leaves before it, so a retraction never overtakes data sent before it that
        // still names what it retracts.
        if priority == Priority::Control {
            if let Some(driver) = self.link.hold() {
                crate::link::BoxedLinkDriver::tx_fence(&*driver);
            }
        }
        let mut deadline = if reserved {
            PushDeadline::covered(message.droppable(conf), conf)
        } else {
            PushDeadline::new(message.droppable(conf), conf)
        };
        let route = self.route();
        #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
        if message.express() {
            let _ = route.drain_ahead_of_express(priority, true, &mut BatchWait::keep());
        }
        let take = if try_lock {
            ConduitTake::Try(conf.held_drop)
        } else {
            ConduitTake::Wait
        };
        let pushed = match route.push(
            take,
            PushOn {
                priority,
                class: FrameClass::of(crate::reliability::Reliability::from_reliable_bool(
                    message.conduit.reliable,
                )),
                rides: message.conduit.rides,
                reserved,
                express: message.express(),
                #[cfg(feature = "link-loss-detail")]
                control: message.conduit.priority == Priority::Control,
                #[cfg(feature = "transport-lowlatency")]
                lean: false,
            },
            message.size,
            &mut deadline,
            body,
        ) {
            Pushed::Written(pushed) => pushed,
            // A chain is put down so only for a probe, which a group's sender is not.
            #[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
            Pushed::ChainPutDown => Ok(PushOutcome::Congested),
            Pushed::NotTaken => return Ok(PushOutcome::Held),
        };
        #[cfg(wz_bands_share_ring)]
        if message.express() {
            let _ = route.send_batches_before(priority, true);
        }
        // The group's walk is the unicast one, whose wire tells a loss, and a group's sender counts
        // what it handed its socket as sent, as a group's own wire tells none
        // (`send_place::PlaceWire::TELLS_LOSS`); one its socket let go for want of room the place
        // answers congested (`RouteGroup::gives_up`).
        pushed.map(|outcome| match outcome {
            PushOutcome::Lost => PushOutcome::Pushed,
            outcome => outcome,
        })
    }

    /// Whether a sender holds one of the group's conduits now: staging its message, writing its
    /// frame or waiting for room for it. A message the group's own dispatch answered meanwhile on
    /// the same task would take a conduit a second time, which no lock of a cooperative runtime
    /// allows, so a task that steps the group beside its senders reads no input while this answers
    /// `true` and leaves the input in the socket for its next step.
    #[cfg(wz_data_send)]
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
        self.flush_open();
    }

    /// The walk of a flush and a stop: a frame the group's link has no room for waits as its
    /// messages do ([`BatchWait::of_queue`]) where that link waits in the call, and is let go past
    /// that or at once.
    #[cfg(feature = "transport-batching")]
    fn flush_open(&self) {
        let route = self.route();
        #[cfg(wz_data_send)]
        let mut wait = if route.links_wait() {
            BatchWait::of_queue(&self.tx_queue, 0)
        } else {
            BatchWait::give_up()
        };
        #[cfg(not(wz_data_send))]
        let mut wait = BatchWait::give_up();
        route.drain_conduits(&|_| true, true, &mut wait);
    }

    /// Close the batch window and hand every conduit's open frame to the link (zenoh-pico
    /// `zp_batch_stop`), closed first, so a send racing the stop leaves alone.
    #[cfg(feature = "transport-batching")]
    pub fn batch_stop(&self) {
        self.tx
            .conduits
            .close_and_drain(WINDOW_CALLER, || self.flush_open());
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
#[derive(Debug)]
pub struct BatchTx {
    /// This conduit's send place: its batch, written where its link lends, and its numbers.
    #[cfg(wz_data_send)]
    pub(crate) place: crate::send_place::SendPlace<PlaceLend, 1>,
    /// This conduit's next number on each channel, in a build that sends no network message: a
    /// sender's door to them is all that numbers its frames.
    #[cfg(not(wz_data_send))]
    sn: crate::sn::ConduitSn,
}

/// A conduit with nothing staged, whose first frame on either channel is numbered zero: what a
/// runtime's own lock of a conduit is made over where no session numbers it.
impl Default for BatchTx {
    fn default() -> Self {
        Self::numbered_from(0, cfg!(wz_link_keeps))
    }
}

impl BatchTx {
    /// A conduit with nothing staged, whose first frame on either channel is numbered
    /// `initial_sn`. Its frames are cut by what each sender states (`SendPlace::frame_by`): the
    /// conduit is the place's own, mapped by the sender, and the link compresses what it is handed.
    /// Whether it `keeps` a batch its link has no room to begin.
    fn numbered_from(initial_sn: u64, keeps: bool) -> Self {
        #[cfg(not(wz_data_send))]
        let _ = keeps;
        Self {
            #[cfg(wz_data_send)]
            place: crate::send_place::SendPlace::numbered(
                PlaceLend::new(),
                crate::sn::ConduitSn::new(crate::sn::from_wire(initial_sn), crate::sn::Sn::MAX),
                GroupTxLimits {
                    frame_budget: 0,
                    sn_mask: crate::sn::Sn::MAX,
                    qos: true,
                    compresses: false,
                },
                keeps,
            ),
            #[cfg(not(wz_data_send))]
            sn: crate::sn::ConduitSn::new(crate::sn::from_wire(initial_sn), crate::sn::Sn::MAX),
        }
    }

    /// This conduit's next number on each channel.
    pub(crate) fn numbers(&self) -> &crate::sn::ConduitSn {
        #[cfg(wz_data_send)]
        {
            self.place.numbers()
        }
        #[cfg(not(wz_data_send))]
        {
            &self.sn
        }
    }

    /// This conduit's next number on each channel, to take one or start them again.
    pub(crate) fn numbers_mut(&mut self) -> &mut crate::sn::ConduitSn {
        #[cfg(wz_data_send)]
        {
            self.place.numbers_mut()
        }
        #[cfg(not(wz_data_send))]
        {
            &mut self.sn
        }
    }

    /// The stage back to its initial state and the numbers to `initial_sn`, the counts kept.
    /// The reopen path's, and gated as it is: a slot the batch held was given back first.
    #[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
    fn reset(&mut self, initial_sn: u64) {
        self.numbers_mut()
            .start_at(crate::sn::from_wire(initial_sn));
        #[cfg(wz_data_send)]
        self.place.lose_batch();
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
#[cfg(not(wz_ring_place))]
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
#[cfg(not(wz_ring_place))]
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
    feature = "session-unicast",
    wz_data_send
))]
#[cfg(not(wz_ring_place))]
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
#[cfg(not(wz_ring_place))]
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

#[cfg(all(
    feature = "transport-tx-lend",
    feature = "session-unicast",
    wz_data_send
))]
#[cfg(not(wz_ring_place))]
impl FrameLendCounts {
    fn add(&mut self, other: &Self) {
        self.slot_frames = self.slot_frames.wrapping_add(other.slot_frames);
        self.heap_frames = self.heap_frames.wrapping_add(other.heap_frames);
    }
}

/// What one lend came to (`TxRoute::send_lent_on`): the message left as the slot, or was refused
/// one it could be written in.
#[cfg(all(
    feature = "tx-lend-only",
    feature = "session-unicast",
    any(feature = "codec-init-body", feature = "codec-open-body"),
    any(feature = "session-unicast-open", feature = "session-unicast-accept")
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lend {
    /// Sent as the slot.
    Sent,
    /// Written in the record its link lent, which the link let go of unwritten: a build whose
    /// lends are its link's ring records alone.
    #[cfg(wz_ring_place)]
    Dropped,
    /// No slot was lent, or the one lent was given back unsent, too short for the message: counted
    /// as the refusal it is.
    Refused,
}

/// What writes one message or frame into the bytes a link lends (`TxRoute::send_lent_on`),
/// handed over as a trait object so the send is one body whatever it
/// writes. A trait of its own and not `dyn Fn`: a closure's `dyn Fn` table also holds its
/// `FnOnce` shim, which carries a second copy of the writer's body.
#[cfg(all(
    feature = "tx-lend-only",
    feature = "session-unicast",
    any(feature = "codec-init-body", feature = "codec-open-body"),
    any(feature = "session-unicast-open", feature = "session-unicast-accept")
))]
pub(crate) trait LentWrite {
    /// Write it into `room`, the bytes lent: how many of them it is, or why it is refused.
    fn write_lent(&self, room: &mut [u8]) -> Result<usize, sce_forge_runtime::codec::CodecError>;
}

/// A closure that writes its message into the bytes lent.
#[cfg(all(
    feature = "tx-lend-only",
    feature = "session-unicast",
    any(feature = "codec-init-body", feature = "codec-open-body"),
    any(feature = "session-unicast-open", feature = "session-unicast-accept")
))]
impl<F> LentWrite for F
where
    F: Fn(&mut [u8]) -> Result<usize, sce_forge_runtime::codec::CodecError>,
{
    fn write_lent(&self, room: &mut [u8]) -> Result<usize, sce_forge_runtime::codec::CodecError> {
        self(room)
    }
}

/// `write` as a [`LentWrite`]: a closure handed to a lend is written here, where its argument's
/// type comes from the bound, and not where a `dyn LentWrite` is expected, which names none.
#[cfg(all(
    feature = "tx-lend-only",
    feature = "session-unicast",
    any(feature = "codec-init-body", feature = "codec-open-body"),
    any(feature = "session-unicast-open", feature = "session-unicast-accept")
))]
pub(crate) fn lent_write<F>(write: F) -> F
where
    F: Fn(&mut [u8]) -> Result<usize, sce_forge_runtime::codec::CodecError>,
{
    write
}

/// The link a slot lent with a room was lent by, kept as the routing gave it: a session's own link
/// by its borrow, a link of an aggregated session's set by its share.
#[cfg(all(feature = "transport-tx-lend", wz_data_send, not(wz_ring_place)))]
enum LentOn<'a, R: SessionRuntime> {
    Own(&'a LinkTx<R>),
    #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
    Set(R::Shared<crate::session_actions::LinkState<R>>),
}

#[cfg(all(feature = "transport-tx-lend", wz_data_send, not(wz_ring_place)))]
impl<R: SessionRuntime> LentOn<'_, R> {
    fn tx(&self) -> &LinkTx<R> {
        match self {
            LentOn::Own(link) => link,
            #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
            LentOn::Set(link) => &link.tx,
        }
    }
}

#[cfg(all(
    feature = "transport-batching",
    feature = "transport-tx-lend",
    feature = "session-unicast",
    wz_data_send
))]
#[cfg(not(wz_ring_place))]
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
    any(feature = "session-unicast", wz_data_send)
))]
pub(crate) const WINDOW_LINK: u64 = 1 << 1;
/// The face's read holds the replies it sends in their conduits' open frames
/// (`SessionLinkActions::hold_replies`). Joined by replies alone: every other message is sent
/// at once, after what the replies left open, so a hold opens no window for them.
#[cfg(all(
    feature = "transport-batching",
    any(feature = "session-unicast", wz_data_send)
))]
pub(crate) const WINDOW_REPLIES: u64 = 1 << 2;
/// Whether a face's read holds its replies at all (`query-replies-with-final`): read as a constant,
/// so a build without it raises no hold and its replies' conduits are never held.
#[cfg(all(feature = "transport-batching", feature = "session-unicast"))]
pub(crate) const REPLIES_HOLD: bool = cfg!(feature = "query-replies-with-final");
/// A link let go of a frame while the face held its replies, or of what the hold left open as it
/// ended, so a reply told as sent may be on no wire: no window, a mark beside them, raised by the
/// send that learns it and taken by the hold's end (`SessionLinkActions::release_replies`).
#[cfg(all(feature = "transport-batching", feature = "session-unicast"))]
pub(crate) const REPLIES_LOST: u64 = 1 << 3;
/// A window of messages all of one sender, who says them again where one of their batches finds no
/// room (`SessionLinkActions::begin_told_window`), and its mark that one did, which every message
/// after it is refused by.
#[cfg(wz_told_window)]
const WINDOW_TOLD: u64 = 1 << 4;
#[cfg(wz_told_window)]
const TOLD_REFUSED: u64 = 1 << 5;
/// That window is a turn of one frame (`SessionLinkActions::begin_told_turn`): the message that fills it is
/// refused as one that finds no room is.
#[cfg(wz_told_window)]
const TOLD_TURN: u64 = 1 << 8;
/// A burst stands whose every frame left as it was sent (`ResponseSink::begin_burst`): no window, a
/// mark beside its owner's, lowered by a send that let go of a frame of it and read as it ends.
#[cfg(all(feature = "transport-batching", wz_data_send))]
const BURST_WHOLE: u64 = 1 << 6;
/// The windows every message joins.
#[cfg(all(feature = "transport-batching", wz_data_send))]
const WINDOWS_OF_ALL: u64 = {
    #[cfg(wz_told_window)]
    let told = WINDOW_TOLD;
    #[cfg(not(wz_told_window))]
    let told = 0;
    WINDOW_CALLER | WINDOW_LINK | told
};
/// A flush found no room for a conduit's batch, which stays open whatever window left it so: no
/// window, a mark beside them, lowered by the next flush of every conduit.
#[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
const LEFT_OPEN: u64 = 1 << 7;
/// One drain under way of a window just closed, counted above the window bits: while one is, a
/// frame the window left open may still stand in a conduit the drain has not reached.
#[cfg(feature = "transport-batching")]
const WINDOW_DRAINING: u64 = 1 << 9;

/// Whether a message joins its conduit's open frame under `windows` (one read of the word):
/// inside a window every message joins, or, for a reply, as `rides` says, inside the hold of
/// the replies. Gated as the emit chokepoint that reads it.
#[cfg(all(feature = "transport-batching", wz_data_send))]
fn window_joins(windows: u64, rides: crate::send_place::Rides) -> bool {
    windows & WINDOWS_OF_ALL != 0 || (rides.is_held() && windows & WINDOW_REPLIES != 0)
}

// What a message's conduit and the push on it have in common lies at the same bytes of both.
#[cfg(wz_data_send)]
const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(Conduit, reliable) == offset_of!(PushOn, class));
    assert!(offset_of!(Conduit, rides) == offset_of!(PushOn, rides));
};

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

/// When the window the session's senders pace was last written, before its first write: a sender
/// then finds the link quiet whatever the clock reads.
#[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
const NEVER_WRITTEN: u64 = u64::MAX;

/// The link's window where the session's own senders write it
/// (`SessionLinkActions::pace_link_window`), for a link with no writer of its own to pull what the
/// session stages: whether they pace it, when it was last written, what the link had heard by then,
/// whether a sender left a frame in it that no write carries yet, and the wake of the thread that
/// writes such a frame when no sender does.
#[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
struct PacedWindow<R: SessionRuntime> {
    /// Read by every send that stages into the window.
    on: R::Flag,
    /// On the session's clock in microseconds, [`NEVER_WRITTEN`] before the first write.
    written_us: R::Word,
    /// The transport messages the link received while the window was paced, counted one each:
    /// what tells a sender that answers what it heard from a sender of a stream.
    heard: R::Word,
    /// [`Self::heard`] as the window's last write found it.
    heard_at_write: R::Word,
    owed: R::Flag,
    wake: PacedWake,
}

#[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
impl<R: SessionRuntime> PacedWindow<R> {
    fn new() -> Self {
        Self {
            on: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            written_us: <R::Word as crate::runtime_cell::WordCell>::new(NEVER_WRITTEN),
            heard: <R::Word as crate::runtime_cell::WordCell>::new(0),
            heard_at_write: <R::Word as crate::runtime_cell::WordCell>::new(0),
            owed: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            wake: PacedWake::new(),
        }
    }
}

/// The wake of a paced window's flusher, kept once and for the session's life: the sender that
/// leaves the first frame owed reads it under no lock the session's other holders share (its own
/// face's alone, where the faces send apart), so it is written once and never moved or let go of
/// while the window stands.
#[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
struct PacedWake(core::sync::atomic::AtomicPtr<alloc::sync::Arc<dyn Fn() + Send + Sync>>);

#[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
impl PacedWake {
    fn new() -> Self {
        Self(core::sync::atomic::AtomicPtr::new(core::ptr::null_mut()))
    }

    /// Keep `wake` where no wake is kept; one already kept stays.
    fn keep(&self, wake: alloc::sync::Arc<dyn Fn() + Send + Sync>) {
        let boxed = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(wake));
        if self
            .0
            .compare_exchange(
                core::ptr::null_mut(),
                boxed,
                core::sync::atomic::Ordering::AcqRel,
                core::sync::atomic::Ordering::Acquire,
            )
            .is_err()
        {
            // SAFETY: `boxed` came from `Box::into_raw` above and was not published.
            drop(unsafe { alloc::boxed::Box::from_raw(boxed) });
        }
    }

    /// Call the kept wake, where one is.
    fn wake(&self) {
        let kept = self.0.load(core::sync::atomic::Ordering::Acquire);
        // SAFETY: a pointer that is not null was published by `keep` from `Box::into_raw` and is
        // let go of only by `drop`, which no borrow of `self` outlives.
        if let Some(wake) = unsafe { kept.as_ref() } {
            wake();
        }
    }
}

#[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
impl Drop for PacedWake {
    fn drop(&mut self) {
        let kept = *self.0.get_mut();
        if !kept.is_null() {
            // SAFETY: published by `keep` from `Box::into_raw`, and this is its one release.
            drop(unsafe { alloc::boxed::Box::from_raw(kept) });
        }
    }
}

/// The numbers the next frames of a group's link take, each channel of each conduit's: what a join of
/// the group goes on from where the one before it left off, so no member that kept its row hears a
/// number again. zenoh reads no number off a known member's JOIN
/// (`io/zenoh-transport/src/multicast/rx.rs` @ `fn handle_join_from_peer(`) and drops each frame
/// behind the last it heard (`io/zenoh-transport/src/multicast/rx.rs` @ `fn verify_sn(`);
/// zenoh-pico takes those the JOIN states (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
/// `_z_conduit_sn_list_copy(&entry->_sn_rx_sns, &msg->_next_sn);`).
#[cfg(feature = "session-multicast")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NextNumbers([[crate::sn::Sn; 2]; TX_CONDUITS]);

#[cfg(feature = "session-multicast")]
impl NextNumbers {
    /// Those of a link that sent nothing, whose first frame on every channel is numbered `initial_sn`.
    pub fn from_origin(initial_sn: u64) -> Self {
        Self([[crate::sn::from_wire(initial_sn); 2]; TX_CONDUITS])
    }
}

/// R2920 — the session's TX conduits: one [`BatchTx`] behind its own lock
/// per priority (one in all, without `transport-qos`), and the batching
/// windows they share.
///
/// Laid out as declared (`repr(C)`), what every send reads and writes last (`peer_row`, "Lines").
#[repr(C)]
pub struct TxConduits<R: SessionRuntime> {
    /// The link's window where the session's own senders write it.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
    paced: PacedWindow<R>,
    /// Each held as [`HeldConduit`] says: a send, the link's writer and the read's own sends reach it,
    /// and a dropping send reads a failed try of it.
    conduits: [HeldConduit<R>; TX_CONDUITS],
    /// The face's send windows, a bit each in one word, so a message's send reads every one of
    /// them with one load: the caller's ([`WINDOW_CALLER`]), the link's writer's
    /// (`WINDOW_LINK`) and the hold of the replies (`WINDOW_REPLIES`), with the mark of a held
    /// frame lost (`REPLIES_LOST`) and the drains under way of a window just closed above them ([`WINDOW_DRAINING`]). The runtime's word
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
    /// A conduit's place may keep a batch its link had no room to begin (`SendPlace::offer_held`):
    /// raised as a link answers so, and as a conduit cuts a chain its peer is to be told of
    /// (`SendPlace::tell_cut_end`), lowered by the walk that offers the kept batches again
    /// ([`TxRoute::offer_kept`]), and raised again where one is still kept. Raised with nothing
    /// kept costs the next walk a try of each conduit; lowered with one kept would leave it to
    /// the next push on its conduit, which is why only the walk lowers it, before it looks.
    #[cfg(wz_step_offers)]
    kept: R::Flag,
    /// Per conduit, whether a SENDER holds it: one staging its message, writing its frame or
    /// waiting for room for it ([`SenderInside`]). A conduit is also held by what is not a
    /// sender (the writer's flush of what is staged, a drain), and that holder lets go once it
    /// has written. zenoh-pico's dropping send gives up only on a transmit lock another send
    /// holds (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`), so a
    /// profile that drops at once (`HeldDrop::DropAtOnce`) reads this to tell the two apart.
    #[cfg(wz_data_send)]
    sending: [R::Flag; TX_CONDUITS],
    /// The link writes each message as a frame of its own (`link-settings`): no window opens on
    /// it, whoever asks, so nothing a sender stages waits in an open frame. Raised once, before
    /// the link's first send, and never lowered: a reopen keeps the statement it was made by.
    #[cfg(all(feature = "transport-batching", feature = "link-settings"))]
    unbatched: R::Flag,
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
#[cfg(wz_data_send)]
struct SenderInside<'a, F: crate::runtime_cell::FlagCell>(&'a F);

#[cfg(wz_data_send)]
impl<'a, F: crate::runtime_cell::FlagCell> SenderInside<'a, F> {
    fn mark(flag: &'a F) -> Self {
        flag.store(true, core::sync::atomic::Ordering::Relaxed);
        Self(flag)
    }
}

#[cfg(wz_data_send)]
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

/// A transmit conduit as the session holds it. Every send on a link, the read's own among them,
/// is made under one lock of the link's, as zenoh-pico makes each under `_mutex_tx`
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `z_result_t _z_transport_tx_send_t_msg(_z_transport_common_t *ztc, const _z_transport_message_t *t_msg,`),
/// so the conduit is a value that lock keeps, held as the rest of the session's, with no lock of
/// its own.
type HeldConduit<R> = <R as wz_runtime_core::Runtime>::Mutex<BatchTx>;

/// An empty conduit whose channels' first frames are numbered `initial_sn`.
fn new_conduit<R: SessionRuntime>(initial_sn: u64) -> HeldConduit<R> {
    // A batch its link has no room to begin is kept and offered again: a link answers so while it
    // writes the rest of an earlier frame, which is no room a wait under the conduit's lock would make.
    // A build whose links keep none, and a session whose every send ends in its call, waits for the
    // link's room before it writes or as it does.
    let keeps = cfg!(wz_link_keeps) && !R::SENDS_END_IN_CALL;
    R::new_mutex_held_across_waits(BatchTx::numbered_from(initial_sn, keeps))
}

/// Run `f` on the batch of `conduit`, waiting for its holder.
#[inline(always)]
fn hold_conduit<R: SessionRuntime, U>(
    conduit: &HeldConduit<R>,
    f: impl FnOnce(&mut BatchTx) -> U,
) -> U {
    R::with_mutex_mut(conduit, f)
}

/// [`hold_conduit`] that waits for no holder: `None`, and `f` not run, where another has it.
// Built where one of its takers is: `try_with_conduit`, `room_is_owed` (`wz_chain_to_end`),
// and the kept chain's two asks, which only a data send that cuts chains makes.
#[cfg(any(
    feature = "transport-batching",
    wz_step_offers,
    wz_chain_to_end,
    all(
        feature = "tx-kept-chain",
        feature = "storage-profile",
        feature = "session-unicast",
        feature = "transport-fragmentation",
        wz_data_send
    )
))]
#[inline(always)]
fn try_conduit<R: SessionRuntime, U>(
    conduit: &HeldConduit<R>,
    f: impl FnOnce(&mut BatchTx) -> U,
) -> Option<U> {
    R::try_with_mutex_mut(conduit, f)
}

/// [`hold_conduit`] where `wait`, [`try_conduit`] otherwise: a send's take (`TxRoute::push`),
/// which chooses at run time whether it waits.
#[cfg(wz_data_send)]
#[inline(always)]
fn take_conduit<R: SessionRuntime, U>(
    conduit: &HeldConduit<R>,
    wait: bool,
    f: impl FnOnce(&mut BatchTx) -> U,
) -> Option<U> {
    R::take_mutex_mut(conduit, wait, f)
}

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
    /// Every conduit empty, each channel's first frame numbered `initial_sn`.
    fn new(initial_sn: u64) -> Self {
        Self {
            #[cfg(feature = "transport-batching")]
            window: <R::Word as crate::runtime_cell::WordCell>::new(0),
            #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
            control_open: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            #[cfg(wz_step_offers)]
            kept: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
            // A blocking sender keeps its conduit while it waits for room (a chain's fragments
            // keep their sequence numbers), and a probe takes it without waiting
            // (`DispatchStage::PROBE`): what holds it is held across a wait for an event.
            conduits: core::array::from_fn(|_| new_conduit::<R>(initial_sn)),
            #[cfg(wz_data_send)]
            sending: core::array::from_fn(|_| {
                <R::Flag as crate::runtime_cell::FlagCell>::new(false)
            }),
            #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
            paced: PacedWindow::new(),
            #[cfg(all(feature = "transport-batching", feature = "link-settings"))]
            unbatched: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
        }
    }

    /// Whether a sender holds the conduit `priority` rides: the conduit's `sending` flag.
    #[cfg(wz_data_send)]
    pub(crate) fn sender_flag(&self, priority: Priority) -> &R::Flag {
        conduit_row(&self.sending, priority)
    }

    /// Whether a conduit's place keeps a chain for `sender` (`SendPlace::keeps_chain_for`). A
    /// conduit another holds now is not waited for: the one who asks holds its face's place, which
    /// a sender takes before any conduit, and asks again on its next pass, so a conduit held now
    /// answers for no chain.
    // Asked only by the session's actions (`SessionLinkActions::keeps_chain_for`), which a build
    // has under its storage profile with unicast sessions.
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "storage-profile",
        feature = "session-unicast"
    ))]
    pub(crate) fn keeps_chain_for(&self, sender: u64) -> bool {
        #[cfg(all(feature = "transport-fragmentation", wz_data_send))]
        {
            self.conduits.iter().any(|conduit| {
                try_conduit::<R, _>(conduit, |batch| batch.place.keeps_chain_for(sender))
                    .unwrap_or(false)
            })
        }
        #[cfg(not(all(feature = "transport-fragmentation", wz_data_send)))]
        {
            let _ = sender;
            false
        }
    }

    /// Have the chain any conduit's place keeps under a name `of` answers for be kept under `to`
    /// (`SendPlace::give_chain`), a conduit another holds now waited for.
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "storage-profile",
        feature = "session-unicast"
    ))]
    pub(crate) fn give_chain(&self, of: &dyn Fn(u64) -> bool, to: u64) {
        #[cfg(all(feature = "transport-fragmentation", wz_data_send))]
        for conduit in self.conduits.iter() {
            hold_conduit::<R, _>(conduit, |batch| batch.place.give_chain(of, to));
        }
        #[cfg(not(all(feature = "transport-fragmentation", wz_data_send)))]
        let _ = (of, to);
    }

    /// Whether a conduit's place keeps a chain under a name `of` answers for
    /// (`SendPlace::keeps_chain_of`). A conduit another holds now answers for none, as for
    /// [`Self::keeps_chain_for`].
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "storage-profile",
        feature = "session-unicast"
    ))]
    pub(crate) fn keeps_chain_of(&self, of: &dyn Fn(u64) -> bool) -> bool {
        #[cfg(all(feature = "transport-fragmentation", wz_data_send))]
        {
            self.conduits.iter().any(|conduit| {
                try_conduit::<R, _>(conduit, |batch| batch.place.keeps_chain_of(of))
                    .unwrap_or(false)
            })
        }
        #[cfg(not(all(feature = "transport-fragmentation", wz_data_send)))]
        {
            let _ = of;
            false
        }
    }

    /// Whether the conduit `priority` rides owes its link's next room to what its place keeps
    /// (`SendPlace::room_is_owed`). A conduit another holds now answers no, as for
    /// [`Self::keeps_chain_for`].
    #[cfg(wz_chain_to_end)]
    pub(crate) fn room_is_owed(&self, priority: Priority) -> bool {
        try_conduit::<R, _>(conduit_row(&self.conduits, priority), |batch| {
            batch.place.room_is_owed()
        })
        .unwrap_or(false)
    }

    /// How far the counts of every conduit are on in all ([`crate::sn::PlaceSn::numbered`]), each read
    /// under its conduit's lock.
    #[cfg(feature = "session-unicast")]
    pub(crate) fn numbered(&self) -> crate::sn::Sn {
        self.conduits.iter().fold(0, |sum: crate::sn::Sn, conduit| {
            sum.wrapping_add(hold_conduit::<R, _>(conduit, |batch| {
                batch.numbers().numbered()
            }))
        })
    }

    /// How many frames every conduit numbered since each of its counts began at `origin`, each read under
    /// its conduit's lock: `None` where one holds a batch, whose frame takes its number as it leaves.
    #[cfg(wz_counts_own_frames)]
    pub(crate) fn numbered_since(&self, origin: crate::sn::Sn) -> Option<crate::sn::Sn> {
        self.conduits
            .iter()
            .try_fold(0, |sum: crate::sn::Sn, conduit| {
                hold_conduit::<R, _>(conduit, |batch| {
                    (!batch.place.holds_batch())
                        .then(|| sum.wrapping_add(batch.numbers().numbered_since(origin)))
                })
            })
    }

    /// How many fragments left of the chain a conduit's place keeps for `sender`
    /// (`SendPlace::kept_chain_sent`), the most of any conduit's, `None` where none keeps one. A
    /// conduit another holds now answers for no chain, as for [`Self::keeps_chain_for`].
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "storage-profile",
        feature = "session-unicast"
    ))]
    pub(crate) fn kept_chain_sent(&self, sender: u64) -> Option<usize> {
        #[cfg(all(feature = "transport-fragmentation", wz_data_send))]
        {
            self.conduits
                .iter()
                .filter_map(|conduit| {
                    try_conduit::<R, _>(conduit, |batch| batch.place.kept_chain_sent(sender))
                        .flatten()
                })
                .max()
        }
        #[cfg(not(all(feature = "transport-fragmentation", wz_data_send)))]
        {
            let _ = sender;
            None
        }
    }

    /// Keep no batch the link refuses, on any conduit ([`crate::send_place::SendPlace`]): a group's.
    #[cfg(wz_group_keeps_none)]
    pub(crate) fn keeps_none(&self) {
        for conduit in &self.conduits {
            hold_conduit::<R, _>(conduit, |open| open.place.keeps_none());
        }
    }

    /// Run `f` on the conduit `priority` rides, waiting for a holder where the conduit keeps a lock
    /// of its own ([`HeldConduit`]). See [`Self::conduit_of`] for which conduit that is.
    #[inline(always)]
    pub(crate) fn with_conduit<U>(
        &self,
        priority: Priority,
        f: impl FnOnce(&mut BatchTx) -> U,
    ) -> U {
        hold_conduit::<R, _>(Self::conduit_of(&self.conduits, priority), f)
    }

    /// [`Self::with_conduit`] that waits for no holder: `None`, and `f` not run, where another
    /// holds the conduit now. Its takers are a batch's drain and the offer of what a link kept
    /// (`TxRoute::offer_kept`); a send's take is [`Self::take_conduit`].
    #[cfg(any(feature = "transport-batching", wz_step_offers))]
    #[inline(always)]
    pub(crate) fn try_with_conduit<U>(
        &self,
        priority: Priority,
        f: impl FnOnce(&mut BatchTx) -> U,
    ) -> Option<U> {
        try_conduit::<R, _>(Self::conduit_of(&self.conduits, priority), f)
    }

    /// [`Self::with_conduit`] where `wait`, [`Self::try_with_conduit`] otherwise, with `f` run in
    /// one place ([`take_conduit`]): a send's take of its conduit (`TxRoute::push`).
    #[cfg(wz_data_send)]
    #[inline(always)]
    pub(crate) fn take_conduit<U>(
        &self,
        priority: Priority,
        wait: bool,
        f: impl FnOnce(&mut BatchTx) -> U,
    ) -> Option<U> {
        take_conduit::<R, _>(Self::conduit_of(&self.conduits, priority), wait, f)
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
    /// NOT negotiate QoS, because `SessionLinkActions::dispatch_network_message_of`
    /// forces `Priority::DEFAULT` there before reaching this seam.
    ///
    /// Read by every build: a group's JOIN reads each conduit under its lock
    /// (`GroupTx::advertise`) whether or not the build sends a network message.
    #[inline(always)]
    fn conduit_of(conduits: &[HeldConduit<R>; TX_CONDUITS], priority: Priority) -> &HeldConduit<R> {
        conduit_row(conduits, priority)
    }

    /// `priority` -> conduit index. The wire priority byte IS the index under
    /// `transport-qos` (`Priority::wire_byte`, 0..=7 ascending from `Control`),
    /// so index order IS wire-priority order and the ascending walk in
    /// `SessionLinkActions::flush_open_batch` is zenoh's strict-priority
    /// drain (`pipeline.rs` pulls `for prio in 0..NUM_PRIO`). Off the feature
    /// every priority collapses onto the single conduit.
    // Its readers are the batching paths of a build that sends network messages (the drains ahead of
    // a message, `SessionLinkActions::sent_ahead`), `flush_conduit`'s Control mark under `transport-qos` and its close of a lent
    // frame under `transport-tx-lend`, and the slot record of a lent batch (`LinkLend`), which a
    // build whose batch is its link's ring record keeps none of (`wz_ring_place`).
    #[cfg(any(
        all(feature = "transport-batching", feature = "transport-qos"),
        all(feature = "transport-tx-lend", not(wz_ring_place), wz_data_send)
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
    #[cfg(any(
        feature = "transport-batching",
        all(feature = "session-multicast", feature = "session-unicast"),
        wz_step_offers
    ))]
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
        wz_data_send
    ))]
    pub(crate) fn is_active(&self) -> bool {
        self.windows() & (WINDOW_CALLER | WINDOW_LINK) != 0
    }

    /// The face's windows as they stand (the `window` field), in one load.
    #[cfg(all(
        feature = "transport-batching",
        any(feature = "session-unicast", wz_data_send)
    ))]
    fn windows(&self) -> u64 {
        crate::runtime_cell::WordCell::load(&self.window, core::sync::atomic::Ordering::SeqCst)
    }

    /// Whether a frame may stand open in a conduit: a window is open, a drain of one just closed
    /// is under way, or its link had no room for it as it was flushed ([`LEFT_OPEN`], or a place
    /// that keeps it). Otherwise each
    /// message left in the call that sent it, and a walk of the conduits finds nothing.
    #[cfg(all(
        feature = "transport-qos",
        feature = "transport-batching",
        wz_data_send
    ))]
    pub(crate) fn may_hold_open(&self) -> bool {
        #[cfg(wz_step_offers)]
        let kept = self.kept();
        #[cfg(not(wz_step_offers))]
        let kept = false;
        self.windows() != 0 || kept
    }

    /// Open (`open`) or close the window `bit`, the others left as they are: whether this call
    /// changed it.
    #[cfg(feature = "transport-batching")]
    pub(crate) fn set_window(&self, bit: u64, open: bool) -> bool {
        #[cfg(feature = "link-settings")]
        if open && self.unbatched() {
            return false;
        }
        set_window(&self.window, bit, open)
    }

    /// Open no window on this link from now on ([`Self::unbatched`]).
    #[cfg(all(feature = "transport-batching", feature = "link-settings"))]
    pub(crate) fn unbatch(&self) {
        crate::runtime_cell::FlagCell::store(
            &self.unbatched,
            true,
            core::sync::atomic::Ordering::SeqCst,
        );
    }

    /// Whether the link writes each message as a frame of its own, every window shut to it.
    #[cfg(all(feature = "transport-batching", feature = "link-settings"))]
    pub(crate) fn unbatched(&self) -> bool {
        crate::runtime_cell::FlagCell::load(&self.unbatched, core::sync::atomic::Ordering::SeqCst)
    }

    /// Open the window answered as one ([`WINDOW_TOLD`]), a `turn` of one frame or as long as its
    /// messages are, where the link has `room`, and refuse its messages from the first where it has none.
    #[cfg(wz_told_window)]
    pub(crate) fn begin_told(&self, room: bool, turn: bool) {
        let window = match (room, turn) {
            (false, _) => TOLD_REFUSED,
            (true, false) => WINDOW_TOLD,
            (true, true) => WINDOW_TOLD | TOLD_TURN,
        };
        self.set_window(window, true);
    }

    /// Whether that window is open.
    #[cfg(wz_told_window)]
    fn told_open(&self) -> bool {
        self.windows() & WINDOW_TOLD != 0
    }

    /// Whether a message of that window found no room, so that none after it leaves.
    #[cfg(wz_told_window)]
    pub(crate) fn told_refused(&self) -> bool {
        self.windows() & TOLD_REFUSED != 0
    }

    /// A message found no room, which refuses the rest of that window where it is open.
    #[cfg(wz_told_window)]
    #[cold]
    pub(crate) fn refuse_told(&self) {
        if self.told_open() {
            self.set_window(TOLD_REFUSED, true);
        }
    }

    /// Close the window `bit` and run `drain`, which sends what it left open, counted as a drain
    /// under way from the close to the drain's end.
    #[cfg(feature = "transport-batching")]
    pub(crate) fn close_and_drain(&self, bit: u64, drain: impl FnOnce()) {
        close_and_drain(&self.window, bit, drain);
    }

    /// Open or close the caller's window: whether this call changed it.
    #[cfg(feature = "transport-batching")]
    pub(crate) fn set_active(&self, active: bool) -> bool {
        self.set_window(WINDOW_CALLER, active)
    }

    /// Open the caller's window for a burst, whole so far ([`BURST_WHOLE`]).
    #[cfg(all(feature = "transport-batching", wz_data_send))]
    pub(crate) fn begin_burst(&self) {
        // Said of a link that batches nothing too, whose burst loses no frame it held.
        set_window(&self.window, BURST_WHOLE, true);
        self.set_active(true);
    }

    /// A frame of the burst that stands, where one does, was let go with messages answered as sent.
    #[cfg(all(feature = "transport-batching", wz_data_send))]
    #[cold]
    pub(crate) fn lose_burst(&self) {
        set_window(&self.window, BURST_WHOLE, false);
    }

    /// End the mark of the burst that stands: whether a send let go of a frame of it.
    #[cfg(all(feature = "transport-batching", wz_data_send))]
    pub(crate) fn end_burst(&self) -> bool {
        !set_window(&self.window, BURST_WHOLE, false)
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

    /// Whether the session's own senders write the link's window (`PacedWindow`): never in a
    /// build that has no such window.
    #[cfg(all(feature = "transport-batching", feature = "session-unicast"))]
    pub(crate) fn paced(&self) -> bool {
        #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
        {
            crate::runtime_cell::FlagCell::load(
                &self.paced.on,
                core::sync::atomic::Ordering::SeqCst,
            )
        }
        #[cfg(not(all(feature = "paced-window", target_has_atomic = "ptr")))]
        {
            false
        }
    }

    /// Open the link's window for the session's senders to pace, `wake` called when a sender
    /// leaves a frame in it where none was owed. The first wake given is the one kept.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
    pub(crate) fn pace(&self, wake: alloc::sync::Arc<dyn Fn() + Send + Sync>) {
        // An unbatched link's senders write each message themselves, so none is paced.
        #[cfg(feature = "link-settings")]
        if self.unbatched() {
            return;
        }
        self.paced.wake.keep(wake);
        crate::runtime_cell::FlagCell::store(
            &self.paced.on,
            true,
            core::sync::atomic::Ordering::SeqCst,
        );
        self.set_auto(true);
    }

    /// Close the window the senders paced and run `drain`, which writes what it holds, counted
    /// as a drain under way as a window closed by its caller is: nothing is owed after it.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
    pub(crate) fn end_pace(&self, drain: impl FnOnce()) {
        crate::runtime_cell::FlagCell::store(
            &self.paced.on,
            false,
            core::sync::atomic::Ordering::SeqCst,
        );
        self.close_and_drain(WINDOW_LINK, drain);
        crate::runtime_cell::FlagCell::store(
            &self.paced.owed,
            false,
            core::sync::atomic::Ordering::SeqCst,
        );
    }

    /// Whether a sender at `now_us` writes the paced window itself, `limit_us` the batching time
    /// limit: the window was never written, or its last write lies the quiet floor
    /// ([`crate::link::SENDER_QUIET_FLOOR_US`]) or more before and either the link received
    /// something since that write, a turn of a conversation, or the limit has passed, the longest
    /// a batch would wait anyway. A sender of a one-way stream has neither, however slowly it
    /// sends, so what it leaves is written by a batch that fills or by the thread the window's wake
    /// wakes at the limit, as the tokio engine's writer leaves a stream's messages to its batches
    /// (`a_sender_may_write`, `wz-runtime-tokio/src/writer_queue.rs`).
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr", wz_data_send))]
    pub(crate) fn paced_may_write(&self, now_us: u64, limit_us: u64) -> bool {
        use crate::runtime_cell::WordCell;
        let last = WordCell::load(&self.paced.written_us, core::sync::atomic::Ordering::SeqCst);
        if last == NEVER_WRITTEN {
            return true;
        }
        let quiet_us = now_us.saturating_sub(last);
        if quiet_us < crate::link::SENDER_QUIET_FLOOR_US {
            return false;
        }
        quiet_us >= limit_us
            || WordCell::load(&self.paced.heard, core::sync::atomic::Ordering::Relaxed)
                != WordCell::load(
                    &self.paced.heard_at_write,
                    core::sync::atomic::Ordering::Relaxed,
                )
    }

    /// The link received a transport message: counted where the window is paced, for
    /// `Self::paced_may_write`. One reader steps a face at a time, so the count has one writer.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
    #[inline]
    pub(crate) fn paced_heard(&self) {
        use crate::runtime_cell::{FlagCell, WordCell};
        if FlagCell::load(&self.paced.on, core::sync::atomic::Ordering::Relaxed) {
            let heard = WordCell::load(&self.paced.heard, core::sync::atomic::Ordering::Relaxed);
            WordCell::store(
                &self.paced.heard,
                heard.wrapping_add(1),
                core::sync::atomic::Ordering::Relaxed,
            );
        }
    }

    /// The paced window is written at `now_us`: nothing a sender left in it is owed any more.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
    pub(crate) fn paced_written(&self, now_us: u64) {
        crate::runtime_cell::FlagCell::store(
            &self.paced.owed,
            false,
            core::sync::atomic::Ordering::SeqCst,
        );
        crate::runtime_cell::WordCell::store(
            &self.paced.heard_at_write,
            crate::runtime_cell::WordCell::load(
                &self.paced.heard,
                core::sync::atomic::Ordering::Relaxed,
            ),
            core::sync::atomic::Ordering::Relaxed,
        );
        crate::runtime_cell::WordCell::store(
            &self.paced.written_us,
            now_us,
            core::sync::atomic::Ordering::SeqCst,
        );
    }

    /// A sender left a frame in the paced window that no write carries: the flusher is woken
    /// where nothing was owed before, so a burst wakes it once.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
    pub(crate) fn owe_paced(&self) {
        if self.paced_owed() {
            return;
        }
        crate::runtime_cell::FlagCell::store(
            &self.paced.owed,
            true,
            core::sync::atomic::Ordering::SeqCst,
        );
        self.paced.wake.wake();
    }

    /// Whether a sender left a frame in the paced window that no write carries yet.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
    pub(crate) fn paced_owed(&self) -> bool {
        crate::runtime_cell::FlagCell::load(&self.paced.owed, core::sync::atomic::Ordering::SeqCst)
    }

    /// Whether the face's read holds its replies ([`WINDOW_REPLIES`]). Gated as its readers: the
    /// conduit of a reply (`SessionLinkActions::dispatch_answer`), and the settle of a frame lost
    /// for room while the replies are held (`SessionLinkActions::settle_lost`).
    #[cfg(all(
        feature = "transport-batching",
        feature = "session-unicast",
        any(
            feature = "codec-response-final",
            all(
                feature = "codec-response",
                any(feature = "storage-profile", feature = "alloc")
            ),
            all(feature = "query-replies-with-final", wz_data_send)
        )
    ))]
    pub(crate) fn replies_held(&self) -> bool {
        self.windows() & WINDOW_REPLIES != 0
    }

    /// Whether a link let go of a frame of the replies the face holds ([`REPLIES_LOST`]).
    #[cfg(all(feature = "transport-batching", feature = "session-unicast"))]
    pub(crate) fn replies_lost(&self) -> bool {
        self.windows() & REPLIES_LOST != 0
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
        wz_data_send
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
        wz_data_send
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

    /// A conduit's place keeps a batch its link had no room to begin, or is to tell its peer of a
    /// chain cut short (the `kept` mark).
    #[cfg(wz_step_offers)]
    pub(crate) fn keeps_batch(&self) {
        crate::runtime_cell::FlagCell::store(
            &self.kept,
            true,
            core::sync::atomic::Ordering::SeqCst,
        );
    }

    /// Whether a conduit's batch waits to be offered again (the `kept` mark).
    #[cfg(wz_step_offers)]
    pub(crate) fn kept(&self) -> bool {
        crate::runtime_cell::FlagCell::load(&self.kept, core::sync::atomic::Ordering::SeqCst)
    }

    /// Lower the `kept` mark: whether it was raised, so a walk of the conduits is owed.
    #[cfg(wz_step_offers)]
    fn take_kept(&self) -> bool {
        let kept = self.kept();
        if kept {
            crate::runtime_cell::FlagCell::store(
                &self.kept,
                false,
                core::sync::atomic::Ordering::SeqCst,
            );
        }
        kept
    }

    /// Every conduit back to its initial state, the window closed. The
    /// reopen path's (`reset_for_reopen`), and gated as that arm is.
    #[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
    fn reset(&self, initial_sn: u64) {
        #[cfg(feature = "transport-batching")]
        self.set_active(false);
        for conduit in &self.conduits {
            hold_conduit::<R, _>(conduit, |batch| batch.reset(initial_sn));
        }
        #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
        self.control_taken();
    }

    /// The numbers the next frames take, each conduit's read under its lock.
    #[cfg(all(feature = "session-multicast", feature = "session-unicast"))]
    pub(crate) fn next_numbers(&self) -> NextNumbers {
        NextNumbers(core::array::from_fn(|idx| {
            let priority = Self::conduit_priority(idx);
            self.with_conduit(priority, |batch| {
                [false, true].map(|reliable| batch.numbers().count(priority, reliable))
            })
        }))
    }

    /// Number the next frames as `numbers` says, each conduit's under its lock.
    #[cfg(all(feature = "session-multicast", feature = "session-unicast"))]
    pub(crate) fn go_on_from(&self, numbers: &NextNumbers) {
        for (idx, counts) in numbers.0.iter().enumerate() {
            let priority = Self::conduit_priority(idx);
            self.with_conduit(priority, |batch| {
                batch.numbers_mut().go_on_from(priority, *counts);
            });
        }
    }

    /// Every conduit and channel's next frame numbered `initial_sn`, each under its lock.
    fn start_at(&self, initial_sn: u64) {
        for conduit in &self.conduits {
            hold_conduit::<R, _>(conduit, |batch| {
                batch
                    .numbers_mut()
                    .start_at(crate::sn::from_wire(initial_sn))
            });
        }
    }

    /// Where the conduits' batch frames were staged, summed over them: in a lent slot, or on the
    /// heap and why.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-tx-lend",
        feature = "session-unicast"
    ))]
    #[cfg(not(wz_ring_place))]
    pub(crate) fn batch_lend_counts(&self) -> BatchLendCounts {
        // A build that sends no network message has no place, and lends nothing.
        #[cfg(not(wz_data_send))]
        let sum = BatchLendCounts::default();
        #[cfg(wz_data_send)]
        let sum = self
            .conduits
            .iter()
            .fold(BatchLendCounts::default(), |mut sum, conduit| {
                hold_conduit::<R, _>(conduit, |batch| sum.add(&batch.place.lend().batch_counts()));
                sum
            });
        sum
    }

    /// Where the conduits' fragments were written, summed over them: in a lent slot, or on the
    /// heap and why.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "transport-tx-lend",
        feature = "session-unicast"
    ))]
    #[cfg(not(wz_ring_place))]
    pub(crate) fn fragment_lend_counts(&self) -> FragmentLendCounts {
        // A build that sends no network message has no place, and lends nothing.
        #[cfg(not(wz_data_send))]
        let sum = FragmentLendCounts::default();
        #[cfg(wz_data_send)]
        let sum = self
            .conduits
            .iter()
            .fold(FragmentLendCounts::default(), |mut sum, conduit| {
                hold_conduit::<R, _>(conduit, |batch| {
                    sum.add(&batch.place.lend().fragment_counts())
                });
                sum
            });
        sum
    }

    /// Where the conduits' frames sent whole, outside a batch window, were written, summed over
    /// them: in a lent slot, or on the heap.
    #[cfg(all(feature = "transport-tx-lend", feature = "session-unicast"))]
    #[cfg(not(wz_ring_place))]
    pub(crate) fn frame_lend_counts(&self) -> FrameLendCounts {
        // A build that sends no network message has no place, and lends nothing.
        #[cfg(not(wz_data_send))]
        let sum = FrameLendCounts::default();
        #[cfg(wz_data_send)]
        let sum = self
            .conduits
            .iter()
            .fold(FrameLendCounts::default(), |mut sum, conduit| {
                hold_conduit::<R, _>(conduit, |batch| sum.add(&batch.place.lend().frame_counts()));
                sum
            });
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

/// A transport message of a link that no frame carries, as it leaves its own link
/// ([`TxRoute::send_unframed`]): on which lane of the link's writer, and whether it overtakes
/// what the link holds.
///
/// R2919 — the lanes differ on purpose, as zenoh's do: a keepalive goes at
/// `crate::qos::Priority::Control` (zenoh's tx task writes it directly, ahead of any queued
/// batch — `io/zenoh-transport/src/unicast/universal/link.rs`
/// @ `let n = link.send(&message, Some(Priority::Control)).await?;`), and a close at
/// `Priority::Background`, BEHIND everything already queued, so the data a caller sent before
/// closing leaves before the close does (`io/zenoh-transport/src/unicast/universal/transport.rs`
/// @ `p.push_transport_message(msg, Priority::Background);`).
#[cfg(all(
    feature = "session-unicast",
    any(feature = "transport-keepalive", feature = "codec-close")
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unframed {
    /// A KeepAlive of the carriage `.0`: it takes no sequence number and overtakes what the
    /// link holds ([`BoxedLinkDriver::send_urgent`](crate::link::BoxedLinkDriver::send_urgent)). One
    /// that repeats a number overtakes nothing: it goes on a link whose frames leave in the order
    /// they are handed over (`SessionLinkActions::send_repeated_number`).
    #[cfg(feature = "transport-keepalive")]
    KeepAlive(crate::reliability::Reliability),
    /// A Close, the link's last write
    /// ([`BoxedLinkDriver::tx_last`](crate::link::BoxedLinkDriver::tx_last)).
    #[cfg(feature = "codec-close")]
    Close,
    /// A Close of a link taken down at once, which overtakes what the link holds.
    #[cfg(all(feature = "codec-close", feature = "transport-keepalive"))]
    CloseAtOnce,
}

/// How a frame handed over as bytes reaches its link ([`TransportTx::emit_on_link`]).
#[cfg(wz_emits_bytes)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Handover {
    /// Behind what the link holds (`wz_hands_queued`), told what it carries.
    #[cfg(any(wz_hands_queued, all(test, wz_tests_hand_queued)))]
    Queued(crate::link::Carried),
    // The three below are made by `TxRoute::send_unframed` alone, which only a unicast session has.
    /// Ahead of what the link has queued: the frame carries no sequence number
    /// ([`BoxedLinkDriver::send_urgent`](crate::link::BoxedLinkDriver::send_urgent)).
    #[cfg(all(feature = "session-unicast", feature = "transport-keepalive"))]
    Urgent,
    /// Only where the link can begin it now, its sender keeping it otherwise
    /// ([`BoxedLinkDriver::tx_offer`](crate::link::BoxedLinkDriver::tx_offer) of a lent slot,
    /// [`BoxedLinkDriver::tx_offer_copied`](crate::link::BoxedLinkDriver::tx_offer_copied) of
    /// bytes, told what they carry, as the lent slot's lease is).
    #[cfg(wz_link_offers)]
    Offered(crate::link::Carried),
    /// As the link's last write, a Close
    /// ([`BoxedLinkDriver::tx_last`](crate::link::BoxedLinkDriver::tx_last)).
    #[cfg(all(feature = "session-unicast", feature = "codec-close"))]
    Last,
    /// As [`Self::Last`], for a link taken down at once.
    #[cfg(all(
        feature = "session-unicast",
        feature = "codec-close",
        feature = "transport-keepalive"
    ))]
    LastAtOnce,
}

#[cfg(wz_emits_bytes)]
impl Handover {
    /// What the frame carries: of a KeepAlive and a Close, nothing of a message.
    const fn carried(self) -> crate::link::Carried {
        match self {
            #[cfg(any(wz_hands_queued, all(test, wz_tests_hand_queued)))]
            Self::Queued(carried) => carried,
            #[cfg(wz_link_offers)]
            Self::Offered(carried) => carried,
            #[cfg(all(feature = "session-unicast", feature = "transport-keepalive"))]
            Self::Urgent => crate::link::Carried::NONE,
            #[cfg(all(feature = "session-unicast", feature = "codec-close"))]
            Self::Last => crate::link::Carried::NONE,
            #[cfg(all(
                feature = "session-unicast",
                feature = "codec-close",
                feature = "transport-keepalive"
            ))]
            Self::LastAtOnce => crate::link::Carried::NONE,
        }
    }

    /// Hand `bytes` to `driver` as this says: what the link made of them, or `None` where an
    /// offered frame was not begun, or the link had no room for one that goes ahead of its queue: a
    /// KeepAlive, which its session owes still (`SessionLinkActions::send_owed_keep_alive`) and so
    /// has lost nothing.
    fn to<D: crate::link::BoxedLinkDriver + ?Sized>(
        self,
        driver: &D,
        bytes: &[u8],
        reliability: crate::reliability::Reliability,
        priority: crate::qos::Priority,
    ) -> Option<crate::link::LinkSendOutcome> {
        use crate::link::BoxedLinkDriver;
        // Only a frame that waits in a conduit's turn, or is offered to one, names its band.
        #[cfg(not(any(wz_hands_queued, wz_link_offers)))]
        let _ = priority;
        match self {
            #[cfg(any(wz_hands_queued, all(test, wz_tests_hand_queued)))]
            Self::Queued(_) => Some(BoxedLinkDriver::send_prioritized(
                driver,
                bytes,
                reliability,
                priority,
            )),
            #[cfg(all(feature = "session-unicast", feature = "transport-keepalive"))]
            Self::Urgent => {
                use crate::link::{LinkDropCause, LinkSendOutcome};
                Some(BoxedLinkDriver::send_urgent(driver, bytes, reliability)).filter(|outcome| {
                    !matches!(
                        outcome,
                        LinkSendOutcome::Dropped(LinkDropCause::NoRoom | LinkDropCause::NoTxSlot)
                    )
                })
            }
            #[cfg(wz_link_offers)]
            Self::Offered(carried) => {
                BoxedLinkDriver::tx_offer_copied(driver, bytes, reliability, priority, carried)
            }
            #[cfg(all(feature = "session-unicast", feature = "codec-close"))]
            Self::Last => Some(BoxedLinkDriver::tx_last(driver, bytes, reliability, false)),
            #[cfg(all(
                feature = "session-unicast",
                feature = "codec-close",
                feature = "transport-keepalive"
            ))]
            Self::LastAtOnce => Some(BoxedLinkDriver::tx_last(driver, bytes, reliability, true)),
        }
    }
}

/// How a sender takes the lock of the conduit its message rides ([`TxRoute::push`]).
#[cfg(wz_data_send)]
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

/// The conduit a message is pushed on and how it joins it ([`TxRoute::push`]): its priority, its
/// channel, how it rides the conduit's frame (`rides`), and whether its sender holds the room of its
/// frames (`reserved`). The channel and the ride lie as they do in the message's [`Conduit`]; what a
/// build of one conduit does not read, the priority, comes behind what every build does.
#[cfg(wz_data_send)]
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct PushOn {
    /// The channel: the frame's R flag and the budget it is cut by.
    pub(crate) class: FrameClass,
    pub(crate) rides: crate::send_place::Rides,
    pub(crate) reserved: bool,
    /// The message leaves at once with the frame it is written in.
    pub(crate) express: bool,
    pub(crate) priority: Priority,
    /// The message is a control message, whatever conduit it rides
    /// ([`crate::send_place::PlaceMessage`]).
    #[cfg(feature = "link-loss-detail")]
    pub(crate) control: bool,
    /// The message is one of the lean transport: a batch of its own, no frame
    /// ([`crate::send_place::SendPlace::push_lean`]).
    #[cfg(feature = "transport-lowlatency")]
    pub(crate) lean: bool,
}

/// What a push came to ([`TxRoute::push`]).
#[cfg(wz_data_send)]
pub(crate) enum Pushed {
    /// The conduit's lock was taken and the message's write ran under it: the place's answer.
    /// A link takes or loses each datagram it is handed, so the place answers none held.
    Written(Result<crate::tx_deadline::PushOutcome, crate::send_wire_error::SendWireError>),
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
    /// a sender that may not wait (`PushDeadline::probe`). The place answers it congested; the
    /// wire tells it apart (`LinkWire::put_chain_down`).
    #[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
    ChainPutDown,
    /// The lock was not taken and nothing was written: another sender held it, or, for a probe,
    /// anyone did.
    NotTaken,
}

/// A message's reliability class as its frame is cut by it ([`PushOn::class`]): its value is
/// the reliable flag its message carries to the place, which takes it as it is, with no compare,
/// and a link's words hold its budget sixteen bits along per class ([`Self::shift`]).
#[cfg(wz_data_send)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum FrameClass {
    /// [`crate::reliability::Reliability::BestEffort`].
    BestEffort = 0,
    /// [`crate::reliability::Reliability::Reliable`].
    Reliable = 1,
}

#[cfg(wz_data_send)]
impl FrameClass {
    /// The class of `reliability`.
    #[inline(always)]
    pub(crate) const fn of(reliability: crate::reliability::Reliability) -> Self {
        match reliability {
            crate::reliability::Reliability::BestEffort => Self::BestEffort,
            crate::reliability::Reliability::Reliable => Self::Reliable,
        }
    }

    /// The reliability of the class, as a link is chosen and waited on by it.
    #[cfg(any(
        all(feature = "alloc", feature = "tx-held-wait"),
        all(feature = "transport-multilink", feature = "session-unicast"),
        test
    ))]
    #[inline(always)]
    pub(crate) const fn reliability(self) -> crate::reliability::Reliability {
        match self {
            Self::BestEffort => crate::reliability::Reliability::BestEffort,
            Self::Reliable => crate::reliability::Reliability::Reliable,
        }
    }

    /// Whether the class is the reliable one: the class's own byte, which a message carries as
    /// its flag.
    #[inline(always)]
    pub(crate) const fn is_reliable(self) -> bool {
        matches!(self, Self::Reliable)
    }

    /// The bit at which a word of both classes' budgets holds this one's.
    #[cfg(any(target_has_atomic = "64", test))]
    #[inline(always)]
    const fn shift(self) -> u32 {
        (self as u32) << 4
    }

    /// The class's place among `[best effort, reliable]`.
    #[inline(always)]
    const fn index(self) -> usize {
        self as usize
    }
}

#[cfg(all(test, wz_data_send))]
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
    any(feature = "session-unicast", wz_data_send)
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

#[cfg(all(test, feature = "transport-batching", wz_data_send))]
mod window_join_tests {
    use super::{window_joins, WINDOW_CALLER, WINDOW_DRAINING, WINDOW_LINK, WINDOW_REPLIES};
    use crate::send_place::Rides;

    /// Every message joins the caller's and the link's window; the hold of the replies is joined
    /// by a reply alone; with nothing open nothing joins. Turned red by a hold that a message which
    /// is not a reply joins, or a window a message does not join.
    #[test]
    fn a_message_joins_the_windows_it_belongs_to() {
        let others = [
            Rides::Alone,
            #[cfg(all(wz_key_beside, feature = "link-loss-count"))]
            Rides::Pair,
        ];
        let reply = Rides::HeldReply;
        for open in [
            WINDOW_CALLER,
            WINDOW_LINK,
            #[cfg(wz_told_window)]
            super::WINDOW_TOLD,
        ] {
            for rides in others {
                assert!(window_joins(open, rides), "{rides:?} joins {open}");
            }
            assert!(window_joins(open, reply), "a reply joins {open}");
        }
        assert!(
            window_joins(WINDOW_REPLIES, reply),
            "a reply joins the hold"
        );
        for rides in others {
            assert!(!window_joins(WINDOW_REPLIES, rides), "{rides:?} does not");
            assert!(!window_joins(0, rides), "nothing open, nothing joined");
        }
        assert!(!window_joins(0, reply), "nothing open, nothing joined");
        assert!(
            !window_joins(WINDOW_DRAINING, reply),
            "a drain is no window to join"
        );
    }
}

#[cfg(all(test, wz_data_send))]
mod tx_limits_tests {
    use super::FrameClass::{BestEffort, Reliable};
    use super::{FrameClass, GroupTxLimits, TxLimits};
    use crate::reliability::Reliability;
    use crate::sn::{mask_from_res, SN_RES_WIDEST};

    /// Each reliability is one class and back, each class at its own bit and place, the reliable
    /// one past every bit of the best-effort budget, and the class's byte the reliable flag. Turned
    /// red by a class that reads the other's budget, one whose bit is not its place's 16 bits, or
    /// one whose flag is not its reliability.
    #[test]
    fn a_class_is_its_reliability_and_its_budget_is_at_its_bit() {
        for reliability in [Reliability::BestEffort, Reliability::Reliable] {
            assert_eq!(FrameClass::of(reliability).reliability(), reliability);
        }
        assert_eq!(FrameClass::of(Reliability::BestEffort), BestEffort);
        assert_eq!(FrameClass::of(Reliability::Reliable), Reliable);
        assert_eq!((BestEffort.shift(), BestEffort.index()), (0, 0));
        assert_eq!((Reliable.shift(), Reliable.index()), (16, 1));
        assert!(Reliable.is_reliable() && !BestEffort.is_reliable());
        assert_eq!((BestEffort as u8, Reliable as u8), (0, 1));
    }

    /// Each class frames by its own budget and both by the ring the link was settled at last,
    /// for every ring the build runs, each budget held to a batch advertisement's width. Turned
    /// red by words that pack a budget or the ring into bits another reads, or the classes'
    /// budgets swapped.
    #[test]
    fn a_class_frames_by_its_budget_and_the_ring_it_was_settled_at() {
        let limits = TxLimits::new();
        for code in 0..=SN_RES_WIDEST {
            let ring = mask_from_res(code);
            for (best_effort, reliable) in [(0, 1), (1, 0), (1000, 77), (usize::from(u16::MAX), 2)]
            {
                limits.settle(best_effort, reliable, ring);
                assert_eq!(
                    limits.frame(BestEffort),
                    (best_effort, ring),
                    "ring code {code}"
                );
                assert_eq!(limits.frame(Reliable), (reliable, ring), "ring code {code}");
            }
        }
        limits.settle(70_000, 128, mask_from_res(0));
        assert_eq!(
            limits.frame(BestEffort),
            (usize::from(u16::MAX), mask_from_res(0)),
            "a budget past a batch advertisement is the widest one"
        );
        assert_eq!(limits.frame(Reliable), (128, mask_from_res(0)));
    }

    /// Each form the words take holds every ring of its width beside every pair of budgets,
    /// whatever the build's sequence-number word: a 32-bit ring in the form the target has, and a
    /// 64-bit ring, which leaves no room for the budgets beside its mask. Turned red by a form
    /// whose budgets and ring share a bit, a class read at the other's budget, or a ring rebuilt
    /// one bit off.
    #[test]
    fn each_link_words_form_holds_every_ring_of_its_width() {
        use super::LinkWords;
        let rings32 = [0x7F, 0x3FFF, 0x0FFF_FFFF, u32::MAX >> 1];
        let rings64 = [0x7F, 0x3FFF, 0x0FFF_FFFF, u64::MAX >> 1];
        for budgets in [[0, 1], [1, 0], [1000, u16::MAX], [u16::MAX, 3]] {
            let [best_effort, reliable] = budgets.map(usize::from);
            for ring in rings32 {
                let words = <u32 as LinkWords>::Words::default();
                <u32 as LinkWords>::settle(&words, budgets, ring);
                assert_eq!(
                    <u32 as LinkWords>::frame(&words, BestEffort),
                    (best_effort, ring)
                );
                assert_eq!(
                    <u32 as LinkWords>::frame(&words, Reliable),
                    (reliable, ring)
                );
            }
            for ring in rings64 {
                let words = <u64 as LinkWords>::Words::default();
                <u64 as LinkWords>::settle(&words, budgets, ring);
                assert_eq!(
                    <u64 as LinkWords>::frame(&words, BestEffort),
                    (best_effort, ring)
                );
                assert_eq!(
                    <u64 as LinkWords>::frame(&words, Reliable),
                    (reliable, ring)
                );
            }
        }
    }

    /// A group's limits are its link's from the start, both classes at the group's budget and
    /// ring. Turned red by a group link left unsettled, or one class settled at another budget.
    #[test]
    fn a_group_settles_its_link_at_its_own_limits() {
        let limits = TxLimits::new();
        limits.settle_group(&GroupTxLimits {
            frame_budget: 900,
            sn_mask: mask_from_res(2),
            qos: false,
            compresses: false,
        });
        assert_eq!(limits.frame(Reliable), (900, mask_from_res(2)));
        assert_eq!(limits.frame(BestEffort), (900, mask_from_res(2)));
    }
}

#[cfg(test)]
mod group_conduit_tests {
    use super::{GroupTxLimits, Priority};

    fn limits(qos: bool) -> GroupTxLimits {
        GroupTxLimits {
            frame_budget: 1024,
            sn_mask: crate::sn::mask_from_res(2),
            qos,
            compresses: false,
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

    /// A group's route gives up a frame its link let go for want of room, a group's message
    /// dispatched in place as much as its own drive's, and over a host's sockets a unicast session's
    /// does where its sends do not end in their call, whose message is then offered again. A datagram
    /// the host refused is given up so on a group's route alone, but that of a message offered again
    /// until there is room, which is lost. A build that sends to no group holds no byte of what a
    /// route is to a group. Turned red by a unicast session's route that loses a frame its link had
    /// no room for or gives one up in a session whose sends end in their call, a group's that does
    /// not, a refused datagram whose sender waits for the host to take it, or a build with no group
    /// that holds the answer.
    #[cfg(any(wz_emits_bytes, wz_ring_place))]
    #[test]
    fn a_route_gives_up_a_frame_its_link_let_go_for_room() {
        use super::RouteGroup;
        use crate::link::LinkDropCause;
        let gives_up = |route: RouteGroup, ends_in_call: bool| {
            [
                LinkDropCause::NoRoom,
                LinkDropCause::Refused,
                LinkDropCause::Oversize,
                LinkDropCause::WriterGone,
            ]
            .map(|cause| route.gives_up(cause, ends_in_call))
        };
        let group = cfg!(feature = "session-multicast");
        let unicast = cfg!(wz_unicast_lets_go);
        assert_eq!(
            gives_up(RouteGroup::default(), false),
            [unicast, false, false, false]
        );
        assert_eq!(gives_up(RouteGroup::default(), true), [false; 4]);
        for ends_in_call in [false, true] {
            assert_eq!(
                gives_up(RouteGroup::GROUP, ends_in_call),
                [group || (unicast && !ends_in_call), group, false, false]
            );
        }
        #[cfg(all(
            feature = "session-multicast",
            feature = "session-unicast",
            feature = "alloc",
            wz_data_send
        ))]
        {
            assert_eq!(
                gives_up(RouteGroup::of_message(true, false), true),
                [true, true, false, false]
            );
            assert_eq!(
                gives_up(RouteGroup::of_message(true, true), false),
                [true, false, false, false]
            );
            for tries in [false, true] {
                assert_eq!(RouteGroup::of_message(false, tries), RouteGroup::default());
            }
        }
        let groups = cfg!(feature = "session-multicast");
        assert_eq!(core::mem::size_of::<RouteGroup>(), usize::from(groups));
    }

    /// A send place reads a link's answer as it is: taken as sent, lost as failed, and a frame given
    /// up as one found no room for. Turned red by an answer read as another.
    #[cfg(any(wz_data_send, wz_ring_place))]
    #[test]
    fn a_links_answer_is_read_as_the_places() {
        use super::Took;
        use crate::send_place::PlaceOffer;
        assert_eq!(Took::Sent.offer(), PlaceOffer::Sent);
        assert_eq!(Took::Lost.offer(), PlaceOffer::Failed);
        #[cfg(wz_room_let_go)]
        assert_eq!(Took::GivenUp.offer(), PlaceOffer::NoRoom);
    }
}

#[cfg(all(test, feature = "transport-stats", feature = "codec-push"))]
mod outbound_message_tests {
    use super::{size_hint, Conduit, Outbound, OutboundMessage, Priority};
    use crate::sample::QosLevel;
    use crate::send_as::SendAs;
    use crate::stats::{MessageLabel, NetworkStatsClass};

    /// The one constructor of a message keeps what the message is before its body and its class,
    /// whichever kind it frames: its band is the transport's to read where it counts. Turned red by
    /// a constructor that rewrites the framing or drops the class (`OutboundMessage::new`).
    #[test]
    fn a_message_keeps_its_framing_and_its_class() {
        let body = |_: &mut crate::tx_buf::Layout<'_>| -> Result<(), sce_forge_runtime::codec::CodecError> {
            Ok(())
        };
        let class = NetworkStatsClass::control(MessageLabel::Interest);
        for outbound in [
            Outbound::control(QosLevel::DEFAULT, true, size_hint(|| 0)),
            Outbound::publication(
                SendAs::by_qos(QosLevel::DEFAULT, false, Priority::DataHigh),
                QosLevel::DEFAULT,
                size_hint(|| 0),
            ),
        ] {
            let message =
                OutboundMessage::new(outbound, class, crate::tx_buf::WireWriter::new(&body));
            assert_eq!(message.outbound, outbound);
            assert_eq!(*message.count.class(), class);
        }
    }

    /// A publication is express as its sender says, whatever the QoS it is written with says, and keeps
    /// the rest of that QoS. Turned red by a constructor that keeps the QoS's own flag.
    #[test]
    fn a_publication_is_express_as_its_sender_says() {
        for written in [QosLevel::DEFAULT, QosLevel::DEFAULT.with_express(true)] {
            for express in [false, true] {
                let send = SendAs {
                    reliable: true,
                    express,
                    priority: Priority::DEFAULT,
                };
                let outbound = Outbound::publication(send, written, size_hint(|| 0));
                assert_eq!(outbound.express(), express);
                assert_eq!(outbound.qos.with_express(false), QosLevel::DEFAULT);
            }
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
        let body = |_: &mut crate::tx_buf::Layout<'_>| -> Result<(), sce_forge_runtime::codec::CodecError> {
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
            OutboundMessage::declaration(qos, true, none, crate::tx_buf::WireWriter::new(&body)),
            MessageLabel::Declare,
        );
        control(
            OutboundMessage::oam(qos, true, none, crate::tx_buf::WireWriter::new(&body)),
            MessageLabel::Oam,
        );
        // An interest waits for room, though the QoS it is handed says it may be dropped.
        let interest =
            OutboundMessage::interest(qos, true, none, crate::tx_buf::WireWriter::new(&body));
        assert_eq!(
            interest.outbound,
            Outbound::control(qos.with_congestion(CongestionControl::Block), true, none)
        );
        assert_eq!(
            *interest.count.class(),
            NetworkStatsClass::control(MessageLabel::Interest)
        );
        for message in [
            OutboundMessage::query(qos, true, none, data, crate::tx_buf::WireWriter::new(&body)),
            OutboundMessage::reply(qos, true, none, data, crate::tx_buf::WireWriter::new(&body)),
        ] {
            assert_eq!(message.outbound, Outbound::own_band(qos, true, none));
            assert_eq!(*message.count.class(), data);
        }
        let last =
            OutboundMessage::response_final(qos, true, none, crate::tx_buf::WireWriter::new(&body));
        assert_eq!(last.outbound, Outbound::own_band(qos, true, none));
        assert_eq!(
            *last.count.class(),
            NetworkStatsClass::control(MessageLabel::ResponseFinal)
        );
        let send = SendAs::by_qos(qos, false, Priority::Background);
        let put = OutboundMessage::publication(
            send,
            qos,
            none,
            data,
            crate::tx_buf::WireWriter::new(&body),
        );
        assert_eq!(put.outbound, Outbound::publication(send, qos, none));
        assert_eq!(
            put.outbound.conduit,
            Conduit::new(Priority::Background, false)
        );
        assert_eq!(*put.count.class(), data);
    }
}
