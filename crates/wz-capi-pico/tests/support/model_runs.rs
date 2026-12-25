// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the tests of `it` whose subject is the order of threads share: the search their scenarios
//! run under (`wz_host_sync::model`), a wait on its clock, and a handle one thread of a run lends
//! another.

use wz_host_sync::model::{Sampled, Search, RUNS, STUCK};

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

/// The most of the model's time a thread of a run waits for what another brings about, in
/// milliseconds: a run that never brings it about ends at the same point in every schedule.
pub(crate) const WAIT_MS: u64 = 10_000;

/// Wait on the model's clock until `done`, a millisecond of it at a time, at most [`WAIT_MS`]:
/// whether it came.
pub(crate) fn came(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..WAIT_MS {
        if done() {
            return true;
        }
        wz_host_sync::sleep_ms(1);
    }
    done()
}

/// Wait until `done` ([`came`]), which fails the run where it does not come.
pub(crate) fn until(what: &str, done: impl FnMut() -> bool) {
    assert!(came(done), "{what}, {WAIT_MS} ms of the model's clock on");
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
