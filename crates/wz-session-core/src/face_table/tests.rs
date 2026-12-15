// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use crate::bounded::{Arena, ARENA_ALIGN};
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

/// `places` places of `arena`, each a place and `extra` bytes after it on the arena's alignment, one
/// after another: the store a session's set source hands a face table (`Strided::over`).
fn strided(arena: &mut Arena, places: usize, extra: usize) -> Strided<Place> {
    let stride = Arena::span(core::mem::size_of::<Place>() + extra).expect("a place's span");
    let base = arena
        .lend_span(stride.checked_mul(places))
        .expect("the arena has the spans");
    // SAFETY: the span is the arena's next, lent to nothing before, starting on `ARENA_ALIGN`, which
    // is at least a place's alignment, `stride` bytes for each of `places` places, each at least a
    // place's size; the arena's memory is leaked, so it stays where it is past the store.
    unsafe { Strided::over(base, stride, places) }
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
                up: FaceUp::default(),
                record: (),
            });
        })
    }
    .is_some();
    (taken, ran)
}

/// Every held place is walked to write, in place order and each once, a free place passed over;
/// what the walk writes is what the place holds after, and the walk to read and the walk beside a
/// split place step through the same places. Turned red by a walk that hands out a free place, one
/// place twice, or the places out of order (`next_held`), or by a walk beside a split place that
/// hands that place out too.
#[test]
fn every_held_place_is_walked_to_write_in_place_order() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 4, 0);
    let mut table = FaceTable::<Place, _, 4>::over(store);
    for (at, tag) in [(0, 10), (1, 11), (3, 13)] {
        assert_eq!(
            put(&mut table, at, FaceKind::Taken, tag, &dropped),
            (true, true)
        );
    }
    let walked: std::vec::Vec<(usize, u32)> = table
        .held_places_mut()
        .map(|(at, place)| {
            place.told += 1;
            (at, place.row.tag)
        })
        .collect();
    assert_eq!(
        walked,
        [(0, 10), (1, 11), (3, 13)],
        "the free place passed over"
    );
    assert_eq!(
        table.get(3).map(|place| place.told),
        Some(1),
        "the walk wrote it"
    );
    assert!(table.get(2).is_none(), "CONTROL: place 2 holds nothing");
    let read: std::vec::Vec<(usize, u32)> = table
        .held_places()
        .map(|(at, place)| (at, place.row.tag))
        .collect();
    assert_eq!(read, [(0, 10), (1, 11), (3, 13)], "the walk to read");
    let (split, beside) = table.split_mut(1).expect("place 1 is held");
    assert_eq!(split.row.tag, 11);
    let beside: std::vec::Vec<u32> = beside.map(|place| place.row.tag).collect();
    assert_eq!(beside, [10, 13], "the places beside the split one");
}

/// The table's column of kinds ends at the last place held, whatever places the build has: a walk
/// of the held places reads none past it, and a place past it is free and is taken. Turned red by
/// a column made whole with the table (`FaceTable::write_in`), or left as long as it was when its
/// last face goes (`FaceTable::release`).
#[test]
fn the_kinds_end_at_the_last_place_held() {
    let dropped = Rc::new(Cell::new(0));
    // A place's size is the build's: a build with more of a face's state has larger places.
    let place = Arena::span(core::mem::size_of::<Place>()).expect("a place's span");
    let (mut lender, _) = arena(64 * place);
    let store = strided(&mut lender, 64, 0);
    let mut table = FaceTable::<Place, _, 64>::over(store);
    assert_eq!((table.kinds.len(), table.places()), (0, 64));
    assert_eq!(table.held_places().count(), 0);
    for (at, kind, ends) in [
        (0, FaceKind::Dial, 1),
        (5, FaceKind::Taken, 6),
        (2, FaceKind::Taken, 6),
    ] {
        assert_eq!(put(&mut table, at, kind, 10, &dropped), (true, true));
        assert_eq!(table.kinds.len(), ends, "place {at} taken");
    }
    assert!(table.kind(5).is_some() && table.kind(6).is_none());
    assert_eq!(table.places(), 64, "a place past the column is free still");
    assert!(table.let_go(2));
    assert_eq!(table.kinds.len(), 6, "a place let go before the last held");
    assert!(table.let_go(5));
    assert_eq!(table.kinds.len(), 1, "the dial role's is the last held");
    assert!(!table.let_go(5), "a free place past the column");
    assert_eq!(
        put(&mut table, 63, FaceKind::Taken, 12, &dropped),
        (true, true),
        "the last place there is"
    );
    assert_eq!(
        put(&mut table, 64, FaceKind::Taken, 13, &dropped),
        (false, false),
        "no place past it"
    );
    let walked: std::vec::Vec<usize> = table.held_places().map(|(at, _)| at).collect();
    assert_eq!(walked, [0, 63]);
    drop(table);
    assert_eq!(dropped.get(), 4, "each value once");
}

/// A place is held once, read by its place while held, and its value dropped where it lies as
/// its face goes, the place free again; the table drops what it still holds. Turned red by a
/// place taken twice, a maker run for a held place, a value left undropped by `let_go` or by the
/// table's drop, or a freed place still read.
#[test]
fn a_place_is_held_once_and_its_value_dropped_as_its_face_goes() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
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

