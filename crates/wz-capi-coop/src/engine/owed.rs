// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's reader owes the links it found no room on (docs/design/reader-stops-for-room.md),
//! in one log: each reply a callback made there, held whole as the network message the link is
//! handed, and the Requests those links send meanwhile, kept undispatched with their keys resolved
//! as they were read, to be dispatched in the order they came once the link owes nothing
//! (`DirectSink::hand_kept`). A reader waits for no room, so what it cannot write now lies here,
//! and the link is waited on for its room as well as its input until all of it left
//! (`Session::send_answers_owed`). The Finals of the Requests refused wait in their face's send
//! place (`direct::RowSend`), a few a face. Whether a face owes either is its own mark
//! ([`OwesMark`]), the one owner of that fact: the log names no place it holds for beyond its
//! entries' heads, a look for the faces that owe walks the marks, and the log counts the marked
//! faces, so that look costs nothing while none is.
//!
//! Every entry is one head form and its bytes: the place and link it is of, the length of its
//! first part (a kept Request's key, a reply's address) and of its second (the Request's or the
//! reply's message), and its flags. The log is fixed when the session opens and has two parts, so
//! neither kind takes the other's room:
//!
//! - The replies' part holds the bytes of one reply of the largest the session sends (a payload of
//!   `MAX_REPLY_PAYLOAD_BYTES` and its head) and a head and an address for each of
//!   `MAX_PENDING_REPLIES`. A link that owes dispatches no Request until it owes none, so the part
//!   holds what is left of one callback's replies: one reply of any size the session allows is
//!   always held where nothing else is, and smaller ones share the same bytes. A reply past it is
//!   refused to its callback and counted ([`DebtLog::unheld`]), as is a refused Request's Final a
//!   link's row had no place for. A reply let go of moves those after it down at once: no reply is
//!   lent past the lock.
//! - The kept Requests' part is one batch of the bytes the build's sessions take
//!   (`caps::PICO_UNICAST_BATCH_BYTES`) and room for one Request of the most bytes past it. The read
//!   of a link that owes stops once the Requests kept take more than the batch
//!   (`DebtLog::takes_another`), the Request it would read next left in the stream, so the Request a
//!   read hands before it is asked again is always kept and none is refused for want of room. A
//!   Request kept lies where it was written until it is let go of: those after one let go of move
//!   down only while none is lent to a dispatch, so the bytes a dispatch reads, with the log's lock
//!   let go of, are written by no one.

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_session_core::caps;
use wz_session_core::qos::Priority;
use wz_session_core::query_plane::UnsentFinal;
use wz_session_core::session_actions::WrittenReply;

/// The bytes of an entry's head: its place, its link's generation and its first part's length,
/// two bytes each, its second part's length in four, and its flags and priority.
const HEAD: usize = 12;

/// The flag of a Request that came on the reliable channel.
const RELIABLE: u8 = 1;
/// The flag of a Request lent to a dispatch.
const LENT: u8 = 2;
/// The flag of an entry let go of, whose bytes a move down takes back.
const FREE: u8 = 4;

/// The bytes of Requests kept past which a read stops before its next record: one batch of the
/// most the build's sessions take.
const BATCH: usize = caps::PICO_UNICAST_BATCH_BYTES;

/// The most bytes one kept Request takes: its head, the longest key the session resolves
/// (`caps::MAX_KEYEXPR_BYTES`), and the longest message it reads, a batch or one rejoined from its
/// fragments (`caps::PICO_FRAG_MAX_BYTES`).
const REQUEST_MOST: usize = HEAD
    + caps::MAX_KEYEXPR_BYTES
    + if caps::PICO_FRAG_MAX_BYTES > BATCH {
        caps::PICO_FRAG_MAX_BYTES
    } else {
        BATCH
    };

/// The kept Requests' part, from the log's start: a batch, and room past it for the one Request a
/// read hands before it is asked whether it takes another (`DebtLog::takes_another`).
const KEPT_BYTES: usize = BATCH + REQUEST_MOST;

/// What a held reply's entry keeps as its first part: the query it answers and what its writer
/// said of it.
#[derive(Clone, Copy)]
struct Address {
    to: UnsentFinal,
    written: WrittenReply,
}

/// The bytes of a reply's address.
const ADDRESS: usize = core::mem::size_of::<Address>();

/// The bytes of a reply's address as its entry's head holds them.
const ADDRESS_LEN: u16 = {
    assert!(ADDRESS <= u16::MAX as usize);
    ADDRESS as u16
};

/// The bytes the replies' messages share, sized by the build's bounds: the most one held reply
/// takes as its link is handed it, a payload of `MAX_REPLY_PAYLOAD_BYTES` and the head beside it,
/// its key, its encoding's schema, and the rest of the message's fields and their extensions'
/// headers.
const REPLY_BYTES: usize = {
    // The bounds named in the length's own block, where a reader of limits sees them size the
    // bytes and nothing else.
    let payload = caps::MAX_REPLY_PAYLOAD_BYTES;
    let head = caps::MAX_KEYEXPR_BYTES + caps::MAX_ENCODING_SCHEMA_BYTES + 128;
    payload + head
};

/// Where the replies' part starts: past the kept Requests'.
const REPLIES_AT: usize = KEPT_BYTES;

