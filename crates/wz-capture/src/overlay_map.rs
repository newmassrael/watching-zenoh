// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A MAP THAT IS CHEAP TO COPY WHILE IT IS BEING GROWN.
//!
//! # What it is for
//!
//! The census planes keep a verdict for every record they have judged, so the map
//! grows with the capture. A plane that is kept between calls (see
//! `crate::ordered_fold`) is read by copying it: a plane's state is a fold that
//! goes on, and a reading that finishes the fold (judging what is still open) must
//! not finish the one that is kept. Copying a map of every record is the whole cost
//! of the call, and it grows with the capture.
//!
//! # How
//!
//! Two layers. `base` is shared (reference counted) and is never written while a
//! copy of it is alive; `delta` is the recent writes, owned by each copy. Reading
//! looks in `delta` first. Writing a key puts it in `delta`, seeded from the value
//! in `base`, so what is read back is exactly what a single map would hold. A copy
//! costs one pointer and the size of `delta`.
//!
//! When `delta` has grown past a fraction of `base`, the next write folds it into
//! `base` — but only if nothing else shares `base`, so a copy that is alive (a
//! reading in progress) never makes the fold copy the whole map, and the writes a
//! reading makes (the verdicts of exchanges it judges unclosed) land in the
//! reading's own `delta` and are gone with it. A holder that KEEPS copies from
//! call to call says when the fold may copy (`settle`).
//!
//! The amortised cost of a write is the cost of one insertion into a sorted chunk
//! (`wz_session_core::sorted_chunks`), and the cost of a copy no longer depends on
//! how many keys the map holds. Both layers are sorted chunks and not B-trees so
//! that the bytes they hold are the capacities of what they allocated, which a
//! memory report can state exactly.

use alloc::sync::Arc;

use wz_session_core::sorted_chunks::SortedChunks;

/// A map whose copies share what was written before them. See the module docs.
#[derive(Debug, Clone)]
pub(crate) struct OverlayMap<K: Ord, V> {
    base: Arc<SortedChunks<K, V>>,
    delta: SortedChunks<K, V>,
}

impl<K: Ord, V> Default for OverlayMap<K, V> {
    fn default() -> Self {
        Self {
            base: Arc::new(SortedChunks::new()),
            delta: SortedChunks::new(),
        }
    }
}

impl<K: Ord + Clone, V: Clone> OverlayMap<K, V> {
    /// The value at `key`: the recent write if there is one, otherwise the shared
    /// one.
    pub(crate) fn get(&self, key: &K) -> Option<&V> {
        self.delta.get(key).or_else(|| self.base.get(key))
    }

    /// The value at `key` for writing, made from the shared one (or the default)
    /// the first time this copy writes the key. This is `entry(key).or_default()`
    /// of a single map, and what it returns is the one value under that key.
    pub(crate) fn entry_or_default(&mut self, key: K) -> &mut V
    where
        V: Default,
    {
        self.fold_into_base_if_due();
        if !self.delta.contains_key(&key) {
            let seed = self.base.get(&key).cloned().unwrap_or_default();
            self.delta.insert(key.clone(), seed);
        }
        self.delta
            .get_mut(&key)
            .expect("the key was put in `delta` just above")
    }

