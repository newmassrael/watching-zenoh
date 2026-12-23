// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declarations a node's client faces hold on one plane, indexed by key and changed only through
//! methods that say which key moved.
//!
//! One store serves the three planes a broker hat keeps for its clients: subscribers, queryables
//! and liveliness tokens. A declaration is a face's id naming a key, and a queryable also carries
//! the [`QueryableInfo`] it was declared with; the store holds that value beside the id, as `V`
//! ([`Held`]), so the planes differ only in `V`. The subscriber store is the client leg of a data
//! route (`linkstate_routes::client_route`), the queryable store the client leg of a query
//! route, and both are cached against it. Three things come with it that a plain
//! `Versioned<HashMap<..>>` did not give:
//!
//! - AN INDEX BY KEY. Every key some client declares is held in the tree of its chunks
//!   ([`KeyTree`]), so the keys a route or an interest's answer needs are found by walking the
//!   branches the asked keyexpr can meet, wildcards on either side included, instead of a scan of
//!   every declaration. What is declared on one exact key, by which faces, under which ids and with
//!   which values, is the list the key's node heads: the question every propagation asks of a key it
//!   moved.
//! - A CHANGE LOG. Every change records the key it declared or withdrew under the version it produced,
//!   so a cache that was fresh at an earlier version can ask which keys moved since and retire only the
//!   routes those keys intersect ([`changed_since`](ClientStore::changed_since)).
//! - NO UNRECORDED CHANGE. The declarations are not writable but through a method here, which records
//!   the key it moves. That is the property that let the cache read its freshness from the table instead of
//!   being told (`route_cache`), kept while the invalidation became incremental.
//!
//! The log is bounded. A reader that fell further behind than it reaches is told so
//! (`changed_since` answers `false`) and drops everything, which is the answer the unindexed store gave
//! to every change.
//!
//! A declaration is a row ([`crate::rows`]) in two lists, its key's and its face's, and is found by
//! its face and id through a hash table over the rows: it takes no block of its own, and names its
//! key by the key's node, whose text every declaration on the key shares. So the router's tables,
//! which hold the store, can be copied as a version and the copy written: a change copies the
//! leaves of the rows it writes and not the store (`docs/router-table-snapshots.md`, phase 6).

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::hash::BuildHasher;

use wz_session_core::keyexpr_match::keyexpr_intersects;
use wz_session_core::queryable_info::QueryableInfo;

use crate::face::FaceId;
use crate::hash::{LocalKeySet, RemoteKeyHasher};
use crate::key_tree::{HeldKey, KeyTree};
use crate::persistent_map::AssignedKeyMap;
use crate::rows::{Chained, Chains, Place, Rows};

/// How many changed keys the log keeps. A cache consulted by every message is never this far behind;
/// one that is drops its routes instead.
const LOG_CAPACITY: usize = 4096;

/// The entries of one chunk of the log ([`ChangeLog`]).
const LOG_CHUNK: usize = 64;

// An entry's slot is its number modulo the capacity, which stays right across the wrap of the
// numbers only for a power of two; and the chunks tile the ring.
const _: () = assert!(LOG_CAPACITY.is_power_of_two() && LOG_CAPACITY.is_multiple_of(LOG_CHUNK));

/// One logged change: the version it produced and the key it moved.
type LogEntry = (u64, HeldKey);

/// The keys changed, each under the version its change produced, by the order they were logged in:
/// the entries numbered from `first` up to before `next`, at most [`LOG_CAPACITY`] of them. A
/// change that drops a face logs several keys under one version, so the log is numbered by entry
/// and not by version.
///
/// A ring: entry `n` sits in slot `n % LOG_CAPACITY`, read and written by its number with nothing
/// hashed. The slots are in chunks of [`LOG_CHUNK`], each behind an `Arc`, and the chunks behind
/// one more, so that a version of the tables copies the log with one count and a write to a
/// shared log copies the chunk table and the one chunk it writes (`docs/router-table-snapshots.md`,
/// phase 6). A log no other version shares is written in place.
#[derive(Debug, Clone, Default)]
struct ChangeLog {
    /// The chunks, filled in order the first time round and overwritten after.
    chunks: Arc<Vec<Arc<Vec<LogEntry>>>>,
    /// The number of the oldest entry held.
    first: u64,
    /// The number the next entry is logged under.
    next: u64,
    /// The version of the newest change whose entry the log has dropped, or 0 while none has been.
    /// A reader that was fresh at this version or later is answered from the log; an earlier one is
    /// not.
    floor: u64,
}

