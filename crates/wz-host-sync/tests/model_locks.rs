// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The model checker's own models of this crate's lock, condition variable, parker, clock and
//! threads (`wz_host_sync::model`): each is run under every schedule of its threads up to the
//! checker's bound, and a deadlock among them fails the search instead of hanging it.
//!
//! The faults each model looks for are written first, as models the checker must refuse: a lock
//! its holder takes again, two locks taken in opposite orders, an increment read and written in two
//! steps, a wake given before its waiter sleeps. Each refusal is what makes the twin that passes a
//! finding and not a search that could not see.
//!
//! A build of one thread starts no thread and its lock is a flag, so it holds none of these.

#![cfg(not(feature = "one-thread"))]

use wz_test_panics as _;

mod models {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::Arc;

    use wz_host_sync::model::{self, check};
    use wz_host_sync::{
        spawn_fn, std_thread, Condvar, Mutex, Parker, RawCondvar, RawLock, ThreadRole,
    };

    /// The checker's refusal of a lock that its holder takes again: the take sleeps on a word that only
    /// its own release would move, and with every thread asleep the checker reports a deadlock.
    #[test]
    #[should_panic(expected = "deadlock")]
    fn a_lock_its_holder_takes_again_is_a_deadlock_the_model_reports() {
        check(|| {
            let lock = Mutex::new(0_u32);
            let _held = lock.lock();
            let _again = lock.lock();
        });
    }

    /// Two threads that take two locks in opposite orders: the schedule that switches between the
    /// first take and the second leaves each waiting for the other's lock, which the search reaches.
    #[test]
    #[should_panic(expected = "deadlock")]
    fn two_locks_taken_in_opposite_orders_deadlock_in_a_schedule_the_search_reaches() {
        check(|| {
            let locks = Arc::new((Mutex::new(()), Mutex::new(())));
            let other = {
                let locks = Arc::clone(&locks);
                spawn_fn(move || {
                    let _second = locks.1.lock();
                    let _first = locks.0.lock();
                })
                .expect("a thread of the model")
            };
            {
                let _first = locks.0.lock();
                let _second = locks.1.lock();
            }
            other.join();
        });
    }

    /// CONTROL of the one above: the same two threads taking the locks in one order end in every
    /// schedule.
    #[test]
    fn two_locks_taken_in_one_order_end_in_every_schedule() {
        check(|| {
            let locks = Arc::new((Mutex::new(0_u32), Mutex::new(0_u32)));
            let other = {
                let locks = Arc::clone(&locks);
                spawn_fn(move || {
                    let mut first = locks.0.lock();
                    let mut second = locks.1.lock();
                    *first += 1;
                    *second += 1;
                })
                .expect("a thread of the model")
            };
            {
                let mut first = locks.0.lock();
                let mut second = locks.1.lock();
                *first += 1;
                *second += 1;
            }
            other.join();
            assert_eq!((*locks.0.lock(), *locks.1.lock()), (2, 2));
        });
    }

    /// A scope's threads borrow from the thread that opened it, hand back what they made, and have
    /// all ended when it returns, joined or not. Turned red by a scope that returns with a thread
    /// still to run: the schedule that runs the unjoined one last then counts one short.
    #[test]
    fn a_scope_ends_once_every_thread_it_started_has() {
        check(|| {
            let count = Mutex::new(0_u32);
            let made = model::scope(|scope| {
                let joined = scope.spawn(|| {
                    *count.lock() += 1;
                    7
                });
                scope.spawn(|| *count.lock() += 1);
                joined.join()
            });
            assert_eq!((made, *count.lock()), (7, 2));
        });
    }

    /// A panic of a thread a scope started fails the run with what it said, as any thread's does,
    /// and the thread that opened the scope goes no further.
    #[test]
    #[should_panic(expected = "said inside a scope's thread")]
    fn a_panic_in_a_scopes_thread_fails_the_run() {
        check(|| {
            let word = 1_u32;
            model::scope(|scope| {
                scope.spawn(|| assert_eq!(word, 2, "said inside a scope's thread"));
            });
        });
    }

