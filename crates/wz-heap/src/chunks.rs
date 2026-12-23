// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Fixed chunks laid over one span of memory: the one form every pool of fixed blocks takes,
//! whether the span is the process's pools, a session's arena or bytes a program lent.
//!
//! # A pool and a table
//!
//! A class of chunks of one size, laid one after another, is a pool (`ChunkPool`): where its
//! first chunk lies, the size and the count of its chunks, its first free chunk and how many it
//! holds. Every step on a free list is a pool's, a take and a give. A table of `N` classes
//! ([`ChunkTable`]) is `N` pools laid one after another in the order its plan lays them, which
//! need not be the order of their numbers, and the index of each pool's first chunk among the
//! table's: it finds the pool an index or a place is of and hands the step to it, so every step is
//! written once.
//!
//! What a table knows of its classes is in its value, not in the span: a span of the classes is
//! exactly the sum of their chunks' bytes and of the bytes each class's holder keeps before its
//! chunks, its lead ([`ChunkPlan::of`]), which the table never writes.
//! Where a class starts and the index of its first chunk are the sums of the classes laid before
//! it, kept when the plan is made ([`ChunkPlan`]).
//!
//! The table is generic over its count of classes only so its value can be held where its owner
//! keeps it. Every step it takes is one body over its pools as a slice, the same for every table:
//! a table's count of classes adds nothing to the code that reaches it.
//!
//! # Free chunks
//!
//! The first [`LINK_BYTES`] of a free chunk link it to the next free chunk of its pool, so a take
//! and a give are one step each and the free chunks need no list beside them. A free chunk's link is kept as the distance past the chunk after it,
//! so a link of zero names the next chunk and a span of zeros is already every chunk free in
//! order: a table laid over zeroed memory ([`ChunkTable::lay`]) writes nothing into it, and one
//! laid over memory of any bytes ([`ChunkTable::lay_dirty`]) writes one link in each chunk.
//! A chunk taken is its holder's whole: the link is written again when it is given back.
//!
//! A pool keeps no mark of which chunks are held: a holder gives back only a chunk it holds,
//! once. A give-back a pool or a table can tell is wrong (an index of no chunk, a place that is no
//! chunk's start, a pool that holds none) changes nothing.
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

/// A chunk of a pool, by its place among the pool's chunks, or of a table, by its place among all
/// the table's chunks, the classes' in the order they are laid.
// Kept as the place and one, so that a chunk or none is one word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkId(NonZeroU32);

impl ChunkId {
    /// The first chunk of a pool or a table.
    #[cfg(test)]
    const FIRST: Self = Self(NonZeroU32::MIN);

    /// The chunk's place among its pool's chunks, or among all its table's.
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

/// One class of chunks laid one after another: the unit every table of chunks is made of. Five words: where its first chunk lies, the size and the count of
/// its chunks, its first free chunk and how many are held, so its free count is one subtraction
/// ([`Self::free`]). Neither `Clone` nor `Copy`: a pool is the one holder of its free list. A pool
/// of no chunk ([`Self::NONE`]) is zeroed memory, so a table of none is laid by a fill of zeroes.
#[derive(Debug)]
struct ChunkPool {
    /// The first byte of the first chunk; null for a pool of no chunk, which reaches none.
    first: *mut u8,
    size: u32,
    count: u32,
    /// The first free chunk, by its place in the pool; [`Self::count`] or past it when none is.
    vacant: u32,
    held: u32,
    /// How many chunks, from the first, lie in pages that are committed: the count for a pool none
    /// of whose chunks waits.
    #[cfg(feature = "commit-rows")]
    open: u32,
    /// How far the pool's chunks are committed ([`ChunkTable::commit`]).
    #[cfg(feature = "commit-rows")]
    late: LateRows,
}

// SAFETY: the pool is reached through `&mut` alone and names memory lent to it alone, so it may
// move to another thread with its owner, as the memory does.
unsafe impl Send for ChunkPool {}

impl ChunkPool {
    /// The pool of no chunk, over no memory.
    pub const NONE: Self = Self {
        first: core::ptr::null_mut(),
        size: 0,
        count: 0,
        vacant: 0,
        held: 0,
        #[cfg(feature = "commit-rows")]
        open: 0,
        #[cfg(feature = "commit-rows")]
        late: LateRows::WHOLE,
    };

    /// The pool of `class`, its first chunk at `first`, every chunk free as a zeroed span holds
    /// it.
    const fn laid(first: NonNull<u8>, class: &Planned) -> Self {
        Self {
            first: first.as_ptr(),
            size: class.size,
            count: class.count,
            vacant: 0,
            held: 0,
            #[cfg(feature = "commit-rows")]
            open: class.count,
            #[cfg(feature = "commit-rows")]
            late: LateRows::WHOLE,
        }
    }

    /// How many chunks, from the first, a take finds without asking for a page: the count where
    /// none waits.
    #[cfg(feature = "commit-rows")]
    const fn open(&self) -> u32 {
        self.open
    }

    /// Every chunk lies in memory that is whole from the start.
    #[cfg(not(feature = "commit-rows"))]
    const fn open(&self) -> u32 {
        self.count
    }

    /// The bytes of each chunk.
    pub const fn size(&self) -> usize {
        self.size as usize
    }

    /// How many chunks the pool has.
    pub const fn capacity(&self) -> usize {
        self.count as usize
    }

    /// How many chunks are free now: what an admission reads before it takes anything.
    pub const fn free(&self) -> usize {
        self.count.wrapping_sub(self.held) as usize
    }

    /// The first byte of chunk `at`, below the count.
    fn chunk(&self, at: u32) -> NonNull<u8> {
        // SAFETY: `at` is below the count, so the pool is laid, its first byte not null, and the
        // chunk lies in its span.
        unsafe {
            NonNull::new_unchecked(
                self.first
                    .add((at as usize).wrapping_mul(self.size as usize)),
            )
        }
    }

    /// The free chunk after free chunk `at`, whose first byte is `chunk`, by its place in the pool;
    /// the count or past it at the list's end.
    ///
    /// # Safety
    /// `chunk` is the first byte of free chunk `at` of the pool.
    unsafe fn next_free(chunk: NonNull<u8>, at: u32) -> u32 {
        // SAFETY: the caller's: a free chunk holds the distance to the next free one past the
        // chunk after it, in its first bytes, at whatever alignment its size leaves it.
        let past = unsafe { chunk.cast::<u32>().as_ptr().read_unaligned() };
        next_of(at, past)
    }

    /// Make `next` the free chunk after free chunk `at`, as [`Self::next_free`] reads it.
    fn set_free_after(&self, at: u32, next: u32) {
        // SAFETY: the chunk lies in the span and is free, its holder gave it up, so its first
        // bytes are free to hold the link.
        unsafe {
            self.chunk(at)
                .cast::<u32>()
                .as_ptr()
                .write_unaligned(past_of(at, next))
        };
    }

