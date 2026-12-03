// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory a link lends its session to encode outbound frames into, and the book of which
//! slots of it are out: written once for every link of this crate, the datagram link
//! (`udp_link`) and the stream link (`stream_link`), because which slot may be lent and when it
//! comes back is the same decision whatever carries the frame. A link differs only in the bytes it
//! asks to have left free in front of a frame
//! ([`TxSlotGrant::headroom`](wz_session_core::link::TxSlotGrant::headroom)): none for a datagram,
//! whose socket writes its own headers, and the length a streamed batch carries for a stream.
//!
//! Where the memory lies is the region's alone ([`TxRegion`]): a table the image declares, buffers
//! the link allocated, or a buffer of the tables a session lays out in the memory it reserves when
//! it opens ([`LinkTables`]).

use core::cell::Cell;

// The heap profile's forms exist only in the heap profile: under `session-slot` the
// crate does not link `alloc` at all, which `lib.rs` keeps so that a use creeping back into the
// slot profile is a compile error and not a silent allocation.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use alloc::vec::Vec;

use wz_session_core::byte_cells::{
    CellFlag, CountCell, CountedBuf, CountedByteCells, LentByteCells,
};
use wz_session_core::link::{BoxedLinkDriver, LinkDropCause, LinkSendOutcome, TxSlot, TxSlotGrant};

#[cfg(feature = "session-unicast-accept")]
use crate::link_region::PoolClaim;
pub use crate::link_region::TxRegion;
use crate::link_region::{held_bytes, prefixed_bytes, SlotBook};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::link_cells::CountKind;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::LinkOpenError;
#[cfg(feature = "alloc")]
use crate::session_drive::SessionDatagramLink;
#[cfg(feature = "alloc")]
use wz_session_core::link::RxFrame;

/// Where a driver receives into: its own buffer, which it holds for its life, or a buffer of its
/// session's pool ([`PooledRx`]), which it holds only while the buffer holds something of the
/// link's own.
///
/// Every buffer a type has as its own (`AsMut<[u8]>`: a `Vec<u8>`, a buffer of an image's table)
/// is one, always there and never given back.
pub trait RxStore {
    /// The length of the buffer the link receives into: the largest batch it takes whole.
    fn capacity(&mut self) -> usize;

    /// The buffer's bytes, claimed from the pool first when the link holds none; `None` when it
    /// holds none and the pool has none free, and the link then reads nothing.
    fn bytes(&mut self) -> Option<&mut [u8]>;

    /// The link holds nothing of its own in the buffer any more (no part of a batch, nothing it
    /// was asked to keep): a pooled buffer goes back to its pool, for any link to read into. What
    /// the last receive lent may be read until any link of the pool is next asked to receive or be
    /// serviced, which the session's step holds back while a sample lies in it.
    fn idle(&mut self) {}

    /// Whether the last ask for the bytes found the pool dry and it is dry still: the link has
    /// input it cannot read until another link's buffer goes back.
    fn starved(&self) -> bool {
        false
    }

    /// The count of the holders of a buffer of a pool ([`Self::bytes_watched`]).
    type Count: CountCell;

    /// [`Self::bytes`], with the count of the buffer's holders beside them, read where the link
    /// writes the bytes: above 1, a payload keeps bytes of the buffer, and the link leaves it
    /// before it writes below where it has read to ([`Self::leave`]). `None` beside the bytes of
    /// a buffer no payload can share, the link's own.
    fn bytes_watched(&mut self) -> Option<(&mut [u8], Option<&Self::Count>)> {
        self.bytes().map(|bytes| (bytes, None))
    }

    /// Leave a shared buffer for another of the pool, the bytes `from..to` carried to its front,
    /// the shared one left to its other holders: `false`, nothing changed, when the pool has no
    /// other buffer free, and the link then reads nothing until one is.
    fn leave(&mut self, from: usize, to: usize) -> bool {
        let _ = (from, to);
        false
    }

    /// Whether the buffer is a pool's, given back when idle: what a driver reads to leave out the
    /// bookkeeping of giving it back for a buffer of the link's own.
    const POOLED: bool = false;
}

impl<B: AsMut<[u8]>> RxStore for B {
    // A buffer of the link's own counts no holder: no payload shares it.
    type Count = Cell<usize>;

    fn capacity(&mut self) -> usize {
        self.as_mut().len()
    }

    fn bytes(&mut self) -> Option<&mut [u8]> {
        Some(self.as_mut())
    }
}

/// A link's receive buffer taken from its session's pool ([`LinkTables`]) for as long as the link
/// holds something of its own in it: a stream's partial length or batch, or a batch or datagram it
/// was asked to keep, as zenoh-pico keeps a stream peer's partial batch in a buffer of the peer's
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `static z_result_t _z_unicast_handle_remaining_data(_z_transport_unicast_t *ztu, _z_transport_peer_unicast_t *peer,`)
/// and reads every peer into the transport's one buffer otherwise. The facts about what the bytes
/// are stay the link's (`StreamDriver`'s `held` and `spent`); only the bytes come from the pool.
pub struct PooledRx<F: CellFlag = Cell<bool>> {
    pool: CountedByteCells<F>,
    held: Option<CountedBuf<F>>,
    starved: bool,
}

impl<F: CellFlag> PooledRx<F> {
    /// A link's place in `pool`, holding no buffer yet.
    pub const fn of(pool: CountedByteCells<F>) -> Self {
        Self {
            pool,
            held: None,
            starved: false,
        }
    }

    /// Whether the link holds a buffer of the pool now.
    pub fn holds(&self) -> bool {
        self.held.is_some()
    }
}

impl<F: CellFlag> RxStore for PooledRx<F> {
    type Count = F::Count;

    fn capacity(&mut self) -> usize {
        self.pool.size()
    }

    fn bytes(&mut self) -> Option<&mut [u8]> {
        if self.held.is_none() {
            self.held = self.pool.claim();
        }
        self.starved = self.held.is_none();
        self.held.as_mut().map(CountedBuf::as_mut_slice)
    }

    fn idle(&mut self) {
        self.held = None;
    }

    fn starved(&self) -> bool {
        self.starved && self.pool.in_use() >= self.pool.capacity()
    }

    fn bytes_watched(&mut self) -> Option<(&mut [u8], Option<&F::Count>)> {
        if self.held.is_none() {
            self.held = self.pool.claim();
        }
        self.starved = self.held.is_none();
        self.held.as_mut().map(|held| {
            let (bytes, count) = held.split();
            (bytes, Some(count))
        })
    }

    fn leave(&mut self, from: usize, to: usize) -> bool {
        let Some(mut next) = self.pool.claim() else {
            self.starved = true;
            return false;
        };
        if let Some(part) = self
            .held
            .as_ref()
            .and_then(|held| held.as_slice().get(from..to))
        {
            if let Some(front) = next.as_mut_slice().get_mut(..part.len()) {
                front.copy_from_slice(part);
            }
        }
        // The shared buffer is let go of here, to its other holders.
        self.held = Some(next);
        true
    }

    const POOLED: bool = true;
}

