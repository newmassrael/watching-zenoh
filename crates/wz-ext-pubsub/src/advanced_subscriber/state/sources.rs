// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The table one kind of an advanced subscriber's sources lies in: a row for each source, as
//! many as the build states ([`caps::MAX_ADVANCED_SOURCES`]), kept with the subscriber, so
//! meeting a new source takes no memory.
//!
//! A source met while every row is taken takes the row of the one met longest ago, among those
//! the caller lets go, as upstream's timestamped table lets its least recently used entry go. A
//! row the caller keeps (one with samples held or a get in flight) is never taken, so when every
//! row is kept the new source has none and is not ordered.
//!
//! The table is two parts. Its index (`RowIndex`) says which rows hold a source and when each
//! was last met, in words of no type of the kind's, so the search for a new source's row and the
//! walk off a sample's path are one body each for every kind of source. Its rows hold each
//! source's key and state, the kind's own types, and are `Some` exactly where the index reads the
//! row held: the two are written together, at the table's three writes.

use wz_session_core::caps;

/// What the index reads for a row that holds no source. A meeting's stamp counts from one and
/// stops at its last value rather than wrapping, so a held row never reads free.
const FREE: u64 = 0;

/// The part of a source table every kind shares: when each row's source was last met, `FREE`
/// for a row that holds none.
struct RowIndex {
    met: [u64; caps::MAX_ADVANCED_SOURCES],
    /// How many rows, from the first, have held a source: every row past them is free, so a scan
    /// stops there. A bound the compiler cannot see keeps each scan one loop, where the table's
    /// constant length had it copied out once for each row.
    used: usize,
    /// How many times a source was met, the stamp of the last meeting.
    count: u64,
}

impl RowIndex {
    /// An index of no held row.
    const fn new() -> Self {
        Self {
            met: [FREE; caps::MAX_ADVANCED_SOURCES],
            used: 0,
            count: 0,
        }
    }

    /// The stamp of a meeting now, later than every stamp before it until the count's last value.
    fn stamp(&mut self) -> u64 {
        self.count = self.count.saturating_add(1);
        self.count
    }

    /// Row `slot` holds a source, met at `met`.
    fn hold(&mut self, slot: usize, met: u64) {
        if let Some(at) = self.met.get_mut(slot) {
            *at = met;
            self.used = self.used.max(slot + 1);
        }
    }

    /// Row `slot` holds no source any more.
    #[cfg(feature = "advanced-retention")]
    fn free(&mut self, slot: usize) {
        if let Some(at) = self.met.get_mut(slot) {
            *at = FREE;
        }
    }

    /// The stamps of the rows that have held a source; the rest are free.
    fn used_met(&self) -> &[u64] {
        self.met.get(..self.used).unwrap_or(&[])
    }

    /// The slot a source met for the first time takes: a row let go, a row never held, or else the
    /// row met longest ago of those `may_go(slot)` lets go; `None` when none may go. The one body
    /// of the search for every kind of source, and only a new source runs it; the caller's test,
    /// as an object, reads the row's state.
    #[inline(never)]
    fn vacant(&self, may_go: &mut dyn FnMut(usize) -> bool) -> Option<usize> {
        let met = self.used_met();
        match met.iter().position(|&stamp| stamp == FREE) {
            Some(free) => Some(free),
            None if self.used < self.met.len() => Some(self.used),
            None => met
                .iter()
                .enumerate()
                .filter(|&(slot, _)| may_go(slot))
                .min_by_key(|&(_, &stamp)| stamp)
                .map(|(slot, _)| slot),
        }
    }

    /// The first held row `is(slot)` names, in the order of the slots: the one walk of the
    /// callers off a sample's path for every kind of source.
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    fn position(&self, is: &mut dyn FnMut(usize) -> bool) -> Option<usize> {
        self.used_met()
            .iter()
            .enumerate()
            .filter(|&(_, &stamp)| stamp != FREE)
            .map(|(slot, _)| slot)
            .find(|&slot| is(slot))
    }
}

/// The sources of one kind a subscriber orders at once.
pub(super) struct Sources<K, V> {
    index: RowIndex,
    /// Each row's source and its state, `Some` exactly where the index reads the row held.
    rows: [Option<(K, V)>; caps::MAX_ADVANCED_SOURCES],
}

