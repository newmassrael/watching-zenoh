// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Finals the query plane holds, lent by an arena: held or refused, and the place each query's
//! row keeps.

use super::*;
use crate::bounded::{BoundedVec, Lent, OnUse};
use crate::plane_lock::StdLocks;
use crate::query_rows::tests::holds;
use crate::round::RoundCalls;

/// A plane over `holds`, made in a box of its own.
fn plane<C: PlaneCalls>(holds: FinalHolds<C::TablePolicy>) -> alloc::boxed::Box<QueryPlane<C>> {
    // SAFETY: the box's place is valid for writes of the plane, which stays there.
    crate::plane_lock::boxed_at(|at| unsafe { QueryPlane::init_at(at, holds) })
}

/// The Request `rid` of link `generation` arrives at place `at` of `plane`, as a dispatch's arrival
/// takes its row: whether it was taken.
fn arrive<C: PlaneCalls>(
    plane: &QueryPlane<C>,
    generation: u64,
    rid: RequestId,
    at: usize,
) -> bool {
    plane.with_holds(|holds| holds.arrive(generation, rid, at))
}

/// A session whose tables are lent their rows.
enum Linked {}

impl RoundCalls for Linked {
    type TablePolicy = Lent;
}

impl PlaneCalls for Linked {
    type Queues = StdLocks;
}

/// [`Linked`] in a session whose tables take their rows at their first value.
enum LinkedOnUse {}

impl RoundCalls for LinkedOnUse {
    type TablePolicy = OnUse;
}

impl PlaneCalls for LinkedOnUse {
    type Queues = StdLocks;
}

/// A table of one row refuses a second get's row and returns at once, leaving the first row
/// held; once the first is let go of, the row takes the next. The CONTROL is the first take.
/// Turned red by a refused take that hands back a hold, whose drop gives back the row the first
/// holds.
#[test]
fn a_full_table_refuses_the_row_and_keeps_the_one_held() {
    let plane = plane::<Linked>(holds(1));
    let first = OwnFinalHold::take(&plane, 1);
    let refused = OwnFinalHold::take(&plane, 2).is_none();
    let still_full = OwnFinalHold::take(&plane, 3).is_none();
    let held = first.is_some();
    drop(first);
    let next = OwnFinalHold::take(&plane, 4).is_some();
    assert!(held, "CONTROL: the one row is taken");
    assert!(refused, "every row taken: refused");
    assert!(still_full, "the refusal gave back no row it never took");
    assert!(next, "the row the first let go of takes the next");
}

/// A link's generation is the counter's next value, and where the counter wraps the session's own
/// queries' generation is stepped over.
///
/// # Control
///
/// Returning the wrapped value without the step over `LOCAL_QUERY` reds the second assertion.
#[test]
fn a_links_generation_is_never_the_sessions_own() {
    let plane = plane::<Linked>(FinalHolds::default());
    assert_eq!(plane.next_generation(), 1);
    plane
        .generation
        .store(LOCAL_QUERY.wrapping_sub(1), Ordering::Relaxed);
    let after = LOCAL_QUERY.wrapping_add(1);
    assert_eq!(
        plane.next_generation(),
        after,
        "LOCAL_QUERY is stepped over"
    );
    assert_eq!(plane.generation.load(Ordering::Relaxed), after);
}

/// A Request that finds no row is refused as it arrives, and counted. The CONTROL is the first
/// Request, which holds its row. Turned red by a `refused` that does not read the rows' count.
#[test]
fn a_request_no_row_holds_is_refused_and_counted() {
    let plane = plane::<Linked>(holds(1));
    assert!(arrive(&plane, 5, 7, 0), "CONTROL: the one row is taken");
    assert_eq!(plane.refused(), 0);
    assert!(!arrive(&plane, 5, 8, 0), "refused as it arrives");
    assert_eq!(plane.refused(), 1, "the refusal is counted");
}

/// On a policy that takes a table's rows at its first value, a Request the heap has no row for is
/// refused as it arrives and counted; with room, it holds its row.
/// Turned red by an arrival that answers the heap's refusal as taken.
#[test]
fn a_request_the_heap_has_no_row_for_is_refused_and_counted() {
    let plane = plane::<LinkedOnUse>(FinalHolds::over(BoundedVec::counted(1)));
    // The plane's lock taken once before the heap refuses: a platform whose lock is allocated at
    // its first take (a pthread mutex on macOS) asks the heap then, which is not the call weighed.
    assert_eq!(
        plane.refused(),
        0,
        "CONTROL: nothing is refused before the heap is full"
    );
    let refused = crate::test_heap::refused(|| arrive(&plane, 5, 7, 0));
    assert!(!refused, "the heap refused the row");
    assert_eq!(plane.refused(), 1, "the refusal is counted");
    assert!(arrive(&plane, 5, 7, 0), "the heap has room again");
}

/// A query's row keeps the place of the engine it came by, which its replies and Final are sent
/// through while that place holds its session; another query's place, and a query with no row, are
/// not read off it. A reply dropped for a place that holds another session is counted. Turned red
/// by a row that keeps no place, or the place of the first query for every one.
#[test]
fn a_querys_row_keeps_the_place_it_came_by() {
    let plane = plane::<Linked>(holds(2));
    assert!(arrive(&plane, 5, 7, 3));
    assert!(arrive(&plane, 5, 8, 4));
    assert_eq!(plane.with_holds(|holds| holds.place_of(5, 7)), Some(3));
    assert_eq!(plane.with_holds(|holds| holds.place_of(5, 8)), Some(4));
    assert_eq!(
        plane.with_holds(|holds| holds.place_of(6, 7)),
        None,
        "another link's request of the same id holds no row"
    );
    assert_eq!(plane.stale(), 0);
    plane.note_stale();
    assert_eq!(plane.stale(), 1, "a dropped answer is counted");
}
