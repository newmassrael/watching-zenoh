// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A judge's verdict on one end-to-end protected frame as C reads it (`zext_e2e_verdict_t`), and
//! its one writer from the judge's value.
//!
//! The receiver's door writes it, as do the instance keys', the replay subscriber's and the
//! transfer receiver's, and the core writes the one a session's judge gave a received sample
//! (`zext_sample_get_e2e_verdict`). It holds no state of the core, so both libraries compile this
//! file for themselves (`scripts/lib/layer_direction_gate.py`'s `BOUNDARY_TOOLKIT`).

use wz_app_frame::e2e_receiver::{Status, Unslotted, Verdict};

use crate::sized::SizedOut;

/// What a verdict's `status` says.
pub type zext_e2e_status_t = u8;
/// Intact, and the next frame of its stream.
pub const ZEXT_E2E_OK: zext_e2e_status_t = 0;
/// Intact, and the first of its stream: the baseline.
pub const ZEXT_E2E_FIRST: zext_e2e_status_t = 1;
/// Intact, and the same counter again.
pub const ZEXT_E2E_REPEATED: zext_e2e_status_t = 2;
/// Intact, and a step above the largest gap.
pub const ZEXT_E2E_OUT_OF_RANGE: zext_e2e_status_t = 3;
/// A repetition or a step out of range, under a profile that reports the two as one.
pub const ZEXT_E2E_COUNTER_ERROR: zext_e2e_status_t = 4;
/// Not intact: `failed` says which check.
pub const ZEXT_E2E_INTEGRITY: zext_e2e_status_t = 5;
/// Of a sender no slot holds, so judged in no stream; `unslotted` says why.
pub const ZEXT_E2E_UNSLOTTED: zext_e2e_status_t = 6;
/// No frame: a cycle in which the stream received nothing (`zext_e2e_receiver_judge_no_data`).
pub const ZEXT_E2E_NO_NEW_DATA: zext_e2e_status_t = 7;

/// The bits of `failed`.
pub type zext_e2e_failed_t = u8;
pub const ZEXT_E2E_FAILED_CRC: zext_e2e_failed_t = wz_app_frame::e2e_receiver::FAILED_CRC;
pub const ZEXT_E2E_FAILED_IDENT: zext_e2e_failed_t = wz_app_frame::e2e_receiver::FAILED_IDENT;
pub const ZEXT_E2E_FAILED_LENGTH: zext_e2e_failed_t = wz_app_frame::e2e_receiver::FAILED_LENGTH;
pub const ZEXT_E2E_FAILED_SHORT: zext_e2e_failed_t = wz_app_frame::e2e_receiver::FAILED_SHORT;
pub const ZEXT_E2E_FAILED_FIELD: zext_e2e_failed_t = wz_app_frame::e2e_receiver::FAILED_FIELD;
pub const ZEXT_E2E_FAILED_SIZE: zext_e2e_failed_t = wz_app_frame::e2e_receiver::FAILED_SIZE;

/// The values of `unslotted`.
pub type zext_e2e_unslotted_t = u8;
pub const ZEXT_E2E_SLOTTED: zext_e2e_unslotted_t = 0;
pub const ZEXT_E2E_NOT_LISTED: zext_e2e_unslotted_t = 1;
pub const ZEXT_E2E_SLOTS_FULL: zext_e2e_unslotted_t = 2;

/// The bits of `has`: which of the optional numbers of a verdict hold a value.
pub type zext_e2e_has_t = u8;
pub const ZEXT_E2E_HAS_COUNTER: zext_e2e_has_t = 1;
pub const ZEXT_E2E_HAS_STEP: zext_e2e_has_t = 2;
pub const ZEXT_E2E_HAS_KIND: zext_e2e_has_t = 4;
pub const ZEXT_E2E_HAS_RESULT: zext_e2e_has_t = 8;
pub const ZEXT_E2E_HAS_SENDER: zext_e2e_has_t = 16;
pub const ZEXT_E2E_HAS_STREAM: zext_e2e_has_t = 32;
pub const ZEXT_E2E_HAS_SILENCE: zext_e2e_has_t = 64;

