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
//! A row whose callback is being called is pinned ([`SlotMap::pin`]). Removing a pinned row
//! retires it: it leaves every lookup and iteration at once, keeps its slot and its generation, and
//! is handed back by the last [`SlotMap::unpin`], so whatever it owns is dropped after the last call
//! of it has returned (P11).
//!
//! # One untyped core
//!
//! The free list, the generations, the pins and the bound are kept in a column of metadata and
//! decided by one core that knows nothing of the rows' type, compiled once for every table
//! (P5). Beside it lies a column of `Option<T>`, whose rows the core finds by place and stride
//! alone ([`RawSlots`]): taking a slot, finding a row and removing one are bodies of no type, which
//! a caller that names a table by a value and not by a type reaches every table through, and what
//! is typed is the cast of a place to its row and the growing of the columns. Both columns are `BoundedVec`s of the storage policy `P`: lent from the
//! session's arena at its open on the lent policy ([`SlotMap::lent`]), fixed on the static one,
//! growable on the heap one, where `N` is advisory as it is for every table of that policy and
//! the bound is the one [`SlotMap::limit_to`] sets, or [`MAX_SLOTS`]. A table at its bound
//! refuses an insert and hands the value back; nothing grows past it (P3).
//!
//! [`Handle`]: crate::slot_map::Handle
//! [`SlotMap::pin`]: crate::slot_map::SlotMap::pin
//! [`SlotMap::unpin`]: crate::slot_map::SlotMap::unpin
//! [`SlotMap::lent`]: crate::slot_map::SlotMap::lent
//! [`SlotMap::limit_to`]: crate::slot_map::SlotMap::limit_to
//! [`MAX_SLOTS`]: crate::slot_map::MAX_SLOTS
//! [`RawSlots`]: crate::slot_map::RawSlots

use core::fmt;
use core::marker::PhantomData;
use core::num::{NonZeroU16, NonZeroU32};

use crate::bounded::{
    first_erased, has_room_erased, push_erased, Arena, BoundedVec, CapacityFull, LaidOut,
    LendRefused, Lent, LentSeq, Profile, SeqBacking, SeqPlace, Storage, TableLender, ZeroEmpty,
    ZeroSeqs, ARENA_ALIGN,
};
use core::mem::MaybeUninit;
use core::ptr::NonNull;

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

/// A row of a slot map whose kind is `K`, for as long as the row is in it.
pub struct Handle<K> {
    index: NonZeroU16,
    generation: u16,
    kind: PhantomData<fn() -> K>,
}

impl<K> Handle<K> {
    /// The handle of the row at `at`, taken at `generation`; `None` past [`MAX_SLOTS`].
    fn at(at: usize, generation: u16) -> Option<Self> {
        let index = u16::try_from(at.checked_add(1)?).ok()?;
        Some(Self {
            index: NonZeroU16::new(index)?,
            generation,
            kind: PhantomData,
        })
    }

    /// The place of the row in its table.
    pub(crate) fn place(self) -> usize {
        usize::from(self.index.get()).saturating_sub(1)
    }

    /// The handle as one word, for a C handle to keep: the index in the low half, the generation
    /// in the high half. Never zero.
    pub fn to_bits(self) -> NonZeroU32 {
        let bits = u32::from(self.generation).wrapping_shl(16) | u32::from(self.index.get());
        // The low half is the index, which is never zero, so the word is not.
        NonZeroU32::new(bits).unwrap_or(NonZeroU32::MIN)
    }

    /// The handle a word of [`Self::to_bits`] holds; `None` for a word whose index half is zero,
    /// which no handle writes.
    pub fn from_bits(bits: NonZeroU32) -> Option<Self> {
        let word = bits.get();
        Some(Self {
            index: NonZeroU16::new((word & 0xFFFF) as u16)?,
            generation: word.wrapping_shr(16) as u16,
            kind: PhantomData,
        })
    }

    /// The handle apart from its table's kind: what the bodies every table shares name a row by
    /// ([`RawSlots`]).
    pub fn erase(self) -> RawHandle {
        self.tag()
    }

    /// The same row named as a row of the table whose kind is `J`: for a table's own typed face,
    /// which hands back as its own the handle its untyped core answered.
    pub(crate) fn tag<J>(self) -> Handle<J> {
        Handle {
            index: self.index,
            generation: self.generation,
            kind: PhantomData,
        }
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
        self.index == other.index && self.generation == other.generation
    }
}

impl<K> Eq for Handle<K> {}

impl<K> fmt::Debug for Handle<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Handle({}@{})", self.index, self.generation)
    }
}

/// A table's slots apart from its rows: how many it holds and where its live rows lie, read with
/// one body for every table whatever its rows are ([`SlotMap::slots`]). A row is named by the bits
/// of its handle ([`Handle::to_bits`]), so a caller that reads tables of several kinds in one
/// order names a row of any of them by one value.
#[derive(Clone, Copy, Debug)]
pub struct Slots<'a> {
    meta: &'a [Meta],
    held: u16,
    /// The kinds whose rows are the table's: a table of several kinds names the rows of some
    /// of them ([`KindSlots::slots`]), and no slot of another kind is among them.
    kinds: KindMask,
}

impl Slots<'_> {
    /// The slots of a table a build keeps none of: no row.
    pub const NONE: Slots<'static> = Slots {
        meta: &[],
        held: 0,
        kinds: KindMask::NONE,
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
    /// of its handle: [`SlotMap::rank_of`] of it. `None` when it names none.
    pub fn rank_of(self, row: NonZeroU32) -> Option<usize> {
        let at = self.find(row, false)?;
        Some(Core::rank(self.meta, at, self.kinds))
    }

    /// Whether a slot holds the row `row` names, `row` the bits of its handle, live or retired
    /// while it is pinned: [`SlotMap::holds_slot`] of it.
    pub fn holds(self, row: NonZeroU32) -> bool {
        self.find(row, true).is_some()
    }

    /// The bits of the handle of the live row at `rank` in slot order: the row
    /// [`SlotMap::nth_live`] finds.
    pub fn nth_live(self, rank: usize) -> Option<NonZeroU32> {
        let (at, generation) = Core::nth_live(self.meta, rank, self.kinds)?;
        Handle::<()>::at(at, generation).map(Handle::to_bits)
    }

    /// The place of the slot that holds the row `row` names, live or with `retired_too` retired,
    /// when the row is of one of the table's kinds.
    fn find(self, row: NonZeroU32, retired_too: bool) -> Option<usize> {
        let handle = Handle::<()>::from_bits(row)?;
        let at = Core::find(self.meta, handle.place(), handle.generation, retired_too)?;
        self.meta
            .get(at)
            .filter(|slot| self.kinds.holds(slot.kind))
            .map(|_| at)
    }
}

/// A row pinned by a call of what it owns: handed back to [`SlotMap::unpin`] when the call has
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
    /// [`SlotMap::unpin`] hands it back.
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

/// What discarding a row did ([`SlotMap::discard`], [`Entry::discard`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discarded {
    /// The row was dropped where it lay, and its slot is free.
    Now,
    /// The row is pinned: it is retired, gone from every lookup, and the last
    /// [`SlotMap::unpin`] hands it back, as it hands back a row [`SlotMap::remove`] retired.
    AfterCalls,
}

/// What a slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// No row: the slot is on the free list.
    Free,
    /// A row the table names.
    Live,
    /// A row removed while pinned, kept until its last pin is given back.
    Retired,
}

/// One slot's metadata, apart from its row so the core reads no row.
#[derive(Clone, Copy, Debug)]
struct Meta {
    generation: u16,
    /// The link of the next free slot ([`link`]), or [`NIL`], while the slot is free; in a table
    /// whose rows lie in a column of their kind's ([`KindSlots`]), the place of the slot's row
    /// there while the slot holds it, live or retired.
    next: u16,
    pins: u16,
    state: State,
    /// The kind of the row the slot holds, or held last: its place among the table's counts of
    /// rows by kind ([`SlotMap::held_of`]), `0` in a table of one kind. Kept in the byte the
    /// other fields leave, so a slot's metadata is no larger for it.
    kind: u8,
}

impl Meta {
    /// A slot added after every slot there was, holding no row until it is taken from the free
    /// list it is put on ([`Core::adopt`]).
    const FREED: Self = Self {
        generation: 0,
        next: NIL,
        pins: 0,
        state: State::Free,
        kind: 0,
    };
}

// The kind rides in the byte the other fields leave: a slot of a table of several kinds costs
// what a slot of a table of one costs.
const _: () = assert!(core::mem::size_of::<Meta>() == 8);

/// A set of the kinds of row a table of several kinds holds, a bit a kind: what a walk of some of
/// them reads off each slot's metadata ([`SlotMap::next_in_kinds`]), so it reads no row of another
/// kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KindMask(u16);

impl KindMask {
    /// Every kind: the walk of the whole table.
    pub const ALL: Self = Self(u16::MAX);
    /// No kind: a walk of it hands no row.
    pub const NONE: Self = Self(0);

    /// The kind `kind` alone; no kind for one past the set's bits.
    pub const fn of(kind: u8) -> Self {
        Self(if kind < 16 { 1 << kind } else { 0 })
    }

