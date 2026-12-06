// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery of a peer's query to the session's queryables one at a time, in a session whose
//! read steps its one link itself (`direct`): a Request read where its frame lies.
//!
//! The query is read off its Request under the session's lock into the read's own frame
//! (`PinnedQuery`), nothing of it copied: its key is the frame's, the face's peer's literal, or
//! composed in a buffer of this frame where an alias and a suffix join, and every other part lies
//! in the frame, which the pump holds through the read. The peer and its buffer are written only
//! by the dispatch of the face's records, which the read makes one at a time and which waits for
//! this walk; a read from a callback reads nothing; and the face's tables are given back only when
//! the face is taken out, which a session of its dial face alone never does, a close from a
//! callback included. Every queryable it reaches is pinned there, in that one hold: a hold taken
//! on its Final and a call begun on its row, as zenoh-pico takes the queryables a query reaches
//! under its lock. The lock is let go of, the query is handed to each callback in the table's
//! order, whose replies are held on the query's link until its Final leaves with them, and each
//! call is ended with no lock held, so a callback finds the session free. A queryable a callback
//! declares is handed the next query and not this one. With no call left the query owes its
//! Final, which waits for any hold a callback kept. Nothing of the query is held in the round.
//!
//! A Request the lent form does not represent is walked the same way, read off its owned projection
//! (`QueryPeer::pin_request`): what the record does not hold itself lies in a room of the walk's
//! frame. No
//! query of the frame then reaches the queries' plane of its dispatch: the walk owes the Final of
//! one no queryable answers as of one some did.

use super::*;
use wz_capi_port::EngineCallbacks;

use wz_session_core::driver_loop::{InPlaceRecord, IterationEvent};
use wz_session_core::query::pinned::{PinnedQuery, QueryRoom};
use wz_session_core::row_callback::ListenerCall;
use wz_session_core::session_tables::PinnedSubscribers;

use super::direct::{RecordActions, RecordsLent};
use super::pinned::{QueryFrom, Walk};
use super::query::QueryableCall;

/// What the walk of a peer's query reads of the face it came from, beside the session's tables:
/// the face and its generation, and the calls that answer through the face's kind (a link's
/// actions, a group's replies). The walk is the engine's, compiled once for every kind of face;
/// only these calls are compiled for each.
pub(super) trait QueryFace {
    /// The face the query came from.
    fn face(&self) -> HeldFace;
    /// The face's generation, which the query is answered under.
    fn generation(&self) -> u64;
    /// Keep the key form of each query `event` carries, so a reply on its key mirrors it.
    fn keep_query_keys(&self, event: &IterationEvent<'_, '_>);
    /// Let go of the queries of the face whose Finals their dispatch owes (`QueryPlane::end_arrivals`).
    fn end_arrivals(&self);
    /// The walk of the query `rid` owes its Final, of `qos`, and lets go of it.
    fn owe_query_final(&self, rid: wz_session_core::wire_id::RequestId, qos: QosLevel);
    /// Hold the replies the face sends until [`Self::release_answers`], and say whether this call
    /// raised the hold.
    fn hold_answers(&self) -> bool;
    /// Let go of the hold [`Self::hold_answers`] raised, when `raised`, and send what it held.
    fn release_answers(&self, raised: bool);
}

