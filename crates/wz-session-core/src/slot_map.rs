// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A fixed-capacity slot map: the table every row of the session's one table set lies in
//! (`docs/c-abi-l3-tables.md`, section 3).
//!
//! # Handles
//!
//! A row is named by a [`Handle`]: its slot's index, counted from one so the index part is never
//! zero and an `Option<Handle<K>>` costs nothing, and the generation the slot was at when the row
//! was taken. A slot's generation moves when its row leaves it, so a handle kept past its row names
//! nothing rather than the slot's next row. `K` is a marker of the table, so a handle of one table
//! is not accepted by another (`docs/c-abi-architecture.md`, P10).
//!
//! # Pins
//!
//! A row whose callback is being called is pinned ([`SlotsMut::pin`]). Removing a pinned row
//! retires it: it leaves every lookup and iteration at once, keeps its slot and its generation, and
//! is handed back by the last [`SlotsMut::unpin`], so whatever it owns is dropped after the last
//! call of it has returned (P11). A row its peers are told is pinned besides as it goes, until each
//! of them took its retraction, which is read off the row in its slot until then
//! (`session_tables::told`), so a table whose rows wait on their peers is full to the next row as
//! any table at its bound is.
//!
//! # One untyped core
//!
//! The free list, the generations, the pins and the bound are kept in each slot's metadata and
//! decided by one core that knows nothing of the rows' type, compiled once for every table
//! (P5). The metadata leads the slot's cell where a set lends the table its rows, so a table's first
//! row writes one place of the set's block, and is a column of its own elsewhere; the core reads
//! either by where the first lies and how far apart they are. A cell ([`RowCell`]) is what a slot
//! keeps whatever row it holds and the slot's `Option<T>`, whose rows the core finds by place and stride
//! alone ([`RawSlots`]): taking a slot, finding a row and removing one are bodies of no type, which
//! a caller that names a table by a value and not by a type reaches every table through, and what
//! is typed is the cast of a place to its row and the growing of the columns. The columns are the
//! storage policy's ([`SlotColumns`]): sequences fixed on the static policy, growable on the heap
//! one, where `N` is advisory as it is for every table of that policy and the bound is the one
//! [`SlotMap::limit_to`] sets, or [`MAX_SLOTS`]; on the lent and the region policies the table
//! keeps its count and its slots' span, and its set lends it its rows for each operation. A
//! table at its bound refuses an insert and hands the value back; nothing grows past it (P3).
//!
//! # Lends
//!
//! Every operation reaches the rows through a lend of the table made once for it
//! ([`SlotMap::lend_ref`], [`SlotMap::lend`]): where the columns lie, apart from the policy, so
//! the bodies over the rows are one for every policy. A row is never reached through a reference
//! to the table, so a row read in place stays valid while the table is borrowed again.
//!
//! [`Handle`]: crate::slot_map::Handle
//! [`SlotsMut::pin`]: crate::slot_map::SlotsMut::pin
//! [`SlotsMut::unpin`]: crate::slot_map::SlotsMut::unpin
//! [`SlotColumns`]: crate::slot_map::SlotColumns
//! [`SlotMap::lend_ref`]: crate::slot_map::SlotMap::lend_ref
//! [`SlotMap::lend`]: crate::slot_map::SlotMap::lend
//! [`SlotMap::limit_to`]: crate::slot_map::SlotMap::limit_to
//! [`MAX_SLOTS`]: crate::slot_map::MAX_SLOTS
//! [`RawSlots`]: crate::slot_map::RawSlots

use core::fmt;
use core::marker::PhantomData;
use core::num::{NonZeroU16, NonZeroU32};

use crate::bounded::{
    drop_row, set_column, Arena, BoundedVec, CapacityFull, Described, LendRefused, Profile,
    SeqPlace, SeqsGrow, SetHandle, Span, Storage, ZeroEmpty, ZeroSeqs, ARENA_ALIGN,
};
use core::mem::MaybeUninit;
use core::ptr::NonNull;
#[cfg(wz_rows_late)]
use wz_heap::late_commit::LateRows;

/// The most rows a slot map holds: a slot's index is a `u16` counted from one.
pub const MAX_SLOTS: usize = u16::MAX as usize;

/// No slot: the end of the free list. A link names a slot counted from one, as a handle does, so
/// a table of all zero bytes has an empty free list.
const NIL: u16 = 0;

/// The link that names the slot at `at`: its place counted from one. Every place is under
/// [`MAX_SLOTS`], so the link fits.
fn link(at: usize) -> u16 {
    u16::try_from(at.wrapping_add(1)).unwrap_or(NIL)
}

/// The place `link` names, or `None` for [`NIL`].
fn linked(link: u16) -> Option<usize> {
    usize::from(link).checked_sub(1)
}

/// The word of the handle that names the row at `at` taken at `generation` ([`Handle::to_bits`]);
/// `None` past [`MAX_SLOTS`]. One body for every kind of handle: its bound checks were a copy at
/// each walk and insert that makes a handle.
#[inline(never)]
fn word_at(at: usize, generation: u16) -> Option<NonZeroU32> {
    word_of(at, generation)
}

/// The work of [`word_at`], held in the one walk every table shares ([`next_row`]): a call there
/// keeps the walk's places in registers its callee saves, so each step, the one past a table's last
/// row among them, began by saving them and ended by restoring them.
#[inline(always)]
fn word_of(at: usize, generation: u16) -> Option<NonZeroU32> {
    let index = NonZeroU16::new(u16::try_from(at.checked_add(1)?).ok()?)?;
    Some(NonZeroU32::from(index) | u32::from(generation).wrapping_shl(16))
}

/// A row of a slot map whose kind is `K`, for as long as the row is in it. One word, so a body
/// that takes a handle takes it in one register: the row's index, one past its place, in the low
/// half, which is never zero, and its generation in the high half.
#[repr(transparent)]
pub struct Handle<K> {
    bits: NonZeroU32,
    kind: PhantomData<fn() -> K>,
}

impl<K> Handle<K> {
    /// The handle whose word is `bits`, the word of a handle.
    #[inline(always)]
    fn of(bits: NonZeroU32) -> Self {
        Self {
            bits,
            kind: PhantomData,
        }
    }

    /// The handle of the row at `at`, taken at `generation`; `None` past [`MAX_SLOTS`].
    pub(crate) fn at(at: usize, generation: u16) -> Option<Self> {
        word_at(at, generation).map(Self::of)
    }

    /// [`Self::at`] as the walk every table shares ([`next_row`]) and the body that adds a slot make
    /// it, with no call.
    #[inline(always)]
    fn in_walk(at: usize, generation: u16) -> Option<Self> {
        word_of(at, generation).map(Self::of)
    }

    /// The place of the row in its table.
    pub(crate) fn place(self) -> usize {
        // The low half is never zero; were it, the place would be one no table has.
        (self.bits.get() as u16 as usize).wrapping_sub(1)
    }

    /// The generation of the row: a row that takes its slot again is of another.
    pub(crate) fn generation(self) -> u16 {
        self.bits.get().wrapping_shr(16) as u16
    }

    /// The handle as the word a port names its row by ([`Self::to_bits`], widened): what a get's
    /// key of cancellation or a key listener's id is.
    pub fn to_word(self) -> u64 {
        u64::from(self.bits.get())
    }

    /// The handle as one word, for a C handle to keep: the index in the low half, the generation
    /// in the high half. Never zero.
    pub fn to_bits(self) -> NonZeroU32 {
        self.bits
    }

    /// The handle a word of [`Self::to_bits`] holds; `None` for a word whose index half is zero,
    /// which no handle writes.
    pub fn from_bits(bits: NonZeroU32) -> Option<Self> {
        (bits.get() as u16 != 0).then(|| Self::of(bits))
    }

    /// The handle apart from its table's kind: what the bodies every table shares name a row by
    /// ([`RawSlots`]).
    pub fn erase(self) -> RawHandle {
        self.tag()
    }

    /// The same row named as a row of the table whose kind is `J`: for a table's own typed face,
    /// which hands back as its own the handle its untyped core answered.
    pub(crate) fn tag<J>(self) -> Handle<J> {
        Handle::of(self.bits)
    }
}

/// A handle apart from its table's kind ([`Handle::erase`]).
pub type RawHandle = Handle<()>;

impl<K> Clone for Handle<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for Handle<K> {}

impl<K> PartialEq for Handle<K> {
    fn eq(&self, other: &Self) -> bool {
        self.bits == other.bits
    }
}

impl<K> Eq for Handle<K> {}

impl<K> fmt::Debug for Handle<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = self.bits.get();
        write!(f, "Handle({}@{})", word as u16, self.generation())
    }
}

/// A table's slots apart from its rows: how many it holds and where its live rows lie, read with
/// one body for every table whatever its rows are ([`SlotsRef::slots`]). A row is named by the bits
/// of its handle ([`Handle::to_bits`]), so a caller that reads tables of several kinds in one
/// order names a row of any of them by one value.
#[derive(Clone, Copy, Debug)]
pub struct Slots<'a> {
    marks: Marks<'a>,
    held: u16,
}

impl Slots<'_> {
    /// The slots of a table a build keeps none of: no row.
    pub const NONE: Slots<'static> = Slots {
        marks: Marks::NONE,
        held: 0,
    };

    /// How many slots hold a row, retired rows among them, as [`SlotMap::len`] counts them.
    pub fn len(self) -> usize {
        usize::from(self.held)
    }

    /// Whether no slot holds a row.
    pub fn is_empty(self) -> bool {
        self.held == 0
    }

    /// The rank among the live rows, in slot order, of the live row `row` names, `row` the bits
    /// of its handle: [`SlotsRef::rank_of`] of it. `None` when it names none.
    pub fn rank_of(self, row: NonZeroU32) -> Option<usize> {
        let handle = Handle::<()>::from_bits(row)?;
        let at = Core::find(self.marks, handle, false)?;
        Some(Core::rank(self.marks, at))
    }

    /// Whether a slot holds the row `row` names, `row` the bits of its handle, live or retired
    /// while it is pinned: [`SlotsRef::holds_slot`] of it.
    pub fn holds(self, row: NonZeroU32) -> bool {
        Handle::<()>::from_bits(row)
            .is_some_and(|handle| Core::find(self.marks, handle, true).is_some())
    }

    /// The bits of the handle of the live row at `rank` in slot order: the row
    /// [`SlotsRef::nth_live`] finds.
    pub fn nth_live(self, rank: usize) -> Option<NonZeroU32> {
        let (at, generation) = Core::nth_live(self.marks, rank)?;
        Handle::<()>::at(at, generation).map(Handle::to_bits)
    }

    /// The whole generation of the live row in the slot at `place`, of which a handle names the
    /// low half; `None` for a slot that holds none.
    pub fn live_generation(self, place: usize) -> Option<u32> {
        let slot = self.marks.get(place)?;
        (slot.state == State::LIVE).then_some(slot.generation)
    }

    /// The whole generation of the retired row in the slot at `place`, held there by a pin:
    /// [`Self::live_generation`] of a row removed while pinned.
    pub fn retired_generation(self, place: usize) -> Option<u32> {
        let slot = self.marks.get(place)?;
        (slot.state == State::RETIRED).then_some(slot.generation)
    }
}

/// A row pinned by a call of what it owns: handed back to [`SlotsMut::unpin`] when the call has
/// returned. Not copied, so each pin is given back once.
#[must_use = "a pinned row stays in its slot until it is unpinned"]
pub struct Pinned<K> {
    handle: Handle<K>,
}

impl<K> Pinned<K> {
    /// The row pinned.
    pub fn handle(&self) -> Handle<K> {
        self.handle
    }
}

impl<K> fmt::Debug for Pinned<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Pinned").field(&self.handle).finish()
    }
}

/// What removing a row did.
#[derive(Debug, PartialEq, Eq)]
pub enum Removal<T> {
    /// The row left its slot and is handed back, for the caller to drop where it chooses.
    Taken(T),
    /// The row is pinned: it is retired, gone from every lookup, and the last
    /// [`SlotsMut::unpin`] hands it back.
    AfterCalls,
}

impl<T> Removal<T> {
    /// The row, when it was handed back now.
    pub fn taken(self) -> Option<T> {
        match self {
            Self::Taken(row) => Some(row),
            Self::AfterCalls => None,
        }
    }

    /// What `part` keeps of the row handed back now, the rest let go of here: what a caller
    /// whose rows hold values it may let go of only under its lock (a key of an arena that lock
    /// guards) keeps of a row to drop after the lock. A row pinned is no row yet.
    pub fn map<U>(self, part: impl FnOnce(T) -> U) -> Removal<U> {
        match self {
            Self::Taken(row) => Removal::Taken(part(row)),
            Self::AfterCalls => Removal::AfterCalls,
        }
    }
}

/// What discarding a row did ([`SlotsMut::discard`], [`Entry::discard`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discarded {
    /// The row was dropped where it lay, and its slot is free.
    Now,
    /// The row is pinned: it is retired, gone from every lookup, and the last
    /// [`SlotsMut::unpin`] hands it back, as it hands back a row [`SlotsMut::remove`] retired.
    AfterCalls,
}

/// What a slot holds. A byte and not an enum: in a held slot of a [`ChainSlots`], which no handle and no
/// walk over slots reads, it is its owner's to note in ([`ChainedMark::note`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct State(u8);

impl State {
    /// No row: the slot is on the free list.
    const FREE: Self = Self(0);
    /// A row the table names.
    const LIVE: Self = Self(1);
    /// A row removed while pinned, kept until its last pin is given back.
    const RETIRED: Self = Self(2);
    /// No row, and off the free list until the table has no other slot to give: freed at the last
    /// generation a handle's half names apart from those the slot served since it was put there
    /// ([`Core::next_generation`], [`Core::revive`]).
    const SPENT: Self = Self(3);

    /// The state a walk looks for: a retired row's, or a live one's.
    fn walked(retired: bool) -> Self {
        if retired {
            Self::RETIRED
        } else {
            Self::LIVE
        }
    }
}

/// One slot's metadata, which the core reads and changes with no word of the slot's row.
#[derive(Clone, Copy, Debug)]
struct Meta {
    /// Counted in 32 bits from its table's floor; a handle names the low half ([`Self::named`]),
    /// so the slot serves no more of them than that half tells apart before every other slot of
    /// the table did ([`Core::next_generation`]).
    /// The table of a [`ChainSlots`] counts none: there it is the floor, zero, of a free slot, and
    /// of a held one the word [`ChainedMark`] reads and writes, which nothing else does.
    generation: u32,
    /// One word for two uses that never meet: the link of the next free slot ([`link`]) or
    /// [`NIL`] while the slot is free, or the next row of its chain while a chain holds it
    /// ([`ChainLinks::next`]), which pins no row; the count of pins while a table's row is in it.
    /// One word keeps the slot at 8 bytes with its generation at 32 bits.
    link: u16,
    state: State,
    /// What a chain's owner marks a held row with ([`ChainedMark::mark`]): zero in every other slot,
    /// a table's whose rows handles name among them. It lies in the byte the state leaves of the 8.
    mark: u8,
}

const _: () = assert!(core::mem::size_of::<Meta>() == 8);

impl Meta {
    /// A slot added after every slot there was, holding no row until it is taken from the free
    /// list it is put on ([`Core::adopt`]).
    const FREED: Self = Self {
        generation: 0,
        link: NIL,
        state: State::FREE,
        mark: 0,
    };

    /// A slot added after every slot there was at `floor`, held for a row, with no pins.
    const fn taken_at(floor: u32) -> Self {
        Self {
            generation: floor,
            link: 0,
            state: State::LIVE,
            mark: 0,
        }
    }

    /// The generation as a handle names it: its low half.
    #[inline(always)]
    fn named(&self) -> u16 {
        self.generation as u16
    }

    /// Take the live row out of every lookup: whether its slot is to be freed now, as no pin holds
    /// it; retired otherwise.
    #[inline(always)]
    fn retires(&mut self) -> bool {
        let now = self.link == 0;
        if !now {
            self.state = State::RETIRED;
        }
        now
    }

    /// Whether this is the slot of the live row `handle` names, or with `retired_too` of a retired
    /// one, the slot found at the handle's place.
    #[inline(always)]
    fn holds(&self, handle: RawHandle, retired_too: bool) -> bool {
        self.named() == handle.generation()
            && (self.state == State::LIVE || (retired_too && self.state == State::RETIRED))
    }
}

/// The metadata of a slot a chain holds, as a chain's row reads it: the next row and the run, in the
/// words that hold a slot map's pins and generation. Made for a held slot of a [`ChainSlots`] alone
/// ([`ChainLinks`]), whose slots no handle names and no pin holds, so no word is read as both.
struct ChainedMark<'m>(&'m mut Meta);

impl ChainedMark<'_> {
    /// The place of the next row of the chain, if any.
    fn next(&self) -> Option<u16> {
        // Below `MAX_CHAIN_SLOTS`, a `u16`.
        linked(self.0.link).map(|next| next as u16)
    }

    /// Make `next` the next row of the chain, or end the chain here.
    fn set_next(&mut self, next: Option<u16>) {
        self.0.link = next.map_or(NIL, |next| link(usize::from(next)));
    }

    /// The run the chain's owner noted here, none as the slot is taken.
    fn run(&self) -> u16 {
        // Written by `set_run` alone, a `u16`, and zero in a slot taken.
        self.0.generation as u16
    }

    /// Note `run` here.
    fn set_run(&mut self, run: u16) {
        self.0.generation = u32::from(run);
    }

    /// The row this one names on `side`, in a table whose rows hang in a tree and spend on two such
    /// rows the word a run is noted in: its place plus one in the half of the side, none as the slot is
    /// taken.
    fn kid(&self, side: Side) -> Option<u16> {
        // Half of the word, a `u16`.
        ((self.0.generation >> side.shift()) as u16).checked_sub(1)
    }

    /// Have this row name `kid` on `side`.
    fn set_kid(&mut self, side: Side, kid: u16) {
        let kept = self.0.generation & !(u32::from(u16::MAX) << side.shift());
        self.0.generation = kept | Self::named_on(side, kid);
    }

    /// Have this row name `kid` on `side` and `other` on the other one.
    fn set_kids(&mut self, side: Side, kid: u16, other: u16) {
        self.0.generation = Self::named_on(side, kid) | Self::named_on(side.other(), other);
    }

    /// What names `kid` in the half of the word `side` has.
    fn named_on(side: Side, kid: u16) -> u32 {
        // A place is below `MAX_CHAIN_SLOTS`.
        u32::from(kid.wrapping_add(1)) << side.shift()
    }

    /// The mark the chain's owner set on the row, zero as the slot is taken.
    fn mark(&self) -> u8 {
        self.0.mark
    }

    /// Mark the row.
    fn set_mark(&mut self, mark: u8) {
        self.0.mark = mark;
    }

    /// What the chain's owner noted in the byte that says of any other slot what it holds
    /// ([`State`]): nothing of its own before it is set.
    fn note(&self) -> u8 {
        self.0.state.0
    }

    /// Note `note` there.
    fn set_note(&mut self, note: u8) {
        self.0.state = State(note);
    }
}

/// The slots made of a [`ChainSlots`], each found by its place: where the first lies and the bytes to
/// the next, which stand for as long as the table does. A walk over a chain holds the two beside each
/// other, so no step of it reads the table's head again.
///
/// The one rule for whoever reads by it: each place it is handed is of a slot made and held, as that
/// of every row a chain holds is, so no step asks whether it is one. A slot added after it was
/// answered is read by a later one.
#[derive(Clone, Copy)]
pub(crate) struct ChainLinks {
    first: NonNull<u8>,
    step: isize,
    #[cfg(debug_assertions)]
    made: u16,
}

impl ChainLinks {
    /// Where the slot at `at` lies.
    #[inline(always)]
    fn slot(self, at: u16) -> NonNull<u8> {
        #[cfg(debug_assertions)]
        assert!(at < self.made, "a chain's row is a slot made");
        // SAFETY: a slot made (the type's rule), which lies in the block its table's slots do.
        unsafe { self.first.offset((at as isize).wrapping_mul(self.step)) }
    }

