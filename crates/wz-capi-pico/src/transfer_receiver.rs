// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_transfer_receiver_*`: the JOINING of a message larger than one frame, from C. Each frame
//! is judged by the end-to-end receiver the program hands over, an intact frame's payload is read as
//! a segment of the segment profile, and the segments of each stream are joined in storage the
//! program lends (`docs/design/zext-transfer.md`).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `transfer-receiver` capability implies `e2e-receiver`. The joining is
//! [`wz_app_frame::transfer_reassembly`]'s, over the storage the program lends; the judge is
//! [`wz_app_frame::e2e_receiver`]'s; this file is the pico ABI's names, result codes, clock and
//! ownership around them.
//!
//! Nothing is allocated per frame: the handle's state, the judge it was handed and one joining
//! state per stream are allocated once, when the receiver is made. The time is the program's time
//! base, or the library's clock, read in 32-bit milliseconds and extended past their wrap here.

use alloc::vec::Vec;
use core::ffi::{c_char, c_void};

use crate::lent::Lent;
use wz_app_frame::e2e_frame;
use wz_app_frame::e2e_receiver::{Receiver, Status};
use wz_app_frame::segment_profile::{roles, SegmentProfile};
use wz_app_frame::transfer_reassembly::{
    Counts, Ended, Ending, OffsetUnit, Outcome, Phase, Reassembler, Receipt, Refusal, Segment,
    TransferShape, TransferTimeouts,
};
use wz_session_core::bounded::heap_rows;
use wz_session_core::try_sentence;

use crate::abi::z_owned_string_t;
use crate::closures::{
    zext_closure_transfer_call, zext_closure_transfer_drop, zext_closure_transfer_loan,
    zext_closure_transfer_move, zext_internal_closure_transfer_check,
    zext_internal_closure_transfer_null, zext_moved_closure_transfer_t,
    zext_owned_closure_transfer_t,
};
use crate::door_reads::{Clock, TimeBaseLoan};
use crate::e2e::{adopt, behind, bytes_arg, clear_refusal, free_held, locked, utf8_arg};
use crate::e2e_receiver::{take_receiver, zext_moved_e2e_receiver_t};
use crate::e2e_verdict::{to_c, zext_e2e_verdict_t};
use crate::ffi::{guard_val, guarded};
use crate::option_defaults::{defaults, write_defaults, Defaults};
use crate::refusal_slot::{refuse_document, refuse_told};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};
use crate::sized::{Out, SizedOut};

/// What one frame did.
pub type zext_transfer_outcome_t = u8;
/// Stored, the first segment of a transfer it did not complete.
pub const ZEXT_TRANSFER_FIRST: zext_transfer_outcome_t = 0;
/// Stored, neither the first nor the one that completed.
pub const ZEXT_TRANSFER_CONTINUING: zext_transfer_outcome_t = 1;
/// Stored, and it completed the transfer.
pub const ZEXT_TRANSFER_CLOSING: zext_transfer_outcome_t = 2;
/// Stored, the first, and the whole message by itself.
pub const ZEXT_TRANSFER_WHOLE: zext_transfer_outcome_t = 3;
/// A segment already held, with the bytes held.
pub const ZEXT_TRANSFER_DUPLICATE: zext_transfer_outcome_t = 4;
/// A segment already held, with other bytes: the held ones are kept.
pub const ZEXT_TRANSFER_DUPLICATE_DIFFERS: zext_transfer_outcome_t = 5;
/// A segment of the stream's previous transfer, no longer held.
pub const ZEXT_TRANSFER_LATE: zext_transfer_outcome_t = 6;
/// A segment refused: the receipt's `refusal` says why.
pub const ZEXT_TRANSFER_REFUSED: zext_transfer_outcome_t = 7;
/// The protection judged the frame not intact.
pub const ZEXT_TRANSFER_NOT_INTACT: zext_transfer_outcome_t = 8;
/// Intact, and its payload is not a segment of the profile.
pub const ZEXT_TRANSFER_NOT_SEGMENT: zext_transfer_outcome_t = 9;
/// Of a sender no slot of the protection holds.
pub const ZEXT_TRANSFER_UNSLOTTED: zext_transfer_outcome_t = 10;

/// Why a segment was refused.
pub type zext_transfer_refusal_t = u8;
pub const ZEXT_TRANSFER_REFUSAL_NONE: zext_transfer_refusal_t = 0;
pub const ZEXT_TRANSFER_REFUSAL_EMPTY_TOTAL: zext_transfer_refusal_t = 1;
pub const ZEXT_TRANSFER_REFUSAL_TOTAL_PAST_MAX: zext_transfer_refusal_t = 2;
pub const ZEXT_TRANSFER_REFUSAL_EMPTY_CHUNK: zext_transfer_refusal_t = 3;
pub const ZEXT_TRANSFER_REFUSAL_PAST_TOTAL: zext_transfer_refusal_t = 4;
pub const ZEXT_TRANSFER_REFUSAL_MISALIGNED: zext_transfer_refusal_t = 5;
pub const ZEXT_TRANSFER_REFUSAL_WRONG_LENGTH: zext_transfer_refusal_t = 6;
pub const ZEXT_TRANSFER_REFUSAL_END_MARKER_DISAGREES: zext_transfer_refusal_t = 7;
pub const ZEXT_TRANSFER_REFUSAL_TOTAL_DISAGREES: zext_transfer_refusal_t = 8;

/// What let a transfer go before it completed.
pub type zext_transfer_ending_t = u8;
/// Nothing ended, or the transfer completed.
pub const ZEXT_TRANSFER_ENDING_NONE: zext_transfer_ending_t = 0;
pub const ZEXT_TRANSFER_ENDING_SUPERSEDED: zext_transfer_ending_t = 1;
pub const ZEXT_TRANSFER_ENDING_SILENCE: zext_transfer_ending_t = 2;
pub const ZEXT_TRANSFER_ENDING_DEADLINE: zext_transfer_ending_t = 3;
pub const ZEXT_TRANSFER_ENDING_RESET: zext_transfer_ending_t = 4;

/// Where a stream of a receiver stands.
pub type zext_transfer_phase_t = u8;
pub const ZEXT_TRANSFER_IDLE: zext_transfer_phase_t = 0;
pub const ZEXT_TRANSFER_RECEIVING: zext_transfer_phase_t = 1;
pub const ZEXT_TRANSFER_COMPLETE: zext_transfer_phase_t = 2;
/// What `zext_transfer_receiver_get_phase` answers for a null receiver, the gravestone or no
/// such stream.
pub const ZEXT_TRANSFER_NO_RECEIVER: zext_transfer_phase_t = 255;

/// An owned receiver: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_transfer_receiver_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned receiver: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_transfer_receiver_t {
    pub(crate) handle: *mut c_void,
}

/// A moved receiver (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_transfer_receiver_t {
    pub(crate) _this: zext_owned_transfer_receiver_t,
}

/// How large a transfer may be and how it is cut, sized by the program (`crate::sized_in`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_transfer_shape_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The longest message, in bytes.
    pub total_max: usize,
    /// The bytes every segment but a transfer's last carries.
    pub segment_bytes: usize,
    /// The protection's streams, or sender slots.
    pub streams: usize,
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_shape_t, total_max) == W);
    assert!(offset_of!(zext_transfer_shape_t, segment_bytes) == 2 * W);
    assert!(offset_of!(zext_transfer_shape_t, streams) == 3 * W);
    assert!(size_of::<zext_transfer_shape_t>() == 4 * W);
};

impl Default for zext_transfer_shape_t {
    /// No shape: every size 0, which a door refuses.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            total_max: 0,
            segment_bytes: 0,
            streams: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct, which the door
// refuses as it refuses a program's.
unsafe impl crate::sized_in::SizedIn for zext_transfer_shape_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// How a receiver lets an open transfer go, sized by the program (`crate::sized_options`); 0 states
/// no limit.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_transfer_receiver_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The longest silence after the last segment stored.
    pub silence_ms: u32,
    /// The longest time after a transfer's first segment.
    pub whole_ms: u32,
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_receiver_options_t, silence_ms) == W);
    assert!(offset_of!(zext_transfer_receiver_options_t, whole_ms) == W + 4);
    assert!(size_of::<zext_transfer_receiver_options_t>() == W + 8);
};

impl Default for zext_transfer_receiver_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            silence_ms: 0,
            whole_ms: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct.
