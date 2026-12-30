// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Model tests of the rules a receiver judges by and a sender derives by, the
//! receiving judge kept per stream or per sender, and the sender's counter and
//! CRC cache, on SYNTHETIC profiles.
//!
//! The two layouts below differ in every axis the mechanism reads: the CRC's
//! width (32 and 64) and place (inside the header and first), the counter's
//! width (1 and 4 bytes) and place in the feeding order (last and first), the
//! length rule, the identifier (a split field XORed with a constant, and a
//! plain one), and the bit ranges of the message cell, whose sender part each
//! derives from the address under a mask of its own. The masks and constants
//! are made up. A real deployment's profile is checked only by an oracle lane
//! outside the repository, against frames a build of the deployed peer
//! exchanges with wz.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use wz_session_core::kept::Shared;

use crate::e2e_crc::{Crc, CrcParams};
use crate::e2e_frame::{
    build, build_template, check_template, expect, open, open_view, BuildError, OpenError, Values,
    ADDRESS,
};
use crate::e2e_judge::CounterWidthError;
use crate::e2e_profile::{CounterErrors, DocError, ExpectedField, JudgeRules, Profile};
use crate::e2e_receiver::{
    Keying, NewError, ReceiveError, Receiver, Status, Unslotted, FAILED_CRC, FAILED_IDENT,
    FAILED_LENGTH, FAILED_SHORT,
};
use crate::e2e_stream_sender::{Rollover, SendError, SenderOptions, StreamSender, Unmade};

/// The value a receiver that judges `parts` of the field at `field`, or all of it, expects in a
/// frame built from `values`.
fn expected(
    profile: &Profile,
    field: usize,
    parts: &[usize],
    values: &Values,
) -> Result<u64, BuildError> {
    let parts = parts.to_vec();
    let bits = values.expected(profile, &ExpectedField { field, parts });
    Ok(bits.map(|(_, value)| value)?)
}

/// The counter first on the wire and LAST in the feeding order, a one-byte
/// counter, a 32-bit CRC inside the header, a split identifier XORed with a
/// constant, and every judging rule turned away from its default.
const LEFT: &str = r#"{
  "name": "syn-left",
  "fields": [
    {"name": "counter", "bytes": 1},
    {"name": "crc", "bytes": 4},
    {"name": "ident", "bytes": 4, "xor": "0x00C0FFEE",
     "split": [{"name": "sys", "lsb": 20, "width": 12},
               {"name": "mid", "lsb": 0, "width": 20}]},
    {"name": "length", "bytes": 2},
    {"name": "cell", "bytes": 4,
     "split": [{"name": "kind", "lsb": 30, "width": 2},
               {"name": "result", "lsb": 27, "width": 3},
               {"name": "sender", "lsb": 0, "width": 27,
                "derive": {"from": "address", "mask": "0x00FF0FF0", "xor": "0xA5A0"}}]}
  ],
  "crc": {"field": "crc", "width": 32, "poly": "0x1EDC6F41", "init": "0xFFFFFFFF",
          "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
          "cover": ["ident", "cell", "@payload", "length", "counter"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 4, "timeout_ms": 500, "max_gap_ceiling": 12},
  "judge": {"ident": "ident", "length": true, "counter_errors": "joined",
            "out_of_range": "keeps_baseline"},
  "cell": {"field": "cell", "kind": "kind", "result": "result", "sender": "sender"}
}"#;

/// The CRC first on the wire and 64 bits wide, a four-byte counter FIRST in
/// the feeding order (so a CRC cache keeps nothing before it), a length that
/// leaves the CRC out, a plain identifier, and the default counter rules.
const RIGHT: &str = r#"{
  "name": "syn-right",
  "fields": [
    {"name": "crc", "bytes": 8},
    {"name": "counter", "bytes": 4},
    {"name": "length", "bytes": 4},
    {"name": "cell", "bytes": 4,
     "split": [{"name": "sender", "lsb": 8, "width": 24,
                "derive": {"from": "address", "mask": "0x00FFFF00", "xor": "0x123400"}},
               {"name": "kind", "lsb": 0, "width": 4}]},
    {"name": "ident", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 64, "poly": "0x1B", "init": "0xFFFFFFFFFFFFFFFF",
          "refin": true, "refout": true, "xorout": "0xFFFFFFFFFFFFFFFF",
          "cover": ["counter", "@payload", "length", "cell", "ident"]},
  "length": {"field": "length", "counts": "frame_minus", "fields": ["crc"]},
  "counter": {"field": "counter", "max_gap": 3, "timeout_ms": 100},
  "judge": {"ident": "ident"},
  "cell": {"field": "cell", "kind": "kind", "sender": "sender"}
}"#;

/// Three node addresses, read as the integers a deployment's address is. They
/// differ in bits both profiles' masks keep (bits 8 and 9, and bit 16), so each
/// gives each profile a sender identity of its own.
const ADDR_A: u64 = 0x0A1B_2C3D;
const ADDR_B: u64 = ADDR_A ^ 0x0000_0300;
const ADDR_C: u64 = ADDR_A ^ 0x0001_0000;
/// Bits the left profile's mask (0x00FF0FF0) drops.
const OUTSIDE_LEFT_MASK: u64 = 0xFF00_F00F;

fn left() -> Profile {
    Profile::parse(LEFT).expect("the left profile is valid")
}

fn right() -> Profile {
    Profile::parse(RIGHT).expect("the right profile is valid")
}

fn left_values(address: u64) -> Values {
    Values::new()
        .parts("ident", &[("sys", 0x5A1), ("mid", 0x0BEEF)])
        .parts("cell", &[("kind", 1), ("result", 2)])
        .address(address)
}

fn right_values(address: u64) -> Values {
    Values::new()
        .whole("ident", 0x7E57)
        .parts("cell", &[("kind", 9)])
        .address(address)
}

fn left_sender_id(address: u64) -> u64 {
    (address & 0x00FF_0FF0) ^ 0xA5A0
}

fn right_sender_id(address: u64) -> u64 {
    (address & 0x00FF_FF00) ^ 0x12_3400
}

/// A frame of `profile` with `counter`, built by the reference builder.
fn frame(profile: &Profile, values: &Values, counter: u64, payload: &[u8]) -> Vec<u8> {
    let name = &profile.fields()[profile.counter().field].name;
    build(profile, &values.clone().whole(name, counter), payload)
        .expect("the frame builds")
        .bytes
}

fn indexed(profile: Profile, expected: &Values, streams: usize) -> Receiver {
    Receiver::new(profile, expected, Keying::Indexed { streams }, None, 8).expect("made")
}

fn assert_refused(text: &str, path: &str, words: &str) {
    match Profile::parse(text) {
        Err(DocError::Invalid { path: p, reason }) => {
            assert_eq!(p, path, "the place of: {reason}");
            assert!(reason.contains(words), "`{reason}` says `{words}`");
        }
        other => panic!("expected a refusal at {path}, got {other:?}"),
    }
}

fn swap(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "the profile has `{from}`");
    text.replacen(from, to, 1)
}

// ---------------------------------------------------------------- the profile

#[test]
fn the_judging_rules_and_the_cell_are_read_from_the_profile() {
    let p = left();
    let rules = p.rules();
    assert_eq!(rules.ident, p.field_index("ident"));
    assert!(rules.length);
    assert_eq!(rules.counter_errors, CounterErrors::Joined);
    assert!(!rules.out_of_range_moves_baseline);
    assert_eq!(p.counter().max_gap_ceiling, Some(12));
    assert_eq!(p.max_gap_limit(), 12);
    let cell = p.cell().expect("a cell");
    assert_eq!(Some(cell.field), p.field_index("cell"));
    assert_eq!(
        (cell.kind, cell.result, cell.sender),
        (Some(0), Some(1), Some(2))
    );
    let sender = &p.fields()[cell.field].parts[2];
    let derive = sender.derive.expect("derived");
    assert_eq!((derive.mask, derive.xor), (0x00FF_0FF0, 0xA5A0));

    let q = right();
    assert_eq!(q.rules().counter_errors, CounterErrors::Apart);
    assert!(q.rules().out_of_range_moves_baseline);
    assert!(!q.rules().length);
    assert_eq!(
        q.max_gap_limit(),
        0xFFFF_FFFF,
        "no ceiling: the counter's largest step"
    );
    assert_eq!(q.cell().expect("a cell").result, None);
}

#[test]
fn a_profile_that_states_no_rule_judges_as_the_judge_always_has() {
    let text = swap(
        LEFT,
        r#""judge": {"ident": "ident", "length": true, "counter_errors": "joined",
            "out_of_range": "keeps_baseline"},"#,
        "",
    );
    let p = Profile::parse(&text).expect("valid");
    assert_eq!(*p.rules(), JudgeRules::default());
    assert_eq!(JudgeRules::default().ident, None);
    assert!(!JudgeRules::default().length);
    assert_eq!(JudgeRules::default().counter_errors, CounterErrors::Apart);
    assert!(JudgeRules::default().out_of_range_moves_baseline);
    // The reader takes JSON5, so the comma the cell leaves behind is allowed.
    let text = swap(
        &text,
        r#""cell": {"field": "cell", "kind": "kind", "result": "result", "sender": "sender"}"#,
        "",
    );
    assert!(Profile::parse(&text).expect("valid").cell().is_none());
}

