// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An answer of the replay cache longer than its link takes while the query's callback runs: it
//! goes on as the link takes more, and a final says the answer is whole. The link to the asker
//! takes as many writes as the test gives it room for (`Streams::give_room`), so where the answer
//! stands is the test's, on every host.

use std::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use wz_capi_pico::replay_publisher::*;
use wz_capi_pico::{
    z_bytes_to_slice, z_closure_reply, z_closure_reply_move, z_get, z_get_options_default,
    z_get_options_t, z_loaned_reply_t, z_owned_config_t, z_owned_slice_t,
    z_query_consolidation_none, z_reply_is_ok, z_reply_ok, z_sample_payload, z_session_loan,
    z_slice_data, z_slice_drop, z_slice_len, z_slice_loan, z_slice_move, z_view_keyexpr_loan,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_session_core::policy::{ReplayReplyShape, SessionPolicy};

use super::{config, view, Peer, SUFFIX};
use crate::streams::Streams;
use crate::world::{Node, World};

/// [`super::KEY`] followed by [`SUFFIX`].
const ASKED: &CStr = c"demo/replay/one/replay-ask";
const DEPTH: u32 = 8;
const INSTANCES: u32 = 4;
/// The frames a full cache holds, more than a batch of a link and the replies a session holds for it.
const FRAMES: usize = (DEPTH * INSTANCES) as usize;
/// A frame's bytes: more than a session holds back for a link, and no more than the asker rejoins
/// of the fragments of one reply.
const FRAME_BYTES: usize = {
    let rejoined = wz_session_core::caps::PICO_FRAG_MAX_BYTES - 1_000;
    if rejoined < 16_000 {
        rejoined
    } else {
        16_000
    }
};

/// The parent file's profile of pieces, for frames as long as two bytes count.
const LONG_SEGMENTS: &str = r#"{"name":"replay-door-long","segments":{"fields":[
  {"name":"mark","bytes":1,"equals":"0x7E"},
  {"name":"source","bytes":2},
  {"name":"seq","bytes":2},
  {"name":"whole","bytes":2},
  {"name":"pos","bytes":2}],
  "stream":["source"],"transfer":"seq","total":"whole","offset":"pos","total_max":65535}}"#;
/// The bytes a piece has before its chunk.
const PIECE_HEADER: usize = 9;
const CHUNK: usize = FRAME_BYTES / 4;

/// The bytes of the `at`th frame recorded.
fn long_frame(at: usize) -> Vec<u8> {
    let mut bytes = vec![at as u8 ^ 0x5c; FRAME_BYTES];
    bytes[..8].copy_from_slice(&(at as u64).to_le_bytes());
    bytes
}

/// The frames `at` counts, one behind the other: what an answer of them hands on.
fn joined(at: std::ops::Range<usize>) -> Vec<u8> {
    at.flat_map(long_frame).collect()
}

/// Which frames `bytes` hold, one behind the other, by the count each begins with, and what is left
/// of a frame at their end: what a failure says of an answer.
fn frames_in(bytes: &[u8]) -> (Vec<u64>, usize) {
    let (frames, left) = bytes.as_chunks::<FRAME_BYTES>();
    let counts = frames
        .iter()
        .map(|frame| u64::from_le_bytes(frame[..8].try_into().expect("8 bytes")));
    (counts.collect(), left.len())
}

/// What a get was handed.
#[derive(Default)]
struct Asked {
    /// The frames' bytes, in the order they came.
    bytes: Vec<u8>,
    errors: usize,
    /// Replies that came behind an error.
    past_error: usize,
    done: bool,
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    let mut asked = (*context.cast_const().cast::<Mutex<Asked>>())
        .lock()
        .unwrap();
    if !z_reply_is_ok(reply) {
        asked.errors += 1;
        return;
    }
    if asked.errors > 0 {
        asked.past_error += 1;
    }
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    let copied = z_bytes_to_slice(z_sample_payload(z_reply_ok(reply)), &mut slice);
    assert_eq!(copied, Z_OK);
    let loan = z_slice_loan(&slice);
    let bytes = std::slice::from_raw_parts(z_slice_data(loan), z_slice_len(loan));
    let header = match SessionPolicy::from_build().replay_reply_shape() {
        ReplayReplyShape::FramePerSample => 0,
        ReplayReplyShape::Segmented => PIECE_HEADER,
    };
    asked.bytes.extend_from_slice(&bytes[header..]);
    z_slice_drop(z_slice_move(&mut slice));
}