/// The bytes of the log: the kept Requests' part, then the replies' messages and an entry's head
/// and address for each reply the part holds.
const LOG_BYTES: usize = REPLIES_AT + REPLY_BYTES + caps::MAX_PENDING_REPLIES * (HEAD + ADDRESS);

/// The priority whose wire byte is `byte`, as a kept Request's head holds it
/// (`Priority::wire_byte`).
fn priority_of(byte: u8) -> Priority {
    match byte {
        0 => Priority::Control,
        1 => Priority::RealTime,
        2 => Priority::InteractiveHigh,
        3 => Priority::InteractiveLow,
        4 => Priority::DataHigh,
        5 => Priority::Data,
        6 => Priority::DataLow,
        _ => Priority::Background,
    }
}

/// An entry's head, as its bytes hold it.
#[derive(Clone, Copy)]
struct Head {
    place: u16,
    link: u16,
    first: u16,
    second: u32,
    flags: u8,
    priority: u8,
}

impl Head {
    /// The bytes the entry takes with its head.
    fn len(&self) -> usize {
        HEAD.saturating_add(usize::from(self.first))
            .saturating_add(usize::try_from(self.second).unwrap_or(usize::MAX))
    }

    fn of(bytes: &[u8; HEAD]) -> Self {
        let [p0, p1, l0, l1, f0, f1, s0, s1, s2, s3, flags, priority] = *bytes;
        Self {
            place: u16::from_le_bytes([p0, p1]),
            link: u16::from_le_bytes([l0, l1]),
            first: u16::from_le_bytes([f0, f1]),
            second: u32::from_le_bytes([s0, s1, s2, s3]),
            flags,
            priority,
        }
    }

    fn bytes(&self) -> [u8; HEAD] {
        let [p0, p1] = self.place.to_le_bytes();
        let [l0, l1] = self.link.to_le_bytes();
        let [f0, f1] = self.first.to_le_bytes();
        let [s0, s1, s2, s3] = self.second.to_le_bytes();
        [
            p0,
            p1,
            l0,
            l1,
            f0,
            f1,
            s0,
            s1,
            s2,
            s3,
            self.flags,
            self.priority,
        ]
    }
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

/// Where a kept Request came from: the place of its face, the generation of the link the place
/// held as it came (`FaceGate::link`), and the channel and priority of its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Origin {
    pub(super) at: usize,
    pub(super) link: u16,
    pub(super) reliable: bool,
    pub(super) priority: Priority,
}

/// What the log's lock keeps: how far each part is written, how many Requests are lent, and the
/// log's counts.
struct Ledger {
    /// The bytes of the kept Requests' part written, those let go of and not taken back among them.
    kept_used: usize,
    lent: usize,
    /// The replies held, and the bytes of their messages.
    replies: usize,
    reply_bytes: usize,
    unheld: u64,
    expired: u64,
    refused: u64,
    stale: u64,
}

impl Ledger {
    /// Where the replies' part ends: each reply held takes a head, an address and its message.
    fn replies_end(&self) -> usize {
        REPLIES_AT
            .saturating_add(self.replies.saturating_mul(HEAD + ADDRESS))
            .saturating_add(self.reply_bytes)
    }
}

/// The reader's debts: the replies held and the Requests kept, laid end to end in the order they
/// came, each kind in its own part of the bytes, and how many faces are marked as owing
/// ([`OwesMark`]) and how many Requests are kept, read with no lock.
pub(super) struct DebtLog {
    ledger: wz_platform::os::Mutex<Ledger>,
    owing: AtomicUsize,
    /// How many Requests are kept and not let go of: what a look with no lock reads first.
    kept: AtomicUsize,
    bytes: UnsafeCell<[u8; LOG_BYTES]>,
}

// SAFETY: the bytes are written only under the lock, where no entry lies yet or at a head's flags,
// and read under the lock or, for a Request lent, past it: a Request lent is let go of by no one
// but its lender, nothing of the kept Requests' part moves while one is lent, and the replies'
// part, which moves under the lock, lies apart from it.
unsafe impl Sync for DebtLog {}

/// A Request kept, lent to its dispatch: its bytes stay where they lie until it is let go of, as
/// this is dropped.
pub(super) struct LentRequest<'s> {
    log: &'s DebtLog,
    at: usize,
    /// The Request's key, resolved as it was read.
    pub(super) key: &'s str,
    /// The Request's bytes as its frame held them.
    pub(super) wire: &'s [u8],
    /// Whether it came on the reliable channel.
    pub(super) reliable: bool,
    /// The priority of the frame it came in.
    pub(super) priority: Priority,
}

impl Drop for LentRequest<'_> {
    fn drop(&mut self) {
        let mut ledger = self.log.ledger.lock();
        self.log.let_go(&mut ledger, self.at);
        ledger.lent = ledger.lent.saturating_sub(1);
    }
}

