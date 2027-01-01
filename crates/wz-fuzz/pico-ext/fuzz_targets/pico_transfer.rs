// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transfer receiver and the transfer sender of the pico C ABI (`zext_transfer_receiver_*`,
//! `zext_transfer_sender_*`): a receiver made over storage the target lends, from a protection
//! profile, a segment profile and a shape the fuzzer writes, and driven with frames it writes,
//! payloads it has a sender of the same protection protect, and messages a transfer sender of the
//! same two profiles cuts and protects, so the joining past the judge is reached.
//!
//! Input: a byte of choices, the longest message (two bytes), the segment size (one byte), the
//! silence and whole-transfer limits in ms (two bytes each, 0 no limit), the protection profile
//! (JSON, to a NUL), the segment profile (JSON, to a NUL), then the operations, each a unit behind
//! its two-byte little-endian length whose first byte chooses it:
//!
//! | op % 7 | operation |
//! |--------|-----------|
//! | 0      | the rest of the unit is received as a frame on stream `op / 8` (modulo one past the last) |
//! | 1      | the rest is protected by the sender on that stream and the frame received there |
//! | 2      | every stream's open transfer is judged against its limits |
//! | 3      | that stream is reset |
//! | 4      | that stream's phase and the receiver's counts are read |
//! | 5      | the rest is cut by the transfer sender and every frame received on that stream |
//! | 6      | the rest (eight bytes, little-endian, zero filled) is the transfer sender's next number |
//!
//! | choice bits | what they choose |
//! |-------------|------------------|
//! | 0..=2       | how many streams the shape and the protection keep (0 is refused) |
//! | 3           | the receiver tells a closure of each transfer completed or let go |
//! | 4           | the storage lent is one byte short of what the shape needs |
//! | 5..=6       | the transfer sender's rollover (2 and 3 are no rollover, refused) |
//!
//! Held beside not crashing: each door answers a code its documentation states; a refused making
//! leaves the gravestone, a made one leaves no refusal, and storage short of the shape is never
//! made into a receiver; the closure is dropped exactly once, made or refused; a receipt names a
//! joined message exactly for a closing or whole outcome, no longer than the longest message and
//! lying in the lent storage, and a refusal exactly for a refused one; a stream past the last is
//! refused with the receipt zeroed; the closure is handed a message exactly for a completed
//! transfer, whole; a reset leaves the stream idle; no count goes down; a dropped receiver answers
//! like a null one and drops again without harm. Of the transfer sender: an unknown rollover over
//! a protection it holds is refused with `Z_EINVAL` and a protection it does not hold with
//! `Z_ERR_NULL`; a made sender reports its first number and its largest frame, every frame it
//! hands on is no longer than that and counted in its result, a whole cut sends every segment, and a
//! number set is the one read back; the gravestone answers `Z_ERR_NULL` and reports nothing.

#![no_main]

use std::cell::Cell;
use std::ffi::{c_void, CString};

use libfuzzer_sys::fuzz_target;
use wz_capi_pico::closures::{
    zext_closure_transfer, zext_closure_transfer_move, zext_owned_closure_transfer_t,
    zext_transfer_event_t as Event,
};
use wz_capi_pico::e2e_receiver::{
    zext_e2e_receiver_move, zext_e2e_receiver_new, zext_e2e_receiver_options_default,
    zext_e2e_receiver_options_t, zext_owned_e2e_receiver_t,
};
use wz_capi_pico::e2e_sender::{
    zext_e2e_sender_drop, zext_e2e_sender_get_frame_size, zext_e2e_sender_loan,
    zext_e2e_sender_move, zext_e2e_sender_new, zext_e2e_sender_options_default,
    zext_e2e_sender_options_t, zext_e2e_sender_protect, zext_internal_e2e_sender_check,
    zext_owned_e2e_sender_t,
};
use wz_capi_pico::result::{ZResult, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_OK};
use wz_capi_pico::transfer_receiver::*;
use wz_capi_pico::transfer_sender::{
    zext_internal_transfer_sender_check, zext_internal_transfer_sender_null,
    zext_owned_transfer_sender_t, zext_transfer_result_t, zext_transfer_sender_drop,
    zext_transfer_sender_get_frame_size, zext_transfer_sender_get_next_number,
    zext_transfer_sender_loan, zext_transfer_sender_loan_mut, zext_transfer_sender_move,
    zext_transfer_sender_new, zext_transfer_sender_options_t, zext_transfer_sender_set_next,
    zext_transfer_sender_split, ZEXT_TRANSFER_ROLLOVER_RESTART,
};
use wz_fuzz_pico_ext::{empty_string, stated, take_string, Reader};
use wz_host_test_support::fed_input::units;

