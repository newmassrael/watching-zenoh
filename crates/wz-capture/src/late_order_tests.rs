// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A MESSAGE THAT BECOMES READABLE LATE IS WORK FOR WHAT FOLLOWED IT, AND NOT
//! FOR THE CAPTURE BEFORE IT.
//!
//! A stream's message is read when its last byte arrives, and one behind a lost
//! segment when the wait for that segment is given up. It stands in capture
//! order at the packet of its first byte, so by then the messages of other flows
//! that followed that packet have been read and folded: every reading kept
//! between calls has to take it before them.
//!
//! Each reading is held to the document of one that begins again, and its work
//! to the same number of messages behind a short capture and a long one.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::datagram_tests::{frame_carrying, push, sender_space};
use crate::e2e_selector_tests::declarations as e2e_rules;
use crate::exchange::tests::{declare_kexpr, receiver_space};
use crate::fields_revised_tests::{array_of, without_revised};
use crate::list_moves_tests::{Capture, Readings, SESSION};
use crate::payload::formats::FormatMap;
use crate::segment_row_tests::{declarations as segment_rules, piece as segment};
use crate::selection_since_tests::{framed, Reconnecting};
use crate::transfer_rule_tests::declarations as transfer_rules;

/// What keeps a stream's message from being read when its first byte arrives.
#[derive(Clone, Copy, Debug)]
enum Kept {
    /// A segment before it was lost, so it is read when the wait is over.
    BehindALoss,
    /// It is as long as many packets, and a call falls between them.
    ByItsLength,
}

/// Steps of one capture: how many are asked, and how many messages each flow
/// sends in one.
const STEPS: usize = 40;
const A_STEP: usize = 4;
/// Packets a long message takes: no multiple of a step, so that most steps end
/// inside one.
const PARTS: usize = 7;

fn put(value: u8, len: usize) -> Vec<u8> {
    frame_carrying(&push(
        sender_space(0, Some("demo/temp")),
        &alloc::vec![value; len],
    ))
}

/// The messages each reading has folded, and the messages and the earlier rows
/// the field document has gone through beside its pairing.
fn work(readings: &Readings) -> Vec<(&'static str, u64)> {
    let fields = readings.fields.stats();
    let folded = readings
        .work()
        .into_iter()
        .map(|(name, _, folded)| (name, folded));
    folded
        .chain([
            ("fields, walked", fields.messages_walked),
            ("fields, every row compared", fields.compared),
            ("fields, rows compared", fields.asked_again),
        ])
        .collect()
}

/// The rows of the array `rows` holds, brackets included, by their number.
fn rows_of(rows: &str) -> impl Iterator<Item = (u64, String)> + '_ {
    let (mut depth, mut from) = (0usize, 0usize);
    rows.char_indices().filter_map(move |(at, c)| {
        match c {
            '{' if depth == 0 => {
                (depth, from) = (1, at);
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let row = &rows[from..=at];
                    let number = row.split("\"seq\":").nth(1).expect("a numbered row");
                    let digits = number.split(',').next().expect("a number");
                    return Some((digits.parse().expect("a number"), row.into()));
                }
            }
            _ => {}
        }
        None
    })
}

/// Every row a field document writes, the ones it writes again last.
fn rows_written(document: &str) -> impl Iterator<Item = (u64, String)> + '_ {
    document
        .match_indices("\"messages\":[")
        .map(|(at, _)| array_of(&document[at..], "messages"))
        .chain([array_of(document, "revised")])
        .flat_map(rows_of)
}

/// A capture with a connection on it, and the two readings of it: one that is
/// kept and one that begins again at each step.
struct Asked<'t> {
    c: Capture,
    map: FormatMap<'t>,
    text: &'t str,
    ours: Readings,
    /// `None` where only the work of the kept one is asked.
    again: Option<Readings>,
    cursor: u64,
    /// The rows a reader of the kept field document holds: each as it was last
    /// written.
    held: BTreeMap<u64, String>,
}

impl<'t> Asked<'t> {
    /// Under the declarations `text`, a capture that held `before` messages when
    /// its stream began, read by `again` too.
    fn after(before: usize, text: &'t str, again: Option<Readings>) -> Self {
        let mut map = FormatMap::new();
        map.declare_all(text).expect("declarations install");
        let mut asked = Self {
            c: Capture::opening(),
            map,
            text,
            ours: Readings::new(),
            again,
            cursor: 0,
            held: BTreeMap::new(),
        };
        for n in 0..before {
            asked.c.put(SESSION, "demo/temp", &[n as u8; 4]);
        }
        asked.connect(0);
        let _ = asked.step("the stream begins");
        asked
    }

    fn connect(&mut self, n: u8) {
        for (from_low, message) in Reconnecting::connection(n) {
            self.send(n, from_low, &message);
        }
    }

    fn send(&mut self, n: u8, from_low: bool, message: &[u8]) {
        let packet = self.c.wire.packet(n, from_low, message);
        self.c.raw(packet);
    }

    /// Every document of the kept reading, which is the other's, and its work.
    fn step(&mut self, what: &str) -> Vec<(&'static str, u64)> {
        self.c.numbering.drain(&self.c.d);
        let was = work(&self.ours);
        let declared = (&self.map, self.text);
        let mine = self.ours.documents(&self.c, declared, self.cursor);
        let theirs = self.again.as_mut().map_or_else(Vec::new, |again| {
            again.begin_again();
            again.documents(&self.c, declared, self.cursor)
        });
        for ((name, mine), (_, theirs)) in mine.iter().zip(&theirs) {
            if *name == "fields" {
                // A reading that begins again has written no row before.
                assert!(without_revised(mine) == *theirs, "{what}: {name}");
                self.held.extend(rows_written(mine));
            } else {
                assert!(mine == theirs, "{what}: {name}");
            }
        }
        self.cursor = self.c.numbering.issued;
        let now = work(&self.ours).into_iter();
        now.zip(was)
            .map(|((name, now), (_, was))| (name, now - was))
            .collect()
    }

