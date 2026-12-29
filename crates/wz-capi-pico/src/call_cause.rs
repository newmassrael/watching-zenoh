// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why the last call that failed on a thread failed (feature `call-cause`): one record for each
//! thread, which every export that answers a negative code writes and one that succeeds leaves as it
//! was.
//!
//! An export's answer is seen at its boundary ([`answered`]), where the code alone is known. What a
//! code does not say, the table that turned the refusal into that code says beside it
//! ([`because`]): it is kept on the thread until the boundary that answers the code takes it.
//!
//! The program's callback starts with no record, and what its thread had is put back once it
//! returns ([`in_callback`]), so a program reads the same whether a thread of the library or a step
//! of its own runs the callback.

use core::sync::atomic::{AtomicBool, Ordering};

use wz_platform::os::ThreadWords;
use wz_session_core::link::LinkCauseKind;

use crate::result::{
    ZResult, ZEXT_ERR_CLOSE_PENDING, ZEXT_ERR_SESSION_CLOSING, ZEXT_ERR_SESSION_NOT_STARTED,
    Z_ERR_ENTITY_UNKNOWN, Z_ERR_SESSION_CLOSED, Z_ERR_SYSTEM_OUT_OF_MEMORY,
    Z_ERR_TRANSPORT_TX_FAILED,
};

/// The parts of a record: its number, the links lost, the system's number, and the code, the kind
/// and the slot in one.
const PARTS: usize = 4;

/// The words of a thread that hold [`PARTS`] parts of 32 bits.
const WORDS: usize = (PARTS * size_of::<u32>()).div_ceil(size_of::<usize>());

/// Each thread's last failure.
static LAST: ThreadWords<WORDS> = ThreadWords::new();

/// What the code a thread is about to answer does not say, the number of its record unused.
static NOTED: ThreadWords<WORDS> = ThreadWords::new();

/// Whether a call failed on any thread of the process: until one has, no thread's record is read
/// around a callback.
static ANY: AtomicBool = AtomicBool::new(false);

/// What a refusal says beside its code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Why {
    pub(crate) kind: LinkCauseKind,
    /// The system's own number, 0 for none.
    pub(crate) native: i32,
    /// The links and groups that did not take a write.
    pub(crate) links_lost: u32,
    /// The first of them, `None` where none is told.
    pub(crate) slot: Option<u8>,
}

impl Why {
    /// `kind` with the system's number `native`.
    #[cfg(windows)]
    pub(crate) const fn with_native(kind: LinkCauseKind, native: i32) -> Self {
        let mut why = Self::of(kind);
        why.native = native;
        why
    }

    /// A kind with no number and no link.
    pub(crate) const fn of(kind: LinkCauseKind) -> Self {
        Self {
            kind,
            native: 0,
            links_lost: 0,
            slot: None,
        }
    }
}

/// A thread's record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    /// How many calls failed on the thread, wrapping.
    pub(crate) serial: u32,
    /// The code the last of them answered, 0 where none failed.
    pub(crate) result: ZResult,
    pub(crate) why: Why,
}

impl Failure {
    /// The words a thread keeps it in: all zero for the record of no failure, which is what a
    /// thread that never wrote its words reads.
    fn to_words(self) -> [usize; WORDS] {
        let [code] = self.result.to_ne_bytes();
        // The slot is kept inverted, so no slot, which has no number of its own, is zero.
        let slot = !self.why.slot.unwrap_or(u8::MAX);
        let parts = [
            self.serial,
            self.why.links_lost,
            u32::from_ne_bytes(self.why.native.to_ne_bytes()),
            u32::from_ne_bytes([code, self.why.kind.code(), slot, 0]),
        ];
        let mut words = [0; WORDS];
        for (word, parts) in words.iter_mut().zip(parts.chunks(PARTS.div_ceil(WORDS))) {
            let mut bytes = [0; size_of::<usize>()];
            for (into, part) in bytes.chunks_exact_mut(size_of::<u32>()).zip(parts) {
                into.copy_from_slice(&part.to_ne_bytes());
            }
            *word = usize::from_ne_bytes(bytes);
        }
        words
    }

