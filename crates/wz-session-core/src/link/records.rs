// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link's records, the transport's: the bytes a link reads into ([`RxRegion`]) and lends its
//! session to encode outbound frames into ([`TxRegion`]), each in one form whatever holds them,
//! and the tables a session lends its links theirs from ([`LinkRows`], [`LinkRecords`]).
//!
//! A region is its bytes and who gives them back: the heap profile's link, which allocated them
//! when it opened and frees them once with it, or a table of the session's arena, which lent a
//! buffer and takes it back when the region goes. Every link holds one type of
//! region, so the code that lends and writes its outbound frames, the transmit ring
//! ([`crate::tx_ring`]), is compiled once for every form of the memory and not once for
//! each.

use core::cell::Cell;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use core::cell::UnsafeCell;
use core::cmp::min;
use core::ptr::NonNull;

// The heap profile's form exists only in the heap profile: no link of a slot image owns its bytes.
#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
use alloc::boxed::Box;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use alloc::vec::Vec;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use super::SESSION_TX_SLOTS;
#[cfg(feature = "link-loss-count")]
use super::{Carried, LostFrames};
use super::{TxLent, TxSlot, TxSlotGrant};
use crate::bounded::{At, CellsAt, Laid};
use crate::byte_cells::{ByteBuf, CellFlag, CountedBuf, CountedByteCells, LentByteCells};
use crate::qos::Priority;
use crate::tx_ring::{Clear, Marked, Reservation, RingBroken, Through, TxRing};

#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
use super::lanes::TxLanes;

/// Where a region's bytes lie and who gives them back.
enum RegionBytes<F: CellFlag> {
    /// Bytes the link allocated when it opened, freed once, with the region.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    Heap(Vec<UnsafeCell<u8>>),
    /// A buffer a table lent, given back to its table when the region goes.
    Table(ByteBuf<F>),
    /// Blocks of the heap the link makes as its records want them, in lanes once its session is
    /// established ([`TxRegion::lanes`]).
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    Lanes(Box<TxLanes<F>>),
}

/// Where a frame a link lends room for goes among the link's records: in the lane of its
/// priority, or behind every other record ([`Self::LAST`], the link's Close). Only a link whose
/// records are lanes of blocks (`link-pipeline`, `TxRegion::lanes`) reads it; every other form of
/// the memory writes its records in the order they were lent, which puts the Close last already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxLane {
    /// The priority, `None` for last.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    priority: Option<Priority>,
}

impl TxLane {
    /// Behind every other record.
    pub const LAST: Self = Self {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        priority: None,
    };

    /// The lane of `priority`.
    pub const fn of(priority: Priority) -> Self {
        #[cfg(not(all(feature = "link-pipeline", not(feature = "session-slot"))))]
        let _ = priority;
        Self {
            #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
            priority: Some(priority),
        }
    }

    /// The priority of the lane, `None` for a record lent last.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    pub(super) const fn priority(self) -> Option<Priority> {
        self.priority
    }
}

/// A link's outbound memory: its transmit ring (`docs/design/link-tx-ring.md`), laid over bytes
/// that are the link's own for its life, of the heap (`Self::heap`) or of a table
/// ([`Self::slotted`], [`Self::whole`]). What the link lends its session is a reservation of the
/// ring, named by its place among the ring's records ([`TxSlot`]), and what the session hands back
/// is published there, never refused: everything that can be refused is refused at the lend,
/// before the session numbers or writes a byte. The link writes the published records to its wire
/// in the order they were lent, or, a datagram link, each as it is handed back
/// ([`Self::send_now`]).
pub struct TxRegion<F: CellFlag = Cell<bool>> {
    /// The ring over `bytes`, whose address it holds: declared first, so it goes before them.
    ring: TxRing<'static, F>,
    /// The most bytes one frame is written in, the link's head included: the session's batch,
    /// which bounds every frame it sends ([`Self::slot_len`]).
    record_len: usize,
    bytes: RegionBytes<F>,
    /// Whether what the ring has published was left there for a later write ([`Self::park`]),
    /// which the link owes no write of until a frame that may not wait is handed over behind it,
    /// the ring is full, or the link writes what it holds for another reason.
    #[cfg(any(test, feature = "test-doors", wz_link_parks))]
    parked: F,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> TxRegion<F> {
    /// A ring of `slots` frames of `slot_len` bytes each on the heap (none, with either 0).
    pub fn heap(slots: usize, slot_len: usize) -> Self {
        Self::of_heap(
            cells_of(alloc::vec![0u8; slots.saturating_mul(slot_len)]),
            slot_len,
        )
    }

    /// [`Self::heap`], or `None` when the heap has no room for the bytes.
    pub fn try_heap(slots: usize, slot_len: usize) -> Option<Self> {
        Some(Self::of_heap(
            heap_cells(slots.saturating_mul(slot_len))?,
            slot_len,
        ))
    }

    /// A ring over `cells`, the link's own, of frames of up to `record_len` bytes.
    fn of_heap(cells: Vec<UnsafeCell<u8>>, record_len: usize) -> Self {
        let len = cells.len();
        // SAFETY: the cells are the region's own allocation, which moves with the region but
        // stays where it is (a vector's buffer does not move with it) and is freed only with the
        // region, after the ring, declared before it; nothing but the ring reaches the bytes.
        let ring = unsafe { TxRing::over_raw(cells_ptr(&cells), len) };
        Self::over(ring, record_len, RegionBytes::Heap(cells))
    }

    /// The storage of a link whose receive buffer is `rx_len` bytes: room for at least the frames
    /// a session holds of its link at once (`SESSION_TX_SLOTS`), more when `slots` asks for more,
    /// each `slot_len` bytes, the session's batch as its shell states it. With no length stated a
    /// frame is as long as the receive buffer, which bounds the batch the session advertises and so
    /// every frame it sends (`BoxedLinkDriver::link_rx_capacity`); a shell that states its batch
    /// holds that and no more.
    pub fn for_link(slots: usize, slot_len: usize, rx_len: usize) -> Self {
        let (slots, slot_len) = link_shape(slots, slot_len, rx_len);
        Self::heap(slots, slot_len)
    }

    /// [`Self::for_link`], or `None` when the heap has no room for the bytes.
    pub fn try_for_link(slots: usize, slot_len: usize, rx_len: usize) -> Option<Self> {
        let (slots, slot_len) = link_shape(slots, slot_len, rx_len);
        Self::try_heap(slots, slot_len)
    }
}

#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
impl<F: CellFlag> TxRegion<F> {
    /// Records of blocks of the heap the link makes as it wants them, each loose record at most
    /// `record_len` bytes until its session is established and the records take its queue's shape
    /// ([`Self::shape`]): the outbound memory of a link whose buffers are its pipeline's
    /// (`wz_runtime_coop::link_storage::PipelineBuffers`). The block a handshake's messages are
    /// written in is made here and goes at the shape. `None` where the heap has no room for the
    /// book or that block.
    pub fn lanes(record_len: usize) -> Option<Self> {
        Self::of_lanes(TxLanes::new(record_len, true)?, record_len)
    }

    /// [`Self::lanes`] of a group's link, which opens no session: its records are loose for its
    /// life, each made as it is lent.
    pub fn group_lanes(record_len: usize) -> Option<Self> {
        Self::of_lanes(TxLanes::new(record_len, false)?, record_len)
    }

    fn of_lanes(lanes: TxLanes<F>, record_len: usize) -> Option<Self> {
        Some(Self {
            ring: TxRing::over(&mut []),
            record_len,
            bytes: RegionBytes::Lanes(crate::bounded::heap_box(|| lanes).ok()?),
            #[cfg(any(test, feature = "test-doors", wz_link_parks))]
            parked: F::new(false),
        })
    }

    /// Take the shape of the established session's queue, each block `block_len` bytes where the
    /// framing bounds a frame of its batch: lanes of blocks, as upstream's pipeline holds its
    /// batches (`docs/design/link-buffer-supply.md` section 4.1). Nothing for every other form,
    /// whose memory is laid when the link opens.
    pub fn shape(&self, shape: &crate::link::TxQueueShape, block_len: Option<usize>) {
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            lanes.shape(shape, block_len);
        }
    }

    /// Hold every frame of the control lane published from now on behind those published so far
    /// (`BoxedLinkDriver::tx_fence`). Nothing for every other form, whose frames leave in the
    /// order they were lent.
    pub fn fence(&self) {
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            lanes.fence();
        }
    }
}

impl<F: CellFlag> TxRegion<F> {
    /// A ring over `buf`, a buffer of a table, of frames of up to `slot_len` bytes: none with a
    /// `slot_len` of 0 or one past the buffer, which lends nothing. Out of line: every link a
    /// session's tables give a buffer lays its ring here, one body for all of them.
    #[inline(never)]
    pub fn slotted(buf: ByteBuf<F>, slot_len: usize) -> Self {
        let (base, len) = buf.raw();
        let record_len = if slot_len <= len { slot_len } else { 0 };
        let ring = match NonNull::new(base) {
            // SAFETY: the buffer is the region's for its life and given back to its table only
            // with the region, after the ring, declared before it; its `len` bytes at `base` stay
            // where the table laid them, and nothing but the ring reaches them meanwhile.
            Some(base) => unsafe { TxRing::over_raw(base, len) },
            None => TxRing::over(&mut []),
        };
        Self::over(ring, record_len, RegionBytes::Table(buf))
    }

