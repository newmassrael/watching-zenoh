// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a table of the application's entities takes the id it declares each one under: a count
//! of its own, or a count it shares with the other tables of its session or of its node.
//!
//! Upstream numbers every entity of a runtime from one count (`zenoh/src/net/runtime/mod.rs` @
//! `next_id: AtomicU32::new(1), // 0 is reserved for routing core`), and zenoh-pico every entity
//! of a session from one (`vendor/zenoh-pico/src/session/utils.c` @ `zn->_entity_id = 1;`). A
//! table that numbers from a count it shares hands out no id another holder of the count hands
//! out, so a subscriber, a queryable and the aggregate declaration an Interest is answered with
//! are never declared under one id. Every count here stands one past `u32::MAX` once spent and
//! refuses from then on, where upstream's wraps (`zenoh/src/net/runtime/mod.rs` @
//! `self.next_id.fetch_add(1, Ordering::SeqCst)`) onto an id a live declaration may still hold.

#[cfg(target_has_atomic = "64")]
use core::sync::atomic::{AtomicU64, Ordering};

use crate::wire_id::{next_u32_id, EntityId};

/// Where a table numbers the entities it declares: its own count ([`OwnEntityIds`]), or a count
/// several holders share ([`SharedEntityIds`]), borrowed, or held behind the heap's shared
/// pointer where the holder has a heap. The table holds the source by value, so a table of its
/// own count is the size its count is, and one that borrows a shared count needs no heap.
pub trait EntityIdSource {
    /// The id [`Self::take`] hands out next, `None` once every one has been handed out.
    fn next(&self) -> Option<EntityId>;

    /// The next id, now handed out; `None` once every one has been.
    fn take(&mut self) -> Option<EntityId>;

    /// Give back `id`, the last id this source handed out, as one never handed out: what a
    /// declaration refused after it was numbered does, so its refusal spends no id. Where
    /// another holder of a shared count took an id after it, `id` stays spent.
    fn give_back(&mut self, id: EntityId);
}

/// A table's own count of entity ids, from 1, 0 being the routing core's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnEntityIds {
    /// The id the next take hands out: a `u64` only so that it can stand one past `u32::MAX`,
    /// which is how the count knows every id has been handed out.
    next: u64,
}

impl OwnEntityIds {
    /// Ids from 1.
    pub const fn new() -> Self {
        Self { next: 1 }
    }

    /// Ids from `next` on, or none with `None`: for a holder that carries a numbering over, and
    /// for a test that reaches the end of the space. No id is 0, so ids from 0 are ids from 1.
    pub const fn from_next(next: Option<EntityId>) -> Self {
        Self {
            next: match next {
                Some(0) => 1,
                Some(next) => next as u64,
                None => (u32::MAX as u64).saturating_add(1),
            },
        }
    }
}

impl Default for OwnEntityIds {
    fn default() -> Self {
        Self::new()
    }
}

impl EntityIdSource for OwnEntityIds {
    fn next(&self) -> Option<EntityId> {
        EntityId::try_from(self.next).ok()
    }

    fn take(&mut self) -> Option<EntityId> {
        let id = EntityIdSource::next(self)?;
        self.next = next_u32_id(self.next)?;
        Some(id)
    }

    fn give_back(&mut self, id: EntityId) {
        if self.next == u64::from(id).saturating_add(1) {
            self.next = u64::from(id);
        }
    }
}

/// A count of entity ids its holders take from through a shared borrow: the tables of one session,
/// or every link and table of a node ([`NodeIds`]).
pub trait SharedEntityIds {
    /// The id [`Self::take`] hands out next, `None` once every one has been handed out.
    fn next(&self) -> Option<EntityId>;

    /// The next id, now handed out; `None` once every one has been.
    fn take(&self) -> Option<EntityId>;

    /// Give back `id`, as [`EntityIdSource::give_back`] does: only while it is still the last id
    /// handed out.
    fn give_back(&self, id: EntityId);
}

impl<S: SharedEntityIds + ?Sized> EntityIdSource for &S {
    fn next(&self) -> Option<EntityId> {
        S::next(self)
    }

    fn take(&mut self) -> Option<EntityId> {
        S::take(self)
    }

