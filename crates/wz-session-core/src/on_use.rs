// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The column of the on-use policy (`OnUse`): memory a table takes from the allocator at its first
//! value, all of it at once, and never moves after.
//!
//! A [`FirstUse`] is made with its count and no memory. The count is kept as how far it lies under
//! the build's bound, so a column of all zero bytes is an empty one of the build's bound
//! ([`ZeroEmpty`]): a zeroed block holds such columns as their owner would make them, with
//! nothing written. Its first value takes all its count's rows
//! in one allocation, taken and given back by one body for every row type (`take_column`,
//! `give_rows`); it never grows, so a row stays where it was put while it stands, and a value past
//! the count, or one the allocator refuses, is handed back as a value past a fixed table's capacity
//! is. A column never pushed to takes nothing, and a read, a removal or a clear takes nothing either.

use core::alloc::Layout;
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ptr::NonNull;

use wz_heap::{give_block, take_block};

use crate::bounded::{drop_row, drop_rows, CapacityFull, SeqBacking, ZeroEmpty};

/// The allocation of `rows` rows of `size` bytes each, aligned to `align`; `None` past the address
/// space.
fn rows_layout(size: usize, align: usize, rows: usize) -> Option<Layout> {
    Layout::from_size_align(size.checked_mul(rows)?, align).ok()
}

/// The memory of `rows` rows of `size` bytes each, aligned to `align`: one block
/// ([`take_block`]), or `None` where the allocator refuses it, where it is past the address space,
/// or where it is of no bytes (a column of no rows, or of rows of no bytes, takes no memory).
fn take_rows(size: usize, align: usize, rows: usize) -> Option<NonNull<u8>> {
    take_block(rows_layout(size, align, rows)?, false)
}

/// Give back the memory [`take_rows`] took for the same `size`, `align` and `rows`.
///
/// # Safety
/// `at` is what `take_rows` answered for these three, given back once and read by nothing after.
unsafe fn give_rows(at: NonNull<u8>, size: usize, align: usize, rows: usize) {
    if let Some(layout) = rows_layout(size, align, rows) {
        // SAFETY: the caller's contract: `take_rows` took `at` with this layout.
        unsafe { give_block(at, layout) };
    }
}

/// Take a column's rows into `rows`, `count` rows of `size` bytes aligned to `align` at once,
/// and say whether they are taken: rows of no bytes take none and are marked taken by a dangling
/// place, and `false`, nothing taken, where the allocator refuses. One body for every row type,
/// out of line, so a push inlines one compare and reaches it by a call only at its column's first
/// value.
#[inline(never)]
fn take_column(rows: &mut Option<NonNull<u8>>, size: usize, align: usize, count: usize) -> bool {
    if size == 0 {
        *rows = Some(NonNull::dangling());
        return true;
    }
    *rows = take_rows(size, align, count);
    rows.is_some()
}

/// The most values a column of the build's `n` holds: `n`, at most what a `u32` counts.
const fn bound_of(n: usize) -> u32 {
    if n > u32::MAX as usize {
        u32::MAX
    } else {
        n as u32
    }
}

/// The sequence of the on-use policy: at most `count` values, at most `N`, in rows taken from the
/// allocator at the first value, all at once (see the module).
pub struct FirstUse<T, const N: usize> {
    /// The rows, once the first value took them (`take_column`, which knows no row type): `None`
    /// before, and a dangling mark for rows of no bytes, which take none.
    rows: Option<NonNull<u8>>,
    /// The rows that hold values: never more than the count.
    len: u32,
    /// How many rows the count lies under the build's bound ([`Self::BOUND`]), never more than the
    /// bound: zero for a column of the bound, so all zero bytes are an empty column of `N`. The
    /// count is the rows the first value takes, and the most values the column holds.
    lowered: u32,
    _owns: PhantomData<T>,
}

