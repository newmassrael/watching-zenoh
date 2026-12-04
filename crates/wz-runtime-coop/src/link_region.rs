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

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use core::cell::UnsafeCell;
use core::cell::{Cell, RefCell};

// The heap profile's form exists only in the heap profile: under `session-slot` the crate does
// not link `alloc` at all, which `lib.rs` keeps so a use creeping back into the slot profile is
// a compile error and not a silent allocation.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use alloc::vec::Vec;

use wz_session_core::byte_cells::{ByteBuf, CellFlag, CountedBuf, CountedByteCells, LentByteCells};
use wz_session_core::link::{TxSlot, TxSlotGrant, SESSION_TX_SLOTS};

use crate::link_storage::{RxStore, TxStore};

/// Where a link whose slots its session counts or pools keeps its reserved slot
/// ([`TxStore::reserved`]): behind the one slot it holds of the count or the pool.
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

    /// The first slot below `count` (held to [`LENT_SLOTS`]) that is not out, for a frame behind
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

/// A link's claim on the outbound slots its session's links share (`TX_POOL_SLOTS`): one slot
/// at a time, taken for a grant and given back at its send or abort, or once a frame the stream
/// took in part is written. The one account of the session's slots for every form of the link's
/// memory: a slot of a pool lent from the arena holds the frame's bytes, and one of a count of no
/// bytes bounds a link that encodes into a slot of its own.
pub struct PoolClaim<F: CellFlag = Cell<bool>> {
    pool: LentByteCells<F>,
    /// The most links the session holds at once, to tell whether the pool has a slot for each.
    links: usize,
    held: RefCell<Option<ByteBuf<F>>>,
}

impl<F: CellFlag> PoolClaim<F> {
    /// A link's claim on `pool`, which the session's at most `links` links share; none held.
    pub fn over(pool: LentByteCells<F>, links: usize) -> Self {
        Self {
            pool,
            links,
            held: RefCell::new(None),
        }
    }

    /// Whether the link holds a slot of the pool now.
    pub fn holds(&self) -> bool {
        self.held.borrow().is_some()
    }

    /// The first byte of the slot held, null where none is.
    #[cfg(feature = "session-unicast-accept")]
    fn held_base(&self) -> *mut u8 {
        self.held
            .borrow()
            .as_ref()
            .map_or(core::ptr::null_mut(), |buf| buf.raw().0)
    }

    /// Take a slot of the pool where the link holds none; whether it holds one now.
    fn claim(&self) -> bool {
        let mut held = self.held.borrow_mut();
        if held.is_none() {
            *held = self.pool.claim();
        }
        held.is_some()
    }