    /// The kinds of this set and of `other`.
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// The set's bits, a bit a kind: what a column of the kinds of this set is typed by
    /// ([`KindColumn`]).
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Whether `kind` is in the set.
    const fn holds(self, kind: u8) -> bool {
        Self::of(kind).0 & self.0 != 0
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
    /// The link of the first free slot ([`link`]), or [`NIL`].
    free: u16,
    /// The slots that hold a row, retired ones among them.
    held: u16,
    /// The most slots that may hold a row at once, its bits inverted: zero is no bound but the
    /// columns' own room, so a table of all zero bytes is bound by the rows it was placed.
    unlimit: u16,
}

// SAFETY: a core of zero bytes has no free slot, holds none and is bound only by its columns.
unsafe impl crate::bounded::ZeroEmpty for Core {}

impl Core {
    /// A core of no rows, holding at most `rows`.
    fn new(rows: usize) -> Self {
        let mut core = Self {
            free: NIL,
            held: 0,
            unlimit: 0,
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
    /// Untyped and over the column as a slice, so it is one body for every table of every policy
    /// and bound, where each insert inlined the slot's bookkeeping of its own.
    #[inline(never)]
    fn take_free(
        &mut self,
        meta: &mut [Meta],
        held_of: &mut [u16],
        kind: u8,
    ) -> Option<(usize, u16)> {
        if self.held >= self.limit() {
            return None;
        }
        let at = linked(self.free)?;
        let slot = meta.get_mut(at)?;
        self.free = slot.next;
        slot.next = NIL;
        slot.pins = 0;
        slot.state = State::Live;
        slot.kind = kind;
        self.held = self.held.saturating_add(1);
        if let Some(held) = held_of.get_mut(usize::from(kind)) {
            *held = held.saturating_add(1);
        }
        Some((at, slot.generation))
    }

    /// Put the slot at `at`, just added after every slot there was, on the free list, at the
    /// generation it was added at.
    fn adopt(&mut self, meta: &mut [Meta], at: usize) {
        if let Some(slot) = meta.get_mut(at) {
            slot.state = State::Free;
            slot.next = self.free;
            self.free = link(at);
        }
    }

    /// `place`, when its slot holds a live row taken at `generation`, or with `retired_too` a
    /// retired one.
    #[inline(never)]
    fn find(meta: &[Meta], place: usize, generation: u16, retired_too: bool) -> Option<usize> {
        let slot = meta.get(place)?;
        let named = slot.generation == generation
            && (slot.state == State::Live || (retired_too && slot.state == State::Retired));
        named.then_some(place)
    }

    /// The kind of the live row at `place` taken at `generation`.
    fn kind_of(meta: &[Meta], place: usize, generation: u16) -> Option<u8> {
        let at = Self::find(meta, place, generation, false)?;
        meta.get(at).map(|slot| slot.kind)
    }

    /// Put the slot at `at` back on the free list, its row's kind counted one fewer.
    fn free(&mut self, meta: &mut [Meta], held_of: &mut [u16], at: usize) {
        let Some(slot) = meta.get_mut(at) else {
            return;
        };
        if let Some(held) = held_of.get_mut(usize::from(slot.kind)) {
            *held = held.saturating_sub(1);
        }
        slot.state = State::Free;
        slot.pins = 0;
        slot.generation = slot.generation.wrapping_add(1);
        slot.next = self.free;
        self.free = link(at);
        self.held = self.held.saturating_sub(1);
    }

    /// Remove the live row at `place` taken at `generation`: freed now, or retired while pinned.
    #[inline(never)]
    fn retire(
        &mut self,
        meta: &mut [Meta],
        held_of: &mut [u16],
        place: usize,
        generation: u16,
    ) -> Option<Retired> {
        let at = Self::find(meta, place, generation, false)?;
        self.retire_at(meta, held_of, at)
    }

    /// [`Self::retire`] of the live row at `at`, found already.
    #[inline(never)]
    fn retire_at(&mut self, meta: &mut [Meta], held_of: &mut [u16], at: usize) -> Option<Retired> {
        let slot = meta.get_mut(at)?;
        if slot.pins == 0 {
            self.free(meta, held_of, at);
            Some(Retired::Now(at))
        } else {
            slot.state = State::Retired;
            Some(Retired::Deferred)
        }
    }

    /// Pin the live row at `place` taken at `generation`; `false` when it names none or its pins
    /// are at their count's end.
    #[inline(never)]
    fn pin(meta: &mut [Meta], place: usize, generation: u16) -> bool {
        Self::find(meta, place, generation, false).is_some_and(|at| Self::pin_at(meta, at))
    }

    /// [`Self::pin`] of the live row at `at`, found already.
    #[inline(never)]
    fn pin_at(meta: &mut [Meta], at: usize) -> bool {
        let Some(slot) = meta.get_mut(at) else {
            return false;
        };
        match slot.pins.checked_add(1) {
            Some(pins) => {
                slot.pins = pins;
                true
            }
            None => false,
        }
    }

    /// Give back a pin of the row at `place` taken at `generation`.
    #[inline(never)]
    fn unpin(
        &mut self,
        meta: &mut [Meta],
        held_of: &mut [u16],
        place: usize,
        generation: u16,
    ) -> Option<Unpinned> {
        let at = Self::find(meta, place, generation, true)?;
        let slot = meta.get_mut(at)?;
        slot.pins = slot.pins.checked_sub(1)?;
        if slot.pins == 0 && slot.state == State::Retired {
            self.free(meta, held_of, at);
            Some(Unpinned::Freed(at))
        } else {
            Some(Unpinned::Held)
        }
    }

    /// How many slots before `place` hold a live row of a kind in `kinds`: the rank of a live row
    /// at `place` in slot order among those kinds' rows, the order every table walks its rows in.
    #[inline(never)]
    fn rank(meta: &[Meta], place: usize, kinds: KindMask) -> usize {
        meta.iter()
            .take(place)
            .filter(|slot| slot.state == State::Live && kinds.holds(slot.kind))
            .count()
    }

    /// The place and the generation of the live row of a kind in `kinds` at `rank` in slot order.
    #[inline(never)]
    fn nth_live(meta: &[Meta], rank: usize, kinds: KindMask) -> Option<(usize, u16)> {
        meta.iter()
            .enumerate()
            .filter(|(_, slot)| slot.state == State::Live && kinds.holds(slot.kind))
            .nth(rank)
            .map(|(at, slot)| (at, slot.generation))
    }
}

/// The head of a slot table laid in one span of an arena whose rows the tables of many owners hold
/// in chains ([`ChainSlots`]): a lent slot map's two columns and core, as [`SlotMap`] of the lent
/// policy holds them, how many rows the span has, the most held at once and the takes refused.
struct ChainHead {
    core: Core,
    meta: BoundedVec<Meta, MAX_SLOTS, Lent>,
    rows: BoundedVec<u8, MAX_SLOTS, Lent>,
    room: u16,
    peak: u16,
    refused: u16,
}

/// The bytes of a chain table's head: one span of an arena, so the column of metadata after it
/// starts on an arena's alignment.
const CHAIN_HEAD_BYTES: usize = match Arena::span(core::mem::size_of::<ChainHead>()) {
    Some(bytes) => bytes,
    // Never taken: the assertion below stops the build that would take it.
    None => usize::MAX,
};

// A chain table's head fits the address space, or the build does not compile.
const _: () = assert!(
    Arena::span(core::mem::size_of::<ChainHead>()).is_some(),
    "a chain table's head fits the address space"
);

/// The most slots a chain table holds: a slot's link is its place counted from one, a `u16`.
pub const MAX_CHAIN_SLOTS: usize = MAX_SLOTS.saturating_sub(1);

/// A slot table laid in one span of an arena whose rows the tables of many owners hold, each the
/// rows it holds in a chain through the slots' metadata: a relation every face of a session
/// shares, a face's table the chain of the rows its peer holds (`crate::row_pool`). It is a slot
/// map of the lent policy whose head lies in its own span: the same two lent columns and core, its
/// slots taken, added and freed by the same bodies as every lent and region table's
/// (`take_lent_slot`, `Core::free`). A live slot's link, which a free slot spends on the free list,
/// names the next row of its chain. No handle names a row of it and no row is pinned: an owner
/// reaches its rows by its chain.
///
/// The span holds the head (`CHAIN_HEAD_BYTES`), then the column of metadata, then the rows,
/// `stride` bytes each, each part starting on an arena's alignment; a slot is written the first
/// time it is added, so the pages of slots never taken stay unwritten.
///
/// Invariant: `base` is the start of a span an arena lent, aligned to [`ARENA_ALIGN`] and
/// [`Self::bytes`] long for the stride every caller passes, its head written over the rest of the
/// span, alive for as long as anything names it (`Arena::over`'s contract); it is reached by one
/// thread at a time, and no reference to its head outlives the call that made it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ChainSlots {
    base: NonNull<u8>,
}

impl ChainSlots {
    /// The bytes a chain table of `rows` rows of `stride` bytes takes in an arena. `None` past
    /// [`MAX_CHAIN_SLOTS`] or the address space.
    pub const fn bytes(rows: usize, stride: usize) -> Option<usize> {
        let laid = match rows.checked_mul(stride) {
            Some(laid) => match Arena::span(laid) {
                Some(laid) => laid,
                None => return None,
            },
            None => return None,
        };
        match Self::rows_at(rows) {
            Some(before) => before.checked_add(laid),
            None => None,
        }
    }

    /// Where the rows of a chain table of `rows` rows start in its span: past its head and its
    /// column of metadata. `None` past [`MAX_CHAIN_SLOTS`].
    const fn rows_at(rows: usize) -> Option<usize> {
        if rows > MAX_CHAIN_SLOTS {
            return None;
        }
        // At most `MAX_CHAIN_SLOTS` slots of a few bytes each: no product or sum here wraps.
        match Arena::span(rows.wrapping_mul(core::mem::size_of::<Meta>())) {
            Some(meta) => Some(CHAIN_HEAD_BYTES.wrapping_add(meta)),
            None => None,
        }
    }

    /// A chain table of `rows` rows of `stride` bytes lent from `arena`, none held. Refused,
    /// taking nothing, past what is left, past [`MAX_CHAIN_SLOTS`] or past the address space.
    #[inline(never)]
    pub fn lent(arena: &mut Arena, rows: usize, stride: usize) -> Result<Self, LendRefused> {
        const {
            assert!(
                core::mem::align_of::<ChainHead>() <= ARENA_ALIGN
                    && core::mem::align_of::<Meta>() <= ARENA_ALIGN,
                "a chain table's head asks for more alignment than an arena's spans start on"
            )
        };
        let base = arena.lend_span(Self::bytes(rows, stride))?;
        // `bytes` answered, so `rows_at` does too, below the span's bytes.
        let rows_at = Self::rows_at(rows).unwrap_or(0);
        // SAFETY: the span is the arena's next, aligned to `ARENA_ALIGN` (at least the head's and a
        // slot's metadata's), `bytes` long and lent to nothing before: the head at its start, the
        // column of `rows` slots' metadata past it and the `rows` rows of `stride` bytes at
        // `rows_at`, apart, none holding a value; `bytes` answered, so `rows` fits a `u16`.
        unsafe {
            base.cast::<ChainHead>().as_ptr().write(ChainHead {
                core: Core::new(rows),
                meta: BoundedVec::lent_over(base.add(CHAIN_HEAD_BYTES).cast::<Meta>(), rows as u32),
                rows: BoundedVec::lent_over(base.add(rows_at), rows as u32),
                room: rows as u16,
                peak: 0,
                refused: 0,
            });
        }
        Ok(Self { base })
    }

