// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The model checker beside what it does not see (`wz_host_sync::model`), on real threads of the host.
//! A run whose thread waits on the host, a lock, a sleep or a socket of its own, is failed and does not
//! hang the search: when is judged on numbers (`src/model.rs`, `models`), and here only that the
//! search looks.
//!
//! And the one thing of the process's a run's threads share with the threads outside it, a lock: one
//! held outside is waited for and shows in no schedule, one the run has is marked by no thread
//! outside, and a run that fails leaves none taken, or, where its thread is in one for good, fails
//! who comes to take it.

use std::panic::catch_unwind;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use wz_host_sync::atomic::{AtomicU32, Ordering};
use wz_host_sync::{model, spawn_fn, Mutex};
use wz_host_test_support::stall::until;

/// Two threads of a run that each take `lock` twice: every schedule of them has them contend.
fn two_takers(lock: &'static Mutex<u32>) {
    let takes = move || {
        for _ in 0..2 {
            *lock.lock() += 1;
        }
    };
    let other = spawn_fn(takes).expect("a thread of the model");
    takes();
    other.join();
}

/// A lock of the process's that a thread outside the run holds as the run takes it is waited for, and
/// the wait is no choice of the search: it makes as many runs beside a thread that holds the lock as
/// run after run comes to it as it makes alone. Turned red, as a deadlock, by a take that sleeps in
/// the model on a word a thread outside is to free, and as another count of runs, or a run that does
/// not replay, by one that passes a point while it waits (`AtomicU32::take_lock`).
#[test]
fn a_lock_held_outside_the_run_is_waited_for_and_shows_in_no_schedule() {
    static ALONE: Mutex<u32> = Mutex::new(0);
    static SHARED: Mutex<u32> = Mutex::new(0);
    static HELD: AtomicBool = AtomicBool::new(false);
    static COMES: AtomicBool = AtomicBool::new(false);
    static SEARCHED: AtomicBool = AtomicBool::new(false);

    let search = model::Search::default();
    let alone = model::check_with(search, || two_takers(&ALONE));
    assert!(alone > 1, "CONTROL: the two takers have several schedules");

    let outside = std::thread::spawn(|| {
        while !SEARCHED.load(Ordering::SeqCst) {
            let hold = SHARED.lock();
            HELD.store(true, Ordering::SeqCst);
            until("a run comes to the lock", || {
                COMES.load(Ordering::SeqCst) || SEARCHED.load(Ordering::SeqCst)
            });
            drop(hold);
        }
    });
    until("the thread outside holds the lock", || {
        HELD.load(Ordering::SeqCst)
    });
    let shared = catch_unwind(|| {
        model::check_with(search, || {
            COMES.store(true, Ordering::SeqCst);
            two_takers(&SHARED);
            COMES.store(false, Ordering::SeqCst);
        })
    });
    SEARCHED.store(true, Ordering::SeqCst);
    outside.join().expect("the thread outside ran");
    assert_eq!(shared.ok(), Some(alone));
}

/// A run that fails with one of its threads holding a lock of the process's and another asleep on it
/// leaves the lock free: a thread outside takes it. Turned red, as a hang, by a thread of a failed run
/// that waits for good inside the lock (`model::leaves`).
#[test]
fn a_run_that_fails_inside_a_lock_of_the_process_leaves_it_free() {
    static LOCK: Mutex<u32> = Mutex::new(0);
    static CONTENDED: AtomicBool = AtomicBool::new(false);

    let failed = catch_unwind(|| {
        model::check(|| {
            let word = Arc::new(AtomicU32::new(0));
            let seen = Arc::clone(&word);
            let held = Arc::new(AtomicU32::new(0));
            let holds = Arc::clone(&held);
            let _waits = spawn_fn(move || {
                seen.store(1, Ordering::SeqCst);
                *LOCK.lock() += 1;
                seen.store(2, Ordering::SeqCst);
            })
            .expect("a thread of the model");
            let _fails = spawn_fn(move || {
                // The holder is at a point with the lock held, and the waiter came to it: it is
                // asleep in it, or about to take it.
                if holds.load(Ordering::SeqCst) == 1 && word.load(Ordering::SeqCst) == 1 {
                    CONTENDED.store(true, Ordering::SeqCst);
                    panic!("a thread of the run fails");
                }
            })
            .expect("a thread of the model");
            let hold = LOCK.lock();
            held.store(1, Ordering::SeqCst);
            for _ in 0..2 {
                model::switch_point();
            }
            held.store(0, Ordering::SeqCst);
            drop(hold);
        });
    });
    assert!(
        failed.is_err() && CONTENDED.load(Ordering::SeqCst),
        "CONTROL: the search reached the failing schedule"
    );
    let taker = std::thread::spawn(|| *LOCK.lock() += 1);
    until("the lock the failed run left is taken", || {
        taker.is_finished()
    });
    taker.join().expect("the lock was taken");
}

/// What the panic `payload` said.
fn said(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default()
}

