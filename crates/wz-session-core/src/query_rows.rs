// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of the queries a session answers, one for each query from its Request's arrival
//! until its Final leaves, held by the dispatch the Request arrived by, by the calls of the
//! queryables it reached and by the keeps of programs. A table of them is the session's one
//! reservation for its queries, `MAX_PENDING_FINALS` rows of the policy its engine names: no
//! allocator is needed, so an engine without one keeps the same rows as one with a heap. Where
//! a row's answer goes is the engine's (the query plane, `query_plane`, where it has one).

use crate::bounded::{BoundedVec, SeqsGrow, Static, Storage};
use crate::caps;
use crate::limits::MaxPendingFinalsHeld;
use crate::reply_acceptance::ReplyKeyExpr;
use crate::reply_stage::RequestFinals;
use crate::sample::QosLevel;
use crate::wire_dialect::WireDialect;
use crate::wire_id::RequestId;

/// One query the session answers, from its Request's arrival until its Final leaves: held by the
/// dispatch it arrived by, by each queryable's call and by each keep of a program, owing its Final
/// once its dispatch says so, which leaves when the last of them lets go. Sixteen bytes, what each
/// reply to the query is built from among them, so a reply finds it by the query's own id from
/// whichever thread makes it ([`FinalHolds::answer_of`]).
pub struct FinalHold {
    /// The generation of the link the Request came on, as its low bits ([`generation_key`]).
    generation: u32,
    rid: RequestId,
    /// Where the query's replies and Final go, as its engine resolved it when the Request arrived:
    /// the place of the face or of the group it came by ([`FinalHolds::place_of`]). The
    /// generation names the session of that place the Request came on, which its answer is for.
    at: u16,
    /// The calls of queryables and the keeps of programs that hold the query.
    holds: u16,
    /// Where the query stands: held by the dispatch it arrived by, by its calls and keeps alone,
    /// or past them with its Final owed to its link.
    stage: Stage,
    /// The query's QoS, which each reply to it takes, written as its queryables are about to be
    /// asked ([`FinalHolds::answering`]).
    qos: QosLevel,
    /// The QoS of the Final the query owes, where `marks` says it owes one.
    due: QosLevel,
    /// What else the row tells of its query, a bit each.
    marks: Marks,
}

impl FinalHold {
    /// The QoS of the Final the query owes, once it owes one.
    fn owed(&self) -> Option<QosLevel> {
        self.marks.has(Marks::OWES).then_some(self.due)
    }

    /// The query owes its Final, of `due`, or, with `None`, owes none.
    fn owe(&mut self, due: Option<QosLevel>) {
        self.due = due.unwrap_or(QosLevel::DEFAULT);
        self.marks.set(Marks::OWES, due.is_some());
    }
}

/// The bits a row keeps beside its counts and its QoS, so the row stays sixteen bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Marks(u8);

impl Marks {
    /// The query owes its Final, of the row's `due`.
    const OWES: u8 = 1;
    /// The query's parameters accept a reply on any key ([`ReplyKeyExpr::Any`]).
    const ANY_KEY: u8 = 1 << 1;
    /// A reply made while a call of the query ran raised the hold on its link's replies, which the
    /// end of that call lets go of ([`FinalHolds::take_raised`]). Set only with [`Self::CALLING`].
    const RAISED: u8 = 1 << 2;
    /// A call of a queryable runs on the query now ([`FinalHolds::calling`]), up to its end
    /// ([`FinalHolds::take_raised`]): the end that lets go of a hold a reply marks
    /// ([`FinalHolds::raise`]).
    const CALLING: u8 = 1 << 3;

    const fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }

    fn set(&mut self, bit: u8, on: bool) {
        if on {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
    }
}

/// What a reply to a query is built from, read where its row keeps it ([`FinalHolds::answer_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowAnswer {
    /// The replies the query's parameters accept.
    pub accept: ReplyKeyExpr,
    /// The query's QoS, which its replies take.
    pub qos: QosLevel,
    /// The place of the engine the query came by, which its replies go to
    /// ([`FinalHolds::place_of`]).
    pub at: usize,
    /// Whether a call of a queryable or the dispatch the query arrived by holds it: a reply then
    /// joins the turn of the call that runs, whose end lets go of a hold the reply raised on its
    /// link's replies ([`FinalHolds::raise`]), or, with none running, lets go of it itself. A
    /// reply made under a keep alone is a turn of its own.
    pub in_call: bool,
    /// Whether a reply of the call that runs raised the hold on the link's replies already.
    pub raised: bool,
}

/// Where a query's row stands. A row whose Final is owed is held by nothing else and is no longer
/// found by the query's own id ([`FinalHolds::at`]): its Final is the one thing left of it, which
/// the engine sends and then lets go of ([`FinalHolds::final_left`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The dispatch the Request arrived by still holds the query.
    Arriving,
    /// Only the calls of queryables and the keeps of programs hold the query, if anything.
    Held,
    /// Nothing holds the query and its Final is owed to its link: the row is kept until the link
    /// took it ([`FinalHolds::keeping_finals`]).
    Owed,
}