unsafe impl crate::sized_in::SizedIn for zext_transfer_receiver_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The answer to one frame, as C reads it, written into a struct the program sized
/// (`crate::sized`). A number that does not apply is 0.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_transfer_receipt_t {
    /// The bytes of the struct the program was compiled with; a door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The segment's transfer number.
    pub transfer: u64,
    /// The transfer this frame let go, when `ended` names an ending.
    pub ended_transfer: u64,
    /// The open transfer's segments still missing below the furthest one stored.
    pub missing: u64,
    /// The stream the frame was joined in.
    pub stream: usize,
    /// The bytes the transfer let go had received.
    pub ended_received: usize,
    /// The joined message, for an outcome that completed one; null otherwise. It points into the
    /// receiver's storage and is valid until the stream's next receive or reset, or the drop.
    pub message: *const u8,
    /// The length of `message`.
    pub message_len: usize,
    /// A `ZEXT_TRANSFER_*` outcome.
    pub outcome: zext_transfer_outcome_t,
    /// For `ZEXT_TRANSFER_REFUSED`, why.
    pub refusal: zext_transfer_refusal_t,
    /// What let a transfer go, if anything did.
    pub ended: zext_transfer_ending_t,
    /// The segment was stored behind one that lies after it.
    pub out_of_order: bool,
    pub reserved: [u8; 4],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_receipt_t, transfer) == 8);
    assert!(offset_of!(zext_transfer_receipt_t, ended_transfer) == 16);
    assert!(offset_of!(zext_transfer_receipt_t, missing) == 24);
    assert!(offset_of!(zext_transfer_receipt_t, stream) == 32);
    assert!(offset_of!(zext_transfer_receipt_t, ended_received) == 32 + W);
    assert!(offset_of!(zext_transfer_receipt_t, message) == 32 + 2 * W);
    assert!(offset_of!(zext_transfer_receipt_t, message_len) == 32 + 3 * W);
    assert!(offset_of!(zext_transfer_receipt_t, outcome) == 32 + 4 * W);
    assert!(offset_of!(zext_transfer_receipt_t, out_of_order) == 35 + 4 * W);
    assert!(offset_of!(zext_transfer_receipt_t, reserved) == 36 + 4 * W);
    assert!(size_of::<zext_transfer_receipt_t>() == 40 + 4 * W);
};

impl Default for zext_transfer_receipt_t {
    /// No answer, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            transfer: 0,
            ended_transfer: 0,
            missing: 0,
            stream: 0,
            ended_received: 0,
            message: core::ptr::null(),
            message_len: 0,
            outcome: 0,
            refusal: ZEXT_TRANSFER_REFUSAL_NONE,
            ended: ZEXT_TRANSFER_ENDING_NONE,
            out_of_order: false,
            reserved: [0; 4],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_transfer_receipt_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What a receiver has done since it was made, across its streams, written into a struct the
/// program sized (`crate::sized`). Each count stops at its largest value.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct zext_transfer_counts_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    pub completed: u64,
    pub superseded: u64,
    pub timed_out: u64,
    pub reset: u64,
    pub duplicates: u64,
    pub late: u64,
    pub refused: u64,
    /// Frames the protection judged not intact.
    pub not_intact: u64,
    /// Intact frames whose payload is no segment of the profile.
    pub not_segment: u64,
    /// Frames of a sender no slot of the protection holds.
    pub unslotted: u64,
}

// The C header's layout, with no padding, on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_transfer_counts_t, completed) == 8);
    assert!(offset_of!(zext_transfer_counts_t, superseded) == 16);
    assert!(offset_of!(zext_transfer_counts_t, timed_out) == 24);
    assert!(offset_of!(zext_transfer_counts_t, reset) == 32);
    assert!(offset_of!(zext_transfer_counts_t, duplicates) == 40);
    assert!(offset_of!(zext_transfer_counts_t, late) == 48);
    assert!(offset_of!(zext_transfer_counts_t, refused) == 56);
    assert!(offset_of!(zext_transfer_counts_t, not_intact) == 64);
    assert!(offset_of!(zext_transfer_counts_t, not_segment) == 72);
    assert!(offset_of!(zext_transfer_counts_t, unslotted) == 80);
    assert!(size_of::<zext_transfer_counts_t>() == 88);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_transfer_counts_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// One transfer completed or let go, as the closure reads it: 56 bytes on a 64-bit target, 40 on
/// a 32-bit one. Sized by its first field, as every struct a callback is handed is.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_transfer_event_t {
    /// The bytes of this struct the library filled: its size.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The transfer's number.
    pub transfer: u64,
    /// The stream it was joined in.
    pub stream: usize,
    /// `ZEXT_TRANSFER_ENDING_NONE` for a completed transfer, else what let it go.
    pub ending: zext_transfer_ending_t,
    /// Zero: `message` lies at a whole word on every target.
    pub reserved: [u8; core::mem::size_of::<usize>() - 1],
    /// The joined message when it completed, valid only during the call; null when it was let go.
    pub message: *const u8,
    /// The bytes it had received: the whole message when it completed.
    pub received: usize,
    /// The message's whole length.
    pub total: u64,
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_event_t, transfer) == 8);
    assert!(offset_of!(zext_transfer_event_t, stream) == 16);
    assert!(offset_of!(zext_transfer_event_t, ending) == 16 + W);
    assert!(offset_of!(zext_transfer_event_t, message) == 16 + 2 * W);
    assert!(offset_of!(zext_transfer_event_t, received) == 16 + 3 * W);
    assert!(offset_of!(zext_transfer_event_t, total) == 16 + 4 * W);
    assert!(size_of::<zext_transfer_event_t>() == 24 + 4 * W);
};

// The size and alignment the core states for the doors' library, whose view holds an event as
// storage of that size: an event of another layout fails here, in either library's build.
const _: () = assert!(
    core::mem::size_of::<zext_transfer_event_t>() == crate::closures::TRANSFER_EVENT_BYTES
        && core::mem::align_of::<zext_transfer_event_t>() == crate::closures::TRANSFER_EVENT_ALIGN
);

impl zext_transfer_event_t {
    /// The event of a completed transfer, `message` its joined bytes.
    fn completed(transfer: u64, stream: usize, message: &[u8]) -> Self {
        Self {
            ending: ZEXT_TRANSFER_ENDING_NONE,
            message: message.as_ptr(),
            received: message.len(),
            total: message.len() as u64,
            ..Self::blank(transfer, stream)
        }
    }

    /// The event of a transfer let go.
    fn ended(stream: usize, ended: &Ended) -> Self {
        Self {
            ending: ending_of(ended.ending),
            received: ended.received,
            total: ended.total as u64,
            ..Self::blank(ended.transfer, stream)
        }
    }

    fn blank(transfer: u64, stream: usize) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            transfer,
            stream,
            ending: ZEXT_TRANSFER_ENDING_NONE,
            reserved: [0; core::mem::size_of::<usize>() - 1],
            message: core::ptr::null(),
            received: 0,
            total: 0,
        }
    }
}

/// The C value of an ending.
fn ending_of(ending: Ending) -> zext_transfer_ending_t {
    match ending {
        Ending::Superseded => ZEXT_TRANSFER_ENDING_SUPERSEDED,
        Ending::Silence => ZEXT_TRANSFER_ENDING_SILENCE,
        Ending::Deadline => ZEXT_TRANSFER_ENDING_DEADLINE,
        Ending::Reset => ZEXT_TRANSFER_ENDING_RESET,
    }
}

/// The C value of a refusal.
fn refusal_of(refusal: Refusal) -> zext_transfer_refusal_t {
    match refusal {
        Refusal::EmptyTotal => ZEXT_TRANSFER_REFUSAL_EMPTY_TOTAL,
        Refusal::TotalPastMax => ZEXT_TRANSFER_REFUSAL_TOTAL_PAST_MAX,
        Refusal::EmptyChunk => ZEXT_TRANSFER_REFUSAL_EMPTY_CHUNK,
        Refusal::PastTotal => ZEXT_TRANSFER_REFUSAL_PAST_TOTAL,
        Refusal::Misaligned => ZEXT_TRANSFER_REFUSAL_MISALIGNED,
        Refusal::WrongLength => ZEXT_TRANSFER_REFUSAL_WRONG_LENGTH,
        Refusal::EndMarkerDisagrees => ZEXT_TRANSFER_REFUSAL_END_MARKER_DISAGREES,
        Refusal::TotalDisagrees => ZEXT_TRANSFER_REFUSAL_TOTAL_DISAGREES,
    }
}