unsafe extern "C" fn on_done(context: *mut c_void) {
    let asked = Arc::from_raw(context.cast_const().cast::<Mutex<Asked>>());
    asked.lock().unwrap().done = true;
}

/// Ask the cache from `session`, for longer than every wait below: a get that ends ends by its
/// final.
unsafe fn ask(session: &Node) -> Arc<Mutex<Asked>> {
    let asked: Arc<Mutex<Asked>> = Arc::default();
    let mut closure = std::mem::zeroed();
    let context = Arc::into_raw(Arc::clone(&asked)).cast_mut().cast();
    assert_eq!(
        z_closure_reply(&mut closure, Some(on_reply), Some(on_done), context),
        Z_OK
    );
    let key = view(ASKED);
    let mut options: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut options);
    options.timeout_ms = 600_000;
    options.consolidation = z_query_consolidation_none();
    assert_eq!(
        z_get(
            z_session_loan(&**session),
            z_view_keyexpr_loan(&key),
            std::ptr::null(),
            z_closure_reply_move(&mut closure),
            &mut options,
        ),
        Z_OK
    );
    asked
}

/// Two sessions that ask, each over a link of its own to a peer whose full cache answers them, and
/// the index of the peer's transport. What the second asks reaches the cache while the first's link
/// is full, whose own next query is read once the answer on it went.
struct Pair {
    world: World,
    streams: Arc<Streams>,
    asker: Node,
    other: Node,
    peer: Peer,
    answers: usize,
}

impl Pair {
    unsafe fn new() -> Self {
        Self::serving(&mut config())
    }

    /// [`Self::new`] whose answering session opens from `cfg`.
    unsafe fn serving(cfg: &mut z_owned_config_t) -> Self {
        let world = World::new();
        let streams = Streams::new();
        let answers = streams.next_session();
        let serving = streams.open_listening(&world, cfg);
        // A client dials its node again once the link to it is lost.
        let dials = [
            (Z_CONFIG_MODE_KEY, c"client"),
            (Z_CONFIG_CONNECT_KEY, Streams::LOCATOR),
        ];
        let [asker, other] = [(); 2].map(|()| {
            let asker = streams.open_with(&world, &mut config(), &dials);
            asker.expect("an asker opens")
        });
        world.until("both links to come up", || world.faces_up(&serving) == 2);
        let peer = Peer::shaped(serving, DEPTH, INSTANCES, FRAME_BYTES);
        let pair = Self {
            world,
            streams,
            asker,
            other,
            peer,
            answers,
        };
        for at in 0..FRAMES {
            pair.record(at);
        }
        let served = pair.peer.serve_as(SUFFIX, LONG_SEGMENTS, CHUNK);
        assert_eq!(served, Z_OK);
        pair.world.for_ms(100);
        pair
    }

    /// Record the `at`th frame, on the instances in turn.
    unsafe fn record(&self, at: usize) {
        let bytes = long_frame(at);
        assert_eq!(
            zext_replay_publisher_record(
                zext_replay_publisher_loan(&self.peer.cache),
                at % INSTANCES as usize,
                at as u64 * 10,
                bytes.as_ptr(),
                bytes.len(),
            ),
            Z_OK
        );
    }

    unsafe fn phase(&self) -> u8 {
        zext_replay_publisher_get_phase(zext_replay_publisher_loan(&self.peer.cache))
    }

    /// What the cache counted.
    unsafe fn counts(&self) -> zext_replay_publisher_counts_t {
        let mut counts = zext_replay_publisher_counts_t::default();
        assert_eq!(
            zext_replay_publisher_get_counts(
                zext_replay_publisher_loan(&self.peer.cache),
                &mut counts
            ),
            Z_OK
        );
        counts
    }

    /// Ask for the full cache over links that have room, and read the whole of it.
    unsafe fn is_answered_whole(&self) {
        let asked = ask(&self.asker);
        self.world
            .until("the next answer", || asked.lock().unwrap().done);
        let asked = asked.lock().unwrap();
        assert_eq!(asked.errors, 0);
        assert!(
            asked.bytes == joined(0..FRAMES),
            "every frame, in order: {:?}",
            frames_in(&asked.bytes)
        );
    }

