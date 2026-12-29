// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router's faces by id, and by the tier each one is held in.
//!
//! Two questions are asked of the faces. Which face is this id, by every message for the face it
//! came from and the faces it goes to, and which faces does this tier hold, by every fan-out of a
//! message or a declaration into one tier. A table by id answers the first in one lookup and the
//! second only by trying every face, so a router holding 2,048 client faces visited all of them
//! for each Put a client sent, to find the mesh faces of the tier it re-forwards into
//! (`docs/router-table-snapshots.md`, section 6.6). The table keeps both in one row a face: the
//! rows of a chain have ids that hash alike, and the rows of a tier are a list in the order the
//! faces came up. The two change together in [`insert`](FaceTable::insert) and
//! [`remove`](FaceTable::remove), the only writers of the links.
//!
//! The rows are persistent ([`Rows`]): under the `snapshot` value of the `routing-table-sharing`
//! policy a version of the tables shares them with its readers, and a write of one face copies the
//! path to its row and not the whole table. What a face is at run time is no version of anything: a
//! row names its seat ([`FaceSeats`]), which every version shares.

use super::face_runtime::FaceRuntime;
use super::face_seats::{FaceSeat, FaceSeats, LeftSeat, FIRST_RUN};
use super::*;
use crate::face_marks::FaceMark;
use crate::rows::{Chained, Chains, Place, Rows};

/// A face as one version of the tables holds it: what it is at run time, which every version
/// shares, and the facts that are the version's own.
pub(super) struct Face<'a, F: FaceIo, L: RouterEngine> {
    pub(super) runtime: &'a FaceRuntime<F, L>,
    pub(super) facts: &'a RouterFaceState,
}

// Written out: a derive would ask `F: Copy`, and the face is only borrowed.
impl<F: FaceIo, L: RouterEngine> Clone for Face<'_, F, L> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: FaceIo, L: RouterEngine> Copy for Face<'_, F, L> {}

/// A face by its id and by where its row lies, which stays the same while the face is held: what is
/// kept to find the face again with no chain walked ([`FaceTable::at`]). It is the face `id`
/// whatever is said of the row, and compares and hashes as that.
#[derive(Clone, Copy, Debug)]
pub(super) struct FaceRowRef {
    pub(super) id: FaceId,
    pub(super) row: Place,
}

impl PartialEq for FaceRowRef {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for FaceRowRef {}

impl std::hash::Hash for FaceRowRef {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl std::borrow::Borrow<FaceId> for FaceRowRef {
    fn borrow(&self) -> &FaceId {
        &self.id
    }
}

#[derive(Clone)]
struct RouterFaceRow {
    id: FaceId,
    seat: FaceSeat,
    next_in_chain: Option<Place>,
    /// The rows of the tier's faces that came up before and after this one.
    before: Option<Place>,
    after: Option<Place>,
    facts: RouterFaceState,
}

/// A face's number is this node's own to give, so it is its own hash.
fn hash_of(id: FaceId) -> u32 {
    (id.0 ^ (id.0 >> u32::BITS)) as u32
}

impl Chained for RouterFaceRow {
    fn hash(&self) -> u32 {
        hash_of(self.id)
    }

    fn next(&self) -> Option<Place> {
        self.next_in_chain
    }

