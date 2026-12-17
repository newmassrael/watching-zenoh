// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Fixed chunks laid over one span of memory: the one form every pool of fixed blocks takes,
//! whether the span is the process's pools, a session's arena or bytes a program lent.
//!
//! # A pool and a table
//!
//! A class of chunks of one size, laid one after another, is a pool ([`ChunkPool`]): where its
//! first chunk lies, the size and the count of its chunks, its first free chunk and how many it
//! holds. Every step on a free list is a pool's: a take and a give, a chain taken and given whole,
//! a share reserved and released. A table of `N` classes ([`ChunkTable`]) is `N` pools laid one
//! after another in the order its plan lists them, and the index of each pool's first chunk among
//! the table's: it finds the pool an index or a place is of and hands the step to it, so every
//! step is written once. A holder of one class (a cache, a subscriber's hold-back) holds a pool
//! and names no class at all.
//!
//! What a table knows of its classes is in its value, not in the span: a span of the classes'
//! chunks is exactly the sum of their bytes ([`ChunkTable::span`]). Where a class starts and the
//! index of its first chunk are the sums of the classes before it, kept when the plan is made
//! ([`ChunkPlan`]).
//!
//! The table is generic over its count of classes only so its value can be held where its owner
//! keeps it. Every step it takes is one body over its pools as a slice, the same for every table:
//! a table's count of classes adds nothing to the code that reaches it.
//!
//! # Free chunks and chains
//!
//! The first [`LINK_BYTES`] of a chunk link it to another. While the chunk is free they link it
//! to the next free chunk of its pool, so a take and a give are one step each and the free chunks
//! need no list beside them. A free chunk's link is kept as the distance past the chunk after it,
//! so a link of zero names the next chunk and a span of zeros is already every chunk free in
//! order: a table laid over zeroed memory ([`ChunkTable::lay`]) writes nothing into it, and one
//! laid over memory of any bytes ([`ChunkTable::lay_dirty`]) writes one link in each chunk.
//! While the chunk is held in a chain ([`ChunkPool::take_chain`]) the same bytes hold the place,
//! in its pool, of the next chunk of its chain, and what the chain holds lies after them. A chunk
//! taken alone ([`ChunkPool::take`]) is its holder's whole: the link is written again when it is
//! given back.
//!
//! A pool keeps no mark of which chunks are held. A chunk given back keeps a mark after its link
//! (`GIVEN`), so a second give of it is found by one read and refused, the free list judging a
//! chunk that reads as marked or has no room for the mark. A give-back a pool or a table can tell
//! is wrong (an index of no chunk, a place that is no chunk's start, a pool that holds none, a
//! chunk free already) changes nothing.
//!
//! # Chunks that wait for their pages
//!
//! A table over a block its memory reserved and has not committed whole (`commit-rows`,
//! [`ChunkTable::commit`]) hands out the chunks committed so far, and commits the next of them
//! where a take finds no other free: the one step the pages are asked at, so a take that finds a
//! chunk free costs nothing more. The chunks that wait are free and count as such; a take whose
//! pages are refused is refused as one of a full pool is.
//!
//! A pool or a table is reached by one holder at a time (`&mut`): one several threads take from
//! is held behind its owner's lock.

use core::marker::PhantomData;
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

/// The link that ends a chain; also the bound of the chunks' indices, none of which is it.
const END: u32 = u32::MAX;

/// What a chunk given back holds after its link, where it has room: no small count, length or
/// pointer of a common memory map, so a held chunk seldom reads as one, and one that does costs a
/// walk of the free list, never a refusal.
const GIVEN: u32 = 0xF4EE_C4A1;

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
// Kept as the place and one, so that a chunk or none is one word, whose zero is none: a holder's
// empty list is zeroed memory, and reading a chunk off a link is a sum with no branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkId(NonZeroU32);

impl ChunkId {
    /// The first chunk of a pool or a table.
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    /// The chunk's place among its pool's chunks, or among all its table's.
    pub const fn index(self) -> usize {
        self.at() as usize
    }

    /// [`Self::index`] as the word the chunks keep it in.
    const fn at(self) -> u32 {
        self.0.get().wrapping_sub(1)
    }

    /// The chunk the link of a chain names by its place, none for [`END`].
    const fn linked(link: u32) -> Option<Self> {
        Self::of_word(link.wrapping_add(1))
    }

    /// The word a holder keeps `id` in, in memory of its own (a list it lays in its chunks): zero
    /// for none.
    pub const fn word_of(id: Option<Self>) -> u32 {
        match id {
            Some(id) => id.0.get(),
            None => 0,
        }
    }

