// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use crate::bounded::{Lent, Region, SeqPlace, SetHandle, Static, TestRows, ZeroEmpty};
use core::cell::Cell;
use core::ptr::NonNull;

/// The marker of the tables these tests make.
enum Test {}

type Map<const N: usize> = SlotMap<Test, u32, N, Static>;

/// A table of the region policy and the handle its set lends it its rows by, as a region of the
/// build's shape lays them out; the rows lie apart.
#[repr(C)]
struct Placed<T, const N: usize> {
    rows: SetHandle,
    table: SlotMap<Test, T, N, Region>,
}

// SAFETY: both fields are `ZeroEmpty`.
unsafe impl<T, const N: usize> ZeroEmpty for Placed<T, N> {}

/// A table of the region policy of `N` rows in a block of zero bytes the fixture holds, lent its
/// rows for each call through the handle of its set, as a session's set lends them: no reference
/// to the table reaches a row. The rows it made are dropped where they lie, and the block and the
/// rows go back, when the fixture goes.
struct RegionMap<T, const N: usize> {
    block: NonNull<Placed<T, N>>,
    rows: Option<TestRows>,
}

/// A table of the region policy of `N` rows of zero bytes, its set lent no rows.
fn unlent<T, const N: usize>() -> RegionMap<T, N> {
    let layout = std::alloc::Layout::new::<Placed<T, N>>();
    // SAFETY: the layout is of a type of some bytes.
    let block = unsafe { std::alloc::alloc_zeroed(layout) };
    RegionMap {
        block: NonNull::new(block)
            .expect("the test allocator answers")
            .cast(),
        rows: None,
    }
}

/// A table of the region policy of `N` rows, empty, lent its rows by one walk of its description.
fn placed<T, const N: usize>() -> RegionMap<T, N> {
    let mut map = unlent();
    map.lend_rows();
    map
}

impl<T, const N: usize> RegionMap<T, N> {
    /// The table alone, apart from its rows.
    fn table(&self) -> &SlotMap<Test, T, N, Region> {
        // SAFETY: the block is a `Placed` of zero bytes or of what the table wrote, every field of
        // which is empty at zero bytes, and the fixture alone reaches it.
        unsafe { &*core::ptr::addr_of!((*self.block.as_ptr()).table) }
    }

    /// The table alone, apart from its rows, to change.
    fn table_mut(&mut self) -> &mut SlotMap<Test, T, N, Region> {
        // SAFETY: as `table`'s, the fixture borrowed exclusively.
        unsafe { &mut *core::ptr::addr_of_mut!((*self.block.as_ptr()).table) }
    }

    /// The lines of the block's description: its set's handle and the table's slots.
    fn lines() -> [SeqPlace; 2] {
        [
            SeqPlace::handle(core::mem::offset_of!(Placed<T, N>, rows)),
            SlotMap::<Test, T, N, Region>::place(core::mem::offset_of!(Placed<T, N>, table)),
        ]
    }

    /// Lend the table of the block its rows, at the description's bound, by one walk of it.
    fn lend_rows(&mut self) {
        assert!(self.rows.is_none(), "lent once");
        // SAFETY: the block is this fixture's alone, its table holds nothing yet, and the rows go
        // back after the table's are dropped.
        self.rows = Some(unsafe { TestRows::lend(self.block.cast::<u8>(), &Self::lines()) });
    }

    /// The handle the set lends the table its rows by, read through the block's pointer.
    fn lend(&self) -> SetHandle {
        // SAFETY: a field of the block, which only the walk writes.
        unsafe { *core::ptr::addr_of!((*self.block.as_ptr()).rows) }
    }

    fn read(&self) -> SlotsRef<'_, Test, T, InSlot> {
        self.table().lend_ref(self.lend())
    }

    fn write(&mut self) -> SlotsMut<'_, Test, T, InSlot> {
        let lend = self.lend();
        self.table_mut().lend(lend)
    }

    /// How many slots the table made, each a row's place among its rows.
    fn slots(&self) -> usize {
        self.table().cols.slots()
    }

    fn capacity(&self) -> usize {
        self.table().capacity()
    }

    fn len(&self) -> usize {
        self.table().len()
    }

    fn is_empty(&self) -> bool {
        self.table().is_empty()
    }

    fn is_full(&self) -> bool {
        self.table().is_full()
    }

    fn limit_to(&mut self, rows: usize) {
        self.table_mut().limit_to(rows);
    }

    fn insert(&mut self, value: T) -> Result<Handle<Test>, CapacityFull<T>> {
        match self.vacant() {
            Some(vacant) => Ok(vacant.insert(value).0),
            None => Err(CapacityFull(value)),
        }
    }

    fn vacant(&mut self) -> Option<Vacant<'_, Test, T>> {
        let lend = self.lend();
        self.table_mut().vacant_in(lend)
    }

    fn get(&self, handle: Handle<Test>) -> Option<&T> {
        self.read().get(handle)
    }

    fn get_in(&self, handle: Handle<Test>) -> Option<&T> {
        self.table().get_in(self.lend(), handle)
    }

    fn get_mut_in(&mut self, handle: Handle<Test>) -> Option<&mut T> {
        let lend = self.lend();
        self.table_mut().get_mut_in(lend, handle)
    }

    fn iter_in(&self) -> impl Iterator<Item = (Handle<Test>, &T)> + '_ {
        self.table().iter_in(self.lend())
    }

    fn next_retired_from_in(&self, cursor: &mut usize) -> Option<(Handle<Test>, &T)> {
        self.table().next_retired_from_in(self.lend(), cursor)
    }

    fn get_mut(&mut self, handle: Handle<Test>) -> Option<&mut T> {
        self.write().into_mut(handle)
    }

    fn contains(&self, handle: Handle<Test>) -> bool {
        self.read().contains(handle)
    }

    fn holds_slot(&self, handle: Handle<Test>) -> bool {
        self.read().holds_slot(handle)
    }

    fn remove(&mut self, handle: Handle<Test>) -> Option<Removal<T>> {
        self.write().remove(handle)
    }

    fn entry(&mut self, handle: Handle<Test>) -> Option<Entry<'_, Test, T>> {
        self.write().into_entry(handle)
    }

    fn pin(&mut self, handle: Handle<Test>) -> Option<Pinned<Test>> {
        self.write().pin(handle)
    }

    fn pinned(&self, pinned: &Pinned<Test>) -> Option<&T> {
        self.read().pinned(pinned)
    }

    fn unpin(&mut self, pinned: Pinned<Test>) -> Option<T> {
        self.write().unpin(pinned)
    }

    fn release(&mut self, handle: Handle<Test>) -> Option<T> {
        self.write().release(handle)
    }

    fn iter(&self) -> impl Iterator<Item = (Handle<Test>, &T)> + '_ {
        self.read().iter()
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = (Handle<Test>, &mut T)> + '_ {
        self.write().into_iter_mut()
    }

    fn next_from(&self, cursor: &mut usize) -> Option<(Handle<Test>, &T)> {
        self.read().next_from(cursor)
    }

    fn next_retired_from(&self, cursor: &mut usize) -> Option<(Handle<Test>, &T)> {
        self.read().next_retired_from(cursor)
    }
}

impl<T, const N: usize> Drop for RegionMap<T, N> {
    fn drop(&mut self) {
        let lend = self.lend();
        // SAFETY: the lend is the one the table was lent all along, and nothing reaches the rows
        // after.
        unsafe { self.table_mut().drop_lent_rows(lend) };
        // SAFETY: the block was allocated with this layout, and its table holds nothing that drops
        // apart from its rows, dropped just above.
        unsafe {
            std::alloc::dealloc(
                self.block.as_ptr().cast(),
                std::alloc::Layout::new::<Placed<T, N>>(),
            );
        }
    }
}

/// What a test reads a table by, whatever its policy: a table that keeps its rows itself, or one
/// whose set lends them ([`RegionMap`]).
trait Table<T> {
    fn is_empty(&self) -> bool;
    fn capacity(&self) -> usize;
    fn len(&self) -> usize;
    fn is_full(&self) -> bool;
    fn limit_to(&mut self, rows: usize);
    fn insert(&mut self, value: T) -> Result<Handle<Test>, CapacityFull<T>>;
    fn get(&self, handle: Handle<Test>) -> Option<&T>;
    fn contains(&self, handle: Handle<Test>) -> bool;
    fn holds_slot(&self, handle: Handle<Test>) -> bool;
    fn remove(&mut self, handle: Handle<Test>) -> Option<Removal<T>>;
    fn pin(&mut self, handle: Handle<Test>) -> Option<Pinned<Test>>;
    fn pinned(&self, pinned: &Pinned<Test>) -> Option<&T>;
    fn unpin(&mut self, pinned: Pinned<Test>) -> Option<T>;
    fn handles(&self) -> std::vec::Vec<Handle<Test>>;
    fn iter_mut<'a>(&'a mut self) -> impl Iterator<Item = (Handle<Test>, &'a mut T)> + 'a
    where
        T: 'a;
}

impl<T, const N: usize, P: Storage> Table<T> for SlotMap<Test, T, N, P>
where
    P::SlotColumns<RowCell<(), T>, N>: SlotColumns<RowCell<(), T>, Lend = ()>,
{
    fn is_empty(&self) -> bool {
        SlotMap::is_empty(self)
    }
    fn capacity(&self) -> usize {
        SlotMap::capacity(self)
    }
    fn len(&self) -> usize {
        SlotMap::len(self)
    }
    fn is_full(&self) -> bool {
        SlotMap::is_full(self)
    }
    fn limit_to(&mut self, rows: usize) {
        SlotMap::limit_to(self, rows);
    }
    fn insert(&mut self, value: T) -> Result<Handle<Test>, CapacityFull<T>> {
        SlotMap::insert(self, value)
    }
    fn get(&self, handle: Handle<Test>) -> Option<&T> {
        SlotMap::get(self, handle)
    }
    fn contains(&self, handle: Handle<Test>) -> bool {
        SlotMap::contains(self, handle)
    }
    fn holds_slot(&self, handle: Handle<Test>) -> bool {
        SlotMap::holds_slot(self, handle)
    }
    fn remove(&mut self, handle: Handle<Test>) -> Option<Removal<T>> {
        SlotMap::remove(self, handle)
    }
    fn pin(&mut self, handle: Handle<Test>) -> Option<Pinned<Test>> {
        SlotMap::pin(self, handle)
    }
    fn pinned(&self, pinned: &Pinned<Test>) -> Option<&T> {
        SlotMap::pinned(self, pinned)
    }
    fn unpin(&mut self, pinned: Pinned<Test>) -> Option<T> {
        SlotMap::unpin(self, pinned)
    }
    fn handles(&self) -> std::vec::Vec<Handle<Test>> {
        SlotMap::iter(self).map(|(handle, _)| handle).collect()
    }
    fn iter_mut<'a>(&'a mut self) -> impl Iterator<Item = (Handle<Test>, &'a mut T)> + 'a
    where
        T: 'a,
    {
        SlotMap::iter_mut(self)
    }
}

impl<T, const N: usize> Table<T> for RegionMap<T, N> {
    fn is_empty(&self) -> bool {
        RegionMap::is_empty(self)
    }
    fn capacity(&self) -> usize {
        RegionMap::capacity(self)
    }
    fn len(&self) -> usize {
        RegionMap::len(self)
    }
    fn is_full(&self) -> bool {
        RegionMap::is_full(self)
    }
    fn limit_to(&mut self, rows: usize) {
        RegionMap::limit_to(self, rows);
    }
    fn insert(&mut self, value: T) -> Result<Handle<Test>, CapacityFull<T>> {
        RegionMap::insert(self, value)
    }
    fn get(&self, handle: Handle<Test>) -> Option<&T> {
        RegionMap::get(self, handle)
    }
    fn contains(&self, handle: Handle<Test>) -> bool {
        RegionMap::contains(self, handle)
    }
    fn holds_slot(&self, handle: Handle<Test>) -> bool {
        RegionMap::holds_slot(self, handle)
    }
    fn remove(&mut self, handle: Handle<Test>) -> Option<Removal<T>> {
        RegionMap::remove(self, handle)
    }
    fn pin(&mut self, handle: Handle<Test>) -> Option<Pinned<Test>> {
        RegionMap::pin(self, handle)
    }
    fn pinned(&self, pinned: &Pinned<Test>) -> Option<&T> {
        RegionMap::pinned(self, pinned)
    }
    fn unpin(&mut self, pinned: Pinned<Test>) -> Option<T> {
        RegionMap::unpin(self, pinned)
    }
    fn handles(&self) -> std::vec::Vec<Handle<Test>> {
        RegionMap::iter(self).map(|(handle, _)| handle).collect()
    }
    fn iter_mut<'a>(&'a mut self) -> impl Iterator<Item = (Handle<Test>, &'a mut T)> + 'a
    where
        T: 'a,
    {
        RegionMap::iter_mut(self)
    }
}

#[test]
fn an_absent_handle_costs_no_word_of_its_own() {
    assert_eq!(core::mem::size_of::<Handle<Test>>(), 4);
    assert_eq!(core::mem::size_of::<Option<Handle<Test>>>(), 4);
}

#[test]
fn a_row_is_found_by_the_handle_its_insert_answered() {
    let mut map = Map::<4>::new();
    let a = map.insert(10).unwrap();
    let b = map.insert(20).unwrap();
    assert_ne!(a, b);
    assert_eq!(map.get(a), Some(&10));
    assert_eq!(map.get(b), Some(&20));
    assert_eq!(map.len(), 2);
    *map.get_mut(b).unwrap() = 21;
    assert_eq!(map.get(b), Some(&21));
}

#[test]
fn a_full_table_refuses_and_hands_the_value_back() {
    let mut map = Map::<2>::new();
    map.insert(1).unwrap();
    map.insert(2).unwrap();
    assert!(map.is_full());
    match map.insert(3) {
        Err(CapacityFull(back)) => assert_eq!(back, 3),
        Ok(_) => panic!("a third row went into a table of two"),
    }
    assert_eq!(map.len(), 2);
}

/// A row built of its parts is built only once its slot was found: a full table hands the parts
/// back whole and never builds it; a table with room builds it once, where its handle finds it.
/// Turned red by an `insert_with` that builds the row before it finds a slot, or hands back
/// anything but the parts it was given.
#[test]
fn a_row_built_in_its_slot_is_not_built_when_the_table_is_full() {
    let built = Cell::new(0);
    let mut map = Map::<2>::new();
    let make = |(a, b): (u32, u32)| {
        built.set(built.get() + 1);
        a + b
    };
    let first = map
        .insert_with((1, 2), make)
        .expect("a table of two takes a row");
    assert_eq!(map.get(first), Some(&3));
    assert_eq!(built.get(), 1);
    map.insert_with((3, 4), make)
        .expect("a table of two takes a second row");
    assert!(map.is_full());
    assert_eq!(map.insert_with((5, 6), make), Err((5, 6)));
    assert_eq!(built.get(), 2, "a refused row is not built");
    assert_eq!(map.len(), 2);
}

/// A slot taken for a row and dropped unwritten is free again, at its next generation: the table
/// holds no row more and refuses nothing more, and the next row takes the slot, written where its
/// handle finds it. Turned red by a dropped `Vacant` that leaves its slot counted (`len`,
/// `is_full`), or frees it at the generation it was taken at (the handle compared last).
#[test]
fn a_slot_taken_and_dropped_unwritten_is_free_again() {
    let mut map = Map::<1>::new();
    let vacant = map.vacant().expect("a table of one has a slot");
    drop(vacant);
    assert_eq!(map.len(), 0);
    assert!(!map.is_full());
    let (first, row) = map.vacant().expect("the slot is free again").insert(7);
    assert_eq!(*row, 7);
    assert_eq!(map.get(first), Some(&7));
    assert!(map.vacant().is_none(), "a full table has no slot to take");
    let mut fresh = Map::<1>::new();
    let unskipped = fresh.insert(7).unwrap();
    assert_eq!(first.place(), unskipped.place());
    assert_ne!(
        first, unskipped,
        "the dropped slot came back at its next generation"
    );
}

/// The one body that takes a slot for a row takes it under the table's limit alone: at the limit
/// it takes nothing and the table is left as it was, and a slot it took and let go of unwritten
/// is taken by it again. Turned red by `SlotMap::vacant_in` taking a slot past the limit, or
/// counting one it answered `None` for.
#[test]
fn the_one_slot_taker_stops_at_the_limit_and_takes_back_a_slot_let_go_of() {
    let mut map = Map::<4>::new();
    map.limit_to(1);
    let (first, _) = map.vacant_in(()).expect("a slot under the limit").insert(1);
    assert!(map.vacant_in(()).is_none(), "the limit is reached");
    assert_eq!(map.len(), 1);
    assert_eq!(map.remove(first), Some(Removal::Taken(1)));
    drop(map.vacant_in(()).expect("the freed slot"));
    let (again, row) = map.vacant_in(()).expect("the slot let go of").insert(2);
    assert_eq!((again.place(), *row), (first.place(), 2));
    assert_eq!(map.len(), 1);
}

#[test]
fn a_limit_under_the_build_bound_refuses_at_the_limit() {
    let mut map = Map::<4>::new();
    map.limit_to(1);
    assert_eq!(map.capacity(), 1);
    map.insert(1).unwrap();
    assert!(map.is_full());
    assert!(map.insert(2).is_err());
}

#[test]
fn a_handle_kept_past_its_row_names_nothing() {
    let mut map = Map::<2>::new();
    let old = map.insert(1).unwrap();
    assert_eq!(map.remove(old), Some(Removal::Taken(1)));
    assert_eq!(map.get(old), None);
    assert_eq!(map.remove(old), None);
    // The slot is taken again, at the next generation: the old handle does not reach the new row.
    let new = map.insert(2).unwrap();
    assert_eq!(new.place(), old.place());
    assert_ne!(new, old);
    assert_eq!(map.get(old), None);
    assert_eq!(map.get(new), Some(&2));
    assert_eq!(map.len(), 1);
}

#[test]
fn a_pinned_row_removed_leaves_every_lookup_and_comes_back_at_its_last_unpin() {
    let mut map = Map::<2>::new();
    let h = map.insert(7).unwrap();
    let first = map.pin(h).unwrap();
    let second = map.pin(h).unwrap();
    assert_eq!(map.remove(h), Some(Removal::AfterCalls));
    // Gone to every lookup, kept for the calls that run.
    assert_eq!(map.get(h), None);
    assert_eq!(map.iter().count(), 0);
    assert!(map.pin(h).is_none());
    assert_eq!(map.pinned(&first), Some(&7));
    // It still holds its slot until the last pin is given back.
    assert_eq!(map.len(), 1);
    assert!(map.holds_slot(h));
    assert_eq!(map.unpin(first), None);
    assert_eq!(map.len(), 1);
    assert!(map.holds_slot(h));
    assert_eq!(map.unpin(second), Some(7));
    assert_eq!(map.len(), 0);
    assert!(!map.holds_slot(h));
    // The slot is free again, at a generation the old handle does not name.
    let next = map.insert(8).unwrap();
    assert_ne!(next, h);
    assert_eq!(map.get(h), None);
}