    /// The head, for `work` alone.
    fn with<R>(self, work: impl FnOnce(&mut ChainHead) -> R) -> R {
        // SAFETY: the invariant: the head lies at `base`, written; one thread reaches the table at
        // a time and the reference does not outlive `work`.
        work(unsafe { &mut *self.base.cast::<ChainHead>().as_ptr() })
    }

    /// A slot for a row of `stride` bytes, held from now on and the last of no chain: off the free
    /// list, or else a slot added after the last, as every lent table takes one
    /// (`take_lent_slot`); `None`, counted, when the table holds every row it may. The row holds
    /// no item.
    #[inline(never)]
    pub fn take(self, stride: usize) -> Option<u16> {
        self.with(|head| {
            let taken = match (head.rows.lent_rows(), head.meta.as_lent()) {
                // SAFETY: `rows` is the head's rows column, a lent table of rows of `stride` bytes
                // (the invariant), reached by nothing else during the call; a chain's row holds
                // nothing until its owner writes its item, so a slot added writes nothing there.
                (Some(rows), Some(meta)) => unsafe {
                    take_lent_slot(
                        &mut head.core,
                        &mut [],
                        0,
                        meta,
                        rows,
                        stride,
                        write_nothing,
                    )
                },
                _ => None,
            };
            match taken {
                Some((handle, _)) => {
                    head.peak = head.peak.max(head.core.held);
                    // Below `MAX_CHAIN_SLOTS`, a `u16`.
                    Some(handle.place() as u16)
                }
                None => {
                    head.refused = head.refused.saturating_add(1);
                    None
                }
            }
        })
    }

    /// Put the held slot at `at` back on the free list, its generation moved on.
    ///
    /// # Safety
    /// The slot is held, its row holds no item (it was moved out or dropped), and no chain links to
    /// it.
    #[inline(never)]
    pub unsafe fn release(self, at: u16) {
        self.with(|head| head.core.free(&mut head.meta, &mut [], usize::from(at)));
    }

    /// The row after the held one at `at` in its chain, if any.
    pub fn next(self, at: u16) -> Option<u16> {
        self.with(|head| {
            head.meta
                .get(usize::from(at))
                .and_then(|slot| linked(slot.next))
                // Below `MAX_CHAIN_SLOTS`, a `u16`.
                .map(|next| next as u16)
        })
    }

    /// Make `next` follow the held row at `at` in its chain, or end the chain there.
    pub fn set_next(self, at: u16, next: Option<u16>) {
        self.with(|head| {
            if let Some(slot) = head.meta.get_mut(usize::from(at)) {
                slot.next = next.map_or(NIL, |next| link(usize::from(next)));
            }
        });
    }

    /// The place of the row at `at`, the rows `stride` bytes each.
    pub fn row(self, at: u16, stride: usize) -> NonNull<u8> {
        self.with(|head| match head.rows.lent_seq() {
            // SAFETY: `rows` is the head's rows column, a live lent table; `at` is a slot taken,
            // below the column's length, so the row lies inside it.
            Some(rows) => unsafe { RowsAt::flat(first_erased(rows)).row(usize::from(at), stride) },
            None => NonNull::dangling(),
        })
    }

    /// How many rows the table has.
    pub fn rows(self) -> usize {
        self.with(|head| usize::from(head.room))
    }

    /// What the table holds now: its rows, those held, the most held at once, those never taken,
    /// and the takes refused.
    pub fn counts(self) -> ChainCounts {
        self.with(|head| ChainCounts {
            rows: usize::from(head.room),
            used: usize::from(head.core.held),
            peak: usize::from(head.peak),
            untouched: usize::from(head.room).saturating_sub(head.meta.len()),
            refused: u32::from(head.refused),
        })
    }
}

/// The write of a chain table's row as its slot is added: none, as the row holds nothing until
/// its owner writes its item there.
///
/// # Safety
/// None: it touches nothing.
unsafe fn write_nothing(_: NonNull<u8>) {}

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

/// Where a column's rows lie, apart from their type: the first of rows that follow one another,
/// or the list of the places of a column's chunks (`Chunked`), which hold `CHUNK_ROWS` rows
/// each. What the bodies every table shares ([`RawSlots`]) find a row by, with the bytes of one.
#[derive(Clone, Copy, Debug)]
pub struct RowsAt {
    /// The first row, or the first of the chunks' places.
    at: NonNull<u8>,
    /// Whether `at` is the list of the chunks' places.
    #[cfg(feature = "alloc")]
    chunked: bool,
}

impl RowsAt {
    /// The rows of a column whose rows follow one another from `first`.
    fn flat(first: NonNull<u8>) -> Self {
        Self {
            at: first,
            #[cfg(feature = "alloc")]
            chunked: false,
        }
    }

    /// The rows of a column kept in chunks, the place of each listed at `chunks`.
    #[cfg(feature = "alloc")]
    fn chunks(chunks: NonNull<NonNull<u8>>) -> Self {
        Self {
            at: chunks.cast(),
            chunked: true,
        }
    }

    /// The first row of the rows that the row at `at` follows one another with, and its place
    /// among them.
    ///
    /// # Safety
    /// `at` is a place the column has made.
    #[cfg(feature = "alloc")]
    unsafe fn run_of(self, at: usize) -> (NonNull<u8>, usize) {
        if !self.chunked {
            return (self.at, at);
        }
        // SAFETY: the caller's: the chunk of a place made was made, and its place is listed.
        let chunk = unsafe {
            self.at
                .cast::<NonNull<u8>>()
                .as_ptr()
                .add(at / CHUNK_ROWS)
                .read()
        };
        (chunk, at % CHUNK_ROWS)
    }

    /// [`Self::run_of`] of a column whose rows all follow one another.
    ///
    /// # Safety
    /// As the other form's.
    #[cfg(not(feature = "alloc"))]
    unsafe fn run_of(self, at: usize) -> (NonNull<u8>, usize) {
        (self.at, at)
    }

    /// The place of the row at `at`, the column's rows `stride` bytes each.
    ///
    /// # Safety
    /// `at` is a place the column has made, and `stride` the bytes of one of its rows.
    unsafe fn row(self, at: usize, stride: usize) -> NonNull<u8> {
        // SAFETY: the caller's.
        let (first, at) = unsafe { self.run_of(at) };
        // SAFETY: the caller's: the place lies among the rows that follow `first`, so it is in
        // the same allocation and not null.
        unsafe { NonNull::new_unchecked(first.as_ptr().add(at.wrapping_mul(stride))) }
    }
}

/// The place of the row at `place` taken at `generation` while its slot holds it live, or with
/// `retired_too` retired. One body for every table, which reads the slot and finds the row in one
/// call, as a lookup did when it found the slot alone.
#[inline(never)]
fn find_row(
    meta: &[Meta],
    rows: RowsAt,
    stride: usize,
    place: usize,
    generation: u16,
    retired_too: bool,
) -> Option<NonNull<u8>> {
    find_in(meta, rows, stride, place, generation, retired_too)
}

/// [`find_row`] of a table whose two columns are lent tables (the lent and the region policies):
/// the columns are read here, where they lie, so a lookup hands the places of the two columns and
/// the handle, and the read of each column is this one body's and no caller's.
///
/// # Safety
/// `rows` points at the rows column of the table whose metadata column is `meta`, a
/// [`LentSeq`] of rows `stride` bytes each.
#[inline(never)]
unsafe fn find_lent_row(
    meta: &LentSeq<Meta>,
    rows: NonNull<LentSeq<u8>>,
    stride: usize,
    handle: RawHandle,
    retired_too: bool,
) -> Option<NonNull<u8>> {
    // SAFETY: the caller's contract.
    let first = unsafe { first_erased(rows) };
    find_in(
        meta.as_slice(),
        RowsAt::flat(first),
        stride,
        handle.place(),
        handle.generation,
        retired_too,
    )
}

/// The work of [`find_row`] and [`find_lent_row`], in each of them.
#[inline(always)]
fn find_in(
    meta: &[Meta],
    rows: RowsAt,
    stride: usize,
    place: usize,
    generation: u16,
    retired_too: bool,
) -> Option<NonNull<u8>> {
    let slot = meta.get(place)?;
    let named = slot.generation == generation
        && (slot.state == State::Live || (retired_too && slot.state == State::Retired));
    // SAFETY: `place` is a slot of the metadata column, whose length is the rows column's.
    named.then(|| unsafe { rows.row(place, stride) })
}

/// The next slot at or after `cursor` whose state is `state`, the cursor moved past it: its handle
/// and the place of its row. One body for every table, as [`find_row`] is, which a walk of a table
/// of any row type steps by: the handle is made here, so a walk inlined in its caller is the call.
#[inline(never)]
fn next_row(
    meta: &[Meta],
    rows: RowsAt,
    stride: usize,
    cursor: &mut usize,
    state: State,
    kinds: KindMask,
) -> Option<(RawHandle, NonNull<u8>)> {
    next_in_slots(meta, rows, stride, cursor, state, kinds)
}

/// [`next_row`] of a table whose two columns are lent tables, read here where they lie, as
/// [`find_lent_row`] reads them: the handle of the next slot at or after `cursor` whose state is
/// `state`, the cursor moved past it, and the place of its row.
///
/// # Safety
/// As [`find_lent_row`]'s.
#[inline(never)]
unsafe fn next_lent_row(
    meta: &LentSeq<Meta>,
    rows: NonNull<LentSeq<u8>>,
    stride: usize,
    cursor: &mut usize,
    state: State,
    kinds: KindMask,
) -> Option<(RawHandle, NonNull<u8>)> {
    // SAFETY: the caller's contract.
    let rows = RowsAt::flat(unsafe { first_erased(rows) });
    next_in_slots(meta.as_slice(), rows, stride, cursor, state, kinds)
}

/// The work of [`next_row`] and [`next_lent_row`], in each of them. A slot no handle can name
/// (past [`MAX_SLOTS`]) is walked past, and so is one whose row is of a kind not in `kinds`, read
/// off its metadata.
#[inline(always)]
fn next_in_slots(
    meta: &[Meta],
    rows: RowsAt,
    stride: usize,
    cursor: &mut usize,
    state: State,
    kinds: KindMask,
) -> Option<(RawHandle, NonNull<u8>)> {
    while let Some(slot) = meta.get(*cursor) {
        let at = *cursor;
        *cursor = at.saturating_add(1);
        if slot.state != state || !kinds.holds(slot.kind) {
            continue;
        }
        if let Some(handle) = RawHandle::at(at, slot.generation) {
            // SAFETY: `at` is a slot of the metadata column, and the rows' column is at least as
            // long (a slot is added to the rows' column first).
            return Some((handle, unsafe { rows.row(at, stride) }));
        }
    }
    None
}

/// A table's slots and the places of its rows, apart from its rows' type: the bodies every table
/// of every row type and bound shares, which a caller that names a table by a value and not by a
/// type reaches it through. Made by [`SlotMap::raw`] and [`SlotMap::raw_for_insert`]. A row is
/// named by a [`RawHandle`] and found as the place of the table's `Option` of its row type, which
/// holds `Some` while the row stands and `None` in a free slot.
pub struct RawSlots<'a> {
    meta: &'a mut [Meta],
    core: &'a mut Core,
    /// The rows held of each kind, none for a table of one kind.
    held_of: &'a mut [u16],
    rows: RowsAt,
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

impl RawSlots<'_> {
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
    pub fn take(&mut self) -> Option<(RawHandle, NonNull<u8>)> {
        self.take_of(0)
    }