/// Where a driver's outbound frames are built: memory of its own that it lends the session to
/// encode a frame into (`BoxedLinkDriver::tx_slot_acquire`), so the frame is written once, where
/// the socket reads it, and no buffer is allocated for it.
///
/// Every link of this crate has storage to lend, because its byte send is a send of a slot it
/// lends itself ([`copied_send`]): a link of the heap profile holds the slots its session needs of
/// it from its open (`TxRegion::for_link`). Its link states the frames it carries
/// (`BoxedLinkDriver::link_mtu`, `link_rx_capacity`), because its buffers are the bound. The
/// storage of every link of this crate is one form ([`TxRegion`]): a buffer of a table the image
/// declares, whose sessions have no heap to build a frame on, or buffers the link allocated once.
/// A store of another form (a group's slots held by value in its driver) names its slots itself.
///
/// The storage is some number of slots of one length. A session that batches holds a slot open on
/// each of its conduits while it fills their batches, and sends a frame of another kind beside
/// them, so it needs one slot more than it has conduits (`SESSION_TX_SLOTS`). The driver lends a
/// slot at a time and takes it back at its send or abort.
pub trait TxStore {
    /// How many slots there are to lend, all of the length [`Self::slot_len`].
    fn slots(&self) -> usize;

    /// The length of every slot.
    fn slot_len(&self) -> usize;

    /// The first byte of slot `slot` (below [`Self::slots`]). The driver reads and writes it only
    /// while it has lent the slot, and to one holder.
    fn slot_base(&self, slot: usize) -> *mut u8;

    /// Whether there is storage to lend.
    fn lends(&self) -> bool {
        self.slots() != 0 && self.slot_len() != 0
    }

    /// Take the memory of slot `slot` for a grant. Storage of the link's own is always there; a
    /// slot of a pool its session's links share is claimed here, and `false` is a pool with none
    /// free.
    fn claim(&self, slot: usize) -> bool {
        let _ = slot;
        true
    }

    /// The memory of slot `slot` is not the link's any more: a pooled slot goes back to its pool.
    fn give_back(&self, slot: usize) {
        let _ = slot;
    }

    /// Whether a grant would find a slot now: storage of the link's own always may be asked
    /// (its own book says whether one is out); a pool may, while the link holds its slot or the
    /// pool has one free.
    fn claimable(&self) -> bool {
        true
    }

    /// Whether the slot the link holds may stay held past the call that holds it by the session's
    /// choice (a batch frame left open for the messages after it): storage of the link's own
    /// always may; a slot of a pool may while the pool keeps another free for the session's other
    /// links. A frame the stream took in part keeps its slot whatever this says: what it owes is
    /// written by the link's steps as the stream takes it, and a link that finds no slot free
    /// meanwhile is congested ([`Self::claimable`]).
    fn spare(&self) -> bool {
        true
    }
}

/// A link's receive storage of its session's tables: in a build that accepts links
/// (`session-unicast-accept`), whose sessions hold many, a place in the pool they share
/// ([`PooledRx`]); in one that only dials, whose session holds its dial and the faces it
/// attaches, a buffer of its own, with none of a pool's bookkeeping.
#[cfg(feature = "session-unicast-accept")]
pub type LinkRx<F = Cell<bool>> = PooledRx<F>;
/// A link's receive storage of its session's tables (see the twin above): a buffer of its own.
#[cfg(not(feature = "session-unicast-accept"))]
pub type LinkRx<F = Cell<bool>> = CountedBuf<F>;

/// The buffers a session's links take from the memory the session reserved when it opened: a pool
/// of receive buffers the links share, and outbound storage, either a buffer for every link the
/// session may hold at once, cut into slots of `slot_len` bytes, or a pool of slots the links
/// share beside a table of the links' places ([`TxRegion`] either way). A link claims its
/// outbound buffer, or its place, when it opens and gives it back when it is dropped, so a link
/// the tables have none left for is not opened, and the stack answers that it is exhausted; it
/// takes a receive buffer of the pool only while that buffer holds something of its own
/// ([`PooledRx`]). The session's links take what its arena holds and no link allocates a buffer.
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
    /// The links' places when `tx` is a pool of slots the links share; `None` when `tx` holds a
    /// buffer for each link.
    places: Option<LentByteCells<F>>,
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
    /// The links' pool of receive buffers in `rx` and their outbound storage in `tx`, each buffer
    /// of which is cut into slots of `slot_len` bytes.
    pub const fn new(rx: CountedByteCells<F>, tx: LentByteCells<F>, slot_len: usize) -> Self {
        Self {
            rx,
            tx,
            places: None,
            slot_len,
        }
    }

    /// The links' pool of receive buffers in `rx`, a pool of outbound slots in `tx`, each one
    /// slot, which the links share, and a place in `places` for each link the session may hold.
    pub const fn pooled(
        rx: CountedByteCells<F>,
        tx: LentByteCells<F>,
        places: LentByteCells<F>,
    ) -> Self {
        Self {
            rx,
            tx,
            places: Some(places),
            slot_len: tx.size(),
        }
    }

    /// The receive and the outbound storage of one link ([`LinkRx`], [`TxRegion`]), or `None`
    /// when the tables have none left for another link.
    #[cfg(feature = "session-unicast-accept")]
    pub fn claim(&self) -> Option<(LinkRx<F>, TxRegion<F>)> {
        let tx = match self.places {
            Some(places) => {
                TxRegion::pooled(PoolClaim::over(self.tx, places.capacity()), places.claim()?)
            }
            None => TxRegion::slotted(self.tx.claim()?, self.slot_len),
        };
        Some((PooledRx::of(self.rx), tx))
    }

    /// The receive buffer and the outbound storage of one link, or `None` when either table has
    /// none left; a receive buffer claimed for a link the other table could not serve is back in
    /// its table when this returns.
    #[cfg(not(feature = "session-unicast-accept"))]
    pub fn claim(&self) -> Option<(LinkRx<F>, TxRegion<F>)> {
        let rx = self.rx.claim()?;
        let tx = self.tx.claim()?;
        Some((rx, TxRegion::slotted(tx, self.slot_len)))
    }

    /// How many links the tables hold storage for: the session's link places.
    pub const fn links(&self) -> usize {
        match self.places {
            Some(places) => places.capacity(),
            None => self.tx.capacity(),
        }
    }

    /// The length of every receive buffer: the largest batch a link of these tables takes.
    pub const fn rx_len(&self) -> usize {
        self.rx.size()
    }

    /// The pool of receive buffers: what a payload a link lent is found in, to share its buffer.
    pub const fn rx(&self) -> CountedByteCells<F> {
        self.rx
    }

    /// How many links hold buffers of these tables now.
    pub fn in_use(&self) -> usize {
        self.places.unwrap_or(self.tx).in_use()
    }

    /// How many outbound slots of the pool links hold now; with a buffer for each link, how many
    /// of those are held.
    pub fn tx_in_use(&self) -> usize {
        self.tx.in_use()
    }

    /// How many receive buffers of the pool links hold now.
    pub fn rx_in_use(&self) -> usize {
        self.rx.in_use()
    }
}

