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
use crate::session_tables::GetKind;
use crate::wire_id::RequestId;

/// The faces a pending get's legs are owed a Final by, a column of the get's row
/// (`crate::session_tables::PendingGetRow`): a bit for each place of the session's face table,
/// `WORDS` words of them, its caller naming the session's own queryables by one place more; and,
/// for each group the get was asked of, at most `GROUPS` of them, the Finals its members still owe,
/// counted when it was asked. A face's answer is found by the get's row, which its id names, and
/// ends a leg while that face's bit is set: no leg is held anywhere but in its get's row, so
/// nothing outlives the row.
///
/// A group is a face with a place of its own, so its count is kept by that place: a member's Final
/// takes one from its group's count, the bit clearing at the last, and a group's loss ends its
/// count alone. A place past the words, or a group past `GROUPS`, is never owed, and a leg asked
/// there is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwedLegs<const WORDS: usize, const GROUPS: usize> {
    owed: [u64; WORDS],
    groups: [GroupFinals; GROUPS],
}

/// The Finals the members of the group at `place` still owe a get: none for an entry no group
/// holds, so zero bytes are a column that owes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct GroupFinals {
    place: u16,
    finals: u16,
}

impl<const WORDS: usize, const GROUPS: usize> Default for OwedLegs<WORDS, GROUPS> {
    fn default() -> Self {
        Self::NONE
    }
}

/// The word of place `at` and its bit there, `None` past `WORDS` words.
fn owed_bit<const WORDS: usize>(at: usize) -> Option<(usize, u64)> {
    let word = at.checked_shr(u64::BITS.trailing_zeros())?;
    let shift = u32::try_from(at & (u64::BITS as usize).wrapping_sub(1)).ok()?;
    (word < WORDS).then_some((word, 1u64.checked_shl(shift)?))
}

impl<const WORDS: usize, const GROUPS: usize> OwedLegs<WORDS, GROUPS> {
    /// No leg owed.
    pub const NONE: Self = Self {
        owed: [0; WORDS],
        groups: [GroupFinals {
            place: 0,
            finals: 0,
        }; GROUPS],
    };

    /// Set the bit of place `at`: whether it was clear and could be set.
    fn set(&mut self, at: usize) -> bool {
        match owed_bit::<WORDS>(at).and_then(|(word, bit)| Some((self.owed.get_mut(word)?, bit))) {
            Some((word, bit)) if *word & bit == 0 => {
                *word |= bit;
                true
            }
            _ => false,
        }
    }

    /// Clear the bit of place `at`: whether it was set.
    fn clear(&mut self, at: usize) -> bool {
        match owed_bit::<WORDS>(at).and_then(|(word, bit)| Some((self.owed.get_mut(word)?, bit))) {
            Some((word, bit)) if *word & bit != 0 => {
                *word &= !bit;
                true
            }
            _ => false,
        }
    }

    /// The count of the group at place `at`, while it owes Finals.
    fn group_at(&mut self, at: usize) -> Option<&mut GroupFinals> {
        let place = u16::try_from(at).ok()?;
        self.groups
            .iter_mut()
            .find(|group| group.finals > 0 && group.place == place)
    }
}

/// The column of a pending get's row that names the faces its legs are owed a Final by: what the
/// session's tables ask of it, whatever the width of the engine's face table ([`OwedLegs`]).
pub trait LegColumn: Copy + Default + core::fmt::Debug {
    /// Whether the face at place `at` owes the get a Final.
    fn owes(&self, at: usize) -> bool;

    /// Whether no face owes the get anything.
    fn is_empty(&self) -> bool;

    /// The Finals the members of the group at place `at` still owe the get, `0` for a place that
    /// is no group's the get was asked of.
    fn group_finals(&self, at: usize) -> u16;

