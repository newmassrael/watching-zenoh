// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's reader owes a link it found no room on (docs/design/reader-stops-for-room.md):
//! each reply a callback made there, held whole as the network message the link is handed. A
//! reader waits for no room, so what it cannot write now is held here, the Requests that link
//! sends meanwhile are kept undispatched (`parked`), and the link is waited on for its room as
//! well as its input until all of it left (`Session::send_answers_owed`). The Finals of the
//! Requests refused wait in their face's send place (`direct::RowSend`), a few a face. Whether a face owes either is its own mark ([`OwesMark`]), the one owner of that fact:
//! the store names no place it holds for beyond its replies' heads, a look for the faces that owe
//! walks the marks, and the store counts the marked faces, so that look costs nothing while none
//! is.
//!
//! The store is fixed when the session opens: the bytes of one reply of the largest the session
//! sends (a payload of `MAX_REPLY_PAYLOAD_BYTES` and its head), shared by at most
//! `MAX_PENDING_REPLIES` replies held one after another, and none where no reply may be held. A
//! link that owes dispatches no Request
//! until it owes none, so the store holds what is left of one callback's replies, so one reply of any size the session allows is always held where
//! nothing else is, and smaller ones share the same bytes. A reply past it is refused to its
//! callback and counted ([`OwedAnswers::unheld`]), as is a refused Request's Final a link's row
//! had no place for.

use crate::atomic::{AtomicUsize, Ordering};
#[cfg(wz_owes_answers)]
use core::mem::MaybeUninit;
#[cfg(wz_owes_answers)]
use core::ptr::addr_of_mut;

#[cfg(wz_owes_answers)]
use wz_session_core::caps;
#[cfg(wz_owes_answers)]
use wz_session_core::query_plane::UnsentFinal;
#[cfg(wz_owes_answers)]
use wz_session_core::session_actions::WrittenReply;

/// The bytes every reply held shares, storage only the build can size, so its length reads the
/// build's bounds: the most one held reply takes as its link is handed it, a payload of
/// `MAX_REPLY_PAYLOAD_BYTES` and the head beside it, its key, its encoding's schema, and the rest
/// of the message's fields and their extensions' headers.
#[cfg(wz_owes_answers)]
type HeldBytes = [u8; {
    // The bounds named in the length's own block, where a reader of limits sees them size the
    // array and nothing else.
    let pending = caps::MAX_PENDING_REPLIES;
    let payload = caps::MAX_REPLY_PAYLOAD_BYTES;
    let head = caps::MAX_KEYEXPR_BYTES + caps::MAX_ENCODING_SCHEMA_BYTES + 128;
    held_bytes(pending, payload + head)
}];

/// The bytes the replies held share where `pending` replies may be held at once, each at most
/// `one_reply` bytes: one reply's, none where none may be held.
#[cfg(wz_owes_answers)]
const fn held_bytes(pending: usize, one_reply: usize) -> usize {
    if pending == 0 {
        0
    } else {
        one_reply
    }
}

/// What one held reply is beside its bytes: where it goes, and what its writer said of it, its
/// length among it.
#[cfg(wz_owes_answers)]
#[derive(Clone, Copy)]
struct HeldHead {
    to: UnsentFinal,
    written: WrittenReply,
}

/// What a send of one owed answer came to.
#[cfg(wz_owes_answers)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sent {
    /// The link took it.
    Took,
    /// The link had no room: it, and every answer of its place after it, stays.
    NoRoom,
    /// Its place holds another session than the one its query came on: it is let go of.
    Gone,
}

/// The answers held, behind their lock. The replies are held in the order they came, the first
/// `count` heads naming them and their bytes laid end to end in that order from the start of
/// `bytes`, `used` of it; a reply let go of moves those after it down, so the free bytes are
/// always the tail.
#[cfg(wz_owes_answers)]
struct Held {
    heads: [Option<HeldHead>; caps::MAX_PENDING_REPLIES],
    count: usize,
    /// Written whole the first time a reply is held (`Self::bytes_mut`), never at the open: most
    /// sessions hold no reply, and an open that wrote the store's bytes paid for every one.
    bytes: MaybeUninit<HeldBytes>,
    /// Whether `bytes` was written.
    made: bool,
    used: usize,
    unheld: u64,
    expired: u64,
}

