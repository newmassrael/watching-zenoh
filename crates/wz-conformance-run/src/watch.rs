// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The watch over a run: it ends the run that is cancelled, or whose test system failed.
//!
//! The run of the test profile ends by its own rules only: its main component terminates, or its
//! guard is reached. An adapter that says no input will come lets the run's instant go straight
//! through its timers to the guard, on no clock, so that is how a run is stopped. What the run
//! writes past the instant it was stopped at is no conduct of anything, and
//! [`Seen::stopped_at`] says where to cut.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sce_rust_runtime::test::{Crossing, Instant, SystemAdapter};
use wz_conformance_lt::cancel::Cancel;

/// What the watch saw of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    now: Instant,
    stopped: bool,
}

impl Seen {
    /// The run's instant when the watch stopped it; none if it ended by its own rules.
    pub(crate) fn stopped_at(self) -> Option<Instant> {
        self.stopped.then_some(self.now)
    }
}

/// A system adapter that hands a run on to another until the run is to stop.
pub(crate) struct Watched {
    inner: Box<dyn SystemAdapter>,
    cancel: Cancel,
    /// Whether the test system failed.
    failed: Box<dyn Fn() -> bool + Send>,
    seen: Arc<Mutex<Seen>>,
}

impl Watched {
    pub(crate) fn over(
        inner: Box<dyn SystemAdapter>,
        cancel: Cancel,
        failed: Box<dyn Fn() -> bool + Send>,
    ) -> Self {
        Watched {
            inner,
            cancel,
            failed,
            seen: Arc::default(),
        }
    }

    /// What the watch sees: a handle that outlives the run, which owns the adapter.
    pub(crate) fn seen(&self) -> Arc<Mutex<Seen>> {
        Arc::clone(&self.seen)
    }

    fn lock(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SystemAdapter for Watched {
    fn send(&mut self, system_port: &str, crossing: &Crossing, now: Instant) {
        if !self.lock().stopped && !self.cancel.is_cancelled() {
            self.inner.send(system_port, crossing, now);
        }
    }

    fn next_input(&self) -> Option<Instant> {
        if self.lock().stopped {
            return None;
        }
        let next = self.inner.next_input();
        if self.cancel.is_cancelled() || (self.failed)() {
            self.lock().stopped = true;
            return None;
        }
        next
    }

    fn take_inputs_due(&mut self, now: Instant) -> Vec<(String, Crossing)> {
        {
            let mut seen = self.lock();
            if seen.stopped {
                return Vec::new();
            }
            seen.now = now;
        }
        self.inner.take_inputs_due(now)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// An adapter that always has an input due now, and counts what is asked of it.
    #[derive(Clone, Default)]
    struct Busy(Arc<Mutex<Vec<&'static str>>>);

    impl Busy {
        fn did(&self, what: &'static str) {
            self.0.lock().unwrap().push(what);
        }
    }

    fn octets() -> Crossing {
        Crossing::Octets {
            type_name: "Frame".to_string(),
            octets: vec![1],
        }
    }

    impl SystemAdapter for Busy {
        fn send(&mut self, _system_port: &str, _crossing: &Crossing, _now: Instant) {
            self.did("send");
        }

        fn next_input(&self) -> Option<Instant> {
            self.did("next");
            Some(8)
        }

        fn take_inputs_due(&mut self, _now: Instant) -> Vec<(String, Crossing)> {
            self.did("take");
            vec![("link".to_string(), octets())]
        }
    }

    /// Drive a watched run, stop it by `stop`, and ask for all three again.
    fn stopped_by(stop: impl FnOnce(&Cancel, &AtomicBool)) -> (Seen, Vec<&'static str>) {
        let (busy, cancel) = (Busy::default(), Cancel::default());
        let failed = Arc::new(AtomicBool::new(false));
        let failing = Arc::clone(&failed);
        let mut watched = Watched::over(
            Box::new(busy.clone()),
            cancel.clone(),
            Box::new(move || failing.load(Ordering::SeqCst)),
        );
        let seen = watched.seen();
        assert_eq!(watched.take_inputs_due(5).len(), 1);
        watched.send("link", &octets(), 5);
        assert_eq!(watched.next_input(), Some(8));
        assert_eq!(watched.take_inputs_due(8).len(), 1);
        assert_eq!(seen.lock().unwrap().stopped_at(), None);
        stop(&cancel, &failed);
        assert_eq!(watched.next_input(), None);
        assert_eq!(watched.next_input(), None);
        watched.send("link", &octets(), 90);
        assert!(watched.take_inputs_due(90).is_empty());
        let seen = *seen.lock().unwrap();
        let did = busy.0.lock().unwrap().clone();
        (seen, did)
    }

    #[test]
    fn a_stopped_run_is_told_nothing_will_come_and_reaches_the_adapter_no_more() {
        let by_cancel = stopped_by(|cancel, _| cancel.cancel());
        let by_failure = stopped_by(|_, failed| failed.store(true, Ordering::SeqCst));
        assert_eq!(by_cancel, by_failure);
        let (seen, did) = by_cancel;
        assert_eq!(seen.stopped_at(), Some(8));
        assert_eq!(did, ["take", "send", "next", "take", "next"]);
    }
}
