// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::{asks, GetKind, GetLegs, LegChain, LegChains, LegFaces, LegHeads, Legs, OwnQueryables};
use crate::bounded::{Arena, Lent, Profile, RowCount, ARENA_ALIGN};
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

/// The chains of the faces of a test, as the faces' rows hold them: face `n` is the `n`th; a face
/// past them holds none.
#[derive(Default)]
struct Faces([LegChain; 4]);

impl Faces {
    fn of(&mut self, face: u8) -> &mut LegChain {
        &mut self.0[usize::from(face)]
    }
}

impl LegChains<u8> for Faces {
    fn chain_of(&mut self, face: u8) -> Option<&mut LegChain> {
        self.0.get_mut(usize::from(face))
    }
}

/// A face's answer finds the get its id names on that face, and the Final of that leg ends it
/// once, handing the get back. Turned red by an answer handed to another leg's get, or a Final
/// that ends a leg twice.
#[test]
fn a_reply_finds_the_get_its_id_names_and_its_final_ends_the_leg_once() {
    let mut legs = GetLegs::<u8, u8>::default();
    let mut faces = Faces::default();
    let first = request_id_at(1, 0);
    assert!(legs.hold(faces.of(1), 1, first, 7));
    let second = request_id_at(1, 1);
    assert!(legs.hold(faces.of(1), 1, second, 9));
    assert_eq!(legs.get_of(faces.of(1), second), Some(9));
    assert_eq!(legs.get_of(faces.of(1), first), Some(7));
    assert_eq!(legs.end_leg(faces.of(1), second), Some(9));
    assert_eq!(
        legs.end_leg(faces.of(1), second),
        None,
        "its Final was taken"
    );
    assert_eq!(legs.get_of(faces.of(1), second), None);
    assert_eq!(
        legs.get_of(faces.of(1), first),
        Some(7),
        "CONTROL: the other leg stands"
    );
    assert_eq!(legs.len(), 1);
}

/// A leg is named by its face's chain and its whole id: an id held on one face names nothing on
/// another, a row held again is not named by the id of the leg it held before, and a leg past an
/// earlier end in its chain is still found. Turned red by a find that walks another face's legs,
/// compares the id's row alone, or loses the chain past a leg it took out.
#[test]
fn a_leg_is_found_by_its_faces_chain_and_its_whole_id() {
    let mut legs = GetLegs::<u8, u8>::default();
    let mut faces = Faces::default();
    let earlier = request_id_at(1, 0);
    assert!(legs.hold(faces.of(1), 1, earlier, 3));
    assert_eq!(legs.end_leg(faces.of(1), earlier), Some(3));
    let again = request_id_at(2, 0);
    assert_eq!(again & 0xff, earlier & 0xff, "the same row");
    assert!(legs.hold(faces.of(1), 1, again, 4));
    assert_eq!(legs.get_of(faces.of(1), earlier), None);
    assert_eq!(legs.get_of(faces.of(1), again), Some(4));
    assert_eq!(
        legs.get_of(faces.of(2), again),
        None,
        "another face holds no leg of it"
    );
    let later = request_id_at(2, 1);
    assert!(legs.hold(faces.of(1), 1, later, 5));
    let last = request_id_at(2, 2);
    assert!(legs.hold(faces.of(1), 1, last, 6));
    assert_eq!(
        legs.end_leg(faces.of(1), later),
        Some(5),
        "from the chain's middle"
    );
    assert_eq!(
        legs.get_of(faces.of(1), again),
        Some(4),
        "past the leg taken out"
    );
    assert_eq!(legs.get_of(faces.of(1), last), Some(6));
}

/// A row a leg left is taken by the next leg before the relation grows, whatever face holds it.
/// Turned red by a release that does not keep the row free, which grows the rows to a leg's every
/// hold.
#[test]
fn a_row_a_leg_left_is_taken_by_the_next_leg() {
    let mut arena = arena(GetLegs::<u8, u8, Lent>::arena_bytes(2).expect("two rows"));
    let mut legs = GetLegs::<u8, u8, Lent>::lent(&mut arena, 2).expect("two rows");
    let mut faces = Faces::default();
    for n in 0..8 {
        let id = request_id_at(n, 0);
        assert!(legs.hold(faces.of(1), 1, id, 1), "hold {n}");
        assert!(legs.hold(faces.of(2), 2, id, 2), "hold {n}");
        assert!(!legs.has_room(), "both rows hold a leg");
        assert_eq!(legs.end_leg(faces.of(1), id), Some(1));
        assert_eq!(legs.end_leg(faces.of(2), id), Some(2));
        assert!(faces.of(1).is_empty() && faces.of(2).is_empty());
    }
    assert!(legs.is_empty());
}

