// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Model tests of the message catalog reader on SYNTHETIC catalogs: what it reads, the sender,
//! receiver and supervision rows it makes against those made by hand from the same values, the
//! generator's tables of the same file against the reader's resolved form, the schema the
//! generator interprets against the reader's members and refusal words, and the corpus of refused
//! catalogs both judges run.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use wz_session_core::json5::{self, Json5Value};

use crate::e2e_frame::Values;
use crate::e2e_profile::{key_names, Profile};
use crate::e2e_receiver::{Keying, Receiver, Status, Verdict};
use crate::e2e_stream_sender::{SenderOptions, StreamSender};
use crate::message_catalog::{Catalog, HandleError, RefusalKind, Shape, StreamRow};
use crate::message_catalog_table::{
    DocumentRow, KeyFieldRow, KeyValue as KeyValueRow, Limits, MessageRow, NodeRow, ProtectionRow,
    SenderRow, SupervisionRow, Table,
};
use crate::segment_profile::SegmentProfile;

const SYNTHETIC: &str = include_str!("../catalog/synthetic.json5");
const CORPUS: &str = include_str!("../catalog/refusals.json5");
const SCHEMA: &str = include_str!("../../../deploy/message-catalog.schema.json");

// The generator's tables of `SYNTHETIC`, with the test it writes beside them.
include!("../catalog/synthetic_tables.rs");

use catalog_tables::{CATALOG, LIMITS};

const NORTH: usize = 0;
const SOUTH: usize = 1;
const POSE: usize = 0;
const MAP: usize = 1;

fn synthetic() -> Catalog {
    match Catalog::parse(SYNTHETIC, LIMITS) {
        Ok(catalog) => catalog,
        Err(refusal) => panic!("the synthetic catalog is refused: {refusal}"),
    }
}

/// The values a program would hand the e2e doors for the pose message by hand, for the node at
/// `address`.
fn hand_values(address: u64) -> Values {
    Values::parse(&format!(
        r#"{{"ident": {{"group": 21, "msg": 300}}, "cell": {{"kind": 6}}, "@address": {address}}}"#
    ))
    .expect("valid values")
}

fn hand_profile(catalog: &Catalog) -> Profile {
    Profile::parse(&catalog.e2e_profiles()[0].text()).expect("valid profile")
}

/// The catalog reads its profiles from the trees it holds: each gives the profile, or the
/// refusal, its text gives the reader of text.
#[test]
fn a_profile_is_read_from_its_tree_as_from_its_text() {
    let catalog = synthetic();
    assert!(!catalog.e2e_profiles().is_empty());
    assert!(!catalog.segment_profiles().is_empty());
    for document in catalog.e2e_profiles() {
        let from_tree = Profile::from_tree(&document.tree).map(|p| format!("{p:?}"));
        let from_text = Profile::parse(&document.text()).map(|p| format!("{p:?}"));
        assert!(from_tree.is_ok(), "{}: {from_tree:?}", document.name);
        assert_eq!(from_tree, from_text, "{}", document.name);
    }
    for document in catalog.segment_profiles() {
        let from_tree = SegmentProfile::from_tree(&document.tree).map(|p| format!("{p:?}"));
        let from_text = SegmentProfile::parse(&document.text()).map(|p| format!("{p:?}"));
        assert!(from_tree.is_ok(), "{}: {from_tree:?}", document.name);
        assert_eq!(from_tree, from_text, "{}", document.name);
    }
    let refused = json5::parse(r#"{"name": "p", "fields": [], "crc": 1}"#).expect("JSON5");
    let from_tree = Profile::from_tree(&refused).map(|p| format!("{p:?}"));
    let from_text = Profile::parse(&refused.to_json5_text()).map(|p| format!("{p:?}"));
    assert!(from_tree.is_err(), "{from_tree:?}");
    assert_eq!(from_tree, from_text);
    let from_tree = SegmentProfile::from_tree(&refused).map(|p| format!("{p:?}"));
    let from_text = SegmentProfile::parse(&refused.to_json5_text()).map(|p| format!("{p:?}"));
    assert!(from_tree.is_err(), "{from_tree:?}");
    assert_eq!(from_tree, from_text);
}

#[test]
fn the_synthetic_catalog_is_read_as_written() {
    let catalog = synthetic();
    let names: Vec<&str> = catalog.nodes().iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["north", "south"]);
    assert_eq!(catalog.nodes()[NORTH].address, Some(0x0007_A100));
    assert_eq!(catalog.nodes()[SOUTH].address, Some(0x0007_B200));
    assert_eq!(catalog.e2e_profiles().len(), 1);
    assert_eq!(catalog.segment_profiles().len(), 1);
    assert_eq!(catalog.supervision_start_delay_ms(), 750);
    assert_eq!(catalog.find_key_expr("demo/catalog/pose"), Some(POSE));
    assert_eq!(catalog.find_id(402), Some(MAP));
    assert_eq!(catalog.find_id(403), None);
    assert_eq!(catalog.node_index("south"), Some(SOUTH));

    let pose = &catalog.messages()[POSE];
    assert_eq!(pose.id, 401);
    assert_eq!(pose.publishers, [NORTH]);
    assert_eq!(pose.subscribers, [SOUTH]);
    assert_eq!(pose.period_ms, Some(40));
    assert_eq!(pose.protection.as_ref().map(|p| p.profile), Some(0));
    assert_eq!(
        pose.supervision.map(|s| (s.factor, s.awaited)),
        Some((4, true))
    );
    assert_eq!(pose.replay_depth, None);
    assert_eq!(pose.segment_profile, None);

    let map = &catalog.messages()[MAP];
    assert_eq!(map.key_expr, "demo/catalog/map");
    assert_eq!(
        map.period_ms, None,
        "a message with no period is an event message"
    );
    assert!(map.protection.is_none());
    assert_eq!(map.replay_depth, Some(6));
    assert_eq!(map.segment_profile, Some(0));
    assert!(catalog.segment_profile(0).is_ok());
}