    /// `buf`, a buffer of a table, as the ring of frames as long as it: the fixed-memory profile's
    /// outbound storage, zenoh-pico's one write buffer per transport.
    pub fn whole(buf: ByteBuf<F>) -> Self {
        let len = buf.raw().1;
        Self::slotted(buf, len)
    }

    fn over(ring: TxRing<'static, F>, record_len: usize, bytes: RegionBytes<F>) -> Self {
        Self {
            record_len: if ring.capacity() == 0 { 0 } else { record_len },
            ring,
            bytes,
            #[cfg(any(test, feature = "test-doors", wz_link_parks))]
            parked: F::new(false),
        }
    }

    /// Whether there is storage to lend.
    pub fn lends(&self) -> bool {
        self.record_len != 0
    }

    /// The most bytes one frame is written in, the head included: for lanes, a loose record's
    /// before the session is established and a block's after.
    pub fn slot_len(&self) -> usize {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.record_len();
        }
        self.record_len
    }

    /// How many frames of the longest the ring holds whole.
    pub fn slots(&self) -> usize {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.records();
        }
        self.bytes.len().checked_div(self.record_len).unwrap_or(0)
    }

    /// [`Self::lend`] of a frame that goes in `lane`: what a link whose records are lanes
    /// (`TxRegion::lanes`) lends by; every other form lends as [`Self::lend`] does.
    #[inline(always)]
    pub fn lend_for(&self, want: usize, headroom: usize, lane: TxLane) -> Option<TxLent> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.lend(want, headroom, lane);
        }
        let _ = lane;
        self.lend(want, headroom)
    }

    /// [`Self::has_room`] for a frame that goes in `lane`.
    #[inline(always)]
    pub fn has_room_for(&self, lane: TxLane) -> bool {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.has_room(lane);
        }
        let _ = lane;
        self.has_room()
    }

    /// Whether `frames` frames as long as the longest would be lent now in `lane`, one after
    /// another: the room a link promises a sender before the sender sends, which the link holds
    /// back from every other sender that asks for room until the promise is kept or given back.
    pub fn has_room_for_frames(&self, frames: usize, lane: TxLane) -> bool {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.has_room_for_frames(frames, lane);
        }
        let _ = lane;
        self.lends() && self.ring.has_room_for_records(frames, self.record_len)
    }

    /// Lend a reservation of the ring for a frame of `want` bytes behind `headroom` bytes the link
    /// writes its head into, held to the longest frame: `None` where there is no storage, the
    /// reservation would hold no byte of frame past the headroom, or the ring has no room for it
    /// now. Out of line: a link lends from several of its steps, one body for all of them.
    #[inline(never)]
    pub fn lend(&self, want: usize, headroom: usize) -> Option<TxLent> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.lend(want, headroom, TxLane::of(Priority::DEFAULT));
        }
        let room = min(headroom.saturating_add(want), self.record_len);
        if room <= headroom {
            return None;
        }
        let reserved = self.ring.reserve(room)?;
        Some(self.lent_of(&reserved, headroom))
    }

    /// [`Self::lend`] where the ring owes its link nothing, asked under one take of its hold
    /// ([`TxRing::reserve_clear`]): [`Clear::Owed`], nothing lent, where it owes a published frame,
    /// and [`Clear::Full`] where it owes none and lends none. A link that writes what it owes
    /// before it lends walks what it owes only where it owes. The frame goes in `lane`, as
    /// [`Self::lend_for`]'s does.
    #[inline(never)]
    pub fn lend_clear(&self, want: usize, headroom: usize, lane: TxLane) -> Clear<TxLent> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.lend_clear(want, headroom, lane);
        }
        let _ = lane;
        let room = min(headroom.saturating_add(want), self.record_len);
        // A frame that would hold no byte past its headroom is lent nothing; asked for none, the
        // ring still answers whether it owes.
        let ask = if room <= headroom { 0 } else { room };
        match self.ring.reserve_clear(ask) {
            Clear::Owed => Clear::Owed,
            Clear::Full => Clear::Full,
            Clear::Granted(reserved) => Clear::Granted(self.lent_of(&reserved, headroom)),
        }
    }

    /// What the session is lent for `reserved`, behind `headroom` bytes.
    fn lent_of(&self, reserved: &Reservation<'_>, headroom: usize) -> TxLent {
        TxLent {
            grant: TxSlotGrant {
                slot: slot_name(reserved.index()),
                headroom,
            },
            base: self.ring.start(reserved),
            len: reserved.room(),
        }
    }

    /// The reservation lent as `slot`, where it is lent still.
    fn lent(&self, slot: TxSlot) -> Option<Reservation<'static>> {
        let index = usize::try_from(slot.0).ok()?;
        // SAFETY: a reservation is lent by its name alone (`Self::lend` keeps no other), and the
        // session hands that name back once, to the call that ends the reservation here.
        unsafe { self.ring.resume(index) }
    }

    /// `read` on the bytes `start .. start + len` of the reservation lent as `slot`, which stays
    /// lent: none for bytes past it, or once it is not lent. What a link that keeps frames reads a
    /// kept frame's header by, and offers the frame to its socket by as often as it must.
    pub fn read<T>(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        read: impl FnOnce(&[u8]) -> T,
    ) -> Option<T> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.read(slot, start, len, read);
        }
        let lent = self.lent(slot)?;
        let end = start.checked_add(len)?;
        self.ring.bytes(&lent).get(start..end).map(read)
    }

    /// Let the reservation lent as `slot` go unsent.
    pub fn abort(&self, slot: TxSlot) {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            lanes.abort(slot);
            return;
        }
        if let Some(lent) = self.lent(slot) {
            self.ring.abort(lent);
        }
    }

    /// Publish the frame `start .. start + len` of the reservation lent as `slot`, sealed for the
    /// wire where it lies: `seal` is handed the reservation's bytes, the frame's start and its
    /// end, and whether the frame leads, nothing lent or published before it waiting to be
    /// written; it writes what goes in front of the frame into the headroom, may change the frame's
    /// bytes, and answers where the bytes to write lie (a framing's seal), or refuses the frame. The record is marked `mark` for the link's
    /// writer, and where it leads, handed to `write` at once, which answers the bytes it took
    /// ([`TxRing::hand_through`]). What became of it; `None`, the reservation let go, where
    /// the frame is not inside it or `seal` refuses it.
    pub fn publish(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        mark: impl Into<Marked>,
        seal: impl FnOnce(&mut [u8], usize, usize, bool) -> Option<(usize, usize)>,
        write: impl FnOnce(&[u8]) -> usize,
    ) -> Option<Through> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.publish(slot, start, len, mark, seal, write);
        }
        let index = usize::try_from(slot.0).ok()?;
        // SAFETY: as `Self::lent`'s: the session hands the name back once, to this call.
        unsafe {
            self.ring.hand_through(
                index,
                mark,
                |bytes, leads| {
                    let capacity = bytes.len();
                    start
                        .checked_add(len)
                        .filter(|&end| end <= capacity)
                        .and_then(|end| seal(bytes, start, end, leads))
                },
                write,
            )
        }
    }

    /// Publish the frame `start .. start + len` of the reservation lent as `slot`, sealed where it
    /// lies as [`Self::publish`] seals it, and write nothing of it where the ring still has room
    /// behind it for a frame of the longest ([`Self::has_room`]): the frame is left for a later
    /// write of everything published ([`Self::write_published`]), and the link owes no write
    /// meanwhile ([`Self::parked`]). `Some(true)` where it was left so; `Some(false)` where it was
    /// published and the ring has no such room, for the link to write what it holds now; `None`,
    /// the reservation let go, where the frame is not inside it or `seal` refuses it. A ring of
    /// one record has no room behind its one frame.
    #[cfg(any(test, feature = "test-doors", wz_link_parks))]
    pub fn park(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        mark: impl Into<Marked>,
        seal: impl FnOnce(&mut [u8], usize, usize, bool) -> Option<(usize, usize)>,
    ) -> Option<bool> {
        self.publish(slot, start, len, mark, seal, |_| 0)?;
        let room = self.has_room();
        if room {
            self.parked
                .store(true, core::sync::atomic::Ordering::Relaxed);
        }
        Some(room)
    }

    /// Whether what the ring has published was left for a later write (`Self::park`) and no
    /// write of it has begun since ([`Self::unpark`]). Never in a build whose rings leave nothing
    /// for later (`wz_link_parks`).
    pub fn parked(&self) -> bool {
        #[cfg(any(test, feature = "test-doors", wz_link_parks))]
        {
            self.parked.load(core::sync::atomic::Ordering::Relaxed)
        }
        #[cfg(not(any(test, feature = "test-doors", wz_link_parks)))]
        {
            false
        }
    }

    /// The link writes what the ring holds: nothing published is parked any more.
    pub fn unpark(&self) {
        #[cfg(any(test, feature = "test-doors", wz_link_parks))]
        self.parked
            .store(false, core::sync::atomic::Ordering::Relaxed);
    }

    /// Hand `send` the frame `start .. start + len` of the reservation lent as `slot`, which
    /// leaves at once, out of its turn: a datagram's. `None`, nothing sent and the reservation let
    /// go, where the frame is not inside it.
    pub fn send_now<T>(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        send: impl FnOnce(&[u8]) -> T,
    ) -> Option<T> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.send_now(slot, start, len, send);
        }
        let lent = self.lent(slot)?;
        let Some(end) = start.checked_add(len).filter(|&end| end <= lent.room()) else {
            self.ring.abort(lent);
            return None;
        };
        self.ring.take_now(lent, start, end, send)
    }

    /// Whether the first frame is published and waits to be written: a frame published behind
    /// one the session still writes waits for it, and is not owed until it leads.
    pub fn owes(&self) -> bool {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.owes();
        }
        self.ring.first_mark().is_some()
    }

    /// Whether a published frame waits behind one the session still writes. Never in lanes, which
    /// send each priority's records past the others'.
    pub fn holds_back(&self) -> bool {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(_) = &self.bytes {
            return false;
        }
        self.ring.holds_back()
    }

    /// Whether a frame as long as the longest would be lent now.
    pub fn has_room(&self) -> bool {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.has_room(TxLane::of(Priority::DEFAULT));
        }
        self.lends() && self.ring.has_room(self.record_len)
    }

    /// The mark of the first published record ([`Self::publish`]).
    pub fn first_mark(&self) -> Option<u8> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.first_mark();
        }
        self.ring.first_mark()
    }

    /// Hand `write` what is left of the first published record, and count what it answers it
    /// took: the bytes taken, or [`RingBroken`] ([`TxRing::take_record_part`]).
    pub fn write_first(&self, write: impl FnOnce(&[u8]) -> usize) -> Result<usize, RingBroken> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return Ok(lanes.write_first(write));
        }
        self.ring.take_record_part(write)
    }

    /// [`Self::write_first`] for a writer that may leave the rest of the record with its stream, a
    /// write posted from where the bytes lie that completes later (`None`): the record stays the
    /// first, its bytes where they lie, so the next call hands `write` the same rest. The bytes
    /// taken, or [`RingBroken`].
    pub fn write_first_posted(
        &self,
        write: impl FnOnce(&[u8]) -> Option<usize>,
    ) -> Result<usize, RingBroken> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return Ok(lanes.write_first_posted(write));
        }
        // The ring's first record is its oldest published, which stays first until taken whole.
        self.ring.take_record_part(|rest| write(rest).unwrap_or(0))
    }

    /// Hand `write` what is left of every published record from the first on, as many as lie
    /// published one after another, oldest first ([`TxRing::take_records_part`]), and count what
    /// it answers it took across them: the bytes taken. A link whose stream takes several records
    /// in one call writes the records a window published in one write. Lanes hand their first
    /// record alone. [`RingBroken`] as [`TxRing::take_records_part`] answers it.
    pub fn write_published(
        &self,
        write: impl FnOnce(&[&[u8]]) -> usize,
    ) -> Result<usize, RingBroken> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return Ok(lanes.write_first(|rest| write(&[rest])));
        }
        self.ring.take_records_part(write)
    }

    /// Drop every published record unwritten, the link having ended: what they held.
    #[cold]
    #[inline(never)]
    pub fn discard(&self) -> Unwritten {
        let mut unwritten = Unwritten::default();
        while let Some(bytes) = self.drop_first() {
            unwritten.frames = unwritten.frames.saturating_add(1);
            unwritten.bytes = unwritten.bytes.saturating_add(bytes);
        }
        unwritten
    }

    /// Drop unwritten the record the stream takes next, where one is published to take: how many
    /// bytes were left of it.
    fn drop_first(&self) -> Option<usize> {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.drop_first();
        }
        self.ring.drop_first()
    }

    /// The published frame named `slot` carries `carried` from here on ([`TxRing::carries`]).
    #[cfg(feature = "link-loss-count")]
    pub fn carries(&self, slot: TxSlot, carried: Carried) {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            lanes.carries(slot, carried);
            return;
        }
        if let Ok(index) = usize::try_from(slot.0) {
            self.ring.carries(index, carried);
        }
    }

    /// The published frames dropped unwritten since this was last asked, and what they carried.
    #[cfg(feature = "link-loss-count")]
    pub fn take_unwritten(&self) -> LostFrames {
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        if let RegionBytes::Lanes(lanes) = &self.bytes {
            return lanes.take_unwritten();
        }
        self.ring.take_unwritten()
    }
}

