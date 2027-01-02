// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bytes of one conduit's batch where each link lends its session one ring (`wz_ring_place`): a
//! record of it, reserved of the binding's link with the room of the batch's frame
//! ([`BoxedLinkDriver::ring_reserve`]), written where it lies ([`RingRecord::bytes_mut`]) and
//! handed over from there ([`BoxedLinkDriver::ring_commit`]). The build routes every conduit to its
//! binding's one link, so the record is always that link's: a batch held open across the calls of
//! a window keeps it, and it goes back to a link that leaves before the link is let go
//! ([`RingLend::move_off`]), or with the link where the two go together.

use crate::link::SessionRuntime;
use crate::link::{BoxedLinkDriver, LinkDropCause, LinkRoom, RingRecord, RoomWait};
use crate::qos::Priority;
use crate::reliability::Reliability;
use crate::send_place::{BatchBytes, BatchFor, BatchKind, BatchLend, PlaceOffer, Reserved};
use crate::send_wire_error::SendWireError;
use crate::tx_deadline::PushOutcome;

use super::link_place::LinkWire;

/// The batch of one conduit in its link's ring record: the record while a batch is claimed. It
/// counts nothing: every frame of the build is written in such a record.
pub struct RingLend {
    claim: Option<RingRecord>,
    /// Whether the claimed batch may stay open past its first message: a link whose records come
    /// from a pool its session's other links share keeps none while the pool has no other free.
    #[cfg(all(feature = "transport-batching", feature = "session-unicast-accept"))]
    keeps: bool,
}