    /// A free chunk, by its place in the pool, and its first byte, held until it is given back;
    /// `None`, changing nothing, when none is free. The one body every pool and every table takes
    /// a chunk by.
    #[inline(never)]
    fn take_at(&mut self) -> Option<(u32, NonNull<u8>)> {
        let at = self.vacant;
        if at >= self.open() {
            return self.take_waiting(at);
        }
        let chunk = self.chunk(at);
        // SAFETY: `at` is the head of the free list, below the count.
        self.vacant = unsafe { Self::next_free(chunk, at) };
        self.held = self.held.wrapping_add(1);
        Some((at, chunk))
    }

    /// [`Self::take_at`] where the free list is at chunk `at`, past the chunks committed: the chunk
    /// once its page is, and `None` at the list's end or when the memory has no page to give, with
    /// nothing changed.
    #[cfg(feature = "commit-rows")]
    #[cold]
    #[inline(never)]
    fn take_waiting(&mut self, at: u32) -> Option<(u32, NonNull<u8>)> {
        let first = NonNull::new(self.first).filter(|_| at < self.count)?;
        let (size, room) = (self.size(), self.capacity());
        let needed = (at as usize).wrapping_add(1).wrapping_mul(size);
        // SAFETY: the pool's chunks start at `first`, chunk `at` is one of them, and what the pool
        // keeps is the walk's answer for them (`ChunkTable::commit`); a table is reached by one
        // holder at a time.
        if !unsafe { self.late.reach(first, needed) } {
            return None;
        }
        // At most the count, a `u32`.
        self.open = self.late.committed_rows(size, room) as u32;
        // The chunk at the head lies below what is open now, so this takes it.
        self.take_at()
    }

    /// No chunk of a pool waits: past the count the list is at its end.
    #[cfg(not(feature = "commit-rows"))]
    #[inline(always)]
    fn take_waiting(&mut self, _at: u32) -> Option<(u32, NonNull<u8>)> {
        None
    }

    /// Put chunk `at`, which its holder gives up, at the head of the free list; `false`, changing
    /// nothing, for a place of no chunk handed out or a pool that holds none. The one body every
    /// pool and every table gives a chunk back by.
    #[inline(never)]
    fn give_at(&mut self, at: u32) -> bool {
        if at >= self.open() || self.held == 0 {
            return false;
        }
        self.set_free_after(at, self.vacant);
        self.vacant = at;
        self.held = self.held.wrapping_sub(1);
        true
    }

    /// The first byte of chunk `id`, of [`Self::size`] bytes; `None` for an index of no chunk.
    pub fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        (id.at() < self.count).then(|| self.chunk(id.at()))
    }

    /// Write the link of every chunk as a zeroed span holds it.
    fn clear_links(&self) {
        for at in 0..self.count {
            // SAFETY: `at` is below the count, and the span is the pool's alone.
            unsafe { self.chunk(at).cast::<u32>().as_ptr().write(0) };
        }
    }
}

/// A table of chunks of `N` classes over a span of memory: a pool for each class
/// ([`ChunkPool`]), laid one after another, and the index of each pool's first chunk among the
/// table's. The span is the memory's owner's, which lends it for as long as the table and every
/// chunk taken from it live.
#[derive(Debug)]
pub struct ChunkTable<const N: usize> {
    base: NonNull<u8>,
    /// The bytes of the span: every class's chunks and leads.
    bytes: usize,
    pools: [ChunkPool; N],
    /// The index of each pool's first chunk among the table's.
    firsts: [u32; N],
    /// The classes in the order they lie in the span ([`Self::lay`]).
    order: [u8; N],
}

// SAFETY: the table is reached through `&mut` alone and names memory lent to it alone, so it may
// move to another thread with its owner, as the memory does.
unsafe impl<const N: usize> Send for ChunkTable<N> {}

impl<const N: usize> ChunkTable<N> {
    /// A table of no chunk, over no memory: what a table is before its span is laid.
    pub const fn none() -> Self {
        Self {
            base: NonNull::dangling(),
            bytes: 0,
            pools: [ChunkPool::NONE; N],
            firsts: [0; N],
            order: [0; N],
        }
    }

    /// The bytes a span of `classes` with no lead takes, every class's chunks one after another, in
    /// any order; `None` for classes no table is laid by ([`ChunkPlan::of`]).
    pub const fn span(classes: &[ChunkClass; N]) -> Option<usize> {
        match ChunkPlan::of(classes, &[0; N], &in_order()) {
            Some(plan) => Some(plan.bytes),
            None => None,
        }
    }

    /// Lay the table over the zeroed span at `base` by `plan`, every chunk free and none
    /// written: a pool for each of the plan's classes, checked and placed when it was made, where
    /// the plan lays it from `base`. `false`, leaving a table of no chunk, for a `base` not
    /// aligned to a link.
    ///
    /// # Safety
    /// `order` is the one `plan` was made of ([`ChunkPlan::of`]): a table laid by another finds
    /// no chunk by its place, or another class's.
    /// The plan's bytes ([`ChunkPlan::bytes`]) from `base` are zero, valid for reads and writes,
    /// used by nothing but the table and the chunks it hands out, and stay so while the table or a
    /// chunk it handed out lives. The table holds no chunk handed out.
    pub unsafe fn lay(&mut self, base: NonNull<u8>, plan: &ChunkPlan<N>, order: &[u8; N]) -> bool {
        if !(base.as_ptr() as usize).is_multiple_of(LINK_BYTES) {
            *self = Self::none();
            return false;
        }
        self.base = base;
        self.bytes = plan.bytes;
        self.order = *order;
        lay_pools(base, &plan.classes, &mut self.pools, &mut self.firsts);
        true
    }

    /// Commit the chunks of the table just laid by `plan` ([`Self::lay`]) `at` bytes into the
    /// block `walk` commits: the first `kept` of each class now, the rest a chunk of pages at a time
    /// as a take finds no other free. `false`, leaving a table of no chunk, when the memory has no
    /// page to give.
    ///
    /// # Safety
    /// The table was laid by `plan` `at` bytes into the block, at or past the walk's place, and has
    /// handed out no chunk; its bytes are zero once they are committed, and the block and its
    /// account stand as long as the table.
    #[cfg(feature = "commit-rows")]
    pub unsafe fn commit(
        &mut self,
        at: usize,
        plan: &ChunkPlan<N>,
        kept: usize,
        walk: &mut OpenCommit,
    ) -> bool {
        // SAFETY: the caller's: the pools were laid by `plan` from `at`.
        let whole =
            unsafe { commit_pools(&plan.classes, &self.order, &mut self.pools, at, kept, walk) };
        if !whole {
            *self = Self::none();
        }
        whole
    }

