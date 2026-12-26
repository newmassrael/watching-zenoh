// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the analyzer reads of three whole sessions a genuine zenohd held, from recorded wires.
//!
//! `captures/upstream/zenoh-1-10-2-session-publishing.pcap`, `…-subscribing.pcap` and
//! `…-routed.pcap` each hold one session, wz dialling and zenohd accepting: a wz that publishes
//! what nobody subscribed to, a wz that subscribes, and a wz that subscribes to what a second wz
//! publishes to the router, whose bytes the wire does not hold. The bytes above TCP are the two
//! programs' own; Ethernet, IPv4 and TCP are the recorder's, which reads a relay's sockets
//! (`crates/wz-integration-tests/examples/record_zenohd_sessions.rs`).
//!
//! Which messages a session holds after some wait is the host's clock's to say, a KeepAlive
//! first of all, so nothing here runs a router or waits: each wire ends at the router's first
//! KeepAlive. Upstream writes that once a whole interval went by with nothing to say
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @ `keep_alive_tracker.reset();`), so a
//! wire holds all the router had to say.

use std::collections::BTreeSet;
use std::path::PathBuf;

use wz_capture::interest::InterestKind;
use wz_capture::{Dissection, FlowDissection};
use wz_codecs::push::PushOwnedVariant;
use wz_codegen_build::data;
use wz_integration_tests::wire_tap::{
    recorded_wire, sweep_single_byte_damage, Side, RECORDED_DIALER_PORT, RECORDED_LISTENER_PORT,
};
use wz_session_core::dissect::dissect_batch;
use wz_session_core::inbound::InboundFrame;
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_core::passive::Direction;
use wz_session_core::put_payload::{layout, PutPayload};

fn publishing() -> PathBuf {
    data("captures/upstream/zenoh-1-10-2-session-publishing.pcap")
}

fn subscribing() -> PathBuf {
    data("captures/upstream/zenoh-1-10-2-session-subscribing.pcap")
}

fn routed() -> PathBuf {
    data("captures/upstream/zenoh-1-10-2-session-routed.pcap")
}

/// The half the router wrote. A flow's `Direction::A` is its lesser endpoint's, the addresses
/// are one, and the listener's port is the lesser.
const ROUTER: Direction = Direction::A;
/// The half wz wrote.
const WZ: Direction = Direction::B;
const _: () = assert!(RECORDED_LISTENER_PORT < RECORDED_DIALER_PORT);

/// One recorded session.
struct Session {
    file: Vec<u8>,
    dissection: Dissection,
}

impl Session {
    fn read(capture: PathBuf) -> Self {
        let file = std::fs::read(capture).expect("the capture is read");
        let dissection = Dissection::from_pcap(&file).expect("the capture dissects");
        assert_eq!(dissection.flows().len(), 1, "one connection is one flow");
        Session { file, dissection }
    }

    fn flow(&self) -> &FlowDissection {
        &self.dissection.flows()[0]
    }

    /// The transport messages `half` wrote, in order. One the reader refuses fails here.
    #[track_caller]
    fn messages(&self, half: Direction) -> Vec<&'static str> {
        self.flow()
            .frames()
            .iter()
            .filter(|frame| frame.direction == half)
            .map(|frame| match &frame.frame {
                Ok(message) => message.kind_name(),
                Err(e) => panic!("the message at {} is refused: {e:?}", frame.stream_offset),
            })
            .collect()
    }

    /// The records in the Frames `half` wrote, in order: each batch read twice, by the codec
    /// decoder and by the dissector's walk, which are separate tables, held to one count.
    #[track_caller]
    fn records(&self, half: Direction) -> Vec<(String, NetworkMessage)> {
        let mut records = Vec::new();
        for frame in self.flow().frames().iter() {
            let Ok(InboundFrame::Frame { payload, .. }) = &frame.frame else {
                continue;
            };
            if frame.direction != half {
                continue;
            }
            let decoded = parse_frame_payload(payload).expect("the codec decodes the batch");
            let walked = dissect_batch(payload, 0);
            assert_eq!(walked.halt, None, "the dissector walks the batch whole");
            assert_eq!(
                walked.records.len(),
                decoded.len(),
                "the two readings agree"
            );
            records.extend(
                walked
                    .records
                    .iter()
                    .map(|r| r.name.to_string())
                    .zip(decoded),
            );
        }
        records
    }

    #[track_caller]
    fn record_names(&self, half: Direction) -> Vec<String> {
        self.records(half)
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    /// Every message name either half put on the wire.
    fn names(&self) -> BTreeSet<String> {
        [ROUTER, WZ]
            .into_iter()
            .flat_map(|half| {
                let messages = self.messages(half).into_iter().map(String::from);
                messages.chain(self.record_names(half)).collect::<Vec<_>>()
            })
            .collect()
    }
}

