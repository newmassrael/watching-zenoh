// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's reader owes a link it found no room on (docs/design/reader-stops-for-room.md):
//! each reply a callback made there, held whole as the network message the link is handed. A
//! reader waits for no room, so what it cannot write now is held here, what that link
//! sends meanwhile from its first Request on is kept in its line (`parked`), and the link is waited on for its room as
//! well as its input until all of it left (`Session::send_answers_owed`). The Finals of the
//! Requests refused wait in their face's mark, a few a face, kept there by the read with no lock
//! and no wait. Whether a face owes either is its own mark ([`OwesMark`]), the one owner of that fact:
//! the store names no place it holds for beyond its replies' heads, a look for the faces that owe
//! walks the marks, and the store counts the marked faces, so that look costs nothing while none
//! is.
//!
//! A store ([`UnsentReplies`]) is fixed when the session opens: the bytes of one reply of the largest the session
//! sends (a payload of `MAX_REPLY_PAYLOAD_BYTES` and its head), shared by at most
//! `UNSENT_ROWS` replies held one after another, and none where no reply may be held. A
//! link that owes dispatches no Request
//! until it owes none, so what one link has held is what is left of one callback's replies: one reply
//! of any size the session allows is held where nothing else is, and smaller ones share the same
//! bytes. A reply past it waits in its callback for its link's room, or is refused to it and counted
//! (`reply_lacks_room`, [`OwedAnswers::unheld`]), as is a refused Request's Final a link's row had no
//! place for.
//!
//! The puts written for whoever sends on a place next, those that wait for the end of the declarations
//! their link is told as it comes up among them, have rows and bytes of their own beside the replies'
//! (`wz_put_rings`, `laid`), and leave in the order the two were made ([`OwedAnswers::lay`]).
//!
//! Where the session's block is the system's pages (`wz_replies_by_link`) each place of the faces has a
//! store of its own ([`LinkStores`]), so a peer that reads nothing has no reply to another refused: the
//! open reserves their addresses, and a store's pages are touched by the first message held in it.
//! Everywhere else the session has the one, which its links share.

#[cfg(any(wz_owes_answers, not(wz_told_at_once)))]
use crate::atomic::AtomicUsize;
use crate::atomic::Ordering;
#[cfg(wz_owes_answers)]
use core::cell::UnsafeCell;
#[cfg(wz_owes_answers)]
use core::mem::MaybeUninit;
#[cfg(wz_owes_answers)]
use core::ptr::addr_of_mut;

#[cfg(wz_put_rings)]
use crate::atomic::portable::AtomicU32;
#[cfg(wz_lays_puts)]
use wz_session_core::laid_puts::LaidRow;
#[cfg(wz_put_rings)]
use wz_session_core::laid_puts::{InHand, LaidPut, LaidPuts, Priorities, PutRoom};
#[cfg(wz_owes_answers)]
use wz_session_core::query_plane::UnsentFinal;
#[cfg(wz_owes_answers)]
use wz_session_core::query_sink::ReplyError;
#[cfg(wz_put_rings)]
use wz_session_core::session_actions::WrittenPut;
#[cfg(wz_owes_answers)]
use wz_session_core::session_actions::WrittenReply;
#[cfg(wz_owes_answers)]
use wz_session_core::unsent_replies::UnsentReplies;

/// A link had no room for a column's get (`Session::looks_owed`, `unasked`).
#[cfg(wz_asks_again)]
pub(super) const UNASKED: u8 = 1;
/// A periodic job may owe a link its word (`Session::looks_owed`, `direct::beats`).
#[cfg(wz_beats_wait)]
pub(super) const BEATS: u8 = 1 << 1;

/// What the reader's look at a link and a put ask after of the session, a bit each, so one load tells
/// whether any stands. Each is written under the one lock its holder names.
#[cfg(any(feature = "replay-cache", wz_asks_again, wz_beats_wait))]
pub(super) struct Marks(crate::atomic::AtomicU8);

#[cfg(any(feature = "replay-cache", wz_asks_again, wz_beats_wait))]
impl Marks {
    pub(super) fn none() -> Self {
        Self(crate::atomic::AtomicU8::new(0))
    }

    /// Have `mark` stand or not, the others left as they are: under the lock they are written by.
    #[inline(always)]
    pub(super) fn set(&self, mark: u8, stands: bool) {
        let others = self.0.load(Ordering::Relaxed) & !mark;
        self.tell(others | if stands { mark } else { 0 });
    }

    /// Have `marks` stand and no other, under the same lock.
    #[inline(always)]
    pub(super) fn tell(&self, marks: u8) {
        self.0.store(marks, Ordering::SeqCst);
    }

    /// Whether any of `marks` stands, read as `order` says.
    #[inline(always)]
    pub(super) fn any(&self, marks: u8, order: Ordering) -> bool {
        self.0.load(order) & marks != 0
    }
}

/// What a place of the faces holds for its link: the replies the link had no room for, under the lock of
/// the answers owed, and the puts laid for whoever sends on the place next, under none.
#[cfg(wz_replies_by_link)]
#[repr(C)]
struct PlaceStore {
    replies: UnsentReplies,
    #[cfg(wz_put_rings)]
    laid: LaidPuts,
    /// How many replies were ever held here and how many were let go of, both wrapping: what says which
    /// were held before a put was laid ([`LaidPut::behind`]).
    #[cfg(wz_put_rings)]
    held: AtomicU32,
    #[cfg(wz_put_rings)]
    gone: AtomicU32,
}

// SAFETY: a store of replies that holds none, a ring that holds none and counts of zero are each all zero.
#[cfg(wz_replies_by_link)]
unsafe impl wz_session_core::bounded::ZeroEmpty for PlaceStore {}

/// The bytes of one place's store, a constant of the build.
#[cfg(wz_replies_by_link)]
pub(crate) const STORE_BYTES: usize = core::mem::size_of::<PlaceStore>();

/// The stores of a session each of whose places has its own, side by side in the session's arena, which
/// the open leaves as they were taken.
#[cfg(wz_replies_by_link)]
#[cfg_attr(wz_put_rings, derive(Clone, Copy))]
pub(super) struct LinkStores {
    first: core::ptr::NonNull<PlaceStore>,
    stores: usize,
    /// How far they are committed, from the first, `None` where they are whole: the rest hold nothing,
    /// and are not read.
    #[cfg(wz_rows_late)]
    late: Option<wz_heap::late_commit::SharedRef>,
}

// SAFETY: the stores are plain bytes, counts and atomics, reached through this handle: the replies of
// one by its one holder, the lock of the answers owed, and the rest of it as `PutRings` says.
#[cfg(wz_replies_by_link)]
unsafe impl Send for LinkStores {}

#[cfg(wz_replies_by_link)]
impl LinkStores {
    /// So many `stores` at `at` of `laid`, where the session's plan laid [`STORE_BYTES`] out for
    /// each, committed as far as `late` says. None is written.
    pub(super) fn laid(
        laid: &wz_session_core::bounded::Laid,
        at: wz_session_core::bounded::At,
        stores: usize,
        #[cfg(wz_rows_late)] late: Option<wz_heap::late_commit::SharedRef>,
    ) -> Self {
        const fn empty_at_zero<T: wz_session_core::bounded::ZeroEmpty>() {}
        const {
            empty_at_zero::<PlaceStore>();
            assert!(core::mem::align_of::<PlaceStore>() <= wz_session_core::bounded::ARENA_ALIGN);
        }
        let bytes = stores.saturating_mul(STORE_BYTES);
        Self {
            first: laid.zeroed_span(at, bytes).cast(),
            stores,
            #[cfg(wz_rows_late)]
            late,
        }
    }

    /// The store of the place `at` of the faces, where it may hold something: none for one nothing was
    /// held in since the open left its pages waiting.
    fn at(&self, at: usize) -> Option<core::ptr::NonNull<PlaceStore>> {
        if at >= self.stores {
            return None;
        }
        #[cfg(wz_rows_late)]
        if (self.late)
            .is_some_and(|late| at >= late.rows().committed_rows(STORE_BYTES, self.stores))
        {
            return None;
        }
        // SAFETY: the plan laid the span out for so many `stores`.
        Some(unsafe { self.first.add(at) })
    }

    /// [`Self::at`] of a place something is to be held for, its pages committed: none where the system has
    /// no page to give, too.
    fn reached(&self, at: usize) -> Option<core::ptr::NonNull<PlaceStore>> {
        if at >= self.stores {
            return None;
        }
        #[cfg(wz_rows_late)]
        if let Some(late) = self.late {
            let needed = at.saturating_add(1).saturating_mul(STORE_BYTES);
            // SAFETY: the stores are the column `late` was made for, in the session's block, which
            // outlives the engine, and the bytes end with one of them.
            if !unsafe { late.rows().reach(self.first.cast(), needed) } {
                return None;
            }
        }
        self.at(at)
    }

    /// The replies held for the place `at`, `to_hold` one more or as they are.
    fn replies(&mut self, at: usize, to_hold: bool) -> Option<&mut UnsentReplies> {
        let store = if to_hold {
            self.reached(at)?
        } else {
            self.at(at)?
        };
        // SAFETY: the span is laid out on an arena's alignment, zero, which is a store that holds none
        // (`ZeroEmpty`); its memory is the session's block, which outlives the engine, and its replies are
        // reached through the one handle the lock of the answers owed keeps, whose borrow is theirs.
        Some(unsafe { &mut *addr_of_mut!((*store.as_ptr()).replies) })
    }
}

/// The rings of the places' puts ([`LaidPuts`]), reached with no lock.
#[cfg(wz_put_rings)]
struct PutRings(LinkStores);

// SAFETY: it reaches a store's ring and counts alone, which any thread may (`LaidPuts`).
#[cfg(wz_put_rings)]
unsafe impl Sync for PutRings {}

/// The parts of one place's store that any thread reaches.
#[cfg(wz_put_rings)]
#[derive(Clone, Copy)]
struct PlaceRing<'r> {
    laid: &'r LaidPuts,
    held: &'r AtomicU32,
    gone: &'r AtomicU32,
}

#[cfg(wz_put_rings)]
impl PutRings {
    fn of(&self, store: core::ptr::NonNull<PlaceStore>) -> PlaceRing<'_> {
        let store = store.as_ptr();
        // SAFETY: as `LinkStores::replies` says of the store; of it only what is shared is borrowed, apart
        // from its replies.
        unsafe {
            PlaceRing {
                laid: &*core::ptr::addr_of!((*store).laid),
                held: &*core::ptr::addr_of!((*store).held),
                gone: &*core::ptr::addr_of!((*store).gone),
            }
        }
    }

    /// The ring of the place `at`, where a put may lie in it.
    fn at(&self, at: usize) -> Option<PlaceRing<'_>> {
        self.0.at(at).map(|store| self.of(store))
    }

    /// The ring of the place `at` a put is to be laid in, its pages committed.
    fn to_lay(&self, at: usize) -> Option<PlaceRing<'_>> {
        self.0.reached(at).map(|store| self.of(store))
    }
}

/// A put laid ([`OwedAnswers::lay`]).
#[cfg(wz_put_rings)]
pub(super) struct Laid<'r> {
    #[cfg(wz_lays_puts)]
    row: LaidRow<'r>,
    #[cfg(not(wz_lays_puts))]
    row: core::marker::PhantomData<&'r ()>,
    /// Whether the link owed the end of its declarations still as it was, which sends the put as it
    /// leaves (`Session::note_owing`): past that nothing would.
    #[cfg(wz_keeps_puts)]
    pub(super) amid: bool,
}

#[cfg(wz_lays_puts)]
impl Laid<'_> {
    /// Take the put back: whether no one had sent it or let it go, so its writer answers for it.
    pub(super) fn take_back(self) -> bool {
        self.row.take_back()
    }
}

/// Whose walk of what a place is owed is made (`Session::write_owed`).
#[cfg(wz_owes_answers)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum WalkBy {
    /// The read's, of everything the place is owed.
    Read,
    /// That of a reply made after others of its query, which leave before it.
    Reply,
    /// That of the end of a query's turn, for the Finals left in the rows.
    End,
}

/// What a send of one owed answer came to.
#[cfg(wz_owes_answers)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sent {
    /// The link took it.
    Took,
    /// The link had no room: it, and every answer of its place after it, stays.
    NoRoom,
    /// Its place holds another session than the one its query came on, or its link takes nothing
    /// more: it is let go of, and counted.
    Gone,
    /// The link took it from the store and it reached no wire, let go of past its wait: it is let go
    /// of, and its query is short of an answer its program was told went.
    Lost,
}

/// The answers held, behind their lock: the replies, and how many answers found no place or were
/// sent past their wait.
#[cfg(wz_owes_answers)]
struct Held {
    #[cfg(wz_replies_by_link)]
    replies: LinkStores,
    #[cfg(not(wz_replies_by_link))]
    replies: UnsentReplies,
    unheld: u64,
    expired: u64,
}

#[cfg(wz_owes_answers)]
impl Held {
    /// The store the replies of the place `at` of the faces are held in: its own, or the session's one.
    #[inline(always)]
    fn replies_at(&mut self, at: usize) -> Option<&mut UnsentReplies> {
        #[cfg(wz_replies_by_link)]
        return self.replies.replies(at, false);
        #[cfg(not(wz_replies_by_link))]
        {
            let _ = at;
            Some(&mut self.replies)
        }
    }

    /// [`Self::replies_at`] of a place a reply is to be held for (`LinkStores::reached`).
    #[inline(always)]
    fn replies_to_hold(&mut self, at: usize) -> Option<&mut UnsentReplies> {
        #[cfg(wz_replies_by_link)]
        return self.replies.replies(at, true);
        #[cfg(not(wz_replies_by_link))]
        self.replies_at(at)
    }
}

/// The word of a face's mark and its cell: as wide as the places of the Finals kept need, and,
/// where the build keeps no debt of a face, the bits of its link's end alone.
#[cfg(any(wz_owes_answers, not(wz_told_at_once)))]
type MarkWord = usize;
#[cfg(any(wz_owes_answers, not(wz_told_at_once)))]
type MarkCell = AtomicUsize;
#[cfg(not(any(wz_owes_answers, not(wz_told_at_once))))]
type MarkWord = u8;
#[cfg(not(any(wz_owes_answers, not(wz_told_at_once))))]
type MarkCell = crate::atomic::portable::AtomicU8;

/// What a face owes, one word read with no lock by what looks for the faces that owe (the read's
/// own stop and its turn, the senders' walk of the places): the one owner of each fact it holds,
/// so neither the store nor the session keeps a place of its own to find them by. The low bit
/// (`FINAL`) marks the Finals of refused Requests the mark keeps beside its word, set by the read
/// that keeps one and cleared by the sender that sends the last (`Self::keep_refused`); the next
/// (`REPLIES`) marks replies the store holds for the
/// face, set and cleared under the store's lock; the third (`TOLD`) marks changes of the
/// declarations its link had no room for, set and cleared by their one writer
/// (`Session::note_owing`); the fourth (`ROW`) marks a Final left in its query's row, set by
/// whoever left it there and taken by the sender of the place's answers, which sets it again for
/// one it leaves; the fifth (`KEPT`) marks records the read keeps in the link's line (`parked`), set
/// and cleared by the face's read. Two more tell the end of the session of the face's link, which
/// a turn owes its life a look for: `ENDED`, set by the read whose step ended it, and `ASKED`, set
/// by whoever asks it to end, on any thread, both cleared as the row lets the link go and as its
/// next is placed. The last two are states the holder of the row's read slot alone writes, so that a
/// turn asks neither place that keeps them: `ANSWER` while the read owes a peer's Interest the rest
/// of its answer, which goes with the link too, and `WAITS` while a wait for room is under way or
/// spent. `ROOM` marks an answer its program goes on with once the link was looked at again
/// (`Session::ask_room`), taken and set again as `ROW` is. `LATE` marks a Final left in its row past its
/// wait for room, and the replies held past theirs, which wait on as long as the link lives
/// (`Session::send_owed_at`), taken and set
/// again as `ROW` is and apart from the debts, as nothing is held back for it any more. `PUTS` marks a put held back for an answer
/// that found the link no room, and comes again once it was looked at (`Session::run_answered`), or
/// a column's get that did (`Session::look_unasked`): apart from the debts, as neither is an answer.
/// `INPUT` marks input of the link the store keeps for its
/// next steps (`parked::KeptRecords::keep_input`). `TURN` marks an answer to a group that waits for the
/// next turn of the session's pace (`Session::waits_its_turn`), taken by the step that finds it came. The bits above them say where the Finals kept beside the word
/// begin and end, and which of them are written.
///
/// Laid out as declared (`repr(C)`), the word each step reads first (`peer_row`, "Lines").
#[repr(C)]
pub(super) struct OwesMark {
    word: MarkCell,
    /// The Finals of the Requests the face's reads refused for want of a row, in the order
    /// refused, from the word's head to its tail: written by the read that refused one, with no
    /// lock and no wait, and read by the sender of the face's answers under its send place
    /// (`Session::send_owed_at`), so no read waits for that place to keep one.
    #[cfg(wz_owes_answers)]
    refused: [UnsafeCell<MaybeUninit<UnsentFinal>>; REFUSED_FINALS],
}

// SAFETY: a slot of `refused` is written only by the read that reserved it, between its
// reservation and its ready bit, and read only by the sender of the face's answers, which holds
// the face's send place, between that bit and the head's move past it: every access is ordered by
// the word (`OwesMark::keep_refused`, `OwesMark::first_refused`, `OwesMark::pop_refused`).
#[cfg(wz_owes_answers)]
unsafe impl Sync for OwesMark {}

