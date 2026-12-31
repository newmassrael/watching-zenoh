// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the documents say of a message whose body a handle let go of to stay
//! inside its byte ceiling.
//!
//! Its row stays, and so does everything read of it while the body was here. A
//! question first asked afterwards is answered from what the row still knows, and
//! where only the body could tell, the answer is that it is gone, under one name
//! in every document. Nothing is ever read off the bytes a decode puts in the
//! body's place: the documents are the same whatever those bytes are.

use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

use crate::census_json::{census_json_where, census_json_where_resumable};
use crate::datagram_tests::{frame_carrying, push, sender_space, udp_packet};
use crate::e2e_row_tests::{self, Link, Wire, LINKS};
use crate::exchange::tests::declare_kexpr;
use crate::field_values::{field_values_since, of_every_message, ValuesAsk, ValuesMemory};
use crate::fields_json::fields_json_where_coordinated;
use crate::filter::Filter;
use crate::link::LINKTYPE_ETHERNET;
use crate::node::tests::init_wire;
use crate::payload::formats::FormatMap;
use crate::payload_decode::Declarations;
use crate::selection_json::{
    selection_json_where_coordinated, selection_since_json_coordinated, SelectionMemory,
    SelectionWindow,
};
use crate::selection_since_tests::Numbering;
use crate::{CensusMemory, Dissection, DissectionLimits, E2eMemory};

/// A payload whose bytes are most of its message.
const BIG: usize = 2_000;
/// Three such messages, with their headers.
const CEILING: usize = 3 * (BIG + 64);
const MESSAGES: usize = 8;
const KEY: &str = "demo/a";
const JSON_RULE: &str = "demo/a=json\n";

/// The `n`-th message's payload.
fn payload(n: usize) -> Vec<u8> {
    let head = format!("{{\"mark\":\"m{n}\",\"fill\":\"");
    let fill = "f".repeat(BIG - head.len() - 2);
    format!("{head}{fill}\"}}").into_bytes()
}

/// A tap of one conversation under the ceiling, its rows numbered as they come.
struct Tap {
    wire: Wire,
    numbering: Numbering,
    sent: usize,
}

impl Tap {
    fn new(link: Link, ceiling: Option<usize>) -> Self {
        let mut wire = Wire::new(link, false);
        wire.d = Dissection::with_limits(DissectionLimits {
            stream_bytes_total: ceiling,
            ..DissectionLimits::default()
        });
        Self {
            wire,
            numbering: Numbering::default(),
            sent: 0,
        }
    }

    /// One that has read every message.
    fn read(link: Link, ceiling: Option<usize>) -> Self {
        let mut tap = Self::new(link, ceiling);
        for _ in 0..MESSAGES {
            tap.next();
        }
        tap
    }

    fn next(&mut self) {
        let ns = Some(self.sent as u64 * 1_000_000);
        self.wire.put(true, ns, KEY, &payload(self.sent));
        self.sent += 1;
        self.numbering.drain(&self.wire.d);
    }

    /// The first message, in three pieces.
    fn chain(&mut self) {
        use wz_codecs::wire_const::{FLAG_T_FRAGMENT_M, FLAG_T_FRAGMENT_R};
        let record = push(sender_space(0, Some(KEY)), &payload(0));
        for (sn, piece) in (0u8..).zip(record.chunks(record.len().div_ceil(3))) {
            let more = if sn < 2 { FLAG_T_FRAGMENT_M } else { 0 };
            let head = wz_session_core::wire_const::T_MID_FRAGMENT | FLAG_T_FRAGMENT_R | more;
            let mut message = vec![head, sn];
            message.extend_from_slice(piece);
            let ns = Some(u64::from(sn) * 1_000);
            self.wire.send(true, ns, &message);
        }
        self.sent += 1;
        self.numbering.drain(&self.wire.d);
    }

    /// Whether each row's body was let go of, in order.
    fn let_go(&self) -> Vec<bool> {
        self.wire
            .d
            .message_lists_with_origin()
            .flat_map(|(_, _, rows)| {
                rows.iter()
                    .map(|row| row.body.is_let_go())
                    .collect::<Vec<bool>>()
            })
            .collect()
    }

