// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's key arena: one span of its [`Arena`] that the rows of its tables keep the text of
//! their keys in, each row a [`KeyRef`] of a few words, instead of a buffer of
//! `MAX_KEYEXPR_BYTES` inline in every row whatever its key's length
//! (`docs/c-abi-no-heap-pools.md`, section 9.3). Its size is the session's `KEY_ARENA_BYTES`,
//! reserved with the rest of the arena when the session opens.
//!
//! # Blocks
//!
//! A key is one block: a header of [`BLOCK_HEADER`] bytes, the block's length and how many
//! [`KeyRef`]s hold it, then the key's bytes, the whole rounded up to [`BLOCK_ALIGN`]. An empty key
//! takes no block.
//!
//! A key takes the first free block, lowest address first, that holds it, and the rest of that
//! block stays free when it is long enough to be a block of its own; a key no free block holds
//! takes the next bytes of the bump area, above every block. A block given back joins the free
//! blocks in address order and is merged with a free neighbour on either side, and a free block
//! that ends where the bump area starts is given back to it. So no two free blocks lie side by
//! side, and a program that declares and undeclares keys of a few lengths reuses the same bytes. A
//! key that no free block and not the bump area holds is refused ([`KeysExhausted`]) and counted,
//! and nothing is taken: the declaration of the session's that asked for it is refused as one that
//! finds its table full is, and one a peer sent is dropped and counted with its table's refusals.
//!
//! # Near and far blocks
//!
//! Those are the near blocks, the first `far::NEAR_KEY_BYTES` of an arena, whose
//! every step is a walk. An arena of more, which a host's session may reserve the addresses of, keeps a
//! key no near block holds among its far blocks (`far`), whose steps do not grow with what it holds.
//!
//! # What a peer leaves
//!
//! The keys a session's peers declare lie beside its own, so a peer's key takes a new block only where
//! that leaves a part of the arena free (`OWN_SHARE`), in one piece past every block: whatever its
//! peers declare, a declaration of the session's own finds room.
//!
//! # Sharing
//!
//! A row that copies another's key shares its block: cloning a [`KeyRef`] counts one more holder,
//! and the block is given back when the last holder is dropped. Nothing is copied and nothing can
//! fail.
//!
//! # One thread
//!
//! The arena's state is kept in cells, so a [`KeySpace`] and every [`KeyRef`] made from it are
//! neither `Send` nor `Sync`: they are reached by the one thread that holds the session's state at
//! a time, as the rest of that state is (the cooperative engine keeps it behind its one lock).
//!
//! A key held apart from every row ([`KeyRef::into_raw`]), as an object outside that lock holds
//! one, is made a holder again, shared or let go of only through a [`KeysLocked`]: the proof of a
//! hold of the lock, which the lock's owner makes from its own hold and lends no further. Code that
//! has the arena and no hold of its lock has no way to adopt such a key, so the path does not
//! compile.
//!
//! # Lifetime
//!
//! The arena's state lies at the start of its span, and every [`KeyRef`] points at it. Like a
//! table lent from an [`Arena`], a key must be dropped before the memory the arena was reserved
//! from is given back: the session drops every table that holds one before its arena.
//!
//! [`Arena`]: crate::bounded::Arena
//! [`KeyRef`]: crate::key_arena::KeyRef
//! [`BLOCK_HEADER`]: crate::key_arena::BLOCK_HEADER
//! [`BLOCK_ALIGN`]: crate::key_arena::BLOCK_ALIGN
//! [`KeysExhausted`]: crate::key_arena::KeysExhausted
//! [`KeySpace`]: crate::key_arena::KeySpace
//! [`KeysLocked`]: crate::key_arena::KeysLocked
//! [`KeyRef::into_raw`]: crate::key_arena::KeyRef::into_raw

use core::cell::Cell;
use core::fmt;
use core::hint::cold_path;
use core::marker::PhantomData;
use core::ops::Deref;
use core::ptr::{addr_of_mut, NonNull};
#[cfg(debug_assertions)]
use core::sync::atomic::AtomicBool;
use core::sync::atomic::{AtomicU32, Ordering};

use crate::bounded::{
    Arena, ByteBacking, KeyBacking, KeyFound, KeyMaker, KeyUnkept, RegionLines, RowCounts,
    TableLender, ZeroEmpty,
};

/// The bytes of a block's header: its length and how many keys hold it (or, free, the next free
/// block), each a `u32`.
pub const BLOCK_HEADER: usize = 8;

/// What every block's length is a multiple of, so each header is aligned for its `u32`s.
pub const BLOCK_ALIGN: usize = 4;

/// The shortest free block kept apart when a longer one is split: a header and one granule. A
/// remainder shorter than this stays with the key that split it.
const MIN_BLOCK: u32 = (BLOCK_HEADER + BLOCK_ALIGN) as u32;

/// No block: the end of the free list, and where an empty key points.
const NIL: u32 = u32::MAX;

/// The header word that holds a block's length: its bytes for a free block, and for a held one its
/// key's length with the granules the block took past the key's own (`held_word`).
const SIZE: u32 = 0;

/// The header word that holds how many keys hold a block ([`HOLDER`]) and the low bits of the first of
/// the rows that say it ([`KeyStore::head`]), or the next free block of a free one.
const LINK: u32 = 1;

/// One holder of a block in its count word: the holders are counted above [`HEAD_LOW`], and as many as
/// the word names stay so, the block kept for good.
const HOLDER: u32 = HEAD_LOW + 1;

/// The bits of a held block's count word that name the first of the rows that say its text
/// ([`KeyStore::head`]), the low ones of a row's name: the rest lie past the text's length.
const HEAD_LOW: u32 = 0xfff;

/// How many low bits of a row's name [`HEAD_LOW`] holds.
#[cfg(feature = "peer-row-pools")]
const HEAD_LOW_BITS: u32 = HEAD_LOW.count_ones();

/// Where the rest of a row's name lies in the length word of a text's block: past the length.
#[cfg(feature = "peer-row-pools")]
const HEAD_HIGH_SHIFT: u32 = LEN_SHIFT + TEXT_LEN_BITS;

/// The bits of a text's length in its block's length word: a block of other bytes, which no row says,
/// has the whole word past its kind for its own.
const TEXT_LEN_BITS: u32 = 24;

/// The longest text the length word of its block says.
const MAX_TEXT_LEN: usize = (1 << TEXT_LEN_BITS) - 1;

#[cfg(feature = "peer-row-pools")]
const _: () = assert!(
    HEAD_HIGH_SHIFT + postings::NAME_BITS - HEAD_LOW_BITS == u32::BITS,
    "the two words of a text's block hold its length, its holders and the name of a row"
);

/// Every row that keeps a key is one of a table of at most [`MAX_SLOTS`](crate::slot_map::MAX_SLOTS):
/// the peers' numbers, declarations and interests, and the session's own.
const KEYED_TABLES: usize = 15;

const _: () = assert!(
    KEYED_TABLES * crate::slot_map::MAX_SLOTS <= (u32::MAX / HOLDER) as usize,
    "a key has more rows than its block counts holders"
);

/// The most bytes of blocks an arena of keys holds: every offset and length is a `u32`, and the
/// largest `u32` marks no block.
pub const MAX_KEY_ARENA_BYTES: usize = (u32::MAX - BLOCK_ALIGN as u32) as usize;

/// Where a held block's length starts in its length word: below it the block's kind
/// ([`BlockKind`]) and its slack granules (`held_word`).
const LEN_SHIFT: u32 = 3;

/// The longest key a block's length word records (`held_word`).
const MAX_KEY_LEN: usize = (u32::MAX >> LEN_SHIFT) as usize;

/// `BLOCK_ALIGN` as a shift: a count of granules shifted by it is their bytes.
const GRANULE_SHIFT: u32 = 2;

/// What a block's header and bytes are rounded up by before [`GRANULE_MASK`] cuts them.
const ROUND_UP: usize = BLOCK_HEADER + BLOCK_ALIGN - 1;

/// The bits of a length that are whole granules.
const GRANULE_MASK: usize = !(BLOCK_ALIGN - 1);

const _: () = assert!(
    BLOCK_ALIGN == 1 << GRANULE_SHIFT && MIN_BLOCK - (BLOCK_ALIGN as u32) < 4 * BLOCK_ALIGN as u32,
    "a held block's slack is at most three granules, which the length word's two low bits count"
);

/// The length word of a held block: the length `len` of the bytes it keeps, its `kind`
/// ([`BlockKind`]), and the `slack` bytes the block holds past its own (a free block's remainder
/// too short to be a block of its own), counted in granules in the two low bits. A walk of the
/// blocks reads each block's length and kind from it ([`KeySpace::kept`]).
const fn held_word(len: u32, kind: BlockKind, slack: u32) -> u32 {
    (len << LEN_SHIFT) | kind.bits() | (slack >> GRANULE_SHIFT)
}

/// The length of the bytes the held block whose length word is `word` keeps.
const fn held_len(word: u32) -> u32 {
    let len = word >> LEN_SHIFT;
    if BlockKind::is_text(word) {
        len & MAX_TEXT_LEN as u32
    } else {
        len
    }
}

/// The bytes of a held block whose length word is `word`.
const fn held_bytes(word: u32) -> u32 {
    // The length is below 2^29 and the slack at most three granules: neither sum wraps.
    let own = held_len(word).wrapping_add(ROUND_UP as u32) & GRANULE_MASK as u32;
    own.wrapping_add((word & 3) << GRANULE_SHIFT)
}

/// The bytes a key of `len` bytes takes as a block: its header and its bytes, rounded up to
/// [`BLOCK_ALIGN`]. `None` past [`MAX_KEY_ARENA_BYTES`].
pub const fn block_bytes(len: usize) -> Option<usize> {
    match len.checked_add(ROUND_UP) {
        Some(up) if up & GRANULE_MASK <= MAX_KEY_ARENA_BYTES => Some(up & GRANULE_MASK),
        _ => None,
    }
}

/// The lock an arena's owner keeps it behind, as the debug check of the arena reads it: where the lock lies, and the owner's
/// answer to whether the calling thread holds the lock that lies there.
#[cfg(debug_assertions)]
#[derive(Clone, Copy)]
pub(crate) struct OwnerLock {
    pub(crate) at: *const (),
    pub(crate) held_here: fn(*const ()) -> bool,
}

mod far;

use far::{FAR, NEAR_KEY_BYTES};

#[cfg(feature = "peer-row-pools")]
pub(crate) mod postings;
#[cfg(feature = "peer-row-pools")]
use postings::RowName;
#[cfg(feature = "peer-row-pools")]
pub use postings::MOST_FACES;

/// The far area of a key arena ([`far`]) as its state names it.
struct FarArea {
    /// The bytes past the near blocks.
    bytes: Cell<u32>,
    /// Whether its state is laid there ([`LAID`]), and below it how many texts the arena's blocks,
    /// near or far, keep of each class ([`class_of`]): a class of none is one no block is read for.
    /// The counts lie here, in the bytes the one flag would leave unused: an arena of near blocks
    /// alone has no area to name, and few blocks to walk.
    classes: Cell<u32>,
    /// How much of it is committed.
    #[cfg(wz_rows_late)]
    late: Cell<wz_heap::late_commit::LateRows>,
}

impl FarArea {
    /// The far area of an arena of `bytes` bytes of blocks, none in a build whose arenas are of near
    /// blocks alone.
    fn past_near(bytes: usize) -> [Self; FAR as usize] {
        core::array::from_fn(|_| Self {
            // At most `MAX_KEY_ARENA_BYTES`, a `u32`.
            bytes: Cell::new(bytes.saturating_sub(NEAR_KEY_BYTES) as u32),
            classes: Cell::new(0),
            #[cfg(wz_rows_late)]
            late: Cell::new(wz_heap::late_commit::LateRows::WHOLE),
        })
    }
}

/// The share of an arena, one part of so many, that is left to the keys of the session's own bound
/// ([`KeySpace::spares`]) by the longer keys of the peers and by the replies held back.
const KEYS_SHARE: usize = 4;

/// The share of an arena, one part of so many, that is left to the session's own keys whatever its
/// peers declare ([`KeySpace::left_by_peers`]): with as much for the joined keys, the most that leaves
/// the default arena what 65,535 keys of the length its limit's text names take.
const OWN_SHARE: usize = 32;

/// Whether an arena of the build may have far blocks, where bytes that are no key's lie
/// ([`KeySpace::apart`]).
#[cfg(feature = "storage-profile")]
pub(crate) const KEEPS_APART: bool = FAR;

/// The mark that says the far area's state is laid, above every class's count.
const LAID: u32 = 1 << 31;

/// The classes texts are counted in, and the bits of each one's count: as many as lie below
/// [`LAID`]. Few keys lie in few classes, and a count holds as many texts of one as an arena of a few
/// keys has.
const CLASSES: u32 = 10;
const COUNT_BITS: u32 = 3;

/// The most a class's count says, which it says from then on: how many more texts there were is not
/// known, so none that goes is counted off.
const UNCOUNTED: u32 = (1 << COUNT_BITS) - 1;

const _: () = assert!(CLASSES * COUNT_BITS < u32::BITS, "a count reaches the mark");

/// The class of a text, as where its count starts: made of its length and its last bytes, where the
/// keys of one program differ. A peer that sends keys of one class has each looked for as a build
/// that counts none looks for it.
#[inline]
fn class_of(text: &[u8]) -> u32 {
    let tail = match text.last_chunk::<4>() {
        Some(tail) => u32::from_le_bytes(*tail),
        None => text.last().copied().map_or(0, u32::from),
    };
    // The high half of the product, which every bit below reaches, as a share of the classes.
    let high = (tail ^ text.len() as u32).wrapping_mul(0x9E37_79B1) >> 16;
    (high.wrapping_mul(CLASSES) >> 16).wrapping_mul(COUNT_BITS)
}

/// How many texts `classes` counts of the class at `class`, [`UNCOUNTED`] for as many or more.
#[inline]
fn counted(classes: u32, class: u32) -> u32 {
    classes.wrapping_shr(class) & UNCOUNTED
}

/// How many of an arena's `bytes` bytes of blocks are near ones.
const fn near_bytes(bytes: usize) -> u32 {
    if FAR && bytes > NEAR_KEY_BYTES {
        NEAR_KEY_BYTES as u32
    } else {
        bytes as u32
    }
}

/// The state of a key arena, kept at the start of the span it was lent.
struct KeyStore {
    /// The first byte of the blocks, aligned to [`BLOCK_ALIGN`].
    blocks: NonNull<u8>,
    /// How many bytes of near blocks there are.
    bytes: u32,
    /// The far area past them, in a build whose arenas may have one.
    far: [FarArea; FAR as usize],
    /// Where the bump area starts: no block lies at or past it.
    top: Cell<u32>,
    /// The free block of the lowest address, or [`NIL`].
    free: Cell<u32>,
    /// The bytes of the blocks that hold a key.
    used: Cell<u32>,
    /// The most `used` has been.
    peak: Cell<u32>,
    /// The keys refused for want of room.
    refused: Cell<u32>,
    /// The lock the arena's owner keeps it behind ([`KeySpace::guard_by_owner_lock`]), `None` for
    /// an arena no lock guards. Written before a second thread reaches the arena, or by its owner
    /// alone, so every read of it finds it written.
    #[cfg(debug_assertions)]
    guard: Cell<Option<OwnerLock>>,
    /// Whether that lock is held now, by any thread.
    #[cfg(debug_assertions)]
    held: AtomicBool,
    /// The longest key the arena keeps: the session's `MAX_KEYEXPR_BYTES` its creator lent the
    /// arena with ([`Arena::lend_keys`]), as its snapshot keeps it: in no word where the build fixes
    /// the bound ([`Self::longest`]).
    longest: [u32; <crate::limits::MaxKeyexprBytes as crate::limit_binding::LimitSpec>::HELD],
    /// The directory of where the rows the session's peers write lie, once the session lent them
    /// ([`KeySpace::keep_peer_rows`]): what a table of a face, which holds this arena, reaches its
    /// rows through, so it holds no pointer of its own to them.
    #[cfg(feature = "peer-row-pools")]
    peer_rows: Cell<Option<NonNull<crate::peer_tables::PeerSpaces>>>,
    /// Where the key of the first of the session's own entities lies, and the bytes from one to the
    /// next, once a token of its own says one (`ArenaBytes::keep_own_rows`).
    #[cfg(feature = "peer-row-pools")]
    own_first: Cell<Option<NonNull<u8>>>,
    #[cfg(feature = "peer-row-pools")]
    own_step: Cell<i32>,
}

impl KeyStore {
    /// The longest key the arena keeps.
    #[inline]
    fn longest(&self) -> crate::limits::MaxKeyexprBytesHeld {
        crate::limits::MaxKeyexprBytesHeld::in_words(&self.longest, 0)
    }

    /// The words `longest` is kept in.
    fn longest_words(
        longest: crate::limits::MaxKeyexprBytesHeld,
    ) -> [u32; <crate::limits::MaxKeyexprBytes as crate::limit_binding::LimitSpec>::HELD] {
        let mut words =
            [0; <crate::limits::MaxKeyexprBytes as crate::limit_binding::LimitSpec>::HELD];
        longest.keep_in(&mut words, 0);
        words
    }

    /// Fail at once, in a build with debug assertions, when a key of an arena its owner's lock
    /// guards is made, shared or let go of by a thread that does not hold that lock: the counts are
    /// cells, and a thread that touches them outside the lock races the one that holds it. The
    /// owner's mark says whether any thread holds the lock, and the owner's answer for the calling
    /// thread whether this one does, so a thread that runs beside the holder fails too, on the run
    /// that takes the path, not only on one whose timing a race detector sees.
    #[inline]
    fn assert_owner_lock(&self) {
        #[cfg(debug_assertions)]
        if let Some(lock) = self.guard.get() {
            assert!(
                self.held.load(Ordering::Relaxed) && (lock.held_here)(lock.at),
                "a key of an arena its owner's lock guards was touched with that lock not held"
            );
        }
    }

    /// Header word `word` of the block at `at`. Read and written as one, for the length word of a
    /// text's block is read by who holds a key past the owner's lock ([`ArenaBytes::as_bytes`]) while
    /// the lock's holder changes the row the same word names.
    fn word(&self, at: u32, word: u32) -> u32 {
        self.word_at(at, word).load(Ordering::Relaxed)
    }

    /// Where [`Self::word`] lies.
    fn word_at(&self, at: u32, word: u32) -> &AtomicU32 {
        // SAFETY: every block lies below `top`, inside the blocks, and starts on a multiple of
        // `BLOCK_ALIGN` from their aligned start, so its header's words are in bounds and aligned; the
        // arena's bytes are its own, and a header's are read and written as these alone.
        unsafe {
            AtomicU32::from_ptr(
                self.blocks
                    .as_ptr()
                    .add(at as usize)
                    .cast::<u32>()
                    .add(word as usize),
            )
        }
    }

    /// Write header word `word` of the block at `at`.
    fn set_word(&self, at: u32, word: u32, value: u32) {
        self.word_at(at, word).store(value, Ordering::Relaxed);
    }

    /// The first of the rows that say the text of the held block at `at`.
    #[cfg(feature = "peer-row-pools")]
    fn head(&self, at: u32) -> RowName {
        let high = self.word(at, SIZE) >> HEAD_HIGH_SHIFT;
        RowName::of_bits((high << HEAD_LOW_BITS) | (self.word(at, LINK) & HEAD_LOW))
    }

