// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! THE SELECTION SINCE DOCUMENT OF A MEMORY THAT GOES ON IS THE ONE A MEMORY THAT
//! BEGINS AGAIN WRITES, and what the first did to get there.
//!
//! Two things are held, as for the census's memory (`crate::ordered_fold_tests`),
//! and neither is a clock.
//!
//! **Equality.** At every step of a growing capture, asked from the cursor the
//! last document gave, the document a kept memory writes is the document a memory
//! that judges from the first message and reads every row writes
//! ([`SelectionMemory::begin_again`] before each call), byte for byte, with the
//! same words remembered. That memory is what every call was before the planes
//! were kept, so the equality is the claim that keeping them changed no word, no
//! row, no `revised` entry and no order.
//!
//! **Work.** [`SelectionWork`] says how many messages the planes folded, how often
//! they began again, how many rows were read and how many calls read every row. A
//! capture that only grows must fold each message once and read every row only on
//! the first call; equality alone would pass a memory that walked everything every
//! time, which is the cost this memory exists to remove.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::datagram_tests::{
    frame_carrying, framed_keepalive, open_datagram, push, scout_message, sender_space,
    tcp_packet_on, tcp_packet_reverse, tcp_packet_reverse_on, udp_packet, SCOUT_GROUP,
};
use crate::exchange::tests::{request_query, response_final, response_reply};
use crate::fields_json::RowCoordinates;
use crate::filter::Filter;
use crate::link::{FlowKey, LINKTYPE_ETHERNET};
use crate::selection_json::{
    selection_since_json_coordinated, SelectionMemory, SelectionWindow, SelectionWork,
};
use crate::{Dissection, DissectionLimits, MessageListOrigin};

const LOW: [u8; 4] = [10, 0, 0, 1];
const HIGH: [u8; 4] = [10, 0, 0, 2];

/// What names a list for good, where its place among the lists does not.
type ListName = (FlowKey, MessageListOrigin);

/// Row numbers handed out as a handle hands them: every row a list produced and
/// the numbering has not seen takes the next number, in list order, at each
/// drain. A list is known by its name, so its rows keep their numbers and it
/// keeps its id when a flow appears in front of it.
#[derive(Default)]
pub(crate) struct Numbering {
    /// The name at each place of the enumeration as it stands.
    places: Vec<ListName>,
    /// Each list's id, and the rows of it numbered so far.
    lists: BTreeMap<ListName, (u64, u64)>,
    rows: BTreeMap<(ListName, u64), u64>,
    scouting: BTreeMap<(FlowKey, u64), u64>,
    scouting_reached: BTreeMap<FlowKey, u64>,
    pub(crate) issued: u64,
}

impl Numbering {
    pub(crate) fn drain(&mut self, d: &Dissection) {
        self.places.clear();
        for (flow, origin, frames) in d.message_lists_with_origin() {
            let name = (flow, origin);
            self.places.push(name);
            let next_id = self.lists.len() as u64;
            let (_, reached) = self.lists.entry(name).or_insert((next_id, 0));
            let first = frames.produced() - frames.len() as u64;
            for produced in (*reached).max(first)..frames.produced() {
                self.issued += 1;
                self.rows.insert((name, produced), self.issued);
            }
            *reached = frames.produced();
        }
        for flow in d.datagram_flows() {
            let scouting = flow.scouting();
            let reached = self.scouting_reached.entry(flow.flow).or_insert(0);
            let first = scouting.produced() - scouting.len() as u64;
            for produced in (*reached).max(first)..scouting.produced() {
                self.issued += 1;
                self.scouting.insert((flow.flow, produced), self.issued);
            }
            *reached = scouting.produced();
        }
    }
}

impl RowCoordinates for Numbering {
    fn list_id(&self, list: usize) -> Option<u64> {
        self.lists.get(self.places.get(list)?).map(|(id, _)| *id)
    }

    fn scouting_list_id(&self, _flow: &FlowKey) -> Option<u64> {
        Some(1_000)
    }

    fn row_seq(&self, list: usize, produced: u64) -> Option<u64> {
        self.rows.get(&(*self.places.get(list)?, produced)).copied()
    }

    fn scouting_row_seq(&self, flow: &FlowKey, produced: u64) -> Option<u64> {
        self.scouting.get(&(*flow, produced)).copied()
    }
}

/// A capture grown one packet at a time, a memory that goes on beside it, and
/// one that begins again at every call.
struct Growing {
    d: Dissection,
    packets: usize,
    numbering: Numbering,
    filter: Filter,
    kept: SelectionMemory,
    again: SelectionMemory,
    /// The cursor the last document gave.
    cursor: u64,
}

impl Growing {
    fn new(d: Dissection, selector: &str) -> Self {
        Self {
            d,
            packets: 0,
            numbering: Numbering::default(),
            filter: Filter::parse(selector).expect("the selector parses"),
            kept: SelectionMemory::default(),
            again: SelectionMemory::default(),
            cursor: 0,
        }
    }

    fn raw_at(&mut self, at: Option<u64>, packet: &[u8]) {
        self.d
            .push_packet_at(LINKTYPE_ETHERNET, self.packets, at, packet);
        self.packets += 1;
    }