#[test]
fn a_derivation_is_refused_where_it_cannot_mean_what_it_says() {
    let derive = r#""derive": {"from": "address", "mask": "0x00FF0FF0", "xor": "0xA5A0"}"#;
    assert_refused(
        &swap(
            LEFT,
            derive,
            r#""derive": {"from": "clock", "mask": "0xFF"}"#,
        ),
        "/fields/4/split/2/derive/from",
        "not a source",
    );
    assert_refused(
        &swap(LEFT, derive, r#""derive": {"from": "address", "mask": 0}"#),
        "/fields/4/split/2/derive/mask",
        "takes nothing from the address",
    );
    assert_refused(
        &swap(
            LEFT,
            derive,
            r#""derive": {"from": "address", "mask": "0x08000000"}"#,
        ),
        "/fields/4/split/2/derive/mask",
        "does not fit the 27 bits",
    );
    assert_refused(
        &swap(
            LEFT,
            derive,
            r#""derive": {"from": "address", "mask": "0xFF", "xor": "0x08000000"}"#,
        ),
        "/fields/4/split/2/derive/xor",
        "does not fit the 27 bits",
    );
    assert_refused(
        &swap(
            LEFT,
            derive,
            r#""derive": {"from": "address", "mask": "0xFF", "shift": 2}"#,
        ),
        "/fields/4/split/2/derive/shift",
        "unknown key",
    );
    // A split field derives part by part; a field the mechanism fills derives nothing.
    assert_refused(
        &swap(
            LEFT,
            r#"{"name": "cell", "bytes": 4,"#,
            r#"{"name": "cell", "bytes": 4, "derive": {"from": "address", "mask": "0xFF"},"#,
        ),
        "/fields/4/derive",
        "derives a value part by part",
    );
    assert_refused(
        &swap(
            LEFT,
            r#"{"name": "counter", "bytes": 1}"#,
            r#"{"name": "counter", "bytes": 1, "derive": {"from": "address", "mask": "0xFF"}}"#,
        ),
        "/counter/field",
        "is derived from the address",
    );
}

#[test]
fn the_judging_rules_and_the_ceiling_are_validated() {
    assert_refused(
        &swap(LEFT, r#""max_gap_ceiling": 12"#, r#""max_gap_ceiling": 3"#),
        "/counter/max_gap",
        "above the profile's max_gap_ceiling 3",
    );
    assert_refused(
        &swap(
            LEFT,
            r#""max_gap_ceiling": 12"#,
            r#""max_gap_ceiling": 256"#,
        ),
        "/counter/max_gap_ceiling",
        "1 to 255",
    );
    assert_refused(
        &swap(
            LEFT,
            r#""judge": {"ident": "ident""#,
            r#""judge": {"ident": "counter""#,
        ),
        "/judge/ident",
        "crc, length or counter",
    );
    assert_refused(
        &swap(
            LEFT,
            r#""judge": {"ident": "ident""#,
            r#""judge": {"ident": "nothing""#,
        ),
        "/judge/ident",
        "no field is called",
    );
    assert_refused(
        &swap(
            LEFT,
            r#""counter_errors": "joined""#,
            r#""counter_errors": "merged""#,
        ),
        "/judge/counter_errors",
        "expected `apart` or `joined`",
    );
    assert_refused(
        &swap(
            LEFT,
            r#""out_of_range": "keeps_baseline""#,
            r#""out_of_range": "resets""#,
        ),
        "/judge/out_of_range",
        "moves_baseline",
    );
    assert_refused(
        &swap(LEFT, r#""length": true,"#, r#""length": "yes","#),
        "/judge/length",
        "true or false",
    );
}

#[test]
fn the_cell_names_parts_of_one_split_field() {
    let cell =
        r#""cell": {"field": "cell", "kind": "kind", "result": "result", "sender": "sender"}"#;
    assert_refused(
        &swap(
            LEFT,
            cell,
            r#""cell": {"field": "length", "sender": "sender"}"#,
        ),
        "/cell/field",
        "is not split",
    );
    assert_refused(
        &swap(
            LEFT,
            cell,
            r#""cell": {"field": "cell", "sender": "origin"}"#,
        ),
        "/cell/sender",
        "no part called `origin`",
    );
    assert_refused(
        &swap(
            LEFT,
            cell,
            r#""cell": {"field": "cell", "kind": "kind", "result": "kind"}"#,
        ),
        "/cell/result",
        "named twice",
    );
    assert_refused(
        &swap(LEFT, cell, r#""cell": {"field": "cell"}"#),
        "/cell",
        "at least one of",
    );
}

// ---------------------------------------------------------------- derived values

#[test]
fn a_derived_part_is_the_masked_address_xored_and_the_identifier_is_its_parts_xored() {
    let p = left();
    let built = build(&p, &left_values(ADDR_A).whole("counter", 7), b"\x01\x02").expect("built");
    let opened = open(&p, &built.bytes).expect("opens");
    let cell = &opened.fields[p.field_index("cell").expect("cell")];
    assert_eq!(cell.parts, vec![1, 2, left_sender_id(ADDR_A)]);
    // The identifier is composed of its parts at their bit positions, and the
    // wire carries it XORed with the profile's constant.
    let ident = &opened.fields[p.field_index("ident").expect("ident")];
    assert_eq!(ident.value, (0x5A1 << 20) | 0x0BEEF);
    assert_eq!(ident.raw, ident.value ^ 0x00C0_FFEE);
    assert_eq!(
        expected(
            &p,
            p.field_index("ident").expect("ident"),
            &[],
            &left_values(ADDR_A)
        ),
        Ok(ident.value)
    );
    // Another address, another sender part, and nothing else of the header moves.
    let other = build(&p, &left_values(ADDR_B).whole("counter", 7), b"\x01\x02").expect("built");
    let opened_b = open(&p, &other.bytes).expect("opens");
    assert_eq!(
        opened_b.fields[p.field_index("cell").expect("cell")].parts[2],
        left_sender_id(ADDR_B)
    );
    assert_eq!(opened_b.fields[0].value, 7, "the counter is the same");
    assert_eq!(
        opened_b.fields[2], opened.fields[2],
        "the identifier is the same"
    );
    // Bits of the address outside the mask change nothing on the wire.
    let masked = build(
        &p,
        &left_values(ADDR_A ^ OUTSIDE_LEFT_MASK).whole("counter", 7),
        b"\x01\x02",
    )
    .expect("built");
    assert_eq!(masked.bytes, built.bytes);
}

#[test]
fn a_derived_value_needs_the_address_and_refuses_to_be_stated() {
    let p = left();
    let no_address = Values::new()
        .parts("ident", &[("sys", 1), ("mid", 2)])
        .parts("cell", &[("kind", 1), ("result", 2)])
        .whole("counter", 0);
    match build(&p, &no_address, &[]) {
        Err(BuildError::Values(DocError::Invalid { reason, .. })) => {
            assert!(reason.contains(ADDRESS), "{reason}");
            assert!(reason.contains("the part `sender` of `cell`"), "{reason}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    let stated = Values::new()
        .parts("ident", &[("sys", 1), ("mid", 2)])
        .parts("cell", &[("kind", 1), ("result", 2), ("sender", 5)])
        .whole("counter", 0)
        .address(ADDR_A);
    match build(&p, &stated, &[]) {
        Err(BuildError::Values(DocError::Invalid { path, reason })) => {
            assert_eq!(path, "/cell/sender");
            assert!(reason.contains("leave it out"), "{reason}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    // The values text states the address under its reserved member.
    let text = r#"{"ident": {"sys": 1, "mid": 2}, "cell": {"kind": 1, "result": 2},
                   "counter": 0, "@address": "0x0A1B2C3D"}"#;
    let parsed = Values::parse(text).expect("parsed");
    assert_eq!(parsed.stated_address(), Some(ADDR_A));
    assert!(build(&p, &parsed, &[]).is_ok());
    assert!(
        Values::parse(r#"{"@address": "ten"}"#).is_err(),
        "an address is an integer"
    );
}

// ---------------------------------------------------------------- the receiver

#[test]
fn the_first_intact_frame_is_the_baseline_and_the_next_are_judged_apart() {
    let p = right();
    let values = right_values(ADDR_A);
    let mut rx = indexed(p.clone(), &values, 2);
    let f = |c| frame(&p, &values, c, b"payload");
    let v = rx.receive(0, &f(40), 10).expect("judged");
    assert_eq!(
        (v.status, v.failed, v.stream, v.step),
        (Status::First, 0, Some(0), None)
    );
    let v = rx.receive(0, &f(41), 20).expect("judged");
    assert_eq!((v.status, v.step), (Status::Ok, Some(1)));
    assert_eq!(
        rx.receive(0, &f(41), 30).expect("judged").status,
        Status::Repeated
    );
    let v = rx.receive(0, &f(45), 40).expect("judged");
    assert_eq!((v.status, v.step), (Status::OutOfRange, Some(4)));
    // The default rule moved the baseline to 45, so 46 is the next.
    assert_eq!(
        rx.receive(0, &f(46), 50).expect("judged").status,
        Status::Ok
    );
    // Stream 1 is its own: its first frame is a baseline whatever stream 0 holds.
    assert_eq!(
        rx.receive(1, &f(46), 60).expect("judged").status,
        Status::First
    );
    // The cell's parts are reported, and the payload is always where it is.
    let v = rx.receive(1, &f(47), 70).expect("judged");
    assert_eq!(
        (v.kind, v.result, v.sender),
        (Some(9), None, Some(right_sender_id(ADDR_A)))
    );
    assert_eq!((v.payload_offset, v.payload_bytes), (p.header_bytes(), 7));
    assert_eq!(
        rx.receive(2, &f(48), 80),
        Err(ReceiveError::NoSuchStream {
            stream: 2,
            streams: 2
        })
    );
}

#[test]
fn joined_counter_errors_are_one_status_and_a_kept_baseline_judges_from_where_it_was() {
    let p = left();
    let values = left_values(ADDR_A);
    let mut rx = indexed(p.clone(), &values, 1);
    let f = |c| frame(&p, &values, c, b"xy");
    assert_eq!(
        rx.receive(0, &f(200), 0).expect("judged").status,
        Status::First
    );
    assert_eq!(
        rx.receive(0, &f(200), 1).expect("judged").status,
        Status::CounterError
    );
    assert_eq!(
        rx.receive(0, &f(210), 2).expect("judged").status,
        Status::CounterError
    );
    // `keeps_baseline`: 210 did not move it, so 201 is one step on from 200.
    assert_eq!(
        rx.receive(0, &f(201), 3).expect("judged").status,
        Status::Ok
    );
    // The one-byte counter wraps: 255 then 0 is a step of one.
    let mut rx = indexed(p.clone(), &values, 1);
    rx.receive(0, &f(255), 0).expect("judged");
    let v = rx.receive(0, &f(0), 1).expect("judged");
    assert_eq!((v.status, v.step), (Status::Ok, Some(1)));
}

#[test]
fn a_frame_that_fails_integrity_is_reported_moves_nothing_and_keeps_its_payload() {
    let p = left();
    let values = left_values(ADDR_A);
    let mut rx = indexed(p.clone(), &values, 1);
    let good = frame(&p, &values, 3, b"abc");
    rx.receive(0, &good, 0).expect("judged");
    // A damaged payload byte: the CRC.
    let mut damaged = frame(&p, &values, 4, b"abc");
    let last = damaged.len() - 1;
    damaged[last] ^= 0x40;
    let v = rx.receive(0, &damaged, 1).expect("judged");
    assert_eq!(
        (v.status, v.failed, v.stream),
        (Status::Integrity, FAILED_CRC, Some(0))
    );
    assert_eq!((v.payload_offset, v.payload_bytes), (p.header_bytes(), 3));
    // Another identifier, with a CRC that matches it: the identifier alone.
    let stranger = Values::new()
        .parts("ident", &[("sys", 0x5A1), ("mid", 0x0BEEE)])
        .parts("cell", &[("kind", 1), ("result", 2)])
        .address(ADDR_A);
    let v = rx
        .receive(0, &frame(&p, &stranger, 4, b"abc"), 2)
        .expect("judged");
    assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_IDENT));
    // Neither moved the baseline: 4 is still one step on from 3.
    assert_eq!(
        rx.receive(0, &frame(&p, &values, 4, b"abc"), 3)
            .expect("judged")
            .status,
        Status::Ok
    );
    // A frame one byte longer than its length field says, CRC recomputed so only the length is off.
    let mut long = frame(&p, &values, 5, b"abc");
    long.push(0x99);
    let length_at = p.fields()[p.field_index("length").expect("length")].offset;
    let stated = u16::from_be_bytes([long[length_at], long[length_at + 1]]);
    assert_eq!(usize::from(stated) + 1, long.len());
    let refit = {
        let mut copy = long.clone();
        let crc = p.crc();
        let mut digest = crate::e2e_crc::Digest::start(&crc.engine);
        for &item in &crc.cover {
            crate::e2e_frame::feed(&p, &mut digest, item, &copy);
        }
        let value = digest.finish();
        let at = p.fields()[crc.field].offset;
        copy[at..at + 4].copy_from_slice(&(value as u32).to_be_bytes());
        copy
    };
    let v = rx.receive(0, &refit, 4).expect("judged");
    assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_LENGTH));
    // Shorter than the header: no fields, an empty payload, still judged in its stream.
    let v = rx.receive(0, &good[..4], 5).expect("judged");
    assert_eq!(
        (v.status, v.failed, v.counter),
        (Status::Integrity, FAILED_SHORT, None)
    );
    assert_eq!(
        (v.payload_offset, v.payload_bytes, v.stream),
        (4, 0, Some(0))
    );
    assert_eq!(
        rx.receive(0, &frame(&p, &values, 5, b"abc"), 6)
            .expect("judged")
            .status,
        Status::Ok
    );
}

/// An identifier word whose parts leave bits 12 to 15 and bit 7 to none, under a CRC that does not
/// cover the word, so a frame can carry other values in those bits and still verify.
const UNOWNED: &str = r#"{
  "name": "syn-unowned",
  "fields": [
    {"name": "ident", "bytes": 2, "xor": "0xC3A5",
     "split": [{"name": "hi", "lsb": 8, "width": 4}, {"name": "lo", "lsb": 0, "width": 7}]},
    {"name": "counter", "bytes": 1},
    {"name": "length", "bytes": 1},
    {"name": "crc", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 16, "poly": "0x8005", "init": "0x0000",
          "refin": true, "refout": true, "xorout": "0x0000",
          "cover": ["@payload", "counter", "length"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 0},
  "judge": {"ident": "ident"}
}"#;

#[test]
fn a_split_identifier_is_judged_in_the_bits_its_parts_own() {
    let p = Profile::parse(UNOWNED).expect("valid");
    let ident = &p.fields()[p.field_index("ident").expect("ident")];
    assert_eq!(ident.owned_bits(), 0x0F7F);
    let counter = &p.fields()[p.field_index("counter").expect("counter")];
    assert_eq!(counter.owned_bits(), 0xFF, "a plain field owns every bit");

    let values = Values::new().parts("ident", &[("hi", 0x9), ("lo", 0x35)]);
    let mut rx = indexed(p.clone(), &values, 1);
    let first = frame(&p, &values, 1, b"xy");
    let v = rx.receive(0, &first, 0).expect("judged");
    assert_eq!((v.status, v.failed), (Status::First, 0));
    // Bits 12 to 15 are the first byte's high nibble and bit 7 the second byte's top bit: written
    // otherwise, they are no part of the identifier.
    let mut other = frame(&p, &values, 2, b"xy");
    other[0] ^= 0xF0;
    other[1] ^= 0x80;
    let v = rx.receive(0, &other, 1).expect("judged");
    assert_eq!((v.status, v.failed), (Status::Ok, 0));
    // A bit a part owns is: the frame names another identifier.
    let mut stranger = frame(&p, &values, 3, b"xy");
    stranger[1] ^= 0x01;
    let v = rx.receive(0, &stranger, 2).expect("judged");
    assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_IDENT));
}

#[test]
fn a_profile_without_the_length_rule_does_not_judge_the_length() {
    let p = right();
    let values = right_values(ADDR_A);
    let mut rx = indexed(p.clone(), &values, 1);
    rx.receive(0, &frame(&p, &values, 1, b"q"), 0)
        .expect("judged");
    // `frame_minus` leaves the CRC out, and the profile states no length rule:
    // an extra byte the CRC covers is a CRC matter only, never a length one.
    let mut long = frame(&p, &values, 2, b"q");
    long.push(1);
    let v = rx.receive(0, &long, 1).expect("judged");
    assert_eq!(v.failed & FAILED_LENGTH, 0);
}

#[test]
fn senders_take_slots_in_arrival_order_only_with_an_intact_frame() {
    let p = right();
    let expected = right_values(ADDR_A);
    let mut rx = Receiver::new(
        p.clone(),
        &expected,
        Keying::Senders {
            slots: 2,
            bound: None,
        },
        None,
        8,
    )
    .expect("made");
    let of = |address, counter| frame(&p, &right_values(address), counter, b"s");
    // A damaged frame of a sender no slot holds is judged nowhere and takes no slot.
    let mut damaged = of(ADDR_A, 1);
    damaged[0] ^= 1;
    let v = rx.receive(0, &damaged, 0).expect("judged");
    assert_eq!(
        (v.status, v.stream, v.unslotted),
        (Status::Integrity, None, None)
    );
    assert_eq!(rx.slot_sender(0), None);
    // Two senders, two slots, each its own counter.
    assert_eq!(
        rx.receive(0, &of(ADDR_A, 10), 1).expect("judged").stream,
        Some(0)
    );
    assert_eq!(
        rx.receive(0, &of(ADDR_B, 500), 2).expect("judged").stream,
        Some(1)
    );
    assert_eq!(rx.slot_sender(0), Some(right_sender_id(ADDR_A)));
    assert_eq!(rx.slot_sender(1), Some(right_sender_id(ADDR_B)));
    assert_eq!(
        rx.receive(0, &of(ADDR_A, 11), 3).expect("judged").status,
        Status::Ok
    );
    assert_eq!(
        rx.receive(0, &of(ADDR_B, 501), 4).expect("judged").status,
        Status::Ok
    );
    // A damaged frame of a sender that holds a slot is judged in it.
    let mut damaged = of(ADDR_B, 502);
    damaged[0] ^= 1;
    let v = rx.receive(0, &damaged, 5).expect("judged");
    assert_eq!((v.status, v.stream), (Status::Integrity, Some(1)));
    // A third sender finds the table full: not judged, counted, payload still there.
    let v = rx.receive(0, &of(ADDR_C, 1), 6).expect("judged");
    assert_eq!(
        (v.status, v.unslotted, v.stream),
        (Status::Unslotted, Some(Unslotted::Full), None)
    );
    assert_eq!(v.payload_bytes, 1);
    assert_eq!(rx.counts().full, 1);
    assert_eq!(rx.counts().not_listed, 0);
    // The stream argument is the receiver's under sender keying.
    assert_eq!(
        rx.receive(1, &of(ADDR_A, 12), 7),
        Err(ReceiveError::NoSuchStream {
            stream: 1,
            streams: 1
        })
    );
}

#[test]
fn slots_bound_by_a_list_judge_the_listed_and_count_the_rest() {
    let p = left();
    let expected = left_values(ADDR_A);
    let bound = vec![left_sender_id(ADDR_B), left_sender_id(ADDR_A)];
    let mut rx = Receiver::new(
        p.clone(),
        &expected,
        Keying::Senders {
            slots: 4,
            bound: Some(bound),
        },
        None,
        4,
    )
    .expect("made");
    assert_eq!(rx.streams(), 2, "one slot per listed sender");
    let of = |address, counter| frame(&p, &left_values(address), counter, b"b");
    assert_eq!(
        rx.receive(0, &of(ADDR_A, 1), 0).expect("judged").stream,
        Some(1)
    );
    assert_eq!(
        rx.receive(0, &of(ADDR_B, 1), 0).expect("judged").stream,
        Some(0)
    );
    let v = rx.receive(0, &of(ADDR_C, 1), 0).expect("judged");
    assert_eq!(
        (v.status, v.unslotted),
        (Status::Unslotted, Some(Unslotted::NotListed))
    );
    assert_eq!(rx.counts().not_listed, 1);
}

#[test]
fn under_a_bound_list_a_damaged_frame_says_what_it_failed_whoever_it_names() {
    let p = right();
    let expected = right_values(ADDR_A);
    let mut rx = Receiver::new(
        p.clone(),
        &expected,
        Keying::Senders {
            slots: 2,
            bound: Some(vec![right_sender_id(ADDR_A)]),
        },
        None,
        2,
    )
    .expect("made");
    let damaged = |address, counter| {
        let mut bytes = frame(&p, &right_values(address), counter, b"d");
        bytes[0] ^= 1;
        bytes
    };
    // The listed sender's slot is bound before any frame: a damaged one is judged in it.
    let v = rx.receive(0, &damaged(ADDR_A, 1), 0).expect("judged");
    assert_eq!(
        (v.status, v.failed, v.stream, v.unslotted),
        (Status::Integrity, FAILED_CRC, Some(0), None)
    );
    // A damaged frame of a sender the list does not name is no word on who sent it.
    let v = rx.receive(0, &damaged(ADDR_B, 1), 1).expect("judged");
    assert_eq!(
        (v.status, v.failed, v.stream, v.unslotted),
        (Status::Integrity, FAILED_CRC, None, None)
    );
    assert_eq!((rx.counts().not_listed, rx.counts().full), (0, 0));
    // An intact one is, and is counted.
    let v = rx
        .receive(0, &frame(&p, &right_values(ADDR_B), 1, b"d"), 2)
        .expect("judged");
    assert_eq!(
        (v.status, v.failed, v.stream, v.unslotted),
        (Status::Unslotted, 0, None, Some(Unslotted::NotListed))
    );
    assert_eq!((rx.counts().not_listed, rx.counts().full), (1, 0));
    // One slot per listed sender, and no other.
    assert_eq!(rx.streams(), 1);
    assert_eq!(rx.slot_sender(0), Some(right_sender_id(ADDR_A)));
    assert_eq!(rx.slot_sender(1), None);
}

/// Wherever the damage lies, in the sender's number too, a listed sender's frame is told damaged
/// and not of a sender the list leaves out. Turned red by a list read before the integrity.
#[test]
fn under_a_bound_list_damage_to_the_senders_number_is_damage() {
    let p = right();
    let listed = right_sender_id(ADDR_A);
    let mut rx = Receiver::new(
        p.clone(),
        &right_values(ADDR_A),
        Keying::Senders {
            slots: 1,
            bound: Some(vec![listed]),
        },
        None,
        2,
    )
    .expect("made");
    let whole = frame(&p, &right_values(ADDR_A), 1, b"d");
    let mut misnamed = 0;
    for at in 0..whole.len() {
        let mut bytes = whole.clone();
        bytes[at] ^= 1;
        let v = rx.receive(0, &bytes, 0).expect("judged");
        assert_eq!((v.status, v.unslotted), (Status::Integrity, None), "{at}");
        misnamed += usize::from(v.sender != Some(listed));
    }
    assert!(misnamed > 0, "no byte of the frame carries the sender");
    assert_eq!(rx.counts().not_listed, 0);
}

#[test]
fn a_damaged_frame_of_a_new_sender_is_not_counted_full_and_takes_no_slot() {
    let p = right();
    let expected = right_values(ADDR_A);
    let mut rx = Receiver::new(
        p.clone(),
        &expected,
        Keying::Senders {
            slots: 1,
            bound: None,
        },
        None,
        8,
    )
    .expect("made");
    let of = |address, counter| frame(&p, &right_values(address), counter, b"f");
    assert_eq!(
        rx.receive(0, &of(ADDR_A, 7), 0).expect("judged").stream,
        Some(0)
    );
    // Every slot is held. A damaged frame of another sender is judged nowhere and counted
    // nowhere; an intact one is counted full.
    let mut damaged = of(ADDR_B, 1);
    damaged[0] ^= 1;
    let v = rx.receive(0, &damaged, 1).expect("judged");
    assert_eq!(
        (v.status, v.stream, v.unslotted),
        (Status::Integrity, None, None)
    );
    assert_eq!(rx.counts().full, 0);
    let v = rx.receive(0, &of(ADDR_B, 1), 2).expect("judged");
    assert_eq!(
        (v.status, v.stream, v.unslotted),
        (Status::Unslotted, None, Some(Unslotted::Full))
    );
    assert_eq!(rx.counts().full, 1);
    // The slot stays the first sender's: it is never released.
    assert_eq!(rx.slot_sender(0), Some(right_sender_id(ADDR_A)));
    assert_eq!(
        rx.receive(0, &of(ADDR_A, 8), 3).expect("judged").status,
        Status::Ok
    );
}

#[test]
fn a_receiver_is_refused_by_name_when_it_cannot_judge_what_it_is_asked() {
    let one = || Keying::Indexed { streams: 1 };
    let left_new = |gap| Receiver::new(left(), &left_values(ADDR_A), one(), gap, 8).err();
    assert_eq!(
        left_new(Some(13)),
        Some(NewError::MaxGap {
            given: 13,
            limit: 12
        })
    );
    assert_eq!(
        left_new(Some(0)),
        Some(NewError::MaxGap {
            given: 0,
            limit: 12
        })
    );
    assert_eq!(left_new(Some(12)), None, "the ceiling itself is allowed");

    let values = right_values(ADDR_A);
    let senders = |slots| Keying::Senders { slots, bound: None };
    let new = |profile: Profile, keying: Keying, gap: Option<u64>, limit: usize| {
        Receiver::new(profile, &values, keying, gap, limit)
    };
    assert_eq!(
        new(right(), Keying::Indexed { streams: 0 }, None, 8).err(),
        Some(NewError::NoStreams)
    );
    assert_eq!(
        new(right(), senders(0), None, 8).err(),
        Some(NewError::NoStreams)
    );
    assert_eq!(
        new(right(), senders(9), None, 8).err(),
        Some(NewError::TooManySlots { slots: 9, limit: 8 })
    );
    let no_sender = swap(
        RIGHT,
        r#""cell": {"field": "cell", "kind": "kind", "sender": "sender"}"#,
        r#""cell": {"field": "cell", "kind": "kind"}"#,
    );
    let p = Profile::parse(&no_sender).expect("valid");
    assert_eq!(
        new(p, senders(2), None, 8).err(),
        Some(NewError::NoSenderInCell)
    );
    let twice = Keying::Senders {
        slots: 2,
        bound: Some(vec![5, 5]),
    };
    assert_eq!(
        new(right(), twice, None, 8).err(),
        Some(NewError::BadBoundList)
    );
    let too_many = Keying::Senders {
        slots: 1,
        bound: Some(vec![5, 6]),
    };
    assert_eq!(
        new(right(), too_many, None, 8).err(),
        Some(NewError::BadBoundList)
    );
    let too_wide = Keying::Senders {
        slots: 1,
        bound: Some(vec![1 << 24]),
    };
    assert_eq!(
        new(right(), too_wide, None, 8).err(),
        Some(NewError::BadBoundList)
    );
    // An identifier the profile judges must be expected.
    let none = Values::new();
    assert!(matches!(
        Receiver::new(right(), &none, Keying::Indexed { streams: 1 }, None, 8),
        Err(NewError::Expected(_))
    ));
    // A max_gap within the ceiling replaces the profile's own.
    let mut rx = Receiver::new(
        left(),
        &left_values(ADDR_A),
        Keying::Indexed { streams: 1 },
        Some(12),
        8,
    )
    .expect("made");
    let p = left();
    rx.receive(0, &frame(&p, &left_values(ADDR_A), 0, b""), 0)
        .expect("judged");
    assert_eq!(
        rx.receive(0, &frame(&p, &left_values(ADDR_A), 12, b""), 1)
            .expect("judged")
            .status,
        Status::Ok
    );
}

/// A catalog judges a receiver it does not make (`Receiver::check`); turned red by a refusal
/// `check` reads that `new` does not, or reads in another order, or one it leaves out.
#[test]
fn a_receiver_is_judged_without_being_made_as_its_maker_would_refuse_it() {
    let no_sender = Profile::parse(&swap(
        RIGHT,
        r#""cell": {"field": "cell", "kind": "kind", "sender": "sender"}"#,
        r#""cell": {"field": "cell", "kind": "kind"}"#,
    ))
    .expect("valid");
    let senders = |slots, bound| Keying::Senders { slots, bound };
    let indexed = |streams| Keying::Indexed { streams };
    let cases: Vec<(Profile, Values, Keying, Option<u64>, usize)> = vec![
        (left(), left_values(ADDR_A), indexed(1), None, 8),
        (left(), left_values(ADDR_A), indexed(1), Some(12), 8),
        (left(), left_values(ADDR_A), indexed(1), Some(13), 8),
        (left(), left_values(ADDR_A), indexed(1), Some(0), 8),
        (right(), right_values(ADDR_A), indexed(0), None, 8),
        (right(), right_values(ADDR_A), senders(0, None), None, 8),
        (right(), right_values(ADDR_A), senders(9, None), None, 8),
        (right(), right_values(ADDR_A), senders(2, None), None, 8),
        (
            right(),
            right_values(ADDR_A),
            senders(2, Some(vec![5])),
            None,
            8,
        ),
        (
            right(),
            right_values(ADDR_A),
            senders(2, Some(vec![5, 5])),
            None,
            8,
        ),
        (
            right(),
            right_values(ADDR_A),
            senders(1, Some(vec![5, 6])),
            None,
            8,
        ),
        (
            right(),
            right_values(ADDR_A),
            senders(1, Some(vec![1 << 24])),
            None,
            8,
        ),
        (no_sender, right_values(ADDR_A), senders(2, None), None, 8),
        // Refused at the identifier before the keying: both are wrong here.
        (right(), Values::new(), indexed(0), None, 8),
        (left(), left_values(ADDR_A), indexed(0), Some(13), 8),
    ];
    let mut refused = 0;
    for (profile, values, keying, gap, limit) in cases {
        let judged = Receiver::check(&profile, &values, keying.clone(), gap, limit);
        let made = Receiver::new(profile, &values, keying.clone(), gap, limit).map(|_| ());
        assert_eq!(judged, made, "{keying:?} with max_gap {gap:?}");
        refused += usize::from(judged.is_err());
    }
    assert_eq!(refused, 11, "four of the cases are made");
}

// ---------------------------------------------------------------- the sender

/// Turned red by a count that is off by one at either end, a wrapping stream
/// given an end, or a stream the sender lacks answered.
#[test]
fn frames_left_counts_what_a_stream_may_still_protect() {
    let p = right();
    let refuse = SenderOptions {
        streams: 2,
        first_counter: 0xFFFF_FFFD,
        ..SenderOptions::default()
    };
    let mut tx = StreamSender::new(p.clone(), right_values(ADDR_A), refuse).expect("made");
    assert_eq!(tx.frames_left(0), Ok(Some(3)));
    for _ in 0..3 {
        tx.protect(0, b"a").expect("sent");
    }
    assert_eq!(tx.frames_left(0), Ok(Some(0)));
    assert_eq!(tx.frames_left(1), Ok(Some(3)));
    assert_eq!(
        tx.frames_left(2),
        Err(SendError::NoSuchStream {
            stream: 2,
            streams: 2
        })
    );
    tx.set(1, 0).expect("set");
    assert_eq!(tx.frames_left(1), Ok(Some(0x1_0000_0000)));
    let wrap = SenderOptions {
        rollover: Rollover::Wrap,
        ..SenderOptions::default()
    };
    let tx = StreamSender::new(p, right_values(ADDR_A), wrap).expect("made");
    assert_eq!(tx.frames_left(0), Ok(None));
}

#[test]
fn the_sender_keeps_a_counter_per_stream_and_refuses_what_it_cannot_send() {
    let p = right();
    let options = SenderOptions {
        streams: 2,
        first_counter: 0xFFFF_FFFE,
        ..SenderOptions::default()
    };
    let mut tx = StreamSender::new(p.clone(), right_values(ADDR_A), options).expect("made");
    assert_eq!(tx.protect(0, b"a").expect("sent").counter, 0xFFFF_FFFE);
    assert_eq!(tx.protect(0, b"a").expect("sent").counter, 0xFFFF_FFFF);
    assert_eq!(
        tx.protect(0, b"a"),
        Err(SendError::Spent {
            stream: 0,
            max: 0xFFFF_FFFF
        })
    );
    assert_eq!(tx.next(0), Ok(None));
    assert_eq!(
        tx.protect(1, b"a").expect("sent").counter,
        0xFFFF_FFFE,
        "stream 1 is its own"
    );
    assert_eq!(
        tx.protect(2, b"a"),
        Err(SendError::NoSuchStream {
            stream: 2,
            streams: 2
        })
    );
    assert_eq!(
        tx.set(0, 1 << 32),
        Err(SendError::CounterDoesNotFit {
            value: 1 << 32,
            max: 0xFFFF_FFFF
        })
    );
    tx.set(0, 7).expect("set");
    assert_eq!(tx.protect(0, b"a").expect("sent").counter, 7);

    let wrap = SenderOptions {
        first_counter: 0xFFFF_FFFF,
        rollover: Rollover::Wrap,
        ..SenderOptions::default()
    };
    let mut tx = StreamSender::new(p.clone(), right_values(ADDR_A), wrap).expect("made");
    tx.protect(0, b"").expect("sent");
    assert_eq!(tx.next(0), Ok(Some(0)));

    let stated = right_values(ADDR_A).whole("counter", 3);
    assert_eq!(
        StreamSender::new(p.clone(), stated, SenderOptions::default()).err(),
        Some(SendError::CounterStated {
            field: String::from("counter")
        })
    );
    let missing = Values::new().whole("ident", 1).address(ADDR_A);
    assert!(matches!(
        StreamSender::new(p.clone(), missing, SenderOptions::default()),
        Err(SendError::Build(_))
    ));
    let none = SenderOptions {
        streams: 0,
        ..SenderOptions::default()
    };
    assert_eq!(
        StreamSender::new(p.clone(), right_values(ADDR_A), none).err(),
        Some(SendError::NoStreams)
    );
    let wide = SenderOptions {
        first_counter: 1 << 32,
        ..SenderOptions::default()
    };
    assert!(matches!(
        StreamSender::new(p, right_values(ADDR_A), wide),
        Err(SendError::CounterDoesNotFit { .. })
    ));
}

/// A catalog judges a sender it does not make (`StreamSender::check`), through a check of the
/// header that writes none (`check_template`); turned red by a refusal either reads that its
/// maker does not, or reads in another order, or one it leaves out.
#[test]
fn a_sender_is_judged_without_being_made_as_its_maker_would_refuse_it() {
    let p = right();
    let options = |streams, first_counter| SenderOptions {
        streams,
        first_counter,
        ..SenderOptions::default()
    };
    let cases: Vec<(Values, SenderOptions)> = vec![
        (right_values(ADDR_A), SenderOptions::default()),
        (
            right_values(ADDR_A).whole("counter", 3),
            SenderOptions::default(),
        ),
        (
            Values::new().whole("ident", 1).address(ADDR_A),
            SenderOptions::default(),
        ),
        (
            right_values(ADDR_A).whole("nope", 1),
            SenderOptions::default(),
        ),
        (
            right_values(ADDR_A).whole("crc", 1),
            SenderOptions::default(),
        ),
        (
            right_values(ADDR_A).whole("ident", 1 << 16),
            SenderOptions::default(),
        ),
        (
            right_values(ADDR_A).parts("ident", &[("sys", 1)]),
            SenderOptions::default(),
        ),
        (Values::new().whole("ident", 1), SenderOptions::default()),
        (right_values(ADDR_A), options(0, 0)),
        (right_values(ADDR_A), options(1, 1 << 32)),
        // Refused at the streams before the counter or the header: all three are wrong here.
        (Values::new().whole("counter", 3), options(0, 1 << 32)),
    ];
    let mut refused = 0;
    for (values, options) in cases {
        let header = values.clone().whole("counter", 0);
        let judged = StreamSender::check(&p, values.clone(), &options);
        let made = StreamSender::new(p.clone(), values, options).map(|_| ());
        assert_eq!(judged, made, "{options:?}");
        refused += usize::from(judged.is_err());
        if options == SenderOptions::default()
            && !matches!(judged, Err(SendError::CounterStated { .. }))
        {
            assert_eq!(
                check_template(&p, &header),
                build_template(&p, &header).map(|_| ())
            );
        }
    }
    assert_eq!(refused, 10, "one of the cases is made");
}

/// The rollover rule both senders ask (`sources/algorithms/counter_after.scxml`, generated) is
/// the rule each wrote by hand before: the next value below the field's largest, and past it the
/// restart value when the sender restarts and none when it does not, at every counter width.
#[test]
fn the_generated_rollover_is_the_rule_each_sender_had() {
    for bytes in 1..=8u8 {
        let largest = crate::e2e_crc::width_mask(bytes * 8);
        for sent in [0, 1, largest / 2, largest - 1, largest] {
            for (restarts, restart_at) in [(false, 0), (true, 0), (true, 1), (true, largest)] {
                let want = if sent < largest {
                    Some(sent + 1)
                } else if restarts {
                    Some(restart_at)
                } else {
                    None
                };
                assert_eq!(
                    crate::sending_counter::counter_after(sent, largest, restarts, restart_at),
                    want,
                    "{bytes} bytes, sent {sent}, restarts {restarts} at {restart_at}"
                );
            }
        }
    }
}

/// The sender's rollover and the receiver's verdict together, as `docs/formal/E2eCounters.tla`
/// models them: across the wrap of the counter, a frame after lost ones (fewer than the profile's
/// gap) is in range by the step it skipped, the same frame again is a repetition, and a frame the
/// sender refused took no number, so it reads as no loss.
#[test]
fn across_the_wrap_the_receiver_reads_every_loss_and_repetition_the_sender_made() {
    for (p, values, repeated) in [
        (left(), left_values(ADDR_A), Status::CounterError),
        (right(), right_values(ADDR_B), Status::Repeated),
    ] {
        let max = p.fields()[p.counter().field].max_value();
        let options = SenderOptions {
            first_counter: max - 15,
            rollover: Rollover::Wrap,
            ..SenderOptions::default()
        };
        let mut tx = StreamSender::new(p.clone(), values.clone(), options).expect("made");
        let mut rx = indexed(p.clone(), &values, 1);
        let mut out = [0u8; 64];
        let need = tx.frame_bytes(3);
        let mut lost = 0u64;
        let mut now = 0u64;
        for i in 0..48u64 {
            if i % 5 == 4 {
                assert!(
                    tx.protect_into(0, b"abc", &mut out[..need - 1]).is_err(),
                    "a buffer one byte short is refused"
                );
            }
            let written = tx.protect_into(0, b"abc", &mut out).expect("written");
            if i % 4 == 2 {
                lost += 1;
                continue;
            }
            now += 1;
            let v = rx.receive(0, &out[..written.len], now).expect("judged");
            let want = if i == 0 {
                (Status::First, None)
            } else {
                (Status::Ok, Some(lost + 1))
            };
            assert_eq!(
                (v.status, v.step),
                want,
                "{}: frame {i}, counter {}",
                p.name(),
                written.counter
            );
            lost = 0;
            if i % 7 == 3 {
                now += 1;
                let again = rx.receive(0, &out[..written.len], now).expect("judged");
                assert_eq!(
                    (again.status, again.step),
                    (repeated, Some(0)),
                    "{}: frame {i} again",
                    p.name()
                );
            }
        }
        assert_eq!(
            tx.next(0),
            Ok(Some(32)),
            "{}: the counter wrapped",
            p.name()
        );
    }
}

#[test]
fn a_sent_frame_is_the_reference_build_and_the_receiver_reads_it_back() {
    for (p, values) in [
        (left(), left_values(ADDR_A)),
        (right(), right_values(ADDR_B)),
    ] {
        let options = SenderOptions {
            first_counter: 5,
            crc_cache: true,
            ..SenderOptions::default()
        };
        let mut tx = StreamSender::new(p.clone(), values.clone(), options).expect("made");
        let mut rx = indexed(p.clone(), &values, 1);
        for (i, payload) in [&b"one"[..], b"one", b"two", b"", b"two"]
            .iter()
            .enumerate()
        {
            let sent = tx.protect(0, payload).expect("sent");
            assert_eq!(
                sent.bytes,
                frame(&p, &values, sent.counter, payload),
                "{}: frame {i}",
                p.name()
            );
            let v = rx.receive(0, &sent.bytes, i as u64).expect("judged");
            let want = if i == 0 { Status::First } else { Status::Ok };
            assert_eq!(
                (v.status, v.counter),
                (want, Some(sent.counter)),
                "{}: frame {i}",
                p.name()
            );
            assert_eq!(
                &sent.bytes[v.payload_offset..v.payload_offset + v.payload_bytes],
                *payload
            );
        }
    }
}

/// A frame written into the caller's buffer is the reference build, whether it is built in full
/// or from the stream's cache; a buffer one byte short is refused and consumes no counter value;
/// and the frame read where it lies reads as the frame written out.
#[test]
fn a_frame_written_in_place_is_the_reference_build_and_reads_back_in_place() {
    for (p, values) in [
        (left(), left_values(ADDR_A)),
        (right(), right_values(ADDR_B)),
    ] {
        let options = SenderOptions {
            crc_cache: true,
            ..SenderOptions::default()
        };
        let mut tx = StreamSender::new(p.clone(), values.clone(), options).expect("made");
        let mut out = [0u8; 64];
        for payload in [&b"one"[..], b"one", b"two"] {
            let need = tx.frame_bytes(payload.len());
            let next = tx.next(0).expect("a stream");
            assert_eq!(
                tx.protect_into(0, payload, &mut out[..need - 1]),
                Err(SendError::Capacity {
                    need,
                    have: need - 1
                }),
                "{}",
                p.name()
            );
            assert_eq!(
                tx.next(0).expect("a stream"),
                next,
                "a refusal consumes nothing"
            );
            let written = tx.protect_into(0, payload, &mut out).expect("written");
            assert_eq!(written.len, need);
            let frame_bytes = &out[..written.len];
            assert_eq!(
                frame_bytes,
                frame(&p, &values, written.counter, payload).as_slice(),
                "{}",
                p.name()
            );
            let view = crate::e2e_frame::open_view(&p, frame_bytes).expect("a view");
            let opened = open(&p, frame_bytes).expect("opened");
            assert_eq!(
                (view.crc_ok, view.counter(&p), view.length_matches_frame),
                (
                    opened.crc_ok,
                    opened.counter(&p),
                    opened.length_matches_frame
                )
            );
            for (index, field) in opened.fields.iter().enumerate() {
                assert_eq!(view.value(&p, index), field.value);
                for (part, value) in field.parts.iter().enumerate() {
                    assert_eq!(view.part(&p, index, part), *value);
                }
            }
        }
    }
}

/// A small generator of test input, so the sweep is the same on every run.
struct Xorshift(u64);

impl Xorshift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

/// A profile with a CRC of `width` bits and the cover in `order`.
fn sweep_profile(width: u8, crc: &str, order: &[&str]) -> Profile {
    let cover: Vec<String> = order.iter().map(|n| format!("\"{n}\"")).collect();
    let text = format!(
        r#"{{"name": "sweep",
  "fields": [{{"name": "tag", "bytes": 3, "xor": "0x0F0E0D"}},
             {{"name": "counter", "bytes": 2}},
             {{"name": "crc", "bytes": {bytes}}},
             {{"name": "length", "bytes": 2}}],
  "crc": {{"field": "crc", "width": {width}, {crc}, "cover": [{cover}]}},
  "length": {{"field": "length", "counts": "frame"}},
  "counter": {{"field": "counter", "max_gap": 2, "timeout_ms": 10}}}}"#,
        bytes = width / 8,
        cover = cover.join(", "),
    );
    Profile::parse(&text).expect("the sweep profile is valid")
}

#[test]
fn the_crc_cache_gives_the_bytes_the_full_computation_gives() {
    // One published parameter set for each width the engine supports.
    let engines: [(u8, &str); 4] = [
        (
            8,
            r#""poly": "0x07", "init": "0x00", "refin": false, "refout": false, "xorout": "0x00""#,
        ),
        (
            16,
            r#""poly": "0x8005", "init": "0x0000", "refin": true, "refout": true, "xorout": "0x0000""#,
        ),
        (
            32,
            r#""poly": "0x1EDC6F41", "init": "0xFFFFFFFF", "refin": true, "refout": true, "xorout": "0xFFFFFFFF""#,
        ),
        (
            64,
            r#""poly": "0x1B", "init": "0xFFFFFFFFFFFFFFFF", "refin": true, "refout": true, "xorout": "0xFFFFFFFFFFFFFFFF""#,
        ),
    ];
    // The counter first, in the middle, last, and not covered at all.
    let orders: [&[&str]; 4] = [
        &["counter", "@payload", "tag", "length"],
        &["tag", "@payload", "counter", "length"],
        &["length", "tag", "@payload", "counter"],
        &["@payload", "tag", "length"],
    ];
    let mut rng = Xorshift(0x9E37_79B9_7F4A_7C15);
    for (width, params) in engines {
        for order in orders {
            let p = sweep_profile(width, params, order);
            let values = Values::new().whole("tag", 0x00AB_CDEF & 0xFF_FFFF);
            let options = SenderOptions {
                streams: 2,
                first_counter: 0xFFF0,
                rollover: Rollover::Wrap,
                crc_cache: true,
            };
            let mut tx = StreamSender::new(p.clone(), values.clone(), options).expect("made");
            let mut payloads: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
            let mut cached = 0;
            for _ in 0..200 {
                let stream = (rng.next() % 2) as usize;
                if !rng.next().is_multiple_of(3) || payloads[stream].is_empty() {
                    let len = (rng.next() % 40) as usize;
                    payloads[stream] = (0..len).map(|_| rng.next() as u8).collect();
                }
                let sent = tx.protect(stream, &payloads[stream]).expect("sent");
                cached += usize::from(sent.from_cache);
                assert_eq!(
                    sent.bytes,
                    frame(&p, &values, sent.counter, &payloads[stream]),
                    "width {width}, order {order:?}, counter {}",
                    sent.counter
                );
            }
            assert!(
                cached > 0,
                "width {width}, order {order:?}: the cache was used"
            );
        }
    }
    // With the cache off, no frame comes from it.
    let p = right();
    let mut tx =
        StreamSender::new(p, right_values(ADDR_A), SenderOptions::default()).expect("made");
    tx.protect(0, b"same").expect("sent");
    assert!(!tx.protect(0, b"same").expect("sent").from_cache);
}

/// A sender and a receiver made from one shared profile hold that profile, not
/// a copy of it, and a profile handed over by value is the receiver's own.
/// Turned red by a constructor that copies the profile it is handed.
#[test]
fn a_shared_profile_is_held_by_its_sender_and_receiver_not_copied() {
    let shared = Shared::try_boxed(right()).unwrap_or_else(|_| unreachable!("room for it"));
    let tx = StreamSender::sharing(
        shared.clone(),
        right_values(ADDR_A),
        SenderOptions::default(),
    )
    .expect("made");
    let one = || Keying::Indexed { streams: 1 };
    let rx =
        Receiver::sharing(shared.clone(), &right_values(ADDR_A), one(), None, 8).expect("made");
    assert!(core::ptr::eq(tx.profile(), &*shared));
    assert!(core::ptr::eq(rx.profile(), &*shared));
    let owned = Receiver::new(right(), &right_values(ADDR_A), one(), None, 8).expect("made");
    assert!(!core::ptr::eq(owned.profile(), &*shared));
}

// ------------------------------------------------- the words of a refusal

// A door hands a refusal to a C caller as text, so the words are part of what
// the door promises: each is held byte for byte, with the place it names.

/// Every row whose text differs from the one held, reported together.
fn assert_texts(rows: &[(&str, String, &str)]) {
    let wrong: Vec<String> = rows
        .iter()
        .filter(|(_, said, held)| said != held)
        .map(|(what, said, held)| format!("{what}\n  said: {said}\n  held: {held}"))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn shown(value: impl core::fmt::Display) -> String {
    format!("{value}")
}

fn said<T, E: core::fmt::Display>(result: Result<T, E>) -> String {
    match result {
        Ok(_) => String::from("(accepted)"),
        Err(e) => shown(e),
    }
}

/// A plain field derived from the address, which neither synthetic layout has.
const DERIVED_FIELD: &str = r#"{
  "name": "syn-derived",
  "fields": [
    {"name": "crc", "bytes": 1},
    {"name": "counter", "bytes": 1},
    {"name": "length", "bytes": 1},
    {"name": "tag", "bytes": 2, "derive": {"from": "address", "mask": "0xFF"}}
  ],
  "crc": {"field": "crc", "width": 8, "poly": "0x1D", "init": "0x00",
          "refin": false, "refout": false, "xorout": "0x00",
          "cover": ["counter", "length", "tag", "@payload"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 100}
}"#;

#[test]
fn a_profile_is_refused_in_these_words() {
    let long_name = format!(r#""name": "{}""#, "n".repeat(65));
    let length_field = r#"{"name": "length", "bytes": 2}"#;
    let length_rule = r#""length": {"field": "length", "counts": "frame"}"#;
    let result_part = r#"{"name": "result", "lsb": 27, "width": 3}"#;
    let derive = r#""derive": {"from": "address", "mask": "0x00FF0FF0", "xor": "0xA5A0"}"#;
    let cover = r#""cover": ["ident", "cell", "@payload", "length", "counter"]"#;
    let judge = r#""judge": {"ident": "ident","#;
    let cell =
        r#""cell": {"field": "cell", "kind": "kind", "result": "result", "sender": "sender"}"#;
    let rows: &[(&str, &str, &str)] = &[
        // The document reader's own refusals.
        (
            length_rule,
            r#""length": 5"#,
            "/length: expected an object, found a number",
        ),
        (
            cover,
            r#""cover": "all""#,
            "/crc/cover: expected an array, found a string",
        ),
        (
            derive,
            r#""derive": {"from": "address", "mask": "0xFF", "shift": 2}"#,
            "/fields/4/split/2/derive/shift: unknown key `shift` (allowed here: from, mask, xor)",
        ),
        (
            length_rule,
            r#""length": {"field": "length", "field": "length", "counts": "frame"}"#,
            "/length/field: the key `field` appears twice",
        ),
        (
            length_rule,
            r#""length": {"field": "length"}"#,
            "/length: the key `counts` is required",
        ),
        (
            length_field,
            r#"{"name": "length", "bytes": 2.5}"#,
            "/fields/3/bytes: `2.5` is not a plain unsigned decimal number: write hexadecimal as a \
             string such as \"0x1f\"",
        ),
        (
            length_field,
            r#"{"name": "length", "bytes": true}"#,
            "/fields/3/bytes: expected an unsigned integer (a number, or a string of decimal or \
             0x hex digits), found a boolean",
        ),
        (
            r#""length": true,"#,
            r#""length": "yes","#,
            "/judge/length: expected true or false, found a string",
        ),
        (
            r#""counts": "frame""#,
            r#""counts": 1"#,
            "/length/counts: expected a string, found a number",
        ),
        (
            length_field,
            r#"{"name": "length", "bytes": "0x10000000000000000"}"#,
            "/fields/3/bytes: `0x10000000000000000` does not fit in 64 bits",
        ),
        (
            length_field,
            r#"{"name": "length", "bytes": "0xZZ"}"#,
            "/fields/3/bytes: `0xZZ` is not hexadecimal digits after `0x`",
        ),
        (
            length_field,
            r#"{"name": "length", "bytes": "-2"}"#,
            "/fields/3/bytes: `-2` is not an unsigned integer: write decimal digits with no sign or \
             leading zero, or `0x` and hex digits",
        ),
        // The profile's.
        (
            length_rule,
            r#""length": {"field": "crc", "counts": "frame"}"#,
            "the crc and length are the same field `crc`: each of them gives a field its own meaning",
        ),
        (
            r#""name": "syn-left""#,
            long_name.as_str(),
            "/name: a name is at most 64 bytes, this one is 65",
        ),
        (
            r#""name": "syn-left""#,
            r#""name": "syn left""#,
            "/name: `syn left` has the character ' ': a name is letters, digits, `_`, `-` and `.`",
        ),
        (
            r#""name": "syn-left""#,
            r#""name": "a\tb""#,
            "/name: `a\tb` has the character '\\t': a name is letters, digits, `_`, `-` and `.`",
        ),
        (
            r#""name": "syn-left""#,
            r#""name": "it's""#,
            "/name: `it's` has the character '\\'': a name is letters, digits, `_`, `-` and `.`",
        ),
        (
            length_field,
            r#"{"name": "crc", "bytes": 2}"#,
            "/fields/3/name: two fields are called `crc`",
        ),
        (
            length_field,
            r#"{"name": "length", "bytes": 9}"#,
            "/fields/3/bytes: a field is 1 to 8 bytes wide, this one is 9",
        ),
        (
            r#""xor": "0x00C0FFEE""#,
            r#""xor": "0x100000000""#,
            "/fields/2/xor: the xor 0x100000000 does not fit the field's 32 bits",
        ),
        (
            r#"{"name": "cell", "bytes": 4,"#,
            r#"{"name": "cell", "bytes": 4, "derive": {"from": "address", "mask": "0xFF"},"#,
            "/fields/4/derive: the field `cell` is split: a split field derives a value part by part, \
             in the part's own `derive`",
        ),
        (
            r#"{"name": "cell", "bytes": 4,"#,
            r#"{"name": "cell", "bytes": 4, "max": 9,"#,
            "/fields/4/max: the field `cell` is split: a split field bounds its values part by part, \
             in the part's own `max`",
        ),
        (
            r#"{"name": "counter", "bytes": 1}"#,
            r#"{"name": "counter", "bytes": 1, "max": 9}"#,
            "/fields/0/max: `counter` is the crc, length or counter field, whose value the mechanism \
             gives: leave `max` out",
        ),
        (
            length_field,
            r#"{"name": "length", "bytes": 2, "split": []}"#,
            "/fields/3/split: a split has 1 to 64 parts, this one has 0",
        ),
        (
            result_part,
            r#"{"name": "kind", "lsb": 27, "width": 3}"#,
            "/fields/4/split/1/name: two parts of one field are called `kind`",
        ),
        (
            result_part,
            r#"{"name": "result", "lsb": 30, "width": 3}"#,
            "/fields/4/split/1: the part `result` (lsb 30, width 3) does not fit the field's 32 bits",
        ),
        (
            result_part,
            r#"{"name": "result", "lsb": 28, "width": 3}"#,
            "/fields/4/split/1: the part `result` overlaps an earlier part of the same field",
        ),
        (
            derive,
            r#""derive": {"from": "clock", "mask": "0xFF"}"#,
            "/fields/4/split/2/derive/from: `clock` is not a source a value is derived from \
             (expected `address`)",
        ),
        (
            derive,
            r#""derive": {"from": "address", "mask": "0x08000000"}"#,
            "/fields/4/split/2/derive/mask: the mask 0x8000000 does not fit the 27 bits it derives",
        ),
        (
            derive,
            r#""derive": {"from": "address", "mask": "0xFF", "xor": "0x08000000"}"#,
            "/fields/4/split/2/derive/xor: the xor 0x8000000 does not fit the 27 bits it derives",
        ),
        (
            r#"{"name": "crc", "bytes": 4}"#,
            r#"{"name": "crc", "bytes": 4, "xor": "0x1"}"#,
            "/crc/field: the crc field `crc` carries an xor or a split: a crc field is read as a \
             plain integer",
        ),
        (
            r#"{"name": "counter", "bytes": 1}"#,
            r#"{"name": "counter", "bytes": 1, "derive": {"from": "address", "mask": "0xFF"}}"#,
            "/counter/field: the counter field `counter` is derived from the address: a counter \
             field is given its value by the mechanism",
        ),
        (
            r#""width": 32"#,
            r#""width": 24"#,
            "/crc/width: a CRC width of 24 bits is not supported (this library has 8, 16, 32 \
             and 64)",
        ),
        (
            r#""poly": "0x1EDC6F41""#,
            r#""poly": "0x11EDC6F41""#,
            "/crc/poly: the CRC poly 0x11edc6f41 does not fit the 32-bit width",
        ),
        (
            judge,
            r#""judge": {"ident": "nothing","#,
            "/judge/ident: no field is called `nothing`",
        ),
        (
            r#"{"name": "crc", "bytes": 4}"#,
            r#"{"name": "crc", "bytes": 2}"#,
            "/crc/field: the crc field `crc` is 16 bits wide, narrower than the 32-bit CRC",
        ),
        (
            cover,
            r#""cover": ["ident", "crc"]"#,
            "/crc/cover/1: the crc field `crc` is never covered: it holds the result",
        ),
        (
            cover,
            r#""cover": ["ident", "ident"]"#,
            "/crc/cover/1: `ident` is covered twice",
        ),
        (
            length_rule,
            r#""length": {"field": "length", "counts": "frame_minus", "fields": ["crc", "crc"]}"#,
            "/length/fields/1: `crc` is listed twice",
        ),
        (
            r#""counts": "frame""#,
            r#""counts": "body""#,
            "/length/counts: `body` is not a length rule (expected `frame` or `frame_minus`)",
        ),
        (
            judge,
            r#""slot": {"message": ["counter"]}, "judge": {"ident": "ident","#,
            "/slot/message/0: `counter` is the crc, length or counter field: it changes from frame \
             to frame, so a slot keyed on it would never see a second frame",
        ),
        (
            judge,
            r#""slot": {"message": ["ident", "ident"]}, "judge": {"ident": "ident","#,
            "/slot/message/1: `ident` is listed twice",
        ),
        (
            r#""max_gap": 4,"#,
            r#""max_gap": 256,"#,
            "/counter/max_gap: max_gap is 1 to 255 for the 1-byte counter `counter`, this one is 256",
        ),
        (
            r#""max_gap_ceiling": 12"#,
            r#""max_gap_ceiling": 256"#,
            "/counter/max_gap_ceiling: max_gap_ceiling is 1 to 255 for the 1-byte counter \
             `counter`, this one is 256",
        ),
        (
            r#""max_gap_ceiling": 12"#,
            r#""max_gap_ceiling": 3"#,
            "/counter/max_gap: max_gap 4 is above the profile's max_gap_ceiling 3",
        ),
        (
            judge,
            r#""judge": {"ident": "counter","#,
            "/judge/ident: `counter` is the crc, length or counter field, each judged by a rule of \
             its own: the identifier is another field",
        ),
        (
            r#""counter_errors": "joined""#,
            r#""counter_errors": "merged""#,
            "/judge/counter_errors: `merged` is not a way to report counter errors (expected \
             `apart` or `joined`)",
        ),
        (
            r#""out_of_range": "keeps_baseline""#,
            r#""out_of_range": "resets""#,
            "/judge/out_of_range: `resets` is not what a step out of range does (expected \
             `moves_baseline` or `keeps_baseline`)",
        ),
        (
            cell,
            r#""cell": {"field": "length", "sender": "sender"}"#,
            "/cell/field: the cell field `length` is not split: a cell names parts of a split field",
        ),
        (
            cell,
            r#""cell": {"field": "cell", "sender": "origin"}"#,
            "/cell/sender: the field `cell` has no part called `origin`",
        ),
        (
            cell,
            r#""cell": {"field": "cell", "kind": "kind", "result": "kind"}"#,
            "/cell/result: the part `kind` is named twice in the cell",
        ),
        // The rules a profile may state beside these.
        (
            cover,
            r#""cover": ["ident", "@lead"]"#,
            "/crc/cover/1: `@lead` is the body before the header, and this profile's header starts \
             the frame: frame.header_offset is 0",
        ),
        (
            r#""max_gap_ceiling": 12"#,
            r#""max_gap_ceiling": 12, "baseline": 256"#,
            "/counter/baseline: baseline is 0 to 255 for the 1-byte counter `counter`, this one is \
             256",
        ),
        (
            r#""out_of_range": "keeps_baseline""#,
            r#""out_of_range": "keeps_baseline", "expect": [{"field": "counter"}]"#,
            "/judge/expect/0/field: `counter` is the crc, length or counter field, each judged by a \
             rule of its own",
        ),
        (
            r#""out_of_range": "keeps_baseline""#,
            r#""out_of_range": "keeps_baseline", "expect": [{"field": "ident"}]"#,
            "/judge/expect/0/field: `ident` is the identifier, which `ident` judges",
        ),
        (
            r#""out_of_range": "keeps_baseline""#,
            r#""out_of_range": "keeps_baseline", "expect": [{"field": "cell"}, {"field": "cell"}]"#,
            "/judge/expect/1/field: the field `cell` is listed twice",
        ),
        (
            r#""out_of_range": "keeps_baseline""#,
            r#""out_of_range": "keeps_baseline", "expect": [{"field": "cell", "parts": ["zzz"]}]"#,
            "/judge/expect/0/parts/0: the field `cell` has no part called `zzz`",
        ),
        (
            r#""out_of_range": "keeps_baseline""#,
            r#""out_of_range": "keeps_baseline", "expect": [{"field": "cell", "parts": ["kind", "kind"]}]"#,
            "/judge/expect/0/parts/1: the part `kind` is listed twice",
        ),
        (
            r#""name": "syn-left","#,
            r#""name": "syn-left", "frame": {"header_offset": "0xFFFFFFFFFFFFFFFF"},"#,
            "/frame/header_offset: the header offset 18446744073709551615 is too large",
        ),
        (
            r#""name": "syn-left","#,
            r#""name": "syn-left", "frame": {"min_bytes": 3},"#,
            "/frame/min_bytes: min_bytes is at least the header's 15 bytes, this one is 3",
        ),
        (
            r#""name": "syn-left","#,
            r#""name": "syn-left", "frame": {"header_offset": 2, "max_bytes": 3},"#,
            "/frame/max_bytes: max_bytes is at least the 17 bytes up to the header's end, this one \
             is 3",
        ),
        (
            r#""name": "syn-left","#,
            r#""name": "syn-left", "frame": {"min_bytes": 40, "max_bytes": 20},"#,
            "/frame/min_bytes: min_bytes 40 is above max_bytes 20: no frame would fit",
        ),
    ];
    let mut texts: Vec<(&str, String, &str)> = rows
        .iter()
        .map(|&(from, to, held)| (to, said(Profile::parse(&swap(LEFT, from, to))), held))
        .collect();
    let counter = r#""counter": {"field": "counter", "max_gap": 2, "timeout_ms": 100}"#;
    let parts_of_a_plain_field = swap(
        DERIVED_FIELD,
        counter,
        r#""counter": {"field": "counter", "max_gap": 2, "timeout_ms": 100},
           "judge": {"expect": [{"field": "tag", "parts": ["a"]}]}"#,
    );
    texts.push((
        "parts of a field that is not split",
        said(Profile::parse(&parts_of_a_plain_field)),
        "/judge/expect/0/parts: the field `tag` is not split: leave `parts` out to judge it whole",
    ));
    let no_fields = r#"{"name": "p", "fields": [], "crc": {}, "length": {}, "counter": {}}"#;
    texts.push((
        no_fields,
        said(Profile::parse(no_fields)),
        "/fields: a profile has 1 to 32 fields, this one has 0",
    ));
    texts.push((
        "a text that is not JSON",
        shown(DocError::Syntax {
            offset: 7,
            expected: "a value",
        }),
        "not JSON at byte 7: expected a value",
    ));
    // The profile checks a CRC's width before the engine does, so the
    // engine's own words for it are reached only through the engine.
    texts.push((
        "a CRC engine of 7 bits",
        said(Crc::new(CrcParams {
            width: 7,
            poly: 0,
            init: 0,
            refin: false,
            refout: false,
            xorout: 0,
        })),
        "a CRC width of 7 bits is not supported (this library has 8, 16, 32 and 64)",
    ));
    assert_texts(&texts);
}

#[test]
fn the_values_of_a_frame_are_refused_in_these_words() {
    let profile = left();
    let cell: &[(&str, u64)] = &[("kind", 1), ("result", 2)];
    let with_ident = |ident: &[(&str, u64)]| {
        Values::new()
            .parts("ident", ident)
            .parts("cell", cell)
            .address(ADDR_A)
            .whole("counter", 1)
    };
    let whole = || left_values(ADDR_A).whole("counter", 1);
    let rows = [
        (
            "a name that is no field",
            whole().whole("nope", 1),
            "/nope: no field is called `nope`",
        ),
        (
            "the CRC stated",
            whole().whole("crc", 0),
            "/crc: the crc field `crc` is computed: leave it out",
        ),
        (
            "the length stated",
            whole().whole("length", 0),
            "/length: the length field `length` is computed: leave it out",
        ),
        (
            "a field twice",
            whole().whole("counter", 2),
            "/counter: the field `counter` is supplied twice",
        ),
        (
            "a derived part and no address",
            Values::new()
                .parts("ident", &[("sys", 1), ("mid", 2)])
                .parts("cell", cell)
                .whole("counter", 1),
            "no `@address` is stated, and the part `sender` of `cell` is derived from it",
        ),
        (
            "a field left out",
            Values::new()
                .parts("cell", cell)
                .address(ADDR_A)
                .whole("counter", 1),
            "no value for the field `ident`",
        ),
        (
            "a number for a split field",
            Values::new()
                .whole("ident", 5)
                .parts("cell", cell)
                .address(ADDR_A)
                .whole("counter", 1),
            "/ident: the field `ident` is split into parts: supply an object with sys, mid",
        ),
        (
            "a value wider than its field",
            left_values(ADDR_A).whole("counter", 256),
            "/counter: 256 does not fit the 1-byte field `counter`",
        ),
        (
            "parts for a plain field",
            left_values(ADDR_A).parts("counter", &[("a", 1)]),
            "/counter: the field `counter` is not split: supply a number",
        ),
        (
            "a part the field has not",
            with_ident(&[("sys", 1), ("mid", 2), ("zzz", 3)]),
            "/ident/zzz: the field `ident` has no part called `zzz`",
        ),
        (
            "a part twice",
            with_ident(&[("sys", 1), ("sys", 2)]),
            "/ident/sys: the part `sys` is supplied twice",
        ),
        (
            "a derived part stated",
            Values::new()
                .parts("ident", &[("sys", 1), ("mid", 2)])
                .parts("cell", &[("kind", 1), ("result", 2), ("sender", 5)])
                .address(ADDR_A)
                .whole("counter", 1),
            "/cell/sender: the part `sender` of `cell` is derived from `@address`: leave it out",
        ),
        (
            "a part left out",
            with_ident(&[("sys", 1)]),
            "/ident: no value for the part `mid` of `ident`",
        ),
        (
            "a value wider than its part",
            with_ident(&[("sys", 0x1000), ("mid", 2)]),
            "/ident/sys: 4096 does not fit the 12-bit part `sys` of `ident`",
        ),
    ];
    let mut texts: Vec<(&str, String, &str)> = rows
        .iter()
        .map(|(what, values, held)| (*what, said(build(&profile, values, b"x")), *held))
        .collect();

    // The header is 15 bytes, so this body makes the first length past two bytes.
    texts.push((
        "a body the length field cannot count",
        said(build(&profile, &whole(), &vec![0u8; 65_521])),
        "a body of 65521 bytes makes the length 65536, which does not fit the 2-byte length \
         field `length` (largest 65535)",
    ));
    texts.push((
        "a frame shorter than the header",
        said(open(&profile, &[0u8; 3])),
        "the frame is 3 bytes and the header alone is 15",
    ));
    texts.push((
        "the value a computed field is expected to carry",
        said(expected(&profile, profile.crc().field, &[], &whole())),
        "/crc: the field `crc` is computed: it has no value to expect",
    ));

    let derived = Profile::parse(DERIVED_FIELD).expect("the derived-field profile is valid");
    texts.push((
        "a derived field stated",
        said(build(
            &derived,
            &Values::new().whole("counter", 1).whole("tag", 5).address(1),
            b"x",
        )),
        "/tag: the field `tag` is derived from `@address`: leave it out",
    ));
    texts.push((
        "a derived field and no address",
        said(build(&derived, &Values::new().whole("counter", 1), b"x")),
        "no `@address` is stated, and the field `tag` is derived from it",
    ));

    // The value one part is expected to carry, read without the rest of its field.
    let (ident, cell_field) = (2, 4);
    let part_rows = [
        (
            "a number for a split field",
            (ident, 0, Values::new().whole("ident", 5)),
            "/ident: the field `ident` is split into parts: supply an object",
        ),
        (
            "a part the field has not",
            (ident, 0, Values::new().parts("ident", &[("zzz", 1)])),
            "/ident/zzz: the field `ident` has no part called `zzz`",
        ),
        (
            "a part twice",
            (
                ident,
                0,
                Values::new().parts("ident", &[("sys", 1), ("sys", 2)]),
            ),
            "/ident/sys: the part `sys` is supplied twice",
        ),
        (
            "a derived part stated",
            (cell_field, 0, Values::new().parts("cell", &[("sender", 5)])),
            "/cell/sender: the part `sender` of `cell` is derived from `@address`: leave it out",
        ),
        (
            "a derived part and no address",
            (cell_field, 2, Values::new()),
            "no `@address` is stated, and the part `sender` of `cell` is derived from it",
        ),
        (
            "the part left out",
            (ident, 1, Values::new().parts("ident", &[("sys", 1)])),
            "/ident: no value for the part `mid` of `ident`",
        ),
        (
            "a value wider than the part",
            (ident, 0, Values::new().parts("ident", &[("sys", 0x1000)])),
            "/ident/sys: 4096 does not fit the 12-bit part `sys` of `ident`",
        ),
    ];
    for (what, (field, part, values), held) in &part_rows {
        texts.push((
            *what,
            said(expected(&profile, *field, &[*part], values)),
            *held,
        ));
    }
    assert_texts(&texts);
}

#[test]
fn an_expectation_is_refused_in_these_words() {
    let profile = left();
    let opened = open(&profile, &frame(&profile, &left_values(ADDR_A), 1, b"x")).expect("opens");
    let rows = [
        (
            "a name that is no field",
            Values::new().whole("nope", 1),
            "/nope: no field is called `nope`",
        ),
        (
            "the CRC stated",
            Values::new().whole("crc", 1),
            "/crc: the crc field `crc` is judged by `crc_ok`: leave it out",
        ),
        (
            "the length stated",
            Values::new().whole("length", 1),
            "/length: the length field `length` is judged by `length_matches_frame`: leave it out",
        ),
        (
            "a field twice",
            Values::new().whole("counter", 1).whole("counter", 1),
            "/counter: the field `counter` is stated twice",
        ),
        (
            "a number for a split field",
            Values::new().whole("ident", 5),
            "/ident: the field `ident` is split into parts: state an object with some of sys, mid",
        ),
        (
            "a value wider than its field",
            Values::new().whole("counter", 256),
            "/counter: 256 does not fit the 1-byte field `counter`",
        ),
        (
            "parts for a plain field",
            Values::new().parts("counter", &[("a", 1)]),
            "/counter: the field `counter` is not split: state a number",
        ),
        (
            "a part the field has not",
            Values::new().parts("ident", &[("zzz", 1)]),
            "/ident/zzz: the field `ident` has no part called `zzz`",
        ),
        (
            "a part twice",
            Values::new().parts("ident", &[("sys", 1), ("sys", 1)]),
            "/ident/sys: the part `sys` is stated twice",
        ),
        (
            "a value wider than its part",
            Values::new().parts("ident", &[("sys", 0x1000)]),
            "/ident/sys: 4096 does not fit the 12-bit part `sys` of `ident`",
        ),
    ];
    let texts: Vec<(&str, String, &str)> = rows
        .iter()
        .map(|(what, expected, held)| (*what, said(expect(&profile, expected, &opened)), *held))
        .collect();
    assert_texts(&texts);
}

#[test]
fn a_receiver_and_a_sender_refuse_in_these_words() {
    let too_long = || BuildError::PayloadTooLong {
        payload_bytes: 70_000,
        length: 70_015,
        field: String::from("length"),
        field_bytes: 2,
        max: 65_535,
    };
    let too_long_text = "a body of 70000 bytes makes the length 70015, which does not fit the \
                         2-byte length field `length` (largest 65535)";
    let stated = || SendError::CounterStated {
        field: String::from("counter"),
    };
    let width = CounterWidthError {
        counter: 256,
        counter_bytes: 1,
    };
    let frame_size = |min_bytes, max_bytes| BuildError::FrameSize {
        frame_bytes: 30,
        min_bytes,
        max_bytes,
    };
    let texts = [
        (
            "a counter wider than the judge's",
            shown(width),
            String::from("the counter 256 does not fit the judge's 1-byte counter"),
        ),
        (
            "a receiver's expected values",
            shown(NewError::Expected(BuildError::Values(DocError::invalid(
                "/ident", "why",
            )))),
            String::from("expected: /ident: why"),
        ),
        (
            "a receiver's gap",
            shown(NewError::MaxGap {
                given: 13,
                limit: 12,
            }),
            String::from("max_gap is 1 to 12 under this profile, this one is 13"),
        ),
        (
            "a receiver's slots",
            shown(NewError::TooManySlots { slots: 9, limit: 8 }),
            String::from("9 sender slots asked for, and the build allows at most 8"),
        ),
        (
            "a receiver's stream",
            shown(ReceiveError::NoSuchStream {
                stream: 2,
                streams: 1,
            }),
            String::from("stream 2 is not one of the receiver's 1 streams"),
        ),
        (
            "a receiver's counter",
            shown(ReceiveError::Counter(width)),
            String::from("the counter 256 does not fit the judge's 1-byte counter"),
        ),
        (
            "a sender's build",
            shown(SendError::Build(too_long())),
            String::from(too_long_text),
        ),
        (
            "a sender's counter stated",
            shown(stated()),
            String::from(
                "/counter: the sender keeps the counter field `counter`, so the values must not \
                 state it",
            ),
        ),
        (
            "a sender's counter value",
            shown(SendError::CounterDoesNotFit {
                value: 300,
                max: 255,
            }),
            String::from("the counter value 300 does not fit the counter field (largest 255)"),
        ),
        (
            "a sender's stream",
            shown(SendError::NoSuchStream {
                stream: 2,
                streams: 1,
            }),
            String::from("stream 2 is not one of the sender's 1 streams"),
        ),
        (
            "a sender's buffer",
            shown(SendError::Capacity { need: 20, have: 19 }),
            String::from("the frame is 20 bytes and the buffer it is written into holds 19"),
        ),
        (
            "a sender's last value",
            shown(SendError::Spent {
                stream: 0,
                max: 255,
            }),
            String::from(
                "stream 0 has sent its largest counter value, 255, and this sender does not wrap: \
                 no frame is built",
            ),
        ),
        (
            "a sender's cell part the profile does not name",
            shown(SendError::NoCellPart { part: "kind" }),
            String::from(
                "the profile's message cell names no kind part, so a frame cannot state one",
            ),
        ),
        (
            "a sender's cell part that is derived",
            shown(SendError::CellPartDerived { part: "sender" }),
            String::from(
                "the sender part of the message cell is derived from the node's address, so a \
                 frame cannot state it",
            ),
        ),
        (
            "a sender's cell value",
            shown(SendError::CellValueDoesNotFit {
                part: "kind",
                value: 9,
                max: 3,
            }),
            String::from("the kind value 9 does not fit its part of the message cell (largest 3)"),
        ),
        (
            "a body shorter than what the header follows",
            shown(BuildError::PayloadShorterThanOffset {
                payload_bytes: 1,
                header_offset: 2,
            }),
            String::from(
                "a body of 1 bytes is shorter than the 2 bytes the profile places before the header",
            ),
        ),
        (
            "a frame outside both bounds",
            shown(frame_size(Some(40), Some(50))),
            String::from("a frame of 30 bytes is outside the profile's frame of 40 to 50 bytes"),
        ),
        (
            "a frame under the least",
            shown(frame_size(Some(40), None)),
            String::from("a frame of 30 bytes is outside the profile's frame of at least 40 bytes"),
        ),
        (
            "a frame over the most",
            shown(frame_size(None, Some(20))),
            String::from("a frame of 30 bytes is outside the profile's frame of at most 20 bytes"),
        ),
        (
            "a frame outside bounds the profile does not state",
            shown(frame_size(None, None)),
            String::from("a frame of 30 bytes is outside the profile's frame"),
        ),
        (
            "a frame that ends before its header does",
            shown(OpenError::ShortOfHeaderEnd {
                have: 5,
                header_offset: 2,
                need: 17,
            }),
            String::from(
                "the frame is 5 bytes and its header, after 2 bytes of the body, ends at byte 17",
            ),
        ),
        (
            "a sender not made for its values",
            shown(Unmade(&SendError::Build(too_long()))),
            format!("values: {too_long_text}"),
        ),
        (
            "a sender not made for a stated counter",
            shown(Unmade(&stated())),
            String::from(
                "values: /counter: the sender keeps the counter field `counter`, so the values \
                 must not state it",
            ),
        ),
        (
            "a sender not made for no stream",
            shown(Unmade(&SendError::NoStreams)),
            String::from("a sender keeps at least one stream"),
        ),
    ];
    let texts: Vec<(&str, String, &str)> = texts
        .iter()
        .map(|(what, said, held)| (*what, said.clone(), held.as_str()))
        .collect();
    assert_texts(&texts);
}

/// A field or a part the profile does not have reads as 0 from an opened frame and is refused
/// as a value to expect, and a frame opened under another profile is refused as what an
/// expectation is compared with. Turned red by `OpenedView::raw`, `value` or `part`,
/// `Values::expected` or `expect` reading a place the profile does not name.
#[test]
fn a_place_the_profile_does_not_have_reads_as_nothing_and_is_refused_as_a_value() {
    let p = left();
    let values = left_values(ADDR_A);
    let bytes = frame(&p, &values, 3, b"body");
    let view = open_view(&p, &bytes).expect("the frame opens");
    let past = p.fields().len();
    let ident = p
        .field_index("ident")
        .expect("the left profile has an identifier");
    assert_eq!(view.counter(&p), 3);
    assert_eq!(view.part(&p, ident, 1), 0x0BEEF);
    assert_eq!(view.raw(&p, past), 0);
    assert_eq!(view.value(&p, past), 0);
    assert_eq!(view.part(&p, past, 0), 0);
    assert_eq!(view.part(&p, ident, 2), 0, "the identifier has two parts");

    let refused = |result: Result<u64, BuildError>| match result {
        Err(BuildError::Values(DocError::Invalid { path, reason })) => (path, reason),
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert_eq!(
        refused(expected(&p, past, &[], &values)),
        (String::new(), format!("the profile has no field {past}"))
    );
    assert_eq!(
        refused(expected(&p, past, &[0], &values)),
        (String::new(), format!("the profile has no field {past}"))
    );
    assert_eq!(
        refused(expected(&p, ident, &[2], &values)),
        ("/ident".into(), "the field `ident` has no part 2".into())
    );

    // The right profile's third field is its length, which has no parts: the left one's
    // identifier, third too, finds none there.
    let r = right();
    let other = open(&r, &frame(&r, &right_values(ADDR_A), 1, b"x")).expect("it opens");
    let asked = Values::new().parts("ident", &[("sys", 0x5A1)]);
    match expect(&p, &asked, &other) {
        Err(DocError::Invalid { path, reason }) => {
            assert_eq!(path, "/ident/sys");
            assert!(reason.contains("another profile"), "{reason}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    let own = open(&p, &bytes).expect("it opens");
    let found = expect(&p, &asked, &own).expect("the own frame is compared");
    assert_eq!((found.checked, found.differences.len()), (1, 0));
}

/// Every rule a sender, a splitter or a receiver refuses by has a sentence of its own, and one
/// that wraps another's refusal tells that one's. Turned red by two rules told alike.
#[test]
fn each_rule_that_refuses_has_a_sentence_of_its_own() {
    use crate::message_catalog::HandleError;
    use crate::segment_sender::Refusal;
    use crate::transfer_sender::SendRefused;

    let doc = || DocError::Invalid {
        path: String::new(),
        reason: String::new(),
    };
    let (name, part) = (String::new, "kind");
    let sent = [
        SendError::Build(BuildError::Values(doc())),
        SendError::Build(BuildError::PayloadTooLong {
            payload_bytes: 2,
            length: 2,
            field: name(),
            field_bytes: 1,
            max: 1,
        }),
        SendError::Build(BuildError::PayloadShorterThanOffset {
            payload_bytes: 1,
            header_offset: 2,
        }),
        SendError::Build(BuildError::FrameSize {
            frame_bytes: 1,
            min_bytes: None,
            max_bytes: None,
        }),
        SendError::CounterStated { field: name() },
        SendError::CounterDoesNotFit { value: 2, max: 1 },
        SendError::NoStreams,
        SendError::NoSuchStream {
            stream: 1,
            streams: 1,
        },
        SendError::Capacity { need: 2, have: 1 },
        SendError::Spent { stream: 0, max: 1 },
        SendError::NoCellPart { part },
        SendError::CellPartDerived { part },
        SendError::CellValueDoesNotFit {
            part,
            value: 2,
            max: 1,
        },
    ]
    .map(|why| why.sentence());
    let split = [
        SendRefused::Segment(Refusal::Profile(doc())),
        SendRefused::Segment(Refusal::Values(doc())),
        SendRefused::Segment(Refusal::EmptyMessage),
        SendRefused::Segment(Refusal::PastTotalMax { len: 2, max: 1 }),
        SendRefused::Segment(Refusal::ZeroChunk),
        SendRefused::Segment(Refusal::ChunkNotSegment {
            chunk: 2,
            segment: 1,
        }),
        SendRefused::Segment(Refusal::AreaShort { need: 2, have: 1 }),
        SendRefused::Segment(Refusal::DoesNotFit {
            field: name(),
            value: 2,
            max: 1,
        }),
        SendRefused::Segment(Refusal::Spent {
            field: name(),
            max: 1,
        }),
        SendRefused::CountersShort { need: 2, left: 1 },
        SendRefused::AreaShort { need: 2, have: 1 },
    ]
    .map(|why| why.sentence());
    let made = [
        HandleError::NoSuchMessage,
        HandleError::NoSuchNode,
        HandleError::NotPublisher,
        HandleError::NotSubscriber,
        HandleError::Unprotected,
        HandleError::NotSupervised,
        HandleError::Document(doc()),
        HandleError::Sender(SendError::NoStreams),
        HandleError::Receiver(NewError::Expected(BuildError::Values(doc()))),
        HandleError::Receiver(NewError::NoStreams),
        HandleError::Receiver(NewError::MaxGap { given: 2, limit: 1 }),
        HandleError::Receiver(NewError::NoSenderInCell),
        HandleError::Receiver(NewError::TooManySlots { slots: 2, limit: 1 }),
        HandleError::Receiver(NewError::BadBoundList),
        HandleError::Receiver(NewError::GapOfUnjudgedCounter { given: 1 }),
    ]
    .map(|why| why.sentence());
    for told in [&sent[..], &split[..], &made[..]] {
        for (at, one) in told.iter().enumerate() {
            assert!(!one.is_empty(), "rule {at}");
            assert!(!told[..at].contains(one), "told twice: {one:?}");
        }
    }
    assert_eq!(made[7], sent[6], "a wrapped refusal is told as itself");
}
