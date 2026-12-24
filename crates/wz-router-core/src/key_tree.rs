// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keys some declarations stand on, as a tree of their chunks: which of them may meet a key
//! expression a remote names, found without trying every key.
//!
//! The structure is upstream's resource tree and its `KeTree`s
//! (`commons/zenoh-keyexpr/src/keyexpr_tree/mod.rs` @ `Key Expression Trees (KeTrees)`): a key is
//! the path of its chunks from the root, and a query walks only the branches its own chunks can
//! meet. A node keeps its literal children apart from its wild ones (a chunk holding a `*`), so a
//! query chunk with no `*` follows one literal child by hash and every wild child, and never the
//! other literals: a query of a key with no wildcard against keys with none costs the key's depth.
//!
//! A node is hashed by the text of its path. So a key is found by its text alone, hashed and compared
//! once whatever its depth, and a walk down reads each text once, the hash of a child carrying on
//! from that of the path to it.
//!
//! The tree is the FILTER half of filter and refine (the shape spatial indexes take, Orenstein
//! 1986; Guttman 1984): [`KeyTree::meeting`] yields every key that can intersect the query, and may
//! yield more; the caller refines each with the exact matcher
//! (`wz_session_core::keyexpr_match::keyexpr_intersects`). The walk prunes only by what holds
//! under every keyexpr feature: a chunk with no `*` meets only the same chunk, and a `**` on either
//! side may stand for any number of chunks. The exact rules (verbatim `@` chunks, `$*` within a
//! chunk, a feature turned off that makes `*` a literal) stay in the matcher.
//!
//! A node is a row ([`Rows`]), and what it heads (the declarations on its key, the members of an
//! index) is a store's: a list whose first row the node names. Several stores may stand on one
//! tree, each under a number of its own ([`KeyTree::store`]), so a key several of them hold has one
//! node and one text. The node keeps the head of a key one store holds; of a key several hold, each
//! has a row. A node is in the tree while it heads something or has a child, as upstream's resource
//! is
//! (`zenoh/src/net/routing/dispatcher/resource.rs` @ `if Arc::strong_count(res) <= 3 && res.children.is_empty() {`).
//!
//! A node's text is the text of a key whose path passes through it, up to the node's own chunk: a
//! key takes one text whatever its depth, and a node outlives the key its text came with by
//! holding that text.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::OnceCell;
use core::hash::{BuildHasher, Hasher};
use core::ops::Deref;

use wz_session_core::keyexpr_match::is_wild;

use crate::hash::{LocalKeySet, RemoteKeyHasher};
use crate::rows::{Chained, Chains, Place, Rows};

/// The chunk that stands for any number of chunks, on either side.
const ANY_CHUNKS: &str = "**";

/// A key as the tree holds it: the text it shares with every key that passes through it.
#[derive(Clone)]
pub struct HeldKey {
    text: Arc<str>,
    end: u32,
    /// Where its last chunk starts.
    chunk: u32,
}

impl HeldKey {
    fn chunk(&self) -> &str {
        &self[self.chunk as usize..]
    }

    /// Whether the key is `text`: compared as bytes, so no lookup asks where a character starts.
    fn is(&self, text: &str) -> bool {
        self.end as usize == text.len()
            && self.text.as_bytes().get(..text.len()) == Some(text.as_bytes())
    }
}

impl Deref for HeldKey {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text[..self.end as usize]
    }
}

impl core::fmt::Debug for HeldKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&**self, f)
    }
}

/// A key as a lookup is asked for it: by its text, which is then hashed, or by a text kept with its
/// hash ([`HashedKey`]).
pub trait AskedKey {
    fn text(&self) -> &str;

    /// The hash of the text under the keys of the router whose trees are asked, where it is kept.
    fn kept_hash(&self) -> Option<u32> {
        None
    }
}

impl AskedKey for str {
    fn text(&self) -> &str {
        self
    }
}

impl AskedKey for String {
    fn text(&self) -> &str {
        self
    }
}

impl AskedKey for HeldKey {
    fn text(&self) -> &str {
        self
    }
}

/// A key a turn asks more than one table for, hashed once ([`KeyTree::hashed`]). It stands on no
/// node, so a write between two of the lookups leaves it as good as it was.
#[derive(Clone, Copy)]
pub struct HashedKey<K> {
    key: K,
    hash: u32,
}

#[cfg(feature = "router")]
impl<K: Deref<Target = str>> HashedKey<K> {
    pub(crate) fn borrowed(&self) -> HashedKey<&str> {
        HashedKey {
            key: &self.key,
            hash: self.hash,
        }
    }

    pub(crate) fn owned(&self) -> HashedKey<String> {
        HashedKey {
            key: String::from(&*self.key),
            hash: self.hash,
        }
    }
}

impl<K: Deref<Target = str>> Deref for HashedKey<K> {
    type Target = str;

    fn deref(&self) -> &str {
        &self.key
    }
}