    /// The instant of the next packet, for a step whose packets carry one: the
    /// first of them is where the capture begins, so every one must.
    fn clock(&self) -> Option<u64> {
        Some(self.packets as u64 * 7)
    }

    fn udp_at(&mut self, at: Option<u64>, from_low: bool, sport: u16, record: &[u8]) {
        let wire = frame_carrying(record);
        let packet = if from_low {
            udp_packet(LOW, sport, HIGH, 7447, &wire)
        } else {
            udp_packet(HIGH, 7447, LOW, sport, &wire)
        };
        self.raw_at(at, &packet);
    }

    fn udp(&mut self, from_low: bool, record: &[u8]) {
        self.udp_at(None, from_low, 43210, record);
    }

    /// One UDP datagram carrying the transport message `wire` as it is.
    fn udp_wire(&mut self, from_low: bool, wire: &[u8]) {
        let packet = if from_low {
            udp_packet(LOW, 43210, HIGH, 7447, wire)
        } else {
            udp_packet(HIGH, 7447, LOW, 43210, wire)
        };
        self.raw_at(self.clock(), &packet);
    }

    /// Ask both memories from `after` and require the same bytes; hand back the
    /// document and what the kept memory did for it.
    fn ask_from(&mut self, after: u64, step: &str) -> (String, SelectionWork) {
        self.numbering.drain(&self.d);
        let window = SelectionWindow {
            after_seq: after,
            through_seq: self.numbering.issued,
        };
        let before = self.kept.work();
        let kept = selection_since_json_coordinated(
            &self.d,
            &self.filter,
            None,
            &self.numbering,
            window,
            &mut self.kept,
        );
        self.again.begin_again();
        let again = selection_since_json_coordinated(
            &self.d,
            &self.filter,
            None,
            &self.numbering,
            window,
            &mut self.again,
        );
        assert_eq!(
            kept, again,
            "{step}: the memory that went on wrote another document than one that \
             began again"
        );
        self.cursor = window.through_seq;
        (kept, delta(before, self.kept.work()))
    }

    /// Ask from the cursor the last document gave.
    fn ask(&mut self, step: &str) -> (String, SelectionWork) {
        self.ask_from(self.cursor, step)
    }
}

fn delta(before: SelectionWork, after: SelectionWork) -> SelectionWork {
    SelectionWork {
        fold: crate::FoldStats {
            messages_folded: after.fold.messages_folded - before.fold.messages_folded,
            restarts: after.fold.restarts - before.fold.restarts,
            resumes: after.fold.resumes - before.fold.resumes,
        },
        rows_read: after.rows_read - before.rows_read,
        continued: after.continued - before.continued,
        whole: after.whole - before.whole,
        forgets: after.forgets - before.forgets,
    }
}

/// The selectors the planes answer differently: by kind, key and direction at
/// the record, by the outcome at the exchange's close, by a message's name at
/// the row, and none.
const SELECTORS: [&str; 10] = [
    "",
    "kind == query",
    "kind == put or kind == del",
    "key == demo/**",
    "dir == b",
    "closed == no",
    "closed == yes",
    "replies >= 1",
    "msg == ResponseFinal",
    "not kind == put",
];

/// THE CASE THE DOOR IS FOR, on forty generated captures: requests that close,
/// stay open, are opened again before they closed, closes of requests the
/// capture never held, replies and pushes, one packet at a time, asked from the
/// cursor each time. Every document equals the one a memory that begins again
/// writes, and the kept memory folded each message once and read every row only
/// on its first call.
#[test]
fn a_memory_that_goes_on_writes_what_one_that_begins_again_writes() {
    for seed in 0..40 {
        let (records, _) = crate::selection_json::tests::generated(seed);
        for selector in SELECTORS {
            let mut g = Growing::new(Dissection::new(), selector);
            let mut revised = 0usize;
            for (i, (from_low, at, record)) in records.iter().enumerate() {
                g.udp_at(*at, *from_low, 43210, record);
                let (doc, _) = g.ask(&alloc::format!("seed {seed}, {selector}, record {i}"));
                revised += doc.matches("\"was\":").count();
            }
            let work = g.kept.work();
            assert_eq!(work.whole, 1, "seed {seed}, {selector}: {work:?}");
            assert_eq!(
                work.continued,
                records.len() as u64 - 1,
                "seed {seed}, {selector}: {work:?}"
            );
            assert_eq!(work.fold.restarts, 1, "seed {seed}, {selector}: {work:?}");
            assert_eq!(
                work.fold.messages_folded,
                records.len() as u64,
                "seed {seed}, {selector}: each message is folded once"
            );
            // ANTI-VACUITY: the outcome terms move a request's word when its
            // exchange closes, so the comparison above met revised rows.
            if selector == "closed == no" && seed == 0 {
                assert!(revised > 0, "the generated capture revised no row");
            }
        }
    }
}

