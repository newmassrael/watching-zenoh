// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Model tests of the rules a profile or a caller turns on, each off by default: a message cell a
//! frame states for itself on its stream's one counter, a counter baseline a stream starts from,
//! and a cycle with no frame, on a synthetic profile.
//!
//! The profile's widths, orders, masks and names are made up, deliberately unlike any deployed
//! one; its CRC is the published CRC-16 with the CCITT polynomial and an all-ones start.

use alloc::string::String;
use alloc::vec::Vec;

use crate::e2e_frame::{build, Values};
use crate::e2e_judge::{CounterWidthError, Judge};
use crate::e2e_profile::{DocError, Profile};
use crate::e2e_receiver::{Keying, ReceiveError, Receiver, Status};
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
