// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A good-fit allocator over one span of memory: two-level segregated fit (TLSF; M. Masmano,
//! I. Ripoll, A. Crespo, J. Real, "TLSF: a new dynamic memory allocator for real-time systems",
//! ECRTS 2004), its blocks joined by boundary tags (D. E. Knuth, The Art of Computer Programming,
//! vol. 1, 2.5).
//!
//! # Classes
//!
//! A free block lies on the list of its size class. A size of `g` granules ([`GRANULE`]) at or
//! past `SMALL = 1 << (SLI + SHIFT)` granules is in first-level class `t - (SLI + SHIFT) + 1`,
//! `t` its highest bit, and in the second-level class its next `SLI` bits name; a smaller one is
//! in first-level class 0, in linear classes `1 << SHIFT` granules wide. A bitmap of the lists
//! that hold a block at each level finds the first list whose every block holds a request in a
//! constant number of steps, a take and a give are a constant number of list steps, and a request
//! is rounded up by less than one class: `1 / (1 << SLI)` of its size past `SMALL`.
//!
//! The constant-time search skips the request's own class, whose blocks may be smaller than the
//! request. Before it refuses, a take walks that one list ([`Tlsf::take`]): a refusal means no
//! free block holds the request, and the walk is paid only on the way to one.
//!
//! # Blocks
//!
//! Every block is a whole number of granules, at least [`LEAST_BLOCK`], and starts with a head
//! of one granule. The head's second word ([`SIZE_WORD_AT`]) is the block's size less its head,
//! in bytes: the room a holder has after the head, so a holder that keeps its room in that word
//! reads it there. Its low bits are the allocator's two flags (the block is free; the block
//! before it is free) and its top [`HOLDER_BITS`] bits its holder's, written with the size when
//! the block is taken ([`Tlsf::take_holding`]), never read by the allocator and cleared when the
//! block comes back. The word is read and written as an atomic one: the allocator marks a held
//! block's word when the block before it is given back, while the block's holder may be reading
//! it. The head's first word and everything after the head are the holder's. A free
//! block holds the two links of its list after its head and its size again in its last word, the
//! tag the block after it reads to join it, so a held block carries nothing past its head and no
//! two free blocks ever touch.
//!
//! # The untouched tail
//!
//! The blocks lie from the area's start up to the first granule no block has reached; the rest of
//! the area is free and unwritten, the top chunk of D. Lea's allocator (dlmalloc). Laying the
//! allocator writes nothing in the area, a take its lists cannot answer cuts its block from the
//! tail's front, and a block given back that ends where the tail starts goes back to the tail,
//! joined with the free block before it. So the block before the tail is always held, no free
//! block's tag is read past it, and an area of which little was ever taken holds no page past
//! what was: the tail is a bound, not a block, and costs no list step.
//!
//! An area whose memory is committed in parts ([`LateRows`]) ends its tail where what is committed
//! does ([`Tlsf::end_at_committed`]), so every take meets that end as it meets the area's, and only
//! one that would be refused for it asks for more ([`Tlsf::take_reaching`]).
//!
//! # Control
//!
//! The lists' heads and the second-level bitmaps lie where the holder places them
//! ([`Tlsf::new`], [`Tlsf::control_bytes`]): before the area in the same span, or apart from
//! it, beside what the holder writes first, so a fresh area costs no page of its own. Links and
//! heads are granule indices of 32 bits.
//!
//! The control is not written when the allocator is laid, and may hold any bytes: the first-level
//! bitmap, which the allocator holds itself, says which second-level bitmaps stand, and one that
//! stands says which heads do. Neither is read before that, so a line of the control is written
//! with the first free block of a class that lies in it.
//!
//! # Spans joined
//!
//! An area may take on spans that lie below it, one after another, and give each up again
//! (`spans`): the blocks are counted from below the lowest then, and where the first of them lies is
//! the holder's to keep ([`Spans`]).

use core::mem::size_of;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::late_commit::LateRows;

mod spans;
pub use spans::Spans;

/// The unit every block is cut in and aligned to.
pub const GRANULE: usize = 16;

/// The least block: a head, the two links of a free block and its tag.
pub const LEAST_BLOCK: usize = 2 * GRANULE;

/// The high bits of a block's size word that are its holder's.
pub const HOLDER_BITS: u32 = 4;

/// Where a block's size word lies in its head.
pub const SIZE_WORD_AT: usize = size_of::<usize>();

const FREE: usize = 1;
const PREV_FREE: usize = 2;
const SIZE_MASK: usize = (usize::MAX >> HOLDER_BITS) & !(GRANULE - 1);
const NONE: u32 = u32::MAX;
const WORD: usize = size_of::<usize>();
const LINKS_AT: usize = GRANULE;
const LEAST: u32 = (LEAST_BLOCK / GRANULE) as u32;

