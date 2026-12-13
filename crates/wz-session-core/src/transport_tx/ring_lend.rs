// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bytes of one conduit's batch where a link's ring holds one record (`wz_ring_place`): that
//! record, reserved of the binding's link with the room of the batch's frame
//! ([`BoxedLinkDriver::ring_reserve`]), written where it lies ([`RingRecord::bytes_mut`]) and
//! handed over from there ([`BoxedLinkDriver::ring_commit`]). The build routes every conduit to its binding's one link,
//! so the record is always that link's. The link records it at the conduit's index, as it records
//! a lent slot, so a batch held open across the calls of a window finds out whether its link
//! still holds it, and a link that leaves gives it back ([`RingLend::move_off`]).

#[cfg(feature = "codec-push")]
use sce_forge_runtime::codec::CodecError;

#[cfg(feature = "codec-push")]
use crate::link::RoomWait;
use crate::link::SessionRuntime;
use crate::link::{BoxedLinkDriver, LinkDropCause, LinkRoom, LinkSendOutcome, RingRecord};
use crate::qos::Priority;
use crate::reliability::Reliability;
use crate::send_place::{BatchBytes, BatchFor, BatchKind, BatchLend, PlaceOffer, Reserved};
use crate::send_wire_error::SendWireError;
use crate::tx_deadline::{PushDeadline, PushOutcome};

use super::link_place::LinkWire;
#[cfg(feature = "codec-push")]
use super::TxRoute;
use super::{Handover, LentFrame, TxConduits};

/// The index of the conduit a batch claimed on `priority` rides, at which its link records the
/// batch's record.
fn conduit_of<R: SessionRuntime>(priority: Priority) -> usize {
    TxConduits::<R>::conduit_index(priority)
}

/// The batch of one conduit in its link's ring record: the record while a batch is claimed, with
/// what the batch opened with, and where its batches were written, counted.
pub struct RingLend {
    claim: Option<(BatchFor, RingRecord)>,
    /// Whether the claimed batch may stay open past its first message: a link whose records come
    /// from a pool its session's other links share keeps none while the pool has no other free.
    #[cfg(all(feature = "transport-batching", feature = "session-unicast-accept"))]
    keeps: bool,
    #[cfg(feature = "transport-batching")]
    batches: super::BatchLendCounts,
    #[cfg(feature = "transport-fragmentation")]
    fragments: super::FragmentLendCounts,
    frames: super::FrameLendCounts,
}

impl core::fmt::Debug for RingLend {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RingLend")
            .field("claim", &self.claim)
            .finish_non_exhaustive()
    }
}

impl Default for RingLend {
    fn default() -> Self {
        Self::new()
    }
}

impl RingLend {
    /// The batches of a conduit, none claimed.
    pub fn new() -> Self {
        Self {
            claim: None,
            #[cfg(all(feature = "transport-batching", feature = "session-unicast-accept"))]
            keeps: true,
            #[cfg(feature = "transport-batching")]
            batches: super::BatchLendCounts::default(),
            #[cfg(feature = "transport-fragmentation")]
            fragments: super::FragmentLendCounts::default(),
            frames: super::FrameLendCounts::default(),
        }
    }

    /// Where the batches a window held open were written.
    #[cfg(feature = "transport-batching")]
    pub fn batch_counts(&self) -> super::BatchLendCounts {
        self.batches
    }

    /// Where fragments were written.
    #[cfg(feature = "transport-fragmentation")]
    pub fn fragment_counts(&self) -> super::FragmentLendCounts {
        self.fragments
    }

    /// Where frames sent outside a window were written.
    pub fn frame_counts(&self) -> super::FrameLendCounts {
        self.frames
    }

    /// `link` leaves the session: the record it holds for the claimed batch goes back to it and
    /// the batch in it is lost, counted, and refused for want of a record, as a lend-only build
    /// keeps no copy to carry it on another link. Whether the batch is still the place's: `true`
    /// where `link` holds nothing of it.
    #[cfg(all(feature = "transport-batching", feature = "session-unicast"))]
    pub(crate) fn move_off<R: SessionRuntime>(
        &mut self,
        link: &super::LinkTx<R>,
        len: usize,
        tx: &super::TransportTx<R>,
    ) -> bool {
        let _ = len;
        let Some((what, record)) = self.claim.as_ref() else {
            return true;
        };
        let Some(held) = link.batch_slots.get(conduit_of::<R>(what.priority)) else {
            return true;
        };
        if !held.holds(record.slot()) {
            return true;
        }
        let _ = held.take();
        let Some((_, record)) = self.claim.take() else {
            return true;
        };
        if let Some(driver) = link.hold() {
            BoxedLinkDriver::ring_abort(&*driver, record);
        }
        self.count_lost();
        let _ = tx.refuse(LinkDropCause::NoTxSlot);
        false
    }

