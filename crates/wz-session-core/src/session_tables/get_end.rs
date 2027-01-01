// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The end of the session's gets, one get a hold ([`SessionTables::take_get`]).
//!
//! Every end of gets (the hand-out of the gets a hold ended, the cancel of one get, an owner's
//! cancel of its gets, the close) takes them out of the gets' table here, one under each hold it
//! takes, its ender picking the get as a filter of the table: marked as the ender says, retired,
//! its row let go of where no call of it runs and its callback handed back, with what it held back
//! lent whole. The engine makes the calls once it let the session go, so no
//! callback runs under the session's lock and no part of a get's end is read outside its row. The
//! calls of one get never overlap: the end of one a call of which runs is left to that call.

use super::GetsOwner;
use super::{
    EndedGets, GetFate, GetRow, PendingGetHandle, ReplyCallback, RowCallbacks, SessionTables,
    ShortOf, ENDED_LEFT,
};
use crate::bounded::Storage;
use crate::placed::{ValuePlace, ValueWritten};
use crate::reply_sink::{
    answer_cut_reply, link_full_reply, link_lost_reply, not_linked_reply, reply_lost_reply,
    timeout_reply, ReplyRef,
};
use crate::wire_id::RequestId;

/// Who ends gets: what it marks each it takes with. One value for every take of one end, so each
/// reads its ender as data and calls nothing through a pointer.
pub trait EndsGets<F: RowCallbacks> {
    /// Mark a get as `fate` says, and `short` of what its answer came short of, under the hold that
    /// retires it and before it leaves, so that no call of it made after reads it unmarked: the stop this
    /// ender wrote, or how the get ended.
    fn mark(&mut self, callback: &ReplyCallback<F>, fate: GetFate, short: ShortOf);

    /// Whether the session tells a get cut short ([`GetFate::cut_short`]) by an error reply before
    /// its end, its `get-tells-cut-short` policy: read once a take.
    fn tells_cut(&self) -> bool;
}

/// The gets an end takes ([`SessionTables::take_get`]).
#[derive(Clone, Copy)]
pub enum GetsPicked {
    /// The gets one hold ended, by the claim it took ([`SessionTables::take_ended_gets`]): each
    /// handed what it held, then the reply that it was cut short where it was, before its end.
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
    /// owner's), or the close's of a get that still stood, one that ended before keeping its own
    /// end ([`GetFate`]). `None` for the hand-out of a claim, whose rows keep how each ended.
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
// It lies in the frame of its taker alone, written there by the take and moved nowhere after: the
// calls it is handed through run over that frame. It keeps no row: a row let go of leaves its
// callback alone, so nothing of a get is kept outside its table.
pub struct TakenGet<F: RowCallbacks, P: Storage> {
    /// The get.
    pub handle: PendingGetHandle,
    /// How it ended: the stop its ender wrote, or the end it had before that no stop replaces. What
    /// its ender's mark was told.
    pub end: GetFate,
    /// Whether it is told that it was cut short, by [`Self::cut_reply`].
    pub told: bool,
    /// The callback of a row let go of as it was taken, no call of it running, for its caller to
    /// hand what the get is owed through and drop with no lock held; `None` where a call of a get
    /// that is no claim's runs, whose last end lets the row go, or leaves it to the taker that waits
    /// for it ([`SessionTables::release_get`]).
    pub callback: Option<ReplyCallback<F>>,
    /// Whether a reply is handed with its timestamp, read off the row as it was taken.
    pub expose: bool,
    /// The legs still owed that were asked, and those of the links that had no room to be, as it was
    /// taken: what is left of the get, told apart by which rule brings the rest.
    #[cfg(feature = "reply-loss-marks")]
    pub asked: F::GetLegs,
    #[cfg(feature = "reply-loss-marks")]
    pub unasked: <F::GetLegs as crate::get_legs::LegColumn>::Links,
    /// The one node whose Final it takes, where it was asked of one ([`Self::owes_member`]).
    #[cfg(all(
        feature = "reply-loss-marks",
        feature = "session-multicast",
        feature = "addressed-gets"
    ))]
    pub answerer: Option<crate::session_zid::SessionZid>,
    /// What it held back, lent whole to hand before that reply and given back after, with no
    /// lock on the tables
    /// ([`HeldLentChain::give_back`](crate::reply_hold::HeldLentChain::give_back)): none of a get
    /// that was stopped.
    #[cfg(feature = "storage-profile")]
    pub held: crate::reply_hold::HeldLentChain<P>,
    /// A build that holds no reply back keeps nothing by its storage.
    #[cfg(not(feature = "storage-profile"))]
    pub(super) held: core::marker::PhantomData<fn() -> P>,
    /// Whether the table holds another get the take picks after this one, read under the same hold,
    /// so an end that finds none left takes no hold of its own to learn it.
    pub more: bool,
}

