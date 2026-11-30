// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::GetLegs;
use crate::bounded::{Arena, Lent, RowCount, ARENA_ALIGN};
use crate::wire_id::request_id_at;
use core::ptr::NonNull;

/// One block of an arena's memory, aligned as an arena's spans start.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; ARENA_ALIGN]);

/// An arena of at least `bytes` bytes over memory the test process leaks, so it outlives the
/// relation it lends.
fn arena(bytes: usize) -> Arena {
    let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
    let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds `blocks` whole
    // blocks, and is leaked, so nothing else uses it and it outlives the lent relation.
    unsafe { Arena::over(NonNull::from(region).cast::<u8>(), blocks * ARENA_ALIGN) }
}

/// A face's answer finds the get its id names on that face, and the Final of that leg ends it
/// once, handing the get back. Turned red by an answer handed to another leg's get, or a Final
/// that ends a leg twice.
#[test]
fn a_reply_finds_the_get_its_id_names_and_its_final_ends_the_leg_once() {
    let mut legs = GetLegs::<u8, u8>::default();
    let first = request_id_at(1, 0);
    assert!(legs.hold(1, first, 7));
    let second = request_id_at(1, 1);
    assert!(legs.hold(1, second, 9));
    assert_eq!(legs.get_of(1, second), Some(9));
    assert_eq!(legs.get_of(1, first), Some(7));
    assert_eq!(legs.end_leg(1, second), Some(9));
    assert_eq!(legs.end_leg(1, second), None, "its Final was taken");
    assert_eq!(legs.get_of(1, second), None);
    assert_eq!(
        legs.get_of(1, first),
        Some(7),
        "CONTROL: the other leg stands"
    );
    assert_eq!(legs.len(), 1);
}

/// A leg is named by its face and its whole id: an id held on one face names nothing on another,
/// a row held again is not named by the id of the leg it held before, and a leg an earlier end
/// moved toward the front is still found. Turned red by a find that reads no face, or compares
/// the id's row alone.
#[test]
fn a_leg_is_found_by_its_whole_id_wherever_an_earlier_end_moved_it() {
    let mut legs = GetLegs::<u8, u8>::default();
    let earlier = request_id_at(1, 0);
    assert!(legs.hold(1, earlier, 3));
    assert_eq!(legs.end_leg(1, earlier), Some(3));
    let again = request_id_at(2, 0);
    assert_eq!(again & 0xff, earlier & 0xff, "the same row");
    assert!(legs.hold(1, again, 4));
    assert_eq!(legs.get_of(1, earlier), None);
    assert_eq!(legs.get_of(1, again), Some(4));
    assert_eq!(
        legs.get_of(2, again),
        None,
        "another face holds no leg of it"
    );
    let moved = request_id_at(2, 1);
    assert!(legs.hold(1, moved, 5));
    assert_eq!(legs.end_leg(1, again), Some(4));
    assert_eq!(
        legs.get_of(1, moved),
        Some(5),
        "found past the row it lay in"
    );
}

/// A get its row retired lets go of its legs on every face and no other get's, a leg whose query
/// did not go out goes from its face alone, and a face lost ends every leg it holds, each handed
/// back once, the other faces' legs kept. Turned red by a forget that takes another get's leg, a
/// forget of one face's leg that takes another face's, or a loss that leaves a leg held, hands one
/// twice or ends another face's.
#[test]
fn a_retired_get_is_forgotten_and_a_lost_face_ends_every_leg() {
    let mut legs = GetLegs::<u8, u8>::default();
    assert!(legs.hold(1, request_id_at(1, 0), 3));
    assert!(legs.hold(1, request_id_at(1, 1), 4));
    assert!(legs.hold(2, request_id_at(1, 0), 3));
    assert_eq!(legs.forget(3), 2);
    assert_eq!(legs.forget(3), 0, "nothing of it is left");
    assert_eq!(legs.get_of(1, request_id_at(1, 1)), Some(4));
    assert!(legs.hold(2, request_id_at(1, 1), 4));
    assert_eq!(legs.forget_on(2, 4), 1, "the unsent leg on face 2");
    assert_eq!(
        legs.get_of(1, request_id_at(1, 1)),
        Some(4),
        "face 1's stays"
    );
    assert!(legs.hold(1, request_id_at(2, 1), 6));
    assert!(legs.hold(2, request_id_at(2, 1), 6));
    let mut ended = std::vec::Vec::new();
    legs.end_every_leg_of(1, |get| ended.push(get));
    assert_eq!(ended, [4, 6]);
    assert_eq!(legs.len(), 1, "face 2's leg stays");
    assert_eq!(legs.end_leg(1, request_id_at(1, 1)), None);
    assert_eq!(legs.get_of(2, request_id_at(2, 1)), Some(6));
}

/// The legs of faces that went are let go of without an end handed back, and the faces kept keep
/// theirs. Turned red by a let-go that keeps a gone face's leg or takes a kept face's.
#[test]
fn the_legs_of_faces_that_went_are_let_go_of() {
    let mut legs = GetLegs::<u8, u8>::default();
    assert!(legs.hold(1, request_id_at(1, 0), 3));
    assert!(legs.hold(2, request_id_at(1, 0), 3));
    assert!(legs.hold(3, request_id_at(1, 0), 3));
    legs.let_go_of(|face| face != 1);
    assert_eq!(legs.len(), 1);
    assert_eq!(legs.get_of(1, request_id_at(1, 0)), Some(3));
}

