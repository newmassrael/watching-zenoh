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
    feature = "config-drive",
    any(feature = "multi-thread", feature = "single-thread")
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
use wz_capi_pico::e2e_verdict::{zext_e2e_verdict_t, ZEXT_E2E_FIRST, ZEXT_E2E_OK};
use wz_capi_pico::replay_publisher::*;
use wz_capi_pico::replay_subscriber::*;
use wz_capi_pico::result::{ZEXT_ERR_UNSUPPORTED, Z_EINVAL};
use wz_capi_pico::zid::z_info_zid;
use wz_capi_pico::{
    z_config_default, z_declare_publisher, z_owned_config_t, z_owned_publisher_t, z_publisher_loan,
    z_publisher_move, z_session_loan, z_undeclare_publisher, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
};
use wz_host_test_support::program_storage::ProgramStorage;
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
    node: [u8; 16],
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
    // Never null, judged or not, and it states its own size.
    let verdict = sample
        .verdict
        .as_ref()
        .expect("a sample points at its verdict");
    assert_eq!(
        verdict.struct_size,
        std::mem::size_of::<zext_e2e_verdict_t>()
    );
    seen.lock().unwrap().push(Got {
        from_replay: sample.from_replay,
        judged: sample.judged,
        counter: verdict.counter,
        status: verdict.status,
        node: sample.node.id,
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
        Self::shaped(session, DEPTH, 1, 64)
    }

    /// [`Self::on`] whose cache holds `depth` frames of up to `frame_max` bytes for each of
    /// `instances`.
    unsafe fn shaped(session: Node, depth: u32, instances: u32, frame_max: usize) -> Self {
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
            frame_max,
            depth,
            instances,
        };
        let mut size = 0usize;
        assert_eq!(zext_replay_publisher_storage_size(&shape, &mut size), Z_OK);
        assert!(size > 0);
        let mut storage = vec![0u8; size];
        let mut cache: zext_owned_replay_publisher_t = std::mem::zeroed();
        assert_eq!(
            zext_replay_publisher_new_in(
                &mut cache,
                storage.as_mut_ptr().cast(),
                storage.len(),
                z_session_loan(&*session),
                z_publisher_loan(&publisher),
                &shape,
                std::ptr::null_mut()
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
        self.serve_as(suffix, SEGMENTS, CHUNK)
    }

    /// [`Self::serve_on`] with the pieces of the profile `segments`, `chunk` bytes in each.
    unsafe fn serve_as(
        &self,
        suffix: &CStr,
        segments: &str,
        chunk: usize,
    ) -> wz_capi_pico::ZResult {
        let ke = view(KEY);
        let profile = CString::new(segments).unwrap();
        let values = CString::new(SEGMENT_VALUES).unwrap();
        let mut options: zext_replay_serve_options_t = std::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_replay_serve_options_t>();
        zext_replay_serve_options_default(&mut options);
        options.segment_profile = profile.as_ptr();
        options.segment_values = values.as_ptr();
        options.first_transfer = 1;
        options.chunk_bytes = chunk;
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
    _storage: ProgramStorage,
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
        let mut options: zext_replay_subscriber_options_t = std::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_replay_subscriber_options_t>();
        zext_replay_subscriber_options_default(&mut options);
        options.slot_count = 4;
        options.held_count = 8;
        options.held_cell = 64;
        options.depth = DEPTH as usize;
        options.progress_ms = 3000;
        options.round_ms = 9000;
        let segments = CString::new(SEGMENTS).unwrap();
        options.segment_profile = segments.as_ptr();
        let mut len = 0;
        assert_eq!(
            zext_replay_subscriber_storage_size(&options, &mut len),
            Z_OK
        );
        let storage = ProgramStorage::holding(len, 1);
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
            zext_replay_subscriber_new_in(
                &mut subscriber,
                storage.at(),
                storage.bytes(),
                z_session_loan(&*session),
                z_view_keyexpr_loan(&ke),
                SUFFIX.as_ptr(),
                zext_e2e_receiver_move(&mut receiver),
                zext_closure_replay_sample_move(&mut callback),
                &options
            ),
            Z_OK
        );
        assert!(zext_internal_replay_subscriber_check(&subscriber));
        Self {
            session,
            subscriber,
            seen,
            _storage: storage,
        }
    }

    unsafe fn phase(&self) -> u8 {
        let mut phase = u8::MAX;
        assert_eq!(
            zext_replay_subscriber_get_phase(
                zext_replay_subscriber_loan(&self.subscriber),
                &mut phase
            ),
            Z_OK
        );
        phase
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

/// Where the cache stands, as the door writes it.
unsafe fn publisher_phase(cache: *const zext_loaned_replay_publisher_t) -> u8 {
    let mut phase = u8::MAX;
    assert_eq!(zext_replay_publisher_get_phase(cache, &mut phase), Z_OK);
    phase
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
        let node = z_info_zid(z_session_loan(&*first.session));
        assert_ne!(node.id, [0; 16]);
        assert!(got.iter().all(|g| g.judged && g.node == node.id));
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
                node: [0; 16],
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
            publisher_phase(zext_replay_publisher_loan(&only.cache)),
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
        // The options are judged whatever shape the cache serves under, read or not.
        let own = core::mem::size_of::<zext_replay_serve_options_t>();
        let word = core::mem::size_of::<usize>();
        let sized = |struct_size: usize, past: usize| {
            let mut words = [0usize; 16];
            words[0] = struct_size;
            words[own / word] = past;
            zext_replay_publisher_serve(
                loan,
                z_view_keyexpr_loan(&ke),
                SUFFIX.as_ptr(),
                words.as_ptr().cast(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(sized(0, 0), Z_EINVAL, "a struct_size of 0");
        assert_eq!(sized(own - 1, 0), Z_EINVAL, "short of the base");
        assert_eq!(
            sized(own + word, 1),
            ZEXT_ERR_UNSUPPORTED,
            "a member this library does not have"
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
            zext_replay_publisher_new_in(
                &mut refused,
                short.as_mut_ptr().cast(),
                short.len(),
                z_session_loan(&*peer.session),
                z_publisher_loan(&peer.publisher),
                &shape,
                std::ptr::null_mut()
            ),
            Z_EINVAL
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
/// bytes, little-endian, in one frame or several; a batch of no frame (the handshake's, a
/// keep-alive's) carries none.
#[cfg(all(feature = "link-tcp", feature = "config-policy"))]
fn messages_in(bytes: &[u8]) -> Vec<wz_session_core::network_message::NetworkMessage> {
    use wz_session_core::network_message::parse_frame_payload_best_effort;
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
        let mut unit = batch;
        while let Some((&header, body)) = unit.split_first() {
            if header & 0x1f != wz_codecs::wire_const::T_MID_FRAME {
                break;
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
            let walk = parse_frame_payload_best_effort(payload);
            assert!(walk.halt.is_none(), "a frame the session wrote");
            messages.extend(walk.messages);
            // The batch's next frame begins where this one's records end.
            unit = walk.next_message_at.map_or(&[], |at| &payload[at..]);
        }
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

// What another thread puts while the cache answers: the host's threads are its subject, so it
// runs apart from the file's other tests, which run on one thread.
#[cfg(all(
    feature = "link-tcp",
    feature = "config-policy",
    feature = "multi-thread"
))]
mod held_sends;

// An answer longer than its link takes at once.
#[cfg(feature = "link-tcp")]
mod long_answer;

// An answer of an advanced publisher's cache longer than its link takes at once, which goes on by the
// same runs.
#[cfg(all(feature = "link-tcp", feature = "advanced"))]
mod advanced_answer;

// What a subscriber tells of an answer that ends with an error.
#[cfg(feature = "link-tcp")]
mod failed_answer;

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
    let _program = crate::programs::admit();
    unsafe extern "C" fn unheard(_: *const z_loaned_sample_t, _: *mut c_void) {}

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
                assert_eq!(
                    subscribers, 13,
                    "{pacing:?}, link {at}: each told once: {link:?}"
                );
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
        world.close_keeping(&mut session);
        assert_eq!(
            zext_interface_session_facts(z_session_loan(&*session), &mut facts),
            Z_OK
        );
        assert!(facts.closed, "a closed session is answered too");
        World::release(session);
    }
}

/// Under `segmented` a cache whose serving the session refused puts nothing, as one that was never told
/// to serve: `Z_EINVAL`, with nothing recorded. Turned red by a refusal that leaves the cache the pieces
/// it was to serve in.
#[cfg(all(feature = "link-tcp", feature = "config-policy"))]
#[test]
fn a_cache_refused_to_serve_puts_nothing() {
    use wz_session_core::policy::ReplayReplyShape;
    use wz_session_core::policy_binding::PolicyValue;

    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: one session of this library, closed under its cache and released at the end.
    unsafe {
        let stated = config_under(&[(c"replay-reply-shape", c"segmented")]);
        if !ReplayReplyShape::DOMAIN.contains(ReplayReplyShape::Segmented) {
            assert!(
                stated.is_none(),
                "a value the build's domain leaves out is refused"
            );
            return;
        }
        let mut cfg = stated.expect("the build's domain holds the value");
        let mut peer = Peer::on(streams.open_listening(&world, &mut cfg));
        world.close_keeping(&mut peer.session);
        assert_ne!(peer.serve_on(SUFFIX), Z_OK, "the session is closed");
        let one = frame(1);
        let cache = zext_replay_publisher_loan(&peer.cache);
        assert_eq!(
            zext_replay_publisher_put(
                cache,
                0,
                1,
                one.as_ptr(),
                one.len(),
                ZEXT_REPLAY_SEND_EVENT,
                std::ptr::null_mut(),
            ),
            Z_EINVAL
        );
        let mut counts: zext_replay_publisher_counts_t = std::mem::zeroed();
        counts.struct_size = std::mem::size_of::<zext_replay_publisher_counts_t>();
        assert_eq!(zext_replay_publisher_get_counts(cache, &mut counts), Z_OK);
        assert_eq!(counts.recorded, 0);
        zext_replay_publisher_drop(zext_replay_publisher_move(&mut peer.cache));
        z_undeclare_publisher(z_publisher_move(&mut peer.publisher));
        World::release(peer.session);
    }
}

/// The publisher's door makes the key it serves on of the caller's key and suffix, and judges it
/// there: one a zenoh-pico peer's canonizer stops on is in canon form and is served, as zenoh-pico
/// declares it, and one not in canon form is refused with `Z_EINVAL`. Turned red by a door, or a
/// session, that judges a key for a zenoh-pico peer's sake.
#[test]
fn the_publisher_door_serves_on_any_key_in_canon_form() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: one session of this library, finished before the world ends.
    unsafe {
        let peer = Peer::on(streams.open_listening(&world, &mut config()));
        assert_eq!(peer.serve_on(c"//a"), Z_EINVAL);
        assert_eq!(peer.serve_on(c"/**/a/*"), Z_OK);
        peer.finish(&world);
    }
}
