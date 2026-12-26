// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a test sets for a point of the engine to run once ([`OnceCall`]).

use core::sync::atomic::{AtomicBool, Ordering};

/// A call a test sets for one point of the engine, which the first thread to reach that point takes
/// and runs with nothing held for it.
///
/// The call lies behind the engine's own kind of lock, which a schedule search sees
/// (`wz_host_sync::model`): on a lock of the host's, a thread the search holds back while it has the
/// lock leaves another asleep where the search cannot wake it. What a test reads of an engine lies
/// behind the same kind (`Takes`, `LockSites`). A point whose call was not set takes
/// no lock, so it adds nothing to the locks a test counts or to the points a search passes: the flag
/// is one of `core`'s, on which no thread waits.
pub(crate) struct OnceCall<F> {
    set: AtomicBool,
    call: wz_host_sync::Mutex<Option<F>>,
}

impl<F> Default for OnceCall<F> {
    fn default() -> Self {
        Self {
            set: AtomicBool::new(false),
            call: wz_host_sync::Mutex::new(None),
        }
    }
}

impl<F> OnceCall<F> {
    /// Have the next thread at the point run `call`.
    pub(crate) fn set(&self, call: F) {
        *self.call.lock() = Some(call);
        self.set.store(true, Ordering::Release);
    }

    /// Whether a call is set and no thread took it yet.
    pub(crate) fn is_set(&self) -> bool {
        self.set.load(Ordering::Acquire)
    }

    /// The call set, for the caller to run; `None` where none is or another thread took it.
    pub(crate) fn take(&self) -> Option<F> {
        if !self.set.swap(false, Ordering::AcqRel) {
            return None;
        }
        self.call.lock().take()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::boxed::Box;
    use std::sync::Arc;

    /// A call is taken once, and it runs with its lock let go of: one that sets the next call does
    /// not wait for itself. Turned red by a take that keeps the lock while the call runs.
    #[test]
    fn a_call_is_taken_once_and_may_set_the_next() {
        let point: Arc<OnceCall<Box<dyn FnOnce() + Send>>> = Arc::default();
        assert!(!point.is_set());
        assert!(point.take().is_none(), "nothing was set");
        let again = Arc::clone(&point);
        point.set(Box::new(move || again.set(Box::new(|| ()))));
        assert!(point.is_set());
        if let Some(call) = point.take() {
            call();
        }
        assert!(point.take().is_some(), "the call set the next");
        assert!(point.take().is_none(), "taken once");
    }
}

/// What the checker searches of a point two threads reach (`wz_host_sync::model`).
#[cfg(all(test, feature = "threads", feature = "model"))]
mod searches {
    extern crate std;

    use super::*;
    use std::boxed::Box;
    use std::sync::Arc;
    use wz_host_sync::atomic::AtomicUsize;

    /// In every schedule of two threads at one point one of them runs its call and both go on,
    /// wherever in the call the search changes threads. Turned red by a host's lock held over the
    /// call: the thread held back keeps the other asleep, and the run never ends.
    #[test]
    fn two_threads_at_a_point_run_its_call_once_and_go_on() {
        wz_host_sync::model::check(|| {
            let ran = Arc::new(AtomicUsize::new(0));
            let point: Arc<OnceCall<Box<dyn FnOnce() + Send>>> = Arc::default();
            let counts = Arc::clone(&ran);
            point.set(Box::new(move || {
                counts.fetch_add(1, Ordering::SeqCst);
            }));
            let reach = |point: Arc<OnceCall<Box<dyn FnOnce() + Send>>>| {
                move || {
                    if let Some(call) = point.take() {
                        call();
                    }
                }
            };
            let beside =
                wz_host_sync::spawn_fn(reach(Arc::clone(&point))).expect("the run starts a thread");
            reach(Arc::clone(&point))();
            beside.join();
            assert_eq!(ran.load(Ordering::SeqCst), 1, "the call ran once");
        });
    }
}