/// The allocator over one span: `SLI` the bits of its second level, `SHIFT` the width of its
/// linear classes in bits of granules. Reached by one holder at a time (`&mut`).
#[derive(Debug)]
pub struct Tlsf<const SLI: u32, const SHIFT: u32> {
    /// The first granule of the blocks, after the control.
    area: NonNull<u8>,
    /// The granules of the area, the blocks' and the untouched tail's: those committed, where the
    /// holder commits the area in parts ([`Self::end_at_committed`]).
    granules: u32,
    /// The first granule no block has reached: the untouched tail runs from it to the area's end.
    fresh: u32,
    /// The second-level bitmaps, one per first-level class, then the lists' heads.
    control: NonNull<u32>,
    first_levels: u32,
    first_bitmap: u32,
    free: usize,
    /// The list and bitmap steps taken so far, which the replay reads as a worst-case time that
    /// no machine's clock moves.
    #[cfg(test)]
    pub(crate) steps: u64,
}

// SAFETY: the allocator owns its span alone; moving it to another thread moves that ownership.
unsafe impl<const SLI: u32, const SHIFT: u32> Send for Tlsf<SLI, SHIFT> {}

impl<const SLI: u32, const SHIFT: u32> Tlsf<SLI, SHIFT> {
    const SECOND: u32 = 1 << SLI;
    const SMALL_BITS: u32 = SLI + SHIFT;
    const SMALL: u32 = 1 << (SLI + SHIFT);
    // A second level of more lists than its bitmap's bits, or classes past 32 bits, is no class.
    const VALID: () = assert!(SLI >= 1 && SLI <= 5 && SLI + SHIFT < 16);

    /// The first-level classes of an area of `granules` granules.
    const fn first_levels_of(granules: u32) -> u32 {
        if granules < Self::SMALL {
            1
        } else {
            let top = 31 - granules.leading_zeros();
            top - Self::SMALL_BITS + 2
        }
    }

    /// The bytes the control of an area of `bytes` bytes takes, in whole granules: no less for an
    /// area of fewer, so a holder that carves both from one span sizes the control by the span.
    pub const fn control_bytes(bytes: usize) -> usize {
        let granules = bytes / GRANULE;
        let granules = if granules > (NONE - 1) as usize {
            NONE - 1
        } else {
            granules as u32
        };
        Self::control_of(Self::first_levels_of(granules))
    }

    /// The bytes of a control of `first_levels` classes.
    const fn control_of(first_levels: u32) -> usize {
        let first = first_levels as usize;
        let words = first + (first << SLI);
        (words * size_of::<u32>()).div_ceil(GRANULE) * GRANULE
    }

    /// The allocator of the area of `bytes` bytes at `area`, from its first granule, its control
    /// at `control` ([`Self::control_bytes`] of `bytes`), every byte of the area free and none
    /// of it or of the control written; `None` for a control not aligned to its words, or an area of no least block.
    ///
    /// # Safety
    /// The control's bytes and the area's are valid for reads and writes, apart from each other,
    /// reached by nothing else while the allocator lives, and outlive it and every block taken.
    // One body for every arena an image lays: its callers are many and each lays once.
    #[inline(never)]
    pub unsafe fn new(control: NonNull<u8>, area: NonNull<u8>, bytes: usize) -> Option<Self> {
        let () = Self::VALID;
        if !(control.as_ptr() as usize).is_multiple_of(size_of::<u32>()) {
            return None;
        }
        let skip = area.as_ptr().align_offset(GRANULE);
        let bytes = bytes.checked_sub(skip)?;
        let granules = u32::try_from(bytes / GRANULE).ok().filter(|&g| g < NONE)?;
        if granules < LEAST {
            return None;
        }
        // SAFETY: `skip` is inside the area, which is at least `skip` bytes.
        let area = unsafe { area.add(skip) };
        let first_levels = Self::first_levels_of(granules);
        Some(Self {
            area,
            granules,
            fresh: 0,
            control: control.cast::<u32>(),
            first_levels,
            first_bitmap: 0,
            free: 0,
            #[cfg(test)]
            steps: 0,
        })
    }

    /// Where the blocks start: a block lies a whole number of granules past it.
    pub const fn area(&self) -> NonNull<u8> {
        self.area
    }

    /// Where the control starts: what a holder that laid it at the front of a span of another
    /// arena's gives that span back by.
    pub const fn base(&self) -> NonNull<u8> {
        self.control.cast()
    }

    /// Call `each` with every block, its bytes and whether it is free, in the order they lie, the
    /// untouched tail last as one free block.
    pub fn each_block(&self, each: &mut dyn FnMut(NonNull<u8>, usize, bool)) {
        self.each_block_from(0, each);
    }

