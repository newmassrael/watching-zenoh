// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's reader owes a link it found no room on (docs/design/reader-stops-for-room.md):
//! each reply a callback made there, held whole as the network message the link is handed. A
//! reader waits for no room, so what it cannot write now is held here, the read of that link stops
//! at the record that left it owing, and the link is waited on for its room alone until all of it
//! left (`CoopEngine::send_answers_owed`). The Final of a Request refused for want of a row waits
//! in its face's send place (`direct::RowSend`), one a face, as the face's read stops at the
//! first; each face marks whether its place keeps one ([`RefusedMark`]), and this store counts
//! the marked faces, so a look for them costs nothing while none is.
//!
//! The store is fixed when the session opens: the bytes of one reply of the largest the session
//! sends (a payload of `MAX_REPLY_PAYLOAD_BYTES` and its head), shared by at most
//! `MAX_PENDING_REPLIES` replies held one after another. A read that stops holds what is left of
//! one callback's replies, so one reply of any size the session allows is always held where
//! nothing else is, and smaller ones share the same bytes. A reply past it is refused to its
//! callback and counted ([`OwedAnswers::unheld`]), as is a refused Request's Final a link's row
//! had no place for.

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use wz_session_core::caps;
use wz_session_core::query_plane::UnsentFinal;
use wz_session_core::session_actions::WrittenReply;

/// The bytes every reply held shares, storage only the build can size, so its length reads the
/// build's bounds: the most one held reply takes as its link is handed it, a payload of
/// `MAX_REPLY_PAYLOAD_BYTES` and the head beside it, its key, its encoding's schema, and the rest
/// of the message's fields and their extensions' headers.
type HeldBytes = [u8; {
    // The bounds named in the length's own block, where a reader of limits sees them size the
    // array and nothing else.
    let payload = caps::MAX_REPLY_PAYLOAD_BYTES;
    let head = caps::MAX_KEYEXPR_BYTES + caps::MAX_ENCODING_SCHEMA_BYTES + 128;
    payload + head
}];

/// What one held reply is beside its bytes: where it goes, and what its writer said of it, its
/// length among it.
#[derive(Clone, Copy)]
struct HeldHead {
    to: UnsentFinal,
    written: WrittenReply,
}

/// What a send of one owed answer came to.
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
struct Held {
    heads: [Option<HeldHead>; caps::MAX_PENDING_REPLIES],
    count: usize,
    bytes: HeldBytes,
    used: usize,
    unheld: u64,
    expired: u64,
}

impl Held {
    /// Whether anything is held.
    fn any(&self) -> bool {
        self.count > 0
    }

    /// The heads of the replies held, in the order they came.
    fn held(&self) -> impl Iterator<Item = &HeldHead> {
        self.heads.iter().take(self.count).flatten()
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
        self.bytes.copy_within(end..self.used, start);
        self.used = self.used.saturating_sub(end.saturating_sub(start));
        self.heads
            .copy_within(index.saturating_add(1)..self.count, index);
        self.count = self.count.saturating_sub(1);
        if let Some(last) = self.heads.get_mut(self.count) {
            *last = None;
        }
    }
}

/// Whether a face's send place keeps the Final of a refused Request (`direct::RowSend`), read with
/// no lock by what looks for the faces that owe one, the place itself read only under its own lock.
/// The low bit is the mark; the bits above it count the marks made, so a clear made with what was
/// seen before the place was held ([`Self::clear`]) never clears a mark made after it, whose
/// Final lies in another link's parts.
pub(super) struct RefusedMark(AtomicUsize);

impl RefusedMark {
    /// No Final kept.
    pub(super) const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    /// Whether a Final is marked kept: one the place keeps, or one its last link's parts took with
    /// them, which the next holder of the place settles.
    pub(super) fn is_set(&self) -> bool {
        self.seen() & 1 != 0
    }

    /// The mark as it is now, for a later [`Self::clear`] of it.
    pub(super) fn seen(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }

