// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A table of fixed chunks laid over one span of memory: the one form every pool of fixed blocks
//! takes, whether the span is the process's pools, a session's arena or bytes a program lent.
//!
//! The span holds the chunks and nothing else. Its chunks fall into classes, each of chunks of
//! one size and a count of them, laid one class after another in the order the plan lists them,
//! each class's chunks one after another. What the table knows of a class (where it starts, its
//! free chunks, how many are held) is kept in the table's value, not in the span: a span of the
//! classes' chunks is exactly the sum of their bytes ([`ChunkTable::span`]).
//!
//! # Free chunks and chains
//!
//! The first [`LINK_BYTES`] of a chunk hold the index of another chunk. While the chunk is free
//! they link it to the next free chunk of its class, so a take and a give are one step each and
//! the free chunks need no list beside them; a chunk never handed out is not on that list and
//! is never written, so laying a table writes nothing into its span. While the chunk is held in a
//! chain ([`ChunkTable::take_chain`]) the same bytes link it to the next chunk of its chain, and
//! what the chain holds lies after them. A chunk taken alone ([`ChunkTable::take_in`]) is its
//! holder's whole: the link is written again when it is given back.
//!
//! A table is reached by one holder at a time (`&mut`): a table several threads take from is
//! held behind its owner's lock.

use core::ptr::NonNull;

/// The bytes at the start of a chunk that link it to another: a chunk's index, a `u32`, aligned
/// as one. A chunk's size and the span's start are multiples of it.
pub const LINK_BYTES: usize = core::mem::size_of::<u32>();

/// The link that names no chunk: the end of a free list and of a chain.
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
    /// The bytes of each chunk: a multiple of [`LINK_BYTES`], at least one link.
    pub size: usize,
    /// How many chunks the class has; zero is a class of none.
    pub count: usize,
}

/// What the table keeps of a class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Laid {
    /// Where its chunks start, in bytes from the span's start.
    start: usize,
    size: usize,
    /// The index of its first chunk among the table's.
    first: u32,
    count: u32,
    /// Its chunks below this one have been handed out at least once; those from it never were.
    fresh: u32,
    /// How many of its chunks are held now.
    held: u32,
    /// Its first free chunk that was handed out before, by its place in the class, or [`END`].
    free: u32,
}

impl Laid {
    /// A class of no chunk.
    const NONE: Self = Self {
        start: 0,
        size: 0,
        first: 0,
        count: 0,
        fresh: 0,
        held: 0,
        free: END,
    };
}

