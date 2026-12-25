// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A counted table of rows, each a value made in an allocation of its own at the row's first use
//! and kept where it lies until the table is dropped ([`OnceRows`]): what the read slots of the
//! faces and the places of the faces' rooms lie in where the session's tables take their memory on
//! use. A row is read through a shared reference by every read, with no lock:
//! its value is published whole, once, and never moved or let go of while the table stands, so a
//! reader that sees the row made reads a value that stays. A table held under a lock of its own
//! (the rooms') makes and changes its values with the table held alone instead. Where a session's
//! faces lie in the blocks of its face table's span, their rows lie a stride apart in those blocks
//! and each says by its own mark whether it was made ([`BlockRows`]).

use core::alloc::Layout;
use core::marker::PhantomData;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use wz_session_core::bounded::{BoundedVec, OnUse};

/// Why a table of rows made on use was not made: the allocator had no room for its `bytes` of
/// rows ([`OnceRows::counted`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnceRowsRefused {
    /// The bytes of rows the allocator was asked for.
    pub bytes: usize,
}

/// One row of a [`OnceRows`]: null until its value is made, then the allocation the value lies in,
/// which the row owns.
struct OnceRow<T> {
    at: AtomicPtr<T>,
    /// The row owns the value it points at, as a `Box` does.
    _owns: PhantomData<T>,
}

impl<T> OnceRow<T> {
    /// A row that holds no value yet.
    const fn empty() -> Self {
        Self {
            at: AtomicPtr::new(core::ptr::null_mut()),
            _owns: PhantomData,
        }
    }

    /// The row's value, once it was made.
    fn get(&self) -> Option<&T> {
        // SAFETY: a pointer is stored once, after the whole value was written in its allocation
        // (`OnceRows::made`, whose release this acquire reads), and the value is dropped only by
        // the row's own drop, which no shared reference outlives.
        NonNull::new(self.at.load(Ordering::Acquire)).map(|at| unsafe { at.as_ref() })
    }

    /// The row's value, once it was made, with the row held alone.
    fn get_mut(&mut self) -> Option<&mut T> {
        // SAFETY: as `Self::get`, and the row is borrowed alone, so the value is.
        NonNull::new(*self.at.get_mut()).map(|mut at| unsafe { at.as_mut() })
    }
}

impl<T> Drop for OnceRow<T> {
    fn drop(&mut self) {
        let Some(at) = NonNull::new(*self.at.get_mut()) else {
            return;
        };
        // SAFETY: the row owns the value its pointer names, written whole in an allocation of
        // `T`'s layout (`OnceRows::made`); it is dropped once, here, in place, and its allocation
        // given back after it.
        unsafe { let_go(at) };
    }
}

/// Drop the value at `at` where it lies and give its allocation back.
///
/// # Safety
/// `at` holds a whole `T` in an allocation of `T`'s layout the global allocator gave, which
/// nothing reaches after this.
unsafe fn let_go<T>(at: NonNull<T>) {
    // SAFETY: the caller's contract.
    unsafe {
        core::ptr::drop_in_place(at.as_ptr());
        wz_heap::give_block(at.cast::<u8>(), Layout::new::<T>());
    }
}

/// Where the rows of a [`OnceRows`] lie ([`OnceRows::view`]): what reaches each row's value by
/// its place, the table held elsewhere, as long as the table stands.
pub struct OnceView<T> {
    first: NonNull<OnceRow<T>>,
    count: usize,
}

// SAFETY: a view hands out where the table's values lie, read under the table's own rules; it is
// sent and shared as the table is.
unsafe impl<T: Send + Sync> Send for OnceView<T> {}
// SAFETY: as `Send`.
unsafe impl<T: Send + Sync> Sync for OnceView<T> {}

impl<T> Clone for OnceView<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for OnceView<T> {}

impl<T> OnceView<T> {
    /// A view of no row.
    pub const fn none() -> Self {
        Self {
            first: NonNull::dangling(),
            count: 0,
        }
    }

    /// How many rows the table has.
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Whether the table has no row.
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Where row `row`'s value lies, once it was made; `None` past the rows or before.
    ///
    /// # Safety
    /// The table viewed stands.
    pub unsafe fn made(&self, row: usize) -> Option<NonNull<T>> {
        if row >= self.count {
            return None;
        }
        // SAFETY: `row` is short of the rows, which lie one after another from the first in the
        // column the table took whole and keeps while it stands (the caller's contract); a value's
        // pointer is stored once, after the value was written whole (`OnceRows::made`), which this
        // acquire reads.
        unsafe { NonNull::new((*self.first.as_ptr().add(row)).at.load(Ordering::Acquire)) }
    }
}

