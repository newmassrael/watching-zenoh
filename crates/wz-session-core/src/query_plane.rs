// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The answering end of the session's queries: the Finals its queryables still owe, the
//! generation of the link each query belongs to, and the calls a get of the session's own hands
//! its queryables.
//!
//! ## Every query is held
//!
//! A callback of the program never runs under the session's lock (decision D8), and a query
//! reaches a queryable from inside the session's dispatch, which runs under it. So a query that
//! reaches a queryable only begins a call on its row, is held in the session's round of
//! deliveries where its parts lie ([`Round::offer_query`]) and HOLDS its `ResponseFinal`
//! ([`FinalHolds`]); the callback runs when the deliveries are handed out, its replies go out on
//! the query's link, and the hold is let go of after them. The dispatch's own Final for that
//! request id waits for the last hold, so it never overtakes a reply. That is the order zenoh-pico
//! keeps by answering in its read task before the Final
//! (`vendor/zenoh-pico/src/session/queryable.c` @ `z_result_t _z_trigger_queryables(`), and zenoh
//! keeps by sending the Final when the last `Query` is dropped
//! (`zenoh/src/api/queryable.rs` @ `impl Drop for QueryInner {`). A query the program keeps past
//! its callback is one hold more, released when the program lets it go.
//!
//! The holds are rows of a fixed table, as many as the session's `MAX_PENDING_FINALS`, one for
//! each query from its Request's arrival until its Final leaves. A Request that arrives when every
//! row is taken is refused and counted: it is not handed to a callback, and nothing answers it,
//! not even a Final, as zenoh-pico refuses a query it cannot build. The table is of the policy the
//! engine names ([`RoundCalls::TablePolicy`]).
//!
//! The session's own get is the exception to the round, where the engine's own queryables answer
//! its gets ([`PlaneCalls::LocalAnswers`]): the calls begun on the queryables it matched are
//! noted ([`QueryPlane::take_asked`]) and the get hands each of them its own view once the
//! session's lock is let go, inside the call, so nothing of the query is copied.
//!
//! ## A query belongs to its link
//!
//! Each link the session dials has a GENERATION ([`QueryPlane::next_generation`]). A query is
//! held and answered under the generation of the link it came in on, and a reply or a Final goes
//! out only while that link is the session's: a router that asked on a link since lost will never
//! read the answer, and a new router never asked.
//!
//! [`Round::offer_query`]: crate::round::Round::offer_query
//! [`FinalHolds`]: crate::query_plane::FinalHolds
//! [`PlaneCalls::LocalAnswers`]: crate::round::PlaneCalls::LocalAnswers
//! [`QueryPlane::take_asked`]: crate::query_plane::QueryPlane::take_asked
//! [`QueryPlane::next_generation`]: crate::query_plane::QueryPlane::next_generation
//! [`RoundCalls::TablePolicy`]: crate::round::RoundCalls::TablePolicy

use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, Ordering};
// Chosen by the target as `round` chooses it: `portable-atomic`'s on a core with no 64-bit atomic.
#[cfg(target_has_atomic = "64")]
use core::sync::atomic::AtomicU64;
#[cfg(not(target_has_atomic = "64"))]
use portable_atomic::AtomicU64;

use crate::bounded::{BoundedVec, Static};
use crate::caps;
use crate::plane_lock::LockFamily;
use crate::query_sink::QueryRef;
use crate::reply_stage::RequestFinals;
use crate::round::{PlaneCalls, Round, RoundCalls};
use crate::sample::QosLevel;
use crate::session_tables::Presence;
use crate::wire_id::RequestId;

pub use crate::query_rows::{
    FinalHold, FinalHolds, HeldFinals, Kept, KeptAnswer, KeptAnswers, KeptRow, KeptRows, NoKeeps,
    UnsentFinal, OWN_PLACE,
};

/// The queries of link `generation` that come by place `at` of the engine, as a dispatch tells of
/// their Finals ([`RequestFinals`]): each Request takes its row as it arrives, its place kept in
/// it, or is refused and counted, and owes its Final, or none, in its row
/// ([`QueryPlane::arrivals`]).
pub struct Arrivals<'a, C: PlaneCalls> {
    plane: &'a QueryPlane<C>,
    generation: u64,
    at: usize,
}