/// A table of chunks of `N` classes over a span of memory. A value of a few words per class:
/// the span is the memory's owner's, which lends it for as long as the table and every chunk
/// taken from it live.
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
    /// a plan no table is laid by: a chunk of no link or of a size that is not a whole number of
    /// links, more chunks than an index names, or more bytes than the address space holds.
    pub const fn span(classes: &[ChunkClass; N]) -> Option<usize> {
        let mut total: usize = 0;
        let mut chunks: usize = 0;
        let mut rest: &[ChunkClass] = classes;
        while let [class, tail @ ..] = rest {
            if class.count != 0 && (class.size < LINK_BYTES || class.size % LINK_BYTES != 0) {
                return None;
            }
            let Some(bytes) = class.size.checked_mul(class.count) else {
                return None;
            };
            let Some(sum) = total.checked_add(bytes) else {
                return None;
            };
            let Some(all) = chunks.checked_add(class.count) else {
                return None;
            };
            if all >= END as usize {
                return None;
            }
            total = sum;
            chunks = all;
            rest = tail;
        }
        Some(total)
    }

    /// The table of `classes` over the span at `base`, every chunk free and none written; `None`
    /// for a plan [`Self::span`] refuses, or a `base` not aligned to a link.
    ///
    /// # Safety
    /// The [`Self::span`] bytes from `base` are valid for reads and writes, used by nothing but
    /// the table and the chunks it hands out, and stay so while the table or a chunk it handed out
    /// lives.
    pub unsafe fn over(base: NonNull<u8>, classes: &[ChunkClass; N]) -> Option<Self> {
        let bytes = Self::span(classes)?;
        if (base.as_ptr() as usize) % LINK_BYTES != 0 {
            return None;
        }
        let mut table = Self {
            base,
            bytes,
            classes: [Laid::NONE; N],
        };
        let mut start: usize = 0;
        let mut first: u32 = 0;
        for (laid, class) in table.classes.iter_mut().zip(classes) {
            // `Self::span` held every sum below the index's end and the address space.
            let count = class.count as u32;
            *laid = Laid {
                start,
                size: class.size,
                first,
                count,
                ..Laid::NONE
            };
            start = start.wrapping_add(class.size.wrapping_mul(class.count));
            first = first.wrapping_add(count);
        }
        Some(table)
    }

    /// The bytes of the table's span.
    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    /// The bytes of a chunk of class `class`; 0 past the classes.
    pub fn size(&self, class: usize) -> usize {
        self.classes.get(class).map_or(0, |laid| laid.size)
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
            .map_or(0, |laid| laid.count.wrapping_sub(laid.held) as usize)
    }

    /// The smallest class whose chunks hold `bytes` and that has any chunk, free or held; `None`
    /// when none does. What a holder asks once, when it is made, for the class it takes from.
    pub fn class_for(&self, bytes: usize) -> Option<usize> {
        class_for(&self.classes, bytes)
    }

    /// A free chunk of class `class`, held until it is given back ([`Self::give`]); `None` when
    /// the class has none free, or past the classes.
    pub fn take_in(&mut self, class: usize) -> Option<ChunkId> {
        take_in(self.base, &mut self.classes, class)
    }

    /// Give back `id`, a chunk this table handed out and its holder holds: `false`, changing
    /// nothing, for an index of no chunk of the table or of one never handed out.
    pub fn give(&mut self, id: ChunkId) -> bool {
        give(self.base, &mut self.classes, id)
    }

    /// The chunk whose first byte is `place`; `None` for a place that is no chunk's start.
    pub fn id_of(&self, place: NonNull<u8>) -> Option<ChunkId> {
        id_of(self.base, self.bytes, &self.classes, place)
    }

    /// The first byte of chunk `id`, of [`Self::chunk_size`] bytes.
    pub fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        place(self.base, &self.classes, id).map(|(at, _)| at)
    }

    /// The class chunk `id` is of; `None` for an index of no chunk.
    pub fn class_of(&self, id: ChunkId) -> Option<usize> {
        locate(&self.classes, id).map(|(class, _)| class)
    }

    /// The bytes of chunk `id`; `None` for an index of no chunk.
    pub fn chunk_size(&self, id: ChunkId) -> Option<usize> {
        place(self.base, &self.classes, id).map(|(_, size)| size)
    }

    /// A chain of chunks of class `class` that holds `bytes` after the link of each, the least
    /// number of them and one at least, taken whole or not at all: `None`, taking nothing, when
    /// the class has fewer free. Its first chunk names it; its chunks are read in order by
    /// [`Self::next`] and given back together by [`Self::give_chain`].
    pub fn take_chain(&mut self, class: usize, bytes: usize) -> Option<ChunkId> {
        take_chain(self.base, &mut self.classes, class, bytes)
    }

    /// The chunk after `id` in its chain; `None` at its end.
    ///
    /// # Safety
    /// `id` is a chunk of a chain this table handed out, which its holder holds.
    pub unsafe fn next(&self, id: ChunkId) -> Option<ChunkId> {
        let (at, _) = place(self.base, &self.classes, id)?;
        // SAFETY: the caller's: a chunk of a chain holds its link at its start.
        let link = unsafe { at.cast::<u32>().as_ptr().read() };
        (link != END).then_some(ChunkId(link))
    }

    /// The bytes of chunk `id` of a chain that follow its link: where what the chain holds lies.
    pub fn chained(&self, id: ChunkId) -> Option<(NonNull<u8>, usize)> {
        let (at, size) = place(self.base, &self.classes, id)?;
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
        unsafe { give_chain(self.base, &mut self.classes, head) }
    }
}

/// [`ChunkTable::class_for`] over the classes as laid: one body for every table.
#[inline(never)]
fn class_for(classes: &[Laid], bytes: usize) -> Option<usize> {
    let mut found: Option<(usize, usize)> = None;
    for (at, laid) in classes.iter().enumerate() {
        if laid.count == 0 || laid.size < bytes {
            continue;
        }
        if found.is_none_or(|(_, size)| laid.size < size) {
            found = Some((at, laid.size));
        }
    }
    found.map(|(at, _)| at)
}

/// The first byte of chunk `at` of `laid`, below its count.
fn chunk_at(base: NonNull<u8>, laid: &Laid, at: u32) -> NonNull<u8> {
    let offset = laid
        .start
        .wrapping_add((at as usize).wrapping_mul(laid.size));
    // SAFETY: `at` is below the class's count, so the chunk lies in the span.
    unsafe { NonNull::new_unchecked(base.as_ptr().add(offset)) }
}

/// [`ChunkTable::take_in`]: one body for every table.
#[inline(never)]
fn take_in(base: NonNull<u8>, classes: &mut [Laid], class: usize) -> Option<ChunkId> {
    let laid = classes.get_mut(class)?;
    let at = if laid.free != END {
        let at = laid.free;
        // SAFETY: a free chunk handed out before holds the link to the next free one.
        laid.free = unsafe { chunk_at(base, laid, at).cast::<u32>().as_ptr().read() };
        at
    } else if laid.fresh < laid.count {
        let at = laid.fresh;
        laid.fresh = at.wrapping_add(1);
        at
    } else {
        return None;
    };
    laid.held = laid.held.wrapping_add(1);
    Some(ChunkId(laid.first.wrapping_add(at)))
}

/// The class of chunk `id` and its place in it; `None` for an index of no chunk.
fn locate(classes: &[Laid], id: ChunkId) -> Option<(usize, u32)> {
    classes.iter().enumerate().find_map(|(class, laid)| {
        let at = id.0.checked_sub(laid.first)?;
        (at < laid.count).then_some((class, at))
    })
}