// SAFETY: zero bytes are no rows taken (`None`), no value held and a count of the build's bound;
// a column that took no rows and holds no value gives nothing back.
unsafe impl<T, const N: usize> ZeroEmpty for FirstUse<T, N> {}

// SAFETY: the column owns its values and the rows it took, which nothing else reaches, as a `Vec`
// owns its buffer: it may move to another thread when its values may, and be shared when they may be.
unsafe impl<T: Send, const N: usize> Send for FirstUse<T, N> {}
// SAFETY: as `Send`: a shared column hands out shared references to its values only.
unsafe impl<T: Sync, const N: usize> Sync for FirstUse<T, N> {}

impl<T, const N: usize> FirstUse<T, N> {
    /// The most values a column holds: the build's `N`, at most what a `u32` counts.
    const BOUND: u32 = bound_of(N);

    /// A column of at most `rows` values, held to the build's `N`, that has taken no memory; one
    /// of `N` rows is all zero bytes.
    pub const fn counted(rows: usize) -> Self {
        Self {
            rows: None,
            len: 0,
            lowered: Self::lowered_by(rows),
            _owns: PhantomData,
        }
    }

    /// How far a count of `rows`, held to the bound, lies under the bound.
    const fn lowered_by(rows: usize) -> u32 {
        let count = if rows < Self::BOUND as usize {
            rows as u32
        } else {
            Self::BOUND
        };
        // `count` is at most the bound, chosen above.
        Self::BOUND.wrapping_sub(count)
    }

    /// Whether the column took its rows.
    pub fn holds_rows(&self) -> bool {
        self.rows.is_some()
    }

    /// The most values the column holds.
    pub fn count(&self) -> usize {
        // `lowered` never passes the bound.
        Self::BOUND.wrapping_sub(self.lowered) as usize
    }

    /// The rows that hold values.
    #[inline(always)]
    fn len(&self) -> usize {
        self.len as usize
    }

    /// The first row: aligned and not null before the rows are taken too, when no value lies there,
    /// and for rows of no bytes, whose mark is no place of a `T`.
    #[inline(always)]
    fn base(&self) -> NonNull<T> {
        match self.rows {
            Some(rows) if core::mem::size_of::<T>() != 0 => rows.cast::<T>(),
            _ => NonNull::dangling(),
        }
    }

    /// Room for `more` values after the last: the column's rows, taken now where none were, and as
    /// many of them free. `false`, nothing taken, past the count or where the allocator refuses.
    #[inline]
    fn room_for(&mut self, more: usize) -> bool {
        // `len` never passes `count`.
        if more > self.count().wrapping_sub(self.len()) {
            return false;
        }
        if more == 0 || self.rows.is_some() {
            return true;
        }
        let count = self.count();
        take_column(
            &mut self.rows,
            core::mem::size_of::<T>(),
            core::mem::align_of::<T>(),
            count,
        )
    }

    /// Drop the values from `len` on. The length is shortened first, so a value whose drop panics
    /// leaks the ones after it rather than letting them be dropped twice.
    fn drop_from(&mut self, len: usize) {
        if len >= self.len() {
            return;
        }
        // `len < self.len`, checked above.
        let tail = self.len().wrapping_sub(len);
        // Below the length, which is a `u32`.
        self.len = len as u32;
        if !core::mem::needs_drop::<T>() {
            return;
        }
        // SAFETY: the `tail` rows from `len` held values of `T`, `size_of::<T>()` bytes apart, which
        // the length no longer covers, so each is dropped here once, by `drop_row::<T>`.
        unsafe {
            drop_rows(
                self.base().as_ptr().add(len).cast::<u8>(),
                tail,
                core::mem::size_of::<T>(),
                drop_row::<T>,
            );
        }
    }
}