impl<F: RowCallbacks, P: Storage> TakenGet<F, P> {
    /// The get `handle` as a take leaves it that finds nothing of it in the tables but `callback`:
    /// ended as `end`, told that it was cut short, owed by nobody, and the last the take picks. A
    /// door of the tests of the crates over this one, which cannot name the parts a build of this
    /// one has: they follow its own features, and another crate of the build may turn those on.
    #[cfg(any(test, feature = "test-doors"))]
    #[doc(hidden)]
    pub fn left_alone(
        handle: PendingGetHandle,
        end: GetFate,
        expose: bool,
        callback: ReplyCallback<F>,
    ) -> Self {
        Self {
            handle,
            end,
            told: true,
            callback: Some(callback),
            expose,
            #[cfg(feature = "reply-loss-marks")]
            asked: Default::default(),
            #[cfg(feature = "reply-loss-marks")]
            unasked: Default::default(),
            #[cfg(all(
                feature = "reply-loss-marks",
                feature = "session-multicast",
                feature = "addressed-gets"
            ))]
            answerer: None,
            #[cfg(feature = "storage-profile")]
            held: crate::reply_hold::HeldLentChain::none(),
            #[cfg(not(feature = "storage-profile"))]
            held: core::marker::PhantomData,
            more: false,
        }
    }

    /// What the get is handed where it ended short of a Final it was owed, after what it held and
    /// before its end, once: zenoh's timeout reply where its deadline ended it, else the word of what
    /// cut it first, that a link of it ended or did not take its request, that a reply of it was
    /// lost or that a message lost may have been one, else that a link was still to be opened where nobody answered it. `None` for a get every Final and reply of came, for one a pick
    /// stopped, and in a session that tells none. `rid` is the get's id ([`super::request_of`]),
    /// which its caller made for what the get held.
    pub fn cut_reply(&self, rid: RequestId) -> Option<ReplyRef<'static>> {
        self.told.then(|| match self.end {
            GetFate::TimedOut => timeout_reply(rid),
            GetFate::Unasked => link_full_reply(rid),
            GetFate::Short => reply_lost_reply(rid),
            GetFate::Holed => answer_cut_reply(rid),
            GetFate::Unlinked => not_linked_reply(rid),
            _ => link_lost_reply(rid),
        })
    }

    /// Whether it ended by itself with legs still owed ([`Self::asked`], [`Self::unasked`]).
    #[cfg(feature = "reply-loss-marks")]
    pub fn left_legs(&self) -> bool {
        use crate::get_legs::LegColumn;
        self.end.hands() && !(self.asked.is_empty() && self.unasked.is_empty())
    }

    /// Whether `node`, the member of the group at place `at` whose records are handed under the tag
    /// `sender`, owes the get its Final, by the members that stood as it was taken: `None` where the
    /// row told that member apart from no other.
    #[cfg(all(feature = "reply-loss-marks", feature = "session-multicast"))]
    pub fn owes_member(&self, at: usize, sender: u64, node: &[u8]) -> Option<bool> {
        super::get_row::member_owes(
            &self.asked,
            #[cfg(feature = "addressed-gets")]
            self.answerer.as_ref(),
            at,
            sender,
            node,
        )
    }

    /// Whether a reply is handed with its timestamp, as its row answered it.
    pub fn exposes(&self) -> bool {
        self.expose || !crate::timestamp_visibility::HIDES
    }
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Take out of the table the next get at or after `cursor` that `picked` names, under the hold
    /// its caller took, written at `into`: `ender`'s mark run on it first, then retired, its callback
    /// handed back where no call of it runs; of a get no stop ended, the reply that it was cut short and what it
    /// held back, lent whole. A claim's get a call of which runs is not taken but left to that call
    /// (`Self::left_to_its_call`). `None` once no get is left to take. The cursor moves past the
    /// get, so takes from cursor `0` until `None` take each such get once.
    // Out of line: every end of gets takes them out through this one body.
    #[inline(never)]
    pub fn take_get<'t>(
        &mut self,
        picked: GetsPicked,
        cursor: &mut usize,
        ender: &mut impl EndsGets<F>,
        into: ValuePlace<'t, TakenGet<F, P>>,
    ) -> Option<ValueWritten<'t, TakenGet<F, P>>> {
        let handle = loop {
            let handle = match picked.named() {
                // Taken once: no row past it is read, for it or for another.
                Some(get) if core::mem::replace(cursor, usize::MAX) == 0 => get,
                Some(_) => return None,
                None => self.next_to_end(picked, cursor)?.0,
            };
            if picked.stops().is_some() || !self.left_to_its_call(handle) {
                break handle;
            }
        };
        #[cfg(feature = "storage-profile")]
        let held_lend = self.held_lend();
        let lend = self.pending_gets_lend();
        let entry = Self::get_entry(&mut self.pending_gets, lend, handle)?;
        // Read in place: a call that runs names the whole row, which a reference that may change
        // it would end.
        let row = entry.get()?;
        // A stop is written before anything is lent, so no call made after it hands.
        if let Some(stop) = picked.stops() {
            row.give_fate(stop);
        }
        #[cfg(feature = "reply-loss-marks")]
        let left = {
            use crate::get_legs::LegColumn;
            if row.waits_for_room() && row.owed().owes_one_of(self.unasked.links()) {
                row.is_short_of(ShortOf::UNASKED);
                self.unasked.links()
            } else {
                &[][..]
            }
        };
        #[cfg(not(feature = "reply-loss-marks"))]
        let left = &[];
        Self::count_abandoned(row, &mut self.abandoned, left);
        let (end, short) = (row.fate(), row.short());
        let expose = row.shows_time();
        let told = end.cut_short() && ender.tells_cut();
        #[cfg(feature = "storage-profile")]
        let held = {
            let mut chain = if end.hands() {
                row.held.take()
            } else {
                crate::reply_hold::HeldChain::default()
            };
            self.held.lend(held_lend, &self.keys).lend_chain(&mut chain)
        };
        let write = |at: *mut TakenGet<F, P>| {
            #[cfg(feature = "reply-loss-marks")]
            use crate::get_legs::LegColumn;
            crate::write_fields!(
                at,
                TakenGet {
                    handle: handle,
                    end: end,
                    told: told,
                    callback: None,
                    expose: expose,
                    #[cfg(all(
                        feature = "reply-loss-marks",
                        feature = "session-multicast",
                        feature = "addressed-gets"
                    ))]
                    answerer: row.answerer,
                    #[cfg(feature = "storage-profile")]
                    held: held,
                    #[cfg(not(feature = "storage-profile"))]
                    held: core::marker::PhantomData,
                    more: false,
                } in_place {
                    #[cfg(feature = "reply-loss-marks")]
                    asked => |field: *mut F::GetLegs| {
                        // SAFETY: the address of the value's own field, written before it is
                        // changed there.
                        unsafe {
                            field.write(*row.owed());
                            (*field).take_links(left);
                        }
                    },
                    #[cfg(feature = "reply-loss-marks")]
                    unasked => |field: *mut <F::GetLegs as LegColumn>::Links| {
                        // SAFETY: as above, and `asked` was written just before.
                        unsafe {
                            field.write(Default::default());
                            if !left.is_empty() {
                                (*field).owe_links(row.owed().links());
                                (*field).take_links((*at).asked.links());
                            }
                        }
                    },
                }
            );
        };
        // SAFETY: `write` writes every field of the value.
        let mut taken = unsafe { into.write_with(write) };
        // The row is let go of here, under the hold, its key the key arena's: only its callback
        // leaves the table, to be handed through and dropped once the session is let go.
        Self::retire_entry(
            entry,
            #[cfg(feature = "storage-profile")]
            self.held.lend(held_lend, &self.keys),
            |callback| ender.mark(callback, end, short),
            // The key by itself and first: dropped in the row it would keep the whole of that here.
            |GetRow {
                 gate, callback: of, ..
             }| {
                drop(gate);
                taken.callback = Some(of);
            },
        )?;
        let mut next = *cursor;
        taken.more = next != usize::MAX && self.next_to_end(picked, &mut next).is_some();
        Some(taken)
    }

    /// Leave the end of the get `handle` names to the call of it that runs, as a taker of what was
    /// left takes it ([`SessionTables::take_left_gets`]): whether one runs, or did and its maker is
    /// yet to hand the replies that waited for it. That call's end answers
    /// [`Finish::Again`](crate::row_callback::Finish::Again), and its maker takes what was left, so
    /// what the get is owed comes after the call and never beside it. The row stands till then, so a
    /// cancel or the close made meanwhile finds it.
    fn left_to_its_call(&mut self, handle: PendingGetHandle) -> bool {
        let Some(row) = self.kept_pending_get(handle) else {
            return false;
        };
        let runs = row.callback.leave();
        #[cfg(feature = "storage-profile")]
        let runs = runs
            || (<F::Latch as crate::row_callback::RowLatch>::OTHER_THREADS && {
                let (chain, lend) = (row.held.get(), self.held_lend());
                self.held.lend(lend, &self.keys).waits(&chain)
            });
        if !runs {
            return false;
        }
        if let Some(row) = self.kept_pending_get_mut(handle) {
            row.until = ENDED_LEFT;
        }
        true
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

#[cfg(all(test, feature = "storage-profile"))]
mod tests {
    use super::super::tests::{begin_owned, keys_open, Calls, Ender};
    use super::*;
    use crate::built_tables::of_build;
    use core::mem::MaybeUninit;
    use core::ptr::NonNull;

    /// A get is taken where its taker lent the place, and nothing is written there where none is left to
    /// take. Turned red by a take that makes the get elsewhere and moves it (`SessionTables::take_get`).
    #[test]
    fn a_get_is_taken_at_the_place_its_taker_lent() {
        let mut tables = keys_open(of_build::<Calls>());
        let get = begin_owned(&mut tables, 7);
        let mut ender = Ender::default();
        let (mut cursor, mut place) = (0, MaybeUninit::uninit());
        let lent = NonNull::from(&mut place).cast();
        let into = ValuePlace::new(&mut place);
        let mut taken = (tables.take_get(GetsPicked::Each, &mut cursor, &mut ender, into))
            .expect("the one that stands");
        assert_eq!((taken.lies_at(), taken.handle), (lent, get));
        assert_eq!(taken.end, GetFate::Closed);
        assert!(!taken.more, "no other stands");
        assert!(taken.callback.take().is_some(), "no call of it runs");
        drop(taken);
        let into = ValuePlace::new(&mut place);
        let none = tables.take_get(GetsPicked::Each, &mut cursor, &mut ender, into);
        assert!(none.is_none(), "taken once");
    }
}
