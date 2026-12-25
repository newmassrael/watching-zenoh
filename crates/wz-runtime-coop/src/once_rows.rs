// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of a session's faces in the blocks of its face table's span, a stride apart, each a
//! value made where its row lies at the row's first use and kept there until the table is dropped
//! ([`BlockRows`]). A row is read through a shared reference by every read, with no lock: its own
//! mark says whether it was made ([`MarkedRow`]), and its value is published whole, once, and
//! never moved or let go of while the table stands, so a reader that sees the row made reads a
//! value that stays.

use core::marker::PhantomData;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};

/// A row whose own bytes say whether it was made ([`BlockRows`]): all zero, as the memory it is
/// laid in reads before its maker writes it, it reads unmade.
///
/// # Safety
/// [`Self::made_at`] reads `false` over a row of zero bytes and `true` once [`Self::mark_made`]
/// was called on the row, and reads, with no lock, only bytes of the row that its maker writes by
/// atomic operations alone, so a reader racing the row's making reads a value whatever its maker
/// has written so far; once it reads `true` every other part of the row is visible to it.
pub unsafe trait MarkedRow {
    /// Whether the row at `at` was made.
    ///
    /// # Safety
    /// `at` is aligned for `Self` and its bytes are a row's or all zero.
    unsafe fn made_at(at: NonNull<Self>) -> bool;

    /// Mark the row at `at` made, every other part of it written whole.
    ///
    /// # Safety
    /// `at` holds a row its maker wrote whole but for its made mark, which nothing set before.
    unsafe fn mark_made(at: NonNull<Self>);
}

/// A table of rows that lie one in each block of a span laid out with other parts, a stride
/// apart, at most `N`, whose values are made one at a time, each where its row lies at its row's
/// first use, and kept there until the table is dropped: the rows of a session's faces in the
/// blocks of its face table, each beside the place of the face's part the session's lock guards
/// (the engine's face table, its store's stride). Whether a row is made is the row's own mark
/// ([`MarkedRow`]), so the table keeps no column of its own: over a zeroed span no row reads made
/// and the pages of the blocks no value was made in stay unwritten. Nor does a walk read a row past
/// the last one made: a table of as many rows as its build admits lies in as many pages, and a mark
/// looked at in each would map every one of them to be told nothing. A reader walks the rows with no
/// lock while a value is made.
pub struct BlockRows<T: MarkedRow, const N: usize> {
    /// The first row, inside the span's first block.
    first: NonNull<u8>,
    /// The bytes from one row to the next, the blocks' stride.
    stride: usize,
    count: usize,
    /// The rows up to the last one made, at most `count`: raised by the maker once the row is
    /// marked, and never lowered, as a value made is kept.
    made_to: AtomicUsize,
    /// The table owns each value made in it, as a `Box` owns its value.
    _owns: PhantomData<T>,
}

// SAFETY: the table owns each value made in it, as a `Box` owns its value, so it is sent with the
// table.
unsafe impl<T: MarkedRow + Send, const N: usize> Send for BlockRows<T, N> {}
// SAFETY: a shared table hands `&T` to every holder, and a value is made by the
// one maker its caller lets run (`Self::made`), which the table's owner drops.
unsafe impl<T: MarkedRow + Send + Sync, const N: usize> Sync for BlockRows<T, N> {}

impl<T: MarkedRow, const N: usize> BlockRows<T, N> {
    /// Row `row`'s place, past the rows `None`.
    #[inline(always)]
    fn at(&self, row: usize) -> Option<NonNull<T>> {
        // SAFETY: a row below the count lies `row` strides past the first, inside the span the
        // rows were laid in (`UnmadeBlockRows::over`), which outlives the table.
        (row < self.count).then(|| unsafe {
            NonNull::new_unchecked(self.first.as_ptr().add(row.wrapping_mul(self.stride)))
                .cast::<T>()
        })
    }

