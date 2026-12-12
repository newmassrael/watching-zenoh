// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A counted table of rows, each a value made in an allocation of its own at the row's first use
//! and kept where it lies until the table is dropped ([`OnceRows`]): what the read slots of the
//! faces and the places of the faces' rooms lie in where the session's tables take their memory on
//! use. A row is read through a shared reference by every read, with no lock:
//! its value is published whole, once, and never moved or let go of while the table stands, so a
//! reader that sees the row made reads a value that stays. A table held under a lock of its own
//! (the rooms') makes and changes its values with the table held alone instead.

use core::alloc::Layout;
use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

use wz_session_core::bounded::{Arena, BoundedVec, LendRefused, OnUse, Placer, ARENA_ALIGN};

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

/// A table of rows lent from a session's arena at the open, at most `N`, whose values are made
/// one at a time, each where its row lies at its row's first use, and kept there until the table
/// is dropped: [`OnceRows`]' rows in the arena's memory. Whether each row's value is made is a
/// byte of its own, every row's byte together before the values, so a walk of the rows reads
/// those bytes and no value's page. The open writes none of them: a row holds no value at a zero
/// byte, so over a zeroed arena the pages of the rows no value was made in stay unwritten and
/// unread. A reader walks the rows with no lock while a value is made, as it walks `OnceRows`'.
pub struct LentOnceRows<T, const N: usize> {
    /// One byte for each row, `true` once its value is made.
    made: NonNull<AtomicBool>,
    /// The rows' values, in row order, after the bytes.
    values: NonNull<UnsafeCell<MaybeUninit<T>>>,
    count: usize,
    /// The table owns each value made in it, as a `Box` owns its value.
    _owns: PhantomData<T>,
}

// SAFETY: as `OnceRows`': the table owns each value made in it, so it is sent with the table.
unsafe impl<T: Send, const N: usize> Send for LentOnceRows<T, N> {}
// SAFETY: as `OnceRows`': a shared table hands `&T` to every holder, and a value is made by the
// one maker its caller lets run (`Self::made`), which the table's owner drops.
unsafe impl<T: Send + Sync, const N: usize> Sync for LentOnceRows<T, N> {}

impl<T, const N: usize> LentOnceRows<T, N> {
    /// The bytes a plan lays out for each row: its value and, at most, its share of the bytes
    /// that say which rows are made, padded to the value's alignment.
    pub const ROW_BYTES: usize = core::mem::size_of::<T>() + core::mem::align_of::<T>();

    /// Where the values start after `rows` bytes of flags: the next offset aligned for a value.
    const fn values_at(rows: usize) -> usize {
        rows.next_multiple_of(core::mem::align_of::<T>())
    }

    /// A table of `rows` rows lent from `arena`, none holding a value, written by nothing where
    /// the arena is zeroed. Refused, taking nothing, past `N` rows or past what the arena has left.
    pub fn lent(arena: &mut Arena, rows: usize) -> Result<Self, LendRefused> {
        Self::unmade(arena, rows).map(UnmadeOnceRows::rows)
    }

    /// The rows of a table of `rows` rows lent from `arena` as [`Self::lent`] lends them, with no
    /// table made over them yet. Refused, taking nothing, past `N` rows or past what the arena has
    /// left.
    pub fn unmade(arena: &mut Arena, rows: usize) -> Result<UnmadeOnceRows<T, N>, LendRefused> {
        const {
            assert!(
                core::mem::align_of::<T>() <= ARENA_ALIGN,
                "an arena's span is aligned for a value"
            )
        };
        if rows > N {
            return Err(LendRefused::OverCeiling { rows, ceiling: N });
        }
        let at = arena.lend_zeroed_span(Self::span_bytes(rows))?;
        Ok(UnmadeOnceRows {
            at,
            count: rows,
            _of: PhantomData,
        })
    }

    /// The rows of a table of `rows` rows placed by `lend` as the session's plan counted them, as
    /// [`Self::unmade`] lends them; rows of none past `N` or once a table was short, which the
    /// placer answers once for its set ([`Placer::whole`]).
    pub fn placed(lend: &mut Placer<'_>, rows: usize) -> UnmadeOnceRows<T, N> {
        const {
            assert!(
                core::mem::align_of::<T>() <= ARENA_ALIGN,
                "an arena's span is aligned for a value"
            )
        };
        // Past `N` the span is none, which the placer keeps as the set's shortfall.
        let bytes = if rows > N {
            None
        } else {
            Self::span_bytes(rows)
        };
        match lend.zeroed_span(bytes) {
            Some(at) => UnmadeOnceRows {
                at,
                count: rows,
                _of: PhantomData,
            },
            None => UnmadeOnceRows::default(),
        }
    }

