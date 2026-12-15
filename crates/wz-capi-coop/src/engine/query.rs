// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The answering end of a query on the cooperative engine.
//!
//! ## Every query is held
//!
//! A C callback never runs under the session's lock (decision D8), and the observer asks a
//! queryable from inside its dispatch, which runs under it. So a query that reaches a queryable's
//! row ([`QueryableRow`]) only begins a call on the row and HOLDS its `ResponseFinal` in the
//! session core's query plane ([`wz_session_core::query_plane`]); the C callback runs once the
//! session is let go of, writes its replies into a responder built as the dispatch's would have
//! been, and the replies go out on the query's link before the hold is let go. The dispatch's own Final for that request id waits for the last
//! hold, so it never overtakes a reply. That is the order zenoh-pico keeps by answering in its read
//! task before the Final (`vendor/zenoh-pico/src/session/queryable.c` @
//! `z_result_t _z_trigger_queryables(`), and zenoh keeps by sending the Final when the last `Query` is
//! dropped (`zenoh/src/api/queryable.rs` @ `impl Drop for QueryInner {`).
//!
//! A query the callback keeps ([`wz_capi_port::SessionApi::keep_query`]) is one hold more,
//! released when the C
//! program lets it go; until then it answers on its own link. Its row keeps what a reply is built
//! from beside the key (the replies its parameters accept and its QoS); the program's copy keeps
//! the key and the parameters and hands the key to each reply, so a keep takes no memory of the
//! session but the row and copies nothing onto the heap.
//!
//! A session whose read steps its one link itself holds nothing of a peer's query it reads where
//! the frame lies: the read hands it to each queryable it reaches, one call at a time with the
//! session let go of, before the next record (`queries`).
//!
//! The session's own get is the exception (`local-queryable`): the queryables it
//! matched are noted by the plane and the get hands each of them its own view (`OwnQuery`) once
//! the session's lock is let go, inside the call. Nothing of the query is copied: a queryable
//! whose callback the asking thread is inside of is called there too, as zenoh-pico calls it.
//!
//! The holds are rows of a fixed table, as many as the session's `MAX_PENDING_FINALS`. A query that
//! arrives when every row is taken is refused and counted: it is not handed to a callback, and
//! nothing answers it, not even a Final, as zenoh-pico refuses a query it cannot build.
//!
//! ## A query belongs to its link
//!
//! Each link the session dials has a GENERATION. A query is held and answered under the
//! generation of the link it came in on, and a reply or a Final goes out only while that link is
//! the session's: a router that asked on a link since lost will never read the answer, and a new
//! router never asked.

#[allow(unused_imports)]
use crate::prelude::*;
use wz_capi_port::EngineCallbacks;

use core::cell::Cell;

use wz_capi_port::{QueryRow, Refusal};
use wz_session_core::callbacks::QueryableCallback;

use super::CoopLinks;
use wz_runtime_coop::ClockSource;
use wz_session_core::keyexpr_match::KeyFacts;
use wz_session_core::query::{stage_answer, AnswerOf, HeldResponder};
use wz_session_core::query_sink::{
    AnswerParts, ErrParts, QueryAnswer, QueryRef, ReplyError, ReplyOut,
};
use wz_session_core::reply_acceptance::ReplyKeyExpr;
use wz_session_core::reply_stage::{ReplyParts, StagesReplies};
#[cfg(any(feature = "router", feature = "local-queryable"))]
use wz_session_core::row_callback::ListenerKind;

use crate::calls::CoopCalls;

use super::Session;

/// One of the session's own queryables, as a row of the session's tables holds it: the row keeps
/// the key the queryable answers for, whether it answers for the whole of it, the declaration its
/// key is named by, which it holds, and what its retraction names, and this everything else the
/// session knows of it, its callback among it.
/// The queryable is that one row (`docs/c-abi-architecture.md`, P1), and so is its callback's life
/// (P11): a call is begun on the row's latch as a query arrives, under the session's lock, and
/// ended once the query was handed to the callback, or dropped unhanded, with no lock held; an
/// undeclared row is let go of by whoever ends its last call.
pub(crate) type QueryableRow<Abi> =
    super::RowRecord<<Abi as wz_session_core::callbacks::AbiCallbacks>::Queryable, QueryableShown>;