/// What the closure was told, and where the lent storage lies.
struct Told {
    drops: Cell<usize>,
    longest: usize,
    storage: (usize, usize),
}

fuzz_target!(|data: &[u8]| {
    let mut r = Reader::new(data);
    let choices = r.u8();
    let total_max = usize::from(r.u16());
    let segment_bytes = usize::from(r.u8());
    let silence_ms = u32::from(r.u16());
    let whole_ms = u32::from(r.u16());
    let protection = r.c_field();
    let segments = r.c_field();
    let ops = r.rest();

    let streams = usize::from(choices & 7);
    let shape = zext_transfer_shape_t {
        total_max,
        segment_bytes,
        streams,
        ..zext_transfer_shape_t::default()
    };
    let mut need = usize::MAX;
    // SAFETY: `shape` is a struct of its size; `need` is writable.
    let sized = unsafe { zext_transfer_receiver_storage_size(&shape, &mut need) };
    stated("transfer_receiver_storage_size", sized, &[Z_OK, Z_EINVAL]);
    let short = choices & 16 != 0;
    let mut storage = vec![0u8; if sized == Z_OK { need } else { 64 }];
    if short && sized == Z_OK {
        storage.pop();
    }
    let told = Told {
        drops: Cell::new(0),
        longest: total_max,
        storage: (storage.as_ptr() as usize, storage.len()),
    };

    let options = zext_transfer_receiver_options_t {
        silence_ms,
        whole_ms,
        ..zext_transfer_receiver_options_t::default()
    };
    let mut rx = new_receiver(
        &mut storage,
        &shape,
        &protection,
        &segments,
        &options,
        (choices & 8 != 0).then_some(&told),
    );
    let made = unsafe { zext_internal_transfer_receiver_check(&rx) };
    if made {
        assert_eq!(
            sized, Z_OK,
            "transfer_receiver_new_in: made over a shape the size refused"
        );
        assert!(
            !(short && need > 0),
            "transfer_receiver_new_in: made over storage short of the shape"
        );
    }
    let mut tx = new_sender(&protection, streams);
    let mut cutter = new_transfer_sender(
        &protection,
        &segments,
        segment_bytes,
        streams,
        (choices >> 5) & 3,
    );

    let mut counts = zext_transfer_counts_t::default();
    for unit in units(ops) {
        let Some((&op, rest)) = unit.split_first() else {
            continue;
        };
        // One stream past the last, so the refusal of a stream the receiver does not keep is met.
        let stream = usize::from(op >> 3) % (streams + 1);
        match op % 7 {
            0 => receive(&rx, stream, streams, rest, &told),
            1 => {
                if let Some(frame) = protect(&tx, stream, rest) {
                    receive(&rx, stream, streams, &frame, &told);
                }
            }
            2 => {
                let mut ended = usize::MAX;
                // SAFETY: `rx` is an owned receiver or the gravestone; `ended` is writable.
                let rc = unsafe {
                    zext_transfer_receiver_poll(zext_transfer_receiver_loan(&rx), &mut ended)
                };
                stated("transfer_receiver_poll", rc, &[Z_OK, Z_ERR_NULL]);
                assert_eq!(
                    rc == Z_OK,
                    made,
                    "transfer_receiver_poll: {rc} on a receiver made: {made}"
                );
                if rc == Z_OK {
                    assert!(
                        ended <= streams,
                        "transfer_receiver_poll: {ended} of {streams} ended"
                    );
                }
            }
            3 => reset(&mut rx, stream, streams, made),
            4 => read(&rx, stream, streams, made, &mut counts),
            5 => {
                for frame in split(&cutter, rest) {
                    receive(&rx, stream, streams, &frame, &told);
                }
            }
            _ => set_next(&mut cutter, rest),
        }
    }

    // SAFETY: an owned sender slot.
    unsafe { zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx)) };
    drop_transfer_sender(&mut cutter);
    drop_receiver(&mut rx);
    if choices & 8 != 0 {
        assert_eq!(
            told.drops.get(),
            1,
            "the closure was dropped {} time(s)",
            told.drops.get()
        );
    }
});

