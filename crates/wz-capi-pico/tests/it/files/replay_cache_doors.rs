// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The replay cache through the C doors (`zext_replay_publisher_*`,
//! `zext_replay_subscriber_*`): three pico sessions in one process, a subscriber that listens
//! and two publishers that dial it at different times.
//!
//! What is held, in the build the test runs in: a publisher's ring reaches the subscriber, frame
//! by frame and in the order it was sent, as replies judged by the subscriber's receiver and
//! flagged as replays, and a live frame after them is flagged live; a second publisher that
//! appears later is asked in a round of its own, and what the first answers again (when the
//! session's `targeted-query` policy is off, so a get asks every publisher) is dropped as a
//! duplicate or stale rather than handed on; an empty cache answers the final alone and the
//! round goes live; the doors refuse what they cannot do by name. The files run alike under both
//! values of `replay-reply-shape`: under `segmented` every frame, answered or put, crosses as the
//! pieces of a synthetic segment profile and the subscriber joins them before it judges, so what
//! is handed on is the same. The order of each policy's two
//! values is held by the model tests of `wz-session-core` (`replay_subscriber`,
//! `replay_publisher`); here the build's own values are read and asserted. The profile is
//! synthetic.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "replay-cache",
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::ffi::{c_void, CStr, CString};
use std::sync::{Arc, Mutex};

use wz_app_frame::e2e_frame::{build, Values};
use wz_app_frame::e2e_profile::Profile;
use wz_capi_pico::closures::{
    zext_closure_replay_sample, zext_closure_replay_sample_move,
    zext_owned_closure_replay_sample_t, zext_replay_sample_t as SampleEvent,
};
use wz_capi_pico::e2e_receiver::{
    zext_e2e_receiver_move, zext_e2e_receiver_new, zext_owned_e2e_receiver_t,
};
use wz_capi_pico::e2e_verdict::{ZEXT_E2E_FIRST, ZEXT_E2E_OK};
use wz_capi_pico::replay_publisher::*;
use wz_capi_pico::replay_subscriber::*;
use wz_capi_pico::result::{Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE};
use wz_capi_pico::{
    z_config_default, z_declare_publisher, z_owned_config_t, z_owned_publisher_t,
    z_owned_session_t, z_publisher_loan, z_publisher_move, z_session_loan, z_undeclare_publisher,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
};
use wz_session_core::policy::SessionPolicy;

use crate::streams::Streams;
use crate::world::{Node, World};

const KEY: &CStr = c"demo/replay/one";
const SUFFIX: &CStr = c"/replay-ask";
const DEPTH: u32 = 8;

/// A 32-bit CRC first on the wire, a two-byte counter and a length: synthetic.
const PROFILE: &str = r#"{
  "name": "replay-door",
  "fields": [
    {"name": "crc", "bytes": 4},
    {"name": "counter", "bytes": 2},
    {"name": "length", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 32, "poly": "0x1EDC6F41", "init": "0xFFFFFFFF",
          "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
          "cover": ["counter", "length", "@payload"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 3, "timeout_ms": 60000}
}"#;

/// The pieces a frame is cut into under the build's `replay-reply-shape = segmented`, read by
/// nothing under `frame-per-sample`: a mark, a stream field and two-byte number, total and place,
/// synthetic. A frame of [`frame`] is eleven bytes, so it is three pieces of [`CHUNK`].
const SEGMENTS: &str = r#"{"name":"replay-door-pieces","segments":{"fields":[
  {"name":"mark","bytes":1,"equals":"0x7E"},
  {"name":"source","bytes":2},
  {"name":"seq","bytes":2},
  {"name":"whole","bytes":2},
  {"name":"pos","bytes":2}],
  "stream":["source"],"transfer":"seq","total":"whole","offset":"pos","total_max":1024}}"#;
const SEGMENT_VALUES: &str = r#"{"source": 9}"#;
const CHUNK: usize = 4;

fn frame(counter: u64) -> Vec<u8> {
    let profile = Profile::parse(PROFILE).expect("valid");
    let payload = [counter as u8 ^ 0x5c; 3];
    build(&profile, &Values::new().whole("counter", counter), &payload)
        .expect("builds")
        .bytes
}

/// One sample the program was handed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Got {
    from_replay: bool,
    judged: bool,
    counter: u64,
    status: u8,
    zid_len: u8,
}

type Seen = Arc<Mutex<Vec<Got>>>;

unsafe extern "C" fn on_sample(sample: *const SampleEvent, context: *mut c_void) {
    let seen = &*context.cast_const().cast::<Seen>();
    let sample = &*sample.cast::<zext_replay_sample_t>();
    // The library states the bytes it filled, which a program built later reads fields under.
    assert_eq!(
        sample.struct_size,
        std::mem::size_of::<zext_replay_sample_t>()
    );
    seen.lock().unwrap().push(Got {
        from_replay: sample.from_replay,
        judged: sample.judged,
        counter: sample.verdict.counter,
        status: sample.verdict.status,
        zid_len: sample.zid_len,
    });
}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Seen>()));
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// A session of `world` that dials the listener of `streams`, its link up: a put from a session
/// with no link up is refused.
#[cfg(feature = "link-tcp")]
unsafe fn dial(world: &World, streams: &Arc<Streams>) -> Node {
    let session = streams.open_dialling(world, &mut config());
    world.until("the dialler's link to come up", || {
        world.faces_up(&session) > 0
    });
    session
}

