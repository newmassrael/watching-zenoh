// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bytes a link reads into ([`RxRegion`]) and lends its session to encode outbound frames into
//! ([`TxRegion`]), each in one form whatever holds them, and the book of which of its outbound
//! slots are out ([`SlotBook`]).
//!
//! A region is slots of one length laid end to end, `(base, stride, count)`, and who gives the
//! bytes back: the heap profile's link, which allocated them when it opened and frees them once
//! with it; a table of the session's arena, which lent a buffer and takes it back when the region
//! goes; or a pool the session's links share a slot at a time. Every link of this crate holds one
//! type of region, so the code that lends a slot and takes it back is compiled once for every form
//! of the memory and not once for each, and the book and the slot's bytes are bodies that name no
//! type ([`SlotBook`], [`prefixed_bytes`], [`held_bytes`]).

use core::cell::Cell;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use core::cell::UnsafeCell;

// The heap profile's form exists only in the heap profile: under `session-slot` the crate does
// not link `alloc` at all, which `lib.rs` keeps so a use creeping back into the slot profile is
// a compile error and not a silent allocation.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use alloc::vec::Vec;

#[cfg(feature = "session-unicast-accept")]
use wz_session_core::byte_cells::CountedByteCells;
use wz_session_core::byte_cells::{ByteBuf, CellFlag, CountedBuf, LentByteCells};
use wz_session_core::link::{TxLent, TxSlot, TxSlotGrant, SESSION_TX_SLOTS};
use wz_session_core::qos::Priority;

/// Where a link whose slots its session counts or pools keeps its reserved slot
/// ([`TxRegion::reserved`]): behind the one slot it holds of the count or the pool.
const RESERVED_SLOT: usize = 1;

/// The most slots a link lends: what a session needs of it (`SESSION_TX_SLOTS`), and never fewer
/// than eight.
pub(crate) const LENT_SLOTS: usize = if SESSION_TX_SLOTS > u8::BITS as usize {
    SESSION_TX_SLOTS
} else {
    u8::BITS as usize
};

// The book has a bit for each slot it lends.
const _: () = assert!(LENT_SLOTS <= u16::BITS as usize);

/// Which slots of a region are out with the session, between a slot's grant and its send or abort,
/// a bit for each slot: one body for every region and every store, which reads no byte of the slots.
#[derive(Debug, Default)]
pub struct SlotBook {
    /// Which slots are out, bit by slot number.
    lent: Cell<u16>,
}

impl SlotBook {
    /// A book with nothing out.
    pub const fn new() -> Self {
        Self { lent: Cell::new(0) }
    }

    /// The first slot below `count` (held to `LENT_SLOTS`) that is not out, for a frame behind
    /// `headroom` bytes in slots of `stride` bytes: `None` when a slot could not hold a byte of
    /// frame past the headroom or every slot is out. Marks nothing: a slot of a pool is lent only
    /// once its memory is claimed ([`Self::lend`]).
    #[inline(never)]
    pub fn free(&self, count: usize, stride: usize, headroom: usize) -> Option<usize> {
        if stride <= headroom {
            return None;
        }
        let lent = self.lent.get();
        (0..count.min(LENT_SLOTS)).find(|&slot| lent & bit(slot) == 0)
    }

    /// Mark `slot` out, and the grant of it with `headroom` bytes in front of the frame.
    #[inline(never)]
    pub fn lend(&self, slot: usize, headroom: usize) -> TxSlotGrant {
        self.lent.set(self.lent.get() | bit(slot));
        TxSlotGrant {
            slot: TxSlot(u32::try_from(slot).unwrap_or(u32::MAX)),
            headroom,
        }
    }

    /// Mark `slot` back.
    pub fn give_back(&self, slot: TxSlot) {
        self.lent.set(self.lent.get() & !bit_of(slot));
    }

    /// Whether `slot` is out.
    pub fn is_out(&self, slot: TxSlot) -> bool {
        self.lent.get() & bit_of(slot) != 0
    }
}

/// The bit of slot `slot` in the book; none for a slot past the book's.
fn bit(slot: usize) -> u16 {
    u32::try_from(slot)
        .ok()
        .and_then(|slot| 1u16.checked_shl(slot))
        .unwrap_or(0)
}

/// The bit of `slot` in the book.
fn bit_of(slot: TxSlot) -> u16 {
    usize::try_from(slot.0).map_or(0, bit)
}

/// The name of slot `slot` of a region.
fn slot_name(slot: usize) -> TxSlot {
    TxSlot(u32::try_from(slot).unwrap_or(u32::MAX))
}

/// The bytes `start - prefix.len() .. start + len` of a slot of `capacity` bytes at `base`, with
/// `prefix` written in front of the frame at `start`: `None` when the frame is not inside the slot
/// or the headroom is shorter than `prefix`. One body for every store's slots.
///
/// # Safety
///
/// `base` is the first byte of a slot of `capacity` bytes that the caller holds alone for `'a`:
/// nothing else reads or writes it while the bytes are borrowed.
#[inline(never)]
pub unsafe fn prefixed_bytes<'a>(
    base: *mut u8,
    capacity: usize,
    start: usize,
    len: usize,
    prefix: &[u8],
) -> Option<&'a [u8]> {
    let from = start.checked_sub(prefix.len())?;
    let end = start.checked_add(len).filter(|&end| end <= capacity)?;
    // SAFETY: `from..end` is within the slot of `capacity` bytes at `base`, which the caller
    // holds alone; the prefix goes into the headroom in front of the frame.
    unsafe {
        core::ptr::copy_nonoverlapping(prefix.as_ptr(), base.add(from), prefix.len());
        Some(core::slice::from_raw_parts(
            base.add(from),
            end.saturating_sub(from),
        ))
    }
}

