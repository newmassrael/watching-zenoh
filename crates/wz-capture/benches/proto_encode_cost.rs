// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What building one protobuf message from JSON values costs, by its parts.
//!
//! # The question this answers
//!
//! The value door hands back a document that holds the message in hex. Of the
//! time of one call, how much is reading the schema, how much reading the text
//! of the values, how much judging and writing them (and of that, base64), and
//! how much the hex? Each part is timed as the difference between a call that
//! does it and one that does not:
//!
//! * `schema`: a message with no field given;
//! * `values`: the reader of the text, as the door calls it;
//! * `write`: the message from a tree already read, less the schema;
//! * `base64`: that of a `bytes` field less that of a `string` of as many bytes;
//! * `hex`: the document less the message.
//!
//! `copy` is a copy of the message's bytes on the machine that ran the rest, so
//! figures of two runs are compared as multiples of it. The shapes are one large
//! `bytes` field, at the root and eight messages down, and a list of small
//! messages.
//!
//! Then what a program pays that keeps the schema: the plan and the write of a
//! message of twenty fields, and of one whose large `bytes` field is lent.
//!
//! # What this does NOT do
//!
//! It fails on no threshold, for `decode_cost`'s reason: a wall-clock number
//! that reds a lane on a shared runner is a flake generator. It asserts that the
//! message it timed holds the values it was given.
//!
//! # Usage
//!
//! ```text
//! cargo bench -p wz-capture --features fixtures,dissect --bench proto_encode_cost
//! cargo bench -p wz-capture --features fixtures,dissect --bench proto_encode_cost -- --quick
//! ```

use std::hint::black_box;
use std::time::Instant;

use wz_capture::proto_encode::{encode_message, encode_tree, EncodeSchema, MAX_VALUES_DEPTH};
use wz_capture::proto_encode_json::encode_document;
use wz_capture::proto_schema::ProtoFile;
use wz_session_core::json5;
use wz_session_core::json5_lex::Lexer;

const SCHEMA: &str = r#"syntax = "proto3";
message M {
  bytes b = 1;
  string s = 2;
  M m = 3;
  repeated Reading r = 4;
}
message Reading {
  uint32 id = 1;
  double celsius = 2;
  string label = 3;
}
"#;

/// Each measurement is the fastest of this many runs.
const RUNS: usize = 11;

/// How many messages down the nested shape's field is.
const DEPTH: usize = 8;

/// The fastest of [`RUNS`] runs of `work`, in microseconds.
fn fastest<T>(mut work: impl FnMut() -> T) -> f64 {
    let mut best = f64::INFINITY;
    for _ in 0..RUNS {
        let start = Instant::now();
        black_box(work());
        best = best.min(start.elapsed().as_secs_f64() * 1e6);
    }
    best
}

fn nested(inner: String, depth: usize) -> String {
    (0..depth).fold(inner, |inner, _| format!("{{\"m\":{inner}}}"))
}

/// Time `values`, and `same_text` beside it: the same bytes given as a string.
fn measure(shape: &str, values: &str, same_text: Option<&str>, least: usize) {
    let files = [ProtoFile {
        name: "m.proto",
        text: SCHEMA.as_bytes(),
    }];
    let tree = |text: &str| json5::parse(text).expect("the values are JSON");
    let given = tree(values);
    let built = encode_message("M", &files, 0, values).expect("the message is built");
    assert!(built.len() > least, "the message holds what it was given");

    let copy = fastest(|| built.clone());
    let schema = fastest(|| encode_message("M", &files, 0, "{}"));
    let read = fastest(|| {
        let bounded = Lexer::new(values).skip_value(MAX_VALUES_DEPTH);
        (bounded.is_ok(), json5::parse(values))
    });
    let from_tree = fastest(|| encode_tree("M", &files, 0, &given));
    let base64 = same_text.map(|text| {
        let text = tree(text);
        from_tree - fastest(|| encode_tree("M", &files, 0, &text))
    });
    let message = fastest(|| encode_message("M", &files, 0, values));
    let document = fastest(|| encode_document("M", &files, 0, values));
    println!(
        "{shape:<12} {:>8} B  copy {copy:>7.1}  schema {schema:>5.1}  values {read:>8.1}  \
         write {:>8.1}  base64 {:>8.1}  message {message:>8.1}  hex {:>8.1}  \
         document {document:>9.1} us",
        built.len(),
        from_tree - schema,
        base64.unwrap_or_default(),
        document - message,
    );
}

/// Time a message planned from a kept schema and written, `lent` lent to it.
fn measure_kept(shape: &str, schema: &str, values: &str, lent: &[&[u8]]) {
    let files = [ProtoFile {
        name: "m.proto",
        text: schema.as_bytes(),
    }];
    let lengths: Vec<usize> = lent.iter().map(|bytes| bytes.len()).collect();
    let open = fastest(|| EncodeSchema::read(&files, 0));
    let kept = EncodeSchema::read(&files, 0).expect("the schema reads");
    let make = || kept.plan("M", values, &lengths).expect("it is planned");
    let plan = make();
    let mut out = vec![0; plan.length()];
    let copy = fastest(|| black_box(&mut out).fill(1));
    let write = fastest(|| {
        let mut rest = black_box(&mut out).as_mut_slice();
        for piece in plan.pieces(|at| lent[at]) {
            let (into, after) = rest.split_at_mut(piece.len());
            into.copy_from_slice(piece);
            rest = after;
        }
    });
    assert!(lent.iter().all(|bytes| out.ends_with(bytes)));
    println!(
        "{shape:<12} {:>8} B  fill {copy:>7.1}  schema {open:>5.1}  make {:>8.1}  write {write:>8.1} us",
        plan.length(),
        fastest(make),
    );
}

fn main() {
    let scalars = ["int32", "string", "double", "bool", "sint64"];
    let fields: String = (0..20)
        .map(|i| format!("{} f{i} = {};", scalars[i % scalars.len()], i + 1))
        .collect();
    let given = ["-7", "\"label\"", "21.5", "true", "\"-9000000000\""];
    let values: Vec<String> = (0..20)
        .map(|i| format!("\"f{i}\":{}", given[i % given.len()]))
        .collect();
    let schema = format!("syntax = \"proto3\"; message M {{ {fields} }}");
    measure_kept(
        "20 fields",
        &schema,
        &format!("{{{}}}", values.join(",")),
        &[],
    );
    let lent = vec![0x5A; 1_600_000];
    measure_kept("lent bytes", SCHEMA, r#"{"b":{"@lent":0}}"#, &[&lent]);

    let quick = std::env::args().any(|a| a == "--quick");
    let sizes: &[usize] = if quick {
        &[16_000]
    } else {
        &[16_000, 160_000, 1_600_000, 3_200_000]
    };
    for &size in sizes {
        let groups = size / 3;
        for (shape, depth) in [("bytes", 0), ("bytes nested", DEPTH)] {
            let of = |field: &str, group: &str| {
                nested(
                    format!("{{\"{field}\":\"{}\"}}", group.repeat(groups)),
                    depth,
                )
            };
            let (bytes, text) = (of("b", "QUJD"), of("s", "ABC"));
            measure(shape, &bytes, Some(&text), groups * 3);
        }
        // About sixteen bytes each on the wire.
        let readings: Vec<String> = (1..=size / 16)
            .map(|i| format!("{{\"id\":{i},\"celsius\":{i}.5,\"label\":\"r\"}}"))
            .collect();
        let list = format!("{{\"r\":[{}]}}", readings.join(","));
        measure("readings", &list, None, size / 2);
    }
}
