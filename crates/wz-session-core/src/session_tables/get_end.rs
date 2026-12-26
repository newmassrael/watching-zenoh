// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The end of the session's gets, one get a hold ([`SessionTables::take_get`]).
//!
//! Every end of gets (the hand-out of the gets a hold ended, the cancel of one get, an owner's
//! cancel of its gets, the close) takes them out of the gets' table here, one under each hold it
//! takes, its ender picking the get as a filter of the table: marked as the ender says, retired,
//! its row let go of where no call of it runs and its callback handed back, with what it held back
//! lent whole. The engine makes the calls once it let the session go, so no
//! callback runs under the session's lock and no part of a get's end is read outside its row.

use super::GetsOwner;
use super::{
    EndedGets, GetFate, GetRow, PendingGet, PendingGetHandle, ReplyCallback, RowCallbacks,
    SessionTables,
};
use crate::bounded::Storage;
use crate::policy::HeldRepliesAtDeadline;
use crate::reply_sink::{DeadlineTold, ReplyRef};
use crate::row_callback::RowCall;
use crate::slot_map::Removal;
use crate::wire_id::RequestId;

/// Who ends gets: what it marks each it takes with. One value for every take of one end, so each
/// reads its ender as data and calls nothing through a pointer.
pub trait EndsGets<F: RowCallbacks> {
    /// Mark a get as `fate` says, under the hold that retires it and before it leaves, so that no
    /// call of it made after reads it unmarked: the stop this ender wrote, or how the get ended.
    fn mark(&mut self, callback: &ReplyCallback<F>, fate: GetFate);
}

/// The gets an end takes ([`SessionTables::take_get`]).
#[derive(Clone, Copy)]
pub enum GetsPicked {
    /// The gets one hold ended, by the claim it took ([`SessionTables::take_ended_gets`]): each
    /// handed what it held, then its deadline's reply where its deadline ended it, before its end.
    Claim(EndedGets),
    /// The one get a cancel names, standing or ended, read with no walk of the table.
    One(PendingGetHandle),
    /// Every get asked for one owner, standing or ended, read off its row
    /// ([`super::GetRow::owner`]).
    Owner(GetsOwner),
    /// Every get, standing or ended: the close's.
    Each,
}

impl GetsPicked {
    /// The one get the pick names itself, which its take reads with no walk of the table.
    const fn named(self) -> Option<PendingGetHandle> {
        match self {
            Self::One(get) => Some(get),
            Self::Claim(claim) => claim.one,
            Self::Owner(_) | Self::Each => None,
        }
    }

    /// The fate an end of these gets stops each it takes with, written to the get's row before
    /// its mark, so no call of it made after hands anything: a cancel's (of one get, or of one
    /// owner's) or the close's. `None` for the hand-out of a claim, whose rows keep how each ended.
    pub const fn stops(self) -> Option<GetFate> {
        match self {
            Self::Claim(_) => None,
            Self::One(_) | Self::Owner(_) => Some(GetFate::Cancelled),
            Self::Each => Some(GetFate::Closed),
        }
    }
}

/// A get taken out of the gets' table ([`SessionTables::take_get`]), for its caller to hand out
/// once it let the tables go.
// Not stored: returned once a take and matched at once by its caller, on its stack. It keeps no
// row: a row let go of leaves its callback alone, so nothing of a get is kept outside its table.
pub struct TakenGet<F: RowCallbacks, P: Storage> {
    /// The get.
    pub handle: PendingGetHandle,
    /// How it stood as the take found it, or the stop its ender wrote: what its ender's mark was
    /// told.
    pub end: GetFate,
    /// How its caller is told of its deadline.
    pub told: DeadlineTold,
    /// The callback of a row let go of as it was taken, no call of it running, for its caller to
    /// hand what the get is owed through and drop with no lock held; `None` where a call of it
    /// runs, whose last end lets the row go ([`SessionTables::release_get`]).
    pub callback: Option<ReplyCallback<F>>,
    /// Whether a reply is handed with its timestamp, read off the row as it was taken.
    pub expose: bool,
    /// What it held back, lent whole to hand before its timeout and given back after, with no
    /// lock on the tables ([`HeldLentChain::give_back`](crate::reply_hold::HeldLentChain::give_back)): none but of a get of a claim whose end hands what it
    /// held ([`GetFate::hands_held`]).
    #[cfg(feature = "storage-profile")]
    pub held: crate::reply_hold::HeldLentChain<P>,
    /// The call what it held and its timeout are handed through where a call of it ran as it was
    /// taken: begun before its retirement, its row kept where it lies until the last call ends.
    /// `None` where its row was handed back by value, or nothing is to be handed.
    pub call: Option<RowCall<PendingGet<F, P>>>,
    /// Whether the table holds another get the take picks after this one, read under the same hold,
    /// so an end that finds none left takes no hold of its own to learn it.
    pub more: bool,
}