/// A link's receive buffer on the heap profile: allocated when the link opens, or taken from its
/// session's pool while it holds something ([`LinkTables`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub enum RxBuffer<F: CellFlag = Cell<bool>> {
    /// The link's own allocation.
    Owned(Vec<u8>),
    /// Storage of the session's tables.
    Lent(LinkRx<F>),
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> RxStore for RxBuffer<F> {
    type Count = <LinkRx<F> as RxStore>::Count;

    fn capacity(&mut self) -> usize {
        match self {
            Self::Owned(bytes) => bytes.len(),
            Self::Lent(lent) => lent.capacity(),
        }
    }

    fn bytes(&mut self) -> Option<&mut [u8]> {
        match self {
            Self::Owned(bytes) => Some(bytes.as_mut_slice()),
            Self::Lent(lent) => lent.bytes(),
        }
    }

    fn idle(&mut self) {
        if let Self::Lent(lent) = self {
            lent.idle();
        }
    }

    fn starved(&self) -> bool {
        match self {
            Self::Owned(_) => false,
            Self::Lent(lent) => lent.starved(),
        }
    }

    fn bytes_watched(&mut self) -> Option<(&mut [u8], Option<&Self::Count>)> {
        match self {
            Self::Owned(bytes) => Some((bytes.as_mut_slice(), None)),
            Self::Lent(lent) => lent.bytes_watched(),
        }
    }

    fn leave(&mut self, from: usize, to: usize) -> bool {
        match self {
            Self::Owned(_) => false,
            Self::Lent(lent) => lent.leave(from, to),
        }
    }

    const POOLED: bool = <LinkRx<F> as RxStore>::POOLED;
}

/// Where the buffers of a heap profile's link come from ([`CountKind::Buffers`]), as what opens
/// a link holds it: the tables a session lent, claimed a link at a time, or the heap. A type, not
/// only a value, so a kind whose sessions never lend their links tables opens each over buffers
/// of its own ([`HeapBuffers`]), and its links' drivers hold those and name no store of a table.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub trait BufferSource<F: CellFlag>: Copy + Default {
    /// What a link opened through this source receives into.
    type Rx: RxStore + 'static;

    /// The tables a link's buffers are claimed of now: `None` for buffers of the heap.
    fn tables(&self) -> Option<&LinkTables<F>>;

    /// The buffers of a link that opens now, a receive buffer of `rx` bytes and outbound storage
    /// of `tx_slots` slots of `tx_len` bytes where the link's own ([`TxRegion::for_link`]), or a
    /// claim of the tables; [`LinkOpenError::Exhausted`] when there are none to give.
    fn buffers(
        &self,
        rx: usize,
        tx_slots: usize,
        tx_len: usize,
    ) -> Result<(Self::Rx, TxRegion<F>), LinkOpenError>;
}

/// The tables a session lent, while it lent some: a link claims its buffers there, and one they
/// have none left for is refused, none allocated; a link's own buffers on the heap while none are
/// lent (a host's links outside a session's arena). What a stack holds before its session lends it
/// tables, and after.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> BufferSource<F> for Option<LinkTables<F>> {
    type Rx = RxBuffer<F>;

    #[inline(always)]
    fn tables(&self) -> Option<&LinkTables<F>> {
        self.as_ref()
    }

    #[inline(always)]
    fn buffers(
        &self,
        rx: usize,
        tx_slots: usize,
        tx_len: usize,
    ) -> Result<(RxBuffer<F>, TxRegion<F>), LinkOpenError> {
        heap_link_buffers(self.as_ref(), rx, tx_slots, tx_len)
    }
}

/// The tables a session lent and nothing else: a link claims its buffers there, and one opened
/// before a lend or past the tables is refused [`LinkOpenError::Exhausted`], none allocated. Its
/// links hold the tables' storage typed so ([`LinkRx`], [`TxRegion`]), with no arm of a
/// link's own buffers. The source of a kind whose sessions lend their links every table at their
/// open, before any link opens ([`OnLent`](crate::link_cells::OnLent)).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug)]
pub struct LentBuffers<F: CellFlag = Cell<bool>>(Option<LinkTables<F>>);

// Not derived: a derive would ask `F: Copy`, and an atomic flag is not; the source holds a handle
// on the tables, which is.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Clone for LentBuffers<F> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Copy for LentBuffers<F> {}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Default for LentBuffers<F> {
    fn default() -> Self {
        Self(None)
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> LentBuffers<F> {
    /// The source of `tables`, which a session lent.
    pub const fn lent(tables: LinkTables<F>) -> Self {
        Self(Some(tables))
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> BufferSource<F> for LentBuffers<F> {
    type Rx = LinkRx<F>;

    #[inline(always)]
    fn tables(&self) -> Option<&LinkTables<F>> {
        self.0.as_ref()
    }

    #[inline(always)]
    fn buffers(
        &self,
        _rx: usize,
        _tx_slots: usize,
        _tx_len: usize,
    ) -> Result<(LinkRx<F>, TxRegion<F>), LinkOpenError> {
        self.0
            .as_ref()
            .and_then(LinkTables::claim)
            .ok_or(LinkOpenError::Exhausted)
    }
}

/// Every link's buffers its own, allocated as it opens and given back with it: the source of a
/// kind whose sessions take their links' memory as each link opens
/// ([`OnHeap`](crate::link_cells::OnHeap)). Sized by the session that lends it
/// ([`Self::sized`]), each link holds what that session's tables would lend it, whatever the stack
/// asks: the batch the session advertises bounds every frame either way, so a link pays its batch
/// and not the largest a stack could take. Unsized, as a stack holds it before a session lends it
/// one, each link holds the stack's own shape ([`TxRegion::for_link`]).
///
/// A session whose links share fewer outbound slots than it holds links (`TX_POOL_SLOTS`), which
/// only one that accepts links does (`session-unicast-accept`), bounds them by a count of its
/// slots (`Self::bounded`): each link then holds one slot of its own and sends from it only while
/// it holds one of the count, as a link of a lent pool sends from a slot of the pool
/// ([`PoolClaim`]), so the bound is the session's whichever memory its links take.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug)]
pub struct HeapBuffers<F: CellFlag = Cell<bool>> {
    /// The bytes of a link's receive buffer and of each of its slots, and how many slots it holds.
    sized: Option<(usize, usize)>,
    /// The count of the session's outbound slots, of no bytes, and the most links it holds; none
    /// where it has a slot for every link.
    #[cfg(feature = "session-unicast-accept")]
    bound: Option<(LentByteCells<F>, usize)>,
    /// The form of the links' flags, which a source of a session that accepts no link holds
    /// nothing of.
    #[cfg(not(feature = "session-unicast-accept"))]
    flag: core::marker::PhantomData<fn() -> F>,
}

// Not derived: a derive would ask `F: Copy` and `F: PartialEq`, and an atomic flag is neither;
// the source holds a handle on the flags, which is.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Clone for HeapBuffers<F> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Copy for HeapBuffers<F> {}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Default for HeapBuffers<F> {
    fn default() -> Self {
        Self::of(None)
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> PartialEq for HeapBuffers<F> {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(feature = "session-unicast-accept")]
        if self.bound != other.bound {
            return false;
        }
        self.sized == other.sized
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Eq for HeapBuffers<F> {}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> HeapBuffers<F> {
    /// Buffers of the shape `sized` states, or of the stack's own shape, bounded by nothing.
    const fn of(sized: Option<(usize, usize)>) -> Self {
        Self {
            sized,
            #[cfg(feature = "session-unicast-accept")]
            bound: None,
            #[cfg(not(feature = "session-unicast-accept"))]
            flag: core::marker::PhantomData,
        }
    }

    /// Every link a receive buffer of `bytes` and `slots` slots of `bytes` to encode its frames
    /// into, as a session's tables lend each link buffers of their length.
    pub const fn sized(bytes: usize, slots: usize) -> Self {
        Self::of(Some((bytes, slots)))
    }

    /// These buffers, each link holding one slot, which it sends from only while it holds one of
    /// `slots`, a table of no bytes the session's at most `links` links share.
    #[cfg(feature = "session-unicast-accept")]
    pub const fn bounded(self, slots: LentByteCells<F>, links: usize) -> Self {
        Self {
            sized: self.sized,
            bound: Some((slots, links)),
        }
    }

    /// The outbound slots the links share and the most links, where they are fewer.
    #[cfg(feature = "session-unicast-accept")]
    pub const fn bound(&self) -> Option<(usize, usize)> {
        match self.bound {
            Some((slots, links)) => Some((slots.capacity(), links)),
            None => None,
        }
    }

    /// The receive buffer's length, and the slots and their length, of a link that opens now:
    /// the session's shape where it states one, the stack's ask otherwise.
    fn shape(&self, rx: usize, tx_slots: usize, tx_len: usize) -> (usize, usize, usize) {
        match self.sized {
            Some((bytes, slots)) => (bytes, slots, bytes),
            None => {
                let (slots, slot_len) = crate::link_region::link_shape(tx_slots, tx_len, rx);
                (rx, slots, slot_len)
            }
        }
    }
}

/// A session that accepts links: each link's slots its own, or one under the session's count.
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "session-unicast-accept"
))]
impl<F: CellFlag> BufferSource<F> for HeapBuffers<F> {
    type Rx = Vec<u8>;

    #[inline(always)]
    fn tables(&self) -> Option<&LinkTables<F>> {
        None
    }

    #[inline(always)]
    fn buffers(
        &self,
        rx: usize,
        tx_slots: usize,
        tx_len: usize,
    ) -> Result<(Vec<u8>, TxRegion<F>), LinkOpenError> {
        let exhausted = LinkOpenError::Exhausted;
        let (rx_len, slots, slot_len) = self.shape(rx, tx_slots, tx_len);
        let rx = zeroed_bytes(rx_len).ok_or(exhausted)?;
        let tx = match self.bound {
            Some((count, links)) => {
                TxRegion::counted(slot_len, PoolClaim::over(count, links)).ok_or(exhausted)?
            }
            None => TxRegion::try_heap(slots, slot_len).ok_or(exhausted)?,
        };
        Ok((rx, tx))
    }
}

/// A session that accepts no link: each link's slots its own, as no other link shares them.
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    not(feature = "session-unicast-accept")
))]
impl<F: CellFlag> BufferSource<F> for HeapBuffers<F> {
    type Rx = Vec<u8>;