/// THE ROWS READ ARE THE NEW ONES AND THE OPEN REQUESTS. A session of queries
/// each closed before the next opens: every call reads the rows that arrived,
/// and the request still open, once.
#[test]
fn a_call_reads_what_arrived_and_the_requests_still_open() {
    let mut g = Growing::new(Dissection::new(), "closed == no");
    let mut open_before = 0u64;
    let mut calls = 0u64;
    for round in 1..=6u32 {
        for (from_low, record, open_after) in [
            (
                true,
                request_query(round, sender_space(0, Some("demo/q"))),
                1,
            ),
            (
                false,
                response_reply(round, sender_space(0, Some("demo/q")), b"ok"),
                1,
            ),
            (false, response_final(round), 0),
            (
                true,
                push(sender_space(0, Some("demo/p")), &[round as u8; 4]),
                0,
            ),
        ] {
            g.udp(from_low, &record);
            let (_, work) = g.ask(&alloc::format!("round {round}"));
            calls += 1;
            // The first call reads its one row whole; every later one goes on.
            assert_eq!(work.whole, u64::from(calls == 1), "round {round}: {work:?}");
            assert_eq!(
                work.rows_read,
                1 + open_before,
                "round {round}: the row that arrived and each request open before it"
            );
            open_before = open_after;
        }
    }
    assert_eq!(g.kept.work().whole, 1, "{:?}", g.kept.work());
}

/// A STREAM AND A DATAGRAM FLOW, with a selector that reads a `zid`: the grouping
/// changes as the handshakes name nodes, and again when a datagram node whose zid
/// begins like the first is named. Each of those begins the planes again and
/// reads every row; the stream traffic between continues in its capture order,
/// and every document equals one that begins again.
#[test]
fn a_zid_selector_follows_the_nodes_and_the_stream_order() {
    let mut g = Growing::new(Dissection::new(), "zid == a1a1a1a1");
    let mut seq_low = 0u32;
    let mut seq_high = 0u32;
    let init_a = framed(&init_wire(&[0xA1, 0xA1, 0xA1, 0xA1]));
    let init_b = framed(&init_wire(&[0xB2, 0xB2, 0xB2, 0xB2]));
    g.raw_at(None, &tcp_packet_on(1111, seq_low, &init_a));
    seq_low += init_a.len() as u32;
    g.ask("first INIT, stream");
    g.raw_at(None, &tcp_packet_reverse(seq_high, &init_b));
    seq_high += init_b.len() as u32;
    g.ask("second INIT, stream");
    let whole_after_handshake = g.kept.work().whole;
    for round in 0..8u64 {
        let record = push(sender_space(0, Some("demo/z")), &[round as u8; 12]);
        let wire = framed(&frame_carrying(&record));
        if round % 2 == 0 {
            g.raw_at(None, &tcp_packet_on(1111, seq_low, &wire));
            seq_low += wire.len() as u32;
        } else {
            g.raw_at(None, &tcp_packet_reverse(seq_high, &wire));
            seq_high += wire.len() as u32;
        }
        let (_, work) = g.ask(&alloc::format!("stream traffic {round}"));
        assert_eq!(work.whole, 0, "round {round}: {work:?}");
        assert_eq!(work.fold.messages_folded, 1, "round {round}: {work:?}");
    }
    assert_eq!(g.kept.work().whole, whole_after_handshake);
    g.udp_wire(true, &init_wire(&[0xA1, 0xA1, 0xA1, 0xA1, 0x77]));
    let (_, work) = g.ask("another node whose zid begins like the first");
    assert_eq!(work.whole, 1, "{work:?}");
}

/// A STREAM MESSAGE DECODED AFTER A PACKET THAT FOLLOWED IT (a segment held
/// behind a gap) sorts before a row already written: the planes go back to where
/// the stream was waiting, the rows that followed are read again, and the
/// document still equals one that begins again.
#[test]
fn a_message_held_behind_a_gap_reads_again_what_followed_it() {
    let mut g = Growing::new(Dissection::new(), "msg == KeepAlive");
    g.raw_at(None, &tcp_packet_on(1111, 0, &framed_keepalive()));
    g.ask("the stream begins");
    g.raw_at(None, &tcp_packet_on(1111, 6, &framed_keepalive()));
    g.ask("a held segment");
    g.udp(true, &push(sender_space(0, Some("demo/a")), &[1u8; 12]));
    g.ask("a datagram message");
    g.udp(true, &push(sender_space(0, Some("demo/a")), &[2u8; 12]));
    let (_, work) = g.ask("continued");
    assert_eq!(work.whole, 0, "{work:?}");
    g.raw_at(None, &tcp_packet_on(1111, 3, &framed_keepalive()));
    let (_, work) = g.ask("the gap fills");
    assert_eq!((work.whole, work.fold.restarts), (0, 0), "{work:?}");
    // The two messages released, and the two datagrams that followed.
    assert_eq!(
        (work.fold.messages_folded, work.rows_read),
        (4, 4),
        "{work:?}"
    );
}

/// A CURSOR BELOW THE ONE THE LAST DOCUMENT GAVE reads every row, since the rows
/// between were never written by the memory's reckoning; the planes still go on.
#[test]
fn a_cursor_below_the_last_one_reads_every_row_and_folds_nothing_again() {
    let mut g = Growing::new(Dissection::new(), "closed == no");
    for round in 1..=4u32 {
        g.udp(true, &request_query(round, sender_space(0, Some("demo/q"))));
        g.ask(&alloc::format!("request {round}"));
    }
    g.udp(false, &response_final(2));
    // Behind the last cursor (4), and at the request the close revises (2).
    let (doc, work) = g.ask_from(2, "a cursor behind");
    assert_eq!(work.whole, 1, "{work:?}");
    assert_eq!(work.fold.restarts, 0, "{work:?}");
    assert_eq!(work.fold.messages_folded, 1, "{work:?}");
    assert!(
        doc.contains("\"was\":\"yes\""),
        "the closed request is revised: {doc}"
    );
    let (_, work) = g.ask("from the cursor again");
    assert_eq!(work.whole, 0, "{work:?}");
}

