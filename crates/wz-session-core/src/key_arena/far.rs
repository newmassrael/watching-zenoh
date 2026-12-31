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
//! lists and the first block are written as the first key is kept there, and where the build commits
//! an arena in parts (`build.rs`, `wz_rows_late`) each chunk of them is committed as the blocks first
//! reach it.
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
use super::{held_len, held_word, KeyStore, BLOCK_HEADER, HOLDER, LAID, LINK, NIL, SIZE};
use crate::cache_arena::Blocks;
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

/// Which part of the far bytes the joined keys may hold at a time ([`KeyStore::take_joined`]): of the
/// default arena less than what 65,535 keys of the length its limit's text names leave of it, so those
/// are kept whatever joined keys stand.
const JOINED_SHARE: u32 = 32;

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
    /// The bytes the blocks of joined keys take ([`KeyStore::take_joined`]), in the word `root` leaves
    /// of its line.
    joined: u32,
}

/// Where a block hangs in the tree: under which block and on which of its two sides, or the tree's
/// root under [`NIL`].
#[derive(Clone, Copy)]
struct Hang {
    under: u32,
    high: bool,
}

/// What a search of the tree for a text came to: the block that keeps it and where that hangs, or
/// [`NIL`] and where one would.
#[derive(Clone, Copy)]
struct Sought {
    at: u32,
    hang: Hang,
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
    #[inline]
    fn far(&self) -> Option<NonNull<FarKeys>> {
        let far = self.far.first()?;
        (far.classes.get() & LAID != 0).then(|| self.far_start().cast())
    }

    /// Where the far area starts: right past the near blocks.
    fn far_start(&self) -> NonNull<u8> {
        // SAFETY: the blocks are `bytes` near ones and the far area after them, in one span.
        unsafe { self.blocks.add(self.bytes as usize) }
    }

    /// A block of `need` bytes of `blocks`, the far area's, the pages it lies in committed first where
    /// they wait; `None` where the area has no room for it or the system no page to give.
    fn take_reached(&self, blocks: &mut Blocks, need: usize) -> Option<(NonNull<u8>, usize)> {
        #[cfg(wz_rows_late)]
        {
            let far = self.far.first()?;
            let column = (self.far_start(), far.bytes.get() as usize);
            let mut late = far.late.get();
            // SAFETY: the area is the column the rows were made for (`KeySpace::leave_far`), the
            // blocks end with it (`Self::lay_far`), and the owner's lock is held, under which alone
            // the block's columns grow.
            let taken = unsafe { blocks.take_reaching(need, 0, column, &mut late) };
            far.late.set(late);
            taken
        }
        #[cfg(not(wz_rows_late))]
        blocks.take(need)
    }

    /// Lay the far area: its state, and the allocator over the rest.
    #[cold]
    #[inline(never)]
    fn lay_far(&self) -> Option<NonNull<FarKeys>> {
        let far = self.far.first()?;
        let area = far.bytes.get() as usize;
        let head = head_bytes(area);
        let left = area.checked_sub(head)?;
        #[cfg(wz_rows_late)]
        {
            let mut late = far.late.get();
            // SAFETY: as in `Self::take_reached`; the head is the area's front.
            if !unsafe { late.reach(self.far_start(), head) } {
                return None;
            }
            far.late.set(late);
        }
        let at = self.far_start().cast::<FarKeys>();
        // SAFETY: the area is this arena's alone, on a span's alignment as the near blocks end on
        // one, and holds the state, the lists `control_bytes` counts for all of it, and the rest,
        // apart from each other; no block of it was taken.
        unsafe {
            let lists = at.add(1).cast::<u8>();
            let blocks = Blocks::new(lists, self.far_start().add(head), left)?;
            #[cfg(wz_rows_late)]
            let blocks = {
                let mut blocks = blocks;
                blocks.end_at_committed((self.far_start(), area), &far.late.get());
                blocks
            };
            at.write(FarKeys {
                blocks,
                root: NIL,
                joined: 0,
            });
        }
        far.classes.set(far.classes.get() | LAID);
        Some(at)
    }