/// The bytes `from .. end` of a slot of `capacity` bytes at `base`, cut to the slot.
///
/// # Safety
///
/// As [`prefixed_bytes`]: the caller holds the slot alone for `'a`.
#[inline(never)]
pub unsafe fn held_bytes<'a>(base: *mut u8, capacity: usize, from: usize, end: usize) -> &'a [u8] {
    let end = end.min(capacity);
    let from = from.min(end);
    // SAFETY: `from .. end` is within the slot, and the caller holds it.
    unsafe { core::slice::from_raw_parts(base.add(from), end.saturating_sub(from)) }
}

/// A link's claim on the spare outbound slots its session's links share beyond each link's own
/// (`TX_POOL_SLOTS`): one slot at a time, taken for a grant and given back at its send or abort,
/// or once the rest of a frame the stream took in part is written or moved into the link's own
/// slot (`TxRegion::settle`). The one account of the session's slots for every form of the link's
/// memory: a slot of a pool lent from the arena holds the frame's bytes, and one of a count of no
/// bytes bounds a link that encodes into a slot of its own.
pub struct PoolClaim<F: CellFlag = Cell<bool>> {
    pool: LentByteCells<F>,
    /// The most links the session holds at once, to tell whether the pool has a slot for each.
    links: usize,
    /// The slot held, moved out for each look or change and back after it: nothing between the
    /// two reaches it again, so no look can find it held.
    held: Cell<Option<ByteBuf<F>>>,
}

impl<F: CellFlag> PoolClaim<F> {
    /// A link's claim on `pool`, which the session's at most `links` links share; none held.
    pub fn over(pool: LentByteCells<F>, links: usize) -> Self {
        Self {
            pool,
            links,
            held: Cell::new(None),
        }
    }

    /// Whether the link holds a slot of the pool now.
    pub fn holds(&self) -> bool {
        let held = self.held.take();
        let holds = held.is_some();
        self.held.set(held);
        holds
    }

    /// The first byte of the slot held, null where none is.
    #[cfg(feature = "session-unicast-accept")]
    fn held_base(&self) -> *mut u8 {
        let held = self.held.take();
        let base = held
            .as_ref()
            .map_or(core::ptr::null_mut(), |buf| buf.raw().0);
        self.held.set(held);
        base
    }

    /// Take a slot of the pool where the link holds none; whether it holds one now.
    fn claim(&self) -> bool {
        let held = self.held.take().or_else(|| self.pool.claim());
        let holds = held.is_some();
        self.held.set(held);
        holds
    }

    /// Give the slot held back to the pool.
    fn give_back(&self) {
        self.held.set(None);
    }

    /// Whether a grant would find a slot now.
    fn claimable(&self) -> bool {
        self.holds() || self.pool.in_use() < self.pool.capacity()
    }

    /// Whether the slot held may stay held: the pool has one for every link, or another is free.
    fn spare(&self) -> bool {
        self.pool.capacity() >= self.links || self.pool.in_use() < self.pool.capacity()
    }
}

/// Where a region's bytes lie and who gives them back.
enum RegionBytes<F: CellFlag> {
    /// Bytes the link allocated when it opened, freed once, with the region.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    Heap(Vec<UnsafeCell<u8>>),
    /// A buffer a table lent, given back to its table when the region goes.
    Table(ByteBuf<F>),
    /// One slot at a time of a pool the session's links share, and the link's place among them,
    /// held for its life: what bounds how many links open. A place of a slot's length is the
    /// link's reserved slot too ([`TxRegion::reserved`]), the last of the region's.
    #[cfg(feature = "session-unicast-accept")]
    Pool {
        /// The claim on the pool's slots.
        claim: PoolClaim<F>,
        /// This link's place, and its reserved slot where it is a slot long.
        place: ByteBuf<F>,
    },
    /// One slot of the link's own allocation, sent from only while the link holds one of the
    /// session's count of slots, and the link's reserved slot behind it, which the count does not
    /// bound ([`TxRegion::reserved`]).
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "session-unicast-accept"
    ))]
    Counted {
        /// The two slots' bytes, end to end.
        slot: Vec<UnsafeCell<u8>>,
        /// The link's claim on the session's count.
        claim: PoolClaim<F>,
    },
}

