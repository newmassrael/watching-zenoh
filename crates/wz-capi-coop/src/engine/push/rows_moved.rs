// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The count a run of Pushes stands on (`repeats`) in a build whose reads take the session's lock
//! to begin a call: the session's tables move it as a subscriber's row is written and before it
//! goes. A read team's build counts the same changes in the lists it reads those rows from
//! (`published`).

use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_session_core::session_tables::RowsPublished;

/// The count the session's tables move before a subscriber's row goes and after one is written,
/// and as their key gate is replaced, each with the session held.
pub(crate) struct RowsMoved(AtomicUsize);

impl RowsMoved {
    pub(in crate::engine) const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    /// The count, read with or without the session held.
    #[inline]
    pub(in crate::engine) fn now(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }

    /// The handle the tables move the count by, which names it where it stays.
    pub(in crate::engine) fn told(&self) -> MovedTo {
        MovedTo(Some(NonNull::from(self)))
    }
}

/// Where the session's tables tell that their subscribers' rows moved: `None`, which tells no one,
/// until the engine names its count.
#[derive(Default)]
pub(crate) struct MovedTo(Option<NonNull<RowsMoved>>);

// SAFETY: it names a count that is `Sync`, a field of the engine that outlives the tables told.
unsafe impl Send for MovedTo {}
// SAFETY: as `Send`; a shared handle tells nothing, as telling takes it mutably.
unsafe impl Sync for MovedTo {}

impl MovedTo {
    fn moved(&self) {
        if let Some(count) = self.0 {
            // SAFETY: the count is a field of the engine whose tables hold this handle, declared
            // after the engine's state so it outlives the tables (`Session::rows_moved`).
            unsafe { count.as_ref() }.0.fetch_add(1, Ordering::SeqCst);
        }
    }
}

// SAFETY: all zero bytes and `Default` are `None`, which tells no one.
unsafe impl<Row> RowsPublished<Row> for MovedTo {
    const TOLD: bool = true;

    fn written(&mut self, _: usize, _: NonNull<Row>) {
        self.moved();
    }

    fn withdrawn(&mut self, _: usize) {
        self.moved();
    }

    fn gated(&mut self, _: bool) {
        self.moved();
    }
}