/// The C outcome and refusal of a segment's outcome.
fn outcome_of(outcome: Outcome) -> (zext_transfer_outcome_t, zext_transfer_refusal_t) {
    let plain = |value| (value, ZEXT_TRANSFER_REFUSAL_NONE);
    match outcome {
        Outcome::First => plain(ZEXT_TRANSFER_FIRST),
        Outcome::Continuing => plain(ZEXT_TRANSFER_CONTINUING),
        Outcome::Closing => plain(ZEXT_TRANSFER_CLOSING),
        Outcome::Whole => plain(ZEXT_TRANSFER_WHOLE),
        Outcome::Duplicate { identical: true } => plain(ZEXT_TRANSFER_DUPLICATE),
        Outcome::Duplicate { identical: false } => plain(ZEXT_TRANSFER_DUPLICATE_DIFFERS),
        Outcome::Late => plain(ZEXT_TRANSFER_LATE),
        Outcome::Refused(why) => (ZEXT_TRANSFER_REFUSED, refusal_of(why)),
    }
}

/// The program's transfer closure, held while the receiver lives: its drop runs once, when the
/// receiver goes or a refusal lets it go.
struct TransferClosure(zext_owned_closure_transfer_t);

impl TransferClosure {
    /// Take the program's moved closure and leave it null: `None` for a null pointer or a closure
    /// of no call, whose drop, when it has one, has run by then.
    ///
    /// # Safety
    /// `moved` is null or a moved closure of the program's.
    unsafe fn take(moved: *mut zext_moved_closure_transfer_t) -> Option<Self> {
        if moved.is_null() {
            return None;
        }
        let taken = Self(core::ptr::addr_of!((*moved)._this).read());
        zext_internal_closure_transfer_null(core::ptr::addr_of_mut!((*moved)._this));
        zext_internal_closure_transfer_check(&taken.0).then_some(taken)
    }

    /// Tell the program of `event`.
    fn tell(&self, event: &zext_transfer_event_t) {
        let event = core::ptr::from_ref(event).cast();
        // SAFETY: the closure the program handed over, and an event that outlives the call.
        unsafe { zext_closure_transfer_call(zext_closure_transfer_loan(&self.0), event) };
    }
}

impl Drop for TransferClosure {
    fn drop(&mut self) {
        // SAFETY: the closure this receiver holds, ended once.
        unsafe { zext_closure_transfer_drop(zext_closure_transfer_move(&mut self.0)) };
    }
}

/// Milliseconds since the first reading, from readings in 32 bits that wrap: each reading adds
/// the wrapping distance from the one before it, so a gap shorter than the wrap is measured
/// whole. A clock that cannot be read lets no time pass.
#[derive(Debug, Default)]
struct Elapsed {
    last: Option<u32>,
    total: u64,
}

impl Elapsed {
    fn advance(&mut self, reading: Option<u32>) -> u64 {
        if let Some(now) = reading {
            if let Some(last) = self.last {
                self.total = self.total.saturating_add(u64::from(now.wrapping_sub(last)));
            }
            self.last = Some(now);
        }
        self.total
    }
}

/// The receiver's time: its clock and the elapsed time read from it.
struct Time {
    clock: Clock,
    elapsed: Elapsed,
}

impl Time {
    /// The time of `clock`, counted from now.
    fn new(clock: Clock) -> Self {
        let mut elapsed = Elapsed::default();
        elapsed.advance(clock.now());
        Self { clock, elapsed }
    }

    fn now(&mut self) -> u64 {
        let reading = self.clock.now();
        self.elapsed.advance(reading)
    }
}

/// What the door counts beside the joining of each stream.
#[derive(Debug, Default)]
struct DoorCounts {
    not_intact: u64,
    not_segment: u64,
    unslotted: u64,
}

struct State {
    protection: Receiver,
    profile: SegmentProfile,
    /// One joining state per stream of the protection, over the program's storage, which the
    /// receiver holds until it is dropped.
    streams: Vec<Reassembler<'static>>,
    time: Time,
    counts: DoorCounts,
    on_transfer: Option<TransferClosure>,
}

impl State {
    /// Judge and join one frame received on `stream`: the receipt and the protection's verdict,
    /// the closure told; `None` for a stream the protection does not have, nothing moved then.
    fn receive(
        &mut self,
        stream: usize,
        frame: &[u8],
    ) -> Option<(zext_transfer_receipt_t, zext_e2e_verdict_t)> {
        let now = self.time.now();
        let verdict = self.protection.receive(stream, frame, now).ok()?;
        let joined_in = verdict.stream.unwrap_or(stream);
        let mut receipt = zext_transfer_receipt_t {
            stream: joined_in,
            ..zext_transfer_receipt_t::default()
        };
        match verdict.status {
            Status::Integrity => {
                bump(&mut self.counts.not_intact);
                receipt.outcome = ZEXT_TRANSFER_NOT_INTACT;
            }
            Status::Unslotted => {
                bump(&mut self.counts.unslotted);
                receipt.outcome = ZEXT_TRANSFER_UNSLOTTED;
            }
            _ => {
                // The whole body, the bytes a profile places before the header included: a
                // segment is what the protection protects, wherever its header sits.
                let payload = e2e_frame::body(self.protection.profile(), frame);
                let read = payload
                    .as_deref()
                    .and_then(|payload| roles(&self.profile, payload));
                // The protection's streams are the joining states', which `new_in` held equal.
                match (read, self.streams.get_mut(joined_in)) {
                    (Some(read), Some(joining)) => {
                        let segment = Segment {
                            transfer: read.transfer,
                            total: read.total,
                            offset: read.offset,
                            last: read.last,
                            chunk: read.chunk,
                        };
                        let answer = joining.receive(&segment, now);
                        receipt.transfer = read.transfer;
                        self.answer(joined_in, &answer, &mut receipt);
                    }
                    _ => {
                        bump(&mut self.counts.not_segment);
                        receipt.outcome = ZEXT_TRANSFER_NOT_SEGMENT;
                    }
                }
            }
        }
        Some((receipt, to_c(&verdict)))
    }

    /// Write what one segment did into `receipt` and tell the closure, the transfer let go before
    /// the one completed.
    fn answer(&self, stream: usize, answer: &Receipt, receipt: &mut zext_transfer_receipt_t) {
        let (outcome, refusal) = outcome_of(answer.outcome);
        receipt.outcome = outcome;
        receipt.refusal = refusal;
        receipt.out_of_order = answer.out_of_order;
        receipt.missing = answer.missing as u64;
        if let Some(ended) = &answer.ended {
            receipt.ended = ending_of(ended.ending);
            receipt.ended_transfer = ended.transfer;
            receipt.ended_received = ended.received;
            self.tell(&zext_transfer_event_t::ended(stream, ended));
        }
        if answer.outcome.completed() {
            if let Some((transfer, message)) =
                self.streams.get(stream).and_then(Reassembler::message)
            {
                receipt.message = message.as_ptr();
                receipt.message_len = message.len();
                self.tell(&zext_transfer_event_t::completed(transfer, stream, message));
            }
        }
    }

    fn tell(&self, event: &zext_transfer_event_t) {
        if let Some(closure) = &self.on_transfer {
            closure.tell(event);
        }
    }

    /// Let every stream's open transfer go whose time ran out, telling the closure of each.
    fn poll(&mut self) -> usize {
        let now = self.time.now();
        let mut ended = 0usize;
        let Self {
            streams,
            on_transfer,
            ..
        } = self;
        for (stream, joining) in streams.iter_mut().enumerate() {
            if let Some(gone) = joining.poll(now) {
                ended = ended.saturating_add(1);
                if let Some(closure) = on_transfer {
                    closure.tell(&zext_transfer_event_t::ended(stream, &gone));
                }
            }
        }
        ended
    }

    /// The counts of every stream and the door's own.
    fn counts(&self) -> zext_transfer_counts_t {
        let mut out = zext_transfer_counts_t {
            struct_size: core::mem::size_of::<zext_transfer_counts_t>(),
            not_intact: self.counts.not_intact,
            not_segment: self.counts.not_segment,
            unslotted: self.counts.unslotted,
            ..zext_transfer_counts_t::default()
        };
        for joining in &self.streams {
            let Counts {
                completed,
                superseded,
                timed_out,
                reset,
                duplicates,
                late,
                refused,
            } = joining.counts();
            out.completed = out.completed.saturating_add(completed);
            out.superseded = out.superseded.saturating_add(superseded);
            out.timed_out = out.timed_out.saturating_add(timed_out);
            out.reset = out.reset.saturating_add(reset);
            out.duplicates = out.duplicates.saturating_add(duplicates);
            out.late = out.late.saturating_add(late);
            out.refused = out.refused.saturating_add(refused);
        }
        out
    }
}

