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
//! The tree is the router's one, which every table of declarations stands on, so a key is held once
//! whatever the planes and the regions that declare it. It is not the rows': a write is lent it, and
//! what reads a key reads the rows with it ([`DeclaredRows::on`]).
//!
//! The router's tables, which hold these, can be copied as a version and the copy written: a change
//! copies the leaves of the rows it writes and not the rows
//! (`docs/router-table-snapshots.md`, phase 6).

use alloc::vec::Vec;
use core::hash::BuildHasher;

use wz_session_core::keyexpr_match::keyexpr_intersects;
use wz_session_core::queryable_info::QueryableInfo;

use crate::face::FaceId;
use crate::hash::LocalKeySet;
#[cfg(feature = "router")]
use crate::key_tree::HashedKey;
use crate::key_tree::{AskedKey, KeyTree, Store, TreeKey};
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

/// A queryable's: complete if any is, at the distance of the nearest of those that make it so, as the
/// pin merges the queryables of one face (`zenoh/src/net/routing/hat/broker/queries.rs` @ `.reduce(merge_qabl_infos);`).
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
    /// Whose heads they are on the tree of the keys, each key counting the faces that declare it.
    store: Store,
}

/// The declarations with the tree they stand on, for reading.
pub struct Declared<'s, V> {
    rows: &'s DeclaredRows<V>,
    keys: &'s KeyTree,
}

impl<V> Clone for Declared<'_, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<V> Copy for Declared<'_, V> {}

/// The declarations on one key some face declares.
pub struct Holders<'s, V> {
    declared: Declared<'s, V>,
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
        let Declared { rows, keys } = self.declared;
        let first = keys.first(self.node, rows.store);
        let rows = &rows.declarations;
        core::iter::successors(first, |at| rows[*at].on_key.after).map(|at| &rows[at])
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
    /// No declaration, on the tree `keys`, whose hasher the ids are hashed under too: both are the
    /// faces' to choose.
    pub fn new(keys: &mut KeyTree) -> Self {
        Self {
            declarations: Rows::new(),
            by_id: Chains::new(),
            by_face: AssignedKeyMap::default(),
            store: keys.store(),
        }
    }

    /// These with `keys`, the tree they were made on, for reading.
    pub fn on<'s>(&'s self, keys: &'s KeyTree) -> Declared<'s, V> {
        Declared { rows: self, keys }
    }

    /// Whether no face declares anything.
    pub fn is_empty(&self) -> bool {
        self.declarations.is_empty()
    }

    /// The faces that declare something, in no stated order.
    pub fn faces(&self) -> impl Iterator<Item = FaceId> + '_ {
        self.by_face.keys().copied()
    }

    /// Whether `face` holds any declaration.
    pub fn declares(&self, face: FaceId) -> bool {
        self.by_face.contains_key(&face)
    }

    /// How many declarations the store holds, counting each id of each face.
    pub fn declarations(&self) -> usize {
        self.declarations.len()
    }
}