/// Whether `session` holds the keys a door names to the outbound key gate, as its facts say.
#[cfg(feature = "config-policy")]
unsafe fn key_gate_of(session: &z_owned_session_t) -> bool {
    use wz_capi_pico::ext_interface::{zext_interface_session_facts, zext_session_facts_t};
    let mut facts: zext_session_facts_t = std::mem::zeroed();
    facts.struct_size = std::mem::size_of::<zext_session_facts_t>();
    assert_eq!(
        zext_interface_session_facts(z_session_loan(session), &mut facts),
        Z_OK
    );
    facts.outbound_key_canon
}

unsafe fn view(text: &CStr) -> z_view_keyexpr_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, text.as_ptr()), Z_OK);
    ke
}

/// A publishing peer: its session, its publisher on [`KEY`], its cache and the cache's storage.
struct Peer {
    session: Node,
    publisher: z_owned_publisher_t,
    cache: zext_owned_replay_publisher_t,
    _storage: Vec<u8>,
}

impl Peer {
    #[cfg(feature = "link-tcp")]
    unsafe fn dial(world: &World, streams: &Arc<Streams>) -> Self {
        Self::on(dial(world, streams))
    }

    /// A publishing peer on `session`, which it closes when it finishes.
    unsafe fn on(session: Node) -> Self {
        let ke = view(KEY);
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&*session),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
            ),
            Z_OK
        );
        let shape = zext_replay_shape_t {
            struct_size: core::mem::size_of::<zext_replay_shape_t>(),
            frame_max: 64,
            depth: DEPTH,
            instances: 1,
        };
        let mut size = 0usize;
        assert_eq!(zext_replay_publisher_storage_size(&shape, &mut size), Z_OK);
        assert!(size > 0);
        let mut storage = vec![0u8; size];
        let mut cache: zext_owned_replay_publisher_t = std::mem::zeroed();
        assert_eq!(
            zext_replay_publisher_new(
                &mut cache,
                z_session_loan(&*session),
                z_publisher_loan(&publisher),
                storage.as_mut_ptr(),
                storage.len(),
                &shape,
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        Self {
            session,
            publisher,
            cache,
            _storage: storage,
        }
    }

    unsafe fn record(&self, counter: u64, time_ms: u64) {
        let bytes = frame(counter);
        assert_eq!(
            zext_replay_publisher_record(
                zext_replay_publisher_loan(&self.cache),
                0,
                time_ms,
                bytes.as_ptr(),
                bytes.len(),
            ),
            Z_OK
        );
    }

    /// Serve, with the segment profile the build's `segmented` reads and `frame-per-sample` does
    /// not.
    unsafe fn serve(&self) {
        assert_eq!(self.serve_on(SUFFIX), Z_OK);
    }

    /// [`Self::serve`] on [`KEY`] followed by `suffix`, answering what the door answers.
    unsafe fn serve_on(&self, suffix: &CStr) -> wz_capi_pico::ZResult {
        let ke = view(KEY);
        let profile = CString::new(SEGMENTS).unwrap();
        let values = CString::new(SEGMENT_VALUES).unwrap();
        let mut options: zext_replay_serve_options_t = std::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_replay_serve_options_t>();
        zext_replay_serve_options_default(&mut options);
        options.segment_profile = profile.as_ptr();
        options.segment_values = values.as_ptr();
        options.first_transfer = 1;
        options.chunk_bytes = CHUNK;
        zext_replay_publisher_serve(
            zext_replay_publisher_loan(&self.cache),
            z_view_keyexpr_loan(&ke),
            suffix.as_ptr(),
            &options,
            std::ptr::null_mut(),
        )
    }

    unsafe fn finish(mut self, world: &World) {
        zext_replay_publisher_drop(zext_replay_publisher_move(&mut self.cache));
        z_undeclare_publisher(z_publisher_move(&mut self.publisher));
        world.close(self.session);
    }
}

/// The subscriber's side: its session, its replay subscriber and what it was handed.
struct Listener {
    session: Node,
    subscriber: zext_owned_replay_subscriber_t,
    seen: Seen,
    _slots: Vec<zext_replay_publisher_slot_t>,
    _held: Vec<u8>,
}

impl Listener {
    unsafe fn listen(world: &World, streams: &Arc<Streams>) -> Self {
        Self::on(streams.open_listening(world, &mut config()))
    }