    /// The rows up to the last one made, where a walk ends.
    #[inline(always)]
    fn made_to(&self) -> usize {
        self.made_to.load(Ordering::Acquire)
    }

    /// The value of row `row`, once it was made; `None` past the rows or before. A reader names a
    /// row it was told of, so the row is held to the count the open fixed and not to the last one
    /// made, a word a maker may move: every leg of a send reads its row here.
    #[inline(always)]
    pub fn get(&self, row: usize) -> Option<&T> {
        let at = self.at(row)?;
        // SAFETY: the row's bytes are zero or a row's (`UnmadeBlockRows::over`); one read made
        // was written whole before its mark (`Self::made`), and is dropped only by the table's
        // drop, which no shared reference outlives.
        unsafe {
            if T::made_at(at) {
                Some(at.as_ref())
            } else {
                None
            }
        }
    }

    /// The rows, how many.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether the table has no row.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Every row up to the last one made, in order, each its value once it was made.
    #[inline(always)]
    pub fn rows(&self) -> impl DoubleEndedIterator<Item = Option<&T>> + ExactSizeIterator {
        self.walk(self.made_to())
    }

    /// The first `rows` rows in order, up to the last one made, each its value once it was made:
    /// the walk steps from row to row, so no row's place is worked out from its number.
    #[inline(always)]
    pub fn first_rows(
        &self,
        rows: usize,
    ) -> impl DoubleEndedIterator<Item = Option<&T>> + ExactSizeIterator {
        self.walk(rows.min(self.made_to()))
    }

    /// A walk of the first `rows` rows, each made or before one that is.
    #[inline(always)]
    fn walk(&self, rows: usize) -> impl DoubleEndedIterator<Item = Option<&T>> + ExactSizeIterator {
        BlockWalk {
            next: self.first.as_ptr(),
            left: rows,
            stride: self.stride,
            _table: PhantomData::<&Self>,
        }
    }

    /// The values made, in the order of their rows.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.rows().flatten()
    }

    /// The values made, in the order of their rows, with the table held alone.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let (first, stride, made_to) = (self.first, self.stride, *self.made_to.get_mut());
        (0..made_to).filter_map(move |row| {
            // SAFETY: the table is held alone, so each row is reached by this walk alone, once;
            // one read made holds a whole value.
            unsafe {
                let at = NonNull::new_unchecked(first.as_ptr().add(row.wrapping_mul(stride)))
                    .cast::<T>();
                T::made_at(at).then(|| &mut *at.as_ptr())
            }
        })
    }

    /// The value of row `row`, made by `write` where the row lies, where it holds none yet.
    /// `None`, `write` not called, past the rows.
    ///
    /// # Safety
    /// `write` leaves a whole `T` at the pointer it is handed but for its made mark, writing the
    /// bytes [`MarkedRow::made_at`] reads by atomic operations alone, and does not unwind; no
    /// other make of the table runs while this one does (its caller makes rows under one lock).
    pub unsafe fn made(&self, row: usize, write: impl FnOnce(NonNull<T>)) -> Option<&T> {
        let at = self.at(row)?;
        // SAFETY: as `Self::get`. A row read unmade is this call's alone: no other make runs
        // (the caller's contract) and no reader reaches its value until its mark is set.
        unsafe {
            if !T::made_at(at) {
                write(at);
                T::mark_made(at);
                // One maker at a time (the caller's contract), so no raise is lost.
                self.made_to
                    .store(self.made_to().max(row.wrapping_add(1)), Ordering::Release);
            }
            Some(at.as_ref())
        }
    }
}

/// A walk of a [`BlockRows`]' rows ([`BlockRows::first_rows`]).
struct BlockWalk<'t, T: MarkedRow, const N: usize> {
    /// The next row, one of the table's while `left` is not zero.
    next: *mut u8,
    /// The rows left to walk, `next` the first of them.
    left: usize,
    stride: usize,
    _table: PhantomData<&'t BlockRows<T, N>>,
}