/// BETWEEN CALLS THE PLANES KEEP ONLY THE ROWS WHOSE WORD CAN STILL MOVE. Forty
/// pushes and four queries nothing closes, asked at every step: the planes give
/// up the verdict of each push once its word is said, and keep what the open
/// exchanges need. A cursor at 0 afterwards reads every row, the pushes' words
/// from what the memory said, and the document is still the one a memory that
/// begins again writes (`ask_from` holds the two equal).
#[test]
fn between_calls_the_planes_keep_only_the_rows_whose_word_can_still_move() {
    let mut g = Growing::new(Dissection::new(), "kind == put");
    for round in 1..=40u32 {
        g.udp(
            true,
            &push(sender_space(0, Some("demo/p")), &[round as u8; 4]),
        );
        if round % 10 == 0 {
            g.udp(true, &request_query(round, sender_space(0, Some("demo/q"))));
        }
        g.ask(&alloc::format!("round {round}"));
    }
    let kept = g.kept.kept_entries();
    assert!(
        kept <= 16,
        "the planes kept {kept} entries for 4 open exchanges: {:?}",
        g.kept.work()
    );
    assert!(g.kept.work().forgets >= 1, "{:?}", g.kept.work());

    // ANTI-VACUITY: a memory whose planes never give a row up holds the forty.
    let mut keeps = SelectionMemory::keeping_everything();
    let window = SelectionWindow {
        after_seq: 0,
        through_seq: g.numbering.issued,
    };
    let all =
        selection_since_json_coordinated(&g.d, &g.filter, None, &g.numbering, window, &mut keeps);
    assert!(keeps.kept_entries() >= 40, "{}", keeps.kept_entries());

    let (doc, work) = g.ask_from(0, "every row, from the start");
    assert_eq!(work.whole, 1, "{work:?}");
    assert_eq!(work.fold.restarts, 0, "the planes went on: {work:?}");
    assert_eq!(
        doc.matches("\"selected\":\"yes\"").count(),
        40,
        "every push reads yes from what was said: {doc}"
    );
    let rows_on = |doc: &str| {
        doc.split_once("\"rows\":")
            .map(|(_, rest)| String::from(rest))
    };
    assert_eq!(
        rows_on(&doc),
        rows_on(&all),
        "the rows are those a memory that kept every verdict writes"
    );
}

/// A CEILING THAT TRIMS THE FRONT does not begin the planes again: they go on
/// across the trim, so a call after it folds what arrived, and the rows the
/// ceiling took are in no document. The words of the held rows can differ from a
/// walk over what is held where they depended on what was taken (that is the
/// point of going on), so this holds the rows and the work, not the bytes.
#[test]
fn a_ceiling_that_trims_the_front_does_not_begin_the_planes_again() {
    let limits = DissectionLimits {
        frames_per_flow: Some(6),
        ..DissectionLimits::default()
    };
    let mut d = Dissection::with_limits(limits);
    let filter = Filter::parse("kind == query").expect("parses");
    let mut numbering = Numbering::default();
    let mut memory = SelectionMemory::default();
    let mut cursor = 0u64;
    for (packets, round) in (1..=30u32).enumerate() {
        let record = if round % 3 == 0 {
            response_final(round - 1)
        } else {
            request_query(round, sender_space(0, Some("demo/q")))
        };
        let wire = frame_carrying(&record);
        let packet = if round % 3 == 0 {
            udp_packet(HIGH, 7447, LOW, 43210, &wire)
        } else {
            udp_packet(LOW, 43210, HIGH, 7447, &wire)
        };
        d.push_packet(LINKTYPE_ETHERNET, packets, &packet);
        numbering.drain(&d);
        let through = numbering.issued;
        let doc = selection_since_json_coordinated(
            &d,
            &filter,
            None,
            &numbering,
            SelectionWindow {
                after_seq: cursor,
                through_seq: through,
            },
            &mut memory,
        );
        // The one new row, and only it: a query's word does not move at its close.
        assert!(
            doc.contains(&alloc::format!("\"rows\":[{{\"seq\":{through},")),
            "round {round}: {doc}"
        );
        assert_eq!(doc.matches("\"seq\":").count(), 1, "round {round}: {doc}");
        cursor = through;
    }
    let work = memory.work();
    assert_eq!(work.whole, 1, "{work:?}");
    assert_eq!(work.fold.restarts, 1, "{work:?}");
    assert_eq!(work.fold.messages_folded, 30, "{work:?}");
}