    /// The subscriber's side on `session`, which it closes when it finishes.
    unsafe fn on(session: Node) -> Self {
        let profile = CString::new(PROFILE).unwrap();
        let mut receiver: zext_owned_e2e_receiver_t = std::mem::zeroed();
        assert_eq!(
            zext_e2e_receiver_new(
                &mut receiver,
                profile.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        let mut slots: Vec<zext_replay_publisher_slot_t> = vec![std::mem::zeroed(); 4];
        let held_cell = 64;
        let mut held = vec![0u8; 8 * (4 + held_cell)];
        let mut options: zext_replay_subscriber_options_t = std::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_replay_subscriber_options_t>();
        zext_replay_subscriber_options_default(&mut options);
        options.slots = slots.as_mut_ptr();
        options.slot_count = slots.len();
        options.held = held.as_mut_ptr();
        options.held_len = held.len();
        options.held_cell = held_cell;
        options.depth = DEPTH as usize;
        options.progress_ms = 3000;
        options.round_ms = 9000;
        let segments = CString::new(SEGMENTS).unwrap();
        options.segment_profile = segments.as_ptr();
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let context = Box::into_raw(Box::new(seen.clone())).cast::<c_void>();
        let ke = view(KEY);
        let mut callback = zext_owned_closure_replay_sample_t {
            context: std::ptr::null_mut(),
            call: None,
            drop: None,
        };
        assert_eq!(
            zext_closure_replay_sample(&mut callback, Some(on_sample), Some(on_drop), context),
            Z_OK
        );
        let mut subscriber: zext_owned_replay_subscriber_t = std::mem::zeroed();
        assert_eq!(
            zext_replay_subscriber_new(
                &mut subscriber,
                z_session_loan(&*session),
                z_view_keyexpr_loan(&ke),
                SUFFIX.as_ptr(),
                zext_e2e_receiver_move(&mut receiver),
                zext_closure_replay_sample_move(&mut callback),
                &options,
            ),
            Z_OK
        );
        assert!(zext_internal_replay_subscriber_check(&subscriber));
        Self {
            session,
            subscriber,
            seen,
            _slots: slots,
            _held: held,
        }
    }

    unsafe fn phase(&self) -> u8 {
        zext_replay_subscriber_get_phase(zext_replay_subscriber_loan(&self.subscriber))
    }

    unsafe fn counts(&self) -> zext_replay_subscriber_counts_t {
        let mut counts = zext_replay_subscriber_counts_t::default();
        assert_eq!(
            zext_replay_subscriber_get_counts(
                zext_replay_subscriber_loan(&self.subscriber),
                &mut counts
            ),
            Z_OK
        );
        counts
    }

    /// Poll at each turn of `world` until `done` holds of what was handed on, and give it.
    unsafe fn wait(&self, world: &World, what: &str, done: impl Fn(&[Got]) -> bool) -> Vec<Got> {
        world.until(what, || {
            assert_eq!(
                zext_replay_subscriber_poll(zext_replay_subscriber_loan(&self.subscriber)),
                Z_OK
            );
            done(&self.seen.lock().unwrap())
        });
        self.seen.lock().unwrap().clone()
    }

    unsafe fn finish(mut self, world: &World) {
        zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut self.subscriber));
        assert!(!zext_internal_replay_subscriber_check(&self.subscriber));
        world.close(self.session);
    }
}

fn replays(got: &[Got]) -> Vec<u64> {
    got.iter()
        .filter(|g| g.from_replay)
        .map(|g| g.counter)
        .collect()
}

#[test]
#[cfg(feature = "link-tcp")]
fn a_late_subscriber_is_answered_each_publishers_ring_and_then_its_live_frames() {
    let _program = crate::programs::admit();
    let policy = SessionPolicy::from_build();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs, sessions and handles, each released before the test ends; the
    // subscriber's context is freed once by its drop.
    unsafe {
        let listener = Listener::listen(&world, &streams);
        assert_eq!(listener.phase(), ZEXT_REPLAY_ROUND_IDLE);

        // The first publisher sent three frames before anyone asked, then serves.
        let first = Peer::dial(&world, &streams);
        first.record(1, 10);
        first.record(2, 20);
        first.record(3, 30);
        first.serve();
        let got = listener.wait(&world, "the first ring", |got| replays(got).len() >= 3);
        assert_eq!(replays(&got), vec![1, 2, 3], "oldest first");
        assert!(got.iter().all(|g| g.judged && g.zid_len > 0));
        assert_eq!(got[0].status, ZEXT_E2E_FIRST);
        assert_eq!(got[1].status, ZEXT_E2E_OK);
        assert_eq!(got[2].status, ZEXT_E2E_OK);
        listener.wait(&world, "the round over", |_| {
            listener.phase() == ZEXT_REPLAY_ROUND_LIVE
        });

        // A live frame after the replay is handed on as live, judged after it.
        let live = frame(4);
        let mut dispatch = u8::MAX;
        assert_eq!(
            zext_replay_publisher_put(
                zext_replay_publisher_loan(&first.cache),
                0,
                40,
                live.as_ptr(),
                live.len(),
                ZEXT_REPLAY_SEND_EVENT,
                &mut dispatch,
            ),
            Z_OK
        );
        assert_eq!(dispatch, ZEXT_REPLAY_SENT, "no answer is being served");
        let got = listener.wait(&world, "the live frame", |got| got.len() >= 4);
        assert_eq!(
            got[3],
            Got {
                from_replay: false,
                judged: true,
                counter: 4,
                status: ZEXT_E2E_OK,
                zid_len: 0,
            }
        );

        // A second publisher appears later and is asked in a round of its own.
        let second = Peer::dial(&world, &streams);
        second.record(5, 50);
        second.record(6, 60);
        second.serve();
        let got = listener.wait(&world, "the second ring", |got| replays(got).len() >= 5);
        assert_eq!(replays(&got), vec![1, 2, 3, 5, 6]);
        listener.wait(&world, "the second round over", |_| {
            listener.phase() == ZEXT_REPLAY_ROUND_LIVE
        });
        let counts = listener.counts();
        if policy.targeted_query() {
            assert_eq!(
                counts.duplicates + counts.stale,
                0,
                "a get addressed to the second publisher asks only it"
            );
        } else {
            assert_eq!(
                counts.duplicates + counts.stale,
                4,
                "the first answers its four frames again, and the judge has passed them all"
            );
        }
        assert_eq!(counts.late_replies, 0);
        assert_eq!(counts.abandoned, 0);
        assert_eq!(
            listener.seen.lock().unwrap().len(),
            6,
            "nothing was handed on twice"
        );

        let mut served = zext_replay_publisher_counts_t::default();
        assert_eq!(
            zext_replay_publisher_get_counts(zext_replay_publisher_loan(&first.cache), &mut served),
            Z_OK
        );
        assert_eq!(served.recorded, 4, "three recorded, one put");
        assert!(served.answers >= 1);

        listener.finish(&world);
        first.finish(&world);
        second.finish(&world);
    }
}

