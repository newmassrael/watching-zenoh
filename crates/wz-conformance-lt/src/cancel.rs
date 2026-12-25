// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cancel of one run, given from any thread.
//!
//! A run waits on its caller's clock, which need not move, and in calls the host may never
//! return from. So a cancel is no deadline that is polled: it wakes what waits. Whatever may
//! block registers how it is woken ([`Cancel::on_cancel`]), and [`Cancel::cancel`] wakes each
//! of them before it returns.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// The cancel of one run: a handle, every clone of which is the same cancel.
#[derive(Clone, Default)]
pub struct Cancel {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    cancelled: Condvar,
}

#[derive(Default)]
struct State {
    cancelled: bool,
    next_key: u64,
    wakes: BTreeMap<u64, Box<dyn Fn() + Send>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Cancel {
    /// Cancel the run: everything that waits on it is woken when this returns. Any call after
    /// the first changes nothing.
    pub fn cancel(&self) {
        let wakes = {
            let mut state = self.shared.lock();
            state.cancelled = true;
            std::mem::take(&mut state.wakes)
        };
        self.shared.cancelled.notify_all();
        for wake in wakes.into_values() {
            wake();
        }
    }

    /// Whether the run is cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.shared.lock().cancelled
    }

    /// Wait `time` on the host's clock, or until the run is cancelled; whether it is.
    pub fn wait(&self, time: Duration) -> bool {
        let state = self.shared.lock();
        let (state, _) = self
            .shared
            .cancelled
            .wait_timeout_while(state, time, |state| !state.cancelled)
            .unwrap_or_else(PoisonError::into_inner);
        state.cancelled
    }

    /// Have `wake` called once when the run is cancelled, on the thread that cancels it, for as
    /// long as the returned [`Wake`] lives; at once if the run is cancelled already.
    pub fn on_cancel(&self, wake: impl Fn() + Send + 'static) -> Wake {
        let mut state = self.shared.lock();
        if state.cancelled {
            drop(state);
            wake();
            return Wake { held: None };
        }
        let key = state.next_key;
        state.next_key += 1;
        state.wakes.insert(key, Box::new(wake));
        Wake {
            held: Some((Arc::clone(&self.shared), key)),
        }
    }
}

impl fmt::Debug for Cancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cancel")
            .field("cancelled", &self.is_cancelled())
            .finish_non_exhaustive()
    }
}

/// What is woken by a cancel, for as long as it is held.
#[must_use = "a wake that is dropped is not called"]
pub struct Wake {
    held: Option<(Arc<Shared>, u64)>,
}

impl Drop for Wake {
    fn drop(&mut self) {
        if let Some((shared, key)) = self.held.take() {
            shared.lock().wakes.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::*;

    /// A count, and a wake that adds one to it.
    fn counted() -> (Arc<AtomicUsize>, impl Fn() + Send + 'static) {
        let count = Arc::new(AtomicUsize::new(0));
        let counting = Arc::clone(&count);
        (count, move || {
            counting.fetch_add(1, Ordering::SeqCst);
        })
    }

    #[test]
    fn a_cancel_wakes_each_held_wake_once_and_no_dropped_one() {
        let cancel = Cancel::default();
        let (first, wake_first) = counted();
        let (second, wake_second) = counted();
        let (dropped, wake_dropped) = counted();
        let _first = cancel.on_cancel(wake_first);
        let _second = cancel.on_cancel(wake_second);
        drop(cancel.on_cancel(wake_dropped));
        assert!(!cancel.is_cancelled());
        cancel.clone().cancel();
        cancel.cancel();
        assert!(cancel.is_cancelled());
        assert_eq!(first.load(Ordering::SeqCst), 1);
        assert_eq!(second.load(Ordering::SeqCst), 1);
        assert_eq!(dropped.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_wake_registered_on_a_cancelled_run_is_called_at_once() {
        let cancel = Cancel::default();
        cancel.cancel();
        let (count, wake) = counted();
        let _wake = cancel.on_cancel(wake);
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    /// Without the wake the wait would outlast the test.
    #[test]
    fn a_wait_ends_by_the_cancel_and_not_by_its_time() {
        let cancel = Cancel::default();
        let waiting = {
            let cancel = cancel.clone();
            thread::spawn(move || cancel.wait(Duration::from_secs(86_400)))
        };
        cancel.cancel();
        assert!(waiting.join().expect("the waiter"));
        assert!(!Cancel::default().wait(Duration::ZERO));
    }
}
