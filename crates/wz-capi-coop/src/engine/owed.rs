// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's reader owes a link it found no room on (docs/design/reader-stops-for-room.md):
//! each reply a callback made there, held whole as the network message the link is handed, and the
//! Final of each Request refused for want of a row. A reader waits for no room, so what it cannot
//! write now is held here, the read of that link stops at the record that left it owing, and the
//! link is waited on for its room alone until all of it left (`CoopEngine::send_answers_owed`).
//!
//! The store is fixed when the session opens: the bytes of one reply of the largest the session
//! sends (a payload of `MAX_REPLY_PAYLOAD_BYTES` and its head), shared by at most
//! `MAX_PENDING_REPLIES` replies held one after another, and one refused Final for each face, as a
//! face's read stops at the first it owes. A read that stops holds what is left of one callback's
//! replies, so one reply of any size the session allows is always held where nothing else is, and
//! smaller ones share the same bytes. A reply past it is refused to its callback and counted
//! ([`OwedAnswers::unheld`]); a refused Final past it is counted ([`OwedAnswers::unqueued`]) and,
//! while the queue is full, no link's read takes another record.

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, Ordering};

use wz_session_core::caps;
use wz_session_core::query_plane::UnsentFinal;
use wz_session_core::session_actions::WrittenReply;

/// The bytes a held reply's head may take beside its payload: its key, its encoding's schema, and
/// the rest of the message's fields and their extensions' headers.
const REPLY_HEAD_BYTES: usize = caps::MAX_KEYEXPR_BYTES + caps::MAX_ENCODING_SCHEMA_BYTES + 128;

/// The most bytes one held reply takes, as its link is handed it, and the bytes every reply held
/// shares.
pub(super) const HELD_REPLY_BYTES: usize = caps::MAX_REPLY_PAYLOAD_BYTES + REPLY_HEAD_BYTES;

/// The most refused Finals held at once: one for each face, whose read stops at the first.
const REFUSED_FINALS: usize = caps::MAX_FACES;

/// What one held reply is beside its bytes: where it goes, and what its writer said of it, its
/// length among it.
#[derive(Clone, Copy)]
struct HeldHead {
    to: UnsentFinal,
    written: WrittenReply,
}

/// What one owed answer is, as its sender is handed it (`OwedAnswers::send_first_at`).
pub(super) enum Owed<'a> {
    /// A held reply: what its writer said of it, and its bytes.
    Reply(&'a WrittenReply, &'a [u8]),
    /// The Final of a refused Request.
    Final,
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
    bytes: [u8; HELD_REPLY_BYTES],
    used: usize,
    refused: [Option<UnsentFinal>; REFUSED_FINALS],
    unheld: u64,
    unqueued: u64,
    expired: u64,
}