/// The other order: the publisher serves first, the subscriber's session dials it, and the
/// replay subscriber is made only once the link has been up long enough for the queryable's
/// declaration to have arrived. The declaration watch tells what the link already holds, so the
/// publisher is asked all the same.
#[test]
#[cfg(feature = "link-tcp")]
fn a_subscriber_made_after_its_publisher_appeared_still_asks_it() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: as the test above.
    unsafe {
        let early = Peer::on(streams.open_listening(&world, &mut config()));
        early.record(7, 70);
        early.record(8, 80);
        early.serve();
        let session = dial(&world, &streams);
        // Past the link's initial declarations: the queryable is held when the watch is made.
        world.for_ms(500);
        let listener = Listener::on(session);
        let got = listener.wait(
            &world,
            "the ring of a publisher that appeared first",
            |got| replays(got).len() >= 2,
        );
        assert_eq!(replays(&got), vec![7, 8]);
        assert_eq!(got[0].status, ZEXT_E2E_FIRST);
        listener.wait(&world, "the round over", |_| {
            listener.phase() == ZEXT_REPLAY_ROUND_LIVE
        });
        listener.finish(&world);
        early.finish(&world);
    }
}

#[test]
#[cfg(feature = "link-tcp")]
fn an_empty_cache_answers_the_final_alone_and_the_round_goes_live() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: as the test above.
    unsafe {
        let listener = Listener::listen(&world, &streams);
        let only = Peer::dial(&world, &streams);
        only.serve();
        listener.wait(&world, "the round over", |_| {
            listener.phase() == ZEXT_REPLAY_ROUND_LIVE
        });
        assert!(listener.seen.lock().unwrap().is_empty());
        assert_eq!(
            zext_replay_publisher_get_phase(zext_replay_publisher_loan(&only.cache)),
            ZEXT_REPLAY_SERVING_IDLE,
            "the answer is over and nothing was held"
        );
        listener.finish(&world);
        only.finish(&world);
    }
}

#[test]
#[cfg(feature = "link-tcp")]
fn the_publisher_doors_refuse_by_name() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: as the test above.
    unsafe {
        let listener_session = streams.open_listening(&world, &mut config());
        let peer = Peer::dial(&world, &streams);
        let loan = zext_replay_publisher_loan(&peer.cache);
        let long = [0u8; 65];
        assert_eq!(
            zext_replay_publisher_record(loan, 0, 0, long.as_ptr(), long.len()),
            Z_EINVAL,
            "longer than frame_max"
        );
        let one = frame(1);
        assert_eq!(
            zext_replay_publisher_record(loan, 1, 0, one.as_ptr(), one.len()),
            Z_EINVAL,
            "no such instance"
        );
        assert_eq!(
            zext_replay_publisher_put(loan, 0, 0, one.as_ptr(), one.len(), 7, std::ptr::null_mut()),
            Z_EINVAL,
            "no such kind"
        );
        let ke = view(KEY);
        assert_eq!(
            zext_replay_publisher_serve(
                loan,
                z_view_keyexpr_loan(&ke),
                c"//empty".as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
            ),
            Z_EINVAL,
            "an empty chunk is no key expression: the session's gate refuses it, or else the view"
        );
        peer.serve();
        assert_eq!(
            zext_replay_publisher_serve(
                loan,
                z_view_keyexpr_loan(&ke),
                SUFFIX.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
            ),
            Z_EINVAL,
            "a cache serves once"
        );

        let shape = zext_replay_shape_t {
            struct_size: core::mem::size_of::<zext_replay_shape_t>(),
            frame_max: 8,
            depth: 2,
            instances: 1,
        };
        let mut size = 0usize;
        assert_eq!(zext_replay_publisher_storage_size(&shape, &mut size), Z_OK);
        let mut short = vec![0u8; size - 1];
        let mut refused: zext_owned_replay_publisher_t = std::mem::zeroed();
        assert_eq!(
            zext_replay_publisher_new(
                &mut refused,
                z_session_loan(&*peer.session),
                z_publisher_loan(&peer.publisher),
                short.as_mut_ptr(),
                short.len(),
                &shape,
                std::ptr::null_mut(),
            ),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert!(!zext_internal_replay_publisher_check(&refused));

        peer.finish(&world);
        world.close(listener_session);
    }
}

