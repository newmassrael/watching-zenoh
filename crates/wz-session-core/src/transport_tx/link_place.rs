// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link's transport as a send place reads it: the wire one conduit's batch leaves by
//! ([`LinkWire`]), the route of the transport's frames with its room asked of the link the
//! conduit routes to, and the bytes the batch is written in ([`LinkLend`]): a slot that link
//! lends, where it lends one that holds the batch, and the place's own buffer otherwise, as the
//! conduit's batch was staged before a place wrote it.
//!
//! A build without `transport-tx-lend` writes each frame into a vector and copies it into the
//! place's own buffer (`SendPlace::write_at`), one copy a frame that a lending build does not
//! make. No shipped form is that build (the tokio, cooperative and no-heap images all lend), so
//! the copy is accepted there rather than given a writer of its own.

#[cfg(any(
    all(feature = "alloc", feature = "transport-fragmentation"),
    feature = "transport-tx-lend"
))]
use core::cell::Cell;

use crate::link::{BoxedLinkDriver, LinkRoom, RoomAnswer, RoomWait, SessionRuntime};
use crate::qos::Priority;
use crate::reliability::Reliability;
#[cfg(wz_whole_frames)]
use sce_forge_runtime::codec::CodecError;

#[cfg(wz_whole_frames)]
use crate::send_place::WholeFrame;
use crate::send_place::{BatchBytes, BatchFor, BatchLend, PlaceOffer, PlaceWire, Waited};
#[cfg(any(feature = "transport-fragmentation", feature = "tx-lend-only"))]
use crate::send_wire_error::SendWireError;
#[cfg(any(feature = "transport-fragmentation", wz_whole_frames))]
use crate::tx_deadline::PushDeadline;
#[cfg(any(feature = "transport-fragmentation", feature = "tx-lend-only"))]
use crate::tx_deadline::PushOutcome;

#[cfg(feature = "transport-tx-lend")]
use super::RoomLent;
use super::TxRoute;

/// The channel a frame of `reliable` rides.
fn channel(reliable: bool) -> Reliability {
    if reliable {
        Reliability::Reliable
    } else {
        Reliability::BestEffort
    }
}

/// The wire of a link's transport for one send: the route its frames take, and the slot the
/// conduit's link lent with the room it answered, held for the frame that asked until that frame
/// takes it or the send ends.
pub struct LinkWire<'r, 'a, R: SessionRuntime> {
    route: &'r TxRoute<'a, R>,
    /// Given back with the send where no frame took it (`RoomLent`'s drop). Replaced whole by
    /// each frame's room and taken whole by its claim, so no borrow of it is ever held.
    #[cfg(feature = "transport-tx-lend")]
    room: Cell<RoomLent<'r, R>>,
    /// Whether the send put a chain down for its sender, which may not wait between two of its
    /// fragments and asked for a chain its lane cannot hold whole.
    #[cfg(all(feature = "alloc", feature = "transport-fragmentation"))]
    put_down: Cell<bool>,
}

impl<'r, 'a, R: SessionRuntime> LinkWire<'r, 'a, R> {
    /// The wire of a send over `route`.
    pub fn new(route: &'r TxRoute<'a, R>) -> Self {
        Self {
            route,
            #[cfg(feature = "transport-tx-lend")]
            room: Cell::new(RoomLent::none()),
            #[cfg(all(feature = "alloc", feature = "transport-fragmentation"))]
            put_down: Cell::new(false),
        }
    }

    /// Whether the send put its chain down for its sender to send again with a wait
    /// ([`PlaceWire::admit_chain`]): nothing of it left, and no number was taken.
    #[cfg(all(feature = "alloc", feature = "transport-fragmentation"))]
    pub fn put_chain_down(&self) -> bool {
        self.put_down.get()
    }
}

impl<R: SessionRuntime> PlaceWire for LinkWire<'_, '_, R> {
    /// Handed to the link the conduit routes to: a datagram the link did not write is lost and
    /// counted there, and one whose writer went closes the link's send gate. Where the link
    /// cannot begin it now ([`crate::link::BoxedLinkDriver::tx_offer_copied`]) it is
    /// [`PlaceOffer::Full`], nothing of it taken, for the place to keep and offer again with the
    /// batches its conduits keep ([`super::TxRoute::offer_kept`]), as upstream's batch waits in
    /// its queue for the link (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `self.s_out.move_batch(batch);`): no batch is lost for want of room to write it.
    ///
    /// A build that only lends has no door for bytes built outside a slot: the datagram is
    /// refused and the refusal counted, as its send of a frame with no slot is.
    fn offer(&self, datagram: &[u8], priority: Priority, reliable: bool) -> PlaceOffer {
        #[cfg(all(wz_link_keeps, not(feature = "tx-lend-only")))]
        let Some(sent) = self.route.send_wire(
            datagram,
            channel(reliable),
            priority,
            super::Handover::Offered,
        ) else {
            self.route.tx.conduits.keeps_batch();
            return PlaceOffer::Full;
        };
        #[cfg(all(not(wz_link_keeps), not(feature = "tx-lend-only")))]
        let sent = self.route.send_wire(
            datagram,
            channel(reliable),
            priority,
            super::Handover::Queued,
        ) == Some(true);
        #[cfg(feature = "tx-lend-only")]
        let sent = {
            let _ = (datagram, priority, reliable);
            let _ = self.route.tx.refuse(crate::link::LinkDropCause::NoTxSlot);
            false
        };
        if sent {
            PlaceOffer::Sent
        } else {
            PlaceOffer::Failed
        }
    }