    /// The bytes of class `class` reserved and not committed yet; 0 past the classes.
    #[cfg(feature = "commit-rows")]
    pub fn waiting_in(&self, class: usize) -> usize {
        self.pools.get(class).map_or(0, |pool| pool.late.waiting())
    }

    /// [`Self::lay`] over a span whose bytes may be anything: the link of each chunk is written
    /// as a zeroed span holds it, one word in each chunk and nothing else.
    ///
    /// # Safety
    /// As [`Self::lay`], but for the bytes being zero.
    pub unsafe fn lay_dirty(
        &mut self,
        base: NonNull<u8>,
        plan: &ChunkPlan<N>,
        order: &[u8; N],
    ) -> bool {
        // SAFETY: the caller's, but for the zeroes, which are written below before any take.
        let laid = unsafe { self.lay(base, plan, order) };
        if laid {
            clear_links(&self.pools);
        }
        laid
    }

    /// The table of `plan`, made of its classes in the order they are listed, over the zeroed span
    /// at `base`, made aside ([`Self::lay`]); `None` where that refuses.
    ///
    /// # Safety
    /// As [`Self::lay`].
    pub unsafe fn over(base: NonNull<u8>, plan: &ChunkPlan<N>) -> Option<Self> {
        let mut table = Self::none();
        // SAFETY: the caller's.
        unsafe { table.lay(base, plan, &in_order()) }.then_some(table)
    }

    /// The table of `plan`, made of its classes in the order they are listed, over the span at
    /// `base` of any bytes, made aside ([`Self::lay_dirty`]); `None` where that refuses.
    ///
    /// # Safety
    /// As [`Self::lay_dirty`].
    pub unsafe fn over_dirty(base: NonNull<u8>, plan: &ChunkPlan<N>) -> Option<Self> {
        let mut table = Self::none();
        // SAFETY: the caller's.
        unsafe { table.lay_dirty(base, plan, &in_order()) }.then_some(table)
    }

    /// The bytes of the table's span.
    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    /// The first byte of the table's span; dangling for a table of no chunk.
    pub const fn base(&self) -> NonNull<u8> {
        self.base
    }

    /// The bytes of a chunk of class `class`; 0 past the classes.
    pub fn size(&self, class: usize) -> usize {
        self.pools.get(class).map_or(0, ChunkPool::size)
    }

    /// How many chunks class `class` has; 0 past the classes.
    pub fn capacity(&self, class: usize) -> usize {
        self.pools.get(class).map_or(0, ChunkPool::capacity)
    }

    /// How many chunks of class `class` are free now; 0 past the classes.
    pub fn free_in(&self, class: usize) -> usize {
        self.pools.get(class).map_or(0, ChunkPool::free)
    }

    /// The smallest class whose chunks hold `bytes` and that has any chunk, free or held; `None`
    /// when none does. What a holder asks once, when it is made, for the class it takes from.
    pub fn class_for(&self, bytes: usize) -> Option<usize> {
        class_for(&self.pools, bytes, 1)
    }

    /// [`Self::class_for`] for a holder that asks its chunk aligned to `align`, a power of two:
    /// the smallest class whose chunks hold `bytes` and every one of which starts on `align`.
    pub fn class_for_aligned(&self, bytes: usize, align: usize) -> Option<usize> {
        class_for(&self.pools, bytes, align)
    }

    /// A free chunk of class `class`, held until it is given back ([`Self::give`]); `None` when
    /// the class has none free, or past the classes.
    pub fn take_in(&mut self, class: usize) -> Option<ChunkId> {
        take(&mut self.pools, &self.firsts, class).and_then(|(id, _)| ChunkId::linked(id))
    }

    /// [`Self::take_in`] for a holder that names its chunk by its first byte, of
    /// [`Self::size`] bytes, and gives it back by it ([`Self::give_place`]): the chunk's place
    /// among its class's chunks, and the byte.
    pub fn take_place(&mut self, class: usize) -> Option<(usize, NonNull<u8>)> {
        let (at, chunk) = self.pools.get_mut(class)?.take_at()?;
        Some((at as usize, chunk))
    }

    /// Give back `id`, a chunk this table handed out and its holder holds: `false`, changing
    /// nothing, for an index of no chunk of the table or of a class that holds none.
    pub fn give(&mut self, id: ChunkId) -> bool {
        give(&mut self.pools, &self.firsts, id.at())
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
        let (class, at) = find(self.base, self.bytes, &self.pools, &self.order, place)?;
        if !out(self, class, at as usize) {
            return None;
        }
        self.pools.get_mut(class)?.give_at(at).then_some(class)
    }

    /// The first byte of class `class`'s chunks, where its lead ends ([`ChunkPlan::of`]);
    /// `None` past the classes or for a table of no chunk.
    pub fn class_start(&self, class: usize) -> Option<NonNull<u8>> {
        NonNull::new(self.pools.get(class)?.first)
    }

    /// The chunk whose first byte is `place`; `None` for a place that is no chunk's start.
    pub fn id_of(&self, place: NonNull<u8>) -> Option<ChunkId> {
        let (class, at) = find(self.base, self.bytes, &self.pools, &self.order, place)?;
        ChunkId::linked(self.firsts.get(class)?.wrapping_add(at))
    }

    /// The first byte of chunk `id`, of [`Self::chunk_size`] bytes.
    pub fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        let (class, at) = locate(&self.pools, &self.firsts, id.at())?;
        self.pools.get(class)?.place(ChunkId::linked(at)?)
    }

    /// The class chunk `id` is of; `None` for an index of no chunk.
    pub fn class_of(&self, id: ChunkId) -> Option<usize> {
        locate(&self.pools, &self.firsts, id.at()).map(|(class, _)| class)
    }

    /// The bytes of chunk `id`; `None` for an index of no chunk.
    pub fn chunk_size(&self, id: ChunkId) -> Option<usize> {
        let (class, _) = locate(&self.pools, &self.firsts, id.at())?;
        self.pools.get(class).map(ChunkPool::size)
    }
}

/// A plan of a table of `N` classes, checked and laid once: where each class lies, and the bytes
/// of the span. Made where the classes are known, which for a plan
/// of constants is when the program is compiled, so laying a table ([`ChunkTable::lay`]) is a
/// copy of its records and checks nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkPlan<const N: usize> {
    classes: [Planned; N],
    bytes: usize,
}

/// Where a class of a plan lies: its chunks' size and count, the index of its first chunk among
/// the table's and the bytes into the span where it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Planned {
    size: u32,
    count: u32,
    first: u32,
    start: usize,
}

impl Planned {
    /// A class of no chunk.
    const NONE: Self = Self {
        size: 0,
        count: 0,
        first: 0,
        start: 0,
    };
}

