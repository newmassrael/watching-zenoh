// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Fixed chunks laid over one span of memory: the one form every pool of fixed blocks takes,
//! whether the span is the process's pools, a session's arena or bytes a program lent.
//!
//! # A pool and a table
//!
//! A table of `N` classes of chunks ([`ChunkTable`]) is its plan and `N` pools. The plan
//! ([`ChunkPlan`]) is all that is fixed of the classes, which lie one after another in the order it
//! names, which need not be the order of their numbers: where each starts, the size and the count
//! of its chunks. A pool (`ChunkPool`) is what changes of one class: its first free chunk and how
//! many it holds. A table reads the plan where it lies, an image's in the image, and copies none of
//! it, and a pool of zero bytes is a class whose every chunk is free: so laying a table writes
//! where its span and its plan lie and nothing of a class, and a class no one takes from costs
//! nothing. Every step on a free list is a class's (`Class`), a take and a give, written once.
//!
//! What a table knows of its classes is in its value and its plan, not in the span: a span of the
//! classes is exactly the sum of their chunks' bytes and of the bytes each class's holder keeps
//! before its chunks, its lead ([`ChunkPlan::of`]), which the table never writes.
//!
//! # Free chunks
//!
//! The first [`LINK_BYTES`] of a free chunk link it to the next free chunk of its pool, so a take
//! and a give are one step each and the free chunks need no list beside them. A free chunk's link is kept as the distance past the chunk after it,
//! so a link of zero names the next chunk and a span of zeros is already every chunk free in
//! order: a table laid over zeroed memory ([`ChunkTable::lay`]) writes nothing into it, and one
//! laid over memory of any bytes writes one link in each chunk ([`ChunkTable::clear_links`]).
//! A chunk taken is its holder's whole: the link is written again when it is given back.
//!
//! A pool keeps no mark of which chunks are held: a holder gives back only a chunk it holds,
//! once. A give-back a table can tell is wrong (a place that is no chunk's start, a class that
//! holds none) changes nothing.
//!
//! # Chunks that wait for their pages
//!
//! A table over a block its memory reserved and has not committed whole (`commit-rows`,
//! `ChunkTable::commit`) hands out the chunks committed so far, and commits the next of them
//! where a take finds no other free: the one step the pages are asked at, so a take that finds a
//! chunk free costs nothing more. The chunks that wait are free and count as such; a take whose
//! pages are refused is refused as one of a full pool is.
//!
//! A pool or a table is reached by one holder at a time (`&mut`): one several threads take from
//! is held behind its owner's lock.

use core::num::NonZeroU32;
use core::ptr::NonNull;

#[cfg(feature = "commit-rows")]
use crate::late_commit::{LateRows, OpenCommit};

// A class its holders take from through copies of one handle, with no lock: its free list is this
// module's, its head a word swapped whole.
mod shared;
#[cfg(target_has_atomic = "32")]
pub use shared::NativeHead;
pub use shared::{FreeList, HeadWord, LinkWord, SharedChunks, CHUNK_ALIGN, CLASS_RECORD};

/// The bytes at the start of a chunk that link it to another: a `u32`, aligned as one. A chunk's
/// size and the span's start are multiples of it.
pub const LINK_BYTES: usize = core::mem::size_of::<u32>();

/// The bound of the chunks' indices, none of which is it.
const END: u32 = u32::MAX;

/// The free chunk a free list's link names from chunk `at`: the link is the distance past the chunk
/// after it, so a link of zero names the next chunk and a span of zeros is every chunk free in
/// order. The one reading of a link, whichever class keeps it.
const fn next_of(at: u32, past: u32) -> u32 {
    at.wrapping_add(1).wrapping_add(past)
}

/// The link chunk `at` keeps to name free chunk `next`, as [`next_of`] reads it.
const fn past_of(at: u32, next: u32) -> u32 {
    next.wrapping_sub(at.wrapping_add(1))
}

/// A chunk of a class ([`SharedChunks`]), by its place among the class's chunks.
// Kept as the place and one, so that a chunk or none is one word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkId(NonZeroU32);

impl ChunkId {
    /// The first chunk of a class.
    #[cfg(test)]
    const FIRST: Self = Self(NonZeroU32::MIN);

    /// The chunk's place among its class's chunks.
    pub const fn index(self) -> usize {
        self.at() as usize
    }

    /// [`Self::index`] as the word the chunks keep it in.
    const fn at(self) -> u32 {
        self.0.get().wrapping_sub(1)
    }

    /// The chunk at place `at`; none for [`END`], which is no chunk's.
    const fn linked(at: u32) -> Option<Self> {
        match NonZeroU32::new(at.wrapping_add(1)) {
            Some(word) => Some(Self(word)),
            None => None,
        }
    }
}

/// One class of a plan: `count` chunks of `size` bytes each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChunkClass {
    /// The bytes of each chunk: a multiple of [`LINK_BYTES`], at least one link, at most a
    /// `u32`'s worth.
    pub size: usize,
    /// How many chunks the class has; zero is a class of none.
    pub count: usize,
}

/// What a table keeps of one class beside its plan: the head of its free list and how many of its
/// chunks are held, so its free count is one subtraction ([`Self::free`]). All zero bytes are a
/// class whose every chunk is free, so a table over zeroed memory is laid with none of them
/// written. Neither `Clone` nor `Copy`: a pool is the one holder of its free list.
#[derive(Debug, Default)]
struct ChunkPool {
    /// The first free chunk, by its place in the class; the class's count or past it when none is.
    vacant: u32,
    held: u32,
    /// How many chunks, the last of the class, wait for their pages: none for a class none of whose
    /// chunks waits.
    #[cfg(feature = "commit-rows")]
    shut: u32,
    /// How far the class's chunks are committed ([`ChunkTable::commit`]).
    #[cfg(feature = "commit-rows")]
    late: LateRows,
}

