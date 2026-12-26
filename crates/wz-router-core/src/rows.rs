// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Rows of one kind, named by their places and not by pointers: what the router's declarations and
//! the index of their keys lie in.
//!
//! A row is put in the place a row before it left, or in a new one, and stays there until it is
//! taken out. What refers to a row holds its [`Place`], so a list, a tree and a hash table over
//! rows are links in the rows themselves and take no block of their own.
//!
//! The places lie in a radix tree of leaves of [`WIDTH`] rows (the persistent vector, Bagwell and
//! Rompf 2011), so that a version of the tables is copied by one count. A write reaches its row
//! through [`Arc::make_mut`]: rows no other version shares are written where they lie, and rows
//! another version shares are copied first, the leaf and the nodes above it and no more. Which of
//! the two a router does is its table-sharing policy's, and the code is the same.
//!
//! The leaves are kept until the last row goes: what they take is the most rows held at once. Rows
//! that come and go with the traffic keep them past it ([`Rows::take`]), so that a table that empties
//! after each of them does not make its first leaf again for the next.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;
use core::num::NonZeroU32;
use core::ops::Index;

/// The bits of a place each level of the tree reads.
const BITS: u32 = 5;

/// The rows of a leaf, and the children of a node above the leaves.
const WIDTH: usize = 1 << BITS;

/// A vector whose copies share what neither has written since. See the module documentation.
struct SharedVec<T> {
    root: Option<Arc<Node<T>>>,
    /// The levels above the leaves.
    height: u32,
    len: usize,
}

enum Node<T> {
    Leaf(Vec<T>),
    Above(Vec<Arc<Node<T>>>),
}

impl<T: Clone> Clone for Node<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Leaf(items) => Self::Leaf(items.clone()),
            Self::Above(nodes) => Self::Above(nodes.clone()),
        }
    }
}

impl<T> Clone for SharedVec<T> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            height: self.height,
            len: self.len,
        }
    }
}

impl<T> SharedVec<T> {
    const fn new() -> Self {
        Self {
            root: None,
            height: 0,
            len: 0,
        }
    }

    /// None yet, and a leaf that holds the first `room` without growing.
    #[cfg(feature = "router")]
    fn with_room(room: usize) -> Self {
        Self {
            root: Some(Arc::new(Node::Leaf(Vec::with_capacity(room.min(WIDTH))))),
            height: 0,
            len: 0,
        }
    }

    /// Where `at` goes in a node `level` levels above the leaves.
    fn turn(at: usize, level: u32) -> usize {
        (at >> (BITS * level)) & (WIDTH - 1)
    }

    /// The item at `at`, which is one below the length: past it, another's or none.
    fn get(&self, at: usize) -> Option<&T> {
        debug_assert!(at < self.len);
        let mut node = self.root.as_deref()?;
        let mut level = self.height;
        loop {
            match node {
                Node::Leaf(items) => return items.get(Self::turn(at, 0)),
                Node::Above(nodes) => {
                    node = nodes.get(Self::turn(at, level))?;
                    level -= 1;
                }
            }
        }
    }
}

impl<T: Clone> SharedVec<T> {
    fn get_mut(&mut self, at: usize) -> Option<&mut T> {
        if at >= self.len {
            return None;
        }
        let mut node = Arc::make_mut(self.root.as_mut()?);
        let mut level = self.height;
        loop {
            match node {
                Node::Leaf(items) => return items.get_mut(Self::turn(at, 0)),
                Node::Above(nodes) => {
                    node = Arc::make_mut(nodes.get_mut(Self::turn(at, level))?);
                    level -= 1;
                }
            }
        }
    }

    fn push(&mut self, item: T) {
        let at = self.len;
        let root = match self.root.take() {
            None => Arc::new(Node::Leaf(Vec::new())),
            Some(full) if at == WIDTH << (BITS * self.height) => {
                self.height += 1;
                Arc::new(Node::Above(Vec::from([full])))
            }
            Some(root) => root,
        };
        let mut node = Arc::make_mut(self.root.insert(root));
        let mut level = self.height;
        loop {
            match node {
                Node::Leaf(items) => {
                    items.push(item);
                    break;
                }
                Node::Above(nodes) => {
                    level -= 1;
                    let turn = Self::turn(at, level + 1);
                    if turn == nodes.len() {
                        nodes.push(Arc::new(if level == 0 {
                            Node::Leaf(Vec::new())
                        } else {
                            Node::Above(Vec::new())
                        }));
                    }
                    node = Arc::make_mut(&mut nodes[turn]);
                }
            }
        }
        self.len += 1;
    }
}

/// The place of a row in its [`Rows`], from when it is put there until it is taken out.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Place(NonZeroU32);

