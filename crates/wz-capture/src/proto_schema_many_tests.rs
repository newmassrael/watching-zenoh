// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of [`crate::proto_schema::declarations_from_proto_many`] and its
//! document: one text for many pairs is what the one-pair function writes for
//! each, the files are read once, and a refused pair costs the others nothing.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::payload::formats::{FormatMap, PayloadField};
use crate::proto_encode::encode_message;
use crate::proto_schema::{
    declarations_from_proto, declarations_from_proto_many, readings, ProtoBinding,
    ProtoBindingDeclarations, ProtoDiagnostic, ProtoFile, MAX_DECLARATIONS,
};
use crate::proto_schema_json::declarations_from_proto_many_json;

const ROOT: &str = r#"syntax = "proto3";
package app;
import "unit.proto";
message Pose { sint32 x = 1; unit.Stamp at = 2; repeated int32 samples = 3; }
message Speed { double value = 1; map<string, unit.Stamp> by_tag = 4; }
message Loop {
  int32 id = 1;
  Loop next = 2;
}
enum Gear { GEAR_UNSPECIFIED = 0; }
"#;

const UNIT: &str = r#"syntax = "proto3";
package unit;
message Stamp { int64 secs = 1; string zone = 2; }
"#;

fn files<'a>(list: &[(&'a str, &'a str)]) -> Vec<ProtoFile<'a>> {
    list.iter()
        .map(|(name, text)| ProtoFile {
            name,
            text: text.as_bytes(),
        })
        .collect()
}

fn schema() -> Vec<ProtoFile<'static>> {
    files(&[("app.proto", ROOT), ("unit.proto", UNIT)])
}

fn pairs<'a>(list: &[(&'a str, &'a str)]) -> Vec<ProtoBinding<'a>> {
    list.iter()
        .map(|&(key_pattern, root_message)| ProtoBinding {
            key_pattern,
            root_message,
        })
        .collect()
}

fn many(list: &[(&str, &str)]) -> ProtoBindingDeclarations {
    declarations_from_proto_many(&pairs(list), &schema(), 0).expect("the schema reads")
}

/// What the one-pair function says about one pair of the same schema.
fn alone(key: &str, root: &str) -> Result<String, ProtoDiagnostic> {
    declarations_from_proto(key, root, &schema(), 0).map(|d| d.text)
}

fn map_of(text: &str) -> FormatMap<'static> {
    let mut map = FormatMap::new();
    map.declare_all(text).expect("the declarations install");
    map
}

/// The file lines of a text and the rest of it.
fn split(text: &str) -> (Vec<&str>, Vec<&str>) {
    text.lines().partition(|l| l.starts_with("#@"))
}

/// A payload on `key` as a capture's reader shows it: decoded by the rule that
/// covers the key, each field under the name the declarations give it first and
/// the decoder's own otherwise.
fn read(map: &FormatMap<'_>, key: &str, payload: &[u8]) -> Vec<PayloadField> {
    let (_, format) = map.for_keyexpr(key).expect("a rule covers the key");
    let mut fields = format.decode(payload).expect("the payload decodes");
    for field in &mut fields {
        if let Some((_, name)) = map.field_name(key, &field.path) {
            field.name = Some(name.to_string());
        }
    }
    fields
}

/// A schema of `count` messages, each with a field of its own name, a message
/// of the imported file and a nested message.
fn large(count: usize) -> String {
    let mut text = String::from("syntax = \"proto3\";\npackage big;\nimport \"unit.proto\";\n");
    for i in 0..count {
        text.push_str(&format!(
            "// What the {i}-th message of the database says.\n\
             message M{i} {{\n  int32 value_{i} = 1;\n  unit.Stamp at = 2;\n  \
             repeated double samples = 3;\n  Inner inner = 4;\n  \
             message Inner {{ string label = 1; bool valid = 2; }}\n}}\n"
        ));
    }
    text
}

