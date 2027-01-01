// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The table an advanced subscriber's sources lie in, of both kinds: a row for each source it met,
//! up to as many as the build states ([`caps::MAX_ADVANCED_SOURCES`]). The first rows lie in the
//! subscriber's own part; where the build orders more, the rest lie in blocks of the memory the
//! subscriber holds samples back in, each taken as the first source past the ones before it is met
//! and as long as all of those together, so a subscriber of few publishers pays for few.
//!
//! A source keeps its row for as long as the subscriber stands, or until the sweep of the sources
//! that went away (`advanced-retention`) lets it go. One met with no row left has none and is not
//! ordered: no other source loses its place in its order for it.

use core::mem::MaybeUninit;
use core::ptr::NonNull;

use wz_session_core::bounded::ZeroEmpty;
use wz_session_core::caps;
use wz_session_core::diag::Doublings;

#[cfg(feature = "engine-host")]
use crate::advanced_subscriber::host::SourceJob;

/// A row's generation, which a get's tag carries ([`SourceTag`]). The sweep
/// (`advanced-retention`) lets a source go whatever it waits on, so there it is a count moved on
/// each time the row is let go of, and a get whose source went finds another count in the row.
#[cfg(feature = "advanced-retention")]
type Generation = u32;

/// A row's generation where no sweep runs: a source keeps its row while the subscriber stands, so
/// the slot alone names it and the generation is nothing.
#[cfg(all(feature = "advanced-recovery", not(feature = "advanced-retention")))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Generation;

/// The most rows that lie in the subscriber's own part.
const PART_ROWS: usize = 16;

/// Whether a subscriber of the build may order more sources than its own part has rows.
const MANY_SOURCES: bool = caps::MAX_ADVANCED_SOURCES > PART_ROWS;

/// The rows that lie in the subscriber's own part: every one of a build that orders few sources.
pub(crate) const OWN_ROWS: usize = if MANY_SOURCES {
    PART_ROWS
} else {
    caps::MAX_ADVANCED_SOURCES
};

/// The most blocks the rows past [`OWN_ROWS`] lie in: none in a build that orders no more.
pub(crate) const BLOCKS: usize = {
    let (mut rows, mut blocks) = (OWN_ROWS, 0);
    while rows < caps::MAX_ADVANCED_SOURCES {
        rows = rows.saturating_mul(2);
        blocks += 1;
    }
    blocks
};

/// The slot of the first row of `block`: as many rows lie before it.
const fn first_of(block: usize) -> usize {
    OWN_ROWS << block
}

/// How many rows `block` holds: as many as lie before it, up to the build's most.
pub(crate) const fn rows_of(block: usize) -> usize {
    let first = first_of(block);
    let left = caps::MAX_ADVANCED_SOURCES.saturating_sub(first);
    if left < first {
        left
    } else {
        first
    }
}

/// The block the row in `slot`, past [`OWN_ROWS`], lies in and its place there.
pub(crate) fn place_of(slot: usize) -> (usize, usize) {
    let block = (slot / OWN_ROWS.max(1)).checked_ilog2().unwrap_or(0) as usize;
    (block, slot.saturating_sub(first_of(block)))
}

/// The row of the source a get was asked for, by which the get's end reaches the row again with no
/// search of the table: its slot in its kind's table and the row's generation, so a get whose
/// source was let go of while it was in flight reaches no other source that took the row.
#[cfg(feature = "advanced-recovery")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceTag {
    slot: usize,
    generation: Generation,
}

#[cfg(feature = "advanced-recovery")]
impl SourceTag {
    /// The slot of the row, which a host keeps a source's periodic job in and a test compares two
    /// tags by.
    pub fn slot(self) -> usize {
        self.slot
    }

    /// The bits a tag's word takes at most: its slot's and a generation's, which leaves the word's
    /// top six to a holder of it.
    #[cfg(any(test, feature = "engine-host"))]
    pub(crate) const WORD_BITS: u32 = SLOT_BITS + u32::BITS;

