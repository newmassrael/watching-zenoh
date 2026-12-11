// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `transfers` document, over captures built packet by packet: what each
//! transfer's messages said of it, how far it came, and which rows a since
//! reader is told of.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::json5::Json5Value;

use crate::doc_revision as rev;
use crate::e2e_row_tests::{Link, Wire, LINKS};
use crate::fields_json::RowCoordinates;
use crate::payload::formats::FormatMap;
use crate::transfer_ledger::{NoKey, Side, State};
use crate::transfer_protocol::Role;
use crate::transfer_row_tests::{all, member, word};
use crate::transfers_json::{transfers_json, transfers_since_json, TransfersMemory};

/// A protocol with every class, every number one byte at a fixed place.
const FULL: &str = concat!(
    r#"{"name":"full","transfer":{"layouts":{"#,
    r#""control":{"record":[{"name":"kind","bytes":1},{"name":"id","bytes":1},"#,
    r#"{"name":"by","bytes":1},{"name":"to","bytes":1},{"name":"word","bytes":1},"#,
    r#"{"name":"bytes","bytes":1},{"name":"about","bytes":1},{"name":"ms","bytes":1}]},"#,
    r#""chunk":{"record":[{"name":"id","bytes":1},{"name":"at","bytes":1},"#,
    r#"{"name":"end","bytes":1},{"name":"size","bytes":1}]}},"#,
    r#""channels":{"control":{"layout":"control","classes":{"#,
    r#""offer":{"when":{"kind":1},"roles":{"id":"id","sender":"by","receiver":"to","#,
    r#""total":"bytes","target":"about","lease_ms":"ms","piece_bytes":"word"}},"#,
    r#""answer":{"when":{"kind":2},"roles":{"id":"id","sender":"by","receiver":"to","#,
    r#""result":"word","room":"bytes","retry_ms":"ms"}},"#,
    r#""end":{"when":{"kind":3},"roles":{"id":"id","sender":"by","moved":"bytes"}},"#,
    r#""end_answer":{"when":{"kind":4},"roles":{"id":"id","sender":"by","receiver":"to","#,
    r#""result":"word"}},"#,
    r#""abort":{"when":{"kind":5},"roles":{"id":"id","sender":"by","receiver":"to","#,
    r#""reason":"word","initiator":"about"}},"#,
    r#""abort_answer":{"when":{"kind":6},"roles":{"id":"id","sender":"by","receiver":"to"}}}},"#,
    r#""pieces":{"layout":"chunk","classes":{"piece":{"roles":{"id":"id","index":"at","#,
    r#""last":"end","chunk_bytes":"size"}}}}},"#,
    r#""pieces":{"size":"first"},"results":{"accepted":1,"busy":2,"no_room":3},"#,
    r#""reasons":{"late":9},"target":{"keys":"keys-f"},"total_max":64}}"#
);

const OFFER: u8 = 1;
const ANSWER: u8 = 2;
const END: u8 = 3;
const END_ANSWER: u8 = 4;
const ABORT: u8 = 5;
const ABORT_ANSWER: u8 = 6;

/// The results and the reason [`FULL`] names.
const ACCEPTED: u8 = 1;
const BUSY: u8 = 2;
const NO_ROOM: u8 = 3;
const LATE: u8 = 9;

/// The declaration text that binds [`FULL`] to its keys, `protocol` in its
/// place.
fn text_of(protocol: &str) -> String {
    format!(
        "#full={protocol}\n#keys-f={{\"name\":\"keys-f\",\"keys\":{{\"5\":\"demo/pose\"}}}}\n\
         demo/ctl=full@control\ndemo/part=full@pieces\ndemo/pose=json"
    )
}

fn map_of(text: &str) -> FormatMap<'static> {
    let mut map = FormatMap::new();
    map.declare_all(text).expect("declarations install");
    map
}

/// A capture a transfer is played into, its clock in milliseconds.
struct Play {
    wire: Wire,
    ms: u64,
}

impl Play {
    fn new(link: Link) -> Self {
        Self {
            wire: Wire::new(link, true),
            ms: 0,
        }
    }

