// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a row says the transfer it is of BEGAN: the `begun` of a `segment`
//! and of a `transfer_message` block, and the `transfer_row` that names the
//! transfers document's row.
//!
//! A number is used again, so `begun` is what tells two transfers of one number
//! apart, and it does so only if every row of one transfer says the same of it:
//! whatever piece was lost, whichever window the row was read in, and after the
//! row it began on is gone. What a reader cannot know it says it does not.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};

use wz_session_core::json5::Json5Value;

use crate::e2e_row_tests::{Link, Wire, LINKS};
use crate::fields_json::{
    fields_json, fields_json_since_judged, fields_json_where_coordinated, FieldsMemory,
    RowCoordinates, Since,
};
use crate::filter::Filter;
use crate::payload::formats::FormatMap;
use crate::payload_decode::Declarations;
use crate::segment_row_tests::{declarations as segment_rules, piece as segment};
use crate::transfer_ledger::MAX_TRANSFERS;
use crate::transfer_ledger_tests::{message, offer, piece};
use crate::transfer_protocol::{Class, Role};
use crate::transfer_row_tests::{all, member, word};
use crate::transfer_rule_tests::declarations as transfer_rules;
use crate::transfers_json::{transfers_json, transfers_since_json, TransfersMemory};
use crate::{Dissection, DissectionLimits, E2eMemory};

/// The key the split messages travel.
const LARGE: &str = "demo/large";

/// A handle's numbering: a row's own place, for as long as its list holds it.
struct Held<'d>(&'d Dissection);

impl RowCoordinates for Held<'_> {
    fn list_id(&self, list: usize) -> Option<u64> {
        Some(list as u64)
    }
    fn scouting_list_id(&self, _: &crate::link::FlowKey) -> Option<u64> {
        None
    }
    fn row_seq(&self, list: usize, produced: u64) -> Option<u64> {
        let (_, _, held) = self.0.message_lists_with_origin().nth(list)?;
        let first = held.produced() - held.len() as u64;
        (produced >= first).then_some(produced + 1)
    }
}

/// A capture of one conversation, the packet at place `n` taken at `n`
/// milliseconds, read whole or by the memories a live handle keeps.
struct Play {
    wire: Wire,
    packets: u64,
    text: String,
    judge: E2eMemory,
    fields: FieldsMemory,
    table: TransfersMemory,
}

impl Play {
    fn new(link: Link, text: String) -> Self {
        Self {
            wire: Wire::new(link, false),
            packets: 0,
            text,
            judge: E2eMemory::new(),
            fields: FieldsMemory::new(),
            table: TransfersMemory::new(),
        }
    }

    /// One whose lists keep their newest `rows`.
    fn keeping(link: Link, text: String, rows: usize) -> Self {
        let mut play = Self::new(link, text);
        play.wire.d = Dissection::with_limits(DissectionLimits {
            frames_per_flow: Some(rows),
            ..DissectionLimits::default()
        });
        play
    }

    fn put(&mut self, key: &'static str, payload: &[u8]) -> &mut Self {
        self.put_from(true, key, payload)
    }

    fn put_from(&mut self, from_low: bool, key: &'static str, payload: &[u8]) -> &mut Self {
        let ns = self.packets * 1_000_000;
        self.wire.put(from_low, Some(ns), key, payload);
        self.packets += 1;
        self
    }

