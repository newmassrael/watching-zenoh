// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A thread asleep on a word of this crate's is woken by the system, by a release, a notification
//! and an unpark, and a thread nobody joins runs on. A wait here has no deadline, or one no test comes
//! to, so a wake that never reaches its sleeper is a hang and no wait that ran out.

use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

use wz_host_sync::{
    current_thread, spawn_on, Condvar, Mutex, Parker, RawCondvar, RawLock, RawMutex, ThreadRecord,
};
use wz_host_test_support::stall::until;

/// Four threads add a hundred each to one counter read and written apart under the lock: no addition
/// is lost, and no wake of the lock's is. Which orders of them there are is the model's; that real
/// threads on real processors are kept apart is this one's.
#[test]
fn a_lock_excludes_across_threads() {
    let count = Mutex::new(0_u32);
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| {
                for _ in 0..100 {
                    let mut held = count.lock();
                    let seen = *held;
                    std::hint::black_box(&mut held);
                    *held = seen + 1;
                }
            });
        }
    });
    assert_eq!(*count.lock(), 400);
}

/// The system wakes a thread asleep on a held lock's word at its release: it takes the lock and lets
/// it go, leaving the word free. Turned red, as a hang, by a release that does not wake it.
#[test]
fn a_sleeper_counts_itself_on_the_lock_and_its_release_wakes_it() {
    let lock = RawLock::new();
    std::thread::scope(|threads| {
        lock.lock();
        threads.spawn(|| {
            lock.lock();
            // SAFETY: this thread holds it.
            unsafe { lock.unlock() };
        });
        until("the waiter counts itself on the lock", || lock.is_awaited());
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
    });
    assert!(lock.try_lock(), "nothing holds it");
    assert!(!lock.is_awaited(), "nobody sleeps on it");
    // SAFETY: this thread holds it.
    unsafe { lock.unlock() };
}

/// The system wakes a thread asleep on the condition variable once another has set the flag under
/// the lock and notified, and it sees the flag set. Turned red, as a hang, by a notification that
/// wakes nobody.
#[test]
fn a_waiter_wakes_on_the_notification_and_sees_the_write() {
    // Whether the flag is set, and whether its waiter waits: raised under the lock its wait lets go,
    // so a read of it under the lock is of a thread that waits.
    let flag = Mutex::new((false, false));
    let changed = Condvar::new();
    std::thread::scope(|threads| {
        threads.spawn(|| {
            until("the waiter waits", || flag.lock().1);
            flag.lock().0 = true;
            changed.notify_one();
        });
        let mut held = flag.lock();
        held.1 = true;
        while !held.0 {
            held = changed.wait(held);
        }
    });
}

/// The system ends a wait for an interval nothing notifies and says its time ran out, and ends one a
/// thread notifies long before its time and says it did not. Turned red, as a hang, by a wait given
/// its interval as a reading of the clock, and by one that answers either as the other.
#[test]
fn a_wait_for_an_interval_says_whether_its_time_ran_out() {
    let told = Mutex::new((false, false));
    let changed = Condvar::new();
    let mut held = told.lock();
    loop {
        let (again, timed_out) = changed.wait_timeout_ms(held, 1);
        held = again;
        if timed_out {
            break;
        }
    }
    drop(held);
    std::thread::scope(|threads| {
        threads.spawn(|| {
            until("the waiter waits", || told.lock().1);
            told.lock().0 = true;
            changed.notify_all();
        });
        let mut held = told.lock();
        held.1 = true;
        while !held.0 {
            let (again, timed_out) = changed.wait_timeout_ms(held, u64::MAX);
            assert!(!timed_out, "the notification ends the wait");
            held = again;
        }
    });
}

/// One notification ends every timed wait on a condition variable, and the waits after it are timed
/// again. Turned red, as a hang, by a notification that ends the wait of one timed waiter alone, a
/// wake that does not reach a timed sleep (Windows' waiter whose timer it does not set due), or a
/// waiter given back still marked on the word.
#[test]
fn one_notification_ends_every_timed_wait_on_a_condvar() {
    const WAITING: u32 = 8;
    let lock = RawLock::new();
    let changed = RawCondvar::new();
    // Both written under the lock alone.
    let (told, waiting) = (AtomicU32::new(0), AtomicU32::new(0));
    for round in 1..=3 {
        std::thread::scope(|threads| {
            for _ in 0..WAITING {
                threads.spawn(|| {
                    lock.lock();
                    // Counted under the lock its wait lets go, so a count read under the lock is of
                    // threads that wait.
                    waiting.fetch_add(1, Ordering::Relaxed);
                    while told.load(Ordering::Relaxed) < round {
                        // SAFETY: this thread holds the lock.
                        unsafe { changed.wait_until(&lock, u64::MAX) };
                    }
                    waiting.fetch_sub(1, Ordering::Relaxed);
                    // SAFETY: this thread holds the lock.
                    unsafe { lock.unlock() };
                });
            }
            until("every waiter waits", || {
                lock.lock();
                let all = waiting.load(Ordering::Relaxed) == WAITING;
                if all {
                    told.store(round, Ordering::Relaxed);
                }
                // SAFETY: this thread holds the lock.
                unsafe { lock.unlock() };
                all
            });
            changed.notify_all();
        });
    }
}

/// The system wakes a thread asleep in a timed park long before its deadline. Turned red, as a hang,
/// by an unpark that wakes nobody.
#[test]
fn a_wake_ends_a_timed_park_long_before_its_deadline() {
    let parker = Parker::new();
    std::thread::scope(|threads| {
        let parked = threads.spawn(|| (0..100).all(|_| parker.park_timeout_ns(u64::MAX)));
        until("a wake ends each of its parks", || {
            parker.unpark();
            parked.is_finished()
        });
        assert!(parked.join().expect("the thread parked"), "each wake came");
    });
}

/// A thread dropped unjoined runs on to its end. Turned red, as a hang, by a drop that ends it.
#[test]
fn a_thread_dropped_unjoined_runs_on() {
    let go = Arc::new(AtomicBool::new(false));
    let ran = Arc::new(AtomicUsize::new(0));
    // The thread may end after the test, so nothing gives its record back.
    let record = NonNull::from(Box::leak(Box::new(ThreadRecord::new())));
    let thread = {
        let (go, ran) = (Arc::clone(&go), Arc::clone(&ran));
        let body = move || {
            until("its handle is dropped", || go.load(Ordering::SeqCst));
            ran.store(current_thread(), Ordering::SeqCst);
        };
        // SAFETY: the record is free and lies where it is for the process's life.
        unsafe { spawn_on(record, None, body) }.expect("a host gives a thread")
    };
    let id = thread.id();
    drop(thread);
    go.store(true, Ordering::SeqCst);
    let of = until("the detached thread runs to its end", || {
        let of = ran.load(Ordering::SeqCst);
        (of != 0).then_some(of)
    });
    assert_eq!(of, id);
}
