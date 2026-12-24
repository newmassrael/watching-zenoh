// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The thread a storage's periodic work runs on, for as long as its handle lives.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use wz_host_sync::std_thread::StdThread;
use wz_host_sync::{Condvar, Instant, Mutex, ThreadRole};

/// A thread that runs a storage's periodic work until the handle is dropped. The drop wakes the
/// thread from the sleep it is in and waits for it to end, so the work never runs past its handle.
pub(crate) struct Periodic {
    stop: Arc<Stop>,
    thread: Option<StdThread>,
}

/// The sleeps of a [`Periodic`] thread, which end early once its handle is dropped.
pub(crate) struct Sleeper {
    stop: Arc<Stop>,
}

#[derive(Default)]
struct Stop {
    stopped: Mutex<bool>,
    woken: Condvar,
}

impl Periodic {
    /// Run `work` on a thread of `role`. The work returns once a sleep reports the handle
    /// dropped, or earlier of its own accord.
    pub(crate) fn spawn(
        role: &ThreadRole,
        work: impl FnOnce(&Sleeper) + Send + 'static,
    ) -> io::Result<Self> {
        let stop = Arc::new(Stop::default());
        let sleeper = Sleeper {
            stop: Arc::clone(&stop),
        };
        let thread = role.spawn(move || work(&sleeper))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }

    /// Whether the work has returned.
    #[cfg(all(test, feature = "model"))]
    pub(crate) fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(StdThread::is_finished)
    }
}

impl Drop for Periodic {
    fn drop(&mut self) {
        *self.stop.stopped.lock() = true;
        self.stop.woken.notify_all();
        if let Some(thread) = self.thread.take() {
            // Work that drops its own handle cannot wait for itself to end.
            if !thread.is_current() {
                // A panic of the work has been reported by the thread itself.
                let _ = thread.join();
            }
        }
    }
}

impl Sleeper {
    /// Sleep `ms` milliseconds: `true` when they passed, `false` when the handle was dropped
    /// first, after which the work is to return.
    pub(crate) fn sleep(&self, ms: u64) -> bool {
        let length = Duration::from_millis(ms);
        let mut stopped = self.stop.stopped.lock();
        if Instant::now().checked_add(length).is_none() {
            // A sleep longer than the clock can name lasts until the handle is dropped.
            while !*stopped {
                stopped = self.stop.woken.wait(stopped);
            }
            return false;
        }
        let (_stopped, passed) = self
            .stop
            .woken
            .wait_timeout_while(stopped, length, |stopped| !*stopped);
        passed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turned red by a sleep that starts after the drop and does not see it.
    #[test]
    fn a_sleep_after_the_drop_ends_at_once() {
        let stop = Arc::new(Stop::default());
        *stop.stopped.lock() = true;
        let sleeper = Sleeper { stop };
        assert!(!sleeper.sleep(u64::MAX));
        assert!(!sleeper.sleep(0));
    }
}

/// The thread beside its handle, under every schedule of the two.
#[cfg(all(test, feature = "model"))]
mod searches {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use wz_host_sync::{model, monotonic_ns, sleep_ms};

    use super::*;

    static TEST: ThreadRole = ThreadRole::new("periodic");

    /// Turned red by a sleep that reports `false` for time that passed, or that ends before its
    /// time or past it.
    #[test]
    fn a_sleep_that_passes_reports_it() {
        model::check(|| {
            let slept = Arc::new(Mutex::new(None));
            let observed = Arc::clone(&slept);
            let periodic = Periodic::spawn(&TEST, move |sleeper| {
                let start = monotonic_ns();
                let passed = sleeper.sleep(20);
                *observed.lock() = Some((passed, monotonic_ns() - start));
            })
            .expect("the host starts a thread");
            sleep_ms(21);
            assert!(periodic.is_finished());
            assert_eq!(*slept.lock(), Some((true, 20_000_000)));
        });
    }

    /// Turned red by a drop that does not wake the sleep, which leaves the two waiting on each
    /// other, or that returns before the work has.
    #[test]
    fn dropping_the_handle_ends_a_sleep_and_waits_for_the_work() {
        model::check(|| {
            let woke = Arc::new(AtomicUsize::new(0));
            let observed = Arc::clone(&woke);
            let periodic = Periodic::spawn(&TEST, move |sleeper| {
                while sleeper.sleep(u64::MAX) {}
                observed.fetch_add(1, Ordering::SeqCst);
            })
            .expect("the host starts a thread");
            drop(periodic);
            assert_eq!(woke.load(Ordering::SeqCst), 1);
        });
    }

    /// Turned red by a drop on the work's own thread that waits for that thread to end, which
    /// never does.
    #[test]
    fn work_that_drops_its_own_handle_ends() {
        model::check(|| {
            let own: Arc<Mutex<Option<Periodic>>> = Arc::new(Mutex::new(None));
            let ended = Arc::new(AtomicBool::new(false));
            let (held, observed) = (Arc::clone(&own), Arc::clone(&ended));
            let periodic = Periodic::spawn(&TEST, move |sleeper| {
                while sleeper.sleep(10) {
                    let own = held.lock().take();
                    drop(own);
                }
                observed.store(true, Ordering::SeqCst);
            })
            .expect("the host starts a thread");
            *own.lock() = Some(periodic);
            sleep_ms(11);
            assert!(ended.load(Ordering::SeqCst));
        });
    }
}