impl<'s, V> Declared<'s, V> {
    fn rows_of(self, face: FaceId) -> impl Iterator<Item = Place> + 's {
        let rows = self.rows;
        core::iter::successors(rows.by_face.get(&face).copied(), |at| {
            rows.declarations[*at].of_face.after
        })
    }

    /// The key and the value of each declaration of `face`, a key it declares under two ids twice.
    pub fn of_face(self, face: FaceId) -> impl Iterator<Item = (&'s TreeKey, &'s V)> + 's {
        self.ids_of(face).map(|(_, key, value)| (key, value))
    }

    /// Each declaration of `face`: its id, its key and its value.
    pub fn ids_of(self, face: FaceId) -> impl Iterator<Item = (u64, &'s TreeKey, &'s V)> + 's {
        self.rows_of(face).map(move |at| {
            let held = &self.rows.declarations[at];
            (held.id, self.keys.key(held.node), &held.value)
        })
    }

    /// The key of each declaration of `face`, a key it declares under two ids twice.
    pub fn keys_of(self, face: FaceId) -> impl Iterator<Item = &'s TreeKey> + 's {
        self.of_face(face).map(|(key, _)| key)
    }

    fn hash_of(self, face: FaceId, id: u64) -> u32 {
        self.keys.hasher().hash_one((face, id)) as u32
    }

    fn place_of(self, face: FaceId, id: u64) -> Option<Place> {
        self.rows
            .by_id
            .find(&self.rows.declarations, self.hash_of(face, id), |held| {
                held.face == face && held.id == id
            })
            .map(|(place, _)| place)
    }

    /// Whether `face` holds `id`.
    pub fn holds(self, face: FaceId, id: u64) -> bool {
        self.place_of(face, id).is_some()
    }

    /// The key `id` of `face` names.
    pub fn key_of(self, face: FaceId, id: u64) -> Option<&'s TreeKey> {
        let at = self.place_of(face, id)?;
        Some(self.keys.key(self.rows.declarations[at].node))
    }

    /// The key `id` of `face` names, with its hash.
    #[cfg(feature = "router")]
    pub(crate) fn hashed_key_of(self, face: FaceId, id: u64) -> Option<HashedKey<&'s str>> {
        let at = self.place_of(face, id)?;
        Some(self.keys.hashed_at(self.rows.declarations[at].node))
    }

    /// A declaration of `face` on the key of `node`, the first of them on the key. Looked for on
    /// the key and among the face's at once, so that neither a key of many faces nor a face of many
    /// keys is walked past the end of the other.
    fn first_on(self, face: FaceId, node: Place) -> Option<Place> {
        let mut on_key = self.keys.first(node, self.rows.store);
        let mut of_face = self.rows.by_face.get(&face).copied();
        while let (Some(here), Some(there)) = (on_key, of_face) {
            if self.rows.declarations[here].face == face {
                return Some(here);
            }
            if self.rows.declarations[there].node == node {
                return Some(self.first_beside(there));
            }
            on_key = self.rows.declarations[here].on_key.after;
            of_face = self.rows.declarations[there].of_face.after;
        }
        None
    }

    /// The first of the declarations that lie beside `at` on its key and are its face's.
    fn first_beside(self, mut at: Place) -> Place {
        let face = self.rows.declarations[at].face;
        while let Some(before) = self.rows.declarations[at].on_key.before {
            if self.rows.declarations[before].face != face {
                break;
            }
            at = before;
        }
        at
    }
}

impl<'s, V: Held> Declared<'s, V> {
    /// The value `face` holds on exactly `keyexpr`: the merge of its ids on it, `None` when it holds
    /// none.
    pub fn face_value(self, face: FaceId, keyexpr: &(impl AskedKey + ?Sized)) -> Option<V> {
        let node = self.keys.find(keyexpr)?;
        core::iter::successors(self.first_on(face, node), |at| {
            self.rows.declarations[*at].on_key.after
        })
        .map(|at| &self.rows.declarations[at])
        .take_while(|held| held.face == face)
        .map(|held| held.value.clone())
        .reduce(Held::merge)
    }

    /// The value every face together holds on exactly `keyexpr`, `None` when none holds it.
    pub fn key_value(self, keyexpr: &(impl AskedKey + ?Sized)) -> Option<V> {
        self.holders(keyexpr)?.value(None)
    }
}

impl<'s, V: Clone> Declared<'s, V> {
    /// Whether any face declares the key of `node`, a node of the tree: the resource question every
    /// route cache asks on a miss.
    #[cfg(feature = "router")]
    pub(crate) fn names_node(self, node: Place) -> bool {
        self.keys.first(node, self.rows.store).is_some()
    }

    /// Whether any face declares exactly `keyexpr`.
    pub fn names_key(self, keyexpr: &(impl AskedKey + ?Sized)) -> bool {
        self.holders(keyexpr).is_some()
    }

