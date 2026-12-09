// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A table of fixed chunks laid over one span of memory: the one form every pool of fixed blocks
//! takes, whether the span is the process's pools, a session's arena or bytes a program lent.
//!
//! The span holds the chunks and nothing else. Its chunks fall into classes, each of chunks of
//! one size and a count of them, laid one class after another in the order the plan lists them,
//! each class's chunks one after another. What the table knows of a class (its size, its count,
//! its first free chunk, how many are held, where it starts and the index of its first chunk) is
//! a record in the table's value, not in the span: a span of the classes' chunks is exactly the
//! sum of their bytes ([`ChunkTable::span`]). Where a class starts and its first index are the
//! sums of the classes before it: kept when the plan is made ([`ChunkPlan`]), so a take and a find
//! read where a class lies without summing the classes before it; a give by index sums them again,
//! walking the classes anyway.
//!
//! # One body for every table
//!
//! The table is generic over its count of classes only so its value can be held where its owner
//! keeps it. Every step it takes is one body over the classes as a slice, the same for every
//! table: a table's count of classes adds nothing to the code that reaches it.
//!
//! # Free chunks and chains
//!
//! The first [`LINK_BYTES`] of a chunk link it to another. While the chunk is free they link it
//! to the next free chunk of its class, so a take and a give are one step each and the free chunks
//! need no list beside them. A free chunk's link is kept as the distance past the chunk after it,
//! so a link of zero names the next chunk and a span of zeros is already every chunk free in
//! order: a table laid over zeroed memory ([`ChunkTable::lay`]) writes nothing into it, and one
//! laid over memory of any bytes ([`ChunkTable::lay_dirty`]) writes one link in each chunk.
//! While the chunk is held in a chain ([`ChunkTable::take_chain`]) the same bytes hold the index
//! of the next chunk of its chain, and what the chain holds lies after them. A chunk taken alone
//! ([`ChunkTable::take_in`]) is its holder's whole: the link is written again when it is given
//! back.
//!
//! The table keeps no mark of which chunks are held: a holder gives back only a chunk it holds,
//! once. A give-back the table can tell is wrong (an index of no chunk, a place that is no chunk's
//! start, a class that holds none) changes nothing.
//!
//! A table is reached by one holder at a time (`&mut`): a table several threads take from is
//! held behind its owner's lock.

use core::marker::PhantomData;
use core::ptr::NonNull;

/// The bytes at the start of a chunk that link it to another: a `u32`, aligned as one. A chunk's
/// size and the span's start are multiples of it.
pub const LINK_BYTES: usize = core::mem::size_of::<u32>();

/// The link that ends a chain; also the bound of the chunks' indices, none of which is it.
const END: u32 = u32::MAX;

/// A chunk of a table, by its place among all the table's chunks, the classes' in the order they
/// are laid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkId(u32);

impl ChunkId {
    /// The chunk's place among all the table's chunks.
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// The chunk at `index` among a table's chunks: how a holder that keeps a chunk's index in
    /// memory of its own (a link of a list it lays in its chunks) names the chunk again. Every
    /// call of a table that takes an id answers nothing for an index of none of its chunks.
    pub const fn from_index(index: u32) -> Self {
        Self(index)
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

/// What a table keeps of a class of chunks laid one after another from a first byte its holder
/// knows: three words and the holder's own (`W`). A [`ChunkTable`] keeps there how many of the
/// class's chunks are held, so its free count is one subtraction ([`ChunkTable::free_in`]), and
/// where the class lies among its chunks (`Lies`). Every word of a class of no chunk is zero,
/// so a table of none ([`ChunkTable::none`]) is zeroed memory.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClassRecord<W> {
    pub(crate) size: u32,
    pub(crate) count: u32,
    /// Its first free chunk, by its place in the class; [`Self::count`] or past it when none is.
    pub(crate) free: u32,
    pub(crate) word: W,
}

/// The word of a [`ChunkTable`]'s class: how many of its chunks are held, and where the class
/// lies, which the classes before it decide.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lies {
    held: u32,
    /// The index of the class's first chunk among the table's.
    first: u32,
    /// The bytes into the span where the class's first chunk lies.
    start: usize,
}

/// A class of a [`ChunkTable`].
type Laid = ClassRecord<Lies>;

impl Laid {
    /// A class of no chunk.
    const NONE: Self = Self {
        size: 0,
        count: 0,
        free: 0,
        word: Lies {
            held: 0,
            first: 0,
            start: 0,
        },
    };
}

impl<W> ClassRecord<W> {
    /// The bytes of the class's chunks.
    const fn bytes(&self) -> usize {
        (self.size as usize).wrapping_mul(self.count as usize)
    }
}