    /// The tag as one word of at most `Self::WORD_BITS` bits, which a get's row keeps and its end
    /// hands back: the slot in the low `SLOT_BITS`, the generation above them.
    pub fn word(self) -> u64 {
        // A slot is below the table's rows, which fit the slot's bits (asserted below).
        self.slot as u64 | (generation_word(self.generation) << SLOT_BITS)
    }

    /// The tag [`Self::word`] made `word` of.
    pub fn of_word(word: u64) -> Self {
        Self {
            slot: (word & ((1 << SLOT_BITS) - 1)) as usize,
            generation: generation_of_word(word >> SLOT_BITS),
        }
    }
}

/// The bits of a tag's word its slot takes.
#[cfg(feature = "advanced-recovery")]
const SLOT_BITS: u32 = 26;

#[cfg(feature = "advanced-recovery")]
const _: () = assert!(
    caps::MAX_ADVANCED_SOURCES <= 1 << SLOT_BITS,
    "a slot fits the bits of a tag's word"
);

/// A generation as the bits of a tag's word above the slot.
#[cfg(feature = "advanced-retention")]
fn generation_word(generation: Generation) -> u64 {
    u64::from(generation)
}

/// The generation the bits of a tag's word above the slot carry: a word made of a tag carries
/// no more than a generation's bits.
#[cfg(feature = "advanced-retention")]
fn generation_of_word(word: u64) -> Generation {
    Generation::try_from(word).unwrap_or_default()
}

/// Where no sweep runs a generation is nothing, and takes no bit of the word.
#[cfg(all(feature = "advanced-recovery", not(feature = "advanced-retention")))]
fn generation_word(_generation: Generation) -> u64 {
    0
}

/// [`generation_word`]'s inverse where no sweep runs: nothing.
#[cfg(all(feature = "advanced-recovery", not(feature = "advanced-retention")))]
fn generation_of_word(_word: u64) -> Generation {
    Generation
}

/// A row of the table: the source it holds, by its key and its state, and none while `held` is not
/// set, as in a zeroed row.
struct Row<K, V> {
    held: bool,
    /// The generation a tag names the row by, moved on as its source is let go of.
    #[cfg(feature = "advanced-recovery")]
    generation: Generation,
    source: MaybeUninit<(K, V)>,
}

impl<K, V> Row<K, V> {
    /// The source the row holds.
    fn source(&self) -> Option<(&K, &V)> {
        if !self.held {
            return None;
        }
        // SAFETY: `Self::put` writes the source before it counts the row held, and `Self::let_go`
        // counts it free before the source is read out.
        let (key, value) = unsafe { self.source.assume_init_ref() };
        Some((key, value))
    }

    /// The source the row holds, its state to change.
    fn source_mut(&mut self) -> Option<(&K, &mut V)> {
        if !self.held {
            return None;
        }
        // SAFETY: as `Self::source`'s.
        let (key, value) = unsafe { self.source.assume_init_mut() };
        Some((key, value))
    }

    /// Hold the source `key` of state `value`, the one held before, if any, let go of.
    fn put(&mut self, key: K, value: V) {
        self.let_go();
        self.source.write((key, value));
        self.held = true;
    }

    /// Let the source the row holds go: the row is free.
    fn let_go(&mut self) {
        if core::mem::take(&mut self.held) {
            // SAFETY: as `Self::source`'s; the row is counted free, so the source goes once.
            unsafe { self.source.assume_init_drop() };
        }
    }
}

wz_session_core::thin_fn_mut! {
    /// What a table takes a block of its rows of: `bytes` bytes on [`ROWS_ALIGN`] that stay where
    /// they are and are the table's alone while it stands, or none.
    pub(super) struct Room: FnMut(bytes: usize) -> Option<NonNull<u8>>;
}

/// What the first byte of a block of rows lies on.
pub(super) const ROWS_ALIGN: usize = 8;

