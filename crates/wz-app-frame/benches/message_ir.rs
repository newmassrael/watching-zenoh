// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How many instructions each path a message takes through this crate runs, counted and not
//! timed, so one run answers on a machine that is doing other work.
//!
//! # What it measures
//!
//! Each `measured_*` function is one path, run [`ROUNDS`] times over what was made before it was
//! entered: an end-to-end frame protected and judged, a message split into pieces and its pieces
//! joined, a message found in a catalog, a payload written and read by its fields, an instance
//! told and its last value kept, and a transfer endpoint's pieces sent, received and, under a
//! protocol that asks and answers, moved whole. The program prints how many messages or pieces
//! each ran.
//!
//! # How it is read
//!
//! `message_ir.sh` beside it is the runner: it counts inside those functions alone, under
//! callgrind, and divides by the counts printed.
//!
//! ```text
//! CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=crates/wz-app-frame/benches/message_ir.sh \
//!   cargo bench --manifest-path crates/Cargo.toml -p wz-app-frame --bench message_ir \
//!     --features instance-key,message-payload,proto-text,replay,transfer-endpoint \
//!     --profile capi-nostd --config crates/.cargo/capi-nostd.toml \
//!     --target x86_64-unknown-linux-gnu
//! ```
//!
//! The profile is the one the C library is built with, so the level that file gives this crate, or
//! a later `--config` gives it, is the level read. What is generic is compiled in this program at
//! that level, where the library compiles it in its ABI crate at that crate's: the writing and the
//! reading of a payload and the splitting of a message are such paths, so a reading of them at a
//! lower level is the most the level can cost.
//!
//! No measured function holds a closure: its name would hold the function's, and the runner's
//! pattern would turn the collection off inside it.

use std::hint::black_box;

use wz_app_frame::e2e_frame::{build, Values};
use wz_app_frame::e2e_profile::Profile;
use wz_app_frame::e2e_receiver::{Keying, Receiver as Judge};
use wz_app_frame::e2e_stream_sender::{Rollover as StreamRollover, SenderOptions, StreamSender};
use wz_app_frame::instance_key::{Keyer, LastValues, Limits};
use wz_app_frame::message_catalog::{build_limits, Catalog};
use wz_app_frame::message_payload::{Given, HeapStorage, Payload, Wanted};
use wz_app_frame::proto_decode::SchemaSet;
use wz_app_frame::proto_schema::ProtoFile;
use wz_app_frame::replay_pieces::{Joined, PieceJoiner};
use wz_app_frame::segment_sender::{Rollover as SegmentRollover, SegmentSender};
use wz_app_frame::transfer_endpoint::{
    Endpoint, Event, Options, Outcome, PlaceSlot, Receiver, Storage,
};
use wz_app_frame::transfer_protocol::TransferProtocol;

/// How many messages, or pieces, each path runs.
const ROUNDS: usize = 1_000;
/// The bytes of a payload, and of a message's piece.
const CHUNK_BYTES: usize = 64;
/// The pieces of a message that is split, and of one a transfer moves whole.
const PIECES: usize = 4;
const ADDRESS: u64 = 0x0A1B_2C3D;

const E2E_PROFILE: &str = r#"{
  "name": "bench",
  "fields": [
    {"name": "crc", "bytes": 8},
    {"name": "counter", "bytes": 4},
    {"name": "length", "bytes": 4},
    {"name": "cell", "bytes": 4,
     "split": [{"name": "sender", "lsb": 8, "width": 24,
                "derive": {"from": "address", "mask": "0x00FFFF00", "xor": "0x123400"}},
               {"name": "kind", "lsb": 0, "width": 4}]},
    {"name": "ident", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 64, "poly": "0x1B", "init": "0xFFFFFFFFFFFFFFFF",
          "refin": true, "refout": true, "xorout": "0xFFFFFFFFFFFFFFFF",
          "cover": ["counter", "@payload", "length", "cell", "ident"]},
  "length": {"field": "length", "counts": "frame_minus", "fields": ["crc"]},
  "counter": {"field": "counter", "max_gap": 3, "timeout_ms": 100},
  "judge": {"ident": "ident"},
  "cell": {"field": "cell", "kind": "kind", "sender": "sender"}
}"#;