    fn give_back(&mut self, id: EntityId) {
        S::give_back(self, id);
    }
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<S: SharedEntityIds + ?Sized> EntityIdSource for alloc::sync::Arc<S> {
    fn next(&self) -> Option<EntityId> {
        S::next(self)
    }

    fn take(&mut self) -> Option<EntityId> {
        S::take(self)
    }

    fn give_back(&mut self, id: EntityId) {
        S::give_back(self, id);
    }
}

/// The ids a node numbers its entities and its interests by, from one counter every link and
/// every table of the node takes them from (`SessionLinkActions::share_node_ids`): no two of them
/// hand out one id, and a row of the application half the node's faces share is named alike on
/// every link. zenoh's runtime issues entity and interest ids from one space
/// (`zenoh/src/net/runtime/mod.rs` @ `next_id: AtomicU32::new(1), // 0 is reserved for routing core`):
/// from 1, and here refused once every `u32` has been handed out rather than wrapped onto an id a
/// live declaration holds.
#[cfg(target_has_atomic = "64")]
#[derive(Debug)]
pub struct NodeIds {
    next: AtomicU64,
}

#[cfg(target_has_atomic = "64")]
impl NodeIds {
    /// Ids from 1.
    pub const fn new() -> Self {
        Self {
            next: AtomicU64::new(1),
        }
    }

    /// The next id, now handed out; `None` once every one has been.
    pub fn take(&self) -> Option<EntityId> {
        crate::wire_id::u32_id_taken(self.next.fetch_update(
            Ordering::Relaxed,
            Ordering::Relaxed,
            next_u32_id,
        ))
    }

    /// The next id as an Interest's, now handed out: `None` once the node's ids have reached the
    /// snapshots' ([`crate::wire_id::SNAPSHOT_INTERESTS`]), which no Interest but a snapshot's takes;
    /// the node's entities go on numbering past it.
    pub fn take_interest(&self) -> Option<crate::wire_id::InterestId> {
        crate::wire_id::u32_id_taken(self.next.fetch_update(
            Ordering::Relaxed,
            Ordering::Relaxed,
            crate::wire_id::next_interest_id,
        ))
    }

    /// The id the next [`Self::take`] hands out, `None` once every one has been handed out.
    pub fn next(&self) -> Option<EntityId> {
        u32::try_from(self.next.load(Ordering::Relaxed)).ok()
    }

    /// Hand out ids from `next` on, or none with `None`: for a test that reaches the end of the
    /// space. No id is 0, so ids from 0 are ids from 1.
    pub fn hand_out_from(&self, next: Option<EntityId>) {
        let at = match next {
            Some(next) => u64::from(next.max(1)),
            None => u64::from(u32::MAX).saturating_add(1),
        };
        self.next.store(at, Ordering::Relaxed);
    }
}

#[cfg(target_has_atomic = "64")]
impl Default for NodeIds {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_has_atomic = "64")]
impl SharedEntityIds for NodeIds {
    fn next(&self) -> Option<EntityId> {
        NodeIds::next(self)
    }

    fn take(&self) -> Option<EntityId> {
        NodeIds::take(self)
    }

