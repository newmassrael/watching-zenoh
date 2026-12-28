// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A message sent in pieces to two peers of the simulated world (`crate::sim_world`), one of which
//! reads nothing: through each door that cuts one, the peer that reads has every piece, and the
//! program is told once, at the end, that a peer missed some (`crate::piece_put`).

use core::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use crate::config_policy::zext_config_set_policy;
use crate::e2e_sender::{zext_e2e_sender_move, zext_e2e_sender_new, zext_owned_e2e_sender_t};
use crate::link_facts::{zext_session_get_links, zext_session_links_t};
use crate::pubsub::{z_publisher_options_default, z_publisher_options_t};
use crate::qos::Z_CONGESTION_CONTROL_BLOCK;
use crate::replay_publisher::{
    zext_owned_replay_publisher_t, zext_replay_publisher_drop, zext_replay_publisher_loan,
    zext_replay_publisher_move, zext_replay_publisher_new, zext_replay_publisher_put,
    zext_replay_publisher_serve, zext_replay_publisher_storage_size, zext_replay_serve_options_t,
    zext_replay_shape_t, ZEXT_REPLAY_SEND_EVENT,
};
use crate::result::Z_ERR_TRANSPORT_TX_FAILED;
use crate::segment_sender::{
    zext_owned_segment_sender_t, zext_segment_result_t, zext_segment_sender_drop,
    zext_segment_sender_loan, zext_segment_sender_move, zext_segment_sender_new,
    zext_segment_sender_put, zext_segment_sender_split, ZEXT_SEGMENT_ROLLOVER_REFUSE,
};
use crate::sim_world::{Node, World};
use crate::transfer_sender::{
    zext_owned_transfer_sender_t, zext_transfer_result_t, zext_transfer_sender_drop,
    zext_transfer_sender_loan, zext_transfer_sender_move, zext_transfer_sender_new,
    zext_transfer_sender_put, zext_transfer_sender_split,
};
use crate::{
    z_closure_sample, z_closure_sample_move, z_declare_publisher, z_declare_subscriber,
    z_loaned_keyexpr_t, z_loaned_publisher_t, z_loaned_sample_t, z_owned_closure_sample_t,
    z_owned_publisher_t, z_owned_subscriber_t, z_publisher_drop, z_publisher_loan,
    z_publisher_move, z_session_loan, z_subscriber_drop, z_subscriber_move, ZResult, Z_OK,
};

/// The key the message is put on.
const KEY: &str = "demo/pieces";
/// The bytes of the message in each piece.
const CHUNK: usize = 300;
/// How many pieces a message is cut into, and how many of them the stream of the peer that reads
/// nothing still takes. Its link keeps the one after those to write later, and two pieces wait for
/// that link, each a third of the lease: with no turn in a put, a third such wait would outlast the
/// lease of every link.
const MESSAGES: [(usize, usize); 2] = [(3, 0), (4, 1)];

/// A made-up segment profile: a mark, a number, a size and an offset.
const SEGMENTS: &CStr = cr#"{"name":"pieces","segments":{"fields":[
  {"name":"mark","bytes":1,"equals":"0x5A"},
  {"name":"number","bytes":2},
  {"name":"size","bytes":3},
  {"name":"at","bytes":3}],
  "transfer":"number","total":"size","offset":"at","total_max":65536}}"#;
/// A made-up protection of each segment: a CRC-16 over a counter, a length and the payload.
const PROTECTION: &CStr = cr#"{
  "name": "pieces",
  "fields": [
    {"name": "crc", "bytes": 2},
    {"name": "counter", "bytes": 1},
    {"name": "length", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 16, "poly": "0x8005", "init": "0x0000",
          "refin": true, "refout": true, "xorout": "0x0000",
          "cover": ["counter", "length", "@payload"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 0}
}"#;
const NO_VALUES: &CStr = c"{}";
/// The number the first message of each sender carries.
const FIRST: u64 = 1;

type Heard = Mutex<Vec<Vec<u8>>>;

/// The payloads handed over, in order, whole.
unsafe extern "C" fn hear(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample));
    let payload = payload.expect("a payload").as_slice().to_vec();
    (*context.cast_const().cast::<Heard>())
        .lock()
        .expect("the list")
        .push(payload);
}

unsafe extern "C" fn collect(piece: *const u8, len: usize, context: *mut c_void) -> ZResult {
    (*context.cast::<Vec<Vec<u8>>>()).push(core::slice::from_raw_parts(piece, len).to_vec());
    Z_OK
}

fn key() -> z_loaned_keyexpr_t {
    z_loaned_keyexpr_t::borrowed(KEY.as_ptr(), KEY.len())
}

unsafe fn segment_sender() -> zext_owned_segment_sender_t {
    let mut sender = core::mem::zeroed();
    let made = zext_segment_sender_new(
        &mut sender,
        SEGMENTS.as_ptr(),
        NO_VALUES.as_ptr(),
        FIRST,
        ZEXT_SEGMENT_ROLLOVER_REFUSE,
        core::ptr::null_mut(),
    );
    assert_eq!(made, Z_OK);
    sender
}