/// What a side of the scenarios below wrote on a link, by what they read of it.
#[cfg(all(feature = "link-tcp", feature = "config-policy"))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum Told {
    /// A subscriber declared on the key.
    Subscriber(String),
    /// A query.
    Request,
    /// A reply of a query.
    Reply,
    /// The end of a query's replies.
    Final,
    /// A live sample.
    Put,
}

/// The network messages of the batches `bytes` carries, each batch behind its length in two
/// bytes, little-endian; a batch of no frame (the handshake's, a keep-alive's) carries none.
#[cfg(all(feature = "link-tcp", feature = "config-policy"))]
fn messages_in(bytes: &[u8]) -> Vec<wz_session_core::network_message::NetworkMessage> {
    use wz_session_core::network_message::parse_frame_payload;
    /// What follows the zenoh int at the start of `bytes`, and its value.
    fn zint(bytes: &[u8]) -> (usize, &[u8]) {
        let mut value = 0usize;
        for (at, byte) in bytes.iter().enumerate() {
            value |= usize::from(byte & 0x7f) << (7 * at);
            if byte & 0x80 == 0 {
                return (value, &bytes[at + 1..]);
            }
        }
        (value, &[])
    }
    let mut messages = Vec::new();
    let mut rest = bytes;
    while let [low, high, tail @ ..] = rest {
        let length = usize::from(u16::from_le_bytes([*low, *high]));
        let (batch, after) = tail.split_at(length.min(tail.len()));
        rest = after;
        let Some((&header, body)) = batch.split_first() else {
            continue;
        };
        if header & 0x1f != wz_codecs::wire_const::T_MID_FRAME {
            continue;
        }
        let mut payload = zint(body).1;
        let mut more = header & 0x80 != 0;
        while let (true, [extension, after @ ..]) = (more, payload) {
            payload = match (extension >> 5) & 0x3 {
                1 => zint(after).1,
                2 => {
                    let (len, body) = zint(after);
                    &body[len.min(body.len())..]
                }
                _ => after,
            };
            more = extension & 0x80 != 0;
        }
        messages.extend(parse_frame_payload(payload).expect("a frame the session wrote"));
    }
    messages
}

/// What the recorded transport of `streams` wrote on each of its links, the links in the order
/// they were first written on.
#[cfg(all(feature = "link-tcp", feature = "config-policy"))]
fn told(streams: &Streams) -> Vec<Vec<Told>> {
    use crate::streams::Handed;
    use wz_codecs::declare::DeclareOwnedVariant as Declared;
    use wz_codecs::wireexpr::{WireexprOwned, WireexprOwnedVariant};
    use wz_session_core::network_message::NetworkMessage;

    fn named(key: &WireexprOwned) -> (u64, &str) {
        let (id, suffix) = match &key.body {
            WireexprOwnedVariant::WireexprLocal(arm) => (arm.id, arm.suffix.as_option()),
            WireexprOwnedVariant::WireexprNonlocal(arm) => (arm.id, arm.suffix.as_option()),
        };
        let suffix = suffix.map_or("", |text| text.as_text().into_inner().as_str());
        (u64::from(id), suffix)
    }

    let mut links: Vec<(u64, Vec<u8>)> = Vec::new();
    for (link, handed) in streams.handed() {
        let Handed::Bytes(sent) = handed else {
            continue;
        };
        match links.iter_mut().find(|(at, _)| *at == link) {
            Some((_, bytes)) => bytes.extend_from_slice(&sent),
            None => links.push((link, sent)),
        }
    }
    let of_link = |bytes: &[u8]| {
        let mut keys = std::collections::HashMap::new();
        let mut told = Vec::new();
        for message in messages_in(bytes) {
            told.push(match &message {
                NetworkMessage::Declare(declare) => match &declare.body {
                    Declared::CodecZenohDeclKexpr(key) => {
                        keys.insert(key.id, named(&key.keyexpr).1.to_owned());
                        continue;
                    }
                    Declared::CodecZenohDeclSubscriber(subscriber) => {
                        let (id, suffix) = named(&subscriber.keyexpr);
                        let prefix = keys.get(&id).map_or("", String::as_str);
                        Told::Subscriber(format!("{prefix}{suffix}"))
                    }
                    _ => continue,
                },
                NetworkMessage::Request(_) => Told::Request,
                NetworkMessage::Response(_) => Told::Reply,
                NetworkMessage::ResponseFinal(_) => Told::Final,
                NetworkMessage::Push(_) => Told::Put,
                _ => continue,
            });
        }
        told
    };
    links.iter().map(|(_, bytes)| of_link(bytes)).collect()
}

/// A config with each of `policies` stated, or `None` when the build's domain of one does not
/// hold the value.
#[cfg(all(feature = "link-tcp", feature = "config-policy"))]
unsafe fn config_under(policies: &[(&CStr, &CStr)]) -> Option<z_owned_config_t> {
    let mut cfg = config();
    for (policy, value) in policies {
        let stated = wz_capi_pico::config_policy::zext_config_set_policy(
            wz_capi_pico::z_config_loan_mut(&mut cfg),
            policy.as_ptr(),
            value.as_ptr(),
        );
        if stated != Z_OK {
            wz_capi_pico::z_config_drop(wz_capi_pico::z_config_move(&mut cfg));
            return None;
        }
    }
    Some(cfg)
}

