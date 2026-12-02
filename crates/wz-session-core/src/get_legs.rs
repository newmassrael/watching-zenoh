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

use crate::bounded::slot::{self, Branded, Column, ColumnMut, Place, Places};
use crate::bounded::{Arena, BoundedVec, LendRefused, Lent, Profile, Storage};
use crate::caps;
use crate::session_tables::GetKind;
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
        Self::places_of::<N>(at, rows, count)
    }

    /// [`Self::places`] for a relation whose rows are fewer than its bound: a region keeps `ROWS`
    /// of them, a [`GetLegsRows`] of `ROWS`, and a plan lends it at most `ROWS`. What lets
    /// relations of legs of several kinds be one type, each held to its own kind's rows.
    pub const fn places_of<const ROWS: usize>(
        at: usize,
        rows: usize,
        count: crate::bounded::RowCount,
    ) -> crate::bounded::RegionLines<GET_LEGS_LINES> {
        const {
            assert!(
                ROWS <= N,
                "a relation is laid out no more rows than its bound"
            );
        }
        crate::bounded::RegionLines::EMPTY.seq(
            crate::bounded::SeqPlace::of_room::<GetLeg<F, H>, ROWS>(
                at.wrapping_add(core::mem::offset_of!(Self, legs)),
                rows.wrapping_add(core::mem::offset_of!(GetLegsRows<F, H, ROWS>, legs)),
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

    /// Run `body` over the legs' rows, each row a place of one scope (`crate::bounded::slot`): a
    /// row number is tested against the rows once, where the operation takes it in, and every read
    /// by the place that test handed back is made with no test.
    #[inline(always)]
    fn rows<R>(&mut self, body: impl for<'id> FnOnce(Rows<'_, 'id, F, H>) -> R) -> R {
        let Self { legs, free, held } = self;
        slot::over_mut(legs, |scope, legs| {
            body(Rows {
                scope,
                legs,
                free,
                held,
            })
        })
    }

    /// The get the answer carrying `id` of the face whose chain is `chain` is for, `None` for an
    /// id no leg on that face holds.
    pub fn get_of(&self, chain: &LegChain, id: RequestId) -> Option<H> {
        slot::over(&self.legs, |scope, legs| {
            find(scope, legs, chain, id).map(|(_, at)| legs.at(at).get)
        })
    }

    /// A Final of the leg that `id` names on the face whose chain is `chain` came: the leg ends at
    /// the last it owes, and its get is handed back for the caller to end the leg on its row.
    /// `None` for a Final the leg owes more after, and for an id no leg on that face holds, a Final
    /// past the last among them. Out of line: each relation's callers reach one body of the walk,
    /// not a copy of it at each.
    #[inline(never)]
    pub fn end_leg(&mut self, chain: &mut LegChain, id: RequestId) -> Option<H> {
        self.rows(|mut rows| {
            let (before, at) = rows.find(chain, id)?;
            let leg = rows.legs.at_mut(at);
            leg.finals = leg.finals.saturating_sub(1);
            if leg.finals > 0 {
                return None;
            }
            let (get, next) = (leg.get, leg.next);
            rows.link(chain, before, next);
            rows.release(at);
            Some(get)
        })
    }

    /// Let go of every leg of `get`, which its row retired, each taken out of the chain `chains`
    /// finds for its face: how many there were. No Final it is still owed is waited on.
    pub fn forget(&mut self, get: H, chains: &mut dyn LegChains<F>) -> usize {
        self.rows(|mut rows| {
            let mut forgot: usize = 0;
            for at in rows.scope.iter() {
                let leg = rows.legs.at(at);
                if leg.finals == 0 || leg.get != get {
                    continue;
                }
                if let Some(chain) = chains.chain_of(leg.face) {
                    rows.unlink(chain, at);
                }
                rows.release(at);
                // One a row at most, so the count stays within the rows and never saturates.
                forgot = forgot.saturating_add(1);
            }
            forgot
        })
    }

    /// Let go of the leg of `get` on the face whose chain is `chain` alone, whose query did not
    /// go out: how many there were, at most one. Out of line, as [`Self::end_leg`] is.
    #[inline(never)]
    pub fn forget_on(&mut self, chain: &mut LegChain, get: H) -> usize {
        self.rows(|mut rows| {
            let mut before = None;
            let mut walk = rows.scope.admit(Place::new(chain.first));
            while let Some(at) = walk {
                let leg = rows.legs.at(at);
                let next = leg.next;
                if leg.get == get {
                    rows.link(chain, before, next);
                    rows.release(at);
                    return 1;
                }
                before = Some(at);
                walk = rows.scope.admit(Place::new(next));
            }
            0
        })
    }

    /// The face whose chain is `chain` is lost and its peer sends no Final now: each leg on it is
    /// ended, its get handed to `ended` for the caller to end the leg on its row, and the chain is
    /// left empty. The legs on other faces stay. Out of line, as [`Self::end_leg`] is: a lost face
    /// walks both relations' chains through one body.
    #[inline(never)]
    pub fn end_every_leg_of(&mut self, chain: &mut LegChain, mut ended: impl FnMut(H)) {
        let first = core::mem::replace(&mut chain.first, NO_ROW);
        self.rows(|mut rows| {
            let mut walk = rows.scope.admit(Place::new(first));
            while let Some(at) = walk {
                let leg = rows.legs.at(at);
                let (get, next) = (leg.get, leg.next);
                ended(get);
                rows.release(at);
                walk = rows.scope.admit(Place::new(next));
            }
        });
    }

    /// Let go of every leg on a face `gone` answers `true` of, which went with its row and its
    /// chain: no Final it is owed is waited on, and its get's row is told nothing, as the face's
    /// loss told it already.
    pub fn let_go_of(&mut self, mut gone: impl FnMut(F) -> bool) {
        self.rows(|mut rows| {
            for at in rows.scope.iter() {
                let leg = rows.legs.at(at);
                if leg.finals == 0 || !gone(leg.face) {
                    continue;
                }
                rows.release(at);
            }
        });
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

/// The legs' rows of one operation of a [`GetLegs`]: the places of its scope, the rows as a column
/// of it, and the relation's free rows and count. A leg's `next` and a chain's `first` are row
/// numbers kept across calls ([`Place`]s), each admitted to the scope where a walk reaches it, and
/// `NO_ROW`, past every row, is admitted to none: the end of a chain.
struct Rows<'r, 'id, F, H> {
    scope: Places<'id>,
    legs: ColumnMut<'r, 'id, GetLeg<F, H>>,
    free: &'r mut u32,
    held: &'r mut u32,
}

/// The leg in `chain` that `id` names, the whole id compared, and the leg before it in the chain
/// (`None` for the first).
fn find<'id, F, H>(
    scope: Places<'id>,
    legs: Column<'_, 'id, GetLeg<F, H>>,
    chain: &LegChain,
    id: RequestId,
) -> Option<(Option<Branded<'id>>, Branded<'id>)> {
    let mut before = None;
    let mut walk = scope.admit(Place::new(chain.first));
    while let Some(at) = walk {
        let leg = legs.at(at);
        if leg.id == id {
            return Some((before, at));
        }
        before = Some(at);
        walk = scope.admit(Place::new(leg.next));
    }
    None
}

impl<'id, F, H> Rows<'_, 'id, F, H> {
    /// [`find`] in these rows.
    fn find(
        &self,
        chain: &LegChain,
        id: RequestId,
    ) -> Option<(Option<Branded<'id>>, Branded<'id>)> {
        find(self.scope, self.legs.as_column(), chain, id)
    }

    /// Make `next` the leg after `before` in `chain` (the chain's first for `None`): what takes
    /// the leg between them out of the chain.
    fn link(&mut self, chain: &mut LegChain, before: Option<Branded<'id>>, next: u32) {
        match before {
            Some(before) => self.legs.at_mut(before).next = next,
            None => chain.first = next,
        }
    }

    /// Take the leg at `at` out of `chain`, which holds it.
    fn unlink(&mut self, chain: &mut LegChain, at: Branded<'id>) {
        let mut before = None;
        let mut walk = self.scope.admit(Place::new(chain.first));
        while let Some(here) = walk {
            let next = self.legs.at(here).next;
            if here == at {
                self.link(chain, before, next);
                return;
            }
            before = Some(here);
            walk = self.scope.admit(Place::new(next));
        }
    }

    /// Put the row at `at`, which no chain names any more, on the free rows.
    fn release(&mut self, at: Branded<'id>) {
        let leg = self.legs.at_mut(at);
        leg.finals = 0;
        leg.next = *self.free;
        *self.free = at.get();
        *self.held = self.held.saturating_sub(1);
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
