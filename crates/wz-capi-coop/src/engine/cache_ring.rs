// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ring a session's advanced publishers' caches keep their samples in (`ADVANCED_CACHE_BYTES`),
//! as the session's form holds it ([`CacheRing`]): a span of the arena the open claimed, zero as
//! its table was lent, or, where the session's tables take their memory on use, bytes of its own
//! taken zeroed of the allocator at the caches' first use and kept for the session's life. Either
//! starts on an arena span's alignment and is lent to one caller at a time under the engine's lock of the ring
//! (`wz_capi_port::CacheBytes`).

#[cfg(not(wz_on_use))]
use crate::arena::CacheSpan;
#[cfg(wz_on_use)]
use core::{alloc::Layout, ptr::NonNull};

/// The ring the session's caches keep their samples in.
pub(super) struct CacheRing {
    /// The span the open claimed in the session's arena, none for a plan of no ring.
    #[cfg(not(wz_on_use))]
    span: Option<CacheSpan>,
    /// The ring's bytes once they were taken, none before.
    #[cfg(wz_on_use)]
    bytes: Option<NonNull<u8>>,
    /// How many bytes the ring's length lies under the build's bound ([`Self::BOUND`]), never more
    /// than the bound: zero for a ring of the bound, so all zero bytes are a ring of the bound that
    /// took nothing.
    #[cfg(wz_on_use)]
    lowered: usize,
}

// SAFETY: the ring owns its bytes, which nothing else reaches, as a `Vec<u8>` owns its buffer.
#[cfg(wz_on_use)]
unsafe impl Send for CacheRing {}
// SAFETY: as `Send`: a shared ring hands out no bytes (`with_bytes` takes `&mut self`).
#[cfg(wz_on_use)]
unsafe impl Sync for CacheRing {}

impl CacheRing {
    /// The ring over `span`, the open's claim, or none.
    #[cfg(not(wz_on_use))]
    pub(super) const fn claimed(span: Option<CacheSpan>) -> Self {
        Self { span }
    }

    /// The most bytes a ring of this build holds.
    #[cfg(wz_on_use)]
    const BOUND: usize = wz_session_core::caps::ADVANCED_CACHE_BYTES;

    /// A ring of `len` bytes, held to the build's bound, none taken yet; one of the bound is all
    /// zero bytes.
    #[cfg(wz_on_use)]
    pub(super) const fn counted(len: usize) -> Self {
        let len = if len < Self::BOUND { len } else { Self::BOUND };
        Self {
            bytes: None,
            // `len` is at most the bound, chosen above.
            lowered: Self::BOUND.wrapping_sub(len),
        }
    }

    /// The bytes the ring takes at its first use.
    #[cfg(wz_on_use)]
    fn len(&self) -> usize {
        // `lowered` never passes the bound.
        Self::BOUND.wrapping_sub(self.lowered)
    }

    /// Call `with` with the ring's bytes. A ring of no bytes, and where the tables take their
    /// memory on use one whose bytes the allocator refused at this first use, is handed as an
    /// empty span, which a cache made over it refuses as a ring that holds no record; a later use
    /// asks again.
    ///
    /// # Safety
    /// The caller holds the ring alone for the call (the engine's lock of it), and, in a form whose
    /// ring is a span of the arena, the arena stands for the call.
    pub(super) unsafe fn with_bytes(&mut self, with: &mut dyn FnMut(&mut [u8])) {
        #[cfg(not(wz_on_use))]
        match self.span {
            // SAFETY: the caller's: the span is the arena's, held alone for the call, and the
            // arena stands.
            Some(span) => with(unsafe { span.bytes() }),
            None => with(&mut []),
        }
        #[cfg(wz_on_use)]
        {
            let len = self.len();
            if self.bytes.is_none() {
                // A ring of no bytes takes no block and asks again at each use, at no cost.
                self.bytes = wz_session_core::on_use::take_block(Self::layout(len), true);
            }
            match self.bytes {
                // SAFETY: the ring's `len` bytes, zeroed when taken and since written only through
                // this call, which the caller holds alone.
                Some(bytes) => {
                    with(unsafe { core::slice::from_raw_parts_mut(bytes.as_ptr(), len) })
                }
                None => with(&mut []),
            }
        }
    }

