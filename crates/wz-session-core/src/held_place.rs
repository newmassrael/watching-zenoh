// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The places a session's block keeps for the advanced entities declared on it: what is committed of
//! them where the block is committed in parts, and the place of a subscriber, which ends in the
//! bytes it holds samples back in.
//!
//! The open commits none of a table's places. A table of short places is committed from its start as
//! far as the last one lent, and a subscriber's place alone, as it is first lent, as far as a
//! subscriber that holds no sample back writes: the rest as its samples reach it, under the
//! subscriber's own lock. A table lends its places in order, each again only once it was given back,
//! so the first lending of a place is told by how many were lent before.
//!
//! In a build whose blocks are committed whole [`TableLate`] and [`LateAt`] are of no bytes and ask
//! nothing.
//!
//! The bytes of the places no subscriber holds are lent to the samples of the session's caches
//! ([`SparePlaces`]), a place's at a time as their arena runs out, and taken back as a subscriber is
//! declared in the place.

use core::alloc::Layout;
use core::ptr::NonNull;

#[cfg(wz_rows_late)]
use wz_heap::late_commit::{LateRows, PAGE};
use wz_heap::tlsf::{GRANULE, LEAST_BLOCK};

use crate::cache_arena::{first_bytes, CacheLate, CacheTable, ALIGN, HOLD_BACK_BYTES};

/// How far one table of places is committed.
#[derive(Clone, Copy, Debug)]
pub struct TableLate {
    #[cfg(wz_rows_late)]
    rows: LateRows,
    /// How many of its places were ever lent, where each is committed alone.
    #[cfg(wz_rows_late)]
    lent: u32,
}

impl TableLate {
    /// Whether the build commits any table in parts: asked before what a lending is asked by is worked
    /// out.
    pub const WAITS: bool = cfg!(wz_rows_late);

    /// A table committed whole.
    pub const WHOLE: Self = Self {
        #[cfg(wz_rows_late)]
        rows: LateRows::WHOLE,
        #[cfg(wz_rows_late)]
        lent: 0,
    };

    /// A table committed as far as `rows` says, its column, no place of it lent.
    #[cfg(wz_rows_late)]
    pub const fn of(rows: LateRows) -> Self {
        Self { rows, lent: 0 }
    }

    /// Commit the table, whose first place is at `first`, as far as the end of the place at `at`, of
    /// `bytes` bytes: `false`, with nothing changed, when the system has no page to give.
    ///
    /// # Safety
    /// The table is the one this was made for, its block standing, asked through this alone.
    #[inline(always)]
    pub unsafe fn reach(&mut self, first: NonNull<u8>, at: NonNull<u8>, bytes: usize) -> bool {
        #[cfg(wz_rows_late)]
        {
            let before = (at.as_ptr() as usize).wrapping_sub(first.as_ptr() as usize);
            // SAFETY: the caller's.
            unsafe { self.rows.reach(first, before.saturating_add(bytes)) }
        }
        #[cfg(not(wz_rows_late))]
        {
            let _ = (first, at, bytes);
            true
        }
    }

    /// Commit the subscriber's place at `at` of a table of `place`s whose first is at `first`, as far
    /// as a subscriber that holds no sample back writes, where it was never lent before: `false`, with
    /// nothing changed, when the system has no page to give.
    ///
    /// # Safety
    /// As [`Self::reach`]'s; the table lends its places in order, and this one was just lent.
    #[inline(always)]
    pub unsafe fn open(
        &mut self,
        first: NonNull<u8>,
        at: NonNull<u8>,
        place: &HoldBackPlace,
    ) -> bool {
        #[cfg(wz_rows_late)]
        {
            let stride = place.layout.size();
            let before = (at.as_ptr() as usize).wrapping_sub(first.as_ptr() as usize);
            let index = before.checked_div(stride).unwrap_or(0);
            if self.rows.waiting() == 0 || index < self.lent as usize {
                return true;
            }
            // SAFETY: the caller's: the place lies in the table and was never lent, so this is the one
            // call for it.
            if !unsafe { place.open(&self.rows, first, at) } {
                return false;
            }
            // At most the table's count, a `u32`.
            self.lent = (index as u32).saturating_add(1);
            true
        }
        #[cfg(not(wz_rows_late))]
        {
            let _ = (first, at, place);
            true
        }
    }
}

