// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of the queries a session answers, lent by an arena: taken as each Request arrives,
//! held by its calls and keeps, and let go of with the Final it owes.

use super::*;
use crate::bounded::{Arena, BoundedVec, Lent, OnUse, ARENA_ALIGN};
use core::ptr::NonNull;

/// One block of an arena's memory, aligned as an arena's spans start.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; ARENA_ALIGN]);

/// Room for `rows` queries, in rows lent from an arena over memory the test process leaks, so it
/// outlives the rows.
pub(crate) fn holds(rows: usize) -> FinalHolds<Lent> {
    let held = Arena::table_bytes::<FinalHold>(rows).expect("rows the address space holds");
    let refused = Arena::table_bytes::<RefusedReplies>(rows).expect("rows the address space holds");
    let blocks = (held + refused).div_ceil(ARENA_ALIGN) + 2;
    let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds `blocks` whole
    // blocks, and is leaked, so nothing else uses it and it outlives every lent table.
    let mut arena =
        unsafe { Arena::over(NonNull::from(region).cast::<u8>(), blocks * ARENA_ALIGN) };
    let held = arena.lend(rows).expect("the arena has the rows");
    FinalHolds::over(held, arena.lend(rows).expect("the arena has the rows"))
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
        holds.release(1, 7),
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
        holds
            .holds
            .iter()
            .map(|h| usize::from(h.holds))
            .sum::<usize>(),
        1,
        "the dispatch's one hold, and none counted for the second arrival"
    );
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert_eq!(holds.release(1, 7), Some(QosLevel::DEFAULT));
    assert!(holds.is_empty(), "the row went with the one dispatch");
}

/// A query's arrival writes what its replies are built from in the row it takes, and again in the
/// row it holds already, as `answering` writes it after; the CONTROL is a Request that arrives with
/// none, whose row says what it is made with, and leaves what a query before it wrote. Turned red by
/// an arrival that drops the QoS or the replies accepted, whether it takes a row or finds one.
#[test]
fn an_arrival_writes_what_its_replies_are_built_from() {
    let mut holds = holds(2);
    let qos = QosLevel { raw: 0x2d };
    let read = |holds: &FinalHolds<_>, rid| {
        let row = holds.answer_of(1, rid).expect("the query holds a row");
        (row.accept, row.qos)
    };
    assert_ne!(qos, QosLevel::DEFAULT, "CONTROL: a QoS of its own");
    assert!(holds.arrive_answering(1, 7, 3, Some(ReplyKeyExpr::Any), qos));
    assert_eq!(read(&holds, 7), (ReplyKeyExpr::Any, qos));
    assert_eq!(holds.place_of(1, 7), Some(3));
    assert!(holds.arrive(1, 7, 3), "again, with none stated");
    assert_eq!(read(&holds, 7), (ReplyKeyExpr::Any, qos), "left as it was");
    let accept = Some(ReplyKeyExpr::MatchingQuery);
    assert!(holds.arrive_answering(1, 7, 3, accept, QosLevel::DEFAULT));
    assert_eq!(
        read(&holds, 7),
        (ReplyKeyExpr::MatchingQuery, QosLevel::DEFAULT)
    );
    assert_eq!(holds.len(), 1, "one row for the one query");
    assert!(holds.arrive(1, 8, 0));
    assert_eq!(
        read(&holds, 8),
        (ReplyKeyExpr::MatchingQuery, QosLevel::DEFAULT),
        "CONTROL: a row made with none stated"
    );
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
        hold.holds = u16::MAX;
    }
    assert!(!holds.admit(1, 7), "no count past the bound");
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert!(
        holds.release(1, 7).is_none(),
        "the Final waits for the holds counted"
    );
    assert!(
        holds.release(1, 7).is_none(),
        "one release lets go of one hold, not the row"
    );
    assert_eq!(holds.len(), 1, "the row is still held");
}

/// A query a program keeps holds its Final until its last keep is let go of, and a keep given back
/// after the last takes no hold of another's. A keep is taken only while a call or the dispatch
/// holds the query: none before its row, and none once keeps alone hold it, as its callbacks have
/// returned. The CONTROL is the release before the last, which lets go of a keep and nothing else.
/// Turned red by a release that sends the Final before the last keep, a keep taken once only keeps
/// hold the query, or a keep given back twice that lets go of the callback's hold.
#[test]
fn a_kept_query_holds_its_final_until_its_last_keep() {
    let mut holds = holds(1);
    assert_eq!(holds.keep(1, 7), Some(false), "no row holds the query");
    assert!(holds.arrive(1, 7, 0));
    assert!(holds.admit(1, 7), "the callback's hold");
    assert!(!holds.is_kept(1, 7), "not kept yet");
    assert_eq!(
        holds.release_kept(1, 7),
        None,
        "a query not kept lets go of nothing"
    );
    assert_eq!(holds.keep(1, 7), Some(true), "the first keep");
    assert_eq!(holds.keep(1, 7), Some(true), "a keep of a kept query");
    assert!(holds.is_kept(1, 7));
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert!(
        holds.release(1, 7).is_none(),
        "the call and the keeps hold the Final"
    );
    assert_eq!(holds.release_kept(1, 7), None);
    assert_eq!(
        holds.release_kept(1, 7),
        None,
        "CONTROL: the call holds it still"
    );
    assert!(!holds.is_kept(1, 7), "the last keep went");
    assert_eq!(holds.release_kept(1, 7), None, "a keep given back twice");
    assert_eq!(
        holds.release(1, 7),
        Some(QosLevel::DEFAULT),
        "the call's hold was left for the call to give back"
    );
    assert!(holds.is_empty(), "the row went with the last hold");
}

/// A keep is taken while the dispatch or a call holds its query, and not once keeps alone hold it:
/// the dispatch's hold admits one with no call held, a call's admits one after the dispatch let
/// go, and with the call's hold given back the query kept already takes no keep more. The CONTROL
/// is the keep while the call holds it. Turned red by a keep that reads only the calls' holds, or
/// one that counts a program's keeps as a call's.
#[test]
fn a_keep_is_taken_while_its_callbacks_may_run_and_not_after() {
    let mut holds = holds(1);
    assert!(holds.arrive(1, 7, 0));
    assert_eq!(holds.keep(1, 7), Some(true), "the dispatch holds it");
    assert!(holds.admit(1, 7), "a call's hold");
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert_eq!(holds.release(1, 7), None, "the keep and the call hold it");
    assert_eq!(holds.keep(1, 7), Some(true), "CONTROL: a call holds it");
    assert_eq!(
        holds.release(1, 7),
        None,
        "the call returned; two keeps hold it"
    );
    assert_eq!(
        holds.keep(1, 7),
        Some(false),
        "keeps alone hold it: its callbacks returned"
    );
    assert_eq!(holds.release_kept(1, 7), None);
    assert_eq!(holds.release_kept(1, 7), Some(QosLevel::DEFAULT));
    assert!(holds.is_empty());
}

/// What a reply is built from is kept in the query's row as its queryables are about to be asked,
/// and read the same by every thread: the replies its parameters accept, its QoS and its place,
/// with whether a call or its dispatch holds it. The mark of a raised hold on the link's replies is
/// set by a reply of a call and read once by the call's end. The CONTROL is the row before its
/// answer is written, which reads the defaults. Turned red by a record that is not the row's, a
/// mark read twice, or a turn that reads a keep as a call.
#[test]
fn a_rows_answer_is_read_by_any_reply_and_its_raised_hold_once() {
    let mut holds = holds(2);
    let qos = QosLevel { raw: 0x2d };
    assert_eq!(holds.answer_of(1, 7), None, "no row holds the query");
    assert!(holds.arrive(1, 7, 3));
    assert_eq!(
        holds.answer_of(1, 7),
        Some(RowAnswer {
            accept: ReplyKeyExpr::MatchingQuery,
            qos: QosLevel::DEFAULT,
            at: 3,
            in_call: true,
            raised: false,
            short: false,
            refused: false,
        }),
        "CONTROL: what a row holds before its answer is written"
    );
    assert_eq!(holds.answering(1, 7, ReplyKeyExpr::Any, qos), Some(3));
    assert_eq!(
        holds.answering(2, 7, ReplyKeyExpr::Any, qos),
        None,
        "another link's"
    );
    holds.calling(1, 7);
    assert!(holds.raise(1, 7), "a call of the query runs");
    let answer = holds.answer_of(1, 7).expect("the row");
    assert_eq!(
        (answer.accept, answer.qos, answer.in_call, answer.raised),
        (ReplyKeyExpr::Any, qos, true, true)
    );
    assert!(holds.take_raised(1, 7), "the call's end reads the mark");
    assert!(!holds.take_raised(1, 7), "once");
    assert_eq!(
        holds.answer_of(2, 7),
        None,
        "a row of another generation names nothing"
    );
    assert_eq!(holds.answer_of(1, 8), None, "nor one of another request id");
    assert_eq!(holds.keep(1, 7), Some(true));
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert_eq!(holds.release(1, 7), None, "the keep holds it");
    let kept = holds.answer_of(1, 7).expect("the kept row");
    assert!(!kept.in_call, "a keep alone is no call");
    assert_eq!(
        (kept.accept, kept.qos),
        (ReplyKeyExpr::Any, qos),
        "kept with its row"
    );
}