    /// Count the claimed batch by what it opened with, once its first frame is in it.
    // Out of line: each batch the place's body opens counts, and the count inlined at each of
    // them cost more than the call.
    #[inline(never)]
    fn count(&mut self) {
        fn bump(count: &mut u32) {
            *count = count.wrapping_add(1);
        }
        let Some(kind) = self.claim.as_ref().map(|(what, _)| what.kind) else {
            return;
        };
        match kind {
            BatchKind::Frame => bump(&mut self.frames.slot_frames),
            BatchKind::Batch => {
                #[cfg(feature = "transport-batching")]
                bump(&mut self.batches.slot_frames);
            }
            BatchKind::Fragment => {
                #[cfg(feature = "transport-fragmentation")]
                bump(&mut self.fragments.slot_fragments);
            }
        }
    }

    /// Count a window's batch whose record its link no longer holds: lost with the link. Only a
    /// window's batch outlives the call that opened it, so only its count says so.
    fn count_lost(&mut self) {
        #[cfg(feature = "transport-batching")]
        {
            self.batches.lost = self.batches.lost.wrapping_add(1);
        }
    }

    /// Reserve the record of the binding's link for a batch of up to `want` bytes opened as
    /// `what` says, with that link's room for the batch's frame waited for within `room` where it
    /// holds a deadline, which the wait spends; recorded on the link at the conduit's index. A
    /// frame sent whole is written in what the link lends; every other batch needs the whole ask.
    /// A link that lends no record, or one too short, refuses the batch for want of a slot,
    /// counted.
    fn lend<R: SessionRuntime>(
        &mut self,
        wire: &LinkWire<'_, '_, R>,
        want: usize,
        what: BatchFor,
        room: Option<&mut PushDeadline>,
    ) -> Reserved {
        let route = wire.route;
        let reliability = Reliability::from_reliable_bool(what.reliable);
        let link = route.own;
        let unlent = || {
            let _ = route.tx.refuse(LinkDropCause::NoTxSlot);
            Reserved::Unlent
        };
        let Some(driver) = link.hold() else {
            if room.is_none() {
                return unlent();
            }
            let _ = route.writer_gone(reliability, what.priority);
            return Reserved::NoRoom(LinkRoom::Gone);
        };
        let wait = room
            .as_deref()
            .map(|deadline| deadline.ask().for_links(R::LINKS_WAIT_FOR_ROOM));
        // A batch whose sender holds a promise of its room is lent that room, asking for none.
        #[cfg(feature = "room-promises")]
        let (answer, record) = if what.promised {
            let lent = BoxedLinkDriver::tx_lend_promised(&*driver, want, what.priority);
            // SAFETY: the link lent the slot just now, a lend of `tx_lend`'s, and it is neither
            // sent nor aborted; a driver's lend names memory its headroom lies in.
            let record = lent.map(|lent| unsafe { RingRecord::of(lent) });
            (crate::link::RoomAnswer::at_once(LinkRoom::Free), record)
        } else {
            BoxedLinkDriver::ring_reserve(&*driver, want, reliability, what.priority, wait)
        };
        #[cfg(not(feature = "room-promises"))]
        let (answer, record) =
            BoxedLinkDriver::ring_reserve(&*driver, want, reliability, what.priority, wait);
        if let Some(deadline) = room {
            deadline.spend(answer.waited_us);
        }
        if answer.room != LinkRoom::Free {
            drop(driver);
            if answer.room == LinkRoom::Gone {
                let _ = route.writer_gone(reliability, what.priority);
            }
            return Reserved::NoRoom(answer.room);
        }
        let Some(record) = record else {
            return unlent();
        };
        let want = if what.kind == BatchKind::Frame {
            core::cmp::min(want, record.room())
        } else {
            want
        };
        let Some(held) = link.batch_slots.get(conduit_of::<R>(what.priority)) else {
            BoxedLinkDriver::ring_abort(&*driver, record);
            return unlent();
        };
        if record.room() < want {
            BoxedLinkDriver::ring_abort(&*driver, record);
            return unlent();
        }
        // A record no batch names would be one the conduit and its link disagree on, which the
        // conduit's one sender rules out: given back rather than lost under the new one.
        if let Some(stale) = held.take() {
            BoxedLinkDriver::tx_slot_abort(&*driver, stale);
        }
        let record = record.held_to(want);
        held.hold(record.slot());
        #[cfg(all(feature = "transport-batching", feature = "session-unicast-accept"))]
        {
            self.keeps = what.kind != BatchKind::Batch || BoxedLinkDriver::tx_slot_spare(&*driver);
        }
        self.claim = Some((what, record));
        Reserved::Claimed
    }

