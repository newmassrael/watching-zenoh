// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A SINCE-DOCUMENT LEAVES OUT THE FLOW HEADS ITS CONSUMER ALREADY HOLDS.
//!
//! Under [`Heads::Changed`] a flow whose head reads as the one the memory last
//! wrote is written as its `list_id`, `"head_unchanged":true`, its rows and
//! their counts. These tests are an ORACLE: a consumer that keeps every head it
//! is given, by `list_id`, and puts it back into each short flow object reads,
//! at every step, the document [`Heads::Every`] writes at the same state, byte
//! for byte. Beside the document they hold the WORK ([`FieldsStats`]): the heads
//! left out without being written, those written into a scratch and found as
//! they were, and those written, so a memory that left nothing out, or wrote
//! every head to find it unchanged, fails even though its documents are right.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::datagram_tests::{
    frame_carrying, push, sender_space, tcp_packet, tcp_packet_on, tcp_packet_reverse, udp_packet,
};
use crate::exchange::tests::declare_kexpr;
use crate::fields_json::{
    fields_json_since_with_heads, FieldsMemory, FieldsStats, Heads, Since, Trees,
};
use crate::fields_revised_tests::{init_wire, Numbered};
use crate::link::LINKTYPE_ETHERNET;
use crate::pcapng::{write_with_options, ByteOrder, PacketSpec, OPT_COMMENT};
use crate::unresolved_chain_tests::{push_of, Frag};
use crate::{Dissection, DissectionLimits};

const LOW: [u8; 4] = [10, 0, 0, 1];
const HIGH: [u8; 4] = [10, 0, 0, 2];
const ZID_A: &[u8] = &[0xA1, 0xA1, 0xA1, 0xA1];
const ZID_B: &[u8] = &[0xB2, 0xB2, 0xB2, 0xB2];

/// A JSON value as the writer wrote it: an object's keys and every scalar keep
/// their text, quotes and escapes included, so writing the tree back gives the
/// text it was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Json {
    Object(Vec<(String, Json)>),
    Array(Vec<Json>),
    /// A string, number, `true`, `false` or `null`.
    Scalar(String),
}

fn parse(text: &str) -> Json {
    let (value, end) = parse_at(text, 0);
    assert_eq!(end, text.len(), "text after the document: {text}");
    value
}

/// The value that begins at `at`, and where it ends.
fn parse_at(text: &str, at: usize) -> (Json, usize) {
    let b = text.as_bytes();
    match b[at] {
        b'{' => {
            let mut members = Vec::new();
            if b[at + 1] == b'}' {
                return (Json::Object(members), at + 2);
            }
            let mut i = at + 1;
            loop {
                let key_end = string_end(b, i);
                assert_eq!(b[key_end], b':', "a key is followed by its value");
                let (value, next) = parse_at(text, key_end + 1);
                members.push((String::from(&text[i..key_end]), value));
                match b[next] {
                    b',' => i = next + 1,
                    b'}' => return (Json::Object(members), next + 1),
                    other => panic!("an object goes on with {}", other as char),
                }
            }
        }
        b'[' => {
            let mut items = Vec::new();
            if b[at + 1] == b']' {
                return (Json::Array(items), at + 2);
            }
            let mut i = at + 1;
            loop {
                let (value, next) = parse_at(text, i);
                items.push(value);
                match b[next] {
                    b',' => i = next + 1,
                    b']' => return (Json::Array(items), next + 1),
                    other => panic!("an array goes on with {}", other as char),
                }
            }
        }
        b'"' => {
            let end = string_end(b, at);
            (Json::Scalar(String::from(&text[at..end])), end)
        }
        _ => {
            let mut end = at;
            while end < b.len() && !matches!(b[end], b',' | b'}' | b']') {
                end += 1;
            }
            (Json::Scalar(String::from(&text[at..end])), end)
        }
    }
}