    /// The value at `key` for writing, made from the shared one the first time
    /// this copy writes the key; `None` where the map holds none.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        if !self.delta.contains_key(key) {
            let seed = self.base.get(key)?.clone();
            self.fold_into_base_if_due();
            self.delta.insert(key.clone(), seed);
        }
        self.delta.get_mut(key)
    }

    /// Put `value` at `key`, whatever stood there.
    pub(crate) fn insert(&mut self, key: K, value: V) {
        self.fold_into_base_if_due();
        self.delta.insert(key, value);
    }

    /// Whether no key holds a value.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn is_empty(&self) -> bool {
        self.base.is_empty() && self.delta.is_empty()
    }

    /// Whether no copy of the map holds the shared layer, so that taking keys
    /// out costs what it takes out.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn holds_its_own(&mut self) -> bool {
        Arc::get_mut(&mut self.base).is_some()
    }

    /// Take out every key at or past `range.start` and below `range.end`. A
    /// shared layer a copy holds is copied first ([`Self::holds_its_own`]).
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn remove_range(&mut self, range: core::ops::Range<&K>) {
        let _ = Arc::make_mut(&mut self.base).remove_range(range.start..range.end);
        let _ = self.delta.remove_range(range);
    }

    /// Take the value at `key` out, copying as [`Self::remove_range`] does.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn remove(&mut self, key: &K) {
        let _ = Arc::make_mut(&mut self.base).remove(key);
        let _ = self.delta.remove(key);
    }

    /// How many keys the map holds.
    #[cfg(any(test, all(feature = "dissect", feature = "network-codecs")))]
    pub(crate) fn len(&self) -> usize {
        let fresh = self
            .delta
            .iter()
            .filter(|(key, _)| !self.base.contains_key(key))
            .count();
        self.base.len() + fresh
    }

    /// Bytes the two layers hold, as their chunks' capacities say, and what
    /// `owned` says each value holds beyond its slot. It reads every value, so its
    /// cost follows the map; it is asked for on a report, not on a walk.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn memory(&self, owned: impl Fn(&V) -> usize) -> usize {
        self.base.allocated_bytes()
            + self.delta.allocated_bytes()
            + self
                .base
                .values()
                .chain(self.delta.values())
                .map(owned)
                .sum::<usize>()
    }

    /// Rewrite every entry in place, its key included, in both layers, the new
    /// keys in the order of the old ones
    /// ([`SortedChunks::rewrite_in_order`]). The shared layer is copied first
    /// when a copy of the map holds it, for the reason [`Self::retain`] does.
    pub(crate) fn rewrite_in_order(&mut self, mut rewrite: impl FnMut(&mut K, &mut V)) {
        Arc::make_mut(&mut self.base).rewrite_in_order(&mut rewrite);
        self.delta.rewrite_in_order(rewrite);
    }

    /// Keep the keys `keep` says yes to, in both layers. The shared layer is
    /// written in place when nothing else holds it and copied once when a copy
    /// does, so a reading that is alive still reads what it was given.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) {
        Arc::make_mut(&mut self.base).retain(|k, _| keep(k));
        self.delta.retain(|k, _| keep(k));
    }

    /// Whether `delta` has grown past the fraction of `base` it is folded at.
    pub(crate) fn due(&self) -> bool {
        self.delta.len() > 64 + self.base.len() / 8
    }

    /// Fold `delta` into `base` when it is due, and when nothing else holds
    /// `base`, which is what keeps this from copying it.
    fn fold_into_base_if_due(&mut self) {
        if !self.due() {
            return;
        }
        if let Some(base) = Arc::get_mut(&mut self.base) {
            base.append(&mut self.delta);
        }
    }

    /// Fold `delta` into `base` when it is due, whoever else holds `base`: what
    /// a holder that keeps copies from call to call does at the end of one. A
    /// copy holding the shared layer would otherwise
    /// keep every later write in `delta`, which each copy copies. The shared
    /// layer is copied once per as many writes as are a fraction of it.
    pub(crate) fn settle(&mut self) {
        if self.due() {
            self.write_whole();
        }
    }

    /// Fold `delta` into `base`, which no copy of the map holds after.
    pub(crate) fn write_whole(&mut self) {
        Arc::make_mut(&mut self.base).append(&mut self.delta);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use alloc::vec::Vec;

    /// A map and a plain one given the same writes read the same, through folds
    /// into the base and through copies that were written to and dropped.
    #[test]
    fn it_reads_back_exactly_what_a_single_map_holds() {
        let mut overlay: OverlayMap<u32, u32> = OverlayMap::default();
        let mut plain: BTreeMap<u32, u32> = BTreeMap::new();
        for step in 0..2000u32 {
            let key = (step * 7919) % 500;
            *overlay.entry_or_default(key) += step;
            *plain.entry(key).or_default() += step;
            if step % 37 == 0 {
                // A reading: a copy that is written to and dropped.
                let mut reading = overlay.clone();
                *reading.entry_or_default(10_000 + step) += 1;
                assert_eq!(reading.get(&(10_000 + step)), Some(&1));
            }
            if step % 101 == 0 {
                for (key, value) in &plain {
                    assert_eq!(overlay.get(key), Some(value), "step {step}, key {key}");
                }
                assert_eq!(overlay.len(), plain.len());
            }
        }
        assert_eq!(overlay.get(&10_000), None, "a reading's write is not kept");
    }

    /// `retain` keeps what a single map keeps, in either layer, and a copy taken
    /// before it still reads what it was given.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    #[test]
    fn retain_keeps_what_a_single_map_keeps_and_spares_a_copy() {
        let mut overlay: OverlayMap<u32, u32> = OverlayMap::default();
        let mut plain: BTreeMap<u32, u32> = BTreeMap::new();
        for step in 0..3000u32 {
            let key = (step * 7919) % 900;
            *overlay.entry_or_default(key) += step;
            *plain.entry(key).or_default() += step;
        }
        let reading = overlay.clone();
        overlay.retain(|k| k % 3 != 0 && *k > 100);
        plain.retain(|k, _| k % 3 != 0 && *k > 100);
        assert_eq!(overlay.len(), plain.len());
        for key in 0..900u32 {
            assert_eq!(overlay.get(&key), plain.get(&key), "key {key}");
        }
        assert_eq!(reading.get(&3), Some(&plain_sum(3)), "the copy is spared");
        assert_eq!(reading.len(), 900);
    }

    /// Values put, written in place and taken out singly and by range read as a
    /// single map's do, in either layer, and a copy taken before reads what it
    /// was given.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    #[test]
    fn what_is_put_and_taken_out_reads_as_in_a_single_map() {
        let mut overlay: OverlayMap<u32, u32> = OverlayMap::default();
        assert!(overlay.is_empty());
        assert_eq!(overlay.get_mut(&0), None);
        for key in 0..300u32 {
            overlay.insert(key, key);
        }
        assert!(!overlay.base.is_empty() && !overlay.delta.is_empty());
        assert!(overlay.holds_its_own());
        let reading = overlay.clone();
        assert!(!overlay.holds_its_own(), "a copy holds the shared layer");
        let last = 299u32;
        assert!(overlay.base.get(&0).is_some() && overlay.delta.get(&last).is_some());
        for key in [0, last] {
            *overlay.get_mut(&key).expect("held") += 1000;
            assert_eq!(overlay.get(&key), Some(&(key + 1000)));
        }
        overlay.remove_range(&10..&290);
        for key in [1, 295] {
            overlay.remove(&key);
        }
        for key in 0..300u32 {
            let want = match key {
                1 | 295 | 10..=289 => None,
                0 | 299 => Some(key + 1000),
                _ => Some(key),
            };
            assert_eq!(overlay.get(&key).copied(), want, "{key}");
            assert_eq!(reading.get(&key), Some(&key), "{key}");
        }
    }

    /// A holder that keeps copies from call to call and settles at the end of
    /// each copies a fraction of the map a call, and the copies read what they
    /// were given.
    #[test]
    fn a_settled_map_leaves_its_copies_a_small_layer_to_copy() {
        let mut overlay: OverlayMap<u32, u32> = OverlayMap::default();
        let mut kept = Vec::new();
        for call in 0..100u32 {
            for key in call * 50..(call + 1) * 50 {
                overlay.insert(key, key);
            }
            overlay.settle();
            assert!(!overlay.due(), "call {call}");
            kept.push(overlay.clone());
        }
        assert!(overlay.delta.len() <= 64 + 5000 / 8);
        for (call, copy) in kept.iter().enumerate() {
            let held = (call as u32 + 1) * 50;
            assert_eq!(copy.get(&(held - 1)), Some(&(held - 1)));
            assert_eq!(copy.get(&held), None);
        }
    }

    /// What the writes of the test above left at `key` of a single map.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    fn plain_sum(key: u32) -> u32 {
        (0..3000u32).filter(|step| (step * 7919) % 900 == key).sum()
    }

    /// Every entry of either layer is rewritten, key and value, and a copy taken
    /// before it still reads what it was given.
    #[test]
    fn rewrite_in_order_reaches_both_layers_and_spares_a_copy() {
        let mut overlay: OverlayMap<u32, u32> = OverlayMap::default();
        for key in 0..300u32 {
            *overlay.entry_or_default(key) += key;
        }
        assert!(!overlay.base.is_empty() && !overlay.delta.is_empty());
        let reading = overlay.clone();
        overlay.rewrite_in_order(|key, value| {
            *key += 1000;
            *value += 1;
        });
        assert_eq!(overlay.len(), 300);
        for key in 0..300u32 {
            assert_eq!(overlay.get(&(key + 1000)), Some(&(key + 1)), "{key}");
            assert_eq!(overlay.get(&key), None, "{key}");
            assert_eq!(reading.get(&key), Some(&key), "{key}");
        }
    }

    /// The point of it: a copy shares the shared layer and does not copy it.
    #[test]
    fn a_copy_shares_the_base_and_a_reading_never_makes_a_fold_copy_it() {
        let mut overlay: OverlayMap<u32, u32> = OverlayMap::default();
        for key in 0..5000u32 {
            *overlay.entry_or_default(key) += 1;
        }
        let reading = overlay.clone();
        assert!(
            Arc::ptr_eq(&overlay.base, &reading.base),
            "a copy must share the base"
        );
        // Writes while the reading is alive do not fold (the base is shared), so
        // they cannot copy it.
        for key in 0..2000u32 {
            *overlay.entry_or_default(key) += 1;
        }
        assert!(
            Arc::ptr_eq(&overlay.base, &reading.base),
            "a fold must not copy a base another copy holds"
        );
        drop(reading);
        // With the reading gone the next write folds in place.
        let before = Arc::as_ptr(&overlay.base);
        *overlay.entry_or_default(0) += 1;
        assert_eq!(Arc::as_ptr(&overlay.base), before, "the fold is in place");
    }
}