#[test]
fn the_generated_tables_are_the_readers_resolved_form() {
    let from_table = match Catalog::from_table(&CATALOG, LIMITS) {
        Ok(catalog) => catalog,
        Err(refusal) => panic!("the generated tables are refused: {refusal}"),
    };
    assert_eq!(from_table, synthetic());
}

#[test]
fn a_sender_from_the_catalog_builds_the_frames_one_made_by_hand_builds() {
    let catalog = synthetic();
    let address = catalog.nodes()[NORTH].address.expect("stated");
    let mut by_hand = StreamSender::new(
        hand_profile(&catalog),
        hand_values(address),
        SenderOptions::default(),
    )
    .expect("made by hand");
    let mut from_catalog = catalog
        .sender(POSE, NORTH, SenderOptions::default())
        .expect("made from the catalog");
    let payloads: [&[u8]; 4] = [b"\x01\x02\x03", b"", b"\x01\x02\x03", b"\x7f"];
    for payload in payloads {
        let a = by_hand.protect(0, payload).expect("protects");
        let b = from_catalog.protect(0, payload).expect("protects");
        assert_eq!(a.bytes, b.bytes);
        assert_eq!(a.counter, b.counter);
    }
}

#[test]
fn a_receiver_from_the_catalog_judges_as_one_made_by_hand() {
    let catalog = synthetic();
    let mut sender = catalog
        .sender(POSE, NORTH, SenderOptions::default())
        .expect("made from the catalog");
    let frames: Vec<Vec<u8>> = (0u8..3)
        .map(|n| sender.protect(0, &[n, n]).expect("protects").bytes)
        .collect();
    let south = catalog.nodes()[SOUTH].address.expect("stated");
    let mut by_hand = Receiver::new(
        hand_profile(&catalog),
        &hand_values(south),
        Keying::Indexed { streams: 1 },
        None,
        LIMITS.sender_slots,
    )
    .expect("made by hand");
    let mut from_catalog = catalog
        .receiver(POSE, SOUTH, LIMITS.sender_slots)
        .expect("made from the catalog");
    let mut damaged = frames[2].clone();
    let last = damaged.len() - 1;
    damaged[last] ^= 0x40;
    let sequence: [(&[u8], u64); 5] = [
        (frames[0].as_slice(), 0),
        (frames[1].as_slice(), 40),
        (frames[1].as_slice(), 80),
        (damaged.as_slice(), 120),
        (frames[2].as_slice(), 160),
    ];
    let mut statuses = Vec::new();
    for (frame, now) in sequence {
        let a: Verdict = by_hand.receive(0, frame, now).expect("judged");
        let b: Verdict = from_catalog.receive(0, frame, now).expect("judged");
        assert_eq!(a, b);
        statuses.push(b.status);
    }
    assert_eq!(
        statuses,
        [
            Status::First,
            Status::Ok,
            Status::Repeated,
            Status::Integrity,
            Status::Ok
        ]
    );
}

#[test]
fn the_supervision_rows_are_the_period_the_factor_and_the_publisher() {
    let catalog = synthetic();
    let rows = catalog.supervision_rows(POSE, SOUTH).expect("supervised");
    assert_eq!(
        rows,
        [StreamRow {
            period_ms: 40,
            factor: 4,
            sender: NORTH as u32,
            awaited: true,
        }]
    );
}

#[test]
fn a_handle_the_entry_does_not_give_is_refused_by_name() {
    let catalog = synthetic();
    let options = SenderOptions::default();
    let slots = LIMITS.sender_slots;
    assert_eq!(
        catalog.sender(POSE, SOUTH, options).unwrap_err(),
        HandleError::NotPublisher
    );
    assert_eq!(
        catalog.receiver(POSE, NORTH, slots).unwrap_err(),
        HandleError::NotSubscriber
    );
    assert_eq!(
        catalog.sender(MAP, SOUTH, options).unwrap_err(),
        HandleError::Unprotected
    );
    assert_eq!(
        catalog.receiver(MAP, NORTH, slots).unwrap_err(),
        HandleError::Unprotected
    );
    assert_eq!(
        catalog.supervision_rows(MAP, NORTH).unwrap_err(),
        HandleError::NotSupervised
    );
    assert_eq!(
        catalog.supervision_rows(POSE, NORTH).unwrap_err(),
        HandleError::NotSubscriber
    );
    assert_eq!(
        catalog.sender(9, NORTH, options).unwrap_err(),
        HandleError::NoSuchMessage
    );
    assert_eq!(
        catalog.sender(POSE, 9, options).unwrap_err(),
        HandleError::NoSuchNode
    );
}