    /// The metadata of the slot at `at`, as its chain's row.
    #[inline(always)]
    fn held(&self, at: u16) -> ChainedMark<'_> {
        // SAFETY: a slot starts with its metadata, aligned for it and written as the slot was made; the
        // one thread that reaches the table reaches it by this alone until the borrow ends, which is
        // before any call that reads another.
        ChainedMark(unsafe { self.slot(at).cast::<Meta>().as_mut() })
    }

    /// The place of the row at `at`: past the slot's metadata.
    #[inline(always)]
    pub(crate) fn row(self, at: u16) -> NonNull<u8> {
        // SAFETY: a slot is its metadata and then its row.
        unsafe { self.slot(at).add(MARK_BYTES) }
    }

    /// The row after the one at `at` in its chain, if any.
    pub(crate) fn next(self, at: u16) -> Option<u16> {
        self.held(at).next()
    }

    /// Have the row at `at` link to `next`, or end its chain there.
    pub(crate) fn set_next(self, at: u16, next: Option<u16>) {
        self.held(at).set_next(next);
    }

    /// The run noted at the row at `at`: none in a slot just taken.
    pub(crate) fn run(self, at: u16) -> u16 {
        self.held(at).run()
    }

    /// Note `run` at the row at `at`, for as long as the row is held or until another is noted.
    pub(crate) fn set_run(self, at: u16, run: u16) {
        self.held(at).set_run(run);
    }

    /// The row the one at `at` names on `side` ([`ChainedMark::kid`]), none in a slot just taken.
    pub(crate) fn kid(self, at: u16, side: Side) -> Option<u16> {
        self.held(at).kid(side)
    }

    /// Have the row at `at` name `kid` on `side`.
    pub(crate) fn set_kid(self, at: u16, side: Side, kid: u16) {
        self.held(at).set_kid(side, kid);
    }

    /// Have the row at `at` name `kid` on `side` and `other` on the other one.
    pub(crate) fn set_kids(self, at: u16, side: Side, kid: u16, other: u16) {
        self.held(at).set_kids(side, kid, other);
    }

    /// The mark of the row at `at`: zero in a slot just taken.
    pub(crate) fn mark(self, at: u16) -> u8 {
        self.held(at).mark()
    }

    /// Mark the row at `at`.
    pub(crate) fn set_mark(self, at: u16, mark: u8) {
        self.held(at).set_mark(mark);
    }

    /// The byte noted at the row at `at` ([`ChainedMark::note`]).
    pub(crate) fn note(self, at: u16) -> u8 {
        self.held(at).note()
    }

    /// Note a byte at the row at `at`.
    pub(crate) fn set_note(self, at: u16, note: u8) {
        self.held(at).set_note(note);
    }

    /// Have the row at `heir` be marked and name the rows the one at `at` is and does.
    pub(crate) fn note_as(self, heir: u16, at: u16) {
        let noted = {
            let row = self.held(at);
            (row.0.mark, row.0.generation)
        };
        let row = self.held(heir);
        (row.0.mark, row.0.generation) = noted;
    }
}

/// A side of a row that names another on each ([`ChainLinks::kid`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    /// The half of the row's word a run is noted in.
    Low,
    High,
}

impl Side {
    /// The other one.
    pub(crate) const fn other(self) -> Self {
        match self {
            Self::Low => Self::High,
            Self::High => Self::Low,
        }
    }

    const fn shift(self) -> u32 {
        match self {
            Self::Low => 0,
            Self::High => u16::BITS,
        }
    }
}

/// The bytes of a slot's metadata, which lead the slot's cell where a table's set lends it its
/// rows ([`InSlot`]).
pub(crate) const MARK_BYTES: usize = core::mem::size_of::<Meta>();

/// The bytes of a slot whose metadata leads its cell of `cell` bytes ([`MarkedCell`]).
pub(crate) const fn slot_stride(cell: usize) -> usize {
    let unaligned = core::mem::align_of::<Meta>().wrapping_sub(1);
    cell.saturating_add(MARK_BYTES).saturating_add(unaligned) & !unaligned
}

/// A slot of a table whose set lends it its rows: the slot's metadata and then its cell, so the
/// first row a table takes writes one place of the block the set's rows lie in.
#[repr(C)]
struct MarkedCell<C> {
    mark: Meta,
    cell: C,
}

/// Where the metadata of the slots a table made lies: the first slot's, and the bytes from one
/// slot's to the next's. A column of its own is one `Meta` after another (`Self::column`); a
/// table whose set lends it its rows has each lead its row ([`InSlot`]). So the core's bodies read
/// either by the one way of finding a slot (`Self::place`).
#[derive(Clone, Copy, Debug)]
pub struct MarksAt {
    first: NonNull<u8>,
    /// The bytes from one slot to the next, below zero where they lie down from the first
    /// ([`SpanCols::step`]).
    step: i32,
    slots: u16,
}

impl MarksAt {
    /// The metadata of no slot.
    const NONE: Self = Self {
        first: NonNull::dangling(),
        step: 0,
        slots: 0,
    };

    /// The metadata of `slots` slots one after another from `first`.
    fn column(first: NonNull<Meta>, slots: usize) -> Self {
        Self {
            first: first.cast(),
            // At most `MAX_SLOTS`, a `u16`.
            slots: slots as u16,
            step: MARK_BYTES as i32,
        }
    }

    /// The slots made.
    fn len(self) -> usize {
        usize::from(self.slots)
    }

    /// The place of the metadata of the slot at `at`.
    ///
    /// # Safety
    /// `at` is a slot made.
    #[inline(always)]
    unsafe fn place(self, at: usize) -> NonNull<u8> {
        // SAFETY: the caller's: the slot lies in the block its table's slots do.
        unsafe {
            self.first
                .offset((at as isize).wrapping_mul(self.step as isize))
        }
    }
}

/// The metadata of a table's slots, to read ([`MarksAt`]).
#[derive(Clone, Copy, Debug)]
struct Marks<'a> {
    at: MarksAt,
    life: PhantomData<&'a Meta>,
}

// SAFETY: a `Marks` hands out only `&Meta`, plain words, as a `&[Meta]` does.
unsafe impl Send for Marks<'_> {}
// SAFETY: as `Send`.
unsafe impl Sync for Marks<'_> {}

impl<'a> Marks<'a> {
    /// The metadata of no slot.
    const NONE: Self = Self {
        at: MarksAt::NONE,
        life: PhantomData,
    };

    /// The metadata at `at`.
    ///
    /// # Safety
    /// Every slot of `at` holds a `Meta`, which nothing writes during `'a`.
    unsafe fn over(at: MarksAt) -> Self {
        Self {
            at,
            life: PhantomData,
        }
    }

    /// The metadata of the slot at `at`, or `None` past the slots made.
    #[inline(always)]
    fn get(self, at: usize) -> Option<&'a Meta> {
        // SAFETY: a slot made, whose metadata nothing writes during `'a` (`Self::over`).
        (at < self.at.len()).then(|| unsafe { self.at.place(at).cast::<Meta>().as_ref() })
    }
}

/// The metadata of a table's slots, to change ([`MarksAt`]).
#[derive(Debug)]
struct MarksMut<'a> {
    at: MarksAt,
    life: PhantomData<&'a mut Meta>,
}

impl<'a> MarksMut<'a> {
    /// The metadata at `at`.
    ///
    /// # Safety
    /// Every slot of `at` holds a `Meta`, which nothing else reads or writes during `'a`.
    unsafe fn over(at: MarksAt) -> Self {
        Self {
            at,
            life: PhantomData,
        }
    }

    /// These again, for a call that ends before the next use of them.
    fn reborrow(&mut self) -> MarksMut<'_> {
        MarksMut {
            at: self.at,
            life: PhantomData,
        }
    }

    /// These, to read.
    fn read(&self) -> Marks<'_> {
        Marks {
            at: self.at,
            life: PhantomData,
        }
    }

    /// These, to read for all they are lent.
    fn into_read(self) -> Marks<'a> {
        Marks {
            at: self.at,
            life: PhantomData,
        }
    }

    /// The metadata of the slot at `at`, to change, or `None` past the slots made.
    #[inline(always)]
    fn get_mut(&mut self, at: usize) -> Option<&mut Meta> {
        // SAFETY: a slot made, whose metadata this alone reaches (`Self::over`), borrowed as the
        // answer is.
        (at < self.at.len()).then(|| unsafe { self.at.place(at).cast::<Meta>().as_mut() })
    }
}

/// What retiring a row did.
enum Retired {
    /// The slot at this place is free again: its row leaves now.
    Now(usize),
    /// The row is pinned and stays until its last pin is given back.
    Deferred,
}

/// What giving back a pin did.
enum Unpinned {
    /// The row is still in its slot.
    Held,
    /// The row was retired and this was its last pin: the slot at this place is free again.
    Freed(usize),
}

/// The free list, the bound and the count of a slot map: everything that does not depend on the
/// rows' type.
#[derive(Debug)]
struct Core {
    /// The link of the first free slot ([`link`]), or [`NIL`]: the slot freed longest ago, so a
    /// slot is taken again after every other free one, and the slots wear evenly toward their
    /// last generation.
    free: u16,
    /// The link of the last free slot, which a freed slot is linked after, or [`NIL`].
    last: u16,
    /// The slots that hold a row, retired ones among them.
    held: u16,
    /// The most slots that may hold a row at once, its bits inverted: zero is no bound but the
    /// columns' own room, so a table of all zero bytes is bound by the rows it was placed.
    unlimit: u16,
    /// The generation every slot is added at ([`SlotMap::seed_generations`]): a table seeded at
    /// the floor its session's place left numbers every row past those of the sessions before it
    /// there, and a slot is spent each time a handle's half comes round to it.
    floor: u32,
    /// The highest generation any slot reached, from which the next session's floor is read
    /// ([`SlotMap::generation_high`]).
    high: u32,
}

// SAFETY: a core of zero bytes has no free slot, holds none and is bound only by its columns.
unsafe impl crate::bounded::ZeroEmpty for Core {}

impl Core {
    /// A core of no rows, holding at most `rows`.
    fn new(rows: usize) -> Self {
        let mut core = Self {
            free: NIL,
            last: NIL,
            held: 0,
            unlimit: 0,
            floor: 0,
            high: 0,
        };
        core.limit_to(rows);
        core
    }

    /// Hold at most `rows` slots from here on.
    fn limit_to(&mut self, rows: usize) {
        self.unlimit = !u16::try_from(rows.min(MAX_SLOTS)).unwrap_or(u16::MAX);
    }

    /// The most slots that may hold a row at once.
    fn limit(&self) -> u16 {
        !self.unlimit
    }

    /// A free slot, made live for a row: its place and generation. `None`, nothing taken, when the
    /// table is at its bound or no slot is free; a slot is added free by the table's typed face,
    /// which alone knows its columns ([`SlotMap::raw_for_insert`]).
    ///
    /// Held in the one body that takes a slot for every table whose rows handles name
    /// ([`RawSlots::take`]), and in the one that takes a chain's ([`ChainSlots::take`]).
    fn take_free(&mut self, mut meta: MarksMut<'_>) -> Option<(usize, u16)> {
        if self.held >= self.limit() {
            return None;
        }
        let at = linked(self.free)?;
        let slot = meta.get_mut(at)?;
        self.free = slot.link;
        if self.free == NIL {
            self.last = NIL;
        }
        // No pins.
        slot.link = 0;
        slot.state = State::LIVE;
        self.held = self.held.saturating_add(1);
        Some((at, slot.named()))
    }

    /// Put the slot at `at`, just added after every slot there was, on the free list, at the
    /// table's floor: no row of the table's session was taken at that place before.
    fn adopt(&mut self, mut meta: MarksMut<'_>, at: usize) {
        let Some(slot) = meta.get_mut(at) else {
            return;
        };
        slot.generation = self.floor;
        slot.state = State::FREE;
        slot.link = NIL;
        self.link_free(meta, at);
    }

    /// Put the free slot at `at`, which links to none, last on the free list.
    fn link_free(&mut self, mut meta: MarksMut<'_>, at: usize) {
        let named = link(at);
        match linked(self.last).and_then(|last| meta.get_mut(last)) {
            Some(last) => last.link = named,
            None => self.free = named,
        }
        self.last = named;
    }

    /// The place of the live row `handle` names, or with `retired_too` of a retired one.
    #[inline(never)]
    fn find(meta: Marks<'_>, handle: RawHandle, retired_too: bool) -> Option<usize> {
        #[cfg(test)]
        finds::one();
        let place = handle.place();
        meta.get(place)?.holds(handle, retired_too).then_some(place)
    }

    /// [`Self::find`]'s slot, to change: a change of the slot a handle names finds it once.
    #[inline(always)]
    fn find_slot<'m>(
        meta: &'m mut MarksMut<'_>,
        handle: RawHandle,
        retired_too: bool,
    ) -> Option<&'m mut Meta> {
        #[cfg(test)]
        finds::one();
        meta.get_mut(handle.place())
            .filter(|slot| slot.holds(handle, retired_too))
    }

    /// Put the slot at `at` back on the free list, last, at its next generation; where it has
    /// none ([`Self::next_generation`]) the slot is spent instead, and the table gives its others,
    /// and those it may add, before it ([`Self::revive`]).
    ///
    /// Out of line: a slot taken and let go of unwritten ([`Vacant`]) frees it at each insert's
    /// caller, which carried this body again where one call does.
    #[inline(never)]
    fn free(&mut self, mut meta: MarksMut<'_>, at: usize) {
        if meta.get_mut(at).is_some_and(|slot| self.vacate(slot)) {
            self.link_free(meta, at);
        }
    }

    /// Put the held slot at `at` of a chain table back on the free list, last, at the generation it
    /// has: no handle names a chain's row, so none can name a later one, and a slot that counted
    /// its rows would be spent by a peer that fills and empties its table for long enough.
    fn give_back(&mut self, mut meta: MarksMut<'_>, at: usize) {
        let Some(slot) = meta.get_mut(at) else {
            return;
        };
        // A free slot is at its table's floor, and marked with nothing.
        let mut row = ChainedMark(slot);
        row.set_run(0);
        row.set_mark(0);
        slot.link = NIL;
        slot.state = State::FREE;
        self.held = self.held.saturating_sub(1);
        self.link_free(meta, at);
    }

    /// The step of [`Self::free`] in the slot itself, found: whether it goes on the free list, a
    /// slot spent being on none.
    #[inline(always)]
    fn vacate(&mut self, slot: &mut Meta) -> bool {
        // No pins.
        slot.link = 0;
        self.held = self.held.saturating_sub(1);
        let Some(next) = self.next_generation(slot.generation) else {
            slot.state = State::SPENT;
            return false;
        };
        slot.generation = next;
        self.high = self.high.max(next);
        slot.state = State::FREE;
        slot.link = NIL;
        true
    }

    /// The generation a slot freed at `generation` is taken at next: `None` where a handle's half
    /// of it comes round to the table's floor, so a handle kept past its row, by its 16 bits
    /// alone, names no later row of the slot while the table has another slot to give; and where
    /// the 32 bits are spent.
    fn next_generation(&self, generation: u32) -> Option<u32> {
        generation
            .checked_add(1)
            .filter(|next| next.wrapping_sub(self.floor) as u16 != 0)
    }

    /// Put every slot spent back on the free list, each at its next generation, for a table under
    /// its bound that has no slot free and none to add: whether one is free now.
    ///
    /// A table that left them off for good refused every insert once each of its slots had served
    /// 65536 rows, a row gone by each time, for as long as its session stood. A handle kept past
    /// its row is told from every row after it until then, and from then on through the 65535 the
    /// slot takes next; a word of the whole generation names one row throughout. A slot at the end
    /// of its 32 bits stays spent.
    #[cold]
    #[inline(never)]
    fn revive(&mut self, mut meta: MarksMut<'_>) -> bool {
        // With none free, the slots made that hold no row are the ones spent.
        if self.held >= self.limit() || usize::from(self.held) >= meta.at.len() {
            return false;
        }
        for at in 0..meta.at.len() {
            let Some(slot) = meta.get_mut(at).filter(|slot| slot.state == State::SPENT) else {
                continue;
            };
            let Some(next) = slot.generation.checked_add(1) else {
                continue;
            };
            slot.generation = next;
            slot.state = State::FREE;
            slot.link = NIL;
            self.high = self.high.max(next);
            self.link_free(meta.reborrow(), at);
        }
        self.free != NIL
    }

    /// Remove the live row at `at`, found already: freed now, or retired while pinned.
    fn retire_at(&mut self, meta: MarksMut<'_>, at: usize) -> Option<Retired> {
        self.retire_named(meta, at, None)
    }

    /// [`Self::retire_at`] of the live row `handle` names; `None` when it names none.
    fn retire(&mut self, meta: MarksMut<'_>, handle: RawHandle) -> Option<Retired> {
        #[cfg(test)]
        finds::one();
        self.retire_named(meta, handle.place(), Some(handle))
    }

    /// The one body of both: the slot at `at` is read once, for the row `named` asks to be there,
    /// for its pins and to be freed.
    #[inline(never)]
    fn retire_named(
        &mut self,
        mut meta: MarksMut<'_>,
        at: usize,
        named: Option<RawHandle>,
    ) -> Option<Retired> {
        let slot = meta.get_mut(at)?;
        if named.is_some_and(|handle| !slot.holds(handle, false)) {
            return None;
        }
        if !slot.retires() {
            return Some(Retired::Deferred);
        }
        if self.vacate(slot) {
            self.link_free(meta, at);
        }
        Some(Retired::Now(at))
    }

    /// Pin the live row `handle` names; `false` when it names none or its pins
    /// are at their count's end.
    #[inline(never)]
    fn pin(mut meta: MarksMut<'_>, handle: RawHandle) -> bool {
        Self::find_slot(&mut meta, handle, false).is_some_and(Self::pin_slot)
    }

    /// [`Self::pin`] of the live row at `at`, found already.
    #[inline(never)]
    fn pin_at(mut meta: MarksMut<'_>, at: usize) -> bool {
        meta.get_mut(at).is_some_and(Self::pin_slot)
    }

    /// One pin more on the row of `slot`; `false` at their count's end.
    #[inline(always)]
    fn pin_slot(slot: &mut Meta) -> bool {
        match slot.link.checked_add(1) {
            Some(pins) => {
                slot.link = pins;
                true
            }
            None => false,
        }
    }

    /// Give back a pin of the row `handle` names.
    #[inline(never)]
    fn unpin(&mut self, mut meta: MarksMut<'_>, handle: RawHandle) -> Option<Unpinned> {
        let at = handle.place();
        let slot = Self::find_slot(&mut meta, handle, true)?;
        slot.link = slot.link.checked_sub(1)?;
        if slot.link == 0 && slot.state == State::RETIRED {
            self.free(meta, at);
            Some(Unpinned::Freed(at))
        } else {
            Some(Unpinned::Held)
        }
    }

    /// How many slots before `place` hold a live row: the rank of a live row at `place` in slot
    /// order, the order every table walks its rows in.
    #[inline(never)]
    fn rank(meta: Marks<'_>, place: usize) -> usize {
        (0..place)
            .map_while(|at| meta.get(at))
            .filter(|slot| slot.state == State::LIVE)
            .count()
    }

    /// The place and the generation of the live row at `rank` in slot order.
    #[inline(never)]
    fn nth_live(meta: Marks<'_>, rank: usize) -> Option<(usize, u16)> {
        (0..meta.at.len())
            .map_while(|at| Some((at, meta.get(at)?)))
            .filter(|(_, slot)| slot.state == State::LIVE)
            .nth(rank)
            .map(|(at, slot)| (at, slot.named()))
    }
}

/// The head of a slot table laid in one span of an arena whose rows the tables of many owners hold
/// in chains ([`ChainSlots`]): the slots and the core a [`SlotMap`] of the lent policy holds,
/// where the slots lie, the most rows held at once and the takes refused.
struct ChainHead {
    core: Core,
    cols: SpanCols,
    /// The first slot, each next one `SpanCols::step` bytes on.
    column: NonNull<u8>,
    peak: u16,
    refused: u16,
    /// The most slots made at once, before the table last made its first slot again
    /// ([`Self::start_again`]).
    touched: u16,
    /// How many more slots the chains may take past what the table keeps for each of them
    /// ([`ChainSlots::take`]).
    shared: u16,
    /// How many times what is left of those slots one chain may hold of them ([`Self::lends`]).
    weight: u16,
}

impl ChainHead {
    /// Whether a chain that holds `past` of the slots the chains share is lent one more: while that
    /// is fewer than `weight` times what is left of them. The threshold falls as they are taken and
    /// rises as they come back, so whatever one chain asks for some are left for a chain that comes
    /// later, with no count kept of any chain here (Choudhury and Hahne, Dynamic Queue Length
    /// Thresholds for Shared-Memory Packet Switches, 1998).
    fn lends(&self, past: u16) -> bool {
        // A product of two `u16` fits a `u32`.
        u32::from(past) < u32::from(self.weight).wrapping_mul(u32::from(self.shared))
    }

    /// Where the metadata of the slots made lies.
    fn marks_at(&self) -> MarksAt {
        self.cols.marks_from(self.column)
    }

    /// The core and the metadata of the slots made.
    fn slots(&mut self) -> (&mut Core, MarksMut<'_>) {
        // SAFETY: the metadata of the slots made, reached through the head's mutable borrow alone
        // ([`ChainSlots`]'s invariant).
        let meta = unsafe { MarksMut::over(self.marks_at()) };
        (&mut self.core, meta)
    }

    /// Let go of the last slot held and make the slots again from the first as they are taken: the
    /// slots then taken follow one another, whatever order they were let go of in, and an owner that
    /// takes them in turn finds its rows by counting ([`crate::row_pool`]). None is put on the free
    /// list, as none is a slot of the table until it is made again.
    fn start_again(&mut self) {
        self.touched = self.touched.max(self.cols.slots);
        self.cols.slots = 0;
        self.core.held = 0;
        self.core.free = NIL;
        self.core.last = NIL;
    }
}