    /// The bytes of the span of `rows` rows: their flags, then their values from the next offset
    /// aligned for one. `None` past the address space.
    const fn span_bytes(rows: usize) -> Option<usize> {
        match rows.checked_mul(core::mem::size_of::<T>()) {
            Some(values) => values.checked_add(Self::values_at(rows)),
            None => None,
        }
    }

    /// Row `row`'s flag and value's place, past the rows `None`.
    fn slot(&self, row: usize) -> Option<(&AtomicBool, &UnsafeCell<MaybeUninit<T>>)> {
        // SAFETY: the flags and the values lie whole in the span lent at `Self::lent`, which
        // outlives the table, and a row below the count has one of each.
        (row < self.count).then(|| unsafe {
            (
                &*self.made.as_ptr().add(row),
                &*self.values.as_ptr().add(row),
            )
        })
    }

    /// The value of row `row`, once it was made; `None` past the rows or before.
    pub fn get(&self, row: usize) -> Option<&T> {
        let (made, value) = self.slot(row)?;
        // SAFETY: the flag is set, with release, after the whole value was written where it lies
        // (`Self::made`), and the value is dropped only by the table's drop, which no shared
        // reference outlives.
        made.load(Ordering::Acquire)
            .then(|| unsafe { (*value.get()).assume_init_ref() })
    }

    /// The rows, how many.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether the table has no row.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Every row in order, each its value once it was made.
    pub fn rows(&self) -> impl DoubleEndedIterator<Item = Option<&T>> + ExactSizeIterator {
        (0..self.count).map(|row| self.get(row))
    }

    /// The values made, in the order of their rows.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.rows().flatten()
    }

    /// The values made, in the order of their rows, with the table held alone.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let (made, values) = (self.made, self.values);
        (0..self.count).filter_map(move |row| {
            // SAFETY: the table is held alone, so each row is reached by this walk alone, once.
            unsafe {
                let made = &mut *made.as_ptr().add(row);
                if *made.get_mut() {
                    // SAFETY: the row's value was made whole.
                    Some((*values.as_ptr().add(row)).get_mut().assume_init_mut())
                } else {
                    None
                }
            }
        })
    }

    /// The value of row `row`, made by `write` where the row lies, where it holds none yet.
    /// `None`, `write` not called, past the rows.
    ///
    /// # Safety
    /// `write` leaves a whole `T` at the pointer it is handed, which is aligned for `T` and
    /// valid for writes of one, and does not unwind; no other make of the table runs while this
    /// one does (its caller makes rows under one lock).
    pub unsafe fn made(&self, row: usize, write: impl FnOnce(NonNull<T>)) -> Option<&T> {
        let (made, value) = self.slot(row)?;
        if made.load(Ordering::Acquire) {
            // SAFETY: as `Self::get`.
            return Some(unsafe { (*value.get()).assume_init_ref() });
        }
        // SAFETY: the row holds no value and no other make runs (the caller's contract), and no
        // reader reaches the value until the flag is set, so the place is this call's alone.
        let at = unsafe { NonNull::new_unchecked(value.get().cast::<T>()) };
        write(at);
        made.store(true, Ordering::Release);
        // SAFETY: the value is whole (the caller's contract) and the row keeps it from here.
        Some(unsafe { at.as_ref() })
    }
}

impl<T, const N: usize> Drop for LentOnceRows<T, N> {
    fn drop(&mut self) {
        for value in self.iter_mut() {
            // SAFETY: each value made is dropped once, here, in place; the memory is the arena's,
            // which outlives the table.
            unsafe { core::ptr::drop_in_place(value) };
        }
    }
}

/// The rows of a [`LentOnceRows`] lent from an arena with no table made over them yet
/// ([`LentOnceRows::unmade`]): no value lies in them and none is dropped, so whoever holds them
/// until the table is made owes nothing on a refusal between. The one table over the rows is made
/// by consuming them ([`Self::rows`]).
pub struct UnmadeOnceRows<T, const N: usize> {
    /// The span's first byte: the rows' flags, then their values.
    at: NonNull<u8>,
    count: usize,
    _of: PhantomData<fn() -> T>,
}