impl Stage {
    /// Whether the query still answers to its id: its Final has not begun to leave.
    const fn is_live(self) -> bool {
        matches!(self, Self::Arriving | Self::Held)
    }
}

/// A Final kept in its row for its link to take ([`FinalHolds::owed_at`]): the query it ends, where
/// it goes and its QoS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnsentFinal {
    generation: u32,
    rid: RequestId,
    at: u16,
    qos: QosLevel,
}

impl UnsentFinal {
    /// The Final of the query `rid` of link `generation`, of `qos`, owed to place `at` of the
    /// engine and held by no row: what an engine keeps of the Final it answers a refused Request
    /// with, and the address of a reply it holds for its link's room.
    pub fn of(generation: u64, rid: RequestId, at: usize, qos: QosLevel) -> Self {
        Self {
            generation: generation_key(generation),
            rid,
            at: u16::try_from(at).unwrap_or(u16::MAX),
            qos,
        }
    }

    /// Whether `other` ends or answers the same query: the same link, request id and place.
    pub const fn same_query(&self, other: &Self) -> bool {
        self.generation == other.generation && self.rid == other.rid && self.at == other.at
    }

    /// Whether `other` goes over the same link as this: the same place and link generation.
    pub const fn same_link(&self, other: &Self) -> bool {
        self.generation == other.generation && self.at == other.at
    }

    /// The request id of the query the Final ends.
    pub const fn rid(&self) -> RequestId {
        self.rid
    }

    /// The QoS of the Final.
    pub const fn qos(&self) -> QosLevel {
        self.qos
    }

    /// The place of the engine the query came by ([`FinalHolds::place_of`]).
    pub fn place(&self) -> usize {
        usize::from(self.at)
    }

    /// Whether the query came on the link of `generation`, as far as a row tells it
    /// (`generation_key`): a place that holds a link of another generation never asked it.
    pub const fn is_of(&self, generation: u64) -> bool {
        self.generation == generation_key(generation)
    }
}

/// The bits of a link generation a row keeps: the low half, as a link's generations count up from
/// one by one, so two sessions whose queries could share a row's key are four billion links apart.
const fn generation_key(generation: u64) -> u32 {
    generation as u32
}

/// The keeps of the queries programs keep past their callbacks, apart from the queries' rows: a
/// column an engine whose programs may keep a query lends ([`Kept`]), and none elsewhere
/// ([`NoKeeps`]), which tells a keep's hold of a row from a call's, so a keep given back twice lets
/// go of no call's hold and only a row a call holds takes a keep. A column has one cell for each
/// row of its table, at the row's place: its table puts and takes the two together
/// (`FinalHolds::put_row`, `FinalHolds::take_row`), so a cell is found where its row is, with no
/// search of its own.
pub trait KeptAnswers: Default {
    /// How many of the holds of the query of the row at `at` are keeps of programs.
    fn keeps(&self, at: usize) -> u16;
    /// One keep more of the query of the row at `at`: `false`, keeping nothing, with no cell for
    /// the row or past the count.
    fn keep(&mut self, at: usize) -> bool;
    /// One keep less of the query of the row at `at`: whether it was kept.
    fn let_go(&mut self, at: usize) -> bool;
    /// A row was put at the end of the table: whether the column took a cell for it, which keeps
    /// nothing yet.
    fn put_row(&mut self) -> bool;
    /// The row at `at` was taken out of the table, the rows after it moving down: its cell goes.
    fn take_row(&mut self, at: usize);
    /// The row whose cell [`Self::put_row`] put last was not put after all: that cell goes.
    fn unput_row(&mut self);
}

/// No column of keeps: an engine whose programs keep no query.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoKeeps;

impl KeptAnswers for NoKeeps {
    fn keeps(&self, _: usize) -> u16 {
        0
    }

    fn keep(&mut self, _: usize) -> bool {
        false
    }

    fn let_go(&mut self, _: usize) -> bool {
        false
    }

    fn put_row(&mut self) -> bool {
        true
    }

    fn take_row(&mut self, _: usize) {}

    fn unput_row(&mut self) {}
}

/// The cell of one row in the column of keeps: how many of its row's holds are keeps, none for a
/// query no program keeps. Two bytes, whose it is being its row's.
#[derive(Clone, Copy)]
pub struct KeptRow {
    keeps: u16,
}

impl KeptRow {
    /// The cell of a row no program keeps.
    const UNKEPT: Self = Self { keeps: 0 };
}

/// The cells of the keeps, of the policy `P`.
pub type KeptRows<P> = BoundedVec<KeptRow, { caps::MAX_PENDING_FINALS }, P>;