/// The bytes of a chain table's head: one span of an arena.
pub(crate) const CHAIN_HEAD_BYTES: usize = match Arena::span(core::mem::size_of::<ChainHead>()) {
    Some(bytes) => bytes,
    // Never taken: the assertion below stops the build that would take it.
    None => usize::MAX,
};

// A chain table's head fits the address space, or the build does not compile.
const _: () = assert!(
    Arena::span(core::mem::size_of::<ChainHead>()).is_some(),
    "a chain table's head fits the address space"
);

/// The most slots a chain table holds: every name of a slot, its link, a kid and a table's first
/// among them, is its place counted from one, a `u16`.
pub const MAX_CHAIN_SLOTS: usize = MAX_SLOTS;

/// A slot table laid in an arena whose rows the tables of many owners hold, each the rows it holds
/// in a chain through the slots' metadata: a relation every face of a session shares, a face's table
/// the chain of the rows its peer holds (`crate::row_pool`). It is a slot map of the lent policy
/// whose head lies in its own span: the same slots and core, its slots taken and added by the same
/// steps as every lent and region table's (`Core::take_free`, `add_slot`), and given back with no
/// generation counted (`Core::give_back`). A live slot's link, which a free slot spends on the free list,
/// names the next row of its chain. No handle names a row of it and no row is pinned: an owner
/// reaches its rows by its chain.
///
/// The head (`CHAIN_HEAD_BYTES`) is one span and the slots another, each slot its metadata and then
/// its row of `stride` bytes (`slot_stride`). A lend writes the head
/// alone and a slot is written the first time it is added, so on a host that gives memory a page
/// at a time the rows of a table none of whose slots was taken are no page, and the heads of many
/// tables lent side by side are one page together.
///
/// Invariant: `base` is the start of the head's span, aligned to [`ARENA_ALIGN`] and written; the
/// slots it names lie in a span laid out for the stride every caller passes, that of rows aligned
/// to no more than a slot's metadata ends on. Both are alive for
/// as long as anything names the table (`Arena::over`'s contract); it is reached by one thread at a
/// time, and no reference to its head outlives the call that made it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ChainSlots {
    base: NonNull<u8>,
}

impl ChainSlots {
    /// The bytes a chain table of `rows` rows of `stride` bytes takes in an arena, its head's among
    /// them. `None` past [`MAX_CHAIN_SLOTS`] or the address space.
    pub const fn bytes(rows: usize, stride: usize) -> Option<usize> {
        match Self::column_bytes(rows, stride) {
            Some(column) => column.checked_add(CHAIN_HEAD_BYTES),
            None => None,
        }
    }

    /// The bytes of `rows` slots, each its metadata and its row of `stride` bytes: what a table takes
    /// of its arena beside its head ([`Self::lent_at`]).
    pub(crate) const fn column_bytes(rows: usize, stride: usize) -> Option<usize> {
        if rows > MAX_CHAIN_SLOTS {
            return None;
        }
        match rows.checked_mul(slot_stride(stride)) {
            Some(laid) => Arena::span(laid),
            None => None,
        }
    }

    /// A chain table of `rows` rows of `stride` bytes, none held, its head written at `head` and
    /// its rows lent from `arena`. Refused, writing nothing at `head`, past what `arena` has left,
    /// past [`MAX_CHAIN_SLOTS`] or past the address space.
    ///
    /// The head is the caller's to lend so that the heads of many tables lie side by side, apart
    /// from their rows, lent once for all of them: a caller lending each from an arena of its own
    /// would repeat at every table the check the one span made.
    ///
    /// # Safety
    ///
    /// `head` is `CHAIN_HEAD_BYTES` bytes aligned to [`ARENA_ALIGN`], lent to nothing else and
    /// alive as long as `arena`'s memory.
    pub(crate) unsafe fn lent_at(
        head: NonNull<u8>,
        arena: &mut Arena,
        rows: usize,
        stride: usize,
    ) -> Result<Self, LendRefused> {
        let column = arena.lend_span(Self::column_bytes(rows, stride))?;
        // SAFETY: the caller's head; the column is the arena's next span, aligned to `ARENA_ALIGN`,
        // `column_bytes` long and lent to nothing before: `rows` slots, no more than
        // `MAX_CHAIN_SLOTS`, as `column_bytes` answered.
        Ok(unsafe { Self::over(head, column, slot_stride(stride) as i32, rows) })
    }

    /// A chain table of `rows` rows, none held, its head written at `head`: its first slot at
    /// `first` and each next one `step` bytes on, down from it where that is below zero.
    ///
    /// # Safety
    ///
    /// `head` is as [`Self::lent_at`]'s. Every one of the `rows` slots, at most
    /// [`MAX_CHAIN_SLOTS`], lies aligned for its metadata and its row in memory lent to this table
    /// alone, which stands as long as the head does.
    #[inline(never)]
    pub(crate) unsafe fn over(
        head: NonNull<u8>,
        first: NonNull<u8>,
        step: i32,
        rows: usize,
    ) -> Self {
        const {
            assert!(
                core::mem::align_of::<ChainHead>() <= ARENA_ALIGN
                    && core::mem::align_of::<Meta>() <= ARENA_ALIGN,
                "a chain table's head asks for more alignment than an arena's spans start on"
            )
        };
        // SAFETY: `head` is the caller's head span, aligned to `ARENA_ALIGN` (at least the head's)
        // and as long as a head; the slots are the caller's, none holding a value.
        unsafe {
            head.cast::<ChainHead>().as_ptr().write(ChainHead {
                core: Core::new(rows),
                cols: SpanCols {
                    step,
                    room: rows.min(MAX_SLOTS) as u16,
                    ..SpanCols::default()
                },
                column: first,
                peak: 0,
                refused: 0,
                touched: 0,
                shared: rows.min(MAX_SLOTS) as u16,
                weight: u16::MAX,
            });
        }
        Self { base: head }
    }

    /// Let the chains take at most `shared` slots past what the table keeps for each of them, one
    /// chain fewer than `weight` times what is left of them ([`Self::take`]); every slot of the table
    /// until this is said.
    #[cfg(feature = "peer-row-pools")]
    pub(crate) fn share(self, shared: usize, weight: u16) {
        self.with(|head| {
            head.shared = shared.min(MAX_SLOTS) as u16;
            head.weight = weight;
        });
    }

    /// Leave the slots to be committed as one is first made, as `late` says.
    ///
    /// # Safety
    /// The table made no slot, and `late` is what the walk that committed their block handed back of
    /// the column they lie in: down from its end where they lie down from their first, and else up
    /// from its start, theirs alone.
    #[cfg(all(wz_rows_late, feature = "peer-row-pools"))]
    pub(crate) unsafe fn leave(self, late: LateRows) {
        self.with(|head| {
            debug_assert!(head.cols.slots == 0);
            head.cols.late = late;
        });
    }

    /// The head, for `work` alone.
    fn with<R>(self, work: impl FnOnce(&mut ChainHead) -> R) -> R {
        // SAFETY: the invariant: the head lies at `base`, written; one thread reaches the table at
        // a time and the reference does not outlive `work`.
        work(unsafe { &mut *self.base.cast::<ChainHead>().as_ptr() })
    }

    /// A slot for a row, held from now on and the last of no chain: off the free list, or else a
    /// slot added after the last; `None`, counted, when the table holds every row it may. The row
    /// holds no item, and nothing is written of it. No handle names the slot, so none is made.
    ///
    /// `past` for a chain that holds what the table keeps for it: how many it holds of the slots the
    /// chains share, of which it is refused one more, counted, past its part of them
    /// ([`Self::share`]), however many the others have left of their own.
    #[inline(never)]
    pub fn take(self, past: Option<u16>) -> Option<u16> {
        self.with(|head| {
            // A table's slots are each added once and served off the free list from then on.
            let taken = if past.is_some_and(|past| !head.lends(past)) {
                core::hint::cold_path();
                None
            } else if head.core.free == NIL {
                core::hint::cold_path();
                // SAFETY: the head's columns and their first slot (the invariant), reached by
                // nothing else during the call.
                unsafe { add_slot(&mut head.core, &mut head.cols, head.column) }.map(|(at, _)| at)
            } else {
                let (core, meta) = head.slots();
                core.take_free(meta).map(|(at, _)| at)
            };
            match taken {
                // Below `MAX_CHAIN_SLOTS`, a `u16`.
                Some(at) => {
                    head.shared = head.shared.saturating_sub(u16::from(past.is_some()));
                    head.peak = head.peak.max(head.core.held);
                    Some(at as u16)
                }
                None => {
                    core::hint::cold_path();
                    head.refused = head.refused.saturating_add(1);
                    None
                }
            }
        })
    }

    /// Whether [`Self::take`] of `past` finds a slot now, the memory of one never made aside.
    pub fn has_room(self, past: Option<u16>) -> bool {
        self.with(|head| {
            past.is_none_or(|past| head.lends(past))
                && (head.core.free != NIL || head.cols.slots < head.cols.room)
        })
    }

    /// Put the held slot at `at` back on the free list, however many rows it served; `shared`
    /// where the chain that gives it holds more than the table keeps for it, counted back as one of
    /// those the chains share.
    ///
    /// # Safety
    /// The slot is held and no chain links to it. Its row holds no item (it was moved out or dropped),
    /// or one the caller moves out before a slot is taken: nothing of the row is written here.
    #[inline(never)]
    pub unsafe fn release(self, at: u16, shared: bool) {
        self.with(|head| {
            head.shared = head.shared.saturating_add(u16::from(shared));
            if head.core.held <= 1 {
                head.start_again();
                return;
            }
            let (core, meta) = head.slots();
            core.give_back(meta, usize::from(at));
        });
    }

    /// The slots made, each found by its place with nothing of the head read again.
    #[inline(always)]
    pub(crate) fn links(self) -> ChainLinks {
        let marks = self.with(|head| head.marks_at());
        ChainLinks {
            first: marks.first,
            step: marks.step as isize,
            #[cfg(debug_assertions)]
            made: marks.slots,
        }
    }

    /// Where the table's rows lie: the first, the bytes from one to the next, and how many there are.
    #[cfg(wz_token_lists)]
    pub(crate) fn rows_at(self) -> (NonNull<u8>, i32, u16) {
        self.with(|head| {
            let marks = head.marks_at();
            // SAFETY: a slot's row follows its metadata, in the slot.
            let first = unsafe { marks.first.add(MARK_BYTES) };
            (first, marks.step, head.cols.room)
        })
    }

    /// How many rows the table has.
    pub fn rows(self) -> usize {
        self.with(|head| usize::from(head.cols.room))
    }

    /// What the table holds now: its rows, those held, the most held at once, those never taken,
    /// and the takes refused.
    pub fn counts(self) -> ChainCounts {
        self.with(|head| ChainCounts {
            rows: usize::from(head.cols.room),
            used: usize::from(head.core.held),
            peak: usize::from(head.peak),
            untouched: usize::from(
                head.cols
                    .room
                    .saturating_sub(head.touched.max(head.cols.slots)),
            ),
            refused: u32::from(head.refused),
        })
    }
}

/// What a chain table holds, as [`ChainSlots::counts`] reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChainCounts {
    /// The rows the table was lent.
    pub rows: usize,
    /// The rows held now.
    pub used: usize,
    /// The most rows held at once.
    pub peak: usize,
    /// The rows no owner has taken since the table was lent.
    pub untouched: usize,
    /// The takes refused for want of a row. Saturates at `u16::MAX`.
    pub refused: u32,
}
/// How a column's rows lie, a property of the column's type ([`RowColumn::Layout`],
/// [`SlotColumns::Layout`]): where the bodies every table shares ([`RawSlots`]) find a row, with
/// the bytes of one. Those bodies are one source, compiled for each layout a build keeps, so a row
/// is found with no flag to branch on, and a build whose tables all lie flat finds its rows as one
/// that keeps no paged column does.
pub trait RowLayout: Copy + fmt::Debug + sealed::Sealed + 'static {
    /// The rows of a column that has made none: read at no place.
    fn none() -> Self;

    /// The place of the row at `at`, the column's rows `stride` bytes each and its slots' metadata
    /// at `marks`.
    ///
    /// # Safety
    /// `at` is a place the column has made, `stride` the bytes of one of its rows and `marks` where
    /// the metadata of the table's slots lies.
    unsafe fn row(self, marks: MarksAt, at: usize, stride: usize) -> NonNull<u8>;

    /// The place, among the rows of `stride` bytes of the slots of `marks`, of the row over the
    /// address `at` (an address inside a row, one of its columns lent out by its address). `None`
    /// for an address no row of those covers. The address is only compared with where the rows lie,
    /// never read through.
    ///
    /// # Safety
    /// The column has made a row for each slot of `marks`.
    unsafe fn place_over(self, marks: MarksAt, at: usize, stride: usize) -> Option<usize>;
}

/// The layouts a row is found by are this module's: the bodies that read them trust their places.
mod sealed {
    pub trait Sealed {}
}

/// The rows a table's set lends it, each led by its slot's metadata (`MarkedCell`): a row's place
/// is its slot's, past the metadata, so it is found by where the metadata lies and nothing else.
#[derive(Clone, Copy, Debug)]
pub struct InSlot;

impl sealed::Sealed for InSlot {}

impl RowLayout for InSlot {
    fn none() -> Self {
        Self
    }

    unsafe fn row(self, marks: MarksAt, at: usize, _stride: usize) -> NonNull<u8> {
        // SAFETY: the caller's: the slot's cell follows its metadata.
        unsafe { marks.place(at).add(MARK_BYTES) }
    }

    unsafe fn place_over(self, marks: MarksAt, at: usize, stride: usize) -> Option<usize> {
        place_over_slots(marks, at, stride)
    }
}

/// [`RowLayout::place_over`] of the rows led by their slots' metadata. Out of line, the one body every
/// such table finds a row by its address through: a loan read back and a last call's end are rare.
#[inline(never)]
fn place_over_slots(marks: MarksAt, at: usize, stride: usize) -> Option<usize> {
    let step = marks.step.unsigned_abs() as usize;
    let last = marks.len().checked_sub(1)?;
    let first = marks.first.as_ptr();
    // The lowest of the slots made: the last of slots that lie down from the first.
    let low = if marks.step < 0 {
        first.wrapping_sub(last.wrapping_mul(step))
    } else {
        first
    };
    let place = place_in(low, marks.len(), at, step)?;
    // Between two slots of the table lie those of the tables beside it, where any do.
    let past = at
        .wrapping_sub(low as usize)
        .wrapping_sub(place.wrapping_mul(step));
    if past >= slot_stride(stride) {
        return None;
    }
    Some(if marks.step < 0 {
        last.wrapping_sub(place)
    } else {
        place
    })
}

/// The rows of a column whose rows all follow one another from its first: a fixed column, or one of
/// the policy whose sequences are taken whole. One place, and a row's is its index times the stride
/// past it.
#[derive(Clone, Copy, Debug)]
pub struct Flat(NonNull<u8>);

impl Flat {
    /// The rows of a column whose rows follow one another from `first`.
    fn at(first: NonNull<u8>) -> Self {
        Self(first)
    }
}

impl sealed::Sealed for Flat {}

impl RowLayout for Flat {
    fn none() -> Self {
        Self(NonNull::dangling())
    }

    unsafe fn row(self, _marks: MarksAt, at: usize, stride: usize) -> NonNull<u8> {
        // SAFETY: the caller's: the place lies among the rows that follow the first, so it is in
        // the same allocation and not null.
        unsafe { NonNull::new_unchecked(self.0.as_ptr().add(at.wrapping_mul(stride))) }
    }

    unsafe fn place_over(self, marks: MarksAt, at: usize, stride: usize) -> Option<usize> {
        place_in(self.0.as_ptr(), marks.len(), at, stride)
    }
}

/// The bytes a page of a paged column ([`Paged`]) holds at most: one page of the system's memory.
#[cfg(feature = "alloc")]
const PAGE_BYTES: usize = 4096;

/// The exponent of [`PAGE_BYTES`], a power of two.
#[cfg(feature = "alloc")]
const PAGE_SHIFT: u32 = {
    assert!(PAGE_BYTES.is_power_of_two());
    PAGE_BYTES.trailing_zeros()
};

/// How many rows of `size` bytes, a byte at least, a full page of a paged column holds, as a power
/// of two's exponent: the most that fit in [`PAGE_BYTES`], and one for a row as large or larger,
/// so a place's page and its place in it are read off its bits ([`page_of`]).
#[cfg(feature = "alloc")]
#[inline(always)]
const fn page_shift(size: usize) -> u32 {
    // The power of two under `PAGE_BYTES / size` is the page's exponent less the bits of `size`
    // rounded up to a power of two, the log of `2 * size - 1`: no division and no test of zero
    // (the `| 1`, which changes no odd number), as a body handed a row's bytes at run time reads
    // it at every row it finds.
    let bits = (size.wrapping_mul(2).wrapping_sub(1) | 1).ilog2();
    PAGE_SHIFT.saturating_sub(bits)
}

/// The page the row `at` of a paged column lies in, and its place in that page, full pages of
/// `1 << shift` rows: the page `page` holds `1 << min(page, shift)` rows ([`page_size`]).
///
/// Counted from one, the rows before a page that doubles the one before it are one less than a
/// power of two, so a row's page is the log of its count and its place the bits under that power;
/// past the pages that double, every page is full, and a row's page is read off the bits above a
/// full page's. No division and no table, as a row is found at every read of a table.
#[cfg(feature = "alloc")]
#[inline(always)]
const fn page_of(at: usize, shift: u32) -> (usize, usize) {
    let counted = at.wrapping_add(1);
    // The `| 1` changes no log of a count of one or more, and spares the test of zero.
    let log = (counted | 1).ilog2();
    let bits = if log < shift { log } else { shift };
    let page = (bits as usize).wrapping_add((counted >> shift).saturating_sub(1));
    (page, counted & (1_usize << bits).wrapping_sub(1))
}

/// [`page_of`] for rows of `size` bytes, a byte at least, its full page [`page_shift`]'s: out of
/// line, the one body every read of a paged column finds a row's page by, so a read is a call
/// where the page's math would be written out at each.
#[cfg(feature = "alloc")]
#[inline(never)]
fn locate_row(at: usize, size: usize) -> (usize, usize) {
    page_of(at, page_shift(size))
}

/// The rows the page `page` of a paged column holds, full pages of `1 << shift` rows: one in
/// the first, twice the one before in each after it, up to a full page.
#[cfg(feature = "alloc")]
#[inline(always)]
const fn page_size(page: usize, shift: u32) -> usize {
    1_usize
        << if page < shift as usize {
            page as u32
        } else {
            shift
        }
}

/// The rows of a column kept in pages, the place of each page listed at `pages`: the pages of a
/// growable table (`Chunked`), which double from one
/// row to a full page of memory (`page_of`), as many rows to a full page as fit, read off
/// the bytes of a row every body that finds a row is handed. So a paged column's rows are found by
/// the place of its list alone, a word, as a flat column's are by the place of its first row, and
/// a row's place is its page's, loaded from the list, and its own in that page, read off its index.
#[cfg(feature = "alloc")]
#[derive(Clone, Copy, Debug)]
pub struct Paged {
    /// The list of the places of the pages made.
    pages: NonNull<NonNull<u8>>,
}

#[cfg(feature = "alloc")]
impl Paged {
    /// The rows of a column kept in pages, the place of each listed at `pages`.
    fn at(pages: NonNull<NonNull<u8>>) -> Self {
        Self { pages }
    }

    /// The first row of the page the row at `at` lies in, and its place in that page, rows of
    /// `stride` bytes.
    ///
    /// # Safety
    /// `at` is a place the column has made, and `stride` its rows' bytes.
    unsafe fn run_of(self, at: usize, stride: usize) -> (NonNull<u8>, usize) {
        let (page, slot) = locate_row(at, stride);
        // SAFETY: the caller's: the page of a place made was made and its place is listed.
        (unsafe { self.pages.as_ptr().add(page).read() }, slot)
    }
}

#[cfg(feature = "alloc")]
impl sealed::Sealed for Paged {}

#[cfg(feature = "alloc")]
impl RowLayout for Paged {
    fn none() -> Self {
        Self::at(NonNull::dangling())
    }

    unsafe fn row(self, _marks: MarksAt, at: usize, stride: usize) -> NonNull<u8> {
        // SAFETY: the caller's; the stride is the one the column's pages were taken by.
        let (first, at) = unsafe { self.run_of(at, stride) };
        // SAFETY: the caller's: the place lies among the rows of its page, so it is in the same
        // allocation and not null.
        unsafe { NonNull::new_unchecked(first.as_ptr().add(at.wrapping_mul(stride))) }
    }

    unsafe fn place_over(self, marks: MarksAt, at: usize, stride: usize) -> Option<usize> {
        // SAFETY: the caller's.
        unsafe { place_over_pages(self, marks.len(), at, stride) }
    }
}

