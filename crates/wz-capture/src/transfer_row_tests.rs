// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `transfer_message` block of the field document (revision 100), over
//! captures built packet by packet.
//!
//! What the ledger tests (`transfer_ledger_tests`) cannot show is that the
//! messages REACH it, over every key they travel: that the payload plane reads
//! them in the order they were sent, that the message their pieces made is
//! judged and decoded under the key it was announced by, and that a live
//! handle's judge, which goes on between calls, says what a whole document
//! says.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::json5::{self, Json5Value};

use crate::e2e_row_tests::{frame, profile_text, Link, Wire, LINKS};
use crate::field_values::{field_values_since, of_every_message, ValuesAsk, ValuesMemory};
use crate::field_values_tests::Numbered;
use crate::fields_json::{fields_json, fields_json_where, fields_json_where_coordinated};
use crate::filter::Filter;
use crate::payload::formats::FormatMap;
use crate::payload_decode::Declarations;
use crate::transfer_ledger_tests::{message, offer, piece};
use crate::transfer_protocol::{Class, Role};
use crate::transfer_rule_tests::declarations;

/// The message the senders move: JSON, so a `json` rule reads it joined.
const MESSAGE: &[u8] = br#"{"temp":21}"#;

/// Offer `bytes` as the message numbered 257 and move it in pieces of 4.
pub(crate) fn transfer(wire: &mut Wire, id: u64, ns: Option<u64>, bytes: &[u8]) {
    let opened = offer(id, 257, bytes.len() as u64);
    wire.put(true, ns, "demo/ctl/open", &opened);
    let count = bytes.len().div_ceil(4);
    for (index, chunk) in bytes.chunks(4).enumerate() {
        let part = piece(id, index as u64, index + 1 == count, chunk);
        wire.put(true, ns, "demo/ctl/part", &part);
    }
}

fn document(wire: &mut Wire, text: &str) -> String {
    wire.d.finish();
    let mut map = FormatMap::new();
    map.declare_all(text).expect("declarations install");
    fields_json(&wire.d, &wire.file(), None, Some(&Declarations::new(&map)))
}

