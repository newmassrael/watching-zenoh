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
//! A Request the copying receive decoded is walked the same way, read off the owned record of the
//! frame (`QueryPeer::pin_request`), and so is one the lent form does not represent, read off its
//! owned projection: what the record does not hold itself lies in a room of the walk's frame. No
//! query of the frame then reaches the queries' plane of its dispatch: the walk owes the Final of
//! one no queryable answers as of one some did.

use super::*;

use wz_session_core::bounded::{BoundedVec, Static};
use wz_session_core::driver_loop::{InPlaceRecord, IterationEvent, OwedToProjection};
use wz_session_core::query::pinned::{PinnedQuery, QueryRoom};
use wz_session_core::wireexpr_resolve::KeyexprBuf;

use super::direct::{RecordActions, RecordsLent};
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
    /// Owe the Finals the dispatch of the face's records staged in `registry`.
    fn owe_staged_finals(&self, registry: &mut Registry);
    /// The query `rid` owes its Final, of `qos`.
    fn owe_query_final(&self, rid: wz_session_core::wire_id::RequestId, qos: QosLevel);
    /// Hold the replies the face sends until [`Self::release_answers`], and say whether this call
    /// raised the hold.
    fn hold_answers(&self) -> bool;
    /// Let go of the hold [`Self::hold_answers`] raised, when `raised`, and send what it held.
    fn release_answers(&self, raised: bool);
}

