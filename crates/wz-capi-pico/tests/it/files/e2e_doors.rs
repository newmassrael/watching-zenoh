// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! End-to-end protection through the `zext_e2e_*` doors, driven as a C program drives them:
//! a sender protects payloads into the program's buffer, a receiver judges each frame, and the
//! verdict and the payload view come back in the C structs.
//!
//! The oracle of every frame is `wz_app_frame::e2e_frame::build`, the reference builder the
//! sender's CRC cache is held to as well. What the model tests of `wz-app-frame` cannot show is
//! the part a C program relies on: that a handle keeps each stream's counter across calls, that a
//! refusal is a code and a reason and consumes nothing, that a buffer too small is refused before
//! anything moves, and that a verdict's numbers are present exactly where its `has` bits say. The
//! profile is synthetic, deliberately unlike any deployed one.

#![cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]

use std::ffi::CString;

use wz_app_frame::e2e_frame::{build, BuildError, Values};
use wz_app_frame::e2e_profile::Profile;
use wz_app_frame::e2e_stream_sender::SendError;
use wz_capi_pico::e2e_receiver::*;
use wz_capi_pico::e2e_sender::*;
use wz_capi_pico::e2e_verdict::*;
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_NOT_FOUND, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE,
    Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK,
};
use wz_capi_pico::{
    z_internal_string_check, z_owned_string_t, z_string_data, z_string_drop, z_string_len,
    z_string_loan, z_string_move,
};

/// A two-byte counter last in the feeding order, a 16-bit CRC, an identifier split in two and
/// XORed with a constant, and a message cell whose sender part is derived from the address.
const PROFILE: &str = r#"{
  "name": "door-demo",
  "fields": [
    {"name": "length", "bytes": 2},
    {"name": "ident", "bytes": 3, "xor": "0x3C3C3C",
     "split": [{"name": "app", "lsb": 12, "width": 12}, {"name": "msg", "lsb": 0, "width": 12}]},
    {"name": "crc", "bytes": 2},
    {"name": "cell", "bytes": 4,
     "split": [{"name": "kind", "lsb": 28, "width": 4},
               {"name": "sender", "lsb": 0, "width": 28,
                "derive": {"from": "address", "mask": "0x0F00FF00", "xor": "0x77"}}]},
    {"name": "counter", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 16, "poly": "0x1021", "init": "0xFFFF",
          "refin": false, "refout": false, "xorout": "0x0000",
          "cover": ["length", "ident", "cell", "@payload", "counter"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 50},
  "judge": {"ident": "ident", "length": true},
  "cell": {"field": "cell", "kind": "kind", "sender": "sender"}
}"#;

/// What a call refused for `why` tells: the rule, by the sentence it has of its own, with the values
/// of the call left out.
fn rule(why: SendError) -> &'static str {
    why.sentence().to_str().expect("a sentence is UTF-8")
}

/// What a value of the cell its part cannot take is refused by.
fn cell_value(value: u64) -> &'static str {
    let (part, max) = ("kind", 9);
    rule(SendError::CellValueDoesNotFit { part, value, max })
}

const ADDRESS_A: u64 = 0x0C0A_1234;
/// A second sender's address, which only the sender-slot test (a build with demux) reads.
#[cfg(feature = "e2e-sender-demux")]
const ADDRESS_B: u64 = ADDRESS_A ^ 0x0000_0100;

fn values_text(address: u64) -> String {
    format!(
        r#"{{"ident": {{"app": 801, "msg": 99}}, "cell": {{"kind": 5}}, "@address": {address}}}"#
    )
}

fn reference(address: u64, counter: u64, payload: &[u8]) -> Vec<u8> {
    let profile = Profile::parse(PROFILE).expect("valid");
    let values = Values::parse(&values_text(address))
        .expect("valid")
        .whole("counter", counter);
    build(&profile, &values, payload).expect("builds").bytes
}

/// The text of a refusal slot a door wrote, which is then dropped; empty for the null state.
unsafe fn take(out: &mut z_owned_string_t) -> String {
    if !z_internal_string_check(out) {
        return String::new();
    }
    let loaned = z_string_loan(out);
    let len = z_string_len(loaned);
    let text = if len == 0 {
        String::new()
    } else {
        let bytes = std::slice::from_raw_parts(z_string_data(loaned).cast::<u8>(), len);
        String::from_utf8_lossy(bytes).into_owned()
    };
    z_string_drop(z_string_move(out));
    text
}

unsafe fn sender(
    profile: &str,
    values: &str,
    options: Option<&zext_e2e_sender_options_t>,
) -> Result<zext_owned_e2e_sender_t, (ZResult, String)> {
    let profile = CString::new(profile).unwrap();
    let values = CString::new(values).unwrap();
    let mut this: zext_owned_e2e_sender_t = std::mem::zeroed();
    let mut refusal: z_owned_string_t = std::mem::zeroed();
    let options = options.map_or(std::ptr::null(), |o| o as *const _);
    let rc = zext_e2e_sender_new(
        &mut this,
        profile.as_ptr(),
        values.as_ptr(),
        options,
        &mut refusal,
    );
    let text = take(&mut refusal);
    if rc == Z_OK {
        assert!(text.is_empty(), "a made sender leaves no refusal: {text}");
        assert!(zext_internal_e2e_sender_check(&this));
        Ok(this)
    } else {
        assert!(
            !zext_internal_e2e_sender_check(&this),
            "a refused sender leaves the null state"
        );
        Err((rc, text))
    }
}

unsafe fn receiver(
    expected: Option<&str>,
    options: &zext_e2e_receiver_options_t,
) -> Result<zext_owned_e2e_receiver_t, (ZResult, String)> {
    receiver_of(PROFILE, expected, options)
}

unsafe fn receiver_of(
    profile: &str,
    expected: Option<&str>,
    options: &zext_e2e_receiver_options_t,
) -> Result<zext_owned_e2e_receiver_t, (ZResult, String)> {
    let profile = CString::new(profile).unwrap();
    let expected = expected.map(|e| CString::new(e).unwrap());
    let expected_ptr = expected.as_ref().map_or(std::ptr::null(), |e| e.as_ptr());
    let mut this: zext_owned_e2e_receiver_t = std::mem::zeroed();
    let mut refusal: z_owned_string_t = std::mem::zeroed();
    let rc = zext_e2e_receiver_new(
        &mut this,
        profile.as_ptr(),
        expected_ptr,
        options,
        &mut refusal,
    );
    let text = take(&mut refusal);
    if rc == Z_OK {
        assert!(zext_internal_e2e_receiver_check(&this));
        Ok(this)
    } else {
        assert!(!zext_internal_e2e_receiver_check(&this));
        Err((rc, text))
    }
}