/// The sources a subscriber orders at once.
// `repr(C)`, the count before the rows it bounds, as the state lays its own words
// ([`State`](super::State)).
#[repr(C)]
pub(super) struct Sources<K, V> {
    /// How many slots, from the first, have held a source: every row past them is free, or not made
    /// yet, so a scan stops there. A bound the compiler cannot see keeps each scan one loop, where
    /// the table's constant length had it copied out once for each row.
    used: usize,
    /// The samples that went on unordered for want of a row for their source.
    unordered: Doublings,
    /// The rows of the subscriber's own part, the first slots.
    own: [Row<K, V>; OWN_ROWS],
    /// The blocks of the slots past them, each taken of a [`Room`] as the first of its slots is.
    more: [Option<NonNull<Row<K, V>>>; BLOCKS],
}

// SAFETY: zeroes are counts of nothing, blocks of none and rows that hold none, whose source is
// bytes no one reads.
unsafe impl<K, V> ZeroEmpty for Sources<K, V> {}

impl<K, V> Sources<K, V> {
    /// How many rows of `block` have held a source, of a table `used` slots of which have.
    fn used_in(block: usize, used: usize) -> usize {
        used.saturating_sub(first_of(block)).min(rows_of(block))
    }

    /// The rows that have held a source among the table's own, for the first `part`, or of the block
    /// after it.
    fn part(&self, part: usize) -> &[Row<K, V>] {
        let rows = match part.checked_sub(1) {
            None => self.own.get(..self.used.min(OWN_ROWS)),
            Some(block) => {
                let rows = Self::used_in(block, self.used);
                let at = self.more.get(block).copied().flatten();
                // SAFETY: a block's rows were made whole as it was taken (`take_block`), and are the
                // table's while it stands.
                at.map(|at| unsafe { core::slice::from_raw_parts(at.as_ptr(), rows) })
            }
        };
        rows.unwrap_or(&[])
    }

    /// The first slot whose row `hit` picks among those that have held a source.
    // Two plain loops: over an iterator that chains the parts each search is laid out once for each
    // kind of part, and again for the block it stands in.
    fn position(&self, hit: impl Fn(&Row<K, V>) -> bool) -> Option<usize> {
        let (mut first, mut part) = (0, 0);
        // The parts are filled in their order, so the first that has held no source is past them all.
        // Not a count of the parts, whose constant length had the search laid out once for each.
        loop {
            let rows = self.part(part);
            if rows.is_empty() {
                return None;
            }
            if let Some(at) = rows.iter().position(&hit) {
                return Some(first + at);
            }
            first += rows.len();
            part += 1;
        }
    }

    /// The row in `slot`, whose block was taken: none past the table's.
    fn row_mut(&mut self, slot: usize) -> Option<&mut Row<K, V>> {
        if slot < OWN_ROWS {
            return self.own.get_mut(slot);
        }
        let (block, place) = place_of(slot);
        let at = (*self.more.get(block)?)?;
        if place >= rows_of(block) {
            return None;
        }
        // SAFETY: as `Self::part`'s, the table borrowed for this alone.
        Some(unsafe { at.add(place).as_mut() })
    }

    /// The bytes of `block`: its rows, and after them, where a host starts jobs, the place of each
    /// one's ([`Self::jobs_of`]).
    fn block_bytes(block: usize) -> usize {
        let row = core::mem::size_of::<Row<K, V>>();
        #[cfg(feature = "engine-host")]
        let row = row + core::mem::size_of::<SourceJob>();
        rows_of(block) * row
    }

    /// Whether the row in `slot`, never held, has its place, the block it starts taken of `room`.
    fn has_room(&mut self, slot: usize, room: Room<'_>) -> bool {
        const {
            assert!(
                core::mem::align_of::<Row<K, V>>() <= ROWS_ALIGN,
                "a block's rows lie on its first byte"
            );
        }
        if !(OWN_ROWS..caps::MAX_ADVANCED_SOURCES).contains(&slot) {
            return slot < OWN_ROWS;
        }
        let (block, _) = place_of(slot);
        self.more
            .get_mut(block)
            .is_some_and(|at| at.is_some() || take_block(at, Self::block_bytes(block), room))
    }