/// A table of rows counted when it is made, at most `N`, whose values are made one
/// at a time, each at its row's first use, in an allocation of its own (`Self::made`, or
/// `Self::made_mut` with the table held alone), and kept where they lie until the table is
/// dropped: a value made once serves every later use of its row. The rows themselves are taken
/// whole when the table is made, so a row never moves while another is made, and a reader walks
/// them while a value is made with no lock between them.
pub struct OnceRows<T, const N: usize> {
    rows: BoundedVec<OnceRow<T>, N, OnUse>,
}

// SAFETY: the table owns each value made in it, as a `Box` owns its value, so it is sent with
// the table.
unsafe impl<T: Send, const N: usize> Send for OnceRows<T, N> {}
// SAFETY: a shared table hands `&T` to every holder and makes a value on whichever thread asks,
// which the table's owner drops: the value is shared and sent, as `OnceLock`'s is.
unsafe impl<T: Send + Sync, const N: usize> Sync for OnceRows<T, N> {}

impl<T, const N: usize> OnceRows<T, N> {
    /// A table of `rows` rows, none holding a value. Refused, having taken nothing, when the
    /// allocator has no room for the rows; a table of no row takes nothing.
    pub fn counted(rows: usize) -> Result<Self, OnceRowsRefused> {
        const {
            assert!(
                core::mem::size_of::<T>() != 0,
                "a value of its own holds some bytes"
            )
        };
        let mut table = BoundedVec::counted(rows);
        for _ in 0..rows {
            // The first push takes every row of the count at once; a refused one takes none.
            if table.push(OnceRow::empty()).is_err() {
                return Err(OnceRowsRefused {
                    bytes: rows.saturating_mul(core::mem::size_of::<OnceRow<T>>()),
                });
            }
        }
        Ok(Self { rows: table })
    }

    /// Where the table's rows lie, which stays where it is when the table moves: the rows are
    /// taken whole when the table is made (`Self::counted`).
    pub fn view(&self) -> OnceView<T> {
        let rows: &[OnceRow<T>] = &self.rows;
        OnceView {
            // A slice's pointer is not null, dangling where it holds no row.
            first: NonNull::from(rows).cast(),
            count: rows.len(),
        }
    }

    /// The value of row `row`, once it was made; `None` past the rows or before.
    pub fn get(&self, row: usize) -> Option<&T> {
        self.rows.get(row).and_then(OnceRow::get)
    }

    /// Every row in order, each its value once it was made.
    pub fn rows(&self) -> impl DoubleEndedIterator<Item = Option<&T>> + ExactSizeIterator {
        self.rows.iter().map(OnceRow::get)
    }

    /// The values made, in the order of their rows.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.rows().flatten()
    }

    /// The values made, in the order of their rows, with the table held alone.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.rows.iter_mut().filter_map(OnceRow::get_mut)
    }

    /// Every row in order with the table held alone, each its value once it was made: a walk of
    /// the rows the table counted when it was made, not of its bound.
    pub fn rows_mut(&mut self) -> impl Iterator<Item = Option<&mut T>> {
        self.rows.iter_mut().map(OnceRow::get_mut)
    }

    /// Row `row` with the table held alone: its value once it was made, `Some(None)` before;
    /// `None` past the rows.
    pub fn row_mut(&mut self, row: usize) -> Option<Option<&mut T>> {
        self.rows.get_mut(row).map(OnceRow::get_mut)
    }

    /// The value of row `row` with the table held alone, made by `make` in an allocation of its
    /// own where the row holds none yet: what a table under a lock of its own asks, where no other
    /// make of the row runs beside it. `None` past the rows, `make` not called, or when the
    /// allocator has no room for the value, which is dropped.
    pub fn made_mut(&mut self, row: usize, make: impl FnOnce() -> T) -> Option<&mut T> {
        let slot = self.rows.get_mut(row)?;
        if slot.at.get_mut().is_null() {
            let value = make();
            // The layout's size is not zero (`Self::counted`).
            let at = wz_heap::take_block(Layout::new::<T>(), false)?.cast::<T>();
            // SAFETY: the allocation is of `T`'s layout, aligned and valid for a write of one;
            // the row, held alone, owns the value from here and drops it only in its own drop.
            unsafe { at.as_ptr().write(value) };
            *slot.at.get_mut() = at.as_ptr();
        }
        slot.get_mut()
    }

    /// The value of row `row`, made by `write` in an allocation of its own where the row holds
    /// none yet. `None`, `write` not called, past the rows or when the allocator has no room for
    /// the value. Where another value was made in the row while `write` ran, that one is the
    /// row's, and the one `write` made is dropped unseen.
    ///
    /// # Safety
    /// `write` leaves a whole `T` at the pointer it is handed, which is aligned for `T` and valid
    /// for writes of one, and does not unwind; the value is not moved from there.
    pub unsafe fn made(&self, row: usize, write: impl FnOnce(NonNull<T>)) -> Option<&T> {
        let slot = self.rows.get(row)?;
        if let Some(made) = slot.get() {
            return Some(made);
        }
        // The layout's size is not zero (`Self::counted`).
        let at = wz_heap::take_block(Layout::new::<T>(), false)?.cast::<T>();
        write(at);
        match slot.at.compare_exchange(
            core::ptr::null_mut(),
            at.as_ptr(),
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            // SAFETY: the value is whole (the caller's contract) and the row owns it from here,
            // dropping it only in its own drop.
            Ok(_) => Some(unsafe { at.as_ref() }),
            Err(other) => {
                // SAFETY: the value `write` made was never published: dropped once, here; the
                // row's value is whole, published by the store this exchange read.
                unsafe {
                    let_go(at);
                    Some(&*other)
                }
            }
        }
    }
}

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