/// [`RowLayout::place_over`] of a paged column: read back by the first row of each page. Out of
/// line, the one body every paged table finds a row by its address through.
///
/// # Safety
/// As [`RowLayout::place_over`]'s.
#[cfg(feature = "alloc")]
#[inline(never)]
unsafe fn place_over_pages(rows: Paged, slots: usize, at: usize, stride: usize) -> Option<usize> {
    let shift = page_shift(stride);
    let (mut first, mut page) = (0_usize, 0_usize);
    while first < slots {
        // SAFETY: the caller's: a page holding a place made was made and is listed.
        let base = unsafe { rows.pages.as_ptr().add(page).read() };
        let page_rows = page_size(page, shift);
        let run = slots.wrapping_sub(first).min(page_rows);
        if let Some(place) = place_in(base.as_ptr(), run, at, stride) {
            return Some(first.wrapping_add(place));
        }
        first = first.saturating_add(page_rows);
        page = page.wrapping_add(1);
    }
    None
}

/// The place of the row at `place` taken at `generation` while its slot holds it live, or with
/// `retired_too` retired. One body for every table reached by its lend, which reads the slot and finds
/// the row in one call, as a lookup did when it found the slot alone.
#[inline(never)]
fn find_row<L: RowLayout>(
    marks: Marks<'_>,
    rows: L,
    stride: usize,
    handle: RawHandle,
    retired_too: bool,
) -> Option<NonNull<u8>> {
    find_in_slots(marks, rows, stride, handle, retired_too)
}

/// The work of [`find_row`], in the caller's own frame: a caller that has just read where the slots
/// lie hands them on in registers and not by the place of a value written for it.
#[inline(always)]
fn find_in_slots<L: RowLayout>(
    marks: Marks<'_>,
    rows: L,
    stride: usize,
    handle: RawHandle,
    retired_too: bool,
) -> Option<NonNull<u8>> {
    #[cfg(test)]
    finds::one();
    let place = handle.place();
    let named = marks.get(place)?.holds(handle, retired_too);
    // SAFETY: `place` is a slot made, which has a row.
    named.then(|| unsafe { rows.row(marks.at, place, stride) })
}

/// The place of the row the slot at `place` of `at` holds live, taken at the whole `generation`.
#[inline(always)]
fn standing_in_slots<L: RowLayout>(
    at: SlotsAt<L>,
    stride: usize,
    place: usize,
    generation: u32,
) -> Option<NonNull<u8>> {
    #[cfg(test)]
    finds::one();
    // SAFETY: the metadata of the slots made, which the borrow of the columns `at` was read off
    // keeps from change while this reads it.
    let slot = unsafe { Marks::over(at.marks) }.get(place)?;
    let stands = slot.state == State::LIVE && slot.generation == generation;
    // SAFETY: `place` is a slot made, which has a row.
    stands.then(|| unsafe { at.rows.row(at.marks, place, stride) })
}

/// How many times a row was looked for on this thread, which a test of how often a path looks for
/// one reads: by its handle at [`find_row`] and `Core::find`, and by what it keeps where its table
/// searches for it. Beside it, how many times a text was looked for in a key arena.
#[cfg(test)]
pub(crate) mod finds {
    type Count = std::thread::LocalKey<core::cell::Cell<usize>>;

    std::thread_local! {
        static MADE: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
        static OF_TEXTS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
        static WALKS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    /// One more.
    pub(crate) fn one() {
        MADE.with(|made| made.set(made.get().wrapping_add(1)));
    }

    /// How many `path` makes, with what it answers.
    pub(crate) fn of<T>(path: impl FnOnce() -> T) -> (usize, T) {
        counted(&MADE, path)
    }

    /// One more search of a key arena's blocks for a text.
    pub(crate) fn one_text() {
        OF_TEXTS.with(|made| made.set(made.get().wrapping_add(1)));
    }

    /// How many searches of a key arena `path` makes, with what it answers.
    pub(crate) fn of_texts<T>(path: impl FnOnce() -> T) -> (usize, T) {
        counted(&OF_TEXTS, path)
    }

    /// One more walk of a key arena's blocks, which a search makes for a text one may keep.
    pub(crate) fn one_walk() {
        WALKS.with(|made| made.set(made.get().wrapping_add(1)));
    }

    /// How many walks of a key arena's blocks `path` makes, with what it answers.
    pub(crate) fn of_walks<T>(path: impl FnOnce() -> T) -> (usize, T) {
        counted(&WALKS, path)
    }

    fn counted<T>(count: &'static Count, path: impl FnOnce() -> T) -> (usize, T) {
        let before = count.with(core::cell::Cell::get);
        let answer = path();
        (
            count.with(core::cell::Cell::get).wrapping_sub(before),
            answer,
        )
    }
}

/// The next slot at or after `cursor` whose state is `state`, the cursor moved past it: its handle,
/// as its word ([`Handle::to_bits`]), and the place of its row.
/// One body for every table, as [`find_row`] is, which a walk of a table of any row type steps by:
/// the handle is made here, so a walk inlined in its caller is the call.
#[inline(never)]
fn next_row<L: RowLayout>(
    marks: Marks<'_>,
    rows: L,
    stride: usize,
    cursor: &mut usize,
    state: State,
) -> Option<(NonZeroU32, NonNull<u8>)> {
    next_in_slots(marks, rows, stride, cursor, state)
}

/// The work of [`next_row`]. A table makes [`MAX_SLOTS`] slots at most, so each has its handle.
#[inline(always)]
fn next_in_slots<L: RowLayout>(
    marks: Marks<'_>,
    rows: L,
    stride: usize,
    cursor: &mut usize,
    state: State,
) -> Option<(NonZeroU32, NonNull<u8>)> {
    let mut next = *cursor;
    let found = loop {
        let at = next;
        let Some(slot) = marks.get(at) else {
            break None;
        };
        next = at.saturating_add(1);
        if slot.state != state {
            continue;
        }
        if let Some(handle) = RawHandle::in_walk(at, slot.named()) {
            // SAFETY: `at` is a slot made, which has a row (a slot is added to the rows' column
            // first).
            break Some((handle.to_bits(), unsafe { rows.row(marks.at, at, stride) }));
        }
    };
    *cursor = next;
    found
}

/// A table's slots and the places of its rows, apart from its rows' type: the bodies every table
/// of every row type and bound shares, which a caller that names a table by a value and not by a
/// type reaches it through. Made by [`SlotsMut::raw`]. A row is
/// named by a [`RawHandle`] and found as the place of the table's `Option` of its row type, which
/// holds `Some` while the row stands and `None` in a free slot.
pub struct RawSlots<'a, L: RowLayout> {
    marks: MarksMut<'a>,
    core: &'a mut Core,
    rows: L,
    stride: usize,
}

/// What removing a row through [`RawSlots`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum RawRemoval {
    /// The row's slot is free again; the row still lies at this place, for the caller to take
    /// out, leaving `None`, before the slot is taken again.
    Freed(NonNull<u8>),
    /// The row is pinned: it is retired, gone from every lookup, and its last unpin hands it back.
    AfterCalls,
}

impl<L: RowLayout> RawSlots<'_, L> {
    /// The bytes of one row's place.
    pub fn stride(&self) -> usize {
        self.stride
    }

    /// How many slots hold a row, retired rows among them.
    pub fn len(&self) -> usize {
        usize::from(self.core.held)
    }

    /// Whether no slot holds a row.
    pub fn is_empty(&self) -> bool {
        self.core.held == 0
    }

    /// Take a free slot for a row: its handle and the place of its row, which holds `None` until
    /// the caller writes the row's `Some` there, once. `None`, nothing taken, when the table is
    /// at its bound or no slot is free.
    #[inline(never)]
    pub fn take(&mut self) -> Option<(RawHandle, NonNull<u8>)> {
        let (at, generation) = self.core.take_free(self.marks.reborrow())?;
        let Some(handle) = RawHandle::at(at, generation) else {
            self.core.free(self.marks.reborrow(), at);
            return None;
        };
        // SAFETY: `at` is a slot made, which has a row, and `stride` is the bytes of one row.
        Some((handle, unsafe {
            self.rows.row(self.marks.at, at, self.stride)
        }))
    }

    /// The place of the live row `handle` names.
    pub fn get(&self, handle: RawHandle) -> Option<NonNull<u8>> {
        find_row(self.marks.read(), self.rows, self.stride, handle, false)
    }

    /// Remove the live row `handle` names: its slot freed now with the row left at its place, or,
    /// when it is pinned, retired. `None` when it names no live row.
    #[inline(never)]
    pub fn remove(&mut self, handle: RawHandle) -> Option<RawRemoval> {
        match self.core.retire(self.marks.reborrow(), handle)? {
            // SAFETY: `at` is a slot made, as in `take`.
            Retired::Now(at) => Some(RawRemoval::Freed(unsafe {
                self.rows.row(self.marks.at, at, self.stride)
            })),
            Retired::Deferred => Some(RawRemoval::AfterCalls),
        }
    }

    /// Pin the live row `handle` names; `false` when it names none or its pins are at their
    /// count's end.
    pub fn pin(&mut self, handle: RawHandle) -> bool {
        Core::pin(self.marks.reborrow(), handle)
    }

    /// Give back a pin of the row `handle` names: the place of the row when that was the last pin
    /// of a retired row, its slot free again and the row still lying there for the caller to take
    /// out, leaving `None`. `None` when the row is still held, or `handle` names no row.
    #[inline(never)]
    pub fn unpin(&mut self, handle: RawHandle) -> Option<NonNull<u8>> {
        match self.core.unpin(self.marks.reborrow(), handle)? {
            Unpinned::Held => None,
            // SAFETY: `at` is a slot made, as in `take`.
            Unpinned::Freed(at) => Some(unsafe { self.rows.row(self.marks.at, at, self.stride) }),
        }
    }

    /// [`Self::unpin`] of the retired row over the address `at`, as [`SlotsRef::row_over`]
    /// finds a live one. `None` for an address no retired row covers, the table left as it was.
    /// `at` is only compared with where the rows lie, never read through.
    #[inline(never)]
    pub fn release_over(&mut self, at: usize) -> Option<NonNull<u8>> {
        // SAFETY: the rows are the column of the table whose made slots are `marks`.
        let place = unsafe { self.rows.place_over(self.marks.at, at, self.stride)? };
        let slot = self.marks.read().get(place)?;
        if slot.state != State::RETIRED {
            return None;
        }
        let handle = RawHandle::in_walk(place, slot.named())?;
        self.unpin(handle)
    }

    /// The next live row at or after `cursor`, the cursor moved past it: its handle and the place
    /// of its row, which holds the row's `Some`.
    pub fn next_live(&self, cursor: &mut usize) -> Option<(RawHandle, NonNull<u8>)> {
        next_row(
            self.marks.read(),
            self.rows,
            self.stride,
            cursor,
            State::LIVE,
        )
        .map(|(bits, row)| (RawHandle::of(bits), row))
    }
}

/// The place, among `len` rows of `stride` bytes lying from `base`, of the row over the address
/// `at`; `None` for an address before `base` or past the last row, and for rows of no bytes.
fn place_in(base: *const u8, len: usize, at: usize, stride: usize) -> Option<usize> {
    let place = at.checked_sub(base as usize)?.checked_div(stride)?;
    (place < len).then_some(place)
}

/// The column a slot map of a policy whose tables keep their rows themselves keeps its rows in
/// ([`OwnSlots`]): grown by one row at its end, its rows found by where they lie ([`RowLayout`]). A
/// row stays where it was put while it stands; a holder reaches it by its address past the table's
/// borrow only where the column keeps its rows apart from itself ([`Self::ROWS_STAY_APART`]).
pub trait RowColumn<T> {
    /// Whether the rows lie apart from the column, behind a pointer, where none moves while it
    /// stands: no borrow of the table then reaches a row but through that pointer, so an address a
    /// holder took of a row in one borrow still reaches it in the next. A column that keeps its rows
    /// in itself is reached whole by every `&mut` of what holds it, which ends what an address taken
    /// in an earlier borrow may reach.
    const ROWS_STAY_APART: bool;

    /// A column of no rows.
    fn empty() -> Self;

    /// Whether a row may still be put after the last one.
    fn has_room(&self) -> bool;

    /// Room for one more row after the last, made now where the column makes its room as it
    /// grows: `false` when there is none, and a push would be refused.
    fn room_for_one(&mut self) -> bool;

    /// Put `value` after the last row; refused, handing it back, where no room was made for it
    /// ([`Self::room_for_one`]).
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>>;

    /// How the rows lie.
    type Layout: RowLayout;

    /// Where the rows lie, to read through.
    fn rows_at(&self) -> Self::Layout;

    /// Where the rows lie, to read and change through.
    fn rows_at_mut(&mut self) -> Self::Layout;
}

// A sequence of a policy that never moves an element to make room: a fixed buffer, or what it was
// lent.
impl<T, const N: usize, P: SeqsGrow> RowColumn<T> for BoundedVec<T, N, P> {
    // The fixed buffer lies in the table; what was lent lies in its set's block.
    const ROWS_STAY_APART: bool = P::ROWS_STAY_APART;

    fn empty() -> Self {
        Self::default()
    }

    fn has_room(&self) -> bool {
        self.free_slots() != 0
    }

    fn room_for_one(&mut self) -> bool {
        self.make_room()
    }

    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        BoundedVec::push(self, value)
    }

    type Layout = Flat;

    fn rows_at(&self) -> Flat {
        Flat::at(NonNull::from(&**self).cast())
    }

    fn rows_at_mut(&mut self) -> Flat {
        Flat::at(NonNull::from(&mut **self).cast())
    }
}

/// The rows of a table of the growable policy, kept in pages that are only ever added
/// (`page_of`): one row in the first, twice the rows of the one
/// before in each after it, up to a full page of memory. A page once made is neither moved nor
/// grown, so a row stays where it was put however many rows come after it, and the column has no
/// bound but the allocator's. A holder that keeps a row's address (a key's declaration,
/// [`KeyexprHead`](crate::session_tables::KeyexprHead)) reads it there for as long as the row
/// stands, as it does on a policy of a fixed table.
///
/// The pages are kept as their places alone, so the list of them is what [`Paged`] finds a row by
/// apart from its type, and every row is reached through the place its page was made at.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
pub struct Chunked<T> {
    /// The place of each page made; growing this list moves the places and none of the rows.
    pages: alloc::vec::Vec<NonNull<T>>,
    /// The rows written, in place order: every page before the last is full.
    len: usize,
}

// SAFETY: the column owns its rows, as a `Vec<T>` does; the places are of its own pages.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
unsafe impl<T: Send> Send for Chunked<T> {}
// SAFETY: a shared column hands out only `&T`, as a `Vec<T>` does.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
unsafe impl<T: Sync> Sync for Chunked<T> {}

#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
impl<T> Chunked<T> {
    /// The memory of the page `page`.
    fn page_layout(page: usize) -> Option<core::alloc::Layout> {
        let shift = page_shift(core::mem::size_of::<T>());
        core::alloc::Layout::array::<T>(page_size(page, shift)).ok()
    }

    /// The place of the row at `at`, when its page was made.
    fn place(&self, at: usize) -> Option<NonNull<T>> {
        let (page, slot) = locate_row(at, core::mem::size_of::<T>());
        let page = self.pages.get(page)?;
        // SAFETY: the page was made for the rows of its size, among which `at`'s place lies.
        Some(unsafe { page.add(slot) })
    }
}

#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
impl<T> Drop for Chunked<T> {
    fn drop(&mut self) {
        for at in 0..self.len {
            if let Some(row) = self.place(at) {
                // SAFETY: each written row is dropped once, here, and read by nothing after.
                unsafe { core::ptr::drop_in_place(row.as_ptr()) };
            }
        }
        for (page, rows) in self.pages.iter().enumerate() {
            if let Some(layout) = Self::page_layout(page).filter(|layout| layout.size() != 0) {
                // SAFETY: the page was taken with this layout and is given back once.
                unsafe { wz_heap::give_block(rows.cast::<u8>(), layout) };
            }
        }
    }
}

#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
impl<T> RowColumn<T> for Chunked<T> {
    const ROWS_STAY_APART: bool = true;

    fn empty() -> Self {
        Self {
            pages: alloc::vec::Vec::new(),
            len: 0,
        }
    }

    fn has_room(&self) -> bool {
        true
    }

    fn room_for_one(&mut self) -> bool {
        let (page, _) = locate_row(self.len, core::mem::size_of::<T>());
        // Rows are put one after another, so the next row's page is a made one or the one after.
        if page < self.pages.len() {
            return true;
        }
        let Some(layout) = Self::page_layout(page) else {
            return false;
        };
        if self.pages.try_reserve(1).is_err() {
            return false;
        }
        let rows = if layout.size() == 0 {
            NonNull::dangling()
        } else {
            let Some(rows) = wz_heap::take_block(layout, false) else {
                return false;
            };
            rows.cast()
        };
        self.pages.push(rows);
        true
    }

    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        let Some(place) = self.place(self.len) else {
            return Err(CapacityFull(value));
        };
        // SAFETY: the page of the row at `len` was made, and that row holds no value yet.
        unsafe { place.as_ptr().write(value) };
        self.len = self.len.saturating_add(1);
        Ok(())
    }

    type Layout = Paged;

    fn rows_at(&self) -> Paged {
        Paged::at(NonNull::from(self.pages.as_slice()).cast())
    }

    fn rows_at_mut(&mut self) -> Paged {
        self.rows_at()
    }
}

/// Whether this build refuses a table of the growable policy (`heap-tables-refused`): a constant
/// beside the `cfg`, so a crate whose tables are of that policy refuses by name, when it is
/// checked, a build graph that unified the selector in.
pub const HEAP_TABLES_REFUSED: bool = cfg!(feature = "heap-tables-refused");

/// The rows' column of a table of the growable policy in a build that refuses one
/// (`heap-tables-refused`, which the final build of a C library on the cooperative engine names):
/// a column of no room. Its one way to be made is a constant whose assertion fails, so a build
/// that makes such a table is refused by the compiler, not by a call at run time:
///
/// ```compile_fail
/// use wz_session_core::bounded::Heap;
/// use wz_session_core::slot_map::SlotMap;
/// let table = SlotMap::<(), u32, 4, Heap>::new();
/// assert!(table.is_empty());
/// ```
///
/// where a table of the fixed policy is made:
///
/// ```
/// use wz_session_core::bounded::Static;
/// use wz_session_core::slot_map::SlotMap;
/// let table = SlotMap::<(), u32, 4, Static>::new();
/// assert!(table.is_empty());
/// ```
#[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
pub struct HeapRowsRefused<T>(PhantomData<fn() -> T>);

#[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
impl<T> HeapRowsRefused<T> {
    /// The column of a table this build refuses: its evaluation fails where a table is made.
    const MADE: Self = {
        assert!(
            !HEAP_TABLES_REFUSED,
            "a table of the growable policy (`bounded::Heap`) is refused by this build \
             (`wz-session-core/heap-tables-refused`)"
        );
        Self(PhantomData)
    };
}

#[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
impl<T> RowColumn<T> for HeapRowsRefused<T> {
    const ROWS_STAY_APART: bool = false;

    fn empty() -> Self {
        Self::MADE
    }

    fn has_room(&self) -> bool {
        false
    }

    fn room_for_one(&mut self) -> bool {
        false
    }

    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        Err(CapacityFull(value))
    }

    type Layout = Flat;

    fn rows_at(&self) -> Flat {
        Flat::none()
    }

    fn rows_at_mut(&mut self) -> Flat {
        Flat::none()
    }
}

/// Where a table's slots lie for one operation, apart from their rows' type: their metadata, as many
/// as it has made, and its rows ([`SlotColumns::at`]).
#[derive(Clone, Copy, Debug)]
pub struct SlotsAt<L> {
    marks: MarksAt,
    rows: L,
}

impl<L: RowLayout> SlotsAt<L> {
    /// The columns of a table that has made no slot and was lent no rows.
    fn none() -> Self {
        Self {
            marks: MarksAt::NONE,
            rows: L::none(),
        }
    }
}

/// What each slot of a [`SlotMap`] keeps beside its row whatever row it holds ([`RowCell`]):
/// `()` for a table that keeps nothing there. Made with the slot ([`Self::fresh`]) and never
/// written whole again: a row put in the slot or taken out of it writes none of its bytes, so a
/// holder that keeps the slot's address reaches it with no borrow of the table, while the table
/// that names it writes its parts as it puts each row ([`Vacant::head`]).
pub trait SlotHead {
    /// What a slot keeps there when it is made.
    fn fresh() -> Self;
}

impl SlotHead for () {
    fn fresh() -> Self {}
}

/// One place of a [`SlotMap`]'s rows' column: what the slot keeps beside its row whatever row it
/// holds (`H`, [`SlotHead`]), first, so a cell's place is its head's, then the slot's row, `None`
/// while it holds none. A row is put in the slot or taken out of it over its `Option` alone, so the
/// head keeps its bytes through every row the slot holds. A cell of a table that keeps nothing there
/// is its row's `Option`, of its size and at its place.
#[repr(C)]
pub struct RowCell<H, T> {
    head: H,
    row: Option<T>,
}