    /// A far block of `len` bytes, its header written as a block of `kind` with one holder, and the
    /// bytes it takes; `None` where no far block holds it. One past the bytes blocks have reached leaves
    /// `keep` of those no block has.
    #[cold]
    #[inline(never)]
    pub(super) fn take_far(&self, len: u32, kind: BlockKind, keep: usize) -> Option<(u32, u32)> {
        let need = (HEADER_AT + BLOCK_HEADER).checked_add(len as usize)?;
        let past = self.far_spares(len as usize, keep);
        let far = match self.far() {
            Some(far) => far,
            None if past => self.lay_far()?,
            None => return None,
        };
        // SAFETY: the state lies where it was laid, reached by the thread that holds the owner's
        // lock and through no other reference.
        let blocks = unsafe { &mut (*far.as_ptr()).blocks };
        let (block, bytes) = if past {
            self.take_reached(blocks, need)?
        } else {
            blocks.take_hole(need)?
        };
        // SAFETY: the block holds the place its kids are named in and its header, both aligned.
        let at = unsafe {
            block.add(KIDS_AT).cast::<[u32; 2]>().write([NIL; 2]);
            block.add(HEADER_AT)
        };
        // Inside the blocks, whose bytes are a `u32`.
        let at = (at.as_ptr() as usize).wrapping_sub(self.blocks.as_ptr() as usize) as u32;
        self.set_word(at, SIZE, held_word(len, kind, 0));
        self.set_word(at, LINK, HOLDER);
        Some((at, bytes as u32))
    }

    /// [`Self::take_far`] for the `len` bytes of a joined key ([`KeySpace::joined`](super::KeySpace)),
    /// which hold a [`JOINED_SHARE`]th part of the far area between them, or one key of `least` bytes
    /// where that is more. Out of the near blocks, so none takes a place a short key would.
    #[cold]
    pub(super) fn take_joined(&self, len: u32, least: u32) -> Option<(u32, u32)> {
        let far = self.far().or_else(|| self.lay_far())?;
        let most = (self.far.first()?.bytes.get() / JOINED_SHARE).max(least);
        // SAFETY: the state lies where it was laid, read as in `take_far`.
        let held = unsafe { (*far.as_ptr()).joined };
        if held.saturating_add(len) > most {
            return None;
        }
        let (at, size) = self.take_far(len, BlockKind::BYTES, 0)?;
        // SAFETY: as above; `take_far` holds no reference to the state any more.
        unsafe { (*far.as_ptr()).joined = held.wrapping_add(size) };
        Some((at, size))
    }

    /// The `size` bytes of a joined key's far block went.
    #[cold]
    pub(super) fn joined_went(&self, size: u32) {
        if let Some(far) = self.far() {
            // SAFETY: as in `Self::take_joined`, which counted the block.
            unsafe { (*far.as_ptr()).joined = (*far.as_ptr()).joined.wrapping_sub(size) };
        }
    }

    /// What the joined keys may take still of the part of the far area that is theirs
    /// ([`Self::take_joined`]).
    pub(super) fn joined_room(&self) -> usize {
        let share = self.far.first().map_or(0, |far| far.bytes.get()) / JOINED_SHARE;
        let held = self.far().map_or(0, |far| {
            // SAFETY: the state as in `take_far`, read alone.
            unsafe { (*far.as_ptr()).joined }
        });
        share.saturating_sub(held) as usize
    }

    /// Whether the bytes of the far area no block has reached hold a block of `len` bytes and `keep`
    /// beside it.
    #[cold]
    #[inline(never)]
    pub(super) fn far_spares(&self, len: usize, keep: usize) -> bool {
        len.checked_add(HEADER_AT + BLOCK_HEADER)
            .and_then(|need| need.checked_next_multiple_of(GRANULE))
            .and_then(|need| need.checked_add(keep))
            .is_some_and(|need| self.far_room() >= need)
    }

