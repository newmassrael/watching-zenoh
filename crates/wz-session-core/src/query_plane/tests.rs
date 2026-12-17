// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Finals the query plane holds, lent by an arena, and what a query that reaches a queryable
//! does with them: held, refused, or noted for the session's own get.

use super::*;
use crate::bounded::{Lent, OnUse};
use crate::plane_lock::StdLocks;
use crate::query_rows::tests::holds;
use crate::session_tables::{Absent, Present};
use core::sync::atomic::AtomicUsize;
use std::sync::Arc;

/// A plane over `holds`, made in a box of its own.
fn plane<C: PlaneCalls>(
    holds: FinalHolds<C::TablePolicy, C::Keeps>,
) -> alloc::boxed::Box<QueryPlane<C>> {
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

/// A call begun on a test's queryable row, which counts its end.
struct Begun(Arc<AtomicUsize>);

impl Begun {
    /// End the call, as the engine ends each call the plane noted.
    fn end(self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A session whose own queryables answer its gets: its plane notes the calls its get begins.
enum Local {}

impl RoundCalls for Local {
    type Queryable = Begun;
    type TablePolicy = Lent;
}

impl PlaneCalls for Local {
    type LocalAnswers = Present;
    type Queues = StdLocks;
    type Keeps = NoKeeps;
}

/// A session whose queries only its links ask: its plane notes no call of its own.
enum Linked {}

impl RoundCalls for Linked {
    type Queryable = Begun;
    type TablePolicy = Lent;
}

impl PlaneCalls for Linked {
    type LocalAnswers = Absent;
    type Queues = StdLocks;
    type Keeps = NoKeeps;
}

/// [`Linked`] in a session whose tables take their rows at their first value.
enum LinkedOnUse {}

impl RoundCalls for LinkedOnUse {
    type Queryable = Begun;
    type TablePolicy = OnUse;
}

impl PlaneCalls for LinkedOnUse {
    type LocalAnswers = Absent;
    type Queues = StdLocks;
    type Keeps = NoKeeps;
}

/// A query of request id `rid`, with no part but its key.
fn query(rid: RequestId) -> crate::query_sink::QueryRef<'static> {
    crate::query_sink::QueryRef::new(rid, "demo/q", QosLevel::DEFAULT)
}

/// What a test's arrivals began and ended.
#[derive(Default)]
struct Calls {
    begun: AtomicUsize,
    ended: Arc<AtomicUsize>,
}

impl Calls {
    /// Begin a call, counted.
    fn begin(&self) -> Option<Begun> {
        self.begun.fetch_add(1, Ordering::SeqCst);
        Some(Begun(Arc::clone(&self.ended)))
    }

    fn begun(&self) -> usize {
        self.begun.load(Ordering::SeqCst)
    }

    fn ended(&self) -> usize {
        self.ended.load(Ordering::SeqCst)
    }
}

/// A table of one row refuses a second get's row and returns at once, leaving the first row
/// held; once the first is let go of, the row takes the next. The CONTROL is the first take.
/// Turned red by a refused take that hands back a hold, whose drop gives back the row the first
/// holds.
#[test]
fn a_full_table_refuses_the_row_and_keeps_the_one_held() {
    let plane = plane::<Local>(holds(1));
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

/// A query that reaches a queryable with its row held begins a call; a Request that finds no row
/// is refused as it arrives, counted, and no call is begun for it, which is counted too. The
/// CONTROL is the first query, begun. Turned red by an `admit_call` that begins a call for a query
/// with no row, or that counts no refusal.
#[test]
fn a_query_no_row_holds_is_refused_before_its_call_begins() {
    let plane = plane::<Linked>(holds(1));
    let calls = Calls::default();
    assert!(arrive(&plane, 5, 7, 0));
    let call = plane.admit_call(5, 7, || calls.begin());
    assert!(call.is_some(), "CONTROL: a call is begun");
    assert!(!arrive(&plane, 5, 8, 0), "refused as it arrives");
    assert_eq!(plane.refused(), 1, "the refusal is counted");
    assert!(plane.admit_call(5, 8, || calls.begin()).is_none());
    assert_eq!(calls.begun(), 1, "no call is begun for a refused query");
    assert_eq!(plane.refused(), 2, "nor is its call, which is counted");
}

/// A query whose queryable begins no call (its row past the most calls its latch counts) gives
/// its hold back, and is no refusal. Turned red by an `admit_call` that keeps the hold of a call
/// never begun (no Final goes out), or counts it refused.
#[test]
fn a_query_no_call_begins_for_gives_its_hold_back() {
    let plane = plane::<Linked>(holds(1));
    assert!(arrive(&plane, 5, 7, 0));
    assert!(plane.admit_call(5, 7, || None).is_none());
    assert_eq!(plane.refused(), 0, "no refusal");
    assert_eq!(
        plane.with_holds(|holds| holds.end_owing(5, 7, QosLevel::DEFAULT)),
        Some(QosLevel::DEFAULT),
        "the hold went back, so its dispatch's end sends the Final"
    );
}

/// A session whose read takes each query of its links notes only its own get's calls: a query
/// that arrives outside the get begins no call; one that arrives while the get is asked is noted
/// for the get under the session's own generation, its call not ended. A plane of a session whose
/// own queryables answer none of its gets begins no call either. The CONTROL is the get's call,
/// noted. Turned red by an `arrive_own` that begins a call outside the get, or that leaves the
/// get's call unnoted.
#[test]
fn a_read_that_takes_its_links_queries_notes_only_its_own_gets_calls() {
    let plane = plane::<Local>(holds(2));
    let calls = Calls::default();
    plane.arrive_own(|| calls.begin(), &query(7));
    assert_eq!(calls.begun(), 0, "a link's query begins no call here");
    assert!(plane.take_asked().is_empty(), "nothing is noted for it");
    let own = OwnFinalHold::take(&plane, 9).expect("the get's row");
    plane.asking_locally(|| plane.arrive_own(|| calls.begin(), &query(9)));
    let asked = plane.take_asked();
    assert_eq!(asked.len(), 1, "CONTROL: the get's call is noted");
    assert_eq!(calls.ended(), 0, "and left for the get to end");
    plane.with_holds(|holds| holds.owe(LOCAL_QUERY, 9, QosLevel::DEFAULT));
    assert!(
        own.release().is_none(),
        "its Final is held under the session's own generation"
    );
    for call in asked {
        call.end();
    }
    assert_eq!(calls.ended(), 1);

    // The local `plane` shadows the helper here.
    let linked = self::plane::<Linked>(holds(1));
    linked.asking_locally(|| linked.arrive_own(|| calls.begin(), &query(11)));
    assert_eq!(
        calls.begun(),
        1,
        "a plane that answers no get of its own begins no call"
    );
    assert!(linked.take_asked().is_empty());
}

/// On a policy that takes a table's rows at its first value, a Request the heap has no row for is
/// refused as it arrives and counted, and no call is begun for it; with room, it holds its row.
/// Turned red by an arrival that answers the heap's refusal as taken.
#[test]
fn a_request_the_heap_has_no_row_for_is_refused_and_counted() {
    let plane = plane::<LinkedOnUse>(FinalHolds::over(BoundedVec::counted(1)));
    let calls = Calls::default();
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
    assert!(plane.admit_call(5, 7, || calls.begin()).is_none());
    assert_eq!(calls.begun(), 0, "no call is begun");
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