impl<H, T> RowCell<H, T> {
    /// The bytes from a cell's place, its head's, to its row.
    pub const ROW_AT: usize = core::mem::offset_of!(Self, row);

    /// The head of the cell at `place`, by the place's own pointer.
    fn head_at(place: NonNull<u8>) -> NonNull<H> {
        place.cast()
    }

    /// The row of the cell at `place`, by the place's own pointer.
    ///
    /// # Safety
    /// `place` is the place of a cell of this type.
    unsafe fn row_at(place: NonNull<u8>) -> NonNull<Option<T>> {
        // SAFETY: the row lies inside the cell at `place` (the caller's contract).
        unsafe { place.add(Self::ROW_AT) }.cast()
    }

    /// The row of the cell whose head lies at `head`, by the head's own pointer; `None` while the
    /// slot holds no row.
    ///
    /// # Safety
    /// `head` was handed out by a face of the cell's table ([`SlotsRef::get_headed`],
    /// [`SlotMap::head_in`], [`Entry::head`], [`Vacant::head`]), by a pointer that reaches the
    /// whole cell, and the cell's row is not changed while the answer is read.
    pub unsafe fn row_by_head<'a>(head: NonNull<H>) -> Option<&'a T> {
        // SAFETY: the caller's contract: the head's place is its cell's.
        unsafe { Self::row_at(head.cast()).as_ref() }.as_ref()
    }
}

/// Where the rows of a table lie whose set lends them to it, one [`Self::row`] for each slot by its
/// index alone ([`SlotMap::ground_in`]): for a reader apart from the table's holder, which told it
/// which slots hold a row. The set's block and how far apart the slots lie are settled as the rows
/// are lent, before the table makes a slot, so what this says holds for as long as the block stands.
pub struct RowsGround<T> {
    /// The row of the first slot.
    first: NonNull<Option<T>>,
    /// The bytes from one slot to the next, below zero where they lie down from the first.
    step: i32,
}

impl<T> Clone for RowsGround<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for RowsGround<T> {}

impl<T> RowsGround<T> {
    /// Rows each `step` bytes from the one before it, the first at `first`.
    pub const fn new(first: NonNull<Option<T>>, step: i32) -> Self {
        Self { first, step }
    }

    /// The row of the slot at `at`.
    ///
    /// # Safety
    /// The table made the slot, which holds a row, and nothing writes the row or takes it out of
    /// its slot while the answer is read.
    #[inline(always)]
    pub unsafe fn row<'a>(self, at: usize) -> &'a T {
        // SAFETY: the caller's: a slot the table made lies in the block its first does, and holds a
        // row read shared alone.
        unsafe {
            self.first
                .cast::<u8>()
                .offset((at as isize).wrapping_mul(self.step as isize))
                .cast::<Option<T>>()
                .as_ref()
                .as_ref()
                .unwrap_unchecked()
        }
    }
}

/// The type of a place of a [`SlotMap`]'s rows' column ([`RowCell`]): what a free slot holds,
/// which the columns write as they make the slot.
pub trait SlotCell {
    /// The cell of a slot made free.
    fn vacant() -> Self;
}

impl<H: SlotHead, T> SlotCell for RowCell<H, T> {
    fn vacant() -> Self {
        Self {
            row: None,
            head: H::fresh(),
        }
    }
}

/// The two columns of a [`SlotMap`] ([`Storage::SlotColumns`]): where its slots' metadata and its
/// rows lie, apart from the rows' type, for one operation, and the adding of a slot to both. A
/// column that keeps its rows itself is lent nothing (`Lend = ()`); one whose set lends it its
/// rows reaches them only through what it is lent, never through itself.
pub trait SlotColumns<C> {
    /// What the table's set lends the columns their rows by ([`Storage::Lend`]).
    type Lend: Copy;

    /// How the rows lie ([`Storage::Layout`]).
    type Layout: RowLayout;

    /// Where in the columns a description's line of them names ([`SeqPlace::seq`]): the rows'
    /// sequence or span ([`Described::SET_COLUMN`]).
    ///
    /// [`Described::SET_COLUMN`]: crate::bounded::Described::SET_COLUMN
    const ROWS_AT: usize;

    /// Whether the rows lie apart from the columns, where none moves while it stands
    /// ([`RowColumn::ROWS_STAY_APART`]): in the block their set lends them, or behind the column's
    /// own pointer.
    const ROWS_STAY_APART: bool;

    /// Whether the columns are [`SpanCols`], whose set lends their slots: beside the rows' span they
    /// keep how far apart those lie (`write_slot_span`) and how far the
    /// rest are committed (`LATE_AFTER_ROWS`).
    const SET_LENT: bool = false;

    /// Columns of no slot.
    fn empty() -> Self;

    /// How many slots the columns have made.
    fn slots(&self) -> usize;

    /// Whether both columns have a place for one slot more.
    fn has_room(&self) -> bool;

    /// The most slots the columns hold, `bound` the table's type's: that bound where the columns
    /// keep their rows themselves, and what their set lent them where it lends them.
    fn ceiling(&self, bound: usize) -> usize {
        bound
    }

    /// Where the columns lie, to read through, the set lending `lend`.
    fn at(&self, lend: Self::Lend) -> SlotsAt<Self::Layout>;

    /// Where the columns lie, to read and change through, the set lending `lend`.
    fn at_mut(&mut self, lend: Self::Lend) -> SlotsAt<Self::Layout>;

    /// The place of the row `handle` names while its slot holds it live, or with `retired_too`
    /// retired, the set lending `lend`; `stride` the bytes of a row's place.
    fn find(
        &self,
        lend: Self::Lend,
        stride: usize,
        handle: RawHandle,
        retired_too: bool,
    ) -> Option<NonNull<u8>> {
        let at = self.at(lend);
        // SAFETY: the metadata of the slots made, which the columns' borrow keeps from change.
        let marks = unsafe { Marks::over(at.marks) };
        find_row(marks, at.rows, stride, handle, retired_too)
    }

    /// The place of the row the slot at `place` holds live, taken at the whole `generation`, of
    /// which a handle names the low half alone; the rest as [`Self::find`].
    #[inline(always)]
    fn standing(
        &self,
        lend: Self::Lend,
        stride: usize,
        place: usize,
        generation: u32,
    ) -> Option<NonNull<u8>> {
        standing_in_slots(self.at(lend), stride, place, generation)
    }

    /// [`Self::find`], the row reached to change, through the columns' mutable borrow.
    fn find_mut(
        &mut self,
        lend: Self::Lend,
        stride: usize,
        handle: RawHandle,
        retired_too: bool,
    ) -> Option<NonNull<u8>> {
        let at = self.at_mut(lend);
        // SAFETY: the metadata of the slots made, which the columns' mutable borrow keeps from
        // change by anything else.
        let marks = unsafe { Marks::over(at.marks) };
        find_row(marks, at.rows, stride, handle, retired_too)
    }

    /// The next slot at or after `cursor` that holds a live row, or with `retired` a retired
    /// one, the cursor moved past it, the set lending `lend`: its handle's word and the place of its
    /// row, `stride` the bytes of a row's place (`next_row`).
    fn next(
        &self,
        lend: Self::Lend,
        stride: usize,
        cursor: &mut usize,
        retired: bool,
    ) -> Option<(NonZeroU32, NonNull<u8>)> {
        let at = self.at(lend);
        // SAFETY: the metadata of the slots made, which the columns' borrow keeps from change.
        let marks = unsafe { Marks::over(at.marks) };
        next_row(marks, at.rows, stride, cursor, State::walked(retired))
    }

    /// Add a slot after every slot made to both columns, its row `None` and its metadata a free
    /// slot's: `false`, nothing added, when either column has no place for it. Columns whose set
    /// lends them their rows grow by their spans ([`Self::spans`]) and never here.
    fn grow(&mut self, lend: Self::Lend) -> bool {
        let _ = lend;
        false
    }

    /// The columns as spans and their set's handle, where the set lends them their rows: what
    /// the one body that adds a slot to every such table reads (`add_span_slot`). `None`
    /// for columns that keep their rows themselves.
    fn spans(&mut self, lend: Self::Lend) -> Option<(&mut SpanCols, SetHandle)> {
        let _ = lend;
        None
    }

    /// Drop every row the columns made, where it lies, the set lending `lend`, for columns whose
    /// rows their own drop does not reach (the lent and the region policies'); nothing for the
    /// others.
    ///
    /// # Safety
    /// `lend` is what the columns' set lends them, and no row is reached after.
    unsafe fn drop_lent_rows(&mut self, lend: Self::Lend) {
        let _ = lend;
    }
}

/// The two columns of a slot map of a policy whose tables keep their rows themselves: its own
/// sequence of the slots' metadata and its own column of rows (`R`: the policy's sequence, or on
/// the growable policy pages that are only ever added).
pub struct OwnSlots<C, const N: usize, P: Storage, R = BoundedVec<C, N, P>> {
    meta: BoundedVec<Meta, N, P>,
    rows: R,
    kind: PhantomData<fn() -> C>,
}

// SAFETY: both columns are sequences of a policy whose sequences are empty at all zero bytes
// (`ZeroSeqs`), and the marker is no bytes.
unsafe impl<C, const N: usize, P: ZeroSeqs> ZeroEmpty for OwnSlots<C, N, P> {}

impl<C: SlotCell, const N: usize, P: SeqsGrow, R: RowColumn<C>> SlotColumns<C>
    for OwnSlots<C, N, P, R>
{
    type Lend = ();
    type Layout = R::Layout;
    const ROWS_AT: usize = core::mem::offset_of!(Self, rows);
    const ROWS_STAY_APART: bool = R::ROWS_STAY_APART;

    fn empty() -> Self {
        Self {
            meta: BoundedVec::default(),
            rows: R::empty(),
            kind: PhantomData,
        }
    }

    fn slots(&self) -> usize {
        self.meta.len()
    }

    fn has_room(&self) -> bool {
        self.meta.free_slots() != 0 && self.rows.has_room()
    }

    fn at(&self, (): ()) -> SlotsAt<R::Layout> {
        SlotsAt {
            marks: MarksAt::column(NonNull::from(&*self.meta).cast(), self.meta.len()),
            rows: self.rows.rows_at(),
        }
    }

    fn at_mut(&mut self, (): ()) -> SlotsAt<R::Layout> {
        let slots = self.meta.len();
        SlotsAt {
            marks: MarksAt::column(NonNull::from(&mut *self.meta).cast(), slots),
            rows: self.rows.rows_at_mut(),
        }
    }

    // The rows' column first: a slot of the metadata column is a place of the rows' column too, so
    // the metadata column never grows past it. Both columns' room is made before either grows, so
    // a column that takes its memory at its first row and is refused it leaves the other as it
    // was.
    fn grow(&mut self, (): ()) -> bool {
        if !self.meta.make_room() || !self.rows.room_for_one() {
            return false;
        }
        self.rows.push(C::vacant()).is_ok() && self.meta.push(Meta::FREED).is_ok()
    }
}

/// The two columns of a slot map whose set lends it its rows (the lent and the region policies'),
/// apart from their rows' type: where its slots lie from its set's handle, each its metadata and
/// its row, and how many it has made. One type for every table of both policies, so the body that
/// adds a slot to them is one (`add_span_slot`).
#[repr(C)]
#[derive(Debug, Default)]
pub struct SpanCols {
    /// The first slot, in bytes from the set's handle ([`Span`]).
    at: u32,
    /// The bytes from one slot to the next, written with the span ([`write_slot_span`]): the
    /// table's own slot, or a slot of every table it lies beside, and below zero where the slots
    /// lie down from the span's first.
    step: i32,
    /// The most slots the table makes: its span's, at most [`MAX_SLOTS`], whose places a slot's
    /// index counts from one.
    room: u16,
    /// How many slots the table has made.
    slots: u16,
    /// How far the rows are committed, asked where a slot is added and nowhere else.
    #[cfg(wz_rows_late)]
    late: LateRows,
}

/// How far past a slot map's rows' span its columns keep how far those rows are committed: where
/// the walk that commits a region writes it ([`commit_laid_out`](crate::bounded::commit_laid_out)).
#[cfg(feature = "commit-rows")]
pub(crate) const LATE_AFTER_ROWS: usize =
    core::mem::offset_of!(SpanCols, late) - core::mem::offset_of!(SpanCols, at);

/// Write, over the columns whose rows' span lies at `span`, where their slots lie: the first at
/// `rows` and each `step` bytes from the one before it.
///
/// # Safety
/// `span` is the start of a [`SpanCols`] that made no slot, valid for writes of the whole of it and
/// reached by nothing else during the call; the slots, as many as `rows` states, lie in the block
/// the set's handle starts, lent to the table alone and standing as long as it does.
pub(crate) unsafe fn write_slot_span(span: *mut u8, rows: Span, step: i32) {
    const { assert!(core::mem::offset_of!(SpanCols, at) == 0) };
    let cols = span.cast::<SpanCols>();
    // SAFETY: the caller's contract, each field in the columns the span starts, written through the
    // pointer with no reference to the table made.
    unsafe {
        core::ptr::addr_of_mut!((*cols).at).write(rows.at());
        core::ptr::addr_of_mut!((*cols).step).write(step);
        core::ptr::addr_of_mut!((*cols).room).write(rows.room().min(MAX_SLOTS as u32) as u16);
    }
}

impl SpanCols {
    /// Whether the slot at `at`, the next the table makes, is
    /// committed, the chunk it lies in committed here where it waited: `false`, nothing changed,
    /// when the memory has none to give, and then the table makes no slot.
    ///
    /// # Safety
    /// `rows` is the span's first slot, and `at` is below their room.
    #[cfg(wz_rows_late)]
    unsafe fn row_committed(&mut self, rows: NonNull<u8>, at: usize) -> bool {
        let needed = at
            .saturating_add(1)
            .saturating_mul(self.step.unsigned_abs() as usize);
        // SAFETY: the caller's contract; what the columns keep was written by the walk that
        // committed their block, or is zero, a column committed whole. Slots that lie down from the
        // first end where their column does, so `needed` counts from its end.
        unsafe {
            if self.step < 0 {
                let stride = self.step.unsigned_abs() as usize;
                self.late.reach_down(rows, stride, needed)
            } else {
                self.late.reach(rows, needed)
            }
        }
    }

    /// The first slot, from `lend`, the set's handle; `None` where the set lent none.
    fn first(&self, lend: SetHandle) -> Option<NonNull<u8>> {
        let Some(base) = lend.get() else {
            debug_assert_eq!(self.slots, 0, "a table lent no rows made a slot");
            return None;
        };
        // SAFETY: `base` is the set's handle, written by the open that wrote the span with it, inside
        // the block it starts.
        Some(unsafe { Span::of_at(self.at).first(base) })
    }

    /// Where the metadata of the slots made lies from `lend`: the
    /// one reading of where such a table's slots lie, for its rows as for their metadata.
    #[inline(always)]
    fn marks(&self, lend: SetHandle) -> Option<MarksAt> {
        Some(self.marks_from(self.first(lend)?))
    }

    /// [`Self::marks`] of slots whose span starts at `first`.
    #[inline(always)]
    fn marks_from(&self, first: NonNull<u8>) -> MarksAt {
        MarksAt {
            first,
            step: self.step,
            slots: self.slots,
        }
    }

    /// Where the slots lie from `lend`; none where the set lent none. One body
    /// for every table whose set lends it its rows: a read or a change of such a table inlined in
    /// its caller is a call of it.
    #[inline(never)]
    fn place(&self, lend: SetHandle) -> SlotsAt<InSlot> {
        match self.marks(lend) {
            Some(marks) => SlotsAt {
                marks,
                rows: InSlot,
            },
            None => SlotsAt::none(),
        }
    }

    /// [`SlotColumns::find`] of every table whose set lends it its rows, whatever their type: one
    /// body, which takes the slots from the set's handle and looks the row up in
    /// one frame ([`find_in_slots`]), so a lookup of such a table inlined in its caller is that call
    /// alone.
    #[inline(never)]
    fn find(&self, lend: SetHandle, handle: RawHandle, retired_too: bool) -> Option<NonNull<u8>> {
        let at = self.marks(lend)?;
        // SAFETY: the metadata of the slots made, which the columns' borrow keeps from change.
        let marks = unsafe { Marks::over(at) };
        find_in_slots(marks, InSlot, 0, handle, retired_too)
    }

    /// [`SlotColumns::next`] of every table whose set lends it its rows, whatever their type: one
    /// body, as [`Self::find`] is, which takes the slots from the set's handle and steps in one frame
    /// ([`next_in_slots`]), so a walk inlined in its caller is that call alone. Past the slots made,
    /// as a walk of an empty table is at once, it reads the count alone.
    #[inline(never)]
    fn next(
        &self,
        lend: SetHandle,
        cursor: &mut usize,
        retired: bool,
    ) -> Option<(NonZeroU32, NonNull<u8>)> {
        if *cursor >= usize::from(self.slots) {
            return None;
        }
        let at = self.marks(lend)?;
        // SAFETY: the metadata of the slots made, which the columns' borrow keeps from change.
        let marks = unsafe { Marks::over(at) };
        next_in_slots(marks, InSlot, 0, cursor, State::walked(retired))
    }
}

/// The columns of a slot map whose set lends it its rows, of rows `T` ([`SpanCols`]). The table
/// holds no pointer to them and no capacity of its type: its room is its spans', data its set's
/// description wrote, so no reference to the table reaches a row and no code of it reads `N`. Its
/// set drops the rows it made ([`SlotMap::drop_lent_rows`]).
#[repr(C)]
pub struct SpanSlots<C, const N: usize> {
    cols: SpanCols,
    kind: PhantomData<C>,
}

// SAFETY: two spans of no rows and a count of no slots, and the marker is no bytes.
unsafe impl<C, const N: usize> ZeroEmpty for SpanSlots<C, N> {}

impl<C, const N: usize> SlotColumns<C> for SpanSlots<C, N> {
    type Lend = SetHandle;
    type Layout = InSlot;
    const ROWS_AT: usize = core::mem::offset_of!(Self, cols) + core::mem::offset_of!(SpanCols, at);
    const ROWS_STAY_APART: bool = true;
    const SET_LENT: bool = true;

    fn empty() -> Self {
        Self {
            cols: SpanCols::default(),
            kind: PhantomData,
        }
    }

    fn slots(&self) -> usize {
        usize::from(self.cols.slots)
    }

    fn has_room(&self) -> bool {
        self.cols.slots < self.cols.room
    }

    fn ceiling(&self, _bound: usize) -> usize {
        usize::from(self.cols.room)
    }

    fn at(&self, lend: SetHandle) -> SlotsAt<InSlot> {
        self.cols.place(lend)
    }

    fn at_mut(&mut self, lend: SetHandle) -> SlotsAt<InSlot> {
        self.cols.place(lend)
    }

    fn find(
        &self,
        lend: SetHandle,
        _stride: usize,
        handle: RawHandle,
        retired_too: bool,
    ) -> Option<NonNull<u8>> {
        self.cols.find(lend, handle, retired_too)
    }

    #[inline(always)]
    fn standing(
        &self,
        lend: SetHandle,
        _stride: usize,
        place: usize,
        generation: u32,
    ) -> Option<NonNull<u8>> {
        let marks = self.cols.marks(lend)?;
        standing_in_slots(
            SlotsAt {
                marks,
                rows: InSlot,
            },
            0,
            place,
            generation,
        )
    }

    fn find_mut(
        &mut self,
        lend: SetHandle,
        _stride: usize,
        handle: RawHandle,
        retired_too: bool,
    ) -> Option<NonNull<u8>> {
        // The rows lie in the set's block, reached from its handle and not through the table, so
        // the one body that reads them reaches them to change as well.
        self.cols.find(lend, handle, retired_too)
    }

    fn next(
        &self,
        lend: SetHandle,
        _stride: usize,
        cursor: &mut usize,
        retired: bool,
    ) -> Option<(NonZeroU32, NonNull<u8>)> {
        self.cols.next(lend, cursor, retired)
    }

    fn spans(&mut self, lend: SetHandle) -> Option<(&mut SpanCols, SetHandle)> {
        Some((&mut self.cols, lend))
    }

    unsafe fn drop_lent_rows(&mut self, lend: SetHandle) {
        if self.cols.slots == 0 {
            return;
        }
        let Some(marks) = self.cols.marks(lend) else {
            return;
        };
        // No slot is the table's from here, so a drop that panics leaks the rows after it.
        self.cols.slots = 0;
        // SAFETY: each of the slots made holds a cell (`C`), its row's or a free slot's, which
        // nothing reads after (the caller's contract).
        unsafe { drop_slots(marks, drop_row::<C>) };
    }
}

/// Drop the cell of each slot of `marks` by `drop_one`: one body for every table whose set lends it
/// its rows.
///
/// # Safety
/// Each slot of `marks` holds a cell led by its metadata, which `drop_one` drops and nothing reads
/// after.
#[inline(never)]
unsafe fn drop_slots(marks: MarksAt, drop_one: unsafe fn(*mut u8)) {
    for at in 0..marks.len() {
        // SAFETY: a slot made, its cell past its metadata (the caller's contract).
        unsafe { drop_one(marks.place(at).add(MARK_BYTES).as_ptr()) };
    }
}

