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
use core::mem::{ManuallyDrop, MaybeUninit};

use crate::bounded::{room, rows_of, rows_of_mut};
use crate::entropy::{EntropySource, EntropyUnavailable};

/// Whether a table grows past its fixed rows, as the types of what it holds for growth.
pub trait TableGrowth {
    /// Whether the table adds rows past its fixed ones, so that a stated cap above them is held
    /// rather than refused.
    const GROWS: bool;

    /// The rows past the fixed ones.
    type Rows<T>: GrownRows<T>;

    /// What the index of the members hashes their keys under: nothing for a table that keeps no
    /// index, the session's seeds for one that hashes ([`Self::draw_index_keys`]).
    type IndexKeys: Clone;

    /// The rows of the members by a key, kept so a member is found without a scan.
    type Index<K: Hash + Eq>: RowIndex<K, Keys = Self::IndexKeys>;

    /// The rows up to the table's bound `N`: laid out with the table ([`InlineRows`]), or taken
    /// as a member first reaches them ([`OnUseTable`]).
    type Fixed<T, const N: usize>: FixedRows<T>;

    /// The keys of the members' index, drawn from `entropy`, the session's one source, once for
    /// the table: nothing is drawn for a table that keeps no index, so a session whose tables do
    /// not grow draws what it drew before.
    fn draw_index_keys<E: EntropySource + ?Sized>(
        entropy: &mut E,
    ) -> Result<Self::IndexKeys, EntropyUnavailable>;
}

/// A table of its fixed rows only: no row is added and no index is kept, so a member is found by a
/// scan of the few rows. What a host without an allocator builds, and any host whose group is not
/// let grow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FixedTable;

impl TableGrowth for FixedTable {
    const GROWS: bool = false;
    type Rows<T> = [T; 0];
    type IndexKeys = NoKeys;
    type Index<K: Hash + Eq> = NoIndex<K>;
    type Fixed<T, const N: usize> = InlineRows<T, N>;

    #[inline]
    fn draw_index_keys<E: EntropySource + ?Sized>(
        _entropy: &mut E,
    ) -> Result<NoKeys, EntropyUnavailable> {
        Ok(NoKeys)
    }
}

/// A table that adds rows past its fixed ones, up to a stated cap, and finds its members by an
/// index of their addresses: a group may be as large as its configuration says (a thousand members
/// by upstream's default), and the member a datagram came from is looked up for every datagram,
/// which a scan of that many rows cannot answer. The addresses are a remote's to choose, so the
/// index hashes them under the session's seeds ([`TableHasher`](crate::table_hasher::TableHasher)).
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GrowingTable;

#[cfg(feature = "alloc")]
impl TableGrowth for GrowingTable {
    const GROWS: bool = true;
    type Rows<T> = alloc::vec::Vec<T>;
    type IndexKeys = crate::table_hasher::TableHasher;
    type Index<K: Hash + Eq> = crate::table_hasher::TableMap<K, usize>;
    type Fixed<T, const N: usize> = InlineRows<T, N>;

    fn draw_index_keys<E: EntropySource + ?Sized>(
        entropy: &mut E,
    ) -> Result<Self::IndexKeys, EntropyUnavailable> {
        crate::table_hasher::TableHasher::draw(entropy)
    }
}

/// A table whose rows up to its bound are taken from the allocator as a member first reaches
/// them, in the pages a slot map of the on-use policy keeps its rows in
/// ([`PagedRows`](crate::on_use::PagedRows)), and past the bound grown as `G` grows: a group
/// holds the rows of the members it has, not of the most it admits. A page is never moved, so a
/// row keeps its place, and its index, while the table stands, as the rows laid out with the
/// table do.
#[cfg(feature = "alloc")]
pub struct OnUseTable<G = FixedTable>(PhantomData<G>);

#[cfg(feature = "alloc")]
impl<G: TableGrowth> TableGrowth for OnUseTable<G> {
    const GROWS: bool = G::GROWS;
    type Rows<T> = G::Rows<T>;
    type IndexKeys = G::IndexKeys;
    type Index<K: Hash + Eq> = G::Index<K>;
    type Fixed<T, const N: usize> = crate::on_use::PagedRows<T, N>;

