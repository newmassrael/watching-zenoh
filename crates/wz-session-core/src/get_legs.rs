// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The legs of the gets a session holds pending, one relation for the session: for each leg the
//! face it was asked of, the id that face's peer answers it under, the get it is a leg of (a row
//! of the session's tables) and the Finals the face still owes it.
//!
//! What a get is (the key its replies must intersect, its consolidation, its deadline, its
//! callback, how many of its legs still owe a Final) is its row's. A leg holds only what its face
//! alone can say: which of its peer's answers names which get, and how many Finals the face still
//! owes: one for a link or the session's own queryables, one for each member a group holds when
//! the get is asked. A leg is ended by its last Final or by the loss of its face, and handed back
//! for the caller to end on the get's row, which counts legs and not Finals; a get its row retires
//! before that is forgotten here. How a face reads its peer's Responses (its key gate and shared
//! memory) is the face's, not a leg's ([`crate::reply::ReplyReceive`]).
//!
//! The relation is bounded by `N`: a get has at most one leg on a face, so the session holds no
//! more legs of a kind than it holds gets of that kind times the faces it may ask, which its
//! caller states as `N` and as the rows it is lent; it states no quota of its own.

use crate::bounded::{Arena, BoundedVec, LendRefused, Lent, Profile, Storage};
use crate::caps;
use crate::wire_id::RequestId;

/// One leg: the face it was asked of, the id its query carries to that face's peer, the get it is
/// a leg of, and the Finals the face still owes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GetLeg<F, H> {
    face: F,
    id: RequestId,
    get: H,
    finals: u32,
}

/// The legs of the session's pending gets, at most `N`, each keyed by its face `F`. See the
/// module.
pub struct GetLegs<F, H, P: Storage = Profile, const N: usize = { caps::MAX_PENDING_QUERIES }> {
    legs: BoundedVec<GetLeg<F, H>, N, P>,
}

impl<F, H, P: Storage, const N: usize> Default for GetLegs<F, H, P, N> {
    fn default() -> Self {
        Self {
            legs: BoundedVec::default(),
        }
    }
}

#[cfg(feature = "alloc")]
impl<F, H, const N: usize> GetLegs<F, H, crate::bounded::OnUse, N> {
    /// An empty relation of at most `rows` legs, under `N`, taken at its first leg. Nothing is
    /// taken, so nothing is refused here: a leg past the count, or one the allocator has no room
    /// for, is refused when it is held.
    pub fn counted(rows: usize) -> Self {
        Self {
            legs: BoundedVec::counted(rows),
        }
    }
}

/// The rows of a [`GetLegs`] of the region policy, which a region lays out beside it: its legs',
/// at the relation's bound `N`.
pub struct GetLegsRows<F, H, const N: usize = { caps::MAX_PENDING_QUERIES }> {
    legs: [core::mem::MaybeUninit<GetLeg<F, H>>; N],
}

// SAFETY: the rows are `MaybeUninit`, valid as any bytes, holding no value until placed.
unsafe impl<F, H, const N: usize> crate::bounded::ZeroEmpty for GetLegsRows<F, H, N> {}

/// The lines a region's description holds for one [`GetLegs`] of the region policy: its legs'
/// rows. A leg keeps no key, so the relation holds no handle to the region's key arena.
pub const GET_LEGS_LINES: usize = 1;

impl<F, H, P: crate::bounded::LaidOut, const N: usize> GetLegs<F, H, P, N> {
    /// The description of a relation at `at` and, in a region, its [`GetLegsRows`] at `rows`:
    /// the line of its legs' rows, lent by a plan the rows `count` states, at most `N`. The
    /// relation states no quota of its own (see the module), so nothing holds it to the session's
    /// limits after.
    pub const fn places(
        at: usize,
        rows: usize,
        count: crate::bounded::RowCount,
    ) -> crate::bounded::RegionLines<GET_LEGS_LINES> {
        crate::bounded::RegionLines::EMPTY.seq(
            crate::bounded::SeqPlace::of_room::<GetLeg<F, H>, N>(
                at.wrapping_add(core::mem::offset_of!(Self, legs)),
                rows.wrapping_add(core::mem::offset_of!(GetLegsRows<F, H, N>, legs)),
            )
            .counted(count),
        )
    }
}