impl<T, const N: usize> Drop for FirstUse<T, N> {
    fn drop(&mut self) {
        // SAFETY: the first `len` rows hold values, and nothing reads them after; the rows were
        // taken by `take_column` for the column's count, which never changes, or not at all
        // (`None`), and the place handed is the column's base, aligned for `T` for rows of no
        // bytes too.
        unsafe {
            drop_column(
                self.rows.map(|_| self.base().cast::<u8>()),
                0,
                self.len(),
                self.count(),
                RowFacts::of::<T>(),
            );
        }
    }
}

/// What the one drop of a column ([`drop_column`]) needs of its rows' type: one constant for each
/// type ([`RowFacts::of`]), so a column's drop hands the body one address for all three.
struct RowFacts {
    /// The bytes of a row, which are also the stride between two.
    size: usize,
    /// The alignment the rows were taken with.
    align: usize,
    /// The drop of one row; `None` for a type with no drop, whose rows are given back unread.
    drop: Option<unsafe fn(*mut u8)>,
}

impl RowFacts {
    /// The facts of rows of `T`.
    const fn of<T>() -> &'static Self {
        const {
            &Self {
                size: core::mem::size_of::<T>(),
                align: core::mem::align_of::<T>(),
                drop: if core::mem::needs_drop::<T>() {
                    Some(drop_row::<T> as unsafe fn(*mut u8))
                } else {
                    None
                },
            }
        }
    }
}

/// Drop the values in rows `from..to` of a column and give its rows back; nothing where it took
/// none (`rows` is `None`). One body for every row type, out of line, as `take_column` takes the
/// rows: the drop of a column, of its iterator, and the drop glue of a table of columns each make
/// one call where they inlined a walk and a give-back of their own.
///
/// # Safety
/// `rows` is the column's first row, aligned for the type `row` describes (rows of no bytes
/// too), and taken by `take_column` for `count` rows of it, or `None`; rows `from..to` hold
/// values, which nothing reads after; the rows are given back once and read by nothing after.
#[inline(never)]
unsafe fn drop_column(
    rows: Option<NonNull<u8>>,
    from: usize,
    to: usize,
    count: usize,
    row: &RowFacts,
) {
    let Some(rows) = rows else {
        return;
    };
    if let Some(drop_one) = row.drop {
        // SAFETY: the caller's contract: rows `from..to` lie within the column's `count` rows, so
        // the first of them is within its allocation, or is the aligned base where rows are of no
        // bytes; each holds a value `drop_one` drops, `size` bytes apart.
        unsafe {
            drop_rows(
                rows.as_ptr().add(from.wrapping_mul(row.size)),
                to.wrapping_sub(from),
                row.size,
                drop_one,
            );
        }
    }
    // Rows of no bytes, or none, took no memory.
    if row.size != 0 && count != 0 {
        // SAFETY: the caller's contract: `take_rows` answered `rows` for these three.
        unsafe { give_rows(rows, row.size, row.align, count) };
    }
}

impl<T, const N: usize> SeqBacking<T> for FirstUse<T, N> {
    #[inline(always)]
    fn empty() -> Self {
        Self::counted(N)
    }

    fn as_slice(&self) -> &[T] {
        // SAFETY: the first `len` rows hold values, and the base is aligned and not null even
        // before the rows are taken, when `len` is zero.
        unsafe { core::slice::from_raw_parts(self.base().as_ptr(), self.len()) }
    }

    fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: as `as_slice`, and `&mut self` makes this the only borrow of them.
        unsafe { core::slice::from_raw_parts_mut(self.base().as_ptr(), self.len()) }
    }

    fn row_place(&mut self, index: usize) -> Option<NonNull<T>> {
        // SAFETY: a row the length covers, inside the rows the column took.
        (index < self.len()).then(|| unsafe { self.base().add(index) })
    }

    fn free_slots(&self) -> usize {
        self.count().wrapping_sub(self.len())
    }

    fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len = self.len.wrapping_sub(1);
        // SAFETY: the row at the old last index held a value, which the length no longer covers,
        // so it is read out once.
        Some(unsafe { self.base().as_ptr().add(self.len()).read() })
    }

    fn retain<F: FnMut(&T) -> bool>(&mut self, mut keep: F) {
        // Each value is asked once, in order: one taken out moves the next to where it stood.
        let mut index = 0usize;
        while let Some(value) = self.as_slice().get(index) {
            if keep(value) {
                index = index.wrapping_add(1);
            } else {
                crate::bounded::SeqGrow::remove(self, index);
            }
        }
    }

    fn clear(&mut self) {
        self.drop_from(0);
    }

    fn truncate(&mut self, len: usize) {
        self.drop_from(len);
    }
}