    /// One control message of transfer `id` of the sender 7, who sends from
    /// the low end: the receiver it names, its `word` and its `ms`.
    fn say(&mut self, kind: u8, id: u8, to: u8, word: u8) -> &mut Self {
        self.say_as(kind, id, 7, to, word, !matches!(kind, ANSWER | END_ANSWER))
    }

    fn say_as(&mut self, kind: u8, id: u8, by: u8, to: u8, word: u8, from_low: bool) -> &mut Self {
        self.ms += 1;
        let numbers = [kind, id, by, to, word, 8, 5, 100];
        self.wire
            .put(from_low, Some(self.ms * 1_000_000), "demo/ctl", &numbers);
        self
    }

    /// The pieces `which` of a message of two.
    fn pieces(&mut self, id: u8, which: &[u8]) -> &mut Self {
        const MESSAGE: &[u8; 8] = br#"{"t":21}"#;
        for at in which {
            self.ms += 1;
            let start = usize::from(*at) * 4;
            let mut bytes = alloc::vec![id, *at, u8::from(*at == 1), 4];
            bytes.extend_from_slice(&MESSAGE[start..start + 4]);
            self.wire
                .put(true, Some(self.ms * 1_000_000), "demo/part", &bytes);
        }
        self
    }

    /// A transfer two receivers were offered, the second of them busy, and
    /// the first took.
    fn moved(&mut self, id: u8) -> &mut Self {
        self.say(OFFER, id, 1, 4).say(OFFER, id, 2, 4);
        self.say(ANSWER, id, 1, ACCEPTED).say(ANSWER, id, 2, BUSY);
        self.pieces(id, &[0, 1])
    }

    fn document(&mut self, text: &str) -> String {
        self.wire.d.finish();
        transfers_json(&self.wire.d, &map_of(text))
    }

    fn rows(&mut self) -> Vec<Json5Value> {
        rows(&self.document(&text_of(FULL)))
    }
}

/// The rows of a document.
fn rows(doc: &str) -> Vec<Json5Value> {
    let found = all(doc, "transfers");
    let Some(Json5Value::Array(rows)) = found.first() else {
        panic!("{doc}");
    };
    rows.clone()
}

/// The value at `path`, its steps apart by `/`.
fn at(row: &Json5Value, path: &str) -> String {
    let found = path.split('/').try_fold(row, |value, step| match value {
        Json5Value::Array(items) => items.get(step.parse::<usize>().ok()?),
        _ => member(value, step),
    });
    match found {
        Some(Json5Value::Bool(b)) => format!("{b}"),
        found => String::from(word(found)),
    }
}

/// How many entries the array `key` of `row` has.
fn count(row: &Json5Value, key: &str) -> usize {
    match member(row, key) {
        Some(Json5Value::Array(items)) => items.len(),
        _ => panic!("{row:?}"),
    }
}

#[test]
fn a_transfer_several_receivers_were_offered_says_what_each_did() {
    for link in LINKS {
        let mut play = Play::new(link);
        play.moved(1)
            .say(END, 1, 0, 0)
            .say(END_ANSWER, 1, 1, ACCEPTED);
        let rows = play.rows();
        assert_eq!(rows.len(), 1, "{link:?}: {rows:?}");
        let row = &rows[0];
        for (path, said) in [
            ("protocol", "full"),
            ("id", "1"),
            ("sender_end", "a"),
            // The busy receiver took nothing, so it has nothing to release.
            ("state", "released"),
            ("offer/times", "2"),
            ("offer/at/time_ns", "2000000"),
            ("begun/at/time_ns", "1000000"),
            ("last/at/time_ns", "8000000"),
            ("receivers/0/receiver", "1"),
            ("receivers/0/answer/roles/3/called", "accepted"),
            ("receivers/0/end_answer/times", "1"),
            ("receivers/0/abort", "null"),
            ("receivers/1/receiver", "2"),
            ("receivers/1/answer/roles/3/called", "busy"),
            ("receivers/1/end_answer", "null"),
            ("unlisted", "0"),
            ("end/times", "1"),
            ("abort", "null"),
            ("judged/pieces", "2"),
            ("judged/repeated_pieces", "0"),
            ("judged/faulty_pieces", "0"),
            ("judged/received_bytes", "8"),
            ("judged/joined/whole_bytes", "8"),
            ("judged/joined/target", "5"),
            ("judged/joined/target_keyexpr", "demo/pose"),
            ("judged/joined/at/time_ns", "6000000"),
            ("judged/longest_silence_ns", "1000000"),
            ("judged/past_lease", "false"),
        ] {
            assert_eq!(at(row, path), said, "{link:?}: {path} of {row:?}");
        }
        assert_eq!(count(row, "receivers"), 2);
        // A document of one capture numbers no row.
        assert_eq!(at(row, "begun/at/seq"), "-");
        assert!(member(row, "list_id").is_none());
    }
}

