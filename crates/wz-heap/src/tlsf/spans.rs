// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Spans joined to an area from below it, and left again ([`Spans`]).
//!
//! The spans lie one after another, each as far from the next as every other, and any of them may be
//! the area's while the rest are somebody else's. What the area has of them lies in *runs*: the blocks
//! of a run lie one after another, and past the last of them is a held block of nobody's, the *gap*,
//! which reaches to the next run, or to the area's own blocks. So a walk crosses from run to run as from
//! block to block, no free block reaches across a gap, and every other step of the allocator reads the
//! blocks as the area's own.
//!
//! A span joined is a run of its own, so it leaves by what lies in it alone. Where a block longer than
//! a span is asked for the gaps between spans that touch are given up ([`Tlsf::close_up`]), and blocks
//! lie across them from then on; a span that leaves such a run parts it in two. The gaps are a list, in
//! the order they lie: each one's second granule names the next.

use core::ptr::NonNull;
use core::sync::atomic::Ordering;

use super::{room_of, Tlsf, GRANULE, LEAST, LEAST_BLOCK, PREV_FREE};

/// The spans an area may join and those it has, by their number from the lowest on, in the granules
/// the area counts from where the lowest starts.
#[derive(Debug)]
pub struct Spans {
    /// The area's first block, and the first of its own.
    low: u32,
    own: u32,
    /// The gap of the lowest run, zero where no span is joined.
    first: u32,
    /// How far apart two spans start, and how much of one is blocks where it is a run of its own.
    stride: u32,
    room: u32,
    /// How many runs there are, and the granules of their blocks.
    runs: u32,
    granules: u32,
    /// The span whose blocks are being cleared, past its number, zero for none: no gap beside it is
    /// given up.
    leaving: u32,
}

impl Spans {
    /// Where the first block of the area lies.
    pub const fn low(&self) -> u32 {
        self.low
    }

    /// Where the area's own blocks start.
    pub const fn own(&self) -> u32 {
        self.own
    }

    /// How many blocks of nobody's lie between the area's.
    pub const fn runs(&self) -> usize {
        self.runs as usize
    }

    /// The bytes of the blocks in the spans joined.
    pub const fn bytes(&self) -> usize {
        self.granules as usize * GRANULE
    }

    /// The most bytes a block has in a span that is a run of its own.
    pub const fn room(&self) -> usize {
        self.room as usize * GRANULE
    }
}

impl<const SLI: u32, const SHIFT: u32> Tlsf<SLI, SHIFT> {
    /// Let the area join spans below it, the lowest at `base`, each `stride` bytes past the one before
    /// it and none of them joined yet, of whose first `room` bytes alone it writes where the span after
    /// one is not joined. `None`, changing nothing, where they do not all lie below the area on its
    /// granules or hold no block. Asked before a block is taken.
    ///
    /// # Safety
    /// The control has `control` bytes, and lies past the spans; so many of them as its classes of a run
    /// of every span take ([`Self::control_bytes`]) let a block reach across as many as are joined.
    pub unsafe fn spans_from(
        &mut self,
        base: NonNull<u8>,
        (stride, room): (usize, usize),
        control: usize,
    ) -> Option<Spans> {
        let granules = |bytes: usize| u32::try_from(bytes / GRANULE).ok();
        let (stride_granules, room) = (granules(stride)?, granules(room)?);
        if !stride.is_multiple_of(GRANULE) || room > stride_granules || room < 2 * LEAST {
            return None;
        }
        // SAFETY: the caller's.
        let own = unsafe { self.count_from(base, control) }?;
        Some(Spans {
            low: own,
            own,
            first: 0,
            stride: stride_granules,
            room: (room - LEAST).min(self.longest()),
            runs: 0,
            granules: 0,
            leaving: 0,
        })
    }

    /// The gap that starts at `gap` names the next one here.
    ///
    /// # Safety
    /// `gap` is a gap's start.
    unsafe fn next_gap(&self, gap: u32) -> *mut u32 {
        // SAFETY: the caller's: a gap is as long as a least block.
        unsafe { self.area_at(gap + 1).cast::<u32>() }
    }

    /// Write the gap at `gap`, which ends where `next` starts and names `after`; `flag` says whether the
    /// block before it is free.
    ///
    /// # Safety
    /// The granules from `gap` to `next` are no block's, two of them the area's to write.
    unsafe fn lay_gap(&self, gap: u32, next: u32, after: u32, flag: usize) {
        // SAFETY: the caller's.
        unsafe {
            self.area_at(gap).write_bytes(0, LEAST_BLOCK);
            self.size_word(gap)
                .store(room_of(next - gap) | flag, Ordering::Relaxed);
            self.next_gap(gap).write(after);
        }
    }

