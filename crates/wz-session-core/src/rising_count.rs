// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a put's plan stands on (`docs/size/steps/s3-6-put-lane.md` 2.2): the counts of the writes
//! of the tables it reads ([`RisingCount`]), which the holder that lets the session go compares
//! with the ones the last publication read. Where they moved, that holder forgets the plans made
//! under the lock and the puts prepared from them, so a plan is checked once, where its inputs
//! move, and not at each put.
//!
//! A count lies inside what the lock keeps, written by the holder and read under the lock alone. A
//! count only rises ([`RisingCount::wrote`]), so a count read equal is no write since. A count is
//! made at zero and moved only by [`RisingCount::wrote`]:
//!
//! ```compile_fail,E0451
//! use wz_session_core::rising_count::RisingCount;
//! let _ = RisingCount { count: core::cell::Cell::new(7) };
//! ```

use core::cell::Cell;

/// The count of the writes of a table a plan reads, read under the session's lock: made at zero,
/// it only rises, one at each write counted ([`Self::wrote`]), so an equal count is no write since.
/// A `u64` counted one write at a time does not come back to zero in any session's life; a debug
/// build says so where it would.
#[derive(Debug, Default, Clone)]
pub struct RisingCount {
    count: Cell<u64>,
}

// SAFETY: a count of zero writes is all zero bytes, its default, and holds nothing.
unsafe impl crate::bounded::ZeroEmpty for RisingCount {}

impl RisingCount {
    /// The count of the table's writes.
    #[inline]
    pub fn get(&self) -> u64 {
        self.count.get()
    }

    /// Count one write of the table.
    #[inline]
    pub fn wrote(&self) {
        let next = self.count.get().wrapping_add(1);
        debug_assert_ne!(next, 0, "a count of a table's writes came back to zero");
        self.count.set(next);
    }
}

#[cfg(test)]
mod tests {
    use super::RisingCount;

    /// A count an open leaves as its zeroed image holds it is a count of no write. Turned red by a
    /// count whose start is not all zero bytes.
    #[test]
    fn a_zeroed_count_counts_no_write() {
        // SAFETY: the count is `ZeroEmpty`: all zero bytes are a valid value of it.
        let zeroed: RisingCount = unsafe { core::mem::zeroed() };
        assert_eq!(zeroed.get(), RisingCount::default().get());
        assert_eq!(zeroed.get(), 0);
    }

    /// A count starts at zero and rises by one at each write, and never back: a count read equal
    /// is no write since. Turned red by a write that moves a count down or not at all.
    #[test]
    fn a_count_rises_by_one_at_each_write() {
        let (links, written) = (RisingCount::default(), RisingCount::default());
        assert_eq!(links.get(), 0);
        let before = links.get() + written.get();
        links.wrote();
        written.wrote();
        assert_eq!((links.get(), written.get()), (1, 1));
        assert_eq!(
            links.get() + written.get(),
            before + 2,
            "each write counted once"
        );
    }
}
