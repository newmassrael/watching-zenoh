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
//! In a build whose blocks are committed whole each type here is of no bytes and asks nothing.

use core::alloc::Layout;
use core::ptr::NonNull;

#[cfg(wz_rows_late)]
use wz_heap::late_commit::{LateRows, PAGE};

use crate::cache_arena::{first_bytes, CacheLate, ALIGN, HOLD_BACK_BYTES};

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
            let kept = place.first_bytes();
            // SAFETY: the caller's: the place lies in the table and was never lent, so this is the one
            // call for it, and its layout keeps a page past what is held back in it.
            let Some(late) =
                (unsafe { self.rows.place(first, before, stride, kept, place.span_at) })
            else {
                return false;
            };
            // SAFETY: the word lies in the bytes just committed, which nothing else reaches.
            unsafe { at.add(place.late_at).cast::<LateRows>().write(late) };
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
