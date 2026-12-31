// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The puts written for whoever sends on a place of the faces next ([`LaidPuts`]): a ring with any
//! number of writers and one reader, none of which waits for another. A droppable put another thread's
//! hold of the place keeps out past its wait is written here whole (`Session::lay_put`), and the next to
//! take the place sends it ahead of its own, a send or the session's reader, whom the holder wakes as it
//! lets go: so a holder the system runs no more keeps no other thread out. A put longer than a batch
//! may not leave before its link was told the end of the declarations it is told as it comes up, whose
//! peer may join no fragments and end the link at a gap seen before the first Final: such a put, and
//! every put after it on that link, is written here too (`Session::keep_put`) and leaves once that end
//! did.
//!
//! It is the claim and publish ring of Agrona's many-producer buffer: a writer claims a row and its
//! bytes by one compare-and-swap of the ring's one word, writes them, and publishes the row; the
//! reader takes the published rows in the order they were claimed. A row claimed and not published yet
//! is passed by, as its writer has not answered: whatever that writer or one it told of its put lays
//! after is claimed after. The order of what is taken is so the order in which the puts were made, for
//! each thread and for threads that wait for each other.
//!
//! The one reader is who holds the place of a link. Threads that let go of the puts of a link that went
//! may do so beside each other and beside it, as each put is taken by one of them. A writer that finds the
//! session over once it published takes its put back ([`LaidRow::take_back`]) where the reader has not
//! taken it, so each put is answered by one of the two.

use crate::atomic::portable::{AtomicU32, AtomicU64};
use crate::atomic::Ordering;
use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use wz_session_core::qos::Priority;
use wz_session_core::session_actions::WrittenPut;
use wz_session_core::unsent_replies::MESSAGE_HEAD;

/// The puts a place's ring holds at most.
pub(super) const PUT_ROWS: usize = 64;
/// The bytes those puts share: one value of 65,535 bytes with its head, or as many shorter ones as
/// that holds.
pub(super) const PUT_BYTES: usize = 65_535 + MESSAGE_HEAD;

/// Whether a put of `len` bytes with its head is one no ring of the build ever has the bytes for.
#[cfg(wz_keeps_puts)]
pub(super) const fn past_every_ring(len: usize) -> bool {
    len > PUT_BYTES
}

/// The bits of a byte offset in the ring's word.
const AT_BITS: u32 = 20;
/// The bits of a row's count, which runs on past the rows.
const COUNT_BITS: u32 = 12;
const AT_MASK: u64 = (1 << AT_BITS) - 1;
const COUNT_MASK: u64 = (1 << COUNT_BITS) - 1;

const _: () = {
    assert!(PUT_BYTES < 1 << AT_BITS, "an offset names every byte");
    assert!(
        (1usize << COUNT_BITS).is_multiple_of(PUT_ROWS),
        "a count runs over whole rounds of the rows"
    );
    assert!(
        2 * PUT_ROWS <= 1 << COUNT_BITS,
        "a full ring differs from an empty one"
    );
    assert!(2 * (AT_BITS + COUNT_BITS) == u64::BITS);
};

/// The ring's word read: the rows from `head` to `tail` are claimed, and the bytes from `from` to
/// `to`, past the ring's end where `to` is no further than `from`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Span {
    head: u64,
    tail: u64,
    from: usize,
    to: usize,
}

impl Span {
    const fn of(word: u64) -> Self {
        Self {
            head: word & COUNT_MASK,
            tail: (word >> COUNT_BITS) & COUNT_MASK,
            from: ((word >> (2 * COUNT_BITS)) & AT_MASK) as usize,
            to: ((word >> (2 * COUNT_BITS + AT_BITS)) & AT_MASK) as usize,
        }
    }

    const fn word(self) -> u64 {
        self.head
            | (self.tail << COUNT_BITS)
            | ((self.from as u64) << (2 * COUNT_BITS))
            | ((self.to as u64) << (2 * COUNT_BITS + AT_BITS))
    }

    const fn rows(self) -> usize {
        (self.tail.wrapping_sub(self.head) & COUNT_MASK) as usize
    }