    /// [`Self::each_block`] of an area whose first block is the granule `first` ([`Spans::low`]).
    pub fn each_block_from(&self, first: u32, each: &mut dyn FnMut(NonNull<u8>, usize, bool)) {
        let mut at = first;
        while at < self.fresh {
            // SAFETY: the blocks lie one after another from the area's start, each as long as its
            // head says, so this one is a block's start.
            let (granules, free) = unsafe { (self.granules_of(at), self.is_free(at)) };
            each(self.place(at), granules as usize * GRANULE, free);
            at += granules;
        }
        if self.fresh < self.granules {
            each(self.place(self.fresh), self.tail_bytes(), true);
        }
    }

    /// The bytes of the block at `place`, its head among them.
    ///
    /// # Safety
    /// `place` is the start of a block, as [`Self::take`] or [`Self::each_block`] answered it.
    pub unsafe fn bytes_of(&self, place: NonNull<u8>) -> usize {
        let offset = (place.as_ptr() as usize).wrapping_sub(self.area.as_ptr() as usize);
        // SAFETY: the caller's.
        unsafe { self.granules_of((offset / GRANULE) as u32) as usize * GRANULE }
    }

    /// The bytes of the untouched tail.
    fn tail_bytes(&self) -> usize {
        (self.granules - self.fresh) as usize * GRANULE
    }

    /// The block that starts at `place`: its bytes and whether it is free, the untouched tail one free
    /// block; `None` at the area's end.
    ///
    /// # Safety
    /// A block starts there, or the one before it ends there.
    pub unsafe fn block_at(&self, place: NonNull<u8>) -> Option<(usize, bool)> {
        let block = self.index_of(place);
        if block >= self.fresh {
            return (block < self.granules).then(|| (self.tail_bytes(), true));
        }
        // SAFETY: the caller's.
        unsafe {
            Some((
                self.granules_of(block) as usize * GRANULE,
                self.is_free(block),
            ))
        }
    }

    /// Where the free block before the held one at `place` starts, or `place` where none lies there.
    ///
    /// # Safety
    /// A held block starts there.
    pub unsafe fn free_before(&self, place: NonNull<u8>) -> NonNull<u8> {
        // SAFETY: the caller's; the tag of a free block is its last word.
        unsafe {
            let word = self.size_word(self.index_of(place)).load(Ordering::Relaxed);
            if word & PREV_FREE == 0 {
                return place;
            }
            place.sub(place.sub(WORD).cast::<usize>().read())
        }
    }

    /// A free block of the longest class that has one, the untouched tail none.
    pub fn long_free(&self) -> Option<NonNull<u8>> {
        let first = 31u32.checked_sub(self.first_bitmap.leading_zeros())?;
        // SAFETY: a class the bitmaps say has a list, which holds a block.
        let block = unsafe {
            let second = 31 - self.second_bitmap(first).read().leading_zeros();
            self.head(first, second).read()
        };
        Some(self.place(block))
    }

    /// Move the held block past the free one at `hole` down over it, and answer its bytes: it starts at
    /// `hole` after, and the bytes that were free past it, joined with those free there.
    ///
    /// # Safety
    /// A free block starts at `hole` and is not the untouched tail; the block past it is its holder's
    /// bytes alone, read and written by nothing while this runs, and reached where it lies after.
    pub unsafe fn slide(&mut self, hole: NonNull<u8>) -> usize {
        let at = self.index_of(hole);
        // SAFETY: the caller's; the block after a free one is held. The free block is off its list before
        // the held one is written over it, and the granules it had lie after that one from there: a held
        // block of their own, its head written, which is given back.
        unsafe {
            let free = self.granules_of(at);
            let from = at + free;
            let word = self.size_word(from).load(Ordering::Relaxed);
            let held = granules_in(word);
            self.remove(at, free);
            core::ptr::copy(
                self.area_at(from),
                self.area_at(at),
                held as usize * GRANULE,
            );
            self.size_word(at)
                .store(word & !PREV_FREE, Ordering::Relaxed);
            self.size_word(at + held)
                .store(room_of(free), Ordering::Relaxed);
            let _ = self.give(self.place(at + held));
            held as usize * GRANULE
        }
    }

    /// The bytes from the area's start that blocks have reached, up to the untouched tail: what a
    /// holder that commits the area in parts must have committed.
    pub fn reached_bytes(&self) -> usize {
        self.fresh as usize * GRANULE
    }

    /// The bytes of the free blocks and of the untouched tail.
    pub fn free_bytes(&self) -> usize {
        self.free + self.tail_bytes()
    }

    /// The bytes of the blocks, free and held.
    pub fn area_bytes(&self) -> usize {
        self.granules as usize * GRANULE
    }