/// A hold of a link's replies that ended with a frame lost leaves each query of that link with a
/// reply in it short: the query takes no other reply, and the last to let go of it is handed the Final
/// an Err leaves before, or none where the build writes no Err, its row given back all the same. CONTROL: a query of the link with no reply in the hold,
/// one of another link, and one whose hold ended with nothing lost, each ended by its Final. Turned
/// red by a query short of a reply read as whole, a row kept for it, or a loss read by another query.
#[cfg(feature = "query-replies-with-final")]
#[test]
fn a_query_whose_held_reply_was_lost_takes_no_other() {
    let mut holds = holds(4);
    let queries = [(1, 7), (1, 8), (2, 7), (2, 8)];
    for (link, rid) in queries {
        assert!(holds.arrive(link, rid, 0));
        assert!(!holds.has_held(link, rid));
    }
    for (link, rid) in [(1, 7), (2, 7), (2, 8)] {
        holds.joined_held(link, rid);
        assert!(holds.has_held(link, rid));
    }
    holds.end_held(1, true);
    holds.end_held(2, false);
    // A hold ended later with nothing lost leaves the query short.
    holds.end_held(1, false);
    let ended = queries.map(|(link, rid)| {
        assert!(!holds.has_held(link, rid), "the hold is over");
        let short = holds.answer_of(link, rid).expect("the row").short;
        (short, holds.end_owing(link, rid, QosLevel::DEFAULT))
    });
    let whole = (false, Some(QosLevel::DEFAULT));
    let cut = (
        true,
        cfg!(feature = "query-reply-err").then_some(QosLevel::DEFAULT),
    );
    assert_eq!(ended, [cut, whole, whole, whole]);
    assert!(holds.is_empty(), "each row went with its last hold");
}

/// A query marked short of a reply its program was told went is read so by that query alone, and
/// still once its Final, kept in its row, has begun to leave, which is where an engine that keeps
/// its Finals reads it before it sends one. The CONTROL is the query beside it, of the same request
/// id on another link, ended by its Final. Turned red by a mark another query reads, or by one the
/// row's Final leaving clears.
#[test]
fn a_query_short_of_a_reply_told_as_sent_is_read_so() {
    let mut holds = holds(2);
    assert!(holds.arrive(1, 7, 0));
    assert!(holds.arrive(2, 7, 0));
    let of = |generation| UnsentFinal::of(generation, 7, 0, QosLevel::DEFAULT);
    assert!(!holds.is_short(&of(1)));
    holds.fall_short(&of(1));
    assert!(
        holds.is_short(&of(1)),
        "the query lost a reply told as sent"
    );
    assert!(!holds.is_short(&of(2)), "CONTROL: the other link's query");
    assert_eq!(
        holds.end_owing(2, 7, QosLevel::DEFAULT),
        Some(QosLevel::DEFAULT),
        "CONTROL: the other link's query is ended by its Final"
    );
    let due = holds.keeping_finals(|holds| holds.end_owing(1, 7, QosLevel::DEFAULT));
    if cfg!(not(feature = "query-reply-err")) {
        assert_eq!(due, None, "no Final where no Err can say it was cut");
    } else {
        assert_eq!(due, Some(QosLevel::DEFAULT), "kept in its row");
        assert!(holds.is_short(&of(1)), "read as its Final leaves");
        assert!(holds.final_left(&of(1)));
    }
    assert!(holds.is_empty());
}

/// A hold a reply raised on its link's replies is marked in its query's row only while a call of
/// the query runs, so the end of that call lets it go; one raised while none runs (after the
/// call whose row the reply came by returned, between the calls of the query, or after the last)
/// marks nothing and is let go of by its own reply. The CONTROL is a raise while a call runs,
/// marked for that call's end. Turned red by a raise that marks the row while no call runs, which
/// no call's end lets go of, or which the next call's end lets go of instead.
#[test]
fn a_raised_hold_is_marked_only_while_a_call_of_its_query_runs() {
    let mut holds = holds(2);
    assert!(holds.arrive(1, 7, 3));
    assert!(!holds.raise(1, 7), "no call of the query runs yet");
    assert!(
        !holds.answer_of(1, 7).expect("the row").raised,
        "no call of the query runs: the raise marks nothing"
    );
    assert!(
        !holds.take_raised(1, 7),
        "and leaves nothing for the end of a later call"
    );
    holds.calling(1, 7);
    assert!(holds.raise(1, 7), "CONTROL: a call runs, whose end lets go");
    assert!(holds.answer_of(1, 7).expect("the row").raised);
    assert!(holds.take_raised(1, 7), "the call's end takes its mark");
    assert!(
        !holds.raise(1, 7),
        "the call returned: a reply by its row lets go of its own hold"
    );
    holds.calling(1, 7);
    assert!(
        !holds.take_raised(1, 7),
        "the next call's end finds no hold of the earlier reply"
    );
    holds.calling(2, 7);
    assert!(
        !holds.raise(2, 7),
        "a row of another generation names nothing"
    );
}

/// A keep past the most a row counts is refused and leaves the row as it was: past the keeps its
/// byte counts, or past the holds its count holds. The CONTROL is the keep before them, taken.
/// Turned red by a keep that wraps either count, or one refused that still takes a hold.
#[test]
fn a_keep_past_the_most_a_row_counts_is_refused_and_the_row_unchanged() {
    let mut holds = holds(1);
    assert!(holds.arrive(1, 7, 0) && holds.admit(1, 7));
    assert_eq!(holds.keep(1, 7), Some(true), "CONTROL: the first keep");
    let counts = |holds: &mut FinalHolds<Lent>| holds.row(1, 7).map(|row| (row.holds, row.keeps));
    if let Some(row) = holds.row(1, 7) {
        row.keeps = u8::MAX;
        row.holds = u16::from(u8::MAX) + 2;
    }
    assert_eq!(holds.keep(1, 7), None, "no keep past the row's byte");
    assert_eq!(counts(&mut holds), Some((u16::from(u8::MAX) + 2, u8::MAX)));
    if let Some(row) = holds.row(1, 7) {
        row.keeps = 1;
        row.holds = u16::MAX;
    }
    assert_eq!(holds.keep(1, 7), None, "no hold past the count");
    assert_eq!(counts(&mut holds), Some((u16::MAX, 1)));
    assert!(holds.is_kept(1, 7), "the keep taken before stays");
}

/// A row's keeps stay with its row as the rows before it go, by its arrival's end or by its Final
/// leaving its link, and a row put after them starts kept by nothing: each row counts its own
/// keeps. The CONTROL is the query no program keeps. Turned red by a keep counted anywhere but its
/// own row, or a row put with keeps.
#[test]
fn a_rows_keeps_stay_with_it_as_the_rows_before_it_go() {
    let mut holds = holds(4);
    for (rid, at) in [(7, 1), (8, 2), (9, 3)] {
        assert!(holds.arrive(1, rid, at));
        assert!(holds.admit(1, rid), "the callback's hold");
    }
    assert_eq!(holds.keep(1, 8), Some(true));
    assert_eq!(holds.keep(1, 9), Some(true));
    assert!(!holds.is_kept(1, 7), "CONTROL: a query no program keeps");
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert_eq!(holds.release(1, 7), None, "the call holds the Final");
    assert_eq!(
        holds.release(1, 7),
        Some(QosLevel::DEFAULT),
        "the first row goes"
    );
    assert!(
        holds.is_kept(1, 8) && holds.is_kept(1, 9),
        "the keeps moved down with their rows"
    );
    assert!(holds.arrive(1, 10, 4));
    assert!(!holds.is_kept(1, 10), "a new row keeps nothing");
    assert_eq!(
        holds.release_kept(1, 8),
        None,
        "the call still holds the Final"
    );
    holds.owe(1, 8, QosLevel::DEFAULT);
    assert_eq!(holds.release(1, 8), None);
    let due = holds.keeping_finals(|holds| holds.release(1, 8));
    assert_eq!(due, Some(QosLevel::DEFAULT), "the Final is owed in its row");
    let unsent = holds
        .owed_at(2)
        .expect("the Final owed to the second row's place");
    assert!(
        holds.final_left(&unsent),
        "the link took it and the row goes"
    );
    assert!(holds.is_kept(1, 9), "the last keep moved down with its row");
    assert!(!holds.is_kept(1, 10));
}

/// A row of the queries a session answers is sixteen bytes, whatever the target's word: every reply finds
/// its query by a walk of them, so what only a refused reply needs lies apart ([`RefusedReplies`]), sixteen
/// bytes for each it keeps the print of and a word. Turned red by a column that widens the row (a word-wide
/// count or place, a mark of its own, or what is kept of the refused).
#[test]
fn a_row_of_the_queries_answered_is_as_wide_as_its_columns() {
    assert_eq!(core::mem::size_of::<FinalHold>(), 16);
    assert_eq!(
        core::mem::size_of::<RefusedReplies>(),
        16 * REFUSED_KEPT + 4
    );
}

