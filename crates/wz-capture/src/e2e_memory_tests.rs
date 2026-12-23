// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The judge a live handle keeps, over captures of many flows whose rows each
//! carry a batch: what a call looks at, and what letting go of the rows a
//! ceiling took changes in what is read.
//!
//! **Work.** The judgements a call looks at are counted as comparisons of their
//! keys, and not timed: they follow the samples that arrived and the lists
//! there are, and never the judgements kept.
//!
//! **Equality.** Beside the capture under a ceiling stands the same capture
//! under none, whose judge lets go of nothing. Every document of the first,
//! taken window after window while its front is trimmed, is the one its rows
//! read from the second judge's judgements, byte for byte.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::datagram_tests::{frame_carrying, push, sender_space, udp_packet};
use crate::e2e_plane::record_key::compared;
use crate::e2e_row_tests::{damaged, frame};
use crate::e2e_selector_tests::declarations;
use crate::fields_json::{fields_json_since_judged, FieldsMemory, RowCoordinates, Since};
use crate::filter::Filter;
use crate::link::{FlowKey, LINKTYPE_ETHERNET};
use crate::node::tests::init_wire;
use crate::payload::formats::FormatMap;
use crate::selection_json::{
    selection_since_json_coordinated, Declared, SelectionMemory, SelectionWindow,
};
use crate::{Dissection, DissectionLimits, E2eMemory, E2eTable};

const LOW: [u8; 4] = [10, 0, 0, 1];
const HIGH: [u8; 4] = [10, 0, 0, 2];

/// Samples in the batch of every row that carries data.
const BATCH: usize = 6;

/// One sender's frames, spread in turn over many flows to one receiver, every
/// flow opened before the first frame. Some frames are damaged and some repeat
/// the one before, so the verdicts differ along the capture.
struct Capture {
    d: Dissection,
    packets: Vec<Vec<u8>>,
    frames: Vec<Vec<u8>>,
    flows: usize,
    rows: usize,
}

impl Capture {
    fn new(flows: usize, frames_total: Option<usize>) -> Self {
        let mut capture = Self {
            d: Dissection::with_limits(DissectionLimits {
                frames_total,
                ..DissectionLimits::default()
            }),
            packets: Vec::new(),
            frames: (0..64u64)
                .map(|n| match n {
                    9 => damaged(frame(n, b"body")),
                    20 => frame(n - 1, b"body"),
                    _ => frame(n, b"body"),
                })
                .collect(),
            flows,
            rows: 0,
        };
        for flow in 0..flows {
            capture.send(flow, true, &init_wire(&[0x11, 0x22, 0x33, 0x44]));
            capture.send(flow, false, &init_wire(&[0x55, 0x66, 0x77, 0x88]));
        }
        capture
    }

    fn send(&mut self, flow: usize, from_low: bool, message: &[u8]) {
        let port = 10_000 + flow as u16;
        let packet = if from_low {
            udp_packet(LOW, port, HIGH, 7447, message)
        } else {
            udp_packet(HIGH, 7447, LOW, port, message)
        };
        let at = self.packets.len();
        let ns = at as u64 * 1_000_000;
        self.d
            .push_packet_at_nanos(LINKTYPE_ETHERNET, at, Some(ns), &packet);
        self.packets.push(packet);
    }

    /// `rows` more rows of data, each on the flow after the last one's.
    fn grow(&mut self, rows: usize) {
        for _ in 0..rows {
            let batch: Vec<u8> = (0..BATCH)
                .flat_map(|place| {
                    let frame = &self.frames[(self.rows * BATCH + place) % self.frames.len()];
                    push(sender_space(0, Some("demo/e2e/a")), frame)
                })
                .collect();
            self.send(self.rows % self.flows, true, &frame_carrying(&batch));
            self.rows += 1;
        }
    }

    fn file(&self) -> Vec<u8> {
        let rows: Vec<(u32, u32, &[u8])> = self
            .packets
            .iter()
            .enumerate()
            .map(|(i, p)| (0u32, i as u32, p.as_slice()))
            .collect();
        crate::pcap::write(LINKTYPE_ETHERNET, &rows)
    }
}

/// Rows numbered as the capture sent them once every flow is open: a row of
/// every flow, then the next of every flow.
struct Numbered(usize);