/// The first free chunk of a class of `count` chunks of `size` bytes laid from `first`, whose
/// first free chunk is `free`: its place in the class and its first byte, the next free one written
/// to `free`; `None`, changing nothing, when none is free. The one body every table of chunks
/// takes a chunk by.
///
/// # Safety
/// The class's chunks lie from `first`, each at least a link long, and its free list is as
/// [`pop`] and [`push`] left it, or a zeroed span's; nothing else reaches it during the call.
#[inline(never)]
pub(crate) unsafe fn pop(
    first: NonNull<u8>,
    size: u32,
    count: u32,
    free: &mut u32,
) -> Option<(u32, NonNull<u8>)> {
    let at = *free;
    if at >= count {
        return None;
    }
    // SAFETY: `at` is below the count, so the chunk is the class's (the caller's).
    let chunk = unsafe {
        NonNull::new_unchecked(
            first
                .as_ptr()
                .add((at as usize).wrapping_mul(size as usize)),
        )
    };
    // SAFETY: a free chunk holds the distance to the next free one past the chunk after it, in its
    // first bytes, at whatever alignment its size leaves it.
    let past = unsafe { chunk.cast::<u32>().as_ptr().read_unaligned() };
    *free = at.wrapping_add(1).wrapping_add(past);
    Some((at, chunk))
}

/// Put chunk `at` of a class, whose first byte is `chunk`, at the head of the class's free list,
/// whose first free chunk is `free`. The one body every table of chunks and every table of byte
/// cells gives a chunk back by.
///
/// # Safety
/// `chunk` is the class's chunk `at`, at least a link long, which its holder gives up here; the
/// free list is as in [`pop`].
#[inline(never)]
pub(crate) unsafe fn push(chunk: NonNull<u8>, at: u32, free: &mut u32) {
    let link = free.wrapping_sub(at.wrapping_add(1));
    // SAFETY: the caller's: the chunk is given up, so its first bytes are free to hold the link.
    unsafe { chunk.cast::<u32>().as_ptr().write_unaligned(link) };
    *free = at;
}

/// A table of chunks of `N` classes over a span of memory. A value of two words and a record
/// per class: the span is the memory's owner's, which lends it for as long as the table and every
/// chunk taken from it live.
#[derive(Debug)]
pub struct ChunkTable<const N: usize> {
    base: NonNull<u8>,
    /// The bytes of the span: every class's chunks.
    bytes: usize,
    classes: [Laid; N],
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
            classes: [Laid::NONE; N],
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
    /// written: the plan's records, checked and laid when it was made, copied into the table where
    /// it is held. `false`, leaving a table of no chunk, for a `base` not aligned to a link.
    ///
    /// # Safety
    /// The plan's bytes ([`ChunkPlan::bytes`]) from `base` are zero, valid for reads and writes,
    /// used by nothing but the table and the chunks it hands out, and stay so while the table or a
    /// chunk it handed out lives. The table holds no chunk handed out.
    pub unsafe fn lay(&mut self, base: NonNull<u8>, plan: &ChunkPlan<N>) -> bool {
        if (base.as_ptr() as usize) % LINK_BYTES != 0 {
            *self = Self::none();
            return false;
        }
        self.base = base;
        self.bytes = plan.bytes;
        self.classes = plan.classes;
        true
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
            clear_links(self.base, &self.classes);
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

    /// The bytes of a chunk of class `class`; 0 past the classes.
    pub fn size(&self, class: usize) -> usize {
        self.classes.get(class).map_or(0, |laid| laid.size as usize)
    }

    /// How many chunks class `class` has; 0 past the classes.
    pub fn capacity(&self, class: usize) -> usize {
        self.classes
            .get(class)
            .map_or(0, |laid| laid.count as usize)
    }

    /// How many chunks of class `class` are free now; 0 past the classes. One subtraction: what
    /// an admission reads before it takes anything.
    pub fn free_in(&self, class: usize) -> usize {
        self.classes
            .get(class)
            .map_or(0, |laid| laid.count.wrapping_sub(laid.word.held) as usize)
    }

    /// The smallest class whose chunks hold `bytes` and that has any chunk, free or held; `None`
    /// when none does. What a holder asks once, when it is made, for the class it takes from.
    pub fn class_for(&self, bytes: usize) -> Option<usize> {
        class_for(&self.classes, bytes)
    }

    /// A free chunk of class `class`, held until it is given back ([`Self::give`]); `None` when
    /// the class has none free, or past the classes.
    pub fn take_in(&mut self, class: usize) -> Option<ChunkId> {
        take(self.base, &mut self.classes, class).map(|(id, _)| ChunkId(id))
    }

    /// [`Self::take_in`] for a holder that names its chunk by its first byte, of
    /// [`Self::size`] bytes, and gives it back by it ([`Self::give_place`]).
    pub fn take_place(&mut self, class: usize) -> Option<NonNull<u8>> {
        take(self.base, &mut self.classes, class).map(|(_, at)| at)
    }

    /// Give back `id`, a chunk this table handed out and its holder holds: `false`, changing
    /// nothing, for an index of no chunk of the table or of a class that holds none.
    pub fn give(&mut self, id: ChunkId) -> bool {
        give(self.base, &mut self.classes, id.0)
    }

    /// Give back the chunk whose first byte is `place`, which this table handed out and its
    /// holder holds; the class it is of, or `None`, changing nothing, for a place that is no
    /// chunk's start or of a class that holds none.
    pub fn give_place(&mut self, place: NonNull<u8>) -> Option<usize> {
        give_place(self.base, self.bytes, &mut self.classes, place)
    }

    /// The chunk whose first byte is `place`; `None` for a place that is no chunk's start.
    pub fn id_of(&self, place: NonNull<u8>) -> Option<ChunkId> {
        find(self.base, self.bytes, &self.classes, place).map(|found| ChunkId(found.id))
    }

    /// The first byte of chunk `id`, of [`Self::chunk_size`] bytes.
    pub fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        place(self.base, &self.classes, id.0).map(|(at, _)| at)
    }