impl DebtLog {
    /// Nothing owed and nothing kept, made in `at` field by field, so the log is never whole in a
    /// frame.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The log is not moved from `at` until it is dropped there.
    pub(super) unsafe fn init_at(at: core::ptr::NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once; the lock's value is written in the
        // place the mutex hands back before it is taken.
        unsafe {
            addr_of_mut!((*at).owing).write(AtomicUsize::new(0));
            addr_of_mut!((*at).kept).write(AtomicUsize::new(0));
            addr_of_mut!((*at).bytes).write_bytes(0, 1);
            wz_platform::os::mutex_in(
                core::ptr::NonNull::new_unchecked(addr_of_mut!((*at).ledger)),
                |place: &mut MaybeUninit<Ledger>| {
                    place.write(Ledger {
                        kept_used: 0,
                        lent: 0,
                        replies: 0,
                        reply_bytes: 0,
                        unheld: 0,
                        expired: 0,
                        refused: 0,
                        stale: 0,
                    })
                },
            );
        }
    }

    fn base(&self) -> *mut u8 {
        self.bytes.get().cast::<u8>()
    }

    /// The head of the entry at `at`, read under the lock.
    fn head(&self, at: usize) -> Head {
        let mut head = [0; HEAD];
        // SAFETY: `at` is the start of an entry written under the lock the caller holds, whose
        // head lies inside the bytes; nothing writes it outside the lock.
        unsafe {
            core::ptr::copy_nonoverlapping(self.base().add(at), head.as_mut_ptr(), HEAD);
        }
        Head::of(&head)
    }

    /// Write `head` at `at`, under the lock.
    fn set_head(&self, at: usize, head: &Head) {
        // SAFETY: `at` is the start of an entry inside the bytes, under the lock the caller holds;
        // a lend reads the Request's key and wire past its head, never the head itself.
        unsafe {
            core::ptr::copy_nonoverlapping(head.bytes().as_ptr(), self.base().add(at), HEAD);
        }
    }