impl RowCoordinates for Numbered {
    fn list_id(&self, list: usize) -> Option<u64> {
        Some(list as u64)
    }

    fn scouting_list_id(&self, _flow: &FlowKey) -> Option<u64> {
        None
    }

    fn row_seq(&self, list: usize, produced: u64) -> Option<u64> {
        Some(produced * self.0 as u64 + list as u64 + 1)
    }
}

fn installed(text: &str) -> FormatMap<'static> {
    let mut map = FormatMap::new();
    map.declare_all(text).expect("declarations install");
    map
}

/// The judgements of `capture`, under the numbering its windows are read by.
fn judge(memory: &mut E2eMemory, capture: &Capture, map: &FormatMap<'_>, text: &str) -> E2eTable {
    memory
        .advance(&capture.d, map, text, &Numbered(capture.flows), None)
        .expect("nothing stops the walk")
}

/// A call looks at no judgement but the ones it makes and the ones it lets go
/// of, whatever the capture has grown to: none at all where nothing arrived and
/// no ceiling took a row, and a bisection a list where one did. Each size has
/// twice the rows and twice the lists of the one before, so a pass over what is
/// kept, once or once a list, is past the bound at the first.
#[test]
fn a_call_looks_at_what_arrived_and_not_at_what_is_kept() {
    let text = declarations();
    let map = installed(&text);
    for rows in [512usize, 1_024, 2_048] {
        let flows = rows / 16;
        let mut whole = Capture::new(flows, None);
        whole.grow(rows);
        let mut memory = E2eMemory::new();
        let kept = judge(&mut memory, &whole, &map, &text).len();
        assert_eq!(kept, rows * BATCH);
        let idle = compared::during(|| drop(judge(&mut memory, &whole, &map, &text)));
        assert_eq!(idle, 0, "{rows} rows: nothing arrived and nothing went");

        let mut trimmed = Capture::new(flows, Some(rows));
        let mut memory = E2eMemory::new();
        drop(judge(&mut memory, &trimmed, &map, &text));
        trimmed.grow(2 * rows);
        let kept = judge(&mut memory, &trimmed, &map, &text).len();
        assert_eq!(kept, rows * BATCH, "the rows held, and no other");
        let a_list = 64;
        let idle = compared::during(|| drop(judge(&mut memory, &trimmed, &map, &text)));
        assert!(idle <= a_list * flows as u64, "{rows} rows: {idle}");
        trimmed.grow(64);
        let step = compared::during(|| drop(judge(&mut memory, &trimmed, &map, &text)));
        let bound = a_list * (64 * BATCH + flows) as u64;
        assert!(step <= bound, "{rows} rows: {step} past {bound}");
        assert_eq!(
            judge(&mut memory, &trimmed, &map, &text).len(),
            rows * BATCH
        );
    }
}

/// What a reader keeps between the windows it asks for.
#[derive(Default)]
struct Reader {
    fields: FieldsMemory,
    selection: SelectionMemory,
}