    /// The block `slot` starts and the places of the jobs of its rows, each running none as the
    /// block is taken: none for a slot that starts no block.
    #[cfg(feature = "engine-host")]
    pub(super) fn jobs_of(&self, slot: usize) -> Option<(usize, NonNull<SourceJob>)> {
        let (block, place) = place_of(slot);
        if slot < OWN_ROWS || place != 0 {
            return None;
        }
        let at = (*self.more.get(block)?)?;
        // SAFETY: the jobs' places follow the block's rows, inside it (`Self::block_bytes`).
        Some((block, unsafe { at.add(rows_of(block)) }.cast()))
    }

    /// Where the rows past the subscriber's own lie: every block taken of a [`Room`], for as long as
    /// the table stands.
    #[cfg(feature = "advanced-recovery")]
    pub(super) fn blocks(&self) -> impl Iterator<Item = NonNull<u8>> + Clone + '_ {
        self.more.iter().flatten().map(|at| at.cast())
    }

    /// Count a sample that went on unordered for want of a row for its source, and answer how many
    /// did where the log is to be told ([`Doublings::count`]).
    pub(super) fn count_unordered(&mut self) -> Option<u32> {
        self.unordered.count()
    }
}

/// Take `bytes` bytes of `room` for the block `at` names, its rows holding none: whether it had
/// them.
// Out of line: only the first source of a block comes here.
#[cold]
#[inline(never)]
fn take_block<R>(at: &mut Option<NonNull<R>>, bytes: usize, mut room: Room<'_>) -> bool {
    let Some(block) = room.call(bytes) else {
        return false;
    };
    // SAFETY: `Room`'s: so many bytes, the table's alone.
    unsafe { block.write_bytes(0, bytes) };
    *at = Some(block.cast());
    true
}

impl<K, V> Drop for Sources<K, V> {
    fn drop(&mut self) {
        // A source that holds nothing leaves nothing to walk the table for as it goes, and the
        // memory its blocks lie in may have gone back before it.
        if core::mem::needs_drop::<(K, V)>() {
            for slot in 0..self.used {
                if let Some(row) = self.row_mut(slot) {
                    row.let_go();
                }
            }
        }
        #[cfg(not(feature = "advanced-recovery"))]
        for (block, at) in self.more.iter().enumerate() {
            let laid = core::alloc::Layout::from_size_align(Self::block_bytes(block), ROWS_ALIGN);
            if let (Some(at), Ok(laid)) = (at, laid) {
                // SAFETY: `heap_room` allocated the block of this layout, and it goes once, here.
                unsafe { alloc::alloc::dealloc(at.as_ptr().cast(), laid) };
            }
        }
    }
}

