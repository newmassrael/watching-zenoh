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
//! A build of one thread starts no thread, so it holds none of this.

#![cfg(not(feature = "one-thread"))]

mod models {
    use std::sync::Arc;
    use std::time::Duration;

    use wz_host_sync::atomic::{AtomicU32, Ordering};
    use wz_host_sync::{model, spawn_fn};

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