    /// Have the held block of a text at `at` name `first` as the first of its rows.
    #[cfg(feature = "peer-row-pools")]
    fn set_head(&self, at: u32, first: RowName) {
        let (size, link) = (self.word(at, SIZE), self.word(at, LINK));
        debug_assert!(
            BlockKind::is_text(size),
            "bytes no one reads as text have no row"
        );
        let size = size & ((1 << HEAD_HIGH_SHIFT) - 1);
        let high = (first.bits() >> HEAD_LOW_BITS) << HEAD_HIGH_SHIFT;
        self.set_word(at, SIZE, size | high);
        self.set_word(at, LINK, (link & !HEAD_LOW) | (first.bits() & HEAD_LOW));
    }

    /// Where the keys of the peers' declarations lie, if the session lent them.
    #[cfg(feature = "peer-row-pools")]
    fn declared_keys(&self) -> Option<postings::KeysAt> {
        let rows = self.peer_rows.get()?;
        // SAFETY: `KeySpace::keep_peer_rows`'s contract: the directory lives as long as the arena
        // is used and is not written again.
        unsafe { rows.as_ref() }.declared_keys()
    }

    /// One more holder of the held block at `at`. A count at its largest stays there, the block kept
    /// for good, rather than wrap to none.
    fn hold_more(&self, at: u32) {
        let word = self.word(at, LINK);
        if word < !HEAD_LOW {
            self.set_word(at, LINK, word.wrapping_add(HOLDER));
        }
    }

    /// The `len` bytes of the key the held block at `at` keeps.
    fn text(&self, at: u32, len: u32) -> &[u8] {
        // SAFETY: a held block holds its header and its key's `len` bytes after it, inside the
        // blocks, which nothing writes while a holder of the block lives.
        unsafe {
            core::slice::from_raw_parts(
                self.blocks.as_ptr().add(at as usize).add(BLOCK_HEADER),
                len as usize,
            )
        }
    }

    /// Count the text of the held block at `at`, which keeps `len` bytes, among those of its class: one
    /// more as the block is made, or one fewer as it goes.
    #[inline(always)]
    fn count_text(&self, at: u32, len: u32, more: bool) {
        let Some(far) = self.far.first() else {
            return;
        };
        let (classes, class) = (far.classes.get(), class_of(self.text(at, len)));
        if counted(classes, class) == UNCOUNTED {
            cold_path();
            return;
        }
        let one = 1u32.wrapping_shl(class);
        far.classes.set(if more {
            classes.wrapping_add(one)
        } else {
            debug_assert_ne!(counted(classes, class), 0, "a text goes that none counted");
            classes.wrapping_sub(one)
        });
    }

    /// Make `to` follow `prev` in the free list, or head it when `prev` is [`NIL`].
    fn link(&self, prev: u32, to: u32) {
        if prev == NIL {
            self.free.set(to);
        } else {
            self.set_word(prev, LINK, to);
        }
    }

    /// The block at `at` with the header of one of `kind` that keeps `len` bytes, its bytes `slack`
    /// more than such a block takes, for one holder.
    #[inline]
    fn hold(&self, at: u32, len: u32, kind: BlockKind, slack: u32) {
        self.set_word(at, SIZE, held_word(len, kind, slack));
        self.set_word(at, LINK, HOLDER);
    }

    /// A block of `kind` that keeps `len` bytes, held once, and the `need` bytes it takes at the start
    /// of the bump area, or `None` when that does not hold it.
    #[inline]
    fn take_top(&self, need: u32, len: u32, kind: BlockKind) -> Option<(u32, u32)> {
        let top = self.top.get();
        // `top` is never past `bytes`, so the difference is exact and the sum fits.
        if self.bytes.wrapping_sub(top) < need {
            return None;
        }
        self.top.set(top.wrapping_add(need));
        self.hold(top, len, kind, 0);
        Some((top, need))
    }

    /// [`Self::take_top`] of an arena with a free block, whose first that holds the bytes is taken
    /// before the bump area is, or of one whose near blocks do not hold them. One that is of no free
    /// block leaves `keep` bytes, in the far area where the arena has one, that no block has reached.
    #[cold]
    #[inline(never)]
    fn take_past_top(
        &self,
        need: u32,
        len: u32,
        kind: BlockKind,
        keep: usize,
    ) -> Option<(u32, u32)> {
        let (mut prev, mut at) = (NIL, self.free.get());
        while at != NIL {
            let (size, next) = (self.word(at, SIZE), self.word(at, LINK));
            let Some(rest) = size.checked_sub(need) else {
                (prev, at) = (at, next);
                continue;
            };
            let slack = if rest >= MIN_BLOCK {
                // The block ends inside the blocks, so its first `need` bytes do too.
                let tail = at.wrapping_add(need);
                self.set_word(tail, SIZE, rest);
                self.set_word(tail, LINK, next);
                self.link(prev, tail);
                0
            } else {
                self.link(prev, next);
                rest
            };
            self.hold(at, len, kind, slack);
            return Some((at, need.wrapping_add(slack)));
        }
        // `top` is never past `bytes`, so the difference is exact.
        let near = self.bytes.wrapping_sub(self.top.get()) as usize;
        let top = if (need as usize).saturating_add(keep.saturating_sub(self.far_room())) <= near {
            self.take_top(need, len, kind)
        } else {
            None
        };
        top.or_else(|| FAR.then(|| self.take_far(len, kind, keep)).flatten())
    }

    /// Count the `size` bytes of a block just held.
    #[inline(always)]
    fn took(&self, size: u32) {
        // `used` counts held blocks, which lie inside the `u32` bytes of blocks: it does not wrap.
        let used = self.used.get().wrapping_add(size);
        self.used.set(used);
        self.peak.set(self.peak.get().max(used));
    }

    /// Give back the held block at `at`, whose last holder just went: the bytes `used` counts, the
    /// text its class counts and the block itself. Cold and apart from [`KeyRef`]'s drop, as `Arc`
    /// keeps its `drop_slow`: a drop that leaves a holder behind is the count's exchange alone,
    /// with no frame for the merge walk of [`Self::give_back`].
    #[cold]
    #[inline(never)]
    fn release(&self, at: u32) {
        // The block is one `used` counts, by the bytes it took.
        let counts = |size| self.used.set(self.used.get().wrapping_sub(size));
        let word = self.word(at, SIZE);
        if FAR && BlockKind::is_text(word) {
            self.count_text(at, held_len(word), false);
        }
        if FAR && at >= self.bytes {
            counts(self.release_far(at));
            return;
        }
        let size = held_bytes(word);
        counts(size);
        self.give_back(at, size);
    }

    /// Give the block of `size` bytes at `at` back: into the free list in address order, merged
    /// with a free block on either side, and to the bump area when it ends where that starts.
    fn give_back(&self, at: u32, mut size: u32) {
        // The free blocks around `at`: `before` the last below it, with the one before that, and
        // `after` the first above it.
        let (mut before_prev, mut before, mut after) = (NIL, NIL, self.free.get());
        while after != NIL && after < at {
            before_prev = before;
            before = after;
            after = self.word(after, LINK);
        }
        let (mut start, mut prev) = (at, before);
        // Every sum below is of a block and the bytes after it inside the blocks, so none wraps.
        if after != NIL && at.wrapping_add(size) == after {
            size = size.wrapping_add(self.word(after, SIZE));
            after = self.word(after, LINK);
        }
        if before != NIL && before.wrapping_add(self.word(before, SIZE)) == at {
            start = before;
            size = size.wrapping_add(self.word(before, SIZE));
            prev = before_prev;
        }
        if start.wrapping_add(size) == self.top.get() {
            // No free block lies above one that ends where the bump area starts.
            debug_assert_eq!(after, NIL, "a free block above the bump area's start");
            self.top.set(start);
            self.link(prev, NIL);
        } else {
            self.set_word(start, SIZE, size);
            self.set_word(start, LINK, after);
            self.link(prev, start);
        }
    }
}

/// A key refused for want of room in the key arena: no free block holds it, and neither does
/// what is left of the bump area. Nothing was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeysExhausted {
    /// The bytes of the block the key asked for; `None` past [`MAX_KEY_ARENA_BYTES`].
    pub asked: Option<usize>,
}

impl fmt::Display for KeysExhausted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.asked {
            Some(asked) => write!(f, "no room for a key of {asked} bytes in the key arena"),
            None => f.write_str("a key past the key arena's address space"),
        }
    }
}

impl core::error::Error for KeysExhausted {}

/// What a key arena holds, as [`KeySpace::counts`] reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyCounts {
    /// The bytes of blocks the arena was lent.
    pub bytes: usize,
    /// The bytes of the blocks that hold a key now, headers included.
    pub used: usize,
    /// The most `used` has been.
    pub peak: usize,
    /// The bytes no block has ever reached since the arena was lent, or since the blocks above them
    /// were given back: the bump area.
    pub untouched: usize,
    /// The keys refused for want of room.
    pub refused: u32,
}

/// The key arena of a session, which makes its keys ([`Self::key`]). A handle: copies of it name
/// the same arena. Made by [`Arena::lend_keys`], by a [`KeyHead`] over blocks apart from it, or by a
/// [`KeyArena`] a value holds.
// Transparent over its pointer, so an `Option` of it is null for `None` and a table's
// [`LentKeys`] of all zero bytes is one handed no arena ([`ZeroEmpty`]).
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct KeySpace {
    store: NonNull<KeyStore>,
}

impl KeySpace {
    /// The bytes the arena's own state takes at the start of its span, a whole span of the arena.
    /// Rounded as [`Arena::span`] rounds; a state past the address space stops the build here.
    pub(crate) const STATE_BYTES: usize =
        core::mem::size_of::<KeyStore>().next_multiple_of(crate::bounded::ARENA_ALIGN);

    /// The bytes a key arena of `bytes` bytes of blocks takes in an [`Arena`]: its state and its
    /// blocks. `None` past [`MAX_KEY_ARENA_BYTES`] or the address space.
    pub const fn span_bytes(bytes: usize) -> Option<usize> {
        if bytes > MAX_KEY_ARENA_BYTES {
            return None;
        }
        match Arena::span(bytes) {
            Some(blocks) => blocks.checked_add(Self::STATE_BYTES),
            None => None,
        }
    }

    /// A key arena of `bytes` bytes of blocks at `blocks`, none of them taken, its state at
    /// `state`, that keeps keys of at most `longest` bytes ([`Self::holds_key`]): the two are one
    /// span where an arena lends them ([`Arena::lend_keys`]) and apart where a region keeps the
    /// state among the fields its open writes and its blocks past them ([`KeyHead`]).
    ///
    /// # Safety
    /// `state` and `blocks` are aligned to [`ARENA_ALIGN`](crate::bounded::ARENA_ALIGN); the
    /// state's `STATE_BYTES` from `state` and the `bytes` from `blocks` are valid for reads and
    /// writes, apart from each other, and used by nothing else for as long as any copy of the space
    /// or any key made from it lives; `bytes` is at most [`MAX_KEY_ARENA_BYTES`].
    pub(crate) unsafe fn over(
        state: NonNull<u8>,
        blocks: NonNull<u8>,
        bytes: usize,
        longest: crate::limits::MaxKeyexprBytesHeld,
    ) -> Self {
        const {
            assert!(
                core::mem::align_of::<KeyStore>() <= crate::bounded::ARENA_ALIGN,
                "the key arena's state asks for more alignment than an arena's spans start on"
            )
        };
        let store = state.cast::<KeyStore>();
        // SAFETY: the caller's contract: the state's place is aligned for it and its own, and the
        // blocks lie apart from it on the arena's alignment.
        unsafe {
            store.as_ptr().write(KeyStore {
                blocks,
                bytes: near_bytes(bytes),
                far: FarArea::past_near(bytes),
                top: Cell::new(0),
                free: Cell::new(NIL),
                used: Cell::new(0),
                peak: Cell::new(0),
                refused: Cell::new(0),
                #[cfg(debug_assertions)]
                guard: Cell::new(None),
                #[cfg(debug_assertions)]
                held: AtomicBool::new(false),
                longest: KeyStore::longest_words(longest),
                #[cfg(feature = "peer-row-pools")]
                peer_rows: Cell::new(None),
                #[cfg(feature = "peer-row-pools")]
                own_first: Cell::new(None),
                #[cfg(feature = "peer-row-pools")]
                own_step: Cell::new(0),
            });
        }
        Self { store }
    }

    /// Whether the arena keeps a key of `len` bytes: at most the session's `MAX_KEYEXPR_BYTES` it
    /// was lent with. The value is compared even where the build fixes it, because on the lent
    /// policy no row is a buffer that would refuse a longer key by itself: the arena is the bound.
    pub fn holds_key(&self, len: usize) -> bool {
        self.store().longest().get().admits(len)
    }

    /// Whether a block of `len` bytes leaves a quarter of the arena to the keys.
    fn spares(&self, len: usize) -> bool {
        self.leaves(len, self.counts().bytes / KEYS_SHARE)
    }

    /// Whether a block of `len` bytes leaves `left` bytes of the arena no block holds.
    #[cold]
    #[inline(never)]
    fn leaves(&self, len: usize, left: usize) -> bool {
        let KeyCounts { bytes, used, .. } = self.counts();
        block_bytes(len).is_some_and(|need| used.saturating_add(need) <= bytes.saturating_sub(left))
    }

    /// The bytes a peer's block leaves free, and in one piece where it reaches past the blocks before it:
    /// the session's own share ([`OWN_SHARE`]) and what the joined keys may take still. Two
    /// known rules: a trunk reservation, which refuses the calls of one kind while no more than so many
    /// places are free, so nothing counts whose a block is, which one that both hold has no answer to; and
    /// the wilderness preservation of an allocator (Korn and Vo, 1985), which keeps its last bytes for what
    /// no other place holds.
    fn left_by_peers(&self) -> usize {
        (self.counts().bytes / OWN_SHARE).saturating_add(self.store().joined_room())
    }

    /// The bytes a peer's key of `len` leaves free: a quarter past [`Self::unshared`], else
    /// [`Self::left_by_peers`].
    fn left_by_key(&self, len: usize) -> usize {
        if !self.holds_key(len) && len > self.unshared() {
            self.counts().bytes / KEYS_SHARE
        } else {
            self.left_by_peers()
        }
    }

    /// The longest key of a peer's that leaves the session's own no more than their share
    /// ([`Self::left_by_key`]): four times as long as those.
    fn unshared(&self) -> usize {
        let own = self.store().longest().get().most();
        own.map_or(0, |own| own.saturating_mul(4))
    }

    /// Count a key refused for want of room.
    #[cold]
    fn refuse(&self) {
        let refused = &self.store().refused;
        refused.set(refused.get().wrapping_add(1));
    }

    /// A peer's `text` kept as [`Self::key`] keeps one: the block that keeps it already, or a new one
    /// where that leaves the session what is its own ([`Self::left_by_key`]).
    #[inline(never)]
    fn peer_key(&self, text: &str) -> Result<KeyRef, KeyUnkept> {
        let found = self.find(text);
        if !found.is_kept() && !self.leaves(text.len(), self.left_by_key(text.len())) {
            self.refuse();
            return Err(KeyUnkept::NoRoom);
        }
        self.key_leaving(found, self.left_by_peers())
            .map_err(|_| KeyUnkept::NoRoom)
    }

    /// The key a peer names by `base`, the key of an id, and `rest`, what its message says after the
    /// id, joined at its own length in room of the joined keys' own ([`KeyStore::take_joined`]), so none
    /// keeps a declaration out for as long as it stands; in an arena of near blocks alone, in what
    /// spares the keys their quarter. `None`, counted as a refused key is, where there is none.
    #[cold]
    #[inline(never)]
    pub(crate) fn joined(&self, base: &str, rest: &str) -> Option<LongKey> {
        if rest.is_empty() {
            // The key of the id itself is kept already: held once more, it takes no room.
            if let Some(key) = self.kept(base) {
                return Some(LongKey::holding(&key));
            }
        }
        let store = self.store();
        store.assert_owner_lock();
        let len = base.len().saturating_add(rest.len());
        let taken = if len > MAX_KEY_LEN {
            None
        } else if FAR && store.far.first().is_some_and(|far| far.bytes.get() != 0) {
            // Neither is past `MAX_KEY_LEN`, a `u32`.
            store.take_joined(len as u32, self.unshared().min(MAX_KEY_LEN) as u32)
        } else {
            block_bytes(len)
                .filter(|_| self.spares(len))
                .and_then(|need| {
                    let keep = self.left_by_peers();
                    store.take_past_top(need as u32, len as u32, BlockKind::BYTES, keep)
                })
        };
        let Some((at, size)) = taken else {
            self.refuse();
            return None;
        };
        store.took(size);
        // SAFETY: the block at `at` holds its header and at least `len` bytes after it, the sum of the
        // two lengths, and neither text lies in a block no one held.
        unsafe {
            let to = store.blocks.as_ptr().add(at as usize).add(BLOCK_HEADER);
            core::ptr::copy_nonoverlapping(base.as_ptr(), to, base.len());
            core::ptr::copy_nonoverlapping(rest.as_ptr(), to.add(base.len()), rest.len());
        }
        Some(LongKey::of_text(ArenaBytes::of(self.store, at)))
    }

    /// Give back `key`, one the arena made ([`LongKey`]).
    #[cold]
    pub(crate) fn give_back(&self, key: LongKey) {
        let LongKey(block) = key;
        assert!(block.is_of(self), "a key given back to another arena");
        let (store, at) = (self.store(), block.at);
        // A joined key is bytes, held by this alone; a text is a row's key held once more.
        let joined =
            FAR && at != NIL && at >= store.bytes && !BlockKind::is_text(store.word(at, SIZE));
        let before = store.used.get();
        drop(core::mem::ManuallyDrop::into_inner(block));
        if joined {
            store.joined_went(before.wrapping_sub(store.used.get()));
        }
    }

    /// Whether the arena holds one more key of the longest it is sure to keep, a peer's among them, in
    /// the bytes no block of it has reached, beside what a peer's leaves free ([`Self::left_by_peers`]):
    /// the room its keys left between them is not looked through.
    /// That is as long as a message's, and never more than a session of so small an arena can hold
    /// beside its own. An arena with no bound on a key holds not every one.
    #[cfg(wz_owes_interest)]
    #[inline(never)]
    pub(crate) fn holds_any(&self) -> bool {
        let store = self.store();
        store.assert_owner_lock();
        let Some(own) = store.longest().get().most() else {
            return false;
        };
        let longest =
            if crate::caps::PEER_KEYS_RUN_LONGER && store.longest().admits_peer_key(usize::MAX) {
                let most = (self.counts().bytes / KEYS_SHARE).min(u16::MAX as usize);
                most.max(self.unshared())
            } else {
                own
            };
        let Some(need) = block_bytes(longest) else {
            return false;
        };
        let left = self.left_by_peers();
        let beside = need.saturating_add(left.saturating_sub(store.far_room()));
        // `top` is never past `bytes`, so the difference is exact.
        (store.bytes.wrapping_sub(store.top.get()) as usize >= beside
            || FAR && store.far_spares(longest, left))
            && self.leaves(longest, self.left_by_key(longest))
    }