    /// [`Self::take`] for a row of kind `kind`, counted among that kind's rows.
    #[inline(never)]
    pub fn take_of(&mut self, kind: u8) -> Option<(RawHandle, NonNull<u8>)> {
        let (at, generation) = self.core.take_free(self.meta, self.held_of, kind)?;
        let Some(handle) = RawHandle::at(at, generation) else {
            self.core.free(self.meta, self.held_of, at);
            return None;
        };
        // SAFETY: `at` is a slot of the metadata column, whose length is the rows column's, and
        // `stride` is the bytes of one row.
        Some((handle, unsafe { self.rows.row(at, self.stride) }))
    }

    /// The place of the live row `handle` names.
    pub fn get(&self, handle: RawHandle) -> Option<NonNull<u8>> {
        find_row(
            &*self.meta,
            self.rows,
            self.stride,
            handle.place(),
            handle.generation,
            false,
        )
    }

    /// Remove the live row `handle` names: its slot freed now with the row left at its place, or,
    /// when it is pinned, retired. `None` when it names no live row.
    #[inline(never)]
    pub fn remove(&mut self, handle: RawHandle) -> Option<RawRemoval> {
        match self
            .core
            .retire(self.meta, self.held_of, handle.place(), handle.generation)?
        {
            // SAFETY: `at` is a slot of the metadata column, as in `take`.
            Retired::Now(at) => Some(RawRemoval::Freed(unsafe { self.rows.row(at, self.stride) })),
            Retired::Deferred => Some(RawRemoval::AfterCalls),
        }
    }

    /// Pin the live row `handle` names; `false` when it names none or its pins are at their
    /// count's end.
    pub fn pin(&mut self, handle: RawHandle) -> bool {
        Core::pin(self.meta, handle.place(), handle.generation)
    }

    /// The next live row at or after `cursor`, the cursor moved past it: its handle and the place
    /// of its row, which holds the row's `Some`.
    pub fn next_live(&self, cursor: &mut usize) -> Option<(RawHandle, NonNull<u8>)> {
        next_row(
            &*self.meta,
            self.rows,
            self.stride,
            cursor,
            State::Live,
            KindMask::ALL,
        )
    }
}

/// The place, among `len` rows of `stride` bytes lying from `base`, of the row over the address
/// `at`; `None` for an address before `base` or past the last row, and for rows of no bytes.
fn place_in(base: *const u8, len: usize, at: *const u8, stride: usize) -> Option<usize> {
    let place = (at as usize)
        .checked_sub(base as usize)?
        .checked_div(stride)?;
    (place < len).then_some(place)
}

/// The column a [`SlotMap`] keeps its rows in ([`Storage::Rows`]): read and changed by a row's
/// place, grown by one row at its end, and walked in place order. A row stays where it was put
/// while it stands, so a holder may reach it by its address.
pub trait RowColumn<T> {
    /// The rows, in place order.
    type Iter<'a>: Iterator<Item = &'a T>
    where
        Self: 'a,
        T: 'a;

    /// The rows, in place order, to change.
    type IterMut<'a>: Iterator<Item = &'a mut T>
    where
        Self: 'a,
        T: 'a;

    /// A column of no rows.
    fn empty() -> Self;

    /// How many places the column has made: its rows, free places among them, which a read by
    /// place reaches below.
    fn placed(&self) -> usize;

    /// The row at `at`.
    fn get(&self, at: usize) -> Option<&T>;

    /// The row at `at`, to change.
    fn get_mut(&mut self, at: usize) -> Option<&mut T>;

    /// Whether a row may still be put after the last one.
    fn has_room(&self) -> bool;

    /// Room for one more row after the last, made now where the column makes its room as it
    /// grows: `false` when there is none, and a push would be refused.
    fn room_for_one(&mut self) -> bool;

    /// Put `value` after the last row; refused, handing it back, where no room was made for it
    /// ([`Self::room_for_one`]).
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>>;

    /// The rows, in place order.
    fn iter(&self) -> Self::Iter<'_>;

    /// The rows, in place order, to change.
    fn iter_mut(&mut self) -> Self::IterMut<'_>;

    /// The place of the written row that lies over the address `at`: an address inside a row (one
    /// of its columns lent out by its address) read back to the row's place, by the column's base
    /// and stride, or its chunk's. `None` for an address no written row covers.
    fn place_over(&self, at: *const u8) -> Option<usize>;

    /// Where the rows lie, to read through.
    fn rows_at(&self) -> RowsAt;

    /// Where the rows lie, to read and change through.
    fn rows_at_mut(&mut self) -> RowsAt;

    /// The column as a lent table apart from its rows' type, where it is one (the lent and the
    /// region policies), so one body grows every table by its rows' stride. `None` for a column
    /// that grows by its own type.
    fn lent_rows(&mut self) -> Option<NonNull<LentSeq<u8>>> {
        None
    }

    /// [`Self::lent_rows`] to read through: the column as a lent table apart from its rows' type,
    /// where it is one, so one body finds every table's rows by their stride. `None` for a column
    /// of its own type.
    fn lent_seq(&self) -> Option<NonNull<LentSeq<u8>>> {
        None
    }
}

// A sequence of a policy that never moves an element to make room: a fixed buffer, or what it was
// lent.
impl<T, const N: usize, P: Storage> RowColumn<T> for BoundedVec<T, N, P> {
    type Iter<'a>
        = core::slice::Iter<'a, T>
    where
        Self: 'a,
        T: 'a;

    type IterMut<'a>
        = core::slice::IterMut<'a, T>
    where
        Self: 'a,
        T: 'a;

    fn empty() -> Self {
        Self::default()
    }

    fn placed(&self) -> usize {
        <[T]>::len(self)
    }

    fn get(&self, at: usize) -> Option<&T> {
        <[T]>::get(self, at)
    }

    fn get_mut(&mut self, at: usize) -> Option<&mut T> {
        <[T]>::get_mut(self, at)
    }

    fn place_over(&self, at: *const u8) -> Option<usize> {
        place_in(
            <[T]>::as_ptr(self).cast(),
            <[T]>::len(self),
            at,
            core::mem::size_of::<T>(),
        )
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

    fn iter(&self) -> Self::Iter<'_> {
        <[T]>::iter(self)
    }

    fn iter_mut(&mut self) -> Self::IterMut<'_> {
        <[T]>::iter_mut(self)
    }

    fn rows_at(&self) -> RowsAt {
        RowsAt::flat(NonNull::from(&**self).cast())
    }

    fn rows_at_mut(&mut self) -> RowsAt {
        RowsAt::flat(NonNull::from(&mut **self).cast())
    }

    fn lent_rows(&mut self) -> Option<NonNull<LentSeq<u8>>> {
        self.as_lent().map(|seq| NonNull::from(seq).cast())
    }

    fn lent_seq(&self) -> Option<NonNull<LentSeq<u8>>> {
        self.as_lent_ref().map(|seq| NonNull::from(seq).cast())
    }
}

/// How many rows a chunk of a [`Chunked`] column holds.
#[cfg(feature = "alloc")]
pub const CHUNK_ROWS: usize = 32;

/// The rows of a table of the growable policy, kept in chunks of [`CHUNK_ROWS`] that are only ever
/// added: a chunk once made is neither moved nor grown, so a row stays where it was put however
/// many rows come after it, and the column has no bound but the allocator's. A holder that keeps a
/// row's address (a key's declaration, [`KeyexprHead`](crate::session_tables::KeyexprHead)) reads
/// it there for as long as the row stands, as it does on a policy of a fixed table.
///
/// The chunks are kept as their places alone, so the list of them is what [`RowsAt`] finds a row
/// by apart from its type, and every row is reached through the place its chunk was made at.
#[cfg(feature = "alloc")]
pub struct Chunked<T> {
    /// The place of each chunk, made for `CHUNK_ROWS` rows; growing this list moves the places and
    /// none of the rows.
    chunks: alloc::vec::Vec<NonNull<T>>,
    /// The rows written, in place order: every chunk before the last is full.
    len: usize,
}

// SAFETY: the column owns its rows, as a `Vec<T>` does; the places are of its own chunks.
#[cfg(feature = "alloc")]
unsafe impl<T: Send> Send for Chunked<T> {}
// SAFETY: a shared column hands out only `&T`, as a `Vec<T>` does.
#[cfg(feature = "alloc")]
unsafe impl<T: Sync> Sync for Chunked<T> {}

#[cfg(feature = "alloc")]
impl<T> Chunked<T> {
    /// The memory of one chunk.
    fn chunk_layout() -> Option<core::alloc::Layout> {
        core::alloc::Layout::array::<T>(CHUNK_ROWS).ok()
    }

    /// The place of the row at `at`, when it was written.
    fn place(&self, at: usize) -> Option<NonNull<T>> {
        if at >= self.len {
            return None;
        }
        let chunk = self.chunks.get(at / CHUNK_ROWS)?;
        // SAFETY: the chunk was made for `CHUNK_ROWS` rows, so the place lies in it.
        Some(unsafe { chunk.add(at % CHUNK_ROWS) })
    }
}