    /// The Finals a leg asked of the face at place `at` owes the get, `leg` saying what it
    /// owes: `None` for a face asked already, a place past the column, a group of no member, or a
    /// group past the column's count of groups. Nothing is changed on `None`.
    fn owe(&mut self, at: usize, leg: LegOwes) -> Option<u16>;

    /// A Final came from the face at place `at`: whether it ends one of the get's legs. A link's
    /// clears its bit; a group member's takes one from its group's count, the bit clearing at the
    /// last. A face that owes nothing ends none.
    fn answer(&mut self, at: usize) -> bool;

    /// The face at place `at` owes the get nothing from now on: its leg was not sent, or the face
    /// was lost or left. The legs it still owed: a link's one, a group's remaining count, none for
    /// a face that owed nothing.
    fn take(&mut self, at: usize) -> u16;
}

impl<const WORDS: usize, const GROUPS: usize> LegColumn for OwedLegs<WORDS, GROUPS> {
    fn owes(&self, at: usize) -> bool {
        owed_bit::<WORDS>(at)
            .is_some_and(|(word, bit)| self.owed.get(word).is_some_and(|held| held & bit != 0))
    }

    fn is_empty(&self) -> bool {
        self.owed.iter().all(|word| *word == 0)
    }

    fn group_finals(&self, at: usize) -> u16 {
        u16::try_from(at).map_or(0, |place| {
            self.groups
                .iter()
                .find(|group| group.finals > 0 && group.place == place)
                .map_or(0, |group| group.finals)
        })
    }

    fn owe(&mut self, at: usize, leg: LegOwes) -> Option<u16> {
        match leg {
            LegOwes::Final => self.set(at).then_some(1),
            LegOwes::Members(0) => None,
            LegOwes::Members(members) => {
                let place = u16::try_from(at).ok()?;
                if self.owes(at) {
                    return None;
                }
                let free = self.groups.iter().position(|group| group.finals == 0)?;
                if !self.set(at) {
                    return None;
                }
                let group = self.groups.get_mut(free)?;
                *group = GroupFinals {
                    place,
                    finals: members,
                };
                Some(members)
            }
        }
    }

    fn answer(&mut self, at: usize) -> bool {
        if !self.owes(at) {
            return false;
        }
        let last = match self.group_at(at) {
            Some(group) => {
                group.finals = group.finals.saturating_sub(1);
                group.finals == 0
            }
            None => true,
        };
        if last {
            self.clear(at);
        }
        true
    }

    fn take(&mut self, at: usize) -> u16 {
        if !self.clear(at) {
            return 0;
        }
        match self.group_at(at) {
            Some(group) => core::mem::take(&mut group.finals),
            None => 1,
        }
    }
}

/// What one leg of a get owes it: a link's or the session's own queryables' one Final, or one of
/// each of a group's members counted when the get is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegOwes {
    /// One Final.
    Final,
    /// A Final from each of this many members.
    Members(u16),
}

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

/// A relation of legs a session keeps of one kind of get, or none ([`NoLegs`]): what the session's
/// legs part ([`Legs`]) asks of each of its relations, so a session that asks no kind of get keeps
/// no table of it and no branch of it is compiled.
pub trait LegRelation<F, H> {
    /// Whether one more leg may be held.
    fn has_room(&self) -> bool;
    /// [`GetLegs::hold_owing`].
    fn hold_owing(
        &mut self,
        chain: &mut LegChain,
        face: F,
        id: RequestId,
        get: H,
        finals: u32,
    ) -> bool;
    /// [`GetLegs::forget_on`].
    fn forget_on(&mut self, chain: &mut LegChain, get: H) -> usize;
    /// [`GetLegs::forget`].
    fn forget(&mut self, get: H, chains: &mut dyn LegChains<F>) -> usize;
    /// [`GetLegs::end_every_leg_of`].
    fn end_every_leg_of(&mut self, chain: &mut LegChain, ended: impl FnMut(H));
    /// [`GetLegs::let_go_of`].
    fn let_go_of(&mut self, gone: impl FnMut(F) -> bool);
}