    /// Make the run past the gap `before`, the lowest for zero, the one that starts at `start`, whose gap
    /// is `gap`.
    ///
    /// # Safety
    /// `before` is zero or a gap's start, and nothing but it lies before `start`.
    unsafe fn lead_to(&self, spans: &mut Spans, before: u32, start: u32, gap: u32) {
        if before == 0 {
            (spans.low, spans.first) = (start, gap);
            return;
        }
        // SAFETY: the caller's.
        unsafe {
            let word = self.size_word(before);
            let flag = word.load(Ordering::Relaxed) & PREV_FREE;
            word.store(room_of(start - before) | flag, Ordering::Relaxed);
            self.next_gap(before).write(gap);
        }
    }

    /// The first run that ends past the granule `at`: the gap before it, where it starts and its gap;
    /// zero for no gap, and the area's own start for no run.
    fn around(&self, spans: &Spans, at: u32) -> (u32, u32, u32) {
        let (mut before, mut start, mut gap) = (0, spans.low, spans.first);
        while gap != 0 && gap <= at {
            // SAFETY: a gap of the list.
            unsafe { (before, start, gap) = (gap, self.end_of(gap), self.next_gap(gap).read()) };
        }
        (before, start, gap)
    }

    /// Where the block at `block` ends.
    ///
    /// # Safety
    /// `block` is a block's start.
    unsafe fn end_of(&self, block: u32) -> u32 {
        // SAFETY: the caller's.
        block + unsafe { self.granules_of(block) }
    }

    /// Whether the span `index` is joined.
    pub fn is_joined(&self, spans: &Spans, index: u32) -> bool {
        let (_, start, gap) = self.around(spans, index * spans.stride);
        gap != 0 && start / spans.stride <= index
    }

    /// Join the span `index`, a run of its own, its blocks one free one.
    ///
    /// # Safety
    /// `spans` is what [`Self::spans_from`] answered for this area. The span lies below the area and is
    /// not joined; its first `room` bytes, and those up to the next span's where that one is joined, are
    /// valid for reads and writes and the area's alone until [`Self::leave`]. The area is one allocation
    /// with it.
    #[inline(never)]
    pub unsafe fn join(&mut self, spans: &mut Spans, index: u32) {
        let start = index * spans.stride;
        let gap = start + spans.room;
        let (before, next, after) = self.around(spans, start);
        // SAFETY: the caller's; the gap's head is written before the block it follows is laid.
        unsafe {
            self.lay_gap(gap, next, after, 0);
            self.lead_to(spans, before, start, gap);
            self.lay_free(start, spans.room);
        }
        spans.runs += 1;
        spans.granules += spans.room;
    }

    /// [`Tlsf::take`] of a block cut from the end of a free one, so what is left of a run grows with the
    /// spans that join below it. `None` where no block given back is so long, whatever the untouched tail
    /// has.
    #[inline(never)]
    pub fn take_from_end(&mut self, bytes: usize) -> Option<(NonNull<u8>, usize)> {
        let granules = u32::try_from(bytes.div_ceil(GRANULE)).ok()?.max(LEAST);
        let (first, second) = self.search_class(granules)?;
        let block = match self.find(first, second) {
            Some(block) => block,
            None => self.walk(granules)?,
        };
        // SAFETY: a free block of the lists, that long.
        unsafe {
            let ends = self.end_of(block);
            Some(self.cut_part(block, ends - granules, ends))
        }
    }

    /// [`Self::hold_part`] of a block a take found: the block it answers, and the bytes it has.
    ///
    /// # Safety
    /// As its.
    #[inline(always)]
    pub(super) unsafe fn cut_part(
        &mut self,
        block: u32,
        from: u32,
        to: u32,
    ) -> (NonNull<u8>, usize) {
        // SAFETY: the caller's.
        unsafe {
            let at = self.hold_part(block, from, to);
            (self.place(at), self.granules_of(at) as usize * GRANULE)
        }
    }

    /// Give up each gap between two spans that touch, so a block may lie across them: whether there was
    /// one. None beside a span that is being cleared ([`Self::hold_span`]).
    ///
    /// # Safety
    /// As [`Self::join`]'s, of every span joined.
    #[inline(never)]
    pub unsafe fn close_up(&mut self, spans: &mut Spans) -> bool {
        let (mut before, mut start, mut gap) = (0, spans.low, spans.first);
        let runs = spans.runs;
        while gap != 0 {
            let of = gap / spans.stride;
            // SAFETY: a gap of the list; one given up is a held block of the allocator's own.
            unsafe {
                let (past, after) = (self.end_of(gap), self.next_gap(gap).read());
                let touch = after != 0 && past / spans.stride == of + 1;
                let leaves = spans.leaving == of + 1 || spans.leaving == of + 2;
                if touch && !leaves && after - start <= self.longest() {
                    self.lead_to(spans, before, start, after);
                    let _ = self.give(self.place(gap));
                    spans.runs -= 1;
                    spans.granules += past - gap;
                } else {
                    (before, start) = (gap, past);
                }
                gap = after;
            }
        }
        spans.runs != runs
    }