    /// Mark a Final kept, made by the holder of the face's send place as it puts one there:
    /// whether the mark was set already, by a Final the place no longer keeps.
    fn set(&self) -> bool {
        let made = self
            .0
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |was| {
                Some(((was >> 1).wrapping_add(1) << 1) | 1)
            });
        // The closure never refuses, so both arms hold the mark before it.
        let (Ok(was) | Err(was)) = made;
        was & 1 != 0
    }

    /// Clear the mark if it is still the set one `seen` names: whether this call cleared it.
    fn clear(&self, seen: usize) -> bool {
        seen & 1 != 0
            && self
                .0
                .compare_exchange(seen, seen & !1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
    }
}

/// The answers the session's reader owes its links, and whether there are any, read with no lock;
/// and how many faces are marked as keeping the Final of a refused Request ([`RefusedMark`]), read
/// with no lock too.
pub(super) struct OwedAnswers {
    held: wz_platform::os::Mutex<Held>,
    any: AtomicBool,
    refused_rows: AtomicUsize,
}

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
        // place the mutex hands back before it is taken.
        unsafe {
            addr_of_mut!((*at).any).write(AtomicBool::new(false));
            addr_of_mut!((*at).refused_rows).write(AtomicUsize::new(0));
            wz_platform::os::mutex_in(
                core::ptr::NonNull::new_unchecked(addr_of_mut!((*at).held)),
                |place: &mut MaybeUninit<Held>| {
                    let held = place.as_mut_ptr();
                    addr_of_mut!((*held).heads).write([None; caps::MAX_PENDING_REPLIES]);
                    addr_of_mut!((*held).count).write(0);
                    addr_of_mut!((*held).bytes).write_bytes(0, 1);
                    addr_of_mut!((*held).used).write(0);
                    addr_of_mut!((*held).unheld).write(0);
                    addr_of_mut!((*held).expired).write(0);
                    place.assume_init_mut()
                },
            );
        }
    }

    /// Whether any answer is owed: what a read asks before it looks for one its place owes.
    pub(super) fn any(&self) -> bool {
        self.any.load(Ordering::Acquire)
    }

    /// `f` on the answers held, the word of whether any are owed told after it.
    fn with<R>(&self, f: impl FnOnce(&mut Held) -> R) -> R {
        let mut held = self.held.lock();
        let answer = f(&mut held);
        self.any.store(held.any(), Ordering::Release);
        answer
    }

    /// Hold a reply to the query `to` names, which `write` writes into the free bytes it is
    /// handed: whether it is held. Refused and counted ([`Self::unheld`]) where every head is
    /// taken or `write` wrote nothing (the reply does not fit the bytes left, or is not written
    /// from its parts).
    pub(super) fn hold(
        &self,
        to: UnsentFinal,
        write: impl FnOnce(&mut [u8]) -> Option<WrittenReply>,
    ) -> bool {
        self.with(|held| {
            let (count, used) = (held.count, held.used);
            let written = match (held.heads.get(count), held.bytes.get_mut(used..)) {
                (Some(None), Some(free)) => write(free).filter(|written| written.len <= free.len()),
                _ => None,
            };
            let (Some(written), Some(head)) = (written, held.heads.get_mut(count)) else {
                held.unheld = held.unheld.saturating_add(1);
                return false;
            };
            *head = Some(HeldHead { to, written });
            held.count = count.saturating_add(1);
            held.used = used.saturating_add(written.len);
            true
        })
    }

    /// Set `mark`, the mark of a face whose send place its caller holds and has just put a refused
    /// Request's Final in, counted among the marked faces before it is set, so no look that finds
    /// the mark finds the count without it: whether the mark was set already, by a Final the
    /// place's last link's parts took with them, which the caller counts as lost.
    pub(super) fn mark_refused(&self, mark: &RefusedMark) -> bool {
        self.refused_rows.fetch_add(1, Ordering::AcqRel);
        let lost = mark.set();
        if lost {
            self.refused_rows.fetch_sub(1, Ordering::AcqRel);
        }
        lost
    }

    /// Clear `mark` as it was `seen` ([`RefusedMark::seen`]), its Final sent or gone: whether this
    /// call cleared it, which a clear by another holder that saw the same mark, or a mark set
    /// since, keeps from happening twice.
    pub(super) fn unmark_refused(&self, mark: &RefusedMark, seen: usize) -> bool {
        let cleared = mark.clear(seen);
        if cleared {
            self.refused_rows.fetch_sub(1, Ordering::AcqRel);
        }
        cleared
    }

    /// Whether any face is marked as keeping a refused Request's Final: what a look for one asks
    /// first.
    pub(super) fn refused_any(&self) -> bool {
        self.refused_rows.load(Ordering::Acquire) > 0
    }

    /// Whether a reply of the query `of` names is held: its Final, and a reply made after them,
    /// leave after it.
    pub(super) fn holds_for(&self, of: &UnsentFinal) -> bool {
        self.any() && self.with(|held| held.held().any(|head| head.to.same_query(of)))
    }

    /// Whether a reply to place `at` is held: what stops the read of that place before its next
    /// record.
    pub(super) fn owes_at(&self, at: usize) -> bool {
        self.any() && self.with(|held| held.oldest_at(at).is_some())
    }

    /// The place past `after` the next held reply goes to, in the order of the places.
    pub(super) fn next_place(&self, after: Option<usize>) -> Option<usize> {
        if !self.any() {
            return None;
        }
        self.with(|held| {
            held.held()
                .map(|head| head.to.place())
                .filter(|&place| after.is_none_or(|after| place > after))
                .min()
        })
    }

    /// The query the oldest reply held for place `at` answers.
    pub(super) fn first_at(&self, at: usize) -> Option<UnsentFinal> {
        if !self.any() {
            return None;
        }
        self.with(|held| {
            let (index, _) = held.oldest_at(at)?;
            held.heads.get(index).copied().flatten().map(|head| head.to)
        })
    }

    /// Hand `send` the oldest reply held for place `at` where it still answers the query `of`
    /// names (`Self::first_at`), what its writer said of it and its bytes, and let go of it unless
    /// it found no room: what came of it, `None` where the oldest is another's. `spent`: it is
    /// sent past its wait, and counted ([`Self::expired`]) once it leaves. Made under the place's
    /// send place, which every holder of a reply for it holds too; `send` takes no lock but the
    /// link's own.
    pub(super) fn send_first_at(
        &self,
        at: usize,
        of: &UnsentFinal,
        spent: bool,
        send: impl FnOnce(&WrittenReply, &[u8]) -> Sent,
    ) -> Option<Sent> {
        self.with(|held| {
            let (index, start) = held.oldest_at(at)?;
            let head = held
                .heads
                .get(index)
                .copied()
                .flatten()
                .filter(|head| head.to.same_query(of))?;
            let end = start.saturating_add(head.written.len);
            let bytes = held.bytes.get(start..end).unwrap_or_default();
            let sent = send(&head.written, bytes);
            if sent != Sent::NoRoom {
                held.release(index, start);
            }
            if spent && sent == Sent::Took {
                held.expired = held.expired.saturating_add(1);
            }
            Some(sent)
        })
    }

    /// Count an answer the session had no place to hold outside the store, a refused Request's
    /// Final a link's row had no place for, as a reply the store refuses is ([`Self::unheld`]).
    pub(super) fn count_unheld(&self) {
        self.with(|held| held.unheld = held.unheld.saturating_add(1));
    }

    /// Count an answer owed outside the store, a Final left in its query's row or in its face's,
    /// sent past its wait for room, as one of the store's is ([`Self::expired`]).
    pub(super) fn count_expired(&self) {
        self.with(|held| held.expired = held.expired.saturating_add(1));
    }

    /// How many answers found no place: replies refused to their callbacks for want of a head
    /// or the bytes, and refused Requests' Finals a link's row had no place for.
    #[cfg(test)]
    pub(super) fn unheld(&self) -> u64 {
        self.held.lock().unheld
    }

    /// How many answers were sent past their wait, left to the session's expiry policy: the
    /// store's and those counted from outside it (`Self::count_expired`).
    #[cfg(test)]
    pub(super) fn expired(&self) -> u64 {
        self.held.lock().expired
    }
}