    /// No wait: a send holds its conduit's lock here, and the room a kept batch lacks is made by
    /// the link's own writes of the frame before it, which no wait under that lock may hold up.
    /// The place offers the batch once more, and a message behind one still kept finds no room,
    /// for its sender to wait for with nothing held ([`super::TxRoute::offer_kept`] offers it
    /// once the link wrote its way clear).
    fn wait_room(&self, _wait_us: u64) -> Waited {
        Waited {
            room: true,
            waited_us: 0,
        }
    }

    fn ended(&self) -> bool {
        false
    }

    /// Counted on the link the conduit routes to, the one its frames were handed to.
    #[cfg(feature = "link-loss-count")]
    fn lost_messages(&self, messages: u32, priority: Priority, reliable: bool) {
        self.route
            .with_conduit_link(channel(reliable), priority, |link| {
                link.count_lost_messages(u64::from(messages));
            });
    }

    /// The room of the queue the frame's class leaves by on the link the conduit routes to; a
    /// link that lends its slots from a pool lends the frame's with the answer, which the
    /// frame's claim takes ([`LinkLend`]). A link whose writer went closes its send gate.
    fn frame_room(&self, priority: Priority, reliable: bool, wait: RoomWait) -> RoomAnswer {
        let reliability = channel(reliable);
        #[cfg(feature = "transport-tx-lend")]
        let answer = {
            let on = self.route.conduit_link_on(reliability, priority);
            let (answer, lent) = match on.tx().hold() {
                Some(driver) => {
                    BoxedLinkDriver::wait_for_room_lent(&*driver, reliability, priority, wait)
                }
                None => (RoomAnswer::at_once(LinkRoom::Gone), None),
            };
            // The slot an earlier frame was lent and did not take goes back as this one replaces it.
            self.room.set(RoomLent { on: Some(on), lent });
            answer
        };
        #[cfg(not(feature = "transport-tx-lend"))]
        let answer =
            self.route
                .with_conduit_link(reliability, priority, |link| match link.hold() {
                    Some(driver) => {
                        BoxedLinkDriver::wait_for_room_for(&*driver, reliability, priority, wait)
                    }
                    None => RoomAnswer::at_once(LinkRoom::Gone),
                });
        if answer.room == LinkRoom::Gone {
            let _ = self.route.writer_gone(reliability, priority);
        }
        answer
    }

    /// A chain is wire-atomic: it is not put down at the fragment its lane fills at and picked up
    /// later. So a sender that may not wait (a probe) sends one only where its lane holds every
    /// fragment but the last with the ones before it queued, and puts it down for its sender to
    /// send with a wait otherwise; begun, it would be cut at the same fragment and begun again
    /// for ever. A sender that comes back for its chain has it kept where its lane fills instead
    /// (`PushDeadline::keeps_chain`), so it sends any. Where the queue credits fragments the
    /// first is paid for here, and a chain the budget has none left for leaves nothing.
    #[cfg(feature = "transport-fragmentation")]
    fn admit_chain(
        &self,
        priority: Priority,
        before_last: usize,
        deadline: &PushDeadline,
    ) -> Option<Result<PushOutcome, SendWireError>> {
        #[cfg(feature = "alloc")]
        if deadline.is_probe()
            && !deadline.keeps_chain()
            && before_last >= self.route.tx.lane_bytes(priority)
        {
            self.put_down.set(true);
            return Some(Ok(PushOutcome::Congested));
        }
        #[cfg(not(feature = "alloc"))]
        let _ = (priority, before_last);
        #[cfg(feature = "tx-fragment-credit")]
        if deadline.credits_fragments() && !self.route.tx.take_fragment_credit() {
            return Some(Err(SendWireError::FragmentTxBudgetExhausted));
        }
        #[cfg(not(feature = "tx-fragment-credit"))]
        let _ = deadline;
        None
    }

    #[cfg(all(feature = "tx-fragment-credit", feature = "transport-fragmentation"))]
    fn take_fragment(&self) -> bool {
        self.route.tx.take_fragment_credit()
    }

    /// A lend-only build refuses a message past its batch as the link's refusal, counted with
    /// its others; every other build without a chain answers it as the place does, a message
    /// its batch cannot hold. No frame larger than the batch is sent, as zenoh-pico sends nothing
    /// of such a message when its fragmentation is off.
    #[cfg(all(feature = "tx-lend-only", not(feature = "transport-fragmentation")))]
    fn past_batch(&self) -> Result<PushOutcome, SendWireError> {
        Err(SendWireError::LinkRefused(
            self.route.tx.refuse(crate::link::LinkDropCause::Oversize),
        ))
    }
}