/// A message's profile read once makes both of its ends, which share that reading rather than
/// read the profile again, and the ends refuse what `sender` and `receiver` refuse. Turned red
/// by an end made under a profile read again (`Catalog::protected` ignoring the one given).
#[test]
fn a_profile_read_once_makes_both_ends_of_a_message() {
    let catalog = synthetic();
    let options = SenderOptions::default();
    let slots = LIMITS.sender_slots;
    let profile = catalog.protection_profile(POSE).expect("POSE is protected");
    let sender = catalog
        .sender_under(&profile, POSE, NORTH, options)
        .expect("NORTH publishes POSE");
    let receiver = catalog
        .receiver_under(&profile, POSE, SOUTH, slots)
        .expect("SOUTH subscribes to POSE");
    assert!(core::ptr::eq(sender.profile(), &*profile));
    assert!(core::ptr::eq(receiver.profile(), &*profile));
    assert_eq!(wz_session_core::kept::Shared::holders(&profile), 3);
    assert_eq!(
        catalog.protection_profile(MAP).unwrap_err(),
        HandleError::Unprotected
    );
    assert_eq!(
        catalog.protection_profile(9).unwrap_err(),
        HandleError::NoSuchMessage
    );
    assert_eq!(
        catalog
            .sender_under(&profile, POSE, SOUTH, options)
            .unwrap_err(),
        HandleError::NotPublisher
    );
    assert_eq!(
        catalog
            .receiver_under(&profile, POSE, NORTH, slots)
            .unwrap_err(),
        HandleError::NotSubscriber
    );
}

/// Two publishers whose sender identities the profile derives from their addresses, bound to a
/// receiver's slots by the catalog, and a third node that receives and supervises.
const SENDERS: &str = r#"{
  nodes: [{name: 'east', address: '0x300'}, {name: 'west', address: '0x600'}, {name: 'hub'}],
  e2e_profiles: {
    q: {name: 'q',
        fields: [{name: 'crc', bytes: 1}, {name: 'counter', bytes: 1}, {name: 'length', bytes: 1},
                 {name: 'cell', bytes: 2,
                  split: [{name: 'kind', lsb: 12, width: 4},
                          {name: 'sender', lsb: 0, width: 12,
                           derive: {from: 'address', mask: '0xF00', xor: '0x9'}}]}],
        crc: {field: 'crc', width: 8, poly: '0x2F', init: '0xFF', refin: false, refout: false,
              xorout: '0x00', cover: ['counter', 'length', 'cell', '@payload']},
        length: {field: 'length', counts: 'frame'},
        counter: {field: 'counter', max_gap: 2, timeout_ms: 100},
        cell: {field: 'cell', kind: 'kind', sender: 'sender'}},
  },
  messages: [{key_expr: 'demo/two', id: 7, publishers: ['east', 'west'], subscribers: ['hub'],
              period_ms: 25, protection: {profile: 'q', values: {cell: {kind: 3}}},
              senders: [{node: 'east', id: '0x309'}, {node: 'west', id: '0x609'}],
              supervision: {factor: 2, awaited: false}}],
}"#;

#[test]
fn listed_senders_bind_the_receivers_slots_and_give_a_row_each() {
    let catalog = Catalog::parse(SENDERS, LIMITS).expect("accepted");
    let (east, west, hub) = (0, 1, 2);
    let mut from_catalog = catalog.receiver(0, hub, LIMITS.sender_slots).expect("made");
    let mut by_hand = Receiver::new(
        Profile::parse(&catalog.e2e_profiles()[0].text()).expect("valid"),
        &Values::parse(r#"{"cell": {"kind": 3}}"#).expect("valid"),
        Keying::Senders {
            slots: 2,
            bound: Some(vec![0x309, 0x609]),
        },
        None,
        LIMITS.sender_slots,
    )
    .expect("made by hand");
    let mut from_east = catalog
        .sender(0, east, SenderOptions::default())
        .expect("made");
    let mut from_west = catalog
        .sender(0, west, SenderOptions::default())
        .expect("made");
    let frames = [
        from_west.protect(0, b"w").expect("protects").bytes,
        from_east.protect(0, b"e").expect("protects").bytes,
        from_west.protect(0, b"w").expect("protects").bytes,
    ];
    let mut streams = Vec::new();
    for (n, frame) in frames.iter().enumerate() {
        let a = by_hand.receive(0, frame, n as u64).expect("judged");
        let b = from_catalog.receive(0, frame, n as u64).expect("judged");
        assert_eq!(a, b);
        streams.push(b.stream);
    }
    assert_eq!(
        streams,
        [Some(1), Some(0), Some(1)],
        "each sender in its bound slot"
    );

    let row = |sender: u32| StreamRow {
        period_ms: 25,
        factor: 2,
        sender,
        awaited: false,
    };
    assert_eq!(
        catalog.supervision_rows(0, hub).expect("supervised"),
        [row(east as u32), row(west as u32)],
        "one row per sender, in slot order, each with the sender's node"
    );
}

/// One message sent on an event and one sent every 10 ms, under two profiles that differ only in
/// their silence limit: the event message's states none (`timeout_ms: 0`).
const EVENT_AND_PERIODIC: &str = r#"{
  nodes: [{name: 'src'}, {name: 'dst'}],
  e2e_profiles: {
    ev: {name: 'ev',
         fields: [{name: 'crc', bytes: 1}, {name: 'counter', bytes: 1},
                  {name: 'length', bytes: 1}],
         crc: {field: 'crc', width: 8, poly: '0x2F', init: '0xFF', refin: false, refout: false,
               xorout: '0x00', cover: ['counter', 'length', '@payload']},
         length: {field: 'length', counts: 'frame'},
         counter: {field: 'counter', max_gap: 2, timeout_ms: 0}},
    pe: {name: 'pe',
         fields: [{name: 'crc', bytes: 1}, {name: 'counter', bytes: 1},
                  {name: 'length', bytes: 1}],
         crc: {field: 'crc', width: 8, poly: '0x2F', init: '0xFF', refin: false, refout: false,
               xorout: '0x00', cover: ['counter', 'length', '@payload']},
         length: {field: 'length', counts: 'frame'},
         counter: {field: 'counter', max_gap: 2, timeout_ms: 50}},
  },
  messages: [
    {key_expr: 'demo/event', id: 21, publishers: ['src'], subscribers: ['dst'],
     protection: {profile: 'ev', values: {}}},
    {key_expr: 'demo/periodic', id: 22, publishers: ['src'], subscribers: ['dst'],
     period_ms: 10, protection: {profile: 'pe', values: {}}},
  ],
}"#;