#[cfg(test)]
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
        assert_eq!(HELD_REPLY_BYTES, caps::MAX_REPLY_PAYLOAD_BYTES + head);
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

    /// Replies held for a place leave in the order they were held, and the first that finds no
    /// room keeps itself and every reply after it; a place's replies leave apart from another's.
    /// The CONTROL is the store before anything is held, which owes nothing. Turned red by a send
    /// out of the order held, one that goes on past a refusal of room, or a reply of one place
    /// read as another's.
    #[test]
    fn held_answers_leave_in_their_order_and_stop_at_the_first_with_no_room() {
        let owed = store();
        assert!(!owed.any() && !owed.owes_at(3), "CONTROL: nothing owed");
        let first = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        let other = UnsentFinal::of(1, 9, 4, QosLevel::DEFAULT);
        assert!(owed.hold(first, reply(2, 0xa1)));
        assert!(owed.hold(other, reply(1, 0xb1)));
        assert!(owed.hold(first, reply(3, 0xa2)));
        assert!(owed.any() && owed.owes_at(3) && owed.owes_at(4));
        assert!(!owed.owes_at(5), "a place nothing is held for owes nothing");
        assert!(owed.holds_for(&first));
        assert_eq!(owed.next_place(None), Some(3));
        assert_eq!(owed.next_place(Some(3)), Some(4));
        assert_eq!(owed.next_place(Some(4)), None);
        let first_of_3 = owed.first_at(3).expect("place 3 owes");
        assert!(first_of_3.same_query(&first));
        let mut seen = None;
        let sent = owed.send_first_at(3, &first, false, |written, bytes| {
            seen = Some((written.len, bytes.first().copied()));
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert_eq!(seen, Some((2, Some(0xa1))), "the first held leaves first");
        let sent = owed.send_first_at(3, &first, false, |_, _| Sent::NoRoom);
        assert_eq!(sent, Some(Sent::NoRoom));
        assert!(owed.holds_for(&first), "the reply with no room stays");
        assert_eq!(
            owed.send_first_at(3, &other, false, |_, _| Sent::Took),
            None,
            "the oldest of the place is another query's"
        );
        let sent = owed.send_first_at(3, &first, false, |written, bytes| {
            seen = Some((written.len, bytes.first().copied()));
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert_eq!(seen, Some((3, Some(0xa2))));
        assert!(!owed.holds_for(&first));
        assert!(
            !owed.owes_at(3) && owed.owes_at(4),
            "only the other place owes"
        );
        assert_eq!(
            owed.send_first_at(4, &other, true, |_, _| Sent::Gone),
            Some(Sent::Gone)
        );
        assert!(!owed.any(), "a reply whose session is gone is let go of");
        assert_eq!(owed.expired(), 0, "one let go of is not sent past its wait");
        assert!(owed.hold(other, reply(1, 0xb2)));
        assert_eq!(
            owed.send_first_at(4, &other, true, |_, _| Sent::Took),
            Some(Sent::Took)
        );
        assert_eq!(owed.expired(), 1, "sent past its wait, counted");
    }

    /// Replies share the store's bytes in the order held: one let go of from the middle moves
    /// those after it down whole, and the bytes it took are held again; a reply past the bytes
    /// left is refused and counted though a head is free. The CONTROL is a reply of every byte of
    /// the store, held alone. Turned red by bytes of a reply read from where another lay, by the
    /// bytes let go of not held again, or by a reply held past the bytes left.
    #[test]
    fn replies_share_the_bytes_of_one_and_move_down_when_one_leaves() {
        let owed = store();
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(owed.hold(to, reply(HELD_REPLY_BYTES, 0x11)), "CONTROL");
        assert!(!owed.hold(to, reply(1, 0x12)), "no byte left");
        assert_eq!(owed.unheld(), 1);
        let owed = store();
        let (first, other) = (to, UnsentFinal::of(1, 9, 4, QosLevel::DEFAULT));
        assert!(owed.hold(first, reply(2, 0xa1)));
        assert!(owed.hold(other, reply(3, 0xb1)));
        assert!(owed.hold(first, reply(4, 0xa2)));
        assert!(
            !owed.hold(first, reply(HELD_REPLY_BYTES - 8, 0xa3)),
            "one byte past those left"
        );
        assert_eq!(owed.unheld(), 1);
        assert_eq!(
            owed.send_first_at(4, &other, false, |_, _| Sent::Took),
            Some(Sent::Took),
            "the middle reply leaves"
        );
        let mut seen = alloc::vec::Vec::new();
        for _ in 0..2 {
            let sent = owed.send_first_at(3, &first, false, |written, bytes| {
                seen.push((written.len, bytes.to_vec()));
                Sent::NoRoom
            });
            assert_eq!(sent, Some(Sent::NoRoom));
            let _ = owed.send_first_at(3, &first, false, |_, _| Sent::Took);
        }
        assert_eq!(
            seen,
            [(2, alloc::vec![0xa1; 2]), (4, alloc::vec![0xa2; 4])],
            "each reply's own bytes, in the order held"
        );
        assert!(!owed.any());
        assert!(
            owed.hold(first, reply(HELD_REPLY_BYTES, 0xa4)),
            "every byte let go of is held again"
        );
    }

    /// A reply past the heads, or one its writer could not write, is refused and counted. Turned
    /// red by a hold that takes a head twice, or a refusal that is not counted.
    #[test]
    fn answers_past_the_store_are_refused_and_counted() {
        let owed = store();
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        for index in 0..caps::MAX_PENDING_REPLIES {
            assert!(owed.hold(to, reply(1, 0)), "place {index}");
        }
        assert!(!owed.hold(to, reply(1, 0)), "every head taken");
        assert_eq!(owed.unheld(), 1);
        let owed = store();
        assert!(
            !owed.hold(to, reply(HELD_REPLY_BYTES + 1, 0)),
            "past the bytes"
        );
        assert!(!owed.any(), "nothing is held of it");
        assert_eq!(owed.unheld(), 1);
    }

    /// The faces marked as keeping a refused Request's Final are counted as each is marked and
    /// cleared, a mark set again over one whose Final was lost is told so and counted once, and a
    /// clear made with a mark seen before it was set again clears nothing. The CONTROL is the
    /// store before any mark, which looks for none. Turned red by a count that does not follow the
    /// marks (`mark_refused`'s add or sub dropped), or a clear by a stale sight (`RefusedMark::set`
    /// leaving the bits above the mark alone, or `clear` storing without comparing).
    #[test]
    fn the_faces_marked_as_keeping_a_refused_final_are_counted() {
        let owed = store();
        let (one, two) = (RefusedMark::new(), RefusedMark::new());
        assert!(!owed.refused_any(), "CONTROL: no face is marked");
        assert!(
            !owed.unmark_refused(&one, one.seen()),
            "CONTROL: nothing to clear"
        );
        assert!(!owed.mark_refused(&one), "a first mark names no lost Final");
        assert!(!owed.mark_refused(&two));
        assert!(one.is_set() && two.is_set());
        let seen = one.seen();
        assert!(owed.unmark_refused(&one, seen));
        assert!(!owed.unmark_refused(&one, seen), "cleared once");
        assert!(!one.is_set());
        assert!(owed.refused_any(), "the other face is still marked");
        let stale = two.seen();
        assert!(
            owed.mark_refused(&two),
            "set again over a Final its place let go of"
        );
        assert!(owed.refused_any(), "still one face, counted once");
        assert!(
            !owed.unmark_refused(&two, stale),
            "a sight from before the mark was set again clears nothing"
        );
        assert!(two.is_set());
        assert!(owed.unmark_refused(&two, two.seen()));
        assert!(!owed.refused_any(), "every mark cleared");
        assert_eq!(owed.unheld(), 0, "a mark counts no answer");
        owed.count_unheld();
        assert_eq!(owed.unheld(), 1);
        assert!(!owed.any(), "the store holds no reply for a mark");
    }
}