unsafe extern "C" fn on_transfer(event: *const Event, context: *mut c_void) {
    let told = &*context.cast_const().cast::<Told>();
    // The closure's event is the receiver's, which the closures name only by its size.
    let event = &*event.cast::<zext_transfer_event_t>();
    assert_eq!(
        event.struct_size,
        core::mem::size_of::<zext_transfer_event_t>(),
        "a transfer event of another size"
    );
    assert!(
        event.ending <= ZEXT_TRANSFER_ENDING_RESET,
        "an ending of no name: {}",
        event.ending
    );
    if event.ending == ZEXT_TRANSFER_ENDING_NONE {
        assert!(
            !event.message.is_null(),
            "a completed transfer handed no message"
        );
        assert_eq!(
            event.received as u64, event.total,
            "a completed transfer is not whole"
        );
        lies_in(told, event.message, event.received, "the closure's message");
    } else {
        assert!(
            event.message.is_null(),
            "a transfer let go handed a message"
        );
    }
}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    let told = &*context.cast_const().cast::<Told>();
    told.drops.set(told.drops.get() + 1);
}

/// A joined message is no longer than the longest and lies in the storage the target lent.
fn lies_in(told: &Told, message: *const u8, len: usize, what: &str) {
    assert!(
        len <= told.longest,
        "{what} of {len} bytes, past the longest {}",
        told.longest
    );
    let (start, size) = told.storage;
    let at = message as usize;
    assert!(
        at >= start && at.checked_add(len).is_some_and(|end| end <= start + size),
        "{what} at {at:#x} of {len} bytes lies outside the storage at {start:#x} of {size}"
    );
}

fn new_receiver(
    storage: &mut [u8],
    shape: &zext_transfer_shape_t,
    protection: &CString,
    segments: &CString,
    options: &zext_transfer_receiver_options_t,
    told: Option<&Told>,
) -> zext_owned_transfer_receiver_t {
    let mut judge: zext_owned_e2e_receiver_t = unsafe { core::mem::zeroed() };
    let mut judge_options: zext_e2e_receiver_options_t = unsafe { core::mem::zeroed() };
    judge_options.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
    // SAFETY: the options are writable; every argument of the making is valid for the call.
    let judged = unsafe {
        zext_e2e_receiver_options_default(&mut judge_options);
        judge_options.streams = shape.streams;
        zext_e2e_receiver_new(
            &mut judge,
            protection.as_ptr(),
            core::ptr::null(),
            &judge_options,
            core::ptr::null_mut(),
        )
    };
    let mut closure: Option<zext_owned_closure_transfer_t> = told.map(|told| {
        let mut closure: zext_owned_closure_transfer_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local closure whose context outlives the receiver.
        let rc = unsafe {
            zext_closure_transfer(
                &mut closure,
                Some(on_transfer),
                Some(on_drop),
                core::ptr::from_ref(told).cast_mut().cast::<c_void>(),
            )
        };
        assert_eq!(rc, Z_OK, "closure_transfer answered {rc}");
        closure
    });
    let mut this: zext_owned_transfer_receiver_t = unsafe { core::mem::zeroed() };
    let mut refusal = empty_string();
    // SAFETY: every argument is valid for the call; the storage outlives the receiver.
    let rc = unsafe {
        zext_transfer_receiver_new_in(
            &mut this,
            storage.as_mut_ptr(),
            storage.len(),
            shape,
            zext_e2e_receiver_move(&mut judge),
            segments.as_ptr(),
            core::ptr::null(),
            options,
            closure
                .as_mut()
                .map_or(core::ptr::null_mut(), |c| zext_closure_transfer_move(c)),
            &mut refusal,
        )
    };
    let why = unsafe { take_string("transfer_receiver_new_in", &mut refusal) };
    stated(
        "transfer_receiver_new_in",
        rc,
        &[Z_OK, Z_ERR_NULL, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE],
    );
    if judged != Z_OK {
        assert_eq!(
            rc, Z_ERR_NULL,
            "transfer_receiver_new_in: a refused protection answered {rc}"
        );
    }
    let holds = unsafe { zext_internal_transfer_receiver_check(&this) };
    assert_eq!(
        holds,
        rc == Z_OK,
        "transfer_receiver_new_in: {rc} and a receiver held: {holds}"
    );
    if rc == Z_OK {
        assert!(
            why.is_empty(),
            "transfer_receiver_new_in: a made receiver left a refusal: {why}"
        );
    }
    if rc == Z_ERR_CONFIG_INVALID_VALUE {
        assert!(
            !why.is_empty(),
            "transfer_receiver_new_in: refused with no reason"
        );
    }
    this
}