    /// Give the slot held back to the pool.
    fn give_back(&self) {
        *self.held.borrow_mut() = None;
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
    /// link's reserved slot too ([`TxStore::reserved`]), the last of the region's.
    #[cfg(feature = "session-unicast-accept")]
    Pool {
        /// The claim on the pool's slots.
        claim: PoolClaim<F>,
        /// This link's place, and its reserved slot where it is a slot long.
        place: ByteBuf<F>,
    },
    /// One slot of the link's own allocation, sent from only while the link holds one of the
    /// session's count of slots, and the link's reserved slot behind it, which the count does not
    /// bound ([`TxStore::reserved`]).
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

/// A link's outbound memory: `count` slots of `stride` bytes, and the book of which are out. One
/// form for every holder of the bytes ([`RegionBytes`]): the heap ([`Self::heap`]), a buffer of a
/// table cut into slots ([`Self::slotted`], [`Self::whole`]), a pool the session's links share
/// (`LinkTables::claim`) or the link's own slot under the session's count.
pub struct TxRegion<F: CellFlag = Cell<bool>> {
    bytes: RegionBytes<F>,
    /// The length of every slot, the headroom included.
    stride: usize,
    /// How many slots the bytes hold.
    count: usize,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> TxRegion<F> {
    /// `slots` slots of `slot_len` bytes each on the heap (none, with either 0).
    pub fn heap(slots: usize, slot_len: usize) -> Self {
        let len = slots.saturating_mul(slot_len);
        Self {
            bytes: RegionBytes::Heap((0..len).map(|_| UnsafeCell::new(0)).collect()),
            stride: slot_len,
            count: if slot_len == 0 { 0 } else { slots },
        }
    }

    /// [`Self::heap`], or `None` when the heap has no room for the slots.
    pub fn try_heap(slots: usize, slot_len: usize) -> Option<Self> {
        Some(Self {
            bytes: RegionBytes::Heap(heap_cells(slots.saturating_mul(slot_len))?),
            stride: slot_len,
            count: if slot_len == 0 { 0 } else { slots },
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

impl<F: CellFlag> TxStore for TxRegion<F> {
    fn slots(&self) -> usize {
        self.count
    }

    fn slot_len(&self) -> usize {
        self.stride
    }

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

    // The reserved slot is the link's own: no count or pool is asked for it.
    fn claim(&self, slot: usize) -> bool {
        self.reserved() == Some(slot) || self.claim_of().is_none_or(PoolClaim::claim)
    }

    fn give_back(&self, slot: usize) {
        if self.reserved() == Some(slot) {
            return;
        }
        if let Some(claim) = self.claim_of() {
            claim.give_back();
        }
    }

    fn reserved(&self) -> Option<usize> {
        (self.claim_of().is_some() && self.count > RESERVED_SLOT).then_some(RESERVED_SLOT)
    }

    fn claimable(&self) -> bool {
        self.claim_of().is_none_or(PoolClaim::claimable)
    }

    fn spare(&self) -> bool {
        self.claim_of().is_none_or(PoolClaim::spare)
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
    let bytes = wz_session_core::byte_cells::zeroed_bytes(len)?;
    let mut bytes = core::mem::ManuallyDrop::new(bytes);
    let (at, len, capacity) = (bytes.as_mut_ptr(), bytes.len(), bytes.capacity());
    // SAFETY: `UnsafeCell<u8>` has the layout of `u8`, so the vector's allocation, length and
    // capacity are those of a vector of cells; the bytes' vector is not dropped.
    Some(unsafe { Vec::from_raw_parts(at.cast::<UnsafeCell<u8>>(), len, capacity) })
}

/// The slots and their length [`TxRegion::for_link`] holds.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(crate) fn link_shape(slots: usize, slot_len: usize, rx_len: usize) -> (usize, usize) {
    let slot_len = if slot_len == 0 { rx_len } else { slot_len };
    (slots.max(SESSION_TX_SLOTS), slot_len)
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
    /// and reads every peer into the transport's one buffer otherwise.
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
/// every holder of the bytes ([`RxBytes`]): the heap (`Self::own`), a buffer of a table
/// ([`Self::table`], [`Self::counted`]) or a place in a pool the session's links share
/// ([`Self::pooled`]). The facts about what the bytes are stay the link's; only the bytes are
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
        match &self.bytes {
            RxBytes::Pool { held, .. } => held.is_some(),
            RxBytes::Absent => false,
            _ => true,
        }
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

impl<F: CellFlag> RxStore for RxRegion<F> {
    type Count = F::Count;

    fn capacity(&mut self) -> usize {
        match &mut self.bytes {
            RxBytes::Absent => 0,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            RxBytes::Heap(bytes) => bytes.len(),
            RxBytes::Table(buf) => buf.raw().1,
            RxBytes::Counted(buf) => buf.as_slice().len(),
            RxBytes::Pool { pool, .. } => pool.size(),
        }
    }

    fn bytes(&mut self) -> Option<&mut [u8]> {
        self.watched().map(|(bytes, _)| bytes)
    }

    fn idle(&mut self) {
        if let RxBytes::Pool { held, .. } = &mut self.bytes {
            *held = None;
        }
    }

    fn starved(&self) -> bool {
        match &self.bytes {
            RxBytes::Pool { pool, starved, .. } => *starved && pool.in_use() >= pool.capacity(),
            _ => false,
        }
    }

    fn bytes_watched(&mut self) -> Option<(&mut [u8], Option<&F::Count>)> {
        self.watched()
    }

    fn leave(&mut self, from: usize, to: usize) -> bool {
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

    fn pooled(&self) -> bool {
        matches!(self.bytes, RxBytes::Pool { .. })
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

    /// A pool's buffer is held from the first ask for the bytes until the region is idle, and a
    /// region that finds the pool dry is starved until a buffer goes back. CONTROL: a table's
    /// buffer is the region's for its life, idle or not, and never starved.
    #[test]
    fn a_pooled_region_holds_a_buffer_only_until_it_is_idle() {
        let pool = counted_pool(1);
        let mut first = RxRegion::pooled(pool);
        let mut second = RxRegion::pooled(pool);
        assert!(first.pooled() && !first.holds());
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
        assert!(!own.pooled() && own.holds() && !own.starved());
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

    /// The heap's buffer is the region's own, of the length asked, and zeroed.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_regions_buffer_is_its_own() {
        let mut region = RxRegion::<Cell<bool>>::try_heap(12).expect("allocated");
        assert_eq!(region.capacity(), 12);
        assert!(!region.pooled() && region.holds());
        assert_eq!(
            region.bytes().map(|bytes| bytes.to_vec()),
            Some(std::vec![0u8; 12])
        );
    }

    /// A counted table of `count` receive buffers of 16 bytes, lent from an arena of its own.
    fn counted_pool(count: usize) -> CountedByteCells {
        let bytes = Arena::counted_cells_bytes(16, count).expect("a test's pool fits");
        arena_of(bytes)
            .lend_counted_cells_of::<Cell<bool>>(16, count)
            .expect("the pool")
    }
}
