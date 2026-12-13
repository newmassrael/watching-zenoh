// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::num::NonZeroU64;

use crate::e2e_profile::DocError;
use crate::message_layout::Unread;
use crate::transfer_message::{self, Cut, NoPlace, Numbers};
use crate::transfer_protocol::{
    name_of, read, result_called, write, AbortReason, Answered, Class, IdCount, Message, NoMessage,
    OfferResult, PieceOrder, PieceSize, Role, To, TransferProtocol, MAX_CHANNELS,
};

/// A protocol with every class: control messages in protobuf on two channels, pieces on a third.
const FULL: &str = r#"{"name":"handover-a","transfer":{
    "layouts":{
        "control":{"protobuf":[
            {"name":"id","number":2,"wire":"fixed64"},{"name":"by","number":3},
            {"name":"for","number":4},{"name":"bytes","number":6},{"name":"word","number":7},
            {"name":"about","number":9},{"name":"kind","number":11},{"name":"wait","number":12},
            {"name":"cut","number":13}]},
        "chunk":{"record":[
            {"name":"id","bytes":8,"split":[{"name":"who","lsb":40,"width":24}]},
            {"name":"at","bytes":3,"order":"little"},{"name":"len","bytes":2},
            {"name":"bits","bytes":1,"split":[{"name":"end","lsb":7,"width":1}]}]}},
    "channels":{
        "open":{"layout":"control","classes":{
            "offer":{"when":{"kind":8},"roles":{"id":"id","sender":"by","receiver":"for",
                "target":"about","total":"bytes","piece_bytes":"cut"}},
            "answer":{"when":{"kind":9},"roles":{"id":"id","sender":"by","receiver":"for",
                "result":"word","retry_ms":"wait","piece_bytes":"cut"}}}},
        "close":{"layout":"control","classes":{
            "end":{"when":{"kind":5},"roles":{"id":"id","sender":"by","receiver":"for","moved":"bytes"}},
            "end_answer":{"when":{"kind":6},"roles":{"id":"id","sender":"by","receiver":"for",
                "result":"word","moved":"bytes"}},
            "abort":{"when":{"kind":7},"roles":{"id":"id","reason":"word","initiator":"by"}}}},
        "pieces":{"layout":"chunk","to":"node","classes":{
            "piece":{"roles":{"id":"id","index":"at","last":"bits.end","chunk_bytes":"len"}}}}},
    "pieces":{"size":"first","order":"strict"},
    "id":{"lsb":0,"width":40},
    "results":{"accepted":20,"busy":30,"no_room":40},
    "reasons":{"late":1,"gap":2},
    "target":{"keys":"keys-a"},
    "total_max":65536}}"#;

fn protocol(text: &str) -> TransferProtocol {
    TransferProtocol::parse(text).expect("a protocol")
}

fn refused(text: &str) -> (String, String) {
    match TransferProtocol::parse(text) {
        Err(DocError::Invalid { path, reason }) => (path, reason),
        other => panic!("expected a refusal with a place, got {other:?}"),
    }
}

fn message<'p>(
    protocol: &TransferProtocol,
    channel: &str,
    payload: &'p [u8],
) -> Result<Message<'p>, NoMessage> {
    let at = protocol.channel(channel).expect(channel);
    read(protocol, &protocol.channels()[at], payload)
}

fn written(protocol: &TransferProtocol, class: Class, given: &[(Role, u64)]) -> Vec<u8> {
    let mut out = [0u8; 128];
    let len = write(protocol, class, given, &mut out).expect("a message");
    out[..len].to_vec()
}