/// Add a slot to a table whose span starts at `first`, when it is under its limit and its span has a
/// place for one, taken for a row as it is added: its metadata a held slot's at the table's floor,
/// where no row of the table's session was taken before. Its place among the slots and where it
/// lies, its cell not written; `None`, nothing changed, when no slot was added. The slot is put on
/// no free list, as every slot was off it when this one was added.
///
/// # Safety
/// `cols` and `first` are `core`'s table's columns and its span's first slot, lent to it and
/// reached by nothing else during the call.
#[inline(always)]
unsafe fn add_slot(
    core: &mut Core,
    cols: &mut SpanCols,
    first: NonNull<u8>,
) -> Option<(usize, NonNull<u8>)> {
    if core.held >= core.limit() || cols.slots >= cols.room {
        return None;
    }
    let added = cols.slots.checked_add(1)?;
    let at = usize::from(cols.slots);
    // SAFETY: the span's first slot and the slots' stride (the caller's contract), the slot below
    // their room.
    #[cfg(wz_rows_late)]
    if !unsafe { cols.row_committed(first, at) } {
        return None;
    }
    cols.slots = added;
    core.held = core.held.saturating_add(1);
    // SAFETY: the slot at `at`, now counted, lies below the table's room: its place is the table's
    // and held nothing (the caller's contract).
    let slot = unsafe { cols.marks_from(first).place(at) };
    // SAFETY: as above; a slot starts with its metadata, aligned for it.
    unsafe {
        slot.cast::<Meta>()
            .as_ptr()
            .write(Meta::taken_at(core.floor));
    }
    Some((at, slot))
}

/// [`add_slot`] to a table whose set lends it its rows from `handle`, its cell a free slot's,
/// written by `write_none`. `None`, nothing changed, when no slot was added. The one body every
/// such table adds a slot by, whatever its rows' type and bound.
///
/// # Safety
/// `cols` and `handle` are a table's columns and what its set lends them; its cells are of the
/// type `write_none` writes a free slot's of. The slot handed back borrows the columns' rows for
/// `'a`, as `core` is borrowed.
unsafe fn add_span_slot<'a>(
    core: &'a mut Core,
    cols: &mut SpanCols,
    handle: SetHandle,
    write_none: unsafe fn(NonNull<u8>),
) -> Option<RawVacant<'a>> {
    let first = cols.first(handle)?;
    // The generation as a handle names it, its low half ([`Meta::named`]). Made in line: a slot
    // below the room has an index, which the body the free slots' takes share need not ask.
    let named = RawHandle::in_walk(usize::from(cols.slots), core.floor as u16)?;
    // SAFETY: the caller's contract, of the columns and of the slot added, whose cell held nothing
    // and is written whole; the metadata of every slot made is then written, reached through the
    // table's mutable borrow alone.
    unsafe {
        let (_, slot) = add_slot(core, cols, first)?;
        let place = slot.add(MARK_BYTES);
        write_none(place);
        Some(RawVacant {
            marks: MarksMut::over(cols.marks_from(first)),
            core,
            handle: named,
            place,
        })
    }
}

/// What the body that takes a slot for every table whose set lends it its rows (`take_span_slot`)
/// reads of its cells' type: one constant for each type ([`NoneRow::of`]), so a table hands it one
/// address.
struct NoneRow {
    /// The bytes of a cell ([`SlotCell`]), which are also the stride between two.
    size: usize,
    /// The writer of a free slot's cell.
    write_none: unsafe fn(NonNull<u8>),
}

impl NoneRow {
    /// The facts of cells of `C`.
    const fn of<C: SlotCell>() -> &'static Self {
        const {
            &Self {
                size: core::mem::size_of::<C>(),
                write_none: write_none::<C>,
            }
        }
    }
}

/// A slot of a table taken for one row, apart from the rows' type: the metadata of the slots made,
/// the table's core, the slot's handle and the place of its row, which holds `None`. What
/// [`Vacant`] holds, so the body that takes a slot for every table whose set lends it its rows
/// ([`take_span_slot`]) hands back the table's `Vacant` but for its
/// type, which its typed face only names.
struct RawVacant<'a> {
    marks: MarksMut<'a>,
    core: &'a mut Core,
    handle: RawHandle,
    place: NonNull<u8>,
}

/// Take a free slot of the columns `at` names ([`RawSlots::take`]), with where they lie.
///
/// # Safety
/// `at` names a table's columns, of rows of `stride` bytes, which nothing else reaches during the
/// call; `core` is the table's.
#[inline(always)]
unsafe fn take_at<'a, L: RowLayout>(
    core: &'a mut Core,
    at: SlotsAt<L>,
    stride: usize,
) -> Option<RawVacant<'a>> {
    // SAFETY: the caller's contract.
    let mut marks = unsafe { MarksMut::over(at.marks) };
    let (handle, place) = RawSlots {
        marks: marks.reborrow(),
        core: &mut *core,
        rows: at.rows,
        stride,
    }
    .take()?;
    Some(RawVacant {
        marks,
        core,
        handle,
        place,
    })
}

/// Take a free slot for a row of a table whose set lends it its rows, one added first where none is
/// free ([`add_span_slot`]), or the spent ones put back where none is left to add
/// ([`Core::revive`]): the one body every such table takes a slot for an insert by,
/// whatever its rows' type and bound. `None`, nothing taken, when the table is at its bound or has
/// no slot of any of these.
///
/// # Safety
/// As [`add_span_slot`]'s, its rows those `row` describes.
#[inline(never)]
unsafe fn take_span_slot<'a>(
    core: &'a mut Core,
    cols: &mut SpanCols,
    handle: SetHandle,
    row: &NoneRow,
) -> Option<RawVacant<'a>> {
    if core.free == NIL {
        let revived = cols.slots >= cols.room && {
            // SAFETY: the metadata of the slots made, which the table's mutable borrow reaches alone.
            let marks = unsafe { MarksMut::over(cols.place(handle).marks) };
            core.revive(marks)
        };
        if !revived {
            // SAFETY: the caller's contract.
            return unsafe { add_span_slot(core, cols, handle, row.write_none) };
        }
    }
    // SAFETY: the columns the set lends from `handle`, of rows of `row.size` bytes, which the
    // table's mutable borrow reaches alone.
    unsafe { take_at(core, cols.place(handle), row.size) }
}

/// Write the cell a free slot holds ([`SlotCell::vacant`]), its row `None`, at `at`.
///
/// # Safety
/// `at` is valid for writes of a `C`, aligned for it, and holds no value.
unsafe fn write_none<C: SlotCell>(at: NonNull<u8>) {
    // SAFETY: the caller's contract.
    unsafe { at.cast::<C>().as_ptr().write(C::vacant()) }
}

/// What the set of a slot map of rows `T` at most `N` of the policy `P`, whose slots keep `H`
/// beside their rows, lends it its rows by: nothing where it keeps them itself.
pub type SlotsLend<T, const N: usize, P, H = ()> = <P as Storage>::Lend<SlotRows<T, N, H>>;

/// A table of at most `N` rows of `T`, named by [`Handle<K>`], kept as the storage policy `P`
/// keeps a table, each slot keeping `H` beside its row ([`RowCell`]). See the
/// module. Every operation on its rows is made through a lend of it, to
/// read ([`Self::lend_ref`]) or to change ([`Self::lend`], [`Self::vacant_in`]), which is
/// what its set lends it its rows by on the lent and the region policies and nothing elsewhere.
pub struct SlotMap<K, T, const N: usize, P: Storage = Profile, H: SlotHead = ()> {
    cols: P::SlotColumns<RowCell<H, T>, N>,
    core: Core,
    kind: PhantomData<fn() -> K>,
}

impl<K, T, const N: usize, P: Storage, H: SlotHead> SlotMap<K, T, N, P, H> {
    /// The bytes one row of the table takes with its slot's metadata, wherever its policy keeps them.
    pub const ROW_BYTES: usize = if P::ROWS_LENT_BY_SET {
        slot_stride(Self::STRIDE)
    } else {
        MARK_BYTES.saturating_add(Self::STRIDE)
    };

    /// The bytes of one cell of the rows' column ([`RowCell`]), which are also the stride between
    /// two.
    const STRIDE: usize = core::mem::size_of::<RowCell<H, T>>();

    /// Where the table's cells lie where its set lends it its rows: the first, the bytes from one to
    /// the next, and how many there are. None where they lie otherwise.
    #[cfg(wz_token_lists)]
    pub(crate) fn cells_at(
        &mut self,
        lend: SlotsLend<T, N, P, H>,
    ) -> Option<(NonNull<u8>, i32, u16)> {
        let (cols, lend) = self.cols.spans(lend)?;
        let marks = cols.marks(lend)?;
        // SAFETY: a slot's cell follows its metadata, in the slot.
        let first = unsafe { marks.first.add(MARK_BYTES) };
        Some((first, marks.step, cols.room))
    }

    /// Whether the table's rows lie apart from it, where none moves while it stands
    /// ([`SlotColumns::ROWS_STAY_APART`]): what a holder that keeps the address of a row or of its
    /// head past the table's borrow ([`SlotsRef::get_headed`], [`Vacant::head`]) needs of its policy.
    pub const ROWS_STAY_APART: bool =
        <P::SlotColumns<RowCell<H, T>, N> as SlotColumns<RowCell<H, T>>>::ROWS_STAY_APART;

    /// A table of no rows, holding at most `N` on a policy that enforces its capacity and at most
    /// [`MAX_SLOTS`] on the growable one. On the lent and the region policies a table its set lent
    /// no rows refuses every insert.
    pub fn new() -> Self {
        Self {
            cols: <P::SlotColumns<RowCell<H, T>, N> as SlotColumns<RowCell<H, T>>>::empty(),
            core: Core::new(Self::bound()),
            kind: PhantomData,
        }
    }

    /// The most rows the table's type lets it hold: `N` where the policy enforces a capacity on
    /// rows its tables keep themselves. Where a set lends them, the room it lent bounds the table
    /// ([`SlotColumns::ceiling`]), as data, so no code of such a table reads `N`.
    fn bound() -> usize {
        if P::ENFORCES_CAPACITY && !P::ROWS_LENT_BY_SET {
            N
        } else {
            MAX_SLOTS
        }
    }
    /// Hold at most `rows` rows from here on: the value the session's limits resolved, under the
    /// build's `N` where the policy enforces it. A bound under the rows held now refuses every
    /// insert until enough leave.
    pub fn limit_to(&mut self, rows: usize) {
        self.core.limit_to(rows.min(Self::bound()));
    }

    /// Add every slot from here on at `floor` or past it, and so take each row at a generation no
    /// row of a table seeded below `floor` was taken at. Refused, `false`, once a slot of the
    /// table was added free or holds a row: such a slot was added under the floor.
    pub fn seed_generations(&mut self, floor: u32) -> bool {
        if self.core.free != NIL || self.core.held != 0 {
            return false;
        }
        self.core.floor = self.core.floor.max(floor);
        self.core.high = self.core.high.max(self.core.floor);
        true
    }

    /// The highest generation a slot of the table was added at or reached: the floor a table
    /// seeded after it ([`Self::seed_generations`]) starts past.
    pub fn generation_high(&self) -> u32 {
        self.core.high
    }

    /// The most rows the table holds at once.
    pub fn capacity(&self) -> usize {
        usize::from(self.core.limit()).min(self.cols.ceiling(Self::bound()))
    }

    /// How many slots hold a row, retired rows among them.
    pub fn len(&self) -> usize {
        usize::from(self.core.held)
    }

    /// Whether no slot holds a row.
    pub fn is_empty(&self) -> bool {
        self.core.held == 0
    }

    /// Whether an insert would be refused for want of a slot: at its bound, or with a row in every
    /// slot made and none to add in either column. A slot spent is one an insert may take
    /// (`Core::revive`).
    pub fn is_full(&self) -> bool {
        self.core.held >= self.core.limit()
            || (self.len() >= self.cols.slots() && !self.cols.has_room())
    }

    /// The table's slots and rows to read, `lend` what its set lends it ([`SlotsRef`]). One body
    /// per table type: the columns' place it reads was a copy at each read of a table.
    #[inline(never)]
    pub fn lend_ref(&self, lend: SlotsLend<T, N, P, H>) -> SlotsRef<'_, K, T, P::Layout, H> {
        let at = self.cols.at(lend);
        SlotsRef {
            // SAFETY: the metadata of the slots made, which the table's borrow keeps from change.
            marks: unsafe { Marks::over(at.marks) },
            held: self.core.held,
            cells: Cells {
                rows: at.rows,
                kind: PhantomData,
            },
        }
    }

    /// The live row `handle` names, `lend` what the table's set lends it: [`SlotsRef::get`] of
    /// [`Self::lend_ref`] in one call, whose body is one for every table of the lent and the
    /// region policies. Out of line itself, so a lookup inlined in its caller is a call of three
    /// arguments, not the six of the find it makes.
    #[inline(never)]
    pub fn get_in(&self, lend: SlotsLend<T, N, P, H>, handle: Handle<K>) -> Option<&T> {
        let row = self.cols.find(lend, Self::STRIDE, handle.erase(), false)?;
        // SAFETY: the place of a live row of this table, whose `Option<T>` the table's borrow
        // keeps from change.
        unsafe { RowCell::<H, T>::row_at(row).as_ref() }.as_ref()
    }

    /// The live row `handle` names, to change, `lend` what the table's set lends it:
    /// [`SlotsMut::into_mut`] of [`Self::lend`] in one call, through the body [`Self::get_in`]
    /// reads by.
    pub fn get_mut_in(&mut self, lend: SlotsLend<T, N, P, H>, handle: Handle<K>) -> Option<&mut T> {
        let row = self
            .cols
            .find_mut(lend, Self::STRIDE, handle.erase(), false)?;
        // SAFETY: the place of a live row of this table, reached through its mutable borrow.
        unsafe { RowCell::<H, T>::row_at(row).as_mut() }.as_mut()
    }

    /// The head the slot of the live row `handle` names keeps beside it, by a pointer that
    /// reaches the slot's whole cell, `lend` what the table's set lends it: what
    /// [`Self::get_in`] finds, answered in one word as that is, the row read back by the head
    /// ([`RowCell::row_by_head`]). Out of line as that is, so each lookup of a table that keeps a
    /// head is a call of three arguments.
    #[inline(never)]
    pub fn head_in(&self, lend: SlotsLend<T, N, P, H>, handle: Handle<K>) -> Option<NonNull<H>> {
        let place = self.cols.find(lend, Self::STRIDE, handle.erase(), false)?;
        // SAFETY: the place of a live row of this table, whose `Option<T>` the table's borrow
        // keeps from change.
        unsafe { RowCell::<H, T>::row_at(place).as_ref() }.as_ref()?;
        Some(RowCell::<H, T>::head_at(place))
    }

    /// Every live row with the head its slot keeps beside it, in slot order, `lend` what the
    /// table's set lends it: [`SlotsRef::iter_headed`] of [`Self::lend_ref`].
    pub fn iter_headed_in(
        &self,
        lend: SlotsLend<T, N, P, H>,
    ) -> impl Iterator<Item = (Handle<K>, &T, NonNull<H>)> + '_ {
        self.lend_ref(lend).iter_headed()
    }

    /// The next live row at or after `cursor`, the cursor moved past it, `lend` what the table's
    /// set lends it: [`SlotsRef::next_from`] of [`Self::lend_ref`] in one call, whose body is one
    /// for every table of the lent and the region policies.
    pub fn next_from_in(
        &self,
        lend: SlotsLend<T, N, P, H>,
        cursor: &mut usize,
    ) -> Option<(Handle<K>, &T)> {
        self.next_lent(lend, cursor, false)
    }

    /// [`Self::next_from_in`], the row with the head its slot keeps beside it
    /// ([`SlotsRef::get_headed`]).
    pub fn next_headed_from_in(
        &self,
        lend: SlotsLend<T, N, P, H>,
        cursor: &mut usize,
    ) -> Option<(Handle<K>, &T, NonNull<H>)> {
        loop {
            let (bits, place) = self.cols.next(lend, Self::STRIDE, cursor, false)?;
            // SAFETY: the place of a slot this table made, whose `Option<T>` the table's borrow
            // keeps from change.
            if let Some(row) = unsafe { RowCell::<H, T>::row_at(place).as_ref() }.as_ref() {
                return Some((Handle::of(bits), row, RowCell::<H, T>::head_at(place)));
            }
        }
    }

    /// The next retired row at or after `cursor`, the cursor moved past it, `lend` what the
    /// table's set lends it: [`SlotsRef::next_retired_from`] of [`Self::lend_ref`] in one call.
    pub fn next_retired_from_in(
        &self,
        lend: SlotsLend<T, N, P, H>,
        cursor: &mut usize,
    ) -> Option<(Handle<K>, &T)> {
        self.next_lent(lend, cursor, true)
    }

    /// Every live row, in slot order, `lend` what the table's set lends it: [`SlotsRef::iter`]
    /// of [`Self::lend_ref`], each step one call ([`Self::next_from_in`]).
    pub fn iter_in(
        &self,
        lend: SlotsLend<T, N, P, H>,
    ) -> impl Iterator<Item = (Handle<K>, &T)> + '_ {
        let mut cursor = 0;
        core::iter::from_fn(move || self.next_from_in(lend, &mut cursor))
    }

    /// Whether `asks` holds of a live row, asked of each in slot order until one does, `lend` what
    /// the table's set lends it: the columns' place is read once for the walk and each step is
    /// inline, where a walk of [`Self::iter_in`] reads the place again at each call of a step.
    #[inline]
    pub fn any_in(&self, lend: SlotsLend<T, N, P, H>, mut asks: impl FnMut(&T) -> bool) -> bool {
        let at = self.cols.at(lend);
        // SAFETY: the metadata of the slots made, which the table's borrow keeps from change.
        let marks = unsafe { Marks::over(at.marks) };
        let stride = Self::STRIDE;
        let mut cursor = 0;
        while let Some((_, row)) = next_in_slots(marks, at.rows, stride, &mut cursor, State::LIVE) {
            // SAFETY: the place of a slot this table made, whose `Option<T>` the table's borrow
            // keeps from change.
            if unsafe { RowCell::<H, T>::row_at(row).as_ref() }
                .as_ref()
                .is_some_and(&mut asks)
            {
                return true;
            }
        }
        false
    }

    /// Where the table's rows lie, `lend` what its set lends it, on the policies whose sets lend
    /// their tables their rows.
    pub fn ground_in(&self, lend: SlotsLend<T, N, P, H>) -> RowsGround<T>
    where
        P: Storage<Layout = InSlot>,
    {
        let marks = self.cols.at(lend).marks;
        // The row lies past the slot's metadata and its head. A table lent no rows makes no slot, so
        // the place this then says is read by no one.
        let past = MARK_BYTES.wrapping_add(RowCell::<H, T>::ROW_AT);
        let first = NonNull::new(marks.first.as_ptr().wrapping_add(past).cast());
        RowsGround::new(first.unwrap_or(NonNull::dangling()), marks.step)
    }

    /// The walk of [`Self::next_from_in`] and [`Self::next_retired_from_in`].
    fn next_lent(
        &self,
        lend: SlotsLend<T, N, P, H>,
        cursor: &mut usize,
        retired: bool,
    ) -> Option<(Handle<K>, &T)> {
        loop {
            let (bits, row) = self.cols.next(lend, Self::STRIDE, cursor, retired)?;
            // SAFETY: the place of a slot this table made, whose `Option<T>` the table's borrow
            // keeps from change.
            if let Some(row) = unsafe { RowCell::<H, T>::row_at(row).as_ref() }.as_ref() {
                return Some((Handle::of(bits), row));
            }
        }
    }

    /// The table's slots and rows to read and change, `lend` what its set lends it
    /// ([`SlotsMut`]). An insert takes a slot made already; [`Self::vacant_in`] adds one
    /// first where none is free.
    pub fn lend(&mut self, lend: SlotsLend<T, N, P, H>) -> SlotsMut<'_, K, T, P::Layout, H> {
        let at = self.cols.at_mut(lend);
        SlotsMut {
            // SAFETY: the metadata of the slots made, which the table's mutable borrow reaches
            // through this lend alone.
            marks: unsafe { MarksMut::over(at.marks) },
            core: &mut self.core,
            cells: Cells {
                rows: at.rows,
                kind: PhantomData,
            },
        }
    }

    /// The live row of the slot at `place`, taken at the whole `generation`, `lend` what the
    /// table's set lends it: for a word that names a row by its place and its whole generation, one
    /// lookup for all a row says.
    #[inline(always)]
    pub fn standing_in(
        &self,
        lend: SlotsLend<T, N, P, H>,
        place: usize,
        generation: u32,
    ) -> Option<&T> {
        let cell = self.cols.standing(lend, Self::STRIDE, place, generation)?;
        // SAFETY: the cell of a live row of this table, whose row the table's borrow keeps from change.
        unsafe { RowCell::<H, T>::row_at(cell).as_ref() }.as_ref()
    }

    /// [`Self::lend`], with a slot added first, free, when none is free and the table may still
    /// take a row: what an insert into a table that keeps its rows itself takes its row's slot from.
    fn lend_for_insert(&mut self, lend: SlotsLend<T, N, P, H>) -> SlotsMut<'_, K, T, P::Layout, H> {
        if self.core.free == NIL {
            self.add_free_slot(lend);
        }
        self.lend(lend)
    }

    /// A free slot taken for one row ([`Vacant`]), `lend` what the table's set lends it, a slot
    /// added first where none is free: `None`, nothing taken, when the
    /// table is at its bound or has no slot to add. The caller writes its row in the slot, built
    /// there, so no row is moved through a refusal. The slot is taken by one body for every table of
    /// the region policy, whatever its rows' type (`take_span_slot`): a body for each table type was the take's glue again, for tables
    /// one caller inserts into.
    pub fn vacant_in(&mut self, lend: SlotsLend<T, N, P, H>) -> Option<Vacant<'_, K, T, H>> {
        let Some((cols, handle)) = self.cols.spans(lend) else {
            return self.lend_for_insert(lend).into_vacant();
        };
        // SAFETY: the table's columns and what its set lends them; its rows are `Option<T>`s,
        // which `NoneRow::of::<T>` describes.
        let raw = unsafe {
            take_span_slot(&mut self.core, cols, handle, NoneRow::of::<RowCell<H, T>>())
        }?;
        Some(Vacant {
            raw,
            kind: PhantomData,
        })
    }

    /// Add a slot after every slot there is, on the free list, when the table is under its bound
    /// and both columns, which it keeps itself, have a place for it; where they have none, the spent
    /// ones are put back there ([`Core::revive`]). Out of line, so an insert reaches it by one call.
    #[inline(never)]
    fn add_free_slot(&mut self, lend: SlotsLend<T, N, P, H>) {
        let at = self.cols.slots();
        // A slot's index is a `u16` counted from one: the place past the last has none.
        if self.core.held >= self.core.limit() {
            return;
        }
        let added = at < MAX_SLOTS && self.cols.grow(lend);
        let made = self.cols.at_mut(lend);
        // SAFETY: the metadata of the slots made, one just added among them, reached through the
        // table's mutable borrow alone.
        let marks = unsafe { MarksMut::over(made.marks) };
        if added {
            self.core.adopt(marks, at);
        } else {
            self.core.revive(marks);
        }
    }

    /// Drop every row the table made where it lies, for a table whose own drop does not reach
    /// them (the lent and the region policies'): what its set does as it goes. Nothing elsewhere.
    ///
    /// # Safety
    /// `lend` is what the table's set lends it, and the table's rows are reached by nothing after.
    pub unsafe fn drop_lent_rows(&mut self, lend: SlotsLend<T, N, P, H>) {
        // SAFETY: the caller's contract.
        unsafe { self.cols.drop_lent_rows(lend) };
        self.core = Core::new(Self::bound());
    }
}

