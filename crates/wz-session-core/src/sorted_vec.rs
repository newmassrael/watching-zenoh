// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An ordered map and set held as one sorted `Vec`, found by bisection.
//!
//! The library's ordered tables are small (the files of a schema, the streams a reader joins, the
//! numbers of one message's fields), filled once or a few entries at a time, and read in key order.
//! A `BTreeMap` serves them as well, at the cost of its node code built once for each key and
//! value type and of the panic locations that code carries, which a library image holds for every
//! instance: an image of the pico ABI that held six such maps carried twenty-six locations of the
//! B-tree's alone. One sorted `Vec` per table holds its entries in one allocation and its code is
//! the bisection and the `Vec`'s own insert and remove, which every image already links.
//!
//! An insert or a removal moves the entries after it, so a table that grows to thousands of entries
//! in no order belongs in [`crate::sorted_chunks`] instead.

use alloc::vec::Vec;
use core::borrow::Borrow;

use crate::bounded::CapacityFull;

/// An ordered map of distinct keys, held as one sorted `Vec` of its entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortedVecMap<K, V> {
    entries: Vec<(K, V)>,
}

impl<K, V> Default for SortedVecMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> SortedVecMap<K, V> {
    /// A map with no entry, which holds no allocation.
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// How many entries the map holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the map holds no entry.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.entries.iter().map(|(key, value)| (key, value))
    }

    /// The keys in order.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.entries.iter().map(|(key, _)| key)
    }

    /// Rewrite every key in place, in order. The new keys must be in the order of the old ones,
    /// which is the caller's to hold: it renames a part of the key that keeps its order.
    pub fn rename_in_order(&mut self, mut rename: impl FnMut(&mut K)) {
        for (key, _) in &mut self.entries {
            rename(key);
        }
    }
}

impl<K, V> SortedVecMap<K, V> {
    /// Room for one entry more, so the next key inserted takes no memory.
    ///
    /// # Errors
    ///
    /// The heap has none; the map is as it was.
    pub fn make_room(&mut self) -> Result<(), CapacityFull<()>> {
        self.entries.try_reserve(1).map_err(|_| CapacityFull(()))
    }
}

impl<K: Ord, V> SortedVecMap<K, V> {
    /// Where `key` lies: `Ok` with its entry's index, or `Err` with the index it would be
    /// inserted at.
    fn find<Q>(&self, key: &Q) -> Result<usize, usize>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.entries
            .binary_search_by(|(held, _)| held.borrow().cmp(key))
    }

    /// The value of `key`.
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let at = self.find(key).ok()?;
        self.entries.get(at).map(|(_, value)| value)
    }

    /// The value of `key`, to change.
    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let at = self.find(key).ok()?;
        self.entries.get_mut(at).map(|(_, value)| value)
    }

    /// Whether the map holds `key`.
    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.find(key).is_ok()
    }

    /// Hold `value` under `key`, answering the value it replaced.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        match self.find(&key) {
            Ok(at) => self
                .entries
                .get_mut(at)
                .map(|(_, held)| core::mem::replace(held, value)),
            Err(at) => {
                self.entries.insert(at, (key, value));
                None
            }
        }
    }

    /// Hold `value` under `key` where the map holds no value of it; where it does, keep that
    /// one and hand both back.
    pub fn try_insert(&mut self, key: K, value: V) -> Result<(), (K, V)> {
        match self.find(&key) {
            Ok(_) => Err((key, value)),
            Err(at) => {
                self.entries.insert(at, (key, value));
                Ok(())
            }
        }
    }

    /// The value of `key`, made by `make` where the map holds none. An `Option` only so the map
    /// reaches no panic: the entry was found or has just been inserted, so it is always there.
    pub fn get_or_insert_with(&mut self, key: K, make: impl FnOnce() -> V) -> Option<&mut V> {
        let at = match self.find(&key) {
            Ok(at) => at,
            Err(at) => {
                self.entries.insert(at, (key, make()));
                at
            }
        };
        self.entries.get_mut(at).map(|(_, value)| value)
    }

    /// Let go of `key`, answering its value.
    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let at = self.find(key).ok()?;
        Some(self.entries.remove(at).1)
    }
}

/// An ordered set of distinct values, held as one sorted `Vec`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortedVecSet<T> {
    items: Vec<T>,
}

impl<T> Default for SortedVecSet<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> SortedVecSet<T> {
    /// A set with no value, which holds no allocation.
    pub const fn new() -> Self {
        Self { items: Vec::new() }
    }

    /// How many values the set holds.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the set holds no value.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The values in order.
    pub fn iter(&self) -> core::slice::Iter<'_, T> {
        self.items.iter()
    }
}

impl<T: Ord> SortedVecSet<T> {
    /// Whether the set holds `value`.
    pub fn contains<Q>(&self, value: &Q) -> bool
    where
        T: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.items
            .binary_search_by(|held| held.borrow().cmp(value))
            .is_ok()
    }

    /// Hold `value`, answering whether the set did not hold it already.
    pub fn insert(&mut self, value: T) -> bool {
        match self.items.binary_search(&value) {
            Ok(_) => false,
            Err(at) => {
                self.items.insert(at, value);
                true
            }
        }
    }
}

