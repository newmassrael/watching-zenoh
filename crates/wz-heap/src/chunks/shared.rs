// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A class of chunks several threads take from and give back to at once, with no lock
//! ([`SharedChunks`]): the free list of a [`ChunkPool`](super::ChunkPool), its head a word of the
//! first free chunk and a tag swapped whole, so a take or a give is a load and a compare-and-swap.
//! A class one thread alone drives is a `ChunkPool`'s, whose links lie in its chunks.
//!
//! # Where the words lie
//!
//! The span starts with the class's record: the head, the count of chunks held, the size and the
//! count of the chunks and where the first one lies. The link of each chunk follows, one
//! `AtomicU32` a chunk, and the chunks after them. The links lie beside the chunks and not in
//! them: a take that read the head may read the link of a chunk another thread took a moment
//! before and is writing, and a link in the chunk would be read while its holder writes it with
//! no atomic, which the memory model leaves undefined however the swap then ends. Beside the
//! chunk, the link is a word no holder writes. A link holds what a [`ChunkPool`]'s does
//! (`next_of`), so the zeros of a span are every chunk free in order and the record's own zeros
//! a head at the first chunk with none held: a span laid over zeroed memory writes its shape alone.
//!
//! # The orders
//!
//! A give stores the chunk's link with no order and swaps the head to the chunk with `Release`:
//! its holder's writes to the chunk, and the link, come before the head that names the chunk. A
//! take loads the head with `Acquire`, reads the link of the chunk it names with no order, and
//! swaps the head to that link with `Acquire` on success and on failure: the swap reads from the
//! head the chunk's last give wrote, so the chunk's bytes are the new holder's after its last
//! holder's writes, and the link read before it is the one that give stored or a later one. A link
//! read later than the head it follows is a newer give's, and the swap then fails on the tag. The
//! count of chunks held orders nothing: it is read for reports.
//!
//! # The tag
//!
//! Every swap of the head adds one to its tag. A take that read the head at chunk `k` and the link
//! of `k` fails its swap when other threads took `k`, took the chunk after it and gave `k` back
//! meanwhile: the head names `k` again with another link, and another tag. A stale swap succeeds
//! only where the head moved a multiple of the tag's range between a take's load and its swap.
//!
//! The head is the widest word the target swaps whole ([`NativeHead`]). Where that is 64 bits,
//! the chunk and the tag are 32 bits each, and the range is 2^32 swaps. Where it is 32 bits (a
//! Cortex-M core, whose RTOS threads take from one class at once), they are 16 bits each: a class
//! of that head has at most 65,535 chunks ([`HeadWord::MOST`]), and a stale swap succeeds where
//! a take is held between its load and its swap, by a preemption, while the other threads swap
//! the head a multiple of 65,536 times and leave it naming the chunk the take read. A take's
//! window is a handful of instructions; the threads that preempt it would make 65,536 takes and
//! gives of one class in one preemption.

use core::fmt;
use core::marker::PhantomData;
use core::ptr::NonNull;

use super::{next_of, past_of, ChunkId, LINK_BYTES};
#[cfg(target_has_atomic = "64")]
use crate::atomic::AtomicU64;
use crate::atomic::{AtomicU32, Ordering};

mod sealed {
    pub trait Sealed {}
}

/// The word a class's head is kept in, swapped whole: the first free chunk in its low half and a
/// tag in its high half. Sealed: its forms are the two below.
pub trait HeadWord: sealed::Sealed + Sized {
    /// The value the word holds.
    type Word: Copy;
    /// The most chunks a class of this head has: each place, and the place past the last that
    /// names none, fit the chunk's half.
    const MOST: u32;
    /// The head of a class laid with every chunk free, its tag zero.
    #[doc(hidden)]
    fn zero() -> Self;
    #[doc(hidden)]
    fn read(&self, order: Ordering) -> Self::Word;
    /// The chunk `word` names.
    #[doc(hidden)]
    fn named(word: Self::Word) -> u32;
    /// Swap the head from `seen` to chunk `at` with the tag after `seen`'s; the head now on a
    /// failure.
    #[doc(hidden)]
    fn swap_to(
        &self,
        seen: Self::Word,
        at: u32,
        success: Ordering,
        failure: Ordering,
    ) -> Result<(), Self::Word>;
}