/// A link's outbound memory: `count` slots of `stride` bytes, and the book of which are out with
/// the session, between a slot's grant and its send or abort ([`SlotBook`]). One form for every
/// holder of the bytes (`RegionBytes`): the heap (`Self::heap`), a buffer of a
/// table cut into slots ([`Self::slotted`], [`Self::whole`]), a pool the session's links share
/// (`LinkTables::claim`) or the link's own slot under the session's count.
pub struct TxRegion<F: CellFlag = Cell<bool>> {
    bytes: RegionBytes<F>,
    /// The length of every slot, the headroom included.
    stride: usize,
    /// How many slots the bytes hold.
    count: usize,
    book: SlotBook,
    /// Whether the link's owner lets the sends it makes now take the reserved slot
    /// ([`Self::set_reserve`]).
    reserve: Cell<bool>,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> TxRegion<F> {
    /// `slots` slots of `slot_len` bytes each on the heap (none, with either 0).
    pub fn heap(slots: usize, slot_len: usize) -> Self {
        let len = slots.saturating_mul(slot_len);
        Self {
            bytes: RegionBytes::Heap(cells_of(alloc::vec![0u8; len])),
            stride: slot_len,
            count: if slot_len == 0 { 0 } else { slots },
            book: SlotBook::new(),
            reserve: Cell::new(false),
        }
    }

    /// [`Self::heap`], or `None` when the heap has no room for the slots.
    pub fn try_heap(slots: usize, slot_len: usize) -> Option<Self> {
        Some(Self {
            bytes: RegionBytes::Heap(heap_cells(slots.saturating_mul(slot_len))?),
            stride: slot_len,
            count: if slot_len == 0 { 0 } else { slots },
            book: SlotBook::new(),
            reserve: Cell::new(false),
        })
    }

    /// The storage of a link whose receive buffer is `rx_len` bytes: at least the slots a session
    /// needs of its link (`SESSION_TX_SLOTS`), more when `slots` asks for more, each `slot_len`
    /// bytes, the session's batch as its shell states it. With no length stated a slot is as long
    /// as the receive buffer, which bounds the batch the session advertises and so every frame it
    /// sends (`BoxedLinkDriver::link_rx_capacity`); a shell that states its batch holds that and
    /// no more. So a link's send never waits on memory it does not hold since it was opened, and
    /// the session never finds every slot out (`SESSION_TX_SLOTS` says why).
    pub fn for_link(slots: usize, slot_len: usize, rx_len: usize) -> Self {
        let (slots, slot_len) = link_shape(slots, slot_len, rx_len);
        Self::heap(slots, slot_len)
    }

    /// [`Self::for_link`], or `None` when the heap has no room for the slots.
    pub fn try_for_link(slots: usize, slot_len: usize, rx_len: usize) -> Option<Self> {
        let (slots, slot_len) = link_shape(slots, slot_len, rx_len);
        Self::try_heap(slots, slot_len)
    }

    /// One slot of `slot_len` bytes of the link's own, sent from only while the link holds one
    /// of the session's count (`claim`), and the link's reserved slot of as many bytes behind
    /// it; `None` when the heap has no room for them.
    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn counted(slot_len: usize, claim: PoolClaim<F>) -> Option<Self> {
        Some(Self {
            bytes: RegionBytes::Counted {
                slot: heap_cells(slot_len.checked_mul(RESERVED_SLOT + 1)?)?,
                claim,
            },
            stride: slot_len,
            count: if slot_len == 0 { 0 } else { RESERVED_SLOT + 1 },
            book: SlotBook::new(),
            reserve: Cell::new(false),
        })
    }
}

impl<F: CellFlag> TxRegion<F> {
    /// The slots of `slot_len` bytes that `buf`, a buffer of a table, holds whole: none with a
    /// `slot_len` of 0, which lends nothing.
    pub fn slotted(buf: ByteBuf<F>, slot_len: usize) -> Self {
        let count = buf.raw().1.checked_div(slot_len).unwrap_or(0);
        Self {
            bytes: RegionBytes::Table(buf),
            stride: slot_len,
            count,
            book: SlotBook::new(),
            reserve: Cell::new(false),
        }
    }

    /// `buf`, a buffer of a table, as one slot: the fixed-memory profile's outbound storage, whose
    /// socket writes a frame before the session builds the next.
    pub fn whole(buf: ByteBuf<F>) -> Self {
        let len = buf.raw().1;
        Self::slotted(buf, len)
    }

    /// A slot at a time of the pool `claim` is on, with the link's `place` among the session's
    /// links held for its life: the link's reserved slot where it is as long as a slot of the
    /// pool, behind the one the pool lends.
    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn pooled(claim: PoolClaim<F>, place: ByteBuf<F>) -> Self {
        let stride = claim.pool.size();
        let reserves = stride != 0 && place.raw().1 >= stride;
        Self {
            bytes: RegionBytes::Pool { claim, place },
            stride,
            count: if reserves { RESERVED_SLOT + 1 } else { 1 },
            book: SlotBook::new(),
            reserve: Cell::new(false),
        }
    }

    /// The claim on a count the region's slots are sent from under, where they are.
    fn claim_of(&self) -> Option<&PoolClaim<F>> {
        match &self.bytes {
            #[cfg(feature = "session-unicast-accept")]
            RegionBytes::Pool { claim, .. } => Some(claim),
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "session-unicast-accept"
            ))]
            RegionBytes::Counted { claim, .. } => Some(claim),
            _ => None,
        }
    }
}