impl<K, T, const N: usize, P: Storage, H: SlotHead> Default for SlotMap<K, T, N, P, H> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, T, const N: usize, P: Storage, H: SlotHead> fmt::Debug for SlotMap<K, T, N, P, H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlotMap")
            .field("len", &self.len())
            .field("capacity", &self.capacity())
            .finish()
    }
}

// SAFETY: the columns are a policy's whose slot columns are empty at all zero bytes (`ZeroSeqs`),
// the core of zero bytes holds nothing and is bound by its columns, and the marker is no bytes.
unsafe impl<K, T, const N: usize, P: ZeroSeqs, H: SlotHead> ZeroEmpty for SlotMap<K, T, N, P, H> {}

/// The rows of a [`SlotMap`] whose set lends them, `N` cells each led by its slot's metadata: what
/// names, as a type, the rows a set's handle lends a table ([`Storage::Lend`]).
#[repr(C)]
pub struct CellRows<C, const N: usize> {
    rows: [MaybeUninit<MarkedCell<C>>; N],
}

// SAFETY: the slots are `MaybeUninit`, valid as any bytes, and hold no value until written.
unsafe impl<C, const N: usize> ZeroEmpty for CellRows<C, N> {}

impl<C, const N: usize> CellRows<C, N> {
    /// The rows the table holds, read off its type: what a bound derived from the storage reads.
    pub const ROWS: usize = N;
}

/// The rows a set lends a [`SlotMap`] of rows `T` whose slots keep `H` beside them
/// ([`CellRows`] of [`RowCell`]s).
pub type SlotRows<T, const N: usize, H = ()> = CellRows<RowCell<H, T>, N>;

impl<K, T, const N: usize, P: Described, H: SlotHead> SlotMap<K, T, N, P, H> {
    /// The line of a description ([`lend_seqs`]) of this table's slots, the table at `at`: a plan
    /// lends it its slots, `N` at the build's bound, each its metadata and its cell
    /// (`MarkedCell`). The capacity is the line's, data, and not the code's.
    ///
    /// [`lend_seqs`]: crate::bounded::lend_seqs
    pub const fn place(at: usize) -> SeqPlace {
        let cols = at.wrapping_add(core::mem::offset_of!(Self, cols));
        let rows = set_column::<P, MarkedCell<RowCell<H, T>>>(
            cols.wrapping_add(
                <P::SlotColumns<RowCell<H, T>, N> as SlotColumns<RowCell<H, T>>>::ROWS_AT,
            ),
            N,
        );
        if <P::SlotColumns<RowCell<H, T>, N> as SlotColumns<RowCell<H, T>>>::SET_LENT {
            const {
                assert!(
                    slot_stride(core::mem::size_of::<RowCell<H, T>>())
                        == core::mem::size_of::<MarkedCell<RowCell<H, T>>>()
                        && MARK_BYTES == core::mem::offset_of!(MarkedCell<RowCell<H, T>>, cell),
                    "a slot's cell follows its metadata with nothing between them"
                );
            }
            rows.of_slots(crate::bounded::SlotsLie::Apart)
        } else {
            rows
        }
    }
}

/// What a lend of a table's slots and rows is of: rows of the table's handle kind `K`, reached as
/// `R` borrows them. `K` is named by a function that returns it, so the kind of handle has no
/// say in whether a lend may cross threads.
type LendOf<K, R> = PhantomData<(fn() -> K, R)>;

/// Where the cells a lend reaches lie, and as what: the first cell's place by the table's layout, and
/// what the lend is of ([`LendOf`]).
struct Cells<L: RowLayout, K, R> {
    rows: L,
    kind: LendOf<K, R>,
}

impl<L: RowLayout, K, R> Clone for Cells<L, K, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<L: RowLayout, K, R> Copy for Cells<L, K, R> {}

impl<L: RowLayout, K, R> Cells<L, K, R> {
    /// The same cells, for a lend that borrows their rows as `S`.
    fn again<S>(self) -> Cells<L, K, S> {
        Cells {
            rows: self.rows,
            kind: PhantomData,
        }
    }
}

/// A row of a lend with its handle and the head its slot keeps beside it ([`SlotsRef::held_at`]).
pub type HeldRow<'a, K, T, H> = (Handle<K>, &'a T, NonNull<H>);

/// A table's slots and rows lent for one operation, to read ([`SlotMap::lend_ref`]): every read
/// of a table of any policy and bound is made through one, so the reads are one body for each row
/// type. A row is reached through where the lend says the rows lie, never through the table.
pub struct SlotsRef<'a, K, T, L: RowLayout, H = ()> {
    marks: Marks<'a>,
    held: u16,
    cells: Cells<L, K, (&'a T, &'a H)>,
}

impl<K, T, L: RowLayout, H> Clone for SlotsRef<'_, K, T, L, H> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, T, L: RowLayout, H> Copy for SlotsRef<'_, K, T, L, H> {}

impl<'a, K: 'a, T: 'a, L: RowLayout, H: 'a> SlotsRef<'a, K, T, L, H> {
    /// The bytes of one cell of the rows' column.
    fn stride(&self) -> usize {
        core::mem::size_of::<RowCell<H, T>>()
    }

    /// The row the place `row` of the rows' column holds, if any.
    ///
    /// # Safety
    /// `row` is the place of a slot the table made, whose `Option<T>` is read while the lend lives.
    unsafe fn row(row: NonNull<u8>) -> Option<&'a T> {
        // SAFETY: the caller's contract.
        unsafe { RowCell::<H, T>::row_at(row).as_ref() }.as_ref()
    }

    /// How many slots hold a row, retired rows among them.
    pub fn len(&self) -> usize {
        usize::from(self.held)
    }

    /// Whether no slot holds a row.
    pub fn is_empty(&self) -> bool {
        self.held == 0
    }

    /// The live row `handle` names.
    pub fn get(&self, handle: Handle<K>) -> Option<&'a T> {
        let row = find_row(
            self.marks,
            self.cells.rows,
            self.stride(),
            handle.erase(),
            false,
        )?;
        // SAFETY: the place of a live row of this table.
        unsafe { Self::row(row) }
    }

    /// The live row `handle` names with the head its slot keeps beside it ([`RowCell`]), by a
    /// pointer that reaches the slot's whole cell: what a holder that keeps the head's address
    /// with no borrow of the table reads, and reads its row back by ([`RowCell::row_by_head`]).
    pub fn get_headed(&self, handle: Handle<K>) -> Option<(&'a T, NonNull<H>)> {
        let place = find_row(
            self.marks,
            self.cells.rows,
            self.stride(),
            handle.erase(),
            false,
        )?;
        // SAFETY: the place of a live row of this table.
        let row = unsafe { Self::row(place) }?;
        Some((row, RowCell::<H, T>::head_at(place)))
    }

    /// Every live row with the head its slot keeps beside it ([`Self::get_headed`]), in slot
    /// order.
    pub fn iter_headed(self) -> impl Iterator<Item = (Handle<K>, &'a T, NonNull<H>)> + 'a {
        let mut cursor = 0;
        core::iter::from_fn(move || loop {
            let (bits, place) = next_row(
                self.marks,
                self.cells.rows,
                self.stride(),
                &mut cursor,
                State::LIVE,
            )?;
            // SAFETY: the place of a slot the table made.
            let Some(row) = (unsafe { Self::row(place) }) else {
                continue;
            };
            return Some((Handle::of(bits), row, RowCell::<H, T>::head_at(place)));
        })
    }

    /// Whether `handle` names a live row.
    pub fn contains(&self, handle: Handle<K>) -> bool {
        self.get(handle).is_some()
    }

    /// Whether the row `handle` names still holds its slot, live or retired: what a caller that
    /// removed a pinned row waits on, since the row is handed back to whoever gives back its last
    /// pin, and is dropped there, after the last call of it.
    pub fn holds_slot(&self, handle: Handle<K>) -> bool {
        Core::find(self.marks, handle.erase(), true).is_some()
    }

    /// The retired row `handle` names, held in its slot by a pin since it was removed: what a
    /// holder of that pin reads of a row no lookup of the live rows finds.
    pub fn retired(&self, handle: Handle<K>) -> Option<&'a T> {
        let slot = self.marks.get(handle.place())?;
        if slot.state != State::RETIRED || slot.named() != handle.generation() {
            return None;
        }
        // SAFETY: the place of a slot this table holds a row in.
        unsafe {
            Self::row(
                self.cells
                    .rows
                    .row(self.marks.at, handle.place(), self.stride()),
            )
        }
    }

    /// The row the slot at `place` holds, live or retired, with its handle and its slot's head
    /// ([`Self::get_headed`]): what a set of a table's places names. `None` for a slot that holds
    /// none.
    pub fn held_at(&self, place: usize) -> Option<HeldRow<'a, K, T, H>> {
        let slot = self.marks.get(place)?;
        if !matches!(slot.state, State::LIVE | State::RETIRED) {
            return None;
        }
        let handle = Handle::at(place, slot.named())?;
        // SAFETY: the place of a slot this table holds a row in.
        let place = unsafe { self.cells.rows.row(self.marks.at, place, self.stride()) };
        // SAFETY: as above.
        let row = unsafe { Self::row(place) }?;
        Some((handle, row, RowCell::<H, T>::head_at(place)))
    }

    /// The head the slot of the retired row `handle` names keeps beside it, by a pointer that
    /// reaches the slot's whole cell, as [`Self::get_headed`] hands a live row's: what a table that
    /// counts the holders of a row it retired at the row's head reads.
    pub fn retired_head(&self, handle: Handle<K>) -> Option<NonNull<H>> {
        let slot = self.marks.get(handle.place())?;
        if slot.state != State::RETIRED || slot.named() != handle.generation() {
            return None;
        }
        // SAFETY: the place of a slot this table holds a row in.
        let place = unsafe {
            self.cells
                .rows
                .row(self.marks.at, handle.place(), self.stride())
        };
        Some(RowCell::<H, T>::head_at(place))
    }

    /// The row `pinned` holds in its slot, live or retired.
    pub fn pinned(&self, pinned: &Pinned<K>) -> Option<&'a T> {
        let handle = pinned.handle;
        let row = find_row(
            self.marks,
            self.cells.rows,
            self.stride(),
            handle.erase(),
            true,
        )?;
        // SAFETY: the place of a slot this table holds a row in.
        unsafe { Self::row(row) }
    }

    /// The rank of the live row `handle` names among the live rows, in slot order, the order
    /// [`Self::iter`] hands them in; `None` when it names none. Read off the slots alone, so
    /// every table answers it with one body whatever its rows are.
    pub fn rank_of(&self, handle: Handle<K>) -> Option<usize> {
        let at = Core::find(self.marks, handle.erase(), false)?;
        Some(Core::rank(self.marks, at))
    }

    /// The table's slots apart from its rows ([`Slots`]).
    pub fn slots(&self) -> Slots<'a> {
        Slots {
            marks: self.marks,
            held: self.held,
        }
    }

    /// The live row at `rank` in slot order, with its handle: the one [`Self::iter`] hands
    /// `rank`-th, found off the slots alone as [`Self::rank_of`] is.
    pub fn nth_live(&self, rank: usize) -> Option<(Handle<K>, &'a T)> {
        let (at, generation) = Core::nth_live(self.marks, rank)?;
        let handle = Handle::at(at, generation)?;
        // SAFETY: `at` is a slot made, which has a row.
        let row = unsafe { Self::row(self.cells.rows.row(self.marks.at, at, self.stride())) }?;
        Some((handle, row))
    }

    /// The next live row at or after `cursor`, the cursor moved past it, so a caller can walk the
    /// table while it changes it.
    pub fn next_from(&self, cursor: &mut usize) -> Option<(Handle<K>, &'a T)> {
        self.next_in(cursor, State::LIVE)
    }

    /// The next retired row at or after `cursor`, the cursor moved past it: one removed while
    /// pinned, which keeps its slot until its last pin is given back.
    pub fn next_retired_from(&self, cursor: &mut usize) -> Option<(Handle<K>, &'a T)> {
        self.next_in(cursor, State::RETIRED)
    }

    /// The next row at or after `cursor` whose slot is in `state`, the cursor moved past it: one
    /// call of the walk every table shares ([`next_row`]), so a walk inlined in its caller is the
    /// call and the check of the row.
    fn next_in(&self, cursor: &mut usize, state: State) -> Option<(Handle<K>, &'a T)> {
        loop {
            let (bits, row) = next_row(self.marks, self.cells.rows, self.stride(), cursor, state)?;
            // SAFETY: the place of a slot the table made.
            if let Some(row) = unsafe { Self::row(row) } {
                return Some((Handle::of(bits), row));
            }
        }
    }

    /// The live row at `place`, whatever its generation, with its handle: what a reader that keeps
    /// places rather than handles reads, one that is valid only while the table does not change
    /// (a match cache kept against a count that moves with every insert and removal).
    pub(crate) fn live_handle_at(&self, place: usize) -> Option<(Handle<K>, &'a T)> {
        let slot = self.marks.get(place)?;
        if slot.state != State::LIVE {
            return None;
        }
        let handle = Handle::at(place, slot.named())?;
        // SAFETY: `place` is a slot made, which has a row.
        let row = unsafe { Self::row(self.cells.rows.row(self.marks.at, place, self.stride())) }?;
        Some((handle, row))
    }

    /// Every live row with its place and its handle, in slot order.
    pub(crate) fn live_handles(self) -> impl Iterator<Item = (usize, Handle<K>, &'a T)> + 'a {
        self.iter()
            .map(|(handle, row)| (handle.place(), handle, row))
    }

    /// Every live row, in slot order: the walk every table shares, a call for each row
    /// ([`Self::next_from`]).
    pub fn iter(self) -> impl Iterator<Item = (Handle<K>, &'a T)> + 'a {
        let mut cursor = 0;
        core::iter::from_fn(move || self.next_from(&mut cursor))
    }

    /// The live row whose place in the table's column lies over the address `at` (an address
    /// inside the row, such as one of its columns lent out by its address), with its handle:
    /// what a holder that kept only that address finds the row by. `None` for an address no live
    /// row covers. `at` is only compared with where the rows lie, never read through, so any
    /// address may be asked about.
    pub fn row_over(&self, at: *const u8) -> Option<(Handle<K>, &'a T)> {
        let at = at as usize;
        // SAFETY: the lend's rows are the column of the table whose made slots are `marks`.
        let place = unsafe {
            self.cells
                .rows
                .place_over(self.marks.at, at, self.stride())?
        };
        self.live_handle_at(place)
    }
}

/// A table's slots and rows lent for one operation, to read and change ([`SlotMap::lend`]): every
/// change to a table of any policy and bound is made through one. A row is reached through where
/// the lend says the rows lie, never through the table.
pub struct SlotsMut<'a, K, T, L: RowLayout, H = ()> {
    marks: MarksMut<'a>,
    core: &'a mut Core,
    cells: Cells<L, K, (&'a mut T, &'a H)>,
}