/// What a link's end let go of that its stream never took ([`TxRegion::discard`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unwritten {
    /// The frames, one the stream took in part among them.
    pub frames: usize,
    /// The bytes left of them.
    pub bytes: usize,
}

impl<F: CellFlag> RegionBytes<F> {
    /// How many bytes there are.
    fn len(&self) -> usize {
        match self {
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            Self::Heap(cells) => cells.len(),
            Self::Table(buf) => buf.raw().1,
            #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
            Self::Lanes(_) => 0,
        }
    }
}

/// The name of the record at place `index` of a ring.
fn slot_name(index: usize) -> TxSlot {
    TxSlot(u32::try_from(index).unwrap_or(u32::MAX))
}

/// The first byte of `cells`, which may be written through: `UnsafeCell<u8>` is a `u8`.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn cells_base(cells: &[UnsafeCell<u8>]) -> *mut u8 {
    cells.as_ptr().cast::<u8>().cast_mut()
}

/// The first byte of `cells`, as the ring over them holds it.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn cells_ptr(cells: &[UnsafeCell<u8>]) -> NonNull<u8> {
    NonNull::new(cells_base(cells)).unwrap_or(NonNull::dangling())
}

/// `len` zero bytes of the heap as cells, or `None` when the heap has no room for them.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(super) fn heap_cells(len: usize) -> Option<Vec<UnsafeCell<u8>>> {
    crate::byte_cells::zeroed_bytes(len).map(cells_of)
}

/// `bytes` as cells, in the same allocation: a region's bytes are taken zeroed whole of the heap
/// and never written a cell at a time, which would cost each open the slots' whole length.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn cells_of(bytes: Vec<u8>) -> Vec<UnsafeCell<u8>> {
    let mut bytes = core::mem::ManuallyDrop::new(bytes);
    let (at, len, capacity) = (bytes.as_mut_ptr(), bytes.len(), bytes.capacity());
    // SAFETY: `UnsafeCell<u8>` has the layout of `u8`, so the vector's allocation, length and
    // capacity are those of a vector of cells; the bytes' vector is not dropped.
    unsafe { Vec::from_raw_parts(at.cast::<UnsafeCell<u8>>(), len, capacity) }
}

/// The slots and their length [`TxRegion::for_link`] holds.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn link_shape(slots: usize, slot_len: usize, rx_len: usize) -> (usize, usize) {
    let slot_len = if slot_len == 0 { rx_len } else { slot_len };
    (slots.max(SESSION_TX_SLOTS), slot_len)
}

/// What a stack asks of the outbound slots of a link of its own: how many, and how long each, a
/// slot as long as the link's receive buffer where no length is stated. By default at least the
/// slots a session needs of its link whatever the count says ([`Self::for_link`]); where the stack
/// states it, the count and no more ([`Self::exactly`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TxAsk {
    slots: usize,
    slot_len: usize,
    exact: bool,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl TxAsk {
    /// `slots` slots of `slot_len` bytes, at least the slots a session needs of its link
    /// (`SESSION_TX_SLOTS`): what [`TxRegion::for_link`] holds.
    pub const fn for_link(slots: usize, slot_len: usize) -> Self {
        Self {
            slots,
            slot_len,
            exact: false,
        }
    }

    /// `slots` slots of `slot_len` bytes and no more, at least one, though they be fewer than a
    /// session needs of its link: a frame the session asks a slot for while it holds every one is
    /// refused as one the link lends no slot for (`LinkDropCause::NoTxSlot`). What a stack whose
    /// socket copies each datagram out as it is sent states, so a link does not hold slots that
    /// stand idle between sends.
    pub const fn exactly(slots: usize, slot_len: usize) -> Self {
        Self {
            slots: if slots == 0 { 1 } else { slots },
            slot_len,
            exact: true,
        }
    }

    /// The slots, and the length of each, of a link whose receive buffer is `rx_len` bytes.
    pub fn shape(self, rx_len: usize) -> (usize, usize) {
        if self.exact {
            let slot_len = if self.slot_len == 0 {
                rx_len
            } else {
                self.slot_len
            };
            (self.slots, slot_len)
        } else {
            link_shape(self.slots, self.slot_len, rx_len)
        }
    }
}

/// Where a region's receive bytes lie and who gives them back.
enum RxBytes<F: CellFlag> {
    /// No bytes: the link's socket lends each datagram where it queued it
    /// (`DatagramSocket::LENT_CAPACITY`), so the link reads none into memory of its own.
    Absent,
    /// Bytes the link allocated when it opened, freed once, with the region.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    Heap(Vec<u8>),
    /// A buffer of an image's table, given back to its table when the region goes.
    Table(ByteBuf<F>),
    /// A buffer of the session's counted table, held for the link's life and given back with it.
    Counted(CountedBuf<F>),
    /// Buffers of the heap the link keeps for its life once its session is established, as many
    /// as the session pools (`BoxedLinkDriver::shape_rx_pool`), each a frame of the negotiated
    /// batch, as upstream's receive task pools them. No payload shares a buffer of a link whose
    /// buffers are its pipeline's (`docs/design/link-buffer-supply.md` section 3), so the link reads
    /// into the first, and the rest stand ready.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    Kept(Vec<Vec<u8>>),
    /// A buffer of the pool the session's links share, held only while it holds something of the
    /// link's own: a stream's partial length or batch, or a batch it was asked to keep, as
    /// zenoh-pico keeps a stream peer's partial batch in a buffer of the peer's
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `static z_result_t _z_unicast_handle_remaining_data(_z_transport_unicast_t *ztu, _z_transport_peer_unicast_t *peer,`)
    /// and reads every peer into the transport's one buffer otherwise. Only a build that accepts
    /// links has one: a session that only dials holds its few links' buffers for their life
    /// (`LinkTables::claim`), so none of a pool's bookkeeping is in its receive.
    #[cfg(feature = "session-unicast-accept")]
    Pool {
        /// The pool.
        pool: CountedByteCells<F>,
        /// The buffer held now.
        held: Option<CountedBuf<F>>,
        /// Whether the last ask for the bytes found the pool dry.
        starved: bool,
    },
}