    /// Lose the links, and wait until the askers dialled them again.
    unsafe fn lose_the_links(&self) {
        self.streams.lose();
        self.streams.give_room(self.answers, None);
        self.until_over();
        self.world.until("the link to be up again", || {
            self.world.faces_up(&self.asker) == 1 && self.world.faces_up(&self.peer.session) == 2
        });
        self.world.for_ms(100);
    }

    unsafe fn until_over(&self) {
        self.world.until("the answer to be over", || {
            self.phase() == ZEXT_REPLAY_SERVING_IDLE
        });
    }

    /// Ask, the answers' link taking `sends` writes more, until the answer has begun and the link
    /// has no room for the rest.
    unsafe fn ask_with_room_for(&self, sends: usize) -> Arc<Mutex<Asked>> {
        self.streams.give_room(self.answers, Some(sends));
        let refused = self.streams.refused_for_room();
        let asked = ask(&self.asker);
        self.world.for_ms(100);
        let refused = self.streams.refused_for_room() - refused;
        let told = asked.lock().unwrap();
        assert!(
            self.phase() == ZEXT_REPLAY_SERVING_ANSWERING && refused > 0 && !told.done,
            "CONTROL: the answer filled its link: phase {}, {refused} sends refused, {} bytes and {} \
             errors told, over {}",
            self.phase(),
            told.bytes.len(),
            told.errors,
            told.done
        );
        drop(told);
        asked
    }

    /// Give the answers' link room for one write a turn until `done` holds.
    fn trickle(&self, what: &str, done: impl Fn() -> bool) {
        self.world.until(what, || {
            self.streams.give_room(self.answers, Some(1));
            done()
        });
        self.streams.give_room(self.answers, None);
    }

    unsafe fn finish(self) {
        self.peer.finish(&self.world);
        self.world.close(self.asker);
        self.world.close(self.other);
    }
}

/// An answer of more frames than its link and its session take in the callback reaches its asker
/// whole and in order, its final behind the last of it. The CONTROL is the turns the link takes
/// nothing in: the asker has less than the whole then, and its get is not over. Turned red by a
/// cache that ends its answer at the first reply refused, one that sends the refused frame again
/// from its start or skips it, or one that goes on once and no more.
#[test]
fn a_long_answer_goes_on_past_its_callback_and_its_final_comes_last() {
    let _program = crate::programs::admit();
    // SAFETY: fresh sessions and handles, let go of before the test ends.
    unsafe {
        let pair = Pair::new();
        let asked = pair.ask_with_room_for(2);
        pair.world.for_ms(100);
        {
            let asked = asked.lock().unwrap();
            assert!(
                asked.bytes.len() < FRAMES * FRAME_BYTES && !asked.done,
                "CONTROL: a part of the answer, and no final"
            );
        }
        pair.trickle("the whole answer", || asked.lock().unwrap().done);
        {
            let asked = asked.lock().unwrap();
            assert_eq!(asked.errors, 0);
            assert!(
                asked.bytes == joined(0..FRAMES),
                "every frame, in order: {:?}",
                frames_in(&asked.bytes)
            );
        }
        pair.until_over();
        assert_eq!(pair.counts().answers_short, 0);
        pair.finish();
    }
}

/// Queries that come while an answer goes on are answered after it, in the order they came and each
/// whole, of the cache as it is at its turn: a frame recorded meanwhile is in theirs and not in the
/// first's. The CONTROL is the first answer. Turned red by a snapshot taken over the answer under
/// way, a query that waits left unanswered, or a line served from its other end.
#[test]
fn queries_that_come_while_a_long_answer_goes_on_wait_for_their_turn() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let pair = Pair::new();
        let first = pair.ask_with_room_for(2);
        let second = ask(&pair.other);
        pair.world.for_ms(50);
        let third = ask(&pair.asker);
        pair.world.for_ms(50);
        pair.record(FRAMES);
        let came = |asked: &Mutex<Asked>| asked.lock().unwrap().bytes.len();
        // One write a turn is taken, on either link, so what came is what was sent till then.
        pair.trickle("the first answer", || came(&first) >= FRAMES * FRAME_BYTES);
        assert!(first.lock().unwrap().bytes == joined(0..FRAMES), "CONTROL");
        assert_eq!(came(&second), 0, "the second is behind the first");
        pair.trickle("the second answer", || {
            came(&second) >= FRAMES * FRAME_BYTES
        });
        assert_eq!(came(&third), 0, "the third is behind the second");
        pair.trickle("the three finals", || {
            let mut asked = [&first, &second, &third].into_iter();
            asked.all(|asked| asked.lock().unwrap().done)
        });
        // The oldest frame of the first instance gave its place to the new one.
        let ring = joined(1..FRAMES + 1);
        for asked in [&second, &third] {
            let asked = asked.lock().unwrap();
            assert_eq!(asked.errors, 0);
            assert!(asked.bytes == ring, "the ring as it was at its turn");
        }
        pair.finish();
    }
}