    fn selection(&self, selector: &str, after: u64, memory: &mut SelectionMemory) -> String {
        selection_since_json_coordinated(
            &self.wire.d,
            &Filter::parse(selector).expect("the selector parses"),
            None,
            &self.numbering,
            SelectionWindow {
                after_seq: after,
                through_seq: self.numbering.issued,
            },
            memory,
        )
    }

    fn values(&self, after: u64, memory: &mut ValuesMemory) -> String {
        field_values_since(
            &self.wire.d,
            &self.numbering,
            ValuesAsk {
                declarations: JSON_RULE,
                selector: "",
                filter: &Filter::any(),
                asked: &of_every_message("$.mark"),
                limit: crate::value_limit::ValueLimit::NONE,
                after_seq: after,
                through_seq: self.numbering.issued,
            },
            memory,
            &mut E2eMemory::new(),
            None,
        )
        .expect("a document")
    }

    fn fields(&self, selector: &str) -> String {
        let mut map = FormatMap::new();
        map.declare_all(JSON_RULE).expect("the rule installs");
        fields_json_where_coordinated(
            &self.wire.d,
            &self.wire.file(),
            None,
            Some(&Declarations::new(&map)),
            &Filter::parse(selector).expect("the selector parses"),
            &self.numbering,
        )
    }
}

/// The value each `"key":"..."` of `doc` has, in order.
fn words<'d>(doc: &'d str, key: &str) -> Vec<&'d str> {
    doc.split(&format!("\"{key}\":\""))
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect()
}

/// Selectors that ask what the first message's body holds, each by another way in.
const OF_THE_BODY: [&str; 2] = [
    "value contains \"\\\"m0\\\"\"",
    "Push.put.payload contains \"\\\"m0\\\"\"",
];

/// The fixture does what the cases below read it for: the newest messages hold
/// their bodies, the ones before them do not, and the counts say so.
#[test]
fn the_oldest_bodies_go_and_are_counted() {
    for link in LINKS {
        let tap = Tap::read(link, Some(CEILING));
        let gone = tap.let_go();
        assert_eq!(gone.len(), MESSAGES, "{link:?}: every row stays");
        let bodies = gone.iter().filter(|gone| **gone).count();
        assert_eq!(bodies, MESSAGES - 3, "{link:?}: {gone:?}");
        assert!(
            gone.is_sorted_by(|a, b| a >= b),
            "{link:?}: oldest first: {gone:?}"
        );
        let drops = tap.wire.d.drops();
        assert_eq!(
            (drops.bodies, drops.body_bytes),
            (bodies, bodies * BIG),
            "{link:?}"
        );
        let said = format!("\"bodies\":{bodies},\"body_bytes\":{},", bodies * BIG);
        let doc = crate::report::dropped_by_limits_json(&tap.wire.d);
        assert!(doc.contains(&said), "{link:?}: {doc}");
        assert_eq!(Tap::read(link, None).wire.d.drops().bodies, 0, "{link:?}");
    }
}

/// One body gone is a loss, with no other beside it.
#[test]
fn a_single_body_let_go_of_is_a_drop() {
    let mut tap = Tap::new(Link::Udp, Some(CEILING));
    for _ in 0..3 {
        tap.next();
    }
    assert!(!tap.wire.d.drops().any(), "the ceiling holds three");
    tap.next();
    let drops = tap.wire.d.drops();
    assert_eq!((drops.bodies, drops.stream_bytes, drops.frames), (1, 0, 0));
    assert!(drops.any());
}

