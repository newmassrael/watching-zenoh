// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A STREAM FLOW THAT COMES TO STAND IN FRONT OF THE DATAGRAM FLOWS MOVES THEIR
//! LISTS AND BEGINS NOTHING AGAIN.
//!
//! The documents write stream flows first, so a peer that reconnects over a
//! stream gives every datagram list of the capture another place. The lists are
//! the ones they were, and every reading kept between calls holds what it keeps
//! of them by their place: each is asked here after every connection of a peer
//! that comes back forty times, beside a session on a datagram flow and a flow
//! nobody named, both of which go on declaring, publishing, asking and moving
//! split messages across every move.
//!
//! **Equality.** Every document of a kept reading is the one a reading that
//! begins again writes, byte for byte.
//!
//! **Work.** Each began once and folded each message once.

use alloc::string::String;
use alloc::vec::Vec;

use crate::census_json::{census_json_where, census_json_where_resumable};
use crate::datagram_tests::{
    frame_carrying, push, scout_message, sender_space, udp_packet, SCOUT_GROUP,
};
use crate::e2e_row_tests::frame;
use crate::e2e_selector_tests::declarations as e2e_rules;
use crate::exchange::tests::{declare_kexpr, request_query, response_final};
use crate::field_values::{field_values_since, ValuesAsk, ValuesMemory};
use crate::fields_json::{fields_json_since_judged, FieldsMemory, Since};
use crate::filter::Filter;
use crate::interest::tests::{declare_sub_solicited, interest_subs, undeclare_sub};
use crate::link::LINKTYPE_ETHERNET;
use crate::node::{nodes, NodeMemory};
use crate::payload::formats::FormatMap;
use crate::segment_row_tests::{declarations as segment_rules, piece as segment};
use crate::selection_json::{
    selection_since_json_coordinated, Declared, SelectionMemory, SelectionWindow,
};
use crate::selection_since_tests::{init_wire, Numbering, Reconnecting};
use crate::transfer_ledger_tests::{offer, piece};
use crate::transfer_rule_tests::declarations as transfer_rules;
use crate::transfers_json::{transfers_since_json, TransfersMemory};
use crate::{CensusMemory, Dissection, E2eMemory, MessageListOrigin};

const LOW: [u8; 4] = [10, 0, 0, 1];
const HIGH: [u8; 4] = [10, 0, 0, 2];

/// The port of the datagram flow whose ends named themselves.
pub(crate) const SESSION: u16 = 43210;
/// The port of the one whose ends never did.
const UNNAMED: u16 = 44000;

/// How many times the peer comes back.
const CONNECTIONS: u8 = 40;

/// A capture grown one packet at a time, a packet a millisecond.
pub(crate) struct Capture {
    pub(crate) d: Dissection,
    packets: Vec<Vec<u8>>,
    pub(crate) numbering: Numbering,
    pub(crate) wire: Reconnecting,
}

impl Capture {
    /// The datagram flows before any connection: one that scouts, and the two
    /// that carry records, each with an alias declared, a query open, a
    /// question about subscribers unanswered and the first piece of a message.
    pub(crate) fn opening() -> Self {
        let mut c = Self {
            d: Dissection::new(),
            packets: Vec::new(),
            numbering: Numbering::default(),
            wire: Reconnecting::default(),
        };
        c.raw(udp_packet(LOW, 50_000, SCOUT_GROUP, 7446, &scout_message()));
        c.udp(SESSION, true, &init_wire(&[0x31, 0xC3, 0xC3, 0xC3]));
        c.udp(SESSION, false, &init_wire(&[0x42, 0xD4, 0xD4, 0xD4]));
        for port in [SESSION, UNNAMED] {
            c.record(port, true, &declare_kexpr(7, "demo/temp"));
            c.record(
                port,
                true,
                &request_query(1, sender_space(0, Some("demo/q"))),
            );
            c.record(port, true, &interest_subs(5, true, true, "demo/**"));
            c.put(port, "demo/large", &segment(1, 1, 0..6));
        }
        c.put(SESSION, "demo/ctl/open", &offer(1, 257, 160));
        c
    }

