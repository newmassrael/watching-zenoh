// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A class of chunks its holders take from and give back to through copies of one handle, with no
//! lock ([`SharedChunks`]), and the free list it keeps ([`FreeList`]): a head word of the first
//! free chunk and a tag swapped whole, so a take or a give is a load and a compare-and-swap. The
//! head is a `Cell` where one task takes and gives, and an atomic where threads do; the body of a
//! take and of a give is one over the forms ([`HeadWord`]).
//!
//! # Where the words lie
//!
//! The class's record is twenty-four bytes in every form ([`CLASS_RECORD`]): the free list (its
//! head and the count of chunks held, in the head or beside it), the size and the count of the
//! chunks, and the bytes from the record to the first link and to the first chunk. The links and
//! the chunks lie where the record says: the links after the record and the chunks after them,
//! from the first multiple of [`CHUNK_ALIGN`], in a span laid whole ([`SharedChunks::lay`]), or
//! the links and then the chunks in a span of their own further on in the same memory
//! ([`SharedChunks::shape_zeroed`]), so an owner that writes every record when it lays its classes
//! out keeps the records together and the links and the chunks, which it does not write, apart
//! from them. The links lie beside the chunks and not
//! in them: a take that read the head may read the link of a chunk another thread took a moment
//! before and is writing, and a link in the chunk would be read while its holder writes it with
//! no atomic, which the memory model leaves undefined however the swap then ends. Beside the
//! chunk, the link is a word no holder writes, and a chunk is of any size.
//!
//! A link is as wide as the kind of class says ([`LinkWord`]), chosen by the build from the most
//! chunks its classes have: a byte for at most 255 chunks, two for at most 65,535, four past that,
//! so a take or a give reads one width and asks none. It holds the distance from the chunk after its own to
//! the free chunk it names, so the zeros of a span are every chunk free in order, and the record's
//! own zeros a head at the first chunk with none held: a span laid over zeroed memory writes its
//! shape alone. A held chunk's link names the chunk itself (every bit set), which no free chunk's
//! does, and a give swaps the mark for its link whole, so a give of a chunk that is not held is
//! refused, the second of two gives of one chunk at once among them.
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
//! Every swap of an atomic head adds one to its tag. A take that read the head at chunk `k` and
//! the link of `k` fails its swap when other threads took `k`, took the chunk after it and gave
//! `k` back meanwhile: the head names `k` again with another link, and another tag. A stale swap
//! succeeds only where the head moved a multiple of the tag's range between a take's load and its
//! swap.
//!
//! The atomic head is the widest word the target swaps whole ([`NativeHead`]). Where that is 64
//! bits it keeps the chunk in 20 bits, the count held in 20 more and the tag in 24, so a class has
//! at most 1,048,575 chunks and the range is 2^24 swaps. Where it is 32 bits
//! (a Cortex-M core, whose RTOS threads take from one class at once), they are 16 bits each: a
//! class of that head has at most 65,535 chunks ([`HeadWord::MOST`]), and a stale swap succeeds
//! where a take is held between its load and its swap, by a preemption, while the other threads
//! swap the head a multiple of 65,536 times and leave it naming the chunk the take read. A take's
//! window is a handful of instructions; the threads that preempt it would make 65,536 takes and
//! gives of one class in one preemption. A `Cell` head, which one task alone reaches, has no tag.

use core::cell::Cell;
use core::marker::PhantomData;
use core::ptr::NonNull;

use super::{next_of, past_of, ChunkId};
#[cfg(target_has_atomic = "64")]
use crate::atomic::AtomicU64;
use crate::atomic::Ordering;
#[cfg(target_has_atomic = "32")]
use crate::atomic::{AtomicU16, AtomicU32, AtomicU8};

/// The alignment a class's first chunk lies on: every primitive's.
pub const CHUNK_ALIGN: usize = 16;

/// The bytes of a class's record in every form of its head: its list's eight, its shape's and the
/// places of its links and its chunks, one layout whatever the form.
pub const CLASS_RECORD: usize = 24;

mod sealed {
    pub trait Sealed {}
}

/// The word of each link of a class, chosen by the build from the most chunks the classes of a
/// kind have, so a take or a give reads and writes one width and asks none: a byte for at most
/// 255, two for at most 65,535, four past that. Every place, the place past the last and the held
/// chunk's mark, every bit set, fit it. Sealed: its widths are the ones below.
pub trait LinkWord: sealed::Sealed + 'static {
    /// The most chunks a class of these links has, and the mark of a held chunk's link.
    const MOST: u32;
    /// The link of chunk `at` among `links`, read with no order by one task alone.
    ///
    /// # Safety
    /// `links` is the first of a class's links of this width, aligned to it, and `at` below its
    /// count.
    #[doc(hidden)]
    unsafe fn read(links: NonNull<u8>, at: u32) -> u32;
    /// Write the link of chunk `at` with no order, one task alone: as [`Self::read`].
    ///
    /// # Safety
    /// As [`Self::read`].
    #[doc(hidden)]
    unsafe fn write(links: NonNull<u8>, at: u32, link: u32);
    /// The link of chunk `at`, read with no order as the atomic every thread reaches it as.
    ///
    /// # Safety
    /// As [`Self::read`].
    #[cfg(target_has_atomic = "32")]
    #[doc(hidden)]
    unsafe fn load(links: NonNull<u8>, at: u32) -> u32;
    /// Write the link of chunk `at` with no order as an atomic: as [`Self::load`].
    ///
    /// # Safety
    /// As [`Self::read`].
    #[cfg(target_has_atomic = "32")]
    #[doc(hidden)]
    unsafe fn store(links: NonNull<u8>, at: u32, link: u32);
    /// Swap the link of chunk `at` from the held chunk's mark to `link` as an atomic, with no
    /// order; `false`, writing nothing, where it is not the mark: as [`Self::load`].
    ///
    /// # Safety
    /// As [`Self::read`].
    #[cfg(target_has_atomic = "32")]
    #[doc(hidden)]
    unsafe fn claim(links: NonNull<u8>, at: u32, link: u32) -> bool;
}