/// A word said while the body was here is the row's word: it is not taken back
/// when the body goes, not even by planes that have to begin again. The first
/// selector to ask after it went reads `undecided`, and says why.
#[test]
fn a_word_said_before_the_body_went_stands_and_a_later_question_is_undecided() {
    for link in LINKS {
        for selector in OF_THE_BODY {
            let mut tap = Tap::new(link, Some(CEILING));
            let mut memory = SelectionMemory::default();
            let mut cursor = 0;
            let mut said: Vec<String> = Vec::new();
            for _ in 0..MESSAGES {
                tap.next();
                let doc = tap.selection(selector, cursor, &mut memory);
                assert!(doc.contains("\"revised\":[]"), "{link:?} {selector}: {doc}");
                assert!(!doc.contains("undecided"), "{link:?} {selector}: {doc}");
                said.extend(words(&doc, "selected").into_iter().map(String::from));
                cursor = tap.numbering.issued;
            }
            let mut want = vec!["no"; MESSAGES];
            want[0] = "yes";
            assert_eq!(said, want, "{link:?} {selector}");

            memory.begin_again();
            let doc = tap.selection(selector, cursor, &mut memory);
            assert!(doc.contains("\"revised\":[]"), "{link:?} {selector}: {doc}");
            let doc = tap.selection(selector, 0, &mut memory);
            assert_eq!(words(&doc, "selected"), want, "{link:?} {selector}: {doc}");

            let late = tap.selection(selector, 0, &mut SelectionMemory::default());
            let whole = selection_json_where_coordinated(
                &tap.wire.d,
                &Filter::parse(selector).expect("parses"),
                None,
                &tap.numbering,
            );
            let gone = tap.let_go();
            let want: Vec<&str> = gone
                .iter()
                .map(|gone| if *gone { "undecided" } else { "no" })
                .collect();
            for doc in [&late, &whole] {
                assert_eq!(words(doc, "selected"), want, "{link:?} {selector}: {doc}");
                assert_eq!(
                    words(doc, "undecided_by"),
                    vec!["retired"; gone.iter().filter(|gone| **gone).count()],
                    "{link:?} {selector}: {doc}"
                );
            }
        }
    }
}

/// What the row still knows decides as it did: its key, its kind, the size of
/// its payload.
#[test]
fn a_question_the_row_can_answer_is_decided_without_its_body() {
    for link in LINKS {
        let tap = Tap::read(link, Some(CEILING));
        let all = Tap::read(link, None);
        // The transport message around the record is read off the unit's bytes.
        let sn = tap.selection("Frame.sn >= 0", 0, &mut SelectionMemory::default());
        let named = words(&sn, "undecided_by").len();
        assert_eq!(named, MESSAGES - 3, "{link:?}: {sn}");
        for selector in [
            "key == demo/a",
            "kind == put",
            "bytes >= 1000",
            "len(Push.put.payload) == 2000",
        ] {
            let ask = |tap: &Tap| tap.selection(selector, 0, &mut SelectionMemory::default());
            let (doc, held) = (ask(&tap), ask(&all));
            assert_eq!(
                words(&doc, "selected"),
                words(&held, "selected"),
                "{link:?} {selector}: {doc}"
            );
            assert_eq!(words(&doc, "selected")[0], "yes", "{link:?} {selector}");
            assert!(!doc.contains("undecided_by"), "{link:?} {selector}: {doc}");
        }
    }
}

/// Whether a sample was a sound frame is in its body: once that is gone a rule
/// that covers its key leaves the question open, and a rule that covers another
/// key still says it is none.
#[test]
fn an_end_to_end_term_is_undecided_only_where_a_rule_covers_the_key() {
    for link in LINKS {
        let mut tap = Tap::new(link, Some(CEILING));
        for n in 0..MESSAGES as u64 {
            let ns = Some(n * 1_000_000);
            tap.wire
                .put(true, ns, KEY, &e2e_row_tests::frame(n, &[7u8; BIG]));
            tap.numbering.drain(&tap.wire.d);
        }
        let gone = tap.let_go();
        assert!(gone[0] && !gone[MESSAGES - 1], "{link:?}: {gone:?}");
        for (covered, selector) in [("demo/**", "e2e != none"), ("other/**", "e2e == none")] {
            let text = e2e_row_tests::rules(&format!("{covered}=prof\n"));
            let mut map = FormatMap::new();
            map.declare_all(&text).expect("the rules install");
            let doc = selection_json_where_coordinated(
                &tap.wire.d,
                &Filter::parse(selector).expect("parses"),
                Some(&map),
                &tap.numbering,
            );
            let covers = covered == "demo/**";
            let want: Vec<&str> = gone
                .iter()
                .map(|gone| if covers && *gone { "undecided" } else { "yes" })
                .collect();
            assert_eq!(words(&doc, "selected"), want, "{link:?} {covered}: {doc}");
            assert_eq!(doc.contains("undecided_by"), covers, "{link:?}: {doc}");
        }
    }
}