impl<T: Ord> Extend<T> for SortedVecSet<T> {
    /// Every value of `values` held, each once: appended, then sorted and the repeats dropped, so
    /// a large extension costs one sort rather than an insert each.
    fn extend<I: IntoIterator<Item = T>>(&mut self, values: I) {
        self.items.extend(values);
        self.items.sort_unstable();
        self.items.dedup();
    }
}

impl<T: Ord> FromIterator<T> for SortedVecSet<T> {
    fn from_iter<I: IntoIterator<Item = T>>(values: I) -> Self {
        let mut set = Self::new();
        set.extend(values);
        set
    }
}

#[cfg(test)]
mod tests {
    use alloc::collections::{BTreeMap, BTreeSet};
    use alloc::string::String;
    use alloc::vec::Vec;

    use super::{SortedVecMap, SortedVecSet};

    /// The keys of a fixed scramble of 0..64, some repeated, as a table fed in no order is.
    fn scrambled() -> impl Iterator<Item = u32> {
        (0..96u32).map(|i| i.wrapping_mul(37) % 64)
    }

    /// The map answers every insert, lookup, removal and walk as a B-tree map fed the same keys
    /// does. Red if the bisection reads the wrong side, an insert lands out of order, or a replace
    /// keeps the old value.
    #[test]
    fn the_map_answers_as_a_btree_map_fed_the_same_keys() {
        let mut map = SortedVecMap::new();
        let mut reference = BTreeMap::new();
        for (step, key) in scrambled().enumerate() {
            assert_eq!(
                map.insert(key, step),
                reference.insert(key, step),
                "insert {key}"
            );
        }
        assert_eq!(map.len(), reference.len());
        assert!(map.iter().eq(reference.iter()), "the walk is in key order");
        for key in 0..70u32 {
            assert_eq!(map.get(&key), reference.get(&key), "get {key}");
            assert_eq!(map.contains_key(&key), reference.contains_key(&key));
        }
        for key in scrambled().step_by(3) {
            assert_eq!(map.remove(&key), reference.remove(&key), "remove {key}");
        }
        assert!(map.keys().eq(reference.keys()));
    }

    /// A key held already keeps its value and the new one comes back; an absent key is made once.
    /// Red if `try_insert` replaces, or `get_or_insert_with` makes a value it does not keep.
    #[test]
    fn an_insert_after_room_was_made_takes_no_memory() {
        let mut map = SortedVecMap::new();
        for key in 0..9u32 {
            assert!(map.make_room().is_ok());
            let room = map.entries.capacity();
            assert_eq!(map.insert(key, key), None);
            assert_eq!(map.entries.capacity(), room, "the room was made before");
        }
        assert_eq!(map.len(), 9, "the room made holds no entry");
    }

    #[test]
    fn a_held_key_keeps_its_value_and_an_absent_one_is_made_once() {
        let mut map: SortedVecMap<String, u8> = SortedVecMap::new();
        assert_eq!(map.try_insert(String::from("b"), 1), Ok(()));
        assert_eq!(
            map.try_insert(String::from("b"), 2),
            Err((String::from("b"), 2)),
            "a held key refuses the new value and hands it back"
        );
        assert_eq!(map.get("b"), Some(&1), "a key is found by a borrowed form");
        let mut made = 0;
        let fresh = map.get_or_insert_with(String::from("a"), || {
            made += 1;
            7
        });
        *fresh.expect("an entry just made is held") += 1;
        let held = map.get_or_insert_with(String::from("a"), || {
            made += 1;
            0
        });
        assert_eq!(
            held.copied(),
            Some(8),
            "a held entry is answered, not made again"
        );
        assert_eq!((made, map.get("a")), (1, Some(&8)));
        assert_eq!(
            map.insert(String::from("a"), 9),
            Some(8),
            "an insert answers what it replaced"
        );
        assert!(map.keys().map(String::as_str).eq(["a", "b"]));
        assert_eq!(map.remove("c"), None, "an absent key removes nothing");
    }

    /// Every key is renamed where it stands and found by its new name, with its value. Red if an
    /// entry is passed over.
    #[test]
    fn renamed_keys_keep_their_order_and_their_values() {
        let mut map = SortedVecMap::new();
        for key in 0..8u32 {
            map.insert(key, key * 10);
        }
        map.rename_in_order(|key| *key += u32::from(*key >= 3) * 2);
        assert!(map.keys().copied().eq([0, 1, 2, 5, 6, 7, 8, 9]));
        assert_eq!(
            (map.get(&2), map.get(&3), map.get(&5)),
            (Some(&20), None, Some(&30))
        );
        assert_eq!(map.insert(5, 0), Some(30), "found by the new key");
    }

    /// The set holds each value once, in order, whether inserted one by one or extended. Red if a
    /// repeat is kept or the extension leaves the values unsorted.
    #[test]
    fn the_set_holds_each_value_once_in_order() {
        let mut set = SortedVecSet::new();
        let mut reference = BTreeSet::new();
        for value in scrambled() {
            assert_eq!(set.insert(value), reference.insert(value), "insert {value}");
        }
        assert!(set.iter().eq(reference.iter()));
        let mut extended: SortedVecSet<u32> = [9, 3].into_iter().collect();
        extended.extend([5, 3, 1]);
        assert_eq!(extended.iter().copied().collect::<Vec<_>>(), [1, 3, 5, 9]);
        assert!(extended.contains(&5) && !extended.contains(&4));
    }
}
