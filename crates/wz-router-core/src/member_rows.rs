// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Members standing on keys of a tree, each with a value: rows found by their key, and by their key
//! and themselves.
//!
//! The members of a key are a list its node on the tree ([`KeyTree`]) heads, and a member of a key is
//! found through a hash table over the rows. So a member takes no block of its own, and a version of
//! the tables that shares the rows copies the leaves of what it writes ([`crate::rows`]).
//!
//! The tree is not the rows': a write is lent it, and so is a read that names a key.

use alloc::vec::Vec;
use core::fmt;
use core::hash::{BuildHasher, Hash};

use crate::key_tree::{AskedKey, HeldKey, KeyTree, Store};
use crate::rows::{Chained, Chains, Place, Rows};

/// Members of type `M` on keys, with a `V` each. See the module documentation.
pub(crate) struct MemberRows<M, V> {
    members: Rows<Member<M, V>>,
    /// The members by the node they stand under and themselves.
    by_member: Chains,
    /// Whose heads they are on the tree, each key counting its members.
    store: Store,
}

/// A member, in the list of the node of its key.
#[derive(Clone)]
struct Member<M, V> {
    member: M,
    value: V,
    node: Place,
    hash: u32,
    next_in_chain: Option<Place>,
    before: Option<Place>,
    after: Option<Place>,
}

impl<M, V> Chained for Member<M, V> {
    fn hash(&self) -> u32 {
        self.hash
    }
    fn next(&self) -> Option<Place> {
        self.next_in_chain
    }
    fn set_next(&mut self, next: Option<Place>) {
        self.next_in_chain = next;
    }
}

impl<M, V> MemberRows<M, V> {
    /// No member, on the tree `keys`, whose hasher the members are hashed under too: both are a
    /// remote's to choose.
    pub(crate) fn new(keys: &mut KeyTree) -> Self {
        Self {
            members: Rows::new(),
            by_member: Chains::new(),
            store: keys.store(),
        }
    }

    /// How many members stand on keys, one on two keys counted twice.
    pub(crate) fn len(&self) -> usize {
        self.members.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// Whose heads the members are, for a test that walks the tree itself.
    #[cfg(test)]
    pub(crate) fn store(&self) -> Store {
        self.store
    }

    /// Every member with its value and the node of its key, in no stated order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (Place, &M, &V)> + '_ {
        self.members
            .iter()
            .map(|(_, held)| (held.node, &held.member, &held.value))
    }

    /// The members under the key of `node`.
    pub(crate) fn on_node<'s>(
        &'s self,
        keys: &KeyTree,
        node: Place,
    ) -> impl Iterator<Item = (&'s M, &'s V)> + 's {
        core::iter::successors(keys.first(node, self.store), |at| self.members[*at].after)
            .map(|at| &self.members[at])
            .map(|held| (&held.member, &held.value))
    }

    /// The members on exactly `keyexpr`.
    pub(crate) fn on_key<'s>(
        &'s self,
        keys: &KeyTree,
        keyexpr: &(impl AskedKey + ?Sized),
    ) -> impl Iterator<Item = (&'s M, &'s V)> + 's {
        keys.find(keyexpr)
            .map(|node| self.on_node(keys, node))
            .into_iter()
            .flatten()
    }

    /// How many members stand on exactly `keyexpr`.
    pub(crate) fn count_on(&self, keys: &KeyTree, keyexpr: &(impl AskedKey + ?Sized)) -> usize {
        keys.find(keyexpr)
            .map_or(0, |node| keys.count(node, self.store) as usize)
    }

    /// The nodes of the keys some member stands on that may intersect `keyexpr`, each once, and
    /// possibly some whose key does not; `None` once they hold more than `most` members together
    /// ([`KeyTree::meeting`]).
    pub(crate) fn meeting(&self, keys: &KeyTree, keyexpr: &str, most: usize) -> Option<Vec<Place>> {
        // The tree is walked for the other tables' keys too, and not at all for a table of none.
        if self.is_empty() {
            return Some(Vec::new());
        }
        keys.meeting(keyexpr, self.store, most)
    }
}

impl<M: Hash + Eq, V> MemberRows<M, V> {
    fn hash_of(keys: &KeyTree, node: Place, member: &M) -> u32 {
        keys.hasher().hash_one((node, member)) as u32
    }