impl<F, H, const N: usize> GetLegs<F, H, Lent, N> {
    /// An empty relation whose legs are `rows` rows lent from `arena`, at most `N`.
    /// Refused, taking nothing, past that ceiling or past what the arena has left.
    pub fn lent(arena: &mut Arena, rows: usize) -> Result<Self, LendRefused> {
        Ok(Self {
            legs: arena.lend(rows)?,
        })
    }

    /// The bytes of an arena [`Self::lent`] takes for `rows` rows. `None` past the address space.
    pub const fn arena_bytes(rows: usize) -> Option<usize> {
        Arena::table_bytes::<GetLeg<F, H>>(rows)
    }
}

impl<F: Copy + Eq, H: Copy + Eq, P: Storage, const N: usize> GetLegs<F, H, P, N> {
    /// Whether one more leg may be held: a row its storage has free.
    pub fn has_room(&self) -> bool {
        self.legs.free_slots() > 0
    }

    /// Hold a leg of `get` on `face`, whose query carries `id`, owing the face's one Final:
    /// whether it was held. A relation with no row free holds none, and the caller's get has one
    /// leg fewer.
    pub fn hold(&mut self, face: F, id: RequestId, get: H) -> bool {
        self.hold_owing(face, id, get, 1)
    }

    /// Hold a leg of `get` on `face`, whose query carries `id` to every peer the face reaches,
    /// owing a Final of each of `finals` of them (a group's members when the get is asked):
    /// whether it was held. A leg owing none is not held, as it would never end; a relation with
    /// no row free holds none.
    pub fn hold_owing(&mut self, face: F, id: RequestId, get: H, finals: u32) -> bool {
        finals > 0
            && self
                .legs
                .push(GetLeg {
                    face,
                    id,
                    get,
                    finals,
                })
                .is_ok()
    }

    /// The row of the leg on `face` that `id` names, the whole id compared.
    fn row_of(&self, face: F, id: RequestId) -> Option<usize> {
        self.legs
            .iter()
            .position(|leg| leg.face == face && leg.id == id)
    }

    /// The get the answer of `face`'s peer carrying `id` is for, `None` for an id no leg on
    /// that face holds.
    pub fn get_of(&self, face: F, id: RequestId) -> Option<H> {
        self.row_of(face, id)
            .and_then(|at| self.legs.get(at))
            .map(|leg| leg.get)
    }

    /// A Final of the leg on `face` that `id` names came: the leg ends at the last it owes, and
    /// its get is handed back for the caller to end the leg on its row. `None` for a Final the leg
    /// owes more after, and for an id no leg on that face holds, a Final past the last among them.
    pub fn end_leg(&mut self, face: F, id: RequestId) -> Option<H> {
        let at = self.row_of(face, id)?;
        let leg = self.legs.get_mut(at)?;
        leg.finals = leg.finals.saturating_sub(1);
        if leg.finals > 0 {
            return None;
        }
        Some(self.legs.remove(at).get)
    }

    /// Let go of every leg of `get`, which its row retired: how many there were. No Final it is
    /// still owed is waited on.
    pub fn forget(&mut self, get: H) -> usize {
        let before = self.legs.len();
        self.legs.retain(|leg| leg.get != get);
        before.saturating_sub(self.legs.len())
    }

    /// Let go of the leg of `get` on `face` alone, whose query did not go out: how many there
    /// were, at most one.
    pub fn forget_on(&mut self, face: F, get: H) -> usize {
        let before = self.legs.len();
        self.legs.retain(|leg| leg.face != face || leg.get != get);
        before.saturating_sub(self.legs.len())
    }

    /// `face` is lost and its peer sends no Final now: each leg on it is ended, its get handed to
    /// `ended` for the caller to end the leg on its row. The legs on other faces stay.
    pub fn end_every_leg_of(&mut self, face: F, mut ended: impl FnMut(H)) {
        self.legs.retain(|leg| {
            if leg.face != face {
                return true;
            }
            ended(leg.get);
            false
        });
    }

    /// Let go of every leg on a face `gone` answers `true` of, which went with its tables: no
    /// Final it is owed is waited on, and its get's row is told nothing, as the face's loss told it
    /// already.
    pub fn let_go_of(&mut self, mut gone: impl FnMut(F) -> bool) {
        self.legs.retain(|leg| !gone(leg.face));
    }

    /// How many legs are held.
    pub fn len(&self) -> usize {
        self.legs.len()
    }

    /// Whether no leg is held.
    pub fn is_empty(&self) -> bool {
        self.legs.is_empty()
    }
}

#[cfg(test)]
mod tests;