#[cfg(target_has_atomic = "64")]
impl sealed::Sealed for AtomicU64 {}

/// The chunk in the low 32 bits, the tag in the high 32.
#[cfg(target_has_atomic = "64")]
impl HeadWord for AtomicU64 {
    type Word = u64;
    const MOST: u32 = u32::MAX - 1;

    fn zero() -> Self {
        Self::new(0)
    }

    fn read(&self, order: Ordering) -> u64 {
        self.load(order)
    }

    fn named(word: u64) -> u32 {
        word as u32
    }

    fn swap_to(&self, seen: u64, at: u32, success: Ordering, failure: Ordering) -> Result<(), u64> {
        let tag = u64::from(((seen >> 32) as u32).wrapping_add(1));
        self.compare_exchange_weak(seen, (tag << 32) | u64::from(at), success, failure)
            .map(drop)
    }
}

/// The bits of each half of a 32-bit head.
const HALF: u32 = 16;

impl sealed::Sealed for AtomicU32 {}

/// The chunk in the low 16 bits, the tag in the high 16.
impl HeadWord for AtomicU32 {
    type Word = u32;
    const MOST: u32 = (1 << HALF) - 1;

    fn zero() -> Self {
        Self::new(0)
    }

    fn read(&self, order: Ordering) -> u32 {
        self.load(order)
    }

    fn named(word: u32) -> u32 {
        word & <Self as HeadWord>::MOST
    }

    fn swap_to(&self, seen: u32, at: u32, success: Ordering, failure: Ordering) -> Result<(), u32> {
        // The tag's carry past its half leaves the word, so it wraps in the half.
        let tag = (seen >> HALF).wrapping_add(1) << HALF;
        self.compare_exchange_weak(seen, tag | at, success, failure)
            .map(drop)
    }
}

// Every place and the place past the last fit the chunk's half, which the tag's swap leaves alone.
const _: () = assert!(<AtomicU32 as HeadWord>::MOST < 1 << HALF);

/// The head of a class on this target: the widest word it swaps whole.
#[cfg(target_has_atomic = "64")]
pub type NativeHead = AtomicU64;
/// The head of a class on this target: the widest word it swaps whole.
#[cfg(not(target_has_atomic = "64"))]
pub type NativeHead = AtomicU32;

/// What a class of shared chunks keeps at the head of its span. Its zeros are a head at the first
/// chunk, its tag zero, and none held.
#[repr(C)]
struct Record<H> {
    /// The first free chunk, by its place in the class, the count or past it when none is; and
    /// the tag ([`HeadWord`]).
    head: H,
    held: AtomicU32,
    size: u32,
    count: u32,
    /// How many bytes past the record the first chunk lies.
    first_at: u32,
}

/// A class of chunks of one size laid over a span with their record and their links: a handle of
/// one word, copied by every holder, which reaches the span the class lies in. The span's owner
/// lends it for as long as the class and every chunk taken from it live.
pub struct SharedChunks<H: HeadWord = NativeHead> {
    record: NonNull<u8>,
    head: PhantomData<fn() -> H>,
}

impl<H: HeadWord> Clone for SharedChunks<H> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<H: HeadWord> Copy for SharedChunks<H> {}

impl<H: HeadWord> fmt::Debug for SharedChunks<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedChunks")
            .field("record", &self.record)
            .finish()
    }
}

// SAFETY: the class is reached through its record's atomics alone, and a chunk by the one holder
// that took it, so a handle may move to and be shared by any thread, as the span is.
unsafe impl<H: HeadWord> Send for SharedChunks<H> {}
// SAFETY: as `Send`.
unsafe impl<H: HeadWord> Sync for SharedChunks<H> {}

impl<H: HeadWord> SharedChunks<H> {
    /// The bytes of the record.
    const RECORD: usize = {
        let bytes = core::mem::size_of::<Record<H>>();
        assert!(bytes.is_multiple_of(LINK_BYTES));
        bytes
    };