    /// A block of at least `bytes` bytes, its head among them, and the bytes it has; `None`
    /// exactly when no free block holds them, and for no bytes.
    pub fn take(&mut self, bytes: usize) -> Option<(NonNull<u8>, usize)> {
        self.take_holding(bytes, 0)
    }

    /// [`Self::take`], the block's size word written with the holder's bits `holder` beside its
    /// size, so a holder that marks what it keeps in the block never writes the word the
    /// allocator marks too. Bits outside the top [`HOLDER_BITS`] are not written.
    // Out of line, as [`Self::give`]: an image with two arenas of one type has one body of each.
    #[inline(never)]
    pub fn take_holding(&mut self, bytes: usize, holder: usize) -> Option<(NonNull<u8>, usize)> {
        if bytes == 0 {
            return None;
        }
        let granules = u32::try_from(bytes.div_ceil(GRANULE)).ok()?.max(LEAST);
        if granules > self.granules {
            return None;
        }
        let found = match self.search_class(granules) {
            Some((first, second)) => self.find(first, second),
            None => None,
        };
        let block = match found {
            Some(block) => block,
            None if granules <= self.granules - self.fresh => {
                return Some(self.cut_from_tail(granules, holder));
            }
            None => self.walk(granules)?,
        };
        // SAFETY: a free block of the lists, that long.
        Some(unsafe { self.cut_free(block, granules, holder) })
    }

    /// [`Self::take`] of a free block alone, the untouched tail left as it is: `None` where no free
    /// block holds the bytes, though the tail does.
    pub fn take_hole(&mut self, bytes: usize) -> Option<(NonNull<u8>, usize)> {
        // An area that ends where blocks have reached has no tail to cut.
        let ends = core::mem::replace(&mut self.granules, self.fresh);
        let taken = self.take(bytes);
        self.granules = ends;
        taken
    }

    /// A block of `granules` cut from the front of the free block `block`, and the bytes it has: the
    /// whole of it where what is left after it is less than a least block.
    ///
    /// # Safety
    /// `block` is a free block of at least `granules`, on its list.
    #[inline(always)]
    unsafe fn cut_free(
        &mut self,
        block: u32,
        granules: u32,
        holder: usize,
    ) -> (NonNull<u8>, usize) {
        // SAFETY: the caller's.
        let had = unsafe { self.granules_of(block) };
        // SAFETY: as above.
        unsafe { self.remove(block, had) };
        let held = if had - granules >= LEAST {
            // SAFETY: the rest is inside the block taken, its own block from here; the block
            // before it is held.
            unsafe { self.lay_free(block + granules, had - granules) };
            granules
        } else {
            // SAFETY: the block after a free one is held, its head written.
            unsafe { self.set_prev_free(block + had, false) };
            had
        };
        // SAFETY: the block's head; the block before a free block is held, and no holder has the
        // block yet.
        unsafe {
            self.size_word(block).store(
                room_of(held) | (holder & !(usize::MAX >> HOLDER_BITS)),
                Ordering::Relaxed,
            )
        };
        (self.place(block), held as usize * GRANULE)
    }

    /// Count the blocks from `base`, a granule below the area, instead of from the area's start:
    /// which granule the area starts at then, or `None`, changing nothing, where `base` lies on no
    /// granule below it or too far for one block to reach across. A block of all that is counted then
    /// has a class where the control's `control` bytes hold it. Asked before a block is taken.
    ///
    /// # Safety
    /// The control has so many bytes.
    unsafe fn count_from(&mut self, base: NonNull<u8>, control: usize) -> Option<u32> {
        let below = (self.area.as_ptr() as usize).checked_sub(base.as_ptr() as usize)?;
        let own = u32::try_from(below / GRANULE).ok()?;
        let granules = self.granules.checked_add(own).filter(|&all| all < NONE)?;
        if self.fresh != 0 || !below.is_multiple_of(GRANULE) || below > SIZE_MASK {
            return None;
        }
        (self.area, self.granules, self.fresh) = (base, granules, own);
        // No block was laid, so nothing of the control was written.
        let levels = Self::first_levels_of(granules);
        if levels > self.first_levels && Self::control_of(levels) <= control {
            self.first_levels = levels;
        }
        Some(own)
    }

    /// The granules of the longest block the lists have a class for.
    pub const fn longest(&self) -> u32 {
        match 1u32.checked_shl(self.first_levels + Self::SMALL_BITS - 1) {
            Some(past) => past - 1,
            None => NONE - 1,
        }
    }

    /// Which granule the area counts `place` as.
    fn index_of(&self, place: NonNull<u8>) -> u32 {
        ((place.as_ptr() as usize).wrapping_sub(self.area.as_ptr() as usize) / GRANULE) as u32
    }