/// A get its row retired lets go of its legs on every face, each out of its face's chain, and no
/// other get's; a leg whose query did not go out goes from its face alone; and a face lost ends
/// every leg it holds, each handed back once, its chain left empty, the other faces' legs kept.
/// Turned red by a forget that takes another get's leg or leaves a leg in its chain, a forget of
/// one face's leg that takes another face's, or a loss that leaves a leg held, hands one twice,
/// or ends another face's.
#[test]
fn a_retired_get_is_forgotten_and_a_lost_face_ends_every_leg() {
    let mut legs = GetLegs::<u8, u8>::default();
    let mut faces = Faces::default();
    assert!(legs.hold(faces.of(1), 1, request_id_at(1, 0), 3));
    assert!(legs.hold(faces.of(1), 1, request_id_at(1, 1), 4));
    assert!(legs.hold(faces.of(2), 2, request_id_at(1, 0), 3));
    assert_eq!(legs.forget(3, &mut faces), 2);
    assert_eq!(legs.forget(3, &mut faces), 0, "nothing of it is left");
    assert_eq!(legs.get_of(faces.of(1), request_id_at(1, 0)), None);
    assert!(faces.of(2).is_empty(), "face 2's chain held its leg alone");
    assert_eq!(legs.get_of(faces.of(1), request_id_at(1, 1)), Some(4));
    assert!(legs.hold(faces.of(2), 2, request_id_at(1, 1), 4));
    assert_eq!(
        legs.forget_on(faces.of(2), 4),
        1,
        "the unsent leg on face 2"
    );
    assert_eq!(
        legs.get_of(faces.of(1), request_id_at(1, 1)),
        Some(4),
        "face 1's stays"
    );
    assert!(legs.hold(faces.of(1), 1, request_id_at(2, 1), 6));
    assert!(legs.hold(faces.of(2), 2, request_id_at(2, 1), 6));
    let mut ended = std::vec::Vec::new();
    legs.end_every_leg_of(faces.of(1), |get| ended.push(get));
    ended.sort_unstable();
    assert_eq!(ended, [4, 6]);
    assert!(faces.of(1).is_empty(), "the lost face's chain is empty");
    assert_eq!(legs.len(), 1, "face 2's leg stays");
    assert_eq!(legs.end_leg(faces.of(1), request_id_at(1, 1)), None);
    assert_eq!(legs.get_of(faces.of(2), request_id_at(2, 1)), Some(6));
}

/// The legs of faces that went are let go of without an end handed back, and the faces kept keep
/// theirs. Turned red by a let-go that keeps a gone face's leg or takes a kept face's.
#[test]
fn the_legs_of_faces_that_went_are_let_go_of() {
    let mut legs = GetLegs::<u8, u8>::default();
    let mut faces = Faces::default();
    assert!(legs.hold(faces.of(1), 1, request_id_at(1, 0), 3));
    assert!(legs.hold(faces.of(2), 2, request_id_at(1, 0), 3));
    assert!(legs.hold(faces.of(3), 3, request_id_at(1, 0), 3));
    legs.let_go_of(|face| face != 1);
    assert_eq!(legs.len(), 1);
    assert_eq!(legs.get_of(faces.of(1), request_id_at(1, 0)), Some(3));
}