/// Where the bytes of a claimed batch are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lent {
    /// In a slot the conduit's link lent.
    #[cfg(feature = "transport-tx-lend")]
    Slot,
    /// In the place's own buffer: the link lent no slot.
    #[cfg(not(feature = "tx-lend-only"))]
    NoSlot,
    /// In the place's own buffer: the slot the link lent could not hold the batch.
    #[cfg(all(feature = "transport-tx-lend", not(feature = "tx-lend-only")))]
    ShortSlot,
}

/// The bytes of one conduit's batch on a link's transport: a slot its link lends for each batch,
/// recorded on the lending link at the conduit's index so the batch finds it there whatever the
/// conduit routes to by the time it leaves, or, where the link lends none that holds a batch, a
/// buffer of the place's own, kept for the batches after it. Each batch is counted by where it
/// was written and what it opened with, once its first frame is in it. The conduit's index is
/// read off the claim (`conduit_of`), which names the conduit, so the lender keeps none.
pub struct LinkLend {
    /// What the claimed batch opened with, and where it is written; `None` with no claim.
    claim: Option<(BatchFor, Lent)>,
    /// The slot the claimed batch is written in.
    #[cfg(feature = "transport-tx-lend")]
    slot: Option<crate::tx_lease::OpenSlot>,
    /// Whether the claimed batch may stay open past its first message: a link whose slots come
    /// from a pool its session's other links share keeps none while the pool has no other free.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-tx-lend",
        feature = "session-unicast-accept"
    ))]
    keeps: bool,
    /// The buffer the claimed batch is written in where no slot holds it.
    #[cfg(not(feature = "tx-lend-only"))]
    own: alloc::vec::Vec<u8>,
    /// The most bytes the next frame sent whole takes: what its message's codec bounds it to,
    /// with its frame's header. A frame a window holds, and a fragment, takes the whole batch.
    #[cfg(not(feature = "tx-lend-only"))]
    frame_want: usize,
    /// Where batches a window held open were written.
    #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
    batches: super::BatchLendCounts,
    /// Where fragments were written.
    #[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
    fragments: super::FragmentLendCounts,
    /// Where frames sent whole were written.
    #[cfg(feature = "transport-tx-lend")]
    frames: super::FrameLendCounts,
}

impl core::fmt::Debug for LinkLend {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LinkLend")
            .field("claim", &self.claim)
            .finish_non_exhaustive()
    }
}

impl Default for LinkLend {
    fn default() -> Self {
        Self::new()
    }
}

