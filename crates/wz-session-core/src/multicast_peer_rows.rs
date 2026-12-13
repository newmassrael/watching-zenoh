// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of a multicast group's member table
//! ([`MulticastDispatcher`](crate::multicast_dispatch::MulticastDispatcher)): the fixed rows the
//! dispatcher is built with and, for a table that grows ([`TableGrowth`]), the rows it adds past
//! them.
//!
//! A row keeps its index for as long as the table is in use: the index is the member's key for its
//! reassembly chains (`multicast_chain_key`), which are aborted when the member leaves, and only
//! then is the index given to another. So a row is freed and reused, never removed; the grown rows
//! are let go together, when the whole table is reset with its link.
//!
//! What growth is, and why it is a type: `crate::table_growth`.

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use crate::table_growth::{FixedRows, GrownRows, TableGrowth};

/// The rows of a member table: up to `N` fixed ones, made as `G` makes them
/// ([`TableGrowth::Fixed`]), then those grown past them by `G`. Row `N + i` is the `i`-th
/// grown row.
pub(crate) struct PeerRows<T, const N: usize, G: TableGrowth> {
    /// Dropped before the grown rows, the order of the fields.
    fixed: G::Fixed<T, N>,
    grown: G::Rows<T>,
}

impl<T, const N: usize, G: TableGrowth> PeerRows<T, N, G> {
    /// Build the table in `slot` with no grown row, each fixed row the table is built with written
    /// in its own cell by `init`, so that no row, and no array of them, is a value in the frame of
    /// the function that builds the table. Whatever `slot` held is not dropped.
    ///
    /// # Safety
    ///
    /// `init` writes a whole `T` into the cell it is given.
    pub(crate) unsafe fn init_in(
        slot: &mut MaybeUninit<Self>,
        init: impl FnMut(&mut MaybeUninit<T>),
    ) -> &mut Self {
        let at = slot.as_mut_ptr();
        // Names every field of the table with no `..`, so one added to the struct stops this from
        // compiling until it is named here, and so written below.
        let _fields_are_written = |rows: &Self| {
            let Self { fixed: _, grown: _ } = rows;
        };
        // SAFETY: `at` is storage for one table that holds no value. The fixed rows are written by
        // their own `init_in` with `init`, which is the caller's contract, and the grown rows are
        // written empty; the list above names every field. With all written the table is whole.
        unsafe {
            let fixed = &mut *addr_of_mut!((*at).fixed).cast::<MaybeUninit<G::Fixed<T, N>>>();
            <G::Fixed<T, N> as FixedRows<T>>::init_in(fixed, init);
            addr_of_mut!((*at).grown).write(<G::Rows<T> as GrownRows<T>>::empty());
            &mut *at
        }
    }