/// A relation lent one row holds one leg and refuses the next, which takes the row once it is
/// free. Turned red by a relation that holds past its rows or keeps a row its leg left.
#[test]
fn a_table_lent_one_row_refuses_a_second_leg_until_the_first_ends() {
    let mut arena = arena(GetLegs::<u8, u8, Lent>::arena_bytes(1).expect("one row"));
    let mut legs = GetLegs::<u8, u8, Lent>::lent(&mut arena, 1).expect("one row");
    let mut faces = Faces::default();
    assert!(legs.has_room());
    assert!(legs.hold(faces.of(1), 1, request_id_at(1, 0), 1));
    assert!(!legs.has_room());
    assert!(
        !legs.hold(faces.of(2), 2, request_id_at(1, 1), 2),
        "no row is free"
    );
    assert!(faces.of(2).is_empty(), "a leg refused is in no chain");
    assert_eq!(legs.end_leg(faces.of(1), request_id_at(1, 0)), Some(1));
    assert!(
        legs.hold(faces.of(2), 2, request_id_at(2, 0), 2),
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
    let mut faces = Faces::default();
    assert!(legs.hold(faces.of(1), 1, request_id_at(1, 0), 1));
    assert!(
        !legs.hold(faces.of(1), 1, request_id_at(1, 1), 2),
        "no row past the bound"
    );
    let lines = GetLegs::<u8, u8, Region, N>::places(0, 64, RowCount::LivelinessGets);
    assert_eq!(lines.seq_lines()[0].room as usize, N);
}

/// Relations of two kinds typed with one bound are each laid out and lent their own kind's rows:
/// the description of a relation of bound `N` over `ROWS` rows names `ROWS`, its rows inside a
/// `GetLegsRows` of `ROWS`, and a plan lends it at most those, refusing the leg past them. Turned
/// red by a description that names the type's bound (`places_of` reading `N`), which would lay
/// out or lend a relation more rows than its kind's.
#[test]
fn a_relation_typed_with_a_wider_bound_is_laid_out_its_own_rows() {
    use crate::bounded::Region;
    const N: usize = 8;
    const ROWS: usize = 2;
    const AT: usize = 64;
    const AFTER: usize = AT + core::mem::size_of::<GetLegs<u8, u8, Region, N>>();
    let lines = GetLegs::<u8, u8, Region, N>::places_of::<ROWS>(AT, AFTER, RowCount::Queries);
    let seqs = lines.seq_lines();
    assert_eq!(seqs[0].room as usize, ROWS, "its own rows, not the bound's");
    assert_eq!(
        GetLegs::<u8, u8, Region, N>::places(AT, AFTER, RowCount::Queries).seq_lines()[0].room
            as usize,
        N,
        "CONTROL: the bound's own description names the bound"
    );
    let end = AFTER + core::mem::size_of::<super::GetLegsRows<u8, u8, ROWS>>();
    assert!(
        (AFTER..end).contains(&(seqs[0].rows as usize)),
        "its rows lie in rows of its own count"
    );
    let bytes = GetLegs::<u8, u8, Lent, N>::arena_bytes(ROWS + 1).expect("three rows");
    let mut lender = arena(bytes);
    let lines = GetLegs::<u8, u8, Lent, N>::places_of::<ROWS>(0, 0, RowCount::Queries);
    assert_eq!(
        lines.seq_lines()[0].room as usize,
        ROWS,
        "a plan lends it at most its kind's rows"
    );
    let mut legs = GetLegs::<u8, u8, Lent, N>::lent(&mut lender, ROWS).expect("its rows");
    let mut faces = Faces::default();
    for (at, face) in [(0, 1), (1, 2)] {
        assert!(legs.hold(faces.of(face), face, request_id_at(1, at), 1));
    }
    assert!(
        !legs.hold(faces.of(3), 3, request_id_at(1, 2), 1),
        "no row past its kind's"
    );
}

/// A leg owing a Final of each of a group's members ends at the last of them, handed back once,
/// and a Final past the last finds nothing; a leg owing none is not held. Turned red by a leg that
/// ends at its first Final (`end_leg` not counting), or by one held owing none.
#[test]
fn a_leg_owing_several_finals_ends_at_its_last() {
    let mut legs = GetLegs::<u8, u8>::default();
    let mut faces = Faces::default();
    let id = request_id_at(1, 0);
    assert!(legs.hold_owing(faces.of(1), 1, id, 5, 3));
    assert_eq!(
        legs.end_leg(faces.of(1), id),
        None,
        "two Finals are still owed"
    );
    assert_eq!(legs.get_of(faces.of(1), id), Some(5));
    assert_eq!(
        legs.end_leg(faces.of(1), id),
        None,
        "one Final is still owed"
    );
    assert_eq!(
        legs.end_leg(faces.of(1), id),
        Some(5),
        "the last Final ends the leg"
    );
    assert_eq!(
        legs.end_leg(faces.of(1), id),
        None,
        "a Final past the last finds nothing"
    );
    assert!(legs.is_empty());
    assert!(
        !legs.hold_owing(faces.of(1), 1, request_id_at(2, 0), 6, 0),
        "a leg owing none"
    );
    assert!(legs.is_empty());
    assert!(faces.of(1).is_empty());
}

/// A relation counted one row holds one leg and refuses the next, which takes the row once it is
/// free. Turned red by a counted relation that holds past its count.
#[cfg(feature = "alloc")]
#[test]
fn a_table_counted_one_row_refuses_a_second_leg_until_the_first_ends() {
    let mut legs = GetLegs::<u8, u8, crate::bounded::OnUse>::counted(1);
    let mut faces = Faces::default();
    assert!(legs.hold(faces.of(1), 1, request_id_at(1, 0), 1));
    assert!(
        !legs.hold(faces.of(2), 2, request_id_at(1, 1), 2),
        "past the count"
    );
    assert_eq!(legs.end_leg(faces.of(1), request_id_at(1, 0)), Some(1));
    assert!(
        legs.hold(faces.of(2), 2, request_id_at(2, 0), 2),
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

/// The heads of a face's chains in the legs part's tests: its queries' and its snapshots'.
#[derive(Default)]
struct Heads {
    queries: LegChain,
    snapshots: LegChain,
}

impl LegHeads for Heads {
    fn queries(&mut self) -> &mut LegChain {
        &mut self.queries
    }

    fn snapshots(&mut self) -> Option<&mut LegChain> {
        Some(&mut self.snapshots)
    }
}

/// The key the session's own queryables are asked under in the legs part's tests.
const OWN: u8 = 9;

/// A face table of four faces, 0 to 3, as the legs part reaches it: `OWN` names the session's own
/// queryables, and any other key past them a face the table does not hold.
#[derive(Default)]
struct Table([Heads; 4]);

impl LegFaces<u8> for Table {
    type Heads = Heads;

    fn heads_of(&mut self, face: u8) -> Option<&mut Heads> {
        self.0.get_mut(usize::from(face))
    }

    fn holds(&self, face: u8) -> bool {
        usize::from(face) < self.0.len()
    }

    fn is_own(face: u8) -> bool {
        face == OWN
    }
}

/// A legs part of both kinds and of the session's own queryables holds each leg on the chain its
/// kind names in the face's row, a query of its own queryables on its own chain, and nothing on a
/// face the table does not hold; a retired get takes every leg it had with it, its own one too.
/// Turned red by a snapshot held on the face's query chain, a snapshot asked of the session's own
/// queryables, or a retired get's own leg left held.
#[test]
fn the_legs_part_holds_each_kind_on_the_chain_its_kind_names() {
    let mut legs =
        Legs::<u8, u8, Profile, 8, GetLegs<u8, u8, Profile, 8>, OwnQueryables>::default();
    let mut table = Table::default();
    let id = request_id_at(1, 0);
    assert!(legs.has_room(GetKind::Query) && legs.has_room(GetKind::Snapshot));
    assert!(legs.hold(GetKind::Query, &mut table, 1, id, 7, 1));
    assert!(legs.hold(GetKind::Snapshot, &mut table, 1, id, 8, 1));
    assert_eq!(legs.queries.get_of(&table.0[1].queries, id), Some(7));
    assert_eq!(
        legs.snapshots.get_of(&table.0[1].snapshots, id),
        Some(8),
        "the snapshot on the face's snapshot chain"
    );
    assert!(
        legs.hold(GetKind::Query, &mut table, OWN, id, 7, 1),
        "a query of the session's own queryables"
    );
    assert!(
        !legs.hold(GetKind::Snapshot, &mut table, OWN, id, 8, 1),
        "no snapshot is asked of them"
    );
    assert_eq!(legs.own_get_of(id), Some(7));
    assert!(
        !legs.hold(GetKind::Query, &mut table, 5, id, 7, 1),
        "a face the table does not hold"
    );
    assert!(asks(&table, OWN) && asks(&table, 1) && !asks(&table, 5));
    assert_eq!(legs.forget_on(GetKind::Snapshot, &mut table, 1, 8), 1);
    legs.forget(7, &mut table);
    assert!(legs.queries.is_empty(), "every leg of the retired get");
    assert_eq!(legs.end_own_leg(id), None, "its own leg went with it");
}

/// A legs part that keeps no relation of snapshots and no chain of the session's own queryables
/// holds neither, and still holds a query on a face (the CONTROL), which the face's loss ends.
/// Turned red by a snapshot written to the face's chain, or a leg of the session's own held where
/// it has no queryable of its own.
#[test]
fn a_legs_part_with_no_snapshots_and_no_own_queryables_holds_neither() {
    let mut legs = Legs::<u8, u8, Profile, 8>::default();
    let mut table = Table::default();
    let id = request_id_at(1, 0);
    assert!(!legs.has_room(GetKind::Snapshot));
    assert!(!legs.hold(GetKind::Snapshot, &mut table, 1, id, 8, 1));
    assert!(table.0[1].snapshots.is_empty());
    assert!(!legs.hold(GetKind::Query, &mut table, OWN, id, 7, 1));
    assert!(
        legs.hold(GetKind::Query, &mut table, 1, id, 7, 1),
        "CONTROL"
    );
    let mut ended = 0;
    legs.end_every_leg_of(&mut table.0[1], |_| ended += 1);
    assert_eq!(ended, 1, "the face's loss ends its one leg");
    assert!(legs.queries.is_empty());
}

/// The legs part walks each kind of leg over its own relation: a get retired forgets its legs of
/// both kinds, a leg that did not go out is let go of from the chain its kind and face name (none
/// for a snapshot of the session's own queryables, or on a face the table does not hold), and a
/// face lost or gone ends or lets go of its legs of both kinds. Turned red by a walk that reads one
/// relation for both kinds (the snapshot left held, or a query let go of as a snapshot), or by a
/// leg of the session's own queryables let go of from a face's chain.
#[test]
fn the_legs_part_walks_each_kind_over_its_own_relation() {
    let mut legs =
        Legs::<u8, u8, Profile, 8, GetLegs<u8, u8, Profile, 8>, OwnQueryables>::default();
    let mut table = Table::default();
    let id = request_id_at(1, 0);
    assert!(legs.hold(GetKind::Query, &mut table, OWN, id, 7, 1));
    assert_eq!(
        legs.forget_on(GetKind::Snapshot, &mut table, OWN, 7),
        0,
        "no snapshot is held on the session's own queryables"
    );
    assert_eq!(
        legs.forget_on(GetKind::Query, &mut table, 5, 7),
        0,
        "a face the table does not hold"
    );
    assert_eq!(legs.forget_on(GetKind::Query, &mut table, OWN, 7), 1);
    assert_eq!(legs.own_get_of(id), None, "its own leg is let go of");
    assert!(legs.queries.is_empty());

    assert!(legs.hold(GetKind::Query, &mut table, 1, id, 7, 1));
    assert!(legs.hold(GetKind::Query, &mut table, 2, id, 7, 1));
    assert!(legs.hold(GetKind::Snapshot, &mut table, 1, id, 7, 1));
    assert_eq!(
        legs.forget_on(GetKind::Snapshot, &mut table, 2, 7),
        0,
        "face 2 holds the get's query leg, no snapshot leg"
    );
    legs.forget(7, &mut table);
    assert!(legs.queries.is_empty() && legs.snapshots.is_empty());
    assert!(table.0[1].queries.is_empty() && table.0[1].snapshots.is_empty());
    assert!(table.0[2].queries.is_empty());

    assert!(legs.hold(GetKind::Query, &mut table, 3, id, 4, 1));
    assert!(legs.hold(GetKind::Snapshot, &mut table, 3, id, 5, 1));
    let mut ended = std::vec::Vec::new();
    legs.end_every_leg_of(&mut table.0[3], |get| ended.push(get));
    ended.sort_unstable();
    assert_eq!(ended, [4, 5], "one end for each kind's leg");
    assert!(table.0[3].queries.is_empty() && table.0[3].snapshots.is_empty());
    assert!(legs.queries.is_empty() && legs.snapshots.is_empty());

    assert!(legs.hold(GetKind::Query, &mut table, 0, id, 4, 1));
    assert!(legs.hold(GetKind::Snapshot, &mut table, 0, id, 5, 1));
    assert!(legs.hold(GetKind::Query, &mut table, 1, id, 4, 1));
    legs.let_go_of(|face| face == 0);
    assert_eq!(
        legs.queries.len(),
        1,
        "the query leg on the face that stays"
    );
    assert!(
        legs.snapshots.is_empty(),
        "the snapshot leg of the face that went"
    );
}