/// The place of an object that holds samples back in bytes of its own ([`HOLD_BACK_BYTES`]): the object
/// first, then those bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoldBackPlace {
    /// Where the place keeps how far its bytes are committed, from one lending of it to the next.
    #[cfg(wz_rows_late)]
    late_at: usize,
    span_at: usize,
    layout: Layout,
}

impl HoldBackPlace {
    /// The place of an object of the layout `object`.
    pub const fn past(object: Layout) -> Self {
        const HEAD: Layout = Layout::new::<CacheLate>();
        /// The bytes past what is held back whose page the next place's holder commits.
        #[cfg(wz_rows_late)]
        const PAST: usize = PAGE;
        #[cfg(not(wz_rows_late))]
        const PAST: usize = 0;
        // Saturating, so a place past the address space has no layout and stops the build.
        let late_at = object.size().next_multiple_of(HEAD.align());
        let span_at = late_at.saturating_add(HEAD.size()).next_multiple_of(ALIGN);
        let align = if object.align() > ALIGN {
            object.align()
        } else {
            ALIGN
        };
        let bytes = span_at
            .saturating_add(HOLD_BACK_BYTES)
            .saturating_add(PAST)
            .next_multiple_of(align);
        let layout = match Layout::from_size_align(bytes, align) {
            Ok(layout) => layout,
            Err(_) => object,
        };
        assert!(layout.size() >= bytes, "a subscriber's place has a layout");
        Self {
            #[cfg(wz_rows_late)]
            late_at,
            span_at,
            layout,
        }
    }

    /// Commit the place at `at` of a table of them whose first is at `first`, committed as far as
    /// `rows` says, as far as a subscriber that holds no sample back writes, and write in it how far its
    /// bytes are: `false`, with nothing changed, when the system has no page to give.
    ///
    /// # Safety
    /// `rows` is the table's column, its block standing; the place lies in the table, and this is the
    /// one call for it.
    #[cfg(wz_rows_late)]
    unsafe fn open(&self, rows: &LateRows, first: NonNull<u8>, at: NonNull<u8>) -> bool {
        let before = (at.as_ptr() as usize).wrapping_sub(first.as_ptr() as usize);
        let (stride, kept) = (self.layout.size(), self.first_bytes());
        // SAFETY: the caller's; the layout keeps a page past what is held back in the place.
        let Some(late) = (unsafe { rows.place(first, before, stride, kept, self.span_at) }) else {
            return false;
        };
        // SAFETY: the word lies in the bytes just committed, which nothing else reaches.
        unsafe { at.add(self.late_at).cast::<LateRows>().write(late) };
        true
    }

    /// The layout of the place, and how far apart two of a table lie.
    pub const fn layout(&self) -> Layout {
        self.layout
    }

    /// The bytes of the place a subscriber that holds no sample back writes: its object, and the first
    /// block of its arena, which starts on a granule of the bytes.
    pub const fn first_bytes(&self) -> usize {
        let first = first_bytes(HOLD_BACK_BYTES).saturating_add(ALIGN);
        self.span_at.saturating_add(if first < HOLD_BACK_BYTES {
            first
        } else {
            HOLD_BACK_BYTES
        })
    }

    /// The bytes the object at `at` holds samples back in, and where the place keeps how far they are
    /// committed.
    ///
    /// # Safety
    /// `at` is a place of this layout its table lent, committed as [`TableLate::open`] does, and is
    /// not given back while the bytes are used.
    pub const unsafe fn span(&self, at: NonNull<u8>) -> (NonNull<[u8]>, LateAt) {
        // SAFETY: the caller's: the bytes lie in the place.
        let span = unsafe { at.add(self.span_at) };
        let late = LateAt {
            // SAFETY: as above.
            #[cfg(wz_rows_late)]
            rows: Some(unsafe { at.add(self.late_at) }.cast()),
        };
        (NonNull::slice_from_raw_parts(span, HOLD_BACK_BYTES), late)
    }
}

/// Where how far the bytes of an arena are committed is kept while no arena is laid over them.
#[derive(Clone, Copy, Debug)]
pub struct LateAt {
    #[cfg(wz_rows_late)]
    rows: Option<NonNull<LateRows>>,
}

// SAFETY: the word is reached by the holder of the bytes alone, whichever thread it is on.
unsafe impl Send for LateAt {}
// SAFETY: as `Send`: both reads of it are the holder's (`Self::read`, `Self::keep`).
unsafe impl Sync for LateAt {}

impl LateAt {
    /// Bytes committed whole, with nothing kept of them.
    pub const NONE: Self = Self {
        #[cfg(wz_rows_late)]
        rows: None,
    };