    /// The bytes past the record where the first chunk lies, for `count` chunks aligned to
    /// `align`; `None` past a `u32`.
    const fn first_at(count: usize, align: usize) -> Option<usize> {
        let Some(links) = count.checked_mul(LINK_BYTES) else {
            return None;
        };
        let Some(end) = Self::RECORD.checked_add(links) else {
            return None;
        };
        let Some(at) = end.checked_next_multiple_of(align) else {
            return None;
        };
        if at > u32::MAX as usize {
            return None;
        }
        Some(at - Self::RECORD)
    }

    /// The bytes of a span of `count` chunks of `size` bytes each, each aligned to `align`, with
    /// their record and their links: `None` for a size that is not a multiple of `align` and of a
    /// link, an alignment that is not a power of two, more chunks than the head names
    /// ([`HeadWord::MOST`]), or a span past the address space.
    pub const fn span(size: usize, count: usize, align: usize) -> Option<usize> {
        if !align.is_power_of_two()
            || size == 0
            || !size.is_multiple_of(align)
            || !size.is_multiple_of(LINK_BYTES)
            || size > u32::MAX as usize
            || count > H::MOST as usize
        {
            return None;
        }
        let Some(first) = Self::first_at(count, align) else {
            return None;
        };
        let Some(chunks) = size.checked_mul(count) else {
            return None;
        };
        let Some(after) = Self::RECORD.checked_add(first) else {
            return None;
        };
        after.checked_add(chunks)
    }

    /// The alignment a span of chunks aligned to `align` starts on: the record's or theirs.
    pub const fn span_align(align: usize) -> usize {
        let record = core::mem::align_of::<Record<H>>();
        if align > record {
            align
        } else {
            record
        }
    }

    /// The class of `count` chunks of `size` bytes, aligned to `align`, over the span at `base`,
    /// every chunk free; `None` for a shape [`Self::span`] refuses or a `base` not on
    /// [`Self::span_align`]. Over a span said `zeroed` only the class's shape is written; over
    /// any other its head, its count and every link too.
    ///
    /// # Safety
    /// The span's [`Self::span`] bytes from `base` are writable, zero where `zeroed` says, and
    /// used by nothing else while the class or a chunk of it lives; no other class is laid over
    /// them meanwhile.
    pub unsafe fn lay(
        base: NonNull<u8>,
        size: usize,
        count: usize,
        align: usize,
        zeroed: bool,
    ) -> Option<Self> {
        Self::span(size, count, align)?;
        let first_at = Self::first_at(count, align)?;
        if !(base.as_ptr() as usize).is_multiple_of(Self::span_align(align)) {
            return None;
        }
        let record = base.cast::<Record<H>>().as_ptr();
        // SAFETY: the caller's: the record's bytes are the span's first and its alone; the shape
        // is checked to fit a `u32` each (`Self::span`).
        unsafe {
            if !zeroed {
                core::ptr::addr_of_mut!((*record).head).write(H::zero());
                core::ptr::addr_of_mut!((*record).held).write(AtomicU32::new(0));
                base.as_ptr()
                    .add(Self::RECORD)
                    .write_bytes(0, count.wrapping_mul(LINK_BYTES));
            }
            core::ptr::addr_of_mut!((*record).size).write(size as u32);
            core::ptr::addr_of_mut!((*record).count).write(count as u32);
            core::ptr::addr_of_mut!((*record).first_at).write(first_at as u32);
        }
        Some(Self {
            record: base,
            head: PhantomData,
        })
    }

    fn record(&self) -> &Record<H> {
        // SAFETY: the record was laid at the span's start, which outlives every handle.
        unsafe { self.record.cast::<Record<H>>().as_ref() }
    }

    /// The bytes of each chunk.
    pub fn size(&self) -> usize {
        self.record().size as usize
    }

    /// How many chunks the class has.
    pub fn capacity(&self) -> usize {
        self.record().count as usize
    }

    /// How many chunks are held now: a reading for reports, which a take or a give on another
    /// thread may have moved by the time it is read.
    pub fn held(&self) -> usize {
        self.record().held.load(Ordering::Relaxed) as usize
    }