/// A place of a table names the row its slot holds, live or retired while a pin holds it, with its
/// handle, and none once the slot is free or where none was made. The CONTROL is the live row
/// beside it. Turned red by `SlotsRef::held_at` passing a retired row over, or answering a slot that
/// was freed.
#[test]
fn a_place_names_the_row_its_slot_holds_until_its_last_pin() {
    let mut map = Map::<4>::new();
    let live = map.insert(7).unwrap();
    let gone = map.insert(8).unwrap();
    let held = |map: &Map<4>, at: usize| {
        map.lend_ref(())
            .held_at(at)
            .map(|(handle, row, _)| (handle, *row))
    };
    assert_eq!(held(&map, gone.place()), Some((gone, 8)));
    assert_eq!(held(&map, 2), None, "no slot made");
    let mut entry = map.entry(gone).expect("the row");
    assert!(entry.pin() && entry.pin());
    assert_eq!(entry.remove(), Some(Removal::AfterCalls));
    assert_eq!(map.get(gone), None, "gone from every lookup");
    assert_eq!(held(&map, gone.place()), Some((gone, 8)), "held still");
    assert_eq!(map.release(gone), None, "one pin left");
    assert_eq!(held(&map, gone.place()), Some((gone, 8)));
    assert_eq!(map.release(gone), Some(8));
    assert_eq!(held(&map, gone.place()), None, "its slot is free");
    assert_eq!(held(&map, live.place()), Some((live, 7)), "CONTROL");
}

#[test]
fn an_unpin_of_a_live_row_hands_nothing_back() {
    let mut map = Map::<2>::new();
    let h = map.insert(5).unwrap();
    let pinned = map.pin(h).unwrap();
    assert_eq!(pinned.handle(), h);
    assert_eq!(map.unpin(pinned), None);
    assert_eq!(map.get(h), Some(&5));
    assert_eq!(map.remove(h), Some(Removal::Taken(5)));
}

/// A removal's `map` keeps what its part keeps of a row handed back, and leaves a pinned row's
/// removal as it is, the part never run. Turned red by a `map` that runs the part on no row, or
/// answers a taken row as pinned.
#[test]
fn a_removal_keeps_what_its_part_keeps_of_a_taken_row() {
    let mut map = Map::<2>::new();
    let taken = map.insert(5).unwrap();
    let pinned = map.insert(6).unwrap();
    let _held = map.pin(pinned).unwrap();
    assert_eq!(
        map.remove(taken).map(|removal| removal.map(|row| row * 2)),
        Some(Removal::Taken(10))
    );
    let ran = Cell::new(false);
    assert_eq!(
        map.remove(pinned).map(|removal| removal.map(|row| {
            ran.set(true);
            row
        })),
        Some(Removal::AfterCalls)
    );
    assert!(!ran.get(), "a pinned row's part is never run");
}

#[test]
fn a_removed_row_is_not_pinned() {
    let mut map = Map::<2>::new();
    let h = map.insert(5).unwrap();
    let _ = map.remove(h);
    assert!(map.pin(h).is_none());
}

#[test]
fn a_cursor_walks_the_live_rows_while_the_table_changes() {
    let mut map = Map::<4>::new();
    let a = map.insert(1).unwrap();
    let b = map.insert(2).unwrap();
    let c = map.insert(3).unwrap();
    let _ = map.remove(b);
    let mut cursor = 0;
    let mut seen = std::vec::Vec::new();
    while let Some((handle, row)) = map.next_from(&mut cursor) {
        seen.push((handle, *row));
    }
    assert_eq!(seen, std::vec![(a, 1), (c, 3)]);
    // A walk that removes what it finds reaches every row once.
    let mut cursor = 0;
    let mut taken = 0;
    while let Some(handle) = map.next_from(&mut cursor).map(|(handle, _)| handle) {
        assert!(map.remove(handle).is_some());
        taken += 1;
    }
    assert_eq!(taken, 2);
    assert!(map.is_empty());
}

/// A walk of the retired rows finds a row removed while pinned, and no live one; once its last pin
/// is given back it is found no more. The CONTROL is the live walk, which never finds it.
#[test]
fn a_cursor_walks_the_retired_rows_alone() {
    let mut map = Map::<4>::new();
    let live = map.insert(1).unwrap();
    let held = map.insert(2).unwrap();
    let _pinned = map.pin(held).unwrap();
    assert!(matches!(map.remove(held), Some(Removal::AfterCalls)));
    let mut cursor = 0;
    assert_eq!(map.next_retired_from(&mut cursor), Some((held, &2)));
    assert_eq!(
        map.next_retired_from(&mut cursor),
        None,
        "the live row is not"
    );
    let mut cursor = 0;
    assert_eq!(
        map.next_from(&mut cursor),
        Some((live, &1)),
        "CONTROL: the live walk"
    );
    assert_eq!(map.next_from(&mut cursor), None);
    assert_eq!(map.release(held), Some(2));
    assert_eq!(
        map.next_retired_from(&mut 0),
        None,
        "given back, it is gone"
    );
}

#[test]
fn iter_mut_changes_the_live_rows_only() {
    let mut map = Map::<4>::new();
    let a = map.insert(1).unwrap();
    let b = map.insert(2).unwrap();
    let pinned = map.pin(b).unwrap();
    let _ = map.remove(b);
    for (_, row) in map.iter_mut() {
        *row += 10;
    }
    assert_eq!(map.get(a), Some(&11));
    assert_eq!(map.unpin(pinned), Some(2));
}

/// The walks of a table whose rows lie apart are the one walk every table shares, a call for each
/// row: `iter`, `iter_mut` and the walks of places hand each live row once, in slot order, and
/// pass a retired row. Turned red by a walk that hands out a retired row, skips a live one, or
/// hands one twice.
#[test]
fn a_placed_tables_walks_hand_each_live_row_once_in_slot_order() {
    let mut map = placed::<u32, 4>();
    let a = map.insert(1).unwrap();
    let b = map.insert(2).unwrap();
    let c = map.insert(3).unwrap();
    let pinned = map.pin(b).unwrap();
    let _ = map.remove(b);
    for (_, row) in map.iter_mut() {
        *row += 10;
    }
    assert_eq!(
        map.iter()
            .map(|(handle, row)| (handle, *row))
            .collect::<std::vec::Vec<_>>(),
        [(a, 11), (c, 13)]
    );
    assert_eq!(
        map.read()
            .live_handles()
            .map(|(place, handle, _)| (place, handle))
            .collect::<std::vec::Vec<_>>(),
        [(a.place(), a), (c.place(), c)]
    );
    assert_eq!(
        map.unpin(pinned),
        Some(2),
        "the retired row was passed, untouched"
    );
}

#[test]
fn a_handle_survives_its_word() {
    let mut map = Map::<4>::new();
    let a = map.insert(1).unwrap();
    let _ = map.remove(a);
    let b = map.insert(2).unwrap();
    assert_eq!(Handle::<Test>::from_bits(b.to_bits()), Some(b));
    // The port's word is the handle's bits, generation and all: a slot taken again is another.
    assert_eq!(b.to_word(), u64::from(b.to_bits().get()));
    assert_ne!(a.to_word(), b.to_word(), "the slot's next generation");
    // A word whose index half is zero is no handle.
    assert_eq!(
        Handle::<Test>::from_bits(NonZeroU32::new(0x0001_0000).unwrap()),
        None
    );
}

/// A walk's step names its row by the handle's word, read back as the handle it was made of at
/// both ends of the index and the generation, and a walk of a table hands back the handles its
/// inserts did, the slot taken again under its next generation. Turned red by a step whose word
/// loses a half (the index or the generation read from the other) or whose generation is cut.
#[test]
fn a_walk_step_s_word_names_the_handle_it_was_made_of() {
    for (at, generation) in [(0, 0), (0, u16::MAX), (MAX_SLOTS - 1, 1), (41, 0x8001)] {
        let handle = RawHandle::at(at, generation).unwrap();
        let read = RawHandle::of(handle.to_bits());
        assert_eq!(read, handle);
        assert_eq!((read.place(), read.generation()), (at, generation));
    }
    let mut map = Map::<4>::new();
    let a = map.insert(1).unwrap();
    let _ = map.remove(a);
    let b = map.insert(2).unwrap();
    let c = map.insert(3).unwrap();
    let mut cursor = 0;
    let walked: std::vec::Vec<_> =
        core::iter::from_fn(|| map.next_from_in((), &mut cursor)).collect();
    assert_eq!(walked, [(b, &2), (c, &3)]);
    assert_ne!(
        walked[0].0, a,
        "the slot taken again is named by its next generation"
    );
}

/// The walk every table shares names the last slot of the most a table makes by the handle
/// `Handle::at` makes, and ends there. Turned red by a walk whose handle is made apart from
/// `Handle::at`, or by a count of the slots that does not hold [`MAX_SLOTS`].
#[test]
fn the_walk_names_the_last_slot_a_table_makes() {
    let live = Meta {
        generation: 7,
        state: State::LIVE,
        ..Meta::FREED
    };
    let mut meta = std::vec![Meta::FREED; MAX_SLOTS];
    meta[MAX_SLOTS - 1] = live;
    let mut bytes = std::vec![0u8; MAX_SLOTS];
    let first = NonNull::new(bytes.as_mut_ptr()).expect("a vector's place");
    let rows = Flat::at(first);
    // SAFETY: the vector's slots, which nothing writes while they are walked.
    let marks =
        unsafe { Marks::over(MarksAt::column(NonNull::from(&mut *meta).cast(), MAX_SLOTS)) };
    let mut cursor = MAX_SLOTS - 2;
    let (bits, place) =
        next_row(marks, rows, 1, &mut cursor, State::LIVE).expect("the last nameable slot");
    assert_eq!(Some(RawHandle::of(bits)), RawHandle::at(MAX_SLOTS - 1, 7));
    assert_eq!(place.as_ptr(), first.as_ptr().wrapping_add(MAX_SLOTS - 1));
    assert_eq!(cursor, MAX_SLOTS);
    assert_eq!(next_row(marks, rows, 1, &mut cursor, State::LIVE), None);
    assert_eq!(cursor, MAX_SLOTS, "the walk stays at the column's end");
}

/// A placed table holds the rows it was placed and no more, and gives a freed slot to the next
/// insert. Turned red by a table that takes a row past its rows or keeps a freed slot.
#[test]
fn a_placed_table_holds_the_rows_it_was_placed() {
    let mut map = placed::<u32, 2>();
    assert_eq!(map.capacity(), 2);
    let a = map.insert(1).unwrap();
    map.insert(2).unwrap();
    assert!(map.is_full());
    assert!(map.insert(3).is_err());
    let _ = map.remove(a);
    let c = map.insert(4).unwrap();
    assert_eq!(map.get(c), Some(&4));
}

/// A table whose rows lie apart adds each free slot through the one body every row type shares,
/// its rows `STRIDE` apart: rows of a wide type and of a narrow type read back as they were
/// written, and a table adds no slot past the rows it was placed or past its limit. Turned red by
/// a stride other than the row's place in its column, a slot added past the rows placed, or one
/// past the limit.
#[test]
fn a_placed_table_adds_its_free_slots_by_its_rows_stride() {
    let mut words = placed::<[u64; 4], 3>();
    let mut bytes = placed::<u8, 3>();
    let mut held = std::vec::Vec::new();
    for n in 0..3u8 {
        let word = words.insert([u64::from(n) + 1; 4]).expect("a row placed");
        let byte = bytes.insert(n + 1).expect("a row placed");
        held.push((n, word, byte));
    }
    for (n, word, byte) in held {
        assert_eq!(words.get(word), Some(&[u64::from(n) + 1; 4]));
        assert_eq!(bytes.get(byte), Some(&(n + 1)));
    }
    assert_eq!(
        words.slots(),
        3,
        "a slot and a row's place for each row placed"
    );
    assert!(
        words.insert([9; 4]).is_err(),
        "no slot past the rows placed"
    );
    assert_eq!(words.slots(), 3);

    let mut limited = placed::<u8, 3>();
    limited.limit_to(1);
    assert!(limited.insert(1).is_ok());
    assert!(limited.insert(2).is_err(), "the limit is held");
    assert_eq!(limited.slots(), 1, "no slot was added past the limit");
}

#[test]
fn a_table_made_without_rows_on_the_lent_policy_refuses_every_insert() {
    let mut map = SlotMap::<Test, u32, 4, Lent>::new();
    assert!(map.is_full());
    assert!(map.vacant_in(SetHandle::default()).is_none());
}

#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_growable_table_takes_its_bound_from_its_limit_not_from_the_build() {
    let mut map = SlotMap::<Test, u32, 2, crate::bounded::Heap>::new();
    for value in 0..3 {
        map.insert(value).unwrap();
    }
    assert_eq!(map.len(), 3);
    map.limit_to(4);
    assert_eq!(map.capacity(), 4);
    map.insert(3).unwrap();
    assert!(map.is_full());
    assert!(map.insert(4).is_err());
}

/// A row that counts its drops in `drops`.
struct Counted<'a>(&'a Cell<u32>);

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_add(1));
    }
}

/// Fill `map` with a live row, a row removed at once and a row removed while pinned, and drop
/// it: each of the three is dropped once, the removed one when it is handed back, the other two
/// with the table.
fn drops_each_row_once<'a, M: Table<Counted<'a>>>(mut map: M, drops: &'a Cell<u32>) {
    let (Ok(_live), Ok(removed), Ok(pinned)) = (
        map.insert(Counted(drops)),
        map.insert(Counted(drops)),
        map.insert(Counted(drops)),
    ) else {
        panic!("a table of four rows refused one of three");
    };
    let _pin = map.pin(pinned).expect("a live row is pinned");
    assert!(matches!(map.remove(pinned), Some(Removal::AfterCalls)));
    drop(map.remove(removed));
    assert_eq!(drops.get(), 1);
    drop(map);
    assert_eq!(drops.get(), 3);
}

#[test]
fn dropping_a_placed_table_drops_its_live_and_retired_rows_once() {
    let drops = Cell::new(0);
    drops_each_row_once(placed::<Counted<'_>, 4>(), &drops);
}

#[test]
fn dropping_a_fixed_table_drops_its_live_and_retired_rows_once() {
    let drops = Cell::new(0);
    drops_each_row_once(SlotMap::<Test, Counted<'_>, 4, Static>::new(), &drops);
}

/// The growable policy drops each of its rows once too, from the pages it made them in. Turned red
/// by a drop of `Chunked` that skips a written row, drops a retired row twice, or drops a place no
/// row was written to.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn dropping_a_growable_table_drops_its_live_and_retired_rows_once() {
    let drops = Cell::new(0);
    drops_each_row_once(
        SlotMap::<Test, Counted<'_>, 4, crate::bounded::Heap>::new(),
        &drops,
    );
}

/// A row taken into a freed slot and one taken into a slot the table adds are each written once,
/// over an empty place: no insert drops a row, the freed slot is taken before the table grows, and
/// each row is dropped once, with the table. Turned red by an insert that takes a new slot while
/// one is free, or that drops what it writes over.
#[test]
fn an_insert_writes_its_row_once_into_a_freed_or_an_added_slot() {
    let drops = Cell::new(0);
    let mut map = SlotMap::<Test, Counted<'_>, 4, Static>::new();
    let freed = map
        .insert(Counted(&drops))
        .expect("a table of four takes a row");
    drop(map.remove(freed));
    assert_eq!(drops.get(), 1);
    let reused = map.insert(Counted(&drops)).expect("the freed slot is free");
    assert_eq!(reused.place(), freed.place());
    assert_ne!(reused, freed);
    let added = map
        .insert(Counted(&drops))
        .expect("a table of four takes a second row");
    assert_eq!(added.place(), freed.place() + 1);
    assert_eq!(drops.get(), 1, "an insert drops nothing");
    assert_eq!(map.len(), 2);
    drop(map);
    assert_eq!(drops.get(), 3);
}

/// A row discarded is dropped once, where it lies, and leaves its slot free for the next row at a
/// generation its handle does not name; a handle past its row discards nothing. Turned red by a
/// discard that leaves the row standing, drops it a second time with the table, or frees the slot
/// without dropping the row.
#[test]
fn a_discarded_row_is_dropped_once_where_it_lies() {
    let drops = Cell::new(0);
    let mut map = SlotMap::<Test, Counted<'_>, 4, Static>::new();
    let gone = map
        .insert(Counted(&drops))
        .expect("a table of four takes a row");
    let kept = map
        .insert(Counted(&drops))
        .expect("a table of four takes a second row");
    assert_eq!(map.discard(gone), Some(Discarded::Now));
    assert_eq!(drops.get(), 1);
    assert!(map.get(gone).is_none());
    assert!(!map.holds_slot(gone));
    assert_eq!(map.len(), 1);
    assert_eq!(
        map.discard(gone),
        None,
        "a handle past its row discards nothing"
    );
    assert_eq!(drops.get(), 1);
    let next = map.insert(Counted(&drops)).expect("the freed slot is free");
    assert_eq!(next.place(), gone.place());
    assert_ne!(next, gone);
    assert!(map.get(kept).is_some());
    drop(map);
    assert_eq!(
        drops.get(),
        3,
        "the two rows left go with the table, once each"
    );
}

/// A pinned row discarded is retired, not dropped: it leaves every lookup, keeps its slot, and is
/// handed back by its last unpin, as a pinned row removed is. Turned red by a discard that drops a
/// row a call still reads.
#[test]
fn a_pinned_row_discarded_waits_for_its_last_unpin() {
    let drops = Cell::new(0);
    let mut map = SlotMap::<Test, Counted<'_>, 2, Static>::new();
    let row = map
        .insert(Counted(&drops))
        .expect("a table of two takes a row");
    let pin = map.pin(row).expect("a live row is pinned");
    assert_eq!(map.discard(row), Some(Discarded::AfterCalls));
    assert_eq!(drops.get(), 0, "a call still reads it");
    assert!(map.get(row).is_none());
    assert!(map.holds_slot(row));
    let back = map.unpin(pin);
    assert!(back.is_some(), "the last unpin hands the row back");
    drop(back);
    assert_eq!(drops.get(), 1);
    assert!(!map.holds_slot(row));
}

/// A row found by its entry is discarded through it as by its handle: dropped where it lies, or
/// retired while pinned. Turned red by an entry's discard that frees no slot, or drops a row a
/// call still reads.
#[test]
fn an_entry_discards_its_row_as_its_handle_does() {
    let drops = Cell::new(0);
    let mut map = SlotMap::<Test, Counted<'_>, 2, Static>::new();
    let free = map
        .insert(Counted(&drops))
        .expect("a table of two takes a row");
    let pinned = map
        .insert(Counted(&drops))
        .expect("a table of two takes a second row");
    let pin = map.pin(pinned).expect("a live row is pinned");
    let entry = map.entry(free).expect("a live row has an entry");
    assert_eq!(entry.discard(), Some(Discarded::Now));
    assert_eq!(drops.get(), 1);
    assert!(!map.holds_slot(free));
    let entry = map.entry(pinned).expect("a live row has an entry");
    assert_eq!(entry.discard(), Some(Discarded::AfterCalls));
    assert_eq!(drops.get(), 1, "a call still reads it");
    assert!(map.entry(pinned).is_none(), "a retired row has no entry");
    drop(map.unpin(pin));
    assert_eq!(drops.get(), 2);
    assert_eq!(map.len(), 0);
}

/// The metadata of the slots a column holds, as the core takes it.
fn marks_of(meta: &mut BoundedVec<Meta, 4, Static>) -> MarksMut<'_> {
    let slots = meta.len();
    let first = NonNull::from(&mut **meta).cast();
    // SAFETY: the column's slots, borrowed as what is handed is.
    unsafe { MarksMut::over(MarksAt::column(first, slots)) }
}