impl<K: PartialEq + Clone, V> Sources<K, V> {
    /// A table with no source.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub(super) fn new() -> Self {
        // SAFETY: `ZeroEmpty`'s: a table of zeroes is valid, and holds no source.
        unsafe { MaybeUninit::zeroed().assume_init() }
    }

    /// The slot of `key`'s row.
    // Out of line: a meeting of a source and the callers that only look (a heartbeat, a late
    // publisher, a token's word, a get's end) share this one body of the lookup.
    #[inline(never)]
    fn find(&self, key: &K) -> Option<usize> {
        self.position(|row| row.source().is_some_and(|(held, _)| held == key))
    }

    /// Whether `key` has a row.
    #[cfg(feature = "advanced-recovery")]
    pub(super) fn contains_key(&self, key: &K) -> bool {
        self.find(key).is_some()
    }

    /// The row of `key` and its slot, if it has one: the liveliness token's word on a timestamped
    /// source, and a hole no listener stood for, which name it by its key alone.
    #[cfg(any(
        all(test, feature = "advanced-recovery"),
        all(feature = "advanced-history", feature = "advanced-retention"),
        feature = "engine-host"
    ))]
    pub(super) fn get_mut(&mut self, key: &K) -> Option<(usize, &mut V)> {
        let slot = self.find(key)?;
        let (_, value) = self.row_mut(slot)?.source_mut()?;
        Some((slot, value))
    }

    /// The row of `key` and its slot: made with `make` when `key` has none, in a row let go or in
    /// the next one never held, its block taken of `room` where it starts one. `None` when no row
    /// is left: the sources that have one keep theirs.
    #[cfg(any(test, not(feature = "advanced-recovery")))]
    pub(super) fn entry(
        &mut self,
        key: &K,
        make: impl FnOnce() -> V,
        room: Room<'_>,
    ) -> Option<(usize, &mut V)> {
        let (slot, fresh) = self.meet(key, room)?;
        if fresh {
            self.put(slot, key, make());
        }
        let (_, value) = self.row_mut(slot)?.source_mut()?;
        Some((slot, value))
    }

    /// The slot of `key`'s row, and whether its row is yet to be made ([`Self::entry`]).
    // Out of line: a sample's, a beacon's and a token's meeting of their source find its row
    // through this one body; only the value a new source's row holds is made by the caller.
    #[inline(never)]
    fn meet(&mut self, key: &K, room: Room<'_>) -> Option<(usize, bool)> {
        if let Some(slot) = self.find(key) {
            return Some((slot, false));
        }
        // Where no sweep runs, no row that held a source is let go of.
        #[cfg(feature = "advanced-retention")]
        if let Some(slot) = self.position(|row| !row.held) {
            return Some((slot, true));
        }
        let slot = self.used;
        if !self.has_room(slot, room) {
            return None;
        }
        self.used = slot.saturating_add(1);
        Some((slot, true))
    }

    /// Make the row of `key` in `slot` of `value`.
    // Out of line: every new source's row is written through this one body.
    #[inline(never)]
    fn put(&mut self, slot: usize, key: &K, value: V) {
        if let Some(row) = self.row_mut(slot) {
            row.put(key.clone(), value);
        }
    }

    /// [`Self::entry`] by the tag of the row, and whether `make` made it: what a source first met
    /// asks for by its row.
    #[cfg(feature = "advanced-recovery")]
    pub(super) fn entry_tag(
        &mut self,
        key: &K,
        make: impl FnOnce() -> V,
        room: Room<'_>,
    ) -> Option<(SourceTag, bool)> {
        let (slot, fresh) = self.meet(key, room)?;
        if fresh {
            self.put(slot, key, make());
        }
        let generation = self.row_mut(slot)?.generation;
        Some((SourceTag { slot, generation }, fresh))
    }

    /// The tag of the row in `slot`.
    #[cfg(all(test, feature = "advanced-recovery"))]
    pub(super) fn tag(&mut self, slot: usize) -> SourceTag {
        SourceTag {
            slot,
            generation: self
                .row_mut(slot)
                .map_or_else(Default::default, |row| row.generation),
        }
    }

    /// The first source in a slot from `from` on, with its tag and key, `from` moved past it:
    /// `None` past the last. Every walk of the sources goes by it, whether it holds the table from
    /// one step to the next or lets it go between them.
    // Out of line: a walk written over the rows where they lie, in the table and in each of its
    // blocks, is laid out once for each of the two, in every walk.
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    pub(super) fn next_held(&mut self, from: &mut usize) -> Option<(SourceTag, &K, &mut V)> {
        let slot = loop {
            let slot = *from;
            if slot >= self.used {
                return None;
            }
            *from = slot + 1;
            if self.row_mut(slot).is_some_and(|row| row.held) {
                break slot;
            }
        };
        let row = self.row_mut(slot)?;
        let generation = row.generation;
        let (key, value) = row.source_mut()?;
        Some((SourceTag { slot, generation }, key, value))
    }

    /// The row `tag` names, while it holds the source the tag was made for: none once that source
    /// was let go of, when another generation is in the slot, or when the slot holds none.
    // Out of line: every step that is handed a source's tag finds its row through this one body.
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    pub(super) fn tagged_mut(&mut self, tag: SourceTag) -> Option<(&K, &mut V)> {
        self.row_mut(tag.slot)
            .filter(|row| row.generation == tag.generation)?
            .source_mut()
    }

    /// Keep the rows `keep(tag, key, state)` says to and let the others go, each named by its tag
    /// as it held the source; the answer is how many went.
    #[cfg(feature = "advanced-retention")]
    pub(super) fn retain(&mut self, mut keep: impl FnMut(SourceTag, &K, &mut V) -> bool) -> usize {
        let (mut gone, mut slot) = (0, 0);
        while let Some((tag, key, value)) = self.next_held(&mut slot) {
            if keep(tag, key, value) {
                continue;
            }
            if let Some(row) = self.row_mut(tag.slot) {
                row.let_go();
                // A tag made before names the row no more.
                row.generation = tag.generation.wrapping_add(1);
                gone += 1;
            }
        }
        gone
    }

    /// Put `value` in the row of `key`, made for it when it has none; a test's way to set a table up.
    #[cfg(all(test, feature = "advanced-recovery"))]
    pub(super) fn insert(&mut self, key: K, value: V) {
        let (slot, _) = self
            .meet(&key, Room::new(&mut heap_room))
            .expect("a test fills no more rows than the table has");
        self.put(slot, &key, value);
    }
}