macro_rules! link_words {
    ($($word:ty, $atomic:ident;)*) => {$(
        impl sealed::Sealed for $word {}

        impl LinkWord for $word {
            const MOST: u32 = <$word>::MAX as u32;

            unsafe fn read(links: NonNull<u8>, at: u32) -> u32 {
                // SAFETY: the caller's: the link lies among the class's, aligned to its width, and
                // one task alone reaches them.
                unsafe { u32::from(links.cast::<$word>().as_ptr().add(at as usize).read()) }
            }

            unsafe fn write(links: NonNull<u8>, at: u32, link: u32) {
                // SAFETY: as `read`; a link keeps the low bits of the word, as wide as it is.
                unsafe { links.cast::<$word>().as_ptr().add(at as usize).write(link as $word) }
            }

            #[cfg(target_has_atomic = "32")]
            unsafe fn load(links: NonNull<u8>, at: u32) -> u32 {
                // SAFETY: the caller's: the link lies among the class's, aligned to its width, and
                // every thread reaches it as an atomic of that width.
                u32::from(unsafe { &*links.cast::<$atomic>().as_ptr().add(at as usize) }
                    .load(Ordering::Relaxed))
            }

            #[cfg(target_has_atomic = "32")]
            unsafe fn store(links: NonNull<u8>, at: u32, link: u32) {
                // SAFETY: as `load`.
                unsafe { &*links.cast::<$atomic>().as_ptr().add(at as usize) }
                    .store(link as $word, Ordering::Relaxed)
            }

            #[cfg(target_has_atomic = "32")]
            unsafe fn claim(links: NonNull<u8>, at: u32, link: u32) -> bool {
                // SAFETY: as `load`.
                unsafe { &*links.cast::<$atomic>().as_ptr().add(at as usize) }
                    .compare_exchange(<$word>::MAX, link as $word, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
            }
        }
    )*};
}

link_words! {
    u8, AtomicU8;
    u16, AtomicU16;
    u32, AtomicU32;
}

/// The form of a free list's head and of the words beside it: the head swapped whole, its first
/// free chunk in its low bits and, where it is atomic, a tag in its high bits; the count of chunks
/// held, in the head or beside it; the links of the chunks. Every form's list is 8 bytes, zero for
/// every chunk free, so a record is one layout whatever its form. Sealed: its forms are the ones
/// below.
pub trait HeadWord: sealed::Sealed + Sized {
    /// The value the head holds.
    type Word: Copy;
    /// The count of chunks held where the head does not keep it: nothing where it does.
    type Count;
    /// The most chunks a class of this head has: each place, and the place past the last that
    /// names none, fit the head's bits for a chunk.
    const MOST: u32;
    /// A head with every chunk free, its tag zero, and a count of none held.
    #[doc(hidden)]
    fn zero() -> (Self, Self::Count);
    #[doc(hidden)]
    fn read(&self, order: Ordering) -> Self::Word;
    /// The chunk `word` names.
    #[doc(hidden)]
    fn named(word: Self::Word) -> u32;
    /// Swap the head from `seen` to chunk `at` with the tag after `seen`'s, one more chunk held
    /// (`more`) or one fewer; the head now on a failure.
    #[doc(hidden)]
    fn swap_to(
        &self,
        count: &Self::Count,
        seen: Self::Word,
        at: u32,
        more: bool,
        orders: (Ordering, Ordering),
    ) -> Result<(), Self::Word>;
    /// How many chunks are held, read with no order.
    #[doc(hidden)]
    fn held(&self, count: &Self::Count) -> u32;
    /// The link of chunk `at`, of the width `K`, read with no order as this form reaches it.
    ///
    /// # Safety
    /// As [`LinkWord::read`].
    #[doc(hidden)]
    unsafe fn link<K: LinkWord>(links: NonNull<u8>, at: u32) -> u32;
    /// Write the link of chunk `at` with no order: as [`Self::link`].
    ///
    /// # Safety
    /// As [`LinkWord::read`].
    #[doc(hidden)]
    unsafe fn set_link<K: LinkWord>(links: NonNull<u8>, at: u32, link: u32);
    /// Swap the link of chunk `at` from the held chunk's mark to `link`, whole as this form
    /// reaches it; `false`, writing nothing, where it is not the mark.
    ///
    /// # Safety
    /// As [`LinkWord::read`].
    #[doc(hidden)]
    unsafe fn claim_link<K: LinkWord>(links: NonNull<u8>, at: u32, link: u32) -> bool;
}

impl sealed::Sealed for Cell<u32> {}

/// The head of a class one task alone takes from and gives back to: the chunk alone, its links and
/// its count plain words beside it.
impl HeadWord for Cell<u32> {
    type Word = u32;
    type Count = Cell<u32>;
    const MOST: u32 = u32::MAX - 1;

    fn zero() -> (Self, Cell<u32>) {
        (Cell::new(0), Cell::new(0))
    }

    fn read(&self, _order: Ordering) -> u32 {
        self.get()
    }

    fn named(word: u32) -> u32 {
        word
    }

    fn swap_to(
        &self,
        count: &Cell<u32>,
        _seen: u32,
        at: u32,
        more: bool,
        _orders: (Ordering, Ordering),
    ) -> Result<(), u32> {
        self.set(at);
        count.set(if more {
            count.get().wrapping_add(1)
        } else {
            count.get().wrapping_sub(1)
        });
        Ok(())
    }

    fn held(&self, count: &Cell<u32>) -> u32 {
        count.get()
    }

    unsafe fn link<K: LinkWord>(links: NonNull<u8>, at: u32) -> u32 {
        // SAFETY: the caller's.
        unsafe { K::read(links, at) }
    }

    unsafe fn set_link<K: LinkWord>(links: NonNull<u8>, at: u32, link: u32) {
        // SAFETY: the caller's.
        unsafe { K::write(links, at, link) }
    }

    unsafe fn claim_link<K: LinkWord>(links: NonNull<u8>, at: u32, link: u32) -> bool {
        // SAFETY: the caller's; one task alone reaches the link, so a read and a write are whole.
        let held = unsafe { K::read(links, at) } == K::MOST;
        if held {
            // SAFETY: as above.
            unsafe { K::write(links, at, link) };
        }
        held
    }
}

/// The bits of a 64-bit head that name a chunk, and above them the bits of the count held.
#[cfg(target_has_atomic = "64")]
const WIDE_CHUNK: u32 = 20;
/// The bits below a 64-bit head's tag: its chunk and its count.
#[cfg(target_has_atomic = "64")]
const WIDE_TAG: u32 = 2 * WIDE_CHUNK;
/// The bits of a 64-bit head's chunk, or of its count.
#[cfg(target_has_atomic = "64")]
const WIDE_MASK: u64 = (1 << WIDE_CHUNK) - 1;

#[cfg(target_has_atomic = "64")]
impl sealed::Sealed for AtomicU64 {}

/// The chunk in the low 20 bits, the count held in the 20 above, the tag in the high 24: a take or
/// a give moves the three in one swap, and the record keeps no count beside the head.
#[cfg(target_has_atomic = "64")]
impl HeadWord for AtomicU64 {
    type Word = u64;
    type Count = ();
    const MOST: u32 = WIDE_MASK as u32;

    fn zero() -> (Self, ()) {
        (Self::new(0), ())
    }

    fn read(&self, order: Ordering) -> u64 {
        self.load(order)
    }

    fn named(word: u64) -> u32 {
        (word & WIDE_MASK) as u32
    }

    fn swap_to(
        &self,
        (): &(),
        seen: u64,
        at: u32,
        more: bool,
        (success, failure): (Ordering, Ordering),
    ) -> Result<(), u64> {
        let held = (seen >> WIDE_CHUNK) & WIDE_MASK;
        let held = if more { held + 1 } else { held.wrapping_sub(1) } & WIDE_MASK;
        // The tag's carry past the word leaves it, so it wraps in its bits.
        let tag = ((seen >> WIDE_TAG) + 1) << WIDE_TAG;
        let next = tag | (held << WIDE_CHUNK) | u64::from(at);
        self.compare_exchange_weak(seen, next, success, failure)
            .map(drop)
    }

    fn held(&self, (): &()) -> u32 {
        ((self.load(Ordering::Relaxed) >> WIDE_CHUNK) & WIDE_MASK) as u32
    }

    unsafe fn link<K: LinkWord>(links: NonNull<u8>, at: u32) -> u32 {
        // SAFETY: the caller's.
        unsafe { K::load(links, at) }
    }

    unsafe fn set_link<K: LinkWord>(links: NonNull<u8>, at: u32, link: u32) {
        // SAFETY: the caller's.
        unsafe { K::store(links, at, link) }
    }

    unsafe fn claim_link<K: LinkWord>(links: NonNull<u8>, at: u32, link: u32) -> bool {
        // SAFETY: the caller's.
        unsafe { K::claim(links, at, link) }
    }
}

/// The bits of each half of a 32-bit head.
#[cfg(target_has_atomic = "32")]
const HALF: u32 = 16;

#[cfg(target_has_atomic = "32")]
impl sealed::Sealed for AtomicU32 {}

/// The chunk in the low 16 bits, the tag in the high 16; the count held beside it.
#[cfg(target_has_atomic = "32")]
impl HeadWord for AtomicU32 {
    type Word = u32;
    type Count = AtomicU32;
    const MOST: u32 = (1 << HALF) - 1;

    fn zero() -> (Self, AtomicU32) {
        (Self::new(0), AtomicU32::new(0))
    }

    fn read(&self, order: Ordering) -> u32 {
        self.load(order)
    }

    fn named(word: u32) -> u32 {
        word & <Self as HeadWord>::MOST
    }

    fn swap_to(
        &self,
        count: &AtomicU32,
        seen: u32,
        at: u32,
        more: bool,
        (success, failure): (Ordering, Ordering),
    ) -> Result<(), u32> {
        // The tag's carry past its half leaves the word, so it wraps in the half.
        let tag = (seen >> HALF).wrapping_add(1) << HALF;
        self.compare_exchange_weak(seen, tag | at, success, failure)?;
        if more {
            count.fetch_add(1, Ordering::Relaxed);
        } else {
            count.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(())
    }

    fn held(&self, count: &AtomicU32) -> u32 {
        count.load(Ordering::Relaxed)
    }

    unsafe fn link<K: LinkWord>(links: NonNull<u8>, at: u32) -> u32 {
        // SAFETY: the caller's.
        unsafe { K::load(links, at) }
    }

    unsafe fn set_link<K: LinkWord>(links: NonNull<u8>, at: u32, link: u32) {
        // SAFETY: the caller's.
        unsafe { K::store(links, at, link) }
    }

    unsafe fn claim_link<K: LinkWord>(links: NonNull<u8>, at: u32, link: u32) -> bool {
        // SAFETY: the caller's.
        unsafe { K::claim(links, at, link) }
    }
}

// Every place and the place past the last fit the chunk's bits, which the tag's swap leaves alone.
#[cfg(target_has_atomic = "32")]
const _: () = assert!(<AtomicU32 as HeadWord>::MOST < 1 << HALF);

/// The atomic head of a class on this target: the widest word it swaps whole.
#[cfg(target_has_atomic = "64")]
pub type NativeHead = AtomicU64;
/// The atomic head of a class on this target: the widest word it swaps whole.
#[cfg(all(target_has_atomic = "32", not(target_has_atomic = "64")))]
pub type NativeHead = AtomicU32;

/// The free list of a class: its head and, where the head does not keep it, the count of chunks
/// held. Eight bytes in every form, whose zeros are every chunk free in order, the links' zeros
/// with them. Kept where its class's holders reach it: at the head of a [`SharedChunks`] span.
#[repr(C)]
pub struct FreeList<H: HeadWord> {
    head: H,
    held: H::Count,
}

impl<H: HeadWord> FreeList<H> {
    /// How many chunks are held now: a reading for reports, which a take or a give on another
    /// thread may have moved by the time it is read.
    pub fn held(&self) -> usize {
        self.head.held(&self.held) as usize
    }

    /// Whether a chunk of a class of `count` is free now, taking nothing.
    pub fn has_free(&self, count: u32) -> bool {
        count != 0 && H::named(self.head.read(Ordering::Relaxed)) < count
    }

    /// A free chunk of the `count` whose links lie from `links`, by its place, held until it is
    /// given back; `None`, changing nothing, when none is free. Folded into its class's takes
    /// ([`SharedChunks::take_place`]), each one body of the form.
    ///
    /// # Safety
    /// `links` is the first of the class's `count` links, each a `K` aligned to it, laid with
    /// this list and reached through it alone; `count` is at most [`HeadWord::MOST`] and
    /// [`LinkWord::MOST`].
    #[inline]
    pub unsafe fn take<K: LinkWord>(&self, links: NonNull<u8>, count: u32) -> Option<u32> {
        // A class of no chunk is read no further than its shape: its record may lie in memory
        // nothing writes.
        if count == 0 {
            return None;
        }
        let mut seen = self.head.read(Ordering::Acquire);
        loop {
            let at = H::named(seen);
            if at >= count {
                return None;
            }
            // SAFETY: the caller's, `at` below the count.
            let next = next_of(at, unsafe { H::link::<K>(links, at) }) & K::MOST;
            match self.head.swap_to(
                &self.held,
                seen,
                next,
                true,
                (Ordering::Acquire, Ordering::Acquire),
            ) {
                Ok(()) => {
                    // SAFETY: as above; the chunk is this take's, so its link is its mark alone.
                    unsafe { H::set_link::<K>(links, at, K::MOST) };
                    return Some(at);
                }
                Err(now) => seen = now,
            }
        }
    }

    /// Put chunk `at`, which its holder gives up, at the head of the free list; `false`, changing
    /// nothing, for a place of no chunk or a chunk not held. Folded into its class's gives
    /// ([`SharedChunks::give_place`]), each one body of the form.
    ///
    /// # Safety
    /// As [`Self::take`]; the holder of chunk `at` gives it up with this call, once.
    #[inline]
    pub unsafe fn give<K: LinkWord>(&self, links: NonNull<u8>, count: u32, at: u32) -> bool {
        if at >= count {
            return false;
        }
        let mut seen = self.head.read(Ordering::Relaxed);
        // The held chunk's mark is swapped for the link whole: of two gives of one chunk at once,
        // as a handle copied and dropped on two threads makes, one alone finds it.
        // SAFETY: the caller's, `at` below the count.
        if !unsafe { H::claim_link::<K>(links, at, past_of(at, H::named(seen)) & K::MOST) } {
            return false;
        }
        loop {
            match self.head.swap_to(
                &self.held,
                seen,
                at,
                false,
                (Ordering::Release, Ordering::Relaxed),
            ) {
                Ok(()) => return true,
                Err(now) => seen = now,
            }
            // SAFETY: as above; the link is this give's since its claim.
            unsafe { H::set_link::<K>(links, at, past_of(at, H::named(seen)) & K::MOST) };
        }
    }
}

/// What a class of shared chunks keeps ahead of its links. Its zeros are a class of no chunk, and,
/// its shape and its chunks' place written, a class with every chunk free. Aligned to eight in
/// every form, so a head of one word and one of two halves lay the same bytes.
#[repr(C, align(8))]
struct Record<H: HeadWord> {
    list: FreeList<H>,
    size: u32,
    count: u32,
    /// The bytes from the record's first to the first chunk's.
    chunks: u32,
    /// The bytes from the record's first to the first link's.
    links: u32,
}

/// Where the size, the count, the chunks' place and the links' lie in a record, after the list's
/// eight bytes: one layout in every form.
const SIZE_AT: usize = 8;
const COUNT_AT: usize = 12;
const CHUNKS_AT: usize = 16;
const LINKS_AT: usize = 20;

const _: () = assert!(
    core::mem::offset_of!(Record<Cell<u32>>, size) == SIZE_AT
        && core::mem::offset_of!(Record<Cell<u32>>, count) == COUNT_AT
        && core::mem::offset_of!(Record<Cell<u32>>, chunks) == CHUNKS_AT
        && core::mem::offset_of!(Record<Cell<u32>>, links) == LINKS_AT
);

/// A class of chunks of one size laid over a span with their record and their links, each a `K`:
/// a handle of one word, copied by every holder, which reaches the span the class lies in. The
/// span's owner lends it for as long as the class and every chunk taken from it live. `Send` and
/// `Sync` where its head is atomic.
pub struct SharedChunks<H: HeadWord = Cell<u32>, K: LinkWord = u16> {
    record: NonNull<u8>,
    head: PhantomData<(H, K)>,
}

impl<H: HeadWord, K: LinkWord> Clone for SharedChunks<H, K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<H: HeadWord, K: LinkWord> Copy for SharedChunks<H, K> {}

impl<H: HeadWord, K: LinkWord> PartialEq for SharedChunks<H, K> {
    fn eq(&self, other: &Self) -> bool {
        self.record == other.record
    }
}

impl<H: HeadWord, K: LinkWord> Eq for SharedChunks<H, K> {}

impl<H: HeadWord, K: LinkWord> core::fmt::Debug for SharedChunks<H, K> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SharedChunks")
            .field("record", &self.record)
            .finish()
    }
}