    /// [`Self::take`] of a block no span joined holds: at the granule `own`, the area's start, or
    /// past it. The first free block that long, by a walk of the blocks.
    ///
    /// # Safety
    /// `own` is where the area's own blocks start ([`Spans::own`]).
    pub unsafe fn take_past(&mut self, own: u32, bytes: usize) -> Option<(NonNull<u8>, usize)> {
        let granules = u32::try_from(bytes.div_ceil(GRANULE)).ok()?.max(LEAST);
        if granules <= self.granules - self.fresh {
            return Some(self.cut_from_tail(granules, 0));
        }
        let mut at = own;
        while at < self.fresh {
            // SAFETY: as in [`Self::each_block_from`].
            unsafe {
                let had = self.granules_of(at);
                if self.is_free(at) && had >= granules {
                    return Some(self.cut_part(at, at, at + granules));
                }
                at += had;
            }
        }
        None
    }

    /// A block of `granules` cut from the front of the untouched tail, which holds them, and the
    /// bytes it has: the whole tail where what is left after it is less than a least block. The
    /// block before the tail is held, so the head written is the block's only write.
    fn cut_from_tail(&mut self, granules: u32, holder: usize) -> (NonNull<u8>, usize) {
        self.step();
        let left = self.granules - self.fresh;
        let held = if left - granules < LEAST {
            left
        } else {
            granules
        };
        let block = self.fresh;
        self.fresh += held;
        // SAFETY: the tail's front granule, inside the area; no holder has it yet.
        unsafe {
            self.size_word(block).store(
                room_of(held) | (holder & !(usize::MAX >> HOLDER_BITS)),
                Ordering::Relaxed,
            )
        };
        (self.place(block), held as usize * GRANULE)
    }

    /// End the untouched tail where what `late` says is committed of the area does, the area lying in
    /// the column of `room` bytes that starts at `rows` and ending with it. No take reaches past
    /// there until [`Self::take_reaching`] commits more.
    ///
    /// # Safety
    /// The allocator was made over the column's bytes from the area's start to the column's end
    /// ([`Self::new`]), and `late` is that column's, whose committed part no block has passed.
    pub unsafe fn end_at_committed(&mut self, (rows, room): (NonNull<u8>, usize), late: &LateRows) {
        // By where they end: the blocks may be counted from below the column ([`Self::count_from`]).
        let ends = (rows.as_ptr() as usize).saturating_add(late.committed_rows(1, room));
        // At most the granules the area was made of, a `u32`.
        self.granules = (ends.saturating_sub(self.area.as_ptr() as usize) / GRANULE) as u32;
    }

    /// The bytes from `rows`, the start of the column the area lies in, to the untouched tail.
    fn past(&self, rows: NonNull<u8>) -> usize {
        (self.area.as_ptr() as usize)
            .wrapping_add(self.reached_bytes())
            .wrapping_sub(rows.as_ptr() as usize)
    }

    /// [`Self::take_holding`] of an area whose tail ends where it is committed
    /// ([`Self::end_at_committed`]): where that refuses and the column holds the block past what
    /// blocks have reached, the pages it needs are committed and the tail goes on to their end. `None`,
    /// the area as it was, where the column has no room for it or the memory has no page to give.
    ///
    /// # Safety
    /// As [`Self::end_at_committed`]'s, with `late` what the last call of either left; and as
    /// [`LateRows::reach`]'s.
    pub unsafe fn take_reaching(
        &mut self,
        bytes: usize,
        holder: usize,
        (rows, room): (NonNull<u8>, usize),
        late: &mut LateRows,
    ) -> Option<(NonNull<u8>, usize)> {
        let taken = self.take_holding(bytes, holder);
        if taken.is_some() || bytes == 0 {
            return taken;
        }
        let ends = bytes
            .div_ceil(GRANULE)
            .max(LEAST as usize)
            .checked_mul(GRANULE)?
            .checked_add(self.past(rows))?;
        // SAFETY: the caller's: `ends` is within the column.
        if ends > room || !unsafe { late.reach(rows, ends) } {
            return None;
        }
        // SAFETY: the caller's; what is committed only grows.
        unsafe { self.end_at_committed((rows, room), late) };
        self.take_holding(bytes, holder)
    }

    /// Whether `place` lies in the blocks' area.
    pub fn holds(&self, place: NonNull<u8>) -> bool {
        (place.as_ptr() as usize).wrapping_sub(self.area.as_ptr() as usize) < self.area_bytes()
    }

