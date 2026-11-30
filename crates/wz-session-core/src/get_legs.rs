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
//! The legs of one face are chained: the face's row holds the head of its chain ([`LegChain`]),
//! each leg the row of the next leg of the same face, so an answer of a face, a Final and the
//! loss of the face walk that face's legs alone. A leg's row never moves while it is held; a row
//! a leg left is kept on a list of free rows the next leg takes before the relation grows.
//!
//! The relation is bounded by `N`: a get has at most one leg on a face, so the session holds no
//! more legs of a kind than it holds gets of that kind times the faces it may ask, which its
//! caller states as `N` and as the rows it is lent; it states no quota of its own.

use crate::bounded::{Arena, BoundedVec, LendRefused, Lent, Profile, Storage};
use crate::caps;
use crate::wire_id::RequestId;

/// The row no leg lies at: the end of a chain, or of the free rows.
const NO_ROW: u32 = u32::MAX;

/// One leg: the face it was asked of, the id its query carries to that face's peer, the get it is
/// a leg of, the Finals the face still owes it, and the row of the next leg of the same face (of
/// the next free row, for a row no leg holds, whose `finals` is `0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GetLeg<F, H> {
    face: F,
    id: RequestId,
    get: H,
    finals: u32,
    next: u32,
}

/// The head of the chain of one face's legs in one relation: a column of the face's row. A face
/// made holds none ([`Default`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegChain {
    first: u32,
}

impl Default for LegChain {
    fn default() -> Self {
        Self { first: NO_ROW }
    }
}

impl LegChain {
    /// Whether the face holds no leg in the relation.
    pub fn is_empty(&self) -> bool {
        self.first == NO_ROW
    }
}

/// Where the chain of a face's legs is found by the face's key: what a walk of every leg (a get
/// retired) reads to take a leg out of its face's chain.
pub trait LegChains<F> {
    /// The chain of face `face`'s legs, `None` for a face nothing holds a chain of, whose legs
    /// went with it.
    fn chain_of(&mut self, face: F) -> Option<&mut LegChain>;
}

/// The legs of the session's pending gets, at most `N`, each keyed by its face `F` and chained by
/// it. See the module.
pub struct GetLegs<F, H, P: Storage = Profile, const N: usize = { caps::MAX_PENDING_QUERIES }> {
    legs: BoundedVec<GetLeg<F, H>, N, P>,
    /// The first row no leg holds, below the rows' length.
    free: u32,
    /// How many legs are held.
    held: u32,
}

impl<F, H, P: Storage, const N: usize> Default for GetLegs<F, H, P, N> {
    fn default() -> Self {
        Self::over(BoundedVec::default())
    }
}

impl<F, H, P: Storage, const N: usize> GetLegs<F, H, P, N> {
    /// A relation holding no leg over the rows `legs`.
    fn over(legs: BoundedVec<GetLeg<F, H>, N, P>) -> Self {
        Self {
            legs,
            free: NO_ROW,
            held: 0,
        }
    }
}

#[cfg(feature = "alloc")]
impl<F, H, const N: usize> GetLegs<F, H, crate::bounded::OnUse, N> {
    /// An empty relation of at most `rows` legs, under `N`, taken at its first leg. Nothing is
    /// taken, so nothing is refused here: a leg past the count, or one the allocator has no room
    /// for, is refused when it is held.
    pub fn counted(rows: usize) -> Self {
        Self::over(BoundedVec::counted(rows))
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
        Ok(Self::over(arena.lend(rows)?))
    }

    /// The bytes of an arena [`Self::lent`] takes for `rows` rows. `None` past the address space.
    pub const fn arena_bytes(rows: usize) -> Option<usize> {
        Arena::table_bytes::<GetLeg<F, H>>(rows)
    }
}

impl<F: Copy + Eq, H: Copy + Eq, P: Storage, const N: usize> GetLegs<F, H, P, N> {
    /// Whether one more leg may be held: a row a leg left, or one its storage has free.
    pub fn has_room(&self) -> bool {
        self.free != NO_ROW || self.legs.free_slots() > 0
    }

    /// Hold a leg of `get` on `face`, whose chain is `chain` and whose query carries `id`,
    /// owing the face's one Final: whether it was held. A relation with no row free holds none,
    /// and the caller's get has one leg fewer.
    pub fn hold(&mut self, chain: &mut LegChain, face: F, id: RequestId, get: H) -> bool {
        self.hold_owing(chain, face, id, get, 1)
    }

    /// Hold a leg of `get` on `face`, whose chain is `chain` and whose query carries `id` to
    /// every peer the face reaches, owing a Final of each of `finals` of them (a group's members
    /// when the get is asked): whether it was held, first in the face's chain. A leg owing none is
    /// not held, as it would never end; a relation with no row free holds none.
    pub fn hold_owing(
        &mut self,
        chain: &mut LegChain,
        face: F,
        id: RequestId,
        get: H,
        finals: u32,
    ) -> bool {
        if finals == 0 {
            return false;
        }
        let leg = GetLeg {
            face,
            id,
            get,
            finals,
            next: chain.first,
        };
        let at = if let Some(row) = self.legs.get_mut(self.free as usize) {
            let at = self.free;
            self.free = row.next;
            *row = leg;
            at
        } else {
            let Ok(at) = u32::try_from(self.legs.len()) else {
                return false;
            };
            if self.legs.push(leg).is_err() {
                return false;
            }
            at
        };
        chain.first = at;
        self.held = self.held.saturating_add(1);
        true
    }