impl<F: Copy + Eq, H: Copy + Eq, P: Storage, const N: usize> LegRelation<F, H>
    for GetLegs<F, H, P, N>
{
    fn has_room(&self) -> bool {
        GetLegs::has_room(self)
    }

    fn hold_owing(
        &mut self,
        chain: &mut LegChain,
        face: F,
        id: RequestId,
        get: H,
        finals: u32,
    ) -> bool {
        GetLegs::hold_owing(self, chain, face, id, get, finals)
    }

    fn forget_on(&mut self, chain: &mut LegChain, get: H) -> usize {
        GetLegs::forget_on(self, chain, get)
    }

    fn forget(&mut self, get: H, chains: &mut dyn LegChains<F>) -> usize {
        GetLegs::forget(self, get, chains)
    }

    fn end_every_leg_of(&mut self, chain: &mut LegChain, ended: impl FnMut(H)) {
        GetLegs::end_every_leg_of(self, chain, ended);
    }

    fn let_go_of(&mut self, gone: impl FnMut(F) -> bool) {
        GetLegs::let_go_of(self, gone);
    }
}

/// No relation of legs, and no chain of the session's own: a session that asks no get of a kind,
/// or has no queryable of its own, holds no leg of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoLegs;

impl<F, H> LegRelation<F, H> for NoLegs {
    fn has_room(&self) -> bool {
        false
    }

    fn hold_owing(&mut self, _: &mut LegChain, _: F, _: RequestId, _: H, _: u32) -> bool {
        false
    }

    fn forget_on(&mut self, _: &mut LegChain, _: H) -> usize {
        0
    }

    fn forget(&mut self, _: H, _: &mut dyn LegChains<F>) -> usize {
        0
    }

    fn end_every_leg_of(&mut self, _: &mut LegChain, _: impl FnMut(H)) {}

    fn let_go_of(&mut self, _: impl FnMut(F) -> bool) {}
}

/// The chain of the legs a session asked of its own queryables, which no face's row holds, or
/// none ([`NoLegs`]).
pub trait OwnLegs {
    /// The chain, `None` for a session with no queryable of its own.
    fn chain(&mut self) -> Option<&mut LegChain>;
    /// The chain, read.
    fn chain_ref(&self) -> Option<&LegChain>;
}

impl OwnLegs for NoLegs {
    fn chain(&mut self) -> Option<&mut LegChain> {
        None
    }

    fn chain_ref(&self) -> Option<&LegChain> {
        None
    }
}

/// The legs a session asked of its own queryables: their chain and how their replies are read, as
/// a face reads its peer's (the key gate of the session's key-set policy).
#[derive(Default)]
pub struct OwnQueryables {
    /// The chain of the legs on the session's own queryables.
    pub chain: LegChain,
    /// How a reply of the session's own queryables is read.
    pub replies: crate::reply::ReplyReceive,
}

impl OwnLegs for OwnQueryables {
    fn chain(&mut self) -> Option<&mut LegChain> {
        Some(&mut self.chain)
    }

    fn chain_ref(&self) -> Option<&LegChain> {
        Some(&self.chain)
    }
}

/// The heads of a face's chains of legs, a column of its row: its queries' and, where the session
/// asks snapshots, its snapshots'.
pub trait LegHeads {
    /// The head of the chain of the face's query legs.
    fn queries(&mut self) -> &mut LegChain;
    /// The head of the chain of the face's snapshot legs, `None` where the session asks none.
    fn snapshots(&mut self) -> Option<&mut LegChain>;
}