impl LinkLend {
    /// The bytes of a conduit's batches, none claimed.
    pub fn new() -> Self {
        Self {
            claim: None,
            #[cfg(feature = "transport-tx-lend")]
            slot: None,
            #[cfg(all(
                feature = "transport-batching",
                feature = "transport-tx-lend",
                feature = "session-unicast-accept"
            ))]
            keeps: true,
            #[cfg(not(feature = "tx-lend-only"))]
            own: alloc::vec::Vec::new(),
            #[cfg(not(feature = "tx-lend-only"))]
            frame_want: usize::MAX,
            #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
            batches: super::BatchLendCounts::default(),
            #[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
            fragments: super::FragmentLendCounts::default(),
            #[cfg(feature = "transport-tx-lend")]
            frames: super::FrameLendCounts::default(),
        }
    }

    /// The next frame sent whole carries a message whose codec bounds it to `worst_case` bytes:
    /// its slot is asked for that and its frame's header, a link that sizes its slots by the ask
    /// being asked for no more.
    #[cfg(not(feature = "tx-lend-only"))]
    pub fn size_next_frame(&mut self, worst_case: usize) {
        // The header byte, the widest sequence number and an `ext_qos`.
        self.frame_want = worst_case.saturating_add(1 + 10 + 2);
    }

    /// Where batches a window held open were written.
    #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
    pub fn batch_counts(&self) -> super::BatchLendCounts {
        self.batches
    }

    /// Where fragments were written.
    #[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
    pub fn fragment_counts(&self) -> super::FragmentLendCounts {
        self.fragments
    }

    /// Where frames sent whole were written.
    #[cfg(feature = "transport-tx-lend")]
    pub fn frame_counts(&self) -> super::FrameLendCounts {
        self.frames
    }

    /// Take the claimed batch's `len` bytes off `link` where its slot is `link`'s, `link`
    /// leaving with what it lent: copied into the place's own buffer, the slot given back and the
    /// batch counted moved, in a build with that buffer. A lend-only build has none, and the batch
    /// is lost, counted so and as a refusal. Whether the batch is still the claim's.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-tx-lend",
        feature = "session-unicast"
    ))]
    pub(crate) fn move_off<R: SessionRuntime>(
        &mut self,
        link: &super::LinkTx<R>,
        len: usize,
        tx: &super::TransportTx<R>,
    ) -> bool {
        // A slot is held only under the claim it was lent for, which names its conduit.
        let (Some(open), Some((what, _))) = (self.slot.as_ref(), self.claim) else {
            return true;
        };
        let Some(record) = link.batch_slots.get(conduit_of::<R>(what.priority)) else {
            return true;
        };
        if !record.holds(open.slot()) {
            return true;
        }
        let _ = record.take();
        let Some(mut open) = self.slot.take() else {
            return true;
        };
        let Some(driver) = link.hold() else {
            // The link was retired with its slots, the batch in this one among them.
            self.claim = None;
            self.count_unled(false);
            return false;
        };
        open.wrote(len);
        // SAFETY: `link` recorded the slot for this conduit until the record was taken above,
        // and every send or abort of a conduit's slot clears the record first, under the
        // conduit's one sender, which the caller is.
        let lease = unsafe { crate::tx_lease::TxLease::pick_up(&*driver, open) };
        #[cfg(not(feature = "tx-lend-only"))]
        {
            let _ = tx;
            self.own.clear();
            self.own.extend_from_slice(lease.as_slice());
            // The lease's drop gives the slot back.
            drop(lease);
            if let Some((_, lent)) = self.claim.as_mut() {
                *lent = Lent::NoSlot;
            }
            self.count_unled(true);
            true
        }
        #[cfg(feature = "tx-lend-only")]
        {
            drop(lease);
            self.claim = None;
            self.count_unled(false);
            let _ = tx.refuse(crate::link::LinkDropCause::NoTxSlot);
            false
        }
    }

    /// Count the claimed batch by where it is written and what it opened with. A build without
    /// windows or chains opens no batch of that kind, and has no count of it.
    // Out of line where the place's body is this lender's alone: each batch the body opens counts,
    // and the count inlined at each of them cost more than the call.
    #[cfg(feature = "transport-tx-lend")]
    #[cfg_attr(not(wz_place_one_body), inline(never))]
    fn count(&mut self) {
        use crate::send_place::BatchKind;
        fn bump(count: &mut u32) {
            *count = count.wrapping_add(1);
        }
        let Some((what, lent)) = self.claim else {
            return;
        };
        match what.kind {
            BatchKind::Frame => match lent {
                Lent::Slot => bump(&mut self.frames.slot_frames),
                #[cfg(not(feature = "tx-lend-only"))]
                Lent::NoSlot | Lent::ShortSlot => bump(&mut self.frames.heap_frames),
            },
            BatchKind::Batch =>
            {
                #[cfg(feature = "transport-batching")]
                match lent {
                    Lent::Slot => bump(&mut self.batches.slot_frames),
                    #[cfg(not(feature = "tx-lend-only"))]
                    Lent::NoSlot => bump(&mut self.batches.heap_no_slot),
                    #[cfg(not(feature = "tx-lend-only"))]
                    Lent::ShortSlot => bump(&mut self.batches.heap_short_slot),
                }
            }
            BatchKind::Fragment =>
            {
                #[cfg(feature = "transport-fragmentation")]
                match lent {
                    Lent::Slot => bump(&mut self.fragments.slot_fragments),
                    #[cfg(not(feature = "tx-lend-only"))]
                    Lent::NoSlot => bump(&mut self.fragments.heap_no_slot),
                    #[cfg(not(feature = "tx-lend-only"))]
                    Lent::ShortSlot => bump(&mut self.fragments.heap_short_slot),
                }
            }
        }
    }

    /// Count a window's batch whose slot could not leave by the link that lent it: copied out to
    /// the link its conduit routes to now (`moved`), or lost. Only a window's batch outlives the
    /// call that opened it, so only its count says so.
    #[cfg(feature = "transport-tx-lend")]
    fn count_unled(&mut self, moved: bool) {
        #[cfg(feature = "transport-batching")]
        {
            let count = if moved {
                &mut self.batches.moved_to_heap
            } else {
                &mut self.batches.lost
            };
            *count = count.wrapping_add(1);
        }
        #[cfg(not(feature = "transport-batching"))]
        let _ = moved;
    }
}

impl BatchBytes for LinkLend {
    /// What the batch asks for: the frame budget bounds it, and a link lends a slot of what it
    /// is asked.
    fn capacity(&self) -> usize {
        usize::MAX
    }

    fn bytes(&mut self) -> &mut [u8] {
        #[cfg(feature = "transport-tx-lend")]
        if let Some(open) = self.slot.as_mut() {
            // SAFETY: the slot is held for this conduit on the link that lent it until the batch
            // leaves or is let go, and both take it from here first (`BatchLend::offer`,
            // `BatchLend::release`), under the place's one sender, which also asks whether the
            // link still holds it before it writes past the batch's first frame.
            return unsafe { open.room_mut() };
        }
        #[cfg(not(feature = "tx-lend-only"))]
        {
            &mut self.own
        }
        #[cfg(feature = "tx-lend-only")]
        {
            &mut []
        }
    }