/// The counts a census folded while the bodies were here do not go down with
/// them; a census that begins afterwards counts apart what it could not read.
#[test]
fn a_census_keeps_what_it_folded_and_a_later_one_counts_what_was_gone() {
    for link in LINKS {
        for selector in ["", "value contains \"m0\""] {
            let filter = Filter::parse(selector).expect("parses");
            let mut tap = Tap::new(link, Some(CEILING));
            let mut memory = crate::CensusMemory::default();
            let mut last = String::new();
            for _ in 0..MESSAGES {
                tap.next();
                last = crate::census_json::census_json_where_resumable(
                    &tap.wire.d,
                    &filter,
                    &mut memory,
                );
            }
            let picked = if selector.is_empty() { MESSAGES } else { 1 };
            let said =
                format!("\"payloads\":{picked},\"unknown_ids\":0,\"descriptors\":0,\"retired\":0,");
            assert!(last.contains(&said), "{link:?} {selector:?}: {last}");

            let fresh = crate::census_json::census_json_where(&tap.wire.d, &filter);
            let gone = MESSAGES - 3;
            let said = if selector.is_empty() {
                format!("\"payloads\":{MESSAGES},\"unknown_ids\":0,\"descriptors\":0,\"retired\":{gone},")
            } else {
                String::from("\"payloads\":0,")
            };
            assert!(fresh.contains(&said), "{link:?} {selector:?}: {fresh}");
        }
    }
}

/// A step whose bodies fit the ceiling is readable whole when the step is asked
/// for, however much went before it; one the ceiling already took reads
/// `retired`, and never a value.
#[test]
fn the_last_steps_bodies_are_readable_and_a_body_gone_has_no_value() {
    for link in LINKS {
        let mut tap = Tap::new(link, Some(CEILING));
        let mut memory = ValuesMemory::new();
        for step in 0..MESSAGES / 2 {
            let after = tap.numbering.issued;
            tap.next();
            tap.next();
            let doc = tap.values(after, &mut memory);
            let marks = [format!("m{}", 2 * step), format!("m{}", 2 * step + 1)];
            assert_eq!(words(&doc, "typed_value"), marks, "{link:?}: {doc}");
            let fields = tap.fields("");
            for mark in &marks {
                assert!(fields.contains(mark), "{link:?} {mark}: {fields}");
            }
        }
        let doc = tap.values(0, &mut ValuesMemory::new());
        let want: Vec<&str> = tap
            .let_go()
            .into_iter()
            .map(|gone| if gone { "retired" } else { "decoded" })
            .collect();
        assert_eq!(words(&doc, "state"), want, "{link:?}: {doc}");
        assert_eq!(words(&doc, "typed_value").len(), 3, "{link:?}: {doc}");
    }
}

/// An id declared anew in a row that no entry stands for, a frame batched with an
/// Init on a group link, whose bytes went before any door read it: the messages
/// after it are read under the new key, and never under the one the id had.
#[test]
fn a_declaration_beside_a_body_let_go_of_still_names_what_follows() {
    let mut tap = Tap::new(Link::Udp, Some(CEILING));
    let send = |tap: &mut Tap, unit: &[u8]| {
        let packet = udp_packet([10, 0, 0, 1], 7446, [224, 0, 0, 224], 7446, unit);
        let ns = tap.sent as u64 * 1_000_000;
        let d = &mut tap.wire.d;
        d.push_packet_at(LINKTYPE_ETHERNET, tap.sent, Some(ns), &packet);
        tap.sent += 1;
        tap.numbering.drain(&tap.wire.d);
    };
    let put = |n| frame_carrying(&push(sender_space(7, None), &payload(n)));
    let puts = |doc: &str, key: &str| {
        let row = format!("{{\"keyexpr\":\"{key}\",\"a_to_b\":{{\"puts\":");
        let (_, after) = doc.split_once(&row)?;
        after.split(',').next()?.parse::<usize>().ok()
    };
    let mut memory = CensusMemory::new();
    send(&mut tap, &frame_carrying(&declare_kexpr(7, "demo/a")));
    send(&mut tap, &put(0));
    let first = census_json_where_resumable(&tap.wire.d, &Filter::any(), &mut memory);
    assert_eq!(puts(&first, "demo/a"), Some(1), "{first}");

    // Behind a KeepAlive: a group's datagram that begins as an Init does is a Scout.
    let mut unit = vec![wz_session_core::wire_const::T_MID_KEEP_ALIVE];
    unit.extend_from_slice(&init_wire(&[0x0A; 4]));
    unit.extend_from_slice(&frame_carrying(&declare_kexpr(7, "demo/b")));
    send(&mut tap, &unit);
    for n in 1..MESSAGES {
        send(&mut tap, &put(n));
    }
    // After the first declaration and the first message, the unit's three.
    let (_, list) = tap.wire.d.message_lists().next().expect("the flow's list");
    let read: Vec<_> = list
        .iter()
        .skip(2)
        .take(3)
        .map(|row| (row.inadmissible_on_link, row.body.is_let_go()))
        .collect();
    assert_eq!(
        read,
        [(false, false), (true, false), (false, true)],
        "the Init is no message of this link, and the declaration's bytes went"
    );
    let went_on = census_json_where_resumable(&tap.wire.d, &Filter::any(), &mut memory);
    let begun = census_json_where(&tap.wire.d, &Filter::any());
    for doc in [&went_on, &begun] {
        assert_eq!(puts(doc, "demo/b"), Some(MESSAGES - 1), "{doc}");
        assert_eq!(puts(doc, "demo/a"), Some(1), "{doc}");
        assert!(doc.contains("\"declarations\":2,"), "{doc}");
    }
}

