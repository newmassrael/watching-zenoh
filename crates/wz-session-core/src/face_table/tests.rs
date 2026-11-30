// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use core::cell::Cell;
use std::rc::Rc;

/// A face's row in the table's tests: a tag, and a count of the drops of the values it shares.
struct Row {
    tag: u32,
    dropped: Rc<Cell<u32>>,
}

impl Drop for Row {
    fn drop(&mut self) {
        self.dropped.set(self.dropped.get() + 1);
    }
}

type Place = FacePlace<Row, u8>;

/// One block of an arena's memory, aligned as an arena's spans start.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; ARENA_ALIGN]);

/// An arena of `bytes` bytes over zeroed memory the test process leaks, and where it starts.
fn arena(bytes: usize) -> (Arena, *const u8) {
    let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
    let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
    let base = NonNull::from(region).cast::<u8>();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, holds `blocks` whole blocks, and is leaked,
    // so nothing else uses it and it outlives the table.
    let arena = unsafe { Arena::over(base, blocks * ARENA_ALIGN) };
    (arena, base.as_ptr().cast_const())
}

/// Take place `at` for a face of `kind` whose row is tagged `tag`: whether it was taken, and
/// whether its maker ran.
fn put<S: PlaceStore<Place>, const N: usize>(
    table: &mut FaceTable<Place, S, N>,
    at: usize,
    kind: FaceKind,
    tag: u32,
    dropped: &Rc<Cell<u32>>,
) -> (bool, bool) {
    let mut ran = false;
    // SAFETY: the maker writes the place whole.
    let taken = unsafe {
        table.take(at, kind, |place, _| {
            ran = true;
            place.write(FacePlace {
                row: Row {
                    tag,
                    dropped: Rc::clone(dropped),
                },
                told: 0,
            });
        })
    }
    .is_some();
    (taken, ran)
}

/// A place is held once, read by its place while held, and its value dropped where it lies as
/// its face goes, the place free again; the table drops what it still holds. Turned red by a
/// place taken twice, a maker run for a held place, a value left undropped by `let_go` or by the
/// table's drop, or a freed place still read.
#[test]
fn a_place_is_held_once_and_its_value_dropped_as_its_face_goes() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = Strided::<Place>::lent(&mut lender, 3, 0).expect("the arena has the spans");
    let mut table = FaceTable::<Place, _, 3>::over(store);
    assert_eq!(table.places(), 3);
    assert_eq!(
        put(&mut table, 0, FaceKind::Dial, 10, &dropped),
        (true, true)
    );
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 11, &dropped),
        (true, true)
    );
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 12, &dropped),
        (false, false),
        "a held place is not taken again, its maker not run"
    );
    assert_eq!(
        put(&mut table, 3, FaceKind::Taken, 13, &dropped),
        (false, false)
    );
    assert_eq!(table.get(1).map(|place| place.row.tag), Some(11));
    assert_eq!(
        table.taken().collect::<std::vec::Vec<_>>(),
        [(0, FaceKind::Dial), (1, FaceKind::Taken)]
    );
    assert!(table.let_go(1));
    assert_eq!(dropped.get(), 1, "the face's value dropped where it lay");
    assert!(table.get(1).is_none() && table.kind(1).is_none());
    assert!(!table.let_go(1), "a free place holds nothing to let go");
    assert_eq!(
        put(&mut table, 1, FaceKind::Attached, 14, &dropped),
        (true, true)
    );
    drop(table);
    assert_eq!(
        dropped.get(),
        3,
        "the table drops the values it still holds"
    );
}

/// A place lent as a span of the arena is written only when a face takes it: the spans of the
/// places no face took stay as the arena was handed, all zero. The CONTROL is the taken place's
/// span, which its value wrote. Turned red by places that are not one span each, apart, or by a
/// table that writes a place before a face takes it.
#[test]
fn a_place_no_face_takes_leaves_its_span_untouched() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, base) = arena(4096);
    let extra = 64;
    let stride = Arena::span(core::mem::size_of::<Place>() + extra).expect("small");
    let store = Strided::<Place>::lent(&mut lender, 3, extra).expect("the arena has the spans");
    let mut table = FaceTable::<Place, _, 3>::over(store);
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 7, &dropped),
        (true, true)
    );
    let span = |at: usize| {
        // SAFETY: the span lies in the leaked arena, `stride` bytes from the one before.
        unsafe { core::slice::from_raw_parts(base.add(at * stride), stride) }
    };
    assert!(
        span(1).iter().any(|byte| *byte != 0),
        "CONTROL: the taken place"
    );
    assert!(span(0).iter().all(|byte| *byte == 0), "the place before it");
    assert!(span(2).iter().all(|byte| *byte == 0), "the place after it");
    drop(table);
}

