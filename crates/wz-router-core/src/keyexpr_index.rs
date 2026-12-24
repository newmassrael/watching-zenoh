// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An index of members by keyexpr: which of the members stored under keyexprs may meet a keyexpr a
//! declaration names, found without trying every stored keyexpr.
//!
//! The router's interest stores answered "which faces asked for something this declaration meets"
//! by trying every face's every interest, so each declaration cost as many tries as faces were up
//! (`docs/router-table-snapshots.md`, sections 6.3 and 7). This index answers it from the tree of
//! the keyexprs' chunks ([`KeyTree`]), which finds every keyexpr that can intersect the query and
//! may find more: the caller refines each member with the exact matcher
//! (`wz_session_core::keyexpr_match::keyexpr_intersects`), so the answer after the refine is the
//! answer the full scan gave.
//!
//! The index holds a tree of its own beside its members ([`MemberRows`]), and takes no block a
//! member or a node: a version of the tables that shares it copies the leaves of what it writes.

use alloc::vec::Vec;
use core::fmt;
use core::hash::Hash;

use crate::hash::RemoteKeyHasher;
use crate::key_tree::KeyTree;
use crate::member_rows::MemberRows;

/// An index of members of type `M` by keyexpr. See the module documentation.
pub struct KeyexprIndex<M> {
    keys: KeyTree,
    members: MemberRows<M, ()>,
}

impl<M> KeyexprIndex<M> {
    /// An empty index of the router whose keys are `hasher`: a chunk and a member are a remote's to
    /// choose, so both are hashed under them.
    pub fn new(hasher: RemoteKeyHasher) -> Self {
        let mut keys = KeyTree::new(hasher);
        Self {
            members: MemberRows::new(&mut keys),
            keys,
        }
    }

    /// How many members the index holds: what the tests compare with the stores that index.
    pub fn len(&self) -> usize {
        self.members.len()
    }

    /// Whether the index holds no member: one read, which is how a store that holds no future
    /// interest answers a declaration without walking anything.
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// Every member stored under a keyexpr that may intersect `keyexpr`, each once, and possibly
    /// some whose keyexpr does not: the caller refines each with the exact matcher (see the module
    /// documentation).
    pub fn intersecting(&self, keyexpr: &str) -> Vec<&M> {
        self.intersecting_within(keyexpr, usize::MAX)
            .unwrap_or_default()
    }

    /// [`intersecting`](Self::intersecting) while it finds `most` members or fewer, and `None`, its
    /// walk stopped, once it has found more: for a caller that has a cheaper way to the answer
    /// past that many, a scan of every member it holds elsewhere. A walk visits states, a set of
    /// them kept, and costs more a member found than a scan costs a member tried.
    pub fn intersecting_within(&self, keyexpr: &str, most: usize) -> Option<Vec<&M>> {
        let nodes = self.members.meeting(&self.keys, keyexpr, most)?;
        Some(
            nodes
                .into_iter()
                .flat_map(|node| self.members.on_node(&self.keys, node))
                .map(|(member, ())| member)
                .collect(),
        )
    }
}

impl<M: Hash + Eq> KeyexprIndex<M> {
    /// Whether `member` is stored under `keyexpr`.
    pub fn contains(&self, keyexpr: &str, member: &M) -> bool {
        self.members.get(&self.keys, keyexpr, member).is_some()
    }
}

impl<M: Hash + Eq + Clone> KeyexprIndex<M> {
    /// Store `member` under `keyexpr`, saying whether it was not there.
    pub fn insert(&mut self, keyexpr: &str, member: M) -> bool {
        self.members.put(&mut self.keys, keyexpr, member, ())
    }

    /// Take `member` out from under `keyexpr`, saying whether it was there. A member not there
    /// writes nothing.
    pub fn remove(&mut self, keyexpr: &str, member: &M) -> bool {
        self.members.remove(&mut self.keys, keyexpr, member)
    }
}

