// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Values read under a limit ([`crate::value_limit`]), through every format a
//! declaration can name and through the documents that write them.
//!
//! The oracle for a cut value is the same format reading the short twin: the
//! message whose value is what the limit keeps of the long one. What it reads
//! whole is what the limit must keep.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::doc_revision::{key_set, newest, ROW_FACTS};
use crate::e2e_row_tests::{Link, Wire, LINKS};
use crate::field_values::{
    field_values_since, Asked, Question, ValuesAsk, ValuesError, ValuesMemory, ValuesRefusal,
};
use crate::field_values_tests::Numbered;
use crate::fields_json::{fields_json_since_remembering_progress, FieldsMemory, Since, Trees};
use crate::payload::formats::{FormatMap, MessagePaths, PayloadField, PayloadFormatError};
use crate::value_limit::{ValueLimit, ValueSize};

/// What the first rule of `text` reads `payload` as, under `limit`.
fn read(text: &str, payload: &[u8], limit: u64) -> Result<Vec<PayloadField>, PayloadFormatError> {
    let mut map = FormatMap::new();
    map.declare_all(text).expect("the declarations install");
    map.matching_rule("demo/a")
        .expect("a rule covers the key")
        .format
        .decode_within(payload, &MessagePaths::none(), ValueLimit::at_most(limit))
}

fn at<'f>(fields: &'f [PayloadField], path: &str) -> &'f PayloadField {
    fields
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("{path}: {fields:?}"))
}

fn json(field: &PayloadField) -> Option<&str> {
    field.typed.as_ref().and_then(|t| t.json.as_deref())
}

fn size(whole_bytes: u64, cut: bool) -> Option<ValueSize> {
    Some(ValueSize { whole_bytes, cut })
}

/// A `#@<file>=` line and a rule for `demo/a`.
fn schema(name: &str, text: &str, rule: &str) -> String {
    let mut line = alloc::format!("#@{name}=");
    wz_session_core::json::escape_into(text, &mut line);
    line.push_str("\ndemo/a=");
    line.push_str(rule);
    line
}

fn proto() -> String {
    schema(
        "p.proto",
        "syntax = \"proto3\"; package pkg; \
         message Inner { bytes blob = 1; } \
         message P { bytes blob = 1; string text = 2; sint32 x = 3; Inner inner = 4; }",
        "protobuf@pkg.P",
    )
}

/// One length-delimited protobuf field.
fn len_field(number: u8, run: &[u8]) -> Vec<u8> {
    let mut out = alloc::vec![number << 3 | 2];
    let mut len = run.len();
    while len >= 0x80 {
        out.push(len as u8 | 0x80);
        len >>= 7;
    }
    out.push(len as u8);
    out.extend_from_slice(run);
    out
}

/// A CBOR string head and its bytes, of up to 255.
fn cbor_string(major: u8, run: &[u8]) -> Vec<u8> {
    let mut out = alloc::vec![major << 5 | 24, run.len() as u8];
    out.extend_from_slice(run);
    out
}

/// A little-endian CDR body with the length-prefixed `run` as its only field.
fn cdr(run: &[u8]) -> Vec<u8> {
    let mut out = alloc::vec![0, 1, 0, 0];
    out.extend_from_slice(&(run.len() as u32).to_le_bytes());
    out.extend_from_slice(run);
    out
}