    /// `len` bytes of the arena for bytes that are no key's, unwritten and the caller's until it gives
    /// them back ([`Self::give_apart`]); `None` where the arena has none to spare. They lie in the far
    /// blocks alone, so no walk of the near ones passes them, and a quarter of the arena is left to
    /// the keys whatever is asked here, the session's own share of it in one piece
    /// ([`Self::left_by_peers`]), so none of such bytes keeps out a key that quarter holds.
    #[cfg(feature = "storage-profile")]
    #[cold]
    #[inline(never)]
    pub(crate) fn apart(&self, len: usize) -> Option<NonNull<u8>> {
        if !FAR || len > MAX_KEY_LEN {
            return None;
        }
        let store = self.store();
        store.assert_owner_lock();
        if !self.spares(len) {
            return None;
        }
        let (at, size) = store.take_far(len as u32, BlockKind::BYTES, self.left_by_peers())?;
        store.took(size);
        // SAFETY: the block at `at` holds its header and at least `len` bytes after it.
        Some(unsafe { store.blocks.add(at as usize).add(BLOCK_HEADER) })
    }

    /// Give back bytes [`Self::apart`] handed out.
    ///
    /// # Safety
    /// `at` is what `apart` of this arena handed out, given back once, and read no more.
    #[cfg(feature = "storage-profile")]
    pub(crate) unsafe fn give_apart(&self, at: NonNull<u8>) {
        let store = self.store();
        store.assert_owner_lock();
        let into = (at.as_ptr() as usize).wrapping_sub(store.blocks.as_ptr() as usize);
        store.release(into.wrapping_sub(BLOCK_HEADER) as u32);
    }

    /// The arena's state.
    fn store(&self) -> &KeyStore {
        // SAFETY: `over`'s contract: the state lives for as long as this handle does.
        unsafe { self.store.as_ref() }
    }

    /// `bytes` no one reads as text (a schema) kept in the arena, for a row to hold: a block of
    /// their own, or none for no bytes. Refused, taking nothing and counted, when no free block
    /// and not the bump area holds them. The block is of the bytes' kind, so a key's text is never
    /// found in it ([`Self::kept`]); a key's text is kept by [`Self::key`] alone.
    pub fn bytes(&self, held: &[u8]) -> Result<ArenaBytes, KeysExhausted> {
        self.block(held, BlockKind::BYTES, 0)
    }

    /// A block of `kind` holding `held`, or none for no bytes: what [`Self::bytes`] and
    /// [`Self::key`] keep their bytes in. It leaves `keep` bytes as `take_past_top` of the arena's state
    /// does. Out of line: a build whose bound on a key is a constant
    /// leaves its callers small enough that the body was copied into each of them.
    #[inline(never)]
    fn block(
        &self,
        held: &[u8],
        kind: BlockKind,
        keep: usize,
    ) -> Result<ArenaBytes, KeysExhausted> {
        self.block_of(held.len(), kind, keep, |at| {
            // SAFETY: `at` starts `held.len()` writable bytes of the arena's blocks, which the
            // bytes handed in are none of.
            unsafe { core::ptr::copy_nonoverlapping(held.as_ptr(), at, held.len()) }
        })
    }

    /// `len` zero bytes of the arena for one row to hold and write (`ByteBacking::room`), a block
    /// of the bytes' kind, or none for no bytes; refused and counted as [`Self::bytes`] is.
    #[cfg(feature = "filter-room")]
    pub fn room(&self, len: usize) -> Result<ArenaBytes, KeysExhausted> {
        self.block_of(len, BlockKind::BYTES, 0, |at| {
            // SAFETY: `at` starts `len` writable bytes of the arena's blocks.
            unsafe { core::ptr::write_bytes(at, 0, len) }
        })
    }

    /// A block of `kind` of `len` bytes, which `write` writes where they start, or none, writing
    /// nothing, for no bytes.
    fn block_of(
        &self,
        len: usize,
        kind: BlockKind,
        keep: usize,
        write: impl FnOnce(*mut u8),
    ) -> Result<ArenaBytes, KeysExhausted> {
        if len == 0 {
            cold_path();
            return Ok(ArenaBytes::of(self.store, NIL));
        }
        let store = self.store();
        store.assert_owner_lock();
        let refused = |asked: Option<usize>| {
            self.refuse();
            KeysExhausted { asked }
        };
        // The length first: the bytes of a block of one not past the bound are never too many.
        let most = if BlockKind::is_text(kind.bits()) {
            MAX_TEXT_LEN
        } else {
            MAX_KEY_LEN
        };
        let Some(need) = (len <= most).then(|| block_bytes(len)).flatten() else {
            return Err(refused(None));
        };
        // The bump area's own block lies in one run of code, every other in a body of its own.
        let (need32, len32) = (need as u32, len as u32);
        let top = match store.free.get() {
            NIL if keep == 0 => store.take_top(need32, len32, kind),
            _ => None,
        };
        let taken = top.or_else(|| store.take_past_top(need32, len32, kind, keep));
        let Some((at, size)) = taken else {
            return Err(refused(Some(need)));
        };
        store.took(size);
        // SAFETY: the block at `at` holds its header and at least `len` bytes after it, inside the
        // blocks, and no key reads them until this one is made.
        write(unsafe { store.blocks.as_ptr().add(at as usize).add(BLOCK_HEADER) });
        if FAR && BlockKind::is_text(kind.bits()) {
            store.count_text(at, len as u32, true);
            if at >= store.bytes {
                cold_path();
                store.index_far(at);
            }
        }
        Ok(ArenaBytes::of(self.store, at))
    }

    /// The text of the key a holder keeps apart ([`KeyRef::into_raw`], [`KeyRef::hold_apart`]),
    /// read where its block lies. Read on any thread: nothing writes a block while it has a
    /// holder, and reading takes no count.
    ///
    /// # Safety
    /// `at` and `len` are what `into_raw` gave for a key of this arena, whose holder they still
    /// are for as long as the text is read.
    pub unsafe fn held_text(&self, at: u32, len: u32) -> &str {
        if at == NIL {
            return "";
        }
        // SAFETY: the caller's contract: the block is held, so it holds the `len` bytes of the
        // `str` it was made from and nothing writes them.
        unsafe { core::str::from_utf8_unchecked(self.store().text(at, len)) }
    }

    /// Keep the arena behind its owner's one lock from now on, the lock that lies at `at`: in a
    /// build with debug assertions a key of it made, shared or let go of while the owner has not
    /// marked the lock held ([`Self::owner_lock_taken`]), or on a thread for which `held_here`
    /// answers that it does not hold the lock at `at`, fails at once. A path that lets go of a
    /// row's key after the lock is let go of so fails every test that takes it rather than racing
    /// a holder of the lock. `held_here` answers `true` where the owner cannot tell, which leaves
    /// the mark to answer alone. Nothing is kept or checked in a build without debug assertions.
    pub fn guard_by_owner_lock(&self, at: *const (), held_here: fn(*const ()) -> bool) {
        #[cfg(debug_assertions)]
        self.store().guard.set(Some(OwnerLock { at, held_here }));
        #[cfg(not(debug_assertions))]
        let _ = (at, held_here);
    }

    /// The owner holds the arena alone from here on, with no lock (its state is being let go of,
    /// through an exclusive borrow): no other thread reaches it, so nothing is checked.
    pub fn owner_alone(&self) {
        #[cfg(debug_assertions)]
        self.store().guard.set(None);
    }

    /// The owner took the lock that guards the arena.
    #[inline]
    pub fn owner_lock_taken(&self) {
        #[cfg(debug_assertions)]
        self.store().held.store(true, Ordering::Relaxed);
    }

    /// The owner is letting go of the lock that guards the arena.
    #[inline]
    pub fn owner_lock_released(&self) {
        #[cfg(debug_assertions)]
        self.store().held.store(false, Ordering::Relaxed);
    }

    /// Name `rows`, the session's directory of where its peers' rows lie, from now on: what
    /// [`Self::peer_rows`] reads for every table that holds this arena.
    ///
    /// # Safety
    /// `rows` points at a directory written in the same arena's memory as this key arena, alive and
    /// not written again for as long as any copy of this space lives.
    #[cfg(feature = "peer-row-pools")]
    pub(crate) unsafe fn keep_peer_rows(&self, rows: NonNull<crate::peer_tables::PeerSpaces>) {
        self.store().peer_rows.set(Some(rows));
    }

    /// `read` of the session's directory of where its peers' rows lie, if the session lent them.
    #[cfg(feature = "peer-row-pools")]
    pub(crate) fn peer_rows<R>(
        &self,
        read: impl FnOnce(&crate::peer_tables::PeerSpaces) -> R,
    ) -> Option<R> {
        let rows = self.store().peer_rows.get()?;
        // SAFETY: `keep_peer_rows`'s contract: the directory lives as long as this space and is not
        // written again, so a shared reference to it for the call is sound.
        Some(read(unsafe { rows.as_ref() }))
    }

    /// Leave the far blocks waiting in `walk`, which commits the block the arena's blocks lie `at`
    /// bytes into: a chunk of them is committed as the keys first reach it. `false` where the system
    /// refused the pages before them.
    ///
    /// # Safety
    /// The arena's blocks lie there in the walk's block, after every column walked before them, no
    /// key having been made; and no column of the block grows but under the lock that guards the
    /// arena.
    #[cfg(wz_rows_late)]
    pub unsafe fn leave_far(&self, walk: &mut wz_heap::late_commit::OpenCommit, at: usize) -> bool {
        let store = self.store();
        let Some(far) = store.far.first() else {
            return true;
        };
        let start = at.saturating_add(store.bytes as usize);
        // SAFETY: the caller's contract, the far blocks lying past the near ones; a byte is aligned
        // anywhere.
        let Some(late) = (unsafe { walk.column(start, 1, far.bytes.get() as usize, 0) }) else {
            return false;
        };
        far.late.set(late);
        true
    }

    /// How many bytes of blocks an arena of `bytes` walks and an open leaves to the first keys: the
    /// rest are addresses until a key no near block holds is kept.
    pub const fn near_bytes(bytes: usize) -> usize {
        near_bytes(bytes) as usize
    }

    /// What the arena holds now.
    pub fn counts(&self) -> KeyCounts {
        let store = self.store();
        let far = store.far.first().map_or(0, |far| far.bytes.get() as usize);
        KeyCounts {
            bytes: (store.bytes as usize).saturating_add(far),
            used: store.used.get() as usize,
            peak: store.peak.get() as usize,
            untouched: (store.bytes.saturating_sub(store.top.get()) as usize)
                .saturating_add(store.far_untouched()),
            refused: store.refused.get(),
        }
    }
}

impl fmt::Debug for KeySpace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("KeySpace").field(&self.counts()).finish()
    }
}

/// The key arena a table of the [`Lent`](crate::bounded::Lent) policy makes its rows' keys in
/// ([`Storage::Keys`](crate::bounded::Storage::Keys)): the session's [`KeySpace`], which the
/// table is handed with its rows, or none for a table made by `Default`, which keeps no key.
#[derive(Clone, Copy, Debug, Default)]
pub struct LentKeys(Option<KeySpace>);

impl LentKeys {
    /// The key arena the table keeps its keys in, if it was handed one.
    pub fn space(&self) -> Option<KeySpace> {
        self.0
    }
}

impl From<KeySpace> for LentKeys {
    fn from(keys: KeySpace) -> Self {
        Self(Some(keys))
    }
}

// SAFETY: `LentKeys` is an `Option` of a transparent `NonNull`, whose `None` is the null pointer:
// all zero bytes are the table handed no key arena, which holds nothing to give back.
unsafe impl ZeroEmpty for LentKeys {}

/// The proof that the calling thread holds the one lock that guards a key arena, for as long as it
/// is borrowed. A key held apart from every row of the arena ([`KeyRef::into_raw`]) is made a
/// holder again through it alone ([`Self::adopt`]), and a holder outside the rows asks the arena
/// for a key through it ([`Self::shared`]), so code with a [`KeySpace`] and no hold of its lock
/// cannot reach those counts. The lock's owner makes it from its own hold ([`Self::vouched`]) and
/// lends it no further: it borrows that hold, and it is neither `Send` nor `Sync`, so it never
/// reaches a thread that does not hold the lock.
pub struct KeysLocked<'a> {
    keys: &'a KeySpace,
    /// A hold of a lock is the thread's that took it.
    _held_here: PhantomData<*const ()>,
}

impl<'a> KeysLocked<'a> {
    /// The proof of a hold of the lock that guards `keys`, for `'a`.
    ///
    /// # Safety
    /// For all of `'a` the calling thread holds the one lock that guards `keys`
    /// ([`KeySpace::guard_by_owner_lock`]), or holds the arena alone, as its owner does once no
    /// lock guards it ([`KeySpace::owner_alone`]).
    pub unsafe fn vouched(keys: &'a KeySpace) -> Self {
        Self {
            keys,
            _held_here: PhantomData,
        }
    }

    /// The key whose text lies at `text`, `len` bytes, one of its block's holders again, under the
    /// hold this proves: the block is the one whose header lies just before the text, so a holder
    /// apart from the rows keeps the text's address alone, as a loan names it, and no place of its
    /// block beside it.
    ///
    /// # Safety
    /// `text` and `len` are the text of a key of this arena ([`KeyRef::as_str`] of a key kept
    /// apart by [`KeyRef::into_raw`]), whose holder they still are, and are not used again.
    pub unsafe fn adopt_text(&self, text: NonNull<u8>, len: usize) -> KeyRef {
        // An empty key takes no block; any other lies a header's bytes into its block.
        let at = match len {
            0 => NIL,
            _ => {
                // SAFETY: the caller's: the text lies in a block of this arena's blocks.
                let blocks = unsafe { self.keys.store.as_ref() }.blocks.as_ptr();
                // The caller's contract puts the text a header's bytes past its block's start, so
                // the differences do not wrap.
                (text.as_ptr() as usize)
                    .wrapping_sub(blocks as usize)
                    .wrapping_sub(BLOCK_HEADER) as u32
            }
        };
        // SAFETY: the place the key's `into_raw` gave, found again from its text.
        unsafe { self.adopt(at) }
    }

    /// `text` for a holder outside the arena's rows: the block the arena keeps it in already, one
    /// holder more, whoever holds it, or a block of its own; refused, taking nothing, as a row's
    /// key is (the session's `MAX_KEYEXPR_BYTES`, or no room).
    pub fn shared(&self, text: &str) -> Result<KeyRef, KeyUnkept> {
        KeyMaker::key(&LentKeys::from(*self.keys), text)
    }

    /// Give back `key`, which this arena made.
    pub fn give_back(&self, key: LongKey) {
        self.keys.give_back(key);
    }
}

/// A key of a peer's longer than the rows keys are copied into ([`MAX_KEYEXPR_BYTES`]), held at its own
/// length in the session's key arena past the hold of the lock that guards it: its text stands, whoever
/// lets go of the same key, until it is given back under the lock ([`KeysLocked::give_back`]), and
/// dropped otherwise its room is never given back.
///
/// [`MAX_KEYEXPR_BYTES`]: crate::caps::MAX_KEYEXPR_BYTES
#[derive(Debug)]
#[must_use = "its room goes back by `KeysLocked::give_back` alone"]
pub struct LongKey(core::mem::ManuallyDrop<ArenaBytes>);

impl LongKey {
    /// The key whose text `block` keeps, all of it.
    fn of_text(block: ArenaBytes) -> Self {
        Self(core::mem::ManuallyDrop::new(block))
    }

    /// `key` held once more, under the hold of the lock its holder has.
    #[cold]
    pub(crate) fn holding(key: &KeyRef) -> Self {
        Self::of_text(key.clone().into_bytes())
    }

    /// The key.
    pub fn as_str(&self) -> &str {
        // SAFETY: `Self::of_text` is given the bytes of a `str`, or of two on end.
        unsafe { core::str::from_utf8_unchecked(self.0.as_bytes()) }
    }
}

/// The place of a [`LongKey`] beside a row, which takes no byte where no key of a peer's is longer than
/// the row ([`PEER_KEYS_RUN_LONGER`](crate::caps::PEER_KEYS_RUN_LONGER)).
#[derive(Debug, Default)]
pub struct LongPlace([Option<LongKey>; crate::caps::PEER_KEYS_RUN_LONGER as usize]);

impl LongPlace {
    /// A place that holds none.
    pub const fn new() -> Self {
        Self([const { None }; crate::caps::PEER_KEYS_RUN_LONGER as usize])
    }

    /// The key held, if one is.
    #[inline]
    pub fn text(&self) -> Option<&str> {
        self.0.first()?.as_ref().map(LongKey::as_str)
    }

    /// Hold `key`, the place empty; `false` where there is none to hold.
    #[cold]
    pub fn put(&mut self, key: Option<LongKey>) -> bool {
        match (self.0.first_mut(), key) {
            (Some(place), Some(key)) => {
                debug_assert!(place.is_none(), "a long key is given back before the next");
                *place = Some(key);
                true
            }
            _ => false,
        }
    }

    /// The key held, for its room to be given back.
    #[inline]
    pub fn take(&mut self) -> Option<LongKey> {
        self.0.first_mut()?.take()
    }
}

/// The state of a key space whose blocks lie apart from it: the field a region of the build's shape
/// keeps among the fields its open writes, the space's blocks a row of the session's arena past
/// every row the open writes, so the keys' bytes are written as keys are made and the open writes
/// none of them (`KeySpace::over`).
///
/// All zero bytes are a space not yet opened ([`ZeroEmpty`]): its state is written once, by
/// [`Self::space_at`], when the session that holds it opens, and every key is made after.
#[repr(C, align(16))]
pub struct KeyHead {
    state: core::mem::MaybeUninit<[u8; KeySpace::STATE_BYTES]>,
}

impl KeyHead {
    /// Open the space whose state lies at `at` and whose `bytes` bytes of blocks lie at
    /// `blocks`, none of them taken, keeping keys of at most `longest` bytes: the handle the
    /// session's tables make their keys with. Made of the pointers and never of a reference, so
    /// the space and every key made from it reach the memory with the provenance they have, a
    /// region's block's where the state is a field of a region reached through its pointer alone.
    ///
    /// # Safety
    /// `at` is valid for reads and writes of the state, aligned for it and all zero bytes, as the
    /// region it is a field of is taken; `blocks` is aligned to
    /// [`ARENA_ALIGN`](crate::bounded::ARENA_ALIGN) and its `bytes` bytes, at most
    /// [`MAX_KEY_ARENA_BYTES`], are valid for reads and writes, apart from the state; for as long
    /// as the space or any key made from it lives, neither moves nor is given back, and both are
    /// reached only through the space.
    pub unsafe fn space_at(
        at: NonNull<Self>,
        blocks: NonNull<u8>,
        bytes: usize,
        longest: crate::limits::MaxKeyexprBytesHeld,
    ) -> KeySpace {
        const {
            assert!(
                core::mem::align_of::<Self>() == crate::bounded::ARENA_ALIGN,
                "a key space's state starts on the boundary an arena's spans start on"
            );
            assert!(
                core::mem::size_of::<Self>() == KeySpace::STATE_BYTES,
                "a key space's state is the span an arena would lend it"
            );
        }
        debug_assert!(
            bytes <= MAX_KEY_ARENA_BYTES,
            "a key arena's blocks are addressed by u32 offsets"
        );
        let store = at.cast::<KeyStore>();
        let state = store.as_ptr();
        // SAFETY: the caller's contract: the state's place is aligned for a `KeyStore` (the asserts
        // above) and valid for writes, and each field is written once through a pointer to it. The
        // fields not written are counts of zero and the peers' rows not lent, which their zero
        // bytes are; the owner's lock has no such promise of its layout, so it is written.
        unsafe {
            addr_of_mut!((*state).blocks).write(blocks);
            addr_of_mut!((*state).bytes).write(near_bytes(bytes));
            addr_of_mut!((*state).far).write(FarArea::past_near(bytes));
            addr_of_mut!((*state).free).write(Cell::new(NIL));
            addr_of_mut!((*state).longest).write(KeyStore::longest_words(longest));
            #[cfg(debug_assertions)]
            {
                addr_of_mut!((*state).guard).write(Cell::new(None));
                addr_of_mut!((*state).held).write(AtomicBool::new(false));
                let made = store.as_ref();
                assert!(
                    [&made.top, &made.used, &made.peak, &made.refused]
                        .iter()
                        .all(|count| count.get() == 0),
                    "a key space opens over a state of zero bytes"
                );
            }
        }
        KeySpace { store }
    }
}