/// The keeps of the queries programs keep, one cell for each row of the queries the session
/// answers at once.
pub struct Kept<P: Storage> {
    rows: KeptRows<P>,
}

impl<P: Storage> Default for Kept<P> {
    fn default() -> Self {
        Self {
            rows: BoundedVec::default(),
        }
    }
}

impl<P: Storage> Kept<P> {
    /// No query kept, in `rows`: cells the session's arena lent or its region placed, or a count
    /// of them the column takes at its first value, as many as its table's rows.
    pub fn over(rows: KeptRows<P>) -> Self {
        Self { rows }
    }
}

impl<P: SeqsGrow> KeptAnswers for Kept<P> {
    fn keeps(&self, at: usize) -> u16 {
        self.rows.get(at).map_or(0, |cell| cell.keeps)
    }

    fn keep(&mut self, at: usize) -> bool {
        let Some(cell) = self.rows.get_mut(at) else {
            return false;
        };
        let Some(keeps) = cell.keeps.checked_add(1) else {
            return false;
        };
        cell.keeps = keeps;
        true
    }

    fn let_go(&mut self, at: usize) -> bool {
        let Some(cell) = self.rows.get_mut(at).filter(|cell| cell.keeps > 0) else {
            return false;
        };
        cell.keeps = cell.keeps.saturating_sub(1);
        true
    }

    fn put_row(&mut self) -> bool {
        self.rows.push(KeptRow::UNKEPT).is_ok()
    }

    fn take_row(&mut self, at: usize) {
        if at < self.rows.len() {
            self.rows.remove(at);
        }
    }

    fn unput_row(&mut self) {
        let _ = self.rows.pop();
    }
}

/// The queries the session answers, one row each, by the link generation and request id they
/// came with, as many as it was lent: the value of `MAX_PENDING_FINALS` the session's open
/// resolved under the build's (the deploy `limits` key `pending_finals`). A Request takes its row
/// as it arrives, before any queryable is asked ([`Self::arrive`]); one that finds none is REFUSED:
/// no callback runs for it, nothing answers it and no Final is sent, as zenoh-pico refuses a query
/// it cannot build (`vendor/zenoh-pico/src/session/queryable.c` @
/// `z_result_t _z_trigger_queryables(`, which returns before any callback and sends no Final).
/// The row is the one record that the query owes its Final: its dispatch, each queryable's call
/// and each keep hold it, and the last to let go hands back the Final it owes. The table is of the
/// policy `P`: lent from the session's arena at its open, or placed in its region, and let go of
/// before the arena is given back (`QueryPlane::let_go`); or taking its rows at its first value.
pub struct FinalHolds<P: Storage, K: KeptAnswers = NoKeeps> {
    holds: HeldFinals<P>,
    /// The Requests refused as they arrived, for want of a row, up to the most a count holds:
    /// with the next count, one word of the table.
    refused: u16,
    /// The Requests whose dispatch neither owed their Final nor closed them: a defect of the
    /// dispatch, each one owed a Final of its own ([`Self::forget`]), up to the most a count
    /// holds.
    forgotten: u16,
    /// The most queries the table answers at once (`MAX_PENDING_FINALS`), as the session's
    /// creator resolved it ([`Self::limit_to`]): what bounds a table whose storage grows, and a
    /// lowered limit on one whose rows are fixed. Held in no byte where the build fixes it.
    quota: MaxPendingFinalsHeld,
    /// Whether a Final that leaves keeps its row until its sender says the link took it, for the
    /// length of a call of [`Self::keeping_finals`].
    keeps: bool,
    /// The dialect each Final the table owes is written in, which decides whether it carries its
    /// query's QoS ([`WireDialect::final_qos`]): as the session's creator states it
    /// ([`Self::write_finals_in`]), zenoh's until then.
    dialect: WireDialect,
    /// The answers of the queries programs keep, where the engine lets them keep one.
    kept: K,
}

impl<P: Storage, K: KeptAnswers> Default for FinalHolds<P, K> {
    fn default() -> Self {
        Self::keeping(BoundedVec::default(), K::default())
    }
}

// SAFETY: the rows are a sequence of a policy whose sequences are empty at all zero bytes
// (`ZeroSeqs`); no refusal is a zero count; the quota is `Limited` (`ZeroEmpty`), a quota of
// nothing until the session states it (`FinalHolds::limit_to`); no Final is kept leaving; the
// dialect is zenoh's, the zero discriminant, until the session states it; no answer is kept.
unsafe impl<P: crate::bounded::ZeroSeqs> crate::bounded::ZeroEmpty for FinalHolds<P> {}

/// The rows the queries answered lie in, of the policy `P`.
pub type HeldFinals<P> = BoundedVec<FinalHold, { caps::MAX_PENDING_FINALS }, P>;