/// The dial role's place is not let go: its value and its kind stay, and the table's drop drops
/// it once. The CONTROL is a taken place let go beside it. Turned red by a `let_go` that reads no
/// kind (`FaceTable::let_go`), or by a drop that leaves the dial role's place undropped.
#[test]
fn the_dial_roles_place_is_kept_until_the_table_goes() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 2, 0);
    let mut table = FaceTable::<Place, _, 2>::over(store);
    assert_eq!(
        put(&mut table, 0, FaceKind::Dial, 10, &dropped),
        (true, true)
    );
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 11, &dropped),
        (true, true)
    );
    assert!(!table.let_go(0), "the dial role's place is refused");
    assert_eq!(dropped.get(), 0, "its value is not dropped");
    assert_eq!(table.kind(0), Some(FaceKind::Dial));
    assert_eq!(table.get(0).map(|place| place.row.tag), Some(10));
    assert!(table.let_go(1), "CONTROL: a taken place goes");
    assert_eq!(dropped.get(), 1);
    drop(table);
    assert_eq!(
        dropped.get(),
        2,
        "the table's drop drops the dial role's value once"
    );
}

/// The first free place past the dial role's is where a face taken beside it goes: the dial role's
/// place is never handed out, even free, a held place is passed over, a place let go is handed out
/// again, and a table every place of which is held hands out none. Turned red by a search that
/// starts at the dial role's place or hands out a held one (`FaceTable::first_free_place`).
#[test]
fn the_first_free_place_past_the_dial_roles_is_handed_out() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3>::over(store);
    assert_eq!(
        table.first_free_place(),
        Some(1),
        "the dial role's place is not handed out, even free"
    );
    assert_eq!(
        put(&mut table, 0, FaceKind::Dial, 10, &dropped),
        (true, true)
    );
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 11, &dropped),
        (true, true)
    );
    assert_eq!(
        table.first_free_place(),
        Some(2),
        "a held place is passed over"
    );
    assert_eq!(
        put(&mut table, 2, FaceKind::Taken, 12, &dropped),
        (true, true)
    );
    assert_eq!(table.first_free_place(), None, "every place is held");
    assert!(table.let_go(1));
    assert_eq!(
        table.first_free_place(),
        Some(1),
        "a place let go is handed out again"
    );
}

/// A table every place of which is held refuses a take at each place, past them too, and runs no
/// maker, so the parts a maker would have moved in stay the caller's. The CONTROL is the same take
/// once a place is free. Turned red by a take that runs its maker for a held place
/// (`FaceTable::take`).
#[test]
fn a_full_table_refuses_a_face_and_leaves_its_parts_with_the_caller() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3>::over(store);
    for (at, kind) in [
        (0, FaceKind::Dial),
        (1, FaceKind::Taken),
        (2, FaceKind::Group),
    ] {
        assert_eq!(put(&mut table, at, kind, 10, &dropped), (true, true));
    }
    let take_with_parts =
        |table: &mut FaceTable<Place, Strided<Place>, 3>, at: usize, parts: &mut Option<Row>| {
            // SAFETY: the maker writes the place whole.
            unsafe {
                table.take(at, FaceKind::Taken, |place, _| {
                    place.write(FacePlace {
                        row: parts.take().expect("the parts are handed once"),
                        told: 0,
                        up: FaceUp::default(),
                        record: (),
                    });
                })
            }
            .is_some()
        };
    let mut parts = Some(Row {
        tag: 20,
        dropped: Rc::clone(&dropped),
    });
    for at in 0..4 {
        assert!(
            !take_with_parts(&mut table, at, &mut parts),
            "place {at} refused"
        );
        assert!(
            parts.is_some(),
            "the parts are still the caller's after place {at}"
        );
    }
    assert_eq!(dropped.get(), 0, "nothing was dropped by a refusal");
    assert!(table.let_go(1));
    assert!(
        take_with_parts(&mut table, 1, &mut parts) && parts.is_none(),
        "CONTROL: a free place takes the parts"
    );
    assert_eq!(table.get(1).map(|place| place.row.tag), Some(20));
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
    let store = strided(&mut lender, 3, extra);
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
    let store = strided(&mut lender, 3, 0);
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
    let store = Allocated::<Place, 3>::counted(3);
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

