// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Finals the query plane holds, lent by an arena, and what a query that reaches a queryable
//! does with them: held, refused, or noted for the session's own get.

use super::*;
use crate::bounded::{Arena, Lent, OnUse, ARENA_ALIGN};
use crate::plane_lock::StdLocks;
use crate::round::RoundCall;
use crate::session_tables::{Absent, Present};
use core::convert::Infallible;
use core::ptr::NonNull;
use core::sync::atomic::AtomicUsize;
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// One block of an arena's memory, aligned as an arena's spans start.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; ARENA_ALIGN]);

/// Room for `rows` queries, in rows lent from an arena over memory the test process leaks, so it
/// outlives the rows.
fn holds(rows: usize) -> FinalHolds<Lent> {
    let held = Arena::table_bytes::<FinalHold>(rows).expect("rows the address space holds");
    let blocks = held.div_ceil(ARENA_ALIGN) + 2;
    let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds `blocks` whole
    // blocks, and is leaked, so nothing else uses it and it outlives every lent table.
    let mut arena =
        unsafe { Arena::over(NonNull::from(region).cast::<u8>(), blocks * ARENA_ALIGN) };
    FinalHolds::over(arena.lend(rows).expect("the arena has the rows"))
}

/// A plane over `holds`, made in a box of its own.
fn plane<C: PlaneCalls>(holds: FinalHolds<C::TablePolicy>) -> alloc::boxed::Box<QueryPlane<C>> {
    // SAFETY: the box's place is valid for writes of the plane, which stays there.
    crate::plane_lock::boxed_at(|at| unsafe { QueryPlane::init_at(at, holds) })
}

/// A call begun on a test's queryable row, which counts its end.
struct Begun(Arc<AtomicUsize>);

impl RoundCall for Begun {
    fn end(self) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst);
        false
    }
}

/// A session whose own queryables answer its gets: its plane notes the calls its get begins.
enum Local {}

impl RoundCalls for Local {
    type Subscriber = Infallible;
    type Liveliness = Infallible;
    type Queryable = Begun;
    type Watch = core::convert::Infallible;
    type Get = Infallible;
    type Tokens = Absent;
    type Replies = Absent;
    type Queries = Absent;
    type Watches = Absent;
    type Columns = Absent;
    type Capture = Absent;
    type Group = Absent;
    type Locks = StdLocks;
    type Tally = ();
    type Form = crate::row_callback::Threads;
    type TablePolicy = Lent;
}

impl PlaneCalls for Local {
    type LocalAnswers = Present;
    type Queues = StdLocks;
}

/// A session whose queries only its links ask: its plane notes no call of its own.
enum Linked {}

impl RoundCalls for Linked {
    type Subscriber = Infallible;
    type Liveliness = Infallible;
    type Queryable = Begun;
    type Watch = core::convert::Infallible;
    type Get = Infallible;
    type Tokens = Absent;
    type Replies = Absent;
    type Queries = Absent;
    type Watches = Absent;
    type Columns = Absent;
    type Capture = Absent;
    type Group = Absent;
    type Locks = StdLocks;
    type Tally = ();
    type Form = crate::row_callback::Threads;
    type TablePolicy = Lent;
}

impl PlaneCalls for Linked {
    type LocalAnswers = Absent;
    type Queues = StdLocks;
}

/// [`Linked`] in a session whose tables take their rows at their first value.
enum LinkedOnUse {}

impl RoundCalls for LinkedOnUse {
    type Subscriber = Infallible;
    type Liveliness = Infallible;
    type Queryable = Begun;
    type Watch = core::convert::Infallible;
    type Get = Infallible;
    type Tokens = Absent;
    type Replies = Absent;
    type Queries = Absent;
    type Watches = Absent;
    type Columns = Absent;
    type Capture = Absent;
    type Group = Absent;
    type Locks = StdLocks;
    type Tally = ();
    type Form = crate::row_callback::Threads;
    type TablePolicy = OnUse;
}

impl PlaneCalls for LinkedOnUse {
    type LocalAnswers = Absent;
    type Queues = StdLocks;
}

/// A query of request id `.0`, with no part but its key.
struct Query(RequestId);