/// The face table as the session's legs reach it: the heads of each face's chains, by the face's
/// key, and which key is the session's own queryables'.
pub trait LegFaces<F> {
    /// The heads a face's row holds: plain heads of chains, which borrow nothing.
    type Heads: LegHeads + 'static;
    /// The heads of face `face`'s chains, `None` for a face the table does not hold.
    fn heads_of(&mut self, face: F) -> Option<&mut Self::Heads>;
    /// Whether the table holds face `face`.
    fn holds(&self, face: F) -> bool;
    /// Whether `face` names the session's own queryables, which no row of the table is.
    fn is_own(face: F) -> bool;
}

/// Whether a leg of a get may be held on the face `face` names: a face `faces` holds, or the
/// session's own queryables. Holding or forgetting a leg is not a write of the face's peer tables:
/// a leg is the session's own ask, which no answer read off the peers' declarations depends on.
pub fn asks<F: Copy, Fs: LegFaces<F> + ?Sized>(faces: &Fs, face: F) -> bool {
    Fs::is_own(face) || faces.holds(face)
}

/// The legs of a session's gets: the relation of its queries' legs (at most `Q`), that of its
/// snapshots' (`S`, [`NoLegs`] where it asks none) and the chain of the legs on its own
/// queryables (`O`, [`NoLegs`] where it has none). Each leg is chained from its face's row
/// ([`LegHeads`], found by [`LegFaces`]); the session's state holds this as its gets' part.
pub struct Legs<F, H, P: Storage, const Q: usize, S = NoLegs, O = NoLegs> {
    /// The legs of the session's queries, under their request ids.
    pub queries: GetLegs<F, H, P, Q>,
    /// The legs of the session's snapshots, under their Interest ids.
    pub snapshots: S,
    /// The legs on the session's own queryables.
    pub own: O,
}

impl<F, H, P: Storage, const Q: usize, S: Default, O: Default> Default for Legs<F, H, P, Q, S, O> {
    fn default() -> Self {
        Self::of(GetLegs::default(), S::default(), O::default())
    }
}

impl<F, H, P: Storage, const Q: usize, S, O> Legs<F, H, P, Q, S, O> {
    /// The legs part of the relations `queries` and `snapshots` and the own chain `own`.
    pub fn of(queries: GetLegs<F, H, P, Q>, snapshots: S, own: O) -> Self {
        Self {
            queries,
            snapshots,
            own,
        }
    }
}

/// Where a walk of every leg of one relation (a get retired) finds the chain of a leg's face: in
/// the face's row, the relation's head among its heads, or the session's own chain.
struct ChainsOf<'f, Fs: ?Sized> {
    faces: &'f mut Fs,
    snapshots: bool,
    own: Option<&'f mut LegChain>,
}

impl<F: Copy, Fs: LegFaces<F> + ?Sized> LegChains<F> for ChainsOf<'_, Fs> {
    fn chain_of(&mut self, face: F) -> Option<&mut LegChain> {
        if Fs::is_own(face) {
            return self.own.as_deref_mut();
        }
        let heads = self.faces.heads_of(face)?;
        if self.snapshots {
            heads.snapshots()
        } else {
            Some(heads.queries())
        }
    }
}