/// The verdict on one frame, as C reads it, written into a struct the program sized
/// (`crate::sized`). A number whose `has` bit is clear is 0.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_e2e_verdict_t {
    /// The bytes of the struct the program was compiled with; a door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// A `ZEXT_E2E_*` status.
    pub status: zext_e2e_status_t,
    /// The `ZEXT_E2E_FAILED_*` bits of the integrity checks the frame failed.
    pub failed: zext_e2e_failed_t,
    /// The `ZEXT_E2E_HAS_*` bits.
    pub has: zext_e2e_has_t,
    /// Whether the silence before the frame exceeded the profile's timeout; never under a profile
    /// whose `timeout_ms` is 0, which states no timeout.
    pub timeout: bool,
    /// For `ZEXT_E2E_UNSLOTTED`, why: `ZEXT_E2E_NOT_LISTED` or `_SLOTS_FULL`.
    pub unslotted: zext_e2e_unslotted_t,
    pub reserved: [u8; 3],
    /// The counter the frame carries.
    pub counter: u64,
    /// The step from the stream's baseline.
    pub step: u64,
    /// The kind, the result and the sender identity of the message cell.
    pub kind: u64,
    pub result: u64,
    pub sender: u64,
    /// The silence before the frame, in milliseconds.
    pub silence_ms: u64,
    /// The stream, or the sender slot, the frame was judged in.
    pub stream: usize,
    /// Where the payload after the header starts in the frame, and how long it is: the payload is
    /// reported whatever the status. A profile that places the header after an offset puts the
    /// payload's first bytes before the header, at the frame's start.
    pub payload_offset: usize,
    pub payload_len: usize,
    /// Zero: the size a whole number of 8 bytes on a 32-bit target, where it has 4 bytes; none
    /// on a 64-bit one.
    pub reserved_tail: [u8; 8 - core::mem::size_of::<usize>()],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_e2e_verdict_t, status) == 8);
    assert!(offset_of!(zext_e2e_verdict_t, failed) == 9);
    assert!(offset_of!(zext_e2e_verdict_t, has) == 10);
    assert!(offset_of!(zext_e2e_verdict_t, timeout) == 11);
    assert!(offset_of!(zext_e2e_verdict_t, unslotted) == 12);
    assert!(offset_of!(zext_e2e_verdict_t, reserved) == 13);
    assert!(offset_of!(zext_e2e_verdict_t, counter) == 16);
    assert!(offset_of!(zext_e2e_verdict_t, silence_ms) == 56);
    assert!(offset_of!(zext_e2e_verdict_t, stream) == 64);
    assert!(offset_of!(zext_e2e_verdict_t, payload_len) == 64 + 2 * W);
    assert!(offset_of!(zext_e2e_verdict_t, reserved_tail) == 64 + 3 * W);
    assert!(size_of::<zext_e2e_verdict_t>() == 72 + 2 * W);
};

impl Default for zext_e2e_verdict_t {
    /// No verdict, in a struct of this build's size.
    fn default() -> Self {
        Self {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            reserved_tail: [0; 8 - core::mem::size_of::<usize>()],
            reserved: [0; 3],
            struct_size: core::mem::size_of::<Self>(),
            status: 0,
            failed: 0,
            has: 0,
            timeout: false,
            unslotted: 0,
            counter: 0,
            step: 0,
            kind: 0,
            result: 0,
            sender: 0,
            silence_ms: 0,
            stream: 0,
            payload_offset: 0,
            payload_len: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_e2e_verdict_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The C form of a verdict.
pub(crate) fn to_c(verdict: &Verdict) -> zext_e2e_verdict_t {
    let mut out = zext_e2e_verdict_t {
        reserved_tail: [0; 8 - core::mem::size_of::<usize>()],
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        status: match verdict.status {
            Status::Ok => ZEXT_E2E_OK,
            Status::First => ZEXT_E2E_FIRST,
            Status::Repeated => ZEXT_E2E_REPEATED,
            Status::OutOfRange => ZEXT_E2E_OUT_OF_RANGE,
            Status::CounterError => ZEXT_E2E_COUNTER_ERROR,
            Status::Integrity => ZEXT_E2E_INTEGRITY,
            Status::Unslotted => ZEXT_E2E_UNSLOTTED,
            Status::NoNewData => ZEXT_E2E_NO_NEW_DATA,
        },
        failed: verdict.failed,
        timeout: verdict.timeout,
        unslotted: match verdict.unslotted {
            None => ZEXT_E2E_SLOTTED,
            Some(Unslotted::NotListed) => ZEXT_E2E_NOT_LISTED,
            Some(Unslotted::Full) => ZEXT_E2E_SLOTS_FULL,
        },
        payload_offset: verdict.payload_offset,
        payload_len: verdict.payload_bytes,
        ..zext_e2e_verdict_t::default()
    };
    let mut has: zext_e2e_has_t = 0;
    let mut take = |bit: zext_e2e_has_t, value: Option<u64>| {
        if value.is_some() {
            has |= bit;
        }
        value.unwrap_or(0)
    };
    out.counter = take(ZEXT_E2E_HAS_COUNTER, verdict.counter);
    out.step = take(ZEXT_E2E_HAS_STEP, verdict.step);
    out.kind = take(ZEXT_E2E_HAS_KIND, verdict.kind);
    out.result = take(ZEXT_E2E_HAS_RESULT, verdict.result);
    out.sender = take(ZEXT_E2E_HAS_SENDER, verdict.sender);
    out.silence_ms = take(ZEXT_E2E_HAS_SILENCE, verdict.silence_ms);
    if let Some(stream) = verdict.stream {
        has |= ZEXT_E2E_HAS_STREAM;
        out.stream = stream;
    }
    out.has = has;
    out
}