/// A sender of the receiver's protection with no values, or the gravestone when it refuses them.
fn new_sender(protection: &CString, streams: usize) -> zext_owned_e2e_sender_t {
    let values = CString::new("{}").expect("no NUL");
    let mut options: zext_e2e_sender_options_t = unsafe { core::mem::zeroed() };
    options.struct_size = core::mem::size_of::<zext_e2e_sender_options_t>();
    let mut this: zext_owned_e2e_sender_t = unsafe { core::mem::zeroed() };
    // SAFETY: the options and the slot are writable; the texts outlive the call.
    unsafe {
        zext_e2e_sender_options_default(&mut options);
        options.streams = streams;
        zext_e2e_sender_new(
            &mut this,
            protection.as_ptr(),
            values.as_ptr(),
            &options,
            core::ptr::null_mut(),
        );
    }
    this
}

/// The frame the sender protects `payload` into on `stream`, when it does.
fn protect(tx: &zext_owned_e2e_sender_t, stream: usize, payload: &[u8]) -> Option<Vec<u8>> {
    if !unsafe { zext_internal_e2e_sender_check(tx) } {
        return None;
    }
    let loan = unsafe { zext_e2e_sender_loan(tx) };
    let mut size = 0usize;
    // SAFETY: `loan` is a live sender's; the outs are writable and `frame` holds `size` bytes.
    unsafe {
        if zext_e2e_sender_get_frame_size(loan, payload.len(), &mut size) != Z_OK {
            return None;
        }
        let mut frame = vec![0u8; size];
        let (mut written, mut counter) = (0usize, 0u64);
        let rc = zext_e2e_sender_protect(
            loan,
            stream,
            payload.as_ptr(),
            payload.len(),
            frame.as_mut_ptr(),
            frame.len(),
            &mut written,
            &mut counter,
            core::ptr::null_mut(),
        );
        (rc == Z_OK).then(|| {
            frame.truncate(written);
            frame
        })
    }
}

/// A transfer sender of the receiver's two profiles on stream 0, over a protection of its own, or
/// the gravestone when it is refused.
fn new_transfer_sender(
    protection: &CString,
    segments: &CString,
    segment_bytes: usize,
    streams: usize,
    rollover: u8,
) -> zext_owned_transfer_sender_t {
    let mut e2e = new_sender(protection, streams);
    // SAFETY: an owned sender slot.
    let protected = unsafe { zext_internal_e2e_sender_check(&e2e) };
    let values = CString::new("{}").expect("no NUL");
    let options = zext_transfer_sender_options_t {
        rollover,
        ..zext_transfer_sender_options_t::default()
    };
    let mut this: zext_owned_transfer_sender_t = unsafe { core::mem::zeroed() };
    let mut refusal = empty_string();
    // SAFETY: every argument is valid for the call; the protection is taken on every path.
    let rc = unsafe {
        zext_transfer_sender_new(
            &mut this,
            zext_e2e_sender_move(&mut e2e),
            segments.as_ptr(),
            values.as_ptr(),
            segment_bytes,
            &options,
            &mut refusal,
        )
    };
    let why = unsafe { take_string("transfer_sender_new", &mut refusal) };
    stated(
        "transfer_sender_new",
        rc,
        &[Z_OK, Z_ERR_NULL, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE],
    );
    if !protected {
        assert_eq!(
            rc, Z_ERR_NULL,
            "transfer_sender_new: a protection not held answered {rc}"
        );
    } else if rollover > ZEXT_TRANSFER_ROLLOVER_RESTART {
        assert_eq!(
            rc, Z_EINVAL,
            "transfer_sender_new: rollover {rollover} answered {rc}"
        );
    }
    let holds = unsafe { zext_internal_transfer_sender_check(&this) };
    assert_eq!(
        holds,
        rc == Z_OK,
        "transfer_sender_new: {rc} and a sender held: {holds}"
    );
    if rc == Z_OK {
        assert!(
            why.is_empty(),
            "transfer_sender_new: a made sender left a refusal: {why}"
        );
        let mut next = u64::MAX;
        // SAFETY: a live sender; `next` is writable.
        let read = unsafe {
            zext_transfer_sender_get_next_number(zext_transfer_sender_loan(&this), &mut next)
        };
        assert!(
            read == Z_OK && next == 0,
            "transfer_sender_new: a new sender's next number read {read}, {next}"
        );
    }
    if rc == Z_ERR_CONFIG_INVALID_VALUE {
        assert!(
            !why.is_empty(),
            "transfer_sender_new: refused with no reason"
        );
    }
    this
}