impl<F, H, P, const Q: usize, S, O> Legs<F, H, P, Q, S, O>
where
    F: Copy + Eq,
    H: Copy + Eq,
    P: Storage,
    S: LegRelation<F, H>,
    O: OwnLegs,
{
    /// Forget every leg of `get`, which its row retired, each taken out of its face's chain, the
    /// face found in `faces`: no Final it is still owed is waited on. Out of line: a get's end and
    /// its cancel each reach one body of it, not a copy of both relations' walks.
    #[inline(never)]
    pub fn forget<Fs: LegFaces<F> + ?Sized>(&mut self, get: H, faces: &mut Fs) {
        self.queries.forget(
            get,
            &mut ChainsOf {
                faces: &mut *faces,
                snapshots: false,
                own: self.own.chain(),
            },
        );
        self.snapshots.forget(
            get,
            &mut ChainsOf {
                faces,
                snapshots: true,
                own: None,
            },
        );
    }

    /// The face whose heads are `heads` was lost: every leg of its chains ends, each get handed to
    /// `ended` once for each leg it had there, for the caller to end that leg on the get's row,
    /// and its chains are left empty.
    pub fn end_every_leg_of<Hd: LegHeads + ?Sized>(
        &mut self,
        heads: &mut Hd,
        mut ended: impl FnMut(H),
    ) {
        self.queries.end_every_leg_of(heads.queries(), &mut ended);
        if let Some(chain) = heads.snapshots() {
            self.snapshots.end_every_leg_of(chain, &mut ended);
        }
    }

    /// Let go of the legs on every face `gone` answers `true` of, which went with their rows and
    /// their chains: their loss ended them on their gets' rows already.
    pub fn let_go_of(&mut self, mut gone: impl FnMut(F) -> bool) {
        self.queries.let_go_of(&mut gone);
        self.snapshots.let_go_of(&mut gone);
    }

    /// Whether one more leg of a get of `kind` may be held: a row of its relation free. A session
    /// that asks no snapshot holds none.
    pub fn has_room(&self, kind: GetKind) -> bool {
        match kind {
            GetKind::Query => self.queries.has_room(),
            GetKind::Snapshot => self.snapshots.has_room(),
        }
    }

    /// Hold a leg of the get `get` of `kind` on `face`, found in `faces` (or the session's own
    /// queryables, which a query alone asks), under `rid` (a query's request id, a snapshot's
    /// Interest id), owing `finals` Finals: whether it was held, `false` for a face the table
    /// does not hold and where no row is free. One body for both kinds, the relation and the head
    /// of the face's chain picked by the kind.
    pub fn hold<Fs: LegFaces<F> + ?Sized>(
        &mut self,
        kind: GetKind,
        faces: &mut Fs,
        face: F,
        rid: RequestId,
        get: H,
        finals: u32,
    ) -> bool {
        if Fs::is_own(face) {
            return kind == GetKind::Query
                && match self.own.chain() {
                    Some(chain) => self.queries.hold_owing(chain, face, rid, get, finals),
                    None => false,
                };
        }
        let Some(heads) = faces.heads_of(face) else {
            return false;
        };
        match kind {
            GetKind::Query => self
                .queries
                .hold_owing(heads.queries(), face, rid, get, finals),
            GetKind::Snapshot => match heads.snapshots() {
                Some(chain) => self.snapshots.hold_owing(chain, face, rid, get, finals),
                None => false,
            },
        }
    }

    /// Let go of the leg of the get `get` of `kind` on `face` alone, found as [`Self::hold`]
    /// finds it, whose request or Interest did not go out: how many there were, at most one.
    pub fn forget_on<Fs: LegFaces<F> + ?Sized>(
        &mut self,
        kind: GetKind,
        faces: &mut Fs,
        face: F,
        get: H,
    ) -> usize {
        if Fs::is_own(face) {
            return match (kind, self.own.chain()) {
                (GetKind::Query, Some(chain)) => self.queries.forget_on(chain, get),
                _ => 0,
            };
        }
        let Some(heads) = faces.heads_of(face) else {
            return 0;
        };
        match kind {
            GetKind::Query => self.queries.forget_on(heads.queries(), get),
            GetKind::Snapshot => match heads.snapshots() {
                Some(chain) => self.snapshots.forget_on(chain, get),
                None => 0,
            },
        }
    }

    /// The get the reply of the session's own queryables carrying `rid` is for.
    pub fn own_get_of(&self, rid: RequestId) -> Option<H> {
        self.queries.get_of(self.own.chain_ref()?, rid)
    }

    /// The session's own queryables owe the leg `rid` names its last Final: it ends, its get
    /// handed back.
    pub fn end_own_leg(&mut self, rid: RequestId) -> Option<H> {
        let chain = self.own.chain()?;
        self.queries.end_leg(chain, rid)
    }
}

#[cfg(test)]
mod tests;
