// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::e2e_profile::{read_json, DocError, Pointer};
use crate::message_layout::{self, write, written_max, Layout, MessageLayout, Unread, Values};

fn layout(text: &str) -> Result<MessageLayout, DocError> {
    let root = read_json(text).expect("JSON");
    MessageLayout::read(&root, &Pointer::text("/layout")).map_err(DocError::from)
}

/// A fixed header: a mark, a byte of bits, a little-endian number and one in two parts.
fn record() -> MessageLayout {
    layout(
        r#"{"record":[
            {"name":"mark","bytes":1,"equals":"0x3C"},
            {"name":"bits","bytes":1,"split":[{"name":"end","lsb":7,"width":1},
                                              {"name":"kind","lsb":0,"width":3}]},
            {"name":"at","bytes":3,"order":"little"},
            {"name":"id","bytes":8,"split":[{"name":"origin","lsb":48,"width":16},
                                            {"name":"count","lsb":0,"width":48}]}]}"#,
    )
    .expect("a layout")
}

fn numbered() -> MessageLayout {
    layout(
        r#"{"protobuf":[
            {"name":"kind","number":1},
            {"name":"id","number":4,"split":[{"name":"origin","lsb":32,"width":32},
                                             {"name":"count","lsb":0,"width":32}]},
            {"name":"size","number":17,"wire":"fixed32"},
            {"name":"stamp","number":18,"wire":"fixed64"}]}"#,
    )
    .expect("a layout")
}

/// The values of `payload` by `layout`, and what follows them.
fn read<'p>(layout: Layout<'_>, payload: &'p [u8]) -> Result<(Values, &'p [u8]), Unread> {
    let mut values = Values::default();
    let body = message_layout::read(layout, payload, &mut values)?;
    Ok((values, body))
}

fn value(layout: &MessageLayout, values: &Values, name: &str) -> u64 {
    values.get(layout.cell(name).expect(name))
}

fn values(layout: &MessageLayout, given: &[(&str, u64)]) -> Values {
    let mut out = Values::default();
    for (name, value) in given {
        assert!(out.set(layout.cell(name).expect(name), *value), "{name}");
    }
    out
}

fn written(layout: Layout<'_>, values: &Values) -> Vec<u8> {
    let mut out = vec![0xEE; written_max(layout) + 1];
    let len = write(layout, values, &mut out).expect("room");
    assert_eq!(out[len], 0xEE, "wrote past what it said");
    out.truncate(len);
    out
}

fn refused(text: &str) -> (String, String) {
    match layout(text) {
        Err(DocError::Invalid { path, reason }) => (path, reason),
        other => panic!("expected a refusal with a place, got {other:?}"),
    }
}

/// Bytes laid by hand. Turned red by an offset, an order, a bit range or a body taken wrong.
#[test]
fn a_record_is_read_where_its_fields_stand() {
    let layout = record();
    let payload = [
        0x3C, 0x85, 0x01, 0x02, 0x03, 0xAB, 0xCD, 0, 0, 0, 0, 0x01, 0x02, b'x', b'y',
    ];
    let (read_back, body) = read(layout.table(), &payload).expect("a message");
    for (name, wanted) in [
        ("bits", 0x85),
        ("bits.end", 1),
        ("bits.kind", 5),
        ("at", 0x03_02_01),
        ("id", 0xABCD_0000_0000_0102),
        ("id.origin", 0xABCD),
        ("id.count", 0x0102),
    ] {
        assert_eq!(value(&layout, &read_back, name), wanted, "{name}");
    }
    assert_eq!(body, b"xy");
    assert_eq!(read(layout.table(), &payload[..12]), Err(Unread::Short));
    let mut other = payload;
    other[0] = 0x3D;
    assert_eq!(read(layout.table(), &other), Err(Unread::Fixed));
}

/// Bytes laid by hand, the fields out of order, with fields of every wire type the layout does not
/// list. Turned red by a skip of the wrong length, a field taken by its number alone, an absent
/// field not 0 or an earlier copy kept.
#[test]
fn a_protobuf_message_is_read_by_its_field_numbers() {
    let layout = numbered();
    let payload = [
        0x20, 0x85, 0x80, 0x80, 0x80, 0x30, // 4: varint 5 + 3 << 32
        0x2A, 0x02, 0xFF, 0xFF, // 5: two bytes, passed over
        0x08, 0x01, // 1: 1
        0x31, 1, 2, 3, 4, 5, 6, 7, 8, // 6: fixed64, passed over
        0x8D, 0x01, 0x04, 0x03, 0x02, 0x01, // 17: fixed32
        0x90, 0x01, 0x07, // 18 as a varint: another field
        0x08, 0x02, // 1 again: the last copy stands
    ];
    let (read_back, body) = read(layout.table(), &payload).expect("a message");
    assert_eq!(value(&layout, &read_back, "kind"), 2);
    assert_eq!(value(&layout, &read_back, "id.origin"), 3);
    assert_eq!(value(&layout, &read_back, "id.count"), 5);
    assert_eq!(value(&layout, &read_back, "size"), 0x0102_0304);
    assert_eq!(value(&layout, &read_back, "stamp"), 0);
    assert!(body.is_empty());
    assert_eq!(
        read(layout.table(), &[]).map(|(v, _)| v),
        Ok(Values::default())
    );
}