    /// The entries from `from` to `end` under the lock, each with where it starts, in the order
    /// they came.
    fn entries(&self, from: usize, end: usize) -> impl Iterator<Item = (usize, Head)> + '_ {
        let mut at = from;
        core::iter::from_fn(move || {
            if at.saturating_add(HEAD) > end {
                return None;
            }
            let head = self.head(at);
            let this = at;
            at = at.saturating_add(head.len());
            Some((this, head))
        })
    }

    /// Move the entries from `from` to `end` that `keep` keeps down over those it does not, in
    /// their order, under the lock with nothing among them lent: where the entries kept now end.
    fn close_up(&self, from: usize, end: usize, mut keep: impl FnMut(&Head) -> bool) -> usize {
        let (mut at, mut to) = (from, from);
        while at.saturating_add(HEAD) <= end {
            let head = self.head(at);
            let len = head.len();
            if keep(&head) {
                if to != at {
                    // SAFETY: both ranges lie inside the bytes, under the lock, with nothing of
                    // them lent.
                    unsafe { core::ptr::copy(self.base().add(at), self.base().add(to), len) };
                }
                to = to.saturating_add(len);
            }
            at = at.saturating_add(len);
        }
        to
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

    /// The address of the reply whose entry starts at `at`, under the lock.
    fn address(&self, at: usize) -> Address {
        // SAFETY: `at` is the start of a reply's entry under the lock the caller holds, whose
        // address was written whole past its head by `Self::hold` and moved only as bytes since.
        unsafe {
            core::ptr::read_unaligned(self.base().add(at.saturating_add(HEAD)).cast::<Address>())
        }
    }

    /// The oldest reply held for place `at`: where its entry starts, and its head.
    fn oldest_at(&self, ledger: &Ledger, at: usize) -> Option<(usize, Head)> {
        self.entries(REPLIES_AT, ledger.replies_end())
            .find(|(_, head)| usize::from(head.place) == at)
    }

    /// Hold a reply to the query `to` names, which `write` writes into the free bytes it is
    /// handed, `mark` the mark of the face of its place: whether it is held. Refused and counted
    /// ([`Self::unheld`]) where the part holds as many replies as it has heads for or `write`
    /// wrote nothing (the reply does not fit the bytes left, or is not written from its parts).
    pub(super) fn hold(
        &self,
        to: UnsentFinal,
        mark: &OwesMark,
        write: impl FnOnce(&mut [u8]) -> Option<WrittenReply>,
    ) -> bool {
        let mut ledger = self.ledger.lock();
        let start = ledger.replies_end();
        let room = REPLY_BYTES.saturating_sub(ledger.reply_bytes);
        let written = if ledger.replies < caps::MAX_PENDING_REPLIES {
            // SAFETY: the bytes past the last reply's entry hold no entry, and those a head, an
            // address and `room` take lie inside the replies' part (`LOG_BYTES`); they are written
            // under the lock, and no lend reaches the replies' part.
            let free = unsafe {
                core::slice::from_raw_parts_mut(
                    self.base().add(start.saturating_add(HEAD + ADDRESS)),
                    room,
                )
            };
            write(free).filter(|written| written.len <= room)
        } else {
            None
        };
        let Some((written, second)) =
            written.and_then(|written| Some((written, u32::try_from(written.len).ok()?)))
        else {
            ledger.unheld = ledger.unheld.saturating_add(1);
            return false;
        };
        self.set_head(
            start,
            &Head {
                place: u16::try_from(to.place()).unwrap_or(u16::MAX),
                link: 0,
                first: ADDRESS_LEN,
                second,
                flags: 0,
                priority: 0,
            },
        );
        // SAFETY: the address lies past the head just written, inside the replies' part, under the
        // lock.
        unsafe {
            core::ptr::write_unaligned(
                self.base()
                    .add(start.saturating_add(HEAD))
                    .cast::<Address>(),
                Address { to, written },
            );
        }
        ledger.replies = ledger.replies.saturating_add(1);
        ledger.reply_bytes = ledger.reply_bytes.saturating_add(written.len);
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
        let ledger = self.ledger.lock();
        self.entries(REPLIES_AT, ledger.replies_end())
            .any(|(at, _)| self.address(at).to.same_query(of))
    }

    /// The query the oldest reply held for place `at` answers.
    pub(super) fn first_at(&self, at: usize) -> Option<UnsentFinal> {
        let ledger = self.ledger.lock();
        let (start, _) = self.oldest_at(&ledger, at)?;
        Some(self.address(start).to)
    }

    /// Hand `send` the oldest reply held for place `at` where it still answers the query `of`
    /// names (`Self::first_at`), what its writer said of it and its bytes, and let go of it unless
    /// it found no room: what came of it, `None` where the oldest is another's. `mark`, the mark of
    /// the place's face, holds replies no more once the place's last leaves. `spent`: it is sent
    /// past its wait, and counted ([`Self::expired`]) once it leaves. Made under the place's send
    /// place, which every holder of a reply for it holds too; `send` takes no lock but the link's
    /// own.
    pub(super) fn send_first_at(
        &self,
        at: usize,
        mark: &OwesMark,
        of: &UnsentFinal,
        spent: bool,
        send: impl FnOnce(&WrittenReply, &[u8]) -> Sent,
    ) -> Option<Sent> {
        let mut ledger = self.ledger.lock();
        let (start, head) = self.oldest_at(&ledger, at)?;
        let address = self.address(start);
        if !address.to.same_query(of) {
            return None;
        }
        // SAFETY: the reply's message lies past its head and address inside the replies' part,
        // read under the lock, which every move of the part holds.
        let bytes = unsafe {
            core::slice::from_raw_parts(
                self.base()
                    .add(start.saturating_add(HEAD + ADDRESS))
                    .cast_const(),
                address.written.len,
            )
        };
        let sent = send(&address.written, bytes);
        if sent != Sent::NoRoom {
            self.set_head(
                start,
                &Head {
                    flags: FREE,
                    ..head
                },
            );
            let end = ledger.replies_end();
            self.close_up(start, end, |head| head.flags & FREE == 0);
            ledger.replies = ledger.replies.saturating_sub(1);
            ledger.reply_bytes = ledger.reply_bytes.saturating_sub(address.written.len);
            if self.oldest_at(&ledger, at).is_none() {
                self.unmarked(mark.0.fetch_and(!REPLIES, Ordering::AcqRel), REPLIES);
            }
        }
        if spent && sent == Sent::Took {
            ledger.expired = ledger.expired.saturating_add(1);
        }
        Some(sent)
    }

    /// Count an answer the session had no place to hold outside the log, a refused Request's Final
    /// a link's row had no place for, as a reply the log refuses is ([`Self::unheld`]).
    pub(super) fn count_unheld(&self) {
        let mut ledger = self.ledger.lock();
        ledger.unheld = ledger.unheld.saturating_add(1);
    }

    /// Count an answer owed outside the log, a Final left in its query's row or in its face's, sent
    /// past its wait for room, as one of the log's is ([`Self::expired`]).
    pub(super) fn count_expired(&self) {
        let mut ledger = self.ledger.lock();
        ledger.expired = ledger.expired.saturating_add(1);
    }

    /// How many answers found no place: replies refused to their callbacks for want of a head
    /// or the bytes, and refused Requests' Finals a link's row had no place for.
    #[cfg(test)]
    pub(super) fn unheld(&self) -> u64 {
        self.ledger.lock().unheld
    }

    /// How many answers were sent past their wait, left to the session's expiry policy: the
    /// log's and those counted from outside it (`Self::count_expired`).
    #[cfg(test)]
    pub(super) fn expired(&self) -> u64 {
        self.ledger.lock().expired
    }

    /// Whether any Request is kept: what a look asks first, with no lock.
    pub(super) fn keeps_any(&self) -> bool {
        self.kept.load(Ordering::Acquire) > 0
    }

    /// Whether a Request is kept for place `at` while it holds the link `link` names.
    pub(super) fn holds_at(&self, at: usize, link: u16) -> bool {
        if !self.keeps_any() {
            return false;
        }
        let ledger = self.ledger.lock();
        self.entries(0, ledger.kept_used).any(|(_, head)| {
            head.flags & FREE == 0 && usize::from(head.place) == at && head.link == link
        })
    }

    /// Whether a read may hand one more Request to be kept, whatever its bytes: the Requests kept,
    /// and those let go of whose bytes are not taken back yet, take a batch or less. Those let go
    /// of and those of a link `live` names no more are taken back first, while none is lent, so
    /// bytes no Request holds stop no read.
    pub(super) fn takes_another(&self, live: impl Fn(usize, u16) -> bool) -> bool {
        if !self.keeps_any() {
            return true;
        }
        let mut ledger = self.ledger.lock();
        if ledger.kept_used > BATCH && ledger.lent == 0 {
            self.move_down(&mut ledger, &live);
        }
        ledger.kept_used <= BATCH
    }

    /// Keep the Request `wire` that came from `from`, its key resolved as `key`, behind those kept
    /// before it: whether it is kept. Where its bytes do not fit, and no Request is lent, those let
    /// go of and those of a link `live` names no more are taken back first, the second counted
    /// stale. Refused, and counted, where it fits even so nowhere: one handed past a read told to
    /// stop (`Self::takes_another`), or one whose key is longer than any the log is sized for.
    pub(super) fn keep(
        &self,
        from: Origin,
        key: &str,
        wire: &[u8],
        live: impl Fn(usize, u16) -> bool,
    ) -> bool {
        let Origin {
            at,
            link,
            reliable,
            priority,
        } = from;
        let (Ok(place), Ok(first), Ok(second)) = (
            u16::try_from(at),
            u16::try_from(key.len()),
            u32::try_from(wire.len()),
        ) else {
            let mut ledger = self.ledger.lock();
            ledger.refused = ledger.refused.saturating_add(1);
            return false;
        };
        let head = Head {
            place,
            link,
            first,
            second,
            flags: if reliable { RELIABLE } else { 0 },
            priority: priority.wire_byte(),
        };
        let len = head.len();
        let mut ledger = self.ledger.lock();
        if ledger.kept_used.saturating_add(len) > KEPT_BYTES && ledger.lent == 0 {
            self.move_down(&mut ledger, &live);
        }
        if ledger.kept_used.saturating_add(len) > KEPT_BYTES {
            ledger.refused = ledger.refused.saturating_add(1);
            return false;
        }
        let start = ledger.kept_used;
        self.set_head(start, &head);
        // SAFETY: the bytes from `start` on hold no Request (`kept_used` ends the last), and lie
        // inside the kept Requests' part (checked above); they are written under the lock.
        unsafe {
            let body = self.base().add(start.saturating_add(HEAD));
            core::ptr::copy_nonoverlapping(key.as_ptr(), body, key.len());
            core::ptr::copy_nonoverlapping(wire.as_ptr(), body.add(key.len()), wire.len());
        }
        ledger.kept_used = start.saturating_add(len);
        self.kept.fetch_add(1, Ordering::AcqRel);
        true
    }

    /// Lend the first Request kept for place `at` while it holds the link `link` names, letting go
    /// of each Request of the place's earlier links found before it, counted stale. `None` where
    /// the place has none, or its first is lent already.
    pub(super) fn lend_first(&self, at: usize, link: u16) -> Option<LentRequest<'_>> {
        if !self.keeps_any() {
            return None;
        }
        let mut ledger = self.ledger.lock();
        let mut first = None;
        let mut stale = 0usize;
        for (start, head) in self.entries(0, ledger.kept_used) {
            if head.flags & FREE != 0 || usize::from(head.place) != at {
                continue;
            }
            if head.link != link {
                if head.flags & LENT == 0 {
                    stale = stale.saturating_add(1);
                    self.set_head(
                        start,
                        &Head {
                            flags: head.flags | FREE,
                            ..head
                        },
                    );
                }
                continue;
            }
            first = Some((start, head));
            break;
        }
        if stale > 0 {
            ledger.stale = ledger
                .stale
                .saturating_add(u64::try_from(stale).unwrap_or(u64::MAX));
            self.kept.fetch_sub(stale, Ordering::AcqRel);
        }
        let (start, head) = first?;
        if head.flags & LENT != 0 {
            return None;
        }
        self.set_head(
            start,
            &Head {
                flags: head.flags | LENT,
                ..head
            },
        );
        ledger.lent = ledger.lent.saturating_add(1);
        let key_len = usize::from(head.first);
        let wire_len = head.len().saturating_sub(HEAD + key_len);
        // SAFETY: the Request lies inside the kept Requests' part, written under the lock, and is
        // lent now: no one writes its key and wire, nor moves them, until the lend is dropped.
        let (key, wire) = unsafe {
            let body = self.base().add(start.saturating_add(HEAD)).cast_const();
            (
                core::slice::from_raw_parts(body, key_len),
                core::slice::from_raw_parts(body.add(key_len), wire_len),
            )
        };
        Some(LentRequest {
            log: self,
            at: start,
            key: core::str::from_utf8(key).unwrap_or_default(),
            wire,
            reliable: head.flags & RELIABLE != 0,
            priority: priority_of(head.priority),
        })
    }

    /// Let go of the Request at `start`, under the lock: its bytes are taken back by the next move
    /// down, at once where none is kept after it.
    fn let_go(&self, ledger: &mut Ledger, start: usize) {
        let head = self.head(start);
        self.set_head(
            start,
            &Head {
                flags: (head.flags | FREE) & !LENT,
                ..head
            },
        );
        self.kept.fetch_sub(1, Ordering::AcqRel);
        if start.saturating_add(head.len()) == ledger.kept_used {
            ledger.kept_used = start;
        }
        if self.kept.load(Ordering::Acquire) == 0 {
            ledger.kept_used = 0;
        }
    }

    /// Move the Requests still kept down over those let go of and those of a link `live` names no
    /// more, the second counted stale, under the lock while none is lent.
    fn move_down(&self, ledger: &mut Ledger, live: &impl Fn(usize, u16) -> bool) {
        let stale = &mut ledger.stale;
        let kept = &self.kept;
        ledger.kept_used = self.close_up(0, ledger.kept_used, |head| {
            if head.flags & FREE != 0 {
                return false;
            }
            let alive = live(usize::from(head.place), head.link);
            if !alive {
                *stale = stale.saturating_add(1);
                kept.fetch_sub(1, Ordering::AcqRel);
            }
            alive
        });
    }

    /// How many Requests were refused for want of room among those kept.
    #[cfg(test)]
    pub(super) fn refused(&self) -> u64 {
        self.ledger.lock().refused
    }

    /// How many Requests kept were let go of undispatched, their link gone.
    #[cfg(test)]
    pub(super) fn stale(&self) -> u64 {
        self.ledger.lock().stale
    }
}