// SAFETY: the class is reached through its record's atomics alone where its head is atomic (a
// `Sync` one), and a chunk by the one holder that took it, so a handle may move to and be shared
// by any thread, as the span is.
unsafe impl<H: HeadWord + Sync, K: LinkWord> Send for SharedChunks<H, K> {}
// SAFETY: as `Send`.
unsafe impl<H: HeadWord + Sync, K: LinkWord> Sync for SharedChunks<H, K> {}

impl<H: HeadWord, K: LinkWord> SharedChunks<H, K> {
    /// The bytes of the record.
    pub const RECORD: usize = {
        let bytes = core::mem::size_of::<Record<H>>();
        assert!(bytes == CLASS_RECORD && core::mem::align_of::<Record<H>>() <= CHUNK_ALIGN);
        bytes
    };

    /// The most chunks a class of this form has: as many as its head names and its links name.
    pub const MOST: usize = if H::MOST < K::MOST {
        H::MOST as usize
    } else {
        K::MOST as usize
    };

    /// The bytes of the record and the links of a class of `count`, to the next multiple of
    /// [`CHUNK_ALIGN`]: where its first chunk lies in a span laid whole ([`Self::lay`]). `None`
    /// for more chunks than the form has ([`Self::MOST`]) or past the address space.
    pub const fn head_bytes(count: usize) -> Option<usize> {
        if count > Self::MOST {
            return None;
        }
        let Some(links) = count.checked_mul(core::mem::size_of::<K>()) else {
            return None;
        };
        let Some(end) = Self::RECORD.checked_add(links) else {
            return None;
        };
        end.checked_next_multiple_of(CHUNK_ALIGN)
    }