    fn at(&self, node: Place, hash: u32, member: &M) -> Option<Place> {
        self.by_member
            .find(&self.members, hash, |held| {
                held.node == node && held.member == *member
            })
            .map(|(place, _)| place)
    }

    fn place_of(
        &self,
        keys: &KeyTree,
        keyexpr: &(impl AskedKey + ?Sized),
        member: &M,
    ) -> Option<Place> {
        let node = keys.find(keyexpr)?;
        self.at(node, Self::hash_of(keys, node, member), member)
    }

    /// The value of `member` on exactly `keyexpr`.
    pub(crate) fn get(
        &self,
        keys: &KeyTree,
        keyexpr: &(impl AskedKey + ?Sized),
        member: &M,
    ) -> Option<&V> {
        let at = self.place_of(keys, keyexpr, member)?;
        Some(&self.members[at].value)
    }
}

impl<M: Hash + Eq + Clone, V: Clone + PartialEq> MemberRows<M, V> {
    /// Stand `member` on `keyexpr` with `value`, saying whether that changed anything: it did not
    /// stand there, or with another value.
    pub(crate) fn put(
        &mut self,
        keys: &mut KeyTree,
        keyexpr: &(impl AskedKey + ?Sized),
        member: M,
        value: V,
    ) -> bool {
        let node = keys.make(keyexpr);
        let hash = Self::hash_of(keys, node, &member);
        if let Some(at) = self.at(node, hash, &member) {
            let changed = self.members[at].value != value;
            if changed {
                self.members.at_mut(at).value = value;
            }
            return changed;
        }
        let after = keys.first(node, self.store);
        let place = self.members.insert(Member {
            member,
            value,
            node,
            hash,
            next_in_chain: None,
            before: None,
            after,
        });
        if let Some(after) = after {
            self.members.at_mut(after).before = Some(place);
        }
        self.by_member.enter(&mut self.members, place);
        let held = keys.count(node, self.store);
        keys.head(node, self.store, Some(place), held + 1);
        true
    }
}

impl<M: Hash + Eq + Clone, V: Clone> MemberRows<M, V> {
    /// Take `member` off `keyexpr`, saying whether it stood there. A member that did not writes
    /// nothing.
    pub(crate) fn remove(
        &mut self,
        keys: &mut KeyTree,
        keyexpr: &(impl AskedKey + ?Sized),
        member: &M,
    ) -> bool {
        let place = self.place_of(keys, keyexpr, member);
        if let Some(place) = place {
            self.take(keys, place);
        }
        place.is_some()
    }

    /// Take `member` off every key it stands on, returning them. Every member is tried.
    pub(crate) fn remove_member(&mut self, keys: &mut KeyTree, member: &M) -> Vec<HeldKey> {
        let held: Vec<Place> = self
            .members
            .iter()
            .filter(|(_, held)| held.member == *member)
            .map(|(place, _)| place)
            .collect();
        held.into_iter()
            .map(|place| {
                let key = keys.key(self.members[place].node).clone();
                self.take(keys, place);
                key
            })
            .collect()
    }

    fn take(&mut self, keys: &mut KeyTree, place: Place) {
        self.by_member.leave(&mut self.members, place);
        let gone = self.members.remove(place);
        if let Some(after) = gone.after {
            self.members.at_mut(after).before = gone.before;
        }
        let first = match gone.before {
            Some(before) => {
                self.members.at_mut(before).after = gone.after;
                keys.first(gone.node, self.store)
            }
            None => gone.after,
        };
        let held = keys.count(gone.node, self.store);
        keys.head(gone.node, self.store, first, held - 1);
        keys.release(gone.node);
    }
}

impl<M, V> Clone for MemberRows<M, V> {
    fn clone(&self) -> Self {
        Self {
            members: self.members.clone(),
            by_member: self.by_member.clone(),
            store: self.store,
        }
    }
}