/// Where the string whose opening quote is at `at` ends: past its closing quote.
fn string_end(b: &[u8], at: usize) -> usize {
    let mut i = at + 1;
    loop {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
}

fn write(value: &Json, out: &mut String) {
    match value {
        Json::Object(members) => {
            out.push('{');
            for (i, (key, member)) in members.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(key);
                out.push(':');
                write(member, out);
            }
            out.push('}');
        }
        Json::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(item, out);
            }
            out.push(']');
        }
        Json::Scalar(text) => out.push_str(text),
    }
}

/// The members of a flow object that count its rows: written in a short object
/// too, after its rows.
const COUNTS: [&str; 3] = ["\"shown\"", "\"omitted\"", "\"disagreements\""];

type Members = Vec<(String, Json)>;

/// One head as a consumer keeps it: the members before the rows, and the members
/// after the rows and their counts.
struct HeldHead {
    before: Members,
    after: Members,
}

/// A consumer of the documents of [`Heads::Changed`]: it keeps the head of
/// every flow it was given whole, by `list_id`, the last one given winning.
#[derive(Default)]
struct Consumer {
    heads: BTreeMap<String, HeldHead>,
}

impl Consumer {
    /// `doc` with every short flow object given back the head held for it, and
    /// every whole flow's head kept.
    fn read(&mut self, doc: &str) -> String {
        let mut tree = parse(doc);
        let mut again = String::new();
        write(&tree, &mut again);
        assert_eq!(again, doc, "the reader gives back the text it read");
        self.restore(&mut tree);
        let mut out = String::new();
        write(&tree, &mut out);
        out
    }

    fn restore(&mut self, value: &mut Json) {
        match value {
            Json::Object(members) if is_flow(members) => self.flow(members),
            Json::Object(members) => {
                for (_, member) in members.iter_mut() {
                    self.restore(member);
                }
            }
            Json::Array(items) => {
                for item in items.iter_mut() {
                    self.restore(item);
                }
            }
            Json::Scalar(_) => {}
        }
    }

    fn flow(&mut self, members: &mut Members) {
        let id = match members.iter().find(|(key, _)| key == "\"list_id\"") {
            Some((_, Json::Scalar(id))) => id.clone(),
            other => panic!("a flow's list_id is a number: {other:?}"),
        };
        let rows = members
            .iter()
            .position(|(key, _)| key == "\"messages\"")
            .expect("a flow lists its rows");
        if members.iter().any(|(key, _)| key == "\"head_unchanged\"") {
            // The short object: `list_id`, the marker, the rows, the counts.
            assert_eq!(
                rows, 2,
                "a short flow is its list_id, the marker and its rows"
            );
            assert_eq!(
                members[1],
                (
                    String::from("\"head_unchanged\""),
                    Json::Scalar(String::from("true"))
                )
            );
            assert!(
                members[3..]
                    .iter()
                    .all(|(key, _)| COUNTS.contains(&key.as_str())),
                "a short flow carries nothing after its rows but their counts"
            );
            let held = self
                .heads
                .get(&id)
                .unwrap_or_else(|| panic!("the head of list {id} was left out and never given"));
            let mut whole = held.before.clone();
            whole.extend(members.drain(2..));
            whole.extend(held.after.iter().cloned());
            *members = whole;
        } else {
            let after = members[rows + 1..]
                .iter()
                .filter(|(key, _)| !COUNTS.contains(&key.as_str()))
                .cloned()
                .collect();
            self.heads.insert(
                id,
                HeldHead {
                    before: members[..rows].to_vec(),
                    after,
                },
            );
        }
    }
}

/// A flow object: the one object that carries a `list_id` and lists rows.
fn is_flow(members: &Members) -> bool {
    let named = |key: &str| members.iter().any(|(k, _)| k == key);
    named("\"list_id\"") && named("\"messages\"")
}

/// What a step did with the heads under [`Heads::Changed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Work {
    proven: u64,
    compared: u64,
    written: u64,
}

impl Work {
    fn of(stats: FieldsStats) -> Self {
        Self {
            proven: stats.heads_proven,
            compared: stats.heads_compared,
            written: stats.heads_written,
        }
    }

    fn since(self, before: Self) -> Self {
        Self {
            proven: self.proven - before.proven,
            compared: self.compared - before.compared,
            written: self.written - before.written,
        }
    }
}