/// How many Finals of refused Requests a face's mark keeps while its link has no room for them, or
/// another send holds its send place (docs/design/reader-stops-for-room.md, section "The bounds"). A
/// link's read stops once it keeps one (`Session::reads_stop_for_room`), so a link keeps one, or one a
/// link that joined its face. A group's lie in its row (`owed_finals`).
#[cfg(wz_owes_answers)]
pub(super) const REFUSED_FINALS: usize = 4;

/// The bit of a face's mark set while it keeps a refused Request's Final.
#[cfg(wz_owes_answers)]
const FINAL: usize = 1;
/// The bit of a face's mark set while the store holds a reply for the face.
#[cfg(wz_owes_answers)]
const REPLIES: usize = 2;
/// The bit of a face's mark set while the face is owed changes of the declarations. Apart from
/// `OWES`: a debt of the declarations keeps no Request of the face's link undispatched.
#[cfg(not(wz_told_at_once))]
const TOLD: usize = 4;
/// The bit of a face's mark set while a Final owed to the face's place is left in its query's
/// row (`FinalHolds::owed_at`).
#[cfg(wz_owes_answers)]
const ROW: usize = 8;
/// The bit of a face's mark set while the line of the face's link may hold a record, a Request or one
/// behind it (`parked::KeptRecords`). Apart from `OWES`: a record kept is no answer owed.
#[cfg(wz_owes_answers)]
const KEPT: usize = 16;
/// The bit of a face's mark set while the session of its link stands ended by a step of the read.
const ENDED: MarkWord = 32;
/// The bit of a face's mark set once the session of its link was asked to end, from any thread.
const ASKED: MarkWord = 64;
/// Both ways the session of a face's link is over.
const OVER: MarkWord = ENDED | ASKED;
/// The bit of a face's mark set while the read of its link owes a peer's Interest the rest of its
/// answer (`replay::OwedAnswers::owes`). Apart from `OWES`: it keeps no Request undispatched.
#[cfg(feature = "interest-answer")]
const ANSWER: MarkWord = 128;
/// The bit of a face's mark set while its wait for room for the answers owed is under way or spent
/// (`DirectFace::mark_owed`).
#[cfg(wz_owes_answers)]
const WAITS: MarkWord = 256;
/// The bit of a face's mark set while the read of its link left a record where the link holds it,
/// there being no room for it among those kept (`parked::KeptRecords::room_for`).
#[cfg(wz_owes_answers)]
const LEFT: MarkWord = 512;
/// The bit of a face's mark set while a Final owed to the face's place, the Err before it or a reply
/// the store holds waits past the link's wait for room (`OwedAnswers::mark_late`). Apart from `OWES`: it keeps no Request
/// undispatched, stops no read and holds no send back, and its wait has no end but the link's.
#[cfg(wz_owes_answers)]
const LATE: usize = LEFT << 1;
/// The bit of a face's mark set while a queryable's program waits for the face's room to go on with
/// its answer (`Session::ask_room`). No bit in a build no program asks it in.
#[cfg(wz_owes_answers)]
pub(super) const ROOM: usize = if cfg!(feature = "replay-cache") {
    LATE << 1
} else {
    0
};
/// The bit of a face's mark set while a put its program held back for an answer waits for the
/// face's room to come again (`answered::Answered::run`), or a column's get does (`unasked`). Apart
/// from `OWES`: it keeps no Request undispatched, and its wait has no end but the link's. No bit in a
/// build where neither waits.
#[cfg(wz_owes_answers)]
const PUTS: usize = if LOOKS_AGAIN { LATE << 2 } else { 0 };
/// Whether the build has what waits for a look at a face's room and is no answer.
#[cfg(wz_owes_answers)]
const LOOKS_AGAIN: bool = cfg!(wz_looks_again);
/// The bit of a face's mark set beside [`PUTS`] where the put waits for a look alone, its link's room
/// being none it lacked: no wait for that room brings the look. Set and taken with that one.
#[cfg(wz_looks_again)]
const AT_ONCE: usize = PUTS << 1;
/// Where the bit past the debts' lies ([`AMID`]).
#[cfg(wz_owes_answers)]
const AMID_SHIFT: u32 = 11 + 3 * LOOKS_AGAIN as u32;
#[cfg(all(wz_holds_chains, not(wz_owes_answers)))]
const AMID_SHIFT: u32 = 9;
/// The bit of a face's mark set while its link owes its peer the end of the declarations it is
/// told as it comes up (`Session::hold_chains_of`). Apart from `OWES`: its link has room, and it
/// ends with the replay's turns. A build whose links hold nothing for that end has no such bit.
#[cfg(wz_holds_chains)]
const AMID: MarkWord = 1 << AMID_SHIFT;
/// The read left an answer where its link holds it, there being no room for the answer to wait for
/// the running call of its get ([`OwesMark::leave_answer`]). Apart from [`LEFT`], whose record
/// waits for the peer to read what it is owed: this one waits for the program alone, so what the
/// link holds unread is heard from its peer.
#[cfg(all(wz_leaves_answers, wz_owes_answers))]
const BEHIND: MarkWord = 1 << (AMID_SHIFT + cfg!(wz_holds_chains) as u32);
/// As in the build that owes answers: a low bit, which this one leaves free.
#[cfg(all(wz_leaves_answers, not(wz_owes_answers)))]
const BEHIND: MarkWord = 1;
/// The bit of a face's mark set while a write its link's read owes, a KeepAlive or a block-first
/// message, was kept out by another send's hold of the link (`DirectSink::sends`). Apart from
/// `OWES`: it is no answer, and the link has room for it.
#[cfg(all(wz_close_waits_place, wz_owes_answers))]
const KEPT_OUT: MarkWord =
    1 << (AMID_SHIFT + cfg!(wz_holds_chains) as u32 + cfg!(wz_leaves_answers) as u32);
/// As in the build that owes answers: a low bit, which this one leaves free.
#[cfg(all(wz_close_waits_place, not(wz_owes_answers)))]
const KEPT_OUT: MarkWord = 2;
/// The bit of a group's face's mark set while a queryable's program waits for the next turn of the
/// session's pace to go on with its answer (`Session::waits_its_turn`). Apart from `OWES`: it waits for
/// a time and for no room, so it keeps no Request undispatched and no look for the room serves it, and
/// apart from `SERVED`: a group's step alone asks for it.
#[cfg(wz_replies_paced)]
const TURN: MarkWord = 1 << (LINKS_SHIFT - 1);
/// The bit of a face's mark set while its link, a new one of a peer another link of which holds
/// input still, is read no further until that one ran dry (`Session::turn_behind_older`).
#[cfg(all(feature = "listen", wz_owes_answers))]
const BEHIND_OLDER: MarkWord = 1 << LINKS_SHIFT;
/// As in the build that owes answers: a low bit, which this one leaves free.
#[cfg(all(feature = "listen", not(wz_owes_answers)))]
const BEHIND_OLDER: MarkWord = 8;
/// The bit of a face's mark set while a new link of its peer waits for this one to run dry, taken by
/// the step that finds it dry.
#[cfg(all(feature = "listen", wz_owes_answers))]
const AHEAD: MarkWord = BEHIND_OLDER << 1;
/// As in the build that owes answers: a low bit, which this one leaves free.
#[cfg(all(feature = "listen", not(wz_owes_answers)))]
const AHEAD: MarkWord = 16;
/// The bit of a face's mark set while the store keeps input of its link, read on by a reply that
/// waited in a callback and not taken back yet (`parked::KeptRecords::keep_input`). Apart from
/// `OWES`: it is no answer, and waits for the read alone.
#[cfg(wz_reads_on)]
const INPUT: usize = 1 << (LINKS_SHIFT + 2 * cfg!(feature = "listen") as u32);
/// The bit of a face's mark set while the rest of a frame stands first in its link, whose writes each
/// end in their call (`OwesMark::tell_rest`). Apart from `OWES`: it is no answer. It lies where [`INPUT`]
/// does in a build whose links are read on, which leaves a write owed and no rest.
#[cfg(all(not(wz_runtime_link_owes), wz_owes_answers))]
const REST: MarkWord = 1 << (LINKS_SHIFT + 2 * cfg!(feature = "listen") as u32);
/// As in the build that owes answers: a low bit, which this one leaves free.
#[cfg(all(not(wz_runtime_link_owes), not(wz_owes_answers)))]
const REST: MarkWord = 1 << if cfg!(wz_told_at_once) { 2 } else { 8 };
/// Whether the build has the bit past the two that order the links of one peer: [`INPUT`] or [`REST`].
#[cfg(wz_owes_answers)]
const PAST_LINKS: u32 = cfg!(any(wz_reads_on, not(wz_runtime_link_owes))) as u32;
/// The bit of a face's mark set while a put lies in its place's ring ([`OwedAnswers::lay`]): set by who
/// laid one, once it is published, and cleared under the place's send place by who finds none left. No
/// bit in a build whose places have no ring.
#[cfg(wz_owes_answers)]
const LAID: usize = if cfg!(wz_put_rings) {
    1 << (LINKS_SHIFT + 2 * cfg!(feature = "listen") as u32 + PAST_LINKS)
} else {
    0
};
/// Every bit whose face the look for what the links are owed visits, counted while any is set.
#[cfg(wz_owes_answers)]
const LOOKED: usize = OWES | LATE | PUTS;
/// What a link's own bits are, which go as the row lets the link go: its session's end, the answer
/// its read owes, the record it left in the link's stream, the end of the declarations it
/// owes its peer, the write of its read a send kept out, and the rest of a frame a send left in it.
const LINKS_OWN: MarkWord = {
    let own = OVER;
    #[cfg(feature = "interest-answer")]
    let own = own | ANSWER;
    #[cfg(wz_owes_answers)]
    let own = own | LEFT;
    #[cfg(wz_holds_chains)]
    let own = own | AMID;
    #[cfg(wz_leaves_answers)]
    let own = own | BEHIND;
    #[cfg(wz_close_waits_place)]
    let own = own | KEPT_OUT;
    #[cfg(feature = "listen")]
    let own = own | BEHIND_OLDER | AHEAD;
    #[cfg(wz_reads_on)]
    let own = own | INPUT;
    #[cfg(not(wz_runtime_link_owes))]
    let own = own | REST;
    #[cfg(wz_replies_paced)]
    let own = own | TURN;
    own
};
/// Everything a turn of the row serves beside its link's input: the answers and the changes of the
/// declarations it is owed, the Requests kept or left, the rest of an Interest's answer, a wait
/// for room to end, the write another send kept out, and the rest of a frame. A build in which a face can owe none of them has no such bits.
#[cfg(any(
    wz_owes_answers,
    not(wz_told_at_once),
    feature = "interest-answer",
    wz_leaves_answers,
    wz_close_waits_place,
    not(wz_runtime_link_owes),
    feature = "listen"
))]
const SERVED: MarkWord = {
    let served = 0;
    #[cfg(wz_owes_answers)]
    let served = served | LOOKED | KEPT | WAITS | LEFT;
    #[cfg(not(wz_told_at_once))]
    let served = served | TOLD;
    #[cfg(feature = "interest-answer")]
    let served = served | ANSWER;
    #[cfg(wz_leaves_answers)]
    let served = served | BEHIND;
    #[cfg(wz_close_waits_place)]
    let served = served | KEPT_OUT;
    #[cfg(feature = "listen")]
    let served = served | BEHIND_OLDER | AHEAD;
    #[cfg(wz_reads_on)]
    let served = served | INPUT;
    #[cfg(not(wz_runtime_link_owes))]
    let served = served | REST;
    served
};
/// Every bit that says the face owes answers.
#[cfg(wz_owes_answers)]
const OWES: usize = FINAL | REPLIES | ROW | ROOM | LAID;

/// Whether `word` says that its face owes answers the rest waits for. The replies of a face marked
/// [`LATE`] are none: their wait was settled, and they leave as the link has room.
#[cfg(wz_owes_answers)]
#[inline(always)]
const fn owes_in(word: MarkWord) -> bool {
    let past = if word & LATE != 0 { REPLIES } else { 0 };
    word & OWES & !past != 0
}
/// Where the place of the first Final kept starts in the word, and the place past the last: each
/// counted modulo twice the Finals kept, so a full ring and an empty one differ.
#[cfg(wz_owes_answers)]
const HEAD_SHIFT: u32 =
    LINKS_SHIFT + 2 * cfg!(feature = "listen") as u32 + PAST_LINKS + cfg!(wz_put_rings) as u32;
/// Where the two bits lie that order the links of one peer (`BEHIND_OLDER`, `AHEAD`), `INPUT` or
/// `REST`, and `LAID` past them.
#[cfg(wz_owes_answers)]
const LINKS_SHIFT: u32 = AMID_SHIFT
    + cfg!(wz_holds_chains) as u32
    + cfg!(wz_leaves_answers) as u32
    + cfg!(wz_close_waits_place) as u32
    + cfg!(wz_replies_paced) as u32;
#[cfg(wz_owes_answers)]
const TAIL_SHIFT: u32 = HEAD_SHIFT + 3;
/// The bits of one place's count.
#[cfg(wz_owes_answers)]
const RING_BITS: usize = 0b111;
/// Where the bits start that say which kept Finals are written, one a slot.
#[cfg(wz_owes_answers)]
const READY_SHIFT: u32 = TAIL_SHIFT + 3;
/// The ready bit of the ring's first slot; a slot's is this one shifted by the slot.
#[cfg(wz_owes_answers)]
const READY: usize = 1 << READY_SHIFT;

// The places count to twice the slots, the ready bits are one a slot, and every field lies apart
// from the debts' bits and from each other.
#[cfg(wz_owes_answers)]
const _: () = {
    assert!(RING_BITS + 1 == 2 * REFUSED_FINALS);
    assert!(
        (WAITS | LINKS_OWN | LOOKED) >> HEAD_SHIFT == 0
            && TAIL_SHIFT >= HEAD_SHIFT + 3
            && READY_SHIFT >= TAIL_SHIFT + 3
    );
    assert!(READY_SHIFT + REFUSED_FINALS as u32 <= usize::BITS);
};

/// What a face's mark said when it was read ([`OwesMark::word`]): a read of the face asks it of
/// each debt, so what it owes is read once and not once a question.
#[derive(Clone, Copy)]
pub(super) struct Debts(MarkWord);

impl Debts {
    /// Whether the session of the face's link was over, ended by a step or asked to end.
    #[inline(always)]
    pub(super) fn link_over(self) -> bool {
        self.0 & OVER != 0
    }

    /// Whether a step of the read ended the session of the face's link.
    #[inline(always)]
    pub(super) fn link_ended(self) -> bool {
        self.0 & ENDED != 0
    }

    /// Whether the session of the face's link was asked to end.
    #[cfg(any(feature = "listen", feature = "group", wz_face_joins, test))]
    #[inline(always)]
    pub(super) fn end_asked(self) -> bool {
        self.0 & ASKED != 0
    }