impl<K: PartialEq + Clone, V> Sources<K, V> {
    /// A table with no source.
    pub(super) fn new() -> Self {
        Self {
            index: RowIndex::new(),
            rows: core::array::from_fn(|_| None),
        }
    }

    /// The rows that have held a source; the rest are free.
    fn used_rows(&self) -> &[Option<(K, V)>] {
        self.rows.get(..self.index.used).unwrap_or(&[])
    }

    fn slot_of(&self, key: &K) -> Option<usize> {
        self.used_rows()
            .iter()
            .position(|row| row.as_ref().is_some_and(|(held, _)| held == key))
    }

    /// The slot of `key`'s row, out of line: the callers off a sample's path (a heartbeat, a late
    /// publisher, a token's word, a get's end) share this one body of the lookup, the index's walk
    /// (`RowIndex::position`) with the key's test as an object, which a sample's own path
    /// ([`Self::entry`]) keeps in line.
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    fn find(&self, key: &K) -> Option<usize> {
        let rows = &self.rows;
        self.index.position(&mut |slot| {
            rows.get(slot)
                .and_then(Option::as_ref)
                .is_some_and(|(held, _)| held == key)
        })
    }

    /// Whether `key` has a row.
    #[cfg(feature = "advanced-recovery")]
    pub(super) fn contains_key(&self, key: &K) -> bool {
        self.find(key).is_some()
    }

    /// The row of `key` and its slot, if it has one, not counted as met.
    #[cfg(feature = "advanced-recovery")]
    pub(super) fn get_mut(&mut self, key: &K) -> Option<(usize, &mut V)> {
        let slot = self.find(key)?;
        let (_, value) = self.rows.get_mut(slot)?.as_mut()?;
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
        let met = self.index.stamp();
        let slot = match self.slot_of(key) {
            Some(slot) => slot,
            None => {
                let slot = self.vacant_slot(&mut may_go)?;
                *self.rows.get_mut(slot)? = Some((key.clone(), make()));
                slot
            }
        };
        self.index.hold(slot, met);
        let (_, value) = self.rows.get_mut(slot)?.as_mut()?;
        Some((slot, value))
    }

    /// The slot a source met for the first time takes (`RowIndex::vacant`), with
    /// `may_go(slot, state)` asked of each held row's state.
    fn vacant_slot(&self, may_go: &mut dyn FnMut(usize, &V) -> bool) -> Option<usize> {
        let rows = &self.rows;
        self.index.vacant(&mut |slot| {
            rows.get(slot)
                .and_then(Option::as_ref)
                .is_some_and(|(_, value)| may_go(slot, value))
        })
    }