    /// How far the bytes are committed.
    ///
    /// # Safety
    /// The place [`HoldBackPlace::span`] answered this of stands, reached by the caller alone.
    #[inline(always)]
    pub unsafe fn read(&self) -> CacheLate {
        #[cfg(wz_rows_late)]
        if let Some(rows) = self.rows {
            // SAFETY: the caller's; the word was written as the place was first lent.
            return CacheLate::of(unsafe { rows.read() });
        }
        CacheLate::WHOLE
    }

    /// Keep how far `late` says the bytes are committed, for the next arena laid over them.
    ///
    /// # Safety
    /// As [`Self::read`]'s; no arena over the bytes is used after.
    #[inline(always)]
    pub unsafe fn keep(&self, late: impl FnOnce() -> Option<CacheLate>) {
        #[cfg(wz_rows_late)]
        if let Some((rows, late)) = self.rows.zip(late()) {
            // SAFETY: the caller's.
            unsafe { rows.write(late.rows) };
        }
        #[cfg(not(wz_rows_late))]
        let _ = late;
    }
}

/// The places of a table of a session's subscribers as its caches borrow them: the bytes a place holds
/// samples back in belong to its subscriber while there is one, and to the caches' samples while there
/// is none ([`CacheTable::borrow`]). Kept beside the caches' arena and reached under its lock, for the
/// table itself is the session's, which the caches do not wait for.
///
/// A place is told of as its table lends it ([`Self::hold`]) and as its subscriber is gone
/// ([`Self::give`]). One given back without a word is held until its next subscriber gives it.
#[derive(Debug)]
pub struct SparePlaces {
    /// The table's first place, its layout and how many follow.
    first: NonNull<u8>,
    place: &'static HoldBackPlace,
    count: u32,
    /// How far the table is committed: each place alone, as it is opened.
    #[cfg(wz_rows_late)]
    rows: LateRows,
    /// The places before it were opened for a subscriber, as the table lends them from its first, and
    /// those from `top` on for the caches, which borrow from its last.
    lent: u32,
    top: u32,
    /// The place opened that nobody holds and no arena has joined, one past its index, zero for none:
    /// its bytes start with the next one's.
    idle: u32,
    /// The arena's first block and the first of its own, past every place, as it counts them
    /// (`Tlsf::count_from`).
    low: u32,
    own: u32,
    /// The granules of a place's bytes the arena joins.
    span: u32,
    /// How many places the arena has joined.
    joined: u32,
    /// The admitted puts whose blocks were moved out of a place taken back, which hold where the block
    /// was: kept for the caches' own.
    moved: u32,
}

// SAFETY: the places are bytes the arena's one holder reaches, whichever thread it is on.
unsafe impl Send for SparePlaces {}

/// Where an arena's [`SparePlaces`] lie.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpareAt(NonNull<SparePlaces>);

// SAFETY: as [`SparePlaces`]'s: reached by the arena's holder alone (`CacheTable::borrow_from`).
unsafe impl Send for SpareAt {}

impl SparePlaces {
    /// Whether the build's places hold bytes enough to lend.
    pub const LENDS: bool = Self::SPAN as usize * GRANULE >= LEAST_BLOCK + GRANULE;

    /// The whole granules in a place's bytes, wherever on their alignment they lie.
    const SPAN: u32 = (HOLD_BACK_BYTES.saturating_sub(GRANULE - ALIGN) / GRANULE) as u32;

    /// The `count` places of the layout `place` that start at `first`, none of them ever lent and
    /// committed as far as `late` says.
    ///
    /// # Safety
    /// The places are a table's whose lendings and give-backs are told here, and stand while this does;
    /// no other call opens one (`TableLate::open`), and the word each keeps how far it is committed in
    /// is zero until then.
    pub unsafe fn new(
        first: NonNull<u8>,
        count: usize,
        place: &'static HoldBackPlace,
        late: TableLate,
    ) -> Self {
        #[cfg(not(wz_rows_late))]
        let _ = late;
        let count = u32::try_from(count).unwrap_or(0);
        Self {
            first,
            place,
            count,
            #[cfg(wz_rows_late)]
            rows: late.rows,
            lent: 0,
            top: count,
            idle: 0,
            low: 0,
            own: 0,
            span: 0,
            joined: 0,
            moved: 0,
        }
    }

    /// The place `index` of the table.
    fn place_at(&self, index: u32) -> NonNull<u8> {
        // SAFETY: an index under the count, or the table's end.
        unsafe {
            self.first
                .add((index as usize).wrapping_mul(self.place.layout.size()))
        }
    }