impl<M> Clone for KeyexprIndex<M> {
    fn clone(&self) -> Self {
        Self {
            keys: self.keys.clone(),
            members: self.members.clone(),
        }
    }
}

impl<M> fmt::Debug for KeyexprIndex<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyexprIndex")
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, HashMap};
    use wz_session_core::keyexpr_match::keyexpr_intersects;

    /// A small deterministic generator (xorshift64*), so that a failing sequence replays.
    struct Draw(u64);

    impl Draw {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        /// A keyexpr of one to four chunks, drawn from chunks that exercise every rule the
        /// matcher has: literals, `*`, `**`, `$*` within a chunk, and a verbatim chunk.
        fn keyexpr(&mut self) -> String {
            const CHUNKS: [&str; 9] = ["a", "b", "c", "*", "**", "x$*", "$*y", "@v", "@w"];
            let depth = 1 + self.next() % 4;
            (0..depth)
                .map(|_| CHUNKS[(self.next() % CHUNKS.len() as u64) as usize])
                .collect::<Vec<_>>()
                .join("/")
        }
    }

    fn exact(query: &str, target: &str) -> bool {
        keyexpr_intersects(query, target)
    }

    /// The keys of a router of these tests.
    fn keys() -> RemoteKeyHasher {
        RemoteKeyHasher::new(0x1d3e_0001, 0x1d3e_0002)
    }

    /// A member that comes back to a key declared and withdrawn again and again leaves nothing
    /// behind it, and an index left with no member keeps no node.
    #[test]
    fn a_key_withdrawn_leaves_no_node() {
        let mut index: KeyexprIndex<u32> = KeyexprIndex::new(keys());
        assert!(index.insert("keep/me", 0));
        for i in 1..1_000u32 {
            let keyexpr = format!("churn/{}/x", i % 7);
            assert!(index.insert(&keyexpr, i));
            assert!(index.remove(&keyexpr, &i));
            assert!(index.keys.find("churn").is_none(), "its nodes went with it");
        }
        assert_eq!(index.intersecting("**"), [&0], "the member kept is found");
        assert!(index.remove("keep/me", &0));
        assert!(index.keys.is_empty() && index.members.is_empty());
    }

    /// Every `(keyexpr, member)` the index holds, read off its nodes' lists.
    fn stored(index: &KeyexprIndex<u32>) -> BTreeSet<(String, u32)> {
        let nodes = index
            .keys
            .walk("**", index.members.store(), usize::MAX)
            .found;
        let mut out = BTreeSet::new();
        for node in nodes {
            let held: Vec<u32> = index
                .members
                .on_node(&index.keys, node)
                .map(|(member, ())| *member)
                .collect();
            assert_eq!(
                held.len(),
                index.keys.count(node, index.members.store()) as usize
            );
            out.extend(
                held.into_iter()
                    .map(|m| (index.keys.key(node).to_string(), m)),
            );
        }
        out
    }

    /// Drive the index and a plain map of members to keyexprs through the same random inserts and
    /// removals, and after each step require: the same members held, and for random queries every
    /// member the exact matcher accepts among the found ones, each found once.
    #[test]
    fn the_index_finds_every_member_the_full_scan_finds() {
        for seed in 1..=8u64 {
            let mut draw = Draw(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut index: KeyexprIndex<u32> = KeyexprIndex::new(keys());
            let mut model: HashMap<u32, String> = HashMap::new();
            let mut kept: Vec<(KeyexprIndex<u32>, HashMap<u32, String>)> = Vec::new();
            for step in 0..600 {
                let member = (draw.next() % 48) as u32;
                if draw.next().is_multiple_of(3) {
                    let held = model.remove(&member);
                    let keyexpr = held.clone().unwrap_or_else(|| draw.keyexpr());
                    assert_eq!(index.remove(&keyexpr, &member), held.is_some());
                } else if let std::collections::hash_map::Entry::Vacant(slot) = model.entry(member)
                {
                    let keyexpr = draw.keyexpr();
                    assert!(index.insert(&keyexpr, member));
                    assert!(
                        !index.insert(&keyexpr, member),
                        "a second insert adds nothing"
                    );
                    slot.insert(keyexpr);
                }
                assert_eq!(index.len(), model.len());
                let want: BTreeSet<(String, u32)> =
                    model.iter().map(|(m, k)| (k.clone(), *m)).collect();
                assert_eq!(stored(&index), want, "seed {seed} step {step}");
                for _ in 0..6 {
                    let query = draw.keyexpr();
                    let found = index.intersecting(&query);
                    let unique: BTreeSet<u32> = found.iter().map(|m| **m).collect();
                    assert_eq!(
                        unique.len(),
                        found.len(),
                        "a member found twice for {query}"
                    );
                    for (member, target) in &model {
                        if exact(&query, target) {
                            assert!(
                                unique.contains(member),
                                "seed {seed} step {step}: {query} meets {target} of {member}, \
                                 which the index did not find"
                            );
                        }
                    }
                }
                if step % 50 == 0 {
                    kept.push((index.clone(), model.clone()));
                }
            }
            // A copy is not moved by writes to the index it was copied from.
            for (copy, model) in kept {
                let want: BTreeSet<(String, u32)> =
                    model.iter().map(|(m, k)| (k.clone(), *m)).collect();
                assert_eq!(stored(&copy), want);
            }
        }
    }

    /// A query of a key with no wildcard, among keys with none, visits the key's own path and
    /// finds only the members stored under that very key.
    #[test]
    fn a_literal_query_among_literal_keys_walks_its_own_path() {
        let mut index: KeyexprIndex<u32> = KeyexprIndex::new(keys());
        for i in 0..20_000u32 {
            index.insert(&format!("mesh/dev_{i}"), i);
        }
        index.insert("mesh/dev_7", 1_000_000);
        let walk = index
            .keys
            .walk("mesh/dev_7", index.members.store(), usize::MAX);
        let found: BTreeSet<u32> = index
            .intersecting("mesh/dev_7")
            .into_iter()
            .copied()
            .collect();
        assert_eq!(found, BTreeSet::from([7, 1_000_000]));
        assert_eq!(walk.seen.len(), 3, "the root, `mesh` and `mesh/dev_7`");
    }

    /// A stored wildcard is found by a literal query beside the literal key it meets, and the
    /// other literal keys are not walked.
    #[test]
    fn a_literal_query_walks_the_wild_branches_and_its_own_literal_only() {
        let mut index: KeyexprIndex<u32> = KeyexprIndex::new(keys());
        for i in 0..1_000u32 {
            index.insert(&format!("mesh/dev_{i}"), i);
        }
        index.insert("mesh/*", 2_000);
        index.insert("**", 3_000);
        index.insert("mesh/**/x", 4_000);
        let walk = index
            .keys
            .walk("mesh/dev_7", index.members.store(), usize::MAX);
        let found: BTreeSet<u32> = index
            .intersecting("mesh/dev_7")
            .into_iter()
            .copied()
            .collect();
        assert!(found.is_superset(&BTreeSet::from([7, 2_000, 3_000])));
        assert!(found.iter().all(|m| *m >= 1_000 || *m == 7));
        assert!(walk.seen.len() < 16, "visited {}", walk.seen.len());
    }

    /// A wildcard query finds every key under the prefix it names and none outside it.
    #[test]
    fn a_wildcard_query_walks_only_the_prefix_it_names() {
        let mut index: KeyexprIndex<u32> = KeyexprIndex::new(keys());
        for i in 0..1_000u32 {
            index.insert(&format!("a/{i}"), i);
            index.insert(&format!("b/{i}"), 10_000 + i);
        }
        let found: BTreeSet<u32> = index.intersecting("a/**").into_iter().copied().collect();
        assert_eq!(found, (0..1_000).collect());
    }

    /// A bounded walk answers what the full walk answers while it finds no more than its bound,
    /// and stops with no answer once it finds more. Turned red by a bounded walk that answers past
    /// its bound, or loses a member within it.
    #[test]
    fn a_bounded_walk_answers_within_its_bound_and_stops_past_it() {
        let mut index: KeyexprIndex<u32> = KeyexprIndex::new(keys());
        for i in 0..100u32 {
            index.insert(&format!("a/{i}"), i);
        }
        index.insert("b/x", 1_000);
        let full: BTreeSet<u32> = index.intersecting("a/**").into_iter().copied().collect();
        assert_eq!(full.len(), 100);
        let within: BTreeSet<u32> = index
            .intersecting_within("a/**", 100)
            .expect("100 members are within a bound of 100")
            .into_iter()
            .copied()
            .collect();
        assert_eq!(within, full);
        assert!(
            index.intersecting_within("a/**", 99).is_none(),
            "100 members are past a bound of 99"
        );
        assert!(
            index.intersecting_within("b/x", 0).is_none(),
            "one member is past a bound of none"
        );
        assert_eq!(
            index.intersecting_within("c/x", 0).map(|found| found.len()),
            Some(0),
            "a walk that finds nothing answers"
        );
    }

    /// An empty index answers a query with nothing, before anything is stored and after the last
    /// member left.
    #[test]
    fn an_empty_index_answers_nothing() {
        let mut index: KeyexprIndex<u32> = KeyexprIndex::new(keys());
        assert!(index.intersecting("**").is_empty());
        assert!(index.insert("a/b", 1));
        assert_eq!(index.intersecting("**"), [&1]);
        assert!(index.remove("a/b", &1));
        assert!(index.intersecting("**").is_empty());
    }

    /// An insertion of a member already held adds nothing and says so; a removal of one not held,
    /// under a path held or not, takes nothing.
    #[test]
    fn an_insertion_of_a_member_held_adds_nothing_and_a_removal_of_one_not_held_takes_nothing() {
        let mut index: KeyexprIndex<u32> = KeyexprIndex::new(keys());
        assert!(index.insert("a/b", 1));
        assert!(!index.insert("a/b", 1), "the member is held already");
        assert_eq!(index.len(), 1);
        assert_eq!(index.intersecting("a/b"), [&1]);
        assert!(!index.remove("a/c", &1), "a path not held");
        assert!(!index.remove("a/b", &2), "a member not held");
        assert_eq!(index.len(), 1);
        assert!(index.contains("a/b", &1));
        assert!(index.remove("a/b", &1));
        assert!(index.is_empty() && index.keys.is_empty());
    }

    /// A write to a copy of a large index leaves the copied index as it was, and removing the
    /// last member under a branch drops the branch.
    #[test]
    fn a_write_to_a_copy_leaves_the_original_and_prunes_empty_branches() {
        let mut index: KeyexprIndex<u32> = KeyexprIndex::new(keys());
        for i in 0..10_000u32 {
            index.insert(&format!("k/{}/{}", i % 100, i), i);
        }
        let mut copy = index.clone();
        assert!(copy.remove("k/7/7", &7));
        assert!(copy.insert("k/7/new", 99_999));
        assert!(index.contains("k/7/7", &7));
        assert!(!index.contains("k/7/new", &99_999));
        assert!(!copy.contains("k/7/7", &7));
        assert_eq!((index.len(), copy.len()), (10_000, 10_000));
        let mut alone: KeyexprIndex<u32> = KeyexprIndex::new(keys());
        alone.insert("p/q/r", 1);
        assert!(alone.remove("p/q/r", &1));
        assert!(alone.keys.is_empty() && alone.is_empty());
        assert!(!alone.remove("p/q/r", &1));
    }
}