/// A link's receive memory: the one buffer it reads a batch or a datagram into, in one form for
/// every holder of the bytes (`RxBytes`): the heap (`Self::own`), a buffer of a table
/// ([`Self::table`], [`Self::counted`]) or, in a build that accepts links, a place in a pool the
/// session's links share (`Self::pooled`). The facts about what the bytes are stay the link's; only the bytes are
/// the region's.
pub struct RxRegion<F: CellFlag = Cell<bool>> {
    bytes: RxBytes<F>,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> RxRegion<F> {
    /// `bytes`, the link's own, as its receive buffer.
    pub fn own(bytes: Vec<u8>) -> Self {
        Self {
            bytes: RxBytes::Heap(bytes),
        }
    }

    /// `len` zero bytes of the heap, or `None` when the heap has no room for them.
    pub fn try_heap(len: usize) -> Option<Self> {
        crate::byte_cells::zeroed_bytes(len).map(Self::own)
    }
}

impl<F: CellFlag> RxRegion<F> {
    /// No receive memory, for a link whose socket lends each datagram where it queued it.
    pub const fn absent() -> Self {
        Self {
            bytes: RxBytes::Absent,
        }
    }

    /// `buf`, a buffer of an image's table, for the link's life.
    pub fn table(buf: ByteBuf<F>) -> Self {
        Self {
            bytes: RxBytes::Table(buf),
        }
    }

    /// `buf`, a buffer of the session's counted table, for the link's life.
    pub fn counted(buf: CountedBuf<F>) -> Self {
        Self {
            bytes: RxBytes::Counted(buf),
        }
    }

    /// A link's place in `pool`, holding no buffer yet.
    #[cfg(feature = "session-unicast-accept")]
    pub const fn pooled(pool: CountedByteCells<F>) -> Self {
        Self {
            bytes: RxBytes::Pool {
                pool,
                held: None,
                starved: false,
            },
        }
    }

    /// Whether the region holds its bytes now: a place in a pool only while it holds a buffer of
    /// it, every other form always.
    pub fn holds(&self) -> bool {
        #[cfg(feature = "session-unicast-accept")]
        if let RxBytes::Pool { held, .. } = &self.bytes {
            return held.is_some();
        }
        !matches!(self.bytes, RxBytes::Absent)
    }

    /// The buffer's bytes and the count of their holders where a payload can share them,
    /// claimed from the pool first when the region holds none.
    fn watched(&mut self) -> Option<(&mut [u8], Option<&F::Count>)> {
        match &mut self.bytes {
            RxBytes::Absent => None,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            RxBytes::Heap(bytes) => Some((bytes.as_mut_slice(), None)),
            RxBytes::Table(buf) => Some((buf.as_mut_slice(), None)),
            RxBytes::Counted(buf) => Some((buf.as_mut_slice(), None)),
            #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
            RxBytes::Kept(kept) => kept.first_mut().map(|bytes| (bytes.as_mut_slice(), None)),
            #[cfg(feature = "session-unicast-accept")]
            RxBytes::Pool {
                pool,
                held,
                starved,
            } => {
                if held.is_none() {
                    *held = pool.claim();
                }
                *starved = held.is_none();
                held.as_mut().map(|held| {
                    let (bytes, count) = held.split();
                    (bytes, Some(count))
                })
            }
        }
    }
}

#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
impl<F: CellFlag> RxRegion<F> {
    /// `buffers` zeroed buffers of `len` bytes each, at least one, the link's for its life, or
    /// `None` when the heap has no room for them.
    pub fn kept(buffers: usize, len: usize) -> Option<Self> {
        let buffers = buffers.max(1);
        let mut kept = Vec::new();
        kept.try_reserve_exact(buffers).ok()?;
        for _ in 0..buffers {
            kept.push(crate::byte_cells::zeroed_bytes(len)?);
        }
        Some(Self {
            bytes: RxBytes::Kept(kept),
        })
    }

    /// Whether the buffers are the link's own of its pipeline's ([`Self::kept`]): what a link
    /// takes the receive pool its session keeps in place of.
    pub fn is_kept(&self) -> bool {
        matches!(self.bytes, RxBytes::Kept(_))
    }

    /// How many buffers the region keeps: one for every form but [`Self::kept`]'s.
    pub fn buffers(&self) -> usize {
        match &self.bytes {
            RxBytes::Kept(kept) => kept.len(),
            _ => 1,
        }
    }
}

/// Where a link receives into, read by the link's receive: its own buffer, which it holds for its
/// life, or, in a build that accepts links, a buffer of its session's pool (`RxRegion::pooled`),
/// which it holds only while the buffer holds something of the link's own.
impl<F: CellFlag> RxRegion<F> {
    /// The length of the buffer the link receives into: the largest batch it takes whole.
    pub fn capacity(&mut self) -> usize {
        match &mut self.bytes {
            RxBytes::Absent => 0,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            RxBytes::Heap(bytes) => bytes.len(),
            RxBytes::Table(buf) => buf.raw().1,
            RxBytes::Counted(buf) => buf.as_slice().len(),
            #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
            RxBytes::Kept(kept) => kept.first().map_or(0, Vec::len),
            #[cfg(feature = "session-unicast-accept")]
            RxBytes::Pool { pool, .. } => pool.size(),
        }
    }

    /// The bytes of the buffer the link holds from `from` on, for a link whose session reads a
    /// batch before them yet: those are borrowed by no part of this. `None` where it holds no buffer,
    /// none being claimed, or `from` lies past its end.
    pub fn behind(&mut self, from: usize) -> Option<&mut [u8]> {
        let (base, len) = match &mut self.bytes {
            RxBytes::Absent => return None,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            RxBytes::Heap(bytes) => (bytes.as_mut_ptr(), bytes.len()),
            RxBytes::Table(buf) => buf.raw(),
            RxBytes::Counted(buf) => buf.raw(),
            #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
            RxBytes::Kept(kept) => {
                let bytes = kept.first_mut()?;
                (bytes.as_mut_ptr(), bytes.len())
            }
            #[cfg(feature = "session-unicast-accept")]
            RxBytes::Pool { held, .. } => held.as_ref()?.raw(),
        };
        let left = len.checked_sub(from)?;
        // SAFETY: the `left` bytes from `from` lie in the buffer, which the region holds for as long
        // as it is borrowed, and `&mut self` is the one way to them: what a batch lent or a payload
        // kept reads lies before `from` (the caller's, as its receive writes past what it read).
        Some(unsafe { core::slice::from_raw_parts_mut(base.add(from), left) })
    }

    /// The bytes of the buffer the link holds from `from` on, read beside a batch lent of them.
    /// `None` as [`Self::behind`].
    pub fn held_from(&self, from: usize) -> Option<&[u8]> {
        match &self.bytes {
            RxBytes::Absent => None,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            RxBytes::Heap(bytes) => bytes.get(from..),
            RxBytes::Table(buf) => buf.as_slice().get(from..),
            RxBytes::Counted(buf) => buf.as_slice().get(from..),
            #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
            RxBytes::Kept(kept) => kept.first()?.get(from..),
            #[cfg(feature = "session-unicast-accept")]
            RxBytes::Pool { held, .. } => held.as_ref()?.as_slice().get(from..),
        }
    }

    /// The buffer's bytes, claimed from the pool first when the link holds none; `None` when it
    /// holds none and the pool has none free, and the link then reads nothing.
    pub fn bytes(&mut self) -> Option<&mut [u8]> {
        self.watched().map(|(bytes, _)| bytes)
    }

    /// The link holds nothing of its own in the buffer any more (no part of a batch, nothing it
    /// was asked to keep): a pooled buffer goes back to its pool, for any link to read into. What
    /// the last receive lent may be read until any link of the pool is next asked to receive or be
    /// serviced, which the session's step holds back while a sample lies in it.
    #[cfg(feature = "session-unicast-accept")]
    pub fn idle(&mut self) {
        if let RxBytes::Pool { held, .. } = &mut self.bytes {
            *held = None;
        }
    }

    /// Whether the last ask for the bytes found the pool dry and it is dry still: the link has
    /// input it cannot read until another link's buffer goes back.
    #[cfg(feature = "session-unicast-accept")]
    pub fn starved(&self) -> bool {
        match &self.bytes {
            RxBytes::Pool { pool, starved, .. } => *starved && pool.is_dry(),
            _ => false,
        }
    }

    /// [`Self::bytes`], with the count of the buffer's holders beside them, read where the link
    /// writes the bytes: above 1, a payload keeps bytes of the buffer, and the link leaves it
    /// before it writes below where it has read to ([`Self::leave`]). `None` beside the bytes of
    /// a buffer no payload can share, the link's own.
    pub fn bytes_watched(&mut self) -> Option<(&mut [u8], Option<&F::Count>)> {
        self.watched()
    }