impl QueryView for Query {
    fn keyexpr(&self) -> &str {
        "demo/q"
    }

    fn parameters(&self) -> Option<&[u8]> {
        None
    }

    fn attachment(&self) -> Option<&[u8]> {
        None
    }

    fn rid(&self) -> RequestId {
        self.0
    }

    fn qos(&self) -> QosLevel {
        QosLevel::DEFAULT
    }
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

/// Run `body` on a thread of its own and wait at most five seconds for what it returns: a take
/// that waits on the lock it holds fails here by name instead of holding the run for ever.
fn within_five_seconds<R: Send + 'static>(
    what: &str,
    body: impl FnOnce() -> R + Send + 'static,
) -> R {
    let (done, outcome) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(body());
    });
    outcome
        .recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|_| panic!("{what} did not return within five seconds"))
}

/// A table of one row refuses a second get's row and returns at once, leaving the first row
/// held; once the first is let go of, the row takes the next. The CONTROL is the first take.
/// Turned red by a refused take that hands back a hold, whose drop gives back the row the first
/// holds.
#[test]
fn a_full_table_refuses_the_row_and_keeps_the_one_held() {
    let (first, refused, still_full, next) = within_five_seconds("a refused take", || {
        let plane = plane::<Local>(holds(1));
        let first = OwnFinalHold::take(&plane, 1);
        let refused = OwnFinalHold::take(&plane, 2).is_none();
        let still_full = OwnFinalHold::take(&plane, 3).is_none();
        let held = first.is_some();
        drop(first);
        let next = OwnFinalHold::take(&plane, 4).is_some();
        (held, refused, still_full, next)
    });
    assert!(first, "CONTROL: the one row is taken");
    assert!(refused, "every row taken: refused");
    assert!(still_full, "the refusal gave back no row it never took");
    assert!(next, "the row the first let go of takes the next");
}

/// A Request that arrives with every row taken is refused: no call of a queryable is admitted for
/// it, and its row is free for the next once the query held lets go. The CONTROL is the first
/// Request, whose Final its dispatch owes and hands back as it lets go. Turned red by an arrival
/// that takes a row past the table, or an admission that holds a query with no row.
#[test]
fn a_request_that_finds_no_row_is_refused_and_admits_no_call() {
    let mut holds = holds(1);
    assert!(
        holds.arrive(1, 7, 0),
        "CONTROL: the one row holds the first"
    );
    assert!(!holds.arrive(1, 8, 0), "every row taken: refused");
    assert_eq!(holds.refused(), 1, "and counted by the rows");
    assert!(
        !holds.admit(1, 8),
        "no call of the refused query is admitted"
    );
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert_eq!(
        holds.end_arrival(1, 7),
        Some(QosLevel::DEFAULT),
        "CONTROL: the dispatch, its last hold, hands back the Final owed"
    );
    assert!(holds.arrive(1, 8, 0), "the free row holds the next");
}

/// A Request that arrives again, as its owned projection is dispatched after its lent form was
/// refused, holds the row it holds and nothing more: its dispatch lets go of it once, and the
/// Final leaves then. Turned red by an arrival that counts a hold, which would keep the Final
/// for good.
#[test]
fn a_request_that_arrives_again_holds_nothing_more() {
    let mut holds = holds(2);
    assert!(holds.arrive(1, 7, 0));
    assert!(holds.arrive(1, 7, 0), "the second arrival is taken");
    assert_eq!(holds.len(), 1, "one row for the one query");
    assert_eq!(
        holds.holds.iter().map(|h| h.holds).sum::<usize>(),
        0,
        "and no hold counted for the second arrival"
    );
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert_eq!(holds.end_arrival(1, 7), Some(QosLevel::DEFAULT));
    assert!(holds.is_empty(), "the row went with the one dispatch");
}