#[cfg(wz_owes_answers)]
impl Held {
    /// The heads of the replies held, in the order they came.
    fn held(&self) -> impl Iterator<Item = &HeldHead> {
        self.heads.iter().take(self.count).flatten()
    }

    /// The bytes the replies held lie in: none before the first is held.
    fn bytes(&self) -> &[u8] {
        if !self.made {
            return &[];
        }
        // SAFETY: `made` is set once the bytes were written whole (`Self::bytes_mut`).
        unsafe { self.bytes.assume_init_ref() }
    }

    /// The bytes the replies held lie in, to write: written whole the first time.
    fn bytes_mut(&mut self) -> &mut [u8] {
        if !self.made {
            // SAFETY: the place is the field's own, valid for a write of its whole array.
            unsafe { self.bytes.as_mut_ptr().write_bytes(0, 1) };
            self.made = true;
        }
        // SAFETY: written whole above or before.
        unsafe { self.bytes.assume_init_mut() }
    }

    /// The index of the oldest reply held for place `at`, and where its bytes start.
    fn oldest_at(&self, at: usize) -> Option<(usize, usize)> {
        let mut start = 0usize;
        for (index, head) in self.held().enumerate() {
            if head.to.place() == at {
                return Some((index, start));
            }
            start = start.saturating_add(head.written.len);
        }
        None
    }

    /// Let go of the reply `index` names, whose bytes start at `start`: those after it move down
    /// over it, so the replies keep their order and the free bytes stay the tail.
    fn release(&mut self, index: usize, start: usize) {
        let Some(len) = self
            .heads
            .get(index)
            .copied()
            .flatten()
            .map(|head| head.written.len)
        else {
            return;
        };
        let end = start.saturating_add(len).min(self.used);
        let used = self.used;
        self.bytes_mut().copy_within(end..used, start);
        self.used = self.used.saturating_sub(end.saturating_sub(start));
        self.heads
            .copy_within(index.saturating_add(1)..self.count, index);
        self.count = self.count.saturating_sub(1);
        if let Some(last) = self.heads.get_mut(self.count) {
            *last = None;
        }
    }
}

/// What a face owes, one word read with no lock by what looks for the faces that owe (the read's
/// own stop and its turn, the senders' walk of the places): the one owner of each fact it holds,
/// so neither the store nor the session keeps a place of its own to find them by. The low bit
/// (`FINAL`) marks the Final of a refused Request its send place keeps (`direct::RowSend`), set
/// and cleared under that place; the next (`REPLIES`) marks replies the store holds for the
/// face, set and cleared under the store's lock; the third (`TOLD`) marks changes of the
/// declarations its link had no room for, set and cleared by their one writer
/// (`Session::note_owing`). The bits above them count the Finals marked, so a clear made with what
/// was seen before the place was held (`Self::clear_final`) never clears a mark made after it,
/// whose Final lies in another link's parts.
pub(super) struct OwesMark(AtomicUsize);

/// The bit of a face's mark set while its send place keeps a refused Request's Final.
#[cfg(wz_owes_answers)]
const FINAL: usize = 1;
/// The bit of a face's mark set while the store holds a reply for the face.
#[cfg(wz_owes_answers)]
const REPLIES: usize = 2;
/// The bit of a face's mark set while the face is owed changes of the declarations. Apart from
/// `OWES`: a debt of the declarations keeps no Request of the face's link undispatched.
#[cfg(not(wz_told_at_once))]
const TOLD: usize = 4;
/// Every bit that says the face owes answers.
#[cfg(wz_owes_answers)]
const OWES: usize = FINAL | REPLIES;
/// Where the count of the Finals marked starts: past every bit of a debt.
#[cfg(wz_owes_answers)]
const COUNT_SHIFT: u32 = 3;
/// The bits of the debts, below the count.
#[cfg(wz_owes_answers)]
const DEBTS: usize = (1 << COUNT_SHIFT) - 1;