    /// How many rows the table has: the fixed ones made and those grown past them, which a table
    /// grows only once every fixed one is made.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.grown.rows().len().saturating_add(self.fixed.made())
    }

    /// Whether a fixed row is still to be made, which is the next a table made on use adds
    /// ([`Self::grow_with`]): never in a table built with its rows.
    pub(crate) fn has_fixed_left(&self) -> bool {
        <G::Fixed<T, N> as FixedRows<T>>::ON_USE && self.fixed.made() < N
    }

    /// Row `index`, or `None` past the last, or where it is not made.
    pub(crate) fn get(&self, index: usize) -> Option<&T> {
        // A fixed row first: no index under `N` reaches a grown row, and a table that does not grow
        // has none, so its lookup is the fixed rows' alone.
        match self.fixed.get(index) {
            Some(row) => Some(row),
            None => index
                .checked_sub(N)
                .and_then(|grown| self.grown.rows().get(grown)),
        }
    }

    /// Row `index` to change, or `None` past the last, or where it is not made.
    pub(crate) fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        let Self { fixed, grown } = self;
        match fixed.get_mut(index) {
            Some(row) => Some(row),
            None => index
                .checked_sub(N)
                .and_then(|grown_at| grown.rows_mut().get_mut(grown_at)),
        }
    }

    /// Every row in index order: the fixed ones made, then the grown ones.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> + '_ {
        self.fixed.iter().chain(self.grown.rows().iter())
    }

    /// Every row in index order, to change.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> + '_ {
        let Self { fixed, grown } = self;
        fixed.iter_mut().chain(grown.rows_mut().iter_mut())
    }

    /// Add a row past the last, written in its own cell by `init`, and return its index: the next
    /// fixed row where they are made on use and not all are, else one grown past them; `None`,
    /// without calling `init`, when the table does not grow, or where the allocator refuses the
    /// row its memory. A fixed row refused is not passed over for a grown one, so the grown rows
    /// begin at `N` only once every fixed one is made.
    ///
    /// # Safety
    ///
    /// `init` writes a whole `T` into the cell it is given.
    pub(crate) unsafe fn grow_with(
        &mut self,
        init: impl FnOnce(&mut MaybeUninit<T>),
    ) -> Option<usize> {
        if self.has_fixed_left() {
            // SAFETY: `init` writes a whole row, the caller's contract.
            return unsafe { self.fixed.make_with(init) };
        }
        // SAFETY: `init` writes a whole row, the caller's contract.
        unsafe { self.grown.grow_with(init) }.map(|at| at.saturating_add(N))
    }

    /// Let the grown rows go and keep the fixed ones: what a reset of the whole table does, since
    /// no member is left to hold an index past them.
    pub(crate) fn shed_grown(&mut self) {
        self.grown.shed();
    }
}

// Indexing that panics past the last row is for the tests alone: the table answers `get`.
#[cfg(test)]
impl<T, const N: usize, G: TableGrowth> core::ops::Index<usize> for PeerRows<T, N, G> {
    type Output = T;

    fn index(&self, index: usize) -> &T {
        let rows = self.len();
        match self.get(index) {
            Some(row) => row,
            None => panic!("row {index} of a member table of {rows} rows"),
        }
    }
}