/// What a queryable's callback is shown beside each query: the id the session's tables numbered
/// the queryable by, told to the row before it is written (`RowCallback::numbered`), which the
/// queryable's replies name. The one id of the entity, as upstream's queryable keeps the one
/// `runtime.next_id()` it was declared under (`zenoh/src/api/session.rs` @
/// `let qable_state = Arc::new(QueryableState {`).
#[derive(Default)]
pub(crate) struct QueryableShown(wz_session_core::wire_id::EntityId);

impl super::PlainShown for QueryableShown {}

impl super::RowShown for QueryableShown {
    fn numbered(&mut self, id: wz_session_core::wire_id::EntityId) {
        self.0 = id;
    }
}

/// A call begun on a row of the one table of entities: where the row lies.
type EntityCall<Abi> = wz_session_core::row_callback::RowCall<super::EntityLatched<Abi>>;

/// A call of a queryable's callback the session began under its lock as a query arrived: where its
/// row lies, and nothing else, since the row whose last call it ends is found by its latch. Neither
/// copied nor dropped unended: each is ended once ([`Self::end`]), or its row would keep its slot
/// for good.
#[must_use = "a call is ended, or its row is never let go of"]
pub(crate) struct QueryableCall<Abi: EngineCallbacks> {
    call: EntityCall<Abi>,
}

// SAFETY: a call reaches its row through a shared borrow alone, and of the row it reads only what
// no one writes after the declaration (its id) and what is made for every thread that may make a
// call (`crate::form::CoopForm`): its latch, and its callback, which is `Send + Sync` and called
// through a shared borrow. The row lies in the session's arena, which
// the tables never move a row in, until its last call ended.
unsafe impl<Abi: EngineCallbacks> Send for QueryableCall<Abi> {}

impl<Abi: EngineCallbacks> QueryableCall<Abi> {
    /// A call begun on `row`'s latch, under the session's lock as a query arrives: `None` for a
    /// row of another kind, and past the most calls the latch counts, which hands the row nothing.
    #[cfg(any(feature = "router", feature = "local-queryable"))]
    pub(super) fn begin(row: &super::EntityLatched<Abi>) -> Option<Self> {
        row.begin_of(ListenerKind::Queries)
            .map(|call| Self { call })
    }

    /// The call a pin of the one table of entities began on a queryable's row, as the pin holds
    /// it beside the calls of the other kinds.
    pub(super) fn of(call: EntityCall<Abi>) -> Self {
        Self { call }
    }

    /// Whether the queryable was undeclared since the call was begun: its callback is handed
    /// nothing more.
    pub(super) fn retired(&self) -> bool {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not.
        unsafe { self.call.row() }.retired()
    }

    /// The id the session's tables numbered the queryable by, which a gated publisher names its
    /// history by (`link-history-gate`): `None` for a row of another kind.
    #[cfg(feature = "link-history-gate")]
    pub(super) fn queryable_id(&self) -> Option<wz_session_core::wire_id::EntityId> {
        // SAFETY: as `Self::retired`'s; nothing writes a row's id after it is declared.
        unsafe { self.call.row() }
            .queries()
            .map(|queryable| queryable.shown.0)
    }

    /// Hand `query` to the callback with `row`, which it answers and keeps the query by, and the
    /// queryable's id, unless the queryable was undeclared since the call was begun: the one place
    /// a query is handed to a queryable's callback.
    pub(super) fn ask(&self, query: &QueryRef<'_>, row: QueryRow) {
        if self.retired() {
            return;
        }
        // SAFETY: as `Self::retired`'s; nothing writes a row's sink or its id after it is
        // declared.
        if let Some(queryable) = unsafe { self.call.row() }.queries() {
            queryable.sink.ask(query, row, queryable.shown.0);
        }
    }