/// Protect `payload` on `stream` into a buffer of `capacity`: the code, the frame and its counter.
unsafe fn protect(
    tx: &zext_owned_e2e_sender_t,
    stream: usize,
    payload: &[u8],
    capacity: usize,
) -> (ZResult, Vec<u8>, u64, String) {
    let mut out = vec![0u8; capacity];
    let mut written = usize::MAX;
    let mut counter = u64::MAX;
    let mut refusal: z_owned_string_t = std::mem::zeroed();
    let rc = zext_e2e_sender_protect(
        zext_e2e_sender_loan(tx),
        stream,
        payload.as_ptr(),
        payload.len(),
        out.as_mut_ptr(),
        capacity,
        &mut written,
        &mut counter,
        &mut refusal,
    );
    let text = take(&mut refusal);
    if rc == Z_OK {
        out.truncate(written);
    } else {
        assert_eq!(written, 0, "a refused frame writes no length");
        out.clear();
    }
    (rc, out, counter, text)
}

/// Protect `payload` on `stream` with the message cell `cell` states, into a buffer of
/// `capacity`: the code, the frame, its counter and the refusal.
unsafe fn protect_cell(
    tx: &zext_owned_e2e_sender_t,
    stream: usize,
    cell: *const zext_e2e_cell_t,
    payload: &[u8],
    capacity: usize,
) -> (ZResult, Vec<u8>, u64, String) {
    let mut out = vec![0u8; capacity];
    let mut written = usize::MAX;
    let mut counter = u64::MAX;
    let mut refusal: z_owned_string_t = std::mem::zeroed();
    let rc = zext_e2e_sender_protect_cell(
        zext_e2e_sender_loan(tx),
        stream,
        cell,
        payload.as_ptr(),
        payload.len(),
        out.as_mut_ptr(),
        capacity,
        &mut written,
        &mut counter,
        &mut refusal,
    );
    let text = take(&mut refusal);
    if rc == Z_OK {
        out.truncate(written);
    } else {
        assert_eq!(written, 0, "a refused frame writes no length");
        out.clear();
    }
    (rc, out, counter, text)
}

unsafe fn judge(
    rx: &zext_owned_e2e_receiver_t,
    stream: usize,
    frame: &[u8],
    now: u64,
) -> (ZResult, zext_e2e_verdict_t) {
    let mut verdict = zext_e2e_verdict_t::default();
    let rc = zext_e2e_receiver_judge(
        zext_e2e_receiver_loan(rx),
        stream,
        frame.as_ptr(),
        frame.len(),
        now,
        &mut verdict,
    );
    (rc, verdict)
}

fn indexed(streams: usize) -> zext_e2e_receiver_options_t {
    let mut options: zext_e2e_receiver_options_t = unsafe { std::mem::zeroed() };
    options.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
    unsafe { zext_e2e_receiver_options_default(&mut options) };
    options.streams = streams;
    options
}

#[test]
fn a_round_trip_through_the_doors_is_the_reference_frame_judged_in_order() {
    let _program = crate::programs::admit();
    unsafe {
        let mut options: zext_e2e_sender_options_t = std::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_e2e_sender_options_t>();
        zext_e2e_sender_options_default(&mut options);
        options.streams = 2;
        options.first_counter = 0xFFFE;
        options.rollover = ZEXT_E2E_ROLLOVER_WRAP;
        options.crc_cache = true;
        let mut tx = sender(PROFILE, &values_text(ADDRESS_A), Some(&options)).expect("made");
        let mut rx = receiver(Some(&values_text(ADDRESS_A)), &indexed(2)).expect("made");

        let mut size = 0usize;
        assert_eq!(
            zext_e2e_sender_get_frame_size(zext_e2e_sender_loan(&tx), 5, &mut size),
            Z_OK
        );
        assert_eq!(size, 2 + 3 + 2 + 4 + 2 + 5);

        // Stream 0 wraps from 0xFFFE through 0; the payload repeats, so the cache serves it.
        let expected_status = [ZEXT_E2E_FIRST, ZEXT_E2E_OK, ZEXT_E2E_OK, ZEXT_E2E_OK];
        for (i, want) in expected_status.iter().enumerate() {
            let (rc, frame, counter, text) = protect(&tx, 0, b"hello", 64);
            assert_eq!(rc, Z_OK, "{text}");
            assert_eq!(counter, (0xFFFE + i as u64) & 0xFFFF);
            assert_eq!(frame, reference(ADDRESS_A, counter, b"hello"), "frame {i}");
            let (rc, v) = judge(&rx, 0, &frame, 10 * i as u64);
            assert_eq!(rc, Z_OK);
            assert_eq!((v.status, v.failed), (*want, 0), "frame {i}");
            assert_eq!(v.counter, counter);
            assert_eq!(v.kind, 5);
            assert_eq!(v.sender, (ADDRESS_A & 0x0F00_FF00) ^ 0x77);
            let has = ZEXT_E2E_HAS_COUNTER
                | ZEXT_E2E_HAS_KIND
                | ZEXT_E2E_HAS_SENDER
                | ZEXT_E2E_HAS_STREAM;
            assert_eq!(v.has & has, has, "frame {i}");
            assert_eq!(v.has & ZEXT_E2E_HAS_RESULT, 0, "the cell names no result");
            assert_eq!(v.result, 0, "a number without its bit is 0");
            assert_eq!(
                v.has & ZEXT_E2E_HAS_STEP != 0,
                i > 0,
                "a step after the baseline"
            );
            assert_eq!(
                &frame[v.payload_offset..v.payload_offset + v.payload_len],
                b"hello"
            );
        }

        // Stream 1 keeps its own counter.
        let (_, frame, counter, _) = protect(&tx, 1, b"other", 64);
        assert_eq!(counter, 0xFFFE);
        assert_eq!(judge(&rx, 1, &frame, 0).1.status, ZEXT_E2E_FIRST);
        // A repetition, then a step above the gap, each reported as itself.
        assert_eq!(judge(&rx, 1, &frame, 1).1.status, ZEXT_E2E_REPEATED);
        zext_e2e_sender_set_next(zext_e2e_sender_loan_mut(&mut tx), 1, 3);
        let (_, frame, _, _) = protect(&tx, 1, b"other", 64);
        let (_, v) = judge(&rx, 1, &frame, 2);
        assert_eq!((v.status, v.step), (ZEXT_E2E_OUT_OF_RANGE, 5));

        // A damaged frame: integrity, the payload still reported.
        let (_, mut frame, _, _) = protect(&tx, 0, b"hello", 64);
        let last = frame.len() - 1;
        frame[last - 2] ^= 0x10;
        let (_, v) = judge(&rx, 0, &frame, 100);
        assert_eq!(
            (v.status, v.failed & ZEXT_E2E_FAILED_CRC),
            (ZEXT_E2E_INTEGRITY, ZEXT_E2E_FAILED_CRC)
        );
        assert_eq!(v.payload_len, 5);
        // A frame shorter than the header.
        let (_, v) = judge(&rx, 0, &frame[..3], 101);
        assert_eq!(
            (v.status, v.failed, v.payload_len),
            (ZEXT_E2E_INTEGRITY, ZEXT_E2E_FAILED_SHORT, 0)
        );
        assert_eq!(v.has & ZEXT_E2E_HAS_COUNTER, 0);
        // A frame of another identifier.
        let other = r#"{"ident": {"app": 802, "msg": 99}, "cell": {"kind": 5}, "@address": 1}"#;
        let mut stranger = sender(PROFILE, other, None).expect("made");
        let (_, frame, _, _) = protect(&stranger, 0, b"x", 64);
        assert_eq!(judge(&rx, 0, &frame, 102).1.failed, ZEXT_E2E_FAILED_IDENT);
        // A stream the receiver does not have.
        let (rc, v) = judge(&rx, 2, &frame, 103);
        assert_eq!((rc, v.status, v.has), (Z_EINVAL, 0, 0));

        zext_e2e_sender_drop(zext_e2e_sender_move(&mut stranger));
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
        assert!(!zext_internal_e2e_sender_check(&tx));
        assert!(!zext_internal_e2e_receiver_check(&rx));
        // A second drop does nothing.
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
    }
}

