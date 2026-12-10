// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Rows the build lays out inline at a capacity it states, which every operation reaches through
//! a slice whose length the table keeps in its own memory ([`PlacedRows`]).
//!
//! A table kept as `[T; N]` is code of its capacity: the compiler unrolls a walk, a fill or a
//! drop of a few rows, folds `N` into its comparisons, and passes it into a callee that is not
//! inlined when every caller hands that callee the same length. Here the build sizes the storage
//! and nothing else: how many rows are made and how many the storage holds are read from memory,
//! where the compiler does not see the constant they were written from, so a walk of the rows is
//! one body whatever `N` is, and the making and the drop are one body for every row type and every
//! capacity (`make_rows`, `drop_rows`). Only the memory grows with `N`, as the rows an
//! [`Arena`](super::Arena) lends a [`Lent`](super::Lent) table do. The precedent is heapless's
//! `VecView`: one implementation over a view whose length is a value, the capacity only in the
//! storage's type.

use core::fmt;
use core::mem::MaybeUninit;
use core::ops::{Deref, DerefMut};
use core::ptr::{addr_of_mut, NonNull};

use super::{drop_row, drop_rows};

/// Rows whose storage the build sizes where the table that holds them lies, `N` of them, of which
/// the first are made and the rest hold nothing, read and written as a slice of the rows made (see
/// the module).
///
/// The rows are made by [`Self::make_with`], or where they lie by [`Self::write_in`] with no
/// frame of their size on the way, as many as the table's maker asks, at most `N`, and are not
/// moved after: a row may be reached by its address while the rows stand.
// `repr(C)`: the head lies first, at the same offset for every `N`.
#[repr(C)]
pub struct PlacedRows<T, const N: usize> {
    head: RowsHead,
    rows: [MaybeUninit<T>; N],
}

/// What [`PlacedRows`] keeps of its rows, read from memory by each walk over them.
#[repr(C)]
struct RowsHead {
    /// The rows made: the first of the storage.
    made: usize,
    /// The rows the storage holds: `N`, kept as a value so no walk reads `N`.
    room: usize,
}

impl<T, const N: usize> PlacedRows<T, N> {
    /// The rows the storage holds, read off its type: what a bound derived from the storage reads.
    pub const ROWS: usize = N;

    /// No row made.
    pub const fn new() -> Self {
        Self {
            head: RowsHead { made: 0, room: N },
            rows: [const { MaybeUninit::uninit() }; N],
        }
    }

    /// [`Self::new`] made at `place`, nothing written to its rows: rows made where the table that
    /// holds them lies, with no frame of their size on the way.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it, and holds no row whose value
    /// is still to be dropped.
    pub unsafe fn init_at(place: NonNull<Self>) {
        // SAFETY: the caller's; the rows are `MaybeUninit`, so the head alone makes the value whole.
        unsafe {
            addr_of_mut!((*place.as_ptr()).head).write(RowsHead { made: 0, room: N });
        }
    }

    /// The rows made at `place`: [`Self::init_at`], and then the first `count` of the storage, all
    /// of it where `count` is past it, made where they lie by `make`, handed each row's index in
    /// order. A `make` that unwinds leaves the rows made before it, which the rows drop as theirs.
    ///
    /// # Safety
    /// As [`Self::init_at`].
    pub unsafe fn write_in(place: NonNull<Self>, count: usize, make: impl FnMut(usize) -> T) {
        // SAFETY: the caller's; once the head is written the value is whole, and nothing else
        // reaches it while it is borrowed to make its rows.
        unsafe {
            Self::init_at(place);
            (*place.as_ptr()).make_with(count, make);
        }
    }

    /// Make the rows anew: those made before are dropped, and then the first `count` of the
    /// storage, all of it where `count` is past it, are made by `make`, handed each row's index in
    /// order.
    pub fn make_with(&mut self, count: usize, make: impl FnMut(usize) -> T) {
        self.drop_made();
        self.make_to(count, make);
    }

    /// Make the rows past those made, until the first `count` of the storage are, all of it where
    /// `count` is past it, by `make`, handed each row's index in order; those made before stay as
    /// they are.
    pub fn make_to(&mut self, count: usize, mut make: impl FnMut(usize) -> T) {
        let first = self.rows.as_mut_ptr().cast::<u8>();
        let mut write = |at: *mut u8, index: usize| {
            // SAFETY: `make_rows` hands each row of the storage it makes once, aligned for a `T`
            // and holding no value.
            unsafe { at.cast::<T>().write(make(index)) }
        };
        // The count is opaque to the optimiser, so a caller that asks for a constant, the storage's
        // `N` among them, still calls the one body with a length, never a body made for it.
        let count = core::hint::black_box(count);
        // SAFETY: `first` is the first of the storage's `room` rows, `size_of::<T>()` apart, the
        // first `made` of which hold values and the rest none, and `write` makes a `T` at the row
        // it is handed.
        unsafe {
            make_rows(
                &mut self.head,
                first,
                core::mem::size_of::<T>(),
                count,
                &mut write,
            );
        }
    }