unsafe fn transfer_sender() -> zext_owned_transfer_sender_t {
    let mut protection: zext_owned_e2e_sender_t = core::mem::zeroed();
    let made = zext_e2e_sender_new(
        &mut protection,
        PROTECTION.as_ptr(),
        NO_VALUES.as_ptr(),
        core::ptr::null(),
        core::ptr::null_mut(),
    );
    assert_eq!(made, Z_OK);
    let mut sender = core::mem::zeroed();
    let made = zext_transfer_sender_new(
        &mut sender,
        zext_e2e_sender_move(&mut protection),
        SEGMENTS.as_ptr(),
        NO_VALUES.as_ptr(),
        CHUNK,
        core::ptr::null(),
        core::ptr::null_mut(),
    );
    assert_eq!(made, Z_OK);
    sender
}

/// The doors that put a message in pieces.
#[derive(Clone, Copy, Debug)]
enum Door {
    Segments,
    Transfer,
    Replay,
}

impl Door {
    /// The pieces the door puts for `message`, as its split hands them on.
    unsafe fn pieces(self, message: &[u8]) -> Vec<Vec<u8>> {
        let mut pieces: Vec<Vec<u8>> = Vec::new();
        let into = core::ptr::from_mut(&mut pieces).cast::<c_void>();
        let (at, len) = (message.as_ptr(), message.len());
        let (no_result, no_reason) = (core::ptr::null_mut(), core::ptr::null_mut());
        let split = match self {
            // The replay cache cuts a live frame by a segment sender of its own.
            Self::Segments | Self::Replay => {
                let mut sender = segment_sender();
                let loan = zext_segment_sender_loan(&sender);
                let split = zext_segment_sender_split(
                    loan,
                    at,
                    len,
                    CHUNK,
                    Some(collect),
                    into,
                    no_result,
                    no_reason,
                );
                zext_segment_sender_drop(zext_segment_sender_move(&mut sender));
                split
            }
            Self::Transfer => {
                let mut sender = transfer_sender();
                let loan = zext_transfer_sender_loan(&sender);
                let split = zext_transfer_sender_split(
                    loan,
                    at,
                    len,
                    Some(collect),
                    into,
                    core::ptr::null_mut(),
                    no_reason,
                );
                zext_transfer_sender_drop(zext_transfer_sender_move(&mut sender));
                split
            }
        };
        assert_eq!(split, Z_OK, "CONTROL: {self:?}");
        pieces
    }

    /// Put `message` through the door on `publisher`, of `node`'s session: what it answered, and how
    /// many pieces it says went out, where it says so.
    unsafe fn put(
        self,
        node: &Node,
        publisher: *const z_loaned_publisher_t,
        message: &[u8],
    ) -> (ZResult, Option<usize>) {
        let (at, len) = (message.as_ptr(), message.len());
        let no_reason = core::ptr::null_mut();
        match self {
            Self::Segments => {
                let mut sender = segment_sender();
                let mut result = zext_segment_result_t::default();
                let code = zext_segment_sender_put(
                    zext_segment_sender_loan(&sender),
                    publisher,
                    at,
                    len,
                    CHUNK,
                    core::ptr::null(),
                    &mut result,
                    no_reason,
                );
                zext_segment_sender_drop(zext_segment_sender_move(&mut sender));
                (code, Some(result.sent))
            }
            Self::Transfer => {
                let mut sender = transfer_sender();
                let mut result = zext_transfer_result_t::default();
                let loan = zext_transfer_sender_loan(&sender);
                let code =
                    zext_transfer_sender_put(loan, publisher, at, len, &mut result, no_reason);
                zext_transfer_sender_drop(zext_transfer_sender_move(&mut sender));
                (code, Some(result.sent))
            }
            Self::Replay => {
                let shape = zext_replay_shape_t {
                    struct_size: size_of::<zext_replay_shape_t>(),
                    frame_max: len,
                    depth: 1,
                    instances: 1,
                };
                let mut size = 0;
                let sized = zext_replay_publisher_storage_size(&shape, &mut size);
                assert_eq!(sized, Z_OK);
                let mut storage = vec![0_u8; size];
                let mut cache: zext_owned_replay_publisher_t = core::mem::zeroed();
                let made = zext_replay_publisher_new(
                    &mut cache,
                    z_session_loan(&**node),
                    publisher,
                    storage.as_mut_ptr(),
                    storage.len(),
                    &shape,
                    no_reason,
                );
                assert_eq!(made, Z_OK);
                let options = zext_replay_serve_options_t {
                    segment_profile: SEGMENTS.as_ptr(),
                    segment_values: NO_VALUES.as_ptr(),
                    first_transfer: FIRST,
                    chunk_bytes: CHUNK,
                    ..zext_replay_serve_options_t::default()
                };
                let loan = zext_replay_publisher_loan(&cache);
                let serves = zext_replay_publisher_serve(
                    loan,
                    &key(),
                    c"/ask".as_ptr(),
                    &options,
                    no_reason,
                );
                assert_eq!(serves, Z_OK);
                let nowhere = core::ptr::null_mut();
                let code =
                    zext_replay_publisher_put(loan, 0, 0, at, len, ZEXT_REPLAY_SEND_EVENT, nowhere);
                zext_replay_publisher_drop(zext_replay_publisher_move(&mut cache));
                (code, None)
            }
        }
    }
}