const fn work(proven: u64, compared: u64, written: u64) -> Work {
    Work {
        proven,
        compared,
        written,
    }
}

/// One step of the two doors at one state.
struct Step {
    every: String,
    changed: String,
    work: Work,
}

/// A capture fed packet by packet, read at each step by two memories of one
/// shape: one through [`Heads::Every`] and one through [`Heads::Changed`],
/// whose documents the [`Consumer`] reads.
struct Feed {
    d: Dissection,
    packets: Vec<Vec<u8>>,
    /// The comment the container carries on a packet, by its index.
    comments: BTreeMap<usize, &'static [u8]>,
    numbering: Numbered,
    every: FieldsMemory,
    changed: FieldsMemory,
    consumer: Consumer,
    /// A TCP flow's next sequence number, by its source port.
    tcp_seq: BTreeMap<u16, u32>,
    /// The declaration text of the last step: a memory given another begins
    /// again, its counts included.
    key: Option<String>,
}

impl Feed {
    fn new(trees: Trees) -> Self {
        Self::on(Dissection::new(), trees)
    }

    fn on(d: Dissection, trees: Trees) -> Self {
        Self {
            d,
            packets: Vec::new(),
            comments: BTreeMap::new(),
            numbering: Numbered::new(),
            every: FieldsMemory::with_trees(trees),
            changed: FieldsMemory::with_trees(trees),
            consumer: Consumer::default(),
            tcp_seq: BTreeMap::new(),
            key: None,
        }
    }

    fn packet(&mut self, packet: Vec<u8>) {
        self.d
            .push_packet(LINKTYPE_ETHERNET, self.packets.len(), &packet);
        self.packets.push(packet);
        self.numbering.observe(&self.d);
    }

    /// A datagram from the lower endpoint's `sport`.
    fn udp(&mut self, sport: u16, wire: &[u8]) {
        self.packet(udp_packet(LOW, sport, HIGH, 7447, wire));
    }

    /// A datagram to the lower endpoint's `sport`.
    fn udp_back(&mut self, sport: u16, wire: &[u8]) {
        self.packet(udp_packet(HIGH, 7447, LOW, sport, wire));
    }

    /// A Frame carrying `record`, on the TCP flow from `sport`.
    fn tcp(&mut self, sport: u16, record: &[u8]) {
        let unit = framed(&frame_carrying(record));
        let seq = self.tcp_seq.entry(sport).or_insert(1000);
        let packet = tcp_packet_on(sport, *seq, &unit);
        *seq += unit.len() as u32;
        self.packet(packet);
    }

    /// Flow objects a document writes.
    fn flows(&self) -> u64 {
        (self.d.flows().len() + self.d.datagram_flows().len()) as u64
    }

    /// The container the packets were read from, with the comments it carries.
    fn container(&self) -> Vec<u8> {
        let options: Vec<Vec<(u16, &[u8])>> = (0..self.packets.len())
            .map(|i| match self.comments.get(&i) {
                Some(text) => alloc::vec![(OPT_COMMENT, *text)],
                None => Vec::new(),
            })
            .collect();
        let specs: Vec<PacketSpec<'_>> = self
            .packets
            .iter()
            .zip(&options)
            .enumerate()
            .map(|(i, (data, options))| PacketSpec {
                interface: 0,
                ticks: 1_000_000 * (i as u64 + 1),
                data,
                options,
            })
            .collect();
        write_with_options(ByteOrder::Little, &[(LINKTYPE_ETHERNET, 6)], &specs)
    }

    fn since(&self, after: u64) -> Since {
        Since {
            after_seq: after,
            through_seq: self.numbering.through(),
        }
    }

    /// Both documents for a consumer that holds `after`, over the container, and
    /// the oracle held.
    fn step(&mut self, key: &str, after: u64) -> Step {
        let container = self.container();
        self.step_over(key, after, &container, Heads::Changed)
    }

