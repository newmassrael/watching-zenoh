// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery of a query to the session's queryables one at a time, in a session whose read steps
//! its one link itself (`direct`): a Request read where its frame lies, and the session's own get
//! (`Session::hand_own_get`) read where its options lie.
//!
//! The query is read off its Request under the session's lock into the read's own frame
//! (`PinnedQuery`), nothing of it copied: its key is the frame's, the face's peer's literal, or
//! composed in a buffer of this frame where an alias and a suffix join, and every other part lies
//! in the frame, which the pump holds through the read. The peer and its buffer are written only
//! by the dispatch of the face's records, which the read makes one at a time and which waits for
//! this walk; a read from a callback reads nothing; and the face's tables are given back only when
//! the face is taken out, which a session of its dial face alone never does, a close from a
//! callback included. Every queryable it reaches is pinned there, in that one hold: a call begun on
//! its row, as zenoh-pico takes the queryables a query reaches under its lock. The query's Final is
//! held through the calls by its arrival, which the walk lets go of after the last one returned. The lock is let go of, the query is handed to each callback in the table's
//! order, whose replies are held on the query's link until its Final leaves with them, and each
//! call is ended with no lock held, so a callback finds the session free. A queryable a callback
//! declares is handed the next query and not this one. With no call left the query owes its
//! Final, which waits for any hold a callback kept.
//!
//! A Request the lent form does not represent is walked the same way, read off its owned projection
//! (`QueryPeer::pin_request`): what the record does not hold itself lies in a room of the walk's
//! frame. No
//! query of the frame then reaches the queries' plane of its dispatch: the walk owes the Final of
//! one no queryable answers as of one some did.

use super::*;
use wz_capi_port::EngineCallbacks;

use wz_session_core::driver_loop::InPlaceRecord;
use wz_session_core::query::pinned::{PinnedQuery, QueryRoom};
use wz_session_core::session_tables::PinnedSubscribers;

use super::direct::{ReadRecords, RecordActions, RecordsLent};
use super::pinned::QueryFrom;

/// What the walk of a peer's query reads of the face it came from, beside the session's tables:
/// the face and its generation (the records' fields), and the calls that answer through the face's
/// kind (a link's actions; a group's records answer nothing under the session's lock). The records
/// are the read's one type (`direct::ReadRecords`), so the walk is one body for every kind of face.
impl<X: RecordActions, Abi: EngineCallbacks> RecordsLent<'_, X, Abi> {
    /// The walk of the query `rid`, whose row is in `plane`, the session's, owes its Final, of
    /// `qos`, and lets go of it.
    pub(super) fn owe_query_final(
        &self,
        plane: &super::QueryPlane<Abi>,
        rid: wz_session_core::wire_id::RequestId,
        qos: wz_session_core::sample::QosLevel,
    ) {
        let left = super::direct::keep_final(
            plane,
            self.generation,
            self.face.at(),
            rid,
            qos,
            &self.refused,
        );
        #[cfg(wz_owes_answers)]
        if left {
            self.left_unsent.set(true);
        }
        #[cfg(not(wz_owes_answers))]
        let _ = left;
    }

    /// Hold the replies the face sends until the end of the turn that raised the hold
    /// (`Session::answer`), and say whether this call raised it.
    pub(super) fn hold_answers(&self) -> bool {
        self.answer.hold_replies()
    }

    /// Leave the Final of the Request `rid` the step refused for want of a row, of `qos`, on the
    /// reader's stack, for the face's mark to keep once the session's lock is let go of
    /// (`DirectSink::keep_refused`).
    pub(super) fn leave_refused(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        qos: wz_session_core::sample::QosLevel,
    ) {
        self.refused
            .set(Some(wz_session_core::query_plane::UnsentFinal::of(
                self.generation,
                rid,
                self.face.at(),
                qos,
            )));
    }
}