    /// The bytes of the links of a class of `count`, to the next multiple of [`CHUNK_ALIGN`]: where
    /// its first chunk lies past its first link where the two lie apart from the record
    /// ([`Self::shape_zeroed`]). `None` as [`Self::head_bytes`].
    pub const fn links_bytes(count: usize) -> Option<usize> {
        if count > Self::MOST {
            return None;
        }
        match count.checked_mul(core::mem::size_of::<K>()) {
            Some(links) => links.checked_next_multiple_of(CHUNK_ALIGN),
            None => None,
        }
    }

    /// The bytes of a span of `count` chunks of `size` bytes each, with their record and their
    /// links: `None` for a size past a `u32`, or as [`Self::head_bytes`].
    pub const fn span(size: usize, count: usize) -> Option<usize> {
        if size > u32::MAX as usize {
            return None;
        }
        let Some(head) = Self::head_bytes(count) else {
            return None;
        };
        let Some(chunks) = size.checked_mul(count) else {
            return None;
        };
        head.checked_add(chunks)
    }

    /// The class of `count` chunks of `size` bytes over the span at `base`, every chunk free;
    /// `None` for a shape [`Self::span`] refuses or a `base` not on [`CHUNK_ALIGN`]. Over a span
    /// said `zeroed` only the class's shape is written; over any other its list and every link too.
    ///
    /// # Safety
    /// The span's [`Self::span`] bytes from `base` are writable, zero where `zeroed` says, and
    /// used by nothing else while the class or a chunk of it lives; no other class is laid over
    /// them meanwhile.
    pub unsafe fn lay(base: NonNull<u8>, size: usize, count: usize, zeroed: bool) -> Option<Self> {
        Self::span(size, count)?;
        if !(base.as_ptr() as usize).is_multiple_of(CHUNK_ALIGN) {
            return None;
        }
        let record = base.cast::<Record<H>>().as_ptr();
        // SAFETY: the caller's: the record's bytes are the span's first and its alone, the links
        // follow; the shape is checked to fit a `u32` each (`Self::span`).
        unsafe {
            if !zeroed {
                let (head, held) = H::zero();
                core::ptr::addr_of_mut!((*record).list).write(FreeList { head, held });
                base.as_ptr()
                    .add(Self::RECORD)
                    .write_bytes(0, count.wrapping_mul(core::mem::size_of::<K>()));
            }
        }
        let head = Self::head_bytes(count)?;
        // SAFETY: as above; the span's links and list are zero, written above or so given, and
        // its links follow its record and its chunks its links (`Self::span`) in the span the
        // caller lends.
        Some(unsafe {
            Self::shape_zeroed(
                base,
                NonNull::new_unchecked(base.as_ptr().add(Self::RECORD)),
                NonNull::new_unchecked(base.as_ptr().add(head)),
                size as u32,
                count as u32,
            )
        })
    }