/// A slot is taken only off the free list, and is put there only once it was added after every
/// slot there was: taken, it is live at the generation it was added at; freed, it is taken again
/// at its next. Turned red by a take that makes a slot live that was never added, or an added slot
/// that `adopt` counts as holding a row.
#[test]
fn the_core_takes_a_slot_only_off_its_free_list() {
    let mut meta = BoundedVec::<Meta, 4, Static>::default();
    let mut slots = Core::new(4);
    assert!(
        slots.take_free(marks_of(&mut meta)).is_none(),
        "no slot was added"
    );
    assert!(meta.push(Meta::FREED).is_ok());
    slots.adopt(marks_of(&mut meta), 0);
    assert_eq!(slots.held, 0, "an added slot holds no row");
    assert_eq!(slots.take_free(marks_of(&mut meta)), Some((0, 0)));
    assert_eq!(slots.held, 1);
    assert!(
        slots.take_free(marks_of(&mut meta)).is_none(),
        "the one slot is taken"
    );
    slots.free(marks_of(&mut meta), 0);
    assert_eq!(
        slots.take_free(marks_of(&mut meta)),
        Some((0, 1)),
        "a freed slot is taken again at its next generation"
    );
    assert_eq!((meta.len(), slots.held), (1, 1));
}

/// The free list is first in, first out: of two slots freed, the one freed first is taken first,
/// and the other after it; a slot freed while the list is empty is its first and its last. Turned
/// red by a free that links the slot first (`Core::link_free`), or a take that leaves the list's
/// last link at the slot it took (`Core::take_free`).
#[test]
fn the_core_takes_again_the_slot_freed_longest_ago() {
    let mut meta = BoundedVec::<Meta, 4, Static>::default();
    let mut slots = Core::new(4);
    for at in 0..3 {
        assert!(meta.push(Meta::FREED).is_ok());
        slots.adopt(marks_of(&mut meta), at);
    }
    let taken: std::vec::Vec<_> = (0..3)
        .filter_map(|_| slots.take_free(marks_of(&mut meta)))
        .collect();
    assert_eq!(
        taken,
        [(0, 0), (1, 0), (2, 0)],
        "CONTROL: added slots in order"
    );
    slots.free(marks_of(&mut meta), 2);
    slots.free(marks_of(&mut meta), 0);
    assert_eq!(
        slots.take_free(marks_of(&mut meta)),
        Some((2, 1)),
        "freed first"
    );
    slots.free(marks_of(&mut meta), 1);
    assert_eq!(slots.take_free(marks_of(&mut meta)), Some((0, 1)));
    assert_eq!(slots.take_free(marks_of(&mut meta)), Some((1, 1)));
    assert_eq!((slots.free, slots.last), (NIL, NIL), "the list is empty");
    slots.free(marks_of(&mut meta), 1);
    assert_eq!(
        slots.take_free(marks_of(&mut meta)),
        Some((1, 2)),
        "alone on the list"
    );
}

/// A slot freed at the last generation its handle's half names apart from its floor's is spent:
/// off the free list, counted as holding no row, and a table that adds slots adds another,
/// at the floor, for the next row. The slot one generation short of it is freed as any other (the
/// CONTROL). The floor's half sits near its own wrap, so the half wrapping on its way is no end of
/// the slot's. Turned red by a free that measures the slot's generations from zero, or from
/// anything but its table's floor (`Core::next_generation`), or one that wraps them.
#[test]
fn a_slot_freed_past_the_generations_its_handle_names_apart_is_spent() {
    for floor in [0xFFF0, u32::MAX - 0x1_0000, u32::MAX - 1] {
        let mut meta = BoundedVec::<Meta, 4, Static>::default();
        let mut slots = Core::new(4);
        slots.floor = floor;
        assert!(meta.push(Meta::FREED).is_ok());
        slots.adopt(marks_of(&mut meta), 0);
        assert_eq!(
            slots.take_free(marks_of(&mut meta)),
            Some((0, floor as u16))
        );
        // The 32 bits end before the handle's half does from the last floor.
        let last = floor.saturating_add(u32::from(u16::MAX));
        if let Some(slot) = meta.get_mut(0) {
            slot.generation = last - 1;
        }
        slots.free(marks_of(&mut meta), 0);
        assert_eq!(
            slots.take_free(marks_of(&mut meta)),
            Some((0, last as u16)),
            "CONTROL: {floor:#x}"
        );
        slots.free(marks_of(&mut meta), 0);
        assert_eq!(slots.held, 0, "a spent slot holds no row");
        assert!(
            slots.take_free(marks_of(&mut meta)).is_none(),
            "nor is it taken again"
        );
        assert_eq!(meta.first().map(|slot| slot.state), Some(State::SPENT));
        assert_eq!(meta.first().map(|slot| slot.generation), Some(last));
        assert!(slots.high >= last, "the next session's floor reads past it");
        assert!(meta.push(Meta::FREED).is_ok());
        slots.adopt(marks_of(&mut meta), 1);
        assert_eq!(
            slots.take_free(marks_of(&mut meta)),
            Some((1, floor as u16)),
            "an added slot, at the floor"
        );
    }
}

/// A slot that served every generation its handle's half names apart within its table's session
/// is spent before the half wraps: a handle of its first row, kept by its 16 bits alone, names no
/// later row, and the table gives the next insert its other slot. The CONTROL is the
/// slot's last row, which its handle names. Turned red by a free that wraps the handle's half
/// (`Core::next_generation`), so the first row's handle would name a later one.
#[test]
fn a_slot_is_spent_before_its_handles_half_names_a_generation_again() {
    let mut map = Map::<2>::new();
    assert!(map.seed_generations(0xABCD_0007));
    let first = map.insert(0).expect("a slot");
    let first_word = first.to_word();
    let mut last = first;
    for value in 1..=u32::from(u16::MAX) {
        assert!(map.remove(last).is_some());
        last = map.insert(value).expect("the slot serves it");
    }
    assert_eq!(map.get(last), Some(&u32::from(u16::MAX)), "CONTROL");
    assert!(map.remove(last).is_some());
    let next = map.insert(7).expect("the table's other slot");
    assert_eq!(
        (next.place(), next.generation()),
        (1, 7),
        "the first is spent"
    );
    let reread = NonZeroU32::new(first_word as u32).and_then(Handle::<Test>::from_bits);
    assert_eq!(
        reread.and_then(|handle| map.get(handle)),
        None,
        "the first row's word names no row"
    );
}

/// A table that gave every slot it may hold until the handle's half came round goes on taking rows:
/// the slots spent are put back once none is free and none is left to add, each past the
/// generations it served, so no word of a whole generation names two rows. Every insert of a table
/// with a row to spare is served, whether the table keeps its rows or its set lends it them, and a
/// table at its bound still refuses. Turned red by a table that leaves its spent slots off its free
/// list for good (`Core::revive`), which refuses every row past the 65536th of each slot, or one
/// that puts them back while a slot is left to add.
#[test]
fn a_table_whose_slots_are_all_spent_takes_rows_again() {
    const SERVED: u32 = 1 << 16;
    macro_rules! serves {
        ($map:expr, $whole:expr) => {{
            let mut map = $map;
            let whole = $whole;
            for value in 0..SERVED * 2 {
                let row = map.insert(value).expect("a slot not spent yet");
                assert_eq!(row.place(), (value / SERVED) as usize, "{value}");
                assert!(map.remove(row).is_some());
            }
            assert!(!map.is_full(), "an insert is still served");
            // Both slots spent: each serves as many rows again, by turns.
            for value in 0..SERVED * 2 + 2 {
                let row = map.insert(value).expect("a spent slot put back");
                assert_eq!(row.place(), (value % 2) as usize, "{value}");
                assert_eq!(map.get(row), Some(&value));
                if value < SERVED * 2 {
                    assert_eq!(whole(&map, row.place()), Some(SERVED + value / 2));
                }
                assert!(map.remove(row).is_some());
            }
            let held = [map.insert(1), map.insert(2)].map(|row| row.expect("both slots serve"));
            assert!(map.is_full(), "at its bound");
            assert!(map.insert(3).is_err());
            assert_eq!(held.map(|row| map.get(row).copied()), [Some(1), Some(2)]);
        }};
    }
    serves!(Map::<2>::new(), |map: &Map<2>, at| map
        .slots()
        .live_generation(at));
    serves!(placed::<u32, 2>(), |map: &RegionMap<u32, 2>, at| map
        .read()
        .slots()
        .live_generation(at));
}

/// A slot at the end of its 32 bits stays spent when the others are put back, and the table's next
/// floor is read past every generation it gave. Turned red by a `Core::revive` that wraps the whole
/// generation, or one that leaves the highest reached behind.
#[test]
fn a_slot_at_the_end_of_its_generations_is_not_put_back() {
    let mut meta = BoundedVec::<Meta, 4, Static>::default();
    let mut slots = Core::new(4);
    for generation in [u32::MAX, u32::from(u16::MAX)] {
        let mut spent = Meta::FREED;
        spent.state = State::SPENT;
        spent.generation = generation;
        assert!(meta.push(spent).is_ok());
    }
    assert!(slots.revive(marks_of(&mut meta)));
    assert_eq!(slots.high, 1 << 16);
    assert_eq!(slots.take_free(marks_of(&mut meta)), Some((1, 0)));
    assert!(slots.take_free(marks_of(&mut meta)).is_none());
    assert_eq!(meta.first().map(|slot| slot.state), Some(State::SPENT));
    assert!(
        !slots.revive(marks_of(&mut meta)),
        "nothing is left to put back"
    );
}

/// A table at its bound adds no slot to its columns: the refused insert leaves both as they were.
/// Turned red by a table that grows its columns before it reads its bound.
#[test]
fn a_table_at_its_bound_adds_no_slot() {
    let mut map = Map::<4>::new();
    map.limit_to(1);
    assert!(map.insert(1).is_ok());
    assert!(map.insert(2).is_err());
    assert_eq!(map.cols.meta.len(), 1, "no slot was added past the bound");
    assert_eq!(map.cols.rows.len(), 1, "nor a place for its row");
}

/// A slot added to a table whose set lends it its rows is the row's as it is added: named at the
/// table's floor, on no free list, and free for the next insert, at its next generation, when it
/// is dropped unwritten. The table's count and the slots made say so at each step. Turned red by
/// `add_span_slot` naming the slot at another generation than the floor its metadata holds, linking
/// it free, or counting it twice.
#[test]
fn a_slot_added_for_a_row_is_taken_with_no_turn_on_the_free_list() {
    let mut map = placed::<u32, 2>();
    let floor = 0xABCD_0007;
    assert!(map.table_mut().seed_generations(floor));
    let vacant = map.vacant().expect("a slot is added");
    assert_eq!(vacant.raw.handle.place(), 0);
    assert_eq!(vacant.raw.handle.generation(), 7);
    assert_eq!(vacant.raw.core.free, NIL, "the slot is on no free list");
    drop(vacant);
    assert_eq!((map.slots(), map.len()), (1, 0));
    let first = map.insert(1).expect("the slot dropped unwritten");
    assert_eq!((first.place(), first.generation()), (0, 8));
    let second = map.insert(2).expect("a second slot is added");
    assert_eq!((second.place(), second.generation()), (1, 7));
    assert_eq!((map.slots(), map.len()), (2, 2));
    assert_eq!((map.get(first), map.get(second)), (Some(&1), Some(&2)));
    assert!(map.vacant().is_none(), "no slot past the rows placed");
}

/// The untyped take hands the handle and the place of a free slot's row, which the caller writes
/// the row at; a table with no free slot takes none until its typed face adds one. Turned red by a
/// take that adds a slot itself, or answers a place other than the one the table reads the row at.
#[test]
fn a_raw_take_answers_a_free_slot_and_the_place_its_row_is_read_at() {
    let mut map = Map::<4>::new();
    assert!(map.raw().take().is_none(), "no slot was added");
    assert_eq!(map.len(), 0);
    let (handle, place) = map
        .raw_for_insert()
        .take()
        .expect("a slot was added for the take");
    // SAFETY: the place of the row of the slot just taken, which holds `None`.
    unsafe { place.cast::<Option<u32>>().as_ptr().write(Some(7)) };
    let handle = handle.tag::<Test>();
    assert_eq!(map.get(handle), Some(&7));
    assert_eq!(map.len(), 1);
    let stride = map.raw().stride();
    assert_eq!(stride, core::mem::size_of::<Option<u32>>());
    let found = map
        .raw()
        .get(handle.erase())
        .expect("the live row is found");
    assert_eq!(found, place, "found where it was written");
}