    #[inline(always)]
    fn tables(&self) -> Option<&LinkTables<F>> {
        None
    }

    #[inline(always)]
    fn buffers(
        &self,
        rx: usize,
        tx_slots: usize,
        tx_len: usize,
    ) -> Result<(Vec<u8>, TxRegion<F>), LinkOpenError> {
        let exhausted = LinkOpenError::Exhausted;
        let (rx_len, slots, slot_len) = self.shape(rx, tx_slots, tx_len);
        let rx = zeroed_bytes(rx_len).ok_or(exhausted)?;
        let tx = TxRegion::try_heap(slots, slot_len).ok_or(exhausted)?;
        Ok((rx, tx))
    }
}

/// What a link of the kind `N` receives into: its kind's source's ([`BufferSource::Rx`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type RxOf<N> = <<N as CountKind>::Buffers as BufferSource<<N as CountKind>::Flag>>::Rx;

/// What a link of the kind `N` encodes its frames into: a region of its kind's flags.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type TxOf<N> = TxRegion<<N as CountKind>::Flag>;

/// The receive and the send buffer of one heap profile's link of the kind `N`, as its kind's
/// source makes them.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(crate) type LinkBuffers<N> = (RxOf<N>, TxOf<N>);

/// The buffers of a heap profile's link that opens now: claimed from its session's tables when the
/// session lent some, and refused as exhausted when they have none left, so a session whose tables
/// are full opens no link; otherwise the link's own (`own_link_buffers`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn heap_link_buffers<F: CellFlag>(
    lent: Option<&LinkTables<F>>,
    rx: usize,
    tx_slots: usize,
    tx_len: usize,
) -> Result<(RxBuffer<F>, TxRegion<F>), LinkOpenError> {
    match lent {
        Some(tables) => {
            let (rx, tx) = tables.claim().ok_or(LinkOpenError::Exhausted)?;
            Ok((RxBuffer::Lent(rx), tx))
        }
        None => own_link_buffers(rx, tx_slots, tx_len).map(|(rx, tx)| (RxBuffer::Owned(rx), tx)),
    }
}

/// A link's own buffers, allocated as it opens: a receive buffer of `rx` zero bytes and the slots
/// [`TxRegion::for_link`] makes of `tx_slots` and `tx_len`. Buffers the heap has no room for are
/// a stack with no buffer left to give, [`LinkOpenError::Exhausted`].
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn own_link_buffers<F: CellFlag>(
    rx: usize,
    tx_slots: usize,
    tx_len: usize,
) -> Result<(Vec<u8>, TxRegion<F>), LinkOpenError> {
    let exhausted = LinkOpenError::Exhausted;
    let rx_bytes = zeroed_bytes(rx).ok_or(exhausted)?;
    let tx = TxRegion::try_for_link(tx_slots, tx_len, rx).ok_or(exhausted)?;
    Ok((rx_bytes, tx))
}

/// `len` zero bytes on the heap, or `None` when the heap has no room for them; the session
/// core's one body, which a kept publish's place is taken by too.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub use wz_session_core::byte_cells::zeroed_bytes;

/// A link's [`TxStore`] and the book of which of its slots are out with the session, between a
/// slot's grant and its send or abort ([`SlotBook`]). A shell over the store: the book and the
/// slot's bytes are bodies that name no store (`crate::link_region`), so a store adds its place of
/// the slots and nothing of the lending.
pub struct TxLender<T: TxStore> {
    store: T,
    book: SlotBook,
}

impl<T: TxStore> TxLender<T> {
    /// The book of `store`, with nothing lent.
    pub fn new(store: T) -> Self {
        Self {
            store,
            book: SlotBook::new(),
        }
    }

    /// Whether there is storage to lend.
    pub fn lends(&self) -> bool {
        self.store.lends()
    }

    /// The length of every slot, the headroom included.
    pub fn slot_len(&self) -> usize {
        self.store.slot_len()
    }

    /// How many slots the link lends.
    pub fn slots(&self) -> usize {
        self.store.slots().min(crate::link_region::LENT_SLOTS)
    }

    /// Lend a free slot, with `headroom` bytes in front of the frame left to the link; `None` when
    /// there is no storage, the slot could not hold a byte of frame past the headroom, or every slot
    /// is out (which the lend-only profile counts rather than answering from the heap).
    pub fn acquire(&self, headroom: usize) -> Option<TxSlotGrant> {
        let free = self
            .book
            .free(self.store.slots(), self.store.slot_len(), headroom)?;
        // A slot of a pool the session's links share is there only while the pool has one free.
        if !self.store.claim(free) {
            return None;
        }
        Some(self.book.lend(free, headroom))
    }