    /// The span with `len` bytes more claimed in one row past the last, and where they start: `None`
    /// where no row or no run of so many bytes is free.
    fn claimed(self, len: usize) -> Option<(Self, usize)> {
        let rows = self.rows();
        if len == 0 || rows >= PUT_ROWS {
            return None;
        }
        let (from, start) = if rows == 0 {
            (0, 0)
        } else if self.to > self.from {
            if len <= PUT_BYTES.saturating_sub(self.to) {
                (self.from, self.to)
            } else {
                (self.from, 0)
            }
        } else {
            (self.from, self.to)
        };
        let to = start.checked_add(len)?;
        let most = if rows == 0 || start > from {
            PUT_BYTES
        } else {
            from
        };
        (to <= most).then_some((
            Self {
                tail: self.tail.wrapping_add(1) & COUNT_MASK,
                from,
                to,
                ..self
            },
            start,
        ))
    }

    /// The span with its first row, which ends at `end`, let go of.
    const fn passed(self, end: usize) -> Self {
        Self {
            head: self.head.wrapping_add(1) & COUNT_MASK,
            from: end,
            ..self
        }
    }
}

/// The bits of a row's state that say what it holds; the rounds of the row are counted past them, so a
/// writer that names its put by the state it published names no put another writer lays there after.
const HOLDS: u32 = 0b11;
/// One round of a row.
const ROUND: u32 = HOLDS + 1;
/// A row no put lies in, or one claimed whose writer has not published it.
const EMPTY: u32 = 0;
/// A put lies in the row, for the reader to take.
const READY: u32 = 1;
/// The reader has the row's put in hand.
const TAKEN: u32 = 2;
/// The row's put is no one's any more: the reader lets the row go once it is the first.
const VOID: u32 = 3;

/// The priorities whose first put the link had no room for: the puts of one priority leave in the order
/// they were laid, and none of them holds back another priority's.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Priorities(u8);

impl Priorities {
    pub(super) const NONE: Self = Self(0);

    pub(super) const fn has(self, priority: Priority) -> bool {
        self.0 & (1 << priority as u8) != 0
    }

    pub(super) fn add(&mut self, priority: Priority) {
        self.0 |= 1 << priority as u8;
    }

    pub(super) const fn any(self) -> bool {
        self.0 != 0
    }
}

/// A put laid.
#[derive(Clone, Copy)]
pub(super) struct LaidPut {
    /// The generation of the link, or of the group's join, it was made for.
    pub(super) generation: u64,
    /// How many replies had been held for the place as it was made, which leave before it.
    pub(super) behind: u32,
    /// The name of its caller's sends, zero for none, under which its link may keep a chain of it no send
    /// goes on with.
    pub(super) sender: u64,
    /// Whether its link was offered it, and had no room: its rules admitted it then.
    pub(super) offered: bool,
    /// What its writer said of it.
    pub(super) written: WrittenPut,
}

struct Row {
    state: AtomicU32,
    /// Where the row's bytes start and end.
    at: UnsafeCell<(u32, u32)>,
    put: UnsafeCell<MaybeUninit<LaidPut>>,
}

/// The ring of one place. Memory of all zero bytes is a ring that holds none.
pub(super) struct LaidPuts {
    word: AtomicU64,
    rows: [Row; PUT_ROWS],
    bytes: UnsafeCell<[u8; PUT_BYTES]>,
}

// SAFETY: a row's cells and its bytes are its writer's from the claim to the publish, which one thread
// alone makes, and the reader's from there until the row is let go of; the word and the row's state
// order each hand over.
unsafe impl Sync for LaidPuts {}

// SAFETY: a word of no rows, rows that are empty, and plain bytes are each all zero.
unsafe impl wz_session_core::bounded::ZeroEmpty for LaidPuts {}

impl Row {
    fn holds(&self) -> u32 {
        self.state.load(Ordering::Acquire) & HOLDS
    }

    /// Have the row hold `to` in the round it is in, by the one thread it is in the hand of.
    fn set(&self, to: u32) -> u32 {
        let state = (self.state.load(Ordering::Relaxed) & !HOLDS) | to;
        self.state.store(state, Ordering::Release);
        state
    }