impl<X: RecordActions, Abi: EngineCallbacks> QueryFace for RecordsLent<'_, X, Abi> {
    fn face(&self) -> HeldFace {
        self.face
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn keep_query_keys(&self, event: &IterationEvent<'_, '_>) {
        self.note_requests(event);
    }

    fn end_arrivals(&self) {
        RecordsLent::end_arrivals(self);
    }

    fn owe_query_final(&self, rid: wz_session_core::wire_id::RequestId, qos: QosLevel) {
        self.owe_final(rid, qos);
    }

    fn hold_answers(&self) -> bool {
        wz_session_core::response_sink::ResponseSink::hold_replies(self.answer.sink())
    }

    fn release_answers(&self, raised: bool) {
        wz_session_core::response_sink::ResponseSink::release_replies(self.answer.sink(), raised);
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// The hand-off of a lent Request (`DirectSink::request`) for one the lent form does not
    /// represent: its owned projection, read under `held`, handed as a lent one is. Out of line, so the lent walk's frame does not hold the projection's.
    #[inline(never)]
    pub(super) fn hand_projected_query(
        &self,
        held: LiveCore<'_, L, C, Abi>,
        records: &dyn QueryFace,
        record: &InPlaceRecord<'_, '_>,
    ) {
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
        records: &dyn QueryFace,
        request: &wz_session_core::wire::RequestOwned,
    ) {
        let mut room = QueryRoom::default();
        let mut hand = held.0.hand();
        let pinned = hand.pin_owned_query(
            records.face(),
            request,
            &mut room,
            &mut self
                .plane
                .arrivals(records.generation(), records.face().at()),
        );
        let Some(query) = pinned else {
            records.end_arrivals();
            return;
        };
        // SAFETY: what the query borrows outlives the walk, which holds it no longer than this
        // call: `request` is the caller's, `room` stays in this frame, and the face's peer and
        // its buffer are neither written nor let go of while it runs (see the module's docs).
        let mut query = unsafe { past_the_lock(query, request) };
        self.hand_query(held, records, &mut query);
    }

    /// Hand `query`, read under `held` for the face `records` reads, to each queryable it
    /// reaches, one call at a time with the session let go of: every row it reaches is pinned in
    /// the one hold that read it, a hold taken on its Final and a call begun on each
    /// (`Self::pin_queryables`), and the calls are made after the lock in the table's order, by
    /// the one hand-out every sample and token takes (`Self::call_pinned`). Each callback's
    /// replies are held in the face's open frame and its hold on the Final is let go of after it
    /// (`run_queryable`). Then the query owes its Final, sent at once unless a callback keeps the
    /// query, and what was held leaves with it. Nothing of the hand-out reads the face the query
    /// came from, whose replies wait where this held them: one walk for the engine, which a
    /// link's face and a group's share. Each queryable is shown the node at the far end of that
    /// face's link, read with the query.
    pub(super) fn hand_query(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        records: &dyn QueryFace,
        query: &mut PinnedQuery<'_>,
    ) {
        let from = QueryFrom {
            generation: records.generation(),
            #[cfg(feature = "link-peer")]
            link_peer: link_peer_of(&held.0.session.faces, records.face()),
        };
        let (rid, qos) = (query.rid(), query.qos());
        let mut walk = Walk::Query(query, from);
        let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
        let whole = self.pin_walk(&mut held, &mut walk, &mut calls);
        // The callbacks' replies wait in the face's open frame for the Final, and the two leave
        // in one send once it is owed (`query-replies-with-final`). No window is open meanwhile:
        // what else is sent, on this thread or another, goes at once. In the one-lock form the
        // face's link is kept by the session's lock alone, so its frame is held and let go of
        // under that lock, as every send on it is; elsewhere under the read slot the read holds.
        #[cfg(wz_one_lock)]
        let replies = records.hold_answers();
        drop(held);
        #[cfg(not(wz_one_lock))]
        let replies = records.hold_answers();
        self.call_pinned(&mut calls, whole, walk, false);
        // A session closed by a callback sends nothing more.
        let live = self.live();
        if live.is_some() {
            records.owe_query_final(rid, qos);
        }
        #[cfg(wz_one_lock)]
        let _closed = live.is_none().then(|| self.core.lock());
        #[cfg(not(wz_one_lock))]
        drop(live);
        records.release_answers(replies);
        #[cfg(test)]
        if replies {
            self.takes.held_answers.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Pin under `held` every queryable `query` reaches from its place on, each with a hold taken
    /// on the query's Final and a call begun on its row (`QueryPlane::admit_call`), into `calls`:
    /// whether the walk reached the table's end. A row the query is refused at, for want of a row
    /// for its Final, and one past the most calls its latch counts are passed.
    pub(super) fn pin_queryables(
        &self,
        held: &LiveCore<'_, L, C, Abi>,
        query: &mut PinnedQuery<'_>,
        generation: u64,
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
    ) -> bool {
        let rid = query.rid();
        tables(&held.0.session.app).pin_queryables(query, calls, |row| {
            self.plane
                .admit_call(generation, rid, || QueryableCall::begin(row))
                .map(|call| ListenerCall::Queries(call.into_row_call()))
        })
    }
}

/// `query`, read under the session's lock, held past it for as long as `_record`, the record it
/// was read off, is lent.
///
/// # Safety
///
/// Nothing the query borrows is written or let go of while the result is held.
pub(super) unsafe fn past_the_lock<'r, R: ?Sized>(
    query: PinnedQuery<'_>,
    _record: &'r R,
) -> PinnedQuery<'r> {
    // SAFETY: the two types differ in their lifetime alone, so they are laid out alike; what the
    // result borrows is the caller's to keep where it lies.
    unsafe { core::mem::transmute::<PinnedQuery<'_>, PinnedQuery<'r>>(query) }
}