/// A removal through the untyped core frees the slot and leaves the row at its place for the
/// caller to take out; a pinned row is retired and found by no lookup. Turned red by a removal
/// that drops the row itself, or one that frees a pinned row's slot.
#[test]
fn a_raw_removal_leaves_the_row_for_its_caller_and_retires_a_pinned_one() {
    let drops = Cell::new(0);
    let mut map = SlotMap::<Test, Counted<'_>, 4, Static>::new();
    let (Ok(freed), Ok(pinned)) = (map.insert(Counted(&drops)), map.insert(Counted(&drops))) else {
        panic!("a table of four refused one of two rows");
    };
    let Some(RawRemoval::Freed(place)) = map.raw().remove(freed.erase()) else {
        panic!("a live row that is not pinned is freed");
    };
    assert_eq!(drops.get(), 0, "the removal drops nothing");
    assert!(
        map.get(freed).is_none(),
        "the freed row is found by no lookup"
    );
    // SAFETY: the place of the row whose slot was just freed; taken out once, leaving `None`.
    drop(unsafe { place.cast::<Option<Counted<'_>>>().as_ptr().replace(None) });
    assert_eq!(drops.get(), 1);
    let pin = map.pin(pinned).expect("a live row is pinned");
    assert_eq!(
        map.raw().remove(pinned.erase()),
        Some(RawRemoval::AfterCalls)
    );
    assert!(
        map.raw().get(pinned.erase()).is_none(),
        "a retired row is not live"
    );
    assert!(map.holds_slot(pinned), "the retired row keeps its slot");
    drop(map.unpin(pin));
    assert_eq!(drops.get(), 2, "the last unpin hands the row back");
}

/// A pin given back through the untyped core: the pin before the last of a retired row hands back
/// nothing, the last hands back the place the row still lies at with its slot free, and a retired
/// row is found the same way by an address inside it. The CONTROL is a live row, which no address
/// releases. Turned red by a typed unpin or release that reads the slots itself again, or by a raw
/// unpin that frees a slot still pinned or drops the row.
#[test]
fn a_raw_unpin_hands_back_the_place_of_a_retired_rows_last_pin() {
    let drops = Cell::new(0);
    let mut map = SlotMap::<Test, Counted<'_>, 4, Static>::new();
    let (Ok(twice), Ok(over)) = (map.insert(Counted(&drops)), map.insert(Counted(&drops))) else {
        panic!("a table of four refused one of two rows");
    };
    let first_place = map.raw().get(twice.erase()).expect("a live row");
    assert!(map.raw().pin(twice.erase()), "a live row is pinned");
    assert!(map.raw().pin(twice.erase()), "and pinned again");
    assert_eq!(
        map.raw().remove(twice.erase()),
        Some(RawRemoval::AfterCalls)
    );
    assert_eq!(
        map.raw().unpin(twice.erase()),
        None,
        "one pin is held still"
    );
    assert!(map.holds_slot(twice), "the retired row keeps its slot");
    assert_eq!(
        map.raw().unpin(twice.erase()),
        Some(first_place),
        "the last pin hands back where the row lies"
    );
    assert!(!map.holds_slot(twice), "its slot is free");
    assert_eq!(drops.get(), 0, "the core drops nothing");
    // SAFETY: the place of the row whose slot was just freed; taken out once, leaving `None`.
    drop(unsafe {
        first_place
            .cast::<Option<Counted<'_>>>()
            .as_ptr()
            .replace(None)
    });
    assert_eq!(drops.get(), 1);
    assert_eq!(map.raw().unpin(twice.erase()), None, "given back once");

    let over_place = map.raw().get(over.erase()).expect("a live row");
    let at = over_place.as_ptr() as usize;
    assert!(map.raw().pin(over.erase()), "a live row is pinned");
    assert_eq!(
        map.raw().release_over(at),
        None,
        "CONTROL: a live row is no one's to release"
    );
    assert_eq!(map.raw().remove(over.erase()), Some(RawRemoval::AfterCalls));
    assert_eq!(
        map.raw().release_over(at),
        Some(over_place),
        "its last pin given back by its place"
    );
    assert!(!map.holds_slot(over), "its slot is free");
    // SAFETY: as above.
    drop(unsafe {
        over_place
            .cast::<Option<Counted<'_>>>()
            .as_ptr()
            .replace(None)
    });
    assert_eq!(drops.get(), 2);
    assert_eq!(map.raw().release_over(at), None, "given back once");
    assert!(map.is_empty());
}

/// Two tables of two strides, each reached through its untyped core alone: a row removed from
/// either and a row taken again land in that table's own freed slot, at its own stride, and a
/// handle kept across the removal reads nothing. Turned red by a core that reads one table's
/// stride for another's rows, or a removal that leaves the slot's generation where it was.
#[test]
fn two_tables_of_two_strides_each_take_again_their_own_freed_slot() {
    let mut narrow = SlotMap::<Test, u8, 4, Static>::new();
    let mut wide = SlotMap::<Test, [u64; 3], 4, Static>::new();
    let (Ok(narrow_first), Ok(_)) = (narrow.insert(1), narrow.insert(2)) else {
        panic!("a table of four refused one of two rows");
    };
    let (Ok(wide_first), Ok(wide_second)) = (wide.insert([1; 3]), wide.insert([2; 3])) else {
        panic!("a table of four refused one of two rows");
    };
    let stride = wide.raw().stride();
    assert_ne!(narrow.raw().stride(), stride);
    let first_place = wide.raw().get(wide_first.erase()).expect("a live row");
    let second_place = wide.raw().get(wide_second.erase()).expect("a live row");
    assert_eq!(
        (second_place.as_ptr() as usize) - (first_place.as_ptr() as usize),
        stride,
        "the second row lies one stride of its own table past the first"
    );

    let Some(RawRemoval::Freed(place)) = narrow.raw().remove(narrow_first.erase()) else {
        panic!("a live row that is not pinned is freed");
    };
    // SAFETY: the place of the row whose slot was just freed; taken out once, leaving `None`.
    assert_eq!(
        unsafe { place.cast::<Option<u8>>().as_ptr().replace(None) },
        Some(1)
    );
    let Some(RawRemoval::Freed(place)) = wide.raw().remove(wide_second.erase()) else {
        panic!("a live row that is not pinned is freed");
    };
    assert_eq!(place, second_place);
    // SAFETY: as above.
    assert_eq!(
        unsafe { place.cast::<Option<[u64; 3]>>().as_ptr().replace(None) },
        Some([2; 3])
    );

    let (narrow_again, at) = narrow.raw().take().expect("the freed slot is free");
    assert_eq!(narrow_again.place(), narrow_first.place());
    // SAFETY: the place of the row of the slot just taken, which holds `None`.
    unsafe { at.cast::<Option<u8>>().as_ptr().write(Some(9)) };
    let (wide_again, at) = wide.raw().take().expect("the freed slot is free");
    assert_eq!(wide_again.place(), wide_second.place());
    assert_eq!(at, second_place, "taken again at its own table's stride");
    // SAFETY: as above.
    unsafe { at.cast::<Option<[u64; 3]>>().as_ptr().write(Some([9; 3])) };

    assert!(
        narrow.get(narrow_first).is_none(),
        "a handle kept across the removal"
    );
    assert!(
        wide.get(wide_second).is_none(),
        "a handle kept across the removal"
    );
    assert_eq!(narrow.get(narrow_again.tag::<Test>()), Some(&9));
    assert_eq!(wide.get(wide_again.tag::<Test>()), Some(&[9; 3]));
    assert_eq!(
        wide.get(wide_first),
        Some(&[1; 3]),
        "the other row is untouched"
    );
}

/// The untyped walk hands each live row once, in slot order, at the place the table reads it at,
/// and passes over a retired row and a free slot; its pin is the table's. Turned red by a walk
/// that hands a retired row, or that finds a row at another place than its handle's.
#[test]
fn a_raw_walk_hands_each_live_row_where_its_handle_finds_it() {
    let mut map = Map::<4>::new();
    let (Ok(first), Ok(freed), Ok(retired), Ok(last)) =
        (map.insert(1), map.insert(2), map.insert(3), map.insert(4))
    else {
        panic!("a table of four refused one of four rows");
    };
    assert!(matches!(map.remove(freed), Some(Removal::Taken(2))));
    assert!(map.raw().pin(retired.erase()), "a live row is pinned");
    assert!(matches!(map.remove(retired), Some(Removal::AfterCalls)));
    assert!(!map.raw().pin(freed.erase()), "a freed row is not pinned");

    let raw = map.raw();
    let mut cursor = 0;
    let mut walked = std::vec::Vec::new();
    while let Some((handle, place)) = raw.next_live(&mut cursor) {
        assert_eq!(raw.get(handle), Some(place));
        // SAFETY: the place of a live row of this table, read while it is borrowed.
        walked.push(unsafe { *place.cast::<Option<u32>>().as_ref() });
    }
    assert_eq!(walked, [Some(1), Some(4)]);
    let mut cursor = 0;
    let typed: std::vec::Vec<_> = core::iter::from_fn(|| map.next_from(&mut cursor)).collect();
    assert_eq!(
        typed,
        [(first, &1), (last, &4)],
        "the typed walk is the same walk"
    );
    let mut cursor = 0;
    assert_eq!(map.next_retired_from(&mut cursor), Some((retired, &3)));
    assert_eq!(map.release(retired), Some(3), "its last pin hands it back");
}

/// Rows of a growable table past its first pages are found by their handle where they were put,
/// and stay there as more rows come: the untyped core finds a row through the list of the pages'
/// places. Turned red by a row found in another page than the one it was written in, or a page
/// that moves when one is added.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_growable_tables_rows_are_found_where_they_were_put_past_its_first_page() {
    let mut map = SlotMap::<Test, u32, 2, crate::bounded::Heap>::new();
    // Seven pages of rows of eight bytes: 63 rows fill the first six.
    let count = 70;
    let mut handles = std::vec::Vec::new();
    for value in 0..count {
        handles.push(
            map.insert(value as u32)
                .expect("a growable table takes a row"),
        );
    }
    let first = map.get(handles[0]).map(core::ptr::from_ref);
    for (value, handle) in handles.iter().enumerate() {
        assert_eq!(map.get(*handle), Some(&(value as u32)));
        let place = map.raw().get(handle.erase()).expect("a live row");
        // SAFETY: the place of a live row of this table, read while the table is borrowed.
        let read = unsafe { *place.cast::<Option<u32>>().as_ptr() };
        assert_eq!(
            read,
            Some(value as u32),
            "the untyped core finds the same row"
        );
    }
    assert_eq!(map.iter().count(), count);
    assert_eq!(
        map.get(handles[0]).map(core::ptr::from_ref),
        first,
        "the first row did not move"
    );
    let last = *handles.last().expect("rows were put");
    assert!(matches!(map.remove(last), Some(Removal::Taken(_))));
    assert!(map.get(last).is_none());
}

/// A row's rank and the row at a rank are read off the slots, in the order the table's walk hands
/// its rows: a freed slot and a row removed while pinned hold no rank. Turned red by a rank that
/// counts a slot that holds no live row, or a walk to a rank that skips none.
#[test]
fn a_rows_rank_is_its_place_in_the_tables_walk() {
    let mut map = Map::<5>::new();
    let first = map.insert(10).unwrap();
    let freed = map.insert(20).unwrap();
    let retired = map.insert(30).unwrap();
    let last = map.insert(40).unwrap();
    assert!(matches!(map.remove(freed), Some(Removal::Taken(20))));
    let _pinned = map.pin(retired).unwrap();
    assert!(matches!(map.remove(retired), Some(Removal::AfterCalls)));
    let walked: std::vec::Vec<Handle<Test>> = map.iter().map(|(handle, _)| handle).collect();
    assert_eq!(walked, [first, last]);
    for (rank, handle) in walked.iter().enumerate() {
        assert_eq!(map.rank_of(*handle), Some(rank));
        assert_eq!(map.nth_live(rank).map(|(at, _)| at), Some(*handle));
    }
    assert_eq!(map.nth_live(1).map(|(_, row)| *row), Some(40));
    assert_eq!(map.rank_of(freed), None);
    assert_eq!(map.rank_of(retired), None);
    assert!(map.nth_live(2).is_none());
}

/// A table's slots name a row by its handle's bits with the rank the table's walk gives it, and
/// count a row removed while pinned as the table does. Turned red by a rank read off the bits
/// that is not the typed one, or by slots that count only the live rows.
#[test]
fn the_slots_rank_a_row_by_its_handles_bits_as_the_table_does() {
    let mut map = Map::<4>::new();
    let first = map.insert(1).unwrap();
    let freed = map.insert(2).unwrap();
    let last = map.insert(3).unwrap();
    assert!(matches!(map.remove(freed), Some(Removal::Taken(2))));
    assert_eq!(map.slots().len(), 2);
    assert_eq!(map.slots().rank_of(first.to_bits()), Some(0));
    assert_eq!(map.slots().rank_of(last.to_bits()), Some(1));
    assert_eq!(map.slots().rank_of(freed.to_bits()), None);
    assert_eq!(map.slots().nth_live(0), Some(first.to_bits()));
    assert_eq!(map.slots().nth_live(1), Some(last.to_bits()));
    assert_eq!(map.slots().nth_live(2), None);
    let _pinned = map.pin(last).unwrap();
    assert!(matches!(map.remove(last), Some(Removal::AfterCalls)));
    assert_eq!(map.slots().len(), map.len(), "a retired row keeps its slot");
    assert_eq!(map.slots().len(), 2);
    assert_eq!(map.slots().rank_of(last.to_bits()), None);
    assert_eq!(map.slots().nth_live(1), None);
    assert!(Slots::NONE.is_empty());
    assert_eq!(Slots::NONE.nth_live(0), None);
}

/// A row found once by its entry is read, changed and removed through it, and its handle names
/// nothing after: the one look the entry made still tells a handle kept past its row.
#[test]
fn an_entry_reads_changes_and_removes_the_row_its_handle_names() {
    let mut map = Map::<4>::new();
    let a = map.insert(10).unwrap();
    let b = map.insert(20).unwrap();
    let mut entry = map.entry(a).expect("a live row");
    assert_eq!(entry.get(), Some(&10));
    *entry.get_mut().expect("the row") = 11;
    assert_eq!(entry.get(), Some(&11));
    assert!(matches!(entry.remove(), Some(Removal::Taken(11))));
    assert!(map.get(a).is_none());
    assert!(
        map.entry(a).is_none(),
        "a handle kept past its row finds no entry"
    );
    assert_eq!(map.get(b), Some(&20), "the other row is untouched");
    assert_eq!(map.len(), 1);
}

/// A handle whose slot was freed and taken by a new row names no entry: the new row is at the
/// same place under a new generation.
#[test]
fn a_handle_of_a_reused_slot_finds_no_entry() {
    let mut map = Map::<1>::new();
    let old = map.insert(1).unwrap();
    assert!(map.remove(old).is_some());
    let new = map.insert(2).unwrap();
    assert!(map.entry(old).is_none());
    assert_eq!(
        map.entry(new).and_then(|entry| entry.get().copied()),
        Some(2)
    );
}

/// An entry pinned and then removed retires its row: it leaves every lookup and is handed back by
/// the release of its pin, as a pin taken by the handle is.
#[test]
fn an_entry_pinned_then_removed_waits_for_its_release() {
    let mut map = Map::<2>::new();
    let a = map.insert(7).unwrap();
    let mut entry = map.entry(a).expect("a live row");
    assert!(entry.pin());
    assert!(matches!(entry.remove(), Some(Removal::AfterCalls)));
    assert!(map.get(a).is_none());
    assert!(map.entry(a).is_none());
    assert_eq!(map.release(a), Some(7));
    assert!(map.is_empty());
}

/// A table of the region policy lies in a block of zero bytes with its rows beside it: empty
/// there, it takes no row while its set lends it none, and lent its rows it takes its `N` rows,
/// names each, refuses the next, and gives a freed slot to the next insert. Turned red by a `Core`
/// whose zero bytes are not an empty free list (a `NIL` other than zero, or a link not counted
/// from one), by a table that makes a slot with no rows lent, or by a lend that names one
/// column's rows for the other.
#[test]
fn a_region_table_of_zero_bytes_lent_its_rows_holds_n_rows() {
    let mut map = unlent::<u32, 3>();
    assert!(map.is_empty());
    assert!(map.insert(9).is_err(), "a table lent no rows has no slot");
    assert_eq!((map.slots(), map.capacity()), (0, 0));
    map.lend_rows();
    assert!(
        map.table_mut().vacant_in(SetHandle::default()).is_none(),
        "a table its set lends no handle has no slot"
    );
    assert_eq!(map.slots(), 0);
    assert_eq!(map.capacity(), 3, "its room is its span's");
    let first = map.insert(10).expect("a slot");
    let second = map.insert(11).expect("a slot");
    let third = map.insert(12).expect("a slot");
    assert!(map.insert(13).is_err(), "three rows are all it was lent");
    assert_eq!(map.get(second), Some(&11));
    assert!(map.remove(second).is_some());
    assert_eq!(map.get(second), None);
    let again = map.insert(14).expect("the freed slot");
    assert_eq!(map.get(again), Some(&14));
    assert_eq!((map.get(first), map.get(third)), (Some(&10), Some(&12)));
    assert!(map.insert(15).is_err(), "the freed slot was the only one");
}

/// A table reached before its set's region is opened makes no slot and reads no row, even holding
/// a span: each insert and read stops at its set's handle, which only the open writes, with the
/// span, before it is made a place (`Span::first`). Turned red by a table that makes a slot's place
/// from its span while its handle is none (`SpanCols::first`).
#[test]
fn a_table_reached_before_its_region_opens_stops_at_its_handle() {
    let mut map = unlent::<u32, 4>();
    // A span no open wrote, far past the block: a place made from it is outside it.
    map.table_mut().cols.cols = SpanCols {
        at: u32::MAX - 1,
        room: 4,
        ..SpanCols::default()
    };
    assert_eq!(map.lend().get(), None, "no open wrote the handle");
    assert!(map.insert(9).is_err(), "no slot is made without the handle");
    assert!(map.vacant().is_none());
    assert_eq!((map.slots(), map.len()), (0, 0));
    assert!(map.iter().next().is_none());
}

/// A table keyed by a peer's ids, of all zero bytes, holds no id and takes one.
#[test]
fn a_fixed_id_map_of_zero_bytes_is_empty() {
    use crate::id_map::IdMap;
    // SAFETY: the static policy's id table is `ZeroEmpty`.
    let mut ids: <Static as Storage>::Ids<u32, 2> = unsafe { core::mem::zeroed() };
    assert!(ids.find(7).is_none());
    assert!(matches!(ids.bind(7, 70), Ok(None)));
    assert_eq!(ids.find(7), Some(&70));
    assert_eq!(ids.unbind(7), Some(70));
}

/// The rows a table the contract is read on is made to hold: past the first pages of the growable
/// policy's column, so the clause that a row stays where it was put spans the
/// inserts that make a page there.
const CONTRACT_ROWS: usize = 40;

#[cfg(feature = "alloc")]
const _: () = assert!(
    page_of(
        CONTRACT_ROWS - 1,
        page_shift(core::mem::size_of::<Option<u32>>())
    )
    .0 > 1
);

/// A table made to hold `CONTRACT_ROWS` rows.
type ContractMap<P> = SlotMap<Test, u32, CONTRACT_ROWS, P>;

/// Hold `map`, made empty to hold `CONTRACT_ROWS` rows, to what a table answers whatever its
/// storage policy, the shape a policy gives its rows being the only thing a policy changes
/// (`docs/size/steps/heap-native.md`, section 2.3): its count bounds it and a refusal hands
/// the value back and takes nothing; a row stays where it was put while it stands; a handle names
/// nothing once its row left, before and after its slot is taken again; a row removed while pinned
/// leaves every lookup at once and holds its slot until its last unpin hands it back; a limit
/// lowered under the rows held refuses every insert until enough leave, though slots are free.
///
/// Turned red by a policy's column that moves a row when it grows, by `Core::free` leaving a
/// slot's generation, by `Core::take_free` taking a slot past the limit, or by a retired row that a
/// lookup or a walk still finds or whose slot an insert takes before its last unpin.
fn keeps_the_table_contract(map: &mut impl Table<u32>) {
    assert!(map.is_empty());
    assert_eq!(map.capacity(), CONTRACT_ROWS);

    let first = map.insert(0).expect("a row under the count");
    let first_at: *const u32 = map.get(first).expect("the row just put");
    let mut held = std::vec![first];
    for value in 1..CONTRACT_ROWS {
        let value = u32::try_from(value).expect("a count a u32 holds");
        held.push(map.insert(value).expect("a row under the count"));
    }
    assert!(map.is_full());
    match map.insert(u32::MAX) {
        Err(CapacityFull(back)) => assert_eq!(back, u32::MAX),
        Ok(_) => panic!("a row went in past the count"),
    }
    assert_eq!(map.len(), CONTRACT_ROWS);

    assert!(
        core::ptr::eq(map.get(first).expect("the first row stands"), first_at),
        "a row stays where it was put"
    );
    for (at, handle) in held.iter().enumerate() {
        assert_eq!(map.get(*handle).copied(), u32::try_from(at).ok());
    }

    let gone = held[1];
    assert_eq!(map.remove(gone), Some(Removal::Taken(1)));
    assert_eq!(map.get(gone), None);
    assert!(!map.contains(gone));
    assert!(map.pin(gone).is_none());
    assert_eq!(map.remove(gone), None);
    let again = map.insert(100).expect("the slot the removal freed");
    assert_eq!(again.place(), gone.place());
    assert_ne!(again, gone, "the slot's generation moved");
    assert_eq!(map.get(gone), None);
    assert_eq!(map.get(again), Some(&100));
    assert_eq!(Handle::<Test>::from_bits(again.to_bits()), Some(again));

    let busy = held[2];
    let pin = map.pin(busy).expect("a live row is pinned");
    assert_eq!(map.remove(busy), Some(Removal::AfterCalls));
    assert_eq!(map.get(busy), None);
    assert!(map.handles().into_iter().all(|handle| handle != busy));
    assert_eq!(map.pinned(&pin), Some(&2));
    assert!(map.holds_slot(busy));
    assert_eq!(map.len(), CONTRACT_ROWS);
    assert!(
        map.insert(u32::MAX).is_err(),
        "a retired row holds its slot"
    );
    assert_eq!(map.unpin(pin), Some(2));
    assert!(!map.holds_slot(busy));
    let next = map.insert(200).expect("the slot the last unpin freed");
    assert_eq!(next.place(), busy.place());
    assert_eq!(map.get(busy), None);

    map.limit_to(CONTRACT_ROWS - 2);
    assert_eq!(map.capacity(), CONTRACT_ROWS - 2);
    assert!(map.remove(held[3]).is_some());
    assert!(map.remove(held[4]).is_some());
    assert_eq!(map.len(), CONTRACT_ROWS - 2);
    assert!(
        map.insert(300).is_err(),
        "two slots are free and the lowered limit holds"
    );
    assert!(map.remove(held[5]).is_some());
    assert!(map.insert(300).is_ok(), "one row under the limit");
}

/// The fixed policy keeps the table contract, its rows inline in the table at its build count.
#[test]
fn a_fixed_table_keeps_the_table_contract() {
    keeps_the_table_contract(&mut ContractMap::<Static>::new());
}

/// The region policy keeps the table contract, its rows laid out beside the table in a block of
/// zero bytes and lent it by its set for each call.
#[test]
fn a_region_table_keeps_the_table_contract() {
    keeps_the_table_contract(&mut placed::<u32, CONTRACT_ROWS>());
}

/// A row of a growable table large enough that a full page holds a few of them.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[derive(Debug, PartialEq)]
struct Big([u64; 24]);

#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
impl Big {
    fn of(i: u64) -> Self {
        Self([i; 24])
    }
}

/// A growable table of `Big` rows.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
type BigMap = SlotMap<Test, Big, 2, crate::bounded::Heap>;

/// The rows a full page of a growable table holds, its rows `row` bytes each: the most a power of
/// two counts that fit in one page of memory, 4,096 B, or one.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
const fn rows_of_a_page(row: usize) -> usize {
    let rows = 4096 / row;
    if rows <= 1 {
        1
    } else {
        1 << rows.ilog2()
    }
}

/// The rows a full page of a growable table of `Big` rows holds.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
const BIG_PAGE: usize = rows_of_a_page(core::mem::size_of::<Option<Big>>());

/// The first row of each page of a growable table of `count` rows, full pages of `full` rows: the
/// first page of one row, each after it twice the one before up to a full page, as a walk of the
/// pages in order lays them.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
fn page_starts(full: usize, count: usize) -> std::vec::Vec<usize> {
    let (mut starts, mut first, mut size) = (std::vec::Vec::new(), 0, 1);
    while first < count {
        starts.push(first);
        first += size;
        size = (2 * size).min(full);
    }
    starts
}

/// The first row of the first full page of a growable table of `Big` rows: the rows before it fill
/// the pages that double up to it.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
const BIG_FULL: usize = BIG_PAGE - 1;

/// A growable table reads, finds by address, removes and takes again rows on either side of its
/// pages' edges, in slot order: the edge of the pages that double and the first full page, and of
/// two full pages. Turned red by a row found in the wrong page or at the wrong place in it
/// (`Paged::run_of`), or by an address read back against one page only.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_paged_table_reads_and_changes_rows_across_its_pages() {
    assert_eq!(
        page_starts(BIG_PAGE, 2 * BIG_PAGE)[BIG_PAGE.ilog2() as usize],
        BIG_FULL,
        "CONTROL: the first full page"
    );
    let rows = BIG_FULL + BIG_PAGE + 2;
    let mut map = BigMap::new();
    let handles: std::vec::Vec<_> = (0..rows as u64)
        .map(|i| {
            map.insert(Big::of(i))
                .expect("a growable table takes a row")
        })
        .collect();
    for at in [
        BIG_FULL - 1,
        BIG_FULL,
        BIG_FULL + BIG_PAGE - 1,
        BIG_FULL + BIG_PAGE,
    ] {
        assert_eq!(map.get(handles[at]), Some(&Big::of(at as u64)));
    }
    assert_eq!(map.iter().count(), rows);
    assert!(
        map.iter()
            .zip(0_u64..)
            .all(|((_, row), i)| *row == Big::of(i)),
        "in slot order"
    );
    for at in [1, BIG_FULL + 1, BIG_FULL + BIG_PAGE + 1] {
        let row: *const Big = map.get(handles[at]).expect("a row put");
        assert_eq!(
            map.lend_ref(())
                .row_over(row.cast())
                .map(|(handle, over)| (handle, over as *const Big)),
            Some((handles[at], row))
        );
    }
    assert_eq!(
        map.remove(handles[BIG_FULL]).and_then(Removal::taken),
        Some(Big::of(BIG_FULL as u64))
    );
    assert_eq!(
        map.get(handles[BIG_FULL]),
        None,
        "the removed row's handle names nothing"
    );
    let again = map.insert(Big::of(999)).expect("the slot let go of");
    assert_eq!(map.get(again), Some(&Big::of(999)));
    for at in [BIG_FULL - 1, BIG_FULL + 1] {
        assert_eq!(map.get(handles[at]), Some(&Big::of(at as u64)));
    }
}