impl<C: PlaneCalls> RequestFinals for Arrivals<'_, C> {
    fn arrive(&mut self, rid: RequestId) -> bool {
        let (generation, at) = (self.generation, self.at);
        self.plane
            .with_holds(|holds| holds.arrive(generation, rid, at))
    }

    fn owe_final(&mut self, rid: RequestId, qos: QosLevel) {
        let generation = self.generation;
        self.plane
            .with_holds(|holds| holds.owe(generation, rid, qos));
    }

    fn close(&mut self, rid: RequestId) {
        let generation = self.generation;
        self.plane.with_holds(|holds| holds.close(generation, rid));
    }

    fn forget(&mut self, rid: RequestId) {
        let generation = self.generation;
        self.plane.with_holds(|holds| holds.forget(generation, rid));
    }
}

/// The generation a query asked by the session's OWN get is held and answered under: no link ever
/// has it ([`QueryPlane::next_generation`] steps over it), so a reply or a Final under it goes to
/// the get's pending entry and never to a link.
pub const LOCAL_QUERY: u64 = 0;

/// The row of the plane's held Finals a get of the session's own takes before any of its legs is
/// issued, so the session's queryables are asked all or none: a session with no row free refuses
/// the get before anything is sent. Let go of at drop unless [`Self::release`] lets go of it.
pub struct OwnFinalHold<'a, C: PlaneCalls> {
    plane: Option<&'a QueryPlane<C>>,
    rid: RequestId,
}

impl<'a, C: PlaneCalls> OwnFinalHold<'a, C> {
    /// The row for the get of the session's own whose request id is `rid`: `None` when every row
    /// of `plane`'s held Finals is taken.
    pub fn take(plane: &'a QueryPlane<C>, rid: RequestId) -> Option<Self> {
        // The table's lock is let go of before a hold is made, and a hold is made only for a row
        // taken: a hold's drop locks the table to give its row back, so one dropped under the
        // lock would wait on it, and one made for a refused row would give back a row it never
        // took.
        let taken = plane.with_holds(|holds| holds.arrive(LOCAL_QUERY, rid, OWN_PLACE));
        taken.then(|| Self {
            plane: Some(plane),
            rid,
        })
    }

    /// The request id of the get the row was taken for.
    pub fn rid(&self) -> RequestId {
        self.rid
    }

    /// Let go of the row's hold: the Final's QoS when it was owed and no queryable asked holds it.
    pub fn release(mut self) -> Option<QosLevel> {
        let plane = self.plane.take()?;
        plane.with_holds(|holds| holds.end_arrival(LOCAL_QUERY, self.rid))
    }
}

impl<C: PlaneCalls> Drop for OwnFinalHold<'_, C> {
    fn drop(&mut self) {
        if let Some(plane) = self.plane.take() {
            // Owed nothing yet: the get it was taken for issued no leg to the session.
            let rid = self.rid;
            plane.with_holds(|holds| holds.close(LOCAL_QUERY, rid));
        }
    }
}

/// The calls begun on the queryables of the session one of its own gets reached, as many as the
/// session can declare.
///
/// A fixed array the get takes out of the plane whole and holds in its own frame while it hands
/// the calls out with no lock held ([`QueryPlane::take_asked`]), so it takes no heap after the
/// open; its cost is stack: `MAX_QUERYABLES` calls and a length. A queryable's callback that asks a
/// get of its own session from inside the call holds a second one in a frame above the first, and
/// so on: each get nested so holds a row of the plane's held Finals until its calls are handed
/// ([`FinalHolds`]), so the nesting is at most the session's `MAX_PENDING_FINALS` deep, and the
/// get past it is refused before it asks. Shared rows of the arena would hand a nested get's calls
/// to the round when they overflow, which reorders the calls zenoh-pico makes inline, so the frame
/// keeps its own.
pub type Asked<C> = BoundedVec<<C as RoundCalls>::Queryable, { caps::MAX_QUERYABLES }, Static>;

/// What a plane whose session's own queryables answer its gets keeps of the get being asked.
struct LocalAsking<C: PlaneCalls> {
    /// Set while the session hands its own get to its queryables, under the session's lock: the
    /// queries that arrive meanwhile are the get's, not the link's.
    asking: AtomicBool,
    /// The queryables the session's own get matched while it was asked, in the order the
    /// registry met them: the get hands them its own view once the session's lock is let go, so
    /// nothing of the query is copied.
    asked: <C::Queues as LockFamily>::Lock<Asked<C>>,
}

impl<C: PlaneCalls> LocalAsking<C> {
    /// No get asked, made in `at` with its lock.
    ///
    /// # Safety
    /// As for [`LockFamily::init_at`], of a `Self`.
    unsafe fn init_at(at: NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: the caller's contract, for each field, written once.
        unsafe {
            addr_of_mut!((*at).asking).write(AtomicBool::new(false));
            C::Queues::init_at(NonNull::new_unchecked(addr_of_mut!((*at).asked)), |asked| {
                asked.write(BoundedVec::new_static())
            });
        }
    }
}