impl<M, V> fmt::Debug for MemberRows<M, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemberRows")
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::RemoteKeyHasher;
    use alloc::string::{String, ToString};

    fn tree() -> KeyTree {
        KeyTree::new(RemoteKeyHasher::new(0x3e3b_0001, 0x3e3b_0002))
    }

    /// Two tables on one tree hold their own members of a key: a member put twice is one, with the
    /// last value; one taken off leaves the other's, and the key goes with the last of them. Turned
    /// red by a table that heads its members for every table of the tree, by a put that adds a
    /// second row, and by a removal that leaves the key on the tree.
    #[test]
    fn tables_on_one_tree_hold_their_own_members_of_a_key() {
        let mut keys = tree();
        let mut one: MemberRows<u8, u32> = MemberRows::new(&mut keys);
        let mut other: MemberRows<u8, u32> = MemberRows::new(&mut keys);
        assert!(one.put(&mut keys, "demo/a", 1, 10));
        assert!(!one.put(&mut keys, "demo/a", 1, 10), "nothing changed");
        assert!(one.put(&mut keys, "demo/a", 1, 11), "the value did");
        assert!(one.put(&mut keys, "demo/a", 2, 20));
        assert!(other.put(&mut keys, "demo/a", 1, 30));
        assert_eq!((one.len(), other.len()), (2, 1));
        assert_eq!(one.get(&keys, "demo/a", &1), Some(&11));
        assert_eq!(other.get(&keys, "demo/a", &1), Some(&30));
        assert_eq!(other.get(&keys, "demo/a", &2), None);
        assert_eq!(one.count_on(&keys, "demo/a"), 2);
        assert_eq!(one.count_on(&keys, "demo"), 0, "a prefix is no key of it");
        let mut on_key: Vec<(u8, u32)> =
            one.on_key(&keys, "demo/a").map(|(m, v)| (*m, *v)).collect();
        on_key.sort_unstable();
        assert_eq!(on_key, [(1, 11), (2, 20)]);
        assert!(one.on_key(&keys, "demo").next().is_none());

        assert!(one.remove(&mut keys, "demo/a", &1));
        assert!(!one.remove(&mut keys, "demo/a", &1), "it is gone");
        assert!(one.remove(&mut keys, "demo/a", &2));
        assert_eq!(
            other.count_on(&keys, "demo/a"),
            1,
            "the other keeps its own"
        );
        assert!(other.remove(&mut keys, "demo/a", &1));
        assert!(keys.is_empty());
    }

    /// A member is hashed under the router's keys, as a remote chooses it, and apart under two keys.
    #[test]
    fn a_member_hashes_under_the_routers_keys() {
        let mut one = tree();
        let mut other = KeyTree::new(RemoteKeyHasher::new(0x3e3b_0001, 0x3e3b_0003));
        let (a, b) = (one.make("a"), one.make("b"));
        assert_eq!(other.make("a"), a, "the same place");
        let hash = |keys: &KeyTree, node| MemberRows::<u64, ()>::hash_of(keys, node, &7);
        assert_ne!(hash(&one, a), hash(&other, a));
        assert_ne!(hash(&one, a), hash(&one, b));
    }

    /// A member taken off every key leaves the ones beside it, wherever it lies in a key's list,
    /// and is named each key it stood on once. Turned red by a removal that stops at the first, and
    /// by one that unlinks the rows after it.
    #[test]
    fn a_member_leaves_every_key_and_no_other_member() {
        let mut keys = tree();
        let mut rows: MemberRows<u8, ()> = MemberRows::new(&mut keys);
        for (key, members) in [("a", [1, 2, 3]), ("b/*", [2, 1, 3]), ("c", [2, 3, 1])] {
            for member in members {
                assert!(rows.put(&mut keys, key, member, ()));
            }
        }
        let mut gone: Vec<String> = rows
            .remove_member(&mut keys, &1)
            .iter()
            .map(|key| key.to_string())
            .collect();
        gone.sort_unstable();
        assert_eq!(gone, ["a", "b/*", "c"]);
        assert!(rows.remove_member(&mut keys, &1).is_empty());
        assert_eq!(rows.len(), 6);
        for key in ["a", "b/*", "c"] {
            let mut left: Vec<u8> = rows.on_key(&keys, key).map(|(m, ())| *m).collect();
            left.sort_unstable();
            assert_eq!(left, [2, 3], "{key}");
        }
        let mut every: Vec<(String, u8)> = rows
            .iter()
            .map(|(node, member, ())| (keys.key(node).to_string(), *member))
            .collect();
        every.sort_unstable();
        assert_eq!(every.len(), 6);
        assert_eq!(every[0], ("a".to_string(), 2));
        rows.remove_member(&mut keys, &2);
        rows.remove_member(&mut keys, &3);
        assert!(rows.is_empty() && keys.is_empty());
        assert_eq!(rows.meeting(&keys, "**", 0), Some(Vec::new()));
    }
}