fn bump(count: &mut u64) {
    *count = count.saturating_add(1);
}

/// The handle word of a loaned receiver.
fn word(this_: *const zext_loaned_transfer_receiver_t) -> *const *mut c_void {
    this_.cast::<*mut c_void>()
}

/// The shape of one stream's joining: `None` for a shape refused.
fn one_stream(shape: &zext_transfer_shape_t, unit: OffsetUnit) -> Option<(TransferShape, usize)> {
    let one = TransferShape {
        total_max: shape.total_max,
        segment_bytes: shape.segment_bytes,
        unit,
    };
    one.storage_size().ok().map(|bytes| (one, bytes))
}

/// The bytes of storage one stream of `shape` takes, written to `out`: the longest message, then one
/// bit per segment of it.
///
/// Returns `Z_ERR_NULL` for a null `shape` or `out`; `Z_EINVAL` for a `struct_size` short of the
/// struct, a `total_max` or `segment_bytes` of 0, or a size past what one object may span;
/// `Z_OK` otherwise.
///
/// # Safety
/// `shape` is null or a struct of `struct_size` readable bytes; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_storage_size(
    shape: *const zext_transfer_shape_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ERR_NULL;
        }
        let shape = match crate::sized_in::read_in(shape) {
            Ok(shape) => shape,
            Err(code) => return code,
        };
        match one_stream(&shape, OffsetUnit::Bytes) {
            Some((_, bytes)) => {
                *out = bytes;
                Z_OK
            }
            None => Z_EINVAL,
        }
    })
}

/// The defaults [`zext_transfer_receiver_options_default`] writes.
const RECEIVER_DEFAULTS: Defaults = defaults!(sized zext_transfer_receiver_options_t);

/// Fill in the default receiver options: no limit on either time.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_options_default(
    this_: *mut zext_transfer_receiver_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), RECEIVER_DEFAULTS) };
}

/// A receiver over `len` bytes at `storage`, laid out as `shape` says, judging each frame with
/// `protection` and reading each payload as a segment of `segment_profile_json`, its time read from
/// `time_base` (null: the library's clock), made as `options` says (null: the defaults), telling
/// `on_transfer` (may be null) of each transfer completed or let go.
///
/// The library takes `protection` and `on_transfer` on every path and leaves the program's null: on a
/// refusal both are dropped before this returns, and `this_` holds the gravestone. `refusal` may be
/// null; when it is not, it holds the gravestone on success and, on `_Z_ERR_CONFIG_INVALID_VALUE`,
/// the reason.
///
/// Returns `Z_ERR_NULL` for a null `this_`, `storage`, `shape` or `segment_profile_json`, a null protection
/// or its gravestone, or the gravestone of a time base; `ZEXT_ERR_UNSUPPORTED` for a time base in a
/// build without the time base's doors; `Z_EINVAL` for text that is not UTF-8, a `struct_size`
/// short of its struct, a shape `zext_transfer_receiver_storage_size` refuses, or a storage shorter
/// than `streams` times one stream's; `_Z_ERR_CONFIG_INVALID_VALUE` for a segment profile refused,
/// a shape whose `streams` is not the protection's, or a `segment_bytes` that is not the profile's;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the receiver; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is writable; `storage` is writable for `len` bytes, left to the receiver until it is
/// dropped; `shape` and `options` are null or structs of their `struct_size`; `protection` and
/// `on_transfer` are null or moved handles of the program's; `segment_profile_json` is null or a
/// NUL-terminated C string; `time_base` is null or a loan of a live time base; `refusal` is null or
/// writable.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_transfer_receiver_new_in(
    this_: *mut zext_owned_transfer_receiver_t,
    storage: *mut u8,
    len: usize,
    shape: *const zext_transfer_shape_t,
    protection: *mut zext_moved_e2e_receiver_t,
    segment_profile_json: *const c_char,
    time_base: TimeBaseLoan,
    options: *const zext_transfer_receiver_options_t,
    on_transfer: *mut zext_moved_closure_transfer_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        let protection = take_receiver(protection);
        let on_transfer = TransferClosure::take(on_transfer);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        let Some(protection) = protection else {
            return Z_ERR_NULL;
        };
        let Some(mut storage) = Lent::new(storage.cast(), len) else {
            return Z_ERR_NULL;
        };
        if segment_profile_json.is_null() {
            return Z_ERR_NULL;
        }
        let shape = match crate::sized_in::read_in(shape) {
            Ok(shape) => shape,
            Err(code) => return code,
        };
        let read = if options.is_null() {
            Ok(Default::default())
        } else {
            crate::sized_in::read_in(options)
        };
        let options: zext_transfer_receiver_options_t = match read {
            Ok(options) => options,
            Err(code) => return code,
        };
        let Some(text) = utf8_arg(segment_profile_json) else {
            return Z_EINVAL;
        };
        let profile = match SegmentProfile::parse(text) {
            Ok(profile) => profile,
            Err(why) => {
                return refuse_document(refusal, "segment profile: ", &why, why.is_no_room());
            }
        };
        if shape.streams != protection.streams() {
            return refuse_told(
                refusal,
                try_sentence![
                    "shape: ",
                    shape.streams,
                    " stream(s), and the protection keeps ",
                    protection.streams()
                ],
            );
        }
        if let Some(bytes) = profile.segment_bytes() {
            if bytes != shape.segment_bytes as u64 {
                return refuse_told(
                    refusal,
                    try_sentence![
                        "shape: segments of ",
                        shape.segment_bytes,
                        " bytes, and the segment profile's offsets count segments of ",
                        bytes
                    ],
                );
            }
        }
        let Some((one, per_stream)) = one_stream(&shape, profile.offset_unit().into()) else {
            return Z_EINVAL;
        };
        let Some(need) = per_stream.checked_mul(shape.streams) else {
            return Z_EINVAL;
        };
        if storage.fits(1, need).is_err() {
            return Z_EINVAL;
        }
        let clock = match Clock::of(time_base) {
            Ok(clock) => clock,
            Err(code) => return code,
        };
        let timeouts = TransferTimeouts {
            silence_ms: u64::from(options.silence_ms),
            whole_ms: u64::from(options.whole_ms),
        };
        let Ok(mut streams) = heap_rows(shape.streams) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        for _ in 0..shape.streams {
            // One of the `need` bytes' parts each, so every stream finds one.
            let Some(part) = storage.split(per_stream) else {
                return Z_EINVAL;
            };
            match Reassembler::new(part.into_bytes(), one, timeouts) {
                Ok(joining) => streams.push(joining),
                Err(_) => return Z_EINVAL,
            }
        }
        let state = State {
            protection,
            profile,
            streams,
            time: Time::new(clock),
            counts: DoorCounts::default(),
            on_transfer,
        };
        adopt(&mut (*this_).handle, state)
    })
}

/// Judge `frame`, received now on `stream` (0 under sender keying, where the protection chooses),
/// join its segment and write the receipt; `verdict` (may be null) receives the protection's
/// verdict. The closure is told first of a transfer the frame let go, then of the one it completed.
///
/// Returns `Z_OK` with the receipt, whatever its outcome; `Z_EINVAL` for a stream the protection does
/// not have (the receipt zeroed, nothing moved), and for a `struct_size` short of its struct, nothing
/// written then; `Z_ERR_NULL` for a null receiver or receipt, the gravestone, or a null frame with a
/// length.
///
/// # Safety
/// `this_` is null or a loaned receiver; `frame` is readable for `len` bytes; `receipt` and `verdict`
/// are null or structs of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_receive(
    this_: *const zext_loaned_transfer_receiver_t,
    stream: usize,
    frame: *const u8,
    len: usize,
    receipt: *mut zext_transfer_receipt_t,
    verdict: *mut zext_e2e_verdict_t,
) -> ZResult {
    guarded(|| {
        let receipt = match Out::of(receipt) {
            Ok(receipt) => receipt,
            Err(code) => return code,
        };
        let verdict = if verdict.is_null() {
            None
        } else {
            match Out::of(verdict) {
                Ok(verdict) => Some(verdict),
                Err(code) => return code,
            }
        };
        receipt.put(&zext_transfer_receipt_t::default());
        if let Some(verdict) = &verdict {
            verdict.put(&zext_e2e_verdict_t::default());
        }
        let Some(state) = behind::<State>(word(this_)) else {
            return Z_ERR_NULL;
        };
        if frame.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        match locked(state).receive(stream, bytes_arg(frame, len)) {
            Some((answer, judged)) => {
                receipt.put(&answer);
                if let Some(verdict) = &verdict {
                    verdict.put(&judged);
                }
                Z_OK
            }
            None => Z_EINVAL,
        }
    })
}