    fn written(&self, len: usize) -> &[u8] {
        #[cfg(feature = "transport-tx-lend")]
        if let Some(open) = self.slot.as_ref() {
            // SAFETY: as `Self::bytes`.
            return unsafe { open.room() }.get(..len).unwrap_or_default();
        }
        #[cfg(not(feature = "tx-lend-only"))]
        {
            self.own.get(..len).unwrap_or_default()
        }
        #[cfg(feature = "tx-lend-only")]
        {
            let _ = len;
            &[]
        }
    }

    fn began(&mut self) {
        #[cfg(feature = "transport-tx-lend")]
        self.count();
    }

    fn reopened(&mut self, what: BatchFor) {
        if let Some((claimed, _)) = self.claim.as_mut() {
            *claimed = what;
        }
    }

    fn keeps_open(&self) -> bool {
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-tx-lend",
            feature = "session-unicast-accept"
        ))]
        {
            self.keeps
        }
        #[cfg(not(all(
            feature = "transport-batching",
            feature = "transport-tx-lend",
            feature = "session-unicast-accept"
        )))]
        {
            true
        }
    }
}

impl<'r, 'a, R: SessionRuntime> BatchLend<LinkWire<'r, 'a, R>> for LinkLend {
    /// A slot of the link the conduit routes to, held to the batch; where it lends none, or none
    /// that holds the batch, the place's own buffer, except in a build that has none, where the
    /// batch is refused for want of a slot and the refusal counted. A frame sent whole asks for
    /// what its message is bounded to, a fragment for what it can take on the wire (the place
    /// bounds it), and every other batch for the whole budget.
    fn claim(&mut self, wire: &LinkWire<'r, 'a, R>, want: usize, what: BatchFor) -> bool {
        #[cfg(not(feature = "tx-lend-only"))]
        let want = if what.kind == crate::send_place::BatchKind::Frame {
            core::cmp::min(want, self.frame_want)
        } else {
            want
        };
        #[cfg(feature = "tx-lend-only")]
        {
            if let SlotAnswer::Lent(open, _spare) =
                wire.lend_slot(conduit_of::<R>(what.priority), want, what)
            {
                self.lent_slot(open, _spare, what);
                return true;
            }
            let _ = wire.route.tx.refuse(crate::link::LinkDropCause::NoTxSlot);
            false
        }
        #[cfg(not(feature = "tx-lend-only"))]
        {
            #[cfg(feature = "transport-tx-lend")]
            let lent = match wire.lend_slot(conduit_of::<R>(what.priority), want, what) {
                SlotAnswer::Lent(open, spare) => {
                    self.lent_slot(open, spare, what);
                    return true;
                }
                SlotAnswer::None => Lent::NoSlot,
                SlotAnswer::Short => Lent::ShortSlot,
            };
            #[cfg(not(feature = "transport-tx-lend"))]
            let lent = {
                let _ = wire;
                Lent::NoSlot
            };
            // Grown once to the most a batch asks, and written over by the batches after it.
            if self.own.len() < want {
                self.own.resize(want, 0);
            }
            #[cfg(all(
                feature = "transport-batching",
                feature = "transport-tx-lend",
                feature = "session-unicast-accept"
            ))]
            {
                self.keeps = true;
            }
            self.claim = Some((what, lent));
            true
        }
    }

    /// The slot handed to the link that lent it where the conduit still routes there, and the
    /// buffer to the link it routes to: what that link made of it. A slot the link cannot begin
    /// yet stays the claim's, on the link's record as before, and the batch is answered
    /// [`PlaceOffer::Full`], for the place to keep and offer again. A slot whose conduit routes
    /// elsewhere now is copied into the place's own buffer and leaves from there, as a batch
    /// written there does, kept there where the link it routes to cannot begin it yet.
    fn offer(
        &mut self,
        wire: &LinkWire<'r, 'a, R>,
        len: usize,
        priority: Priority,
        reliable: bool,
    ) -> PlaceOffer {
        let Some((what, lent)) = self.claim.take() else {
            return PlaceOffer::Failed;
        };
        // A build that lends no slot keeps no record of one.
        #[cfg(not(feature = "transport-tx-lend"))]
        let _ = (what, lent);
        #[cfg(feature = "transport-tx-lend")]
        if let Some(mut open) = self.slot.take() {
            open.wrote(len);
            let conduit = conduit_of::<R>(what.priority);
            #[cfg(not(feature = "tx-lend-only"))]
            let sent = wire.send_slot(conduit, open, priority, reliable, &mut self.own);
            #[cfg(feature = "tx-lend-only")]
            let sent = wire.send_slot(conduit, open, priority, reliable);
            let (sent, led) = match sent {
                Ok(sent) => sent,
                Err(kept) => {
                    self.slot = Some(kept);
                    self.claim = Some((what, lent));
                    return PlaceOffer::Full;
                }
            };
            match led {
                Led::ByLender => {}
                #[cfg(not(feature = "tx-lend-only"))]
                Led::Moved => {
                    self.count_unled(true);
                    return self.offer_own(wire, len, priority, reliable, (what, Lent::NoSlot));
                }
                Led::Lost => self.count_unled(false),
            }
            return if sent {
                PlaceOffer::Sent
            } else {
                PlaceOffer::Failed
            };
        }
        #[cfg(not(feature = "tx-lend-only"))]
        {
            self.offer_own(wire, len, priority, reliable, (what, lent))
        }
        #[cfg(feature = "tx-lend-only")]
        {
            let _ = (wire, len, priority, reliable);
            PlaceOffer::Failed
        }
    }

    fn release(&mut self, wire: &LinkWire<'r, 'a, R>) {
        let claim = self.claim.take();
        // A slot is held only under the claim it was lent for, which names its conduit.
        #[cfg(feature = "transport-tx-lend")]
        if let (Some((what, _)), Some(open)) = (claim, self.slot.take()) {
            wire.give_back_slot(conduit_of::<R>(what.priority), open);
        }
        #[cfg(not(feature = "transport-tx-lend"))]
        let _ = (wire, claim);
    }

    /// The slot is still the claim's where a link records it for the conduit; a link that went
    /// gave it back as it went, and the batch in it is lost.
    fn holds_claim(&mut self, wire: &LinkWire<'r, 'a, R>) -> bool {
        #[cfg(feature = "transport-tx-lend")]
        if let (Some(open), Some((what, _))) = (self.slot.as_ref(), self.claim) {
            let conduit = conduit_of::<R>(what.priority);
            if !wire
                .route
                .with_batch_holder(conduit, open.slot(), |found| found.is_some())
            {
                self.slot = None;
                self.claim = None;
                self.count_unled(false);
                return false;
            }
        }
        #[cfg(not(feature = "transport-tx-lend"))]
        let _ = wire;
        true
    }

    /// The frame written in the slot the conduit's link lends with its room and handed over in
    /// the same call ([`LinkWire::send_whole`]), counted as a slot's frame once it is written.
    #[cfg(wz_whole_frames)]
    fn send_whole(
        &mut self,
        wire: &LinkWire<'r, 'a, R>,
        priority: Priority,
        reliable: bool,
        want: usize,
        deadline: &mut PushDeadline,
        frame: &mut dyn FnMut(&mut [u8]) -> Result<usize, CodecError>,
    ) -> WholeFrame {
        let sent = wire.send_whole(priority, reliable, want, deadline, frame);
        if matches!(sent, WholeFrame::Handed { .. }) {
            self.frames.slot_frames = self.frames.slot_frames.wrapping_add(1);
        }
        sent
    }

    /// A lend-only build has no buffer of its own: a batch its link lends no slot for is refused,
    /// as the claim counted it.
    #[cfg(feature = "tx-lend-only")]
    fn unlent(&self) -> Result<PushOutcome, SendWireError> {
        Err(SendWireError::LinkRefused(
            crate::link::LinkDropCause::NoTxSlot,
        ))
    }

    /// A frame sent whole is written in the slot its link lends, which may end before the batch
    /// does; one that does not fit it is refused for want of a slot, and the refusal counted.
    #[cfg(feature = "tx-lend-only")]
    fn fell_short(&self, wire: &LinkWire<'r, 'a, R>) -> Result<PushOutcome, SendWireError> {
        let _ = wire.route.tx.refuse(crate::link::LinkDropCause::NoTxSlot);
        Err(SendWireError::LinkRefused(
            crate::link::LinkDropCause::NoTxSlot,
        ))
    }
}