    /// A panic of the thread that opened a scope fails the run with what it said, though a thread
    /// it started waits for it and the two would otherwise be a deadlock.
    #[test]
    #[should_panic(expected = "said beside a scope's thread")]
    fn a_panic_beside_a_scopes_thread_fails_the_run_with_what_it_said() {
        check(|| {
            let parker = Parker::new();
            model::scope(|scope| {
                scope.spawn(|| parker.park());
                panic!("said beside a scope's thread");
            });
        });
    }

    /// Add one to `count` in two steps, a read and a write, with a point between them where the
    /// checker may run the other thread.
    fn add_apart(count: &AtomicU32) {
        let seen = count.load(Ordering::Relaxed);
        model::switch_point();
        count.store(seen + 1, Ordering::Relaxed);
    }

    /// Two threads that each add one in two steps with no lock: the schedule that runs the other's
    /// read between them loses an increment, which the search reaches.
    #[test]
    #[should_panic(expected = "an increment was lost")]
    fn an_increment_read_and_written_apart_is_lost_in_a_schedule_the_search_reaches() {
        check(|| {
            let count = Arc::new(AtomicU32::new(0));
            let other = {
                let count = Arc::clone(&count);
                spawn_fn(move || add_apart(&count)).expect("a thread of the model")
            };
            add_apart(&count);
            other.join();
            assert_eq!(count.load(Ordering::Relaxed), 2, "an increment was lost");
        });
    }

    /// CONTROL of the one above: the same two steps under the lock lose no increment in any schedule,
    /// the point between them included.
    #[test]
    fn an_increment_read_and_written_under_the_lock_is_never_lost() {
        check(|| {
            let count = Arc::new(Mutex::new(0_u32));
            let add = |count: &Mutex<u32>| {
                let mut held = count.lock();
                let seen = *held;
                model::switch_point();
                *held = seen + 1;
            };
            let other = {
                let count = Arc::clone(&count);
                spawn_fn(move || add(&count)).expect("a thread of the model")
            };
            add(&count);
            other.join();
            assert_eq!(*count.lock(), 2);
        });
    }