/// A table of fewer kinds than its store has places holds no place past them. Turned red by a
/// table that reads its places' count off the store alone.
#[test]
fn a_table_holds_no_place_past_its_kinds() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = Strided::<Place>::lent(&mut lender, 3, 0).expect("the arena has the spans");
    let mut table = FaceTable::<Place, _, 2>::over(store);
    assert_eq!(table.places(), 2);
    assert_eq!(
        put(&mut table, 2, FaceKind::Taken, 1, &dropped),
        (false, false)
    );
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 1, &dropped),
        (true, true),
        "CONTROL"
    );
}

/// An allocated place is made at its first take alone and kept: the places no face took have no
/// allocation. Turned red by a store that makes every place when it is counted, or one that makes
/// a place again for a later face.
#[cfg(feature = "alloc")]
#[test]
fn an_allocated_place_is_made_at_its_first_take_alone() {
    let dropped = Rc::new(Cell::new(0));
    let store = Allocated::<Place>::counted(3).expect("the host has the memory");
    let mut table = FaceTable::<Place, _, 3>::over(store);
    assert!(
        table.store.made(2).is_none(),
        "CONTROL: made by no take yet"
    );
    assert_eq!(
        put(&mut table, 2, FaceKind::Group, 5, &dropped),
        (true, true)
    );
    let made = table.store.made(2);
    assert!(made.is_some());
    assert!(table.store.made(0).is_none() && table.store.made(1).is_none());
    assert!(table.let_go(2));
    assert_eq!(
        put(&mut table, 2, FaceKind::Taken, 6, &dropped),
        (true, true)
    );
    assert_eq!(
        table.store.made(2),
        made,
        "the place made once serves the next face"
    );
    assert_eq!(table.get(2).map(|place| place.row.tag), Some(6));
}

/// A split hands out the value of one place to write and those of the other held places to read,
/// in place order, never the split one or a free one. Turned red by a split that hands its own
/// place among the others, or a free place's bytes.
#[test]
fn a_split_hands_out_one_place_and_reads_the_others_held() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = Strided::<Place>::lent(&mut lender, 4, 0).expect("the arena has the spans");
    let mut table = FaceTable::<Place, _, 4>::over(store);
    for (at, tag) in [(0, 10), (1, 11), (3, 13)] {
        assert_eq!(
            put(&mut table, at, FaceKind::Taken, tag, &dropped),
            (true, true)
        );
    }
    let (place, beside) = table.split_mut(1).expect("a held place");
    place.row.tag = 21;
    let others: std::vec::Vec<u32> = beside.map(|other| other.row.tag).collect();
    assert_eq!(
        others,
        [10, 13],
        "the others held, the free place 2 passed over"
    );
    assert_eq!(table.get(1).map(|place| place.row.tag), Some(21));
    assert!(table.split_mut(2).is_none(), "a free place splits nothing");
}

/// A table made by a maker hands it to each taker of a place, which makes the place's value with
/// it: what makes each face's row is the table's own. Turned red by a take that hands no maker, or
/// another than the table's.
#[test]
fn a_take_is_handed_the_tables_maker() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = Strided::<Place>::lent(&mut lender, 2, 0).expect("the arena has the spans");
    let mut table = FaceTable::<Place, _, 2, u32>::made_by(store, 40);
    for at in [0, 1] {
        // SAFETY: the maker writes the place whole.
        let made = unsafe {
            table.take(at, FaceKind::Taken, |place, made: &mut u32| {
                *made += 1;
                place.write(FacePlace {
                    row: Row {
                        tag: *made,
                        dropped: Rc::clone(&dropped),
                    },
                    told: 0,
                });
            })
        };
        assert!(made.is_some());
    }
    assert_eq!(*table.maker(), 42, "the table's maker made both");
    assert_eq!(table.get(0).map(|place| place.row.tag), Some(41));
    assert_eq!(table.get(1).map(|place| place.row.tag), Some(42));
    *table.maker_mut() = 0;
    assert_eq!(*table.maker(), 0);
}