#[cfg(feature = "alloc")]
impl<T> Drop for Chunked<T> {
    fn drop(&mut self) {
        for at in 0..self.len {
            if let Some(row) = self.place(at) {
                // SAFETY: each written row is dropped once, here, and read by nothing after.
                unsafe { core::ptr::drop_in_place(row.as_ptr()) };
            }
        }
        let Some(layout) = Self::chunk_layout() else {
            return;
        };
        if layout.size() == 0 {
            return;
        }
        for chunk in &self.chunks {
            // SAFETY: the chunk was allocated with this layout and is given back once.
            unsafe { alloc::alloc::dealloc(chunk.as_ptr().cast(), layout) };
        }
    }
}

/// The rows of a [`Chunked`] column, in place order.
#[cfg(feature = "alloc")]
pub struct ChunkedIter<'a, T> {
    column: &'a Chunked<T>,
    at: usize,
}

#[cfg(feature = "alloc")]
impl<'a, T> Iterator for ChunkedIter<'a, T> {
    type Item = &'a T;

    fn next(&mut self) -> Option<&'a T> {
        let row = self.column.place(self.at)?;
        self.at = self.at.saturating_add(1);
        // SAFETY: a written row, borrowed for as long as the column is.
        Some(unsafe { row.as_ref() })
    }
}

/// The rows of a [`Chunked`] column, in place order, to change.
#[cfg(feature = "alloc")]
pub struct ChunkedIterMut<'a, T> {
    column: &'a mut Chunked<T>,
    at: usize,
}

#[cfg(feature = "alloc")]
impl<'a, T> Iterator for ChunkedIterMut<'a, T> {
    type Item = &'a mut T;

    fn next(&mut self) -> Option<&'a mut T> {
        let mut row = self.column.place(self.at)?;
        self.at = self.at.saturating_add(1);
        // SAFETY: a written row, handed out once by this walk, which borrows the column for as long
        // as each row it hands out.
        Some(unsafe { row.as_mut() })
    }
}

#[cfg(feature = "alloc")]
impl<T> RowColumn<T> for Chunked<T> {
    type Iter<'a>
        = ChunkedIter<'a, T>
    where
        Self: 'a,
        T: 'a;

    type IterMut<'a>
        = ChunkedIterMut<'a, T>
    where
        Self: 'a,
        T: 'a;

    fn empty() -> Self {
        Self {
            chunks: alloc::vec::Vec::new(),
            len: 0,
        }
    }

    fn placed(&self) -> usize {
        self.len
    }

    fn get(&self, at: usize) -> Option<&T> {
        // SAFETY: a written row, borrowed for as long as the column is.
        self.place(at).map(|row| unsafe { row.as_ref() })
    }

    fn get_mut(&mut self, at: usize) -> Option<&mut T> {
        // SAFETY: a written row, borrowed mutably for as long as the column is.
        self.place(at).map(|mut row| unsafe { row.as_mut() })
    }

    fn place_over(&self, at: *const u8) -> Option<usize> {
        self.chunks.iter().enumerate().find_map(|(k, chunk)| {
            let first = k.checked_mul(CHUNK_ROWS)?;
            let written = self.len.checked_sub(first)?.min(CHUNK_ROWS);
            place_in(
                chunk.as_ptr().cast_const().cast(),
                written,
                at,
                core::mem::size_of::<T>(),
            )
            .and_then(|place| first.checked_add(place))
        })
    }

    fn has_room(&self) -> bool {
        true
    }

    fn room_for_one(&mut self) -> bool {
        if self.len < self.chunks.len().saturating_mul(CHUNK_ROWS) {
            return true;
        }
        let Some(layout) = Self::chunk_layout() else {
            return false;
        };
        if self.chunks.try_reserve(1).is_err() {
            return false;
        }
        let chunk = if layout.size() == 0 {
            NonNull::dangling()
        } else {
            // SAFETY: the layout's size is not zero.
            let Some(chunk) = NonNull::new(unsafe { alloc::alloc::alloc(layout) }) else {
                return false;
            };
            chunk.cast()
        };
        self.chunks.push(chunk);
        true
    }

    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        let at = self.len;
        let Some(chunk) = self.chunks.get(at / CHUNK_ROWS) else {
            return Err(CapacityFull(value));
        };
        // SAFETY: the chunk was made for `CHUNK_ROWS` rows and its place at `at` holds none yet.
        unsafe { chunk.add(at % CHUNK_ROWS).as_ptr().write(value) };
        self.len = at.saturating_add(1);
        Ok(())
    }

    fn iter(&self) -> Self::Iter<'_> {
        ChunkedIter {
            column: self,
            at: 0,
        }
    }

    fn iter_mut(&mut self) -> Self::IterMut<'_> {
        ChunkedIterMut {
            column: self,
            at: 0,
        }
    }

    fn rows_at(&self) -> RowsAt {
        RowsAt::chunks(NonNull::from(self.chunks.as_slice()).cast())
    }

    fn rows_at_mut(&mut self) -> RowsAt {
        self.rows_at()
    }
}

/// A live row of a [`SlotMap`], found by its handle once ([`SlotMap::entry`]): what is done with
/// it through here is done to the slot that one look found.
pub struct Entry<'a, K, T, const N: usize, P: Storage, const KINDS: usize = 0> {
    map: &'a mut SlotMap<K, T, N, P, KINDS>,
    at: usize,
    /// The place of the row's `Option` in the rows column, as the look found it: what the entry
    /// reads and takes the row through, so it reads no column again.
    row: NonNull<u8>,
}

impl<K, T, const N: usize, P: Storage, const KINDS: usize> Entry<'_, K, T, N, P, KINDS> {
    /// The row.
    pub fn get(&self) -> Option<&T> {
        // SAFETY: the place of the live row the entry found, read while the entry borrows the
        // table.
        unsafe { self.row.cast::<Option<T>>().as_ref() }.as_ref()
    }

    /// The row, to change.
    pub fn get_mut(&mut self) -> Option<&mut T> {
        // SAFETY: the place of the live row the entry found, found through the table borrowed
        // mutably, and changed while the entry borrows the table mutably.
        unsafe { self.row.cast::<Option<T>>().as_mut() }.as_mut()
    }

    /// Pin the row while what it owns is called, as [`SlotMap::pin`] does; `false` when its pins
    /// are at their count's end. The pin is given back by the row's handle
    /// ([`SlotMap::release`]).
    pub fn pin(&mut self) -> bool {
        Core::pin_at(&mut self.map.meta, self.at)
    }

    /// Remove the row, as [`SlotMap::remove`] does: handed back now, or by its last unpin when it
    /// is pinned.
    pub fn remove(self) -> Option<Removal<T>> {
        let map = self.map;
        match map
            .core
            .retire_at(&mut map.meta, &mut map.held_of, self.at)?
        {
            // SAFETY: the place of the row whose slot was just freed, which no take reached
            // since; the row is taken out once, leaving the `None` a free slot's row holds.
            Retired::Now(_) => {
                unsafe { self.row.cast::<Option<T>>().as_ptr().replace(None) }.map(Removal::Taken)
            }
            Retired::Deferred => Some(Removal::AfterCalls),
        }
    }

    /// Remove the row and drop it where it lies, as [`SlotMap::discard`] does.
    pub fn discard(self) -> Option<Discarded> {
        let map = self.map;
        match map
            .core
            .retire_at(&mut map.meta, &mut map.held_of, self.at)?
        {
            Retired::Now(_) => {
                // SAFETY: as in `remove`; the assignment drops the row once where it lies.
                unsafe { *self.row.cast::<Option<T>>().as_ptr() = None };
                Some(Discarded::Now)
            }
            Retired::Deferred => Some(Discarded::AfterCalls),
        }
    }
}

/// Add a free slot to a table whose two columns are lent tables, as [`SlotMap::add_free_slot`]
/// does: one body for every row type and bound, handed the rows' stride and the one step that
/// knows their type, the write of a free slot's empty row.
///
/// # Safety
/// `rows` points at the table's rows column, a [`LentSeq`] of rows of an `Option<T>` whose size
/// is `stride`, reached by nothing else during the call, and `write_none` writes a `None` of
/// that `Option<T>` at the place it is handed.
#[inline(never)]
unsafe fn add_free_lent_slot(
    core: &mut Core,
    meta: &mut LentSeq<Meta>,
    rows: NonNull<LentSeq<u8>>,
    stride: usize,
    write_none: unsafe fn(NonNull<u8>),
) {
    let at = meta.as_slice().len();
    // A slot's index is a `u16` counted from one: the place past the last has none.
    if core.held >= core.limit() || at >= MAX_SLOTS || meta.free_slots() == 0 {
        return;
    }
    // The rows' column first: a slot of the metadata column is a place of the rows' column too,
    // so the metadata column never grows past it.
    // SAFETY: the caller's contract.
    if !unsafe { push_erased(rows, stride, write_none) } || meta.push(Meta::FREED).is_err() {
        return;
    }
    core.adopt(meta.as_mut_slice(), at);
}

/// Take a free slot of a table whose two columns are lent tables, as [`SlotMap::vacant`] does: a
/// slot added first when none is free ([`add_free_lent_slot`]), then taken off the free list
/// ([`RawSlots::take`]). One body for every row type and bound, handed the rows' stride and the
/// write of a free slot's empty row: its slot's handle and the place of its row, which holds `None`
/// until the caller writes the row there.
///
/// # Safety
/// As [`add_free_lent_slot`]'s, `meta` being the metadata column of the table whose rows column
/// `rows` points at.
#[inline(never)]
unsafe fn take_lent_slot(
    core: &mut Core,
    held_of: &mut [u16],
    kind: u8,
    meta: &mut LentSeq<Meta>,
    rows: NonNull<LentSeq<u8>>,
    stride: usize,
    write_none: unsafe fn(NonNull<u8>),
) -> Option<(RawHandle, NonNull<u8>)> {
    if core.free == NIL {
        // SAFETY: the caller's contract.
        unsafe { add_free_lent_slot(core, meta, rows, stride, write_none) };
    }
    // SAFETY: the caller's contract.
    let first = unsafe { first_erased(rows) };
    RawSlots {
        meta: meta.as_mut_slice(),
        core,
        held_of,
        rows: RowsAt::flat(first),
        stride,
    }
    .take_of(kind)
}

