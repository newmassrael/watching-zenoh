// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;

#[cfg(feature = "ext-listeners-reentrant")]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(feature = "ext-listeners-reentrant")]
use std::sync::mpsc;
use std::vec::Vec;

/// What a test callback saw: its calls and its drops. Leaked, so a pointer to it rides as the
/// context.
#[derive(Default)]
struct Counts {
    calls: AtomicUsize,
    drops: AtomicUsize,
}

unsafe extern "C" fn count_call(_event: *const c_void, context: *mut c_void) {
    // SAFETY: the context is a leaked `Counts`.
    unsafe { &*context.cast::<Counts>() }
        .calls
        .fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn count_drop(context: *mut c_void) {
    // SAFETY: as `count_call`.
    unsafe { &*context.cast::<Counts>() }
        .drops
        .fetch_add(1, Ordering::SeqCst);
}

/// A callback counting into a counter of its own, and the counter.
fn counted() -> (ExtListener, &'static Counts) {
    let counts: &'static Counts = Box::leak(Box::default());
    let context = core::ptr::from_ref(counts).cast_mut().cast::<c_void>();
    // SAFETY: the context is a leaked counter of atomics, which any thread may count into.
    let listener = unsafe { ExtListener::raw(count_call, context, Some(count_drop)) };
    (listener, counts)
}

/// A table made in a box, growing or not, reentrant where the build counts calls.
fn table(grows: bool) -> Box<ExtListenerRows> {
    ExtListenerRows::boxed(grows, true)
}

/// Retract `row` from outside any callback, in the form the build has.
fn retract(rows: &ExtListenerRows, row: ExtRow) {
    #[cfg(feature = "ext-listeners-reentrant")]
    rows.retract(row, true);
    #[cfg(not(feature = "ext-listeners-reentrant"))]
    rows.retract(row);
}

/// Retract every row of `owner` from outside any callback, in the form the build has.
fn retract_owner(rows: &ExtListenerRows, owner: usize) {
    #[cfg(feature = "ext-listeners-reentrant")]
    rows.retract_owner(owner, true);
    #[cfg(not(feature = "ext-listeners-reentrant"))]
    rows.retract_owner(owner);
}

/// A walk of one owner calls that owner's rows alone, in the order they were declared, whatever
/// rows of the table they lie in.
///
/// # Control
///
/// A walk that does not test the row's owner calls the other owner's row; one that takes the rows
/// in the table's order and not in the order declared calls the second, which lies in the first
/// row, before the first.
#[test]
fn rows_are_walked_per_owner_in_declaration_order() {
    let rows = table(false);
    let (early, early_counts) = counted();
    let (other, other_counts) = counted();
    let (first, first_counts) = counted();
    let (second, second_counts) = counted();
    let Ok(early_row) = rows.insert(9, early, 4) else {
        panic!("a free row");
    };
    assert!(rows.insert(2, other, 4).is_ok());
    let Ok(first_row) = rows.insert(1, first, 4) else {
        panic!("a free row");
    };
    // The early row is let go of, so the second takes the table's first row, before the first's.
    retract(&rows, early_row);
    assert_eq!(early_counts.drops.load(Ordering::SeqCst), 1);
    let Ok(second_row) = rows.insert(1, second, 4) else {
        panic!("a free row");
    };
    assert!(
        second_row.index() < first_row.index(),
        "the second lies first"
    );
    let mut seen = Vec::new();
    rows.each(1, &mut |listener| seen.push(listener.context()));
    let context = |counts: &'static Counts| core::ptr::from_ref(counts).cast_mut().cast::<c_void>();
    assert_eq!(
        seen,
        [context(first_counts), context(second_counts)],
        "owner 1's rows, in the order declared"
    );
    assert_eq!(other_counts.calls.load(Ordering::SeqCst), 0);
}

/// The bound counts one owner's rows alone, and a refused callback comes back to its caller,
/// not dropped.
///
/// # Control
///
/// An `insert` that counts every owner's rows refuses owner 2's first; one that drops the refused
/// callback counts a drop before the caller lets it go.
#[test]
fn one_past_an_owners_bound_is_refused_and_handed_back() {
    let rows = table(false);
    for _ in 0..2 {
        let (listener, _) = counted();
        assert!(rows.insert(1, listener, 2).is_ok());
    }
    let (third, third_counts) = counted();
    let refused = rows.insert(1, third, 2);
    assert_eq!(
        third_counts.drops.load(Ordering::SeqCst),
        0,
        "handed back whole"
    );
    drop(refused);
    assert_eq!(
        third_counts.drops.load(Ordering::SeqCst),
        1,
        "let go by its caller"
    );
    let (another, _) = counted();
    assert!(
        rows.insert(2, another, 2).is_ok(),
        "another owner's bound is its own"
    );
    assert_eq!(rows.declared(1), 2);
}

/// A table that does not grow refuses one past its rows; one that grows lays a block past them.
///
/// # Control
///
/// A table that grows whatever it was made with takes the fixed table's last declaration; one
/// that never grows refuses the growing table's.
#[test]
fn a_fixed_table_refuses_past_its_rows_and_a_growing_one_adds_a_block() {
    for grows in [false, true] {
        let rows = table(grows);
        for owner in 0..EXT_LISTENER_ROWS {
            let (listener, _) = counted();
            assert!(rows.insert(owner, listener, 1).is_ok());
        }
        let (past, _) = counted();
        let placed = rows.insert(EXT_LISTENER_ROWS, past, 1);
        assert_eq!(placed.is_ok(), grows, "grows: {grows}");
        if let Ok(row) = placed {
            assert_eq!(
                row.index(),
                EXT_LISTENER_ROWS,
                "the first row of the first block"
            );
        }
    }
}

/// A growing table finds a row past its own by the rows of a block it keeps, not by the build's
/// count: with blocks of one row, two declarations past the table's own rows lie in two blocks, each
/// named, walked in the order declared and retracted.
///
/// # Control
///
/// A table that finds a block's row by the build's `MAX_SAMPLE_MISS_LISTENERS` in place of the
/// count it keeps (`row_at`, `len`) names no row in the first block past its first, and refuses
/// the second declaration.
#[test]
fn a_growing_table_finds_its_blocks_rows_by_the_count_it_keeps() {
    let rows = table(true);
    rows.book.lock().block = 1;
    for owner in 0..EXT_LISTENER_ROWS {
        let (listener, _) = counted();
        assert!(rows.insert(owner, listener, 1).is_ok());
    }
    let owner = EXT_LISTENER_ROWS;
    let (first, first_counts) = counted();
    let (second, second_counts) = counted();
    let first_row = rows.insert(owner, first, 2).ok().map(ExtRow::index);
    let second_row = rows.insert(owner, second, 2).ok().map(ExtRow::index);
    assert_eq!(
        (first_row, second_row),
        (Some(EXT_LISTENER_ROWS), Some(EXT_LISTENER_ROWS + 1)),
        "each in a block of its own past the table's rows"
    );
    assert_eq!(rows.book.lock().added, 2, "two blocks of one row");
    let mut seen = Vec::new();
    rows.each(owner, &mut |listener| seen.push(listener.context()));
    let context = |counts: &'static Counts| core::ptr::from_ref(counts).cast_mut().cast::<c_void>();
    assert_eq!(seen, [context(first_counts), context(second_counts)]);
    retract_owner(&rows, owner);
    assert_eq!(rows.declared(owner), 0);
    assert_eq!(
        (
            first_counts.drops.load(Ordering::SeqCst),
            second_counts.drops.load(Ordering::SeqCst)
        ),
        (1, 1),
        "each let go of once"
    );
}

/// A row retracted from inside its own call goes as the call returns, and one the walk has not
/// reached yet is let go of at once and not called.
///
/// # Control
///
/// A walk that does not skip a leaving row calls the second; a retraction that takes the callback
/// of a row a call reads drops the first inside its own call.
#[cfg(feature = "ext-listeners-reentrant")]
#[test]
fn a_row_retracted_inside_its_call_goes_after_it() {
    let rows = table(false);
    let (first, first_counts) = counted();
    let (second, second_counts) = counted();
    let Ok(first_row) = rows.insert(7, first, 4) else {
        panic!("a free row");
    };
    let Ok(second_row) = rows.insert(7, second, 4) else {
        panic!("a free row");
    };
    let mut calls = 0usize;
    rows.each(7, &mut |_| {
        calls = calls.saturating_add(1);
        rows.retract(second_row, false);
        rows.retract(first_row, false);
        assert_eq!(
            first_counts.drops.load(Ordering::SeqCst),
            0,
            "the call still reads its own callback"
        );
    });
    assert_eq!(
        calls, 1,
        "the second was retracted before the walk reached it"
    );
    assert_eq!(
        first_counts.drops.load(Ordering::SeqCst),
        1,
        "let go as its call left"
    );
    assert_eq!(
        second_counts.drops.load(Ordering::SeqCst),
        1,
        "let go at once"
    );
    assert_eq!(rows.declared(7), 0);
}

/// A retraction made outside a callback, on another thread, returns only once the running call
/// has ended and the callback's drop has run. The order is forced by hand: the call signals that it
/// entered and holds at a gate the test opens only once the retraction is known to wait on it.
///
/// # Control
///
/// A retraction that does not wait never counts itself waiting and returns while the call is
/// held, so the test sees it returned before it opens the gate.
#[cfg(feature = "ext-listeners-reentrant")]
#[test]
fn a_retraction_outside_a_callback_waits_for_the_running_call() {
    let rows = table(false);
    let (listener, counts) = counted();
    let Ok(row) = rows.insert(5, listener, 4) else {
        panic!("a free row");
    };
    let (enter, entered) = mpsc::channel::<()>();
    let (open, gate) = mpsc::channel::<()>();
    let (ended, returned) = (AtomicBool::new(false), AtomicBool::new(false));
    let (rows, ended, returned) = (&*rows, &ended, &returned);
    // The scope's closure owns the gate's opener, so a failed assertion drops it and the held call
    // goes on rather than holding the scope's join.
    std::thread::scope(move |scope| {
        scope.spawn(move || {
            rows.each(5, &mut |_| {
                enter.send(()).expect("the test waits for the call");
                let _ = gate.recv();
                ended.store(true, Ordering::SeqCst);
            });
        });
        entered.recv().expect("the call entered");
        let retractor = scope.spawn(move || {
            rows.retract(row, true);
            returned.store(true, Ordering::SeqCst);
            (
                ended.load(Ordering::SeqCst),
                counts.drops.load(Ordering::SeqCst),
            )
        });
        // Until the retraction waits on the held call, or has returned past it.
        while rows.waiting() == 0 && !returned.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        assert!(
            !returned.load(Ordering::SeqCst),
            "the retraction returned while the call was held"
        );
        assert_eq!(
            counts.drops.load(Ordering::SeqCst),
            0,
            "the held call still reads its callback"
        );
        open.send(()).expect("the call holds at its gate");
        let (ended_first, drops) = retractor.join().expect("the retracting thread");
        assert!(ended_first, "the retraction returned after the call ended");
        assert_eq!(drops, 1, "and after the callback's drop");
    });
    assert_eq!(rows.waiting(), 0);
}

/// A table told it is not reentrant, as a session whose `advanced-miss-self-retract` policy is
/// off makes it, calls its rows with the lock held, as zenoh-pico calls its miss handlers: a reading
/// of the table on another thread returns only once the running call has ended. The reentrant
/// table is the control: the same reading returns while the call is held.
///
/// # Control
///
/// A walk that reads the build alone and not the table releases the lock in the table that is not
/// reentrant too, so its reading returns before the gate opens.
#[cfg(feature = "ext-listeners-reentrant")]
#[test]
fn a_table_that_is_not_reentrant_calls_its_rows_with_the_lock_held() {
    for reentrant in [true, false] {
        let rows = ExtListenerRows::boxed(false, reentrant);
        let (listener, _counts) = counted();
        let Ok(_row) = rows.insert(5, listener, 4) else {
            panic!("a free row");
        };
        let (enter, entered) = mpsc::channel::<()>();
        let (open, gate) = mpsc::channel::<()>();
        let read = AtomicBool::new(false);
        let (rows, read) = (&*rows, &read);
        std::thread::scope(move |scope| {
            scope.spawn(move || {
                rows.each(5, &mut |_| {
                    enter.send(()).expect("the test waits for the call");
                    let _ = gate.recv();
                });
            });
            entered.recv().expect("the call entered");
            let reader = scope.spawn(move || {
                let declared = rows.declared(5);
                read.store(true, Ordering::SeqCst);
                declared
            });
            if reentrant {
                while !read.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            assert_eq!(
                read.load(Ordering::SeqCst),
                reentrant,
                "a reading during the call returns only where the table is reentrant"
            );
            open.send(()).expect("the call holds at its gate");
            assert_eq!(reader.join().expect("the reading thread"), 1);
        });
    }
}

/// A row's name is one word whose low half says where the row lies: read back from the word it
/// names the same row, and the row taken again is named by another word.
///
/// # Control
///
/// A name that leaves out how many times its row was taken names the row taken again by the
/// same word.
#[test]
fn a_rows_name_is_one_word_that_changes_each_time_the_row_is_taken() {
    let rows = table(false);
    let (first, _) = counted();
    let Ok(first_row) = rows.insert(4, first, 4) else {
        panic!("a free row");
    };
    assert_eq!(ExtRow::from_word(first_row.word()), first_row);
    assert_eq!(first_row.word() & INDEX_MASK, first_row.index());
    retract(&rows, first_row);
    let (again, again_counts) = counted();
    let Ok(again_row) = rows.insert(4, again, 4) else {
        panic!("a free row");
    };
    assert_eq!(again_row.index(), first_row.index(), "the row let go of");
    assert_ne!(again_row.word(), first_row.word(), "named by another word");
    retract(&rows, ExtRow::from_word(first_row.word()));
    assert_eq!(
        again_counts.drops.load(Ordering::SeqCst),
        0,
        "the first name names nothing now"
    );
    assert_eq!(rows.declared(4), 1);
}

/// Retracting an owner lets every row of it go and no other's, and the name of a row it let go of
/// names nothing after, though another declaration took its place.
///
/// # Control
///
/// A `retract_owner` that does not test the owner drops owner 2's row; a `retract` that compares
/// where the row lies and not the whole name drops the declaration that took the freed row.
#[test]
fn retracting_an_owner_lets_every_row_of_it_go_and_no_other() {
    let rows = table(false);
    let (a, a_counts) = counted();
    let (b, b_counts) = counted();
    let (c, c_counts) = counted();
    let Ok(a_row) = rows.insert(1, a, 4) else {
        panic!("a free row");
    };
    let Ok(_b_row) = rows.insert(1, b, 4) else {
        panic!("a free row");
    };
    let Ok(_c_row) = rows.insert(2, c, 4) else {
        panic!("a free row");
    };
    retract_owner(&rows, 1);
    assert_eq!(a_counts.drops.load(Ordering::SeqCst), 1);
    assert_eq!(b_counts.drops.load(Ordering::SeqCst), 1);
    assert_eq!(
        c_counts.drops.load(Ordering::SeqCst),
        0,
        "another owner's row stays"
    );
    let (d, d_counts) = counted();
    let Ok(d_row) = rows.insert(3, d, 4) else {
        panic!("a free row");
    };
    assert_eq!(
        d_row.index(),
        a_row.index(),
        "the first free row is the one let go of"
    );
    retract(&rows, a_row);
    assert_eq!(
        d_counts.drops.load(Ordering::SeqCst),
        0,
        "a stale name names nothing"
    );
    assert_eq!(rows.declared(3), 1);
}

/// Without the count a walk calls its rows with the table's lock held, as zenoh-pico calls its
/// miss handlers with its subscriber's held, so a retraction on any thread waits for the walk; with
/// the count the lock is free during a call, which a listener retracting itself in it needs.
///
/// # Control
///
/// A walk without the count that lets the lock go around its call finds it free; one with the
/// count that holds it across the call finds it held.
#[test]
fn a_walk_holds_the_lock_across_a_call_only_without_the_count() {
    let rows = table(false);
    let (listener, counts) = counted();
    assert!(rows.insert(3, listener, 4).is_ok());
    let mut held = None;
    rows.each(3, &mut |_| held = Some(rows.book.try_lock().is_none()));
    assert_eq!(held, Some(!cfg!(feature = "ext-listeners-reentrant")));
    assert_eq!(counts.drops.load(Ordering::SeqCst), 0, "the row stays");
}

/// Without the count a retraction frees its row at once and lets its callback go before it
/// returns, so the next declaration takes that row.
///
/// # Control
///
/// A retraction that takes the callback and leaves the row's state held makes the next
/// declaration take another row.
#[cfg(not(feature = "ext-listeners-reentrant"))]
#[test]
fn without_the_count_a_retraction_frees_its_row_at_once() {
    let rows = table(false);
    let (first, first_counts) = counted();
    let Ok(first_row) = rows.insert(6, first, 4) else {
        panic!("a free row");
    };
    rows.retract(first_row);
    assert_eq!(first_counts.drops.load(Ordering::SeqCst), 1);
    assert_eq!(rows.declared(6), 0);
    let (next, _) = counted();
    let Ok(next_row) = rows.insert(6, next, 4) else {
        panic!("a free row");
    };
    assert_eq!(next_row.index(), first_row.index(), "the row freed at once");
    let mut calls = 0usize;
    rows.each(6, &mut |_| calls = calls.saturating_add(1));
    assert_eq!(calls, 1, "the retracted row is called no more");
}

/// A growing table dropped with rows in its blocks lets each one's callback go once: the blocks
/// go one by one along their chain, the last added first.
///
/// # Control
///
/// A chain whose blocks before the last are taken out of the drop (`Blocks`' drop forgetting
/// what a block's `older` held) counts no drop for their rows.
#[test]
fn a_growing_tables_drop_lets_the_rows_of_every_block_go() {
    let rows = table(true);
    rows.book.lock().block = 1;
    for owner in 0..EXT_LISTENER_ROWS {
        let (listener, _) = counted();
        assert!(rows.insert(owner, listener, 1).is_ok());
    }
    let owner = EXT_LISTENER_ROWS;
    let held: Vec<&'static Counts> = (0..3)
        .map(|_| {
            let (listener, counts) = counted();
            assert!(
                rows.insert(owner, listener, 3).is_ok(),
                "a row of a new block"
            );
            counts
        })
        .collect();
    assert_eq!(
        rows.book.lock().added,
        3,
        "CONTROL: three blocks of one row"
    );
    drop(rows);
    for counts in held {
        assert_eq!(counts.drops.load(Ordering::SeqCst), 1);
    }
}

/// A table dropped with rows in it lets each row's callback go once.
///
/// # Control
///
/// A table whose drop leaves its own rows out (`release_rows` not called on them) counts no drop.
#[test]
fn the_table_drops_the_rows_left_in_it() {
    let rows = table(true);
    let (a, a_counts) = counted();
    let (b, b_counts) = counted();
    let Ok(_) = rows.insert(1, a, 4) else {
        panic!("a free row");
    };
    let Ok(_) = rows.insert(2, b, 4) else {
        panic!("a free row");
    };
    drop(rows);
    assert_eq!(a_counts.drops.load(Ordering::SeqCst), 1);
    assert_eq!(b_counts.drops.load(Ordering::SeqCst), 1);
}

/// A row's callback is let go of once, at its retraction: the table's end does not let it go
/// again, in a row of the table's own or of a block.
///
/// # Control
///
/// A retraction that leaves the callback in its row (no `take` in `leave`) counts a second drop at
/// the table's end.
#[test]
fn a_retracted_rows_callback_is_let_go_of_once_and_not_again_at_the_tables_end() {
    let rows = table(true);
    rows.book.lock().block = 1;
    for owner in 0..EXT_LISTENER_ROWS {
        let (listener, _) = counted();
        assert!(rows.insert(owner, listener, 1).is_ok());
    }
    let (own, own_counts) = counted();
    let (past, past_counts) = counted();
    let owner = EXT_LISTENER_ROWS;
    let Ok(past_row) = rows.insert(owner, past, 2) else {
        panic!("a row of a new block");
    };
    retract_owner(&rows, 0);
    let Ok(own_row) = rows.insert(owner, own, 2) else {
        panic!("the table's own row the retraction freed");
    };
    assert!(
        own_row.index() < EXT_LISTENER_ROWS,
        "CONTROL: a row of the table's own"
    );
    assert!(
        past_row.index() >= EXT_LISTENER_ROWS,
        "CONTROL: a row of a block"
    );
    retract(&rows, own_row);
    retract(&rows, past_row);
    assert_eq!(own_counts.drops.load(Ordering::SeqCst), 1);
    assert_eq!(past_counts.drops.load(Ordering::SeqCst), 1);
    drop(rows);
    assert_eq!(
        own_counts.drops.load(Ordering::SeqCst),
        1,
        "the table's own row"
    );
    assert_eq!(past_counts.drops.load(Ordering::SeqCst), 1, "a block's row");
}

/// A table grown by blocks of one row, its own rows held, and `count` rows of `owner` declared
/// past them, each in a block of its own: their names, in the order declared.
fn grown_by(rows: &ExtListenerRows, owner: usize, count: usize) -> Vec<ExtRow> {
    rows.book.lock().block = 1;
    for held in 0..EXT_LISTENER_ROWS {
        let (listener, _) = counted();
        assert!(rows.insert(held, listener, 1).is_ok());
    }
    (0..count)
        .map(|_| {
            let (listener, _) = counted();
            let Ok(row) = rows.insert(owner, listener, count) else {
                panic!("a row of a new block");
            };
            row
        })
        .collect()
}

/// The walk a scan makes hands back every row the table holds once, each with the index its name
/// says it lies at: the blocks, chained the last added first, are numbered from the first added.
///
/// # Control
///
/// A walk that numbers the blocks in the order it reaches them (the last added as the first past
/// the table's own) hands back the last block's row at the first block's index.
#[test]
fn the_walk_hands_back_each_row_where_its_name_finds_it() {
    let rows = table(true);
    let names = grown_by(&rows, EXT_LISTENER_ROWS, 3);
    let book = rows.book.lock();
    let mut walked: Vec<(usize, *const Row)> = rows
        .walk(&book)
        .map(|(index, row)| (index, core::ptr::from_ref(row)))
        .collect();
    walked.sort_by_key(|(index, _)| *index);
    assert_eq!(walked.len(), rows.len(&book), "every row once");
    for (at, (index, row)) in walked.iter().enumerate() {
        assert_eq!(*index, at, "no index twice, none left out");
        assert_eq!(
            Some(*row),
            rows.row_at(&book, at),
            "the row lies at its index"
        );
    }
    for name in names {
        assert_eq!(
            rows.named(&book, name),
            walked.get(name.index()).map(|(_, row)| *row),
            "a block's row is named where the walk reached it"
        );
    }
}

/// A declaration takes the free row that lies first, though the walk reaches the blocks the last
/// added first.
///
/// # Control
///
/// An `insert` that takes the first free row the walk reaches takes the last block's.
#[test]
fn a_declaration_takes_the_free_row_that_lies_first() {
    let rows = table(true);
    let owner = EXT_LISTENER_ROWS;
    let names = grown_by(&rows, owner, 3);
    let (Some(first), Some(last)) = (names.first().copied(), names.last().copied()) else {
        panic!("three rows past the table's own");
    };
    retract(&rows, last);
    retract(&rows, first);
    let (listener, _) = counted();
    let Ok(again) = rows.insert(owner, listener, 3) else {
        panic!("a free row of a block");
    };
    assert_eq!(again.index(), first.index(), "the first block's row");
    assert_eq!(
        rows.book.lock().added,
        3,
        "no block added while one is free"
    );
}

/// A retracted row is not found by its name, whether it lies in the table's own rows or in a
/// block, and no walk calls it.
///
/// # Control
///
/// A `named` that compares the name alone and not whether the row is held finds the retracted
/// rows, whose state keeps how many times they were taken.
#[test]
fn a_retracted_row_is_not_found() {
    let rows = table(true);
    rows.book.lock().block = 1;
    let owner = EXT_LISTENER_ROWS;
    let (own, _) = counted();
    let Ok(own_row) = rows.insert(owner, own, 2) else {
        panic!("a free row");
    };
    for held in 1..EXT_LISTENER_ROWS {
        let (listener, _) = counted();
        assert!(rows.insert(held, listener, 1).is_ok());
    }
    let (past, _) = counted();
    let Ok(block_row) = rows.insert(owner, past, 2) else {
        panic!("a row of a new block");
    };
    assert_eq!(
        block_row.index(),
        EXT_LISTENER_ROWS,
        "CONTROL: past the table's own"
    );
    {
        let book = rows.book.lock();
        assert!(
            rows.named(&book, own_row).is_some() && rows.named(&book, block_row).is_some(),
            "CONTROL: both found while held"
        );
    }
    retract(&rows, own_row);
    retract(&rows, block_row);
    let book = rows.book.lock();
    assert_eq!(rows.named(&book, own_row), None, "the table's own row");
    assert_eq!(rows.named(&book, block_row), None, "a block's row");
    drop(book);
    assert_eq!(rows.declared(owner), 0);
    let mut calls = 0usize;
    rows.each(owner, &mut |_| calls = calls.saturating_add(1));
    assert_eq!(calls, 0, "no walk calls a retracted row");
}

/// An owner retracted from inside a call of one of its rows, not waiting, leaves that row to its
/// call and returns: the walk passes over a row already leaving, and the call lets it go.
///
/// # Control
///
/// A `retract_owner` that finds a leaving row again when it does not wait finds the same row on
/// every pass and never returns.
#[cfg(feature = "ext-listeners-reentrant")]
#[test]
fn an_owner_retracted_inside_a_call_leaves_the_running_row_to_it() {
    let rows = table(false);
    let (first, first_counts) = counted();
    let (second, second_counts) = counted();
    assert!(rows.insert(8, first, 4).is_ok());
    assert!(rows.insert(8, second, 4).is_ok());
    let mut calls = 0usize;
    rows.each(8, &mut |_| {
        calls = calls.saturating_add(1);
        rows.retract_owner(8, false);
        assert_eq!(
            (
                first_counts.drops.load(Ordering::SeqCst),
                second_counts.drops.load(Ordering::SeqCst)
            ),
            (0, 1),
            "the running row stays to its call, the other goes at once"
        );
    });
    assert_eq!(
        calls, 1,
        "the other row was retracted before the walk reached it"
    );
    assert_eq!(
        first_counts.drops.load(Ordering::SeqCst),
        1,
        "let go as its call left"
    );
    assert_eq!(rows.declared(8), 0);
}

/// A callback whose drop, run as its row's last call leaves and the lock is let go of, retracts
/// the row again by its name and declares another of `owner` in the row that frees: what a
/// retraction and a declaration on other threads may do in that moment.
#[cfg(feature = "ext-listeners-reentrant")]
struct Reenter {
    rows: *const ExtListenerRows,
    owner: usize,
    name: AtomicUsize,
    again: AtomicUsize,
}

#[cfg(feature = "ext-listeners-reentrant")]
unsafe extern "C" fn reenter_drop(context: *mut c_void) {
    // SAFETY: the context is a leaked `Reenter`, whose table outlives the callback's drop.
    let reenter = unsafe { &*context.cast::<Reenter>() };
    // SAFETY: as above.
    let rows = unsafe { &*reenter.rows };
    rows.retract(
        ExtRow::from_word(reenter.name.load(Ordering::SeqCst)),
        false,
    );
    let (listener, _) = counted();
    if let Ok(row) = rows.insert(reenter.owner, listener, 4) {
        reenter.again.store(row.word(), Ordering::SeqCst);
    }
}

/// A row freed again and taken by another declaration while its last call lets its callback go
/// stays that declaration's: the call frees the row only while it still holds the declaration
/// that left.
///
/// # Control
///
/// A `vacate` that frees the row whatever declaration holds it now frees the one taken in the
/// callback's drop, so its owner holds no row and its name names nothing.
#[cfg(feature = "ext-listeners-reentrant")]
#[test]
fn a_row_taken_again_as_its_last_call_leaves_stays_taken() {
    let rows = table(false);
    let reenter: &'static Reenter = Box::leak(Box::new(Reenter {
        rows: core::ptr::from_ref(&*rows),
        owner: 8,
        name: AtomicUsize::new(0),
        again: AtomicUsize::new(0),
    }));
    let context = core::ptr::from_ref(reenter).cast_mut().cast::<c_void>();
    // SAFETY: the context is leaked, and the drop runs while the table stands.
    let listener = unsafe { ExtListener::raw(count_call, context, Some(reenter_drop)) };
    let Ok(row) = rows.insert(8, listener, 4) else {
        panic!("a free row");
    };
    reenter.name.store(row.word(), Ordering::SeqCst);
    rows.each(8, &mut |_| rows.retract(row, false));
    let again = ExtRow::from_word(reenter.again.load(Ordering::SeqCst));
    assert_eq!(
        again.index(),
        row.index(),
        "CONTROL: the row freed was taken again"
    );
    assert_ne!(again, row, "CONTROL: by another declaration");
    assert_eq!(
        rows.declared(8),
        1,
        "the declaration taken in the drop stays"
    );
    assert!(rows.named(&rows.book.lock(), again).is_some());
}

