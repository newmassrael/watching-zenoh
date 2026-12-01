// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Rows the build lays out inline at a capacity it states, which every operation reaches through
//! a slice whose length the table keeps in its own memory ([`FixedRows`]).
//!
//! A table kept as `[T; N]` is code of its capacity: the compiler unrolls a walk, a fill or a
//! drop of a few rows, folds `N` into its comparisons, and passes it into a callee that is not
//! inlined when every caller hands that callee the same length. Here the build sizes the storage
//! and nothing else: the count is read from memory, where the compiler does not see the constant
//! it was written from, so a walk of the rows is one body whatever `N` is, and the fill and the
//! drop are one body for every row type and every capacity (`fill_rows`, `drop_rows`). The
//! precedent is heapless's `VecView`: one implementation over a view whose length is a value, the
//! capacity only in the storage's type.

use core::mem::MaybeUninit;
use core::ops::{Deref, DerefMut};
use core::ptr::{addr_of_mut, NonNull};

use super::{drop_row, drop_rows};

/// `N` rows of `T` laid out inline, each holding a value while the table stands, read and written
/// as a slice of the count the table keeps (see the module). Made where it lies
/// ([`Self::write_in`]), so no frame holds the rows.
#[repr(C)]
pub struct FixedRows<T, const N: usize> {
    /// The rows that hold values, from the first: `N` once the table is made, none before.
    count: usize,
    rows: [MaybeUninit<T>; N],
}

impl<T, const N: usize> FixedRows<T, N> {
    /// Make the table at `place`, each of its `N` rows holding the value `make` returns for it,
    /// in the rows' order. A `make` that unwinds leaves the table holding none, the rows written
    /// before it leaked rather than dropped.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it; what it held is overwritten
    /// without being dropped.
    pub unsafe fn write_in(place: NonNull<Self>, mut make: impl FnMut() -> T) {
        let at = place.as_ptr();
        // The count the rows are filled to is opaque to the optimiser, so the fill below is a call
        // of the one body with a length, never a body made for this capacity.
        let count = core::hint::black_box(N);
        // SAFETY: the caller's contract: the place is valid for writes and aligned, so each field
        // is. The count says none until every row is written, so a `make` that unwinds leaves no
        // row counted that holds no value; each row written is one of the `N` the array lays out,
        // `size_of::<T>()` bytes apart, and is written once, whole, with a `T`.
        unsafe {
            addr_of_mut!((*at).count).write(0);
            let first = addr_of_mut!((*at).rows).cast::<u8>();
            fill_rows(first, count, core::mem::size_of::<T>(), &mut |row| {
                row.cast::<T>().write(make());
            });
            addr_of_mut!((*at).count).write(count);
        }
    }
}

impl<T, const N: usize> Deref for FixedRows<T, N> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        // SAFETY: the first `count` rows hold values (`Self::write_in`), at most the `N` the
        // array lays out, borrowed as the table is.
        unsafe { core::slice::from_raw_parts(self.rows.as_ptr().cast::<T>(), self.count) }
    }
}

impl<T, const N: usize> DerefMut for FixedRows<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: as `Deref`, borrowed alone as the table is.
        unsafe { core::slice::from_raw_parts_mut(self.rows.as_mut_ptr().cast::<T>(), self.count) }
    }
}

impl<T, const N: usize> Drop for FixedRows<T, N> {
    fn drop(&mut self) {
        // The count is cut first, so a drop that unwinds leaks the rows after it rather than
        // letting them be dropped twice.
        let count = core::mem::replace(&mut self.count, 0);
        if core::mem::needs_drop::<T>() {
            // SAFETY: the first `count` rows held values, `size_of::<T>()` bytes apart, which no
            // count covers now, so each is dropped once, by `drop_row::<T>`.
            unsafe {
                drop_rows(
                    self.rows.as_mut_ptr().cast::<u8>(),
                    count,
                    core::mem::size_of::<T>(),
                    drop_row::<T>,
                );
            }
        }
    }
}