/// The messages `node`'s links lost in their current lives, together.
unsafe fn lost(node: &Node) -> u64 {
    let mut links = zext_session_links_t::default();
    assert_eq!(
        zext_session_get_links(z_session_loan(&**node), &mut links),
        Z_OK
    );
    links.counts.messages_lost_this_life
}

/// What a message put through `door` came to while the first of two peers read nothing after `takes`
/// sends made to it: what the door answered, the pieces it says went out, the pieces each peer heard once both read again, and the
/// messages the sender's links count lost.
unsafe fn put_past_a_peer_that_reads_nothing(
    door: Door,
    takes: usize,
    message: &[u8],
) -> (ZResult, Option<usize>, [Vec<Vec<u8>>; 2], u64) {
    let world = World::moving(4);
    world.configure_next_open(|config| {
        // SAFETY: the config the open is about to consume, loaned, and C strings.
        let told = unsafe {
            zext_config_set_policy(
                config,
                c"replay-reply-shape".as_ptr(),
                c"segmented".as_ptr(),
            )
        };
        assert_eq!(told, Z_OK, "a test build's domain holds segmented");
    });
    let sending = world.listening();
    let peers = [world.dialling(), world.dialling()];
    let heard: [Arc<Heard>; 2] = Default::default();
    let mut subscribers = [0, 1].map(|at| {
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        let made = z_closure_sample(
            &mut closure,
            Some(hear),
            None,
            Arc::as_ptr(&heard[at]).cast_mut().cast(),
        );
        assert_eq!(made, Z_OK);
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        let declared = z_declare_subscriber(
            z_session_loan(&*peers[at]),
            &mut subscriber,
            &key(),
            z_closure_sample_move(&mut closure),
            core::ptr::null(),
        );
        assert_eq!(declared, Z_OK);
        subscriber
    });
    // A piece that may be dropped is told as sent to none of its callers.
    let mut options: z_publisher_options_t = core::mem::zeroed();
    z_publisher_options_default(&mut options);
    options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    let mut publisher: z_owned_publisher_t = core::mem::zeroed();
    let declared = z_declare_publisher(z_session_loan(&*sending), &mut publisher, &key(), &options);
    assert_eq!(declared, Z_OK);
    world.turns_to_rest();

    world.stop_reading(&peers[0], takes);
    let (code, sent) = door.put(&sending, z_publisher_loan(&publisher), message);
    world.read_again();
    world.turns_to_rest();
    let lost = lost(&sending);
    let heard = heard.map(|heard| heard.lock().expect("the list").clone());

    z_publisher_drop(z_publisher_move(&mut publisher));
    for subscriber in &mut subscribers {
        z_subscriber_drop(z_subscriber_move(subscriber));
    }
    let [one, other] = peers;
    world.end([one, other, sending]);
    (code, sent, heard, lost)
}

/// A message put in pieces while one of two peers reads nothing, from its first piece or from one in
/// its middle: the other hears every piece in order, the door says every piece went out and answers,
/// once, that a peer missed some, and the link of the peer that reads nothing counts each piece it
/// did not take once.
#[test]
fn a_peer_that_reads_has_every_piece_beside_one_that_does_not() {
    for door in [Door::Segments, Door::Transfer, Door::Replay] {
        for (cut, takes) in MESSAGES {
            // The replay publisher announces its queryable as it is made, which that link keeps.
            let cut = if matches!(door, Door::Replay) {
                cut - 1
            } else {
                cut
            };
            let message: Vec<u8> = (0..cut * CHUNK)
                .map(|at| (at % 251).to_le_bytes()[0])
                .collect();
            // SAFETY: every handle and buffer of the calls is a local of theirs that outlives them.
            let (pieces, (code, sent, [unread, read], lost)) = unsafe {
                (
                    door.pieces(&message),
                    put_past_a_peer_that_reads_nothing(door, takes, &message),
                )
            };
            let what = format!("{door:?}, {cut} pieces past {takes} sends");
            assert_eq!(pieces.len(), cut, "CONTROL: {what}");
            let missed = cut - unread.len();
            assert_eq!(unread, pieces[..unread.len()], "CONTROL: {what}");
            assert!(missed > 1, "CONTROL: {what}: the peer missed {missed}");
            assert_eq!(read, pieces, "{what}: the peer that reads joins it");
            assert_eq!(code, Z_ERR_TRANSPORT_TX_FAILED, "{what}");
            assert!(sent.is_none_or(|sent| sent == cut), "{what}: {sent:?}");
            assert_eq!(lost, missed as u64, "{what}: each missed one once");
        }
    }
}
