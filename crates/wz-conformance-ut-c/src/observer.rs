// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the implementation's callbacks observe, held until the upper tester's thread indicates it.
//!
//! A callback runs on a thread of the implementation's and the executor on its own: a callback only
//! stamps what it saw by the upper tester's monotonic clock and puts it in a queue of a fixed size,
//! and the executor's thread empties the queue. A full queue counts what it could not hold, which
//! the upper tester sends as `observations-lost`, so no observation is gone without being counted.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use wz_conformance_ut::executor::Observation;

/// The queue of observations and the upper tester's clock.
#[derive(Debug)]
pub struct Observer<E> {
    epoch: Instant,
    held: Mutex<Held<E>>,
}

#[derive(Debug)]
struct Held<E> {
    queue: VecDeque<(u64, Observation<E>)>,
    capacity: usize,
    lost: u64,
}

/// What the queue held since it was last emptied.
#[derive(Debug)]
pub struct Drained<E> {
    /// The observations, each with the instant it was made, the oldest first.
    pub observations: Vec<(u64, Observation<E>)>,
    /// The observations the queue could not hold.
    pub lost: u64,
}

impl<E> Observer<E> {
    /// An empty queue of `capacity` observations, its clock started now.
    pub fn new(capacity: usize) -> Self {
        Observer {
            epoch: Instant::now(),
            held: Mutex::new(Held {
                queue: VecDeque::with_capacity(capacity),
                capacity,
                lost: 0,
            }),
        }
    }

    /// The upper tester's monotonic clock, in nanoseconds since the observer was made.
    pub fn now_ns(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }

    /// Waits until [`Self::now_ns`] reads `instant` or later.
    pub fn wait_until_ns(&self, instant: u64) {
        let now = self.now_ns();
        if instant > now {
            std::thread::sleep(Duration::from_nanos(instant - now));
        }
    }

    /// Holds `observation`, stamped now; false, and counted lost, when the queue is full. What it
    /// was not kept is the caller's still: an entity in it is the program's to release.
    pub fn observe(&self, observation: Observation<E>) -> bool {
        let at_ns = self.now_ns();
        let mut held = self.held();
        if held.queue.len() >= held.capacity {
            held.lost = held.lost.saturating_add(1);
            return false;
        }
        held.queue.push_back((at_ns, observation));
        true
    }

    /// Counts an observation that could not be made into one the protocol carries.
    pub fn lose(&self) {
        let mut held = self.held();
        held.lost = held.lost.saturating_add(1);
    }

    /// Empties the queue and the count of what it lost.
    pub fn drain(&self) -> Drained<E> {
        let mut held = self.held();
        Drained {
            observations: held.queue.drain(..).collect(),
            lost: std::mem::take(&mut held.lost),
        }
    }

    // A callback that panicked while it held the lock left the queue whole: each change of it is
    // one call that cannot panic halfway.
    fn held(&self) -> MutexGuard<'_, Held<E>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(get: u64) -> Observation<()> {
        Observation::ReplyEnd { get }
    }

    #[test]
    fn a_full_queue_hands_back_and_counts_what_it_cannot_hold() {
        let observer = Observer::new(2);
        assert!(observer.observe(end(1)));
        assert!(observer.observe(end(2)));
        assert!(!observer.observe(end(3)));
        observer.lose();
        let drained = observer.drain();
        let gets: Vec<u64> = drained
            .observations
            .iter()
            .map(|(_, observation)| match observation {
                Observation::ReplyEnd { get } => *get,
                other => panic!("not a reply end: {other:?}"),
            })
            .collect();
        assert_eq!(gets, [1, 2]);
        assert_eq!(drained.lost, 2);
        assert!(drained.observations[0].0 <= drained.observations[1].0);
    }

    #[test]
    fn a_drained_queue_holds_again_and_its_count_starts_again() {
        let observer = Observer::new(1);
        assert!(observer.observe(end(1)));
        assert!(!observer.observe(end(2)));
        assert_eq!(observer.drain().lost, 1);
        assert!(observer.observe(end(3)));
        let drained = observer.drain();
        assert_eq!((drained.observations.len(), drained.lost), (1, 0));
    }

    #[test]
    fn the_clock_waits_until_the_instant_asked() {
        let observer: Observer<()> = Observer::new(0);
        let due = observer.now_ns() + 1_000_000;
        observer.wait_until_ns(due);
        assert!(observer.now_ns() >= due);
    }
}
