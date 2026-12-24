// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The model checker's guard against a thread of a run that waits on what the model does not see
//! (`wz_host_sync::model`): a lock, a sleep or a socket of the host's would leave the thread whose
//! turn it is running for ever, and the search hanging on it, were the run not failed once that
//! thread has reached no point of the model for a span of the host's time, or once the run has
//! passed points for that span with the model's clock standing still, as threads that wait on the
//! host again and again in shorter waits do. That span is the subject, so this file waits on the
//! host's clock, apart from the models that read only the model's (`model_locks.rs`).
//!
//! And the one thing of the process's a run's threads share with the threads outside it, a lock:
//! one held outside is waited for and shows in no schedule, one the run has is marked by no thread
//! outside, and a run that fails leaves none taken, or, where its thread is in one for good, fails
//! who comes to take it.
//!
//! A build of one thread starts no thread, so it holds none of this.

#![cfg(not(feature = "one-thread"))]

mod models {
    use std::sync::atomic::AtomicBool;
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    use wz_host_sync::atomic::{AtomicU32, Ordering};
    use wz_host_sync::{model, spawn_fn, Mutex};

    /// How long a wait of the host's may take before a test calls it a hang: a guard, never a
    /// verdict.
    const HANG: Duration = Duration::from_secs(30);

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

    /// A lock of the process's that a thread outside the run holds as the run takes it is waited
    /// for, and the wait is no choice of the search: it makes as many runs beside a thread that
    /// takes the lock again and again as it makes alone. The first run takes the lock while it is
    /// held, which is the CONTROL that the two meet. Turned red, as a deadlock, by a take that
    /// sleeps in the model on a word a thread outside is to free, and as another count of runs, or
    /// a run that does not replay, by one that passes a point while it waits
    /// (`AtomicU32::take_lock`).
    #[test]
    fn a_lock_held_outside_the_run_is_waited_for_and_shows_in_no_schedule() {
        static ALONE: Mutex<u32> = Mutex::new(0);
        static SHARED: Mutex<u32> = Mutex::new(0);
        static REACHED: AtomicBool = AtomicBool::new(false);
        static SEARCHED: AtomicBool = AtomicBool::new(false);

        let search = model::Search::default();
        let alone = model::check_with(search, || two_takers(&ALONE));
        assert!(alone > 1, "CONTROL: the two takers have several schedules");

        let (held, is_held) = mpsc::channel();
        let (ends, ended) = mpsc::channel();
        let _outside = std::thread::spawn(move || {
            let first = SHARED.lock();
            held.send(()).expect("the test waits for the hold");
            while !REACHED.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(Duration::from_millis(50));
            drop(first);
            let mut takes = 0_u32;
            while !SEARCHED.load(Ordering::SeqCst) {
                let hold = SHARED.lock();
                std::thread::sleep(Duration::from_micros(50));
                drop(hold);
                takes += 1;
                std::thread::yield_now();
            }
            ends.send(takes).expect("the test waits for the end");
        });
        is_held.recv().expect("the outside thread holds the lock");
        let shared = std::panic::catch_unwind(|| {
            model::check_with(search, || {
                REACHED.store(true, Ordering::SeqCst);
                two_takers(&SHARED);
            })
        });
        SEARCHED.store(true, Ordering::SeqCst);
        assert_eq!(shared.ok(), Some(alone));
        let takes = ended.recv_timeout(HANG).expect("the outside thread ends");
        assert!(takes > 0, "CONTROL: the lock was taken beside the search");
    }