impl<K: Deref<Target = str>> AskedKey for HashedKey<K> {
    fn text(&self) -> &str {
        self
    }

    fn kept_hash(&self) -> Option<u32> {
        Some(self.hash)
    }
}

/// One of the stores whose rows a tree's nodes head.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Store(u16);

impl Store {
    /// No store: the node's heads are rows of their own, one a store, or it heads nothing.
    const SEVERAL: Self = Self(u16::MAX);
}

/// A set of the tree's keys, with nothing held of a key but that it is in the set: a store of
/// which a key in it heads its own node.
#[cfg(feature = "routing-token-tables")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeySet(Store);

#[cfg(feature = "routing-token-tables")]
impl KeySet {
    pub(crate) fn new(keys: &mut KeyTree) -> Self {
        Self(keys.store())
    }

    pub(crate) fn contains(self, keys: &KeyTree, keyexpr: &(impl AskedKey + ?Sized)) -> bool {
        keys.heading(keyexpr, self.0).is_some()
    }

    pub(crate) fn insert(self, keys: &mut KeyTree, keyexpr: &(impl AskedKey + ?Sized)) {
        let node = keys.make(keyexpr);
        keys.head(node, self.0, Some(node), 1);
    }

    pub(crate) fn remove(self, keys: &mut KeyTree, keyexpr: &(impl AskedKey + ?Sized)) {
        if let Some(node) = keys.heading(keyexpr, self.0) {
            keys.head(node, self.0, None, 0);
            keys.release(node);
        }
    }

    pub(crate) fn iter(self, keys: &KeyTree) -> impl Iterator<Item = &HeldKey> + '_ {
        keys.heads(self.0).into_iter().map(|node| keys.key(node))
    }
}

/// What a node heads for one store.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Head {
    /// The first row of the store's list.
    first: Place,
    /// How many the store says the node heads.
    count: u32,
}

/// The head of one store on a key several of them hold.
#[derive(Clone)]
struct HeadRow {
    store: Store,
    head: Head,
    /// The next store's on the same node.
    next: Option<Place>,
}

/// A node: the key its path spells.
#[derive(Clone)]
struct KeyNode {
    /// Its last chunk is the node's own.
    key: HeldKey,
    /// The hash of `key`, which a remote chooses.
    hash: u32,
    next_in_chain: Option<Place>,
    parent: Option<Place>,
    /// The neighbours among the parent's children of the node's own kind, literal or wild.
    before: Option<Place>,
    after: Option<Place>,
    children: Children,
    /// The first row of what the node heads for `store`, or the first of its [`HeadRow`]s where
    /// that is [`Store::SEVERAL`]. `None` where it heads nothing.
    first: Option<Place>,
    /// How many `store` says the node heads.
    count: u32,
    store: Store,
}

/// The first child of each kind.
#[derive(Clone, Copy, Debug, Default)]
struct Children {
    /// Whose chunk holds no `*`.
    literal: Option<Place>,
    /// Whose chunk holds a `*`: `*`, `**`, or a chunk with `$*` in it.
    wild: Option<Place>,
}

impl Children {
    fn of_kind_mut(&mut self, wild: bool) -> &mut Option<Place> {
        if wild {
            &mut self.wild
        } else {
            &mut self.literal
        }
    }

    fn is_empty(self) -> bool {
        self.literal.is_none() && self.wild.is_none()
    }
}

impl KeyNode {
    fn chunk(&self) -> &str {
        self.key.chunk()
    }

    /// What the node's path adds to its parent's: its chunk, and the `/` before it.
    fn step(&self) -> &str {
        &self.key[(self.key.chunk as usize).saturating_sub(1)..]
    }
}

impl Chained for KeyNode {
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

/// The keys held, by chunk. See the module documentation.
#[derive(Clone, Debug)]
pub struct KeyTree {
    nodes: Rows<KeyNode>,
    /// The heads of the nodes more than one store holds.
    heads: Rows<HeadRow>,
    /// How many stores stand on the tree.
    stores: u16,
    /// The nodes by the texts of their paths.
    by_path: Chains,
    top: Children,
    /// The keys of the router the tree belongs to: a path is a remote's to choose.
    hasher: RemoteKeyHasher,
}

/// The hash of a path as far as it is read. What it answers is that of the text read, in however
/// many parts, so a node is found by its key at once and by its chunks one after the other.
#[derive(Clone)]
struct PathHash(<RemoteKeyHasher as BuildHasher>::Hasher);

impl PathHash {
    fn read(&mut self, text: &str) {
        self.0.write(text.as_bytes());
    }

    fn hash(&self) -> u32 {
        self.0.finish() as u32
    }
}

/// The path a walk has come down to a node, whose hash is read when a child is looked for by it and
/// then kept: each chunk of a branch is read once, however many children are looked for below it,
/// and none where none is.
struct Path<'p> {
    /// The path to the node above, `None` at the root.
    above: Option<&'p Path<'p>>,
    node: Option<Place>,
    hash: OnceCell<PathHash>,
}