#[test]
fn an_event_message_never_times_out_and_a_periodic_one_still_does() {
    let catalog = Catalog::parse(EVENT_AND_PERIODIC, LIMITS).expect("accepted");
    let (src, dst) = (0, 1);
    let (event, periodic) = (0, 1);
    // A frame of `message` received, then received again `silence` ms later: the repetition is
    // not a valid reception, so its timeout is judged against the first.
    let repeated_after = |message: usize, silence: u64| -> Verdict {
        let mut sender = catalog
            .sender(message, src, SenderOptions::default())
            .expect("made");
        let mut receiver = catalog
            .receiver(message, dst, LIMITS.sender_slots)
            .expect("made");
        let frame = sender.protect(0, b"v").expect("protects").bytes;
        assert_eq!(
            receiver.receive(0, &frame, 0).expect("judged").status,
            Status::First
        );
        receiver.receive(0, &frame, silence).expect("judged")
    };
    let quiet = repeated_after(event, 60_000);
    assert_eq!(quiet.status, Status::Repeated);
    assert!(
        !quiet.timeout,
        "an event message has no limit on its silence"
    );
    assert_eq!(quiet.silence_ms, Some(60_000), "the silence is still told");
    let late = repeated_after(periodic, 60_000);
    assert_eq!(late.status, Status::Repeated);
    assert!(late.timeout, "a periodic message keeps its limit");
    assert!(
        !repeated_after(periodic, 50).timeout,
        "equal to the limit is not over it"
    );
}

#[test]
fn a_catalog_over_the_builds_message_limit_is_refused() {
    let tight = Limits {
        messages: 1,
        ..LIMITS
    };
    let refusal = Catalog::parse(SYNTHETIC, tight).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::TooManyMessages);
    assert_eq!(refusal.path, "/messages");
}

/// An instance key is read within the bounds the catalog is read against: up to `key_fields`
/// fields whose lists make up to `instances` instances. One more of either is refused by its name,
/// at the key.
#[test]
fn an_instance_key_past_the_limits_it_is_read_against_is_refused_at_the_key() {
    let catalog = |fields: &str| {
        format!(
            "{{nodes: [{{name: 'a'}}], messages: [{{key_expr: 'k/one', id: 1, \
             publishers: ['a'], subscribers: [], instance_key: [{fields}]}}]}}"
        )
    };
    let limits = Limits {
        key_fields: 2,
        instances: 6,
        ..LIMITS
    };
    let two_by_three = "{field: 'zone', values: [1, 2, 3]}, {field: 'side', values: ['l', 'r']}";
    let read = Catalog::parse(&catalog(two_by_three), limits).expect("at both limits");
    assert_eq!(read.messages()[0].instance_key.len(), 2);

    let three_fields =
        "{field: 'zone', values: [1]}, {field: 'side', values: [1]}, {field: 'lane', values: [1]}";
    let refusal = Catalog::parse(&catalog(three_fields), limits).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::TooManyKeyFields);
    assert_eq!(refusal.path, "/messages/0/instance_key");

    let one_field = Limits {
        key_fields: 1,
        ..limits
    };
    let refusal = Catalog::parse(&catalog(two_by_three), one_field).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::TooManyKeyFields);

    let five_instances = Limits {
        instances: 5,
        ..limits
    };
    let refusal = Catalog::parse(&catalog(two_by_three), five_instances).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::TooManyInstances);
    assert_eq!(refusal.path, "/messages/0/instance_key");
}