/// A peer's query as each queryable it reaches is shown it, with the node at the far end of its
/// face's link.
struct PeerQuery<'a, 'q> {
    query: &'a PinnedQuery<'q>,
    #[cfg_attr(not(feature = "link-peer"), allow(dead_code))]
    from: &'a QueryFrom,
}

impl wz_session_core::query_sink::ShownQuery for PeerQuery<'_, '_> {
    // Out of line: an ABI's callback may show the record to its program and to its library, each in
    // a frame of its own, and both are made by this one body.
    #[inline(never)]
    fn shown(&self) -> wz_session_core::query_sink::QueryRef<'_> {
        #[cfg_attr(not(feature = "link-peer"), allow(unused_mut))]
        let mut record = self.query.record();
        #[cfg(feature = "link-peer")]
        {
            record.link_peer = self.from.link_peer;
        }
        record
    }
}

/// The queries of a face as its dispatch tells of their Finals. A Request its dispatch
/// leaves owing ends there, as a walk's query ends at the walk's end
/// (`RecordsLent::owe_query_final`): nothing of it was handed to a queryable, so no reply of it waits
/// for the Final, and no later record or event of the face looks for it.
pub(super) struct Arriving<
    'a,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    engine: &'a Session<L, C, Abi>,
    records: &'a ReadRecords<'a, L, C, Abi>,
}