/// The reference frame of the sender made from `values_text(address)` whose cell states `kind`.
fn reference_of_kind(address: u64, kind: u64, counter: u64, payload: &[u8]) -> Vec<u8> {
    let profile = Profile::parse(PROFILE).expect("valid");
    let text = format!(
        r#"{{"ident": {{"app": 801, "msg": 99}}, "cell": {{"kind": {kind}}}, "@address": {address}}}"#
    );
    let values = Values::parse(&text)
        .expect("valid")
        .whole("counter", counter);
    build(&profile, &values, payload).expect("builds").bytes
}

/// One sender answers two peers on one counter: each answer states its own kind in the message
/// cell and takes the stream's next value, a flag that is clear states nothing, and a part the
/// frame cannot state is a code and a reason that consume nothing. Turned red by a door that does
/// not hand the cell to the stream's counter, reads a value whose flag is clear, or writes a part
/// the profile derives.
#[test]
fn frames_that_state_their_cell_share_the_streams_one_counter() {
    let _program = crate::programs::admit();
    unsafe {
        let mut tx = sender(PROFILE, &values_text(ADDRESS_A), None).expect("made");
        let kind = |value| zext_e2e_cell_t {
            kind: value,
            states_kind: true,
            ..zext_e2e_cell_t::default()
        };
        let (rc, a, first, text) = protect_cell(&tx, 0, &kind(3), b"answer", 64);
        assert_eq!(rc, Z_OK, "{text}");
        let (rc, b, second, text) = protect_cell(&tx, 0, &kind(9), b"answer", 64);
        assert_eq!(rc, Z_OK, "{text}");
        assert_eq!((first, second), (0, 1), "one counter for both answers");
        assert_eq!(a, reference_of_kind(ADDRESS_A, 3, 0, b"answer"));
        assert_eq!(b, reference_of_kind(ADDRESS_A, 9, 1, b"answer"));
        // A clear flag states nothing: the made kind, 5, whatever the value beside it.
        let unstated = zext_e2e_cell_t {
            kind: 15,
            ..zext_e2e_cell_t::default()
        };
        let (rc, c, third, _) = protect_cell(&tx, 0, &unstated, b"answer", 64);
        assert_eq!((rc, third), (Z_OK, 2));
        assert_eq!(c, reference(ADDRESS_A, 2, b"answer"));

        // The sender part is derived from the address, and the kind part is four bits wide.
        let sender_part = zext_e2e_cell_t {
            sender: 1,
            states_sender: true,
            ..zext_e2e_cell_t::default()
        };
        let (rc, _, _, text) = protect_cell(&tx, 0, &sender_part, b"x", 64);
        assert_eq!(rc, Z_EINVAL);
        assert_eq!(text, rule(SendError::CellPartDerived { part: "sender" }));
        let (rc, _, _, text) = protect_cell(&tx, 0, &kind(16), b"x", 64);
        assert_eq!(rc, Z_EINVAL);
        assert_eq!(text, cell_value(16));
        // A null cell, a cell short of its struct, and a reserved byte set.
        assert_eq!(
            protect_cell(&tx, 0, std::ptr::null(), b"x", 64).0,
            Z_ERR_NULL
        );
        let mut short = kind(1);
        short.struct_size -= 1;
        assert_eq!(protect_cell(&tx, 0, &short, b"x", 64).0, Z_EINVAL);
        let mut reserved = kind(1);
        reserved.reserved[4] = 1;
        assert_eq!(
            protect_cell(&tx, 0, &reserved, b"x", 64).0,
            ZEXT_ERR_UNSUPPORTED
        );
        let mut next = u64::MAX;
        assert_eq!(
            zext_e2e_sender_get_next_counter(zext_e2e_sender_loan(&tx), 0, &mut next),
            Z_OK
        );
        assert_eq!(next, 3, "no refusal consumed a value");
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
    }
}

/// A part's `max` holds at both of the sender's doors: values above it are a sender refused with a
/// reason, and a stated cell above it a code and a reason that consume nothing, though the part's
/// bits would hold the value; a value at the max is the frame a profile without it builds. Turned
/// red by a door that checks the part's bits alone.
#[test]
fn a_cell_value_above_its_part_s_max_is_refused_through_the_doors() {
    let _program = crate::programs::admit();
    unsafe {
        let bounded = PROFILE.replacen(
            r#"{"name": "kind", "lsb": 28, "width": 4}"#,
            r#"{"name": "kind", "lsb": 28, "width": 4, "max": 9}"#,
            1,
        );
        assert_ne!(bounded, PROFILE);
        let over = format!(
            r#"{{"ident": {{"app": 801, "msg": 99}}, "cell": {{"kind": 10}}, "@address": {ADDRESS_A}}}"#
        );
        let (rc, text) = sender(&bounded, &over, None).err().expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert!(text.starts_with("values"), "{text}");
        assert!(text.contains("is above the max 9"), "{text}");

        let mut tx = sender(&bounded, &values_text(ADDRESS_A), None).expect("made");
        let kind = |value| zext_e2e_cell_t {
            kind: value,
            states_kind: true,
            ..zext_e2e_cell_t::default()
        };
        let (rc, _, _, text) = protect_cell(&tx, 0, &kind(10), b"x", 64);
        assert_eq!(rc, Z_EINVAL);
        assert_eq!(text, cell_value(10));
        let (rc, frame, counter, text) = protect_cell(&tx, 0, &kind(9), b"answer", 64);
        assert_eq!(
            (rc, counter),
            (Z_OK, 0),
            "{text}: the refusal consumed nothing"
        );
        assert_eq!(frame, reference_of_kind(ADDRESS_A, 9, 0, b"answer"));
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
    }
}