    /// Whether a turn of the row has anything to serve beside its link's input: one test, past
    /// which a face that owes nothing is asked nothing more of what it owes.
    #[inline(always)]
    pub(super) fn serves(self) -> bool {
        #[cfg(any(
            wz_owes_answers,
            not(wz_told_at_once),
            feature = "interest-answer",
            wz_leaves_answers,
            wz_close_waits_place,
            not(wz_runtime_link_owes),
            feature = "listen"
        ))]
        {
            self.0 & SERVED != 0
        }
        #[cfg(not(any(
            wz_owes_answers,
            not(wz_told_at_once),
            feature = "interest-answer",
            wz_leaves_answers,
            wz_close_waits_place,
            not(wz_runtime_link_owes),
            feature = "listen"
        )))]
        {
            false
        }
    }

    /// Whether the read left an answer that waits for the running call of its get
    /// ([`OwesMark::leave_answer`]).
    #[cfg(wz_leaves_answers)]
    #[inline(always)]
    pub(super) fn behind(self) -> bool {
        self.0 & BEHIND != 0
    }

    /// Whether another send kept a write of the read's out ([`OwesMark::keep_out`]).
    #[cfg(wz_close_waits_place)]
    #[inline(always)]
    pub(super) fn kept_out(self) -> bool {
        self.0 & KEPT_OUT != 0
    }

    /// Whether the rest of a frame stands first in the face's link ([`OwesMark::tell_rest`]).
    #[cfg(not(wz_runtime_link_owes))]
    #[inline(always)]
    pub(super) fn leaves_rest(self) -> bool {
        self.0 & REST != 0
    }

    /// Whether the face's link is read behind an older one of its peer
    /// ([`OwesMark::wait_older`]).
    #[cfg(feature = "listen")]
    #[inline(always)]
    pub(super) fn behind_older(self) -> bool {
        self.0 & BEHIND_OLDER != 0
    }

    /// Whether a new link of the peer waits for the face's to run dry ([`OwesMark::go_ahead`]).
    #[cfg(feature = "listen")]
    #[inline(always)]
    pub(super) fn ahead(self) -> bool {
        self.0 & AHEAD != 0
    }

    /// Whether the read owes a peer's Interest the rest of its answer
    /// ([`OwesMark::tell_answer`]).
    #[cfg(feature = "interest-answer")]
    #[inline(always)]
    pub(super) fn answer_owed(self) -> bool {
        self.0 & ANSWER != 0
    }

    /// Whether a wait for room for the answers owed was under way or spent
    /// ([`OwesMark::begin_wait`]).
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn waits_room(self) -> bool {
        self.0 & WAITS != 0
    }

    /// Whether the face owed answers ([`OwesMark::owes`]).
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn owes(self) -> bool {
        owes_in(self.0)
    }

    /// Whether a Request of the face's link waited for its dispatch: the face owed answers, or its
    /// link the end of the declarations. That end goes before any answer: an answer longer than a
    /// batch may not go before it, and none of its length is known before its query is dispatched.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn requests_wait(self) -> bool {
        let waits = owes_in(self.0);
        #[cfg(wz_holds_chains)]
        let waits = waits || self.amid();
        waits
    }

    /// Whether the face owed answers its link may be sent now: not the puts laid while the end of the
    /// declarations is owed (`Session::keep_put`), which wait for no room of the link.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn owes_now(self) -> bool {
        #[cfg(wz_keeps_puts)]
        if self.0 & AMID != 0 {
            return owes_in(self.0 & !LAID);
        }
        self.owes()
    }

    /// Whether puts laid are all the look for what the link is owed would visit the face for, and the end
    /// of the declarations they wait for is owed still.
    #[cfg(wz_keeps_puts)]
    #[inline(always)]
    pub(super) fn stands_behind_end(self) -> bool {
        self.0 & AMID != 0 && self.0 & LOOKED == LAID
    }

    /// Whether the face's link owed its peer the end of the declarations
    /// ([`OwesMark::tell_amid`]).
    #[cfg(wz_holds_chains)]
    #[inline(always)]
    pub(super) fn amid(self) -> bool {
        self.0 & AMID != 0
    }

    /// Whether a put, or a column's get, waited for the face's room to come again
    /// ([`OwedAnswers::ask_puts`]).
    #[cfg(wz_looks_again)]
    #[inline(always)]
    pub(super) fn puts_wait(self) -> bool {
        self.0 & PUTS != 0
    }

    /// Whether an answer to the group waited for the next turn of the session's pace
    /// ([`OwesMark::wait_turn`]).
    #[cfg(wz_replies_paced)]
    #[inline(always)]
    pub(super) fn waits_turn(self) -> bool {
        self.0 & TURN != 0
    }

    /// Whether such a put waits for the look alone ([`AT_ONCE`]).
    #[cfg(wz_looks_again)]
    #[inline(always)]
    pub(super) fn puts_at_once(self) -> bool {
        self.0 & AT_ONCE != 0
    }

    /// Whether an answer of the face is left to send, within its wait for room or past it.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn answers_left(self) -> bool {
        self.0 & (OWES | LATE) != 0
    }

    /// Whether the session holds something for the face that was handed to it for the wire: an answer or
    /// a put kept for the link's room, a change of the declarations and, for one whose link is `up`, the
    /// rest of the declarations it is told as it comes up.
    #[cfg(feature = "send-wait")]
    pub(super) fn holds_unsent(self, up: bool) -> bool {
        let owed = false;
        #[cfg(not(wz_told_at_once))]
        let owed = owed || self.told();
        #[cfg(wz_owes_answers)]
        let owed = owed || self.answers_left();
        #[cfg(wz_holds_chains)]
        let owed = owed || (up && self.amid());
        #[cfg(not(wz_holds_chains))]
        let _ = up;
        owed
    }

    /// Whether an answer of the face waits past its wait for room ([`LATE`]).
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    fn waits_late(self) -> bool {
        self.0 & LATE != 0
    }

    /// Whether the look for what the links are owed visits the face.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn looked_for(self) -> bool {
        self.0 & LOOKED != 0
    }

    /// Whether the face kept a refused Request's Final it had not sent: what stops
    /// the read of a link until it is sent (`Session::reads_stop_for_room`).
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn holds_final(self) -> bool {
        self.0 & FINAL != 0
    }

    /// Whether a refused Request's Final whose wait for room was settled is all the face owes within a
    /// wait: it waits for the room, or for a row that comes free.
    #[cfg(wz_owes_answers)]
    pub(super) fn waits_for_row(self) -> bool {
        self.0 & (OWES | LATE) == FINAL | LATE
    }

    /// Whether a step of the read ended the session of the face's link with records of it kept.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn ends_keeping(self) -> bool {
        self.link_ended() && self.keeps_records()
    }

    /// Whether the read may have kept records of the face's link ([`OwesMark::keep_record`]).
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn keeps_records(self) -> bool {
        self.0 & KEPT != 0
    }

    /// Whether the read left a record where the link holds it ([`OwesMark::tell_left`]).
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn leaves_one(self) -> bool {
        self.0 & LEFT != 0
    }

    /// Whether a step of the read takes one unit of the link's input and no more: it left a record
    /// ([`Self::leaves_one`]), or the store keeps input that goes before what the link's socket holds
    /// ([`Self::keeps_input`]).
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn reads_one(self) -> bool {
        #[cfg(wz_reads_on)]
        const ONE: usize = LEFT | INPUT;
        #[cfg(not(wz_reads_on))]
        const ONE: usize = LEFT;
        self.0 & ONE != 0
    }

    /// Whether the store keeps input of the face's link ([`OwesMark::keep_input`]).
    #[cfg(any(wz_reads_on, feature = "listen"))]
    #[inline(always)]
    pub(super) fn keeps_input(self) -> bool {
        #[cfg(wz_reads_on)]
        return self.0 & INPUT != 0;
        #[cfg(not(wz_reads_on))]
        false
    }

    /// Whether the face was owed changes of the declarations ([`OwesMark::owes_told`]).
    #[cfg(not(wz_told_at_once))]
    #[inline(always)]
    pub(super) fn told(self) -> bool {
        self.0 & TOLD != 0
    }
}

impl OwesMark {
    /// Nothing owed.
    pub(super) const fn new() -> Self {
        Self {
            word: MarkCell::new(0),
            #[cfg(wz_owes_answers)]
            refused: [const { UnsafeCell::new(MaybeUninit::uninit()) }; REFUSED_FINALS],
        }
    }

    /// Every debt of the face, read once.
    #[inline(always)]
    pub(super) fn word(&self) -> Debts {
        Debts(self.word.load(Ordering::Acquire))
    }

    /// Set `bit` after the work it tells was made, whatever the word holds, and answer the word
    /// before. A maker that leaves a bit it finds set alone is told nothing of a clear made since,
    /// whose turn may have read the work before this maker's.
    #[inline(always)]
    fn note(&self, bit: MarkWord) -> MarkWord {
        self.word.fetch_or(bit, Ordering::AcqRel)
    }

    /// Clear `bit` before the work it tells is read, and answer the word before: work made past
    /// the clear sets it again.
    #[inline(always)]
    fn take(&self, bit: MarkWord) -> MarkWord {
        self.word.fetch_and(!bit, Ordering::AcqRel)
    }

    /// Say a step of the read ended the session of the face's link.
    pub(super) fn end_link(&self) {
        self.note(ENDED);
    }

    /// Ask the session of the face's link to end, from any thread.
    pub(super) fn ask_end(&self) {
        self.note(ASKED);
    }

    /// The face holds a link whose session neither ended nor was asked to, and whose read owes no
    /// answer yet, or none.
    pub(super) fn ready_link(&self) {
        self.take(LINKS_OWN);
    }

    /// The face goes on past the end of its own link, over those that joined it: a request to end
    /// it stands, and so does the end of the declarations its peer is owed.
    #[cfg(wz_face_joins)]
    pub(super) fn outlive_link(&self) {
        let ends = LINKS_OWN & !ASKED;
        #[cfg(wz_holds_chains)]
        let ends = ends & !AMID;
        self.take(ends);
    }

    /// Say whether the face's link owes its peer the end of the declarations, by the one writer of
    /// that fact (`Session::hold_chains_of`). A word that says so already is left alone.
    #[cfg(wz_holds_chains)]
    pub(super) fn tell_amid(&self, amid: bool) {
        if self.word().amid() == amid {
            return;
        }
        if amid {
            self.note(AMID);
        } else {
            self.take(AMID);
        }
    }

    /// Say whether the read owes a peer's Interest the rest of its answer, by the holder of the
    /// row's read slot after each step of the answers. A word that says so already is left alone,
    /// as no other writes the bit.
    #[cfg(feature = "interest-answer")]
    pub(super) fn tell_answer(&self, owes: bool) {
        if self.word().answer_owed() == owes {
            return;
        }
        if owes {
            self.note(ANSWER);
        } else {
            self.take(ANSWER);
        }
    }

    /// Say whether the rest of a frame stands first in the face's link, by the holder of its send place
    /// as it lets go, where the word says otherwise.
    #[cfg(not(wz_runtime_link_owes))]
    #[cold]
    pub(super) fn tell_rest(&self, left: bool) {
        if left {
            self.note(REST);
        } else {
            self.take(REST);
        }
    }

    /// Say an answer to the group waits for the next turn of the session's pace, from any thread.
    #[cfg(wz_replies_paced)]
    pub(super) fn wait_turn(&self) {
        self.note(TURN);
    }

    /// That turn came, said by the step that finds it before what waits for it runs: an ask made since
    /// stands for the turn after it.
    #[cfg(wz_replies_paced)]
    pub(super) fn turn_came(&self) {
        self.take(TURN);
    }

    /// Say the read left an answer where its link holds it, by the read and under the session's lock,
    /// which the end of what the answer waits for takes before it tells the links left
    /// ([`Self::take_behind`]).
    #[cfg(wz_leaves_answers)]
    pub(super) fn leave_answer(&self) {
        self.note(BEHIND);
    }

    /// Have the link read on from the answer its read left: whether it left one.
    #[cfg(wz_leaves_answers)]
    pub(super) fn take_behind(&self) -> bool {
        self.word().behind() && self.take(BEHIND) & BEHIND != 0
    }

    /// Whether the read's link is left behind an answer still, asked after the read said when its
    /// row is due next: a write of the word, so one who takes the mark after it
    /// ([`Self::take_behind`]) finds that due written, and what it makes due stands.
    #[cfg(wz_leaves_answers)]
    pub(super) fn still_behind(&self) -> bool {
        self.note(0) & BEHIND != 0
    }

    /// Have the face's link read once every older one of its peer that goes ahead ran dry, by the
    /// holder of the face's read slot.
    #[cfg(feature = "listen")]
    pub(super) fn wait_older(&self) {
        self.note(BEHIND_OLDER);
    }

    /// The face's link waits for none of its peer's any more, by the holder of the read slot.
    #[cfg(feature = "listen")]
    pub(super) fn read_after_older(&self) {
        self.take(BEHIND_OLDER);
    }

    /// Have the face's link tell once it ran dry, by the read of a new link of its peer.
    #[cfg(feature = "listen")]
    pub(super) fn go_ahead(&self) {
        self.note(AHEAD);
    }

    /// The face's link ran dry after it was asked to go ahead, by the holder of its read slot.
    #[cfg(feature = "listen")]
    pub(super) fn ran_dry(&self) {
        self.take(AHEAD);
    }

    /// Say another send's hold kept a write of the read's out, by the read.
    #[cfg(wz_close_waits_place)]
    pub(super) fn keep_out(&self) {
        self.note(KEPT_OUT);
    }

    /// Say the write kept out is asked for again, by the read, whose step sets the bit again where
    /// the link is held still.
    #[cfg(wz_close_waits_place)]
    pub(super) fn let_in(&self) {
        self.take(KEPT_OUT);
    }

    /// Say the face's wait for room began, by the holder of its read slot.
    #[cfg(wz_owes_answers)]
    pub(super) fn begin_wait(&self) {
        self.note(WAITS);
    }

    /// Say the face waits for no room, by the holder of its read slot.
    #[cfg(wz_owes_answers)]
    pub(super) fn end_wait(&self) {
        self.take(WAITS);
    }

    /// Say the read may keep records of the face's link: by the read, after the
    /// store took one.
    #[cfg(wz_owes_answers)]
    pub(super) fn keep_record(&self) {
        self.note(KEPT);
    }

    /// Say the store keeps input of the face's link, by the holder of its read slot after the store took
    /// it: whether nothing said so before.
    #[cfg(wz_reads_on)]
    pub(super) fn keep_input(&self) -> bool {
        self.note(INPUT) & INPUT == 0
    }

    /// Say the store keeps no more input of the face's link, by the holder of its read slot, which
    /// took it all back.
    #[cfg(wz_reads_on)]
    pub(super) fn took_input(&self) {
        self.take(INPUT);
    }

    /// Say whether the read left a record where its link holds it: by the read, at each it may leave
    /// there, and taken back by who has the link read on (`Session::read_left`).
    #[cfg(wz_owes_answers)]
    pub(super) fn tell_left(&self, leaves: bool) {
        if self.word().leaves_one() == leaves {
            return;
        }
        if leaves {
            self.note(LEFT);
        } else {
            self.take(LEFT);
        }
    }

    /// Say the read keeps no record of the face's link, `holds` asked after the bit is cleared
    /// whether the store holds one still: a record another read of the face kept meanwhile sets
    /// it again, so none is left with the bit clear. Whether one is held.
    #[cfg(wz_owes_answers)]
    pub(super) fn kept_none(&self, holds: impl FnOnce() -> bool) -> bool {
        self.take(KEPT);
        let held = holds();
        if held {
            self.keep_record();
        }
        held
    }

    /// Whether the face owes answers: a refused Request's Final it keeps, a Final left in its
    /// query's row, or a reply the store holds within its wait for room. Not the puts it keeps for
    /// the end of the declarations ([`Debts::owes_now`]): the declarations go before them, and one
    /// that waited for them would never leave.
    #[cfg(wz_owes_answers)]
    pub(super) fn owes(&self) -> bool {
        self.word().owes_now()
    }

    /// Whether the store holds a reply for the face: what a send to it asks before it looks in
    /// the store.
    #[cfg(wz_owes_answers)]
    pub(super) fn holds_replies(&self) -> bool {
        self.word.load(Ordering::Acquire) & REPLIES != 0
    }

    /// Whether puts lie in the ring of the face's place, read true by who laid one until it left.
    #[cfg(wz_put_rings)]
    #[inline(always)]
    pub(super) fn holds_laid(&self) -> bool {
        self.word.load(Ordering::Acquire) & LAID != 0
    }

    /// Whether a program waits for the face's room to go on with its answer.
    #[cfg(all(wz_owes_answers, feature = "replay-cache"))]
    pub(super) fn asks_room(&self) -> bool {
        self.word.load(Ordering::Acquire) & ROOM != 0
    }

    /// Whether the face is owed changes of the declarations its link had no room for.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn owes_told(&self) -> bool {
        self.word.load(Ordering::Acquire) & TOLD != 0
    }

    /// Say whether the face is owed changes of the declarations, by their one writer after the
    /// tables were written (`Session::note_owing`): whether this set the bit anew, the one change
    /// its writer wakes the face's read for. A clear writes only a word that holds the bit.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn tell_told(&self, owes: bool) -> bool {
        if owes {
            return self.note(TOLD) & TOLD == 0;
        }
        if self.owes_told() {
            self.take(TOLD);
        }
        false
    }

    /// The word of a mark that says a refused Request's Final is kept, and nothing else.
    #[cfg(all(test, feature = "std", wz_owes_answers))]
    pub(super) const KEPT_FINAL: usize = FINAL;

    /// Put `word` in the mark, answering the word it held: a test stands a face in what a mark
    /// says, and back.
    #[cfg(all(test, feature = "std", wz_owes_answers))]
    pub(super) fn replace(&self, word: usize) -> usize {
        self.word.swap(word, Ordering::AcqRel)
    }

    /// Keep `to`, the Final of a Request a read of the face refused for want of a row, with no
    /// lock and no wait: `Ok` with the word before, which held `FINAL` where it kept another, or
    /// `Err` with the word, nothing kept, where every slot is taken. Made by the read that refused
    /// the Request; reads of several links of one face may keep theirs at once, each in a slot of
    /// its own.
    #[cfg(wz_owes_answers)]
    fn keep_refused(&self, to: UnsentFinal) -> Result<usize, usize> {
        // Reserved first: the slot past the tail is this read's from here, as no other read
        // reserves it and the sender reads it only once its ready bit is set.
        let was = self
            .word
            .try_update(Ordering::AcqRel, Ordering::Acquire, |was| {
                let (head, tail) = (ring_at(was, HEAD_SHIFT), ring_at(was, TAIL_SHIFT));
                (tail.wrapping_sub(head) & RING_BITS < REFUSED_FINALS)
                    .then(|| with_ring_at(was, TAIL_SHIFT, tail.wrapping_add(1)) | FINAL)
            })?;
        let slot = ring_at(was, TAIL_SHIFT) % REFUSED_FINALS;
        if let Some(cell) = self.refused.get(slot) {
            // SAFETY: the slot was reserved above and is written by this read alone; the sender
            // that read what it held last moved the head past it before the reservation, which
            // read that move (`Self::pop_refused`).
            unsafe { (*cell.get()).write(to) };
        }
        // Released after the write, so the sender that reads the bit reads the Final whole.
        self.word.fetch_or(READY << slot, Ordering::Release);
        Ok(was)
    }

    /// Say the Err of the first Final kept left ([`UnsentFinal::is_refusal`]), so the Final alone is
    /// sent once the link has room: by the sender that read it ([`Self::first_refused`]), under the
    /// face's send place still.
    #[cfg(wz_owes_answers)]
    #[cold]
    pub(super) fn refusal_told(&self) {
        let head = ring_at(self.word.load(Ordering::Acquire), HEAD_SHIFT);
        if let Some(cell) = self.refused.get(head % REFUSED_FINALS) {
            // SAFETY: the caller read this slot, so it was written whole, its ready bit is set and
            // no read writes it before the head moves past it, which only the holder of the face's
            // send place does, as it is the one that reads it.
            unsafe { (*cell.get()).assume_init_mut() }.refusal_told();
        }
    }

    /// The first Final kept, written whole, for the sender of the face's answers, under the face's
    /// send place: `None` where none is kept, and where the first is still being written, which
    /// its read has the face's answers sent after (`DirectSink::keep_refused`).
    #[cfg(wz_owes_answers)]
    pub(super) fn first_refused(&self) -> Option<UnsentFinal> {
        let word = self.word.load(Ordering::Acquire);
        let head = ring_at(word, HEAD_SHIFT);
        if head == ring_at(word, TAIL_SHIFT) {
            return None;
        }
        let slot = head % REFUSED_FINALS;
        if word & (READY << slot) == 0 {
            return None;
        }
        let cell = self.refused.get(slot)?;
        // SAFETY: the ready bit, read with `Acquire`, was set with `Release` after the slot was
        // written whole, and no read writes it again before the head moves past it, which only
        // the holder of the face's send place does (`Self::pop_refused`).
        Some(unsafe { (*cell.get()).assume_init_read() })
    }

    /// Let go of the first Final kept, sent or gone, by the sender that read it
    /// (`Self::first_refused`) under the face's send place: the word before, where this let go
    /// of the last and cleared `FINAL`.
    #[cfg(wz_owes_answers)]
    fn pop_refused(&self) -> Option<usize> {
        // Released, so the read that reserves the slot next writes it after this sender read it.
        let made = self
            .word
            .try_update(Ordering::AcqRel, Ordering::Acquire, |was| {
                let (head, tail) = (ring_at(was, HEAD_SHIFT), ring_at(was, TAIL_SHIFT));
                if head == tail {
                    return None;
                }
                let ready = READY << (head % REFUSED_FINALS);
                let next = head.wrapping_add(1) & RING_BITS;
                let now = with_ring_at(was & !ready, HEAD_SHIFT, next);
                Some(if next == tail { now & !FINAL } else { now })
            })
            .ok()?;
        let emptied =
            ring_at(made, HEAD_SHIFT).wrapping_add(1) & RING_BITS == ring_at(made, TAIL_SHIFT);
        emptied.then_some(made)
    }
}