/// Judge every stream's open transfer at the time now and let go those whose time ran out,
/// telling the closure of each; `out_ended` (may be null) receives how many.
///
/// Returns `Z_ERR_NULL` for a null receiver or the gravestone and `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned receiver; `out_ended` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_poll(
    this_: *const zext_loaned_transfer_receiver_t,
    out_ended: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(state) = behind::<State>(word(this_)) else {
            return Z_ERR_NULL;
        };
        let ended = locked(state).poll();
        if !out_ended.is_null() {
            *out_ended = ended;
        }
        Z_OK
    })
}

/// Forget the stream's transfers and its held message, the counts kept: an open transfer is let
/// go and told to the closure.
///
/// Returns `Z_ERR_NULL` for a null receiver or the gravestone; `Z_EINVAL` for a stream the receiver does
/// not have; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a mutably loaned receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_reset(
    this_: *mut zext_loaned_transfer_receiver_t,
    stream: usize,
) -> ZResult {
    guarded(|| {
        let Some(state) = behind::<State>(word(this_)) else {
            return Z_ERR_NULL;
        };
        let mut state = locked(state);
        let Some(joining) = state.streams.get_mut(stream) else {
            return Z_EINVAL;
        };
        if let Some(ended) = joining.reset() {
            state.tell(&zext_transfer_event_t::ended(stream, &ended));
        }
        Z_OK
    })
}

/// Where `stream` stands: `ZEXT_TRANSFER_IDLE`, `_RECEIVING` or `_COMPLETE`, and
/// `ZEXT_TRANSFER_NO_RECEIVER` for a null receiver, the gravestone or no such stream.
///
/// # Safety
/// `this_` is null or a loaned receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_get_phase(
    this_: *const zext_loaned_transfer_receiver_t,
    stream: usize,
) -> zext_transfer_phase_t {
    guard_val(|| {
        let Some(state) = behind::<State>(word(this_)) else {
            return ZEXT_TRANSFER_NO_RECEIVER;
        };
        match locked(state).streams.get(stream).map(Reassembler::phase) {
            Some(Phase::Idle) => ZEXT_TRANSFER_IDLE,
            Some(Phase::Receiving) => ZEXT_TRANSFER_RECEIVING,
            Some(Phase::Complete) => ZEXT_TRANSFER_COMPLETE,
            None => ZEXT_TRANSFER_NO_RECEIVER,
        }
    })
}

/// What the receiver has done since it was made, across its streams, written to `out`.
///
/// Returns `Z_ERR_NULL` for a null receiver, the gravestone or a null `out`; `Z_EINVAL` for a
/// `struct_size` short of the struct, nothing written then; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned receiver; `out` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_get_counts(
    this_: *const zext_loaned_transfer_receiver_t,
    out: *mut zext_transfer_counts_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(state) = behind::<State>(word(this_)) else {
            return Z_ERR_NULL;
        };
        out.put(&locked(state).counts());
        Z_OK
    })
}

/// Borrow a receiver. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_loan(
    this_: *const zext_owned_transfer_receiver_t,
) -> *const zext_loaned_transfer_receiver_t {
    this_.cast::<zext_loaned_transfer_receiver_t>()
}

/// Borrow a receiver mutably, for the door that resets a stream. A pointer cast, as the loan is.
///
/// # Safety
/// `this_` is null or an owned receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_loan_mut(
    this_: *mut zext_owned_transfer_receiver_t,
) -> *mut zext_loaned_transfer_receiver_t {
    this_.cast::<zext_loaned_transfer_receiver_t>()
}

/// The moved form of a receiver, for `zext_transfer_receiver_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_move(
    this_: *mut zext_owned_transfer_receiver_t,
) -> *mut zext_moved_transfer_receiver_t {
    this_.cast::<zext_moved_transfer_receiver_t>()
}

/// Release a receiver and leave the gravestone: the storage is the program's again once this
/// returns, the time base's hold has ended and the closure's drop has run. A second drop, and a
/// drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_receiver_drop(this_: *mut zext_moved_transfer_receiver_t) {
    crate::abi::owned_row!(drop zext_owned_transfer_receiver_t, zext_transfer_receiver_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_transfer_receiver_t>::facts());
}

/// Let go of the receiver a live handle holds.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_receiver(handle: *mut c_void) {
    free_held::<State>(handle);
}

