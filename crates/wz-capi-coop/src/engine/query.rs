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
//! The session's own get (`local-queryable`) is handed to the queryables it reaches by the same
//! walk, inside the call. Nothing of the query is copied: a queryable whose callback the asking
//! thread is inside of is called there too, as zenoh-pico calls it.
//!
//! The holds are rows of a fixed table, as many as the session's `MAX_PENDING_FINALS`. A query that
//! arrives when every row is taken is refused, counted and told in the log: it is not handed to a
//! callback, and its asker is answered with an Err that says why, where a queryable would have been
//! asked, and its Final, so that it neither waits its time out nor reads that nothing answers its
//! key. A session on a host keeps rows for more queries than a program holds unanswered (their
//! memory is touched as they are used), and one of a target with no host the few it states.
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
use wz_session_core::query::{stage_answer, AnswerOf};
use wz_session_core::query_sink::{QueryAnswer, ReplyError, ReplyFrom, ShownQuery};
use wz_session_core::reply_acceptance::ReplyKeyExpr;
#[cfg(feature = "node-clock")]
use wz_session_core::reply_stage::{ReplyClock, ReplyStamp};
use wz_session_core::reply_stage::{ReplyParts, StagesReplies};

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

/// The id the session's tables numbered the queryable of `row` by, which a gated publisher names
/// its history by (`link-history-gate`): `None` for a row of another kind.
#[cfg(feature = "link-history-gate")]
pub(super) fn queryable_id<Abi: EngineCallbacks>(
    row: &super::EntityLatched<Abi>,
) -> Option<wz_session_core::wire_id::EntityId> {
    row.queries().map(|queryable| queryable.shown.0)
}

/// Hand `query` to the callback of the queryable `row`, which a call was begun on, with `at`, which
/// it answers and keeps the query by, and the queryable's id, unless the queryable was undeclared
/// since the call was begun: the one place a query is handed to a queryable's callback.
pub(super) fn ask<Abi: EngineCallbacks>(
    row: &super::EntityLatched<Abi>,
    query: &impl ShownQuery,
    at: QueryRow,
) {
    if row.retired() {
        return;
    }
    if let Some(queryable) = row.queries() {
        queryable.sink.ask(query, at, queryable.shown.0);
    }
}

/// What each reply of one turn of an answer is built from, read off its query's row
/// ([`FinalHolds::answer_of`]) by the thread that makes the reply: the query's link generation
/// and request id, which name it, the replies it accepts, its QoS and the place it came by. Where the reply is written reads it by reference ([`ReplyTo`]) and writes `raised`
/// through it.
pub(super) struct Answer {
    pub(super) generation: u64,
    pub(super) rid: wz_session_core::wire_id::RequestId,
    pub(super) accept: ReplyKeyExpr,
    pub(super) qos: wz_session_core::sample::QosLevel,
    /// The place of the engine the query's row came by, which its replies go to while that place
    /// holds the session of `generation`.
    pub(super) at: usize,
    /// Whether a reply of the query told as sent was lost, so it takes no other
    /// (`RowAnswer::short`).
    #[cfg(any(wz_holds_in_call, wz_owes_answers, feature = "replay-cache"))]
    pub(super) short: bool,
    /// Whether a reply of the query was refused for want of room and not made again yet
    /// (`RowAnswer::refused`).
    pub(super) refused: bool,
    /// Whether the reply's maker goes on from it where it is refused for want of room
    /// ([`ReplyFrom::goes_on`]).
    #[cfg(feature = "replay-cache")]
    pub(super) goes_on: bool,
    /// Whether the reply is made inside the program's own transport, where it is refused
    /// ([`super::Shut::InCall`]).
    #[cfg(feature = "app-transport")]
    pub(super) in_transport: bool,
    /// Whether a call of the query's own runs, the callback the reply is made in where the calling
    /// thread is the session's reader (`RowAnswer::in_call`).
    #[cfg(wz_replies_wait)]
    pub(super) in_call: bool,
    /// Whether the turn holds the link's replies: raised by an earlier reply of the call the reply
    /// joins, or by this one, which the turn's end lets go of.
    pub(super) raised: Cell<bool>,
}