    /// Which place of the table lies at `at`.
    fn index_of(&self, at: NonNull<u8>) -> u32 {
        let before = (at.as_ptr() as usize).wrapping_sub(self.first.as_ptr() as usize);
        before.checked_div(self.place.layout.size()).unwrap_or(0) as u32
    }

    /// The bytes of the blocks an arena has in a place it joined: its granules but the last, the head
    /// past them.
    const fn block_bytes(&self) -> usize {
        (self.span as usize).wrapping_sub(1).wrapping_mul(GRANULE)
    }

    /// The first granule of the bytes the place `index` holds samples back in.
    fn start(&self, index: u32) -> NonNull<u8> {
        // SAFETY: the bytes lie in the place, and hold their first granule ([`Self::SPAN`]).
        unsafe {
            let bytes = self.place_at(index).add(self.place.span_at);
            bytes.add(bytes.as_ptr().align_offset(GRANULE))
        }
    }

    /// The word a place nobody holds names the next one by.
    fn next_of(&self, index: u32) -> NonNull<u32> {
        self.start(index).cast()
    }

    /// Open the place `index`, never opened before.
    fn open(&self, index: u32) -> bool {
        #[cfg(wz_rows_late)]
        if self.rows.waiting() != 0 {
            // SAFETY: `Self::new`'s: the table's column, and the one call for this place.
            return unsafe {
                self.place
                    .open(&self.rows, self.first, self.place_at(index))
            };
        }
        let _ = index;
        true
    }

    /// Put the opened place `index` among those nobody holds.
    fn leave_idle(&mut self, index: u32) {
        // SAFETY: the word lies in what an opened place has committed, which nobody else reaches.
        unsafe { self.next_of(index).write(self.idle) };
        self.idle = index.wrapping_add(1);
    }

    /// The table lent the place at `at`: its subscriber's from here on, committed as far as one that
    /// holds no sample back writes; `false`, the place nobody's, when the system has no page to give. A
    /// place an arena has joined is given up by it first ([`CacheTable::give_up`]).
    pub fn hold(&mut self, at: NonNull<u8>) -> bool {
        let index = self.index_of(at);
        let mut before: Option<u32> = None;
        let mut next = self.idle;
        while let Some(here) = next.checked_sub(1) {
            // SAFETY: a place left idle names the next (`Self::leave_idle`).
            next = unsafe { self.next_of(here).read() };
            if here == index {
                match before {
                    // SAFETY: as above.
                    Some(before) => unsafe { self.next_of(before).write(next) },
                    None => self.idle = next,
                }
                return true;
            }
            before = Some(here);
        }
        // Two threads may be lent two places and tell of the later first.
        while self.lent <= index && self.lent < self.top {
            let opened = self.lent;
            if !self.open(opened) {
                return false;
            }
            self.lent = opened.wrapping_add(1);
            if opened != index {
                self.leave_idle(opened);
            }
        }
        true
    }

    /// The subscriber of the place at `at` reaches its bytes no more, before its table takes the place
    /// back.
    pub fn give(&mut self, at: NonNull<u8>) {
        self.leave_idle(self.index_of(at));
    }

    /// A place nobody holds, committed whole: one that was opened, or the last never lent. `None` when
    /// there is none, or the system has no page to give.
    fn borrow(&mut self) -> Option<u32> {
        if self.idle == 0 {
            let index = self.top.checked_sub(1).filter(|&last| last >= self.lent)?;
            if !self.open(index) {
                return None;
            }
            self.top = index;
            self.leave_idle(index);
        }
        let index = self.idle.checked_sub(1)?;
        #[cfg(wz_rows_late)]
        // SAFETY: an opened place, reached by nobody else, says how far it is committed.
        unsafe {
            let (bytes, late) = self.place.span(self.place_at(index));
            let mut rows = late.read().rows;
            if !rows.reach(bytes.cast(), HOLD_BACK_BYTES) {
                return None;
            }
            late.keep(|| Some(CacheLate::of(rows)));
        }
        // SAFETY: as in `Self::hold`.
        self.idle = unsafe { self.next_of(index).read() };
        Some(index)
    }
}

