// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What faces declared, each under an id of its own on a key: held as rows, found by face, by id and
//! by key.
//!
//! A declaration is a row ([`crate::rows`]) in two lists, its key's and its face's, and is found by
//! its face and id through a hash table over the rows. The keys are the tree of their chunks
//! ([`KeyTree`]), so the keys an asked keyexpr may meet are found by walking the branches it can
//! meet, wildcards on either side included, and what is declared on one exact key, by which faces and
//! with which values, is the list the key's node heads. A declaration takes no block of its own and
//! names its key by the key's node, whose text every declaration on the key shares.
//!
//! The router's tables, which hold these, can be copied as a version and the copy written: a change
//! copies the leaves of the rows it writes and not the rows
//! (`docs/router-table-snapshots.md`, phase 6).

use alloc::vec::Vec;
use core::hash::BuildHasher;

use wz_session_core::keyexpr_match::keyexpr_intersects;
use wz_session_core::queryable_info::QueryableInfo;

use crate::face::FaceId;
use crate::hash::{LocalKeySet, RemoteKeyHasher};
use crate::key_tree::{HeldKey, KeyTree, Store};
use crate::persistent_map::AssignedKeyMap;
use crate::rows::{Chained, Chains, Place, Rows};

/// What a client declaration carries beside its key, and how the declarations of one face on one key
/// read as one: the face is one holder of the key, whatever number of ids it declared it under.
///
/// `merge` is associative and commutative, so the fold over a face's ids does not depend on the
/// order they were declared in.
pub trait Held: Clone + PartialEq {
    /// The value two declarations on one key amount to.
    #[must_use]
    fn merge(self, other: Self) -> Self;
}

/// A subscriber and a liveliness token carry nothing beside their key.
impl Held for () {
    fn merge(self, _other: Self) -> Self {}
}

/// A queryable's: complete if any is, at the nearest distance, as the pin merges the queryables of
/// one face (`zenoh/src/net/routing/hat/broker/queries.rs` @ `.reduce(merge_qabl_infos);`).
impl Held for QueryableInfo {
    fn merge(self, other: Self) -> Self {
        QueryableInfo::merge(self, other)
    }
}

/// One declaration: `id` of `face` on the key of `node`.
#[derive(Debug, Clone)]
struct Declaration<V> {
    face: FaceId,
    id: u64,
    value: V,
    /// The hash of the face and the id, the id being the remote's to choose.
    hash: u32,
    next_in_chain: Option<Place>,
    node: Place,
    /// Its neighbours on its key, where one face's declarations lie side by side.
    on_key: Beside,
    /// Its neighbours among its face's.
    of_face: Beside,
}

/// The neighbours of a row in a list.
#[derive(Debug, Clone, Copy, Default)]
struct Beside {
    before: Option<Place>,
    after: Option<Place>,
}

impl<V> Chained for Declaration<V> {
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

/// What faces declared: per face, by declaration id; and by key. See the module documentation.
#[derive(Debug, Clone)]
pub struct DeclaredRows<V> {
    declarations: Rows<Declaration<V>>,
    /// The declarations by face and id.
    by_id: Chains,
    /// The first declaration of each face that holds one.
    by_face: AssignedKeyMap<FaceId, Place>,
    /// The keys some face declares, each heading its declarations and counting the faces they are
    /// of.
    keys: KeyTree,
    /// The one store of the tree.
    store: Store,
}

/// The declarations on one key some face declares.
pub struct Holders<'s, V> {
    store: &'s DeclaredRows<V>,
    node: Place,
}

impl<V> Clone for Holders<'_, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<V> Copy for Holders<'_, V> {}

impl<'s, V> Holders<'s, V> {
    fn rows(self) -> impl Iterator<Item = &'s Declaration<V>> {
        let rows = &self.store.declarations;
        core::iter::successors(self.store.keys.first(self.node, self.store.store), |at| {
            rows[*at].on_key.after
        })
        .map(|at| &rows[at])
    }

    /// Every declaration on the key: its face and its value, a face's declarations side by side.
    pub fn declarations(self) -> impl Iterator<Item = (FaceId, &'s V)> {
        self.rows().map(|held| (held.face, &held.value))
    }

    /// The faces declaring the key, each once.
    pub fn faces(self) -> impl Iterator<Item = FaceId> + 's {
        let mut last = None;
        self.rows()
            .map(|held| held.face)
            .filter(move |face| last.replace(*face) != Some(*face))
    }
}