/// One class of a table, as a step on its free list is made: what its plan says of it, where its
/// first chunk lies and what the table keeps of it.
struct Class<'t> {
    planned: &'t Planned,
    first: NonNull<u8>,
    pool: &'t mut ChunkPool,
}

impl Class<'_> {
    /// How many chunks, from the first, a take finds without asking for a page: the count where
    /// none waits.
    const fn open(&self) -> u32 {
        #[cfg(feature = "commit-rows")]
        {
            self.planned.count.wrapping_sub(self.pool.shut)
        }
        #[cfg(not(feature = "commit-rows"))]
        {
            self.planned.count
        }
    }

    /// The first byte of chunk `at`, below the count.
    fn chunk(&self, at: u32) -> NonNull<u8> {
        // SAFETY: `at` is below the count, so the chunk lies in the class's part of the span.
        unsafe {
            self.first
                .add((at as usize).wrapping_mul(self.planned.size as usize))
        }
    }

    /// A free chunk, by its place in the class, and its first byte, held until it is given back;
    /// `None`, changing nothing, when none is free. The one body every take is.
    fn take(mut self) -> Option<(u32, NonNull<u8>)> {
        let at = self.pool.vacant;
        if at >= self.open() && !self.reach_waiting(at) {
            return None;
        }
        let chunk = self.chunk(at);
        // SAFETY: `at` is the head of the free list, below the count: a free chunk, which holds the
        // distance to the next free one past the chunk after it in its first bytes, at whatever
        // alignment its size leaves it.
        let past = unsafe { chunk.cast::<u32>().as_ptr().read_unaligned() };
        self.pool.vacant = next_of(at, past);
        self.pool.held = self.pool.held.wrapping_add(1);
        Some((at, chunk))
    }

    /// Whether chunk `at`, the head of the free list past the chunks committed, is one once its
    /// page is committed here: `false` at the list's end, or when the memory has no page to give,
    /// with nothing changed.
    #[cfg(feature = "commit-rows")]
    #[cold]
    #[inline(never)]
    fn reach_waiting(&mut self, at: u32) -> bool {
        let (size, room) = (self.planned.size as usize, self.planned.count as usize);
        let needed = (at as usize).wrapping_add(1).wrapping_mul(size);
        // SAFETY: the class's chunks start at `first`, chunk `at` is one of them, and what the pool
        // keeps is the walk's answer for them (`ChunkTable::commit`); a table is reached by one
        // holder at a time.
        if at >= self.planned.count || !unsafe { self.pool.late.reach(self.first, needed) } {
            return false;
        }
        self.pool.shut = shut_of(&self.pool.late, size, room);
        true
    }

    /// No chunk of a table waits: past the count the list is at its end.
    #[cfg(not(feature = "commit-rows"))]
    #[inline(always)]
    fn reach_waiting(&mut self, _at: u32) -> bool {
        false
    }

    /// Put chunk `at`, which its holder gives up, at the head of the free list; `false`, changing
    /// nothing, for a place of no chunk handed out or a class that holds none. The one body every
    /// give-back is.
    fn give(self, at: u32) -> bool {
        if at >= self.open() || self.pool.held == 0 {
            return false;
        }
        // SAFETY: the chunk lies in the span and is free, its holder gave it up, so its first
        // bytes are free to hold the link.
        unsafe {
            self.chunk(at)
                .cast::<u32>()
                .as_ptr()
                .write_unaligned(past_of(at, self.pool.vacant));
        }
        self.pool.vacant = at;
        self.pool.held = self.pool.held.wrapping_sub(1);
        true
    }
}

/// How many of a class's `room` chunks of `size` bytes wait past those `late` has committed: at
/// most the count, a `u32`.
#[cfg(feature = "commit-rows")]
const fn shut_of(late: &LateRows, size: usize, room: usize) -> u32 {
    room.wrapping_sub(late.committed_rows(size, room)) as u32
}

/// A table of chunks of `N` classes over a span of memory, laid by a plan it reads its classes
/// from ([`ChunkPlan`]): where each lies, the size and the count of its chunks. Beside the plan it
/// keeps of each class what changes, its free list (`ChunkPool`). The span is the memory's
/// owner's, which lends it for as long as the table and every chunk taken from it live.
#[derive(Debug)]
pub struct ChunkTable<const N: usize> {
    base: NonNull<u8>,
    plan: NonNull<ChunkPlan<N>>,
    /// The plan's, beside where the span starts: a holder that asks whether a place is the table's
    /// reads no plan for a place that is not.
    bytes: usize,
    pools: [ChunkPool; N],
}

// SAFETY: the table is reached through `&mut` alone and names memory lent to it alone, and a plan
// nothing writes, so it may move to another thread with its owner, as the memory does.
unsafe impl<const N: usize> Send for ChunkTable<N> {}

impl<const N: usize> ChunkTable<N> {
    /// Lay the table at `at` over the span at `base` by `plan`, every chunk free: where the span
    /// and the plan lie and the span's bytes, and no class of the plan read or written.
    ///
    /// # Safety
    /// `at` is a place for a table, all of its bytes zero. `plan` stands, unwritten, as long as the
    /// table. `base` is aligned to a link ([`LINK_BYTES`]), and the plan's bytes
    /// ([`ChunkPlan::bytes`]) from it are valid for reads and writes, used by nothing but the table
    /// and the chunks it hands out, and stay so while the table or a chunk it handed out lives.
    /// They are zero, or the links are written before the first take ([`Self::clear_links`]).
    pub unsafe fn lay(at: *mut Self, base: NonNull<u8>, plan: NonNull<ChunkPlan<N>>) {
        debug_assert!(
            (base.as_ptr() as usize).is_multiple_of(LINK_BYTES),
            "a span starts on a link"
        );
        // SAFETY: the caller's; the pools are left as they are, zero, every chunk free.
        unsafe {
            core::ptr::addr_of_mut!((*at).base).write(base);
            core::ptr::addr_of_mut!((*at).plan).write(plan);
            core::ptr::addr_of_mut!((*at).bytes).write(plan.as_ref().bytes);
        }
    }