    /// Leave a shared buffer for another of the pool, the bytes `from..to` carried to its front,
    /// the shared one left to its other holders, and answer the other as [`Self::bytes_watched`]
    /// does: `None`, nothing changed, when the pool has no other buffer free or the buffer is no
    /// pool's, and the link then reads nothing until one is.
    #[cfg(feature = "session-unicast-accept")]
    pub fn leave(&mut self, from: usize, to: usize) -> Option<(&mut [u8], Option<&F::Count>)> {
        let RxBytes::Pool {
            pool,
            held,
            starved,
        } = &mut self.bytes
        else {
            return None;
        };
        let Some(mut next) = pool.claim() else {
            *starved = true;
            return None;
        };
        if let Some(part) = held.as_ref().and_then(|held| held.as_slice().get(from..to)) {
            if let Some(front) = next.as_mut_slice().get_mut(..part.len()) {
                front.copy_from_slice(part);
            }
        }
        // The shared buffer is let go of here, to its other holders.
        let (bytes, count) = held.insert(next).split();
        Some((bytes, Some(count)))
    }

    /// Whether the buffer is a pool's, given back when idle: what a link reads to leave out the
    /// bookkeeping of giving it back for a buffer of its own.
    #[cfg(feature = "session-unicast-accept")]
    pub fn is_pooled(&self) -> bool {
        matches!(self.bytes, RxBytes::Pool { .. })
    }

    /// Whether the link reads into a pool's buffers and holds none now ([`Self::idle`]).
    #[cfg(feature = "session-unicast-accept")]
    pub fn is_idle(&self) -> bool {
        matches!(self.bytes, RxBytes::Pool { held: None, .. })
    }
}

/// A build that only dials has no pool: every region's buffer is its own for its life, so none of
/// a pool's bookkeeping is compiled into its receive.
#[cfg(not(feature = "session-unicast-accept"))]
impl<F: CellFlag> RxRegion<F> {
    /// Nothing to give back: the buffer is the region's for its life.
    pub fn idle(&mut self) {}

    /// Never: a buffer of the region's own is always there.
    pub fn starved(&self) -> bool {
        false
    }

    /// Nothing changed: no buffer of the region's own is a pool's.
    pub fn leave(&mut self, _from: usize, _to: usize) -> Option<(&mut [u8], Option<&F::Count>)> {
        None
    }

    /// Never: there is no pool.
    pub fn is_pooled(&self) -> bool {
        false
    }
}

/// The buffers a session's links take from the memory the session reserved when it opened: a pool
/// of receive buffers the links share, and an outbound buffer for every link the session may hold
/// at once, the link's transmit ring of frames of up to `slot_len` bytes ([`TxRegion`]). A link
/// claims its outbound buffer when it opens and gives it back when it is dropped, so a link the
/// tables have none left for is not opened, and the stack answers that it is exhausted; it takes a
/// receive buffer of the pool only while that buffer holds something of its own
/// (`RxRegion::pooled`). The session's links take what its arena holds and no link allocates a
/// buffer.
///
/// A handle, as the tables are: copies name the same buffers. The tables' memory is the session's
/// arena, which is given back once every link of the session is gone.
///
/// `F` is the form of the flags of the links' tables, the one the session counts its links'
/// handles by: a link's buffers then move with the link to whichever thread holds it.
#[derive(Debug)]
pub struct LinkTables<F: CellFlag = Cell<bool>> {
    rx: CountedByteCells<F>,
    tx: LentByteCells<F>,
    slot_len: usize,
}

// Not derived: a derive would ask `F: Copy`, and an atomic flag is not; the tables hold handles
// on the flags, which are.
impl<F: CellFlag> Clone for LinkTables<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: CellFlag> Copy for LinkTables<F> {}

impl<F: CellFlag> LinkTables<F> {
    /// The links' pool of receive buffers in `rx` and their outbound buffers in `tx`, each one
    /// link's ring of frames of up to `slot_len` bytes.
    pub const fn new(rx: CountedByteCells<F>, tx: LentByteCells<F>, slot_len: usize) -> Self {
        Self { rx, tx, slot_len }
    }

    /// The receive and the outbound storage of one link, or `None` when the tables have none
    /// left for another link: in a build that accepts links, whose sessions hold many, a place in
    /// the receive pool they share ([`RxRegion::pooled`]).
    #[cfg(feature = "session-unicast-accept")]
    pub fn claim(&self) -> Option<(RxRegion<F>, TxRegion<F>)> {
        let tx = TxRegion::slotted(self.tx.claim()?, self.slot_len);
        Some((RxRegion::pooled(self.rx), tx))
    }

    /// The receive buffer and the outbound storage of one link, or `None` when either table has
    /// none left; a receive buffer claimed for a link the other table could not serve is back in
    /// its table when this returns. In a build that only dials, whose session holds its dial and
    /// the faces it attaches, the receive buffer is the link's own for its life, with none of a
    /// pool's bookkeeping.
    #[cfg(not(feature = "session-unicast-accept"))]
    pub fn claim(&self) -> Option<(RxRegion<F>, TxRegion<F>)> {
        let rx = self.rx.claim()?;
        let tx = self.tx.claim()?;
        Some((RxRegion::counted(rx), TxRegion::slotted(tx, self.slot_len)))
    }

    /// The outbound storage of one link whose socket lends what it reads, which takes no receive
    /// buffer: [`Self::claim`]'s other half, or `None` when the tables have none left.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub fn claim_sending(&self) -> Option<TxRegion<F>> {
        Some(TxRegion::slotted(self.tx.claim()?, self.slot_len))
    }

    /// How many links the tables hold storage for.
    pub const fn links(&self) -> usize {
        self.tx.capacity()
    }

    /// The length of every receive buffer: the largest batch a link of these tables takes.
    pub const fn rx_len(&self) -> usize {
        self.rx.size()
    }

    /// The links' outbound buffers: what a user other than a link claims one of for a while.
    pub const fn tx(&self) -> LentByteCells<F> {
        self.tx
    }

    /// The pool of receive buffers: what a payload a link lent is found in, to share its buffer.
    pub const fn rx(&self) -> CountedByteCells<F> {
        self.rx
    }

    /// Have the receive pool commit the memory of a buffer as one is first claimed, where `late` says it
    /// is not committed yet. Said before a link is lent the tables.
    ///
    /// # Safety
    /// `late` was made for the column the pool's cells are, of the block they lie in, and stands as long
    /// as any copy of the tables.
    #[cfg(wz_rows_late)]
    pub unsafe fn leave_rx(&mut self, late: wz_heap::late_commit::SharedRef) {
        // SAFETY: the caller's.
        unsafe { self.rx.leave(late) };
    }

    /// How many links hold buffers of these tables now.
    pub fn in_use(&self) -> usize {
        self.tx.in_use()
    }

    /// How many receive buffers of the pool links hold now.
    pub fn rx_in_use(&self) -> usize {
        self.rx.in_use()
    }
}

/// The rows of a session's links: how many links it holds and how long their buffers are, which
/// its plan counts and lays out, and its links' records are made of ([`Self::laid`]).
#[derive(Clone, Copy, Debug)]
pub struct LinkRows {
    /// The links the session may hold, each with an outbound buffer of its own.
    pub links: usize,
    /// The receive buffers those links share.
    pub rx_buffers: usize,
    /// The length of a receive buffer.
    pub rx_len: usize,
    /// The length of an outbound buffer, and of the longest frame it is written of.
    pub slot_len: usize,
    /// The length of each link's transmit ring: as many outbound buffers as the ring holds
    /// batches (`caps::LINK_TX_BATCHES`), one after another.
    pub ring_len: usize,
    /// How many cells the links' drivers are placed in.
    pub cells: usize,
    /// The bytes of each, `0` where the plan holds no table of them.
    pub cell_bytes: usize,
    /// Where the plan laid the receive pool out.
    pub rx_at: At,
    /// Where the rings' record lies, and where the plan laid their links and the rings out.
    pub tx_at: CellsAt,
    /// Where the cells' record lies, and where the plan laid their links and the cells out, read
    /// only where it holds them.
    pub cells_at: CellsAt,
}

impl LinkRows {
    /// The links' records, made in `laid` where the session's plan laid each out: the receive
    /// pool, a ring for each link, and the cells of their drivers.
    pub fn laid<F: CellFlag>(&self, laid: &Laid) -> LinkRecords<F> {
        self.beside(
            laid,
            laid.counted_cells_of::<F>(self.rx_at, self.rx_len, self.rx_buffers),
        )
    }

    /// [`Self::laid`] with the receive buffers past the first from `rest` on, where the plan laid the
    /// rings out between them and the first.
    #[cfg(any(unix, windows))]
    pub fn laid_apart<F: CellFlag>(&self, laid: &Laid, rest: At) -> LinkRecords<F> {
        self.beside(
            laid,
            laid.counted_cells_apart::<F>(self.rx_at, rest, self.rx_len, self.rx_buffers),
        )
    }

    /// The records of the receive pool `rx` with the rings and the cells the plan laid beside it.
    fn beside<F: CellFlag>(&self, laid: &Laid, rx: CountedByteCells<F>) -> LinkRecords<F> {
        let tx = laid.byte_cells_of::<F>(self.tx_at, self.ring_len, self.links);
        LinkRecords {
            tables: LinkTables::new(rx, tx, self.slot_len),
            cells: (self.cell_bytes != 0)
                .then(|| laid.byte_cells_of::<F>(self.cells_at, self.cell_bytes, self.cells)),
        }
    }
}

/// What a session lends its links, which take every part of themselves from it: their buffers
/// and the cells their drivers are placed in.
pub struct LinkRecords<F: CellFlag = Cell<bool>> {
    /// The tables of the links' buffers.
    pub tables: LinkTables<F>,
    /// The cells of the links' drivers, `None` for a plan with no such table: the table's hold the
    /// flag the session counts a link's handles by, so a handle let go of on any thread that may
    /// hold it gives its cell back.
    pub cells: Option<LentByteCells<F>>,
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::bounded::{Arena, ARENA_ALIGN};

