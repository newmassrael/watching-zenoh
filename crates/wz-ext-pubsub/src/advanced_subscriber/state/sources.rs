// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The table an advanced subscriber's sources lie in, of both kinds: a row for each source, as
//! many as the build states ([`caps::MAX_ADVANCED_SOURCES`]), kept with the subscriber, so
//! meeting a new source takes no memory.
//!
//! A source met while every row is taken takes the row of the one met longest ago, among those
//! the caller lets go, as upstream's timestamped table lets its least recently used entry go. A
//! row the caller keeps (one with samples held or a get in flight) is never taken, so when every
//! row is kept the new source has none and is not ordered.

use core::mem::MaybeUninit;

use wz_session_core::bounded::ZeroEmpty;
use wz_session_core::caps;

/// A row's generation, which a get's tag carries ([`SourceTag`]). The sweep
/// (`advanced-retention`) lets a source go whatever it waits on, so there it is a count moved on
/// each time the row is let go of, and a get whose source went finds another count in the row.
#[cfg(feature = "advanced-retention")]
type Generation = u32;

/// A row's generation where no sweep runs: a source keeps its row while a get of it is in flight
/// (it is not idle), so the slot alone names it and the generation is nothing.
#[cfg(all(feature = "advanced-recovery", not(feature = "advanced-retention")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Generation;

/// The generation of each row of a table.
#[cfg(feature = "advanced-retention")]
struct Generations([Generation; caps::MAX_ADVANCED_SOURCES]);

#[cfg(feature = "advanced-retention")]
impl Generations {
    fn of(&self, slot: usize) -> Generation {
        self.0.get(slot).copied().unwrap_or_default()
    }

    /// The row in `slot` was let go of: a tag made before names it no more.
    fn let_go(&mut self, slot: usize) {
        if let Some(generation) = self.0.get_mut(slot) {
            *generation = generation.wrapping_add(1);
        }
    }
}

/// The generations of a table where no sweep runs: nothing.
#[cfg(all(feature = "advanced-recovery", not(feature = "advanced-retention")))]
struct Generations;

#[cfg(all(feature = "advanced-recovery", not(feature = "advanced-retention")))]
impl Generations {
    fn of(&self, _slot: usize) -> Generation {
        Generation
    }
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
    /// The tag of the row in `slot` of a table whose generations are `generations`.
    fn at(generations: &Generations, slot: usize) -> Self {
        Self {
            slot,
            generation: generations.of(slot),
        }
    }

    /// The slot of the row, which a host keeps a source's periodic job in and a test compares two
    /// tags by.
    pub fn slot(self) -> usize {
        self.slot
    }

    /// The bits a tag's word takes at most: its slot's and a generation's, which leaves the word's
    /// top two to a holder of it.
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
const SLOT_BITS: u32 = 30;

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

/// A row of the table: when its source was last met, in the table's own count, which starts at
/// one, and the source's key and state; free while that is zero, as a zeroed row is.
struct Row<K, V> {
    met: u64,
    source: MaybeUninit<(K, V)>,
}

impl<K, V> Row<K, V> {
    /// The source the row holds.
    fn source(&self) -> Option<(&K, &V)> {
        if self.met == 0 {
            return None;
        }
        // SAFETY: `Self::put` writes the source before it counts the row met, and `Self::let_go`
        // counts it free before the source is read out.
        let (key, value) = unsafe { self.source.assume_init_ref() };
        Some((key, value))
    }

    /// The source the row holds, its state to change.
    fn source_mut(&mut self) -> Option<(&K, &mut V)> {
        if self.met == 0 {
            return None;
        }
        // SAFETY: as `Self::source`'s.
        let (key, value) = unsafe { self.source.assume_init_mut() };
        Some((key, value))
    }

    /// Hold the source `key` of state `value`, met at `met`, not zero: the one held before goes.
    fn put(&mut self, met: u64, key: K, value: V) {
        self.let_go();
        self.source.write((key, value));
        self.met = met;
    }

    /// Let the source the row holds go: the row is free.
    fn let_go(&mut self) {
        if core::mem::take(&mut self.met) != 0 {
            // SAFETY: as `Self::source`'s; the row is counted free, so the source goes once.
            unsafe { self.source.assume_init_drop() };
        }
    }
}

impl<K, V> Drop for Row<K, V> {
    fn drop(&mut self) {
        // A source that holds nothing leaves nothing to walk the table for as it goes.
        if core::mem::needs_drop::<(K, V)>() {
            self.let_go();
        }
    }
}

wz_session_core::thin_fn_mut! {
    /// Whether the row of a source in a slot may go to make room for a source met for the first
    /// time.
    struct MayGo<V>: FnMut(slot: usize, state: &V) -> bool;
}

/// A row [`Sources::entry_met`] answers: its tag, whether it was made for the call, and its state.
#[cfg(feature = "advanced-recovery")]
pub(super) struct Met<'a, V> {
    pub(super) tag: SourceTag,
    pub(super) made: bool,
    pub(super) value: &'a mut V,
}