    /// The class chunk `id` is of; `None` for an index of no chunk.
    pub fn class_of(&self, id: ChunkId) -> Option<usize> {
        locate(&self.classes, id.0).map(|found| found.class)
    }

    /// The bytes of chunk `id`; `None` for an index of no chunk.
    pub fn chunk_size(&self, id: ChunkId) -> Option<usize> {
        place(self.base, &self.classes, id.0).map(|(_, size)| size)
    }

    /// A chain of chunks of class `class` that holds `bytes` after the link of each, the least
    /// number of them and one at least, taken whole or not at all: `None`, taking nothing, when
    /// the class has fewer free. Its first chunk names it; its chunks are read in order by
    /// [`Self::next`] and given back together by [`Self::give_chain`].
    pub fn take_chain(&mut self, class: usize, bytes: usize) -> Option<ChunkId> {
        take_chain(self.base, &mut self.classes, class, bytes).map(ChunkId)
    }

    /// The chunk after `id` in its chain; `None` at its end.
    ///
    /// # Safety
    /// `id` is a chunk of a chain this table handed out, which its holder holds.
    pub unsafe fn next(&self, id: ChunkId) -> Option<ChunkId> {
        let (at, _) = place(self.base, &self.classes, id.0)?;
        // SAFETY: the caller's: a chunk of a chain holds its link at its start.
        let link = unsafe { at.cast::<u32>().as_ptr().read() };
        (link != END).then_some(ChunkId(link))
    }

    /// The bytes of chunk `id` of a chain that follow its link: where what the chain holds lies.
    pub fn chained(&self, id: ChunkId) -> Option<(NonNull<u8>, usize)> {
        let (at, size) = place(self.base, &self.classes, id.0)?;
        // SAFETY: a chunk is a link and more, inside the span.
        let after = unsafe { NonNull::new_unchecked(at.as_ptr().add(LINK_BYTES)) };
        Some((after, size.wrapping_sub(LINK_BYTES)))
    }

    /// Give back every chunk of the chain `head` names; how many were given back.
    ///
    /// # Safety
    /// `head` is a chain [`Self::take_chain`] handed out, which its holder gives up here whole.
    pub unsafe fn give_chain(&mut self, head: ChunkId) -> usize {
        // SAFETY: the caller's.
        unsafe { give_chain(self.base, &mut self.classes, head.0) }
    }
}

/// A share of a one-class table's chunks ([`ChunkTable::reserve`]): a free list of its own over
/// chunks the table counts held, so the share's value is the one thing that hands them out, and
/// its holder takes and gives among them with no lock of the table's. Its chains name their chunks
/// by the indices the table gives them. Neither `Clone` nor `Copy`: one value holds the chunks,
/// and only [`ChunkTable::release`] gives them back to the table.
#[derive(Debug)]
pub struct ChunkShare {
    table: ChunkTable<1>,
    /// How many chunks it holds, free or in a chain.
    reserved: usize,
}

impl ChunkShare {
    /// A share of no chunk.
    pub const fn none() -> Self {
        Self {
            table: ChunkTable::none(),
            reserved: 0,
        }
    }

    /// Every chunk of `table`, held by the share alone: a table over memory lent to it alone, from
    /// which no other value takes, as a span a host lent one holder is. Its chunks go back with the
    /// share, to no table.
    pub fn whole(table: ChunkTable<1>) -> Self {
        Self {
            reserved: table.capacity(0),
            table,
        }
    }