    /// [`Self::step`] over `container`, the second memory writing the heads
    /// `heads` says.
    fn step_over(&mut self, key: &str, after: u64, container: &[u8], heads: Heads) -> Step {
        let since = self.since(after);
        let every = fields_json_since_with_heads(
            &self.d,
            container,
            None,
            None,
            key,
            &self.numbering,
            since,
            &mut self.every,
            None,
            Heads::Every,
        )
        .expect("nothing stops the call");
        let before = if self.key.as_deref() == Some(key) {
            Work::of(self.changed.stats())
        } else {
            work(0, 0, 0)
        };
        self.key = Some(String::from(key));
        let changed = fields_json_since_with_heads(
            &self.d,
            container,
            None,
            None,
            key,
            &self.numbering,
            since,
            &mut self.changed,
            None,
            heads,
        )
        .expect("nothing stops the call");
        let work = Work::of(self.changed.stats()).since(before);
        assert_eq!(
            self.consumer.read(&changed),
            every,
            "the consumer reads another document than the full door writes"
        );
        Step {
            every,
            changed,
            work,
        }
    }

    /// Both calls, each stopped by its progress callback: `true` when both
    /// were.
    fn stopped(&mut self, key: &str, after: u64) -> bool {
        let container = self.container();
        let since = self.since(after);
        let stop = |_: u64, _: u64| false;
        let mut both = true;
        for (memory, heads) in [
            (&mut self.every, Heads::Every),
            (&mut self.changed, Heads::Changed),
        ] {
            let progress = crate::Progress::new(&stop);
            both &= fields_json_since_with_heads(
                &self.d,
                &container,
                None,
                None,
                key,
                &self.numbering,
                since,
                memory,
                Some(&progress),
                heads,
            )
            .is_none();
        }
        both
    }
}

/// A stream unit: its length as a little-endian u16, then the message.
fn framed(message: &[u8]) -> Vec<u8> {
    let mut out = (message.len() as u16).to_le_bytes().to_vec();
    out.extend_from_slice(message);
    out
}

/// A put on `demo/a` whose value is twelve bytes of `fill`.
fn put(fill: u8) -> Vec<u8> {
    let value = [fill; 12];
    push(sender_space(0, Some("demo/a")), &value)
}

/// The documents the field document's gates read to reach `head_unchanged`
/// (field document 97): a since-document that left a flow's head out.
pub(crate) fn pin_documents() -> Vec<String> {
    let mut f = Feed::new(Trees::Written);
    f.udp(40000, &frame_carrying(&put(1)));
    f.udp(40001, &frame_carrying(&put(2)));
    let _ = f.step("", 0);
    let held = f.numbering.through();
    f.udp(40000, &frame_carrying(&put(3)));
    let step = f.step("", held);
    // The flow the last packet before the first step touched is settled when
    // the next one arrives: compared, found as it was, left out.
    assert_eq!(step.work, work(0, 1, 1), "one head left out");
    alloc::vec![step.changed]
}

/// THE CASE THE DOOR IS FOR: many flows, and a few rows arriving on a few of
/// them. The first document writes every head; from then on, the two flows a
/// packet arrived on are written whole, and every other head is left out
/// without being written but one: the flow the last packet of the step before
/// touched, which a dissection settles when the next packet arrives and which
/// is therefore compared. The document is a fraction of the full one. Stream
/// and datagram flows, under both shapes of the field memory.
#[test]
fn many_flows_and_few_new_rows_leave_every_other_head_out_unwritten() {
    const FLOWS: u16 = 12;
    for trees in [Trees::Left, Trees::Written] {
        let mut f = Feed::new(trees);
        for i in 0..FLOWS {
            f.udp(40000 + i, &frame_carrying(&put(i as u8)));
            f.tcp(30000 + i, &put(i as u8));
        }
        let all = f.flows();
        assert_eq!(all, 2 * u64::from(FLOWS), "{trees:?}");
        let first = f.step("", 0);
        assert_eq!(first.work, work(0, 0, all), "{trees:?}");
        assert_eq!(first.changed, first.every, "{trees:?}: nothing was held");
        let mut held = f.numbering.through();
        for round in 0..4u16 {
            f.udp(40000 + round, &frame_carrying(&put(100 + round as u8)));
            f.tcp(30000 + round, &put(100 + round as u8));
            let step = f.step("", held);
            assert_eq!(step.work, work(all - 3, 1, 2), "{trees:?} round {round}");
            assert_eq!(
                step.changed.matches("\"head_unchanged\":true").count() as u64,
                all - 2,
                "{trees:?} round {round}"
            );
            assert!(
                step.changed.len() * 2 < step.every.len(),
                "{trees:?} round {round}: {} of {} bytes",
                step.changed.len(),
                step.every.len()
            );
            held = f.numbering.through();
        }
        // Nothing arrived: every head is left out.
        let idle = f.step("", held);
        assert_eq!(idle.work, work(all, 0, 0), "{trees:?}");
    }
}