/// A table is held to the same bounds: an image cannot link an instance key its own build's
/// keyer would refuse.
#[test]
fn a_table_whose_instance_key_is_past_the_limits_is_refused() {
    const KEY: &[KeyFieldRow] = &[
        KeyFieldRow {
            field: "zone",
            values: &[KeyValueRow::Number(1), KeyValueRow::Number(2)],
        },
        KeyFieldRow {
            field: "side",
            values: &[KeyValueRow::Text("l"), KeyValueRow::Text("r")],
        },
    ];
    const MESSAGES: &[MessageRow] = &[MessageRow {
        key_expr: "demo/x",
        id: 1,
        publishers: &[0],
        subscribers: &[],
        period_ms: None,
        protection: None,
        senders: &[],
        instance_key: KEY,
        replay_depth: None,
        supervision: None,
        segment_profile: None,
    }];
    const NODES: &[NodeRow] = &[NodeRow {
        name: "only",
        address: None,
    }];
    let table = Table {
        nodes: NODES,
        e2e_profiles: &[],
        segment_profiles: &[],
        supervision_start_delay_ms: 0,
        messages: MESSAGES,
    };
    let limits = Limits {
        key_fields: 2,
        instances: 4,
        ..LIMITS
    };
    assert!(Catalog::from_table(&table, limits).is_ok());
    let refusal = Catalog::from_table(
        &table,
        Limits {
            key_fields: 1,
            ..limits
        },
    )
    .unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::TooManyKeyFields);
    let refusal = Catalog::from_table(
        &table,
        Limits {
            instances: 3,
            ..limits
        },
    )
    .unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::TooManyInstances);
    assert_eq!(refusal.path, "/messages/0/instance_key");
}

/// A runtime that lends a catalog fewer messages than the build's: a catalog of one more is
/// refused by the limit's name, and the build's bounds lend the build's value.
#[test]
fn the_messages_a_catalog_is_read_under_are_the_ones_it_is_lent() {
    assert_eq!(
        crate::message_catalog::build_limits().messages,
        wz_session_core::process_limits::ProcessRows::BUILD.message_catalog_entries
    );
    let lent = crate::message_catalog::limits_lent(crate::message_catalog::LentRows {
        messages: 1,
        ..crate::message_catalog::LentRows::of(&wz_session_core::process_limits::ProcessRows::BUILD)
    });
    assert_eq!(lent.messages, 1);
    assert_eq!(
        lent.replay_depth_max,
        crate::message_catalog::build_limits().replay_depth_max
    );
    let refusal = Catalog::parse(SYNTHETIC, lent).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::TooManyMessages);
    assert_eq!(refusal.path, "/messages");
    assert!(format!("{refusal}").contains("MESSAGE_CATALOG_ENTRIES"));
}

/// The bounds a catalog is read under are what the runtime lends, each from its own row: a
/// runtime that lends one sender slot, one key field, two instances and a replay depth of three
/// gives a catalog those bounds. Turned red by bounds that read any of them from the build.
#[test]
fn the_senders_and_instance_keys_a_catalog_is_read_under_are_the_ones_it_is_lent() {
    use crate::message_catalog::{limits_lent, LentRows};
    let lent = LentRows {
        messages: 4,
        sender_slots: 1,
        key_fields: 1,
        instances: 2,
        replay_depth: 3,
    };
    let limits = limits_lent(lent);
    assert_eq!(
        (
            limits.messages,
            limits.sender_slots,
            limits.key_fields,
            limits.instances,
            limits.replay_depth_max
        ),
        (4, 1, 1, 2, 3)
    );
    let rows = wz_session_core::process_limits::ProcessRows::BUILD;
    assert_eq!(
        LentRows::of(&rows),
        LentRows {
            messages: rows.message_catalog_entries,
            sender_slots: rows.e2e_sender_slots(),
            key_fields: rows.instance_key_fields(),
            instances: rows.instances_per_message(),
            replay_depth: rows.catalog_replay_depth_max,
        }
    );
    assert_eq!(
        crate::message_catalog::build_limits().replay_depth_max,
        wz_session_core::caps::CATALOG_REPLAY_DEPTH_MAX
    );
}

/// A message's replay depth is judged against the depth the runtime lends a catalog: a catalog
/// whose message keeps six frames is read where six are lent, and refused by the rule's name at
/// that message's depth where five are. Turned red by a reader that judges the depth against
/// anything but the lent row.
#[test]
fn a_replay_depth_past_the_one_lent_is_refused_at_its_message() {
    use crate::message_catalog::{limits_lent, LentRows};
    let lent = |replay_depth| {
        limits_lent(LentRows {
            replay_depth,
            ..LentRows::of(&wz_session_core::process_limits::ProcessRows::BUILD)
        })
    };
    let read = Catalog::parse(SYNTHETIC, lent(6)).expect("six frames are lent");
    let deep = read
        .messages()
        .iter()
        .position(|message| message.replay_depth == Some(6))
        .expect("the synthetic catalog keeps six frames of one message");
    let refusal = Catalog::parse(SYNTHETIC, lent(5)).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::ReplayDepthOutOfRange);
    assert_eq!(refusal.path, format!("/messages/{deep}/replay_depth"));
}

/// The build's own bounds are the build's limits of the same names.
#[test]
fn the_builds_limits_carry_the_instance_key_bounds() {
    let build = crate::message_catalog::build_limits();
    assert_eq!(build.key_fields, wz_session_core::caps::INSTANCE_KEY_FIELDS);
    assert_eq!(
        build.instances,
        wz_session_core::caps::INSTANCES_PER_MESSAGE
    );
}