/// Declarations have no body, and the ceiling holds them all the same: a capture
/// of nothing else stays inside it, by letting its oldest messages go. What
/// follows is read under the key its id was given last, by a reader that saw the
/// declarations and by one that begins once they are gone, where a quarter of the
/// ceiling has room for the key of every id.
#[test]
fn a_capture_of_declarations_alone_stays_inside_the_ceiling() {
    const CEILING: usize = 256 * 1024;
    const IDS: u16 = 200;
    const EACH: u16 = 20;
    const UNITS: usize = 300;
    for link in LINKS {
        let mut tap = Tap::new(link, Some(CEILING));
        let mut memory = CensusMemory::new();
        let mut held = [0; 2];
        for (half, held) in held.iter_mut().enumerate() {
            for unit in half * UNITS..(half + 1) * UNITS {
                let first = (unit * usize::from(EACH)) % usize::from(IDS);
                let records: Vec<u8> = (0..EACH)
                    .flat_map(|k| {
                        let id = first as u16 + k + 1;
                        declare_kexpr(id.into(), &format!("demo/{unit}/{id}"))
                    })
                    .collect();
                let ns = Some(tap.sent as u64 * 1_000_000);
                tap.wire.send(true, ns, &frame_carrying(&records));
                tap.sent += 1;
                if unit % 50 == 0 {
                    census_json_where_resumable(&tap.wire.d, &Filter::any(), &mut memory);
                }
            }
            *held = tap.wire.d.memory().lists.unit_log;
            let bytes = crate::retention_json::Retention::of(&tap.wire.d).body_bytes;
            assert!(bytes <= CEILING, "{link:?}: {bytes} held");
        }
        assert!(
            held[1] <= held[0] + CEILING,
            "{link:?}: the lists' bytes went from {} to {}",
            held[0],
            held[1]
        );
        // Every id was last declared in the last ten units.
        let last = 2 * UNITS - usize::from(IDS / EACH);
        let ns = Some(tap.sent as u64 * 1_000_000);
        let put = push(sender_space(7, None), b"on");
        tap.wire.send(true, ns, &frame_carrying(&put));
        let row = format!("{{\"keyexpr\":\"demo/{last}/7\",\"a_to_b\":{{\"puts\":1,");
        let went_on = census_json_where_resumable(&tap.wire.d, &Filter::any(), &mut memory);
        let begun = census_json_where(&tap.wire.d, &Filter::any());
        for doc in [&went_on, &begun] {
            assert!(doc.contains(&row), "{link:?}: {doc}");
        }
    }
}