    /// Write the link of every chunk as a zeroed span holds it, one word in each chunk and nothing
    /// else, for a table laid over a span whose bytes may be anything ([`Self::lay`]): none of its
    /// chunks is held.
    pub fn clear_links(&mut self) {
        for class in 0..N {
            if let Some(class) = self.class(class) {
                for at in 0..class.planned.count {
                    // SAFETY: `at` is below the count, and the span is the table's alone.
                    unsafe { class.chunk(at).cast::<u32>().as_ptr().write(0) };
                }
            }
        }
    }

    /// Commit the chunks of the table just laid ([`Self::lay`]) `at` bytes into the block `walk`
    /// commits: the first `kept` of each class now, the rest a chunk of pages at a time as a take
    /// finds no other free. `false` when the memory has no page to give: the table is then dropped
    /// with nothing taken from it.
    ///
    /// # Safety
    /// The table was laid `at` bytes into the block, at or past the walk's place, and has handed out
    /// no chunk; its bytes are zero once they are committed, and the block and its account stand as
    /// long as the table.
    #[cfg(feature = "commit-rows")]
    #[inline(never)]
    pub unsafe fn commit(&mut self, at: usize, kept: usize, walk: &mut OpenCommit) -> bool {
        let plan = self.plan();
        for &number in &plan.order {
            let Some(Class { planned, pool, .. }) = self.class(number as usize) else {
                return false;
            };
            let (size, room) = (planned.size as usize, planned.count as usize);
            // SAFETY: the caller's: the class lies `start` bytes into the span, after the ones
            // before it in the plan's order.
            let late = unsafe { walk.column(at.wrapping_add(planned.start), size, room, kept) };
            let Some(late) = late else {
                return false;
            };
            pool.shut = shut_of(&late, size, room);
            pool.late = late;
        }
        true
    }

    /// The bytes of class `class` reserved and not committed yet; 0 past the classes.
    #[cfg(feature = "commit-rows")]
    pub fn waiting_in(&self, class: usize) -> usize {
        self.pools.get(class).map_or(0, |pool| pool.late.waiting())
    }

    /// The plan the table was laid by, borrowed for as long as the caller asks: it stands as long
    /// as the table and nothing writes it.
    fn plan<'t>(&self) -> &'t ChunkPlan<N> {
        // SAFETY: the contract of `Self::lay`; no borrow of it outlives a call of the table's.
        unsafe { self.plan.as_ref() }
    }

    /// Class `class` as a step on its free list is made; `None` past the classes.
    fn class(&mut self, class: usize) -> Option<Class<'_>> {
        let planned = self.plan().classes.get(class)?;
        Some(Class {
            planned,
            first: self.start(planned),
            pool: self.pools.get_mut(class)?,
        })
    }

    /// The first byte of the chunks of the class `planned` is of; the end of a span before it for a
    /// class of no chunk.
    fn start(&self, planned: &Planned) -> NonNull<u8> {
        // SAFETY: the plan lays the class `start` bytes into the span, or at its end
        // (`ChunkPlan::of`).
        unsafe { self.base.add(planned.start) }
    }

    /// The bytes of the table's span.
    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    /// The first byte of the table's span.
    pub const fn base(&self) -> NonNull<u8> {
        self.base
    }

    /// The bytes of a chunk of class `class`; 0 past the classes.
    pub fn size(&self, class: usize) -> usize {
        let class = self.plan().classes.get(class);
        class.map_or(0, |class| class.size as usize)
    }

    /// How many chunks class `class` has; 0 past the classes.
    pub fn capacity(&self, class: usize) -> usize {
        let class = self.plan().classes.get(class);
        class.map_or(0, |class| class.count as usize)
    }

    /// How many chunks of class `class` are free now; 0 past the classes.
    pub fn free_in(&self, class: usize) -> usize {
        let held = self.pools.get(class).map_or(0, |pool| pool.held as usize);
        self.capacity(class).wrapping_sub(held)
    }

    /// A free chunk of class `class`, by its place among the class's chunks, and its first byte, of
    /// [`Self::size`] bytes, held until it is given back by it ([`Self::give_place`]); `None` when
    /// the class has none free, or past the classes.
    #[inline(never)]
    pub fn take_place(&mut self, class: usize) -> Option<(usize, NonNull<u8>)> {
        let (at, chunk) = self.class(class)?.take()?;
        Some((at as usize, chunk))
    }

    /// Give back the chunk whose first byte is `place`, where `out` says it is held, asked with
    /// the table, the chunk's class and its place among the class's chunks: the class, or `None`,
    /// changing nothing, for a place that is no chunk's start, of which `out` is not asked, for a
    /// chunk `out` says is free, or one of a class that holds none. The place is found once, for
    /// a holder that keeps a mark of each chunk ([`Self::class_start`]) as for one that keeps none.
    pub fn give_place(
        &mut self,
        place: NonNull<u8>,
        out: impl FnOnce(&Self, usize, usize) -> bool,
    ) -> Option<usize> {
        let (class, at) = self.find(place)?;
        if !out(self, class, at as usize) {
            return None;
        }
        self.class(class)?.give(at).then_some(class)
    }

    /// The first byte of class `class`'s chunks, where its lead ends ([`ChunkPlan::of`]);
    /// `None` past the classes.
    pub fn class_start(&self, class: usize) -> Option<NonNull<u8>> {
        Some(self.start(self.plan().classes.get(class)?))
    }

    /// The chunk whose first byte is `place`: its class and its place among the class's chunks;
    /// `None` for a place that is no chunk's start. The classes lie in the plan's order, each past
    /// its lead, and a class of no chunk starts where the next one's lead does, so the class a place
    /// in the span lies in is the last in that order that starts at or before it, found by halves
    /// over where each starts; a place in a lead lies past the class before it, and is no chunk's
    /// start.
    fn find(&self, place: NonNull<u8>) -> Option<(usize, u32)> {
        let into = (place.as_ptr() as usize).checked_sub(self.base.as_ptr() as usize)?;
        if into >= self.bytes {
            return None;
        }
        let plan = self.plan();
        let planned = |number: &u8| plan.classes.get(*number as usize);
        let laid = plan
            .order
            .partition_point(|number| planned(number).is_some_and(|class| class.start <= into))
            .checked_sub(1)?;
        let number = plan.order.get(laid)?;
        let class = planned(number)?;
        let within = into.wrapping_sub(class.start);
        let at = within.checked_div(class.size as usize)?;
        (at.wrapping_mul(class.size as usize) == within && at < class.count as usize)
            .then_some((*number as usize, at as u32))
    }
}