impl<T, const N: usize> crate::bounded::SeqGrow<T> for FirstUse<T, N> {
    fn remove(&mut self, index: usize) -> T {
        assert!(
            index < self.len(),
            "removal index {index} is past a column of {} values",
            self.len
        );
        // SAFETY: `index < len`: the value at `index` is read out once, and the rows after it, which
        // hold values, move down over it before the length drops by one.
        unsafe {
            let at = self.base().as_ptr().add(index);
            let value = at.read();
            core::ptr::copy(
                at.add(1),
                at,
                self.len().wrapping_sub(index).wrapping_sub(1),
            );
            self.len = self.len.wrapping_sub(1);
            value
        }
    }
    fn make_room(&mut self) -> bool {
        self.room_for(1)
    }
    unsafe fn push_in_place(&mut self, write: impl FnOnce(&mut MaybeUninit<T>)) -> Option<&mut T> {
        if !self.room_for(1) {
            return None;
        }
        // SAFETY: `len < count` and the rows are taken (`room_for`), so the row at `len` is the
        // column's and holds no value; a `MaybeUninit<T>` has the layout of `T`.
        let row = unsafe {
            &mut *self
                .base()
                .as_ptr()
                .add(self.len())
                .cast::<MaybeUninit<T>>()
        };
        write(&mut *row);
        self.len = self.len.wrapping_add(1);
        // SAFETY: the caller's contract: `write` left a whole value in the row.
        Some(unsafe { row.assume_init_mut() })
    }
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        if !self.room_for(1) {
            return Err(CapacityFull(value));
        }
        // SAFETY: `len < count` and the rows are taken, so the row at `len` is the column's and holds
        // no value.
        unsafe { self.base().as_ptr().add(self.len()).write(value) };
        self.len = self.len.wrapping_add(1);
        Ok(())
    }
    fn push_with<F: FnOnce() -> T>(&mut self, make: F) -> bool {
        if !self.room_for(1) {
            return false;
        }
        // SAFETY: as `push`; `make` panicking leaves the row and the length as they were.
        unsafe { self.base().as_ptr().add(self.len()).write(make()) };
        self.len = self.len.wrapping_add(1);
        true
    }
    fn resize(&mut self, len: usize, fill: T) -> Result<(), CapacityFull<()>>
    where
        T: Clone,
    {
        if len > self.len() && !self.room_for(len.wrapping_sub(self.len())) {
            return Err(CapacityFull(()));
        }
        self.drop_from(len);
        while self.len() < len {
            // Within the room made above, so every push is taken.
            if self.push(fill.clone()).is_err() {
                break;
            }
        }
        Ok(())
    }
    fn extend_from_slice(&mut self, src: &[T]) -> Result<(), CapacityFull<()>>
    where
        T: Copy,
    {
        if !self.room_for(src.len()) {
            return Err(CapacityFull(()));
        }
        if src.is_empty() {
            return Ok(());
        }
        // SAFETY: the `src.len()` rows from `len` are the column's, taken and free (checked above),
        // and hold no value; `T: Copy` is copied bitwise. The new length is within `count`, a `u32`.
        unsafe {
            core::ptr::copy_nonoverlapping(
                src.as_ptr(),
                self.base().as_ptr().add(self.len()),
                src.len(),
            );
        }
        self.len = self.len().wrapping_add(src.len()) as u32;
        Ok(())
    }
}

