// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The table of chunks a session's advanced publishers' caches keep their samples in
//! (`ADVANCED_CACHE_BYTES`) and its advanced subscribers hold samples back in, a share reserved
//! for each, as the session's form holds it ([`SessionCacheTable`]): laid by the
//! open over the span of the arena it claimed, every chunk free, or, where the session's tables take
//! their memory on use, laid over bytes of its own taken zeroed of the allocator at the caches'
//! first use and kept for the session's life. Either is lent to one caller at a time under the
//! engine's lock of the table (`wz_capi_port::CacheChunks`).

#[cfg(not(wz_on_use))]
use crate::arena::CacheChunkSpan;
#[cfg(wz_on_use)]
use core::{alloc::Layout, ptr::NonNull};
use wz_session_core::cache_chunk::CacheTable;

/// The table the session's caches keep their samples in.
pub(super) struct SessionCacheTable {
    /// The table, laid over its chunks, or a table of none.
    table: CacheTable,
    /// The chunks' bytes once they were taken, none before.
    #[cfg(wz_on_use)]
    bytes: Option<NonNull<u8>>,
    /// How many bytes the table's span lies under the build's bound ([`Self::BOUND`]), never more
    /// than the bound: zero for a span of the bound.
    #[cfg(wz_on_use)]
    lowered: usize,
}

// SAFETY: the table owns its bytes, which nothing else reaches, as a `Vec<u8>` owns its buffer.
#[cfg(wz_on_use)]
unsafe impl Send for SessionCacheTable {}
// SAFETY: as `Send`: a shared table hands out nothing (`with_table` takes `&mut self`).
#[cfg(wz_on_use)]
unsafe impl Sync for SessionCacheTable {}

impl SessionCacheTable {
    /// The table laid over `span`, the open's claim, every chunk free; a table of none for no
    /// span. The span is zero as the arena lent it, so laying it writes none of its bytes.
    #[cfg(not(wz_on_use))]
    pub(super) fn claimed(span: Option<CacheChunkSpan>) -> Self {
        Self {
            // SAFETY: the claimed span is the table's alone for the session's life.
            table: span
                .and_then(|span| unsafe { span.table() })
                .unwrap_or(CacheTable::none()),
        }
    }

    /// The most bytes a table of this build lies in.
    #[cfg(wz_on_use)]
    const BOUND: usize = wz_session_core::cache_chunk::SESSION_TABLE_BYTES;

    /// A table of a span of `len` bytes, held to the build's bound, none taken yet.
    #[cfg(wz_on_use)]
    pub(super) const fn counted(len: usize) -> Self {
        let len = if len < Self::BOUND { len } else { Self::BOUND };
        Self {
            table: CacheTable::none(),
            bytes: None,
            // `len` is at most the bound, chosen above.
            lowered: Self::BOUND.wrapping_sub(len),
        }
    }

    /// The bytes the table takes at its first use.
    #[cfg(wz_on_use)]
    fn len(&self) -> usize {
        // `lowered` never passes the bound.
        Self::BOUND.wrapping_sub(self.lowered)
    }

    /// Call `with` with the table. A table of no chunk, and where the tables take their memory on
    /// use one whose bytes the allocator refused at this first use, is handed as a table of none,
    /// which a cache refuses to declare in; a later use asks again.
    ///
    /// # Safety
    /// The caller holds the table alone for the call (the engine's lock of it), and, in a form whose
    /// table lies in a span of the arena, the arena stands for the call.
    pub(super) unsafe fn with_table(&mut self, with: &mut dyn FnMut(&mut CacheTable)) {
        #[cfg(wz_on_use)]
        if self.bytes.is_none() {
            if let Some(plan) = wz_session_core::cache_chunk::plan_of(self.len()) {
                // A span of no chunk takes no block and asks again at each use, at no cost.
                self.bytes = wz_session_core::on_use::take_block(Self::layout(plan.bytes()), true);
                if let Some(bytes) = self.bytes {
                    // SAFETY: the block's bytes are the plan's, zero, and the table's alone until
                    // its drop gives them back.
                    self.table =
                        unsafe { CacheTable::over(bytes, &plan) }.unwrap_or(CacheTable::none());
                }
            }
        }
        with(&mut self.table)
    }