crate::abi::impl_type_facts!(
    zext_owned_transfer_receiver_t,
    Some(free_receiver as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_transfer_receiver_null(
    this_: *mut zext_owned_transfer_receiver_t,
) {
    crate::abi::owned_row!(
        null zext_owned_transfer_receiver_t,
        zext_internal_transfer_receiver_null,
    );
    if !this_.is_null() {
        (*this_).handle = core::ptr::null_mut();
    }
}

/// Whether the slot holds a receiver.
///
/// # Safety
/// `this_` is null or an owned receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_transfer_receiver_check(
    this_: *const zext_owned_transfer_receiver_t,
) -> bool {
    crate::abi::owned_row!(
        check zext_owned_transfer_receiver_t,
        zext_internal_transfer_receiver_check,
    );
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
    use core::cell::RefCell;

    use wz_app_frame::e2e_frame::Values;
    use wz_app_frame::e2e_profile::Profile;
    use wz_app_frame::e2e_stream_sender::{SenderOptions, StreamSender};
    use wz_app_frame::segment_sender::{Rollover, SegmentSender};
    use wz_app_frame::transfer_sender::TransferSender;

    use super::*;
    use crate::bytes::{
        z_internal_string_check, z_string_data, z_string_drop, z_string_len, z_string_loan,
        z_string_move,
    };
    use crate::closures::{zext_closure_transfer, zext_transfer_event_t as Event};
    use crate::e2e_receiver::{
        zext_e2e_receiver_move, zext_e2e_receiver_new, zext_owned_e2e_receiver_t,
    };
    use crate::e2e_verdict::{ZEXT_E2E_FIRST, ZEXT_E2E_INTEGRITY};

    /// A CRC-16 over a one-byte counter, a two-byte length and the payload.
    const PROTECTION: &str = r#"{
      "name": "syn-transfer",
      "fields": [
        {"name": "crc", "bytes": 2},
        {"name": "counter", "bytes": 1},
        {"name": "length", "bytes": 2}
      ],
      "crc": {"field": "crc", "width": 16, "poly": "0x8005", "init": "0x0000",
              "refin": true, "refout": true, "xorout": "0x0000",
              "cover": ["counter", "length", "@payload"]},
      "length": {"field": "length", "counts": "frame"},
      "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 0}
    }"#;

    /// A mark, a one-byte number, a two-byte size and an offset in segments of 4 bytes, and a
    /// last flag.
    const SEGMENTS: &str = concat!(
        r#"{"name":"t","segments":{"fields":["#,
        r#"{"name":"mark","bytes":1,"equals":"0x5A"},"#,
        r#"{"name":"number","bytes":1},"#,
        r#"{"name":"size","bytes":2},"#,
        r#"{"name":"at","bytes":2},"#,
        r#"{"name":"end","bytes":1}],"#,
        r#""transfer":"number","total":"size","offset":"at","last":"end","#,
        r#""offset_unit":"segments","segment_bytes":4,"total_max":64}}"#
    );

    const MESSAGE: &[u8; 10] = b"0123456789";

    /// The sending side the frames come from: the transfer sender of the same two profiles.
    struct Sending(TransferSender);

    impl Sending {
        fn new(first_transfer: u64) -> Self {
            let segments = SegmentSender::new(SEGMENTS, "{}", first_transfer, Rollover::Refuse)
                .expect("a segment sender");
            let protection = StreamSender::new(
                Profile::parse(PROTECTION).expect("a protection profile"),
                Values::new(),
                SenderOptions::default(),
            )
            .expect("a protection");
            Self(TransferSender::new(segments, protection, 0, 4).expect("a transfer sender"))
        }

        fn frames(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
            let mut area = vec![0u8; self.0.area_bytes()];
            let mut out = Vec::new();
            self.0
                .send(message, &mut area, |frame| {
                    out.push(frame.to_vec());
                    Ok::<(), ()>(())
                })
                .expect("sent");
            out
        }
    }

    /// One event as the closure heard it: the transfer, the ending, the message, the bytes received
    /// and the total.
    type Heard = (u64, u8, Option<Vec<u8>>, usize, u64);

    /// What the closure was told: the transfer, the ending, the message and the bytes received.
    #[derive(Default)]
    struct Told {
        events: RefCell<Vec<Heard>>,
        drops: RefCell<usize>,
    }

    unsafe extern "C" fn on_transfer(event: *const Event, context: *mut c_void) {
        let told = &*context.cast_const().cast::<Told>();
        let event = &*event.cast::<zext_transfer_event_t>();
        let message = (!event.message.is_null())
            .then(|| core::slice::from_raw_parts(event.message, event.received).to_vec());
        told.events.borrow_mut().push((
            event.transfer,
            event.ending,
            message,
            event.received,
            event.total,
        ));
    }

    unsafe extern "C" fn on_drop(context: *mut c_void) {
        let told = &*context.cast_const().cast::<Told>();
        *told.drops.borrow_mut() += 1;
    }

    fn closure_of(told: &Told) -> zext_owned_closure_transfer_t {
        // Made through its C doors, as a program makes it: the null door, then the constructor.
        let mut closure = core::mem::MaybeUninit::<zext_owned_closure_transfer_t>::uninit();
        // SAFETY: a local closure, its context a tally that outlives the receiver in each test;
        // the null door writes every field before the constructor reads the place.
        unsafe {
            crate::closures::zext_internal_closure_transfer_null(closure.as_mut_ptr());
            zext_closure_transfer(
                closure.as_mut_ptr(),
                Some(on_transfer),
                Some(on_drop),
                core::ptr::from_ref(told).cast_mut().cast::<c_void>(),
            );
            closure.assume_init()
        }
    }

    fn protection() -> zext_owned_e2e_receiver_t {
        let profile = alloc::ffi::CString::new(PROTECTION).expect("no NUL");
        let mut owned = zext_owned_e2e_receiver_t {
            handle: core::ptr::null_mut(),
        };
        // SAFETY: a local handle and a C string that outlive the call.
        let code = unsafe {
            zext_e2e_receiver_new(
                &mut owned,
                profile.as_ptr(),
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK);
        owned
    }

    fn shape(streams: usize) -> zext_transfer_shape_t {
        zext_transfer_shape_t {
            total_max: 64,
            segment_bytes: 4,
            streams,
            ..zext_transfer_shape_t::default()
        }
    }

    /// The text a refusal slot holds, the slot dropped; empty for the gravestone.
    unsafe fn take_text(slot: &mut z_owned_string_t) -> String {
        if !z_internal_string_check(slot) {
            return String::new();
        }
        let text = z_string_loan(slot);
        let bytes = bytes_arg(z_string_data(text).cast::<u8>(), z_string_len(text));
        let out = String::from_utf8_lossy(bytes).into_owned();
        z_string_drop(z_string_move(slot));
        out
    }

    /// A receiver made through the door over `storage`, or the code and the refusal it answered.
    unsafe fn made(
        storage: &mut [u8],
        shape: &zext_transfer_shape_t,
        segments: &str,
        options: Option<&zext_transfer_receiver_options_t>,
        told: Option<&Told>,
    ) -> Result<zext_owned_transfer_receiver_t, (ZResult, String)> {
        let mut judge = protection();
        let mut closure = told.map(closure_of);
        let text = alloc::ffi::CString::new(segments).expect("no NUL");
        let mut owned = zext_owned_transfer_receiver_t {
            handle: core::ptr::without_provenance_mut::<c_void>(0x10),
        };
        let mut refusal: z_owned_string_t = core::mem::zeroed();
        let code = zext_transfer_receiver_new_in(
            &mut owned,
            storage.as_mut_ptr(),
            storage.len(),
            shape,
            zext_e2e_receiver_move(&mut judge),
            text.as_ptr(),
            core::ptr::null(),
            options.map_or(core::ptr::null(), core::ptr::from_ref),
            closure
                .as_mut()
                .map_or(core::ptr::null_mut(), |c| zext_closure_transfer_move(c)),
            &mut refusal,
        );
        assert!(
            judge.handle.is_null(),
            "the protection is taken on every path"
        );
        if let Some(closure) = &closure {
            assert!(closure.call.is_none(), "the closure is taken on every path");
        }
        let text = take_text(&mut refusal);
        if code == Z_OK {
            assert!(text.is_empty());
            Ok(owned)
        } else {
            assert!(
                owned.handle.is_null(),
                "a refused receiver is the gravestone"
            );
            Err((code, text))
        }
    }

    unsafe fn receive(
        owned: &zext_owned_transfer_receiver_t,
        frame: &[u8],
    ) -> (zext_transfer_receipt_t, zext_e2e_verdict_t) {
        let mut receipt = zext_transfer_receipt_t::default();
        let mut verdict = zext_e2e_verdict_t::default();
        let code = zext_transfer_receiver_receive(
            zext_transfer_receiver_loan(owned),
            0,
            frame.as_ptr(),
            frame.len(),
            &mut receipt,
            &mut verdict,
        );
        assert_eq!(code, Z_OK);
        (receipt, verdict)
    }

    unsafe fn counts(owned: &zext_owned_transfer_receiver_t) -> zext_transfer_counts_t {
        let mut out = zext_transfer_counts_t {
            struct_size: core::mem::size_of::<zext_transfer_counts_t>(),
            ..zext_transfer_counts_t::default()
        };
        assert_eq!(
            zext_transfer_receiver_get_counts(zext_transfer_receiver_loan(owned), &mut out),
            Z_OK
        );
        out
    }

    unsafe fn gone(owned: &mut zext_owned_transfer_receiver_t) {
        zext_transfer_receiver_drop(zext_transfer_receiver_move(owned));
        assert!(!zext_internal_transfer_receiver_check(owned));
    }

    /// One stream's storage is the longest message and one bit per segment: 64 + 2 bytes for 16
    /// segments of 4. A shape of no message or no segment, a struct short of its size, and null
    /// arguments are refused. Turned red by storage that leaves out the map, or a shape read past
    /// the program's struct.
    #[test]
    fn the_storage_of_one_stream_is_the_message_and_its_map() {
        let mut out = usize::MAX;
        // SAFETY: local structs and slots.
        unsafe {
            assert_eq!(
                zext_transfer_receiver_storage_size(&shape(1), &mut out),
                Z_OK
            );
            assert_eq!(out, 66);
            for (total_max, segment_bytes) in [(0, 4), (64, 0)] {
                let refused = zext_transfer_shape_t {
                    total_max,
                    segment_bytes,
                    ..shape(1)
                };
                assert_eq!(
                    zext_transfer_receiver_storage_size(&refused, &mut out),
                    Z_EINVAL
                );
            }
            let short = zext_transfer_shape_t {
                struct_size: core::mem::size_of::<zext_transfer_shape_t>() - 1,
                ..shape(1)
            };
            assert_eq!(
                zext_transfer_receiver_storage_size(&short, &mut out),
                Z_EINVAL
            );
            assert_eq!(
                zext_transfer_receiver_storage_size(core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_transfer_receiver_storage_size(&shape(1), core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
        assert_eq!(out, 66, "a refusal writes nothing");
    }

    /// The options are sized by the program: the default door writes no further than the
    /// program's `struct_size` and the door reads no further. Turned red by a default that writes the
    /// whole struct whatever its size.
    #[test]
    fn the_options_and_the_shape_are_read_no_further_than_their_size() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            RECEIVER_DEFAULTS,
            &zext_transfer_receiver_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_transfer_receiver_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds(
            &zext_transfer_receiver_options_t::default(),
            Z_OK,
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            |at| unsafe { crate::sized_in::read_in(at) }.map_or_else(|code| code, |_| Z_OK),
        );
        crate::sized_in::the_size_rule_holds(&shape(1), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { crate::sized_in::read_in(at) }.map_or_else(|code| code, |_| Z_OK)
        });
    }

    /// A receipt and counts are refused, untouched, to a struct a byte short of their own, before
    /// the receiver is read. Turned red by a write before the size is read.
    #[test]
    fn a_receipt_or_counts_short_of_their_struct_are_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_transfer_receipt_t, _>(
            |out| {
                // SAFETY: `out` is a live struct; no receiver or frame is named.
                unsafe {
                    zext_transfer_receiver_receive(
                        core::ptr::null(),
                        0,
                        core::ptr::null(),
                        0,
                        out,
                        core::ptr::null_mut(),
                    )
                }
            },
            Z_EINVAL,
        );
        crate::sized::a_short_struct_is_refused_untouched::<zext_transfer_counts_t, _>(
            // SAFETY: `out` is a live struct; no receiver is named.
            |out| unsafe { zext_transfer_receiver_get_counts(core::ptr::null(), out) },
            Z_EINVAL,
        );
    }

    /// The segments of a message, out of order, join into it: the receipts say what each did,
    /// the completing one points at the message, the closure is told of it once with the
    /// message, and the counts and the phase follow. Turned red by a payload joined from the
    /// wrong bytes, a completed message not handed back, or an outcome mapped to another value.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn the_segments_of_a_message_join_into_it_and_the_closure_is_told() {
        let told = Told::default();
        let mut storage = vec![0u8; 66];
        let mut sending = Sending::new(3);
        let frames = sending.frames(MESSAGE);
        assert_eq!(frames.len(), 3);
        // SAFETY: the storage, the tally and every handle outlive the receiver, dropped below.
        unsafe {
            let mut owned =
                made(&mut storage, &shape(1), SEGMENTS, None, Some(&told)).expect("a receiver");
            let this = zext_transfer_receiver_loan(&owned);
            assert_eq!(
                zext_transfer_receiver_get_phase(this, 0),
                ZEXT_TRANSFER_IDLE
            );

            let (first, verdict) = receive(&owned, &frames[0]);
            assert_eq!(verdict.status, ZEXT_E2E_FIRST);
            assert_eq!(
                (first.outcome, first.transfer, first.stream, first.missing),
                (ZEXT_TRANSFER_FIRST, 3, 0, 0)
            );
            assert!(first.message.is_null());
            assert_eq!(
                zext_transfer_receiver_get_phase(this, 0),
                ZEXT_TRANSFER_RECEIVING
            );

            let (last, _) = receive(&owned, &frames[2]);
            assert_eq!(
                (last.outcome, last.missing, last.out_of_order),
                (ZEXT_TRANSFER_CONTINUING, 1, false)
            );

            let (again, _) = receive(&owned, &frames[0]);
            assert_eq!(again.outcome, ZEXT_TRANSFER_DUPLICATE);

            let (closing, _) = receive(&owned, &frames[1]);
            assert_eq!(
                (closing.outcome, closing.out_of_order, closing.missing),
                (ZEXT_TRANSFER_CLOSING, true, 0)
            );
            assert_eq!(
                core::slice::from_raw_parts(closing.message, closing.message_len),
                MESSAGE
            );
            assert_eq!(
                zext_transfer_receiver_get_phase(this, 0),
                ZEXT_TRANSFER_COMPLETE
            );
            assert_eq!(
                *told.events.borrow(),
                vec![(3, ZEXT_TRANSFER_ENDING_NONE, Some(MESSAGE.to_vec()), 10, 10)]
            );
            let counted = counts(&owned);
            assert_eq!((counted.completed, counted.duplicates), (1, 1));
            assert_eq!(*told.drops.borrow(), 0);
            gone(&mut owned);
        }
        assert_eq!(
            *told.drops.borrow(),
            1,
            "the closure goes with the receiver"
        );
    }

    /// A segment of the next transfer lets the open one go: the receipt names it and what it had
    /// received, and the closure is told before anything completes. A reset lets the next one
    /// go the same way. Turned red by an ending left out of the receipt or the closure.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_transfer_let_go_is_named_in_the_receipt_and_told() {
        let told = Told::default();
        let mut storage = vec![0u8; 66];
        let mut sending = Sending::new(3);
        let older = sending.frames(MESSAGE);
        let newer = sending.frames(MESSAGE);
        // SAFETY: as above.
        unsafe {
            let mut owned =
                made(&mut storage, &shape(1), SEGMENTS, None, Some(&told)).expect("a receiver");
            receive(&owned, &older[0]);
            let (next, _) = receive(&owned, &newer[0]);
            assert_eq!(
                (next.outcome, next.transfer, next.ended, next.ended_transfer),
                (ZEXT_TRANSFER_FIRST, 4, ZEXT_TRANSFER_ENDING_SUPERSEDED, 3)
            );
            assert_eq!(next.ended_received, 4);
            assert_eq!(
                *told.events.borrow(),
                vec![(3, ZEXT_TRANSFER_ENDING_SUPERSEDED, None, 4, 10)]
            );

            let this = zext_transfer_receiver_loan_mut(&mut owned);
            assert_eq!(zext_transfer_receiver_reset(this, 1), Z_EINVAL);
            assert_eq!(zext_transfer_receiver_reset(this, 0), Z_OK);
            assert_eq!(
                told.events.borrow()[1],
                (4, ZEXT_TRANSFER_ENDING_RESET, None, 4, 10)
            );
            assert_eq!(
                zext_transfer_receiver_get_phase(this, 0),
                ZEXT_TRANSFER_IDLE
            );
            let counted = counts(&owned);
            assert_eq!((counted.superseded, counted.reset), (1, 1));
            gone(&mut owned);
        }
    }

    /// A frame the protection finds damaged, a protected payload that is no segment, and a stream
    /// the protection does not have each answer without joining anything, the first two counted.
    /// Turned red by a damaged frame's payload joined, or a payload of the wrong mark joined.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn what_is_not_an_intact_segment_joins_nothing() {
        let mut storage = vec![0u8; 66];
        let mut sending = Sending::new(3);
        let mut frames = sending.frames(MESSAGE);
        let mut other = StreamSender::new(
            Profile::parse(PROTECTION).expect("a protection profile"),
            Values::new(),
            SenderOptions::default(),
        )
        .expect("a protection");
        let mut buffer = [0u8; 32];
        let written = other
            .protect_into(0, b"\x00not a segment", &mut buffer)
            .expect("protected");
        // SAFETY: as above.
        unsafe {
            let mut owned =
                made(&mut storage, &shape(1), SEGMENTS, None, None).expect("a receiver");
            let (plain, verdict) = receive(&owned, &buffer[..written.len]);
            assert_eq!(verdict.status, ZEXT_E2E_FIRST);
            assert_eq!(plain.outcome, ZEXT_TRANSFER_NOT_SEGMENT);

            let end = frames[0].len() - 1;
            frames[0][end] ^= 0xFF;
            let (damaged, verdict) = receive(&owned, &frames[0]);
            assert_eq!(verdict.status, ZEXT_E2E_INTEGRITY);
            assert_eq!(damaged.outcome, ZEXT_TRANSFER_NOT_INTACT);
            let this = zext_transfer_receiver_loan(&owned);
            assert_eq!(
                zext_transfer_receiver_get_phase(this, 0),
                ZEXT_TRANSFER_IDLE
            );

            let mut receipt = zext_transfer_receipt_t {
                transfer: 9,
                ..zext_transfer_receipt_t::default()
            };
            assert_eq!(
                zext_transfer_receiver_receive(
                    this,
                    1,
                    frames[1].as_ptr(),
                    frames[1].len(),
                    &mut receipt,
                    core::ptr::null_mut(),
                ),
                Z_EINVAL
            );
            assert_eq!(receipt, zext_transfer_receipt_t::default());
            assert_eq!(
                zext_transfer_receiver_receive(
                    this,
                    0,
                    core::ptr::null(),
                    4,
                    &mut receipt,
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_transfer_receiver_get_phase(this, 1),
                ZEXT_TRANSFER_NO_RECEIVER
            );
            let counted = counts(&owned);
            assert_eq!((counted.not_segment, counted.not_intact), (1, 1));
            gone(&mut owned);
            gone(&mut owned);
            assert_eq!(
                zext_transfer_receiver_get_phase(zext_transfer_receiver_loan(&owned), 0),
                ZEXT_TRANSFER_NO_RECEIVER
            );
            assert_eq!(
                zext_transfer_receiver_poll(
                    zext_transfer_receiver_loan(&owned),
                    core::ptr::null_mut()
                ),
                Z_ERR_NULL
            );
        }
    }

    /// A segment that does not fit the shape is refused with its reason in the receipt and
    /// counted. Turned red by a refusal mapped to another value.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_segment_the_shape_refuses_is_answered_with_its_reason() {
        let mut storage = vec![0u8; 2 * 12];
        let small = zext_transfer_shape_t {
            total_max: 8,
            ..shape(1)
        };
        let mut sending = Sending::new(3);
        let frames = sending.frames(MESSAGE);
        // SAFETY: as above.
        unsafe {
            let mut owned = made(&mut storage, &small, SEGMENTS, None, None).expect("a receiver");
            let (refused, _) = receive(&owned, &frames[0]);
            assert_eq!(
                (refused.outcome, refused.refusal),
                (ZEXT_TRANSFER_REFUSED, ZEXT_TRANSFER_REFUSAL_TOTAL_PAST_MAX)
            );
            assert_eq!(counts(&owned).refused, 1);
            gone(&mut owned);
        }
        for refusal in Refusal::ALL {
            let (outcome, value) = outcome_of(Outcome::Refused(refusal));
            assert_eq!(outcome, ZEXT_TRANSFER_REFUSED);
            assert_ne!(value, ZEXT_TRANSFER_REFUSAL_NONE, "{refusal:?}");
        }
    }

    /// The receiver is refused what its parts cannot carry, taking the protection and the
    /// closure every time: a segment profile refused, a shape whose streams or segment size are
    /// not the profile's and the protection's, storage short of the shape, and null arguments.
    /// Turned red by a refusal that leaves a handle, or that keeps the closure.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_receiver_is_refused_what_its_parts_cannot_carry() {
        let told = Told::default();
        let mut storage = vec![0u8; 66];
        // SAFETY: as above.
        unsafe {
            let (code, text) = made(&mut storage, &shape(1), "{}", None, Some(&told))
                .err()
                .expect("refused");
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            let profile = SegmentProfile::parse("{}").expect_err("refused");
            assert_eq!(text, alloc::format!("segment profile: {profile}"));
            assert_eq!(*told.drops.borrow(), 1, "the closure went with the refusal");

            let (code, text) = made(&mut storage, &shape(2), SEGMENTS, None, None)
                .err()
                .expect("refused");
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            assert_eq!(text, "shape: 2 stream(s), and the protection keeps 1");

            let wide = zext_transfer_shape_t {
                segment_bytes: 8,
                ..shape(1)
            };
            let (code, text) = made(&mut storage, &wide, SEGMENTS, None, None)
                .err()
                .expect("refused");
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            assert_eq!(
                text,
                "shape: segments of 8 bytes, and the segment profile's offsets count segments of 4"
            );

            let (code, _) = made(&mut storage[..65], &shape(1), SEGMENTS, None, None)
                .err()
                .expect("refused");
            assert_eq!(code, Z_EINVAL, "storage a byte short");
            let none = zext_transfer_shape_t {
                total_max: 0,
                ..shape(1)
            };
            let (code, _) = made(&mut storage, &none, SEGMENTS, None, None)
                .err()
                .expect("refused");
            assert_eq!(code, Z_EINVAL);

            let mut owned = zext_owned_transfer_receiver_t {
                handle: core::ptr::without_provenance_mut::<c_void>(0x10),
            };
            let text = alloc::ffi::CString::new(SEGMENTS).expect("no NUL");
            let code = zext_transfer_receiver_new_in(
                &mut owned,
                storage.as_mut_ptr(),
                storage.len(),
                &shape(1),
                core::ptr::null_mut(),
                text.as_ptr(),
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_ERR_NULL, "no protection");
            assert!(owned.handle.is_null());
            let mut judge = protection();
            assert_eq!(
                zext_transfer_receiver_new_in(
                    core::ptr::null_mut(),
                    storage.as_mut_ptr(),
                    storage.len(),
                    &shape(1),
                    zext_e2e_receiver_move(&mut judge),
                    text.as_ptr(),
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL
            );
            assert!(
                judge.handle.is_null(),
                "taken, and dropped, though there is no receiver"
            );
        }
    }

    /// The elapsed time adds each reading's wrapping distance from the one before it, so it
    /// passes the 32-bit wrap whole; a reading that fails lets no time pass, and the first
    /// reading is the origin. Turned red by a subtraction that does not wrap.
    #[test]
    fn the_elapsed_time_passes_the_wrap_of_its_readings() {
        let mut elapsed = Elapsed::default();
        assert_eq!(elapsed.advance(None), 0);
        assert_eq!(elapsed.advance(Some(u32::MAX - 4)), 0);
        assert_eq!(elapsed.advance(Some(u32::MAX)), 4);
        assert_eq!(elapsed.advance(None), 4);
        assert_eq!(elapsed.advance(Some(5)), 10);
    }

    /// An open transfer silent for longer than the limit is let go by the poll and told; one
    /// within it is not. Turned red by a poll that reads another clock, or a limit not applied.
    #[cfg(feature = "time-base")]
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_silent_transfer_is_let_go_by_the_poll() {
        use crate::time_base::{
            zext_owned_time_base_t, zext_time_base_drop, zext_time_base_loan, zext_time_base_move,
            zext_time_base_new, zext_time_base_t,
        };
        use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

        unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
            (*context.cast_const().cast::<AtomicU64>()).load(SeqCst)
        }

        let now = AtomicU64::new(1_000_000_000);
        let calls = zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: core::ptr::from_ref(&now).cast_mut().cast::<c_void>(),
            now_ns: Some(now_ns),
            drop: None,
        };
        let told = Told::default();
        let mut storage = vec![0u8; 66];
        let mut sending = Sending::new(3);
        let frames = sending.frames(MESSAGE);
        let options = zext_transfer_receiver_options_t {
            silence_ms: 10,
            ..zext_transfer_receiver_options_t::default()
        };
        // SAFETY: as above; the time base is held by the receiver until its drop.
        unsafe {
            let mut time_base: zext_owned_time_base_t = core::mem::zeroed();
            // All zero, as a C program gives it.
            let base_storage: &mut crate::time_base::zext_time_base_storage_t =
                alloc::boxed::Box::leak(alloc::boxed::Box::new(core::mem::zeroed()));
            assert_eq!(
                zext_time_base_new(&mut time_base, base_storage, &calls),
                Z_OK
            );
            let mut judge = protection();
            let mut closure = closure_of(&told);
            let text = alloc::ffi::CString::new(SEGMENTS).expect("no NUL");
            let mut owned = zext_owned_transfer_receiver_t {
                handle: core::ptr::null_mut(),
            };
            assert_eq!(
                zext_transfer_receiver_new_in(
                    &mut owned,
                    storage.as_mut_ptr(),
                    storage.len(),
                    &shape(1),
                    zext_e2e_receiver_move(&mut judge),
                    text.as_ptr(),
                    zext_time_base_loan(&time_base),
                    &options,
                    zext_closure_transfer_move(&mut closure),
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            zext_time_base_drop(zext_time_base_move(&mut time_base));
            receive(&owned, &frames[0]);
            let this = zext_transfer_receiver_loan(&owned);
            let mut ended = usize::MAX;
            now.store(1_005_000_000, SeqCst);
            assert_eq!(zext_transfer_receiver_poll(this, &mut ended), Z_OK);
            assert_eq!(ended, 0);
            now.store(1_020_000_000, SeqCst);
            assert_eq!(zext_transfer_receiver_poll(this, &mut ended), Z_OK);
            assert_eq!(ended, 1);
            assert_eq!(
                *told.events.borrow(),
                vec![(3, ZEXT_TRANSFER_ENDING_SILENCE, None, 4, 10)]
            );
            assert_eq!(counts(&owned).timed_out, 1);
            gone(&mut owned);
        }
    }

    /// In a build without the time base's doors any time base is refused by name. Turned red by a
    /// door that reads the pointer.
    #[cfg(not(feature = "time-base"))]
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_time_base_in_a_build_without_one_is_refused() {
        let mut storage = vec![0u8; 66];
        let mut judge = protection();
        let text = alloc::ffi::CString::new(SEGMENTS).expect("no NUL");
        let mut owned = zext_owned_transfer_receiver_t {
            handle: core::ptr::null_mut(),
        };
        let foreign: TimeBaseLoan = core::ptr::NonNull::<u8>::dangling()
            .as_ptr()
            .cast_const()
            .cast();
        // SAFETY: local storage and handles; the pointer is refused before it is read.
        let code = unsafe {
            zext_transfer_receiver_new_in(
                &mut owned,
                storage.as_mut_ptr(),
                storage.len(),
                &shape(1),
                zext_e2e_receiver_move(&mut judge),
                text.as_ptr(),
                foreign,
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, crate::result::ZEXT_ERR_UNSUPPORTED);
        assert!(owned.handle.is_null());
    }
}