    fn set_next(&mut self, next: Option<Place>) {
        self.next_in_chain = next;
    }
}

#[cfg(test)]
thread_local! {
    /// How many faces this thread found by their ids, through the chains.
    pub(super) static FACES_FOUND: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The first and the last face of a tier that holds any.
#[derive(Clone, Copy, Default)]
struct TierEnds {
    first: Option<Place>,
    last: Option<Place>,
}

/// The router's faces by id and by tier. See the module documentation.
pub(super) struct FaceTable<F: FaceIo, L: RouterEngine> {
    rows: Rows<RouterFaceRow>,
    by_id: Chains,
    by_tier: RegionMap<TierEnds>,
    seats: Arc<FaceSeats<F, L>>,
}

// Written out: a derive would ask `F: Clone` and `L: Clone`, and the seats are shared.
impl<F: FaceIo, L: RouterEngine> Clone for FaceTable<F, L> {
    fn clone(&self) -> Self {
        Self {
            rows: self.rows.clone(),
            by_id: self.by_id.clone(),
            by_tier: self.by_tier.clone(),
            seats: Arc::clone(&self.seats),
        }
    }
}

impl<F: FaceIo, L: RouterEngine> FaceTable<F, L> {
    /// The table of a router that serves `regions`, with room for its first faces: a face that
    /// comes up among them, in any of the regions, takes nothing of the heap for its place here.
    pub(super) fn new(regions: &[Region]) -> Self {
        let mut table = Self {
            rows: Rows::with_room(FIRST_RUN),
            by_id: Chains::with_room(FIRST_RUN),
            by_tier: RegionMap::default(),
            seats: Arc::new(FaceSeats::new()),
        };
        table.serve(regions);
        table
    }

    /// Have room for the faces of each of `regions`, of which the table holds none.
    pub(super) fn serve(&mut self, regions: &[Region]) {
        self.by_tier = regions
            .iter()
            .map(|&region| (region, TierEnds::default()))
            .collect();
    }

    fn row(&self, id: FaceId) -> Option<(Place, &RouterFaceRow)> {
        #[cfg(test)]
        FACES_FOUND.set(FACES_FOUND.get() + 1);
        self.by_id.find(&self.rows, hash_of(id), |row| row.id == id)
    }

    fn face<'a>(&'a self, row: &'a RouterFaceRow) -> Face<'a, F, L> {
        Face {
            // SAFETY: this table is a version's, or a writer's draft of one, borrowed for as long
            // as the face is, and the seat is read off a row of it.
            runtime: unsafe { self.seats.at(row.seat) },
            facts: &row.facts,
        }
    }

    /// The face `id`.
    pub(super) fn get(&self, id: &FaceId) -> Option<Face<'_, F, L>> {
        self.row(*id).map(|(_, row)| self.face(row))
    }

    /// The face `place` names, read where its row lies. Found by its id where the row is another's:
    /// the face left, and one that came up since may have its id.
    #[inline]
    pub(super) fn at(&self, place: FaceRowRef) -> Option<Face<'_, F, L>> {
        match self.rows.get(place.row) {
            Some(row) if row.id == place.id => Some(self.face(row)),
            _ => self.get(&place.id),
        }
    }

    /// The face `id`, which the caller knows is held.
    pub(super) fn held(&self, id: FaceId) -> Face<'_, F, L> {
        self.get(&id).expect("the face is held")
    }

    /// The number a route names face `id` by, for as long as these tables or a version after them
    /// hold it.
    pub(super) fn seat_of(&self, id: &FaceId) -> Option<FaceSeat> {
        self.row(*id).map(|(_, row)| row.seat)
    }

    /// The face a route names by `seat`.
    ///
    /// # Safety
    ///
    /// The route was read from the tables this table is of, or from a version these were made
    /// from, while they were held as they are now.
    #[inline]
    pub(super) unsafe fn seated(&self, seat: FaceSeat) -> &FaceRuntime<F, L> {
        // SAFETY: the caller holds the version that keeps the route.
        unsafe { self.seats.at(seat) }
    }

    /// What this version says of face `id`, for writing: copied first if another version of the
    /// tables shares it.
    pub(super) fn get_mut(&mut self, id: &FaceId) -> Option<&mut RouterFaceState> {
        let (place, _) = self.row(*id)?;
        Some(&mut self.rows.at_mut(place).facts)
    }