/// The deliveries of one session as a test marks them: the threads inside one of its callbacks
/// now, as an engine marks the threads that deliver for it.
#[cfg(feature = "ext-listeners-reentrant")]
#[derive(Default)]
struct Session(std::sync::Mutex<Vec<std::thread::ThreadId>>);

#[cfg(feature = "ext-listeners-reentrant")]
impl Session {
    /// Run `f` as a callback of this session on the calling thread.
    fn within<R>(&self, f: impl FnOnce() -> R) -> R {
        let me = std::thread::current().id();
        self.0.lock().unwrap().push(me);
        let out = f();
        let mut marks = self.0.lock().unwrap();
        if let Some(at) = marks.iter().position(|thread| *thread == me) {
            marks.swap_remove(at);
        }
        out
    }
}

#[cfg(feature = "ext-listeners-reentrant")]
impl EngineDeliveries for Session {
    fn delivers_here(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .contains(&std::thread::current().id())
    }
}

/// A call of a row of `rows` held at a gate on another thread inside a callback of `session`,
/// as the session's hand-out calls its listeners: the call has entered when this returns, and goes
/// on once the gate is opened or its opener dropped.
#[cfg(feature = "ext-listeners-reentrant")]
fn held_call<'s>(
    scope: &'s std::thread::Scope<'s, '_>,
    rows: &'s ExtListenerRows,
    session: &'s Session,
    owner: usize,
    ended: &'s AtomicBool,
) -> mpsc::Sender<()> {
    let (enter, entered) = mpsc::channel::<()>();
    let (open, gate) = mpsc::channel::<()>();
    scope.spawn(move || {
        session.within(|| {
            rows.each(owner, &mut |_| {
                enter.send(()).expect("the test waits for the call");
                let _ = gate.recv();
                ended.store(true, Ordering::SeqCst);
            });
        });
    });
    entered.recv().expect("the call entered");
    open
}