    fn map(&self) -> FormatMap<'static> {
        let mut map = FormatMap::new();
        map.declare_all(&self.text).expect("declarations install");
        map
    }

    /// The field document of the capture, read from a file.
    fn read_from_file(&self) -> String {
        let map = self.map();
        let run = Declarations::new(&map);
        fields_json(&self.wire.d, &self.wire.file(), None, Some(&run))
    }

    /// The field document of what the handle holds.
    fn as_it_stands(&self) -> String {
        let map = self.map();
        let (run, ids) = (Declarations::new(&map), Held(&self.wire.d));
        let (file, any) = (self.wire.file(), Filter::any());
        fields_json_where_coordinated(&self.wire.d, &file, None, Some(&run), &any, &ids)
    }

    /// The handle's rows numbered `after + 1` to `through`, read out of `file`.
    fn rows_in(&mut self, file: &[u8], after: u64, through: u64) -> String {
        let map = self.map();
        let ids = Held(&self.wire.d);
        let judged = self
            .judge
            .advance(&self.wire.d, &map, &self.text, &ids, None);
        let window = Since {
            after_seq: after,
            through_seq: through,
        };
        fields_json_since_judged(
            &self.wire.d,
            file,
            Some(&map),
            judged.as_ref(),
            &self.text,
            &ids,
            window,
            &mut self.fields,
            None,
        )
        .expect("a document")
    }

    /// The handle's rows after `after`.
    fn rows(&mut self, after: u64) -> String {
        let file = self.wire.file();
        self.rows_in(&file, after, self.packets)
    }

    /// The handle's table of transfers, whole.
    fn transfers(&mut self) -> String {
        let map = self.map();
        let ids = Held(&self.wire.d);
        let _ = self
            .judge
            .advance(&self.wire.d, &map, &self.text, &ids, None);
        self.table = TransfersMemory::new();
        transfers_since_json(
            &self.wire.d,
            &ids,
            &self.judge,
            &self.text,
            0,
            &mut self.table,
        )
    }
}

/// What the `begun` of `block` says: `absent`, `none` for a row of no
/// transfer, `unknown`, or the packet, record, time and number of its `at`.
fn begun(block: &Json5Value) -> String {
    let Some(said) = member(block, "begun") else {
        return "absent".to_string();
    };
    match (said, member(said, "at")) {
        (Json5Value::Null, _) => "none".to_string(),
        (_, Some(Json5Value::Null)) => "unknown".to_string(),
        (_, at) => ["packet", "record", "time_ns", "seq"]
            .map(|key| word(at.and_then(|at| member(at, key))))
            .join("/"),
    }
}

/// What `begun` each `key` block of `doc` says, in order.
fn begun_of(doc: &str, key: &str) -> Vec<String> {
    all(doc, key).iter().map(begun).collect()
}

/// The `at` of the only record of packet `packet`, in a document of a file.
fn in_file(packet: u64) -> String {
    format!("{packet}/0/{}/-", packet * 1_000_000)
}

/// The same in a handle's, whose row of packet `n` is numbered `n + 1`.
fn in_handle(packet: u64) -> String {
    format!("{packet}/0/{}/{}", packet * 1_000_000, packet + 1)
}

/// The transfers document's rows: the `transfer_row` and the `begun` of each.
fn table(doc: &str) -> Vec<(String, String)> {
    let found = all(doc, "transfers");
    let Some(Json5Value::Array(rows)) = found.first() else {
        panic!("{doc}");
    };
    rows.iter()
        .map(|row| (word(member(row, "transfer_row")).to_string(), begun(row)))
        .collect()
}

/// The same two of every `transfer_message` of a field document.
fn messages(doc: &str) -> Vec<(String, String)> {
    all(doc, "transfer_message")
        .iter()
        .map(|block| {
            (
                word(member(block, "transfer_row")).to_string(),
                begun(block),
            )
        })
        .collect()
}

// ------------------------------------------------------- pieces of a profile

#[test]
fn every_piece_says_where_its_transfer_began_and_one_of_none_says_so() {
    for link in LINKS {
        let mut play = Play::new(link, segment_rules(""));
        let mut damaged = segment(1, 1, 4..8);
        *damaged.last_mut().expect("a chunk") ^= 0x01;
        play.put("demo/other", b"x")
            .put(LARGE, &segment(1, 1, 0..4))
            .put(LARGE, &damaged)
            .put(LARGE, &segment(1, 1, 4..8))
            .put(LARGE, &segment(1, 1, 8..11))
            .put(LARGE, &segment(1, 1, 8..11));
        let first = in_file(1);
        assert_eq!(
            begun_of(&play.read_from_file(), "segment"),
            [&*first, "none", &*first, &*first, &*first],
            "{link:?}"
        );
    }
}