unsafe extern "C" fn on_frame(frame: *const u8, len: usize, context: *mut c_void) -> ZResult {
    let frames = &mut *context.cast::<Vec<Vec<u8>>>();
    frames.push(core::slice::from_raw_parts(frame, len).to_vec());
    Z_OK
}

/// The frames the transfer sender cuts `message` into, each as it was handed on.
fn split(tx: &zext_owned_transfer_sender_t, message: &[u8]) -> Vec<Vec<u8>> {
    // SAFETY: `tx` is an owned sender or the gravestone; every out is writable.
    let (made, sized, largest) = unsafe {
        let mut largest = 0usize;
        let sized =
            zext_transfer_sender_get_frame_size(zext_transfer_sender_loan(tx), &mut largest);
        (zext_internal_transfer_sender_check(tx), sized, largest)
    };
    assert_eq!(
        sized == Z_OK,
        made,
        "transfer_sender_get_frame_size: {sized} on a sender made: {made}"
    );
    if !made {
        assert_eq!(
            sized, Z_ERR_NULL,
            "transfer_sender_get_frame_size: the gravestone answered {sized}"
        );
    }
    let mut frames: Vec<Vec<u8>> = Vec::new();
    let mut result = zext_transfer_result_t::default();
    // SAFETY: `message` is readable; `frames` outlives the call, which hands it to `on_frame` only.
    let rc = unsafe {
        zext_transfer_sender_split(
            zext_transfer_sender_loan(tx),
            message.as_ptr(),
            message.len(),
            Some(on_frame),
            core::ptr::from_mut(&mut frames).cast::<c_void>(),
            &mut result,
            core::ptr::null_mut(),
        )
    };
    stated("transfer_sender_split", rc, &[Z_OK, Z_EINVAL, Z_ERR_NULL]);
    if !made {
        assert_eq!(
            rc, Z_ERR_NULL,
            "transfer_sender_split: the gravestone answered {rc}"
        );
        assert!(frames.is_empty(), "the gravestone handed on a frame");
        return frames;
    }
    assert_eq!(
        result.sent,
        frames.len(),
        "transfer_sender_split: {} frames handed on, {} counted",
        frames.len(),
        result.sent
    );
    if rc == Z_OK {
        assert_eq!(
            result.sent, result.segments,
            "transfer_sender_split: a whole cut sent {} of {} segments",
            result.sent, result.segments
        );
    }
    for frame in &frames {
        assert!(
            frame.len() <= largest,
            "a frame of {} bytes, past the largest {largest}",
            frame.len()
        );
    }
    frames
}