#[test]
fn how_far_a_transfer_came_is_one_word() {
    let state = |play: &mut Play| {
        let rows = play.rows();
        assert_eq!(rows.len(), 1, "{rows:?}");
        at(&rows[0], "state")
    };
    let mut play = Play::new(Link::Tcp);
    play.say(OFFER, 1, 1, 4).say(ANSWER, 1, 1, ACCEPTED);
    assert_eq!(state(&mut play), "offered");
    play.pieces(1, &[0]);
    assert_eq!(state(&mut play), "moving");
    play.pieces(1, &[1]);
    assert_eq!(state(&mut play), "whole");
    play.say(END, 1, 0, 0);
    assert_eq!(state(&mut play), "ended");
    play.say(END_ANSWER, 1, 1, ACCEPTED);
    assert_eq!(state(&mut play), "released");
    // A receiver that comes late takes nothing back, and the abort it is told
    // is its own.
    play.say(ANSWER, 1, 2, ACCEPTED).say(ABORT, 1, 2, LATE);
    play.say_as(ABORT_ANSWER, 1, 7, 2, 0, false);
    let rows = play.rows();
    assert_eq!(at(&rows[0], "state"), "released");
    assert_eq!(at(&rows[0], "receivers/1/abort/given_up_by"), "sender");
    assert_eq!(at(&rows[0], "receivers/1/abort/roles/3/role"), "initiator");
    assert_eq!(at(&rows[0], "receivers/1/abort/roles/4/called"), "late");
    assert_eq!(at(&rows[0], "receivers/1/abort_answer/times"), "1");
    assert_eq!(at(&rows[0], "abort"), "null");
}

/// A transfer is given up when no receiver is left in it: one that refused is
/// not, and one that is busy or took it is.
#[test]
fn a_transfer_is_given_up_with_its_last_receiver() {
    let mut play = Play::new(Link::Tcp);
    play.say(OFFER, 1, 1, 4).say(ANSWER, 1, 1, ACCEPTED);
    play.say(OFFER, 1, 2, 4).say(ANSWER, 1, 2, NO_ROOM);
    play.say(OFFER, 1, 3, 4).say(ANSWER, 1, 3, BUSY);
    play.say_as(ABORT, 1, 7, 1, LATE, false);
    assert_eq!(at(&play.rows()[0], "state"), "offered");
    play.say_as(ABORT, 1, 7, 3, LATE, true);
    let row = &play.rows()[0];
    assert_eq!(at(row, "state"), "aborted");
    assert_eq!(at(row, "receivers/0/abort/given_up_by"), "receiver");
    assert_eq!(at(row, "receivers/2/abort/given_up_by"), "sender");

    // Where no abort names a receiver, the sender's is for all of them.
    let wide = FULL.replace(
        r#""sender":"by","receiver":"to","reason""#,
        r#""sender":"by","reason""#,
    );
    let mut play = Play::new(Link::Tcp);
    play.moved(1).say(ABORT, 1, 0, LATE);
    let wide = rows(&play.document(&text_of(&wide)));
    assert_eq!(at(&wide[0], "state"), "aborted");
    assert_eq!(at(&wide[0], "abort/given_up_by"), "sender");
}