const SEGMENT_PROFILE: &str = r#"{"name":"bench-split","segments":{"fields":[
  {"name":"mark","bytes":2,"equals":"0xA5C3"},
  {"name":"origin","bytes":2,"order":"little"},
  {"name":"number","bytes":4},
  {"name":"size","bytes":3,"order":"little"},
  {"name":"at","bytes":3,"order":"little"}],
  "stream":["origin"],"transfer":"number","total":"size","offset":"at","total_max":4096}}"#;

const CATALOG: &str = include_str!("../catalog/synthetic.json5");

const SCHEMA: &str = r#"
syntax = "proto3";
package bench;
message Point { sint32 x = 1; sint32 y = 2; }
message Sample { uint32 zone = 1; uint32 lane = 2; double weight = 3; string label = 4;
                 Point origin = 5; }
"#;

const INSTANCES: &str = r#"{"message": "bench.Sample",
  "fields": [{"path": "zone", "values": [5, 9, 40]}, {"path": "lane", "values": [3, 8]}]}"#;

/// Pieces that say everything themselves.
const TOLD: &str = r#"{"name":"told","transfer":{
  "layouts":{"chunk":{"record":[
    {"name":"id","bytes":2},{"name":"by","bytes":2},{"name":"at","bytes":4},
    {"name":"bytes","bytes":4}]}},
  "channels":{"pieces":{"layout":"chunk","classes":{
    "piece":{"roles":{"id":"id","sender":"by","offset":"at","total":"bytes"}}}}},
  "total_max":65536}}"#;

/// An offer, its answer, the pieces, their end and its answer.
const ASKED: &str = r#"{"name":"asked","transfer":{
  "layouts":{
    "control":{"record":[
      {"name":"op","bytes":1},{"name":"id","bytes":2},{"name":"by","bytes":2},
      {"name":"for","bytes":2},{"name":"bytes","bytes":4},{"name":"word","bytes":1}]},
    "chunk":{"record":[
      {"name":"id","bytes":2},{"name":"at","bytes":2},{"name":"end","bytes":1}]}},
  "channels":{
    "control":{"layout":"control","classes":{
      "offer":{"when":{"op":1},"roles":{"id":"id","sender":"by","receiver":"for",
        "total":"bytes"}},
      "answer":{"when":{"op":2},"roles":{"id":"id","sender":"by","receiver":"for",
        "result":"word"}},
      "end":{"when":{"op":3},"roles":{"id":"id","sender":"by","receiver":"for"}},
      "end_answer":{"when":{"op":4},"roles":{"id":"id","sender":"by","receiver":"for",
        "result":"word"}}}},
    "pieces":{"layout":"chunk","to":"node","classes":{
      "piece":{"roles":{"id":"id","index":"at","last":"end"}}}}},
  "pieces":{"size":"first","order":"strict"},
  "results":{"accepted":1,"busy":2},
  "total_max":4096}}"#;

/// The numbers of the two nodes of a transfer, and what each is put to as.
const SENDER: u64 = 1;
const RECEIVER: u64 = 2;

/// What one endpoint is handed and hands out.
type Samples = Vec<(usize, Vec<u8>)>;

fn message(len: usize) -> Vec<u8> {
    (0..len).map(|at| (at % 251) as u8).collect()
}

fn values() -> Values {
    Values::new()
        .whole("ident", 0x7E57)
        .parts("cell", &[("kind", 9)])
        .address(ADDRESS)
}

fn keep_nothing(piece: &[u8]) -> Result<(), ()> {
    black_box(piece);
    Ok(())
}

#[inline(never)]
fn measured_protect(tx: &mut StreamSender, payload: &[u8], out: &mut [u8]) {
    for _ in 0..ROUNDS {
        let written = tx.protect_into(0, black_box(payload), out);
        black_box(written.expect("protected"));
    }
}

