// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which links a write was not taken by, and why the first of them did not take it, kept for the
//! thread that made the write until the door that answers it takes it ([`take`]).
//!
//! A write answers one failure for all the links it went to, and the failure names neither the link
//! nor the number its stack gave. Each link that fails the write is noted as it does
//! ([`on_link`]), and a write that is answered as sent after all lets what was noted go
//! ([`forget`]). Only a failure writes here: a write every link takes reads and writes nothing.
//!
//! The number of a datagram its stack refused is known to the link's driver alone, which leaves it
//! for the write that is failing ([`send_refused`]).

use core::sync::atomic::{AtomicBool, Ordering};

use crate::atomic64::AtomicU64;

use wz_platform::os::ThreadWords;

use crate::link::{LinkCause, LinkCauseKind};

/// The words of a thread that hold one note of 64 bits.
const WORDS: usize = size_of::<u64>().div_ceil(size_of::<usize>());

/// The links a thread's write was not taken by.
static FAILED: ThreadWords<WORDS> = ThreadWords::new();

/// Why the stack under a thread's last failed send refused it, until the write reads it.
static REFUSED: ThreadWords<WORDS> = ThreadWords::new();

/// The words of a thread that hold the record its door keeps of its last call that failed.
pub const RECORD_WORDS: usize = 16usize.div_ceil(size_of::<usize>());

/// The door's record of each thread's last call that failed, laid as the door lays it, zero for none.
static RECORD: ThreadWords<RECORD_WORDS> = ThreadWords::new();

/// Whether anything was noted on any thread of the process: until it is, no thread's notes are read
/// around a callback.
static ANY: AtomicBool = AtomicBool::new(false);

/// The links one write was not taken by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteFailure {
    /// How many links and groups did not take it, at most `u16::MAX`.
    pub links: u16,
    /// The slot the first of them is numbered by, `None` where none names it.
    pub slot: Option<u8>,
    /// Why the first of them did not take it.
    pub cause: LinkCause,
}

impl WriteFailure {
    /// The note as 64 bits, never zero: `links` is at least one.
    fn to_bits(self) -> u64 {
        let slot = self.slot.unwrap_or(u8::MAX);
        (u64::from(self.links) << 48)
            | (u64::from(slot) << 40)
            | (u64::from(self.cause.kind.code()) << 32)
            | u64::from(self.cause.native.cast_unsigned())
    }

    /// The note [`Self::to_bits`] wrote, `None` for zero.
    fn from_bits(bits: u64) -> Option<Self> {
        let [n0, n1, n2, n3, kind, slot, l0, l1] = bits.to_le_bytes();
        let links = u16::from_le_bytes([l0, l1]);
        (links != 0).then(|| Self {
            links,
            slot: (slot != u8::MAX).then_some(slot),
            cause: LinkCause::new(
                LinkCauseKind::from_code(kind).unwrap_or(LinkCauseKind::Other),
                i32::from_le_bytes([n0, n1, n2, n3]),
            ),
        })
    }
}

/// `bits` in the words of a thread.
fn words_of(bits: u64) -> [usize; WORDS] {
    let mut words = [0; WORDS];
    for (word, bytes) in words.iter_mut().zip(bits.to_ne_bytes().as_chunks().0) {
        *word = usize::from_ne_bytes(*bytes);
    }
    words
}

/// The bits [`words_of`] laid.
fn bits_of(words: [usize; WORDS]) -> u64 {
    let mut bits = [0; size_of::<u64>()];
    for (bytes, word) in bits.as_chunks_mut().0.iter_mut().zip(words) {
        *bytes = word.to_ne_bytes();
    }
    u64::from_ne_bytes(bits)
}

/// Keep `bits` in `place`. A thread the host gives no place keeps nothing: its write is answered
/// with the cause its failure has by itself.
fn keep(place: &ThreadWords<WORDS>, bits: u64) {
    let _ = place.write(words_of(bits));
    mark_noted();
}

/// What `place` keeps of the calling thread, which keeps nothing after.
fn take_from(place: &ThreadWords<WORDS>) -> u64 {
    let bits = bits_of(place.read());
    if bits != 0 {
        let _ = place.write([0; WORDS]);
    }
    bits
}