    /// Give back what the held block at `place` has past its first `bytes`; whether that was a block's
    /// length, which it keeps else.
    ///
    /// # Safety
    /// `place` is the start of a block [`Self::take`] handed out, nothing of it read past `bytes` after.
    pub unsafe fn trim(&mut self, place: NonNull<u8>, bytes: usize) -> bool {
        let block = self.index_of(place);
        let keep = (bytes.div_ceil(GRANULE) as u32).max(LEAST);
        // SAFETY: the caller's; what is past the granules kept is a held block of its own from the write
        // of its head, given back at once.
        unsafe {
            let past = self.granules_of(block).saturating_sub(keep);
            if past < LEAST {
                return false;
            }
            let word = self.size_word(block);
            let marks = word.load(Ordering::Relaxed) & !SIZE_MASK;
            word.store(marks | room_of(keep), Ordering::Relaxed);
            self.size_word(block + keep)
                .store(room_of(past), Ordering::Relaxed);
            let _ = self.give(self.place(block + keep));
        }
        true
    }

    /// Give back a block [`Self::take`] handed out, joined with the free blocks beside it, and the
    /// bytes it had; `None`, and nothing changed, for a place that is no granule of the area or a
    /// block free already.
    ///
    /// # Safety
    /// A granule of the area that `place` names is the start of a block `take` handed out, read by
    /// nothing after, or of one given back already.
    #[inline(never)]
    pub unsafe fn give(&mut self, place: NonNull<u8>) -> Option<usize> {
        let offset = (place.as_ptr() as usize).wrapping_sub(self.area.as_ptr() as usize);
        if !offset.is_multiple_of(GRANULE) || offset / GRANULE >= self.fresh as usize {
            return None;
        }
        let block = (offset / GRANULE) as u32;
        // SAFETY: inside the area, at a granule: a head's word.
        let word = unsafe { self.size_word(block).load(Ordering::Relaxed) };
        let granules = granules_in(word);
        if word & FREE != 0 || granules < LEAST || granules > self.fresh - block {
            return None;
        }
        let (mut start, mut total) = (block, granules);
        let next = block + granules;
        // SAFETY: the heads and tags of the blocks beside a held one: a free block's tag is its
        // last word, read only when the head says the block before is free.
        unsafe {
            if next < self.fresh && self.is_free(next) {
                let more = self.granules_of(next);
                self.remove(next, more);
                total += more;
            }
            if word & PREV_FREE != 0 {
                let before =
                    (self.area_at(block).sub(WORD).cast::<usize>().read() / GRANULE) as u32;
                start = block - before;
                self.remove(start, before);
                total += before;
            }
            if start + total == self.fresh {
                self.fresh = start;
            } else {
                self.lay_free(start, total);
            }
        }
        Some(granules as usize * GRANULE)
    }

    /// The bytes of the largest free block, the untouched tail among them.
    pub fn largest_free(&mut self) -> usize {
        let tail = self.tail_bytes();
        if self.first_bitmap == 0 {
            return tail;
        }
        let first = 31 - self.first_bitmap.leading_zeros();
        // SAFETY: a first-level class the bitmap says holds a list.
        let second = 31 - unsafe { self.second_bitmap(first).read() }.leading_zeros();
        // SAFETY: the list of that class, which holds a block.
        let mut at = unsafe { self.head(first, second).read() };
        let mut most = 0;
        while at != NONE {
            self.step();
            // SAFETY: a free block of that list.
            unsafe {
                most = most.max(self.granules_of(at));
                at = self.links(at).read();
            }
        }
        tail.max(most as usize * GRANULE)
    }

    /// The class of a free block of `granules` granules.
    fn class(granules: u32) -> (u32, u32) {
        if granules < Self::SMALL {
            (0, granules >> SHIFT)
        } else {
            let top = 31 - granules.leading_zeros();
            (
                top - Self::SMALL_BITS + 1,
                (granules >> (top - SLI)) - Self::SECOND,
            )
        }
    }

    /// The first class whose every block holds `granules` granules; `None` past the classes.
    fn search_class(&self, granules: u32) -> Option<(u32, u32)> {
        let width = if granules < Self::SMALL {
            1 << SHIFT
        } else {
            1 << ((31 - granules.leading_zeros()) - SLI)
        };
        let (first, second) = Self::class(granules.checked_add(width - 1)?);
        (first < self.first_levels).then_some((first, second))
    }

    /// The first block of the first list at or past class (`first`, `second`) that holds one.
    fn find(&mut self, first: u32, second: u32) -> Option<u32> {
        self.step();
        // SAFETY: a first-level class under the count.
        let here = unsafe { self.lists_of(first) } & (u32::MAX << second);
        let (first, seconds) = if here != 0 {
            (first, here)
        } else {
            let above = self.first_bitmap & u32::MAX.checked_shl(first + 1).unwrap_or(0);
            if above == 0 {
                return None;
            }
            let first = above.trailing_zeros();
            // SAFETY: as above.
            (first, unsafe { self.second_bitmap(first).read() })
        };
        // SAFETY: a list the bitmap says holds a block.
        Some(unsafe { self.head(first, seconds.trailing_zeros()).read() })
    }

