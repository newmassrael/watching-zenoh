// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The far blocks of a key arena: what a session keeps of its keys past the blocks it walks
//! ([`NEAR_KEY_BYTES`]).
//!
//! # Why apart
//!
//! The near blocks are few, so a key is found by a walk of them and takes the first that holds it,
//! and nothing but the key and its header is written. A peer that names each of its keys by an id
//! of its own may name as many as an id counts, and neither step may then cost what the arena holds.
//! So a key no near block holds takes a far one: of a good-fit allocator (`wz_heap::tlsf`), which
//! answers and takes back in a constant number of steps, and hung in a tree a text is found in by
//! its hash.
//!
//! # What an open writes
//!
//! Nothing. The far area is addresses reserved with the session's block; its state, the allocator's
//! lists and the first block are written as the first key is kept there, and where the host commits
//! pages in parts (`commit-rows`) each chunk of them is committed as the blocks first reach it.
//!
//! # The tree
//!
//! A digital search tree (Knuth, volume 3, section 6.3, algorithm D) over the bits of each text's
//! hash: a text hangs under another by the next bit, so it is found, added and let go of in the
//! logarithm of the texts held where the hashes differ, and two of one hash hang one under the other.
//! A block says which two hang under it before its header, so the tree is no memory of its own.

use core::mem::size_of;
use core::ptr::{addr_of_mut, NonNull};

use wz_heap::tlsf::{GRANULE, SIZE_WORD_AT};

use super::interned::BlockKind;
use super::{held_len, held_word, KeyStore, BLOCK_HEADER, LINK, NIL, SIZE};
use crate::cache_arena::CacheTable as Blocks;
use crate::limit_binding::LimitSpec;
use crate::limits::KeyArenaBytes;

/// The bytes of an arena's blocks that are near ones: walked by every search, in address order.
pub(super) const NEAR_KEY_BYTES: usize = 11_984;

const _: () = assert!(NEAR_KEY_BYTES.is_multiple_of(GRANULE));

/// Whether an arena of this build may have far blocks: whether a session may be opened to more than
/// the near ones. The tests keep keys in them in every build.
pub(super) const FAR: bool = cfg!(test)
    || match <KeyArenaBytes as LimitSpec>::CAPACITY {
        Some(most) => most > NEAR_KEY_BYTES,
        None => true,
    };

/// Where the two blocks hung under one are named in it: in the word of its head the allocator
/// leaves its holder where that holds them, else past the head.
const KIDS_AT: usize = if SIZE_WORD_AT >= size_of::<[u32; 2]>() {
    0
} else {
    GRANULE
};

/// Where a block's header lies in it: the arena names a far block, as a near one, by its header.
const HEADER_AT: usize = GRANULE + if KIDS_AT == 0 { 0 } else { BLOCK_HEADER };

/// The state of an arena's far area, laid at its start as the first key is kept there, the
/// allocator's lists after it and the blocks after those.
#[repr(C, align(16))]
struct FarKeys {
    blocks: Blocks,
    /// The block the tree hangs under, or [`NIL`].
    root: u32,
}

/// Where a block hangs in the tree: under which block and on which of its two sides, or the tree's
/// root under [`NIL`].
#[derive(Clone, Copy)]
struct Hang {
    under: u32,
    high: bool,
}

impl Hang {
    const ROOT: Self = Self {
        under: NIL,
        high: false,
    };
}

/// The bytes of an arena's far area that hold its state and the allocator's lists.
pub(super) const fn head_bytes(area: usize) -> usize {
    size_of::<FarKeys>().saturating_add(Blocks::control_bytes(area))
}

impl KeyStore {
    /// The far area's state and its bytes, once a key was kept there.
    fn far(&self) -> Option<NonNull<FarKeys>> {
        let far = self.far.first()?;
        far.laid.get().then(|| self.far_start().cast())
    }

    /// Where the far area starts: right past the near blocks.
    fn far_start(&self) -> NonNull<u8> {
        // SAFETY: the blocks are `bytes` near ones and the far area after them, in one span.
        unsafe { self.blocks.add(self.bytes as usize) }
    }

