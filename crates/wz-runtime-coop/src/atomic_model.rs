// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The crate's atomics in a build with the model checker (`model`), in place of `atomic.rs`'s:
//! the checker's types, each access of which is, on a thread of a model's run, one the search
//! orders and judges by the memory model, and on any other thread the core's. The count of an
//! `Arc` is the standard library's in both: its own protocol is not this crate's to search.

#[cfg(not(feature = "session-slot"))]
pub(crate) use alloc::sync::Arc;
// Every name `atomic.rs` gives in one form of the features or another; a build uses some of them.
#[allow(unused_imports)]
pub(crate) use wz_host_sync::atomic::{
    fence, AtomicBool, AtomicPtr, AtomicU16, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering,
};