impl<'t, T: MarkedRow, const N: usize> BlockWalk<'t, T, N> {
    /// The value of the row at `at`, once it was made.
    ///
    /// # Safety
    /// `at` is a row of the table walked.
    #[inline(always)]
    unsafe fn made(at: *mut u8) -> Option<&'t T> {
        // SAFETY: a row of the table (the caller's contract) lies in its span, so it is not null,
        // and its bytes are zero or a row's: read as `BlockRows::get` reads them, for the table's
        // borrow the walk holds.
        unsafe {
            let at = NonNull::new_unchecked(at).cast::<T>();
            if T::made_at(at) {
                Some(at.as_ref())
            } else {
                None
            }
        }
    }
}

impl<'t, T: MarkedRow, const N: usize> Iterator for BlockWalk<'t, T, N> {
    type Item = Option<&'t T>;

    #[inline(always)]
    fn next(&mut self) -> Option<Self::Item> {
        self.left = self.left.checked_sub(1)?;
        let at = self.next;
        // Past the last row the step may leave the span, and no row is read there.
        self.next = at.wrapping_add(self.stride);
        // SAFETY: a row was left, and `next` was the first of those left.
        Some(unsafe { Self::made(at) })
    }

    #[inline(always)]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl<T: MarkedRow, const N: usize> DoubleEndedIterator for BlockWalk<'_, T, N> {
    #[inline(always)]
    fn next_back(&mut self) -> Option<Self::Item> {
        self.left = self.left.checked_sub(1)?;
        let at = self.next.wrapping_add(self.left.wrapping_mul(self.stride));
        // SAFETY: a row was left, and the last of those left lies as many strides past the first
        // as there are left with it taken.
        Some(unsafe { Self::made(at) })
    }
}

impl<T: MarkedRow, const N: usize> ExactSizeIterator for BlockWalk<'_, T, N> {}

impl<T: MarkedRow, const N: usize> Drop for BlockRows<T, N> {
    fn drop(&mut self) {
        for value in self.iter_mut() {
            // SAFETY: each value made is dropped once, here, in place; the memory is the span's,
            // which outlives the table.
            unsafe { core::ptr::drop_in_place(value) };
        }
    }
}

/// The rows of a [`BlockRows`] in the blocks of a span, with no table made over them yet: no
/// value lies in them and none is dropped, so whoever holds them until the table is made owes
/// nothing on a refusal between. The one table over the rows is made by consuming them
/// ([`Self::rows`]).
pub struct UnmadeBlockRows<T, const N: usize> {
    first: NonNull<u8>,
    stride: usize,
    count: usize,
    _of: PhantomData<fn() -> T>,
}

impl<T, const N: usize> UnmadeBlockRows<T, N> {
    /// The rows of `count` blocks, the first row at `first` and each next one `stride` bytes
    /// on, held to the build's ceiling `N`.
    ///
    /// # Safety
    /// Each of the `count` rows is aligned for `T` and valid for reads and writes of one, no
    /// two overlap, every byte of each is zero, and the span they lie in outlives the table made
    /// over them and is reached at a row's bytes by that table alone.
    pub unsafe fn over(first: NonNull<u8>, stride: usize, count: usize) -> Self {
        debug_assert!(count <= N, "a plan counted rows past a table's ceiling");
        debug_assert!(
            count <= 1 || stride >= core::mem::size_of::<T>(),
            "a row's bytes come before the next row"
        );
        Self {
            first,
            stride,
            count: count.min(N),
            _of: PhantomData,
        }
    }
}

