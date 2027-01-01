// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the documents say of rows read by their fronts is what they say of rows
//! read whole: the walks that read no more of a payload than they show
//! ([`crate::front`]) against the same walks made to read all of every row.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::e2e_row_tests::{Wire, LINKS};
use crate::field_values::{field_values_since, of_every_message, ValuesAsk, ValuesMemory};
use crate::field_values_tests::{as_begun, Numbered};
use crate::fields_json::{fields_json_since_remembering_progress, FieldsMemory, Since, Trees};
use crate::filter::Filter;
use crate::front::small_heads::with_head;
use crate::payload::formats::FormatMap;
use crate::value_limit::ValueLimit;
use crate::Dissection;

/// A head no row runs past: every row is read whole.
const WHOLE: usize = usize::MAX;

/// Declarations that read any payload, the fixtures' being whatever they are: a
/// decoder that refuses one says so at the same byte. All but the second go
/// through a payload in pieces.
const READINGS: [&str; 6] = [
    "**=text",
    "**=protobuf",
    "#@any.proto=\"syntax = \\\"proto3\\\"; package syn; message Any { Any any = 1; bytes data = 2; string text = 3; uint32 number = 4; }\"\n**=protobuf@syn.Any",
    "#@syn_msgs/msg/Any.msg=\"uint8 id\\nuint8[] data\"\n**=cdr@syn_msgs/msg/Any",
    "#record=id:u8,data:rest\n**=record",
    "**=cbor",
];

fn row_facts(d: &Dissection, file: &[u8], text: Option<&str>, limit: u64) -> String {
    let mut map = FormatMap::new();
    if let Some(text) = text {
        map.declare_all(text).expect("the declarations install");
    }
    map.limit_values(ValueLimit::at_most(limit));
    fields_json_since_remembering_progress(
        d,
        file,
        text.map(|_| &map),
        text.unwrap_or_default(),
        &Numbered,
        Since {
            after_seq: 0,
            through_seq: u64::MAX,
        },
        &mut FieldsMemory::with_trees(Trees::Left),
        None,
    )
    .expect("nothing stops the call")
}

fn values(
    d: &Dissection,
    memory: &mut ValuesMemory,
    text: &str,
    paths: &str,
    limit: u64,
) -> String {
    let any = Filter::any();
    field_values_since(
        d,
        &Numbered,
        ValuesAsk {
            declarations: text,
            selector: "",
            filter: &any,
            asked: &of_every_message(paths),
            limit: ValueLimit::at_most(limit),
            after_seq: 0,
            through_seq: u64::MAX,
        },
        memory,
        &mut crate::E2eMemory::new(),
        None,
    )
    .expect("a document")
}

/// Every document that reads the rows of `d`, by name: under no selector and
/// under one of each kind a front must serve, a payload's length and its bytes
/// among them, and at limits that keep nothing, a little and all of a value.
fn documents(d: &Dissection, file: &[u8]) -> Vec<(String, String)> {
    let mut said = Vec::new();
    for selector in [
        "bytes > 2",
        "kind == put or kind == reply",
        "value == 0x00ff",
    ] {
        let filter = Filter::parse(selector).expect("a selector");
        said.push((
            format!("census of {selector}"),
            crate::census_json::census_json_where(d, &filter),
        ));
        said.push((
            format!("selection of {selector}"),
            crate::selection_json::selection_json_where_coordinated(d, &filter, None, &Numbered),
        ));
    }
    said.push(("rows".to_string(), row_facts(d, file, None, 0)));
    for text in READINGS {
        // A shorter limit is each decoder's own test's, at every byte.
        for limit in [0, 40] {
            said.push((
                format!("rows by {text} within {limit}"),
                row_facts(d, file, Some(text), limit),
            ));
            said.push((
                format!("values by {text} within {limit}"),
                values(d, &mut ValuesMemory::new(), text, "$\n1\n2", limit),
            ));
        }
    }
    said
}