/// A place made ahead is the place its fill takes, and the fill asks the heap for nothing; a full
/// heap refuses the making with nothing made, and a place past the places is refused. A take of a
/// place made ahead does not make it again. Turned red by a `make_place` that answers a place without
/// the store's, or one past the table's, a fill that asks the store again or leaves the kind
/// unset, or a take that makes its place again.
#[cfg(feature = "alloc")]
#[test]
fn a_place_made_ahead_is_filled_with_no_memory() {
    let dropped = Rc::new(Cell::new(0));
    let mut table = FaceTable::<Place, _, 3>::over(Allocated::<Place, 3>::counted(3));
    let refused = crate::test_heap::refused(|| table.make_place(0).is_none());
    assert!(refused, "a full heap refuses the place");
    assert!(table.store.made(0).is_none(), "the refusal made nothing");
    assert!(
        table.make_place(3).is_none(),
        "a place past the places is refused"
    );
    let made = table
        .make_place(0)
        .expect("CONTROL: the heap gives the place");
    let place = table.store.made(0);
    assert!(place.is_some(), "the place is made before its fill");
    let tag = crate::test_heap::refused(|| {
        // SAFETY: the place was made by this table and no face took it; the maker writes it whole.
        let filled = unsafe {
            table.fill(made, FaceKind::Dial, |at, _| {
                at.write(FacePlace {
                    row: Row {
                        tag: 7,
                        dropped: Rc::clone(&dropped),
                    },
                    told: 0,
                    up: FaceUp::default(),
                    record: (),
                });
            })
        };
        filled.row.tag
    });
    assert_eq!(tag, 7, "the fill asks the heap for nothing");
    assert_eq!(table.store.made(0), place, "the fill takes the place made");
    assert_eq!(table.kind(0), Some(FaceKind::Dial));
    assert_eq!(table.get(0).map(|place| place.row.tag), Some(7));
    // The take of a place another made ahead takes no memory either.
    assert!(table.make_place(1).is_some());
    let taken = crate::test_heap::refused(|| put(&mut table, 1, FaceKind::Taken, 8, &dropped));
    assert_eq!(taken, (true, true), "the take asks the heap for nothing");
}

/// A store of the build's bound that made no place is all zero bytes, and takes no memory until a
/// face first takes a place; one counted under the bound holds that count, a place past it refused;
/// a full heap refuses a place as a value, the store left with none made. Turned red by a count
/// kept as itself (zero bytes a store of no places), a column taken when the store is counted, a
/// place past the count made, or a refused allocation that aborts.
#[cfg(feature = "alloc")]
#[test]
fn an_allocated_store_of_the_bound_is_zero_bytes_and_takes_memory_at_its_first_place() {
    let at_bound = Allocated::<Place, 4>::counted(4);
    // SAFETY: the store is plain bytes for this read: a column's pointer, length and lowered count.
    let bytes = unsafe {
        core::slice::from_raw_parts(
            (&at_bound as *const Allocated<Place, 4>).cast::<u8>(),
            core::mem::size_of::<Allocated<Place, 4>>(),
        )
    };
    assert!(
        bytes.iter().all(|byte| *byte == 0),
        "the bound is zero bytes"
    );
    assert_eq!(at_bound.places(), 4);
    // SAFETY: `Allocated` is `ZeroEmpty`: all zero bytes are a valid store of the bound.
    let mut zeroed: Allocated<Place, 4> = unsafe { core::mem::zeroed() };
    assert_eq!(zeroed.places(), 4);
    assert!(!zeroed.places.holds_rows(), "CONTROL: no place, no memory");
    assert!(zeroed.place(3).is_some());
    assert!(
        zeroed.places.holds_rows(),
        "the first place took the column"
    );
    assert!(zeroed.made(3).is_some() && zeroed.made(0).is_none());

    let mut lowered = Allocated::<Place, 4>::counted(2);
    assert_eq!(lowered.places(), 2);
    assert!(lowered.place(2).is_none(), "past the count");
    assert!(
        !lowered.places.holds_rows(),
        "a refused place takes no column"
    );
    assert!(lowered.place(1).is_some(), "CONTROL: within the count");
    assert_eq!(Allocated::<Place, 4>::counted(9).places(), 4, "held to N");

    let mut full = Allocated::<Place, 4>::counted(4);
    let refused = crate::test_heap::refused(|| full.place(0).is_none());
    assert!(refused, "a full heap refuses the column");
    assert!(!full.places.holds_rows());
    assert!(full.made(0).is_none());
    let mut placed = Allocated::<Place, 4>::counted(4);
    assert!(placed.place(0).is_some(), "CONTROL: the column taken");
    let refused = crate::test_heap::refused(|| placed.place(1).is_none());
    assert!(refused, "a full heap refuses the place");
    assert!(placed.made(1).is_none() && placed.made(0).is_some());
}

/// A split hands out the value of one place to write and those of the other held places to read,
/// in place order, never the split one or a free one. Turned red by a split that hands its own
/// place among the others, or a free place's bytes.
#[test]
fn a_split_hands_out_one_place_and_reads_the_others_held() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 4, 0);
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
    let store = strided(&mut lender, 2, 0);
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
                    up: FaceUp::default(),
                    record: (),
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

/// The facts a peer `n` of a test said of itself: a zid of `n`s, and port `n`.
fn facts(n: u8) -> PeerFacts {
    PeerFacts {
        zid: SessionZid::from([n; 4]),
        addr: SocketAddr::from(([10, 0, 0, n], u16::from(n))),
        whatami: WhatAmI::Peer,
    }
}

/// Take place `at` of a table of peers for a group's face, its row tagged `tag`.
fn put_group<
    S: PlaceStore<Place>,
    const N: usize,
    const PN: usize,
    const FN: usize,
    P: Storage,
    G: TableGrowth,