/// Whether an insert into a table whose two columns are lent tables would be refused for want of
/// a slot, as [`SlotMap::is_full`] answers: at its bound, or with no slot free and none to add
/// in either column. One body for every row type and bound.
///
/// # Safety
/// `rows` points at the rows column of the table whose core is `core` and whose metadata column
/// is `meta`, a [`LentSeq`].
#[inline(never)]
unsafe fn lent_is_full(core: &Core, meta: &LentSeq<Meta>, rows: NonNull<LentSeq<u8>>) -> bool {
    // SAFETY: the caller's contract.
    core.held >= core.limit()
        || (core.free == NIL && (meta.free_slots() == 0 || !unsafe { has_room_erased(rows) }))
}

/// Write the empty row a free slot holds, a `None` of `Option<T>`, at `at`.
///
/// # Safety
/// `at` is valid for writes of an `Option<T>`, aligned for it, and holds no value.
unsafe fn write_none<T>(at: NonNull<u8>) {
    // SAFETY: the caller's contract.
    unsafe { at.cast::<Option<T>>().as_ptr().write(None) }
}

/// A slot of a table taken for one row, holding `None` until [`Self::insert`] writes the row
/// there ([`SlotMap::vacant`]). While it stands it borrows the table, so no walk of the table meets
/// the slot without its row. Dropped unwritten, the slot is free again, at its next generation.
pub struct Vacant<'a, K, T, const N: usize, P: Storage, const KINDS: usize = 0> {
    table: &'a mut SlotMap<K, T, N, P, KINDS>,
    handle: RawHandle,
    place: NonNull<u8>,
}

impl<'a, K, T, const N: usize, P: Storage, const KINDS: usize> Vacant<'a, K, T, N, P, KINDS> {
    /// Write `row` in the slot: its handle, and the row as it was kept.
    pub fn insert(self, row: T) -> (Handle<K>, &'a T) {
        // Written, the slot is the row's: it is not freed as an unwritten one is.
        let taken = core::mem::ManuallyDrop::new(self);
        let place = taken.place.cast::<Option<T>>().as_ptr();
        // SAFETY: `place` is the row's place in the slot `SlotMap::vacant` took, which holds
        // `None` and which nothing else reaches while the table is borrowed for `'a`: the row is
        // written once, with nothing dropped under it, and the answer borrows the table for `'a`.
        unsafe {
            place.write(Some(row));
            (taken.handle.tag(), (*place).as_ref().unwrap_unchecked())
        }
    }
}

impl<K, T, const N: usize, P: Storage, const KINDS: usize> Drop for Vacant<'_, K, T, N, P, KINDS> {
    fn drop(&mut self) {
        // Never written: the place still holds `None`, so the slot is freed with nothing dropped.
        let table = &mut *self.table;
        table
            .core
            .free(&mut table.meta, &mut table.held_of, self.handle.place());
    }
}

/// A table of at most `N` rows of `T`, named by [`Handle<K>`], kept as the storage policy `P`
/// keeps a table. See the module.
pub struct SlotMap<K, T, const N: usize, P: Storage = Profile, const KINDS: usize = 0> {
    meta: BoundedVec<Meta, N, P>,
    rows: P::Rows<Option<T>, N>,
    core: Core,
    /// The rows held of each kind of a table of `KINDS` kinds ([`Self::vacant_of`]), counted as
    /// slots are taken and freed, so a kind's count is read with no walk; no count in a table of
    /// one kind.
    held_of: [u16; KINDS],
    kind: PhantomData<fn() -> K>,
}

impl<K, T, const N: usize, P: Storage, const KINDS: usize> SlotMap<K, T, N, P, KINDS> {
    /// A table of no rows, holding at most `N` on a policy that enforces its capacity and at most
    /// [`MAX_SLOTS`] on the growable one. On the lent policy a table made so was lent no rows and
    /// refuses every insert; [`SlotMap::lent`] makes the one a session holds.
    pub fn new() -> Self {
        Self {
            meta: BoundedVec::default(),
            rows: <P::Rows<Option<T>, N> as RowColumn<Option<T>>>::empty(),
            core: Core::new(Self::ceiling()),
            held_of: [0; KINDS],
            kind: PhantomData,
        }
    }

    /// The most rows the policy lets the table hold: `N` where it enforces a capacity.
    fn ceiling() -> usize {
        if P::ENFORCES_CAPACITY {
            N
        } else {
            MAX_SLOTS
        }
    }

    /// Hold at most `rows` rows from here on: the value the session's limits resolved, under the
    /// build's `N` where the policy enforces it. A bound under the rows held now refuses every
    /// insert until enough leave.
    pub fn limit_to(&mut self, rows: usize) {
        self.core.limit_to(rows.min(Self::ceiling()));
    }

    /// The most rows the table holds at once.
    pub fn capacity(&self) -> usize {
        usize::from(self.core.limit()).min(Self::ceiling())
    }

    /// How many slots hold a row, retired rows among them.
    pub fn len(&self) -> usize {
        usize::from(self.core.held)
    }

    /// Whether no slot holds a row.
    pub fn is_empty(&self) -> bool {
        self.core.held == 0
    }

    /// Whether an insert would be refused for want of a slot. Where both columns are lent tables
    /// the one body of every such table answers it (`lent_is_full`).
    pub fn is_full(&self) -> bool {
        if let (Some(meta), Some(rows)) = (self.meta.as_lent_ref(), self.rows.lent_seq()) {
            // SAFETY: `rows` is this table's rows column, a lent table.
            return unsafe { lent_is_full(&self.core, meta, rows) };
        }
        self.core.held >= self.core.limit()
            || (self.core.free == NIL && (self.meta.free_slots() == 0 || !self.rows.has_room()))
    }

    /// Keep `value` in a free slot: its handle, or `value` back when the table is full.
    pub fn insert(&mut self, value: T) -> Result<Handle<K>, CapacityFull<T>> {
        self.insert_with(value, core::convert::identity)
            .map_err(CapacityFull)
    }

