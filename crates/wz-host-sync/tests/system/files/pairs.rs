// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The wait on a word of a POSIX host that has none of its own (`src/unix/pairs.rs`), on the pthreads
//! of whichever POSIX host runs the test: taken by its path, as no build of a host with a wait on an
//! address has it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use timespec::timespec_of;
use waits_on_pairs::{wait, wait_for, wake_one};
use wz_host_sync::monotonic_ns;
use wz_host_test_support::stall::lasted_at_least;

#[path = "../../../src/unix/timespec.rs"]
mod timespec;
#[path = "../../../src/unix/pairs.rs"]
mod waits_on_pairs;

/// A word that no longer reads the value is not waited on, and one another thread changes and wakes
/// ends the wait: two threads hand one word to and fro, each asleep on it until the other's turn ends,
/// with no deadline. Turned red, as a hang, by a wait that does not read the word under the pair's
/// lock, or a wake that misses a thread asleep on the pair.
#[test]
fn a_word_sleeps_on_its_pair_until_it_changes_and_is_woken() {
    const TURNS: u32 = 100;
    let word = &AtomicU32::new(0);
    wait(word, 1, None);
    let take_turns = move |first: u32| {
        for turn in (first..TURNS).step_by(2) {
            loop {
                let now = word.load(Ordering::SeqCst);
                if now == turn {
                    break;
                }
                wait(word, now, None);
            }
            word.store(turn + 1, Ordering::SeqCst);
            wake_one(word);
        }
    };
    std::thread::scope(|threads| {
        threads.spawn(move || take_turns(1));
        take_turns(0);
    });
    assert_eq!(word.load(Ordering::SeqCst), TURNS, "every turn was taken");
}

/// A wait on a word nothing changes ends at its deadline, here one long past. Turned red, as a hang,
/// by a wait that drops its deadline.
#[test]
fn a_wait_on_a_pair_ends_at_its_deadline() {
    wait(&AtomicU32::new(0), 0, Some(1));
}

/// A wait for an interval on a word nothing changes says its time ran out only once it did. Turned
/// red, as a hang, by a wait that never says so, and by one that says so too soon.
#[test]
fn a_wait_on_a_pair_for_an_interval_says_its_time_ran_out_once_it_did() {
    let word = AtomicU32::new(0);
    lasted_at_least("a wait on a pair", Duration::from_millis(1), || {
        while !wait_for(&word, 0, 1_000_000) {}
    });
}