    /// Every row the reader holds reads as a reading of the whole capture writes
    /// it now.
    fn holds_what_is_written_now(&mut self, what: &str) {
        let Some(again) = self.again.as_mut() else {
            return;
        };
        again.begin_again();
        let whole = again.documents(&self.c, (&self.map, self.text), 0);
        let (_, fields) = whole
            .iter()
            .find(|(name, _)| *name == "fields")
            .expect("the field document is asked");
        let now: BTreeMap<u64, String> = rows_written(fields).collect();
        assert!(!now.is_empty(), "{what}");
        for (number, row) in &now {
            assert_eq!(self.held.get(number), Some(row), "{what}: row {number}");
        }
        assert_eq!(self.held.len(), now.len(), "{what}");
    }
}

/// A put of the piece of a split message that step `step` sends as its `n`th.
fn split(origin: u16, step: usize, n: usize) -> Vec<u8> {
    let part = if n.is_multiple_of(2) { 0..6 } else { 6..11 };
    let number = (step * A_STEP + n) / 2;
    frame_carrying(&push(
        sender_space(0, Some("demo/large")),
        &segment(origin, number as u8, part),
    ))
}

/// The most of [`work`] one step takes under the declarations `text`, over a
/// capture that held `before` messages when its stream began, read by `again`
/// too.
fn most_in_a_step(
    (before, again): (usize, Option<Readings>),
    kept: Kept,
    text: &str,
) -> Vec<(&'static str, u64)> {
    let mut asked = Asked::after(before, text, again);
    let mut most: Vec<(&'static str, u64)> = Vec::new();
    for step in 0..STEPS {
        for n in 0..A_STEP {
            let c = &mut asked.c;
            let packet = match kept {
                Kept::BehindALoss => c.wire.packet(0, true, &split(1, step, n)),
                Kept::ByItsLength => {
                    let at = step * A_STEP + n;
                    let whole = framed(&put((at / PARTS) as u8, 700));
                    let cut = whole.len().div_ceil(PARTS);
                    let part = whole.chunks(cut).nth(at % PARTS).expect("a part");
                    c.wire.segment(0, true, part)
                }
            };
            // The first segment of the second step is the one that is lost.
            if !(matches!(kept, Kept::BehindALoss) && (step, n) == (1, 0)) {
                c.raw(packet);
            }
            c.put(SESSION, "demo/temp", &[n as u8; 4]);
            // What the other end sends is read when it comes.
            asked.send(0, false, &split(2, step, n));
        }
        let took = asked.step(&alloc::format!("{kept:?}, step {step}"));
        if most.is_empty() {
            most = took;
        } else {
            for (most, took) in most.iter_mut().zip(took) {
                most.1 = most.1.max(took.1);
            }
        }
        // Another connection comes while the first one's message waits, and its
        // flow stands before the datagrams': the copies a reading goes back to
        // have to name the lists as they stand by then.
        if step == 1 {
            asked.connect(1);
        }
    }
    asked.holds_what_is_written_now(&alloc::format!("{kept:?}"));
    most
}

#[test]
fn a_message_read_late_is_folded_with_what_followed_it_and_no_more() {
    let plain = alloc::format!("{}{}", e2e_rules(), transfer_rules());
    // The segment rules end in one that takes every key, so they come last.
    let joining = alloc::format!("{plain}\n{}", segment_rules(""));
    for (what, text) in [("plain", &plain), ("joining pieces", &joining)] {
        for kept in [Kept::BehindALoss, Kept::ByItsLength] {
            let long = most_in_a_step((800, None), kept, text);
            let short = most_in_a_step((100, Some(Readings::new())), kept, text);
            assert_eq!(short, long, "{what}, {kept:?}");
            let compared = long
                .iter()
                .find(|(name, _)| *name == "fields, every row compared");
            assert_eq!(
                compared.map(|(_, calls)| *calls),
                Some(0),
                "{what}, {kept:?}"
            );
        }
    }
}

/// A declaration that waits behind a loss names the key of pieces the other end
/// sent after it, which were joined as an unknown reference's by then: each is
/// joined again under its key.
#[test]
fn a_declaration_read_late_joins_the_pieces_that_followed_it_again() {
    let text = segment_rules("");
    let mut asked = Asked::after(10, &text, Some(Readings::new()));
    let _ = asked.c.wire.packet(0, true, &put(0, 4));
    asked.send(0, true, &frame_carrying(&declare_kexpr(7, "demo/large")));
    let mut compared = 0;
    for step in 0..STEPS {
        let part = if step.is_multiple_of(2) { 0..6 } else { 6..11 };
        let piece = segment(1, (step / 2) as u8, part);
        asked.send(
            0,
            false,
            &frame_carrying(&push(receiver_space(7, None), &piece)),
        );
        // The wait for the lost segment is over once enough follow it.
        for n in 0..A_STEP {
            asked.send(0, true, &put(n as u8, 4));
        }
        let took = asked.step(&alloc::format!("step {step}"));
        compared += took
            .iter()
            .find(|(name, _)| *name == "fields, every row compared")
            .map_or(0, |(_, calls)| *calls);
    }
    assert_eq!(
        compared, 1,
        "every row is asked once, when the wait is over"
    );
    asked.holds_what_is_written_now("a late declaration");
}