>(
    table: &mut FaceTable<Place, S, N, (), PeerRows<PN, FN, P, G>>,
    at: usize,
    dropped: &Rc<Cell<u32>>,
) {
    // SAFETY: the maker writes the place whole.
    let made = unsafe {
        table.take(at, FaceKind::Group, |place, _| {
            place.write(FacePlace {
                row: Row {
                    tag: 0,
                    dropped: Rc::clone(dropped),
                },
                told: 0,
                up: FaceUp::default(),
                record: (),
            });
        })
    };
    assert!(made.is_some(), "a free place");
}

/// A table written where it lies holds no face and no peer, has its store's places up to its
/// kinds, refuses a place past them, and its drop lets go of every place it holds, the last of its
/// kinds among them. Turned red by a table written holding a kind or a peer, by a drop that walks
/// fewer places than its kinds hold (`Drop for FaceTable`), or by places other than the store's
/// held to the kinds' count (`FaceTable::places`).
#[test]
fn a_table_written_in_place_holds_nothing_and_its_drop_lets_every_place_go() {
    type Table = FaceTable<Place, Strided<Place>, 3, (), PeerRows<4, 3>>;
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 4, 0);
    let mut place = std::boxed::Box::new(MaybeUninit::<Table>::uninit());
    // SAFETY: the box's place is a whole table's, aligned, and holds nothing.
    unsafe {
        Table::write_in(
            NonNull::from(&mut *place).cast(),
            store,
            (),
            PeerRows::default(),
        )
    };
    // SAFETY: the table was written whole above.
    let table = unsafe { place.assume_init_mut() };
    assert_eq!(
        table.places(),
        3,
        "the store's four places, held to the three kinds"
    );
    assert_eq!(table.taken().count(), 0, "no place held");
    assert!(
        table.add_peer(2, facts(1)).is_none(),
        "no face to hold a peer"
    );
    put_group(table, 0, &dropped);
    put_group(table, 2, &dropped);
    assert!(
        table.add_peer(2, facts(1)).is_some(),
        "CONTROL: a held face's peer"
    );
    // SAFETY: the maker is never run, the place being past the kinds.
    let past = unsafe { table.take(3, FaceKind::Taken, |_, _| unreachable!("past the kinds")) };
    assert!(past.is_none(), "the store's fourth place is past the kinds");
    assert_eq!(dropped.get(), 0, "CONTROL: nothing dropped while held");
    // SAFETY: the table stands in the box's place and is dropped once.
    unsafe { place.assume_init_drop() };
    assert_eq!(
        dropped.get(),
        2,
        "each held place, the last of the kinds among them"
    );
}

/// A face's peers are rows of the table chained from the face's place, walked in the order they
/// came; a walk resumes past a peer that went meanwhile; a peer's key names nothing once it went,
/// even when another peer takes its row; another face's peer is not dropped through this one; a
/// peer past the rows is refused; and a face's peers go with it. Turned red by a walk in another
/// order, a cursor lost with the peer it named, a key that names a row's next peer, or peers left
/// behind their face.
#[test]
fn a_faces_peers_are_walked_in_the_order_they_came_and_go_with_it() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3, (), PeerRows<4, 3>>::made_by(store, ());
    assert!(
        table.add_peer(1, facts(1)).is_none(),
        "no face holds the place"
    );
    put_group(&mut table, 1, &dropped);
    put_group(&mut table, 2, &dropped);
    let a = table.add_peer(1, facts(1)).expect("a free row");
    let b = table.add_peer(2, facts(2)).expect("a free row");
    let c = table.add_peer(1, facts(3)).expect("a free row");
    let ports = |table: &FaceTable<Place, _, 3, (), PeerRows<4, 3>>, at| {
        table
            .peers_of(at)
            .map(|(_, facts)| facts.addr.port())
            .collect::<std::vec::Vec<_>>()
    };
    assert_eq!(ports(&table, 1), [1, 3], "in the order they came");
    assert_eq!(ports(&table, 2), [2]);
    assert_eq!(table.next_peer_after(1, None).map(|(id, _)| id), Some(a));
    assert!(!table.drop_peer(1, b), "another face's peer");
    assert!(table.drop_peer(1, a));
    assert_eq!(
        table.next_peer_after(1, Some(a)).map(|(id, _)| id),
        Some(c),
        "the walk resumes past the peer that went"
    );
    assert!(table.peer(a).is_none() && !table.drop_peer(1, a));
    let d = table.add_peer(2, facts(4)).expect("the row the peer left");
    assert!(
        table.peer(a).is_none(),
        "a key of a peer that went names nothing"
    );
    assert_eq!(table.peer(d).map(|facts| facts.addr.port()), Some(4));
    assert_eq!(ports(&table, 2), [2, 4]);
    assert!(
        table.add_peer(2, facts(5)).is_some(),
        "CONTROL: the last row"
    );
    assert!(table.add_peer(2, facts(6)).is_none(), "past the rows");
    assert!(table.let_go(2));
    assert!(ports(&table, 2).is_empty(), "the face's peers went with it");
    assert!(table.peer(b).is_none() && table.peer(d).is_none());
    assert_eq!(ports(&table, 1), [3], "the other face's stay");
}