    /// The last row made, which the rows hold no more; `None` where none is made.
    pub fn pop(&mut self) -> Option<T> {
        let last = self.head.made.checked_sub(1)?;
        self.head.made = last;
        // SAFETY: the row was made, so it lies in the storage and holds a value, which no count
        // covers now: it is read out once.
        Some(unsafe { self.rows.as_ptr().cast::<T>().add(last).read() })
    }

    /// How many rows the storage holds, made or not.
    pub fn room(&self) -> usize {
        self.head.room
    }

    /// The rows made.
    pub fn as_slice(&self) -> &[T] {
        // SAFETY: the first `made` rows hold values, and `made` is at most `room`, which is `N`.
        unsafe { core::slice::from_raw_parts(self.rows.as_ptr().cast::<T>(), self.head.made) }
    }

    /// The rows made, to write.
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: as `as_slice`, borrowed mutably through `self`.
        unsafe {
            core::slice::from_raw_parts_mut(self.rows.as_mut_ptr().cast::<T>(), self.head.made)
        }
    }

    /// Drop the rows made, which leaves none. The count is cut first, so a drop that unwinds
    /// leaks the rows after it rather than letting them be dropped twice.
    fn drop_made(&mut self) {
        let made = core::mem::replace(&mut self.head.made, 0);
        if core::mem::needs_drop::<T>() {
            // SAFETY: the first `made` rows hold values `size_of::<T>()` apart, which no count
            // covers now, so each is dropped once, by `drop_row::<T>`.
            unsafe {
                drop_rows(
                    self.rows.as_mut_ptr().cast::<u8>(),
                    made,
                    core::mem::size_of::<T>(),
                    drop_row::<T>,
                );
            }
        }
    }
}

impl<T, const N: usize> Default for PlacedRows<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> Drop for PlacedRows<T, N> {
    fn drop(&mut self) {
        self.drop_made();
    }
}

impl<T, const N: usize> Deref for PlacedRows<T, N> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T, const N: usize> DerefMut for PlacedRows<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.as_mut_slice()
    }
}

impl<T: fmt::Debug, const N: usize> fmt::Debug for PlacedRows<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