/// A HANDLE UNDER A CEILING HOLDS THE PLANES OF THE ROWS IT HOLDS. Thousands of
/// exchanges, some left open, through a list that holds six messages: the
/// planes give up the rows the ceiling took instead of beginning again, so they
/// fold each message once and stay near what the list holds, and every document
/// is the one a memory whose planes keep every row they took writes, byte for
/// byte.
///
/// The memory held against is not one that begins again: under a ceiling the
/// two differ by design (a final whose request the ceiling took is closed by
/// planes that went on and an orphan to planes begun over what is held; see
/// `selection_since_json_coordinated`). Giving rows up must change nothing a
/// document says, which is what keeping them shows.
#[test]
fn a_ceiling_makes_the_planes_give_up_the_rows_it_took() {
    const ROUNDS: wz_session_core::wire_id::RequestId = 900;
    for selector in [
        "kind == query",
        "closed == no",
        "key == demo/**",
        "msg == ResponseFinal",
    ] {
        let limits = DissectionLimits {
            frames_per_flow: Some(6),
            ..DissectionLimits::default()
        };
        let mut d = Dissection::with_limits(limits);
        let filter = Filter::parse(selector).expect("the selector parses");
        let mut numbering = Numbering::default();
        let mut forgets = SelectionMemory::default();
        let mut keeps = SelectionMemory::keeping_everything();
        let (mut packets, mut cursor, mut most_kept) = (0usize, 0u64, 0usize);
        for round in 1..=ROUNDS {
            // Every fifth request is never closed, so open exchanges outlive
            // the rows that carried them.
            let closes = round % 5 != 0;
            let mut records = alloc::vec![
                (true, request_query(round, sender_space(0, Some("demo/q")))),
                (
                    false,
                    response_reply(round, sender_space(0, Some("demo/q")), b"ok"),
                ),
            ];
            if closes {
                records.push((false, response_final(round)));
            }
            records.push((
                true,
                push(sender_space(0, Some("demo/p")), &[round as u8; 4]),
            ));
            for (from_low, record) in records {
                let wire = frame_carrying(&record);
                let packet = if from_low {
                    udp_packet(LOW, 43210, HIGH, 7447, &wire)
                } else {
                    udp_packet(HIGH, 7447, LOW, 43210, &wire)
                };
                d.push_packet(LINKTYPE_ETHERNET, packets, &packet);
                packets += 1;
                numbering.drain(&d);
                let window = SelectionWindow {
                    after_seq: cursor,
                    through_seq: numbering.issued,
                };
                let given_up = selection_since_json_coordinated(
                    &d,
                    &filter,
                    None,
                    &numbering,
                    window,
                    &mut forgets,
                );
                let kept = selection_since_json_coordinated(
                    &d, &filter, None, &numbering, window, &mut keeps,
                );
                assert_eq!(
                    given_up, kept,
                    "{selector}, round {round}: giving rows up changed the document"
                );
                cursor = window.through_seq;
                most_kept = most_kept.max(forgets.kept_entries());
            }
        }
        let work = forgets.work();
        assert_eq!(work.fold.restarts, 1, "{selector}: {work:?}");
        assert_eq!(
            work.fold.messages_folded, packets as u64,
            "{selector}: each message is folded once"
        );
        assert_eq!(work.whole, 1, "{selector}: {work:?}");
        assert!(work.forgets >= 2, "{selector}: {work:?}");
        // ANTI-VACUITY: the memory held against kept the thousands of rows the
        // capture carried, and this one stayed near the floor and what the list
        // and the open exchanges hold.
        assert!(
            keeps.kept_entries() > most_kept,
            "{selector}: kept {} against {most_kept}",
            keeps.kept_entries()
        );
        assert!(most_kept < 2 * 1024 + 512, "{selector}: kept {most_kept}");
    }
}

/// A transport INIT naming `zid`.
pub(crate) fn init_wire(zid: &[u8]) -> Vec<u8> {
    let mut wire = alloc::vec![
        wz_session_core::wire_const::T_MID_INIT,
        0x09,
        (((zid.len() as u8) - 1) << 4) | 0x02,
    ];
    wire.extend_from_slice(zid);
    wire
}

/// A stream message: its length as a little-endian u16, then the message.
pub(crate) fn framed(message: &[u8]) -> Vec<u8> {
    let mut out = (message.len() as u16).to_le_bytes().to_vec();
    out.extend_from_slice(message);
    out
}

/// What a kept memory owes a selector while sessions open one after another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Across {
    /// It goes on across every one of them: no row's word can move by one.
    GoesOn,
    /// It begins again at every one of them: the selector reads the zids.
    BeginsAgain,
    /// It may begin again, for a reason that is not the session: the flow's
    /// zenoh word moved, or the rows and the lists the term picks did.
    Either,
}