/// Turned red by a message cut inside a field taken as whole, or by a length that leaves the
/// message trusted.
#[test]
fn what_is_not_a_protobuf_message_is_refused() {
    let layout = numbered();
    let huge = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01];
    let mut long = vec![0x2A];
    long.extend_from_slice(&huge);
    let mut past_64_bits = vec![0x08];
    past_64_bits.extend_from_slice(&huge[..9]);
    past_64_bits.push(0x02);
    let cases: [(&[u8], Unread); 8] = [
        (&[0x08], Unread::Short),
        (&[0x08, 0x80], Unread::Short),
        (&[0x8D, 0x01, 1, 2, 3], Unread::Short),
        (&[0x2A, 0x03, 1, 2], Unread::Short),
        (&long, Unread::Short),
        (&past_64_bits, Unread::Malformed),
        (&[0x00, 0x01], Unread::Malformed),
        (&[0x0B], Unread::Malformed),
    ];
    for (payload, why) in cases {
        assert_eq!(read(layout.table(), payload), Err(why), "{payload:02x?}");
    }
}

/// Turned red by a zero written, a tag or a value encoded wrong, or a fixed field not written.
#[test]
fn a_message_is_written_as_protobuf_writes_it() {
    let layout = layout(
        r#"{"protobuf":[{"name":"version","number":2,"equals":300},
                        {"name":"size","number":17,"wire":"fixed32"},
                        {"name":"zero","number":3}]}"#,
    )
    .expect("a layout");
    let given = values(&layout, &[("size", 0x0102_0304), ("zero", 0)]);
    assert_eq!(
        written(layout.table(), &given),
        [0x10, 0xAC, 0x02, 0x8D, 0x01, 0x04, 0x03, 0x02, 0x01]
    );
    let mut short = [0u8; 8];
    assert_eq!(write(layout.table(), &given, &mut short), None);
}

/// The two laws of one table read both ways, over values that fill every bit of every cell.
/// Turned red by a reader and a writer that mean different bytes.
#[test]
fn what_was_written_is_read_back_and_a_header_read_is_written_as_it_was() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for layout in [record(), numbered()] {
        for _ in 0..500 {
            let mut given = Values::default();
            for cell in layout.cells().values() {
                if !layout.is_fixed(*cell) {
                    // Small values as often as large, so a varint of every length is written.
                    let value = next() >> (next() % 64);
                    assert!(given.set(*cell, value & cell.max_value()));
                }
            }
            let bytes = written(layout.table(), &given);
            let (read_back, body) = read(layout.table(), &bytes).expect("what was written");
            assert!(body.is_empty());
            for (name, cell) in layout.cells().iter() {
                if !layout.is_fixed(*cell) {
                    assert_eq!(read_back.get(*cell), given.get(*cell), "{name}");
                }
            }
            assert_eq!(written(layout.table(), &read_back), bytes);
        }
    }
}

#[test]
fn a_cell_refuses_a_value_it_does_not_hold() {
    let layout = record();
    let mut given = values(&layout, &[("id.origin", 0xFFFF), ("id.count", 7)]);
    let kept = given;
    assert!(!given.set(layout.cell("bits.kind").expect("a part"), 8));
    assert!(!given.set(layout.cell("at").expect("a field"), 1 << 24));
    assert_eq!(given, kept);
    assert!(given.set(layout.cell("id.count").expect("a part"), 9));
    assert_eq!(value(&layout, &given, "id.origin"), 0xFFFF);
}

/// The refusals of a layout, in their words at their place.
#[test]
fn a_layout_is_refused_at_its_place() {
    let cases = [
        (
            "{}",
            "/layout",
            "a layout is either a `record` or a `protobuf` message",
        ),
        (
            r#"{"record":[]}"#,
            "/layout/record",
            "a layout has 1 to 32 fields, this one has 0",
        ),
        (
            r#"{"record":[{"name":"a","bytes":1,"equals":1,"split":[{"name":"b","lsb":0,"width":1}]}]}"#,
            "/layout/record/0/split",
            "the field `a` holds a fixed value (`equals`), so it has no parts",
        ),
        (
            r#"{"record":[{"name":"a.b","bytes":1},{"name":"a","bytes":1,"split":[{"name":"b","lsb":0,"width":1}]}]}"#,
            "/layout/record/1/split/0",
            "two fields are called `a.b`",
        ),
        (
            r#"{"record":[{"name":"a","bytes":1,"split":[{"name":"b","lsb":0,"width":1,"max":1}]}]}"#,
            "/layout/record/0/split/0/max",
            "unknown key `max` (allowed here: name, lsb, width)",
        ),
        (
            r#"{"protobuf":[{"name":"a","number":0}]}"#,
            "/layout/protobuf/0/number",
            "a field number is 1 to 536870911, this one is 0",
        ),
        (
            r#"{"protobuf":[{"name":"a","number":1},{"name":"a","number":2}]}"#,
            "/layout/protobuf/1/name",
            "two fields are called `a`",
        ),
        (
            r#"{"protobuf":[{"name":"a","number":1},{"name":"b","number":1}]}"#,
            "/layout/protobuf/1/number",
            "two fields have this number",
        ),
        (
            r#"{"protobuf":[{"name":"a","number":1,"wire":"zigzag"}]}"#,
            "/layout/protobuf/0/wire",
            "`zigzag` is not how a number is written: write \"varint\", \"fixed32\" or \"fixed64\"",
        ),
        (
            r#"{"protobuf":[{"name":"a","number":1,"wire":"fixed32","equals":"0x100000000"}]}"#,
            "/layout/protobuf/0/equals",
            "0x100000000 does not fit the field's 4 bytes",
        ),
    ];
    for (text, path, reason) in cases {
        assert_eq!(
            refused(text),
            (String::from(path), String::from(reason)),
            "{text}"
        );
    }
}
