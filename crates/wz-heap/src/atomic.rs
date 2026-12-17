// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The atomics of the words threads read and write with no lock held (`chunks::SharedChunks`):
//! `core`'s, and in a build with `model` the model checker's (`wz_host_sync::atomic`), so a test
//! that runs them on threads under the checker has each access searched under the memory model's
//! orders. Outside a model's run those are `core`'s. A word is named where the target swaps it.

#[cfg(all(not(feature = "model"), target_has_atomic = "64"))]
pub(crate) use core::sync::atomic::AtomicU64;
#[cfg(not(feature = "model"))]
pub(crate) use core::sync::atomic::Ordering;
#[cfg(all(not(feature = "model"), target_has_atomic = "32"))]
pub(crate) use core::sync::atomic::{AtomicU16, AtomicU32, AtomicU8};

#[cfg(all(feature = "model", target_has_atomic = "64"))]
pub(crate) use wz_host_sync::atomic::AtomicU64;
#[cfg(feature = "model")]
pub(crate) use wz_host_sync::atomic::Ordering;
#[cfg(all(feature = "model", target_has_atomic = "32"))]
pub(crate) use wz_host_sync::atomic::{AtomicU16, AtomicU32, AtomicU8};
