// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why the last call that failed on a thread failed (feature `call-cause`): one record for each
//! thread, which every export that answers a negative code writes and one that succeeds leaves as it
//! was.
//!
//! An export's answer is seen at its boundary (`answered`), where the code alone is known. What a
//! code does not say, the table that turned the refusal into that code says beside it
//! (`because`): it is kept on the thread until the boundary that answers the code takes it.
//!
//! The program's callback starts with no record, and what its thread had is put back once it
//! returns ([`write_failure::in_callback`]), so a program reads the same whether a thread of the
//! library or a step of its own runs the callback.

use wz_platform::os::ThreadWords;
use wz_session_core::link::LinkCauseKind;
use wz_session_core::transport_refusal::EndpointRefusal;
use wz_session_core::write_failure::{self, WriteFailure};

use crate::link_cause::zext_cause_kind_t;
use crate::result::{
    ZResult, ZEXT_ERR_CLOSE_PENDING, ZEXT_ERR_SESSION_CLOSING, ZEXT_ERR_SESSION_NOT_STARTED,
    Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_ENTITY_UNKNOWN, Z_ERR_SESSION_CLOSED,
    Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
};
use crate::sized::Out;

/// The parts of a record: its number, the links it failed on, the system's number, and the code, the kind
/// and the slot in one.
const PARTS: usize = 4;

/// The words of a thread that hold [`PARTS`] parts of 32 bits: each thread's last failure is the
/// record the session core keeps around every call into the program ([`write_failure::in_callback`]).
const WORDS: usize = write_failure::RECORD_WORDS;

/// How many parts a word holds, which leaves none of [`PARTS`] over.
const PER_WORD: usize = size_of::<usize>() / size_of::<u32>();
const _: () = assert!(PER_WORD * WORDS == PARTS);

/// What the code a thread is about to answer does not say, the number of its record unused.
static NOTED: ThreadWords<WORDS> = ThreadWords::new();

/// What a refusal says beside its code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Why {
    pub(crate) kind: LinkCauseKind,
    /// The system's own number, 0 for none.
    pub(crate) native: i32,
    /// The links and groups that did not take a write.
    pub(crate) links_failed: u32,
    /// The first of them, `None` where none is told.
    pub(crate) slot: Option<u8>,
}

impl Why {
    /// `kind` with the system's number `native`.
    #[cfg(any(
        windows,
        feature = "scout",
        feature = "scout-mcu",
        feature = "config-document",
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "tls-mbedtls"
    ))]
    pub(crate) const fn with_native(kind: LinkCauseKind, native: i32) -> Self {
        let mut why = Self::of(kind);
        why.native = native;
        why
    }

    /// The links a write failed on, as the engine noted them.
    pub(crate) const fn of_links(failed: WriteFailure) -> Self {
        Self {
            kind: failed.cause.kind,
            native: failed.cause.native,
            links_failed: failed.links as u32,
            slot: failed.slot,
        }
    }

    /// Why `refused`'s open came to no link, with the slot the links of the endpoint that says so
    /// would have: an open refused for an endpoint counts no link lost.
    pub(crate) const fn of_endpoint(refused: &EndpointRefusal) -> Self {
        let slot = match refused.slot {
            Some(slot) => Some(slot.get()),
            None => None,
        };
        Self {
            kind: refused.cause.kind,
            native: refused.cause.native,
            links_failed: 0,
            slot,
        }
    }

    /// A kind with no number and no link.
    pub(crate) const fn of(kind: LinkCauseKind) -> Self {
        Self {
            kind,
            native: 0,
            links_failed: 0,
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
            self.why.links_failed,
            u32::from_ne_bytes(self.why.native.to_ne_bytes()),
            u32::from_ne_bytes([code, self.why.kind.code(), slot, 0]),
        ];
        let mut words = [0; WORDS];
        for (word, parts) in words.iter_mut().zip(parts.as_chunks::<PER_WORD>().0) {
            let mut bytes = [0; size_of::<usize>()];
            for (into, part) in bytes.as_chunks_mut().0.iter_mut().zip(parts) {
                *into = part.to_ne_bytes();
            }
            *word = usize::from_ne_bytes(bytes);
        }
        words
    }

    /// The record its words hold.
    fn of_words(words: [usize; WORDS]) -> Self {
        let mut parts = [0u32; PARTS];
        for (parts, word) in parts.as_chunks_mut::<PER_WORD>().0.iter_mut().zip(words) {
            let bytes = word.to_ne_bytes();
            for (part, from) in parts.iter_mut().zip(bytes.as_chunks().0) {
                *part = u32::from_ne_bytes(*from);
            }
        }
        let [serial, links_failed, native, packed] = parts;
        let [code, kind, slot, _] = packed.to_ne_bytes();
        let slot = !slot;
        Self {
            serial,
            result: ZResult::from_ne_bytes([code]),
            why: Why {
                kind: LinkCauseKind::from_code(kind).unwrap_or(LinkCauseKind::Other),
                native: i32::from_ne_bytes(native.to_ne_bytes()),
                links_failed,
                slot: (slot != u8::MAX).then_some(slot),
            },
        }
    }
}