    /// End the call: what its ender does of the row, the last call of an undeclared queryable
    /// letting it go (`SessionTables::release_entity_over`) or waking its undeclaration.
    pub(crate) fn end(self) -> super::CallEnd {
        // SAFETY: the row lies where the call began (the tables never move a row) and keeps its
        // slot until its last call ended, which this one is not yet; a call ends with no lock held
        // (`Latch::ENDS_HELD` is asserted false where the rows are chosen).
        unsafe { super::finish(self.call) }
    }
}

/// What each reply of one turn of an answer is built from, read off its query's row
/// ([`FinalHolds::answer_of`]) by the thread that makes the reply: the query's link generation
/// and request id, which name it, the replies it accepts, its QoS, its key's facts and the place
/// it came by. The reply's staging body reads it by reference ([`Replying`]) and writes `raised`
/// through it.
pub(super) struct Answer {
    pub(super) generation: u64,
    pub(super) rid: wz_session_core::wire_id::RequestId,
    pub(super) accept: ReplyKeyExpr,
    pub(super) qos: wz_session_core::sample::QosLevel,
    pub(super) facts: KeyFacts,
    /// The place of the engine the query's row came by, which its replies go to while that place
    /// holds the session of `generation`.
    pub(super) at: usize,
    /// Whether the turn holds the link's replies: raised by an earlier reply of the call the reply
    /// joins, or by this one, which the turn's end lets go of.
    pub(super) raised: Cell<bool>,
}