impl<F: RowCallbacks, P: Storage> TakenGet<F, P> {
    /// What the get is handed for the deadline that ended it, after what it held and before its
    /// end: zenoh's timeout reply for a get told by reply, none for one told silently
    /// ([`DeadlineTold`]), nor for a get its deadline did not end, a get a pick stopped among them.
    /// `rid` is the get's id ([`super::request_of`]), which its caller made for what the get held.
    pub fn timeout_reply(&self, rid: RequestId) -> Option<ReplyRef<'static>> {
        if self.end != GetFate::TimedOut {
            return None;
        }
        self.told.reply(rid)
    }

    /// Whether a reply is handed with its timestamp, as its row answered it.
    pub fn exposes(&self) -> bool {
        self.expose || !crate::timestamp_visibility::HIDES
    }
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Take out of the table the next get at or after `cursor` that `picked` names, under the hold
    /// its caller took: `ender`'s mark run on it first, then retired, its row handed back by value
    /// where no call of it runs; of a get of a claim, the reply its deadline owes and what it held
    /// back, lent whole where `at_deadline` lets its end hand it, handed through a call of its own
    /// where one runs. `None` once no get is left to take. The cursor moves past the get, so takes
    /// from cursor `0` until `None` take each such get once.
    // Out of line: every end of gets takes them out through this one body.
    #[inline(never)]
    pub fn take_get(
        &mut self,
        picked: GetsPicked,
        cursor: &mut usize,
        at_deadline: HeldRepliesAtDeadline,
        ender: &mut impl EndsGets<F>,
    ) -> Option<TakenGet<F, P>> {
        let handle = match picked.named() {
            // Taken once: no row past it is read, for it or for another.
            Some(get) if core::mem::replace(cursor, usize::MAX) == 0 => get,
            Some(_) => return None,
            None => self.next_to_end(picked, cursor)?.0,
        };
        let claim = matches!(picked, GetsPicked::Claim(_));
        #[cfg(feature = "storage-profile")]
        let held_lend = self.held_lend();
        let lend = self.pending_gets_lend();
        let entry = Self::get_entry(&mut self.pending_gets, lend, handle)?;
        // Read in place: a call that runs names the whole row, which a reference that may change
        // it would end.
        let row = entry.get()?;
        // A stop is written before anything is lent or begun, so no call made after it hands.
        let end = match picked.stops() {
            Some(stop) => {
                row.give_fate(stop);
                stop
            }
            None => row.fate(),
        };
        let told = row.told;
        let expose = row.expose;
        let running = row.callback.running();
        // A pick's stop was written above, so only a claim's get stands here timed out.
        let hands = end == GetFate::TimedOut && told == DeadlineTold::Reply;
        #[cfg(feature = "storage-profile")]
        let (held, hands) = {
            let mut chain = if claim && end.hands_held(at_deadline) {
                row.held.take()
            } else {
                crate::reply_hold::HeldChain::default()
            };
            let held = self.held.lend(held_lend).lend_chain(&mut chain);
            let hands = hands || !held.is_empty();
            (held, hands)
        };
        #[cfg(not(feature = "storage-profile"))]
        let _ = (claim, at_deadline);
        // Begun before the retirement, which no call begins after: the row stays where it lies
        // until the last call of it ends, this one among them.
        let call = if hands && running {
            Self::begin_on(row)
        } else {
            None
        };
        // The row is let go of here, under the hold, its key the key arena's: only its callback
        // leaves the table, to be handed through and dropped once the session is let go.
        let callback = match Self::retire_entry(
            entry,
            #[cfg(feature = "storage-profile")]
            self.held.lend(held_lend),
            |callback| ender.mark(callback, end),
        )? {
            Removal::Taken(GetRow { callback, .. }) => Some(callback),
            Removal::AfterCalls => None,
        };
        let mut next = *cursor;
        let more = next != usize::MAX && self.next_to_end(picked, &mut next).is_some();
        Some(TakenGet {
            handle,
            end,
            told,
            callback,
            expose,
            #[cfg(feature = "storage-profile")]
            held,
            call,
            more,
        })
    }

    /// The next get at or after `cursor` that `picked` picks, and how it stands, the cursor moved
    /// past it: an ended get of a claim, still to be handed out, a get of the owner it names, or
    /// any get, standing or ended. Reads from cursor `0` to `None` find each such get once, and a
    /// get retired on the way is not found again. A pick that names its get walks nothing
    /// ([`Self::take_get`]).
    // Out of line: a take finds its get and the next by this one read of the table.
    #[inline(never)]
    pub(super) fn next_to_end(
        &self,
        picked: GetsPicked,
        cursor: &mut usize,
    ) -> Option<(PendingGetHandle, GetFate)> {
        loop {
            let (handle, row) = self.next_kept_pending_get(cursor)?;
            let ends = match picked {
                GetsPicked::Claim(claim) => {
                    row.fate() != GetFate::Standing
                        && row.until == EndedGets::number(claim.word.get())
                }
                GetsPicked::One(get) => handle == get,
                GetsPicked::Owner(owner) => row.owner == Some(owner),
                GetsPicked::Each => true,
            };
            if ends {
                // Asked of the get found and not in the walk, which would be laid out once for a
                // claim of one get and once for the rest.
                if matches!(picked, GetsPicked::Claim(EndedGets(word))
                    if word.get() & EndedGets::COUNT == 1)
                {
                    *cursor = usize::MAX;
                }
                return Some((handle, row.fate()));
            }
        }
    }

    /// How many gets asked for `owner` still stand: what a bound of one owner's gets
    /// (`QUERIER_MAX_PENDING_QUERIES`) is held against. A get that ended is none of them, though
    /// its row stays until its callback was told.
    pub fn standing_gets_of(&self, owner: GetsOwner) -> usize {
        let mut cursor = 0;
        core::iter::from_fn(|| self.next_to_end(GetsPicked::Owner(owner), &mut cursor))
            .filter(|(_, fate)| *fate == GetFate::Standing)
            .count()
    }
}