impl ChangeLog {
    /// The chunk and the slot in it of entry `n`.
    fn slot_of(n: u64) -> (usize, usize) {
        let slot = (n % LOG_CAPACITY as u64) as usize;
        (slot / LOG_CHUNK, slot % LOG_CHUNK)
    }

    /// Entry `n`, which the log holds.
    fn entry(&self, n: u64) -> &LogEntry {
        let (chunk, slot) = Self::slot_of(n);
        &self.chunks[chunk][slot]
    }

    /// Log `keyexpr` under `version`, in the slot of the oldest entry once the log is full.
    fn push(&mut self, version: u64, keyexpr: HeldKey) {
        if self.next.wrapping_sub(self.first) == LOG_CAPACITY as u64 {
            self.floor = self.entry(self.first).0;
            self.first = self.first.wrapping_add(1);
        }
        let (chunk, slot) = Self::slot_of(self.next);
        let chunks = Arc::make_mut(&mut self.chunks);
        debug_assert!(chunk <= chunks.len(), "the chunks are filled in order");
        if chunk == chunks.len() {
            chunks.push(Arc::new(Vec::with_capacity(LOG_CHUNK)));
        }
        let slots = Arc::make_mut(&mut chunks[chunk]);
        debug_assert!(slot <= slots.len(), "a chunk is filled in order");
        if slot == slots.len() {
            slots.push((version, keyexpr));
        } else {
            slots[slot] = (version, keyexpr);
        }
        self.next = self.next.wrapping_add(1);
    }
}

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

/// The client faces' declarations on one plane: per face, by declaration id; and by key.
#[derive(Debug, Clone)]
pub struct ClientStore<V> {
    declarations: Rows<Declaration<V>>,
    /// The declarations by face and id.
    by_id: Chains,
    /// The first declaration of each face that holds one.
    by_face: AssignedKeyMap<FaceId, Place>,
    /// The keys some client declares, each heading its declarations and counting the faces they
    /// are of.
    keys: KeyTree,
    /// How many changes the store has seen; wraps.
    version: u64,
    /// The keys the changes moved ([`ChangeLog`]).
    log: ChangeLog,
}