/// What the queryable plane shares between the session's state, its dispatch, the queryables'
/// deliveries and the queries a program keeps.
pub struct QueryPlane<C: PlaneCalls> {
    /// The generation of the link dialled last: each link is given the next.
    generation: AtomicU64,
    /// The generation of the link whose frame is being dispatched, which the queries that arrive
    /// meanwhile belong to. A session with several faces has several links, each dispatching in its
    /// own turn, so a query cannot be told its link by the last one dialled.
    arriving: AtomicU64,
    holds: <C::Queues as LockFamily>::Lock<FinalHolds<C::TablePolicy, C::Keeps>>,
    /// The calls refused for want of a hold on the query's row: none of their callbacks ran. The
    /// Requests refused as they arrived are counted by the rows themselves.
    refused: AtomicU64,
    /// The replies and Finals dropped for a place that no longer holds their query's session.
    stale: AtomicU64,
    /// Whether a Final may wait in its row to be sent again ([`FinalHolds::take_unsent`]): set
    /// as one is left unsent, and taken by the engine's sender of them, so a session with none
    /// costs that sender one atomic read.
    unsent: AtomicBool,
    /// The get of the session's own being asked, where its own queryables answer its gets.
    local: <C::LocalAnswers as Presence>::Table<LocalAsking<C>>,
}