// SAFETY: the state is `MaybeUninit`, valid as any bytes; a space not yet opened holds no key.
unsafe impl ZeroEmpty for KeyHead {}

/// A key arena a value holds as a field: its state and `BYTES` bytes of blocks inline, laid out
/// as [`Arena::lend_keys`] lays out the span it lends, so the blocks are managed by the same
/// [`KeySpace`] and no arena is planned or lent for them.
///
/// All zero bytes are an arena not yet opened ([`ZeroEmpty`]): its state is written once, by
/// [`Self::space`], when the session that holds it opens, and every key is made after.
#[repr(C, align(16))]
pub struct KeyArena<const BYTES: usize> {
    head: KeyHead,
    blocks: [core::mem::MaybeUninit<u8>; BYTES],
}

impl<const BYTES: usize> KeyArena<BYTES> {
    /// Open the arena, none of its blocks taken, keeping keys of at most `longest` bytes: the
    /// handle its session's tables make their keys with.
    ///
    /// # Safety
    /// For as long as the space or any key made from it lives, the arena neither moves nor is given
    /// back, and is reached only through the space; no key made from a space it gave before lives.
    pub unsafe fn space(&mut self, longest: crate::limits::MaxKeyexprBytesHeld) -> KeySpace {
        // SAFETY: the caller's contract, which is `space_of`'s.
        unsafe { self.space_of(BYTES, longest) }
    }

    /// [`Self::space`], its keys taking at most `bytes` of the arena's blocks: what a session's
    /// `KEY_ARENA_BYTES` states under the build's value, as an arena it lends from holds them.
    ///
    /// # Safety
    /// As [`Self::space`]'s.
    pub unsafe fn space_of(
        &mut self,
        bytes: usize,
        longest: crate::limits::MaxKeyexprBytesHeld,
    ) -> KeySpace {
        // SAFETY: the caller's contract, which is `space_at`'s for the arena referenced.
        unsafe { Self::space_at(NonNull::from(self), bytes, longest) }
    }

    /// [`Self::space_of`] of the arena at `at`, made of the pointer and never of a reference to the
    /// arena. Its state is written whole, so an arena opened before is opened anew.
    ///
    /// # Safety
    /// `at` is valid for reads and writes of the arena and aligned for it; otherwise as
    /// [`Self::space`]'s.
    pub unsafe fn space_at(
        at: NonNull<Self>,
        bytes: usize,
        longest: crate::limits::MaxKeyexprBytesHeld,
    ) -> KeySpace {
        const {
            assert!(
                BYTES <= MAX_KEY_ARENA_BYTES,
                "a key arena's blocks are addressed by u32 offsets"
            );
            assert!(
                match KeySpace::span_bytes(BYTES) {
                    Some(span) => span == core::mem::size_of::<Self>(),
                    None => false,
                },
                "a key arena is the span an arena would lend it"
            );
        }
        let at = at.as_ptr();
        // SAFETY: the caller's contract: the fields of the arena at `at`, projected from the
        // pointer; the blocks follow the state on the arena's alignment (`repr(C)`, the state a
        // whole span), apart from it, and the blocks given are at most `BYTES`.
        unsafe {
            KeySpace::over(
                NonNull::new_unchecked(addr_of_mut!((*at).head).cast::<u8>()),
                NonNull::new_unchecked(addr_of_mut!((*at).blocks).cast::<u8>()),
                bytes.min(BYTES),
                longest,
            )
        }
    }
}

// SAFETY: both fields are `MaybeUninit` or of them, valid as any bytes; an arena not yet opened
// holds no key.
unsafe impl<const BYTES: usize> ZeroEmpty for KeyArena<BYTES> {}

/// Lend each table `lines` describes, at `base`, its rows by `lend` as `counts` states, and join it
/// to the key arena `keys`: the one walk of a description, its rows lent from an arena
/// ([`lend_seqs`]).
///
/// # Safety
/// `lines` describes what lies at `base` and its seq lines are as [`lend_seqs`] requires; each of
/// its key lines is the offset from `base` of the [`LentKeys`] of a table that holds no key,
/// aligned for it; `keys` is the space of an arena that outlives every table so joined.
///
/// [`lend_seqs`]: crate::bounded::lend_seqs
pub unsafe fn lend_region<const MAX: usize>(
    base: NonNull<u8>,
    keys: KeySpace,
    lines: &RegionLines<MAX>,
    counts: &RowCounts,
    lend: &mut TableLender<'_>,
) {
    // SAFETY: the caller's contract for the seq lines.
    unsafe { crate::bounded::lend_seqs(base, lines.seq_lines(), counts, lend) };
    // SAFETY: the caller's contract for the key lines.
    unsafe { join_keys(base, keys, lines.key_lines()) };
}

/// Hand each table whose key handle lies at one of `at` from `base` the key arena `keys`.
///
/// # Safety
/// A [`LentKeys`] lies at each offset, aligned, and holds no key a table made.
unsafe fn join_keys(base: NonNull<u8>, keys: KeySpace, at: &[usize]) {
    for at in at {
        let held = base.as_ptr().wrapping_add(*at).cast::<LentKeys>();
        // SAFETY: the caller's contract; the handle is written through the raw pointer, so no
        // reference to the table that holds it is made.
        unsafe { held.write(LentKeys::from(keys)) };
    }
}

impl KeyMaker<KeyRef> for LentKeys {
    fn lends_rows(&self) -> bool {
        self.0.is_some()
    }

    /// Bytes past the session's `MAX_KEYEXPR_BYTES` the arena was lent with are refused before
    /// any room is asked ([`KeySpace::holds_key`]), as a row of the static policy refuses a key
    /// past its buffer; bytes the arena has no room for are refused and counted by the arena
    /// ([`KeyCounts::refused`]). A table handed no arena keeps none.
    fn bytes(&self, bytes: &[u8]) -> Result<ArenaBytes, KeyUnkept> {
        let Some(keys) = &self.0 else {
            return Err(KeyUnkept::NoRoom);
        };
        if !keys.holds_key(bytes.len()) {
            return Err(KeyUnkept::TooLong);
        }
        keys.bytes(bytes).map_err(|_| KeyUnkept::NoRoom)
    }

    /// The arena's room for them ([`KeySpace::room`]), and none in a table handed no arena.
    #[cfg(feature = "filter-room")]
    fn room(&self, len: usize) -> Result<ArenaBytes, KeyUnkept> {
        let keys = self.0.as_ref().ok_or(KeyUnkept::NoRoom)?;
        keys.room(len).map_err(|_| KeyUnkept::NoRoom)
    }

    #[cfg(feature = "storage-profile")]
    fn apart(&self, len: usize) -> Option<NonNull<u8>> {
        self.0.as_ref()?.apart(len)
    }

    #[cfg(feature = "storage-profile")]
    unsafe fn give_apart(&self, at: NonNull<u8>) {
        if let Some(keys) = &self.0 {
            // SAFETY: the caller's contract.
            unsafe { keys.give_apart(at) };
        }
    }

    #[cfg(wz_owes_interest)]
    fn holds_any(&self) -> bool {
        self.0.as_ref().is_some_and(KeySpace::holds_any)
    }

    /// The arena's one block for `text` ([`KeySpace::key`]), under the bound the arena was lent
    /// with. Out of line: the walk of the blocks and the new block's making are one body for every
    /// table that keeps a key, which each reaches by one call.
    #[inline(never)]
    fn key(&self, text: &str) -> Result<KeyRef, KeyUnkept> {
        let Some(keys) = &self.0 else {
            return Err(KeyUnkept::NoRoom);
        };
        if !keys.holds_key(text.len()) {
            return Err(KeyUnkept::TooLong);
        }
        keys.key(text).map_err(|_| KeyUnkept::NoRoom)
    }

    fn peer_key(&self, text: &str) -> Result<KeyRef, KeyUnkept> {
        let Some(keys) = &self.0 else {
            return Err(KeyUnkept::NoRoom);
        };
        if !keys.store().longest().admits_peer_key(text.len()) {
            return Err(KeyUnkept::TooLong);
        }
        keys.peer_key(text)
    }

    fn joined(&self, base: &str, rest: &str) -> Option<LongKey> {
        self.0.as_ref()?.joined(base, rest)
    }

    fn give_back(&self, key: LongKey) {
        if let Some(keys) = &self.0 {
            keys.give_back(key);
        }
    }

    type Found<'t> = Option<TextFound<'t>>;

    /// What the arena keeps of `text` ([`KeySpace::find`]): its block, one holder more, or none
    /// for a text it keeps no block of, which no row holds; nothing for a table handed no arena.
    fn lookup<'t>(&self, text: &'t str) -> Option<TextFound<'t>> {
        self.0.as_ref().map(|keys| keys.find(text))
    }

    /// The key of what [`Self::lookup`] found, under the bounds of [`Self::key`]: the block the
    /// arena keeps its text in, or a new block made with no second search of the blocks
    /// ([`KeySpace::key_found`]).
    fn key_found(&self, found: Option<TextFound<'_>>) -> Result<KeyRef, KeyUnkept> {
        let (Some(keys), Some(found)) = (&self.0, found) else {
            return Err(KeyUnkept::NoRoom);
        };
        if !keys.holds_key(found.text().len()) {
            return Err(KeyUnkept::TooLong);
        }
        keys.key_found(found).map_err(|_| KeyUnkept::NoRoom)
    }
}

/// Bytes a row holds in its session's key arena: where their block lies, whose header says how many
/// there are and no holder says again, read as bytes ([`Self::as_bytes`]); a clone shares the
/// block, which is given back when the last of them is dropped. The one holding of a block: a key is a view of it ([`KeyRef`]), and
/// bytes no one reads as text (an entity's schema) are held as they are.
pub struct ArenaBytes {
    store: NonNull<KeyStore>,
    /// The block, or [`NIL`] for no bytes, which take none.
    at: u32,
    /// The next of the rows that say the key, where a row keeps it and says one ([`postings`]).
    #[cfg(feature = "peer-row-pools")]
    link: Cell<postings::Link>,
}

const _: () = assert!(
    core::mem::size_of::<KeyRef>()
        == (core::mem::size_of::<usize>()
            + (1 + cfg!(feature = "peer-row-pools") as usize) * core::mem::size_of::<u32>())
        .next_multiple_of(core::mem::align_of::<usize>()),
    "a row's key says more than where its block lies and the next row on it"
);

impl ArenaBytes {
    /// The block at `at` of `store`, one holder of which this is from now on.
    fn of(store: NonNull<KeyStore>, at: u32) -> Self {
        Self {
            store,
            at,
            #[cfg(feature = "peer-row-pools")]
            link: Cell::default(),
        }
    }

    /// The state of the arena the block lies in.
    #[cfg(feature = "peer-row-pools")]
    fn store(&self) -> &KeyStore {
        // SAFETY: as `as_bytes`.
        unsafe { self.store.as_ref() }
    }

    /// The bytes, where their block holds them. Out of line: every reader of a key's text reads it
    /// here, and the store's bounds read inlined at each was a copy of them.
    #[inline(never)]
    pub fn as_bytes(&self) -> &[u8] {
        if self.at == NIL {
            return &[];
        }
        // SAFETY: bytes with a block point at a store that outlives them (`KeySpace::over`), and
        // their block holds as many bytes as its header says, the ones they were made from, which
        // nothing writes while a holder lives.
        let store = unsafe { self.store.as_ref() };
        store.text(self.at, held_len(store.word(self.at, SIZE)))
    }

    /// How many bytes there are, as their block says.
    fn len(&self) -> u32 {
        if self.at == NIL {
            return 0;
        }
        // SAFETY: as `as_bytes`.
        held_len(unsafe { self.store.as_ref() }.word(self.at, SIZE))
    }

    /// The bytes of the block held, header included; none for no bytes.
    pub fn block_bytes(&self) -> usize {
        if self.at == NIL {
            return 0;
        }
        // SAFETY: as `as_bytes`.
        held_bytes(unsafe { self.store.as_ref() }.word(self.at, SIZE)) as usize
    }

    /// Where the block lies and how many bytes it holds, taking no count.
    pub fn parts(&self) -> (u32, u32) {
        (self.at, self.len())
    }

    /// Whether the bytes are `space`'s: their block, if they have one, lies in that arena.
    pub fn is_of(&self, space: &KeySpace) -> bool {
        self.store == space.store
    }

    /// The block's place and the length, still one of the block's holders, which nothing counts
    /// while it is apart ([`KeyRef::into_raw`]).
    fn into_raw(self) -> (u32, u32) {
        core::mem::ManuallyDrop::new(self).parts()
    }

    /// Let go of the block now and hold none in its place ([`KeyRef::let_go`]).
    pub fn let_go(&mut self) {
        *self = Self::of(self.store, NIL);
    }
}

impl Clone for ArenaBytes {
    fn clone(&self) -> Self {
        if self.at != NIL {
            // SAFETY: as `as_bytes`.
            let store = unsafe { self.store.as_ref() };
            store.assert_owner_lock();
            store.hold_more(self.at);
        }
        Self::of(self.store, self.at)
    }
}

impl Drop for ArenaBytes {
    // One body for every holder: a key is dropped in the drop glue of every row and record that
    // holds one, each a copy of the count's exchange when in line, and none of those drops lies on
    // a sample's way to its subscribers (a row goes with its undeclaration, a record's key with
    // its control record), so each place keeps one call instead.
    #[inline(never)]
    fn drop(&mut self) {
        if self.at == NIL {
            return;
        }
        #[cfg(feature = "peer-row-pools")]
        self.leave();
        // SAFETY: as `as_bytes`.
        let store = unsafe { self.store.as_ref() };
        store.assert_owner_lock();
        // These bytes are one of the block's holders, so the count is one or more.
        let word = store.word(self.at, LINK);
        let holders = word.wrapping_sub(HOLDER);
        if holders >= HOLDER {
            // At its largest the count may be short of the holders, so it says no fewer.
            if word < !HEAD_LOW {
                store.set_word(self.at, LINK, holders);
            }
            return;
        }
        store.release(self.at);
    }
}

impl fmt::Debug for ArenaBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_bytes(), f)
    }
}

impl ByteBacking for ArenaBytes {
    fn as_bytes(&self) -> &[u8] {
        ArenaBytes::as_bytes(self)
    }

    #[cfg(feature = "filter-room")]
    fn room(&mut self) -> NonNull<[u8]> {
        if self.at == NIL {
            return NonNull::slice_from_raw_parts(NonNull::dangling(), 0);
        }
        // SAFETY: the store outlives its bytes (`KeySpace::over`), and the block at `at` holds
        // its header and `len` bytes after it inside the blocks, so the place is not null.
        let start = unsafe {
            let blocks = self.store.as_ref().blocks;
            NonNull::new_unchecked(blocks.as_ptr().add(self.at as usize).add(BLOCK_HEADER))
        };
        NonNull::slice_from_raw_parts(start, self.len() as usize)
    }
}

use interned::BlockKind;
pub use interned::{KeyRef, TextFound};

/// The one way a block of a key's text is made and a key of the arena named: a text the arena keeps
/// is one block, which every key of that text shares, so two keys of one arena are of one text
/// exactly when they hold one block. Outside this module the arena makes blocks of bytes no one
/// reads as text alone: it can name neither a key's kind of block nor make a key of a block.
mod interned {
    use super::{
        class_of, counted, held_bytes, held_len, ArenaBytes, FarArea, KeyFound, KeySpace,
        KeysExhausted, KeysLocked, LEN_SHIFT, LINK, NIL, SIZE, TEXT_LEN_BITS,
    };

    /// What a held block keeps, written in its length word (`held_word`): bytes no one reads as
    /// text, or a key's text. Only this module names the text's kind, so only [`KeySpace::key`]
    /// makes a block of it.
    #[derive(Clone, Copy)]
    pub(super) struct BlockKind(u32);

    /// Where a held block's kind lies in its length word, under its length.
    const KIND_SHIFT: u32 = LEN_SHIFT - 1;

    /// The bits of a text's length word that say its length and what lies below it.
    const SAID: u32 = (1 << (LEN_SHIFT + TEXT_LEN_BITS)) - 1;

    impl BlockKind {
        /// Bytes no one reads as text (a schema): never a key's block.
        pub(super) const BYTES: Self = Self(0);
        /// A key's text: the one block of that text.
        const TEXT: Self = Self(1 << KIND_SHIFT);

        /// The kind's bit of a held block's length word.
        pub(super) const fn bits(self) -> u32 {
            self.0
        }

        /// Whether the held block of the length word `word` keeps a key's text.
        pub(super) const fn is_text(word: u32) -> bool {
            word & Self::TEXT.0 != 0
        }
    }

    /// A key a row holds: the bytes of a block of its session's key arena ([`ArenaBytes`]) made from
    /// the key's text, read as that text ([`Deref`](core::ops::Deref) to `str`); a clone shares the block, which is
    /// given back when the last of them is dropped.
    #[derive(Clone)]
    #[repr(transparent)]
    pub struct KeyRef(ArenaBytes);

    impl KeySpace {
        /// `text` kept in the arena as a key: the block that keeps it already, one holder more,
        /// whoever holds it ([`Self::kept`]), or else a new block of it, refused, taking nothing
        /// and counted, as [`Self::bytes`] refuses. The one way a block of a key's text is made,
        /// with [`Self::key_found`], so a text the arena keeps is one block.
        #[inline]
        pub fn key(&self, text: &str) -> Result<KeyRef, KeysExhausted> {
            self.key_found(self.find(text))
        }