/// A table of the static policy, which lies whole in a session's slot, has no place for the replies
/// refused nor for the key of their prints: no engine over that policy is refused a reply it makes again.
/// The CONTROL is the lent policy's, which has both. Turned red by a table that takes either's bytes
/// whatever its policy ([`Storage::RefusedReplies`]).
#[test]
fn a_static_table_has_no_place_for_the_replies_refused() {
    use crate::limits::MaxPendingFinalsHeld;
    use core::mem::{align_of, size_of};
    let said = 2 * size_of::<u16>()
        + size_of::<MaxPendingFinalsHeld>()
        + size_of::<bool>()
        + size_of::<WireDialect>();
    let queries = size_of::<HeldFinals<Static>>() + said;
    assert_eq!(
        size_of::<FinalHolds<Static>>(),
        queries.next_multiple_of(align_of::<FinalHolds<Static>>()),
        "the rows of the queries and what the table says of them"
    );
    assert!(
        size_of::<FinalHolds<Lent>>()
            >= size_of::<HeldFinals<Lent>>()
                + size_of::<RefusedRows<Lent>>()
                + size_of::<ReplyKey>(),
        "CONTROL: a table that keeps the replies refused has a place for them"
    );
}

/// The replies refused of a query stay its own as the rows before it go and move it down, and go with its
/// row: the query that takes its place was refused none. The CONTROL is a table none was refused in, which
/// keeps no row of them. Turned red by a row that goes without moving the others' refused, or without
/// letting go of its own.
#[test]
fn the_replies_refused_of_a_query_move_and_go_with_its_row() {
    let mut holds = holds(3);
    for rid in [7, 8, 9] {
        assert!(holds.arrive(1, rid, 3));
    }
    assert!(holds.refused_replies.is_empty(), "CONTROL");
    for rid in [8, 9] {
        holds.refuse_reply(1, rid, REPLY);
    }
    holds.close(1, 7);
    let read = [8, 9].map(|rid| holds.answer_of(1, rid).expect("the row").refused);
    assert_eq!(read, [true; 2]);
    holds.reply_went(1, 9, print(0x5a5a));
    assert_eq!([8, 9].map(|rid| holds.is_cut(1, rid)), [true, false]);
    assert_eq!(holds.refused_replies.len(), 1, "the other's alone");
    holds.close(1, 8);
    assert!(holds.refused_replies.is_empty(), "it went with its row");
    assert!(holds.arrive(1, 10, 3));
    assert_eq!([9, 10].map(|rid| holds.is_cut(1, rid)), [false; 2]);
    holds.refuse_reply(1, 9, REPLY);
    holds.clear();
    assert!(holds.refused_replies.is_empty(), "as the rows");
}

/// The replies refused of a link's queries are counted as it ends, once, those of a query its program
/// keeps and of one whose Final is owed alike, and those of another link's stay to be made again. The
/// CONTROL is a link refused none. Turned red by a count of one link's queries alone that are owed a
/// Final, or by one that leaves what it counted to be counted again.
#[cfg(all(feature = "link-loss-count", feature = "query-reply-err"))]
#[test]
fn the_replies_refused_of_a_link_are_counted_once_as_it_ends() {
    let mut holds = holds(3);
    for (link, rid) in [(1, 7), (1, 8), (2, 9)] {
        assert!(holds.arrive(link, rid, 3));
        holds.owe(link, rid, QosLevel::DEFAULT);
        assert!(!holds.say_refused(link, rid, print(rid), true));
        holds.refuse_reply(link, rid, Some(print(rid)));
    }
    let _ = holds.end_turn(1, 8, Some(false), true);
    assert_eq!(holds.refused_lost_with(3), 0, "CONTROL");
    assert_eq!(
        [1, 1, 2].map(|link| holds.refused_lost_with(link)),
        [2, 0, 1]
    );
    let owed = holds.row_final_at(3).expect("the Final of the one owed");
    assert_eq!((owed.of.rid(), owed.unsaid), (8, 0));
}

/// The replies refused of a query and counted lost nowhere are read of its own row once those before it
/// went, its Final owed. Turned red by a count read of the place the row left.
#[cfg(all(feature = "link-loss-count", feature = "query-reply-err"))]
#[test]
fn the_refused_to_count_are_read_of_the_row_that_moved() {
    let mut holds = holds(2);
    for rid in [7, 8] {
        assert!(holds.arrive(1, rid, 3));
        holds.owe(1, rid, QosLevel::DEFAULT);
        assert!(!holds.say_refused(1, rid, print(rid), true));
        holds.refuse_reply(1, rid, Some(print(rid)));
    }
    assert!(!holds.say_refused(1, 8, print(1), true));
    let _ = holds.end_turn(1, 7, Some(false), false);
    let _ = holds.end_turn(1, 8, Some(false), true);
    let owed = holds.row_final_at(3).expect("the Final of the other");
    assert_eq!((owed.of.rid(), owed.unsaid), (8, 2));
    holds.refused_said(&owed.of);
    assert_eq!(holds.row_final_at(3).expect("still owed").unsaid, 0);
}

/// Within `keeping_finals` the Final that leaves keeps its row, owed, which the query's own id no
/// longer finds: the row holds its place in the table until its link took the Final. The CONTROL is
/// the same release outside `keeping_finals`, which takes the row with it. Turned red by a kept row
/// that the query's id finds again, by a Final owed that is lost or owed after it left, or by a row
/// that frees its place for another Request while its Final is owed.
#[test]
fn a_final_owed_keeps_its_row_until_its_link_takes_it() {
    let mut holds = holds(1);
    assert!(holds.arrive(1, 7, 3));
    assert!(holds.admit(1, 7));
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert_eq!(holds.release(1, 7), None, "the call holds the Final");
    let due = holds.keeping_finals(|holds| holds.release(1, 7));
    assert_eq!(due, Some(QosLevel::DEFAULT), "the Final leaves");
    assert_eq!(holds.len(), 1, "its row stays");
    assert_eq!(
        holds.release(1, 7),
        None,
        "the query's id finds the row no more"
    );
    assert_eq!(holds.place_of(1, 7), None);
    assert!(holds.has_unsent());
    assert!(
        !holds.arrive(1, 8, 0),
        "the row whose Final is owed still holds its place"
    );
    let unsent = holds.owed_at(3).expect("the Final owed");
    assert_eq!(
        (unsent.rid(), unsent.qos(), unsent.place()),
        (7, QosLevel::DEFAULT, 3)
    );
    assert!(unsent.is_of(1) && !unsent.is_of(2));
    assert_eq!(
        holds.owed_at(3),
        Some(unsent),
        "owed until its link took it"
    );
    assert!(
        !holds.final_left(&UnsentFinal::of(2, 7, 3, QosLevel::DEFAULT)),
        "another link's Final is no row's"
    );
    assert!(holds.final_left(&unsent), "the link took it");
    assert!(!holds.has_unsent());
    assert!(
        holds.is_empty(),
        "the row goes once the link took the Final"
    );
    assert!(!holds.final_left(&unsent), "no row owes it");
    assert!(holds.arrive(1, 9, 0));
    holds.owe(1, 9, QosLevel::DEFAULT);
    assert_eq!(holds.release(1, 9), Some(QosLevel::DEFAULT));
    assert!(
        holds.is_empty(),
        "CONTROL: outside keeping_finals the row goes with its Final"
    );
}

/// The Finals owed at place 3, taken one by one as a link that has room does: the request id of each,
/// whether its query was refused, and whether an Err leaves before it.
fn take_ends(holds: &mut FinalHolds<Lent>) -> std::vec::Vec<(RequestId, bool, bool)> {
    let mut taken = std::vec::Vec::new();
    while let Some(owed) = holds.row_final_at(3) {
        taken.push((owed.of.rid(), owed.of.is_refusal(), owed.untold));
        assert!(holds.final_left(&owed.of), "one owed");
    }
    assert!(!holds.has_unsent());
    taken
}

/// A Request that finds every row held by Finals owed takes one, those numbered one after another then
/// owed by one row, whatever the order their queries were over in and however each was answered; each is
/// owed until it left, once, behind the Err its own answer ends with. The CONTROL is that every row was
/// taken. Turned red by a Final lost or owed twice by the row that joins it, or by one that ends as
/// another in its row does.
#[test]
fn a_request_takes_a_row_where_the_finals_owed_follow_one_another() {
    const ROWS: u32 = 4;
    for order in 0..24u32 {
        for cut in 0..1u32 << ROWS {
            let mut holds = holds(ROWS as usize);
            for rid in 0..ROWS {
                assert!(holds.arrive(1, rid, 3));
                if cut >> rid & 1 == 1 {
                    holds.refuse_reply(1, rid, REPLY);
                }
            }
            assert!(!holds.has_room(), "CONTROL");
            let (mut left, mut digits) = (std::vec::Vec::from_iter(0..ROWS), order);
            while !left.is_empty() {
                let rid = left.remove(digits as usize % left.len());
                digits /= left.len() as u32 + 1;
                holds.keeping_finals(|holds| holds.end_owing(1, rid, QosLevel::DEFAULT));
            }
            let says = |rid: u32| cut >> rid & 1 == 1;
            // A build that writes no Err ends a query cut short with no Final.
            let owed: std::vec::Vec<_> = (0..ROWS)
                .filter(|&rid| cfg!(feature = "query-reply-err") || !says(rid))
                .collect();
            assert!(holds.arrive(1, ROWS, 3), "order {order}, cut {cut:b}");
            assert!((0..ROWS).all(|rid| holds.has_row(1, rid) == owed.contains(&rid)));
            holds.close(1, ROWS);
            let ends: std::vec::Vec<_> = owed.iter().map(|&rid| (rid, false, says(rid))).collect();
            assert_eq!(take_ends(&mut holds), ends, "order {order}, cut {cut:b}");
        }
    }
}