    /// The row of the leg in `chain` that `id` names, the whole id compared, and the row of the
    /// leg before it in the chain (`NO_ROW` for the first).
    fn find(&self, chain: &LegChain, id: RequestId) -> Option<(u32, u32)> {
        let mut before = NO_ROW;
        let mut at = chain.first;
        while let Some(leg) = self.legs.get(at as usize) {
            if leg.id == id {
                return Some((before, at));
            }
            before = at;
            at = leg.next;
        }
        None
    }

    /// Make `next` the leg after `before` in `chain` (the chain's first for `NO_ROW`): what
    /// takes the leg between them out of the chain.
    fn link(&mut self, chain: &mut LegChain, before: u32, next: u32) {
        match self.legs.get_mut(before as usize) {
            Some(leg) => leg.next = next,
            None => chain.first = next,
        }
    }

    /// Put the row at `at`, which no chain names any more, on the free rows.
    fn release(&mut self, at: u32) {
        if let Some(leg) = self.legs.get_mut(at as usize) {
            leg.finals = 0;
            leg.next = self.free;
            self.free = at;
            self.held = self.held.saturating_sub(1);
        }
    }

    /// The get the answer carrying `id` of the face whose chain is `chain` is for, `None` for an
    /// id no leg on that face holds.
    pub fn get_of(&self, chain: &LegChain, id: RequestId) -> Option<H> {
        self.find(chain, id)
            .and_then(|(_, at)| self.legs.get(at as usize))
            .map(|leg| leg.get)
    }

    /// A Final of the leg that `id` names on the face whose chain is `chain` came: the leg ends at
    /// the last it owes, and its get is handed back for the caller to end the leg on its row.
    /// `None` for a Final the leg owes more after, and for an id no leg on that face holds, a Final
    /// past the last among them.
    pub fn end_leg(&mut self, chain: &mut LegChain, id: RequestId) -> Option<H> {
        let (before, at) = self.find(chain, id)?;
        let leg = self.legs.get_mut(at as usize)?;
        leg.finals = leg.finals.saturating_sub(1);
        if leg.finals > 0 {
            return None;
        }
        let (get, next) = (leg.get, leg.next);
        self.link(chain, before, next);
        self.release(at);
        Some(get)
    }

    /// Let go of every leg of `get`, which its row retired, each taken out of the chain `chains`
    /// finds for its face: how many there were. No Final it is still owed is waited on.
    pub fn forget(&mut self, get: H, chains: &mut dyn LegChains<F>) -> usize {
        let mut forgot: usize = 0;
        for at in 0..self.legs.len() {
            let Some(leg) = self.legs.get(at) else {
                break;
            };
            if leg.finals == 0 || leg.get != get {
                continue;
            }
            let face = leg.face;
            let Ok(at) = u32::try_from(at) else {
                break;
            };
            if let Some(chain) = chains.chain_of(face) {
                self.unlink(chain, at);
            }
            self.release(at);
            // One a row at most, so the count stays within the rows and never saturates.
            forgot = forgot.saturating_add(1);
        }
        forgot
    }

    /// Take the leg at `at` out of `chain`, which holds it.
    fn unlink(&mut self, chain: &mut LegChain, at: u32) {
        let mut before = NO_ROW;
        let mut walk = chain.first;
        while let Some(leg) = self.legs.get(walk as usize) {
            let next = leg.next;
            if walk == at {
                self.link(chain, before, next);
                return;
            }
            before = walk;
            walk = next;
        }
    }

    /// Let go of the leg of `get` on the face whose chain is `chain` alone, whose query did not
    /// go out: how many there were, at most one.
    pub fn forget_on(&mut self, chain: &mut LegChain, get: H) -> usize {
        let mut before = NO_ROW;
        let mut at = chain.first;
        while let Some(leg) = self.legs.get(at as usize) {
            let next = leg.next;
            if leg.get == get {
                self.link(chain, before, next);
                self.release(at);
                return 1;
            }
            before = at;
            at = next;
        }
        0
    }

    /// The face whose chain is `chain` is lost and its peer sends no Final now: each leg on it is
    /// ended, its get handed to `ended` for the caller to end the leg on its row, and the chain is
    /// left empty. The legs on other faces stay.
    pub fn end_every_leg_of(&mut self, chain: &mut LegChain, mut ended: impl FnMut(H)) {
        let mut at = chain.first;
        chain.first = NO_ROW;
        while let Some(leg) = self.legs.get(at as usize) {
            let (get, next) = (leg.get, leg.next);
            ended(get);
            self.release(at);
            at = next;
        }
    }

    /// Let go of every leg on a face `gone` answers `true` of, which went with its row and its
    /// chain: no Final it is owed is waited on, and its get's row is told nothing, as the face's
    /// loss told it already.
    pub fn let_go_of(&mut self, mut gone: impl FnMut(F) -> bool) {
        for at in 0..self.legs.len() {
            let Some(leg) = self.legs.get(at) else {
                break;
            };
            if leg.finals == 0 || !gone(leg.face) {
                continue;
            }
            if let Ok(at) = u32::try_from(at) {
                self.release(at);
            }
        }
    }

    /// How many legs are held.
    pub fn len(&self) -> usize {
        self.held as usize
    }

    /// Whether no leg is held.
    pub fn is_empty(&self) -> bool {
        self.held == 0
    }
}

#[cfg(test)]
mod tests;