/// The count of the field at `shift` of a mark's word.
#[cfg(wz_owes_answers)]
#[inline(always)]
const fn ring_at(word: usize, shift: u32) -> usize {
    (word >> shift) & RING_BITS
}

/// `word` with the field at `shift` set to `to`, counted modulo the places.
#[cfg(wz_owes_answers)]
#[inline(always)]
const fn with_ring_at(word: usize, shift: u32, to: usize) -> usize {
    (word & !(RING_BITS << shift)) | ((to & RING_BITS) << shift)
}

/// The puts laid for the row of a group, as the group's send part takes them under the row's send place
/// (`group::GroupTx::send_laid`): the session's store and the row's mark, borrowed where they lie.
#[cfg(wz_lays_on_groups)]
pub(super) struct LaidFor {
    answers: core::ptr::NonNull<OwedAnswers>,
    mark: core::ptr::NonNull<OwesMark>,
    at: usize,
    /// Whether what is sent now is answered as one, which no put goes among.
    apart: core::cell::Cell<bool>,
}

#[cfg(wz_lays_on_groups)]
impl LaidFor {
    /// The puts `answers` holds for the row at place `at`, whose mark is `mark`.
    ///
    /// # Safety
    ///
    /// Both stay where they lie for as long as this one is used.
    pub(super) unsafe fn of(answers: &OwedAnswers, mark: &OwesMark, at: usize) -> Self {
        Self {
            answers: core::ptr::NonNull::from(answers),
            mark: core::ptr::NonNull::from(mark),
            at,
            apart: core::cell::Cell::new(false),
        }
    }

    /// Those of no row, for a test of what holds them that reaches none.
    #[cfg(test)]
    pub(super) const fn of_no_row() -> Self {
        Self {
            answers: core::ptr::NonNull::dangling(),
            mark: core::ptr::NonNull::dangling(),
            at: 0,
            apart: core::cell::Cell::new(false),
        }
    }

    fn mark(&self) -> &OwesMark {
        // SAFETY: the contract of `Self::of`.
        unsafe { self.mark.as_ref() }
    }

    /// Whether a put is laid that may leave now.
    #[inline(always)]
    pub(super) fn any(&self) -> bool {
        self.mark().holds_laid() && !self.apart.get()
    }

    /// The first of them whose priority is none of `past` ([`OwedAnswers::first_laid`]).
    pub(super) fn first(&self, past: Priorities) -> Option<InHand<'_>> {
        // SAFETY: the contract of `Self::of`.
        let answers = unsafe { self.answers.as_ref() };
        answers.first_laid(self.at, self.mark(), past)
    }

    /// `said`, with no put sent among what it sends.
    pub(super) fn with_none_among<U>(&self, said: impl FnOnce() -> U) -> U {
        self.apart.set(true);
        let said = said();
        self.apart.set(false);
        said
    }
}

/// The bits of [`OwedAnswers::owing`] that count the faces marked as owing: more than the places of any
/// session and the threads that mark one.
#[cfg(wz_put_rings)]
const FACES: usize = (1 << 20) - 1;
#[cfg(all(wz_owes_answers, not(wz_put_rings)))]
const FACES: usize = usize::MAX;
/// One put being laid, among the bits there that count them, up to [`LAYS_OVER`].
#[cfg(wz_put_rings)]
const A_LAY: usize = FACES + 1;
/// Set there once the close takes no more puts laid ([`OwedAnswers::end_lays`]).
#[cfg(wz_put_rings)]
const LAYS_OVER: usize = 1 << 31;
#[cfg(wz_put_rings)]
const LAYS: usize = LAYS_OVER - A_LAY;

/// A put being laid, which the close waits for ([`OwedAnswers::laying`]).
#[cfg(wz_put_rings)]
struct Laying<'o>(&'o AtomicUsize);

#[cfg(wz_put_rings)]
impl Drop for Laying<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(A_LAY, Ordering::Release);
    }
}

/// The answers the session's reader owes its links, and how many faces are marked as owing
/// ([`OwesMark`]), read with no lock.
///
/// The word that counts the faces also says whether a put may still be laid and how many are being laid:
/// run-down protection, as Windows' `EX_RUNDOWN_REF`. A writer enters it, publishes and leaves, and the
/// close ends the entering and then waits until none is inside, so every put it let in lies where the
/// close's last look finds it and no other is ever answered as sent.
///
/// No byte of a store is written as the session opens.
#[cfg(wz_owes_answers)]
pub(super) struct OwedAnswers {
    held: wz_platform::os::Mutex<Held>,
    #[cfg(wz_put_rings)]
    rings: PutRings,
    owing: AtomicUsize,
}

#[cfg(wz_owes_answers)]
impl OwedAnswers {
    /// No answer owed, made in `at` field by field, over `stores` where each link has its own.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The store is not moved from `at` until it is dropped there.
    pub(super) unsafe fn init_at(
        at: core::ptr::NonNull<Self>,
        #[cfg(wz_replies_by_link)] stores: LinkStores,
    ) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once; the held answers are written in the
        // place the mutex hands back before it is taken.
        unsafe {
            addr_of_mut!((*at).owing).write(AtomicUsize::new(0));
            #[cfg(wz_put_rings)]
            addr_of_mut!((*at).rings).write(PutRings(stores));
            wz_platform::os::mutex_in(
                core::ptr::NonNull::new_unchecked(addr_of_mut!((*at).held)),
                |place: &mut MaybeUninit<Held>| {
                    let held = place.as_mut_ptr();
                    #[cfg(not(wz_replies_by_link))]
                    let stores = UnsentReplies::none_held();
                    addr_of_mut!((*held).replies).write(stores);
                    addr_of_mut!((*held).unheld).write(0);
                    addr_of_mut!((*held).expired).write(0);
                    place.assume_init_mut()
                },
            );
        }
    }

    /// Count `mark`'s face as owing before `change` makes its mark, so no look that finds the
    /// mark finds the count without it, and take the count back where the face owed already: the
    /// mark before.
    fn marking(&self, change: impl FnOnce() -> usize) -> usize {
        self.owing.fetch_add(1, Ordering::AcqRel);
        let was = change();
        if was & LOOKED != 0 {
            self.owing.fetch_sub(1, Ordering::AcqRel);
        }
        was
    }

    /// A face whose mark was `was` before a clear of `bit` is looked for no more: it is counted no
    /// more.
    fn unmarked(&self, was: usize, bit: usize) {
        if was & LOOKED == bit {
            self.owing.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// Hold a reply to the query `to` names, which `write` writes into the free bytes it is
    /// handed, `mark` the mark of the face of its place. Refused for room where every head of the
    /// place's store is taken, the system has no page to give for it, or `write` found none (the reply does not fit the bytes left there, or
    /// is not written from its parts), its maker's to wait with or to count
    /// (`Session::reply_lacks_room`); refused as `write` refused it where its own bytes cannot be
    /// written.
    pub(super) fn hold(
        &self,
        to: UnsentFinal,
        mark: &OwesMark,
        write: impl FnOnce(&mut [u8]) -> Result<WrittenReply, ReplyError>,
    ) -> Result<(), ReplyError> {
        let mut held = self.held.lock();
        let kept = match held.replies_to_hold(to.place()) {
            Some(replies) => replies.hold(to, write),
            None => Err(ReplyError::NoRoom),
        };
        match kept {
            Ok(()) => {}
            Err(ReplyError::Unwritable) => return Err(ReplyError::Unwritable),
            Err(_) => return Err(ReplyError::NoRoom),
        }
        #[cfg(wz_put_rings)]
        if let Some(ring) = self.rings.at(to.place()) {
            ring.held.fetch_add(1, Ordering::Release);
        }
        self.held_one(mark);
        Ok(())
    }

    /// A reply was held for `mark`'s face, under the store's lock.
    #[inline(always)]
    fn held_one(&self, mark: &OwesMark) {
        // A Final left past its wait is no reply's: the first one held behind it waits as any does, and
        // the Final with it.
        if !mark.holds_replies() && mark.word().waits_late() {
            self.mark_row(mark);
            self.take_late(mark);
        }
        self.marking(|| mark.note(REPLIES));
    }

    /// The first reply held for place `at` was let go of, the last where `last`: its face marked by `mark`
    /// holds replies no more then. Under the store's lock.
    fn let_go_one(&self, at: usize, mark: &OwesMark, last: bool) {
        #[cfg(wz_put_rings)]
        if let Some(ring) = self.rings.at(at) {
            ring.gone.fetch_add(1, Ordering::Release);
        }
        #[cfg(not(wz_put_rings))]
        let _ = at;
        if last {
            self.unmarked(mark.take(REPLIES), REPLIES);
        }
    }

    /// Lay a put made for the link, or the join, of `generation` in the ring of place `at`, `mark` that
    /// of its face, behind every put laid there before and every reply held, which `write` writes into the
    /// bytes it asks of those free: `None` where the ring lacks a row or the bytes, `write` wrote none, or
    /// the close takes no more ([`Self::lays_over`]). Any thread lays one, with nothing held; whoever takes
    /// the place next sends it (`Session::write_owed`).
    #[cfg(wz_put_rings)]
    pub(super) fn lay(
        &self,
        at: usize,
        mark: &OwesMark,
        (generation, sender): (u64, u64),
        write: impl FnOnce(PutRoom<'_, '_>) -> Option<WrittenPut>,
    ) -> Option<Laid<'_>> {
        let _laying = self.begin_lay()?;
        let ring = self.rings.to_lay(at)?;
        let behind = ring.held.load(Ordering::Acquire);
        let mut claim = None;
        let written = write(PutRoom {
            ring: ring.laid,
            claim: &mut claim,
        })?;
        let put = LaidPut {
            generation,
            behind,
            sender,
            offered: false,
            written,
        };
        #[cfg(wz_lays_puts)]
        let row = claim?.publish(put);
        #[cfg(not(wz_lays_puts))]
        let row = {
            claim?.leave(put);
            core::marker::PhantomData
        };
        // Marked once it is published: who clears the mark looks at the ring again after.
        let was = self.marking(|| mark.note(LAID));
        #[cfg(not(wz_keeps_puts))]
        let _ = was;
        Some(Laid {
            row,
            #[cfg(wz_keeps_puts)]
            amid: was & AMID != 0,
        })
    }

    /// Begin to lay a put: `None` once the close takes no more, or while more threads lay one than the word
    /// counts.
    #[cfg(wz_put_rings)]
    fn begin_lay(&self) -> Option<Laying<'_>> {
        let enter = |word: usize| {
            (word & LAYS_OVER == 0 && word & LAYS != LAYS).then(|| word.wrapping_add(A_LAY))
        };
        (self.owing)
            .try_update(Ordering::AcqRel, Ordering::Acquire, enter)
            .is_ok()
            .then(|| Laying(&self.owing))
    }

    /// Lay no put from here on, as the close is about to send what lies laid for the last time: whether a
    /// face owes anything or a put is being laid still.
    #[cfg(wz_put_rings)]
    pub(super) fn end_lays(&self) -> bool {
        self.owing.fetch_or(LAYS_OVER, Ordering::AcqRel) & !LAYS_OVER != 0
    }

    /// Whether the close takes no more puts laid.
    #[cfg(wz_lays_puts)]
    pub(super) fn lays_over(&self) -> bool {
        self.owing.load(Ordering::Acquire) & LAYS_OVER != 0
    }

    /// Whether a put is being laid: once it answers no after [`Self::end_lays`], every put laid lies where
    /// a look for one finds it.
    #[cfg(wz_put_rings)]
    pub(super) fn laying(&self) -> bool {
        self.owing.load(Ordering::Acquire) & LAYS != 0
    }

    /// The first put laid for place `at` whose priority is none of `past`, in the caller's hand, `mark`
    /// that of the place's face, which holds none laid once none is found. Under the place's send place, which the caller holds, or as the
    /// session lets go of all of them.
    #[cfg(wz_put_rings)]
    pub(super) fn first_laid(
        &self,
        at: usize,
        mark: &OwesMark,
        past: Priorities,
    ) -> Option<InHand<'_>> {
        if !mark.holds_laid() {
            return None;
        }
        let ring = self.rings.at(at)?.laid;
        if let Some(first) = ring.first(past) {
            return Some(first);
        }
        if past.any() {
            return None;
        }
        let was = mark.take(LAID);
        if was & LAID != 0 {
            self.unmarked(was, LAID);
        }
        // One published before the mark was cleared is seen here; one after marks the face itself.
        if !ring.holds_any() {
            return None;
        }
        self.marking(|| mark.note(LAID));
        ring.first(past)
    }

    /// Whether `put`, laid for place `at`, leaves before the replies the place holds: all of them were made
    /// after it, or wait past their wait for room, which holds nothing back (`Self::mark_late`).
    #[cfg(wz_put_rings)]
    pub(super) fn goes_before_replies(&self, at: usize, mark: &OwesMark, put: &LaidPut) -> bool {
        let Some(ring) = self.rings.at(at).filter(|_| !mark.word().waits_late()) else {
            return true;
        };
        let left = put.behind.wrapping_sub(ring.gone.load(Ordering::Acquire));
        // Wrapped past zero where more left than were held before it.
        left == 0 || left > u32::MAX / 2
    }

    /// Let go of the puts laid for place `at`, whose link takes no more of them: how many, and the
    /// bytes of their messages.
    #[cfg(wz_put_rings)]
    pub(super) fn let_go_laid_at(&self, at: usize, mark: &OwesMark) -> (u32, u64) {
        let (mut gone, mut bytes) = (0u32, 0u64);
        while let Some(put) = self.first_laid(at, mark, Priorities::NONE) {
            bytes = bytes.saturating_add(put.bytes().len() as u64);
            put.sent();
            gone = gone.saturating_add(1);
        }
        (gone, bytes)
    }

    /// Let go of all that is held for place `at`, whose link its session's close ends: how many
    /// messages.
    #[cfg(not(feature = "link-facts"))]
    pub(super) fn let_go_at(&self, at: usize, mark: &OwesMark) -> u32 {
        #[cfg(wz_put_rings)]
        let (mut gone, _) = self.let_go_laid_at(at, mark);
        #[cfg(not(wz_put_rings))]
        let mut gone = 0u32;
        let mut held = self.held.lock();
        let Some(store) = held.replies_at(at) else {
            return gone;
        };
        while store.first_at(at).is_some() {
            gone = gone.saturating_add(1);
            let last = !store.let_go_first_at(at);
            self.let_go_one(at, mark, last);
        }
        gone
    }

    /// Keep `to`, the Final of a Request a read of `mark`'s face refused for want of a row, in the
    /// mark, with no lock and no wait ([`OwesMark::keep_refused`]), the face counted as owing.
    /// A link's read stops once it keeps one, so one the mark has no slot for is a fault of that stop:
    /// counted ([`Self::unheld`]) and the session kept.
    pub(super) fn keep_refused(&self, mark: &OwesMark, to: UnsentFinal) {
        let mut kept = false;
        self.marking(|| match mark.keep_refused(to) {
            Ok(was) => {
                kept = true;
                was
            }
            // Every slot taken holds `FINAL`, so the count just made is taken back.
            Err(was) => was,
        });
        if kept {
            return;
        }
        debug_assert!(kept, "a link's read keeps one refused Final at a time");
        self.count_unheld();
    }

    /// Let go of the first Final `mark` keeps ([`OwesMark::first_refused`]), sent or gone, by
    /// the sender of its face's answers under the face's send place: the face is counted no more
    /// where that was the last thing it owed.
    pub(super) fn pop_refused(&self, mark: &OwesMark) {
        if let Some(was) = mark.pop_refused() {
            self.unmarked(was, FINAL);
        }
    }

    /// Mark `mark`'s face as owed a Final left in its query's row, by whoever left it there,
    /// after it did (`FinalHolds::keeping_finals`), counted as owing as the other answers' bits are.
    ///
    /// A bit found set may be left alone, and the count with it, since the rows are written and
    /// read under one lock (`QueryPlane::with_holds`): a sender that read them before this Final
    /// took the bit before that lock, which the maker then took after it.
    pub(super) fn mark_row(&self, mark: &OwesMark) {
        self.set(mark, ROW);
    }

    /// Mark `mark`'s face as owed a Final left in its query's row, or a reply held, past its wait for
    /// room, by the sender that left it there, as `Self::mark_row` marks a Final within it.
    pub(super) fn mark_late(&self, mark: &OwesMark) {
        self.set(mark, LATE);
    }

    /// Set `bit` of `mark`, its face counted, where it is not set already: whether it was not.
    fn set(&self, mark: &OwesMark, bit: usize) -> bool {
        let clear = mark.word.load(Ordering::Acquire) & bit == 0;
        if clear {
            self.marking(|| mark.note(bit));
        }
        clear
    }

    /// Take `bit` of `mark`, its face counted no more where it owes nothing else: whether it was
    /// set.
    fn unset(&self, mark: &OwesMark, bit: usize) -> bool {
        if mark.word.load(Ordering::Acquire) & bit == 0 {
            return false;
        }
        let was = mark.take(bit);
        if was & bit == 0 {
            return false;
        }
        self.unmarked(was, bit);
        true
    }

    /// Take the mark of the Finals left in the rows of `mark`'s face, by the sender of the
    /// place's answers with the place held, before it reads the rows: whether it was set. A Final
    /// left after the take marks the face again, and the sender marks it again for one it leaves
    /// (`Self::mark_row`).
    pub(super) fn take_row(&self, mark: &OwesMark) -> bool {
        self.unset(mark, ROW)
    }

    /// Take the mark of a Final left past its wait (`Self::mark_late`), as `Self::take_row` takes
    /// the other: whether it was set.
    pub(super) fn take_late(&self, mark: &OwesMark) -> bool {
        self.unset(mark, LATE)
    }

    /// Mark `mark`'s face as asked for its room by a program that goes on with an answer over it,
    /// counted as owing as the answers' bits are. A bit found set is left alone: every program that
    /// waits looks once it is taken. Whether this call set it.
    #[cfg(feature = "replay-cache")]
    pub(super) fn ask_room(&self, mark: &OwesMark) -> bool {
        self.set(mark, ROOM)
    }

    /// Take the ask for the room of `mark`'s face, by the sender of the place's answers with the
    /// place held: whether it was set.
    #[cfg(feature = "replay-cache")]
    pub(super) fn take_room(&self, mark: &OwesMark) -> bool {
        self.unset(mark, ROOM)
    }

    /// Mark `mark`'s face as one a put, or a column's get, waits for to come again, for a look alone
    /// where `at_once`, counted as the answers' bits are.
    #[cfg(wz_looks_again)]
    pub(super) fn ask_puts(&self, mark: &OwesMark, at_once: bool) {
        let bits = if at_once { PUTS | AT_ONCE } else { PUTS };
        self.marking(|| mark.note(bits));
    }

    /// Take the mark [`Self::ask_puts`] set: the face was looked at, or its link went. Whether it was
    /// set.
    #[cfg(wz_looks_again)]
    pub(super) fn take_puts(&self, mark: &OwesMark) -> bool {
        if !mark.word().puts_wait() {
            return false;
        }
        let was = mark.take(PUTS | AT_ONCE);
        if was & PUTS != 0 {
            self.unmarked(was, PUTS);
        }
        was & PUTS != 0
    }

    /// Whether any face is marked as owing: what a look for one asks first.
    pub(super) fn owing_any(&self) -> bool {
        self.owing.load(Ordering::Acquire) & FACES != 0
    }

    /// Whether a reply of the query `of` names is held: its Final, and a reply made after them,
    /// leave after it. Asked where the mark of its face holds replies ([`OwesMark::holds_replies`]).
    pub(super) fn holds_for(&self, of: &UnsentFinal) -> bool {
        let mut held = self.held.lock();
        held.replies_at(of.place())
            .is_some_and(|replies| replies.holds_for(of))
    }

    /// How many replies are held for place `at`.
    #[cfg(wz_replies_in_line)]
    pub(super) fn held_at(&self, at: usize) -> usize {
        let mut held = self.held.lock();
        held.replies_at(at).map_or(0, |replies| replies.held_at(at))
    }

    /// The query the oldest reply held for place `at` answers.
    pub(super) fn first_at(&self, at: usize) -> Option<UnsentFinal> {
        let mut held = self.held.lock();
        let (to, _, _) = held.replies_at(at)?.first_at(at)?;
        Some(*to)
    }

    /// Hand `send` the oldest reply held for place `at` where it still answers the query `of`
    /// names (`Self::first_at`), what its writer said of it and its bytes, and let go of it unless
    /// it found no room: what came of it, `None` where the oldest is another's. `mark`, the mark of
    /// the place's face, holds replies no more once the place's last leaves. Made under the place's
    /// send place, which every holder of a reply for it holds too; `send` takes no lock but the
    /// link's own.
    pub(super) fn send_first_at(
        &self,
        at: usize,
        mark: &OwesMark,
        of: &UnsentFinal,
        send: impl FnOnce(&WrittenReply, &[u8]) -> Sent,
    ) -> Option<Sent> {
        let mut held = self.held.lock();
        let replies = held.replies_at(at)?;
        let (to, written, bytes) = replies.first_at(at)?;
        if !to.same_query(of) {
            return None;
        }
        let sent = send(written, bytes);
        if sent != Sent::NoRoom {
            let last = !replies.let_go_first_at(at);
            self.let_go_one(at, mark, last);
        }
        Some(sent)
    }

    /// Count an answer the session had no place to hold outside the store, a refused Request's
    /// Final a link's row had no place for, as a reply the store refuses is ([`Self::unheld`]).
    pub(super) fn count_unheld(&self) {
        let mut held = self.held.lock();
        held.unheld = held.unheld.saturating_add(1);
    }

    /// Count an answer owed, a reply held here or a Final left in its query's row or in its
    /// face's, sent past its wait for room ([`Self::expired`]).
    pub(super) fn count_expired(&self) {
        let mut held = self.held.lock();
        held.expired = held.expired.saturating_add(1);
    }

    /// How many answers found no place: replies refused to their callbacks for want of a head
    /// or the bytes, and refused Requests' Finals a link's row had no place for.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn unheld(&self) -> u64 {
        self.held.lock().unheld
    }

    /// How many answers were sent past their wait, left to the session's expiry policy
    /// (`Self::count_expired`).
    #[cfg(all(test, feature = "std"))]
    pub(super) fn expired(&self) -> u64 {
        self.held.lock().expired
    }
}