impl<T, const N: usize> IntoIterator for FirstUse<T, N> {
    type Item = T;
    type IntoIter = FirstUseIntoIter<T>;

    fn into_iter(self) -> FirstUseIntoIter<T> {
        // The values and the rows move to the iterator, which drops what it is not asked for and
        // gives the rows back.
        let column = core::mem::ManuallyDrop::new(self);
        FirstUseIntoIter {
            rows: column.rows.map(|_| column.base()),
            next: 0,
            end: column.len(),
            count: column.count(),
            _owns: PhantomData,
        }
    }
}

/// The values of a [`FirstUse`] column, taken out of it in order.
pub struct FirstUseIntoIter<T> {
    rows: Option<NonNull<T>>,
    next: usize,
    end: usize,
    /// The column's count, which its rows were taken for.
    count: usize,
    _owns: PhantomData<T>,
}

// SAFETY: as `FirstUse`'s: the iterator owns the values it has not handed out yet, and the rows.
unsafe impl<T: Send> Send for FirstUseIntoIter<T> {}
// SAFETY: as `Send`; a shared iterator hands out nothing.
unsafe impl<T: Sync> Sync for FirstUseIntoIter<T> {}

impl<T> Iterator for FirstUseIntoIter<T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        if self.next == self.end {
            return None;
        }
        let rows = self.rows?;
        let index = self.next;
        // Below `end`, checked above.
        self.next = self.next.wrapping_add(1);
        // SAFETY: the rows `next..end` hold values this iterator owns; this one is read out once and
        // the cursor has passed it.
        Some(unsafe { rows.as_ptr().add(index).read() })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.end.wrapping_sub(self.next);
        (left, Some(left))
    }
}

impl<T> ExactSizeIterator for FirstUseIntoIter<T> {}