/// Whether a face's place owes its link answers the reader had no room for, read with no lock by
/// what looks for the faces that owe (the read's own stop, the senders' walk of the places): the
/// one owner of that fact, so the store keeps no place of its own to find them by. The low bit
/// ([`FINAL`]) marks the Final of a refused Request its send place keeps (`direct::RowSend`), set
/// and cleared under that place; the next ([`REPLIES`]) marks replies the store holds for the
/// face, set and cleared under the store's lock. The bits above them count the Finals marked, so a
/// clear made with what was seen before the place was held ([`Self::clear_final`]) never clears
/// a mark made after it, whose Final lies in another link's parts.
pub(super) struct OwesMark(AtomicUsize);

/// The bit of a face's mark set while its send place keeps a refused Request's Final.
const FINAL: usize = 1;
/// The bit of a face's mark set while the store holds a reply for the face.
const REPLIES: usize = 2;
/// Every bit that says the face owes something.
const OWES: usize = FINAL | REPLIES;
/// Where the count of the Finals marked starts.
const COUNT_SHIFT: u32 = 2;

impl OwesMark {
    /// Nothing owed.
    pub(super) const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    /// Whether the face owes anything: a Final its place keeps, one its last link's parts took
    /// with them, which the next holder of the place settles, or a reply the store holds.
    pub(super) fn owes(&self) -> bool {
        self.0.load(Ordering::Acquire) & OWES != 0
    }

