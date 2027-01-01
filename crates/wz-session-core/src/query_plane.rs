// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The answering end of the session's queries: the Finals its queryables still owe, and the
//! generation of the link each query belongs to.
//!
//! ## Every query is held
//!
//! A callback of the program never runs under the session's lock (decision D8), and a query
//! reaches a queryable from inside the session's dispatch, which runs under it. So a query that
//! reaches a queryable only begins a call on its row and HOLDS its `ResponseFinal`
//! ([`FinalHolds`]); the engine hands the query to the callback once the lock is let go of, its
//! replies go out on the query's link, and the hold is let go of after them. The dispatch's own
//! Final for that request id waits for the last hold, so it never overtakes a reply. That is the order zenoh-pico
//! keeps by answering in its read task before the Final
//! (`vendor/zenoh-pico/src/session/queryable.c` @ `z_result_t _z_trigger_queryables(`), and zenoh
//! keeps by sending the Final when the last `Query` is dropped
//! (`zenoh/src/api/queryable.rs` @ `impl Drop for QueryInner {`). A query the program keeps past
//! its callback is one hold more, released when the program lets it go. A dispatch that calls the
//! queryables itself and waits for each call holds the query by its arrival alone
//! ([`FinalHolds::end_owing`]), and its calls take no hold.
//!
//! The holds are rows of a fixed table, as many as the session's `MAX_PENDING_FINALS`, one for
//! each query from its Request's arrival until its Final leaves. A Request that arrives when every
//! row is taken is refused and counted: it is not handed to a callback, and nothing answers it,
//! not even a Final, as zenoh-pico refuses a query it cannot build. The table is of the policy the
//! engine names ([`RoundCalls::TablePolicy`]).
//!
//! The session's own get takes a row of the same table ([`OwnFinalHold`]) and is handed to the
//! queryables it reaches as a link's query is, inside the call.
//!
//! ## A query belongs to its link
//!
//! Each link the session dials has a GENERATION ([`QueryPlane::next_generation`]). A query is
//! held and answered under the generation of the link it came in on, and a reply or a Final goes
//! out only while that link is the session's: a router that asked on a link since lost will never
//! read the answer, and a new router never asked.
//!
//! [`FinalHolds`]: crate::query_plane::FinalHolds
//! [`OwnFinalHold`]: crate::query_plane::OwnFinalHold
//! [`QueryPlane::next_generation`]: crate::query_plane::QueryPlane::next_generation
//! [`RoundCalls::TablePolicy`]: crate::round::RoundCalls::TablePolicy

use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::Ordering;
// Chosen by what the target has: `atomic64`'s on a core with no 64-bit atomic.
#[cfg(not(target_has_atomic = "64"))]
use crate::atomic64::AtomicU64;
#[cfg(target_has_atomic = "64")]
use core::sync::atomic::AtomicU64;

use crate::plane_lock::LockFamily;
use crate::round::PlaneCalls;
use crate::wire_id::RequestId;

pub use crate::query_rows::{
    FinalHold, FinalHolds, FinalRoom, FinalTurn, HeldFinals, RefusedReplies, RefusedRows,
    RowAnswer, RowFinal, UnsentFinal, OWN_PLACE,
};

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

    /// Let go of the row's hold: the Final's QoS when it was owed and no queryable asked holds it, and
    /// whether a reply of the get did not go ([`FinalHolds::end_turn`]).
    pub fn release(mut self) -> FinalTurn {
        self.plane.take().map_or_else(FinalTurn::default, |plane| {
            plane.with_holds(|holds| holds.end_turn(LOCAL_QUERY, self.rid, Some(false), false))
        })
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

/// What the queryable plane shares between the session's state, its dispatch, the queryables'
/// deliveries and the queries a program keeps.
pub struct QueryPlane<C: PlaneCalls> {
    /// The generation of the link dialled last: each link is given the next.
    generation: AtomicU64,
    holds: <C::Queues as LockFamily>::Lock<FinalHolds<C::TablePolicy>>,
    /// The replies and Finals dropped for a place that no longer holds their query's session.
    stale: AtomicU64,
}

impl<C: PlaneCalls> QueryPlane<C> {
    /// A plane that holds the Finals of its queries in `holds` ([`FinalHolds`]), rows of the
    /// policy its engine names, made in `at` with its locks.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The plane is not moved from `at` until it is dropped there.
    pub unsafe fn init_at(at: NonNull<Self>, holds: FinalHolds<C::TablePolicy>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            addr_of_mut!((*at).generation).write(AtomicU64::new(0));
            C::Queues::init_at(NonNull::new_unchecked(addr_of_mut!((*at).holds)), |held| {
                held.write(holds)
            });
            addr_of_mut!((*at).stale).write(AtomicU64::new(0));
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

    /// `f` on the Finals held, with their lock held for the length of the call.
    pub fn with_holds<R>(&self, f: impl FnOnce(&mut FinalHolds<C::TablePolicy>) -> R) -> R {
        C::Queues::with(&self.holds, f)
    }

    /// The Final owed to place `at` ([`FinalHolds::row_final_at`]), once `left` is let go of where one is
    /// told ([`FinalHolds::final_left`]), in one hold.
    // Out of line: the look at the rows would stand under the Final its reader sends.
    #[inline(never)]
    pub fn row_final(&self, at: usize, left: Option<&UnsentFinal>) -> Option<RowFinal> {
        self.with_holds(|holds| {
            if let Some(left) = left {
                let _ = holds.final_left(left);
            }
            holds.row_final_at(at)
        })
    }

    /// How many Requests were refused for want of a row, as the rows count them
    /// ([`FinalHolds::refused`]).
    pub fn refused(&self) -> u64 {
        u64::from(self.with_holds(|holds| holds.refused()))
    }

    /// One reply or Final of a query was dropped: the place it came by now holds a session other
    /// than the one its request id lives in, or its link took no Final for another reason than room.
    pub fn note_stale(&self) {
        self.stale.fetch_add(1, Ordering::Relaxed);
    }

    /// How many replies and Finals were dropped for a place that no longer holds the session their
    /// query came on ([`Self::note_stale`]).
    pub fn stale(&self) -> u64 {
        self.stale.load(Ordering::Relaxed)
    }

    /// Let go of the rows the held Finals lie in before the arena that lent them is given back:
    /// what the session's last handle does, once the calls its queries began were ended. No query
    /// is held after it: a kept query reaches the plane only through the engine, which is being let
    /// go of.
    pub fn let_go(&self) {
        let lent = self.with_holds(core::mem::take);
        drop(lent);
    }
}

#[cfg(test)]
mod tests;