    #[inline]
    fn draw_index_keys<E: EntropySource + ?Sized>(
        entropy: &mut E,
    ) -> Result<Self::IndexKeys, EntropyUnavailable> {
        G::draw_index_keys(entropy)
    }
}

/// The rows a table holds up to its bound ([`TableGrowth::Fixed`]), row `i` at index `i`, made
/// in index order and never removed: a row keeps its index while the table stands.
pub trait FixedRows<T>: Sized {
    /// Whether the rows are made one by one as they are first reached ([`Self::make_with`]),
    /// rather than all with the table: a constant, so a table whose rows are laid out with it
    /// compiles no walk that makes them.
    const ON_USE: bool;

    /// Write the rows in `place`: every row of the bound, each written in its own cell by
    /// `init`, where they are laid out with the table; none, `init` not called, where they are
    /// made on use.
    ///
    /// # Safety
    ///
    /// `init` writes a whole `T` into the cell it is given.
    unsafe fn init_in(place: &mut MaybeUninit<Self>, init: impl FnMut(&mut MaybeUninit<T>));

    /// How many rows are made: rows `0` to it, less one.
    fn made(&self) -> usize;

    /// Row `at`, or `None` where it is not made.
    fn get(&self, at: usize) -> Option<&T>;

    /// Row `at` to change, or `None` where it is not made.
    fn get_mut(&mut self, at: usize) -> Option<&mut T>;

    /// The rows made, in index order.
    fn iter<'r>(&'r self) -> impl Iterator<Item = &'r T>
    where
        T: 'r;

    /// The rows made, in index order, to change.
    fn iter_mut<'r>(&'r mut self) -> impl Iterator<Item = &'r mut T>
    where
        T: 'r;

    /// Make the row after the last one made, written in its place by `init`, and return its
    /// index; `None`, without calling `init`, past the bound or where the allocator refuses
    /// the memory of its page.
    ///
    /// # Safety
    ///
    /// `init` writes a whole `T` into the cell it is given.
    unsafe fn make_with(&mut self, init: impl FnOnce(&mut MaybeUninit<T>)) -> Option<usize>;
}

/// Every row of a table's bound `N`, laid out inline with the table and made with it.
// Dropped by its own walk, which every row type shares: the array's own drop would be its loop
// written out row by row for the table's `N` (a kilobyte for a group's members); the walk over
// the rows is one body, called with the count and the stride as values.
pub struct InlineRows<T, const N: usize>(ManuallyDrop<[T; N]>);

impl<T, const N: usize> Drop for InlineRows<T, N> {
    fn drop(&mut self) {
        if core::mem::needs_drop::<T>() {
            // SAFETY: each of the `N` rows holds a `T` (`init_in`'s contract), dropped once
            // here, as the array is never dropped otherwise and nothing reads it after.
            unsafe {
                crate::bounded::drop_rows(
                    self.0.as_mut_ptr().cast::<u8>(),
                    room::<N>(),
                    core::mem::size_of::<T>(),
                    crate::bounded::drop_row::<T>,
                );
            }
        }
    }
}

// Every walk reads the rows with their count read as data (`rows_of`), so it is one body whatever
// the table's `N`, where the array's own is compiled to it.
impl<T, const N: usize> FixedRows<T> for InlineRows<T, N> {
    const ON_USE: bool = false;

    unsafe fn init_in(place: &mut MaybeUninit<Self>, mut init: impl FnMut(&mut MaybeUninit<T>)) {
        let rows = place.as_mut_ptr().cast::<MaybeUninit<T>>();
        // SAFETY: `place` is storage for `N` rows side by side, the array's, each written by
        // `init`, the caller's contract; with all written the rows are whole.
        unsafe {
            for index in 0..room::<N>() {
                init(&mut *rows.add(index));
            }
        }
    }

    #[inline]
    fn made(&self) -> usize {
        room::<N>()
    }

    // A row by its index is read off the array, its bound a constant: one compare, where the walks
    // read the bound as data.
    #[inline]
    fn get(&self, at: usize) -> Option<&T> {
        self.0.get(at)
    }

    #[inline]
    fn get_mut(&mut self, at: usize) -> Option<&mut T> {
        self.0.get_mut(at)
    }