/// A stream told the counter it starts from judges its first frame as a step from it, through
/// the door and through the profile's `counter.baseline`, and a preset the receiver cannot apply
/// is a code that changes nothing. Turned red by a door that does not reach the stream's judge,
/// reaches another stream, or truncates a counter wider than the field.
#[test]
fn a_preset_counter_judges_its_stream_s_first_frame_as_a_step() {
    let _program = crate::programs::admit();
    unsafe {
        let mut tx = sender(PROFILE, &values_text(ADDRESS_A), None).expect("made");
        let mut rx = receiver(Some(&values_text(ADDRESS_A)), &indexed(3)).expect("made");
        let rxl = zext_e2e_receiver_loan(&rx);
        assert_eq!(zext_e2e_receiver_preset_counter(rxl, 0, 0xFFFF), Z_OK);
        assert_eq!(zext_e2e_receiver_preset_counter(rxl, 1, 0xFFFF), Z_OK);
        // Refused, and stream 0 still holds 0xFFFF: a truncated 0 would make counter 0 a repeat.
        assert_eq!(zext_e2e_receiver_preset_counter(rxl, 0, 0x1_0000), Z_EINVAL);
        assert_eq!(zext_e2e_receiver_preset_counter(rxl, 3, 0), Z_EINVAL);
        assert_eq!(
            zext_e2e_receiver_preset_counter(std::ptr::null(), 0, 0),
            Z_ERR_NULL
        );

        let (rc, zero, counter, text) = protect(&tx, 0, b"p", 64);
        assert_eq!((rc, counter), (Z_OK, 0), "{text}");
        let (_, v) = judge(&rx, 0, &zero, 0);
        assert_eq!((v.status, v.step), (ZEXT_E2E_OK, 1));
        assert_ne!(v.has & ZEXT_E2E_HAS_STEP, 0);
        // Five is six steps on from 0xFFFF, above the profile's gap of 2.
        assert_eq!(
            zext_e2e_sender_set_next(zext_e2e_sender_loan_mut(&mut tx), 0, 5),
            Z_OK
        );
        let (_, five, _, _) = protect(&tx, 0, b"p", 64);
        let (_, v) = judge(&rx, 1, &five, 0);
        assert_eq!((v.status, v.step), (ZEXT_E2E_OUT_OF_RANGE, 6));
        // Stream 2 was not preset.
        assert_eq!(judge(&rx, 2, &five, 0).1.status, ZEXT_E2E_FIRST);

        // The profile's baseline presets every stream of the receiver.
        let stated = PROFILE.replacen(
            r#""timeout_ms": 50}"#,
            r#""timeout_ms": 50, "baseline": "0xFFFF"}"#,
            1,
        );
        assert_ne!(stated, PROFILE);
        let mut rx2 =
            receiver_of(&stated, Some(&values_text(ADDRESS_A)), &indexed(2)).expect("made");
        assert_eq!(judge(&rx2, 0, &zero, 0).1.status, ZEXT_E2E_OK);
        assert_eq!(judge(&rx2, 1, &five, 0).1.status, ZEXT_E2E_OUT_OF_RANGE);

        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx2));
        assert_eq!(
            zext_e2e_receiver_preset_counter(zext_e2e_receiver_loan(&rx), 0, 0),
            Z_ERR_NULL,
            "the gravestone"
        );
    }
}

/// A cycle with no frame is `ZEXT_E2E_NO_NEW_DATA` through its door, with the timeout at that
/// instant, and moves nothing. Turned red by a door that answers an integrity status, writes a
/// counter it does not have, or moves the stream's baseline.
#[test]
fn a_cycle_with_no_frame_is_no_new_data_through_its_door() {
    let _program = crate::programs::admit();
    unsafe {
        let mut tx = sender(PROFILE, &values_text(ADDRESS_A), None).expect("made");
        let mut rx = receiver(Some(&values_text(ADDRESS_A)), &indexed(1)).expect("made");
        let no_data = |stream: usize, now: u64| {
            let mut v = zext_e2e_verdict_t {
                status: 0xEE,
                ..zext_e2e_verdict_t::default()
            };
            let rc =
                zext_e2e_receiver_judge_no_data(zext_e2e_receiver_loan(&rx), stream, now, &mut v);
            (rc, v)
        };
        let (rc, v) = no_data(0, 0);
        assert_eq!((rc, v.status, v.failed), (Z_OK, ZEXT_E2E_NO_NEW_DATA, 0));
        assert_eq!(v.has, ZEXT_E2E_HAS_STREAM, "a stream and nothing else");
        let (_, frame, _, _) = protect(&tx, 0, b"p", 64);
        assert_eq!(judge(&rx, 0, &frame, 0).1.status, ZEXT_E2E_FIRST);
        let (rc, v) = no_data(0, 51);
        assert_eq!(
            (rc, v.status, v.timeout),
            (Z_OK, ZEXT_E2E_NO_NEW_DATA, true)
        );
        assert_eq!(v.has, ZEXT_E2E_HAS_STREAM | ZEXT_E2E_HAS_SILENCE);
        assert_eq!((v.silence_ms, v.counter, v.payload_len), (51, 0, 0));
        let (_, frame, _, _) = protect(&tx, 0, b"p", 64);
        let (_, v) = judge(&rx, 0, &frame, 60);
        assert_eq!(
            (v.status, v.step),
            (ZEXT_E2E_OK, 1),
            "the baseline did not move"
        );

        let (rc, v) = no_data(1, 0);
        assert_eq!(
            (rc, v.status, v.has),
            (Z_EINVAL, 0, 0),
            "no such stream, out zeroed"
        );
        assert_eq!(
            zext_e2e_receiver_judge_no_data(
                zext_e2e_receiver_loan(&rx),
                0,
                0,
                std::ptr::null_mut()
            ),
            Z_ERR_NULL
        );
        let mut v = zext_e2e_verdict_t::default();
        assert_eq!(
            zext_e2e_receiver_judge_no_data(std::ptr::null(), 0, 0, &mut v),
            Z_ERR_NULL
        );
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
    }
}

/// A silence past the profile's timeout is told by the cycles without a frame while it lasts, and
/// not by the frame that ends it, which says how long it was. A repeated frame and a damaged one
/// end none, so each says the timeout. Turned red by a timeout judged on the silence before the
/// frame, whatever the frame.
#[test]
fn the_frame_that_ends_a_silence_says_its_length_and_no_timeout() {
    let _program = crate::programs::admit();
    unsafe {
        let mut tx = sender(PROFILE, &values_text(ADDRESS_A), None).expect("made");
        let mut rx = receiver(Some(&values_text(ADDRESS_A)), &indexed(1)).expect("made");
        let said = |frame: &[u8], now: u64| {
            let (rc, v) = judge(&rx, 0, frame, now);
            assert_eq!(rc, Z_OK);
            assert_ne!(v.has & ZEXT_E2E_HAS_SILENCE, 0);
            (v.status, v.timeout, v.silence_ms)
        };
        let (_, first, _, _) = protect(&tx, 0, b"p", 64);
        assert_eq!(judge(&rx, 0, &first, 0).1.status, ZEXT_E2E_FIRST);
        let mut lasting = zext_e2e_verdict_t::default();
        let loaned = zext_e2e_receiver_loan(&rx);
        assert_eq!(
            zext_e2e_receiver_judge_no_data(loaned, 0, 90, &mut lasting),
            Z_OK
        );
        assert_eq!((lasting.timeout, lasting.silence_ms), (true, 90));

        let (_, next, _, _) = protect(&tx, 0, b"p", 64);
        assert_eq!(said(&next, 100), (ZEXT_E2E_OK, false, 100));
        assert_eq!(said(&next, 200), (ZEXT_E2E_REPEATED, true, 100));
        let (_, mut damaged, _, _) = protect(&tx, 0, b"p", 64);
        *damaged.last_mut().expect("a frame has bytes") ^= 1;
        assert_eq!(said(&damaged, 210), (ZEXT_E2E_INTEGRITY, true, 110));
        // Four more made and not sent: the step is above the profile's gap.
        for _ in 0..4 {
            protect(&tx, 0, b"p", 64);
        }
        let (_, far, _, _) = protect(&tx, 0, b"p", 64);
        assert_eq!(said(&far, 300), (ZEXT_E2E_OUT_OF_RANGE, false, 200));

        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
    }
}