    /// Have `frame` write one frame of `reliable`'s channel into the record the binding's link
    /// lends with its room now, held to `want` bytes, and commit it in the same call: whether the
    /// link sent it, and its length. Nothing of the record is kept or recorded on the link, whose
    /// held driver keeps it from being retired meanwhile. `None`, with the record given back and
    /// nothing counted, where the link has no room now or lends no record, and where `frame` does
    /// not fit it. `ask` is the message's kind of wait, which waits for nothing here.
    #[cfg(feature = "codec-push")]
    #[inline(always)]
    pub(super) fn send_at_rest<R: SessionRuntime>(
        &mut self,
        route: &TxRoute<'_, R>,
        want: usize,
        (priority, reliable): (Priority, bool),
        ask: RoomWait,
        frame: &mut dyn FnMut(&mut [u8]) -> Result<usize, CodecError>,
    ) -> Option<(bool, usize)> {
        let reliability = Reliability::from_reliable_bool(reliable);
        let link = route.own;
        let driver = link.hold()?;
        let (answer, record) =
            BoxedLinkDriver::ring_reserve(&*driver, want, reliability, priority, Some(ask));
        if answer.room != LinkRoom::Free {
            return None;
        }
        let mut record = record?.held_to(want);
        let Ok(len) = frame(record.bytes_mut()) else {
            BoxedLinkDriver::ring_abort(&*driver, record);
            return None;
        };
        self.frames.slot_frames = self.frames.slot_frames.wrapping_add(1);
        let mut lent = RingFrame::new(&*driver, record, len);
        let sent = route.tx.emit_on_link(
            link,
            &[],
            Some(&mut lent as &mut dyn LentFrame),
            reliability,
            priority,
            Handover::Queued,
        );
        Some((sent == Some(true), len))
    }
}

/// A record of a link's ring with a frame of `len` bytes written in it, handed to the emit seam
/// that sends it: committed where the seam hands it over, and given back where it does not.
pub(super) struct RingFrame<'d, D: BoxedLinkDriver + ?Sized> {
    driver: &'d D,
    record: Option<RingRecord>,
    len: usize,
}

impl<'d, D: BoxedLinkDriver + ?Sized> RingFrame<'d, D> {
    /// `record` of `driver`'s ring, `len` bytes written in it.
    pub(super) fn new(driver: &'d D, record: RingRecord, len: usize) -> Self {
        Self {
            driver,
            record: Some(record),
            len,
        }
    }
}

impl<D: BoxedLinkDriver + ?Sized> LentFrame for RingFrame<'_, D> {
    fn wire_len(&self) -> usize {
        self.len
    }

    fn hand_over(&mut self, reliability: Reliability, priority: Priority) -> LinkSendOutcome {
        match self.record.take() {
            Some(record) => self
                .driver
                .ring_commit(record, self.len, reliability, priority),
            None => LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot),
        }
    }
}

impl<D: BoxedLinkDriver + ?Sized> Drop for RingFrame<'_, D> {
    fn drop(&mut self) {
        if let Some(record) = self.record.take() {
            self.driver.ring_abort(record);
        }
    }
}

impl BatchBytes for RingLend {
    /// What the batch asks for: the frame budget bounds it, and a link lends a record of what it
    /// is asked.
    fn capacity(&self) -> usize {
        usize::MAX
    }

    /// The claimed record's bytes, which its link reserved for the batch until it leaves or is
    /// let go; none where no batch is claimed.
    fn bytes(&mut self) -> &mut [u8] {
        match self.claim.as_mut() {
            Some((_, record)) => record.bytes_mut(),
            None => &mut [],
        }
    }