    /// Commit the first `needed` bytes of the far area: `false` where the system has none to give.
    fn reach_far(&self, needed: usize) -> bool {
        #[cfg(feature = "commit-rows")]
        if let Some(far) = self.far.first() {
            let mut late = far.late.get();
            // SAFETY: the area is the column the rows were made for (`KeySpace::leave_far`),
            // `needed` bytes of it at most, and the owner's lock is held, under which alone the
            // block's columns grow.
            let reached = unsafe { late.reach(self.far_start(), needed) };
            far.late.set(late);
            return reached;
        }
        let _ = needed;
        true
    }

    /// Lay the far area: its state, and the allocator over the rest.
    #[cold]
    #[inline(never)]
    fn lay_far(&self) -> Option<NonNull<FarKeys>> {
        let far = self.far.first()?;
        let area = far.bytes.get() as usize;
        let head = head_bytes(area);
        let left = area.checked_sub(head)?;
        if !self.reach_far(head) {
            return None;
        }
        let at = self.far_start().cast::<FarKeys>();
        // SAFETY: the area is this arena's alone, on a span's alignment as the near blocks end on
        // one, and holds the state, the lists `control_bytes` counts for all of it, and the rest,
        // apart from each other; no block of it was taken.
        unsafe {
            let lists = at.add(1).cast::<u8>();
            let blocks = Blocks::new(lists, self.far_start().add(head), left)?;
            at.write(FarKeys { blocks, root: NIL });
        }
        far.laid.set(true);
        Some(at)
    }

    /// A far block of `len` bytes, its header written as a block of `kind` with one holder, and the
    /// bytes it takes; `None` where no far block holds it.
    #[cold]
    #[inline(never)]
    pub(super) fn take_far(&self, len: u32, kind: BlockKind) -> Option<(u32, u32)> {
        let far = self.far().or_else(|| self.lay_far())?;
        let need = (HEADER_AT + BLOCK_HEADER).checked_add(len as usize)?;
        // SAFETY: the state lies where it was laid, reached by the thread that holds the owner's
        // lock and through no other reference.
        let blocks = unsafe { &mut (*far.as_ptr()).blocks };
        // Whatever block answers, it ends no further than one cut past every block reached.
        let ends = blocks.reached_bytes().checked_add(need)?;
        let ends = ends.checked_next_multiple_of(GRANULE)?;
        let area = self.far.first()?.bytes.get() as usize;
        let ends = ends
            .checked_add(head_bytes(area).saturating_add(GRANULE))?
            .min(area);
        if !self.reach_far(ends) {
            return None;
        }
        let (block, bytes) = blocks.take(need)?;
        // SAFETY: the block holds the place its kids are named in and its header, both aligned.
        let at = unsafe {
            block.add(KIDS_AT).cast::<[u32; 2]>().write([NIL; 2]);
            block.add(HEADER_AT)
        };
        // Inside the blocks, whose bytes are a `u32`.
        let at = (at.as_ptr() as usize).wrapping_sub(self.blocks.as_ptr() as usize) as u32;
        self.set_word(at, SIZE, held_word(len, kind, 0));
        self.set_word(at, LINK, 1);
        Some((at, bytes as u32))
    }

    /// Hang the far block at `at`, its text written, in the tree.
    #[cold]
    #[inline(never)]
    pub(super) fn index_far(&self, at: u32) {
        let text = self.text(at, held_len(self.word(at, SIZE)));
        // No block holds the text: one is made only of a text a search found in none.
        if let Err(hang) = self.seek_far(text) {
            self.set_kid(hang, at);
        }
    }

    /// Give back the far block at `at`, whose last holder went, and the bytes it took.
    #[cold]
    #[inline(never)]
    pub(super) fn release_far(&self, at: u32) -> u32 {
        let word = self.word(at, SIZE);
        if BlockKind::is_text(word) {
            self.unhang_far(at, held_len(word));
        }
        let Some(far) = self.far() else {
            return 0;
        };
        // SAFETY: a far block's header lies `HEADER_AT` bytes into the block the allocator handed
        // out, which nothing reads any more; the state as in `take_far`.
        let given = unsafe {
            let block = self.blocks.add(at as usize).sub(HEADER_AT);
            (*far.as_ptr()).blocks.give(block)
        };
        debug_assert!(
            given.is_some(),
            "a far block is one the allocator handed out"
        );
        given.unwrap_or(0) as u32
    }

