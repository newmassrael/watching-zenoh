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
//! - AN INDEX BY KEY. The declarations are [`DeclaredRows`], which finds them by face, by id and by
//!   key, and the keys a route or an interest's answer needs without a scan of every declaration.
//! - A CHANGE LOG. Every change records the key it declared or withdrew under the version it produced,
//!   so a cache that was fresh at an earlier version can ask which keys moved since and retire only the
//!   routes those keys intersect ([`changed_since`](ClientStore::changed_since)).
//! - NO UNRECORDED CHANGE. The rows are read through `Deref` and there is no `DerefMut`, so a change
//!   that did not go through a method here, and so did not record its key, does not compile. That is
//!   the property that let the cache read its freshness from the table instead of being told
//!   (`route_cache`), kept while the invalidation became incremental.
//!
//! The log is bounded. A reader that fell further behind than it reaches is told so
//! (`changed_since` answers `false`) and drops everything, which is the answer the unindexed store gave
//! to every change.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ops::Deref;

use wz_session_core::queryable_info::QueryableInfo;

use crate::declared_rows::DeclaredRows;
pub use crate::declared_rows::{Held, Holders};
use crate::face::FaceId;
use crate::key_tree::{AskedKey, KeyTree, TreeKey};

/// How many changed keys the log keeps. A cache consulted by every message is never this far behind;
/// one that is drops its routes instead.
pub(crate) const LOG_CAPACITY: usize = 4096;

/// The entries of one chunk of the log ([`ChangeLog`]).
const LOG_CHUNK: usize = 64;

// An entry's slot is its number modulo the capacity, which stays right across the wrap of the
// numbers only for a power of two; and the chunks tile the ring.
const _: () = assert!(LOG_CAPACITY.is_power_of_two() && LOG_CAPACITY.is_multiple_of(LOG_CHUNK));