/// A relation lent one row holds one leg and refuses the next, which takes the row once it is
/// free. Turned red by a relation that holds past its rows or keeps a row its leg left.
#[test]
fn a_table_lent_one_row_refuses_a_second_leg_until_the_first_ends() {
    let mut arena = arena(GetLegs::<u8, u8, Lent>::arena_bytes(1).expect("one row"));
    let mut legs = GetLegs::<u8, u8, Lent>::lent(&mut arena, 1).expect("one row");
    assert!(legs.has_room());
    assert!(legs.hold(1, request_id_at(1, 0), 1));
    assert!(!legs.has_room());
    assert!(!legs.hold(2, request_id_at(1, 1), 2), "no row is free");
    assert_eq!(legs.end_leg(1, request_id_at(1, 0)), Some(1));
    assert!(
        legs.hold(2, request_id_at(2, 0), 2),
        "the row is free again"
    );
}

/// A relation of a kind of get bound below the queries' (`N`, a liveliness snapshot's) is lent
/// its bound's rows and refused one past them, and its region rows are that bound's. Turned red by
/// a relation bound by `MAX_PENDING_QUERIES` whatever its kind, which lends the row past `N` and
/// lays out the queries' rows.
#[test]
fn a_table_of_legs_is_bound_by_its_kind_of_get() {
    use crate::bounded::Region;
    const N: usize = 1;
    let bytes = GetLegs::<u8, u8, Lent, N>::arena_bytes(N + 1).expect("two rows");
    let mut past = arena(bytes);
    assert!(GetLegs::<u8, u8, Lent, N>::lent(&mut past, N + 1).is_err());
    let mut within = arena(bytes);
    let mut legs = GetLegs::<u8, u8, Lent, N>::lent(&mut within, N).expect("the bound's rows");
    assert!(legs.hold(1, request_id_at(1, 0), 1));
    assert!(
        !legs.hold(1, request_id_at(1, 1), 2),
        "no row past the bound"
    );
    let lines = GetLegs::<u8, u8, Region, N>::places(0, 64, RowCount::LivelinessGets);
    assert_eq!(lines.seq_lines()[0].room as usize, N);
}

/// A leg owing a Final of each of a group's members ends at the last of them, handed back once,
/// and a Final past the last finds nothing; a leg owing none is not held. Turned red by a leg that
/// ends at its first Final (`end_leg` not counting), or by one held owing none.
#[test]
fn a_leg_owing_several_finals_ends_at_its_last() {
    let mut legs = GetLegs::<u8, u8>::default();
    let id = request_id_at(1, 0);
    assert!(legs.hold_owing(1, id, 5, 3));
    assert_eq!(legs.end_leg(1, id), None, "two Finals are still owed");
    assert_eq!(legs.get_of(1, id), Some(5));
    assert_eq!(legs.end_leg(1, id), None, "one Final is still owed");
    assert_eq!(legs.end_leg(1, id), Some(5), "the last Final ends the leg");
    assert_eq!(
        legs.end_leg(1, id),
        None,
        "a Final past the last finds nothing"
    );
    assert!(legs.is_empty());
    assert!(
        !legs.hold_owing(1, request_id_at(2, 0), 6, 0),
        "a leg owing none"
    );
    assert!(legs.is_empty());
}

/// A relation counted one row holds one leg and refuses the next, which takes the row once it is
/// free. Turned red by a counted relation that holds past its count.
#[cfg(feature = "alloc")]
#[test]
fn a_table_counted_one_row_refuses_a_second_leg_until_the_first_ends() {
    let mut legs = GetLegs::<u8, u8, crate::bounded::OnUse>::counted(1);
    assert!(legs.hold(1, request_id_at(1, 0), 1));
    assert!(!legs.hold(2, request_id_at(1, 1), 2), "past the count");
    assert_eq!(legs.end_leg(1, request_id_at(1, 0)), Some(1));
    assert!(
        legs.hold(2, request_id_at(2, 0), 2),
        "the row is free again"
    );
}

/// The description of a relation of the region policy names its legs' rows at the build's bound,
/// the relation inside itself and the rows inside the rows laid out for them, and no handle to the
/// key arena, lent by a plan the count it is described with. Turned red by a line of the wrong
/// bound, rows placed outside `GetLegsRows`, or a line a plan lends the build's bound.
#[test]
fn region_legs_describe_their_rows_inside_their_rows() {
    use crate::bounded::Region;
    const AT: usize = 64;
    const ROWS: usize = AT + core::mem::size_of::<GetLegs<u8, u8, Region>>();
    let lines = GetLegs::<u8, u8, Region>::places(AT, ROWS, RowCount::Queries);
    let seqs = lines.seq_lines();
    assert_eq!(seqs.len(), super::GET_LEGS_LINES);
    assert_eq!(seqs[0].room as usize, crate::caps::MAX_PENDING_QUERIES);
    assert_eq!(
        seqs[0].count,
        RowCount::Queries,
        "a plan lends it its kind's count"
    );
    assert_eq!(lines.key_lines().len(), 0, "a leg keeps no key");
    let end = ROWS + core::mem::size_of::<super::GetLegsRows<u8, u8>>();
    assert!(
        (AT..ROWS).contains(&(seqs[0].seq as usize)),
        "the relation lies in itself"
    );
    assert!(
        (ROWS..end).contains(&(seqs[0].rows as usize)),
        "its rows lie in their rows"
    );
}