/// A retraction made inside a callback of another session waits for the running call of the row
/// it retracts and returns once the call ended and the callback's drop ran: a callback of one
/// session is no delivery of another, so nothing below on the retracting thread's stack is the
/// call it waits for.
///
/// # Control
///
/// A retraction that skips its wait inside a callback of any session (one mark for every session
/// of the thread) returns while the call is held.
#[cfg(feature = "ext-listeners-reentrant")]
#[test]
fn a_retraction_inside_another_sessions_callback_waits_for_the_running_call() {
    let rows = table(false);
    let (listener, counts) = counted();
    let Ok(row) = rows.insert(5, listener, 4) else {
        panic!("a free row");
    };
    let (rows_session, other) = (Session::default(), Session::default());
    let (ended, returned) = (AtomicBool::new(false), AtomicBool::new(false));
    let (rows, rows_session, other, ended, returned) =
        (&*rows, &rows_session, &other, &ended, &returned);
    std::thread::scope(move |scope| {
        let open = held_call(scope, rows, rows_session, 5, ended);
        let retractor = scope.spawn(move || {
            other.within(|| rows.retract_for(row, rows_session));
            returned.store(true, Ordering::SeqCst);
            (
                ended.load(Ordering::SeqCst),
                counts.drops.load(Ordering::SeqCst),
            )
        });
        while rows.waiting() == 0 && !returned.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        assert!(
            !returned.load(Ordering::SeqCst),
            "the retraction returned while the call of its row was held"
        );
        open.send(()).expect("the call holds at its gate");
        let (ended_first, drops) = retractor.join().expect("the retracting thread");
        assert!(ended_first, "the retraction returned after the call ended");
        assert_eq!(drops, 1, "and after the callback's drop");
    });
}