impl Place {
    /// The place of the `at`th row made. A row is tens of bytes, so what a `u32` cannot count
    /// does not fit in a memory either.
    fn nth(at: usize) -> Self {
        u32::try_from(at + 1)
            .ok()
            .and_then(NonZeroU32::new)
            .map(Self)
            .expect("fewer rows than a u32 counts")
    }

    fn at(self) -> usize {
        self.0.get() as usize - 1
    }

    /// The place as a number, which is another row's once this one is taken out.
    pub(crate) fn number(self) -> u64 {
        u64::from(self.0.get())
    }
}

#[derive(Clone)]
enum Slot<T> {
    Held(T),
    /// Free, and the place freed before it.
    Free(Option<Place>),
}

/// Rows of `T` by place. See the module documentation.
pub(crate) struct Rows<T> {
    slots: SharedVec<Slot<T>>,
    /// The place freed last.
    free: Option<Place>,
    held: usize,
}

impl<T> Clone for Rows<T> {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            free: self.free,
            held: self.held,
        }
    }
}

impl<T> Rows<T> {
    pub(crate) const fn new() -> Self {
        Self {
            slots: SharedVec::new(),
            free: None,
            held: 0,
        }
    }

    /// No row, and room for the first `room`, up to a leaf of them.
    // The face table alone knows how many come.
    #[cfg(feature = "router")]
    pub(crate) fn with_room(room: usize) -> Self {
        Self {
            slots: SharedVec::with_room(room),
            free: None,
            held: 0,
        }
    }

    /// How many rows are held.
    pub(crate) fn len(&self) -> usize {
        self.held
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.held == 0
    }

    /// The place the next row is put in.
    pub(crate) fn next_place(&self) -> Place {
        self.free.unwrap_or_else(|| Place::nth(self.slots.len))
    }

    /// The row at `place`, which may be of a row taken out: `None`, or the row put there since.
    // The face table alone reads a place that may be past.
    #[cfg(feature = "router")]
    #[inline]
    pub(crate) fn get(&self, place: Place) -> Option<&T> {
        if place.at() >= self.slots.len {
            return None;
        }
        match self.slots.get(place.at()) {
            Some(Slot::Held(row)) => Some(row),
            _ => None,
        }
    }

    /// Every row with its place, in the order of the places.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (Place, &T)> + '_ {
        (0..self.slots.len).filter_map(|at| match self.slots.get(at) {
            Some(Slot::Held(row)) => Some((Place::nth(at), row)),
            _ => None,
        })
    }
}

impl<T: Clone> Rows<T> {
    /// Put `row` in a place, and say which.
    pub(crate) fn insert(&mut self, row: T) -> Place {
        self.held += 1;
        let place = self.next_place();
        if self.free.is_none() {
            self.slots.push(Slot::Held(row));
            return place;
        }
        let slot = self.slots.get_mut(place.at()).expect("a freed place");
        let Slot::Free(before) = core::mem::replace(slot, Slot::Held(row)) else {
            unreachable!("a place on the free list holds no row");
        };
        self.free = before;
        place
    }

    /// Take the row at `place` out. The place may be given to another row from here on.
    pub(crate) fn remove(&mut self, place: Place) -> T {
        let row = self.take(place);
        if self.held == 0 {
            *self = Self::new();
        }
        row
    }

    /// [`Self::remove`], the leaves kept after the last row too.
    pub(crate) fn take(&mut self, place: Place) -> T {
        let slot = self.slots.get_mut(place.at()).expect("a place of these");
        let Slot::Held(row) = core::mem::replace(slot, Slot::Free(self.free)) else {
            unreachable!("a place named holds its row");
        };
        self.held -= 1;
        self.free = Some(place);
        row
    }

    /// The row at `place`, for writing: copied first where another version shares it.
    pub(crate) fn at_mut(&mut self, place: Place) -> &mut T {
        match self.slots.get_mut(place.at()) {
            Some(Slot::Held(row)) => row,
            _ => unreachable!("a place named holds its row"),
        }
    }
}

impl<T> Index<Place> for Rows<T> {
    type Output = T;

    fn index(&self, place: Place) -> &T {
        match self.slots.get(place.at()) {
            Some(Slot::Held(row)) => row,
            _ => unreachable!("a place named holds its row"),
        }
    }
}

impl<T> fmt::Debug for Rows<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rows")
            .field("held", &self.held)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Chains {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Chains")
            .field("chains", &self.heads.len)
            .finish_non_exhaustive()
    }
}

/// A row found by a hash: it keeps the hash, and the next row of its chain.
pub(crate) trait Chained {
    fn hash(&self) -> u32;
    fn next(&self) -> Option<Place>;
    fn set_next(&mut self, next: Option<Place>);
}