/// The stack under a link of the calling thread refused a send for `cause`.
#[cold]
#[inline(never)]
pub fn send_refused(cause: LinkCause) {
    keep(&REFUSED, cause.to_bits());
}

/// Why the stack under a link refused the calling thread's last failed send
/// ([`send_refused`]), told once; `None` where no stack said why.
#[cold]
pub fn refusal() -> Option<LinkCause> {
    LinkCause::from_bits(take_from(&REFUSED))
}

/// Set in [`REFUSED`] beside the cause of a datagram its place gives up as one there was no room for,
/// though its stack refused it for a reason of its own: a bit no cause's word holds.
const GIVEN_UP: u64 = 1 << 62;

/// The place of the calling thread's send gives up, as it does one for want of room, the datagram a
/// stack just refused: [`no_room`] keeps what the stack said.
#[cold]
#[inline(never)]
pub fn gave_up() {
    let refused = bits_of(REFUSED.read());
    if refused != 0 {
        keep(&REFUSED, refused | GIVEN_UP);
    }
}

/// A send of the calling thread found no room on its link: what [`refusal`] tells it by, with what
/// its stack said where it was `asked`. What a stack refused another send for is no longer told.
#[cold]
#[inline(never)]
pub fn no_room(asked: bool) {
    let refused = bits_of(REFUSED.read());
    let full = LinkCause::from_bits(refused)
        .is_some_and(|cause| matches!(cause.kind, LinkCauseKind::SendRoom));
    if !(asked && (full || refused & GIVEN_UP != 0)) {
        send_refused(LinkCause::new(LinkCauseKind::SendRoom, 0));
    }
}

/// The link `slot` names did not take the calling thread's write, for `cause`: counted, and kept as
/// the write's where it is the first.
#[cold]
#[inline(never)]
pub fn on_link(slot: Option<u8>, cause: LinkCause) {
    let first = WriteFailure::from_bits(bits_of(FAILED.read())).unwrap_or(WriteFailure {
        links: 0,
        slot,
        cause,
    });
    let links = first.links.saturating_add(1);
    keep(&FAILED, WriteFailure { links, ..first }.to_bits());
}

/// The links that did not take the write the calling thread just made, `None` where none was noted;
/// told once.
#[cold]
pub fn take() -> Option<WriteFailure> {
    WriteFailure::from_bits(take_from(&FAILED))
}

/// The link of a session that ended last, of those that came up: what a write made with no link left
/// is told ([`Self::on_write`]). Its session tells it as it carries out the link's end; no write a
/// link takes reads it.
pub struct LastEnd(AtomicU64);

impl LastEnd {
    /// No link has ended.
    pub const fn none() -> Self {
        Self(AtomicU64::new(0))
    }

    /// The link `slot` names ended for `cause`.
    #[cold]
    #[inline(never)]
    pub fn tell(&self, slot: Option<u8>, cause: LinkCause) {
        let links = 1;
        let told = WriteFailure { links, slot, cause };
        self.0.store(told.to_bits(), Ordering::Relaxed);
    }

    /// Why the last link ended if it was of the slot `slot`, `None` where it was another's or its
    /// end stated no cause.
    #[cold]
    pub fn of_slot(&self, slot: Option<u8>) -> Option<LinkCause> {
        WriteFailure::from_bits(self.0.load(Ordering::Relaxed))
            .filter(|told| told.slot == slot && told.cause.is_stated())
            .map(|told| told.cause)
    }

    /// The calling thread's write found no link of the session's: noted ([`on_link`]) as the last
    /// one ended, and not at all where none has.
    #[cold]
    #[inline(never)]
    pub fn on_write(&self) {
        if let Some(told) = WriteFailure::from_bits(self.0.load(Ordering::Relaxed)) {
            on_link(told.slot, told.cause);
        }
    }
}

/// The calling thread's write is answered as sent: what was noted of it is no failure's.
#[cold]
#[inline(never)]
pub fn forget() {
    take_from(&FAILED);
}