#[inline(never)]
fn measured_judge(rx: &mut Judge, frames: &[Vec<u8>]) {
    let mut now = 0;
    for frame in frames {
        now += 1;
        black_box(rx.receive(0, black_box(frame), now).expect("judged"));
    }
}

#[inline(never)]
fn measured_split(tx: &mut SegmentSender, whole: &[u8], area: &mut [u8]) {
    for _ in 0..ROUNDS {
        let done = tx.split_into(black_box(whole), CHUNK_BYTES, area, keep_nothing);
        black_box(done.expect("split"));
    }
}

#[inline(never)]
fn measured_join(joiner: &mut PieceJoiner, pieces: &[Vec<u8>]) -> usize {
    let mut frames = 0;
    for piece in pieces {
        if let Joined::Frame(frame) = joiner.live(black_box(piece)) {
            black_box(frame);
            frames += 1;
        }
    }
    frames
}

#[inline(never)]
fn measured_find(catalog: &Catalog, key: &str, id: u32) {
    for _ in 0..ROUNDS {
        black_box(catalog.find_key_expr(black_box(key)).expect("a message"));
        black_box(catalog.find_id(black_box(id)).expect("a message"));
    }
}

#[inline(never)]
fn measured_payload_write(payload: &mut Payload<&SchemaSet, HeapStorage>, out: &mut [u8]) -> usize {
    let mut len = 0;
    for _ in 0..ROUNDS {
        payload.reset();
        for (path, value) in [
            ("zone", Given::Unsigned(9)),
            ("lane", Given::Unsigned(8)),
            ("weight", Given::Real(1.5)),
            ("label", Given::Text("east")),
            ("origin.x", Given::Signed(-3)),
            ("origin.y", Given::Signed(270)),
        ] {
            payload.set(black_box(path), value).expect("set");
        }
        len = payload.encode_into(out).expect("encoded");
    }
    len
}

#[inline(never)]
fn measured_payload_read(payload: &mut Payload<&SchemaSet, HeapStorage>, bytes: &[u8]) {
    for _ in 0..ROUNDS {
        payload.decode(black_box(bytes)).expect("decoded");
        for (path, wanted) in [
            ("zone", Wanted::Unsigned),
            ("weight", Wanted::Real),
            ("label", Wanted::Text),
            ("origin.y", Wanted::Signed),
        ] {
            black_box(payload.get(black_box(path), wanted).expect("a value"));
        }
    }
}

#[inline(never)]
fn measured_instance(keyer: &mut Keyer, last: &mut LastValues<Vec<u8>>, bytes: &[u8]) {
    for _ in 0..ROUNDS {
        let instance = keyer.index(black_box(bytes), 0).expect("an instance");
        last.record(instance, bytes).expect("kept");
    }
}

/// Every sample the endpoint has to put, taken by a session that takes each.
#[inline(never)]
fn measured_pieces_sent(sender: &mut Endpoint<'_, '_>, out: &mut [u8]) -> usize {
    let mut sent = 0;
    while let Some(put) = sender.pending(out) {
        black_box(put.bytes);
        sender.settle(Outcome::Sent, 1);
        sent += 1;
    }
    sent
}

#[inline(never)]
fn measured_pieces_received(receiver: &mut Endpoint<'_, '_>, pieces: &Samples) -> usize {
    let mut whole = 0;
    for (channel, piece) in pieces {
        let read = receiver.receive(*channel, black_box(piece), Some(u128::from(SENDER)), 1);
        read.expect("a message of the protocol");
        while let Some(event) = receiver.next_event() {
            if let Event::Received { place, .. } = event {
                black_box(receiver.whole(place));
                whole += 1;
            }
        }
    }
    whole
}