    /// The first byte of `slot` and its whole length (the headroom is the first part of it).
    pub fn storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        let at = usize::try_from(slot.0).unwrap_or(usize::MAX);
        (self.store.slot_base(at), self.store.slot_len())
    }

    /// Take `slot` back without sending it, or once what was sent of it is written: a slot of a
    /// pool goes back to the pool.
    pub fn release(&self, slot: TxSlot) {
        self.book.give_back(slot);
        self.store
            .give_back(usize::try_from(slot.0).unwrap_or(usize::MAX));
    }

    /// Whether a slot the link holds may stay held past the call that holds it
    /// ([`TxStore::spare`]).
    pub fn spare(&self) -> bool {
        self.store.spare()
    }

    /// Whether the store has the memory for a slot now ([`TxStore::claimable`]): a fact of a pool
    /// alone, which storage of the link's own answers yes to whichever of its slots are out.
    pub fn claimable(&self) -> bool {
        self.store.claimable()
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

    /// Seal the frame `start .. start + len` of `slot` for the wire where it lies: `seal` is
    /// handed the slot from its first byte to the frame's last and the frame's start, writes
    /// what goes in front of the frame into the headroom, may change the frame's bytes, and
    /// answers where the bytes to write start ([`crate::stream_link::StreamFraming::seal`]).
    /// The answer is where the bytes to write are, head included, as a range of the slot; the
    /// slot stays out of the pool, held by the link until it has written them ([`Self::held`]
    /// reads them, [`Self::release`] ends the hold). `None` when the frame is not inside the
    /// slot or `seal` refuses it, the slot still out.
    pub fn seal(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        seal: impl FnOnce(&mut [u8], usize) -> Option<usize>,
    ) -> Option<(usize, usize)> {
        let (base, capacity) = self.storage(slot);
        let end = start.checked_add(len).filter(|&end| end <= capacity)?;
        // SAFETY: `base` is the first byte of a slot of the store, `capacity` bytes long, and
        // `..end` is within it. The session handed the slot over, so nothing else reads or writes
        // it while it is sealed, and the borrow ends with `seal`.
        let bytes = unsafe { core::slice::from_raw_parts_mut(base, end) };
        let from = seal(bytes, start)?;
        Some((from, end))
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
        // SAFETY: `base` is the first byte of a slot of the store, `capacity` bytes long. The slot
        // was granted to the session alone and has just been taken back by this call, so nothing
        // else reads or writes the bytes while the link uses them; the prefix is written into the
        // headroom, which the session left untouched.
        unsafe { prefixed_bytes(base, capacity, start, len, prefix) }
    }
}

/// A link's receive buffer and the book of its outbound slots, as what asks of them without
/// sending reads them: the facts of the stores that a datagram link and a stream link keep alike
/// (the place of a slot, whether a slot may stay held, whether the pool has one, whether the
/// receive waits for a buffer). A closed set's link (`crate::ip_link::IpLink`) answers each of
/// them through this one view after its tag picks the variant's, so each is one body and not one
/// for each kind of link.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct LinkStores<'a, B, T: TxStore> {
    rx: &'a core::cell::RefCell<B>,
    tx: &'a TxLender<T>,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<'a, B: RxStore, T: TxStore> LinkStores<'a, B, T> {
    /// The stores of a link that receives into `rx` and lends the slots of `tx`.
    pub(crate) fn of(rx: &'a core::cell::RefCell<B>, tx: &'a TxLender<T>) -> Self {
        Self { rx, tx }
    }

    /// The first byte of `slot` and its whole length ([`TxLender::storage`]).
    pub fn storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        self.tx.storage(slot)
    }

    /// Whether a slot the link holds may stay held past the call that holds it
    /// ([`TxLender::spare`]).
    pub fn spare(&self) -> bool {
        self.tx.spare()
    }

    /// Whether the store has the memory for a slot now ([`TxLender::claimable`]).
    pub fn claimable(&self) -> bool {
        self.tx.claimable()
    }

    /// Whether the link has input it cannot read for want of a buffer of its pool
    /// ([`RxStore::starved`]); `false` while a receive holds the buffer.
    pub fn waits_for_buffer(&self) -> bool {
        self.rx.try_borrow().is_ok_and(|buf| buf.starved())
    }
}

/// The datagrams a link's copying receive let go of because the heap had no room for the copy
/// ([`copied_receive`]), held by the link until its loop takes them for the session's receive
/// drops ([`SessionDatagramLink::take_rx_dropped`]).
#[cfg(feature = "alloc")]
#[derive(Debug, Default)]
pub struct RxDrops(Cell<usize>);

#[cfg(feature = "alloc")]
impl RxDrops {
    /// None dropped.
    pub const fn new() -> Self {
        Self(Cell::new(0))
    }

    /// How many were dropped since the last take; none from here on.
    pub fn take(&self) -> usize {
        self.0.replace(0)
    }

    fn note(&self) {
        self.0.set(self.0.get().saturating_add(1));
    }
}

/// The next datagram `link` lends ([`SessionDatagramLink::recv_with`]) from where it holds it,
/// copied out as a frame ([`SessionDatagramLink::try_recv`]): the copying receive of both links of
/// this crate, written once over the link's table, so each kind of link carries a call here and
/// not a second copy of its whole receive. A datagram the heap has no room to copy is counted in
/// `drops`, the link's own.
// Out of line: inlined into a link's own entry, the call through the table below would be made
// directly and that link's receive copied in with it.
#[cfg(feature = "alloc")]
#[inline(never)]
pub fn copied_receive(link: &dyn SessionDatagramLink, drops: &RxDrops) -> Option<RxFrame> {
    let mut frame = None;
    // A datagram the heap has no room to copy is dropped as a socket drops one it has no buffer
    // for: lent once, it is gone, and the next receive reads the next one.
    link.recv_with(
        &mut |datagram| match wz_session_core::bounded::heap_copy(datagram) {
            Some(copy) => frame = Some(RxFrame::new(copy)),
            None => drops.note(),
        },
    );
    frame
}

/// A frame of `bytes` sent by `link` as it sends a slot it lent: a slot asked for as the session
/// asks for one ([`BoxedLinkDriver::tx_slot_acquire`]), the bytes copied into it behind its
/// headroom, and the slot handed over ([`BoxedLinkDriver::tx_slot_send`]). The byte send of both
/// links of this crate, written once over the link's table: a link has one way to put a frame on
/// its wire, and its byte entries are a call here.
///
/// A frame for which the link has no slot free (every one out with the session, or held by frames
/// its stream has not taken) is refused as a frame it lends no slot for, and one longer than a
/// slot as oversize, its slot given back: a frame is never kept anywhere but in a slot.
// Out of line for the reason `copied_receive` is.
#[inline(never)]
pub fn copied_send(
    link: &dyn BoxedLinkDriver,
    bytes: &[u8],
    reliability: Reliability,
    priority: Priority,
) -> LinkSendOutcome {
    send_copied(link, bytes, reliability, priority)
}