/// With every row held by Finals that do not follow one another, the Final of a refused Request numbered
/// next after one like it, or next before it, is owed by that row, and one next to none has no place,
/// whichever comes first; a query still answered lets go of none. Turned red by a Final kept over
/// another's row, or by one that joins a Final of another link, place, priority or end.
#[test]
fn a_refused_requests_final_joins_the_one_it_follows_or_goes_before() {
    let end = |rid| UnsentFinal::of(1, rid, 3, QosLevel::DEFAULT).refusal();
    let next_to = [(101, true), (199, true), (150, false)];
    for first in 0..next_to.len() {
        let mut holds = holds(4);
        assert!(holds.arrive(1, 103, 3), "a query still answered");
        for rid in [100, 200, 300] {
            assert!(holds.keep_end(&end(rid)));
        }
        for nth in 0..next_to.len() {
            let (rid, placed) = next_to[(first + nth) % next_to.len()];
            assert_eq!(holds.keep_end(&end(rid)), placed, "{rid}");
        }
        let urgent = QosLevel::DEFAULT.with_priority(crate::qos::Priority::RealTime);
        for other in [
            UnsentFinal::of(1, 301, 3, QosLevel::DEFAULT),
            UnsentFinal::of(1, 301, 3, urgent).refusal(),
            UnsentFinal::of(1, 301, 4, QosLevel::DEFAULT).refusal(),
            UnsentFinal::of(2, 301, 3, QosLevel::DEFAULT).refusal(),
            end(300),
            end(309),
        ] {
            assert!(!holds.keep_end(&other), "{other:?}");
        }
        let mut ends = take_ends(&mut holds);
        ends.sort_unstable();
        assert_eq!(
            ends,
            [100, 101, 199, 200, 300].map(|rid| (rid, true, false))
        );
        assert!(holds.place_of(1, 103).is_some(), "it is answered still");
    }
}

/// The Finals of queries numbered a few apart are owed by one row, each behind the Err its own answer
/// ends with and none for a number between them, whatever the order they came in: of every way five
/// numbers one after another are answered whole, cut, asked of no queryable or not a query of the link at
/// all. The CONTROL is that each had a row of its own. Turned red by a row that says of one what is
/// another's, or that owes a Final to a number none asked by.
#[cfg(feature = "query-reply-err")]
#[test]
fn the_finals_of_queries_a_few_apart_are_owed_by_one_row() {
    const NUMBERS: u32 = 5;
    let says = |case: u32, nth: u32| case >> (2 * nth) & 0b11;
    for case in 0..1u32 << (2 * NUMBERS) {
        for backward in [false, true] {
            let asked: std::vec::Vec<u32> =
                (0..NUMBERS).filter(|&nth| says(case, nth) != 0).collect();
            let mut holds = holds(asked.len() + 1);
            let mut order = asked.clone();
            if backward {
                order.reverse();
            }
            // Past the last number there is, too.
            let number = |nth: u32| (u32::MAX - 1).wrapping_add(nth);
            for &nth in &order {
                assert!(holds.arrive(1, number(nth), 3));
                if says(case, nth) == 2 {
                    holds.refuse_reply(1, number(nth), REPLY);
                }
            }
            for &nth in &order {
                holds.keeping_finals(|holds| {
                    if says(case, nth) == 3 {
                        holds.close(1, number(nth));
                        let end = UnsentFinal::of(1, number(nth), 3, QosLevel::DEFAULT);
                        assert!(holds.keep_end(&end.refusal()));
                    } else {
                        holds.end_owing(1, number(nth), QosLevel::DEFAULT);
                    }
                });
            }
            let of = std::format!("case {case:b}, backward {backward}");
            assert!(holds.len() <= asked.len(), "CONTROL: {of}");
            holds.join_ends();
            assert!(holds.len() <= 1, "one row, {of}");
            for nth in 0..NUMBERS {
                assert_eq!(holds.has_row(1, number(nth)), asked.contains(&nth), "{of}");
            }
            let ends: std::vec::Vec<_> = asked
                .iter()
                .map(|&nth| (number(nth), says(case, nth) == 3, says(case, nth) == 2))
                .collect();
            assert_eq!(take_ends(&mut holds), ends, "{of}");
        }
    }
}

/// Every end a table is told of is owed once, as its own query ends, whatever the order its queries come,
/// end, lose a reply and are refused in, over two links and past the last number there is, with some
/// kept by their program all the while: against a list of them, over many draws. The CONTROL is that the
/// table came to hold more ends than its rows say in their own words, a row for each nine. Turned red by an
/// end lost, owed twice or said as another's by a row more ([`FinalHold::is_more`]), or by one that
/// stays behind its row or follows another's.
#[cfg(feature = "query-reply-err")]
#[test]
fn every_end_is_owed_once_as_its_query_ends_whatever_row_says_so() {
    use std::collections::BTreeMap;
    const ROWS: usize = 8;
    const REFUSED: u8 = 2;
    let end = |link: u64, rid| UnsentFinal::of(link, rid, 3, QosLevel::DEFAULT);
    let mut most = 0;
    for draw in 1..=60u32 {
        let mut bits = draw.wrapping_mul(0x9e37_79b9);
        let mut next = |of: u32| {
            bits ^= bits << 13;
            bits ^= bits >> 17;
            bits ^= bits << 5;
            bits % of
        };
        let mut holds = holds(ROWS);
        // Each end owed: 0 whole, 1 cut, 2 refused.
        let mut owed = BTreeMap::<(u64, u32), u8>::new();
        let mut open = std::vec::Vec::<(u64, u32)>::new();
        let mut rids = [u32::MAX - next(400), next(1 << 30)];
        // Some draws leave more than they are owed, some the other way about.
        let (kept, leaves, one_link) = (next(4) as usize, 1 + next(3), next(3) > 0);
        for step in 0..600 {
            let of = std::format!("draw {draw}, step {step}");
            match next(9 + leaves) {
                0..=6 => {
                    let link = if one_link { 0 } else { next(2) as usize };
                    let rid = &mut rids[link];
                    *rid = rid.wrapping_add(1 + next(3));
                    let query = (link as u64 + 1, *rid);
                    if holds.arrive(query.0, query.1, 3) {
                        open.push(query);
                    } else if holds.keep_end(&end(query.0, query.1).refusal()) {
                        owed.insert(query, REFUSED);
                    }
                }
                7 if !owed.is_empty() => {
                    let nth = next(owed.len() as u32) as usize;
                    let (&(link, rid), says) = owed.iter_mut().nth(nth).expect("one owed");
                    // One whole alone is told apart: an end of a long run may say too much.
                    if *says == 0 && holds.more_with(LinkQuery::of(link, rid)).is_some() {
                        holds.fall_short(&end(link, rid));
                        *says = 1;
                    }
                }
                8.. => {
                    if let Some(row) = holds.row_final_at(3) {
                        let link = if row.of.is_of(1) { 1 } else { 2 };
                        let says = owed.remove(&(link, row.of.rid()));
                        let said = if row.of.is_refusal() {
                            REFUSED
                        } else {
                            u8::from(row.untold)
                        };
                        assert_eq!(says, Some(said), "{of}");
                        assert!(holds.final_left(&row.of), "{of}");
                    }
                }
                _ => {}
            }
            while open.len() > kept {
                let (link, rid) = open.remove(next(open.len() as u32) as usize);
                let cut = next(3) == 0;
                if cut {
                    holds.refuse_reply(link, rid, REPLY);
                }
                holds.keeping_finals(|holds| holds.end_owing(link, rid, QosLevel::DEFAULT));
                owed.insert((link, rid), u8::from(cut));
            }
            for &(link, rid) in owed.keys() {
                assert!(holds.has_row(link, rid), "{link} {rid}, {of}");
            }
            most = most.max(owed.len());
        }
        for (link, rid) in open {
            assert!(
                holds.place_of(link, rid).is_some(),
                "answered still, draw {draw}"
            );
            holds.close(link, rid);
        }
        let mut ends = std::collections::BTreeSet::new();
        while let Some(row) = holds.row_final_at(3) {
            let link = if row.of.is_of(1) { 1 } else { 2 };
            assert!(ends.insert((link, row.of.rid())), "twice, draw {draw}");
            assert!(holds.final_left(&row.of));
        }
        assert!(ends.iter().eq(owed.keys()), "draw {draw}");
        assert!(holds.is_empty(), "no row stays, draw {draw}");
    }
    assert!(most > 9 * ROWS, "CONTROL: {most} at once");
}

/// A link's peer that asks for answers of every kind at once and reads none is owed the end of each in a
/// row for every 48 of its queries, however they end and whichever numbers between are no query of the
/// link's: eight rows owe those of 240. The CONTROL is that no two that follow one another end alike.
/// Turned red by a refused Request with no place, at which both of two sessions that ask each other stop
/// reading until the lease ends their link.
#[test]
fn the_ends_of_a_links_many_queries_are_owed_by_a_row_for_every_48() {
    let mut holds = holds(8);
    let mut owed = std::vec::Vec::new();
    for rid in (0..240).filter(|rid| rid % 4 != 2) {
        let end = UnsentFinal::of(1, rid, 3, QosLevel::DEFAULT);
        let end = if rid % 4 == 1 {
            end.refusal()
        } else {
            end.cut()
        };
        assert!(holds.keep_end(&end), "{rid} in {} rows", holds.len());
        owed.push((rid, rid % 4 == 1, rid % 4 != 1));
    }
    assert_eq!(take_ends(&mut holds), owed);
    assert!(holds.is_empty());
}