    /// A block of the request's own class that holds it, which the constant-time search skips.
    fn walk(&mut self, granules: u32) -> Option<u32> {
        let (first, second) = Self::class(granules);
        if first >= self.first_levels {
            return None;
        }
        // SAFETY: a class under the count.
        let mut at = unsafe { self.first_of(first, second) };
        while at != NONE {
            self.step();
            // SAFETY: a free block of that list.
            unsafe {
                if self.granules_of(at) >= granules {
                    return Some(at);
                }
                at = self.links(at).read();
            }
        }
        None
    }

    #[inline]
    fn step(&mut self) {
        #[cfg(test)]
        {
            self.steps += 1;
        }
    }

    fn place(&self, block: u32) -> NonNull<u8> {
        // SAFETY: a block index under the area's granules.
        unsafe { NonNull::new_unchecked(self.area_at(block)) }
    }

    /// # Safety
    /// `block` is at most the area's granules.
    unsafe fn area_at(&self, block: u32) -> *mut u8 {
        // SAFETY: the caller's.
        unsafe { self.area.as_ptr().add(block as usize * GRANULE) }
    }

    /// # Safety
    /// `block` is a block's start, its head inside the area.
    unsafe fn size_word(&self, block: u32) -> &AtomicUsize {
        // SAFETY: the caller's; a head's second word, aligned to a word, which every access of
        // the allocator's and of a holder's that keeps its bits there makes as an atomic one.
        unsafe { AtomicUsize::from_ptr(self.area_at(block).add(SIZE_WORD_AT).cast::<usize>()) }
    }

    /// # Safety
    /// `block` is a free block's start: its links are `[next, previous]`.
    unsafe fn links(&self, block: u32) -> *mut u32 {
        // SAFETY: the caller's; after the head, aligned.
        unsafe { self.area_at(block).add(LINKS_AT).cast::<u32>() }
    }

    /// # Safety
    /// `block` is a block's start.
    unsafe fn granules_of(&self, block: u32) -> u32 {
        // SAFETY: the caller's.
        granules_in(unsafe { self.size_word(block).load(Ordering::Relaxed) })
    }

    /// # Safety
    /// `block` is a block's start.
    unsafe fn is_free(&self, block: u32) -> bool {
        // SAFETY: the caller's.
        let word = unsafe { self.size_word(block).load(Ordering::Relaxed) };
        word & FREE != 0
    }

    /// # Safety
    /// `block` is a block's start, or the tail's start, which has none.
    unsafe fn set_prev_free(&self, block: u32, free: bool) {
        if block >= self.fresh {
            return;
        }
        // SAFETY: the caller's.
        let word = unsafe { self.size_word(block) };
        // The block may be held: only the allocator's bit is changed, its holder's left as they are.
        // The allocator is the word's one writer (a holder only reads it), so a load and a store
        // mark it as a read-modify-write would, on a core that has none (Cortex-M0).
        let held = word.load(Ordering::Relaxed);
        word.store(
            if free {
                held | PREV_FREE
            } else {
                held & !PREV_FREE
            },
            Ordering::Relaxed,
        );
    }

    /// Write a free block's head and tag, and tell the block after it; the block before it is held.
    /// A block that ends where the tail starts has no block after it to read its tag, so it is
    /// written none.
    ///
    /// # Safety
    /// `granules` granules at `block` lie in the area and are no other block's.
    unsafe fn write_free(&self, block: u32, granules: u32) {
        let bytes = granules as usize * GRANULE;
        // SAFETY: the caller's: the head and the last word of the block.
        unsafe {
            self.size_word(block)
                .store(room_of(granules) | FREE, Ordering::Relaxed);
            if block + granules < self.fresh {
                self.area_at(block + granules)
                    .sub(WORD)
                    .cast::<usize>()
                    .write(bytes);
                self.set_prev_free(block + granules, true);
            }
        }
    }

    /// Make the `granules` granules at `block` a free block on its list: one body for the rest of
    /// a block split and a block joined, out of line.
    ///
    /// # Safety
    /// As [`Self::write_free`]'s; the block is on no list.
    #[inline(never)]
    unsafe fn lay_free(&mut self, block: u32, granules: u32) {
        // SAFETY: the caller's.
        unsafe {
            self.write_free(block, granules);
            self.insert(block, granules);
        }
    }

    /// # Safety
    /// `first` is under the count of first-level classes.
    unsafe fn second_bitmap(&self, first: u32) -> *mut u32 {
        // SAFETY: the caller's.
        unsafe { self.control.as_ptr().add(first as usize) }
    }