    /// The class of `count` chunks of `size` bytes whose record lies at `record`, its links from
    /// `links` and its chunks from `chunks`, over zeroed memory, every chunk free: its shape and
    /// the places of its links and its chunks written and nothing else, as [`Self::lay`] over a
    /// zeroed span writes them, with none of its tests, for memory whose owner laid the class out
    /// under them once.
    ///
    /// # Safety
    /// The [`Self::RECORD`] bytes from `record`, the `count` links from `links` and the
    /// `size * count` bytes from `chunks` are zero, apart from each other and from every other
    /// class's, in one allocation that outlives the class and its chunks, and within `u32::MAX`
    /// bytes past `record`; the shape is one [`Self::span`] answers; `record` is on the
    /// record's alignment, `links` on its links' and `chunks` on [`CHUNK_ALIGN`].
    pub unsafe fn shape_zeroed(
        record: NonNull<u8>,
        links: NonNull<u8>,
        chunks: NonNull<u8>,
        size: u32,
        count: u32,
    ) -> Self {
        let words = record.cast::<Record<H>>().as_ptr();
        let from = record.as_ptr() as usize;
        // SAFETY: the caller's: the record's bytes are its class's alone, and its links and its
        // chunks lie within a `u32` past it.
        unsafe {
            core::ptr::addr_of_mut!((*words).size).write(size);
            core::ptr::addr_of_mut!((*words).count).write(count);
            core::ptr::addr_of_mut!((*words).chunks)
                .write((chunks.as_ptr() as usize).wrapping_sub(from) as u32);
            core::ptr::addr_of_mut!((*words).links)
                .write((links.as_ptr() as usize).wrapping_sub(from) as u32);
        }
        Self {
            record,
            head: PhantomData,
        }
    }

    /// The class whose record lies at `record`, laid by [`Self::lay`].
    ///
    /// # Safety
    /// The record was laid by [`Self::lay`] of any form (the record is one layout in every form,
    /// `RECORD`), or is zero bytes of a record: a class of no chunk, which no call writes or reads
    /// past its shape, so it may lie in memory nothing writes. It lives as long as the class and
    /// its chunks.
    pub const unsafe fn at(record: NonNull<u8>) -> Self {
        Self {
            record,
            head: PhantomData,
        }
    }

    /// Where the class's record lies.
    pub const fn record(&self) -> NonNull<u8> {
        self.record
    }

    /// The size and the count of the class's chunks, read word by word at the record's place: a
    /// reference to the whole record would reach its list too, whose head is a cell, and so be
    /// one a write may go through, which the record of a class of no chunk, in memory nothing
    /// writes (`Self::at`), cannot lend; and that record is the shape's sixteen bytes alone.
    const fn shape(&self) -> (u32, u32) {
        (self.word(SIZE_AT), self.word(COUNT_AT))
    }

    /// The word of the record at `at` bytes from its first, which the record holds.
    const fn word(&self, at: usize) -> u32 {
        // SAFETY: the record was laid where the handle names, which outlives every handle, on an
        // alignment of eight; its shape and its chunks' place are not written after the lay, and
        // a class of no chunk is read no further than its shape (`Self::at`).
        unsafe { self.record.as_ptr().add(at).cast::<u32>().read() }
    }

    /// The class's free list and the count of its chunks; `None` for a class of no chunk, whose
    /// list is never reached (`Self::shape`).
    fn list(&self) -> Option<(&FreeList<H>, u32)> {
        let (_, count) = self.shape();
        if count == 0 {
            return None;
        }
        let record = self.record.cast::<Record<H>>().as_ptr();
        // SAFETY: a class of a chunk or more was laid by `Self::lay` over a span its holders
        // write, which outlives every handle.
        Some((unsafe { &*core::ptr::addr_of!((*record).list) }, count))
    }

    /// The first link, where the record says.
    fn links(&self) -> NonNull<u8> {
        // SAFETY: the links lie where the record says, in its allocation
        // (`Self::shape_zeroed`); the place is read only for a class of a chunk or more
        // (`Self::list`), whose record holds it.
        unsafe {
            NonNull::new_unchecked(
                self.record
                    .as_ptr()
                    .wrapping_add(self.word(LINKS_AT) as usize),
            )
        }
    }

    /// The bytes of each chunk.
    pub const fn size(&self) -> usize {
        self.shape().0 as usize
    }

    /// How many chunks the class has.
    pub const fn capacity(&self) -> usize {
        self.shape().1 as usize
    }

    /// How many chunks are held now ([`FreeList::held`]).
    pub fn held(&self) -> usize {
        self.list().map_or(0, |(list, _)| list.held())
    }

    /// Whether a chunk is free now, taking nothing.
    pub fn has_free(&self) -> bool {
        self.list()
            .is_some_and(|(list, count)| list.has_free(count))
    }

    /// The first byte of chunk `at`, below the count of a class of a chunk or more.
    fn chunk(&self, at: u32) -> NonNull<u8> {
        let first = self.word(CHUNKS_AT) as usize;
        let size = self.word(SIZE_AT) as usize;
        // SAFETY: the chunks lie where the record says, in its allocation (`Self::shape_zeroed`),
        // and `at` is below the count, so the chunk lies among them.
        unsafe {
            NonNull::new_unchecked(
                self.record
                    .as_ptr()
                    .add(first.wrapping_add((at as usize).wrapping_mul(size))),
            )
        }
    }

    /// A free chunk, held until it is given back ([`Self::give`]); `None` when none is free.
    pub fn take(&self) -> Option<ChunkId> {
        let (list, count) = self.list()?;
        // SAFETY: the class's links, laid with its list (`Self::lay`).
        ChunkId::linked(unsafe { list.take::<K>(self.links(), count) }?)
    }

    /// A free chunk's first byte, held until it is given back ([`Self::give_place`]); `None` when
    /// none is free. Out of line, one body of the form: a claim of a byte cell is a call, not the
    /// list's step and the chunk's place at every site.
    #[inline(never)]
    pub fn take_place(&self) -> Option<NonNull<u8>> {
        let (list, count) = self.list()?;
        // SAFETY: as `Self::take`.
        let at = unsafe { list.take::<K>(self.links(), count) }?;
        Some(self.chunk(at))
    }

    /// Give back `id`, a chunk this class handed out and its holder gives up with this call:
    /// `false`, changing nothing, for an index of no chunk or a chunk not held. Folded into
    /// [`Self::give_place`], whose one body every drop of a lent byte cell calls.
    #[inline]
    pub fn give(&self, id: ChunkId) -> bool {
        self.list().is_some_and(|(list, count)| {
            // SAFETY: as `Self::take`; the holder gives the chunk up (this call's contract).
            unsafe { list.give::<K>(self.links(), count, id.at()) }
        })
    }

