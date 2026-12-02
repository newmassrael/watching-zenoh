// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use crate::bounded::{Region, SeqPlace, Static, ZeroEmpty, ARENA_ALIGN};
use core::cell::Cell;
use core::ptr::NonNull;

/// The marker of the tables these tests make.
enum Test {}

type Map<const N: usize> = SlotMap<Test, u32, N, Static>;

/// One block of an arena's memory, aligned as an arena's spans start.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; ARENA_ALIGN]);

/// An arena over `bytes` bytes the test process leaks, so it outlives every table lent from it.
fn arena(bytes: usize) -> Arena {
    let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
    let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least `bytes`
    // bytes, and is leaked, so nothing else uses it and it outlives every lent table.
    unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) }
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

/// A lent table's walks are the one walk every table shares, a call for each row: `iter`,
/// `iter_mut` and the walk of some kinds hand each live row once, in slot order, and pass a retired
/// row. Turned red by a walk that hands out a retired row, skips a live one, or hands one twice.
#[test]
fn a_lent_tables_walks_hand_each_live_row_once_in_slot_order() {
    let bytes = SlotMap::<Test, u32, 4, Lent>::arena_bytes(4).unwrap();
    let mut arena = arena(bytes);
    let mut map = SlotMap::<Test, u32, 4, Lent>::lent(&mut arena, 4).unwrap();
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
        map.iter_mut_in(KindMask::ALL)
            .map(|(handle, _)| (handle.place(), handle))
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
    // A word whose index half is zero is no handle.
    assert_eq!(
        Handle::<Test>::from_bits(NonZeroU32::new(0x0001_0000).unwrap()),
        None
    );
}

#[test]
fn a_lent_table_holds_the_rows_it_was_lent() {
    let bytes = SlotMap::<Test, u32, 4, Lent>::arena_bytes(2).unwrap();
    let mut arena = arena(bytes);
    let mut map = SlotMap::<Test, u32, 4, Lent>::lent(&mut arena, 2).unwrap();
    assert_eq!(arena.high_water(), bytes);
    assert_eq!(map.capacity(), 2);
    let a = map.insert(1).unwrap();
    map.insert(2).unwrap();
    assert!(map.is_full());
    assert!(map.insert(3).is_err());
    let _ = map.remove(a);
    let c = map.insert(4).unwrap();
    assert_eq!(map.get(c), Some(&4));
}

#[test]
fn a_lent_table_past_its_build_bound_is_refused() {
    let mut arena = arena(1024);
    assert!(matches!(
        SlotMap::<Test, u32, 4, Lent>::lent(&mut arena, 5),
        Err(LendRefused::OverCeiling {
            rows: 5,
            ceiling: 4
        })
    ));
}

/// Tables of two row types, both lent by the one body that lends every table's columns, each take
/// the span their own rows count, the second laid after the first, and each holds its own rows.
#[test]
fn tables_of_two_row_types_each_take_the_span_of_their_rows() {
    let small = SlotMap::<Test, u8, 4, Lent>::arena_bytes(3).unwrap();
    let large = SlotMap::<Test, [u64; 4], 4, Lent>::arena_bytes(3).unwrap();
    let mut arena = arena(small + large);
    let mut bytes = SlotMap::<Test, u8, 4, Lent>::lent(&mut arena, 3).unwrap();
    assert_eq!(arena.high_water(), small);
    let mut words = SlotMap::<Test, [u64; 4], 4, Lent>::lent(&mut arena, 3).unwrap();
    assert_eq!(arena.high_water(), small + large);
    assert_eq!((bytes.capacity(), words.capacity()), (3, 3));
    let a = bytes.insert(7).unwrap();
    let b = words.insert([1, 2, 3, 4]).unwrap();
    assert_eq!(bytes.get(a), Some(&7));
    assert_eq!(words.get(b), Some(&[1, 2, 3, 4]));
}

