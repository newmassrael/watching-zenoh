// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Tests of [`crate::transfer_ledger`], on the synthetic protocol of
//! [`crate::transfer_rule_tests`].

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::payload::formats::{FormatMap, TransferBinding};
use crate::segment_chain::{Ended, Ending, Place, Unjoined};
use crate::segment_profile::Misplaced;
use crate::transfer_ledger::{
    Fault, NoKey, Sighting, TransferLedger, TransferMessage, MAX_TRANSFERS,
};
use crate::transfer_protocol::{write, Class, NoMessage, Role, TransferProtocol};
use crate::transfer_rule_tests::{declarations, KEYS, PROTOCOL};

/// The bytes of a message of `class`.
pub(crate) fn message(class: Class, given: &[(Role, u64)]) -> Vec<u8> {
    let protocol = TransferProtocol::parse(PROTOCOL).expect("a protocol");
    let mut out = [0u8; 64];
    let used = write(&protocol, class, given, &mut out).expect("a message");
    out[..used].to_vec()
}

/// An offer of the message numbered `target`, `total` bytes long.
pub(crate) fn offer(id: u64, target: u64, total: u64) -> Vec<u8> {
    message(
        Class::Offer,
        &[
            (Role::Id, id),
            (Role::Sender, 3),
            (Role::Target, target),
            (Role::Total, total),
        ],
    )
}

/// The piece at `index`.
pub(crate) fn piece(id: u64, index: u64, last: bool, chunk: &[u8]) -> Vec<u8> {
    let mut bytes = message(
        Class::Piece,
        &[
            (Role::Id, id),
            (Role::Index, index),
            (Role::Last, u64::from(last)),
            (Role::ChunkBytes, chunk.len() as u64),
        ],
    );
    bytes.extend_from_slice(chunk);
    bytes
}

struct Bench {
    map: FormatMap<'static>,
    ledger: TransferLedger,
    list: usize,
}

impl Bench {
    fn new(declarations: &str) -> Self {
        let mut map = FormatMap::new();
        map.declare_all(declarations).expect("declared");
        Self {
            map,
            ledger: TransferLedger::new(),
            list: 0,
        }
    }

    fn see(&mut self, from_low: bool, keyexpr: &str, payload: &[u8]) -> Option<TransferMessage> {
        let binding: &TransferBinding = self.map.transfer_for(keyexpr).expect("a rule").binding;
        self.ledger.receive(
            binding,
            &Sighting {
                list: self.list,
                from_low,
                keyexpr,
                payload,
                round_trip_ns: None,
                at: crate::transfer_ledger::At {
                    produced: 0,
                    record: 0,
                    packet: None,
                    observed_at_ns: None,
                },
            },
        )
    }

    fn open(&mut self, payload: &[u8]) -> TransferMessage {
        self.see(true, "demo/ctl/open", payload).expect("a message")
    }

    fn part(&mut self, payload: &[u8]) -> TransferMessage {
        self.see(true, "demo/ctl/part", payload).expect("a piece")
    }
}

fn bench() -> Bench {
    Bench::new(&declarations())
}

#[test]
fn an_announced_message_is_joined_and_given_its_key() {
    let mut bench = bench();
    let offered = bench.open(&offer(7, 257, 11));
    assert_eq!(offered.class, Some(Class::Offer));
    assert_eq!(
        offered.roles,
        [
            (Role::Id, 7),
            (Role::Sender, 3),
            (Role::Target, 257),
            (Role::Total, 11)
        ]
    );
    assert_eq!(offered.fault, None);
    let answer = message(
        Class::Answer,
        &[(Role::Id, 7), (Role::Receiver, 4), (Role::Result, 20)],
    );
    let answered = bench.see(false, "demo/ctl/open", &answer).expect("read");
    assert_eq!(answered.class, Some(Class::Answer));
    assert!(!answered.is_piece());

    let first = bench.part(&piece(7, 0, false, b"0123"));
    assert_eq!(first.taken.place, Some(Place::First));
    assert!(first.is_piece() && first.whole.is_none());
    // Out of its turn: the gap is said, and the message still completes.
    let last = bench.part(&piece(7, 2, true, b"89A"));
    assert_eq!(last.taken.missing, [(4, 8)]);
    let closing = bench.part(&piece(7, 1, false, b"4567"));
    assert_eq!(closing.taken.place, Some(Place::Closing));
    let whole = closing.whole.expect("the message");
    assert_eq!(&whole.bytes[..], b"0123456789A");
    assert_eq!(whole.target, Some(257));
    assert_eq!(whole.key, Ok(String::from("demo/pose")));

    // Sent again for another receiver: a repeat, and no second message.
    let again = bench.part(&piece(7, 0, false, b"0123"));
    assert_eq!(again.taken.place, Some(Place::AfterClosing));
    assert!(again.whole.is_none() && again.fault.is_none());
}