    /// The faces told everything with nothing asked, each with the role it is reached under, in no
    /// stated order. A node that `answers` its faces' Interests tells none so, and no row is read:
    /// every declaration asks.
    pub(super) fn told_unasked(
        &self,
        answers: bool,
    ) -> impl Iterator<Item = (FaceId, InterestOrigin)> + '_ {
        let held = (!answers).then(|| self.iter());
        held.into_iter()
            .flatten()
            .filter_map(|(id, face)| Some((id, face.facts.told_unasked?)))
    }

    pub(super) fn contains_key(&self, id: &FaceId) -> bool {
        self.row(*id).is_some()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Every face with its id, in no stated order.
    pub(super) fn iter(&self) -> impl Iterator<Item = (FaceId, Face<'_, F, L>)> + '_ {
        self.rows.iter().map(|(_, row)| (row.id, self.face(row)))
    }

    /// Every face, in no stated order.
    pub(super) fn values(&self) -> impl Iterator<Item = Face<'_, F, L>> + '_ {
        self.iter().map(|(_, face)| face)
    }

    /// The faces of `tier` with their ids, in the order they came up. Its cost is the faces of the
    /// tier, not the faces the router holds.
    pub(super) fn of_tier(
        &self,
        tier: Region,
    ) -> impl Iterator<Item = (FaceId, Face<'_, F, L>)> + '_ {
        let mut at = self.by_tier.get(&tier).and_then(|ends| ends.first);
        std::iter::from_fn(move || {
            let row = &self.rows[at?];
            at = row.after;
            Some((row.id, self.face(row)))
        })
    }

    /// Hold face `id`, of which this version says `facts`: `make` answers what it is at run time,
    /// of where its row lies and the marks of the seat it is put in. An id is one face's for as long as it is held.
    pub(super) fn insert(
        &mut self,
        id: FaceId,
        facts: RouterFaceState,
        make: impl FnOnce(FaceRowRef, FaceMark<L::Wake>) -> FaceRuntime<F, L>,
    ) {
        assert!(!self.contains_key(&id), "the id of a face that is held");
        let row = self.rows.next_place();
        let seat = self.seats.take(|marks| make(FaceRowRef { id, row }, marks));
        // SAFETY: the seat was taken by this write, which has it until the tables hold it.
        let tier = unsafe { self.seats.at(seat) }.tier;
        let before = self.by_tier.get(&tier).and_then(|ends| ends.last);
        let place = self.rows.insert(RouterFaceRow {
            id,
            seat,
            next_in_chain: None,
            before,
            after: None,
            facts,
        });
        debug_assert_eq!(place, row, "the face was told where its row lies");
        self.by_id.enter(&mut self.rows, place);
        if let Some(before) = before {
            self.rows.at_mut(before).after = Some(place);
        }
        let ends = self.ends_of(tier);
        ends.first.get_or_insert(place);
        ends.last = Some(place);
    }

    fn ends_of(&mut self, tier: Region) -> &mut TierEnds {
        if self.by_tier.get(&tier).is_none() {
            self.by_tier.insert(tier, TierEnds::default());
        }
        self.by_tier.get_mut(&tier).expect("held or put in above")
    }

    /// Let face `id` go, from the table and from its tier, and answer what these tables said of
    /// it and its seat, which the caller gives back once no reader is left at it.
    pub(super) fn remove(&mut self, id: &FaceId) -> Option<(LeftSeat<F, L>, RouterFaceState)> {
        let (place, row) = self.row(*id)?;
        let tier = self.face(row).runtime.tier;
        // The room of a face that leaves is kept, after the last too, for the next that comes up.
        self.by_id.unlink(&mut self.rows, place);
        let row = self.rows.take(place);
        match row.before {
            Some(before) => self.rows.at_mut(before).after = row.after,
            None => self.ends_of(tier).first = row.after,
        }
        match row.after {
            Some(after) => self.rows.at_mut(after).before = row.before,
            None => self.ends_of(tier).last = row.before,
        }
        Some((LeftSeat::new(&self.seats, row.seat), row.facts))
    }
}

#[cfg(test)]
mod tests {
    use super::super::egress_tests::{client_over, zid, RoomLink};
    use super::super::test_session::TestRouter;
    use super::*;

    /// A place kept past its face names no other: neither the face whose row lies there since, nor
    /// a face of the seat. One that comes up under the id again is found, wherever its row lies.
    /// Turned red by a place read without a look at the id of the row.
    #[test]
    fn a_place_is_its_own_faces_alone() {
        let fwd = TestRouter::new(zid(0x01));
        let link = RoomLink::new(false);
        let up = |id| fwd.register(id, &client_over(&link, zid(0xA0 + id.0 as u8)));
        let read = |place: FaceRowRef| {
            let on = fwd.on_tables();
            let face = on.tables.faces.at(place);
            face.map(|face| face.runtime.place())
        };
        let (first, second) = (FaceId(1), FaceId(2));
        up(first);
        let place = fwd.on_tables().tables.faces.held(first).runtime.place();
        assert_eq!(read(place), Some(place));
        fwd.deregister(first);
        assert_eq!(read(place), None, "it left");
        up(second);
        let taken = fwd.on_tables().tables.faces.held(second).runtime.place();
        assert_eq!(taken.row, place.row, "CONTROL: its row is another's");
        assert_eq!(read(place), None, "and is not read as its own");
        up(first);
        let again = read(place).expect("the id is held again");
        assert_eq!(again.id, first);
        assert_ne!(again.row, place.row);
    }
}