#[test]
fn a_protocol_is_read_whole() {
    let full = protocol(FULL);
    assert!(TransferProtocol::is_transfer_protocol(FULL));
    assert!(!TransferProtocol::is_transfer_protocol(r#"{"name":"x"}"#));
    assert!(!TransferProtocol::is_transfer_protocol("demo"));
    assert_eq!(full.name(), "handover-a");
    let channels: Vec<_> = full
        .channels()
        .iter()
        .map(|c| (c.name(), c.to(), c.classes().len()))
        .collect();
    assert_eq!(
        channels,
        [
            ("open", To::Key, 2),
            ("close", To::Key, 3),
            ("pieces", To::Node, 1)
        ]
    );
    assert_eq!(full.piece_size(), Some(PieceSize::First));
    assert_eq!(full.order(), PieceOrder::Strict);
    assert_eq!(full.id_count(), Some(IdCount { lsb: 0, width: 40 }));
    assert_eq!(full.results()[OfferResult::Busy as usize], Some(30));
    assert_eq!(result_called(full.results(), 40), Some("no_room"));
    assert_eq!(result_called(full.results(), 41), None);
    assert_eq!(name_of(full.reasons(), 3), None);
    assert_eq!(full.target_keys(), Some("keys-a"));
    assert_eq!(full.total_max(), 65536);
    assert!(full.class(Class::AbortAnswer).is_none());
}

/// Bytes laid by hand, so a reader and a writer that share a mistake still differ from them.
/// Turned red by a class taken for another, a role read from another field or a chunk cut wrong.
#[test]
fn a_message_is_read_as_its_class() {
    let full = protocol(FULL);
    let offer = [
        0x11, 8, 7, 6, 5, 4, 3, 2, 1, // 2: the id
        0x18, 3, // 3: by
        0x30, 0xAC, 0x02, // 6: 300 bytes
        0x48, 77, // 9: about
        0x58, 8, // 11: kind
    ];
    let read_back = message(&full, "open", &offer).expect("an offer");
    assert_eq!(read_back.class, Class::Offer);
    for (role, wanted) in [
        (Role::Id, Some(0x0102_0304_0506_0708)),
        (Role::Sender, Some(3)),
        (Role::Receiver, Some(0)),
        (Role::Total, Some(300)),
        (Role::Target, Some(77)),
        (Role::PieceBytes, Some(0)),
        (Role::Result, None),
    ] {
        assert_eq!(read_back.role(role), wanted, "{role:?}");
    }
    let mut answer = offer;
    answer[17] = 9;
    assert_eq!(
        message(&full, "open", &answer).expect("an answer").class,
        Class::Answer
    );
    let mut neither = offer;
    neither[17] = 5;
    assert_eq!(message(&full, "open", &neither), Err(NoMessage::NoClass));
    assert_eq!(
        message(&full, "close", &neither).expect("an end").class,
        Class::End
    );
    assert_eq!(
        message(&full, "open", &offer[..5]),
        Err(NoMessage::Unread(Unread::Short))
    );

    let piece = [
        0, 0, 0, 0, 0, 0, 1, 2, // the id
        4, 1, 0, // the index
        0, 3,    // three bytes
        0x81, // the last
        b'a', b'b', b'c',
    ];
    let read_back = message(&full, "pieces", &piece).expect("a piece");
    assert_eq!(read_back.class, Class::Piece);
    assert_eq!(read_back.role(Role::Id), Some(0x0102));
    assert_eq!(read_back.role(Role::Index), Some(0x0104));
    assert_eq!(read_back.role(Role::Last), Some(1));
    assert_eq!(read_back.chunk, b"abc");
    assert_eq!(
        message(&full, "pieces", &piece[..16]),
        Err(NoMessage::LengthMismatch)
    );
}

#[test]
fn a_message_written_is_read_back() {
    let full = protocol(FULL);
    let given = [
        (Role::Id, u64::MAX),
        (Role::Sender, 9),
        (Role::Receiver, 70_000),
        (Role::Result, 30),
        (Role::RetryMs, 250),
        (Role::Moved, 5),
        (Role::Initiator, 2),
        (Role::Reason, 1),
        (Role::Target, 258),
        (Role::Total, 65_536),
        (Role::PieceBytes, 512),
    ];
    for (channel, class) in [
        ("open", Class::Offer),
        ("open", Class::Answer),
        ("close", Class::End),
        ("close", Class::EndAnswer),
    ] {
        let bytes = written(&full, class, &given);
        let read_back = message(&full, channel, &bytes).expect("a message");
        assert_eq!(read_back.class, class);
        let plan = full.plan();
        let roles = plan.class(class).expect("a class").roles;
        for (role, value) in given {
            let wanted = roles.cell(role).map(|_| value);
            assert_eq!(read_back.role(role), wanted, "{class:?} {role:?}");
        }
    }
    let mut out = [0u8; 128];
    assert_eq!(write(&full, Class::AbortAnswer, &given, &mut out), None);
    let wide = [(Role::Index, 1 << 24)];
    assert_eq!(write(&full, Class::Piece, &wide, &mut out), None);
    assert_eq!(write(&full, Class::Piece, &[], &mut out[..13]), None);
    assert_eq!(write(&full, Class::Piece, &[], &mut out[..14]), Some(14));
}

/// The numbers of a message are those it was given, each by its role and no other: a role given
/// none reads as none and as 0, and one given twice holds the last. Turned red by two roles that
/// share a place, or a 0 given that reads as none.
#[test]
fn the_numbers_of_a_message_are_those_given() {
    let mut numbers = Numbers::NONE;
    assert!(Role::ALL.iter().all(|role| numbers.get(*role).is_none()));
    for (at, role) in (0u64..).zip(Role::ALL) {
        numbers.set(role, at);
        assert_eq!(numbers.get(role), Some(at), "{role:?}");
    }
    for (at, role) in (0u64..).zip(Role::ALL) {
        assert_eq!((numbers.get(role), numbers.or_zero(role)), (Some(at), at));
    }
    let given = Numbers::of(&[(Role::Last, 0), (Role::Id, 7), (Role::Id, 9)]);
    assert_eq!(
        (given.get(Role::Last), given.get(Role::Id)),
        (Some(0), Some(9))
    );
    assert_eq!(
        (given.get(Role::Total), given.or_zero(Role::Total)),
        (None, 0)
    );
}

/// One language for protocols unlike each other: the description is not one deployment's.
#[test]
fn unlike_protocols_are_one_language() {
    // Pieces that say everything themselves, as a segment profile's do.
    let alone = protocol(
        r#"{"name":"alone","transfer":{
            "layouts":{"piece":{"record":[{"name":"mark","bytes":2,"equals":"0xA5C3"},
                {"name":"number","bytes":1},{"name":"size","bytes":3,"order":"little"},
                {"name":"at","bytes":3,"order":"little"}]}},
            "channels":{"all":{"layout":"piece","classes":{"piece":{"roles":
                {"id":"number","total":"size","offset":"at"}}}}},
            "total_max":4096}}"#,
    );
    assert_eq!((alone.piece_size(), alone.order()), (None, PieceOrder::Any));
    assert_eq!(alone.id_count(), Some(IdCount { lsb: 0, width: 8 }));
    let bytes = written(&alone, Class::Piece, &[(Role::Id, 7), (Role::Total, 9)]);
    assert_eq!(bytes, [0xA5, 0xC3, 7, 9, 0, 0, 0, 0, 0]);

    // Blocks numbered one by one, the size of a block agreed first, one transfer at a time.
    let blocks = protocol(
        r#"{"name":"blocks","transfer":{
            "layouts":{"word":{"record":[{"name":"op","bytes":1},{"name":"end","bytes":1},
                {"name":"n","bytes":2}]}},
            "channels":{"all":{"layout":"word","classes":{
                "offer":{"when":{"op":2},"roles":{"piece_bytes":"n"}},
                "answer":{"when":{"op":6},"roles":{"result":"n"}},
                "piece":{"when":{"op":3},"roles":{"index":"n","last":"end"}}}}},
            "pieces":{"size":512},"results":{"accepted":0},"total_max":65536}}"#,
    );
    assert_eq!(blocks.id_count(), None);
    assert_eq!(
        blocks.piece_size(),
        NonZeroU64::new(512).map(PieceSize::Bytes)
    );
    let block = message(&blocks, "all", &[3, 0, 0, 1, b'x']).expect("a block");
    assert_eq!(block.role(Role::Id), None);
    assert_eq!((block.role(Role::Index), block.chunk), (Some(1), &b"x"[..]));

    // A download asked for, moved and ended by request and response.
    let download = protocol(
        r#"{"name":"download","transfer":{
            "layouts":{"ask":{"record":[{"name":"op","bytes":1},{"name":"size","bytes":4}]},
                       "move":{"record":[{"name":"op","bytes":1,"equals":"0x36"},{"name":"n","bytes":1}]}},
            "channels":{
                "asks":{"layout":"ask","classes":{
                    "offer":{"when":{"op":"0x34"},"roles":{"total":"size"}},
                    "answer":{"when":{"op":"0x74"},"roles":{"result":"size"}},
                    "end":{"when":{"op":"0x37"}}, "end_answer":{"when":{"op":"0x77"}}}},
                "moves":{"layout":"move","classes":{"piece":{"roles":{"index":"n"}}}}},
            "pieces":{"size":"first"},"results":{"accepted":0},"total_max":4096}}"#,
    );
    assert_eq!(
        message(&download, "asks", &[0x77, 0, 0, 0, 0])
            .expect("a response")
            .class,
        Class::EndAnswer
    );
}