/// A plan of a table of `N` classes, checked and laid once: where each class lies, the size and the
/// count of its chunks, and the bytes of the span. Made where the classes are known, which for a
/// plan of constants is when the program is compiled; the table laid by it reads it where it lies
/// ([`ChunkTable::lay`]) and keeps no copy of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkPlan<const N: usize> {
    classes: [Planned; N],
    /// The classes' numbers in the order they lie in the span.
    order: [u8; N],
    bytes: usize,
}

/// Where a class of a plan lies: its chunks' size and count, and the bytes into the span where it
/// starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Planned {
    size: u32,
    count: u32,
    start: usize,
}

impl Planned {
    /// A class of no chunk.
    const NONE: Self = Self {
        size: 0,
        count: 0,
        start: 0,
    };
}

impl<const N: usize> ChunkPlan<N> {
    /// The plan of no chunk, which lays a table of none: zero bytes throughout, so an image keeps no
    /// copy of it to start a plan from.
    pub const NONE: Self = Self {
        classes: [Planned::NONE; N],
        order: [0; N],
        bytes: 0,
    };

    /// The plan of `classes`, each class's lead and then its chunks, the classes one after another
    /// in the order `order` names them, each class by its number in `classes`. A class's lead, in
    /// `leads` by the class's number, is the bytes just before its first chunk that the table
    /// neither writes nor hands out ([`ChunkTable::class_start`]): its holder's, as what it keeps
    /// of each chunk of the class, beside the chunks a take of the class writes. `None` for a plan no
    /// table is laid by: an order that does not name every class once, a chunk of no link, a size or
    /// a lead that is not a whole number of links or a size past a `u32`, more chunks of a class
    /// than a place names, or more bytes than the address space holds.
    pub const fn of(
        classes: &[ChunkClass; N],
        leads: &[usize; N],
        order: &[u8; N],
    ) -> Option<Self> {
        let mut plan = Self::NONE;
        plan.order = *order;
        let mut total = 0usize;
        let mut at = 0;
        while at < N {
            let number = order[at] as usize;
            let mut before = 0;
            while before < at {
                if order[before] == order[at] {
                    return None;
                }
                before += 1;
            }
            if number >= N {
                return None;
            }
            let class = &classes[number];
            let Some((start, after)) = add_class(class, leads[number], total) else {
                return None;
            };
            // `add_class` holds the size and the count below a `u32`'s end.
            plan.classes[number] = Planned {
                size: class.size as u32,
                count: class.count as u32,
                start,
            };
            total = after;
            at += 1;
        }
        plan.bytes = total;
        Some(plan)
    }

    /// The bytes of the span the plan lays: every class's lead and chunks and nothing beside them.
    pub const fn bytes(&self) -> usize {
        self.bytes
    }
}

