// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The atomics of the engine's words that threads read and write with no lock held: the target's,
//! and in a build with `model` the model checker's (`wz_host_sync::atomic`), so a test that runs the
//! engine's code on threads under the checker has each access of them searched under the memory
//! model's orders and not only the schedules of the threads. Outside a model's run those are
//! `core`'s.

#[cfg(not(feature = "model"))]
pub(crate) use core::sync::atomic::*;

#[cfg(feature = "model")]
pub(crate) use wz_host_sync::atomic::*;

/// The words of a form a core without their compare-and-swap builds too: one critical section for
/// each access there, the target's own atomics elsewhere.
pub(crate) mod portable {
    #[cfg(not(feature = "model"))]
    pub(crate) use portable_atomic::*;
    // The 64-bit word is the session core's, one critical section an access on a core with no
    // 64-bit atomic, where portable-atomic's is a sequence lock of a static table of them.
    #[cfg(not(feature = "model"))]
    pub(crate) use wz_session_core::atomic64::AtomicU64;

    #[cfg(feature = "model")]
    pub(crate) use wz_host_sync::atomic::*;
}