    /// The link of chunk `at`, below the count.
    fn link(&self, at: u32) -> &AtomicU32 {
        // SAFETY: the links follow the record, one for each chunk, and `at` is below the count;
        // an `AtomicU32` is a `u32`, aligned as one.
        unsafe {
            &*self
                .record
                .as_ptr()
                .add(Self::RECORD)
                .cast::<AtomicU32>()
                .add(at as usize)
        }
    }

    /// The first byte of chunk `at`, below the count.
    fn chunk(&self, at: u32) -> NonNull<u8> {
        let record = self.record();
        // SAFETY: the chunks follow the links, `first_at` past the record, and `at` is below the
        // count, so the chunk lies in the span.
        unsafe {
            NonNull::new_unchecked(
                self.record.as_ptr().add(
                    Self::RECORD
                        .wrapping_add(record.first_at as usize)
                        .wrapping_add((at as usize).wrapping_mul(record.size as usize)),
                ),
            )
        }
    }

    /// A free chunk, by its place in the class, and its first byte, held until it is given back;
    /// `None`, changing nothing, when none is free. The one body every take of a shared class is.
    #[inline(never)]
    fn take_at(&self) -> Option<(u32, NonNull<u8>)> {
        let record = self.record();
        let mut seen = record.head.read(Ordering::Acquire);
        loop {
            let at = H::named(seen);
            if at >= record.count {
                return None;
            }
            let next = next_of(at, self.link(at).load(Ordering::Relaxed));
            match record
                .head
                .swap_to(seen, next, Ordering::Acquire, Ordering::Acquire)
            {
                Ok(_) => {
                    record.held.fetch_add(1, Ordering::Relaxed);
                    return Some((at, self.chunk(at)));
                }
                Err(now) => seen = now,
            }
        }
    }

    /// Put chunk `at`, which its holder gives up, at the head of the free list; `false`, changing
    /// nothing, for a place of no chunk or a class that holds none. The one body every give of a
    /// shared class is.
    #[inline(never)]
    fn give_at(&self, at: u32) -> bool {
        let record = self.record();
        if at >= record.count || record.held.load(Ordering::Relaxed) == 0 {
            return false;
        }
        let mut seen = record.head.read(Ordering::Relaxed);
        loop {
            self.link(at)
                .store(past_of(at, H::named(seen)), Ordering::Relaxed);
            match record
                .head
                .swap_to(seen, at, Ordering::Release, Ordering::Relaxed)
            {
                Ok(_) => {
                    record.held.fetch_sub(1, Ordering::Relaxed);
                    return true;
                }
                Err(now) => seen = now,
            }
        }
    }

    /// A free chunk, held until it is given back ([`Self::give`]); `None` when none is free.
    pub fn take(&self) -> Option<ChunkId> {
        ChunkId::linked(self.take_at()?.0)
    }

    /// A free chunk's first byte, held until it is given back ([`Self::give_place`]); `None` when
    /// none is free.
    pub fn take_place(&self) -> Option<NonNull<u8>> {
        self.take_at().map(|(_, chunk)| chunk)
    }

    /// Give back `id`, a chunk this class handed out and its holder gives up with this call:
    /// `false`, changing nothing, for an index of no chunk or a class that holds none.
    pub fn give(&self, id: ChunkId) -> bool {
        self.give_at(id.at())
    }

    /// Give back the chunk whose first byte is `place`; `false`, changing nothing, for a place
    /// that is no chunk's start of this class.
    pub fn give_place(&self, place: NonNull<u8>) -> bool {
        self.id_of(place).is_some_and(|id| self.give(id))
    }