/// [`ROUNDS`] messages moved whole between the two nodes, each node put what the other owes it
/// until neither owes anything.
#[inline(never)]
fn measured_transfer<'w>(
    sender: &mut Endpoint<'_, 'w>,
    receiver: &mut Endpoint<'_, 'w>,
    whole: &'w [u8],
    out: &mut [u8],
) -> usize {
    let to = [Receiver {
        number: RECEIVER,
        node: Some(u128::from(RECEIVER)),
    }];
    let mut received = 0;
    let mut now = 0;
    for _ in 0..ROUNDS {
        // Past every wait of the message before it, so its place is free again.
        now += 60_000;
        sender.poll(now);
        receiver.poll(now);
        sender.send(whole, 5, None, &to).expect("sent");
        loop {
            let mut idle = true;
            if let Some(put) = sender.pending(out) {
                idle = false;
                let read = receiver.receive(put.channel, put.bytes, Some(u128::from(SENDER)), now);
                read.expect("a message of the protocol");
                sender.settle(Outcome::Sent, now);
            }
            while let Some(event) = receiver.next_event() {
                if let Event::Received { place, .. } = event {
                    black_box(receiver.whole(place));
                    received += 1;
                    assert!(receiver.give_back(place, now));
                }
            }
            if let Some(put) = receiver.pending(out) {
                idle = false;
                let read = sender.receive(put.channel, put.bytes, Some(u128::from(RECEIVER)), now);
                read.expect("a message of the protocol");
                receiver.settle(Outcome::Sent, now);
            }
            while let Some(event) = sender.next_event() {
                black_box(event);
            }
            if idle {
                break;
            }
        }
    }
    received
}

/// An endpoint of `protocol` known by `me`, with one message to send at once and `places` of
/// `place_bytes` to receive in, in storage the program keeps to its end.
fn endpoint(
    protocol: &'static TransferProtocol,
    me: u64,
    places: usize,
    place_bytes: usize,
) -> Endpoint<'static, 'static> {
    let options = Options {
        me,
        piece_bytes: CHUNK_BYTES,
        continues: true,
        ..Options::default()
    };
    let storage = Storage {
        messages: (0..2).map(|_| None).collect::<Vec<_>>().leak(),
        receivers: (0..2).map(|_| None).collect::<Vec<_>>().leak(),
        last_words: (0..2).map(|_| None).collect::<Vec<_>>().leak(),
        listeners: &mut [],
        places: (0..places)
            .map(|_| PlaceSlot::default())
            .collect::<Vec<_>>()
            .leak(),
        room: vec![0; places * place_bytes].leak(),
    };
    Endpoint::new(protocol.plan(), options, storage).expect("an endpoint")
}

fn protocol(text: &str) -> &'static TransferProtocol {
    Box::leak(Box::new(
        TransferProtocol::parse(text).expect("a transfer protocol"),
    ))
}

fn e2e() {
    let profile = Profile::parse(E2E_PROFILE).expect("a profile");
    let payload = message(CHUNK_BYTES);
    let options = SenderOptions {
        streams: 1,
        first_counter: 0,
        rollover: StreamRollover::Refuse,
        crc_cache: false,
    };
    let mut tx = StreamSender::new(profile.clone(), values(), options).expect("a sender");
    let mut out = vec![0; tx.frame_bytes(payload.len())];
    measured_protect(&mut tx, &payload, &mut out);
    println!("measured_protect\t{ROUNDS} frames");

    let frames: Vec<Vec<u8>> = (1..=ROUNDS as u64)
        .map(|counter| {
            let frame = build(&profile, &values().whole("counter", counter), &payload);
            frame.expect("a frame").bytes
        })
        .collect();
    let keying = Keying::Senders {
        slots: 1,
        bound: None,
    };
    let mut rx = Judge::new(profile, &values(), keying, None, 64).expect("a receiver");
    measured_judge(&mut rx, &frames);
    println!("measured_judge\t{ROUNDS} frames");
}