/// A cache dropped while its answer goes on, and while a query waits behind it, tells both askers an
/// error before their finals and reads nothing more of the program's storage, which the test writes
/// over. The CONTROL is what came before the error: whole frames of the answer and not all of them.
/// Turned red by a final alone behind a part of the answer, or a frame read out of the storage after
/// the drop.
#[test]
fn an_answer_whose_cache_is_dropped_ends_with_an_error_before_its_final() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above; the storage is the program's once the cache is dropped.
    unsafe {
        let mut pair = Pair::new();
        let first = pair.ask_with_room_for(2);
        let second = ask(&pair.other);
        pair.world.for_ms(50);
        zext_replay_publisher_drop(zext_replay_publisher_move(&mut pair.peer.cache));
        pair.peer._storage.fill(0xee);
        pair.trickle("both gets to end", || {
            [&first, &second]
                .iter()
                .all(|asked| asked.lock().unwrap().done)
        });
        let told = [&first, &second].map(|asked| {
            let asked = asked.lock().unwrap();
            (asked.errors, asked.past_error)
        });
        assert_eq!(told, [(1, 0); 2], "an error each, last");
        for (asked, some) in [(&first, true), (&second, false)] {
            let asked = asked.lock().unwrap();
            assert_eq!(
                !asked.bytes.is_empty(),
                some,
                "{:?}",
                frames_in(&asked.bytes)
            );
            assert!(
                asked.bytes.len() < FRAMES * FRAME_BYTES
                    && joined(0..FRAMES).starts_with(&asked.bytes),
                "CONTROL: a part of the answer"
            );
        }
        pair.finish();
    }
}

/// An answer whose link is lost under way ends, so the next query, over the link dialled again, is
/// answered whole, and is counted as short. The CONTROL is the answer under way before the loss.
/// Turned red by a turn no one gives back, or a cut answer counted as any other.
#[test]
fn an_answer_whose_link_is_lost_gives_the_next_query_its_turn() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let pair = Pair::new();
        let _lost = pair.ask_with_room_for(2);
        pair.lose_the_links();
        assert_eq!(pair.counts().answers_short, 1);
        pair.is_answered_whole();
        assert_eq!(pair.counts().answers_short, 1);
        pair.finish();
    }
}

/// An answer over a link that takes its bytes slowly and never stops for as long as a send waits is
/// whole, however long it takes: every frame once and in order, and no error. The CONTROL is that it
/// took longer than three such waits. Turned red by a wait that counts from the first reply the link
/// had no room for, whatever it took since.
#[test]
fn an_answer_over_a_link_that_takes_it_slowly_is_whole() {
    /// Between two writes the link takes.
    const EACH_MS: u64 = 900;
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let pair = Pair::new();
        let asked = pair.ask_with_room_for(2);
        let mut slow_ms = 0;
        while slow_ms < 3 * FULL_MS {
            pair.streams.give_room(pair.answers, Some(1));
            pair.world.for_ms(EACH_MS);
            slow_ms += EACH_MS;
            assert!(!asked.lock().unwrap().done, "CONTROL: at {slow_ms} ms");
        }
        pair.streams.give_room(pair.answers, None);
        pair.world
            .until("the whole answer", || asked.lock().unwrap().done);
        {
            let asked = asked.lock().unwrap();
            assert_eq!(asked.errors, 0);
            assert!(
                asked.bytes == joined(0..FRAMES),
                "every frame, in order: {:?}",
                frames_in(&asked.bytes)
            );
        }
        pair.until_over();
        assert_eq!(pair.counts().answers_short, 0);
        pair.finish();
    }
}