/// While a Final is owed, the last row free is no query's: the Finals of the queries refused from then on
/// share it, however many follow one another. The CONTROL is a table that owes none, whose last row a
/// query takes. Turned red by a query that takes the last row, behind which the Final of one refused has
/// no place.
#[test]
fn the_last_row_is_left_to_the_finals_of_those_refused_while_one_is_owed() {
    let mut holds = holds(3);
    for rid in [100, 200, 300] {
        assert!(holds.arrive(1, rid, 3), "CONTROL: none is owed");
    }
    holds.close(1, 300);
    holds.keeping_finals(|holds| holds.end_owing(1, 100, QosLevel::DEFAULT));
    for rid in 1_000..3_000 {
        assert!(!holds.arrive(1, rid, 3), "{rid}");
        let end = UnsentFinal::of(1, rid, 3, QosLevel::DEFAULT);
        assert!(holds.keep_end(&end.refusal()), "{rid}");
    }
    assert_eq!((holds.len(), holds.refused()), (3, 2_000));
    assert!(holds.place_of(1, 200).is_some(), "it is answered still");
    assert_eq!(take_ends(&mut holds).len(), 2_001);
    assert!(holds.arrive(1, 5_000, 3) && holds.arrive(1, 5_001, 3));
}

/// A reply lost of a query whose Final shares its row leaves an Err before that Final and before no
/// other, wherever in the row the query lies and however many follow it. The CONTROL is the row before,
/// whose every answer was whole. Turned red by a loss said of the row's own query, or of each it
/// stands for.
#[cfg(feature = "query-reply-err")]
#[test]
fn a_reply_lost_of_a_query_that_shares_its_row_cuts_its_own_answer_alone() {
    for many in [2u32, 9, 10, 40] {
        for lost in [0, 1, many / 2, many - 1] {
            let mut holds = holds(3);
            for rid in 0..many {
                assert!(holds.arrive(1, rid, 3));
                holds.keeping_finals(|holds| holds.end_owing(1, rid, QosLevel::DEFAULT));
                holds.join_ends();
            }
            let of = std::format!("the {lost}th of {many}");
            assert_eq!(holds.len(), 1, "CONTROL: {of}");
            holds.fall_short(&UnsentFinal::of(1, lost, 3, QosLevel::DEFAULT));
            let mut ends = take_ends(&mut holds);
            ends.sort_unstable();
            let says: std::vec::Vec<_> = (0..many).map(|rid| (rid, false, rid == lost)).collect();
            assert_eq!(ends, says, "{of}");
        }
    }
}

/// The Err of the first of several Finals one row owes, once it left, is owed no more, and those of the
/// next ones are; and a row owes the Finals of as many queries as it counts, the one past them being
/// another row's. Turned red by an Err told that is owed again or taken for the next one's, or by a
/// count that comes round.
#[test]
fn the_errs_of_the_finals_a_row_owes_leave_one_by_one() {
    let end = |rid| UnsentFinal::of(1, rid, 3, QosLevel::DEFAULT);
    /// As many as a row counts.
    const MOST: u32 = 1 << 16;
    let mut holds = holds(2);
    let first = u32::MAX - 100;
    for nth in 0..MOST {
        assert!(holds.keep_end(&end(first.wrapping_add(nth)).refusal()));
        assert_eq!(holds.len(), 1, "one row");
    }
    assert!(holds.keep_end(&end(first.wrapping_add(MOST)).refusal()));
    assert_eq!(holds.len(), 2, "past the count of one");
    let told = holds.row_final_at(3).expect("the first owed").of;
    assert_eq!((told.rid(), told.is_refusal()), (first, true));
    holds.cut_told(&told);
    let ends = take_ends(&mut holds);
    assert_eq!(ends.len(), MOST as usize + 1);
    for (nth, &(rid, refusal, _)) in ends.iter().enumerate() {
        assert_eq!((rid, refusal), (first.wrapping_add(nth as u32), nth > 0));
    }
    for rid in [1, 2, 3] {
        assert!(holds.keep_end(&end(rid).cut()));
    }
    let told = holds.row_final_at(3).expect("the first owed");
    assert!(told.untold && !told.of.is_refusal());
    holds.cut_told(&told.of);
    assert_eq!(
        take_ends(&mut holds),
        [(1, false, false), (2, false, true), (3, false, true)]
    );
}

/// A Final whose Err left while it had no room itself is owed by one row with those behind it, their
/// Errs still owed. Two whose Errs left are owed so with none: the row says it of the first alone.
/// Turned red by a refused Request with no place behind such a Final, which leaves its link unread, or
/// by an Err left out or sent twice.
#[test]
fn a_final_whose_err_left_is_joined_by_those_behind_it() {
    let end = |rid| UnsentFinal::of(1, rid, 3, QosLevel::DEFAULT);
    let mut holds = holds(1);
    assert!(holds.keep_end(&end(100)), "its Err left");
    assert!(holds.keep_end(&end(101).refusal()));
    assert!(holds.keep_end(&end(102).refusal()));
    assert!(!holds.keep_end(&end(103)), "one told behind one untold");
    assert_eq!(
        take_ends(&mut holds),
        [(100, false, false), (101, true, false), (102, true, false)]
    );
    assert!(holds.keep_end(&end(1)) && holds.keep_end(&end(2)));
    assert!(!holds.keep_end(&end(3).refusal()), "two told before it");
    assert_eq!(
        take_ends(&mut holds),
        [(1, false, false), (2, false, false)]
    );
}

/// The replies refused of the queries whose Finals one row owes are each still to be counted lost, once,
/// as the first of them leaves. The CONTROL is the one read before they were joined. Turned red by a
/// count that goes with the row joined, or that is counted again with the next Final.
#[cfg(all(feature = "link-loss-count", feature = "query-reply-err"))]
#[test]
fn the_replies_refused_of_the_finals_a_row_owes_are_counted_once() {
    let mut holds = holds(4);
    for rid in [7, 8, 9] {
        assert!(holds.arrive(1, rid, 3));
        for reply in 0..rid - 6 {
            assert!(!holds.say_refused(1, rid, print(reply), true));
            holds.refuse_reply(1, rid, Some(print(reply)));
        }
        holds.keeping_finals(|holds| holds.end_owing(1, rid, QosLevel::DEFAULT));
    }
    assert_eq!(holds.row_final_at(3).expect("owed").unsaid, 1, "CONTROL");
    assert!(holds.arrive(1, 10, 3), "they are joined");
    let owed = holds.row_final_at(3).expect("owed");
    // As many of one query as its row keeps.
    let kept: usize = (1..=3).map(|made: usize| made.min(REFUSED_KEPT)).sum();
    assert_eq!((owed.of.rid(), owed.unsaid as usize), (7, kept));
    holds.refused_said(&owed.of);
    assert!(holds.final_left(&owed.of));
    let next = holds.row_final_at(3).expect("the next owed");
    assert_eq!((next.of.rid(), next.unsaid), (8, 0));
    assert_eq!(holds.refused_lost_with(1), 0, "nor as the link ends");
}

/// A query holds its row from its arrival until its link took its Final, whatever the row's stage;
/// another query's id and another link's hold none. The CONTROL is the query's own id, which finds
/// the row no more once the Final is owed. Turned red by a row read by the stages a reply goes to
/// alone, which says an answer is over while its Final waits for room.
#[test]
fn a_query_holds_its_row_until_its_final_left() {
    let mut holds = holds(2);
    assert!(!holds.has_row(1, 7), "no query came");
    assert!(holds.arrive(1, 7, 3));
    assert!(holds.has_row(1, 7), "dispatched now");
    assert!(!holds.has_row(1, 8) && !holds.has_row(2, 7));
    holds.owe(1, 7, QosLevel::DEFAULT);
    let due = holds.keeping_finals(|holds| holds.release(1, 7));
    assert_eq!(due, Some(QosLevel::DEFAULT));
    assert_eq!(holds.place_of(1, 7), None, "CONTROL: answered no more");
    assert!(holds.has_row(1, 7), "its Final has not left");
    let unsent = holds.owed_at(3).expect("the Final owed");
    assert!(holds.final_left(&unsent));
    assert!(!holds.has_row(1, 7), "over once its link took it");
}

/// A place owes its link while a Final of a query that came by it is owed, and no more once the
/// link took it; a query still held, and a Final of another place, owe nothing there. Turned red
/// by an `owed_at` that reads a live row as owed, reads another place's row, or keeps a row the
/// link took.
#[test]
fn a_place_owes_while_a_final_of_its_queries_is_owed() {
    let mut holds = holds(4);
    assert!(holds.arrive(1, 7, 3));
    assert!(holds.arrive(1, 8, 4));
    assert!(holds.admit(1, 7));
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert_eq!(holds.release(1, 7), None, "the call holds the Final");
    assert_eq!(
        holds.owed_at(3),
        None,
        "CONTROL: a query still held owes nothing"
    );
    let due = holds.keeping_finals(|holds| holds.release(1, 7));
    assert_eq!(due, Some(QosLevel::DEFAULT));
    assert!(holds.owed_at(3).is_some(), "a Final owed");
    assert_eq!(holds.owed_at(4), None, "and nothing of the other place");
    assert!(holds.arrive(1, 9, 1));
    holds.owe(1, 9, QosLevel::DEFAULT);
    let due = holds.keeping_finals(|holds| holds.release(1, 9));
    assert_eq!(due, Some(QosLevel::DEFAULT));
    assert!(holds.owed_at(1).is_some(), "each place its own");
    let unsent = holds.owed_at(3).expect("the Final owed");
    assert!(holds.final_left(&unsent));
    assert_eq!(holds.owed_at(3), None, "the link took it");
}