/// A handshake that makes two links one session changes the grouping the rows
/// are resolved under and no head but the two links' own: those are written,
/// and a bystander's is left out. The consumer reads the full door's document
/// throughout, the reference the join resolves included.
#[test]
fn a_handshake_that_joins_two_links_writes_only_their_heads() {
    let mut f = Feed::new(Trees::Left);
    f.udp(40000, &frame_carrying(&declare_kexpr(7, "demo/temp")));
    let value = [1u8; 12];
    f.udp(41000, &frame_carrying(&push(sender_space(7, None), &value)));
    f.udp(42000, &frame_carrying(&put(3)));
    let first = f.step("", 0);
    assert_eq!(first.work, work(0, 0, 3));
    let held = f.numbering.through();
    for sport in [40000, 41000] {
        f.udp(sport, &init_wire(ZID_A));
        f.udp_back(sport, &init_wire(ZID_B));
    }
    let joined = f.step("", held);
    assert!(joined.every.contains("demo/temp"), "{}", joined.every);
    // The bystander was the last flow touched before the handshakes, so the
    // first of them settled it: compared.
    assert_eq!(joined.work, work(0, 1, 2));
    let held = f.numbering.through();
    f.udp(42000, &frame_carrying(&put(4)));
    let after = f.step("", held);
    assert_eq!(after.work, work(1, 1, 1));
}

/// A ceiling on the flows a table holds drops the least recently active flow
/// when another arrives: the survivors move up the table and keep their heads
/// left out, and the flow that arrived is written whole. Of the survivors, the
/// one the last packet before touched is settled by the next and compared.
#[test]
fn a_ceiling_that_drops_flows_leaves_the_survivors_heads_out() {
    let limits = DissectionLimits {
        max_flows_per_table: Some(3),
        ..DissectionLimits::default()
    };
    let mut f = Feed::on(Dissection::with_limits(limits), Trees::Left);
    for i in 0..3u16 {
        f.udp(40000 + i, &frame_carrying(&put(i as u8)));
    }
    let first = f.step("", 0);
    assert_eq!(first.work, work(0, 0, 3));
    let mut held = f.numbering.through();
    for i in 3..6u16 {
        f.udp(40000 + i, &frame_carrying(&put(i as u8)));
        assert_eq!(f.d.datagram_flows().len(), 3, "flow {i}: the ceiling holds");
        let step = f.step("", held);
        assert_eq!(step.work, work(1, 1, 1), "flow {i}");
        held = f.numbering.through();
    }
}

/// A memory is for one declaration text: another lets every head go, and the
/// next document writes them all.
#[test]
fn another_declaration_text_writes_every_head_again() {
    let mut f = Feed::new(Trees::Left);
    for i in 0..4u16 {
        f.udp(40000 + i, &frame_carrying(&put(i as u8)));
    }
    let _ = f.step("one", 0);
    let held = f.numbering.through();
    f.udp(40000, &frame_carrying(&put(9)));
    let other = f.step("two", held);
    assert_eq!(other.work, work(0, 0, 4));
    let held = f.numbering.through();
    f.udp(40000, &frame_carrying(&put(10)));
    let again = f.step("two", held);
    assert_eq!(again.work, work(3, 0, 1));
}