        /// What the arena keeps of `text` now: its block, one holder more ([`Self::kept`]), or
        /// none, with the text looked for, for [`Self::key_found`] to make a key of.
        #[inline]
        pub fn find<'t>(&self, text: &'t str) -> TextFound<'t> {
            TextFound {
                kept: self.kept(text),
                text,
            }
        }

        /// The key of what [`Self::find`] found: the block it found, or else a new block of its
        /// text, refused, taking nothing and counted, as [`Self::bytes`] refuses. No second search:
        /// the arena is behind its owner's one lock, and a holder makes no key and lets go of none
        /// between its find and this, so a text found in no block is in none here either.
        pub fn key_found(&self, found: TextFound<'_>) -> Result<KeyRef, KeysExhausted> {
            self.key_leaving(found, 0)
        }

        /// [`Self::key_found`], a new block of the text leaving `keep` bytes of those no block has
        /// reached.
        pub(super) fn key_leaving(
            &self,
            found: TextFound<'_>,
            keep: usize,
        ) -> Result<KeyRef, KeysExhausted> {
            match found.kept {
                Some(kept) => Ok(kept),
                None => self
                    .block(found.text.as_bytes(), BlockKind::TEXT, keep)
                    .map(KeyRef),
            }
        }

        /// The key of the arena whose text is `text`, one holder more of its block, when a block holds
        /// it now, or `None`: one walk of the near blocks in address order, the free ones known by the
        /// free list, which is in the same order, and then what the far ones answer (`super::far`).
        /// A key a row or an object outside the owner's lock asks for then takes no second block for a
        /// text the arena keeps already, whoever holds it. A block of bytes no one reads as text is
        /// passed over, whatever bytes it holds. A text of a class the blocks keep none of is in none,
        /// and no block is read for it (`class_of`).
        // Out of line: the one search of the blocks, which a key's making and a find of a row by its
        // key both call.
        #[inline(never)]
        pub fn kept(&self, text: &str) -> Option<KeyRef> {
            #[cfg(test)]
            crate::slot_map::finds::one_text();
            if text.is_empty() {
                self.store().assert_owner_lock();
                return Some(KeyRef(ArenaBytes::of(self.store, NIL)));
            }
            let store = self.store();
            store.assert_owner_lock();
            let kept = |far: &FarArea| counted(far.classes.get(), class_of(text.as_bytes())) != 0;
            if !store.far.first().is_none_or(kept) {
                return None;
            }
            self.walked(text)
        }

        /// [`Self::kept`] of a text some block may keep.
        #[inline(never)]
        fn walked(&self, text: &str) -> Option<KeyRef> {
            #[cfg(test)]
            crate::slot_map::finds::one_walk();
            let store = self.store();
            // The length word of a block of the text but for its slack: its length and its kind,
            // read by one compare past the row the word names. A text's length is an `isize`'s, so the
            // shift loses no bit.
            let sought = (text.len() << 1) | (BlockKind::TEXT.0 >> KIND_SHIFT) as usize;
            let said = |word: u32| ((word & SAID) >> KIND_SHIFT) as usize;
            let (mut at, mut free) = (0, store.free.get());
            while at < store.top.get() {
                let word = store.word(at, SIZE);
                // Every block lies inside the blocks, whose bytes are a `u32`, so the step to the next
                // one does not wrap.
                if at == free {
                    free = store.word(at, LINK);
                    at = at.wrapping_add(word);
                    continue;
                }
                let held = held_len(word);
                if said(word) == sought && store.text(at, held) == text.as_bytes() {
                    return Some(self.one_more(at));
                }
                at = at.wrapping_add(held_bytes(word));
            }
            let at = store.kept_far(text.as_bytes())?;
            Some(self.one_more(at))
        }

        /// The key of the held block at `at`, one holder more.
        fn one_more(&self, at: u32) -> KeyRef {
            let store = self.store();
            store.hold_more(at);
            KeyRef(ArenaBytes::of(self.store, at))
        }
    }

    impl KeysLocked<'_> {
        /// The key a holder kept as [`KeyRef::into_raw`] gave it, one of its block's holders again,
        /// under the hold this proves.
        ///
        /// # Safety
        /// `at` is the place `into_raw` gave for a key of this arena, whose holder it still is, and
        /// is not used again.
        pub unsafe fn adopt(&self, at: u32) -> KeyRef {
            KeyRef(ArenaBytes::of(self.keys.store, at))
        }
    }

    impl KeyRef {
        /// The key's text.
        pub fn as_str(&self) -> &str {
            // SAFETY: a key's block is of the text's kind, which only `KeySpace::key` makes, from the
            // bytes of a `str`; a key `KeySpace::kept` shares is of such a block too.
            unsafe { core::str::from_utf8_unchecked(self.0.as_bytes()) }
        }

        /// The bytes of the block the key holds, header included; none for the empty key.
        pub fn block_bytes(&self) -> usize {
            self.0.block_bytes()
        }

        /// Where the key's block lies and the key's length, taking no count: what tells two keys of
        /// one arena apart. Reading the key by them needs a holder ([`Self::hold_apart`]).
        pub fn parts(&self) -> (u32, u32) {
            self.0.parts()
        }

        /// The bytes of the key, its holding of their block with them.
        pub(super) fn into_bytes(self) -> ArenaBytes {
            self.0
        }

        /// The key's block.
        #[cfg(feature = "peer-row-pools")]
        pub(super) fn block(&self) -> &ArenaBytes {
            &self.0
        }

        /// Whether no row of a table that lists its keys says this one: false where the build has no
        /// such list.
        #[cfg(any(test, feature = "storage-profile"))]
        pub(crate) fn said_by_none(&self) -> bool {
            #[cfg(feature = "peer-row-pools")]
            return self.0.said_by_none();
            #[cfg(not(feature = "peer-row-pools"))]
            false
        }

        /// Whether one row alone of those says this key.
        #[cfg(any(test, feature = "storage-profile"))]
        pub(crate) fn said_by_one(&self) -> bool {
            #[cfg(feature = "peer-row-pools")]
            return self.0.said_by_one();
            #[cfg(not(feature = "peer-row-pools"))]
            false
        }

        /// List the row that keeps this key where it lies among those that say it
        /// (`super::postings`).
        #[cfg(all(feature = "peer-row-pools", feature = "codec-declare"))]
        pub(crate) fn join(&self, posting: super::postings::Posting) {
            self.0.join(posting);
        }

        /// List the row at the place `at` of the session's own entities, which keeps this key where it
        /// lies, as one of a token. `cells` is where the rows of their table lie
        /// (`SlotMap::cells_at`), the one table of the arena's session whose rows are listed.
        ///
        /// # Safety
        /// The key lies in the row at `at` of `cells`, each other row of which keeps its own as far
        /// into it, and they stand as long as a list names one.
        #[cfg(feature = "peer-row-pools")]
        pub(crate) unsafe fn join_own(&self, at: usize, cells: (core::ptr::NonNull<u8>, i32, u16)) {
            // SAFETY: the caller's.
            unsafe { self.0.join_own(at, cells) };
        }

        /// Take the row that keeps this key where it lies out of the key's list, before the key is moved
        /// out of it.
        pub(crate) fn leave(&self) {
            #[cfg(feature = "peer-row-pools")]
            self.0.leave();
        }

        /// Whether the key is one of `space`'s: its block, if it has one, lies in that arena.
        pub fn is_of(&self, space: &KeySpace) -> bool {
            self.0.is_of(space)
        }

        /// One more holder of the key's block, kept apart as [`Self::into_raw`] keeps one: what a
        /// holder outside the arena owner's lock reads the key by ([`KeySpace::held_text`]) and hands
        /// back to [`KeysLocked::adopt`] under that lock. Taken under the lock, as a clone is.
        pub fn hold_apart(&self) -> (u32, u32) {
            self.clone().into_raw()
        }

        /// The key as its block's place and its length, still one of the block's holders, which
        /// nothing counts while it is apart: for a holder outside the arena owner's lock, which hands
        /// them back to [`KeysLocked::adopt`] under it to share or let go of the key.
        pub fn into_raw(self) -> (u32, u32) {
            self.0.into_raw()
        }

        /// Let go of the key now and leave the empty key, which holds no block, in its place: for a
        /// row taken out of its table under the lock that guards the arena and dropped after that lock
        /// is let go of, for what else it holds.
        pub fn let_go(&mut self) {
            self.0.let_go();
        }
    }

    /// What a find of a text in the arena found ([`KeySpace::find`]): the block that keeps the
    /// text, one holder more, or none, and the text looked for. A key is made of it alone
    /// ([`KeySpace::key_found`]), so a new block is made only of a text a find found in none.
    pub struct TextFound<'t> {
        kept: Option<KeyRef>,
        text: &'t str,
    }

    impl<'t> TextFound<'t> {
        /// The text looked for.
        pub fn text(&self) -> &'t str {
            self.text
        }

        /// The block that keeps it, if one does.
        #[cfg(feature = "peer-row-pools")]
        pub(super) fn kept(self) -> Option<KeyRef> {
            self.kept
        }

        /// Whether a block keeps it.
        pub(super) fn is_kept(&self) -> bool {
            self.kept.is_some()
        }
    }

    /// What a find of a text's row compares each row's key with
    /// ([`KeyMaker::lookup`](crate::bounded::KeyMaker::lookup)): a row of the text holds the
    /// block found, and no other; nothing found, or no arena, is held by no row.
    impl KeyFound<KeyRef> for Option<TextFound<'_>> {
        fn holds(&self, key: &KeyRef) -> bool {
            self.as_ref()
                .and_then(|found| found.kept.as_ref())
                .is_some_and(|kept| kept.0.at == key.0.at && kept.0.store == key.0.store)
        }

        fn held_by_none(&self) -> bool {
            !matches!(self, Some(TextFound { kept: Some(_), .. }))
        }
    }

    impl PartialEq for KeyRef {
        /// Two keys of one arena are of one text exactly when they hold one block, the one
        /// [`KeySpace::key`] keeps that text in; keys of two arenas compare their texts.
        fn eq(&self, other: &KeyRef) -> bool {
            if self.0.store == other.0.store {
                self.0.at == other.0.at
            } else {
                self.0.as_bytes() == other.0.as_bytes()
            }
        }
    }
}

impl Deref for KeyRef {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl KeyBacking for KeyRef {
    type Bytes = ArenaBytes;

    fn as_str(&self) -> &str {
        KeyRef::as_str(self)
    }

    fn held(&self) -> Option<&KeyRef> {
        Some(self)
    }
}

impl AsRef<str> for KeyRef {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for KeyRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for KeyRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl Eq for KeyRef {}

impl PartialEq<str> for KeyRef {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for KeyRef {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::{LendRefused, ARENA_ALIGN};
    use crate::limit_binding::Quota;
    use crate::limits::SessionLimits;

    /// One block of an arena's memory in a test, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    pub(super) struct Block {
        pub(super) _bytes: [u8; ARENA_ALIGN],
    }

    /// An arena over `bytes` bytes of memory the test process leaks, so it outlives every key.
    fn arena_of(bytes: usize) -> Arena {
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] =
            std::vec![Block { _bytes: [0; ARENA_ALIGN] }; blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every key.
        unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) }
    }

    /// A key arena of `bytes` bytes of blocks, lent from an arena of exactly its span, that keeps
    /// keys as long as a session that states nothing does.
    pub(super) fn keys_of(bytes: usize) -> KeySpace {
        keys_held_to(bytes, SessionLimits::defaults().max_keyexpr_bytes_held())
    }

    /// [`keys_of`], keeping keys of at most `longest` bytes.
    fn keys_held_to(bytes: usize, longest: crate::limits::MaxKeyexprBytesHeld) -> KeySpace {
        let span = KeySpace::span_bytes(bytes).expect("a test arena fits");
        let mut arena = arena_of(span);
        let keys = arena
            .lend_keys(bytes, longest)
            .expect("the arena is the key arena's span");
        assert_eq!(
            arena.high_water(),
            span,
            "the span is what the key arena takes"
        );
        keys
    }

    /// The free blocks, lowest first, as (offset, length).
    fn free_blocks(keys: &KeySpace) -> std::vec::Vec<(u32, u32)> {
        let store = keys.store();
        let mut out = std::vec::Vec::new();
        let mut at = store.free.get();
        while at != NIL {
            out.push((at, store.word(at, SIZE)));
            at = store.word(at, LINK);
        }
        out
    }

    /// A key reads back as written, compares equal to its text and to an equal key held apart, and
    /// a lookup by text in a table of keys finds the row that holds it; an empty key takes nothing.
    #[test]
    fn a_key_reads_back_and_a_lookup_by_text_finds_its_row() {
        let keys = keys_of(256);
        let rows = [
            keys.key("demo/example/a").expect("room"),
            keys.key("demo/example/**").expect("room"),
            keys.key("demo/example/b").expect("room"),
        ];
        assert_eq!(rows[1].as_str(), "demo/example/**");
        assert_eq!(rows[1], "demo/example/**");
        assert_eq!(&*rows[2], "demo/example/b");
        let again = keys.key("demo/example/b").expect("room");
        assert!(
            rows[2] == again,
            "equal text is an equal key, wherever it lies"
        );
        assert!(rows[0] != again);
        assert_eq!(
            rows.iter().position(|row| *row == "demo/example/b"),
            Some(2)
        );
        assert_eq!(rows.iter().position(|row| *row == "demo/example"), None);
        let before = keys.counts().used;
        let empty = keys.key("").expect("an empty key takes no room");
        assert_eq!((empty.as_str(), empty.block_bytes()), ("", 0));
        assert_eq!(keys.counts().used, before);
        assert_eq!(
            rows[0].block_bytes(),
            block_bytes("demo/example/a".len()).expect("short"),
            "a block is its header and the key, rounded up"
        );
    }

    /// A key no free block and not the bump area holds is refused, counted, and takes nothing; the
    /// arena keeps every key it holds and takes the next key that fits.
    #[test]
    fn a_key_past_the_room_left_is_refused_counted_and_takes_nothing() {
        let block = block_bytes(8).expect("short");
        let keys = keys_of(2 * block);
        let a = keys.key("aaaaaaaa").expect("room for one");
        let b = keys.key("bbbbbbbb").expect("room for two");
        let used = keys.counts().used;
        assert_eq!(used, 2 * block);
        assert_eq!(
            keys.key("c").err(),
            Some(KeysExhausted {
                asked: Some(block_bytes(1).expect("short"))
            })
        );
        let counts = keys.counts();
        assert_eq!(
            (counts.used, counts.refused, counts.untouched),
            (used, 1, 0)
        );
        assert_eq!((a.as_str(), b.as_str()), ("aaaaaaaa", "bbbbbbbb"));
        drop(a);
        assert_eq!(
            keys.key("cccc").expect("the freed block holds it").as_str(),
            "cccc"
        );
        let none = keys_of(0);
        assert!(none.key("k").is_err(), "an arena of no bytes holds no key");
        assert_eq!(none.key("").map(|k| k.block_bytes()), Ok(0));
    }

    /// An arena that says it holds any key refuses none of the longest it keeps, near or far, takes
    /// nothing by the asking and counts no refusal; full, it says it holds none, and again once its last
    /// key went. An arena with no bound on a key never says it. Turned red by an arena that says so by
    /// the bytes it was lent, or by one that leaves out its far blocks.
    #[cfg(wz_owes_interest)]
    #[test]
    fn an_arena_that_holds_any_key_refuses_none() {
        const LONGEST: usize = 64;
        let longest = crate::limits::MaxKeyexprBytesHeld::select(Quota::at_most(LONGEST))
            .expect("the build admits a shorter key");
        let block = block_bytes(LONGEST).expect("short");
        // Beside the blocks, what a peer's key would leave free.
        let small = 3 * block + block / 2;
        for (bytes, near) in [(small, 3), (super::far::NEAR_KEY_BYTES + 16 * block, 0)] {
            let keys = keys_held_to(bytes, longest);
            let mut held = std::vec::Vec::new();
            while keys.holds_any() {
                let before = keys.counts();
                assert!(keys.holds_any());
                assert_eq!(keys.counts(), before, "the asking takes nothing");
                let text = std::format!("{:0>LONGEST$}", held.len());
                held.push(keys.key(&text).expect("it said it holds any"));
            }
            assert_eq!(keys.counts().refused, 0);
            if near != 0 {
                assert_eq!(held.len(), near, "every near block was taken");
            } else {
                let used = keys.counts().used;
                assert!(used > super::far::NEAR_KEY_BYTES, "far blocks too: {used}");
            }
            held.pop();
            assert!(keys.holds_any(), "the room its last key gave back");
        }
        assert!(!keys_of(0).holds_any(), "an arena of no bytes");
    }

    /// An arena says it holds any key only where the longest of a peer's has room, which what reads
    /// the word keeps (`InterestSide::owe`), and one held to a shorter key of its session's where that
    /// has, as it keeps no longer one. Turned red by an arena that asks room for the longest of the
    /// session's own alone, whose reader then goes on past an Interest it cannot keep the key of.
    #[cfg(wz_owes_interest)]
    #[test]
    fn an_arena_that_holds_any_key_has_room_for_a_peers_longest() {
        use crate::caps::{MAX_KEYEXPR_BYTES, PEER_KEYS_RUN_LONGER};
        // What an arena of near blocks alone is sure to keep of a peer's.
        const PEERS: usize = if PEER_KEYS_RUN_LONGER {
            4 * MAX_KEYEXPR_BYTES
        } else {
            MAX_KEYEXPR_BYTES
        };
        let own = block_bytes(MAX_KEYEXPR_BYTES).expect("the longest of its own");
        let peers = block_bytes(PEERS).expect("the longest of a peer's");
        // Each arena with what a peer's key leaves free beside the block.
        let short = LentKeys::from(keys_of(own + own / 16));
        assert_eq!(KeyMaker::holds_any(&short), !PEER_KEYS_RUN_LONGER);
        assert!(
            short.key(&"k".repeat(MAX_KEYEXPR_BYTES)).is_ok(),
            "CONTROL: the longest of its own finds room there"
        );
        let lent = LentKeys::from(keys_of(peers + peers / 16));
        assert!(KeyMaker::holds_any(&lent));
        let held = lent.peer_key(&"p".repeat(PEERS));
        assert!(held.is_ok(), "it said it holds any");
        assert!(!KeyMaker::holds_any(&lent), "full");
        let bound = crate::limits::MaxKeyexprBytesHeld::select(Quota::at_most(8))
            .expect("the build admits a shorter key");
        let block = block_bytes(8).expect("short");
        let held_to = LentKeys::from(keys_held_to(block, bound));
        assert!(KeyMaker::holds_any(&held_to), "a session's shorter bound");
    }

    /// The key of a peer's joined of two texts is their text whole, in a block of its own that no find
    /// of the text answers, near or far, until it is given back; one of a text the arena keeps already
    /// is one more holder of that, which stands after its others went; and a key past the room such a
    /// one may take is refused and counted, by either way of keeping it, while one of the session's own
    /// still finds room. Turned red by a joined key a row could come to share, by a holder not counted,
    /// by a key given back twice or never, and by one that takes the session's quarter.
    #[test]
    fn a_long_key_stands_until_it_is_given_back_and_leaves_room_for_the_sessions_own() {
        for bytes in [4096, super::far::NEAR_KEY_BYTES + 100_000] {
            let keys = keys_of(bytes);
            let (base, rest) = ("b".repeat(1_500), "/r".repeat(500));
            let whole = std::format!("{base}{rest}");
            let long = keys.joined(&base, &rest).expect("there is room");
            assert_eq!(long.as_str(), whole);
            assert!(keys.kept(&whole).is_none(), "{bytes}: a row shares it");
            keys.give_back(long);
            assert_eq!(keys.counts().used, 0, "{bytes}");
            let key = keys.key(&whole).expect("there is room");
            let used = keys.counts().used;
            let held = keys.joined(&whole, "").expect("it is kept");
            assert_eq!(keys.counts().used, used, "{bytes}: a second block");
            drop(key);
            assert_eq!(held.as_str(), whole);
            assert!(keys.counts().used > whole.len(), "{bytes}");
            keys.give_back(held);
            assert_eq!(keys.counts().used, 0, "{bytes}");
        }
        let keys = keys_of(super::far::NEAR_KEY_BYTES + 60_000);
        if keys.counts().bytes == keys.store().bytes as usize {
            return;
        }
        let most = keys.counts().bytes / 4 * 3;
        assert!(
            keys.joined("", &"k".repeat(most)).is_none(),
            "with its header"
        );
        let peers = LentKeys::from(keys).peer_key(&"k".repeat(most));
        if crate::caps::PEER_KEYS_RUN_LONGER {
            assert_eq!(peers.err(), Some(KeyUnkept::NoRoom));
            assert_eq!(keys.counts().refused, 2);
        }
        assert!(keys.key(&"k".repeat(100)).is_ok(), "one of its own");
    }