#[cfg(not(feature = "tx-lend-only"))]
impl LinkLend {
    /// Hand the batch's `len` bytes, written in the place's own buffer, to the link its conduit
    /// routes to: what that link made of them, the batch kept under `claim` where the link cannot
    /// begin it yet.
    fn offer_own<R: SessionRuntime>(
        &mut self,
        wire: &LinkWire<'_, '_, R>,
        len: usize,
        priority: Priority,
        reliable: bool,
        claim: (BatchFor, Lent),
    ) -> PlaceOffer {
        let offered = wire.offer(self.own.get(..len).unwrap_or_default(), priority, reliable);
        if offered == PlaceOffer::Full {
            self.claim = Some(claim);
        }
        offered
    }
}

#[cfg(feature = "transport-tx-lend")]
impl LinkLend {
    /// Hold `open`, lent for a batch opened as `what` says; a link whose pool has no other slot
    /// free (`spare` false) has a window's batch leave with its first message.
    fn lent_slot(&mut self, open: crate::tx_lease::OpenSlot, spare: bool, what: BatchFor) {
        self.slot = Some(open);
        self.claim = Some((what, Lent::Slot));
        #[cfg(all(feature = "transport-batching", feature = "session-unicast-accept"))]
        {
            self.keeps = spare;
        }
        #[cfg(not(all(feature = "transport-batching", feature = "session-unicast-accept")))]
        let _ = spare;
    }
}

/// The index of the conduit a batch claimed on `priority` rides, which the lending link records
/// the batch's slot at: the one the sender's route took the conduit by
/// (`TxConduits::conduit_index`).
#[cfg(feature = "transport-tx-lend")]
fn conduit_of<R: SessionRuntime>(priority: Priority) -> usize {
    super::TxConduits::<R>::conduit_index(priority)
}