impl<const N: usize> ChunkPlan<N> {
    /// The plan of no chunk, which lays a table of none: zero bytes throughout, so an image keeps no
    /// copy of it to start a plan from.
    pub const NONE: Self = Self {
        classes: [Planned::NONE; N],
        bytes: 0,
    };

    /// The plan of `classes`, each class's lead and then its chunks, the classes one after another
    /// in the order `order` names them, each class by its number in `classes`, and the indices
    /// of the chunks in the order they lie. A class's lead, in `leads` by the class's number, is the
    /// bytes just before its first chunk that the table neither writes nor hands out
    /// ([`ChunkTable::class_start`]): its holder's, as what it keeps of each chunk of the class,
    /// beside the chunks a take of the class writes. The plan keeps no order: the one it was made of
    /// is handed again where it is laid ([`ChunkTable::lay`]). `None` for a plan no table is laid
    /// by: an order that does not name every class once, a chunk of no link, a size or a lead that is
    /// not a whole number of links or a size past a `u32`, more chunks than an index names, or more
    /// bytes than the address space holds.
    pub const fn of(
        classes: &[ChunkClass; N],
        leads: &[usize; N],
        order: &[u8; N],
    ) -> Option<Self> {
        let mut plan = Self::NONE;
        let (mut total, mut chunks) = (0usize, 0usize);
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
            let Some((start, after, all)) = add_class(class, leads[number], total, chunks) else {
                return None;
            };
            // `add_class` holds the size, the count and the chunks before the class below a
            // `u32`'s end.
            plan.classes[number] = Planned {
                size: class.size as u32,
                count: class.count as u32,
                first: chunks as u32,
                start,
            };
            (total, chunks) = (after, all);
            at += 1;
        }
        plan.bytes = total;
        Some(plan)
    }

    /// Where the class numbered `class` starts in the span, past its lead; `None` past the
    /// classes.
    pub const fn start_of(&self, class: usize) -> Option<usize> {
        if class < N {
            Some(self.classes[class].start)
        } else {
            None
        }
    }

    /// The bytes of the span the plan lays: every class's chunks and nothing beside them.
    pub const fn bytes(&self) -> usize {
        self.bytes
    }
}

/// The classes numbered in the order they are listed: `0..N`.
const fn in_order<const N: usize>() -> [u8; N] {
    let mut order = [0u8; N];
    let mut at = 0;
    while at < N {
        // A table of more classes than a byte numbers names one twice, and its plan is refused.
        order[at] = at as u8;
        at += 1;
    }
    order
}

/// Where `class`'s chunks start past its lead of `lead` bytes, and the bytes and the chunks of a plan after it,
/// those before it being `total` and `chunks`; `None` for a class no table is laid by
/// ([`ChunkTable::span`]).
const fn add_class(
    class: &ChunkClass,
    lead: usize,
    total: usize,
    chunks: usize,
) -> Option<(usize, usize, usize)> {
    if (class.count != 0
        && (class.size < LINK_BYTES
            || !class.size.is_multiple_of(LINK_BYTES)
            || class.size > u32::MAX as usize))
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
    let Some(total) = start.checked_add(bytes) else {
        return None;
    };
    let Some(all) = chunks.checked_add(class.count) else {
        return None;
    };
    if all >= END as usize {
        return None;
    }
    Some((start, total, all))
}

/// Lay a pool for each of `planned` from `base`, and keep the index of its first chunk.
fn lay_pools(base: NonNull<u8>, planned: &[Planned], pools: &mut [ChunkPool], firsts: &mut [u32]) {
    for ((class, pool), first) in planned.iter().zip(pools).zip(firsts) {
        // SAFETY: the plan lays the class `start` bytes into the span (`ChunkPlan::of`).
        *pool = ChunkPool::laid(unsafe { base.add(class.start) }, class);
        *first = class.first;
    }
}

/// Walk the chunks of each of `pools`, laid by `planned` in `order` from `at` bytes into the
/// block `walk` commits, and leave each what waits past its first `kept`; `false` when the memory
/// has no page to give. One body for every table.
///
/// # Safety
/// As [`ChunkTable::commit`]'s, the pools laid by `planned`.
#[cfg(feature = "commit-rows")]
#[inline(never)]
unsafe fn commit_pools(
    planned: &[Planned],
    order: &[u8],
    pools: &mut [ChunkPool],
    at: usize,
    kept: usize,
    walk: &mut OpenCommit,
) -> bool {
    for &number in order {
        let (Some(class), Some(pool)) =
            (planned.get(number as usize), pools.get_mut(number as usize))
        else {
            return false;
        };
        let (size, room) = (pool.size(), pool.capacity());
        // SAFETY: the caller's: the class lies `start` bytes into the span, after the ones before.
        let late = unsafe { walk.column(at.wrapping_add(class.start), size, room, kept) };
        let Some(late) = late else {
            return false;
        };
        // At most the count, a `u32`.
        pool.open = late.committed_rows(size, room) as u32;
        pool.late = late;
    }
    true
}

/// Write the link of every chunk of `pools` as a zeroed span holds it: one body for every table.
#[inline(never)]
fn clear_links(pools: &[ChunkPool]) {
    for pool in pools {
        pool.clear_links();
    }
}

/// [`ChunkTable::class_for_aligned`] over the pools: one body for every table. A pool's chunks
/// all start on `align` where its first does and its size is a multiple of it.
#[inline(never)]
fn class_for(pools: &[ChunkPool], bytes: usize, align: usize) -> Option<usize> {
    let within = align.wrapping_sub(1);
    let mut found: Option<(usize, usize)> = None;
    for (at, pool) in pools.iter().enumerate() {
        let size = pool.size();
        if pool.count == 0 || size < bytes || (pool.first as usize | size) & within != 0 {
            continue;
        }
        if found.is_none_or(|(_, least)| size < least) {
            found = Some((at, size));
        }
    }
    found.map(|(at, _)| at)
}

/// Chunk `id` of a table found among its pools: its class and its place in that pool; `None` for
/// an index of no chunk.
fn locate(pools: &[ChunkPool], firsts: &[u32], id: u32) -> Option<(usize, u32)> {
    for (class, (pool, first)) in pools.iter().zip(firsts).enumerate() {
        let at = id.wrapping_sub(*first);
        if id >= *first && at < pool.count {
            return Some((class, at));
        }
    }
    None
}

