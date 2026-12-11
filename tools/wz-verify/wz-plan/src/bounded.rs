// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A cache that holds what was taken last, up to so many bytes (`git_tree.Bounded` in
//! `scripts/lib/git_tree.py`): a plan of the whole tree asks hundreds of readings, and a process
//! that kept every one would grow with them.

use indexmap::IndexMap;
use std::hash::Hash;

/// What a string costs in a set or a map beyond its text: its header and its share of a node.
const STRING_BYTES: usize = 48;

/// The bytes these strings take, each with what a container spends on it.
pub fn bytes_of<'s>(strings: impl IntoIterator<Item = &'s String>) -> usize {
    strings.into_iter().map(|s| s.len() + STRING_BYTES).sum()
}

/// Values by key, up to `most` bytes of them, the one kept last always.
#[derive(Debug)]
pub struct Bounded<K, V> {
    most: usize,
    held: usize,
    /// each value with its bytes, the one taken longest ago first
    kept: IndexMap<K, (V, usize)>,
}

impl<K: Hash + Eq, V: Clone> Bounded<K, V> {
    pub fn new(most: usize) -> Self {
        Bounded {
            most,
            held: 0,
            kept: IndexMap::new(),
        }
    }

    /// The value of `key`, which is the last taken now.
    pub fn get(&mut self, key: &K) -> Option<V> {
        let at = self.kept.get_index_of(key)?;
        let last = self.kept.len() - 1;
        self.kept.move_index(at, last);
        self.kept.get(key).map(|(value, _)| value.clone())
    }

    /// Keeps `value`, which takes `bytes`, and lets go of those taken longest ago past the most.
    pub fn keep(&mut self, key: K, value: V, bytes: usize) {
        if let Some((_, was)) = self.kept.shift_remove(&key) {
            self.held -= was;
        }
        self.held += bytes;
        self.kept.insert(key, (value, bytes));
        while self.held > self.most && self.kept.len() > 1 {
            if let Some((_, (_, was))) = self.kept.shift_remove_index(0) {
                self.held -= was;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(cache: &Bounded<&'static str, usize>) -> Vec<&'static str> {
        cache.kept.keys().copied().collect()
    }

    /// Red if a cache holds more than its most, lets go of what was taken last, loses count, or
    /// does not hold a value larger than itself alone.
    #[test]
    fn bounded_lets_go_of_what_was_taken_longest_ago() {
        let mut few = Bounded::new(10);
        few.keep("a", 1, 4);
        few.keep("b", 2, 4);
        assert_eq!(few.get(&"a"), Some(1));
        few.keep("c", 3, 4);
        assert_eq!((keys(&few), few.held), (vec!["a", "c"], 8));
        assert_eq!(few.get(&"b"), None);
        few.keep("a", 5, 2);
        assert_eq!((few.get(&"a"), few.held), (Some(5), 6));
        few.keep("d", 4, 40);
        assert_eq!((keys(&few), few.held), (vec!["d"], 40));
        few.keep("e", 6, 1);
        assert_eq!((keys(&few), few.held), (vec!["e"], 1));
    }
}