/// The whole of [`FULL`] with one text in it replaced.
fn but(old: &str, new: &str) -> String {
    assert_eq!(FULL.matches(old).count(), 1, "{old}");
    FULL.replace(old, new)
}

/// A protocol as a node runs it says what its description says, and reads and writes the same.
#[test]
fn a_protocol_and_its_plan_read_and_write_alike() {
    let full = protocol(FULL);
    let plan = full.plan();
    assert_eq!(plan.classes.iter().flatten().count(), 6);
    assert_eq!(plan.class(Class::AbortAnswer), None);
    let piece = plan.class(Class::Piece).expect("a piece");
    assert_eq!((piece.channel, piece.to), (2, To::Node));
    // Turned red by a class its channel does not carry, or is not said to.
    for (at, channel) in full.channels().iter().enumerate() {
        let mut carried: Vec<Class> = channel.classes().iter().map(|row| row.class()).collect();
        carried.sort();
        assert!(plan.carried_by(at).map(|(class, _)| class).eq(carried));
    }
    assert_eq!(plan.carried_by(MAX_CHANNELS).count(), 0);
    let said = OfferResult::ALL.map(|result| plan.result(result));
    let wanted = [Some(20), Some(40), Some(30), None, None, None, None];
    assert_eq!(said, wanted);
    assert_eq!(plan.result_of(40), Some(OfferResult::NoRoom));
    assert_eq!(plan.result_of(41), None);
    assert_eq!(
        AbortReason::ALL.map(|reason| plan.reason(reason)),
        [None; 3],
        "its reasons are called otherwise"
    );
    assert_eq!((plan.order, plan.total_max), (PieceOrder::Strict, 65536));

    let given = [(Role::Id, 5), (Role::Sender, 9), (Role::Receiver, 4)];
    for (class, row) in Class::ALL.iter().zip(plan.classes) {
        let Some(row) = row else { continue };
        let mut out = [0u8; 128];
        let len = transfer_message::write(&plan, *class, &Numbers::of(&given), &mut out)
            .expect("a message");
        assert_eq!(written(&full, *class, &given), out[..len], "{class:?}");
        let channel = &full.channels()[usize::from(row.channel)];
        let by_plan = transfer_message::read(&plan, usize::from(row.channel), &out[..len]);
        assert_eq!(by_plan, read(&full, channel, &out[..len]), "{class:?}");
        assert_eq!(by_plan.map(|message| message.class), Ok(*class));
    }
    assert_eq!(
        transfer_message::read(&plan, 3, &[]),
        Err(NoMessage::NoClass)
    );

    // With no other word for it, a receiver is refused nothing but time.
    let text = but(r#","no_room":40"#, "");
    let text = text.replace(r#""late":1"#, r#""broken":8,"lease":9"#);
    let bare = protocol(&text);
    let plan = bare.plan();
    let said = OfferResult::ALL.map(|result| plan.result(result));
    assert_eq!(said, [Some(20), None, Some(30), None, None, None, None]);
    let said = AbortReason::ALL.map(|reason| plan.reason(reason));
    assert_eq!(said, [Some(8), Some(9), None]);
    assert_eq!(AbortReason::of_word("lease"), Some(AbortReason::Lease));
    assert_eq!(AbortReason::of_word("late"), None, "a sender's own reason");
}

/// The two halves of an id, for a count at its low end, one in the middle of it and one that is
/// all of it. Turned red by `IdCount::own` keeping the counting bits, or not closing up.
#[test]
fn an_id_is_its_count_and_the_senders_own() {
    let low = IdCount { lsb: 0, width: 24 };
    assert_eq!((low.count(0x0A00_0007), low.own(0x0A00_0007)), (7, 10));
    let middle = IdCount { lsb: 4, width: 8 };
    assert_eq!((middle.count(0xABCD), middle.own(0xABCD)), (0xBC, 0xAD));
    let high = IdCount { lsb: 56, width: 8 };
    assert_eq!(
        (high.count(u64::MAX), high.own(u64::MAX)),
        (0xFF, u64::MAX >> 8)
    );
    let whole = IdCount { lsb: 0, width: 64 };
    assert_eq!((whole.count(u64::MAX), whole.own(u64::MAX)), (u64::MAX, 0));

    // A protocol whose every bit counts leaves its sender none.
    let full = protocol(FULL);
    assert_eq!(
        full.id_halves(0x05_0000_0007),
        Some((0x05_0000_0007, Some(0)))
    );
    let every = protocol(&FULL.replace(r#""width":40"#, r#""width":64"#));
    assert_eq!(every.id_halves(7), Some((7, None)));
}

/// What an answer comes to. Turned red by a rule of `TransferPlan::answered` that reads a result
/// the protocol does not name as taken, or an end's busy as one to ask again.
#[test]
fn an_answer_comes_to_one_of_three() {
    let full = protocol(FULL);
    let plan = full.plan();
    let offered = |result| plan.answered(Class::Answer, result);
    assert_eq!(offered(Some(20)), Some(Answered::Accepted));
    assert_eq!(offered(Some(30)), Some(Answered::Busy));
    assert_eq!(offered(Some(40)), Some(Answered::Refused));
    assert_eq!(offered(Some(41)), Some(Answered::Refused));
    assert_eq!(offered(None), Some(Answered::Refused));
    let ended = |result| plan.answered(Class::EndAnswer, result);
    assert_eq!(ended(Some(20)), Some(Answered::Accepted));
    assert_eq!(ended(None), Some(Answered::Accepted));
    assert_eq!(ended(Some(30)), Some(Answered::Refused));
    assert_eq!(ended(Some(41)), Some(Answered::Refused));
    for class in Class::ALL {
        let answers = matches!(class, Class::Answer | Class::EndAnswer);
        assert_eq!(
            plan.answered(class, Some(20)).is_some(),
            answers,
            "{class:?}"
        );
    }
}

/// A result is a word of the one table, each named once; any other word is refused where it
/// stands. Turned red by `read_results` in `transfer_protocol.rs` letting a word through.
#[test]
fn the_results_of_an_answer_are_the_words_of_one_table() {
    let every = r#","no_room":40,"unsupported":41,"invalid_size":42,"invalid_parameter":43,
        "not_held":44"#;
    let all = protocol(&but(r#","no_room":40"#, every));
    let plan = all.plan();
    for (n, result) in OfferResult::ALL.into_iter().enumerate() {
        let value = plan.result(result).expect("named");
        assert_eq!(plan.result_of(value), Some(result), "{}", result.word());
        assert_eq!(OfferResult::of_word(result.word()), Some(result));
        assert_eq!(OfferResult::ALL[n], result);
    }
    assert_eq!(OfferResult::of_word("refused"), None);
    let (path, reason) = refused(&but(r#""no_room":40"#, r#""refused":40"#));
    assert_eq!(path, "/transfer/results/refused");
    assert!(reason.contains("is not a result of an answer"), "{reason}");
}

/// Where a piece stands, by what is known of its message.
#[test]
fn a_piece_stands_where_its_numbers_say() {
    let full = protocol(FULL);
    let piece = |index: u64, last: u64, length: usize| {
        let mut bytes = written(
            &full,
            Class::Piece,
            &[
                (Role::Index, index),
                (Role::Last, last),
                (Role::ChunkBytes, length as u64),
            ],
        );
        bytes.resize(bytes.len() + length, 7);
        bytes
    };
    let cut = Cut {
        piece_size: Some(PieceSize::First),
        total_max: 100,
        total: None,
        first: None,
        next: None,
    };
    let seen = Cut {
        first: Some(10),
        ..cut
    };
    let known = Cut {
        total: Some(25),
        ..seen
    };
    for (cut, index, last, length, wanted) in [
        (cut, 0, 0, 10, Ok(0)),
        (cut, 1, 0, 10, Err(NoPlace::FirstPieceMissing)),
        (seen, 2, 0, 10, Ok(20)),
        (seen, 2, 0, 5, Err(NoPlace::PieceLength)),
        (seen, 2, 1, 5, Ok(20)),
        (seen, 2, 1, 11, Err(NoPlace::PieceLength)),
        (seen, 9, 0, 10, Ok(90)),
        (seen, 10, 0, 10, Err(NoPlace::TotalPastMax)),
        (seen, 0, 0, 0, Err(NoPlace::EmptyChunk)),
        (known, 2, 0, 5, Ok(20)),
        (known, 2, 0, 10, Err(NoPlace::PastTotal)),
    ] {
        let bytes = piece(index, last, length);
        let read_back = message(&full, "pieces", &bytes).expect("a piece");
        let case = format!("{index} {last} {length} of {:?}", cut.total);
        assert_eq!(cut.place(&read_back), wanted, "{case}");
    }
    assert_eq!(cut.bad_total(0), Some(NoPlace::EmptyTotal));
    assert_eq!(cut.bad_total(101), Some(NoPlace::TotalPastMax));
    assert_eq!(cut.bad_total(100), None);
}

/// The refusals of a protocol, in their words at their place.
#[test]
fn a_protocol_is_refused_at_its_place() {
    let offer = "/transfer/channels/open/classes/offer";
    let cases: [(String, &str, &str); 25] = [
        (
            but(r#""when":{"kind":9},"roles":{"id":"id","sender":"by","receiver":"for",
                "result""#, r#""when":{"kind":8},"roles":{"id":"id","sender":"by","receiver":"for",
                "result""#),
            "/transfer/channels/open/classes/answer",
            "a message could be this and a `offer`: the two `when`s hold no field to two values",
        ),
        (
            but(r#""offer":{"when":{"kind":8},"#, r#""offer":{"#),
            "/transfer/channels/open/classes/answer",
            "a message could be this and a `offer`: the two `when`s hold no field to two values",
        ),
        (
            but(r#""abort":{"when":{"kind":7},"roles":{"id":"id","reason":"word","initiator":"by"}}"#, r#""offer":{"when":{"kind":7},"roles":{"id":"id"}}"#),
            "/transfer/channels/close/classes/offer",
            "another channel carries this class",
        ),
        (
            but(r#""abort":{"#, r#""pause":{"#),
            "/transfer/channels/close/classes/pause",
            "`pause` is not a class of message",
        ),
        (
            but(r#""pieces":{"layout":"chunk","#, r#""pieces":{"layout":"control","#),
            "/transfer/channels/pieces/classes/piece",
            "a piece's chunk follows a header: its layout is a `record`",
        ),
        (
            but(r#""pieces":{"layout":"chunk","#, r#""pieces":{"layout":"chunks","#),
            "/transfer/channels/pieces/layout",
            "no layout is called `chunks`",
        ),
        (
            but(r#""to":"node""#, r#""to":"all""#),
            "/transfer/channels/pieces/to",
            "`all` is not whom a channel's messages go to: write \"key\" or \"node\"",
        ),
        (
            but(r#""total":"bytes""#, r#""moved":"bytes""#),
            "/transfer/channels/open/classes/offer/roles/moved",
            "a message of class `offer` has no `moved`",
        ),
        (
            but(r#""total":"bytes""#, r#""size":"bytes""#),
            "/transfer/channels/open/classes/offer/roles/size",
            "`size` is not a role",
        ),
        (
            but(r#""total":"bytes""#, r#""total":"byte""#),
            "/transfer/channels/open/classes/offer/roles/total",
            "no field is called `byte`",
        ),
        (
            but(r#""total":"bytes""#, r#""total":"kind""#),
            "/transfer/channels/open/classes/offer/roles/total",
            "the field `kind` is already in use in this class: a field has one use",
        ),
        (
            but(r#""index":"at""#, r#""index":"id.who""#),
            "/transfer/channels/pieces/classes/piece/roles/index",
            "the field `id.who` is already in use in this class: a field has one use",
        ),
        (
            but(r#"{"name":"at","bytes":3,"#, r#"{"name":"at","bytes":3,"equals":1,"#),
            "/transfer/channels/pieces/classes/piece/roles/index",
            "the field `at` holds a fixed value (`equals`): it says nothing of a message",
        ),
        (
            but(r#""abort":{"when":{"kind":7},"roles":{"id":"id","#, r#""abort":{"when":{"kind":7},"roles":{"#),
            "/transfer/channels",
            "`abort` has no `id`, and another class has: nothing would say which transfer it is of",
        ),
        (
            but(r#""index":"at","#, ""),
            "/transfer/channels",
            "`piece` states either its `index` or its `offset`: that is what places it",
        ),
        (
            but(r#""end":{"when":{"kind":5},"#, r#""abort_answer":{"when":{"kind":5},"#),
            "/transfer/channels",
            "`end_answer` answers a message no channel carries",
        ),
        (
            but(r#""pieces":{"size":"first","order":"strict"},"#, ""),
            "/transfer",
            "a piece that says its `index` needs `pieces.size`, the bytes of the pieces before it",
        ),
        (
            but(r#""order":"strict""#, r#""order":"later""#),
            "/transfer/pieces/order",
            "`later` is not an order of pieces: write \"any\", \"strict\" or \"arrival\"",
        ),
        (
            but(r#""order":"strict""#, r#""order":"arrival""#),
            "/transfer/pieces/order",
            "a piece in `arrival` order stands after the ones before it: its `piece` states no \
             `index` and no `offset`",
        ),
        (
            but(r#""size":"first","order":"strict""#, r#""size":0"#),
            "/transfer/pieces/size",
            "`size` is \"first\" or 1 to 67108864 bytes, this one is 0",
        ),
        (
            but(r#""width":40}"#, r#""width":65}"#),
            "/transfer/id",
            "bits 0 to 65 are not a run of an id's 64 bits",
        ),
        (
            but(r#""accepted":20,"#, ""),
            "/transfer",
            "an offer is answered, so `results` names the value of `accepted`, the answer that takes it",
        ),
        (
            but(r#""busy":30"#, r#""busy":20"#),
            "/transfer/results/busy",
            "the value 20 is already `accepted`",
        ),
        (
            but(r#""target":{"keys":"keys-a"},"#, ""),
            "/transfer",
            "a message states a `target`, so `target` names the table of keys it is read by",
        ),
        (
            but(r#""total_max":65536"#, r#""total_max":67108865"#),
            "/transfer/total_max",
            "`total_max` is 1 to 67108864 bytes, this one is 67108865",
        ),
    ];
    for (text, path, reason) in cases {
        assert_eq!(refused(&text), (path.to_string(), reason.to_string()));
    }

    let bits = FULL.replace(r#""when":{"kind":8}"#, r#""when":{"cut":1,"kind":8}"#);
    assert_eq!(
        refused(&bits),
        (
            format!("{offer}/roles/piece_bytes"),
            "the field `cut` is already in use in this class: a field has one use".to_string()
        )
    );
}

/// A protocol in which nothing says when the message is whole, or with nothing to join.
#[test]
fn a_protocol_that_could_not_end_or_join_is_refused() {
    let with = |classes: &str| {
        format!(
            r#"{{"name":"t","transfer":{{"layouts":{{"p":{{"record":[{{"name":"op","bytes":1}},
                {{"name":"at","bytes":2}}]}}}},
                "channels":{{"all":{{"layout":"p","classes":{classes}}}}},"total_max":16}}}}"#
        )
    };
    assert_eq!(
        refused(&with(r#"{"piece":{"roles":{"offset":"at"}}}"#)).1,
        "no message states the `total` and no `piece` the `last`: nothing would say when the \
         message is whole"
    );
    assert_eq!(
        refused(&with(r#"{"end":{}}"#)).1,
        "no channel carries a `piece`: there is nothing to join"
    );
    assert!(
        TransferProtocol::parse(&with(r#"{"piece":{"roles":{"offset":"at","last":"op"}}}"#))
            .is_ok()
    );
    assert_eq!(
        refused(&with(
            r#"{"piece":{"when":{"op":256},"roles":{"offset":"at"}}}"#
        )),
        (
            "/transfer/channels/all/classes/piece/when/op".to_string(),
            "`op` holds at most 255, never 256".to_string()
        )
    );
}

/// The version of a protocol and the key of a message: roles of every class, a version stated
/// where a message holds one, and a size of message that is the most there is when left out.
#[test]
fn a_protocol_states_its_version_and_keys() {
    let with = |classes: &str, rest: &str| {
        format!(
            r#"{{"name":"v","transfer":{{"layouts":{{"p":{{"record":[{{"name":"op","bytes":1}},
                {{"name":"ver","bytes":1}},{{"name":"key","bytes":2}},{{"name":"at","bytes":2}},
                {{"name":"n","bytes":2}}]}}}},
                "channels":{{"all":{{"layout":"p","classes":{classes}}}}}{rest}}}}}"#
        )
    };
    let both = r#"{"piece":{"when":{"op":1},"roles":{"version":"ver","key":"key","offset":"at",
        "total":"n"}},"end":{"when":{"op":2},"roles":{"version":"ver","key":"key"}}}"#;
    let one = r#"{"piece":{"when":{"op":1},"roles":{"version":"ver","key":"key","offset":"at",
        "total":"n"}},"end":{"when":{"op":2},"roles":{"version":"ver"}}}"#;

    let stated = protocol(&with(
        both,
        r#","version":3,"reasons":{"version":4,"gone":5}"#,
    ));
    assert_eq!((stated.version(), stated.total_max()), (Some(3), 67108864));
    let plan = stated.plan();
    assert_eq!(plan.version, Some(3));
    assert_eq!(plan.reason(AbortReason::Gone), Some(5));
    assert!(plan.tells_apart(Role::Key) && plan.tells_apart(Role::Version));
    assert!(!plan.tells_apart(Role::Target) && !plan.tells_apart(Role::Id));
    let partly = protocol(&with(one, r#","version":3"#));
    assert!(!partly.plan().tells_apart(Role::Key), "an end says no key");

    let cases = [
        (
            with(both, ""),
            "/transfer",
            "a message states a `version`, so `version` is the number this protocol's messages \
             hold there",
        ),
        (
            with(
                r#"{"piece":{"roles":{"offset":"at","total":"n"}}}"#,
                r#","version":1"#,
            ),
            "/transfer/version",
            "no message of this protocol states a `version`",
        ),
        (
            with(both, r#","version":256"#),
            "/transfer/version",
            "a message holds a `version` of at most 255, never 256",
        ),
    ];
    for (text, path, reason) in cases {
        assert_eq!(refused(&text), (path.to_string(), reason.to_string()));
    }
}

/// Pieces in arrival order say no place: each stands right after the bytes that came before it,
/// and a protocol that would place them otherwise as well is refused.
#[test]
fn pieces_in_arrival_order_say_no_place() {
    let with = |roles: &str, pieces: &str| {
        format!(
            r#"{{"name":"a","transfer":{{"layouts":{{"p":{{"record":[{{"name":"id","bytes":1}},
                {{"name":"at","bytes":2}},{{"name":"n","bytes":2}}]}}}},
                "channels":{{"all":{{"layout":"p","classes":{{"piece":{{"roles":{roles}}}}}}}}},
                "pieces":{pieces},"total_max":64}}}}"#
        )
    };
    let arriving = protocol(&with(
        r#"{"id":"id","total":"n"}"#,
        r#"{"order":"arrival"}"#,
    ));
    assert_eq!(arriving.order(), PieceOrder::Arrival);
    assert_eq!(arriving.piece_size(), None);
    assert_eq!(arriving.plan().order, PieceOrder::Arrival);
    assert_eq!(PieceOrder::Arrival.word(), "arrival");

    let cases = [
        (
            with(
                r#"{"id":"id","total":"n"}"#,
                r#"{"order":"arrival","size":4}"#,
            ),
            "/transfer/pieces/size",
            "`size` scales the `index` of a piece, and this protocol's stand in the order they \
             arrive",
        ),
        (
            with(
                r#"{"id":"id","offset":"at","total":"n"}"#,
                r#"{"order":"arrival"}"#,
            ),
            "/transfer/pieces/order",
            "a piece in `arrival` order stands after the ones before it: its `piece` states no \
             `index` and no `offset`",
        ),
        (
            with(r#"{"id":"id","total":"n"}"#, r#"{"order":"any"}"#),
            "/transfer/channels",
            "`piece` states either its `index` or its `offset`: that is what places it",
        ),
    ];
    for (text, path, reason) in cases {
        assert_eq!(refused(&text), (path.to_string(), reason.to_string()));
    }

    // Where a piece stands is what arrived before it, and it may not pass the message's end.
    let piece = |length: usize| {
        let mut bytes = written(&arriving, Class::Piece, &[(Role::Id, 1), (Role::Total, 15)]);
        bytes.resize(bytes.len() + length, 7);
        bytes
    };
    let after = |next: Option<u64>, total: Option<u64>| Cut {
        piece_size: None,
        total_max: 64,
        total,
        first: None,
        next,
    };
    for (cut, length, wanted) in [
        (after(Some(0), None), 5, Ok(0)),
        (after(Some(12), None), 5, Ok(12)),
        (after(Some(10), Some(15)), 5, Ok(10)),
        (after(Some(12), Some(15)), 5, Err(NoPlace::PastTotal)),
        (after(Some(62), None), 5, Err(NoPlace::TotalPastMax)),
        (after(None, None), 5, Err(NoPlace::FirstPieceMissing)),
    ] {
        let bytes = piece(length);
        let read_back = message(&arriving, "all", &bytes).expect("a piece");
        assert_eq!(
            cut.place(&read_back),
            wanted,
            "{:?} {:?}",
            cut.next,
            cut.total
        );
    }
}