/// The chains of a hash table over [`Rows`], one row a chain on average.
///
/// The table grows by one chain at a time, splitting one that is there (linear hashing, Litwin
/// 1980), so no insertion pays for the whole table. The chains go with the last row, as the rows'
/// leaves do.
#[derive(Clone)]
pub(crate) struct Chains {
    heads: SharedVec<Option<Place>>,
    /// The bits of a hash that number a chain: one less than the least power of two no less than
    /// the chains. Kept, as every lookup asks it and only a chain added moves it.
    mask: usize,
}

impl Chains {
    pub(crate) const fn new() -> Self {
        Self {
            heads: SharedVec::new(),
            mask: 0,
        }
    }

    /// [`Rows::with_room`] for the chains of so many rows.
    #[cfg(feature = "router")]
    pub(crate) fn with_room(room: usize) -> Self {
        Self {
            heads: SharedVec::with_room(room),
            mask: 0,
        }
    }

    /// The chain of `hash`, of a table that has one.
    fn chain_of(&self, hash: u32) -> usize {
        let chain = hash as usize & self.mask;
        if chain < self.heads.len {
            chain
        } else {
            chain & (self.mask >> 1)
        }
    }

    /// The first row of the chain a row of `hash` is in.
    fn first(&self, hash: u32) -> Option<Place> {
        if self.heads.len == 0 {
            return None;
        }
        *self.heads.get(self.chain_of(hash))?
    }