/// Past the five seconds a send waits for room, and short of the asker's lease.
const FULL_MS: u64 = 6_000;

/// An answer cut by a link that takes nothing for longer than a send waits ends with an error and
/// then its final once the link has room, and is counted; the next one is whole. The CONTROL is the
/// time the link takes nothing in: nothing is told. Turned red by a final that says a part is the
/// whole, by one that never comes though the link lives, or by an answer cut and not counted.
#[test]
fn an_answer_cut_for_want_of_room_ends_with_an_error_once_there_is_room() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let pair = Pair::new();
        let asked = pair.ask_with_room_for(2);
        pair.world.for_ms(FULL_MS);
        {
            let asked = asked.lock().unwrap();
            assert_eq!((asked.errors, asked.done), (0, false), "CONTROL");
        }
        pair.trickle("the cut answer to end", || asked.lock().unwrap().done);
        {
            let asked = asked.lock().unwrap();
            assert_eq!((asked.errors, asked.past_error), (1, 0), "an error, last");
            assert!(
                asked.bytes.len() < FRAMES * FRAME_BYTES
                    && joined(0..FRAMES).starts_with(&asked.bytes),
                "CONTROL: a part of the answer: {:?}",
                frames_in(&asked.bytes)
            );
        }
        pair.until_over();
        assert_eq!(pair.counts().answers_short, 1);
        pair.is_answered_whole();
        pair.until_over();
        let counts = pair.counts();
        assert_eq!((counts.answers, counts.answers_short), (2, 1));
        pair.finish();
    }
}

/// An answer cut on a link that never has room again has no final, and is over and counted as that
/// link is lost; the next one, over the link dialled again, is whole. Turned red by a debt that
/// outlives its link, or by a cut the cache tells no one of.
#[test]
fn an_answer_cut_on_a_link_that_ends_is_counted_and_ends_with_it() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let pair = Pair::new();
        let asked = pair.ask_with_room_for(2);
        pair.world.for_ms(FULL_MS);
        assert_eq!(asked.lock().unwrap().errors, 0, "CONTROL: nothing is told");
        pair.lose_the_links();
        assert_eq!(pair.counts().answers_short, 1);
        pair.is_answered_whole();
        assert_eq!(pair.counts().answers_short, 1);
        pair.finish();
    }
}

/// What the cache holds while it answers, on a link that then has no room for it.
#[cfg(feature = "config-policy")]
mod held {
    use super::*;
    use crate::files::replay_cache_doors::{config_under, KEY};
    use wz_capi_pico::{
        z_closure_sample, z_closure_sample_move, z_config_drop, z_config_move,
        z_declare_subscriber, z_loaned_sample_t, z_owned_subscriber_t, z_publisher_move,
        z_subscriber_move, z_undeclare_publisher, z_undeclare_subscriber,
    };
    use wz_session_core::policy::ReplayServeHoldsSends;
    use wz_session_core::policy_binding::PolicyValue;

    /// How many frames are held; the cache queues half its depth.
    const HELD: usize = DEPTH as usize / 2 - 1;

    /// Live samples, their frames' bytes one behind the other.
    type Live = Mutex<Vec<u8>>;

    unsafe extern "C" fn on_live(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        assert_eq!(z_bytes_to_slice(z_sample_payload(sample), &mut slice), Z_OK);
        let loan = z_slice_loan(&slice);
        let bytes = std::slice::from_raw_parts(z_slice_data(loan), z_slice_len(loan));
        let header = match SessionPolicy::from_build().replay_reply_shape() {
            ReplayReplyShape::FramePerSample => 0,
            ReplayReplyShape::Segmented => PIECE_HEADER,
        };
        let live = &*context.cast_const().cast::<Live>();
        live.lock().unwrap().extend_from_slice(&bytes[header..]);
        z_slice_drop(z_slice_move(&mut slice));
    }

    unsafe extern "C" fn on_live_drop(context: *mut c_void) {
        drop(Arc::from_raw(context.cast_const().cast::<Live>()));
    }

    /// A config whose sessions hold sends while an answer is served; `None` where the build's domain
    /// refuses the policy.
    unsafe fn holding() -> Option<z_owned_config_t> {
        config_under(&[(c"replay-serve-holds-sends", c"on")])
    }