    /// The far block of the text `text`.
    #[cold]
    #[inline(never)]
    pub(super) fn kept_far(&self, text: &[u8]) -> Option<u32> {
        self.far()?;
        self.seek_far(text).ok().map(|(at, _)| at)
    }

    /// Where `text` lies in the tree and where its block hangs, or where one would.
    fn seek_far(&self, text: &[u8]) -> Result<(u32, Hang), Hang> {
        // The arena's place moves the hash, so no peer knows of two texts that they hang apart.
        let seed = self.blocks.as_ptr() as usize as u64;
        let mut bits = crate::text_hash::hash(seed, text);
        let mut hang = Hang::ROOT;
        loop {
            let at = self.kid(hang);
            if at == NIL {
                return Err(hang);
            }
            let word = self.word(at, SIZE);
            if self.text(at, held_len(word)) == text {
                return Ok((at, hang));
            }
            hang = Hang {
                under: at,
                high: bits & 1 != 0,
            };
            bits = bits.rotate_right(1);
        }
    }

    /// Take the block at `at`, of a text of `len` bytes, out of the tree: one hung under it with
    /// none under it stands in its place, as every block under a place shares the bits that lead
    /// there.
    fn unhang_far(&self, at: u32, len: u32) {
        let Ok((_, hang)) = self.seek_far(self.text(at, len)) else {
            debug_assert!(false, "a far text hangs in the tree");
            return;
        };
        let sides = |under| [false, true].map(|high| Hang { under, high });
        let (mut stands, mut from) = (at, hang);
        while let Some(under) = sides(stands)
            .into_iter()
            .find(|under| self.kid(*under) != NIL)
        {
            (stands, from) = (self.kid(under), under);
        }
        self.set_kid(from, NIL);
        if stands != at {
            for (to, of) in sides(stands).into_iter().zip(sides(at)) {
                self.set_kid(to, self.kid(of));
            }
            self.set_kid(hang, stands);
        }
    }

    /// Where the block that hangs at `hang` is named.
    fn kid_at(&self, hang: Hang) -> Option<NonNull<u32>> {
        if hang.under == NIL {
            // SAFETY: the state lies where it was laid; its place is made of the pointer.
            return self
                .far()
                .map(|far| unsafe { NonNull::new_unchecked(addr_of_mut!((*far.as_ptr()).root)) });
        }
        // SAFETY: a far block names the two under it `HEADER_AT - KIDS_AT` bytes before its header.
        Some(unsafe {
            let kids = self
                .blocks
                .add(hang.under as usize)
                .sub(HEADER_AT - KIDS_AT);
            kids.cast::<u32>().add(usize::from(hang.high))
        })
    }

    /// The block that hangs at `hang`, or [`NIL`].
    fn kid(&self, hang: Hang) -> u32 {
        // SAFETY: a word of the state or of a held block, written as it was laid.
        self.kid_at(hang).map_or(NIL, |at| unsafe { at.read() })
    }

    fn set_kid(&self, hang: Hang, kid: u32) {
        if let Some(at) = self.kid_at(hang) {
            // SAFETY: as in `kid`; the owner's lock is held, and no reference to the word is.
            unsafe { at.write(kid) }
        }
    }

    /// The most blocks one text hangs under.
    #[cfg(test)]
    pub(super) fn far_deepest(&self) -> u32 {
        let mut most = 0;
        let mut left = std::vec![(self.kid(Hang::ROOT), 0)];
        while let Some((at, deep)) = left.pop() {
            if at != NIL {
                most = most.max(deep);
                left.extend(
                    [false, true].map(|high| (self.kid(Hang { under: at, high }), deep + 1)),
                );
            }
        }
        most
    }

    /// The bytes of the far area no block has reached.
    pub(super) fn far_untouched(&self) -> usize {
        let Some(whole) = self.far.first() else {
            return 0;
        };
        let whole = whole.bytes.get() as usize;
        match self.far() {
            // SAFETY: as in `take_far`.
            Some(far) => {
                let reached = unsafe { &(*far.as_ptr()).blocks }.reached_bytes();
                whole.saturating_sub(head_bytes(whole).saturating_add(reached))
            }
            None => whole,
        }
    }
}