impl<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Arriving<'a, L, C, Abi>
{
    /// The queries the face `records` reads, as the plane of `engine` keeps them.
    pub(super) fn of(
        engine: &'a Session<L, C, Abi>,
        records: &'a ReadRecords<'a, L, C, Abi>,
    ) -> Self {
        Self { engine, records }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    wz_session_core::reply_stage::RequestFinals for Arriving<'_, L, C, Abi>
{
    fn arrive(&mut self, rid: wz_session_core::wire_id::RequestId) -> bool {
        let (generation, at) = (self.records.generation, self.records.face.at());
        self.engine
            .plane
            .with_holds(|holds| holds.arrive(generation, rid, at))
    }

    fn arrive_asked(
        &mut self,
        rid: wz_session_core::wire_id::RequestId,
        accept: Option<wz_session_core::reply_acceptance::ReplyKeyExpr>,
        qos: wz_session_core::sample::QosLevel,
    ) -> bool {
        let (generation, at) = (self.records.generation, self.records.face.at());
        // Every reply to the query, from any thread, is built from what its row keeps
        // (`Session::reply_query`).
        self.engine
            .plane
            .with_holds(|holds| holds.arrive_answering(generation, rid, at, accept, qos))
    }

    fn owe_final(
        &mut self,
        rid: wz_session_core::wire_id::RequestId,
        qos: wz_session_core::sample::QosLevel,
    ) {
        self.records.owe_query_final(&self.engine.plane, rid, qos);
    }

    fn close(&mut self, rid: wz_session_core::wire_id::RequestId) {
        let generation = self.records.generation;
        self.engine
            .plane
            .with_holds(|holds| holds.close(generation, rid));
    }

    fn forget(&mut self, rid: wz_session_core::wire_id::RequestId) {
        let generation = self.records.generation;
        self.engine
            .plane
            .with_holds(|holds| holds.forget(generation, rid));
        self.records.owe_query_final(
            &self.engine.plane,
            rid,
            wz_session_core::sample::QosLevel::DEFAULT,
        );
    }

    /// The Request is answered with its Final alone: no callback runs for it, and its requester is
    /// told the query is over rather than left to its own timeout. zenoh-pico sends nothing for a
    /// query it cannot build (`vendor/zenoh-pico/src/session/queryable.c` @
    /// `z_result_t ret = _Z_RC_IS_NULL(&query) ? _Z_ERR_SYSTEM_OUT_OF_MEMORY : _Z_RES_OK;`), a
    /// difference this engine decides (`docs/upstream-parity.md` section 7). Where the build keeps
    /// Finals in their rows the Final is left to the read's step, which, once the session's lock is
    /// let go of, has the mark of the face it came by keep it with what the reader owes the face's
    /// link (`DirectSink::keep_refused`). Elsewhere it is sent as a Final no row holds is, at once.
    fn refused(
        &mut self,
        rid: wz_session_core::wire_id::RequestId,
        qos: wz_session_core::sample::QosLevel,
    ) {
        self.records
            .leave_refused(rid, self.engine.wire_dialect.final_qos(qos));
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The hand-off of a lent Request (`DirectSink::request`) for one the lent form does not
    /// represent: its owned projection, read under `held`, handed as a lent one is. Out of line, so the lent walk's frame does not hold the projection's.
    #[inline(never)]
    pub(super) fn hand_projected_query(
        &self,
        held: LiveCore<'_, L, C, Abi>,
        records: &ReadRecords<'_, L, C, Abi>,
        record: &InPlaceRecord<'_, '_>,
    ) {
        #[cfg(test)]
        self.takes
            .projected_queries
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        if let Some(request) = wz_session_core::query::pinned::project_request(record) {
            self.hand_owned_query(held, records, &request);
        }
    }

    /// Hand the query of `request`, the owned projection of a Request of the face `records` reads
    /// that the lent form does not represent, read under `held`, to each queryable
    /// it reaches, one call at a time with the session let go of, then owe its Final. A Request
    /// no queryable is handed sends what its dispatch owes. Out of line, so the room the query's
    /// parts lie in is in a frame of its own.
    #[inline(never)]
    pub(super) fn hand_owned_query(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        records: &ReadRecords<'_, L, C, Abi>,
        request: &wz_session_core::wire::RequestOwned,
    ) {
        let (mut room, mut asked) = (QueryRoom::default(), None);
        let mut hand = held.0.hand();
        let mut arriving = Arriving::of(self, records);
        #[cfg(feature = "session-close-ingress")]
        hand.ask_as(records.face, records.answer.proven_peer());
        let mut pinned =
            hand.pin_owned_query(records.face, request, &mut room, &mut asked, &mut arriving);
        let Some(query) = &mut pinned else {
            return;
        };
        // SAFETY: what the query borrows outlives the walk, which holds it no longer than this
        // call: `request` is the caller's, `room`, `asked` and `pinned` stay in this frame, untouched,
        // and the face's peer and its buffer are neither written nor let go of while it runs (see the
        // module's docs).
        let query = unsafe { super::past_the_lock(query, request) };
        self.hand_query(held, records, query);
    }

    /// Hand `query`, which `from` says where it came from, to the queryable `entity`, a call begun
    /// on it ([`Self::ask_queryable`]). The call holds nothing of the query: its dispatch holds the
    /// query's Final until every call of it returned (`RecordsLent::owe_query_final`), so a call's end
    /// sends none. What a reply of the call may leave, from this thread or another, is the hold on
    /// the link's replies, which another thread's turn kept the walk from raising
    /// ([`Self::hand_query`]), marked in the query's row while the call runs
    /// (`FinalHolds::calling`, `FinalHolds::raise`): it is let go of here, so no later call nor
    /// another query's reply waits behind it, and a reply made after this end lets go of its own.
    /// The caller ends the call.
    // Left to the compiler: written into the one hand-out of a build whose queries are its peers'
    // alone, where what the callback shows its program lies beside the query it is read off, and one
    // body where the session's own gets reach its queryables too.
    fn run_peer_queryable(
        &self,
        entity: &super::EntityLatched<Abi>,
        query: &PinnedQuery<'_>,
        from: &QueryFrom,
    ) {
        let rid = query.rid();
        // Only a build whose replies may wait for their Final raises the hold a call marks.
        const MARKS: bool = cfg!(feature = "query-replies-with-final");
        if MARKS {
            self.plane
                .with_holds(|holds| holds.calling(from.generation, rid));
        }
        let row = wz_capi_port::QueryRow {
            generation: from.generation,
            rid,
        };
        self.ask_queryable(
            entity,
            &PeerQuery { query, from },
            row,
            #[cfg(feature = "link-history-gate")]
            from.generation,
        );
        if MARKS
            && self
                .plane
                .with_holds(|holds| holds.take_raised(from.generation, rid))
        {
            self.answer(from.generation, rid, super::query::Release::Turn, true);
        }
    }

    /// Make the calls one pin began in `calls` on the queryables `query` reaches, in the table's order
    /// and with no lock held, each shown the query and `from`, where it came from
    /// ([`Self::run_peer_queryable`]); a pin that did not reach the table's end (`whole`) is taken up
    /// again where it stopped. A queryable is handed the query whether or not the session closed
    /// meanwhile, and an undeclared one nothing.
    #[inline(always)]
    fn call_queryables(
        &self,
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
        whole: bool,
        query: &mut PinnedQuery<'_>,
        from: &QueryFrom,
    ) {
        self.make_calls(
            calls,
            whole,
            false,
            query,
            |entity, query| {
                self.run_peer_queryable(entity, query, from);
                #[cfg(test)]
                self.takes
                    .pinned_queries
                    .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            },
            |held, query, calls| self.pin_query(held, query, calls),
        );
    }

    /// Hand `query`, read under `held` for the face `records` reads, to each queryable it
    /// reaches, one call at a time with the session let go of: every row it reaches is pinned in
    /// the one hold that read it, a call begun on each (`Self::pin_query`), and the calls are made
    /// after the lock in the table's order, in this frame, by the loop that makes every sample's and
    /// token's (`Self::make_calls`). Each callback's replies are held in the face's open frame
    /// (`run_peer_queryable`), and the query's Final by its arrival, which this dispatch lets go of
    /// once the calls returned. Then the query owes its Final, sent at once unless a callback keeps
    /// the query, and what was held leaves with it. Nothing of the hand-out reads the face the query
    /// came from, whose replies wait where this held them: one walk for the engine, which a
    /// link's face and a group's share. Each queryable is shown the node at the far end of that
    /// face's link, read with the query.
    // Left to the compiler: one body where a lent query and an owned one's projection both reach
    // the queryables through it, and no frame of its own in a build that keeps no projection.
    pub(super) fn hand_query(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        records: &ReadRecords<'_, L, C, Abi>,
        query: &mut PinnedQuery<'_>,
    ) {
        let from = QueryFrom {
            generation: records.generation,
            #[cfg(feature = "link-peer")]
            link_peer: link_peer_of(&held.0.faces, records.face),
        };
        // What each reply to the query is built from is in its row since it arrived
        // (`Arriving::arrive_asked`).
        let (rid, qos) = (query.rid(), query.qos());
        let generation = from.generation;
        let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
        let whole = self.pin_query(&mut held, query, &mut calls);
        // The callbacks' replies wait in the face's open frame and leave in one send once the last
        // of them returned (`query-replies-with-final`). No window is open meanwhile: what else is
        // sent, on this thread or another, goes at once. In the one-lock form the face's link is
        // kept by the session's lock alone, so the hold is raised under it; elsewhere under the
        // read slot the read holds.
        #[cfg(wz_one_lock)]
        let replies = records.hold_answers();
        drop(held);
        #[cfg(not(wz_one_lock))]
        let replies = records.hold_answers();
        self.call_queryables(&mut calls, whole, query, &from);
        // The held replies are written on the link, so they leave as every send of an answer does,
        // under the face's send place, which the read holds none of: another thread's reply may
        // write the same frame. They leave before the Final is owed: until then the query's row
        // stands, which names the place, and the loss of a reply is read before its query is ended.
        if cfg!(feature = "query-replies-with-final") && replies {
            self.answer(generation, rid, super::query::Release::Turn, true);
        }
        // A session closed by a callback sends nothing more. The query's row lies under the plane's
        // own lock and the Final's send asks the session again.
        if !self.is_closed() {
            records.owe_query_final(&self.plane, rid, qos);
        }
    }

    /// Ask the session's own queryables the get of this session `own` holds a row for, inside the get
    /// and with no lock held while one answers, as zenoh-pico's `_z_session_deliver_query_locally`
    /// does after the query went out: pinned and called by the one walk a peer's query takes
    /// ([`Self::hand_query`]), each on the caller's thread, one whose callback this thread is inside of
    /// as well (`vendor/zenoh-pico/src/session/queryable.c` @
    /// `qle_info->_callback(&query, qle_info->_arg);`). The Final is owed once the last of them
    /// returned, at once when none matched, so it reaches the get after their answers; a kept
    /// query holds it longer. `query` is read where it lies. Whether the get still stood to be
    /// asked (one cancelled since asks none), and `None` on a session closed meanwhile. A query
    /// whose value lies in a buffer of shared memory (`shm`) hands it as the range of the page a
    /// receiver of this session views, which a queryable that keeps the value takes a share of, as
    /// the session's own subscriber is handed a put's buffer; a buffer that gives no view is handed
    /// its bytes.
    // Out of line: the room of the pinned calls lies in this frame and not in the issue's.
    #[cfg(feature = "local-queryable")]
    #[inline(never)]
    pub(super) fn hand_own_get(
        &self,
        own: query::OwnFinalHold<'_, Abi>,
        query: &QueryAsk<'_>,
        keyexpr: &str,
        #[cfg(feature = "transport-shm")] shm: InShm<'_>,
        ended: &core::cell::Cell<Option<EndedGets>>,
    ) -> Option<bool> {
        let (rid, qos) = (own.rid(), query.parts.qos);
        #[cfg(feature = "transport-shm")]
        let view = shm.and_then(wz_session_core::extshm::ShmSendHandle::receiver_view);
        #[cfg(feature = "transport-shm")]
        let shared = view.as_ref();
        #[cfg(not(feature = "transport-shm"))]
        let shared = None;
        let (mut joined, mut asked) = (alloc::vec::Vec::new(), None);
        // A get whose Query the wire refuses is one no link could carry either: it asks no
        // queryable, and its Final is owed as one that matched none.
        let mut get = query
            .own_query(rid, keyexpr, shared, &mut joined, &mut asked)
            .ok();
        let accept = self.accepts(get.as_ref().and_then(|get| get.record().parameters));
        let mut held = self.live()?;
        if registry::own_get_of(tables(&held.0.app), rid).is_none() {
            return Some(false);
        }
        let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
        let from = QueryFrom {
            generation: query::LOCAL_QUERY,
            #[cfg(feature = "link-peer")]
            link_peer: None,
        };
        let whole = get
            .as_mut()
            .is_none_or(|get| self.pin_query(&mut held, get, &mut calls));
        // The session's own leg is the last the issue asks, so its Final owed now may end the get,
        // which the delivery after the issue hands out.
        let end = |core: &mut EngineState<L, C, Abi>| {
            self.plane
                .with_holds(|holds| holds.owe(query::LOCAL_QUERY, rid, qos));
            if own.release().is_some() {
                core.hand().end_local_leg(rid);
                self.note_ended_gets(core, ended);
            }
        };
        match &mut get {
            Some(get) if !whole || !calls.is_empty() => {
                drop(held);
                self.answering(query::LOCAL_QUERY, rid, accept, qos);
                self.call_queryables(&mut calls, whole, get, &from);
                // A callback may have closed the session, whose close then ends the get.
                let _ = self.live_or_unreleased(end);
                // What waits for this answer runs behind the end of the get, handed out here.
                #[cfg(feature = "replay-cache")]
                {
                    self.end_gets(ended.take());
                    self.run_answered(Some(wz_capi_port::QueryRow {
                        generation: query::LOCAL_QUERY,
                        rid,
                    }));
                }
            }
            _ => end(&mut held.0),
        }
        Some(true)
    }
}