// SAFETY: as `OnceRows`': the table owns each value made in it, so it is sent with the table.
unsafe impl<T: MarkedRow + Send, const N: usize> Send for BlockRows<T, N> {}
// SAFETY: as `OnceRows`': a shared table hands `&T` to every holder, and a value is made by the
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

    /// Write `Counted { drops, id }` at `at`.
    fn write_at<'d>(at: NonNull<Counted<'d>>, drops: &'d Cell<usize>, id: usize) {
        // SAFETY: the pointer the table hands is aligned and valid for writes of one value.
        unsafe { at.as_ptr().write(Counted { drops, id }) };
    }

    /// A table made holds no value in any row: each is made at its row's first use, where it then
    /// lies for every use after, the rows around it still empty; a row past the count is refused
    /// with nothing made, and every value made is dropped once, with the table. Turned red by a
    /// `counted` that makes its rows' values (a made value in place of `OnceRow::empty`), by a
    /// `made` that makes a second value for a row that holds one, or by `OnceRow`'s drop skipping
    /// a made value or dropping an empty row's.
    #[test]
    fn an_on_use_rows_value_is_made_at_its_first_use_and_kept_there() {
        let drops = Cell::new(0);
        let table = OnceRows::<Counted<'_>, 4>::counted(3).expect("the test allocator answers");
        assert_eq!(
            table.rows().len(),
            3,
            "CONTROL: the table holds its count of rows"
        );
        assert!(
            table.rows().all(|row| row.is_none()),
            "no row holds a value yet"
        );
        // SAFETY: `write_at` writes a whole value.
        let first = unsafe { table.made(1, |at| write_at(at, &drops, 7)) }.expect("row 1 is made");
        let first = core::ptr::from_ref(first);
        // SAFETY: as above; the row holds a value, so `write` is not called.
        let again = unsafe { table.made(1, |_| unreachable!("the row holds its value")) };
        assert!(
            again.is_some_and(|again| core::ptr::eq(again, first)),
            "a made row is read where its value lies"
        );
        assert_eq!(table.get(1).map(|made| made.id), Some(7));
        assert!(
            table.get(0).is_none() && table.get(2).is_none(),
            "the other rows hold none"
        );
        assert_eq!(table.iter().count(), 1, "the values made are the one row's");
        // SAFETY: as above; past the rows `write` is not called.
        assert!(unsafe { table.made(3, |_| unreachable!("past the rows")) }.is_none());
        assert_eq!(drops.get(), 0, "nothing is dropped while the table stands");
        drop(table);
        assert_eq!(
            drops.get(),
            1,
            "the one value made is dropped once, with the table"
        );
    }

    /// A value made in a row while another make of the same row ran is the row's, and the one the
    /// other make wrote is dropped unseen: here the inner make is reached from the outer one's
    /// write, the one order in which two makes of a row meet on one thread. Turned red by `made`
    /// storing its value over one another make published (a plain store in place of the exchange),
    /// or by the losing value kept or dropped twice.
    #[test]
    fn an_on_use_row_made_twice_at_once_keeps_the_first_value_published() {
        let drops = Cell::new(0);
        let table = OnceRows::<Counted<'_>, 4>::counted(1).expect("the test allocator answers");
        // SAFETY: each write writes a whole value; the inner make finds the row empty and makes
        // it, the outer one then finds it made when it publishes.
        let kept = unsafe {
            table.made(0, |outer| {
                table.made(0, |inner| write_at(inner, &drops, 2));
                write_at(outer, &drops, 1);
            })
        }
        .map(|kept| kept.id);
        assert_eq!(kept, Some(2), "the value published first is the row's");
        assert_eq!(drops.get(), 1, "the losing value is dropped unseen, once");
        assert_eq!(table.get(0).map(|made| made.id), Some(2));
        drop(table);
        assert_eq!(drops.get(), 2, "the row's value is dropped with the table");
    }

    /// A view of the table's rows reads each value where the table made it, stays right as the
    /// table moves, and reads none for a row not made or past the rows. Turned red by a view of the
    /// table's own place rather than its rows', by one that reads a row not made as made, or by a
    /// count other than the table's.
    #[test]
    fn a_view_of_the_rows_reads_each_value_where_it_was_made() {
        let drops = Cell::new(0);
        let table = OnceRows::<Counted<'_>, 4>::counted(3).expect("the test allocator answers");
        // SAFETY: `write_at` writes a whole value.
        let made = unsafe { table.made(2, |at| write_at(at, &drops, 9)) }.map(core::ptr::from_ref);
        let view = table.view();
        let moved = core::hint::black_box(table);
        assert_eq!(view.len(), 3);
        // SAFETY: the table viewed stands (`moved`).
        let (row, unmade, past) = unsafe { (view.made(2), view.made(0), view.made(3)) };
        assert_eq!(row.map(|at| at.as_ptr().cast_const()), made);
        assert!(unmade.is_none() && past.is_none());
        assert_eq!(moved.get(2).map(|made| made.id), Some(9));
        assert!(OnceView::<Counted<'_>>::none().is_empty());
        drop(moved);
        assert_eq!(drops.get(), 1);
    }

    /// A table of no row takes nothing and holds none: every row is past its count. Turned red by
    /// `counted` pushing a row past `rows`.
    #[test]
    fn an_on_use_table_of_no_row_holds_none() {
        let mut table =
            OnceRows::<Counted<'_>, 4>::counted(0).expect("a table of no row takes nothing");
        assert_eq!(table.rows().len(), 0);
        assert!(table.row_mut(0).is_none());
        assert!(table
            .made_mut(0, || unreachable!("past the rows"))
            .is_none());
    }

    /// A table held alone makes a row's value at the row's first make and changes it where it
    /// lies after: a second make finds it and calls nothing, a row not made reads as one before
    /// its value, and the value made is dropped once, with the table. Turned red by a `made_mut`
    /// that makes a second value for a row that holds one, or that makes none (`row_mut` then
    /// reads the row empty), or by a `row_mut` that reads a row not made as past the rows.
    #[test]
    fn an_on_use_row_held_alone_is_made_at_its_first_make_and_changed_in_place() {
        let drops = Cell::new(0);
        let mut table = OnceRows::<Counted<'_>, 4>::counted(2).expect("the test allocator answers");
        assert!(
            matches!(table.row_mut(1), Some(None)),
            "CONTROL: a row not made is a row, holding no value"
        );
        let made = table
            .made_mut(1, || Counted {
                drops: &drops,
                id: 3,
            })
            .expect("row 1 is made");
        made.id = 4;
        let first = core::ptr::from_mut(made).cast_const();
        let again = table
            .made_mut(1, || unreachable!("the row holds its value"))
            .map(|again| core::ptr::from_mut(again).cast_const());
        assert_eq!(again, Some(first), "a made row is changed where it lies");
        assert!(
            matches!(table.row_mut(1), Some(Some(made)) if made.id == 4),
            "the change is the row's"
        );
        assert!(
            matches!(table.row_mut(0), Some(None)),
            "the other row holds none"
        );
        assert!(table.row_mut(2).is_none(), "past the rows");
        assert_eq!(table.iter_mut().count(), 1, "one value made");
        assert_eq!(drops.get(), 0, "nothing is dropped while the table stands");
        drop(table);
        assert_eq!(
            drops.get(),
            1,
            "the value made is dropped once, with the table"
        );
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
