// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reliability a session on the cooperative engine hands its subscriber with a Sample is the
//! reliability of the transport message that carried the Sample: the `R` flag of its `Frame`, or
//! of the `Fragment`s its message was rejoined from. Upstream's receive takes a message's
//! reliability from the channel its frame or its defragmentation buffer belongs to
//! (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `let mut guard = match frame.reliability {`)
//! and hands it to the subscriber with the message
//! (`zenoh/src/api/session.rs` @ `fn send_push_consume(&self, msg: &mut Push, _reliability: Reliability, consume: bool) {`).
//!
//! A wz peer publishes, with the reliability each leg names, to a wz client dialled into it
//! through a relay. The flag is read off the relay's recording by a parser that holds none of
//! either session's state, so the leg compares two readings of one message: the wire's and the
//! Sample's. The best-effort legs are the ones a receive that hands every Sample a default
//! reliability fails; the reliable legs hold that the reading is not one fixed answer.

use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use wz_codecs::wire_const::{FLAG_T_FRAME_R, FLAG_T_Z, N_MID_PUSH, T_MID_FRAGMENT, T_MID_FRAME};
use wz_integration_tests::common::fragment_conduit;
use wz_integration_tests::wire_tap::Side;
use zenoh::qos::Reliability;
use zenoh::{Config, Wait};

use super::coop_peer_to_pico::{listening_peer, publisher_matching, relay_in_front_of};

/// The key every leg publishes on and subscribes to.
const KEY: &str = "wz/reliability/leg";

/// The batch size the client advertises, so the batch the link settles on is this one: a value of
/// [`CHAIN_LEN`] bytes leaves in several fragments, and one of [`FRAME_LEN`] bytes in one frame.
const BATCH_SIZE: usize = 256;

/// A value that fits one frame of a [`BATCH_SIZE`] batch.
const FRAME_LEN: usize = 16;

/// A value several [`BATCH_SIZE`] batches long.
const CHAIN_LEN: usize = 2048;

/// How long the publisher is given to match the client's subscriber, and the client to be given
/// the value.
const WAIT: Duration = Duration::from_secs(10);

/// The low five bits of a header: the message id of a transport or a network message.
const MID_MASK: u8 = 0x1F;

/// The encoding bits of an extension's header and their values, and the flag that says another
/// extension follows (`commons/zenoh-protocol/src/common/extension.rs` @
/// `pub const ENC_MASK: u8 = 0b11 << 5;`).
const EXT_ENC_MASK: u8 = 0x60;
const EXT_ENC_UNIT: u8 = 0x00;
const EXT_ENC_Z64: u8 = 0x20;
const EXT_ENC_ZBUF: u8 = 0x40;
const EXT_MORE: u8 = 0x80;

/// What carries the value on the wire in a leg.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Carrier {
    /// One `Frame`.
    Frame,
    /// A chain of `Fragment`s.
    Fragments,
}