/// A message whose key is not known is given, with why; nothing is guessed.
#[test]
fn a_message_nothing_announced_has_no_key() {
    let mut bench = bench();
    let whole = bench
        .part(&piece(7, 0, true, b"0123"))
        .whole
        .expect("whole");
    assert_eq!((whole.target, whole.key), (None, Err(NoKey::Unannounced)));
    assert_eq!(&whole.bytes[..], b"0123");

    let _ = bench.open(&offer(8, 9, 4));
    let whole = bench
        .part(&piece(8, 0, true, b"0123"))
        .whole
        .expect("whole");
    assert_eq!(
        (whole.target, whole.key),
        (Some(9), Err(NoKey::TargetUnknown))
    );
}

/// A protocol that names no target: the message is read under the pieces' key.
#[test]
fn a_message_of_a_protocol_with_no_target_keeps_the_pieces_key() {
    let protocol = r#"{"name":"plain","transfer":{"layouts":{"chunk":{"record":[{"name":"id","bytes":1},{"name":"at","bytes":1},{"name":"size","bytes":1}]}},"channels":{"pieces":{"layout":"chunk","classes":{"piece":{"roles":{"id":"id","offset":"at","total":"size"}}}}},"total_max":16}}"#;
    let mut bench = Bench::new(&format!("#plain={protocol}\ndemo/ctl/part=plain@pieces"));
    let _ = bench.part(&[1, 2, 4, b'c', b'd']);
    let whole = bench.part(&[1, 0, 4, b'a', b'b']).whole.expect("whole");
    assert_eq!(&whole.bytes[..], b"abcd");
    assert_eq!(
        (whole.target, whole.key),
        (None, Ok(String::from("demo/ctl/part")))
    );
}

/// With no id, the piece at the front of the next message begins it.
#[test]
fn messages_with_no_id_follow_one_another() {
    let protocol = r#"{"name":"plain","transfer":{"layouts":{"chunk":{"record":[{"name":"at","bytes":1},{"name":"size","bytes":1}]}},"channels":{"pieces":{"layout":"chunk","classes":{"piece":{"roles":{"offset":"at","total":"size"}}}}},"total_max":16}}"#;
    let mut bench = Bench::new(&format!("#plain={protocol}\ndemo/ctl/part=plain@pieces"));
    for text in [b"abcd", b"efgh"] {
        let part = |at: u8, chunk: &[u8]| [&[at, 4], chunk].concat();
        assert!(bench.part(&part(0, &text[..2])).whole.is_none());
        let whole = bench.part(&part(2, &text[2..])).whole;
        assert_eq!(&whole.expect("whole").bytes[..], text);
    }
}

#[test]
fn an_offer_made_again_repeats_the_transfer_or_begins_it_anew() {
    let mut bench = bench();
    let _ = bench.open(&offer(7, 257, 8));
    let _ = bench.part(&piece(7, 0, false, b"0123"));
    // To another receiver: the same transfer.
    assert!(bench.open(&offer(7, 257, 8)).taken.ended.is_empty());
    let whole = bench.part(&piece(7, 1, true, b"4567")).whole;
    assert_eq!(&whole.expect("whole").bytes[..], b"01234567");

    // One that is over: the next message of the number.
    assert!(bench.open(&offer(7, 258, 4)).taken.ended.is_empty());
    let whole = bench
        .part(&piece(7, 0, true, b"abcd"))
        .whole
        .expect("whole");
    assert_eq!(whole.key, Ok(String::from("demo/map")));

    // One that says another length, over an open one: that one ends here.
    let _ = bench.open(&offer(7, 257, 8));
    let _ = bench.part(&piece(7, 0, false, b"0123"));
    assert_eq!(
        bench.open(&offer(7, 257, 9)).taken.ended,
        [Ended {
            transfer: 7,
            total: Some(8),
            received: 4,
            ending: Ending::Superseded,
        }]
    );
    let whole = bench.part(&piece(7, 0, true, b"012345678")).whole;
    assert_eq!(&whole.expect("whole").bytes[..], b"012345678");
}