/// The mark of a frame's rest, in every build whose links' writes each end in their call: most of those
/// owe no answer, and have none of `tests`.
#[cfg(all(test, feature = "std", not(wz_runtime_link_owes)))]
mod rest_mark {
    use super::*;

    /// The rest of a frame is a debt of the link alone: its bit stands alone, has the row served, and
    /// goes with the link. The CONTROL is a new mark. Turned red by `REST` laid over another bit, or left
    /// out of `SERVED` or `LINKS_OWN`.
    #[test]
    fn the_rest_of_a_frame_is_a_bit_of_its_own_and_its_links() {
        let mark = OwesMark::new();
        assert!(
            !mark.word().leaves_rest() && !mark.word().serves(),
            "CONTROL"
        );
        mark.tell_rest(true);
        assert_eq!(mark.word.load(Ordering::Relaxed), REST, "no other bit");
        let word = mark.word();
        assert!(word.leaves_rest() && word.serves() && !word.link_over());
        #[cfg(wz_owes_answers)]
        assert!(!word.owes() && !word.looked_for() && !word.leaves_one());
        #[cfg(feature = "listen")]
        assert!(!word.ahead() && !word.behind_older());
        mark.tell_rest(false);
        assert!(!mark.word().leaves_rest(), "written on");
        mark.ask_end();
        mark.tell_rest(true);
        assert_ne!(mark.word.load(Ordering::Relaxed), REST, "CONTROL");
        mark.ready_link();
        assert_eq!(mark.word.load(Ordering::Relaxed), 0, "gone with its link");
    }
}

#[cfg(all(test, feature = "std", wz_owes_answers))]
mod tests {
    use super::*;
    use wz_session_core::sample::QosLevel;
    use wz_session_core::stats::NetworkStatsClass;
    use wz_session_core::unsent_replies::{UNSENT_BYTES, UNSENT_ROWS};

    /// A store made in a box, as the engine's place makes it.
    fn store() -> alloc::boxed::Box<OwedAnswers> {
        store_over(0)
    }

    /// The stores of the places [`store`] is made over, where each has its own: of zero bytes, as an
    /// arena lends them, and standing for the rest of the test's process.
    #[cfg(wz_replies_by_link)]
    fn stores() -> LinkStores {
        const PLACES: usize = 5;
        let stores: alloc::boxed::Box<[MaybeUninit<PlaceStore>]> =
            (0..PLACES).map(|_| MaybeUninit::zeroed()).collect();
        LinkStores {
            first: core::ptr::NonNull::from(alloc::boxed::Box::leak(stores)).cast(),
            stores: PLACES,
            #[cfg(wz_rows_late)]
            late: None,
        }
    }

    /// Stores an open left waiting have their pages committed as a reply is first held in one, a chunk at a
    /// time and those before it with it, and none as one is only looked at. Where the memory has no page to
    /// give the reply finds no store, and the next one held asks again. Turned red by a look that reaches a
    /// store of no page, by a store lent before its pages are committed, or by one the refusal leaves
    /// counted as committed.
    #[cfg(all(wz_replies_by_link, wz_rows_late))]
    #[test]
    fn a_store_is_committed_as_a_reply_is_first_held_in_it() {
        use core::cell::RefCell;
        use core::ptr::NonNull;
        use wz_heap::late_commit::{LateBlock, LateRef, OpenCommit, SharedRef, CHUNK, PAGE};
        /// Where the first store starts in its page.
        const AT: usize = 64;
        const STORES: usize = 3 * CHUNK / STORE_BYTES + 2;
        std::thread_local! {
            static ASKED: RefCell<(bool, alloc::vec::Vec<usize>)> =
                const { RefCell::new((true, alloc::vec::Vec::new())) };
        }
        unsafe fn door(_: NonNull<u8>, bytes: usize) -> bool {
            ASKED.with_borrow_mut(|(answers, commits)| {
                if *answers {
                    commits.push(bytes);
                }
                *answers
            })
        }
        let asked = || ASKED.with_borrow_mut(|asked| core::mem::take(&mut asked.1));
        let answer = |answers| ASKED.with_borrow_mut(|asked| asked.0 = answers);

        let bytes = (AT + STORES * STORE_BYTES + PAGE).next_multiple_of(PAGE);
        let layout = core::alloc::Layout::from_size_align(bytes, PAGE).expect("a layout");
        // SAFETY: a layout of some bytes.
        let base = NonNull::new(unsafe { alloc::alloc::alloc_zeroed(layout) }).expect("a block");
        let account = LateBlock::new(door);
        // SAFETY: the block is this test's, on a page, and the account outlives the stores, both given
        // back or dropped at the test's end; the stores lie in it, zero.
        let late = unsafe {
            let mut walk = OpenCommit::new(base, 0, LateRef::new(NonNull::from(&account)));
            let late = walk.column_of_many(AT, STORE_BYTES, STORES, 0);
            assert!(walk.finish(bytes));
            late.expect("the door")
        };
        let mut stores = LinkStores {
            // SAFETY: as above, and the count of the stores outlives them.
            first: unsafe { base.add(AT) }.cast(),
            stores: STORES,
            // SAFETY: as above.
            late: Some(unsafe { SharedRef::new(NonNull::from(&late)) }),
        };
        let waiting = late.waiting();
        assert!(waiting > 2 * CHUNK, "CONTROL: the stores wait");
        assert_eq!(asked().len(), 2, "CONTROL: what lies beside them");

        let last = STORES - 1;
        assert!(stores.replies(last, false).is_none());
        answer(false);
        assert!(stores.replies(last, true).is_none() && stores.replies(last, false).is_none());
        answer(true);
        assert_eq!((asked().len(), late.waiting()), (0, waiting));

        // The first store past the page the open committed with what lies before them.
        let first = (PAGE - AT) / STORE_BYTES;
        assert!(stores.replies(first, false).is_none());
        assert!(stores.replies(first, true).is_some());
        let chunk = ((first + 1) * STORE_BYTES + AT - PAGE).max(CHUNK);
        let chunk = chunk.next_multiple_of(PAGE);
        assert_eq!(asked(), [chunk]);
        assert!(stores.replies(first, true).is_some() && stores.replies(first, false).is_some());
        assert_eq!((asked().len(), late.waiting()), (0, waiting - chunk));

        assert!(stores.replies(last, true).is_some());
        assert_eq!(
            (asked().as_slice(), late.waiting()),
            (&[waiting - chunk][..], 0)
        );
        assert!((0..STORES).all(|at| stores.replies(at, false).is_some()));
        assert_eq!(asked().len(), 0);
        // SAFETY: allocated with this layout, given back once.
        unsafe { alloc::alloc::dealloc(base.as_ptr(), layout) };
    }

    /// Every place has a store of its own, up to as many as the plan laid out. CONTROL: one past the last
    /// has none. Turned red by two places that share one.
    #[cfg(wz_replies_by_link)]
    #[test]
    fn every_place_has_a_store_of_its_own() {
        let mut stores = stores();
        let first = stores.first.as_ptr();
        for at in 0..5 {
            let own = core::ptr::from_mut(stores.replies(at, false).expect("a store"));
            assert_eq!(own, first.wrapping_add(at).cast::<UnsentReplies>());
        }
        assert!(stores.replies(5, true).is_none(), "CONTROL: past the last");
    }

    /// A put of `len` bytes, each `byte`, written into the room it is handed.
    #[cfg(wz_put_rings)]
    fn put(len: usize, byte: u8) -> impl FnOnce(PutRoom<'_, '_>) -> Option<WrittenPut> {
        move |room| {
            room.of(len)?.fill(byte);
            Some(WrittenPut {
                len,
                send: wz_session_core::session_actions::SendAs {
                    reliable: true,
                    express: false,
                    priority: wz_session_core::qos::Priority::Data,
                },
                qos: QosLevel::DEFAULT,
            })
        }
    }

    /// A put laid waits for the replies held before it, and for none held after, nor for one past its
    /// wait; and the mark says that puts are laid from the first until the last left, that end found under
    /// the place. Turned red by a put that leaves ahead of a reply made before it
    /// (`LaidPut::behind`), by one that waits for a later one, or by a mark that outlives the puts.
    #[cfg(wz_put_rings)]
    #[test]
    fn a_put_laid_leaves_between_the_replies_held_before_and_after_it() {
        let owed = store();
        let mark = OwesMark::new();
        let of = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(owed.first_laid(3, &mark, Priorities::NONE).is_none());
        assert!(owed.hold(of, &mark, reply(2, 0xa1)).is_ok());
        assert!(owed.lay(3, &mark, (1, 0), put(4, 0xb1)).is_some());
        assert!(owed.hold(of, &mark, reply(2, 0xa2)).is_ok());
        assert!(mark.holds_laid() && mark.owes() && owed.owing_any());
        let goes = || {
            let first = owed.first_laid(3, &mark, Priorities::NONE).expect("laid");
            owed.goes_before_replies(3, &mark, &first.put())
        };
        assert!(!goes(), "one held before it stands before it");
        owed.mark_late(&mark);
        assert!(goes(), "one past its wait holds nothing back");
        assert!(owed.take_late(&mark));
        assert_eq!(
            owed.send_first_at(3, &mark, &of, |_, _| Sent::Took),
            Some(Sent::Took)
        );
        assert!(goes(), "the one held after it does not");
        assert_eq!(
            owed.let_go_laid_at(3, &mark),
            (1, 4),
            "the put and its bytes"
        );
        assert!(!mark.holds_laid() && mark.holds_replies());
        assert_eq!(
            owed.send_first_at(3, &mark, &of, |_, _| Sent::Took),
            Some(Sent::Took)
        );
        assert!(!mark.owes() && !owed.owing_any());
        assert!(
            owed.lay(99, &mark, (1, 0), put(4, 0xb1)).is_none(),
            "no place"
        );
        assert!(!mark.holds_laid());
    }