/// Selectors over each field of the language, and what is owed under them. A
/// field with no arm here fails the test that walks the language's own list, so
/// one it gains is asked the question too.
fn selectors_over(field: &str) -> Vec<(&'static str, Across)> {
    use Across::{BeginsAgain, Either, GoesOn};
    match field {
        "key" => alloc::vec![("key == demo/p", GoesOn), ("key != demo/p", GoesOn)],
        "dir" => alloc::vec![("dir == b", GoesOn)],
        "kind" => alloc::vec![("kind == query", GoesOn), ("not kind == put", GoesOn)],
        "bytes" => alloc::vec![("bytes >= 4", GoesOn)],
        "time" => alloc::vec![("time >= 100", GoesOn)],
        "elapsed" => alloc::vec![("elapsed >= 100", GoesOn)],
        "offset" => alloc::vec![("offset >= 3", GoesOn)],
        "delay" => alloc::vec![("delay != 1", GoesOn)],
        // One client's zid whole, a prefix that begins one zid until the second
        // client and two or more from then on, the node every session shares,
        // and a zid beside a term that reads none.
        "zid" => alloc::vec![
            ("zid == a1a1a1a101", BeginsAgain),
            ("zid != a1a1a1a101", BeginsAgain),
            ("zid == a1a1a1a1", BeginsAgain),
            ("zid == b2b2b2b210", BeginsAgain),
            ("kind == put or zid == a1a1a1a102", BeginsAgain),
        ],
        "zids" => alloc::vec![("zids == a1a1a1a102", BeginsAgain)],
        "session" => alloc::vec![("session == a1a1a1a101/b2b2b2b210", BeginsAgain)],
        "replies" => alloc::vec![("replies >= 1", GoesOn)],
        "errs" => alloc::vec![("errs == 0", GoesOn)],
        "first_reply" => alloc::vec![("first_reply >= 0", GoesOn)],
        "completion" => alloc::vec![("completion >= 0", GoesOn)],
        "closed" => alloc::vec![("closed == no", GoesOn), ("closed == yes", GoesOn)],
        "value" => alloc::vec![("value == 0x01010101", GoesOn)],
        // A name an application binds: refused at parse until it is a `zid` term.
        "node" => Vec::new(),
        "msg" => alloc::vec![
            ("msg == Init", GoesOn),
            ("msg == Open", GoesOn),
            ("msg != Push", GoesOn),
        ],
        "src" => alloc::vec![("src == 10.0.0.1", GoesOn)],
        "dst" => alloc::vec![("dst == 10.0.0.1", GoesOn)],
        "addr" => alloc::vec![("addr == 10.0.0.2", GoesOn)],
        "sport" => alloc::vec![("sport == 40001", GoesOn)],
        "dport" => alloc::vec![("dport == 7447", GoesOn)],
        "port" => alloc::vec![("port != 40001", GoesOn)],
        "link" => alloc::vec![("link == tcp", GoesOn)],
        "flow" => alloc::vec![("flow == 1", Either), ("flow != 0", Either)],
        "packet" => alloc::vec![("packet >= 12", GoesOn)],
        "zenoh" => alloc::vec![("zenoh == yes", Either), ("zenoh == undecided", Either)],
        "e2e" => alloc::vec![("e2e == none", GoesOn)],
        "e2e.crc" => alloc::vec![("e2e.crc == ok", GoesOn)],
        "e2e.counter" => alloc::vec![("e2e.counter == unjudged", GoesOn)],
        "e2e.timeout" => alloc::vec![("e2e.timeout == ok", GoesOn)],
        "row" => alloc::vec![("row <= 12", Either)],
        "iface" => alloc::vec![("iface == eth0", GoesOn)],
        "iface.all" => alloc::vec![("iface.all != eth0", GoesOn)],
        other => panic!("the selector field {other} is asked nothing here"),
    }
}

/// The connections of one client that comes back under another zid each time,
/// from another port, to the same node: each one's next sequence numbers.
#[derive(Default)]
pub(crate) struct Reconnecting {
    next: BTreeMap<(u16, bool), u32>,
}

impl Reconnecting {
    /// The packets of connection `n`, in the order they are sent: its handshake
    /// (two INITs and two OPENs), a put, a query answered and closed, and one
    /// nothing closes.
    pub(crate) fn connection(n: u8) -> Vec<(bool, Vec<u8>)> {
        let q = || sender_space(0, Some("demo/q"));
        let rid = wz_session_core::wire_id::RequestId::from(n) * 2 + 1;
        alloc::vec![
            (true, init_wire(&[n + 1, 0xA1, 0xA1, 0xA1, 0xA1])),
            (false, init_wire(&[0x10, 0xB2, 0xB2, 0xB2, 0xB2])),
            (true, open_datagram(false)),
            (false, open_datagram(true)),
            (
                true,
                frame_carrying(&push(sender_space(0, Some("demo/p")), &[n + 1; 4])),
            ),
            (true, frame_carrying(&request_query(rid, q()))),
            (false, frame_carrying(&response_reply(rid, q(), b"ok"))),
            (false, frame_carrying(&response_final(rid))),
            (true, frame_carrying(&request_query(rid + 1, q()))),
        ]
    }

    /// The packet that carries `message` on connection `n`, after what its
    /// sender sent on it before.
    pub(crate) fn packet(&mut self, n: u8, from_low: bool, message: &[u8]) -> Vec<u8> {
        self.segment(n, from_low, &framed(message))
    }

    /// The packet that carries `bytes` of connection `n`'s stream, after what
    /// its sender sent on it before.
    pub(crate) fn segment(&mut self, n: u8, from_low: bool, bytes: &[u8]) -> Vec<u8> {
        let port = 40_000 + u16::from(n);
        let seq = self.next.entry((port, from_low)).or_insert(0);
        let packet = if from_low {
            tcp_packet_on(port, *seq, bytes)
        } else {
            tcp_packet_reverse_on(port, *seq, bytes)
        };
        *seq += bytes.len() as u32;
        packet
    }

    fn send(&mut self, g: &mut Growing, n: u8, from_low: bool, message: &[u8]) {
        let packet = self.packet(n, from_low, message);
        g.raw_at(g.clock(), &packet);
    }
}