/// The Final a place is owed is read with whether its query fell short and whether the Err that says
/// so is still to leave, which it is until it is told once. Turned red by a shortness read off another
/// query's row, a Final read of another place, or an Err told that is read as owed again, which a link
/// with no room for the Final would be sent twice.
#[test]
fn a_final_owed_is_read_with_whether_its_query_fell_short() {
    let mut holds = holds(2);
    assert!(holds.arrive(1, 7, 3));
    assert!(holds.arrive(1, 8, 4));
    for rid in [7, 8] {
        let due = holds.keeping_finals(|holds| holds.end_owing(1, rid, QosLevel::DEFAULT));
        assert_eq!(due, Some(QosLevel::DEFAULT), "kept in its row");
    }
    let fine = holds.owed_at(3).expect("the Final owed at 3");
    let short = holds.owed_at(4).expect("the Final owed at 4");
    holds.fall_short(&short);
    let read = |of, short, untold| {
        Some(RowFinal {
            of,
            short,
            untold,
            #[cfg(feature = "link-loss-count")]
            unsaid: 0,
        })
    };
    assert_eq!(
        holds.row_final_at(3),
        read(fine, false, false),
        "CONTROL: the query that lost nothing"
    );
    assert_eq!(holds.row_final_at(4), read(short, true, true));
    assert_eq!(holds.row_final_at(5), None, "no Final of another place");
    holds.cut_told(&short);
    assert_eq!(holds.row_final_at(4), read(short, true, false));
    assert_eq!(holds.row_final_at(3), read(fine, false, false));
}

/// The print of the reply numbered `number`.
const fn print(number: u32) -> ReplyPrint {
    ReplyPrint::of([number as u64, 1])
}

/// The print of the reply a query below is refused, and of one that is another.
const REPLY: Option<ReplyPrint> = Some(print(0x5a5a));
const OTHER: Option<ReplyPrint> = Some(print(0xa5a5));

/// A query one reply of which was refused to its maker takes others, and its Final leaves behind an
/// Err unless that reply goes after all: made again it may be refused again, and it is one still. The
/// CONTROLS are the query nothing was refused of, and a query given up after a refusal, which takes no
/// other. Turned red by a refusal that ends the query's replies, by one read of another query, by an
/// Err told that is owed again, by another reply that takes the refusal back, or by one that takes back
/// two.
#[test]
fn a_refused_reply_leaves_its_query_short_until_it_is_made_again() {
    // What the query of request id `rid` is read as while it is held, and as its turn ends.
    let ends = |refused: &[Option<ReplyPrint>], went: &[Option<ReplyPrint>]| {
        let mut holds = holds(2);
        assert!(holds.arrive(1, 7, 3));
        assert!(holds.arrive(1, 8, 4));
        for print in refused {
            holds.refuse_reply(1, 7, *print);
        }
        for print in went.iter().flatten() {
            holds.reply_went(1, 8, *print);
            holds.reply_went(1, 7, *print);
        }
        let read = holds.answer_of(1, 7).expect("the row");
        assert!(!read.short, "it takes others");
        for rid in [7, 8] {
            holds.owe(1, rid, QosLevel::DEFAULT);
        }
        let other = holds.end_turn(1, 8, Some(false), true);
        assert_eq!((other.short, other.due.is_some()), (false, true), "CONTROL");
        let cut = holds.is_cut(1, 7);
        assert!(cut || !read.refused, "one refused is one to come");
        let turn = holds.end_turn(1, 7, Some(false), true);
        let owed = holds.row_final_at(3);
        assert_eq!(turn.short, cut, "read the same before its row may go");
        let says = !cut || cfg!(feature = "query-reply-err");
        assert_eq!(turn.due.is_some(), says, "no Final where no Err can say it");
        assert_eq!(owed.is_some(), says);
        if let Some(owed) = owed {
            assert_eq!((owed.short, owed.untold), (turn.short, turn.short));
            holds.cut_told(&owed.of);
            let told = holds.row_final_at(3).expect("the Final alone");
            assert!(!told.untold, "told once");
        }
        turn.short
    };
    assert!(!ends(&[], &[]), "CONTROL: nothing was refused");
    assert!(ends(&[REPLY], &[]) && ends(&[REPLY, REPLY], &[]));
    assert!(!ends(&[REPLY], &[REPLY]), "made again");
    assert!(!ends(&[REPLY, REPLY], &[REPLY]), "refused again meanwhile");
    assert!(ends(&[REPLY], &[OTHER]), "another went");
    assert!(ends(&[REPLY, OTHER], &[REPLY]), "the other was not");
    assert!(!ends(&[REPLY, OTHER], &[REPLY, OTHER]), "both went");
    let mut holds = holds(1);
    #[cfg(feature = "replay-cache")]
    {
        assert!(holds.arrive(1, 7, 3));
        holds.refuse_reply(1, 7, REPLY);
        holds.give_up(1, 7);
        holds.refuse_reply(1, 7, REPLY);
        holds.reply_went(1, 7, print(0x5a5a));
        assert!(holds.answer_of(1, 7).expect("the row").short, "CONTROL");
        holds.clear();
    }
    holds.refuse_reply(1, 7, REPLY);
    holds.reply_went(1, 7, print(0x5a5a));
    assert!(holds.is_empty(), "a query of no row");
}

/// Each query knows its own refused reply as it is made again, however many others of its link and of
/// another were refused the same bytes meanwhile. The CONTROL is the one none was made again of. Turned
/// red by a refusal kept in a place another query's takes, or by one read of another query.
#[test]
fn a_refused_reply_is_one_of_its_own_query() {
    let queries = [(1, 7), (1, 8), (1, 11), (1, 15), (2, 6), (2, 7), (2, 10)];
    let mut holds = holds(queries.len());
    for (link, rid) in queries {
        assert!(holds.arrive(link, rid, 3));
        holds.refuse_reply(link, rid, REPLY);
    }
    for (made, &(link, rid)) in queries.iter().enumerate().skip(1) {
        holds.reply_went(link, rid, print(0x5a5a));
        let cut = queries.map(|(link, rid)| holds.is_cut(link, rid));
        let left = |at: usize| at == 0 || at > made;
        assert_eq!(cut, core::array::from_fn(left));
    }
}

/// A reply that agrees with one refused in all of its print but one word is another: it takes neither its
/// place nor its count. Turned red by a print kept or compared short of its 128 bits.
#[test]
fn a_reply_that_agrees_in_part_of_a_print_is_another() {
    let refused = print(0x5a5a);
    let words = |at: usize| 1u64 << (32 * (at % 2));
    for at in 0..4 {
        let mut half = [0x5a5a, 1];
        half[at / 2] ^= words(at);
        let near = ReplyPrint::of(half);
        let mut holds = holds(1);
        assert!(holds.arrive(1, 7, 3));
        holds.refuse_reply(1, 7, Some(refused));
        holds.reply_went(1, 7, near);
        assert!(holds.is_cut(1, 7), "word {at}");
        holds.reply_went(1, 7, refused);
        assert!(!holds.is_cut(1, 7), "CONTROL: word {at}");
    }
}

/// A query is whole again once each of the replies refused of it went, in whatever order, as many as it
/// keeps, and any of them refused again meanwhile is one still. One refused past those leaves the query
/// short though each goes after all, so that nothing missing is taken for sent. Turned red by a
/// reply that takes back the refusal of another, or by one refused past the row's places that is
/// forgotten.
#[test]
fn a_query_is_whole_once_each_reply_refused_of_it_went() {
    let ends = |refused: usize, went: usize| {
        let mut holds = holds(1);
        assert!(holds.arrive(1, 7, 3));
        for at in (0..refused).chain(0..refused.min(REFUSED_KEPT)) {
            holds.refuse_reply(1, 7, Some(print(at as u32)));
        }
        for at in (0..went).rev() {
            assert!(holds.is_cut(1, 7), "one is missing yet");
            holds.reply_went(1, 7, print(at as u32));
        }
        holds.is_cut(1, 7)
    };
    for refused in 1..=REFUSED_KEPT {
        assert!(!ends(refused, refused), "{refused} went");
        assert!(
            ends(refused, refused - 1),
            "CONTROL: one of {refused} did not"
        );
    }
    let past = REFUSED_KEPT + 1;
    assert!(ends(past, past), "one more than the row keeps");
}