    /// A waiter that reads its condition outside the lock and then waits once: the schedule that
    /// sets the condition and notifies between the read and the wait leaves the waiter asleep with
    /// nothing left to wake it, which the checker reports as a deadlock.
    #[test]
    #[should_panic(expected = "deadlock")]
    fn a_wake_given_between_the_read_of_a_condition_and_the_wait_is_lost() {
        check(|| {
            let shared = Arc::new((Mutex::new(()), Condvar::new(), AtomicBool::new(false)));
            let other = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    shared.2.store(true, Ordering::Relaxed);
                    shared.1.notify_all();
                })
                .expect("a thread of the model")
            };
            if !shared.2.load(Ordering::Relaxed) {
                model::switch_point();
                let held = shared.0.lock();
                drop(shared.1.wait(held));
            }
            other.join();
        });
    }

    /// CONTROL of the one above: the condition written and read under the lock, the wait in a loop
    /// on it, ends in every schedule.
    #[test]
    fn a_condition_written_and_read_under_the_lock_is_never_missed() {
        check(|| {
            let shared = Arc::new((Mutex::new(false), Condvar::new()));
            let other = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    *shared.0.lock() = true;
                    shared.1.notify_all();
                })
                .expect("a thread of the model")
            };
            let mut held = shared.0.lock();
            while !*held {
                held = shared.1.wait(held);
            }
            drop(held);
            other.join();
        });
    }

    /// A timed wait that nothing notifies ends at its deadline exactly, on the model's clock, which
    /// moved only because every thread slept.
    #[test]
    fn a_timed_wait_nothing_notifies_ends_at_its_deadline_on_the_models_clock() {
        check(|| {
            let lock = Mutex::new(());
            let condvar = Condvar::new();
            let before = model::now_ns();
            let (held, timed_out) = condvar.wait_timeout_ms(lock.lock(), 250);
            drop(held);
            assert!(timed_out, "nothing notified the wait");
            assert_eq!(model::now_ns() - before, 250_000_000);
        });
    }

    /// A wait for an interval ends at the notification with none of its time gone, in whichever order
    /// the two threads come, says the time did not run out, and reads no clock. Turned red by a wait
    /// that makes a deadline of the clock itself, or one that answers a notified wait as run out.
    #[test]
    fn a_notified_wait_for_an_interval_ends_with_its_time_left_and_reads_no_clock() {
        check(|| {
            let lock = RawLock::new();
            let changed = RawCondvar::new();
            // Written and read under the lock.
            let told = AtomicBool::new(false);
            let before = model::now_ns();
            model::scope(|threads| {
                threads.spawn(|| {
                    lock.lock();
                    told.store(true, Ordering::Relaxed);
                    // SAFETY: this thread holds the lock.
                    unsafe { lock.unlock() };
                    changed.notify_all();
                });
                lock.lock();
                while !told.load(Ordering::Relaxed) {
                    // SAFETY: this thread holds the lock.
                    let ran_out = unsafe { changed.wait_for(&lock, 250_000_000) };
                    assert!(!ran_out, "the notification ends the wait");
                }
                // SAFETY: the wait gave the lock back to this thread.
                unsafe { lock.unlock() };
            });
            assert_eq!(model::now_ns(), before, "none of its time went by");
            assert_eq!(model::clock_reads(), 0, "the host's clock is not read");
        });
    }

    /// Two threads that sleep for different times end in the order of their deadlines in every
    /// schedule: the clock moves only when both sleep, to the nearer deadline first.
    /// A simulation's one thread sleeps, and the model's clock moves by exactly what it slept,
    /// however long the host kept the test's thread; the run is the simulation's whole search.
    #[test]
    fn a_simulations_sleep_moves_the_models_clock_by_exactly_what_it_slept() {
        static RAN: AtomicBool = AtomicBool::new(false);
        model::simulate(|| {
            let before = wz_host_sync::monotonic_ns();
            wz_host_sync::sleep_ms(250);
            assert_eq!(wz_host_sync::monotonic_ns() - before, 250_000_000);
            RAN.store(true, Ordering::SeqCst);
        });
        assert!(
            RAN.load(Ordering::SeqCst),
            "the simulation ran its scenario"
        );
    }

    /// A simulation that starts a second thread, which takes the lock its first takes, has more
    /// schedules than its one run: the model could choose between the two at the take, and the
    /// simulation refuses to stand for the search that would try both.
    #[test]
    #[should_panic(expected = "more schedules than one")]
    fn a_simulation_whose_run_could_choose_between_threads_is_refused() {
        model::simulate(|| {
            let counter = Arc::new(Mutex::new(0_u32));
            let other = {
                let counter = Arc::clone(&counter);
                spawn_fn(move || *counter.lock() += 1).expect("a thread of the model")
            };
            *counter.lock() += 1;
            other.join();
        });
    }

    /// A run in one order is one schedule: a thread that stands back amid its steps lets the other
    /// make its own, and goes on once that one sleeps; of two that stood back the first to have done
    /// it goes on first. CONTROL: a thread asked to stand back past its steps never does. Turned red
    /// by a pick that keeps to the thread that reached the point, or one that takes the last back.
    #[test]
    fn a_thread_that_stands_back_goes_on_behind_the_others() {
        model::simulate(|| {
            model::in_one_order();
            let order = Arc::new(Mutex::new(Vec::new()));
            let first = {
                let order = Arc::clone(&order);
                spawn_fn(move || {
                    model::stand_back_after(0, 0);
                    model::switch_point();
                    assert!(model::stood_back());
                    order.lock().push("first");
                })
                .expect("a thread of the model")
            };
            let other = {
                let order = Arc::clone(&order);
                spawn_fn(move || {
                    model::stand_back_after(1_000, 0);
                    model::switch_point();
                    assert!(!model::stood_back());
                    order.lock().push("other");
                })
                .expect("a thread of the model")
            };
            model::switch_point();
            order.lock().push("starter");
            model::stand_back_after(0, 0);
            model::switch_point();
            order.lock().push("starter, back");
            first.join();
            other.join();
            assert_eq!(
                *order.lock(),
                ["starter", "other", "starter, back", "first"]
            );
        });
    }

    /// A thread that stands still as it sleeps to a deadline goes on once it no longer does, though every
    /// other thread sleeps to none. CONTROL: it stood still at some point it passed. Turned red by a clock
    /// moved once alone, to the deadline the thread stands still past, where the run then reads as a
    /// deadlock.
    #[test]
    fn a_thread_that_stands_still_past_its_deadline_goes_on() {
        const STILL_NS: u64 = 1_000;
        for points in 0.. {
            let stood = Arc::new(AtomicBool::new(false));
            let told = Arc::clone(&stood);
            model::simulate(move || {
                model::in_one_order();
                let sleeper = spawn_fn(move || {
                    model::stand_back_after(points, STILL_NS);
                    Parker::new().park_timeout_ns(1);
                    assert!(!model::stood_back() || model::now_ns() >= STILL_NS);
                    told.store(model::stood_back(), Ordering::Relaxed);
                })
                .expect("a thread of the model");
                sleeper.join();
            });
            if !stood.load(Ordering::Relaxed) {
                assert!(points > 0, "CONTROL");
                break;
            }
        }
    }

    /// The steps a scenario makes outside its search are one schedule, whose first thread goes on while
    /// it can, so the lost increment of two threads among them is not looked for and the search ends
    /// with its first run.
    #[test]
    fn what_runs_outside_the_search_is_one_schedule_of_it() {
        let runs = model::check_with(model::Search::default(), || {
            model::unsearched(lost_increment)
        });
        assert_eq!(runs, 1);
    }

    /// The schedules of the steps that come after a part outside the search are searched: the lost
    /// increment is found. Turned red by a run that stays in one order past that part.
    #[test]
    #[should_panic(expected = "an increment was lost")]
    fn what_follows_a_part_outside_the_search_is_searched() {
        check(|| {
            model::unsearched(model::switch_point);
            lost_increment();
        });
    }

    #[test]
    fn the_shorter_of_two_sleeps_ends_first_in_every_schedule() {
        check(|| {
            let order = Arc::new(Mutex::new(Vec::new()));
            let other = {
                let order = Arc::clone(&order);
                spawn_fn(move || {
                    wz_host_sync::sleep_ms(20);
                    order.lock().push(20);
                })
                .expect("a thread of the model")
            };
            wz_host_sync::sleep_ms(10);
            order.lock().push(10);
            other.join();
            assert_eq!(*order.lock(), [10, 20]);
        });
    }

    /// A wake given to a parker before its thread parks is kept, so the park that follows returns in
    /// every schedule, whichever comes first.
    #[test]
    fn a_parker_keeps_a_wake_given_before_its_park() {
        check(|| {
            let parker = Arc::new(Parker::new());
            let other = {
                let parker = Arc::clone(&parker);
                spawn_fn(move || parker.unpark()).expect("a thread of the model")
            };
            parker.park();
            other.join();
        });
    }

    /// The role of the threads of `std`'s the models start.
    static TAKER: ThreadRole = ThreadRole::new("model-taker");

    /// A thread of `std`'s started from a thread of a run is a thread of the run: its join is a
    /// wait of the model's, so a joiner that holds the lock the started thread takes first is a
    /// deadlock the model reports, not a join that hangs.
    #[test]
    #[should_panic(expected = "deadlock")]
    fn a_std_thread_joined_while_its_joiner_holds_the_lock_it_takes_is_a_deadlock() {
        check(|| {
            let lock = Arc::new(Mutex::new(0_u32));
            let held = lock.lock();
            let taker = {
                let lock = Arc::clone(&lock);
                std_thread::spawn(&TAKER, move || {
                    *lock.lock() += 1;
                })
                .expect("a thread of the model")
            };
            let _ = taker.join();
            drop(held);
        });
    }

    /// CONTROL of the one above: the joiner lets the lock go before it joins, so the started
    /// thread's increment is there after the join in every schedule, and the thread has a name of
    /// the role it was started for.
    #[test]
    fn a_std_thread_of_a_run_is_scheduled_and_joined_by_the_model() {
        check(|| {
            let lock = Arc::new(Mutex::new(0_u32));
            let taker = {
                let lock = Arc::clone(&lock);
                std_thread::spawn(&TAKER, move || {
                    let name = std::thread::current().name().map(String::from);
                    assert!(name.is_some_and(|name| name.starts_with("model-taker-")));
                    *lock.lock() += 1;
                })
                .expect("a thread of the model")
            };
            *lock.lock() += 1;
            taker.join().expect("the body did not panic");
            assert_eq!(*lock.lock(), 2, "both increments are there after the join");
        });
    }

    /// Outside a run a thread of `std`'s is `std`'s: a panic of its body is kept for its join.
    #[test]
    fn a_panic_of_a_std_threads_body_outside_a_run_is_kept_for_its_join() {
        let thread = std_thread::spawn(&TAKER, || {
            let _expected = wz_test_panics::expected();
            panic!("the body's own panic");
        })
        .expect("a thread of the host");
        assert!(thread.join().is_err(), "the join hands the panic back");
    }

    /// A thread that waits for another's flag by spinning, taking a lock at each turn and
    /// spinning with the processor's hint alone: the schedule that preempts the setter before its
    /// write and has no preemption left continues the spinner for ever, and the run fails once it
    /// has passed the checker's bound on points, instead of hanging.
    #[test]
    #[should_panic(expected = "points")]
    fn a_spin_with_the_processors_hint_alone_on_a_thread_held_back_never_ends() {
        let search = model::Search {
            preemptions: 1,
            ..model::Search::default()
        };
        model::check_with(search, || spin_for_a_flag(core::hint::spin_loop));
    }

    /// CONTROL of the one above: the same spin through the host's seam (`spin_loop`) gives way to
    /// the thread it waits on, so it ends in every schedule of the bound.
    #[test]
    fn a_spin_through_the_seam_gives_way_to_the_thread_it_waits_on() {
        let search = model::Search {
            preemptions: 1,
            ..model::Search::default()
        };
        let runs = model::check_with(search, || spin_for_a_flag(wz_host_sync::spin_loop));
        assert!(
            runs > 1,
            "the search made one run, so it chose no other schedule"
        );
    }

    /// The same through the host's yield (`yield_now`).
    #[test]
    fn a_wait_that_yields_gives_way_to_the_thread_it_waits_on() {
        let search = model::Search {
            preemptions: 1,
            ..model::Search::default()
        };
        model::check_with(search, || spin_for_a_flag(wz_host_sync::yield_now));
    }

    /// A thread that raises a flag under a lock, and the scenario's thread spinning for it, each
    /// turn of the spin a take of the lock and `turn`.
    fn spin_for_a_flag(turn: fn()) {
        let shared = Arc::new((Mutex::new(()), AtomicBool::new(false)));
        let setter = {
            let shared = Arc::clone(&shared);
            spawn_fn(move || {
                let _held = shared.0.lock();
                shared.1.store(true, Ordering::SeqCst);
            })
            .expect("a thread of the model")
        };
        while !shared.1.load(Ordering::SeqCst) {
            drop(shared.0.lock());
            turn();
        }
        setter.join();
    }

    /// Two threads that each add one in two steps with no lock, as above, and the count read.
    fn lost_increment() {
        let count = Arc::new(AtomicU32::new(0));
        let other = {
            let count = Arc::clone(&count);
            spawn_fn(move || add_apart(&count)).expect("a thread of the model")
        };
        add_apart(&count);
        other.join();
        assert_eq!(count.load(Ordering::Relaxed), 2, "an increment was lost");
    }

    /// CONTROL of the one below: with no preemption the search runs only the schedules that switch
    /// where a thread waits or ends, and none of them takes the two steps of one add apart.
    #[test]
    fn the_lost_increment_needs_a_preemption_the_search_without_one_does_not_make() {
        let search = model::Search {
            preemptions: 0,
            ..model::Search::default()
        };
        model::check_with(search, lost_increment);
    }

    /// Runs sampled by PCT's priorities meet the lost increment the search without a preemption
    /// misses: a change of priority between the two steps of the first add runs the other add
    /// whole between them.
    #[test]
    #[should_panic(expected = "sampled run")]
    fn sampled_runs_meet_the_lost_increment_the_search_without_a_preemption_misses() {
        let search = model::Search {
            preemptions: 0,
            sampled: Some(model::Sampled {
                seed: 0x5eed,
                runs: 64,
                depth: 2,
            }),
            ..model::Search::default()
        };
        model::check_with(search, lost_increment);
    }

    /// The runs a seed draws are the same each time it draws them, and are not all one schedule:
    /// the orders in which two threads write, read at the end of every run of two searches.
    #[test]
    fn the_runs_a_seed_draws_are_the_same_each_time_and_differ_among_themselves() {
        let draw = || {
            let log = Arc::new(std::sync::Mutex::new(Vec::new()));
            let kept = Arc::clone(&log);
            let search = model::Search {
                preemptions: 0,
                sampled: Some(model::Sampled {
                    seed: 7,
                    runs: 16,
                    depth: 3,
                }),
                ..model::Search::default()
            };
            model::check_with(search, move || {
                let order = Arc::new(Mutex::new(Vec::new()));
                let other = {
                    let order = Arc::clone(&order);
                    spawn_fn(move || {
                        for _ in 0..3 {
                            order.lock().push(1_u8);
                            model::switch_point();
                        }
                    })
                    .expect("a thread of the model")
                };
                for _ in 0..3 {
                    order.lock().push(0_u8);
                    model::switch_point();
                }
                other.join();
                let seen = order.lock().clone();
                kept.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(seen);
            });
            let drawn = log
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            drawn
        };
        let first = draw();
        assert_eq!(first, draw(), "one seed drew other runs the second time");
        let orders: std::collections::BTreeSet<&Vec<u8>> = first.iter().collect();
        assert!(orders.len() > 1, "the sampled runs ran one schedule only");
    }

    /// A search that is not bounded makes its sampled runs alone, and they still meet the lost
    /// increment.
    #[test]
    #[should_panic(expected = "sampled run")]
    fn a_search_of_sampled_runs_alone_meets_the_lost_increment() {
        let search = model::Search {
            bounded: false,
            sampled: Some(model::Sampled {
                seed: 0x5eed,
                runs: 64,
                depth: 2,
            }),
            ..model::Search::default()
        };
        model::check_with(search, lost_increment);
    }

    /// CONTROL of the one above: with no bounded search and no sampled run, a search makes none
    /// past the first, so a scenario that fails only under another schedule passes.
    #[test]
    fn a_search_with_no_bound_and_no_sample_makes_no_run_past_the_first() {
        let search = model::Search {
            bounded: false,
            ..model::Search::default()
        };
        assert_eq!(model::check_with(search, lost_increment), 0);
    }

    /// A thread of a run draws the run's own randomness: the same bytes in every run, so a
    /// schedule that branches on them is replayed as it was found.
    #[test]
    fn the_randomness_of_a_run_is_the_same_in_every_run() {
        let drawn = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = drawn.clone();
        model::check_with(model::Search::default(), move || {
            let mut bytes = [0u8; 12];
            assert!(wz_host_sync::random_fill(&mut bytes));
            seen.lock().unwrap().push(bytes);
        });
        let drawn = drawn.lock().unwrap();
        assert!(
            drawn.len() >= 2,
            "CONTROL: the search made more than one run"
        );
        assert!(drawn.iter().all(|bytes| *bytes == drawn[0]), "{drawn:?}");
        assert_ne!(drawn[0], [0u8; 12], "the run's generator gave no bytes");
    }

    /// A lock whose holder is left notes ([`wz_host_sync::NotedRawMutex`]), its value the count of
    /// notes made.
    type Noted = wz_host_sync::in_place::Mutex<u32, wz_host_sync::RawLock>;

    /// Let `held` go, making each note its let go is handed first: one added to the count a note.
    fn let_go_making(mut held: wz_host_sync::in_place::MutexGuard<'_, u32, wz_host_sync::RawLock>) {
        loop {
            match wz_host_sync::in_place::MutexGuard::unlock_noted(held) {
                Ok(()) => return,
                Err((back, notes)) => {
                    held = back;
                    *held += u32::from(notes);
                }
            }
        }
    }

    /// Take `lock`, make the notes the take was handed, and let it go as [`let_go_making`] does.
    fn hold_making(lock: &Noted) {
        let (mut held, notes) = lock.lock_noted();
        *held += u32::from(notes);
        let_go_making(held);
    }

    /// Leave one note to `lock`'s holder, or make it under the lock this leave took.
    fn leave_one(lock: &Noted) {
        if let Some(mut held) = lock.leave(1) {
            *held += 1;
            let_go_making(held);
        }
    }

    /// A timed take beside a holder that takes and lets go the lock in every schedule either takes
    /// the lock, as one holder at a time, or gives up with nothing of it left in the word: what each
    /// added is there once, and the lock is free after. Turned red by a timed take that gives up
    /// counted in the word (the holder's release hands the lock to nobody and the last take
    /// deadlocks), or one that takes a word handed to another (an addition lost).
    #[test]
    fn a_timed_take_beside_a_holder_takes_the_lock_or_leaves_no_trace() {
        check(|| {
            let lock = Mutex::new(0_u32);
            let taken = AtomicBool::new(false);
            model::scope(|threads| {
                threads.spawn(|| *lock.lock() += 1);
                if let Some(mut held) = lock.try_lock_for(1_000) {
                    *held += 1;
                    taken.store(true, Ordering::Relaxed);
                }
            });
            let made = 1 + u32::from(taken.load(Ordering::Relaxed));
            assert_eq!(*lock.lock(), made, "each take added once");
            assert!(lock.try_lock().is_some(), "the lock is free after");
        });
    }

    /// A note left beside a holder's take and let go is made once in every schedule: by the leaver,
    /// which finds the lock free, or by the holder, whose let go fails on the note and is handed it,
    /// and no note is left after. Turned red by a release that frees a word with a note in it
    /// (`RawLock::unlock_noted`), a leave that notes a free word or takes a held one
    /// (`RawLock::leave`), or a note left in the window between a holder's last look and its
    /// release, which no thread then makes.
    #[test]
    fn a_note_left_beside_a_holder_is_made_once() {
        check(|| {
            let lock = Noted::const_new(wz_host_sync::RawLock::new(), 0);
            model::scope(|threads| {
                threads.spawn(|| hold_making(&lock));
                leave_one(&lock);
            });
            assert_eq!(lock.noted(), 0, "no note left");
            assert_eq!(*lock.lock(), 1, "made once");
        });
    }

    /// A note left while the lock is handed to a sleeper is made once too: the sleeper's take of
    /// the handed word is handed it. Two holders, one of which may sleep on the other's hold, and a
    /// leaver. Turned red by a take of a handed word that drops its notes or leaves them in the
    /// word (`RawLock::take_handed`), or a hand-over made with a note left
    /// (`RawLock::release_noted`).
    #[test]
    fn a_note_left_to_a_handed_lock_is_made_by_the_sleeper_that_takes_it() {
        check(|| {
            let lock = Noted::const_new(wz_host_sync::RawLock::new(), 0);
            model::scope(|threads| {
                threads.spawn(|| hold_making(&lock));
                threads.spawn(|| hold_making(&lock));
                leave_one(&lock);
            });
            assert_eq!(lock.noted(), 0, "no note left");
            assert_eq!(*lock.lock(), 1, "made once");
        });
    }

    /// A note left to a lock whose takers are handed none, a plain take and a timed one among them, is
    /// made once too, by the let go of one of them: the take of a handed word puts the note it finds back in
    /// the word it then holds. Turned red by a take that drops it (`RawLock::keep_notes`).
    #[test]
    fn a_note_a_plain_take_is_handed_is_made_by_its_let_go() {
        check(|| {
            let lock = Noted::const_new(wz_host_sync::RawLock::new(), 0);
            model::scope(|threads| {
                threads.spawn(|| let_go_making(lock.lock()));
                threads.spawn(|| {
                    if let Some(held) = lock.try_lock_for(1_000) {
                        let_go_making(held);
                    }
                });
                leave_one(&lock);
            });
            assert_eq!(lock.noted(), 0, "no note left");
            assert_eq!(*lock.lock(), 1, "made once");
        });
    }

    /// A wait on a condition under a hold that was left a note ends at once with the lock held and the
    /// note in it, in each of its forms, and waits once the note is made. Turned red by a wait that lets go of
    /// the lock past the note (`RawMutex::unlock_to_wait`), whose note no thread then makes.
    #[test]
    fn a_wait_under_a_hold_left_a_note_ends_at_once() {
        use wz_host_sync::in_place::{Condvar, MutexGuard};
        use wz_host_sync::RawLock;

        check(|| {
            let lock = Noted::const_new(RawLock::new(), 0);
            let changed: Condvar<RawLock> = Condvar::over();
            let began_ns = model::now_ns();
            let mut held = lock.lock();
            assert!(lock.leave_held(1), "this thread holds it");
            held = changed.wait(held);
            let (back, ran_out) = changed.wait_timeout_ms(held, 5);
            assert!(!ran_out, "no time was waited");
            let mut looked = 0;
            let within = core::time::Duration::from_millis(5);
            let (back, over) = changed.wait_timeout_while(back, within, |_| {
                looked += 1;
                looked < 3
            });
            assert!(!over, "nor here, where the caller's condition ended it");
            assert_eq!(model::now_ns(), began_ns, "no wait slept");
            assert!(lock.try_lock().is_none(), "the lock held through each");
            assert_eq!(MutexGuard::take_notes(&back), 1, "the note kept");
            let (back, ran_out) = changed.wait_timeout_ms(back, 5);
            assert!(ran_out, "CONTROL: with none left the wait waits");
            drop(back);
        });
    }

    /// A thread that finds the lock held, leaves its holder a note and waits for nothing takes the lock or
    /// is told in every schedule: the holder that lets go last of those the note was handed to tells it,
    /// and a lock let go of between the try and the leave is tried again. Two holders, one of which may
    /// sleep on the other's hold and is handed the note with the lock, to hand on as it lets go. Turned red
    /// by a leave that notes no holder (`RawLock::leave_held`), or by a waiter that takes a leave with no
    /// holder for a wake to come.
    #[test]
    fn a_try_that_leaves_a_note_takes_the_lock_or_is_told() {
        use wz_host_sync::in_place::MutexGuard;

        check(|| {
            let lock = Noted::const_new(wz_host_sync::RawLock::new(), 0);
            let (took, told) = (AtomicBool::new(false), AtomicBool::new(false));
            let let_go = |mut held: MutexGuard<'_, u32, wz_host_sync::RawLock>| {
                while let Err((back, _)) = MutexGuard::unlock_noted(held) {
                    held = back;
                    told.store(true, Ordering::Release);
                }
            };
            let hold = || {
                let (held, notes) = lock.lock_noted();
                if notes != 0 {
                    assert!(lock.leave_held(notes), "this thread holds it");
                }
                let_go(held);
            };
            model::scope(|threads| {
                threads.spawn(hold);
                threads.spawn(hold);
                loop {
                    if let Some(held) = lock.try_lock() {
                        took.store(true, Ordering::Relaxed);
                        let_go(held);
                        break;
                    }
                    if lock.leave_held(1) {
                        break;
                    }
                }
            });
            assert!(
                took.load(Ordering::Relaxed) || told.load(Ordering::Acquire),
                "waits with no wake to come"
            );
            assert_eq!(lock.noted(), 0, "no note left");
        });
    }

    /// The fault those above look for, a holder that lets go past a note left to it, is one the
    /// search reaches: the release that finds the note fails, as a lock is never freed or handed
    /// with one in it.
    #[test]
    #[should_panic(expected = "a lock with a note left is let go of by")]
    fn a_holder_that_lets_go_past_a_note_is_refused() {
        check(|| {
            let lock = Noted::const_new(wz_host_sync::RawLock::new(), 0);
            model::scope(|threads| {
                threads.spawn(|| drop(lock.lock()));
                leave_one(&lock);
            });
        });
    }
}
