// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link's transport as a send place reads it: the wire one conduit's batch leaves by
//! ([`LinkWire`]), the route of the transport's frames with its room asked of the link the
//! conduit routes to, and the bytes the batch is written in ([`LinkLend`]): a slot that link
//! lends, where it lends one that holds the batch, and the place's own buffer otherwise, as the
//! conduit's batch was staged before a place wrote it.

#[cfg(feature = "transport-tx-lend")]
use core::cell::RefCell;

use crate::link::{BoxedLinkDriver, LinkRoom, RoomAnswer, RoomWait, SessionRuntime};
use crate::qos::Priority;
use crate::reliability::Reliability;
use crate::send_place::{BatchBytes, BatchFor, BatchLend, PlaceOffer, PlaceWire, Waited};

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
    /// Given back with the send where no frame took it (`RoomLent`'s drop).
    #[cfg(feature = "transport-tx-lend")]
    room: RefCell<RoomLent<'r, R>>,
}

impl<'r, 'a, R: SessionRuntime> LinkWire<'r, 'a, R> {
    /// The wire of a send over `route`.
    pub fn new(route: &'r TxRoute<'a, R>) -> Self {
        Self {
            route,
            #[cfg(feature = "transport-tx-lend")]
            room: RefCell::new(RoomLent::none()),
        }
    }
}