fn segments() {
    let stated = r#"{"origin":"0x0102"}"#;
    let make = || SegmentSender::new(SEGMENT_PROFILE, stated, 1, SegmentRollover::Refuse);
    let mut tx = make().expect("a sender");
    let whole = message(PIECES * CHUNK_BYTES);
    let mut area = vec![0; tx.piece_bytes(CHUNK_BYTES)];
    measured_split(&mut tx, &whole, &mut area);
    println!("measured_split\t{} pieces", ROUNDS * PIECES);

    let mut tx = make().expect("a sender");
    let mut pieces = Vec::with_capacity(ROUNDS * PIECES);
    for _ in 0..ROUNDS {
        tx.split(&whole, CHUNK_BYTES, |piece| {
            pieces.push(piece.to_vec());
            Ok::<(), ()>(())
        })
        .expect("split");
    }
    let mut joiner = PieceJoiner::new(SEGMENT_PROFILE).expect("a joiner");
    assert_eq!(measured_join(&mut joiner, &pieces), ROUNDS);
    println!("measured_join\t{} pieces", ROUNDS * PIECES);
}

fn catalog() {
    let catalog = Catalog::parse(CATALOG, build_limits()).expect("a catalog");
    let last = catalog.messages().last().expect("a message");
    measured_find(&catalog, &last.key_expr, last.id);
    println!("measured_find\t{ROUNDS} messages");
}

fn payloads() {
    let schema = || {
        let file = ProtoFile {
            name: "bench.proto",
            text: SCHEMA.as_bytes(),
        };
        SchemaSet::read(&[file]).expect("a schema")
    };
    let read = schema();
    let sample = read.message("bench.Sample").expect("a message");
    let mut payload = Payload::new(&read, sample);
    let mut out = vec![0; 128];
    let len = measured_payload_write(&mut payload, &mut out);
    println!("measured_payload_write\t{ROUNDS} payloads");
    let bytes = &out[..len];
    measured_payload_read(&mut payload, bytes);
    println!("measured_payload_read\t{ROUNDS} payloads");

    let limits = Limits {
        fields: 2,
        instances: 32,
    };
    let mut keyer = Keyer::with_schema(schema(), INSTANCES, limits).expect("a keyer");
    let instances = keyer.instances();
    let mut last = LastValues::new(vec![0; instances * 128], instances, 128).expect("room");
    measured_instance(&mut keyer, &mut last, bytes);
    println!("measured_instance\t{ROUNDS} payloads");
}

fn transfers() {
    let told = protocol(TOLD);
    let long: &'static [u8] = message(ROUNDS * CHUNK_BYTES).leak();
    let to = [Receiver {
        number: RECEIVER,
        node: Some(u128::from(RECEIVER)),
    }];
    let mut out = vec![0; 1400];

    let mut sender = endpoint(told, SENDER, 0, 0);
    sender.send(long, 5, None, &to).expect("sent");
    assert_eq!(measured_pieces_sent(&mut sender, &mut out), ROUNDS);
    println!("measured_pieces_sent\t{ROUNDS} pieces");

    let mut sender = endpoint(told, SENDER, 0, 0);
    sender.send(long, 5, None, &to).expect("sent");
    let mut pieces = Samples::new();
    while let Some(put) = sender.pending(&mut out) {
        pieces.push((put.channel, put.bytes.to_vec()));
        sender.settle(Outcome::Sent, 1);
    }
    let mut receiver = endpoint(told, RECEIVER, 1, long.len());
    assert_eq!(measured_pieces_received(&mut receiver, &pieces), 1);
    println!("measured_pieces_received\t{ROUNDS} pieces");

    let asked = protocol(ASKED);
    let whole: &'static [u8] = message(PIECES * CHUNK_BYTES).leak();
    let mut sender = endpoint(asked, SENDER, 0, 0);
    let mut receiver = endpoint(asked, RECEIVER, 1, whole.len());
    let received = measured_transfer(&mut sender, &mut receiver, whole, &mut out);
    assert_eq!(received, ROUNDS);
    println!("measured_transfer\t{ROUNDS} messages");
}

/// Run every path once.
pub fn main() {
    e2e();
    segments();
    catalog();
    payloads();
    transfers();
}