    /// The chunk [`Self::word_of`] made `word` of. Every call that takes an id answers nothing for a
    /// word made of none of its chunks.
    pub const fn of_word(word: u32) -> Option<Self> {
        match NonZeroU32::new(word) {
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

/// One class of chunks laid one after another: the unit every table of chunks is made of, and what
/// a holder of one class holds. Five words: where its first chunk lies, the size and the count of
/// its chunks, its first free chunk and how many are held, so its free count is one subtraction
/// ([`Self::free`]). Neither `Clone` nor `Copy`: a pool is the one holder of its free list. A pool
/// of no chunk ([`Self::NONE`]) is zeroed memory, so a table of none is laid by a fill of zeroes.
#[derive(Debug)]
pub struct ChunkPool {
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

    /// The pool of no chunk, over no memory: what a pool is before its span is laid.
    pub const fn none() -> Self {
        Self::NONE
    }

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

    /// How many chunks are free and lie in pages that are committed: what a step that takes several
    /// at once counts before the first, so none of them waits for a page midway.
    const fn ready(&self) -> usize {
        self.open().wrapping_sub(self.held) as usize
    }

    /// The pool of the one class of `plan` over the zeroed span at `base`; `None` for a `base`
    /// not aligned to a link.
    ///
    /// # Safety
    /// As [`ChunkTable::lay`].
    pub unsafe fn over(base: NonNull<u8>, plan: &ChunkPlan<1>) -> Option<Self> {
        let [class] = &plan.classes;
        (base.as_ptr() as usize)
            .is_multiple_of(LINK_BYTES)
            .then(|| Self::laid(base, class))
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

    /// The free chunk after free chunk `at`, by its place in the pool; the count or past it at the
    /// list's end.
    fn free_after(&self, at: u32) -> u32 {
        // SAFETY: the chunk is free chunk `at` of the pool.
        unsafe { Self::next_free(self.chunk(at), at) }
    }

    /// Move `at` to the free chunk after it and take one from `left`, the steps still to make;
    /// `false`, changing neither, when none is left.
    // The count is kept here and not in the walk, so the walk's length is no fact its compiler
    // has: one it knew was laid out eight times over, a call a step as it was.
    #[inline(never)]
    fn step_along(&self, at: &mut u32, left: &mut usize) -> bool {
        match left.checked_sub(1) {
            Some(fewer) => {
                *left = fewer;
                *at = self.free_after(*at);
                true
            }
            None => false,
        }
    }

    /// The free chunk after free chunk `at`, whose first byte is `chunk`, as
    /// [`Self::free_after`] reads it: what a take reads off the chunk it has placed already.
    ///
    /// # Safety
    /// `chunk` is the first byte of free chunk `at` of the pool.
    unsafe fn next_free(chunk: NonNull<u8>, at: u32) -> u32 {
        // SAFETY: the caller's: a free chunk holds the distance to the next free one past the
        // chunk after it, in its first bytes, at whatever alignment its size leaves it.
        let past = unsafe { chunk.cast::<u32>().as_ptr().read_unaligned() };
        next_of(at, past)
    }

    /// Make `next` the free chunk after free chunk `at`, as [`Self::free_after`] reads it.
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

    /// Put chunk `at`, which its holder gives up, at the head of the free list, marked given back;
    /// `false`, changing nothing, for a place of no chunk handed out, a pool that holds none or a
    /// chunk free already. The one body every pool and every table gives a chunk back by.
    #[inline(never)]
    fn give_at(&mut self, at: u32) -> bool {
        if at >= self.open() || self.held == 0 {
            return false;
        }
        let mark = (self.size as usize >= 2 * LINK_BYTES).then(|| {
            // SAFETY: `at` is below the chunks open, so its chunk lies in the span, committed, and
            // has room for a word after its link.
            unsafe { self.chunk(at).as_ptr().add(LINK_BYTES).cast::<u32>() }
        });
        // SAFETY: the mark's word lies in chunk `at`, at whatever alignment its size leaves it.
        let marked = mark.is_none_or(|mark| unsafe { mark.read_unaligned() } == GIVEN);
        if marked && self.on_free_list(at) {
            return false;
        }
        self.set_free_after(at, self.vacant);
        if let Some(mark) = mark {
            // SAFETY: as the read; the chunk is free now, its holder gave it up.
            unsafe { mark.write_unaligned(GIVEN) };
        }
        self.vacant = at;
        self.held = self.held.wrapping_sub(1);
        true
    }

    /// Whether chunk `at`, below the chunks open, is on the free list: a give of a chunk given back
    /// already. Walks the free chunks committed alone: past them the list is the chunks never
    /// handed out, in order, none of them below the open count.
    #[cold]
    #[inline(never)]
    fn on_free_list(&self, at: u32) -> bool {
        let (mut free, mut left) = (self.vacant, self.ready());
        while free != at {
            if free >= self.open() || !self.step_along(&mut free, &mut left) {
                return false;
            }
        }
        true
    }

    /// A free chunk, held until it is given back ([`Self::give`]); `None` when none is free.
    pub fn take(&mut self) -> Option<ChunkId> {
        ChunkId::linked(self.take_at()?.0)
    }

    /// Give back `id`, a chunk this pool handed out and its holder holds: `false`, changing
    /// nothing, for an index of no chunk of the pool or a pool that holds none.
    pub fn give(&mut self, id: ChunkId) -> bool {
        self.give_at(id.at())
    }

    /// The first byte of chunk `id`, of [`Self::size`] bytes; `None` for an index of no chunk.
    pub fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        (id.at() < self.count).then(|| self.chunk(id.at()))
    }

    /// The bytes of chunk `id`, to read: nothing for an index of no chunk. What a holder that is
    /// handed the pool reads its chunks through; a span of it ([`ChunkSpan::bytes`]) reads the
    /// same bytes with no borrow of the pool.
    // Out of line, handed the pool where it lies: a call reaching a chunk through a span made
    // there would first lay the span's words out for it.
    #[inline(never)]
    pub fn bytes(&self, id: ChunkId) -> &[u8] {
        match self.place(id) {
            // SAFETY: the chunk lies in the pool, which is borrowed for as long as the answer is,
            // and its holder reads it while nothing writes it.
            Some(at) => unsafe { core::slice::from_raw_parts(at.as_ptr(), self.size()) },
            None => &[],
        }
    }

    /// The bytes of chunk `id`, to write: nothing for an index of no chunk.
    // Out of line: as `Self::bytes`.
    #[inline(never)]
    pub fn bytes_mut(&mut self, id: ChunkId) -> &mut [u8] {
        match self.place(id) {
            // SAFETY: as `Self::bytes`'s; the pool is borrowed mutably, so no other reference to
            // the bytes is formed through it while the answer lives.
            Some(at) => unsafe { core::slice::from_raw_parts_mut(at.as_ptr(), self.size()) },
            None => &mut [],
        }
    }

    /// A chain of chunks that holds `bytes` after the link of each, the least number of them and
    /// one at least, taken whole or not at all: `None`, taking nothing, when fewer are free. Its
    /// first chunk names it; its chunks are read in order through a span of the pool
    /// ([`ChunkSpan::after`]) and given back together by [`Self::give_chain`].
    #[inline(never)]
    pub fn take_chain(&mut self, bytes: usize) -> Option<ChunkId> {
        let each = (self.size as usize)
            .checked_sub(LINK_BYTES)
            .filter(|each| *each > 0)?;
        let needed = bytes.div_ceil(each).max(1);
        if needed > self.ready() {
            return None;
        }
        let (head, mut tail) = self.take_at()?;
        for _ in 1..needed {
            // Counted free above, so every take finds one.
            let (next, at) = self.take_at()?;
            // SAFETY: the chunk is held in the chain being written, whose link is its first bytes.
            unsafe { tail.cast::<u32>().as_ptr().write(next) };
            tail = at;
        }
        // SAFETY: as above, for the chain's last chunk.
        unsafe { tail.cast::<u32>().as_ptr().write(END) };
        ChunkId::linked(head)
    }

    /// Give back every chunk of the chain `head` names; how many were given back.
    ///
    /// # Safety
    /// `head` is a chain [`Self::take_chain`] handed out, which its holder gives up here whole.
    #[inline(never)]
    pub unsafe fn give_chain(&mut self, head: ChunkId) -> usize {
        let mut given: usize = 0;
        let mut at = head.at();
        while at < self.count {
            // The link is read before the give writes the free list's over it.
            // SAFETY: the caller's: every chunk of the chain holds its link.
            let link = unsafe { self.chunk(at).cast::<u32>().as_ptr().read() };
            if !self.give_at(at) {
                break;
            }
            given = given.wrapping_add(1);
            at = link;
        }
        given
    }

    /// A pool of its own over `n` of this pool's free chunks, taken whole or not at all: they
    /// leave this pool's free list for the new one's, which names and places them by the same
    /// indices and stays counted held here until [`Self::release`]. Its holder takes and gives
    /// among them with no lock of this pool's, which hands none of them out meanwhile. `None`,
    /// taking nothing, for no chunk or more than are free.
    ///
    /// The first `n` chunks of the free list become the share's list as they are linked: the
    /// `n`th is made its end and this list goes on from the chunk after it.
    #[must_use = "a reserved pool is released, or its chunks stay held"]
    pub fn reserve(&mut self, n: usize) -> Option<Self> {
        if n == 0 || n > self.ready() {
            return None;
        }
        let head = self.vacant;
        let (mut last, mut left) = (head, n.wrapping_sub(1));
        while self.step_along(&mut last, &mut left) {}
        self.vacant = self.free_after(last);
        self.set_free_after(last, self.count);
        // `n` is at most the count, a `u32`.
        let n = n as u32;
        self.held = self.held.wrapping_add(n);
        Some(Self {
            first: self.first,
            size: self.size,
            count: self.count,
            vacant: head,
            held: self.count.wrapping_sub(n),
            #[cfg(feature = "commit-rows")]
            open: self.count,
            #[cfg(feature = "commit-rows")]
            late: LateRows::WHOLE,
        })
    }

    /// Give back to this pool every chunk `share` holds free, `share` being a pool
    /// [`Self::reserve`] made of it; how many. A pool over other chunks gives back nothing. A
    /// chunk the share still holds in a chain stays held by this pool: its holder gives its
    /// chains back to the share first.
    pub fn release(&mut self, mut share: Self) -> usize {
        if share.first != self.first || share.size != self.size || share.count != self.count {
            return 0;
        }
        let mut given: usize = 0;
        while let Some((at, _)) = share.take_at() {
            if self.give_at(at) {
                given = given.wrapping_add(1);
            }
        }
        given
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
    /// The bytes of the span: every class's chunks.
    bytes: usize,
    pools: [ChunkPool; N],
    /// The index of each pool's first chunk among the table's.
    firsts: [u32; N],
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
        }
    }

    /// The bytes a span of `classes` takes, every class's chunks one after another; `None` for
    /// a plan no table is laid by ([`ChunkPlan::of`]).
    pub const fn span(classes: &[ChunkClass; N]) -> Option<usize> {
        match ChunkPlan::of(classes) {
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
    /// The plan's bytes ([`ChunkPlan::bytes`]) from `base` are zero, valid for reads and writes,
    /// used by nothing but the table and the chunks it hands out, and stay so while the table or a
    /// chunk it handed out lives. The table holds no chunk handed out.
    pub unsafe fn lay(&mut self, base: NonNull<u8>, plan: &ChunkPlan<N>) -> bool {
        if !(base.as_ptr() as usize).is_multiple_of(LINK_BYTES) {
            *self = Self::none();
            return false;
        }
        self.base = base;
        self.bytes = plan.bytes;
        lay_pools(base, &plan.classes, &mut self.pools, &mut self.firsts);
        true
    }

    /// Commit the chunks of the table just laid by `plan` ([`Self::lay`]) `at` bytes into the
    /// block `walk` commits: the first `kept` of each class now, the rest a chunk of pages at a time
    /// as a take finds no other free. `false`, leaving a table of no chunk, when the memory has no
    /// page to give.
    ///
    /// A table committed so is for chunks taken alone: a chain or a share is taken of the chunks
    /// committed so far, and commits none.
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
        let whole = unsafe { commit_pools(&plan.classes, &mut self.pools, at, kept, walk) };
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
    pub unsafe fn lay_dirty(&mut self, base: NonNull<u8>, plan: &ChunkPlan<N>) -> bool {
        // SAFETY: the caller's, but for the zeroes, which are written below before any take.
        let laid = unsafe { self.lay(base, plan) };
        if laid {
            clear_links(&self.pools);
        }
        laid
    }

    /// The table of `plan` over the zeroed span at `base`, made aside ([`Self::lay`]); `None`
    /// where that refuses.
    ///
    /// # Safety
    /// As [`Self::lay`].
    pub unsafe fn over(base: NonNull<u8>, plan: &ChunkPlan<N>) -> Option<Self> {
        let mut table = Self::none();
        // SAFETY: the caller's.
        unsafe { table.lay(base, plan) }.then_some(table)
    }

    /// The table of `plan` over the span at `base` of any bytes, made aside
    /// ([`Self::lay_dirty`]); `None` where that refuses.
    ///
    /// # Safety
    /// As [`Self::lay_dirty`].
    pub unsafe fn over_dirty(base: NonNull<u8>, plan: &ChunkPlan<N>) -> Option<Self> {
        let mut table = Self::none();
        // SAFETY: the caller's.
        unsafe { table.lay_dirty(base, plan) }.then_some(table)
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
    /// [`Self::size`] bytes, and gives it back by it ([`Self::give_place`]).
    pub fn take_place(&mut self, class: usize) -> Option<NonNull<u8>> {
        take(&mut self.pools, &self.firsts, class).map(|(_, at)| at)
    }

    /// Give back `id`, a chunk this table handed out and its holder holds: `false`, changing
    /// nothing, for an index of no chunk of the table or of a class that holds none.
    pub fn give(&mut self, id: ChunkId) -> bool {
        give(&mut self.pools, &self.firsts, id.at())
    }

    /// Give back the chunk whose first byte is `place`, which this table handed out and its
    /// holder holds; the class it is of, or `None`, changing nothing, for a place that is no
    /// chunk's start or of a class that holds none.
    pub fn give_place(&mut self, place: NonNull<u8>) -> Option<usize> {
        give_place(self.base, self.bytes, &mut self.pools, place)
    }

    /// The chunk whose first byte is `place`; `None` for a place that is no chunk's start.
    pub fn id_of(&self, place: NonNull<u8>) -> Option<ChunkId> {
        let (class, at) = find(self.base, self.bytes, &self.pools, place)?;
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

/// Where the chunks of a pool lie, read once from it ([`Self::of`]): what a chain is read and
/// written through by its holder with no borrow of the pool, whose free list another holder may
/// change meanwhile. The chunks lie one after another, so where a chunk lies is its
/// index times their size. A chunk is reached only by the holder of the chain it is of.
#[derive(Clone, Copy)]
pub struct ChunkSpan<'t> {
    /// The first byte of the first chunk, as its pool holds it: null for a span of no chunk,
    /// which reaches none.
    first: *mut u8,
    // Words, as the pool keeps them: a span is two words, which every run along a chain carries.
    size: u32,
    count: u32,
    _span: PhantomData<&'t [u8]>,
}

// SAFETY: a span reads a chunk only for the holder of its chain, which keeps it unwritten while it
// is read, and writes one only through `ChunkSpan::bytes_mut`, whose caller keeps every other
// reference to it away: it is reached from any thread as a shared slice is.
unsafe impl Send for ChunkSpan<'_> {}
// SAFETY: as `Send`'s.
unsafe impl Sync for ChunkSpan<'_> {}

impl<'t> ChunkSpan<'t> {
    /// The span of no chunk.
    pub const NONE: Self = Self {
        first: core::ptr::null_mut(),
        size: 0,
        count: 0,
        _span: PhantomData,
    };

    /// The chunks of `pool`, standing while it is borrowed.
    pub fn of(pool: &'t ChunkPool) -> Self {
        Self {
            first: pool.first,
            size: pool.size,
            count: pool.count,
            _span: PhantomData,
        }
    }

    /// The chunks of `size` bytes `span` holds whole, one after another from its start, each
    /// linked by the word at its start as a chain's chunk is.
    pub fn over_bytes(span: &'t mut [u8], size: usize) -> Self {
        // A size past a word lays no chunk, and a count past one fewer chunks than the bytes hold,
        // never more.
        let (size, count) = match u32::try_from(size) {
            Ok(size) => (
                size,
                span.len()
                    .checked_div(size as usize)
                    .map_or(0, |count| u32::try_from(count).unwrap_or(u32::MAX)),
            ),
            Err(_) => (0, 0),
        };
        Self {
            first: span.as_mut_ptr(),
            size,
            count,
            _span: PhantomData,
        }
    }

    /// The span for as long as its reader says.
    ///
    /// # Safety
    /// The chunks stand, and their table is not laid again, for as long as the answer or anything
    /// made of it is read.
    pub unsafe fn standing(self) -> ChunkSpan<'static> {
        ChunkSpan {
            first: self.first,
            size: self.size,
            count: self.count,
            _span: PhantomData,
        }
    }

    /// Whether `address` lies in the chunks.
    pub fn holds(&self, address: usize) -> bool {
        let start = self.first as usize;
        let bytes = (self.count as usize).saturating_mul(self.size as usize);
        (start..start.saturating_add(bytes)).contains(&address)
    }

    /// The first byte of chunk `id`; `None` for an index of no chunk.
    fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        // SAFETY: the index is below the count, so the span is of a chunk at least, its first byte
        // not null, and the chunk lies in it.
        (id.at() < self.count).then(|| unsafe {
            NonNull::new_unchecked(self.first.add(id.index().wrapping_mul(self.size as usize)))
        })
    }

    /// The bytes of chunk `id`, to read: nothing for an index of no chunk.
    // Out of line: every walk of a chain reads its chunks through this one body.
    #[inline(never)]
    pub fn bytes(&self, id: ChunkId) -> &'t [u8] {
        match self.place(id) {
            // SAFETY: the chunk lies in the span, and its holder reads it while nothing writes it.
            Some(at) => unsafe { core::slice::from_raw_parts(at.as_ptr(), self.size as usize) },
            None => &[],
        }
    }

    /// The bytes of chunk `id`, to write: nothing for an index of no chunk.
    ///
    /// # Safety
    /// The chunk is of a chain the caller holds, and no other reference to its bytes lives while
    /// the answer does.
    // Out of line: every write of a chain reaches its chunks through this one body.
    #[inline(never)]
    pub unsafe fn bytes_mut(&self, id: ChunkId) -> &'t mut [u8] {
        match self.place(id) {
            // SAFETY: as `Self::bytes`'s, and the caller's: the bytes are reached through this
            // slice alone.
            Some(at) => unsafe { core::slice::from_raw_parts_mut(at.as_ptr(), self.size as usize) },
            None => &mut [],
        }
    }

    /// The bytes chunk `id` of a chain holds after its link, to read.
    pub fn chained(&self, id: ChunkId) -> &'t [u8] {
        self.bytes(id).get(LINK_BYTES..).unwrap_or_default()
    }

    /// The chunk after `id` in its chain: the link at its start, `None` at the chain's end.
    // Out of line: one body for every step along a chain.
    #[inline(never)]
    pub fn after(&self, id: ChunkId) -> Option<ChunkId> {
        let link = self
            .bytes(id)
            .first_chunk::<4>()
            .map_or(END, |word| u32::from_ne_bytes(*word));
        ChunkId::linked(link).filter(|_| link < self.count)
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
    /// The plan of no chunk, which lays a table of none.
    pub const NONE: Self = Self {
        classes: [Planned::NONE; N],
        bytes: 0,
    };

    /// The plan of `classes`, every class's chunks one after another in the order listed; `None`
    /// for a plan no table is laid by: a chunk of no link, of a size that is not a whole number of
    /// links or past a `u32`, more chunks than an index names, or more bytes than the address
    /// space holds.
    pub const fn of(classes: &[ChunkClass; N]) -> Option<Self> {
        let mut plan = Self::NONE;
        let (mut total, mut chunks) = (0usize, 0usize);
        let mut rows: (&mut [Planned], &[ChunkClass]) = (&mut plan.classes, classes);
        while let ([laid, laid_rest @ ..], [class, class_rest @ ..]) = rows {
            let Some((after, all)) = add_class(class, total, chunks) else {
                return None;
            };
            // `add_class` holds the size, the count and the chunks before the class below a
            // `u32`'s end.
            *laid = Planned {
                size: class.size as u32,
                count: class.count as u32,
                first: chunks as u32,
                start: total,
            };
            (total, chunks) = (after, all);
            rows = (laid_rest, class_rest);
        }
        plan.bytes = total;
        Some(plan)
    }

    /// The bytes of the span the plan lays: every class's chunks and nothing beside them.
    pub const fn bytes(&self) -> usize {
        self.bytes
    }
}

/// The bytes and the chunks of a plan after `class`, those before it being `total` and `chunks`;
/// `None` for a class no table is laid by ([`ChunkTable::span`]).
const fn add_class(class: &ChunkClass, total: usize, chunks: usize) -> Option<(usize, usize)> {
    if class.count != 0
        && (class.size < LINK_BYTES
            || !class.size.is_multiple_of(LINK_BYTES)
            || class.size > u32::MAX as usize)
    {
        return None;
    }
    let Some(bytes) = class.size.checked_mul(class.count) else {
        return None;
    };
    let Some(total) = total.checked_add(bytes) else {
        return None;
    };
    let Some(all) = chunks.checked_add(class.count) else {
        return None;
    };
    if all >= END as usize {
        return None;
    }
    Some((total, all))
}

/// Lay a pool for each of `planned` from `base`, and keep the index of its first chunk.
fn lay_pools(base: NonNull<u8>, planned: &[Planned], pools: &mut [ChunkPool], firsts: &mut [u32]) {
    for ((class, pool), first) in planned.iter().zip(pools).zip(firsts) {
        // SAFETY: the plan lays the class `start` bytes into the span (`ChunkPlan::of`).
        *pool = ChunkPool::laid(unsafe { base.add(class.start) }, class);
        *first = class.first;
    }
}

/// Walk the chunks of each of `pools`, laid by `planned` from `at` bytes into the block `walk`
/// commits, and leave each what waits past its first `kept`; `false` when the memory has no page
/// to give. One body for every table.
///
/// # Safety
/// As [`ChunkTable::commit`]'s, the pools laid by `planned`.
#[cfg(feature = "commit-rows")]
#[inline(never)]
unsafe fn commit_pools(
    planned: &[Planned],
    pools: &mut [ChunkPool],
    at: usize,
    kept: usize,
    walk: &mut OpenCommit,
) -> bool {
    for (class, pool) in planned.iter().zip(pools) {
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
/// place in that pool; `None` for a place that is no chunk's start. The pools lie in order and a
/// pool of no chunk starts where the next one does, so the pool a place in the span lies in is the
/// last that starts at or before it, found by halves over where each starts.
fn find(
    base: NonNull<u8>,
    bytes: usize,
    pools: &[ChunkPool],
    place: NonNull<u8>,
) -> Option<(usize, u32)> {
    let address = place.as_ptr() as usize;
    if address.checked_sub(base.as_ptr() as usize)? >= bytes {
        return None;
    }
    let class = pools
        .partition_point(|pool| pool.first as usize <= address)
        .checked_sub(1)?;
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

/// [`ChunkTable::give_place`]: one body for every table.
#[inline(never)]
fn give_place(
    base: NonNull<u8>,
    bytes: usize,
    pools: &mut [ChunkPool],
    place: NonNull<u8>,
) -> Option<usize> {
    let (class, at) = find(base, bytes, pools, place)?;
    pools.get_mut(class)?.give_at(at).then_some(class)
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

    /// The chunk at place `at`.
    fn chunk_at(at: u32) -> ChunkId {
        ChunkId::linked(at).expect("the place of a chunk")
    }

    /// A link names the chunk of its place, the last place a link can name among them, and the end
    /// names none; a chunk and none are read back from the words a holder keeps them in, none's
    /// zero, and either is one word. Turned red by a link that names the chunk after or before its
    /// own, by a word read as another chunk than it was made of, or by an identity with no room for
    /// none.
    #[test]
    fn a_link_and_a_holders_word_name_their_chunk_and_none() {
        for at in [0, 1, 7, END - 1] {
            let id = ChunkId::linked(at);
            assert_eq!(id.map(ChunkId::index), Some(at as usize));
            assert_eq!(ChunkId::of_word(ChunkId::word_of(id)), id);
        }
        assert_eq!(ChunkId::linked(END), None);
        assert_eq!(ChunkId::word_of(None), 0);
        assert_eq!(ChunkId::of_word(0), None);
        assert_eq!(ChunkId::FIRST.index(), 0);
        assert_eq!(
            core::mem::size_of::<Option<ChunkId>>(),
            core::mem::size_of::<u32>()
        );
    }

    /// The plan of `classes`, which the test lays.
    fn plan<const N: usize>(classes: [ChunkClass; N]) -> ChunkPlan<N> {
        ChunkPlan::of(&classes).expect("a plan of whole links")
    }

    /// The pool of the one class of a plan is laid over a span aligned to a link and writes
    /// nothing into it, and a pool of no chunk takes and gives back nothing. Turned red by a pool
    /// laid over a span that is not aligned, or one of none that hands out a chunk.
    #[test]
    fn a_pool_is_laid_over_an_aligned_span_and_one_of_none_holds_nothing() {
        let mut span = Span::dirty();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let pool = unsafe { ChunkPool::over(base, &plan([class(16, 3)])) }.expect("aligned");
        assert_eq!((pool.size(), pool.capacity(), pool.free()), (16, 3, 3));
        assert_eq!(pool.place(chunk_at(2)), {
            // SAFETY: the third chunk lies 32 bytes on.
            Some(unsafe { NonNull::new_unchecked(base.as_ptr().add(32)) })
        });
        assert_eq!(pool.place(chunk_at(3)), None, "an index of no chunk");
        assert!(span.0.iter().all(|&word| word == DIRTY));
        // SAFETY: as above; the place is one byte in.
        let off = unsafe { NonNull::new_unchecked(base.as_ptr().add(1)) };
        // SAFETY: refused before it is laid.
        assert!(unsafe { ChunkPool::over(off, &plan([class(16, 1)])) }.is_none());
        let mut none = ChunkPool::none();
        assert_eq!(
            (none.capacity(), none.take(), none.take_chain(0)),
            (0, None, None)
        );
        assert!(!none.give(chunk_at(0)));
        assert!(none.reserve(1).is_none());
    }

    /// A pool reads and writes a chunk's bytes where its span does, and an index of no chunk
    /// reaches no byte. Turned red by `ChunkPool::bytes` or `ChunkPool::bytes_mut` reaching
    /// another chunk than its place, or a length other than its size.
    #[test]
    fn a_pool_reaches_a_chunks_bytes_where_its_span_does() {
        let mut span = Span::zeroed();
        // SAFETY: the span is zero and the test's alone.
        let mut pool =
            unsafe { ChunkPool::over(span.base(), &plan([class(16, 3)])) }.expect("aligned");
        pool.bytes_mut(chunk_at(1)).fill(7);
        assert_eq!(pool.bytes(chunk_at(1)), &[7; 16]);
        assert_eq!(
            pool.bytes(chunk_at(1)).as_ptr(),
            ChunkSpan::of(&pool).bytes(chunk_at(1)).as_ptr()
        );
        assert_eq!(
            pool.bytes(chunk_at(0)),
            &[0; 16],
            "the chunk before is not written"
        );
        assert_eq!(
            pool.bytes(chunk_at(2)),
            &[0; 16],
            "the chunk after is not written"
        );
        assert!(pool.bytes(chunk_at(3)).is_empty(), "an index of no chunk");
        assert!(pool.bytes_mut(chunk_at(3)).is_empty());
        assert!(ChunkPool::none().bytes(chunk_at(0)).is_empty());
    }

    /// A share takes its chunks from the pool whole, and the pool hands none of them out while
    /// the share holds them; the share's chains take and give among its own chunks, by the
    /// pool's indices; a release gives back every chunk the share holds free, and the next share
    /// takes the same chunks again. Turned red by a share that leaves a chunk on the pool's free
    /// list, a chain of the share that names another index than the pool does, or a release that
    /// loses or doubles a chunk.
    #[test]
    fn a_share_takes_its_chunks_whole_and_gives_them_back_on_release() {
        let mut span = Span::zeroed();
        // SAFETY: the span is zero and the test's alone.
        let mut pool =
            unsafe { ChunkPool::over(span.base(), &plan([class(16, 8)])) }.expect("aligned");
        assert!(pool.reserve(0).is_none(), "a share of no chunk");
        assert!(pool.reserve(9).is_none(), "more than are free");
        assert_eq!(pool.free(), 8, "a refused share takes nothing");
        let mut share = pool.reserve(5).expect("five free");
        assert_eq!(
            (pool.free(), share.free(), share.capacity()),
            (3, 5, 8),
            "five of the eight free in the share, by the pool's indices"
        );
        let mut outside = Vec::new();
        while let Some(id) = pool.take() {
            outside.push(id);
        }
        assert_eq!(outside.len(), 3, "the pool hands out none of the share's");
        assert!(pool.reserve(1).is_none(), "the pool is spent");
        let chain = share.take_chain(3 * 12).expect("three of the share's");
        let mut ids = std::vec![chain];
        while let Some(next) = ChunkSpan::of(&share).after(*ids.last().expect("one")) {
            ids.push(next);
        }
        assert_eq!(ids.len(), 3);
        for id in &ids {
            assert!(
                !outside.contains(id),
                "a chunk of the share's, by the pool's index"
            );
            assert_eq!(share.place(*id), pool.place(*id), "the same chunk");
        }
        assert_eq!(share.free(), 2);
        // SAFETY: the chain is the share's and given up here whole.
        assert_eq!(unsafe { share.give_chain(chain) }, 3);
        let mut places: Vec<_> = (0..8)
            .map(chunk_at)
            .filter(|id| !outside.contains(id))
            .collect();
        assert_eq!(pool.release(share), 5, "every chunk of the share");
        assert_eq!(pool.free(), 5);
        let mut again = pool.reserve(5).expect("the chunks given back");
        let mut taken = Vec::new();
        while let Some(id) = again.take_chain(1) {
            taken.push(id);
        }
        taken.sort();
        places.sort();
        assert_eq!(taken, places, "the next share takes the same chunks");
    }

    /// A share is released only into the pool it was made of. Turned red by a release that
    /// pushes another pool's chunks onto this one's free list.
    #[test]
    fn a_share_of_another_pool_is_not_released_into_this_one() {
        let (mut one, mut two) = (Span::zeroed(), Span::zeroed());
        // SAFETY: each span is zero and the test's alone.
        let (mut first, mut second) = unsafe {
            (
                ChunkPool::over(one.base(), &plan([class(16, 4)])).expect("aligned"),
                ChunkPool::over(two.base(), &plan([class(16, 4)])).expect("aligned"),
            )
        };
        let share = second.reserve(2).expect("two free");
        assert_eq!(first.release(share), 0);
        assert_eq!((first.free(), second.free()), (4, 2));
    }

    /// A plan of constants is made when the program is compiled, and a table laid by it holds the
    /// classes as listed, each starting past the ones before it; a plan no table is laid by is
    /// never made. Turned red by a plan that lays its classes in another order or at other places.
    #[test]
    fn a_plan_of_constants_is_laid_when_compiled_and_lays_its_classes_in_order() {
        const PLAN: Option<ChunkPlan<3>> =
            ChunkPlan::of(&[class(16, 2), class(0, 0), class(32, 1)]);
        const REFUSED: Option<ChunkPlan<1>> = ChunkPlan::of(&[class(6, 1)]);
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
        let large = table.take_place(2).expect("the large chunk");
        // SAFETY: the large chunk lies past the two small ones.
        assert_eq!(large, unsafe {
            NonNull::new_unchecked(base.as_ptr().add(32))
        });
        assert_eq!(table.give_place(large), Some(2));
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

    /// A span over bytes holds as many chunks as the bytes hold whole, each of its size; a size of
    /// no byte, or past a word, lays no chunk. Turned red by `ChunkSpan::over_bytes` laying a
    /// chunk the bytes do not hold whole, or one of a size cut to a word.
    #[test]
    fn a_span_over_bytes_lays_the_chunks_they_hold_whole() {
        let mut bytes = [0u8; 70];
        let span = ChunkSpan::over_bytes(&mut bytes, 16);
        assert_eq!(span.bytes(chunk_at(3)).len(), 16);
        assert!(span.bytes(chunk_at(4)).is_empty(), "six bytes are no chunk");
        assert!(span.holds(span.bytes(chunk_at(0)).as_ptr() as usize + 63));
        assert!(!span.holds(span.bytes(chunk_at(0)).as_ptr() as usize + 64));
        let none = ChunkSpan::over_bytes(&mut bytes, 0);
        assert!(none.bytes(chunk_at(0)).is_empty(), "a size of no byte");
        #[cfg(target_pointer_width = "64")]
        {
            let past = ChunkSpan::over_bytes(&mut bytes, (1 << 32) + 16);
            assert!(past.bytes(chunk_at(0)).is_empty(), "a size past a word");
        }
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

    /// A chunk given back twice while its pool holds others is refused the second time, the free
    /// list and the count as the first give left them, whether the chunk has room for the mark or
    /// is a link alone; a held chunk whose bytes read as the mark goes back. Turned red by a give
    /// that skips the walk of the free list (the second give links the chunk to itself and it is
    /// handed out twice), or by a refusal on the mark alone.
    #[test]
    fn a_chunk_given_back_twice_is_refused_and_one_reading_as_given_goes_back() {
        let (mut span, mut links) = (Span::zeroed(), Span::zeroed());
        // SAFETY: each array is aligned, holds its span and is used by nothing else.
        let (mut pool, mut bare) = unsafe {
            (
                ChunkPool::over(span.base(), &plan([class(16, 3)])).expect("aligned"),
                ChunkPool::over(links.base(), &plan([class(LINK_BYTES, 3)])).expect("aligned"),
            )
        };
        for pool in [&mut pool, &mut bare] {
            let first = pool.take().expect("a free chunk");
            let _second = pool.take().expect("a free chunk");
            assert!(pool.give(first));
            assert!(!pool.give(first), "given back already");
            assert_eq!(pool.free(), 2, "the refusal counts nothing");
            assert_eq!(pool.take(), Some(first), "the chunk given back, once");
            assert_eq!(pool.take(), Some(chunk_at(2)));
            assert_eq!(pool.take(), None, "every chunk held");
        }
        assert_eq!(pool.take_chain(0), None, "the pool is spent");
        let mut fresh = Span::zeroed();
        // SAFETY: the array is aligned, zero, holds the span and is used by nothing else.
        let mut pool =
            unsafe { ChunkPool::over(fresh.base(), &plan([class(16, 3)])) }.expect("aligned");
        let chunk = pool.take().expect("a free chunk");
        pool.bytes_mut(chunk)[LINK_BYTES..2 * LINK_BYTES].copy_from_slice(&GIVEN.to_ne_bytes());
        assert!(pool.give(chunk), "held, though it reads as given back");
        assert_eq!(pool.free(), 3);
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

    /// A chain is taken whole or not at all, of the fewest chunks whose bytes past their links hold
    /// the length, read in order and given back together; an empty length takes one chunk. Turned
    /// red by a chain that takes a part of what it needs, a link that skips a chunk, or a give-back
    /// that leaves one held.
    #[test]
    fn a_chain_is_taken_whole_or_not_at_all_and_given_back_together() {
        let (mut span, mut links) = (Span::zeroed(), Span::zeroed());
        let base = span.base();
        // SAFETY: each array is aligned, holds its span and is used by nothing else.
        let (mut pool, mut bare) = unsafe {
            (
                ChunkPool::over(base, &plan([class(16, 4)])).expect("an aligned span"),
                ChunkPool::over(links.base(), &plan([class(LINK_BYTES, 1)])).expect("aligned"),
            )
        };
        let held = pool.take().expect("a free chunk");
        assert_eq!(pool.take_chain(3 * 12 + 1), None, "four needed, three free");
        assert_eq!(pool.free(), 3, "nothing taken");
        let head = pool.take_chain(2 * 12 + 1).expect("three chunks");
        assert_eq!(pool.free(), 0);
        let mut chunks = std::vec![head];
        while let Some(next) = ChunkSpan::of(&pool).after(*chunks.last().expect("one")) {
            chunks.push(next);
        }
        assert_eq!(chunks.len(), 3);
        let after = ChunkSpan::of(&pool).chained(head);
        assert_eq!(after.len(), 12);
        assert_eq!(
            after.as_ptr() as usize - pool.place(head).expect("a place").as_ptr() as usize,
            LINK_BYTES
        );
        // SAFETY: the chain is given up whole.
        assert_eq!(unsafe { pool.give_chain(head) }, 3);
        assert_eq!(pool.free(), 3);
        assert!(pool.give(held));
        let one = pool.take_chain(0).expect("one chunk");
        assert_eq!(ChunkSpan::of(&pool).after(one), None);
        // SAFETY: the chain is given up whole.
        assert_eq!(unsafe { pool.give_chain(one) }, 1);
        assert_eq!(
            bare.take_chain(0),
            None,
            "a chunk of a link alone holds nothing"
        );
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
        assert_eq!(table.give_place(base), None);
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        assert!(unsafe { table.lay(base, &plan([class(16, 3), class(32, 2)])) });
        assert_eq!(
            (table.bytes(), table.free_in(0), table.free_in(1)),
            (112, 3, 2)
        );
        // SAFETY: as above; the place is one byte in.
        let off = unsafe { NonNull::new_unchecked(base.as_ptr().add(1)) };
        // SAFETY: refused before it is laid.
        assert!(!unsafe { table.lay(off, &plan([class(16, 3), class(32, 2)])) });
        assert_eq!(
            (table.bytes(), table.free_in(0), table.free_in(1)),
            (0, 0, 0)
        );
        // SAFETY: as above.
        assert!(unsafe { table.lay(base, &plan([class(16, 1), class(32, 1)])) });
        assert_eq!(
            (table.bytes(), table.capacity(0), table.capacity(1)),
            (48, 1, 1)
        );
        assert_eq!(ChunkPlan::of(&[class(6, 1), class(32, 1)]), None);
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
        assert!(unsafe { table.lay(base, &plan([class(32, 1), class(16, 3)])) });
        let small = table.take_in(1).expect("a free chunk");
        assert_eq!((small.index(), table.class_of(small)), (1, Some(1)));
        let at = table.place(small).expect("a chunk's place");
        // SAFETY: the small chunks lie past the one large one.
        assert_eq!(at, unsafe { NonNull::new_unchecked(base.as_ptr().add(32)) });
        assert_eq!(table.id_of(at), Some(small));
        assert_eq!(table.chunk_size(small), Some(16));
        assert_eq!(table.class_of(chunk_at(3)), Some(1));
        assert_eq!(table.class_of(chunk_at(4)), None, "past the last chunk");
        assert_eq!(table.give_place(at), Some(1));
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
        let small = table.take_place(0).expect("a free chunk");
        // SAFETY: the first large chunk's start, past the two small ones.
        let first_large = unsafe { NonNull::new_unchecked(base.as_ptr().add(32)) };
        assert_eq!(
            table.give_place(first_large),
            None,
            "a class that holds none"
        );
        let large = table.take_place(1).expect("a free chunk");
        assert_eq!(large, first_large);
        assert_eq!(
            table.id_of(large).and_then(|id| table.class_of(id)),
            Some(1)
        );
        assert_eq!(table.place(chunk_at(2)), Some(large));
        // SAFETY: inside the large chunk.
        let inside = unsafe { NonNull::new_unchecked(large.as_ptr().add(16)) };
        assert_eq!(table.give_place(inside), None, "a place inside a chunk");
        // SAFETY: past the span, inside the array.
        let past = unsafe { NonNull::new_unchecked(base.as_ptr().add(96)) };
        assert_eq!(table.give_place(past), None, "past the span");
        assert_eq!(table.free_in(1), 1, "nothing given back yet");
        assert_eq!(table.give_place(large), Some(1));
        assert_eq!(table.give_place(small), Some(0));
        assert_eq!(
            table.give_place(small),
            None,
            "given back already, nothing held"
        );
        assert_eq!((table.free_in(0), table.free_in(1)), (2, 2));
        assert_eq!(
            table.take_place(1),
            Some(large),
            "the chunk given back first"
        );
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
        assert_eq!(table.give_place(at), Some(3));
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
            let plan = ChunkPlan::of(&CLASSES).expect("a plan");
            let mut table = ChunkTable::none();
            // SAFETY: the block is zero, 202 pages, and it and the account outlive the table.
            let whole = unsafe {
                let mut walk = OpenCommit::new(block.0, 0, LateRef::new(NonNull::from(account)));
                table.lay(block.0.add(PAGE), &plan)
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

        /// A chain and a share are taken of the chunks committed so far, and one that needs more is
        /// refused whole without asking for a page. Turned red by a chain that counts the chunks
        /// that wait and stops midway with some held.
        #[test]
        fn a_chain_is_taken_of_the_chunks_committed() {
            let block = Block::of(202);
            let account = LateBlock::new(door);
            let (mut table, whole) = laid(&block, &account, 2);
            assert!(whole);
            taken();
            let pool = &mut table.pools[0];
            assert_eq!(pool.take_chain(2 * PAGE), None, "three chunks of two ready");
            assert!(pool.reserve(3).is_none());
            assert_eq!(pool.free(), 100, "none held");
            assert!(pool.take_chain(PAGE).is_some(), "two chunks");
            assert_eq!(taken(), []);
        }
    }
}