/// A hold past the most a count holds is refused, and the holds already counted keep the Final
/// held: a release lets go of one of them, not of the row.
///
/// # Control
///
/// An `admit` that wraps or saturates the count reds the refusal or the release.
#[test]
fn a_hold_past_the_counts_bound_is_refused_and_the_final_stays_held() {
    let mut holds = holds(1);
    assert!(holds.arrive(1, 7, 0), "CONTROL: the one row is taken");
    for hold in holds.holds.iter_mut() {
        hold.holds = usize::MAX;
    }
    assert!(!holds.admit(1, 7), "no count past the bound");
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert!(
        holds.end_arrival(1, 7).is_none(),
        "the Final waits for the holds counted"
    );
    assert!(
        holds.release(1, 7).is_none(),
        "one release lets go of one hold, not the row"
    );
    assert_eq!(holds.len(), 1, "the row is still held");
}

/// A query kept past its callback holds its Final, and what its replies are built from, until its
/// last keep is let go of: a second keep answers what the first kept, the callback's own hold and
/// its dispatch ending leave the Final held, and the last keep sends the Final owed and forgets the
/// query. The CONTROL is the first release, which lets go of a keep and nothing else. Turned red by
/// a release that sends the Final before the last keep, or that leaves the query kept.
#[test]
fn a_kept_query_holds_its_final_until_its_last_keep() {
    let mut holds = holds(1);
    assert!(holds.arrive(1, 7, 0));
    assert!(holds.admit(1, 7), "the callback's hold");
    assert_eq!(holds.keep_again(1, 7), None, "not kept yet");
    let answer = (ReplyKeyExpr::Any, QosLevel::DEFAULT);
    assert!(holds.keep(1, 7, answer), "the first keep");
    assert!(!holds.keep(1, 7, answer), "a first keep of a kept query");
    assert_eq!(holds.keep_again(1, 7), Some(Ok(answer)), "a second keep");
    assert!(holds.release(1, 7).is_none(), "the callback returned");
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert!(
        holds.end_arrival(1, 7).is_none(),
        "the keeps hold the Final"
    );
    assert_eq!(holds.release_kept(1, 7), None, "CONTROL: one keep is left");
    assert_eq!(
        holds.release_kept(1, 7),
        Some(QosLevel::DEFAULT),
        "the Final owed goes out with the last keep"
    );
    assert_eq!(holds.keep_again(1, 7), None, "nothing is kept");
    assert!(holds.is_empty(), "the row went with the last hold");
}

/// A keep of a query no row holds keeps nothing, a keep past the most a count holds is refused and
/// keeps the holds counted, and a query nothing keeps lets go of nothing at a release of a keep.
#[test]
fn a_keep_no_row_holds_is_refused_and_a_query_not_kept_releases_nothing() {
    let mut holds = holds(1);
    let answer = (ReplyKeyExpr::MatchingQuery, QosLevel::DEFAULT);
    assert!(!holds.keep(1, 7, answer), "no row holds the query");
    assert!(holds.arrive(1, 7, 0));
    assert!(holds.admit(1, 7), "CONTROL: the callback's hold");
    assert_eq!(holds.release_kept(1, 7), None);
    assert!(holds.keep(1, 7, answer), "kept");
    for hold in holds.holds.iter_mut() {
        hold.holds = usize::MAX;
    }
    assert_eq!(
        holds.keep_again(1, 7),
        Some(Err(HoldsFull)),
        "no count past the bound"
    );
}

/// A query its dispatch closes owes no Final: the call that still holds it lets go with nothing to
/// send, and the row goes with it. Turned red by a close that leaves a Final owed.
#[test]
fn a_closed_query_owes_no_final() {
    let mut holds = holds(1);
    assert!(holds.arrive(1, 7, 0));
    assert!(holds.admit(1, 7));
    holds.close(1, 7);
    assert_eq!(holds.len(), 1, "the call still holds the row");
    assert_eq!(holds.release(1, 7), None, "nothing is owed");
    assert!(holds.is_empty());
}