    /// A peer that declares keys until none is kept leaves the session's own a thirty-second part of the
    /// arena, whatever their length, with as many joined keys beside them as the arena takes; a key the
    /// arena keeps already is a peer's still, as it takes no room. Turned red by a peer's key that takes
    /// what room there is, after which the session's own declaration is refused.
    #[test]
    fn a_peers_keys_leave_the_sessions_own_their_share() {
        for bytes in [8_192, super::far::NEAR_KEY_BYTES + 200_000] {
            for (len, joins) in [(40, false), (200, false), (200, true)] {
                let keys = keys_of(bytes);
                let lent = LentKeys::from(keys);
                let own = keys.key("demo/own").expect("the arena is empty");
                let theirs: std::vec::Vec<KeyRef> = (0..)
                    .map_while(|n| lent.peer_key(&std::format!("{n:0>len$}")).ok())
                    .collect();
                let (counts, held) = (keys.counts(), theirs.len());
                assert_eq!(
                    counts.refused, 1,
                    "{len} of {bytes}: {held} kept, then one not"
                );
                assert!(
                    counts.used >= bytes / 8 * 7,
                    "CONTROL: {len} of {bytes}: {counts:?}"
                );
                assert!(lent.peer_key("demo/own").is_ok(), "one the arena keeps");
                let rest = "/r".repeat(150);
                let joined: std::vec::Vec<LongKey> = (0..)
                    .take_while(|_| joins && bytes > super::far::NEAR_KEY_BYTES)
                    .map_while(|_| keys.joined("demo", &rest))
                    .collect();
                let before = keys.counts().used;
                let ours: std::vec::Vec<KeyRef> = (0..)
                    .map_while(|n| keys.key(&std::format!("{n:a>len$}")).ok())
                    .collect();
                let took = keys.counts().used - before;
                let short = 2 * block_bytes(len).expect("short") + 64;
                assert!(
                    took + short >= bytes / 32,
                    "{len} of {bytes}: {took} bytes of the session's own"
                );
                drop((own, ours));
                joined.into_iter().for_each(|key| keys.give_back(key));
            }
        }
    }

    /// The room a peer leaves lies in one piece: after it took back every other of its short keys, the
    /// longer ones it declares next, which no room between them holds, end where the session's own of that
    /// length are still kept. A key of the short ones' length finds room there, even once the session's own
    /// keys took the piece. Turned red by a share counted in bytes alone, which the room between a peer's
    /// keys makes up while none of it holds a key, and by one that refuses a peer room it gave back.
    #[test]
    fn a_peers_keys_leave_the_tail_whole() {
        const LONG: usize = crate::caps::MAX_KEYEXPR_BYTES;
        for bytes in [8_192, super::far::NEAR_KEY_BYTES + 200_000] {
            let keys = keys_of(bytes);
            let lent = LentKeys::from(keys);
            let mut short: std::vec::Vec<Option<KeyRef>> = (0..)
                .map_while(|n| lent.peer_key(&std::format!("{n:0>40}")).ok())
                .map(Some)
                .collect();
            short.iter_mut().step_by(2).for_each(|key| drop(key.take()));
            let long: std::vec::Vec<KeyRef> = (0..)
                .map_while(|n| lent.peer_key(&std::format!("{n:p>LONG$}")).ok())
                .collect();
            let least = block_bytes(LONG).expect("short");
            let ours: std::vec::Vec<KeyRef> = (0..)
                .map_while(|n| keys.key(&std::format!("{n:o>LONG$}")).ok())
                .collect();
            if bytes / 32 >= 2 * least {
                assert!(!ours.is_empty(), "{bytes}: beside {} longer", long.len());
            }
            let counts = keys.counts();
            assert!(
                counts.used <= bytes / 4 * 3,
                "CONTROL: {bytes}: there is room between the keys: {counts:?}"
            );
            assert!(
                lent.peer_key(&"b".repeat(40)).is_ok(),
                "{bytes}: a key of the length of those that went"
            );
        }
    }

    /// While an arena says it holds any key, it keeps the longest of a peer's it is sure to
    /// (`KeySpace::holds_any`), whose share is less than the session's own; and it says so while the most
    /// of it is free. Turned red by an answer that reads the room alone, whose reader goes on past an
    /// Interest whose key the arena then refuses.
    #[cfg(wz_owes_interest)]
    #[test]
    fn an_arena_that_holds_any_key_refuses_none_of_a_peers() {
        const LONGEST: usize = 64;
        let longest = crate::limits::MaxKeyexprBytesHeld::select(Quota::at_most(LONGEST))
            .expect("the build admits a shorter key");
        for bytes in [4_096, super::far::NEAR_KEY_BYTES + 40_000] {
            let keys = keys_held_to(bytes, longest);
            let lent = LentKeys::from(keys);
            let mut held = std::vec::Vec::new();
            while KeyMaker::holds_any(&lent) {
                let text = std::format!("{:0>LONGEST$}", held.len());
                held.push(lent.peer_key(&text).expect("it said it holds any"));
            }
            assert_eq!(keys.counts().refused, 0, "{bytes}");
            assert!(keys.counts().used > bytes / 8 * 7, "{bytes}");
        }
    }

    /// The keys a peer declares of as many as four times the session's own bound fill the arena but for what
    /// it leaves the session's own, as shorter ones do. Turned red by a greater share kept from them, which
    /// refuses a declaration while the arena has the room.
    #[test]
    fn a_peers_declared_keys_of_a_message_fill_the_arena() {
        let len = if crate::caps::PEER_KEYS_RUN_LONGER {
            4 * crate::caps::MAX_KEYEXPR_BYTES
        } else {
            crate::caps::MAX_KEYEXPR_BYTES
        };
        for bytes in [16 * len, super::far::NEAR_KEY_BYTES + 64 * len] {
            let keys = keys_of(bytes);
            let lent = LentKeys::from(keys);
            let rows: std::vec::Vec<KeyRef> = (0..)
                .map_while(|n| lent.peer_key(&std::format!("{n:0>len$}")).ok())
                .collect();
            let used = keys.counts().used;
            assert!(
                used > bytes - bytes / 8,
                "{} rows: {used} of {bytes}",
                rows.len()
            );
        }
    }

    /// While as many joined keys stand as the arena takes, and beside them as many of the bytes that are
    /// no key's (`KeySpace::apart`) as it takes, the 4,096 keys a session may declare find room at their
    /// longest; and with the joined keys alone, 65,535 of 216 bytes a peer declares do. Each time the last
    /// joined key went the arena takes as many again. Turned red by joined keys that take the room of the
    /// declared, or by a peer's keys that leave the session's own more than the arena is said to.
    #[test]
    fn joined_keys_stand_beside_as_many_declared_as_an_arena_is_said_to_hold() {
        use crate::caps::MAX_KEYEXPR_BYTES;
        const SMALL: bool = cfg!(miri);
        const ALL: usize = if SMALL { 512 } else { 65_535 };
        const OWN: usize = if SMALL { 32 } else { 4_096 };
        let keys = keys_of(ALL.next_power_of_two() * 256);
        let lent = LentKeys::from(keys);
        let rest = "/r".repeat(if SMALL { 500 } else { 30_000 });
        let stand = || -> std::vec::Vec<LongKey> {
            (0..).map_while(|_| keys.joined("demo", &rest)).collect()
        };
        let first = stand();
        assert!(!first.is_empty(), "the arena takes one");
        let declared: std::vec::Vec<KeyRef> = (0..ALL)
            .map(|n| {
                lent.peer_key(&std::format!("{n:0>216}"))
                    .expect("room for all")
            })
            .collect();
        let took = first.len();
        first.into_iter().for_each(|key| keys.give_back(key));
        drop(declared);
        assert_eq!(keys.counts().used, 0);
        let again = stand();
        assert_eq!(again.len(), took, "what stood was given back");
        #[cfg(feature = "storage-profile")]
        let apart: std::vec::Vec<_> = (0..).map_while(|_| keys.apart(1_000)).collect();
        let own: std::vec::Vec<KeyRef> = (0..OWN)
            .map(|n| std::format!("{n:0>MAX_KEYEXPR_BYTES$}"))
            .map(|text| keys.key(&text).expect("room for the session's own"))
            .collect();
        drop(own);
        #[cfg(feature = "storage-profile")]
        for at in apart {
            // SAFETY: each is what `apart` handed out, given back once.
            unsafe { keys.give_apart(at) };
        }
        again.into_iter().for_each(|key| keys.give_back(key));
        assert_eq!(keys.counts().used, 0);
    }

    /// A place of a long key holds the one put in it, reads it, and holds none once it is taken. Turned
    /// red by a place that keeps no key in a build that reads long ones.
    #[test]
    fn a_long_place_holds_one_key_until_it_is_taken() {
        let keys = keys_of(4096);
        let mut place = LongPlace::new();
        assert!(!place.put(None));
        let key = keys.joined("demo", "/x").expect("there is room");
        if !crate::caps::PEER_KEYS_RUN_LONGER {
            assert!(!place.put(Some(key)));
            return;
        }
        assert!(place.put(Some(key)));
        assert_eq!(place.text(), Some("demo/x"));
        keys.give_back(place.take().expect("the key put in it"));
        assert!(place.text().is_none() && place.take().is_none());
        assert_eq!(keys.counts().used, 0);
    }

    /// A key made of what a find of its text found is the block found, with the one holder the
    /// find took; of a find that found none, a new block, which the next find finds; with no room
    /// left, refused and counted once; and with no arena, refused. Turned red by a making that
    /// searches the blocks again (a second holder, so a block outlives its keys), or makes a block
    /// of a text a find found.
    #[test]
    fn a_key_is_made_of_what_a_find_of_its_text_found() {
        let block = block_bytes(8).expect("short");
        let keys = keys_of(2 * block);
        let lent = LentKeys::from(keys);
        let nothing = KeyMaker::lookup(&lent, "aaaaaaaa");
        assert!(nothing.held_by_none(), "a text the arena keeps no block of");
        let a = KeyMaker::key_found(&lent, nothing).expect("room for one");
        assert_eq!(keys.counts().used, block, "one block made");
        let again = KeyMaker::lookup(&lent, "aaaaaaaa");
        assert!(
            !again.held_by_none() && again.holds(&a),
            "the next find finds it"
        );
        let shared = KeyMaker::key_found(&lent, again).expect("a found block asks no room");
        assert!(shared == a);
        assert_eq!(
            keys.counts().used,
            block,
            "a found text takes no second block"
        );
        let b = keys.key("bbbbbbbb").expect("room for two");
        let full = KeyMaker::lookup(&lent, "cccccccc");
        assert_eq!(
            KeyMaker::key_found(&lent, full).err(),
            Some(KeyUnkept::NoRoom)
        );
        assert_eq!(keys.counts().refused, 1, "the refusal is counted once");
        drop(a);
        assert_eq!(
            keys.counts().used,
            2 * block,
            "the found key still holds the block"
        );
        drop(shared);
        assert_eq!(
            keys.counts().used,
            block,
            "its last holder gave the block back"
        );
        assert_eq!(&*b, "bbbbbbbb");
        let unlent = LentKeys::default();
        let none = KeyMaker::lookup(&unlent, "aaaaaaaa");
        assert!(none.held_by_none());
        assert_eq!(
            KeyMaker::key_found(&unlent, none).err(),
            Some(KeyUnkept::NoRoom)
        );
    }

    /// A dropped key's block is taken by the next key of its length, at the same offset; when every
    /// key is dropped the arena is as it was lent, with its peak kept.
    #[test]
    fn a_dropped_key_gives_its_block_back_and_the_next_key_reuses_it() {
        let keys = keys_of(512);
        let a = keys.key("first/key").expect("room");
        let b = keys.key("second/key").expect("room");
        let c = keys.key("third/key").expect("room");
        let (at_b, peak) = (b.parts().0, keys.counts().peak);
        drop(b);
        assert_eq!(
            free_blocks(&keys),
            [(at_b, block_bytes(10).expect("short") as u32)]
        );
        let d = keys.key("fourth/key").expect("the freed block");
        assert_eq!(
            d.parts().0,
            at_b,
            "the same length lands where the dropped key was"
        );
        assert!(free_blocks(&keys).is_empty());
        assert_eq!(keys.counts().peak, peak, "reuse raises no peak");
        drop((a, c, d));
        let counts = keys.counts();
        assert_eq!((counts.used, counts.untouched, counts.peak), (0, 512, peak));
        assert!(
            free_blocks(&keys).is_empty(),
            "every block went back to the bump area"
        );
    }

    /// Two free blocks side by side are merged, and a key as long as both together takes them; a
    /// longer free block is split and the rest stays free for the next key.
    #[test]
    fn free_neighbours_merge_and_a_longer_block_is_split() {
        let keys = keys_of(512);
        let a = keys.key("aaaaaaaaaaaaaaaa").expect("room");
        let b = keys.key("bbbbbbbbbbbbbbbb").expect("room");
        let c = keys.key("c").expect("room");
        let (at_a, block) = (a.parts().0, a.block_bytes() as u32);
        drop(a);
        drop(b);
        assert_eq!(
            free_blocks(&keys),
            [(at_a, 2 * block)],
            "one block, not two"
        );
        let long = "l".repeat(2 * block as usize - BLOCK_HEADER);
        let both = keys.key(&long).expect("the merged block holds it");
        assert_eq!(both.parts().0, at_a);
        drop(both);
        let short = keys.key("s").expect("room");
        assert_eq!(short.parts().0, at_a, "the lowest free block that holds it");
        let rest = 2 * block - short.block_bytes() as u32;
        assert_eq!(
            free_blocks(&keys),
            [(at_a + short.block_bytes() as u32, rest)]
        );
        drop((short, c));
        assert_eq!(keys.counts().used, 0);
        assert!(free_blocks(&keys).is_empty());
    }

    /// Bytes no one reads as text are kept as they are, a block of their own counted as a key's
    /// is, and read back whole; a key is its text's bytes kept the same way, so it reads its bytes
    /// as they were given. Bytes past the arena's bound are refused before any room is asked, as a
    /// key is, and none take no block. Turned red by bytes read back as other bytes, by bytes that
    /// take no block or one counted otherwise, or by a refusal that asks the arena for room.
    #[test]
    fn bytes_are_kept_as_given_and_a_key_is_its_texts_bytes() {
        let keys = keys_of(256);
        let lent = LentKeys::from(keys);
        // Not UTF-8: a lone 0xff, and a lead byte 0xc3 that no continuation follows.
        let schema = [0xff_u8, 0x00, 0xc3, 0x28];
        let held = KeyMaker::<KeyRef>::bytes(&lent, &schema).expect("room");
        assert_eq!(held.as_bytes(), schema);
        let block = block_bytes(schema.len()).expect("a short block");
        assert_eq!(held.block_bytes(), block);
        assert_eq!(keys.counts().used, block);
        let key = lent.key("demo/key").expect("room");
        assert_eq!(key.as_str().as_bytes(), b"demo/key");
        let none = KeyMaker::<KeyRef>::bytes(&lent, &[]).expect("no bytes take no room");
        assert_eq!((none.as_bytes(), none.block_bytes()), (&[][..], 0));
        let long = std::vec![0xff_u8; crate::caps::MAX_KEYEXPR_BYTES + 1];
        assert_eq!(
            KeyMaker::<KeyRef>::bytes(&lent, &long).err(),
            Some(KeyUnkept::TooLong)
        );
        assert_eq!(keys.counts().refused, 0, "bytes too long ask no room");
        drop((held, key));
        assert_eq!(keys.counts().used, 0);
        assert_eq!(
            KeyMaker::<KeyRef>::bytes(&LentKeys::default(), &schema).err(),
            Some(KeyUnkept::NoRoom)
        );
    }

    /// Room is a block of the arena of as many zero bytes as were asked for, whatever lay there
    /// before and whatever the longest key is, its holder's to write where it lies; more than the
    /// arena has is refused and counted, and none takes no block. Turned red by room not zero, of
    /// another length, held to a key's bound, or refused uncounted.
    #[cfg(feature = "filter-room")]
    #[test]
    fn a_block_is_room_of_zero_bytes_past_any_keys_length() {
        let long = crate::caps::MAX_KEYEXPR_BYTES + 1;
        let keys = keys_of(block_bytes(long).expect("a block"));
        let lent = LentKeys::from(keys);
        let mut before = KeyMaker::<KeyRef>::room(&lent, long).expect("room past a key's bound");
        // SAFETY: the block is this frame's alone.
        unsafe { before.room().as_mut() }.fill(0xa5);
        drop(before);
        let mut held = KeyMaker::<KeyRef>::room(&lent, long).expect("the block given back");
        assert!(held.as_bytes().iter().all(|byte| *byte == 0));
        assert_eq!(held.as_bytes().len(), long);
        assert_eq!(keys.counts().used, held.block_bytes());
        // SAFETY: the block is this frame's alone.
        unsafe { held.room().as_mut() }.fill(0xa5);
        assert!(held.as_bytes().iter().all(|byte| *byte == 0xa5));
        assert_eq!(
            KeyMaker::<KeyRef>::room(&lent, 1).err(),
            Some(KeyUnkept::NoRoom)
        );
        assert_eq!(keys.counts().refused, 1);
        drop(held);
        assert_eq!(keys.counts().used, 0);
        let mut none = KeyMaker::<KeyRef>::room(&lent, 0).expect("no bytes take no room");
        assert_eq!((none.room().len(), none.block_bytes()), (0, 0));
        assert_eq!(
            KeyMaker::<KeyRef>::room(&LentKeys::default(), 1).err(),
            Some(KeyUnkept::NoRoom)
        );
    }

    /// A clone shares its key's block: dropping the first holder leaves the text readable and the
    /// block held, and dropping the last gives it back.
    #[test]
    fn a_shared_key_lives_until_its_last_holder() {
        let keys = keys_of(128);
        let first = keys.key("shared/key").expect("room");
        let used = keys.counts().used;
        let second = first.clone();
        assert_eq!(keys.counts().used, used, "a clone takes no block");
        assert_eq!(first.parts().0, second.parts().0);
        drop(first);
        assert_eq!(second.as_str(), "shared/key");
        assert_eq!(keys.counts().used, used);
        drop(second);
        assert_eq!(keys.counts().used, 0);
    }