    /// The table its chunks are named and placed by, to read: a share hands its chunks out only
    /// through its own value.
    pub fn table(&self) -> &ChunkTable<1> {
        &self.table
    }

    /// The bytes of each of its chunks.
    pub fn size(&self) -> usize {
        self.table.size(0)
    }

    /// How many of its chunks are free now.
    pub fn free(&self) -> usize {
        self.table.free_in(0)
    }

    /// How many chunks it holds, free or in a chain.
    pub fn reserved(&self) -> usize {
        self.reserved
    }

    /// [`ChunkTable::take_chain`] among its own chunks.
    pub fn take_chain(&mut self, bytes: usize) -> Option<ChunkId> {
        self.table.take_chain(0, bytes)
    }

    /// [`ChunkTable::give_chain`] back to the share.
    ///
    /// # Safety
    /// `head` is a chain [`Self::take_chain`] handed out, which its holder gives up here whole.
    pub unsafe fn give_chain(&mut self, head: ChunkId) -> usize {
        // SAFETY: the caller's.
        unsafe { self.table.give_chain(head) }
    }

    /// [`ChunkTable::next`].
    ///
    /// # Safety
    /// `id` is a chunk of a chain this share handed out, which its holder holds.
    pub unsafe fn next(&self, id: ChunkId) -> Option<ChunkId> {
        // SAFETY: the caller's.
        unsafe { self.table.next(id) }
    }

    /// [`ChunkTable::chained`].
    pub fn chained(&self, id: ChunkId) -> Option<(NonNull<u8>, usize)> {
        self.table.chained(id)
    }

    /// [`ChunkTable::place`].
    pub fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        self.table.place(id)
    }
}

impl ChunkTable<1> {
    /// A share of `n` of the table's free chunks, taken whole or not at all ([`ChunkShare`]):
    /// they leave the table's free list for the share's and stay counted held here until
    /// [`Self::release`]. `None`, taking nothing, for no chunk or more than are free.
    pub fn reserve(&mut self, n: usize) -> Option<ChunkShare> {
        let [laid] = &mut self.classes;
        let free = laid.count.wrapping_sub(laid.word.held) as usize;
        if n == 0 || n > free {
            return None;
        }
        let first = chunk_at(self.base, laid.word.start, laid, 0);
        let mut share = Laid {
            free: laid.count,
            word: Lies {
                held: laid.count,
                ..laid.word
            },
            ..*laid
        };
        for _ in 0..n {
            // SAFETY: the class's chunks lie from `first` (`ChunkPlan::of`), the table is reached
            // through `&mut` alone, and each chunk taken goes on the share's list, which names the
            // same chunks and holds none but those.
            unsafe {
                let (at, chunk) = pop(first, laid.size, laid.count, &mut laid.free)?;
                push(chunk, at, &mut share.free);
            }
            laid.word.held = laid.word.held.wrapping_add(1);
            share.word.held = share.word.held.wrapping_sub(1);
        }
        Some(ChunkShare {
            table: Self {
                base: self.base,
                bytes: self.bytes,
                classes: [share],
            },
            reserved: n,
        })
    }

    /// Give back to this table every chunk `share` holds free, `share` being one
    /// [`Self::reserve`] made of it; how many. A share of another table gives back nothing. A
    /// chunk the share still holds in a chain stays held by this table: its holder gives its
    /// chains back to the share first.
    pub fn release(&mut self, share: ChunkShare) -> usize {
        let mut share = share.table;
        let ([laid], [shared]) = (&mut self.classes, &mut share.classes);
        if share.base != self.base || shared.size != laid.size || shared.count != laid.count {
            return 0;
        }
        let first = chunk_at(self.base, laid.word.start, laid, 0);
        let mut given: usize = 0;
        // SAFETY: both lists are over the class's chunks from `first`, reached through `&mut` alone,
        // and a chunk popped from the share's goes on this table's once.
        while let Some((at, chunk)) =
            unsafe { pop(first, shared.size, shared.count, &mut shared.free) }
        {
            // SAFETY: as above.
            unsafe { push(chunk, at, &mut laid.free) };
            laid.word.held = laid.word.held.wrapping_sub(1);
            given = given.wrapping_add(1);
        }
        given
    }
}