/// Whether anything was noted on any thread of the process: here, or in a record its door keeps
/// beside these notes ([`mark_noted`]).
#[inline(always)]
pub fn any_noted() -> bool {
    ANY.load(Ordering::Relaxed)
}

/// A door kept a record of a failure on a thread, which [`any_noted`] tells from now on: the one
/// flag a callback's start reads.
pub fn mark_noted() {
    ANY.store(true, Ordering::Relaxed);
}

/// Whether the calling thread's write noted a link that did not take it, which no door told yet.
#[cold]
#[inline(never)]
pub fn noted() -> bool {
    bits_of(FAILED.read()) != 0
}

/// The calling thread's record, as its door laid it.
pub fn record() -> [usize; RECORD_WORDS] {
    RECORD.read()
}

/// The calling thread's record as `words`, written only where it is another: a thread on which
/// nothing failed takes no place of its own for it.
pub fn set_record(words: [usize; RECORD_WORDS]) {
    if RECORD.read() != words {
        let _ = RECORD.write(words);
    }
}

/// What a thread's notes held as a callback of the program's began ([`set_aside`]).
#[derive(Clone, Copy, Debug)]
pub struct Aside(u64);

/// What a thread had as a callback began: its record, and what a write that is still being made
/// noted of its links.
struct Before {
    record: [usize; RECORD_WORDS],
    write: Aside,
}

/// Run `call`, a call into the program, with nothing noted and no record on its thread, and put back
/// what the thread had. While no call of the process has failed nothing is read of the thread.
#[inline(always)]
pub fn in_callback<R>(call: impl FnOnce() -> R) -> R {
    let before = if any_noted() {
        all_aside()
    } else {
        Before {
            record: [0; RECORD_WORDS],
            write: Aside(0),
        }
    };
    let answer = call();
    if any_noted() {
        all_back(before);
    }
    answer
}

/// What the calling thread has, which reads as none until [`all_back`].
#[cold]
#[inline(never)]
fn all_aside() -> Before {
    Before {
        record: record_aside(),
        write: set_aside(),
    }
}

/// What the calling thread had, as `before` kept it.
#[cold]
#[inline(never)]
fn all_back(before: Before) {
    set_record(before.record);
    put_back(before.write);
}

/// The calling thread's record, which reads as none after.
#[cold]
#[inline(never)]
pub fn record_aside() -> [usize; RECORD_WORDS] {
    let record = record();
    set_record([0; RECORD_WORDS]);
    record
}

/// `record` as the calling thread's again, with no link of a write noted: a callback returned that
/// was called outside any.
#[cold]
#[inline(never)]
pub fn record_back(record: [usize; RECORD_WORDS]) {
    set_record(record);
    forget();
}

/// The calling thread's notes, kept from the calls a callback of the program's makes: they read as
/// none until [`put_back`].
#[cold]
#[inline(never)]
pub fn set_aside() -> Aside {
    Aside(take_from(&FAILED))
}

/// The calling thread's notes as they were before the callback.
#[cold]
#[inline(never)]
pub fn put_back(before: Aside) {
    if bits_of(FAILED.read()) != before.0 {
        keep(&FAILED, before.0);
    }
}