/// A growable table whose allocator refuses the page of its next row hands the row back, keeps the
/// rows it holds and makes no slot, and takes the page at the next insert the allocator gives it
/// to. Turned red by a slot counted in the metadata column whose row's page was refused.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_paged_table_refused_a_page_keeps_its_rows_and_takes_it_after() {
    let mut map = BigMap::new();
    for i in 0..BIG_FULL as u64 {
        assert!(
            map.insert(Big::of(i)).is_ok(),
            "a row of the pages before the first full one"
        );
    }
    // The row handed back, or none where it went in with its page refused.
    let handed_back =
        crate::test_heap::refused(|| map.insert(Big::of(77)).err().map(|CapacityFull(back)| back));
    assert_eq!(handed_back, Some(Big::of(77)));
    assert_eq!(map.len(), BIG_FULL);
    assert!(!map.is_full());
    assert!(
        map.iter()
            .zip(0_u64..)
            .all(|((_, row), i)| *row == Big::of(i)),
        "the rows held stand"
    );
    let after = map
        .insert(Big::of(78))
        .expect("a row once its page is given");
    assert_eq!(map.get(after), Some(&Big::of(78)));
    assert_eq!(map.len(), BIG_FULL + 1);
}

/// A growable table's drop drops every row it holds and gives back every byte it took. Turned red
/// by a drop that leaves a page or a list taken, or drops a row twice or not at all.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_paged_table_gives_back_its_pages_and_drops_its_rows() {
    use std::rc::Rc;
    let page = rows_of_a_page(core::mem::size_of::<Option<Rc<()>>>());
    let held = Rc::new(());
    let (counted, weight) = crate::test_heap::weighed(|| {
        let mut map = SlotMap::<Test, Rc<()>, 2, crate::bounded::Heap>::new();
        for _ in 0..=page {
            assert!(
                map.insert(Rc::clone(&held)).is_ok(),
                "a growable table takes a row"
            );
        }
        let counted = Rc::strong_count(&held);
        drop(map);
        counted
    });
    assert!(
        page_starts(page, page + 1).len() > 1,
        "CONTROL: the rows reach several pages"
    );
    assert_eq!(counted, page + 2, "every row put");
    assert_eq!(Rc::strong_count(&held), 1, "every row dropped once");
    assert!(weight.taken > 0, "CONTROL: the pages are the heap's");
    assert_eq!(weight.taken, weight.given_back, "every byte given back");
}

/// A full page holds the most rows a power of two counts that fit in one page of memory, one
/// for a row as large or larger. Turned red by a page past `PAGE_BYTES`, or a shift that is not
/// the most that fits.
#[cfg(feature = "alloc")]
#[test]
fn a_page_holds_the_most_rows_of_a_power_of_two_that_fit() {
    assert_eq!(page_shift(1), 12);
    assert_eq!(page_shift(184), 4, "22 fit, 16 are a power of two");
    assert_eq!(page_shift(32), 7);
    assert_eq!(page_shift(2048), 1);
    assert_eq!(page_shift(4096), 0);
    assert_eq!(
        page_shift(5000),
        0,
        "a row past a page is a page of its own"
    );
    for size in 1..=3 * PAGE_BYTES {
        let fit = PAGE_BYTES / size;
        let most = if fit > 1 { fit.ilog2() } else { 0 };
        assert_eq!(page_shift(size), most, "rows of {size} bytes");
    }
}

/// A paged column's pages double from one row to a full page, and every page after is full: a
/// row's page and its place in it are those a walk of the pages in order finds, for every full
/// page a power of two counts. Turned red by a row read off the wrong page or the wrong place in it
/// (`page_of`), or a page of the wrong size.
#[cfg(feature = "alloc")]
#[test]
fn a_columns_pages_double_from_one_row_to_a_full_page() {
    for shift in 0..=12_u32 {
        let (mut page, mut first, mut size) = (0_usize, 0_usize, 1_usize);
        for at in 0..5_000_usize {
            if at == first + size {
                page += 1;
                first = at;
                size = (2 * size).min(1 << shift);
            }
            assert_eq!(
                page_of(at, shift),
                (page, at - first),
                "row {at}, shift {shift}"
            );
            assert_eq!(page_size(page, shift), size, "page {page}, shift {shift}");
        }
    }
}

/// The growable policy keeps the table contract once a limit holds it to the count, its rows in
/// pages made as they are needed. Turned red by a column of that policy that moves its rows when
/// it grows, or that a limit does not bound.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_growable_table_held_to_a_count_keeps_the_table_contract() {
    let mut map = ContractMap::<crate::bounded::Heap>::new();
    map.limit_to(CONTRACT_ROWS);
    keeps_the_table_contract(&mut map);
}

/// The slot map columns of four `u32` rows a policy keeps.
type U32Columns<P> = <P as crate::bounded::Storage>::SlotColumns<RowCell<(), u32>, 4>;

/// The lent and the region policies keep one slot map column, the span of its slots from its set's
/// handle: naming one policy's for the other compiles only so. A table of either lent no
/// rows finds no row. Turned red (it stops compiling)
/// by a policy that gets a column of its own again, or by a table that reads rows it was not lent.
#[test]
fn a_lent_and_a_region_slot_map_are_one_type() {
    let one: U32Columns<Lent> = <U32Columns<Region> as SlotColumns<RowCell<(), u32>>>::empty();
    assert_eq!(one.slots(), 0);
    let mut fixed = Map::<4>::new();
    let elsewhere = fixed.insert(1).unwrap();
    let lent = SlotMap::<Test, u32, 4, Lent>::new();
    // SAFETY: a table of the region policy is `ZeroEmpty`.
    let region: SlotMap<Test, u32, 4, Region> = unsafe { core::mem::zeroed() };
    for found in [
        lent.lend_ref(SetHandle::default()).get(elsewhere),
        region.lend_ref(SetHandle::default()).get(elsewhere),
    ] {
        assert_eq!(found, None, "a table lent no rows finds none");
    }
}

/// A table lent its rows keeps each slot's metadata beside its row, so the slots a table made are
/// the front of its span and nothing past them is written: the first row's place is past its
/// metadata, the next a slot further, and a table of four that made two slots left the rest of its
/// bytes as they were lent. Turned red by metadata kept in a column of its own, by a slot whose row
/// starts elsewhere, or by a table that writes a slot it did not make.
#[test]
fn a_lent_tables_slots_are_the_front_of_its_span() {
    let mut map = placed::<u64, 4>();
    let first = map.lend().get().expect("lent its rows").cast::<u8>();
    let slot = slot_stride(core::mem::size_of::<Option<u64>>());
    let rows = [map.insert(1).unwrap(), map.insert(2).unwrap()];
    for (at, row) in rows.into_iter().enumerate() {
        let lies: *const u64 = map.get(row).unwrap();
        let from = lies as usize - first.as_ptr() as usize;
        assert!(
            (at * slot + MARK_BYTES..(at + 1) * slot).contains(&from),
            "the row at {at} lies {from} bytes in, slots of {slot}"
        );
    }
    // SAFETY: the bytes of the two slots no call made, inside the rows the fixture was lent, which
    // are zero bytes.
    let rest = unsafe {
        core::slice::from_raw_parts(first.as_ptr().wrapping_add(2 * slot).cast_const(), 2 * slot)
    };
    assert!(rest.iter().all(|byte| *byte == 0), "no slot past them");
}

/// Two tables whose slots lie beside one another, down from the end of their rows, each find their
/// own: a row of each by its handle and by its address, at the place the two slots of its stride
/// have, an address in the other's slot no row of it; a slot given back is taken again where it lay,
/// the longer table goes on past the shorter one's room, and each value is dropped once. Turned red
/// by a place counted up from the first slot, by a stride of one table's own slots, or by an address
/// in the neighbour's slot read as a row.
#[test]
fn two_tables_beside_one_another_each_find_their_own_rows() {
    use crate::bounded::{fold_laid_out, write_laid_out, LaidLine, SlotsLie};
    use std::rc::Rc;
    type Longer = RegionMap<Rc<u32>, 8>;
    type Shorter = RegionMap<[u8; 40], 3>;
    const LONGER: usize = slot_stride(core::mem::size_of::<RowCell<(), Rc<u32>>>());
    const SHORTER: usize = slot_stride(core::mem::size_of::<RowCell<(), [u8; 40]>>());
    let step = Arena::span(LONGER + SHORTER).unwrap();

    let [handle, longer] = Longer::lines();
    let [other, shorter] = Shorter::lines();
    let lines = [
        handle,
        longer.of_slots(SlotsLie::Beside),
        other,
        shorter.of_slots(SlotsLie::Beside),
    ];
    let mut laid = [LaidLine::EMPTY; 4];
    let bytes = fold_laid_out(&lines, &mut laid, true).expect("two small tables");
    assert_eq!(bytes, 8 * step, "as many of each as the longer has");
    let mut memory = std::vec![0_u128; bytes / 16];
    let rows = NonNull::from(&mut *memory).cast::<u8>();
    let (mut one, mut two): (Longer, Shorter) = (unlent(), unlent());
    // SAFETY: the tables are the fixtures' and hold nothing, each written from its own two lines;
    // the memory holds their rows, aligned, and is dropped after them (declared before them).
    unsafe {
        write_laid_out(one.block.cast::<u8>(), &laid[..2], rows);
        write_laid_out(two.block.cast::<u8>(), &laid[2..], rows);
    }
    let value = Rc::new(7);
    let ones = [(); 8].map(|()| one.insert(Rc::clone(&value)).unwrap());
    let twos = [1, 2, 3].map(|byte| two.insert([byte; 40]).unwrap());
    assert!(
        two.insert([4; 40]).is_err(),
        "its own room, not the longer's"
    );
    let lies_one = ones.map(|row| core::ptr::from_ref(one.get(row).unwrap()) as usize);
    let lies_two = twos.map(|row| core::ptr::from_ref(two.get(row).unwrap()) as usize);
    let of_one = one.table().cols.cols.marks(one.lend()).unwrap();
    let of_two = two.table().cols.cols.marks(two.lend()).unwrap();
    for (at, lies_first) in lies_one.into_iter().enumerate() {
        let stride = rows.as_ptr() as usize + (7 - at) * step;
        assert!((stride + MARK_BYTES..stride + LONGER).contains(&lies_first));
        // SAFETY: the tables made a row for each slot of their marks.
        unsafe {
            let cell = LONGER - MARK_BYTES;
            assert_eq!(InSlot.place_over(of_one, lies_first, cell), Some(at));
            let Some(&lies) = lies_two.get(at) else {
                continue;
            };
            let slot = stride + LONGER;
            assert!((slot + MARK_BYTES..slot + SHORTER).contains(&lies));
            let cell = SHORTER - MARK_BYTES;
            assert_eq!(InSlot.place_over(of_two, lies, cell), Some(at));
            assert_eq!(InSlot.place_over(of_two, lies_first, cell), None);
            assert_eq!(InSlot.place_over(of_one, lies, LONGER - MARK_BYTES), None);
        }
    }
    assert!(one.remove(ones[1]).is_some());
    assert_eq!(one.get(ones[1]), None, "its generation moved on");
    let again = one.insert(Rc::clone(&value)).unwrap();
    assert_eq!(again.place(), 1, "the slot given back");
    assert_eq!(twos.map(|row| two.get(row).unwrap()[39]), [1, 2, 3]);
    assert_eq!(Rc::strong_count(&value), 9);
    drop((one, two));
    assert_eq!(Rc::strong_count(&value), 1, "each dropped once");
}

/// A change of the row a handle names finds its slot once, and a walk of a table that made no slot
/// hands nothing and leaves its cursor. Turned red by a change that finds the slot again, or by a
/// walk past the slots made.
#[test]
fn a_change_finds_its_slot_once_and_an_empty_walk_none() {
    let mut map: RegionMap<u32, 2> = placed();
    let mut cursor = 0;
    assert_eq!(map.next_from(&mut cursor), None);
    assert_eq!(cursor, 0, "no slot was passed");
    let row = map.insert(7).expect("room");
    let (looks, pinned) = finds::of(|| map.pin(row));
    assert_eq!(looks, 1, "pin");
    let pinned = pinned.expect("a live row");
    let (looks, removed) = finds::of(|| map.remove(row));
    assert!(matches!(removed, Some(Removal::AfterCalls)));
    assert_eq!(looks, 1, "remove");
    assert!(map.pin(row).is_none(), "a retired row takes no pin");
    let (looks, last) = finds::of(|| map.unpin(pinned));
    assert_eq!(last, Some(7), "the last pin hands the row back");
    assert_eq!(looks, 1, "unpin");
    assert!(map.remove(row).is_none(), "nor is it there again");
}

/// A live row is found by its place and its whole generation in one look, in a table whose set lends
/// it its rows as in one that keeps them: a generation that differs above the half a handle names, a
/// place past the slots made and a row that went name none. The CONTROL is the row's own generation.
/// Turned red by `standing_in_slots` comparing the low half alone or reading a slot's state as any.
#[test]
fn a_row_is_found_by_its_place_and_its_whole_generation() {
    const SEED: u32 = 0xABCD_0007;
    let mut lent: RegionMap<u32, 2> = placed();
    assert!(lent.table_mut().seed_generations(SEED));
    let row = lent.insert(7).expect("room");
    let place = row.place();
    let at = |map: &RegionMap<u32, 2>, place, generation| {
        map.table()
            .standing_in(map.lend(), place, generation)
            .copied()
    };
    let (looks, found) = finds::of(|| at(&lent, place, SEED));
    assert_eq!((looks, found), (1, Some(7)), "CONTROL");
    assert_eq!(at(&lent, place, SEED & 0xFFFF), None, "the low half alone");
    assert_eq!(at(&lent, 1, SEED), None, "a slot not made");
    assert!(lent.remove(row).is_some());
    assert_eq!(at(&lent, place, SEED), None, "a row gone");

    let mut kept: Map<2> = Map::new();
    assert!(kept.seed_generations(SEED));
    let row = kept.insert(9).expect("room");
    let place = row.place();
    let found = |generation| kept.standing_in((), place, generation).copied();
    assert_eq!(found(SEED), Some(9), "CONTROL");
    assert_eq!(found(SEED & 0xFFFF), None, "the low half alone");
}

/// A chain table whose slots lie down from its first finds each at its place, a stride wider than its
/// slot apart, and writes nothing between them. Turned red by a chain table that steps by its own
/// slot, or up from the first.
#[test]
fn a_chain_table_steps_down_among_other_tables_slots() {
    const ROW: usize = 24;
    const SLOT: usize = slot_stride(ROW);
    const STEP: usize = 3 * SLOT;
    let mut memory = std::vec![0_u128; (CHAIN_HEAD_BYTES + 4 * STEP) / 16];
    let head = NonNull::from(&mut *memory).cast::<u8>();
    let rows = head.as_ptr() as usize + CHAIN_HEAD_BYTES;
    // SAFETY: the head and four strides lie one after another in the memory, aligned, and this table
    // alone reaches its head and its slot of each stride.
    let chain = unsafe {
        let first = head.add(CHAIN_HEAD_BYTES + 3 * STEP);
        ChainSlots::over(head, first, -(STEP as i32), 4)
    };
    for at in 0..4_u16 {
        assert_eq!(chain.take(None), Some(at));
        let place = rows + (3 - usize::from(at)) * STEP + MARK_BYTES;
        assert_eq!(chain.links().row(at).as_ptr() as usize, place, "row {at}");
    }
    assert_eq!(chain.take(None), None, "its four rows are all it has");
    let (strides, []) = memory[CHAIN_HEAD_BYTES / 16..].as_chunks::<{ STEP / 16 }>() else {
        panic!("the rows are whole strides");
    };
    let between = strides
        .iter()
        .all(|stride| stride[SLOT / 16..].iter().all(|word| *word == 0));
    assert!(between, "the other tables' slots are theirs");
}