/// Where a reply of one answer is written: by the engine, where the answer's record says
/// ([`Answer::at`], read off the row for the reply): onto that place's link, into the link's
/// transmit slot under the session's lock, to the session's own get, or to the router that handed the
/// session the query. Nothing is staged outside the link's own open frame, where zenoh-pico's `z_query_reply` sends its reply at the call
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (_z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`),
/// so a query is answered with no buffer of its replies and as many replies as its queryable makes;
/// the payload bound the session states (`MAX_REPLY_PAYLOAD_BYTES`) still refuses a longer one.
/// The query's Final follows when its hold is let go of ([`Session::answer`]). The first reply
/// of a call holds the link's replies in that frame, through the record's `raised`, so the rest
/// and the Final leave with it in one send at the end of the turn. Each reply is built by the
/// session core's one staging body ([`stage_answer`]) from the answer's record, which every
/// engine shares.
struct ReplyTo<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> {
    engine: &'a Session<L, C, Abi>,
    answer: &'a Answer,
    /// The reply's payload as a buffer its maker gave ([`ReplyFrom::buffer`]), which the session's own
    /// get is given on and every other place is lent.
    #[cfg(feature = "transport-shm")]
    buffer: Option<wz_session_core::extshm::ShmSendHandle>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> StagesReplies
    for ReplyTo<'_, L, C, Abi>
{
    // Its one staging body is made in the reply's own frame, over which the link writes.
    #[inline(always)]
    fn stage_reply(&mut self, parts: &ReplyParts<'_>) -> Result<(), ReplyError> {
        let (engine, answer) = (self.engine, self.answer);
        #[cfg(all(feature = "transport-shm", feature = "local-queryable"))]
        if let Some(told) = engine.give_own_get(answer, parts, &mut self.buffer) {
            return told;
        }
        #[cfg(feature = "transport-shm")]
        {
            parts.over(self.buffer.as_ref(), |parts| {
                engine.send_reply(answer, parts)
            })
        }
        #[cfg(not(feature = "transport-shm"))]
        {
            engine.send_reply(answer, parts)
        }
    }
}

/// What the end of a turn of an answer lets go of ([`Session::answer`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Release {
    /// One hold of the query's Final: its callback returned. Only a query the router handed takes
    /// one for a call (`Session::run_peer_queryable` takes none), and an answer its program goes on
    /// with (`Session::answer_kept`).
    #[cfg(any(feature = "router", feature = "replay-cache"))]
    Hold,
    /// One keep of the query, and its hold: the program let the query go.
    Kept,
    /// Nothing of the query: a reply to a kept query was made under the keep its caller holds, and
    /// one a callback made to the peer's query it was handed under the query's arrival. Only the
    /// hold on the link's replies the turn raised is let go of.
    Turn,
}

/// The engine's query plane ([`wz_session_core::query_plane`]): the Finals its queryables still
/// owe and the generation of each link's queries, under the port's locks. The plane is shared with what answers outside the session's lock, and
/// everything that shares it lies in the engine, which a kept query reaches by a weak handle
/// alone, so none of them reads a row of its held Finals after the arena that lent them went.
pub(super) type QueryPlane<Abi> = wz_session_core::query_plane::QueryPlane<CoopCalls<Abi>>;

// The rows a form that lays its state out at the open lends the queries answered.
#[cfg(not(wz_rows_apart))]
pub(super) use wz_session_core::query_plane::FinalRoom;
#[cfg(any(wz_rows_apart, all(test, wz_face_spans)))]
pub(crate) use wz_session_core::query_plane::{FinalHold, RefusedReplies};
pub(super) use wz_session_core::query_plane::{FinalHolds, HeldFinals, RefusedRows};

/// The queries the plane answers, of the session's policy: named where a value of it is made
/// (`state_places`, tests).
pub(super) type PlaneHolds = FinalHolds<crate::StatePolicy>;

#[cfg(feature = "local-queryable")]
pub(super) use wz_session_core::query_plane::LOCAL_QUERY;

/// The row of the plane's held Finals a get of the session's own takes before any of its legs is
/// issued.
#[cfg(feature = "local-queryable")]
pub(super) type OwnFinalHold<'a, Abi> =
    wz_session_core::query_plane::OwnFinalHold<'a, CoopCalls<Abi>>;

/// A plane that holds the Finals of at most `rows` queries at once, in rows lent from an arena the
/// test leaks. Only the registry's tests ask one, which a build whose faces' sets are lent their
/// rows runs, and only with the queryables a plane holds Finals for (`test_faces::state_of`).
#[cfg(all(test, feature = "queryable", wz_face_spans))]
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
    let held = Arena::table_bytes::<FinalHold>(rows).expect("rows the address space holds");
    let bytes = Arena::table_bytes::<RefusedReplies>(rows)
        .and_then(|refused| refused.checked_add(held))
        .expect("rows the address space holds");
    let arena: &'static mut crate::arena::SessionArena = Box::leak(Box::new(
        crate::arena::SessionArena::of_bytes(
            bytes,
            crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
        )
        .expect("the host has the memory"),
    ));
    // SAFETY: the arena holds the two tables, made one after the other from its start, once.
    let laid = unsafe { arena.laid(bytes) };
    let at = wz_session_core::bounded::At::START;
    FinalHolds::over(laid.table(at, rows), laid.table(at.past(held), rows))
}

/// The session's node clock stamps a reply left bare, where it stamps for the session's role.
#[cfg(feature = "node-clock")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> ReplyClock
    for Session<L, C, Abi>
{
    fn next_stamp(&self) -> Option<ReplyStamp> {
        let stamp = self.node_clock.view().stamp()?;
        ReplyStamp::new(stamp.time, &stamp.zid)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// How many arrivals at a queryable were refused for want of a row to hold their Final.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn queries_refused(&self) -> u64 {
        self.plane.refused()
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

    /// Whether the session holds an answer for a link that had no room for it
    /// (`owed::OwedAnswers::owing_any`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "push",
        wz_owes_answers,
        not(wz_one_link)
    ))]
    pub(crate) fn owes_answers(&self) -> bool {
        self.answers_owed.owing_any()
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
        // A query is kept as long as it runs, one a close that waits lets run on too.
        if self.has_ended() {
            return Err(Refusal::Closed);
        }
        // A close that waits for the session's threads takes nothing more to keep, and gives back
        // what the program keeps already as it closes.
        #[cfg(feature = "held-close")]
        if self.close_held() {
            return Err(Refusal::Closed);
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

    /// The session's [`super::SessionApi::reply_query`]: one reply to the query `row` names, whose
    /// key is `key`, staged from `answer` and what `from` names by the session core's one staging
    /// body ([`stage_answer`]) over what the query's row keeps ([`FinalHolds::answer_of`]), from
    /// whichever thread makes it, and written where the row says ([`ReplyTo`]). A reply made while
    /// a call or the query's dispatch holds it joins the turn of the call that runs: a hold it
    /// raises on the link's replies is marked in the row and let go of as that call ends, so the
    /// call's replies and its Final leave in one send; with no call running
    /// ([`FinalHolds::raise`]), the reply lets go of the hold itself. One made under a keep alone
    /// is a turn of its own, under the keep its caller holds for the call, as a kept query's owned
    /// copy holds it until the last of its clones is let go of, so it takes no keep and the Final
    /// cannot leave before it. A session whose close began, or that its links ended, answers nothing
    /// ([`ReplyError::SessionClosed`]); [`ReplyError::NoQuery`] for a row no query of the session holds: one whose Final left, or a
    /// link generation or request id it never answered; [`ReplyError::NoRoom`] for one the program
    /// makes from inside a call into its own transport ([`super::Shut::InCall`]).
    // In the body of the door that calls it, the one of an image: what the door was handed and what
    // the reply's send reads of it then lie in one frame, once each, and a value read for the last
    // time leaves its place to another. Apart, the door's whole frame stood under the send.
    #[inline(always)]
    pub(crate) fn reply_query(
        &self,
        row: QueryRow,
        key: &str,
        answer: &QueryAnswer<'_>,
        from: ReplyFrom<'_>,
    ) -> Result<(), ReplyError> {
        // Refused in a call of its own too, and not held as a reply its link has no room for is: a reply
        // is written into bytes by the link's own session, which is out on the send this one is made
        // inside of. The refusal is marked in its query's row, which its digest is read for.
        let shut = self.shut();
        let in_transport = shut.is_some() && self.is_in_program_call();
        if !in_transport && (shut.is_some() || self.is_closing()) {
            return Err(ReplyError::SessionClosed);
        }
        let Some(found) = self
            .plane
            .with_holds(|holds| holds.answer_of(row.generation, row.rid))
        else {
            return Err(self.unless_closed(ReplyError::NoQuery));
        };
        let record = Answer {
            generation: row.generation,
            rid: row.rid,
            accept: found.accept,
            qos: found.qos,
            at: found.at,
            #[cfg(any(wz_holds_in_call, wz_owes_answers, feature = "replay-cache"))]
            short: found.short,
            refused: found.refused,
            #[cfg(feature = "replay-cache")]
            goes_on: from.goes_on,
            #[cfg(feature = "app-transport")]
            in_transport,
            #[cfg(wz_replies_wait)]
            in_call: found.in_call,
            raised: Cell::new(found.in_call && found.raised),
        };
        let of = AnswerOf {
            responder: from.responder,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: from.ts_stack,
            #[cfg(feature = "node-clock")]
            reply_clock: self.reply_clock(),
            ..AnswerOf::new(record.rid, key, record.accept, record.qos)
        };
        let staged = stage_answer(
            &of,
            answer,
            &mut ReplyTo {
                engine: self,
                answer: &record,
                #[cfg(feature = "transport-shm")]
                buffer: from.buffer,
            },
        );
        // Refused, so no turn of the answer is left to end, and none ends under the locks of the call.
        if in_transport {
            return staged;
        }
        let raised = record.raised.get();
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
        staged.map_err(|refused| self.unless_closed(refused))
    }

    /// What a reply is answered that came to `refused` outside every call into the program's
    /// transport: the session's end, where that came meanwhile and took the query's row or its
    /// link's room.
    fn unless_closed(&self, refused: ReplyError) -> ReplyError {
        match refused {
            ReplyError::NoRoom | ReplyError::NoQuery
                if self.is_closing() || self.shut().is_some() =>
            {
                ReplyError::SessionClosed
            }
            refused => refused,
        }
    }

    /// What stamps a reply of the session that states no timestamp: the session itself, its clock's
    /// time ([`ReplyClock`]), where its `reply-auto-timestamp` policy stamps such a reply. A build
    /// whose domain leaves `on` out has none, and links no code that asks the clock.
    #[cfg(feature = "node-clock")]
    pub(super) fn reply_clock(&self) -> Option<&dyn ReplyClock> {
        if !self.stamps_replies.contains(&true) {
            return None;
        }
        Some(self)
    }

    /// The replies a query whose selector carries `parameters` accepts, read as the session's API
    /// reads them.
    #[cfg(any(feature = "local-queryable", feature = "router"))]
    pub(super) fn accepts(&self, parameters: Option<&[u8]>) -> ReplyKeyExpr {
        ReplyKeyExpr::from_parameter_bytes_in(self.reply_keys, parameters)
    }

    /// Keep what each reply to the query `rid` on the link of `generation` is built from in its
    /// row as its queryables are about to be asked: the replies it accepts and its QoS
    /// ([`FinalHolds::answering`]), which every reply by its row reads, from any thread. A peer's
    /// query has them written as it arrives (`Arriving::arrive_asked`); this is the session's own.
    #[cfg(feature = "local-queryable")]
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