/// One logged change: the version it produced and the key it moved.
type LogEntry = (u64, TreeKey);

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
    fn push(&mut self, version: u64, keyexpr: TreeKey) {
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

/// The client faces' declarations on one plane: per face, by declaration id; and by key.
#[derive(Debug, Clone)]
pub struct ClientStore<V> {
    rows: DeclaredRows<V>,
    /// How many changes the store has seen; wraps.
    version: u64,
    /// The keys the changes moved ([`ChangeLog`]).
    log: ChangeLog,
}

/// The client faces' subscribers.
pub type ClientSubStore = ClientStore<()>;

/// The client faces' queryables, each with the [`QueryableInfo`] it was declared with.
pub type ClientQablStore = ClientStore<QueryableInfo>;

/// The client faces' liveliness tokens. A client withdraws a token by its id alone (an
/// `UndeclareToken` carries no keyexpr on the wire), which the store resolves through the face's ids.
pub type ClientTokenStore = ClientStore<()>;

impl<V> Deref for ClientStore<V> {
    type Target = DeclaredRows<V>;

    fn deref(&self) -> &DeclaredRows<V> {
        &self.rows
    }
}

impl<V> ClientStore<V> {
    /// An empty store at version 0, on the router's tree `keys`.
    pub fn new(keys: &mut KeyTree) -> Self {
        Self {
            rows: DeclaredRows::new(keys),
            version: 0,
            log: ChangeLog::default(),
        }
    }
}

impl<V: Held> ClientStore<V> {
    /// How many changes the store has seen. A route cached at one value is stale at another unless
    /// [`changed_since`](Self::changed_since) says the keys that moved did not touch it.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Declare, on the tree `keys` the store was made on, `id` of `face` on `keyexpr` with
    /// `value`, returning the key `id` named before, if it
    /// named one (the same key when the id is declared again).
    pub fn insert(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        id: u64,
        keyexpr: &(impl AskedKey + ?Sized),
        value: V,
    ) -> Option<TreeKey> {
        let (key, displaced) = self.rows.insert(keys, face, id, keyexpr, value);
        if let Some(old) = displaced.as_ref().filter(|old| ***old != *key) {
            self.record(old.clone());
        }
        self.record(key);
        displaced
    }

    /// Withdraw `id` of `face`, returning the key it named.
    pub fn remove_id(&mut self, keys: &mut KeyTree, face: FaceId, id: u64) -> Option<TreeKey> {
        self.remove(keys, face, id).map(|(removed, _)| removed)
    }

    fn remove(&mut self, keys: &mut KeyTree, face: FaceId, id: u64) -> Option<(TreeKey, bool)> {
        let removed = self.rows.remove(keys, face, id)?;
        self.record(removed.0.clone());
        Some(removed)
    }

    /// Withdraw `id` of `face` and say whether `face` no longer declares the key `id` named, that is
    /// whether no other id of the face names it. `false` when `id` was not held.
    /// The router's broker hat withdraws a subscriber by id and asks this; the peer withdraws by id and
    /// asks which key it named ([`remove_id`](Self::remove_id)).
    pub fn remove_id_leaving_key(&mut self, keys: &mut KeyTree, face: FaceId, id: u64) -> bool {
        self.remove(keys, face, id).is_some_and(|(_, last)| last)
    }

    /// Withdraw every declaration of `face`, saying whether it held any.
    pub fn remove_face(&mut self, keys: &mut KeyTree, face: FaceId) -> bool {
        // One change for the whole face: the version moves once, and each distinct key it held is
        // logged under it.
        let changed = self.version.wrapping_add(1);
        let log = &mut self.log;
        let held = self
            .rows
            .remove_face(keys, face, |key| log.push(changed, key.clone()));
        if held {
            self.version = changed;
        }
        held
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
    fn record(&mut self, keyexpr: TreeKey) {
        self.version = self.version.wrapping_add(1);
        self.log.push(self.version, keyexpr);
    }
}

#[cfg(test)]
mod tests {
    use wz_session_core::keyexpr_match::keyexpr_intersects;

    use super::*;
    use crate::hash::RemoteKeyHasher;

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

    /// The scan the store replaces, as the reference its index must agree with.
    fn scanned<V: Held>(store: &ClientStore<V>, tree: &KeyTree, keyexpr: &str) -> Vec<FaceId> {
        let mut faces: Vec<FaceId> = store
            .faces()
            .filter(|f| {
                store
                    .on(tree)
                    .keys_of(*f)
                    .any(|sub| keyexpr_intersects(sub, keyexpr))
            })
            .collect();
        faces.sort_unstable();
        faces
    }

    /// The keys a scan of every declaration finds intersecting `keyexpr`, in order.
    fn scanned_keys<V: Held>(store: &ClientStore<V>, tree: &KeyTree, keyexpr: &str) -> Vec<String> {
        let mut keys: Vec<String> = store
            .faces()
            .flat_map(|f| store.on(tree).keys_of(f))
            .filter(|sub| keyexpr_intersects(sub, keyexpr))
            .map(|sub| sub.to_string())
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    fn indexed_keys<V: Held>(store: &ClientStore<V>, tree: &KeyTree, keyexpr: &str) -> Vec<String> {
        let mut keys: Vec<String> = store
            .on(tree)
            .keys_intersecting(keyexpr)
            .into_iter()
            .map(|(key, _)| key.to_owned())
            .collect();
        keys.sort_unstable();
        keys
    }

    /// The exact-key answers against a scan of every face's ids: how many faces name `keyexpr`, and
    /// which.
    fn assert_exact_answers<V: Held>(store: &ClientStore<V>, tree: &KeyTree, keyexpr: &str) {
        let naming: Vec<FaceId> = store
            .faces()
            .filter(|f| store.on(tree).keys_of(*f).any(|sub| **sub == *keyexpr))
            .collect();
        assert_eq!(
            store.on(tree).faces_naming(keyexpr),
            naming.len(),
            "count, {keyexpr}"
        );
        assert_eq!(
            store.on(tree).names_key(keyexpr),
            !naming.is_empty(),
            "{keyexpr}"
        );
        for n in 0..10 {
            assert_eq!(
                store.on(tree).face_names(face(n), keyexpr),
                naming.contains(&face(n)),
                "face {n}, {keyexpr}"
            );
        }
    }

    /// Every answer by key against a scan, for `keyexpr` as a probe.
    fn assert_answers<V: Held>(store: &ClientStore<V>, tree: &KeyTree, keyexpr: &str) {
        assert_eq!(
            store.on(tree).faces_intersecting(keyexpr),
            scanned(store, tree, keyexpr),
            "faces, probe {keyexpr}"
        );
        let scanned = scanned_keys(store, tree, keyexpr);
        assert_eq!(
            indexed_keys(store, tree, keyexpr),
            scanned,
            "keys, probe {keyexpr}"
        );
        assert_eq!(
            store.on(tree).backs(keyexpr, true, None),
            !scanned.is_empty(),
            "any, probe {keyexpr}"
        );
        for face in store.faces() {
            let met = store.on(tree).keys_intersecting(keyexpr);
            let others = |key: &str| {
                let mut held = met.iter().filter(|(named, _)| *named == key);
                held.any(|(_, holders)| holders.faces().any(|holder| holder != face))
            };
            assert_eq!(
                store.on(tree).backs(keyexpr, true, Some(face)),
                scanned.iter().any(|key| others(key)),
                "any but {face:?}, probe {keyexpr}"
            );
            assert_eq!(
                store.on(tree).backs(keyexpr, false, Some(face)),
                others(keyexpr),
                "exact but {face:?}, probe {keyexpr}"
            );
        }
        assert_eq!(
            store.on(tree).backs(keyexpr, false, None),
            store.on(tree).names_key(keyexpr),
            "exact, probe {keyexpr}"
        );
        let mut backing: Vec<&str> = store
            .on(tree)
            .keys_backing(keyexpr, true)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        backing.sort_unstable();
        assert_eq!(backing, scanned, "aggregate backing, probe {keyexpr}");
        let exact: Vec<&str> = store
            .on(tree)
            .keys_backing(keyexpr, false)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        let expected: Vec<&str> = if store.on(tree).names_key(keyexpr) {
            vec![keyexpr]
        } else {
            vec![]
        };
        assert_eq!(exact, expected, "exact backing, probe {keyexpr}");
        assert_exact_answers(store, tree, keyexpr);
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
        let mut keys = KeyTree::new(keys());
        let mut store = ClientSubStore::new(&mut keys);
        store.insert(&mut keys, face(1), 1, "demo/a", ());
        store.insert(&mut keys, face(2), 1, "demo/b", ());
        store.insert(&mut keys, face(3), 1, "demo/*", ());
        store.insert(&mut keys, face(4), 1, "demo/**", ());
        store.insert(&mut keys, face(5), 1, "other/a", ());
        store.insert(&mut keys, face(5), 2, "demo/a", ());
        store.insert(&mut keys, face(6), 1, "demo/a/*", ());
        store.insert(&mut keys, face(7), 1, "**", ());
        store.insert(&mut keys, face(8), 1, "demo/c/d/e", ());
        for probe in PROBES {
            assert_answers(&store, &keys, probe);
        }
        // Withdraw some, displace one, drop a face: the index follows each.
        store.remove_id(&mut keys, face(5), 2);
        store.insert(&mut keys, face(2), 1, "demo/c/d/e", ());
        store.remove_face(&mut keys, face(3));
        store.remove_id(&mut keys, face(7), 1);
        for probe in PROBES {
            assert_answers(&store, &keys, probe);
        }
    }

    #[test]
    fn two_ids_of_one_face_on_one_key_keep_the_key_until_the_last_goes() {
        let mut keys = KeyTree::new(keys());
        let mut store = ClientSubStore::new(&mut keys);
        store.insert(&mut keys, face(1), 1, "demo/a", ());
        store.insert(&mut keys, face(1), 2, "demo/a", ());
        assert!(
            !store.remove_id_leaving_key(&mut keys, face(1), 1),
            "id 2 still names it"
        );
        assert!(store.on(&keys).names_key("demo/a"));
        assert!(
            store.remove_id_leaving_key(&mut keys, face(1), 2),
            "the last id left"
        );
        assert!(!store.on(&keys).names_key("demo/a"));
        assert!(store.is_empty(), "the emptied face is dropped");
        assert!(
            !store.remove_id_leaving_key(&mut keys, face(1), 2),
            "an unknown id leaves nothing"
        );
    }

    #[test]
    fn declarations_count_each_id_of_each_face_and_move_only_when_one_comes_or_goes() {
        let mut keys = KeyTree::new(keys());
        let mut store = ClientQablStore::new(&mut keys);
        assert_eq!(store.declarations(), 0);
        store.insert(&mut keys, face(1), 1, "demo/q", info(false, 0));
        store.insert(&mut keys, face(1), 1, "demo/q", info(true, 0));
        assert_eq!(store.declarations(), 1, "an id declared again is held once");
        store.insert(&mut keys, face(1), 1, "demo/r", info(true, 0));
        assert_eq!(
            store.declarations(),
            1,
            "an id moved to another key is held once"
        );
        store.insert(&mut keys, face(1), 2, "demo/r", info(false, 0));
        store.insert(&mut keys, face(2), 1, "demo/r", info(false, 0));
        assert_eq!(
            store.declarations(),
            3,
            "two ids of one face and one of another"
        );
        assert!(store.remove_id(&mut keys, face(2), 9).is_none());
        assert!(store.remove_id(&mut keys, face(3), 1).is_none());
        assert_eq!(store.declarations(), 3, "an id no face holds drops nothing");
        assert!(store.remove_id(&mut keys, face(2), 1).is_some());
        assert_eq!(store.declarations(), 2);
        assert!(store.remove_face(&mut keys, face(1)));
        assert_eq!(
            store.declarations(),
            0,
            "the face took both its ids with it"
        );
        assert!(!store.remove_face(&mut keys, face(1)));
        assert_eq!(store.declarations(), 0);
    }

    #[test]
    fn an_id_declared_again_on_its_own_key_is_held_once() {
        let mut keys = KeyTree::new(keys());
        let mut store = ClientQablStore::new(&mut keys);
        store.insert(&mut keys, face(1), 1, "demo/q", info(false, 0));
        let displaced = store.insert(&mut keys, face(1), 1, "demo/q", info(true, 0));
        assert_eq!(displaced.as_deref(), Some("demo/q"));
        let holders = store.on(&keys).holders("demo/q").expect("still declared");
        assert_eq!(holders.declarations().count(), 1);
        assert_eq!(
            store.on(&keys).face_value(face(1), "demo/q"),
            Some(info(true, 0)),
            "the newer value replaced the older"
        );
        assert_eq!(
            store.on(&keys).keys_intersecting("demo/**").len(),
            1,
            "the key is indexed once, after the id left it and came back"
        );
        assert_eq!(
            store.remove_id(&mut keys, face(1), 1).as_deref(),
            Some("demo/q")
        );
        assert!(
            !store.on(&keys).names_key("demo/q"),
            "one withdrawal leaves nothing"
        );
        assert!(
            store.on(&keys).keys_intersecting("demo/**").is_empty(),
            "and the index let go of the key"
        );
    }

    #[test]
    fn a_face_value_is_the_merge_of_its_ids_and_a_key_value_of_its_faces() {
        let mut keys = KeyTree::new(keys());
        let mut store = ClientQablStore::new(&mut keys);
        store.insert(&mut keys, face(1), 1, "demo/q", info(false, 3));
        store.insert(&mut keys, face(1), 2, "demo/q", info(true, 5));
        store.insert(&mut keys, face(2), 1, "demo/q", info(false, 1));
        store.insert(&mut keys, face(2), 2, "demo/r", info(true, 0));
        // At the complete id's distance, whatever a nearer partial one says, as upstream's
        // (`zenoh/src/net/routing/dispatcher/queries.rs` @ `(true, false) => this.distance,`).
        assert_eq!(
            store.on(&keys).face_value(face(1), "demo/q"),
            Some(info(true, 5))
        );
        assert_eq!(
            store.on(&keys).face_value(face(2), "demo/q"),
            Some(info(false, 1))
        );
        assert_eq!(store.on(&keys).face_value(face(3), "demo/q"), None);
        assert_eq!(store.on(&keys).key_value("demo/q"), Some(info(true, 5)));
        let holders = store.on(&keys).holders("demo/q").expect("declared");
        assert_eq!(holders.value(Some(face(1))), Some(info(false, 1)));
        assert_eq!(holders.value(Some(face(2))), Some(info(true, 5)));
        // The complete id leaves: the face's value falls back to what its other id declared.
        store.remove_id(&mut keys, face(1), 2);
        assert_eq!(
            store.on(&keys).face_value(face(1), "demo/q"),
            Some(info(false, 3))
        );
        // Moving an id to another key takes its value with it.
        store.insert(&mut keys, face(2), 1, "demo/r", info(false, 4));
        assert_eq!(store.on(&keys).face_value(face(2), "demo/q"), None);
        assert_eq!(
            store.on(&keys).face_value(face(2), "demo/r"),
            Some(info(true, 0))
        );
        assert_eq!(store.on(&keys).key_value("demo/q"), Some(info(false, 3)));
    }

    #[test]
    fn a_change_logs_the_key_it_moved_and_a_read_logs_nothing() {
        let mut keys = KeyTree::new(keys());
        let mut store = ClientSubStore::new(&mut keys);
        let v0 = store.version();
        store.insert(&mut keys, face(1), 1, "demo/a", ());
        let v1 = store.version();
        let _ = store.on(&keys).faces_intersecting("demo/a");
        let _ = store.on(&keys).names_key("demo/a");
        assert_eq!(store.version(), v1, "a read does not move the version");
        store.remove_id(&mut keys, face(1), 1);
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
        let mut keys = KeyTree::new(keys());
        let mut store = ClientSubStore::new(&mut keys);
        store.insert(&mut keys, face(1), 1, "demo/a", ());
        let before = store.version();
        store.insert(&mut keys, face(1), 1, "demo/b", ());
        let mut moved = Vec::new();
        assert!(store.changed_since(before, |k| moved.push(k.to_owned())));
        moved.sort();
        assert_eq!(moved, ["demo/a", "demo/b"]);
    }

    #[test]
    fn dropping_a_face_moves_the_version_once_and_logs_each_distinct_key() {
        let mut keys = KeyTree::new(keys());
        let mut store = ClientSubStore::new(&mut keys);
        store.insert(&mut keys, face(1), 1, "demo/a", ());
        store.insert(&mut keys, face(1), 2, "demo/a", ());
        store.insert(&mut keys, face(1), 3, "demo/b", ());
        let before = store.version();
        store.remove_face(&mut keys, face(1));
        assert_eq!(store.version(), before + 1);
        let mut moved = Vec::new();
        assert!(store.changed_since(before, |k| moved.push(k.to_owned())));
        moved.sort();
        assert_eq!(moved, ["demo/a", "demo/b"]);
        assert!(
            store.on(&keys).every_key().is_empty(),
            "the index let go of both"
        );
    }

    #[test]
    fn a_reader_the_log_no_longer_reaches_is_told_so() {
        let mut keys = KeyTree::new(keys());
        let mut store = ClientSubStore::new(&mut keys);
        let start = store.version();
        for i in 0..(LOG_CAPACITY as u64 + 10) {
            store.insert(&mut keys, face(1), i, &format!("demo/{i}"), ());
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
        let mut keys = KeyTree::new(keys());
        let mut store = ClientSubStore::new(&mut keys);
        let mut copy = None;
        let total = 3 * LOG_CAPACITY as u64 + 17;
        for i in 0..total {
            store.insert(&mut keys, face(1), 1, &format!("demo/{i}"), ());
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
        let mut keys = KeyTree::new(keys());
        let mut store = ClientSubStore::new(&mut keys);
        store.insert(&mut keys, face(1), 1, "demo/a", ());
        store.insert(&mut keys, face(2), 7, "demo/a", ());
        let first = store.on(&keys).key_of(face(1), 1).expect("1");
        let second = store.on(&keys).key_of(face(2), 7).expect("7");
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
        let mut keys = KeyTree::new(keys());
        let mut store = ClientSubStore::new(&mut keys);
        store.insert(&mut keys, face(1), 1, "demo/a/b", ());
        assert_eq!(
            store.insert(&mut keys, face(1), 1, "demo/a", ()).as_deref(),
            Some("demo/a/b")
        );
        assert_eq!(
            store.on(&keys).key_of(face(1), 1).map(|key| &**key),
            Some("demo/a")
        );
        assert!(!store.on(&keys).names_key("demo/a/b"));
        assert_eq!(
            store
                .insert(&mut keys, face(1), 1, "demo/a/b", ())
                .as_deref(),
            Some("demo/a")
        );
        assert!(store.on(&keys).names_key("demo/a/b") && !store.on(&keys).names_key("demo/a"));
    }

    /// Declarations made, made again, moved and withdrawn at random, by id and by face, against a
    /// plain map: every key's faces, ids and value, every face's keys, and a copy that keeps what it
    /// held. Turned red by a face counted twice on a key, a face's declarations on a key set apart,
    /// or a list cut by a removal.
    #[test]
    fn the_lists_answer_as_a_plain_map_does() {
        const KEYS: [&str; 6] = ["a", "a/b", "a/b/c", "a/*", "**", "d"];
        type Model = std::collections::BTreeMap<(u64, u64), (&'static str, QueryableInfo)>;
        fn check(store: &ClientQablStore, keys: &KeyTree, model: &Model) {
            assert_eq!(store.declarations(), model.len());
            assert_eq!(store.is_empty(), model.is_empty());
            for key in KEYS {
                let on_key: Vec<_> = model.iter().filter(|(_, held)| held.0 == key).collect();
                let mut faces: Vec<u64> = on_key.iter().map(|((face, _), _)| *face).collect();
                faces.dedup();
                assert_eq!(store.on(keys).names_key(key), !on_key.is_empty(), "{key}");
                assert_eq!(store.on(keys).ids_naming(key), on_key.len(), "{key}");
                assert_eq!(store.on(keys).faces_naming(key), faces.len(), "{key}");
                let mut told: Vec<u64> = store
                    .on(keys)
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
                    assert_eq!(
                        store.on(keys).face_value(face(f), key),
                        value,
                        "face {f}, {key}"
                    );
                    assert_eq!(store.on(keys).face_names(face(f), key), value.is_some());
                }
            }
            for ((f, id), held) in model {
                let key = store.on(keys).key_of(face(*f), *id).map(|key| &**key);
                assert_eq!(key, Some(held.0));
            }
            for f in 0..5 {
                let held = model.keys().filter(|(of, _)| *of == f).count();
                assert_eq!(store.on(keys).keys_of(face(f)).count(), held);
            }
        }
        let mut keys = KeyTree::new(keys());
        let mut store = ClientQablStore::new(&mut keys);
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
                    assert_eq!(store.remove_face(&mut keys, face(f)), held);
                    model.retain(|(of, _), _| *of != f);
                }
                1..=6 => {
                    let gone = store.remove_id(&mut keys, face(f), id);
                    let held = model.remove(&(f, id));
                    assert_eq!(gone.as_deref(), held.map(|held| held.0));
                }
                _ => {
                    let key = KEYS[draw(6) as usize];
                    let value = info(draw(2) == 0, draw(9) as u16);
                    let before = store.insert(&mut keys, face(f), id, key, value);
                    let held = model.insert((f, id), (key, value));
                    assert_eq!(before.as_deref(), held.map(|held| held.0));
                }
            }
            check(&store, &keys, &model);
            if step == 2_000 {
                copy = Some((store.clone(), keys.clone(), model.clone()));
            }
        }
        let (kept, tree, held) = copy.expect("taken");
        check(&kept, &tree, &held);
    }
}
