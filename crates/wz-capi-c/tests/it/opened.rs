// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session a test opened, dropped when the test ends however it ends.
//!
//! Every file of `files/` runs in this one process, so every session one of them leaves open
//! holds what the process has a bound of, its read task's threads among them (the host's pool of
//! threads, `HOST_THREADS`); a test that fails before its own close used to leave its sessions
//! open, and enough of them refused the opens of the tests after it. An `Opened` owns the session
//! from its open on and drops it in its own drop, which the unwinding of a failed test runs too.

use core::ops::{Deref, DerefMut};

use wz_capi_c::abi::{z_moved_session_t, z_owned_session_t};
use wz_capi_c::session::z_session_drop;

/// The session `z_open` wrote, dropped (closed and released) when this is. A test reaches the
/// session itself through it, as `&z_owned_session_t` and `&mut z_owned_session_t`.
pub(crate) struct Opened(z_owned_session_t);

impl Opened {
    /// Owns `session`, the one an open wrote: a live session, or the gravestone an open that
    /// failed leaves, whose drop does nothing.
    pub(crate) fn new(session: z_owned_session_t) -> Self {
        Self(session)
    }
}

impl Deref for Opened {
    type Target = z_owned_session_t;

    fn deref(&self) -> &z_owned_session_t {
        &self.0
    }
}

impl DerefMut for Opened {
    fn deref_mut(&mut self) -> &mut z_owned_session_t {
        &mut self.0
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: the session an open wrote, owned here; a drop leaves the gravestone, and a drop
        // of a gravestone does nothing, so a test that dropped it through the door already is
        // dropped once.
        unsafe {
            z_session_drop((&mut self.0 as *mut z_owned_session_t).cast::<z_moved_session_t>())
        };
    }
}
