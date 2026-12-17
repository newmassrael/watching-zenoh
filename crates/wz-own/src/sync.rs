// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The atomics and fences every count and claim of the kernel is made of, named in this one module: `core`'s,
//! the polyfill's on a target without the native operation, and loom's in a test build with
//! `--cfg loom`, so a search of the interleavings reads every access the kernel makes.

#[cfg(all(test, loom))]
pub(crate) use loom::sync::atomic::{fence, AtomicBool, AtomicUsize, Ordering};

#[cfg(all(not(all(test, loom)), target_has_atomic = "8"))]
pub(crate) use core::sync::atomic::{AtomicBool, Ordering};
#[cfg(all(not(all(test, loom)), not(target_has_atomic = "8")))]
pub(crate) use portable_atomic::{AtomicBool, Ordering};

#[cfg(all(not(all(test, loom)), target_has_atomic = "ptr"))]
pub(crate) use core::sync::atomic::{fence, AtomicUsize};
#[cfg(all(not(all(test, loom)), not(target_has_atomic = "ptr")))]
pub(crate) use portable_atomic::{fence, AtomicUsize};