/// What is said of another sender's transfer under the same number is not
/// taken for this one's.
#[test]
fn an_answer_to_another_sender_is_not_heard() {
    let mut play = Play::new(Link::Tcp);
    play.say(OFFER, 1, 1, 4);
    play.say_as(ANSWER, 1, 8, 2, ACCEPTED, false);
    let rows = play.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(count(&rows[0], "receivers"), 1);
    assert_eq!(at(&rows[0], "receivers/0/answer"), "null");
}

/// An offer of another message under the number of a transfer that is not over
/// begins another, and the first says so; one of a transfer whose answer alone
/// was seen does not.
#[test]
fn an_offer_of_another_message_begins_another_transfer() {
    let mut play = Play::new(Link::Tcp);
    play.say(ANSWER, 1, 1, ACCEPTED).say(OFFER, 1, 1, 4);
    play.pieces(1, &[0]);
    play.ms += 1;
    play.wire.put(
        true,
        Some(play.ms * 1_000_000),
        "demo/ctl",
        &[OFFER, 1, 7, 1, 4, 12, 5, 100],
    );
    let rows = play.rows();
    let states: Vec<String> = rows.iter().map(|row| at(row, "state")).collect();
    assert_eq!(states, ["superseded", "offered"], "{rows:?}");
    assert_eq!(at(&rows[0], "judged/received_bytes"), "4");
    assert_eq!(at(&rows[1], "judged/pieces"), "0");
}

/// A transfer is past its lease when nothing was said of it for longer, to the
/// capture's last sample while it is open and to its last message once it is
/// not.
#[test]
fn a_silence_past_the_lease_is_this_librarys_word() {
    let mut play = Play::new(Link::Tcp);
    play.say(OFFER, 1, 1, 4).say(ANSWER, 1, 1, ACCEPTED);
    play.wire.put(true, Some(90_000_000), "demo/other", b"x");
    let rows = play.rows();
    assert_eq!(at(&rows[0], "judged/longest_silence_ns"), "1000000");
    assert_eq!(at(&rows[0], "judged/past_lease"), "false");
    play.wire.put(true, Some(150_000_000), "demo/other", b"x");
    let rows = play.rows();
    assert_eq!(at(&rows[0], "judged/past_lease"), "true");

    let mut play = Play::new(Link::Tcp);
    play.moved(1)
        .say(END, 1, 0, 0)
        .say(END_ANSWER, 1, 1, ACCEPTED);
    play.wire.put(true, Some(900_000_000), "demo/other", b"x");
    let rows = play.rows();
    assert_eq!(at(&rows[0], "judged/longest_silence_ns"), "1000000");
    assert_eq!(at(&rows[0], "judged/past_lease"), "false");
}

#[test]
fn pieces_are_counted_by_what_they_brought() {
    let mut play = Play::new(Link::Tcp);
    play.say(OFFER, 1, 1, 4).pieces(1, &[0, 0]);
    play.wire
        .put(true, None, "demo/part", &[1, 2, 0, 4, 1, 2, 3, 4]);
    let rows = play.rows();
    for (path, said) in [
        ("judged/pieces", "3"),
        ("judged/repeated_pieces", "1"),
        ("judged/faulty_pieces", "1"),
        ("judged/received_bytes", "4"),
        ("judged/joined", "null"),
    ] {
        assert_eq!(at(&rows[0], path), said, "{path} of {rows:?}");
    }
}

/// What was not announced is said to be so.
#[test]
fn a_transfer_whose_offer_was_not_seen_has_no_key() {
    let mut play = Play::new(Link::Tcp);
    play.pieces(1, &[0, 1]);
    let rows = play.rows();
    assert_eq!(at(&rows[0], "state"), "whole");
    assert_eq!(at(&rows[0], "offer"), "null");
    assert_eq!(at(&rows[0], "judged/joined/target_keyexpr"), "null");
    assert_eq!(at(&rows[0], "judged/joined/target_cause"), "unannounced");
    assert_eq!(at(&rows[0], "judged/past_lease"), "null");
}

#[test]
fn a_capture_nothing_describes_has_no_transfer() {
    let mut play = Play::new(Link::Tcp);
    play.moved(1);
    let doc = play.document("demo/pose=json");
    assert!(rows(&doc).is_empty(), "{doc}");
    assert!(doc.starts_with(&format!("{{{},\"ok\":true", rev::envelope(rev::TRANSFERS))));
    assert_eq!(word(all(&doc, "let_go").first()), "0");
}