#[test]
fn every_format_with_a_length_keeps_what_its_short_twin_reads() {
    const LONG: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
    const KEPT: &[u8] = b"abcdefgh";
    type Written = fn(&[u8]) -> Vec<u8>;
    let string = |field: &str| schema("demo/msg/M.msg", field, "cdr@demo/msg/M");
    let cases: Vec<(&str, String, &str, Written)> = alloc::vec![
        ("protobuf bytes", proto(), "1", |v| len_field(1, v)),
        ("protobuf string", proto(), "2", |v| len_field(2, v)),
        ("nested protobuf bytes", proto(), "4.1", |v| {
            len_field(4, &len_field(1, v))
        }),
        ("cbor bytes", "demo/a=cbor".to_string(), "$", |v| {
            cbor_string(2, v)
        }),
        ("cbor text", "demo/a=cbor".to_string(), "$", |v| {
            cbor_string(3, v)
        }),
        ("cdr bytes", string("uint8[] data"), "$.data", |v| cdr(v)),
        ("cdr string", string("string data"), "$.data", |v| {
            let mut ended = v.to_vec();
            ended.push(0);
            cdr(&ended)
        }),
        (
            "described rest",
            "#rec=a:u8,tail:rest\ndemo/a=rec".to_string(),
            "tail",
            |v| {
                let mut out = alloc::vec![7];
                out.extend_from_slice(v);
                out
            },
        ),
        ("json string", "demo/a=json".to_string(), "$", |v| {
            let mut out = alloc::vec![b'"'];
            out.extend_from_slice(v);
            out.push(b'"');
            out
        }),
    ];
    for (what, text, path, written) in cases {
        let whole = read(&text, &written(LONG), 0).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert!(whole.iter().all(|f| f.size.is_none()), "{what}: {whole:?}");

        let cut = read(&text, &written(LONG), 8).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let twin = read(&text, &written(KEPT), 8).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(json(at(&cut, path)), json(at(&twin, path)), "{what}");
        assert!(json(at(&cut, path)).is_some(), "{what}: {cut:?}");
        assert_eq!(at(&cut, path).size, size(26, true), "{what}");
        assert_eq!(at(&twin, path).size, size(8, false), "{what}");
        // The span is the whole value's: a highlight covers what is on the wire.
        assert_eq!(
            (at(&cut, path).start, at(&cut, path).end),
            (at(&whole, path).start, at(&whole, path).end),
            "{what}"
        );
    }
}