/// A field part the profile lists to expect is judged against the expected values through the
/// doors: a frame of another kind is an integrity failure with its own bit. Turned red by a
/// listed part left unjudged, or by a mismatch reported under another bit.
#[test]
fn a_listed_part_of_another_value_fails_integrity_with_its_own_bit() {
    let _program = crate::programs::admit();
    unsafe {
        let stated = PROFILE.replacen(
            r#""judge": {"ident": "ident", "length": true}"#,
            r#""judge": {"ident": "ident", "length": true, "expect": [{"field": "cell", "parts": ["kind"]}]}"#,
            1,
        );
        assert_ne!(stated, PROFILE);
        let mut tx = sender(&stated, &values_text(ADDRESS_A), None).expect("made");
        let mut rx =
            receiver_of(&stated, Some(&values_text(ADDRESS_A)), &indexed(1)).expect("made");
        let (_, five, _, _) = protect(&tx, 0, b"p", 64);
        let (_, v) = judge(&rx, 0, &five, 0);
        assert_eq!((v.status, v.failed), (ZEXT_E2E_FIRST, 0));
        let nine = zext_e2e_cell_t {
            kind: 9,
            states_kind: true,
            ..zext_e2e_cell_t::default()
        };
        let (rc, other, _, text) = protect_cell(&tx, 0, &nine, b"p", 64);
        assert_eq!(rc, Z_OK, "{text}");
        let (_, v) = judge(&rx, 0, &other, 1);
        assert_eq!(
            (v.status, v.failed, v.kind),
            (ZEXT_E2E_INTEGRITY, ZEXT_E2E_FAILED_FIELD, 9)
        );
        // An expected text that does not state the listed part makes no receiver.
        let silent = r#"{"ident": {"app": 801, "msg": 99}}"#;
        let (rc, text) = receiver_of(&stated, Some(silent), &indexed(1))
            .err()
            .expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert!(text.contains("kind"), "{text}");
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
    }
}

/// A profile's frame size bounds hold at both doors: the sender refuses a frame outside them with
/// a reason and consumes nothing, and the receiver fails one with its own bit. Turned red by a
/// door that builds or passes a frame the bounds exclude.
#[test]
fn a_frame_outside_the_size_bounds_is_refused_and_failed_through_the_doors() {
    let _program = crate::programs::admit();
    unsafe {
        // The header is 13 bytes: a payload of 2 or 3 bytes makes a frame of 15 or 16.
        let stated = PROFILE.replacen(
            r#""judge": {"ident": "ident", "length": true},"#,
            r#""judge": {"ident": "ident", "length": true}, "frame": {"min_bytes": 15, "max_bytes": 16},"#,
            1,
        );
        assert_ne!(stated, PROFILE);
        let mut tx = sender(&stated, &values_text(ADDRESS_A), None).expect("made");
        let mut free = sender(PROFILE, &values_text(ADDRESS_A), None).expect("made");
        let mut rx =
            receiver_of(&stated, Some(&values_text(ADDRESS_A)), &indexed(1)).expect("made");
        let (rc, _, _, text) = protect(&tx, 0, b"p", 64);
        assert_eq!(rc, Z_EINVAL);
        assert_eq!(
            text,
            rule(SendError::Build(BuildError::FrameSize {
                frame_bytes: 14,
                min_bytes: Some(15),
                max_bytes: Some(16),
            }))
        );
        let (rc, _, _, _) = protect(&tx, 0, b"pqrs", 64);
        assert_eq!(rc, Z_EINVAL);
        let (rc, inside, counter, text) = protect(&tx, 0, b"pq", 64);
        assert_eq!((rc, counter), (Z_OK, 0), "{text}");
        assert_eq!(judge(&rx, 0, &inside, 0).1.status, ZEXT_E2E_FIRST);

        for payload in [&b"p"[..], &b"pqrs"[..]] {
            let (_, outside, _, _) = protect(&free, 0, payload, 64);
            let (_, v) = judge(&rx, 0, &outside, 1);
            assert_eq!(
                (v.status, v.failed),
                (ZEXT_E2E_INTEGRITY, ZEXT_E2E_FAILED_SIZE)
            );
        }
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut free));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
    }
}

/// A profile that places the header after an offset holds at both doors: the frame carries the
/// payload's first bytes before the header and the rest after it, as the reference build does, the
/// verdict reports the rest, and a payload shorter than the offset is a code and a reason that
/// consume nothing. Turned red by a door that writes the header at the frame's start, reports the
/// payload at the header's end, or builds a frame of a payload too short to fill the offset.
#[test]
fn a_header_after_an_offset_holds_through_the_doors() {
    let _program = crate::programs::admit();
    unsafe {
        let placed = PROFILE
            .replacen(
                r#""cover": ["length", "ident", "cell", "@payload", "counter"]},"#,
                r#""cover": ["@lead", "length", "ident", "cell", "@payload", "counter"]},"#,
                1,
            )
            .replacen(
                r#""judge": {"ident": "ident", "length": true},"#,
                r#""judge": {"ident": "ident", "length": true}, "frame": {"header_offset": 2},"#,
                1,
            );
        assert_eq!(placed.matches("@lead").count(), 1);
        assert!(placed.contains("header_offset"));
        let mut tx = sender(&placed, &values_text(ADDRESS_A), None).expect("made");
        let mut rx =
            receiver_of(&placed, Some(&values_text(ADDRESS_A)), &indexed(1)).expect("made");
        // The header is 13 bytes, after the payload's first 2.
        let (rc, frame, counter, text) = protect(&tx, 0, b"pqrst", 64);
        assert_eq!((rc, counter), (Z_OK, 0), "{text}");
        let profile = Profile::parse(&placed).expect("valid");
        let values = Values::parse(&values_text(ADDRESS_A))
            .expect("valid")
            .whole("counter", 0);
        assert_eq!(
            frame,
            build(&profile, &values, b"pqrst").expect("builds").bytes
        );
        assert_eq!((&frame[..2], &frame[15..]), (&b"pq"[..], &b"rst"[..]));
        let (rc, v) = judge(&rx, 0, &frame, 0);
        assert_eq!((rc, v.status, v.failed), (Z_OK, ZEXT_E2E_FIRST, 0));
        assert_eq!((v.payload_offset, v.payload_len), (15, 3));

        let (rc, _, _, text) = protect(&tx, 0, b"p", 64);
        assert_eq!(rc, Z_EINVAL);
        assert_eq!(
            text,
            rule(SendError::Build(BuildError::PayloadShorterThanOffset {
                payload_bytes: 1,
                header_offset: 2,
            }))
        );
        let (rc, _, counter, text) = protect(&tx, 0, b"pq", 64);
        assert_eq!(
            (rc, counter),
            (Z_OK, 1),
            "the refusal consumed nothing: {text}"
        );
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
    }
}

