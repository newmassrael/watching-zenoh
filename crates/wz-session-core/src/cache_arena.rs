// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory a session's advanced publishers keep their samples in and its advanced subscribers
//! hold theirs back in, sized once: an arena over one span ([`CacheTable`]), in which a kept sample
//! is one block, a cache's queue one, and a subscriber's share one, an arena of its own.

use core::ptr::NonNull;

use wz_heap::tlsf::{Tlsf, GRANULE, LEAST_BLOCK};

/// An arena of kept samples: a session's, a subscriber's share of it, or one over bytes a program
/// lent a cache or a subscriber of its own. The payloads' arena is of the same form.
pub type CacheTable = Tlsf<2, 1>;

/// The arena over the span of `bytes` bytes at `span`, its control on the span's first granule and
/// its blocks after it, none of them written: the form an arena of kept samples takes over a span
/// of its own. `None` where the span holds no control and least block.
///
/// # Safety
/// The span is valid for reads and writes, reached by nothing else while the arena lives, and
/// outlives it and every block taken from it.
pub unsafe fn table_over(span: NonNull<u8>, bytes: usize) -> Option<CacheTable> {
    let skip = span.as_ptr().align_offset(GRANULE);
    let bytes = bytes.checked_sub(skip)?;
    let control = CacheTable::control_bytes(bytes);
    let area = bytes.checked_sub(control)?;
    // SAFETY: the caller's: the control and the blocks after it lie in the span, apart.
    unsafe {
        let at = span.add(skip);
        CacheTable::new(at, at.add(control), area)
    }
}

/// What the span of an arena a program lends is laid on. A block of it lies on a [`GRANULE`],
/// which the arena skips to.
pub const ALIGN: usize = 8;

/// The bytes of a span of `bytes` an arena is laid over: its whole granules, none where they hold
/// no block beside the arena's control.
pub const fn table_bytes(bytes: usize) -> usize {
    let whole = bytes & !(GRANULE - 1);
    if whole < CacheTable::control_bytes(whole).saturating_add(LEAST_BLOCK) {
        return 0;
    }
    whole
}

/// The bytes of the block an advanced subscriber holds samples back in, taken whole of its
/// session's arena at its declaration: `ADVANCED_SUBSCRIBER_PENDING_BYTES` in whole granules, none
/// where they hold no arena past the block's head.
pub const HOLD_BACK_BYTES: usize = {
    let whole = crate::caps::ADVANCED_SUBSCRIBER_PENDING_BYTES
        - crate::caps::ADVANCED_SUBSCRIBER_PENDING_BYTES % GRANULE;
    if whole < GRANULE || table_bytes(whole - GRANULE) == 0 {
        0
    } else {
        whole
    }
};

/// The bytes of a session's arena whose caches keep samples in `cache` bytes and whose
/// `subscribers` each hold them back in a block of their own ([`HOLD_BACK_BYTES`]), all at once:
/// the arena's control is taken of the caches' bytes, and added where they hold less.
pub const fn session_bytes(cache: usize, subscribers: usize) -> usize {
    let shares = subscribers.saturating_mul(HOLD_BACK_BYTES);
    let cache = table_bytes(cache);
    let control = CacheTable::control_bytes(shares.saturating_add(cache));
    if shares == 0 || cache >= control {
        return cache.saturating_add(shares);
    }
    control.saturating_add(shares)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A span is laid in whole granules and holds the control and a least block, or nothing; and a
    /// session's bytes are its caches' and a block for each subscriber, the control taken of the
    /// caches' where they hold it. Turned red by a partial granule counted, an arena of no block
    /// given bytes, or shares laid with no bytes for the control.
    #[test]
    fn a_sessions_bytes_are_its_caches_and_a_block_for_each_subscriber() {
        assert_eq!(table_bytes(1639), 1632);
        let least = CacheTable::control_bytes(GRANULE) + LEAST_BLOCK;
        assert_eq!((table_bytes(least), table_bytes(least - 1)), (least, 0));
        assert_eq!(session_bytes(1632, 0), 1632);
        assert_eq!(session_bytes(1632, 8), 1632 + 8 * HOLD_BACK_BYTES);
        assert_eq!(session_bytes(0, 0), 0);
        if HOLD_BACK_BYTES != 0 {
            let alone = session_bytes(0, 2);
            assert!(alone >= 2 * HOLD_BACK_BYTES + CacheTable::control_bytes(alone));
        }
    }

    /// An arena over a span lays its control on the span's first granule and its blocks right
    /// after it, all of them free, and refuses a span with no room for a least block past the
    /// control. Turned red by a control laid off the granule, blocks laid apart from it, or a span
    /// of too few bytes taken.
    #[test]
    fn an_arena_over_a_span_lays_its_control_first_and_its_blocks_after() {
        let mut memory = [0u128; 64];
        let start = NonNull::new(memory.as_mut_ptr().cast::<u8>()).expect("an array");
        // SAFETY: a word into the array, which holds the span past it.
        let span = unsafe { start.add(ALIGN) };
        // SAFETY: the span lies in the array, used by nothing else while the arena lives.
        let table = unsafe { table_over(span, 1024 - ALIGN) }.expect("an arena");
        let control = CacheTable::control_bytes(1024 - GRANULE);
        // SAFETY: as above.
        assert_eq!(
            table.base(),
            unsafe { start.add(GRANULE) },
            "the first granule"
        );
        // SAFETY: as above.
        assert_eq!(table.area(), unsafe { start.add(GRANULE + control) });
        assert_eq!(table.area_bytes(), 1024 - GRANULE - control);
        assert_eq!(table.free_bytes(), table.area_bytes());
        let least = CacheTable::control_bytes(GRANULE) + LEAST_BLOCK;
        assert_eq!(
            CacheTable::control_bytes(least),
            CacheTable::control_bytes(GRANULE)
        );
        // SAFETY: as above.
        assert!(unsafe { table_over(start, least - 1) }.is_none());
        // SAFETY: as above.
        assert!(unsafe { table_over(start, least) }.is_some());
    }
}