/// The chunk whose first byte is `place`, in a span of `bytes` from `base`: its class and its
/// place in that pool; `None` for a place that is no chunk's start. The pools lie in `order`, each
/// past its lead, and a pool of no chunk starts where the next one's lead does, so the pool a place
/// in the span lies in is the last in that order that starts at or before it, found by halves over
/// where each starts; a place in a lead lies past the pool before it, and is no chunk's start.
fn find(
    base: NonNull<u8>,
    bytes: usize,
    pools: &[ChunkPool],
    order: &[u8],
    place: NonNull<u8>,
) -> Option<(usize, u32)> {
    let address = place.as_ptr() as usize;
    if address.checked_sub(base.as_ptr() as usize)? >= bytes {
        return None;
    }
    let first_of = |number: &u8| {
        pools
            .get(*number as usize)
            .map_or(0, |pool| pool.first as usize)
    };
    let laid = order
        .partition_point(|number| first_of(number) <= address)
        .checked_sub(1)?;
    let class = *order.get(laid)? as usize;
    let pool = pools.get(class)?;
    let within = address.wrapping_sub(pool.first as usize);
    let at = within.checked_div(pool.size())?;
    (at.wrapping_mul(pool.size()) == within && at < pool.capacity()).then_some((class, at as u32))
}

/// A free chunk of class `class`, its index among the table's and its first byte; `None` when
/// the class has none free, or past the classes. One body for every table.
#[inline(never)]
fn take(pools: &mut [ChunkPool], firsts: &[u32], class: usize) -> Option<(u32, NonNull<u8>)> {
    let (pool, first) = pools.iter_mut().zip(firsts).nth(class)?;
    let (at, chunk) = pool.take_at()?;
    Some((first.wrapping_add(at), chunk))
}