/// The payload of the Put a Push carries.
#[track_caller]
fn put_payload(record: &NetworkMessage) -> Vec<u8> {
    let NetworkMessage::Push(push) = record else {
        panic!("the record is no Push");
    };
    let PushOwnedVariant::CodecZenohMsgPut(put) = &push.body else {
        panic!("the Push holds no Put");
    };
    match layout(put) {
        PutPayload::Inline(bytes) => bytes.to_vec(),
        PutPayload::Sliced(slices) => slices
            .iter()
            .flat_map(|slice| slice.bytes.as_slice().iter().copied())
            .collect(),
    }
}

/// A router with nothing to route: it accepts, and is silent until its KeepAlive. The routed
/// session below reads a Push as proof of routing, which this one's silence is the control of.
#[test]
fn a_router_with_nothing_to_route_says_no_more_than_its_handshake() {
    let session = Session::read(publishing());
    assert_eq!(session.messages(ROUTER), ["Init", "Open", "KeepAlive"]);
    assert_eq!(session.record_names(ROUTER), [""; 0]);
    assert_eq!(session.messages(WZ), ["Init", "Open", "Frame", "Frame"]);
    assert_eq!(session.record_names(WZ), ["Push"; 3]);
}

/// A byte of the router's half damaged is refused somewhere: the reader takes the whole wire
/// above because the wire is sound, not because it takes anything.
#[test]
fn damage_to_what_the_router_wrote_is_refused() {
    let wire = recorded_wire(&Session::read(publishing()).file);
    let sweep = sweep_single_byte_damage(
        &wire,
        Side::FromListener,
        RECORDED_DIALER_PORT,
        RECORDED_LISTENER_PORT,
    );
    assert!(
        sweep.yielded_err > 0,
        "no damaged byte is refused: {sweep:?}"
    );
    assert!(sweep.is_exhaustive(), "a byte is in no bucket: {sweep:?}");
    // The envelope is written over the damaged bytes, so no capture is refused for it.
    assert_eq!(sweep.pcap_rejected, 0);
}

/// The subscription is read whole: the key wz declared in two parts, and nothing else asked,
/// withdrawn or answered by either side.
#[test]
fn a_subscription_is_the_one_interest_of_its_session() {
    let session = Session::read(subscribing());
    assert_eq!(session.messages(ROUTER), ["Init", "Open", "KeepAlive"]);
    assert_eq!(session.record_names(WZ), ["Declare", "Declare"]);

    let census = wz_capture::interest::interests(&session.dissection);
    let [subscription] = census.interests() else {
        panic!("one declaration: {:?}", census.interests());
    };
    assert_eq!(subscription.kind, InterestKind::Subscriber);
    assert_eq!(subscription.declarer, WZ);
    assert_eq!(subscription.keyexpr.as_deref(), Some("demo/**"));
    assert_eq!(subscription.flow, session.flow().flow);
    assert!(subscription.is_open());
    assert_eq!(census.requests(), []);
    assert_eq!(census.orphan_withdrawals(), 0);
    assert_eq!(census.orphan_answers(), 0);
}

/// What the router routed is the sample the other wz published: its payload whole, under the
/// key the router spelled through the prefix the subscriber declared.
#[test]
fn a_routed_sample_is_read_as_it_was_published() {
    let session = Session::read(routed());
    assert_eq!(
        session.messages(ROUTER),
        ["Init", "Open", "Frame", "Frame", "KeepAlive"]
    );
    let records = session.records(ROUTER);
    let names: Vec<&str> = records.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Push"; 3]);
    for (_, record) in &records {
        assert_eq!(put_payload(record), b"routed-by-a-real-zenohd");
    }
    let table = wz_capture::agg::aggregate(&session.dissection);
    let keys: Vec<(&str, usize)> = table
        .rows()
        .iter()
        .map(|row| (row.keyexpr.as_str(), row.totals().messages()))
        .collect();
    assert_eq!(keys, [("demo/routed", 3)]);
    assert_eq!(table.unresolved_records(), 0);
}

/// The declared message names no session here holds, and why.
const IN_NO_SESSION: [(&str, &str); 8] = [
    ("Close", "a capture ends before its session does"),
    ("Fragment", "no message here is larger than a batch"),
    ("Interest", "a subscriber declares and asks nothing"),
    (
        "Join",
        "a multicast announcement, and these are TCP sessions",
    ),
    ("Oam", "neither side has one to send"),
    ("Request", "no session here queries"),
    ("Response", "no session here queries"),
    ("ResponseFinal", "no session here queries"),
];

/// Every name read off the three wires is one the `fields.message` family declares, and the
/// names the family declares beyond them are the ones `IN_NO_SESSION` gives a reason for.
#[test]
fn the_sessions_and_the_reasons_cover_the_declared_message_names() {
    let mut names = BTreeSet::new();
    for capture in [publishing(), subscribing(), routed()] {
        names.extend(Session::read(capture).names());
    }
    for (name, why) in IN_NO_SESSION {
        assert!(names.insert(name.to_string()), "{name} is read, not: {why}");
    }
    let declared: BTreeSet<String> = wz_capture::doc_revision::MESSAGE_R5
        .iter()
        .map(|name| name.to_string())
        .collect();
    assert_eq!(names, declared);
}