/// Under `replay-serve-holds-sends = on` what another thread puts while the cache answers is held,
/// and is on the link after the answer's final: a peer that has the final has the whole answer,
/// and what comes after it is live. The put is made inside the send of the answer's first reply,
/// so the answer is under way whatever the threads do. The CONTROL is what the put was told, that
/// it is held. Turned red by a cache that sends what it held as its queryable's callback returns,
/// which is before the query's final.
#[cfg(all(feature = "link-tcp", feature = "config-policy"))]
#[test]
fn what_is_put_while_an_answer_runs_is_on_the_link_after_its_final() {
    use wz_session_core::network_message::NetworkMessage;

    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: as the test above; the cache outlives the thread that puts on it, which the send
    // joins.
    unsafe {
        let Some(mut cfg) = config_under(&[(c"replay-serve-holds-sends", c"on")]) else {
            return;
        };
        let listener = Listener::listen(&world, &streams);
        streams.record_next();
        let session = streams.open_dialling(&world, &mut cfg);
        world.until("the dialler's link to come up", || {
            world.faces_up(&session) > 0
        });
        let peer = Peer::on(session);
        for counter in 1..=3 {
            peer.record(counter, counter * 10);
        }
        let dispatched = Arc::new(Mutex::new(Vec::new()));
        let cache = core::ptr::from_ref(&peer.cache) as usize;
        let noted = Arc::clone(&dispatched);
        streams.before_each_send(move |bytes| {
            let replies = |message: &NetworkMessage| matches!(message, NetworkMessage::Response(_));
            if !noted.lock().unwrap().is_empty() || !messages_in(bytes).iter().any(replies) {
                return;
            }
            let noted = Arc::clone(&noted);
            std::thread::spawn(move || {
                for counter in 4..=5u64 {
                    let bytes = frame(counter);
                    let mut dispatch = u8::MAX;
                    assert_eq!(
                        zext_replay_publisher_put(
                            zext_replay_publisher_loan(cache as *const _),
                            0,
                            counter * 10,
                            bytes.as_ptr(),
                            bytes.len(),
                            ZEXT_REPLAY_SEND_EVENT,
                            &mut dispatch,
                        ),
                        Z_OK
                    );
                    noted.lock().unwrap().push(dispatch);
                }
            })
            .join()
            .expect("the thread puts");
        });
        peer.serve();
        let got = listener.wait(&world, "the answer and what was held", |got| got.len() >= 5);
        assert_eq!(
            *dispatched.lock().unwrap(),
            [ZEXT_REPLAY_DEFERRED, ZEXT_REPLAY_DEFERRED],
            "CONTROL: the answer was under way"
        );
        let counters: Vec<u64> = got.iter().map(|g| g.counter).collect();
        assert_eq!(counters, [1, 2, 3, 4, 5]);
        assert_eq!(replays(&got), [1, 2, 3]);
        assert_eq!(
            zext_replay_publisher_get_phase(zext_replay_publisher_loan(&peer.cache)),
            ZEXT_REPLAY_SERVING_IDLE,
            "what was held is sent"
        );
        let mut wrote: Vec<Told> = told(&streams).concat();
        wrote.retain(|told| matches!(told, Told::Reply | Told::Final | Told::Put));
        wrote.dedup();
        assert_eq!(
            wrote,
            [Told::Reply, Told::Final, Told::Put],
            "the replies, their final, and then what was held"
        );
        listener.finish(&world);
        peer.finish(&world);
    }
}

/// A publisher whose link was lost and stood up again is asked again: what it sent while the link
/// was down is in its ring and reached no one. The CONTROL is the first answer, and that nothing
/// is handed on twice. Turned red by a round that holds the publisher for answered until its
/// queryable is undeclared, which a lost link never does.
#[cfg(feature = "link-tcp")]
#[test]
fn a_publisher_whose_link_was_lost_and_stood_up_again_is_asked_again() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: as the test above.
    unsafe {
        let peer = Peer::on(streams.open_listening(&world, &mut config()));
        peer.record(1, 10);
        peer.serve();
        // A client dials its node again once the link to it is lost.
        let mut cfg = config();
        assert_eq!(
            wz_capi_pico::zp_config_insert(
                wz_capi_pico::z_config_loan_mut(&mut cfg),
                wz_capi_pico::Z_CONFIG_MODE_KEY,
                c"client".as_ptr(),
            ),
            Z_OK
        );
        let listener = Listener::on(streams.open_dialling(&world, &mut cfg));
        listener.wait(&world, "the first answer", |got| replays(got) == [1]);
        listener.wait(&world, "the first round over", |_| {
            listener.phase() == ZEXT_REPLAY_ROUND_LIVE
        });

        streams.lose();
        world.until("the publisher's session to see its link go", || {
            world.faces_up(&peer.session) == 0
        });
        peer.record(2, 20);
        peer.record(3, 30);
        world.until("the link to stand up again", || {
            world.faces_up(&peer.session) > 0
        });
        let got = listener.wait(&world, "what was sent while the link was down", |got| {
            replays(got).len() >= 3
        });
        assert_eq!(replays(&got), [1, 2, 3], "each once");
        assert_eq!(got.len(), 3);
        listener.wait(&world, "the second round over", |_| {
            listener.phase() == ZEXT_REPLAY_ROUND_LIVE
        });
        listener.finish(&world);
        peer.finish(&world);
    }
}