    /// Every row, with its slot and key, in the order of the slots.
    #[cfg(feature = "advanced-recovery")]
    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = (usize, &K, &mut V)> + '_ {
        let used = self.index.used;
        self.rows
            .iter_mut()
            .take(used)
            .enumerate()
            .filter_map(|(slot, row)| row.as_mut().map(|row| (slot, &row.0, &mut row.1)))
    }

    /// Keep the rows `keep(slot, state)` says to and let the others go; the answer is how many
    /// went.
    #[cfg(feature = "advanced-retention")]
    pub(super) fn retain(&mut self, mut keep: impl FnMut(usize, &mut V) -> bool) -> usize {
        let mut gone = 0;
        let used = self.index.used;
        for (slot, row) in self.rows.iter_mut().take(used).enumerate() {
            let goes = match row.as_mut() {
                Some((_, value)) => !keep(slot, value),
                None => false,
            };
            if goes {
                *row = None;
                self.index.free(slot);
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
            .or_else(|| self.rows.iter().position(Option::is_none))
            .expect("a test fills no more rows than the table has");
        let met = self.index.stamp();
        self.rows[slot] = Some((key, value));
        self.index.hold(slot, met);
    }
}

#[cfg(all(test, feature = "advanced-recovery"))]
impl<K: PartialEq + Clone, V> core::ops::Index<&K> for Sources<K, V> {
    type Output = V;

    fn index(&self, key: &K) -> &V {
        let slot = self.slot_of(key).expect("the source has a row");
        &self.rows[slot].as_ref().expect("a row's slot holds it").1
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
        assert_eq!(table.vacant_slot(&mut |_, _| false), Some(0));
        for key in 0..rows {
            meet(&mut table, key);
        }
        assert_eq!(table.vacant_slot(&mut |_, _| false), None);
        meet(&mut table, 0);
        assert_eq!(table.vacant_slot(&mut |_, _| true), Some(1));
        assert_eq!(table.vacant_slot(&mut |slot, _| slot != 1), Some(2));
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

    #[cfg(feature = "advanced-retention")]
    #[test]
    fn a_row_let_go_is_taken_before_one_never_held() {
        let mut table = Sources::new();
        for key in 0..3 {
            meet(&mut table, key);
        }
        assert_eq!(table.retain(|slot, _| slot != 1), 1);
        assert_eq!(meet(&mut table, 9), Some(1), "the row let go comes first");
        assert_eq!(meet(&mut table, 10), Some(3), "then the first never held");
        assert!(
            table.iter_mut().map(|(_, key, _)| *key).eq([0, 9, 2, 10]),
            "the rows held, in the order of the slots"
        );
    }

    /// The index reads a row held exactly where the row holds a source. Turned red by an entry
    /// that fills a row and does not stamp it in the index (`RowIndex::hold`): the next new source
    /// is handed the same row again.
    #[test]
    fn the_index_reads_a_row_held_exactly_where_it_holds_a_source() {
        let rows = caps::MAX_ADVANCED_SOURCES;
        assert!(rows >= 3, "the case needs three rows");
        let agree = |table: &Sources<usize, usize>| {
            table
                .rows
                .iter()
                .zip(table.index.met.iter())
                .all(|(row, &stamp)| row.is_some() == (stamp != FREE))
        };
        let mut table: Sources<usize, usize> = Sources::new();
        assert!(agree(&table), "a new table holds no row");
        assert_eq!(meet(&mut table, 7), Some(0));
        assert_eq!(
            meet(&mut table, 8),
            Some(1),
            "a second source takes a row of its own"
        );
        assert!(agree(&table));
        assert_eq!(meet(&mut table, 9), Some(2));
        assert_eq!(
            meet(&mut table, 7),
            Some(0),
            "a source met again keeps its row"
        );
        assert!(agree(&table));
    }

    /// Meetings past the count's last value are stamped with it and never with the free mark, so
    /// the rows they fill read held. Turned red by a stamp that wraps (`RowIndex::stamp`): the
    /// second meeting would read free, and a new source would be handed its row.
    #[test]
    fn a_meeting_past_the_counts_last_value_never_reads_free() {
        let rows = caps::MAX_ADVANCED_SOURCES;
        assert!(rows >= 3, "the case needs three rows");
        let mut table: Sources<usize, usize> = Sources::new();
        table.index.count = u64::MAX - 1;
        assert_eq!(meet(&mut table, 1), Some(0));
        assert_eq!(meet(&mut table, 2), Some(1));
        assert_eq!(table.index.met.get(..2), Some(&[u64::MAX, u64::MAX][..]));
        assert_eq!(
            meet(&mut table, 3),
            Some(2),
            "a new source takes a row never held"
        );
        assert_eq!(
            meet(&mut table, 2),
            Some(1),
            "a source met before keeps its row"
        );
    }

    /// The search hands out a free row without asking, and in a full table asks the caller's test
    /// of each held row once, in the order of the slots. Turned red by a search that asks of a row
    /// it may not hand out, or asks of one twice.
    #[test]
    fn the_search_asks_the_callers_test_of_each_held_row_once() {
        let rows = caps::MAX_ADVANCED_SOURCES;
        assert!(rows >= 2, "the case needs two rows");
        let mut table: Sources<usize, usize> = Sources::new();
        let mut asked = 0usize;
        let free = table.index.vacant(&mut |_| {
            asked += 1;
            true
        });
        assert_eq!(free, Some(0));
        assert_eq!(asked, 0, "a free row is handed out without asking");
        for key in 0..rows {
            meet(&mut table, key);
        }
        let last = rows - 1;
        let mut next = 0usize;
        let found = table.index.vacant(&mut |slot| {
            assert_eq!(slot, next, "each held row once, in the order of the slots");
            next += 1;
            slot == last
        });
        assert_eq!(found, Some(last));
        assert_eq!(next, rows, "every held row was asked");
    }
}