    fn written(&self, len: usize) -> &[u8] {
        self.claim
            .as_ref()
            .and_then(|(_, record)| record.bytes().get(..len))
            .unwrap_or_default()
    }

    fn began(&mut self) {
        self.count();
    }

    fn reopened(&mut self, what: BatchFor) {
        if let Some((claimed, _)) = self.claim.as_mut() {
            *claimed = what;
        }
    }

    fn keeps_open(&self) -> bool {
        #[cfg(all(feature = "transport-batching", feature = "session-unicast-accept"))]
        {
            self.keeps
        }
        #[cfg(not(all(feature = "transport-batching", feature = "session-unicast-accept")))]
        {
            true
        }
    }
}

impl<'r, 'a, R: SessionRuntime> BatchLend<LinkWire<'r, 'a, R>> for RingLend {
    fn claim(&mut self, wire: &LinkWire<'r, 'a, R>, want: usize, what: BatchFor) -> bool {
        self.lend(wire, want, what, None) == Reserved::Claimed
    }

    /// The record reserved with the frame's room in one ask of the binding's link.
    fn reserve(
        &mut self,
        wire: &LinkWire<'r, 'a, R>,
        want: usize,
        what: BatchFor,
        deadline: &mut PushDeadline,
    ) -> Reserved {
        self.lend(wire, want, what, Some(deadline))
    }

    /// The record committed to the link that holds it, through the emit seam every frame leaves
    /// by, to wait behind what the link is writing; a link that no longer holds it went with it,
    /// and the batch is lost.
    fn offer(
        &mut self,
        wire: &LinkWire<'r, 'a, R>,
        len: usize,
        priority: Priority,
        reliable: bool,
    ) -> PlaceOffer {
        let Some((what, record)) = self.claim.take() else {
            return PlaceOffer::Failed;
        };
        let link = wire.route.own;
        let held = link.batch_slots.get(conduit_of::<R>(what.priority));
        if !held.is_some_and(|held| held.holds(record.slot())) {
            self.count_lost();
            return PlaceOffer::Failed;
        }
        let _ = held.and_then(super::LentRecord::take);
        let Some(driver) = link.hold() else {
            self.count_lost();
            return PlaceOffer::Failed;
        };
        let mut frame = RingFrame::new(&*driver, record, len);
        let sent = wire.route.tx.emit_on_link(
            link,
            &[],
            Some(&mut frame as &mut dyn LentFrame),
            Reliability::from_reliable_bool(reliable),
            priority,
            Handover::Queued,
        );
        if sent == Some(true) {
            PlaceOffer::Sent
        } else {
            PlaceOffer::Failed
        }
    }

    fn release(&mut self, wire: &LinkWire<'r, 'a, R>) {
        let Some((what, record)) = self.claim.take() else {
            return;
        };
        let link = wire.route.own;
        let held = link.batch_slots.get(conduit_of::<R>(what.priority));
        // A link that no longer records it took it back as it went.
        if !held.is_some_and(|held| held.holds(record.slot())) {
            return;
        }
        let _ = held.and_then(super::LentRecord::take);
        if let Some(driver) = link.hold() {
            BoxedLinkDriver::ring_abort(&*driver, record);
        }
    }

    /// The record is still the claim's where the link records it for the conduit; a link that
    /// went gave it back as it went, and the batch in it is lost.
    fn holds_claim(&mut self, wire: &LinkWire<'r, 'a, R>) -> bool {
        let Some((what, record)) = self.claim.as_ref() else {
            return true;
        };
        let held = wire
            .route
            .own
            .batch_slots
            .get(conduit_of::<R>(what.priority));
        if held.is_some_and(|held| held.holds(record.slot())) {
            return true;
        }
        self.claim = None;
        self.count_lost();
        false
    }

    /// A lend-only build has no buffer of its own: a batch its link lends no record for is
    /// refused, as the claim counted it.
    fn unlent(&self) -> Result<PushOutcome, SendWireError> {
        Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot))
    }

    /// A frame sent whole is written in the record its link lends, which may end before the batch
    /// does; one that does not fit it is refused for want of a slot, and the refusal counted.
    fn fell_short(&self, wire: &LinkWire<'r, 'a, R>) -> Result<PushOutcome, SendWireError> {
        let _ = wire.route.tx.refuse(LinkDropCause::NoTxSlot);
        Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot))
    }
}