/// Each reply refused and not made again is said to be lost once, whatever became of its query after
/// it: by the query's Final, or as it is refused where the row has no place for it. One that goes as it
/// is made again is not, nor one its link counted, before or after. The CONTROL is what the query is
/// read as, which none of it moves. Turned red by a refusal that forgets the mark of the one before it
/// (`FinalHolds::refuse_reply`), by one made again that is counted, or by one counted twice.
#[cfg(all(feature = "link-loss-count", feature = "query-reply-err"))]
#[test]
fn a_refused_reply_is_said_to_be_lost_once() {
    #[derive(Clone, Copy)]
    enum Step {
        /// The reply of this number refused for room, counted by its link or not.
        Refused(u32, bool),
        /// The same to a maker that says itself where it gives the answer up.
        Left(u32),
        /// One refused for its size, which is no loss of the link's.
        TooLong,
        Went(u32),
        #[cfg(feature = "replay-cache")]
        GivenUp,
        FellShort,
    }
    use Step::*;
    const fn room(number: u32) -> Step {
        Refused(number, true)
    }
    let lost = |steps: &[Step]| {
        let mut holds = holds(1);
        assert!(holds.arrive(1, 7, 3));
        let mut lost = 0;
        for step in steps {
            match *step {
                Refused(number, unsaid) => {
                    lost += u32::from(holds.say_refused(1, 7, print(number), unsaid));
                    holds.refuse_reply(1, 7, Some(print(number)));
                }
                Left(number) => lost += u32::from(holds.say_refused(1, 7, print(number), true)),
                TooLong => holds.refuse_reply(1, 7, None),
                Went(number) => {
                    assert!(holds.answer_of(1, 7).expect("the row").refused);
                    holds.reply_went(1, 7, print(number));
                }
                #[cfg(feature = "replay-cache")]
                GivenUp => holds.give_up(1, 7),
                FellShort => holds.fall_short(&UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT)),
            }
        }
        holds.owe(1, 7, QosLevel::DEFAULT);
        let _ = holds.end_turn(1, 7, Some(false), true);
        let owed = holds.row_final_at(3).expect("the Final waits in its row");
        lost += owed.unsaid;
        holds.refused_said(&owed.of);
        let after = holds.row_final_at(3).expect("the same");
        assert_eq!((after.short, after.unsaid), (owed.short, 0), "CONTROL");
        lost
    };
    assert_eq!(lost(&[]), 0);
    assert_eq!(lost(&[room(1)]), 1);
    assert_eq!(lost(&[room(1), room(1)]), 1, "one reply refused twice");
    assert_eq!(lost(&[room(1), room(2)]), 2);
    let past: [Step; REFUSED_KEPT + 2] = core::array::from_fn(|at| room(1 + at as u32));
    assert_eq!(lost(&past), past.len() as u32, "more than the row keeps");
    assert_eq!(lost(&[room(1), TooLong]), 1);
    assert_eq!(lost(&[TooLong, room(1)]), 1);
    assert_eq!(lost(&[TooLong, room(1), Went(1)]), 0);
    assert_eq!(lost(&[Refused(1, false)]), 0);
    assert_eq!(lost(&[Refused(1, false), room(1)]), 0, "counted before");
    assert_eq!(lost(&[room(1), Refused(1, false)]), 0, "counted since");
    assert_eq!(lost(&[room(1), FellShort]), 1);
    assert_eq!(lost(&[room(1), Went(1)]), 0);
    assert_eq!(lost(&[room(1), room(2), Went(1)]), 1);
    assert_eq!(lost(&[room(1), Went(1), room(1)]), 1);
    assert_eq!(lost(&[Left(1), Went(1)]), 0);
    #[cfg(feature = "replay-cache")]
    {
        assert_eq!(lost(&[Left(1), GivenUp]), 1);
        assert_eq!(lost(&[room(1), GivenUp]), 1);
    }
    assert!(
        holds(1).say_refused(1, 7, print(1), true),
        "a query of no row"
    );
}

/// A query one reply of which was refused for its size takes others, and its Final leaves behind an
/// Err whatever goes after it, as no room lets that reply go: whether the one refused for room came
/// before it, after it or not at all. The CONTROL is that one alone, which goes as it is made again.
/// Turned red by a refusal for size read as one for room, or by one that ends the query's replies.
#[test]
fn a_reply_refused_for_its_size_leaves_its_query_short() {
    let ends = |refusals: &[Option<ReplyPrint>]| {
        let mut holds = holds(1);
        assert!(holds.arrive(1, 7, 3));
        for &print in refusals {
            holds.refuse_reply(1, 7, print);
        }
        holds.reply_went(1, 7, print(0x5a5a));
        assert!(
            !holds.answer_of(1, 7).expect("the row").short,
            "it takes others"
        );
        holds.is_cut(1, 7)
    };
    assert!(ends(&[None]) && ends(&[REPLY, None]) && ends(&[None, REPLY]));
    assert!(!ends(&[REPLY]), "CONTROL");
}

/// A Final no row holds names its query by its link, its place and its request id, and its link by
/// the first two, whatever its QoS. Turned red by either comparison reading one part fewer.
#[test]
fn a_final_no_row_holds_names_its_query_and_its_link() {
    let block = crate::declare_ext_qos::QOS_DECLARE;
    let unsent = UnsentFinal::of(1, 7, 3, block);
    assert_eq!((unsent.rid(), unsent.qos(), unsent.place()), (7, block, 3));
    assert!(unsent.is_of(1) && !unsent.is_of(2));
    let (cut, refused) = (unsent.cut(), unsent.refusal());
    assert!(!unsent.is_cut() && !unsent.is_refusal());
    assert!(cut.is_cut() && !cut.is_refusal() && refused.is_refusal() && !refused.is_cut());
    assert!(cut.same_query(&unsent), "the same query, whatever it says");
    let reply = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
    assert!(
        unsent.same_query(&reply),
        "a reply of the same query, whatever its QoS"
    );
    assert!(!unsent.same_query(&UnsentFinal::of(2, 7, 3, block)));
    assert!(!unsent.same_query(&UnsentFinal::of(1, 8, 3, block)));
    assert!(!unsent.same_query(&UnsentFinal::of(1, 7, 4, block)));
    assert!(
        unsent.same_link(&UnsentFinal::of(1, 8, 3, block)),
        "another query of the link"
    );
    assert!(!unsent.same_link(&UnsentFinal::of(2, 7, 3, block)));
    assert!(!unsent.same_link(&UnsentFinal::of(1, 7, 4, block)));
}

/// A Request by the id of a query whose Final is owed takes a row of its own, and the owed row goes
/// as its Final leaves. Turned red by an arrival that takes the owed row back, whose Final
/// would then never be told of.
#[test]
fn a_request_by_the_id_of_an_owed_final_takes_a_row_of_its_own() {
    let mut holds = holds(3);
    assert!(holds.arrive(1, 7, 0));
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert_eq!(
        holds.keeping_finals(|holds| holds.release(1, 7)),
        Some(QosLevel::DEFAULT)
    );
    assert!(holds.arrive(1, 7, 0), "a row of its own");
    assert_eq!(holds.len(), 2);
    let unsent = holds.owed_at(0).expect("the Final owed");
    assert!(holds.final_left(&unsent), "the owed row goes");
    assert_eq!(holds.len(), 1);
    assert_eq!(holds.place_of(1, 7), Some(0), "the new arrival stands");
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

/// A request a dispatch takes and leaves neither owing its Final nor closed is caught as the
/// arrival drops: counted as forgotten, owed a Final of the default QoS that leaves as any owed one
/// does, and a debug build stops at the defect. The CONTROL is the three ways a dispatch leaves an
/// arrival (owed, closed, handed on to a walk), none of which is counted. Turned red by an arrival
/// whose drop lets the request go unanswered, or by one that counts a request its dispatch ended.
#[test]
fn a_request_its_dispatch_neither_owes_nor_closes_is_forgotten_and_owed_its_final() {
    use crate::reply_stage::Arrival;
    let mut rows = holds(4);
    {
        let mut link = rows.of_link(1, 0);
        Arrival::of(&mut link, 1)
            .expect("a row for the first")
            .owe_final(QosLevel::DEFAULT);
        Arrival::of(&mut link, 2)
            .expect("a row for the second")
            .close();
        Arrival::of(&mut link, 3)
            .expect("a row for the third")
            .hand_on();
    }
    assert_eq!(rows.forgotten(), 0, "CONTROL: every arrival was ended");
    let dropped = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
        let mut link = rows.of_link(1, 0);
        let arrival = Arrival::of(&mut link, 4).expect("a row for the fourth");
        drop(arrival);
    }));
    assert_eq!(
        dropped.is_err(),
        cfg!(debug_assertions),
        "a debug build stops at the defect"
    );
    assert_eq!(rows.forgotten(), 1, "the forgotten request is counted");
    let mut sent = std::vec::Vec::new();
    rows.take_owed(1, |rid, qos| sent.push((rid, qos)));
    assert_eq!(
        sent,
        [(1, QosLevel::DEFAULT), (4, QosLevel::DEFAULT)],
        "the forgotten request is answered as the owed one is"
    );
}

/// Rows of the static policy are `const`: a session slot in a `static` holds them. Turned red by
/// a table that cannot be made in a constant.
#[test]
fn the_static_rows_are_const_constructible() {
    static ROWS: FinalHolds<crate::bounded::Static> = FinalHolds::new_static();
    assert!(ROWS.is_empty());
}

/// Rows held to no quota until the session states its own admit no request, all zero bytes as a
/// slot taken zeroed holds them; once the build's quota is stated they admit as rows made with
/// it do. The CONTROL is the table made with the build's quota. Turned red by an unstated table
/// that admits before its quota is stated, or by a stated one held to anything but the quota.
#[test]
fn unstated_rows_admit_nothing_until_their_quota_is_stated() {
    use crate::limits::MaxPendingFinalsHeld;
    let built = FinalHolds::new_static();
    assert!(built.has_room(), "CONTROL: the build's quota admits");
    let mut unstated = FinalHolds::unstated_static();
    // SAFETY: the quota is a `Limited`, one word or none, of which zero is a value.
    let zero = unsafe { core::mem::zeroed::<MaxPendingFinalsHeld>() };
    assert_eq!(unstated.quota(), zero.get());
    if core::mem::size_of::<MaxPendingFinalsHeld>() != 0 {
        assert!(!unstated.has_room(), "a quota of nothing admits nothing");
        assert!(!unstated.arrive(1, 7, 0));
        assert_eq!(unstated.refused(), 1);
    }
    unstated.limit_to(MaxPendingFinalsHeld::build_default());
    assert_eq!(unstated.quota(), built.quota());
    assert!(unstated.arrive(1, 8, 0), "the stated quota admits");
}