    /// Whether this build's sessions can hold sends: one whose domain leaves the value out refuses a
    /// config that states it, and has no frame that waits.
    unsafe fn sends_are_held() -> bool {
        let held = ReplayServeHoldsSends::DOMAIN.contains(ReplayServeHoldsSends::On);
        let mut stated = holding();
        assert_eq!(
            stated.is_some(),
            held,
            "the config takes what the domain holds"
        );
        if let Some(cfg) = &mut stated {
            z_config_drop(z_config_move(cfg));
        }
        held
    }

    /// A pair whose second asker takes the live frames, and whose cache held [`HELD`] frames for an
    /// answer whose final is gone, the links having no room for the first of them.
    struct Waiting {
        pair: Pair,
        subscriber: z_owned_subscriber_t,
        live: Arc<Live>,
        asked: Arc<Mutex<Asked>>,
    }

    impl Waiting {
        /// In a build whose sessions can hold sends ([`sends_are_held`]).
        unsafe fn new() -> Self {
            let mut cfg = holding().expect("the build's domain holds the value");
            let pair = Pair::serving(&mut cfg);
            let live: Arc<Live> = Arc::default();
            let mut closure = std::mem::zeroed();
            let context = Arc::into_raw(Arc::clone(&live)).cast_mut().cast();
            assert_eq!(
                z_closure_sample(&mut closure, Some(on_live), Some(on_live_drop), context),
                Z_OK
            );
            let key = view(KEY);
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*pair.other),
                    &mut subscriber,
                    z_view_keyexpr_loan(&key),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            pair.world.for_ms(100);
            let asked = pair.ask_with_room_for(2);
            let waiting = Self {
                pair,
                subscriber,
                live,
                asked,
            };
            for at in 0..HELD {
                assert_eq!(waiting.put(at), ZEXT_REPLAY_DEFERRED, "CONTROL: held");
            }
            let pair = &waiting.pair;
            pair.world.until("the answer to end", || {
                let releasing = pair.phase() == ZEXT_REPLAY_SERVING_RELEASING;
                pair.streams
                    .give_room(pair.answers, Some(usize::from(!releasing)));
                releasing
            });
            pair.world.for_ms(100);
            assert_eq!(pair.phase(), ZEXT_REPLAY_SERVING_RELEASING, "it waits");
            assert!(waiting.live.lock().unwrap().len() < HELD * FRAME_BYTES);
            waiting
        }

        /// Put the `at`th frame past those of the full cache, an event; what it was told.
        unsafe fn put(&self, at: usize) -> u8 {
            let at = FRAMES + at;
            let bytes = long_frame(at);
            let mut dispatch = u8::MAX;
            assert_eq!(
                zext_replay_publisher_put(
                    zext_replay_publisher_loan(&self.pair.peer.cache),
                    at % INSTANCES as usize,
                    at as u64 * 10,
                    bytes.as_ptr(),
                    bytes.len(),
                    ZEXT_REPLAY_SEND_EVENT,
                    &mut dispatch,
                ),
                Z_OK
            );
            dispatch
        }

        /// The held events the cache gave up.
        unsafe fn given_up(&self) -> usize {
            let counts = self.pair.counts();
            assert_eq!(counts.periodic_replaced, 0);
            usize::try_from(counts.deferred_overwritten).expect("a count of the test")
        }

        /// The whole live frames that came, counted on from the full cache's last.
        fn live_frames(&self) -> Vec<usize> {
            let live = self.live.lock().unwrap();
            let (frames, _) = frames_in(&live);
            frames.iter().map(|&at| at as usize - FRAMES).collect()
        }