impl<T, const N: usize> UnmadeOnceRows<T, N> {
    /// The table over the rows, none holding a value.
    pub fn rows(self) -> LentOnceRows<T, N> {
        // SAFETY: the span holds `count` flag bytes, each zero, and, from `values_at(count)`,
        // aligned for `T` as the span's start is (`ARENA_ALIGN`), `count` values
        // (`LentOnceRows::unmade`); consumed here, so no other table is made over it. Or the
        // dangling rows of none of `Default`, which no row reaches.
        let values = unsafe {
            NonNull::new_unchecked(
                self.at
                    .as_ptr()
                    .add(LentOnceRows::<T, N>::values_at(self.count)),
            )
        };
        LentOnceRows {
            made: self.at.cast::<AtomicBool>(),
            values: values.cast::<UnsafeCell<MaybeUninit<T>>>(),
            count: self.count,
            _owns: PhantomData,
        }
    }
}

/// Rows of none: what a lend that was refused hands back
/// (`wz_session_core::bounded::TableLender::lend_with`), and what is left once the table is made
/// over the rows a holder kept.
impl<T, const N: usize> Default for UnmadeOnceRows<T, N> {
    fn default() -> Self {
        Self {
            at: NonNull::dangling(),
            count: 0,
            _of: PhantomData,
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

    /// An arena over a leaked region of `bytes`, every byte `fill`, told it is zeroed or not.
    fn arena_over(bytes: usize, fill: u8, zeroed: bool) -> (Arena, NonNull<u8>) {
        #[repr(C, align(16))]
        #[derive(Clone, Copy)]
        struct Block([u8; ARENA_ALIGN]);
        let region: &'static mut [Block] =
            alloc::vec![Block([fill; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        let base = NonNull::from(region).cast::<u8>();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds `bytes` bytes and is leaked; an
        // arena told it is zeroed over a region that is not shows what its lend writes.
        let arena = unsafe {
            if zeroed {
                Arena::over_zeroed(base, bytes)
            } else {
                Arena::over(base, bytes)
            }
        };
        (arena, base)
    }

    /// Rows lent from a zeroed arena are written by nothing until a value is made, then the made
    /// row alone; a value is made at its row's first use, kept where it lies, and dropped once
    /// with the table; the rows' flags lie together before every value. Turned red by a lend that
    /// writes its rows, by a make that writes a row beside its own, by a make that makes a second
    /// value for a row that holds one, by a drop that skips a made value, or by flags laid beside
    /// each value.
    #[test]
    fn a_lent_rows_value_is_made_where_it_lies_and_the_rest_stay_unwritten() {
        const MARK: u8 = 0x5a;
        type Rows<'d> = LentOnceRows<Counted<'d>, 4>;
        let size = core::mem::size_of::<Counted<'_>>();
        let values = Rows::values_at(3);
        let bytes = (3 * Rows::ROW_BYTES).next_multiple_of(ARENA_ALIGN);
        let (mut arena, base) = arena_over(bytes, MARK, true);
        // The rows' flags, the span's first bytes, are zero, rows that hold no value; the values
        // after them are marked, the bytes a lend or a make of another row must not write.
        for at in 0..3 {
            // SAFETY: the region's bytes, leaked, written before the arena lends any of them.
            unsafe { base.as_ptr().add(at).write(0) };
        }
        let value_bytes = |at: usize| {
            // SAFETY: the region's bytes, leaked; a value's bytes are read as bytes alone.
            unsafe { core::slice::from_raw_parts(base.as_ptr().add(values + at * size), size) }
                .to_vec()
        };
        let drops = Cell::new(0);
        let table = Rows::lent(&mut arena, 3).expect("the arena holds the rows");
        assert!(
            (0..3).all(|at| value_bytes(at).iter().all(|byte| *byte == MARK)),
            "the lend wrote its rows"
        );
        // SAFETY: `write_at` writes a whole value, and no other make runs.
        let first = unsafe { table.made(1, |at| write_at(at, &drops, 7)) }.expect("row 1");
        assert_eq!(first.id, 7);
        assert!(
            [0, 2]
                .iter()
                .all(|at| value_bytes(*at).iter().all(|byte| *byte == MARK)),
            "the make wrote another row"
        );
        // SAFETY: as above; the row holds a value, so `write` is not called.
        let again = unsafe { table.made(1, |_| unreachable!("the row holds its value")) };
        assert!(again.is_some_and(|again| core::ptr::eq(again, first)));
        assert!(table.get(0).is_none() && table.get(2).is_none());
        // SAFETY: as above; past the rows `write` is not called.
        assert!(unsafe { table.made(3, |_| unreachable!("past the rows")) }.is_none());
        assert_eq!(drops.get(), 0, "nothing is dropped while the table stands");
        drop(table);
        assert_eq!(
            drops.get(),
            1,
            "the value made is dropped once, with the table"
        );
    }

    /// Over zero bytes every row reads empty, a value made reads made, and the table's drop drops
    /// the made value alone. A count past the table's bound is refused, taking nothing. Turned
    /// red by a row whose empty state is not all zero bytes, or by a count clamped to the bound.
    #[test]
    fn lent_rows_over_zero_bytes_read_empty_and_a_count_past_the_bound_is_refused() {
        type Rows<'d> = LentOnceRows<Counted<'d>, 4>;
        let (mut arena, _) = arena_over(8 * Rows::ROW_BYTES + ARENA_ALIGN, 0, false);
        assert!(matches!(
            Rows::lent(&mut arena, 5),
            Err(LendRefused::OverCeiling {
                rows: 5,
                ceiling: 4
            })
        ));
        let drops = Cell::new(0);
        let table = Rows::lent(&mut arena, 4).expect("the arena holds the rows");
        assert!(
            table.rows().all(|row| row.is_none()),
            "no row holds a value"
        );
        // SAFETY: `write_at` writes a whole value, and no other make runs.
        unsafe { table.made(2, |at| write_at(at, &drops, 9)) }.expect("row 2");
        assert_eq!(table.get(2).map(|made| made.id), Some(9));
        assert_eq!(table.iter().count(), 1);
        drop(table);
        assert_eq!(drops.get(), 1, "the table drops the one value made");
    }

    /// Rows placed by a placer take the span a lend of the same rows takes, read empty over memory
    /// that held other bytes, and make a table of each of them; rows past the bound are placed as
    /// none, taking nothing, and the placer's set is not whole. Turned red by a placement of another
    /// span than the lend's, rows placed past the bound, or a span not zeroed.
    #[test]
    fn placed_rows_take_the_lends_span_and_rows_past_the_bound_are_none() {
        type Rows<'d> = LentOnceRows<Counted<'d>, 4>;
        let (mut lent, _) = arena_over(4 * Rows::ROW_BYTES + ARENA_ALIGN, 0x5a, false);
        let _rows = Rows::unmade(&mut lent, 3).expect("the arena holds the rows");
        let (mut arena, _) = arena_over(4 * Rows::ROW_BYTES + ARENA_ALIGN, 0x5a, false);
        let mut place = Placer::over(&mut arena);
        let unmade = Rows::placed(&mut place, 3);
        assert_eq!(place.whole(), Ok(()));
        assert_eq!(
            arena.high_water(),
            lent.high_water(),
            "CONTROL: the lend's span"
        );
        let table = unmade.rows();
        assert_eq!(table.len(), 3);
        assert!(
            table.rows().all(|row| row.is_none()),
            "no row holds a value"
        );

        let (mut arena, _) = arena_over(8 * Rows::ROW_BYTES + ARENA_ALIGN, 0, false);
        let mut place = Placer::over(&mut arena);
        let past = Rows::placed(&mut place, 5);
        assert!(place.whole().is_err(), "rows past the bound are not placed");
        assert!(past.rows().is_empty());
        assert_eq!(arena.high_water(), 0, "rows past the bound take nothing");
    }

    /// The rows a refused lend hands back make a table that holds no value and refuses every make
    /// without calling it; rows lent with no table made take their bytes at the lend, and the
    /// table made over them later has each of them. Turned red by rows of none that count a row
    /// (`UnmadeOnceRows::default`), or a table made over lent rows with another count.
    #[test]
    fn a_table_of_no_row_refuses_every_make() {
        type Rows<'d> = LentOnceRows<Counted<'d>, 4>;
        let (mut arena, _) = arena_over(4 * Rows::ROW_BYTES + ARENA_ALIGN, 0, false);
        let unmade = Rows::unmade(&mut arena, 3).expect("the arena holds the rows");
        assert!(arena.high_water() > 0, "the rows are taken at the lend");
        assert_eq!(unmade.rows().len(), 3);
        let table = UnmadeOnceRows::<Counted<'_>, 4>::default().rows();
        assert!(table.is_empty(), "a table of no row");
        assert!(table.get(0).is_none());
        assert_eq!(table.rows().count(), 0);
        // SAFETY: the table has no row, so `write` is not called.
        assert!(unsafe { table.made(0, |_| unreachable!("a table of no row")) }.is_none());
    }
}