/// The sources a subscriber orders at once.
pub(super) struct Sources<K, V> {
    rows: [Row<K, V>; caps::MAX_ADVANCED_SOURCES],
    /// The generation of each row, which a get's tag names it by.
    #[cfg(feature = "advanced-recovery")]
    generations: Generations,
    /// How many rows, from the first, have held a source: every row past them is free, so a scan
    /// stops there. A bound the compiler cannot see keeps each scan one loop, where the table's
    /// constant length had it copied out once for each row.
    used: usize,
    /// How many times a source was met, which orders the rows by when each was last met.
    met: u64,
}

// SAFETY: zeroes are counts of nothing and rows met never, each free, whose source is bytes no one
// reads.
unsafe impl<K, V> ZeroEmpty for Sources<K, V> {}

impl<K: PartialEq + Clone, V> Sources<K, V> {
    /// A table with no source.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub(super) fn new() -> Self {
        // SAFETY: `ZeroEmpty`'s: a table of zeroes is valid, and holds no source.
        unsafe { MaybeUninit::zeroed().assume_init() }
    }

    /// The rows that have held a source; the rest are free.
    fn used_rows(&self) -> &[Row<K, V>] {
        self.rows.get(..self.used).unwrap_or(&[])
    }

    fn slot_of(&self, key: &K) -> Option<usize> {
        self.used_rows()
            .iter()
            .position(|row| row.source().is_some_and(|(held, _)| held == key))
    }

    /// The slot of `key`'s row, out of line: the callers that only look (a heartbeat, a late
    /// publisher, a token's word, a get's end) share this one body of the lookup, as every meeting
    /// of a source shares [`Self::meet`].
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    fn find(&self, key: &K) -> Option<usize> {
        self.slot_of(key)
    }

    /// Whether `key` has a row.
    #[cfg(feature = "advanced-recovery")]
    pub(super) fn contains_key(&self, key: &K) -> bool {
        self.find(key).is_some()
    }

    /// The row of `key` and its slot, if it has one, not counted as met: the liveliness token's
    /// word on a timestamped source, which names it by its key alone.
    #[cfg(any(
        all(test, feature = "advanced-recovery"),
        all(feature = "advanced-history", feature = "advanced-retention")
    ))]
    pub(super) fn get_mut(&mut self, key: &K) -> Option<(usize, &mut V)> {
        let slot = self.find(key)?;
        let (_, value) = self.rows.get_mut(slot)?.source_mut()?;
        Some((slot, value))
    }

    /// The row of `key` and its slot, met now: made with `make` when `key` has none, in a free
    /// row or else in the one met longest ago of those `may_go(slot, state)` lets go. `None`
    /// when every row is taken and none may go.
    pub(super) fn entry(
        &mut self,
        key: &K,
        make: impl FnOnce() -> V,
        mut may_go: impl FnMut(usize, &V) -> bool,
    ) -> Option<(usize, &mut V)> {
        let (slot, fresh) = self.meet(key, MayGo::new(&mut may_go))?;
        if fresh {
            self.put(slot, key, make());
        }
        let (_, value) = self.rows.get_mut(slot)?.source_mut()?;
        Some((slot, value))
    }

    /// The slot of `key`'s row, met now, and whether its row is yet to be made: for a key of none,
    /// a free row or else the one met longest ago of those `may_go(slot, state)` lets go. `None`
    /// when every row is taken and none may go.
    // Out of line: a sample's, a beacon's and a token's meeting of their source find its row
    // through this one body; only the value a new source's row holds is made by the caller.
    #[inline(never)]
    fn meet(&mut self, key: &K, may_go: MayGo<'_, V>) -> Option<(usize, bool)> {
        self.met = self.met.wrapping_add(1);
        if let Some(slot) = self.slot_of(key) {
            self.rows.get_mut(slot)?.met = self.met;
            return Some((slot, false));
        }
        let slot = self.vacant_slot(may_go)?;
        self.used = self.used.max(slot.saturating_add(1));
        Some((slot, true))
    }

    /// Make the row of `key` in `slot` of `value`, met now: the row let go there, if any, goes.
    // Out of line: every new source's row is written, and the one it takes over dropped, through
    // this one body.
    #[inline(never)]
    fn put(&mut self, slot: usize, key: &K, value: V) {
        let met = self.met;
        if let Some(row) = self.rows.get_mut(slot) {
            row.put(met, key.clone(), value);
        }
    }

    /// The slot a source met for the first time takes: a row let go, a row never held, or else the
    /// row met longest ago of those `may_go(slot, state)` lets go; `None` when none may go. The
    /// search is [`vacant_among`], one body for the tables of both kinds of source, over the
    /// caller's test as an object; only a new source runs it.
    fn vacant_slot(&self, mut may_go: MayGo<'_, V>) -> Option<usize> {
        let rows = self.used_rows();
        vacant_among(rows.len(), self.rows.len(), &mut |slot| {
            let row = rows.get(slot)?;
            let (_, value) = row.source()?;
            Some((row.met, may_go.call(slot, value)))
        })
    }

    /// [`Self::entry`], with the tag of the row it answers and whether `make` made it: what a
    /// source first met asks for by its row.
    #[cfg(feature = "advanced-recovery")]
    pub(super) fn entry_met(
        &mut self,
        key: &K,
        make: impl FnOnce() -> V,
        may_go: impl FnMut(usize, &V) -> bool,
    ) -> Option<Met<'_, V>> {
        let mut made = false;
        let (slot, _) = self.entry(
            key,
            || {
                made = true;
                make()
            },
            may_go,
        )?;
        let tag = SourceTag::at(&self.generations, slot);
        let (_, value) = self.rows.get_mut(slot)?.source_mut()?;
        Some(Met { tag, made, value })
    }

    /// The tag of the row in `slot`.
    #[cfg(all(test, feature = "advanced-recovery"))]
    pub(super) fn tag(&self, slot: usize) -> SourceTag {
        SourceTag::at(&self.generations, slot)
    }

    /// The row in `slot`, among the rows that have held a source, with its tag: `None` past them,
    /// and no source for a row that holds none now. What a walk of the rows that lets the table go
    /// between two of its steps reads each row by.
    #[cfg(feature = "advanced-recovery")]
    pub(super) fn at_slot_mut(&mut self, slot: usize) -> Option<(SourceTag, Option<(&K, &mut V)>)> {
        if slot >= self.used {
            return None;
        }
        let tag = SourceTag::at(&self.generations, slot);
        Some((tag, self.rows.get_mut(slot)?.source_mut()))
    }

    /// The row `tag` names, while it holds the source the tag was made for: none once that source
    /// was let go of, when another generation is in the slot, or when the slot holds none.
    #[cfg(feature = "advanced-recovery")]
    pub(super) fn tagged_mut(&mut self, tag: SourceTag) -> Option<(&K, &mut V)> {
        if self.generations.of(tag.slot) != tag.generation {
            return None;
        }
        self.rows.get_mut(tag.slot)?.source_mut()
    }

    /// Every row, with its tag and key, in the order of the slots.
    // Under the conditions of its readers: the host's let-go, the history's end and the tests.
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "engine-host", feature = "advanced-history")
    ))]
    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = (SourceTag, &K, &mut V)> + '_ {
        let used = self.used;
        let generations = &self.generations;
        self.rows
            .iter_mut()
            .take(used)
            .enumerate()
            .filter_map(move |(slot, row)| {
                row.source_mut()
                    .map(|(key, value)| (SourceTag::at(generations, slot), key, value))
            })
    }

    /// Keep the rows `keep(tag, key, state)` says to and let the others go, each named by its tag
    /// as it held the source; the answer is how many went.
    #[cfg(feature = "advanced-retention")]
    pub(super) fn retain(&mut self, mut keep: impl FnMut(SourceTag, &K, &mut V) -> bool) -> usize {
        let mut gone = 0;
        let used = self.used;
        for (slot, row) in self.rows.iter_mut().take(used).enumerate() {
            let goes = match row.source_mut() {
                Some((key, value)) => !keep(SourceTag::at(&self.generations, slot), key, value),
                None => false,
            };
            if goes {
                row.let_go();
                self.generations.let_go(slot);
                gone += 1;
            }
        }
        gone
    }

    /// Put `value` in the row of `key`, or in a free row; a test's way to set a table up.
    #[cfg(all(test, feature = "advanced-recovery"))]
    pub(super) fn insert(&mut self, key: K, value: V) {
        let slot = self
            .slot_of(&key)
            .or_else(|| self.rows.iter().position(|row| row.met == 0))
            .expect("a test fills no more rows than the table has");
        self.met = self.met.wrapping_add(1);
        self.rows[slot].put(self.met, key, value);
        self.used = self.used.max(slot + 1);
    }
}

