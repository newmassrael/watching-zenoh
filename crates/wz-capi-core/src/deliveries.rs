// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The deliveries of one session of this engine on the threads that make them
//! ([`wz_capi_port::EngineDeliveries`]).
//!
//! Its callbacks run on the session's drive thread, on the threads of its runtime and on a
//! program's thread that drains the local plane, so what a thread delivers for is the thread's to
//! know: each thread keeps the sessions it is delivering for, innermost last, and each callback the
//! session mints enters its session's mark around the call. A callback that reaches another
//! session's callback from inside it delivers for both until the inner call returns.

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_port::EngineDeliveries;

/// The mark of one session's deliveries: copied into every callback the session mints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Deliveries(usize);

/// The mark the next session is given: no two sessions of the process share one.
static NEXT_MARK: AtomicUsize = AtomicUsize::new(1);

thread_local! {
    /// The marks of the sessions this thread is delivering for, innermost last.
    static DELIVERING: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

impl Deliveries {
    /// The mark of a session made now.
    pub(crate) fn new() -> Self {
        Self(NEXT_MARK.fetch_add(1, Ordering::Relaxed))
    }

    /// Run `f`, a callback of the session, as a delivery of it on this thread.
    pub(crate) fn within<R>(self, f: impl FnOnce() -> R) -> R {
        DELIVERING.with(|marks| marks.borrow_mut().push(self.0));
        let _delivering = Delivering(self.0);
        f()
    }
}

/// A delivery of the session of its mark, ended as it drops, so a callback that unwinds ends it
/// too.
struct Delivering(usize);

impl Drop for Delivering {
    fn drop(&mut self) {
        DELIVERING.with(|marks| {
            let mut marks = marks.borrow_mut();
            if let Some(at) = marks.iter().rposition(|mark| *mark == self.0) {
                marks.remove(at);
            }
        });
    }
}

impl EngineDeliveries for Deliveries {
    fn delivers_here(&self) -> bool {
        DELIVERING.with(|marks| marks.borrow().contains(&self.0))
    }
}