    /// The declarations on exactly `keyexpr`; `None` when no face declares it.
    pub fn holders(self, keyexpr: &(impl AskedKey + ?Sized)) -> Option<Holders<'s, V>> {
        if self.rows.is_empty() {
            return None;
        }
        let node = self.keys.heading(keyexpr, self.rows.store)?;
        Some(Holders {
            declared: self,
            node,
        })
    }

    /// How many faces declare exactly `keyexpr`, however many ids each holds on it: a count the
    /// key keeps, where counting the faces whose ids name it is a scan of every face.
    pub fn faces_naming(self, keyexpr: &(impl AskedKey + ?Sized)) -> usize {
        self.holders(keyexpr).map_or(0, |holders| {
            self.keys.count(holders.node, self.rows.store) as usize
        })
    }

    /// How many declarations name exactly `keyexpr`, counting each id of each face.
    pub fn ids_naming(self, keyexpr: &(impl AskedKey + ?Sized)) -> usize {
        self.holders(keyexpr)
            .map_or(0, |holders| holders.rows().count())
    }

    /// Whether `face` declares exactly `keyexpr` under any id.
    pub fn face_names(self, face: FaceId, keyexpr: &(impl AskedKey + ?Sized)) -> bool {
        self.keys
            .find(keyexpr)
            .is_some_and(|node| self.first_on(face, node).is_some())
    }

    /// What `face` holds on `keyexpr`, of an owner that keeps one declaration a face and key
    /// ([`set_only`](Self::set_only)).
    pub(crate) fn only(self, face: FaceId, keyexpr: &str) -> Option<&'s V> {
        let node = self.keys.find(keyexpr)?;
        let at = self.place_of(face, node.number())?;
        Some(&self.rows.declarations[at].value)
    }

    /// The faces with a declaration that intersects `keyexpr`, in face order.
    pub fn faces_intersecting(self, keyexpr: &str) -> Vec<FaceId> {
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
    pub fn keys_intersecting(self, keyexpr: &str) -> Vec<(&'s str, Holders<'s, V>)> {
        self.every_meeting(keyexpr)
            .filter(|(key, _)| keyexpr_intersects(key, keyexpr))
            .collect()
    }

    /// Every key the tree finds may intersect `keyexpr`, with its holders.
    fn every_meeting(self, keyexpr: &str) -> impl Iterator<Item = (&'s str, Holders<'s, V>)> + 's {
        let Self { rows, keys } = self;
        // The tree is walked for the other tables' keys too, and not at all for a table of none.
        let met = (!rows.is_empty())
            .then(|| keys.meeting(keyexpr, rows.store, usize::MAX))
            .flatten()
            .unwrap_or_default();
        met.into_iter().map(move |node| {
            let declared = self;
            (&**keys.key(node), Holders { declared, node })
        })
    }

    /// Whether a declaration of some face but `but` backs a reply for `keyexpr`: one that
    /// intersects it when the reply is `aggregate` (it stands for everything its keyexpr meets),
    /// else one on that very key, as a resource is one keyexpr and nothing else keeps it declared.
    /// The one left out is a face that is never told what it declares itself.
    pub fn backs(self, keyexpr: &str, aggregate: bool, but: Option<FaceId>) -> bool {
        let others = |holders: Holders<'s, V>| {
            but.is_none() || holders.faces().any(|face| Some(face) != but)
        };
        if aggregate {
            self.every_meeting(keyexpr)
                .any(|(key, holders)| keyexpr_intersects(key, keyexpr) && others(holders))
        } else {
            self.holders(keyexpr).is_some_and(others)
        }
    }

    /// The keys that back a reply for `keyexpr` ([`backs`](Self::backs)), with their holders.
    pub fn keys_backing(self, keyexpr: &str, aggregate: bool) -> Vec<(&'s str, Holders<'s, V>)> {
        if aggregate {
            return self.keys_intersecting(keyexpr);
        }
        self.holders(keyexpr)
            .map(|holders| (&**self.keys.key(holders.node), holders))
            .into_iter()
            .collect()
    }

    /// Every key some face declares, with its holders: the answer to an unrestricted interest.
    pub fn every_key(self) -> Vec<(&'s str, Holders<'s, V>)> {
        // Every key meets `**` on the tree, which is all the walk asks.
        self.every_meeting("**").collect()
    }
}