    /// The record its words hold.
    fn of_words(words: [usize; WORDS]) -> Self {
        let mut parts = [0u32; PARTS];
        for (parts, word) in parts.chunks_mut(PARTS.div_ceil(WORDS)).zip(words) {
            let bytes = word.to_ne_bytes();
            for (part, from) in parts.iter_mut().zip(bytes.chunks_exact(size_of::<u32>())) {
                let mut whole = [0; size_of::<u32>()];
                whole.copy_from_slice(from);
                *part = u32::from_ne_bytes(whole);
            }
        }
        let [serial, links_lost, native, packed] = parts;
        let [code, kind, slot, _] = packed.to_ne_bytes();
        let slot = !slot;
        Self {
            serial,
            result: ZResult::from_ne_bytes([code]),
            why: Why {
                kind: LinkCauseKind::from_code(kind).unwrap_or(LinkCauseKind::Other),
                native: i32::from_ne_bytes(native.to_ne_bytes()),
                links_lost,
                slot: (slot != u8::MAX).then_some(slot),
            },
        }
    }
}

/// What an export answers, its failure written to the thread's record. A success costs the reading
/// of the code's sign.
#[inline(always)]
pub(crate) fn answered(code: ZResult) -> ZResult {
    if code < 0 {
        failed(code);
    }
    code
}

/// `code`, answered for the reason `why`, which the code does not say: the thread's record tells it
/// if the export that is running answers that code.
#[cold]
#[inline(never)]
pub(crate) fn because(code: ZResult, why: Why) -> ZResult {
    // A thread the system gives no place keeps no record either: its failures read as none.
    let _ = NOTED.write(
        Failure {
            serial: 0,
            result: code,
            why,
        }
        .to_words(),
    );
    code
}

/// An export answers `code`: the thread's next failure, for the reason noted with the code, or the
/// one the code has by itself.
#[cold]
#[inline(never)]
fn failed(code: ZResult) {
    let noted = Failure::of_words(NOTED.read());
    if noted.result != 0 {
        let _ = NOTED.write([0; WORDS]);
    }
    let why = if noted.result == code {
        noted.why
    } else {
        Why::of(kind_of(code))
    };
    let _ = LAST.write(
        Failure {
            serial: last().serial.wrapping_add(1),
            result: code,
            why,
        }
        .to_words(),
    );
    ANY.store(true, Ordering::Relaxed);
}

/// The kind a code has by itself: the one cause most of the calls that answer it share, and
/// `Unstated` for a code that says all there is.
fn kind_of(code: ZResult) -> LinkCauseKind {
    match code {
        Z_ERR_SYSTEM_OUT_OF_MEMORY => LinkCauseKind::NoMemory,
        Z_ERR_ENTITY_UNKNOWN => LinkCauseKind::StaleHandle,
        Z_ERR_SESSION_CLOSED
        | ZEXT_ERR_SESSION_NOT_STARTED
        | ZEXT_ERR_SESSION_CLOSING
        | ZEXT_ERR_CLOSE_PENDING => LinkCauseKind::WrongState,
        Z_ERR_TRANSPORT_TX_FAILED => LinkCauseKind::Other,
        _ => LinkCauseKind::Unstated,
    }
}

/// The calling thread's last failure.
pub(crate) fn last() -> Failure {
    Failure::of_words(LAST.read())
}

/// Run a callback of the program's with no failure on its thread's record, and put back what the
/// thread had. While no call of the process has failed nothing is read of the thread.
#[inline(always)]
pub(crate) fn in_callback(call: impl FnOnce()) {
    let before = if ANY.load(Ordering::Relaxed) {
        set_aside()
    } else {
        [0; WORDS]
    };
    call();
    if ANY.load(Ordering::Relaxed) {
        put_back(before);
    }
}

/// The calling thread's record, which reads as none after.
#[cold]
#[inline(never)]
fn set_aside() -> [usize; WORDS] {
    let before = LAST.read();
    put_back([0; WORDS]);
    before
}

/// The calling thread's record as `before`, written only where it is another: a thread on which
/// nothing failed takes no place of its own for it.
#[cold]
#[inline(never)]
fn put_back(before: [usize; WORDS]) {
    if LAST.read() != before {
        let _ = LAST.write(before);
    }
}