/// Hand `write_one` each of `count` rows `stride` bytes apart from `first`, in their order: the
/// walk that fills a table's rows, one body for every row type and every count. Whether a row may
/// be written is `write_one`'s to know; this only steps through the addresses.
#[inline(never)]
fn fill_rows(first: *mut u8, count: usize, stride: usize, write_one: &mut dyn FnMut(*mut u8)) {
    let mut row = first;
    for _ in 0..count {
        write_one(row);
        row = row.wrapping_add(stride);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use std::rc::Rc;

    /// A row that counts its drops in the count it shares.
    struct Counted {
        tag: u32,
        dropped: Rc<Cell<u32>>,
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            self.dropped.set(self.dropped.get() + 1);
        }
    }

    /// The table made at a place of its own, the place leaked so it outlives the test's reads.
    fn made<T: 'static, const N: usize>(make: impl FnMut() -> T) -> &'static mut FixedRows<T, N> {
        let place = std::boxed::Box::leak(std::boxed::Box::new(
            MaybeUninit::<FixedRows<T, N>>::uninit(),
        ));
        // SAFETY: the place is a whole `FixedRows`'s, aligned, and holds nothing.
        unsafe {
            FixedRows::<T, N>::write_in(NonNull::from(&mut *place).cast(), make);
            place.assume_init_mut()
        }
    }

    /// A table made in place holds each of its rows, in the order `make` gave them, and is read
    /// and written as a slice of all of them. Turned red by a fill that skips a row or writes them
    /// out of order, or by a count other than the rows laid out.
    #[test]
    fn a_table_holds_every_row_in_the_order_it_was_made() {
        let mut next = 0u32;
        let rows = made::<u32, 4>(|| {
            next += 1;
            next * 10
        });
        assert_eq!(&rows[..], [10, 20, 30, 40]);
        rows[2] = 33;
        assert_eq!(rows.get(2), Some(&33), "written through the slice");
        assert_eq!(rows.get(4), None, "no row past the four laid out");
    }

    /// The table's drop drops each row's value once; a table of no rows drops nothing. Turned red
    /// by a drop that leaves a row undropped or drops one twice (`Drop for FixedRows`).
    #[test]
    fn a_dropped_table_drops_each_row_once() {
        let dropped = Rc::new(Cell::new(0));
        let mut tag = 0;
        let place = std::boxed::Box::leak(std::boxed::Box::new(
            MaybeUninit::<FixedRows<Counted, 3>>::uninit(),
        ));
        // SAFETY: the place is a whole `FixedRows`'s, aligned, and holds nothing; it is read as a
        // table once made and dropped once.
        unsafe {
            FixedRows::<Counted, 3>::write_in(NonNull::from(&mut *place).cast(), || {
                tag += 1;
                Counted {
                    tag,
                    dropped: Rc::clone(&dropped),
                }
            });
            let tags: std::vec::Vec<u32> =
                place.assume_init_ref().iter().map(|row| row.tag).collect();
            assert_eq!(tags, [1, 2, 3]);
            assert_eq!(
                dropped.get(),
                0,
                "CONTROL: nothing dropped while the table stands"
            );
            place.assume_init_drop();
        }
        assert_eq!(dropped.get(), 3, "each row once");
        let none = made::<Counted, 0>(|| unreachable!("a table of no rows makes none"));
        assert!(none.is_empty());
    }

    /// A `make` that unwinds leaves the table holding none: the rows written before it are
    /// leaked, never dropped by the table, and the table reads as empty. Turned red by a count
    /// written before the rows are, which would drop a row that holds no value.
    #[test]
    fn a_make_that_unwinds_leaves_the_table_holding_none() {
        let dropped = Rc::new(Cell::new(0));
        let place = std::boxed::Box::leak(std::boxed::Box::new(
            MaybeUninit::<FixedRows<Counted, 3>>::uninit(),
        ));
        let at = NonNull::from(&mut *place).cast::<FixedRows<Counted, 3>>();
        let mut written = 0;
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: the place is a whole `FixedRows`'s, aligned, and holds nothing.
            unsafe {
                FixedRows::write_in(at, || {
                    written += 1;
                    assert!(written < 3, "the third row unwinds");
                    Counted {
                        tag: written,
                        dropped: Rc::clone(&dropped),
                    }
                });
            }
        }));
        assert!(unwound.is_err(), "CONTROL: the third row unwound");
        // SAFETY: the count was written before `make` ran, so the place holds a table of no rows.
        let table = unsafe { place.assume_init_mut() };
        assert!(table.is_empty(), "no row counted");
        // SAFETY: the table stands at the place and is dropped once.
        unsafe { place.assume_init_drop() };
        assert_eq!(
            dropped.get(),
            0,
            "the two rows written are leaked, not dropped"
        );
    }
}