fn set_next(tx: &mut zext_owned_transfer_sender_t, rest: &[u8]) {
    let mut bytes = [0u8; 8];
    let n = rest.len().min(8);
    bytes[..n].copy_from_slice(&rest[..n]);
    let value = u64::from_le_bytes(bytes);
    let mut next = value.wrapping_add(1);
    // SAFETY: `tx` is an owned sender or the gravestone; `next` is writable.
    let (made, rc, read) = unsafe {
        let made = zext_internal_transfer_sender_check(tx);
        let rc = zext_transfer_sender_set_next(zext_transfer_sender_loan_mut(tx), value);
        let read = zext_transfer_sender_get_next_number(zext_transfer_sender_loan(tx), &mut next);
        (made, rc, read)
    };
    let expected = if made { Z_OK } else { Z_ERR_NULL };
    assert_eq!(
        rc, expected,
        "transfer_sender_set_next: {rc} on a sender made: {made}"
    );
    assert_eq!(
        read, expected,
        "transfer_sender_get_next: {read} on a sender made: {made}"
    );
    let want = if made { value } else { 0 };
    assert_eq!(
        next, want,
        "transfer_sender_get_next: {next} after {value} was set"
    );
}

fn drop_transfer_sender(tx: &mut zext_owned_transfer_sender_t) {
    // SAFETY: an owned sender slot, dropped twice; the second is a documented no-op.
    unsafe {
        zext_transfer_sender_drop(zext_transfer_sender_move(tx));
        assert!(
            !zext_internal_transfer_sender_check(tx),
            "a dropped transfer sender is still held"
        );
        zext_transfer_sender_drop(zext_transfer_sender_move(tx));
        zext_internal_transfer_sender_null(tx);
        assert!(
            !zext_internal_transfer_sender_check(tx),
            "a nulled transfer sender is held"
        );
    }
}

fn receive(
    rx: &zext_owned_transfer_receiver_t,
    stream: usize,
    streams: usize,
    frame: &[u8],
    told: &Told,
) {
    let mut receipt = zext_transfer_receipt_t::default();
    // SAFETY: `rx` is an owned receiver or the gravestone; `frame` is readable; `receipt` writable.
    let rc = unsafe {
        zext_transfer_receiver_receive(
            zext_transfer_receiver_loan(rx),
            stream,
            frame.as_ptr(),
            frame.len(),
            &mut receipt,
            core::ptr::null_mut(),
        )
    };
    if !unsafe { zext_internal_transfer_receiver_check(rx) } {
        assert_eq!(
            rc, Z_ERR_NULL,
            "transfer_receiver_receive: the gravestone answered {rc}"
        );
        return;
    }
    stated("transfer_receiver_receive", rc, &[Z_OK, Z_EINVAL]);
    if stream >= streams {
        assert_eq!(
            rc, Z_EINVAL,
            "transfer_receiver_receive: stream {stream} of {streams} was received"
        );
    }
    if rc != Z_OK {
        assert!(
            receipt.message.is_null() && receipt.message_len == 0 && receipt.transfer == 0,
            "transfer_receiver_receive: {rc} left a receipt"
        );
        return;
    }
    assert!(
        receipt.outcome <= ZEXT_TRANSFER_UNSLOTTED,
        "an outcome of no name: {}",
        receipt.outcome
    );
    let joined = matches!(receipt.outcome, ZEXT_TRANSFER_CLOSING | ZEXT_TRANSFER_WHOLE);
    assert_eq!(
        !receipt.message.is_null(),
        joined,
        "outcome {} and a message: {}",
        receipt.outcome,
        !receipt.message.is_null()
    );
    if joined {
        lies_in(
            told,
            receipt.message,
            receipt.message_len,
            "the receipt's message",
        );
    } else {
        assert_eq!(
            receipt.message_len, 0,
            "outcome {} with a message length",
            receipt.outcome
        );
    }
    assert_eq!(
        receipt.refusal != ZEXT_TRANSFER_REFUSAL_NONE,
        receipt.outcome == ZEXT_TRANSFER_REFUSED,
        "outcome {} with refusal {}",
        receipt.outcome,
        receipt.refusal
    );
    assert!(
        receipt.refusal <= ZEXT_TRANSFER_REFUSAL_TOTAL_DISAGREES,
        "a refusal of no name"
    );
    assert!(
        receipt.ended <= ZEXT_TRANSFER_ENDING_RESET,
        "an ending of no name: {}",
        receipt.ended
    );
}