/// A handle's numbers, for a row of any list: the row's own place.
struct Numbers;

impl RowCoordinates for Numbers {
    fn list_id(&self, list: usize) -> Option<u64> {
        Some(list as u64 + 1)
    }
    fn scouting_list_id(&self, _: &crate::link::FlowKey) -> Option<u64> {
        None
    }
    fn row_seq(&self, _: usize, produced: u64) -> Option<u64> {
        Some(produced + 1)
    }
}

/// A since reader: the judge and the memory a handle keeps for it.
#[derive(Default)]
struct Reader {
    judge: crate::E2eMemory,
    memory: TransfersMemory,
}

impl Reader {
    fn read(&mut self, play: &Play, text: &str, after_seq: u64) -> String {
        let map = map_of(text);
        let d = &play.wire.d;
        let _ = self.judge.advance(d, &map, text, None).expect("judged");
        transfers_since_json(d, &Numbers, &self.judge, text, after_seq, &mut self.memory)
    }
}

/// The states of the rows a since document wrote, and its cursor.
fn told(doc: &str) -> (Vec<String>, u64, String) {
    let states = rows(doc).iter().map(|row| at(row, "state")).collect();
    let window = all(doc, "window");
    let through = at(&window[0], "through_seq").parse().expect("a number");
    (states, through, at(&window[0], "whole"))
}

#[test]
fn a_since_reader_is_told_of_the_transfers_that_moved() {
    let text = text_of(FULL);
    let mut play = Play::new(Link::Udp);
    let mut reader = Reader::default();
    play.moved(1).say(OFFER, 2, 1, 4);
    let doc = reader.read(&play, &text, 0);
    let (states, first, whole) = told(&doc);
    assert_eq!((states.len(), &*whole), (2, "true"), "{doc}");
    assert_eq!(states, ["whole", "offered"]);
    let row = &rows(&doc)[0];
    assert_ne!(at(row, "list_id"), "-", "{doc}");
    assert_ne!(at(row, "begun/at/seq"), "null", "{doc}");

    // Nothing moved, so nothing is told.
    let (states, through, whole) = told(&reader.read(&play, &text, first));
    assert_eq!((states.len(), through, &*whole), (0, first, "false"));

    // One transfer moves, and it alone is told.
    play.say(END, 1, 0, 0).say(END_ANSWER, 1, 1, ACCEPTED);
    let doc = reader.read(&play, &text, through);
    let (states, through, whole) = told(&doc);
    assert_eq!(
        (states.as_slice(), &*whole),
        (&[String::from("released")][..], "false"),
        "{doc}"
    );

    // Other declarations are another table, which a reader replaces.
    let (states, through, whole) = told(&reader.read(&play, "demo/pose=json", through));
    assert_eq!((states.len(), &*whole), (0, "true"));
    let (states, _, whole) = told(&reader.read(&play, &text, through));
    assert_eq!((states.len(), &*whole), (2, "true"));
}