    /// Keep the row `make` builds of `parts` in a free slot: its handle, or `parts` back, with
    /// `make` not called, when the table is full. A caller whose row holds what the refusal hands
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
        match self.vacant() {
            Some(vacant) => Ok(vacant.insert(make(parts))),
            None => Err(parts),
        }
    }

    /// A free slot taken for one row ([`Vacant`]), or `None`, nothing taken, when the table is
    /// full: an insert in two steps, for a caller that refuses the row on more than the table's
    /// room and moves nothing the row would hold before it knows the row is kept.
    pub fn vacant(&mut self) -> Option<Vacant<'_, K, T, N, P, KINDS>> {
        self.vacant_of(0)
    }

    /// [`Self::vacant`] of a row of kind `kind`, counted among that kind's rows ([`Self::held_of`])
    /// from here until its slot is freed, and walked by the walks of that kind
    /// ([`Self::next_in_kinds`]).
    ///
    /// A kind the table does not count, past `KINDS` or past `0` in a table of one kind, is
    /// refused, so every row is counted among the kinds the table has.
    pub fn vacant_of(&mut self, kind: u8) -> Option<Vacant<'_, K, T, N, P, KINDS>> {
        if usize::from(kind) >= KINDS.max(1) {
            return None;
        }
        let (handle, place) = self.take_slot(kind)?;
        Some(Vacant {
            table: self,
            handle,
            place,
        })
    }

    /// A free slot taken for one row, made live, and the place of its row, which holds `None`.
    /// Where both columns are lent tables the one body of every such table adds the slot when none
    /// is free and takes it ([`take_lent_slot`]), so an insert inlined in its caller is the call
    /// alone; elsewhere the slot is added by the columns' own type ([`Self::raw_for_insert`]).
    fn take_slot(&mut self, kind: u8) -> Option<(RawHandle, NonNull<u8>)> {
        if let Some(rows) = self.rows.lent_rows() {
            if let Some(meta) = self.meta.as_lent() {
                // SAFETY: `rows` is this table's rows column, a lent table of `Option<T>`, whose
                // stride is `STRIDE`, reached by nothing else while the table is borrowed, and
                // `write_none::<T>` writes a `None` of that type.
                return unsafe {
                    take_lent_slot(
                        &mut self.core,
                        &mut self.held_of,
                        kind,
                        meta,
                        rows,
                        Self::STRIDE,
                        write_none::<T>,
                    )
                };
            }
        }
        self.raw_for_insert().take_of(kind)
    }

    /// How many rows of kind `kind` the table holds, retired ones among them: none of a kind past
    /// the table's `KINDS`, and, in a table of one kind, none counted.
    pub fn held_of(&self, kind: u8) -> usize {
        self.held_of
            .get(usize::from(kind))
            .map_or(0, |held| usize::from(*held))
    }

    /// The kind of the live row `handle` names ([`Self::vacant_of`]); `None` when it names none.
    pub fn kind_of(&self, handle: Handle<K>) -> Option<u8> {
        Core::kind_of(&self.meta, handle.place(), handle.generation)
    }

    /// The live row `handle` names when its kind is in `kinds`: a lookup of a row of some kinds,
    /// which reads the kind off the slot rather than off the row.
    pub fn get_in(&self, handle: Handle<K>, kinds: KindMask) -> Option<&T> {
        let kind = self.kind_of(handle)?;
        if !kinds.holds(kind) {
            return None;
        }
        self.get(handle)
    }

    /// The bytes of one row's place in the rows column.
    const STRIDE: usize = core::mem::size_of::<Option<T>>();

    /// The table's slots and the places of its rows, apart from its rows' type ([`RawSlots`]).
    pub fn raw(&mut self) -> RawSlots<'_> {
        RawSlots {
            meta: &mut self.meta,
            core: &mut self.core,
            held_of: &mut self.held_of,
            rows: self.rows.rows_at_mut(),
            stride: Self::STRIDE,
        }
    }

    /// [`Self::raw`], with a slot added first, free, when none is free and the table may still
    /// take a row: what [`RawSlots::take`] takes a row's slot from.
    pub fn raw_for_insert(&mut self) -> RawSlots<'_> {
        if self.core.free == NIL {
            self.add_free_slot();
        }
        self.raw()
    }

    /// Add a slot after every slot there is, on the free list, when the table is under its bound
    /// and both columns have a place for it. Where both columns are lent tables (the lent and the
    /// region policies) one body grows every table by its rows' stride ([`add_free_lent_slot`]);
    /// elsewhere the columns grow by their own type ([`Self::add_free_typed_slot`]). Out of line,
    /// so an insert reaches it by one call.
    #[inline(never)]
    fn add_free_slot(&mut self) {
        if let Some(rows) = self.rows.lent_rows() {
            if let Some(meta) = self.meta.as_lent() {
                // SAFETY: `rows` is this table's rows column, a lent table of `Option<T>`, whose
                // stride is `STRIDE`, reached by nothing else while the table is borrowed, and
                // `write_none::<T>` writes a `None` of that type.
                unsafe {
                    add_free_lent_slot(&mut self.core, meta, rows, Self::STRIDE, write_none::<T>);
                }
                return;
            }
        }
        self.add_free_typed_slot();
    }

    /// [`Self::add_free_slot`] of columns that grow by their own type, which only the table's
    /// own type knows.
    #[inline(never)]
    fn add_free_typed_slot(&mut self) {
        let at = self.meta.len();
        // A slot's index is a `u16` counted from one: the place past the last has none. Both columns'
        // room is made before either grows, so a column that takes its memory at its first row and
        // is refused it leaves the other as it was.
        if self.core.held >= self.core.limit()
            || at >= MAX_SLOTS
            || !self.meta.make_room()
            || !self.rows.room_for_one()
        {
            return;
        }
        // The rows' column first: a slot of the metadata column is a place of the rows' column
        // too, so the metadata column never grows past it.
        if self.rows.push(None).is_err() || self.meta.push(Meta::FREED).is_err() {
            return;
        }
        self.core.adopt(&mut self.meta, at);
    }

    /// The place of the row `handle` names while its slot holds it live, or with `retired_too`
    /// retired, to read through. Where both columns are lent tables (the lent and the region
    /// policies) the one body of every such table reads them ([`find_lent_row`]), so a lookup
    /// inlined in its caller is the call alone; elsewhere the columns are read here, by their own
    /// type, for the body every table shares ([`find_row`]).
    fn find(&self, handle: Handle<K>, retired_too: bool) -> Option<NonNull<u8>> {
        if let (Some(meta), Some(rows)) = (self.meta.as_lent_ref(), self.rows.lent_seq()) {
            // SAFETY: `rows` is this table's rows column, a lent table of `Option<T>`, whose
            // stride is `STRIDE`, and `meta` is its metadata column.
            return unsafe { find_lent_row(meta, rows, Self::STRIDE, handle.erase(), retired_too) };
        }
        find_row(
            &self.meta,
            self.rows.rows_at(),
            Self::STRIDE,
            handle.place(),
            handle.generation,
            retired_too,
        )
    }

    /// [`Self::find`] of a live row, to change through: the rows' place taken from the column
    /// borrowed mutably.
    fn find_mut(&mut self, handle: Handle<K>) -> Option<NonNull<u8>> {
        if let (Some(meta), Some(rows)) = (self.meta.as_lent_ref(), self.rows.lent_rows()) {
            // SAFETY: as in `find`.
            return unsafe { find_lent_row(meta, rows, Self::STRIDE, handle.erase(), false) };
        }
        find_row(
            &self.meta,
            self.rows.rows_at_mut(),
            Self::STRIDE,
            handle.place(),
            handle.generation,
            false,
        )
    }

    /// The live row `handle` names.
    pub fn get(&self, handle: Handle<K>) -> Option<&T> {
        let row = self.find(handle, false)?;
        // SAFETY: the place of a row of this table's column, read while the table is borrowed.
        unsafe { row.cast::<Option<T>>().as_ref() }.as_ref()
    }

    /// The live row `handle` names, to change.
    pub fn get_mut(&mut self, handle: Handle<K>) -> Option<&mut T> {
        let row = self.find_mut(handle)?;
        // SAFETY: the place of a row of this table's column, changed while the table is borrowed
        // mutably.
        unsafe { row.cast::<Option<T>>().as_mut() }.as_mut()
    }

    /// The live row `handle` names, found once for what the caller does with it next: read it,
    /// change it, pin it and remove it through the [`Entry`] with no second look at the handle,
    /// which a row that went in between could not have answered since the entry borrows the table.
    /// `None` when it names no live row.
    pub fn entry(&mut self, handle: Handle<K>) -> Option<Entry<'_, K, T, N, P, KINDS>> {
        let row = self.find_mut(handle)?;
        Some(Entry {
            map: self,
            at: handle.place(),
            row,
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
        Core::find(&self.meta, handle.place(), handle.generation, true).is_some()
    }

    /// Remove the row `handle` names: handed back now, or, when it is pinned, by its last unpin.
    /// `None` when it names no live row.
    pub fn remove(&mut self, handle: Handle<K>) -> Option<Removal<T>> {
        match self.raw().remove(handle.erase())? {
            // SAFETY: the place of the row whose slot was just freed, which no take reached since;
            // the row is taken out once, leaving the `None` a free slot's row holds.
            RawRemoval::Freed(row) => {
                unsafe { row.cast::<Option<T>>().as_ptr().replace(None) }.map(Removal::Taken)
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
                unsafe { *row.cast::<Option<T>>().as_ptr() = None };
                Some(Discarded::Now)
            }
            RawRemoval::AfterCalls => Some(Discarded::AfterCalls),
        }
    }

    /// Pin the live row `handle` names while what it owns is called; `None` when it names none.
    pub fn pin(&mut self, handle: Handle<K>) -> Option<Pinned<K>> {
        Core::pin(&mut self.meta, handle.place(), handle.generation).then_some(Pinned { handle })
    }

    /// The row `pinned` holds in its slot, live or retired.
    pub fn pinned(&self, pinned: &Pinned<K>) -> Option<&T> {
        let row = self.find(pinned.handle, true)?;
        // SAFETY: the place of a row of this table's column, read while the table is borrowed.
        unsafe { row.cast::<Option<T>>().as_ref() }.as_ref()
    }

    /// Give back a pin: the row when it was removed while pinned and this was its last pin, for
    /// the caller to drop now that no call of it runs.
    pub fn unpin(&mut self, pinned: Pinned<K>) -> Option<T> {
        let handle = pinned.handle;
        match self.core.unpin(
            &mut self.meta,
            &mut self.held_of,
            handle.place(),
            handle.generation,
        )? {
            Unpinned::Held => None,
            // SAFETY: `at` is the slot just freed, a slot of the metadata column, whose rows'
            // column is at least as long; its row is taken out once, leaving the `None` of a free
            // slot.
            Unpinned::Freed(at) => unsafe {
                self.rows
                    .rows_at_mut()
                    .row(at, Self::STRIDE)
                    .cast::<Option<T>>()
                    .as_ptr()
                    .replace(None)
            },
        }
    }

    /// Give back the pin a row `handle` names was retired under, by its handle: the row when that
    /// was its last pin. What a table whose calls end without it held gives back once the call
    /// that ended last says the row may go.
    pub fn release(&mut self, handle: Handle<K>) -> Option<T> {
        self.unpin(Pinned { handle })
    }

    /// The rank of the live row `handle` names among the live rows, in slot order, the order
    /// [`Self::iter`] hands them in; `None` when it names none. Read off the slots alone, so
    /// every table answers it with one body whatever its rows are.
    pub fn rank_of(&self, handle: Handle<K>) -> Option<usize> {
        let at = Core::find(&self.meta, handle.place(), handle.generation, false)?;
        Some(Core::rank(&self.meta, at, KindMask::ALL))
    }

    /// The table's slots apart from its rows ([`Slots`]).
    pub fn slots(&self) -> Slots<'_> {
        Slots {
            meta: &self.meta,
            held: self.core.held,
            kinds: KindMask::ALL,
        }
    }

    /// The live row at `rank` in slot order, with its handle: the one [`Self::iter`] hands
    /// `rank`-th, found off the slots alone as [`Self::rank_of`] is.
    pub fn nth_live(&self, rank: usize) -> Option<(Handle<K>, &T)> {
        let (at, generation) = Core::nth_live(&self.meta, rank, KindMask::ALL)?;
        let handle = Handle::at(at, generation)?;
        // SAFETY: `at` is a slot of the metadata column, whose rows' column is at least as long;
        // the row is read while the table is borrowed.
        let row = unsafe {
            self.rows
                .rows_at()
                .row(at, Self::STRIDE)
                .cast::<Option<T>>()
                .as_ref()
        };
        Some((handle, row.as_ref()?))
    }

    /// The next live row at or after `cursor`, the cursor moved past it, so a caller can walk the
    /// table while it changes it.
    pub fn next_from(&self, cursor: &mut usize) -> Option<(Handle<K>, &T)> {
        self.next_in(cursor, State::Live, KindMask::ALL)
    }

    /// [`Self::next_from`] of the rows of the kinds in `kinds` alone, read off each slot: no row
    /// of another kind is read.
    pub fn next_in_kinds(&self, cursor: &mut usize, kinds: KindMask) -> Option<(Handle<K>, &T)> {
        self.next_in(cursor, State::Live, kinds)
    }

    /// The next retired row at or after `cursor`, the cursor moved past it: one removed while
    /// pinned, which keeps its slot until its last pin is given back. What a walk that finds the
    /// rows whose last call ended reads, so no list of them is kept beside the table.
    pub fn next_retired_from(&self, cursor: &mut usize) -> Option<(Handle<K>, &T)> {
        self.next_in(cursor, State::Retired, KindMask::ALL)
    }

    /// The next row at or after `cursor` whose slot is in `state` and whose kind is in `kinds`,
    /// the cursor moved past it.
    fn next_in(
        &self,
        cursor: &mut usize,
        state: State,
        kinds: KindMask,
    ) -> Option<(Handle<K>, &T)> {
        loop {
            let (handle, row) = self.next_place(
                cursor,
                state,
                kinds,
                self.rows.lent_seq(),
                self.rows.rows_at(),
            )?;
            // SAFETY: the place of a row of this table's column, read while the table is borrowed.
            if let Some(row) = unsafe { row.cast::<Option<T>>().as_ref() }.as_ref() {
                return Some((handle, row));
            }
        }
    }

    /// The handle and the place of the next row at or after `cursor` whose slot is in `state`, the
    /// cursor moved past it, the rows' column at `rows` (and, where it is a lent table, at
    /// `lent`), read as the caller borrowed it. One call of the walk every table shares
    /// ([`next_lent_row`] where both columns are lent tables, [`next_row`] elsewhere), so a walk
    /// inlined in its caller is the call and the check of the row.
    fn next_place(
        &self,
        cursor: &mut usize,
        state: State,
        kinds: KindMask,
        lent: Option<NonNull<LentSeq<u8>>>,
        rows: RowsAt,
    ) -> Option<(Handle<K>, NonNull<u8>)> {
        let found = if let (Some(meta), Some(lent)) = (self.meta.as_lent_ref(), lent) {
            // SAFETY: `lent` is this table's rows column, a lent table of `Option<T>`, whose
            // stride is `STRIDE`, and `meta` is its metadata column.
            unsafe { next_lent_row(meta, lent, Self::STRIDE, cursor, state, kinds) }
        } else {
            next_row(&self.meta, rows, Self::STRIDE, cursor, state, kinds)
        };
        found.map(|(handle, row)| (handle.tag(), row))
    }

    /// The live row whose place in the table's column lies over the address `at` (an address
    /// inside the row, such as one of its columns lent out by its address), named by its handle:
    /// what a holder that kept only that address finds the row by. `None` for an address no live
    /// row covers.
    pub fn handle_over(&self, at: *const u8) -> Option<Handle<K>> {
        let place = self.rows.place_over(at)?;
        self.live_handle_at(place).map(|(handle, _)| handle)
    }

    /// The live row at `place`, whatever its generation, with its handle, to read: what a reader
    /// that keeps places rather than handles reads, one that is valid only while the table does
    /// not change.
    pub(crate) fn live_handle_at(&self, place: usize) -> Option<(Handle<K>, &T)> {
        let slot = self.meta.get(place)?;
        if slot.state != State::Live {
            return None;
        }
        let handle = Handle::at(place, slot.generation)?;
        Some((handle, self.rows.get(place)?.as_ref()?))
    }

    /// Every live row, in slot order: the walk every table shares, a call for each row
    /// ([`Self::next_from`]).
    pub fn iter(&self) -> impl Iterator<Item = (Handle<K>, &T)> + '_ {
        self.iter_in(KindMask::ALL)
    }

    /// Every live row of the kinds in `kinds`, in slot order ([`Self::next_in_kinds`]).
    pub fn iter_in(&self, kinds: KindMask) -> impl Iterator<Item = (Handle<K>, &T)> + '_ {
        let mut cursor = 0;
        core::iter::from_fn(move || self.next_in_kinds(&mut cursor, kinds))
    }

    /// Every live row, in slot order, to change: the walk every table shares, over the rows'
    /// column as this borrow reaches it.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Handle<K>, &mut T)> + '_ {
        self.iter_mut_in(KindMask::ALL)
    }

    /// [`Self::iter_mut`] of the rows of the kinds in `kinds` alone.
    pub fn iter_mut_in(
        &mut self,
        kinds: KindMask,
    ) -> impl Iterator<Item = (Handle<K>, &mut T)> + '_ {
        let lent = self.rows.lent_rows();
        let rows = self.rows.rows_at_mut();
        let table: &Self = self;
        let mut cursor = 0;
        core::iter::from_fn(move || loop {
            let (handle, row) = table.next_place(&mut cursor, State::Live, kinds, lent, rows)?;
            // SAFETY: the place of a live row of this table's column, reached through the column
            // as the table's mutable borrow lent it, which the walk holds for as long as the rows it
            // hands out; the walk hands each row out once, as it moves past each slot once.
            if let Some(row) = unsafe { row.cast::<Option<T>>().as_mut() }.as_mut() {
                return Some((handle, row));
            }
        })
    }
}