/// A publisher is asked on a link only after the subscriber of its message is declared on it,
/// whatever pace the session tells a new link its declarations at: what the publisher sends once
/// it has answered is live, and a publisher told of no subscriber sends it to no one. The session
/// holds more declarations than a turn of the pace tells, made before the message's, so a paced
/// link is told the message's subscriber turns after the publisher's queryable is heard. Turned
/// red, under `declaration-sync-pacing = on`, by a subscriber that asks as it hears the queryable.
#[cfg(all(feature = "link-tcp", feature = "config-policy"))]
#[test]
fn a_publisher_is_asked_after_its_link_is_told_the_subscriber() {
    use wz_capi_pico::{
        z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_loaned_sample_t,
        z_owned_closure_sample_t, z_owned_subscriber_t, z_subscriber_move, z_undeclare_subscriber,
    };
    unsafe extern "C" fn unheard(_: *const z_loaned_sample_t, _: *mut c_void) {}

    let _program = crate::programs::admit();
    let key = KEY.to_str().expect("a key");
    for pacing in [c"on", c"off"] {
        let world = World::new();
        let streams = Streams::new();
        // SAFETY: as the test above; each extra subscriber is undeclared once.
        unsafe {
            let Some(mut cfg) = config_under(&[(c"declaration-sync-pacing", pacing)]) else {
                continue;
            };
            streams.record_next();
            let session = streams.open_listening(&world, &mut cfg);
            let mut others = Vec::new();
            for number in 0..12 {
                let text = CString::new(format!("demo/other/{number}")).expect("a key");
                let ke = view(&text);
                let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, Some(unheard), None, std::ptr::null_mut()),
                    Z_OK
                );
                let mut other: z_owned_subscriber_t = std::mem::zeroed();
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&*session),
                        &mut other,
                        z_view_keyexpr_loan(&ke),
                        z_closure_sample_move(&mut closure),
                        std::ptr::null_mut(),
                    ),
                    Z_OK
                );
                others.push(other);
            }
            let listener = Listener::on(session);
            // The subscriber is live, and then a publisher dials it.
            let first = Peer::dial(&world, &streams);
            first.serve();
            listener.wait(&world, "the first round over", |_| {
                listener.phase() == ZEXT_REPLAY_ROUND_LIVE
            });
            let second = Peer::dial(&world, &streams);
            second.record(5, 50);
            second.serve();
            listener.wait(&world, "the second ring", |got| replays(got) == [5]);
            world.for_ms(500);

            let links = told(&streams);
            assert_eq!(links.len(), 2, "a link to each publisher");
            for (at, link) in links.iter().enumerate() {
                let asked = link.iter().position(|told| *told == Told::Request);
                let subscribed = link
                    .iter()
                    .position(|told| matches!(told, Told::Subscriber(on) if on == key));
                assert!(
                    matches!((subscribed, asked), (Some(told), Some(asked)) if told < asked),
                    "{pacing:?}, link {at}: told {subscribed:?}, asked {asked:?}: {link:?}"
                );
                let subscribers = link
                    .iter()
                    .filter(|told| matches!(told, Told::Subscriber(_)))
                    .count();
                assert_eq!(subscribers, 13, "{pacing:?}, link {at}: each told once");
            }
            for mut other in others {
                assert_eq!(z_undeclare_subscriber(z_subscriber_move(&mut other)), Z_OK);
            }
            listener.finish(&world);
            first.finish(&world);
            second.finish(&world);
        }
    }
}