/// A stream row is walked from the bytes the handle kept, so a body gone leaves
/// no walk and the row says which cause that was. A datagram row is read out of
/// the capture its caller lends, which still has it.
#[test]
fn a_row_with_no_walk_names_the_body_that_went() {
    let stream = Tap::read(Link::Tcp, Some(CEILING)).fields("");
    assert_eq!(
        words(&stream, "declined_by"),
        vec!["retired"; MESSAGES - 3],
        "{stream}"
    );
    assert_eq!(
        words(&stream, "declined"),
        vec![crate::LET_GO; MESSAGES - 3]
    );
    let datagram = Tap::read(Link::Udp, Some(CEILING)).fields("");
    assert!(!datagram.contains("declined"), "{datagram}");
    assert_eq!(words(&datagram, "mark").len(), 0, "{datagram}");
    assert!(datagram.contains("m0"), "{datagram}");
}

/// A tap of a message in three pieces and the bodies that push it out.
fn chained(link: Link, ceiling: Option<usize>) -> Tap {
    let mut tap = Tap::new(link, ceiling);
    tap.wire.send(true, None, &init_wire(&[0x11; 16]));
    tap.wire.send(false, None, &init_wire(&[0x22; 16]));
    tap.chain();
    for _ in 1..MESSAGES {
        tap.next();
    }
    tap
}

/// The message joined out of pieces is no bytes of a packet, so where the bodies
/// went its row has no walk on either link, while a piece of a datagram is still
/// in the capture lent.
#[test]
fn a_joined_message_whose_pieces_went_is_declined_on_either_link() {
    for link in LINKS {
        let whole = chained(link, None).fields("");
        assert!(
            whole.contains("\"carried_state\":\"reassembled\""),
            "{link:?}: the fixture joins a message: {whole}"
        );
        assert!(!whole.contains("declined"), "{link:?}: {whole}");
        let tap = chained(link, Some(CEILING));
        let doc = tap.fields("");
        let declined = match link {
            Link::Udp => 1,
            Link::Tcp => tap.let_go().iter().filter(|gone| **gone).count(),
        };
        assert_eq!(
            words(&doc, "declined_by"),
            vec!["retired"; declined],
            "{link:?}: {doc}"
        );
    }
}

/// Field documents whose rows were declined for their bodies, through the doors
/// that name a verdict and the one that names none, for the gates that hold the
/// declared keys and shapes to what is rendered.
pub(crate) fn pin_documents() -> Vec<String> {
    LINKS
        .into_iter()
        .flat_map(|link| {
            let tap = chained(link, Some(CEILING));
            let any = Filter::any();
            let bare = crate::fields_json::fields_json_where(
                &tap.wire.d,
                &tap.wire.file(),
                None,
                None,
                &any,
            );
            [tap.fields(""), tap.fields("bytes >= 0"), bare]
        })
        .collect()
}

/// The values document over the same bodies, whose oldest are gone.
pub(crate) fn values_document_for_the_gates() -> String {
    Tap::read(Link::Tcp, Some(CEILING)).values(0, &mut ValuesMemory::new())
}

/// The selection documents, verdict and since, that name why a row is undecided.
pub(crate) fn selection_documents_for_the_gates() -> [String; 2] {
    let tap = Tap::read(Link::Tcp, Some(CEILING));
    let selector = OF_THE_BODY[0];
    [
        selection_json_where_coordinated(
            &tap.wire.d,
            &Filter::parse(selector).expect("parses"),
            None,
            &tap.numbering,
        ),
        tap.selection(selector, 0, &mut SelectionMemory::default()),
    ]
}

/// The bytes that stand in for a body are never read: every document is the same
/// whatever they are.
#[test]
fn no_document_depends_on_what_stands_in_for_a_body() {
    for link in LINKS {
        let tap = Tap::read(link, Some(CEILING));
        let documents = |filler: u8| {
            crate::with_filler(filler, || {
                let mut docs = vec![
                    crate::census_json::census_json(&tap.wire.d),
                    tap.values(0, &mut ValuesMemory::new()),
                    tap.fields(""),
                ];
                for selector in OF_THE_BODY {
                    docs.push(tap.selection(selector, 0, &mut SelectionMemory::default()));
                    docs.push(tap.fields(selector));
                    let filter = Filter::parse(selector).expect("parses");
                    docs.push(crate::census_json::census_json_where(&tap.wire.d, &filter));
                }
                docs
            })
        };
        // 0x6D is 'm': a stand-in a reader would match a selector against.
        for (zero, other) in documents(0).iter().zip(documents(0x6D)) {
            assert_eq!(zero, &other, "{link:?}");
        }
    }
}
