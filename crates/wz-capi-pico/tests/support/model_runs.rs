// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the tests of `it` whose subject is the order of threads share: the search their scenarios
//! run under (`wz_host_sync::model`), a wait for what another thread does, and a handle one thread
//! of a run lends another. Each file uses the part of it its scenarios need.
#![allow(dead_code)]

use std::time::Duration;

use wz_host_sync::model::{Sampled, Search, RUNS, STUCK};
use wz_host_sync::{Condvar, Mutex};

/// Every schedule that switches away from a thread that could go on at most once, then runs drawn
/// by PCT's priorities for the faults that need more orderings than one, from one seed, so each run
/// is the same on every host.
pub(crate) const SEARCH: Search = Search {
    preemptions: 1,
    runs: RUNS,
    stuck: STUCK,
    bounded: true,
    sampled: Some(Sampled {
        seed: 0x17_5eed,
        runs: 100,
        depth: 3,
    }),
};

/// The most of the model's time a thread of a run waits for what another brings about: a run that
/// never brings it about ends at the same point in every schedule.
const LONGEST: Duration = Duration::from_secs(10);

/// What one thread of a run says once and others wait for. A wait sleeps until it is said: one that
/// looked again and again would offer the search a choice at each look.
#[derive(Default)]
pub(crate) struct Said {
    said: Mutex<bool>,
    changed: Condvar,
}

impl Said {
    /// Say it, to each thread that waits now or later.
    pub(crate) fn say(&self) {
        *self.said.lock() = true;
        self.changed.notify_all();
    }

    /// Wait until it is said, at most [`LONGEST`]: whether it was.
    pub(crate) fn heard(&self) -> bool {
        let said = self.said.lock();
        let (_said, late) = self
            .changed
            .wait_timeout_while(said, LONGEST, |said| !*said);
        !late
    }
}

/// An object of the library's that one thread of a run lends another, as a C program hands its
/// address on.
pub(crate) struct Lent<T>(*mut T);

impl<T> Clone for Lent<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Lent<T> {}

// SAFETY: the address alone crosses; what is done with the object is its borrower's to answer for
// ([`Lent::get`]).
unsafe impl<T> Send for Lent<T> {}

impl<T> Lent<T> {
    pub(crate) fn new(object: &mut T) -> Self {
        Self(core::ptr::from_mut(object))
    }

    /// The object, on whichever thread asks.
    ///
    /// # Safety
    /// The object outlives every borrow of it, and is lent only to doors that take it from any
    /// thread.
    pub(crate) unsafe fn get<'a>(self) -> &'a mut T {
        // SAFETY: the caller's.
        unsafe { &mut *self.0 }
    }
}