/// A table of the region policy, whose tables hold no values, takes no Request's row under its
/// stated quota: each arrives refused and counted. The CONTROL is a table of the static policy
/// under the build's quota, which takes it. Turned red by a region table that holds a row, or a
/// refusal it does not count.
#[test]
fn a_region_table_takes_no_requests_row_and_counts_it() {
    use crate::limits::MaxPendingFinalsHeld;
    let mut region = FinalHolds::<crate::bounded::Region>::default();
    region.limit_to(MaxPendingFinalsHeld::build_default());
    assert!(!region.arrive(1, 7, 0));
    assert_eq!(region.refused(), 1);
    assert!(region.is_empty());
    let mut fixed = FinalHolds::new_static();
    assert!(
        fixed.arrive(1, 7, 0),
        "CONTROL: a table whose policy's tables hold values"
    );
}

/// Rows of each policy take `MAX_PENDING_FINALS` requests and refuse the next, counted; the
/// Finals owed leave in the order their requests arrived, and letting them go keeps the count of
/// refusals and the room the rows had, as clearing them does. The CONTROL is the last request the
/// rows take. Turned red by rows that take one past their bound, refuse one under it, send the
/// Finals out of order, or forget a refusal when they let go.
fn rows_take_their_bound_and_keep_their_count<P: crate::bounded::SeqsGrow>(
    mut rows: FinalHolds<P>,
) {
    let bound = u32::try_from(caps::MAX_PENDING_FINALS).expect("a bound of request ids");
    for rid in 0..bound {
        assert!(rows.has_room());
        assert!(rows.arrive(1, rid, 0), "request {rid} is under the bound");
        rows.owe(1, rid, QosLevel::DEFAULT);
    }
    assert!(!rows.has_room());
    assert!(
        !rows.arrive(1, bound, 0),
        "the one past the bound is refused"
    );
    assert_eq!(rows.refused(), 1);
    for rid in 0..bound {
        assert_eq!(
            rows.keeping_finals(|rows| rows.release(1, rid)),
            Some(QosLevel::DEFAULT),
            "request {rid}'s dispatch lets go of it"
        );
    }
    let mut sent = std::vec::Vec::new();
    rows.take_owed(1, |rid, _| sent.push(rid));
    assert_eq!(sent, (0..bound).collect::<std::vec::Vec<_>>());
    assert_eq!(rows.refused(), 1, "letting go keeps the count");
    assert!(rows.arrive(1, bound, 0), "and the room the rows had");
    rows.clear();
    assert!(rows.is_empty());
    assert_eq!(rows.refused(), 1, "clearing keeps the count");
}

#[test]
fn static_rows_take_their_bound_and_keep_their_count() {
    rows_take_their_bound_and_keep_their_count(FinalHolds::new_static());
}

#[test]
fn lent_rows_take_their_bound_and_keep_their_count() {
    rows_take_their_bound_and_keep_their_count(holds(caps::MAX_PENDING_FINALS));
}

#[test]
fn on_use_rows_take_their_bound_and_keep_their_count() {
    let bound = caps::MAX_PENDING_FINALS;
    rows_take_their_bound_and_keep_their_count(FinalHolds::<OnUse>::over(
        BoundedVec::counted(bound),
        BoundedVec::counted(bound),
    ));
}

/// Rows of the on-use policy made with their count take no memory until the first request
/// arrives, which takes them before anything runs for it, and admit no request past their count
/// though the build's bound is larger. Turned red by rows made with the build's bound rather than
/// their count, or that take their memory before the first request.
#[test]
fn on_use_rows_take_their_memory_at_the_first_request_and_hold_their_count() {
    if caps::MAX_PENDING_FINALS < 2 {
        // A build of one row cannot tell a count of one from its bound.
        return;
    }
    let mut rows = FinalHolds::<OnUse>::over(BoundedVec::counted(1), BoundedVec::counted(1));
    assert!(!rows.holds.holds_rows());
    assert!(rows.arrive(1, 1, 0));
    assert!(rows.holds.holds_rows(), "the first request took the rows");
    assert!(!rows.arrive(1, 2, 0), "no row past the count");
    assert_eq!((rows.len(), rows.refused()), (1, 1));
}

/// The counts of refused and forgotten requests hold at the most a count holds rather than wrap
/// to nothing. Turned red by a count that wraps.
#[test]
fn the_counts_of_the_rows_hold_at_their_most() {
    let mut rows = holds(0);
    rows.refused = u16::MAX;
    rows.forgotten = u16::MAX;
    assert!(!rows.arrive(1, 7, 0), "no row to take");
    rows.forget(1, 7);
    assert_eq!(
        (rows.refused(), rows.forgotten()),
        (u32::from(u16::MAX), u32::from(u16::MAX))
    );
}

/// A table that owes its Finals in zenoh-pico's dialect owes each with the default QoS whatever
/// its query's, held in a row or owed at once for a query that holds none; in zenoh's, with the
/// query's. The CONTROL is zenoh's, which keeps the query's QoS. Turned red by an `owe` or an
/// `end_owing` that writes the query's QoS past the table's dialect.
#[test]
fn a_final_owed_in_picos_dialect_carries_no_qos_of_its_query() {
    let block = crate::declare_ext_qos::QOS_DECLARE;
    for (dialect, written) in [
        (WireDialect::Zenoh, block),
        (WireDialect::Pico, QosLevel::DEFAULT),
    ] {
        let mut holds = holds(1);
        holds.write_finals_in(dialect);
        assert!(holds.arrive(1, 7, 0), "the one row holds the query");
        assert_eq!(
            holds.end_owing(1, 7, block),
            Some(written),
            "{dialect:?}: the Final its row owes"
        );
        assert_eq!(
            holds.end_owing(1, 8, block),
            Some(written),
            "{dialect:?}: the Final of a query that holds no row"
        );
    }
}

/// An engine ends a turn of an answer by one body (`FinalHolds::end_turn`): the place its query
/// came by, though the row goes with the turn, one hold let go of where the turn holds one, and one
/// keep with it where the query is kept, its Final kept owed in its row where the turn asks so, and
/// the table keeping no Final after it. The CONTROL is a keep let go of for a query not kept, which
/// takes no hold of its callback's. Turned red by an `end_turn` that lets go of a hold for a keep
/// the query does not hold or for a turn that holds none, ignores `keep_finals`, reads the place
/// after the row went, or leaves the table keeping Finals.
#[test]
fn a_turns_end_lets_go_of_its_hold_and_its_keep_by_one_body() {
    let mut holds = holds(3);
    let ended = |at, due| FinalTurn {
        at,
        due,
        short: false,
    };
    assert!(holds.arrive(1, 7, 3));
    assert!(holds.admit(1, 7), "the callback's hold");
    assert_eq!(
        holds.end_turn(1, 7, Some(true), true),
        ended(Some(3), None),
        "CONTROL: a query not kept lets go of nothing"
    );
    assert_eq!(
        holds.end_turn(1, 9, Some(false), true),
        ended(None, None),
        "a query no row holds has no place"
    );
    assert_eq!(holds.keep(1, 7), Some(true));
    holds.owe(1, 7, QosLevel::DEFAULT);
    assert_eq!(
        holds.release(1, 7),
        None,
        "the call and the keep hold the Final"
    );
    assert_eq!(
        holds.end_turn(1, 7, Some(true), true),
        ended(Some(3), None),
        "the keep let go of, the call holds the Final still"
    );
    assert_eq!(
        holds.end_turn(1, 7, None, true),
        ended(Some(3), None),
        "a turn that holds nothing lets go of nothing"
    );
    assert!(!holds.is_kept(1, 7), "the keep went");
    assert_eq!(
        holds.end_turn(1, 7, Some(false), true),
        ended(Some(3), Some(QosLevel::DEFAULT)),
        "the call's hold was the last"
    );
    assert_eq!(holds.len(), 1, "the Final is owed in its row");
    assert!(holds.owed_at(3).is_some());
    assert!(holds.arrive(1, 8, 4));
    holds.owe(1, 8, QosLevel::DEFAULT);
    assert_eq!(holds.release(1, 8), Some(QosLevel::DEFAULT));
    assert_eq!(
        holds.len(),
        1,
        "past the turn's end the table keeps no Final: the second row went with its own"
    );
    assert!(holds.arrive(1, 9, 5));
    assert!(holds.admit(1, 9), "the callback's hold");
    holds.owe(1, 9, QosLevel::DEFAULT);
    assert_eq!(holds.release(1, 9), None);
    assert_eq!(
        holds.end_turn(1, 9, Some(false), false),
        ended(Some(5), Some(QosLevel::DEFAULT)),
        "the place is read before the row goes"
    );
    assert_eq!(holds.len(), 1);
    assert!(holds.arrive(1, 10, 5));
    holds.fall_short(&UnsentFinal::of(1, 10, 5, QosLevel::DEFAULT));
    assert!(
        holds.end_turn(1, 10, Some(false), false).short,
        "read before the row goes"
    );
}