impl<V: Clone> DeclaredRows<V> {
    /// Declare, on the tree `keys` these were made on, `id` of `face` on `keyexpr` with `value`, returning that key as it is held, and the
    /// key `id` named before if it named one (the same key when the id is declared again).
    pub fn insert(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        id: u64,
        keyexpr: &(impl AskedKey + ?Sized),
        value: V,
    ) -> (TreeKey, Option<TreeKey>) {
        let node = keys.make(keyexpr);
        let key = keys.key(node).clone();
        let Some(at) = self.on(keys).place_of(face, id) else {
            self.add(keys, face, id, node, value);
            return (key, None);
        };
        self.declarations.at_mut(at).value = value;
        let old = self.declarations[at].node;
        if old == node {
            return (key.clone(), Some(key));
        }
        let displaced = keys.key(old).clone();
        // The old key goes once the declaration stands on the new one, which may lie on its path.
        self.unlink_key(keys, at);
        self.enter_key(keys, at, node);
        keys.release(old);
        (key, Some(displaced))
    }

    /// A new declaration, in its face's list and its key's.
    fn add(&mut self, keys: &mut KeyTree, face: FaceId, id: u64, node: Place, value: V) {
        let after = self.by_face.get(&face).copied();
        let at = self.declarations.insert(Declaration {
            face,
            id,
            value,
            hash: self.on(keys).hash_of(face, id),
            next_in_chain: None,
            node,
            on_key: Beside::default(),
            of_face: Beside {
                before: None,
                after,
            },
        });
        self.by_id.enter(&mut self.declarations, at);
        self.enter_key(keys, at, node);
        if let Some(after) = after {
            self.declarations.at_mut(after).of_face.before = Some(at);
        }
        self.by_face.insert(face, at);
    }