#[test]
fn a_refusal_is_a_code_and_a_reason_and_consumes_nothing() {
    let _program = crate::programs::admit();
    unsafe {
        let stated =
            r#"{"ident": {"app": 1, "msg": 2}, "cell": {"kind": 5}, "counter": 4, "@address": 1}"#;
        let (rc, text) = sender(PROFILE, stated, None).err().expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(
            text,
            "values: /counter: the sender keeps the counter field `counter`, so the values must \
             not state it"
        );
        let (rc, text) = sender("{", &values_text(ADDRESS_A), None)
            .err()
            .expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(
            text,
            "profile: not JSON at byte 1: expected } closing an object"
        );
        let no_address = r#"{"ident": {"app": 1, "msg": 2}, "cell": {"kind": 5}}"#;
        let (rc, text) = sender(PROFILE, no_address, None).err().expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(
            text,
            "values: no `@address` is stated, and the part `sender` of `cell` is derived from it"
        );
        let mut bad: zext_e2e_sender_options_t = std::mem::zeroed();
        bad.struct_size = core::mem::size_of::<zext_e2e_sender_options_t>();
        zext_e2e_sender_options_default(&mut bad);
        bad.rollover = 7;
        assert_eq!(
            sender(PROFILE, &values_text(ADDRESS_A), Some(&bad))
                .err()
                .map(|e| e.0),
            Some(Z_EINVAL)
        );

        let mut tx = sender(PROFILE, &values_text(ADDRESS_A), None).expect("made");
        // A buffer one byte short: refused, and the counter is still 0.
        let size = 2 + 3 + 2 + 4 + 2 + 3;
        let (rc, _, _, _) = protect(&tx, 0, b"abc", size - 1);
        assert_eq!(rc, Z_ERR_OVERFLOW);
        let mut next = u64::MAX;
        assert_eq!(
            zext_e2e_sender_get_next_counter(zext_e2e_sender_loan(&tx), 0, &mut next),
            Z_OK
        );
        assert_eq!(next, 0);
        // A stream the sender does not have.
        let (rc, _, _, text) = protect(&tx, 1, b"abc", 64);
        assert_eq!(rc, Z_EINVAL);
        assert_eq!(
            text,
            rule(SendError::NoSuchStream {
                stream: 1,
                streams: 1,
            })
        );
        // A counter the two-byte field cannot hold.
        assert_eq!(
            zext_e2e_sender_set_next(zext_e2e_sender_loan_mut(&mut tx), 0, 0x1_0000),
            Z_EINVAL
        );
        // The largest value, then refused under the default rollover.
        assert_eq!(
            zext_e2e_sender_set_next(zext_e2e_sender_loan_mut(&mut tx), 0, 0xFFFF),
            Z_OK
        );
        assert_eq!(protect(&tx, 0, b"abc", 64).0, Z_OK);
        let (rc, _, _, text) = protect(&tx, 0, b"abc", 64);
        assert_eq!(rc, Z_EINVAL);
        assert_eq!(
            text,
            rule(SendError::Spent {
                stream: 0,
                max: 0xFFFF,
            })
        );
        for (stream, code) in [(0, ZEXT_ERR_NOT_FOUND), (1, Z_EINVAL)] {
            next = u64::MAX;
            assert_eq!(
                zext_e2e_sender_get_next_counter(zext_e2e_sender_loan(&tx), stream, &mut next),
                code
            );
            assert_eq!(next, 0, "a refused read writes zero");
        }
        assert_eq!(
            zext_e2e_sender_get_next_counter(std::ptr::null(), 0, &mut next),
            Z_ERR_NULL
        );
        // Null arguments and the gravestone.
        let mut written = 0usize;
        assert_eq!(
            zext_e2e_sender_protect(
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                [0u8; 4].as_mut_ptr(),
                4,
                &mut written,
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            Z_ERR_NULL
        );
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        assert_eq!(protect(&tx, 0, b"abc", 64).0, Z_ERR_NULL);

        // The receiver: a gap above the profile's largest, no stream, an expected text that is not one.
        let mut options = indexed(1);
        options.max_gap = 0x1_0000;
        let (rc, text) = receiver(Some(&values_text(ADDRESS_A)), &options)
            .err()
            .expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(
            text,
            "max_gap is 1 to 65535 under this profile, this one is 65536"
        );
        let (rc, _) = receiver(Some(&values_text(ADDRESS_A)), &indexed(0))
            .err()
            .expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        let (rc, text) = receiver(None, &indexed(1)).err().expect("refused");
        assert_eq!(
            rc, Z_ERR_CONFIG_INVALID_VALUE,
            "the profile judges an identifier"
        );
        assert_eq!(text, "expected: no value for the field `ident`");
        let mut unknown = indexed(1);
        unknown.keying = 9;
        assert_eq!(receiver(None, &unknown).err().map(|e| e.0), Some(Z_EINVAL));
    }
}

#[cfg(feature = "e2e-sender-demux")]
#[test]
fn a_receiver_keyed_by_sender_keeps_a_slot_per_sender_and_counts_the_rest() {
    let _program = crate::programs::admit();
    unsafe {
        let mut options = indexed(1);
        options.keying = ZEXT_E2E_KEYING_SENDERS_ARRIVAL;
        let mut rx = receiver(Some(&values_text(ADDRESS_A)), &options).expect("made");
        let mut a = sender(PROFILE, &values_text(ADDRESS_A), None).expect("made");
        let mut b = sender(PROFILE, &values_text(ADDRESS_B), None).expect("made");
        let (_, fa, _, _) = protect(&a, 0, b"a", 64);
        let (_, fb, _, _) = protect(&b, 0, b"b", 64);
        let (_, v) = judge(&rx, 0, &fa, 0);
        assert_eq!((v.status, v.stream), (ZEXT_E2E_FIRST, 0));
        let mut held = 0u64;
        assert_eq!(
            zext_e2e_receiver_get_slot_sender_id(zext_e2e_receiver_loan(&rx), 0, &mut held),
            Z_OK
        );
        assert_eq!(held, (ADDRESS_A & 0x0F00_FF00) ^ 0x77);
        assert_eq!(
            zext_e2e_receiver_get_slot_sender_id(zext_e2e_receiver_loan(&rx), 1, &mut held),
            ZEXT_ERR_NOT_FOUND,
            "the receiver has the one slot"
        );
        assert_eq!(held, 0, "a refused read writes zero");
        // One slot, a second sender: not judged, counted, the payload still reported.
        let (_, v) = judge(&rx, 0, &fb, 1);
        assert_eq!(
            (v.status, v.unslotted, v.payload_len),
            (ZEXT_E2E_UNSLOTTED, ZEXT_E2E_SLOTS_FULL, 1)
        );
        assert_eq!(v.has & ZEXT_E2E_HAS_STREAM, 0);
        let mut counts = zext_e2e_receiver_counts_t {
            not_listed: u64::MAX,
            full: u64::MAX,
            ..Default::default()
        };
        assert_eq!(
            zext_e2e_receiver_get_counts(zext_e2e_receiver_loan(&rx), &mut counts),
            Z_OK
        );
        assert_eq!((counts.not_listed, counts.full), (0, 1));
        assert_eq!(
            counts.struct_size,
            std::mem::size_of::<zext_e2e_receiver_counts_t>()
        );
        assert_eq!(
            zext_e2e_receiver_get_counts(zext_e2e_receiver_loan(&rx), std::ptr::null_mut()),
            Z_ERR_NULL
        );
        // The stream is the receiver's to choose.
        assert_eq!(judge(&rx, 1, &fa, 2).0, Z_EINVAL);

        // Bound slots: a listed sender is judged, another is counted.
        let listed = [(ADDRESS_B & 0x0F00_FF00) ^ 0x77];
        let mut bound = indexed(4);
        bound.keying = ZEXT_E2E_KEYING_SENDERS_BOUND;
        bound.senders = listed.as_ptr();
        bound.senders_len = listed.len();
        let mut rx2 = receiver(Some(&values_text(ADDRESS_A)), &bound).expect("made");
        assert_eq!(judge(&rx2, 0, &fb, 0).1.status, ZEXT_E2E_FIRST);
        let (_, v) = judge(&rx2, 0, &fa, 0);
        assert_eq!(
            (v.status, v.unslotted),
            (ZEXT_E2E_UNSLOTTED, ZEXT_E2E_NOT_LISTED)
        );
        // The same frame damaged says what it failed, not who sent it, and is not counted.
        let mut damaged = fa.clone();
        *damaged.last_mut().expect("a frame") ^= 1;
        let (_, v) = judge(&rx2, 0, &damaged, 0);
        assert_eq!(
            (v.status, v.failed, v.unslotted),
            (ZEXT_E2E_INTEGRITY, ZEXT_E2E_FAILED_CRC, ZEXT_E2E_SLOTTED)
        );
        assert_eq!(v.has & ZEXT_E2E_HAS_STREAM, 0);
        assert_eq!(
            zext_e2e_receiver_get_counts(zext_e2e_receiver_loan(&rx2), &mut counts),
            Z_OK
        );
        assert_eq!((counts.not_listed, counts.full), (1, 0));
        // More slots than the build allows.
        let mut many = indexed(wz_session_core::caps::E2E_SENDER_SLOTS + 1);
        many.keying = ZEXT_E2E_KEYING_SENDERS_ARRIVAL;
        let (rc, text) = receiver(Some(&values_text(ADDRESS_A)), &many)
            .err()
            .expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(
            text,
            format!(
                "{} sender slots asked for, and the build allows at most {}",
                wz_session_core::caps::E2E_SENDER_SLOTS + 1,
                wz_session_core::caps::E2E_SENDER_SLOTS
            )
        );

        zext_e2e_sender_drop(zext_e2e_sender_move(&mut a));
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut b));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx2));
    }
}