impl Held {
    /// Whether anything is held.
    fn any(&self) -> bool {
        self.count > 0 || self.refused.iter().any(Option::is_some)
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

/// The answers the session's reader owes its links, and whether there are any, read with no lock.
pub(super) struct OwedAnswers {
    held: wz_platform::os::Mutex<Held>,
    any: AtomicBool,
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
            wz_platform::os::mutex_in(
                core::ptr::NonNull::new_unchecked(addr_of_mut!((*at).held)),
                |place: &mut MaybeUninit<Held>| {
                    let held = place.as_mut_ptr();
                    addr_of_mut!((*held).heads).write([None; caps::MAX_PENDING_REPLIES]);
                    addr_of_mut!((*held).count).write(0);
                    addr_of_mut!((*held).bytes).write_bytes(0, 1);
                    addr_of_mut!((*held).used).write(0);
                    addr_of_mut!((*held).refused).write([None; REFUSED_FINALS]);
                    addr_of_mut!((*held).unheld).write(0);
                    addr_of_mut!((*held).unqueued).write(0);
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

    /// Keep the Final of a Request refused for want of a row, `to`: whether it is kept. Counted
    /// ([`Self::unqueued`]) where every place is taken.
    pub(super) fn refuse(&self, to: UnsentFinal) -> bool {
        self.with(
            |held| match held.refused.iter_mut().find(|kept| kept.is_none()) {
                Some(place) => {
                    *place = Some(to);
                    true
                }
                None => {
                    held.unqueued = held.unqueued.saturating_add(1);
                    false
                }
            },
        )
    }

    /// Whether a reply of the query `of` names is held: its Final, and a reply made after them,
    /// leave after it.
    pub(super) fn holds_for(&self, of: &UnsentFinal) -> bool {
        self.any() && self.with(|held| held.held().any(|head| head.to.same_query(of)))
    }

    /// Whether an answer to place `at` is held, or the queue of refused Finals is full: what
    /// stops the read of that place before its next record.
    pub(super) fn owes_at(&self, at: usize) -> bool {
        self.any()
            && self.with(|held| {
                held.oldest_at(at).is_some()
                    || held.refused.iter().flatten().any(|to| to.place() == at)
                    || held.refused.iter().all(Option::is_some)
            })
    }

    /// The place past `after` the next held answer goes to, in the order of the places.
    pub(super) fn next_place(&self, after: Option<usize>) -> Option<usize> {
        if !self.any() {
            return None;
        }
        self.with(|held| {
            let replies = held.held().map(|head| head.to);
            let refused = held.refused.iter().flatten().copied();
            replies
                .chain(refused)
                .map(|to| to.place())
                .filter(|&place| after.is_none_or(|after| place > after))
                .min()
        })
    }

    /// The query the next answer held for place `at` answers: its oldest reply held, or, with
    /// none, the first refused Final kept for it.
    pub(super) fn first_at(&self, at: usize) -> Option<UnsentFinal> {
        if !self.any() {
            return None;
        }
        self.with(|held| match held.oldest_at(at) {
            Some((index, _)) => held.heads.get(index).copied().flatten().map(|head| head.to),
            None => held
                .refused
                .iter()
                .flatten()
                .find(|to| to.place() == at)
                .copied(),
        })
    }

    /// Hand `send` the next answer held for place `at` where it still answers the query `of`
    /// names (`Self::first_at`), and let go of it unless it found no room: what came of it, `None`
    /// where the next answer is another. `spent`: it is sent past its wait, and counted
    /// ([`Self::expired`]) once it leaves. Made under the place's send place, which every holder
    /// of a reply for it holds too; `send` takes no lock but the link's own.
    pub(super) fn send_first_at(
        &self,
        at: usize,
        of: &UnsentFinal,
        spent: bool,
        send: impl FnOnce(Owed<'_>) -> Sent,
    ) -> Option<Sent> {
        self.with(|held| {
            let sent = match held.oldest_at(at) {
                Some((index, start)) => {
                    let head = held
                        .heads
                        .get(index)
                        .copied()
                        .flatten()
                        .filter(|head| head.to.same_query(of))?;
                    let end = start.saturating_add(head.written.len);
                    let bytes = held.bytes.get(start..end).unwrap_or_default();
                    let sent = send(Owed::Reply(&head.written, bytes));
                    if sent != Sent::NoRoom {
                        held.release(index, start);
                    }
                    sent
                }
                None => {
                    let kept = held
                        .refused
                        .iter_mut()
                        .find(|kept| kept.is_some_and(|to| to.place() == at))?;
                    if !kept.is_some_and(|to| to.same_query(of)) {
                        return None;
                    }
                    let sent = send(Owed::Final);
                    if sent != Sent::NoRoom {
                        *kept = None;
                    }
                    sent
                }
            };
            if spent && sent == Sent::Took {
                held.expired = held.expired.saturating_add(1);
            }
            Some(sent)
        })
    }

    /// Count an answer owed outside the store, a Final left in its query's row, sent past its
    /// wait for room, as one of the store's is ([`Self::expired`]).
    pub(super) fn count_expired(&self) {
        self.with(|held| held.expired = held.expired.saturating_add(1));
    }

    /// How many replies were refused to their callbacks for want of a place.
    #[cfg(test)]
    pub(super) fn unheld(&self) -> u64 {
        self.held.lock().unheld
    }

    /// How many refused Finals found no place.
    #[cfg(test)]
    pub(super) fn unqueued(&self) -> u64 {
        self.held.lock().unqueued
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

    /// Replies held for a place leave in the order they were held, the refused Finals after them,
    /// and the first that finds no room keeps itself and every answer after it; a place's answers
    /// leave apart from another's. The CONTROL is the store before anything is held, which owes
    /// nothing. Turned red by a send out of the order held, one that goes on past a refusal of
    /// room, or an answer of one place read as another's.
    #[test]
    fn held_answers_leave_in_their_order_and_stop_at_the_first_with_no_room() {
        let owed = store();
        assert!(!owed.any() && !owed.owes_at(3), "CONTROL: nothing owed");
        let first = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        let other = UnsentFinal::of(1, 9, 4, QosLevel::DEFAULT);
        assert!(owed.hold(first, reply(2, 0xa1)));
        assert!(owed.hold(other, reply(1, 0xb1)));
        assert!(owed.hold(first, reply(3, 0xa2)));
        assert!(owed.refuse(UnsentFinal::of(1, 8, 3, QosLevel::DEFAULT)));
        assert!(owed.any() && owed.owes_at(3) && owed.owes_at(4));
        assert!(!owed.owes_at(5), "a place nothing is held for owes nothing");
        assert!(owed.holds_for(&first));
        assert_eq!(owed.next_place(None), Some(3));
        assert_eq!(owed.next_place(Some(3)), Some(4));
        assert_eq!(owed.next_place(Some(4)), None);
        let first_of_3 = owed.first_at(3).expect("place 3 owes");
        assert!(first_of_3.same_query(&first));
        let mut seen = None;
        let sent = owed.send_first_at(3, &first, false, |answer| {
            if let Owed::Reply(written, bytes) = answer {
                seen = Some((written.len, bytes.first().copied()));
            }
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert_eq!(seen, Some((2, Some(0xa1))), "the first held leaves first");
        let sent = owed.send_first_at(3, &first, false, |_| Sent::NoRoom);
        assert_eq!(sent, Some(Sent::NoRoom));
        assert!(owed.holds_for(&first), "the reply with no room stays");
        let refused = UnsentFinal::of(1, 8, 3, QosLevel::DEFAULT);
        assert_eq!(
            owed.send_first_at(3, &refused, false, |_| Sent::Took),
            None,
            "the Final waits behind the reply"
        );
        let sent = owed.send_first_at(3, &first, false, |answer| {
            seen = match answer {
                Owed::Reply(written, bytes) => Some((written.len, bytes.first().copied())),
                Owed::Final => None,
            };
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert_eq!(seen, Some((3, Some(0xa2))));
        assert!(!owed.holds_for(&first));
        let next = owed.first_at(3).expect("the refused Final");
        assert!(next.same_query(&refused));
        let sent = owed.send_first_at(3, &next, false, |answer| {
            assert!(matches!(answer, Owed::Final));
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert!(
            !owed.owes_at(3) && owed.owes_at(4),
            "only the other place owes"
        );
        assert_eq!(
            owed.send_first_at(4, &other, true, |_| Sent::Gone),
            Some(Sent::Gone)
        );
        assert!(!owed.any(), "an answer whose session is gone is let go of");
        assert_eq!(owed.expired(), 0, "one let go of is not sent past its wait");
        assert!(owed.hold(other, reply(1, 0xb2)));
        assert_eq!(
            owed.send_first_at(4, &other, true, |_| Sent::Took),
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
            owed.send_first_at(4, &other, false, |_| Sent::Took),
            Some(Sent::Took),
            "the middle reply leaves"
        );
        let mut seen = alloc::vec::Vec::new();
        for _ in 0..2 {
            let sent = owed.send_first_at(3, &first, false, |answer| {
                if let Owed::Reply(written, bytes) = answer {
                    seen.push((written.len, bytes.to_vec()));
                }
                Sent::NoRoom
            });
            assert_eq!(sent, Some(Sent::NoRoom));
            let _ = owed.send_first_at(3, &first, false, |_| Sent::Took);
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

    /// A reply past the heads, or one its writer could not write, is refused and counted, and a
    /// refused Final past its places is counted while a full queue stops every read. Turned red by
    /// a hold that takes a head twice, or a refusal that is not counted.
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
        for index in 0..REFUSED_FINALS {
            assert!(
                owed.refuse(UnsentFinal::of(1, 7, index, QosLevel::DEFAULT)),
                "Final {index}"
            );
        }
        assert!(!owed.refuse(to));
        assert_eq!(owed.unqueued(), 1);
        assert!(
            owed.owes_at(usize::MAX - 1),
            "a full queue stops every place's read"
        );
    }
}