    /// Put the declaration at `at`, which is on no key's list, on the list of the key of `node`:
    /// after its face's first there, or in front, one face more on the key. Its face's list does
    /// not say yet that it names that key.
    fn enter_key(&mut self, keys: &mut KeyTree, at: Place, node: Place) {
        let face = self.declarations[at].face;
        let first = keys.first(node, self.store);
        let (before, after) = match self.on(keys).first_on(face, node) {
            Some(beside) => (Some(beside), self.declarations[beside].on_key.after),
            None => {
                let faces = keys.count(node, self.store) + 1;
                keys.head(node, self.store, Some(at), faces);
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
    /// [`release`](KeyTree::release) the key's node, and say whether it was its face's last there.
    fn unlink_key(&mut self, keys: &mut KeyTree, at: Place) -> bool {
        let Declaration {
            face, node, on_key, ..
        } = self.declarations[at];
        let beside = |of: Option<Place>| of.is_some_and(|of| self.declarations[of].face == face);
        let last = !beside(on_key.before) && !beside(on_key.after);
        let faces = keys.count(node, self.store) - u32::from(last);
        let first = match on_key.before {
            Some(before) => {
                self.declarations.at_mut(before).on_key.after = on_key.after;
                keys.first(node, self.store)
            }
            None => on_key.after,
        };
        if let Some(after) = on_key.after {
            self.declarations.at_mut(after).on_key.before = on_key.before;
        }
        keys.head(node, self.store, first, faces);
        last
    }

    /// Say what `face` holds on `keyexpr`, in place of what it held there. Such a declaration has
    /// no id of its own: it goes under the number of its key's place, which is that key's while
    /// anything stands on it. An owner that calls this numbers none of its declarations.
    pub(crate) fn set_only(&mut self, keys: &mut KeyTree, face: FaceId, keyexpr: &str, value: V) {
        let node = keys.make(keyexpr);
        match self.on(keys).place_of(face, node.number()) {
            Some(at) => self.declarations.at_mut(at).value = value,
            None => self.add(keys, face, node.number(), node, value),
        }
    }

    /// Withdraw what `face` holds on `keyexpr` ([`set_only`](Self::set_only)), returning it.
    pub(crate) fn remove_only(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        keyexpr: &str,
    ) -> Option<V> {
        let id = keys.find(keyexpr)?.number();
        let value = self.declarations[self.on(keys).place_of(face, id)?]
            .value
            .clone();
        self.remove_id(keys, face, id);
        Some(value)
    }

    /// Withdraw `id` of `face`, returning the key it named.
    pub fn remove_id(&mut self, keys: &mut KeyTree, face: FaceId, id: u64) -> Option<TreeKey> {
        self.remove(keys, face, id).map(|(key, _)| key)
    }

    /// [`Self::remove_id`], and whether no other id of `face` names the key.
    pub(crate) fn remove(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        id: u64,
    ) -> Option<(TreeKey, bool)> {
        // Looked up before anything is written, so that an id the face does not hold copies
        // nothing.
        let at = self.on(keys).place_of(face, id)?;
        let key = keys.key(self.declarations[at].node).clone();
        let last = self.unlink_key(keys, at);
        keys.release(self.declarations[at].node);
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
        Some((key, last))
    }

    /// Withdraw every declaration of `face`, telling `gone` each distinct key it held, and say
    /// whether it held any.
    pub fn remove_face(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        mut gone: impl FnMut(&TreeKey),
    ) -> bool {
        let Some(first) = self.by_face.remove(&face) else {
            return false;
        };
        let mut seen: LocalKeySet<Place> = LocalKeySet::default();
        let mut at = Some(first);
        while let Some(place) = at {
            let Declaration { node, of_face, .. } = self.declarations[place];
            at = of_face.after;
            if seen.insert(node) {
                gone(keys.key(node));
            }
            self.unlink_key(keys, place);
            keys.release(node);
            self.by_id.leave(&mut self.declarations, place);
            self.declarations.remove(place);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use super::*;
    use crate::hash::RemoteKeyHasher;

    fn tree() -> KeyTree {
        KeyTree::new(RemoteKeyHasher::new(0xdec1_0001, 0xdec1_0002))
    }

    /// A declaration hashes under the keys of the router that holds it: the ids are the remote's to
    /// choose.
    #[test]
    fn a_declaration_hashes_under_the_routers_keys() {
        let mut keys = tree();
        let held: DeclaredRows<()> = DeclaredRows::new(&mut keys);
        let other = KeyTree::new(RemoteKeyHasher::new(0xdec1_0001, 0xdec1_0003));
        let hash = held.on(&keys).hash_of(FaceId(1), 7);
        assert_ne!(hash, held.on(&other).hash_of(FaceId(1), 7));
        assert_ne!(hash, held.on(&keys).hash_of(FaceId(2), 7));
    }

    /// Turned red by an id declared again that is held twice, or whose old key is not told, and by
    /// a withdrawal that names another key than the id's last.
    #[test]
    fn an_id_names_the_key_it_was_last_declared_on() {
        let mut keys = tree();
        let mut held = DeclaredRows::new(&mut keys);
        let (a, b) = (FaceId(1), FaceId(2));
        assert!(held.insert(&mut keys, a, 7, "demo/a", ()).1.is_none());
        assert!(held.insert(&mut keys, b, 7, "demo/a", ()).1.is_none());
        let (key, displaced) = held.insert(&mut keys, a, 7, "demo", ());
        assert_eq!((&*key, displaced.as_deref()), ("demo", Some("demo/a")));
        assert_eq!(held.declarations(), 2);
        assert_eq!(held.on(&keys).key_of(a, 7).map(|key| &**key), Some("demo"));
        assert_eq!(
            held.on(&keys).key_of(b, 7).map(|key| &**key),
            Some("demo/a")
        );
        assert!(!held.on(&keys).holds(a, 8));
        assert!(held.remove_id(&mut keys, a, 8).is_none());
        assert_eq!(held.remove_id(&mut keys, a, 7).as_deref(), Some("demo"));
        assert!(!held.on(&keys).names_key("demo"));
        assert_eq!(held.faces().collect::<Vec<_>>(), [b]);
    }

    /// Turned red by a declaration set again that is held twice, by one of another face's or
    /// another key's found for it, and by a key's number that names the declaration of a key
    /// that had it before.
    #[test]
    fn a_face_holds_one_declaration_on_a_key_when_set_by_key() {
        let mut keys = tree();
        let mut held: DeclaredRows<u8> = DeclaredRows::new(&mut keys);
        let (a, b) = (FaceId(1), FaceId(2));
        held.set_only(&mut keys, a, "demo/a", 1);
        held.set_only(&mut keys, a, "demo", 2);
        held.set_only(&mut keys, b, "demo/a", 3);
        held.set_only(&mut keys, a, "demo/a", 4);
        assert_eq!(held.declarations(), 3);
        assert_eq!(held.on(&keys).only(a, "demo/a"), Some(&4));
        assert_eq!(held.on(&keys).only(a, "demo"), Some(&2));
        assert_eq!(held.on(&keys).only(b, "demo"), None);
        assert_eq!(held.remove_only(&mut keys, b, "demo"), None);
        assert_eq!(held.remove_only(&mut keys, b, "demo/a"), Some(3));
        assert_eq!(held.remove_only(&mut keys, a, "demo/a"), Some(4));
        assert_eq!(held.on(&keys).only(a, "demo/a"), None);
        held.set_only(&mut keys, a, "demo/b", 5);
        assert_eq!(held.on(&keys).only(a, "demo/a"), None);
        assert_eq!(held.on(&keys).only(a, "demo/b"), Some(&5));
        assert_eq!(held.on(&keys).of_face(a).count(), 2);
    }

    /// Turned red by a face going down that leaves a row of its own, takes one of another face's,
    /// or tells a key it held under two ids twice.
    #[test]
    fn a_face_going_down_tells_each_key_it_held_once() {
        let mut keys = tree();
        let mut held = DeclaredRows::new(&mut keys);
        let (gone, left) = (FaceId(1), FaceId(2));
        for (id, key) in ["demo/a", "demo/b", "demo/a"].into_iter().enumerate() {
            held.insert(&mut keys, gone, id as u64, key, ());
        }
        held.insert(&mut keys, left, 0, "demo/a", ());
        let mut told = Vec::new();
        assert!(held.remove_face(&mut keys, gone, |key| told.push(key.to_string())));
        told.sort_unstable();
        assert_eq!(told, ["demo/a", "demo/b"]);
        assert_eq!(held.declarations(), 1);
        assert_eq!(held.on(&keys).faces_naming("demo/a"), 1);
        assert!(!held.remove_face(&mut keys, gone, |_| panic!("the face holds nothing")));
    }

    /// Two tables on one tree hold a key once and answer each for its own: a key one of them lets go
    /// of stays the other's. Turned red by a table that reads or counts the other's declarations, or
    /// that takes the key with it.
    #[test]
    fn tables_on_one_tree_share_a_key_and_no_declaration() {
        let mut keys = tree();
        let mut asked: DeclaredRows<()> = DeclaredRows::new(&mut keys);
        let mut held: DeclaredRows<u8> = DeclaredRows::new(&mut keys);
        let face = FaceId(1);
        assert!(asked.on(&keys).every_key().is_empty());
        held.insert(&mut keys, face, 7, "demo/a", 3);
        assert!(!asked.on(&keys).names_key("demo/a"));
        let (key, _) = asked.insert(&mut keys, face, 7, "demo/a", ());
        asked.insert(&mut keys, FaceId(2), 7, "demo/b", ());
        let theirs = held.on(&keys).key_of(face, 7).expect("declared");
        assert_eq!(key.as_ptr(), theirs.as_ptr(), "one text");
        assert_eq!(asked.on(&keys).faces_intersecting("demo/*").len(), 2);
        assert_eq!(held.on(&keys).faces_intersecting("demo/*"), [face]);
        assert_eq!(held.on(&keys).keys_intersecting("demo/*").len(), 1);
        assert_eq!(
            asked.remove_id(&mut keys, face, 7).as_deref(),
            Some("demo/a")
        );
        assert!(held.on(&keys).names_key("demo/a"));
        assert!(!asked.on(&keys).names_key("demo/a"));
        assert!(asked.remove_face(&mut keys, FaceId(2), |_| ()));
        assert_eq!(
            held.remove_id(&mut keys, face, 7).as_deref(),
            Some("demo/a")
        );
        assert!(keys.is_empty());
    }
}