/// One base-128 VLE of `bytes` at `at`, and the index past it.
fn read_vle(bytes: &[u8], mut at: usize) -> Option<(u64, usize)> {
    let mut value = 0u64;
    let mut shift = 0u32;
    loop {
        let byte = *bytes.get(at)?;
        at += 1;
        value |= u64::from(byte & 0x7F) << shift;
        if byte < 0x80 {
            return Some((value, at));
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
}

/// The index past the extension chain that starts at `at`.
fn skip_extensions(bytes: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let header = *bytes.get(at)?;
        at = match header & EXT_ENC_MASK {
            EXT_ENC_UNIT => at + 1,
            EXT_ENC_Z64 => read_vle(bytes, at + 1)?.1,
            EXT_ENC_ZBUF => {
                let (len, from) = read_vle(bytes, at + 1)?;
                from.checked_add(usize::try_from(len).ok()?)?
            }
            _ => return None,
        };
        if header & EXT_MORE == 0 {
            return Some(at);
        }
    }
}

/// The `R` flag of a batch that opens with a `Frame` whose first network message is a `Push`;
/// `None` for every other batch. A frame of declarations, which rides the reliable channel
/// whatever the publication does, opens with another message and is not read.
fn push_frame_reliable(batch: &[u8]) -> Option<bool> {
    let header = *batch.first()?;
    if header & MID_MASK != T_MID_FRAME {
        return None;
    }
    let (_sn, mut at) = read_vle(batch, 1)?;
    if header & FLAG_T_Z != 0 {
        at = skip_extensions(batch, at)?;
    }
    let first = *batch.get(at)?;
    (first & MID_MASK == N_MID_PUSH).then_some(header & FLAG_T_FRAME_R != 0)
}

/// What one leg read: the `R` flag of each push frame and of each fragment the peer wrote, and
/// the reliability and the length of each Sample the client was handed.
struct Reading {
    push_frames: Vec<bool>,
    fragments: Vec<bool>,
    delivered: Vec<(Reliability, usize)>,
}

/// A wz client of the batch size [`BATCH_SIZE`] dialled through a relay into a wz peer that
/// publishes one value `len` bytes long with `reliability`, and what the leg read.
fn publish_once(reliability: Reliability, len: usize) -> Reading {
    let (peer, endpoint) = listening_peer();
    let (relay, through) = relay_in_front_of(&endpoint, T_MID_FRAGMENT);
    let config = Config::from_json5(&format!(
        r#"{{ mode: "client",
              connect: {{ endpoints: ["{through}"] }},
              transport: {{ link: {{ tx: {{ batch_size: {BATCH_SIZE} }} }} }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    let client = zenoh::open(config).wait().expect("the wz client opens");
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let _subscriber = {
        let delivered = Arc::clone(&delivered);
        client
            .declare_subscriber(KEY)
            .callback(move |sample| {
                delivered
                    .lock()
                    .expect("delivered samples")
                    .push((sample.reliability(), sample.payload().to_bytes().len()));
            })
            .wait()
            .expect("the client subscribes")
    };
    let publisher = peer
        .declare_publisher(KEY)
        .reliability(reliability)
        .wait()
        .expect("the peer declares its publisher");
    publisher_matching(&publisher, WAIT);
    publisher
        .put(vec![0x5A; len])
        .wait()
        .expect("the peer publishes");
    let until = Instant::now() + WAIT;
    while delivered.lock().expect("delivered samples").is_empty() && Instant::now() < until {
        sleep(Duration::from_millis(10));
    }
    let delivered = delivered.lock().expect("delivered samples").clone();
    let mut push_frames = Vec::new();
    let mut fragments = Vec::new();
    for (side, segment) in relay.recording() {
        if side != Side::FromListener {
            continue;
        }
        let batch = segment.get(2..).unwrap_or_default();
        if let Some(reliable) = push_frame_reliable(batch) {
            push_frames.push(reliable);
        }
        if let Some(conduit) = fragment_conduit(batch) {
            fragments.push(conduit.reliable);
        }
    }
    Reading {
        push_frames,
        fragments,
        delivered,
    }
}

/// Publish with `reliability` a value `carrier` takes, and hold that the wire carried it with the
/// flag of that reliability and that the client's Sample says what the wire said.
fn sample_says_what_the_wire_said(reliability: Reliability, carrier: Carrier) {
    let len = match carrier {
        Carrier::Frame => FRAME_LEN,
        Carrier::Fragments => CHAIN_LEN,
    };
    let reading = publish_once(reliability, len);
    let wire = match carrier {
        Carrier::Frame => {
            assert!(
                reading.fragments.is_empty(),
                "a {len}-byte value fits one frame, yet the peer wrote fragments: {:?}",
                reading.fragments
            );
            &reading.push_frames
        }
        Carrier::Fragments => {
            assert!(
                reading.fragments.len() >= 2,
                "a {len}-byte value over {BATCH_SIZE}-byte batches is a chain, yet the peer \
                 wrote {} fragments",
                reading.fragments.len()
            );
            &reading.fragments
        }
    };
    let expected = reliability == Reliability::Reliable;
    assert!(
        !wire.is_empty() && wire.iter().all(|&reliable| reliable == expected),
        "the peer published with {reliability:?}, so each {carrier:?} it wrote carries R={expected}; \
         the relay read {wire:?}"
    );
    let wire_reliability = if expected {
        Reliability::Reliable
    } else {
        Reliability::BestEffort
    };
    assert_eq!(
        reading.delivered,
        vec![(wire_reliability, len)],
        "the client is handed the value once, with the reliability its {carrier:?} carried"
    );
}

/// Turned red by a receive that hands a Sample of a frame a reliability other than the frame's
/// `R` flag (`walk_records_in_place` in `wz-session-core/src/drive.rs` and the record's
/// `reliable()` that `pubsub/in_place.rs` reads).
#[test]
fn a_best_effort_frame_is_handed_as_best_effort() {
    sample_says_what_the_wire_said(Reliability::BestEffort, Carrier::Frame);
}

/// The reliable twin of [`a_best_effort_frame_is_handed_as_best_effort`]: the reading is the
/// flag's and not one fixed answer.
#[test]
fn a_reliable_frame_is_handed_as_reliable() {
    sample_says_what_the_wire_said(Reliability::Reliable, Carrier::Frame);
}

/// Turned red by a rejoined message handed a reliability other than its fragments' `R` flag
/// (`fragment_in_face` in `wz-session-core/src/drive.rs`, which passes the fragment head's
/// reliability to `walk_rejoined`).
#[test]
fn a_best_effort_chain_is_handed_as_best_effort() {
    sample_says_what_the_wire_said(Reliability::BestEffort, Carrier::Fragments);
}

/// The reliable twin of [`a_best_effort_chain_is_handed_as_best_effort`].
#[test]
fn a_reliable_chain_is_handed_as_reliable() {
    sample_says_what_the_wire_said(Reliability::Reliable, Carrier::Fragments);
}
