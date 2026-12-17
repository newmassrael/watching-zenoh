// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Model tests of the rules a profile or a caller turns on, each off by default: a message cell a
//! frame states for itself on its stream's one counter, a counter baseline a stream starts from,
//! a counter read and not judged, a cycle with no frame, header fields judged against expected
//! values and the parts of them one frame is expected to carry, bounds on a frame's size, and a
//! header placed after an offset into the body, on a synthetic profile.
//!
//! The profile's widths, orders, masks and names are made up, deliberately unlike any deployed
//! one; its CRC is the published CRC-16 with the CCITT polynomial and an all-ones start.

use alloc::string::String;
use alloc::vec::Vec;

use crate::e2e_crc::Digest;
use crate::e2e_frame::{body, build, expect, open, BuildError, OpenError, Values};
use crate::e2e_judge::{CounterWidthError, Judge};
use crate::e2e_profile::{DocError, FrameSpec, Profile};
#[cfg(feature = "e2e-cell-expect")]
use crate::e2e_receiver::{CellRefused, FAILED_IDENT, FAILED_LENGTH};
use crate::e2e_receiver::{
    Keying, NewError, ReceiveError, Receiver, Status, FAILED_CRC, FAILED_FIELD, FAILED_SHORT,
    FAILED_SIZE,
};
use crate::e2e_stream_sender::{CellValues, SendError, SenderOptions, StreamSender};

/// A split tag XORed with a constant, a 16-bit CRC second on the wire, a message cell whose three
/// parts the caller gives and which the CRC feeds before the counter, a two-byte counter and a
/// length that counts the whole frame.
const OPT: &str = r#"{
  "name": "syn-opt",
  "fields": [
    {"name": "tag", "bytes": 3, "xor": "0x5A5A5A"},
    {"name": "crc", "bytes": 2},
    {"name": "cell", "bytes": 4,
     "split": [{"name": "who", "lsb": 0, "width": 20},
               {"name": "what", "lsb": 24, "width": 3},
               {"name": "how", "lsb": 28, "width": 2}]},
    {"name": "seq", "bytes": 2},
    {"name": "size", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 16, "poly": "0x1021", "init": "0xFFFF",
          "refin": false, "refout": false, "xorout": "0x0000",
          "cover": ["size", "cell", "@payload", "seq", "tag"]},
  "length": {"field": "size", "counts": "frame"},
  "counter": {"field": "seq", "max_gap": 3, "timeout_ms": 50},
  "judge": {"ident": "tag", "length": true},
  "cell": {"field": "cell", "kind": "what", "result": "how", "sender": "who"}
}"#;

/// The tag every frame of the tests carries.
const TAG: u64 = 0x0C_0FFE;

fn opt() -> Profile {
    Profile::parse(OPT).expect("the optional-rules profile is valid")
}

fn swap(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "the profile has `{from}`");
    text.replacen(from, to, 1)
}