#[cfg(not(feature = "e2e-sender-demux"))]
#[test]
fn a_build_without_sender_slots_refuses_sender_keying_by_name() {
    let _program = crate::programs::admit();
    unsafe {
        for keying in [
            ZEXT_E2E_KEYING_SENDERS_ARRIVAL,
            ZEXT_E2E_KEYING_SENDERS_BOUND,
        ] {
            let mut options = indexed(2);
            options.keying = keying;
            let refused = receiver(Some(&values_text(ADDRESS_A)), &options).err();
            assert_eq!(
                refused.map(|e| e.0),
                Some(wz_capi_pico::result::ZEXT_ERR_UNSUPPORTED)
            );
        }
    }
}

/// Judge `frame` on `stream` with the expected parts `cell` states: the code and the verdict.
#[cfg(feature = "e2e-cell-expect")]
unsafe fn judge_cell(
    rx: &zext_owned_e2e_receiver_t,
    stream: usize,
    cell: *const zext_e2e_cell_t,
    frame: &[u8],
    now: u64,
) -> (ZResult, zext_e2e_verdict_t) {
    let mut verdict = zext_e2e_verdict_t {
        status: 0xEE,
        ..zext_e2e_verdict_t::default()
    };
    let rc = zext_e2e_receiver_judge_cell(
        zext_e2e_receiver_loan(rx),
        stream,
        cell,
        frame.as_ptr(),
        frame.len(),
        now,
        &mut verdict,
    );
    (rc, verdict)
}

/// A counter the profile does not judge comes through the doors reported and kept: the same frame
/// twice is `ZEXT_E2E_OK` with a step of 0, the first one too, and a step above the gap is fine;
/// a rule of a judged counter beside it, and a receiver's own `max_gap` for it, are refusals
/// with a reason. Turned red by a door that judges such a counter, or takes a gap for it.
#[test]
fn a_counter_that_is_not_judged_is_kept_and_never_an_error_through_the_doors() {
    let _program = crate::programs::admit();
    unsafe {
        let judged = r#""counter": {"field": "counter", "max_gap": 2, "timeout_ms": 50}"#;
        let unjudged = PROFILE.replacen(
            judged,
            r#""counter": {"field": "counter", "judge": false}"#,
            1,
        );
        assert_ne!(unjudged, PROFILE);
        let mut tx = sender(&unjudged, &values_text(ADDRESS_A), None).expect("made");
        let mut rx =
            receiver_of(&unjudged, Some(&values_text(ADDRESS_A)), &indexed(1)).expect("made");
        let (rc, frame, counter, text) = protect(&tx, 0, b"p", 64);
        assert_eq!((rc, counter), (Z_OK, 0), "{text}");
        let (rc, v) = judge(&rx, 0, &frame, 0);
        assert_eq!((rc, v.status, v.counter), (Z_OK, ZEXT_E2E_OK, 0));
        assert_eq!(
            v.has & ZEXT_E2E_HAS_STEP,
            0,
            "no step before the first counter"
        );
        let (_, v) = judge(&rx, 0, &frame, 1);
        assert_eq!((v.status, v.step), (ZEXT_E2E_OK, 0), "the same frame twice");
        assert_ne!(v.has & ZEXT_E2E_HAS_STEP, 0);
        assert_eq!(
            zext_e2e_sender_set_next(zext_e2e_sender_loan_mut(&mut tx), 0, 9),
            Z_OK
        );
        let (_, nine, _, _) = protect(&tx, 0, b"p", 64);
        let (_, v) = judge(&rx, 0, &nine, 2);
        assert_eq!((v.status, v.step, v.counter), (ZEXT_E2E_OK, 9, 9));

        let mut options = indexed(1);
        options.max_gap = 2;
        let (rc, text) = receiver_of(&unjudged, Some(&values_text(ADDRESS_A)), &options)
            .err()
            .expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert!(text.contains("not judged"), "{text}");
        let both = PROFILE.replacen(
            judged,
            r#""counter": {"field": "counter", "judge": false, "max_gap": 2}"#,
            1,
        );
        let (rc, text) = receiver_of(&both, Some(&values_text(ADDRESS_A)), &indexed(1))
            .err()
            .expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert!(text.starts_with("profile"), "{text}");
        assert!(text.contains("/counter/max_gap"), "{text}");
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
    }
}