/// A lent table adds each free slot through the one body every row type shares, its rows
/// `STRIDE` apart: rows of a wide type and of a narrow type read back as they were written, and
/// a table adds no slot past the rows it was lent or past its limit. Turned red by a stride other
/// than the row's place in its column, a slot added past the rows lent, or one past the limit.
#[test]
fn a_lent_table_adds_its_free_slots_by_its_rows_stride() {
    let wide = SlotMap::<Test, [u64; 4], 4, Lent>::arena_bytes(3).unwrap();
    let narrow = SlotMap::<Test, u8, 4, Lent>::arena_bytes(3).unwrap();
    let mut arena = arena(wide + 2 * narrow);
    let mut words = SlotMap::<Test, [u64; 4], 4, Lent>::lent(&mut arena, 3).unwrap();
    let mut bytes = SlotMap::<Test, u8, 4, Lent>::lent(&mut arena, 3).unwrap();
    let mut held = std::vec::Vec::new();
    for n in 0..3u8 {
        let word = words.insert([u64::from(n) + 1; 4]).expect("a row lent");
        let byte = bytes.insert(n + 1).expect("a row lent");
        held.push((n, word, byte));
    }
    for (n, word, byte) in held {
        assert_eq!(words.get(word), Some(&[u64::from(n) + 1; 4]));
        assert_eq!(bytes.get(byte), Some(&(n + 1)));
    }
    assert_eq!(
        (words.meta.len(), words.rows.len()),
        (3, 3),
        "a slot and a row's place for each row lent"
    );
    assert!(words.insert([9; 4]).is_err(), "no slot past the rows lent");
    assert_eq!((words.meta.len(), words.rows.len()), (3, 3));

    let mut limited = SlotMap::<Test, u8, 4, Lent>::lent(&mut arena, 3).unwrap();
    limited.limit_to(1);
    assert!(limited.insert(1).is_ok());
    assert!(limited.insert(2).is_err(), "the limit is held");
    assert_eq!(
        (limited.meta.len(), limited.rows.len()),
        (1, 1),
        "no slot was added past the limit"
    );
}

/// A table whose rows find no room once its metadata column was lent is refused, and the
/// metadata's span stays lent: the arena keeps what was lent before a refusal.
#[test]
fn a_lent_table_whose_rows_find_no_room_is_refused() {
    let meta = Arena::table_bytes::<Meta>(2).unwrap();
    let rows = Arena::table_bytes::<Option<[u64; 4]>>(2).unwrap();
    let mut arena = arena(meta + rows - ARENA_ALIGN);
    assert!(matches!(
        SlotMap::<Test, [u64; 4], 4, Lent>::lent(&mut arena, 2),
        Err(LendRefused::Exhausted { .. })
    ));
    assert_eq!(arena.high_water(), meta);
}

/// A lender keeps its first refusal: a table asked after it is lent no rows, takes nothing of the
/// arena and refuses every insert, though the arena has the room for it, and `finish` hands the
/// first refusal back. The CONTROL is the table lent before the refusal, which holds its rows.
#[test]
fn a_lender_lends_nothing_after_its_first_refusal() {
    let fits = SlotMap::<Test, u32, 4, Lent>::arena_bytes(2).unwrap();
    let mut arena = arena(fits * 2);
    let mut lend = TableLender::new(&mut arena);
    let mut first = SlotMap::<Test, u32, 4, Lent>::lent_from(&mut lend, 2);
    let mut past = SlotMap::<Test, u32, 4, Lent>::lent_from(&mut lend, 5);
    let mut after = SlotMap::<Test, u32, 4, Lent>::lent_from(&mut lend, 2);
    assert_eq!(
        lend.finish(),
        Err(LendRefused::OverCeiling {
            rows: 5,
            ceiling: 4
        })
    );
    assert_eq!(arena.high_water(), fits);
    assert_eq!((past.capacity(), after.capacity()), (0, 0));
    assert!(past.insert(1).is_err());
    assert!(after.insert(1).is_err());
    assert!(
        first.insert(1).is_ok(),
        "CONTROL: the table lent before holds its rows"
    );
}

#[test]
fn a_table_made_without_rows_on_the_lent_policy_refuses_every_insert() {
    let mut map = SlotMap::<Test, u32, 4, Lent>::new();
    assert!(map.is_full());
    assert!(map.insert(1).is_err());
}