/// Where the chunks of a one-class table lie, read once from it ([`Self::of`]): what a chain is
/// read and written through by its holder with no borrow of the table, whose free list another
/// holder may change meanwhile. The chunks lie one after another, so where a chunk lies is its
/// index times their size. A chunk is reached only by the holder of the chain it is of.
#[derive(Clone, Copy)]
pub struct ChunkSpan<'t> {
    first: NonNull<u8>,
    size: usize,
    count: usize,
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
        first: NonNull::dangling(),
        size: 0,
        count: 0,
        _span: PhantomData,
    };

    /// The chunks of `table`, standing while it is borrowed.
    pub fn of(table: &'t ChunkTable<1>) -> Self {
        Self {
            first: table.place(ChunkId(0)).unwrap_or(NonNull::dangling()),
            size: table.size(0),
            count: table.capacity(0),
            _span: PhantomData,
        }
    }

    /// The chunks of `size` bytes `span` holds whole, one after another from its start, each
    /// linked by the word at its start as a chain's chunk is.
    pub fn over_bytes(span: &'t mut [u8], size: usize) -> Self {
        Self {
            count: span.len().checked_div(size).unwrap_or(0),
            first: NonNull::from(span).cast::<u8>(),
            size,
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
        let start = self.first.as_ptr() as usize;
        (start..start.saturating_add(self.count.saturating_mul(self.size))).contains(&address)
    }

    /// The first byte of chunk `id`; `None` for an index of no chunk.
    fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        // SAFETY: the index is below the count, so the chunk lies in the span.
        (id.index() < self.count)
            .then(|| unsafe { self.first.add(id.index().wrapping_mul(self.size)) })
    }

    /// The bytes of chunk `id`, to read: nothing for an index of no chunk.
    // Out of line: every walk of a chain reads its chunks through this one body.
    #[inline(never)]
    pub fn bytes(&self, id: ChunkId) -> &'t [u8] {
        match self.place(id) {
            // SAFETY: the chunk lies in the span, and its holder reads it while nothing writes it.
            Some(at) => unsafe { core::slice::from_raw_parts(at.as_ptr(), self.size) },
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
            Some(at) => unsafe { core::slice::from_raw_parts_mut(at.as_ptr(), self.size) },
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
        ((link as usize) < self.count).then_some(ChunkId(link))
    }
}

/// A plan of a table of `N` classes, checked and laid once: the record of each class as a laid
/// table holds it, and the bytes of the span. Made where the classes are known, which for a plan
/// of constants is when the program is compiled, so laying a table ([`ChunkTable::lay`]) is a
/// copy of its records and checks nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkPlan<const N: usize> {
    classes: [Laid; N],
    bytes: usize,
}

impl<const N: usize> ChunkPlan<N> {
    /// The plan of no chunk, which lays a table of none.
    pub const NONE: Self = Self {
        classes: [Laid::NONE; N],
        bytes: 0,
    };