/// Why the last call that failed on a thread failed (`zext_call_get_cause`). Sized by the program:
/// a later build appends its fields at the end, and the door writes no further than `struct_size`.
/// 24 bytes on every target.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_call_cause_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// How many calls failed on the thread, wrapping.
    pub serial: u32,
    /// The system's own number for it, 0 for none.
    pub native: i32,
    /// The links and groups that did not take the write.
    pub links_failed: u32,
    /// The code the call answered, 0 where none failed.
    pub result: ZResult,
    /// `ZEXT_LINK_CAUSE_*` or `ZEXT_CAUSE_*`.
    pub kind: zext_cause_kind_t,
    /// The first link that failed, `ZEXT_LINK_SLOT_NONE` for none.
    pub slot: u8,
    /// Zero.
    pub reserved: u8,
}

// The layout `zext.h` declares, the same on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    const WORD: usize = size_of::<usize>();
    assert!(offset_of!(zext_call_cause_t, serial) == WORD);
    assert!(offset_of!(zext_call_cause_t, native) == 4 + WORD);
    assert!(offset_of!(zext_call_cause_t, links_failed) == 8 + WORD);
    assert!(offset_of!(zext_call_cause_t, result) == 12 + WORD);
    assert!(offset_of!(zext_call_cause_t, kind) == 13 + WORD);
    assert!(offset_of!(zext_call_cause_t, slot) == 14 + WORD);
    assert!(offset_of!(zext_call_cause_t, reserved) == 15 + WORD);
    assert!(size_of::<zext_call_cause_t>() == 16 + WORD);
};

// SAFETY: `#[repr(C)]`, `struct_size` first. The base is the whole struct: no program was sized
// before any of its fields.
crate::sized::sized_out!(unsafe zext_call_cause_t);

impl zext_call_cause_t {
    /// `failure` in a struct of this build's size.
    fn of(failure: Failure) -> Self {
        Self {
            struct_size: size_of::<Self>(),
            serial: failure.serial,
            native: failure.why.native,
            links_failed: failure.why.links_failed,
            result: failure.result,
            kind: failure.why.kind.code(),
            // `ZEXT_LINK_SLOT_NONE`.
            slot: failure.why.slot.unwrap_or(u8::MAX),
            reserved: 0,
        }
    }
}