/// What a link answered a claim's ask for a slot.
#[cfg(feature = "transport-tx-lend")]
enum SlotAnswer {
    /// A slot that holds the batch, held for the conduit on the link that lent it, and whether
    /// that link's pool has another free for the session's other links.
    Lent(crate::tx_lease::OpenSlot, bool),
    /// No slot: the link lends none, or every one is out.
    None,
    /// A slot too short for the batch, given back.
    Short,
}

/// Which link a lent batch left by.
#[cfg(feature = "transport-tx-lend")]
enum Led {
    /// The link that lent its slot, which took the slot itself.
    ByLender,
    /// The link its conduit routes to now: copied into the place's own buffer to leave from
    /// there, the lender's slot back.
    #[cfg(not(feature = "tx-lend-only"))]
    Moved,
    /// None: the lender went with the slot, or the batch could not follow its conduit.
    Lost,
}

#[cfg(feature = "transport-tx-lend")]
impl<'r, R: SessionRuntime> LinkWire<'r, '_, R> {
    /// A slot of up to `want` bytes for a batch opened as `what` says, of the link conduit
    /// `conduit` routes to, the one that link lent with its room first: held to `want` and
    /// recorded on that link as the conduit's.
    fn lend_slot(&self, conduit: usize, want: usize, what: BatchFor) -> SlotAnswer {
        let reliability = channel(what.reliable);
        let on = self.route.conduit_link_on(reliability, what.priority);
        let link = on.tx();
        let Some(record) = link.batch_slots.get(conduit) else {
            return SlotAnswer::None;
        };
        let Some(driver) = link.hold() else {
            return SlotAnswer::None;
        };
        // The room is taken whole: once its slot is the frame's, or went back, it holds nothing a
        // later frame or the wire's end could give back.
        let lent = self.room.replace(RoomLent::none()).take_on(link);
        let Some(mut lease) = self
            .route
            .lease_with_room(link, &*driver, lent, want, what.priority)
        else {
            return SlotAnswer::None;
        };
        // A build that measures nothing asks the whole budget for a frame sent whole, and writes
        // it in what its link lends: the place refuses the frame where it does not fit there.
        #[cfg(feature = "tx-lend-only")]
        let want = if what.kind == crate::send_place::BatchKind::Frame {
            core::cmp::min(want, lease.capacity())
        } else {
            want
        };
        // A batch built in a shorter slot would close before the batch does and put other bytes
        // on the wire; the lease's drop gives the slot back.
        if lease.capacity() < want {
            return SlotAnswer::Short;
        }
        lease.hold_to(want);
        // Only a window's batch outlives the call that opened it, so only its link is asked.
        #[cfg(all(feature = "transport-batching", feature = "session-unicast-accept"))]
        let spare = what.kind != crate::send_place::BatchKind::Batch
            || BoxedLinkDriver::tx_slot_spare(&*driver);
        #[cfg(not(all(feature = "transport-batching", feature = "session-unicast-accept")))]
        let spare = true;
        let open = lease.keep_open();
        // A record no batch names would be a slot the conduit and its link disagree on, which the
        // conduit's one sender rules out: given back rather than lost under the new one.
        if let Some(stale) = record.take() {
            BoxedLinkDriver::tx_slot_abort(&*driver, stale);
        }
        record.hold(open.slot());
        SlotAnswer::Lent(open, spare)
    }

    /// Send `open`, conduit `conduit`'s batch of `reliable`'s channel on `priority`, found on the
    /// link that records it: as the slot where the conduit still routes to that link, and copied
    /// into `own` otherwise ([`Led::Moved`]), for the caller to hand to the link it routes to,
    /// except in a build with no heap, where it is lost and the refusal counted. Whether a link
    /// wrote it, and which; or, `Err`, the slot back where the
    /// lender cannot begin it yet ([`crate::tx_lease::TxLease::offer`]), recorded on it for the
    /// conduit again and the transport told that a place keeps a batch
    /// ([`super::TxRoute::offer_kept`]).
    fn send_slot(
        &self,
        conduit: usize,
        open: crate::tx_lease::OpenSlot,
        priority: Priority,
        reliable: bool,
        #[cfg(not(feature = "tx-lend-only"))] own: &mut alloc::vec::Vec<u8>,
    ) -> Result<(bool, Led), crate::tx_lease::OpenSlot> {
        let reliability = channel(reliable);
        self.route.with_batch_holder(conduit, open.slot(), |found| {
            // A link that went gave back what it lent as it went, the batch in it among them.
            let Some(link) = found else {
                return Ok((false, Led::Lost));
            };
            let record = link.batch_slots.get(conduit);
            let _ = record.and_then(super::LentRecord::take);
            let Some(driver) = link.hold() else {
                return Ok((false, Led::Lost));
            };
            // SAFETY: `link` recorded the slot for this conduit until the line above, and every
            // send or abort of a conduit's slot clears the record first, under the conduit's one
            // sender, which the caller is.
            let mut lease = unsafe { crate::tx_lease::TxLease::pick_up(&*driver, open) };
            if self.route.conduit_routes_to(link, reliability, priority) {
                // Offered where the place keeps what the link cannot begin yet, and handed over to
                // wait in the link otherwise, its room asked before it was written.
                #[cfg(wz_link_keeps)]
                let hand = super::Handover::Offered;
                #[cfg(not(wz_link_keeps))]
                let hand = super::Handover::Queued;
                let sent = self.route.tx.emit_on_link(
                    link,
                    &[],
                    Some(&mut lease),
                    reliability,
                    priority,
                    hand,
                );
                return match sent {
                    Some(sent) => Ok((sent, Led::ByLender)),
                    // Only an offered frame is left unbegun.
                    #[cfg(not(wz_link_keeps))]
                    None => Ok((false, Led::ByLender)),
                    #[cfg(wz_link_keeps)]
                    None => {
                        let kept = lease.keep_open();
                        if let Some(record) = record {
                            record.hold(kept.slot());
                        }
                        self.route.tx.conduits.keeps_batch();
                        Err(kept)
                    }
                };
            }
            #[cfg(feature = "tx-lend-only")]
            {
                lease.give_back();
                #[cfg(feature = "link-loss-count")]
                crate::runtime_cell::WordCell::fetch_add(
                    &link.lost,
                    1,
                    core::sync::atomic::Ordering::Relaxed,
                );
                let _ = self.route.tx.refuse(crate::link::LinkDropCause::NoTxSlot);
                Ok((false, Led::Lost))
            }
            #[cfg(not(feature = "tx-lend-only"))]
            {
                own.clear();
                own.extend_from_slice(lease.as_slice());
                lease.give_back();
                Ok((false, Led::Moved))
            }
        })
    }

    /// A frame sent whole of `reliable`'s channel on `priority`'s conduit, written by `frame` into
    /// the slot the conduit's link lends with its room, held to `want`, and handed over, under one
    /// hold of that link's driver. Nothing of the slot is recorded or parked: the frame leaves
    /// before the conduit's lock, which every other send of the conduit takes, is let go, and the
    /// held driver keeps the link from being retired with the slot meanwhile. A link that lends
    /// nothing with its room has the frame claimed, the room answered; a frame past the slot, or
    /// refused, gives the slot back.
    #[cfg(wz_whole_frames)]
    fn send_whole(
        &self,
        priority: Priority,
        reliable: bool,
        want: usize,
        deadline: &mut PushDeadline,
        frame: &mut dyn FnMut(&mut [u8]) -> Result<usize, CodecError>,
    ) -> WholeFrame {
        let reliability = channel(reliable);
        // A build that routes no conduit elsewhere sends each by the binding's own link.
        let link = self.route.own;
        let Some(driver) = link.hold() else {
            let _ = self.route.writer_gone(reliability, priority);
            return WholeFrame::NoRoom(LinkRoom::Gone);
        };
        let (answer, lent) =
            BoxedLinkDriver::wait_for_room_lent(&*driver, reliability, priority, deadline.ask());
        deadline.spend(answer.waited_us);
        if answer.room != LinkRoom::Free {
            if let Some(lent) = lent {
                BoxedLinkDriver::tx_slot_abort(&*driver, lent.grant.slot);
            }
            drop(driver);
            if answer.room == LinkRoom::Gone {
                let _ = self.route.writer_gone(reliability, priority);
            }
            return WholeFrame::NoRoom(answer.room);
        }
        let Some(lent) = lent else {
            return WholeFrame::Claim { room_asked: true };
        };
        // SAFETY: the held driver of `link` lent the slot with its room just now, and it was
        // neither sent nor aborted since.
        let mut lease = unsafe { crate::tx_lease::TxLease::lent(&*driver, lent) };
        lease.hold_to(want);
        // The lease's drop gives the slot back where the frame is not written.
        let len = match frame(lease.rest_mut()) {
            Ok(len) => len,
            Err(CodecError::BufferOverflow) => return WholeFrame::Past,
            Err(error) => return WholeFrame::Refused(error),
        };
        lease.advance(len);
        let sent = self.route.tx.emit_on_link(
            link,
            &[],
            Some(&mut lease),
            reliability,
            priority,
            super::Handover::Queued,
        );
        WholeFrame::Handed {
            sent: sent == Some(true),
            len,
        }
    }

    /// Give conduit `conduit`'s slot `open` back unsent, on the link that records it; a link
    /// that went gave it back as it went.
    fn give_back_slot(&self, conduit: usize, open: crate::tx_lease::OpenSlot) {
        self.route.with_batch_holder(conduit, open.slot(), |found| {
            let Some(link) = found else {
                return;
            };
            let _ = link
                .batch_slots
                .get(conduit)
                .and_then(super::LentRecord::take);
            if let Some(driver) = link.hold() {
                open.abort(&*driver);
            }
        });
    }
}