impl<P: Storage> FinalHolds<P> {
    /// No query answered, in `holds`, as many rows as the queries it answers at once: rows the
    /// session's arena lent or its region placed, or a count of them the table takes at its first
    /// value. No query is kept past its callback by this table's engine.
    pub fn over(holds: HeldFinals<P>) -> Self {
        Self::keeping(holds, NoKeeps)
    }

    /// Let go of every row; the count of refusals and the quota are kept.
    pub fn clear(&mut self) {
        self.holds.clear();
    }
}

impl FinalHolds<Static> {
    /// An empty table of the static policy held to the build's quota. `const`, so a session
    /// slot that holds one can be a `static` whatever the build's profile is.
    pub const fn new_static() -> Self {
        Self::static_held_to(MaxPendingFinalsHeld::build_default())
    }

    /// [`Self::new_static`] held to no quota until its creator states the session's
    /// ([`Self::limit_to`]): all zero bytes.
    pub const fn unstated_static() -> Self {
        Self::static_held_to(MaxPendingFinalsHeld::UNSTATED)
    }

    const fn static_held_to(quota: MaxPendingFinalsHeld) -> Self {
        Self {
            holds: BoundedVec::new_static(),
            refused: 0,
            forgotten: 0,
            quota,
            keeps: false,
            dialect: WireDialect::Zenoh,
            kept: NoKeeps,
        }
    }
}

impl<P: crate::bounded::LaidOut> FinalHolds<P> {
    /// The line of a description that lends this table, at `at`, its rows: a plan lends the queries
    /// a peer's session answers (`RowCount::Finals`). A table is written as [`Default`] makes it
    /// before it is placed or lent, and held to the session's quota after ([`Self::limit_to`]).
    pub const fn place(at: usize) -> crate::bounded::SeqPlace {
        crate::bounded::SeqPlace::of_room::<FinalHold, { caps::MAX_PENDING_FINALS }>(
            at.wrapping_add(core::mem::offset_of!(Self, holds)),
        )
        .counted(crate::bounded::RowCount::Finals)
    }
}

impl<P: Storage, K: KeptAnswers> FinalHolds<P, K> {
    /// [`FinalHolds::over`], the answers of the queries its engine's programs keep in `kept`.
    pub fn keeping(holds: HeldFinals<P>, kept: K) -> Self {
        Self {
            holds,
            refused: 0,
            forgotten: 0,
            quota: MaxPendingFinalsHeld::build_default(),
            keeps: false,
            dialect: WireDialect::Zenoh,
            kept,
        }
    }

    /// Hold the table to the `MAX_PENDING_FINALS` its creator resolved: a Request that would
    /// leave more queries answered than `quota` admits is refused and counted, and the queries
    /// already held are kept, as a lowered soft limit keeps what it holds.
    pub fn limit_to(&mut self, quota: MaxPendingFinalsHeld) {
        self.quota = quota;
    }

    /// Owe each Final from here on in `dialect`, as the session's creator states it: zenoh-pico's
    /// writes none with its query's QoS ([`WireDialect::final_qos`]).
    pub fn write_finals_in(&mut self, dialect: WireDialect) {
        self.dialect = dialect;
    }

    /// The most queries the table answers at once, as its creator stated it.
    pub const fn quota(&self) -> crate::limit_binding::Quota {
        self.quota.get()
    }

    /// Whether a Request that arrives now takes a row.
    pub fn has_room(&self) -> bool {
        self.holds.free_slots() > 0
            && self
                .quota
                .admits_in::<P>(self.holds.len().saturating_add(1))
    }

