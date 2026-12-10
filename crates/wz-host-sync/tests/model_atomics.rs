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

mod models {
    use std::sync::atomic::AtomicBool as Seen;
    use std::sync::Arc;

    use wz_host_sync::atomic::{fence, AtomicU32, Ordering};
    use wz_host_sync::model::check;
    use wz_host_sync::spawn_fn;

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