/// The replies of one answer as its queryable makes them, written by the engine where the
/// answer's record says its query's row came by ([`Answer::at`], read off the row for the
/// reply): onto that place's link, into the link's transmit slot under the session's lock,
/// or to the session's own get. Nothing is staged outside the link's own open frame, where
/// zenoh-pico's `z_query_reply` sends its reply at the call
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (_z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`),
/// so a query is answered with no buffer of its replies and as many replies as its queryable makes;
/// the payload bound the session states (`MAX_REPLY_PAYLOAD_BYTES`) still refuses a longer one.
/// The query's Final follows when its hold is let go of ([`Session::answer`]). The first reply
/// holds the link's replies in that frame, through the record's `raised`, so the rest and the
/// Final leave with it in one send at the end of the turn. This is the responder a queryable's
/// answer is written into ([`ReplyOut`]): each reply is built by the session core's one staging
/// body ([`stage_answer`]) from the answer's record, which every engine shares, and written by
/// this engine, over its links ([`ReplyTo`]).
struct Replying<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
{
    to: ReplyTo<'a, L, C, Abi>,
    /// The query's key, which a reply that names no key of its own goes under.
    key: &'a str,
    /// The responder identity each reply carries from the call that named it on.
    responder: HeldResponder,
    /// The timestamp stack each reply goes out with, from the call that gave it on.
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<wz_session_core::ts_stack::TsStack>,
}

/// Where a reply of one answer is written: by the engine, where the answer's record says.
struct ReplyTo<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> {
    engine: &'a Session<L, C, Abi>,
    answer: &'a Answer,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> StagesReplies
    for ReplyTo<'_, L, C, Abi>
{
    fn stage_reply(&mut self, parts: ReplyParts<'_>) -> Result<(), ReplyError> {
        self.engine.send_reply(self.answer, &parts)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Replying<'_, L, C, Abi>
{
    /// Stage `answer` by the session core's one staging body, from the record of the answer, and
    /// write the reply it makes where the record says: the one body of the engine's replies, which
    /// `send` and `send_err` call.
    #[inline(never)]
    fn stage(&mut self, answer: QueryAnswer<'_>) -> Result<(), ReplyError> {
        let record = self.to.answer;
        let of = AnswerOf {
            responder: self.responder.parts(),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack.as_ref(),
            ..AnswerOf::new(
                record.rid,
                self.key,
                record.facts,
                record.accept,
                record.qos,
            )
        };
        stage_answer(&of, answer, &mut self.to)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> ReplyOut
    for Replying<'_, L, C, Abi>
{
    fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
        self.stage(parts.into())
    }

    fn send_err(&mut self, parts: ErrParts<'_>) -> Result<(), ReplyError> {
        self.stage(parts.into())
    }

    fn with_responder(&mut self, zid: &[u8], eid: u32) {
        self.responder.set(zid, eid);
    }

    #[cfg(feature = "pubsub-ts-stack")]
    fn with_ts_stack(&mut self, stack: &wz_session_core::ts_stack::TsStack) {
        self.ts_stack = Some(stack.clone());
    }

    fn clear_responder(&mut self) {
        self.responder.clear();
    }

    fn responder(&self) -> Option<(&[u8], u32)> {
        self.responder.parts()
    }
}

/// What the end of a turn of an answer lets go of ([`Session::answer`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Release {
    /// One hold of the query's Final: its callback returned. A peer's query takes none for a call
    /// (`Session::run_peer_queryable`).
    #[cfg(any(feature = "local-queryable", feature = "router"))]
    Hold,
    /// One keep of the query, and its hold: the program let the query go.
    Kept,
    /// Nothing of the query: a reply to a kept query was made under the keep its caller holds, and
    /// one a callback made to the peer's query it was handed under the query's arrival. Only the
    /// hold on the link's replies the turn raised is let go of.
    Turn,
}

/// The engine's query plane ([`wz_session_core::query_plane`]): the Finals its queryables still
/// owe, the generation of each link's queries and the calls the session's own get begins, under
/// the port's locks. The plane is shared with what answers outside the session's lock, and
/// everything that shares it lies in the engine, which a kept query reaches by a weak handle
/// alone, so none of them reads a row of its held Finals after the arena that lent them went.
pub(super) type QueryPlane<Abi> = wz_session_core::query_plane::QueryPlane<CoopCalls<Abi>>;

// The rows a form that lays its state out at the open lends the queries answered; the on-use form
// counts them in its own tables and names none.
#[cfg(not(wz_on_use))]
pub(crate) use wz_session_core::query_plane::{FinalHold, KeptRow};
pub(super) use wz_session_core::query_plane::{FinalHolds, HeldFinals, Kept, KeptRows};

/// The queries the plane answers and the answers of those programs keep, of the session's policy:
/// named where a value of it is made (`state_places`, tests).
pub(super) type PlaneHolds = FinalHolds<crate::StatePolicy, Kept<crate::StatePolicy>>;

#[cfg(feature = "local-queryable")]
pub(super) use wz_session_core::query_plane::LOCAL_QUERY;

/// The row of the plane's held Finals a get of the session's own takes before any of its legs is
/// issued.
#[cfg(feature = "local-queryable")]
pub(super) type OwnFinalHold<'a, Abi> =
    wz_session_core::query_plane::OwnFinalHold<'a, CoopCalls<Abi>>;

/// The calls begun on the queryables of the session one of its own gets reached, held in the get's
/// own frame: `MAX_QUERYABLES` row addresses and a length (808 bytes on a 64-bit target and 404 on
/// a 32-bit one at the build's default of 100 queryables), nested at most `MAX_PENDING_FINALS`
/// deep.
#[cfg(feature = "local-queryable")]
pub(super) type Asked<Abi> = wz_session_core::query_plane::Asked<CoopCalls<Abi>>;

// A call is a row's address alone, whatever set's callback the row holds; the stack cost stated on
// `Asked` holds while it stays so.
#[cfg(feature = "local-queryable")]
const _: () = assert!(
    core::mem::size_of::<QueryableCall<wz_capi_port::PortCallbacks>>()
        <= core::mem::size_of::<usize>()
);

/// A plane that holds the Finals of at most `rows` queries at once, in rows lent from an arena
/// the test leaks, or counted where the tables take their memory on use. Only the registry's tests
/// ask one, which a build whose faces' sets are lent their rows runs, or one whose tables take
/// their memory on use where its faces can depart, and only with the queryables a plane holds
/// Finals for (`test_faces::state_of`).
#[cfg(all(
    test,
    feature = "queryable",
    any(
        wz_face_spans,
        all(wz_on_use, feature = "std", feature = "liveliness", feature = "listen")
    )
))]
pub(super) fn leaked_plane<Abi: EngineCallbacks>(rows: usize) -> Box<QueryPlane<Abi>> {
    let holds = leaked_holds(rows);
    let mut place = Box::<QueryPlane<Abi>>::new_uninit();
    // SAFETY: the box's place is valid for writes of the plane, which stays there.
    unsafe {
        QueryPlane::init_at(
            core::ptr::NonNull::from(&mut *place).cast::<QueryPlane<Abi>>(),
            holds,
        );
        place.assume_init()
    }
}

/// The Finals of at most `rows` queries, in rows lent from an arena the test leaks.
#[cfg(all(test, wz_face_spans, feature = "queryable"))]
fn leaked_holds(rows: usize) -> PlaneHolds {
    use wz_session_core::bounded::Arena;
    let held = Arena::table_bytes::<FinalHold>(rows)
        .and_then(|held| held.checked_add(Arena::table_bytes::<KeptRow>(rows)?))
        .expect("rows the address space holds");
    let arena: &'static mut crate::arena::SessionArena = Box::leak(Box::new(
        crate::arena::SessionArena::of_bytes(held, &crate::arena::AllocatorMemory)
            .expect("the host has the memory"),
    ));
    let mut lend = arena.placer();
    let holds = FinalHolds::keeping(lend.table(rows), Kept::over(lend.table(rows)));
    lend.whole().expect("the arena has the rows");
    holds
}

/// The Finals of at most `rows` queries, counted, taking their rows at the first query held.
#[cfg(all(
    test,
    wz_on_use,
    feature = "queryable",
    feature = "std",
    feature = "liveliness",
    feature = "listen"
))]
fn leaked_holds(rows: usize) -> PlaneHolds {
    use wz_session_core::bounded::BoundedVec;
    FinalHolds::keeping(
        BoundedVec::counted(rows),
        Kept::over(BoundedVec::counted(rows)),
    )
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// How many arrivals at a queryable were refused for want of a row to hold their Final, or
    /// of room among the Requests the reader keeps for a link it owes answers (`parked`).
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn queries_refused(&self) -> u64 {
        #[cfg(wz_owes_answers)]
        let kept = self.requests_refused();
        #[cfg(not(wz_owes_answers))]
        let kept = 0;
        self.plane.refused().saturating_add(kept)
    }

    /// How many Requests were refused for want of room among those the reader keeps.
    #[cfg(all(test, feature = "std", wz_owes_answers))]
    fn requests_refused(&self) -> u64 {
        self.requests_kept.refused()
    }

    /// How many replies and Finals were dropped for a place that holds another session than their
    /// query came on.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn queries_stale(&self) -> u64 {
        self.plane.stale()
    }

    /// How many answers of the session's reader found no place while their link had no room: replies
    /// refused to their callbacks for want of a head or the bytes to hold them, and refused
    /// Requests' Finals a link's row had no place for (`owed::OwedAnswers::unheld`).
    #[cfg(all(test, feature = "std", wz_owes_answers))]
    pub(crate) fn replies_unheld(&self) -> u64 {
        self.answers_owed.unheld()
    }

    /// How many answers the reader owed a link were sent past its wait for room, left to the
    /// session's expiry policy (`owed::OwedAnswers::expired`).
    #[cfg(all(test, feature = "std", wz_owes_answers))]
    pub(crate) fn answers_expired(&self) -> u64 {
        self.answers_owed.expired()
    }

    /// Keep the query `row` names while its callbacks may run, from whichever thread makes the keep,
    /// as zenoh's query and zenoh-pico's are kept wherever they are held: one hold more of its row,
    /// which its Final waits for ([`FinalHolds::keep`]). The row answered is `row` itself; `None`,
    /// holding nothing, for a query no row holds or that only keeps hold, whose callbacks all
    /// returned, since a hold taken then could come after the Final it was meant to keep. Refused
    /// as [`super::SessionApi::keep_query`] says.
    pub(super) fn keep_row(&self, row: QueryRow) -> Result<Option<QueryRow>, Refusal> {
        if super::SessionApi::is_closed(self) {
            return Err(Refusal::Closed);
        }
        // A close that waits for the session's threads takes nothing more to keep, and gives back
        // what the program keeps already as it closes.
        #[cfg(feature = "held-close")]
        if self.close_held() {
            return Err(Refusal::Closed);
        }
        #[cfg(feature = "router")]
        if row.generation == super::router_role::ROUTED_QUERY {
            return self.keep_routed(row);
        }
        match self
            .plane
            .with_holds(|holds| holds.keep(row.generation, row.rid))
        {
            Some(true) => Ok(Some(row)),
            Some(false) => Ok(None),
            None => Err(Refusal::TableFull),
        }
    }

    /// Write one reply to the query `row` names, whose key is `key`, by `write` into a responder
    /// built from what the query's row keeps ([`FinalHolds::answer_of`]), from whichever thread
    /// makes it. A reply made while a call or the query's dispatch holds it joins the turn of the
    /// call that runs: a hold it raises on the link's replies is marked in the row and let go of
    /// as that call ends, so the call's replies and its Final leave in one send; with no call
    /// running ([`FinalHolds::raise`]), the reply lets go of the hold itself. One made under a keep alone is
    /// a turn of its own, under the keep its caller holds for the call, as a kept query's owned
    /// copy holds it until the last of its clones is let go of, so it takes no keep and the Final
    /// cannot leave before it. `Err(None)` for a closed session, which answers nothing;
    /// `Err(Some(ReplyError::NoQuery))` for a row no query of the session holds: one whose Final
    /// left, or a link generation or request id it never answered.
    pub(super) fn reply_row<R>(
        &self,
        row: QueryRow,
        key: &str,
        write: impl FnOnce(&mut dyn ReplyOut) -> R,
    ) -> Result<R, Option<ReplyError>> {
        if super::SessionApi::is_closed(self) {
            return Err(None);
        }
        #[cfg(feature = "router")]
        if row.generation == super::router_role::ROUTED_QUERY {
            return self.reply_routed(row.rid, write);
        }
        let Some(found) = self
            .plane
            .with_holds(|holds| holds.answer_of(row.generation, row.rid))
        else {
            return Err(Some(ReplyError::NoQuery));
        };
        let answer = Answer {
            generation: row.generation,
            rid: row.rid,
            accept: found.accept,
            qos: found.qos,
            facts: KeyFacts::of(key),
            at: found.at,
            raised: Cell::new(found.in_call && found.raised),
        };
        let written = self.write_answer(&answer, key, write);
        let raised = answer.raised.get();
        // A hold the reply raised while no call of the query runs, past the end of the call whose
        // row it was made by, has no call's end to let it go: the reply's own turn does.
        let joined = found.in_call
            && (!raised
                || found.raised
                || self
                    .plane
                    .with_holds(|holds| holds.raise(row.generation, row.rid)));
        if !joined {
            self.answer(row.generation, row.rid, Release::Turn, raised);
        }
        Ok(written)
    }

    /// `write` into a responder built from `answer`, whose key is `key`: every reply it makes
    /// written where the answer's record says ([`Replying`]).
    // Out of line: a reply in its query's turn and one by a kept query each inlined the build.
    #[inline(never)]
    fn write_answer<R>(
        &self,
        answer: &Answer,
        key: &str,
        write: impl FnOnce(&mut dyn ReplyOut) -> R,
    ) -> R {
        let mut replying = Replying {
            to: ReplyTo {
                engine: self,
                answer,
            },
            key,
            responder: HeldResponder::default(),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        write(&mut replying)
    }

    /// The replies a query whose selector carries `parameters` accepts, read as the session's API
    /// reads them.
    pub(super) fn accepts(&self, parameters: Option<&[u8]>) -> ReplyKeyExpr {
        ReplyKeyExpr::from_parameter_bytes_in(self.reply_keys, parameters)
    }

    /// Keep what each reply to the query `rid` on the link of `generation` is built from in its
    /// row as its queryables are about to be asked: the replies it accepts and its QoS
    /// ([`FinalHolds::answering`]), which every reply by its row reads, from any thread.
    pub(super) fn answering(
        &self,
        generation: u64,
        rid: wz_session_core::wire_id::RequestId,
        accept: ReplyKeyExpr,
        qos: wz_session_core::sample::QosLevel,
    ) {
        self.plane.with_holds(|holds| {
            holds.answering(generation, rid, accept, qos);
        });
    }
}