/// A face's first peer from an arrival is its first standing peer that came at or after it, read
/// off that face's peers alone: the peer at the arrival itself, past a peer that went, none past
/// the last and none at a place no face holds; and a walk past a peer resumes at the next. Turned
/// red by a read that takes only peers after the arrival, one that reads another face's peers or a
/// peer that went, or one that reads the face's last peer rather than its first.
#[test]
fn a_faces_first_peer_from_an_arrival_is_its_first_standing_peer_at_or_after_it() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3, (), PeerRows<4, 3>>::made_by(store, ());
    put_group(&mut table, 1, &dropped);
    put_group(&mut table, 2, &dropped);
    let a = table.add_peer(1, facts(1)).expect("a free row");
    let b = table.add_peer(2, facts(2)).expect("a free row");
    let c = table.add_peer(1, facts(3)).expect("a free row");
    let d = table.add_peer(1, facts(4)).expect("a free row");
    let first = |table: &FaceTable<Place, _, 3, (), PeerRows<4, 3>>, at, from| {
        table.peer_from(at, from).map(|(id, _)| id)
    };
    assert_eq!(first(&table, 1, 0), Some(a), "the first of all");
    assert_eq!(
        first(&table, 1, a.arrival()),
        Some(a),
        "the peer at the arrival"
    );
    assert_eq!(
        first(&table, 1, b.arrival()),
        Some(c),
        "past another face's peer"
    );
    assert_eq!(first(&table, 2, a.arrival()), Some(b), "that face's own");
    assert_eq!(
        first(&table, 2, c.arrival()),
        None,
        "none of that face after it"
    );
    assert_eq!(
        first(&table, 1, d.arrival() + 1),
        None,
        "none past the last"
    );
    assert_eq!(first(&table, 0, 0), None, "no face holds the place");
    assert!(table.drop_peer(1, c));
    assert_eq!(
        first(&table, 1, b.arrival()),
        Some(d),
        "past the peer that went"
    );
    assert_eq!(
        table.next_peer_after(1, Some(a)).map(|(id, _)| id),
        Some(d),
        "a walk past a peer resumes at the next that stands"
    );
    assert_eq!(table.next_peer_after(1, Some(d)).map(|(id, _)| id), None);
}

/// A peer's arrival and departure are held untold in its row, stamped in the one order of the
/// faces' changes, and taken out in that order; a peer that went is walked no more but keeps its
/// row until its departure is told, which frees it. Turned red by a peer's change stamped apart
/// from the faces' order, a gone peer still walked, or a gone peer's row freed before its departure
/// is told, or kept after.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
#[test]
fn a_peers_changes_are_told_in_order_and_a_gone_peer_waits_for_its_departure() {
    use crate::face_plane::{FacePlane, UntoldChange};
    use crate::plane_lock::StdLocks;
    // SAFETY: the box's place is valid for writes of the plane, which stays there.
    let plane: alloc::boxed::Box<FacePlane<StdLocks>> = crate::plane_lock::boxed_at(|at| unsafe {
        FacePlane::init_at(at, crate::face_plane::WatchQuotas::UNBOUNDED)
    });
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3, (), PeerRows<4, 3>>::made_by(store, ());
    put_group(&mut table, 1, &dropped);
    let a = table.add_peer(1, facts(1)).expect("a free row");
    let b = table.add_peer(1, facts(2)).expect("a free row");
    assert!(
        table.first_untold_peer().is_none(),
        "CONTROL: nothing untold"
    );
    assert!(table.peer_came(a, &*plane) && table.peer_came(b, &*plane));
    assert_eq!(table.first_untold_peer().map(|(_, id)| id), Some(a));
    assert!(table.depart_peer(1, a, &*plane));
    assert!(table.peer(a).is_none(), "a peer that went stands no more");
    let walked: std::vec::Vec<u16> = table
        .peers_of(1)
        .map(|(_, facts)| facts.addr.port())
        .collect();
    assert_eq!(walked, [2], "and is walked no more");
    assert!(matches!(
        table.take_peer_untold(a),
        Some((UntoldChange::Came(_), facts)) if facts.addr.port() == 1
    ));
    assert_eq!(
        table.first_untold_peer().map(|(_, id)| id),
        Some(b),
        "the arrival stamped before the departure"
    );
    assert!(matches!(
        table.take_peer_untold(b),
        Some((UntoldChange::Came(_), _))
    ));
    assert_eq!(table.first_untold_peer().map(|(_, id)| id), Some(a));
    assert!(matches!(
        table.take_peer_untold(a),
        Some((UntoldChange::Went(()), _))
    ));
    assert!(table.first_untold_peer().is_none());
    assert!(table.take_peer_untold(a).is_none(), "its row went with it");
    let c = table
        .add_peer(1, facts(3))
        .expect("the row the gone peer left");
    assert_ne!(c, a);
    assert!(
        !table.depart_peer(1, a, &*plane),
        "a key of a peer that went names nothing"
    );
}