    /// The layout the ring's `len` bytes are taken and given back with: on an arena span's
    /// alignment, as the arena lays the ring out, since the caches lay their table at its start.
    #[cfg(wz_on_use)]
    fn layout(len: usize) -> Layout {
        // SAFETY: the arena's alignment is a power of two, and `len` is at most the build's bound,
        // which lies below `isize::MAX` less the alignment.
        unsafe { Layout::from_size_align_unchecked(len, wz_session_core::bounded::ARENA_ALIGN) }
    }
}

#[cfg(wz_on_use)]
impl Drop for CacheRing {
    fn drop(&mut self) {
        if let Some(bytes) = self.bytes {
            // SAFETY: taken by `with_bytes` with this layout, for the length the ring never changes,
            // and given back once, here.
            unsafe { wz_session_core::on_use::give_block(bytes, Self::layout(self.len())) };
        }
    }
}

#[cfg(all(test, wz_on_use))]
mod tests {
    use super::*;

    /// A ring of its own takes nothing until its first use, which takes its bytes zeroed; what
    /// one use writes the next reads, in the same bytes; a ring of no bytes hands an empty span
    /// and takes nothing. Turned red by a ring taken at the open (`counted` taking its bytes),
    /// one taken again at each use (a write lost), or one not zeroed.
    #[test]
    fn an_on_use_ring_takes_its_bytes_zeroed_at_its_first_use_and_keeps_them() {
        let mut ring = CacheRing::counted(16);
        assert!(
            ring.bytes.is_none(),
            "nothing is taken before the first use"
        );
        let mut seen = (0, false);
        // SAFETY: the ring is this test's alone.
        unsafe {
            ring.with_bytes(&mut |bytes| {
                seen = (bytes.len(), bytes.iter().all(|byte| *byte == 0));
                if let Some(first) = bytes.first_mut() {
                    *first = 7;
                }
            });
        }
        assert_eq!(seen, (16, true), "the ring's bytes, zeroed");
        let base = ring.bytes;
        assert!(base.is_some_and(|bytes| bytes.as_ptr() as usize
            % wz_session_core::bounded::ARENA_ALIGN
            == 0));
        let mut first = None;
        // SAFETY: as above.
        unsafe { ring.with_bytes(&mut |bytes| first = bytes.first().copied()) };
        assert_eq!(first, Some(7), "what one use wrote the next reads");
        assert_eq!(ring.bytes, base, "in the same bytes");

        let mut none = CacheRing::counted(0);
        let mut len = None;
        // SAFETY: as above.
        unsafe { none.with_bytes(&mut |bytes| len = Some(bytes.len())) };
        assert_eq!(len, Some(0), "a ring of no bytes is an empty span");
        assert!(none.bytes.is_none(), "and takes nothing");
    }

    /// A ring of the build's bound is all zero bytes, and one of all zero bytes is a ring of the
    /// bound that took nothing; a length past the bound is held to it. Turned red by a length kept
    /// as itself (zero bytes a ring of none) or a lowered length read the wrong way round.
    #[test]
    fn a_ring_of_the_bound_is_zero_bytes() {
        let at_bound = CacheRing::counted(CacheRing::BOUND);
        assert_eq!((at_bound.bytes, at_bound.lowered), (None, 0));
        // SAFETY: all zero bytes are no bytes taken (`None`) and a length of the bound.
        let zeroed: CacheRing = unsafe { core::mem::zeroed() };
        assert_eq!((zeroed.bytes, zeroed.len()), (None, CacheRing::BOUND));
        assert_eq!(
            CacheRing::counted(CacheRing::BOUND + 9).len(),
            CacheRing::BOUND
        );
        assert_eq!(CacheRing::counted(16).len(), 16_usize.min(CacheRing::BOUND));
    }
}