    /// The row of `hash` that `is` answers for, and its place.
    pub(crate) fn find<'r, T: Chained>(
        &self,
        rows: &'r Rows<T>,
        hash: u32,
        is: impl Fn(&T) -> bool,
    ) -> Option<(Place, &'r T)> {
        let mut at = self.first(hash);
        while let Some(place) = at {
            let row = &rows[place];
            if row.hash() == hash && is(row) {
                return Some((place, row));
            }
            at = row.next();
        }
        None
    }

    /// Enter the row at `place`, which `rows` holds already.
    pub(crate) fn enter<T: Chained + Clone>(&mut self, rows: &mut Rows<T>, place: Place) {
        if self.heads.len < rows.len() {
            self.split(rows);
        }
        let chain = self.chain_of(rows[place].hash());
        self.push_front(rows, chain, place);
    }

    fn push_front<T: Chained + Clone>(&mut self, rows: &mut Rows<T>, chain: usize, place: Place) {
        let head = self.heads.get_mut(chain).expect("a chain of the table");
        rows.at_mut(place).set_next(head.replace(place));
    }

    /// Add a chain, and give it the rows that are now its own of the one chain that held them.
    fn split<T: Chained + Clone>(&mut self, rows: &mut Rows<T>) {
        let added = self.heads.len;
        self.heads.push(None);
        self.mask = self.heads.len.next_power_of_two() - 1;
        if added == 0 {
            return;
        }
        // The chain whose hashes agree with the added one's in every bit below its highest.
        let from = added ^ (1 << added.ilog2());
        let mut at = self.heads.get_mut(from).and_then(Option::take);
        while let Some(place) = at {
            let row = &rows[place];
            at = row.next();
            let chain = self.chain_of(row.hash());
            self.push_front(rows, chain, place);
        }
    }

    /// Take the row at `place` out of its chain, before `rows` lets it go.
    pub(crate) fn leave<T: Chained + Clone>(&mut self, rows: &mut Rows<T>, place: Place) {
        if rows.len() == 1 {
            *self = Self::new();
            return;
        }
        self.unlink(rows, place);
    }

    /// [`Self::leave`] for a row that [`Rows::take`] takes out: the chains stay as the leaves do.
    pub(crate) fn unlink<T: Chained + Clone>(&mut self, rows: &mut Rows<T>, place: Place) {
        let (hash, next) = (rows[place].hash(), rows[place].next());
        let mut at = self.first(hash).expect("the row is in its chain");
        if at == place {
            let chain = self.chain_of(hash);
            *self.heads.get_mut(chain).expect("a chain of the table") = next;
            return;
        }
        while let Some(after) = rows[at].next() {
            if after == place {
                rows.at_mut(at).set_next(next);
                return;
            }
            at = after;
        }
        unreachable!("the row is in its chain");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Clone, Debug, PartialEq)]
    struct Row {
        key: u32,
        next: Option<Place>,
    }

    impl Chained for Row {
        fn hash(&self) -> u32 {
            // Several keys share a hash, so that a chain is read by more than its hash.
            (self.key / 3).wrapping_mul(0x9e37_79b9)
        }
        fn next(&self) -> Option<Place> {
            self.next
        }
        fn set_next(&mut self, next: Option<Place>) {
            self.next = next;
        }
    }

    fn row(key: u32) -> Row {
        Row { key, next: None }
    }

    /// Rows put, taken and read against a plain map, through three levels of the tree, with a copy
    /// taken on the way that keeps what it held. Turned red by a turn read off another level, a
    /// place given twice, or a write that reaches a copy.
    #[test]
    fn rows_answer_as_a_map_does_and_a_copy_keeps_its_own() {
        let mut rows: Rows<u64> = Rows::new();
        let mut held: HashMap<Place, u64> = HashMap::new();
        for n in 0..3_000 {
            assert!(
                held.insert(rows.insert(n), n).is_none(),
                "a place of its own"
            );
        }
        let copy = (rows.clone(), held.clone());
        let mut gone: Vec<Place> = held.keys().copied().filter(|p| p.at() % 3 == 0).collect();
        gone.sort_by_key(|place| place.at());
        for place in &gone {
            assert_eq!(rows.remove(*place), held.remove(place).expect("held"));
        }
        assert_eq!(rows.len(), held.len());
        for n in 10_000..10_000 + gone.len() as u64 {
            let place = rows.insert(n);
            assert!(gone.contains(&place), "a place left is given first");
            held.insert(place, n);
        }
        for (place, n) in &mut held {
            *n += 1;
            *rows.at_mut(*place) += 1;
        }
        for (rows, held) in [(&rows, &held), (&copy.0, &copy.1)] {
            assert_eq!(rows.len(), held.len());
            assert!(held.iter().all(|(place, n)| rows[*place] == *n));
            let every: HashMap<Place, u64> = rows.iter().map(|(place, n)| (place, *n)).collect();
            assert_eq!(&every, held, "each once, and no free place");
        }
    }

    /// The last row that goes takes the leaves with it, and a row put after starts over.
    #[test]
    fn the_last_row_takes_the_leaves_with_it() {
        let mut rows: Rows<u64> = Rows::new();
        let places: Vec<Place> = (0..100).map(|n| rows.insert(n)).collect();
        for place in &places {
            rows.remove(*place);
        }
        assert!(rows.is_empty());
        assert!(rows.slots.root.is_none(), "no leaf is kept for no row");
        assert_eq!(rows.insert(7).at(), 0);
    }

    /// Rows taken and not removed leave their leaves and chains to the rows after them, each still in
    /// a place of its own and found. Turned red by a [`Rows::take`] or a [`Chains::unlink`] that
    /// starts over with the last row, or that loses the place it freed.
    #[test]
    fn rows_taken_leave_their_leaves_to_the_next() {
        let mut rows: Rows<Row> = Rows::new();
        let mut chains = Chains::new();
        for round in 0..3 {
            let places: Vec<Place> = (0..40)
                .map(|key| {
                    let place = rows.insert(row(key));
                    chains.enter(&mut rows, place);
                    place
                })
                .collect();
            assert_eq!(rows.slots.len, 40, "round {round} makes no row of its own");
            for (key, place) in (0..).zip(&places) {
                let found = chains.find(&rows, row(key).hash(), |held| held.key == key);
                assert_eq!(found.map(|(at, _)| at), Some(*place));
            }
            for place in places {
                chains.unlink(&mut rows, place);
                rows.take(place);
            }
            assert!(rows.is_empty() && rows.slots.root.is_some());
            assert_eq!(chains.heads.len, 40);
        }
    }

    /// Every row is found by its key and no other after each insertion and each removal, while the
    /// table grows from none past a power of two. Turned red by a split that leaves a row in the
    /// chain it was read from, or a removal that cuts a chain.
    #[test]
    fn a_row_is_found_by_its_key_as_the_table_grows_and_shrinks() {
        let mut rows: Rows<Row> = Rows::new();
        let mut chains = Chains::new();
        let mut places = HashMap::new();
        let find = |rows: &Rows<Row>, chains: &Chains, key: u32| {
            chains
                .find(rows, row(key).hash(), |held| held.key == key)
                .map(|(place, _)| place)
        };
        assert_eq!(find(&rows, &chains, 0), None, "a table of no chain");
        for key in 0..300 {
            let place = rows.insert(row(key));
            chains.enter(&mut rows, place);
            places.insert(key, place);
            for held in 0..=key {
                assert_eq!(
                    find(&rows, &chains, held),
                    Some(places[&held]),
                    "{held} at {key}"
                );
            }
            assert_eq!(
                chains.mask + 1,
                chains.heads.len.next_power_of_two(),
                "the mask at {key}"
            );
            assert_eq!(find(&rows, &chains, key + 1), None);
        }
        assert_eq!(chains.heads.len, 300, "a chain a row");
        for key in (0..300).step_by(2).chain((1..300).step_by(2)) {
            chains.leave(&mut rows, places[&key]);
            rows.remove(places.remove(&key).expect("held"));
            assert_eq!(find(&rows, &chains, key), None);
            for (held, place) in &places {
                assert_eq!(
                    find(&rows, &chains, *held),
                    Some(*place),
                    "{held} after {key}"
                );
            }
        }
        assert_eq!(chains.heads.len, 0, "the chains go with the last row");
    }
}