/// A search that fails a run whose thread waits on the host after a tenth of a second.
fn watched() -> model::Search {
    model::Search {
        stuck: Duration::from_millis(100),
        ..model::Search::default()
    }
}

/// A run that deadlocks with a lock of the process's held by a thread that waits for another of the
/// run keeps the lock for good, and who takes it later fails with that deadlock and does not hang: a
/// thread outside, and a thread of a later search, whose failure says the same. Turned red, as a hang,
/// by a take that naps on without looking at the runs that failed (`model::nap`), and by one that
/// sleeps on such a lock instead (`model::mark_lock`).
#[test]
fn a_lock_a_deadlocked_run_keeps_fails_its_next_taker_with_the_deadlock() {
    static LOCK: Mutex<u32> = Mutex::new(0);

    let failed = catch_unwind(|| {
        model::check_with(watched(), || {
            let hold = LOCK.lock();
            let waits = spawn_fn(|| *LOCK.lock() += 1).expect("a thread of the model");
            waits.join();
            drop(hold);
        })
    });
    let failure = failed.expect_err("CONTROL: the search deadlocks");
    assert!(said(&*failure).contains("deadlock: every thread"));

    let takers = std::thread::spawn(|| {
        let _expected = wz_test_panics::expected();
        let outside = catch_unwind(|| *LOCK.lock() += 1);
        let searched = catch_unwind(|| model::check(|| *LOCK.lock() += 1));
        [("a thread outside", outside), ("a later search", searched)]
    });
    until(
        "both takers of the lock the deadlocked run keeps end",
        || takers.is_finished(),
    );
    for (taker, took) in takers.join().expect("the takers' panics are caught") {
        let failure = said(&*took.expect_err("the lock is kept"));
        assert!(
            failure.contains("kept by a thread of an earlier run")
                && failure.contains("deadlock: every thread"),
            "{taker} fails with something else: {failure}"
        );
    }
}

/// A thread outside that comes to a lock a run has marks nothing in it and takes it once the run lets
/// go, so a run whose own thread waits for the lock too is searched as it is alone. Each run holds the
/// lock until a thread outside comes to it. Turned red by one counted among the run's sleepers
/// (`AtomicU32::mark_lock`): the run's release then hands the lock to either, and where it is the one
/// outside, the run's sleeper is woken by nobody.
#[test]
fn a_thread_outside_that_finds_a_run_in_a_lock_marks_nothing_in_it() {
    static LOCK: Mutex<u32> = Mutex::new(0);
    static INSIDE: AtomicBool = AtomicBool::new(false);
    static COMES: AtomicBool = AtomicBool::new(false);
    static SEARCHED: AtomicBool = AtomicBool::new(false);

    let outside = std::thread::spawn(|| {
        until("the search's end", || {
            if INSIDE.load(Ordering::SeqCst) {
                COMES.store(true, Ordering::SeqCst);
                drop(LOCK.lock());
                COMES.store(false, Ordering::SeqCst);
            }
            SEARCHED.load(Ordering::SeqCst)
        });
    });
    let searched = catch_unwind(|| {
        model::check(|| {
            let waits = spawn_fn(|| *LOCK.lock() += 1).expect("a thread of the model");
            let mut held = LOCK.lock();
            INSIDE.store(true, Ordering::SeqCst);
            until("a thread outside comes to the lock", || {
                COMES.load(Ordering::SeqCst)
            });
            model::switch_point();
            INSIDE.store(false, Ordering::SeqCst);
            *held += 1;
            drop(held);
            waits.join();
        });
    });
    SEARCHED.store(true, Ordering::SeqCst);
    outside.join().expect("the thread outside ran");
    assert!(searched.is_ok(), "the search failed");
}

/// A run whose thread waits on the host for good fails, and does not hang. Turned red, as a hang, by a
/// search that waits for its run without looking at it.
#[test]
#[should_panic(expected = "without reaching a point of the model")]
fn a_thread_that_waits_outside_the_model_fails_its_run_and_does_not_hang_it() {
    model::check_with(watched(), || loop {
        std::thread::park();
    });
}

/// A run whose two threads wait on the host again and again, with a point of the model between two
/// waits, so the model chooses between them at each, fails and does not hang. By which of its two
/// signs is the host's to say: a wait held off the processor for the search's bound reads as one that
/// never ends. Turned red, as a hang, by a guard that reads a point passed or a choice made as the run
/// going on.
#[test]
#[should_panic(expected = "of the host's time")]
fn threads_that_wait_outside_the_model_again_and_again_fail_their_run_and_do_not_hang_it() {
    model::check_with(watched(), || {
        let word = Arc::new(AtomicU32::new(0));
        let waits = || {
            let word = Arc::clone(&word);
            move || loop {
                let mut looks = 0;
                until("a second look, which the model does not see", || {
                    looks += 1;
                    looks > 1
                });
                word.fetch_add(1, Ordering::Relaxed);
            }
        };
        let _other = spawn_fn(waits()).expect("a thread of the model");
        waits()();
    });
}
