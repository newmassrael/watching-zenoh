// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router's faces by id, and by the tier each one is held in.
//!
//! Two questions are asked of the faces. Which face is this id, by every message for the face it
//! came from and the faces it goes to, and which faces does this tier hold, by every fan-out of a
//! message or a declaration into one tier. A map by id answers the first in one lookup and the
//! second only by trying every face, so a router holding 2,048 client faces visited all of them
//! for each Put a client sent, to find the mesh faces of the tier it re-forwards into
//! (`docs/router-table-snapshots.md`, section 6.6). The table keeps both: the map by id, and for
//! each tier a bit of each of its faces' ids, [`RUN`] ids a word ([`TierFaces`]), and the two change
//! together in [`insert`](FaceTable::insert) and [`remove`](FaceTable::remove), the only writers of
//! the bits, so a tier cannot hold a face the map does not or miss one it does.
//!
//! A face's facts lie in the map's own entry, and a tier takes a block for a run of ids and not for
//! a face, so a face that comes up takes one block of this table.
//!
//! Both are persistent ([`PersistentMap`]): under the `snapshot` value of the
//! `routing-table-sharing` policy a version of the tables shares them with its readers, and a
//! write of one face copies the path to it and not the whole map.
//!
//! A face's tier is fixed when it is inserted: nothing writes `RouterFaceState::tier` afterwards,
//! and [`get_mut`](FaceTable::get_mut) is for the face's other facts. A face that changes tier is
//! removed and inserted again.

use super::*;
use crate::persistent_map::{AssignedHere, AssignedKeyMap, Iter};
use std::ops::Index;

/// How many ids in a row one word of a tier holds a bit of.
const RUN: u64 = u64::BITS as u64;

/// A run of [`RUN`] ids in a row, by its place among the runs: made of ids this node gives out, as
/// they are ([`AssignedHere`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct IdRun(u64);

impl AssignedHere for IdRun {}

/// The faces of one tier: a bit an id, in a word for each run of ids that has one.
#[derive(Clone, Default)]
struct TierFaces(AssignedKeyMap<IdRun, u64>);

impl TierFaces {
    /// The run `id` lies in, and its bit there.
    fn place(id: FaceId) -> (IdRun, u64) {
        (IdRun(id.0 / RUN), 1 << (id.0 % RUN))
    }

    fn insert(&mut self, id: FaceId) {
        let (run, bit) = Self::place(id);
        *self.0.get_mut_or_default(run) |= bit;
    }

    /// Take `id`'s bit away, and its run's word with the last of them.
    fn remove(&mut self, id: FaceId) {
        let (run, bit) = Self::place(id);
        let _ = self.0.edit_or_remove(&run, |ids| {
            *ids &= !bit;
            *ids != 0
        });
    }

    /// The ids held, the runs in no stated order.
    fn iter(&self) -> impl Iterator<Item = FaceId> + '_ {
        self.0.iter().flat_map(|(run, ids)| {
            let (first, mut left) = (run.0 * RUN, *ids);
            std::iter::from_fn(move || {
                let at = (left != 0).then(|| left.trailing_zeros())?;
                left &= left - 1;
                Some(FaceId(first + u64::from(at)))
            })
        })
    }
}

/// The router's faces by id and by tier. Keyed by the face numbers the accept loop gives out, so
/// hashed by their own bits: every message a face brings looks its face up here.
#[derive(Clone)]
pub(super) struct FaceTable<F: FaceIo, L: RouterEngine> {
    /// Every face, by id.
    all: AssignedKeyMap<FaceId, RouterFaceState<F, L>>,
    /// The ids of the faces of each tier.
    by_tier: RegionMap<TierFaces>,
}

impl<F: FaceIo, L: RouterEngine> Default for FaceTable<F, L> {
    fn default() -> Self {
        Self {
            all: AssignedKeyMap::default(),
            by_tier: RegionMap::default(),
        }
    }
}

impl<F: FaceIo, L: RouterEngine> FaceTable<F, L> {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// The face `id`.
    pub(super) fn get(&self, id: &FaceId) -> Option<&RouterFaceState<F, L>> {
        self.all.get(id)
    }