/// How a claimed record is handed to its link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RecordHand {
    /// Only where the link has room for it, the record the claim's still otherwise. The record is
    /// the link's whatever room that has where this is not said.
    #[cfg(wz_ring_offers)]
    pub(super) keeps: bool,
    /// Whether it may wait in the link's ring for the batches behind it.
    #[cfg(wz_ring_offers)]
    pub(super) parks: bool,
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
        }
    }

    /// `link` leaves the session: the record it holds for the claimed batch goes back to it and
    /// the batch in it is lost, refused for want of a record, as a lend-only build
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
        let Some(record) = self.claim.take() else {
            return true;
        };
        if let Some(driver) = link.hold() {
            BoxedLinkDriver::ring_abort(&*driver, record);
        }
        let _ = tx.refuse(LinkDropCause::NoTxSlot);
        false
    }

    /// The claimed record handed to its link as `hand` says (`TxRoute::commit_record`), answered as
    /// the place makes of what the link made of
    /// it (`TransportTx::told`), or [`PlaceOffer::Full`] where it is the claim's still; a link that
    /// went took the record with it, and the batch is lost.
    // Out of line: a send hands a record over in one of three ways (`RecordHand`), and the commit laid
    // out for each of them was most of its body.
    #[inline(never)]
    fn hand_on<R: SessionRuntime>(
        &mut self,
        wire: &LinkWire<'_, '_, R>,
        len: usize,
        priority: Priority,
        reliable: bool,
        hand: RecordHand,
    ) -> PlaceOffer {
        self.hand_here(wire, len, priority, reliable, hand)
    }

    /// [`Self::hand_on`] in its caller's frame: the send of a batch, which lies under the link's write
    /// and hands each of its batches over at one place.
    // The record goes on from its place: by value it is copied to this frame, under every send.
    #[inline(always)]
    fn hand_here<R: SessionRuntime>(
        &mut self,
        wire: &LinkWire<'_, '_, R>,
        len: usize,
        priority: Priority,
        reliable: bool,
        hand: RecordHand,
    ) -> PlaceOffer {
        let link = wire.route.own;
        let Some(driver) = link.hold() else {
            self.claim = None;
            return PlaceOffer::Failed;
        };
        #[cfg(feature = "link-loss-count")]
        if let Some(record) = &mut self.claim {
            record.carry(wire.carried.get());
        }
        let reliability = Reliability::from_reliable_bool(reliable);
        wire.route
            .commit_record(&*driver, &mut self.claim, len, reliability, priority, hand)
            .map_or(PlaceOffer::Full, super::Took::offer)
    }

    /// Reserve the record of the binding's link for a batch of up to `want` bytes opened as
    /// `what` says, with that link's room for the batch's frame asked as `wait` says, where it says
    /// how; and how much of the message's wait the ask spent. A
    /// frame sent whole is written in what the link lends; every other batch needs the whole ask.
    /// A link that lends no record, or one too short, lends nothing.
    // Out of line: a batch, a fragment and a handshake message are each lent their record here, and
    // the link's reservation inlined at each of them cost more than the call.
    #[inline(never)]
    fn lend<R: SessionRuntime>(
        &mut self,
        wire: &LinkWire<'_, '_, R>,
        want: usize,
        what: BatchFor,
        wait: Option<RoomWait>,
    ) -> (Reserved, u64) {
        let route = wire.route;
        let reliability = Reliability::from_reliable_bool(what.reliable);
        let link = route.own;
        let Some(driver) = link.hold() else {
            let _ = route.writer_gone(reliability, what.priority);
            return (Reserved::NoRoom(LinkRoom::Gone), 0);
        };
        let wait = wait.map(|wait| wait.for_links(route.links_wait()));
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
        let waited_us = answer.waited_us;
        if answer.room != LinkRoom::Free {
            drop(driver);
            if answer.room == LinkRoom::Gone {
                let _ = route.writer_gone(reliability, what.priority);
            }
            return (Reserved::NoRoom(answer.room), waited_us);
        }
        let Some(record) = record else {
            return (Reserved::Unlent, waited_us);
        };
        if what.kind != BatchKind::Frame && record.room() < want {
            BoxedLinkDriver::ring_abort(&*driver, record);
            return (Reserved::Unlent, waited_us);
        }
        let record = record.held_to(want);
        #[cfg(all(feature = "transport-batching", feature = "session-unicast-accept"))]
        {
            self.keeps = what.kind != BatchKind::Batch || BoxedLinkDriver::tx_slot_spare(&*driver);
        }
        self.claim = Some(record);
        (Reserved::Claimed, waited_us)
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
            Some(record) => record.bytes_mut(),
            None => &mut [],
        }
    }

    fn written(&self, len: usize) -> &[u8] {
        self.claim
            .as_ref()
            .and_then(|record| record.bytes().get(..len))
            .unwrap_or_default()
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
    // The ring held the frame's room before the record was lent.
    const OFFERS_FULL: bool = false;

    fn claim(&mut self, wire: &LinkWire<'r, 'a, R>, want: usize, what: BatchFor) -> bool {
        self.lend(wire, want, what, None).0 == Reserved::Claimed
    }

    /// The record reserved with the frame's room in one ask of the binding's link.
    fn reserve(
        &mut self,
        wire: &LinkWire<'r, 'a, R>,
        want: usize,
        what: BatchFor,
        wait: Option<RoomWait>,
    ) -> (Reserved, u64) {
        self.lend(wire, want, what, wait)
    }

    /// The record committed to the link that holds it (`RingLend::hand_on`).
    fn offer(
        &mut self,
        wire: &LinkWire<'r, 'a, R>,
        len: usize,
        priority: Priority,
        reliable: bool,
    ) -> PlaceOffer {
        let hand = RecordHand {
            #[cfg(wz_ring_offers)]
            keeps: false,
            #[cfg(wz_ring_offers)]
            parks: false,
        };
        self.hand_on(wire, len, priority, reliable, hand)
    }

    /// As [`Self::offer`], the record the claim's still where the link has no room for it
    /// ([`BoxedLinkDriver::ring_offer`]).
    #[cfg(feature = "transport-batching")]
    fn offer_kept(
        &mut self,
        wire: &LinkWire<'r, 'a, R>,
        len: usize,
        priority: Priority,
        reliable: bool,
    ) -> PlaceOffer {
        let hand = RecordHand {
            keeps: true,
            parks: false,
        };
        self.hand_on(wire, len, priority, reliable, hand)
    }

    #[cfg(feature = "transport-batching")]
    #[inline(always)]
    fn offer_as(
        &mut self,
        wire: &LinkWire<'r, 'a, R>,
        len: usize,
        (priority, reliable): (Priority, bool),
        keeps: bool,
    ) -> PlaceOffer {
        let hand = RecordHand {
            keeps,
            parks: false,
        };
        self.hand_here(wire, len, priority, reliable, hand)
    }

    /// As [`Self::offer_kept`], the record left in the link's ring for the batches behind it while the
    /// ring has room for another.
    #[cfg(wz_link_parks)]
    fn offer_parked(
        &mut self,
        wire: &LinkWire<'r, 'a, R>,
        len: usize,
        priority: Priority,
        reliable: bool,
    ) -> PlaceOffer {
        let hand = RecordHand {
            keeps: true,
            parks: true,
        };
        self.hand_on(wire, len, priority, reliable, hand)
    }

    fn release(&mut self, wire: &LinkWire<'r, 'a, R>) {
        let Some(record) = self.claim.take() else {
            return;
        };
        let link = wire.route.own;
        if let Some(driver) = link.hold() {
            BoxedLinkDriver::ring_abort(&*driver, record);
        }
    }

    /// A lend-only build has no buffer of its own: a batch its link lends no record for, and a
    /// frame past the record it was lent, are refused for want of a slot, counted.
    fn unlent(&self, wire: &LinkWire<'r, 'a, R>) -> Result<PushOutcome, SendWireError> {
        let _ = wire.route.tx.refuse(LinkDropCause::NoTxSlot);
        Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot))
    }
}