impl<C: PlaneCalls> QueryPlane<C> {
    /// A plane that holds the Finals of its queries in `holds` ([`FinalHolds`]), rows of the
    /// policy its engine names, made in `at` with its locks.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The plane is not moved from `at` until it is dropped there.
    pub unsafe fn init_at(at: NonNull<Self>, holds: FinalHolds<C::TablePolicy, C::Keeps>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            addr_of_mut!((*at).generation).write(AtomicU64::new(0));
            addr_of_mut!((*at).arriving).write(AtomicU64::new(0));
            C::Queues::init_at(NonNull::new_unchecked(addr_of_mut!((*at).holds)), |held| {
                held.write(holds)
            });
            addr_of_mut!((*at).refused).write(AtomicU64::new(0));
            addr_of_mut!((*at).stale).write(AtomicU64::new(0));
            addr_of_mut!((*at).unsent).write(AtomicBool::new(false));
            <C::LocalAnswers as Presence>::init_at::<LocalAsking<C>>(
                NonNull::new_unchecked(addr_of_mut!((*at).local)),
                |local| LocalAsking::init_at(local),
            );
        }
    }

    /// The generation the next link, or the next join of a group, answers its queries under: the
    /// counter's next value. The counter wraps as `fetch_add` does, and a value equal to
    /// [`LOCAL_QUERY`], which names the session's own queries and no link's, is stepped over.
    pub fn next_generation(&self) -> u64 {
        loop {
            let generation = self
                .generation
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1);
            if generation != LOCAL_QUERY {
                return generation;
            }
        }
    }

    /// The queries that arrive from here on belong to the link of `generation`, whose frame is
    /// being dispatched.
    pub fn set_arriving(&self, generation: u64) {
        self.arriving.store(generation, Ordering::Release);
    }

    /// `f` on the Finals held, with their lock held for the length of the call.
    pub fn with_holds<R>(
        &self,
        f: impl FnOnce(&mut FinalHolds<C::TablePolicy, C::Keeps>) -> R,
    ) -> R {
        C::Queues::with(&self.holds, f)
    }

    /// How many Requests were refused for want of a row (counted by the rows,
    /// [`FinalHolds::refused`]), and how many calls for want of a hold.
    pub fn refused(&self) -> u64 {
        let arrivals = self.with_holds(|holds| holds.refused());
        self.refused
            .load(Ordering::Relaxed)
            .saturating_add(u64::from(arrivals))
    }

    /// The queries of link `generation` that come by place `at` of the engine, as its dispatch
    /// tells of their Finals.
    pub fn arrivals(&self, generation: u64, at: usize) -> Arrivals<'_, C> {
        Arrivals {
            plane: self,
            generation,
            at,
        }
    }

    /// One reply or Final of a query was dropped: the place it came by now holds a session other
    /// than the one its request id lives in.
    pub fn note_stale(&self) {
        self.stale.fetch_add(1, Ordering::Relaxed);
    }

    /// How many replies and Finals were dropped for a place that no longer holds the session their
    /// query came on ([`Self::note_stale`]).
    pub fn stale(&self) -> u64 {
        self.stale.load(Ordering::Relaxed)
    }

    /// Let go of every query of link `generation` whose dispatch owes its Final, each handed to
    /// `send` with the QoS of its Final when nothing else holds it: what a dispatch's caller does
    /// once the replies the dispatch staged are sent, so a Final never leaves ahead of them. Each
    /// row is let go of under a take of its own, and `send` runs with none held.
    pub fn end_arrivals(&self, generation: u64, mut send: impl FnMut(RequestId, QosLevel)) {
        while let Some((rid, due)) = self.with_holds(|holds| holds.end_next_arrival(generation)) {
            if let Some(qos) = due {
                send(rid, qos);
            }
        }
    }

    /// Let go of every query of link `generation` whose dispatch owes its Final, as
    /// [`Self::end_arrivals`], each Final that leaves kept in its row unsent
    /// ([`FinalHolds::keeping_finals`]) for the engine to send once nothing of the session is
    /// held ([`Self::take_unsent_note`]): what a dispatch made under the session's lock does
    /// where a link may have no room for the Final, as no send there may wait for room. Whether a
    /// Final was so left.
    pub fn end_arrivals_unsent(&self, generation: u64) -> bool {
        let mut left = false;
        while let Some(kept) = self.with_holds(|holds| {
            holds.keeping_finals(|holds| {
                let (rid, due) = holds.end_next_arrival(generation)?;
                Some(due.is_some() && holds.final_left(generation, rid, false))
            })
        }) {
            left |= kept;
        }
        if left {
            self.note_unsent();
        }
        left
    }

    /// A Final was left in its row to be sent again ([`FinalHolds::final_left`]).
    pub fn note_unsent(&self) {
        self.unsent.store(true, Ordering::Release);
    }

    /// Whether a Final may wait in its row to be sent again, the note taken: the caller then walks
    /// the rows ([`FinalHolds::take_unsent`]) and notes again what it leaves unsent.
    pub fn take_unsent_note(&self) -> bool {
        self.unsent.load(Ordering::Acquire) && self.unsent.swap(false, Ordering::AcqRel)
    }

    /// Send again each Final left in its row unsent ([`FinalHolds::take_unsent`]), each handed to
    /// `send` with nothing held, which answers whether its link took it (a Final whose place holds
    /// another session since is answered as taken, nobody there having asked it). Each Final is
    /// taken under the hold that tells of the one before ([`FinalHolds::unsent_left`]), and the
    /// walk ends ([`FinalHolds::unsent_walked`]) under the hold that finds none left, the plane
    /// noted again where its links still had no room for one ([`Self::note_unsent`]): a walk of
    /// `n` Finals takes the holds `n + 1` times. Nothing is read where no Final was left unsent
    /// since the last walk ([`Self::take_unsent_note`]).
    pub fn send_unsent(&self, mut send: impl FnMut(&UnsentFinal) -> bool) {
        if !self.take_unsent_note() {
            return;
        }
        let mut sent: Option<(UnsentFinal, bool)> = None;
        loop {
            let next = self.with_holds(|holds| {
                if let Some((unsent, left)) = &sent {
                    holds.unsent_left(unsent, *left);
                }
                match holds.take_unsent() {
                    Some(unsent) => Ok(unsent),
                    None => Err(holds.unsent_walked()),
                }
            });
            match next {
                Ok(unsent) => {
                    let left = send(&unsent);
                    sent = Some((unsent, left));
                }
                Err(again) => {
                    if again {
                        self.note_unsent();
                    }
                    return;
                }
            }
        }
    }

    /// Let go of the rows the held Finals lie in before the arena that lent them is given back:
    /// what the session's last handle does, once its round ended the calls its records held. No
    /// query is held after it: a kept query reaches the plane only through the engine, which is
    /// being let go of.
    pub fn let_go(&self) {
        let lent = self.with_holds(core::mem::take);
        drop(lent);
    }

    /// What a query that reached a queryable does: hold its Final and begin a call on the
    /// queryable's row (`begin`, which a row past the most calls its latch counts answers with
    /// none), the query held in `round` where its parts lie ([`Round::offer_query`]); or, with no
    /// row left for its Final, be refused ([`FinalHolds::admit`]) before any call is begun: no
    /// callback runs for it, nothing answers it and it is counted.
    ///
    /// # Safety
    /// The caller holds the session's lock, as [`Round::offer_query`] asks: a query arrives from
    /// the session's dispatch.
    pub unsafe fn arrive(
        &self,
        round: &Round<C>,
        begin: impl FnOnce() -> Option<C::Queryable>,
        query: &QueryRef<'_>,
    ) {
        let generation = self.arriving_on();
        let rid = query.rid;
        let Some(call) = self.admit_call(generation, rid, begin) else {
            return;
        };
        // The session's own get is handed to the queryables it matched by the get itself, from its
        // own record, so this notes only which; one past the list waits as a link's query does.
        let call = match <C::LocalAnswers as Presence>::get::<LocalAsking<C>>(&self.local) {
            Some(local) if generation == LOCAL_QUERY => {
                match C::Queues::with(&local.asked, |asked| asked.push(call)) {
                    Ok(()) => return,
                    Err(full) => full.0,
                }
            }
            _ => call,
        };
        // A link's query is held in the round of deliveries, read where its parts lie, and handed
        // to the callback in the order it came among the records; one the round has no room for
        // owes its Final as one that reached no queryable.
        // SAFETY: the caller's contract.
        if !unsafe { round.offer_query(call, query, generation) } {
            self.with_holds(|holds| holds.release(generation, rid));
        }
    }

    /// What a query that reached a queryable does in a session whose read hands each query of its
    /// links to the queryables itself (`QueryPeer::pin_request`), so only the session's own get
    /// is dispatched here: hold the get's Final and begin a call on the queryable's row (`begin`),
    /// noted for the get to hand its own record once the session's lock is let go
    /// ([`Self::take_asked`]). Nothing is held in a round. A query that arrives while no get of
    /// the session's own is asked takes no hold and begins no call, so its dispatch owes its Final
    /// as one that reached no queryable; so does one past the list of the get's queryables, which
    /// is counted as refused.
    pub fn arrive_own(&self, begin: impl FnOnce() -> Option<C::Queryable>, query: &QueryRef<'_>) {
        let Some(local) = <C::LocalAnswers as Presence>::get::<LocalAsking<C>>(&self.local) else {
            return;
        };
        if !local.asking.load(Ordering::Acquire) {
            return;
        }
        if C::Queues::with(&local.asked, |asked| asked.free_slots() == 0) {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let Some(call) = self.admit_call(LOCAL_QUERY, query.rid, begin) else {
            return;
        };
        // The room was read above, and only the dispatch under the session's lock notes a call.
        let noted = C::Queues::with(&local.asked, |asked| asked.push_with(|| call));
        debug_assert!(noted, "the get's list had room for the call");
    }

    /// What a query of link `generation` that reaches a queryable does first: hold its row and
    /// begin a call on the queryable's row (`begin`, which a row past the most calls its latch
    /// counts answers with none). `None` when the query holds no row, refused as it arrived
    /// ([`FinalHolds::arrive`]), or its holds are as many as a count holds: no call is begun, and
    /// it is counted. `None` too when `begin` began none: that hold is given back.
    pub fn admit_call(
        &self,
        generation: u64,
        rid: RequestId,
        begin: impl FnOnce() -> Option<C::Queryable>,
    ) -> Option<C::Queryable> {
        if !self.with_holds(|holds| holds.admit(generation, rid)) {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let call = begin();
        if call.is_none() {
            self.with_holds(|holds| holds.release(generation, rid));
        }
        call
    }

    /// The queryables the session's own get matched while it was asked, the list left empty; none
    /// where the session's own queryables answer none of its gets.
    pub fn take_asked(&self) -> Asked<C> {
        match <C::LocalAnswers as Presence>::get::<LocalAsking<C>>(&self.local) {
            Some(local) => C::Queues::with(&local.asked, |asked| {
                core::mem::replace(asked, BoundedVec::new_static())
            }),
            None => BoundedVec::new_static(),
        }
    }

    /// The generation a query arriving now belongs to.
    fn arriving_on(&self) -> u64 {
        let asking = <C::LocalAnswers as Presence>::get::<LocalAsking<C>>(&self.local)
            .is_some_and(|local| local.asking.load(Ordering::Acquire));
        if asking {
            LOCAL_QUERY
        } else {
            self.arriving.load(Ordering::Acquire)
        }
    }

    /// Run `ask`, the session handing its own get to its queryables, with what arrives meanwhile
    /// taken as the get's; where the session's own queryables answer none of its gets, `ask` runs
    /// and what arrives is the link's.
    pub fn asking_locally<R>(&self, ask: impl FnOnce() -> R) -> R {
        let Some(local) = <C::LocalAnswers as Presence>::get::<LocalAsking<C>>(&self.local) else {
            return ask();
        };
        local.asking.store(true, Ordering::Release);
        let result = ask();
        local.asking.store(false, Ordering::Release);
        result
    }
}

#[cfg(test)]
mod tests;
