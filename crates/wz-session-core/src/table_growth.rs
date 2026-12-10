// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether a table whose rows a remote peer adds grows past the fixed rows it is built with: a
//! group's member table (`multicast_dispatch::MulticastDispatcher`), the buffers its members'
//! fragments rejoin in (`face_rejoin::MemberRejoin`) and the rows of a face's peers
//! (`face_table::PeerRows`). A host chooses one growth for all of them, since they hold the same
//! population.
//!
//! # A type, not a value
//!
//! Growth changes the shape of the table, not a number in it: a table that grows holds a vector
//! of rows past its fixed ones and, where it looks its rows up by a key, an index of them, and one
//! that does not holds neither. So it is a strategy type the table is built with
//! ([`TableGrowth`]), chosen where the table is built, and not a flag both kinds carry (a choice
//! that changes the shape of the code is a type parameter): a flag is read at run time, so an
//! image whose table never grows would still link the vector, the hash index and its hasher's
//! seed. [`FixedTable`]'s grown rows and index are empty types whose every operation is a
//! constant, so an image that names it links none of that.

use core::hash::Hash;
use core::marker::PhantomData;
use core::mem::MaybeUninit;

/// Whether a table grows past its fixed rows, as the types of what it holds for growth.
pub trait TableGrowth {
    /// Whether the table adds rows past its fixed ones, so that a stated cap above them is held
    /// rather than refused.
    const GROWS: bool;

    /// The rows past the fixed ones.
    type Rows<T>: GrownRows<T>;

    /// The rows of the members by a key, kept so a member is found without a scan.
    type Index<K: Hash + Eq>: RowIndex<K>;
}

/// A table of its fixed rows only: no row is added and no index is kept, so a member is found by a
/// scan of the few rows. What a host without an allocator builds, and any host whose group is not
/// let grow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FixedTable;

impl TableGrowth for FixedTable {
    const GROWS: bool = false;
    type Rows<T> = [T; 0];
    type Index<K: Hash + Eq> = NoIndex<K>;
}

/// A table that adds rows past its fixed ones, up to a stated cap, and finds its members by an
/// index of their addresses: a group may be as large as its configuration says (a thousand members
/// by upstream's default), and the member a datagram came from is looked up for every datagram,
/// which a scan of that many rows cannot answer.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GrowingTable;

#[cfg(feature = "alloc")]
impl TableGrowth for GrowingTable {
    const GROWS: bool = true;
    type Rows<T> = alloc::vec::Vec<T>;
    type Index<K: Hash + Eq> = hashbrown::HashMap<K, usize>;
}

/// The rows a table holds past its fixed ones ([`TableGrowth::Rows`]).
pub trait GrownRows<T> {
    /// No grown row.
    fn empty() -> Self;

    /// The grown rows in index order.
    fn rows(&self) -> &[T];

    /// The grown rows in index order, to change.
    fn rows_mut(&mut self) -> &mut [T];

    /// Add a row past the last, written in its own cell by `init`, and return its index among
    /// the grown rows; `None`, without calling `init`, when no row can be added.
    ///
    /// # Safety
    ///
    /// `init` writes a whole `T` into the cell it is given.
    unsafe fn grow_with(&mut self, init: impl FnOnce(&mut MaybeUninit<T>)) -> Option<usize>;

    /// Let every grown row go.
    fn shed(&mut self);
}

impl<T> GrownRows<T> for [T; 0] {
    #[inline]
    fn empty() -> Self {
        []
    }

    #[inline]
    fn rows(&self) -> &[T] {
        self
    }

    #[inline]
    fn rows_mut(&mut self) -> &mut [T] {
        self
    }

    #[inline]
    unsafe fn grow_with(&mut self, _init: impl FnOnce(&mut MaybeUninit<T>)) -> Option<usize> {
        None
    }

    #[inline]
    fn shed(&mut self) {}
}

#[cfg(feature = "alloc")]
impl<T> GrownRows<T> for alloc::vec::Vec<T> {
    fn empty() -> Self {
        alloc::vec::Vec::new()
    }

    fn rows(&self) -> &[T] {
        self
    }

    fn rows_mut(&mut self) -> &mut [T] {
        self
    }