/// What the replay doors read of a session they read through the extension interface: the
/// session's own snapshot of the build's policies, the querier's bound and the replay depth's,
/// open and then closed.
#[test]
fn the_core_reports_a_session_s_facts_through_the_extension_interface() {
    let _program = crate::programs::admit();
    use wz_capi_pico::ext_interface::{
        zext_interface_session_facts, zext_session_facts_t, ZEXT_REPLAY_LIVE_DELIVER,
        ZEXT_REPLAY_LIVE_HOLD_BACK, ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE,
        ZEXT_REPLAY_SHAPE_SEGMENTED,
    };
    use wz_session_core::policy::{ReplayLiveBeforeAnswer, ReplayReplyShape};

    let policy = SessionPolicy::from_build();
    let world = World::new();
    let streams = Streams::new();
    let size = std::mem::size_of::<zext_session_facts_t>();
    // SAFETY: one session of this library, read while it is held and dropped at the end.
    unsafe {
        let mut session = streams.open_listening(&world, &mut config());
        let mut facts: zext_session_facts_t = std::mem::zeroed();
        facts.struct_size = size;
        assert_eq!(
            zext_interface_session_facts(z_session_loan(&*session), &mut facts),
            Z_OK
        );
        assert_eq!(facts.struct_size, size);
        assert!(!facts.closed);
        let shape = match policy.replay_reply_shape() {
            ReplayReplyShape::FramePerSample => ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE,
            ReplayReplyShape::Segmented => ZEXT_REPLAY_SHAPE_SEGMENTED,
        };
        assert_eq!(facts.replay_reply_shape, shape);
        assert_eq!(
            facts.replay_serve_holds_sends,
            policy.replay_serve_holds_sends()
        );
        let live = match policy.replay_live_before_answer() {
            ReplayLiveBeforeAnswer::Deliver => ZEXT_REPLAY_LIVE_DELIVER,
            ReplayLiveBeforeAnswer::HoldBack => ZEXT_REPLAY_LIVE_HOLD_BACK,
        };
        assert_eq!(facts.replay_live_before_answer, live);
        assert_eq!(facts.targeted_query, policy.targeted_query());
        assert_eq!(
            facts.querier_max_pending_queries,
            wz_session_core::caps::QUERIER_MAX_PENDING_QUERIES
        );
        assert_eq!(
            facts.replay_depth_max,
            wz_session_core::caps::REPLAY_DEPTH_MAX
        );
        assert_eq!(
            facts.outbound_key_canon,
            cfg!(feature = "outbound-key-canon") && policy.outbound_key_canon()
        );

        // A caller compiled with the struct of minor version 5, which ends at `replay_depth_max`:
        // answered up to there, and the bytes past it, its own, are left as they were.
        let minor_five = std::mem::offset_of!(zext_session_facts_t, outbound_key_canon);
        let mut short: zext_session_facts_t = std::mem::zeroed();
        short.struct_size = minor_five;
        short.outbound_key_canon = true;
        short.targeted_publication = true;
        short.link_peer_carried = true;
        short.reserved_tail.fill(0xA5);
        assert_eq!(
            zext_interface_session_facts(z_session_loan(&*session), &mut short),
            Z_OK
        );
        assert_eq!(short.struct_size, minor_five);
        assert_eq!(short.replay_depth_max, facts.replay_depth_max);
        assert!(
            short.outbound_key_canon && short.targeted_publication && short.link_peer_carried,
            "no byte past the caller's struct is written"
        );
        assert!(
            short.reserved_tail.iter().all(|&byte| byte == 0xA5),
            "nor its tail: {:02x?}",
            short.reserved_tail
        );

        world.close_keeping(&mut session);
        assert_eq!(
            zext_interface_session_facts(z_session_loan(&*session), &mut facts),
            Z_OK
        );
        assert!(facts.closed, "a closed session is answered too");
        World::release(session);
    }
}

/// A session of `world` that listens on the streams under `outbound-key-canon = value`; `None`
/// when the build's domain of the policy does not hold the value.
#[cfg(feature = "config-policy")]
unsafe fn open_under_key_policy(
    world: &World,
    streams: &Arc<Streams>,
    value: &CStr,
) -> Option<Node> {
    let mut cfg = config();
    // A build that does not carry the gate has no such policy to state, and `off` alone.
    let refused = if cfg!(feature = "outbound-key-canon") {
        wz_capi_pico::config_policy::zext_config_set_policy(
            wz_capi_pico::z_config_loan_mut(&mut cfg),
            c"outbound-key-canon".as_ptr(),
            value.as_ptr(),
        ) != Z_OK
    } else {
        value != c"off"
    };
    if refused {
        wz_capi_pico::z_config_drop(wz_capi_pico::z_config_move(&mut cfg));
        return None;
    }
    Some(streams.open_listening(world, &mut cfg))
}

/// The publisher's door judges the key it serves on by its session's outbound key gate, which the
/// session's facts state: under `outbound-key-canon = on` a key a zenoh-pico peer's canonizer
/// aborts on is refused with `Z_EINVAL` before anything is declared, and under `off`, as
/// zenoh-pico, it is served, the session sending the key as it is held. The CONTROL is the key's
/// own judgement, which refuses it. Turned red by a door, or a session, that judges the key by the
/// build and not by the session's policy.
#[cfg(feature = "config-policy")]
#[test]
fn the_publisher_door_judges_its_key_by_its_sessions_gate() {
    let _program = crate::programs::admit();
    let aborting = c"/**/a/*";
    let whole = format!("{}{}", KEY.to_str().unwrap(), aborting.to_str().unwrap());
    assert!(
        wz_session_core::keyexpr_canon::check_outbound_keyexpr_pico_safe(&whole).is_err(),
        "CONTROL: a zenoh-pico peer's canonizer aborts on {whole}"
    );
    let mut opened = 0;
    for (value, on) in [(c"off", false), (c"on", true)] {
        let world = World::new();
        let streams = Streams::new();
        // SAFETY: one session of this library, finished before the next is opened.
        unsafe {
            let Some(session) = open_under_key_policy(&world, &streams, value) else {
                assert!(on, "off is in the domain of every build");
                continue;
            };
            opened += 1;
            let peer = Peer::on(session);
            let gated = on && cfg!(feature = "outbound-key-canon");
            assert_eq!(key_gate_of(&peer.session), gated, "{value:?}: the facts");
            assert_eq!(
                peer.serve_on(aborting),
                if gated { Z_EINVAL } else { Z_OK },
                "{value:?}"
            );
            peer.finish(&world);
        }
    }
    assert_eq!(
        opened,
        1 + usize::from(cfg!(feature = "outbound-key-canon"))
    );
}