impl<X: RecordActions> QueryFace for RecordsLent<'_, X> {
    fn face(&self) -> HeldFace {
        self.face
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn keep_query_keys(&self, event: &IterationEvent<'_, '_>) {
        self.note_requests(event);
    }

    fn owe_staged_finals(&self, registry: &mut Registry) {
        self.owe_finals(registry);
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

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> CoopEngine<L, C> {
    /// Hand the query of the Request `record`, the record `event` of the face `records` reads,
    /// to each queryable it reaches, one call at a time with the session let go of, then owe its
    /// Final; a Request the lent form does not represent by its owned projection. A Request no
    /// queryable is handed (no Query, its key unresolved, past the bounds or the Finals the face
    /// holds) sends what its dispatch owes. A closed session hands nothing.
    pub(super) fn hand_lent_query(
        &self,
        records: &dyn QueryFace,
        record: &InPlaceRecord<'_, '_>,
        event: &IterationEvent<'_, '_>,
    ) {
        let mut room = KeyexprBuf::new();
        let Some(mut held) = self.live() else {
            return;
        };
        records.keep_query_keys(event);
        let pinned = held
            .0
            .session
            .registry
            .pin_lent_query(records.face(), record, &mut room);
        let mut query = match pinned {
            // SAFETY: what the query borrows outlives the walk, which holds it no longer than this
            // call: the frame is lent by the pump the read holds through it, `room` stays in this
            // frame, and the face's peer and its buffer are neither written nor let go of while it
            // runs (see the module's docs).
            Ok(Some(query)) => unsafe { past_the_lock(query, record) },
            Ok(None) => {
                records.owe_staged_finals(&mut held.0.session.registry);
                return;
            }
            Err(OwedToProjection) => {
                self.hand_projected_query(held, records, record);
                return;
            }
        };
        self.hand_query(held, records, &mut query);
    }

    /// [`Self::hand_lent_query`] for a Request the lent form does not represent: its owned
    /// projection, read under `held`, handed as one the copying receive decoded. Out of line, so
    /// the lent walk's frame does not hold the projection's.
    #[inline(never)]
    fn hand_projected_query(
        &self,
        held: LiveCore<'_, L, C>,
        records: &dyn QueryFace,
        record: &InPlaceRecord<'_, '_>,
    ) {
        if let Some(request) = wz_session_core::query::pinned::project_request(record) {
            self.hand_owned_query(held, records, &request);
        }
    }

    /// Hand the query of `request`, a Request of the face `records` reads that the copying
    /// receive decoded or the owned projection of a lent one, read under `held`, to each queryable
    /// it reaches, one call at a time with the session let go of, then owe its Final. A Request
    /// no queryable is handed sends what its dispatch owes. Out of line, so the room the query's
    /// parts lie in is in a frame of its own.
    #[inline(never)]
    pub(super) fn hand_owned_query(
        &self,
        mut held: LiveCore<'_, L, C>,
        records: &dyn QueryFace,
        request: &wz_session_core::wire::RequestOwned,
    ) {
        let mut room = QueryRoom::default();
        let pinned = held
            .0
            .session
            .registry
            .pin_owned_query(records.face(), request, &mut room);
        let Some(query) = pinned else {
            records.owe_staged_finals(&mut held.0.session.registry);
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
    /// (`Self::pin_queryables`), and the calls are made after the lock in the table's order. Each
    /// callback's replies are held in the face's open frame and its hold on the Final is let go of
    /// after it (`run_queryable`). Then the query owes its Final, sent at once unless a callback
    /// keeps the query, and what was held leaves with it.
    fn hand_query(
        &self,
        held: LiveCore<'_, L, C>,
        records: &dyn QueryFace,
        query: &mut PinnedQuery<'_>,
    ) {
        let generation = records.generation();
        let mut calls = PinnedQueryables::new_static();
        let whole = self.pin_queryables(&held, query, generation, &mut calls);
        drop(held);
        // The callbacks' replies wait in the face's open frame for the Final, and the two leave
        // in one send once it is owed (`query-replies-with-final`). No window is open meanwhile:
        // what else is sent, on this thread or another, goes at once.
        let replies = records.hold_answers();
        self.call_queryables(calls, whole, query, generation);
        // A session closed by a callback sends nothing more.
        if let Some(_held) = self.live() {
            records.owe_query_final(query.rid(), query.qos());
        }
        records.release_answers(replies);
        #[cfg(test)]
        if replies {
            self.takes.held_answers.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Make the calls one pin began, `calls`, with `query`, one at a time with the session let go
    /// of, in the table's order; a pin that did not reach the table's end (`whole`) is taken up
    /// again under the session's lock where it stopped. A queryable undeclared since its pin, a
    /// session's close among them, is handed nothing, its hold on the Final let go of all the same
    /// (`run_queryable`). Nothing here reads the face the query came from, whose replies wait where
    /// `hand_query` held them: one walk for the engine, which a link's face and a group's share,
    /// rather than one compiled for each kind of face `hand_query` is instantiated for.
    fn call_queryables(
        &self,
        mut calls: PinnedQueryables,
        mut whole: bool,
        query: &mut PinnedQuery<'_>,
        generation: u64,
    ) {
        // A read a callback makes reads nothing, so no record is handed out inside another's call.
        self.deliveries.within(|_| loop {
            // Pinned in the table's order, and taken from the back.
            calls.reverse();
            let mut drained = false;
            while let Some(call) = calls.pop() {
                query.hand(|view| self.run_queryable(&call, view, generation));
                #[cfg(test)]
                self.takes.pinned_queries.fetch_add(1, Ordering::Relaxed);
                drained |= call.end();
            }
            if drained {
                self.let_go_of_drained_rows(DeclaredTable::Queryables);
            }
            if whole {
                break;
            }
            // Room for a call on every row the table can hold, so only a table past its build's
            // bound would leave rows to pin again.
            let Some(held) = self.live() else {
                break;
            };
            whole = self.pin_queryables(&held, query, generation, &mut calls);
        });
    }

    /// Pin under `held` every queryable `query` reaches from its place on, each with a hold taken
    /// on the query's Final and a call begun on its row (`QueryPlane::admit_call`), into `calls`:
    /// whether the walk reached the table's end. A row the query is refused at, for want of a row
    /// for its Final, and one past the most calls its latch counts are passed.
    fn pin_queryables(
        &self,
        held: &LiveCore<'_, L, C>,
        query: &mut PinnedQuery<'_>,
        generation: u64,
        calls: &mut PinnedQueryables,
    ) -> bool {
        let rid = query.rid();
        tables(&held.0.session.registry).pin_queryables(query, calls, |row| {
            self.plane
                .admit_call(generation, rid, || QueryableCall::begin(row))
        })
    }
}

/// The calls of the queryables one query reaches, pinned in one hold of the tables
/// (`SessionTables::pin_queryables`): room for a call on every row the table can hold, a row's
/// address each, so one pin takes them all. Held in the walk's frame while the calls are made with
/// the session let go of, so it takes no heap.
type PinnedQueryables = BoundedVec<QueryableCall, { caps::MAX_QUERYABLES }, Static>;

/// `query`, read under the session's lock, held past it for as long as `_record`, the record it
/// was read off, is lent.
///
/// # Safety
///
/// Nothing the query borrows is written or let go of while the result is held.
unsafe fn past_the_lock<'r, R: ?Sized>(query: PinnedQuery<'_>, _record: &'r R) -> PinnedQuery<'r> {
    // SAFETY: the two types differ in their lifetime alone, so they are laid out alike; what the
    // result borrows is the caller's to keep where it lies.
    unsafe { core::mem::transmute::<PinnedQuery<'_>, PinnedQuery<'r>>(query) }
}