    /// What the datagram flows carry after connection `n`: each part of it goes
    /// on with something the flow began before the connection came.
    fn follow(&mut self, n: u8) {
        let rid = wz_session_core::wire_id::RequestId::from(n) + 1;
        for (port, framed) in [(SESSION, "demo/e2e/a"), (UNNAMED, "demo/e2e/b")] {
            self.record(port, true, &push(sender_space(7, None), &[n; 4]));
            // An alias nobody has declared until the tenth connection.
            self.record(port, true, &push(sender_space(9, None), &[n; 4]));
            self.record(port, false, &response_final(rid));
            let query = request_query(rid + 1, sender_space(0, Some("demo/q")));
            self.record(port, true, &query);
            self.put(port, framed, &frame(u64::from(n) + 1, b"body"));
            self.put(port, "demo/large", &segment(1, n + 1, 6..11));
            self.put(port, "demo/large", &segment(1, n + 2, 0..6));
            match n {
                3 => self.record(port, false, &declare_sub_solicited(11, "demo/temp", 5)),
                6 => self.record(port, false, &undeclare_sub(11)),
                9 => self.record(port, true, &declare_kexpr(9, "demo/late")),
                _ => {}
            }
        }
        let last = n + 1 == CONNECTIONS;
        self.put(
            SESSION,
            "demo/ctl/part",
            &piece(1, u64::from(n), last, &[n; 4]),
        );
    }

    fn reconnect(&mut self, n: u8) {
        for (from_low, message) in Reconnecting::connection(n) {
            let packet = self.wire.packet(n, from_low, &message);
            self.raw(packet);
        }
    }

    pub(crate) fn raw(&mut self, packet: Vec<u8>) {
        let at = self.packets.len();
        let ns = at as u64 * 1_000_000;
        self.d
            .push_packet_at_nanos(LINKTYPE_ETHERNET, at, Some(ns), &packet);
        self.packets.push(packet);
    }

    fn udp(&mut self, port: u16, from_low: bool, message: &[u8]) {
        self.raw(if from_low {
            udp_packet(LOW, port, HIGH, 7447, message)
        } else {
            udp_packet(HIGH, 7447, LOW, port, message)
        });
    }

    pub(crate) fn record(&mut self, port: u16, from_low: bool, record: &[u8]) {
        self.udp(port, from_low, &frame_carrying(record));
    }

    pub(crate) fn put(&mut self, port: u16, key: &str, payload: &[u8]) {
        self.record(port, true, &push(sender_space(0, Some(key)), payload));
    }

