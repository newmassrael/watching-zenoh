// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The allocator of this crate's unit tests, the heap's crate's (`wz_heap::test_heap`), and its walk of
//! a door's allocations with the codes a door of this ABI answers.

#[cfg(all(feature = "time-base", feature = "app-transport"))]
pub(crate) use wz_heap::test_heap::allocations;
use wz_heap::test_heap::TestHeap;
pub(crate) use wz_heap::test_heap::{refused, refused_at};

use crate::result::{ZResult, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};

/// [`wz_heap::test_heap::each_refused`] of a door that answers `Z_OK`, and
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` where the heap is full.
pub(crate) fn each_refused(attempt: impl FnMut(usize) -> (ZResult, bool)) -> usize {
    wz_heap::test_heap::each_refused(&Z_OK, &Z_ERR_SYSTEM_OUT_OF_MEMORY, attempt)
}

#[global_allocator]
static ALLOCATOR: TestHeap = TestHeap;