/// A transfer whose first piece this capture never held begins at the first it
/// did, and its pieces still say one thing.
#[test]
fn a_transfer_whose_first_piece_was_lost_begins_at_the_first_seen() {
    for link in LINKS {
        let mut play = Play::new(link, segment_rules(""));
        play.put(LARGE, &segment(1, 1, 4..8))
            .put(LARGE, &segment(1, 1, 8..11));
        let doc = play.read_from_file();
        assert_eq!(begun_of(&doc, "segment"), [in_file(0), in_file(0)]);
        let blocks = all(&doc, "segment");
        assert!(
            matches!(member(&blocks[1], "missing_ranges"), Some(Json5Value::Array(gaps)) if gaps.len() == 1),
            "{link:?}: {doc}"
        );
    }
}

/// A number used again after another transfer superseded it is another
/// transfer, and what each of their rows says tells them apart.
#[test]
fn a_number_used_again_is_told_apart_by_where_it_began() {
    for link in LINKS {
        let mut play = Play::new(link, segment_rules(""));
        play.put(LARGE, &segment(1, 5, 0..4))
            .put(LARGE, &segment(1, 6, 0..4))
            .put(LARGE, &segment(1, 5, 0..4))
            .put(LARGE, &segment(1, 5, 4..11));
        let doc = play.read_from_file();
        let numbers: Vec<String> = all(&doc, "segment")
            .iter()
            .map(|block| word(member(block, "transfer")).to_string())
            .collect();
        assert_eq!(numbers, ["5", "6", "5", "5"], "{link:?}: {doc}");
        assert_eq!(
            begun_of(&doc, "segment"),
            [in_file(0), in_file(1), in_file(2), in_file(2)],
            "{link:?}"
        );
    }
}

/// Windows of one row each, in order and then again from the first, say of every
/// piece what the document of all of them says.
#[test]
fn a_piece_read_in_a_later_window_says_the_same() {
    for link in LINKS {
        let mut play = Play::new(link, segment_rules(""));
        play.put(LARGE, &segment(1, 5, 0..4))
            .put(LARGE, &segment(1, 6, 0..4))
            .put(LARGE, &segment(1, 5, 0..4))
            .put(LARGE, &segment(1, 5, 4..11));
        let want = [in_handle(0), in_handle(1), in_handle(2), in_handle(2)];
        assert_eq!(begun_of(&play.as_it_stands(), "segment"), want, "{link:?}");
        let file = play.wire.file();
        for pass in 0..2 {
            for (after, said) in (0u64..).zip(&want) {
                let doc = play.rows_in(&file, after, after + 1);
                assert_eq!(
                    begun_of(&doc, "segment"),
                    [said.as_str()],
                    "{link:?}: pass {pass}, after {after}"
                );
            }
        }
    }
}

/// The row a transfer began on is gone before its last piece comes. The handle
/// met it, and says where it began and the number that row had; the document of
/// what the handle holds cannot know, and says so, but knows it of a transfer
/// whose front it holds.
#[test]
fn a_transfer_whose_beginning_was_trimmed_is_known_to_the_handle_alone() {
    for link in LINKS {
        let mut play = Play::keeping(link, segment_rules(""), 3);
        play.put(LARGE, &segment(1, 1, 0..4));
        assert_eq!(begun_of(&play.rows(0), "segment"), [in_handle(0)]);
        for at in 1..4 {
            play.put("demo/other", b"x");
            let _ = play.rows(at);
        }
        play.put(LARGE, &segment(1, 1, 4..11));
        assert_eq!(
            begun_of(&play.rows(4), "segment"),
            [in_handle(0)],
            "{link:?}"
        );
        play.put(LARGE, &segment(1, 2, 0..4))
            .put(LARGE, &segment(1, 2, 4..11));
        assert_eq!(
            begun_of(&play.as_it_stands(), "segment"),
            ["unknown".to_string(), in_handle(5), in_handle(5)],
            "{link:?}"
        );
        assert_eq!(
            begun_of(&play.rows(5), "segment"),
            [in_handle(5), in_handle(5)],
            "{link:?}"
        );
    }
}