/// `by_fronts` is `whole`; the first place it is not, otherwise.
fn assert_says(by_fronts: &str, whole: &str, what: &str) {
    if by_fronts == whole {
        return;
    }
    let same = by_fronts
        .bytes()
        .zip(whole.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let around = |text: &str| -> String {
        let bytes = text.as_bytes();
        let shown = &bytes[same.saturating_sub(200)..bytes.len().min(same + 300)];
        String::from_utf8_lossy(shown).into_owned()
    };
    panic!(
        "{what}:\nby fronts: {}\nwhole: {}",
        around(by_fronts),
        around(whole)
    );
}

/// Hold every document of `d`, whose packets are `file`'s, to what it says with
/// every row read whole, and answer how many rows the fronts cut.
pub(crate) fn assert_documents_read_by_fronts(what: &str, d: &Dissection, file: &[u8]) -> usize {
    let whole = with_head(WHOLE, || documents(d, file));
    let mut cut = 0usize;
    // Heads that end in the fields before a payload, at it and past it.
    for head in [0, 26, 80] {
        with_head(head, || {
            for ((name, by_fronts), (_, whole)) in documents(d, file).iter().zip(&whole) {
                assert_says(
                    by_fronts,
                    whole,
                    &format!("{what}: the {name}, {head} bytes in"),
                );
            }
            cut += d
                .message_lists()
                .flat_map(|(_, list)| list.by_front(crate::front::reach(1)).iter())
                .filter(|row| row.payload_unread > 0)
                .count();
        });
    }
    cut
}

/// A conversation of small samples and one large: `length` bytes of text.
fn a_large_text(link: crate::e2e_row_tests::Link, length: usize) -> Wire {
    let mut wire = Wire::new(link, true);
    wire.put(true, None, "demo/a", b"small");
    let large: Vec<u8> = (0..length).map(|at| b'a' + (at % 26) as u8).collect();
    wire.put(true, None, "demo/a", &large);
    wire.put(true, None, "demo/b", b"small again");
    wire.d.finish();
    wire
}

/// At the head the documents are read by, and not one a test chose.
#[test]
fn a_large_payload_is_read_by_its_front_and_says_what_it_says_whole() {
    for link in LINKS {
        let wire = a_large_text(link, 9000);
        let file = wire.file();
        let whole = with_head(WHOLE, || documents(&wire.d, &file));
        for ((name, by_fronts), (_, whole)) in documents(&wire.d, &file).iter().zip(&whole) {
            assert_says(by_fronts, whole, &format!("{link:?}: the {name}"));
        }
        let cut: Vec<usize> = wire
            .d
            .message_lists()
            .flat_map(|(_, list)| list.by_front(crate::front::reach(5)).iter())
            .map(|row| row.payload_unread)
            .filter(|&unread| unread > 0)
            .collect();
        assert_eq!(cut, [9000 - 5], "{link:?}");
    }
}

/// The payloads a memory keeps the first bytes of are read on from their rows,
/// so a call under a larger limit, or none, continues the walk of one under a
/// smaller.
#[test]
fn a_values_memory_answers_a_larger_limit_from_what_it_kept_under_a_smaller() {
    for link in LINKS {
        let wire = a_large_text(link, 9000);
        let mut memory = ValuesMemory::new();
        let mut kept = 0;
        for limit in [3, 40, 8999, 9000, 0] {
            let doc = values(&wire.d, &mut memory, "demo/**=text", "$", limit);
            let fresh = with_head(WHOLE, || {
                values(
                    &wire.d,
                    &mut ValuesMemory::new(),
                    "demo/**=text",
                    "$",
                    limit,
                )
            });
            assert_eq!(as_begun(&doc), fresh, "{link:?} within {limit}");
            if limit == 3 {
                kept = memory.memory();
            }
        }
        assert_eq!(memory.stats().restarts, 1, "{link:?}: one walk");
        assert_eq!(memory.memory(), kept, "{link:?}: nothing more is kept");
        assert!(kept < 9000, "{link:?}: {kept} bytes for a payload of 9000");
    }
}

/// The first bytes a walk took are said after the row's body is let go of; a
/// larger limit asks the row for the rest, and says it is gone.
#[test]
fn a_payload_let_go_of_answers_within_what_was_kept_and_no_further() {
    let mut wire = Wire::new(LINKS[0], true);
    let large = alloc::vec![b'a'; 9000];
    wire.put(true, None, "demo/a", &large);
    let mut memory = ValuesMemory::new();
    let kept = values(&wire.d, &mut memory, "demo/a=text", "$", 3);
    assert!(kept.contains("\"typed_value\":\"aaa\""), "{kept}");
    wire.d.limits.stream_bytes_total = Some(1);
    for _ in 0..4 {
        wire.put(true, None, "demo/b", b"later");
    }
    let again = values(&wire.d, &mut memory, "demo/a=text", "$", 3);
    assert!(again.contains("\"typed_value\":\"aaa\""), "{again}");
    assert!(again.contains("\"whole_bytes\":9000"), "{again}");
    let more = values(&wire.d, &mut memory, "demo/a=text", "$", 40);
    assert!(more.contains("\"state\":\"retired\""), "{more}");
    assert!(!more.contains("aaa"), "{more}");
    let fewer = values(&wire.d, &mut memory, "demo/a=text", "$", 2);
    assert!(fewer.contains("\"typed_value\":\"aa\""), "{fewer}");
}