impl Reader {
    /// The field document and the selection of the rows after `after_seq` up to
    /// `through_seq`, read from `judged`.
    fn window(
        &mut self,
        capture: &Capture,
        (map, text): (&FormatMap<'_>, &str),
        judged: &E2eTable,
        (after_seq, through_seq): (u64, u64),
    ) -> [String; 2] {
        let numbered = Numbered(capture.flows);
        let fields = fields_json_since_judged(
            &capture.d,
            &capture.file(),
            Some(map),
            Some(judged),
            text,
            &numbered,
            Since {
                after_seq,
                through_seq,
            },
            &mut self.fields,
            None,
        )
        .expect("nothing stops the walk");
        let selection = selection_since_json_coordinated(
            &capture.d,
            &Filter::parse("e2e == error").expect("parses"),
            Some(Declared {
                map,
                text,
                judged: Some(judged),
            }),
            &numbered,
            SelectionWindow {
                after_seq,
                through_seq,
            },
            &mut self.selection,
        );
        [fields, selection]
    }
}

/// THE ROWS A CEILING LEAVES READ AS THEY DO FROM A JUDGE THAT LET GO OF
/// NOTHING: every judgement of a held row, every window of the field document
/// and every window of the selection, while the front is trimmed between the
/// windows. And of a row no list holds, nothing is kept.
#[test]
fn a_trimmed_capture_reads_as_from_a_judge_that_let_go_of_nothing() {
    const FLOWS: usize = 7;
    let text = declarations();
    let map = installed(&text);
    let mut trimmed = Capture::new(FLOWS, Some(60));
    let mut whole = Capture::new(FLOWS, None);
    let (mut ours_by, mut theirs_by) = (E2eMemory::new(), E2eMemory::new());
    let (mut ours_read, mut theirs_read) = (Reader::default(), Reader::default());
    let (mut cursor, mut went, mut said) = (0u64, 0usize, String::new());
    for step in 0..12 {
        let last = trimmed.packets.len() as u64;
        while cursor < last {
            let window = (cursor, last.min(cursor + 10));
            let ours = judge(&mut ours_by, &trimmed, &map, &text);
            let theirs = judge(&mut theirs_by, &whole, &map, &text);
            let mut held = 0;
            for (list, (_, _, rows)) in trimmed.d.message_lists_with_origin().enumerate() {
                let first_held = rows.produced() - rows.len() as u64;
                for produced in first_held..rows.produced() {
                    for record in 0..BATCH as u32 {
                        let judged = ours.get(list, produced, record);
                        assert_eq!(
                            format!("{judged:?}"),
                            format!("{:?}", theirs.get(list, produced, record)),
                            "step {step}: list {list}, row {produced}, record {record}"
                        );
                        held += usize::from(judged.is_some());
                    }
                }
            }
            assert_eq!(ours.len(), held, "step {step}: kept of a row not held");
            went = theirs.len() - ours.len();

            let declared = (&map, text.as_str());
            let read = ours_read.window(&trimmed, declared, &ours, window);
            assert_eq!(
                read,
                theirs_read.window(&trimmed, declared, &theirs, window),
                "step {step}: {window:?}"
            );
            said.extend(read);
            cursor = window.1;
        }
        trimmed.grow(25);
        whole.grow(25);
    }
    assert!(went > 1_000, "the ceiling took rows: {went}");
    for word in [
        "\"crc_error\":true",
        "\"counter_reason\":\"repeat\"",
        "\"counter_reason\":\"none\"",
        "\"selected\":\"yes\"",
    ] {
        assert!(said.contains(word), "no row read {word}");
    }
}

/// FLOWS THAT OPEN ONE AFTER ANOTHER ARE JUDGED ACROSS, NOT AGAIN: each names a
/// sender no flow named before and sends a few frames, and after every packet
/// the judge has begun once, has taken each message once, and holds the
/// judgements one that met the whole capture at once holds.
#[test]
fn a_session_that_opens_does_not_begin_the_judge_again() {
    const FLOWS: usize = 5;
    let text = declarations();
    let map = installed(&text);
    let mut capture = Capture::new(0, None);
    capture.flows = FLOWS;
    let mut memory = E2eMemory::new();
    for flow in 0..FLOWS {
        let mut sends = Vec::from([
            (true, init_wire(&[flow as u8 + 1, 0x22, 0x33, 0x44])),
            (false, init_wire(&[0x55, 0x66, 0x77, 0x88])),
        ]);
        sends.extend([8usize, 9, 10, 20].map(|n| {
            let sample = push(sender_space(0, Some("demo/e2e/a")), &capture.frames[n]);
            (true, frame_carrying(&sample))
        }));
        for (from_low, message) in sends {
            capture.send(flow, from_low, &message);
            let ours = judge(&mut memory, &capture, &map, &text);
            let fresh = judge(&mut E2eMemory::new(), &capture, &map, &text);
            assert_eq!(ours.len(), fresh.len());
            for (list, (_, _, rows)) in capture.d.message_lists_with_origin().enumerate() {
                for produced in 0..rows.produced() {
                    assert_eq!(
                        format!("{:?}", ours.get(list, produced, 0)),
                        format!("{:?}", fresh.get(list, produced, 0)),
                        "flow {flow}: list {list}, row {produced}"
                    );
                }
            }
        }
    }
    let judged = judge(&mut memory, &capture, &map, &text).len();
    assert_eq!(judged, 4 * FLOWS, "every sample was judged");
    let stats = memory.stats();
    assert_eq!(
        (stats.restarts, stats.messages_folded),
        (1, capture.packets.len() as u64),
        "{stats:?}"
    );
}
