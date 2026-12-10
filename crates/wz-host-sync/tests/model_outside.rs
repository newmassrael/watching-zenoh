// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The model checker's guard against a thread of a run that waits on what the model does not see
//! (`wz_host_sync::model`): a lock, a sleep or a socket of the host's would leave the thread whose
//! turn it is running for ever, and the search hanging on it, were the run not failed once that
//! thread has reached no point of the model for a span of the host's time. That span is the
//! subject, so this file waits on the host's clock, apart from the models that read only the
//! model's (`model_locks.rs`).
//!
//! A build of one thread starts no thread, so it holds none of this.

#![cfg(not(feature = "one-thread"))]

mod models {
    use std::time::Duration;

    use wz_host_sync::model;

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
}