    /// The plan of `classes`, every class's chunks one after another in the order listed; `None`
    /// for a plan no table is laid by: a chunk of no link, of a size that is not a whole number of
    /// links or past a `u32`, more chunks than an index names, or more bytes than the address
    /// space holds.
    pub const fn of(classes: &[ChunkClass; N]) -> Option<Self> {
        let mut plan = Self::NONE;
        let (mut total, mut chunks) = (0usize, 0usize);
        let mut rows: (&mut [Laid], &[ChunkClass]) = (&mut plan.classes, classes);
        while let ([laid, laid_rest @ ..], [class, class_rest @ ..]) = rows {
            let Some((after, all)) = add_class(class, total, chunks) else {
                return None;
            };
            // `add_class` holds the size, the count and the chunks before the class below a
            // `u32`'s end.
            *laid = Laid {
                size: class.size as u32,
                count: class.count as u32,
                free: 0,
                word: Lies {
                    held: 0,
                    first: chunks as u32,
                    start: total,
                },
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
            || class.size % LINK_BYTES != 0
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

/// Write the link of every chunk of `classes` as a zeroed span holds it: one body for every
/// table.
#[inline(never)]
fn clear_links(base: NonNull<u8>, classes: &[Laid]) {
    let mut start: usize = 0;
    for laid in classes {
        for at in 0..laid.count {
            // SAFETY: `at` is below the class's count, and the span is the table's alone.
            unsafe {
                chunk_at(base, start, laid, at)
                    .cast::<u32>()
                    .as_ptr()
                    .write(0)
            };
        }
        start = start.wrapping_add(laid.bytes());
    }
}

/// [`ChunkTable::class_for`] over the classes as laid: one body for every table.
#[inline(never)]
fn class_for(classes: &[Laid], bytes: usize) -> Option<usize> {
    let mut found: Option<(usize, usize)> = None;
    for (at, laid) in classes.iter().enumerate() {
        let size = laid.size as usize;
        if laid.count == 0 || size < bytes {
            continue;
        }
        if found.is_none_or(|(_, least)| size < least) {
            found = Some((at, size));
        }
    }
    found.map(|(at, _)| at)
}

/// The first byte of chunk `at` of `laid`, whose class starts `start` bytes into the span,
/// below its count.
fn chunk_at(base: NonNull<u8>, start: usize, laid: &Laid, at: u32) -> NonNull<u8> {
    let offset = start.wrapping_add((at as usize).wrapping_mul(laid.size as usize));
    // SAFETY: `at` is below the class's count, so the chunk lies in the span.
    unsafe { NonNull::new_unchecked(base.as_ptr().add(offset)) }
}

/// A chunk found: its index, its class, its place in it and where the class starts.
struct Found {
    id: u32,
    class: usize,
    at: u32,
    start: usize,
}

/// Chunk `id` found among the classes; `None` for an index of no chunk.
fn locate(classes: &[Laid], id: u32) -> Option<Found> {
    let (mut start, mut first) = (0usize, 0u32);
    for (class, laid) in classes.iter().enumerate() {
        let at = id.wrapping_sub(first);
        if id >= first && at < laid.count {
            return Some(Found {
                id,
                class,
                at,
                start,
            });
        }
        start = start.wrapping_add(laid.bytes());
        first = first.wrapping_add(laid.count);
    }
    None
}

/// The chunk whose first byte is `place`, in a span of `bytes` from `base`; `None` for a
/// place that is no chunk's start. The classes lie in order and a class of no chunk starts where
/// the next one does, so the class a place in the span lies in is the last that starts at or before
/// it, found by halves over where each starts, as laid: no class's bytes are summed again.
fn find(base: NonNull<u8>, bytes: usize, classes: &[Laid], place: NonNull<u8>) -> Option<Found> {
    let offset = (place.as_ptr() as usize).checked_sub(base.as_ptr() as usize)?;
    if offset >= bytes {
        return None;
    }
    let class = classes
        .partition_point(|laid| laid.word.start <= offset)
        .checked_sub(1)?;
    let laid = classes.get(class)?;
    let start = laid.word.start;
    let within = offset.wrapping_sub(start);
    let size = laid.size as usize;
    let at = within.checked_div(size)?;
    (at.wrapping_mul(size) == within).then_some(Found {
        id: laid.word.first.wrapping_add(at as u32),
        class,
        at: at as u32,
        start,
    })
}

/// A free chunk of class `class`, its index and its first byte; `None` when the class has
/// none free, or past the classes. One body for every table.
#[inline(never)]
fn take(base: NonNull<u8>, classes: &mut [Laid], class: usize) -> Option<(u32, NonNull<u8>)> {
    let laid = classes.get_mut(class)?;
    let first = chunk_at(base, laid.word.start, laid, 0);
    // SAFETY: the class's chunks lie from `first`, each at least a link (`ChunkPlan::of`), and the
    // table is reached through `&mut` alone.
    let (at, chunk) = unsafe { pop(first, laid.size, laid.count, &mut laid.free) }?;
    laid.word.held = laid.word.held.wrapping_add(1);
    Some((laid.word.first.wrapping_add(at), chunk))
}

/// Put the chunk `found` back on the free list of its class; `false`, changing nothing, for a
/// class that holds none.
fn release(base: NonNull<u8>, classes: &mut [Laid], found: &Found) -> bool {
    let Some(laid) = classes.get_mut(found.class) else {
        return false;
    };
    if laid.word.held == 0 {
        return false;
    }
    let chunk = chunk_at(base, found.start, laid, found.at);
    // SAFETY: the chunk was handed out and its holder gives it up, and the table is reached
    // through `&mut` alone.
    unsafe { push(chunk, found.at, &mut laid.free) };
    laid.word.held = laid.word.held.wrapping_sub(1);
    true
}

/// [`ChunkTable::give`]: one body for every table.
#[inline(never)]
fn give(base: NonNull<u8>, classes: &mut [Laid], id: u32) -> bool {
    locate(classes, id).is_some_and(|found| release(base, classes, &found))
}

/// [`ChunkTable::give_place`]: one body for every table.
#[inline(never)]
fn give_place(
    base: NonNull<u8>,
    bytes: usize,
    classes: &mut [Laid],
    place: NonNull<u8>,
) -> Option<usize> {
    let found = find(base, bytes, classes, place)?;
    release(base, classes, &found).then_some(found.class)
}

/// The first byte of chunk `id` and its bytes. One body for every table.
#[inline(never)]
fn place(base: NonNull<u8>, classes: &[Laid], id: u32) -> Option<(NonNull<u8>, usize)> {
    let found = locate(classes, id)?;
    let laid = classes.get(found.class)?;
    Some((
        chunk_at(base, found.start, laid, found.at),
        laid.size as usize,
    ))
}

/// [`ChunkTable::take_chain`]: one body for every table. Each chunk's link is written through
/// the place its take answered, the chain's last ending it.
#[inline(never)]
fn take_chain(base: NonNull<u8>, classes: &mut [Laid], class: usize, bytes: usize) -> Option<u32> {
    let laid = classes.get(class)?;
    let each = (laid.size as usize)
        .checked_sub(LINK_BYTES)
        .filter(|each| *each > 0)?;
    let needed = bytes.div_ceil(each).max(1);
    if needed > laid.count.wrapping_sub(laid.word.held) as usize {
        return None;
    }
    let (head, mut tail) = take(base, classes, class)?;
    for _ in 1..needed {
        // Counted free above, so every take finds one.
        let (next, at) = take(base, classes, class)?;
        // SAFETY: the chunk is held in the chain being written, whose link is its first bytes.
        unsafe { tail.cast::<u32>().as_ptr().write(next) };
        tail = at;
    }
    // SAFETY: as above, for the chain's last chunk.
    unsafe { tail.cast::<u32>().as_ptr().write(END) };
    Some(head)
}

/// [`ChunkTable::give_chain`]: one body for every table.
///
/// # Safety
/// As [`ChunkTable::give_chain`].
#[inline(never)]
unsafe fn give_chain(base: NonNull<u8>, classes: &mut [Laid], head: u32) -> usize {
    let mut given: usize = 0;
    let mut at = Some(head);
    while let Some(id) = at {
        // The link is read before the give writes the free list's over it.
        at = place(base, classes, id).and_then(|(place, _)| {
            // SAFETY: the caller's: every chunk of the chain holds its link.
            let link = unsafe { place.cast::<u32>().as_ptr().read() };
            (link != END).then_some(link)
        });
        if !give(base, classes, id) {
            break;
        }
        given = given.wrapping_add(1);
    }
    given
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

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

    /// The plan of `classes`, which the test lays.
    fn plan<const N: usize>(classes: [ChunkClass; N]) -> ChunkPlan<N> {
        ChunkPlan::of(&classes).expect("a plan of whole links")
    }

    /// A share takes its chunks from the table whole, and the table hands none of them out while
    /// the share holds them; the share's chains take and give among its own chunks, by the
    /// table's indices; a release gives back every chunk the share holds free, and the next share
    /// takes the same chunks again. Turned red by a share that leaves a chunk on the table's free
    /// list, a chain of the share that names another index than the table does, or a release that
    /// loses or doubles a chunk.
    #[test]
    fn a_share_takes_its_chunks_whole_and_gives_them_back_on_release() {
        let mut span = Span::zeroed();
        // SAFETY: the span is zero and the test's alone.
        let mut table =
            unsafe { ChunkTable::<1>::over(span.base(), &plan([class(16, 8)])) }.expect("aligned");
        assert!(table.reserve(0).is_none(), "a share of no chunk");
        assert!(table.reserve(9).is_none(), "more than are free");
        assert_eq!(table.free_in(0), 8, "a refused share takes nothing");
        let mut share = table.reserve(5).expect("five free");
        assert_eq!(
            (table.free_in(0), share.free(), share.reserved()),
            (3, 5, 5)
        );
        let mut outside = Vec::new();
        while let Some(id) = table.take_in(0) {
            outside.push(id);
        }
        assert_eq!(outside.len(), 3, "the table hands out none of the share's");
        assert!(table.reserve(1).is_none(), "the table is spent");
        let chain = share.take_chain(3 * 12).expect("three of the share's");
        let mut ids = alloc::vec![chain];
        // SAFETY: the chain is the share's, held here.
        while let Some(next) = unsafe { share.next(*ids.last().expect("one")) } {
            ids.push(next);
        }
        assert_eq!(ids.len(), 3);
        for id in &ids {
            assert!(
                !outside.contains(id),
                "a chunk of the share's, by the table's index"
            );
            assert_eq!(share.place(*id), table.place(*id), "the same chunk");
        }
        assert_eq!((share.free(), share.reserved()), (2, 5));
        // SAFETY: the chain is the share's and given up here whole.
        assert_eq!(unsafe { share.give_chain(chain) }, 3);
        let mut places: Vec<_> = (0..8)
            .map(ChunkId)
            .filter(|id| !outside.contains(id))
            .collect();
        assert_eq!(table.release(share), 5, "every chunk of the share");
        assert_eq!(table.free_in(0), 5);
        let mut again = table.reserve(5).expect("the chunks given back");
        let mut taken = Vec::new();
        while let Some(id) = again.take_chain(1) {
            taken.push(id);
        }
        taken.sort();
        places.sort();
        assert_eq!(taken, places, "the next share takes the same chunks");
    }

    /// A whole share holds every chunk of the table it was made of, and its chains are named and
    /// placed as that table names and places them. Turned red by a whole share that counts or
    /// places its chunks otherwise than its table.
    #[test]
    fn a_whole_share_holds_every_chunk_of_its_table() {
        let mut span = Span::zeroed();
        // SAFETY: the span is zero and the test's alone.
        let table =
            unsafe { ChunkTable::<1>::over(span.base(), &plan([class(16, 4)])) }.expect("aligned");
        let place = table.place(ChunkId(3));
        let mut share = ChunkShare::whole(table);
        assert_eq!((share.reserved(), share.free(), share.size()), (4, 4, 16));
        assert_eq!(share.table().place(ChunkId(3)), place);
        let chain = share.take_chain(4 * 12).expect("every chunk");
        assert_eq!((share.free(), share.take_chain(1)), (0, None));
        // SAFETY: the chain is the share's and given up here whole.
        assert_eq!(unsafe { share.give_chain(chain) }, 4);
        assert_eq!(share.free(), 4);
    }

    /// A share is released only into the table it was made of. Turned red by a release that
    /// pushes another table's chunks onto this one's free list.
    #[test]
    fn a_share_of_another_table_is_not_released_into_this_one() {
        let (mut one, mut two) = (Span::zeroed(), Span::zeroed());
        // SAFETY: each span is zero and the test's alone.
        let (mut first, mut second) = unsafe {
            (
                ChunkTable::<1>::over(one.base(), &plan([class(16, 4)])).expect("aligned"),
                ChunkTable::<1>::over(two.base(), &plan([class(16, 4)])).expect("aligned"),
            )
        };
        let share = second.reserve(2).expect("two free");
        assert_eq!(first.release(share), 0);
        assert_eq!((first.free_in(0), second.free_in(0)), (4, 2));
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
        assert_eq!(table.class_of(ChunkId(5)), None);
        assert_eq!(table.chunk_size(large), Some(32));
        assert_eq!(table.take_in(2), None, "no third class");
        assert_eq!(
            ChunkId::from_index(3),
            large,
            "an index read back names its chunk"
        );
        assert_eq!(
            table.place(ChunkId::from_index(5)),
            None,
            "an index of no chunk"
        );
        for id in [first, second, ChunkId(2), large] {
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
        assert!(!table.give(ChunkId(0)), "a class that holds none");
        assert!(!table.give(ChunkId(3)), "no chunk");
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

    /// A chain is taken whole or not at all, of the fewest chunks whose bytes past their links hold
    /// the length, read in order and given back together; an empty length takes one chunk. Turned
    /// red by a chain that takes a part of what it needs, a link that skips a chunk, or a give-back
    /// that leaves one held.
    #[test]
    fn a_chain_is_taken_whole_or_not_at_all_and_given_back_together() {
        let mut span = Span::zeroed();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let mut table =
            unsafe { ChunkTable::over(base, &plan([class(16, 4), class(LINK_BYTES, 1)])) }
                .expect("an aligned span");
        let held = table.take_in(0).expect("a free chunk");
        assert_eq!(
            table.take_chain(0, 3 * 12 + 1),
            None,
            "four needed, three free"
        );
        assert_eq!(table.free_in(0), 3, "nothing taken");
        let head = table.take_chain(0, 2 * 12 + 1).expect("three chunks");
        assert_eq!(table.free_in(0), 0);
        let mut chunks = alloc::vec![head];
        // SAFETY: the chain is held.
        while let Some(next) = unsafe { table.next(*chunks.last().expect("one")) } {
            chunks.push(next);
        }
        assert_eq!(chunks.len(), 3);
        let (after, len) = table.chained(head).expect("a chunk of the chain");
        assert_eq!(len, 12);
        assert_eq!(
            after.as_ptr() as usize - table.place(head).expect("a place").as_ptr() as usize,
            LINK_BYTES
        );
        // SAFETY: the chain is given up whole.
        assert_eq!(unsafe { table.give_chain(head) }, 3);
        assert_eq!(table.free_in(0), 3);
        assert!(table.give(held));
        let one = table.take_chain(0, 0).expect("one chunk");
        // SAFETY: the chain is held.
        assert_eq!(unsafe { table.next(one) }, None);
        // SAFETY: the chain is given up whole.
        assert_eq!(unsafe { table.give_chain(one) }, 1);
        assert_eq!(
            table.take_chain(1, 0),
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
        assert_eq!(table.class_of(ChunkId(3)), Some(1));
        assert_eq!(table.class_of(ChunkId(4)), None, "past the last chunk");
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
        assert_eq!(table.place(ChunkId(2)), Some(large));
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
        let taken: alloc::vec::Vec<usize> = core::iter::from_fn(|| table.take_in(0))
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
            table.class_of(ChunkId(3)),
            None,
            "an index past the last chunk"
        );
        assert_eq!(table.give_place(at), Some(3));
    }
}
