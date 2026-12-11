// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The atomics of the modules whose words threads read and write with no lock held: the target's
//! (`core`'s, or `portable-atomic`'s where the core has no compare-and-swap of a 32-bit word), and
//! in a build with `model` the model checker's (`wz_host_sync::atomic`), so a test that runs the
//! session's code on threads under the checker has each access of them searched under the memory
//! model's orders and not only the schedules of the threads. Outside a model's run those are
//! `core`'s.

#[cfg(not(feature = "model"))]
pub(crate) use core::sync::atomic::*;
#[cfg(all(not(feature = "model"), not(target_has_atomic = "32")))]
pub(crate) use portable_atomic::AtomicU32;

#[cfg(feature = "model")]
pub(crate) use wz_host_sync::atomic::*;
