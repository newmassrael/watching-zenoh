// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Witnesses: counts that rise as a node works, readable from any thread.
//!
//! The router counted with `Cell<usize>`, which is right while one task drives every face and wrong
//! the moment two do: a `Cell` is not `Sync`, so the forwarder that holds one cannot be shared, and
//! `x.set(x.get() + 1)` from two threads loses an increment (read, read, write, write). The counters
//! are the first thing the data path writes that cannot live under a read lock, so each is its own
//! atomic (`docs/router-task-per-face.md`, phase 1). The route memo's count of what it computed and
//! the serialization codec's count of the values its quota refused are the same kind of witness and
//! use the same type, which is why it lives here, below both, and the router names it from here.
//!
//! `Relaxed` throughout, and that is the whole of the memory-ordering argument: a counter publishes
//! nothing. No other data is made visible by reading it, no decision is taken on its value that
//! another memory location has to agree with, and it is read for reporting and for a test that
//! waits for it to reach a number. What it must keep is that no increment is lost, which every
//! atomic read-modify-write does at any ordering.

use core::sync::atomic::Ordering;

// The core's atomic word where the target reads, modifies and writes one in a step, and
// portable-atomic's where it cannot (`thumbv6m` loads and stores only), each of whose accesses is
// one critical section, as `runtime_cell::AtomicWord` is such a core's 64-bit word. Every count
// here is an add, a maximum or an update, none of which that core has as one instruction.
#[cfg(not(target_has_atomic = "ptr"))]
use crate::atomic_update::TryUpdate;
#[cfg(all(target_has_atomic = "ptr", not(feature = "model")))]
use core::sync::atomic::AtomicUsize;
// The word the model checker searches the accesses of.
#[cfg(feature = "model")]
use crate::atomic::AtomicUsize;
#[cfg(not(target_has_atomic = "ptr"))]
use portable_atomic::AtomicUsize;

/// A count that rises, shared between threads without a lock.
#[derive(Debug, Default)]
pub struct Counter(AtomicUsize);

impl Counter {
    /// A counter at zero.
    pub const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    /// The count now.
    pub fn get(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    /// One more.
    pub fn bump(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    /// `n` more.
    pub fn add(&self, n: usize) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }

    /// At least `n`: a peak, which is the one reading that is not a sum.
    pub fn raise_to(&self, n: usize) {
        self.0.fetch_max(n, Ordering::Relaxed);
    }
}

/// A count that rises and falls: what is held now, as opposed to what has happened. Shared between
/// threads without a lock, with the same `Relaxed` argument as [`Counter`].
///
/// What a gauge keeps is that every addition and every subtraction lands, so that a gauge that has
/// been added to and subtracted from the same amounts reads where it started. It does not keep two
/// gauges consistent with each other, and a reader that reads two sees them at two instants; the
/// router's held messages and held bytes are read for a report and for a gate that is asserted again
/// by every message that finds its budget reached, so a stale read costs one message.
// Held by the router's egress queues alone.
#[derive(Debug, Default)]
pub struct Gauge(AtomicUsize);

impl Gauge {
    /// A gauge at zero.
    pub const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    /// The value now.
    pub fn get(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    /// `n` more; the value it has now.
    pub fn add(&self, n: usize) -> usize {
        self.0.fetch_add(n, Ordering::Relaxed).saturating_add(n)
    }

    /// `n` fewer; the value it has now. A gauge is never taken below what was put in, so going
    /// under zero is a bug in the caller and is stopped at zero in a release build.
    pub fn sub(&self, n: usize) -> usize {
        let (Ok(was) | Err(was)) =
            self.0
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                    debug_assert!(value >= n, "a gauge went below what was put in");
                    Some(value.saturating_sub(n))
                });
        was.saturating_sub(n)
    }
}

#[cfg(test)]
mod tests {
    use super::{Counter, Gauge};

    /// A gauge added to and subtracted from in equal measure reads where it started, and each call
    /// answers the value it left.
    #[test]
    fn a_gauge_added_and_subtracted_alike_reads_where_it_started() {
        let gauge = Gauge::new();
        assert_eq!(gauge.add(7), 7);
        assert_eq!(gauge.add(3), 10);
        assert_eq!(gauge.sub(3), 7);
        assert_eq!(gauge.add(2), 9);
        assert_eq!(gauge.sub(4), 5);
        assert_eq!(gauge.get(), 5);
    }

    /// The three ways a counter rises, each from a known count.
    #[test]
    fn a_counter_rises_by_one_by_n_and_to_a_peak_and_never_falls() {
        let counter = Counter::new();
        assert_eq!(counter.get(), 0);
        counter.bump();
        counter.bump();
        counter.add(5);
        assert_eq!(counter.get(), 7);
        counter.raise_to(3);
        assert_eq!(counter.get(), 7, "a peak below the count does not lower it");
        counter.raise_to(11);
        assert_eq!(counter.get(), 11);
    }

    /// Two threads at one witness, in every schedule and every store each step may read that the
    /// model checker searches.
    #[cfg(feature = "model")]
    mod schedules {
        use super::{Counter, Gauge};
        use wz_host_sync::model::{check, scope};

        /// What a `Cell` could not do: two threads counting at once lose no count. Turned red by a
        /// count read and written back in two steps.
        #[test]
        fn two_threads_counting_lose_nothing() {
            check(|| {
                let counter = Counter::new();
                let count = || {
                    counter.bump();
                    counter.add(2);
                };
                scope(|threads| {
                    threads.spawn(count);
                    count();
                });
                assert_eq!(counter.get(), 6);
            });
        }

        /// A peak two threads raise is the greatest either offered. Turned red by a peak compared
        /// and written in two steps.
        #[test]
        fn a_peak_two_threads_raise_is_the_greatest_offered() {
            check(|| {
                let counter = Counter::new();
                scope(|threads| {
                    threads.spawn(|| {
                        counter.raise_to(1);
                        counter.raise_to(4);
                    });
                    counter.raise_to(2);
                    counter.raise_to(3);
                });
                assert_eq!(counter.get(), 4);
            });
        }

        /// A gauge two threads add to and take from alike returns to where it started. Turned red
        /// by a subtraction whose read and write another thread's falls between.
        #[test]
        fn a_gauge_two_threads_move_alike_returns_to_where_it_started() {
            check(|| {
                let gauge = Gauge::new();
                gauge.add(7);
                let hold_and_let_go = || {
                    gauge.add(3);
                    gauge.sub(3);
                };
                scope(|threads| {
                    threads.spawn(hold_and_let_go);
                    hold_and_let_go();
                });
                assert_eq!(gauge.get(), 7);
            });
        }
    }
}