#[test]
fn the_files_are_read_once_however_many_pairs_there_are() {
    const MESSAGES: usize = 1200;
    let text = large(MESSAGES);
    let files = files(&[("big.proto", &text), ("unit.proto", UNIT)]);
    let names: Vec<(String, String)> = (0..MESSAGES)
        .map(|i| (format!("db/key{i}"), format!("big.M{i}")))
        .collect();
    let all: Vec<(&str, &str)> = names
        .iter()
        .map(|(key, root)| (key.as_str(), root.as_str()))
        .collect();

    for count in [0, 1, 2, MESSAGES] {
        let (read, out) = readings::during(|| {
            declarations_from_proto_many(&pairs(&all[..count]), &files, 0).expect("declares")
        });
        assert_eq!(read, 1, "{count} pairs");
        assert_eq!(out.refused, []);
    }
    // The control: the count is of readings, and one call a pair reads once a
    // call.
    let (read, _) = readings::during(|| {
        for (key, root) in &all[..3] {
            declarations_from_proto(key, root, &files, 0).expect("declares");
        }
    });
    assert_eq!(read, 3);

    let out = declarations_from_proto_many(&pairs(&all), &files, 0).expect("declares");
    let (schema, rest) = split(&out.text);
    assert_eq!(schema.len(), 2, "each file once");
    // A rule, and the names of eight paths.
    assert_eq!(rest.len(), MESSAGES * 9);
    assert_eq!(out.installed, 2 + MESSAGES * 9);
    // The text stays the size of the schema and the lines, not a schema a pair.
    let lines: usize = rest.iter().map(|l| l.len() + 1).sum();
    assert_eq!(
        out.text.len(),
        lines + schema.iter().map(|l| l.len() + 1).sum::<usize>()
    );

    // And the text installs with one reading, counting what was promised.
    let mut map = FormatMap::new();
    let (read, installed) = readings::during(|| map.declare_all(&out.text));
    assert_eq!((read, installed.expect("installs")), (1, out.installed));
}

#[test]
fn the_text_is_the_texts_of_the_pairs_with_each_file_once() {
    let list = [
        ("demo/pose", "app.Pose"),
        ("demo/speed:a", "app.Speed"),
        ("demo/again", "app.Pose"),
        ("demo/stamp", "unit.Stamp"),
    ];
    let out = many(&list);
    assert_eq!(out.refused, []);

    let mut want = String::new();
    for (at, (key, root)) in list.iter().enumerate() {
        let text = alone(key, root).expect("declares");
        for line in text.lines() {
            if at == 0 || !line.starts_with("#@") {
                want.push_str(line);
                want.push('\n');
            }
        }
    }
    assert_eq!(out.text, want);
    assert_eq!(out.installed, want.lines().count());
    // Parsed by the installer it is for, and reported back line for line.
    assert_eq!(
        map_of(&out.text).declarations().len(),
        out.installed,
        "every line is a declaration of its own"
    );
}

