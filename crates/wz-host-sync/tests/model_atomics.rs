// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The model checker's memory-order model of the atomics of `wz_host_sync::atomic`, held by the
//! litmus tests of the C11 memory model: message passing, store buffering, coherence, the
//! atomicity of a read-modify-write and a release sequence.
//!
//! Each fault is written first, as a scenario the checker must refuse or an outcome it must reach:
//! a flag stored `Relaxed` that publishes nothing, an increment read and written in two steps, the
//! two stale reads of store buffering under `Relaxed`. Each is what makes its twin that passes a
//! finding and not a search that could not see a stale read.
//!
//! A build of one thread starts no thread, so it holds none of these.

#![cfg(not(feature = "one-thread"))]

use wz_test_panics as _;

mod models {
    use std::sync::atomic::AtomicBool as Seen;
    use std::sync::Arc;

    use core::ptr::NonNull;

    use wz_host_sync::atomic::{fence, AtomicU32, AtomicU8, Ordering};
    use wz_host_sync::model::{check, check_with, switch_point, Handover, Search};
    use wz_host_sync::{spawn_fn, spawn_on, Parker, RawLock, ThreadRecord};

    /// Message passing over a flag: one thread writes the data and then the flag, the other reads
    /// the flag and then the data. Under `order` for the flag's store and load, the data the reader
    /// finds where it saw the flag.
    fn message_passing(store: Ordering, load: Ordering) {
        check(move || {
            let shared = Arc::new((AtomicU32::new(0), AtomicU32::new(0)));
            let writer = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    shared.0.store(42, Ordering::Relaxed);
                    shared.1.store(1, store);
                })
                .expect("a thread of the model")
            };
            if shared.1.load(load) == 1 {
                assert_eq!(
                    shared.0.load(Ordering::Relaxed),
                    42,
                    "a stale read: the flag was seen and the data it publishes was not"
                );
            }
            writer.join();
        });
    }

    /// A flag stored and loaded `Relaxed` publishes nothing: the search reaches the run in which
    /// the reader sees the flag and reads the data's first value.
    #[test]
    #[should_panic(expected = "a stale read")]
    fn a_relaxed_flag_publishes_nothing_and_the_search_reaches_the_stale_read() {
        message_passing(Ordering::Relaxed, Ordering::Relaxed);
    }

    /// CONTROL of the one above: the flag stored `Release` and loaded `Acquire` publishes the data
    /// in every run.
    #[test]
    fn a_released_flag_acquired_publishes_the_data_in_every_run() {
        message_passing(Ordering::Release, Ordering::Acquire);
    }

    /// The flag stored `Release` but loaded `Relaxed` joins nothing: the stale read is reached.
    #[test]
    #[should_panic(expected = "a stale read")]
    fn a_released_flag_loaded_relaxed_publishes_nothing() {
        message_passing(Ordering::Release, Ordering::Relaxed);
    }

    /// Message passing over a stack of the host's, whose own lock orders the two for no checker: one thread
    /// writes the data and gives the stack a byte, the other takes the byte, if it came, and reads the
    /// data. `ordered`: the byte carries what was done before it (`Handover`).
    fn message_passing_over_a_stack(ordered: bool) {
        check(move || {
            let data = Arc::new(AtomicU32::new(0));
            let stack = Arc::new(std::sync::Mutex::new((false, Handover::default())));
            let writer = {
                let (data, stack) = (Arc::clone(&data), Arc::clone(&stack));
                spawn_fn(move || {
                    data.store(42, Ordering::Release);
                    switch_point();
                    let mut stack = stack.lock().expect("no thread panicked");
                    stack.0 = true;
                    if ordered {
                        stack.1.give();
                    }
                })
                .expect("a thread of the model")
            };
            switch_point();
            let came = {
                let stack = stack.lock().expect("no thread panicked");
                stack.1.take();
                stack.0
            };
            if came {
                assert_eq!(
                    data.load(Ordering::Acquire),
                    42,
                    "a stale read: the byte came and the data written before it was not seen"
                );
            }
            writer.join();
        });
    }

    /// CONTROL of the one below: with nothing carried, the search reaches the run in which the byte is
    /// taken and the data's first value read.
    #[test]
    #[should_panic(expected = "a stale read")]
    fn a_stack_the_checker_does_not_see_orders_nothing() {
        message_passing_over_a_stack(false);
    }

    /// What a thread took of a stack comes after what was done before it was given. Turned red by a
    /// clock left with either side (`Handover::give`, `Handover::take`).
    #[test]
    fn what_a_stack_carries_comes_after_what_its_sender_did() {
        message_passing_over_a_stack(true);
    }

    /// Store buffering: each thread stores to its own location and loads the other's. Whether the
    /// search reaches the run in which both loads read the first values.
    fn store_buffering(order: Ordering) -> bool {
        // Of this search alone: the tests of this file run at once, each search in its turn.
        let both_stale = Arc::new(Seen::new(false));
        let reached = Arc::clone(&both_stale);
        check(move || {
            // What the other thread read, handed over by its join, which orders it before the
            // read here: a plain atomic of `std`'s, outside the model.
            let shared = Arc::new((
                AtomicU32::new(0),
                AtomicU32::new(0),
                std::sync::atomic::AtomicU32::new(u32::MAX),
            ));
            let other = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    shared.1.store(1, order);
                    let read = shared.0.load(order);
                    shared.2.store(read, std::sync::atomic::Ordering::SeqCst);
                })
                .expect("a thread of the model")
            };
            shared.0.store(1, order);
            let mine = shared.1.load(order);
            other.join();
            let theirs = shared.2.load(std::sync::atomic::Ordering::SeqCst);
            if (mine, theirs) == (0, 0) {
                reached.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        });
        both_stale.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Under `Relaxed` both loads may read the first values, and the search reaches that run.
    #[test]
    fn relaxed_store_buffering_reaches_both_loads_stale() {
        assert!(store_buffering(Ordering::Relaxed));
    }

    /// CONTROL of the one above: under `SeqCst` one order holds every access, so a load after the
    /// other thread's store reads it, and no run has both stale.
    #[test]
    fn seq_cst_store_buffering_never_has_both_loads_stale() {
        assert!(!store_buffering(Ordering::SeqCst));
    }

    /// An increment made of a load and a store loses one of two: the search reaches the run in
    /// which both threads read the first value.
    #[test]
    #[should_panic(expected = "an increment lost")]
    fn an_increment_in_two_steps_loses_one_in_a_run_the_search_reaches() {
        check(|| {
            let count = Arc::new(AtomicU32::new(0));
            let other = {
                let count = Arc::clone(&count);
                spawn_fn(move || {
                    let seen = count.load(Ordering::Relaxed);
                    count.store(seen + 1, Ordering::Relaxed);
                })
                .expect("a thread of the model")
            };
            let seen = count.load(Ordering::Relaxed);
            count.store(seen + 1, Ordering::Relaxed);
            other.join();
            assert_eq!(count.load(Ordering::Relaxed), 2, "an increment lost");
        });
    }

    /// CONTROL of the one above: a read-modify-write reads the latest store, so two increments
    /// make two in every run, `Relaxed` as they are.
    #[test]
    fn two_read_modify_writes_both_count_in_every_run() {
        check(|| {
            let count = Arc::new(AtomicU32::new(0));
            let other = {
                let count = Arc::clone(&count);
                spawn_fn(move || {
                    count.fetch_add(1, Ordering::Relaxed);
                })
                .expect("a thread of the model")
            };
            count.fetch_add(1, Ordering::Relaxed);
            other.join();
            assert_eq!(count.load(Ordering::Relaxed), 2);
        });
    }

    /// Coherence: a thread that read a store never reads an earlier one of the same location after
    /// it, `Relaxed` as its loads are.
    #[test]
    fn a_load_never_reads_a_store_older_than_one_its_thread_read() {
        check(|| {
            let word = Arc::new(AtomicU32::new(0));
            let writer = {
                let word = Arc::clone(&word);
                spawn_fn(move || {
                    word.store(1, Ordering::Relaxed);
                    word.store(2, Ordering::Relaxed);
                })
                .expect("a thread of the model")
            };
            let first = word.load(Ordering::Relaxed);
            let second = word.load(Ordering::Relaxed);
            assert!(second >= first, "read {first}, then the older {second}");
            writer.join();
        });
    }

    /// A release sequence: a `Relaxed` read-modify-write of a flag a thread stored `Release` carries
    /// that release on, so a load that acquires the value it wrote sees the data the first thread
    /// wrote before its store.
    #[test]
    fn a_read_modify_write_carries_the_release_it_read() {
        check(|| {
            let shared = Arc::new((AtomicU32::new(0), AtomicU32::new(0)));
            let writer = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    shared.0.store(42, Ordering::Relaxed);
                    shared.1.store(1, Ordering::Release);
                })
                .expect("a thread of the model")
            };
            let bumper = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    let _ = shared
                        .1
                        .compare_exchange(1, 2, Ordering::Relaxed, Ordering::Relaxed);
                })
                .expect("a thread of the model")
            };
            if shared.1.load(Ordering::Acquire) == 2 {
                assert_eq!(shared.0.load(Ordering::Relaxed), 42);
            }
            writer.join();
            bumper.join();
        });
    }

    /// Message passing through fences: the flag stored and loaded `Relaxed`, a release fence before
    /// its store, and, where `acquire_fence`, an acquire fence after its load. Whether the search
    /// reaches the stale read.
    fn fenced_message_passing(acquire_fence: bool) {
        check(move || {
            let shared = Arc::new((AtomicU32::new(0), AtomicU32::new(0)));
            let writer = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    shared.0.store(42, Ordering::Relaxed);
                    fence(Ordering::Release);
                    shared.1.store(1, Ordering::Relaxed);
                })
                .expect("a thread of the model")
            };
            if shared.1.load(Ordering::Relaxed) == 1 {
                if acquire_fence {
                    fence(Ordering::Acquire);
                }
                assert_eq!(
                    shared.0.load(Ordering::Relaxed),
                    42,
                    "a stale read past a release fence"
                );
            }
            writer.join();
        });
    }

    /// A release fence alone publishes nothing to a reader with no acquire: the stale read is
    /// reached.
    #[test]
    #[should_panic(expected = "a stale read past a release fence")]
    fn a_release_fence_without_an_acquire_publishes_nothing() {
        fenced_message_passing(false);
    }

    /// CONTROL of the one above: the release fence and the acquire fence after the flag's load
    /// publish the data in every run.
    #[test]
    fn a_release_fence_and_an_acquire_fence_publish_the_data_in_every_run() {
        fenced_message_passing(true);
    }

    /// Message passing over a `Relaxed` flag, the data written under a lock the writer lets go of
    /// before it sets the flag; the reader that sees the flag takes that lock (`one_lock`), or
    /// another, before it reads the data.
    fn message_passing_over_locks(one_lock: bool) {
        check(move || {
            let shared = Arc::new((
                AtomicU32::new(0),
                AtomicU32::new(0),
                RawLock::new(),
                RawLock::new(),
            ));
            let writer = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    shared.2.lock();
                    shared.0.store(42, Ordering::Relaxed);
                    // SAFETY: taken above.
                    unsafe { shared.2.unlock() };
                    shared.1.store(1, Ordering::Relaxed);
                })
                .expect("a thread of the model")
            };
            if shared.1.load(Ordering::Relaxed) == 1 {
                let lock = if one_lock { &shared.2 } else { &shared.3 };
                lock.lock();
                // SAFETY: taken above.
                unsafe { lock.unlock() };
                assert_eq!(
                    shared.0.load(Ordering::Relaxed),
                    42,
                    "a stale read past two locks"
                );
            }
            writer.join();
        });
    }

    /// A lock orders the threads that take it and no other: data written under one is read stale
    /// by a thread that takes another. Turned red by a model whose every synchronisation orders
    /// every thread.
    #[test]
    #[should_panic(expected = "a stale read past two locks")]
    fn a_lock_orders_no_thread_that_takes_another() {
        message_passing_over_locks(false);
    }

    /// CONTROL of the one above: a thread that takes the lock after its holder let it go reads
    /// what the holder wrote, in every run. Turned red by a lock whose release or take orders
    /// nothing.
    #[test]
    fn a_lock_taken_after_its_holder_reads_what_the_holder_wrote() {
        message_passing_over_locks(true);
    }

    /// A change left to a lock's holder by a thread whose try found it held, and the holder's look
    /// for one after it lets go: a `SeqCst` fence between the change and the try where
    /// `leaver_fences`, and between the release and the look where `holder_fences`.
    fn change_left_to_a_holder(leaver_fences: bool, holder_fences: bool) {
        check(move || {
            let shared = Arc::new((AtomicU32::new(0), AtomicU32::new(0), RawLock::new()));
            let holder = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    shared.2.lock();
                    // SAFETY: taken above.
                    unsafe { shared.2.unlock() };
                    if holder_fences {
                        fence(Ordering::SeqCst);
                    }
                    if shared.0.load(Ordering::SeqCst) == 1 {
                        shared.1.store(1, Ordering::Relaxed);
                    }
                })
                .expect("a thread of the model")
            };
            shared.0.store(1, Ordering::SeqCst);
            if leaver_fences {
                fence(Ordering::SeqCst);
            }
            let free = shared.2.try_lock();
            if free {
                // SAFETY: taken above.
                unsafe { shared.2.unlock() };
            }
            holder.join();
            assert!(
                free || shared.1.load(Ordering::Relaxed) == 1,
                "a change left with nobody to make it"
            );
        });
    }

    /// A try that finds a lock held orders nothing, `SeqCst` as the change and its look are: the
    /// search reaches the run whose look misses the change.
    #[test]
    #[should_panic(expected = "a change left with nobody to make it")]
    fn a_holder_that_looks_with_no_fence_misses_a_change_left_to_it() {
        change_left_to_a_holder(true, false);
    }

    /// And the one whose try reads the hold already let go of, the holder's look before the
    /// change: the store of a `SeqCst` change orders no `Relaxed` read after it.
    #[test]
    #[should_panic(expected = "a change left with nobody to make it")]
    fn a_change_left_with_no_fence_before_the_try_is_made_by_nobody() {
        change_left_to_a_holder(false, true);
    }

    /// CONTROL of the two above: with a fence on each side one of the two sees the other, in
    /// every run.
    #[test]
    fn a_change_left_to_a_lock_s_holder_behind_fences_is_made_in_every_run() {
        change_left_to_a_holder(true, true);
    }

    /// A wake orders what its thread did before the thread it wakes, as a sleep that ends at its
    /// deadline does not: the data stored `Relaxed` before the wake is read in every run.
    #[test]
    fn a_wake_publishes_what_its_thread_wrote() {
        check(|| {
            let shared = Arc::new((AtomicU32::new(0), Parker::new()));
            let waker = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    shared.0.store(42, Ordering::Relaxed);
                    shared.1.unpark();
                })
                .expect("a thread of the model")
            };
            shared.1.park();
            assert_eq!(shared.0.load(Ordering::Relaxed), 42);
            waker.join();
        });
    }

    /// A join orders what its thread did, and a start what the starting thread did, `Relaxed` as
    /// each store is.
    #[test]
    fn a_start_and_a_join_order_what_was_written_before_them() {
        check(|| {
            let shared = Arc::new((AtomicU32::new(0), AtomicU32::new(0)));
            shared.0.store(1, Ordering::Relaxed);
            let thread = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    assert_eq!(shared.0.load(Ordering::Relaxed), 1);
                    shared.1.store(2, Ordering::Relaxed);
                })
                .expect("a thread of the model")
            };
            thread.join();
            assert_eq!(shared.1.load(Ordering::Relaxed), 2);
        });
    }

    /// The steps made before the first thread starts are no part of the search: each happens before
    /// every step of a thread started later, so however many they are the search makes the same runs,
    /// and no thread reads a store older than the last of them. Turned red by one of those steps that
    /// does not reach the memory (`Run::read_modify_write`, answered with no write).
    #[test]
    fn steps_before_the_first_thread_give_the_search_nothing_to_choose() {
        let runs_after = |steps: u32| {
            check_with(Search::default(), move || {
                let shared = Arc::new((AtomicU32::new(0), AtomicU32::new(0)));
                for step in 1..=steps {
                    shared.0.store(step - 1, Ordering::Relaxed);
                    fence(Ordering::SeqCst);
                    assert_eq!(shared.0.fetch_add(1, Ordering::AcqRel), step - 1);
                    assert_eq!(shared.0.load(Ordering::SeqCst), step);
                }
                let thread = {
                    let shared = Arc::clone(&shared);
                    spawn_fn(move || {
                        assert_eq!(shared.0.load(Ordering::Relaxed), steps);
                        shared.1.store(1, Ordering::Release);
                    })
                    .expect("a thread of the model")
                };
                assert_eq!(shared.0.load(Ordering::Relaxed), steps);
                let _ = shared.1.load(Ordering::Acquire);
                thread.join();
                assert_eq!(shared.1.load(Ordering::Relaxed), 1);
            })
        };
        let runs = runs_after(0);
        assert!(
            runs > 1,
            "CONTROL: the threads' own steps have orders: {runs}"
        );
        assert_eq!(runs_after(1_000), runs);
    }

    /// A `Relaxed` flag read by a thread that starts after its writer, searched within
    /// `preemptions`: with none of them the reader runs after the writer has ended.
    fn message_passing_within(preemptions: usize) {
        let search = Search {
            preemptions,
            ..Search::default()
        };
        check_with(search, || {
            let shared = Arc::new((AtomicU32::new(0), AtomicU32::new(0)));
            let writer = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    shared.0.store(42, Ordering::Relaxed);
                    shared.1.store(1, Ordering::Relaxed);
                })
                .expect("a thread of the model")
            };
            let reader = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    if shared.1.load(Ordering::Relaxed) == 1 {
                        assert_eq!(
                            shared.0.load(Ordering::Relaxed),
                            42,
                            "a stale read within the bound"
                        );
                    }
                })
                .expect("a thread of the model")
            };
            writer.join();
            reader.join();
        });
    }

    /// A stale read counts against the bound as a preemption does: a search of one reaches it
    /// with no switch of threads.
    #[test]
    #[should_panic(expected = "a stale read within the bound")]
    fn a_stale_read_is_reached_by_a_search_of_one_preemption() {
        message_passing_within(1);
    }

    /// CONTROL of the one above: a search of no preemption reads the latest store alone. Turned
    /// red by a stale read that counts for nothing.
    #[test]
    fn a_search_of_no_preemption_reads_no_stale_store() {
        message_passing_within(0);
    }

    /// The two ends of a thread's record letting go of it, the handle on the scenario's thread and
    /// the thread's end on a thread of the model, by `let_go`: each clears its bit of the word and
    /// the last gives the record back. The search fails a run in which it is given back twice, or
    /// not at all (the join returns with none given).
    fn two_ends_letting_go(let_go: fn(&Ends, u8)) {
        check(move || {
            let ends = Arc::new(Ends {
                holders: AtomicU8::new(HANDLE | THREAD),
                given: AtomicU32::new(0),
            });
            let thread = {
                let ends = Arc::clone(&ends);
                spawn_fn(move || let_go(&ends, THREAD)).expect("a thread of the model")
            };
            let_go(&ends, HANDLE);
            thread.join();
            assert_eq!(ends.given.load(Ordering::SeqCst), 1, "given back once");
        });
    }

    const HANDLE: u8 = 1;
    const THREAD: u8 = 2;

    /// A record's word of ends and the count of its give-backs.
    struct Ends {
        holders: AtomicU8,
        given: AtomicU32,
    }

    impl Ends {
        fn give_back(&self) {
            assert_eq!(
                self.given.fetch_add(1, Ordering::SeqCst),
                0,
                "given back twice"
            );
        }
    }

    /// The fault first: an end that clears its bit and then reads the word again to learn whether
    /// it was the last, so both ends letting go at once can read it empty and both give it back.
    #[test]
    #[should_panic(expected = "given back twice")]
    fn an_end_that_reads_the_word_again_gives_the_record_back_twice() {
        two_ends_letting_go(|ends, mine| {
            ends.holders.fetch_and(!mine, Ordering::AcqRel);
            if ends.holders.load(Ordering::Acquire) == 0 {
                ends.give_back();
            }
        });
    }

    /// CONTROL of the one above: an end that learns from what its own clear read, as a thread's
    /// record does (`wz_host_sync`'s `let_go`), is the last exactly once in every run.
    #[test]
    fn an_end_that_reads_what_its_clear_found_gives_the_record_back_once() {
        two_ends_letting_go(|ends, mine| {
            if ends.holders.fetch_and(!mine, Ordering::AcqRel) & !mine == 0 {
                ends.give_back();
            }
        });
    }

    /// The owner of a record in a scenario: the record first, so its give-back reaches the rest,
    /// the count of give-backs, and the parker the give-back wakes.
    #[repr(C)]
    struct Owner {
        record: ThreadRecord,
        given: AtomicU32,
        parker: Parker,
    }

    /// The give-back of an [`Owner`]'s record: no end holds the record, and it runs once.
    unsafe fn owner_given_back(record: NonNull<ThreadRecord>) {
        // SAFETY: the record is the first field of an `Owner` its scenario leaks.
        let owner = unsafe { record.cast::<Owner>().as_ref() };
        assert!(owner.record.is_free(), "given back while an end holds it");
        assert_eq!(
            owner.given.fetch_add(1, Ordering::SeqCst),
            0,
            "given back twice"
        );
        owner.parker.unpark();
    }

    /// A thread dropped unjoined as its body returns, under every schedule of the two: the
    /// handle's drop and the thread's end let go of the record at once, and the last of them gives
    /// it back, once, with no end holding it, whichever comes first. Turned red by a let-go that
    /// learns whether it was the last from a second read of the word, or one that runs the
    /// give-back while the other end holds the record.
    #[test]
    fn a_threads_two_ends_letting_go_at_once_give_its_record_back_once() {
        check(|| {
            // Leaked: the give-back's wake may still be returning when the scenario ends.
            let owner: &'static Owner = Box::leak(Box::new(Owner {
                record: ThreadRecord::new(),
                given: AtomicU32::new(0),
                parker: Parker::new(),
            }));
            // SAFETY: the record is free and leaked, so it outlives its give-back.
            let thread =
                unsafe { spawn_on(NonNull::from(&owner.record), Some(owner_given_back), || ()) }
                    .expect("a thread of the model");
            drop(thread);
            owner.parker.park();
            assert_eq!(owner.given.load(Ordering::SeqCst), 1);
        });
    }

    /// On a thread of no run each access is `core`'s.
    #[test]
    fn outside_a_run_an_atomic_is_cores() {
        let word = AtomicU32::new(5);
        assert_eq!(word.fetch_add(2, Ordering::Relaxed), 5);
        assert_eq!(
            word.compare_exchange(7, 9, Ordering::AcqRel, Ordering::Acquire),
            Ok(7)
        );
        assert_eq!(
            word.compare_exchange(7, 1, Ordering::AcqRel, Ordering::Acquire),
            Err(9)
        );
        word.store(3, Ordering::Release);
        assert_eq!(word.swap(4, Ordering::AcqRel), 3);
        assert_eq!(word.into_inner(), 4);
    }
}