fn produced(d: &Dissection) -> u64 {
    d.message_lists().map(|(_, rows)| rows.produced()).sum()
}

/// What a capture holds on datagram flows while a peer reconnects over stream
/// ones: each connection's list comes to stand in front of theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Beside {
    /// No datagram flow.
    Nothing,
    /// A node scouting: a flow whose list carries no message.
    Scouting,
    /// A session, with a query open while each connection comes.
    Session,
}

impl Beside {
    const ALL: [Self; 3] = [Self::Nothing, Self::Scouting, Self::Session];

    /// The packets before the first connection.
    fn begin(self, g: &mut Growing) {
        match self {
            Self::Nothing => {}
            Self::Scouting => g.raw_at(
                g.clock(),
                &udp_packet(LOW, 50_000, SCOUT_GROUP, 7446, &scout_message()),
            ),
            Self::Session => {
                g.udp_wire(true, &init_wire(&[0x31, 0xC3, 0xC3, 0xC3]));
                g.udp_wire(false, &init_wire(&[0x42, 0xD4, 0xD4, 0xD4]));
                g.udp(true, &request_query(1, sender_space(0, Some("demo/q"))));
            }
        }
    }

    /// The messages that follow connection `n`: the query that was open is
    /// closed, and another opened.
    fn follow(self, n: u8) -> Vec<(bool, Vec<u8>)> {
        let rid = wz_session_core::wire_id::RequestId::from(n) + 1;
        match self {
            Self::Nothing | Self::Scouting => Vec::new(),
            Self::Session => alloc::vec![
                (false, response_final(rid)),
                (
                    true,
                    request_query(rid + 1, sender_space(0, Some("demo/q")))
                ),
            ],
        }
    }
}

/// A PEER THAT RECONNECTS COSTS WHAT ARRIVED WITH IT, UNDER EVERY TERM OF THE
/// LANGUAGE THAT DOES NOT READ WHO IT IS, whatever datagram flows the capture
/// holds beside it ([`Beside`]). Four connections, each of a new zid, asked
/// after every packet, under selectors over every field and a path into the INIT
/// itself: at every step the document is the one a memory that begins
/// again writes, `revised` included ([`Growing::ask`]), and at the end every row
/// reads as one asked for the first time. A selector that reads no zid folded
/// each message once and read every row only on its first call; one that does
/// began again at every session, because the words of rows already written move.
#[test]
fn a_session_that_opens_is_folded_across_unless_the_selector_reads_its_zids() {
    const SESSIONS: u8 = 4;
    let into_the_init = crate::field_path::catalog()
        .into_iter()
        .filter(|p| p.path.starts_with("Init."))
        .map(|p| alloc::format!("{} == 9", p.path))
        .find(|text| Filter::parse(text).is_ok())
        .expect("a field of the INIT compares with an integer");
    let selectors: Vec<(String, Across)> = crate::filter::field_names()
        .into_iter()
        .flat_map(selectors_over)
        .map(|(text, across)| (String::from(text), across))
        .chain([
            (String::new(), Across::GoesOn),
            (into_the_init, Across::GoesOn),
            (String::from("Frame.sn >= 0"), Across::GoesOn),
        ])
        .collect();
    let cases = selectors
        .iter()
        .flat_map(|case| Beside::ALL.map(|beside| (case, beside)));
    for ((selector, across), beside) in cases {
        let named = alloc::format!("{selector}, beside {beside:?}");
        let mut g = Growing::new(Dissection::new(), selector);
        let mut wire = Reconnecting::default();
        let (mut revised, mut refolded) = (0usize, 0u64);
        beside.begin(&mut g);
        if beside != Beside::Nothing {
            g.ask(&alloc::format!("{named}: before the first connection"));
        }
        for n in 0..SESSIONS {
            for (i, (from_low, message)) in Reconnecting::connection(n).iter().enumerate() {
                let before = produced(&g.d);
                wire.send(&mut g, n, *from_low, message);
                let arrived = produced(&g.d) - before;
                assert_eq!(arrived, 1, "connection {n}, message {i}");
                let (doc, work) = g.ask(&alloc::format!("{named}: connection {n}, message {i}"));
                revised += doc.matches("\"was\":").count();
                refolded += work.fold.messages_folded - arrived;
            }
            for (from_low, record) in beside.follow(n) {
                g.udp(from_low, &record);
                let (_, work) = g.ask(&alloc::format!("{named}: after connection {n}"));
                refolded += work.fold.messages_folded - 1;
            }
        }
        let work = g.kept.work();
        match across {
            Across::GoesOn => {
                assert_eq!(work.fold.restarts, 1, "{named}: {work:?}");
                assert_eq!(refolded, 0, "{named}: {work:?}");
                assert_eq!(work.whole, 1, "{named}: {work:?}");
            }
            Across::BeginsAgain => {
                assert!(
                    work.fold.restarts > u64::from(SESSIONS),
                    "{named}: {work:?}"
                );
            }
            Across::Either => {}
        }
        // ANTI-VACUITY: an INIT is judged before the other end is named, so a
        // memory that went on under this term would hold a word that moved.
        if selector == "zid == a1a1a1a101" {
            assert!(revised > 0, "no written row's word moved");
        }

        let (kept, _) = g.ask_from(0, &alloc::format!("{named}: every row"));
        let window = SelectionWindow {
            after_seq: 0,
            through_seq: g.numbering.issued,
        };
        let first_asked = selection_since_json_coordinated(
            &g.d,
            &g.filter,
            None,
            &g.numbering,
            window,
            &mut SelectionMemory::default(),
        );
        let rows = |doc: &str| {
            let from = doc.find("\"rows\":").expect("the rows");
            let to = doc.find(",\"revised\":").expect("the revised rows");
            String::from(&doc[from..to])
        };
        assert_eq!(rows(&kept), rows(&first_asked), "{named}: every row");
    }
}