/// A dispatch's caller lets go of the queries of its link whose Finals the dispatch owes, each
/// Final handed back once nothing else holds it, and leaves a query a walk still hands its
/// queryables, and one of another link, held. Turned red by a walk of the arrivals that lets go of
/// a query the dispatch owes nothing for yet, or of another link's.
#[test]
fn a_dispatch_lets_go_of_the_queries_it_owes_and_no_other() {
    let plane = plane::<Linked>(holds(4));
    let mut arrivals = plane.arrivals(5, 0);
    assert!(arrivals.arrive(1) && arrivals.arrive(2) && arrivals.arrive(3));
    assert!(plane.arrivals(6, 0).arrive(4));
    arrivals.owe_final(1, QosLevel::DEFAULT);
    arrivals.owe_final(3, QosLevel::DEFAULT);
    plane.arrivals(6, 0).owe_final(4, QosLevel::DEFAULT);
    assert!(
        plane.with_holds(|holds| holds.admit(5, 3)),
        "a call holds 3"
    );
    let mut sent = std::vec::Vec::new();
    plane.end_arrivals(5, |rid, _| sent.push(rid));
    assert_eq!(sent, [1], "the one nothing else holds");
    assert_eq!(
        plane.with_holds(|holds| holds.release(5, 3)),
        Some(QosLevel::DEFAULT),
        "the call's release sends the Final owed"
    );
    assert_eq!(
        plane.with_holds(|holds| holds.end_owing(5, 2, QosLevel::DEFAULT)),
        Some(QosLevel::DEFAULT),
        "the walked query is let go of by its walk"
    );
    assert_eq!(plane.with_holds(|holds| holds.len()), 1, "link 6's is held");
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

/// A query that reaches a queryable with its row held begins a call and is offered to the round
/// under its link's generation; a round that keeps no query ends the call and the hold goes back.
/// A Request that finds no row is refused as it arrives, counted, and no call is begun for it.
/// The CONTROL is the first query, begun. Turned red by an arrival that begins a call for a
/// query with no row, or that counts no refusal.
#[test]
fn a_query_no_row_holds_is_refused_before_its_call_begins() {
    let plane = plane::<Linked>(holds(1));
    let round = crate::round::tests::round::<Linked>();
    let calls = Calls::default();
    plane.set_arriving(5);
    let mut arrivals = plane.arrivals(5, 0);
    assert!(arrivals.arrive(7));
    // SAFETY (each call): this thread is the round's one writer.
    unsafe { plane.arrive(&round, || calls.begin(), &Query(7)) };
    assert_eq!(calls.begun(), 1, "CONTROL: a call is begun");
    assert_eq!(calls.ended(), 1, "the round that keeps no query ended it");
    arrivals.owe_final(7, QosLevel::DEFAULT);
    let mut sent = std::vec::Vec::new();
    plane.end_arrivals(5, |rid, _| sent.push(rid));
    assert_eq!(sent, [7], "the hold went back, so the Final goes out");
    assert!(arrivals.arrive(1), "the one row held");
    assert!(!arrivals.arrive(8), "refused as it arrives");
    assert_eq!(plane.refused(), 1, "the refusal is counted");
    unsafe { plane.arrive(&round, || calls.begin(), &Query(8)) };
    assert_eq!(calls.begun(), 1, "no call is begun for a refused query");
}

/// A query whose queryable begins no call (its row past the most calls its latch counts) gives
/// its hold back, and is no refusal.
#[test]
fn a_query_no_call_begins_for_gives_its_hold_back() {
    let plane = plane::<Linked>(holds(1));
    let round = crate::round::tests::round::<Linked>();
    plane.set_arriving(5);
    let mut arrivals = plane.arrivals(5, 0);
    assert!(arrivals.arrive(7));
    // SAFETY: this thread is the round's one writer.
    unsafe { plane.arrive(&round, || None, &Query(7)) };
    assert_eq!(plane.refused(), 0, "no refusal");
    arrivals.owe_final(7, QosLevel::DEFAULT);
    let mut sent = std::vec::Vec::new();
    plane.end_arrivals(5, |rid, _| sent.push(rid));
    assert_eq!(sent, [7], "the hold went back, so the Final goes out");
}

/// A query that arrives while the session asks its own get is the get's: the call begun is noted
/// for the get to hand, under the session's own generation, and not offered to the round; the
/// get's row (`OwnFinalHold`) lets go with the call still holding the Final, which the call's end
/// hands back. The CONTROL is a query that arrives outside the get, offered to the round, which
/// ends its call. Turned red by an arrival that offers the get's query to the round, or a get's
/// row that sends its Final while a call holds it.
#[test]
fn the_sessions_own_get_notes_the_calls_it_begins() {
    let plane = plane::<Local>(holds(2));
    let round = crate::round::tests::round::<Local>();
    let calls = Calls::default();
    plane.set_arriving(5);
    assert!(plane.arrivals(5, 0).arrive(7));
    // SAFETY (each call): this thread is the round's one writer.
    unsafe { plane.arrive(&round, || calls.begin(), &Query(7)) };
    assert_eq!(
        calls.ended(),
        1,
        "CONTROL: the link's query went to the round"
    );
    assert!(plane.take_asked().is_empty(), "CONTROL: nothing noted");
    let own = OwnFinalHold::take(&plane, 9).expect("the get's row");
    plane.asking_locally(|| unsafe { plane.arrive(&round, || calls.begin(), &Query(9)) });
    let asked = plane.take_asked();
    assert_eq!(asked.len(), 1, "the get's call is noted");
    assert_eq!(calls.ended(), 1, "and not offered to the round");
    plane.with_holds(|holds| holds.owe(LOCAL_QUERY, 9, QosLevel::DEFAULT));
    assert!(own.release().is_none(), "the call holds the get's Final");
    assert!(plane.take_asked().is_empty(), "the list was left empty");
    for call in asked {
        call.end();
    }
    assert_eq!(calls.ended(), 2);
    assert_eq!(
        plane.with_holds(|holds| holds.release(LOCAL_QUERY, 9)),
        Some(QosLevel::DEFAULT),
        "the call's release hands back the get's Final"
    );
}

/// A session whose own queryables answer none of its gets notes no call: `asking_locally` runs
/// what it is handed, and a query that arrives meanwhile is the link's, offered to the round.
/// Turned red by a plane of such a session that takes the query as its own get's.
#[test]
fn a_session_whose_own_queryables_answer_none_notes_no_call() {
    let plane = plane::<Linked>(holds(1));
    let round = crate::round::tests::round::<Linked>();
    let calls = Calls::default();
    plane.set_arriving(5);
    assert!(plane.arrivals(5, 0).arrive(9));
    let ran = plane.asking_locally(|| {
        // SAFETY: this thread is the round's one writer.
        unsafe { plane.arrive(&round, || calls.begin(), &Query(9)) };
        true
    });
    assert!(ran, "the get was asked");
    assert!(plane.take_asked().is_empty(), "no call is noted");
    assert_eq!(calls.ended(), 1, "the query went to the round");
    plane.arrivals(5, 0).owe_final(9, QosLevel::DEFAULT);
    let mut sent = std::vec::Vec::new();
    plane.end_arrivals(5, |rid, _| sent.push(rid));
    assert_eq!(sent, [9], "held and let go of under the link's generation");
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
    plane.set_arriving(5);
    plane.arrive_own(|| calls.begin(), &Query(7));
    assert_eq!(calls.begun(), 0, "a link's query begins no call here");
    assert!(plane.take_asked().is_empty(), "nothing is noted for it");
    let own = OwnFinalHold::take(&plane, 9).expect("the get's row");
    plane.asking_locally(|| plane.arrive_own(|| calls.begin(), &Query(9)));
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
    linked.asking_locally(|| linked.arrive_own(|| calls.begin(), &Query(11)));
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
    let refused = crate::test_heap::refused(|| plane.arrivals(5, 0).arrive(7));
    assert!(!refused, "the heap refused the row");
    assert_eq!(plane.refused(), 1, "the refusal is counted");
    assert!(plane.admit_call(5, 7, || calls.begin()).is_none());
    assert_eq!(calls.begun(), 0, "no call is begun");
    assert!(plane.arrivals(5, 0).arrive(7), "the heap has room again");
}

/// A query's row keeps the place of the engine it came by, which its replies and Final are sent
/// through while that place holds its session; another query's place, and a query with no row, are
/// not read off it. A reply dropped for a place that holds another session is counted. Turned red
/// by a row that keeps no place, or the place of the first query for every one.
#[test]
fn a_querys_row_keeps_the_place_it_came_by() {
    let plane = plane::<Linked>(holds(2));
    assert!(plane.arrivals(5, 3).arrive(7));
    assert!(plane.arrivals(5, 4).arrive(8));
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