    fn give_back(&self, id: EntityId) {
        // Only while no holder took an id after it: the count never moves below an id handed out.
        let _ = self.next.compare_exchange(
            u64::from(id).saturating_add(1),
            u64::from(id),
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table's own count is the `u64` it always held, so a table of its own count keeps its size.
    /// Red on an `OwnEntityIds` that holds anything beside its count.
    #[test]
    fn a_tables_own_count_is_one_u64() {
        assert_eq!(
            core::mem::size_of::<OwnEntityIds>(),
            core::mem::size_of::<u64>()
        );
        assert_eq!(
            core::mem::align_of::<OwnEntityIds>(),
            core::mem::align_of::<u64>()
        );
    }

    /// Red on an own count that starts anywhere but 1, wraps past its last id, or reads ids from
    /// 0 as ids from 0.
    #[test]
    fn an_own_count_hands_out_from_one_to_its_last_id_and_then_nothing() {
        let mut ids = OwnEntityIds::new();
        assert_eq!(ids.next(), Some(1));
        assert_eq!(ids.take(), Some(1));
        assert_eq!(ids.take(), Some(2));
        let mut last = OwnEntityIds::from_next(Some(u32::MAX));
        assert_eq!(last.take(), Some(u32::MAX));
        assert_eq!(last.take(), None);
        assert_eq!(last.next(), None, "a spent count stays spent");
        assert_eq!(OwnEntityIds::from_next(None).next(), None);
        assert_eq!(OwnEntityIds::from_next(Some(0)).next(), Some(1));
    }

    /// An id given back is handed out again only while it is the last one handed out. Red on a
    /// `give_back` that moves the count back past an id taken after it.
    #[test]
    fn an_own_count_takes_back_its_last_id_alone() {
        let mut ids = OwnEntityIds::new();
        let first = ids.take().expect("an id");
        let second = ids.take().expect("an id");
        ids.give_back(first);
        assert_eq!(
            ids.next(),
            Some(3),
            "an id that is not the last stays spent"
        );
        ids.give_back(second);
        assert_eq!(ids.take(), Some(second), "the last id is handed out again");
        let mut spent = OwnEntityIds::from_next(Some(u32::MAX));
        let last = spent.take().expect("the last id");
        spent.give_back(last);
        assert_eq!(
            spent.take(),
            Some(u32::MAX),
            "the last u32 is given back too"
        );
    }

    /// Red on a `NodeIds::new` that starts anywhere but 1 (0 is the routing core's).
    #[cfg(target_has_atomic = "64")]
    #[test]
    fn a_node_hands_out_its_ids_from_one() {
        let ids = NodeIds::new();
        assert_eq!(ids.next(), Some(1));
        assert_eq!(ids.take(), Some(1));
        assert_eq!(ids.take(), Some(2));
        assert_eq!(ids.next(), Some(3));
    }

    /// Red on a `hand_out_from` whose `None` arm leaves an id to take, or whose `Some(0)`
    /// hands out 0.
    #[cfg(target_has_atomic = "64")]
    #[test]
    fn a_node_hands_out_its_last_id_and_then_nothing() {
        let ids = NodeIds::new();
        ids.hand_out_from(Some(u32::MAX));
        assert_eq!(ids.take(), Some(u32::MAX));
        assert_eq!(ids.take(), None);
        assert_eq!(ids.next(), None, "a spent space stays spent");
        ids.hand_out_from(None);
        assert_eq!(ids.take(), None);
        ids.hand_out_from(Some(0));
        assert_eq!(ids.take(), Some(1), "ids from 0 are ids from 1");
    }

    /// A node hands out no Interest an id of the snapshots' range, while its entities go on
    /// numbering into it. Red on a `take_interest` that takes as `take` does.
    #[cfg(target_has_atomic = "64")]
    #[test]
    fn a_node_hands_out_no_interest_a_snapshots_id() {
        let ids = NodeIds::new();
        let first = crate::wire_id::SNAPSHOT_INTERESTS;
        ids.hand_out_from(Some(first - 1));
        assert_eq!(ids.take_interest(), Some(first - 1));
        assert_eq!(
            ids.take_interest(),
            None,
            "the snapshots' first id is refused"
        );
        assert_eq!(ids.next(), Some(first), "and the counter did not move");
        assert_eq!(ids.take(), Some(first), "an entity takes it");
        assert_eq!(ids.take_interest(), None);
    }

    /// Two holders that borrow one node's count hand out no id alike, and an id one gives back
    /// after the other took one stays spent. Red on a borrow that numbers from a count of its own,
    /// or on a `give_back` that moves the node's count below an id handed out.
    #[cfg(target_has_atomic = "64")]
    #[test]
    fn two_holders_of_one_node_count_hand_out_no_id_alike() {
        let node = NodeIds::new();
        let (mut subscribers, mut queryables) = (&node, &node);
        let first = EntityIdSource::take(&mut subscribers).expect("an id");
        let second = EntityIdSource::take(&mut queryables).expect("an id");
        assert_ne!(first, second);
        EntityIdSource::give_back(&mut subscribers, first);
        assert_eq!(
            node.next(),
            Some(3),
            "an id another holder took after stays spent"
        );
        EntityIdSource::give_back(&mut queryables, second);
        assert_eq!(EntityIdSource::next(&subscribers), Some(second));
        assert_eq!(EntityIdSource::take(&mut subscribers), Some(second));
    }
}