/// Every peer of a face whose session ended goes: where something can watch the faces, each
/// departure is held untold and its row kept until it is told; where nothing can, each row is
/// freed at once. Another face's peers stay. Turned red by a peer left standing, a departure not
/// held where something watches, or a row kept where nothing does (`FaceTable::peers_went`).
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
#[test]
fn a_faces_peers_all_go_held_untold_where_watched_and_freed_where_not() {
    use crate::face_plane::{FacePlane, UntoldChange};
    use crate::plane_lock::StdLocks;
    // SAFETY: the box's place is valid for writes of the plane, which stays there.
    let plane: alloc::boxed::Box<FacePlane<StdLocks>> = crate::plane_lock::boxed_at(|at| unsafe {
        FacePlane::init_at(at, crate::face_plane::WatchQuotas::UNBOUNDED)
    });
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3, (), PeerRows<4, 3>>::made_by(store, ());
    put_group(&mut table, 1, &dropped);
    put_group(&mut table, 2, &dropped);
    let a = table.add_peer(1, facts(1)).expect("a free row");
    let b = table.add_peer(1, facts(2)).expect("a free row");
    let c = table.add_peer(2, facts(3)).expect("a free row");
    table.peers_went(1, &*plane);
    assert!(
        table.peers_of(1).next().is_none(),
        "every peer of the face went"
    );
    assert!(table.peer(a).is_none() && table.peer(b).is_none());
    assert_eq!(
        table.peer(c).map(|facts| facts.addr.port()),
        Some(3),
        "another face's peer stays"
    );
    assert!(
        matches!(table.take_peer_untold(a), Some((UntoldChange::Went(()), _))),
        "a departure held untold where something watches"
    );
    assert!(matches!(
        table.take_peer_untold(b),
        Some((UntoldChange::Went(()), _))
    ));
    table.peers_went(2, &());
    assert!(table.peers_of(2).next().is_none());
    assert!(
        table.take_peer_untold(c).is_none(),
        "where nothing can watch, the row is freed at once"
    );
}

/// A peer's row answers the face place it is a peer of while the row is held, and nothing once it
/// went; another face's peer answers its own place. Turned red by a place read off another row, or
/// answered for a peer whose row is freed.
#[test]
fn a_peer_answers_the_place_of_its_face_while_its_row_is_held() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3, (), PeerRows<4, 3>>::made_by(store, ());
    put_group(&mut table, 1, &dropped);
    put_group(&mut table, 2, &dropped);
    let a = table.add_peer(1, facts(1)).expect("a free row");
    let b = table.add_peer(2, facts(2)).expect("a free row");
    assert_eq!(table.peer_place(a), Some(1));
    assert_eq!(table.peer_place(b), Some(2), "each peer its own face's");
    assert!(table.drop_peer(1, a));
    assert_eq!(table.peer_place(a), None, "a peer whose row is freed");
    let c = table.add_peer(2, facts(3)).expect("the row the peer left");
    assert_eq!(
        table.peer_place(a),
        None,
        "a key of a peer that went names nothing, though another peer took its row"
    );
    assert_eq!(table.peer_place(c), Some(2));
}

/// A face's peers as the changes taken out of their rows announced them, in the order they came:
/// a peer whose arrival is untold is not one yet, a peer that went whose departure alone is untold
/// still is and still answers its face's place, and a standing peer with nothing untold is one;
/// once the departure is told the peer is none. Turned red by a walk that reads the peers as they
/// stand rather than as announced, one that drops a gone peer before its departure is told, or one
/// in another order.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
#[test]
fn a_faces_peers_are_walked_as_their_changes_announced_them() {
    use crate::face_plane::FacePlane;
    use crate::plane_lock::StdLocks;
    // SAFETY: the box's place is valid for writes of the plane, which stays there.
    let plane: alloc::boxed::Box<FacePlane<StdLocks>> = crate::plane_lock::boxed_at(|at| unsafe {
        FacePlane::init_at(at, crate::face_plane::WatchQuotas::UNBOUNDED)
    });
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3, (), PeerRows<4, 3>>::made_by(store, ());
    put_group(&mut table, 1, &dropped);
    let a = table.add_peer(1, facts(1)).expect("a free row");
    let b = table.add_peer(1, facts(2)).expect("a free row");
    let c = table.add_peer(1, facts(3)).expect("a free row");
    assert!(
        table.peer_came(a, &*plane) && table.peer_came(b, &*plane) && table.peer_came(c, &*plane)
    );
    assert!(table.take_peer_untold(a).is_some(), "a's arrival told");
    assert!(table.take_peer_untold(c).is_some(), "c's arrival told");
    assert!(table.depart_peer(1, c, &*plane));
    let announced = |table: &FaceTable<Place, _, 3, (), PeerRows<4, 3>>| {
        table
            .announced_peers_of(1)
            .map(|(_, facts)| facts.addr.port())
            .collect::<std::vec::Vec<_>>()
    };
    let standing: std::vec::Vec<u16> = table
        .peers_of(1)
        .map(|(_, facts)| facts.addr.port())
        .collect();
    assert_eq!(standing, [1, 2], "CONTROL: as they stand, b and not c");
    assert_eq!(
        announced(&table),
        [1, 3],
        "as announced: a, c gone untold, not b whose arrival is untold"
    );
    assert_eq!(
        table.peer_place(c),
        Some(1),
        "a gone peer's departure is untold"
    );
    assert!(table.take_peer_untold(b).is_some(), "b's arrival told");
    assert!(matches!(
        table.take_peer_untold(c),
        Some((UntoldChange::Went(()), _))
    ));
    assert_eq!(announced(&table), [1, 2], "b announced, c's departure told");
    assert_eq!(table.peer_place(c), None, "its row went with its departure");
}