    /// Hold every free byte of the span `index`, telling `held` each block held here, and answer where the
    /// first block that lies in it starts and the last ends; the bytes of a free block past the span's
    /// stay free. `None` for a span not joined. Until it leaves ([`Self::leave`]) or stays
    /// ([`Self::stays`]) its runs are closed up with no other.
    ///
    /// # Safety
    /// As [`Self::join`]'s, of every span joined.
    pub unsafe fn hold_span(
        &mut self,
        spans: &mut Spans,
        index: u32,
        held: &mut dyn FnMut(NonNull<u8>),
    ) -> Option<(NonNull<u8>, NonNull<u8>)> {
        let at = index * spans.stride;
        let (_, start, gap) = self.around(spans, at);
        if gap == 0 || start / spans.stride > index {
            return None;
        }
        spans.leaving = index + 1;
        let from = if start < at {
            Self::end_before(spans, index)
        } else {
            start
        };
        let to = gap.min(at + spans.stride);
        let mut block = start;
        // SAFETY: the blocks of a run lie one after another up to its gap, and `from` lies before that.
        unsafe {
            while self.end_of(block) <= from {
                block = self.end_of(block);
            }
        }
        let mut first = None;
        while block < to {
            // SAFETY: as above.
            unsafe {
                if self.is_free(block) {
                    block = self.hold_part(block, from, to);
                    held(self.place(block));
                }
                first = first.or(Some(block));
                block = self.end_of(block);
            }
        }
        Some((self.place(first?), self.place(block)))
    }

    /// Where the run before the span `index` ends once that span is no part of it.
    fn end_before(spans: &Spans, index: u32) -> u32 {
        (index - 1) * spans.stride + spans.room
    }

    /// Hold the free block at `block` from `from` to `to`, what lies past either staying free where it is
    /// as long as a least block: where the held one starts.
    ///
    /// # Safety
    /// The block is on its list, and some of it lies from `from` to `to`.
    // Out of line: a span held, and a take that a span's block answers, cut theirs through this one body.
    #[inline(never)]
    unsafe fn hold_part(&mut self, block: u32, from: u32, to: u32) -> u32 {
        let block_or_none = |granules: u32| if granules < LEAST { 0 } else { granules };
        // SAFETY: the caller's: the block is taken off its list before a part of it is laid on one, each
        // part between two held blocks.
        unsafe {
            let had = self.granules_of(block);
            self.remove(block, had);
            let rest = (block + had).saturating_sub(to).min(had - LEAST);
            let rest = block_or_none(rest);
            let lead = from.saturating_sub(block).min(had - rest - LEAST);
            let lead = block_or_none(lead);
            let (at, held) = (block + lead, had - lead - rest);
            self.size_word(at).store(room_of(held), Ordering::Relaxed);
            if rest == 0 {
                self.set_prev_free(at + held, false);
            } else {
                self.lay_free(at + held, rest);
            }
            if lead != 0 {
                self.lay_free(block, lead);
            }
            at
        }
    }

    /// The span [`Self::hold_span`] held stays joined.
    pub fn stays(&self, spans: &mut Spans) {
        spans.leaving = 0;
    }

    /// Give up the span `index`, whose bytes are the caller's again: the blocks before it and those past
    /// it in its run are two runs from here.
    ///
    /// # Safety
    /// As [`Self::hold_span`]'s, which answered `from` and `to` for the span last; every block between
    /// them is held, and reached by its holder no more.
    #[inline(never)]
    pub unsafe fn leave(
        &mut self,
        spans: &mut Spans,
        index: u32,
        (from, to): (NonNull<u8>, NonNull<u8>),
    ) {
        let at = index * spans.stride;
        let (before, start, gap) = self.around(spans, at);
        let (from, to) = (self.index_of(from), self.index_of(to));
        spans.leaving = 0;
        spans.runs -= 1;
        spans.granules -= gap - start;
        // SAFETY: the caller's; what is given back is written as a held block of the area's first, past
        // the one block before it, which is held or says so in its word.
        unsafe {
            let (mut next, mut after) = (self.end_of(gap), self.next_gap(gap).read());
            let past = at + spans.stride;
            let mut rest = 0;
            if gap > past {
                rest = to - past;
                // One granule is no block, and lies in the gap before the run.
                next = if rest < LEAST { to } else { past };
                after = gap;
                spans.runs += 1;
                spans.granules += gap - next;
            }
            if start < at {
                let end = Self::end_before(spans, index);
                let flag = self.size_word(from).load(Ordering::Relaxed) & PREV_FREE;
                let lead = end - from;
                spans.runs += 1;
                if lead < LEAST {
                    self.lay_gap(from, next, after, flag);
                    self.lead_to(spans, before, start, from);
                    spans.granules += from - start;
                } else {
                    self.lay_gap(end, next, after, 0);
                    self.lead_to(spans, before, start, end);
                    spans.granules += end - start;
                    self.size_word(from)
                        .store(room_of(lead) | flag, Ordering::Relaxed);
                    let _ = self.give(self.place(from));
                }
            } else {
                self.lead_to(spans, before, next, after);
            }
            if rest >= LEAST {
                self.size_word(past).store(room_of(rest), Ordering::Relaxed);
                let _ = self.give(self.place(past));
            }
        }
    }
}

#[cfg(test)]
mod tests;