/// [`copied_send`] over a link of the type `D`: the send of a stack's links that are one closed
/// type (`crate::ip_link::IpLink`), which reaches the slot entries as that type's own, so no table
/// of one of its variants is built for the send. One body wherever it is called from: the table's
/// send above, and the closed type's.
#[inline]
pub(crate) fn send_copied<D: BoxedLinkDriver + ?Sized>(
    link: &D,
    bytes: &[u8],
    reliability: Reliability,
    priority: Priority,
) -> LinkSendOutcome {
    let Some(grant) = link.tx_slot_acquire(bytes.len(), priority) else {
        return LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot);
    };
    let (base, capacity) = link.tx_slot_storage(grant.slot);
    let fits = grant
        .headroom
        .checked_add(bytes.len())
        .is_some_and(|end| end <= capacity);
    if !fits {
        link.tx_slot_abort(grant.slot);
        return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
    }
    // SAFETY: the slot was granted to this call alone, `capacity` bytes from `base`, and the
    // bytes go behind its headroom, which with them is inside it (`fits`).
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), base.add(grant.headroom), bytes.len());
    }
    link.tx_slot_send(
        grant.slot,
        grant.headroom,
        bytes.len(),
        reliability,
        priority,
    )
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    use super::*;
    use core::ptr::NonNull;
    use wz_session_core::bounded::{Arena, ARENA_ALIGN};
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use wz_session_core::link::SESSION_TX_SLOTS;

    /// One block of an arena's memory in a test, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block([u8; ARENA_ALIGN]);

    /// An arena over `bytes` bytes the test process leaks, so it outlives every table and every
    /// buffer lent from it.
    pub(crate) fn arena_of(bytes: usize) -> Arena {
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least
        // `bytes` bytes, and is leaked, so nothing else uses it and it outlives every table.
        unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) }
    }

    /// Tables of `rx_links` receive buffers of `rx_len` bytes and `tx_links` outbound buffers of
    /// `slots` slots of `slot_len` bytes, lent from an arena of their own.
    fn tables(
        rx_links: usize,
        rx_len: usize,
        tx_links: usize,
        slots: usize,
        slot_len: usize,
    ) -> LinkTables {
        let tx_len = slots * slot_len;
        let bytes = Arena::counted_cells_bytes(rx_len, rx_links)
            .and_then(|rx| Arena::byte_cells_bytes(tx_len, tx_links).map(|tx| rx + tx))
            .expect("a test's tables fit the address space");
        let mut arena = arena_of(bytes);
        let rx = arena
            .lend_counted_cells_of::<Cell<bool>>(rx_len, rx_links)
            .expect("the receive table");
        let tx = arena
            .lend_byte_cells(tx_len, tx_links)
            .expect("the outbound table");
        LinkTables::new(rx, tx, slot_len)
    }

    /// Each link takes its slots from the session's tables until it goes, and a link past them is
    /// refused; its place in the receive pool takes no buffer until it reads.
    #[test]
    fn a_sessions_tables_lend_each_link_its_buffers_until_it_goes() {
        let one = tables(1, 16, 1, 2, 8);
        assert_eq!(one.rx_len(), 16);
        let (mut rx, tx) = one.claim().expect("the first link's buffers");
        assert_eq!(rx.capacity(), 16);
        assert_eq!(
            one.rx_in_use(),
            usize::from(!<LinkRx as RxStore>::POOLED),
            "a pool's place takes no buffer before a read; a buffer of its own is the link's"
        );
        assert_eq!((tx.slots(), tx.slot_len()), (2, 8));
        assert_eq!(one.in_use(), 1);
        assert!(one.claim().is_none(), "a second link is refused");
        drop((rx, tx));
        assert_eq!(one.in_use(), 0);
        assert!(
            one.claim().is_some(),
            "the buffers are back once the link goes"
        );
    }

    /// Links share the receive pool: each holds a buffer from its first ask for the bytes until it
    /// is idle, a link that finds the pool dry gets none and says so, and a buffer given back is
    /// the next link's. A link that goes gives its buffer back with it.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn links_hold_a_buffer_of_the_pool_only_until_they_are_idle() {
        let shared = tables(1, 16, 2, 1, 8);
        let (mut first, _first_tx) = shared.claim().expect("the first link");
        let (mut second, _second_tx) = shared.claim().expect("the second link");
        first.bytes().expect("the pool's one buffer")[0] = 7;
        assert!(first.holds() && !first.starved());
        assert_eq!(shared.rx_in_use(), 1);
        assert_eq!(
            first.bytes().map(|bytes| bytes[0]),
            Some(7),
            "a link that holds a buffer reads it again"
        );
        assert!(second.bytes().is_none(), "the pool is dry");
        assert!(second.starved() && !second.holds());
        first.idle();
        assert!(!first.holds());
        assert_eq!(shared.rx_in_use(), 0);
        assert!(!second.starved(), "a buffer is free for it now");
        assert!(second.bytes().is_some(), "the buffer given back is lent");
        assert!(!second.starved());
        drop(second);
        assert_eq!(shared.rx_in_use(), 0, "a link that goes gives it back");
    }

    /// Pooled tables of `places` links sharing `slots` outbound slots of `slot_len` bytes and one
    /// receive buffer of 16, lent from an arena of their own.
    #[cfg(feature = "session-unicast-accept")]
    fn pooled(places: usize, slots: usize, slot_len: usize) -> LinkTables {
        let bytes = Arena::counted_cells_bytes(16, 1).expect("fits")
            + [(slot_len, slots), (0, places)]
                .iter()
                .map(|&(size, count)| Arena::byte_cells_bytes(size, count).expect("fits"))
                .sum::<usize>();
        let mut arena = arena_of(bytes);
        let rx = arena
            .lend_counted_cells_of::<Cell<bool>>(16, 1)
            .expect("the receive pool");
        let tx = arena
            .lend_byte_cells(slot_len, slots)
            .expect("the slot pool");
        let at = arena.lend_byte_cells(0, places).expect("the places");
        LinkTables::pooled(rx, tx, at)
    }

    /// Links of a pool claim a place each when they open, and a slot only for a grant: a slot
    /// given back is the next link's, a link past the places is refused, and a link that asks
    /// while every slot is out gets none. A slot may stay held past its call only while the pool
    /// keeps another free, or when the pool has a slot for every link.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn links_of_a_pool_take_a_slot_for_a_grant_and_may_keep_it_while_one_is_spare() {
        let tables = pooled(3, 2, 8);
        let mut held: std::vec::Vec<TxLender<TxRegion>> = (0..3)
            .map(|_| TxLender::new(tables.claim().expect("a place").1))
            .collect();
        assert!(tables.claim().is_none(), "a fourth link has no place");
        assert_eq!((tables.in_use(), tables.tx_in_use()), (3, 0));
        let a = held[0].acquire(2).expect("a slot for a grant");
        assert_eq!(tables.tx_in_use(), 1);
        assert!(held[0].spare(), "another slot is free");
        let b = held[1].acquire(2).expect("the last slot");
        assert!(!held[1].spare(), "none is free besides");
        assert!(held[2].acquire(2).is_none(), "every slot is out");
        held[0].release(a.slot);
        assert_eq!(tables.tx_in_use(), 1);
        let c = held[2].acquire(2).expect("the slot given back");
        held[1].release(b.slot);
        held[2].release(c.slot);
        assert_eq!(tables.tx_in_use(), 0);
        held.clear();
        assert_eq!(tables.in_use(), 0, "the places are back once the links go");

        let roomy = pooled(2, 2, 8);
        let only = TxLender::new(roomy.claim().expect("a place").1);
        let _slot = only.acquire(2).expect("a slot");
        let other = TxLender::new(roomy.claim().expect("a place").1);
        let _second = other.acquire(2).expect("a slot");
        assert!(
            only.spare() && other.spare(),
            "a slot for every link: each keeps its own"
        );
    }

    /// A link whose slots its session's tables lend refuses a slot once every one is out, which is
    /// what the session counts as a send with no slot, and lends it again once one is back.
    #[test]
    fn a_lent_link_refuses_a_slot_once_every_slot_is_out() {
        let lent = tables(1, 16, 1, 2, 8);
        let (_rx, tx) = lent.claim().expect("the link's buffers");
        let lender = TxLender::new(tx);
        assert!(lender.lends());
        let first = lender.acquire(2).expect("a first slot");
        let second = lender.acquire(2).expect("a second slot");
        let (a, b) = (lender.storage(first.slot), lender.storage(second.slot));
        assert_eq!((a.1, b.1), (8, 8));
        assert_eq!(
            (b.0 as usize).abs_diff(a.0 as usize),
            8,
            "the slots are end to end"
        );
        assert!(lender.acquire(2).is_none(), "every slot is out");
        lender.release(first.slot);
        assert!(lender.acquire(2).is_some(), "a slot back is lent again");
        assert!(
            lender.acquire(8).is_none(),
            "a slot with no byte past its headroom is no slot"
        );
    }

    /// The heap profile's forms read the buffers they hold, whichever the link took.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_links_buffers_are_its_own_or_its_sessions() {
        let lent = tables(1, 16, 1, 2, 8);
        let (rx, tx) = lent.claim().expect("the link's buffers");
        let mut rx = RxBuffer::Lent(rx);
        assert_eq!(rx.capacity(), 16);
        assert_eq!(rx.bytes().map(|bytes| bytes.len()), Some(16));
        assert_eq!(lent.rx_in_use(), 1);
        rx.idle();
        assert_eq!(
            lent.rx_in_use(),
            usize::from(!RxBuffer::<Cell<bool>>::POOLED),
            "a pool's buffer goes back when idle; one of its own stays"
        );
        assert_eq!((tx.slots(), tx.slot_len()), (2, 8));

        let mut own = RxBuffer::<Cell<bool>>::Owned(std::vec![0u8; 4]);
        let none = TxRegion::<Cell<bool>>::heap(0, 0);
        assert_eq!(own.capacity(), 4);
        own.idle();
        assert_eq!(
            own.bytes().map(|bytes| bytes.len()),
            Some(4),
            "its own stays"
        );
        assert!(!none.lends(), "a link of no slots lends nothing");
    }

    /// A link holds the slots its session needs of it whatever its shell asked for, more when
    /// asked for more, each of the batch the shell stated or, stated none, of its receive buffer.
    /// Turned red by a link that holds fewer than `SESSION_TX_SLOTS` (`TxRegion::for_link`
    /// without its `max`), or one whose slots are of its receive buffer when the shell stated
    /// the batch.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_holds_the_slots_its_session_needs_of_the_batch_its_shell_states() {
        for slots in [0, 1] {
            let stated = TxRegion::<Cell<bool>>::for_link(slots, 32, 64);
            assert_eq!(
                (stated.slots(), stated.slot_len()),
                (SESSION_TX_SLOTS, 32),
                "asked for {slots} slots of the batch"
            );
            let unstated = TxRegion::<Cell<bool>>::for_link(slots, 0, 64);
            assert_eq!(
                (unstated.slots(), unstated.slot_len()),
                (SESSION_TX_SLOTS, 64),
                "asked for {slots} slots and no length"
            );
        }
        let more = TxRegion::<Cell<bool>>::for_link(SESSION_TX_SLOTS + 1, 32, 64);
        assert_eq!(
            more.slots(),
            SESSION_TX_SLOTS + 1,
            "more when asked for more"
        );
        let (rx, tx) = heap_link_buffers::<Cell<bool>>(None, 48, 0, 0).expect("allocated");
        assert!(matches!(rx, RxBuffer::Owned(_)));
        assert_eq!((tx.slots(), tx.slot_len()), (SESSION_TX_SLOTS, 48));
    }

    /// A link whose buffers the heap has no room for is refused as a stack with none left to give,
    /// which a dial tries again; with room its buffers are zeroed and as long as asked. Turned red
    /// by buffers allocated with `vec!` or collected, which end the process on the refusal.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_the_heap_has_no_room_for_is_refused_as_exhausted() {
        let refused =
            crate::table_tests::refused(|| heap_link_buffers::<Cell<bool>>(None, 48, 0, 0));
        assert!(matches!(
            refused,
            Err(crate::session_drive::LinkOpenError::Exhausted)
        ));
        let (mut rx, tx) = heap_link_buffers::<Cell<bool>>(None, 48, 0, 0).expect("allocated");
        assert_eq!(
            rx.bytes().map(|bytes| bytes.to_vec()),
            Some(std::vec![0u8; 48])
        );
        assert_eq!((tx.slots(), tx.slot_len()), (SESSION_TX_SLOTS, 48));
        let only = TxRegion::<Cell<bool>>::try_for_link(0, 8, 0).expect("allocated");
        assert_eq!((only.slots(), only.slot_len()), (SESSION_TX_SLOTS, 8));
        assert!(
            crate::table_tests::refused(|| TxRegion::<Cell<bool>>::try_for_link(0, 8, 0)).is_none()
        );
    }

    /// Each source of a link's buffers opens a link where it says: of the tables a session lent
    /// while it lent some, none past them; of the link's own while it lent none; of the link's own
    /// always for the heap's source, whose links hold a store that names no table, of the
    /// stack's shape until a session sizes the source and of the session's batch and slots after,
    /// whatever the stack asks. Turned red by a lent source that allocates past its tables, or a
    /// heap source that claims a table or hands buffers of another length than its size says.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn each_buffer_source_opens_a_link_where_it_says() {
        let lent = Some(tables(1, 16, 1, 2, 8));
        let (rx, _tx) = lent.buffers(48, 0, 0).expect("the tables' buffers");
        assert!(matches!(rx, RxBuffer::Lent(_)), "claimed of the tables");
        assert!(
            matches!(
                lent.buffers(48, 0, 0),
                Err(crate::session_drive::LinkOpenError::Exhausted)
            ),
            "none past the tables, and none allocated"
        );
        let none: Option<LinkTables> = None;
        let (rx, _tx) = none.buffers(48, 0, 0).expect("the link's own");
        assert!(
            matches!(rx, RxBuffer::Owned(_)),
            "CONTROL: lent no tables, a link's buffers are its own"
        );

        let heap = HeapBuffers::default();
        assert!(<HeapBuffers as BufferSource<Cell<bool>>>::tables(&heap).is_none());
        // The heap's links hold a buffer and slots of their own, typed so: no store of a table.
        let (rx, tx): (Vec<u8>, TxRegion) =
            <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&heap, 48, 0, 0)
                .expect("the link's own");
        assert_eq!(rx.len(), 48);
        assert_eq!((tx.slots(), tx.slot_len()), (SESSION_TX_SLOTS, 48));
        assert!(matches!(
            crate::table_tests::refused(|| {
                <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&heap, 48, 0, 0)
            }),
            Err(crate::session_drive::LinkOpenError::Exhausted)
        ));

        // Sized by a session, a link holds its batch and its slots, not the stack's ask.
        let sized = HeapBuffers::sized(32, 1);
        let (rx, tx) = <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&sized, 48, 4, 64)
            .expect("the link's own, of the session's size");
        assert_eq!(rx.len(), 32);
        assert_eq!((tx.slots(), tx.slot_len()), (1, 32));
        assert!(matches!(
            crate::table_tests::refused(|| {
                <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&sized, 48, 4, 64)
            }),
            Err(crate::session_drive::LinkOpenError::Exhausted)
        ));
    }

    /// The source of the lent tables alone opens a link of the tables a session lent and of
    /// nothing else: refused before a session lends any and past the tables once it has, never of
    /// a link's own buffers, its links holding the tables' storage typed so. Turned red by a lent
    /// source that falls back on a link's own buffers.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn the_lent_source_opens_a_link_of_the_tables_alone() {
        let unlent = LentBuffers::<Cell<bool>>::default();
        assert!(unlent.tables().is_none());
        assert!(
            matches!(
                unlent.buffers(48, 0, 0),
                Err(crate::session_drive::LinkOpenError::Exhausted)
            ),
            "lent no tables, a link is refused"
        );
        let lent = LentBuffers::lent(tables(1, 16, 1, 2, 8));
        assert!(lent.tables().is_some());
        let (_rx, _tx): (LinkRx, TxRegion) = lent.buffers(48, 0, 0).expect("the tables' buffers");
        assert!(
            matches!(
                lent.buffers(48, 0, 0),
                Err(crate::session_drive::LinkOpenError::Exhausted)
            ),
            "none past the tables, and none allocated"
        );
    }

    /// Links of the heap bounded by their session's count of outbound slots take one of the count
    /// for a grant, as links of a lent pool take a slot of it: with one slot for three links, the
    /// second link finds none while the first holds it, and may keep none past its call, and finds
    /// it once it is back; each encodes into a slot of its own the whole time. The CONTROL is the
    /// same source unbounded, whose links hold their slots apart. Turned red by a bound read by no
    /// link (`HeapBuffers::buffers` making a region of its own slots), or one whose claim does not count.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "session-unicast-accept"
    ))]
    #[test]
    fn heap_links_bounded_by_their_sessions_slots_take_one_for_a_grant() {
        let mut arena = arena_of(Arena::byte_cells_bytes(0, 1).expect("fits"));
        let count = arena.lend_byte_cells(0, 1).expect("the count of one slot");
        let bounded = HeapBuffers::sized(32, 2).bounded(count, 3);
        assert_eq!(bounded.bound(), Some((1, 3)));
        let open = || {
            <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&bounded, 48, 4, 64)
                .expect("the link's own")
                .1
        };
        let (first, second) = (TxLender::new(open()), TxLender::new(open()));
        assert_eq!(
            (first.slots(), first.slot_len()),
            (1, 32),
            "one slot of its own"
        );
        let held = first.acquire(2).expect("the count's one slot");
        assert!(!first.spare(), "no other slot for the other links");
        assert!(second.acquire(2).is_none(), "the count's slot is out");
        first.release(held.slot);
        assert!(
            second.acquire(2).is_some(),
            "the slot given back is the next link's"
        );

        let apart = HeapBuffers::sized(32, 2);
        assert_eq!(apart.bound(), None);
        let (one, other) = (
            TxLender::new(
                <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&apart, 48, 4, 64)
                    .expect("the link's own")
                    .1,
            ),
            TxLender::new(
                <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&apart, 48, 4, 64)
                    .expect("the link's own")
                    .1,
            ),
        );
        let _held = one.acquire(2).expect("CONTROL: a slot of its own");
        assert!(
            other.acquire(2).is_some(),
            "CONTROL: unbounded, the links hold apart"
        );
    }

    /// Tables whose flags are atomics lend a link storage that moves with the link to another
    /// thread, and what is given back there is claimed again. Turned red by a link's storage
    /// that is of a table of cells whatever the flags of the session's tables are.
    #[cfg(target_has_atomic = "8")]
    #[test]
    fn tables_of_atomic_flags_lend_storage_that_moves_to_another_thread() {
        use core::sync::atomic::AtomicBool;
        fn moves<T: Send>(_: &T) {}
        let bytes = Arena::counted_cells_bytes(16, 1)
            .and_then(|rx| Arena::byte_cells_bytes(16, 1).map(|tx| rx + tx))
            .expect("a test's tables fit the address space");
        let mut arena = arena_of(bytes);
        let rx = arena
            .lend_counted_cells_of::<AtomicBool>(16, 1)
            .expect("the receive table");
        let tx = arena
            .lend_byte_cells_of::<AtomicBool>(16, 1)
            .expect("the outbound table");
        let tables = LinkTables::new(rx, tx, 8);
        let (rx, tx) = tables.claim().expect("the link's storage");
        moves(&rx);
        moves(&tx);
        assert!(tables.claim().is_none(), "the one link's storage is out");
        std::thread::scope(|scope| {
            scope.spawn(move || drop((rx, tx)));
        });
        assert!(
            tables.claim().is_some(),
            "the storage given back on the other thread is claimed again"
        );
    }
}