    /// The queries of link `generation` that come by place `at` of the engine, as a dispatch that
    /// holds the table tells of their Finals ([`RequestFinals`]): what a dispatch whose queries
    /// all end in it is handed, its Finals let go of once its replies are sent
    /// ([`Self::end_next_arrival`]).
    pub fn of_link(&mut self, generation: u64, at: usize) -> LinkRows<'_, P, K> {
        LinkRows {
            rows: self,
            generation,
            at,
        }
    }

    /// How many Requests were refused as they arrived, for want of a row ([`Self::arrive`]).
    pub fn refused(&self) -> u32 {
        u32::from(self.refused)
    }

    /// Where the row of `rid` on link `generation` lies, while its Final has not begun to leave.
    fn at(&self, generation: u64, rid: RequestId) -> Option<usize> {
        self.holds.iter().position(|h| {
            h.stage.is_live() && h.generation == generation_key(generation) && h.rid == rid
        })
    }

    /// Put `row` at the end of the table and its cell at the end of the column of kept answers:
    /// whether both took it. The one place a row is put, so a cell lies at its row's place. A row
    /// the column has no cell for is not put, as one the table has no room for. Not inlined, so
    /// each arrival calls the one body of the two columns.
    #[inline(never)]
    fn put_row(&mut self, row: FinalHold) -> bool {
        if !self.kept.put_row() {
            return false;
        }
        if matches!(
            P::when_grows(Hold {
                holds: &mut self.holds,
                row,
            }),
            Ok(true)
        ) {
            return true;
        }
        // The cell put for a row the table had no room for goes with it.
        self.kept.unput_row();
        false
    }

    /// Take the row at `at` out of the table, and its cell out of the column of kept answers,
    /// the rows and cells after them moving down: the one place a row is taken, whether it was.
    /// Not inlined, so each of the many ends of a row calls the one body of the two columns.
    #[inline(never)]
    fn take_row(&mut self, at: usize) -> bool {
        if self.holds.take(at).is_none() {
            return false;
        }
        self.kept.take_row(at);
        true
    }

    /// The row of `rid` on link `generation`, while its Final has not begun to leave.
    fn row(&mut self, generation: u64, rid: RequestId) -> Option<&mut FinalHold> {
        self.holds.iter_mut().find(|h| {
            h.stage.is_live() && h.generation == generation_key(generation) && h.rid == rid
        })
    }

    /// The Request `rid` of link `generation` arrives at place `at` of its engine, before any
    /// queryable is asked: whether it holds its row, held by its dispatch, `false`, counted
    /// ([`Self::refused`]), when every row is taken. A Request that arrives again (its owned
    /// projection dispatched after its lent form was refused) holds the row it holds already, and
    /// nothing more.
    pub fn arrive(&mut self, generation: u64, rid: RequestId, at: usize) -> bool {
        if let Some(row) = self.row(generation, rid) {
            row.stage = Stage::Arriving;
            return true;
        }
        // Where the policy's tables hold no values (the region policy's, whose tables keep no
        // stage of a peer's) no row is taken, as where every row is.
        let taken = self
            .quota
            .admits_in::<P>(self.holds.len().saturating_add(1))
            && self.put_row(FinalHold {
                generation: generation_key(generation),
                rid,
                at: u16::try_from(at).unwrap_or(u16::MAX),
                holds: 0,
                stage: Stage::Arriving,
                qos: QosLevel::DEFAULT,
                due: QosLevel::DEFAULT,
                marks: Marks::default(),
            });
        if !taken {
            self.refused = self.refused.saturating_add(1);
        }
        taken
    }

    /// The place of the engine the query of `rid` on link `generation` came by, which its replies
    /// and its Final go to while that place holds the session of `generation`: `None` for a query
    /// that holds no row.
    pub fn place_of(&self, generation: u64, rid: RequestId) -> Option<usize> {
        let at = self.at(generation, rid)?;
        self.holds.get(at).map(|row| usize::from(row.at))
    }

    /// The query of `rid` on link `generation` is about to be asked of its queryables: what each
    /// reply to it is built from, the replies its parameters accept (`accept`) and its QoS, is
    /// kept in its row for every thread that answers it ([`Self::answer_of`]). The place it came
    /// by, as [`Self::place_of`] reads it: `None` for a query that holds no row.
    pub fn answering(
        &mut self,
        generation: u64,
        rid: RequestId,
        accept: ReplyKeyExpr,
        qos: QosLevel,
    ) -> Option<usize> {
        let row = self.row(generation, rid)?;
        row.qos = qos;
        row.marks
            .set(Marks::ANY_KEY, matches!(accept, ReplyKeyExpr::Any));
        Some(usize::from(row.at))
    }

    /// What a reply to the query of `rid` on link `generation` is built from, as its row keeps it
    /// ([`Self::answering`]), and the turn the reply joins: read the same by every thread, as
    /// zenoh's query and zenoh-pico's answer from wherever they are held. A row is held while
    /// anything holds its query (its dispatch, a call, a keep), so `None`, for a query that holds
    /// no row, names one whose Final began to leave, or a link generation or request id the session
    /// never answered: a row left from an earlier session of the link, or made up.
    pub fn answer_of(&self, generation: u64, rid: RequestId) -> Option<RowAnswer> {
        let at = self.at(generation, rid)?;
        let row = self.holds.get(at)?;
        Some(RowAnswer {
            accept: if row.marks.has(Marks::ANY_KEY) {
                ReplyKeyExpr::Any
            } else {
                ReplyKeyExpr::MatchingQuery
            },
            qos: row.qos,
            at: usize::from(row.at),
            in_call: self.in_call(at),
            raised: row.marks.has(Marks::RAISED),
        })
    }

    /// Whether the query of the row at `at` is held by more than the keeps of programs: by the
    /// dispatch it arrived by, which holds it through the calls of a link's query, or by a call,
    /// which holds the session's own get's. Its callbacks may run while it is.
    fn in_call(&self, at: usize) -> bool {
        self.holds
            .get(at)
            .is_some_and(|row| row.stage == Stage::Arriving || row.holds > self.kept.keeps(at))
    }

    /// A call of a queryable begins on the query of `rid` on link `generation`, which its
    /// dispatch holds: a reply made until the call ends joins it ([`Self::raise`]).
    pub fn calling(&mut self, generation: u64, rid: RequestId) {
        if let Some(row) = self.row(generation, rid) {
            row.marks.set(Marks::CALLING, true);
        }
    }

    /// A reply to the query of `rid` on link `generation` raised the hold on its link's replies:
    /// `true` when a call of the query runs ([`Self::calling`]), whose end lets the hold go
    /// ([`Self::take_raised`]), so the call's replies and its Final leave in one send. `false`,
    /// marking nothing, when none runs, as after the call whose row the reply was made by returned
    /// or past the last call: no end is left to let the hold go, so its reply lets go of it. Read
    /// and marked under one lock, so a call that ends between the reply's read of its row and its
    /// raise leaves no mark behind it.
    pub fn raise(&mut self, generation: u64, rid: RequestId) -> bool {
        self.row(generation, rid).is_some_and(|row| {
            let calling = row.marks.has(Marks::CALLING);
            row.marks.set(Marks::RAISED, calling);
            calling
        })
    }

    /// The call of a queryable on the query of `rid` on link `generation` ends
    /// ([`Self::calling`]): whether a reply made while it ran raised the hold on the replies of
    /// the query's link ([`Self::raise`]), which its caller lets go of. Read and cleared with the
    /// call's mark, so the hold is let go of once and a reply made after the end marks nothing.
    pub fn take_raised(&mut self, generation: u64, rid: RequestId) -> bool {
        self.row(generation, rid).is_some_and(|row| {
            let raised = row.marks.has(Marks::RAISED);
            row.marks.set(Marks::RAISED, false);
            row.marks.set(Marks::CALLING, false);
            raised
        })
    }

    /// The query of `rid` on link `generation` owes its Final, of `qos`: it leaves when the last
    /// hold lets go. A query that holds no row owes nothing here.
    pub fn owe(&mut self, generation: u64, rid: RequestId, qos: QosLevel) {
        let qos = self.dialect.final_qos(qos);
        if let Some(row) = self.row(generation, rid) {
            row.owe(Some(qos));
        }
    }

    /// The query of `rid` on link `generation` owes no Final after all: its dispatch lets go of it,
    /// and its row with it when nothing else holds it.
    pub fn close(&mut self, generation: u64, rid: RequestId) {
        let Some(at) = self.at(generation, rid) else {
            return;
        };
        if let Some(row) = self.holds.get_mut(at) {
            row.stage = Stage::Held;
            row.owe(None);
        }
        let _ = self.settle(at);
    }

    /// One hold more on the query of `rid` on link `generation`, which a queryable's call or a
    /// program's keep takes:
    /// `false`, holding nothing, when no row holds the query or its holds are as many as a count
    /// holds.
    pub fn admit(&mut self, generation: u64, rid: RequestId) -> bool {
        let Some(row) = self.row(generation, rid) else {
            return false;
        };
        let Some(holds) = row.holds.checked_add(1) else {
            return false;
        };
        row.holds = holds;
        true
    }

    /// A program keeps the query of `rid` on link `generation` while its callbacks may run
    /// ([`RowAnswer::in_call`]), from whichever thread, so the keep is taken before the Final can
    /// leave: one hold more of the row, `Some(true)`. `Some(false)`, keeping nothing, for a query
    /// that holds no row or that only keeps hold, whose callbacks all returned, as a keep taken
    /// then could come after the Final it was meant to hold; `None` when its holds are as many as
    /// a count holds or its engine keeps no query.
    pub fn keep(&mut self, generation: u64, rid: RequestId) -> Option<bool> {
        let Some(at) = self.at(generation, rid) else {
            return Some(false);
        };
        if !self.in_call(at) {
            return Some(false);
        }
        if self.holds.get(at).is_none_or(|row| row.holds == u16::MAX) || !self.kept.keep(at) {
            return None;
        }
        let row = self.holds.get_mut(at)?;
        row.holds = row.holds.saturating_add(1);
        Some(true)
    }

    /// Whether a program keeps the query of `rid` on link `generation`.
    pub fn is_kept(&self, generation: u64, rid: RequestId) -> bool {
        self.at(generation, rid)
            .is_some_and(|at| self.kept.keeps(at) > 0)
    }

    /// Whether a program keeps one of the queries past its callback.
    pub fn keeps_a_query(&self) -> bool {
        (0..self.holds.len()).any(|at| self.kept.keeps(at) > 0)
    }

    /// Let go of one keep of the query of `rid` on link `generation`, which a program keeps: as
    /// [`Self::release`]. A query not kept lets go of nothing, so a keep given back twice takes no
    /// hold of its callback's.
    pub fn release_kept(&mut self, generation: u64, rid: RequestId) -> Option<QosLevel> {
        let at = self.at(generation, rid)?;
        self.let_go(at, true, false)
    }

    /// The end of a turn of an answer to the query of `rid` on link `generation`, the one body an
    /// engine ends one by whichever it lets go of: with `kept`, one hold of the query, and one keep
    /// of it where that is set ([`Self::release_kept`], else as [`Self::release`]), and nothing
    /// without it. The place the query came by ([`Self::place_of`]), read before the row may go,
    /// and the Final that leaves, kept in its row, owed, where `keep_finals`
    /// ([`Self::keeping_finals`]).
    pub fn end_turn(
        &mut self,
        generation: u64,
        rid: RequestId,
        kept: Option<bool>,
        keep_finals: bool,
    ) -> (Option<usize>, Option<QosLevel>) {
        let Some(at) = self.at(generation, rid) else {
            return (None, None);
        };
        let place = self.holds.get(at).map(|row| usize::from(row.at));
        (
            place,
            kept.and_then(|kept| self.let_go(at, kept, keep_finals)),
        )
    }

    /// Let go of one hold of the query of the row at `at`, and of one keep of it where `kept`.
    fn let_go(&mut self, at: usize, kept: bool, keep_finals: bool) -> Option<QosLevel> {
        if kept && !self.kept.let_go(at) {
            return None;
        }
        let keeps = self.keeps;
        self.keeps = keeps || keep_finals;
        let due = self.release_at(at);
        self.keeps = keeps;
        due
    }

    /// Let go of one hold of a queryable's call or a program's keep: the Final the query owes when
    /// this was the last of what holds it.
    pub fn release(&mut self, generation: u64, rid: RequestId) -> Option<QosLevel> {
        let at = self.at(generation, rid)?;
        self.release_at(at)
    }

    /// [`Self::release`] of the row at `at`.
    fn release_at(&mut self, at: usize) -> Option<QosLevel> {
        let hold = self.holds.get_mut(at)?;
        hold.holds = hold.holds.saturating_sub(1);
        self.settle(at)
    }

    /// The dispatch of the query of `rid` on link `generation` lets go of it: the Final it owes
    /// when nothing else holds it.
    pub fn end_arrival(&mut self, generation: u64, rid: RequestId) -> Option<QosLevel> {
        let at = self.at(generation, rid)?;
        let hold = self.holds.get_mut(at)?;
        hold.stage = Stage::Held;
        self.settle(at)
    }

    /// The dispatch that walked the query of `rid` on link `generation` to its queryables owes its
    /// Final, of `qos`, and lets go of it: the Final when nothing else holds it, at once for a
    /// query that holds no row.
    pub fn end_owing(
        &mut self,
        generation: u64,
        rid: RequestId,
        qos: QosLevel,
    ) -> Option<QosLevel> {
        if self.at(generation, rid).is_none() {
            return Some(self.dialect.final_qos(qos));
        }
        self.owe(generation, rid, qos);
        self.end_arrival(generation, rid)
    }

    /// The next query of link `generation` whose dispatch owes its Final and still holds it,
    /// which that dispatch now lets go of: its request id and the Final it owes when nothing else
    /// holds it. What a dispatch's caller walks once the replies the dispatch staged are sent, so a
    /// Final never leaves ahead of them; a query a walk still hands to its queryables, which owes
    /// nothing yet, is not one of them. `None` when no such query is left.
    pub fn end_next_arrival(&mut self, generation: u64) -> Option<(RequestId, Option<QosLevel>)> {
        let at = self.holds.iter().position(|h| {
            h.generation == generation_key(generation)
                && h.stage == Stage::Arriving
                && h.owed().is_some()
        })?;
        let hold = self.holds.get_mut(at)?;
        hold.stage = Stage::Held;
        let rid = hold.rid;
        Some((rid, self.settle(at)))
    }

    /// Let go of every query of link `generation` whose dispatch owes its Final and still holds
    /// it ([`Self::end_next_arrival`]), each Final that leaves handed to `send` in the order the
    /// rows lie: what a dispatch whose queries all end in it does once its replies are sent.
    pub fn end_owed(&mut self, generation: u64, mut send: impl FnMut(RequestId, QosLevel)) {
        while let Some((rid, due)) = self.end_next_arrival(generation) {
            if let Some(qos) = due {
                send(rid, qos);
            }
        }
    }

    /// The query of `rid` on link `generation` left its dispatch neither owed its Final nor
    /// closed, the dispatch's defect: counted ([`Self::forgotten`]) and owed a Final of the default
    /// QoS, so its requester is answered rather than left to time out. A query that holds no row
    /// is counted alone.
    pub fn forget(&mut self, generation: u64, rid: RequestId) {
        self.forgotten = self.forgotten.saturating_add(1);
        self.owe(generation, rid, QosLevel::DEFAULT);
    }

    /// How many Requests a dispatch left neither owed nor closed ([`Self::forget`]).
    pub fn forgotten(&self) -> u32 {
        u32::from(self.forgotten)
    }

    /// The row at `at` goes when nothing holds it: the Final it owes. Within
    /// [`Self::keeping_finals`] a row that owes a Final stays, owed, until its link took it
    /// ([`Self::final_left`]).
    fn settle(&mut self, at: usize) -> Option<QosLevel> {
        let keeps = self.keeps;
        let hold = self.holds.get_mut(at)?;
        if hold.holds > 0 || hold.stage != Stage::Held {
            return None;
        }
        let due = hold.owed();
        if keeps && due.is_some() {
            hold.stage = Stage::Owed;
            return due;
        }
        self.take_row(at);
        due
    }

    /// `f` on the table, each Final that leaves meanwhile kept in its row, owed, until its link took
    /// it ([`Self::final_left`]): what an engine whose link may have no room for a Final does, so
    /// the Final is sent again rather than lost and the row stays the query's one reservation until
    /// it leaves. A row so kept counts against the table's quota as a held one does, which is what
    /// bounds the Finals owed.
    pub fn keeping_finals<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = core::mem::replace(&mut self.keeps, true);
        let answer = f(self);
        self.keeps = before;
        answer
    }

    /// The first Final owed to place `at` ([`Self::keeping_finals`]), whichever link of it the query
    /// came on: what the engine sends there before it reads another record of the place.
    pub fn owed_at(&self, at: usize) -> Option<UnsentFinal> {
        self.owed()
            .find(|h| usize::from(h.at) == at)
            .map(|row| UnsentFinal {
                generation: row.generation,
                rid: row.rid,
                at: row.at,
                qos: row.owed().unwrap_or(QosLevel::DEFAULT),
            })
    }

    /// The first place from `from` on that a Final is owed to, in the order of the places.
    pub fn owed_place(&self, from: usize) -> Option<usize> {
        self.owed()
            .map(|h| usize::from(h.at))
            .filter(|at| *at >= from)
            .min()
    }

    /// The Final `unsent` ([`Self::owed_at`]) left its row: its link took it, or its place holds
    /// another session since, which never asked it. Whether a row owed it.
    pub fn final_left(&mut self, unsent: &UnsentFinal) -> bool {
        let row = self.holds.iter().position(|h| {
            h.stage == Stage::Owed && h.generation == unsent.generation && h.rid == unsent.rid
        });
        row.is_some_and(|row| self.take_row(row))
    }

    /// Whether a Final is owed to place `at` ([`Self::owed_at`]).
    pub fn owes_at(&self, at: usize) -> bool {
        self.owed().any(|h| usize::from(h.at) == at)
    }

    /// The rows whose Final is owed.
    fn owed(&self) -> impl Iterator<Item = &FinalHold> {
        self.holds.iter().filter(|h| h.stage == Stage::Owed)
    }

    /// Whether a Final is owed to any place ([`Self::owed_at`]).
    pub fn has_unsent(&self) -> bool {
        self.owed().next().is_some()
    }

    /// How many queries hold a row.
    pub fn len(&self) -> usize {
        self.holds.len()
    }

    /// Whether no query holds a row.
    pub fn is_empty(&self) -> bool {
        self.holds.is_empty()
    }
}