    /// The layout the table's `len` bytes are taken and given back with: on an arena span's
    /// alignment, as the arena lays the span out.
    #[cfg(wz_on_use)]
    fn layout(len: usize) -> Layout {
        // SAFETY: the arena's alignment is a power of two, and `len` is at most the build's bound,
        // which lies below `isize::MAX` less the alignment.
        unsafe { Layout::from_size_align_unchecked(len, wz_session_core::bounded::ARENA_ALIGN) }
    }
}

#[cfg(wz_on_use)]
impl Drop for SessionCacheTable {
    fn drop(&mut self) {
        if let Some(bytes) = self.bytes {
            // The plan the block was taken for, of the length the table never changes.
            let len =
                wz_session_core::cache_chunk::plan_of(self.len()).map_or(0, |plan| plan.bytes());
            // SAFETY: taken by `with_table` with this layout, and given back once, here.
            unsafe { wz_session_core::on_use::give_block(bytes, Self::layout(len)) };
        }
    }
}

#[cfg(all(test, wz_on_use))]
mod tests {
    use super::*;
    use wz_session_core::cache_chunk::CHUNK_BYTES;

    /// A table of its own takes nothing until its first use, which takes its chunks zeroed and
    /// lays the table over them; what one use takes the next sees taken, in the same chunks; a
    /// span short of a chunk hands a table of none and takes nothing. Turned red by a table taken
    /// at the open (`counted` taking its bytes), one laid again at each use (a take lost), or one
    /// laid over bytes that are not its own.
    #[test]
    fn an_on_use_table_takes_its_chunks_at_its_first_use_and_keeps_them() {
        let mut held = SessionCacheTable::counted(CHUNK_BYTES * 2);
        assert!(
            held.bytes.is_none(),
            "nothing is taken before the first use"
        );
        let mut seen = (0, 0);
        // SAFETY: the table is this test's alone.
        unsafe {
            held.with_table(&mut |table| {
                seen = (table.capacity(), table.free());
                let _ = table.take();
            });
        }
        assert_eq!(seen, (2, 2), "two chunks, both free");
        let base = held.bytes;
        assert!(base
            .is_some_and(|bytes| (bytes.as_ptr() as usize)
                .is_multiple_of(wz_session_core::bounded::ARENA_ALIGN)));
        let mut free = None;
        // SAFETY: as above.
        unsafe { held.with_table(&mut |table| free = Some(table.free())) };
        assert_eq!(free, Some(1), "what one use took the next sees taken");
        assert_eq!(held.bytes, base, "in the same chunks");

        let mut none = SessionCacheTable::counted(CHUNK_BYTES - 1);
        let mut chunks = None;
        // SAFETY: as above.
        unsafe { none.with_table(&mut |table| chunks = Some(table.capacity())) };
        assert_eq!(
            chunks,
            Some(0),
            "a span short of a chunk is a table of none"
        );
        assert!(none.bytes.is_none(), "and takes nothing");
    }

    /// A table of the build's bound keeps its length lowered by none, and a length past the bound
    /// is held to it. Turned red by a length kept as itself or a lowered length read the wrong way
    /// round.
    #[test]
    fn a_table_past_the_bound_is_held_to_it() {
        let at_bound = SessionCacheTable::counted(SessionCacheTable::BOUND);
        assert_eq!((at_bound.bytes, at_bound.lowered), (None, 0));
        assert_eq!(
            SessionCacheTable::counted(SessionCacheTable::BOUND + 9).len(),
            SessionCacheTable::BOUND
        );
        assert_eq!(
            SessionCacheTable::counted(16).len(),
            16_usize.min(SessionCacheTable::BOUND)
        );
    }
}