impl<T> Drop for FirstUseIntoIter<T> {
    fn drop(&mut self) {
        // SAFETY: the rows `next..end` hold values no call handed out, which nothing reads after;
        // the rows are the column's base, taken for its count (or none), moved here from it, and
        // given back once.
        unsafe {
            drop_column(
                self.rows.map(NonNull::cast::<u8>),
                self.next,
                self.end,
                self.count,
                RowFacts::of::<T>(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;
    use core::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    use super::*;
    use crate::bounded::SeqGrow;

    /// A value that counts its drops in a cell.
    struct Counted<'a>(&'a Cell<u32>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get().saturating_add(1));
        }
    }

    /// The drops of [`Spaced`] values, and those of them that found their place misaligned: read by
    /// `one_body_drops_every_columns_values_where_they_lie` alone.
    static SPACED_DROPS: AtomicUsize = AtomicUsize::new(0);
    static SPACED_MISALIGNED: AtomicUsize = AtomicUsize::new(0);

    /// A value of no bytes that asks for an alignment of eight and counts its drops, and those
    /// made at a place not aligned for it.
    #[repr(align(8))]
    struct Spaced;

    impl Drop for Spaced {
        fn drop(&mut self) {
            if !(core::ptr::from_mut(self) as usize).is_multiple_of(core::mem::align_of::<Self>()) {
                SPACED_MISALIGNED.fetch_add(1, AtomicOrdering::Relaxed);
            }
            SPACED_DROPS.fetch_add(1, AtomicOrdering::Relaxed);
        }
    }

    /// A column takes no memory until its first value, then all of its count's rows at once, which
    /// never move, and refuses a value past its count though the build's `N` is larger; reading,
    /// popping and clearing an empty column take nothing. Turned red by a column that takes its rows
    /// before a value asks for them, takes one row at a time (the first row moves), or holds to `N`
    /// rather than its count.
    #[test]
    fn a_column_takes_its_rows_at_its_first_value_and_never_moves_them() {
        let mut column = FirstUse::<u64, 8>::counted(3);
        assert_eq!(column.count(), 3);
        assert_eq!(column.free_slots(), 3);
        assert!(column.as_slice().is_empty());
        assert_eq!(column.pop(), None);
        column.clear();
        column.truncate(0);
        assert!(
            !column.holds_rows(),
            "a read, a pop and a clear take nothing"
        );
        assert!(column.push(1).is_ok());
        assert!(column.holds_rows());
        let first: *const u64 = &column.as_slice()[0];
        assert!(column.push(2).is_ok());
        assert!(column.push(3).is_ok());
        assert!(
            core::ptr::eq(&column.as_slice()[0], first),
            "the rows never move"
        );
        match column.push(4) {
            Err(CapacityFull(back)) => assert_eq!(back, 4),
            Ok(()) => panic!("a value went in past the count"),
        }
        assert_eq!(column.as_slice(), &[1, 2, 3]);
        assert_eq!(column.free_slots(), 0);
    }

    /// A column counted past the build's `N` holds `N`, and a column of no rows refuses every value
    /// and takes nothing, an empty slice put in among them. Turned red by a count not held to `N`, or
    /// by a column that takes memory it has no row for.
    #[test]
    fn a_column_holds_its_count_to_the_build_and_one_of_no_rows_takes_nothing() {
        assert_eq!(FirstUse::<u8, 4>::counted(100).count(), 4);
        let mut none = FirstUse::<u8, 4>::counted(0);
        assert!(none.push(1).is_err());
        assert!(!none.make_room());
        assert!(none.extend_from_slice(&[]).is_ok());
        assert!(none.extend_from_slice(&[1]).is_err());
        assert!(none.resize(1, 0).is_err());
        assert!(!none.holds_rows());
    }

    /// A column of all zero bytes is an empty column of the build's bound, as one counted to the
    /// bound is, and the on-use policy's sequences are empty at zero bytes (`ZeroSeqs`), so a zeroed
    /// block holds its tables as the open would make them; a column counted under the bound keeps
    /// its count, and a bound past a `u32` is held to what one counts. Turned red by a count kept as
    /// itself (zero bytes would be a column of no rows) or a lowered count read the wrong way round.
    #[test]
    fn a_column_of_zero_bytes_is_an_empty_one_of_the_builds_bound() {
        fn zero_seqs<P: crate::bounded::ZeroSeqs>() {}
        zero_seqs::<crate::bounded::OnUse>();
        let at_bound = FirstUse::<u64, 8>::counted(8);
        assert_eq!(
            (at_bound.rows, at_bound.len, at_bound.lowered),
            (None, 0, 0),
            "a column of the bound is all zero bytes"
        );
        // SAFETY: `FirstUse` is `ZeroEmpty`: all zero bytes are a valid, empty column.
        let mut zeroed: FirstUse<u64, 8> = unsafe { core::mem::zeroed() };
        assert_eq!(zeroed.count(), 8);
        assert_eq!(zeroed.free_slots(), 8);
        assert!(!zeroed.holds_rows());
        assert!(zeroed.push(7).is_ok());
        assert!(zeroed.holds_rows());
        assert_eq!(zeroed.as_slice(), &[7]);
        let lowered = FirstUse::<u64, 8>::counted(3);
        assert_eq!((lowered.lowered, lowered.count()), (5, 3));
        assert_eq!(FirstUse::<u8, { usize::MAX }>::counted(5).count(), 5);
        // SAFETY: as above.
        let widest: FirstUse<u8, { usize::MAX }> = unsafe { core::mem::zeroed() };
        assert_eq!(widest.count(), u32::MAX as usize);
    }

    /// Order, removal and the bulk forms keep the shape every policy's sequence keeps, and the
    /// bulk forms refuse whole: a slice or a resize past the count takes nothing and changes
    /// nothing. Turned red by a refused bulk form that wrote part of itself.
    #[test]
    fn a_column_keeps_order_and_refuses_a_bulk_form_whole() {
        let mut column = FirstUse::<u8, 8>::counted(5);
        assert!(column.extend_from_slice(b"abc").is_ok());
        assert!(
            column.extend_from_slice(b"def").is_err(),
            "six bytes in a column of five"
        );
        assert_eq!(column.as_slice(), b"abc");
        assert!(column.resize(6, b'z').is_err());
        assert_eq!(column.as_slice(), b"abc");
        assert!(column.resize(5, b'z').is_ok());
        assert_eq!(column.as_slice(), b"abczz");
        assert_eq!(column.remove(1), b'b');
        column.retain(|b| *b != b'z');
        assert_eq!(column.as_slice(), b"ac");
        assert!(column.resize(1, b'q').is_ok());
        assert_eq!(column.as_slice(), b"a");
    }

    /// Every value put in a column is dropped once: by a truncation, by the column's drop, and by its
    /// iterator, whether the iterator handed it out or was dropped with it left. Turned red by a drop
    /// that skips a value, drops one twice, or drops a row no value was written to.
    #[test]
    fn every_value_of_a_column_is_dropped_once() {
        let drops = Cell::new(0);
        let mut column = FirstUse::<Counted<'_>, 4>::counted(4);
        for _ in 0..3 {
            assert!(column.push(Counted(&drops)).is_ok());
        }
        column.truncate(1);
        assert_eq!(drops.get(), 2);
        drop(column);
        assert_eq!(drops.get(), 3);

        let mut column = FirstUse::<Counted<'_>, 4>::counted(4);
        for _ in 0..3 {
            assert!(column.push(Counted(&drops)).is_ok());
        }
        let mut values = column.into_iter();
        drop(values.next());
        assert_eq!(drops.get(), 4);
        drop(values);
        assert_eq!(drops.get(), 6);

        let never = FirstUse::<Counted<'_>, 4>::counted(4);
        drop(never.into_iter());
        assert_eq!(drops.get(), 6, "a column that took nothing drops nothing");
    }

    /// The one drop of a column (`drop_column`) drops each value of a type of no bytes once, at a
    /// place aligned for it, whether the column or its iterator drops it, and the facts of a type
    /// with no drop give it no walk. Turned red by a drop handed the rows' mark (a dangling byte)
    /// as their place, by a walk that skips a value or repeats one, or by facts that walk the rows
    /// of a type with no drop.
    #[test]
    fn one_body_drops_every_columns_values_where_they_lie() {
        assert!(RowFacts::of::<u64>().drop.is_none(), "no drop, no walk");
        assert!(RowFacts::of::<Counted<'_>>().drop.is_some());
        assert_eq!(RowFacts::of::<Spaced>().size, 0);
        assert_eq!(RowFacts::of::<Spaced>().align, 8);

        let mut column = FirstUse::<Spaced, 4>::counted(4);
        for _ in 0..3 {
            assert!(column.push(Spaced).is_ok());
        }
        drop(column);
        assert_eq!(SPACED_DROPS.load(AtomicOrdering::Relaxed), 3);

        let mut column = FirstUse::<Spaced, 4>::counted(4);
        for _ in 0..3 {
            assert!(column.push(Spaced).is_ok());
        }
        let mut values = column.into_iter();
        drop(values.next());
        drop(values);
        assert_eq!(SPACED_DROPS.load(AtomicOrdering::Relaxed), 6);
        assert_eq!(
            SPACED_MISALIGNED.load(AtomicOrdering::Relaxed),
            0,
            "every value of no bytes is dropped at a place aligned for it"
        );
    }

    /// The one body that takes rows refuses an allocation past the address space, and one of no
    /// bytes, without asking the allocator. Turned red by an overflow of the rows' bytes that wraps
    /// to a smaller allocation.
    #[test]
    fn rows_past_the_address_space_or_of_no_bytes_are_not_taken() {
        assert!(take_rows(usize::MAX, 8, 2).is_none());
        assert!(take_rows(1, 1, usize::MAX).is_none());
        assert!(take_rows(8, 8, 0).is_none());
    }

    /// The one body that takes a column's rows marks rows of no bytes taken without asking the
    /// allocator, takes rows of a size whole, and leaves nothing marked where the allocator
    /// refuses; a column of rows of no bytes reads its values at a place aligned for them. Turned
    /// red by a mark read as a place of a row (`FirstUse::base` casting it), or a refusal marked
    /// taken.
    #[test]
    fn one_body_takes_every_columns_rows_and_marks_rows_of_no_bytes() {
        let mut rows = None;
        assert!(
            take_column(&mut rows, 0, 8, 4),
            "rows of no bytes are taken"
        );
        assert!(rows.is_some(), "and marked");

        let mut refused = None;
        let taken = crate::test_heap::refused(|| take_column(&mut refused, 8, 8, 2));
        assert!(!taken, "a refused allocation is no rows");
        assert!(refused.is_none(), "and marks nothing");

        let mut sized = None;
        assert!(
            take_column(&mut sized, 8, 8, 2),
            "CONTROL: the allocator has room"
        );
        let at = sized.expect("the rows");
        assert_eq!(at.as_ptr() as usize % 8, 0, "aligned for the rows");
        // SAFETY: `take_column` took these rows by `take_rows` of the same three.
        unsafe { give_rows(at, 8, 8, 2) };

        let mut empty = FirstUse::<[u64; 0], 4>::counted(2);
        assert!(empty.push([]).is_ok());
        assert!(empty.push([]).is_ok());
        assert!(empty.holds_rows());
        assert_eq!(empty.as_slice().len(), 2);
        assert_eq!(
            empty.as_slice().as_ptr() as usize % core::mem::align_of::<u64>(),
            0,
            "values of no bytes lie at a place aligned for them"
        );
        assert_eq!(empty.into_iter().count(), 2);
    }

    /// A value written where the column keeps it takes the column's rows at the first, as a push
    /// does, and one past the count is refused with its write not called. Turned red by a write in
    /// place that does not make the column's room first (`room_for`), which writes a row before the
    /// rows are taken or past the count.
    #[test]
    fn a_value_written_in_place_takes_the_rows_and_holds_the_count() {
        let mut column = FirstUse::<u64, 4>::counted(2);
        // SAFETY: the write leaves a whole value in its row and cannot unwind.
        let first = unsafe {
            column.push_in_place(|row| {
                row.write(7);
            })
        };
        assert_eq!(first.copied(), Some(7));
        assert!(column.holds_rows());
        let mut called = false;
        // SAFETY: as above, for each write.
        unsafe {
            assert!(column
                .push_in_place(|row| {
                    row.write(8);
                })
                .is_some());
            assert!(
                column
                    .push_in_place(|row| {
                        called = true;
                        row.write(9);
                    })
                    .is_none(),
                "one past the count"
            );
        }
        assert!(!called, "a refused write is not called");
        assert_eq!(column.as_slice(), &[7, 8]);
    }

    /// A column whose first value the heap has no room for hands the value back and takes nothing,
    /// and its next value, the heap having room again, takes the rows. Turned red by a
    /// column that answers a refused `take_column` as rows taken.
    #[test]
    fn what_the_heap_has_no_room_for_is_handed_back_and_takes_nothing() {
        let mut column = FirstUse::<u64, 4>::counted(2);
        let back = crate::test_heap::refused(|| column.push(7));
        assert!(matches!(back, Err(CapacityFull(7))));
        assert!(!column.holds_rows(), "a refused first value takes nothing");
        assert!(column.as_slice().is_empty());
        assert!(column.push(8).is_ok(), "the heap has room again");
        assert_eq!(column.as_slice(), &[8]);
    }
}