    /// The face `id`, for writing any fact of it but its tier (see the module): copied first if
    /// another version of the tables shares it.
    pub(super) fn get_mut(&mut self, id: &FaceId) -> Option<&mut RouterFaceState<F, L>> {
        self.all.get_mut(id)
    }

    pub(super) fn contains_key(&self, id: &FaceId) -> bool {
        self.all.contains_key(id)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Every face with its id, in no stated order.
    pub(super) fn iter(&self) -> Iter<'_, FaceId, RouterFaceState<F, L>> {
        self.all.iter()
    }

    /// Every face, in no stated order.
    pub(super) fn values(&self) -> impl Iterator<Item = &RouterFaceState<F, L>> + '_ {
        self.all.values()
    }

    /// The faces of `tier` with their ids, in no stated order. Its cost is the faces of the tier,
    /// not the faces the router holds.
    pub(super) fn of_tier(
        &self,
        tier: Region,
    ) -> impl Iterator<Item = (FaceId, &RouterFaceState<F, L>)> + '_ {
        self.by_tier.get(&tier).into_iter().flat_map(move |ids| {
            ids.iter().map(move |id| {
                let state = self.all.get(&id).expect(
                    "a face of a tier is a face of the table (insert and remove keep both)",
                );
                (id, state)
            })
        })
    }

    /// Hold `state` as face `id`, in the tier it names; the face `id` held before, if any, leaves
    /// its tier.
    pub(super) fn insert(
        &mut self,
        id: FaceId,
        state: RouterFaceState<F, L>,
    ) -> Option<RouterFaceState<F, L>> {
        let tier = state.tier;
        let before = self.all.insert(id, state);
        if let Some(before) = &before {
            self.leave_tier(id, before.tier);
        }
        match self.by_tier.get_mut(&tier) {
            Some(ids) => ids.insert(id),
            None => {
                let mut ids = TierFaces::default();
                ids.insert(id);
                self.by_tier.insert(tier, ids);
            }
        }
        before
    }

    /// Let face `id` go, from the table and from its tier.
    pub(super) fn remove(&mut self, id: &FaceId) -> Option<RouterFaceState<F, L>> {
        let state = self.all.remove(id)?;
        self.leave_tier(*id, state.tier);
        Some(state)
    }

    fn leave_tier(&mut self, id: FaceId, tier: Region) {
        if let Some(ids) = self.by_tier.get_mut(&tier) {
            ids.remove(id);
        }
    }
}

/// `faces[&id]`, as a map's: the face `id` holds, and a panic for one it does not.
impl<F: FaceIo, L: RouterEngine> Index<&FaceId> for FaceTable<F, L> {
    type Output = RouterFaceState<F, L>;

    fn index(&self, id: &FaceId) -> &RouterFaceState<F, L> {
        self.get(id).expect("the table holds the face")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tier gives back the ids it holds and no other, at both ends of a run and past the first,
    /// and lets a run's word go with its last id. Turned red by a bit or a run read off another
    /// place than the one it was written in, or by a word kept with no id in it.
    #[test]
    fn a_tier_holds_the_ids_put_in_it_and_no_other() {
        let ids = [0, 1, RUN - 1, RUN, 5 * RUN + 7].map(FaceId);
        let mut tier = TierFaces::default();
        for id in ids {
            tier.insert(id);
            tier.insert(id);
        }
        let held = |tier: &TierFaces| {
            let mut held: Vec<u64> = tier.iter().map(|id| id.0).collect();
            held.sort_unstable();
            held
        };
        assert_eq!(held(&tier), ids.map(|id| id.0));
        let before = tier.clone();
        tier.remove(FaceId(RUN));
        tier.remove(FaceId(2));
        assert_eq!(held(&tier), [0, 1, RUN - 1, 5 * RUN + 7]);
        assert_eq!(
            held(&before),
            ids.map(|id| id.0),
            "a version that shares it"
        );
        for id in ids {
            tier.remove(id);
        }
        assert!(tier.0.is_empty(), "no word is kept with no id in it");
    }
}