    /// One block of an arena's memory in a test, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block([u8; ARENA_ALIGN]);

    /// An arena over `bytes` bytes the test process leaks, so it outlives every table and every
    /// buffer lent from it.
    fn arena_of(bytes: usize) -> Arena {
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least
        // `bytes` bytes, and is leaked, so nothing else uses it and it outlives every table.
        unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) }
    }

    /// [`arena_of`] said zero, as a laid arena's memory is (`Laid::over`): its region is.
    fn zeroed_arena_of(bytes: usize) -> Arena {
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
        // SAFETY: as `arena_of`'s, its region made of zero blocks.
        unsafe { Arena::over_zeroed(NonNull::from(region).cast::<u8>(), bytes) }
    }

    /// A table of `count` buffers of `size` bytes, lent from an arena of its own.
    fn table(size: usize, count: usize) -> LentByteCells {
        let bytes = Arena::byte_cells_bytes(size, count).expect("a test's table fits");
        arena_of(bytes)
            .lend_byte_cells(size, count)
            .expect("the table")
    }

    /// The bytes of a published record, written whole.
    #[cfg(not(wz_ring_of_batches))]
    fn written(region: &TxRegion) -> Option<std::vec::Vec<u8>> {
        let mut seen = None;
        region
            .write_first(|rest| {
                seen = Some(rest.to_vec());
                rest.len()
            })
            .expect("a record in the ring");
        seen
    }

    /// A lent frame's bytes are read where they lie, as often as asked, and none past its
    /// reservation or once it is let go. Turned red by a `TxRegion::read` that reads past the
    /// reservation, answers none inside it, or lets the reservation go.
    #[test]
    fn a_lent_frames_bytes_are_read_inside_its_reservation_alone() {
        let buffers = table(16, 1);
        let region = TxRegion::slotted(buffers.claim().expect("a buffer"), 8);
        let lent = region.lend(4, 0).expect("a frame");
        // SAFETY: the frame's 4 bytes were lent to this test alone.
        unsafe { core::ptr::copy_nonoverlapping(b"head".as_ptr(), lent.base, 4) };
        let read = |start, len| region.read(lent.grant.slot, start, len, <[u8]>::to_vec);
        assert_eq!(read(0, 4).as_deref(), Some(&b"head"[..]));
        assert_eq!(read(3, 1).as_deref(), Some(&b"d"[..]), "lent still");
        assert_eq!(read(3, 2), None, "past it");
        region.abort(lent.grant.slot);
        assert_eq!(read(0, 1), None, "let go");
    }

    /// A buffer of a table is one ring of frames of the stated length, lent only where a frame
    /// holds a byte past the headroom, and goes back to its table with the region. Turned red by a
    /// frame lent past the longest, or a buffer kept after the region.
    #[test]
    fn a_tables_buffer_is_a_ring_that_goes_back_with_the_region() {
        let lent = table(20, 1);
        let region = TxRegion::slotted(lent.claim().expect("a buffer"), 8);
        assert_eq!((region.slots(), region.slot_len()), (2, 8));
        assert!(region.lends() && region.has_room());
        assert!(region.lend(4, 8).is_none(), "the headroom fills the frame");
        let held = region.lend(usize::MAX, 2).expect("a frame");
        assert_eq!(
            (held.grant.headroom, held.len),
            (2, 8),
            "held to the longest"
        );
        region.abort(held.grant.slot);
        assert_eq!(lent.in_use(), 1);
        drop(region);
        assert_eq!(lent.in_use(), 0, "the buffer is back with its table");

        let whole = TxRegion::whole(lent.claim().expect("a buffer"));
        assert_eq!((whole.slots(), whole.slot_len()), (1, 20));
        let none = TxRegion::slotted(table(8, 1).claim().expect("a buffer"), 0);
        assert!(
            !none.lends() && none.lend(1, 0).is_none(),
            "a frame of no bytes lends nothing"
        );
        let past = TxRegion::slotted(table(8, 1).claim().expect("a buffer"), 9);
        assert!(!past.lends(), "a frame past the buffer lends nothing");
    }

    /// A frame is lent with its memory and the room it asked for, the session's lends at once are
    /// each its own bytes, and a frame published is written from where it was sealed, in the order
    /// the frames were lent; one published behind the open batch is not owed until the batch is.
    /// Turned red by a lend that answers another frame's memory, frames written in the order they
    /// were published, or a region that owes a frame it cannot write yet (`TxRegion::owes`).
    #[cfg(not(wz_ring_of_batches))]
    #[test]
    fn frames_are_lent_their_own_memory_and_written_in_the_order_lent() {
        let buffers = table(32, 1);
        let region = TxRegion::slotted(buffers.claim().expect("a buffer"), 16);
        let open = region.lend(6, 2).expect("the open batch");
        let meanwhile = region.lend(3, 2).expect("a frame meanwhile");
        assert_eq!((open.len, meanwhile.len), (8, 5));
        assert_ne!(open.base, meanwhile.base);
        // SAFETY: each frame's memory was lent to this test alone, `len` bytes from `base`.
        unsafe {
            core::ptr::copy_nonoverlapping(b"kk".as_ptr(), meanwhile.base.add(2), 2);
            core::ptr::copy_nonoverlapping(b"open".as_ptr(), open.base.add(2), 4);
        }
        assert_eq!(
            region
                .read(meanwhile.grant.slot, 2, 1, <[u8]>::to_vec)
                .as_deref(),
            Some(&b"k"[..])
        );
        let led = Cell::new(None);
        let head = |bytes: &mut [u8], at: usize, end: usize, leads: bool| {
            led.set(Some(leads));
            bytes[at - 1] = b'>';
            Some((at - 1, end))
        };
        let published = |through: Option<Through>| through.map(|through| through.published);
        assert_eq!(
            published(region.publish(meanwhile.grant.slot, 2, 2, 0, head, |_| 0)),
            Some(3)
        );
        assert_eq!(led.get(), Some(false), "sealed behind the open batch");
        assert!(
            !region.owes(),
            "a frame behind the open batch is not owed until it leads"
        );
        assert_eq!(written(&region), None, "behind the open batch");
        assert_eq!(
            region.publish(open.grant.slot, 2, 4, 7, head, |_| 0),
            Some(Through {
                published: 5,
                taken: Some(0),
                owes: true
            }),
            "it leads, and the write that took none leaves it first"
        );
        assert_eq!(led.get(), Some(true));
        assert!(region.owes());
        assert_eq!(region.first_mark(), Some(7));
        assert_eq!(written(&region).as_deref(), Some(&b">open"[..]));
        assert_eq!(written(&region).as_deref(), Some(&b">kk"[..]));
        assert!(!region.owes());
    }

    /// What a link's end drops is told: each frame published, with what is left of one its stream
    /// took in part, and none once they are gone. Turned red by a count that leaves out the frame
    /// taken in part, or counts the bytes that left of it (`TxRegion::discard`).
    #[cfg(not(wz_ring_of_batches))]
    #[test]
    fn a_discard_tells_the_frames_and_the_bytes_that_never_left() {
        let buffers = table(32, 1);
        let region = TxRegion::slotted(buffers.claim().expect("a buffer"), 16);
        assert_eq!(region.discard(), Unwritten::default(), "CONTROL");
        let whole = |_: &mut [u8], at: usize, end: usize, _: bool| Some((at, end));
        for len in [6, 4] {
            let lent = region.lend(len, 0).expect("a frame");
            // SAFETY: the frame's memory was lent to this test alone, `len` bytes from `base`.
            unsafe { lent.base.write_bytes(b'x', len) };
            assert!(region
                .publish(lent.grant.slot, 0, len, 0, whole, |_| 0)
                .is_some());
        }
        assert_eq!(region.write_first(|_| 2), Ok(2), "the first taken in part");
        let left = Unwritten {
            frames: 2,
            bytes: 8,
        };
        assert_eq!(region.discard(), left);
        assert_eq!(region.discard(), Unwritten::default());
    }

    /// A record whose rest a write posted from where it lies holds stays the ring's first: nothing
    /// of it is taken while the write stands, the next call is handed the same rest though a frame
    /// was published behind it, and that frame is written once the record is taken whole. Turned
    /// red by a posted write counted as bytes taken (`TxRegion::write_first_posted`).
    #[cfg(not(wz_ring_of_batches))]
    #[test]
    fn a_record_whose_write_stands_stays_first_where_it_lies() {
        let buffers = table(32, 1);
        let region = TxRegion::slotted(buffers.claim().expect("a buffer"), 16);
        let first = region.lend(4, 0).expect("a frame");
        let next = region.lend(2, 0).expect("a frame behind it");
        // SAFETY: each frame's memory was lent to this test alone, `len` bytes from `base`.
        unsafe {
            core::ptr::copy_nonoverlapping(b"rest".as_ptr(), first.base, 4);
            core::ptr::copy_nonoverlapping(b"nx".as_ptr(), next.base, 2);
        }
        let whole = |_: &mut [u8], at: usize, end: usize, _: bool| Some((at, end));
        assert!(region
            .publish(first.grant.slot, 0, 4, 0, whole, |_| 0)
            .is_some());
        let mut posted = None;
        let taken = region.write_first_posted(|rest| {
            posted = Some((rest.as_ptr(), rest.to_vec()));
            None
        });
        assert_eq!(taken, Ok(0), "nothing is taken while the write stands");
        assert!(region
            .publish(next.grant.slot, 0, 2, 0, whole, |_| 0)
            .is_some());
        let mut again = None;
        region
            .write_first_posted(|rest| {
                again = Some((rest.as_ptr(), rest.to_vec()));
                None
            })
            .expect("a record in the ring");
        assert_eq!(again, posted, "the same rest, where it lies");
        assert_eq!(
            posted.map(|(_, bytes)| bytes).as_deref(),
            Some(&b"rest"[..])
        );
        assert_eq!(region.write_first_posted(|rest| Some(rest.len())), Ok(4));
        assert_eq!(written(&region).as_deref(), Some(&b"nx"[..]));
        assert!(!region.owes());
    }

    /// A frame whose seal refuses it, or which lies past its memory, is let go, and nothing is
    /// published of it. Turned red by a refused frame that keeps its bytes.
    #[test]
    fn a_frame_the_seal_refuses_is_let_go() {
        let buffers = table(16, 1);
        let region = TxRegion::slotted(buffers.claim().expect("a buffer"), 16);
        let lent = region.lend(16, 0).expect("the whole ring");
        assert_eq!(
            region.publish(lent.grant.slot, 0, 4, 0, |_, _, _, _| None, |_| 0),
            None
        );
        assert!(!region.owes() && region.has_room(), "its bytes are back");
        let lent = region.lend(16, 0).expect("the whole ring");
        assert_eq!(
            region.publish(
                lent.grant.slot,
                4,
                16,
                0,
                |_, at, end, _| Some((at, end)),
                |_| 0
            ),
            None
        );
        assert!(region.has_room(), "a frame past its memory is let go");
        region.abort(lent.grant.slot);
    }

    /// A frame sent at once leaves as it is handed back, ahead of a batch lent before it, and its
    /// bytes come back once that batch is written. Turned red by a datagram held behind the batch.
    #[cfg(not(wz_ring_of_batches))]
    #[test]
    fn a_frame_sent_at_once_leaves_ahead_of_the_open_batch() {
        let buffers = table(16, 1);
        let region = TxRegion::slotted(buffers.claim().expect("a buffer"), 8);
        let open = region.lend(8, 0).expect("the open batch");
        let datagram = region.lend(4, 0).expect("a datagram");
        // SAFETY: the frame's memory was lent to this test alone.
        unsafe { core::ptr::copy_nonoverlapping(b"dgm".as_ptr(), datagram.base, 3) };
        let mut sent = std::vec::Vec::new();
        let answer = region.send_now(datagram.grant.slot, 0, 3, |bytes| {
            sent.extend_from_slice(bytes)
        });
        assert_eq!((answer, sent.as_slice()), (Some(()), &b"dgm"[..]));
        assert_eq!(
            region.send_now(open.grant.slot, 4, 8, |_| ()),
            None,
            "past its memory"
        );
        assert!(region.has_room(), "both frames are back");
    }

    /// Publish the first `len` bytes of the frame lent as `slot` and write none of them, as a
    /// stream that takes nothing leaves a frame: whether it was published.
    #[cfg(not(wz_ring_of_batches))]
    fn left(region: &TxRegion, slot: TxSlot, len: usize) -> bool {
        region
            .publish(slot, 0, len, 0, |_, from, end, _| Some((from, end)), |_| 0)
            .is_some()
    }

    /// A parked frame is published and not written while the ring has room behind it for
    /// a frame of the longest, and the frame that fills the ring is answered with no such room;
    /// one write of what is published then takes them all, in order. Turned red by a park that
    /// writes, or by one that answers room where the ring has none.
    #[cfg(not(wz_ring_of_batches))]
    #[test]
    fn frames_left_for_later_wait_until_the_ring_is_full() {
        let buffers = table(48, 1);
        let region = TxRegion::slotted(buffers.claim().expect("a buffer"), 16);
        let mut left = std::vec::Vec::new();
        for &byte in b"abc" {
            let lent = region.lend(16, 0).expect("room for a frame");
            // SAFETY: the frame's 16 bytes were lent to this test alone.
            unsafe { core::ptr::write_bytes(lent.base, byte, 16) };
            left.push(region.park(lent.grant.slot, 0, 16, 0, |_, from, end, _| {
                Some((from, end))
            }));
            if left.len() == 1 {
                assert!(region.parked(), "left for later, with room behind it");
            }
        }
        assert_eq!(left, [Some(true), Some(true), Some(false)]);
        assert!(region.owes(), "every frame is published");
        let mut handed = std::vec::Vec::new();
        let taken = region.write_published(|parts| {
            handed = parts.iter().map(|part| part[0]).collect();
            parts.iter().map(|part| part.len()).sum()
        });
        assert_eq!(handed, [b'a', b'b', b'c'], "in the order they were lent");
        assert_eq!(taken, Ok(48));
        region.unpark();
        assert!(!region.parked() && !region.owes());
    }

    /// The frames published one after another are handed to one write, in the order they were
    /// lent, and a write that took part of them leaves the rest of the frame it ended inside
    /// first. Turned red by a write handed the first frame alone, or by bytes taken counted
    /// against the first frame only.
    #[cfg(not(wz_ring_of_batches))]
    #[test]
    fn frames_published_together_leave_in_one_write() {
        let buffers = table(32, 1);
        let region = TxRegion::slotted(buffers.claim().expect("a buffer"), 16);
        let first = region.lend(4, 0).expect("a first frame");
        let second = region.lend(4, 0).expect("a second frame");
        // SAFETY: the frames' memory was lent to this test alone, four bytes each.
        unsafe {
            core::ptr::copy_nonoverlapping(b"one".as_ptr(), first.base, 3);
            core::ptr::copy_nonoverlapping(b"two".as_ptr(), second.base, 3);
        }
        assert!(left(&region, first.grant.slot, 3));
        assert!(left(&region, second.grant.slot, 3));
        let mut handed: std::vec::Vec<std::vec::Vec<u8>> = std::vec::Vec::new();
        let taken = region.write_published(|parts| {
            handed = parts.iter().map(|part| part.to_vec()).collect();
            4
        });
        assert_eq!(handed, [b"one".to_vec(), b"two".to_vec()]);
        assert_eq!(taken, Ok(4));
        assert_eq!(
            written(&region).as_deref(),
            Some(&b"wo"[..]),
            "the rest leads"
        );
        assert!(!region.owes() && region.has_room());
    }

    /// The heap's ring is the region's own, zeroed whole, and a link's ring holds at least the
    /// frames a session holds of it at once. Turned red by a ring of fewer.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_regions_ring_is_its_own() {
        let region = TxRegion::<Cell<bool>>::heap(4, 65_536);
        assert_eq!((region.slots(), region.slot_len()), (4, 65_536));
        let lent = region.lend(65_536, 0).expect("a frame");
        // SAFETY: the frame's memory, 65 536 bytes of the region's own allocation, read only here.
        let bytes = unsafe { core::slice::from_raw_parts(lent.base, lent.len) };
        assert!(bytes.iter().all(|byte| *byte == 0));
        region.abort(lent.grant.slot);
        assert!(!TxRegion::<Cell<bool>>::heap(2, 0).lends());
        let link = TxRegion::<Cell<bool>>::for_link(0, 0, 32);
        assert_eq!((link.slots(), link.slot_len()), (SESSION_TX_SLOTS, 32));
    }

    /// A pool's buffer is held from the first ask for the bytes until the region is idle, and a
    /// region that finds the pool dry is starved until a buffer goes back. CONTROL: a table's
    /// buffer is the region's for its life, idle or not, and never starved.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_pooled_region_holds_a_buffer_only_until_it_is_idle() {
        let pool = counted_pool(1);
        let mut first = RxRegion::pooled(pool);
        let mut second = RxRegion::pooled(pool);
        assert!(first.is_pooled() && !first.holds());
        assert_eq!(first.capacity(), 16);
        assert_eq!(pool.in_use(), 0, "a place takes no buffer before a read");
        assert_eq!(first.bytes().map(|bytes| bytes.len()), Some(16));
        assert!(first.holds());
        assert!(second.bytes().is_none(), "the pool is dry");
        assert!(second.starved());
        first.idle();
        assert_eq!(pool.in_use(), 0, "the buffer is back once idle");
        assert!(!second.starved());
        assert!(
            second.bytes().is_some(),
            "the buffer given back is lent again"
        );
        drop(second);
        assert_eq!(pool.in_use(), 0, "a region that goes gives its buffer back");

        let lent = table(8, 1);
        let mut own = RxRegion::table(lent.claim().expect("a buffer"));
        own.idle();
        assert!(!own.is_pooled() && own.holds() && !own.starved());
        assert_eq!(own.bytes().map(|bytes| bytes.len()), Some(8));
        assert_eq!(
            lent.in_use(),
            1,
            "CONTROL: a table's buffer stays the region's"
        );
        drop(own);
        assert_eq!(lent.in_use(), 0, "and goes back with the region");
    }

    /// A pooled region leaves a buffer a payload shares for another, the bytes it names carried
    /// to the new buffer's front, and holds the shared one no more; with no other free it keeps
    /// the one it has. A region of no pool leaves nothing.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_pooled_region_leaves_a_shared_buffer_with_its_part() {
        let pool = counted_pool(2);
        let mut region = RxRegion::pooled(pool);
        let bytes = region.bytes().expect("a buffer");
        bytes[..4].copy_from_slice(b"abcd");
        let (_, count) = region.bytes_watched().expect("the buffer held");
        assert!(count.is_some(), "a pool's buffer counts its holders");
        let (bytes, count) = region.leave(1, 3).expect("another buffer");
        assert_eq!((bytes.len(), bytes.get(..2)), (16, Some(&b"bc"[..])));
        assert!(count.is_some(), "the other counts its holders too");
        assert_eq!(
            pool.in_use(),
            1,
            "the shared buffer went to its other holders"
        );
        assert_eq!(
            region.bytes().map(|bytes| bytes[..2].to_vec()),
            Some(b"bc".to_vec())
        );

        let dry = counted_pool(1);
        let mut only = RxRegion::pooled(dry);
        assert!(only.bytes().is_some());
        assert!(
            only.leave(0, 1).is_none(),
            "no other buffer: nothing changed"
        );
        assert!(only.holds() && only.starved());

        let mut own = RxRegion::table(table(8, 1).claim().expect("a buffer"));
        let (_, count) = own.bytes_watched().expect("its bytes");
        assert!(count.is_none(), "no payload shares a table's buffer");
        assert!(own.leave(0, 1).is_none());
    }

    /// A buffer of a table or of the counted table is the region's for its life, in every build,
    /// a pool's or not: it is not a pool's, stays the region's when idle, is never starved, counts
    /// no holder and leaves nothing; it goes back to its table with the region.
    #[test]
    fn a_regions_own_buffer_is_held_for_its_life() {
        let lent = table(8, 1);
        let mut own = RxRegion::table(lent.claim().expect("a buffer"));
        own.idle();
        assert!(!own.is_pooled() && own.holds() && !own.starved());
        assert_eq!(own.capacity(), 8);
        assert_eq!(own.bytes().map(|bytes| bytes.len()), Some(8));
        assert_eq!(lent.in_use(), 1, "a table's buffer stays the region's");
        let (_, count) = own.bytes_watched().expect("its bytes");
        assert!(count.is_none(), "no payload shares a table's buffer");
        assert!(own.leave(0, 1).is_none(), "nothing to leave");
        drop(own);
        assert_eq!(lent.in_use(), 0, "and goes back with the region");

        let counted = counted_table(1);
        let mut kept = RxRegion::counted(counted.claim().expect("a buffer"));
        kept.idle();
        assert!(!kept.is_pooled() && kept.holds() && !kept.starved());
        assert_eq!(kept.capacity(), 16);
        assert_eq!(counted.in_use(), 1, "a counted buffer stays the region's");
        assert!(kept.leave(0, 1).is_none());
        drop(kept);
        assert_eq!(counted.in_use(), 0);

        let mut none = RxRegion::<Cell<bool>>::absent();
        assert!(!none.holds() && none.bytes().is_none() && none.capacity() == 0);
    }

    /// The bytes behind a batch the session reads yet are given apart from it: to its buffer's
    /// end and no further, whatever memory the buffer is of, none claimed for them. Turned red by
    /// bytes counted from the buffer's front, or a pool's buffer claimed for the ask.
    #[test]
    fn a_region_gives_the_bytes_behind_a_batch_apart() {
        fn written_behind(region: &mut RxRegion<Cell<bool>>) {
            let end = region.capacity();
            region.bytes().expect("its buffer")[..2].copy_from_slice(b"ab");
            let behind = region.behind(2).expect("the bytes behind two");
            assert_eq!(behind.len(), end - 2);
            behind[0] = b'c';
            assert_eq!(region.held_from(1).map(|held| &held[..2]), Some(&b"bc"[..]));
            assert_eq!(region.behind(end).map(|none| none.len()), Some(0));
            assert!(region.behind(end + 1).is_none() && region.held_from(end + 1).is_none());
        }
        let (lent, counted) = (table(8, 1), counted_table(1));
        written_behind(&mut RxRegion::table(lent.claim().expect("a buffer")));
        written_behind(&mut RxRegion::counted(counted.claim().expect("a buffer")));
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        written_behind(&mut RxRegion::try_heap(12).expect("allocated"));
        #[cfg(feature = "session-unicast-accept")]
        {
            let pool = counted_pool(1);
            let mut region = RxRegion::pooled(pool);
            assert!(region.behind(0).is_none() && region.held_from(0).is_none());
            assert_eq!(pool.in_use(), 0, "no buffer is claimed for the ask");
            written_behind(&mut region);
        }
        let mut none = RxRegion::<Cell<bool>>::absent();
        assert!(none.behind(0).is_none() && none.held_from(0).is_none());
    }

    /// The heap's buffer is the region's own, of the length asked, and zeroed.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_regions_buffer_is_its_own() {
        let mut region = RxRegion::<Cell<bool>>::try_heap(12).expect("allocated");
        assert_eq!(region.capacity(), 12);
        assert!(!region.is_pooled() && region.holds());
        assert_eq!(
            region.bytes().map(|bytes| bytes.to_vec()),
            Some(std::vec![0u8; 12])
        );
    }

    /// The rows of a session's links make every record they count and nothing else, each where its
    /// offset names: the receive pool, a ring of its length for each link and the drivers' cells,
    /// no cell table for a plan of none, in an arena of the spans the offsets lay. Turned red by a
    /// table of another count or length (a ring of one outbound buffer where the rows count two),
    /// or a table of cells made where the plan holds none.
    #[test]
    fn a_sessions_rows_make_its_links_their_records_where_laid() {
        let rx = Arena::counted_cells_bytes(16, 1).expect("a test's pool fits");
        let rx_at = At::BODY;
        let tx_at = CellsAt {
            record: At::START,
            cells: rx_at.past(rx),
        };
        let cells_at = tx_at.past(16, 2);
        let rows = LinkRows {
            links: 2,
            rx_buffers: 1,
            rx_len: 16,
            slot_len: 8,
            ring_len: 16,
            cells: 3,
            cell_bytes: 32,
            rx_at,
            tx_at,
            cells_at,
        };
        let end = cells_at.past(32, 3);
        let arena = zeroed_arena_of(end.record.offset() + end.cells.offset());
        // SAFETY: the offsets lay the three tables apart, inside the arena's two sections.
        let laid = unsafe { Laid::over(&arena, end.record.offset()) };
        let records: LinkRecords = rows.laid(&laid);
        assert_eq!((records.tables.links(), records.tables.rx_len()), (2, 16));
        assert_eq!(records.tables.rx().capacity(), 1);
        let lent = records.cells.expect("a table of cells");
        assert_eq!((lent.capacity(), lent.size()), (3, 32));
        let (_rx, tx) = records.tables.claim().expect("a link's buffers");
        assert_eq!((tx.slots(), tx.slot_len()), (2, 8));

        let arena = zeroed_arena_of(cells_at.record.offset() + cells_at.cells.offset());
        // SAFETY: the offsets lay the two tables apart, inside the arena's two sections.
        let laid = unsafe { Laid::over(&arena, cells_at.record.offset()) };
        let none = LinkRows {
            cell_bytes: 0,
            ..rows
        };
        let records: LinkRecords = none.laid(&laid);
        assert!(records.cells.is_none());
    }

    /// A link's ring lent by the session's rows holds the batches its rows count, so a batch a
    /// window filled is left there while another fits behind it, as on a ring of the heap. Turned
    /// red by rows that lend a link one outbound buffer whatever ring they count, whose first
    /// batch finds no room behind it and is written at once.
    #[cfg(not(wz_ring_of_batches))]
    #[test]
    fn a_ring_the_rows_lend_holds_the_batches_they_count() {
        let rx = Arena::counted_cells_bytes(16, 1).expect("a test's pool fits");
        let tx_at = CellsAt {
            record: At::START,
            cells: At::BODY.past(rx),
        };
        let rows = LinkRows {
            links: 1,
            rx_buffers: 1,
            rx_len: 16,
            slot_len: 16,
            ring_len: 48,
            cells: 0,
            cell_bytes: 0,
            rx_at: At::BODY,
            tx_at,
            cells_at: CellsAt::START,
        };
        let end = tx_at.past(48, 1);
        let arena = zeroed_arena_of(end.record.offset() + end.cells.offset());
        // SAFETY: the offsets lay the two tables apart, inside the arena's two sections.
        let laid = unsafe { Laid::over(&arena, end.record.offset()) };
        let records: LinkRecords = rows.laid(&laid);
        let (_rx, region) = records.tables.claim().expect("a link's buffers");
        assert_eq!((region.slots(), region.slot_len()), (3, 16));
        let mut left = std::vec::Vec::new();
        for &byte in b"abc" {
            let lent = region.lend(16, 0).expect("room for a batch");
            // SAFETY: the batch's 16 bytes were lent to this test alone.
            unsafe { core::ptr::write_bytes(lent.base, byte, 16) };
            left.push(region.park(lent.grant.slot, 0, 16, 0, |_, from, end, _| {
                Some((from, end))
            }));
        }
        assert_eq!(left, [Some(true), Some(true), Some(false)]);
        let taken = region.write_published(|parts| parts.iter().map(|part| part.len()).sum());
        assert_eq!(taken, Ok(48), "the three batches in one write");
    }

    /// A counted table of `count` receive buffers of 16 bytes, lent from an arena of its own.
    fn counted_table(count: usize) -> CountedByteCells {
        let bytes = Arena::counted_cells_bytes(16, count).expect("a test's pool fits");
        arena_of(bytes)
            .lend_counted_cells_of::<Cell<bool>>(16, count)
            .expect("the pool")
    }

    /// [`counted_table`] as a pool the regions share.
    #[cfg(feature = "session-unicast-accept")]
    fn counted_pool(count: usize) -> CountedByteCells {
        counted_table(count)
    }
}
