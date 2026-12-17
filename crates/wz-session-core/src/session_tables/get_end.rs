// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The end of the session's gets, one get a step ([`SessionTables::get_end_step`]).
//!
//! Every walk that ends gets (the hand-out of the gets a hold ended, the cancel of one get, an
//! owner's cancel of its gets, the close) reads and writes the gets' table here, under each hold
//! it takes: it gives back the held reply its last step lent, finds the get it ends next, lends that
//! get's next held reply with a call begun to hand it, or else begins its deadline's call and
//! retires it under the mark its ender says, and finds the next get in the same hold. The engine's
//! walk is a loop that takes the session, steps, lets it go and makes the calls the step began, so
//! no callback runs under the session's lock and no part of a get's end is read outside its
//! table.

use core::marker::PhantomData;

use super::{
    request_of, EndedGets, GetEnd, PendingGet, PendingGetHandle, ReplyCallback, RowCallbacks,
    SessionTables,
};
use crate::bounded::Storage;
use crate::policy::HeldRepliesAtDeadline;
use crate::reply_sink::{DeadlineTold, ReplyRef};
use crate::row_callback::RowCall;
use crate::slot_map::Removal;

/// Who ends gets by a walk: which it ends where the walk names none itself ([`GetsPicked::Each`]),
/// and what it marks each with. One value a walk, so a walk's every step reads its ender as data
/// and calls nothing through a pointer.
pub trait EndsGets<F: RowCallbacks> {
    /// Whether a get handing its replies to `callback` is one this ender ends.
    fn picks(&self, callback: &F::Reply) -> bool;

    /// Mark a get that stood as `end` says, under the hold that retires it and before it leaves, so
    /// that no call of it made after reads it unmarked.
    fn mark(&mut self, callback: &ReplyCallback<F>, end: GetEnd);
}

/// The gets a walk ends ([`GetEndWalk`]).
#[derive(Clone, Copy)]
pub enum GetsPicked {
    /// The gets one hold ended, by the claim it took ([`SessionTables::take_ended_gets`]): each
    /// handed what it held, then its deadline's reply where its deadline ended it, before it is
    /// retired.
    Claim(EndedGets),
    /// The one get a cancel names, standing or ended, read with no walk of the table.
    One(PendingGetHandle),
    /// Every get, standing or ended, its ender picks ([`EndsGets::picks`]): one owner's, or each one.
    Each,
}

/// A walk that ends gets, carried across the holds of the session it takes: where it reads next,
/// the get it ends next once a hold found it, and the held reply its last step lent out, which its
/// next step gives back. A walk that found no get left is over ([`Self::goes_on`]).
pub struct GetEndWalk<P: Storage> {
    picked: GetsPicked,
    cursor: usize,
    /// Whether a step read the table yet: the first finds the first get.
    started: bool,
    next: Option<(PendingGetHandle, GetEnd)>,
    #[cfg(feature = "storage-profile")]
    lent: Option<crate::reply_hold::HeldLent<P>>,
    policy: PhantomData<fn() -> P>,
}

impl<P: Storage> GetEndWalk<P> {
    /// A walk of the gets `picked` names, none read yet.
    pub fn new(picked: GetsPicked) -> Self {
        Self {
            picked,
            cursor: 0,
            started: false,
            next: None,
            #[cfg(feature = "storage-profile")]
            lent: None,
            policy: PhantomData,
        }
    }

    /// Whether a step is still to take: before the first, and while the last found a get to end
    /// next. A walk that found none left takes no hold of its own.
    pub fn goes_on(&self) -> bool {
        !self.started || self.next.is_some()
    }

    /// The held reply the last step lent out ([`GetEndStep::Held`]), read with the tables let go.
    #[cfg(feature = "storage-profile")]
    pub fn lent(&self) -> Option<&crate::reply_hold::HeldLent<P>> {
        self.lent.as_ref()
    }

    /// The held reply the last step lent out, for a walk that takes no further step to give back
    /// ([`SessionTables::give_held_back`]).
    #[cfg(feature = "storage-profile")]
    pub fn take_lent(&mut self) -> Option<crate::reply_hold::HeldLent<P>> {
        self.lent.take()
    }
}

/// What one step of a walk did ([`SessionTables::get_end_step`]).
// Not stored: returned once per step and matched at once by the walker, on its stack. The retired
// variant carries the row the retirement took out of the table, which its caller drops with no
// lock held; boxing it would take the heap once per get, which the engine's tables never do.
#[allow(clippy::large_enum_variant)]
pub enum GetEndStep<F: RowCallbacks, P: Storage> {
    /// The get's next held reply is lent out in the walk ([`GetEndWalk::lent`]), with a call
    /// begun on the get's row to hand it, none where a call of it runs. The get is ended by a later
    /// step.
    Held(Option<RowCall<ReplyCallback<F>>>),
    /// The get left the walk.
    Retired(RetiredGet<F, P>),
}