    /// Whether the face's send place keeps a refused Request's Final it has not sent: what stops
    /// the read of a link until it is sent (`Session::reads_stop_for_room`).
    pub(super) fn holds_final(&self) -> bool {
        self.0.load(Ordering::Acquire) & FINAL != 0
    }

    /// Whether the store holds a reply for the face: what a send to it asks before it looks in
    /// the store.
    pub(super) fn holds_replies(&self) -> bool {
        self.0.load(Ordering::Acquire) & REPLIES != 0
    }

    /// The mark as it is now, for a later [`Self::clear_final`] of it.
    pub(super) fn seen(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }

    /// Mark a Final kept, by the holder of the face's send place as it puts one there: the mark
    /// before.
    fn set_final(&self) -> usize {
        let made = self
            .0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |was| {
                Some(
                    ((((was >> COUNT_SHIFT).wrapping_add(1)) << COUNT_SHIFT) | (was & REPLIES))
                        | FINAL,
                )
            });
        // The closure never refuses, so both arms hold the mark before it.
        let (Ok(was) | Err(was)) = made;
        was
    }

    /// Clear the Final's mark if it is still the one `seen` names, whatever the store did with
    /// the replies' since: the mark before, where this call cleared it.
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

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::sample::QosLevel;
    use wz_session_core::stats::NetworkStatsClass;

    /// The most bytes one held reply takes: the bytes every reply held shares.
    const HELD_REPLY_BYTES: usize = REPLY_BYTES;

    /// The bytes the replies held share hold one reply of the largest payload the session sends,
    /// with its key, its encoding's schema and its other fields beside it. Turned red by storage
    /// sized by a bound that leaves out the payload or a part of the head.
    #[test]
    fn the_held_bytes_hold_one_reply_of_the_largest_the_session_sends() {
        let head = caps::MAX_KEYEXPR_BYTES + caps::MAX_ENCODING_SCHEMA_BYTES + 128;
        assert_eq!(HELD_REPLY_BYTES, caps::MAX_REPLY_PAYLOAD_BYTES + head);
    }

    /// A store made in a box, as the engine's place makes it.
    fn store() -> alloc::boxed::Box<DebtLog> {
        let mut place = alloc::boxed::Box::<DebtLog>::new_uninit();
        // SAFETY: the box's place is valid and aligned for a store, holds nothing, and the store
        // stays in it.
        unsafe {
            DebtLog::init_at(core::ptr::NonNull::from(&mut *place).cast());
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
        let sent = owed.send_first_at(3, &three, &first, false, |written, bytes| {
            seen = Some((written.len, bytes.first().copied()));
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert_eq!(seen, Some((2, Some(0xa1))), "the first held leaves first");
        assert!(three.holds_replies(), "a reply of the place is still held");
        let sent = owed.send_first_at(3, &three, &first, false, |_, _| Sent::NoRoom);
        assert_eq!(sent, Some(Sent::NoRoom));
        assert!(owed.holds_for(&first), "the reply with no room stays");
        assert_eq!(
            owed.send_first_at(3, &three, &other, false, |_, _| Sent::Took),
            None,
            "the oldest of the place is another query's"
        );
        let sent = owed.send_first_at(3, &three, &first, false, |written, bytes| {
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
            owed.send_first_at(4, &four, &other, true, |_, _| Sent::Gone),
            Some(Sent::Gone)
        );
        assert!(
            !four.owes() && !owed.owing_any(),
            "a reply whose session is gone is let go of"
        );
        assert_eq!(owed.expired(), 0, "one let go of is not sent past its wait");
        assert!(owed.hold(other, &four, reply(1, 0xb2)));
        assert_eq!(
            owed.send_first_at(4, &four, &other, true, |_, _| Sent::Took),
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
            owed.send_first_at(4, &four, &other, false, |_, _| Sent::Took),
            Some(Sent::Took),
            "the middle reply leaves"
        );
        let mut seen = alloc::vec::Vec::new();
        for _ in 0..2 {
            let sent = owed.send_first_at(3, &three, &first, false, |written, bytes| {
                seen.push((written.len, bytes.to_vec()));
                Sent::NoRoom
            });
            assert_eq!(sent, Some(Sent::NoRoom));
            let _ = owed.send_first_at(3, &three, &first, false, |_, _| Sent::Took);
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
            owed.send_first_at(3, &one, &to, false, |_, _| Sent::Took),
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

    /// A Request of place `at` and link `link`, on the channel and at the priority given.
    fn from(at: usize, link: u16, reliable: bool, priority: Priority) -> Origin {
        Origin {
            at,
            link,
            reliable,
            priority,
        }
    }

    /// Always live.
    fn live(_: usize, _: u16) -> bool {
        true
    }

    /// Requests are lent in the order they came, each place's apart, with their key, bytes,
    /// channel and priority as kept; one lent is not lent twice; one let go of is not lent again.
    /// Turned red by a lend out of order, one of another place's Request, or a field read back
    /// other than it was kept.
    #[test]
    fn kept_requests_are_lent_in_their_order_each_place_apart() {
        let kept = store();
        assert!(!kept.keeps_any(), "CONTROL: none kept");
        assert!(kept.keep(from(1, 7, true, Priority::DataHigh), "a/1", b"one", live));
        assert!(kept.keep(from(2, 7, false, Priority::Data), "b/1", b"two", live));
        assert!(kept.keep(
            from(1, 7, false, Priority::Background),
            "a/2",
            b"three",
            live
        ));
        assert!(kept.holds_at(1, 7) && kept.holds_at(2, 7));
        assert!(!kept.holds_at(1, 8), "another link of the place holds none");
        let first = kept.lend_first(1, 7).expect("the first of place 1");
        assert_eq!(
            (first.key, first.wire, first.reliable, first.priority),
            ("a/1", &b"one"[..], true, Priority::DataHigh)
        );
        assert!(kept.lend_first(1, 7).is_none(), "the first is lent already");
        drop(first);
        let second = kept.lend_first(1, 7).expect("the next of place 1");
        assert_eq!(
            (second.key, second.wire, second.reliable, second.priority),
            ("a/2", &b"three"[..], false, Priority::Background)
        );
        drop(second);
        assert!(!kept.holds_at(1, 7), "place 1 holds none");
        let other = kept.lend_first(2, 7).expect("place 2's");
        assert_eq!((other.key, other.wire), ("b/1", &b"two"[..]));
        drop(other);
        assert!(!kept.keeps_any(), "every one let go of");
    }

    /// A Request past the bytes left is refused and counted, and the bytes of those let go of are
    /// taken back for the next once none is lent, but not while one is. Turned red by a Request kept
    /// past the store, a refusal not counted, or bytes taken back under a lend.
    #[test]
    fn a_request_past_the_bytes_left_is_refused_until_bytes_are_let_go_of() {
        let kept = store();
        let wire = [0x5a; 64];
        let fits = KEPT_BYTES / (HEAD + 1 + wire.len());
        for _ in 0..fits {
            assert!(kept.keep(from(1, 1, true, Priority::Data), "k", &wire, live));
        }
        assert!(
            !kept.keep(from(1, 1, true, Priority::Data), "k", &wire, live),
            "past the bytes"
        );
        assert_eq!(kept.refused(), 1, "the refusal is counted");
        let lent = kept.lend_first(1, 1).expect("the first");
        let next = kept.lend_first(1, 1);
        assert!(next.is_none(), "CONTROL: the first is lent");
        drop(lent);
        let held = kept.lend_first(1, 1).expect("the second, lent");
        assert!(
            !kept.keep(from(2, 1, true, Priority::Data), "k", &wire, live),
            "nothing moves while one is lent"
        );
        drop(held);
        assert!(
            kept.keep(from(2, 1, true, Priority::Data), "k", &wire, live),
            "the bytes of those let go of are taken back"
        );
    }

    /// A read may hand another Request while the Requests kept take a batch or less, and one of the
    /// most bytes handed then is kept; past a batch it may not, until the bytes past it are let go
    /// of. Turned red by a store whose room past its batch holds no Request of the most bytes, or
    /// by a read let on past a batch.
    #[test]
    fn a_read_hands_another_while_a_batch_or_less_is_kept_and_the_most_then_fits() {
        let kept = store();
        assert!(kept.takes_another(live), "CONTROL: none kept");
        let wire = [0x5a; 64];
        for _ in 0..BATCH / (HEAD + 1 + wire.len()) {
            assert!(kept.keep(from(1, 1, true, Priority::Data), "k", &wire, live));
        }
        assert!(kept.takes_another(live), "a batch or less kept");
        let key = "k".repeat(caps::MAX_KEYEXPR_BYTES);
        let most = alloc::vec![0xa5; REQUEST_MOST - HEAD - key.len()];
        assert!(
            kept.keep(from(2, 1, true, Priority::Data), &key, &most, live),
            "a Request of the most bytes is kept past a batch"
        );
        assert!(!kept.takes_another(live), "past a batch");
        drop(kept.lend_first(2, 1).expect("the Request past the batch"));
        assert!(
            kept.takes_another(live),
            "the bytes past the batch let go of"
        );
        assert_eq!(kept.refused(), 0, "none refused");
    }

    /// A Request of a link its place holds no more is let go of undispatched and counted stale:
    /// as the place's next link lends its first, and as the bytes are taken back. Turned red by a
    /// Request lent to a link that did not read it, or one let go of uncounted.
    #[test]
    fn a_request_of_a_link_gone_is_let_go_of_as_stale() {
        let kept = store();
        assert!(kept.keep(from(1, 1, true, Priority::Data), "old", b"w", live));
        assert!(kept.keep(from(1, 2, true, Priority::Data), "new", b"w", live));
        let lent = kept.lend_first(1, 2).expect("the new link's");
        assert_eq!(lent.key, "new");
        assert_eq!(kept.stale(), 1, "the old link's let go of");
        drop(lent);
        assert!(!kept.keeps_any());
        let wire = [0; 32];
        assert!(kept.keep(from(3, 1, true, Priority::Data), "k", &wire, live));
        let fits = (KEPT_BYTES - (HEAD + 1 + wire.len())) / (HEAD + 1 + wire.len());
        for _ in 0..fits {
            assert!(kept.keep(from(4, 1, true, Priority::Data), "k", &wire, live));
        }
        assert!(
            kept.keep(
                from(4, 1, true, Priority::Data),
                "k",
                &wire,
                |place, _| place != 3
            ),
            "the gone link's bytes are taken back"
        );
        assert_eq!(kept.stale(), 2, "and counted stale");
    }

    /// The log's two parts hold their own: the kept Requests' part full to its last byte leaves a
    /// reply of every byte of the replies' part held beside it, and replies held and let go of
    /// while a Request is lent move down without reaching it, the lent Request's bytes read whole
    /// after they moved. The CONTROL is the reply held in a log that keeps nothing. Turned red by
    /// a replies' part that starts inside the kept Requests' (`REPLIES_AT` short of `KEPT_BYTES`),
    /// whose reply then lies over the last Request's bytes, or by a reply's move that takes
    /// another reply's bytes for its own.
    #[test]
    fn replies_and_kept_requests_each_keep_their_own_part_of_the_log() {
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        let other = UnsentFinal::of(1, 9, 4, QosLevel::DEFAULT);
        let control = store();
        assert!(
            control.hold(to, &OwesMark::new(), reply(HELD_REPLY_BYTES, 0x11)),
            "CONTROL"
        );
        let log = store();
        let (three, four) = (OwesMark::new(), OwesMark::new());
        let wire = [0x5a; 64];
        let each = HEAD + 1 + wire.len();
        let fill = (KEPT_BYTES - each) / each;
        for _ in 0..fill {
            assert!(log.keep(from(1, 1, true, Priority::Data), "k", &wire, live));
        }
        let last = alloc::vec![0xb7; KEPT_BYTES - fill * each - HEAD - 1];
        assert!(
            log.keep(from(2, 1, true, Priority::Data), "l", &last, live),
            "a Request to the part's last byte"
        );
        assert!(
            !log.keep(from(2, 1, true, Priority::Data), "l", &[], live),
            "the part is full"
        );
        assert!(
            log.hold(to, &three, reply(HELD_REPLY_BYTES, 0x11)),
            "a reply of every byte of its part beside the full kept Requests"
        );
        let lent = log.lend_first(2, 1).expect("the last Request");
        assert_eq!(lent.wire, &last[..], "the last Request's bytes as kept");
        assert_eq!(
            log.send_first_at(3, &three, &to, false, |_, _| Sent::Took),
            Some(Sent::Took)
        );
        assert!(log.hold(to, &three, reply(5, 0xa1)));
        assert!(log.hold(other, &four, reply(6, 0xb1)));
        assert_eq!(
            log.send_first_at(3, &three, &to, false, |_, _| Sent::Took),
            Some(Sent::Took),
            "the first reply leaves and the next moves down"
        );
        assert_eq!(lent.wire, &last[..], "the lent Request's bytes stay");
        let mut seen = None;
        let sent = log.send_first_at(4, &four, &other, false, |written, bytes| {
            seen = Some((written.len, bytes.to_vec()));
            Sent::Took
        });
        assert_eq!(sent, Some(Sent::Took));
        assert_eq!(
            seen,
            Some((6, alloc::vec![0xb1; 6])),
            "the moved reply's own bytes"
        );
        drop(lent);
        assert!(!three.owes() && !four.owes() && !log.owing_any());
    }
}
