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
use crate::fields_json::{fields_json, fields_json_where};
use crate::filter::Filter;
use crate::payload::formats::FormatMap;
use crate::payload_decode::Declarations;
use crate::transfer_ledger_tests::{message, offer, piece};
use crate::transfer_protocol::{Class, Role};
use crate::transfer_rule_tests::declarations;

/// The message the senders move: JSON, so a `json` rule reads it joined.
const MESSAGE: &[u8] = br#"{"temp":21}"#;

/// Offer `bytes` as the message numbered 257 and move it in pieces of 4.
fn transfer(wire: &mut Wire, id: u64, ns: Option<u64>, bytes: &[u8]) {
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
        let early = memory.advance(&wire.d, &map, &text, None).expect("judged");
        assert!(early.len() < 3 && memory.memory() > 0, "{link:?}");
        wire.put(true, None, "demo/ctl/part", &piece(7, 1, false, b"mp\":"));
        wire.put(true, None, "demo/ctl/part", &piece(7, 2, true, b"21}"));
        wire.d.finish();
        let table = memory.advance(&wire.d, &map, &text, None).expect("judged");
        let run = Declarations::new(&map).reading(table);
        let kept = fields_json(&wire.d, &wire.file(), None, Some(&run));
        assert!(kept.contains("\"target_keyexpr\":\"demo/pose\""), "{kept}");
        assert_eq!(kept, document(&mut wire, &text), "{link:?}");
    }
}

/// The documents the field document's pins read to reach every key of the
/// `transfer_message` block and every word of its families, over stream
/// captures for the reason `e2e_row_tests::pin_documents` gives.
pub(crate) fn pin_documents() -> Vec<String> {
    const EVERY: &str = concat!(
        r#"{"name":"every","transfer":{"layouts":{"#,
        r#""control":{"protobuf":[{"name":"kind","number":1},{"name":"id","number":2},"#,
        r#"{"name":"by","number":3},{"name":"to","number":4},{"name":"about","number":5},"#,
        r#"{"name":"bytes","number":6},{"name":"cut","number":7},{"name":"lease","number":8},"#,
        r#"{"name":"word","number":9},{"name":"again","number":10},{"name":"who","number":11}]},"#,
        r#""chunk":{"record":[{"name":"id","bytes":1},{"name":"at","bytes":2},"#,
        r#"{"name":"end","bytes":1},{"name":"len","bytes":1}]}},"#,
        r#""channels":{"control":{"layout":"control","classes":{"#,
        r#""offer":{"when":{"kind":1},"roles":{"id":"id","sender":"by","receiver":"to","#,
        r#""target":"about","total":"bytes","piece_bytes":"cut","lease_ms":"lease"}},"#,
        r#""answer":{"when":{"kind":2},"roles":{"id":"id","result":"word","room":"bytes","#,
        r#""retry_ms":"again"}},"#,
        r#""end":{"when":{"kind":3},"roles":{"id":"id","moved":"bytes"}},"#,
        r#""end_answer":{"when":{"kind":4},"roles":{"id":"id","result":"word"}},"#,
        r#""abort":{"when":{"kind":5},"roles":{"id":"id","initiator":"who","reason":"word"}},"#,
        r#""abort_answer":{"when":{"kind":6},"roles":{"id":"id","result":"word"}}}},"#,
        r#""pieces":{"layout":"chunk","classes":{"piece":{"roles":{"id":"id","index":"at","#,
        r#""last":"end","chunk_bytes":"len"}}}}},"#,
        r#""pieces":{"size":"first"},"results":{"accepted":1},"reasons":{"late":4},"#,
        r#""target":{"keys":"keys-e"},"total_max":64}}"#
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
    say(true, &[1, 1, 3, 4, 5, 11, 4, 100]);
    say(false, &[2, 1, 0, 0, 0, 64, 0, 0, 1, 0]);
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
    alloc::vec![document(&mut wire, &text)]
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