    #[inline]
    fn iter<'r>(&'r self) -> impl Iterator<Item = &'r T>
    where
        T: 'r,
    {
        rows_of(&self.0).iter()
    }

    #[inline]
    fn iter_mut<'r>(&'r mut self) -> impl Iterator<Item = &'r mut T>
    where
        T: 'r,
    {
        rows_of_mut(&mut self.0).iter_mut()
    }

    #[inline]
    unsafe fn make_with(&mut self, _init: impl FnOnce(&mut MaybeUninit<T>)) -> Option<usize> {
        None
    }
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
    /// What the index hashes its keys under ([`TableGrowth::IndexKeys`]).
    type Keys;

    /// An index that holds no member, hashing under `keys`.
    fn empty(keys: Self::Keys) -> Self;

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

/// The keys of an index that is not kept ([`NoIndex`]): an empty type, drawn of nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoKeys;

/// The index of a table that keeps none: an empty type, so a table of its fixed rows holds no
/// map and allocates nothing for one.
pub struct NoIndex<K>(PhantomData<K>);

impl<K> RowIndex<K> for NoIndex<K> {
    type Keys = NoKeys;

    #[inline]
    fn empty(_keys: NoKeys) -> Self {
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
impl<K: Hash + Eq> RowIndex<K> for crate::table_hasher::TableMap<K, usize> {
    type Keys = crate::table_hasher::TableHasher;

    fn empty(keys: Self::Keys) -> Self {
        hashbrown::HashMap::with_hasher(keys)
    }

    fn admitted(&mut self, key: K, row: usize) {
        self.insert(key, row);
    }

    fn left(&mut self, key: &K) {
        self.remove(key);
    }

    fn cleared(&mut self) {
        *self = hashbrown::HashMap::with_hasher(self.hasher().clone());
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
        let mut none: <FixedTable as TableGrowth>::Index<u16> = RowIndex::empty(NoKeys);
        none.admitted(7, 0);
        assert_eq!(none.lookup(&7), None, "no index: the caller scans");
        assert_eq!(none.members(), None);

        let keys = crate::table_hasher::TableHasher::from_seeds(1, 2);
        let mut index: <GrowingTable as TableGrowth>::Index<u16> = RowIndex::empty(keys);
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

    /// A source that counts the bytes asked of it and gives a word of its count.
    #[derive(Default)]
    struct Counting {
        asked: usize,
    }

    impl EntropySource for Counting {
        fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            self.asked += buf.len();
            buf.fill(self.asked as u8);
            Ok(())
        }
    }

    /// A source that gives nothing.
    struct Dry;

    impl EntropySource for Dry {
        fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    /// A table that keeps no index draws nothing for it, laid out with the table or on use, even
    /// of a source that gives nothing, so a session whose tables do not grow draws its zid, its
    /// keys and its nonces in the order it drew them before; a table that grows draws its two
    /// words once, and a source that gives nothing makes it none. Turned red by a fixed table's
    /// draw that asks the source anything (the session's later draws then move).
    #[test]
    fn only_a_table_that_grows_draws_the_keys_of_its_index() {
        let mut source = Counting::default();
        FixedTable::draw_index_keys(&mut source).expect("nothing to draw");
        OnUseTable::<FixedTable>::draw_index_keys(&mut source).expect("nothing to draw");
        assert_eq!(source.asked, 0, "a table that keeps no index asks nothing");
        assert!(FixedTable::draw_index_keys(&mut Dry).is_ok());

        GrowingTable::draw_index_keys(&mut source).expect("the source gives");
        assert_eq!(source.asked, 16, "two words for the index");
        OnUseTable::<GrowingTable>::draw_index_keys(&mut source).expect("the source gives");
        assert_eq!(source.asked, 32);
        assert!(GrowingTable::draw_index_keys(&mut Dry).is_err());
    }

    /// An index cleared with its table hashes under the keys it was made with: a reset does not
    /// reseed it from anywhere else. Turned red by a reset that makes the map anew with a hasher
    /// of its own.
    #[test]
    fn a_cleared_index_keeps_the_keys_it_was_made_with() {
        use core::hash::BuildHasher;
        let keys = crate::table_hasher::TableHasher::from_seeds(3, 4);
        let mut index: <GrowingTable as TableGrowth>::Index<u16> = RowIndex::empty(keys.clone());
        index.admitted(7, 1);
        index.cleared();
        assert_eq!(index.hasher().hash_one(7u16), keys.hash_one(7u16));
    }
}