    /// Once the close ended the laying of puts none is laid, nor is a face marked for one, and what a face
    /// owes is counted beside that end as before it. CONTROL: a put laid before it, which the end answers
    /// for. Turned red by an end the word's count of faces hides or moves.
    #[cfg(wz_lays_puts)]
    #[test]
    fn no_put_is_laid_once_the_close_ended_the_laying() {
        let owed = store();
        let mark = OwesMark::new();
        assert!(!store().end_lays(), "CONTROL: nothing owed");
        assert!(owed.lay(3, &mark, (1, 0), put(4, 0xb1)).is_some());
        assert!(!owed.lays_over() && !owed.laying(), "CONTROL");
        assert!(owed.end_lays(), "one lies laid");
        assert!(owed.lays_over() && !owed.laying() && owed.owing_any());
        assert!(owed.lay(3, &mark, (1, 0), put(4, 0xb2)).is_none());
        assert_eq!(owed.let_go_laid_at(3, &mark).0, 1);
        assert!(!mark.owes() && !owed.owing_any() && !owed.laying());
        let of = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        owed.keep_refused(&mark, of);
        assert!(owed.owing_any() && owed.lays_over());
        owed.pop_refused(&mark);
        assert!(!owed.owing_any() && owed.lays_over());
    }

    /// A store made as [`store`] makes one, in a place of the byte `fill`.
    fn store_over(fill: u8) -> alloc::boxed::Box<OwedAnswers> {
        let mut place = alloc::boxed::Box::<OwedAnswers>::new_uninit();
        // SAFETY: the box's place is valid for the bytes of a store.
        unsafe { place.as_mut_ptr().write_bytes(fill, 1) };
        // SAFETY: the box's place is valid and aligned for a store, holds nothing, and the store
        // stays in it.
        unsafe {
            OwedAnswers::init_at(
                core::ptr::NonNull::from(&mut *place).cast(),
                #[cfg(wz_replies_by_link)]
                stores(),
            );
            place.assume_init()
        }
    }

    /// A reply of `len` bytes, each `byte`, written into the place it is handed where it fits.
    fn reply(len: usize, byte: u8) -> impl FnOnce(&mut [u8]) -> Result<WrittenReply, ReplyError> {
        move |out| {
            out.get_mut(..len).ok_or(ReplyError::NoRoom)?.fill(byte);
            Ok(WrittenReply {
                len,
                qos: QosLevel::DEFAULT,
                class: NetworkStatsClass::unread(),
            })
        }
    }