impl Path<'_> {
    fn root() -> Self {
        Self {
            above: None,
            node: None,
            hash: OnceCell::new(),
        }
    }

    fn to(&self, child: Place) -> Path<'_> {
        Path {
            above: Some(self),
            node: Some(child),
            hash: OnceCell::new(),
        }
    }

    fn hash(&self, tree: &KeyTree) -> &PathHash {
        self.hash.get_or_init(|| match (self.above, self.node) {
            (Some(above), Some(node)) => {
                let mut hash = above.hash(tree).clone();
                hash.read(tree.nodes[node].step());
                hash
            }
            _ => tree.path(""),
        })
    }
}

#[cfg(test)]
std::thread_local! {
    /// How many texts of keys were hashed on this thread, whole or down a path.
    pub(crate) static TEXTS_HASHED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// `keyexpr`'s chunks, each with where it starts and ends.
fn chunks(keyexpr: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut start = 0;
    keyexpr.split('/').map(move |chunk| {
        let at = (start, start + chunk.len());
        start = at.1 + 1;
        at
    })
}

impl KeyTree {
    pub const fn new(hasher: RemoteKeyHasher) -> Self {
        Self {
            nodes: Rows::new(),
            heads: Rows::new(),
            stores: 0,
            by_path: Chains::new(),
            top: Children {
                literal: None,
                wild: None,
            },
            hasher,
        }
    }

    /// A store to stand on the tree, unlike every one before it.
    pub(crate) fn store(&mut self) -> Store {
        let store = Store(self.stores);
        assert_ne!(
            store,
            Store::SEVERAL,
            "a router has a store a region and plane"
        );
        self.stores += 1;
        store
    }

    pub(crate) fn hasher(&self) -> RemoteKeyHasher {
        self.hasher
    }

    /// The hash of the path `text` spells.
    fn path(&self, text: &str) -> PathHash {
        #[cfg(test)]
        TEXTS_HASHED.with(|hashed| hashed.set(hashed.get() + 1));
        let mut path = PathHash(self.hasher.build_hasher());
        path.read(text);
        path
    }

    /// The child of `parent` under `chunk`, `hash` being that of the path to it.
    fn child(&self, parent: Option<Place>, hash: u32, chunk: &str) -> Option<Place> {
        self.by_path
            .find(&self.nodes, hash, |node| {
                node.parent == parent && node.chunk() == chunk
            })
            .map(|(place, _)| place)
    }

    /// `key` with its hash, for the lookups of it on this router's trees.
    pub fn hashed<'k>(&self, key: &'k str) -> HashedKey<&'k str> {
        HashedKey {
            key,
            hash: self.hash_of(key),
        }
    }

    /// [`Self::hashed`] of a text the caller gives away.
    #[cfg(any(test, feature = "router"))]
    pub(crate) fn hashed_owned(&self, key: String) -> HashedKey<String> {
        HashedKey {
            hash: self.hash_of(&key),
            key,
        }
    }

    fn hash_of(&self, text: &str) -> u32 {
        #[cfg(test)]
        TEXTS_HASHED.with(|hashed| hashed.set(hashed.get() + 1));
        self.hasher.hash_text(text) as u32
    }

    /// The key of the node at `place` with its hash, which the node keeps.
    #[cfg(any(test, feature = "router"))]
    pub(crate) fn hashed_at(&self, place: Place) -> HashedKey<&str> {
        let node = &self.nodes[place];
        HashedKey {
            key: &node.key,
            hash: node.hash,
        }
    }

    /// Found by its text alone, with no walk.
    fn node_of(&self, keyexpr: &(impl AskedKey + ?Sized)) -> Option<(Place, &KeyNode)> {
        let text = keyexpr.text();
        let hash = keyexpr.kept_hash().unwrap_or_else(|| self.hash_of(text));
        debug_assert_eq!(
            hash,
            self.hasher.hash_text(text) as u32,
            "hashed by another router's keys"
        );
        self.by_path
            .find(&self.nodes, hash, |node| node.key.is(text))
    }

    /// The node whose path spells `keyexpr`, whatever it heads.
    pub(crate) fn find(&self, keyexpr: &(impl AskedKey + ?Sized)) -> Option<Place> {
        self.node_of(keyexpr).map(|(place, _)| place)
    }

    /// The node whose path spells `keyexpr`, if it heads something of `store`.
    pub(crate) fn heading(
        &self,
        keyexpr: &(impl AskedKey + ?Sized),
        store: Store,
    ) -> Option<Place> {
        self.node_of(keyexpr)
            .filter(|(_, node)| node.store == store || self.among(node, store).is_some())
            .map(|(place, _)| place)
    }

    /// The node whose path spells `keyexpr`, with what it lacks of the path made. The caller gives
    /// it something to head, or [`release`](Self::release)s it.
    pub(crate) fn make(&mut self, keyexpr: &(impl AskedKey + ?Sized)) -> Place {
        let kept = keyexpr.kept_hash();
        // A key whose hash is at hand is looked for before its path is walked, which hashes it a
        // chunk at a time.
        if kept.is_some() {
            if let Some(node) = self.find(keyexpr) {
                return node;
            }
        }
        let keyexpr = keyexpr.text();
        let mut text: Option<Arc<str>> = None;
        let mut at = None;
        let (mut path, mut read) = (self.path(""), 0);
        for (start, end) in chunks(keyexpr) {
            let chunk = &keyexpr[start..end];
            let hash = match kept {
                Some(whole) if end == keyexpr.len() => whole,
                _ => {
                    path.read(&keyexpr[read..end]);
                    read = end;
                    path.hash()
                }
            };
            let node = self.child(at, hash, chunk).unwrap_or_else(|| {
                let text = text.get_or_insert_with(|| Arc::from(keyexpr));
                self.add(at, hash, chunk_of(text, start, end))
            });
            at = Some(node);
        }
        at.expect("a key expression has a chunk")
    }

    fn add(&mut self, parent: Option<Place>, hash: u32, key: HeldKey) -> Place {
        let wild = is_wild(key.chunk());
        let place = self.nodes.insert(KeyNode {
            key,
            hash,
            next_in_chain: None,
            parent,
            before: None,
            after: None,
            children: Children::default(),
            first: None,
            count: 0,
            store: Store::SEVERAL,
        });
        let after = self.children_mut(parent).of_kind_mut(wild).replace(place);
        self.nodes.at_mut(place).after = after;
        if let Some(after) = after {
            self.nodes.at_mut(after).before = Some(place);
        }
        self.by_path.enter(&mut self.nodes, place);
        place
    }

    fn children(&self, of: Option<Place>) -> Children {
        of.map_or(self.top, |node| self.nodes[node].children)
    }

    fn children_mut(&mut self, of: Option<Place>) -> &mut Children {
        match of {
            Some(node) => &mut self.nodes.at_mut(node).children,
            None => &mut self.top,
        }
    }

    /// Take the node at `place` out if it heads nothing and has no child, and then each node above
    /// it that this leaves so.
    pub(crate) fn release(&mut self, place: Place) {
        let mut at = Some(place);
        while let Some(place) = at {
            let node = &self.nodes[place];
            if node.first.is_some() || !node.children.is_empty() {
                return;
            }
            let (parent, before, after) = (node.parent, node.before, node.after);
            let wild = is_wild(node.chunk());
            match before {
                Some(before) => self.nodes.at_mut(before).after = after,
                None => *self.children_mut(parent).of_kind_mut(wild) = after,
            }
            if let Some(after) = after {
                self.nodes.at_mut(after).before = before;
            }
            self.by_path.leave(&mut self.nodes, place);
            self.nodes.remove(place);
            at = parent;
        }
    }

    /// The key of the node at `place`.
    pub(crate) fn key(&self, place: Place) -> &HeldKey {
        &self.nodes[place].key
    }

    /// The rows of the heads from `first` on.
    fn head_rows(&self, first: Option<Place>) -> impl Iterator<Item = Place> + '_ {
        core::iter::successors(first, |at| self.heads[*at].next)
    }

    /// What a node that is not `store`'s alone heads for it. Out of line: a lookup of a key one store
    /// holds compares that store with its own and carries none of this.
    #[inline(never)]
    fn among(&self, node: &KeyNode, store: Store) -> Option<Head> {
        if node.store != Store::SEVERAL {
            return None;
        }
        self.head_rows(node.first)
            .map(|at| &self.heads[at])
            .find(|row| row.store == store)
            .map(|row| row.head)
    }

    /// What the node at `place` heads for `store`.
    fn head_of(&self, place: Place, store: Store) -> Option<Head> {
        let node = &self.nodes[place];
        if node.store == store {
            let count = node.count;
            return node.first.map(|first| Head { first, count });
        }
        self.among(node, store)
    }

    /// The first row of what the node at `place` heads for `store`.
    pub(crate) fn first(&self, place: Place, store: Store) -> Option<Place> {
        let node = &self.nodes[place];
        if node.store == store {
            return node.first;
        }
        self.among(node, store).map(|head| head.first)
    }

    /// How many `store` said the node at `place` heads.
    pub(crate) fn count(&self, place: Place, store: Store) -> u32 {
        let node = &self.nodes[place];
        if node.store == store {
            return node.count;
        }
        self.among(node, store).map_or(0, |head| head.count)
    }

    /// Say what the node at `place` heads for `store`: its first row, and how many the store
    /// counts; nothing with no first row.
    pub(crate) fn head(&mut self, place: Place, store: Store, first: Option<Place>, count: u32) {
        let head = first.map(|first| Head { first, count });
        let node = &self.nodes[place];
        let held = node.first;
        if held.is_none() || node.store == store {
            return self.head_alone(place, store, head);
        }
        if node.store != Store::SEVERAL {
            let Some(head) = head else {
                return;
            };
            let before = HeadRow {
                store: node.store,
                head: Head {
                    first: held.expect("told above"),
                    count: node.count,
                },
                next: None,
            };
            let next = Some(self.heads.insert(before));
            return self.head_beside(place, HeadRow { store, head, next });
        }
        let at = self
            .head_rows(held)
            .find(|at| self.heads[*at].store == store);
        match (at, head) {
            (Some(at), Some(head)) => self.heads.at_mut(at).head = head,
            (Some(at), None) => self.head_no_more(place, at),
            (None, Some(head)) => {
                let next = held;
                self.head_beside(place, HeadRow { store, head, next });
            }
            (None, None) => {}
        }
    }

    /// The node at `place` heads for `store` alone, or for none with no `head`: a node is a store's
    /// only while it heads something for it.
    fn head_alone(&mut self, place: Place, store: Store, head: Option<Head>) {
        let node = self.nodes.at_mut(place);
        node.store = head.map_or(Store::SEVERAL, |_| store);
        node.first = head.map(|head| head.first);
        node.count = head.map_or(0, |head| head.count);
    }

    /// The node at `place` heads for the store of `row` too, whose next row is the others' first.
    fn head_beside(&mut self, place: Place, row: HeadRow) {
        let first = self.heads.insert(row);
        let node = self.nodes.at_mut(place);
        node.store = Store::SEVERAL;
        node.first = Some(first);
        node.count = 0;
    }

    /// Take out the head at `at`, one of several of the node at `place`. A head left alone goes back
    /// into the node.
    fn head_no_more(&mut self, place: Place, at: Place) {
        let gone = self.heads.remove(at);
        let first = self.nodes[place].first.expect("it heads for several");
        let left = if first == at {
            let next = gone.next.expect("one of several");
            self.nodes.at_mut(place).first = Some(next);
            next
        } else {
            let before = self
                .head_rows(Some(first))
                .find(|row| self.heads[*row].next == Some(at))
                .expect("the row is in its node's list");
            self.heads.at_mut(before).next = gone.next;
            first
        };
        if self.heads[left].next.is_none() {
            let HeadRow { store, head, .. } = self.heads.remove(left);
            self.head_alone(place, store, Some(head));
        }
    }

    /// The nodes that head something of `store` and whose key may intersect `keyexpr`, each once,
    /// and possibly some whose key does not (see the module documentation). `None`, the walk
    /// stopped, once they head more than `most` of it together.
    pub(crate) fn meeting(&self, keyexpr: &str, store: Store, most: usize) -> Option<Vec<Place>> {
        if self.nodes.is_empty() {
            return Some(Vec::new());
        }
        let walk = self.walk(keyexpr, store, most);
        (walk.heads <= most).then_some(walk.found)
    }

    /// Every node that heads something of `store`.
    #[cfg(any(test, feature = "routing-token-tables"))]
    pub(crate) fn heads(&self, store: Store) -> Vec<Place> {
        self.meeting(ANY_CHUNKS, store, usize::MAX)
            .unwrap_or_default()
    }

    pub(crate) fn walk<'q>(&self, keyexpr: &'q str, store: Store, most: usize) -> Walk<'_, 'q> {
        let mut walk = Walk {
            tree: self,
            store,
            keyexpr,
            chunks: chunks(keyexpr).collect(),
            seen: LocalKeySet::default(),
            found: Vec::new(),
            heads: 0,
            most,
        };
        walk.visit(&Path::root(), 0);
        walk
    }

    /// Whether the tree holds no node.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.top.is_empty()
    }

    /// The siblings from `first` on.
    fn siblings(&self, first: Option<Place>) -> impl Iterator<Item = Place> + '_ {
        core::iter::successors(first, |node| self.nodes[*node].after)
    }
}