/// [`ChunkTable::give`]: one body for every table.
#[inline(never)]
fn give(base: NonNull<u8>, classes: &mut [Laid], id: ChunkId) -> bool {
    let Some((class, at)) = locate(classes, id) else {
        return false;
    };
    let Some(laid) = classes.get_mut(class) else {
        return false;
    };
    if at >= laid.fresh || laid.held == 0 {
        return false;
    }
    // SAFETY: the chunk was handed out and its holder gives it up, so its first bytes are free to
    // hold the link.
    unsafe {
        chunk_at(base, laid, at)
            .cast::<u32>()
            .as_ptr()
            .write(laid.free)
    };
    laid.free = at;
    laid.held = laid.held.wrapping_sub(1);
    true
}

/// [`ChunkTable::id_of`]: one body for every table.
#[inline(never)]
fn id_of(base: NonNull<u8>, bytes: usize, classes: &[Laid], place: NonNull<u8>) -> Option<ChunkId> {
    let offset = (place.as_ptr() as usize).checked_sub(base.as_ptr() as usize)?;
    if offset >= bytes {
        return None;
    }
    classes.iter().find_map(|laid| {
        let within = offset.checked_sub(laid.start)?;
        let at = within.checked_div(laid.size)?;
        (at < laid.count as usize && within % laid.size == 0)
            .then(|| ChunkId(laid.first.wrapping_add(at as u32)))
    })
}

/// The first byte of chunk `id` and its bytes.
fn place(base: NonNull<u8>, classes: &[Laid], id: ChunkId) -> Option<(NonNull<u8>, usize)> {
    let (class, at) = locate(classes, id)?;
    let laid = classes.get(class)?;
    Some((chunk_at(base, laid, at), laid.size))
}

/// [`ChunkTable::take_chain`]: one body for every table.
#[inline(never)]
fn take_chain(
    base: NonNull<u8>,
    classes: &mut [Laid],
    class: usize,
    bytes: usize,
) -> Option<ChunkId> {
    let laid = classes.get(class)?;
    let each = laid.size.checked_sub(LINK_BYTES).filter(|each| *each > 0)?;
    let needed = bytes.div_ceil(each).max(1);
    if needed > laid.count.wrapping_sub(laid.held) as usize {
        return None;
    }
    let head = take_in(base, classes, class)?;
    let mut tail = head;
    for _ in 1..needed {
        // Counted free above, so every take finds one.
        let next = take_in(base, classes, class)?;
        link(base, classes, tail, next.0);
        tail = next;
    }
    link(base, classes, tail, END);
    Some(head)
}

/// Write `to` as the link of chunk `id`.
fn link(base: NonNull<u8>, classes: &[Laid], id: ChunkId, to: u32) {
    if let Some((at, _)) = place(base, classes, id) {
        // SAFETY: the chunk is held in the chain being written, whose link is its first bytes.
        unsafe { at.cast::<u32>().as_ptr().write(to) };
    }
}

/// [`ChunkTable::give_chain`]: one body for every table.
///
/// # Safety
/// As [`ChunkTable::give_chain`].
#[inline(never)]
unsafe fn give_chain(base: NonNull<u8>, classes: &mut [Laid], head: ChunkId) -> usize {
    let mut given: usize = 0;
    let mut at = Some(head);
    while let Some(id) = at {
        // The link is read before the give writes the free list's over it.
        at = place(base, classes, id).and_then(|(place, _)| {
            // SAFETY: the caller's: every chunk of the chain holds its link.
            let link = unsafe { place.cast::<u32>().as_ptr().read() };
            (link != END).then_some(ChunkId(link))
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

    /// Memory aligned to a link, filled with a pattern no table writes.
    struct Span([u32; 64]);

    impl Span {
        fn new() -> Self {
            Self([0xA5A5_A5A5; 64])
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
        let mut span = Span::new();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let table = unsafe { ChunkTable::over(base, &[class(16, 3), class(32, 2)]) };
        assert_eq!(table.map(|table| table.bytes()), Some(112));
        assert!(span.0.iter().all(|&word| word == 0xA5A5_A5A5));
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
        let mut span = Span::new();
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

    /// A give-back of a chunk never handed out or of no chunk changes nothing, and a chunk is
    /// found by its first byte alone. Turned red by a free list that takes in a chunk that was
    /// never handed out, or a place inside a chunk read as its start.
    #[test]
    fn only_a_chunk_handed_out_goes_back_and_only_its_start_names_it() {
        let mut span = Span::new();
        let base = span.base();
        // SAFETY: the array is aligned, holds the span and is used by nothing else.
        let mut table = unsafe { ChunkTable::over(base, &[class(16, 2), class(0x20, 1)]) }
            .expect("a plan of whole links");
        assert!(!table.give(ChunkId(0)), "never handed out");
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
        let mut span = Span::new();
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
        let mut span = Span::new();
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
}