impl<F: CellFlag> TxRegion<F> {
    /// The first byte of slot `slot`: of a pool, the slot the region holds now, null before a
    /// claim.
    fn slot_base(&self, slot: usize) -> *mut u8 {
        let base = match &self.bytes {
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            RegionBytes::Heap(cells) => cells_base(cells),
            RegionBytes::Table(buf) => buf.raw().0,
            #[cfg(feature = "session-unicast-accept")]
            RegionBytes::Pool { claim, place } => {
                return if slot == RESERVED_SLOT {
                    place.raw().0
                } else {
                    claim.held_base()
                };
            }
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "session-unicast-accept"
            ))]
            RegionBytes::Counted { slot, .. } => cells_base(slot),
        };
        base.wrapping_add(slot.saturating_mul(self.stride))
    }

    /// Take the memory of slot `slot` for a grant: always there but in a pool the session's links
    /// share, where `false` is a pool with none free, or a link whose own slot holds what it waits
    /// to write ([`Self::own_waits`]). The reserved slot is the link's own: no count or pool is
    /// asked for it.
    fn claim(&self, slot: usize) -> bool {
        self.reserved() == Some(slot)
            || (!self.own_waits() && self.claim_of().is_none_or(PoolClaim::claim))
    }

    /// Whether the link's own slot ([`Self::reserved`]) is out: it holds the rest of a frame the
    /// stream took in part ([`Self::settle`]), or a frame of the link's own. While it is, the
    /// link borrows no slot of its pool or count, so no frame of it waits behind that rest in a
    /// slot the session's other links share: a sender finds no room, as zenoh-pico's finds its one
    /// write buffer taken until the stream took the batch.
    fn own_waits(&self) -> bool {
        self.reserved()
            .is_some_and(|own| self.book.is_out(slot_name(own)))
    }

    /// The memory of slot `slot` is not the link's any more: a pooled slot goes back to its pool,
    /// and the reserved slot, the link's own, to nothing.
    fn give_back(&self, slot: usize) {
        if self.reserved() == Some(slot) {
            return;
        }
        if let Some(claim) = self.claim_of() {
            claim.give_back();
        }
    }

    /// Whether there is storage to lend.
    pub fn lends(&self) -> bool {
        self.count != 0 && self.stride != 0
    }

    /// The length of every slot, the headroom included.
    pub fn slot_len(&self) -> usize {
        self.stride
    }

    /// How many slots the link lends, its reserved slot included.
    pub fn slots(&self) -> usize {
        self.count.min(LENT_SLOTS)
    }

    /// The slot kept for the link's protocol frames, its last, where the region keeps one: a slot
    /// of the link's own beside the one it holds of its session's count or pool, which only a send
    /// that may take it is lent ([`Self::acquire_for`]), and which no count or pool bounds. A
    /// link that keeps one has a slot for the frame a peer waits on (a handshake's answer, a
    /// query's `Final`) whatever its session's other links hold, and a place for the rest of a
    /// frame its stream took in part ([`Self::settle`]). Memory that is all the link's own keeps
    /// none: no other link takes its slots.
    pub fn reserved(&self) -> Option<usize> {
        (self.claim_of().is_some() && self.count > RESERVED_SLOT).then_some(RESERVED_SLOT)
    }

    /// Let the sends made from now on take the reserved slot ([`Self::reserved`]), or stop
    /// letting them, and answer whether they were let before: what the link's owner sets around a
    /// frame its peer waits on and restores after it.
    pub fn set_reserve(&self, on: bool) -> bool {
        self.reserve.replace(on)
    }

    /// The reserved slot, where the region keeps one and a send at `priority` may take it: one the
    /// owner lets take it, and every frame of the control priority, which only the session's
    /// own frames (its handshake, its keep-alive, its close) are sent at.
    fn reserved_for(&self, priority: Priority) -> Option<usize> {
        self.reserved()
            .filter(|_| self.reserve.get() || priority == Priority::Control)
    }

    /// The slots a send that may not take the reserved slot is lent from: every slot before it.
    pub fn shared_slots(&self) -> usize {
        self.reserved().unwrap_or_else(|| self.slots())
    }

    /// How many slots a send at `priority` may be lent (`Self::reserved_for`).
    pub fn slots_for(&self, priority: Priority) -> usize {
        if self.reserved_for(priority).is_some() {
            self.slots()
        } else {
            self.shared_slots()
        }
    }

    /// Lend a free slot, with `headroom` bytes in front of the frame left to the link; `None` when
    /// there is no storage, the slot could not hold a byte of frame past the headroom, every slot
    /// is out (which the lend-only profile counts rather than answering from the heap), or the
    /// region is a pool's with none free.
    pub fn acquire(&self, headroom: usize) -> Option<TxSlotGrant> {
        let free = self.book.free(self.shared_slots(), self.stride, headroom)?;
        if !self.claim(free) {
            return None;
        }
        Some(self.book.lend(free, headroom))
    }

    /// [`Self::acquire`] for a send at `priority`: one that may take the reserved slot
    /// (`Self::reserved_for`) is lent it where no other slot is.
    pub fn acquire_for(&self, headroom: usize, priority: Priority) -> Option<TxSlotGrant> {
        if let Some(grant) = self.acquire(headroom) {
            return Some(grant);
        }
        let reserved = self.reserved_for(priority)?;
        if self.book.is_out(slot_name(reserved)) || self.stride <= headroom {
            return None;
        }
        Some(self.book.lend(reserved, headroom))
    }

    /// [`Self::acquire_for`] with the slot's memory: what a link lends its session
    /// ([`wz_session_core::link::BoxedLinkDriver::tx_lend`]). A slot is granted only where it
    /// holds a byte of frame past `headroom` and, of a pool, once its memory is claimed, so the
    /// memory is there and the headroom lies in it. Out of line: a link lends from several of its
    /// steps, one body for all of them.
    #[inline(never)]
    pub fn lend_for(&self, headroom: usize, priority: Priority) -> Option<TxLent> {
        let grant = self.acquire_for(headroom, priority)?;
        let (base, len) = self.storage(grant.slot);
        Some(TxLent { grant, base, len })
    }

    /// The first byte of `slot` and its whole length (the headroom is the first part of it).
    pub fn storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        let at = usize::try_from(slot.0).unwrap_or(usize::MAX);
        (self.slot_base(at), self.stride)
    }

    /// Take `slot` back without sending it, or once what was sent of it is written: a slot of a
    /// pool goes back to the pool. Out of line: every way a slot comes back calls it, one body for
    /// all of them.
    #[inline(never)]
    pub fn release(&self, slot: TxSlot) {
        self.book.give_back(slot);
        self.give_back(usize::try_from(slot.0).unwrap_or(usize::MAX));
    }

    /// Whether the slot the link holds may stay held past the call that holds it by the session's
    /// choice (a batch frame left open for the messages after it): memory of the link's own
    /// always may; a slot of a pool may while the pool keeps another free for the session's other
    /// links. A frame the stream took in part keeps its slot whatever this says, moved into the
    /// link's own slot where it has one ([`Self::settle`]): what it owes is written by the link's
    /// steps as the stream takes it, and a link that finds no slot free meanwhile is congested
    /// ([`Self::claimable`]).
    pub fn spare(&self) -> bool {
        self.claim_of().is_none_or(PoolClaim::spare)
    }

    /// Whether a grant would find a slot's memory now: memory of the link's own always may be
    /// asked (the book says whether one is out); a pool may, while the link holds its slot or the
    /// pool has one free, and its own slot holds nothing it waits to write ([`Self::own_waits`]).
    pub fn claimable(&self) -> bool {
        self.claim_of()
            .is_none_or(|claim| !self.own_waits() && claim.claimable())
    }

    /// Where the rest of a frame the stream took in part, bytes `from .. end` of `slot`, waits to
    /// be written: the link's own slot ([`Self::reserved`]) where `slot` is one it borrowed of
    /// its pool or count and its own is free, the bytes moved there and the borrowed slot given
    /// back, so a peer that reads slowly holds none of the slots the session's other links share;
    /// `slot` itself otherwise. The owed bytes keep their place in the slot, both slots being
    /// as long. Out of line: one body for every link that writes a stream.
    #[cfg(feature = "session-unicast-accept")]
    #[inline(never)]
    pub fn settle(&self, slot: TxSlot, from: usize, end: usize) -> TxSlot {
        let Some(own) = self.reserved() else {
            return slot;
        };
        let own_slot = slot_name(own);
        if slot == own_slot || self.book.is_out(own_slot) {
            return slot;
        }
        let (borrowed, capacity) = self.storage(slot);
        let (kept, _) = self.storage(own_slot);
        let end = end.min(capacity);
        let from = from.min(end);
        // SAFETY: both are slots of the region, `capacity` bytes long, and distinct: the borrowed
        // one is held by the link for the frame it owes, and its own is not out, so nothing else
        // reads or writes either while the rest is copied, and `from .. end` lies inside each.
        unsafe {
            core::ptr::copy_nonoverlapping(
                borrowed.add(from),
                kept.add(from),
                end.saturating_sub(from),
            );
        }
        self.book.lend(own, 0);
        self.release(slot);
        own_slot
    }

    /// [`Self::claimable`] for a send at `priority`: true too while a send that may take the
    /// reserved slot finds it free.
    pub fn claimable_for(&self, priority: Priority) -> bool {
        self.claimable()
            || self
                .reserved_for(priority)
                .is_some_and(|reserved| !self.book.is_out(slot_name(reserved)))
    }

    /// Take `slot` back for its send, and the bytes `start .. start + len` of it, which the session
    /// encoded and the link writes. `None` when that range is not inside the slot (the frame is
    /// dropped as oversize); the slot is back either way.
    ///
    /// The bytes are the link's alone until the next grant of this slot, or for a slot of a pool
    /// until any link of the pool is next granted one: the session's grant of it ended here, and a
    /// link writes them before it, or any link of its pool, lends anything again.
    pub fn take(&self, slot: TxSlot, start: usize, len: usize) -> Option<&[u8]> {
        self.take_prefixed(slot, start, len, &[])
    }

    /// Seal the frame `start .. start + len` of `slot` for the wire in the slot: `seal` is
    /// handed the whole slot, the frame's start and its end, writes what goes in front of the
    /// frame into the headroom or the unit that carries it over the slot, may change the frame's
    /// bytes, and answers where the bytes to write lie
    /// ([`crate::stream_link::StreamFraming::seal`]). The answer is where the bytes to write
    /// are, head included, as a range of the slot; the slot stays out of the pool, held by the
    /// link until it has written them ([`Self::held`] reads them, [`Self::release`] ends the
    /// hold). `None` when the frame is not inside the slot or `seal` refuses it, the slot still
    /// out.
    pub fn seal(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        seal: impl FnOnce(&mut [u8], usize, usize) -> Option<(usize, usize)>,
    ) -> Option<(usize, usize)> {
        let (base, capacity) = self.storage(slot);
        let end = start.checked_add(len).filter(|&end| end <= capacity)?;
        // SAFETY: `base` is the first byte of a slot of the region, `capacity` bytes long. The
        // session handed the slot over, so nothing else reads or writes it while it is sealed,
        // and the borrow ends with `seal`.
        let bytes = unsafe { core::slice::from_raw_parts_mut(base, capacity) };
        seal(bytes, start, end).filter(|&(from, to)| from <= to && to <= capacity)
    }

    /// The bytes `from .. end` of `slot`, cut to the slot.
    ///
    /// # Safety
    ///
    /// The slot is held by the link ([`Self::seal`]) and not
    /// with the session: nothing writes it while the bytes are borrowed.
    pub unsafe fn held(&self, slot: TxSlot, from: usize, end: usize) -> &[u8] {
        let (base, capacity) = self.storage(slot);
        // SAFETY: the caller holds the slot (see above).
        unsafe { held_bytes(base, capacity, from, end) }
    }

    /// [`Self::take`], with `prefix` written into the headroom just in front of the frame, and the
    /// bytes returned starting at it: a stream link's length in front of its batch, so prefix and
    /// batch leave in one write. `None` too when the headroom is shorter than `prefix`.
    pub fn take_prefixed(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        prefix: &[u8],
    ) -> Option<&[u8]> {
        let (base, capacity) = self.storage(slot);
        self.release(slot);
        // SAFETY: `base` is the first byte of a slot of the region, `capacity` bytes long. The
        // slot was granted to the session alone and has just been taken back by this call, so
        // nothing else reads or writes the bytes while the link uses them; the prefix is written
        // into the headroom, which the session left untouched.
        unsafe { prefixed_bytes(base, capacity, start, len, prefix) }
    }
}