    /// Give back the chunk whose first byte is `place`; `false`, changing nothing, for a place
    /// that is no chunk's start of this class or a chunk not held. Out of line, one body of the
    /// form: every drop of a lent byte cell gives through it, and inlined its index's arithmetic
    /// was written at each.
    #[inline(never)]
    pub fn give_place(&self, place: NonNull<u8>) -> bool {
        self.id_of(place).is_some_and(|id| self.give(id))
    }

    /// The first byte of chunk `id`, of [`Self::size`] bytes; `None` for an index of no chunk.
    pub fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        (id.at() < self.shape().1).then(|| self.chunk(id.at()))
    }

    /// The first byte of the class's first chunk, which the others follow; `None` for a class of no
    /// chunk.
    pub fn first(&self) -> Option<NonNull<u8>> {
        (self.shape().1 != 0).then(|| self.chunk(0))
    }

    /// The chunk whose first byte is `place`; `None` for a place that is no chunk's start.
    pub fn id_of(&self, place: NonNull<u8>) -> Option<ChunkId> {
        let (size, count) = self.shape();
        if count == 0 {
            return None;
        }
        let first = self.chunk(0).as_ptr() as usize;
        let past = (place.as_ptr() as usize).checked_sub(first)?;
        let size = size as usize;
        if size == 0 || !past.is_multiple_of(size) {
            return None;
        }
        let at = past / size;
        if at < count as usize {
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

    /// The class of one task's head.
    type Local = SharedChunks;
    /// The class of this target's atomic head, by a type: an expression path takes no default.
    type Native = SharedChunks<NativeHead>;
    /// The class of a 32-bit head, which a target with no 64-bit atomic lays, with links that name
    /// more than its head, so its head's bound is the one read.
    type Narrow = SharedChunks<AtomicU32, u32>;

    /// Sixteen bytes on the chunks' alignment.
    #[repr(C, align(16))]
    #[derive(Clone, Copy)]
    struct Block([u8; 16]);

    /// A span of blocks, aligned for a record and its chunks, held by the pointer its box gave
    /// up: a box is a unique borrow, asserted again at each move, and a span moved beside the
    /// class laid over it (`class_of`) would end the class's pointer into it.
    struct Span(NonNull<[Block]>);

    impl Span {
        fn of(bytes: usize, fill: u8) -> Self {
            let blocks = std::vec![Block([fill; 16]); bytes.div_ceil(16).max(1)];
            Self(NonNull::from(Box::leak(blocks.into_boxed_slice())))
        }

        fn base(&mut self) -> NonNull<u8> {
            self.0.cast::<u8>()
        }

        fn blocks(&self) -> &[Block] {
            // SAFETY: the box's blocks, which live until the span's drop; no class writes them
            // while the slice is read.
            unsafe { self.0.as_ref() }
        }
    }

    impl Drop for Span {
        fn drop(&mut self) {
            // SAFETY: the pointer the box gave up in `Span::of`, given back once.
            drop(unsafe { Box::from_raw(self.0.as_ptr()) });
        }
    }

    fn laid_as<H: HeadWord>(
        span: &mut Span,
        size: usize,
        count: usize,
        zeroed: bool,
    ) -> SharedChunks<H> {
        // SAFETY: the span holds the class's bytes, aligned to a chunk's, and outlives it in the
        // test.
        unsafe { SharedChunks::<H>::lay(span.base(), size, count, zeroed) }
            .expect("a shape it lays")
    }

    /// A class over a zeroed span of its own, kept alive for the scenario.
    fn class_of<H: HeadWord>(size: usize, count: usize) -> (Span, SharedChunks<H>) {
        let mut span = Span::of(SharedChunks::<H>::span(size, count).expect("a shape"), 0);
        let class = laid_as(&mut span, size, count, true);
        (span, class)
    }

    fn all_taken<H: HeadWord, K: LinkWord>(class: &SharedChunks<H, K>) -> Vec<usize> {
        core::iter::from_fn(|| class.take())
            .map(ChunkId::index)
            .collect()
    }

    fn free_in_order<H: HeadWord>() {
        let bytes = SharedChunks::<H>::span(12, 3).expect("a shape");
        for zeroed in [true, false] {
            let mut span = Span::of(bytes, if zeroed { 0 } else { 0xA5 });
            let start = span.base().as_ptr() as usize;
            let class = laid_as::<H>(&mut span, 12, 3, zeroed);
            assert_eq!((class.size(), class.capacity(), class.held()), (12, 3, 0));
            assert!(class.has_free());
            let first = class.place(ChunkId::FIRST).expect("a chunk").as_ptr() as usize;
            assert!(
                first >= start + SharedChunks::<H>::RECORD + 3,
                "past the links"
            );
            assert_eq!(first % CHUNK_ALIGN, 0, "aligned");
            assert_eq!(all_taken(&class), [0, 1, 2], "in order, zeroed {zeroed}");
            assert_eq!(class.held(), 3);
            assert!(
                class.take().is_none() && !class.has_free(),
                "none past the last"
            );
            let last = class
                .place(ChunkId::linked(2).expect("a chunk"))
                .expect("a chunk");
            assert_eq!(
                last.as_ptr() as usize + 12,
                start + bytes,
                "the span ends with the last"
            );
        }
    }

    /// A class laid over zeros, or over any bytes, answers its chunks first to last and then none,
    /// and its chunks lie past its record and its links, aligned, apart and in the span, in either
    /// form of its head. Turned red by a link laid that is not zero over dirty memory, or by chunks
    /// laid over the links.
    #[test]
    fn a_class_is_every_chunk_free_in_order_however_its_span_was() {
        free_in_order::<Cell<u32>>();
        free_in_order::<NativeHead>();
        free_in_order::<AtomicU32>();
    }

    fn last_given_first_taken<H: HeadWord>() {
        let (_span, class) = class_of::<H>(8, 4);
        let none = ChunkId::linked(4).expect("an index");
        assert!(
            !class.give(ChunkId::FIRST),
            "a chunk not held is not taken back"
        );
        let taken: Vec<ChunkId> = core::iter::from_fn(|| class.take()).collect();
        assert_eq!(taken.len(), 4);
        assert!(!class.give(none), "no chunk of the class");
        let middle = class.place(taken[1]).expect("a chunk");
        // SAFETY: a byte inside chunk one, which the span holds.
        let inside = unsafe { NonNull::new_unchecked(middle.as_ptr().add(1)) };
        assert!(!class.give_place(inside), "no chunk starts there");
        assert!(class.give(taken[1]) && class.give_place(class.place(taken[3]).expect("a chunk")));
        assert!(!class.give(taken[1]), "a chunk given back twice");
        assert_eq!(class.held(), 2);
        assert_eq!(class.take(), Some(taken[3]), "given back last");
        assert_eq!(class.take(), Some(taken[1]));
        assert!(class.take().is_none());
        assert_eq!(class.id_of(middle), Some(taken[1]));
    }

    /// The chunk given back last is taken first, and a give of a place that is no chunk, or of a
    /// chunk not held, changes nothing. Turned red by a take that skips the head, a give that
    /// accepts a place in a chunk's middle, or a take that leaves no mark in the link of the
    /// chunk it hands out.
    #[test]
    fn the_chunk_given_back_last_is_taken_first_and_a_wrong_give_changes_nothing() {
        last_given_first_taken::<Cell<u32>>();
        last_given_first_taken::<NativeHead>();
        last_given_first_taken::<AtomicU32>();
    }

    /// A class's links are as wide as its kind's: a byte names at most 255 chunks, two at most
    /// 65,535, and a class of more is refused; the span counts the record, the links and the chunks
    /// from the next multiple of their alignment. Turned red by a span that leaves out the links,
    /// or a class laid with more chunks than its links name.
    #[test]
    fn links_are_as_wide_as_the_kind_of_class_says() {
        type Bytes = SharedChunks<Cell<u32>, u8>;
        type Words = SharedChunks<Cell<u32>, u32>;
        assert_eq!(
            [Bytes::MOST, Local::MOST, Words::MOST],
            [255, 65_535, u32::MAX as usize - 1],
            "the most of the links' width, or the head's where it names fewer"
        );
        assert_eq!(Bytes::head_bytes(255), Some(288), "24 and 255, to sixteen");
        assert_eq!(Bytes::head_bytes(256), None, "past a byte's places");
        assert_eq!(Local::head_bytes(65_536), None, "past two bytes' places");
        assert_eq!(Words::head_bytes(65_536), Some(32 + 4 * 65_536));
        assert_eq!(Native::MOST, 65_535, "the links name fewer than the head");
        assert_eq!(
            Local::RECORD,
            24,
            "a list of two words, the shape and the chunks' place"
        );
        assert_eq!(Local::head_bytes(0), Some(32));
        assert_eq!(Local::head_bytes(4), Some(32));
        assert_eq!(Local::head_bytes(5), Some(48));
        assert_eq!(Local::head_bytes(12), Some(48));
        assert_eq!(Local::head_bytes(13), Some(64));
        assert_eq!(Local::head_bytes(256), Some(32 + 512));
        assert_eq!(Local::span(10, 3), Some(32 + 30));
        assert_eq!(
            Local::span(u32::MAX as usize + 1, 1),
            None,
            "a size past a u32"
        );
        let mut span = Span::of(64, 0);
        // SAFETY: as `laid_as`'s, four bytes off the chunks' alignment.
        let off = unsafe {
            Local::lay(
                NonNull::new_unchecked(span.base().as_ptr().add(4)),
                8,
                2,
                true,
            )
        };
        assert!(off.is_none(), "a base off the chunks' alignment");
    }

    fn every_chunk_of_a_wide_class<H: HeadWord, K: LinkWord>(count: usize) {
        let bytes = SharedChunks::<H, K>::span(0, count).expect("a shape");
        let mut span = Span::of(bytes, 0);
        // SAFETY: as `laid_as`'s.
        let class = unsafe { SharedChunks::<H, K>::lay(span.base(), 0, count, true) }
            .expect("a shape it lays");
        let taken = all_taken(&class);
        assert_eq!(taken, (0..count).collect::<Vec<_>>(), "{count} in order");
        for &at in taken.iter().rev() {
            assert!(class.give(ChunkId::linked(at as u32).expect("a chunk")));
        }
        assert_eq!(
            all_taken(&class),
            (0..count).collect::<Vec<_>>(),
            "given back last first"
        );
        assert!(class.give(ChunkId::linked(count as u32 - 1).expect("the last")));
        assert!(class.give(ChunkId::FIRST));
        assert_eq!(
            (class.take(), class.take()),
            (Some(ChunkId::FIRST), ChunkId::linked(count as u32 - 1)),
            "a link across the whole class"
        );
    }

    /// Classes whose links are a byte, two bytes and four take every chunk once, in order, and
    /// back, a link naming a chunk at the far end of the class included, each at the most its
    /// links name. Turned red by a link that loses the high bits of a place.
    #[test]
    fn a_class_of_each_width_of_link_takes_and_gives_every_chunk() {
        // The interpreter reads the places a link reaches, which are the same code at a few
        // hundred chunks as at the most a width names; the bounds are the native run's.
        let most = |count: usize| if cfg!(miri) { count.min(300) } else { count };
        every_chunk_of_a_wide_class::<Cell<u32>, u8>(255);
        every_chunk_of_a_wide_class::<Cell<u32>, u16>(300);
        every_chunk_of_a_wide_class::<Cell<u32>, u16>(most(65_535));
        every_chunk_of_a_wide_class::<Cell<u32>, u32>(most(65_536));
        every_chunk_of_a_wide_class::<NativeHead, u8>(255);
        every_chunk_of_a_wide_class::<NativeHead, u16>(most(65_535));
        every_chunk_of_a_wide_class::<AtomicU32, u16>(most(65_535));
    }

    /// A class of no chunk over zero bytes takes and gives nothing and writes nothing. Turned red
    /// by a take that reads a link of a class of none.
    #[test]
    fn a_class_of_no_chunk_takes_and_gives_nothing() {
        let mut span = Span::of(16, 0);
        // SAFETY: zero bytes of a record, which outlive the class in the test.
        let none = unsafe { Local::at(span.base()) };
        assert_eq!((none.take(), none.give(ChunkId::FIRST)), (None, false));
        assert_eq!(
            (none.capacity(), none.held(), none.has_free()),
            (0, 0, false)
        );
        assert!(
            span.blocks().iter().all(|block| block.0 == [0; 16]),
            "nothing written"
        );
    }

    /// A class of no chunk over a record in memory nothing writes, a `static` as the table a lender
    /// that refused hands out, answers every call from its shape, in each form of its head. Turned
    /// red under Miri by a call that reaches the record as a whole reference, which would lend the
    /// list's head, a cell, as memory a write may go through (`SharedChunks::shape`).
    #[test]
    fn a_class_of_no_chunk_over_memory_nothing_writes_is_read_by_its_shape() {
        fn read_by_its_shape<H: HeadWord, K: LinkWord>(none: SharedChunks<H, K>) {
            let place = none.record();
            assert_eq!((none.take(), none.take_place()), (None, None));
            assert!(!none.give(ChunkId::FIRST) && !none.give_place(place));
            assert_eq!(
                (none.place(ChunkId::FIRST), none.id_of(place)),
                (None, None)
            );
            assert_eq!(
                (none.size(), none.capacity(), none.held(), none.has_free()),
                (0, 0, 0, false)
            );
        }
        static NONE: Block = Block([0; 16]);
        let record = NonNull::from(&NONE).cast::<u8>();
        // SAFETY: zero bytes of a record, which live as long as the program.
        read_by_its_shape(unsafe { Local::at(record) });
        // SAFETY: as above.
        read_by_its_shape(unsafe { Native::at(record) });
        // SAFETY: as above.
        read_by_its_shape(unsafe { Narrow::at(record) });
    }

    fn chunks_apart<H: HeadWord>() {
        let record = CHUNK_ALIGN * 2;
        let links = SharedChunks::<H>::links_bytes(3).expect("a shape");
        let gap = 4 * CHUNK_ALIGN;
        let mut span = Span::of(record + gap + links + 3 * 12, 0);
        let base = span.base();
        let head = record + gap;
        // SAFETY: bytes of the span, which holds the record, the gap, the links and the chunks.
        let (links_at, chunks) = unsafe {
            (
                NonNull::new_unchecked(base.as_ptr().add(head)),
                NonNull::new_unchecked(base.as_ptr().add(head + links)),
            )
        };
        // SAFETY: the record, then past the gap the links and the chunks, of one zeroed span that
        // outlives the class in the test, each on the chunks' alignment.
        let class = unsafe { SharedChunks::<H>::shape_zeroed(base, links_at, chunks, 12, 3) };
        assert_eq!(
            class.place(ChunkId::FIRST),
            Some(chunks),
            "where the record says"
        );
        assert_eq!(all_taken(&class), [0, 1, 2], "every chunk free, in order");
        let last = class
            .place(ChunkId::linked(2).expect("a chunk"))
            .expect("a chunk");
        assert_eq!(
            last.as_ptr() as usize,
            chunks.as_ptr() as usize + 24,
            "the chunks one after another"
        );
        assert_eq!(class.id_of(last), ChunkId::linked(2));
        assert!(class.give_place(last) && class.give(ChunkId::FIRST));
        assert_eq!(class.held(), 1);
        let between = &span.blocks()[record / CHUNK_ALIGN..head / CHUNK_ALIGN];
        assert!(
            between.iter().all(|block| block.0 == [0; 16]),
            "nothing written between the record and the links"
        );
        assert!(
            span.blocks()[head / CHUNK_ALIGN..(head + links) / CHUNK_ALIGN]
                .iter()
                .any(|block| block.0 != [0; 16]),
            "the links held and given back are where the record says"
        );
    }

    /// A class whose links and chunks lie apart from its record, further on in the same memory,
    /// takes and gives them where the record says, in every form of its head, and writes nothing
    /// between its record and its links. Turned red by a link read after the record
    /// (`SharedChunks::links` adding the record's own bytes and not the place it holds), or a
    /// chunk found after the links (`SharedChunks::chunk`).
    #[test]
    fn a_class_finds_its_links_and_chunks_where_its_record_says() {
        chunks_apart::<Cell<u32>>();
        chunks_apart::<NativeHead>();
        chunks_apart::<AtomicU32>();
    }

    /// A record is one layout in every form of its head: a span laid by the shape of one task's
    /// class is taken from by an atomic head's, every chunk free in order. Turned red by a form
    /// whose list is not eight bytes, or whose zeros are not every chunk free.
    #[test]
    fn a_record_is_one_layout_in_every_form_of_its_head() {
        assert_eq!(
            [Local::RECORD, Native::RECORD, Narrow::RECORD],
            [CLASS_RECORD; 3]
        );
        let mut span = Span::of(Local::span(8, 3).expect("a shape"), 0);
        let _laid: Local = laid_as(&mut span, 8, 3, true);
        // SAFETY: a record laid above, of the one layout, which outlives the class in the test.
        let native = unsafe { Native::at(span.base()) };
        assert_eq!(all_taken(&native), [0, 1, 2]);
        assert_eq!(native.held(), 3);
        assert!(native.give(ChunkId::FIRST));
        assert_eq!(native.held(), 2, "the count in the head");
    }

    /// A 32-bit head names at most 65,535 chunks, its chunk's half; a class of that many is laid,
    /// and one more refused. Turned red by a head's bound that lets the place past the last leave
    /// the chunk's half.
    #[test]
    fn a_narrow_head_refuses_more_chunks_than_its_half_names() {
        assert_eq!(<AtomicU32 as HeadWord>::MOST, 65_535);
        assert!(Narrow::span(4, 65_535).is_some());
        assert_eq!(Narrow::span(4, 65_536), None, "past the chunk's half");
        assert!(
            SharedChunks::<NativeHead, u32>::span(4, 65_536).is_some(),
            "a 64-bit head names more"
        );
    }

    /// A 32-bit head whose tag went round its half many times still names its chunks: they are
    /// taken first to last and given back last first. Turned red by a tag whose carry reaches the
    /// chunk's half.
    #[test]
    fn a_narrow_heads_tag_goes_round_its_half_alone() {
        let (_span, class) = class_of::<AtomicU32>(8, 2);
        // The interpreter reads the take and the give, which are the same at every turn; the tag's
        // way round its half is the native run's.
        let turns = if cfg!(miri) { 1_000 } else { 70_000 };
        for _ in 0..turns {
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

        /// Two threads that take at once from a class of two are each answered, never with one
        /// chunk, and both chunks are free again once they give them back. Turned red by a take
        /// whose swap is a load and a store, which hands one chunk to both.
        #[test]
        fn two_threads_never_take_one_chunk() {
            check(|| {
                let (_span, class) = class_of::<NativeHead>(8, 2);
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

        fn stale_heads_are_refused<H: HeadWord + Sync + 'static>() {
            check(|| {
                let (_span, class) = class_of::<H>(8, 3);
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
                let (_span, class) = class_of::<NativeHead>(8, 1);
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

        /// Two threads that give back one chunk at once, as a handle copied and dropped on both
        /// does, are answered once: one give takes the chunk back, the other is refused, and the
        /// chunk is free once. Turned red by a give that reads the held mark and then writes its
        /// link, which lets both on and links the chunk twice.
        #[test]
        fn two_gives_of_one_chunk_at_once_take_it_back_once() {
            check(|| {
                let (_span, class) = class_of::<NativeHead>(8, 2);
                let id = class.take().expect("two chunks");
                let given = scope(|threads| {
                    let one = threads.spawn(move || class.give(id));
                    let other = threads.spawn(move || class.give(id));
                    (one.join(), other.join())
                });
                assert_ne!(given.0, given.1, "one give of two: {given:?}");
                assert_eq!(class.held(), 0);
                assert_eq!(all_taken(&class), [0, 1], "each chunk free once");
            });
        }

        /// The count of chunks held is the takes less the gives once the threads are done. Turned
        /// red by a count changed with a load and a store, which loses one of two at once.
        #[test]
        fn the_held_count_is_the_takes_less_the_gives() {
            check(|| {
                let (_span, class) = class_of::<NativeHead>(8, 3);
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