#[test]
fn a_table_that_numbers_a_node_it_does_not_have_is_refused() {
    const NODES: &[NodeRow] = &[NodeRow {
        name: "only",
        address: None,
    }];
    const MESSAGES: &[MessageRow] = &[MessageRow {
        key_expr: "demo/x",
        id: 1,
        publishers: &[0],
        subscribers: &[3],
        period_ms: Some(10),
        protection: None,
        senders: &[],
        instance_key: &[],
        replay_depth: None,
        supervision: Some(SupervisionRow {
            factor: 2,
            awaited: true,
        }),
        segment_profile: None,
    }];
    let table = Table {
        nodes: NODES,
        e2e_profiles: &[],
        segment_profiles: &[],
        supervision_start_delay_ms: 0,
        messages: MESSAGES,
    };
    let refusal = Catalog::from_table(&table, LIMITS).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::UnknownNode);
    assert_eq!(refusal.path, "/messages/0/subscribers/0");

    const PROTECTED: &[MessageRow] = &[MessageRow {
        protection: Some(ProtectionRow {
            profile: 0,
            values: "{}",
        }),
        subscribers: &[],
        ..MESSAGES[0]
    }];
    let table = Table {
        messages: PROTECTED,
        ..table
    };
    let refusal = Catalog::from_table(&table, LIMITS).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::UnknownE2eProfile);
    assert_eq!(refusal.path, "/messages/0/protection/profile");
}

fn member<'a>(value: &'a Json5Value, key: &str) -> &'a Json5Value {
    value
        .get(key)
        .unwrap_or_else(|| panic!("the member `{key}` is there"))
}

fn keys(value: &Json5Value) -> Vec<&str> {
    match value {
        Json5Value::Object(entries) => entries.iter().map(|(k, _)| k.as_str()).collect(),
        other => panic!("expected an object, found {other:?}"),
    }
}

fn strings(value: &Json5Value) -> Vec<&str> {
    match value {
        Json5Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Json5Value::String(s) => s.as_str(),
                other => panic!("expected a string, found {other:?}"),
            })
            .collect(),
        other => panic!("expected an array, found {other:?}"),
    }
}

#[test]
fn the_schema_states_the_readers_members_and_refusals() {
    let schema = json5::parse(SCHEMA).expect("the schema is JSON");
    let defs = member(&schema, "$defs");
    for shape in Shape::ALL {
        let def = shape.name();
        let stated = member(defs, def);
        assert_eq!(
            keys(member(stated, "properties")),
            key_names(shape.members()).collect::<Vec<_>>(),
            "the members of `{def}`"
        );
        assert_eq!(
            strings(member(stated, "required")),
            key_names(shape.required()).collect::<Vec<_>>(),
            "the required members of `{def}`"
        );
    }
    let words: Vec<&str> = RefusalKind::ALL.iter().map(|k| k.word()).collect();
    assert_eq!(keys(member(&schema, "x-zext-refusals")), words);
    for word in strings(member(&schema, "x-zext-reader-only")) {
        assert!(words.contains(&word), "`{word}` is a refusal");
    }
}

fn limits_of(value: Option<&Json5Value>, base: Limits) -> Limits {
    let Some(value) = value else {
        return base;
    };
    let read = |key: &str, default: usize| match value.get(key) {
        Some(Json5Value::Number(text)) => text.parse().expect("a count"),
        _ => default,
    };
    Limits {
        messages: read("messages", base.messages),
        replay_depth_max: read("replay_depth_max", base.replay_depth_max),
        sender_slots: read("sender_slots", base.sender_slots),
        key_fields: read("key_fields", base.key_fields),
        instances: read("instances", base.instances),
    }
}

fn text_of(value: &Json5Value) -> String {
    match value {
        Json5Value::String(text) => text.clone(),
        other => panic!("expected a string, found {other:?}"),
    }
}