/// The slot a source met for the first time takes among `used` rows that have held a source of a
/// table of `capacity`, `row(slot)` answering, for a row that holds one, when it was met and
/// whether it may go: the first row let go, else the first never held, else the one met longest ago
/// of those that may go. One body for every kind of source, whatever its key and its state.
#[inline(never)]
fn vacant_among(
    used: usize,
    capacity: usize,
    row: &mut dyn FnMut(usize) -> Option<(u64, bool)>,
) -> Option<usize> {
    let mut oldest: Option<(u64, usize)> = None;
    for slot in 0..used {
        match row(slot) {
            None => return Some(slot),
            Some((met, true)) if oldest.is_none_or(|(at, _)| met < at) => {
                oldest = Some((met, slot));
            }
            Some(_) => {}
        }
    }
    if used < capacity {
        return Some(used);
    }
    oldest.map(|(_, slot)| slot)
}

#[cfg(all(test, feature = "advanced-recovery"))]
impl<K: PartialEq + Clone, V> core::ops::Index<&K> for Sources<K, V> {
    type Output = V;

    fn index(&self, key: &K) -> &V {
        let slot = self.slot_of(key).expect("the source has a row");
        self.rows[slot].source().expect("a row's slot holds it").1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slot `key` is met in, with every row free to go.
    fn meet(table: &mut Sources<usize, usize>, key: usize) -> Option<usize> {
        table.entry(&key, || key, |_, _| true).map(|(slot, _)| slot)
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

    /// A row lets its source go once, as another takes it over and as the table goes, and a row
    /// never met has none to let go of. Turned red by a row that counts itself free without
    /// dropping what it held, or drops it again as the table goes.
    #[test]
    fn a_rows_source_is_let_go_of_once() {
        let state = std::rc::Rc::new(());
        let mut table = Sources::new();
        for key in 0..caps::MAX_ADVANCED_SOURCES {
            let _ = table.entry(&key, || std::rc::Rc::clone(&state), |_, _| false);
        }
        let held = std::rc::Rc::strong_count(&state);
        assert_eq!(held, caps::MAX_ADVANCED_SOURCES + 1);
        let _ = table.entry(&usize::MAX, || std::rc::Rc::clone(&state), |_, _| true);
        assert_eq!(std::rc::Rc::strong_count(&state), held, "one for another");
        drop(table);
        assert_eq!(std::rc::Rc::strong_count(&state), 1);
        drop(Sources::<usize, std::rc::Rc<()>>::new());
    }

    #[test]
    fn a_full_table_gives_the_row_met_longest_ago_of_those_that_may_go() {
        let rows = caps::MAX_ADVANCED_SOURCES;
        assert!(rows >= 4, "the case needs four rows");
        let mut table = Sources::new();
        for key in 0..rows {
            meet(&mut table, key);
        }
        meet(&mut table, 0);
        // Source 1 is the one met longest ago now.
        assert_eq!(meet(&mut table, rows), Some(1));
        // Source 2 is next, but its row may not go: source 3's goes instead.
        let slot = table
            .entry(&(rows + 1), || 0, |slot, _| slot != 2)
            .map(|(slot, _)| slot);
        assert_eq!(slot, Some(3));
        // No row may go: the new source has none.
        assert!(table.entry(&(rows + 2), || 0, |_, _| false).is_none());
    }

    /// A new source takes the first row never held while there is one, and in a full table the
    /// row met longest ago of those that may go, or none. Turned red by a search that skips the
    /// test it is handed (`vacant_slot`) or orders the rows by anything but when each was met.
    #[test]
    fn a_new_source_takes_a_row_never_held_then_the_oldest_that_may_go() {
        let rows = caps::MAX_ADVANCED_SOURCES;
        assert!(rows >= 3, "the case needs three rows");
        let mut table: Sources<usize, usize> = Sources::new();
        assert_eq!(table.vacant_slot(MayGo::new(&mut |_, _| false)), Some(0));
        for key in 0..rows {
            meet(&mut table, key);
        }
        assert_eq!(table.vacant_slot(MayGo::new(&mut |_, _| false)), None);
        meet(&mut table, 0);
        assert_eq!(table.vacant_slot(MayGo::new(&mut |_, _| true)), Some(1));
        assert_eq!(
            table.vacant_slot(MayGo::new(&mut |slot, _| slot != 1)),
            Some(2)
        );
    }

    /// The lookup off a sample's path finds the row a meeting made, and no row for a key never
    /// met. Turned red by a lookup that reads another table than `slot_of` does.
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
        let never_held = table.tag(caps::MAX_ADVANCED_SOURCES - 1);
        assert!(
            table.tagged_mut(never_held).is_none(),
            "a slot that holds no source"
        );
        let walked: Vec<SourceTag> = table.iter_mut().map(|(tag, _, _)| tag).collect();
        assert_eq!(walked, [table.tag(0), table.tag(1), table.tag(2)]);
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
            meet(&mut table, 99);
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
        assert!(
            table.iter_mut().map(|(_, key, _)| *key).eq([0, 9, 2, 10]),
            "the rows held, in the order of the slots"
        );
    }
}