/// [`ChunkTable::give`]: one body for every table.
#[inline(never)]
fn give(pools: &mut [ChunkPool], firsts: &[u32], id: u32) -> bool {
    locate(pools, firsts, id)
        .is_some_and(|(class, at)| pools.get_mut(class).is_some_and(|pool| pool.give_at(at)))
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

    /// Give back the chunk whose first byte is `place` as a holder that keeps no mark of its own:
    /// the class it was of; `None` where the table gives nothing back.
    fn give_place<const N: usize>(table: &mut ChunkTable<N>, place: NonNull<u8>) -> Option<usize> {
        table.give_place(place, |_, _, _| true)
    }

    /// The chunk at place `at`.
    fn chunk_at(at: u32) -> ChunkId {
        ChunkId::linked(at).expect("the place of a chunk")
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

    /// The plan of `classes`, which the test lays.
    fn plan<const N: usize>(classes: [ChunkClass; N]) -> ChunkPlan<N> {
        ChunkPlan::of(&classes, &[0; N], &in_order()).expect("a plan of whole links")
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
        let mut table = unsafe { ChunkTable::over(base, &plan) }.expect("an aligned span");
        assert_eq!(
            (table.capacity(0), table.capacity(1), table.capacity(2)),
            (2, 0, 1)
        );
        let (_, large) = table.take_place(2).expect("the large chunk");
        // SAFETY: the large chunk lies past the two small ones.
        assert_eq!(large, unsafe {
            NonNull::new_unchecked(base.as_ptr().add(32))
        });
        assert_eq!(give_place(&mut table, large), Some(2));
        assert_eq!(
            ChunkTable::<3>::span(&[class(16, 2), class(0, 0), class(32, 1)]),
            Some(64)
        );
    }

    /// A span is its classes' chunks and nothing beside them; a plan of a chunk shorter than a
    /// link, of a size that is no whole number of links, or past the address space lays none.
    /// Turned red by a table that keeps anything of its own in the span.
    #[test]
    fn a_span_is_its_chunks_and_nothing_else() {
        assert_eq!(
            ChunkTable::<2>::span(&[class(16, 3), class(32, 2)]),
            Some(3 * 16 + 2 * 32)
        );
        assert_eq!(ChunkTable::<1>::span(&[class(16, 0)]), Some(0));
        assert_eq!(
            ChunkTable::<2>::span(&[class(0, 0), class(16, 1)]),
            Some(16),
            "a class of no chunk has no size to check"
        );
        assert_eq!(ChunkTable::<1>::span(&[class(0, 1)]), None);
        assert_eq!(ChunkTable::<1>::span(&[class(6, 1)]), None);
        assert_eq!(ChunkTable::<1>::span(&[class(usize::MAX - 3, 2)]), None);
        assert_eq!(
            ChunkTable::<1>::span(&[class(LINK_BYTES, END as usize)]),
            None,
            "an index past the last names no chunk"
        );
    }

    /// A table is laid over a span aligned to a link and writes nothing into it; one over a span
    /// that is not is refused. Turned red by a table laid by writing its chunks.
    #[test]
    fn laying_a_table_writes_nothing_and_needs_an_aligned_span() {
        let mut span = Span::dirty();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let table = unsafe { ChunkTable::over(base, &plan([class(16, 3), class(32, 2)])) };
        assert_eq!(table.map(|table| table.bytes()), Some(112));
        assert!(span.0.iter().all(|&word| word == DIRTY));
        // SAFETY: as above; the place is one byte in.
        let off = unsafe { NonNull::new_unchecked(base.as_ptr().add(1)) };
        // SAFETY: refused before it is laid.
        assert!(unsafe { ChunkTable::over(off, &plan([class(16, 1)])) }.is_none());
    }

    /// A class hands out its chunks never handed out lowest first, a chunk given back before any
    /// of them, and refuses once all are held; its free count follows each step, and another
    /// class's chunks are never handed out for it. Turned red by a take that reaches another
    /// class, a free list that loses a chunk given back, or a count that drifts.
    #[test]
    fn a_class_takes_given_back_chunks_first_and_refuses_when_full() {
        let mut span = Span::zeroed();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let mut table = unsafe { ChunkTable::over(base, &plan([class(16, 3), class(32, 2)])) }
            .expect("an aligned span");
        assert_eq!(
            (table.free_in(0), table.free_in(1), table.free_in(2)),
            (3, 2, 0)
        );
        let first = table.take_in(0).expect("a free chunk");
        let second = table.take_in(0).expect("a free chunk");
        assert_eq!((first.index(), second.index()), (0, 1));
        assert_eq!(
            table.place(second),
            table.place(first).map(|at| {
                // SAFETY: the next chunk of the class lies 16 bytes on.
                unsafe { NonNull::new_unchecked(at.as_ptr().add(16)) }
            })
        );
        assert!(table.give(first));
        assert_eq!(table.free_in(0), 2);
        assert_eq!(table.take_in(0), Some(first), "the chunk given back first");
        assert_eq!(table.take_in(0).map(ChunkId::index), Some(2));
        assert_eq!(table.take_in(0), None, "three chunks, all held");
        assert_eq!(table.free_in(0), 0);
        assert_eq!(table.free_in(1), 2, "the other class is untouched");
        let large = table.take_in(1).expect("a chunk of the second class");
        assert_eq!(large.index(), 3);
        assert_eq!(
            (table.class_of(large), table.class_of(first)),
            (Some(1), Some(0))
        );
        assert_eq!(table.class_of(chunk_at(5)), None);
        assert_eq!(table.chunk_size(large), Some(32));
        assert_eq!(table.take_in(2), None, "no third class");
        assert_eq!(chunk_at(3), large, "an index read back names its chunk");
        assert_eq!(table.place(chunk_at(5)), None, "an index of no chunk");
        for id in [first, second, chunk_at(2), large] {
            assert!(table.give(id));
        }
        assert_eq!((table.free_in(0), table.free_in(1)), (3, 2));
    }

    /// A give-back into a class that holds none, or of no chunk, changes nothing, and a chunk is
    /// found by its first byte alone. Turned red by a free list that takes in a chunk while its
    /// class holds none, or a place inside a chunk read as its start.
    #[test]
    fn a_wrong_give_back_changes_nothing_and_only_a_start_names_a_chunk() {
        let mut span = Span::zeroed();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let mut table = unsafe { ChunkTable::over(base, &plan([class(16, 2), class(0x20, 1)])) }
            .expect("an aligned span");
        assert!(!table.give(chunk_at(0)), "a class that holds none");
        assert!(!table.give(chunk_at(3)), "no chunk");
        let chunk = table.take_in(1).expect("the one large chunk");
        let at = table.place(chunk).expect("a chunk's place");
        assert_eq!(table.id_of(at), Some(chunk));
        // SAFETY: inside the chunk.
        let inside = unsafe { NonNull::new_unchecked(at.as_ptr().add(4)) };
        assert_eq!(table.id_of(inside), None);
        // SAFETY: past the span, inside the array.
        let past = unsafe { NonNull::new_unchecked(base.as_ptr().add(64)) };
        assert_eq!(table.id_of(past), None);
        assert!(table.give(chunk));
        assert!(!table.give(chunk), "given back already, nothing held");
    }

    /// The class for a length is the smallest whose chunks hold it, wherever the plan lists it,
    /// past a class of no chunk. Turned red by the first class that holds it, or a class of none.
    #[test]
    fn the_class_for_a_length_is_the_smallest_that_holds_it() {
        let mut span = Span::zeroed();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let table = unsafe {
            ChunkTable::over(
                base,
                &plan([class(64, 1), class(16, 0), class(32, 2), class(24, 1)]),
            )
        }
        .expect("an aligned span");
        assert_eq!(table.class_for(1), Some(3));
        assert_eq!(table.class_for(24), Some(3));
        assert_eq!(table.class_for(25), Some(2));
        assert_eq!(table.class_for(64), Some(0));
        assert_eq!(table.class_for(65), None);
    }

    /// The class for an aligned length is the smallest whose chunks hold it and all start on the
    /// alignment: a class whose first chunk or whose size is off it is passed over for a larger
    /// one, and an alignment of one asks what the length alone does. Turned red by an alignment
    /// read off the first chunk alone, or not read at all.
    #[test]
    fn the_class_for_an_aligned_length_passes_over_chunks_off_the_alignment() {
        #[repr(C, align(64))]
        struct Aligned([u8; 160]);
        let mut span = Aligned([0; 160]);
        let base = NonNull::from(&mut span.0).cast::<u8>();
        // SAFETY: the array is aligned, zero, holds the span and is used by nothing else.
        let table =
            unsafe { ChunkTable::over(base, &plan([class(64, 1), class(24, 1), class(32, 2)])) }
                .expect("an aligned span");
        assert_eq!(table.class_for_aligned(20, 1), table.class_for(20));
        assert_eq!(
            table.class_for_aligned(20, 8),
            Some(1),
            "24 bytes at 64, on 8"
        );
        assert_eq!(
            table.class_for_aligned(20, 16),
            Some(0),
            "the class of 24 is off 16 by its size, the class of 32 by its first chunk at 88"
        );
        assert_eq!(table.class_for_aligned(20, 128), None);
    }

    /// A table of no chunk takes and gives back nothing; one laid in place over a span that is
    /// not aligned to a link is left a table of no chunk, a plan no span holds is never made, and
    /// a table laid again replaces what it held. Turned red by a refused lay that keeps a class.
    #[test]
    fn a_table_laid_in_place_is_laid_whole_or_left_of_none() {
        let mut span = Span::zeroed();
        let base = span.base();
        let mut table = ChunkTable::<2>::none();
        assert_eq!(
            (table.bytes(), table.free_in(0), table.class_for(1)),
            (0, 0, None)
        );
        assert_eq!(table.take_place(0), None);
        assert_eq!(give_place(&mut table, base), None);
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        assert!(unsafe { table.lay(base, &plan([class(16, 3), class(32, 2)]), &in_order()) });
        assert_eq!(
            (table.bytes(), table.free_in(0), table.free_in(1)),
            (112, 3, 2)
        );
        // SAFETY: as above; the place is one byte in.
        let off = unsafe { NonNull::new_unchecked(base.as_ptr().add(1)) };
        // SAFETY: refused before it is laid.
        assert!(!unsafe { table.lay(off, &plan([class(16, 3), class(32, 2)]), &in_order()) });
        assert_eq!(
            (table.bytes(), table.free_in(0), table.free_in(1)),
            (0, 0, 0)
        );
        // SAFETY: as above.
        assert!(unsafe { table.lay(base, &plan([class(16, 1), class(32, 1)]), &in_order()) });
        assert_eq!(
            (table.bytes(), table.capacity(0), table.capacity(1)),
            (48, 1, 1)
        );
        assert_eq!(
            ChunkPlan::of(&[class(6, 1), class(32, 1)], &[0; 2], &[0, 1]),
            None
        );
    }

    /// A table laid again over its span finds its chunks where the new plan lays them, by index
    /// and by place alike. Turned red by a class that keeps where it lay or its first index from
    /// the plan before.
    #[test]
    fn a_table_laid_again_finds_its_chunks_where_the_new_plan_lays_them() {
        let mut span = Span::zeroed();
        let base = span.base();
        // SAFETY: the array is aligned, zeroed, holds the span and is used by nothing else.
        let mut table = unsafe { ChunkTable::over(base, &plan([class(16, 2), class(32, 1)])) }
            .expect("an aligned span");
        assert_eq!(table.take_in(1).map(ChunkId::index), Some(2));
        // SAFETY: as above; the chunk taken is given up with the table laid before.
        assert!(unsafe { table.lay(base, &plan([class(32, 1), class(16, 3)]), &in_order()) });
        let small = table.take_in(1).expect("a free chunk");
        assert_eq!((small.index(), table.class_of(small)), (1, Some(1)));
        let at = table.place(small).expect("a chunk's place");
        // SAFETY: the small chunks lie past the one large one.
        assert_eq!(at, unsafe { NonNull::new_unchecked(base.as_ptr().add(32)) });
        assert_eq!(table.id_of(at), Some(small));
        assert_eq!(table.chunk_size(small), Some(16));
        assert_eq!(table.class_of(chunk_at(3)), Some(1));
        assert_eq!(table.class_of(chunk_at(4)), None, "past the last chunk");
        assert_eq!(give_place(&mut table, at), Some(1));
        assert_eq!((table.free_in(0), table.free_in(1)), (1, 3));
    }

    /// A chunk taken by its place is given back by its place alone, which names its class; a
    /// place inside a chunk, past the span, or of a class that holds none gives nothing back.
    /// Turned red by a give-back that finds the wrong class, or takes back into a class that holds
    /// none.
    #[test]
    fn a_chunk_taken_by_its_place_goes_back_by_it() {
        let mut span = Span::zeroed();
        let base = span.base();
        // SAFETY: the array is aligned, zeroed, holds the span and is used by nothing else.
        let mut table = unsafe { ChunkTable::over(base, &plan([class(16, 2), class(32, 2)])) }
            .expect("an aligned span");
        let (_, small) = table.take_place(0).expect("a free chunk");
        // SAFETY: the first large chunk's start, past the two small ones.
        let first_large = unsafe { NonNull::new_unchecked(base.as_ptr().add(32)) };
        assert_eq!(
            give_place(&mut table, first_large),
            None,
            "a class that holds none"
        );
        let (_, large) = table.take_place(1).expect("a free chunk");
        assert_eq!(large, first_large);
        assert_eq!(
            table.id_of(large).and_then(|id| table.class_of(id)),
            Some(1)
        );
        assert_eq!(table.place(chunk_at(2)), Some(large));
        // SAFETY: inside the large chunk.
        let inside = unsafe { NonNull::new_unchecked(large.as_ptr().add(16)) };
        assert_eq!(
            give_place(&mut table, inside),
            None,
            "a place inside a chunk"
        );
        // SAFETY: past the span, inside the array.
        let past = unsafe { NonNull::new_unchecked(base.as_ptr().add(96)) };
        assert_eq!(give_place(&mut table, past), None, "past the span");
        assert_eq!(table.free_in(1), 1, "nothing given back yet");
        assert_eq!(give_place(&mut table, large), Some(1));
        assert_eq!(give_place(&mut table, small), Some(0));
        assert_eq!(
            give_place(&mut table, small),
            None,
            "given back already, nothing held"
        );
        assert_eq!((table.free_in(0), table.free_in(1)), (2, 2));
        assert_eq!(
            table.take_place(1),
            Some((0, large)),
            "the chunk given back first"
        );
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
        // SAFETY: the array is aligned, zeroed, holds the span and is used by nothing else.
        let mut table = unsafe { ChunkTable::over(base, &plan([class(32, 1), class(16, 3)])) }
            .expect("an aligned span");
        let (first, at) = table.take_place(1).expect("a free chunk");
        let (second, next) = table.take_place(1).expect("a free chunk");
        assert_eq!((first, second), (0, 1));
        let mut asked = None;
        // SAFETY: inside the first chunk.
        let inside = unsafe { at.add(4) };
        let given = table.give_place(inside, |_, class, place| {
            asked = Some((class, place));
            true
        });
        assert_eq!((given, asked), (None, None), "no chunk starts there");
        let given = table.give_place(next, |_, class, place| {
            asked = Some((class, place));
            false
        });
        assert_eq!(
            (given, asked),
            (None, Some((1, 1))),
            "a chunk its holder says is free"
        );
        assert_eq!(table.free_in(1), 1, "nothing given back");
        let given = table.give_place(at, |table, class, place| {
            asked = Some((class, place));
            table.class_start(class) == Some(at)
        });
        assert_eq!((given, asked), (Some(1), Some((1, 0))));
        assert_eq!(
            table.take_place(1),
            Some((0, at)),
            "the chunk given back first"
        );
    }

    /// A plan lays its classes in the order it is handed, each class's lead just before its chunks
    /// and past the chunks of the class laid before it; the table never writes a lead, a place in
    /// one is no chunk's start, and the indices of the chunks follow the order they lie in. Turned
    /// red by a lead laid over the chunks of the class before it, classes laid in the order of their
    /// numbers, or a lead read or written as a chunk.
    #[test]
    fn each_class_lies_past_its_lead_in_the_order_handed() {
        let classes = [class(16, 3), class(32, 1), class(16, 0)];
        let order = [1, 2, 0];
        let plan = ChunkPlan::of(&classes, &[16, 8, 0], &order).expect("a plan of whole links");
        assert_eq!(plan.bytes(), 8 + 32 + 16 + 3 * 16);
        assert_eq!(
            [0, 1, 2, 3].map(|class| plan.start_of(class)),
            [Some(56), Some(8), Some(40), None]
        );
        assert_eq!(
            ChunkTable::<3>::span(&classes),
            Some(plan.bytes() - 16 - 8),
            "the chunks alone, in any order"
        );
        let mut span = Span::dirty();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let mut table = ChunkTable::none();
        // SAFETY: as above; the order is the plan's.
        assert!(unsafe { table.lay_dirty(base, &plan, &order) });
        // SAFETY: places in the span.
        let at = |bytes: usize| unsafe { NonNull::new_unchecked(base.as_ptr().add(bytes)) };
        assert_eq!(
            [0, 1, 2].map(|class| table.class_start(class)),
            [Some(at(56)), Some(at(8)), Some(at(40))]
        );
        assert_eq!(table.take_place(0), Some((0, at(56))));
        assert_eq!(table.take_place(1), Some((0, at(8))));
        assert_eq!(table.take_place(2), None);
        for lead in [0, 4, 40, 52] {
            assert_eq!(
                table.id_of(at(lead)).map(ChunkId::index),
                None,
                "a lead's byte {lead}"
            );
        }
        let mut asked = None;
        let refused = table.give_place(at(72), |_, class, place| {
            asked = Some((class, place));
            false
        });
        assert_eq!((refused, asked), (None, Some((0, 1))));
        assert_eq!(
            table.id_of(at(8)).map(ChunkId::index),
            Some(0),
            "laid first"
        );
        assert_eq!(table.id_of(at(56)).map(ChunkId::index), Some(1));
        assert_eq!(give_place(&mut table, at(56)), Some(0));
        assert_eq!(give_place(&mut table, at(8)), Some(1));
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
        assert_eq!((none.classes, none.bytes), ([Planned::NONE; 3], 0));
        let mut span = Span::zeroed();
        let base = span.base();
        // SAFETY: the array is aligned, zeroed and used by nothing else.
        let mut table = unsafe { ChunkTable::over(base, &none) }.expect("an aligned span");
        assert_eq!([0, 1, 2].map(|class| table.take_place(class)), [None; 3]);
        assert_eq!(table.id_of(base), None);
        assert_eq!(give_place(&mut table, base), None);
    }

    /// A table laid over a span of any bytes writes the link of each chunk and nothing else, and
    /// hands its chunks out in order as one over a zeroed span does. Turned red by a dirty lay
    /// that leaves a chunk's link unwritten, or writes past it.
    #[test]
    fn a_table_over_a_span_of_any_bytes_writes_one_link_in_each_chunk() {
        let mut span = Span::dirty();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let mut table =
            unsafe { ChunkTable::over_dirty(base, &plan([class(16, 3), class(32, 1)])) }
                .expect("an aligned span");
        for (word, value) in span.0.iter().enumerate().take(20) {
            let link = [0, 4, 8, 12].contains(&word);
            assert_eq!(*value == 0, link, "word {word}");
        }
        assert!(
            span.0[20..].iter().all(|&word| word == DIRTY),
            "past the span"
        );
        let taken: Vec<usize> = core::iter::from_fn(|| table.take_in(0))
            .map(ChunkId::index)
            .collect();
        assert_eq!(taken, [0, 1, 2]);
        assert_eq!(table.take_in(1).map(ChunkId::index), Some(3));
        assert_eq!(table.take_in(1), None);
    }

    /// A chunk is found in its class past classes of no chunk, which start where the next one
    /// does, by its index and by its place alike. Turned red by a search that stops at a class of
    /// none.
    #[test]
    fn classes_of_no_chunk_hold_no_index_and_no_place() {
        let mut span = Span::zeroed();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let mut table = unsafe {
            ChunkTable::over(
                base,
                &plan([
                    class(0, 0),
                    class(16, 2),
                    class(0, 0),
                    class(32, 1),
                    class(16, 0),
                ]),
            )
        }
        .expect("an aligned span");
        assert_eq!(table.take_place(0), None);
        assert_eq!(table.take_place(2), None);
        assert_eq!(table.take_place(4), None);
        let large = table.take_in(3).expect("the one large chunk");
        assert_eq!((large.index(), table.class_of(large)), (2, Some(3)));
        let at = table.place(large).expect("a chunk's place");
        // SAFETY: the large chunk lies past the two small ones.
        assert_eq!(at, unsafe { NonNull::new_unchecked(base.as_ptr().add(32)) });
        assert_eq!(table.id_of(at), Some(large));
        assert_eq!(
            table.class_of(chunk_at(3)),
            None,
            "an index past the last chunk"
        );
        assert_eq!(give_place(&mut table, at), Some(3));
    }

    /// Tables over a block committed as their chunks are taken (`commit-rows`).
    #[cfg(feature = "commit-rows")]
    mod late {
        use super::*;
        use crate::late_commit::recorded::{door, refuse_after, taken, Block};
        use crate::late_commit::{LateBlock, LateRef, CHUNK, PAGE};

        /// Two classes of 100 pages each after one page of the block: chunks of a page, then of 64
        /// bytes.
        const CLASSES: [ChunkClass; 2] = [
            ChunkClass {
                size: PAGE,
                count: 100,
            },
            ChunkClass {
                size: 64,
                count: 100 * PAGE / 64,
            },
        ];

        /// The table of [`CLASSES`] laid from the second page of `block`, the first `kept` chunks
        /// of each class guaranteed, and whether it was laid.
        fn laid(block: &Block, account: &LateBlock, kept: usize) -> (ChunkTable<2>, bool) {
            let plan = plan(CLASSES);
            let mut table = ChunkTable::none();
            // SAFETY: the block is zero, 202 pages, and it and the account outlive the table.
            let whole = unsafe {
                let mut walk = OpenCommit::new(block.0, 0, LateRef::new(NonNull::from(account)));
                table.lay(block.0.add(PAGE), &plan, &in_order())
                    && table.commit(PAGE, &plan, kept, &mut walk)
                    && walk.finish(202 * PAGE)
            };
            (table, whole)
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
            let (mut table, whole) = laid(&block, &account, 2);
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
            let first = table.take_in(0).expect("guaranteed");
            let second = table.take_in(0).expect("guaranteed");
            assert_eq!((first, second), (chunk_at(0), chunk_at(1)));
            assert_eq!(taken(), [], "the guaranteed chunks ask nothing");
            assert_eq!(table.take_in(0), Some(chunk_at(2)));
            assert_eq!(taken(), [(3 * PAGE, CHUNK)]);
            assert!(table.give(second));
            assert_eq!(table.take_in(0), Some(second), "given back, taken again");
            for at in 3..100 {
                assert_eq!(table.take_in(0), Some(chunk_at(at)));
            }
            assert_eq!(table.take_in(0), None, "the class is full");
            assert_eq!(account.waiting(), 99 * PAGE, "the other class waits still");
        }

        /// A give of a chunk that waits for its pages, which no take handed out, is refused with
        /// nothing read or written in it and no page asked: the next take hands out the chunk the
        /// list names. Turned red by a give bounded by the count rather than the chunks open.
        #[test]
        fn a_give_of_a_chunk_that_waits_is_refused() {
            let block = Block::of(202);
            let account = LateBlock::new(door);
            let (mut table, whole) = laid(&block, &account, 2);
            assert!(whole);
            taken();
            assert_eq!(table.take_in(0), Some(chunk_at(0)));
            let waiting = account.waiting();
            assert!(!table.give(chunk_at(50)), "never handed out");
            assert_eq!((table.free_in(0), account.waiting()), (99, waiting));
            assert_eq!(table.take_in(0), Some(chunk_at(1)));
            assert_eq!(taken(), [], "no page asked");
        }

        /// A take whose page the memory refuses is refused as a full pool's is, with nothing
        /// changed: the other class answers, and the same take asked again is handed the same
        /// chunk. Turned red by a refusal that counts the chunk held or moves the free list on.
        #[test]
        fn a_take_whose_pages_are_refused_changes_nothing() {
            let block = Block::of(202);
            let account = LateBlock::new(door);
            let (mut table, whole) = laid(&block, &account, 1);
            assert!(whole);
            assert_eq!(table.take_in(0), Some(chunk_at(0)));
            let waiting = account.waiting();
            refuse_after(Some(0));
            assert_eq!(table.take_in(0), None);
            assert_eq!((table.free_in(0), account.waiting()), (99, waiting));
            assert_eq!(table.take_in(1), Some(chunk_at(100)), "another class");
            refuse_after(None);
            assert_eq!(table.take_in(0), Some(chunk_at(1)));
        }

        /// A table whose block is refused at any step of its walk holds no chunk. Turned red by a
        /// refusal that leaves the classes walked before it laid.
        #[test]
        fn a_table_whose_walk_is_refused_holds_no_chunk() {
            for step in 0..2 {
                let block = Block::of(202);
                let account = LateBlock::new(door);
                refuse_after(Some(step));
                let (mut table, whole) = laid(&block, &account, 2);
                assert!(!whole, "step {step}");
                assert_eq!(table.capacity(0), 0, "step {step}");
                assert_eq!(table.take_in(1), None, "step {step}");
            }
        }
    }
}