/// Give the host the places of the notes back.
///
/// # Safety
/// The library's image is being unloaded: nothing of it runs, and nothing runs after.
pub unsafe fn let_go_at_unload() {
    // SAFETY: the caller's.
    unsafe {
        FAILED.let_go();
        REFUSED.let_go();
        RECORD.let_go();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESET: LinkCause = LinkCause::new(LinkCauseKind::Reset, 104);
    const ROOM: LinkCause = LinkCause::new(LinkCauseKind::SendRoom, 0);

    /// The first link a write was not taken by is told with its cause, beside how many there were,
    /// once; a write answered as sent leaves none; and what a callback's calls do meets nothing of
    /// the write it runs in. In a build of one thread the notes are the image's, so the four are one
    /// test. Turned red by a later link kept over the first, by a note told twice, by one a write
    /// answered as sent leaves, by a callback that reads or loses the write's, and by a send that found
    /// no room told for what a stack refused another for.
    #[test]
    fn a_write_tells_the_first_link_that_failed_and_how_many() {
        forget();
        assert_eq!(take(), None);
        on_link(Some(3), RESET);
        on_link(None, ROOM);
        let told = WriteFailure {
            links: 2,
            slot: Some(3),
            cause: RESET,
        };
        assert_eq!(take(), Some(told));
        assert_eq!(take(), None, "told once");

        on_link(None, ROOM);
        forget();
        assert_eq!(take(), None, "the write was answered as sent");

        assert!(!noted());
        on_link(Some(0), ROOM);
        assert!(noted());
        let before = set_aside();
        assert!(!noted());
        on_link(Some(9), RESET);
        put_back(before);
        set_record([7; RECORD_WORDS]);
        let answer = in_callback(|| {
            assert_eq!(take(), None, "a callback starts with none");
            assert_eq!(record(), [0; RECORD_WORDS]);
            on_link(Some(9), RESET);
            set_record([9; RECORD_WORDS]);
            5
        });
        assert_eq!(answer, 5);
        assert_eq!(record(), [7; RECORD_WORDS]);
        set_record([0; RECORD_WORDS]);
        assert_eq!(
            take(),
            Some(WriteFailure {
                links: 1,
                slot: Some(0),
                cause: ROOM,
            })
        );

        assert_eq!(refusal(), None);
        send_refused(LinkCause::new(LinkCauseKind::Other, -1));
        assert_eq!(refusal(), Some(LinkCause::new(LinkCauseKind::Other, -1)));
        assert_eq!(refusal(), None, "told once");

        let full = LinkCause::new(LinkCauseKind::SendRoom, 11);
        for (said, given_up, asked, told) in [
            (None, true, true, ROOM),
            (Some(RESET), false, true, ROOM),
            (Some(RESET), true, true, RESET),
            (Some(RESET), true, false, ROOM),
            (Some(full), false, true, full),
            (Some(full), true, false, ROOM),
        ] {
            if let Some(said) = said {
                send_refused(said);
            }
            if given_up {
                gave_up();
            }
            no_room(asked);
            assert_eq!(refusal(), Some(told), "{said:?}, {given_up}, {asked}");
        }
    }

    /// A write with no link left is told the end of the last one that came up, and one that names a
    /// slot that end only where it was that slot's. Turned red by an earlier end kept over a later
    /// one, and by another slot's end told as its own.
    #[test]
    fn a_write_with_no_link_left_is_told_the_last_end() {
        let ends = LastEnd::none();
        forget();
        ends.on_write();
        assert_eq!(take(), None, "no link has ended");
        assert_eq!(ends.of_slot(None), None);
        ends.tell(None, ROOM);
        ends.tell(Some(3), RESET);
        ends.on_write();
        let told = WriteFailure {
            links: 1,
            slot: Some(3),
            cause: RESET,
        };
        assert_eq!(take(), Some(told));
        assert_eq!(ends.of_slot(Some(3)), Some(RESET));
        assert_eq!(ends.of_slot(Some(4)), None);
        ends.tell(Some(3), LinkCause::UNSTATED);
        assert_eq!(ends.of_slot(Some(3)), None, "its end stated no cause");
    }

    /// Every note reads back as it was written: a number of either sign, each kind, a slot at each
    /// end of the numbering and none, and a count that stands at its bound. Turned red by a field
    /// laid over another's bits.
    #[test]
    fn a_note_reads_back_as_it_was_written() {
        for kind in LinkCauseKind::ALL {
            for native in [0, 1, -1, i32::MIN, i32::MAX] {
                for slot in [None, Some(0), Some(63)] {
                    let note = WriteFailure {
                        links: u16::MAX,
                        slot,
                        cause: LinkCause::new(kind, native),
                    };
                    let bits = bits_of(words_of(note.to_bits()));
                    assert_eq!(WriteFailure::from_bits(bits), Some(note));
                }
            }
        }
        assert_eq!(WriteFailure::from_bits(0), None);
    }
}