/// Write why the last call that failed on the calling thread failed into `out`.
///
/// `Z_OK`, `out` written no further than its `struct_size`, also where no call failed, which reads
/// `result` 0; `Z_ERR_NULL` for a NULL `out`; `Z_EINVAL` for a `struct_size` short of the base.
/// None of its answers is written to the record.
///
/// # Safety
/// `out` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_call_get_cause(out: *mut zext_call_cause_t) -> ZResult {
    // Not `crate::ffi::guarded`, which would write a refusal of this call over what it reads.
    match Out::of(out) {
        Ok(out) => {
            out.put(&zext_call_cause_t::of(last()));
            Z_OK
        }
        Err(code) => code,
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

/// `Z_EINVAL`, the answer of an export over `len` bytes of the program's of which it takes `need`: told
/// as storage that many bytes short.
#[cold]
#[inline(never)]
pub(crate) fn short_storage(need: usize, len: usize) -> ZResult {
    let mut why = Why::of(LinkCauseKind::ShortStorage);
    why.native = i32::try_from(need.saturating_sub(len)).unwrap_or(i32::MAX);
    because(Z_EINVAL, why)
}

/// What an export that answers nothing came to: the reason noted of a refusal of it is no later
/// call's.
#[inline(always)]
pub(crate) fn unanswered(code: ZResult) {
    #[cold]
    #[inline(never)]
    fn let_go() {
        let _ = NOTED.write([0; WORDS]);
        write_failure::forget();
    }
    if code < 0 {
        let_go();
    }
}

/// What `call`, an export this library calls for a program's call, answers: its failure is not one
/// of the thread's, and the reason it was refused for is told of the program's call if that answers
/// the same code. While no call of the process has failed nothing is read of the thread.
#[inline(always)]
pub(crate) fn step(call: impl FnOnce() -> ZResult) -> ZResult {
    let before = before_a_step();
    let code = call();
    if code < 0 {
        step_failed(code, before);
    }
    code
}

/// What `call`, an export this library calls for itself, answers: its failure is not one of the
/// thread's, and its reason no other's.
#[inline(always)]
pub(crate) fn aside(call: impl FnOnce() -> ZResult) -> ZResult {
    let before = before_a_step();
    let code = call();
    if code < 0 {
        write_failure::set_record(before);
    }
    code
}

/// The thread's record as an export is called for another call.
#[inline(always)]
fn before_a_step() -> [usize; WORDS] {
    if write_failure::any_noted() {
        write_failure::record()
    } else {
        [0; WORDS]
    }
}

/// A step answered `code`, on a thread whose record was `before`: a reason that says more than its
/// code does is kept for the call the step is of.
#[cold]
#[inline(never)]
fn step_failed(code: ZResult, before: [usize; WORDS]) {
    let why = last().why;
    write_failure::set_record(before);
    if why != Why::of(kind_of(code)) {
        because(code, why);
    }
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
    // Links noted by a send whose door says nothing beside its code, and none that outlive a call
    // that failed for another reason.
    let links = write_failure::take().filter(|_| code == Z_ERR_TRANSPORT_TX_FAILED);
    let why = if noted.result == code {
        noted.why
    } else {
        links.map_or(Why::of(kind_of(code)), Why::of_links)
    };
    write_failure::set_record(
        Failure {
            serial: last().serial.wrapping_add(1),
            result: code,
            why,
        }
        .to_words(),
    );
    write_failure::mark_noted();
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
        Z_ERR_CONFIG_INVALID_VALUE => LinkCauseKind::Config,
        _ => LinkCauseKind::Unstated,
    }
}

/// The calling thread's last failure.
pub(crate) fn last() -> Failure {
    Failure::of_words(write_failure::record())
}

/// Whether the calling thread has something a callback of the program's must not read: what
/// [`write_failure::in_callback`] keeps in its frame. While no call of the process has failed nothing
/// is read of the thread.
#[inline(always)]
pub(crate) fn thread_has_any() -> bool {
    #[cold]
    #[inline(never)]
    fn read() -> bool {
        write_failure::record() != [0; WORDS] || write_failure::noted()
    }
    write_failure::any_noted() && read()
}