        unsafe fn finish(mut self) {
            z_undeclare_subscriber(z_subscriber_move(&mut self.subscriber));
            self.pair.finish();
        }
    }

    /// Frames held while the cache answered go out as their link has room, in order, and one put
    /// while the first of them waits goes behind them; none is given up. The CONTROL is the answer,
    /// whole. Turned red by a held frame dropped where the link has no room as the answer ends, or by
    /// a later put that passes it.
    #[test]
    fn frames_held_for_an_answer_wait_for_room_and_no_later_put_passes_them() {
        let _program = crate::programs::admit();
        // SAFETY: fresh sessions and handles, let go of before the test ends.
        unsafe {
            if !sends_are_held() {
                return;
            }
            let waiting = Waiting::new();
            assert_eq!(waiting.put(HELD), ZEXT_REPLAY_DEFERRED, "behind them");
            let pair = &waiting.pair;
            pair.trickle("what was held", || pair.phase() == ZEXT_REPLAY_SERVING_IDLE);
            pair.world.for_ms(100);
            assert_eq!(waiting.live_frames(), (0..=HELD).collect::<Vec<_>>());
            assert!(*waiting.live.lock().unwrap() == joined(FRAMES..FRAMES + HELD + 1));
            assert_eq!(waiting.given_up(), 0);
            let asked = waiting.asked.lock().unwrap();
            assert!(asked.done && asked.errors == 0 && asked.bytes == joined(0..FRAMES));
            drop(asked);
            waiting.finish();
        }
    }

    /// A link that has no room for longer than an answer waits for one still takes what was held once
    /// it has: a held frame has no deadline of its own. The CONTROL is that none went meanwhile.
    /// Turned red by a held frame given up at a send's deadline or at the answer's.
    #[test]
    fn frames_held_past_every_wait_of_a_send_go_out_once_there_is_room() {
        let _program = crate::programs::admit();
        // SAFETY: as the test above.
        unsafe {
            if !sends_are_held() {
                return;
            }
            let waiting = Waiting::new();
            let pair = &waiting.pair;
            let came = waiting.live_frames();
            pair.world.for_ms(FULL_MS);
            assert_eq!(pair.phase(), ZEXT_REPLAY_SERVING_RELEASING, "CONTROL");
            assert_eq!(waiting.live_frames(), came, "CONTROL: none went");
            pair.trickle("what was held", || pair.phase() == ZEXT_REPLAY_SERVING_IDLE);
            pair.world.for_ms(100);
            assert_eq!(waiting.live_frames(), (0..HELD).collect::<Vec<_>>());
            assert_eq!(waiting.given_up(), 0);
            waiting.finish();
        }
    }

    /// The links lost while a held frame waits for them end the wait: each held frame then goes as a
    /// put of that moment does, and one that no link takes is counted. Turned red by a release that
    /// waits for a link that is gone, or a frame neither sent nor counted.
    #[test]
    fn held_frames_whose_link_is_lost_are_sent_on_or_counted() {
        let _program = crate::programs::admit();
        // SAFETY: as the test above.
        unsafe {
            if !sends_are_held() {
                return;
            }
            let waiting = Waiting::new();
            let pair = &waiting.pair;
            let came = waiting.live_frames().len();
            pair.streams.lose();
            pair.streams.give_room(pair.answers, None);
            pair.world.until("the release to end", || {
                pair.phase() == ZEXT_REPLAY_SERVING_IDLE
            });
            pair.world.until("the links to be up again", || {
                pair.world.faces_up(&pair.peer.session) == 2
            });
            pair.world.for_ms(100);
            let live = waiting.live_frames();
            assert!(live.is_sorted() && live.len() >= came);
            assert_eq!(live.len() + waiting.given_up(), HELD);
            waiting.finish();
        }
    }

    /// A session closed while held frames wait counts each that did not go, and the cache says so
    /// after the close. Turned red by a frame lost as its session closes with nothing told of it.
    #[test]
    fn held_frames_are_counted_as_their_session_closes() {
        let _program = crate::programs::admit();
        // SAFETY: as the test above; the cache is dropped before the session it was made on.
        unsafe {
            if !sends_are_held() {
                return;
            }
            let mut waiting = Waiting::new();
            let Waiting { pair, .. } = &mut waiting;
            assert_eq!(pair.world.close_keeping(&mut pair.peer.session), Z_OK);
            assert_eq!(pair.phase(), ZEXT_REPLAY_SERVING_IDLE);
            pair.world.for_ms(100);
            assert_eq!(waiting.live_frames().len() + waiting.given_up(), HELD);
            let Waiting {
                pair,
                mut subscriber,
                ..
            } = waiting;
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            let mut peer = pair.peer;
            zext_replay_publisher_drop(zext_replay_publisher_move(&mut peer.cache));
            z_undeclare_publisher(z_publisher_move(&mut peer.publisher));
            World::release(peer.session);
            pair.world.close(pair.asker);
            pair.world.close(pair.other);
        }
    }
}