/// A block of the heap, which a table of a build that holds no samples back frees as it goes.
#[cfg(any(test, not(feature = "advanced-recovery")))]
pub(super) fn heap_room(bytes: usize) -> Option<NonNull<u8>> {
    let laid = core::alloc::Layout::from_size_align(bytes, ROWS_ALIGN).ok()?;
    if bytes == 0 {
        return None;
    }
    // SAFETY: the layout is not of no bytes.
    NonNull::new(unsafe { alloc::alloc::alloc(laid) })
}

#[cfg(all(test, feature = "advanced-recovery"))]
impl<K: PartialEq + Clone, V> core::ops::Index<&K> for Sources<K, V> {
    type Output = V;

    fn index(&self, key: &K) -> &V {
        (0..=BLOCKS)
            .flat_map(|part| self.part(part))
            .find_map(|row| row.source().filter(|(held, _)| *held == key))
            .expect("the source has a row")
            .1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slot `key` is met in, a block taken of the heap.
    fn meet(table: &mut Sources<usize, usize>, key: usize) -> Option<usize> {
        table
            .entry(&key, || key, Room::new(&mut heap_room))
            .map(|(slot, _)| slot)
    }

    #[test]
    fn sources_take_the_rows_in_order_and_keep_their_own() {
        let rows = caps::MAX_ADVANCED_SOURCES;
        let mut table = Sources::new();
        for key in 0..rows {
            assert_eq!(meet(&mut table, key), Some(key));
        }
        assert_eq!(
            meet(&mut table, 0),
            Some(0),
            "a source met again keeps its row"
        );
    }

    /// The blocks past a subscriber's own rows hold every slot of the build's once, each as many as
    /// lie before it. Turned red by a slot two blocks hold, or one past its block's rows.
    #[test]
    fn each_slot_past_the_own_rows_lies_in_one_block() {
        let mut next = OWN_ROWS;
        for block in 0..BLOCKS {
            for place in 0..rows_of(block) {
                assert_eq!(place_of(next), (block, place));
                next += 1;
            }
        }
        assert_eq!(next, caps::MAX_ADVANCED_SOURCES);
    }

    /// A row lets its source go once, as the table goes, whichever block it lies in, and a row never
    /// held has none to let go of. Turned red by a row that counts itself free without dropping what
    /// it held, or drops it again as the table goes.
    #[test]
    fn a_rows_source_is_let_go_of_once() {
        let state = std::rc::Rc::new(());
        let mut table = Sources::new();
        let hold = |table: &mut Sources<usize, std::rc::Rc<()>>, key: usize| {
            let mut room = heap_room;
            table
                .entry(&key, || std::rc::Rc::clone(&state), Room::new(&mut room))
                .is_some()
        };
        for key in 0..caps::MAX_ADVANCED_SOURCES {
            assert!(hold(&mut table, key));
        }
        let held = std::rc::Rc::strong_count(&state);
        assert_eq!(held, caps::MAX_ADVANCED_SOURCES + 1);
        assert!(!hold(&mut table, usize::MAX), "no row is left for it");
        assert_eq!(std::rc::Rc::strong_count(&state), held);
        drop(table);
        assert_eq!(std::rc::Rc::strong_count(&state), 1);
        drop(Sources::<usize, std::rc::Rc<()>>::new());
    }

    /// A source met with every row taken has none, and every source that has one keeps it. Turned
    /// red by a new source that takes another's row.
    #[test]
    fn a_full_table_keeps_the_sources_it_holds() {
        let rows = caps::MAX_ADVANCED_SOURCES;
        let mut table = Sources::new();
        for key in 0..rows {
            meet(&mut table, key);
        }
        assert_eq!(meet(&mut table, rows), None);
        for key in 0..rows {
            assert_eq!(meet(&mut table, key), Some(key));
        }
    }

    /// A source whose block finds no room has no row, and has one once there is room. Turned red by
    /// a slot counted held whose block was not taken.
    #[test]
    fn a_block_with_no_room_leaves_its_source_without_a_row() {
        if BLOCKS == 0 {
            return;
        }
        let mut table = Sources::new();
        for key in 0..OWN_ROWS {
            meet(&mut table, key);
        }
        let refused = table.entry(&OWN_ROWS, || 0, Room::new(&mut |_| None));
        assert!(refused.is_none());
        assert_eq!(meet(&mut table, 0), Some(0));
        assert_eq!(meet(&mut table, OWN_ROWS), Some(OWN_ROWS));
    }

    /// The lookup off a sample's path finds the row a meeting made, and no row for a key never
    /// met. Turned red by a lookup that reads another table than a meeting does.
    #[cfg(feature = "advanced-recovery")]
    #[test]
    fn a_lookup_off_the_sample_path_finds_the_row_a_meeting_made() {
        let mut table = Sources::new();
        for key in 0..3 {
            meet(&mut table, key);
        }
        assert_eq!(table.find(&2), Some(2));
        assert_eq!(table.find(&9), None);
        assert!(table.contains_key(&1));
        assert_eq!(
            table.get_mut(&1).map(|(slot, value)| (slot, *value)),
            Some((1, 1))
        );
    }

    /// A tag reaches the row it was made for, with its key, and a tag of a slot that holds no
    /// source reaches nothing; the walk of the rows carries the tags the table makes for them.
    /// Turned red by a lookup that reads another slot than the tag names.
    #[cfg(feature = "advanced-recovery")]
    #[test]
    fn a_tag_reaches_the_row_it_was_made_for() {
        const { assert!(caps::MAX_ADVANCED_SOURCES >= 4, "the case needs four rows") };
        let mut table = Sources::new();
        for key in 0..3 {
            meet(&mut table, key);
        }
        let tag = table.tag(1);
        assert_eq!(tag.slot(), 1);
        assert_eq!(
            table.tagged_mut(tag).map(|(key, value)| (*key, *value)),
            Some((1, 1))
        );
        for never_held in [3, caps::MAX_ADVANCED_SOURCES - 1] {
            let tag = table.tag(never_held);
            assert!(table.tagged_mut(tag).is_none(), "it holds no source");
        }
        let mut slot = 0;
        let walked: Vec<SourceTag> =
            core::iter::from_fn(|| table.next_held(&mut slot).map(|(tag, ..)| tag)).collect();
        assert_eq!(walked, [table.tag(0), table.tag(1), table.tag(2)]);
    }

    /// A walk meets each source once, in the order of the slots, in the subscriber's own rows and in
    /// each block past them, from the slot it is begun at. Turned red by a walk that stops at the end
    /// of the own rows, or one that meets a block's first row twice.
    #[cfg(feature = "advanced-recovery")]
    #[test]
    fn a_walk_meets_the_sources_of_every_block_once() {
        let rows = caps::MAX_ADVANCED_SOURCES;
        let mut table = Sources::new();
        for key in 0..rows {
            meet(&mut table, key);
        }
        for first in [0, 1, rows - 1, rows] {
            let mut slot = first;
            let mut walked = Vec::new();
            while let Some((tag, key, value)) = table.next_held(&mut slot) {
                assert_eq!((tag.slot(), *key, slot), (*key, *value, *key + 1));
                walked.push(*key);
            }
            assert!(walked.into_iter().eq(first..rows), "from slot {first}");
        }
    }

    /// A tag read back from its word is the tag, for each slot of the table and a generation moved
    /// on, so a get's end reaches the row its issue named. Turned red by a word that drops the
    /// slot's or the generation's bits, or reads them back at another place.
    #[cfg(feature = "advanced-recovery")]
    #[test]
    fn a_tag_read_back_from_its_word_is_the_tag() {
        let mut table: Sources<usize, usize> = Sources::new();
        for key in 0..caps::MAX_ADVANCED_SOURCES {
            meet(&mut table, key);
        }
        #[cfg(feature = "advanced-retention")]
        {
            assert_eq!(table.retain(|tag, _, _| tag.slot() != 1), 1);
            meet(&mut table, usize::MAX);
        }
        for slot in 0..caps::MAX_ADVANCED_SOURCES {
            let tag = table.tag(slot);
            assert!(tag.word() < 1 << SourceTag::WORD_BITS);
            assert_eq!(SourceTag::of_word(tag.word()), tag);
        }
        #[cfg(feature = "advanced-retention")]
        assert_ne!(
            table.tag(1).word(),
            table.tag(1).slot() as u64,
            "a generation moved on is in the word"
        );
    }

    /// A tag made for a source the sweep let go of reaches nothing, not even the source that took
    /// its row next, which a tag of its own reaches. Turned red by a sweep that leaves the row's
    /// generation where it was (`Generations::let_go` in `retain`): the old tag would reach the
    /// new source and close a get that is not its own.
    #[cfg(feature = "advanced-retention")]
    #[test]
    fn a_tag_of_a_source_let_go_reaches_nothing_after() {
        let mut table = Sources::new();
        for key in 0..3 {
            meet(&mut table, key);
        }
        let old = table.tag(1);
        assert_eq!(table.retain(|tag, _, _| tag.slot() != 1), 1);
        assert_eq!(
            meet(&mut table, 9),
            Some(1),
            "the new source takes the row let go"
        );
        assert!(
            table.tagged_mut(old).is_none(),
            "the old source's tag reaches nothing"
        );
        let new = table.tag(1);
        assert_ne!(new, old);
        assert_eq!(table.tagged_mut(new).map(|(key, _)| *key), Some(9));
    }

    #[cfg(feature = "advanced-retention")]
    #[test]
    fn a_row_let_go_is_taken_before_one_never_held() {
        let mut table = Sources::new();
        for key in 0..3 {
            meet(&mut table, key);
        }
        assert_eq!(table.retain(|tag, _, _| tag.slot() != 1), 1);
        assert_eq!(meet(&mut table, 9), Some(1), "the row let go comes first");
        assert_eq!(meet(&mut table, 10), Some(3), "then the first never held");
        let mut slot = 0;
        let held = core::iter::from_fn(|| table.next_held(&mut slot).map(|(_, key, _)| *key));
        assert!(
            held.eq([0, 9, 2, 10]),
            "the rows held, in the order of the slots"
        );
    }
}