    /// Have the row, which stands at `state`, hold `to`: whether it stood so.
    fn turn(&self, state: u32, to: u32) -> bool {
        let to = (state & !HOLDS) | to;
        self.state
            .compare_exchange(state, to, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

impl LaidPuts {
    fn row(&self, count: u64) -> &Row {
        // SAFETY: a remainder by the count of the rows is the place of one of them.
        unsafe { self.rows.get_unchecked(count as usize % PUT_ROWS) }
    }

    /// Claim a row and `len` bytes for a put to be written there: `None` where the ring has none.
    pub(super) fn claim(&self, len: usize) -> Option<Claim<'_>> {
        // One let go of by its writer has no reader to come for its room.
        self.pass_void();
        let mut word = self.word.load(Ordering::Acquire);
        loop {
            let span = Span::of(word);
            let (next, start) = span.claimed(len)?;
            // Nothing of a claim is read off the ring but its word, so one that finds the word as it
            // was, whatever went between, claims what is free.
            match self.word.compare_exchange_weak(
                word,
                next.word(),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    let row = self.row(span.tail);
                    // SAFETY: the claim made the row and its bytes this writer's.
                    unsafe { *row.at.get() = (start as u32, next.to as u32) };
                    return Some(Claim {
                        ring: self,
                        row,
                        start,
                        len,
                    });
                }
                Err(now) => word = now,
            }
        }
    }

    /// The first put published whose priority is none of `past`, in the reader's hand until it says what
    /// became of it ([`InHand::sent`]); one let go of with nothing said stays where it lies.
    pub(super) fn first(&self, past: Priorities) -> Option<InHand<'_>> {
        self.pass_void();
        // The rows are looked at as far as this read of the word names them, so of two puts one of
        // which was published before the other was claimed the first is found whenever the second is.
        let span = Span::of(self.word.load(Ordering::Acquire));
        let mut count = span.head;
        while count != span.tail {
            let row = self.row(count);
            let state = row.state.load(Ordering::Acquire);
            if state & HOLDS == READY && row.turn(state, TAKEN) {
                let taken = InHand {
                    ring: self,
                    row,
                    sent: false,
                };
                if !past.has(taken.put().written.send.priority) {
                    return Some(taken);
                }
            }
            count = count.wrapping_add(1) & COUNT_MASK;
        }
        None
    }

    /// Whether a put lies in the ring published, or one is in hand.
    pub(super) fn holds_any(&self) -> bool {
        let span = Span::of(self.word.load(Ordering::Acquire));
        let mut count = span.head;
        while count != span.tail {
            if matches!(self.row(count).holds(), READY | TAKEN) {
                return true;
            }
            count = count.wrapping_add(1) & COUNT_MASK;
        }
        false
    }

    /// Let go of the first rows whose puts are no one's any more.
    fn pass_void(&self) {
        loop {
            let span = Span::of(self.word.load(Ordering::Acquire));
            if span.rows() == 0 {
                return;
            }
            let row = self.row(span.head);
            let state = row.state.load(Ordering::Acquire);
            // The row goes on to its next round by one thread's hand, and only as the first row: one of
            // this round is passed nowhere else.
            let next = (state.wrapping_add(ROUND) & !HOLDS) | EMPTY;
            let passes = state & HOLDS == VOID
                && row
                    .state
                    .compare_exchange(state, next, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok();
            if !passes {
                return;
            }
            // SAFETY: no writer claims the row until the head moves past it below.
            let end = unsafe { (*row.at.get()).1 } as usize;
            // Writers move the tail beside this, so the head moves by the word as it is found.
            let _ = self
                .word
                .try_update(Ordering::AcqRel, Ordering::Acquire, |word| {
                    Some(Span::of(word).passed(end).word())
                });
        }
    }

    /// The `len` bytes from `start`.
    ///
    /// # Safety
    /// They are a claim's, held by the caller, and lent to nothing else meanwhile.
    #[allow(clippy::mut_from_ref)]
    unsafe fn bytes_mut(&self, start: usize, len: usize) -> &mut [u8] {
        // SAFETY: a claim lies within the ring's bytes (`Span::claimed`), and is the caller's alone.
        unsafe { core::slice::from_raw_parts_mut(self.bytes.get().cast::<u8>().add(start), len) }
    }
}

/// A row and its bytes a writer claimed. Let go of unpublished it leaves nothing for the reader but the
/// room to pass.
pub(super) struct Claim<'r> {
    ring: &'r LaidPuts,
    row: &'r Row,
    start: usize,
    len: usize,
}