/// Give the host the places of the records back.
///
/// # Safety
/// The library's image is being unloaded: no export and no callback runs, and none runs after.
#[cfg(windows)]
pub(crate) unsafe fn let_go_at_unload() {
    // SAFETY: the caller's.
    unsafe {
        LAST.let_go();
        NOTED.let_go();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffi::{guarded, InCallback};
    use crate::result::{Z_EINVAL, Z_OK};

    /// A record keeps every part of a failure in a thread's words, the parts at their ends among
    /// them, and words no thread wrote read as no failure. Turned red by two parts in one place, a
    /// slot 0 read as none, or none read as a slot.
    #[test]
    fn a_failure_reads_back_as_it_was_written() {
        let none = Failure {
            serial: 0,
            result: 0,
            why: Why::of(LinkCauseKind::Unstated),
        };
        assert_eq!(Failure::of_words([0; WORDS]), none);
        assert_eq!(none.to_words(), [0; WORDS]);
        for (serial, native, links_lost, slot) in [
            (1, 0, 0, None),
            (u32::MAX, i32::MIN, 1, Some(0)),
            (7, -1, u32::MAX, Some(254)),
            (0, i32::MAX, 2, Some(9)),
        ] {
            let failure = Failure {
                serial,
                result: ZResult::MIN,
                why: Why {
                    kind: LinkCauseKind::Other,
                    native,
                    links_lost,
                    slot,
                },
            };
            assert_eq!(Failure::of_words(failure.to_words()), failure);
        }
    }

    /// An export that fails writes its code and counts it, one that succeeds or answers a positive
    /// number leaves the record as it was, and a thread's record is its own. Turned red by a
    /// success that clears the record, a failure not counted, or a record two threads share.
    #[test]
    fn a_failure_is_the_threads_own_and_a_success_leaves_it() {
        std::thread::spawn(|| {
            assert_eq!(last().result, 0, "a new thread failed nothing");
            assert_eq!(guarded(|| Z_EINVAL), Z_EINVAL);
            let first = last();
            assert_eq!((first.serial, first.result), (1, Z_EINVAL));
            assert_eq!(first.why, Why::of(LinkCauseKind::Unstated));
            assert_eq!(guarded(|| Z_OK), Z_OK);
            assert_eq!(guarded(|| 1), 1);
            assert_eq!(last(), first);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    assert_eq!(last().serial, 0);
                    guarded(|| Z_ERR_SESSION_CLOSED);
                    assert_eq!(last().why.kind, LinkCauseKind::WrongState);
                });
            });
            assert_eq!(last(), first);
            guarded(|| Z_EINVAL);
            assert_eq!(
                last().serial,
                2,
                "a second failure of the same code is another"
            );
        })
        .join()
        .unwrap();
    }

    /// What a table says beside a code is told of the export that answers that code, once: another
    /// code's failure does not take it, and neither does the next of the same code. Turned red by a
    /// reason kept past the export it was given in.
    #[test]
    fn a_reason_is_told_with_its_own_code_and_once() {
        std::thread::spawn(|| {
            let why = Why {
                kind: LinkCauseKind::SendRoom,
                native: 11,
                links_lost: 2,
                slot: Some(0),
            };
            let refuse = || guarded(|| because(Z_ERR_TRANSPORT_TX_FAILED, why));
            assert_eq!(refuse(), Z_ERR_TRANSPORT_TX_FAILED);
            assert_eq!(last().why, why);
            guarded(|| Z_ERR_TRANSPORT_TX_FAILED);
            assert_eq!(last().why, Why::of(LinkCauseKind::Other));
            guarded(|| {
                because(Z_ERR_TRANSPORT_TX_FAILED, why);
                Z_EINVAL
            });
            assert_eq!(last().why, Why::of(LinkCauseKind::Unstated));
            guarded(|| Z_ERR_TRANSPORT_TX_FAILED);
            assert_eq!(
                last().why,
                Why::of(LinkCauseKind::Other),
                "not the older reason"
            );
        })
        .join()
        .unwrap();
    }

    /// A callback starts with no failure, reads its own, and leaves the thread what it had before,
    /// nested ones too, and one on a thread that failed nothing leaves none. Turned red by a
    /// callback that reads the caller's failure, or whose failure outlives it.
    #[test]
    fn a_callback_reads_its_own_failures_and_leaves_the_threads() {
        std::thread::spawn(|| {
            InCallback::run(|| {
                guarded(|| Z_EINVAL);
                assert_eq!(last().serial, 1);
            });
            assert_eq!(last().serial, 0, "a callback's failure is not the thread's");
            guarded(|| Z_ERR_SESSION_CLOSED);
            let outside = last();
            InCallback::run(|| {
                assert_eq!(last().result, 0, "a callback starts with none");
                guarded(|| Z_EINVAL);
                let inside = last();
                InCallback::run(|| {
                    assert_eq!(last().result, 0);
                    guarded(|| Z_ERR_ENTITY_UNKNOWN);
                    assert_eq!(last().why.kind, LinkCauseKind::StaleHandle);
                });
                assert_eq!(last(), inside);
            });
            assert_eq!(last(), outside);
        })
        .join()
        .unwrap();
    }
}