    /// A store made in a place of other bytes holds nothing, hands its first writer bytes of its own, and
    /// the reply held reads back as it was written. Turned red by a row read before it is written,
    /// or by a hold that hands the writer bytes it never wrote.
    #[test]
    fn a_store_over_other_bytes_holds_nothing_and_reads_none_of_them() {
        let owed = store_over(0xa5);
        assert!(owed.first_at(3).is_none(), "CONTROL: no row is read");
        let three = OwesMark::new();
        let first = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        let held = owed.hold(first, &three, |out| {
            assert!(out.iter().all(|byte| *byte == 0), "written whole");
            reply(2, 0xa1)(out)
        });
        assert!(held.is_ok());
        let mut seen = None;
        let sent = owed.send_first_at(3, &three, &first, |written, bytes| {
            seen = Some(bytes.get(..written.len).map(<[u8]>::to_vec));
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert_eq!(seen, Some(Some(alloc::vec![0xa1, 0xa1])));
    }

    /// A place whose link takes nothing keeps no reply of another place out, where each place has a
    /// store of its own: two places each hold a reply of every byte of one, and each place's second is
    /// refused and counted. Where the places share the one store the second place's first is refused.
    /// CONTROL: a reply of a place past those the session has is refused. Turned red by a store two
    /// places share where each has its own (`LinkStores::of`).
    #[test]
    fn a_place_that_takes_nothing_refuses_no_reply_of_another() {
        let owed = store();
        let (three, four) = (OwesMark::new(), OwesMark::new());
        let to = |at| UnsentFinal::of(1, 7, at, QosLevel::DEFAULT);
        assert!(owed.hold(to(3), &three, reply(UNSENT_BYTES, 3)).is_ok());
        let other = owed.hold(to(4), &four, reply(UNSENT_BYTES, 4));
        assert_eq!(other.is_ok(), cfg!(wz_replies_by_link));
        assert_eq!(four.holds_replies(), cfg!(wz_replies_by_link));
        for (at, mark) in [(3, &three), (4, &four)] {
            let second = owed.hold(to(at), mark, reply(1, 9));
            assert_eq!(second, Err(ReplyError::NoRoom), "place {at} is full");
        }
        #[cfg(wz_replies_by_link)]
        {
            let past = OwesMark::new();
            let none = owed.hold(to(99), &past, reply(1, 9));
            assert_eq!(none, Err(ReplyError::NoRoom), "CONTROL: no such place");
            assert!(!past.owes() && owed.first_at(99).is_none());
        }
        for (at, mark) in [(3, &three), (4, &four)] {
            let mut first = None;
            let _ = owed.send_first_at(at, mark, &to(at), |_, bytes| {
                first = bytes.first().copied();
                Sent::Took
            });
            let held = at == 3 || cfg!(wz_replies_by_link);
            assert_eq!(first, held.then_some(at as u8), "place {at}'s own");
        }
        assert!(!owed.owing_any());
    }

    /// Replies held for a place leave in the order they were held, and the first that finds no
    /// room keeps itself and every reply after it; a place's replies leave apart from another's,
    /// and the mark of each place's face says it holds replies exactly while one is held there.
    /// The CONTROL is the store and the marks before anything is held, which owe nothing. Turned
    /// red by a send out of the order held, one that goes on past a refusal of room, a reply of one
    /// place read as another's, or a mark that outlives its place's last reply or is not set by
    /// its first (`hold`'s `fetch_or` or `send_first_at`'s `fetch_and` dropped).
    #[test]
    fn held_answers_leave_in_their_order_and_stop_at_the_first_with_no_room() {
        let owed = store();
        let (three, four) = (OwesMark::new(), OwesMark::new());
        assert!(!owed.owing_any() && !three.owes(), "CONTROL: nothing owed");
        let first = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        let other = UnsentFinal::of(1, 9, 4, QosLevel::DEFAULT);
        assert!(owed.hold(first, &three, reply(2, 0xa1)).is_ok());
        assert!(owed.hold(other, &four, reply(1, 0xb1)).is_ok());
        assert!(owed.hold(first, &three, reply(3, 0xa2)).is_ok());
        assert!(three.holds_replies() && four.holds_replies() && owed.owing_any());
        assert!(owed.holds_for(&first));
        let first_of_3 = owed.first_at(3).expect("place 3 owes");
        assert!(first_of_3.same_query(&first));
        let mut seen = None;
        let sent = owed.send_first_at(3, &three, &first, |written, bytes| {
            seen = Some((written.len, bytes.first().copied()));
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert_eq!(seen, Some((2, Some(0xa1))), "the first held leaves first");
        assert!(three.holds_replies(), "a reply of the place is still held");
        let sent = owed.send_first_at(3, &three, &first, |_, _| Sent::NoRoom);
        assert_eq!(sent, Some(Sent::NoRoom));
        assert!(owed.holds_for(&first), "the reply with no room stays");
        assert_eq!(
            owed.send_first_at(3, &three, &other, |_, _| Sent::Took),
            None,
            "the oldest of the place is another query's"
        );
        let sent = owed.send_first_at(3, &three, &first, |written, bytes| {
            seen = Some((written.len, bytes.first().copied()));
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert_eq!(seen, Some((3, Some(0xa2))));
        assert!(!owed.holds_for(&first));
        assert!(
            !three.owes() && four.holds_replies() && owed.owing_any(),
            "only the other place owes"
        );
        assert_eq!(
            owed.send_first_at(4, &four, &other, |_, _| Sent::Gone),
            Some(Sent::Gone)
        );
        assert!(
            !four.owes() && !owed.owing_any(),
            "a reply whose session is gone is let go of"
        );
        assert_eq!(owed.expired(), 0, "nothing was sent past its wait");
        owed.count_expired();
        assert_eq!(owed.expired(), 1, "counted");
    }

    /// Replies share the store's bytes in the order held: one let go of from the middle moves
    /// those after it down whole, and the bytes it took are held again; a reply past the bytes
    /// left is refused though a head is free. The CONTROL is a reply of every byte of
    /// the store, held alone. Turned red by bytes of a reply read from where another lay, by the
    /// bytes let go of not held again, or by a reply held past the bytes left.
    #[test]
    fn replies_share_the_bytes_of_one_and_move_down_when_one_leaves() {
        let owed = store();
        let (three, four) = (OwesMark::new(), OwesMark::new());
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(
            owed.hold(to, &three, reply(UNSENT_BYTES, 0x11)).is_ok(),
            "CONTROL"
        );
        assert!(
            owed.hold(to, &three, reply(1, 0x12)) == Err(ReplyError::NoRoom),
            "no byte left"
        );
        let owed = store();
        let three = OwesMark::new();
        let (first, other) = (to, UnsentFinal::of(1, 9, 4, QosLevel::DEFAULT));
        assert!(owed.hold(first, &three, reply(2, 0xa1)).is_ok());
        assert!(owed.hold(other, &four, reply(3, 0xb1)).is_ok());
        assert!(owed.hold(first, &three, reply(4, 0xa2)).is_ok());
        // The middle one shares the bytes only where the places share the store.
        let used = if cfg!(wz_replies_by_link) { 6 } else { 9 };
        assert!(
            owed.hold(first, &three, reply(UNSENT_BYTES - used + 1, 0xa3))
                == Err(ReplyError::NoRoom),
            "one byte past those left"
        );
        assert_eq!(
            owed.send_first_at(4, &four, &other, |_, _| Sent::Took),
            Some(Sent::Took),
            "the middle reply leaves"
        );
        let mut seen = alloc::vec::Vec::new();
        for _ in 0..2 {
            let sent = owed.send_first_at(3, &three, &first, |written, bytes| {
                seen.push((written.len, bytes.to_vec()));
                Sent::NoRoom
            });
            assert_eq!(sent, Some(Sent::NoRoom));
            let _ = owed.send_first_at(3, &three, &first, |_, _| Sent::Took);
        }
        assert_eq!(
            seen,
            [(2, alloc::vec![0xa1; 2]), (4, alloc::vec![0xa2; 4])],
            "each reply's own bytes, in the order held"
        );
        assert!(!owed.owing_any() && !three.owes() && !four.owes());
        assert!(
            owed.hold(first, &three, reply(UNSENT_BYTES, 0xa4)).is_ok(),
            "every byte let go of is held again"
        );
    }

    /// A reply past the heads or the bytes is refused for room and marks nothing; one its writer
    /// cannot write is refused as unwritable and marks nothing; neither is counted, as its maker may
    /// come back with it. Turned red by a hold that takes a head twice, a refusal the store counts, a
    /// mark set for a reply not held, or an unwritable reply told as one with no room.
    #[test]
    fn answers_past_the_store_are_refused() {
        let owed = store();
        let mark = OwesMark::new();
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        for index in 0..UNSENT_ROWS {
            assert!(owed.hold(to, &mark, reply(1, 0)).is_ok(), "place {index}");
        }
        assert!(
            owed.hold(to, &mark, reply(1, 0)) == Err(ReplyError::NoRoom),
            "every head taken"
        );
        let owed = store();
        let mark = OwesMark::new();
        assert!(
            owed.hold(to, &mark, reply(UNSENT_BYTES + 1, 0)) == Err(ReplyError::NoRoom),
            "past the bytes"
        );
        assert!(!mark.owes() && !owed.owing_any(), "nothing is held of it");
        assert_eq!(
            owed.hold(to, &mark, |_| Err(ReplyError::Unwritable)),
            Err(ReplyError::Unwritable)
        );
        assert!(
            !mark.owes() && !owed.owing_any(),
            "nor of an unwritable one"
        );
        assert_eq!(owed.unheld(), 0, "a reply is its maker's to count");
    }

    /// How many faces the store counts as owing.
    fn owing(owed: &OwedAnswers) -> usize {
        owed.owing.load(Ordering::SeqCst)
    }

    /// The faces marked as owing are counted once each, whether kept Finals, replies or both make
    /// the mark: a face is counted when its first debt is kept and let go of when its last goes.
    /// The CONTROL is the store before any mark, and a let go of a Final no mark keeps. Turned red
    /// by a count that does not follow the marks (`marking` or `unmarked` dropped), a face
    /// counted again for its second Final (`keep_refused` not taking its count back), or let go
    /// of while a Final is still kept (`pop_refused` clearing `FINAL` before the last).
    #[test]
    fn the_faces_marked_as_owing_are_counted_once_each() {
        let owed = store();
        let (one, two) = (OwesMark::new(), OwesMark::new());
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(!owed.owing_any(), "CONTROL: no face is marked");
        owed.pop_refused(&one);
        assert!(
            !one.owes() && owing(&owed) == 0,
            "CONTROL: a let go of nothing counts nothing"
        );
        owed.keep_refused(&one, to);
        owed.keep_refused(&two, to);
        assert!(one.owes() && two.owes());
        assert_eq!(owing(&owed), 2);
        owed.keep_refused(&one, to);
        assert_eq!(owing(&owed), 2, "a second Final of a face counts it once");
        owed.pop_refused(&one);
        assert!(one.owes(), "one Final is still kept");
        owed.pop_refused(&one);
        assert!(!one.owes());
        assert_eq!(owing(&owed), 1, "the other face is still marked");
        owed.pop_refused(&two);
        assert!(!owed.owing_any(), "every mark cleared");
        owed.keep_refused(&one, to);
        assert!(owed.hold(to, &one, reply(1, 0)).is_ok());
        assert_eq!(
            owing(&owed),
            1,
            "a face owing a Final and a reply is counted once"
        );
        owed.pop_refused(&one);
        assert!(
            one.holds_replies() && owing(&owed) == 1,
            "the face still owes its reply, counted once"
        );
        assert_eq!(
            owed.send_first_at(3, &one, &to, |_, _| Sent::Took),
            Some(Sent::Took)
        );
        assert!(!one.owes() && !owed.owing_any(), "the last bit cleared");
        assert_eq!(owed.unheld(), 0, "a mark counts no answer");
        owed.count_unheld();
        assert_eq!(owed.unheld(), 1);
    }

    /// The Err of a refused query is owed until it left, and once it did the Final before which it
    /// went is owed alone, first still, with the next one's Err owed as it was. Turned red by an
    /// Err told as left that is read as owed again, which a link with no room for the Final then
    /// sends twice, or by one that marks another's (`OwesMark::refusal_told`).
    #[test]
    fn an_err_that_left_leaves_its_final_owed_alone() {
        let owed = store();
        let mark = OwesMark::new();
        let of = |rid| UnsentFinal::of(1, rid, 3, QosLevel::DEFAULT);
        owed.keep_refused(&mark, of(1).refusal());
        owed.keep_refused(&mark, of(2).refusal());
        assert_eq!(mark.first_refused(), Some(of(1).refusal()));
        mark.refusal_told();
        assert_eq!(mark.first_refused(), Some(of(1)), "its Final alone");
        owed.pop_refused(&mark);
        assert_eq!(mark.first_refused(), Some(of(2).refusal()));
        owed.pop_refused(&mark);
        assert!(!mark.owes());
    }

    /// A face a put waits for is visited by the look and counted once for it, beside whatever it owes,
    /// and owes nothing for it: its Requests are dispatched and no answer's room is asked. Turned red
    /// by a put taken for an answer owed, by a mark a second take counts back again, or by one that
    /// goes with a Final of the face.
    #[cfg(wz_looks_again)]
    #[test]
    fn a_face_a_put_waits_for_is_looked_for_and_owes_nothing() {
        let owed = store();
        let mark = OwesMark::new();
        let stands = || {
            let word = mark.word();
            (
                word.puts_wait(),
                word.looked_for(),
                mark.owes(),
                owing(&owed),
            )
        };
        owed.take_puts(&mark);
        assert_eq!(stands(), (false, false, false, 0), "CONTROL: a new mark");
        owed.ask_puts(&mark, false);
        assert!(!mark.word().puts_at_once());
        owed.ask_puts(&mark, true);
        assert_eq!(stands(), (true, true, false, 1));
        assert!(mark.word().puts_at_once());
        owed.keep_refused(&mark, UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT));
        assert_eq!(stands(), (true, true, true, 1), "one face");
        owed.pop_refused(&mark);
        assert_eq!(stands(), (true, true, false, 1), "the put waits still");
        owed.take_puts(&mark);
        owed.take_puts(&mark);
        assert_eq!(stands(), (false, false, false, 0));
        assert!(!mark.word().puts_at_once(), "taken together");
    }

    /// A group's face whose answer waits for its turn owes nothing for it and is no face the look for room
    /// visits, whatever it owes beside it. Turned red by a `TURN` among `OWES`, `LOOKED` or `SERVED`, or
    /// by one that shares its bit.
    #[cfg(wz_replies_paced)]
    #[test]
    fn a_face_whose_answer_waits_its_turn_owes_nothing() {
        let owed = store();
        let mark = OwesMark::new();
        let stands = || {
            let word = mark.word();
            (
                word.waits_turn(),
                word.serves(),
                word.looked_for(),
                mark.owes(),
            )
        };
        assert_eq!(
            stands(),
            (false, false, false, false),
            "CONTROL: a new mark"
        );
        mark.wait_turn();
        assert_eq!(stands(), (true, false, false, false));
        assert_eq!(owing(&owed), 0, "no look is asked for");
        owed.ask_room(&mark);
        assert_eq!(stands(), (true, true, true, true), "beside an answer owed");
        mark.turn_came();
        assert_eq!(stands(), (false, true, true, true), "that alone");
        assert!(owed.take_room(&mark));
        assert_eq!(stands(), (false, false, false, false));
    }

    /// A face with a Final left past its wait is visited by the look and counted once for it, beside
    /// whatever it owes, and owes nothing for it: its Requests are dispatched and its read goes on.
    /// Turned red by a late Final taken for an answer owed, by one the look does not visit, which
    /// nothing then sends, or by a mark that goes with a Final owed within its wait.
    #[test]
    fn a_face_with_a_late_final_is_looked_for_and_owes_nothing() {
        let owed = store();
        let mark = OwesMark::new();
        let stands = || {
            let word = mark.word();
            (
                word.looked_for(),
                word.answers_left(),
                mark.owes(),
                owing(&owed),
            )
        };
        assert!(!owed.take_late(&mark), "CONTROL: nothing to take");
        assert_eq!(stands(), (false, false, false, 0), "CONTROL: a new mark");
        owed.mark_late(&mark);
        owed.mark_late(&mark);
        assert_eq!(stands(), (true, true, false, 1));
        owed.mark_row(&mark);
        assert_eq!(stands(), (true, true, true, 1), "one face");
        assert!(owed.take_row(&mark));
        assert_eq!(stands(), (true, true, false, 1), "the late one waits still");
        assert!(owed.take_late(&mark) && !owed.take_late(&mark), "once");
        assert_eq!(stands(), (false, false, false, 0));
    }

    /// The Finals a mark keeps leave in the order they were kept, across more than twice its slots
    /// so the head and the tail wrap. The CONTROL is a new mark, which keeps none. Turned red by a
    /// ring that hands its Finals out of order or loses one at the wrap (`RING_BITS` the slots and
    /// not twice them), or by a mark that keeps fewer than its slots.
    #[test]
    fn the_finals_a_mark_keeps_leave_in_the_order_they_were_kept() {
        let owed = store();
        let mark = OwesMark::new();
        let final_of = |rid| UnsentFinal::of(1, rid, 3, QosLevel::DEFAULT);
        assert_eq!(mark.first_refused(), None, "CONTROL: none kept");
        let mut next = 0;
        let mut out = 0;
        for round in 0..5 {
            let keep = 1 + round % REFUSED_FINALS;
            for _ in 0..keep {
                next += 1;
                owed.keep_refused(&mark, final_of(next));
            }
            for _ in 0..keep {
                out += 1;
                assert_eq!(
                    mark.first_refused().map(|of| of.rid()),
                    Some(out),
                    "round {round}: the Finals leave in the order kept"
                );
                owed.pop_refused(&mark);
            }
            assert_eq!(mark.first_refused(), None, "round {round}: all left");
            assert!(!mark.owes() && !owed.owing_any());
        }
        assert!(next > 2 * REFUSED_FINALS as u32, "the ring wrapped");
        assert_eq!(owed.unheld(), 0, "each had a slot");
    }

    /// A face owed changes of the declarations is no face owed answers: it is neither read as
    /// owing them nor counted, and the marks of its Finals and replies, set and cleared, leave its
    /// debt of the declarations as it was. The CONTROL is the debt set on a mark of nothing else.
    /// Turned red by `TOLD` in `OWES`, or by a Final's mark that drops the other debts' bits
    /// (`keep_refused` storing the word whole).
    #[cfg(not(wz_told_at_once))]
    #[test]
    fn a_debt_of_the_declarations_is_no_answer_owed_and_outlives_the_answers_marks() {
        let owed = store();
        let mark = OwesMark::new();
        assert!(
            mark.tell_told(true) && mark.owes_told(),
            "CONTROL: the debt is set"
        );
        assert!(!mark.owes() && !owed.owing_any(), "no answer is owed");
        owed.keep_refused(&mark, UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT));
        assert!(
            mark.word().holds_final() && mark.owes_told(),
            "a Final's mark keeps it"
        );
        owed.pop_refused(&mark);
        assert!(
            !mark.owes() && !owed.owing_any() && mark.owes_told(),
            "the Final's clear keeps it and counts the face no more"
        );
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(owed.hold(to, &mark, reply(1, 0)).is_ok());
        assert_eq!(
            owed.send_first_at(3, &mark, &to, |_, _| Sent::Took),
            Some(Sent::Took)
        );
        assert!(
            !mark.owes() && !owed.owing_any() && mark.owes_told(),
            "the replies' clear keeps it"
        );
    }

    /// A Final left in its query's row marks its face as owing answers, counted once whatever
    /// else it owes, and its mark is taken once: a mark made after the take stands, and the
    /// marks of the Finals kept in the mark clear none of it. The CONTROL is a new mark, which
    /// owes nothing. Turned red by `ROW` left out of `OWES` (the face not read as owing, and
    /// not counted), a take that clears a bit but `ROW` or counts the face off while it owes a
    /// Final, or `keep_refused` dropping the debts' bits.
    #[test]
    fn a_final_left_in_a_row_is_owed_counted_once_and_taken_once() {
        let owed = store();
        let mark = OwesMark::new();
        assert!(!mark.word().owes() && !owed.owing_any(), "CONTROL");
        assert!(!owed.take_row(&mark), "CONTROL: nothing to take");
        owed.mark_row(&mark);
        owed.mark_row(&mark);
        assert!(mark.owes() && mark.word().owes() && owed.owing_any());
        assert!(!mark.word().holds_final() && !mark.holds_replies());
        assert!(owed.take_row(&mark), "taken");
        assert!(!owed.take_row(&mark), "once");
        assert!(!mark.owes() && !owed.owing_any(), "the face counted once");
        owed.mark_row(&mark);
        owed.keep_refused(&mark, UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT));
        assert!(mark.word().holds_final() && mark.word().owes());
        assert!(owed.take_row(&mark));
        assert!(
            mark.word().holds_final() && owed.owing_any(),
            "the Final's mark stands past the row's take"
        );
        owed.mark_row(&mark);
        owed.pop_refused(&mark);
        assert!(
            mark.owes() && owed.owing_any(),
            "the row's mark stands past the Final's clear"
        );
        assert!(owed.take_row(&mark));
        assert!(!mark.owes() && !owed.owing_any(), "every mark cleared");
    }

    /// A reply held past its wait is no answer the rest waits for, but its face is looked for until it
    /// left, and a Final left in its row beside it is owed as any. The first reply held behind a Final
    /// past its wait is owed, and so is that Final again. The CONTROL is the reply within its wait.
    /// Turned red by `REPLIES` read as owing beside `LATE`, by a face let go of while it holds the reply,
    /// or by `LATE` left standing for a reply that had no wait.
    #[test]
    fn a_reply_held_past_its_wait_is_looked_for_and_holds_nothing_back() {
        let owed = store();
        let mark = OwesMark::new();
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(owed.hold(to, &mark, reply(1, 0)).is_ok());
        assert!(mark.owes() && mark.word().requests_wait(), "CONTROL");
        owed.mark_late(&mark);
        assert!(!mark.owes() && !mark.word().owes() && !mark.word().requests_wait());
        assert!(mark.holds_replies() && mark.word().looked_for() && owed.owing_any());
        assert!(owed.hold(to, &mark, reply(1, 1)).is_ok());
        assert!(!mark.owes(), "one more behind it has no wait of its own");
        owed.mark_row(&mark);
        assert!(mark.owes() && owed.take_row(&mark) && !mark.owes());
        let send = || owed.send_first_at(3, &mark, &to, |_, _| Sent::Took);
        assert_eq!((send(), send()), (Some(Sent::Took), Some(Sent::Took)));
        assert!(!mark.holds_replies() && owed.owing_any(), "the Final stays");
        assert!(owed.hold(to, &mark, reply(1, 2)).is_ok());
        assert!(mark.owes() && !mark.word().waits_late(), "its own wait");
        assert_eq!(send(), Some(Sent::Took));
        assert!(mark.owes() && owed.take_row(&mark), "the Final waits again");
        assert!(
            !owed.owing_any(),
            "every mark cleared, the face counted once"
        );
    }

    /// A Request the read keeps is no answer owed: its bit is neither read as owing nor counted,
    /// is kept by the marks of the answers, and is cleared only where the store holds none of the
    /// face's, asked after the clear. The CONTROL is a new mark. Turned red by `KEPT` in `OWES`,
    /// by `kept_none` clearing the bit with a Request still held, or by `keep_refused` dropping it.
    #[test]
    fn a_request_kept_is_no_answer_owed_and_is_cleared_once_none_is_held() {
        let owed = store();
        let mark = OwesMark::new();
        assert!(!mark.word().keeps_records(), "CONTROL");
        mark.keep_record();
        mark.keep_record();
        assert!(mark.word().keeps_records());
        assert!(!mark.owes() && !mark.word().owes() && !owed.owing_any());
        owed.keep_refused(&mark, UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT));
        owed.pop_refused(&mark);
        assert!(mark.word().keeps_records(), "the Final's marks keep it");
        assert!(
            mark.kept_none(|| true),
            "a Request kept since the clear is held"
        );
        assert!(mark.word().keeps_records(), "and its bit set again");
        assert!(!mark.kept_none(|| false));
        assert!(!mark.word().keeps_records(), "cleared with none held");
    }

    /// A Request left where its link holds it is no answer owed, moves none of the Finals kept beside
    /// it, is cleared by the read that takes it, and goes with the link that carried it. The CONTROL
    /// is a new mark. Turned red by `LEFT` laid over the places of the Finals, or left out of
    /// `LINKS_OWN`.
    #[test]
    fn a_request_left_in_its_link_is_a_bit_of_its_own_and_its_links() {
        let owed = store();
        let mark = OwesMark::new();
        assert!(!mark.word().leaves_one(), "CONTROL");
        mark.tell_left(true);
        assert!(mark.word().leaves_one());
        assert!(!mark.word().owes() && !mark.word().keeps_records());
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        owed.keep_refused(&mark, to);
        assert_eq!(mark.first_refused().map(|of| of.rid()), Some(to.rid()));
        owed.pop_refused(&mark);
        assert!(mark.word().leaves_one());
        mark.tell_left(false);
        assert!(!mark.word().leaves_one(), "taken by its read");
        mark.tell_left(true);
        mark.ready_link();
        assert!(!mark.word().leaves_one(), "gone with its link");
    }

    /// Input kept of a link is no answer owed, ends a step's read behind one unit, moves none of the Finals
    /// kept beside it, is served at a turn, and is cleared by the read that took it back and with the
    /// link. The CONTROL is a new mark. Turned red by `INPUT` laid over another bit, or left out of
    /// `SERVED`, `LINKS_OWN` or the bits a step reads one unit for.
    #[cfg(wz_reads_on)]
    #[test]
    fn input_kept_of_a_link_is_a_bit_of_its_own_and_its_links() {
        let owed = store();
        let mark = OwesMark::new();
        assert!(
            !mark.word().keeps_input() && !mark.word().reads_one(),
            "CONTROL"
        );
        assert!(mark.keep_input() && !mark.keep_input(), "told anew once");
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        owed.keep_refused(&mark, to);
        assert_eq!(mark.first_refused().map(|of| of.rid()), Some(to.rid()));
        owed.pop_refused(&mark);
        let word = mark.word();
        assert!(word.keeps_input() && word.reads_one() && word.serves());
        assert!(!word.owes() && !word.keeps_records() && !word.leaves_one());
        #[cfg(feature = "listen")]
        assert!(!word.ahead() && !word.behind_older());
        mark.took_input();
        assert!(!mark.word().keeps_input() && !mark.word().reads_one());
        mark.keep_input();
        mark.ready_link();
        assert!(!mark.word().keeps_input(), "gone with its link");
    }

    /// An answer left behind a get's call is no answer owed and no Request left, moves none of the Finals
    /// kept beside it, is taken once, by the one who has the link read on, and goes with the link. The
    /// CONTROL is a new mark. Turned red by `BEHIND` laid over another bit, or left out of `SERVED` or
    /// `LINKS_OWN`.
    #[cfg(wz_leaves_answers)]
    #[test]
    fn an_answer_left_behind_a_call_is_a_bit_of_its_own_and_its_links() {
        let owed = store();
        let mark = OwesMark::new();
        assert!(!mark.word().behind() && !mark.take_behind(), "CONTROL");
        mark.leave_answer();
        assert!(mark.word().behind() && mark.still_behind() && mark.word().serves());
        assert!(!mark.word().owes() && !mark.word().leaves_one() && !mark.word().requests_wait());
        assert!(!mark.word().looked_for() && !mark.word().link_over());
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        owed.keep_refused(&mark, to);
        assert_eq!(mark.first_refused().map(|of| of.rid()), Some(to.rid()));
        owed.pop_refused(&mark);
        assert!(mark.word().behind());
        assert!(mark.take_behind());
        assert!(!mark.take_behind() && !mark.still_behind(), "taken once");
        mark.leave_answer();
        mark.ready_link();
        assert!(!mark.word().behind(), "gone with its link");
    }

    /// The order of two links of one peer is no answer owed: each bit stands alone, has the row
    /// served, moves none of the Finals kept beside it, and goes with the link. The CONTROL is a new
    /// mark. Turned red by either bit laid over another, or left out of `SERVED` or `LINKS_OWN`.
    #[cfg(feature = "listen")]
    #[test]
    fn the_order_of_a_peers_links_is_two_bits_of_their_own_and_their_links() {
        let owed = store();
        let mark = OwesMark::new();
        assert!(
            !mark.word().behind_older() && !mark.word().ahead(),
            "CONTROL"
        );
        mark.wait_older();
        assert!(mark.word().behind_older() && !mark.word().ahead() && mark.word().serves());
        mark.go_ahead();
        assert!(!mark.word().owes() && !mark.word().link_over() && !mark.word().looked_for());
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        owed.keep_refused(&mark, to);
        assert_eq!(mark.first_refused().map(|of| of.rid()), Some(to.rid()));
        owed.pop_refused(&mark);
        mark.read_after_older();
        assert!(!mark.word().behind_older() && mark.word().ahead() && mark.word().serves());
        mark.ran_dry();
        assert!(!mark.word().ahead() && !mark.word().serves());
        mark.wait_older();
        mark.go_ahead();
        mark.ready_link();
        assert!(
            !mark.word().behind_older() && !mark.word().ahead(),
            "gone with its link"
        );
    }

    /// The end of the declarations a link owes has its Requests wait and is no answer owed: the
    /// face is not looked for, the Finals kept beside the bit stand, and it goes with the link. The
    /// CONTROL is a new mark. Turned red by `AMID` in `OWES`, laid over the places of the Finals,
    /// or left out of `LINKS_OWN` or of what a Request waits for.
    #[cfg(wz_holds_chains)]
    #[test]
    fn the_end_a_link_owes_has_its_requests_wait_and_is_no_answer_owed() {
        let owed = store();
        let mark = OwesMark::new();
        assert!(
            !mark.word().amid() && !mark.word().requests_wait(),
            "CONTROL"
        );
        mark.tell_amid(true);
        mark.tell_amid(true);
        assert!(mark.word().amid() && mark.word().requests_wait());
        assert!(!mark.word().owes() && !mark.word().serves() && !owed.owing_any());
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        owed.keep_refused(&mark, to);
        assert_eq!(mark.first_refused().map(|of| of.rid()), Some(to.rid()));
        owed.pop_refused(&mark);
        assert!(mark.word().amid(), "the Finals' marks keep it");
        mark.tell_amid(false);
        assert!(!mark.word().amid() && !mark.word().requests_wait());
        mark.tell_amid(true);
        mark.ready_link();
        assert!(!mark.word().amid(), "gone with its link");
    }

    /// A mark beside what clears it, every schedule of the two threads and every stale read the
    /// memory model allows them run by the model checker (docs/size/steps/turn-work.md, section
    /// 3). The work a mark tells is written and read with no order of its own, so whatever order
    /// there is comes of the mark. The rule is a kind's and no bit's own, so `KEPT` stands for the
    /// bit in each but the rows'.
    #[cfg(all(feature = "threads", feature = "model"))]
    mod searches {
        use super::super::{Debts, OwesMark, KEPT};
        use super::store;
        use crate::atomic::{AtomicU64, AtomicUsize, Ordering};
        use wz_host_sync::model::{check, scope};
        use wz_host_sync::{Mutex, Parker};
        use wz_session_core::due_word::{DueWord, NO_DUE};

        /// A second debt of a kind is made beside the turn that does the kind's: `tell` marks it
        /// once it is made, and `turn` clears the mark and answers how many debts it found made.
        /// Both were done by the turn, or the mark stands for the next one.
        fn a_debt_beside_its_doer_is_not_lost(
            tell: fn(&OwesMark),
            turn: fn(&OwesMark, &AtomicUsize) -> usize,
        ) {
            check(move || {
                let (mark, made) = (OwesMark::new(), AtomicUsize::new(1));
                mark.keep_record();
                let done = scope(|threads| {
                    threads.spawn(|| {
                        made.store(2, Ordering::Relaxed);
                        tell(&mark);
                    });
                    turn(&mark, &made)
                });
                assert!(
                    done == 2 || mark.word().keeps_records(),
                    "a debt neither done nor marked"
                );
            });
        }

        /// Two threads that each lay a put beside the close's end of it: a put answered as laid is one the
        /// close finds in its look once none is being laid, and no other is, in every order of the three.
        /// CONTROL: an order in which the close came first, and one in which it did not. Turned red by an
        /// end that waits for no put being laid (`OwedAnswers::laying`), or by a put laid past it
        /// (`OwedAnswers::begin_lay`).
        #[cfg(wz_lays_puts)]
        #[test]
        fn a_put_laid_beside_the_closes_end_of_it_is_one_the_close_finds() {
            use std::sync::Arc;
            let came_to = Arc::new([const { core::sync::atomic::AtomicUsize::new(0) }; 3]);
            let seen = Arc::clone(&came_to);
            check(move || {
                let (owed, marks) = (store(), [OwesMark::new(), OwesMark::new()]);
                let lays = |at: usize| {
                    owed.lay(at, &marks[at], (1, 0), super::put(1, 0xb1))
                        .is_some()
                };
                let (found, laid) = scope(|threads| {
                    let other = threads.spawn(|| lays(0));
                    let one = threads.spawn(|| lays(1));
                    let _ = owed.end_lays();
                    while owed.laying() {
                        Parker::new().park_timeout_ns(1);
                    }
                    let found = [0, 1].map(|at| owed.let_go_laid_at(at, &marks[at]).0);
                    (found, [other.join(), one.join()])
                });
                assert_eq!(
                    found,
                    laid.map(u32::from),
                    "found by the close, answered as laid"
                );
                let laid = laid.iter().filter(|laid| **laid).count();
                came_to[laid].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            });
            let seen = seen
                .each_ref()
                .map(|runs| runs.load(core::sync::atomic::Ordering::Relaxed));
            assert!(seen.iter().all(|runs| *runs > 0), "CONTROL: {seen:?}");
        }

        /// The doer's order: the mark is cleared, then the work is read.
        fn clears_then_reads(mark: &OwesMark, made: &AtomicUsize) -> usize {
            let mut done = 0;
            mark.kept_none(|| {
                done = made.load(Ordering::Relaxed);
                false
            });
            done
        }

        /// A request to end the link, made on another thread beside the read's clear of a debt of
        /// another kind: `ask` makes it, and both bits are as their own writers left them.
        fn an_ask_beside_a_clear_is_not_lost(ask: fn(&OwesMark)) {
            check(move || {
                let mark = OwesMark::new();
                mark.keep_record();
                scope(|threads| {
                    threads.spawn(|| ask(&mark));
                    mark.kept_none(|| false);
                });
                let debts = mark.word();
                assert!(debts.end_asked(), "a request to end the link was lost");
                assert!(!debts.keeps_records(), "a debt done came back");
            });
        }

        /// A link asked to end while the read clears another bit of its face's word is asked to
        /// end after it, in every order of the two.
        #[test]
        fn a_link_asked_to_end_beside_a_clear_of_another_debt_stays_asked() {
            an_ask_beside_a_clear_is_not_lost(OwesMark::ask_end);
        }

        /// CONTROL of the test above: a request made by a load and a store of the word writes back
        /// the debt the read cleared in between.
        #[test]
        #[should_panic(expected = "a debt done came back")]
        fn a_request_written_by_a_load_and_a_store_brings_a_done_debt_back() {
            an_ask_beside_a_clear_is_not_lost(|mark| {
                let was = mark.word.load(Ordering::Acquire);
                mark.word
                    .store(was | super::super::ASKED, Ordering::Release);
            });
        }

        /// A debt marked beside the turn that clears its mark is done by that turn or stands
        /// marked for the next, a mark found set among the orders searched.
        #[test]
        fn a_debt_marked_beside_its_doer_is_done_by_it_or_the_next_turn() {
            a_debt_beside_its_doer_is_not_lost(OwesMark::keep_record, clears_then_reads);
        }

        /// CONTROL of the test above: a doer that reads the work and then clears the mark clears
        /// it of a debt made in between.
        #[test]
        #[should_panic(expected = "a debt neither done nor marked")]
        fn a_doer_that_reads_before_it_clears_loses_a_debt() {
            a_debt_beside_its_doer_is_not_lost(OwesMark::keep_record, |mark, made| {
                let done = made.load(Ordering::Relaxed);
                mark.kept_none(|| false);
                done
            });
        }

        /// CONTROL of the same test: a maker that leaves a mark it finds set alone may have read
        /// it from before the doer's clear, whose read of the work then missed the debt.
        #[test]
        #[should_panic(expected = "a debt neither done nor marked")]
        fn a_maker_that_leaves_a_set_mark_alone_loses_its_debt() {
            a_debt_beside_its_doer_is_not_lost(
                |mark| {
                    if !mark.word().keeps_records() {
                        mark.keep_record();
                    }
                },
                clears_then_reads,
            );
        }

        /// A second Final is left in its query's row beside the sender that takes the row's mark
        /// and then reads the rows, written and read under one lock where `locked`. Both were
        /// sent, or the mark stands; and the face is counted as owing exactly while it does.
        fn a_final_left_beside_its_sender_is_not_lost(locked: bool) {
            check(move || {
                let (owed, mark) = (store(), OwesMark::new());
                let (rows, left) = (Mutex::new(()), AtomicUsize::new(1));
                owed.mark_row(&mark);
                let sent = scope(|threads| {
                    threads.spawn(|| {
                        let held = locked.then(|| rows.lock());
                        left.store(2, Ordering::Relaxed);
                        drop(held);
                        owed.mark_row(&mark);
                    });
                    if !owed.take_row(&mark) {
                        return 0;
                    }
                    let _held = locked.then(|| rows.lock());
                    left.load(Ordering::Relaxed)
                });
                assert!(sent == 2 || mark.owes(), "a Final neither sent nor marked");
                assert_eq!(mark.owes(), owed.owing_any(), "counted as its mark says");
            });
        }

        /// A maker of the row's mark may leave a mark it finds set alone, for the lock the rows
        /// are written and read under (`OwedAnswers::mark_row`).
        #[test]
        fn a_final_left_under_the_rows_lock_is_sent_or_marked() {
            a_final_left_beside_its_sender_is_not_lost(true);
        }

        /// CONTROL of the test above: with no lock over the rows the same maker loses its Final.
        #[test]
        #[should_panic(expected = "a Final neither sent nor marked")]
        fn a_final_left_under_no_lock_is_lost() {
            a_final_left_beside_its_sender_is_not_lost(false);
        }

        /// A debt is made beside a turn that reads the marks a last time and, finding none, sleeps:
        /// `make` marks it and wakes the read, and `door` is asked as the sleep ends, handed what
        /// the turn read.
        fn a_debt_beside_a_turn_is_found_at_the_door(
            make: fn(&OwesMark, &Parker),
            door: fn(&OwesMark, Debts) -> bool,
        ) {
            check(move || {
                let (mark, wake) = (OwesMark::new(), Parker::new());
                let found = scope(|threads| {
                    threads.spawn(|| make(&mark, &wake));
                    let turn = mark.word();
                    if turn.keeps_records() {
                        return true;
                    }
                    wake.park();
                    door(&mark, turn)
                });
                assert!(found, "a debt the door did not find");
            });
        }

        /// A debt made past a turn's last reading of the marks is found at the next door, which
        /// reads them again.
        #[test]
        fn a_debt_made_beside_a_turn_is_found_by_it_or_the_next_door() {
            a_debt_beside_a_turn_is_found_at_the_door(
                |mark, wake| {
                    mark.keep_record();
                    wake.unpark();
                },
                |mark, _| mark.word().keeps_records(),
            );
        }

        /// CONTROL of the test above: a door that keeps what the turn read misses the debt.
        #[test]
        #[should_panic(expected = "a debt the door did not find")]
        fn a_door_that_keeps_the_turns_reading_misses_a_debt() {
            a_debt_beside_a_turn_is_found_at_the_door(
                |mark, wake| {
                    mark.keep_record();
                    wake.unpark();
                },
                |_, turn| turn.keeps_records(),
            );
        }

        /// CONTROL of the same test: a maker that wakes the read before it marks the debt has the
        /// door read the marks too early.
        #[test]
        #[should_panic(expected = "a debt the door did not find")]
        fn a_wake_before_the_mark_has_the_door_miss_a_debt() {
            a_debt_beside_a_turn_is_found_at_the_door(
                |mark, wake| {
                    wake.unpark();
                    mark.keep_record();
                },
                |mark, _| mark.word().keeps_records(),
            );
        }

        /// A request is raised on a link by `raise` beside its read's reading of the deadlines,
        /// which answers now where it finds the request. The due is at hand after both.
        fn a_request_beside_a_reading_of_the_due_is_not_lost(
            raise: fn(&AtomicUsize, &DueWord<AtomicU64>),
        ) {
            const NOW: u64 = 5;
            check(move || {
                let (asked, due) = (AtomicUsize::new(0), DueWord::<AtomicU64>::of(None));
                scope(|threads| {
                    threads.spawn(|| raise(&asked, &due));
                    due.begin_read();
                    let stands = asked.load(Ordering::Relaxed) == 1;
                    due.hold(if stands { NOW } else { NO_DUE });
                });
                assert!(due.wait_due_ms() <= NOW, "a request no turn is due for");
            });
        }

        /// A request raised beside a reading of the due is read by it or leaves the due to be read
        /// anew.
        #[test]
        fn a_request_raised_beside_a_reading_of_the_due_is_due() {
            a_request_beside_a_reading_of_the_due_is_not_lost(|asked, due| {
                asked.store(1, Ordering::Relaxed);
                due.rearm();
            });
        }

        /// CONTROL of the test above: a raise that re-arms the due before it writes the request
        /// has the reading take the re-arm and miss the request.
        #[test]
        #[should_panic(expected = "a request no turn is due for")]
        fn a_raise_that_rearms_first_loses_its_request() {
            a_request_beside_a_reading_of_the_due_is_not_lost(|asked, due| {
                due.rearm();
                asked.store(1, Ordering::Relaxed);
            });
        }

        /// The read marks a row its router holds, beside the router's turn that lets the row go
        /// and clears the mark it finds, as `Session::gate_face` and `Session::carry_router` do:
        /// the read asks what the router holds again after its mark where `asks_again`. The row let
        /// go is marked no more.
        fn a_row_let_go_beside_its_mark_is_read_again(asks_again: bool) {
            check(move || {
                let (mark, holds) = (OwesMark::new(), Mutex::new(true));
                scope(|threads| {
                    threads.spawn(|| {
                        *holds.lock() = false;
                        if mark.word().keeps_records() {
                            mark.take(KEPT);
                        }
                    });
                    if !*holds.lock() {
                        return;
                    }
                    mark.note(KEPT);
                    if asks_again && !*holds.lock() {
                        mark.take(KEPT);
                    }
                });
                assert!(!mark.word().keeps_records(), "a row let go and not read");
            });
        }

        /// A state whose end may come before its mark is written is asked for again after the mark.
        #[test]
        fn a_row_marked_beside_its_letting_go_is_read_again() {
            a_row_let_go_beside_its_mark_is_read_again(true);
        }

        /// CONTROL of the test above: a mark written past the state's end stands for good.
        #[test]
        #[should_panic(expected = "a row let go and not read")]
        fn a_mark_past_its_states_end_stands_for_good() {
            a_row_let_go_beside_its_mark_is_read_again(false);
        }
    }
}

#[cfg(all(test, not(wz_told_at_once)))]
mod told_tests {
    use super::OwesMark;

    /// A debt of the declarations wakes the face's read once, as its bit is set anew: noted again
    /// while set it wakes nothing, and noted right after a clear (the read's take of the word) it
    /// wakes the read again, so no debt made past a take waits unseen. The CONTROL is a new mark,
    /// which owes nothing. Turned red by `tell_told` answering a set bit as new (a wake each
    /// note), or a set after a clear as old (a debt left with no read due).
    #[test]
    fn a_debt_of_the_declarations_wakes_the_read_once_and_again_after_a_take() {
        let mark = OwesMark::new();
        assert!(!mark.owes_told(), "CONTROL: a new mark owes nothing");
        assert!(mark.tell_told(true), "a first debt wakes the read");
        assert!(!mark.tell_told(true), "a debt noted again wakes nothing");
        assert!(mark.owes_told());
        assert!(!mark.tell_told(false), "a clear wakes nothing");
        assert!(!mark.owes_told(), "cleared");
        assert!(!mark.tell_told(false), "a clear of nothing writes nothing");
        assert!(
            mark.tell_told(true),
            "a debt noted past the take wakes the read again"
        );
        assert!(mark.owes_told());
    }
}

#[cfg(all(test, any(feature = "replay-cache", wz_asks_again, wz_beats_wait)))]
mod marks_tests {
    use super::{Marks, Ordering};

    /// Each mark stands and goes with the others left as they are, and all are told at once. Turned
    /// red by a mark written over its neighbour (`Marks::set`), by which a put passes over what
    /// another waits for.
    #[test]
    fn a_mark_stands_and_goes_with_its_neighbour_left() {
        let marks = Marks::none();
        let read = || [1, 2].map(|mark| marks.any(mark, Ordering::Acquire));
        assert_eq!(read(), [false, false], "CONTROL: none stands");
        marks.set(1, true);
        marks.set(2, true);
        assert_eq!(read(), [true, true]);
        marks.set(1, false);
        assert_eq!(read(), [false, true], "its neighbour stands");
        marks.tell(1);
        assert_eq!(read(), [true, false], "told at once");
    }
}

#[cfg(test)]
mod link_end_tests {
    use super::OwesMark;

    /// A link's end and the request for it are told apart in the face's word, are over either way,
    /// and go together as the next link is placed, every debt of the face left as it was. Turned
    /// red by an end read off the wrong bit, or by a link readied with a write of the whole word
    /// (`OwesMark::ready_link`).
    #[test]
    fn a_link_ended_or_asked_to_end_is_over_until_the_next_is_readied() {
        let mark = OwesMark::new();
        assert!(!mark.word().link_over(), "a new row's link is not over");
        mark.end_link();
        let ended = mark.word();
        assert!(ended.link_over() && ended.link_ended());
        assert!(!ended.end_asked(), "a step ended it, nobody asked");
        mark.ready_link();
        assert!(!mark.word().link_over(), "the next link is not over");
        mark.ask_end();
        let asked = mark.word();
        assert!(asked.link_over() && asked.end_asked());
        assert!(!asked.link_ended(), "asked, and no step ended it yet");
        mark.end_link();
        #[cfg(wz_owes_answers)]
        mark.keep_record();
        #[cfg(not(wz_told_at_once))]
        let _ = mark.tell_told(true);
        mark.ready_link();
        let ready = mark.word();
        assert!(!ready.link_over(), "both go as the next link is placed");
        #[cfg(wz_owes_answers)]
        assert!(ready.keeps_records(), "a debt outlives the link's end");
        #[cfg(not(wz_told_at_once))]
        assert!(ready.told(), "a debt outlives the link's end");
    }

    /// A face that goes on over the links that joined it stands ended no more, and is still asked
    /// to end where it was. Turned red by one that forgets the request (`OwesMark::outlive_link`).
    #[cfg(wz_face_joins)]
    #[test]
    fn a_face_that_outlives_its_link_stays_asked_to_end() {
        let mark = OwesMark::new();
        mark.end_link();
        mark.ask_end();
        mark.outlive_link();
        let debts = mark.word();
        assert!(!debts.link_ended());
        assert!(debts.end_asked());
    }

    /// A turn is told by one test of the word that it has something to serve: each debt of the face
    /// says so by itself, and the end of its link, which is a look's to serve, does not. Turned red
    /// by a debt left out of `SERVED`, which its turn would pass over.
    #[test]
    fn a_turn_serves_each_debt_and_no_end_of_the_link() {
        let mark = OwesMark::new();
        assert!(!mark.word().serves(), "a new row owes nothing");
        mark.end_link();
        mark.ask_end();
        assert!(!mark.word().serves(), "an end is a look's to serve");
        #[cfg(wz_owes_answers)]
        {
            mark.keep_record();
            assert!(mark.word().serves(), "a Request kept");
            assert!(!mark.kept_none(|| false));
            assert!(!mark.word().serves());
            mark.begin_wait();
            assert!(mark.word().serves() && mark.word().waits_room());
            mark.ready_link();
            assert!(mark.word().waits_room(), "a wait ends at a turn's asking");
            mark.end_wait();
            assert!(!mark.word().serves());
        }
        #[cfg(not(wz_told_at_once))]
        {
            let _ = mark.tell_told(true);
            assert!(mark.word().serves(), "changes of the declarations");
            let _ = mark.tell_told(false);
            assert!(!mark.word().serves());
        }
        #[cfg(feature = "interest-answer")]
        {
            mark.tell_answer(true);
            assert!(mark.word().serves(), "the rest of an Interest's answer");
            mark.tell_answer(false);
            assert!(!mark.word().serves());
        }
        #[cfg(wz_close_waits_place)]
        {
            mark.keep_out();
            assert!(mark.word().serves() && mark.word().kept_out());
            mark.let_in();
            assert!(!mark.word().serves(), "a write kept out, asked for again");
            mark.keep_out();
            mark.ready_link();
            assert!(!mark.word().kept_out(), "it goes with its link");
        }
    }

    /// The answer a read owes goes with its link, as the records that keep it do: the next link
    /// placed owes none, and a face that goes on over the links that joined it owes none either.
    /// Told twice the same, the word stands. Turned red by an answer's bit left standing past its
    /// link (`LINKS_OWN`), whose turn would go on with an answer nobody asked.
    #[cfg(feature = "interest-answer")]
    #[test]
    fn an_answer_owed_goes_with_its_link() {
        let mark = OwesMark::new();
        mark.tell_answer(true);
        mark.tell_answer(true);
        assert!(mark.word().answer_owed());
        mark.ready_link();
        assert!(!mark.word().answer_owed(), "the next link's read owes none");
        #[cfg(wz_face_joins)]
        {
            mark.tell_answer(true);
            mark.outlive_link();
            assert!(!mark.word().answer_owed(), "nor one that went on over it");
        }
    }
}