    /// The vector's storage is where the row is written, so a row is not a value in this frame.
    /// The room is asked of the heap, so a heap with none adds no row, as a full table adds none.
    unsafe fn grow_with(&mut self, init: impl FnOnce(&mut MaybeUninit<T>)) -> Option<usize> {
        self.try_reserve(1).ok()?;
        let at = self.len();
        // `try_reserve` left room for at least one row past the length: the first spare cell.
        let cell = self.spare_capacity_mut().first_mut()?;
        // SAFETY: `init` writes a whole row into the first cell past the length (the caller's
        // contract), so the length may count it. An `init` that unwinds leaves the length as it was.
        unsafe {
            init(cell);
            self.set_len(at.saturating_add(1));
        }
        Some(at)
    }

    fn shed(&mut self) {
        *self = alloc::vec::Vec::new();
    }
}

/// The rows of a table's members found by a key without walking them ([`TableGrowth::Index`]).
///
/// The index is exact, not a hint: the table enters a key when a row takes a member
/// ([`Self::admitted`]), leaves it when the member leaves ([`Self::left`]) and empties it when the
/// whole table is reset ([`Self::cleared`]), so [`Self::lookup`] answers what a scan of the rows
/// would. A table that keeps none ([`NoIndex`]) answers that it must be scanned.
pub trait RowIndex<K> {
    /// An index that holds no member.
    fn empty() -> Self;

    /// Row `row` took the member keyed `key`.
    fn admitted(&mut self, key: K, row: usize);

    /// The member keyed `key` left its row.
    fn left(&mut self, key: &K);

    /// Every member left with the table's reset, and the storage goes with them.
    fn cleared(&mut self);

    /// `None` when the table keeps no index and must be scanned; otherwise the row of the member
    /// keyed `key`, or `Some(None)` when no member is.
    fn lookup(&self, key: &K) -> Option<Option<usize>>;

    /// How many members the index holds, `None` when it keeps none.
    fn members(&self) -> Option<usize>;
}

/// The index of a table that keeps none: an empty type, so a table of its fixed rows holds no
/// map and allocates nothing for one.
pub struct NoIndex<K>(PhantomData<K>);

impl<K> RowIndex<K> for NoIndex<K> {
    #[inline]
    fn empty() -> Self {
        Self(PhantomData)
    }

    #[inline]
    fn admitted(&mut self, _key: K, _row: usize) {}

    #[inline]
    fn left(&mut self, _key: &K) {}

    #[inline]
    fn cleared(&mut self) {}

    #[inline]
    fn lookup(&self, _key: &K) -> Option<Option<usize>> {
        None
    }

    #[inline]
    fn members(&self) -> Option<usize> {
        None
    }
}

#[cfg(feature = "alloc")]
impl<K: Hash + Eq> RowIndex<K> for hashbrown::HashMap<K, usize> {
    fn empty() -> Self {
        hashbrown::HashMap::new()
    }

    fn admitted(&mut self, key: K, row: usize) {
        self.insert(key, row);
    }

    fn left(&mut self, key: &K) {
        self.remove(key);
    }

    fn cleared(&mut self) {
        *self = hashbrown::HashMap::new();
    }

    fn lookup(&self, key: &K) -> Option<Option<usize>> {
        Some(self.get(key).copied())
    }

    fn members(&self) -> Option<usize> {
        Some(self.len())
    }
}

// Its one case reads the growing table's index, which only an allocator holds.
#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;

    /// A table that does not grow keeps no index and is told to scan; one that grows answers by
    /// key, through admission, departure and reset.
    #[test]
    fn an_index_answers_only_for_a_table_that_grows() {
        let mut none: <FixedTable as TableGrowth>::Index<u16> = RowIndex::empty();
        none.admitted(7, 0);
        assert_eq!(none.lookup(&7), None, "no index: the caller scans");
        assert_eq!(none.members(), None);

        let mut index: <GrowingTable as TableGrowth>::Index<u16> = RowIndex::empty();
        index.admitted(7, 2);
        index.admitted(9, 3);
        assert_eq!(index.lookup(&7), Some(Some(2)));
        assert_eq!(index.lookup(&8), Some(None));
        index.left(&7);
        assert_eq!(index.lookup(&7), Some(None));
        assert_eq!(index.members(), Some(1));
        index.cleared();
        assert_eq!(index.lookup(&9), Some(None));
        assert_eq!(index.members(), Some(0));
    }
}