impl<V: Held> Holders<'_, V> {
    /// The value every face but `except` holds on the key together, `None` when none does.
    pub fn value(self, except: Option<FaceId>) -> Option<V> {
        self.declarations()
            .filter(|(face, _)| Some(*face) != except)
            .map(|(_, value)| value.clone())
            .reduce(Held::merge)
    }
}

impl<V> DeclaredRows<V> {
    /// No declaration, for the router whose keys are `hasher`: the keys and the ids are the
    /// faces' to choose, so both are hashed under them.
    pub fn new(hasher: RemoteKeyHasher) -> Self {
        let mut keys = KeyTree::new(hasher);
        Self {
            declarations: Rows::new(),
            by_id: Chains::new(),
            by_face: AssignedKeyMap::default(),
            store: keys.store(),
            keys,
        }
    }

    /// The keys of the router these are of, which the tests hold to the router's.
    #[cfg(test)]
    pub(crate) fn key_hasher(&self) -> RemoteKeyHasher {
        self.keys.hasher()
    }

    /// Whether no face declares anything.
    pub fn is_empty(&self) -> bool {
        self.declarations.is_empty()
    }

    /// The faces that declare something, in no stated order.
    pub fn faces(&self) -> impl Iterator<Item = FaceId> + '_ {
        self.by_face.keys().copied()
    }

    fn rows_of(&self, face: FaceId) -> impl Iterator<Item = Place> + '_ {
        core::iter::successors(self.by_face.get(&face).copied(), |at| {
            self.declarations[*at].of_face.after
        })
    }

    /// Whether `face` holds any declaration.
    pub fn declares(&self, face: FaceId) -> bool {
        self.by_face.contains_key(&face)
    }

    /// The key and the value of each declaration of `face`, a key it declares under two ids twice.
    pub fn of_face(&self, face: FaceId) -> impl Iterator<Item = (&HeldKey, &V)> + '_ {
        self.rows_of(face).map(|at| {
            let held = &self.declarations[at];
            (self.keys.key(held.node), &held.value)
        })
    }

    /// The key of each declaration of `face`, a key it declares under two ids twice.
    pub fn keys_of(&self, face: FaceId) -> impl Iterator<Item = &HeldKey> + '_ {
        self.of_face(face).map(|(key, _)| key)
    }

    fn hash_of(&self, face: FaceId, id: u64) -> u32 {
        self.keys.hasher().hash_one((face, id)) as u32
    }

    fn place_of(&self, face: FaceId, id: u64) -> Option<Place> {
        self.by_id
            .find(&self.declarations, self.hash_of(face, id), |held| {
                held.face == face && held.id == id
            })
            .map(|(place, _)| place)
    }

    /// Whether `face` holds `id`.
    pub fn holds(&self, face: FaceId, id: u64) -> bool {
        self.place_of(face, id).is_some()
    }

    /// The key `id` of `face` names.
    pub fn key_of(&self, face: FaceId, id: u64) -> Option<&HeldKey> {
        let at = self.place_of(face, id)?;
        Some(self.keys.key(self.declarations[at].node))
    }

    /// A declaration of `face` on the key of `node`, the first of them on the key. Looked for on
    /// the key and among the face's at once, so that neither a key of many faces nor a face of many
    /// keys is walked past the end of the other.
    fn first_on(&self, face: FaceId, node: Place) -> Option<Place> {
        let mut on_key = self.keys.first(node, self.store);
        let mut of_face = self.by_face.get(&face).copied();
        while let (Some(here), Some(there)) = (on_key, of_face) {
            if self.declarations[here].face == face {
                return Some(here);
            }
            if self.declarations[there].node == node {
                return Some(self.first_beside(there));
            }
            on_key = self.declarations[here].on_key.after;
            of_face = self.declarations[there].of_face.after;
        }
        None
    }

    /// The first of the declarations that lie beside `at` on its key and are its face's.
    fn first_beside(&self, mut at: Place) -> Place {
        let face = self.declarations[at].face;
        while let Some(before) = self.declarations[at].on_key.before {
            if self.declarations[before].face != face {
                break;
            }
            at = before;
        }
        at
    }
}