    /// A block keeps a text of as many bytes as its length word names beside the row it names, and refuses
    /// one byte more, taking nothing; a block of other bytes, which names no row, holds longer ones.
    /// Turned red by a length that reaches the row's bits, or by one bound for both kinds.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn a_text_is_as_long_as_its_block_says_beside_a_row() {
        let keys = keys_of(3 * (MAX_TEXT_LEN + BLOCK_HEADER));
        let mut text = "k".repeat(MAX_TEXT_LEN);
        let key = keys.key(&text).expect("the longest a block says");
        let last = RowName::own(u16::MAX - 1);
        let at = key.parts().0;
        keys.store().set_head(at, last);
        assert_eq!(key.as_str().len(), MAX_TEXT_LEN);
        assert_eq!(keys.store().head(at), last);
        assert_eq!(keys.key(&text).expect("held").parts().0, at, "found by it");
        keys.store().set_head(at, RowName::default());
        drop(key);
        text.push('k');
        assert!(keys.key(&text).is_err(), "one byte more");
        assert_eq!(keys.counts().used, 0);
        let other = keys.bytes(text.as_bytes()).expect("no text");
        assert_eq!(other.len() as usize, MAX_TEXT_LEN + 1);
    }

    /// The first row a block names changes neither its text's length nor how many hold it, whichever
    /// row that is, and is as it was after holders come and go. Turned red by a head that shares a bit
    /// with either.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn a_blocks_first_row_lies_beside_its_length_and_its_holders() {
        let keys = keys_of(256);
        let key = keys.key("shared/key").expect("room");
        let at = key.parts().0;
        let names = [0, 1, 0xffe, 0xfff, 0x1000, u16::MAX - 1]
            .into_iter()
            .flat_map(|at| [RowName::peer(at), RowName::own(at)]);
        for name in names.chain([RowName::NONE]) {
            keys.store().set_head(at, name);
            let more = (key.clone(), key.clone());
            assert_eq!(keys.store().head(at), name);
            assert_eq!(keys.store().word(at, LINK) / HOLDER, 3);
            drop(more);
            assert_eq!(keys.store().head(at), name);
            assert_eq!(keys.store().word(at, LINK) / HOLDER, 1);
            assert_eq!(key.as_str(), "shared/key");
        }
        drop(key);
        assert_eq!(keys.counts().used, 0);
    }

    /// The rows of a table that keep one key are listed from the last that joined, each leaves the list
    /// wherever it stands in it as its key is dropped where it lies, and one that left before its key was
    /// moved out is in it no more. Of a second table no row is listed. The same for rows that lie down
    /// from the first. Turned red by a row left named as its key goes, or by a row that takes the rest
    /// of the list with it.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn a_row_leaves_its_keys_list_as_its_key_is_dropped_in_it() {
        const ROWS: usize = 4;
        type Row = (u64, Option<KeyRef>);
        let step = core::mem::size_of::<Row>() as i32;
        for (down, gone) in [false, true]
            .into_iter()
            .flat_map(|down| (0..ROWS).map(move |gone| (down, gone)))
        {
            let keys = keys_of(256);
            let mut rows: [Row; ROWS] = Default::default();
            for row in &mut rows {
                row.1 = keys.key("shared/key").ok();
            }
            let base = NonNull::from(&mut rows).cast::<Row>();
            // The place `at` of a table lies here among the rows.
            let lies = |at: usize| if down { ROWS - 1 - at } else { at };
            // SAFETY: a row of the array each, which outlives every use of it here.
            let row = |at: usize| unsafe { &mut (*base.as_ptr().add(lies(at))).1 };
            let cells = (
                // SAFETY: as above.
                unsafe { base.add(lies(0)) }.cast::<u8>(),
                if down { -step } else { step },
                ROWS as u16,
            );
            for at in 0..ROWS {
                let key = row(at).as_ref().expect("made above");
                // SAFETY: the rows stand till the end of the turn, a listed one leaving its list first.
                unsafe { key.join_own(at, cells) };
            }
            // SAFETY: no row changes while the list is read.
            let listed = || -> std::vec::Vec<usize> {
                unsafe { keys.rows_on("shared/key") }
                    .map(|(name, _)| usize::from(name.place().expect("a row").1))
                    .collect()
            };
            assert_eq!(listed(), [3, 2, 1, 0]);
            *row(gone) = None;
            let left: std::vec::Vec<usize> = (0..ROWS).rev().filter(|at| *at != gone).collect();
            assert_eq!(listed(), left, "down {down}, gone {gone}");
            let moved = left[1];
            row(moved).as_ref().expect("a row").leave();
            let key = row(moved).take();
            assert_eq!(listed(), [left[0], left[2]]);
            let elsewhere = (0_u64, key.clone());
            let apart = elsewhere.1.as_ref().expect("cloned");
            // SAFETY: the row stands till the end of the turn, and is listed in no list.
            unsafe { apart.join_own(0, (NonNull::from(&elsewhere).cast(), step, 1)) };
            assert_eq!(listed(), [left[0], left[2]], "of a second table");
            for at in 0..ROWS {
                *row(at) = None;
            }
            assert!(key.as_ref().is_some_and(KeyRef::said_by_none));
            drop((key, elsewhere));
            assert_eq!(keys.counts().used, 0);
        }
    }

    /// A count of holders at its largest is counted down no more, so a block with more holders than
    /// its word names is never given back under one of them. Turned red by a drop that counts it down.
    #[test]
    fn a_count_of_holders_at_its_largest_keeps_the_block() {
        let keys = keys_of(128);
        let first = keys.key("shared/key").expect("room");
        let used = keys.counts().used;
        let at = first.parts().0;
        keys.store().set_word(at, LINK, !HEAD_LOW - HOLDER);
        let (second, third) = (first.clone(), first.clone());
        drop((second, third));
        assert_eq!(keys.store().word(at, LINK), !HEAD_LOW);
        drop(first);
        assert_eq!(keys.store().word(at, LINK), !HEAD_LOW);
        assert_eq!(keys.counts().used, used);
    }

    /// A holder that is not a block's last gives back its count alone: the block stays held, its
    /// text readable and nothing counted free, whether the holder is dropped or let go of in
    /// place. The last holder gives the whole block back, onto the free list where a held block
    /// lies above it. Turned red by a drop that releases the block while a holder is left (the
    /// `used` read after the first drop falls), or a release that leaves `used` or the free list
    /// as they were (the reads after the last holder goes).
    #[test]
    fn only_the_last_holder_of_a_block_gives_it_back() {
        let keys = keys_of(256);
        let kept = keys.key("held/twice").expect("room");
        let beside = keys.key("beside").expect("room");
        let used = keys.counts().used;
        let (at, block) = (kept.parts().0, kept.block_bytes());
        let mut holders = [kept.clone(), kept.clone()];
        drop(kept);
        assert_eq!(keys.counts().used, used, "two holders are left");
        assert!(free_blocks(&keys).is_empty(), "no block is free");
        holders[0].let_go();
        assert_eq!(holders[0].as_str(), "", "let go of in place");
        assert_eq!(holders[1].as_str(), "held/twice");
        assert_eq!(keys.counts().used, used, "one holder is left");
        drop(holders);
        assert_eq!(keys.counts().used, used - block);
        assert_eq!(
            free_blocks(&keys),
            [(at, block as u32)],
            "the block is free below the one still held"
        );
        drop(beside);
        assert_eq!(keys.counts().used, 0);
        assert!(
            free_blocks(&keys).is_empty(),
            "every block went back to the bump area"
        );
    }

    /// A table's key arena keeps a key as the arena does, refuses one past the `MAX_KEYEXPR_BYTES`
    /// of a session that states nothing, the build's, as a row of the static policy refuses it,
    /// before any room is asked, and one the arena has no room for as no room; a table handed no
    /// key arena keeps no key.
    #[test]
    fn a_tables_key_arena_keeps_a_key_or_says_why_not() {
        let block = block_bytes(crate::caps::MAX_KEYEXPR_BYTES).expect("the longest key");
        let keys = keys_of(block);
        let lent = LentKeys::from(keys);
        let long = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES + 1);
        assert_eq!(lent.key(&long).err(), Some(KeyUnkept::TooLong));
        assert_eq!(keys.counts().refused, 0, "a key too long asks no room");
        let longest = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES);
        let held = lent.key(&longest).expect("the arena holds the longest key");
        assert_eq!(held.as_str(), longest);
        assert_eq!(lent.key("k").err(), Some(KeyUnkept::NoRoom));
        assert_eq!(
            keys.counts().refused,
            1,
            "the arena counts the key it had no room for"
        );
        drop(held);
        assert_eq!(lent.key("k").map(|key| key.len()), Ok(1));
        assert_eq!(LentKeys::default().key("k").err(), Some(KeyUnkept::NoRoom));
        assert!(LentKeys::default().space().is_none());
    }

    /// A key a peer declared under an id is kept whatever its length where the session holds its own
    /// keys to the build's bound, past which none of them goes; one with no room is said to have none,
    /// counted, and a session that stated a bound under the build's holds the peer's keys to it too.
    /// Beside it one of the session's own finds room, in an arena of near blocks alone as in any other.
    /// Turned red by an arena that keeps a peer's key to any bound but its room, that takes the longer
    /// one of either, or that leaves the session's own no quarter of so small a one.
    #[test]
    fn a_peers_key_is_kept_past_the_bound_of_the_sessions_own() {
        use crate::caps::{MAX_KEYEXPR_BYTES, PEER_KEYS_RUN_LONGER};
        const LONG: usize = 5_000;
        let block = block_bytes(LONG).expect("a key of the arena");
        // Not one of the key alone, which would leave nothing to the session's own.
        let keys = keys_of(block + block / 2);
        let lent = LentKeys::from(keys);
        let longest = "k".repeat(LONG);
        const { assert!(LONG > MAX_KEYEXPR_BYTES, "PREMISE") };
        assert_eq!(lent.key(&longest).err(), Some(KeyUnkept::TooLong));
        assert_eq!(keys.counts().refused, 0, "a key too long asks no room");
        if !PEER_KEYS_RUN_LONGER {
            assert_eq!(lent.peer_key(&longest).err(), Some(KeyUnkept::TooLong));
            return;
        }
        let held = lent.peer_key(&longest).expect("the arena holds it");
        assert_eq!(held.as_str(), longest);
        let other = "o".repeat(LONG);
        assert_eq!(lent.peer_key(&other).err(), Some(KeyUnkept::NoRoom));
        assert_eq!(keys.counts().refused, 1);
        assert!(keys_of(block).key(&longest).is_ok(), "CONTROL: a whole key");
        let own = lent.key(&"s".repeat(MAX_KEYEXPR_BYTES));
        assert!(own.is_ok(), "one of the session's own beside it");
        drop(own);
        let tight = LentKeys::from(keys_of(block));
        assert_eq!(tight.peer_key(&longest).err(), Some(KeyUnkept::NoRoom));
        drop(held);
        assert_eq!(lent.peer_key("k").map(|key| key.len()), Ok(1));
        assert_eq!(
            LentKeys::default().peer_key("k").err(),
            Some(KeyUnkept::NoRoom)
        );

        let mut limits = SessionLimits::defaults();
        if limits.select_max_keyexpr_bytes(Quota::at_most(8)).is_ok() {
            let lent = LentKeys::from(keys_held_to(256, limits.max_keyexpr_bytes_held()));
            assert_eq!(
                lent.peer_key(&"k".repeat(9)).err(),
                Some(KeyUnkept::TooLong),
                "the bound the session stated is a peer's key's too"
            );
            assert!(lent.peer_key(&"k".repeat(8)).is_ok());
        }
    }

    /// An arena its owner's lock guards takes, shares and lets go of keys while the owner marks
    /// the lock held; a key let go of after the lock is let go of fails a debug build at once.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "that lock not held")]
    fn a_key_let_go_of_outside_its_owners_lock_fails() {
        let keys = keys_of(128);
        keys.guard_by_owner_lock(core::ptr::null(), held_by_every_thread);
        keys.owner_lock_taken();
        let key = keys.key("demo/guarded").expect("room");
        let shared = key.clone();
        drop(shared);
        keys.owner_lock_released();
        drop(key);
    }

    /// The CONTROL: the same key let go of while the lock is held, and an arena no lock guards,
    /// pass.
    #[test]
    fn a_key_let_go_of_under_its_owners_lock_passes() {
        let keys = keys_of(128);
        keys.guard_by_owner_lock(core::ptr::null(), held_by_every_thread);
        keys.owner_lock_taken();
        let key = keys.key("demo/guarded").expect("room");
        drop(key);
        keys.owner_lock_released();
        let unguarded = keys_of(128);
        drop(unguarded.key("demo/free").expect("room"));
        assert_eq!(keys.counts().used, 0);
    }

    /// An owner whose answer is that every thread holds its lock, which leaves its mark to say
    /// whether the lock is held.
    fn held_by_every_thread(_: *const ()) -> bool {
        true
    }

    /// An owner whose answer is that the calling thread does not hold its lock: the thread runs
    /// beside the one that holds it.
    fn held_by_another_thread(_: *const ()) -> bool {
        false
    }

    /// A key let go of by a thread that does not hold its arena's lock fails a debug build at
    /// once, though the mark says another thread holds the lock: the race the mark alone misses.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "that lock not held")]
    fn a_key_let_go_of_beside_the_thread_that_holds_its_lock_fails() {
        let keys = keys_of(128);
        let key = keys.key("demo/beside").expect("room");
        keys.guard_by_owner_lock(core::ptr::null(), held_by_another_thread);
        keys.owner_lock_taken();
        drop(key);
    }

    /// The CONTROL: the same key let go of once the owner holds the arena alone passes, and so
    /// does one let go of on a thread the owner answers holds the lock.
    #[test]
    fn a_key_let_go_of_by_its_owner_alone_passes() {
        let keys = keys_of(128);
        let alone = keys.key("demo/alone").expect("room");
        let held = keys.key("demo/held").expect("room");
        keys.guard_by_owner_lock(core::ptr::null(), held_by_another_thread);
        keys.owner_alone();
        drop(alone);
        keys.guard_by_owner_lock(core::ptr::null(), held_by_every_thread);
        keys.owner_lock_taken();
        drop(held);
        keys.owner_lock_released();
        assert_eq!(keys.counts().used, 0);
    }

    /// A key let go of in place reads as the empty key and is one holder fewer of its block: the
    /// block stays while another holder shares it, and goes back with the last, whose empty key
    /// then gives nothing back when it is dropped.
    #[test]
    fn a_key_let_go_of_in_place_leaves_the_empty_key() {
        let keys = keys_of(128);
        let mut key = keys.key("demo/let/go").expect("room");
        let mut shared = key.clone();
        let block = block_bytes("demo/let/go".len()).expect("short");
        key.let_go();
        assert_eq!(key.as_str(), "");
        assert_eq!(key.block_bytes(), 0);
        assert_eq!(keys.counts().used, block, "the share keeps the block");
        assert_eq!(shared.as_str(), "demo/let/go");
        shared.let_go();
        assert_eq!(keys.counts().used, 0, "the last holder gave the block back");
        drop((key, shared));
        assert_eq!(keys.counts().used, 0, "an empty key gives nothing back");
    }

    /// A key asked for by its text is found in whichever block holds it, one holder more of that
    /// block, past a free block before it; the start of a kept key, a text past one and the empty
    /// text are no block's, and a block given back holds no key.
    #[test]
    fn a_kept_key_is_found_by_its_text_past_free_blocks() {
        let keys = keys_of(256);
        let gone = keys.key("demo/kept/gone").expect("room");
        let held = keys.key("demo/kept/a").expect("room");
        drop(gone);
        assert_eq!(
            free_blocks(&keys).len(),
            1,
            "CONTROL: a free block lies before the key"
        );
        let used = keys.counts().used;
        let found = keys.kept("demo/kept/a").expect("the block that holds it");
        assert_eq!(found.as_str(), "demo/kept/a");
        assert_eq!(keys.counts().used, used, "a found key takes no block");
        assert!(keys.kept("demo/kept/").is_none(), "the start of a kept key");
        assert!(
            keys.kept("demo/kept/ab").is_none(),
            "a text past a kept key"
        );
        let empty = keys
            .kept("")
            .expect("the empty key, which every arena keeps");
        assert_eq!(
            (empty.as_str(), empty.block_bytes()),
            ("", 0),
            "of no block"
        );
        drop(held);
        assert_eq!(keys.counts().used, used, "the found key holds the block");
        drop(found);
        assert_eq!(keys.counts().used, 0);
        assert!(
            keys.kept("demo/kept/a").is_none(),
            "a block given back holds no key"
        );
    }

    /// A text no block of the arena may keep is looked for in none of them, one a block keeps is
    /// found, and one whose block was given back is looked for in none again, the others' texts still
    /// found. Turned red by a search that walks for every text (`KeySpace::kept`), or by a block made
    /// that no class counts, or one given back that its class counts still (`KeyStore::count_text`).
    #[test]
    fn a_text_no_block_may_keep_is_walked_for_in_none() {
        use crate::slot_map::finds::of_walks;
        let keys = keys_of(1024);
        let (first, other) = ("demo/marks/0", "demo/marks/1");
        assert_ne!(
            class_of(first.as_bytes()),
            class_of(other.as_bytes()),
            "CONTROL: two texts of two classes"
        );
        assert_eq!(of_walks(|| keys.kept(first).is_none()), (0, true));
        let held = keys.key(first).expect("room");
        assert_eq!(of_walks(|| keys.kept(other).is_none()), (0, true));
        assert_eq!(
            of_walks(|| keys.kept(first).as_ref() == Some(&held)),
            (1, true)
        );
        let schema = keys.bytes(other.as_bytes()).expect("room");
        assert_eq!(
            of_walks(|| keys.kept(other).is_none()),
            (0, true),
            "bytes no one reads as text are of no class"
        );
        for _ in 0..3 {
            let (gone, again) = (keys.key(other).expect("room"), keys.key(other));
            assert_eq!(
                again.as_ref(),
                Ok(&gone),
                "CONTROL: one block, counted once"
            );
            drop((gone, again));
            assert_eq!(
                of_walks(|| keys.kept(other).is_none()),
                (0, true),
                "its class counts it no more"
            );
        }
        drop(schema);
        assert_eq!(of_walks(|| keys.kept(other).is_none()), (0, true));
        assert_eq!(
            of_walks(|| keys.kept(first).as_ref() == Some(&held)),
            (1, true)
        );
    }

    /// Texts of one class are told apart by the walk, those shorter than the bytes a class is made of
    /// among them, and more of them than its count says are each found as the others go. Turned red by
    /// a class taken for the text, by a count that wraps into the next class's or the far area's mark,
    /// or by one counted off once it says no more how many there are (`KeyStore::count_text`).
    #[test]
    fn texts_of_one_class_are_told_apart() {
        let keys = keys_of(4096);
        let mut held: std::vec::Vec<_> = (0..128)
            .map(|at| std::format!("{at}"))
            .map(|text| (keys.key(&text).expect("room"), text))
            .collect();
        let far = keys.store().far.first().expect("an area");
        assert_eq!(
            (0..CLASSES)
                .map(|class| counted(far.classes.get(), class * COUNT_BITS))
                .max(),
            Some(UNCOUNTED),
            "CONTROL: more of a class than its count says"
        );
        assert_eq!(far.classes.get() & LAID, 0, "no block is far");
        assert!(keys.kept("128").is_none(), "of a class some text has");
        while let Some((gone, text)) = held.pop() {
            for (key, text) in &held {
                assert_eq!(keys.kept(text).as_ref(), Some(key), "{text}");
            }
            drop(gone);
            assert!(keys.kept(&text).is_none(), "{text}");
        }
        assert!(class_of(b"") < CLASSES * COUNT_BITS);
    }

    /// A key that takes a free block too short to split keeps the block's slack: its length still
    /// reads from the block, a walk finds it and steps over the slack to the next key, and the
    /// whole block goes back with it.
    #[test]
    fn a_key_in_a_block_with_slack_reads_and_gives_back_the_whole_block() {
        let keys = keys_of(256);
        let wide = keys.key("demo/slack/abcd").expect("room");
        let after = keys.key("demo/after").expect("room");
        let wide_bytes = wide.block_bytes();
        drop(wide);
        let narrow = keys.key("demo/slack/a").expect("the free block");
        assert!(
            block_bytes("demo/slack/a".len()).expect("short") < wide_bytes,
            "CONTROL: the key's own block is shorter than the free block it took"
        );
        assert_eq!(
            narrow.block_bytes(),
            wide_bytes,
            "the slack stays with the key"
        );
        assert_eq!(narrow.as_str(), "demo/slack/a");
        let found = keys.kept("demo/slack/a").expect("found with its slack");
        let next = keys
            .kept("demo/after")
            .expect("the walk steps over the slack");
        assert_eq!(next.as_str(), "demo/after");
        drop((narrow, found, after, next));
        assert_eq!(keys.counts().used, 0);
        assert!(
            free_blocks(&keys).is_empty(),
            "every block went back to the bump area"
        );
    }

    /// A key kept apart as its raw parts is still one of its block's holders: adopted back, it
    /// reads its text and lets go of the block as the key would have.
    #[test]
    fn a_key_kept_apart_is_adopted_back_as_its_holder() {
        let keys = keys_of(128);
        let (at, _) = keys.key("demo/raw").expect("room").into_raw();
        assert!(keys.counts().used > 0, "the raw parts hold the block");
        // SAFETY: no lock guards the arena, which the test holds alone.
        let locked = unsafe { KeysLocked::vouched(&keys) };
        // SAFETY: the parts are the raw form of a key of this arena, adopted once.
        let key = unsafe { locked.adopt(at) };
        assert_eq!(key.as_str(), "demo/raw");
        drop(key);
        assert_eq!(keys.counts().used, 0);
    }

    /// A key kept apart by its text alone is adopted back as the holder of its block, found from the
    /// text's address, behind a second key so its block does not start the blocks; the empty key is
    /// adopted as no block. Turned red by a block found at another place than the one the text's
    /// header lies at, which reads another key's text or lets go of the wrong block.
    #[test]
    fn a_key_kept_apart_by_its_text_is_adopted_back_by_it() {
        let keys = keys_of(256);
        let first = keys.key("demo/first").expect("room");
        let second = keys.key("demo/second/key").expect("room");
        let text = NonNull::from(second.as_str().as_bytes()).cast::<u8>();
        let len = second.as_str().len();
        let _ = second.into_raw();
        let used = keys.counts().used;
        // SAFETY: no lock guards the arena, which the test holds alone.
        let locked = unsafe { KeysLocked::vouched(&keys) };
        // SAFETY: the text of a key of this arena kept apart, adopted once.
        let key = unsafe { locked.adopt_text(text, len) };
        assert_eq!(key.as_str(), "demo/second/key");
        drop(key);
        assert!(
            keys.counts().used < used,
            "the adopted key's block went back"
        );
        assert_eq!(first.as_str(), "demo/first", "the other block is untouched");
        drop(first);
        assert_eq!(keys.counts().used, 0);
        // SAFETY: the empty key takes no block; its text is read nowhere.
        let adopted = unsafe { locked.adopt_text(NonNull::dangling(), 0) };
        assert_eq!(adopted.as_str(), "");
        assert_eq!(adopted.parts().0, NIL, "the empty key holds no block");
    }

    /// A holder kept apart keeps the block after the row that held the key lets go of it: the text
    /// reads back where it lies, and the block is given back once the holder is adopted and
    /// dropped. A key is of its own arena alone. Turned red by a hold that takes no count, which
    /// gives the block back with the row.
    #[test]
    fn a_holder_kept_apart_keeps_the_block_past_its_row() {
        let keys = keys_of(128);
        let other = keys_of(128);
        let row = keys.key("demo/held").expect("room");
        assert!(row.is_of(&keys));
        assert!(!row.is_of(&other), "a key is of its own arena alone");
        let (at, len) = row.hold_apart();
        drop(row);
        assert!(
            keys.counts().used > 0,
            "the holder kept apart holds the block"
        );
        // SAFETY: the parts are a holder of a key of this arena, read while held.
        assert_eq!(unsafe { keys.held_text(at, len) }, "demo/held");
        // SAFETY: no lock guards the arena, which the test holds alone.
        let locked = unsafe { KeysLocked::vouched(&keys) };
        // SAFETY: the parts are the holder's, adopted once.
        drop(unsafe { locked.adopt(at) });
        assert_eq!(keys.counts().used, 0, "the last holder gave the block back");
        let (at, len) = keys.key("").expect("the empty key").hold_apart();
        // SAFETY: the empty key holds no block, and reads as itself.
        assert_eq!(unsafe { keys.held_text(at, len) }, "");
    }

    /// A key the arena keeps is asked for through the proof of a hold of its lock as one holder
    /// more of the block that keeps it, a key held apart is made a holder again through it, and the
    /// block goes back with the last holder. Turned red by a proof whose ask takes a second block
    /// for a text the arena keeps, or whose adopted key is no holder of its block.
    #[test]
    fn a_hold_of_the_lock_asks_for_shares_and_adopts_a_key() {
        let keys = keys_of(128);
        keys.guard_by_owner_lock(core::ptr::null(), held_by_every_thread);
        keys.owner_lock_taken();
        // SAFETY: the owner marked its lock held, and every thread holds it.
        let locked = unsafe { KeysLocked::vouched(&keys) };
        let block = block_bytes("demo/locked".len()).expect("short");
        let row = locked.shared("demo/locked").expect("room");
        let apart = locked
            .shared("demo/locked")
            .expect("the block that keeps it");
        assert_eq!(keys.counts().used, block, "the second ask shares the block");
        let (at, _) = apart.into_raw();
        drop(row);
        assert_eq!(
            keys.counts().used,
            block,
            "the key held apart keeps the block"
        );
        // SAFETY: the parts are the raw form of a key of this arena, adopted once.
        let adopted = unsafe { locked.adopt(at) };
        assert_eq!(adopted.as_str(), "demo/locked");
        drop(adopted);
        assert_eq!(keys.counts().used, 0, "the adopted holder was the last");
        keys.owner_lock_released();
    }

    /// A key the arena has no room for is refused through the proof as a row's is: nothing taken,
    /// the refusal counted. Turned red by an ask that bypasses the arena's room.
    #[test]
    fn a_hold_of_the_lock_is_refused_a_key_past_the_arenas_room() {
        let keys = keys_of(block_bytes(4).expect("short"));
        // SAFETY: no lock guards the arena, which the test holds alone.
        let locked = unsafe { KeysLocked::vouched(&keys) };
        assert_eq!(
            locked.shared("demo/far/too/long").err(),
            Some(KeyUnkept::NoRoom)
        );
        assert_eq!(keys.counts().used, 0, "a refusal takes nothing");
        assert_eq!(keys.counts().refused, 1, "the arena counts the refusal");
        let fits = locked
            .shared("demo")
            .expect("CONTROL: a key the room holds");
        assert_eq!(keys.counts().used, block_bytes(4).expect("short"));
        drop(fits);
    }

    /// The proof of a hold of a lock stays on the thread that holds the lock. Turned red, at build,
    /// by a proof that is `Send` or `Sync`: the call below is then ambiguous.
    #[test]
    fn a_hold_of_the_lock_crosses_no_thread() {
        trait AmbiguousIfSendOrSync<A> {
            fn some_item() {}
        }
        impl<T: ?Sized> AmbiguousIfSendOrSync<()> for T {}
        impl<T: ?Sized + Send> AmbiguousIfSendOrSync<u8> for T {}
        impl<T: ?Sized + Sync> AmbiguousIfSendOrSync<u16> for T {}
        <KeysLocked<'static> as AmbiguousIfSendOrSync<_>>::some_item();
    }

    /// A key arena keeps keys up to the `MAX_KEYEXPR_BYTES` its creator lent it with, lowered
    /// under the build's, and refuses one byte more as too long, asking no room and counting
    /// nothing; a build whose domain is its own value alone has no lower bound to state.
    #[test]
    fn a_key_arena_holds_keys_to_the_bound_it_was_lent_with() {
        let mut limits = SessionLimits::defaults();
        if limits.select_max_keyexpr_bytes(Quota::at_most(8)).is_err() {
            assert!(
                <crate::limits::MaxKeyexprBytes as crate::limit_binding::LimitSpec>::DOMAIN
                    .is_singleton(),
                "only a domain of one value refuses a lower bound"
            );
            return;
        }
        let keys = keys_held_to(256, limits.max_keyexpr_bytes_held());
        assert!(keys.holds_key(8));
        assert!(!keys.holds_key(9));
        let lent = LentKeys::from(keys);
        let past = "k".repeat(9);
        assert_eq!(lent.key(&past).err(), Some(KeyUnkept::TooLong));
        assert_eq!(
            (keys.counts().used, keys.counts().refused),
            (0, 0),
            "a key past the bound takes and counts nothing"
        );
        let at = "k".repeat(8);
        let held = lent.key(&at).expect("a key of the bound itself is kept");
        assert_eq!(held.as_str(), at);
        let wide = keys_of(256);
        assert!(
            wide.holds_key(9),
            "an arena lent with the build's bound keeps the longer key"
        );
    }

    /// An arena refuses a key arena whose span is past what it has left, taking nothing, and one
    /// past the key arena's own address space.
    #[test]
    fn an_arena_refuses_a_key_arena_past_what_is_left() {
        let span = KeySpace::span_bytes(64).expect("fits");
        let mut arena = arena_of(span);
        let longest = SessionLimits::defaults().max_keyexpr_bytes_held();
        assert_eq!(
            arena.lend_keys(65, longest).err(),
            Some(LendRefused::Exhausted {
                asked: KeySpace::span_bytes(65),
                left: span,
            })
        );
        assert_eq!(arena.high_water(), 0, "a refused key arena takes nothing");
        assert_eq!(KeySpace::span_bytes(MAX_KEY_ARENA_BYTES + 1), None);
        assert!(arena.lend_keys(64, longest).is_ok());
    }

    /// A key arena a region holds is all zero bytes until its session opens; opened, its blocks are
    /// every byte it holds, none taken, so one key of all of them is kept and the next refused. A
    /// table's key maker of zero bytes was handed no arena. Turned red by a `KeyArena` whose
    /// blocks are not the span `KeySpace::over` is told of.
    #[test]
    fn a_key_arena_of_zero_bytes_opens_to_every_block() {
        const BYTES: usize = 256;
        // SAFETY: `KeyArena` is `ZeroEmpty`: all zero bytes are an arena not yet opened.
        let zeroed: KeyArena<BYTES> = unsafe { core::mem::zeroed() };
        let arena: &'static mut KeyArena<BYTES> =
            std::boxed::Box::leak(std::boxed::Box::new(zeroed));
        // SAFETY: leaked, so the arena never moves nor goes back, and only the space reaches it.
        let keys = unsafe { arena.space(SessionLimits::defaults().max_keyexpr_bytes_held()) };
        let counts = keys.counts();
        assert_eq!(
            (counts.bytes, counts.used, counts.untouched, counts.refused),
            (BYTES, 0, BYTES, 0)
        );
        let whole = "k".repeat(BYTES - BLOCK_HEADER);
        let held = keys.key(&whole).expect("one key takes every block");
        assert_eq!(held.block_bytes(), BYTES);
        assert!(keys.key("k").is_err(), "no block is left");
        drop(held);
        assert_eq!(keys.counts().used, 0);
        // SAFETY: `LentKeys` is `ZeroEmpty`.
        let unhanded: LentKeys = unsafe { core::mem::zeroed() };
        assert!(unhanded.space().is_none());
    }

    /// A space whose state lies apart from its blocks keeps each key in its blocks and writes its
    /// state alone where the state lies: the state's bytes are written at the open, the blocks'
    /// bytes untouched until a key is made, and the key's text lies in the blocks. Turned red by a
    /// space that reads its blocks as the bytes after its state (`KeySpace::over`), which would
    /// write the key past the state's field.
    #[test]
    fn a_key_space_keeps_its_state_apart_from_its_blocks() {
        const BYTES: usize = 128;
        #[repr(C, align(16))]
        struct Blocks([u8; BYTES]);
        // SAFETY: `KeyHead` is `ZeroEmpty`: all zero bytes are a space not yet opened.
        let head: &'static mut KeyHead =
            std::boxed::Box::leak(std::boxed::Box::new(unsafe { core::mem::zeroed() }));
        let blocks: &'static mut Blocks =
            std::boxed::Box::leak(std::boxed::Box::new(Blocks([0; BYTES])));
        let blocks_at = NonNull::from(&mut *blocks).cast::<u8>();
        // SAFETY: both leaked, apart, never moved nor given back, reached only through the space.
        let keys = unsafe {
            KeyHead::space_at(
                NonNull::from(head),
                blocks_at,
                BYTES,
                SessionLimits::defaults().max_keyexpr_bytes_held(),
            )
        };
        let span = blocks_at.as_ptr() as usize..blocks_at.as_ptr() as usize + BYTES;
        // SAFETY: the blocks are read while no key of them is made or written.
        let untouched = unsafe { core::slice::from_raw_parts(blocks_at.as_ptr(), BYTES) };
        assert!(
            untouched.iter().all(|byte| *byte == 0),
            "the open writes no block"
        );
        let counts = keys.counts();
        assert_eq!(
            (counts.bytes, counts.used, counts.untouched, counts.refused),
            (BYTES, 0, BYTES, 0)
        );
        let key = keys.key("demo/apart").expect("room");
        assert!(
            span.contains(&(key.as_ptr() as usize)),
            "the key's text lies in the blocks"
        );
        assert_eq!(&*key, "demo/apart");
    }

    /// A space opened over a state that is not zero stops a build with debug assertions, as the open
    /// writes no count and would read what lay there. Turned red by a state taken as it lies.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic = "a key space opens over a state of zero bytes"]
    fn a_key_space_over_a_state_not_zero_stops_a_debug_build() {
        const BYTES: usize = 128;
        #[repr(C, align(16))]
        struct Blocks([u8; BYTES]);
        let mut head = KeyHead {
            state: core::mem::MaybeUninit::new([1; KeySpace::STATE_BYTES]),
        };
        let mut blocks = Blocks([0; BYTES]);
        // SAFETY: both are this frame's, apart and valid for the call, which stops before a space
        // is made; the state's bytes are not zero, which is what the call is to refuse.
        unsafe {
            KeyHead::space_at(
                NonNull::from(&mut head),
                NonNull::from(&mut blocks).cast::<u8>(),
                BYTES,
                SessionLimits::defaults().max_keyexpr_bytes_held(),
            )
        };
    }

    /// A text the arena keeps is one block, whichever way a key of it is asked for: the arena's
    /// own key, a table's key maker, the proof of a hold of the lock and a peer's key text all
    /// hold the block the first made, and compare equal by it; a key of another arena of the
    /// same text compares equal by its text. Turned red by a way that makes a second block (the
    /// first `used` read), or an equality that reads the blocks of keys of two arenas.
    #[test]
    fn an_interned_text_is_one_block_by_every_path() {
        let keys = keys_of(256);
        let block = block_bytes("demo/one".len()).expect("short");
        let first = keys.key("demo/one").expect("room");
        let made = KeyMaker::key(&LentKeys::from(keys), "demo/one").expect("room");
        // SAFETY: no lock guards the arena, which the test holds alone.
        let locked = unsafe { KeysLocked::vouched(&keys) };
        let asked = locked.shared("demo/one").expect("room");
        let peer =
            crate::id_map::key_text_as::<crate::bounded::Lent>(&LentKeys::from(keys), "demo/one")
                .expect("room");
        assert_eq!(keys.counts().used, block, "one block for the text");
        for key in [&made, &asked, &peer] {
            assert_eq!(key.parts(), first.parts(), "the first key's block");
            assert_eq!(*key, first);
        }
        let other = keys.key("demo/two").expect("room");
        assert_ne!(other, first, "another text is another block");
        let elsewhere = keys_of(64).key("demo/one").expect("room");
        assert_eq!(elsewhere, first, "keys of two arenas compare by their text");
        drop((first, made, asked));
        assert_eq!(
            keys.counts().used,
            2 * block,
            "the last holder keeps the block"
        );
        drop((peer, other));
        assert_eq!(keys.counts().used, 0);
    }

    /// Bytes no one reads as text are a block of their own kind, which a key never shares: a key of
    /// the same bytes takes a block of its own, the arena finds no key in the bytes' block, and
    /// bytes kept after the key take a block of their own too. Turned red by a walk that reads a
    /// block of bytes as a key's (the first `kept` read), or bytes kept in a key's block.
    #[test]
    fn an_interned_text_never_shares_a_block_of_bytes() {
        let keys = keys_of(256);
        let block = block_bytes("demo/mixed".len()).expect("short");
        let schema = keys.bytes(b"demo/mixed").expect("room");
        assert!(keys.kept("demo/mixed").is_none(), "bytes are no key");
        let key = keys.key("demo/mixed").expect("room");
        assert_ne!(key.parts().0, schema.parts().0, "the key's own block");
        assert_eq!(keys.counts().used, 2 * block);
        let again = keys.bytes(b"demo/mixed").expect("room");
        assert_ne!(again.parts().0, key.parts().0, "bytes take no key's block");
        assert_eq!(keys.counts().used, 3 * block);
        drop(key);
        assert!(keys.kept("demo/mixed").is_none(), "only the bytes are left");
        assert_eq!(schema.as_bytes(), b"demo/mixed");
        drop((schema, again));
        assert_eq!(keys.counts().used, 0);
    }

    /// An arena with no room left keeps a text it keeps already, as the block that keeps it, taking
    /// nothing and refusing nothing; a text it does not keep, and bytes, are refused and counted.
    /// Turned red by a key that asks for room before it looks for the text's block.
    #[test]
    fn an_interned_text_a_full_arena_keeps_takes_no_room() {
        let block = block_bytes("demo/full".len()).expect("short");
        let keys = keys_of(block);
        let lent = LentKeys::from(keys);
        let first = keys.key("demo/full").expect("the one block");
        assert_eq!(keys.counts().untouched, 0, "no room is left");
        let again = KeyMaker::key(&lent, "demo/full").expect("the block that keeps it");
        assert_eq!(again.parts(), first.parts());
        assert_eq!(keys.counts().refused, 0, "nothing asked for room");
        assert_eq!(
            KeyMaker::key(&lent, "demo/other").err(),
            Some(KeyUnkept::NoRoom)
        );
        assert!(
            keys.bytes(b"demo/full").is_err(),
            "bytes take a block of their own"
        );
        assert_eq!((keys.counts().used, keys.counts().refused), (block, 2));
        drop((first, again));
        assert_eq!(keys.counts().used, 0);
    }
}