    fn produced(&self) -> u64 {
        self.d
            .message_lists()
            .map(|(_, rows)| rows.produced())
            .sum()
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

/// The selectors asked: one whose word moves when a query closes, one that reads
/// a key through its flow's declarations, and one that reads the judge.
const SELECTORS: [&str; 3] = ["closed == no", "key == demo/temp", "e2e == error"];

/// Every reading of a capture that is kept between calls.
pub(crate) struct Readings {
    selections: [SelectionMemory; 3],
    census: CensusMemory,
    history: CensusMemory,
    nodes: NodeMemory,
    judge: E2eMemory,
    pub(crate) fields: FieldsMemory,
    values: ValuesMemory,
}

impl Readings {
    pub(crate) fn new() -> Self {
        Self {
            selections: Default::default(),
            census: CensusMemory::new(),
            history: CensusMemory::over_history(),
            nodes: NodeMemory::new(),
            judge: E2eMemory::new(),
            fields: FieldsMemory::new(),
            values: ValuesMemory::new(),
        }
    }

    /// Forget every message folded, and nothing a document has told its reader:
    /// what a selection said is what its `revised` is told against.
    pub(crate) fn begin_again(&mut self) {
        let mut selections = core::mem::take(&mut self.selections);
        for selection in &mut selections {
            selection.begin_again();
        }
        *self = Self {
            selections,
            ..Self::new()
        };
    }

    /// Every document of `c` for the rows after `after`.
    pub(crate) fn documents(
        &mut self,
        c: &Capture,
        (map, text): (&FormatMap<'_>, &str),
        after: u64,
    ) -> Vec<(&'static str, String)> {
        let ids = &c.numbering;
        let judged = self
            .judge
            .advance(&c.d, map, text, ids, None)
            .expect("nothing stops the walk");
        let mut out = Vec::new();
        for (selector, memory) in SELECTORS.into_iter().zip(&mut self.selections) {
            let document = selection_since_json_coordinated(
                &c.d,
                &Filter::parse(selector).expect("parses"),
                Some(Declared {
                    map,
                    text,
                    judged: Some(&judged),
                }),
                ids,
                SelectionWindow {
                    after_seq: after,
                    through_seq: ids.issued,
                },
                memory,
            );
            out.push((selector, document));
        }
        let any = Filter::any();
        for (name, memory) in [("census", &mut self.census), ("history", &mut self.history)] {
            out.push((name, census_json_where_resumable(&c.d, &any, memory)));
        }
        out.push(("nodes", alloc::format!("{:?}", self.nodes.nodes(&c.d))));
        let fields = fields_json_since_judged(
            &c.d,
            &c.file(),
            Some(map),
            Some(&judged),
            text,
            ids,
            Since {
                after_seq: after,
                through_seq: ids.issued,
            },
            &mut self.fields,
            None,
        );
        out.push(("fields", fields.expect("nothing stops the walk")));
        let values = field_values_since(
            &c.d,
            ids,
            ValuesAsk {
                declarations: text,
                selector: "",
                filter: &any,
                asked: "1".into(),
                limit: crate::value_limit::ValueLimit::NONE,
                after_seq: after,
                through_seq: ids.issued,
            },
            &mut self.values,
            &mut self.judge,
            None,
        );
        out.push(("values", values.expect("a document")));
        let table =
            transfers_since_json(&c.d, ids, &self.judge, text, 0, &mut TransfersMemory::new());
        out.push(("transfers", table));
        out
    }

    /// `(times it began, messages it folded)` of each reading, for one plane.
    pub(crate) fn work(&self) -> Vec<(&'static str, u64, u64)> {
        let folded = |name, stats: crate::FoldStats, planes: u64| {
            assert_eq!(stats.messages_folded % planes, 0, "{name}: {stats:?}");
            (
                name,
                stats.restarts / planes,
                stats.messages_folded / planes,
            )
        };
        let mut out: Vec<_> = SELECTORS
            .into_iter()
            .zip(&self.selections)
            .map(|(selector, memory)| folded(selector, memory.work().fold, 1))
            .collect();
        for (name, memory) in [("census", &self.census), ("history", &self.history)] {
            out.push(folded(name, memory.stats(), 4));
        }
        let nodes = self.nodes.stats();
        out.push(("nodes", nodes.restarts, nodes.messages_folded));
        out.push(folded("judge", self.judge.stats(), 1));
        out.push(folded("fields, pairing", self.fields.pairing_work(), 1));
        out.push(folded("values", self.values.stats(), 1));
        let nodes = self.values.node_stats();
        out.push(("values, nodes", nodes.restarts, nodes.messages_folded));
        out
    }
}

#[test]
fn every_kept_reading_goes_on_behind_forty_reconnections() {
    // The segment rules end in one that takes every key, so they come last.
    let text = alloc::format!("{}{}\n{}", e2e_rules(), transfer_rules(), segment_rules(""));
    let mut map = FormatMap::new();
    map.declare_all(&text).expect("declarations install");
    let mut c = Capture::opening();
    let (mut kept, mut again) = (Readings::new(), Readings::new());
    let (mut cursor, mut said) = (0u64, String::new());
    for step in 0..=CONNECTIONS {
        if let Some(n) = step.checked_sub(1) {
            c.reconnect(n);
            c.follow(n);
        }
        c.numbering.drain(&c.d);
        again.begin_again();
        let ours = kept.documents(&c, (&map, &text), cursor);
        let theirs = again.documents(&c, (&map, &text), cursor);
        for ((name, ours), (_, theirs)) in ours.iter().zip(&theirs) {
            assert_eq!(ours, theirs, "after {step} connections: {name}");
            said.push_str(ours);
        }
        assert_eq!(
            census_json_where(&c.d, &Filter::any()),
            ours[SELECTORS.len()].1,
            "after {step} connections: the census of the capture"
        );
        assert_eq!(
            alloc::format!("{:?}", nodes(&c.d)),
            ours[SELECTORS.len() + 2].1,
            "after {step} connections: the nodes of the capture"
        );
        cursor = c.numbering.issued;
    }

    let every = c.produced();
    let want: Vec<_> = kept
        .work()
        .iter()
        .map(|(name, _, _)| (*name, 1, every))
        .collect();
    assert_eq!(kept.work(), want, "(times begun, messages folded)");
    let walked = kept.fields.stats();
    assert_eq!(
        (walked.restarted, walked.resumed, walked.compared),
        (1, u64::from(CONNECTIONS), 0),
        "{walked:?}"
    );
    for (selector, memory) in SELECTORS.iter().zip(&kept.selections) {
        assert_eq!(memory.work().whole, 1, "{selector}: {:?}", memory.work());
    }

    // ANTI-VACUITY: the lists moved at every connection, and what the flows
    // began before one was read to its end after it.
    let moved =
        c.d.message_lists_with_origin()
            .position(|(_, origin, _)| origin == MessageListOrigin::Datagram);
    assert_eq!(moved, Some(usize::from(CONNECTIONS)));
    for word in [
        "\"was\":\"yes\"",
        "\"place\":\"closing\"",
        "\"counter_reason\":\"none\"",
        "demo/late",
    ] {
        assert!(said.contains(word), "no reading said {word}");
    }
}