/// The documents the revision's pins read: every key and every word.
pub(crate) fn documents_for_the_gates() -> Vec<String> {
    let mut play = Play::new(Link::Tcp);
    // Released, with a receiver that was told to stop.
    play.moved(1)
        .say(END, 1, 0, 0)
        .say(END_ANSWER, 1, 1, ACCEPTED);
    play.say(ANSWER, 1, 2, ACCEPTED).say(ABORT, 1, 2, LATE);
    play.say_as(ABORT_ANSWER, 1, 7, 2, 0, false);
    // Given up by its receiver, ended, offered, begun anew and moving.
    play.moved(2).say_as(ABORT, 2, 7, 2, LATE, false);
    play.say_as(ABORT, 2, 7, 1, LATE, false);
    play.moved(3).say(END, 3, 0, 0);
    play.say(OFFER, 4, 1, 4);
    play.say(OFFER, 5, 1, 4);
    play.wire
        .put(true, None, "demo/ctl", &[OFFER, 5, 7, 1, 4, 12, 6, 100]);
    play.pieces(5, &[0]);
    play.wire
        .put(true, None, "demo/part", &[5, 2, 1, 4, 1, 2, 3, 4]);
    // Every piece, of one the table has no key for and one nothing announced.
    play.wire
        .put(true, None, "demo/ctl", &[OFFER, 6, 7, 1, 4, 8, 6, 100]);
    play.pieces(6, &[0, 1]).pieces(7, &[0, 1]);
    // One whose messages say the rest of the numbers.
    let flat = concat!(
        r#"{"name":"flat","transfer":{"layouts":{"chunk":{"record":[{"name":"id","bytes":1},"#,
        r#"{"name":"at","bytes":1},{"name":"size","bytes":1}]}},"channels":{"pieces":{"#,
        r#""layout":"chunk","classes":{"piece":{"roles":{"id":"id","offset":"at","#,
        r#""total":"size"}}}}},"total_max":16}}"#
    );
    let text = format!("{}\n#flat={flat}\ndemo/flat=flat@pieces", text_of(FULL));
    play.wire
        .put(true, None, "demo/flat", &[1, 0, 2, b'a', b'b']);
    let mut reader = Reader::default();
    let mut docs = alloc::vec![reader.read(&play, &text, 0)];
    let (_, through, _) = told(&docs[0]);
    docs.push(reader.read(&play, &text, through));
    docs.push(play.document(&text));
    // A wide abort, the only one a transfer has of its own.
    let wide = FULL.replace(
        r#""sender":"by","receiver":"to","reason""#,
        r#""sender":"by","reason""#,
    );
    let mut play = Play::new(Link::Tcp);
    play.moved(1).say(ABORT, 1, 0, LATE);
    docs.push(play.document(&text_of(&wide)));
    // The same words on a datagram link, the sender at its other end, and
    // over the other family of addresses.
    let mut play = Play::new(Link::Udp);
    play.say_as(OFFER, 1, 7, 1, 4, false);
    docs.push(play.document(&text_of(FULL)));
    docs.push(over_ipv6());
    docs
}

/// The document of one piece that travelled between IPv6 addresses.
fn over_ipv6() -> String {
    use crate::datagram_tests::{frame_carrying, push, sender_space, udp_packet_v6};
    let record = push(sender_space(0, Some("demo/part")), &[1, 0, 1, 1, b'1']);
    let [mut low, mut high] = [[0u8; 16]; 2];
    (low[0], low[15], high[0], high[15]) = (0x20, 1, 0x20, 2);
    let packet = udp_packet_v6(low, 43210, high, 7447, &frame_carrying(&record));
    let mut d = crate::Dissection::new();
    d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &packet);
    d.finish();
    transfers_json(&d, &map_of(&text_of(FULL)))
}

#[test]
fn the_documents_are_their_revision() {
    let docs = documents_for_the_gates();
    let mut keys: Vec<&str> = docs.iter().flat_map(|doc| rev::key_set(doc)).collect();
    keys.sort_unstable();
    keys.dedup();
    let newest = rev::newest(rev::TRANSFERS).expect("a revision");
    assert_eq!(keys, newest.keys);
    let words = |key: &str| -> Vec<String> {
        let mut words: Vec<String> = docs
            .iter()
            .flat_map(|doc| all(doc, key))
            .filter_map(|value| match value {
                Json5Value::String(word) => Some(word),
                _ => None,
            })
            .collect();
        words.sort_unstable();
        words.dedup();
        words
    };
    let sorted = |words: &[&'static str]| {
        let mut words = words.to_vec();
        words.sort_unstable();
        words
    };
    assert_eq!(words("state"), sorted(&State::ALL.map(State::word)));
    assert_eq!(words("given_up_by"), sorted(&Side::ALL.map(Side::word)));
    assert_eq!(words("target_cause"), sorted(&NoKey::ALL.map(NoKey::word)));
    let roles = words("role");
    assert!(
        roles
            .iter()
            .all(|word| Role::ALL.iter().any(|role| role.word() == word)),
        "{roles:?}"
    );
}
