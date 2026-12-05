// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Finals the query plane holds, lent by an arena, and what a query that reaches a queryable
//! does with them: held, refused, or noted for the session's own get.

use super::*;
use crate::bounded::{Lent, OnUse};
use crate::plane_lock::StdLocks;
use crate::query_rows::tests::holds;
use crate::round::RoundCall;
use crate::session_tables::{Absent, Present};
use core::convert::Infallible;
use core::sync::atomic::AtomicUsize;
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// A plane over `holds`, made in a box of its own.
fn plane<C: PlaneCalls>(
    holds: FinalHolds<C::TablePolicy, C::Keeps>,
) -> alloc::boxed::Box<QueryPlane<C>> {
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
    type Keeps = NoKeeps;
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
    type Keeps = NoKeeps;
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
    unsafe { plane.arrive(&round, || calls.begin(), &query(7)) };
    assert_eq!(calls.begun(), 1, "CONTROL: a call is begun");
    assert_eq!(calls.ended(), 1, "the round that keeps no query ended it");
    arrivals.owe_final(7, QosLevel::DEFAULT);
    let mut sent = std::vec::Vec::new();
    plane.end_arrivals(5, |rid, _| sent.push(rid));
    assert_eq!(sent, [7], "the hold went back, so the Final goes out");
    assert!(arrivals.arrive(1), "the one row held");
    assert!(!arrivals.arrive(8), "refused as it arrives");
    assert_eq!(plane.refused(), 1, "the refusal is counted");
    unsafe { plane.arrive(&round, || calls.begin(), &query(8)) };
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
    unsafe { plane.arrive(&round, || None, &query(7)) };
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
    unsafe { plane.arrive(&round, || calls.begin(), &query(7)) };
    assert_eq!(
        calls.ended(),
        1,
        "CONTROL: the link's query went to the round"
    );
    assert!(plane.take_asked().is_empty(), "CONTROL: nothing noted");
    let own = OwnFinalHold::take(&plane, 9).expect("the get's row");
    plane.asking_locally(|| unsafe { plane.arrive(&round, || calls.begin(), &query(9)) });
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
        unsafe { plane.arrive(&round, || calls.begin(), &query(9)) };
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

std::thread_local! {
    /// The takes of a [`CountedLocks`] lock made on this thread, and whether one is held now.
    static TAKES: core::cell::Cell<(usize, bool)> = const { core::cell::Cell::new((0, false)) };
}

/// The host's mutex, each take counted on the thread that makes it ([`TAKES`]).
enum CountedLocks {}

impl LockFamily for CountedLocks {
    type Lock<T> = std::sync::Mutex<T>;

    unsafe fn init_at<T>(
        place: core::ptr::NonNull<std::sync::Mutex<T>>,
        make: impl FnOnce(&mut core::mem::MaybeUninit<T>) -> &mut T,
    ) {
        // SAFETY: the caller's contract is `StdLocks::init_at`'s.
        unsafe { StdLocks::init_at(place, make) }
    }

    fn with<T, R>(lock: &std::sync::Mutex<T>, f: impl FnOnce(&mut T) -> R) -> R {
        TAKES.with(|takes| takes.set((takes.get().0 + 1, true)));
        let answer = StdLocks::with(lock, f);
        TAKES.with(|takes| takes.set((takes.get().0, false)));
        answer
    }
}

/// How many takes of a [`CountedLocks`] lock this thread made, and whether one is held now.
fn takes() -> (usize, bool) {
    TAKES.with(core::cell::Cell::get)
}

/// [`Linked`] whose plane's holds are taken under [`CountedLocks`].
enum Counted {}

impl RoundCalls for Counted {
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

impl PlaneCalls for Counted {
    type LocalAnswers = Absent;
    type Queues = CountedLocks;
    type Keeps = NoKeeps;
}

/// A walk of the Finals a dispatch left unsent sends each once with nothing held and takes the
/// plane's holds once for each and once more; the one its link still had no room for is noted
/// and left for the next walk, which sends it alone, and a walk with nothing noted takes no hold.
/// The CONTROL is that last walk. Turned red by a walk that takes a Final and tells of the one
/// before it under two holds, or ends under a hold of its own (more takes), by a send made under
/// a hold, or by a Final left with no note of it (the second walk sends nothing).
#[test]
fn a_walk_of_the_unsent_finals_takes_the_holds_once_for_each_and_once_more() {
    let plane = plane::<Counted>(holds(4));
    let mut arrivals = plane.arrivals(5, 0);
    for rid in 1..=3 {
        assert!(arrivals.arrive(rid));
        arrivals.owe_final(rid, QosLevel::DEFAULT);
    }
    assert!(
        plane.end_arrivals_unsent(5),
        "the three Finals are kept unsent"
    );

    let mut walked = std::vec::Vec::new();
    let (before, _) = takes();
    plane.send_unsent(|unsent| {
        assert!(!takes().1, "a Final is sent with no hold held");
        walked.push(unsent.rid());
        unsent.rid() != 2
    });
    walked.sort_unstable();
    assert_eq!(walked, [1, 2, 3], "each Final is sent once");
    assert_eq!(takes().0 - before, 4, "three Finals, four takes");
    assert_eq!(
        plane.with_holds(|holds| holds.len()),
        1,
        "the Final its link had no room for stays in its row"
    );

    let mut again = std::vec::Vec::new();
    let (before, _) = takes();
    plane.send_unsent(|unsent| {
        again.push(unsent.rid());
        true
    });
    assert_eq!(again, [2], "the next walk sends the one left");
    assert_eq!(takes().0 - before, 2, "one Final, two takes");
    assert_eq!(plane.with_holds(|holds| holds.len()), 0, "its row goes");

    let (before, _) = takes();
    plane.send_unsent(|_| panic!("CONTROL: nothing is left to send"));
    assert_eq!(takes().0, before, "CONTROL: nothing noted, no hold taken");
}
