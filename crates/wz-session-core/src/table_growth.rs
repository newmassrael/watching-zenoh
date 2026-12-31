// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether a table whose rows a remote peer adds grows past the fixed rows it is built with: a
//! group's member table (`multicast_dispatch::MulticastDispatcher`), the one record of the group's
//! members for every reader of them.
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

    /// The rows laid out with the table past its fixed ones, each made only as a member takes it: a
    /// table that does not grow holds as many members as its fixed rows and these.
    const SPARE: usize = 0;

    /// The rows past the fixed ones.
    type Rows<T>: GrownRows<T>;

    /// What the index of the members hashes their keys under: nothing for a table that keeps no
    /// index, the session's seeds for one that hashes ([`Self::draw_index_keys`]).
    type IndexKeys: Clone;

    /// The rows of the members by a key, kept so a member is found without a scan.
    type Index<K: Hash + Eq>: RowIndex<K, Keys = Self::IndexKeys>;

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

    fn draw_index_keys<E: EntropySource + ?Sized>(
        entropy: &mut E,
    ) -> Result<Self::IndexKeys, EntropyUnavailable> {
        crate::table_hasher::TableHasher::draw(entropy)
    }
}

/// A table that lays `SPARE` rows out past its fixed ones and makes each only as a member takes it: a
/// host whose table lies in pages the system gives as they are first written holds as many members as
/// a group has, and a row no member took is an address alone. Its members are found by the hash of
/// their addresses in links kept beside the rows ([`SpareRows`]), so a member's datagram costs no walk
/// of a thousand rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpareTable<const SPARE: usize>;

impl<const SPARE: usize> TableGrowth for SpareTable<SPARE> {
    const GROWS: bool = false;
    const SPARE: usize = SPARE;
    type Rows<T> = SpareRows<T, SPARE>;
    type IndexKeys = NoKeys;
    type Index<K: Hash + Eq> = NoIndex<K>;

    #[inline]
    fn draw_index_keys<E: EntropySource + ?Sized>(
        _entropy: &mut E,
    ) -> Result<NoKeys, EntropyUnavailable> {
        Ok(NoKeys)
    }
}

/// Every row of a table's bound `N`, laid out inline with the table and made with it.
// Dropped by its own walk, which every row type shares: the array's own drop would be its loop
// written out row by row for the table's `N` (a kilobyte for a group's members); the walk over
// the rows is one body, called with the count and the stride as values.
pub struct InlineRows<T, const N: usize>(ManuallyDrop<[T; N]>);

impl<T, const N: usize> Drop for InlineRows<T, N> {
    fn drop(&mut self) {
        if N != 0 && core::mem::needs_drop::<T>() {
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
// the table's `N`, where the array's own is compiled to it. A table of no fixed row lays its rows out
// elsewhere: that is its kind and no capacity of it, so nothing here loops over the rows it has not.
impl<T, const N: usize> InlineRows<T, N> {
    /// Write the rows in `place`, each in its own cell by `init`, in index order.
    ///
    /// # Safety
    ///
    /// `init` writes a whole `T` into the cell it is given.
    pub unsafe fn init_in(
        place: &mut MaybeUninit<Self>,
        mut init: impl FnMut(&mut MaybeUninit<T>),
    ) {
        if N == 0 {
            return;
        }
        let rows = place.as_mut_ptr().cast::<MaybeUninit<T>>();
        // SAFETY: `place` is storage for `N` rows side by side, the array's, each written by
        // `init`, the caller's contract; with all written the rows are whole.
        unsafe {
            for index in 0..room::<N>() {
                init(&mut *rows.add(index));
            }
        }
    }

    // A row by its index is read off the array, its bound a constant: one compare, where the walks
    // read the bound as data.
    /// Row `at`, or `None` past the last.
    #[inline]
    pub fn get(&self, at: usize) -> Option<&T> {
        self.0.get(at)
    }

    /// Row `at` to change, or `None` past the last.
    #[inline]
    pub fn get_mut(&mut self, at: usize) -> Option<&mut T> {
        self.0.get_mut(at)
    }

    /// The rows, in index order.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        let rows = if N == 0 { &[] } else { rows_of(&self.0) };
        rows.iter()
    }

    /// The rows, in index order, to change.
    #[inline]
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let rows = if N == 0 {
            &mut []
        } else {
            rows_of_mut(&mut self.0)
        };
        rows.iter_mut()
    }
}

/// The rows a table holds past its fixed ones ([`TableGrowth::Rows`]).
pub trait GrownRows<T> {
    /// Write a table of no grown row in `place`, no place of a row it may hold written with it.
    fn empty_in(place: &mut MaybeUninit<Self>)
    where
        Self: Sized;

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

