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
//! sums of the classes before it: kept when the table is laid, so a take reads its own class's
//! record and no other, and summed again by a give or a find, which walks the classes anyway.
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
/// where the class lies among its chunks (`Lies`); a table of byte cells keeps there the hold of
/// its free list
/// ([`LentByteCells`](crate::byte_cells::LentByteCells)). Every word of a class of no chunk is
/// zero, so a table of none ([`ChunkTable::none`]) is zeroed memory.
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
/// to `free`; `None`, changing nothing, when none is free. The one body every table of chunks and
/// every table of byte cells takes a chunk by.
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

/// How many chunks of a class laid as in [`pop`] are free, and whether chunk `find` is one of
/// them: a walk of its free list, of at most `count` steps however its links lie.
///
/// # Safety
/// As [`pop`].
#[inline(never)]
pub(crate) unsafe fn walk(
    first: NonNull<u8>,
    size: u32,
    count: u32,
    free: u32,
    find: u32,
) -> (u32, bool) {
    let (mut at, mut free_count, mut found) = (free, 0u32, false);
    while at < count && free_count < count {
        found |= at == find;
        free_count = free_count.wrapping_add(1);
        // SAFETY: `at` is below the count, so the chunk is the class's, and it is free, so its
        // first bytes are its link (the caller's).
        let past = unsafe {
            first
                .as_ptr()
                .add((at as usize).wrapping_mul(size as usize))
                .cast::<u32>()
                .read_unaligned()
        };
        at = at.wrapping_add(1).wrapping_add(past);
    }
    (free_count, found)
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
    /// a plan no table is laid by: a chunk of no link, of a size that is not a whole number of
    /// links or past a `u32`, more chunks than an index names, or more bytes than the address
    /// space holds.
    pub const fn span(classes: &[ChunkClass; N]) -> Option<usize> {
        span_of(classes)
    }

    /// Lay the table over the zeroed span at `base` by `classes`, every chunk free and none
    /// written, where the table is held: a table of many classes is laid in place rather than made
    /// aside and copied in. `false`, leaving a table of no chunk, for a plan [`Self::span`]
    /// refuses or a `base` not aligned to a link.
    ///
    /// # Safety
    /// The [`Self::span`] bytes from `base` are zero, valid for reads and writes, used by
    /// nothing but the table and the chunks it hands out, and stay so while the table or a chunk
    /// it handed out lives. The table holds no chunk handed out.
    pub unsafe fn lay(&mut self, base: NonNull<u8>, classes: &[ChunkClass; N]) -> bool {
        let aligned = (base.as_ptr() as usize) % LINK_BYTES == 0;
        match lay(&mut self.classes, classes, aligned) {
            Some(bytes) => {
                self.base = base;
                self.bytes = bytes;
                true
            }
            None => {
                self.base = NonNull::dangling();
                self.bytes = 0;
                false
            }
        }
    }

    /// [`Self::lay`] over a span whose bytes may be anything: the link of each chunk is written
    /// as a zeroed span holds it, one word in each chunk and nothing else.
    ///
    /// # Safety
    /// As [`Self::lay`], but for the bytes being zero.
    pub unsafe fn lay_dirty(&mut self, base: NonNull<u8>, classes: &[ChunkClass; N]) -> bool {
        // SAFETY: the caller's, but for the zeroes, which are written below before any take.
        let laid = unsafe { self.lay(base, classes) };
        if laid {
            clear_links(self.base, &self.classes);
        }
        laid
    }

    /// The table of `classes` over the zeroed span at `base`, made aside ([`Self::lay`]);
    /// `None` where that refuses.
    ///
    /// # Safety
    /// As [`Self::lay`].
    pub unsafe fn over(base: NonNull<u8>, classes: &[ChunkClass; N]) -> Option<Self> {
        let mut table = Self::none();
        // SAFETY: the caller's.
        unsafe { table.lay(base, classes) }.then_some(table)
    }

    /// The table of `classes` over the span at `base` of any bytes, made aside
    /// ([`Self::lay_dirty`]); `None` where that refuses.
    ///
    /// # Safety
    /// As [`Self::lay_dirty`].
    pub unsafe fn over_dirty(base: NonNull<u8>, classes: &[ChunkClass; N]) -> Option<Self> {
        let mut table = Self::none();
        // SAFETY: the caller's.
        unsafe { table.lay_dirty(base, classes) }.then_some(table)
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

/// [`ChunkTable::span`] over a plan of any length.
const fn span_of(classes: &[ChunkClass]) -> Option<usize> {
    let mut total: usize = 0;
    let mut chunks: usize = 0;
    let mut rest: &[ChunkClass] = classes;
    while let [class, tail @ ..] = rest {
        let Some((bytes, all)) = add_class(class, total, chunks) else {
            return None;
        };
        total = bytes;
        chunks = all;
        rest = tail;
    }
    Some(total)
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

/// [`ChunkTable::lay`]'s classes, laid by `plan` of as many; the span's bytes, or `None`, every
/// class left of no chunk, for a plan [`span_of`] refuses or a span not `aligned` to a link. One body for every table, a class
/// checked and written in the same step, so the plan is read once.
#[inline(never)]
fn lay(classes: &mut [Laid], plan: &[ChunkClass], aligned: bool) -> Option<usize> {
    if !aligned || plan.len() != classes.len() {
        clear(classes);
        return None;
    }
    let (mut total, mut chunks) = (0usize, 0usize);
    for (laid, class) in classes.iter_mut().zip(plan) {
        // `add_class` holds the size, the count and the chunks before the class below a `u32`'s
        // end.
        *laid = match add_class(class, total, chunks) {
            Some(after) => {
                let word = Lies {
                    held: 0,
                    first: chunks as u32,
                    start: total,
                };
                (total, chunks) = after;
                Laid {
                    size: class.size as u32,
                    count: class.count as u32,
                    free: 0,
                    word,
                }
            }
            None => {
                clear(classes);
                return None;
            }
        };
    }
    Some(total)
}

/// Every class of `classes` made a class of no chunk, [`Laid::NONE`]: one write of zeroes, where a
/// fill writes record by record around the gap a record of a `usize` word leaves.
fn clear(classes: &mut [Laid]) {
    // SAFETY: the records are the slice's, and every field of one is an integer, so a record of
    // zeroes is [`Laid::NONE`].
    unsafe { core::ptr::write_bytes(classes.as_mut_ptr(), 0, classes.len()) };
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
/// place that is no chunk's start.
fn find(base: NonNull<u8>, bytes: usize, classes: &[Laid], place: NonNull<u8>) -> Option<Found> {
    let offset = (place.as_ptr() as usize).checked_sub(base.as_ptr() as usize)?;
    if offset >= bytes {
        return None;
    }
    let (mut start, mut first) = (0usize, 0u32);
    for (class, laid) in classes.iter().enumerate() {
        let within = offset.wrapping_sub(start);
        if offset >= start && within < laid.bytes() {
            let size = laid.size as usize;
            let at = within.checked_div(size)?;
            return (at.wrapping_mul(size) == within).then_some(Found {
                id: first.wrapping_add(at as u32),
                class,
                at: at as u32,
                start,
            });
        }
        start = start.wrapping_add(laid.bytes());
        first = first.wrapping_add(laid.count);
    }
    None
}

/// A free chunk of class `class`, its index and its first byte; `None` when the class has
/// none free, or past the classes. One body for every table.
#[inline(never)]
fn take(base: NonNull<u8>, classes: &mut [Laid], class: usize) -> Option<(u32, NonNull<u8>)> {
    let laid = classes.get_mut(class)?;
    let first = chunk_at(base, laid.word.start, laid, 0);
    // SAFETY: the class's chunks lie from `first`, each at least a link (`span_of`), and the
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
        let table = unsafe { ChunkTable::over(base, &[class(16, 3), class(32, 2)]) };
        assert_eq!(table.map(|table| table.bytes()), Some(112));
        assert!(span.0.iter().all(|&word| word == DIRTY));
        // SAFETY: as above; the place is one byte in.
        let off = unsafe { NonNull::new_unchecked(base.as_ptr().add(1)) };
        // SAFETY: refused before it is laid.
        assert!(unsafe { ChunkTable::over(off, &[class(16, 1)]) }.is_none());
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
        let mut table = unsafe { ChunkTable::over(base, &[class(16, 3), class(32, 2)]) }
            .expect("a plan of whole links");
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
        let mut table = unsafe { ChunkTable::over(base, &[class(16, 2), class(0x20, 1)]) }
            .expect("a plan of whole links");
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
                &[class(64, 1), class(16, 0), class(32, 2), class(24, 1)],
            )
        }
        .expect("a plan of whole links");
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
        let mut table = unsafe { ChunkTable::over(base, &[class(16, 4), class(LINK_BYTES, 1)]) }
            .expect("a plan of whole links");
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
    /// not aligned to a link, or by a plan no span holds, is left a table of no chunk, and one
    /// laid again replaces what it held. Turned red by a refused lay that keeps a class.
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
        assert!(unsafe { table.lay(base, &[class(16, 3), class(32, 2)]) });
        assert_eq!(
            (table.bytes(), table.free_in(0), table.free_in(1)),
            (112, 3, 2)
        );
        // SAFETY: as above; the place is one byte in.
        let off = unsafe { NonNull::new_unchecked(base.as_ptr().add(1)) };
        // SAFETY: refused before it is laid.
        assert!(!unsafe { table.lay(off, &[class(16, 3), class(32, 2)]) });
        assert_eq!(
            (table.bytes(), table.free_in(0), table.free_in(1)),
            (0, 0, 0)
        );
        // SAFETY: as above.
        assert!(unsafe { table.lay(base, &[class(16, 1), class(32, 1)]) });
        // SAFETY: refused before it is laid.
        assert!(!unsafe { table.lay(base, &[class(6, 1), class(32, 1)]) });
        assert_eq!(
            (table.bytes(), table.capacity(0), table.capacity(1)),
            (0, 0, 0)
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
        let mut table = unsafe { ChunkTable::over(base, &[class(16, 2), class(32, 1)]) }
            .expect("a plan of whole links");
        assert_eq!(table.take_in(1).map(ChunkId::index), Some(2));
        // SAFETY: as above; the chunk taken is given up with the table laid before.
        assert!(unsafe { table.lay(base, &[class(32, 1), class(16, 3)]) });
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
        let mut table = unsafe { ChunkTable::over(base, &[class(16, 2), class(32, 2)]) }
            .expect("a plan of whole links");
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
        let mut table = unsafe { ChunkTable::over_dirty(base, &[class(16, 3), class(32, 1)]) }
            .expect("a plan of whole links");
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
                &[
                    class(0, 0),
                    class(16, 2),
                    class(0, 0),
                    class(32, 1),
                    class(16, 0),
                ],
            )
        }
        .expect("a plan of whole links");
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