/// A Request's row put in its table ([`FinalHolds::arrive`]), run where the table's policy's
/// tables hold values ([`Storage::when_grows`]): whether the table took it.
struct Hold<'a, P: Storage> {
    holds: &'a mut HeldFinals<P>,
    row: FinalHold,
}

impl<P: Storage> crate::bounded::GrowsWith<P> for Hold<'_, P> {
    type Out = bool;

    fn run(self) -> bool
    where
        P: SeqsGrow,
    {
        self.holds.push(self.row).is_ok()
    }
}

/// The queries of one link that come by one place, as a dispatch that holds their table tells of
/// their Finals ([`FinalHolds::of_link`]).
pub struct LinkRows<'a, P: Storage, K: KeptAnswers> {
    rows: &'a mut FinalHolds<P, K>,
    generation: u64,
    at: usize,
}

impl<P: Storage, K: KeptAnswers> RequestFinals for LinkRows<'_, P, K> {
    fn arrive(&mut self, rid: RequestId) -> bool {
        self.rows.arrive(self.generation, rid, self.at)
    }

    fn owe_final(&mut self, rid: RequestId, qos: QosLevel) {
        self.rows.owe(self.generation, rid, qos);
    }

    fn close(&mut self, rid: RequestId) {
        self.rows.close(self.generation, rid);
    }

    fn forget(&mut self, rid: RequestId) {
        self.rows.forget(self.generation, rid);
    }
}

/// The place the session's own get's queries come by: no face's or group's, as its answer goes to
/// the get's pending entry.
pub const OWN_PLACE: usize = u16::MAX as usize;

// The tests lend their rows from an arena over memory the test leaks, and count kept answers in a
// table taken on use: both need the allocator.
#[cfg(all(test, feature = "alloc"))]
pub(crate) mod tests;