/// A profile that states `counter.max_gap_ceiling` bounds the `max_gap` a receiver is made with
/// through its door: the ceiling itself is taken, one past it is refused with
/// `Z_ERR_CONFIG_INVALID_VALUE` and a reason naming both numbers, and the same gap is taken under
/// the profile without the ceiling. Turned red by a door that hands the receiver its gap past the
/// profile's ceiling.
#[test]
fn a_gap_past_the_profiles_ceiling_is_refused_through_the_door() {
    let _program = crate::programs::admit();
    unsafe {
        let judged = r#""counter": {"field": "counter", "max_gap": 2, "timeout_ms": 50}"#;
        let ceiled = PROFILE.replacen(
            judged,
            r#""counter": {"field": "counter", "max_gap": 2, "timeout_ms": 50, "max_gap_ceiling": 5}"#,
            1,
        );
        assert_ne!(ceiled, PROFILE);
        let expected = values_text(ADDRESS_A);
        let mut options = indexed(1);
        options.max_gap = 5;
        let mut rx =
            receiver_of(&ceiled, Some(&expected), &options).expect("the ceiling itself is taken");
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
        options.max_gap = 6;
        let (rc, text) = receiver_of(&ceiled, Some(&expected), &options)
            .err()
            .expect("refused");
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(text, "max_gap is 1 to 5 under this profile, this one is 6");
        let mut rx = receiver_of(PROFILE, Some(&expected), &options).expect("CONTROL: no ceiling");
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
    }
}

/// A part of the message cell expected of one frame comes through `zext_e2e_receiver_judge_cell`:
/// the frame of another kind the receiver was made to expect is intact when that kind is stated
/// for it, the next frame judged without it is judged by the made kind again, the identifier is
/// judged as made, and a cell the receiver cannot take is a code, the verdict zeroed and nothing
/// moved. Turned red by a door that does not hand the cell to the judge, reads a value whose
/// flag is clear, or moves the stream on a refusal.
#[cfg(feature = "e2e-cell-expect")]
#[test]
fn a_part_expected_of_one_frame_is_judged_through_its_door() {
    let _program = crate::programs::admit();
    unsafe {
        let stated = PROFILE.replacen(
            r#""judge": {"ident": "ident", "length": true}"#,
            r#""judge": {"ident": "ident", "length": true, "expect": [{"field": "cell", "parts": ["kind"]}]}"#,
            1,
        );
        assert_ne!(stated, PROFILE);
        let mut tx = sender(&stated, &values_text(ADDRESS_A), None).expect("made");
        let mut rx =
            receiver_of(&stated, Some(&values_text(ADDRESS_A)), &indexed(1)).expect("made");
        let kind = |value| zext_e2e_cell_t {
            kind: value,
            states_kind: true,
            ..zext_e2e_cell_t::default()
        };
        let (rc, nine, _, text) = protect_cell(&tx, 0, &kind(9), b"p", 64);
        assert_eq!(rc, Z_OK, "{text}");
        let (rc, v) = judge_cell(&rx, 0, &kind(9), &nine, 0);
        assert_eq!(
            (rc, v.status, v.failed, v.kind),
            (Z_OK, ZEXT_E2E_FIRST, 0, 9)
        );
        let (_, nine, _, _) = protect_cell(&tx, 0, &kind(9), b"p", 64);
        let (_, v) = judge(&rx, 0, &nine, 1);
        assert_eq!(
            (v.status, v.failed),
            (ZEXT_E2E_INTEGRITY, ZEXT_E2E_FAILED_FIELD),
            "the made kind again"
        );
        // A clear flag states nothing: the made kind, 5, whatever the value beside it.
        let unstated = zext_e2e_cell_t {
            kind: 9,
            ..zext_e2e_cell_t::default()
        };
        let (_, v) = judge_cell(&rx, 0, &unstated, &nine, 2);
        assert_eq!(v.failed, ZEXT_E2E_FAILED_FIELD);
        let (_, v) = judge_cell(&rx, 0, &kind(9), &nine, 3);
        assert_eq!((v.status, v.step), (ZEXT_E2E_OK, 1));

        // The identifier stays judged as the receiver was made.
        let other = r#"{"ident": {"app": 802, "msg": 99}, "cell": {"kind": 5}, "@address": 1}"#;
        let mut stranger = sender(&stated, other, None).expect("made");
        let (_, theirs, _, _) = protect_cell(&stranger, 0, &kind(9), b"p", 64);
        let (_, v) = judge_cell(&rx, 0, &kind(9), &theirs, 4);
        assert_eq!(
            (v.status, v.failed),
            (ZEXT_E2E_INTEGRITY, ZEXT_E2E_FAILED_IDENT)
        );

        // Refused, the verdict zeroed: the derived sender part, a kind wider than its four bits,
        // a null cell, a cell short of its struct, a reserved byte set, and no such stream.
        let (_, next, _, _) = protect_cell(&tx, 0, &kind(9), b"p", 64);
        let sender_part = zext_e2e_cell_t {
            sender: 1,
            states_sender: true,
            ..zext_e2e_cell_t::default()
        };
        let (rc, v) = judge_cell(&rx, 0, &sender_part, &next, 5);
        assert_eq!((rc, v.status, v.has), (Z_EINVAL, 0, 0));
        let (rc, v) = judge_cell(&rx, 0, &kind(16), &next, 5);
        assert_eq!((rc, v.status, v.has), (Z_EINVAL, 0, 0));
        assert_eq!(judge_cell(&rx, 0, std::ptr::null(), &next, 5).0, Z_ERR_NULL);
        let mut short = kind(9);
        short.struct_size -= 1;
        assert_eq!(judge_cell(&rx, 0, &short, &next, 5).0, Z_EINVAL);
        let mut reserved = kind(9);
        reserved.reserved[4] = 1;
        assert_eq!(
            judge_cell(&rx, 0, &reserved, &next, 5).0,
            ZEXT_ERR_UNSUPPORTED
        );
        assert_eq!(judge_cell(&rx, 1, &kind(9), &next, 5).0, Z_EINVAL);
        let (_, v) = judge_cell(&rx, 0, &kind(9), &next, 6);
        assert_eq!(
            (v.status, v.step),
            (ZEXT_E2E_OK, 1),
            "no refusal moved the stream"
        );
        let mut v = zext_e2e_verdict_t::default();
        assert_eq!(
            zext_e2e_receiver_judge_cell(
                std::ptr::null(),
                0,
                &kind(9),
                next.as_ptr(),
                next.len(),
                7,
                &mut v
            ),
            Z_ERR_NULL
        );

        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut stranger));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
    }
}