/// A file read with a ceiling numbers no row, and its trimmed front is as
/// unknown there.
#[test]
fn a_bounded_reading_of_a_file_does_not_know_a_trimmed_beginning() {
    for link in LINKS {
        let mut play = Play::keeping(link, segment_rules(""), 2);
        play.put(LARGE, &segment(1, 1, 0..4))
            .put("demo/other", b"x")
            .put(LARGE, &segment(1, 1, 4..11));
        assert_eq!(
            begun_of(&play.read_from_file(), "segment"),
            ["unknown"],
            "{link:?}"
        );
    }
}

/// A row whose bytes were not to be had may have begun a transfer met later in
/// its middle: the datagram's container was not handed in, or the stream's
/// bytes are gone.
#[test]
fn a_row_that_could_not_be_read_leaves_the_beginning_unknown() {
    let mut play = Play::new(Link::Udp, segment_rules(""));
    play.put(LARGE, &segment(1, 1, 0..4));
    let blind = play.rows_in(&[], 0, 1);
    assert!(all(&blind, "segment").is_empty(), "{blind}");
    play.put(LARGE, &segment(1, 1, 4..8));
    let doc = play.rows(1);
    // The handle goes on from the row it could not read, and does not read it
    // again now that the container is there.
    assert_eq!(begun_of(&doc, "segment"), ["unknown"], "{doc}");
    play.put(LARGE, &segment(1, 2, 0..4));
    assert_eq!(begun_of(&play.rows(2), "segment"), [in_handle(2)]);

    let mut play = Play::new(Link::Tcp, segment_rules(""));
    play.wire.d = Dissection::with_limits(DissectionLimits {
        stream_bytes_per_direction: Some(64),
        ..DissectionLimits::default()
    });
    play.put(LARGE, &segment(1, 1, 0..4))
        .put("demo/other", &[0u8; 40])
        .put(LARGE, &segment(1, 1, 4..8));
    let doc = play.read_from_file();
    assert!(!all(&doc, "declined").is_empty(), "{doc}");
    assert_eq!(begun_of(&doc, "segment"), ["unknown"], "{doc}");
}

// ------------------------------------------------- messages of a described one

/// Every message of a transfer, whichever side sent it, says where it began and
/// names its row in the table; one of no transfer says neither.
#[test]
fn every_message_of_a_transfer_names_its_row_of_the_table() {
    for link in LINKS {
        let mut play = Play::new(link, transfer_rules());
        let accepted = message(
            Class::Answer,
            &[(Role::Id, 7), (Role::Receiver, 4), (Role::Result, 20)],
        );
        play.put("demo/ctl/open", &offer(7, 257, 8))
            .put_from(false, "demo/ctl/open", &accepted)
            .put("demo/ctl/part", &piece(7, 0, false, b"1234"))
            .put("demo/ctl/open", b"\xff")
            // Another message under the number: the first was not over.
            .put("demo/ctl/open", &offer(7, 257, 4))
            .put("demo/ctl/part", &piece(7, 0, true, b"1234"));
        let doc = play.read_from_file();
        let rows = table(&transfers_json(&play.wire.d, &play.map()));
        assert_eq!(
            rows,
            [("1".to_string(), in_file(0)), ("2".to_string(), in_file(4))],
            "{link:?}"
        );
        let (first, second) = (rows[0].clone(), rows[1].clone());
        let none = ("null".to_string(), "none".to_string());
        assert_eq!(
            messages(&doc),
            [
                first.clone(),
                first.clone(),
                first,
                none,
                second.clone(),
                second
            ],
            "{link:?}: {doc}"
        );
    }
}