impl OwesMark {
    /// Nothing owed.
    pub(super) const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    /// Whether the face owes answers: a Final its place keeps, one its last link's parts took
    /// with them, which the next holder of the place settles, or a reply the store holds.
    #[cfg(wz_owes_answers)]
    pub(super) fn owes(&self) -> bool {
        self.0.load(Ordering::Acquire) & OWES != 0
    }

    /// Whether the face's send place keeps a refused Request's Final it has not sent: what stops
    /// the read of a link until it is sent (`Session::reads_stop_for_room`).
    #[cfg(wz_owes_answers)]
    pub(super) fn holds_final(&self) -> bool {
        self.0.load(Ordering::Acquire) & FINAL != 0
    }

    /// Whether the store holds a reply for the face: what a send to it asks before it looks in
    /// the store.
    #[cfg(wz_owes_answers)]
    pub(super) fn holds_replies(&self) -> bool {
        self.0.load(Ordering::Acquire) & REPLIES != 0
    }

    /// Whether the face is owed changes of the declarations its link had no room for.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn owes_told(&self) -> bool {
        self.0.load(Ordering::Acquire) & TOLD != 0
    }

    /// Say whether the face is owed changes of the declarations, by their one writer after the
    /// tables were written (`Session::note_owing`): whether this set the bit anew, the one change
    /// its writer wakes the face's read for. A clear writes only a word that holds the bit.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn tell_told(&self, owes: bool) -> bool {
        if owes {
            return self.0.fetch_or(TOLD, Ordering::AcqRel) & TOLD == 0;
        }
        if self.owes_told() {
            self.0.fetch_and(!TOLD, Ordering::AcqRel);
        }
        false
    }

    /// The mark as it is now, for a later `Self::clear_final` of it.
    #[cfg(wz_owes_answers)]
    pub(super) fn seen(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }

    /// The word of a mark that says a refused Request's Final is kept, and nothing else.
    #[cfg(all(test, feature = "std", wz_owes_answers))]
    pub(super) const KEPT_FINAL: usize = FINAL;

    /// Put `word` in the mark, answering the word it held: a test stands a face in what a mark
    /// says, and back.
    #[cfg(all(test, feature = "std", wz_owes_answers))]
    pub(super) fn replace(&self, word: usize) -> usize {
        self.0.swap(word, Ordering::AcqRel)
    }

    /// Mark a Final kept, by the holder of the face's send place as it puts one there, the other
    /// debts' bits kept as they are: the mark before.
    #[cfg(wz_owes_answers)]
    fn set_final(&self) -> usize {
        let made = self
            .0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |was| {
                Some(
                    ((((was >> COUNT_SHIFT).wrapping_add(1)) << COUNT_SHIFT) | (was & DEBTS))
                        | FINAL,
                )
            });
        // The closure never refuses, so both arms hold the mark before it.
        let (Ok(was) | Err(was)) = made;
        was
    }

    /// Clear the Final's mark if it is still the one `seen` names, whatever the store did with
    /// the replies' since: the mark before, where this call cleared it.
    #[cfg(wz_owes_answers)]
    fn clear_final(&self, seen: usize) -> Option<usize> {
        if seen & FINAL == 0 {
            return None;
        }
        self.0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |now| {
                (now & FINAL != 0 && now >> COUNT_SHIFT == seen >> COUNT_SHIFT)
                    .then_some(now & !FINAL)
            })
            .ok()
    }
}

/// The answers the session's reader owes its links, and how many faces are marked as owing
/// ([`OwesMark`]), read with no lock.
#[cfg(wz_owes_answers)]
pub(super) struct OwedAnswers {
    held: wz_platform::os::Mutex<Held>,
    owing: AtomicUsize,
}