/// An arena whose samples may lie in the places of its session's subscribers nobody holds.
impl CacheTable {
    /// Let the arena's samples borrow the places `spare` keeps, which it does as it runs out: none
    /// where they do not all lie below the arena, or it was taken from.
    ///
    /// # Safety
    /// `spare` stands while the arena does, reached by the arena's one holder alone, and its places and
    /// the arena lie in one allocation.
    pub unsafe fn borrow_from(&mut self, spare: NonNull<SparePlaces>) {
        // SAFETY: the caller's.
        let places = unsafe { &mut *spare.as_ptr() };
        let span = SparePlaces::SPAN.min(self.blocks.longest());
        let past = places.place_at(places.count);
        if places.count == 0
            || (span as usize * GRANULE) < LEAST_BLOCK + GRANULE
            || past > self.blocks.base()
        {
            return;
        }
        let Some(own) = self.blocks.count_from(places.start(0)) else {
            return;
        };
        (places.low, places.own, places.span) = (own, own, span);
        self.spare = Some(SpareAt(spare));
    }

    /// The places the arena borrows.
    #[inline(always)]
    fn spare(&self) -> Option<&SparePlaces> {
        // SAFETY: `Self::borrow_from`'s.
        self.spare.map(|spare| unsafe { &*spare.0.as_ptr() })
    }

    /// The first block of the arena, as its allocator counts them.
    fn low(&self) -> u32 {
        self.spare().map_or(0, |spare| spare.low)
    }

    /// The bytes from where the blocks are counted to the arena's own.
    pub(crate) fn below_own(&self) -> usize {
        self.spare().map_or(0, |spare| spare.own as usize * GRANULE)
    }

    /// How many places the arena has borrowed.
    pub(crate) fn borrowed_places(&self) -> usize {
        self.spare().map_or(0, |spare| spare.joined as usize)
    }

    /// The bytes of the blocks it has in them.
    pub(crate) fn borrowed_bytes(&self) -> usize {
        self.spare().map_or(0, |spare| {
            (spare.joined as usize).wrapping_mul(spare.block_bytes())
        })
    }

    /// Whether a block of the arena may lie in a place it borrowed.
    pub fn is_borrowing(&self) -> bool {
        self.spare().is_some_and(|spare| spare.low != spare.own)
    }

    /// Whether the arena may borrow at all.
    pub fn may_borrow(&self) -> bool {
        self.spare.is_some()
    }

    /// Join a place nobody holds to the arena, for a block of `bytes`: whether it did, which it does not
    /// for one longer than a place's bytes.
    pub fn borrow(&mut self, bytes: usize) -> bool {
        let Some(spare) = self.spare else {
            return false;
        };
        // SAFETY: `Self::borrow_from`'s.
        let places = unsafe { &mut *spare.0.as_ptr() };
        if bytes > places.block_bytes() {
            return false;
        }
        let Some(index) = places.borrow() else {
            return false;
        };
        // SAFETY: nobody holds the place, which lies below the arena and is committed whole; it is given
        // up before anybody does (`Self::give_up`).
        places.low = unsafe {
            self.blocks
                .join(places.low, places.start(index), places.span)
        };
        places.joined = places.joined.wrapping_add(1);
        true
    }

    /// The blocks the arena has in the place at `at`, from the first to past the last, where it
    /// borrowed it.
    pub fn borrowed(&self, at: NonNull<u8>) -> Option<(NonNull<u8>, NonNull<u8>)> {
        let spare = self.spare()?;
        let start = spare.start(spare.index_of(at));
        // SAFETY: `Self::borrow` joined every place of that length, whose last granule is the head past
        // its blocks.
        unsafe {
            self.blocks
                .is_joined(spare.low, start, spare.span)
                .then(|| (start, start.add(spare.block_bytes())))
        }
    }

    /// Give up the place at `at`, which the arena borrowed, to the subscriber its table lent it to.
    ///
    /// # Safety
    /// Every block the arena has there is held ([`Self::set_aside`]) and reached no more.
    pub unsafe fn give_up(&mut self, at: NonNull<u8>) {
        let Some(spare) = self.spare else {
            return;
        };
        // SAFETY: `Self::borrow_from`'s; the place was joined.
        unsafe {
            let places = &mut *spare.0.as_ptr();
            let start = places.start(places.index_of(at));
            places.low = self.blocks.leave(places.low, start, places.span);
            places.joined = places.joined.wrapping_sub(1);
        }
    }