/// Make rows of a [`PlacedRows`] from its first not made, `stride` bytes apart from `first`, by
/// `make`, until `count` are made or the storage is full: the one walk that makes rows, for every
/// row type and every storage, its bounds read from `head`.
///
/// # Safety
/// `first` is the first of `head.room` rows `stride` bytes apart, the first `head.made` of which
/// hold values and the rest none, and `make` makes a value at the row it is handed.
#[inline(never)]
unsafe fn make_rows(
    head: &mut RowsHead,
    first: *mut u8,
    stride: usize,
    count: usize,
    make: &mut dyn FnMut(*mut u8, usize),
) {
    let goal = count.min(head.room);
    while head.made < goal {
        let index = head.made;
        make(first.wrapping_add(index.wrapping_mul(stride)), index);
        // Counted once the row is made, so rows a panicking `make` left are dropped and no more.
        head.made = index.wrapping_add(1);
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

    /// The rows made at a place of their own by `write_in`, every row of the storage, the place
    /// leaked so it outlives the test's reads.
    fn made<T: 'static, const N: usize>(
        make: impl FnMut(usize) -> T,
    ) -> &'static mut PlacedRows<T, N> {
        let place = std::boxed::Box::leak(std::boxed::Box::new(
            MaybeUninit::<PlacedRows<T, N>>::uninit(),
        ));
        // SAFETY: the place is a whole `PlacedRows`'s, aligned, and holds nothing.
        unsafe {
            PlacedRows::<T, N>::write_in(NonNull::from(&mut *place).cast(), usize::MAX, make);
            place.assume_init_mut()
        }
    }

    /// Placed rows make as many rows as they are asked, at most their storage, each handed its index
    /// in order, and are made anew the next time. Turned red by rows that read the count asked past
    /// the storage (`make_rows`'s `count.min(head.room)`), or that keep the rows of an earlier make.
    #[test]
    fn placed_rows_make_the_rows_asked_at_most_their_storage() {
        let mut rows: PlacedRows<usize, 3> = PlacedRows::new();
        assert!(rows.is_empty(), "no row before one is made");
        rows.make_with(2, |index| index.wrapping_mul(10));
        assert_eq!(rows.as_slice(), [0, 10]);
        rows.make_with(usize::MAX, |index| index.wrapping_add(7));
        assert_eq!(
            rows.as_slice(),
            [7, 8, 9],
            "the storage's rows, and no more"
        );
        rows.make_with(0, |index| index);
        assert!(rows.is_empty(), "rows made anew at no row hold none");
        rows.make_with(1, |_| 1);
        if let Some(row) = rows.first_mut() {
            *row = 5;
        }
        assert_eq!(rows.as_slice(), [5], "a made row is written in place");
    }

    /// Rows made past those made keep the ones before and stop at the storage, and the last row made
    /// is handed out, the storage keeping its room for it to be made again. Turned red by a make
    /// that starts over (`make_to`), or by a `pop` that leaves the row it hands out among those
    /// made, dropped a second time.
    #[test]
    fn placed_rows_grow_and_shrink_at_their_end() {
        let dropped = Rc::new(Cell::new(0));
        let counted = |index: usize| Counted {
            tag: index as u32,
            dropped: Rc::clone(&dropped),
        };
        let tags = |rows: &PlacedRows<Counted, 3>| -> std::vec::Vec<u32> {
            rows.iter().map(|row| row.tag).collect()
        };
        let mut rows: PlacedRows<Counted, 3> = PlacedRows::new();
        assert!(rows.pop().is_none(), "no row made, none handed out");
        assert_eq!(rows.room(), 3);
        rows.make_to(2, counted);
        rows.make_to(1, |_| unreachable!("the rows asked for are made"));
        assert_eq!(tags(&rows), [0, 1]);
        rows.make_to(usize::MAX, counted);
        assert_eq!(tags(&rows), [0, 1, 2], "the storage's rows, and no more");
        assert_eq!(dropped.get(), 0, "the rows made before stay");
        assert_eq!(rows.pop().map(|row| row.tag), Some(2));
        assert_eq!(dropped.get(), 1, "the row handed out, dropped by its taker");
        assert_eq!((tags(&rows), rows.room()), (std::vec![0, 1], 3));
        rows.make_to(3, counted);
        assert_eq!(tags(&rows), [0, 1, 2], "made again");
        drop(rows);
        assert_eq!(dropped.get(), 4, "each row once");
    }

    /// Placed rows drop each row they made once, and no row they did not make: those of an earlier
    /// make when they are made anew, and those they hold when they are dropped. Turned red by a drop
    /// that walks the storage in place of the rows made (`drop_made`'s `made`), or that forgets the
    /// rows of an earlier make.
    #[test]
    fn placed_rows_drop_each_row_they_made_once() {
        let dropped = Rc::new(Cell::new(0));
        let counted = |index: usize| Counted {
            tag: index as u32,
            dropped: Rc::clone(&dropped),
        };
        let mut rows: PlacedRows<Counted, 4> = PlacedRows::new();
        rows.make_with(2, counted);
        assert_eq!(
            dropped.get(),
            0,
            "CONTROL: nothing dropped while the rows stand"
        );
        rows.make_with(3, counted);
        assert_eq!(dropped.get(), 2, "the two rows of the earlier make");
        drop(rows);
        assert_eq!(
            dropped.get(),
            5,
            "the three rows made, and not the fourth, never made"
        );
    }

    /// Placed rows made where they lie, whatever the memory held, are the ones `new` makes: no row
    /// until rows are made, and as many as the storage holds then; written in place to a count
    /// below the storage, they hold that many. Turned red by `init_at` that leaves the count of
    /// rows made, or of the storage's rows, as the memory held it, or by `write_in` that makes
    /// every row of the storage whatever it is asked.
    #[test]
    fn placed_rows_made_in_place_are_the_new_ones() {
        let mut place = std::boxed::Box::<PlacedRows<u16, 5>>::new_uninit();
        // SAFETY: the box's own memory, written as bytes, which a `MaybeUninit` holds as they are.
        unsafe {
            place
                .as_mut_ptr()
                .cast::<u8>()
                .write_bytes(0xA5, core::mem::size_of::<PlacedRows<u16, 5>>());
        }
        // SAFETY: the box's place is valid and aligned for the rows, and holds none to drop.
        let mut rows = unsafe {
            PlacedRows::init_at(NonNull::from(&mut *place).cast::<PlacedRows<u16, 5>>());
            place.assume_init()
        };
        assert!(rows.is_empty(), "no row made");
        rows.make_with(usize::MAX, |index| index as u16);
        assert_eq!(rows.as_slice(), [0, 1, 2, 3, 4]);
        let mut place = std::boxed::Box::<PlacedRows<u16, 5>>::new_uninit();
        // SAFETY: as above; the place holds nothing to drop.
        let rows = unsafe {
            PlacedRows::write_in(
                NonNull::from(&mut *place).cast::<PlacedRows<u16, 5>>(),
                2,
                |index| index as u16 + 1,
            );
            place.assume_init()
        };
        assert_eq!(rows.as_slice(), [1, 2], "the two rows asked of five");
    }

    /// Rows made in place hold each of the storage's rows, in the order `make` gave them, and are
    /// read and written as a slice of all of them. Turned red by a fill that skips a row or writes
    /// them out of order, or by a count other than the rows laid out.
    #[test]
    fn a_table_holds_every_row_in_the_order_it_was_made() {
        let rows = made::<u32, 4>(|index| (index as u32 + 1) * 10);
        assert_eq!(&rows[..], [10, 20, 30, 40]);
        rows[2] = 33;
        assert_eq!(rows.get(2), Some(&33), "written through the slice");
        assert_eq!(rows.get(4), None, "no row past the four laid out");
    }

    /// Rows made in place drop each row's value once; rows of no storage drop nothing. Turned red
    /// by a drop that leaves a row undropped or drops one twice (`Drop for PlacedRows`).
    #[test]
    fn a_dropped_table_drops_each_row_once() {
        let dropped = Rc::new(Cell::new(0));
        let place = std::boxed::Box::leak(std::boxed::Box::new(MaybeUninit::<
            PlacedRows<Counted, 3>,
        >::uninit()));
        // SAFETY: the place is a whole `PlacedRows`'s, aligned, and holds nothing; it is read as
        // rows once made and dropped once.
        unsafe {
            PlacedRows::<Counted, 3>::write_in(
                NonNull::from(&mut *place).cast(),
                usize::MAX,
                |index| Counted {
                    tag: index as u32 + 1,
                    dropped: Rc::clone(&dropped),
                },
            );
            let tags: std::vec::Vec<u32> =
                place.assume_init_ref().iter().map(|row| row.tag).collect();
            assert_eq!(tags, [1, 2, 3]);
            assert_eq!(
                dropped.get(),
                0,
                "CONTROL: nothing dropped while the rows stand"
            );
            place.assume_init_drop();
        }
        assert_eq!(dropped.get(), 3, "each row once");
        let none = made::<Counted, 0>(|_| unreachable!("rows of no storage make none"));
        assert!(none.is_empty());
    }

    /// A `make` that unwinds leaves the rows holding those made before it, each dropped once with
    /// the rows, and never the row whose `make` unwound. Turned red by a count written before its
    /// row is (`make_rows`), which would drop a row that holds no value, or by a count written only
    /// once every row is, which would leak the rows made.
    #[test]
    fn a_make_that_unwinds_leaves_the_rows_made_before_it() {
        let dropped = Rc::new(Cell::new(0));
        let place = std::boxed::Box::leak(std::boxed::Box::new(MaybeUninit::<
            PlacedRows<Counted, 3>,
        >::uninit()));
        let at = NonNull::from(&mut *place).cast::<PlacedRows<Counted, 3>>();
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: the place is a whole `PlacedRows`'s, aligned, and holds nothing.
            unsafe {
                PlacedRows::write_in(at, usize::MAX, |index| {
                    assert!(index < 2, "the third row unwinds");
                    Counted {
                        tag: index as u32,
                        dropped: Rc::clone(&dropped),
                    }
                });
            }
        }));
        assert!(unwound.is_err(), "CONTROL: the third row unwound");
        // SAFETY: the head was written before `make` ran, so the place holds whole rows.
        let rows = unsafe { place.assume_init_mut() };
        assert_eq!(
            rows.iter().map(|row| row.tag).collect::<std::vec::Vec<_>>(),
            [0, 1],
            "the two rows made before it"
        );
        assert_eq!(dropped.get(), 0, "CONTROL: nothing dropped yet");
        // SAFETY: the rows stand at the place and are dropped once.
        unsafe { place.assume_init_drop() };
        assert_eq!(dropped.get(), 2, "the two rows made, each once");
    }
}