    /// The bytes of the far area no block has reached, past its state and the allocator's lists,
    /// whether they are laid or not.
    pub(super) fn far_room(&self) -> usize {
        let Some(area) = self.far.first().map(|far| far.bytes.get() as usize) else {
            return 0;
        };
        let reached = self.far().map_or(0, |far| {
            // SAFETY: the state as in `take_far`, read alone.
            unsafe { (*far.as_ptr()).blocks.reached_bytes() }
        });
        area.saturating_sub(head_bytes(area).saturating_add(reached))
    }

    /// Hang the far block at `at`, its text written, in the tree.
    #[cold]
    #[inline(never)]
    pub(super) fn index_far(&self, at: u32) {
        let text = self.text(at, held_len(self.word(at, SIZE)));
        // No block holds the text: one is made only of a text a search found in none.
        let sought = self.seek_far(text);
        if sought.at == NIL {
            self.set_kid(sought.hang, at);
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

    /// The far block of the text `text`. Nearly no session keeps a far block, so whether any was laid
    /// is asked in the caller.
    #[inline]
    pub(super) fn kept_far(&self, text: &[u8]) -> Option<u32> {
        self.far()?;
        let at = self.seek_far(text).at;
        (at != NIL).then_some(at)
    }

    /// Where `text` lies in the tree and where its block hangs, or where one would.
    // Out of line: a search, a block hung and one taken out each ask it.
    #[cold]
    #[inline(never)]
    fn seek_far(&self, text: &[u8]) -> Sought {
        // The arena's place moves the hash, so no peer knows of two texts that they hang apart.
        let seed = self.blocks.as_ptr() as usize as u64;
        let mut bits = crate::text_hash::hash_apart(seed, text);
        let mut hang = Hang::ROOT;
        loop {
            let at = self.kid(hang);
            if at == NIL || self.text(at, held_len(self.word(at, SIZE))) == text {
                return Sought { at, hang };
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
        let Sought { at: found, hang } = self.seek_far(self.text(at, len));
        if found == NIL {
            debug_assert!(false, "a far text hangs in the tree");
            return;
        }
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
    fn far_deepest(&self) -> u32 {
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
        match (self.far(), self.far.first()) {
            (None, Some(whole)) => whole.bytes.get() as usize,
            _ => self.far_room(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::keys_of;
    #[cfg(wz_rows_late)]
    use super::super::tests::Block;
    #[cfg(wz_rows_late)]
    use super::super::KeySpace;
    use super::super::{KeyRef, KeysLocked};
    use super::*;
    #[cfg(wz_rows_late)]
    use crate::{bounded::ARENA_ALIGN, limits::SessionLimits};

    /// The keys of an arena past its near blocks answer as a map of texts does: a text is found while a
    /// key of it is held and in no block after, whether its block is near or far, and once every key is
    /// let go of the far blocks are as they were laid. Turned red by a far block found by a text it no
    /// longer keeps, by one let go of that takes those hung under it out of the tree, or by a block the
    /// allocator is not handed back.
    #[test]
    fn far_keys_answer_as_a_map_of_texts() {
        use std::collections::BTreeMap;
        use std::string::String;
        use std::vec::Vec;
        const BYTES: usize = 128 * 1024;
        // The steps, how many of them fill the arena, and how often it is read whole: the interpreter
        // takes fewer.
        const RUN: (u32, u32, u32) = if cfg!(miri) {
            (3_000, 1_800, 256)
        } else {
            (20_000, 12_000, 64)
        };
        let (steps, filling, read) = RUN;
        let keys = keys_of(BYTES);
        let mut held: BTreeMap<String, Vec<KeyRef>> = BTreeMap::new();
        let text = |draw: u32| {
            let pad = "x".repeat((draw >> 7) as usize % 90);
            std::format!("demo/{}/{pad}", draw % 900)
        };
        let (mut draw, mut far, mut most) = (0x2545_f491_u32, 0, 0);
        for step in 0..steps {
            draw ^= draw << 13;
            draw ^= draw >> 17;
            draw ^= draw << 5;
            let sought = text(draw);
            // The arena fills for the first steps and empties for the last.
            if draw >> 24 < if step < filling { 160 } else { 90 } {
                if let Ok(key) = keys.key(&sought) {
                    assert_eq!(key.as_str(), sought, "step {step}");
                    far += u32::from(key.parts().0 as usize >= NEAR_KEY_BYTES);
                    held.entry(sought).or_default().push(key);
                }
            } else if let Some(at) = held.keys().nth(draw as usize % held.len().max(1)).cloned() {
                let rows = held.get_mut(&at).expect("held");
                rows.pop();
                if rows.is_empty() {
                    held.remove(&at);
                }
            }
            if step % read == 0 {
                for sought in (0..32).map(|more| text(draw.wrapping_add(more * 131))) {
                    let kept = keys.kept(&sought).map(|key| key.parts());
                    let row = held.get(&sought).map(|rows| rows[0].parts());
                    assert_eq!(kept, row, "step {step}: {sought}");
                }
                for (text, rows) in &held {
                    assert_eq!(rows[0].as_str(), text, "step {step}");
                    assert_eq!(keys.kept(text).as_ref(), Some(&rows[0]), "step {step}");
                }
            }
            most = most.max(held.len());
        }
        let (least_far, least_most) = if cfg!(miri) { (100, 200) } else { (1_000, 500) };
        assert!(
            far > least_far && most > least_most,
            "the keys go far: {far}, {most}"
        );
        held.clear();
        let counts = keys.counts();
        assert_eq!((counts.used, counts.bytes), (0, BYTES));
        assert_eq!(counts.untouched, BYTES - head_bytes(BYTES - NEAR_KEY_BYTES));
    }

    /// A far key is a key as a near one is: shared by who asks for its text, held apart and adopted by
    /// its text's address, and refused and counted where the far blocks are full, which a key let go of
    /// makes room in. Bytes no one reads as text go far too and no text finds them. Turned red by a far
    /// block named otherwise than a near one, or by one of bytes hung among the texts.
    #[test]
    fn a_far_key_is_a_key_as_a_near_one_is() {
        use std::vec::Vec;
        let keys = keys_of(NEAR_KEY_BYTES + 4_096);
        let mut rows: Vec<KeyRef> = Vec::new();
        while let Ok(key) = keys.key(&std::format!("demo/far/{:04}", rows.len())) {
            rows.push(key);
        }
        assert_eq!(keys.counts().refused, 1);
        let last = rows.pop().expect("a key");
        assert!(last.parts().0 as usize >= NEAR_KEY_BYTES, "the last is far");
        let (text, len) = (NonNull::from(last.as_str()).cast::<u8>(), last.len());
        let shared = keys.key(last.as_str()).expect("the one block");
        assert_eq!(shared.parts(), last.parts());
        let _ = last.into_raw();
        // SAFETY: the arena is this thread's alone, and the text that of the holder kept apart.
        let adopted = unsafe { KeysLocked::vouched(&keys).adopt_text(text, len) };
        assert_eq!(adopted, shared);
        let sought = std::string::String::from(shared.as_str());
        drop((adopted, shared));
        assert!(keys.kept(&sought).is_none(), "its last holder went");
        let schema = keys.bytes(sought.as_bytes()).expect("the room it left");
        assert!(schema.parts().0 as usize >= NEAR_KEY_BYTES);
        assert_eq!(schema.as_bytes(), sought.as_bytes());
        assert!(keys.kept(&sought).is_none(), "bytes are no text");
        drop(schema);
        assert!(keys.key(&sought).is_ok());
    }

    /// The keys a peer may name by ids of its own, 65,535 of them alike in all but a number, are each
    /// found in a few steps past the logarithm of how many there are. Turned red by a hash of a part of
    /// a text, or by a tree that hangs by the bits a text shares with the rest.
    #[test]
    fn a_text_among_many_far_ones_is_found_in_few_steps() {
        const KEYS: u32 = if cfg!(miri) { 512 } else { 65_535 };
        let keys = keys_of(KEYS as usize * 64);
        let rows: std::vec::Vec<KeyRef> = (0..KEYS)
            .map(|id| keys.key(&std::format!("demo/many/{id}")).expect("room"))
            .collect();
        let deepest = keys.store().far_deepest();
        assert!(deepest <= 2 * KEYS.ilog2() + 8, "{deepest}");
        for (id, row) in rows.iter().enumerate().step_by(97) {
            let kept = keys.kept(&std::format!("demo/many/{id}"));
            assert_eq!(kept.as_ref(), Some(row));
        }
    }

    /// An arena writes nothing past its near blocks until a key goes there, and then commits what the
    /// blocks reach and no more. Turned red by a far area laid at the open, or by a block written before
    /// the memory gave its page.
    #[cfg(wz_rows_late)]
    #[test]
    fn far_blocks_are_committed_as_keys_reach_them() {
        use wz_heap::late_commit::{recorded, LateBlock, LateRef, OpenCommit, CHUNK, PAGE};
        const PAGES: usize = 100;
        let block = recorded::Block::of(PAGES);
        let account = LateBlock::new(recorded::door);
        let state = recorded_state();
        let bytes = PAGES * PAGE;
        let longest = SessionLimits::defaults().max_keyexpr_bytes_held();
        // SAFETY: the state and the blocks are this test's alone and outlive every key, on an arena's
        // alignment, apart from each other; the walk is of the block the account is of.
        let keys = unsafe {
            let keys = KeySpace::over(state, block.0, bytes, longest);
            let mut walk = OpenCommit::new(block.0, 0, LateRef::new(NonNull::from(&account)));
            assert!(keys.leave_far(&mut walk, 0) && walk.finish(bytes));
            keys
        };
        let first = NEAR_KEY_BYTES.next_multiple_of(PAGE);
        assert_eq!(recorded::taken(), [(0, first)]);
        assert_eq!(account.waiting(), bytes - first);
        let mut rows = std::vec::Vec::new();
        while keys.counts().used < NEAR_KEY_BYTES - 64 {
            rows.push(keys.key(&std::format!("demo/near/{}", rows.len())).unwrap());
        }
        assert!(recorded::taken().is_empty(), "the near blocks ask nothing");
        while rows
            .last()
            .is_none_or(|key| (key.parts().0 as usize) < NEAR_KEY_BYTES)
        {
            rows.push(keys.key(&std::format!("demo/near/{}", rows.len())).unwrap());
        }
        assert_eq!(recorded::taken(), [(first, CHUNK)]);
        // A page the system has not is a key refused, and the next asks again.
        recorded::refuse_after(Some(0));
        let more = |rows: &mut std::vec::Vec<KeyRef>| {
            keys.key(&std::format!("demo/near/{}", rows.len()))
                .map(|key| rows.push(key))
        };
        while more(&mut rows).is_ok() {}
        assert_eq!((recorded::taken(), keys.counts().refused), (std::vec![], 1));
        recorded::refuse_after(None);
        assert!(more(&mut rows).is_ok());
        assert_eq!(recorded::taken(), [(first + CHUNK, CHUNK)]);
        // The keys go on to the end of the blocks, which the last chunk commits.
        let pad = "x".repeat(200);
        while let Ok(key) = keys.key(&std::format!("demo/{}/{pad}", rows.len())) {
            rows.push(key);
        }
        assert_eq!(account.waiting(), 0);
        assert!(keys.counts().untouched < PAGE, "no page is left out");
    }

    /// The place of a key arena's state a test leaks, on an arena's alignment.
    #[cfg(wz_rows_late)]
    fn recorded_state() -> NonNull<u8> {
        let blocks = KeySpace::STATE_BYTES.div_ceil(ARENA_ALIGN);
        let state: &'static mut [Block] =
            std::vec![Block { _bytes: [0; ARENA_ALIGN] }; blocks].leak();
        NonNull::from(state).cast()
    }
}