/// The values of a frame whose cell names `who`, of kind `what` and result `how`.
fn cell_values(who: u64, what: u64, how: u64) -> Values {
    Values::new()
        .whole("tag", TAG)
        .parts("cell", &[("who", who), ("what", what), ("how", how)])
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

/// The reference frame of `values` with `counter` around `payload`.
fn reference(profile: &Profile, values: &Values, counter: u64, payload: &[u8]) -> Vec<u8> {
    build(profile, &values.clone().whole("seq", counter), payload)
        .expect("the reference frame builds")
        .bytes
}

// ---------------------------------------------------------------- a cell stated per frame

/// One stream's counter carries the frames of every cell a frame states: the answer to a second
/// peer takes the next value of the message's counter, not the first value of a counter of its
/// own, and each frame is the reference build of the cell it states. Turned red by a stated cell
/// that does not take the stream's next value, by a stated part not written, or by a kept frame
/// served to a frame that states another cell.
#[test]
fn one_stream_counter_carries_frames_that_each_state_their_cell() {
    let p = opt();
    let made = cell_values(0x0_1111, 1, 0);
    let options = SenderOptions {
        crc_cache: true,
        ..SenderOptions::default()
    };
    let mut tx = StreamSender::new(p.clone(), made.clone(), options).expect("made");
    let to_a = CellValues {
        sender: Some(0x0_AAAA),
        ..CellValues::default()
    };
    let to_b = CellValues {
        sender: Some(0x0_BBBB),
        result: Some(2),
        ..CellValues::default()
    };
    let a = tx.protect_cell(0, &to_a, b"answer").expect("sent");
    let b = tx.protect_cell(0, &to_b, b"answer").expect("sent");
    assert_eq!((a.counter, b.counter), (0, 1), "one counter for both peers");
    assert_eq!(
        a.bytes,
        reference(&p, &cell_values(0x0_AAAA, 1, 0), 0, b"answer")
    );
    assert_eq!(
        b.bytes,
        reference(&p, &cell_values(0x0_BBBB, 1, 2), 1, b"answer")
    );
    assert!(!b.from_cache, "another cell is not the kept frame's");
    // The same cell and payload again is served from the kept frame, and is still the reference.
    let again = tx.protect_cell(0, &to_b, b"answer").expect("sent");
    assert!(again.from_cache);
    assert_eq!(
        again.bytes,
        reference(&p, &cell_values(0x0_BBBB, 1, 2), 2, b"answer")
    );
    // A frame that states no part carries the made values, whatever the frame before it stated.
    let plain = tx.protect(0, b"answer").expect("sent");
    assert_eq!((plain.counter, plain.from_cache), (3, false));
    assert_eq!(plain.bytes, reference(&p, &made, 3, b"answer"));
    // Every part at once, written into the caller's buffer.
    let all = CellValues {
        kind: Some(7),
        result: Some(3),
        sender: Some(0xF_FFFF),
    };
    let mut out = [0u8; 64];
    let written = tx
        .protect_cell_into(0, &all, b"", &mut out)
        .expect("written");
    assert_eq!(written.counter, 4);
    assert_eq!(
        &out[..written.len],
        reference(&p, &cell_values(0xF_FFFF, 7, 3), 4, b"").as_slice()
    );
}

/// A part a frame cannot state is refused by name, before anything is written, and the stream's
/// counter is where it was. Turned red by a stated value written over a part the profile derives,
/// truncated to its part, or taken for a part the cell does not name.
#[test]
fn a_cell_part_a_frame_cannot_state_is_refused_and_consumes_nothing() {
    let p = opt();
    let mut tx =
        StreamSender::new(p.clone(), cell_values(1, 1, 0), SenderOptions::default()).expect("made");
    let kind = |value| CellValues {
        kind: Some(value),
        ..CellValues::default()
    };
    assert_eq!(
        tx.protect_cell(0, &kind(8), b"x"),
        Err(SendError::CellValueDoesNotFit {
            part: "kind",
            value: 8,
            max: 7
        })
    );
    assert_eq!(tx.next(0), Ok(Some(0)), "a refusal consumes nothing");
    assert_eq!(tx.protect_cell(0, &kind(7), b"x").map(|f| f.counter), Ok(0));

    // A sender identity the profile derives from the node's address is the node's.
    let derived = Profile::parse(&swap(
        OPT,
        r#"{"name": "who", "lsb": 0, "width": 20}"#,
        r#"{"name": "who", "lsb": 0, "width": 20, "derive": {"from": "address", "mask": "0xFFFFF"}}"#,
    ))
    .expect("valid");
    let values = Values::new()
        .whole("tag", TAG)
        .parts("cell", &[("what", 1), ("how", 0)])
        .address(0x1234);
    let mut tx = StreamSender::new(derived, values, SenderOptions::default()).expect("made");
    let sender = CellValues {
        sender: Some(5),
        ..CellValues::default()
    };
    assert_eq!(
        tx.protect_cell(0, &sender, b"x"),
        Err(SendError::CellPartDerived { part: "sender" })
    );
    assert_eq!(tx.next(0), Ok(Some(0)));

    // A cell that names no result, and a profile that names no cell.
    let result = CellValues {
        result: Some(1),
        ..CellValues::default()
    };
    let no_result = Profile::parse(&swap(OPT, r#", "result": "how""#, "")).expect("valid");
    let mut tx =
        StreamSender::new(no_result, cell_values(1, 1, 0), SenderOptions::default()).expect("made");
    assert_eq!(
        tx.protect_cell(0, &result, b"x"),
        Err(SendError::NoCellPart { part: "result" })
    );
    let no_cell = Profile::parse(&swap(
        OPT,
        r#""cell": {"field": "cell", "kind": "what", "result": "how", "sender": "who"}"#,
        "",
    ))
    .expect("valid");
    let mut tx =
        StreamSender::new(no_cell, cell_values(1, 1, 0), SenderOptions::default()).expect("made");
    assert_eq!(
        tx.protect_cell(0, &kind(1), b"x"),
        Err(SendError::NoCellPart { part: "kind" })
    );
    assert_eq!(tx.next(0), Ok(Some(0)));
    assert_eq!(
        tx.protect_cell(0, &CellValues::default(), b"x")
            .map(|f| f.counter),
        Ok(0),
        "a frame that states nothing needs no cell"
    );
}

// ---------------------------------------------------------------- a counter baseline

/// The profile with a counter baseline of `baseline` (text, as the document states it).
fn with_baseline(baseline: &str) -> String {
    swap(
        OPT,
        r#""timeout_ms": 50}"#,
        &alloc::format!(r#""timeout_ms": 50, "baseline": {baseline}}}"#),
    )
}

fn indexed(profile: Profile, streams: usize) -> Receiver {
    let expected = Values::new().whole("tag", TAG);
    Receiver::new(profile, &expected, Keying::Indexed { streams }, None, 8).expect("made")
}

/// A frame of the cell `(who, 1, 0)` with `counter`.
fn frame_of(profile: &Profile, who: u64, counter: u64) -> Vec<u8> {
    reference(profile, &cell_values(who, 1, 0), counter, b"data")
}

/// A profile's counter baseline is held by every stream before its first frame, so the first
/// frame is judged as a step from it and is never `First`. Turned red by a baseline the reader
/// drops, by a receiver or a judge that does not preset it, or by a first frame judged as the
/// baseline whatever the preset.
#[test]
fn a_profile_s_counter_baseline_judges_each_stream_s_first_frame_as_a_step() {
    let p = Profile::parse(&with_baseline(r#""0xFFFF""#)).expect("valid");
    assert_eq!(p.counter().baseline, Some(0xFFFF));
    assert_eq!(Judge::for_profile(&p).baseline(), Some(0xFFFF));
    let mut rx = indexed(p.clone(), 3);
    let v = rx.receive(0, &frame_of(&p, 1, 0), 0).expect("judged");
    assert_eq!(
        (v.status, v.step),
        (Status::Ok, Some(1)),
        "0 is one step on"
    );
    let v = rx.receive(1, &frame_of(&p, 1, 5), 0).expect("judged");
    assert_eq!((v.status, v.step), (Status::OutOfRange, Some(6)));
    let v = rx.receive(2, &frame_of(&p, 1, 0xFFFF), 0).expect("judged");
    assert_eq!(v.status, Status::Repeated);
    // The next frame of a stream steps from the frame, as always.
    let v = rx.receive(0, &frame_of(&p, 1, 1), 10).expect("judged");
    assert_eq!((v.status, v.step), (Status::Ok, Some(1)));

    // Without the key the first frame is the baseline, unjudged.
    let plain = opt();
    assert_eq!(plain.counter().baseline, None);
    let mut rx = indexed(plain.clone(), 1);
    let v = rx.receive(0, &frame_of(&plain, 1, 5), 0).expect("judged");
    assert_eq!((v.status, v.step), (Status::First, None));

    // Under sender keying every slot starts from it.
    let mut rx = Receiver::new(
        p.clone(),
        &Values::new().whole("tag", TAG),
        Keying::Senders {
            slots: 2,
            bound: None,
        },
        None,
        8,
    )
    .expect("made");
    for who in [7, 8] {
        let v = rx.receive(0, &frame_of(&p, who, 0), 0).expect("judged");
        assert_eq!((v.status, v.sender), (Status::Ok, Some(who)));
    }

    // A baseline the two-byte counter cannot hold is refused at its place.
    assert_refused(
        &with_baseline(r#""0x10000""#),
        "/counter/baseline",
        "baseline is 0 to 65535",
    );
    assert_eq!(
        Profile::parse(&with_baseline("0"))
            .expect("valid")
            .counter()
            .baseline,
        Some(0)
    );
}

/// A counter preset on one stream is that stream's alone, replaces what it held, and a preset the
/// receiver cannot apply changes nothing. Turned red by a preset that reaches another stream,
/// one that is truncated to the counter's width, or a refused one that moves the baseline.
#[test]
fn a_preset_counter_is_one_stream_s_and_refused_outside_its_streams_and_width() {
    let p = opt();
    let mut rx = indexed(p.clone(), 2);
    assert_eq!(rx.preset_counter(1, 9), Ok(()));
    let v = rx.receive(0, &frame_of(&p, 1, 10), 0).expect("judged");
    assert_eq!(v.status, Status::First, "stream 0 was not preset");
    let v = rx.receive(1, &frame_of(&p, 1, 10), 0).expect("judged");
    assert_eq!((v.status, v.step), (Status::Ok, Some(1)));

    assert_eq!(
        rx.preset_counter(2, 0),
        Err(ReceiveError::NoSuchStream {
            stream: 2,
            streams: 2
        })
    );
    assert_eq!(
        rx.preset_counter(0, 0x1_000A),
        Err(ReceiveError::Counter(CounterWidthError {
            counter: 0x1_000A,
            counter_bytes: 2
        }))
    );
    let v = rx.receive(0, &frame_of(&p, 1, 11), 1).expect("judged");
    assert_eq!((v.status, v.step), (Status::Ok, Some(1)), "nothing moved");

    // A stream with a history takes the preset in place of its baseline.
    assert_eq!(rx.preset_counter(1, 20), Ok(()));
    let v = rx.receive(1, &frame_of(&p, 1, 21), 2).expect("judged");
    assert_eq!((v.status, v.step), (Status::Ok, Some(1)));

    // Under sender keying the stream is a slot, whichever sender takes it.
    let mut rx = Receiver::new(
        p.clone(),
        &Values::new().whole("tag", TAG),
        Keying::Senders {
            slots: 2,
            bound: None,
        },
        None,
        8,
    )
    .expect("made");
    assert_eq!(rx.preset_counter(1, 0xFFFF), Ok(()));
    let v = rx.receive(0, &frame_of(&p, 7, 0), 0).expect("judged");
    assert_eq!((v.status, v.stream), (Status::First, Some(0)));
    let v = rx.receive(0, &frame_of(&p, 8, 0), 0).expect("judged");
    assert_eq!((v.status, v.stream, v.step), (Status::Ok, Some(1), Some(1)));
    assert_eq!(
        rx.preset_counter(2, 0),
        Err(ReceiveError::NoSuchStream {
            stream: 2,
            streams: 2
        })
    );
}

// ---------------------------------------------------------------- a counter that is not judged

/// The counter of the optional-rules profile as it states it.
const JUDGED_COUNTER: &str = r#""counter": {"field": "seq", "max_gap": 3, "timeout_ms": 50}"#;

/// The optional-rules profile with its counter stated as `counter`.
fn with_counter(counter: &str) -> String {
    swap(OPT, JUDGED_COUNTER, counter)
}

/// A counter the profile does not judge is read, reported with its step and kept as the
/// stream's last counter, and every intact frame is fine: the first, the same frame again, a
/// step above any gap, a step back, and a frame after any silence. Integrity is judged as ever.
/// Turned red by a receiver that judges the step of such a counter, reports its first frame as
/// the baseline, does not keep the counter it received last, or times its silence out.
#[test]
fn a_counter_that_is_not_judged_is_reported_and_kept_and_never_an_error() {
    let p = Profile::parse(&with_counter(
        r#""counter": {"field": "seq", "judge": false}"#,
    ))
    .expect("valid");
    assert!(!p.counter().judged);
    assert!(opt().counter().judged, "a counter is judged by default");
    let mut rx = indexed(p.clone(), 1);
    let v = rx.receive(0, &frame_of(&p, 1, 7), 0).expect("judged");
    assert_eq!(
        (v.status, v.counter, v.step),
        (Status::Ok, Some(7), None),
        "the first frame is fine, with no step to report"
    );
    let v = rx.receive(0, &frame_of(&p, 1, 7), 10).expect("judged");
    assert_eq!(
        (v.status, v.counter, v.step),
        (Status::Ok, Some(7), Some(0)),
        "the same frame twice"
    );
    let v = rx.receive(0, &frame_of(&p, 1, 107), 20).expect("judged");
    assert_eq!(
        (v.status, v.step),
        (Status::Ok, Some(100)),
        "a step above any gap"
    );
    let v = rx.receive(0, &frame_of(&p, 1, 8), 30).expect("judged");
    assert_eq!(
        (v.status, v.step),
        (Status::Ok, Some(0x1_0000 - 99)),
        "a step back"
    );
    let v = rx
        .receive(0, &frame_of(&p, 1, 9), 3_600_000)
        .expect("judged");
    assert_eq!(
        (v.status, v.step, v.timeout),
        (Status::Ok, Some(1), false),
        "the stream kept 8, and no silence is a timeout"
    );
    let mut bad = frame_of(&p, 1, 50);
    let last = bad.len() - 1;
    bad[last] ^= 1;
    let v = rx.receive(0, &bad, 3_600_001).expect("judged");
    assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_CRC));
    let v = rx
        .receive(0, &frame_of(&p, 1, 10), 3_600_002)
        .expect("judged");
    assert_eq!(
        (v.status, v.step),
        (Status::Ok, Some(1)),
        "the failure moved nothing"
    );

    // Joined counter errors change nothing of a counter nobody judges.
    let joined = Profile::parse(&swap(
        &with_counter(r#""counter": {"field": "seq", "judge": false}"#),
        r#""judge": {"ident": "tag", "length": true}"#,
        r#""judge": {"ident": "tag", "length": true, "counter_errors": "joined"}"#,
    ))
    .expect("valid");
    let mut rx = indexed(joined.clone(), 1);
    for at in 0..2 {
        let v = rx.receive(0, &frame_of(&joined, 1, 7), at).expect("judged");
        assert_eq!(v.status, Status::Ok);
    }

    // `judge` true is the counter of a profile that leaves it out.
    let stated = Profile::parse(&with_counter(
        r#""counter": {"field": "seq", "judge": true, "max_gap": 3, "timeout_ms": 50}"#,
    ))
    .expect("valid");
    assert_eq!(stated.counter(), opt().counter());
}

/// A counter that is not judged takes none of the rules of a judged one: each is refused at its
/// place, as is a `judge` that is not a boolean, and a receiver given a `max_gap` of its own for
/// such a counter is not made. A judged counter still needs its gap and its timeout. Turned red by
/// a rule read and ignored beside a counter nobody judges.
#[test]
fn a_counter_that_is_not_judged_takes_no_rule_of_a_judged_one() {
    for (key, stated) in [
        ("max_gap", r#""max_gap": 3"#),
        ("timeout_ms", r#""timeout_ms": 0"#),
        ("max_gap_ceiling", r#""max_gap_ceiling": 9"#),
        ("baseline", r#""baseline": 0"#),
    ] {
        let text = with_counter(&alloc::format!(
            r#""counter": {{"field": "seq", "judge": false, {stated}}}"#
        ));
        assert_refused(
            &text,
            &alloc::format!("/counter/{key}"),
            &alloc::format!("unknown key `{key}` (allowed here: field, judge)"),
        );
    }
    assert_refused(
        &with_counter(r#""counter": {"field": "seq", "judge": "no"}"#),
        "/counter/judge",
        "expected true or false",
    );
    assert_refused(
        &with_counter(r#""counter": {"field": "seq", "judge": true}"#),
        "/counter",
        "the key `max_gap` is required",
    );

    let p = Profile::parse(&with_counter(
        r#""counter": {"field": "seq", "judge": false}"#,
    ))
    .expect("valid");
    let expected = Values::new().whole("tag", TAG);
    let refused = Receiver::new(
        p.clone(),
        &expected,
        Keying::Indexed { streams: 1 },
        Some(3),
        8,
    );
    assert_eq!(
        refused.err(),
        Some(NewError::GapOfUnjudgedCounter { given: 3 })
    );
    assert!(Receiver::new(p, &expected, Keying::Indexed { streams: 1 }, None, 8).is_ok());
}

// ---------------------------------------------------------------- parts expected of one frame

/// The profile whose `judge.expect` lists the cell's kind and result.
#[cfg(feature = "e2e-cell-expect")]
fn kind_and_result_judged() -> Profile {
    Profile::parse(&judged_by(
        r#""judge": {"ident": "tag", "length": true, "expect": [{"field": "cell", "parts": ["what", "how"]}]}"#,
    ))
    .expect("valid")
}

/// A part of the message cell expected of one frame takes the place of the receiver's expected
/// value for that frame alone, and only in its own bits: the other listed part, the identifier and
/// the length are judged as the receiver was made, and the next frame judged without it is judged
/// by the made values again. Turned red by a stated part that is not read, that replaces more
/// than its bits, that outlives its frame, or that lifts the identifier or the length.
#[cfg(feature = "e2e-cell-expect")]
#[test]
fn a_part_expected_of_one_frame_replaces_the_receiver_s_for_that_frame_alone() {
    let p = kind_and_result_judged();
    let made = Values::new()
        .whole("tag", TAG)
        .parts("cell", &[("what", 1), ("how", 0)]);
    let mut rx =
        Receiver::new(p.clone(), &made, Keying::Indexed { streams: 1 }, None, 8).expect("made");
    let at = |who, what, how, counter| reference(&p, &cell_values(who, what, how), counter, b"x");
    let answer_of_result_3 = CellValues {
        result: Some(3),
        ..CellValues::default()
    };

    let v = rx.receive(0, &at(5, 1, 3, 0), 0).expect("judged");
    assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_FIELD));
    let v = rx
        .receive_expecting(0, &answer_of_result_3, &at(5, 1, 3, 0), 1)
        .expect("judged");
    assert_eq!((v.status, v.failed, v.result), (Status::First, 0, Some(3)));
    let v = rx.receive(0, &at(5, 1, 3, 1), 2).expect("judged");
    assert_eq!(
        (v.status, v.failed),
        (Status::Integrity, FAILED_FIELD),
        "for that frame alone"
    );
    let v = rx.receive(0, &at(5, 1, 0, 1), 3).expect("judged");
    assert_eq!((v.status, v.step), (Status::Ok, Some(1)));

    // The kind is still the made one, and the made result is no longer the one expected.
    let v = rx
        .receive_expecting(0, &answer_of_result_3, &at(5, 2, 3, 2), 4)
        .expect("judged");
    assert_eq!(v.failed, FAILED_FIELD);
    let v = rx
        .receive_expecting(0, &answer_of_result_3, &at(5, 1, 0, 2), 5)
        .expect("judged");
    assert_eq!(v.failed, FAILED_FIELD);
    // The identifier and the length are judged as the receiver was made.
    let other_tag = reference(
        &p,
        &Values::new()
            .whole("tag", TAG ^ 1)
            .parts("cell", &[("who", 5), ("what", 1), ("how", 3)]),
        2,
        b"x",
    );
    let v = rx
        .receive_expecting(0, &answer_of_result_3, &other_tag, 6)
        .expect("judged");
    assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_IDENT));
    let mut longer = at(5, 1, 3, 2);
    longer.push(0);
    let v = rx
        .receive_expecting(0, &answer_of_result_3, &longer, 7)
        .expect("judged");
    assert_ne!(v.failed & FAILED_LENGTH, 0, "{v:?}");
    // None of them moved the stream: the next intact frame is one step on.
    let v = rx
        .receive_expecting(0, &answer_of_result_3, &at(5, 1, 3, 2), 8)
        .expect("judged");
    assert_eq!((v.status, v.step), (Status::Ok, Some(1)));

    // A whole cell listed takes any part stated, in its bits alone; the tag stays judged.
    let whole = Profile::parse(&judged_by(
        r#""judge": {"length": true, "expect": [{"field": "tag"}, {"field": "cell"}]}"#,
    ))
    .expect("valid");
    let made = cell_values(5, 1, 0);
    let mut rx = Receiver::new(
        whole.clone(),
        &made,
        Keying::Indexed { streams: 1 },
        None,
        8,
    )
    .expect("made");
    let to_peer_6 = CellValues {
        sender: Some(6),
        ..CellValues::default()
    };
    let six = reference(&whole, &cell_values(6, 1, 0), 0, b"x");
    assert_eq!(rx.receive(0, &six, 0).expect("judged").failed, FAILED_FIELD);
    let v = rx
        .receive_expecting(0, &to_peer_6, &six, 1)
        .expect("judged");
    assert_eq!((v.status, v.failed, v.sender), (Status::First, 0, Some(6)));
    let five = reference(&whole, &made, 1, b"x");
    let v = rx
        .receive_expecting(0, &to_peer_6, &five, 2)
        .expect("judged");
    assert_eq!(v.failed, FAILED_FIELD);
    let six_other_tag = reference(
        &whole,
        &Values::new()
            .whole("tag", TAG ^ 1)
            .parts("cell", &[("who", 6), ("what", 1), ("how", 0)]),
        1,
        b"x",
    );
    let v = rx
        .receive_expecting(0, &to_peer_6, &six_other_tag, 3)
        .expect("judged");
    assert_eq!(v.failed, FAILED_FIELD, "the tag is judged as made");
}

/// A part expected of one frame that the receiver cannot judge is refused before anything moves:
/// one no listed field judges, a value above what its part holds, one the profile's cell does not
/// name, and one derived from the node's address, as is a stream the receiver does not have.
/// Turned red by a stated part read and ignored, or a refusal that moves the stream.
#[cfg(feature = "e2e-cell-expect")]
#[test]
fn a_part_expected_of_one_frame_the_receiver_cannot_judge_is_refused() {
    let p = kind_and_result_judged();
    let made = Values::new()
        .whole("tag", TAG)
        .parts("cell", &[("what", 1), ("how", 0)]);
    let mut rx =
        Receiver::new(p.clone(), &made, Keying::Indexed { streams: 2 }, None, 8).expect("made");
    let frame = |counter| reference(&p, &cell_values(5, 1, 0), counter, b"x");
    assert_eq!(
        rx.receive(0, &frame(0), 0).expect("judged").status,
        Status::First
    );
    let refusals = [
        (
            CellValues {
                sender: Some(5),
                ..CellValues::default()
            },
            CellRefused::NotJudged { part: "sender" },
        ),
        (
            CellValues {
                result: Some(4),
                ..CellValues::default()
            },
            CellRefused::DoesNotFit {
                part: "result",
                value: 4,
                max: 3,
            },
        ),
    ];
    for (stated, why) in refusals {
        assert_eq!(
            rx.receive_expecting(0, &stated, &frame(1), 1),
            Err(ReceiveError::Cell(why))
        );
    }
    assert_eq!(
        rx.receive_expecting(2, &CellValues::default(), &frame(1), 1),
        Err(ReceiveError::NoSuchStream {
            stream: 2,
            streams: 2
        })
    );
    let v = rx.receive(0, &frame(1), 2).expect("judged");
    assert_eq!((v.status, v.step), (Status::Ok, Some(1)), "nothing moved");
    let text = alloc::format!("{}", CellRefused::NotJudged { part: "sender" });
    assert!(text.contains("judge.expect"), "{text}");

    // A cell that names no result part.
    let unnamed = Profile::parse(&swap(
        &judged_by(
            r#""judge": {"ident": "tag", "length": true, "expect": [{"field": "cell", "parts": ["what", "how"]}]}"#,
        ),
        r#""cell": {"field": "cell", "kind": "what", "result": "how", "sender": "who"}"#,
        r#""cell": {"field": "cell", "kind": "what", "sender": "who"}"#,
    ))
    .expect("valid");
    let mut rx = Receiver::new(
        unnamed.clone(),
        &made,
        Keying::Indexed { streams: 1 },
        None,
        8,
    )
    .expect("made");
    let result_1 = CellValues {
        result: Some(1),
        ..CellValues::default()
    };
    let one = reference(&unnamed, &cell_values(5, 1, 0), 0, b"x");
    assert_eq!(
        rx.receive_expecting(0, &result_1, &one, 0),
        Err(ReceiveError::Cell(CellRefused::NoPart { part: "result" }))
    );

    // A sender part derived from the address, listed: its expected value is the address's.
    let derived = Profile::parse(&swap(
        &judged_by(r#""judge": {"expect": [{"field": "cell", "parts": ["who"]}]}"#),
        r#"{"name": "who", "lsb": 0, "width": 20}"#,
        r#"{"name": "who", "lsb": 0, "width": 20, "derive": {"from": "address", "mask": "0xFFFFF"}}"#,
    ))
    .expect("valid");
    let of = Values::new()
        .whole("tag", TAG)
        .parts("cell", &[("what", 1), ("how", 0)])
        .address(0x1234);
    let mut rx = Receiver::new(
        derived.clone(),
        &of,
        Keying::Indexed { streams: 1 },
        None,
        8,
    )
    .expect("made");
    let mine = reference(&derived, &of, 0, b"x");
    let peer = CellValues {
        sender: Some(0x1234),
        ..CellValues::default()
    };
    assert_eq!(
        rx.receive_expecting(0, &peer, &mine, 0),
        Err(ReceiveError::Cell(CellRefused::Derived { part: "sender" }))
    );
    assert_eq!(
        rx.receive(0, &mine, 0).expect("judged").status,
        Status::First
    );
}

// ---------------------------------------------------------------- a cycle with no frame

/// A cycle with no frame is no new data, with the stream's timeout judged at that instant, and
/// moves nothing: the next frame is judged from the baseline the last frame left. Turned red by a
/// cycle that reads as an integrity failure, starts or moves the silence clock, or moves the
/// baseline.
#[test]
fn a_cycle_with_no_frame_is_no_new_data_and_moves_nothing() {
    let p = opt();
    let mut rx = indexed(p.clone(), 2);
    let v = rx.no_data(0, 0).expect("judged");
    assert_eq!(
        (v.status, v.failed, v.stream, v.timeout, v.silence_ms),
        (Status::NoNewData, 0, Some(0), false, None),
        "nothing to measure a silence from yet"
    );
    assert_eq!((v.counter, v.step, v.payload_bytes), (None, None, 0));

    let v = rx.receive(0, &frame_of(&p, 1, 7), 0).expect("judged");
    assert_eq!(v.status, Status::First);
    let v = rx.no_data(0, 30).expect("judged");
    assert_eq!(
        (v.status, v.timeout, v.silence_ms),
        (Status::NoNewData, false, Some(30))
    );
    let v = rx.no_data(0, 51).expect("judged");
    assert_eq!(
        (v.status, v.timeout, v.silence_ms),
        (Status::NoNewData, true, Some(51)),
        "51 ms is above the profile's 50"
    );
    // The silence was measured from the frame, not from a cycle with none.
    let v = rx.no_data(0, 52).expect("judged");
    assert_eq!(v.silence_ms, Some(52));
    let v = rx.receive(0, &frame_of(&p, 1, 8), 60).expect("judged");
    assert_eq!(
        (v.status, v.step, v.silence_ms),
        (Status::Ok, Some(1), Some(60))
    );
    // Another stream's cycle is its own.
    assert_eq!(rx.no_data(1, 60).expect("judged").silence_ms, None);

    assert_eq!(
        rx.no_data(2, 0),
        Err(ReceiveError::NoSuchStream {
            stream: 2,
            streams: 2
        })
    );

    // Under sender keying the stream is a slot.
    let rx = Receiver::new(
        p,
        &Values::new().whole("tag", TAG),
        Keying::Senders {
            slots: 2,
            bound: None,
        },
        None,
        8,
    )
    .expect("made");
    assert_eq!(
        rx.no_data(1, 0).map(|v| (v.status, v.stream)),
        Ok((Status::NoNewData, Some(1)))
    );
    assert_eq!(
        rx.no_data(2, 0),
        Err(ReceiveError::NoSuchStream {
            stream: 2,
            streams: 2
        })
    );
}

// ---------------------------------------------------------------- fields judged against expected values

/// The profile with its `judge` object replaced by `judge`.
fn judged_by(judge: &str) -> String {
    swap(OPT, r#""judge": {"ident": "tag", "length": true}"#, judge)
}

/// The fields `judge.expect` lists must carry the receiver's expected values, part by part when
/// it names parts, and a frame that does not is an integrity failure that moves nothing; the
/// parts it does not name are not read. Turned red by an expected field left unjudged, a part
/// judged that the list does not name, or a mismatch that moves the stream.
#[test]
fn listed_fields_must_carry_the_expected_values() {
    let p = Profile::parse(&judged_by(
        r#""judge": {"ident": "tag", "length": true, "expect": [{"field": "cell", "parts": ["what", "how"]}]}"#,
    ))
    .expect("valid");
    let cell = p.field_index("cell").expect("a cell");
    assert_eq!(p.expected_fields().len(), 1);
    assert_eq!(p.expected_fields()[0].field, cell);
    assert_eq!(p.expected_fields()[0].parts, alloc::vec![1, 2]);
    let expected = Values::new()
        .whole("tag", TAG)
        .parts("cell", &[("what", 1), ("how", 0)]);
    let mut rx = Receiver::new(
        p.clone(),
        &expected,
        Keying::Indexed { streams: 1 },
        None,
        8,
    )
    .expect("made");
    let at = |who, what, how, counter| reference(&p, &cell_values(who, what, how), counter, b"x");
    let v = rx.receive(0, &at(5, 1, 0, 0), 0).expect("judged");
    assert_eq!(
        (v.status, v.failed),
        (Status::First, 0),
        "who is not judged"
    );
    let v = rx.receive(0, &at(5, 2, 0, 1), 1).expect("judged");
    assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_FIELD));
    let v = rx.receive(0, &at(9, 1, 3, 1), 2).expect("judged");
    assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_FIELD));
    let v = rx.receive(0, &at(9, 1, 0, 1), 3).expect("judged");
    assert_eq!(
        (v.status, v.step),
        (Status::Ok, Some(1)),
        "a mismatch moved nothing"
    );

    // Expected values that do not give a listed part make no receiver.
    let short = Values::new()
        .whole("tag", TAG)
        .parts("cell", &[("what", 1)]);
    match Receiver::new(p.clone(), &short, Keying::Indexed { streams: 1 }, None, 8) {
        Err(NewError::Expected(e)) => {
            let text = alloc::format!("{e}");
            assert!(text.contains("no value for the part `how`"), "{text}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    let unknown = Values::new()
        .whole("tag", TAG)
        .parts("cell", &[("what", 1), ("how", 0), ("nope", 1)]);
    assert!(matches!(
        Receiver::new(p.clone(), &unknown, Keying::Indexed { streams: 1 }, None, 8),
        Err(NewError::Expected(_))
    ));

    // A whole field, judged in every bit it owns, beside no identifier.
    let whole = Profile::parse(&judged_by(
        r#""judge": {"length": true, "expect": [{"field": "tag"}, {"field": "cell"}]}"#,
    ))
    .expect("valid");
    let made = cell_values(5, 1, 0);
    let mut rx = Receiver::new(
        whole.clone(),
        &made,
        Keying::Indexed { streams: 1 },
        None,
        8,
    )
    .expect("made");
    let ok = reference(&whole, &made, 0, b"x");
    assert_eq!(rx.receive(0, &ok, 0).expect("judged").failed, 0);
    let other_tag = reference(
        &whole,
        &Values::new()
            .whole("tag", TAG ^ 1)
            .parts("cell", &[("who", 5), ("what", 1), ("how", 0)]),
        1,
        b"x",
    );
    assert_eq!(
        rx.receive(0, &other_tag, 1).expect("judged").failed,
        FAILED_FIELD
    );
    let other_who = reference(&whole, &cell_values(6, 1, 0), 1, b"x");
    assert_eq!(
        rx.receive(0, &other_who, 1).expect("judged").failed,
        FAILED_FIELD
    );
    // The whole cell needs every part it does not derive.
    let partial = Values::new()
        .whole("tag", TAG)
        .parts("cell", &[("what", 1), ("how", 0)]);
    assert!(matches!(
        Receiver::new(whole, &partial, Keying::Indexed { streams: 1 }, None, 8),
        Err(NewError::Expected(_))
    ));

    // A derived part is expected as the address gives it.
    let derived = Profile::parse(&swap(
        &judged_by(r#""judge": {"expect": [{"field": "cell", "parts": ["who"]}]}"#),
        r#"{"name": "who", "lsb": 0, "width": 20}"#,
        r#"{"name": "who", "lsb": 0, "width": 20, "derive": {"from": "address", "mask": "0xFFFFF"}}"#,
    ))
    .expect("valid");
    let of = |address: u64| {
        Values::new()
            .whole("tag", TAG)
            .parts("cell", &[("what", 1), ("how", 0)])
            .address(address)
    };
    let mut rx = Receiver::new(
        derived.clone(),
        &of(0x1234),
        Keying::Indexed { streams: 1 },
        None,
        8,
    )
    .expect("made");
    let mine = reference(&derived, &of(0x1234), 0, b"x");
    let theirs = reference(&derived, &of(0x1235), 1, b"x");
    assert_eq!(rx.receive(0, &mine, 0).expect("judged").failed, 0);
    assert_eq!(
        rx.receive(0, &theirs, 1).expect("judged").failed,
        FAILED_FIELD
    );
}

/// A list that names what has a rule of its own, a field or a part twice, parts of a plain field
/// or none at all, or a part the field lacks, is refused at its place. Turned red by a refusal
/// dropped or reported at another place.
#[test]
fn an_expect_list_names_each_judgeable_field_or_part_once() {
    let cases = [
        (
            r#"[{"field": "crc"}]"#,
            "/judge/expect/0/field",
            "crc, length or counter",
        ),
        (
            r#"[{"field": "seq"}]"#,
            "/judge/expect/0/field",
            "crc, length or counter",
        ),
        (
            r#"[{"field": "tag"}]"#,
            "/judge/expect/0/field",
            "identifier",
        ),
        (
            r#"[{"field": "nope"}]"#,
            "/judge/expect/0/field",
            "no field is called",
        ),
        (
            r#"[{"field": "cell"}, {"field": "cell", "parts": ["how"]}]"#,
            "/judge/expect/1/field",
            "listed twice",
        ),
        (
            r#"[{"field": "cell", "parts": []}]"#,
            "/judge/expect/0/parts",
            "at least one part",
        ),
        (
            r#"[{"field": "cell", "parts": ["how", "nope"]}]"#,
            "/judge/expect/0/parts/1",
            "no part called `nope`",
        ),
        (
            r#"[{"field": "cell", "parts": ["how", "how"]}]"#,
            "/judge/expect/0/parts/1",
            "listed twice",
        ),
        (
            r#"[{"field": "cell", "kind": 1}]"#,
            "/judge/expect/0/kind",
            "unknown key",
        ),
    ];
    for (list, path, words) in cases {
        let judge = alloc::format!(r#""judge": {{"ident": "tag", "expect": {list}}}"#);
        assert_refused(&judged_by(&judge), path, words);
    }
    // A plain field has no parts to name.
    assert_refused(
        &judged_by(r#""judge": {"expect": [{"field": "tag", "parts": ["x"]}]}"#),
        "/judge/expect/0/parts",
        "not split",
    );
    assert!(opt().expected_fields().is_empty(), "none by default");
}

// ---------------------------------------------------------------- frame size bounds

/// The profile with `frame` bounds of `frame` (the object's text).
fn bounded(frame: &str) -> String {
    swap(
        OPT,
        r#""judge": {"ident": "tag", "length": true},"#,
        &alloc::format!(r#""judge": {{"ident": "tag", "length": true}}, "frame": {frame},"#),
    )
}

/// A frame outside the profile's size bounds is refused by the reference builder and by the
/// sender, consuming nothing, and judged an integrity failure by the receiver; the sender is made
/// whatever the bounds, as its header alone is never a frame. Turned red by a bound one side does
/// not apply, an off-by-one at either end, or a refusal that consumes a counter value.
#[test]
fn a_frame_outside_the_size_bounds_is_refused_by_the_sender_and_failed_by_the_judge() {
    // The header is 13 bytes: a payload of 3 to 7 bytes makes a frame of 16 to 20.
    let p = Profile::parse(&bounded(r#"{"min_bytes": 16, "max_bytes": 20}"#)).expect("valid");
    assert_eq!(p.header_bytes(), 13);
    assert_eq!(
        *p.frame(),
        FrameSpec {
            header_offset: 0,
            min_bytes: Some(16),
            max_bytes: Some(20)
        }
    );
    let values = cell_values(1, 1, 0).whole("seq", 0);
    let refused = |bytes| BuildError::FrameSize {
        frame_bytes: bytes,
        min_bytes: Some(16),
        max_bytes: Some(20),
    };
    assert_eq!(build(&p, &values, b"ab").err(), Some(refused(15)));
    assert_eq!(build(&p, &values, b"abcdefgh").err(), Some(refused(21)));
    assert!(build(&p, &values, b"abc").is_ok());
    assert!(build(&p, &values, b"abcdefg").is_ok());

    let mut tx =
        StreamSender::new(p.clone(), cell_values(1, 1, 0), SenderOptions::default()).expect("made");
    assert_eq!(
        tx.protect(0, b"ab").err(),
        Some(SendError::Build(refused(15)))
    );
    assert_eq!(
        tx.protect(0, b"abcdefgh").err(),
        Some(SendError::Build(refused(21)))
    );
    assert_eq!(tx.next(0), Ok(Some(0)), "a refusal consumes nothing");
    // A buffer too small is the buffer's refusal, whatever the bounds say.
    let mut small = [0u8; 4];
    assert_eq!(
        tx.protect_into(0, b"ab", &mut small).err(),
        Some(SendError::Capacity { need: 15, have: 4 })
    );
    let sent = tx.protect(0, b"abc").expect("sent");
    assert_eq!(sent.bytes, reference(&p, &cell_values(1, 1, 0), 0, b"abc"));

    // The receiver judges the size of frames the bounds would refuse to build.
    let free = opt();
    let mut rx = indexed(p.clone(), 1);
    let v = rx.receive(0, &sent.bytes, 0).expect("judged");
    assert_eq!((v.status, v.failed), (Status::First, 0));
    for (payload, counter) in [(&b"ab"[..], 1), (&b"abcdefgh"[..], 1)] {
        let frame = reference(&free, &cell_values(1, 1, 0), counter, payload);
        let v = rx.receive(0, &frame, 1).expect("judged");
        assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_SIZE));
    }
    let v = rx.receive(0, &sent.bytes[..12], 2).expect("judged");
    assert_eq!(
        v.failed,
        FAILED_SHORT | FAILED_SIZE,
        "short of the header and the floor"
    );
    let next = reference(&p, &cell_values(1, 1, 0), 1, b"abcdefg");
    let v = rx.receive(0, &next, 3).expect("judged");
    assert_eq!(
        (v.status, v.step),
        (Status::Ok, Some(1)),
        "a failure moved nothing"
    );

    // One bound alone, and none: a short frame is only short.
    let floor = Profile::parse(&bounded(r#"{"min_bytes": 16}"#)).expect("valid");
    assert!(!floor.frame().admits(15) && floor.frame().admits(1_000));
    let ceiling = Profile::parse(&bounded(r#"{"max_bytes": 13}"#)).expect("valid");
    assert!(ceiling.frame().admits(13) && !ceiling.frame().admits(14));
    assert_eq!(*free.frame(), FrameSpec::default());
    let mut rx = indexed(free.clone(), 1);
    let v = rx.receive(0, &sent.bytes[..12], 0).expect("judged");
    assert_eq!(v.failed, FAILED_SHORT);

    // Bounds no frame can meet, or below the header, are refused at their place.
    assert_refused(
        &bounded(r#"{"min_bytes": 12}"#),
        "/frame/min_bytes",
        "at least the header's 13 bytes",
    );
    assert_refused(
        &bounded(r#"{"max_bytes": 12}"#),
        "/frame/max_bytes",
        "at least the header's 13 bytes",
    );
    assert_refused(
        &bounded(r#"{"min_bytes": 20, "max_bytes": 16}"#),
        "/frame/min_bytes",
        "above max_bytes 16",
    );
    assert_refused(&bounded(r#"{"min": 16}"#), "/frame/min", "unknown key");
}

// ---------------------------------------------------------------- a header after an offset

/// The feeding order of [`OPT`].
const OPT_COVER: &str = r#""cover": ["size", "cell", "@payload", "seq", "tag"]"#;
/// [`OPT_COVER`] with the bytes before the header fed first.
const LEAD_COVER: &str = r#""cover": ["@lead", "size", "cell", "@payload", "seq", "tag"]"#;

/// The profile with the `frame` object `frame` and the CRC fed `cover`.
fn placed(frame: &str, cover: &str) -> String {
    swap(&bounded(frame), OPT_COVER, cover)
}

/// The profile whose header starts four bytes into the frame, the CRC feeding those bytes first.
fn four_in() -> Profile {
    Profile::parse(&placed(r#"{"header_offset": 4}"#, LEAD_COVER)).expect("valid")
}

/// A header four bytes into the frame: the payload's first four bytes come before it and the rest
/// after it, the fields lie at their offsets from the frame's start, the length counts the whole
/// frame and the CRC feeds the bytes before the header where the cover names them. Turned red by a
/// header written at the frame's start, bytes before the header left out of the CRC or fed in
/// another place, or a length that does not count them.
#[test]
fn a_header_after_an_offset_splits_the_body_and_the_crc_covers_the_bytes_before_it() {
    let p = four_in();
    assert_eq!(
        (p.header_offset(), p.header_bytes(), p.body_offset()),
        (4, 13, 17)
    );
    let at = |name: &str| p.fields()[p.field_index(name).expect("a field")].offset;
    assert_eq!(
        [at("tag"), at("crc"), at("cell"), at("seq"), at("size")],
        [4, 7, 9, 13, 15]
    );

    let values = cell_values(0x0_1234, 2, 1).whole("seq", 5);
    let built = build(&p, &values, b"LEADtail!").expect("built");
    let frame = &built.bytes;
    assert_eq!(frame.len(), 22);
    assert_eq!((&frame[..4], &frame[17..]), (&b"LEAD"[..], &b"tail!"[..]));
    assert_eq!(
        (built.payload_offset, built.payload_bytes, built.length),
        (17, 5, 22)
    );
    assert_eq!(
        frame[15..17],
        [0u8, 22],
        "the length counts the whole frame"
    );

    // The CRC by hand, at offsets written out here rather than read from the profile.
    let mut digest = Digest::start(&p.crc().engine);
    for piece in [
        &frame[..4],
        &frame[15..17],
        &frame[9..13],
        &frame[17..],
        &frame[13..15],
        &frame[4..7],
    ] {
        digest.update(piece);
    }
    let crc = digest.finish();
    assert_eq!(built.crc, crc);
    assert_eq!(u64::from(u16::from_be_bytes([frame[7], frame[8]])), crc);

    // Every field but the CRC is what the profile without the offset writes for the same values
    // and the same frame size.
    let plain = build(&opt(), &values, b"LEADtail!").expect("built");
    for (here, there) in built.fields.iter().zip(&plain.fields) {
        if here.index != p.crc().field {
            assert_eq!(here.raw, there.raw, "field {}", here.index);
        }
    }

    let opened = open(&p, frame).expect("opened");
    assert!(opened.crc_ok && opened.length_matches_frame);
    assert_eq!((opened.payload_offset, opened.payload_bytes), (17, 5));
    assert_eq!(body(&p, frame).as_deref(), Some(&b"LEADtail!"[..]));
    assert_eq!(body(&p, &frame[..16]), None);
    let mut damaged = frame.clone();
    damaged[1] ^= 0x01;
    assert!(
        !open(&p, &damaged).expect("opened").crc_ok,
        "the lead is covered"
    );
    // A cover that does not name the bytes before the header leaves them out.
    let uncovered = Profile::parse(&placed(r#"{"header_offset": 4}"#, OPT_COVER)).expect("valid");
    let mut damaged = build(&uncovered, &values, b"LEADtail!")
        .expect("built")
        .bytes;
    damaged[1] ^= 0x01;
    assert!(open(&uncovered, &damaged).expect("opened").crc_ok);
    // A payload as long as the offset is a frame with nothing after the header.
    let exact = build(&p, &values, b"LEAD").expect("built");
    assert_eq!((exact.bytes.len(), exact.payload_bytes), (17, 0));

    // Where a byte of the body lies in the frame.
    assert_eq!((p.frame_offset_of(3), p.frame_offset_of(4)), (3, 17));
    assert_eq!(p.frame_span_of(2, 6), (2, 19));
    assert_eq!(p.frame_span_of(0, 4), (0, 4));
    assert_eq!(p.frame_span_of(4, 4), (17, 17));
    assert_eq!(opt().frame_offset_of(0), 13);
}

/// The sender places the header where the profile does, each frame the reference build, serves a
/// kept frame only to the same bytes before the header and after it, and refuses a payload shorter
/// than the offset, consuming nothing; the receiver judges its frames, fails one whose bytes before
/// the header were damaged, and one that ends before its header does. Turned red by a cache that
/// compares only the bytes after the header, a short payload built or consuming a counter value,
/// or a receiver that opens a frame cut inside its header.
#[test]
fn a_sender_and_a_receiver_place_the_header_after_the_offset() {
    let p = four_in();
    let options = SenderOptions {
        crc_cache: true,
        ..SenderOptions::default()
    };
    let made = cell_values(0x0_1234, 2, 1);
    let mut tx = StreamSender::new(p.clone(), made.clone(), options).expect("made");
    assert_eq!(tx.frame_bytes(9), 22);
    let first = tx.protect(0, b"LEADtail!").expect("sent");
    assert_eq!(first.bytes, reference(&p, &made, 0, b"LEADtail!"));
    let again = tx.protect(0, b"LEADtail!").expect("sent");
    assert!(again.from_cache);
    assert_eq!(again.bytes, reference(&p, &made, 1, b"LEADtail!"));
    // Other bytes before the header and the same after it are not the kept frame's payload.
    let other = tx.protect(0, b"XEADtail!").expect("sent");
    assert!(!other.from_cache);
    assert_eq!(other.bytes, reference(&p, &made, 2, b"XEADtail!"));

    let short = BuildError::PayloadShorterThanOffset {
        payload_bytes: 3,
        header_offset: 4,
    };
    assert_eq!(
        build(&p, &made.clone().whole("seq", 0), b"LEA").err(),
        Some(short.clone())
    );
    assert_eq!(tx.protect(0, b"LEA").err(), Some(SendError::Build(short)));
    assert_eq!(tx.next(0), Ok(Some(3)), "a refusal consumes nothing");

    let mut rx = indexed(p.clone(), 1);
    let v = rx.receive(0, &first.bytes, 0).expect("judged");
    assert_eq!((v.status, v.failed), (Status::First, 0));
    assert_eq!((v.payload_offset, v.payload_bytes), (17, 5));
    let mut damaged = again.bytes.clone();
    damaged[0] ^= 0x80;
    let v = rx.receive(0, &damaged, 1).expect("judged");
    assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_CRC));
    for cut in [16, 3] {
        let v = rx.receive(0, &again.bytes[..cut], 2).expect("judged");
        assert_eq!(v.failed, FAILED_SHORT, "cut at {cut}");
    }
    assert_eq!(
        open(&p, &again.bytes[..16]).err(),
        Some(OpenError::ShortOfHeaderEnd {
            have: 16,
            header_offset: 4,
            need: 17
        })
    );
    let v = rx.receive(0, &again.bytes, 3).expect("judged");
    assert_eq!(
        (v.status, v.step),
        (Status::Ok, Some(1)),
        "the failures moved nothing"
    );
}

/// Bytes before the header covered where the header starts the frame, the word twice, a bound below
/// the header's end and an offset no frame can be indexed by are refused at their place; a profile
/// that states no offset starts the frame with its header.
#[test]
fn a_header_offset_and_its_cover_are_refused_where_they_cannot_hold() {
    assert_refused(
        &swap(OPT, OPT_COVER, LEAD_COVER),
        "/crc/cover/0",
        "starts the frame",
    );
    assert_refused(
        &placed(r#"{"header_offset": 0}"#, LEAD_COVER),
        "/crc/cover/0",
        "frame.header_offset is 0",
    );
    assert_refused(
        &placed(
            r#"{"header_offset": 4}"#,
            r#""cover": ["@lead", "size", "@lead"]"#,
        ),
        "/crc/cover/2",
        "covered twice",
    );
    assert_refused(
        &placed(r#"{"header_offset": 4, "min_bytes": 16}"#, LEAD_COVER),
        "/frame/min_bytes",
        "at least the 17 bytes up to the header's end",
    );
    assert_refused(
        &placed(r#"{"header_offset": "0xFFFFFFFFFFFFFFFF"}"#, LEAD_COVER),
        "/frame/header_offset",
        "too large",
    );
    assert_eq!((opt().header_offset(), opt().body_offset()), (0, 13));
    let p = Profile::parse(&placed(
        r#"{"header_offset": 4, "min_bytes": 17}"#,
        LEAD_COVER,
    ))
    .expect("valid");
    assert_eq!(
        *p.frame(),
        FrameSpec {
            header_offset: 4,
            min_bytes: Some(17),
            max_bytes: None
        }
    );
}

// ---------------------------------------------------------------- a value bound below the bits

/// The profile with the tag bounded to `TAG`, the cell's `what` part to 1, and `what` judged
/// against the expected values.
fn bounded_values() -> Profile {
    let text = swap(
        OPT,
        r#"{"name": "tag", "bytes": 3, "xor": "0x5A5A5A"}"#,
        r#"{"name": "tag", "bytes": 3, "xor": "0x5A5A5A", "max": "0x0C0FFE"}"#,
    );
    let text = swap(
        &text,
        r#"{"name": "what", "lsb": 24, "width": 3}"#,
        r#"{"name": "what", "lsb": 24, "width": 3, "max": 1}"#,
    );
    let text = swap(
        &text,
        r#""judge": {"ident": "tag", "length": true}"#,
        r#""judge": {"ident": "tag", "length": true,
                    "expect": [{"field": "cell", "parts": ["what"]}]}"#,
    );
    Profile::parse(&text).expect("the bounded profile is valid")
}

fn assert_values_refused<T: core::fmt::Debug>(got: Result<T, BuildError>, path: &str, words: &str) {
    match got {
        Err(BuildError::Values(DocError::Invalid { path: p, reason })) => {
            assert_eq!(p, path, "the place of: {reason}");
            assert!(reason.contains(words), "`{reason}` says `{words}`");
        }
        other => panic!("expected a refusal at {path}, got {other:?}"),
    }
}

/// A `max` bounds the values a node states, below what the bits hold: a frame's values, a
/// frame's stated cell and a receiver's expected values above it are refused by place, while a
/// received frame is judged by `judge.expect` and not by `max`. Turned red by a `max` the reader
/// drops, a check that still reads the bits' largest value (`max_value` for `largest`), or a
/// receiver that refuses a received frame for a part above it.
#[test]
fn a_value_above_a_max_is_refused_where_a_node_states_it() {
    let p = bounded_values();
    let cell = p.field_index("cell").expect("cell");
    let tag = &p.fields()[p.field_index("tag").expect("tag")];
    let what = &p.fields()[cell].parts[1];
    assert_eq!(
        (what.max, what.largest(), what.max_value()),
        (Some(1), 1, 7)
    );
    assert_eq!((tag.max, tag.largest()), (Some(TAG), TAG));
    assert_eq!(
        p.fields()[cell].parts[0].largest(),
        0xF_FFFF,
        "no max: the bits' own"
    );

    // A frame's values.
    let at = |what| cell_values(1, what, 0).whole("seq", 0);
    assert_values_refused(
        build(&p, &at(2), b"x"),
        "/cell/what",
        "2 is above the max 1 of the part `what` of `cell`",
    );
    assert_values_refused(
        build(&p, &at(8), b"x"),
        "/cell/what",
        "does not fit the 3-bit part",
    );
    let over_tag = Values::new()
        .whole("tag", TAG + 1)
        .parts("cell", &[("who", 1), ("what", 1), ("how", 0)])
        .whole("seq", 0);
    assert_values_refused(
        build(&p, &over_tag, b"x"),
        "/tag",
        "is above the max 790526 of the field `tag`",
    );
    assert!(build(&p, &at(1), b"x").is_ok());
    assert!(matches!(
        StreamSender::new(p.clone(), cell_values(1, 2, 0), SenderOptions::default()),
        Err(SendError::Build(BuildError::Values(_)))
    ));

    // A frame's stated cell, which consumes no counter value when refused.
    let mut tx =
        StreamSender::new(p.clone(), cell_values(1, 1, 0), SenderOptions::default()).expect("made");
    let kind = |value| CellValues {
        kind: Some(value),
        ..CellValues::default()
    };
    assert_eq!(
        tx.protect_cell(0, &kind(2), b"x"),
        Err(SendError::CellValueDoesNotFit {
            part: "kind",
            value: 2,
            max: 1
        })
    );
    assert_eq!(tx.next(0), Ok(Some(0)), "a refusal consumes nothing");
    assert_eq!(tx.protect_cell(0, &kind(1), b"x").map(|f| f.counter), Ok(0));

    // A receiver's expected values.
    let expected = |what| {
        Values::new()
            .whole("tag", TAG)
            .parts("cell", &[("what", what)])
    };
    match Receiver::new(
        p.clone(),
        &expected(2),
        Keying::Indexed { streams: 1 },
        None,
        8,
    )
    .err()
    {
        Some(NewError::Expected(BuildError::Values(DocError::Invalid { path, reason }))) => {
            assert_eq!(path, "/cell/what");
            assert!(reason.contains("is above the max 1"), "{reason}");
        }
        other => panic!("expected a refusal of the expected values, got {other:?}"),
    }
    let frame = |what| reference(&opt(), &cell_values(1, what, 0), 0, b"x");
    let opened = open(&p, &frame(1)).expect("opened");
    match expect(&p, &expected(2), &opened) {
        Err(DocError::Invalid { path, reason }) => {
            assert_eq!(path, "/cell/what");
            assert!(reason.contains("is above the max 1"), "{reason}");
        }
        other => panic!("expected a refusal of the expected text, got {other:?}"),
    }

    // A received frame above the max is judged, by the expected value.
    let mut rx = Receiver::new(
        p.clone(),
        &expected(1),
        Keying::Indexed { streams: 1 },
        None,
        8,
    )
    .expect("made");
    let v = rx.receive(0, &frame(5), 0).expect("judged");
    assert_eq!((v.status, v.failed), (Status::Integrity, FAILED_FIELD));
    let v = rx.receive(0, &frame(1), 1).expect("judged");
    assert_eq!(v.status, Status::First);
}

/// A `max` where no node states the value, or that the bits cannot hold, is refused at its place.
/// Turned red by a reader that takes a `max` on a split field, beside a `derive`, on the crc,
/// length or counter field, or above the bits.
#[test]
fn a_max_is_refused_where_no_node_states_the_value() {
    let what = r#"{"name": "what", "lsb": 24, "width": 3}"#;
    assert_refused(
        &swap(
            OPT,
            what,
            r#"{"name": "what", "lsb": 24, "width": 3, "max": 8}"#,
        ),
        "/fields/2/split/1/max",
        "the max 8 does not fit the 3 bits it bounds (largest 7)",
    );
    assert_refused(
        &swap(
            OPT,
            r#"{"name": "who", "lsb": 0, "width": 20}"#,
            r#"{"name": "who", "lsb": 0, "width": 20, "max": 9,
                "derive": {"from": "address", "mask": "0xFFFFF"}}"#,
        ),
        "/fields/2/split/0/max",
        "a derived value is the node's address",
    );
    assert_refused(
        &swap(
            OPT,
            r#"{"name": "cell", "bytes": 4,"#,
            r#"{"name": "cell", "bytes": 4, "max": 9,"#,
        ),
        "/fields/2/max",
        "a split field bounds its values part by part",
    );
    for (field, at) in [("crc", 1), ("seq", 3), ("size", 4)] {
        let plain = alloc::format!(r#"{{"name": "{field}", "bytes": 2}}"#);
        let bounded = alloc::format!(r#"{{"name": "{field}", "bytes": 2, "max": 9}}"#);
        assert_refused(
            &swap(OPT, &plain, &bounded),
            &alloc::format!("/fields/{at}/max"),
            "the crc, length or counter field",
        );
    }
    assert_eq!(
        Profile::parse(&swap(
            OPT,
            what,
            r#"{"name": "what", "lsb": 24, "width": 3, "max": 7}"#
        ))
        .expect("a max of every value the bits hold is valid")
        .fields()[2]
            .parts[1]
            .max,
        Some(7)
    );
}

/// A sixteen-byte header of a length, a two-byte counter, a four-byte identifier, a 32-bit CRC
/// and a four-byte message cell split into a kind, a result and a sender, the counter read and not
/// judged, the identifier, the length and the cell's kind and result judged against expected
/// values, and the frame's size bounded.
const SINK: &str = r#"{
  "name": "syn-sink",
  "fields": [
    {"name": "length", "bytes": 2},
    {"name": "counter", "bytes": 2},
    {"name": "ident", "bytes": 4},
    {"name": "crc", "bytes": 4},
    {"name": "cell", "bytes": 4, "split": [
      {"name": "kind", "lsb": 30, "width": 2, "max": 1},
      {"name": "result", "lsb": 28, "width": 2, "max": 1},
      {"name": "sender", "lsb": 0, "width": 28}]}
  ],
  "crc": {"field": "crc", "width": 32, "poly": "0xF4ACFB13", "init": "0xFFFFFFFF",
          "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
          "cover": ["length", "counter", "ident", "cell", "@payload"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "judge": false},
  "judge": {"ident": "ident", "length": true,
            "expect": [{"field": "cell", "parts": ["kind", "result"]}]},
  "frame": {"min_bytes": 16, "max_bytes": 4080},
  "cell": {"field": "cell", "kind": "kind", "result": "result", "sender": "sender"}
}"#;

/// A receiver whose counter is read and not judged, under a header that judges its identifier,
/// its length and parts of its cell against expected values and bounds the frame's size, is fine
/// with every intact frame of a stream: the first, the next, the same frame again, a step of any
/// size, a step back and the wrap from the counter's largest value, under each keying. Turned red
/// by a receiver that judges the counter of such a profile, as one whose rules beside the counter
/// turn its judging back on would.
#[test]
fn an_unjudged_counter_beside_expected_cell_parts_is_never_an_error() {
    let p = Profile::parse(SINK).expect("valid");
    assert!(!p.counter().judged, "CONTROL: the counter is not judged");
    let values = Values::new()
        .whole("ident", 0x0A0B_0C0D)
        .parts("cell", &[("kind", 0), ("result", 0), ("sender", 0x12_3456)]);
    let frame_at = |counter: u64| {
        build(&p, &values.clone().whole("counter", counter), b"payload")
            .expect("the frame builds")
            .bytes
    };
    let arrival = Keying::Senders {
        slots: 2,
        bound: None,
    };
    let bound = Keying::Senders {
        slots: 1,
        bound: Some(alloc::vec![0x12_3456]),
    };
    for keying in [Keying::Indexed { streams: 1 }, arrival, bound] {
        let mut rx = Receiver::new(p.clone(), &values, keying.clone(), None, 8).expect("made");
        let mut statuses = Vec::new();
        for (now, counter) in [0, 1, 1, 3, 6, 10, 11, 0xFFFF, 0].into_iter().enumerate() {
            let v = rx
                .receive(0, &frame_at(counter), now as u64)
                .expect("judged");
            statuses.push((counter, v.status, v.counter, v.stream));
        }
        for (counter, status, read, stream) in statuses {
            assert_eq!(
                (status, read, stream),
                (Status::Ok, Some(counter), Some(0)),
                "the frame of counter {counter} under {keying:?}"
            );
        }
    }
}