impl<V: Held> DeclaredRows<V> {
    /// The value `face` holds on exactly `keyexpr`: the merge of its ids on it, `None` when it holds
    /// none.
    pub fn face_value(&self, face: FaceId, keyexpr: &str) -> Option<V> {
        let node = self.keys.find(keyexpr)?;
        core::iter::successors(self.first_on(face, node), |at| {
            self.declarations[*at].on_key.after
        })
        .map(|at| &self.declarations[at])
        .take_while(|held| held.face == face)
        .map(|held| held.value.clone())
        .reduce(Held::merge)
    }

    /// The value every face together holds on exactly `keyexpr`, `None` when none holds it.
    pub fn key_value(&self, keyexpr: &str) -> Option<V> {
        self.holders(keyexpr)?.value(None)
    }
}

impl<V: Clone> DeclaredRows<V> {
    /// How many declarations the store holds, counting each id of each face.
    pub fn declarations(&self) -> usize {
        self.declarations.len()
    }

    /// Whether any face declares exactly `keyexpr`: the resource question every route cache asks
    /// on a miss.
    pub fn names_key(&self, keyexpr: &str) -> bool {
        self.holders(keyexpr).is_some()
    }

    /// The declarations on exactly `keyexpr`; `None` when no face declares it.
    pub fn holders(&self, keyexpr: &str) -> Option<Holders<'_, V>> {
        let node = self.keys.heading(keyexpr, self.store)?;
        Some(Holders { store: self, node })
    }

    /// How many faces declare exactly `keyexpr`, however many ids each holds on it: a count the
    /// key keeps, where counting the faces whose ids name it is a scan of every face.
    pub fn faces_naming(&self, keyexpr: &str) -> usize {
        self.holders(keyexpr).map_or(0, |holders| {
            self.keys.count(holders.node, self.store) as usize
        })
    }

    /// How many declarations name exactly `keyexpr`, counting each id of each face.
    pub fn ids_naming(&self, keyexpr: &str) -> usize {
        self.holders(keyexpr)
            .map_or(0, |holders| holders.rows().count())
    }

    /// Whether `face` declares exactly `keyexpr` under any id.
    pub fn face_names(&self, face: FaceId, keyexpr: &str) -> bool {
        self.keys
            .find(keyexpr)
            .is_some_and(|node| self.first_on(face, node).is_some())
    }

    /// Declare `id` of `face` on `keyexpr` with `value`, returning that key as it is held, and the
    /// key `id` named before if it named one (the same key when the id is declared again).
    pub fn insert(
        &mut self,
        face: FaceId,
        id: u64,
        keyexpr: &str,
        value: V,
    ) -> (HeldKey, Option<HeldKey>) {
        let node = self.keys.make(keyexpr);
        let key = self.keys.key(node).clone();
        let Some(at) = self.place_of(face, id) else {
            self.add(face, id, node, value);
            return (key, None);
        };
        self.declarations.at_mut(at).value = value;
        let old = self.declarations[at].node;
        if old == node {
            return (key.clone(), Some(key));
        }
        let displaced = self.keys.key(old).clone();
        // The old key goes once the declaration stands on the new one, which may lie on its path.
        self.unlink_key(at);
        self.enter_key(at, node);
        self.keys.release(old);
        (key, Some(displaced))
    }

    /// A new declaration, in its face's list and its key's.
    fn add(&mut self, face: FaceId, id: u64, node: Place, value: V) {
        let after = self.by_face.get(&face).copied();
        let at = self.declarations.insert(Declaration {
            face,
            id,
            value,
            hash: self.hash_of(face, id),
            next_in_chain: None,
            node,
            on_key: Beside::default(),
            of_face: Beside {
                before: None,
                after,
            },
        });
        self.by_id.enter(&mut self.declarations, at);
        self.enter_key(at, node);
        if let Some(after) = after {
            self.declarations.at_mut(after).of_face.before = Some(at);
        }
        self.by_face.insert(face, at);
    }

    /// Put the declaration at `at`, which is on no key's list, on the list of the key of `node`:
    /// after its face's first there, or in front, one face more on the key. Its face's list does
    /// not say yet that it names that key.
    fn enter_key(&mut self, at: Place, node: Place) {
        let face = self.declarations[at].face;
        let first = self.keys.first(node, self.store);
        let (before, after) = match self.first_on(face, node) {
            Some(beside) => (Some(beside), self.declarations[beside].on_key.after),
            None => {
                let faces = self.keys.count(node, self.store) + 1;
                self.keys.head(node, self.store, Some(at), faces);
                (None, first)
            }
        };
        let held = self.declarations.at_mut(at);
        held.node = node;
        held.on_key = Beside { before, after };
        if let Some(before) = before {
            self.declarations.at_mut(before).on_key.after = Some(at);
        }
        if let Some(after) = after {
            self.declarations.at_mut(after).on_key.before = Some(at);
        }
    }

    /// Take the declaration at `at` off its key's list, for the caller to
    /// [`release`](KeyTree::release) the key's node.
    fn unlink_key(&mut self, at: Place) {
        let Declaration {
            face, node, on_key, ..
        } = self.declarations[at];
        let beside = |of: Option<Place>| of.is_some_and(|of| self.declarations[of].face == face);
        let last = !beside(on_key.before) && !beside(on_key.after);
        let faces = self.keys.count(node, self.store) - u32::from(last);
        let first = match on_key.before {
            Some(before) => {
                self.declarations.at_mut(before).on_key.after = on_key.after;
                self.keys.first(node, self.store)
            }
            None => on_key.after,
        };
        if let Some(after) = on_key.after {
            self.declarations.at_mut(after).on_key.before = on_key.before;
        }
        self.keys.head(node, self.store, first, faces);
    }

    /// What `face` holds on `keyexpr`, of an owner that keeps one declaration a face and key
    /// ([`set_only`](Self::set_only)).
    pub(crate) fn only(&self, face: FaceId, keyexpr: &str) -> Option<&V> {
        let node = self.keys.find(keyexpr)?;
        let at = self.place_of(face, node.number())?;
        Some(&self.declarations[at].value)
    }

    /// Say what `face` holds on `keyexpr`, in place of what it held there. Such a declaration has
    /// no id of its own: it goes under the number of its key's place, which is that key's while
    /// anything stands on it. An owner that calls this numbers none of its declarations.
    pub(crate) fn set_only(&mut self, face: FaceId, keyexpr: &str, value: V) {
        let node = self.keys.make(keyexpr);
        match self.place_of(face, node.number()) {
            Some(at) => self.declarations.at_mut(at).value = value,
            None => self.add(face, node.number(), node, value),
        }
    }

    /// Withdraw what `face` holds on `keyexpr` ([`set_only`](Self::set_only)), returning it.
    pub(crate) fn remove_only(&mut self, face: FaceId, keyexpr: &str) -> Option<V> {
        let id = self.keys.find(keyexpr)?.number();
        let value = self.declarations[self.place_of(face, id)?].value.clone();
        self.remove_id(face, id);
        Some(value)
    }

    /// Withdraw `id` of `face`, returning the key it named.
    pub fn remove_id(&mut self, face: FaceId, id: u64) -> Option<HeldKey> {
        // Looked up before anything is written, so that an id the face does not hold copies
        // nothing.
        let at = self.place_of(face, id)?;
        let key = self.keys.key(self.declarations[at].node).clone();
        self.unlink_key(at);
        self.keys.release(self.declarations[at].node);
        let Beside { before, after } = self.declarations[at].of_face;
        if let Some(after) = after {
            self.declarations.at_mut(after).of_face.before = before;
        }
        match (before, after) {
            (Some(before), _) => self.declarations.at_mut(before).of_face.after = after,
            (None, Some(after)) => {
                self.by_face.insert(face, after);
            }
            (None, None) => {
                self.by_face.remove(&face);
            }
        }
        self.by_id.leave(&mut self.declarations, at);
        self.declarations.remove(at);
        Some(key)
    }

    /// Withdraw every declaration of `face`, telling `gone` each distinct key it held, and say
    /// whether it held any.
    pub fn remove_face(&mut self, face: FaceId, mut gone: impl FnMut(&HeldKey)) -> bool {
        let Some(first) = self.by_face.remove(&face) else {
            return false;
        };
        let mut seen: LocalKeySet<Place> = LocalKeySet::default();
        let mut at = Some(first);
        while let Some(place) = at {
            let Declaration { node, of_face, .. } = self.declarations[place];
            at = of_face.after;
            if seen.insert(node) {
                gone(self.keys.key(node));
            }
            self.unlink_key(place);
            self.keys.release(node);
            self.by_id.leave(&mut self.declarations, place);
            self.declarations.remove(place);
        }
        true
    }

    /// The faces with a declaration that intersects `keyexpr`, in face order.
    pub fn faces_intersecting(&self, keyexpr: &str) -> Vec<FaceId> {
        let mut faces: Vec<FaceId> = self
            .keys_intersecting(keyexpr)
            .into_iter()
            .flat_map(|(_, holders)| holders.faces())
            .collect();
        faces.sort_unstable();
        faces.dedup();
        faces
    }

    /// Every key some face declares that intersects `keyexpr`, with its holders.
    ///
    /// The index finds the keys that may intersect and the intersection test the scan always used
    /// decides each, so the answer is the set a scan of every key gives.
    pub fn keys_intersecting(&self, keyexpr: &str) -> Vec<(&str, Holders<'_, V>)> {
        self.every_meeting(keyexpr)
            .filter(|(key, _)| keyexpr_intersects(key, keyexpr))
            .collect()
    }

    /// Every key the tree finds may intersect `keyexpr`, with its holders.
    fn every_meeting(&self, keyexpr: &str) -> impl Iterator<Item = (&str, Holders<'_, V>)> + '_ {
        self.keys
            .meeting(keyexpr, self.store, usize::MAX)
            .unwrap_or_default()
            .into_iter()
            .map(|node| (&**self.keys.key(node), Holders { store: self, node }))
    }

    /// Whether some face declares a key that intersects `keyexpr`.
    fn any_intersecting(&self, keyexpr: &str) -> bool {
        self.every_meeting(keyexpr)
            .any(|(key, _)| keyexpr_intersects(key, keyexpr))
    }

    /// Whether some declaration backs a reply for `keyexpr`: one that intersects it when the
    /// reply is `aggregate` (it stands for everything its keyexpr meets), else one on that very key,
    /// as a resource is one keyexpr and nothing else keeps it declared.
    pub fn backs(&self, keyexpr: &str, aggregate: bool) -> bool {
        if aggregate {
            self.any_intersecting(keyexpr)
        } else {
            self.names_key(keyexpr)
        }
    }

    /// The keys that back a reply for `keyexpr` ([`backs`](Self::backs)), with their holders.
    pub fn keys_backing(&self, keyexpr: &str, aggregate: bool) -> Vec<(&str, Holders<'_, V>)> {
        if aggregate {
            return self.keys_intersecting(keyexpr);
        }
        self.holders(keyexpr)
            .map(|holders| (&**self.keys.key(holders.node), holders))
            .into_iter()
            .collect()
    }

    /// Every key some face declares, with its holders: the answer to an unrestricted interest.
    pub fn every_key(&self) -> Vec<(&str, Holders<'_, V>)> {
        // Every key meets `**` on the tree, which is all the walk asks.
        self.every_meeting("**").collect()
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use super::*;

    fn rows() -> DeclaredRows<()> {
        DeclaredRows::new(RemoteKeyHasher::new(0xdec1_0001, 0xdec1_0002))
    }

    /// A declaration hashes under the keys of the router that holds it: the ids are the remote's to
    /// choose.
    #[test]
    fn a_declaration_hashes_under_the_routers_keys() {
        let held = rows();
        let other: DeclaredRows<()> =
            DeclaredRows::new(RemoteKeyHasher::new(0xdec1_0001, 0xdec1_0003));
        assert_ne!(held.hash_of(FaceId(1), 7), other.hash_of(FaceId(1), 7));
        assert_ne!(held.hash_of(FaceId(1), 7), held.hash_of(FaceId(2), 7));
    }

    /// Turned red by an id declared again that is held twice, or whose old key is not told, and by
    /// a withdrawal that names another key than the id's last.
    #[test]
    fn an_id_names_the_key_it_was_last_declared_on() {
        let mut held = rows();
        let (a, b) = (FaceId(1), FaceId(2));
        assert!(held.insert(a, 7, "demo/a", ()).1.is_none());
        assert!(held.insert(b, 7, "demo/a", ()).1.is_none());
        let (key, displaced) = held.insert(a, 7, "demo", ());
        assert_eq!((&*key, displaced.as_deref()), ("demo", Some("demo/a")));
        assert_eq!(held.declarations(), 2);
        assert_eq!(held.key_of(a, 7).map(|key| &**key), Some("demo"));
        assert_eq!(held.key_of(b, 7).map(|key| &**key), Some("demo/a"));
        assert!(!held.holds(a, 8));
        assert!(held.remove_id(a, 8).is_none());
        assert_eq!(held.remove_id(a, 7).as_deref(), Some("demo"));
        assert!(!held.names_key("demo"));
        assert_eq!(held.faces().collect::<Vec<_>>(), [b]);
    }

    /// Turned red by a declaration set again that is held twice, by one of another face's or
    /// another key's found for it, and by a key's number that names the declaration of a key
    /// that had it before.
    #[test]
    fn a_face_holds_one_declaration_on_a_key_when_set_by_key() {
        let mut held: DeclaredRows<u8> = DeclaredRows::new(RemoteKeyHasher::new(3, 5));
        let (a, b) = (FaceId(1), FaceId(2));
        held.set_only(a, "demo/a", 1);
        held.set_only(a, "demo", 2);
        held.set_only(b, "demo/a", 3);
        held.set_only(a, "demo/a", 4);
        assert_eq!(held.declarations(), 3);
        assert_eq!(held.only(a, "demo/a"), Some(&4));
        assert_eq!(held.only(a, "demo"), Some(&2));
        assert_eq!(held.only(b, "demo"), None);
        assert_eq!(held.remove_only(b, "demo"), None);
        assert_eq!(held.remove_only(b, "demo/a"), Some(3));
        assert_eq!(held.remove_only(a, "demo/a"), Some(4));
        assert_eq!(held.only(a, "demo/a"), None);
        held.set_only(a, "demo/b", 5);
        assert_eq!(held.only(a, "demo/a"), None);
        assert_eq!(held.only(a, "demo/b"), Some(&5));
        assert_eq!(held.of_face(a).count(), 2);
    }

    /// Turned red by a face going down that leaves a row of its own, takes one of another face's,
    /// or tells a key it held under two ids twice.
    #[test]
    fn a_face_going_down_tells_each_key_it_held_once() {
        let mut held = rows();
        let (gone, left) = (FaceId(1), FaceId(2));
        for (id, key) in ["demo/a", "demo/b", "demo/a"].into_iter().enumerate() {
            held.insert(gone, id as u64, key, ());
        }
        held.insert(left, 0, "demo/a", ());
        let mut told = Vec::new();
        assert!(held.remove_face(gone, |key| told.push(key.to_string())));
        told.sort_unstable();
        assert_eq!(told, ["demo/a", "demo/b"]);
        assert_eq!(held.declarations(), 1);
        assert_eq!(held.faces_naming("demo/a"), 1);
        assert!(!held.remove_face(gone, |_| panic!("the face holds nothing")));
    }
}