/// THE FOLD GROWS BY WHAT ARRIVED, however many times the peer has come back: a
/// call a connection, over forty connections, folds the messages of that
/// connection and none of the ones before it.
#[test]
fn a_call_a_reconnection_folds_the_messages_of_that_connection_alone() {
    let mut g = Growing::new(Dissection::new(), "msg == Init or kind == put");
    let mut wire = Reconnecting::default();
    let mut folded = Vec::new();
    for n in 0..40u8 {
        for (from_low, message) in Reconnecting::connection(n) {
            wire.send(&mut g, n, from_low, &message);
        }
        let (doc, work) = g.ask(&alloc::format!("connection {n}"));
        // The two INITs and the put.
        assert_eq!(doc.matches("\"selected\":\"yes\"").count(), 3, "{doc}");
        folded.push((work.fold.restarts, work.fold.messages_folded));
    }
    let arrived = Reconnecting::connection(0).len() as u64;
    let mut want = alloc::vec![(0, arrived); 40];
    want[0].0 = 1;
    assert_eq!(folded, want, "(restarts, messages folded) of each call");
}

/// THE SAME BEHIND A FLOW THAT SCOUTS, which every capture of a node that looks
/// for its peers holds: each connection's list stands in front of that flow's,
/// and the call folds the connection's messages and reads its rows alone.
#[test]
fn a_reconnection_in_front_of_a_scouting_flow_begins_nothing_again() {
    let mut g = Growing::new(Dissection::new(), "msg == Init or kind == put");
    let mut wire = Reconnecting::default();
    Beside::Scouting.begin(&mut g);
    g.ask("the scouting flow");
    let mut folded = Vec::new();
    for n in 0..40u8 {
        for (from_low, message) in Reconnecting::connection(n) {
            wire.send(&mut g, n, from_low, &message);
        }
        let (_, work) = g.ask(&alloc::format!("connection {n}"));
        folded.push((work.fold.restarts, work.fold.messages_folded, work.whole));
    }
    let place =
        g.d.message_lists_with_origin()
            .position(|(_, origin, _)| origin == MessageListOrigin::Datagram);
    assert_eq!(place, Some(40), "every connection stands in front of it");
    let arrived = Reconnecting::connection(0).len() as u64;
    assert_eq!(
        folded,
        alloc::vec![(0, arrived, 0); 40],
        "(restarts, messages folded, whole readings) of each call"
    );
    assert_eq!(g.kept.work().fold.restarts, 1, "{:?}", g.kept.work());
}

/// A TERM READ AGAINST THE DOCUMENTS' NUMBERS BEGINS AGAIN WHERE WHAT IT PICKS
/// MOVED: the first row of the documents is the first of the first list,
/// whichever flow that is. One that picks nothing in front or behind goes on.
#[test]
fn a_row_term_that_picks_the_same_place_of_another_flow_begins_again() {
    let mut g = Growing::new(Dissection::new(), "row == 0");
    let mut wire = Reconnecting::default();
    Beside::Session.begin(&mut g);
    let (doc, _) = g.ask("the session");
    assert_eq!(doc.matches("\"selected\":\"yes\"").count(), 1, "{doc}");
    let (from_low, message) = &Reconnecting::connection(0)[0];
    wire.send(&mut g, 0, *from_low, message);
    let (doc, work) = g.ask("a connection in front of it");
    assert_eq!(work.fold.restarts, 1, "{work:?}");
    assert_eq!(doc.matches("\"was\":\"yes\"").count(), 1, "{doc}");

    let mut g = Growing::new(Dissection::new(), "flow == 99");
    let mut wire = Reconnecting::default();
    Beside::Session.begin(&mut g);
    g.ask("the session");
    wire.send(&mut g, 0, *from_low, message);
    let (_, work) = g.ask("a connection in front of it");
    assert_eq!((work.fold.restarts, work.whole), (0, 0), "{work:?}");
}

/// A SESSION GIVEN TO A LIST THAT CARRIED A RECORD ALREADY begins the planes
/// again whatever the selector reads: the record was read under no session.
#[test]
fn a_handshake_after_a_record_of_its_list_begins_again() {
    let mut g = Growing::new(Dissection::new(), "msg == Init");
    let mut wire = Reconnecting::default();
    let record = frame_carrying(&push(sender_space(0, Some("demo/p")), &[1u8; 4]));
    wire.send(&mut g, 0, true, &record);
    g.ask("a record of a session nobody named");
    let mut restarts = 0;
    for (from_low, message) in Reconnecting::connection(0).iter().take(2) {
        wire.send(&mut g, 0, *from_low, message);
        restarts += g.ask("its handshake, late").1.fold.restarts;
    }
    assert_eq!(restarts, 1, "{:?}", g.kept.work());
}