#[cfg(test)]
impl<T, const N: usize, G: TableGrowth> core::ops::IndexMut<usize> for PeerRows<T, N, G> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        let rows = self.len();
        match self.get_mut(index) {
            Some(row) => row,
            None => panic!("row {index} of a member table of {rows} rows"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table_growth::FixedTable;
    #[cfg(feature = "alloc")]
    use crate::table_growth::GrowingTable;

    /// A row that counts its drops.
    struct Counted<'a>(&'a core::cell::Cell<usize>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// Every fixed row of a table, and every row grown past them, is dropped once with the table.
    /// Turned red by a drop that leaves the fixed rows to nothing, or walks them twice.
    #[test]
    fn every_row_is_dropped_once_with_the_table() {
        let drops = core::cell::Cell::new(0usize);
        {
            let mut slot = MaybeUninit::<PeerRows<Counted<'_>, 3, FixedTable>>::uninit();
            // SAFETY: each cell is written a whole row.
            unsafe {
                PeerRows::init_in(&mut slot, |cell| {
                    cell.write(Counted(&drops));
                });
                slot.assume_init_drop();
            }
        }
        assert_eq!(drops.get(), 3);

        #[cfg(feature = "alloc")]
        {
            let drops = core::cell::Cell::new(0usize);
            let mut slot = MaybeUninit::<PeerRows<Counted<'_>, 2, GrowingTable>>::uninit();
            // SAFETY: each cell is written a whole row, the fixed ones and the grown one.
            unsafe {
                let rows = PeerRows::init_in(&mut slot, |cell| {
                    cell.write(Counted(&drops));
                });
                assert_eq!(
                    rows.grow_with(|cell| {
                        cell.write(Counted(&drops));
                    }),
                    Some(2)
                );
                slot.assume_init_drop();
            }
            assert_eq!(drops.get(), 3, "two fixed rows and one grown");
        }
    }

    /// A table of `N` rows of `u32` growing by `G`, the fixed ones numbered from 10.
    fn table<const N: usize, G: TableGrowth>(
        slot: &mut MaybeUninit<PeerRows<u32, N, G>>,
    ) -> &mut PeerRows<u32, N, G> {
        let mut next = 10;
        // SAFETY: the closure writes a whole `u32` into each cell.
        unsafe {
            PeerRows::init_in(slot, |cell| {
                cell.write(next);
                next += 1;
            })
        }
    }

    #[test]
    fn the_fixed_rows_are_written_in_index_order_and_read_back_by_index() {
        let mut slot = MaybeUninit::uninit();
        let rows = table::<3, FixedTable>(&mut slot);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().copied().eq([10, 11, 12]));
        assert_eq!(rows[1], 11);
        rows[1] = 21;
        assert_eq!(rows.get(1), Some(&21));
        assert_eq!(rows.get(3), None, "no row past the last");
        for row in rows.iter_mut() {
            *row += 1;
        }
        assert!(rows.iter().copied().eq([11, 22, 13]));
    }

    #[test]
    #[should_panic(expected = "row 2 of a member table of 2 rows")]
    fn an_index_past_the_last_row_names_the_table() {
        let mut slot = MaybeUninit::uninit();
        let rows = table::<2, FixedTable>(&mut slot);
        let _ = rows[2];
    }

    /// A table of its fixed rows only holds nothing for growth: its grown rows and its index are
    /// empty types, so the table is the size of its fixed rows and no vector or map is in it.
    #[test]
    fn a_fixed_table_holds_no_grown_row_and_no_index() {
        use core::mem::size_of as size;
        assert_eq!(size::<<FixedTable as TableGrowth>::Rows<u64>>(), 0);
        assert_eq!(size::<<FixedTable as TableGrowth>::Index<u64>>(), 0);
        assert_eq!(size::<PeerRows<u64, 3, FixedTable>>(), size::<[u64; 3]>());
    }

    /// A table that does not grow refuses a row past its fixed ones without calling the row's
    /// initialiser, and its shed keeps the fixed rows.
    #[test]
    fn a_fixed_table_adds_no_row() {
        let mut slot = MaybeUninit::uninit();
        let rows = table::<2, FixedTable>(&mut slot);
        let mut called = false;
        // SAFETY: the closure writes a whole `u32`.
        let added = unsafe {
            rows.grow_with(|cell| {
                called = true;
                cell.write(30);
            })
        };
        assert_eq!(added, None);
        assert!(!called, "no cell to initialise");
        rows.shed_grown();
        assert!(rows.iter().copied().eq([10, 11]));
    }

    /// A grown row takes the index after the last, keeps it while later ones are added, and is let
    /// go with the others when the table sheds them; the fixed rows stay.
    #[cfg(feature = "alloc")]
    #[test]
    fn grown_rows_follow_the_fixed_ones_and_are_shed_together() {
        let mut slot = MaybeUninit::uninit();
        let rows = table::<2, GrowingTable>(&mut slot);
        // SAFETY: each closure writes a whole `u32`.
        let first = unsafe {
            rows.grow_with(|cell| {
                cell.write(30);
            })
        };
        let second = unsafe {
            rows.grow_with(|cell| {
                cell.write(31);
            })
        };
        assert_eq!((first, second), (Some(2), Some(3)));
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[2], 30);
        rows[3] = 41;
        assert_eq!(rows.get_mut(3).copied(), Some(41));
        assert!(rows.iter().copied().eq([10, 11, 30, 41]));

        rows.shed_grown();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows.get(2), None);
        assert!(rows.iter().copied().eq([10, 11]));
    }
    /// Rows taken on use: none with the table, each made where the table adds a row, in index
    /// order, none past the bound where the table does not grow, and none where the allocator
    /// refuses its page. Turned red by a row made with the table, a refused row counted, or a row
    /// added past the bound.
    #[cfg(feature = "alloc")]
    #[test]
    fn rows_taken_on_use_are_made_one_by_one_up_to_the_bound() {
        use crate::table_growth::OnUseTable;
        let mut slot = MaybeUninit::uninit();
        let rows = table::<3, OnUseTable>(&mut slot);
        assert_eq!(
            (rows.len(), rows.get(0)),
            (0, None),
            "no row made with the table"
        );
        // SAFETY: each closure writes a whole `u32`.
        let refused = crate::test_heap::refused(|| unsafe {
            rows.grow_with(|cell| {
                cell.write(1);
            })
        });
        assert_eq!(refused, None);
        assert_eq!(rows.len(), 0, "the refusal made no row");
        for n in 0..3_u32 {
            // SAFETY: as above.
            let made = unsafe {
                rows.grow_with(|cell| {
                    cell.write(30 + n);
                })
            };
            assert_eq!(made, Some(n as usize));
        }
        let mut called = false;
        // SAFETY: as above.
        let past = unsafe {
            rows.grow_with(|cell| {
                called = true;
                cell.write(9);
            })
        };
        assert_eq!(
            past, None,
            "no row past the bound of a table that does not grow"
        );
        assert!(!called);
        assert!(rows.iter().copied().eq([30, 31, 32]));
        rows[1] = 41;
        for row in rows.iter_mut() {
            *row += 1;
        }
        assert!(rows.iter().copied().eq([31, 42, 33]));
        assert_eq!(rows.get(3), None);
    }

    /// A row taken on use stays where it was put while the table stands, across its pages: each
    /// page is taken once and never moved, so the place of every row made is the same after the
    /// rows after it came, and each is dropped once with the table. Rows of two kilobytes, one in
    /// the first page and two in each after, so five rows lie in three pages. Turned red by a page
    /// moved or grown as rows come, or a row of a page past the first dropped twice or not at all.
    #[cfg(feature = "alloc")]
    #[test]
    fn rows_taken_on_use_keep_their_place_across_pages() {
        use crate::table_growth::OnUseTable;
        struct Big<'a>([u64; 256], &'a core::cell::Cell<usize>);
        impl Drop for Big<'_> {
            fn drop(&mut self) {
                self.1.set(self.1.get() + 1);
            }
        }
        let drops = core::cell::Cell::new(0usize);
        {
            let mut slot = MaybeUninit::<PeerRows<Big<'_>, 5, OnUseTable>>::uninit();
            // SAFETY: the table makes no row with itself; each closure writes a whole row.
            unsafe {
                let rows = PeerRows::init_in(&mut slot, |_| unreachable!("no row with the table"));
                let mut places = std::vec::Vec::new();
                for n in 0..5_u64 {
                    let made = rows.grow_with(|cell| {
                        cell.write(Big([n; 256], &drops));
                    });
                    assert_eq!(made, Some(n as usize));
                    places.push(rows.get(n as usize).map(|row| row as *const Big<'_>));
                }
                for (n, place) in places.iter().enumerate() {
                    assert_eq!(
                        rows.get(n).map(|row| row as *const Big<'_>),
                        *place,
                        "row {n} stayed where it was put"
                    );
                    assert_eq!(rows.get(n).map(|row| row.0[255]), Some(n as u64));
                }
                slot.assume_init_drop();
            }
        }
        assert_eq!(drops.get(), 5, "each row made dropped once");
    }

    /// Where the rows up to the bound are taken on use and the table grows past it, a row is grown
    /// only once every row of the bound is made, and the shed keeps the rows made. Turned red by
    /// a grown row that takes an index under the bound.
    #[cfg(feature = "alloc")]
    #[test]
    fn rows_taken_on_use_are_grown_past_only_once_all_are_made() {
        use crate::table_growth::{GrowingTable, OnUseTable};
        let mut slot = MaybeUninit::uninit();
        let rows = table::<2, OnUseTable<GrowingTable>>(&mut slot);
        for n in 0..3_u32 {
            // SAFETY: the closure writes a whole `u32`.
            let made = unsafe {
                rows.grow_with(|cell| {
                    cell.write(30 + n);
                })
            };
            assert_eq!(made, Some(n as usize));
        }
        assert_eq!(rows.len(), 3);
        assert_eq!(rows.get(2), Some(&32), "the grown row is row `N`");
        rows.shed_grown();
        assert!(rows.iter().copied().eq([30, 31]));
    }
}