/// A retraction made inside a call of a row of its own session returns at once, with no wait for
/// the call below it on its own stack, and the row's callback goes as that call leaves.
///
/// # Control
///
/// A retraction that waits whatever session the thread delivers for waits for its own call and
/// never returns.
#[cfg(feature = "ext-listeners-reentrant")]
#[test]
fn a_retraction_inside_its_own_sessions_call_does_not_wait_for_it() {
    let rows = table(false);
    let (listener, counts) = counted();
    let Ok(row) = rows.insert(6, listener, 4) else {
        panic!("a free row");
    };
    let session = Session::default();
    session.within(|| {
        rows.each(6, &mut |_| {
            rows.retract_for(row, &session);
            assert_eq!(
                counts.drops.load(Ordering::SeqCst),
                0,
                "the call still reads its callback"
            );
        });
    });
    assert_eq!(
        counts.drops.load(Ordering::SeqCst),
        1,
        "let go as its call left"
    );
    assert_eq!(rows.declared(6), 0);
}

/// A thread inside a callback of the rows' session and, nested in it, one of another session
/// delivers for both: a retraction made there returns at once while a call of the row runs on
/// another thread, as one made in the outer callback alone would, and the row's callback goes with
/// that call.
///
/// # Control
///
/// A mark that keeps only the innermost session of the thread reads the rows' session as not
/// delivering there, and the retraction waits for the held call.
#[cfg(feature = "ext-listeners-reentrant")]
#[test]
fn a_retraction_nested_in_another_sessions_callback_is_still_inside_its_own() {
    let rows = table(false);
    let (listener, counts) = counted();
    let Ok(row) = rows.insert(7, listener, 4) else {
        panic!("a free row");
    };
    let (rows_session, other) = (Session::default(), Session::default());
    let ended = AtomicBool::new(false);
    let (rows, rows_session, other, ended) = (&*rows, &rows_session, &other, &ended);
    std::thread::scope(move |scope| {
        let open = held_call(scope, rows, rows_session, 7, ended);
        rows_session.within(|| other.within(|| rows.retract_for(row, rows_session)));
        assert!(
            !ended.load(Ordering::SeqCst),
            "the retraction returned while the call was held"
        );
        assert_eq!(
            counts.drops.load(Ordering::SeqCst),
            0,
            "the held call still reads its callback"
        );
        open.send(()).expect("the call holds at its gate");
    });
    assert_eq!(
        counts.drops.load(Ordering::SeqCst),
        1,
        "let go as the held call left"
    );
    assert_eq!(rows.declared(7), 0);
}