/// A face's standing peer is found by the address it speaks from, on that face alone: another
/// face's peer of the same address, and one that went, are not found there. Turned red by a find
/// that reads every face's peers, or one that finds a peer after it went.
#[test]
fn a_faces_peer_is_found_by_its_address_on_that_face_alone() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3, (), PeerRows<4, 3>>::made_by(store, ());
    put_group(&mut table, 1, &dropped);
    put_group(&mut table, 2, &dropped);
    let a = table.add_peer(1, facts(1)).expect("a free row");
    let b = table.add_peer(1, facts(2)).expect("a free row");
    let other = table.add_peer(2, facts(1)).expect("a free row");
    let addr = facts(1).addr;
    assert_eq!(table.peer_by_addr(1, addr), Some(a));
    assert_eq!(table.peer_by_addr(2, addr), Some(other), "each face's own");
    assert_eq!(table.peer_by_addr(1, facts(2).addr), Some(b));
    assert_eq!(
        table.peer_by_addr(1, facts(9).addr),
        None,
        "an address no peer speaks from"
    );
    assert!(table.drop_peer(1, a));
    assert_eq!(table.peer_by_addr(1, addr), None, "a peer that went");
    assert_eq!(
        table.peer_by_addr(2, addr),
        Some(other),
        "CONTROL: the other face's stays"
    );
}

/// A table that grows past the rows its policy gave takes a peer past them in a grown row, chained
/// after the face's others, found by its key and its address, and freed for the next peer; a table
/// that does not grow refuses that peer. Turned red by a `free_row` that refuses where the table
/// grows, a grown row read at another index than the one its key names (`PeerRows::slot`), or a
/// grown row freed and not taken again.
#[cfg(feature = "alloc")]
#[test]
fn a_table_that_grows_takes_a_peer_past_its_rows() {
    use crate::table_growth::GrowingTable;
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut fixed = FaceTable::<Place, _, 3, (), PeerRows<2, 3>>::made_by(store, ());
    put_group(&mut fixed, 1, &dropped);
    assert!(fixed.add_peer(1, facts(1)).is_some());
    assert!(fixed.add_peer(1, facts(2)).is_some());
    assert!(
        fixed.add_peer(1, facts(3)).is_none(),
        "CONTROL: a fixed table refuses a peer past its rows"
    );

    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table =
        FaceTable::<Place, _, 3, (), PeerRows<2, 3, Profile, GrowingTable>>::made_by(store, ());
    put_group(&mut table, 1, &dropped);
    let first = table.add_peer(1, facts(1)).expect("a row the policy gave");
    let _ = table.add_peer(1, facts(2)).expect("the second");
    let grown = table.add_peer(1, facts(3)).expect("a row grown past them");
    assert_eq!(peer_ports(&table, 1), [1, 2, 3], "chained after the others");
    assert_eq!(table.peer(grown).map(|facts| facts.addr.port()), Some(3));
    assert_eq!(table.peer_place(grown), Some(1));
    assert_eq!(table.peer_by_addr(1, facts(3).addr), Some(grown));
    assert!(table.drop_peer(1, grown));
    assert_eq!(table.peer(grown), None, "the grown row's peer went");
    let again = table
        .add_peer(1, facts(4))
        .expect("the grown row taken again");
    assert_eq!(peer_ports(&table, 1), [1, 2, 4]);
    assert!(table.drop_peer(1, first));
    assert_eq!(peer_ports(&table, 1), [2, 4]);
    assert_eq!(table.peer(again).map(|facts| facts.addr.port()), Some(4));
}

/// The ports of the peers of face place `at` that stand, in the order they came.
fn peer_ports<
    S: PlaceStore<Place>,
    const N: usize,
    const PN: usize,
    const FN: usize,
    P: Storage,
    G: TableGrowth,
>(
    table: &FaceTable<Place, S, N, (), PeerRows<PN, FN, P, G>>,
    at: usize,
) -> std::vec::Vec<u16> {
    table
        .peers_of(at)
        .map(|(_, facts)| facts.addr.port())
        .collect()
}

/// A chain of peers is held by a face from its first peer to its last, not kept for each place: a
/// table of one chain over three places holds one face's peers at once and refuses another face's
/// first peer while it does, and that face takes the chain once the last peer of the first went,
/// by its drop or with its face. Turned red by a chain kept at each place (`PeerRows::add` reading
/// the place as the chain), or a chain kept after its face's last peer went (`PeerRows::free`) or
/// after its face went (`PeerRows::let_go_of`).
#[test]
fn a_face_holds_a_chain_of_peers_from_its_first_peer_to_its_last() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3, (), PeerRows<4, 1>>::made_by(store, ());
    put_group(&mut table, 1, &dropped);
    put_group(&mut table, 2, &dropped);
    let a = table.add_peer(2, facts(1)).expect("the free chain");
    let b = table.add_peer(2, facts(2)).expect("the face's own chain");
    assert!(
        table.add_peer(1, facts(3)).is_none(),
        "the one chain is face 2's"
    );
    assert!(table.drop_peer(2, a));
    assert!(
        table.add_peer(1, facts(3)).is_none(),
        "CONTROL: face 2 holds a peer still"
    );
    assert!(table.drop_peer(2, b));
    let c = table
        .add_peer(1, facts(3))
        .expect("the chain face 2's last peer gave back");
    assert!(
        table.add_peer(2, facts(4)).is_none(),
        "the one chain is face 1's"
    );
    assert_eq!(peer_ports(&table, 1), [3]);
    assert!(peer_ports(&table, 2).is_empty());
    assert!(table.let_go(1));
    assert!(table.peer(c).is_none(), "face 1's peer went with it");
    table
        .add_peer(2, facts(4))
        .expect("the chain face 1 gave back as it went");
    assert_eq!(peer_ports(&table, 2), [4]);
}