/// A get a step retired ([`GetEndStep::Retired`]).
pub struct RetiredGet<F: RowCallbacks, P: Storage> {
    /// The get.
    pub handle: PendingGetHandle,
    /// How it stood as the walk found it: what its ender's mark was told.
    pub end: GetEnd,
    /// How its caller is told of its deadline; `None` for a handle that named no live get.
    pub told: Option<DeadlineTold>,
    /// The reply its deadline owes it, with the call begun on its row to hand it: only in a walk of
    /// a claim, for a get its deadline ended and that is told by reply.
    pub timeout: Option<(ReplyRef<'static>, RowCall<ReplyCallback<F>>)>,
    /// How its row left ([`SessionTables::cancel_get`]); `None` for a handle that named no live
    /// get.
    pub removal: Option<Removal<PendingGet<F, P>>>,
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// One step of `walk`, under the hold its caller took: the held reply the last step lent given
    /// back first; then the get the walk ends next (the first, in its first step), which, in a
    /// walk of a claim whose get hands what it held by `at_deadline`, lends its next held reply
    /// and begins a call to hand it, and else is retired under `ender`'s mark, its deadline's call
    /// begun before, and the get after it found in this same hold.
    /// `None` once the walk found no get to end.
    // Out of line: every walk that ends gets steps through this one body.
    #[inline(never)]
    pub fn get_end_step(
        &mut self,
        walk: &mut GetEndWalk<P>,
        at_deadline: HeldRepliesAtDeadline,
        ender: &mut impl EndsGets<F>,
    ) -> Option<GetEndStep<F, P>> {
        #[cfg(feature = "storage-profile")]
        if let Some(lent) = walk.lent.take() {
            self.give_held_back(lent);
        }
        let found = if walk.started {
            walk.next.take()
        } else {
            walk.started = true;
            self.next_to_end(walk.picked, &mut walk.cursor, ender)
        };
        let (handle, end) = found?;
        let claim = matches!(walk.picked, GetsPicked::Claim(_));
        #[cfg(feature = "storage-profile")]
        if claim && end.hands_held(at_deadline) {
            if let Some(lent) = self.lend_held(handle) {
                walk.lent = Some(lent);
                walk.next = Some((handle, end));
                return Some(GetEndStep::Held(self.begin_reply(handle)));
            }
        }
        #[cfg(not(feature = "storage-profile"))]
        let _ = at_deadline;
        let row = self.kept_pending_get(handle);
        let told = row.map(PendingGet::<F, P>::deadline_told);
        // A call is begun only for a reply it will hand: a begun call holds the row until it is
        // ended, so one begun and never made would keep the retired row, and its callback, for
        // good.
        let timeout = row
            .filter(|_| claim)
            .and_then(|row| Some((row.timeout_reply(handle)?, Self::begin_on(row)?)));
        let removal = self.retire_marked(handle, &mut |callback| ender.mark(callback, end));
        walk.next = self.next_to_end(walk.picked, &mut walk.cursor, ender);
        Some(GetEndStep::Retired(RetiredGet {
            handle,
            end,
            told,
            timeout,
            removal,
        }))
    }

    /// The next get at or after `cursor` that a walk of `picked` ends, and how it stands, the
    /// cursor moved past it: the one get a cancel names, once; else the next ended get of a claim,
    /// still to be handed out, or the next `ender` picks, standing or ended. A walk from cursor
    /// `0` to `None` finds each such get once, and a get retired on the way is not found again; a
    /// walk of a claim of one get reads no row past it.
    // Out of line: a step finds the first get and the next by this one read of the table.
    #[inline(never)]
    pub(super) fn next_to_end(
        &self,
        picked: GetsPicked,
        cursor: &mut usize,
        ender: &impl EndsGets<F>,
    ) -> Option<(PendingGetHandle, GetEnd)> {
        if let GetsPicked::One(get) = picked {
            return (core::mem::replace(cursor, 1) == 0).then_some((get, GetEnd::Standing));
        }
        loop {
            let (handle, row) = self.next_kept_pending_get(cursor)?;
            let ends = match picked {
                GetsPicked::Claim(EndedGets(word)) => {
                    let claimed =
                        row.end != GetEnd::Standing && row.until == EndedGets::number(word.get());
                    if claimed && word.get() & EndedGets::COUNT == 1 {
                        *cursor = usize::MAX;
                    }
                    claimed
                }
                GetsPicked::One(_) | GetsPicked::Each => ender.picks(&row.callback),
            };
            if ends {
                return Some((handle, row.end));
            }
        }
    }
}

impl<Key, Cb, L> super::PendingGetRow<Key, Cb, L> {
    /// What the get is handed for the deadline that ended it, after what it held and before its
    /// end, `handle` naming it: zenoh's timeout reply for a get told by reply, none for one told
    /// silently ([`DeadlineTold`]), nor for a get its deadline did not end.
    pub fn timeout_reply(&self, handle: PendingGetHandle) -> Option<ReplyRef<'static>> {
        if self.end != GetEnd::TimedOut {
            return None;
        }
        self.told.reply(request_of(handle))
    }
}