/// The first byte of `cells`, which may be written through: `UnsafeCell<u8>` is a `u8`.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn cells_base(cells: &[UnsafeCell<u8>]) -> *mut u8 {
    cells.as_ptr().cast::<u8>().cast_mut()
}

/// `len` zero bytes of the heap as cells, or `None` when the heap has no room for them.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn heap_cells(len: usize) -> Option<Vec<UnsafeCell<u8>>> {
    wz_session_core::byte_cells::zeroed_bytes(len).map(cells_of)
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
pub(crate) fn link_shape(slots: usize, slot_len: usize, rx_len: usize) -> (usize, usize) {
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
    pub(crate) fn shape(self, rx_len: usize) -> (usize, usize) {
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
        wz_session_core::byte_cells::zeroed_bytes(len).map(Self::own)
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
            #[cfg(feature = "session-unicast-accept")]
            RxBytes::Pool { pool, .. } => pool.size(),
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
            RxBytes::Pool { pool, starved, .. } => *starved && pool.in_use() >= pool.capacity(),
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
    /// the shared one left to its other holders: `false`, nothing changed, when the pool has no
    /// other buffer free or the buffer is no pool's, and the link then reads nothing until one is.
    #[cfg(feature = "session-unicast-accept")]
    pub fn leave(&mut self, from: usize, to: usize) -> bool {
        let RxBytes::Pool {
            pool,
            held,
            starved,
        } = &mut self.bytes
        else {
            return false;
        };
        let Some(mut next) = pool.claim() else {
            *starved = true;
            return false;
        };
        if let Some(part) = held.as_ref().and_then(|held| held.as_slice().get(from..to)) {
            if let Some(front) = next.as_mut_slice().get_mut(..part.len()) {
                front.copy_from_slice(part);
            }
        }
        // The shared buffer is let go of here, to its other holders.
        *held = Some(next);
        true
    }

    /// Whether the buffer is a pool's, given back when idle: what a link reads to leave out the
    /// bookkeeping of giving it back for a buffer of its own.
    #[cfg(feature = "session-unicast-accept")]
    pub fn is_pooled(&self) -> bool {
        matches!(self.bytes, RxBytes::Pool { .. })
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
    pub fn leave(&mut self, _from: usize, _to: usize) -> bool {
        false
    }

    /// Never: there is no pool.
    pub fn is_pooled(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use wz_session_core::bounded::Arena;

    use crate::link_storage::tests::arena_of;

    /// A table of `count` buffers of `size` bytes, lent from an arena of its own.
    fn table(size: usize, count: usize) -> LentByteCells {
        let bytes = Arena::byte_cells_bytes(size, count).expect("a test's table fits");
        arena_of(bytes)
            .lend_byte_cells(size, count)
            .expect("the table")
    }

    /// A slot lent is not found free again until it is given back, the search starts at the first
    /// slot, and a slot no byte of frame fits past its headroom is no slot.
    #[test]
    fn a_slot_lent_is_not_free_until_it_is_given_back() {
        let book = SlotBook::new();
        assert_eq!(book.free(2, 8, 2), Some(0));
        let first = book.lend(0, 2);
        assert_eq!((first.slot, first.headroom), (TxSlot(0), 2));
        assert!(book.is_out(TxSlot(0)) && !book.is_out(TxSlot(1)));
        assert_eq!(book.free(2, 8, 2), Some(1), "the slot lent is not found");
        book.lend(1, 2);
        assert_eq!(book.free(2, 8, 2), None, "every slot is out");
        book.give_back(TxSlot(0));
        assert_eq!(book.free(2, 8, 2), Some(0), "the slot given back is free");
        assert_eq!(book.free(2, 2, 2), None, "no byte past the headroom");
    }

    /// The book finds no more than `LENT_SLOTS` slots free whatever the region holds, and a slot
    /// past its bits has none, so it is never read as out.
    #[test]
    fn the_book_lends_no_slot_past_its_bits() {
        let book = SlotBook::new();
        for slot in 0..LENT_SLOTS {
            assert_eq!(book.free(LENT_SLOTS + 4, 8, 0), Some(slot));
            book.lend(slot, 0);
        }
        assert_eq!(book.free(LENT_SLOTS + 4, 8, 0), None);
        let past = book.lend(u16::BITS as usize, 0);
        assert!(!book.is_out(past.slot), "a slot past the book has no bit");
        assert!(book.is_out(TxSlot(0)), "and marks no other");
    }

    /// The prefix lands in the headroom in front of the frame and the bytes run to its end; a
    /// headroom shorter than the prefix, or a frame past the slot, gives none.
    #[test]
    fn a_prefix_is_written_in_front_of_the_frame_inside_the_slot() {
        let mut slot = [0u8; 8];
        slot[2..5].copy_from_slice(b"abc");
        let base = slot.as_mut_ptr();
        // SAFETY: `base` is the first byte of `slot`, 8 bytes this test holds alone.
        let framed = unsafe { prefixed_bytes(base, 8, 2, 3, &[1, 2]) };
        assert_eq!(framed, Some(&[1, 2, b'a', b'b', b'c'][..]));
        // SAFETY: as above.
        assert!(unsafe { prefixed_bytes(base, 8, 1, 3, &[1, 2]) }.is_none());
        // SAFETY: as above.
        assert!(unsafe { prefixed_bytes(base, 8, 2, 7, &[]) }.is_none());
        // SAFETY: as above.
        let held = unsafe { held_bytes(base, 8, 4, 20) };
        assert_eq!(held.len(), 4, "cut to the slot");
        // SAFETY: as above.
        assert!(unsafe { held_bytes(base, 8, 9, 20) }.is_empty());
    }

    /// A buffer of a table is cut into the slots it holds whole, as one slot when whole, and
    /// goes back to its table with the region.
    #[test]
    fn a_tables_buffer_is_cut_into_slots_and_goes_back_with_the_region() {
        let lent = table(20, 1);
        let region = TxRegion::slotted(lent.claim().expect("a buffer"), 8);
        assert_eq!((region.slots(), region.slot_len()), (2, 8));
        assert_eq!(
            region.slot_base(1) as usize - region.slot_base(0) as usize,
            8,
            "the slots are end to end"
        );
        assert!(region.claim(0) && region.claimable() && region.spare());
        assert_eq!(lent.in_use(), 1);
        drop(region);
        assert_eq!(lent.in_use(), 0, "the buffer is back with its table");

        let whole = TxRegion::whole(lent.claim().expect("a buffer"));
        assert_eq!((whole.slots(), whole.slot_len()), (1, 20));
        let none = TxRegion::slotted(table(8, 1).claim().expect("a buffer"), 0);
        assert_eq!(none.slots(), 0, "a slot of no bytes lends nothing");
    }

    /// A slot is lent with its memory, the slot's first byte and length as the region names them,
    /// and nothing is lent where no slot is free or none holds a byte past the headroom. Turned red
    /// by a lend that answers another slot's memory, or lends a slot its headroom fills.
    #[test]
    fn a_slot_is_lent_with_its_memory() {
        let buffers = table(16, 1);
        let region = TxRegion::slotted(buffers.claim().expect("a buffer"), 8);
        assert!(
            region.lend_for(8, Priority::DEFAULT).is_none(),
            "the headroom fills the slot"
        );
        let first = region.lend_for(2, Priority::DEFAULT).expect("a slot");
        let second = region
            .lend_for(2, Priority::DEFAULT)
            .expect("a second slot");
        assert!(
            region.lend_for(2, Priority::DEFAULT).is_none(),
            "every slot is out"
        );
        for lent in [first, second] {
            assert_eq!((lent.base, lent.len), region.storage(lent.grant.slot));
            assert_eq!(lent.grant.headroom, 2);
        }
        assert_ne!(first.base, second.base);
        region.release(first.grant.slot);
        assert_eq!(
            region.lend_for(0, Priority::DEFAULT).map(|lent| lent.base),
            Some(first.base),
            "the slot given back is lent again"
        );
    }

    /// The heap's slots are the region's own, written and read back through their bases, and
    /// freed once with it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_regions_slots_are_its_own_and_freed_with_it() {
        let region = TxRegion::<Cell<bool>>::heap(2, 4);
        assert_eq!((region.slots(), region.slot_len()), (2, 4));
        let (a, b) = (region.slot_base(0), region.slot_base(1));
        // SAFETY: both slots are 4 bytes of the region's own allocation, which nothing else uses.
        unsafe {
            a.write_bytes(1, 4);
            b.write_bytes(2, 4);
            assert_eq!(*a.add(3), 1);
            assert_eq!(*b, 2);
        }
        drop(region);
        assert_eq!(TxRegion::<Cell<bool>>::heap(2, 0).slots(), 0);
        let link = TxRegion::<Cell<bool>>::for_link(0, 0, 32);
        assert_eq!((link.slots(), link.slot_len()), (SESSION_TX_SLOTS, 32));
    }

    /// A heap region's bytes are its slots' whole length and read zero before anything writes
    /// them, the last byte of the last slot as the first. Turned red by bytes of another length,
    /// or by bytes left as the allocator found them.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_region_takes_its_slots_zeroed_whole() {
        let region = TxRegion::<Cell<bool>>::heap(4, 65_536);
        assert_eq!((region.slots(), region.slot_len()), (4, 65_536));
        for slot in 0..4 {
            let base = region.slot_base(slot);
            // SAFETY: each slot is 65 536 bytes of the region's own allocation, read only here.
            let bytes = unsafe { core::slice::from_raw_parts(base, 65_536) };
            assert!(bytes.iter().all(|byte| *byte == 0), "slot {slot}");
        }
    }

    /// A pooled region holds a slot of the pool only from a claim to its give-back, and says it
    /// cannot keep one while the pool has no other and fewer slots than links.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_pooled_region_holds_a_slot_from_its_claim_to_its_give_back() {
        let pool = table(8, 1);
        let places = table(0, 2);
        let region = TxRegion::pooled(PoolClaim::over(pool, 2), places.claim().expect("a place"));
        assert_eq!((region.slots(), region.slot_len()), (1, 8));
        assert!(region.slot_base(0).is_null(), "no slot before a claim");
        assert!(region.claimable());
        assert!(region.claim(0));
        assert!(!region.slot_base(0).is_null());
        assert_eq!(pool.in_use(), 1);
        assert!(
            !region.spare(),
            "the pool has no other slot for the second link"
        );
        region.give_back(0);
        assert_eq!(pool.in_use(), 0);
        drop(region);
        assert_eq!(places.in_use(), 0, "the place is back with the region");
    }

    /// A claim's looks leave its slot held, a claim that holds one takes no second, and the
    /// give-back returns the one to the pool. Turned red by a look (`holds`, `held_base`) that
    /// moves the slot out and does not put it back, which gives it back to the pool under a
    /// grant, or a `claim` that takes a slot where one is held.
    #[test]
    fn a_pool_claims_looks_leave_its_slot_and_it_holds_one_at_most() {
        let pool = table(8, 2);
        let claim = PoolClaim::over(pool, 2);
        assert!(!claim.holds(), "CONTROL: none held before a claim");
        assert!(claim.claim());
        assert!(claim.holds());
        assert!(claim.holds(), "a look leaves the slot");
        assert_eq!(pool.in_use(), 1);
        #[cfg(feature = "session-unicast-accept")]
        {
            let base = claim.held_base();
            assert!(!base.is_null());
            assert_eq!(
                claim.held_base(),
                base,
                "a look at the base leaves the slot"
            );
        }
        assert!(claim.claim(), "a claim that holds one holds it still");
        assert_eq!(pool.in_use(), 1, "and takes no second");
        claim.give_back();
        assert!(!claim.holds());
        assert_eq!(pool.in_use(), 0, "the slot is back with the pool");
    }

    /// A pooled region whose place is a slot long keeps the link's reserved slot there, behind the
    /// one the pool lends: the pool is asked for no claim of it and given nothing back for it. The
    /// CONTROL is the region of a place of no bytes, which keeps none. Turned red by a reserved
    /// slot that takes or gives back a slot of the pool, or one read off the pool's slot.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_pooled_region_keeps_its_reserved_slot_in_its_place() {
        let pool = table(8, 1);
        let places = table(8, 1);
        let place = places.claim().expect("a place");
        let place_base = place.raw().0;
        let region = TxRegion::pooled(PoolClaim::over(pool, 1), place);
        assert_eq!((region.slots(), region.reserved()), (2, Some(1)));
        assert!(
            region.claim(1),
            "the reserved slot asks the pool for nothing"
        );
        assert_eq!(pool.in_use(), 0);
        assert_eq!(region.slot_base(1), place_base);
        assert!(region.claim(0));
        assert_eq!(pool.in_use(), 1);
        region.give_back(1);
        assert_eq!(pool.in_use(), 1, "nothing of the pool given back for it");
        region.give_back(0);
        assert_eq!(pool.in_use(), 0);
        let none = TxRegion::pooled(
            PoolClaim::over(table(8, 1), 1),
            table(0, 1).claim().expect("a place"),
        );
        assert_eq!(
            (none.slots(), none.reserved()),
            (1, None),
            "CONTROL: a place of no bytes keeps no slot"
        );
    }

    /// The rest of a frame the stream took in part, in a slot the link borrowed of its pool, moves
    /// into the link's own slot: the borrowed slot is back in the pool for the other link, the
    /// bytes are where they were in the slot, and the link borrows nothing more until its own slot
    /// is free. The CONTROL is the link whose place holds no slot: the rest stays in the pool's
    /// slot and the other link finds none. Turned red by a `settle` that keeps the borrowed slot,
    /// copies the bytes elsewhere in the slot, or a link that borrows while its own slot waits.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn the_rest_of_a_frame_waits_in_the_links_own_slot_not_the_pools() {
        let pool = table(8, 1);
        let places = table(8, 2);
        let slow = TxRegion::pooled(PoolClaim::over(pool, 2), places.claim().expect("a place"));
        let other = TxRegion::pooled(PoolClaim::over(pool, 2), places.claim().expect("a place"));
        let lent = slow
            .lend_for(0, Priority::DEFAULT)
            .expect("the pool's slot");
        assert_eq!(lent.grant.slot, TxSlot(0));
        // SAFETY: the slot was lent just now, 8 bytes long, and is this test's alone.
        unsafe { core::ptr::copy_nonoverlapping(b"framerst".as_ptr(), lent.base, 8) };
        let kept = slow.settle(lent.grant.slot, 5, 8);
        assert_eq!(kept, TxSlot(1), "the link's own slot");
        assert_eq!(pool.in_use(), 0, "the borrowed slot is back");
        // SAFETY: the link holds its own slot for the rest, which nothing writes.
        assert_eq!(unsafe { slow.held(kept, 5, 8) }, b"rst");
        assert!(slow.acquire(0).is_none() && !slow.claimable());
        assert!(
            !slow.claimable_for(Priority::Control),
            "its own slot is out"
        );
        let theirs = other
            .acquire(0)
            .expect("the pool's slot for the other link");
        other.release(theirs.slot);
        slow.release(kept);
        assert!(
            slow.claimable(),
            "its own slot written, the link borrows again"
        );

        let no_place = table(0, 1);
        let bare = TxRegion::pooled(PoolClaim::over(pool, 2), no_place.claim().expect("a place"));
        let lent = bare
            .lend_for(0, Priority::DEFAULT)
            .expect("the pool's slot");
        assert_eq!(bare.settle(lent.grant.slot, 5, 8), lent.grant.slot);
        assert_eq!(pool.in_use(), 1, "CONTROL: the rest keeps the pool's slot");
        assert!(
            other.acquire(0).is_none(),
            "CONTROL: none for the other link"
        );
        bare.release(lent.grant.slot);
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
        assert!(region.leave(1, 3));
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
        assert!(!only.leave(0, 1), "no other buffer: nothing changed");
        assert!(only.holds() && only.starved());

        let mut own = RxRegion::table(table(8, 1).claim().expect("a buffer"));
        let (_, count) = own.bytes_watched().expect("its bytes");
        assert!(count.is_none(), "no payload shares a table's buffer");
        assert!(!own.leave(0, 1));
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
        assert!(!own.leave(0, 1), "nothing to leave");
        drop(own);
        assert_eq!(lent.in_use(), 0, "and goes back with the region");

        let counted = counted_table(1);
        let mut kept = RxRegion::counted(counted.claim().expect("a buffer"));
        kept.idle();
        assert!(!kept.is_pooled() && kept.holds() && !kept.starved());
        assert_eq!(kept.capacity(), 16);
        assert_eq!(counted.in_use(), 1, "a counted buffer stays the region's");
        assert!(!kept.leave(0, 1));
        drop(kept);
        assert_eq!(counted.in_use(), 0);

        let mut none = RxRegion::<Cell<bool>>::absent();
        assert!(!none.holds() && none.bytes().is_none() && none.capacity() == 0);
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

    /// A counted table of `count` receive buffers of 16 bytes, lent from an arena of its own.
    fn counted_table(count: usize) -> wz_session_core::byte_cells::CountedByteCells {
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