    /// The bitmap of the lists of first-level class `first` that hold a block, none for a class
    /// the first-level bitmap says holds none, whose word is not read.
    ///
    /// # Safety
    /// `first` is under the count of first-level classes.
    unsafe fn lists_of(&self, first: u32) -> u32 {
        if self.first_bitmap & (1 << first) == 0 {
            return 0;
        }
        // SAFETY: the caller's; the class holds a block, so its word was written.
        unsafe { self.second_bitmap(first).read() }
    }

    /// The first block of a list, [`NONE`] for one that holds none, whose head is not read.
    ///
    /// # Safety
    /// As [`Self::head`]'s.
    unsafe fn first_of(&self, first: u32, second: u32) -> u32 {
        // SAFETY: the caller's; a list that holds a block had its head written.
        unsafe {
            if self.lists_of(first) & (1 << second) == 0 {
                return NONE;
            }
            self.head(first, second).read()
        }
    }

    /// # Safety
    /// `first` is under the count, `second` under the second level's.
    unsafe fn head(&self, first: u32, second: u32) -> *mut u32 {
        let at = self.first_levels as usize + ((first as usize) << SLI) + second as usize;
        // SAFETY: the caller's.
        unsafe { self.control.as_ptr().add(at) }
    }

    /// # Safety
    /// `block` is a free block of `granules` on no list.
    unsafe fn insert(&mut self, block: u32, granules: u32) {
        self.step();
        let (first, second) = Self::class(granules);
        // SAFETY: the caller's; the class of a block of the area is under the count.
        unsafe {
            let head = self.head(first, second);
            let lists = self.lists_of(first);
            let next = if lists & (1 << second) == 0 {
                NONE
            } else {
                head.read()
            };
            self.links(block).write(next);
            self.links(block).add(1).write(NONE);
            if next != NONE {
                self.links(next).add(1).write(block);
            }
            head.write(block);
            self.second_bitmap(first).write(lists | (1 << second));
        }
        self.first_bitmap |= 1 << first;
        self.free += granules as usize * GRANULE;
    }

    /// # Safety
    /// `block` is a free block of `granules` on its list.
    unsafe fn remove(&mut self, block: u32, granules: u32) {
        self.step();
        let (first, second) = Self::class(granules);
        // SAFETY: the caller's.
        unsafe {
            let next = self.links(block).read();
            let previous = self.links(block).add(1).read();
            if next != NONE {
                self.links(next).add(1).write(previous);
            }
            if previous != NONE {
                self.links(previous).write(next);
            } else if next != NONE {
                self.head(first, second).write(next);
            } else {
                // The list's one block: neither its head nor, for the class's one list, the
                // class's bitmap is read until a block is laid there again.
                let bitmap = self.second_bitmap(first);
                let lists = bitmap.read() & !(1 << second);
                bitmap.write(lists);
                if lists == 0 {
                    self.first_bitmap &= !(1 << first);
                }
            }
        }
        self.free -= granules as usize * GRANULE;
    }

    /// Each free block, its start and its bytes, walked list by list, the untouched tail first.
    #[cfg(test)]
    pub(crate) fn each_free(&self, mut each: impl FnMut(usize, usize)) {
        if self.fresh < self.granules {
            each(self.fresh as usize * GRANULE, self.tail_bytes());
        }
        for first in 0..self.first_levels {
            for second in 0..Self::SECOND {
                // SAFETY: classes under the counts, their lists' free blocks.
                unsafe {
                    let mut at = self.first_of(first, second);
                    while at != NONE {
                        each(
                            at as usize * GRANULE,
                            self.granules_of(at) as usize * GRANULE,
                        );
                        at = self.links(at).read();
                    }
                }
            }
        }
    }

    /// Where the area starts, for a test that reads blocks as offsets.
    #[cfg(test)]
    pub(crate) fn area_start(&self) -> usize {
        self.area.as_ptr() as usize
    }
}

/// The bytes of the block whose size word is `word`, its head among them: what a holder that keeps the
/// block's place alone reads its length by.
pub const fn bytes_in(word: usize) -> usize {
    granules_in(word) as usize * GRANULE
}

/// The size word of a held block of `bytes` bytes, whole granules of them: what a holder that lays a
/// block's contents in a place of no area writes there, for them to be read as a block's are.
pub const fn word_of(bytes: usize) -> usize {
    (bytes / GRANULE).saturating_sub(1) * GRANULE
}

/// The size word of a block of `granules` granules: its bytes less the head.
fn room_of(granules: u32) -> usize {
    (granules as usize - 1) * GRANULE
}

/// The granules of the block whose size word is `word`.
const fn granules_in(word: usize) -> u32 {
    ((word & SIZE_MASK) / GRANULE) as u32 + 1
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod replay;