/// The run a chain's owner notes at a row it holds is that row's alone and goes with it: the slot
/// is taken again with none, and its link and the rows beside it are as they were. Turned red by a
/// release that leaves the run in the free slot.
#[test]
fn a_run_noted_at_a_chains_row_goes_with_the_row() {
    const ROW: usize = 8;
    let mut memory = std::vec![0_u128; (CHAIN_HEAD_BYTES + 2 * slot_stride(ROW)) / 16];
    let head = NonNull::from(&mut *memory).cast::<u8>();
    // SAFETY: the head and the two slots lie one after another in the memory, aligned, which this
    // table alone reaches.
    let chain = unsafe {
        let first = head.add(CHAIN_HEAD_BYTES);
        ChainSlots::over(head, first, slot_stride(ROW) as i32, 2)
    };
    let (first, second) = (chain.take(None).unwrap(), chain.take(None).unwrap());
    // Asked anew each time: a slot may have been made since.
    let run = |at| chain.links().run(at);
    chain.links().set_next(first, Some(second));
    assert_eq!(run(first), 0, "taken with none");
    chain.links().set_run(first, 7);
    assert_eq!((run(first), run(second)), (7, 0));
    assert_eq!(
        (chain.links().next(first), chain.links().next(second)),
        (Some(second), None)
    );
    // SAFETY: the row is held, holds no item, and no chain links to it.
    unsafe { chain.release(first, false) };
    assert_eq!(chain.take(None), Some(first), "the one free slot");
    assert_eq!((run(first), chain.links().next(first)), (0, None));
}

/// A chain table that holds no row hands its slots out from the first again, in order, whatever
/// order they were let go of in, and counts the slots it touched once: while it holds one, a slot is
/// taken again after every other free one. Turned red by a table emptied that keeps its free list,
/// or one that forgets the slots it touched.
#[test]
fn an_emptied_chain_table_hands_its_slots_out_from_the_first() {
    const ROW: usize = 8;
    let mut memory = std::vec![0_u128; (CHAIN_HEAD_BYTES + 6 * slot_stride(ROW)) / 16];
    let head = NonNull::from(&mut *memory).cast::<u8>();
    // SAFETY: as above, of six slots.
    let chain = unsafe {
        let first = head.add(CHAIN_HEAD_BYTES);
        ChainSlots::over(head, first, slot_stride(ROW) as i32, 6)
    };
    let take = |rows: u16| {
        (0..rows)
            .map(|_| chain.take(None).expect("a slot"))
            .collect::<std::vec::Vec<_>>()
    };
    let release = |at: u16| {
        // SAFETY: the row is held, holds no item, and no chain links to it.
        unsafe { chain.release(at, false) }
    };
    assert_eq!(take(4), [0, 1, 2, 3]);
    [3, 0, 1].into_iter().for_each(release);
    assert_eq!(take(2), [3, 0], "2 is held: the slot let go of longest ago");
    [2, 3, 0].into_iter().for_each(release);
    let counts = chain.counts();
    assert_eq!((counts.used, counts.peak, counts.untouched), (0, 4, 2));
    assert_eq!(take(3), [0, 1, 2], "emptied: from the first");
    assert_eq!(chain.counts().untouched, 2, "touched before");
    assert_eq!(take(3), [3, 4, 5]);
    assert_eq!((chain.take(None), chain.counts().untouched), (None, 0));
}

/// A chain is lent slots the chains share while it holds fewer of them than the table's weight times
/// what is left, so each chain that asks as much as it can leaves some for the next until the last
/// slot is lent; one given back goes to the chain that holds few, not to the one that holds many,
/// and the room asked about is the slot a take hands out. The CONTROL is a table that states no
/// weight, whose one chain takes every one. Turned red by a take that asks only whether a slot is
/// left (`ChainHead::lends`), or by room told by another rule than the take's.
#[cfg(feature = "peer-row-pools")]
#[test]
fn a_chain_leaves_some_of_the_shared_slots_whatever_it_asks() {
    const ROW: usize = 8;
    const SHARED: usize = 9;
    let mut memory = std::vec![0_u128; (CHAIN_HEAD_BYTES + SHARED * slot_stride(ROW)) / 16];
    let head = NonNull::from(&mut *memory).cast::<u8>();
    let made = || {
        // SAFETY: the head and the slots lie one after another in the memory, aligned, which the
        // table made last alone reaches.
        unsafe {
            let first = head.add(CHAIN_HEAD_BYTES);
            ChainSlots::over(head, first, slot_stride(ROW) as i32, SHARED)
        }
    };
    // Every slot a chain that holds `past` of them is lent, asked for until it is refused.
    let fill = |chain: ChainSlots, mut past: u16| {
        let mut taken = std::vec::Vec::new();
        loop {
            let room = chain.has_room(Some(past));
            let slot = chain.take(Some(past));
            assert_eq!(room, slot.is_some(), "at {past} held");
            let Some(slot) = slot else { return taken };
            taken.push(slot);
            past += 1;
        }
    };
    let unweighed = made();
    assert_eq!(fill(unweighed, 0).len(), SHARED, "CONTROL: every slot");

    let chain = made();
    chain.share(SHARED, 2);
    let many = fill(chain, 0);
    assert_eq!(many.len(), 6, "six held is twice the three left");
    let few = fill(chain, 0);
    assert_eq!(few.len(), 2, "two held is twice the one left");
    assert_eq!(fill(chain, 0).len(), 1, "the last");
    assert!(fill(chain, 0).is_empty(), "none is left");
    // SAFETY: the row is held, holds no item, and no chain links to it.
    unsafe { chain.release(many[0], true) };
    assert!(fill(chain, 5).is_empty(), "the chain that holds five");
    assert_eq!(fill(chain, 0).len(), 1, "one that holds none");
}

/// A table's one-call read (`SlotMap::get_in`) finds what a read through its lend finds, on every
/// policy: a live row of a narrow and of a wide type where it lies, and nothing for a stale handle,
/// for a retired row a pin still holds, or in a table lent no rows. Turned red by
/// `SpanCols::find` reading at a stride other than the table's or finding a retired row, or by the
/// default `SlotColumns::find` answering other than `SlotsRef::get`.
#[test]
fn a_tables_one_call_read_finds_what_its_lend_finds() {
    let mut narrow = placed::<u8, 3>();
    let mut wide = placed::<[u64; 4], 3>();
    let n0 = narrow.insert(1).unwrap();
    let n1 = narrow.insert(2).unwrap();
    let w0 = wide.insert([1; 4]).unwrap();
    let w1 = wide.insert([2; 4]).unwrap();
    assert_eq!((narrow.get_in(n0), narrow.get_in(n1)), (Some(&1), Some(&2)));
    assert_eq!(
        (wide.get_in(w0), wide.get_in(w1)),
        (Some(&[1; 4]), Some(&[2; 4]))
    );
    assert!(
        core::ptr::eq(wide.get_in(w1).unwrap(), wide.get(w1).unwrap()),
        "the row where it lies"
    );

    assert_eq!(narrow.remove(n0), Some(Removal::Taken(1)));
    let again = narrow.insert(3).unwrap();
    assert_eq!(again.place(), n0.place());
    assert_eq!(narrow.get_in(n0), None, "a stale handle names nothing");
    assert_eq!(narrow.get_in(again), Some(&3));

    let pin = wide.pin(w0).unwrap();
    assert_eq!(wide.remove(w0), Some(Removal::AfterCalls));
    assert_eq!(
        wide.get_in(w0),
        None,
        "a retired row is not found by its handle"
    );
    assert_eq!(wide.pinned(&pin), Some(&[1; 4]));
    assert_eq!(wide.unpin(pin), Some([1; 4]));
    assert_eq!(wide.get_in(w1), Some(&[2; 4]));

    let mut fixed = Map::<4>::new();
    let kept = fixed.insert(7).unwrap();
    assert_eq!(fixed.get_in((), kept), Some(&7));
    assert_eq!(fixed.remove(kept), Some(Removal::Taken(7)));
    assert_eq!(fixed.get_in((), kept), None);

    let lent = SlotMap::<Test, u32, 4, Lent>::new();
    // SAFETY: a table of the region policy is `ZeroEmpty`.
    let region: SlotMap<Test, u32, 4, Region> = unsafe { core::mem::zeroed() };
    assert_eq!(
        lent.get_in(SetHandle::default(), kept),
        None,
        "lent no rows, finds none"
    );
    assert_eq!(region.get_in(SetHandle::default(), kept), None);
}

/// A table's one-call walk (`SlotMap::iter_in`, `next_from_in`, `next_retired_from_in`) visits
/// what a walk through its lend visits, in slot order, on every policy: the live rows of a wide
/// type where they lie and not a retired one a pin still holds, which the walk of retired rows
/// visits alone, and nothing in a table lent no rows. A walk that asks each row (`SlotMap::any_in`)
/// asks the same ones, in the same order, up to the one it finds. Turned red by `SpanCols::next` stepping at a
/// stride other than the table's or reading a retired row as live, or by the default
/// `SlotColumns::next` answering other than `SlotsRef::next_from`.
#[test]
fn a_tables_one_call_walk_visits_what_its_lend_visits() {
    let mut wide = placed::<[u64; 4], 4>();
    let w0 = wide.insert([1; 4]).unwrap();
    let w1 = wide.insert([2; 4]).unwrap();
    let w2 = wide.insert([3; 4]).unwrap();
    let pin = wide.pin(w1).unwrap();
    assert_eq!(wide.remove(w1), Some(Removal::AfterCalls));

    let walked: std::vec::Vec<(Handle<Test>, [u64; 4])> =
        wide.iter_in().map(|(h, row)| (h, *row)).collect();
    let lent: std::vec::Vec<(Handle<Test>, [u64; 4])> =
        wide.read().iter().map(|(h, row)| (h, *row)).collect();
    assert_eq!(walked, lent, "the walk its lend makes");
    assert_eq!(walked, [(w0, [1; 4]), (w2, [3; 4])]);
    assert!(
        core::ptr::eq(wide.iter_in().nth(1).unwrap().1, wide.get(w2).unwrap()),
        "the row where it lies"
    );
    let mut cursor = 0;
    assert_eq!(
        wide.next_retired_from_in(&mut cursor)
            .map(|(h, row)| (h, *row)),
        Some((w1, [2; 4])),
        "the retired row, to the walk of retired rows alone"
    );
    assert_eq!(wide.next_retired_from_in(&mut cursor), None);
    assert_eq!(wide.unpin(pin), Some([2; 4]));
    assert_eq!(wide.iter_in().count(), 2);

    let asked = |until: u64| {
        let mut rows = std::vec::Vec::new();
        let found = wide.table().any_in(wide.lend(), |row| {
            rows.push(row[0]);
            row[0] == until
        });
        (found, rows)
    };
    assert_eq!(asked(1), (true, std::vec![1]), "no row past the one found");
    assert_eq!(
        asked(2),
        (false, std::vec![1, 3]),
        "a freed row is asked nothing"
    );

    let mut fixed = Map::<4>::new();
    let a = fixed.insert(7).unwrap();
    let b = fixed.insert(8).unwrap();
    let mut cursor = 0;
    assert_eq!(fixed.next_from_in((), &mut cursor), Some((a, &7)));
    assert_eq!(fixed.next_from_in((), &mut cursor), Some((b, &8)));
    assert_eq!(fixed.next_from_in((), &mut cursor), None);
    assert_eq!(
        fixed.iter_in(()).collect::<std::vec::Vec<_>>(),
        fixed.iter().collect::<std::vec::Vec<_>>()
    );

    let lent = SlotMap::<Test, u32, 4, Lent>::new();
    assert_eq!(
        lent.iter_in(SetHandle::default()).count(),
        0,
        "lent no rows, walks none"
    );
    assert!(!lent.any_in(SetHandle::default(), |_| true));
    // SAFETY: a table of the region policy is `ZeroEmpty`.
    let region: SlotMap<Test, u32, 4, Region> = unsafe { core::mem::zeroed() };
    assert_eq!(region.iter_in(SetHandle::default()).count(), 0);
}

/// A table's one-call change (`SlotMap::get_mut_in`) reaches the row a change through its lend
/// reaches, on every policy: a live row of a narrow and of a wide type, changed where it lies and
/// read back by the lend, its neighbour untouched, and nothing for a stale handle, for a retired
/// row a pin still holds, or in a table lent no rows. Turned red by `SlotColumns::find_mut`
/// reaching a row at a stride other than the table's, or finding a retired row.
#[test]
fn a_tables_one_call_change_reaches_what_its_lend_reaches() {
    let mut narrow = placed::<u8, 3>();
    let mut wide = placed::<[u64; 4], 3>();
    let n0 = narrow.insert(1).unwrap();
    let n1 = narrow.insert(2).unwrap();
    let w0 = wide.insert([1; 4]).unwrap();
    let w1 = wide.insert([2; 4]).unwrap();
    *narrow.get_mut_in(n1).unwrap() = 7;
    *wide.get_mut_in(w1).unwrap() = [5, 6, 7, 8];
    assert_eq!((narrow.get(n0), narrow.get(n1)), (Some(&1), Some(&7)));
    assert_eq!(
        (wide.get(w0), wide.get(w1)),
        (Some(&[1; 4]), Some(&[5, 6, 7, 8]))
    );

    assert_eq!(narrow.remove(n0), Some(Removal::Taken(1)));
    let again = narrow.insert(3).unwrap();
    assert_eq!(again.place(), n0.place());
    assert!(
        narrow.get_mut_in(n0).is_none(),
        "a stale handle names nothing"
    );
    *narrow.get_mut_in(again).unwrap() = 4;
    assert_eq!(narrow.get(again), Some(&4));

    let pin = wide.pin(w0).unwrap();
    assert_eq!(wide.remove(w0), Some(Removal::AfterCalls));
    assert!(
        wide.get_mut_in(w0).is_none(),
        "a retired row is not reached by its handle"
    );
    assert_eq!(wide.unpin(pin), Some([1; 4]));

    let mut fixed = Map::<4>::new();
    let kept = fixed.insert(7).unwrap();
    *fixed.get_mut_in((), kept).unwrap() = 8;
    assert_eq!(fixed.get(kept), Some(&8));
    assert_eq!(fixed.remove(kept), Some(Removal::Taken(8)));
    assert!(fixed.get_mut_in((), kept).is_none());

    let mut lent = SlotMap::<Test, u32, 4, Lent>::new();
    // SAFETY: a table of the region policy is `ZeroEmpty`.
    let mut region: SlotMap<Test, u32, 4, Region> = unsafe { core::mem::zeroed() };
    assert!(lent.get_mut_in(SetHandle::default(), kept).is_none());
    assert!(region.get_mut_in(SetHandle::default(), kept).is_none());
}

/// The bytes of a table's columns whose rows a set lends: where the first slot lies, the step
/// to the next, the room and the count of slots, with no pointer to the rows and no bound. A build
/// whose open may leave rows to commit later keeps beside them how far the rows are committed
/// ([`LateRows`]), which the region's and the lent policy's columns hold alike, being the one type.
const SPAN_COLUMNS_BYTES: usize = {
    let spans = 4 + 4 + 2 + 2;
    #[cfg(wz_rows_late)]
    let spans = usize::next_multiple_of(spans, core::mem::align_of::<LateRows>())
        + core::mem::size_of::<LateRows>();
    spans
};

/// A slot map whose set lends it its rows holds no pointer to them: lent the handle of another
/// block laid out as its own, the same table finds its slots there, the rows that lie there and
/// the metadata that says which of them its handles still name. The lent policy's columns are
/// the region's, by type. Turned red if a pointer to the rows or to the metadata returns to the
/// columns (`SpanCols`), which would go on answering from the block the table was first lent.
#[test]
fn a_lent_slot_map_holds_offsets_not_a_pointer() {
    let _one_type: fn(U32Columns<Lent>) -> U32Columns<Region> = |columns| columns;

    let mut own = placed::<u32, 4>();
    let mut other = placed::<u32, 4>();
    let first = own.insert(10).unwrap();
    let second = own.insert(11).unwrap();
    assert_eq!(
        (other.insert(20).unwrap(), other.insert(21).unwrap()),
        (first, second),
        "CONTROL: the same handles name a row of each block"
    );
    assert_eq!(other.remove(second), Some(Removal::Taken(21)));
    let renewed = other.insert(22).unwrap();
    assert_eq!(renewed.place(), second.place());

    let table = own.table();
    assert_eq!(
        (
            table.get_in(own.lend(), first),
            table.get_in(own.lend(), second)
        ),
        (Some(&10), Some(&11)),
        "CONTROL: the table's own block"
    );
    let there = other.lend();
    assert_eq!(
        table.get_in(there, first),
        Some(&20),
        "the other block's row"
    );
    assert_eq!(
        (table.get_in(there, second), table.get_in(there, renewed)),
        (None, Some(&22)),
        "a handle is judged by the other block's metadata"
    );
}

/// The columns a set lends take no more than where their slots lie, how many they are and, where
/// an open leaves rows to commit later, how far they are committed ([`SPAN_COLUMNS_BYTES`]). Turned red by a field
/// added to them, a bound among them. That none of these is a pointer is
/// `a_lent_slot_map_holds_offsets_not_a_pointer`'s to say: a span is as large as a pointer.
#[test]
fn a_lent_slot_maps_columns_are_a_span_and_a_count() {
    assert_eq!(core::mem::size_of::<U32Columns<Lent>>(), SPAN_COLUMNS_BYTES);
}

/// A lookup of a table whose rows lie apart finds its row through the one body every such table
/// shares, by the row's stride: rows of a narrow and of a wide type read back and change where they lie, a stale
/// handle and a retired row find nothing, and a pinned row is found by its pin while retired.
/// Turned red by a lookup (`SlotsRef::get`) reading the rows at a stride other than the table's, by its
/// finding a row whose generation moved, or by its finding a retired row for a lookup by handle.
#[test]
fn a_placed_tables_lookup_finds_its_rows_by_their_stride() {
    let mut narrow = placed::<u8, 3>();
    let mut wide = placed::<[u64; 4], 3>();
    let n0 = narrow.insert(1).unwrap();
    let n1 = narrow.insert(2).unwrap();
    let n2 = narrow.insert(3).unwrap();
    let w0 = wide.insert([1; 4]).unwrap();
    let w1 = wide.insert([2; 4]).unwrap();
    assert_eq!(
        (narrow.get(n0), narrow.get(n1), narrow.get(n2)),
        (Some(&1), Some(&2), Some(&3))
    );
    assert_eq!((wide.get(w0), wide.get(w1)), (Some(&[1; 4]), Some(&[2; 4])));

    *wide.get_mut(w1).unwrap() = [5, 6, 7, 8];
    *narrow.get_mut(n2).unwrap() = 9;
    assert_eq!(wide.get(w1), Some(&[5, 6, 7, 8]));
    assert_eq!(wide.get(w0), Some(&[1; 4]), "its neighbour is unchanged");
    assert_eq!((narrow.get(n1), narrow.get(n2)), (Some(&2), Some(&9)));

    assert_eq!(narrow.remove(n0), Some(Removal::Taken(1)));
    assert_eq!(narrow.get(n0), None);
    assert!(narrow.get_mut(n0).is_none());
    let again = narrow.insert(4).unwrap();
    assert_eq!(again.place(), n0.place());
    assert_eq!(narrow.get(n0), None, "a stale handle names nothing");
    assert_eq!(narrow.get(again), Some(&4));

    let pin = wide.pin(w0).unwrap();
    assert_eq!(wide.remove(w0), Some(Removal::AfterCalls));
    assert_eq!(wide.get(w0), None);
    assert!(wide.get_mut(w0).is_none());
    assert_eq!(wide.pinned(&pin), Some(&[1; 4]));
    assert_eq!(wide.unpin(pin), Some([1; 4]));
    assert_eq!(wide.get(w1), Some(&[5, 6, 7, 8]));
}