/// Where `class`'s chunks start past its lead of `lead` bytes, and the bytes of a plan after it,
/// those before it being `total`; `None` for a class no table is laid by ([`ChunkPlan::of`]).
const fn add_class(class: &ChunkClass, lead: usize, total: usize) -> Option<(usize, usize)> {
    if (class.count != 0
        && (class.size < LINK_BYTES
            || !class.size.is_multiple_of(LINK_BYTES)
            || class.size > u32::MAX as usize))
        || class.count >= END as usize
        || !lead.is_multiple_of(LINK_BYTES)
    {
        return None;
    }
    let Some(start) = total.checked_add(lead) else {
        return None;
    };
    let Some(bytes) = class.size.checked_mul(class.count) else {
        return None;
    };
    match start.checked_add(bytes) {
        Some(total) => Some((start, total)),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// Memory aligned to a link.
    struct Span([u32; 64]);

    /// A pattern no table writes.
    const DIRTY: u32 = 0xA5A5_A5A5;

    impl Span {
        /// A span of the pattern no table writes.
        fn dirty() -> Self {
            Self([DIRTY; 64])
        }

        /// A zeroed span, as a table laid without writing its links asks.
        fn zeroed() -> Self {
            Self([0; 64])
        }

        fn base(&mut self) -> NonNull<u8> {
            NonNull::new(self.0.as_mut_ptr().cast::<u8>()).expect("an array")
        }
    }

    const fn class(size: usize, count: usize) -> ChunkClass {
        ChunkClass { size, count }
    }

    /// The classes numbered in the order they are listed: `0..N`.
    fn in_order<const N: usize>() -> [u8; N] {
        core::array::from_fn(|at| at as u8)
    }

    /// The plan of `classes` with no lead, in the order they are listed.
    fn plan<const N: usize>(classes: [ChunkClass; N]) -> ChunkPlan<N> {
        ChunkPlan::of(&classes, &[0; N], &in_order()).expect("a plan of whole links")
    }

    /// The bytes of the span of `classes` with no lead; `None` where no table is laid by them.
    fn span_of<const N: usize>(classes: [ChunkClass; N]) -> Option<usize> {
        ChunkPlan::of(&classes, &[0; N], &in_order()).map(|plan| plan.bytes())
    }

    /// The table of `plan`, made aside over the span at `base`.
    ///
    /// # Safety
    /// As [`ChunkTable::lay`]'s, but for the table's own place: the plan outlives the table.
    unsafe fn laid<const N: usize>(base: NonNull<u8>, plan: &ChunkPlan<N>) -> ChunkTable<N> {
        let mut table = core::mem::MaybeUninit::<ChunkTable<N>>::zeroed();
        // SAFETY: the place is a table's, zero; the rest is the caller's. What the lay leaves, the
        // pools, is a value of its type in zero bytes.
        unsafe {
            ChunkTable::lay(table.as_mut_ptr(), base, NonNull::from(plan));
            table.assume_init()
        }
    }

    /// Give back the chunk whose first byte is `place` as a holder that keeps no mark of its own:
    /// the class it was of; `None` where the table gives nothing back.
    fn give_place<const N: usize>(table: &mut ChunkTable<N>, place: NonNull<u8>) -> Option<usize> {
        table.give_place(place, |_, _, _| true)
    }

    /// The place `bytes` into the array at `base`.
    fn at(base: NonNull<u8>, bytes: usize) -> NonNull<u8> {
        assert!(bytes < size_of::<Span>(), "inside the array");
        // SAFETY: inside the array the span is.
        unsafe { base.add(bytes) }
    }

    /// A place names its chunk, the last place a chunk can have among them, and the end names none;
    /// a chunk or none is one word. Turned red by a place that names the chunk after or before its
    /// own, or by an identity with no room for none.
    #[test]
    fn a_place_names_its_chunk_and_the_end_none() {
        for at in [0, 1, 7, END - 1] {
            assert_eq!(ChunkId::linked(at).map(ChunkId::index), Some(at as usize));
        }
        assert_eq!(ChunkId::linked(END), None);
        assert_eq!(
            core::mem::size_of::<Option<ChunkId>>(),
            core::mem::size_of::<u32>()
        );
    }

    /// A plan of constants is made when the program is compiled, and a table laid by it holds the
    /// classes as listed, each starting past the ones before it; a plan no table is laid by is
    /// never made. Turned red by a plan that lays its classes in another order or at other places.
    #[test]
    fn a_plan_of_constants_is_laid_when_compiled_and_lays_its_classes_in_order() {
        const PLAN: Option<ChunkPlan<3>> = ChunkPlan::of(
            &[class(16, 2), class(0, 0), class(32, 1)],
            &[0; 3],
            &[0, 1, 2],
        );
        const REFUSED: Option<ChunkPlan<1>> = ChunkPlan::of(&[class(6, 1)], &[0], &[0]);
        let plan = PLAN.expect("a plan of whole links");
        assert_eq!((plan.bytes(), REFUSED), (64, None));
        let mut span = Span::zeroed();
        let base = span.base();
        // SAFETY: the array is aligned, zeroed, holds the span and is used by nothing else.
        let mut table = unsafe { laid(base, &plan) };
        assert_eq!((table.base(), table.bytes()), (base, 64));
        assert_eq!(
            [0, 1, 2, 3].map(|class| (table.size(class), table.capacity(class))),
            [(16, 2), (0, 0), (32, 1), (0, 0)]
        );
        let (_, large) = table.take_place(2).expect("the large chunk");
        assert_eq!(large, at(base, 32), "past the two small ones");
        assert_eq!(give_place(&mut table, large), Some(2));
    }

    /// A span is its classes' chunks and nothing beside them; a plan of a chunk shorter than a
    /// link, of a size that is no whole number of links, or past the address space lays none.
    /// Turned red by a table that keeps anything of its own in the span.
    #[test]
    fn a_span_is_its_chunks_and_nothing_else() {
        assert_eq!(span_of([class(16, 3), class(32, 2)]), Some(3 * 16 + 2 * 32));
        assert_eq!(span_of([class(16, 0)]), Some(0));
        assert_eq!(
            span_of([class(0, 0), class(16, 1)]),
            Some(16),
            "a class of no chunk has no size to check"
        );
        assert_eq!(span_of([class(0, 1)]), None);
        assert_eq!(span_of([class(6, 1)]), None);
        assert_eq!(span_of([class(usize::MAX - 3, 2)]), None);
        assert_eq!(
            span_of([class(LINK_BYTES, END as usize)]),
            None,
            "a place past the last names no chunk"
        );
    }

    /// Laying a table writes where its span and its plan lie and nothing of a class: no byte of the
    /// span, and none of what it keeps of its classes, which zero bytes already say is free. Turned red
    /// by a lay that writes the chunks, or one that writes what it keeps of a class.
    #[test]
    fn laying_a_table_writes_nothing_of_a_class() {
        let mut span = Span::dirty();
        let base = span.base();
        let plan = plan([class(16, 3), class(32, 2)]);
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let table = unsafe { laid(base, &plan) };
        assert_eq!(table.bytes(), 112);
        assert!(
            table
                .pools
                .iter()
                .all(|pool| (pool.vacant, pool.held) == (0, 0)),
            "as the zero bytes were"
        );
        assert_eq!((table.free_in(0), table.free_in(1)), (3, 2));
        assert!(span.0.iter().all(|&word| word == DIRTY));
    }

    /// Two tables laid by one plan keep a free list each: the plan holds nothing a take changes.
    /// Turned red by a step that writes what the tables share.
    #[test]
    fn two_tables_of_one_plan_keep_their_own_lists() {
        let plan = plan([class(16, 2)]);
        let (mut one, mut other) = (Span::zeroed(), Span::zeroed());
        // SAFETY: the arrays are aligned, zeroed, hold the span and are used by nothing else.
        let (mut one, mut other) = unsafe { (laid(one.base(), &plan), laid(other.base(), &plan)) };
        assert!(one.take_place(0).is_some());
        assert_eq!((one.free_in(0), other.free_in(0)), (1, 2));
        assert_eq!(other.take_place(0).map(|(at, _)| at), Some(0));
        assert_eq!(one.take_place(0).map(|(at, _)| at), Some(1));
    }

    /// A class hands out its chunks never handed out lowest first, a chunk given back before any
    /// of them, and refuses once all are held; its free count follows each step, and another
    /// class's chunks are never handed out for it. Turned red by a take that reaches another
    /// class, a free list that loses a chunk given back, or a count that drifts.
    #[test]
    fn a_class_takes_given_back_chunks_first_and_refuses_when_full() {
        let mut span = Span::zeroed();
        let base = span.base();
        let plan = plan([class(16, 3), class(32, 2)]);
        // SAFETY: the array is aligned, zeroed, holds the span and is used by nothing else.
        let mut table = unsafe { laid(base, &plan) };
        assert_eq!([0, 1, 2].map(|class| table.free_in(class)), [3, 2, 0]);
        assert_eq!(table.take_place(0), Some((0, at(base, 0))));
        assert_eq!(table.take_place(0), Some((1, at(base, 16))));
        assert_eq!(give_place(&mut table, at(base, 0)), Some(0));
        assert_eq!(table.free_in(0), 2);
        assert_eq!(
            table.take_place(0),
            Some((0, at(base, 0))),
            "the chunk given back first"
        );
        assert_eq!(table.take_place(0), Some((2, at(base, 32))));
        assert_eq!(table.take_place(0), None, "three chunks, all held");
        assert_eq!(table.free_in(0), 0);
        assert_eq!(table.free_in(1), 2, "the other class is untouched");
        assert_eq!(table.take_place(1), Some((0, at(base, 48))));
        assert_eq!(table.take_place(2), None, "no third class");
        for place in [0, 16, 32] {
            assert_eq!(give_place(&mut table, at(base, place)), Some(0));
        }
        assert_eq!(give_place(&mut table, at(base, 48)), Some(1));
        assert_eq!([0, 1].map(|class| table.free_in(class)), [3, 2]);
    }

    /// A chunk taken by its place is given back by its place alone, which names its class; a
    /// place inside a chunk, before or past the span, or of a class that holds none gives nothing
    /// back. Turned red by a give-back that finds the wrong class, a place inside a chunk read as
    /// its start, or a free list that takes in a chunk while its class holds none.
    #[test]
    fn a_wrong_give_back_changes_nothing_and_only_a_start_names_a_chunk() {
        let mut span = Span::zeroed();
        let base = span.base();
        let plan = plan([class(16, 2), class(32, 2)]);
        // SAFETY: the array is aligned, zeroed, holds the span past its first link and is used by
        // nothing else.
        let mut table = unsafe { laid(at(base, LINK_BYTES), &plan) };
        let place = |bytes: usize| at(base, bytes + LINK_BYTES);
        let (_, small) = table.take_place(0).expect("a free chunk");
        assert_eq!(
            give_place(&mut table, place(32)),
            None,
            "a class that holds none"
        );
        let (_, large) = table.take_place(1).expect("a free chunk");
        assert_eq!(large, place(32));
        for (wrong, why) in [
            (place(48), "inside a chunk"),
            (place(96), "past the span"),
            (base, "before the span"),
        ] {
            assert_eq!(give_place(&mut table, wrong), None, "{why}");
        }
        assert_eq!(table.free_in(1), 1, "nothing given back yet");
        assert_eq!(give_place(&mut table, large), Some(1));
        assert_eq!(give_place(&mut table, small), Some(0));
        assert_eq!(
            give_place(&mut table, small),
            None,
            "given back already, nothing held"
        );
        assert_eq!([0, 1].map(|class| table.free_in(class)), [2, 2]);
    }

    /// A chunk given back by its first byte asks its holder whether it is out, by its class and its
    /// place among that class's chunks, and goes back only where the holder says so; a place
    /// inside a chunk asks nothing and gives nothing back. Turned red by a place read in the wrong
    /// class or as the wrong chunk of it, a chunk given back that its holder says is free, or a
    /// holder asked of a place that is no chunk's start.
    #[test]
    fn a_chunk_given_back_by_its_place_asks_its_holder_by_its_class_and_place() {
        let mut span = Span::zeroed();
        let base = span.base();
        let plan = plan([class(16, 2), class(32, 2)]);
        // SAFETY: the array is aligned, zeroed, holds the span and is used by nothing else.
        let mut table = unsafe { laid(base, &plan) };
        let (_, large) = table.take_place(1).expect("a free chunk");
        let mut asked = None;
        let inside = table.give_place(at(base, 48), |_, class, place| {
            asked = Some((class, place));
            true
        });
        assert_eq!((inside, asked), (None, None), "no chunk's start");
        let given = table.give_place(at(base, 64), |_, class, place| {
            asked = Some((class, place));
            false
        });
        assert_eq!(
            (given, asked),
            (None, Some((1, 1))),
            "a chunk its holder says is free"
        );
        assert_eq!(table.free_in(1), 1, "nothing given back");
        let given = table.give_place(large, |table, class, place| {
            asked = Some((class, place));
            table.class_start(class) == Some(large)
        });
        assert_eq!((given, asked), (Some(1), Some((1, 0))));
        assert_eq!(
            table.take_place(1),
            Some((0, large)),
            "the chunk given back first"
        );
    }

    /// A plan lays its classes in the order it is handed, each class's lead just before its chunks
    /// and past the chunks of the class laid before it; the table never writes a lead, and a place in
    /// one is no chunk's start. Turned red by a lead laid over the chunks of the class before it,
    /// classes laid in the order of their numbers, or a lead read or written as a chunk.
    #[test]
    fn each_class_lies_past_its_lead_in_the_order_handed() {
        let classes = [class(16, 3), class(32, 1), class(16, 0)];
        let plan = ChunkPlan::of(&classes, &[16, 8, 0], &[1, 2, 0]).expect("a plan of whole links");
        assert_eq!(plan.bytes(), 8 + 32 + 16 + 3 * 16);
        assert_eq!(
            span_of(classes),
            Some(plan.bytes() - 16 - 8),
            "the chunks alone, in any order"
        );
        let mut span = Span::dirty();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else; the links are
        // written before the first take.
        let mut table = unsafe { laid(base, &plan) };
        table.clear_links();
        assert_eq!(
            [0, 1, 2, 3].map(|class| table.class_start(class)),
            [
                Some(at(base, 56)),
                Some(at(base, 8)),
                Some(at(base, 40)),
                None
            ]
        );
        assert_eq!(table.take_place(0), Some((0, at(base, 56))));
        assert_eq!(table.take_place(1), Some((0, at(base, 8))));
        assert_eq!(table.take_place(2), None);
        for lead in [0, 4, 40, 52] {
            assert_eq!(table.find(at(base, lead)), None, "a lead's byte {lead}");
        }
        assert_eq!(table.find(at(base, 72)), Some((0, 1)));
        assert_eq!(give_place(&mut table, at(base, 56)), Some(0));
        assert_eq!(give_place(&mut table, at(base, 8)), Some(1));
        let leads = [0, 1, 10, 11, 12, 13];
        assert!(
            leads.iter().all(|&word| span.0[word] == DIRTY),
            "no lead written"
        );
    }

    /// A plan whose order names a class twice, or a number past the classes, or whose lead is no
    /// whole number of links, is never made. Turned red by an order read without its check.
    #[test]
    fn a_plan_of_an_order_that_misses_a_class_is_never_made() {
        let classes = [class(16, 1), class(32, 1), class(16, 0)];
        assert_eq!(ChunkPlan::of(&classes, &[0; 3], &[0, 0, 1]), None);
        assert_eq!(ChunkPlan::of(&classes, &[0; 3], &[0, 1, 3]), None);
        assert_eq!(ChunkPlan::of(&[class(16, 1)], &[6], &[0]), None);
    }

    /// The plan of no chunk is zero bytes throughout, so a plan started from it takes no copy of
    /// one in the image, and the table it lays finds no chunk and takes none. Turned red by a value
    /// of it that is not zero.
    #[test]
    fn the_plan_of_no_chunk_is_zero_and_lays_a_table_of_none() {
        let none = ChunkPlan::<3>::NONE;
        assert_eq!(
            (none.classes, none.order, none.bytes),
            ([Planned::NONE; 3], [0; 3], 0)
        );
        let mut span = Span::zeroed();
        let base = span.base();
        // SAFETY: the array is aligned, zeroed and used by nothing else.
        let mut table = unsafe { laid(base, &none) };
        assert_eq!([0, 1, 2].map(|class| table.take_place(class)), [None; 3]);
        assert_eq!(give_place(&mut table, base), None);
    }

    /// The links of a table over a span of any bytes are one word in each chunk and nothing else,
    /// and it then hands its chunks out in order as one over a zeroed span does. Turned red by a
    /// chunk's link left unwritten, or a write past it.
    #[test]
    fn a_table_over_a_span_of_any_bytes_writes_one_link_in_each_chunk() {
        let mut span = Span::dirty();
        let base = span.base();
        let plan = plan([class(16, 3), class(32, 1)]);
        // SAFETY: the array is aligned, holds the span and is used by nothing else; the links are
        // written before the first take.
        let mut table = unsafe { laid(base, &plan) };
        table.clear_links();
        for (word, value) in span.0.iter().enumerate() {
            let link = [0, 4, 8, 12].contains(&word);
            let kept = if link { 0 } else { DIRTY };
            assert_eq!(*value, kept, "word {word}");
        }
        let taken: Vec<usize> = core::iter::from_fn(|| table.take_place(0))
            .map(|(at, _)| at)
            .collect();
        assert_eq!(taken, [0, 1, 2]);
        assert_eq!(table.take_place(1).map(|(at, _)| at), Some(0));
        assert_eq!(table.take_place(1), None);
    }

    /// A chunk is found in its class past classes of no chunk, which start where the next one
    /// does. Turned red by a search that stops at a class of none.
    #[test]
    fn classes_of_no_chunk_hold_no_place() {
        let mut span = Span::zeroed();
        let base = span.base();
        let plan = plan([
            class(0, 0),
            class(16, 2),
            class(0, 0),
            class(32, 1),
            class(16, 0),
        ]);
        // SAFETY: the array is aligned, zeroed, holds the span and is used by nothing else.
        let mut table = unsafe { laid(base, &plan) };
        assert_eq!([0, 2, 4].map(|class| table.take_place(class)), [None; 3]);
        assert_eq!(table.take_place(3), Some((0, at(base, 32))));
        assert_eq!(give_place(&mut table, at(base, 32)), Some(3));
    }

    /// Tables over a block committed as their chunks are taken (`commit-rows`).
    #[cfg(feature = "commit-rows")]
    mod late {
        use super::*;
        use crate::late_commit::recorded::{door, refuse_after, taken, Block};
        use crate::late_commit::{LateBlock, LateRef, CHUNK, PAGE};

        /// Two classes of 100 pages each: chunks of a page, then of 64 bytes.
        static PLAN: ChunkPlan<2> = match ChunkPlan::of(
            &[class(PAGE, 100), class(64, 100 * PAGE / 64)],
            &[0; 2],
            &[0, 1],
        ) {
            Some(plan) => plan,
            None => ChunkPlan::NONE,
        };

        /// The table of [`PLAN`] laid from the second page of `block`, the first `kept` chunks
        /// of each class guaranteed, and whether it was laid whole.
        fn laid_late(block: &Block, account: &LateBlock, kept: usize) -> (ChunkTable<2>, bool) {
            // SAFETY: the block is zero, 202 pages, and it and the account outlive the table.
            unsafe {
                let mut walk = OpenCommit::new(block.0, 0, LateRef::new(NonNull::from(account)));
                let mut table = laid(block.0.add(PAGE), &PLAN);
                let whole = table.commit(PAGE, kept, &mut walk) && walk.finish(202 * PAGE);
                (table, whole)
            }
        }

        /// The place among the class's of the chunk a take of class `class` hands out.
        fn take(table: &mut ChunkTable<2>, class: usize) -> Option<usize> {
            table.take_place(class).map(|(at, _)| at)
        }

        /// A table hands out its guaranteed chunks without asking for a page, commits a chunk of
        /// pages at the first take past them, and hands every chunk of the class out once, in
        /// order, as a table laid whole does; a chunk given back is taken again and asks nothing.
        /// What waits counts as free. Turned red by a take that commits for each chunk, by a pool
        /// that says it is full at its guaranteed count, or by a commit of another class's pages.
        #[test]
        fn a_take_past_the_guaranteed_chunks_commits_the_next_pages() {
            let block = Block::of(202);
            let account = LateBlock::new(door);
            let (mut table, whole) = laid_late(&block, &account, 2);
            assert!(whole);
            assert_eq!(
                taken(),
                [(0, 3 * PAGE), (101 * PAGE, PAGE), (201 * PAGE, PAGE)],
                "two pages of the first class, 128 bytes of the second"
            );
            assert_eq!(account.waiting(), (98 + 99) * PAGE);
            assert_eq!(
                [0, 1, 2].map(|class| table.waiting_in(class)),
                [98 * PAGE, 99 * PAGE, 0]
            );
            assert_eq!((table.capacity(0), table.free_in(0)), (100, 100));
            assert_eq!(take(&mut table, 0), Some(0));
            let (_, second) = table.take_place(0).expect("guaranteed");
            assert_eq!(taken(), [], "the guaranteed chunks ask nothing");
            assert_eq!(take(&mut table, 0), Some(2));
            assert_eq!(taken(), [(3 * PAGE, CHUNK)]);
            assert_eq!(give_place(&mut table, second), Some(0));
            assert_eq!(take(&mut table, 0), Some(1), "given back, taken again");
            for at in 3..100 {
                assert_eq!(take(&mut table, 0), Some(at));
            }
            assert_eq!(take(&mut table, 0), None, "the class is full");
            assert_eq!(account.waiting(), 99 * PAGE, "the other class waits still");
        }

        /// A give of a chunk that waits for its pages, which no take handed out, is refused with
        /// nothing read or written in it and no page asked: the next take hands out the chunk the
        /// list names. Turned red by a give bounded by the count rather than the chunks open.
        #[test]
        fn a_give_of_a_chunk_that_waits_is_refused() {
            let block = Block::of(202);
            let account = LateBlock::new(door);
            let (mut table, whole) = laid_late(&block, &account, 2);
            assert!(whole);
            taken();
            assert_eq!(take(&mut table, 0), Some(0));
            let waiting = account.waiting();
            // SAFETY: chunk 50 of the first class, inside the block.
            let never = unsafe { table.base().add(50 * PAGE) };
            assert_eq!(give_place(&mut table, never), None, "never handed out");
            assert_eq!((table.free_in(0), account.waiting()), (99, waiting));
            assert_eq!(take(&mut table, 0), Some(1));
            assert_eq!(taken(), [], "no page asked");
        }

        /// A take whose page the memory refuses is refused as a full pool's is, with nothing
        /// changed: the other class answers, and the same take asked again is handed the same
        /// chunk. Turned red by a refusal that counts the chunk held or moves the free list on.
        #[test]
        fn a_take_whose_pages_are_refused_changes_nothing() {
            let block = Block::of(202);
            let account = LateBlock::new(door);
            let (mut table, whole) = laid_late(&block, &account, 1);
            assert!(whole);
            assert_eq!(take(&mut table, 0), Some(0));
            let waiting = account.waiting();
            refuse_after(Some(0));
            assert_eq!(take(&mut table, 0), None);
            assert_eq!((table.free_in(0), account.waiting()), (99, waiting));
            assert_eq!(take(&mut table, 1), Some(0), "another class");
            refuse_after(None);
            assert_eq!(take(&mut table, 0), Some(1));
        }

        /// A walk the memory refuses at any step says so, for the table to be let go of. Turned
        /// red by a refusal read as a class committed whole.
        #[test]
        fn a_table_whose_walk_is_refused_says_so() {
            for step in 0..2 {
                let block = Block::of(202);
                let account = LateBlock::new(door);
                refuse_after(Some(step));
                let (_, whole) = laid_late(&block, &account, 2);
                refuse_after(None);
                assert!(!whole, "step {step}");
            }
        }
    }
}