/// A consumer that may not hold the heads the last document wrote is given
/// every head: one that asks from below that document's ceiling, one after a
/// document that wrote every head (from the same memory), and one after a call
/// its progress callback stopped.
#[test]
fn a_consumer_that_may_not_hold_the_last_heads_is_given_every_head() {
    let mut f = Feed::new(Trees::Left);
    for i in 0..4u16 {
        f.udp(40000 + i, &frame_carrying(&put(i as u8)));
    }
    let _ = f.step("", 0);
    let held = f.numbering.through();
    // From the ceiling: nothing moved, nothing written.
    assert_eq!(f.step("", held).work, work(4, 0, 0));
    // From below it.
    assert_eq!(f.step("", 0).work, work(0, 0, 4));
    assert_eq!(f.step("", held).work, work(4, 0, 0));
    // A document of every head from the memory that leaves them out.
    let container = f.container();
    let whole = f.step_over("", held, &container, Heads::Every);
    assert_eq!(whole.work, work(0, 0, 0));
    assert_eq!(whole.changed, whole.every);
    assert_eq!(f.step("", held).work, work(0, 0, 4));
    // A stopped call: enough rows that the walk asks its callback.
    for round in 0..300u16 {
        f.udp(40000 + round % 4, &frame_carrying(&put(round as u8)));
    }
    assert!(f.stopped("", held), "the callback stops both calls");
    assert_eq!(f.step("", held).work, work(0, 0, 4));
    let held = f.numbering.through();
    assert_eq!(f.step("", held).work, work(4, 0, 0));
}

/// A head that names a keyexpr in an ended chain reads the capture's tables, so
/// it is never left out for its state alone: it is written into a scratch, found
/// as it was, and left out.
#[test]
fn a_head_that_reads_an_ended_chains_keyexpr_is_compared() {
    let broken = push_of("demo/broken", b'b', 80);
    let pieces: Vec<&[u8]> = broken.chunks(broken.len().div_ceil(5)).collect();
    let mut f = Feed::new(Trees::Left);
    f.udp(43210, &Frag::new(100, true, true, pieces[0]).wire());
    f.udp(43210, &Frag::new(101, true, false, pieces[1]).wire());
    // 102 never reached the capture: the chain ends.
    f.udp(43210, &Frag::new(103, true, false, pieces[2]).wire());
    f.udp(40000, &frame_carrying(&put(1)));
    let first = f.step("", 0);
    assert!(
        first.every.contains("\"keyexpr\":\"demo/broken\""),
        "the chain is listed with its keyexpr: {}",
        first.every
    );
    let mut held = f.numbering.through();
    for round in 0..2u8 {
        f.udp(40000, &frame_carrying(&put(2 + round)));
        let step = f.step("", held);
        assert_eq!(step.work, work(0, 1, 1), "round {round}");
        held = f.numbering.through();
    }
}

/// A head's `unrowed_comments` reads the container. A comment on a packet of a
/// flow sends its head to be compared, and the container gaining one on a packet
/// the flow already had writes that head again with nothing in the flow moved;
/// a container that cannot be read again turns every head's list to `null`,
/// and every head is written.
#[test]
fn a_head_that_reads_the_container_is_written_again_when_the_container_reads_otherwise() {
    let mut f = Feed::new(Trees::Left);
    f.packet(tcp_packet(1000, &framed(&frame_carrying(&put(1)))));
    // A bare acknowledgement: no row begins in it.
    f.packet(tcp_packet_reverse(5000, &[]));
    f.udp(40000, &frame_carrying(&put(2)));
    let first = f.step("", 0);
    assert_eq!(first.work, work(0, 0, 2));
    let held = f.numbering.through();
    f.comments.insert(1, b"bare ack");
    let commented = f.step("", held);
    assert!(
        commented.every.contains("bare ack"),
        "the stream flow lists the comment: {}",
        commented.every
    );
    assert_eq!(commented.work, work(1, 0, 1));
    // The same container again: compared, found as it was.
    assert_eq!(f.step("", held).work, work(1, 1, 0));
    // Nothing to read the container's packets from.
    let unread = f.step_over("", held, &[], Heads::Changed);
    assert!(unread.every.contains("\"unrowed_comments\":null"));
    assert_eq!(unread.work, work(0, 0, 2));
}