impl<'r> Claim<'r> {
    /// The bytes to write.
    pub(super) fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the claim is held here alone, and its bytes lent for its own borrow.
        unsafe { self.ring.bytes_mut(self.start, self.len) }
    }

    /// Publish the put written, whose bytes are the first `put.written.len` of the claim's.
    #[cfg(any(wz_lays_puts, test))]
    pub(super) fn publish(self, put: LaidPut) -> LaidRow<'r> {
        let row = self.row;
        let state = self.leave(put);
        LaidRow { row, state }
    }

    /// [`Self::publish`] by a writer that never takes its put back: what the row's state was made.
    pub(super) fn leave(self, put: LaidPut) -> u32 {
        debug_assert!(put.written.len <= self.len, "no more than was claimed");
        let row = self.row;
        // SAFETY: the row is this writer's until its state is stored below.
        unsafe { (*row.put.get()).write(put) };
        let state = row.set(READY);
        core::mem::forget(self);
        state
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.row.set(VOID);
    }
}

/// The room of a ring lent to the writer of one put, who learns its length as it writes it.
pub(super) struct PutRoom<'o, 'r> {
    pub(super) ring: &'r LaidPuts,
    pub(super) claim: &'o mut Option<Claim<'r>>,
}

impl<'o> PutRoom<'o, '_> {
    /// `len` bytes to write, `None` where the ring has no room for them.
    pub(super) fn of(self, len: usize) -> Option<&'o mut [u8]> {
        Some(self.claim.insert(self.ring.claim(len)?).bytes())
    }
}

/// A put published, as its writer names it: the row and what its state was made.
#[cfg(any(wz_lays_puts, test))]
pub(super) struct LaidRow<'r> {
    row: &'r Row,
    state: u32,
}

#[cfg(any(wz_lays_puts, test))]
impl LaidRow<'_> {
    /// Take the put back: whether the reader had not taken it, so its writer answers for it.
    pub(super) fn take_back(self) -> bool {
        self.row.turn(self.state, VOID)
    }
}

/// The first put of the ring, in the reader's hand.
pub(super) struct InHand<'r> {
    ring: &'r LaidPuts,
    row: &'r Row,
    sent: bool,
}

impl InHand<'_> {
    pub(super) fn put(&self) -> LaidPut {
        // SAFETY: the row was published, which wrote it, and is the reader's while it is in hand.
        unsafe { (*self.row.put.get()).assume_init() }
    }

    pub(super) fn bytes(&self) -> &[u8] {
        // SAFETY: as above; the writer let go of the bytes as it published the row.
        unsafe {
            let (start, end) = *self.row.at.get();
            let len = self
                .put()
                .written
                .len
                .min(end.saturating_sub(start) as usize);
            core::slice::from_raw_parts(self.ring.bytes.get().cast::<u8>().add(start as usize), len)
        }
    }

    /// The put's link was offered it and had no room ([`LaidPut::offered`]).
    pub(super) fn note_offered(&mut self) {
        // SAFETY: the row is the reader's while it is in hand, and this borrow of the hand is the one.
        unsafe { (*self.row.put.get()).assume_init_mut() }.offered = true;
    }

    /// The put is no longer the ring's: it left, or its link is gone.
    pub(super) fn sent(mut self) {
        self.sent = true;
    }
}