    /// The first grown row `is` answers, among those last linked under `hash` ([`Self::relink`])
    /// where the rows keep links, and among all of them where they keep none.
    #[inline]
    fn find(&self, hash: impl FnOnce() -> u32, is: impl Fn(&T) -> bool) -> Option<usize> {
        let _ = hash;
        self.rows().iter().position(is)
    }

    /// A row took a member: link every grown row anew under what `hash` answers of it, `None` for a
    /// row that holds none. Nothing where the rows keep no links.
    #[inline]
    fn relink(&mut self, hash: impl Fn(&T) -> Option<u32>) {
        let _ = hash;
    }
}

impl<T> GrownRows<T> for [T; 0] {
    #[inline]
    fn empty_in(place: &mut MaybeUninit<Self>) {
        place.write([]);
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
    fn empty_in(place: &mut MaybeUninit<Self>) {
        place.write(alloc::vec::Vec::new());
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

/// The links of one row of a [`SpareRows`], each a row's number counted from one, 0 for none.
#[derive(Clone, Copy)]
struct RowLinks {
    /// The first row linked under the hashes that fall to this row's number.
    first: u32,
    /// The row linked after this one.
    next: u32,
}

/// `SPARE` rows laid out with their table, each made as it is first taken ([`SpareTable`]), and the
/// links they are found by. A row is linked under its hash's remainder by the rows made, so the links
/// grow with the rows and none is written before a row is. A remote that chooses addresses of one
/// remainder has its rows walked, as a list of them is.
// In this order, so the count lies in the first row's page and the links in pages of their own.
#[repr(C)]
pub struct SpareRows<T, const SPARE: usize> {
    /// The rows made, the first ones: each of them and of their links holds a value.
    made: u32,
    rows: [MaybeUninit<T>; SPARE],
    links: [MaybeUninit<RowLinks>; SPARE],
}

impl<T, const SPARE: usize> SpareRows<T, SPARE> {
    /// The links of the rows made.
    fn links(&self) -> &[RowLinks] {
        // SAFETY: the first `made` links were written as their rows were made, and `made` is at
        // most `SPARE`.
        unsafe {
            core::slice::from_raw_parts(self.links.as_ptr().cast::<RowLinks>(), self.made as usize)
        }
    }
}

impl<T, const SPARE: usize> Drop for SpareRows<T, SPARE> {
    fn drop(&mut self) {
        self.shed();
    }
}

impl<T, const SPARE: usize> GrownRows<T> for SpareRows<T, SPARE> {
    fn empty_in(place: &mut MaybeUninit<Self>) {
        // SAFETY: the count is a field of `place`. The rows and the links are storage, which hold no
        // value while the count is 0, so nothing else is written.
        unsafe { core::ptr::addr_of_mut!((*place.as_mut_ptr()).made).write(0) }
    }

    fn rows(&self) -> &[T] {
        // SAFETY: the first `made` rows hold a value, and `made` is at most `SPARE`.
        unsafe { core::slice::from_raw_parts(self.rows.as_ptr().cast::<T>(), self.made as usize) }
    }

    fn rows_mut(&mut self) -> &mut [T] {
        // SAFETY: as in `rows`, borrowed as the table is.
        unsafe {
            core::slice::from_raw_parts_mut(self.rows.as_mut_ptr().cast::<T>(), self.made as usize)
        }
    }

    unsafe fn grow_with(&mut self, init: impl FnOnce(&mut MaybeUninit<T>)) -> Option<usize> {
        let at = self.made as usize;
        let (row, links) = (self.rows.get_mut(at)?, self.links.get_mut(at)?);
        init(row);
        links.write(RowLinks { first: 0, next: 0 });
        // At most `SPARE`, as the row is one of them. An `init` that unwinds leaves the count.
        self.made = self.made.saturating_add(1);
        Some(at)
    }

    fn shed(&mut self) {
        let made = core::mem::take(&mut self.made) as usize;
        if core::mem::needs_drop::<T>() {
            // SAFETY: the first `made` rows held a value, which the count no longer covers, so each
            // is dropped once, here.
            unsafe {
                crate::bounded::drop_rows(
                    self.rows.as_mut_ptr().cast::<u8>(),
                    made,
                    core::mem::size_of::<T>(),
                    crate::bounded::drop_row::<T>,
                );
            }
        }
    }

    fn find(&self, hash: impl FnOnce() -> u32, is: impl Fn(&T) -> bool) -> Option<usize> {
        let (rows, links) = (self.rows(), self.links());
        let mut linked = links
            .get(hash().checked_rem(self.made)? as usize)
            .map(|links| links.first);
        // Each row is linked once, after those before it, so the walk ends within the rows made.
        while let Some(at) = linked.and_then(|number| number.checked_sub(1)) {
            let at = at as usize;
            if rows.get(at).is_some_and(&is) {
                return Some(at);
            }
            linked = links.get(at).map(|links| links.next);
        }
        None
    }

    fn relink(&mut self, hash: impl Fn(&T) -> Option<u32>) {
        let made = self.made as usize;
        // SAFETY: as in `rows` and `links`: the first `made` of each hold a value, the two arrays
        // are two fields, and both are borrowed as the table is.
        let (rows, links) = unsafe {
            (
                core::slice::from_raw_parts(self.rows.as_ptr().cast::<T>(), made),
                core::slice::from_raw_parts_mut(self.links.as_mut_ptr().cast::<RowLinks>(), made),
            )
        };
        for links in links.iter_mut() {
            links.first = 0;
        }
        for (number, row) in (1u32..).zip(rows) {
            let Some(under) = hash(row).and_then(|hash| hash.checked_rem(self.made)) else {
                continue;
            };
            let Some(head) = links.get_mut(under as usize) else {
                continue;
            };
            let next = core::mem::replace(&mut head.first, number);
            // The row's own number, counted from one.
            if let Some(own) = links.get_mut(number.wrapping_sub(1) as usize) {
                own.next = next;
            }
        }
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

#[cfg(test)]
mod spare_tests {
    use super::*;

    /// A row that counts its drops and is found by its number.
    struct Counted<'a>(u32, &'a core::cell::Cell<usize>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.1.set(self.1.get() + 1);
        }
    }

    /// Three spare rows are made one by one, a fourth is refused with nothing written, and each that
    /// was made is dropped once, by the shed or with the table; a shed table makes its rows anew.
    /// Turned red by a row past the last written, or a drop of a row no member took.
    #[test]
    fn spare_rows_are_made_as_they_are_taken_and_dropped_once() {
        let drops = core::cell::Cell::new(0);
        let mut place = MaybeUninit::<SpareRows<Counted<'_>, 3>>::uninit();
        SpareRows::empty_in(&mut place);
        // SAFETY: `empty_in` made the table.
        let rows = unsafe { place.assume_init_mut() };
        // SAFETY: a whole row is written.
        let add = |rows: &mut SpareRows<_, 3>, number| unsafe {
            rows.grow_with(|cell| {
                cell.write(Counted(number, &drops));
            })
        };
        assert!(rows.rows().is_empty(), "no row before a member");
        assert_eq!(add(rows, 1), Some(0));
        rows.shed();
        assert_eq!((drops.get(), rows.rows().len()), (1, 0));
        assert_eq!([add(rows, 2), add(rows, 3)], [Some(0), Some(1)]);
        assert_eq!(add(rows, 4), Some(2), "the last spare row");
        assert_eq!(add(rows, 5), None, "one past the last");
        let numbers = rows.rows_mut().iter().map(|row| row.0);
        assert!(numbers.eq([2, 3, 4]), "each row is the one written");
        // SAFETY: the table is whole and read no more.
        unsafe { place.assume_init_drop() };
        assert_eq!(drops.get(), 4);
    }

    /// Each row linked is found under its hash and no other, whichever rows share its remainder, and
    /// a row that holds none, or a hash no row has, finds nothing. Turned red by a link that loses the
    /// rows linked before it, or by one left from the last time the rows were linked.
    #[test]
    fn a_spare_row_is_found_by_the_hash_it_was_last_linked_under() {
        let mut place = MaybeUninit::<SpareRows<u32, 8>>::uninit();
        SpareRows::empty_in(&mut place);
        // SAFETY: `empty_in` made the table.
        let rows = unsafe { place.assume_init_mut() };
        assert_eq!(rows.find(|| 7, |_| true), None, "no row is made");
        // Rows of one remainder beside others, 0 for a row that holds none.
        for row in [8, 16, 3, 0, 24, 11, 5, 40] {
            // SAFETY: a whole row is written.
            unsafe {
                rows.grow_with(|cell| {
                    cell.write(row);
                });
            }
            rows.relink(|row| (*row != 0).then_some(*row));
        }
        let at = |rows: &SpareRows<u32, 8>, key: u32| rows.find(|| key, |row| *row == key);
        let keys = [8, 16, 3, 24, 11, 5, 40];
        assert_eq!(
            keys.map(|key| at(rows, key)),
            [0, 1, 2, 4, 5, 6, 7].map(Some)
        );
        assert_eq!([at(rows, 0), at(rows, 32), at(rows, 4)], [None; 3]);
        rows.rows_mut()[0] = 9;
        rows.relink(|row| (*row != 0).then_some(*row));
        assert_eq!([at(rows, 8), at(rows, 9)], [None, Some(0)]);
        assert_eq!(at(rows, 40), Some(7));
    }

    /// A table of spare rows is asked in its links alone: a row not linked under the hash is not
    /// compared. Turned red by a find that walks the rows.
    #[test]
    fn a_find_compares_the_rows_of_its_remainder_alone() {
        let mut place = MaybeUninit::<SpareRows<u32, 64>>::uninit();
        SpareRows::empty_in(&mut place);
        // SAFETY: `empty_in` made the table.
        let rows = unsafe { place.assume_init_mut() };
        for row in 0..64 {
            // SAFETY: a whole row is written.
            unsafe {
                rows.grow_with(|cell| {
                    cell.write(row);
                });
            }
        }
        rows.relink(|row| Some(*row));
        let compared = core::cell::Cell::new(0);
        let found = rows.find(
            || 63,
            |row| {
                compared.set(compared.get() + 1);
                *row == 63
            },
        );
        assert_eq!((found, compared.get()), (Some(63), 1));
    }
}

// Its one case reads the growing table's index, which only an allocator holds.
#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;

    /// A walk of a table's inline rows reads every one of them, to read and to change, and of a table
    /// that lays none out inline none. Turned red by a walk that reads no row of a table that has some.
    #[test]
    fn a_walk_of_the_inline_rows_reads_each_of_them() {
        fn walked<const N: usize>() -> (usize, u32) {
            let mut place = MaybeUninit::<InlineRows<u32, N>>::uninit();
            let mut next = 0;
            // SAFETY: every row is written by the closure, so the table is whole behind it.
            let mut rows = unsafe {
                InlineRows::init_in(&mut place, |row| {
                    next += 1;
                    row.write(next);
                });
                place.assume_init()
            };
            for row in rows.iter_mut() {
                *row *= 10;
            }
            (rows.iter().count(), rows.iter().sum())
        }
        assert_eq!(walked::<3>(), (3, 60));
        assert_eq!(walked::<1>(), (1, 10));
        assert_eq!(walked::<0>(), (0, 0));
    }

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

    /// A table that keeps no index draws nothing for it, even of a source that gives nothing, so a session whose tables do not grow draws its zid, its
    /// keys and its nonces in the order it drew them before; a table that grows draws its two
    /// words once, and a source that gives nothing makes it none. Turned red by a fixed table's
    /// draw that asks the source anything (the session's later draws then move).
    #[test]
    fn only_a_table_that_grows_draws_the_keys_of_its_index() {
        let mut source = Counting::default();
        FixedTable::draw_index_keys(&mut source).expect("nothing to draw");
        assert_eq!(source.asked, 0, "a table that keeps no index asks nothing");
        assert!(FixedTable::draw_index_keys(&mut Dry).is_ok());

        GrowingTable::draw_index_keys(&mut source).expect("the source gives");
        assert_eq!(source.asked, 16, "two words for the index");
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