impl<K, T, const N: usize, P: Storage, const KINDS: usize> Default for SlotMap<K, T, N, P, KINDS> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, T, const N: usize, P: Storage, const KINDS: usize> fmt::Debug
    for SlotMap<K, T, N, P, KINDS>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlotMap")
            .field("len", &self.len())
            .field("capacity", &self.capacity())
            .finish()
    }
}

impl<K, T, const N: usize, const KINDS: usize> SlotMap<K, T, N, Lent, KINDS> {
    /// A table of `rows` rows lent from `arena`: its metadata column, then its rows. Refused,
    /// with what was lent before kept by the arena, past the build's `N` or past what the arena
    /// has left.
    pub fn lent(arena: &mut Arena, rows: usize) -> Result<Self, LendRefused> {
        let mut lend = TableLender::new(arena);
        let table = Self::lent_from(&mut lend, rows);
        lend.finish().map(|()| table)
    }

    /// A table of `rows` rows lent by `lend`, as [`Self::lent`] lends one; a table of no rows,
    /// which refuses every insert, when it is refused or a table before it was. The columns are
    /// lent by one body for every row type (`lend_columns`), which tells them apart by the bytes
    /// of a row alone.
    pub fn lent_from(lend: &mut TableLender<'_>, rows: usize) -> Self {
        const {
            assert!(
                core::mem::align_of::<Option<T>>() <= ARENA_ALIGN,
                "a row of a lent table asks for more alignment than an arena's spans start on"
            )
        };
        let columns = lend_columns(lend, rows, N, Self::STRIDE);
        // SAFETY: `lend_columns` lent the rows' column for `room` rows of `Option<T>`, its
        // bytes counted for that type, lent to nothing before and starting on `ARENA_ALIGN`,
        // which is at least the type's alignment (asserted above), or a span of no rows that
        // starts there too; the metadata column likewise.
        let (meta, values) = unsafe {
            (
                BoundedVec::lent_over(columns.meta, columns.room),
                BoundedVec::lent_over(columns.rows.cast::<Option<T>>(), columns.room),
            )
        };
        Self {
            meta,
            rows: values,
            core: columns.core,
            held_of: [0; KINDS],
            kind: PhantomData,
        }
    }

    /// The bytes a table of `rows` rows takes in an arena ([`Self::lent`]). `None` past the
    /// address space.
    pub const fn arena_bytes(rows: usize) -> Option<usize> {
        match (
            Arena::table_bytes::<Meta>(rows),
            Arena::table_bytes::<Option<T>>(rows),
        ) {
            (Some(meta), Some(values)) => meta.checked_add(values),
            _ => None,
        }
    }
}

#[cfg(feature = "alloc")]
impl<K, T, const N: usize, const KINDS: usize> SlotMap<K, T, N, crate::bounded::OnUse, KINDS> {
    /// A table of at most `rows` rows, held to the build's `N`, that takes no memory until its first
    /// insert and then both of its columns' rows at once: what a session's open makes each of its
    /// tables with, from the limits it resolved. [`Self::new`] makes one of `N`.
    pub fn counted(rows: usize) -> Self {
        Self {
            meta: BoundedVec::counted(rows),
            rows: BoundedVec::counted(rows),
            core: Core::new(rows.min(N)),
            held_of: [0; KINDS],
            kind: PhantomData,
        }
    }

    /// Whether the table took the memory of its rows.
    pub fn holds_rows(&self) -> bool {
        self.meta.holds_rows() || self.rows.holds_rows()
    }
}

/// The two columns of a lent table: where the arena lent each, the rows each has room for, and
/// the core that counts them.
struct LentColumns {
    meta: NonNull<Meta>,
    rows: NonNull<u8>,
    room: u32,
    core: Core,
}

// SAFETY: both columns are sequences of a policy whose sequences are empty at all zero bytes
// (`ZeroSeqs`), the core of zero bytes holds nothing and is bound by its columns, zero counts of
// each kind are a table that holds no row, and the marker is no bytes.
unsafe impl<K, T, const N: usize, P: ZeroSeqs, const KINDS: usize> ZeroEmpty
    for SlotMap<K, T, N, P, KINDS>
{
}

/// The rows of a [`SlotMap`] of the region policy, which a region lays out beside the table: its
/// metadata column's and its rows' column's, `N` of each.
#[repr(C)]
pub struct SlotRows<T, const N: usize> {
    meta: [MaybeUninit<Meta>; N],
    rows: [MaybeUninit<Option<T>>; N],
}

// SAFETY: both columns are `MaybeUninit`, valid as any bytes, and hold no value until placed.
unsafe impl<T, const N: usize> ZeroEmpty for SlotRows<T, N> {}

impl<K, T, const N: usize, P: LaidOut, const KINDS: usize> SlotMap<K, T, N, P, KINDS> {
    /// The lines of a description ([`place_seqs`], [`lend_seqs`]) of this table's two columns,
    /// the table at `at` and, in a region, its [`SlotRows`] at `rows`.
    ///
    /// [`place_seqs`]: crate::bounded::place_seqs
    /// [`lend_seqs`]: crate::bounded::lend_seqs
    pub const fn places(at: usize, rows: usize) -> [SeqPlace; 2] {
        [
            SeqPlace::of::<Meta>(
                at.wrapping_add(core::mem::offset_of!(Self, meta)),
                rows.wrapping_add(core::mem::offset_of!(SlotRows<T, N>, meta)),
                N,
            ),
            SeqPlace::of::<Option<T>>(
                at.wrapping_add(core::mem::offset_of!(Self, rows)),
                rows.wrapping_add(core::mem::offset_of!(SlotRows<T, N>, rows)),
                N,
            ),
        ]
    }
}

/// Lend a table's two columns by `lend`, `rows` rows of each, at most `ceiling`: its metadata
/// column, then its rows' column of rows of `stride` bytes. Columns of no rows, and a core that
/// holds none, when one is refused or a table before them was. Out of line and untyped but for
/// the bytes of a row, so the tables of every row type are lent by this one body.
#[inline(never)]
fn lend_columns(
    lend: &mut TableLender<'_>,
    rows: usize,
    ceiling: usize,
    stride: usize,
) -> LentColumns {
    const {
        assert!(
            core::mem::align_of::<Meta>() <= ARENA_ALIGN,
            "a slot's metadata asks for more alignment than an arena's spans start on"
        )
    };
    let (meta, lent) = lend.lend_stride(rows, ceiling, core::mem::size_of::<Meta>());
    let (values, room) = lend.lend_stride(rows, ceiling, stride);
    // A refusal of the rows' column leaves the metadata's lent: neither holds a row then.
    let room = room.min(lent);
    LentColumns {
        meta: meta.cast::<Meta>(),
        rows: values,
        room,
        core: Core::new(room as usize),
    }
}

mod kinds;
pub(crate) use kinds::Column;
pub use kinds::{ColumnIter, ColumnRows, Headed, KindColumn, KindSlots, SlotMetaRows};

#[cfg(test)]
mod tests;