#[test]
fn a_transfer_whose_offer_was_lost_begins_at_its_first_message_seen() {
    for link in LINKS {
        let mut play = Play::new(link, transfer_rules());
        play.put("demo/ctl/part", &piece(7, 1, false, b"1234"))
            .put("demo/ctl/part", &piece(7, 2, true, b"5"));
        let doc = play.read_from_file();
        let said = ("1".to_string(), in_file(0));
        assert_eq!(messages(&doc), [said.clone(), said.clone()], "{link:?}");
        assert_eq!(table(&transfers_json(&play.wire.d, &play.map())), [said]);
        assert!(doc.contains("\"offer_seen\":false"), "{link:?}: {doc}");
    }
}

/// The handle's rows and its table say one thing, window after window, and go
/// on saying it once the row the transfer began on is gone. The document of what
/// the handle holds names no row of a table it did not make.
#[test]
fn a_handle_says_one_beginning_in_its_rows_and_its_table_after_a_trim() {
    for link in LINKS {
        let mut play = Play::keeping(link, transfer_rules(), 3);
        play.put("demo/ctl/open", &offer(7, 257, 8));
        let said = ("1".to_string(), in_handle(0));
        assert_eq!(
            messages(&play.rows(0)),
            core::slice::from_ref(&said),
            "{link:?}"
        );
        for at in 1..4 {
            play.put("demo/other", b"x");
            let _ = play.rows(at);
        }
        play.put("demo/ctl/part", &piece(7, 0, false, b"1234"));
        assert_eq!(
            messages(&play.rows(4)),
            core::slice::from_ref(&said),
            "{link:?}"
        );
        assert_eq!(table(&play.transfers()), [said], "{link:?}");

        play.put("demo/ctl/open", &offer(8, 257, 4))
            .put("demo/ctl/part", &piece(8, 0, true, b"1234"));
        let null = || "null".to_string();
        assert_eq!(
            messages(&play.as_it_stands()),
            [
                (null(), "unknown".to_string()),
                (null(), in_handle(5)),
                (null(), in_handle(5))
            ],
            "{link:?}"
        );
        let said = ("2".to_string(), in_handle(5));
        assert_eq!(messages(&play.rows(5)), [said.clone(), said], "{link:?}");
    }
}

/// A transfer the table let go of still began where it began, and its rows name
/// no row of the table.
#[test]
fn a_transfer_the_table_let_go_of_keeps_its_beginning_and_names_no_row() {
    let mut play = Play::new(Link::Udp, transfer_rules());
    for id in 1..=MAX_TRANSFERS as u64 + 1 {
        play.put("demo/ctl/open", &offer(id, 257, 8));
    }
    let file = play.wire.file();
    assert_eq!(
        messages(&play.rows_in(&file, 0, 2)),
        vec![
            ("null".to_string(), in_handle(0)),
            ("2".to_string(), in_handle(1))
        ]
    );
}

/// A transfer the ledger let go of leaves the judge once its list lets go of
/// the rows of it; one the ledger keeps stays.
#[test]
fn the_judge_lets_go_of_where_a_transfer_began_with_its_rows() {
    let mut play = Play::keeping(Link::Udp, transfer_rules(), 4);
    let map = play.map();
    let mut met = 0;
    for id in 1..=MAX_TRANSFERS as u64 + 3 {
        play.put("demo/ctl/open", &offer(id, 257, 8));
        let ids = Held(&play.wire.d);
        let table = play
            .judge
            .advance(&play.wire.d, &map, &play.text, &ids, None)
            .expect("judged");
        met = table.transfers_met();
    }
    assert_eq!(met, MAX_TRANSFERS);
}