/// The key `text` spells up to `end`, whose last chunk starts at `start`.
fn chunk_of(text: &Arc<str>, start: usize, end: usize) -> HeldKey {
    let narrow = |at: usize| u32::try_from(at).expect("a key's length is a u16 on the wire");
    HeldKey {
        text: Arc::clone(text),
        end: narrow(end),
        chunk: narrow(start),
    }
}

/// One query's walk: the query's chunks, the states already visited, and the nodes found.
///
/// A state is a node and how many of the query's chunks the path to it has consumed. A `**` on
/// either side lets one node be reached at several positions and one position at several nodes;
/// visiting each state once bounds the walk by the nodes times the positions, and finds each node
/// once, since it is taken only where the query is consumed.
pub(crate) struct Walk<'t, 'q> {
    tree: &'t KeyTree,
    /// Whose heads the walk finds.
    store: Store,
    keyexpr: &'q str,
    /// Where each chunk of `keyexpr` starts and ends.
    chunks: Vec<(usize, usize)>,
    pub(crate) seen: LocalKeySet<(Option<Place>, usize)>,
    pub(crate) found: Vec<Place>,
    /// What the nodes found head together.
    heads: usize,
    most: usize,
}

impl Walk<'_, '_> {
    fn visit(&mut self, path: &Path<'_>, at: usize) {
        let node = path.node;
        if self.heads > self.most || !self.seen.insert((node, at)) {
            return;
        }
        let tree = self.tree;
        let children = tree.children(node);
        // A stored `**` stands for none or any number of the query's remaining chunks.
        for child in tree.siblings(children.wild) {
            if tree.nodes[child].chunk() == ANY_CHUNKS {
                let below = path.to(child);
                for next in at..=self.chunks.len() {
                    self.visit(&below, next);
                }
            }
        }
        let Some(&(start, end)) = self.chunks.get(at) else {
            let head = node.and_then(|at| Some((at, tree.head_of(at, self.store)?)));
            if let Some((node, head)) = head {
                self.heads += head.count as usize;
                self.found.push(node);
            }
            return;
        };
        let head = &self.keyexpr[start..end];
        if head == ANY_CHUNKS {
            // The query's `**` stands for none of what follows, or for the next stored chunk and
            // possibly more.
            self.visit(path, at + 1);
            for child in tree
                .siblings(children.literal)
                .chain(tree.siblings(children.wild))
            {
                self.visit(&path.to(child), at);
            }
            return;
        }
        if is_wild(head) {
            // A wild chunk may meet any one stored chunk.
            for child in tree.siblings(children.literal) {
                self.visit(&path.to(child), at + 1);
            }
        } else if children.literal.is_some() {
            // A chunk with no `*` meets the same chunk and the wild ones.
            let mut hash = path.hash(tree).clone();
            if node.is_none() || start > 0 {
                // The query's own text has the `/` before the chunk, unless a stored `**` stood for
                // none of it.
                hash.read(&self.keyexpr[start - usize::from(node.is_some())..end]);
            } else {
                hash.read("/");
                hash.read(head);
            }
            if let Some(child) = tree.child(node, hash.hash(), head) {
                let below = path.to(child);
                let _ = below.hash.set(hash);
                self.visit(&below, at + 1);
            }
        }
        for child in tree.siblings(children.wild) {
            self.visit(&path.to(child), at + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> RemoteKeyHasher {
        RemoteKeyHasher::new(0x1d3e_0001, 0x1d3e_0002)
    }

    fn mark() -> Option<Place> {
        Some(Rows::new().insert(()))
    }

    /// The one store of the tests that have one.
    const ONE: Store = Store(0);

    fn stand(tree: &mut KeyTree, keyexpr: &str) -> Place {
        let node = tree.make(keyexpr);
        tree.head(node, ONE, mark(), 1);
        node
    }

    /// A key with its hash kept is found and made where its text is, whichever of the two its path
    /// was made with, and hashing it is the one time its text is read. Turned red by a kept hash of
    /// anything but the whole key, by one given to a node above it, and by a lookup that hashes a
    /// key whose hash it was handed.
    #[test]
    fn a_key_with_its_hash_stands_where_its_text_does() {
        let mut tree = KeyTree::new(keys());
        let hashed = |tree: &KeyTree, key: &str| tree.hashed_owned(key.into());
        for key in ["demo/a/b", "demo", "demo/*", "demo/a", "x"] {
            let by_hash = hashed(&tree, key);
            assert_eq!(tree.find(&by_hash), tree.find(key), "{key} before");
            let node = tree.make(&by_hash);
            tree.head(node, ONE, mark(), 1);
            assert_eq!(tree.make(key), node, "{key} by its text");
            assert_eq!(tree.heading(&by_hash, ONE), Some(node), "{key}");
            assert_eq!(tree.hashed_at(node).kept_hash(), by_hash.kept_hash());
        }
        for (_, node) in tree.nodes.iter() {
            assert_eq!(node.hash, tree.hash_of(&node.key), "{}", &*node.key);
        }

        let known = hashed(&tree, "demo/a/b");
        let before = TEXTS_HASHED.get();
        let node = tree.find(&known).expect("held");
        assert_eq!(tree.make(&known), node);
        assert_eq!(TEXTS_HASHED.get(), before, "nothing was hashed again");
    }

    fn drop_from(tree: &mut KeyTree, keyexpr: &str) {
        let node = tree.find(keyexpr).expect("held");
        tree.head(node, ONE, None, 0);
        tree.release(node);
    }

    /// A key is found by its own text alone, a prefix of it heads nothing, and once it goes the
    /// nodes that were its alone go, siblings and all, while another key's stay. Turned red by a
    /// release that stops at the key's own node, or that takes a node with a child.
    #[test]
    fn a_key_takes_its_own_nodes_with_it_and_no_other() {
        let mut tree = KeyTree::new(keys());
        for keyexpr in [
            "demo/a/b", "demo/a/c", "demo/*", "demo/**", "other", "a//b", "",
        ] {
            let node = stand(&mut tree, keyexpr);
            assert_eq!(&**tree.key(node), keyexpr);
            assert_eq!(tree.find(keyexpr), Some(node));
        }
        let prefix = tree.find("demo/a").expect("on the path of two keys");
        assert_eq!(tree.first(prefix, ONE), None);
        assert_eq!(&**tree.key(prefix), "demo/a");
        assert_eq!(tree.find("demo/b"), None);
        assert_eq!(tree.nodes.len(), 11);
        drop_from(&mut tree, "demo/a/b");
        assert_eq!(tree.find("demo/a/b"), None);
        assert_eq!(tree.nodes.len(), 10, "the path is another key's too");
        drop_from(&mut tree, "demo/a/c");
        assert_eq!(tree.nodes.len(), 8, "the last key below takes the prefix");
        for keyexpr in ["demo/**", "a//b", "demo/*", "", "other"] {
            assert!(tree.find(keyexpr).is_some(), "{keyexpr:?} is still held");
            drop_from(&mut tree, keyexpr);
        }
        assert!(tree.is_empty());
    }

    /// A key takes one text whatever its depth, and a node keeps the text it was made with when
    /// that key goes and another stays.
    #[test]
    fn a_key_takes_one_text_and_a_node_keeps_the_one_it_has() {
        let mut tree = KeyTree::new(keys());
        let long = stand(&mut tree, "demo/a/b/c");
        let text = Arc::clone(&tree.key(long).text);
        assert_eq!(Arc::strong_count(&text), 5, "a count for each node");
        stand(&mut tree, "demo/a");
        assert_eq!(Arc::strong_count(&text), 5, "no node is made for a prefix");
        drop_from(&mut tree, "demo/a/b/c");
        let kept = tree.find("demo/a").expect("held");
        assert!(Arc::ptr_eq(&tree.key(kept).text, &text));
        assert_eq!(&**tree.key(kept), "demo/a");
    }

    /// A set tells its keys from the ones other stores hold and from a prefix of its own, holds one
    /// once, and lets go of no other's. Turned red by a set that answers for a node on the path of
    /// a key, or that releases a key another store heads.
    #[cfg(feature = "routing-token-tables")]
    #[test]
    fn a_set_of_keys_holds_its_own_and_no_other() {
        let mut tree = KeyTree::new(keys());
        let (told, other) = (KeySet::new(&mut tree), KeySet::new(&mut tree));
        assert!(!told.contains(&tree, "demo/a"));
        told.insert(&mut tree, "demo/a");
        told.insert(&mut tree, "demo/a");
        told.insert(&mut tree, "@v/x");
        other.insert(&mut tree, "demo/a");
        assert!(told.contains(&tree, "demo/a") && other.contains(&tree, "demo/a"));
        assert!(!told.contains(&tree, "demo") && !other.contains(&tree, "@v/x"));
        let mut held: Vec<&str> = told.iter(&tree).map(|key| &**key).collect();
        held.sort_unstable();
        assert_eq!(held, ["@v/x", "demo/a"]);
        told.remove(&mut tree, "demo/a");
        told.remove(&mut tree, "demo");
        assert!(!told.contains(&tree, "demo/a") && other.contains(&tree, "demo/a"));
        other.remove(&mut tree, "demo/a");
        told.remove(&mut tree, "@v/x");
        assert!(tree.is_empty() && tree.heads.is_empty());
    }

    /// A path is hashed under the router's keys, as a remote chooses it, and alike in one part and
    /// in several, however they fall on the words a hasher takes at once: turned red by a hasher
    /// that tells the parts apart, under which a key made is not found.
    #[test]
    fn a_path_hashes_under_the_routers_keys_and_alike_in_parts() {
        let tree = KeyTree::new(keys());
        let other = KeyTree::new(RemoteKeyHasher::new(0x1d3e_0001, 0x1d3e_0003));
        let text = "demo/a/longer-than-a-word/b//c";
        assert_ne!(tree.path(text).hash(), other.path(text).hash());
        for first in 0..=text.len() {
            for second in first..=text.len() {
                let mut path = tree.path(&text[..first]);
                path.read(&text[first..second]);
                path.read(&text[second..]);
                assert_eq!(path.hash(), tree.path(text).hash());
            }
        }
    }

    /// A walk that left the query's own text, by a stored wildcard, still follows the literal
    /// child below. Turned red by a walk that carries the hash of the query's text there, and by a
    /// path that leaves out a `/` where a stored `**` stood for none of the query.
    #[test]
    fn a_literal_chunk_is_followed_below_a_wild_one() {
        let mut tree = KeyTree::new(keys());
        for keyexpr in ["demo/*/end", "**/end", "demo/**/mid/end", "demo/a/end"] {
            stand(&mut tree, keyexpr);
        }
        let mut met: Vec<&str> = tree
            .meeting("demo/a/end", ONE, usize::MAX)
            .expect("no most")
            .into_iter()
            .map(|node| &**tree.key(node))
            .collect();
        met.sort_unstable();
        assert_eq!(met, ["**/end", "demo/*/end", "demo/a/end"]);
        assert_eq!(tree.heading("demo/a", ONE), None, "a prefix heads nothing");
        assert_eq!(tree.heading("demo/a/end", ONE), tree.find("demo/a/end"));
    }

    /// The walk stops once what it found heads more than the most asked for, and not before.
    #[test]
    fn a_walk_stops_past_the_most_asked_for() {
        let mut tree = KeyTree::new(keys());
        for (keyexpr, count) in [("demo/a", 2), ("demo/b", 3)] {
            let node = tree.make(keyexpr);
            tree.head(node, ONE, mark(), count);
        }
        let found = |keyexpr, most| tree.meeting(keyexpr, ONE, most).map(|found| found.len());
        assert_eq!(found("demo/*", 5), Some(2));
        assert_eq!(found("demo/*", 4), None);
        assert_eq!(found("demo/a", 2), Some(1));
    }

    /// A key's node holds the store it heads for in bytes it had.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn a_node_takes_no_more_for_the_stores_it_may_head_for() {
        assert_eq!(size_of::<KeyNode>(), 64);
        assert_eq!(size_of::<HeadRow>(), 16);
    }

    /// Several stores stand on one node of a key, each with its own first row and count, found by a
    /// walk for it and for no other, and the node goes with the last of them. Against a plain map,
    /// set, set again and taken out in any order, with a copy that keeps what it held. Turned red
    /// by a head taken out that leaves another's, by one left alone that stays a row, by a node
    /// left a store's that heads nothing for it, and by a walk that finds what another store heads.
    #[test]
    fn stores_on_one_tree_keep_their_own_heads() {
        const KEYS: [&str; 5] = ["a", "a/b", "a/*", "**", "c"];
        type Model = std::collections::BTreeMap<(&'static str, u16), Head>;
        fn check(tree: &KeyTree, model: &Model) {
            for key in KEYS {
                let on_key = model.keys().filter(|(held, _)| *held == key).count();
                for store in 0..4 {
                    let held = model.get(&(key, store)).copied();
                    let node = tree.heading(key, Store(store));
                    let read = node.map(|node| Head {
                        first: tree.first(node, Store(store)).expect("it heads"),
                        count: tree.count(node, Store(store)),
                    });
                    assert_eq!(read, held, "{key} of {store}");
                }
                let several = tree.find(key).is_some_and(|node| {
                    let node = &tree.nodes[node];
                    assert!(
                        node.first.is_some() || node.store == Store::SEVERAL,
                        "{key}: a node that heads nothing is no store's"
                    );
                    node.first.is_some() && node.store == Store::SEVERAL
                });
                assert_eq!(several, on_key > 1, "{key}: a head alone is the node's");
            }
            for store in 0..4 {
                let mut found: Vec<&str> = tree
                    .heads(Store(store))
                    .into_iter()
                    .map(|node| &**tree.key(node))
                    .collect();
                found.sort_unstable();
                let mut held = Vec::from(KEYS);
                held.retain(|key| model.contains_key(&(*key, store)));
                held.sort_unstable();
                assert_eq!(found, held, "the keys of {store}");
            }
        }
        let mut tree = KeyTree::new(keys());
        for number in 0..4 {
            assert_eq!(tree.store(), Store(number));
        }
        let mut rows = Rows::new();
        let mut model = Model::new();
        let mut copy = None;
        let mut state = 0x51ed_270b_7f4a_7c15_u64;
        let mut draw = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 8) % below
        };
        for step in 0..3_000 {
            let key = KEYS[draw(5) as usize];
            let store = draw(4) as u16;
            if draw(5) < 2 {
                if let Some(node) = tree.find(key) {
                    tree.head(node, Store(store), None, 0);
                    tree.release(node);
                }
                model.remove(&(key, store));
            } else {
                let head = Head {
                    first: rows.insert(()),
                    count: draw(9) as u32,
                };
                let node = tree.make(key);
                tree.head(node, Store(store), Some(head.first), head.count);
                model.insert((key, store), head);
            }
            check(&tree, &model);
            if step == 1_500 {
                copy = Some((tree.clone(), model.clone()));
            }
        }
        let (kept, held) = copy.expect("taken");
        check(&kept, &held);
        for (key, store) in model.into_keys() {
            let node = tree.find(key).expect("held");
            tree.head(node, Store(store), None, 0);
            tree.release(node);
        }
        assert!(tree.is_empty() && tree.heads.is_empty());
    }
}