    /// The first byte of chunk `id`, of [`Self::size`] bytes; `None` for an index of no chunk.
    pub fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        (id.at() < self.record().count).then(|| self.chunk(id.at()))
    }

    /// The chunk whose first byte is `place`; `None` for a place that is no chunk's start.
    pub fn id_of(&self, place: NonNull<u8>) -> Option<ChunkId> {
        let record = self.record();
        let first = self.chunk(0).as_ptr() as usize;
        let past = (place.as_ptr() as usize).checked_sub(first)?;
        let size = record.size as usize;
        if size == 0 || !past.is_multiple_of(size) {
            return None;
        }
        let at = past / size;
        if at < record.count as usize {
            ChunkId::linked(at as u32)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::boxed::Box;
    use std::vec::Vec;

    /// The class of this target's head, by a type: an expression path takes no default.
    type Native = SharedChunks;
    /// The class of a 32-bit head, which a target with no 64-bit atomic lays.
    type Narrow = SharedChunks<AtomicU32>;

    /// A span of 64-bit words, aligned for a record and for chunks of up to eight.
    struct Span(Box<[u64]>);

    impl Span {
        fn zeroed(bytes: usize) -> Self {
            Self(std::vec![0u64; bytes.div_ceil(8)].into_boxed_slice())
        }

        fn dirty(bytes: usize) -> Self {
            Self(std::vec![0xA5A5_A5A5_A5A5_A5A5u64; bytes.div_ceil(8)].into_boxed_slice())
        }

        fn base(&mut self) -> NonNull<u8> {
            NonNull::new(self.0.as_mut_ptr().cast::<u8>()).expect("a box")
        }
    }

    fn laid(span: &mut Span, size: usize, count: usize, zeroed: bool) -> Native {
        laid_as(span, size, count, zeroed)
    }

    fn laid_as<H: HeadWord>(
        span: &mut Span,
        size: usize,
        count: usize,
        zeroed: bool,
    ) -> SharedChunks<H> {
        // SAFETY: the span holds the class's bytes, aligned to eight, and outlives it in the test.
        unsafe { SharedChunks::<H>::lay(span.base(), size, count, 8, zeroed) }
            .expect("a shape it lays")
    }

    fn all_taken<H: HeadWord>(class: &SharedChunks<H>) -> Vec<usize> {
        core::iter::from_fn(|| class.take())
            .map(ChunkId::index)
            .collect()
    }

    /// A class laid over zeros, or over any bytes, answers its chunks first to last and then none,
    /// and its chunks lie past its record and its links, apart and in the span. Turned red by a
    /// link laid that is not zero over dirty memory, or by chunks laid over the links.
    #[test]
    fn a_shared_class_is_every_chunk_free_in_order_however_its_span_was() {
        let bytes = Native::span(16, 3, 8).expect("a shape");
        for zeroed in [true, false] {
            let mut span = if zeroed {
                Span::zeroed(bytes)
            } else {
                Span::dirty(bytes)
            };
            let start = span.base().as_ptr() as usize;
            let class = laid(&mut span, 16, 3, zeroed);
            assert_eq!((class.size(), class.capacity(), class.held()), (16, 3, 0));
            let first = class.place(ChunkId::FIRST).expect("a chunk").as_ptr() as usize;
            assert!(
                first >= start + Native::RECORD + 3 * LINK_BYTES,
                "past the links"
            );
            assert_eq!(first % 8, 0, "aligned");
            assert_eq!(all_taken(&class), [0, 1, 2], "in order, zeroed {zeroed}");
            assert_eq!(class.held(), 3);
            assert!(class.take().is_none(), "none past the last");
            let last = class
                .place(ChunkId::linked(2).expect("a chunk"))
                .expect("a chunk");
            assert_eq!(
                last.as_ptr() as usize + 16,
                start + bytes,
                "the span ends with the last"
            );
        }
    }

    /// The chunk given back last is taken first, and a give of a place that is no chunk, or to a
    /// class that holds none, changes nothing. Turned red by a take that skips the head, or a give
    /// that accepts a place in a chunk's middle.
    #[test]
    fn the_chunk_given_back_last_is_taken_first_and_a_wrong_give_changes_nothing() {
        let mut span = Span::zeroed(Native::span(8, 4, 8).expect("a shape"));
        let class = laid(&mut span, 8, 4, true);
        let none = ChunkId::linked(4).expect("an index");
        assert!(
            !class.give(ChunkId::FIRST),
            "a class that holds none takes nothing back"
        );
        let taken: Vec<ChunkId> = core::iter::from_fn(|| class.take()).collect();
        assert_eq!(taken.len(), 4);
        assert!(!class.give(none), "no chunk of the class");
        let middle = class.place(taken[1]).expect("a chunk");
        // SAFETY: a byte inside chunk one, which the span holds.
        let inside = unsafe { NonNull::new_unchecked(middle.as_ptr().add(1)) };
        assert!(!class.give_place(inside), "no chunk starts there");
        assert!(class.give(taken[1]) && class.give_place(class.place(taken[3]).expect("a chunk")));
        assert_eq!(class.held(), 2);
        assert_eq!(class.take(), Some(taken[3]), "given back last");
        assert_eq!(class.take(), Some(taken[1]));
        assert!(class.take().is_none());
        assert_eq!(class.id_of(middle), Some(taken[1]));
    }

    /// A shape the class cannot hold is refused, and the span counts the record, the links and the
    /// chunks on their alignment. Turned red by a span that leaves out the links.
    #[test]
    fn a_span_holds_the_record_the_links_and_the_chunks() {
        // The record's 24 bytes and two links end at 32, on a chunk's alignment of 16.
        assert_eq!(Native::span(16, 2, 16), Some(32 + 2 * 16));
        assert_eq!(Native::span(12, 2, 8), None, "a size off its alignment");
        assert_eq!(
            Native::span(8, 2, 3),
            None,
            "an alignment of no power of two"
        );
        assert_eq!(Native::span(0, 2, 8), None, "chunks of no bytes");
        assert_eq!(
            Native::span(8, 0, 8),
            Some(Native::RECORD.next_multiple_of(8))
        );
        let mut span = Span::zeroed(64);
        // SAFETY: as `laid`'s, one byte off the record's alignment.
        let off = unsafe {
            SharedChunks::lay(
                NonNull::new_unchecked(span.base().as_ptr().add(4)),
                8,
                2,
                8,
                true,
            )
        };
        assert!(off.is_none(), "a base off the record's alignment");
    }

    /// A 32-bit head names at most 65,535 chunks, its chunk's half; a class of that many is laid,
    /// and one more refused. Turned red by a head's bound that lets the place past the last leave
    /// the chunk's half.
    #[test]
    fn a_narrow_head_refuses_more_chunks_than_its_half_names() {
        assert_eq!(<AtomicU32 as HeadWord>::MOST, 65_535);
        assert!(Narrow::span(4, 65_535, 4).is_some());
        assert_eq!(Narrow::span(4, 65_536, 4), None, "past the chunk's half");
        assert!(
            Native::span(4, 65_536, 4).is_some(),
            "a 64-bit head names more"
        );
    }

    /// A 32-bit head whose tag went round its half many times still names its chunks: they are
    /// taken first to last and given back last first. Turned red by a tag whose carry reaches the
    /// chunk's half.
    #[test]
    fn a_narrow_heads_tag_goes_round_its_half_alone() {
        let mut span = Span::zeroed(Narrow::span(8, 2, 8).expect("a shape"));
        let class: Narrow = laid_as(&mut span, 8, 2, true);
        for _ in 0..70_000 {
            let id = class.take().expect("two chunks");
            assert_eq!(id, ChunkId::FIRST);
            assert!(class.give(id));
        }
        assert_eq!(all_taken(&class), [0, 1]);
        assert_eq!(class.held(), 2);
    }

    /// The model checker's searches of a class taken from and given back to by several threads.
    #[cfg(all(feature = "model", any(unix, windows)))]
    mod searches {
        use super::*;
        use wz_host_sync::model::{check, scope};

        /// A class over a span of its own, kept alive for the scenario.
        fn class_of<H: HeadWord>(count: usize) -> (Span, SharedChunks<H>) {
            let mut span = Span::zeroed(SharedChunks::<H>::span(8, count, 8).expect("a shape"));
            let class = laid_as(&mut span, 8, count, true);
            (span, class)
        }

        /// Two threads that take at once from a class of two are each answered, never with one
        /// chunk, and both chunks are free again once they give them back. Turned red by a take
        /// whose swap is a load and a store, which hands one chunk to both.
        #[test]
        fn two_threads_never_take_one_chunk() {
            check(|| {
                let (_span, class) = class_of::<NativeHead>(2);
                let taken = scope(|threads| {
                    let one = threads.spawn(move || class.take());
                    let other = threads.spawn(move || class.take());
                    (one.join(), other.join())
                });
                let (Some(one), Some(other)) = taken else {
                    panic!("two chunks for two takes: {taken:?}");
                };
                assert_ne!(one, other, "one chunk handed to both");
                assert!(class.give(one) && class.give(other));
                assert_eq!((class.held(), all_taken(&class).len()), (0, 2));
            });
        }

        /// A take that read the head before other threads took its chunk, took the next and gave
        /// the first back is refused by the head's tag and reads again: no chunk is held by two
        /// holders at once, and what is left free is the chunk no one took. Turned red by a swap
        /// that compares the chunk without its tag.
        #[test]
        fn a_stale_head_is_refused_by_its_tag() {
            stale_heads_are_refused::<NativeHead>();
        }

        /// As `a_stale_head_is_refused_by_its_tag`, for the 32-bit head of a target with no
        /// 64-bit atomic, its chunk and its tag a half each. Turned red by a tag that carries into
        /// the chunk's half, or a chunk read past it.
        #[test]
        fn a_stale_narrow_head_is_refused_by_its_tag() {
            stale_heads_are_refused::<AtomicU32>();
        }

        fn stale_heads_are_refused<H: HeadWord + 'static>() {
            check(|| {
                let (_span, class) = class_of::<H>(3);
                let marks: std::sync::Arc<[core::sync::atomic::AtomicBool; 3]> =
                    std::sync::Arc::new(Default::default());
                let mark = move |marks: &[core::sync::atomic::AtomicBool; 3], id: ChunkId| {
                    let was = marks[id.index()].swap(true, core::sync::atomic::Ordering::SeqCst);
                    assert!(!was, "chunk {} held by two holders", id.index());
                };
                let (kept_a, kept_b) = scope(|threads| {
                    let a_marks = marks.clone();
                    let a = threads.spawn(move || {
                        let id = class.take().expect("three chunks");
                        mark(&a_marks, id);
                        id
                    });
                    let b_marks = marks.clone();
                    let b = threads.spawn(move || {
                        let first = class.take().expect("three chunks");
                        mark(&b_marks, first);
                        let second = class.take().expect("three chunks");
                        mark(&b_marks, second);
                        b_marks[first.index()].store(false, core::sync::atomic::Ordering::SeqCst);
                        assert!(class.give(first));
                        second
                    });
                    (a.join(), b.join())
                });
                let left = all_taken(&class);
                assert_eq!(left.len(), 1, "one chunk free: {left:?}");
                assert!(
                    left[0] != kept_a.index() && left[0] != kept_b.index(),
                    "the free chunk is held: {left:?}"
                );
            });
        }

        /// A word a holder writes in its chunk before it gives the chunk back on its thread is read
        /// by the take on another thread that is handed the chunk. Turned red by the give's swap or
        /// the take's made `Relaxed`.
        #[test]
        fn a_give_on_another_thread_hands_its_writes_to_the_next_take() {
            check(|| {
                let (_span, class) = class_of::<NativeHead>(1);
                let id = class.take().expect("one chunk");
                let word = |id: ChunkId| {
                    let at = class.place(id).expect("a chunk").cast::<AtomicU32>();
                    // SAFETY: a chunk of eight bytes, aligned to eight, whose holder reads and
                    // writes it as a word.
                    unsafe { &*at.as_ptr() }
                };
                scope(|threads| {
                    threads.spawn(move || {
                        word(id).store(7, Ordering::Relaxed);
                        assert!(class.give(id));
                    });
                    threads.spawn(move || {
                        if let Some(again) = class.take() {
                            assert_eq!(word(again).load(Ordering::Relaxed), 7, "the giver's write");
                            assert!(class.give(again));
                        }
                    });
                });
            });
        }

        /// The count of chunks held is the takes less the gives once the threads are done. Turned
        /// red by a count changed with a load and a store, which loses one of two at once.
        #[test]
        fn the_held_count_is_the_takes_less_the_gives() {
            check(|| {
                let (_span, class) = class_of::<NativeHead>(3);
                scope(|threads| {
                    threads.spawn(move || {
                        let id = class.take().expect("three chunks");
                        assert!(class.give(id));
                    });
                    threads.spawn(move || {
                        class.take().expect("three chunks");
                    });
                });
                assert_eq!(class.held(), 1);
            });
        }
    }
}