#[test]
fn a_value_that_is_no_string_has_no_size_and_is_whole() {
    let mut payload = len_field(1, b"abcdef");
    payload.extend_from_slice(&[0x18, 0x05]);
    let fields = read(&proto(), &payload, 1).expect("a P");
    assert_eq!(json(at(&fields, "3")), Some("-3"));
    assert_eq!(at(&fields, "3").size, None);
    assert_eq!(at(&fields, "1").size, size(6, true));

    let fields = read("demo/a=json", br#"{"n": 12345, "s": "abc"}"#, 2).expect("JSON");
    assert_eq!(json(at(&fields, "$.n")), Some("12345"));
    assert_eq!(at(&fields, "$.n").size, None);
    assert_eq!(at(&fields, "$").size, None);
    assert_eq!(json(at(&fields, "$.s")), Some("\"ab\""));
}

#[test]
fn a_string_is_cut_between_two_characters_in_every_format() {
    // Six bytes: one of one, one of two, one of three.
    let text = "a\u{e9}\u{20ac}";
    let mut json_payload = String::from("\"");
    json_payload.push_str(text);
    json_payload.push('"');
    for (max, kept) in [
        (1, "\"a\""),
        (2, "\"a\""),
        (3, "\"a\u{e9}\""),
        (5, "\"a\u{e9}\""),
    ] {
        let proto_fields = read(&proto(), &len_field(2, text.as_bytes()), max).expect("a P");
        assert_eq!(json(at(&proto_fields, "2")), Some(kept), "at {max}");
        assert_eq!(at(&proto_fields, "2").size, size(6, true));
        let cbor = read("demo/a=cbor", &cbor_string(3, text.as_bytes()), max).expect("CBOR");
        assert_eq!(json(at(&cbor, "$")), Some(kept), "at {max}");
        let read_json = read("demo/a=json", json_payload.as_bytes(), max).expect("JSON");
        assert_eq!(json(at(&read_json, "$")), Some(kept), "at {max}");
        assert_eq!(at(&read_json, "$").size, size(6, true));
    }
}

/// An escape is one character of the string it spells: it is never cut in two,
/// and the size is the spelled text's and not the spelling's.
#[test]
fn a_json_string_is_measured_in_what_it_spells() {
    // Spelled: a newline (1 byte), e-acute (2), a character past the first
    // plane as a pair (4), and `z` (1).
    let payload = br#""\n\u00e9\ud83d\ude00z""#;
    for (max, kept) in [
        (1, r#""\n""#),
        (2, r#""\n""#),
        (3, r#""\n\u00e9""#),
        (6, r#""\n\u00e9""#),
        (7, r#""\n\u00e9\ud83d\ude00""#),
        (8, r#""\n\u00e9\ud83d\ude00z""#),
    ] {
        let fields = read("demo/a=json", payload, max).expect("JSON");
        assert_eq!(json(at(&fields, "$")), Some(kept), "at {max}");
        assert_eq!(at(&fields, "$").size, size(8, max < 8), "at {max}");
    }
}

/// What the limit does not read it does not judge; what it reads it does.
#[test]
fn bytes_past_the_limit_are_not_judged() {
    let bad_after = b"abcdefgh\xff";
    let bad_before = b"ab\xffdefghi";
    let refused = |payload: &[u8]| {
        assert!(matches!(
            read(&proto(), payload, 4),
            Err(PayloadFormatError::Malformed { at: 4, .. })
        ));
    };
    assert!(read(&proto(), &len_field(2, bad_after), 0).is_err());
    let fields = read(&proto(), &len_field(2, bad_after), 4).expect("cut before the bad byte");
    assert_eq!(json(at(&fields, "2")), Some("\"abcd\""));
    refused(&len_field(2, bad_before));

    assert!(read("demo/a=cbor", &cbor_string(3, bad_after), 0).is_err());
    assert!(read("demo/a=cbor", &cbor_string(3, bad_after), 4).is_ok());
    assert!(read("demo/a=cbor", &cbor_string(3, bad_before), 4).is_err());
}

/// A map key names a path, so it is read whole whatever the limit, and a tag 24
/// around a byte string is walked into past the limit.
#[test]
fn a_cbor_key_is_whole_and_an_embedded_item_is_walked() {
    // {"longkey": "abcdef"}
    let mut payload = alloc::vec![0xa1, 0x67];
    payload.extend_from_slice(b"longkey");
    payload.extend_from_slice(&[0x66]);
    payload.extend_from_slice(b"abcdef");
    let whole = read("demo/a=cbor", &payload, 0).expect("CBOR");
    let cut = read("demo/a=cbor", &payload, 2).expect("CBOR");
    let paths = |fields: &[PayloadField]| -> Vec<String> {
        fields.iter().map(|f| f.path.clone()).collect()
    };
    assert_eq!(paths(&whole), paths(&cut));
    let value = cut.last().expect("a value");
    assert!(value.path.contains("longkey"), "{cut:?}");
    assert_eq!(json(value), Some("\"ab\""));

    // 24(<<{"k": 7}>>): a byte string of four bytes, longer than the limit.
    let embedded = [0xd8, 0x18, 0x44, 0xa1, 0x61, b'k', 0x07];
    let whole = read("demo/a=cbor", &embedded, 0).expect("CBOR");
    let cut = read("demo/a=cbor", &embedded, 1).expect("CBOR");
    assert_eq!(paths(&whole), paths(&cut));
    assert!(cut.iter().any(|f| json(f) == Some("7")), "{cut:?}");
}

/// A CDR `wstring` states its count of code units: its size is what they are in
/// UTF-8, and a pair of surrogates is one character.
#[test]
fn a_wide_string_is_measured_in_utf8() {
    let text = schema("demo/msg/W.msg", "wstring w", "cdr@demo/msg/W");
    // `a`, then U+1F600 as its two halves.
    let mut payload = alloc::vec![0, 1, 0, 0, 3, 0, 0, 0];
    for unit in [0x61u32, 0xd83d, 0xde00] {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    let fields = read(&text, &payload, 4).expect("a W");
    assert_eq!(json(at(&fields, "$.w")), Some("\"a\""));
    assert_eq!(at(&fields, "$.w").size, size(5, true));
    let fields = read(&text, &payload, 5).expect("a W");
    assert_eq!(json(at(&fields, "$.w")), Some("\"a\u{1f600}\""));
    assert_eq!(at(&fields, "$.w").size, size(5, false));
}

/// A payload read by the wire alone has no typed value: the sizes are said of
/// the text the walk shows.
#[test]
fn a_field_no_schema_names_is_cut_too() {
    let payload = len_field(1, "a longer line of text".as_bytes());
    let whole = read("demo/a=protobuf", &payload, 0).expect("walks");
    let cut = read("demo/a=protobuf", &payload, 4).expect("walks");
    assert_eq!(whole.len(), cut.len());
    assert!(at(&cut, "1").value.contains("a lo"), "{cut:?}");
    assert!(!at(&cut, "1").value.contains("a longer"), "{cut:?}");
    assert_eq!(at(&cut, "1").size, size(21, true));
}

// ------------------------------------------------------------ the documents

fn values(
    wire: &mut Wire,
    text: &str,
    asked: Asked<'_>,
    limit: u64,
) -> Result<String, ValuesRefusal> {
    wire.d.finish();
    let any = crate::filter::Filter::any();
    field_values_since(
        &wire.d,
        &Numbered,
        ValuesAsk {
            declarations: text,
            selector: "",
            filter: &any,
            asked,
            limit: ValueLimit::at_most(limit),
            after_seq: 0,
            through_seq: u64::MAX,
        },
        &mut ValuesMemory::new(),
        &mut crate::E2eMemory::new(),
        None,
    )
    .map_err(|e| match e {
        ValuesError::Paths(refused) => refused,
        other => panic!("{other:?}"),
    })
}

fn question<'q>(path: &'q str, keyexpr: Option<&'q str>) -> Question<'q> {
    Question { path, keyexpr }
}

/// Two samples of two keys on one connection, each `{"temp":..,"name":..}`.
fn two_keys(link: Link) -> Wire {
    let mut wire = Wire::new(link, true);
    wire.put(true, None, "demo/a", br#"{"temp":21,"name":"abcdef"}"#);
    wire.put(true, None, "demo/b", br#"{"temp":22,"name":"ghijkl"}"#);
    wire
}

/// A values document asked for under a limit, for the gates that hold every key
/// the document can write.
pub(crate) fn values_document_for_the_gates() -> String {
    values(&mut two_keys(LINKS[0]), "demo/**=json", "$.name".into(), 3).expect("a document")
}

#[test]
fn a_document_under_a_limit_writes_each_values_size_and_one_without_does_not() {
    for link in LINKS {
        let mut wire = two_keys(link);
        let doc =
            values(&mut wire, "demo/**=json", "$.temp\n$.name".into(), 0).expect("a document");
        assert!(!doc.contains("\"cut\""), "{link:?}: {doc}");
        assert!(!doc.contains("\"whole_bytes\""), "{link:?}: {doc}");
        let doc =
            values(&mut wire, "demo/**=json", "$.temp\n$.name".into(), 3).expect("a document");
        for said in [
            r#""typed_value":21,"enum_number":null,"whole_bytes":null,"cut":false}"#,
            r#""typed_value":"abc","enum_number":null,"whole_bytes":6,"cut":true}"#,
            r#""typed_value":"ghi","enum_number":null,"whole_bytes":6,"cut":true}"#,
        ] {
            assert!(doc.contains(said), "{link:?} {said}: {doc}");
        }
        wz_session_core::json5::parse(&doc).expect("the document is JSON");
    }
}

#[test]
fn a_question_is_of_its_own_key() {
    for link in LINKS {
        let mut wire = two_keys(link);
        let ask = [
            question("$.temp", Some("demo/a")),
            question("$.name", Some("demo/b")),
        ];
        let doc = values(&mut wire, "demo/**=json", Asked::Questions(&ask), 0).expect("a document");
        assert!(doc.contains("\"paths\":[\"$.temp\",\"$.name\"]"), "{doc}");
        assert!(doc.contains("\"typed_value\":21"), "{link:?}: {doc}");
        assert!(
            doc.contains("\"typed_value\":\"ghijkl\""),
            "{link:?}: {doc}"
        );
        assert!(!doc.contains("abcdef"), "{link:?}: {doc}");
        assert!(!doc.contains("\"typed_value\":22"), "{link:?}: {doc}");

        // One path under two keys is one path of the document.
        let ask = [
            question("$.temp", Some("demo/a")),
            question("$.temp", Some("demo/b")),
        ];
        let doc = values(&mut wire, "demo/**=json", Asked::Questions(&ask), 0).expect("a document");
        assert!(doc.contains("\"paths\":[\"$.temp\"]"), "{doc}");
        assert_eq!(doc.matches("\"typed_value\"").count(), 2, "{link:?}: {doc}");

        // A key no question is of has no record at all.
        let ask = [question("$.temp", Some("*/b"))];
        let doc = values(&mut wire, "demo/**=json", Asked::Questions(&ask), 0).expect("a document");
        assert_eq!(doc.matches("\"state\"").count(), 1, "{link:?}: {doc}");
        assert!(!doc.contains("demo/a"), "{link:?}: {doc}");
    }
}

/// Questions that name no key ask what the path text asks.
#[test]
fn questions_without_a_key_are_the_path_lines() {
    for link in LINKS {
        let mut wire = two_keys(link);
        let ask = [question("$.temp", None), question("$.name", None)];
        assert_eq!(
            values(&mut wire, "demo/**=json", Asked::Questions(&ask), 3),
            values(&mut wire, "demo/**=json", "$.temp\n$.name".into(), 3),
            "{link:?}"
        );
    }
}

/// A message sent in pieces is asked about by the key it is read under, not by
/// the keys its pieces came on.
#[test]
fn a_message_in_pieces_is_asked_about_by_its_own_key() {
    for link in LINKS {
        let mut wire = Wire::new(link, true);
        crate::transfer_row_tests::transfer(&mut wire, 7, None, br#"{"temp":21}"#);
        let text = alloc::format!(
            "{}\ndemo/pose=json",
            crate::transfer_rule_tests::declarations()
        );
        let ask = [question("$.temp", Some("demo/pose"))];
        let doc = values(&mut wire, &text, Asked::Questions(&ask), 0).expect("a document");
        assert!(doc.contains("\"typed_value\":21"), "{link:?}: {doc}");
        let ask = [question("$.temp", Some("demo/ctl/part"))];
        let doc = values(&mut wire, &text, Asked::Questions(&ask), 0).expect("a document");
        assert!(!doc.contains("\"typed_value\":21"), "{link:?}: {doc}");
    }
}

/// The row-facts document writes the sizes under a limit, in the field
/// document's words, and a memory that held rows under one limit begins again
/// under another: the rows it digested were other texts.
#[test]
fn row_facts_under_a_limit_say_the_sizes_and_another_limit_begins_again() {
    let mut wire = two_keys(LINKS[0]);
    wire.d.finish();
    let file = wire.file();
    let mut memory = FieldsMemory::with_trees(Trees::Left);
    let mut ask = |limit: u64, after_seq: u64| {
        let mut map = FormatMap::new();
        map.declare_all("demo/**=json").expect("a rule");
        map.limit_values(ValueLimit::at_most(limit));
        let doc = fields_json_since_remembering_progress(
            &wire.d,
            &file,
            Some(&map),
            "demo/**=json",
            &Numbered,
            Since {
                after_seq,
                through_seq: u64::MAX,
            },
            &mut memory,
            None,
        )
        .expect("nothing stops the call");
        // What the memory has done since it was last emptied.
        (doc, (memory.stats().restarted, memory.stats().resumed))
    };
    let (whole, _) = ask(0, 0);
    assert!(!whole.contains("\"cut\""), "{whole}");
    assert!(whole.contains("\"typed_value\":\"abcdef\""), "{whole}");

    let (cut, _) = ask(3, 0);
    assert!(
        cut.contains(r#""typed_value":"abc","enum_number":null,"whole_bytes":6,"cut":true}"#),
        "{cut}"
    );
    assert!(!cut.contains("abcdef"), "{cut}");
    let listed = newest(ROW_FACTS).expect("row_facts has a revision").keys;
    for key in key_set(&cut) {
        assert!(listed.contains(&key), "row_facts does not list {key}");
    }

    // The same limit goes on from the cursor, and another empties the memory.
    assert_eq!(ask(3, u64::MAX).1, (1, 1));
    assert_eq!(ask(0, u64::MAX).1, (1, 0));
}

#[test]
fn a_question_that_asks_nothing_readable_is_refused() {
    let mut wire = two_keys(LINKS[0]);
    let mut refused = |ask: &[Question<'_>]| {
        values(&mut wire, "demo/**=json", Asked::Questions(ask), 0).expect_err("refused")
    };
    assert_eq!(refused(&[]), ValuesRefusal::NoPaths);
    assert!(matches!(
        refused(&[question("", None)]),
        ValuesRefusal::BadPath(_)
    ));
    assert!(matches!(
        refused(&[question(" 1", None)]),
        ValuesRefusal::BadPath(_)
    ));
    assert!(matches!(
        refused(&[question("1", Some("demo//a"))]),
        ValuesRefusal::BadKeyexpr(_)
    ));
    let many = alloc::vec![question("1", None); crate::field_values::MAX_PATHS + 1];
    assert_eq!(refused(&many), ValuesRefusal::TooManyPaths(many.len()));
}