#[cfg(all(test, feature = "alloc"))]
mod copied_receive_tests {
    use super::{copied_receive, RxDrops};
    use crate::session_drive::SessionDatagramLink;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::{Cell, RefCell};
    use wz_session_core::link::RxFrame;

    /// A link that lends what it was given, oldest first, and counts its lends.
    struct Lending {
        queued: RefCell<Vec<Vec<u8>>>,
        lends: Cell<u32>,
        drops: RxDrops,
    }

    impl SessionDatagramLink for Lending {
        fn service(&self) {}

        fn try_recv(&self) -> Option<RxFrame> {
            copied_receive(self, &self.drops)
        }

        fn take_rx_dropped(&self) -> usize {
            self.drops.take()
        }

        fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
            let mut queued = self.queued.borrow_mut();
            if queued.is_empty() {
                return false;
            }
            let datagram = queued.remove(0);
            self.lends.set(self.lends.get() + 1);
            f(&datagram);
            true
        }
    }

    /// The copying receive is the lending one, copied: each datagram once, in order, through one
    /// lend each, and nothing once none is queued. Turned red by a copy that reads the link
    /// another way than its lend, or keeps the frame it was lent.
    #[test]
    fn a_copied_receive_is_each_lent_datagram_once_and_nothing_once_none_is_queued() {
        let link = Lending {
            queued: RefCell::new(vec![b"first".to_vec(), b"second".to_vec()]),
            lends: Cell::new(0),
            drops: RxDrops::new(),
        };
        let first = link.try_recv().expect("the first datagram");
        assert_eq!(&first.bytes[..], b"first");
        assert!(
            first.src.is_none(),
            "a unicast link's frame names no source"
        );
        let second = link.try_recv().expect("the second datagram");
        assert_eq!(&second.bytes[..], b"second");
        assert!(link.try_recv().is_none(), "nothing is queued");
        assert_eq!(link.lends.get(), 2, "one lend for each datagram");
        assert_eq!(
            link.take_rx_dropped(),
            0,
            "a datagram copied is not dropped"
        );
    }

    /// A datagram the heap has no room to copy is lent once, dropped and counted once, and the next
    /// one is copied when the heap has room again. Turned red by a copy made with `to_vec`, which
    /// ends the process on the refusal, or by the refusal arm of `copied_receive` not counting.
    #[cfg(not(feature = "session-slot"))]
    #[test]
    fn a_datagram_the_heap_has_no_room_to_copy_is_dropped() {
        let link = Lending {
            queued: RefCell::new(vec![b"dropped".to_vec(), b"kept".to_vec()]),
            lends: Cell::new(0),
            drops: RxDrops::new(),
        };
        assert!(crate::table_tests::refused(|| link.try_recv()).is_none());
        assert_eq!(link.lends.get(), 1, "the datagram was lent");
        assert_eq!(link.take_rx_dropped(), 1, "the dropped datagram is counted");
        assert_eq!(link.take_rx_dropped(), 0, "a take empties the count");
        let kept = link.try_recv().expect("the next datagram");
        assert_eq!(&kept.bytes[..], b"kept");
        assert_eq!(
            link.take_rx_dropped(),
            0,
            "the copied datagram is not counted"
        );
    }
}