/// An insert into a table whose rows lie apart takes its slot through the one body every such
/// table shares: a freed slot before a new one, a new one added at the rows' stride while the rows
/// placed last, and none past them or past the limit; a slot taken and dropped unwritten is the next one taken.
/// `is_full` answers what the next insert does at each step. Turned red by `take_span_slot`
/// adding a slot while one is free, adding one past the rows placed or the limit, or by
/// `SlotMap::is_full` answering other than the insert after it.
#[test]
fn a_placed_tables_insert_takes_a_freed_slot_before_it_adds_one() {
    let mut map = placed::<[u64; 4], 3>();
    assert!(!map.is_full());
    let a = map.insert([1; 4]).unwrap();
    let b = map.insert([2; 4]).unwrap();
    assert_eq!(map.slots(), 2, "a slot is added only when none is free");
    assert_eq!(map.remove(a), Some(Removal::Taken([1; 4])));
    let c = map.insert([3; 4]).unwrap();
    assert_eq!(c.place(), a.place(), "the freed slot is taken first");
    assert_eq!(map.slots(), 2);

    let vacant = map.vacant().expect("a third slot is added");
    assert_eq!(vacant.raw.handle.place(), 2);
    drop(vacant);
    assert!(!map.is_full(), "a slot dropped unwritten is free again");
    let d = map.insert([4; 4]).unwrap();
    assert_eq!(d.place(), 2, "the slot dropped unwritten is taken next");
    assert_eq!(map.slots(), 3);
    assert!(map.is_full());
    assert!(map.vacant().is_none(), "no slot past the rows placed");
    assert!(map.insert([5; 4]).is_err());
    assert_eq!(
        (map.get(b), map.get(c), map.get(d)),
        (Some(&[2; 4]), Some(&[3; 4]), Some(&[4; 4]))
    );

    map.limit_to(2);
    assert!(map.remove(d).is_some());
    assert!(map.is_full(), "a slot is free and the limit holds");
    assert!(map.insert([6; 4]).is_err());
    assert!(map.remove(c).is_some());
    assert!(!map.is_full());
    assert_eq!(
        map.insert([7; 4]).ok().map(|again| again.place()),
        Some(d.place()),
        "the slot freed first is taken first"
    );
}

/// A walk of a table whose rows lie apart steps through the one body every such table shares, by
/// the rows' stride: the live walk finds each live row once in slot order and passes a removed and a retired
/// one, the retired walk finds the retired row alone, and either walk ends with its cursor past the
/// last slot. Turned red by `SlotsRef::next_from` reading the rows at a stride other than the table's,
/// handing a slot of another state, or not moving the cursor past the slot it hands.
#[test]
fn a_placed_tables_walk_steps_by_its_rows_stride() {
    let mut map = placed::<[u64; 4], 4>();
    let a = map.insert([1; 4]).unwrap();
    let b = map.insert([2; 4]).unwrap();
    let c = map.insert([3; 4]).unwrap();
    let d = map.insert([4; 4]).unwrap();
    assert!(map.remove(b).is_some());
    let pin = map.pin(c).unwrap();
    assert_eq!(map.remove(c), Some(Removal::AfterCalls));

    let mut cursor = 0;
    let mut live = std::vec::Vec::new();
    while let Some((handle, row)) = map.next_from(&mut cursor) {
        live.push((handle, *row));
    }
    assert_eq!(live, std::vec![(a, [1; 4]), (d, [4; 4])]);
    assert_eq!(cursor, 4, "the walk ends past the last slot");

    let mut cursor = 0;
    assert_eq!(map.next_retired_from(&mut cursor), Some((c, &[3; 4])));
    assert_eq!(cursor, 3);
    assert_eq!(map.next_retired_from(&mut cursor), None);
    assert_eq!(map.unpin(pin), Some([3; 4]));
    assert_eq!(
        map.next_retired_from(&mut 0),
        None,
        "given back, it is gone"
    );
}

/// An entry of a table whose rows lie apart keeps the place of its row that the one lookup of
/// every such table found, and reads, changes, takes and drops the row there: the neighbour of a wide row is
/// untouched, a removal hands the row back and frees its slot, a pinned row removed waits for its
/// release, and a discard drops the row where it lies. Turned red by an entry that keeps another
/// row's place than its handle's, or that takes the row out of a slot still pinned.
#[test]
fn a_placed_tables_entry_works_on_the_place_its_look_found() {
    let mut map = placed::<[u64; 4], 3>();
    let a = map.insert([1; 4]).unwrap();
    let b = map.insert([2; 4]).unwrap();
    let c = map.insert([3; 4]).unwrap();

    let mut entry = map.entry(b).expect("a live row");
    assert_eq!(entry.get(), Some(&[2; 4]));
    *entry.get_mut().expect("the row") = [5, 6, 7, 8];
    assert_eq!(entry.get(), Some(&[5, 6, 7, 8]));
    assert_eq!(entry.remove(), Some(Removal::Taken([5, 6, 7, 8])));
    assert!(map.entry(b).is_none(), "a removed row has no entry");
    assert_eq!((map.get(a), map.get(c)), (Some(&[1; 4]), Some(&[3; 4])));

    let mut pinned = map.entry(a).expect("a live row");
    assert!(pinned.pin());
    assert_eq!(pinned.remove(), Some(Removal::AfterCalls));
    assert_eq!(map.get(a), None);
    assert!(map.holds_slot(a), "a pinned row keeps its slot");
    assert_eq!(map.release(a), Some([1; 4]));

    assert_eq!(
        map.entry(c).expect("a live row").discard(),
        Some(Discarded::Now)
    );
    assert!(map.is_empty());
}

/// A row is found again from an address inside it, by the place its column keeps it at: a fixed
/// table by its base and stride, a growable one by the page the address lies in, past its first
/// page too. An address in a row that went, or in no row, finds nothing. Turned red by a place
/// read with another stride or base, or a page's rows counted from the column's first.
#[test]
fn a_row_is_found_from_an_address_inside_it() {
    let mut map = Map::<4>::new();
    let a = map.insert(10).unwrap();
    let b = map.insert(20).unwrap();
    let at = |map: &Map<4>, handle| core::ptr::from_ref(map.get(handle).unwrap()).cast::<u8>();
    let (in_a, in_b) = (at(&map, a), at(&map, b));
    assert_eq!(map.handle_over(in_a), Some(a));
    assert_eq!(map.handle_over(in_b), Some(b));
    assert_eq!(map.handle_over(core::ptr::null()), None, "no row there");
    assert!(map.remove(a).is_some());
    assert_eq!(
        map.handle_over(in_a),
        None,
        "a row that went is found no more"
    );
}

/// A row retired while pinned is given back from an address inside it, as the end of the call that
/// kept only where the row lies gives it back: the row comes back at its last pin, and the slot is
/// free. A live row, an address in no row and a row given back already are released by nothing,
/// the table left as it was. The CONTROL is the live row beside it, still standing. Turned red by a
/// release that reads a live slot as retired, or a place read with another stride or base.
#[test]
fn a_retired_row_is_given_back_from_an_address_inside_it() {
    let mut map = Map::<4>::new();
    let live = map.insert(10).unwrap();
    let gone = map.insert(20).unwrap();
    let at = |map: &Map<4>, handle| core::ptr::from_ref(map.get(handle).unwrap()).cast::<u8>();
    let (in_live, in_gone) = (at(&map, live), at(&map, gone));
    let pin = map.pin(gone).unwrap();
    assert_eq!(map.remove(gone), Some(Removal::AfterCalls));
    assert_eq!(
        map.release_over(in_live),
        None,
        "a live row is no one's to release"
    );
    assert_eq!(map.release_over(core::ptr::null()), None, "no row there");
    assert!(
        map.holds_slot(gone),
        "the retired row keeps its slot until then"
    );
    assert_eq!(
        map.release_over(in_gone),
        Some(20),
        "its last pin given back by its place"
    );
    assert!(!map.holds_slot(gone), "its slot is free");
    assert_eq!(map.release_over(in_gone), None, "given back once");
    assert_eq!(map.get(live), Some(&10), "CONTROL: the live row stands");
    assert_eq!(map.len(), 1);
    // The pin the row was retired under was given back by its place: nothing is left to unpin.
    assert_eq!(map.unpin(pin), None);
}

/// See [`a_row_is_found_from_an_address_inside_it`], for a growable table of several pages.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_row_of_a_growable_table_is_found_from_an_address_inside_it() {
    // Six pages of rows of eight bytes, the last holding three.
    let rows = 34;
    let mut map = SlotMap::<Test, u32, 2, crate::bounded::Heap>::new();
    map.limit_to(rows);
    let handles: std::vec::Vec<Handle<Test>> = (0..rows)
        .map(|value| map.insert(value as u32).unwrap())
        .collect();
    for handle in &handles {
        let at = core::ptr::from_ref(map.get(*handle).unwrap()).cast::<u8>();
        assert_eq!(map.handle_over(at), Some(*handle));
    }
}

/// A growable table's column takes its pages as `page_of` lays them out: one row in the
/// first, twice the rows of the one before in each after it, up to a full page of memory, which
/// every page after holds; a page is taken when the first row that lies in it is made room for,
/// and nothing for a row whose page stands. A page the allocator refuses is not listed, and the
/// row it was for is handed back. Turned red by a growable column of pages of one size, a page
/// taken for a row whose page stands, or a row written where a refused page would have been.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_growable_columns_pages_double_from_one_row_to_a_full_page() {
    let row = core::mem::size_of::<u64>();
    let full = rows_of_a_page(row);
    let count = 3 * full - 1;
    let starts = page_starts(full, count + 1);
    let mut column = Chunked::<u64>::empty();
    // The list of the pages grown before the rows are weighed: only the pages are.
    column.pages.reserve(starts.len());
    let mut sizes = std::vec::Vec::new();
    for at in 0..count {
        let (made, weight) = crate::test_heap::weighed(|| column.room_for_one());
        assert!(made, "the allocator gives row {at} its room");
        if starts.contains(&at) {
            sizes.push(weight.taken / row);
        } else {
            assert_eq!(weight.taken, 0, "row {at} lies in a page that stands");
        }
        assert!(column.push(at as u64).is_ok());
    }
    let doubling: std::vec::Vec<usize> =
        (0..sizes.len()).map(|page| (1 << page).min(full)).collect();
    assert_eq!(
        sizes, doubling,
        "the pages double from one row to a full page"
    );
    assert_eq!(
        sizes.last(),
        Some(&full),
        "CONTROL: the rows reach full pages"
    );
    for at in 0..count {
        let place = column.place(at).expect("a row put");
        // SAFETY: a row put, read while the column is borrowed.
        assert_eq!(unsafe { *place.as_ptr() }, at as u64);
    }

    assert!(
        starts.contains(&count),
        "CONTROL: the row after the last is the first of a page"
    );
    let pages = column.pages.len();
    let refused = crate::test_heap::refused(|| column.room_for_one());
    assert!(!refused, "a page the allocator refuses is no room");
    assert_eq!(column.pages.len(), pages, "and is not listed");
    assert!(matches!(column.push(7), Err(CapacityFull(7))));
    assert!(column.room_for_one(), "the page once the allocator gives");
    assert!(column.push(7).is_ok());
}

/// A row read where it lies through one lend stays valid, and where it was, while later lends of
/// its set change the table: the rows lie apart from the table (invariant R, a), each lend reaches
/// them through the block's pointer and never through the table (b), and no insert or removal
/// moves a row (c). Run by the interpreter under each borrow model. Turned red by rows reached
/// through a reference to the table, or by a row moved by a later insert or removal.
#[test]
fn a_lent_row_read_in_place_stands_while_later_lends_change_the_table() {
    let mut map = placed::<[u64; 2], 4>();
    let a = map.insert([1, 2]).expect("a row lent");
    let row: *const [u64; 2] = map.get(a).expect("the row just put");
    let b = map.insert([3, 4]).expect("a row lent");
    assert!(map.remove(b).is_some());
    let c = map.insert([5, 6]).expect("the slot the removal freed");
    *map.get_mut(c).expect("the row just put") = [7, 8];
    map.limit_to(2);
    // SAFETY: the row of `a`, which stands, written by no lend since it was read.
    assert_eq!(unsafe { *row }, [1, 2], "the row read in place stands");
    assert!(
        core::ptr::eq(map.get(a).expect("the row stands"), row),
        "the row never moved"
    );
    assert_eq!(map.get(c), Some(&[7, 8]));
}

/// A table's columns of the region policy hold their span, not a pointer nor their bound: a span
/// and a count of slots, whatever the rows' type and bound. Turned red by columns that keep
/// a pointer to their rows, or the build's bound, in their bytes.
#[test]
fn a_set_column_holds_its_span_not_a_pointer() {
    assert_eq!(
        core::mem::size_of::<SpanSlots<u64, 8>>(),
        SPAN_COLUMNS_BYTES
    );
    assert_eq!(
        core::mem::size_of::<SpanSlots<[u8; 3], 1000>>(),
        SPAN_COLUMNS_BYTES
    );
}

/// The tests of a table whose rows past a guaranteed count are committed as it first reaches them.
#[cfg(feature = "commit-rows")]
mod late {
    use super::*;
    use crate::bounded::{
        commit_laid_out, fold_laid_out, late_room, write_laid_out, LaidLine, ARENA_ALIGN,
    };
    use wz_heap::late_commit::recorded::{door, refuse_after, taken, Block};
    use wz_heap::late_commit::{LateBlock, LateRef, OpenCommit, CHUNK, PAGE};

    /// A row of 1 KiB with its `Option`'s tag.
    type Row = [u8; 1023];
    /// 200 rows of them.
    type Rows = RegionMap<Row, 200>;
    /// The bytes of a slot, its metadata and its row, and of all of them: 50 pages and a part.
    const SLOT: usize = 8 + 1024;
    const BYTES: usize = 200 * SLOT;

    /// A table over `block`, its first `kept` rows committed and the rest waiting in `account`.
    fn opened(block: &Block, account: &LateBlock, kept: usize) -> Option<Rows> {
        let map = unlent::<Row, 200>();
        let base = map.block.cast::<u8>();
        let mut laid = [LaidLine::EMPTY; 2];
        assert_eq!(fold_laid_out(&Rows::lines(), &mut laid, false), Ok(BYTES));
        assert_eq!(late_room(&laid), 200, "the slots may wait");
        // SAFETY: the table is the fixture's and holds nothing; the block holds its rows, and both
        // it and the account are dropped after the table (the callers').
        unsafe {
            write_laid_out(base, &laid, block.0);
            let account = LateRef::new(NonNull::from(account));
            let mut walk = OpenCommit::new(block.0, 0, account);
            let kept = commit_laid_out(base, &laid, 0, kept, &mut walk);
            (kept && walk.finish(BYTES)).then_some(map)
        }
    }

    /// An open commits the guaranteed rows and the page the column ends in, and no
    /// page between; a table that fills asks for a chunk where it first adds a slot past them, and
    /// a slot that was given back and is taken again asks for nothing. Turned red by a slot added
    /// before its row is committed, by a commit for a slot taken from the free list, or by an open
    /// that commits the waiting rows.
    #[test]
    fn a_table_commits_a_chunk_at_its_first_slot_past_the_guaranteed_rows() {
        let block = Block::of(BYTES.div_ceil(PAGE));
        let account = LateBlock::new(door);
        let mut map = opened(&block, &account, 4).expect("the door answers");
        assert_eq!(
            taken(),
            [(0, 2 * PAGE), (50 * PAGE, BYTES - 50 * PAGE)],
            "four rows end in the second page"
        );
        assert_eq!(account.waiting(), 48 * PAGE);
        let held = 2 * PAGE / SLOT;
        let mut first = None;
        for at in 0..held {
            first = first.or(map.insert([at as u8; 1023]).ok());
        }
        assert_eq!((map.slots(), taken()), (held, std::vec![]));
        assert!(map.insert([9; 1023]).is_ok());
        assert_eq!(taken(), [(2 * PAGE, CHUNK)]);
        assert_eq!(account.waiting(), 48 * PAGE - CHUNK);
        assert!(map.remove(first.expect("a row put")).is_some());
        assert!(map.insert([8; 1023]).is_ok(), "the slot given back");
        assert_eq!((map.slots(), taken()), (held + 1, std::vec![]));
        while map.insert([7; 1023]).is_ok() {}
        assert_eq!(map.len(), 200, "every row is taken in the end");
        assert_eq!(account.waiting(), 0);
        drop(map);
    }

    /// A slot whose row's pages the system refuses is not added, by each of the two ways a table
    /// adds one: the call is refused as by a full table, nothing of the table or the account moves,
    /// and the next call that the system answers takes the row. Turned red by a way that skips the
    /// commit, or that counts a slot before it.
    #[test]
    fn a_refused_commit_refuses_the_slot_and_changes_nothing() {
        let block = Block::of(BYTES.div_ceil(PAGE));
        let account = LateBlock::new(door);
        let mut map = opened(&block, &account, 4).expect("the door answers");
        while taken().len() != 1 {
            map.insert([1; 1023]).expect("the table has room");
        }
        let (slots, waiting) = (map.slots(), account.waiting());
        // Fill the chunk, so the next slot lies past it.
        let held = (2 * PAGE + CHUNK) / SLOT;
        for _ in slots..held {
            map.insert([2; 1023]).expect("the table has room");
        }
        assert_eq!((account.waiting(), taken()), (waiting, std::vec![]));
        for way in 0..2 {
            refuse_after(Some(0));
            let refused = match way {
                0 => map.insert([3; 1023]).is_err(),
                _ => map.vacant().is_none(),
            };
            assert!(refused, "way {way} is refused");
            assert_eq!((map.slots(), map.len()), (held, held), "way {way}");
            assert_eq!((account.waiting(), taken()), (waiting, std::vec![]));
        }
        assert!(map.insert([4; 1023]).is_ok(), "the system answers again");
        assert_eq!(account.waiting(), waiting - CHUNK);
        drop(map);
    }