impl<'a, K: 'a, T: 'a, L: RowLayout, H: 'a> SlotsMut<'a, K, T, L, H> {
    /// The bytes of one cell of the rows' column.
    fn stride(&self) -> usize {
        core::mem::size_of::<RowCell<H, T>>()
    }

    /// This lend again, for a call that ends before the next use of it.
    pub fn reborrow(&mut self) -> SlotsMut<'_, K, T, L, H> {
        SlotsMut {
            marks: self.marks.reborrow(),
            core: &mut *self.core,
            cells: self.cells.again(),
        }
    }

    /// The lend, to read.
    pub fn read(&self) -> SlotsRef<'_, K, T, L, H> {
        SlotsRef {
            marks: self.marks.read(),
            held: self.core.held,
            cells: self.cells.again(),
        }
    }

    /// The lend, to read for all it lends.
    pub fn into_read(self) -> SlotsRef<'a, K, T, L, H> {
        SlotsRef {
            marks: self.marks.into_read(),
            held: self.core.held,
            cells: self.cells.again(),
        }
    }

    /// How many slots hold a row, retired rows among them.
    pub fn len(&self) -> usize {
        usize::from(self.core.held)
    }

    /// Whether no slot holds a row.
    pub fn is_empty(&self) -> bool {
        self.core.held == 0
    }

    /// The live row `handle` names.
    pub fn get(&self, handle: Handle<K>) -> Option<&T> {
        self.read().get(handle)
    }

    /// Whether `handle` names a live row.
    pub fn contains(&self, handle: Handle<K>) -> bool {
        self.read().contains(handle)
    }

    /// [`SlotsRef::holds_slot`].
    pub fn holds_slot(&self, handle: Handle<K>) -> bool {
        self.read().holds_slot(handle)
    }

    /// [`SlotsRef::pinned`].
    pub fn pinned(&self, pinned: &Pinned<K>) -> Option<&T> {
        self.read().pinned(pinned)
    }

    /// [`SlotsRef::next_from`].
    pub fn next_from(&self, cursor: &mut usize) -> Option<(Handle<K>, &T)> {
        self.read().next_from(cursor)
    }

    /// [`SlotsRef::next_retired_from`].
    pub fn next_retired_from(&self, cursor: &mut usize) -> Option<(Handle<K>, &T)> {
        self.read().next_retired_from(cursor)
    }

    /// Every live row, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (Handle<K>, &T)> + '_ {
        self.read().iter()
    }

    /// The live row `handle` names, to change.
    pub fn get_mut(&mut self, handle: Handle<K>) -> Option<&mut T> {
        self.reborrow().into_mut(handle)
    }

    /// The live row `handle` names, to change for all the lend lends.
    pub fn into_mut(self, handle: Handle<K>) -> Option<&'a mut T> {
        let row = find_row(
            self.marks.read(),
            self.cells.rows,
            self.stride(),
            handle.erase(),
            false,
        )?;
        // SAFETY: the place of a live row of this table, reached through its mutable lend.
        unsafe { RowCell::<H, T>::row_at(row).as_mut() }.as_mut()
    }

    /// The live row `handle` names, found once for what the caller does with it next: read it,
    /// change it, pin it and remove it through the [`Entry`] with no second look at the handle.
    /// `None` when it names no live row.
    pub fn entry(&mut self, handle: Handle<K>) -> Option<Entry<'_, K, T, H>> {
        self.reborrow().into_entry(handle)
    }

    /// [`Self::entry`], for all the lend lends.
    pub fn into_entry(self, handle: Handle<K>) -> Option<Entry<'a, K, T, H>> {
        let row = find_row(
            self.marks.read(),
            self.cells.rows,
            self.stride(),
            handle.erase(),
            false,
        )?;
        Some(Entry {
            marks: self.marks,
            core: self.core,
            at: handle.place(),
            row,
            kind: PhantomData,
        })
    }

    /// The table's slots and the places of its rows, apart from its rows' type ([`RawSlots`]).
    pub fn raw(&mut self) -> RawSlots<'_, L> {
        self.reborrow().into_raw()
    }

    /// [`Self::raw`], for all the lend lends.
    pub fn into_raw(self) -> RawSlots<'a, L> {
        let stride = self.stride();
        RawSlots {
            marks: self.marks,
            core: self.core,
            rows: self.cells.rows,
            stride,
        }
    }

    /// Remove the row `handle` names: handed back now, or, when it is pinned, by its last unpin.
    /// `None` when it names no live row.
    pub fn remove(&mut self, handle: Handle<K>) -> Option<Removal<T>> {
        match self.raw().remove(handle.erase())? {
            // SAFETY: the place of the row whose slot was just freed, which no take reached since;
            // the row is taken out once, leaving the `None` a free slot's row holds.
            RawRemoval::Freed(row) => {
                unsafe { RowCell::<H, T>::row_at(row).as_ptr().replace(None) }.map(Removal::Taken)
            }
            RawRemoval::AfterCalls => Some(Removal::AfterCalls),
        }
    }

    /// Remove the row `handle` names and drop it where it lies, the table borrowed: no copy of the
    /// row leaves its slot. For a row whose drop may run where the table is held (a key of the
    /// session's key arena, a count's hold), never for one whose drop is a program's, which
    /// [`Self::remove`] hands back for its caller to drop with no lock held. `None` when it names
    /// no live row; [`Discarded::AfterCalls`] when it is pinned, its last unpin handing it back.
    pub fn discard(&mut self, handle: Handle<K>) -> Option<Discarded> {
        match self.raw().remove(handle.erase())? {
            // SAFETY: the place of the row whose slot was just freed, which no take reached since;
            // the assignment drops the row once where it lies and leaves the `None` a free slot's
            // row holds.
            RawRemoval::Freed(row) => {
                unsafe { *RowCell::<H, T>::row_at(row).as_ptr() = None };
                Some(Discarded::Now)
            }
            RawRemoval::AfterCalls => Some(Discarded::AfterCalls),
        }
    }

    /// Pin the live row `handle` names while what it owns is called; `None` when it names none.
    pub fn pin(&mut self, handle: Handle<K>) -> Option<Pinned<K>> {
        Core::pin(self.marks.reborrow(), handle.erase()).then_some(Pinned { handle })
    }

    /// Give back a pin: the row when it was removed while pinned and this was its last pin, for
    /// the caller to drop now that no call of it runs.
    pub fn unpin(&mut self, pinned: Pinned<K>) -> Option<T> {
        let row = self.raw().unpin(pinned.handle.erase())?;
        // SAFETY: the place of the row whose slot its last pin just freed, which no take reached
        // since; the row is taken out once, leaving the `None` of a free slot.
        unsafe { RowCell::<H, T>::row_at(row).as_ptr().replace(None) }
    }

    /// Give back the pin a row `handle` names was retired under, by its handle: the row when that
    /// was its last pin. What a table whose calls end without it held gives back once the call
    /// that ended last says the row may go.
    pub fn release(&mut self, handle: Handle<K>) -> Option<T> {
        self.unpin(Pinned { handle })
    }

    /// Give back the pin a row was retired under, the row found by an address inside it (as
    /// [`SlotsRef::row_over`] finds a live one): the row when that was its last pin. What the
    /// end of a call that kept only where its row lies gives back, as [`Self::release`] gives back
    /// by a handle. `None` for an address no retired row covers, the table left as it was. `at`
    /// is only compared with where the rows lie, never read through, so any address may be given.
    pub fn release_over(&mut self, at: *const u8) -> Option<T> {
        let row = self.raw().release_over(at as usize)?;
        // SAFETY: as in `Self::unpin`.
        unsafe { RowCell::<H, T>::row_at(row).as_ptr().replace(None) }
    }

    /// A free slot taken for one row ([`Vacant`]), or `None`, nothing taken, when no slot is
    /// free: an insert in two steps, for a caller that refuses the row on more than the table's
    /// room and moves nothing the row would hold before it knows the row is kept. A slot is added
    /// by the table's own take ([`SlotMap::vacant_in`]).
    pub fn vacant(&mut self) -> Option<Vacant<'_, K, T, H>> {
        self.reborrow().into_vacant()
    }

    /// [`Self::vacant`], for all the lend lends.
    pub fn into_vacant(mut self) -> Option<Vacant<'a, K, T, H>> {
        let stride = self.stride();
        let (handle, place) = RawSlots {
            marks: self.marks.reborrow(),
            core: &mut *self.core,
            rows: self.cells.rows,
            stride,
        }
        .take()?;
        Some(Vacant {
            raw: RawVacant {
                marks: self.marks,
                core: self.core,
                handle,
                place,
            },
            kind: PhantomData,
        })
    }

    /// Keep `value` in a free slot: its handle, or `value` back when no slot is free.
    pub fn insert(&mut self, value: T) -> Result<Handle<K>, CapacityFull<T>> {
        self.insert_with(value, core::convert::identity)
            .map_err(CapacityFull)
    }

    /// Keep the row `make` builds of `parts` in a free slot: its handle, or `parts` back, with
    /// `make` not called, when no slot is free. A caller whose row holds what the refusal hands
    /// back builds it only once a slot was found, and so has no row to take apart on a refusal.
    pub fn insert_with<A>(&mut self, parts: A, make: impl FnOnce(A) -> T) -> Result<Handle<K>, A> {
        self.insert_with_row(parts, make).map(|(handle, _)| handle)
    }

    /// [`Self::insert_with`], handing back the row as it was kept beside its handle, for a caller
    /// that reads it next with no second look at the handle.
    pub fn insert_with_row<A>(
        &mut self,
        parts: A,
        make: impl FnOnce(A) -> T,
    ) -> Result<(Handle<K>, &T), A> {
        self.reborrow().into_insert_with_row(parts, make)
    }

    /// [`Self::insert_with_row`], the row borrowed for all the lend lends.
    pub fn into_insert_with_row<A>(
        self,
        parts: A,
        make: impl FnOnce(A) -> T,
    ) -> Result<(Handle<K>, &'a T), A> {
        match self.into_vacant() {
            Some(vacant) => Ok(vacant.insert(make(parts))),
            None => Err(parts),
        }
    }

    /// The retired row `handle` names, held in its slot by a pin since it was removed, to change
    /// where it lies: [`SlotsRef::retired`] for the holder of that pin, which changes it once no
    /// call reads it.
    pub fn retired_mut(&mut self, handle: Handle<K>) -> Option<&mut T> {
        let slot = self.marks.read().get(handle.place())?;
        if slot.state != State::RETIRED || slot.named() != handle.generation() {
            return None;
        }
        // SAFETY: the place of a slot made, which has a row, reached through the table's mutable lend.
        let row = unsafe {
            RowCell::<H, T>::row_at(self.cells.rows.row(
                self.marks.at,
                handle.place(),
                self.stride(),
            ))
            .as_mut()
        };
        row.as_mut()
    }

    /// The handle of the retired row over the address `at`, as [`SlotsRef::row_over`] finds a
    /// live one. `None` for an address no retired row covers; `at` is only compared with where
    /// the rows lie, never read through.
    pub fn retired_handle_over(&self, at: *const u8) -> Option<Handle<K>> {
        // SAFETY: the lend's rows are the column of the table whose made slots are `marks`.
        let place = unsafe {
            self.cells
                .rows
                .place_over(self.marks.at, at as usize, self.stride())?
        };
        let slot = self.marks.read().get(place)?;
        (slot.state == State::RETIRED)
            .then(|| Handle::at(place, slot.named()))
            .flatten()
    }

    /// The live row at `place`, whatever its generation, with its handle, to change:
    /// [`SlotsRef::live_handle_at`] for a reader that changes the row.
    pub(crate) fn live_handle_at_mut(&mut self, place: usize) -> Option<(Handle<K>, &mut T)> {
        let slot = self.marks.read().get(place)?;
        if slot.state != State::LIVE {
            return None;
        }
        let handle = Handle::at(place, slot.named())?;
        // SAFETY: `place` is a slot made, which has a row, reached through the table's mutable lend.
        let row = unsafe {
            RowCell::<H, T>::row_at(self.cells.rows.row(self.marks.at, place, self.stride()))
                .as_mut()
        };
        Some((handle, row.as_mut()?))
    }

    /// Every live row with its place and its handle, in slot order, to change.
    pub(crate) fn live_handles_mut(
        &mut self,
    ) -> impl Iterator<Item = (usize, Handle<K>, &mut T)> + '_ {
        self.iter_mut()
            .map(|(handle, row)| (handle.place(), handle, row))
    }

    /// Every live row, in slot order, to change: the walk every table shares.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Handle<K>, &mut T)> + '_ {
        self.reborrow().into_iter_mut()
    }

    /// [`Self::iter_mut`], the rows borrowed for all the lend lends.
    pub fn into_iter_mut(self) -> impl Iterator<Item = (Handle<K>, &'a mut T)> + 'a {
        let stride = self.stride();
        let marks = self.marks.into_read();
        let rows = self.cells.rows;
        let mut cursor = 0;
        core::iter::from_fn(move || loop {
            let (bits, row) = next_row(marks, rows, stride, &mut cursor, State::LIVE)?;
            // SAFETY: the place of a live row of this table, reached through its mutable lend,
            // which the walk holds for as long as the rows it hands out; the walk hands each row
            // out once, as it moves past each slot once.
            if let Some(row) = unsafe { RowCell::<H, T>::row_at(row).as_mut() }.as_mut() {
                return Some((Handle::of(bits), row));
            }
        })
    }
}

/// A live row of a table, found by its handle once ([`SlotsMut::entry`]): what is done with it
/// through here is done to the slot that one look found.
pub struct Entry<'a, K, T, H = ()> {
    marks: MarksMut<'a>,
    core: &'a mut Core,
    at: usize,
    /// The place of the row's `Option` in the rows column, as the look found it: what the entry
    /// reads and takes the row through, so it reads no column again.
    row: NonNull<u8>,
    kind: LendOf<K, (&'a mut T, &'a H)>,
}

impl<K, T, H> Entry<'_, K, T, H> {
    /// The row.
    pub fn get(&self) -> Option<&T> {
        // SAFETY: the place of the live row the entry found, read while the entry borrows the
        // table.
        unsafe { RowCell::<H, T>::row_at(self.row).as_ref() }.as_ref()
    }

    /// The row, to change.
    pub fn get_mut(&mut self) -> Option<&mut T> {
        // SAFETY: the place of the live row the entry found, found through the table's mutable
        // lend, and changed while the entry borrows it.
        unsafe { RowCell::<H, T>::row_at(self.row).as_mut() }.as_mut()
    }

    /// The head the row's slot keeps beside it ([`SlotsRef::get_headed`]).
    pub fn head(&self) -> NonNull<H> {
        RowCell::<H, T>::head_at(self.row)
    }

    /// The whole generation of the row, of which its handle names the low half
    /// ([`Slots::live_generation`]).
    pub fn generation(&self) -> u32 {
        // The look found the slot in this column.
        self.marks
            .read()
            .get(self.at)
            .map_or(0, |slot| slot.generation)
    }

    /// Pin the row while what it owns is called, as [`SlotsMut::pin`] does; `false` when its pins
    /// are at their count's end. The pin is given back by the row's handle
    /// ([`SlotsMut::release`]).
    pub fn pin(&mut self) -> bool {
        Core::pin_at(self.marks.reborrow(), self.at)
    }

    /// Remove the row, as [`SlotsMut::remove`] does: handed back now, or by its last unpin when it
    /// is pinned.
    pub fn remove(self) -> Option<Removal<T>> {
        self.remove_for(|row| row)
    }

    /// [`Self::remove`], what `part` keeps of a row handed back now in place of the row, the rest let
    /// go of here ([`Removal::map`]).
    // Compiled into its caller, so what is not kept of a long row is moved through no frame.
    #[inline(always)]
    pub fn remove_for<U>(self, part: impl FnOnce(T) -> U) -> Option<Removal<U>> {
        match self.core.retire_at(self.marks, self.at)? {
            // SAFETY: the place of the row whose slot was just freed, which no take reached
            // since; the row is taken out once, leaving the `None` a free slot's row holds.
            Retired::Now(_) => unsafe { RowCell::<H, T>::row_at(self.row).as_ptr().replace(None) }
                .map(|row| Removal::Taken(part(row))),
            Retired::Deferred => Some(Removal::AfterCalls),
        }
    }

    /// Remove the row and drop it where it lies, as [`SlotsMut::discard`] does.
    pub fn discard(self) -> Option<Discarded> {
        match self.core.retire_at(self.marks, self.at)? {
            Retired::Now(_) => {
                // SAFETY: as in `remove`; the assignment drops the row once where it lies.
                unsafe { *RowCell::<H, T>::row_at(self.row).as_ptr() = None };
                Some(Discarded::Now)
            }
            Retired::Deferred => Some(Discarded::AfterCalls),
        }
    }
}

/// A slot of a table taken for one row, holding `None` until [`Self::insert`] writes the row
/// there ([`SlotsMut::vacant`]). While it stands it borrows the table, so no walk of the table meets
/// the slot without its row. Dropped unwritten, the slot is free again, at its next generation.
pub struct Vacant<'a, K, T, H = ()> {
    raw: RawVacant<'a>,
    kind: LendOf<K, (&'a mut T, &'a H)>,
}

impl<'a, K, T, H> Vacant<'a, K, T, H> {
    /// The slot as one of a table of rows of `Of`, named by kind `Named`: its own table's, which
    /// a body that takes a slot of one of several tables answers apart from its rows' type.
    ///
    /// # Safety
    /// The slot is written, if at all, as one of the table it was taken of.
    pub(crate) unsafe fn retyped<Named, Of>(self) -> Vacant<'a, Named, Of, H> {
        let taken = core::mem::ManuallyDrop::new(self);
        // SAFETY: the one read of the slot taken, which `taken` never drops.
        let raw = unsafe { core::ptr::read(&taken.raw) };
        Vacant {
            raw,
            kind: PhantomData,
        }
    }

    /// The handle the row will have once written, read before it is.
    pub fn handle(&self) -> Handle<K> {
        self.raw.handle.tag()
    }

    /// The slot, taken at generation `least` or a later one: its row's handle is of no generation
    /// before it.
    pub(crate) fn at_least_generation(mut self, least: u16) -> Self {
        let RawVacant { marks, handle, .. } = &mut self.raw;
        let place = handle.place();
        if handle.generation() < least {
            if let Some(slot) = marks.get_mut(place) {
                slot.generation = slot.generation.saturating_add(u32::from(least));
                *handle = RawHandle::at(place, slot.named()).unwrap_or(*handle);
            }
        }
        self
    }

    /// The head the slot keeps beside its row ([`SlotHead`]), for the table that names it to write
    /// its parts before it puts the row: by the slot's place, which the table's borrow reaches
    /// alone, but for the parts a holder of the slot's last row changes at its address.
    pub fn head(&self) -> NonNull<H> {
        RowCell::<H, T>::head_at(self.raw.place)
    }

    /// Write `row` in the slot: its handle, and the row as it was kept.
    pub fn insert(self, row: T) -> (Handle<K>, &'a T) {
        // Written, the slot is the row's: it is not freed as an unwritten one is.
        let taken = core::mem::ManuallyDrop::new(self);
        // SAFETY: the place of the cell of the slot `SlotsMut::vacant` took.
        let place = unsafe { RowCell::<H, T>::row_at(taken.raw.place) }.as_ptr();
        // SAFETY: `place` is the row's place in the slot `SlotsMut::vacant` took, which holds
        // `None` and which nothing else reaches while the table is borrowed for `'a`: the row is
        // written once, with nothing dropped under it, and the answer borrows the table for `'a`.
        unsafe {
            place.write(Some(row));
            (taken.raw.handle.tag(), (*place).as_ref().unwrap_unchecked())
        }
    }
}

impl<K, T, H> Drop for Vacant<'_, K, T, H> {
    fn drop(&mut self) {
        // Never written: the place still holds `None`, so the slot is freed with nothing dropped.
        self.raw
            .core
            .free(self.raw.marks.reborrow(), self.raw.handle.place());
    }
}

/// The tests' face of a table that keeps its rows itself: each operation lends it its rows
/// (nothing) and makes the one call, as a set's operation does.
#[cfg(test)]
impl<K, T, const N: usize, P: Storage> SlotMap<K, T, N, P>
where
    P::SlotColumns<RowCell<(), T>, N>: SlotColumns<RowCell<(), T>, Lend = ()>,
{
    pub(crate) fn insert(&mut self, value: T) -> Result<Handle<K>, CapacityFull<T>> {
        self.lend_for_insert(Default::default()).insert(value)
    }

    pub(crate) fn insert_with<A>(
        &mut self,
        parts: A,
        make: impl FnOnce(A) -> T,
    ) -> Result<Handle<K>, A> {
        self.lend_for_insert(Default::default())
            .insert_with(parts, make)
    }

    pub(crate) fn vacant(&mut self) -> Option<Vacant<'_, K, T>> {
        self.vacant_in(Default::default())
    }

    pub(crate) fn get(&self, handle: Handle<K>) -> Option<&T> {
        self.lend_ref(Default::default()).get(handle)
    }

    pub(crate) fn get_mut(&mut self, handle: Handle<K>) -> Option<&mut T> {
        self.lend(Default::default()).into_mut(handle)
    }

    pub(crate) fn entry(&mut self, handle: Handle<K>) -> Option<Entry<'_, K, T>> {
        self.lend(Default::default()).into_entry(handle)
    }

    pub(crate) fn contains(&self, handle: Handle<K>) -> bool {
        self.lend_ref(Default::default()).contains(handle)
    }

    pub(crate) fn holds_slot(&self, handle: Handle<K>) -> bool {
        self.lend_ref(Default::default()).holds_slot(handle)
    }

    pub(crate) fn remove(&mut self, handle: Handle<K>) -> Option<Removal<T>> {
        self.lend(Default::default()).remove(handle)
    }

    pub(crate) fn discard(&mut self, handle: Handle<K>) -> Option<Discarded> {
        self.lend(Default::default()).discard(handle)
    }

    pub(crate) fn pin(&mut self, handle: Handle<K>) -> Option<Pinned<K>> {
        self.lend(Default::default()).pin(handle)
    }

    pub(crate) fn pinned(&self, pinned: &Pinned<K>) -> Option<&T> {
        self.lend_ref(Default::default()).pinned(pinned)
    }

    pub(crate) fn unpin(&mut self, pinned: Pinned<K>) -> Option<T> {
        self.lend(Default::default()).unpin(pinned)
    }

    pub(crate) fn release(&mut self, handle: Handle<K>) -> Option<T> {
        self.lend(Default::default()).release(handle)
    }

    pub(crate) fn release_over(&mut self, at: *const u8) -> Option<T> {
        self.lend(Default::default()).release_over(at)
    }

    pub(crate) fn rank_of(&self, handle: Handle<K>) -> Option<usize> {
        self.lend_ref(Default::default()).rank_of(handle)
    }

    pub(crate) fn slots(&self) -> Slots<'_> {
        self.lend_ref(Default::default()).slots()
    }

    pub(crate) fn nth_live(&self, rank: usize) -> Option<(Handle<K>, &T)> {
        self.lend_ref(Default::default()).nth_live(rank)
    }

    pub(crate) fn next_from(&self, cursor: &mut usize) -> Option<(Handle<K>, &T)> {
        self.lend_ref(Default::default()).next_from(cursor)
    }

    pub(crate) fn next_retired_from(&self, cursor: &mut usize) -> Option<(Handle<K>, &T)> {
        self.lend_ref(Default::default()).next_retired_from(cursor)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (Handle<K>, &T)> + '_ {
        self.lend_ref(Default::default()).iter()
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (Handle<K>, &mut T)> + '_ {
        self.lend(Default::default()).into_iter_mut()
    }

    pub(crate) fn handle_over(&self, at: *const u8) -> Option<Handle<K>> {
        self.lend_ref(Default::default())
            .row_over(at)
            .map(|(handle, _)| handle)
    }

    pub(crate) fn raw(&mut self) -> RawSlots<'_, P::Layout> {
        self.lend(Default::default()).into_raw()
    }

    pub(crate) fn raw_for_insert(&mut self) -> RawSlots<'_, P::Layout> {
        self.lend_for_insert(Default::default()).into_raw()
    }
}

#[cfg(test)]
mod tests;