impl<T: MarkedRow, const N: usize> UnmadeBlockRows<T, N> {
    /// The table over the rows, none holding a value.
    pub fn rows(self) -> BlockRows<T, N> {
        BlockRows {
            first: self.first,
            stride: self.stride,
            count: self.count,
            made_to: AtomicUsize::new(0),
            _owns: PhantomData,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use core::sync::atomic::Ordering;

    /// A value that counts its drops.
    struct Counted<'d> {
        drops: &'d Cell<usize>,
        id: usize,
    }

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.drops.set(self.drops.get() + 1);
        }
    }

    /// A row whose made mark is its first word, as the face rows' marks word is theirs.
    #[repr(C)]
    struct Marked<'d> {
        made: core::sync::atomic::AtomicU64,
        value: Counted<'d>,
    }

    // SAFETY: the mark is the row's first word, zero before its making and set by `mark_made`
    // alone, which the maker calls once the value is written; read and set atomically.
    unsafe impl MarkedRow for Marked<'_> {
        unsafe fn made_at(at: NonNull<Self>) -> bool {
            // SAFETY: the caller's contract: the bytes are a row's or zero, a valid word either way.
            unsafe { (*core::ptr::addr_of!((*at.as_ptr()).made)).load(Ordering::Acquire) != 0 }
        }

        unsafe fn mark_made(at: NonNull<Self>) {
            // SAFETY: as `made_at`.
            unsafe { (*core::ptr::addr_of!((*at.as_ptr()).made)).store(1, Ordering::Release) };
        }
    }

    /// Write the value of `Marked` at `at`, leaving its mark as it lies.
    fn write_marked<'d>(at: NonNull<Marked<'d>>, drops: &'d Cell<usize>, id: usize) {
        // SAFETY: the pointer the table hands is aligned and valid for writes of one row; the mark
        // is not written.
        unsafe { core::ptr::addr_of_mut!((*at.as_ptr()).value).write(Counted { drops, id }) };
    }

    /// `blocks` zeroed blocks of `stride` bytes, each holding a `Marked` at `row_at`, the rest of
    /// each block filled with `MARK`, leaked so they outlive the table: the first row and the region.
    fn blocks(blocks: usize, stride: usize, row_at: usize) -> (NonNull<u8>, &'static mut [u64]) {
        const MARK: u64 = 0x5a5a_5a5a_5a5a_5a5a;
        let region: &'static mut [u64] = alloc::vec![MARK; blocks * stride / 8].leak();
        for block in 0..blocks {
            let start = (block * stride + row_at) / 8;
            let words = core::mem::size_of::<Marked<'_>>().div_ceil(8);
            region[start..start + words].fill(0);
        }
        let base = NonNull::from(&mut region[..]).cast::<u8>();
        // SAFETY: `row_at` lies inside the first block.
        (
            unsafe { NonNull::new_unchecked(base.as_ptr().add(row_at)) },
            region,
        )
    }

    /// Rows in the blocks of a span read unmade over their zero bytes, a value is made where its
    /// row lies at the row's first use and kept there, the bytes of each block beside its row
    /// stay as they were, and every value made is dropped once, with the table. Turned red by a
    /// row read made over zero bytes, by rows laid at another stride (`BlockRows::at`), by a walk
    /// that steps by another or starts elsewhere (`BlockWalk`), by a make
    /// that writes beside its row, by a second make writing a row that holds a value, or by a drop
    /// that skips a made value or drops an unmade one.
    #[test]
    fn rows_in_blocks_are_made_where_they_lie_and_read_unmade_over_zero_bytes() {
        let stride = 64;
        let row_at = 16;
        let (first, region) = blocks(3, stride, row_at);
        // SAFETY: each block's row is aligned, zero and inside the leaked region.
        let table = unsafe { UnmadeBlockRows::<Marked<'_>, 4>::over(first, stride, 3) }.rows();
        assert_eq!(table.len(), 3, "CONTROL: the table holds its count of rows");
        assert_eq!(table.rows().len(), 0, "no row holds a value");
        let drops = Cell::new(0);
        // SAFETY: `write_marked` writes a whole row but its mark, and no other make runs.
        let made = unsafe { table.made(1, |at| write_marked(at, &drops, 7)) }.expect("row 1");
        assert_eq!(made.value.id, 7);
        let made = core::ptr::from_ref(made);
        assert_eq!(
            made.cast::<u8>(),
            first.as_ptr().wrapping_add(stride).cast_const(),
            "the row lies a stride past the first"
        );
        // SAFETY: as above; the row holds a value, so `write` is not called.
        let again = unsafe { table.made(1, |_| unreachable!("the row holds its value")) };
        assert!(again.is_some_and(|again| core::ptr::eq(again, made)));
        assert!(table.get(0).is_none() && table.get(2).is_none());
        assert_eq!(table.iter().count(), 1);
        // SAFETY: as above; past the rows `write` is not called.
        assert!(unsafe { table.made(3, |_| unreachable!("past the rows")) }.is_none());
        // A walk steps the rows from either end, no further than it is asked and than the table.
        let at = |row: Option<&Marked<'_>>| row.map(|row| core::ptr::from_ref(row).cast::<u8>());
        let made_at = Some(made.cast::<u8>());
        assert!(table.rows().map(at).eq([None, made_at]));
        assert!(table.rows().rev().map(at).eq([made_at, None]));
        assert!(table.first_rows(1).map(at).eq([None]));
        assert_eq!(table.first_rows(0).count(), 0, "no row asked");
        assert_eq!(table.first_rows(9).len(), 2, "no row past the last made");
        assert!(
            region[..row_at / 8]
                .iter()
                .all(|word| *word == 0x5a5a_5a5a_5a5a_5a5a),
            "the bytes of a block before its row are another part's"
        );
        assert_eq!(drops.get(), 0, "nothing is dropped while the table stands");
        drop(table);
        assert_eq!(
            drops.get(),
            1,
            "the value made is dropped once, with the table"
        );
    }

    /// No walk looks at a row past the last one made, so it maps no page of the table's other rows: a
    /// mark written behind the table's back in the last row is seen by neither walk. CONTROL: a row
    /// made before another, though after it in time, is reached, and a read that names the marked
    /// row reaches it, so the mark is one a walk would see. Turned red by a walk bounded by the
    /// table's count, or by a read of a row by its number bounded by the last one made.
    #[test]
    fn no_walk_looks_past_the_last_row_made() {
        let (stride, drops) = (64, Cell::new(0));
        let (first, _region) = blocks(3, stride, 16);
        // SAFETY: each block's row is aligned, zero and inside the leaked region.
        let mut table = unsafe { UnmadeBlockRows::<Marked<'_>, 4>::over(first, stride, 3) }.rows();
        // SAFETY: the row lies in the region, and nothing but the table reads it; it is written whole
        // before its mark.
        unsafe {
            let last = NonNull::new_unchecked(first.as_ptr().add(2 * stride)).cast::<Marked<'_>>();
            write_marked(last, &drops, 2);
            Marked::mark_made(last);
        }
        for row in [1, 0] {
            // SAFETY: `write_marked` writes a whole row but its mark, and no other make runs.
            let made = unsafe { table.made(row, |at| write_marked(at, &drops, row)) };
            assert!(made.is_some(), "row {row} is made");
        }
        assert!(table.get(2).is_some(), "CONTROL: a named row is read");
        assert_eq!(table.rows().len(), 2);
        assert!(table.iter().map(|row| row.value.id).eq([0, 1]), "CONTROL");
        assert_eq!(table.iter_mut().count(), 2);
    }

    /// Rows of none, over no block, hold no value and refuse every make without calling it.
    /// Turned red by a table over no block that counts a row.
    #[test]
    fn rows_of_no_block_refuse_every_make() {
        // SAFETY: a table of no row reaches no byte.
        let table =
            unsafe { UnmadeBlockRows::<Marked<'_>, 4>::over(NonNull::dangling(), 0, 0) }.rows();
        assert!(table.is_empty(), "a table of no row");
        assert!(table.get(0).is_none());
        assert_eq!(table.rows().count(), 0);
        // SAFETY: the table has no row, so `write` is not called.
        assert!(unsafe { table.made(0, |_| unreachable!("a table of no row")) }.is_none());
    }
}