    /// Hold every free block between `from` and `to`, and tell `held` each, so none is taken there.
    ///
    /// # Safety
    /// They are what [`Self::borrowed`] answered.
    pub unsafe fn set_aside(
        &mut self,
        (from, to): (NonNull<u8>, NonNull<u8>),
        held: &mut dyn FnMut(NonNull<u8>),
    ) {
        // SAFETY: the caller's: the head past the span's blocks lies before the arena's own.
        unsafe { self.blocks.hold_free(from, to, held) };
    }

    /// [`Self::take`] of a block that stays where it is while the places borrowed go back: one of the
    /// arena's own bytes.
    pub fn take_own(&mut self, bytes: usize) -> Option<(NonNull<u8>, usize)> {
        match self.spare() {
            Some(spare) if spare.low != spare.own => {
                let own = spare.own;
                // SAFETY: where its own blocks start; all of them are committed, as the arena borrows
                // once it runs out.
                unsafe { self.blocks.take_past(own, bytes) }
            }
            _ => self.take_unborrowed(bytes),
        }
    }

    /// Call `each` with every block, its bytes and whether it is free, in the order they lie.
    pub fn each_block(&self, each: &mut dyn FnMut(NonNull<u8>, usize, bool)) {
        self.blocks.each_block_from(self.low(), each);
    }

    /// `Tlsf::gather` of the arena, the places borrowed among it.
    ///
    /// # Safety
    /// As its.
    pub unsafe fn gather(
        &mut self,
        moves: impl Fn(NonNull<u8>) -> bool,
        moved: impl FnMut(&crate::cache_arena::Blocks, NonNull<u8>, NonNull<u8>),
    ) -> bool {
        let low = self.low();
        // SAFETY: the caller's.
        unsafe { self.blocks.gather(low, moves, moved) }
    }

    /// How many admitted puts hold where their block was before a place was given up.
    #[inline(always)]
    pub fn puts_moved(&self) -> u32 {
        self.spare().map_or(0, |spare| spare.moved)
    }