impl<R: SessionRuntime> PlaceWire for LinkWire<'_, '_, R> {
    /// Handed to the link the conduit routes to: a datagram the link did not write is lost and
    /// counted there, and one whose writer went closes the link's send gate.
    ///
    /// A build that only lends has no door for bytes built outside a slot: the datagram is
    /// refused and the refusal counted, as its send of a frame with no slot is.
    fn offer(&self, datagram: &[u8], priority: Priority, reliable: bool) -> PlaceOffer {
        #[cfg(not(feature = "tx-lend-only"))]
        let sent = self.route.send_wire(datagram, channel(reliable), priority);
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

    /// A link takes or loses each datagram it is handed: none is left for want of room, which a
    /// frame asks for before it is written ([`Self::frame_room`]).
    fn wait_room(&self, _wait_us: u64) -> Waited {
        Waited {
            room: true,
            waited_us: 0,
        }
    }

    fn ended(&self) -> bool {
        false
    }

    /// The room of the queue the frame's class leaves by on the link the conduit routes to; a
    /// link that lends its slots from a pool lends the frame's with the answer, which the
    /// frame's claim takes ([`LinkLend`]). A link whose writer went closes its send gate.
    fn frame_room(&self, priority: Priority, reliable: bool, wait: RoomWait) -> RoomAnswer {
        let reliability = channel(reliable);
        #[cfg(feature = "transport-tx-lend")]
        let answer = {
            let on = self.route.conduit_link_on(reliability, priority);
            let (answer, grant) = match on.tx().hold() {
                Some(driver) => {
                    BoxedLinkDriver::wait_for_room_lent(&*driver, reliability, priority, wait)
                }
                None => (RoomAnswer::at_once(LinkRoom::Gone), None),
            };
            // The slot an earlier frame was lent and did not take goes back as this one replaces it.
            *self.room.borrow_mut() = RoomLent {
                on: Some(on),
                grant,
            };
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
/// buffer of the place's own. Each batch is counted where it was written by what it opened with.
pub struct LinkLend {
    /// The conduit's index: where the lending link records the slot.
    #[cfg(feature = "transport-tx-lend")]
    conduit: usize,
    /// The most bytes a batch holds: the transport's batch budget.
    budget: usize,
    /// What the claimed batch opened with, and where it is written; `None` with no claim.
    claim: Option<(BatchFor, Lent)>,
    /// The slot the claimed batch is written in.
    #[cfg(feature = "transport-tx-lend")]
    slot: Option<crate::tx_lease::OpenSlot>,
    /// The buffer the claimed batch is written in where no slot holds it.
    #[cfg(not(feature = "tx-lend-only"))]
    own: alloc::vec::Vec<u8>,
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

impl LinkLend {
    /// The bytes of conduit `conduit`'s batches, of up to `budget` bytes each.
    pub fn new(conduit: usize, budget: usize) -> Self {
        // A build that lends no slot has none to record.
        #[cfg(not(feature = "transport-tx-lend"))]
        let _ = conduit;
        Self {
            #[cfg(feature = "transport-tx-lend")]
            conduit,
            budget,
            claim: None,
            #[cfg(feature = "transport-tx-lend")]
            slot: None,
            #[cfg(not(feature = "tx-lend-only"))]
            own: alloc::vec::Vec::new(),
            #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
            batches: super::BatchLendCounts::default(),
            #[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
            fragments: super::FragmentLendCounts::default(),
            #[cfg(feature = "transport-tx-lend")]
            frames: super::FrameLendCounts::default(),
        }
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

    /// Count a batch that opened with `kind` and left from `lent`. A build without windows or
    /// chains opens no batch of that kind, and has no count of it.
    #[cfg(feature = "transport-tx-lend")]
    fn count(&mut self, kind: crate::send_place::BatchKind, lent: Lent) {
        use crate::send_place::BatchKind;
        fn bump(count: &mut u32) {
            *count = count.wrapping_add(1);
        }
        match kind {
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

    /// Count a batch of `kind` whose slot could not leave by the link that lent it: copied out
    /// to the link its conduit routes to now (`moved`), or lost. Only a window's batch outlives
    /// the call that opened it, so only its count says so.
    #[cfg(feature = "transport-tx-lend")]
    fn count_unled(&mut self, kind: crate::send_place::BatchKind, moved: bool) {
        #[cfg(feature = "transport-batching")]
        if kind == crate::send_place::BatchKind::Batch {
            let count = if moved {
                &mut self.batches.moved_to_heap
            } else {
                &mut self.batches.lost
            };
            *count = count.wrapping_add(1);
        }
        #[cfg(not(feature = "transport-batching"))]
        let _ = (kind, moved);
    }
}

impl BatchBytes for LinkLend {
    fn capacity(&self) -> usize {
        self.budget
    }

    fn bytes(&mut self) -> &mut [u8] {
        #[cfg(feature = "transport-tx-lend")]
        if let Some(open) = self.slot.as_mut() {
            // SAFETY: the slot is held for this conduit on the link that lent it until the batch
            // leaves or is let go, and both take it from here first (`BatchLend::offer`,
            // `BatchLend::release`), under the place's one sender.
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
}

impl<'r, 'a, R: SessionRuntime> BatchLend<LinkWire<'r, 'a, R>> for LinkLend {
    /// A slot of the link the conduit routes to, held to the batch; where it lends none, or none
    /// that holds the batch, the place's own buffer, except in a build that has none, where the
    /// batch is refused for want of a slot and the refusal counted.
    fn claim(&mut self, wire: &LinkWire<'r, 'a, R>, want: usize, what: BatchFor) -> bool {
        #[cfg(feature = "tx-lend-only")]
        {
            if let SlotAnswer::Lent(open) = wire.lend_slot(self.conduit, want, what) {
                self.slot = Some(open);
                self.claim = Some((what, Lent::Slot));
                return true;
            }
            let _ = wire.route.tx.refuse(crate::link::LinkDropCause::NoTxSlot);
            false
        }
        #[cfg(not(feature = "tx-lend-only"))]
        {
            #[cfg(feature = "transport-tx-lend")]
            let lent = match wire.lend_slot(self.conduit, want, what) {
                SlotAnswer::Lent(open) => {
                    self.slot = Some(open);
                    self.claim = Some((what, Lent::Slot));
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
            self.own.clear();
            self.own.resize(want, 0);
            self.claim = Some((what, lent));
            true
        }
    }

    /// The slot handed to the link that lent it where the conduit still routes there, and the
    /// buffer to the link it routes to: what that link made of it.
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
        #[cfg(feature = "transport-tx-lend")]
        if let Some(mut open) = self.slot.take() {
            open.wrote(len);
            let (sent, led) = wire.send_slot(self.conduit, open, priority, reliable);
            match led {
                Led::ByLender => self.count(what.kind, lent),
                #[cfg(not(feature = "tx-lend-only"))]
                Led::Moved => self.count_unled(what.kind, true),
                Led::Lost => self.count_unled(what.kind, false),
            }
            return if sent {
                PlaceOffer::Sent
            } else {
                PlaceOffer::Failed
            };
        }
        #[cfg(feature = "transport-tx-lend")]
        self.count(what.kind, lent);
        #[cfg(not(feature = "transport-tx-lend"))]
        let _ = (what, lent);
        #[cfg(not(feature = "tx-lend-only"))]
        {
            wire.offer(self.own.get(..len).unwrap_or_default(), priority, reliable)
        }
        #[cfg(feature = "tx-lend-only")]
        {
            PlaceOffer::Failed
        }
    }

    fn release(&mut self, wire: &LinkWire<'r, 'a, R>) {
        self.claim = None;
        #[cfg(feature = "transport-tx-lend")]
        if let Some(open) = self.slot.take() {
            wire.give_back_slot(self.conduit, open);
        }
        #[cfg(not(feature = "transport-tx-lend"))]
        let _ = wire;
    }
}

/// What a link answered a claim's ask for a slot.
#[cfg(feature = "transport-tx-lend")]
enum SlotAnswer {
    /// A slot that holds the batch, held for the conduit on the link that lent it.
    Lent(crate::tx_lease::OpenSlot),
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
    /// The link its conduit routes to now, as a copy: the lender's slot went back.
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
        let grant = self.room.borrow_mut().take_on(link);
        let Some(mut lease) =
            self.route
                .lease_with_room(link, &*driver, grant, want, what.priority)
        else {
            return SlotAnswer::None;
        };
        // A frame built in a shorter slot would close before the batch does and put other bytes
        // on the wire; the lease's drop gives the slot back.
        if lease.capacity() < want {
            return SlotAnswer::Short;
        }
        lease.hold_to(want);
        let open = lease.keep_open();
        record.hold(open.slot());
        SlotAnswer::Lent(open)
    }

    /// Send `open`, conduit `conduit`'s batch of `reliable`'s channel on `priority`, found on the
    /// link that records it: as the slot where the conduit still routes to that link, and copied
    /// to the link it routes to otherwise, except in a build with no heap, where it is lost and
    /// the refusal counted. Whether a link wrote it, and which.
    fn send_slot(
        &self,
        conduit: usize,
        open: crate::tx_lease::OpenSlot,
        priority: Priority,
        reliable: bool,
    ) -> (bool, Led) {
        let reliability = channel(reliable);
        self.route.with_batch_holder(conduit, open.slot(), |found| {
            // A link that went gave back what it lent as it went, the batch in it among them.
            let Some(link) = found else {
                return (false, Led::Lost);
            };
            let _ = link
                .batch_slots
                .get(conduit)
                .and_then(super::LentRecord::take);
            let Some(driver) = link.hold() else {
                return (false, Led::Lost);
            };
            // SAFETY: `link` recorded the slot for this conduit until the line above, and every
            // send or abort of a conduit's slot clears the record first, under the conduit's one
            // sender, which the caller is.
            let mut lease = unsafe { crate::tx_lease::TxLease::pick_up(&*driver, open) };
            if self.route.conduit_routes_to(link, reliability, priority) {
                let sent = self.route.tx.emit_on_link(
                    link,
                    &[],
                    Some(&mut lease),
                    reliability,
                    priority,
                    false,
                );
                return (sent, Led::ByLender);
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
                (false, Led::Lost)
            }
            #[cfg(not(feature = "tx-lend-only"))]
            {
                let bytes = lease.as_slice().to_vec();
                lease.give_back();
                (
                    self.route.send_wire(&bytes, reliability, priority),
                    Led::Moved,
                )
            }
        })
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