    /// A table whose slots lie down in a run of their own commits its own chunks, and none for the
    /// tables beside one another past it, whose chunks it asks nothing of. Turned red by an open that
    /// takes its run for the shared one, or by a table that asks by the shared count.
    #[test]
    fn a_table_that_lies_down_commits_chunks_of_its_own() {
        // The stride of the slots beside one another is on an arena's alignment.
        const WHOLE: usize = BYTES + 200 * SLOT.next_multiple_of(ARENA_ALIGN);
        let block = Block::of(WHOLE.div_ceil(PAGE));
        let account = LateBlock::new(door);
        let (mut alone, mut among): (Rows, Rows) = (unlent(), unlent());
        let mut lines = [Rows::lines(), Rows::lines()].concat();
        lines[1] = lines[1].of_slots(crate::bounded::SlotsLie::Down);
        lines[3] = lines[3].of_slots(crate::bounded::SlotsLie::Beside);
        let mut laid = [LaidLine::EMPTY; 4];
        assert_eq!(fold_laid_out(&lines, &mut laid, true), Ok(WHOLE));
        let bases = [alone.block.cast::<u8>(), among.block.cast::<u8>()];
        // SAFETY: the tables are the fixtures' and hold nothing, each written from its own lines and
        // then walked as one set, of offsets from the lower; the block holds their rows, and both it
        // and the account are dropped after them.
        let committed = unsafe {
            for (at, base) in bases.into_iter().enumerate() {
                write_laid_out(base, &laid[2 * at..2 * at + 2], block.0);
            }
            let (low, high) = if bases[0] < bases[1] { (0, 1) } else { (1, 0) };
            let apart = bases[high].as_ptr() as usize - bases[low].as_ptr() as usize;
            for line in &mut laid[2 * high..2 * high + 2] {
                line.move_seq(apart);
            }
            let account = LateRef::new(NonNull::from(&account));
            let mut walk = OpenCommit::new(block.0, 0, account);
            commit_laid_out(bases[low], &laid, 0, 4, &mut walk) && walk.finish(WHOLE)
        };
        assert!(committed, "the door answers");
        taken();
        let waited = account.waiting();
        assert!(alone.insert([1; 1023]).is_ok() && among.insert([1; 1023]).is_ok());
        assert_eq!(taken(), std::vec![], "the guaranteed rows");
        let mut asked = taken();
        while asked.is_empty() {
            assert!(alone.insert([2; 1023]).is_ok());
            asked = taken();
        }
        let [(at, bytes)] = asked[..] else {
            panic!("one chunk: {asked:?}");
        };
        assert!(at + bytes < BYTES, "in the table's own run");
        assert_eq!((bytes, account.waiting()), (CHUNK, waited - CHUNK));
        while asked.is_empty() || asked[0].0 < BYTES {
            assert!(among.insert([2; 1023]).is_ok());
            asked = taken();
        }
        assert_eq!(asked.len(), 1, "the other's chunk is still to ask for");
        while alone.insert([7; 1023]).is_ok() {}
        while among.insert([7; 1023]).is_ok() {}
        assert_eq!((alone.len(), among.len(), account.waiting()), (200, 200, 0));
        drop((alone, among));
    }

    /// Two tables whose slots lie beside one another grow into the same pages: the open commits the
    /// strides next to their end and what lies before the first, a slot of either past those asks for
    /// the chunk under them, and the other's slot in that chunk asks for nothing. Turned red by a
    /// count each table keeps of its own, or by a chunk taken from the strides' start.
    #[test]
    fn tables_beside_one_another_commit_each_chunk_once() {
        const STEP: usize = 2 * SLOT;
        const WHOLE: usize = 200 * STEP;
        let block = Block::of(WHOLE.div_ceil(PAGE));
        let account = LateBlock::new(door);
        let (mut one, mut two): (Rows, Rows) = (unlent(), unlent());
        let mut lines = [Rows::lines(), Rows::lines()].concat();
        for at in [1, 3] {
            lines[at] = lines[at].of_slots(crate::bounded::SlotsLie::Beside);
        }
        let mut laid = [LaidLine::EMPTY; 4];
        assert_eq!(fold_laid_out(&lines, &mut laid, true), Ok(WHOLE));
        // The two tables are blocks of their own, so the walk of both is one of offsets from the
        // lower, which is what a set's lines are.
        let bases = [one.block.cast::<u8>(), two.block.cast::<u8>()];
        // SAFETY: the tables are the fixtures' and hold nothing, each written from its own lines; the
        // block holds their rows, and both it and the account are dropped after them. Each table's
        // walk commits the same column of the same block, the second finding it as the first did.
        let committed = unsafe {
            let account = LateRef::new(NonNull::from(&account));
            let mut done = true;
            for (at, base) in bases.into_iter().enumerate() {
                let own = &laid[2 * at..2 * at + 2];
                write_laid_out(base, own, block.0);
            }
            let mut walk = OpenCommit::new(block.0, 0, account);
            let mut both = laid;
            let (low, high) = if bases[0] < bases[1] { (0, 1) } else { (1, 0) };
            let apart = bases[high].as_ptr() as usize - bases[low].as_ptr() as usize;
            for line in &mut both[2 * high..2 * high + 2] {
                line.move_seq(apart);
            }
            done &= commit_laid_out(bases[low], &both, 0, 4, &mut walk);
            done && walk.finish(WHOLE)
        };
        assert!(committed, "the door answers");
        taken();
        let waited = account.waiting();
        let held = (WHOLE - waited) / STEP;
        for at in 0..held - 1 {
            assert!(one.insert([at as u8; 1023]).is_ok() && two.insert([1; 1023]).is_ok());
        }
        assert_eq!(taken(), std::vec![], "the strides next to the end");
        for at in 0..3 {
            assert!(one.insert([at; 1023]).is_ok());
        }
        let asked = taken();
        assert_eq!((asked.len(), asked[0].1), (1, CHUNK), "one chunk");
        for at in 0..3 {
            assert!(two.insert([at; 1023]).is_ok());
        }
        assert_eq!((taken(), account.waiting()), (std::vec![], waited - CHUNK));
        while one.insert([7; 1023]).is_ok() {}
        while two.insert([7; 1023]).is_ok() {}
        assert_eq!((one.len(), two.len(), account.waiting()), (200, 200, 0));
        drop((one, two));
    }

    /// An open whose memory refuses a step stops there and hands no table back. Turned red by a
    /// walk that goes on past a refusal.
    #[test]
    fn an_open_whose_memory_refuses_a_step_hands_no_table_back() {
        for refused in 0..2 {
            let block = Block::of(BYTES.div_ceil(PAGE));
            let account = LateBlock::new(door);
            refuse_after(Some(refused));
            assert!(opened(&block, &account, 4).is_none());
            assert_eq!(taken().len(), refused);
        }
    }
}

/// A table of the region policy takes its room from the span its description lent it, not from
/// its type's bound: lent two slots by a line narrowed from its bound of eight, it
/// takes two values and refuses the third, and its capacity is two. Turned red by a table whose
/// capacity or slots are read from `N`.
#[test]
fn a_column_takes_its_room_from_its_span() {
    let mut map = unlent::<u32, 8>();
    let [handle, rows] = RegionMap::<u32, 8>::lines();
    assert_eq!(rows.room, 8, "the description holds the bound");
    let narrowed = [handle, SeqPlace { room: 2, ..rows }];
    // SAFETY: the block is this fixture's alone, its table holds nothing yet, and the rows go back
    // after the table's are dropped (the fixture's drop).
    map.rows = Some(unsafe { TestRows::lend(map.block.cast::<u8>(), &narrowed) });
    assert_eq!(map.capacity(), 2, "its room is its span's");
    assert!(map.insert(1).is_ok());
    assert!(map.insert(2).is_ok());
    assert!(map.insert(3).is_err(), "two rows are all it was lent");
    assert_eq!(map.len(), 2);
}

/// A table's rows are found by the layout of its columns' type: past their slots' metadata, by no
/// word of the layout's own, for the tables a set lends their rows (the lent and the region
/// policies'); one place, a word with no flag or list beside it, for the other tables whose rows
/// follow one another (the fixed policy's, and the growable policy's in a build that refuses its
/// tables), whatever else the build keeps; and with `alloc` the place of a list of pages, a
/// word too, for the growable one's, the rows a page holds read off the bytes of a row every body
/// is handed. The refused growable column has no room for a row. Turned red by a flag or a list carried by the
/// flat layout, by a shift carried beside the list, by a policy read by the other layout than its
/// columns lie in, or a refused column that takes a row.
#[test]
fn a_tables_rows_are_found_by_its_columns_layout() {
    use core::any::TypeId;
    let word = core::mem::size_of::<NonNull<u8>>();
    assert_eq!(core::mem::size_of::<Flat>(), word);
    assert_eq!(
        TypeId::of::<<Static as Storage>::Layout>(),
        TypeId::of::<Flat>()
    );
    assert_eq!(core::mem::size_of::<InSlot>(), 0);
    assert_eq!(
        [
            TypeId::of::<<Lent as Storage>::Layout>(),
            TypeId::of::<<Region as Storage>::Layout>()
        ],
        [TypeId::of::<InSlot>(); 2]
    );
    #[cfg(feature = "alloc")]
    {
        assert_eq!(core::mem::size_of::<Paged>(), word);
        assert_eq!(
            TypeId::of::<<crate::bounded::OnUse as Storage>::Layout>(),
            TypeId::of::<Flat>()
        );
        #[cfg(feature = "heap-tables-refused")]
        let heap = TypeId::of::<Flat>();
        #[cfg(not(feature = "heap-tables-refused"))]
        let heap = TypeId::of::<Paged>();
        assert_eq!(
            TypeId::of::<<crate::bounded::Heap as Storage>::Layout>(),
            heap
        );
    }
    assert_eq!(HEAP_TABLES_REFUSED, cfg!(feature = "heap-tables-refused"));
    // Made apart from the constant whose assertion fails the build.
    #[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
    {
        let mut refused = HeapRowsRefused::<u32>(PhantomData);
        assert!(!refused.has_room());
        assert!(!refused.room_for_one());
        assert!(matches!(refused.push(7), Err(CapacityFull(7))));
    }
}

/// What a slot keeps beside its row for a test ([`SlotHead`]): a word a holder of the slot's
/// address changes, and a part the table writes as it puts each row.
struct TestHead {
    word: core::sync::atomic::AtomicU32,
    put: u32,
}

impl SlotHead for TestHead {
    fn fresh() -> Self {
        Self {
            word: core::sync::atomic::AtomicU32::new(7),
            put: 0,
        }
    }
}

/// A slot's head keeps its bytes through every row the slot holds: made with the slot, written in
/// its parts by the table as it puts a row, and reached at one address by which the slot's row is
/// read back while it stands, after it was taken out, and for the next row the slot holds. A table
/// that keeps nothing beside its rows keeps cells of its rows' `Option`'s size.
///
/// # Control
///
/// A head that lies under its row's `Option`, written whole as a row is put or taken out, reds the
/// word read after the first row went; a head made again as the slot is taken again reds the word
/// read for the second row; a cell padded past its row's `Option` reds the size assertions.
#[test]
fn a_slots_head_keeps_its_bytes_through_every_row_it_holds() {
    use core::sync::atomic::Ordering::Relaxed;
    assert_eq!(
        core::mem::size_of::<RowCell<(), u64>>(),
        core::mem::size_of::<Option<u64>>()
    );
    assert_eq!(
        core::mem::size_of::<RowCell<(), [u8; 3]>>(),
        core::mem::size_of::<Option<[u8; 3]>>()
    );
    let mut map = SlotMap::<Test, u64, 4, Static, TestHead>::new();
    let vacant = map.vacant_in(()).expect("a free slot");
    let at = vacant.head();
    // SAFETY: the head of the slot just taken, whose row is put next; nothing else reaches it.
    assert_eq!(
        unsafe { at.as_ref() }.word.load(Relaxed),
        7,
        "made with the slot"
    );
    // SAFETY: as above.
    unsafe { core::ptr::addr_of_mut!((*at.as_ptr()).put).write(1) };
    let (first, _) = vacant.insert(10);
    let (row, head) = map.lend_ref(()).get_headed(first).expect("the row");
    assert_eq!((*row, head), (10, at), "the head the slot was taken with");
    // SAFETY: the head of the live row, read while the table is not changed.
    let held = unsafe { head.as_ref() };
    assert_eq!(held.put, 1, "written as the row was put");
    held.word.store(8, Relaxed);
    // SAFETY: a head the face handed out, of a slot that holds its row, not changed meanwhile.
    assert_eq!(
        unsafe { RowCell::<TestHead, u64>::row_by_head(head) },
        Some(&10)
    );
    assert!(matches!(
        map.lend(()).remove(first),
        Some(Removal::Taken(10))
    ));
    let vacant = map.vacant_in(()).expect("the slot again");
    let again = vacant.head();
    assert_eq!(again, at, "the slot's head at the same address");
    // SAFETY: the head of the slot just taken, which holds no row; nothing else reaches it.
    assert_eq!(
        unsafe { RowCell::<TestHead, u64>::row_by_head(again) },
        None,
        "the row went"
    );
    // SAFETY: as above.
    assert_eq!(
        unsafe { again.as_ref() }.word.load(Relaxed),
        8,
        "the head stays as its holder left it"
    );
    let (second, _) = vacant.insert(20);
    assert_ne!(second, first, "the slot's next generation");
    let found = map.lend_ref(()).iter_headed().next();
    assert_eq!(
        found.map(|(handle, row, head)| (handle, *row, head)),
        Some((second, 20, at))
    );
    assert_eq!(map.head_in((), second), Some(at));
    assert_eq!(map.head_in((), first), None, "the slot's last row went");
    let entry = map.lend(()).into_entry(second).expect("its entry");
    assert_eq!(entry.head(), at);
    // SAFETY: the head of the live row the entry found, read while the entry borrows the table.
    assert_eq!(
        unsafe { entry.head().as_ref() }.word.load(Relaxed),
        8,
        "not made again for the next row"
    );
}

/// Two rows one walk handed, both held at once, each changed while the other is held: the walk
/// reaches each row by a borrow of that row alone, so a write through one ends nothing the other
/// reaches. A removed row between them is passed by.
fn two_rows_of_one_walk_change_while_both_are_held(map: &mut impl Table<u32>) {
    let first = map.insert(1).expect("room for three rows");
    let gone = map.insert(2).expect("room for three rows");
    let last = map.insert(3).expect("room for three rows");
    assert!(matches!(map.remove(gone), Some(Removal::Taken(2))));
    let (one, two) = {
        let mut walk = map.iter_mut();
        let (one, a) = walk.next().expect("the first live row");
        let (two, b) = walk.next().expect("the second live row");
        assert!(walk.next().is_none(), "the removed row is passed by");
        *b += 30;
        *a += 10;
        *b += 300;
        *a += 100;
        (one, two)
    };
    assert_eq!((one, two), (first, last), "in slot order");
    assert_eq!(map.get(first), Some(&111));
    assert_eq!(map.get(last), Some(&333));
}

/// A walk of a table hands two rows held at once, each changed while the other is held, on every
/// layout: the fixed policy's rows inline in the table, found through one borrow of their whole
/// column, the region policy's in its set's block, the on-use policy's in one allocation,
/// and the growable policy's in pages.
///
/// # Control
///
/// A walk that reaches a row through a borrow that reaches the next row too (an exclusive borrow
/// of the column taken again for each row) ends the first row's borrow at the second one's write:
/// the interpreter reads that write as the end of the first borrow and reds its next write.
#[test]
fn two_rows_of_one_walk_change_while_both_are_held_on_every_layout() {
    two_rows_of_one_walk_change_while_both_are_held(&mut Map::<4>::new());
    two_rows_of_one_walk_change_while_both_are_held(&mut placed::<u32, 4>());
    #[cfg(feature = "alloc")]
    two_rows_of_one_walk_change_while_both_are_held(&mut SlotMap::<
        Test,
        u32,
        4,
        crate::bounded::OnUse,
    >::new());
    #[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
    two_rows_of_one_walk_change_while_both_are_held(&mut SlotMap::<
        Test,
        u32,
        4,
        crate::bounded::Heap,
    >::new());
}

/// A table keeps its rows apart from itself where its column keeps them behind a pointer: the
/// region and the lent policies' rows in their set's block, the on-use policy's in one allocation
/// and the growable policy's in pages, none of which move; the fixed policy keeps them inline,
/// where every borrow of the table to change reaches them.
///
/// # Control
///
/// A fixed column that claims its rows apart (`RowColumn::ROWS_STAY_APART` of `BoundedVec` read
/// as `true`), or a column behind a pointer that denies it, reds the line of its policy.
#[test]
fn a_table_keeps_its_rows_apart_where_its_column_does() {
    assert_eq!(
        [
            Map::<4>::ROWS_STAY_APART,
            SlotMap::<Test, u32, 4, Region>::ROWS_STAY_APART,
            SlotMap::<Test, u32, 4, Lent>::ROWS_STAY_APART,
        ],
        [false, true, true]
    );
    #[cfg(feature = "alloc")]
    assert_eq!(
        [SlotMap::<Test, u32, 4, crate::bounded::OnUse>::ROWS_STAY_APART],
        [true]
    );
    #[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
    assert_eq!(
        [SlotMap::<Test, u32, 4, crate::bounded::Heap>::ROWS_STAY_APART],
        [true]
    );
}

/// A head a holder keeps past the table's borrows, of a table whose rows lie apart from it: a row
/// put beside it, a walk that changes every row and the removal of the row beside leave it reaching
/// its slot, where its word is read and written and its row read back by it.
///
/// # Control
///
/// A put, a walk or a removal that reaches the kept head's slot through an exclusive borrow of
/// the slot's whole cell, or of every cell of the column, ends what the kept address reaches: the
/// interpreter reds its next read.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_growable_tables_head_kept_past_its_borrows_reaches_its_slot() {
    use crate::bounded::Heap;
    use core::sync::atomic::Ordering::Relaxed;
    // CONTROL: a table whose rows lie apart from it.
    const { assert!(SlotMap::<Test, u64, 4, Heap, TestHead>::ROWS_STAY_APART) };
    let mut map = SlotMap::<Test, u64, 4, Heap, TestHead>::new();
    let vacant = map.vacant_in(()).expect("a free slot");
    let held = vacant.head();
    let (kept, _) = vacant.insert(10);
    let beside = map
        .lend_for_insert(())
        .insert(20)
        .expect("room for a second row");
    for (_, row) in map.lend(()).into_iter_mut() {
        *row += 1;
    }
    assert!(matches!(
        map.lend(()).remove(beside),
        Some(Removal::Taken(21))
    ));
    // SAFETY: the head of a standing slot of a table whose rows lie apart from it, which stands;
    // its word is written only atomically, and the part the table writes is not written again
    // while the slot holds its row.
    let head = unsafe { held.as_ref() };
    assert_eq!(
        head.word.swap(9, Relaxed),
        7,
        "the word the slot was made with"
    );
    assert_eq!(
        // SAFETY: as above; the slot holds its row, which the table does not change meanwhile.
        unsafe { RowCell::<TestHead, u64>::row_by_head(held) },
        Some(&11),
        "the row the walk changed, read back by the kept head"
    );
    assert_eq!(map.head_in((), kept), Some(held));
    // SAFETY: the head of the live row the table hands, read while the table is not changed.
    assert_eq!(unsafe { held.as_ref() }.word.load(Relaxed), 9);
}