    /// Say so many do ([`Self::puts_moved`]).
    pub fn set_puts_moved(&mut self, moved: u32) {
        if let Some(spare) = self.spare {
            // SAFETY: `Self::borrow_from`'s.
            unsafe { (*spare.0.as_ptr()).moved = moved };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place holds its object, then the bytes held back on a span's alignment, inside it, and a
    /// subscriber that holds nothing back writes no more than those. Turned red by bytes laid over the
    /// object, or past the place.
    #[test]
    fn a_place_holds_its_object_and_then_the_bytes_held_back() {
        for object in [
            Layout::new::<[u64; 9]>(),
            Layout::from_size_align(13, 1).expect("a layout"),
            Layout::from_size_align(64, 32).expect("a layout"),
        ] {
            let place = HoldBackPlace::past(object);
            let layout = place.layout();
            assert!(place.span_at >= object.size() && place.span_at.is_multiple_of(ALIGN));
            assert!(place.span_at + HOLD_BACK_BYTES <= layout.size());
            assert!(layout.align() >= object.align());
            assert!(layout.size().is_multiple_of(layout.align()));
            assert!(place.first_bytes() <= place.span_at + HOLD_BACK_BYTES);
            #[cfg(not(wz_rows_late))]
            assert!(
                layout.size() < object.size() + HOLD_BACK_BYTES + 2 * layout.align(),
                "no byte but the alignment's"
            );
        }
    }

    /// Places an arena borrows are committed whole as it runs out, from the last on, and one a subscriber
    /// is declared in first as far as one that holds nothing back writes; no page is committed twice
    /// whichever comes first, a refused page leaves the place to be asked for again, and the bytes free
    /// are those of the places the arena has. Turned red by an arena that borrows a place before it runs
    /// out, by a place opened twice, or by one told of before the one lent before it.
    #[cfg(wz_rows_late)]
    #[test]
    fn a_place_is_committed_whole_as_an_arena_borrows_it() {
        use crate::cache_arena::{first_bytes, table_bytes};
        use wz_heap::late_commit::{recorded, LateBlock, LateRef, OpenCommit};
        const PLACES: usize = 4;
        // Longer than a place's bytes: an arena borrows no more of one than it has itself.
        const OWN: usize = table_bytes(2 * HOLD_BACK_BYTES);
        const PLACE: &HoldBackPlace = &HoldBackPlace::past(Layout::new::<[u64; 40]>());
        let stride = PLACE.layout().size();
        let own_at = PLACES * stride;
        let pages = (own_at + OWN).div_ceil(PAGE);
        let block = recorded::Block::of(pages);
        let account = LateBlock::new(recorded::door);
        // SAFETY: the account and the block outlive the walk and what it hands back.
        let (rows, own) = unsafe {
            let mut walk = OpenCommit::new(block.0, 0, LateRef::new(NonNull::from(&account)));
            let rows = walk.column(0, stride, PLACES, 0).expect("the door answers");
            let own = walk.column(own_at, 1, OWN, first_bytes(OWN));
            assert!(walk.finish(pages * PAGE));
            (rows, own.expect("the door answers"))
        };
        recorded::taken();
        // SAFETY: the places and the arena past them lie in the block, which these alone reach.
        let (spare, mut arena) = unsafe {
            let spare = SparePlaces::new(block.0, PLACES, PLACE, TableLate::of(rows));
            let own = CacheTable::over_late(block.0.add(own_at), OWN, 0, CacheLate::of(own));
            (
                std::boxed::Box::into_raw(std::boxed::Box::new(spare)),
                own.expect("an arena"),
            )
        };
        // SAFETY: the box is given back past the arena, below.
        unsafe { arena.borrow_from(NonNull::new(spare).expect("a box")) };
        // SAFETY: a place of the block's; and the arena is reached by no other call beside one of these.
        let at = |index: usize| unsafe { block.0.add(index * stride) };
        // SAFETY: as above.
        let hold = |index: usize| unsafe { (*spare).hold(at(index)) };
        let whole = arena.free_bytes();
        assert!(hold(1), "told of before the first");
        assert!(hold(0));
        let of_holders: usize = recorded::taken().iter().map(|(_, bytes)| bytes).sum();
        assert!(of_holders <= 2 * (PLACE.first_bytes().next_multiple_of(PAGE) + PAGE));
        // Many to a place, however few bytes the build's places hold.
        const SAMPLE: usize = (HOLD_BACK_BYTES / 16).next_multiple_of(GRANULE);
        let mut taken = 0;
        while !arena.is_borrowing() {
            let free = arena.free_bytes();
            if free < SAMPLE {
                // The last of its own bytes is committed, so the page refused is the place's.
                assert!(arena.take_unborrowed(SAMPLE).is_none());
                recorded::refuse_after(Some(0));
            }
            match arena.take(SAMPLE) {
                Some(_) => taken += 1,
                None => {
                    assert!(free < SAMPLE);
                    recorded::refuse_after(None);
                    assert!(arena.take(SAMPLE).is_some());
                }
            }
        }
        assert_eq!(taken, whole / SAMPLE, "its own bytes first");
        assert!(arena.borrowed(at(3)).is_some(), "the last place first");
        assert!(arena.borrowed(at(2)).is_none());
        let free = arena.free_bytes();
        assert!(free > HOLD_BACK_BYTES - 2 * SAMPLE, "{free} free");
        while arena.take(SAMPLE).is_some() {}
        assert!(arena.borrowed(at(2)).is_some() && arena.borrowed(at(1)).is_none());
        // SAFETY: as above.
        unsafe { (*spare).give(at(1)) };
        assert!(arena.take(SAMPLE).is_some());
        assert!(arena.borrowed(at(1)).is_some());
        assert!(hold(0), "lent again");
        let mut committed = recorded::taken();
        committed.sort_unstable();
        assert!(committed
            .windows(2)
            .all(|pair| pair[0].0 + pair[0].1 <= pair[1].0));
        drop(arena);
        // SAFETY: the box made above, which nothing reaches now.
        drop(unsafe { std::boxed::Box::from_raw(spare) });
    }

    /// A table whose places wait commits a subscriber's place as it is first lent, its object and the
    /// first block of its arena, and nothing of the others; the arena commits the rest as blocks
    /// reach it, up to its last byte; a place lent again asks nothing and finds its arena committed as
    /// far as it was left; and a refused place is lent once the system gives a page. Turned red by a
    /// declaration that commits the bytes held back, by two places that commit one page, or by a place
    /// that counts its pages again.
    #[cfg(wz_rows_late)]
    #[test]
    fn a_subscribers_place_is_committed_as_it_is_first_lent_and_its_bytes_as_they_are_used() {
        use crate::cache_arena::CacheTable;
        use wz_heap::late_commit::{recorded, LateBlock, LateRef, OpenCommit};
        const PLACES: usize = 3;
        // Off a page, so the first place's object lies past what the open commits.
        const AT: usize = PAGE - 64;
        let place = HoldBackPlace::past(Layout::new::<[u64; 40]>());
        let stride = place.layout().size();
        let pages = (AT + PLACES * stride).div_ceil(PAGE) + 1;
        let block = recorded::Block::of(pages);
        let account = LateBlock::new(recorded::door);
        // SAFETY: the account and the block outlive the walk and what it hands back.
        let rows = unsafe {
            let mut walk = OpenCommit::new(block.0, 0, LateRef::new(NonNull::from(&account)));
            let rows = walk
                .column(AT, stride, PLACES, 0)
                .expect("the door answers");
            assert!(walk.finish(pages * PAGE));
            rows
        };
        recorded::taken();
        let whole = account.waiting();
        let mut table = TableLate::of(rows);
        // SAFETY: the places lie in the block.
        let first = unsafe { block.0.add(AT) };
        // SAFETY: as above.
        let at = |index: usize| unsafe { first.add(index * stride) };
        let mut committed = std::vec::Vec::new();
        for index in 0..PLACES {
            let waiting = account.waiting();
            recorded::refuse_after(Some(0));
            // SAFETY: the table's places, lent in order.
            assert!(!unsafe { table.open(first, at(index), &place) });
            assert_eq!(account.waiting(), waiting, "a refusal changes nothing");
            recorded::refuse_after(None);
            // SAFETY: as above.
            assert!(unsafe { table.open(first, at(index), &place) });
            let head = waiting - account.waiting();
            assert!(head <= place.first_bytes().next_multiple_of(PAGE) + PAGE);
            // SAFETY: as above: a place lent again.
            assert!(unsafe { table.open(first, at(index), &place) });
            assert_eq!(account.waiting(), waiting - head, "committed once");
            committed.extend(recorded::taken());

            // SAFETY: the place was just lent, and this alone reaches it.
            let (span, late) = unsafe { place.span(at(index)) };
            let laid = || {
                // SAFETY: as above: one arena at a time over the place's bytes.
                unsafe { CacheTable::over_late(span.cast(), span.len(), 0, late.read()) }
                    .expect("an arena")
            };
            let mut arena = laid();
            assert!(arena.take(1).is_some(), "the first block asks nothing");
            assert_eq!(recorded::taken(), []);
            let long = arena.free_bytes() / 2;
            assert!(arena.take(long).is_some());
            let used = account.waiting();
            // SAFETY: the arena is used no more.
            unsafe { late.keep(|| Some(arena.late())) };
            let mut again = laid();
            assert!(again.take(long).is_some());
            assert_eq!(account.waiting(), used, "the pages of the last arena");
            while again.take(1).is_some() {}
            // SAFETY: as above.
            unsafe { late.keep(|| Some(again.late())) };
            committed.extend(recorded::taken());
        }
        committed.sort_unstable();
        assert!(
            committed
                .windows(2)
                .all(|pair| pair[0].0 + pair[0].1 <= pair[1].0),
            "no page is committed twice"
        );
        let bytes: usize = committed.iter().map(|(_, bytes)| bytes).sum();
        assert_eq!(whole - account.waiting(), bytes);
    }

    /// A table of short places is committed as far as the last place lent. Turned red by a table
    /// committed whole at its first place, or one that lends a place past what is committed.
    #[cfg(wz_rows_late)]
    #[test]
    fn a_table_of_short_places_is_committed_as_far_as_the_last_one_lent() {
        use wz_heap::late_commit::{recorded, LateBlock, LateRef, OpenCommit, CHUNK};
        const BYTES: usize = 280;
        let places = 3 * CHUNK / BYTES;
        let block = recorded::Block::of(49);
        let account = LateBlock::new(recorded::door);
        // SAFETY: the account and the block outlive the walk and what it hands back.
        let rows = unsafe {
            let mut walk = OpenCommit::new(block.0, 0, LateRef::new(NonNull::from(&account)));
            let rows = walk.column(16, BYTES, places, 0).expect("the door answers");
            assert!(walk.finish(49 * PAGE));
            rows
        };
        let whole = account.waiting();
        let mut table = TableLate::of(rows);
        // SAFETY: the places lie in the block.
        let first = unsafe { block.0.add(16) };
        let mut lend = |index: usize| {
            // SAFETY: as above: a place of the table's.
            unsafe { table.reach(first, first.add(index * BYTES), BYTES) }
        };
        assert!(lend(0));
        assert_eq!(account.waiting(), whole, "the first page is the open's");
        assert!(lend(PAGE / BYTES));
        assert_eq!(account.waiting(), whole - CHUNK);
        assert!(lend(places - 1));
        assert_eq!(account.waiting(), 0);
    }
}