#[cfg(wz_owes_answers)]
impl OwedAnswers {
    /// No answer owed, made in `at` field by field, so the store is never whole in a frame.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The store is not moved from `at` until it is dropped there.
    pub(super) unsafe fn init_at(at: core::ptr::NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once; the held answers are written in the
        // place the mutex hands back before it is taken, each of their fields but the bytes, which
        // a `MaybeUninit` leaves as they lie until the first reply is held.
        unsafe {
            addr_of_mut!((*at).owing).write(AtomicUsize::new(0));
            wz_platform::os::mutex_in(
                core::ptr::NonNull::new_unchecked(addr_of_mut!((*at).held)),
                |place: &mut MaybeUninit<Held>| {
                    let held = place.as_mut_ptr();
                    addr_of_mut!((*held).heads).write([None; caps::MAX_PENDING_REPLIES]);
                    addr_of_mut!((*held).count).write(0);
                    addr_of_mut!((*held).made).write(false);
                    addr_of_mut!((*held).used).write(0);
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
        if was & OWES != 0 {
            self.owing.fetch_sub(1, Ordering::AcqRel);
        }
        was
    }

    /// A face whose mark was `was` before a clear of `bit` owes nothing now: it is counted no more.
    fn unmarked(&self, was: usize, bit: usize) {
        if was & OWES == bit {
            self.owing.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// Hold a reply to the query `to` names, which `write` writes into the free bytes it is
    /// handed, `mark` the mark of the face of its place: whether it is held. Refused and counted
    /// ([`Self::unheld`]) where every head is taken or `write` wrote nothing (the reply does not
    /// fit the bytes left, or is not written from its parts).
    pub(super) fn hold(
        &self,
        to: UnsentFinal,
        mark: &OwesMark,
        write: impl FnOnce(&mut [u8]) -> Option<WrittenReply>,
    ) -> bool {
        let mut guard = self.held.lock();
        let held = &mut *guard;
        let (count, used) = (held.count, held.used);
        let written = if matches!(held.heads.get(count), Some(None)) {
            held.bytes_mut()
                .get_mut(used..)
                .and_then(|free| write(free).filter(|written| written.len <= free.len()))
        } else {
            None
        };
        let (Some(written), Some(head)) = (written, held.heads.get_mut(count)) else {
            held.unheld = held.unheld.saturating_add(1);
            return false;
        };
        *head = Some(HeldHead { to, written });
        held.count = count.saturating_add(1);
        held.used = used.saturating_add(written.len);
        self.marking(|| mark.0.fetch_or(REPLIES, Ordering::AcqRel));
        true
    }

    /// Set `mark`, the mark of a face whose send place its caller holds and has just put a refused
    /// Request's Final in: whether the mark of a Final was set already, by a Final the place's last
    /// link's parts took with them, which the caller counts as lost.
    pub(super) fn mark_refused(&self, mark: &OwesMark) -> bool {
        self.marking(|| mark.set_final()) & FINAL != 0
    }

    /// Clear the Final's mark of `mark` as it was `seen` ([`OwesMark::seen`]), its Final sent or
    /// gone: whether this call cleared it, which a clear by another holder that saw the same mark,
    /// or a mark set since, keeps from happening twice.
    pub(super) fn unmark_refused(&self, mark: &OwesMark, seen: usize) -> bool {
        let Some(was) = mark.clear_final(seen) else {
            return false;
        };
        self.unmarked(was, FINAL);
        true
    }

    /// Whether any face is marked as owing: what a look for one asks first.
    pub(super) fn owing_any(&self) -> bool {
        self.owing.load(Ordering::Acquire) > 0
    }

    /// Whether a reply of the query `of` names is held: its Final, and a reply made after them,
    /// leave after it. Asked where the mark of its face holds replies ([`OwesMark::holds_replies`]).
    pub(super) fn holds_for(&self, of: &UnsentFinal) -> bool {
        self.held.lock().held().any(|head| head.to.same_query(of))
    }

    /// The query the oldest reply held for place `at` answers.
    pub(super) fn first_at(&self, at: usize) -> Option<UnsentFinal> {
        let held = self.held.lock();
        let (index, _) = held.oldest_at(at)?;
        held.heads.get(index).copied().flatten().map(|head| head.to)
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
        let mut guard = self.held.lock();
        let held = &mut *guard;
        let (index, start) = held.oldest_at(at)?;
        let head = held
            .heads
            .get(index)
            .copied()
            .flatten()
            .filter(|head| head.to.same_query(of))?;
        let end = start.saturating_add(head.written.len);
        let bytes = held.bytes().get(start..end).unwrap_or_default();
        let sent = send(&head.written, bytes);
        if sent != Sent::NoRoom {
            held.release(index, start);
            if held.oldest_at(at).is_none() {
                self.unmarked(mark.0.fetch_and(!REPLIES, Ordering::AcqRel), REPLIES);
            }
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
    #[cfg(test)]
    pub(super) fn unheld(&self) -> u64 {
        self.held.lock().unheld
    }

    /// How many answers were sent past their wait, left to the session's expiry policy
    /// (`Self::count_expired`).
    #[cfg(test)]
    pub(super) fn expired(&self) -> u64 {
        self.held.lock().expired
    }
}

#[cfg(all(test, wz_owes_answers))]
mod tests {
    use super::*;
    use wz_session_core::sample::QosLevel;
    use wz_session_core::stats::NetworkStatsClass;

    /// The most bytes one held reply takes: the bytes every reply held shares.
    const HELD_REPLY_BYTES: usize = core::mem::size_of::<HeldBytes>();

    /// The bytes the replies held share hold one reply of the largest payload the session sends,
    /// with its key, its encoding's schema and its other fields beside it. Turned red by storage
    /// sized by a bound that leaves out the payload or a part of the head.
    #[test]
    fn the_held_bytes_hold_one_reply_of_the_largest_the_session_sends() {
        let head = caps::MAX_KEYEXPR_BYTES + caps::MAX_ENCODING_SCHEMA_BYTES + 128;
        let one = caps::MAX_REPLY_PAYLOAD_BYTES + head;
        assert_eq!(HELD_REPLY_BYTES, held_bytes(caps::MAX_PENDING_REPLIES, one));
        assert_eq!(held_bytes(1, one), one, "CONTROL: one reply may be held");
        assert_eq!(
            held_bytes(3, one),
            one,
            "replies held share one reply's bytes"
        );
    }

    /// A session whose limits hold no pending reply keeps no bytes for one: the store holds
    /// nothing it could ever be handed. Turned red by bytes sized by the reply alone
    /// (`held_bytes` ignoring `pending`).
    #[test]
    fn the_held_bytes_are_none_where_no_reply_may_be_held() {
        assert_eq!(held_bytes(0, 288), 0);
    }

    /// A store made in a box, as the engine's place makes it.
    fn store() -> alloc::boxed::Box<OwedAnswers> {
        let mut place = alloc::boxed::Box::<OwedAnswers>::new_uninit();
        // SAFETY: the box's place is valid and aligned for a store, holds nothing, and the store
        // stays in it.
        unsafe {
            OwedAnswers::init_at(core::ptr::NonNull::from(&mut *place).cast());
            place.assume_init()
        }
    }

    /// A reply of `len` bytes, each `byte`, written into the place it is handed where it fits.
    fn reply(len: usize, byte: u8) -> impl FnOnce(&mut [u8]) -> Option<WrittenReply> {
        move |out| {
            out.get_mut(..len)?.fill(byte);
            Some(WrittenReply {
                len,
                qos: QosLevel::DEFAULT,
                class: NetworkStatsClass::unread(),
            })
        }
    }

    /// A store is opened with its bytes unwritten and writes them as its first reply is held: an
    /// open pays nothing for a store most sessions never use, and the reply held reads back as it
    /// was written. The CONTROL is the store as opened. Turned red by an open that writes the
    /// bytes (`made` set at once), or by a hold that hands the writer bytes it never wrote.
    #[test]
    fn a_store_writes_its_bytes_when_its_first_reply_is_held() {
        let owed = store();
        assert!(!owed.held.lock().made, "CONTROL: an open writes no byte");
        assert!(owed.held.lock().bytes().is_empty());
        let three = OwesMark::new();
        let first = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(owed.hold(first, &three, reply(2, 0xa1)));
        assert!(owed.held.lock().made);
        let mut seen = None;
        let sent = owed.send_first_at(3, &three, &first, |written, bytes| {
            seen = Some(bytes.get(..written.len).map(<[u8]>::to_vec));
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert_eq!(seen, Some(Some(alloc::vec![0xa1, 0xa1])));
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
        assert!(owed.hold(first, &three, reply(2, 0xa1)));
        assert!(owed.hold(other, &four, reply(1, 0xb1)));
        assert!(owed.hold(first, &three, reply(3, 0xa2)));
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
    /// left is refused and counted though a head is free. The CONTROL is a reply of every byte of
    /// the store, held alone. Turned red by bytes of a reply read from where another lay, by the
    /// bytes let go of not held again, or by a reply held past the bytes left.
    #[test]
    fn replies_share_the_bytes_of_one_and_move_down_when_one_leaves() {
        let owed = store();
        let (three, four) = (OwesMark::new(), OwesMark::new());
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(
            owed.hold(to, &three, reply(HELD_REPLY_BYTES, 0x11)),
            "CONTROL"
        );
        assert!(!owed.hold(to, &three, reply(1, 0x12)), "no byte left");
        assert_eq!(owed.unheld(), 1);
        let owed = store();
        let three = OwesMark::new();
        let (first, other) = (to, UnsentFinal::of(1, 9, 4, QosLevel::DEFAULT));
        assert!(owed.hold(first, &three, reply(2, 0xa1)));
        assert!(owed.hold(other, &four, reply(3, 0xb1)));
        assert!(owed.hold(first, &three, reply(4, 0xa2)));
        assert!(
            !owed.hold(first, &three, reply(HELD_REPLY_BYTES - 8, 0xa3)),
            "one byte past those left"
        );
        assert_eq!(owed.unheld(), 1);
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
            owed.hold(first, &three, reply(HELD_REPLY_BYTES, 0xa4)),
            "every byte let go of is held again"
        );
    }

    /// A reply past the heads, or one its writer could not write, is refused and counted, and
    /// marks nothing. Turned red by a hold that takes a head twice, a refusal that is not counted,
    /// or a mark set for a reply not held.
    #[test]
    fn answers_past_the_store_are_refused_and_counted() {
        let owed = store();
        let mark = OwesMark::new();
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        for index in 0..caps::MAX_PENDING_REPLIES {
            assert!(owed.hold(to, &mark, reply(1, 0)), "place {index}");
        }
        assert!(!owed.hold(to, &mark, reply(1, 0)), "every head taken");
        assert_eq!(owed.unheld(), 1);
        let owed = store();
        let mark = OwesMark::new();
        assert!(
            !owed.hold(to, &mark, reply(HELD_REPLY_BYTES + 1, 0)),
            "past the bytes"
        );
        assert!(!mark.owes() && !owed.owing_any(), "nothing is held of it");
        assert_eq!(owed.unheld(), 1);
    }

    /// The faces marked as owing are counted once each, whether a Final, replies or both make the
    /// mark: a face is counted when its first bit is set and let go of when its last is cleared. A
    /// mark of a Final set again over one whose Final was lost is told so and counted once, and a
    /// clear made with a mark seen before it was set again clears nothing, while a change of the
    /// replies' bit since the sight does not stop it. The CONTROL is the store before any mark,
    /// which looks for none. Turned red by a count that does not follow the marks (`marking` or
    /// `unmarked` dropped), a lost Final read from the replies' bit (`mark_refused` reading
    /// `OWES` for `FINAL`), or a clear by a stale sight (`set_final` leaving the count alone, or
    /// `clear_final` comparing the whole word).
    #[test]
    fn the_faces_marked_as_owing_are_counted_once_each() {
        let owed = store();
        let (one, two) = (OwesMark::new(), OwesMark::new());
        assert!(!owed.owing_any(), "CONTROL: no face is marked");
        assert!(
            !owed.unmark_refused(&one, one.seen()),
            "CONTROL: nothing to clear"
        );
        assert!(!owed.mark_refused(&one), "a first mark names no lost Final");
        assert!(!owed.mark_refused(&two));
        assert!(one.owes() && two.owes());
        let seen = one.seen();
        assert!(owed.unmark_refused(&one, seen));
        assert!(!owed.unmark_refused(&one, seen), "cleared once");
        assert!(!one.owes());
        assert!(owed.owing_any(), "the other face is still marked");
        let stale = two.seen();
        assert!(
            owed.mark_refused(&two),
            "set again over a Final its place let go of"
        );
        assert!(
            !owed.unmark_refused(&two, stale),
            "a sight from before the mark was set again clears nothing"
        );
        assert!(owed.unmark_refused(&two, two.seen()));
        assert!(!owed.owing_any(), "every mark cleared");
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        let seen = {
            assert!(!owed.mark_refused(&one));
            one.seen()
        };
        assert!(owed.hold(to, &one, reply(1, 0)));
        assert!(
            !owed.mark_refused(&two) && owed.unmark_refused(&two, two.seen()),
            "a face marked for its Final alone"
        );
        assert!(
            owed.unmark_refused(&one, seen),
            "a reply held since the sight leaves the Final's clear standing"
        );
        assert!(
            one.holds_replies() && owed.owing_any(),
            "the face still owes its reply, counted once"
        );
        assert_eq!(
            owed.send_first_at(3, &one, &to, |_, _| Sent::Took),
            Some(Sent::Took)
        );
        assert!(!one.owes() && !owed.owing_any(), "the last bit cleared");
        assert!(owed.hold(to, &one, reply(1, 0)));
        assert!(!owed.mark_refused(&one), "a reply's bit is no lost Final");
        assert!(owed.unmark_refused(&one, one.seen()));
        assert!(
            one.holds_replies() && owed.owing_any(),
            "the reply still held keeps its face counted"
        );
        assert_eq!(owed.unheld(), 0, "a mark counts no answer");
        owed.count_unheld();
        assert_eq!(owed.unheld(), 1);
    }

    /// A face owed changes of the declarations is no face owed answers: it is neither read as
    /// owing them nor counted, and the marks of its Finals and replies, set and cleared, leave its
    /// debt of the declarations as it was. The CONTROL is the debt set on a mark of nothing else.
    /// Turned red by `TOLD` in `OWES`, or by a Final's mark that drops the other debts' bits
    /// (`set_final` keeping `REPLIES` alone).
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
        assert!(!owed.mark_refused(&mark));
        assert!(
            mark.holds_final() && mark.owes_told(),
            "a Final's mark keeps it"
        );
        assert!(owed.unmark_refused(&mark, mark.seen()));
        assert!(
            !mark.owes() && !owed.owing_any() && mark.owes_told(),
            "the Final's clear keeps it and counts the face no more"
        );
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(owed.hold(to, &mark, reply(1, 0)));
        assert_eq!(
            owed.send_first_at(3, &mark, &to, |_, _| Sent::Took),
            Some(Sent::Took)
        );
        assert!(
            !mark.owes() && !owed.owing_any() && mark.owes_told(),
            "the replies' clear keeps it"
        );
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