/// The declarations on one key some client declares.
pub struct Holders<'s, V> {
    store: &'s ClientStore<V>,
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
        core::iter::successors(self.store.keys.first(self.node), |at| {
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

/// The client faces' subscribers.
pub type ClientSubStore = ClientStore<()>;

/// The client faces' queryables, each with the [`QueryableInfo`] it was declared with.
pub type ClientQablStore = ClientStore<QueryableInfo>;

/// The client faces' liveliness tokens. A client withdraws a token by its id alone (an
/// `UndeclareToken` carries no keyexpr on the wire), which the store resolves through the face's ids.
pub type ClientTokenStore = ClientStore<()>;

impl<V> ClientStore<V> {
    /// An empty store at version 0 of the router whose keys are `hasher`: the keys and the ids
    /// are the clients' to choose, so both are hashed under them.
    pub fn new(hasher: RemoteKeyHasher) -> Self {
        Self {
            declarations: Rows::new(),
            by_id: Chains::new(),
            by_face: AssignedKeyMap::default(),
            keys: KeyTree::new(hasher),
            version: 0,
            log: ChangeLog::default(),
        }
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

    /// The key of each declaration of `face`, a key it declares under two ids twice.
    pub fn keys_of(&self, face: FaceId) -> impl Iterator<Item = &HeldKey> + '_ {
        self.rows_of(face)
            .map(|at| self.keys.key(self.declarations[at].node))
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
        let mut on_key = self.keys.first(node);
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

impl<V: Held> ClientStore<V> {
    /// How many changes the store has seen. A route cached at one value is stale at another unless
    /// [`changed_since`](Self::changed_since) says the keys that moved did not touch it.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// How many declarations the store holds, counting each id of each face.
    pub fn declarations(&self) -> usize {
        self.declarations.len()
    }

    /// Whether any client declares exactly `keyexpr`: the resource question every route cache asks
    /// on a miss.
    pub fn names_key(&self, keyexpr: &str) -> bool {
        self.holders(keyexpr).is_some()
    }

    /// The declarations on exactly `keyexpr`; `None` when no client declares it.
    pub fn holders(&self, keyexpr: &str) -> Option<Holders<'_, V>> {
        let node = self.keys.heading(keyexpr)?;
        Some(Holders { store: self, node })
    }

    /// How many faces declare exactly `keyexpr`, however many ids each holds on it: a count the
    /// key keeps, where counting the faces whose ids name it is a scan of every face.
    pub fn faces_naming(&self, keyexpr: &str) -> usize {
        self.holders(keyexpr)
            .map_or(0, |holders| self.keys.count(holders.node) as usize)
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

    /// Declare `id` of `face` on `keyexpr` with `value`, returning the key `id` named before, if it
    /// named one (the same key when the id is declared again).
    pub fn insert(&mut self, face: FaceId, id: u64, keyexpr: &str, value: V) -> Option<HeldKey> {
        let node = self.keys.make(keyexpr);
        let key = self.keys.key(node).clone();
        let Some(at) = self.place_of(face, id) else {
            self.record(key);
            self.add(face, id, node, value);
            return None;
        };
        self.declarations.at_mut(at).value = value;
        let old = self.declarations[at].node;
        if old == node {
            self.record(key.clone());
            return Some(key);
        }
        let displaced = self.keys.key(old).clone();
        self.record(displaced.clone());
        self.record(key);
        // The old key goes once the declaration stands on the new one, which may lie on its path.
        self.unlink_key(at);
        self.enter_key(at, node);
        self.keys.release(old);
        Some(displaced)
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
        let first = self.keys.first(node);
        let (before, after) = match self.first_on(face, node) {
            Some(beside) => (Some(beside), self.declarations[beside].on_key.after),
            None => {
                self.keys.head(node, Some(at), self.keys.count(node) + 1);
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
        let faces =
            self.keys.count(node) - u32::from(!beside(on_key.before) && !beside(on_key.after));
        let first = match on_key.before {
            Some(before) => {
                self.declarations.at_mut(before).on_key.after = on_key.after;
                self.keys.first(node)
            }
            None => on_key.after,
        };
        if let Some(after) = on_key.after {
            self.declarations.at_mut(after).on_key.before = on_key.before;
        }
        self.keys.head(node, first, faces);
    }

    /// Withdraw `id` of `face`, returning the key it named.
    pub fn remove_id(&mut self, face: FaceId, id: u64) -> Option<HeldKey> {
        // Looked up before anything is written, so that an id the face does not hold copies
        // nothing.
        let at = self.place_of(face, id)?;
        let key = self.keys.key(self.declarations[at].node).clone();
        self.record(key.clone());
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

    /// Withdraw `id` of `face` and say whether `face` no longer declares the key `id` named, that is
    /// whether no other id of the face names it. `false` when `id` was not held.
    /// The router's broker hat withdraws a subscriber by id and asks this; the peer withdraws by id and
    /// asks which key it named ([`remove_id`](Self::remove_id)).
    pub fn remove_id_leaving_key(&mut self, face: FaceId, id: u64) -> bool {
        let Some(removed) = self.remove_id(face, id) else {
            return false;
        };
        !self.face_names(face, &removed)
    }

    /// Withdraw every declaration of `face`, saying whether it held any.
    pub fn remove_face(&mut self, face: FaceId) -> bool {
        let Some(first) = self.by_face.remove(&face) else {
            return false;
        };
        // One change for the whole face: the version moves once, and each distinct key it held is
        // logged under it.
        self.version = self.version.wrapping_add(1);
        let mut seen: LocalKeySet<Place> = LocalKeySet::default();
        let mut at = Some(first);
        while let Some(place) = at {
            let Declaration { node, of_face, .. } = self.declarations[place];
            at = of_face.after;
            if seen.insert(node) {
                self.log.push(self.version, self.keys.key(node).clone());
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

    /// Every key some client declares that intersects `keyexpr`, with its holders.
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
            .meeting(keyexpr, usize::MAX)
            .unwrap_or_default()
            .into_iter()
            .map(|node| (&**self.keys.key(node), Holders { store: self, node }))
    }

    /// Whether some client declares a key that intersects `keyexpr`.
    fn any_intersecting(&self, keyexpr: &str) -> bool {
        self.every_meeting(keyexpr)
            .any(|(key, _)| keyexpr_intersects(key, keyexpr))
    }

    /// Whether some client declaration backs a reply for `keyexpr`: one that intersects it when the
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

    /// Every key some client declares, with its holders: the answer to an unrestricted interest.
    pub fn every_key(&self) -> Vec<(&str, Holders<'_, V>)> {
        // Every key meets `**` on the tree, which is all the walk asks.
        self.every_meeting("**").collect()
    }

    /// Feed `visit` every key changed after `version`, and say whether that was all of them. `false`
    /// means the log no longer reaches back that far, and the caller must treat every key as changed.
    pub fn changed_since(&self, version: u64, mut visit: impl FnMut(&str)) -> bool {
        let behind = self.version.wrapping_sub(version);
        let reach = self.version.wrapping_sub(self.log.floor);
        if behind > reach {
            return false;
        }
        // Newest first, as far back as the reader is behind.
        let mut entry = self.log.next;
        while entry != self.log.first {
            entry = entry.wrapping_sub(1);
            let (at, keyexpr) = self.log.entry(entry);
            if self.version.wrapping_sub(*at) >= behind {
                break;
            }
            visit(keyexpr);
        }
        true
    }

    /// One change that moved `keyexpr`.
    fn record(&mut self, keyexpr: HeldKey) {
        self.version = self.version.wrapping_add(1);
        self.log.push(self.version, keyexpr);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(n: u64) -> FaceId {
        FaceId(n)
    }

    fn info(complete: bool, distance: u16) -> QueryableInfo {
        QueryableInfo { complete, distance }
    }

    /// The keys of a router of these tests.
    fn keys() -> RemoteKeyHasher {
        RemoteKeyHasher::new(0xc11e_0001, 0xc11e_0002)
    }

    /// A declaration hashes under the keys of the router that built the store: the ids are the
    /// client's to choose.
    #[test]
    fn a_declaration_hashes_under_the_routers_keys() {
        let store = ClientSubStore::new(keys());
        let other = ClientSubStore::new(RemoteKeyHasher::new(0xc11e_0001, 0xc11e_0003));
        assert_ne!(store.hash_of(face(1), 7), other.hash_of(face(1), 7));
        assert_ne!(store.hash_of(face(1), 7), store.hash_of(face(2), 7));
    }

    /// The scan the store replaces, as the reference its index must agree with.
    fn scanned<V: Held>(store: &ClientStore<V>, keyexpr: &str) -> Vec<FaceId> {
        let mut faces: Vec<FaceId> = store
            .faces()
            .filter(|f| {
                store
                    .keys_of(*f)
                    .any(|sub| keyexpr_intersects(sub, keyexpr))
            })
            .collect();
        faces.sort_unstable();
        faces
    }

    /// The keys a scan of every declaration finds intersecting `keyexpr`, in order.
    fn scanned_keys<V: Held>(store: &ClientStore<V>, keyexpr: &str) -> Vec<String> {
        let mut keys: Vec<String> = store
            .faces()
            .flat_map(|f| store.keys_of(f))
            .filter(|sub| keyexpr_intersects(sub, keyexpr))
            .map(|sub| sub.to_string())
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    fn indexed_keys<V: Held>(store: &ClientStore<V>, keyexpr: &str) -> Vec<String> {
        let mut keys: Vec<String> = store
            .keys_intersecting(keyexpr)
            .into_iter()
            .map(|(key, _)| key.to_owned())
            .collect();
        keys.sort_unstable();
        keys
    }

    /// The exact-key answers against a scan of every face's ids: how many faces name `keyexpr`, and
    /// which.
    fn assert_exact_answers<V: Held>(store: &ClientStore<V>, keyexpr: &str) {
        let naming: Vec<FaceId> = store
            .faces()
            .filter(|f| store.keys_of(*f).any(|sub| **sub == *keyexpr))
            .collect();
        assert_eq!(
            store.faces_naming(keyexpr),
            naming.len(),
            "count, {keyexpr}"
        );
        assert_eq!(store.names_key(keyexpr), !naming.is_empty(), "{keyexpr}");
        for n in 0..10 {
            assert_eq!(
                store.face_names(face(n), keyexpr),
                naming.contains(&face(n)),
                "face {n}, {keyexpr}"
            );
        }
    }

    /// Every answer by key against a scan, for `keyexpr` as a probe.
    fn assert_answers<V: Held>(store: &ClientStore<V>, keyexpr: &str) {
        assert_eq!(
            store.faces_intersecting(keyexpr),
            scanned(store, keyexpr),
            "faces, probe {keyexpr}"
        );
        let scanned = scanned_keys(store, keyexpr);
        assert_eq!(
            indexed_keys(store, keyexpr),
            scanned,
            "keys, probe {keyexpr}"
        );
        assert_eq!(
            store.backs(keyexpr, true),
            !scanned.is_empty(),
            "any, probe {keyexpr}"
        );
        assert_eq!(
            store.backs(keyexpr, false),
            store.names_key(keyexpr),
            "exact, probe {keyexpr}"
        );
        let mut backing: Vec<&str> = store
            .keys_backing(keyexpr, true)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        backing.sort_unstable();
        assert_eq!(backing, scanned, "aggregate backing, probe {keyexpr}");
        let exact: Vec<&str> = store
            .keys_backing(keyexpr, false)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        let expected: Vec<&str> = if store.names_key(keyexpr) {
            vec![keyexpr]
        } else {
            vec![]
        };
        assert_eq!(exact, expected, "exact backing, probe {keyexpr}");
        assert_exact_answers(store, keyexpr);
    }

    const PROBES: &[&str] = &[
        "demo/a",
        "demo/b",
        "demo/a/b",
        "demo/c/d/e",
        "other/a",
        "demo/*",
        "demo/**",
        "**",
        "demo/a/*",
        "other/**",
        "a//b",
        "demo/a/",
    ];

    #[test]
    fn the_index_finds_the_faces_the_scan_found() {
        let mut store = ClientSubStore::new(keys());
        store.insert(face(1), 1, "demo/a", ());
        store.insert(face(2), 1, "demo/b", ());
        store.insert(face(3), 1, "demo/*", ());
        store.insert(face(4), 1, "demo/**", ());
        store.insert(face(5), 1, "other/a", ());
        store.insert(face(5), 2, "demo/a", ());
        store.insert(face(6), 1, "demo/a/*", ());
        store.insert(face(7), 1, "**", ());
        store.insert(face(8), 1, "demo/c/d/e", ());
        for probe in PROBES {
            assert_answers(&store, probe);
        }
        // Withdraw some, displace one, drop a face: the index follows each.
        store.remove_id(face(5), 2);
        store.insert(face(2), 1, "demo/c/d/e", ());
        store.remove_face(face(3));
        store.remove_id(face(7), 1);
        for probe in PROBES {
            assert_answers(&store, probe);
        }
    }

    #[test]
    fn two_ids_of_one_face_on_one_key_keep_the_key_until_the_last_goes() {
        let mut store = ClientSubStore::new(keys());
        store.insert(face(1), 1, "demo/a", ());
        store.insert(face(1), 2, "demo/a", ());
        assert!(
            !store.remove_id_leaving_key(face(1), 1),
            "id 2 still names it"
        );
        assert!(store.names_key("demo/a"));
        assert!(store.remove_id_leaving_key(face(1), 2), "the last id left");
        assert!(!store.names_key("demo/a"));
        assert!(store.is_empty(), "the emptied face is dropped");
        assert!(
            !store.remove_id_leaving_key(face(1), 2),
            "an unknown id leaves nothing"
        );
    }

    #[test]
    fn declarations_count_each_id_of_each_face_and_move_only_when_one_comes_or_goes() {
        let mut store = ClientQablStore::new(keys());
        assert_eq!(store.declarations(), 0);
        store.insert(face(1), 1, "demo/q", info(false, 0));
        store.insert(face(1), 1, "demo/q", info(true, 0));
        assert_eq!(store.declarations(), 1, "an id declared again is held once");
        store.insert(face(1), 1, "demo/r", info(true, 0));
        assert_eq!(
            store.declarations(),
            1,
            "an id moved to another key is held once"
        );
        store.insert(face(1), 2, "demo/r", info(false, 0));
        store.insert(face(2), 1, "demo/r", info(false, 0));
        assert_eq!(
            store.declarations(),
            3,
            "two ids of one face and one of another"
        );
        assert!(store.remove_id(face(2), 9).is_none());
        assert!(store.remove_id(face(3), 1).is_none());
        assert_eq!(store.declarations(), 3, "an id no face holds drops nothing");
        assert!(store.remove_id(face(2), 1).is_some());
        assert_eq!(store.declarations(), 2);
        assert!(store.remove_face(face(1)));
        assert_eq!(
            store.declarations(),
            0,
            "the face took both its ids with it"
        );
        assert!(!store.remove_face(face(1)));
        assert_eq!(store.declarations(), 0);
    }

    #[test]
    fn an_id_declared_again_on_its_own_key_is_held_once() {
        let mut store = ClientQablStore::new(keys());
        store.insert(face(1), 1, "demo/q", info(false, 0));
        let displaced = store.insert(face(1), 1, "demo/q", info(true, 0));
        assert_eq!(displaced.as_deref(), Some("demo/q"));
        let holders = store.holders("demo/q").expect("still declared");
        assert_eq!(holders.declarations().count(), 1);
        assert_eq!(
            store.face_value(face(1), "demo/q"),
            Some(info(true, 0)),
            "the newer value replaced the older"
        );
        assert_eq!(
            store.keys_intersecting("demo/**").len(),
            1,
            "the key is indexed once, after the id left it and came back"
        );
        assert_eq!(store.remove_id(face(1), 1).as_deref(), Some("demo/q"));
        assert!(!store.names_key("demo/q"), "one withdrawal leaves nothing");
        assert!(
            store.keys_intersecting("demo/**").is_empty(),
            "and the index let go of the key"
        );
    }

    #[test]
    fn a_face_value_is_the_merge_of_its_ids_and_a_key_value_of_its_faces() {
        let mut store = ClientQablStore::new(keys());
        store.insert(face(1), 1, "demo/q", info(false, 3));
        store.insert(face(1), 2, "demo/q", info(true, 5));
        store.insert(face(2), 1, "demo/q", info(false, 1));
        store.insert(face(2), 2, "demo/r", info(true, 0));
        assert_eq!(store.face_value(face(1), "demo/q"), Some(info(true, 3)));
        assert_eq!(store.face_value(face(2), "demo/q"), Some(info(false, 1)));
        assert_eq!(store.face_value(face(3), "demo/q"), None);
        assert_eq!(store.key_value("demo/q"), Some(info(true, 1)));
        let holders = store.holders("demo/q").expect("declared");
        assert_eq!(holders.value(Some(face(1))), Some(info(false, 1)));
        assert_eq!(holders.value(Some(face(2))), Some(info(true, 3)));
        // The complete id leaves: the face's value falls back to what its other id declared.
        store.remove_id(face(1), 2);
        assert_eq!(store.face_value(face(1), "demo/q"), Some(info(false, 3)));
        // Moving an id to another key takes its value with it.
        store.insert(face(2), 1, "demo/r", info(false, 4));
        assert_eq!(store.face_value(face(2), "demo/q"), None);
        assert_eq!(store.face_value(face(2), "demo/r"), Some(info(true, 0)));
        assert_eq!(store.key_value("demo/q"), Some(info(false, 3)));
    }

    #[test]
    fn a_change_logs_the_key_it_moved_and_a_read_logs_nothing() {
        let mut store = ClientSubStore::new(keys());
        let v0 = store.version();
        store.insert(face(1), 1, "demo/a", ());
        let v1 = store.version();
        let _ = store.faces_intersecting("demo/a");
        let _ = store.names_key("demo/a");
        assert_eq!(store.version(), v1, "a read does not move the version");
        store.remove_id(face(1), 1);
        let mut since_v0 = Vec::new();
        assert!(store.changed_since(v0, |k| since_v0.push(k.to_owned())));
        assert_eq!(since_v0, ["demo/a", "demo/a"], "declared, then withdrawn");
        let mut since_v1 = Vec::new();
        assert!(store.changed_since(v1, |k| since_v1.push(k.to_owned())));
        assert_eq!(since_v1, ["demo/a"], "only the withdrawal is after v1");
        assert!(store.changed_since(store.version(), |_| panic!("nothing is after now")));
    }

    #[test]
    fn moving_an_id_logs_both_keys() {
        let mut store = ClientSubStore::new(keys());
        store.insert(face(1), 1, "demo/a", ());
        let before = store.version();
        store.insert(face(1), 1, "demo/b", ());
        let mut moved = Vec::new();
        assert!(store.changed_since(before, |k| moved.push(k.to_owned())));
        moved.sort();
        assert_eq!(moved, ["demo/a", "demo/b"]);
    }

    #[test]
    fn dropping_a_face_moves_the_version_once_and_logs_each_distinct_key() {
        let mut store = ClientSubStore::new(keys());
        store.insert(face(1), 1, "demo/a", ());
        store.insert(face(1), 2, "demo/a", ());
        store.insert(face(1), 3, "demo/b", ());
        let before = store.version();
        store.remove_face(face(1));
        assert_eq!(store.version(), before + 1);
        let mut moved = Vec::new();
        assert!(store.changed_since(before, |k| moved.push(k.to_owned())));
        moved.sort();
        assert_eq!(moved, ["demo/a", "demo/b"]);
        assert!(store.every_key().is_empty(), "the index let go of both");
    }

    #[test]
    fn a_reader_the_log_no_longer_reaches_is_told_so() {
        let mut store = ClientSubStore::new(keys());
        let start = store.version();
        for i in 0..(LOG_CAPACITY as u64 + 10) {
            store.insert(face(1), i, &format!("demo/{i}"), ());
        }
        assert!(
            !store.changed_since(start, |_| {}),
            "the first changes fell out of the log"
        );
        let recent = store.version() - 5;
        let mut n = 0;
        assert!(store.changed_since(recent, |_| n += 1));
        assert_eq!(n, 5, "a reader within reach is answered");
    }

    /// The ring keeps the last [`LOG_CAPACITY`] changes across several rounds of its slots, in
    /// order, and a copy of the store taken between rounds keeps the log it had.
    #[test]
    fn the_log_keeps_the_last_changes_across_its_rounds_and_a_copy_keeps_its_own() {
        let mut store = ClientSubStore::new(keys());
        let mut copy = None;
        let total = 3 * LOG_CAPACITY as u64 + 17;
        for i in 0..total {
            store.insert(face(1), 1, &format!("demo/{i}"), ());
            if i == LOG_CAPACITY as u64 + 5 {
                copy = Some((store.clone(), store.version()));
            }
        }
        // A move of an id logs the key it left and the key it took, so each insertion after the
        // first is two changes; the reader asks for the last ten.
        let mut moved = Vec::new();
        assert!(store.changed_since(store.version() - 10, |k| moved.push(k.to_owned())));
        let expected: Vec<String> = (total - 5..total)
            .rev()
            .flat_map(|i| [format!("demo/{i}"), format!("demo/{}", i - 1)])
            .collect();
        assert_eq!(moved, expected, "newest first, both keys of each move");
        let reach = store.version() - LOG_CAPACITY as u64;
        assert!(
            store.changed_since(reach, |_| {}),
            "the capacity is reached"
        );
        assert!(
            !store.changed_since(reach - 1, |_| {}),
            "one change past the capacity is not"
        );
        let (copy, at) = copy.expect("a copy was taken");
        let mut kept = Vec::new();
        assert!(copy.changed_since(at - 2, |k| kept.push(k.to_owned())));
        let i = LOG_CAPACITY as u64 + 5;
        assert_eq!(
            kept,
            [format!("demo/{i}"), format!("demo/{}", i - 1)],
            "the copy's log is as it was when it was taken"
        );
    }

    /// A key is held once: every face declaring it and the log point at the one copy.
    #[test]
    fn a_key_declared_by_two_faces_is_held_once() {
        let mut store = ClientSubStore::new(keys());
        store.insert(face(1), 1, "demo/a", ());
        store.insert(face(2), 7, "demo/a", ());
        let first = store.key_of(face(1), 1).expect("1");
        let second = store.key_of(face(2), 7).expect("7");
        assert!(
            core::ptr::eq(first, second),
            "the second face shares the key"
        );
        let logged = &store.log.entry(store.log.next - 1).1;
        assert_eq!(first.as_ptr(), logged.as_ptr(), "and so does the log");
    }

    /// An id moved to a key above or below the one it left keeps the key it moved to, whose node
    /// lies on the other's path. Turned red by the old key let go before the declaration stands on
    /// the new one.
    #[test]
    fn an_id_moves_between_a_key_and_its_prefix() {
        let mut store = ClientSubStore::new(keys());
        store.insert(face(1), 1, "demo/a/b", ());
        assert_eq!(
            store.insert(face(1), 1, "demo/a", ()).as_deref(),
            Some("demo/a/b")
        );
        assert_eq!(store.key_of(face(1), 1).map(|key| &**key), Some("demo/a"));
        assert!(!store.names_key("demo/a/b"));
        assert_eq!(
            store.insert(face(1), 1, "demo/a/b", ()).as_deref(),
            Some("demo/a")
        );
        assert!(store.names_key("demo/a/b") && !store.names_key("demo/a"));
    }

    /// Declarations made, made again, moved and withdrawn at random, by id and by face, against a
    /// plain map: every key's faces, ids and value, every face's keys, and a copy that keeps what it
    /// held. Turned red by a face counted twice on a key, a face's declarations on a key set apart,
    /// or a list cut by a removal.
    #[test]
    fn the_lists_answer_as_a_plain_map_does() {
        const KEYS: [&str; 6] = ["a", "a/b", "a/b/c", "a/*", "**", "d"];
        type Model = std::collections::BTreeMap<(u64, u64), (&'static str, QueryableInfo)>;
        fn check(store: &ClientQablStore, model: &Model) {
            assert_eq!(store.declarations(), model.len());
            assert_eq!(store.is_empty(), model.is_empty());
            for key in KEYS {
                let on_key: Vec<_> = model.iter().filter(|(_, held)| held.0 == key).collect();
                let mut faces: Vec<u64> = on_key.iter().map(|((face, _), _)| *face).collect();
                faces.dedup();
                assert_eq!(store.names_key(key), !on_key.is_empty(), "{key}");
                assert_eq!(store.ids_naming(key), on_key.len(), "{key}");
                assert_eq!(store.faces_naming(key), faces.len(), "{key}");
                let mut told: Vec<u64> = store
                    .holders(key)
                    .map(|holders| holders.faces().map(|face| face.0).collect())
                    .unwrap_or_default();
                told.sort_unstable();
                assert_eq!(told, faces, "each face once, {key}");
                for f in 0..5 {
                    let value = on_key
                        .iter()
                        .filter(|((of, _), _)| *of == f)
                        .map(|(_, held)| held.1)
                        .reduce(Held::merge);
                    assert_eq!(store.face_value(face(f), key), value, "face {f}, {key}");
                    assert_eq!(store.face_names(face(f), key), value.is_some());
                }
            }
            for ((f, id), held) in model {
                let key = store.key_of(face(*f), *id).map(|key| &**key);
                assert_eq!(key, Some(held.0));
            }
            for f in 0..5 {
                let held = model.keys().filter(|(of, _)| *of == f).count();
                assert_eq!(store.keys_of(face(f)).count(), held);
            }
        }
        let mut store = ClientQablStore::new(keys());
        let mut model = Model::new();
        let mut copy = None;
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut draw = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 8) % below
        };
        for step in 0..4_000 {
            let (f, id) = (draw(5), draw(6));
            match draw(16) {
                0 => {
                    let held = model.keys().any(|(of, _)| *of == f);
                    assert_eq!(store.remove_face(face(f)), held);
                    model.retain(|(of, _), _| *of != f);
                }
                1..=6 => {
                    let gone = store.remove_id(face(f), id);
                    let held = model.remove(&(f, id));
                    assert_eq!(gone.as_deref(), held.map(|held| held.0));
                }
                _ => {
                    let key = KEYS[draw(6) as usize];
                    let value = info(draw(2) == 0, draw(9) as u16);
                    let before = store.insert(face(f), id, key, value);
                    let held = model.insert((f, id), (key, value));
                    assert_eq!(before.as_deref(), held.map(|held| held.0));
                }
            }
            check(&store, &model);
            if step == 2_000 {
                copy = Some((store.clone(), model.clone()));
            }
        }
        let (kept, held) = copy.expect("taken");
        check(&kept, &held);
    }
}