pub(crate) fn member<'v>(value: &'v Json5Value, key: &str) -> Option<&'v Json5Value> {
    match value {
        Json5Value::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

pub(crate) fn word(value: Option<&Json5Value>) -> &str {
    match value {
        Some(Json5Value::String(text) | Json5Value::Number(text)) => text,
        Some(Json5Value::Null) => "null",
        _ => "-",
    }
}

/// Every `key` member anywhere in the document, in order.
pub(crate) fn all(doc: &str, key: &str) -> Vec<Json5Value> {
    fn walk(value: &Json5Value, key: &str, out: &mut Vec<Json5Value>) {
        match value {
            Json5Value::Object(entries) => {
                for (k, v) in entries {
                    if k == key {
                        out.push(v.clone());
                    }
                    walk(v, key, out);
                }
            }
            Json5Value::Array(items) => items.iter().for_each(|v| walk(v, key, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(&json5::parse(doc).expect("JSON"), key, &mut out);
    out
}

/// What `key` says in each `transfer_message` block, in order.
fn each<'b>(blocks: &'b [Json5Value], key: &str) -> Vec<&'b str> {
    blocks
        .iter()
        .map(|block| word(member(block, key)))
        .collect()
}

/// `(role, value, called)` of each number of a block.
fn roles(block: &Json5Value) -> Vec<(&str, &str, &str)> {
    let Some(Json5Value::Array(items)) = member(block, "roles") else {
        panic!("{block:?}");
    };
    items
        .iter()
        .map(|item| {
            (
                word(member(item, "role")),
                word(member(item, "value")),
                word(member(item, "called")),
            )
        })
        .collect()
}

#[test]
fn a_message_moved_over_several_keys_is_read_under_the_key_it_was_announced_by() {
    for link in LINKS {
        let mut wire = Wire::new(link, true);
        wire.put(true, None, "demo/ctl/open", &offer(7, 257, 11));
        let accepted = message(
            Class::Answer,
            &[(Role::Id, 7), (Role::Receiver, 4), (Role::Result, 20)],
        );
        wire.put(false, None, "demo/ctl/open", &accepted);
        for (index, chunk) in MESSAGE.chunks(4).enumerate() {
            let part = piece(7, index as u64, index == 2, chunk);
            wire.put(true, None, "demo/ctl/part", &part);
        }
        wire.put(true, None, "demo/other", MESSAGE);
        let text = format!("{}\ndemo/pose=json", declarations());
        let doc = document(&mut wire, &text);
        let blocks = all(&doc, "transfer_message");
        assert_eq!(
            each(&blocks, "class"),
            ["offer", "answer", "piece", "piece", "piece"],
            "{link:?}: {doc}"
        );
        assert_eq!(
            each(&blocks, "place"),
            ["null", "null", "first", "continuing", "closing"]
        );
        assert_eq!(each(&blocks, "fault"), ["null"; 5]);
        assert_eq!(
            each(&blocks, "channel"),
            ["open", "open", "pieces", "pieces", "pieces"]
        );
        assert_eq!(
            roles(&blocks[0]),
            [
                ("id", "7", "null"),
                ("sender", "3", "null"),
                ("target", "257", "demo/pose"),
                ("total", "11", "null")
            ]
        );
        assert_eq!(
            roles(&blocks[1]),
            [
                ("id", "7", "null"),
                ("receiver", "4", "null"),
                ("result", "20", "accepted")
            ]
        );
        assert_eq!(each(&blocks, "joined")[..4], ["null"; 4]);
        let joined = member(&blocks[4], "joined").expect("a message");
        let said = ["target", "target_keyexpr", "target_cause", "whole_bytes"];
        assert_eq!(
            said.map(|key| word(member(joined, key))),
            ["257", "demo/pose", "null", "11"],
            "{link:?}: {doc}"
        );
        let decode = member(joined, "payload_decode").expect("read");
        assert_eq!(word(member(decode, "state")), "decoded", "{link:?}: {doc}");
        assert_eq!(word(member(decode, "format")), "json");
        // A piece is no message of its key.
        let pieces = all(&doc, "payload_decode")
            .iter()
            .filter(|decode| word(member(decode, "state")) == "segment_piece")
            .filter(|decode| word(member(decode, "profile")) == "handover-a")
            .count();
        assert_eq!(pieces, 3, "{link:?}: {doc}");
    }
}

/// The message is judged end to end as one: the judge's verdict stands with
/// the piece that completed it, on the document and for a selector alike.
#[test]
fn the_message_is_judged_end_to_end_under_its_own_key() {
    let text = format!(
        "{}\n#prof={}\ndemo/pose=prof",
        declarations(),
        profile_text("prof", 3)
    );
    let mut map = FormatMap::new();
    map.declare_all(&text).expect("declared");
    for link in LINKS {
        let mut wire = Wire::new(link, true);
        transfer(&mut wire, 7, Some(1_000_000), &frame(1, b"one"));
        transfer(&mut wire, 8, Some(2_000_000), &frame(2, b"two"));
        let doc = document(&mut wire, &text);
        let joined: Vec<_> = all(&doc, "joined")
            .into_iter()
            .filter(|joined| matches!(joined, Json5Value::Object(_)))
            .collect();
        assert_eq!(joined.len(), 2, "{link:?}: {doc}");
        assert!(joined.iter().all(|joined| member(joined, "e2e").is_some()));
        assert_eq!(all(&doc, "e2e").len(), 2, "no piece is a frame: {doc}");

        let filter = Filter::parse("e2e == ok").expect("parses");
        let run = Declarations::new(&map);
        let doc = fields_json_where(&wire.d, &wire.file(), None, Some(&run), &filter);
        let picked = all(&doc, "selected");
        assert_eq!(
            picked.iter().filter(|w| word(Some(w)) == "yes").count(),
            1,
            "{link:?}: {doc}"
        );
    }
}

/// With no transfer rule nothing is said, and with no profile rule beside one a
/// selector's `e2e` reads every sample as no frame.
#[test]
fn what_no_rule_covers_says_nothing() {
    let mut wire = Wire::new(Link::Tcp, true);
    transfer(&mut wire, 7, None, MESSAGE);
    let doc = document(&mut wire, "demo/pose=json");
    assert!(all(&doc, "transfer_message").is_empty(), "{doc}");

    let mut map = FormatMap::new();
    map.declare_all(&declarations()).expect("declared");
    let run = Declarations::new(&map);
    let filter = Filter::parse("e2e == none").expect("parses");
    let doc = fields_json_where(&wire.d, &wire.file(), None, Some(&run), &filter);
    let words = all(&doc, "selected");
    assert!(words.iter().all(|w| word(Some(w)) != "undecided"), "{doc}");
    // Used: none of the lines is reported as having bound nothing but the
    // channel no message came on.
    assert_eq!(run.unused().len(), 1, "{:?}", run.unused());
}

/// A judge kept between calls goes on where it stopped: a message whose pieces
/// came over two calls reads as it does in a document made once.
#[test]
fn a_judge_kept_between_calls_joins_across_them() {
    let text = format!("{}\ndemo/pose=json", declarations());
    let mut map = FormatMap::new();
    map.declare_all(&text).expect("declared");
    for link in LINKS {
        let mut wire = Wire::new(link, true);
        let mut memory = crate::E2eMemory::new();
        wire.put(true, None, "demo/ctl/open", &offer(7, 257, 11));
        wire.put(true, None, "demo/ctl/part", &piece(7, 0, false, b"{\"te"));
        let early = memory
            .advance(&wire.d, &map, &text, &Numbered, None)
            .expect("judged");
        assert!(early.len() < 3 && memory.memory() > 0, "{link:?}");
        wire.put(true, None, "demo/ctl/part", &piece(7, 1, false, b"mp\":"));
        wire.put(true, None, "demo/ctl/part", &piece(7, 2, true, b"21}"));
        wire.d.finish();
        let table = memory
            .advance(&wire.d, &map, &text, &Numbered, None)
            .expect("judged");
        let whole = |run: Declarations<'_>| {
            let (file, any) = (wire.file(), Filter::any());
            fields_json_where_coordinated(&wire.d, &file, None, Some(&run), &any, &Numbered)
        };
        let kept = whole(Declarations::new(&map).reading(table));
        assert!(kept.contains("\"target_keyexpr\":\"demo/pose\""), "{kept}");
        assert_eq!(kept, whole(Declarations::new(&map)), "{link:?}");
    }
}

/// The documents the field document's pins read to reach every key of the
/// `transfer_message` block and every word of its families, over stream
/// captures for the reason `e2e_row_tests::pin_documents` gives.
pub(crate) fn pin_documents() -> Vec<String> {
    let (mut wire, text) = pin_capture();
    alloc::vec![document(&mut wire, &text)]
}

/// The values document over the same capture, for the same gates.
pub(crate) fn values_document_for_the_gates() -> String {
    let (mut wire, text) = pin_capture();
    let mut memory = (ValuesMemory::new(), crate::E2eMemory::new());
    values(&mut wire, &text, "", "1", 0, &mut memory)
}

/// The values document over `wire` for the rows after `after` that `selector`
/// picks.
fn values(
    wire: &mut Wire,
    text: &str,
    selector: &str,
    paths: &str,
    after: u64,
    memory: &mut (ValuesMemory, crate::E2eMemory),
) -> String {
    wire.d.finish();
    let filter = match selector {
        "" => Filter::any(),
        text => Filter::parse(text).expect("parses"),
    };
    field_values_since(
        &wire.d,
        &Numbered,
        ValuesAsk {
            declarations: text,
            selector,
            filter: &filter,
            asked: &of_every_message(paths),
            limit: crate::value_limit::ValueLimit::NONE,
            after_seq: after,
            through_seq: u64::MAX,
        },
        &mut memory.0,
        &mut memory.1,
        None,
    )
    .expect("a document")
}

/// What `key` says on each record of a values document, in order.
fn on_records(doc: &str, key: &str) -> Vec<Json5Value> {
    let [records] = <[Json5Value; 1]>::try_from(all(doc, "records"))
        .unwrap_or_else(|found| panic!("{} records members in {doc}", found.len()));
    let Json5Value::Array(records) = records else {
        panic!("{doc}");
    };
    records
        .iter()
        .map(|record| member(record, key).expect("a key of every record").clone())
        .collect()
}

/// The values document reads the message a transfer moved under the key it was
/// announced by, though the selector picked the pieces' key alone; the other
/// pieces have no value, and one whose target no rule reads is not written.
#[test]
fn the_values_of_a_moved_message_are_read_under_its_own_key() {
    let text = format!("{}\ndemo/pose=json", declarations());
    for link in LINKS {
        let mut wire = Wire::new(link, true);
        transfer(&mut wire, 7, None, MESSAGE);
        wire.put(true, None, "demo/pose", br#"{"temp":4}"#);
        let mut memory = (ValuesMemory::new(), crate::E2eMemory::new());
        let pieces = "key == demo/ctl/part";
        let doc = values(&mut wire, &text, pieces, "$.temp", 0, &mut memory);
        let states = on_records(&doc, "state");
        assert_eq!(
            states.iter().map(|s| word(Some(s))).collect::<Vec<_>>(),
            ["segment_piece", "segment_piece", "decoded"],
            "{link:?}: {doc}"
        );
        let keys = on_records(&doc, "keyexpr");
        assert!(keys.iter().all(|k| word(Some(k)) == "demo/ctl/part"));
        assert_eq!(word(all(&doc, "typed_value").first()), "21", "{doc}");
        let moved = on_records(&doc, "transfer_message");
        assert_eq!(each(&moved, "protocol"), ["handover-a"; 3]);
        assert_eq!(each(&moved, "id"), ["7"; 3]);
        assert_eq!(each(&moved, "place"), ["first", "continuing", "closing"]);
        assert_eq!(each(&moved, "joined")[..2], ["null"; 2]);
        let joined = member(&moved[2], "joined").expect("a message");
        let said = ["target", "target_keyexpr", "target_cause", "whole_bytes"];
        assert_eq!(
            said.map(|key| word(member(joined, key))),
            ["257", "demo/pose", "null", "11"],
            "{link:?}: {doc}"
        );

        // Every key: the sample on the message's own key is no piece.
        let doc = values(&mut wire, &text, "", "$.temp", 0, &mut memory);
        let moved = on_records(&doc, "transfer_message");
        assert_eq!(moved.len(), 4, "{link:?}: {doc}");
        assert_eq!(moved[3], Json5Value::Null);
        // No rule reads the message: its last piece was not asked about.
        let doc = values(&mut wire, &declarations(), "", "$.temp", 0, &mut memory);
        assert_eq!(on_records(&doc, "state").len(), 2, "{link:?}: {doc}");
    }
}

/// A message announced before the cursor is read on the piece that completes
/// it after, and one announced by a number no table has is told with no value.
#[test]
fn a_moved_message_is_read_after_the_cursor_passed_its_beginning() {
    let text = format!("{}\ndemo/pose=json", declarations());
    let mut wire = Wire::new(Link::Tcp, true);
    wire.put(true, None, "demo/ctl/open", &offer(7, 257, 11));
    wire.put(true, None, "demo/ctl/part", &piece(7, 0, false, b"{\"te"));
    wire.put(true, None, "demo/ctl/part", &piece(7, 1, false, b"mp\":"));
    let mut memory = (ValuesMemory::new(), crate::E2eMemory::new());
    let pieces = "key == demo/ctl/part";
    let doc = values(&mut wire, &text, pieces, "$.temp", 0, &mut memory);
    let seqs = on_records(&doc, "seq");
    let after = word(seqs.last()).parse().expect("a number");
    wire.put(true, None, "demo/ctl/part", &piece(7, 2, true, b"21}"));
    wire.put(true, None, "demo/ctl/open", &offer(8, 4660, 2));
    wire.put(true, None, "demo/ctl/part", &piece(8, 0, true, b"{}"));
    let doc = values(&mut wire, &text, pieces, "$.temp", after, &mut memory);
    let states = on_records(&doc, "state");
    assert_eq!(
        states.iter().map(|s| word(Some(s))).collect::<Vec<_>>(),
        ["decoded", "keyexpr_unresolved"],
        "{doc}"
    );
    let causes = all(&doc, "target_cause");
    assert_eq!(word(causes.last()), "target_unknown", "{doc}");
}

/// The capture the pins read, and the declarations it is read by.
fn pin_capture() -> (Wire, String) {
    const EVERY: &str = concat!(
        r#"{"name":"every","transfer":{"layouts":{"#,
        r#""control":{"protobuf":[{"name":"kind","number":1},{"name":"id","number":2},"#,
        r#"{"name":"by","number":3},{"name":"to","number":4},{"name":"about","number":5},"#,
        r#"{"name":"bytes","number":6},{"name":"cut","number":7},{"name":"lease","number":8},"#,
        r#"{"name":"word","number":9},{"name":"again","number":10},{"name":"who","number":11},"#,
        r#"{"name":"inst","number":12},{"name":"ver","number":13}]},"#,
        r#""chunk":{"record":[{"name":"id","bytes":1},{"name":"at","bytes":2},"#,
        r#"{"name":"end","bytes":1},{"name":"len","bytes":1}]}},"#,
        r#""channels":{"control":{"layout":"control","classes":{"#,
        r#""offer":{"when":{"kind":1},"roles":{"id":"id","sender":"by","receiver":"to","#,
        r#""target":"about","total":"bytes","piece_bytes":"cut","lease_ms":"lease","key":"inst","#,
        r#""version":"ver"}},"#,
        r#""answer":{"when":{"kind":2},"roles":{"id":"id","result":"word","room":"bytes","#,
        r#""retry_ms":"again"}},"#,
        r#""end":{"when":{"kind":3},"roles":{"id":"id","moved":"bytes"}},"#,
        r#""end_answer":{"when":{"kind":4},"roles":{"id":"id","result":"word"}},"#,
        r#""abort":{"when":{"kind":5},"roles":{"id":"id","initiator":"who","reason":"word"}},"#,
        r#""abort_answer":{"when":{"kind":6},"roles":{"id":"id","result":"word"}}}},"#,
        r#""pieces":{"layout":"chunk","classes":{"piece":{"roles":{"id":"id","index":"at","#,
        r#""last":"end","chunk_bytes":"len"}}}}},"#,
        r#""pieces":{"size":"first"},"results":{"accepted":1,"busy":2},"reasons":{"late":4},"#,
        r#""target":{"keys":"keys-e"},"version":1,"total_max":64}}"#
    );
    const PLAIN: &str = concat!(
        r#"{"name":"flat","transfer":{"layouts":{"chunk":{"record":[{"name":"id","bytes":1},"#,
        r#"{"name":"at","bytes":1},{"name":"size","bytes":1}]}},"channels":{"pieces":{"#,
        r#""layout":"chunk","classes":{"piece":{"roles":{"id":"id","offset":"at","#,
        r#""total":"size"}}}}},"total_max":16}}"#
    );
    let text = format!(
        "#every={EVERY}\n#flat={PLAIN}\n\
         #keys-e={{\"name\":\"keys-e\",\"keys\":{{\"5\":\"demo/pose\"}}}}\n\
         demo/ctl=every@control\ndemo/part=every@pieces\ndemo/flat=flat@pieces\n\
         demo/pose=protobuf\ndemo/flat=protobuf"
    );
    let mut wire = Wire::new(Link::Tcp, true);
    // A control message, its numbers given by their places.
    let mut say = |from_low: bool, numbers: &[u8]| {
        let mut bytes = Vec::new();
        for (number, value) in numbers.iter().enumerate() {
            bytes.extend([(number as u8 + 1) << 3, *value]);
        }
        wire.put(from_low, None, "demo/ctl", &bytes);
    };
    // The first offer states which instance it moves and the protocol's version.
    say(true, &[1, 1, 3, 4, 5, 11, 4, 100, 0, 0, 0, 2, 1]);
    say(false, &[2, 1, 0, 0, 0, 64, 0, 0, 1, 0]);
    // A busy receiver, and one whose result the protocol does not name.
    say(false, &[2, 7, 0, 0, 0, 0, 0, 0, 2, 9]);
    say(false, &[2, 8, 0, 0, 0, 0, 0, 0, 3, 0]);
    say(true, &[3, 1, 0, 0, 0, 11]);
    say(false, &[4, 1, 0, 0, 0, 0, 0, 0, 1]);
    say(true, &[5, 2, 0, 0, 0, 0, 0, 0, 4, 0, 1]);
    say(false, &[6, 2, 0, 0, 0, 0, 0, 0, 1]);
    // None of its classes, an offer of nothing and one of too much.
    say(true, &[9]);
    say(true, &[1, 9, 3, 4, 5, 0]);
    say(true, &[1, 9, 3, 4, 5, 65]);
    // One offered anew over the same open.
    say(true, &[1, 3, 3, 4, 6, 11]);
    say(true, &[1, 4, 3, 4, 5, 8]);
    wire.put(true, None, "demo/ctl", &[0x07]);
    let mut part = |id: u8, at: u8, end: u8, chunk: &[u8]| {
        let mut bytes = alloc::vec![id, 0, at, end, chunk.len() as u8];
        bytes.extend_from_slice(chunk);
        wire.put(true, None, "demo/part", &bytes);
    };
    // Every place, the gap of one out of its turn, and the target's key.
    part(1, 0, 0, b"0123");
    part(1, 2, 1, b"89A");
    part(1, 1, 0, b"4567");
    part(1, 0, 0, b"0123");
    // A number the table has no key for, and one nothing announced.
    part(3, 0, 1, b"0123456789A");
    part(5, 0, 1, b"whole");
    // What is wrong with the others.
    part(4, 1, 0, b"0123");
    part(4, 0, 0, b"");
    part(4, 0, 1, b"0123");
    part(4, 0, 0, b"0123");
    part(4, 1, 0, b"45678");
    part(4, 2, 1, b"8");
    wire.put(true, None, "demo/part", &[4, 0, 1, 0, 9, b'4']);
    wire.put(true, None, "demo/part", &[4]);
    wire.put(true, None, "demo/ctl", &[8, 1, 16, 4, 48, 9]);
    // The key of a message that names no target.
    wire.put(true, None, "demo/flat", &[1, 0, 2, b'a', b'b']);
    (wire, text)
}

/// What `key` says in `block`, a boolean by its word.
fn says(block: &Json5Value, key: &str) -> String {
    match member(block, key) {
        Some(Json5Value::Bool(said)) => format!("{said}"),
        said => String::from(word(said)),
    }
}

/// The two halves of an id stand apart, and each message says whether its
/// transfer's offer came before it and which key its message is read under.
#[test]
fn a_message_says_the_halves_of_its_id_and_whether_its_offer_was_seen() {
    let counted = r#""id":{"lsb":0,"width":24},"pieces":{"size""#;
    let text = declarations().replace(r#""pieces":{"size""#, counted);
    for link in LINKS {
        let mut wire = Wire::new(link, true);
        let id = 0x0A00_0007;
        let accepted = message(
            Class::Answer,
            &[(Role::Id, id), (Role::Receiver, 4), (Role::Result, 20)],
        );
        // The first piece and the first answer come before any offer is seen.
        wire.put(true, None, "demo/ctl/part", &piece(id, 0, false, b"{\"te"));
        wire.put(false, None, "demo/ctl/open", &accepted);
        wire.put(
            true,
            None,
            "demo/ctl/stop",
            &message(Class::End, &[(Role::Id, 9)]),
        );
        wire.put(true, None, "demo/ctl/open", &offer(id + 1, 257, 11));
        wire.put(
            true,
            None,
            "demo/ctl/part",
            &piece(id + 1, 0, false, b"{\"te"),
        );
        wire.put(true, None, "demo/ctl/open", &offer(id + 2, 999, 11));
        let doc = document(&mut wire, &text);
        let blocks = all(&doc, "transfer_message");
        let said = |key: &str| -> Vec<String> { blocks.iter().map(|b| says(b, key)).collect() };
        assert_eq!(said("id_count"), ["7", "7", "9", "8", "8", "9"], "{doc}");
        assert_eq!(
            said("id_sender"),
            ["10", "10", "0", "10", "10", "10"],
            "{link:?}: {doc}"
        );
        assert_eq!(
            said("offer_seen"),
            ["false", "false", "false", "true", "true", "true"]
        );
        assert_eq!(
            said("target_keyexpr"),
            ["null", "null", "null", "demo/pose", "demo/pose", "null"]
        );
        assert_eq!(
            said("target_cause"),
            [
                "unannounced",
                "unannounced",
                "unannounced",
                "null",
                "null",
                "target_unknown"
            ]
        );
    }
}

/// An id the protocol counts whole leaves its sender no bits, a protocol with
/// no offer has none to see, and one with no table of targets no key to name.
#[test]
fn what_a_protocol_does_not_have_is_null() {
    let flat = concat!(
        r##"#flat={"name":"flat","transfer":{"layouts":{"chunk":{"record":["##,
        r#"{"name":"id","bytes":1},{"name":"at","bytes":1},{"name":"size","bytes":1}]}},"#,
        r#""channels":{"pieces":{"layout":"chunk","classes":{"piece":{"roles":{"id":"id","#,
        r#""offset":"at","total":"size"}}}}},"total_max":16}}"#,
        "\ndemo/flat=flat@pieces"
    );
    let mut wire = Wire::new(Link::Tcp, true);
    wire.put(true, None, "demo/flat", &[5, 0, 2, b'a']);
    wire.put(true, None, "demo/flat", &[5]);
    let doc = document(&mut wire, flat);
    let blocks = all(&doc, "transfer_message");
    let keys = [
        "class",
        "id_count",
        "id_sender",
        "offer_seen",
        "answered_as",
        "target_keyexpr",
        "target_cause",
    ];
    let first = keys.map(|key| says(&blocks[0], key));
    assert_eq!(
        first,
        ["piece", "5", "null", "null", "null", "null", "null"],
        "{doc}"
    );
    // A payload that is no message of its channel says none of it.
    assert_eq!(keys.map(|key| says(&blocks[1], key)), ["null"; 7], "{doc}");
}

/// A receiver's word comes to one of three, whatever the protocol calls it: a
/// result it has no name for takes nothing.
#[test]
fn an_answer_comes_to_one_of_three_words() {
    let mut wire = Wire::new(Link::Tcp, true);
    wire.put(true, None, "demo/ctl/open", &offer(7, 257, 11));
    for result in [20, 30, 40] {
        let answer = message(
            Class::Answer,
            &[(Role::Id, 7), (Role::Receiver, 4), (Role::Result, result)],
        );
        wire.put(false, None, "demo/ctl/open", &answer);
    }
    let doc = document(&mut wire, &declarations());
    let blocks = all(&doc, "transfer_message");
    let words: Vec<String> = blocks.iter().map(|b| says(b, "answered_as")).collect();
    assert_eq!(words, ["null", "accepted", "busy", "refused"], "{doc}");
    assert_eq!(roles(&blocks[3])[2], ("result", "40", "null"));
}

#[test]
fn the_pin_document_reaches_every_word() {
    let doc = &pin_documents()[0];
    let blocks = all(doc, "transfer_message");
    let reached = |key: &str| {
        let mut words: Vec<&str> = each(&blocks, key)
            .into_iter()
            .filter(|word| *word != "null")
            .collect();
        words.sort_unstable();
        words.dedup();
        words
    };
    let sorted = |words: &[&'static str]| {
        let mut words = words.to_vec();
        words.sort_unstable();
        words
    };
    assert_eq!(
        reached("class"),
        sorted(&Class::ALL.map(Class::word)),
        "{doc}"
    );
    assert_eq!(
        reached("answered_as"),
        sorted(&crate::transfer_protocol::Answered::ALL.map(|answered| answered.word())),
        "{doc}"
    );
    assert_eq!(
        reached("place"),
        sorted(&crate::segment_chain::Place::ALL.map(|place| place.word())),
        "{doc}"
    );
    assert_eq!(
        reached("fault"),
        sorted(&crate::transfer_ledger::Fault::ALL.map(|fault| fault.word())),
        "{doc}"
    );
    let mut said: Vec<&str> = blocks
        .iter()
        .flat_map(|block| roles(block).into_iter().map(|(role, _, _)| role))
        .collect();
    said.sort_unstable();
    said.dedup();
    assert_eq!(said, sorted(&Role::ALL.map(Role::word)), "{doc}");
    let mut causes: Vec<String> = all(doc, "target_cause")
        .iter()
        .map(|cause| String::from(word(Some(cause))))
        .collect();
    causes.sort_unstable();
    causes.dedup();
    assert_eq!(causes, ["null", "target_unknown", "unannounced"], "{doc}");
    assert!(
        all(doc, "ended_transfers")
            .iter()
            .any(|ended| matches!(ended, Json5Value::Array(items) if !items.is_empty())),
        "{doc}"
    );
}