impl Drop for InHand<'_> {
    fn drop(&mut self) {
        self.row.set(if self.sent { VOID } else { READY });
        if self.sent {
            self.ring.pass_void();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use wz_session_core::sample::QosLevel;
    use wz_session_core::session_actions::SendAs;

    fn ring() -> Box<LaidPuts> {
        // SAFETY: a ring of all zero bytes holds none (`ZeroEmpty`).
        unsafe { Box::<LaidPuts>::new_zeroed().assume_init() }
    }

    fn put_of(len: usize) -> LaidPut {
        LaidPut {
            generation: 1,
            behind: 0,
            sender: 0,
            offered: false,
            written: WrittenPut {
                len,
                send: SendAs {
                    reliable: true,
                    express: false,
                    priority: Priority::Data,
                },
                qos: QosLevel::DEFAULT,
            },
        }
    }

    /// Lay a put of `len` bytes, each `byte`: whether the ring had room for it.
    fn lay(ring: &LaidPuts, len: usize, byte: u8) -> bool {
        let Some(mut claim) = ring.claim(len) else {
            return false;
        };
        claim.bytes().fill(byte);
        let _ = claim.publish(put_of(len));
        true
    }

    /// Take the first put: the byte it is made of and its length, every byte of it that one.
    fn take(ring: &LaidPuts) -> Option<(u8, usize)> {
        let first = ring.first(Priorities::NONE)?;
        assert_eq!(first.put().generation, 1, "the link it was laid for");
        let bytes = first.bytes();
        let byte = *bytes.first()?;
        assert!(bytes.iter().all(|of| *of == byte), "one put's bytes alone");
        let taken = (byte, bytes.len());
        first.sent();
        Some(taken)
    }

    /// Puts are taken in the order they were laid, whole, over many rounds of the rows and bytes, those
    /// whose bytes did not fit before the ring's end laid from its start. CONTROL: a round that did.
    /// Turned red by a claim over bytes a put still lies in (`Span::claimed`), or by bytes let go of
    /// other than the first row's (`Span::passed`).
    #[test]
    fn puts_are_taken_whole_in_the_order_they_were_laid() {
        let ring = ring();
        let (mut laid, mut taken) = (0u32, 0u32);
        let mut from_the_start = 0;
        let len = |n: u32| 1 + (n as usize * 7_919) % (PUT_BYTES / 3);
        while taken < 5_000 {
            while lay(&ring, len(laid), laid as u8) {
                let span = Span::of(ring.word.load(Ordering::Relaxed));
                from_the_start += usize::from(span.rows() > 1 && span.to <= span.from);
                laid += 1;
            }
            assert!(ring.holds_any());
            for _ in 0..=taken % 3 {
                if taken < laid {
                    assert_eq!(take(&ring), Some((taken as u8, len(taken))));
                    taken += 1;
                }
            }
        }
        assert!(from_the_start > 0, "CONTROL: a put laid from the start");
        while taken < laid {
            assert_eq!(take(&ring), Some((taken as u8, len(taken))));
            taken += 1;
        }
        assert_eq!(take(&ring), None);
        assert!(!ring.holds_any());
    }

    /// The ring takes one put of all its bytes and as many as its rows, and no more, and a put of no
    /// bytes not at all; what is refused leaves it as it was. Turned red by a bound off by one.
    #[test]
    fn a_full_ring_takes_no_more_and_an_empty_one_takes_its_most() {
        let ring = ring();
        assert!(!lay(&ring, 0, 1), "no bytes");
        assert!(!lay(&ring, PUT_BYTES + 1, 1), "past every byte");
        assert!(lay(&ring, PUT_BYTES, 1), "every byte");
        assert!(!lay(&ring, 1, 2), "no byte is free");
        assert_eq!(take(&ring), Some((1, PUT_BYTES)));
        for n in 0..PUT_ROWS {
            assert!(lay(&ring, 1, n as u8), "row {n}");
        }
        assert!(!lay(&ring, 1, 0xff), "no row is free");
        for n in 0..PUT_ROWS {
            assert_eq!(take(&ring), Some((n as u8, 1)));
        }
        assert_eq!(take(&ring), None);
    }

    /// A put in hand that is not sent stays the first; one claimed and not published yet is passed by
    /// and taken once it is; one let go of unpublished, or taken back, is no one's, and its room comes
    /// back. Turned red by a reader that stops at an unpublished row, that loses a put it kept, or that
    /// never lets a void row go (`LaidPuts::pass_void`), or by a put taken back in place of another
    /// laid in its row since (`ROUND`).
    #[test]
    fn a_row_unpublished_kept_or_taken_back_holds_no_other_up() {
        let ring = ring();
        let mut slow = ring.claim(1).expect("the ring is empty");
        slow.bytes().fill(1);
        assert!(!ring.holds_any(), "nothing is published");
        assert!(lay(&ring, 1, 2));
        drop(
            ring.first(Priorities::NONE)
                .expect("the put behind the claim"),
        );
        assert_eq!(take(&ring), Some((2, 1)), "kept, it is the first still");
        let _ = slow.publish(put_of(1));
        assert_eq!(take(&ring), Some((1, 1)));
        for _ in 0..2 * PUT_ROWS {
            drop(ring.claim(PUT_BYTES).expect("the room came back"));
            assert_eq!(take(&ring), None);
            let mut claim = ring.claim(1).expect("the room came back");
            claim.bytes().fill(3);
            assert!(claim.publish(put_of(1)).take_back());
            assert_eq!(take(&ring), None);
        }
        let mut claim = ring.claim(1).expect("the room came back");
        claim.bytes().fill(4);
        let row = claim.publish(put_of(1));
        assert_eq!(take(&ring), Some((4, 1)));
        for _ in 1..PUT_ROWS {
            assert!(lay(&ring, 1, 5));
            assert_eq!(take(&ring), Some((5, 1)));
        }
        assert!(lay(&ring, 1, 6), "another put in the row of the first");
        assert!(!row.take_back(), "the reader took it");
        assert_eq!(take(&ring), Some((6, 1)));
    }

    /// The orders of writers and the reader, searched by the model checker.
    #[cfg(feature = "model")]
    mod searches {
        use super::*;
        use wz_host_sync::model::{check, scope};

        /// Two writers beside the reader: every put is taken once, each writer's in the order it laid
        /// them, in every order of the three. Turned red by a row handed over with a relaxed state, by a
        /// reader that reads the word anew at each row (`LaidPuts::first`), or by a head moved over
        /// another's claim.
        #[test]
        fn each_writers_puts_are_taken_once_in_its_order() {
            check(|| {
                let ring = ring();
                let mut seen = alloc::vec::Vec::<u8>::new();
                scope(|threads| {
                    let one = threads.spawn(|| assert!(lay(&ring, 1, 10) && lay(&ring, 2, 11)));
                    let other = threads.spawn(|| assert!(lay(&ring, 3, 20)));
                    seen.extend(take(&ring).map(|(byte, _)| byte));
                    seen.extend(take(&ring).map(|(byte, _)| byte));
                    one.join();
                    other.join();
                });
                while let Some((byte, _)) = take(&ring) {
                    seen.push(byte);
                }
                let ones: alloc::vec::Vec<u8> =
                    seen.iter().copied().filter(|byte| *byte < 20).collect();
                assert_eq!(ones, [10, 11], "{seen:?}");
                assert_eq!(seen.len(), 3, "{seen:?}");
            });
        }

        /// Two threads that let the puts of a link that went go take each once between them, and the room
        /// of all comes back. Turned red by a void row passed by both (`LaidPuts::pass_void`).
        #[test]
        fn two_that_let_puts_go_take_each_once_between_them() {
            check(|| {
                let ring = ring();
                assert!(lay(&ring, 1, 1) && lay(&ring, 1, 2));
                let all = || core::iter::from_fn(|| take(&ring)).count();
                let taken = scope(|threads| {
                    let other = threads.spawn(all);
                    all() + other.join()
                });
                assert_eq!(taken, 2);
                assert!(lay(&ring, PUT_BYTES, 3), "every byte came back");
            });
        }

        /// A put its writer takes back beside the reader is one of the two's, in every order. Turned red
        /// by a take that does not exclude the other.
        #[test]
        fn a_put_taken_back_beside_the_reader_is_one_of_theirs() {
            check(|| {
                let ring = ring();
                let mut taken = None;
                let back = scope(|threads| {
                    let writer = threads.spawn(|| {
                        let mut claim = ring.claim(1).expect("the ring is empty");
                        claim.bytes().fill(1);
                        claim.publish(put_of(1)).take_back()
                    });
                    taken = take(&ring);
                    writer.join()
                });
                let left = take(&ring);
                assert_eq!(left, None, "taken back or taken");
                assert_eq!(back, taken.is_none());
            });
        }
    }
}