#[test]
fn every_refused_catalog_of_the_corpus_is_refused_by_its_name_at_its_place() {
    let corpus = json5::parse(CORPUS).expect("the corpus is JSON5");
    let base = limits_of(corpus.get("limits"), LIMITS);
    let Some(Json5Value::Array(accepted)) = corpus.get("accepted") else {
        panic!("the corpus lists accepted catalogs");
    };
    for (i, catalog) in accepted.iter().enumerate() {
        if let Err(refusal) = Catalog::parse(&catalog.to_json5_text(), base) {
            panic!("accepted catalog {i} is refused: {refusal}");
        }
    }
    let Some(Json5Value::Array(cases)) = corpus.get("cases") else {
        panic!("the corpus lists cases");
    };
    let mut failures: Vec<String> = Vec::new();
    let mut covered: Vec<&str> = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let want = text_of(member(case, "refusal"));
        let place = text_of(member(case, "at"));
        let limits = limits_of(case.get("limits"), base);
        let text = match case.get("text") {
            Some(text) => text_of(text),
            None => member(case, "catalog").to_json5_text(),
        };
        match Catalog::parse(&text, limits) {
            Ok(_) => failures.push(format!("case {i} ({want}): accepted")),
            Err(refusal) if refusal.kind.word() != want || refusal.path != place => {
                failures.push(format!(
                    "case {i}: expected {want} at `{place}`, got {refusal}"
                ));
            }
            Err(refusal) => covered.push(refusal.kind.word()),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for kind in RefusalKind::ALL {
        assert!(
            covered.contains(&kind.word()),
            "no case of the corpus is refused as {}",
            kind.word()
        );
    }
}

/// The words each refused catalog of the corpus is refused in, case by case: the refusal's name,
/// its place and its reason. Turned red by a word or a number of a reason changed.
#[test]
fn every_refused_catalog_of_the_corpus_is_refused_in_these_words() {
    let corpus = json5::parse(CORPUS).expect("the corpus is JSON5");
    let base = limits_of(corpus.get("limits"), LIMITS);
    let Some(Json5Value::Array(cases)) = corpus.get("cases") else {
        panic!("the corpus lists cases");
    };
    let said: Vec<String> = cases
        .iter()
        .map(|case| {
            let limits = limits_of(case.get("limits"), base);
            let text = match case.get("text") {
                Some(text) => text_of(text),
                None => member(case, "catalog").to_json5_text(),
            };
            match Catalog::parse(&text, limits) {
                Ok(_) => String::from("accepted"),
                Err(refusal) => format!("{refusal}"),
            }
        })
        .collect();
    assert_eq!(said, CORPUS_WORDS);
}

/// What `every_refused_catalog_of_the_corpus_is_refused_in_these_words` holds each case to, in
/// the corpus's order.
const CORPUS_WORDS: &[&str] = &[
    "syntax: not JSON5 at byte 9: expected ] closing an array",
    "syntax: not JSON5 at byte 17: expected a shallower value",
    "unknown_field at /messages/0/colour: unknown member `colour` (allowed here: key_expr, id, publishers, subscribers, period_ms, protection, senders, instance_key, replay_depth, supervision, segment_profile)",
    "unknown_field at /nodes/0/role: unknown member `role` (allowed here: name, address)",
    "duplicate_field at /messages/0/id: the member `id` is stated twice",
    "missing_field at /messages/0: the member `subscribers` is required",
    "missing_field: the member `messages` is required",
    "wrong_type at /messages/0/id: `one` is not decimal digits, nor `0x` and hex digits",
    "wrong_type at /messages/0/id: `-1` is not a plain unsigned decimal number: write hexadecimal as a string such as \"0x1f\"",
    "wrong_type at /messages/0/publishers: expected an array, found a string",
    "wrong_type at /e2e_profiles/p: expected an object, found a number",
    "value_out_of_range at /messages/0/id: 4294967296 is above 4294967295",
    "value_out_of_range at /nodes/0/address: `0x10000000000000000` does not fit in 64 bits",
    "value_out_of_range at /messages/0/supervision/factor: 0 is below 1",
    "invalid_name at /nodes/1/name: `b b` is not a name: letters, digits, `_`, `-` and `.`, 1 to 64 bytes",
    "invalid_name at /e2e_profiles/bad name: `bad name` is not a name: letters, digits, `_`, `-` and `.`, 1 to 64 bytes",
    "empty at /nodes: a catalog has at least one node",
    "empty at /messages/0/publishers: the list names no node",
    "empty at /messages/0/instance_key/0/field: the field is not named",
    "duplicate_node at /nodes/1/name: a node is already named `a`",
    "duplicate_node at /messages/0/subscribers/1: `b` is named twice",
    "unknown_node at /messages/0/subscribers/0: no node is named `c`",
    "key_expr at /messages/0/key_expr: `k/*` is a pattern: a message is put on a literal key",
    "key_expr at /messages/0/key_expr: `k//one` is not a key expression: chunk 1, byte 2: empty chunk: `//`, a leading `/` and a trailing `/` are not allowed",
    "duplicate_key_expr at /messages/1/key_expr: another message is put on `k/one`",
    "duplicate_id at /messages/1/id: another message has the id 1",
    "period_zero at /messages/0/period_ms: 0 is below 1",
    "deadline_out_of_range at /messages/0/supervision/factor: the deadline 4294967294 ms is above 2147483646 ms",
    "supervision_without_period at /messages/0/supervision: only a periodic message has a reception deadline",
    "replay_depth_out_of_range at /messages/0/replay_depth: 6 is above 5",
    "replay_depth_out_of_range at /messages/0/replay_depth: 0 is below 1",
    "too_many_messages at /messages: 2 messages, and the MESSAGE_CATALOG_ENTRIES it is read under is 1",
    "unknown_e2e_profile at /messages/0/protection/profile: no e2e profile is named `nope`",
    "unknown_segment_profile at /messages/0/segment_profile: no segment profile is named `nope`",
    "senders_without_protection at /messages/0/senders: a receiver tells senders apart by the protection header",
    "sender_not_publisher at /messages/0/senders/0/node: `b` does not publish the message",
    "duplicate_sender at /messages/0/senders/1: `b` or the identity 1 is stated twice",
    "too_many_senders at /messages/0/senders: 3 senders, and the E2E_SENDER_SLOTS it is read under is 2",
    "instance_key_with_senders at /messages/0/instance_key: a message keeps its streams by sender or by instance, not both",
    "duplicate_instance_key at /messages/0/instance_key/0/values/1: the value is listed twice",
    "duplicate_instance_key at /messages/0/instance_key/1/field: the field `zone` is named twice",
    "too_many_key_fields at /messages/0/instance_key: 3 fields, and the INSTANCE_KEY_FIELDS it is read under is 2",
    "too_many_instances at /messages/0/instance_key: the lists of values make more instances than the INSTANCES_PER_MESSAGE it is read under, 6",
    "too_many_instances at /messages/0/instance_key: the lists of values make more instances than the INSTANCES_PER_MESSAGE it is read under, 2",
    "e2e_profile_invalid at /e2e_profiles/p: the key `fields` is required",
    "segment_profile_invalid at /segment_profiles/s: the key `segments` is required",
    "values_invalid at /messages/0/protection/values: for `a`: no value for the field `cell`",
    "senders_unsupported_by_profile at /messages/0/senders: the profile's message cell names no sender part, or the part cannot hold every identity",
];

/// The words a table that names a row it has not, or holds a text that is not JSON, is refused
/// in, at their place. Turned red by a word or a number of one changed.
#[test]
fn a_table_is_refused_in_these_words() {
    const NODES: &[NodeRow] = &[NodeRow {
        name: "only",
        address: None,
    }];
    const PLAIN: MessageRow = MessageRow {
        key_expr: "demo/x",
        id: 1,
        publishers: &[0],
        subscribers: &[],
        period_ms: None,
        protection: None,
        senders: &[],
        instance_key: &[],
        replay_depth: None,
        supervision: None,
        segment_profile: None,
    };
    const PROFILES: &[DocumentRow] = &[DocumentRow {
        name: "p",
        text: "{}",
    }];
    const BROKEN: &[DocumentRow] = &[DocumentRow {
        name: "p",
        text: "{",
    }];
    const ONE: &[MessageRow] = &[PLAIN];
    const NO_SUBSCRIBER: &[MessageRow] = &[MessageRow {
        subscribers: &[3],
        ..PLAIN
    }];
    const NO_PROFILE: &[MessageRow] = &[MessageRow {
        protection: Some(ProtectionRow {
            profile: 0,
            values: "{}",
        }),
        ..PLAIN
    }];
    const BROKEN_VALUES: &[MessageRow] = &[MessageRow {
        protection: Some(ProtectionRow {
            profile: 0,
            values: "{",
        }),
        ..PLAIN
    }];
    const NO_SENDER: &[MessageRow] = &[MessageRow {
        senders: &[SenderRow { node: 5, id: 1 }],
        ..PLAIN
    }];
    const NO_SEGMENTS: &[MessageRow] = &[MessageRow {
        segment_profile: Some(2),
        ..PLAIN
    }];
    let base = Table {
        nodes: NODES,
        e2e_profiles: &[],
        segment_profiles: &[],
        supervision_start_delay_ms: 0,
        messages: ONE,
    };
    let tables = [
        Table {
            messages: NO_SUBSCRIBER,
            ..base
        },
        Table {
            messages: NO_PROFILE,
            ..base
        },
        Table {
            e2e_profiles: PROFILES,
            messages: BROKEN_VALUES,
            ..base
        },
        Table {
            messages: NO_SENDER,
            ..base
        },
        Table {
            messages: NO_SEGMENTS,
            ..base
        },
        Table {
            e2e_profiles: BROKEN,
            ..base
        },
    ];
    let said: Vec<String> = tables
        .iter()
        .map(|table| match Catalog::from_table(table, LIMITS) {
            Ok(_) => String::from("accepted"),
            Err(refusal) => format!("{refusal}"),
        })
        .collect();
    assert_eq!(said, TABLE_WORDS);
}

/// What `a_table_is_refused_in_these_words` holds each table to, in its order.
const TABLE_WORDS: &[&str] = &[
    "unknown_node at /messages/0/subscribers/0: the table has no node 3",
    "unknown_e2e_profile at /messages/0/protection/profile: the table has no e2e profile 0",
    "values_invalid at /messages/0/protection/values: not JSON at byte 1: expected } closing an object",
    "unknown_node at /messages/0/senders/0/node: the table has no node 5",
    "unknown_segment_profile at /messages/0/segment_profile: the table has no segment profile 2",
    "e2e_profile_invalid at /e2e_profiles/p: not JSON at byte 1: expected } closing an object",
];

/// The words a handle the catalog cannot make is refused in. Turned red by a word of one changed.
#[test]
fn a_handle_is_refused_in_these_words() {
    use crate::e2e_profile::DocError;

    let said: Vec<String> = [
        HandleError::NoSuchMessage,
        HandleError::NoSuchNode,
        HandleError::NotPublisher,
        HandleError::NotSubscriber,
        HandleError::Unprotected,
        HandleError::NotSupervised,
        HandleError::Document(DocError::Invalid {
            path: String::from("/cell"),
            reason: String::from("why"),
        }),
    ]
    .iter()
    .map(|error| format!("{error}"))
    .collect();
    assert_eq!(
        said,
        [
            "the catalog has no such message",
            "the catalog has no such node",
            "the node does not publish the message",
            "the node does not subscribe to the message",
            "the message is not protected",
            "the message's reception is not supervised",
            "/cell: why",
        ]
    );
}