    /// A run that fails with one of its threads holding a lock of the process's and another asleep
    /// on it leaves the lock free: a thread outside takes it. Turned red, as the hang this fails
    /// on, by a thread of a failed run that waits for good inside the lock (`model::leaves`).
    #[test]
    fn a_run_that_fails_inside_a_lock_of_the_process_leaves_it_free() {
        static LOCK: Mutex<u32> = Mutex::new(0);
        static CONTENDED: AtomicBool = AtomicBool::new(false);

        let failed = std::panic::catch_unwind(|| {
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
                    // The holder is at a point with the lock held, and the waiter came to it: it
                    // is asleep in it, or about to take it.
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
        let (took, taken) = mpsc::channel();
        let _taker = std::thread::spawn(move || {
            *LOCK.lock() += 1;
            took.send(()).expect("the test waits for the take");
        });
        assert!(
            taken.recv_timeout(HANG).is_ok(),
            "the failed run left the lock taken"
        );
    }

    /// What the panic `payload` said.
    fn said(payload: &(dyn std::any::Any + Send)) -> String {
        payload
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default()
    }

    /// A run that deadlocks with a lock of the process's held by a thread that waits for another of
    /// the run keeps the lock for good, and who takes it later fails with that deadlock and does not
    /// hang: a thread outside, and a thread of a later search, whose failure says the same. Turned
    /// red, as the hang this fails on, by a take that naps on without looking at the runs that
    /// failed (`model::nap`), and by one that sleeps on such a lock instead (`model::mark_lock`).
    #[test]
    fn a_lock_a_deadlocked_run_keeps_fails_its_next_taker_with_the_deadlock() {
        static LOCK: Mutex<u32> = Mutex::new(0);

        let search = model::Search {
            stuck: Duration::from_millis(100),
            ..model::Search::default()
        };
        let failed = std::panic::catch_unwind(|| {
            model::check_with(search, || {
                let hold = LOCK.lock();
                let waits = spawn_fn(|| *LOCK.lock() += 1).expect("a thread of the model");
                waits.join();
                drop(hold);
            })
        });
        let failure = failed.expect_err("CONTROL: the search deadlocks");
        assert!(said(&*failure).contains("deadlock: every thread"));

        let (ends, ended) = mpsc::channel();
        let _taker = std::thread::spawn(move || {
            let outside = std::panic::catch_unwind(|| *LOCK.lock() += 1);
            ends.send(outside).expect("the test waits for the take");
            let searched = std::panic::catch_unwind(|| model::check(|| *LOCK.lock() += 1));
            ends.send(searched).expect("the test waits for the search");
        });
        for taker in ["a thread outside", "a later search"] {
            let took = ended.recv_timeout(HANG).unwrap_or_else(|_| {
                panic!("{taker} hangs on the lock the deadlocked run keeps");
            });
            let failure = said(&*took.expect_err("the lock is kept"));
            assert!(
                failure.contains("kept by a thread of an earlier run")
                    && failure.contains("deadlock: every thread"),
                "{taker} fails with something else: {failure}"
            );
        }
    }

    /// A thread outside that comes to a lock a run has marks nothing in it and takes it once the
    /// run lets go, so a run whose own thread waits for the lock too is searched as it is alone.
    /// The holder stays in the lock on the host's time, which lets the thread outside come to it.
    /// Turned red by one counted among the run's sleepers (`AtomicU32::mark_lock`): the run's
    /// release then hands the lock to either, and where it is the one outside, the run's sleeper is
    /// woken by nobody.
    #[test]
    fn a_thread_outside_that_finds_a_run_in_a_lock_marks_nothing_in_it() {
        static LOCK: Mutex<u32> = Mutex::new(0);
        static INSIDE: AtomicBool = AtomicBool::new(false);
        static SEARCHED: AtomicBool = AtomicBool::new(false);

        let (ends, ended) = mpsc::channel();
        let _outside = std::thread::spawn(move || {
            let mut came = 0_u32;
            while !SEARCHED.load(Ordering::SeqCst) {
                if INSIDE.load(Ordering::SeqCst) {
                    came += 1;
                    drop(LOCK.lock());
                }
                std::thread::yield_now();
            }
            ends.send(came).expect("the test waits for the end");
        });
        let searched = std::panic::catch_unwind(|| {
            model::check(|| {
                let waits = spawn_fn(|| *LOCK.lock() += 1).expect("a thread of the model");
                let mut held = LOCK.lock();
                INSIDE.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(1));
                model::switch_point();
                std::thread::sleep(Duration::from_millis(1));
                INSIDE.store(false, Ordering::SeqCst);
                *held += 1;
                drop(held);
                waits.join();
            });
        });
        SEARCHED.store(true, Ordering::SeqCst);
        assert!(searched.is_ok(), "the search failed");
        let came = ended.recv_timeout(HANG).expect("the outside thread ends");
        assert!(came > 0, "CONTROL: the thread outside came to the lock");
    }

    /// A run whose thread sleeps on the host's own sleep fails once the thread has reached no
    /// point of the model for the search's bound, and does not hang. The sleep is three hundred
    /// times the bound, so the run cannot end before the bound fails it.
    #[test]
    #[should_panic(expected = "without reaching a point of the model")]
    fn a_thread_that_waits_outside_the_model_fails_its_run_and_does_not_hang_it() {
        let search = model::Search {
            stuck: Duration::from_millis(100),
            ..model::Search::default()
        };
        model::check_with(search, || {
            std::thread::sleep(Duration::from_secs(30));
        });
    }

    /// A run whose two threads wait on the host's own sleep again and again, each wait a tenth of
    /// the search's bound and a point of the model between two, so the model chooses between them
    /// at each, fails once it has passed points for the bound with the model's clock standing
    /// still, and does not hang. Turned red, as a hang, by a guard that reads a point passed or a
    /// choice made as the run going on.
    #[test]
    #[should_panic(expected = "while the model's clock stood still")]
    fn threads_that_wait_outside_the_model_again_and_again_fail_their_run_and_do_not_hang_it() {
        let search = model::Search {
            stuck: Duration::from_millis(100),
            ..model::Search::default()
        };
        model::check_with(search, || {
            let word = Arc::new(AtomicU32::new(0));
            let waits = || {
                let word = Arc::clone(&word);
                move || loop {
                    std::thread::sleep(Duration::from_millis(10));
                    word.fetch_add(1, Ordering::Relaxed);
                }
            };
            let _other = spawn_fn(waits()).expect("a thread of the model");
            waits()();
        });
    }

    /// CONTROL of the one above: a run whose thread waits on the host as long, again and again,
    /// and on the model's clock between two waits, ends: its clock moves, so it goes on. Turned
    /// red by a guard that fails a run on the host's time alone.
    #[test]
    fn a_thread_whose_model_clock_moves_between_its_host_waits_ends_its_run() {
        let search = model::Search {
            stuck: Duration::from_millis(100),
            ..model::Search::default()
        };
        model::check_with(search, || {
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(10));
                wz_host_sync::sleep_ms(1);
            }
        });
    }
}