#[test]
fn a_payload_reads_the_same_from_one_text_as_from_the_pairs_own() {
    let cases = [
        (
            "demo/pose",
            "app.Pose",
            r#"{"x": -3, "at": {"secs": "9007199254740993", "zone": "UTC"}, "samples": [1, 300]}"#,
        ),
        (
            "demo/speed",
            "app.Speed",
            r#"{"value": 0.5, "by_tag": {"a": {"secs": 7}}}"#,
        ),
        ("demo/stamp", "unit.Stamp", r#"{"secs": -1, "zone": "x"}"#),
    ];
    let list: Vec<(&str, &str)> = cases.iter().map(|&(key, root, _)| (key, root)).collect();
    let together = map_of(&many(&list).text);
    for (key, root, values) in cases {
        let payload = encode_message(root, &schema(), 0, values).expect("the writer builds it");
        let own = read(&map_of(&alone(key, root).expect("declares")), key, &payload);
        assert!(own.iter().all(|f| f.name.is_some()), "{key}: {own:?}");
        assert!(own.len() >= 2, "{key}: {own:?}");
        assert_eq!(read(&together, key, &payload), own, "{key}");
    }
}

#[test]
fn a_refused_pair_is_named_with_its_place_and_the_others_are_declared() {
    let list = [
        ("demo/pose", "app.Pose"),
        ("demo/loop", "app.Loop"),
        ("demo/missing", "app.Nothing"),
        ("demo/gear", "app.Gear"),
        ("/leading", "app.Pose"),
        ("", "app.Pose"),
        ("demo/a\nb", "app.Pose"),
        ("demo/speed", "app.Speed"),
    ];
    let out = many(&list);
    assert_eq!(
        out.text,
        many(&[("demo/pose", "app.Pose"), ("demo/speed", "app.Speed")]).text,
        "nothing of a refused pair is left in the text"
    );
    assert_eq!(out.installed, out.text.lines().count());

    let refused: Vec<usize> = out.refused.iter().map(|r| r.index).collect();
    assert_eq!(refused, [1, 2, 3, 4, 5, 6]);
    // Each is refused with the words and the place it is refused with alone.
    for row in &out.refused {
        let (key, root) = list[row.index];
        assert_eq!(Err(&row.why), alone(key, root).as_ref(), "{key} {root}");
    }
    let place = |at: usize| {
        let why = &out.refused[at].why;
        (why.file.as_deref(), why.line, why.column)
    };
    assert_eq!(place(0), (Some("app.proto"), Some(8), Some(3)), "a cycle");
    assert_eq!(place(1), (Some("app.proto"), None, None), "no such message");
    assert_eq!(place(2), (Some("app.proto"), None, None), "an enum");
    assert_eq!(place(3), (None, None, None), "a key no rule can hold");
}

#[test]
fn a_key_pattern_is_declared_by_the_first_pair_that_can_declare_it() {
    // The first pair of the key is refused, so the second declares it; the
    // third and the fourth come after a pair that did, whatever they name.
    let out = many(&[
        ("demo/pose", "app.Nothing"),
        ("demo/pose", "app.Pose"),
        ("demo/pose", "app.Speed"),
        ("demo/pose", "app.Pose"),
        ("demo/other", "app.Speed"),
    ]);
    assert_eq!(
        out.text,
        many(&[("demo/pose", "app.Pose"), ("demo/other", "app.Speed")]).text
    );
    let refused: Vec<usize> = out.refused.iter().map(|r| r.index).collect();
    assert_eq!(refused, [0, 2, 3]);
    for row in &out.refused[1..] {
        assert!(row.why.reason.contains("pair 1 of the list"), "{}", row.why);
        assert!(row.why.reason.contains("`demo/pose`"), "{}", row.why);
        assert_eq!(row.why.file, None);
    }
    // A name of the second message cannot reach a field the first has not.
    let map = map_of(&out.text);
    assert_eq!(map.field_name("demo/pose", "4"), None);
    assert!(map.field_name("demo/other", "4").is_some());
}

#[cfg(feature = "filter-wildcards")]
#[test]
fn of_two_patterns_that_overlap_the_first_in_the_list_reads_the_key() {
    let wide = ("demo/**", "app.Speed");
    let narrow = ("demo/pose", "app.Pose");
    let payload = encode_message("app.Pose", &schema(), 0, r#"{"x": -3}"#).expect("built");

    let out = many(&[narrow, wide]);
    assert_eq!(out.refused, [], "both are declared");
    let map = map_of(&out.text);
    let own = map_of(&alone(narrow.0, narrow.1).expect("declares"));
    assert_eq!(
        read(&map, "demo/pose", &payload),
        read(&own, "demo/pose", &payload)
    );
    assert_eq!(
        map.matching_rule("demo/else").map(|m| m.rule.index),
        Some(1),
        "the wider one reads the rest"
    );

    let out = many(&[wide, narrow]);
    assert_eq!(out.refused, []);
    let map = map_of(&out.text);
    assert_eq!(
        map.matching_rule("demo/pose").map(|m| m.rule.index),
        Some(0),
        "the wider one is first and covers it"
    );
    assert_eq!(
        map.field_name("demo/pose", "1").map(|(_, name)| name),
        Some("value")
    );
}

#[test]
fn a_list_with_nothing_to_declare_is_an_empty_text_and_still_reads_the_files() {
    let nothing = ProtoBindingDeclarations {
        text: String::new(),
        installed: 0,
        refused: Vec::new(),
    };
    assert_eq!(many(&[]), nothing);

    let out = many(&[("demo/a", "app.Nothing"), ("demo/b", "app.Gear")]);
    assert_eq!((out.text.as_str(), out.installed), ("", 0));
    assert_eq!(out.refused.len(), 2);

    let broken = files(&[("a.proto", "syntax = \"proto3\";\nmessage {}\n")]);
    let why = declarations_from_proto_many(&[], &broken, 0).expect_err("the file is refused");
    assert_eq!((why.file.as_deref(), why.line), (Some("a.proto"), Some(2)));
}

#[test]
fn what_no_pair_can_be_declared_without_refuses_the_whole_list() {
    let list = pairs(&[("demo/pose", "app.Pose"), ("demo/x", "app.Nothing")]);
    let refused = |files: &[ProtoFile<'_>], root_file: usize| {
        declarations_from_proto_many(&list, files, root_file).expect_err("refused")
    };

    // A missing import, at its statement.
    let why = refused(&files(&[("app.proto", ROOT)]), 0);
    assert_eq!(
        (why.file.as_deref(), why.line, why.column),
        (Some("app.proto"), Some(3), Some(1))
    );
    let why = refused(&schema(), 2);
    assert!(why.reason.contains("root file index"), "{why}");

    // A file name a declaration line cannot carry, which the one-pair function
    // refuses in the same words.
    for (name, says) in [
        ("a\nb.proto", "line break"),
        ("pkg/msg/Pose.msg", "ROS 2 interface definition"),
        ("", "a file name cannot be declared"),
    ] {
        let list = files(&[(
            name,
            "syntax = \"proto3\";\npackage app;\nmessage Pose {}\n",
        )]);
        let why = refused(&list, 0);
        assert!(why.reason.contains(says), "{name:?}: {why}");
        assert_eq!(
            declarations_from_proto("demo/pose", "app.Pose", &list, 0),
            Err(why)
        );
    }
}

#[test]
fn the_line_budget_is_each_pairs_own() {
    // Two messages the budget holds one of, and one it does not hold.
    let wide = MAX_DECLARATIONS / 2 + 1;
    let mut text = String::from("syntax = \"proto3\";\n");
    for (name, fields) in [("Wide", wide), ("TooWide", MAX_DECLARATIONS - 1)] {
        text.push_str(&format!("message {name} {{\n"));
        for i in 1..=fields {
            text.push_str(&format!("  int32 f{i} = {i};\n"));
        }
        text.push_str("}\n");
    }
    let files = files(&[("wide.proto", &text)]);
    let list = pairs(&[("k/a", "Wide"), ("k/b", "TooWide"), ("k/c", "Wide")]);
    let out = declarations_from_proto_many(&list, &files, 0).expect("declares");
    assert_eq!(out.installed, 1 + 2 * (1 + wide));
    assert!(out.installed > MAX_DECLARATIONS);
    assert_eq!(out.refused.len(), 1);
    assert_eq!(out.refused[0].index, 1);
    assert_eq!(
        Err(&out.refused[0].why),
        declarations_from_proto("k/b", "TooWide", &files, 0).as_ref()
    );
}

#[test]
fn the_document_carries_the_text_the_count_and_a_row_a_refused_pair() {
    let head = crate::doc_revision::envelope(crate::doc_revision::DECLARATIONS_FROM_PROTO_MANY);
    let list = [("demo/pose", "app.Pose"), ("demo/loop", "app.Loop")];
    let out = many(&list);
    let mut want = format!("{{{head},\"ok\":true,\"declarations\":");
    wz_session_core::json::escape_into(&out.text, &mut want);
    want.push_str(&format!(
        ",\"installed\":{},\"refused\":[{{\"pair\":1,\"file\":\"app.proto\",\"line\":8,\
         \"column\":3,\"reason\":",
        out.installed
    ));
    wz_session_core::json::escape_into(&out.refused[0].why.reason, &mut want);
    want.push_str(",\"message\":");
    wz_session_core::json::escape_into(&out.refused[0].why.to_string(), &mut want);
    want.push_str("}]}");
    assert_eq!(
        declarations_from_proto_many_json(&pairs(&list), &schema(), 0),
        want
    );

    assert_eq!(
        declarations_from_proto_many_json(&[], &schema(), 0),
        format!("{{{head},\"ok\":true,\"declarations\":\"\",\"installed\":0,\"refused\":[]}}")
    );

    let doc = declarations_from_proto_many_json(&pairs(&list), &files(&[("app.proto", ROOT)]), 0);
    assert!(
        doc.starts_with(&format!(
            "{{{head},\"ok\":false,\"file\":\"app.proto\",\"line\":3,\"column\":1,\"reason\":"
        )),
        "{doc}"
    );
    assert!(!doc.contains("\"refused\""), "{doc}");
}