/// A callback began on a thread that had nothing ([`thread_has_any`]) returned: what its calls left
/// is not the thread's.
#[inline(always)]
pub(crate) fn callback_left() {
    if write_failure::any_noted() {
        write_failure::record_back([0; WORDS]);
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
        NOTED.let_go();
        write_failure::let_go_at_unload();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ffi::{guarded, InCallback};
    use crate::result::Z_ERR_NULL;
    use crate::sized::a_short_struct_is_refused_untouched;
    use wz_session_core::write_failure::in_callback;

    /// How a library of the ABI runs a call: the body of an export, or an export it calls.
    pub(crate) type Runs = fn(&mut dyn FnMut() -> ZResult) -> ZResult;

    /// Holds `answers`, `step` and `aside` of a library, by which the body of its export runs and
    /// calls another export, to the record: an export called for another call is no failure of the
    /// thread's. Refused as a step, its reason is told of the call that answers its code, once and of
    /// no other code, and refused aside it is told of none. One that is answered well leaves the
    /// record.
    pub(crate) fn an_export_is_counted_with_its_call(answers: Runs, step: Runs, aside: Runs) {
        in_callback(|| {
            let why = Why {
                kind: LinkCauseKind::SendRoom,
                native: 11,
                links_failed: 1,
                slot: Some(2),
            };
            let mut refused = || guarded(|| because(Z_ERR_TRANSPORT_TX_FAILED, why));
            let serial = |result| {
                let last = last();
                assert_eq!(last.result, result);
                last.serial
            };
            assert_eq!(
                answers(&mut || step(&mut refused)),
                Z_ERR_TRANSPORT_TX_FAILED
            );
            assert_eq!((serial(Z_ERR_TRANSPORT_TX_FAILED), last().why), (1, why));
            assert_eq!(answers(&mut || step(&mut || guarded(|| Z_OK))), Z_OK);
            assert_eq!(serial(Z_ERR_TRANSPORT_TX_FAILED), 1);
            answers(&mut || {
                step(&mut refused);
                Z_EINVAL
            });
            assert_eq!(serial(Z_EINVAL), 2);
            assert_eq!(last().why, Why::of(LinkCauseKind::Unstated));
            assert_eq!(aside(&mut refused), Z_ERR_TRANSPORT_TX_FAILED);
            assert_eq!(serial(Z_EINVAL), 2);
            answers(&mut || Z_ERR_TRANSPORT_TX_FAILED);
            assert_eq!(serial(Z_ERR_TRANSPORT_TX_FAILED), 3);
            assert_eq!(last().why, Why::of(LinkCauseKind::Other));
        });
    }

    /// Holds `answers` and `short` of a library, by which the body of its export runs and answers for
    /// storage too short, to the record: one failure of the call, told as storage a byte short where a
    /// byte is missing, and short of more bytes than the number holds as the most it does.
    pub(crate) fn a_short_storage_is_told_by_its_bytes(
        answers: Runs,
        short: fn(usize, usize) -> ZResult,
    ) {
        in_callback(|| {
            for (at, (need, len, told)) in
                (1..).zip([(64, 63, 1), (64, 0, 64), (usize::MAX, 0, i32::MAX)])
            {
                assert_eq!(answers(&mut || short(need, len)), Z_EINVAL);
                let failure = last();
                assert_eq!((failure.result, failure.serial), (Z_EINVAL, at));
                assert_eq!(failure.why.kind, LinkCauseKind::ShortStorage);
                assert_eq!(failure.why.native, told, "{len} bytes of {need}");
            }
        });
    }

    /// Turned red by the bytes told being the storage's or the object's, or by a number that wraps.
    #[test]
    fn short_storage_is_told_with_how_many_bytes_it_lacks() {
        a_short_storage_is_told_by_its_bytes(|body| guarded(body), short_storage);
    }

    /// The core's own calls count an export with the call it is called for. Turned red by a step
    /// counted as a call, by its reason lost, or by the reason of one whose refusal nobody answers
    /// kept.
    #[test]
    fn an_export_called_for_another_is_counted_with_it() {
        an_export_is_counted_with_its_call(
            |body| guarded(body),
            |call| crate::ffi::step(call),
            |call| crate::ffi::aside(call),
        );
    }

    /// The reason of a refusal no export answers, a drop's, is told of no later call. The CONTROL is
    /// one answered, told of the call that answers its code. Turned red by a drop's reason left
    /// noted.
    #[test]
    fn the_reason_of_a_drop_is_no_later_calls() {
        in_callback(|| {
            let state = Why::of(LinkCauseKind::WrongState);
            let refused = || because(Z_ERR_TRANSPORT_TX_FAILED, state);
            unanswered(refused());
            guarded(|| Z_ERR_TRANSPORT_TX_FAILED);
            assert_eq!(last().why, Why::of(LinkCauseKind::Other));
            refused();
            unanswered(Z_OK);
            guarded(|| Z_ERR_TRANSPORT_TX_FAILED);
            assert_eq!(
                last().why,
                state,
                "CONTROL: a drop that was refused nothing"
            );
        });
    }

    // Each test's record starts as none, and is put back after, by what a callback's does
    // (`in_callback`), so it needs no thread of its own.

    /// A write that failed tells how many of its links did not take it, and the slot, the kind and the
    /// system's number of the first; what a call that failed for another reason, or a callback run
    /// inside the write, met of its own is none of the write's. Turned red by a link's note that
    /// outlives a failed call, by a callback's counted among the write's, or by a kind of the code's
    /// own told over the link's.
    #[test]
    fn a_failed_write_tells_the_first_link_that_did_not_take_it() {
        use crate::result::Z_ERR_TRANSPORT_TX_FAILED;
        use wz_capi_port::FanoutError;
        use wz_session_core::link::LinkCause;
        in_callback(|| {
            let reset = LinkCause::new(LinkCauseKind::Reset, 104);
            let room = LinkCause::new(LinkCauseKind::SendRoom, 0);
            let refuse = |refused| guarded(|| crate::pubsub::publish_code(Err(refused)));
            write_failure::on_link(Some(2), reset);
            in_callback(|| {
                write_failure::on_link(Some(5), room);
                assert_eq!(refuse(FanoutError::HeldConduit), Z_ERR_TRANSPORT_TX_FAILED);
                let inside = told();
                assert_eq!((inside.links_failed, inside.slot), (1, 5));
            });
            write_failure::on_link(None, room);
            assert_eq!(refuse(FanoutError::LinkLost), Z_ERR_TRANSPORT_TX_FAILED);
            let told_of = told();
            assert_eq!(told_of.result, Z_ERR_TRANSPORT_TX_FAILED);
            assert_eq!((told_of.links_failed, told_of.slot), (2, 2));
            assert_eq!(
                (told_of.kind, told_of.native),
                (LinkCauseKind::Reset.code(), 104)
            );

            write_failure::on_link(Some(3), reset);
            assert_eq!(guarded(|| Z_EINVAL), Z_EINVAL);
            assert_eq!(told().links_failed, 0, "no write's failure");
            refuse(FanoutError::HeldConduit);
            let after = told();
            assert_eq!((after.links_failed, after.slot), (0, u8::MAX));
            assert_eq!(after.kind, LinkCauseKind::SendRoom.code());
        });
    }

    /// What the door writes for the calling thread.
    fn told() -> zext_call_cause_t {
        let mut out = zext_call_cause_t::of(Failure::of_words([usize::MAX; WORDS]));
        // SAFETY: `out` is this function's and of the size it states.
        assert_eq!(unsafe { zext_call_get_cause(&mut out) }, Z_OK);
        out
    }

    /// The door tells every part of the thread's last failure, none as a result 0 with no link, and
    /// neither a NULL nor a struct a byte short, which it refuses untouched, is a failure of the
    /// thread's. Turned red by a part told from another, or by a refusal of the door's that writes
    /// the record it reads.
    #[test]
    fn the_door_tells_the_threads_last_failure_and_records_none_of_its_own() {
        in_callback(|| {
            let none = told();
            assert_eq!((none.serial, none.result), (0, 0));
            assert_eq!((none.kind, none.native), (0, 0));
            assert_eq!((none.links_failed, none.slot), (0, u8::MAX));
            let why = Why {
                kind: LinkCauseKind::SendRoom,
                native: -11,
                links_failed: 2,
                slot: Some(0),
            };
            guarded(|| because(Z_ERR_TRANSPORT_TX_FAILED, why));
            let failed = told();
            assert_eq!(
                (failed.serial, failed.result),
                (1, Z_ERR_TRANSPORT_TX_FAILED)
            );
            assert_eq!((failed.kind, failed.native), (65, -11));
            assert_eq!((failed.links_failed, failed.slot), (2, 0));
            assert_eq!((failed.struct_size, failed.reserved), (24, 0));
            a_short_struct_is_refused_untouched(
                // SAFETY: the helper's struct.
                |out| unsafe { zext_call_get_cause(out) },
                Z_EINVAL,
            );
            // SAFETY: a null is refused.
            assert_eq!(
                unsafe { zext_call_get_cause(core::ptr::null_mut()) },
                Z_ERR_NULL
            );
            assert_eq!(told(), failed);
        });
    }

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
        for (serial, native, links_failed, slot) in [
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
                    links_failed,
                    slot,
                },
            };
            assert_eq!(Failure::of_words(failure.to_words()), failure);
        }
    }

    /// An export that fails writes its code and counts it, one that succeeds or answers a positive
    /// number leaves the record as it was. Turned red by a success that clears the record, or a
    /// failure not counted. That a thread's record is its own is the system tests'
    /// (`tests/system/files/call_cause.rs`).
    #[test]
    fn a_failure_is_counted_and_a_success_leaves_it() {
        in_callback(|| {
            assert_eq!(last().result, 0, "nothing failed yet");
            assert_eq!(guarded(|| Z_EINVAL), Z_EINVAL);
            let first = last();
            assert_eq!((first.serial, first.result), (1, Z_EINVAL));
            assert_eq!(first.why, Why::of(LinkCauseKind::Unstated));
            assert_eq!(guarded(|| Z_OK), Z_OK);
            assert_eq!(guarded(|| 1), 1);
            assert_eq!(last(), first);
            guarded(|| Z_EINVAL);
            assert_eq!(
                last().serial,
                2,
                "a second failure of the same code is another"
            );
        });
    }

    /// What a table says beside a code is told of the export that answers that code, once: another
    /// code's failure does not take it, and neither does the next of the same code. Turned red by a
    /// reason kept past the export it was given in.
    #[test]
    fn a_reason_is_told_with_its_own_code_and_once() {
        in_callback(|| {
            let why = Why {
                kind: LinkCauseKind::SendRoom,
                native: 11,
                links_failed: 2,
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
        });
    }

    /// A callback starts with no failure, reads its own, and leaves the thread what it had before,
    /// nested ones too, and one on a thread that failed nothing leaves none. Turned red by a
    /// callback that reads the caller's failure, or whose failure outlives it.
    #[test]
    fn a_callback_reads_its_own_failures_and_leaves_the_threads() {
        in_callback(|| {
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
        });
    }

    /// A callback called through the one door every plane has starts with no failure and leaves the
    /// thread what it had: nothing, a record, or the links a write that is still being made noted.
    /// Turned red by a door that asks the record alone, or that leaves what the callback's calls
    /// failed of where the thread had none.
    #[test]
    fn a_called_callback_leaves_the_thread_what_it_had() {
        use wz_session_core::link::LinkCause;
        unsafe extern "C" fn fails(_: *const core::ffi::c_void, calls: *mut core::ffi::c_void) {
            assert_eq!(last().result, 0, "a callback starts with none");
            assert!(!write_failure::noted(), "nor with a write's links");
            guarded(|| Z_EINVAL);
            write_failure::on_link(Some(9), LinkCause::new(LinkCauseKind::SendRoom, 0));
            // SAFETY: the counter `call` hands.
            unsafe { *calls.cast::<usize>() += 1 };
        }
        in_callback(|| {
            let mut calls = 0usize;
            let mut call = || {
                let calls = core::ptr::from_mut(&mut calls).cast();
                // SAFETY: `fails` reads no argument, and its context is the counter.
                unsafe { InCallback::call(fails, core::ptr::null(), calls) };
            };
            call();
            assert_eq!(last().serial, 0, "a callback's failure is not the thread's");
            assert!(!write_failure::noted());

            let reset = LinkCause::new(LinkCauseKind::Reset, 104);
            write_failure::on_link(Some(2), reset);
            call();
            let kept = write_failure::take().expect("the write's own");
            assert_eq!((kept.links, kept.slot, kept.cause), (1, Some(2), reset));

            guarded(|| Z_ERR_SESSION_CLOSED);
            let outside = last();
            call();
            assert_eq!(last(), outside);
            assert_eq!(calls, 3);
        });
    }
}