/// Either side may abort; an offer of an aborted transfer begins it anew.
#[test]
fn an_abort_or_an_end_lets_the_next_offer_begin_anew() {
    let abort = message(Class::Abort, &[(Role::Id, 7), (Role::Reason, 4)]);
    let end = message(Class::End, &[(Role::Id, 7), (Role::Moved, 4)]);
    for (from_low, over, anew) in [
        (true, &abort, true),
        (false, &abort, true),
        (true, &end, true),
        // An end is the sender's to say.
        (false, &end, false),
    ] {
        let mut bench = bench();
        let _ = bench.open(&offer(7, 257, 8));
        let _ = bench.part(&piece(7, 0, false, b"0123"));
        assert!(bench.see(from_low, "demo/ctl/stop", over).is_some());
        let ended = bench.open(&offer(7, 257, 8)).taken.ended;
        assert_eq!(ended.len(), usize::from(anew), "{from_low} {over:?}");
    }
}

#[test]
fn transfers_of_one_number_are_told_apart_by_list_and_direction() {
    let mut bench = bench();
    for (list, from_low) in [(0, true), (0, false), (1, true)] {
        bench.list = list;
        let _ = bench.see(from_low, "demo/ctl/open", &offer(7, 257, 8));
        let first = bench.see(from_low, "demo/ctl/part", &piece(7, 0, false, b"0123"));
        assert_eq!(first.expect("read").taken.place, Some(Place::First));
    }
    assert_eq!(bench.ledger.len(), 3);
    bench.list = 0;
    let _ = bench.see(false, "demo/ctl/part", &piece(7, 1, true, b"low!"));
    let whole = bench.part(&piece(7, 1, true, b"4567")).whole;
    assert_eq!(&whole.expect("whole").bytes[..], b"01234567");
}

#[test]
fn what_is_wrong_with_a_message_is_said_and_joins_nothing() {
    let misplaced = |why| Fault::Unjoined(Unjoined::Misplaced(why));
    let mut seen = Vec::new();

    let mut bench = bench();
    for (payload, fault) in [
        (offer(1, 257, 0), misplaced(Misplaced::EmptyTotal)),
        (offer(2, 257, 65537), misplaced(Misplaced::TotalPastMax)),
    ] {
        assert_eq!(bench.open(&payload).fault, Some(fault));
        seen.push(fault);
    }
    let none = bench.open(&[0x58, 0x63]);
    assert_eq!((none.class, none.roles.len()), (None, 0));
    assert_eq!(none.fault, Some(Fault::NoMessage(NoMessage::NoClass)));
    seen.extend(none.fault);
    let malformed = bench.open(&[0x07]).fault.expect("a fault");
    assert_eq!(malformed.word(), "malformed");
    seen.push(malformed);

    let _ = bench.open(&offer(7, 257, 10));
    let mut short = piece(7, 0, false, b"0123");
    short[11] = 5;
    for (payload, word) in [
        (alloc::vec![0u8; 5], "short"),
        (short, "length_mismatch"),
        (piece(7, 1, false, b"0123"), "first_piece_missing"),
        (piece(7, 0, false, b""), "empty_chunk"),
        (piece(7, 0, true, b"0123"), "total_disagrees"),
    ] {
        let told = bench.part(&payload);
        let fault = told.fault.expect("a fault");
        assert_eq!(fault.word(), word);
        assert!(told.taken.place.is_none() && told.whole.is_none());
        seen.push(fault);
    }
    let _ = bench.open(&offer(8, 257, 10));
    assert_eq!(bench.part(&piece(8, 0, false, b"0123")).fault, None);
    for (payload, word) in [
        (piece(8, 1, false, b"45678"), "piece_length"),
        (piece(8, 1, false, b"456"), "piece_length"),
        (piece(8, 2, true, b"89A"), "past_total"),
        (piece(8, 65535, false, b"0123"), "total_past_max"),
    ] {
        let fault = bench.part(&payload).fault.expect("a fault");
        assert_eq!(fault.word(), word);
        seen.push(fault);
    }
    // None of them moved it.
    let _ = bench.part(&piece(8, 1, false, b"4567"));
    let whole = bench.part(&piece(8, 2, true, b"89")).whole;
    assert_eq!(&whole.expect("whole").bytes[..], b"0123456789");
    for fault in Fault::ALL {
        assert!(seen.contains(&fault), "{fault:?} is shown by nothing here");
    }
}

