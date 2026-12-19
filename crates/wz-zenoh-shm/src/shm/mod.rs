//
// Copyright (c) 2025 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-shm 1.10.2, file
// src/shm/mod.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2).

use std::{fmt::Display, num::NonZeroUsize, ops::Deref};

use num_traits::Unsigned;

#[cfg(all(target_os = "windows", not(miri)))]
mod windows;
#[cfg(all(target_os = "windows", not(miri)))]
use windows as platform;
#[cfg(all(
    any(target_os = "freebsd", target_os = "linux", target_os = "macos"),
    not(miri)
))]
pub mod unix;
#[cfg(all(
    any(target_os = "freebsd", target_os = "linux", target_os = "macos"),
    not(miri)
))]
pub use unix as platform;
// The interpreter has no shared memory of the host: a run there keeps its segments in the process.
#[cfg(miri)]
pub mod interpreted;
#[cfg(miri)]
pub use interpreted as platform;
#[cfg(all(
    not(target_os = "windows"),
    not(any(target_os = "freebsd", target_os = "linux", target_os = "macos"))
))]
compile_error!("shared_memory isnt implemented for this platform...");

#[derive(Debug)]
pub enum SegmentCreateError {
    SegmentExists,
    OsError(u32),
}

#[derive(Debug)]
pub enum SegmentOpenError {
    OsError(u32),
    InvalidatedSegment,
}

pub type ShmCreateResult<T> = core::result::Result<T, SegmentCreateError>;
pub type ShmOpenResult<T> = core::result::Result<T, SegmentOpenError>;

pub trait SegmentID: Unsigned + Display + Copy + Send + Into<u64> + 'static {}
impl<T: Unsigned + Display + Copy + Send + Into<u64> + 'static> SegmentID for T {}

pub struct Segment<ID: SegmentID> {
    inner: platform::SegmentImpl<ID>,
}

impl<ID: SegmentID> Eq for Segment<ID> {}

impl<ID: SegmentID> PartialEq for Segment<ID> {
    fn eq(&self, other: &Self) -> bool {
        self.inner.id() == other.inner.id()
    }
}

impl<ID: SegmentID> std::fmt::Debug for Segment<ID> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Segment").field(&self.inner).finish()
    }
}

impl<ID: SegmentID> Segment<ID> {
    pub fn create(id: ID, len: NonZeroUsize) -> ShmCreateResult<Self> {
        crate::init::raise_nofile_soft_limit_to_hard_limit_once();

        let inner = platform::SegmentImpl::create(id, len)?;
        Ok(Self { inner })
    }

    pub fn open(id: ID) -> ShmOpenResult<Self> {
        crate::init::raise_nofile_soft_limit_to_hard_limit_once();

        let inner = platform::SegmentImpl::open(id)?;
        Ok(Self { inner })
    }

    #[allow(unused_variables)]
    pub fn ensure_not_persistent(id: ID) {
        crate::init::raise_nofile_soft_limit_to_hard_limit_once();

        #[cfg(not(target_os = "windows"))]
        platform::SegmentImpl::ensure_not_persistent(id);
    }
}

impl<ID: SegmentID> Deref for Segment<ID> {
    type Target = platform::SegmentImpl<ID>;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}