/// The rows of a face table's peers lie apart from the table, lent from the session's arena, so the
/// table is the same value whatever rows its peers may take; a row is written only as a peer takes
/// it, the rows past the most peers held staying as the arena was handed; a peer past the rows the
/// open lent is refused though the build's bound is far past them, and a row a peer freed is taken
/// again. Turned red by peer rows held inline in the table (its size then grows with `PN`), by
/// rows written before a peer takes them (`PeerRows::free_row`), or by a table that takes a row
/// past its lend.
#[test]
fn a_face_tables_peer_rows_lie_apart_and_are_written_as_peers_take_them() {
    type Lots = PeerRows<1024, 3, Lent>;
    type Few = PeerRows<4, 3, Lent>;
    assert_eq!(
        core::mem::size_of::<FaceTable<Place, Strided<Place>, 3, (), Lots>>(),
        core::mem::size_of::<FaceTable<Place, Strided<Place>, 3, (), Few>>(),
        "the table is the same value whatever rows its peers may take"
    );
    let dropped = Rc::new(Cell::new(0));
    let lent_rows = 3;
    let row = Lots::ROW_BYTES;
    let (mut arena, base) = arena(4096 + lent_rows * row);
    let mut lend = TableLender::new(&mut arena);
    let peers = Lots::lent(&mut lend, lent_rows);
    lend.finish().expect("the arena has the rows");
    let store = strided(&mut arena, 3, 0);
    let mut table = FaceTable::<Place, _, 3, (), Lots>::made_with(store, (), peers);
    // SAFETY: the rows are the first span of the leaked arena, lent before the places.
    let rows = || unsafe { core::slice::from_raw_parts(base, lent_rows * row) };
    put_group(&mut table, 1, &dropped);
    assert!(
        rows().iter().all(|byte| *byte == 0),
        "no row written before a peer comes"
    );
    table.add_peer(1, facts(1)).expect("a lent row");
    let (first, past) = rows().split_at(row);
    assert!(
        first.iter().any(|byte| *byte != 0),
        "CONTROL: the first peer's row written"
    );
    assert!(
        past.iter().all(|byte| *byte == 0),
        "the rows past the peers held are not"
    );
    let b = table.add_peer(1, facts(2)).expect("a lent row");
    table.add_peer(1, facts(3)).expect("the last lent row");
    assert!(
        table.add_peer(1, facts(4)).is_none(),
        "past the rows the open lent, under the build's bound"
    );
    assert!(table.drop_peer(1, b));
    table
        .add_peer(1, facts(5))
        .expect("the row the peer that went freed");
    assert_eq!(peer_ports(&table, 1), [1, 3, 5]);
}

/// A table whose arena has no room for its peers' rows is lent none and the lend keeps the
/// refusal: the open that asked them refuses. Turned red by a lend that hands out rows past the
/// arena, or one that forgets it refused.
#[test]
fn a_face_tables_peer_rows_past_the_arena_are_refused() {
    let (mut arena, _) = arena(PeerRows::<64, 3, Lent>::ROW_BYTES);
    let mut lend = TableLender::new(&mut arena);
    let peers = PeerRows::<64, 3, Lent>::lent(&mut lend, 2);
    assert!(lend.finish().is_err(), "two rows past an arena of one");
    assert!(peers.rows.is_empty() && peers.rows.free_slots() == 0);
}

/// A face table's peer rows taken on use take no memory until the first peer comes, then the rows
/// of their count at once, and refuse a peer past the count. Turned red by rows taken when the
/// table is counted, or a count the table does not hold its peers to.
#[cfg(feature = "alloc")]
#[test]
fn a_face_tables_peer_rows_taken_on_use_take_memory_at_the_first_peer() {
    let dropped = Rc::new(Cell::new(0));
    let store = Allocated::<Place, 3>::counted(3);
    let mut table = FaceTable::<Place, _, 3, (), PeerRows<64, 3, OnUse>>::made_with(
        store,
        (),
        PeerRows::counted(2),
    );
    put_group(&mut table, 1, &dropped);
    assert!(
        !table.peers.rows.holds_rows(),
        "CONTROL: no peer, no memory taken"
    );
    table.add_peer(1, facts(1)).expect("a counted row");
    assert!(
        table.peers.rows.holds_rows(),
        "the first peer took the rows"
    );
    table.add_peer(1, facts(2)).expect("the last counted row");
    assert!(table.add_peer(1, facts(3)).is_none(), "past the count");
    assert_eq!(peer_ports(&table, 1), [1, 2]);
}