/// A channel whose layout holds a mark reads nothing of another message.
#[test]
fn a_marked_channel_passes_over_what_has_another_mark() {
    let marked = PROTOCOL.replace(
        r#"{"name":"len","bytes":1}"#,
        r#"{"name":"len","bytes":1},{"name":"mark","bytes":1,"equals":90}"#,
    );
    assert_ne!(marked, PROTOCOL);
    let mut bench = Bench::new(&format!(
        "#handover-a={marked}\n#keys-a={KEYS}\ndemo/ctl/part=handover-a@pieces"
    ));
    let mut bytes = piece(7, 0, true, b"\x5Aabc");
    bytes[11] = 3;
    assert!(bench.part(&bytes).whole.is_some());
    bytes[12] = 0x5B;
    assert_eq!(bench.see(true, "demo/ctl/part", &bytes), None);
    assert_eq!(bench.see(true, "demo/ctl/part", b"other"), None);
}

#[test]
fn the_transfers_kept_are_bounded_and_the_stalest_goes_first() {
    let mut bench = bench();
    let _ = bench.open(&offer(0, 257, 8));
    let _ = bench.part(&piece(0, 0, false, b"0123"));
    for id in 1..MAX_TRANSFERS as u64 {
        assert!(bench.open(&offer(id, 257, 8)).taken.ended.is_empty());
    }
    let crowded = bench.open(&offer(MAX_TRANSFERS as u64, 257, 8));
    assert_eq!(bench.ledger.len(), MAX_TRANSFERS);
    assert_eq!(
        crowded.taken.ended,
        [Ended {
            transfer: 0,
            total: Some(8),
            received: 4,
            ending: Ending::Evicted,
        }]
    );
}

/// A message names its transfer by a number no other has, and the one let go of
/// to keep a new one is told with the message that made it go.
#[test]
fn a_message_names_its_transfer_and_the_one_it_displaced() {
    let mut bench = bench();
    let first = bench.open(&offer(0, 257, 4)).transfer;
    assert_eq!(first, Some(1));
    assert_eq!(bench.part(&piece(0, 0, true, b"0123")).transfer, first);
    for id in 1..MAX_TRANSFERS as u64 {
        let _ = bench.open(&offer(id, 257, 8));
        assert_eq!(bench.ledger.displaced(), None);
    }
    let crowding = bench.open(&offer(MAX_TRANSFERS as u64, 257, 8));
    assert_eq!(crowding.transfer, Some(MAX_TRANSFERS as u64 + 1));
    let gone = bench.ledger.displaced().expect("one was let go of");
    assert!(bench.ledger.get(gone).is_none());
    assert_eq!(
        bench.ledger.get(MAX_TRANSFERS as u64 + 1).map(|t| t.number),
        crowding.transfer
    );
    let _ = bench.part(&piece(MAX_TRANSFERS as u64, 0, false, b"0123"));
    assert_eq!(bench.ledger.displaced(), None, "this one displaced none");
}

/// A transfer begins with its offer, or, in a protocol with none, with the
/// piece at the front of its message.
#[test]
fn only_an_offer_or_the_front_piece_opens_a_transfer() {
    let mut offered = bench();
    assert!(offered.open(&offer(7, 257, 8)).opens());
    assert!(!offered.part(&piece(7, 0, false, b"0123")).opens());
    let protocol = r#"{"name":"plain","transfer":{"layouts":{"chunk":{"record":[{"name":"id","bytes":1},{"name":"at","bytes":1},{"name":"size","bytes":1}]}},"channels":{"pieces":{"layout":"chunk","classes":{"piece":{"roles":{"id":"id","offset":"at","total":"size"}}}}},"total_max":16}}"#;
    let mut plain = Bench::new(&format!("#plain={protocol}\ndemo/ctl/part=plain@pieces"));
    assert!(!plain.part(&[1, 2, 4, b'c', b'd']).opens());
    assert!(plain.part(&[1, 0, 4, b'a', b'b']).opens());
}