#[cfg(feature = "alloc")]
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
fn drops_each_row_once<'a, const N: usize, P: Storage>(
    mut map: SlotMap<Test, Counted<'a>, N, P>,
    drops: &'a Cell<u32>,
) {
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
fn dropping_a_lent_table_drops_its_live_and_retired_rows_once() {
    let drops = Cell::new(0);
    let bytes = SlotMap::<Test, Counted<'_>, 4, Lent>::arena_bytes(4).unwrap();
    let mut arena = arena(bytes);
    let map = SlotMap::<Test, Counted<'_>, 4, Lent>::lent(&mut arena, 4).unwrap();
    drops_each_row_once(map, &drops);
}

#[test]
fn dropping_a_fixed_table_drops_its_live_and_retired_rows_once() {
    let drops = Cell::new(0);
    drops_each_row_once(SlotMap::<Test, Counted<'_>, 4, Static>::new(), &drops);
}

/// The growable policy drops each of its rows once too, from the chunks it made them in. Turned red
/// by a drop of `Chunked` that skips a written row, drops a retired row twice, or drops a place no
/// row was written to.
#[cfg(feature = "alloc")]
#[test]
fn dropping_a_growable_table_drops_its_live_and_retired_rows_once() {
    let drops = Cell::new(0);
    drops_each_row_once(
        SlotMap::<Test, Counted<'_>, 4, crate::bounded::Heap>::new(),
        &drops,
    );
}

/// The on-use policy drops each of its rows once too, from the rows its first insert took. Turned
/// red by a drop of `FirstUse` that skips a written row, drops a retired row twice, or drops a
/// place no row was written to.
#[cfg(feature = "alloc")]
#[test]
fn dropping_an_on_use_table_drops_its_live_and_retired_rows_once() {
    let drops = Cell::new(0);
    drops_each_row_once(
        SlotMap::<Test, Counted<'_>, 4, crate::bounded::OnUse>::new(),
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

/// A slot is taken only off the free list, and is put there only once it was added after every
/// slot there was: taken, it is live at the generation it was added at; freed, it is taken again
/// at its next. Turned red by a take that makes a slot live that was never added, or an added slot
/// that `adopt` counts as holding a row.
#[test]
fn the_core_takes_a_slot_only_off_its_free_list() {
    let mut meta = BoundedVec::<Meta, 4, Static>::default();
    let mut held_of = [0_u16; 2];
    let mut slots = Core::new(4);
    assert!(
        slots.take_free(&mut meta, &mut held_of, 1).is_none(),
        "no slot was added"
    );
    assert_eq!(held_of, [0, 0], "a refused take counts nothing");
    assert!(meta.push(Meta::FREED).is_ok());
    slots.adopt(&mut meta, 0);
    assert_eq!(slots.held, 0, "an added slot holds no row");
    assert_eq!(slots.take_free(&mut meta, &mut held_of, 1), Some((0, 0)));
    assert_eq!((slots.held, held_of), (1, [0, 1]));
    assert!(
        slots.take_free(&mut meta, &mut held_of, 0).is_none(),
        "the one slot is taken"
    );
    slots.free(&mut meta, &mut held_of, 0);
    assert_eq!(
        held_of,
        [0, 0],
        "the freed slot's kind is counted one fewer"
    );
    assert_eq!(
        slots.take_free(&mut meta, &mut held_of, 0),
        Some((0, 1)),
        "a freed slot is taken again at its next generation"
    );
    assert_eq!((meta.len(), slots.held, held_of), (1, 1, [1, 0]));
}

/// A table at its bound adds no slot to its columns: the refused insert leaves both as they were.
/// Turned red by a table that grows its columns before it reads its bound.
#[test]
fn a_table_at_its_bound_adds_no_slot() {
    let mut map = Map::<4>::new();
    map.limit_to(1);
    assert!(map.insert(1).is_ok());
    assert!(map.insert(2).is_err());
    assert_eq!(map.meta.len(), 1, "no slot was added past the bound");
    assert_eq!(map.rows.len(), 1, "nor a place for its row");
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

/// Rows of a growable table past its first chunk are found by their handle where they were put,
/// and stay there as more rows come: the untyped core finds a row through the list of the chunks'
/// places. Turned red by a row found in another chunk than the one it was written in, or a chunk
/// that moves when one is added.
#[cfg(feature = "alloc")]
#[test]
fn a_growable_tables_rows_are_found_where_they_were_put_past_its_first_chunk() {
    let mut map = SlotMap::<Test, u32, 2, crate::bounded::Heap>::new();
    let count = 2 * CHUNK_ROWS + 3;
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

/// A table of the region policy lies in a region of zero bytes with its rows beside it: empty
/// there and with no slot, and placed by its two lines of the region's description it takes its
/// `N` rows, names each, refuses the next, and gives a freed slot to the next insert. Turned red by
/// a `Core` whose zero bytes are not an empty free list (a `NIL` other than zero, or a link not
/// counted from one), or by `places` naming one column's rows for the other.
#[test]
fn a_region_table_of_zero_bytes_placed_by_its_lines_holds_n_rows() {
    #[repr(C)]
    struct OneTable {
        table: SlotMap<Test, u32, 3, Region>,
        rows: SlotRows<u32, 3>,
    }
    // SAFETY: both fields are `ZeroEmpty`.
    unsafe impl ZeroEmpty for OneTable {}
    const LINES: [SeqPlace; 2] = SlotMap::<Test, u32, 3, Region>::places(
        core::mem::offset_of!(OneTable, table),
        core::mem::offset_of!(OneTable, rows),
    );
    let layout = std::alloc::Layout::new::<OneTable>();
    // SAFETY: the layout is of a type of some bytes.
    let block = unsafe { std::alloc::alloc_zeroed(layout) };
    let region = NonNull::new(block).expect("the test allocator answers");
    // SAFETY: the zeroed block is a `OneTable`, every field of which is empty at zero bytes.
    let one = unsafe { &mut *block.cast::<OneTable>() };
    assert!(one.table.is_empty());
    assert!(one.table.is_full(), "a table placed no rows has no slot");
    // SAFETY: the lines name the table's two columns and the rows beside it, aligned, which
    // nothing but the table reaches.
    unsafe { crate::bounded::place_seqs(region, &LINES) };
    // Reached again once placed: the placing writes through the block's pointer, which ends the
    // reference made from it before.
    // SAFETY: the block is the `OneTable` placed just above, which nothing else reaches until it
    // goes back below.
    let one = unsafe { &mut *block.cast::<OneTable>() };
    assert_eq!(one.table.capacity(), 3);
    let first = one.table.insert(10).expect("a slot");
    let second = one.table.insert(11).expect("a slot");
    let third = one.table.insert(12).expect("a slot");
    assert!(
        one.table.insert(13).is_err(),
        "three rows are all it was placed"
    );
    assert_eq!(one.table.get(second), Some(&11));
    assert!(one.table.remove(second).is_some());
    assert_eq!(one.table.get(second), None);
    let again = one.table.insert(14).expect("the freed slot");
    assert_eq!(one.table.get(again), Some(&14));
    assert_eq!(
        (one.table.get(first), one.table.get(third)),
        (Some(&10), Some(&12))
    );
    assert!(
        one.table.insert(15).is_err(),
        "the freed slot was the only one"
    );
    // SAFETY: the rows hold nothing that drops; the block goes back with its layout.
    unsafe { std::alloc::dealloc(block, layout) };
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

/// The rows a table the contract is read on is made to hold: past one chunk of the growable
/// policy's column, so the clause that a row stays where it was put spans the insert that makes a
/// second chunk there.
const CONTRACT_ROWS: usize = 40;

#[cfg(feature = "alloc")]
const _: () = assert!(CONTRACT_ROWS > CHUNK_ROWS);

/// A table made to hold `CONTRACT_ROWS` rows.
type ContractMap<P> = SlotMap<Test, u32, CONTRACT_ROWS, P>;

/// Hold `map`, made empty to hold `CONTRACT_ROWS` rows, to what a table answers whatever its
/// storage policy, the shape a policy gives its rows being the only thing a policy changes
/// (`docs/c-abi-migration/heap-native.md`, section 2.3): its count bounds it and a refusal hands
/// the value back and takes nothing; a row stays where it was put while it stands; a handle names
/// nothing once its row left, before and after its slot is taken again; a row removed while pinned
/// leaves every lookup at once and holds its slot until its last unpin hands it back; a limit
/// lowered under the rows held refuses every insert until enough leave, though slots are free.
///
/// Turned red by a policy's column that moves a row when it grows, by `Core::free` leaving a
/// slot's generation, by `Core::take_free` taking a slot past the limit, or by a retired row that a
/// lookup or a walk still finds or whose slot an insert takes before its last unpin.
fn keeps_the_table_contract<P: Storage>(map: &mut ContractMap<P>) {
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
    assert!(map.iter().all(|(handle, _)| handle != busy));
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

/// The lent policy keeps the table contract, its rows lent from an arena at the count asked.
#[test]
fn a_lent_table_keeps_the_table_contract() {
    let bytes = ContractMap::<Lent>::arena_bytes(CONTRACT_ROWS).expect("a table's bytes");
    let mut arena = arena(bytes);
    let mut map = ContractMap::<Lent>::lent(&mut arena, CONTRACT_ROWS).expect("the rows lent");
    keeps_the_table_contract(&mut map);
}

/// The region policy keeps the table contract, its rows laid out beside the table in a block of
/// zero bytes and placed by the table's lines.
#[test]
fn a_region_table_keeps_the_table_contract() {
    #[repr(C)]
    struct OneTable {
        table: ContractMap<Region>,
        rows: SlotRows<u32, CONTRACT_ROWS>,
    }
    // SAFETY: both fields are `ZeroEmpty`.
    unsafe impl ZeroEmpty for OneTable {}
    const LINES: [SeqPlace; 2] = ContractMap::<Region>::places(
        core::mem::offset_of!(OneTable, table),
        core::mem::offset_of!(OneTable, rows),
    );
    let layout = std::alloc::Layout::new::<OneTable>();
    // SAFETY: the layout is of a type of some bytes.
    let block = unsafe { std::alloc::alloc_zeroed(layout) };
    let region = NonNull::new(block).expect("the test allocator answers");
    // SAFETY: the lines name the table's two columns and the rows beside it, aligned, which
    // nothing but the table reaches.
    unsafe { crate::bounded::place_seqs(region, &LINES) };
    // SAFETY: the zeroed block is a `OneTable`, its table placed over its rows just above, and
    // nothing else reaches it until it goes back below.
    let one = unsafe { &mut *block.cast::<OneTable>() };
    keeps_the_table_contract(&mut one.table);
    // SAFETY: the rows hold nothing that drops; the block goes back with its layout.
    unsafe { std::alloc::dealloc(block, layout) };
}

/// The on-use policy keeps the table contract, its two columns' rows taken from the allocator at
/// its first insert, all of the count at once, and never moved. Turned red by a column of that
/// policy that moves its rows, or that a count does not bound.
#[cfg(feature = "alloc")]
#[test]
fn an_on_use_table_keeps_the_table_contract() {
    keeps_the_table_contract(&mut ContractMap::<crate::bounded::OnUse>::new());
}

/// An on-use table takes no memory until its first insert, a lookup, a walk and a question of room
/// among what comes before it, and then holds the count it was made with and not the build's `N`.
/// Turned red by a table that takes its rows when it is made or asked, or by one that a count does
/// not bound.
#[cfg(feature = "alloc")]
#[test]
fn an_on_use_table_takes_its_rows_at_its_first_insert_and_holds_its_count() {
    let mut map = SlotMap::<Test, u32, 8, crate::bounded::OnUse>::counted(3);
    assert_eq!(map.capacity(), 3);
    assert!(map.is_empty() && !map.is_full());
    assert_eq!(map.iter().count(), 0);
    assert_eq!(map.nth_live(0), None);
    assert!(!map.holds_rows(), "asking takes nothing");
    let first = map.insert(1).expect("a row under the count");
    assert!(map.holds_rows());
    let first_at: *const u32 = map.get(first).expect("the row just put");
    assert!(map.insert(2).is_ok());
    assert!(map.insert(3).is_ok());
    assert!(map.is_full());
    match map.insert(4) {
        Err(CapacityFull(back)) => assert_eq!(back, 4),
        Ok(_) => panic!("a row went in past the count"),
    }
    assert!(core::ptr::eq(
        map.get(first).expect("the first row stands"),
        first_at
    ));
    let whole = SlotMap::<Test, u32, 8, crate::bounded::OnUse>::new();
    assert_eq!(whole.capacity(), 8);
    assert!(!whole.holds_rows());
}

/// The growable policy keeps the table contract once a limit holds it to the count, its rows in
/// chunks made as they are needed. Turned red by a column of that policy that moves its rows when
/// it grows, or that a limit does not bound.
#[cfg(feature = "alloc")]
#[test]
fn a_growable_table_held_to_a_count_keeps_the_table_contract() {
    let mut map = ContractMap::<crate::bounded::Heap>::new();
    map.limit_to(CONTRACT_ROWS);
    keeps_the_table_contract(&mut map);
}

/// A table of three kinds made to hold `CONTRACT_ROWS` rows.
type KindsMap<P> = SlotMap<Test, u32, CONTRACT_ROWS, P, 3>;

/// Put `value` in `map` as a row of kind `kind`.
fn put_of<P: Storage>(map: &mut KindsMap<P>, kind: u8, value: u32) -> Handle<Test> {
    map.vacant_of(kind)
        .expect("a slot under the count")
        .insert(value)
        .0
}

/// The counts of the three kinds of `map`.
fn counts<P: Storage>(map: &KindsMap<P>) -> (usize, usize, usize) {
    (map.held_of(0), map.held_of(1), map.held_of(2))
}

/// Hold `map`, made empty, to what a table of several kinds answers whatever its storage policy:
/// a row is counted among its kind's rows from its insert until its slot is freed, at its removal
/// or, removed while pinned, at its last unpin; a walk of some kinds hands the rows of those kinds
/// alone, in slot order; a kind past the table's is refused with nothing taken; a slot taken and
/// dropped unwritten counts nothing; a slot freed of one kind is taken again for another and
/// counted there, the one free list serving every kind.
///
/// Turned red by `Core::take_free` or `Core::free` leaving a kind's count, by `Core::retire_at`
/// counting a pinned row out before its last unpin, by `next_in_slots` handing a row of a kind
/// the walk was not asked for, or by `SlotMap::vacant_of` taking a slot for a kind the table does
/// not count.
fn keeps_the_kinds_contract<P: Storage>(map: &mut KindsMap<P>) {
    assert_eq!(counts(map), (0, 0, 0));
    let a = put_of(map, 0, 10);
    let b = put_of(map, 1, 11);
    let c = put_of(map, 0, 12);
    let d = put_of(map, 2, 13);
    assert_eq!(counts(map), (2, 1, 1));
    assert_eq!(map.held_of(3), 0, "no kind past the table's");
    assert!(
        map.vacant_of(3).is_none(),
        "a kind the table does not count"
    );
    assert_eq!(map.len(), 4, "the refused kind took no slot");
    assert_eq!(map.kind_of(b), Some(1));
    assert_eq!(map.kind_of(d), Some(2));

    let zeros: std::vec::Vec<_> = map
        .iter_in(KindMask::of(0))
        .map(|(handle, row)| (handle, *row))
        .collect();
    assert_eq!(zeros, [(a, 10), (c, 12)]);
    let others: std::vec::Vec<u32> = map
        .iter_in(KindMask::of(1).with(KindMask::of(2)))
        .map(|(_, row)| *row)
        .collect();
    assert_eq!(others, [11, 13]);
    assert_eq!(map.iter().count(), 4);
    let mut cursor = 0;
    assert_eq!(
        map.next_in_kinds(&mut cursor, KindMask::of(2)),
        Some((d, &13))
    );
    assert_eq!(map.next_in_kinds(&mut cursor, KindMask::of(2)), None);
    assert_eq!(map.get_in(b, KindMask::of(0)), None);
    assert_eq!(map.get_in(b, KindMask::of(1)), Some(&11));
    for (_, row) in map.iter_mut_in(KindMask::of(0)) {
        *row += 100;
    }
    assert_eq!(
        (map.get(a), map.get(b), map.get(c), map.get(d)),
        (Some(&110), Some(&11), Some(&112), Some(&13))
    );

    drop(map.vacant_of(1));
    assert_eq!(
        counts(map),
        (2, 1, 1),
        "a slot dropped unwritten counts nothing"
    );

    assert_eq!(map.remove(a), Some(Removal::Taken(110)));
    assert_eq!(counts(map), (1, 1, 1));

    let pin = map.pin(b).expect("a live row is pinned");
    assert_eq!(map.remove(b), Some(Removal::AfterCalls));
    assert_eq!(
        map.held_of(1),
        1,
        "a retired row is counted until its last unpin"
    );
    assert_eq!(map.iter_in(KindMask::of(1)).count(), 0);
    assert_eq!(map.kind_of(b), None);
    assert_eq!(map.unpin(pin), Some(11));
    assert_eq!(counts(map), (1, 0, 1));

    let e = put_of(map, 2, 14);
    assert_eq!(e.place(), b.place(), "the slot the last unpin freed");
    assert_eq!(map.kind_of(e), Some(2));
    assert_eq!(counts(map), (1, 0, 2));
    let f = put_of(map, 1, 15);
    assert_eq!(f.place(), a.place(), "the slot of a row of another kind");
    assert_eq!(counts(map), (1, 1, 2));
    assert_eq!(map.iter_in(KindMask::of(1)).count(), 1);
}

/// The fixed policy keeps the kinds contract.
#[test]
fn a_fixed_table_keeps_the_kinds_contract() {
    keeps_the_kinds_contract(&mut KindsMap::<Static>::new());
}

/// The lent policy keeps the kinds contract, its slots taken by the body every lent table shares.
#[test]
fn a_lent_table_keeps_the_kinds_contract() {
    let bytes = KindsMap::<Lent>::arena_bytes(CONTRACT_ROWS).expect("a table's bytes");
    let mut arena = arena(bytes);
    let mut map = KindsMap::<Lent>::lent(&mut arena, CONTRACT_ROWS).expect("the rows lent");
    keeps_the_kinds_contract(&mut map);
}

/// The region policy keeps the kinds contract, its counts zero in a block of zero bytes.
#[test]
fn a_region_table_keeps_the_kinds_contract() {
    #[repr(C)]
    struct OneTable {
        table: KindsMap<Region>,
        rows: SlotRows<u32, CONTRACT_ROWS>,
    }
    // SAFETY: both fields are `ZeroEmpty`.
    unsafe impl ZeroEmpty for OneTable {}
    const LINES: [SeqPlace; 2] = KindsMap::<Region>::places(
        core::mem::offset_of!(OneTable, table),
        core::mem::offset_of!(OneTable, rows),
    );
    let layout = std::alloc::Layout::new::<OneTable>();
    // SAFETY: the layout is of a type of some bytes.
    let block = unsafe { std::alloc::alloc_zeroed(layout) };
    let region = NonNull::new(block).expect("the test allocator answers");
    // SAFETY: the lines name the table's two columns and the rows beside it, aligned, which
    // nothing but the table reaches.
    unsafe { crate::bounded::place_seqs(region, &LINES) };
    // SAFETY: the zeroed block is a `OneTable`, its table placed over its rows just above, and
    // nothing else reaches it until it goes back below.
    let one = unsafe { &mut *block.cast::<OneTable>() };
    keeps_the_kinds_contract(&mut one.table);
    // SAFETY: the rows hold nothing that drops; the block goes back with its layout.
    unsafe { std::alloc::dealloc(block, layout) };
}

/// The on-use policy keeps the kinds contract.
#[cfg(feature = "alloc")]
#[test]
fn an_on_use_table_keeps_the_kinds_contract() {
    keeps_the_kinds_contract(&mut KindsMap::<crate::bounded::OnUse>::new());
}

/// The growable policy keeps the kinds contract, held to the count.
#[cfg(feature = "alloc")]
#[test]
fn a_growable_table_keeps_the_kinds_contract() {
    let mut map = KindsMap::<crate::bounded::Heap>::new();
    map.limit_to(CONTRACT_ROWS);
    keeps_the_kinds_contract(&mut map);
}

/// A table of one kind counts no kind and refuses any kind but its one, and its walk of that kind
/// is its whole walk. Turned red by `SlotMap::vacant_of` taking a slot for a kind past `0` in a
/// table that keeps no count of it.
#[test]
fn a_table_of_one_kind_counts_none_and_refuses_another_kind() {
    let mut map = Map::<4>::new();
    let a = map.insert(1).expect("a row under the count");
    assert!(map.vacant_of(1).is_none());
    assert_eq!(map.len(), 1);
    assert_eq!(map.held_of(0), 0);
    assert_eq!(map.kind_of(a), Some(0));
    assert_eq!(map.iter_in(KindMask::of(0)).count(), 1);
    assert_eq!(map.iter_in(KindMask::of(1)).count(), 0);
}

/// A kind past what a mask holds is in no mask, and the mask of every kind holds each one.
#[test]
fn a_mask_holds_the_kinds_it_was_made_of() {
    let two = KindMask::of(0).with(KindMask::of(3));
    assert!(two.holds(0) && two.holds(3) && !two.holds(1));
    assert!(!KindMask::of(16).holds(16));
    assert!(KindMask::ALL.holds(15));
}

/// The lent and the region policies hand their two columns to the bodies every lent table shares,
/// and the fixed policy keeps its own: what a lookup chooses its body by (`SlotMap::find`). A
/// region table placed no rows finds no row through that body. Turned red by a lent column that
/// answers no lent table, which sends every lookup of a lent table back to the typed path, by an
/// inline column that answers one, or by `first_erased` reading a row of a table lent none.
#[test]
fn the_lent_policies_alone_hand_their_columns_to_the_lent_bodies() {
    let mut arena = arena(SlotMap::<Test, u32, 4, Lent>::arena_bytes(2).unwrap());
    let lent = SlotMap::<Test, u32, 4, Lent>::lent(&mut arena, 2).unwrap();
    assert!(lent.meta.as_lent_ref().is_some() && lent.rows.lent_seq().is_some());
    // SAFETY: a table of the region policy is `ZeroEmpty`.
    let region: SlotMap<Test, u32, 4, Region> = unsafe { core::mem::zeroed() };
    assert!(region.meta.as_lent_ref().is_some() && region.rows.lent_seq().is_some());
    let mut fixed = Map::<4>::new();
    assert!(fixed.meta.as_lent_ref().is_none() && fixed.rows.lent_seq().is_none());
    let elsewhere = fixed.insert(1).unwrap();
    assert_eq!(
        region.get(elsewhere),
        None,
        "a table placed no rows finds none"
    );
}

/// A lookup of a lent table finds its row through the one body every lent table shares, by the
/// row's stride: rows of a narrow and of a wide type read back and change where they lie, a stale
/// handle and a retired row find nothing, and a pinned row is found by its pin while retired.
/// Turned red by `find_lent_row` reading the rows at a stride other than the table's, by its
/// finding a row whose generation moved, or by its finding a retired row for a lookup by handle.
#[test]
fn a_lent_tables_lookup_finds_its_rows_by_their_stride() {
    let narrow_bytes = SlotMap::<Test, u8, 4, Lent>::arena_bytes(3).unwrap();
    let wide_bytes = SlotMap::<Test, [u64; 4], 4, Lent>::arena_bytes(3).unwrap();
    let mut arena = arena(narrow_bytes + wide_bytes);
    let mut narrow = SlotMap::<Test, u8, 4, Lent>::lent(&mut arena, 3).unwrap();
    let mut wide = SlotMap::<Test, [u64; 4], 4, Lent>::lent(&mut arena, 3).unwrap();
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

/// An insert into a lent table takes its slot through the one body every lent table shares: a
/// freed slot before a new one, a new one added at the rows' stride while the rows lent last, and
/// none past them or past the limit; a slot taken and dropped unwritten is the next one taken.
/// `is_full` answers what the next insert does at each step. Turned red by `take_lent_slot`
/// adding a slot while one is free, adding one past the rows lent or the limit, or by
/// `lent_is_full` answering other than the insert after it.
#[test]
fn a_lent_tables_insert_takes_a_freed_slot_before_it_adds_one() {
    let bytes = SlotMap::<Test, [u64; 4], 4, Lent>::arena_bytes(3).unwrap();
    let mut arena = arena(bytes);
    let mut map = SlotMap::<Test, [u64; 4], 4, Lent>::lent(&mut arena, 3).unwrap();
    assert!(!map.is_full());
    let a = map.insert([1; 4]).unwrap();
    let b = map.insert([2; 4]).unwrap();
    assert_eq!(map.meta.len(), 2, "a slot is added only when none is free");
    assert_eq!(map.remove(a), Some(Removal::Taken([1; 4])));
    let c = map.insert([3; 4]).unwrap();
    assert_eq!(c.place(), a.place(), "the freed slot is taken first");
    assert_eq!(map.meta.len(), 2);

    let vacant = map.vacant().expect("a third slot is added");
    assert_eq!(vacant.handle.place(), 2);
    drop(vacant);
    assert!(!map.is_full(), "a slot dropped unwritten is free again");
    let d = map.insert([4; 4]).unwrap();
    assert_eq!(d.place(), 2, "the slot dropped unwritten is taken next");
    assert_eq!(map.meta.len(), 3);
    assert!(map.is_full());
    assert!(map.vacant().is_none(), "no slot past the rows lent");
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
        Some(c.place())
    );
}

/// A walk of a lent table steps through the one body every lent table shares, by the rows'
/// stride: the live walk finds each live row once in slot order and passes a removed and a retired
/// one, the retired walk finds the retired row alone, and either walk ends with its cursor past the
/// last slot. Turned red by `next_lent_row` reading the rows at a stride other than the table's,
/// handing a slot of another state, or not moving the cursor past the slot it hands.
#[test]
fn a_lent_tables_walk_steps_by_its_rows_stride() {
    let bytes = SlotMap::<Test, [u64; 4], 4, Lent>::arena_bytes(4).unwrap();
    let mut arena = arena(bytes);
    let mut map = SlotMap::<Test, [u64; 4], 4, Lent>::lent(&mut arena, 4).unwrap();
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

/// An entry of a lent table keeps the place of its row that the one lookup of every lent table
/// found, and reads, changes, takes and drops the row there: the neighbour of a wide row is
/// untouched, a removal hands the row back and frees its slot, a pinned row removed waits for its
/// release, and a discard drops the row where it lies. Turned red by an entry that keeps another
/// row's place than its handle's, or that takes the row out of a slot still pinned.
#[test]
fn a_lent_tables_entry_works_on_the_place_its_look_found() {
    let bytes = SlotMap::<Test, [u64; 4], 4, Lent>::arena_bytes(3).unwrap();
    let mut arena = arena(bytes);
    let mut map = SlotMap::<Test, [u64; 4], 4, Lent>::lent(&mut arena, 3).unwrap();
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
/// table by its base and stride, a growable one by the chunk the address lies in, past its first
/// chunk too. An address in a row that went, or in no row, finds nothing. Turned red by a place
/// read with another stride or base, or a chunk's rows counted from the column's first.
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

/// See [`a_row_is_found_from_an_address_inside_it`], for a growable table of several chunks.
#[cfg(feature = "alloc")]
#[test]
fn a_row_of_a_growable_table_is_found_from_an_address_inside_it() {
    let rows = CHUNK_ROWS + 3;
    let mut map = SlotMap::<Test, u32, 2, crate::bounded::Heap>::new();
    map.limit_to(rows);
    let handles: std::vec::Vec<Handle<Test>> = (0..rows)
        .map(|value| map.insert(value as u32).unwrap())
        .collect();
    for handle in [handles[0], handles[CHUNK_ROWS - 1], handles[CHUNK_ROWS + 1]] {
        let at = core::ptr::from_ref(map.get(handle).unwrap()).cast::<u8>();
        assert_eq!(map.handle_over(at), Some(handle));
    }
}