fn reset(rx: &mut zext_owned_transfer_receiver_t, stream: usize, streams: usize, made: bool) {
    // SAFETY: `rx` is an owned receiver or the gravestone.
    let rc = unsafe { zext_transfer_receiver_reset(zext_transfer_receiver_loan_mut(rx), stream) };
    if !made {
        assert_eq!(
            rc, Z_ERR_NULL,
            "transfer_receiver_reset: the gravestone answered {rc}"
        );
        return;
    }
    let expected = if stream < streams { Z_OK } else { Z_EINVAL };
    assert_eq!(
        rc, expected,
        "transfer_receiver_reset: stream {stream} of {streams} answered {rc}"
    );
    if rc == Z_OK {
        // SAFETY: as above.
        let (rc, phase) = unsafe { phase_of(zext_transfer_receiver_loan(rx), stream) };
        assert_eq!(
            (rc, phase),
            (Z_OK, ZEXT_TRANSFER_IDLE),
            "a reset stream stands at {phase}"
        );
    }
}

/// Where the door says `stream` stands, read over a value no phase has.
unsafe fn phase_of(
    this: *const zext_loaned_transfer_receiver_t,
    stream: usize,
) -> (ZResult, zext_transfer_phase_t) {
    let mut phase = 99;
    let rc = unsafe { zext_transfer_receiver_get_phase(this, stream, &mut phase) };
    (rc, phase)
}

fn read(
    rx: &zext_owned_transfer_receiver_t,
    stream: usize,
    streams: usize,
    made: bool,
    last: &mut zext_transfer_counts_t,
) {
    // SAFETY: `rx` is an owned receiver or the gravestone; `counts` is writable.
    let (phase, rc, counts) = unsafe {
        let loan = zext_transfer_receiver_loan(rx);
        let mut counts = zext_transfer_counts_t {
            struct_size: core::mem::size_of::<zext_transfer_counts_t>(),
            ..zext_transfer_counts_t::default()
        };
        let rc = zext_transfer_receiver_get_counts(loan, &mut counts);
        (phase_of(loan, stream), rc, counts)
    };
    let refused = match (made, stream < streams) {
        (true, true) => None,
        (true, false) => Some((Z_EINVAL, 0)),
        (false, _) => Some((Z_ERR_NULL, 0)),
    };
    match refused {
        Some(refused) => assert_eq!(
            phase, refused,
            "no stream {stream} of {streams} stands anywhere"
        ),
        None => assert!(
            phase.0 == Z_OK && phase.1 <= ZEXT_TRANSFER_COMPLETE,
            "a phase of no name: {phase:?}"
        ),
    }
    if !made {
        assert_eq!(
            rc, Z_ERR_NULL,
            "transfer_receiver_get_counts: the gravestone answered {rc}"
        );
        return;
    }
    assert_eq!(
        rc, Z_OK,
        "transfer_receiver_get_counts: a live receiver answered {rc}"
    );
    for (now, before, name) in [
        (counts.completed, last.completed, "completed"),
        (counts.superseded, last.superseded, "superseded"),
        (counts.timed_out, last.timed_out, "timed_out"),
        (counts.reset, last.reset, "reset"),
        (counts.duplicates, last.duplicates, "duplicates"),
        (counts.late, last.late, "late"),
        (counts.refused, last.refused, "refused"),
        (counts.not_intact, last.not_intact, "not_intact"),
        (counts.not_segment, last.not_segment, "not_segment"),
        (counts.unslotted, last.unslotted, "unslotted"),
    ] {
        assert!(
            now >= before,
            "the count {name} went from {before} to {now}"
        );
    }
    *last = counts;
}

fn drop_receiver(rx: &mut zext_owned_transfer_receiver_t) {
    // SAFETY: an owned receiver slot, dropped twice; the second is a documented no-op.
    unsafe {
        zext_transfer_receiver_drop(zext_transfer_receiver_move(rx));
        assert!(
            !zext_internal_transfer_receiver_check(rx),
            "a dropped receiver is still held"
        );
        zext_transfer_receiver_drop(zext_transfer_receiver_move(rx));
        assert_eq!(
            phase_of(zext_transfer_receiver_loan(rx), 0),
            (Z_ERR_NULL, 0),
            "a dropped receiver stands somewhere"
        );
    }
}
