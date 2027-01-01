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

/// The bytes a sample has before those of its frame.
fn header() -> usize {
    match SessionPolicy::from_build().replay_reply_shape() {
        ReplayReplyShape::FramePerSample => 0,
        ReplayReplyShape::Segmented => PIECE_HEADER,
    }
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
    asked.bytes.extend_from_slice(&bytes[header()..]);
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
/// the indexes of the peer's transport and of the first asker's.
struct Pair {
    world: World,
    streams: Arc<Streams>,
    asker: Node,
    other: Node,
    peer: Peer,
    answers: usize,
    asks: usize,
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
        let asks = streams.next_session();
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
            asks,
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
        super::publisher_phase(zext_replay_publisher_loan(&self.peer.cache))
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
        self.streams.stop_reading(self.answers, self.asks, false);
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

    /// [`Self::ask_with_room_for`], the link taking one write more a turn until the asker was handed
    /// a frame, and none from there on: how many writes a frame takes is the build's limits' to say.
    unsafe fn ask_until_a_frame_came(&self) -> Arc<Mutex<Asked>> {
        let asked = self.ask_with_room_for(1);
        self.world.until("a frame of the answer", || {
            let came = !asked.lock().unwrap().bytes.is_empty();
            self.streams
                .give_room(self.answers, Some(usize::from(!came)));
            came
        });
        assert!(
            self.phase() == ZEXT_REPLAY_SERVING_ANSWERING && !asked.lock().unwrap().done,
            "CONTROL: the answer goes on"
        );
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

/// A peer that stops reading holds up its own answers and no other's: what another asks meanwhile is
/// answered whole, in the time it took with nobody stopped, of the rings as they stand then. Once
/// it reads again both of its answers are whole, each with its final: the first of the rings as they
/// stood when it began, though half of its frames were replaced since, and the second, whose query
/// its link kept behind the first's answer, as they stand by then. The CONTROL is that its link had
/// no room and it was told neither end. Turned red by one place that every answer waits for in its
/// turn, by a frame replaced before the stopped answer sent it, or by an answer that never goes on.
#[test]
fn a_peer_that_stops_reading_holds_up_its_own_answers_alone() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let pair = Pair::new();
        // How long an answer to the other took, whole, of the frames `at` counts.
        let took = |at: std::ops::Range<usize>| {
            let from = pair.world.now_ms();
            let asked = ask(&pair.other);
            pair.world
                .until("the other's answer", || asked.lock().unwrap().done);
            let asked = asked.lock().unwrap();
            assert_eq!(asked.errors, 0);
            assert!(asked.bytes == joined(at), "{:?}", frames_in(&asked.bytes));
            pair.world.now_ms() - from
        };
        let alone = took(0..FRAMES);
        pair.streams.stop_reading(pair.answers, pair.asks, true);
        let refused = pair.streams.refused_for_room();
        let stopped = [(); 2].map(|()| ask(&pair.asker));
        pair.world.for_ms(100);
        assert!(pair.streams.refused_for_room() > refused, "CONTROL");
        let ended = |asked: &Arc<Mutex<Asked>>| asked.lock().unwrap().done;
        assert_eq!(took(0..FRAMES), alone, "as with nobody stopped");
        for at in FRAMES..FRAMES + FRAMES / 2 {
            pair.record(at);
        }
        assert_eq!(took(FRAMES / 2..FRAMES + FRAMES / 2), alone);
        assert!(!stopped.iter().any(ended), "CONTROL: it still waits");
        pair.streams.stop_reading(pair.answers, pair.asks, false);
        pair.world
            .until("both of its answers", || stopped.iter().all(ended));
        for (asked, first) in stopped.iter().zip([0, FRAMES / 2]) {
            let asked = asked.lock().unwrap();
            assert_eq!(asked.errors, 0);
            assert!(
                asked.bytes == joined(first..first + FRAMES),
                "{:?}",
                frames_in(&asked.bytes)
            );
        }
        pair.until_over();
        let counts = pair.counts();
        assert_eq!((counts.answers, counts.answers_short), (5, 0));
        pair.finish();
    }
}

/// Every query is answered whole, with no error, where more come at once than the cache answers at
/// once: one that finds no place begins once another's is free. So where the two peers that ask read
/// all along, and where they stopped reading, so the queries behind the first of each came in one go
/// and none of those answers is over before the last of its peer began. Each has the frames of the
/// rings as they stood when it began: the first of each peer none of those recorded meanwhile, every
/// other them all. The CONTROL is that the peers that stopped were told no end. Turned red by a query
/// answered with an error alone for want of a place, or by one that waits for a place nobody gives it.
#[test]
fn more_queries_at_once_than_a_cache_answers_at_once_are_each_answered_whole() {
    /// As many as a session of the build has under way.
    const EACH: usize = 20;
    const { assert!(2 * EACH > wz_session_core::replay_publisher::MOST_ANSWERS) };
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        for stopped in [false, true] {
            let pair = Pair::new();
            let stop = |stopped| {
                for to in [pair.asks, pair.asks + 1] {
                    pair.streams.stop_reading(pair.answers, to, stopped);
                }
            };
            stop(stopped);
            let asked: Vec<_> = (0..EACH)
                .flat_map(|_| [ask(&pair.asker), ask(&pair.other)])
                .collect();
            let ended = |asked: &Arc<Mutex<Asked>>| asked.lock().unwrap().done;
            let mut later = 0..FRAMES;
            if stopped {
                pair.world.for_ms(100);
                assert!(!asked.iter().any(ended), "CONTROL: none is over");
                for at in FRAMES..FRAMES + FRAMES / 2 {
                    pair.record(at);
                }
                later = FRAMES / 2..FRAMES + FRAMES / 2;
                stop(false);
            }
            pair.world.until("every answer", || asked.iter().all(ended));
            let errors: Vec<_> = asked
                .iter()
                .map(|asked| asked.lock().unwrap().errors)
                .collect();
            assert_eq!(errors, [0; 2 * EACH], "stopped: {stopped}");
            for (at, asked) in asked.iter().enumerate() {
                let asked = asked.lock().unwrap();
                let whole = if at < 2 { 0..FRAMES } else { later.clone() };
                assert!(
                    asked.bytes == joined(whole),
                    "query {at}, stopped: {stopped}: {:?}",
                    frames_in(&asked.bytes)
                );
            }
            pair.until_over();
            let counts = pair.counts();
            assert_eq!((counts.answers, counts.answers_short), (2 * EACH as u64, 0));
            pair.finish();
        }
    }
}

/// A cache dropped while the answers to two askers go on tells both an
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
        let first = pair.ask_until_a_frame_came();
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
        assert!(!first.lock().unwrap().bytes.is_empty(), "CONTROL: it began");
        for asked in [&first, &second] {
            let asked = asked.lock().unwrap();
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

/// Past the five seconds a send waits for room, and short of the asker's lease, which hears nothing
/// meanwhile.
const FULL_MS: u64 = 6_000;

/// An answer whose link takes nothing for longer than a send waits is whole once the link has room, and
/// so is the next: no clock cuts an answer whose link lives. The CONTROL is the time the link takes
/// nothing in: nothing is told. Turned red by an answer cut at a send's wait.
#[test]
fn an_answer_waits_for_its_link_as_long_as_that_lives() {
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
        pair.trickle("the answer to end", || asked.lock().unwrap().done);
        {
            let asked = asked.lock().unwrap();
            assert_eq!(asked.errors, 0);
            assert!(
                asked.bytes == joined(0..FRAMES),
                "{:?}",
                frames_in(&asked.bytes)
            );
        }
        pair.until_over();
        pair.is_answered_whole();
        pair.until_over();
        let counts = pair.counts();
        assert_eq!((counts.answers, counts.answers_short), (2, 0));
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

/// What is put while the link of an answer has no room for it.
#[cfg(feature = "config-policy")]
mod held {
    use super::*;
    use crate::files::replay_cache_doors::{config_under, KEY};
    use wz_capi_pico::{
        z_bytes_copy_from_buf, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_declare_subscriber, z_loaned_sample_t, z_owned_subscriber_t, z_publisher_loan,
        z_publisher_move, z_publisher_put, z_put, z_subscriber_move, z_undeclare_publisher,
        z_undeclare_subscriber,
    };
    use wz_session_core::policy::ReplayServeHoldsSends;
    use wz_session_core::policy_binding::PolicyValue;

    /// How many events are held for one link.
    const HELD: usize = DEPTH as usize / 2;
    /// How many frames are put behind an answer that has not ended.
    const PUT: usize = HELD;

    /// What a subscriber was handed.
    #[derive(Default)]
    struct Live {
        /// Its samples' frames, their bytes one behind the other.
        bytes: Vec<u8>,
        /// The get of the same session, and the samples that came before that ended.
        asked: Option<Arc<Mutex<Asked>>>,
        early: usize,
    }

    unsafe extern "C" fn on_live(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        assert_eq!(z_bytes_to_slice(z_sample_payload(sample), &mut slice), Z_OK);
        let loan = z_slice_loan(&slice);
        let bytes = std::slice::from_raw_parts(z_slice_data(loan), z_slice_len(loan));
        let mut live = (*context.cast_const().cast::<Mutex<Live>>())
            .lock()
            .unwrap();
        live.bytes.extend_from_slice(&bytes[header()..]);
        let ended = |asked: &Arc<Mutex<Asked>>| asked.lock().unwrap().done;
        live.early += usize::from(!live.asked.as_ref().is_none_or(ended));
        z_slice_drop(z_slice_move(&mut slice));
    }

    unsafe extern "C" fn on_live_drop(context: *mut c_void) {
        drop(Arc::from_raw(context.cast_const().cast::<Mutex<Live>>()));
    }

    /// Subscribe `session` to the frames as they are put.
    unsafe fn subscribe(session: &Node) -> (z_owned_subscriber_t, Arc<Mutex<Live>>) {
        subscribe_to(session, KEY)
    }

    unsafe fn subscribe_to(session: &Node, key: &CStr) -> (z_owned_subscriber_t, Arc<Mutex<Live>>) {
        let live: Arc<Mutex<Live>> = Arc::default();
        let mut closure = std::mem::zeroed();
        let context = Arc::into_raw(Arc::clone(&live)).cast_mut().cast();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_live), Some(on_live_drop), context),
            Z_OK
        );
        let key = view(key);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&**session),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        (subscriber, live)
    }

    /// A config whose sessions hold the sends while an answer is served, or do not: `None` where the
    /// build's domain leaves that value of the policy out, which refuses a config that states it.
    unsafe fn holding(holds: bool) -> Option<z_owned_config_t> {
        let (value, stated) = if holds {
            (ReplayServeHoldsSends::On, c"on")
        } else {
            (ReplayServeHoldsSends::Off, c"off")
        };
        let cfg = config_under(&[(c"replay-serve-holds-sends", stated)]);
        assert_eq!(
            cfg.is_some(),
            ReplayServeHoldsSends::DOMAIN.contains(value),
            "the config takes what the domain holds"
        );
        cfg
    }

    /// A pair whose askers both take the live frames, the first asked by `asked` over a link that it
    /// stopped reading before the answer was through.
    struct Stopped {
        pair: Pair,
        subscribers: [z_owned_subscriber_t; 2],
        /// What came live to the one that stopped, and to the other.
        live: [Arc<Mutex<Live>>; 2],
        asked: Arc<Mutex<Asked>>,
        /// Whether the sends are held for an answer.
        holds: bool,
    }

    impl Stopped {
        /// Under the value `holds` of the policy; `None` in a build that has no such value.
        unsafe fn new(holds: bool) -> Option<Self> {
            let mut cfg = holding(holds)?;
            let pair = Pair::serving(&mut cfg);
            let [first, second] = [&pair.asker, &pair.other].map(|session| subscribe(session));
            pair.world.for_ms(100);
            pair.stops_reading(true);
            let refused = pair.streams.refused_for_room();
            let asked = ask(&pair.asker);
            first.1.lock().unwrap().asked = Some(Arc::clone(&asked));
            pair.world.for_ms(100);
            assert!(pair.streams.refused_for_room() > refused, "CONTROL");
            assert_eq!(pair.phase(), ZEXT_REPLAY_SERVING_ANSWERING, "CONTROL");
            Some(Self {
                pair,
                subscribers: [first.0, second.0],
                live: [first.1, second.1],
                asked,
                holds,
            })
        }

        /// Put the frames `at` counts past those of the full cache, events: each at once, though a
        /// link takes nothing, and told as held where the sends are.
        unsafe fn put(&self, at: std::ops::Range<usize>) {
            for at in at.map(|at| FRAMES + at) {
                let bytes = long_frame(at);
                let mut dispatch = u8::MAX;
                let from = self.pair.world.now_ms();
                let code = zext_replay_publisher_put(
                    zext_replay_publisher_loan(&self.pair.peer.cache),
                    at % INSTANCES as usize,
                    at as u64 * 10,
                    bytes.as_ptr(),
                    bytes.len(),
                    ZEXT_REPLAY_SEND_EVENT,
                    &mut dispatch,
                );
                assert_eq!(code, Z_OK, "frame {at}, held {}, {dispatch}", self.holds);
                assert_eq!(self.pair.world.now_ms(), from, "it waited for a link");
                self.pair.world.for_ms(10);
                let held = [ZEXT_REPLAY_DEFERRED, ZEXT_REPLAY_DEFERRED_OVERWROTE];
                assert!(if self.holds {
                    held.contains(&dispatch)
                } else {
                    dispatch == ZEXT_REPLAY_SENT
                });
            }
        }

        /// The frames given up that the link was to have.
        unsafe fn given_up(&self) -> usize {
            let counts = self.pair.counts();
            assert_eq!(counts.periodic_replaced, 0);
            usize::try_from(counts.deferred_overwritten).expect("a count of the test")
        }

        /// The whole live frames that came to the one that stopped (0) or the other (1), counted on
        /// from the full cache's last.
        fn live_frames(&self, whose: usize) -> Vec<usize> {
            let live = self.live[whose].lock().unwrap();
            let (frames, left) = frames_in(&live.bytes);
            assert_eq!(left, 0, "a frame came in part");
            frames.iter().map(|&at| at as usize - FRAMES).collect()
        }

        /// The one that stopped reads again, until nothing is owed to it.
        unsafe fn goes_on(&self) {
            self.pair.stops_reading(false);
            self.pair.until_over();
            self.pair.world.for_ms(100);
            assert!(self.asked.lock().unwrap().done);
        }

        /// The answer is whole, and no live frame came before its end where the sends are held.
        fn is_whole_first(&self) {
            let asked = self.asked.lock().unwrap();
            assert_eq!(asked.errors, 0);
            assert!(
                asked.bytes == joined(0..FRAMES),
                "{:?}",
                frames_in(&asked.bytes)
            );
            drop(asked);
            if self.holds {
                assert_eq!(self.live[0].lock().unwrap().early, 0);
            }
        }

        unsafe fn finish(mut self) {
            for subscriber in &mut self.subscribers {
                z_undeclare_subscriber(z_subscriber_move(subscriber));
            }
            self.pair.finish();
        }
    }

    impl Pair {
        /// Whether the first asker reads its link.
        fn stops_reading(&self, stopped: bool) {
            self.streams.stop_reading(self.answers, self.asks, stopped);
        }
    }

    /// The program of each test: once for each value of the policy the build has.
    unsafe fn each(test: impl Fn(Stopped)) {
        for stopped in [true, false].into_iter().filter_map(|on| Stopped::new(on)) {
            test(stopped);
        }
    }

    /// What is recorded and not put while links are answered goes to none of them, and takes no place
    /// from what was put, however much of it there is. The CONTROL is that what is put between goes to
    /// both. Turned red by a record a link is owed.
    #[test]
    fn what_is_recorded_alone_is_sent_to_no_link() {
        let _program = crate::programs::admit();
        // SAFETY: fresh sessions and handles, let go of before the test ends.
        unsafe {
            each(|stopped| {
                let pair = &stopped.pair;
                let beside = ask(&pair.other);
                for at in 0..FRAMES - HELD {
                    pair.record(FRAMES + PUT + at);
                    if at < PUT {
                        stopped.put(at..at + 1);
                    }
                }
                pair.world
                    .until("the other get to end", || beside.lock().unwrap().done);
                stopped.goes_on();
                let put: Vec<_> = (0..PUT).collect();
                assert_eq!(
                    [0, 1].map(|whose| stopped.live_frames(whose)),
                    [put.clone(), put]
                );
                stopped.is_whole_first();
                assert_eq!(stopped.given_up(), 0);
                stopped.finish();
            });
        }
    }

    /// A program that records its frames and puts them itself reaches a peer while that is answered as it
    /// does any other: each frame live, once and in order, a put its link had no room for made again a
    /// turn later. The CONTROL is that the first was refused as the answer went on. Turned red by a put of
    /// the program's own that passes an answered link over, told as sent, or by a record the cache sends
    /// beside it.
    #[test]
    fn a_frame_recorded_and_put_by_its_program_is_live_during_an_answer() {
        /// Less than a batch takes, and as many as fill the cache are more than a session holds back for a
        /// link.
        const FRAME: usize = 1_000;
        const OWN: usize = 10;
        let _program = crate::programs::admit();
        // SAFETY: fresh sessions and handles, let go of before the test ends.
        unsafe {
            for holds in [true, false] {
                let Some(mut cfg) = holding(holds) else {
                    continue;
                };
                let world = World::new();
                let streams = Streams::new();
                let answers = streams.next_session();
                let serving = streams.open_listening(&world, &mut cfg);
                let dials = [
                    (Z_CONFIG_MODE_KEY, c"client"),
                    (Z_CONFIG_CONNECT_KEY, Streams::LOCATOR),
                ];
                let asks = streams.next_session();
                let asker = streams.open_with(&world, &mut config(), &dials);
                let asker = asker.expect("an asker opens");
                world.until("the link to come up", || world.faces_up(&serving) == 1);
                let peer = Peer::shaped(serving, DEPTH, INSTANCES, FRAME);
                let cache = zext_replay_publisher_loan(&peer.cache);
                let record = |at: usize| {
                    let bytes = [at as u8; FRAME];
                    let (instance, time) = (at % INSTANCES as usize, at as u64 * 10);
                    let recorded =
                        zext_replay_publisher_record(cache, instance, time, bytes.as_ptr(), FRAME);
                    assert_eq!(recorded, Z_OK);
                };
                (0..FRAMES).for_each(record);
                assert_eq!(peer.serve_as(SUFFIX, LONG_SEGMENTS, FRAME), Z_OK);
                let (mut subscriber, live) = subscribe(&asker);
                world.for_ms(100);
                streams.stop_reading(answers, asks, true);
                let asked = ask(&asker);
                world.for_ms(100);
                assert_eq!(
                    crate::files::replay_cache_doors::publisher_phase(cache),
                    ZEXT_REPLAY_SERVING_ANSWERING,
                    "CONTROL"
                );
                let put = |at: usize| {
                    let mut bytes = vec![0u8; header()];
                    bytes.resize(header() + FRAME, at as u8);
                    let mut payload = std::mem::zeroed();
                    let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
                    assert_eq!(copied, Z_OK);
                    z_publisher_put(
                        z_publisher_loan(&peer.publisher),
                        z_bytes_move(&mut payload),
                        std::ptr::null(),
                    ) == Z_OK
                };
                record(FRAMES);
                assert!(!put(FRAMES), "CONTROL: held {holds}");
                streams.give_room(answers, Some(1));
                streams.stop_reading(answers, asks, false);
                for at in FRAMES..FRAMES + OWN {
                    if at > FRAMES {
                        record(at);
                    }
                    world.until("the put to go", || {
                        streams.give_room(answers, Some(1));
                        put(at)
                    });
                }
                streams.give_room(answers, None);
                world.until("the answer to end", || asked.lock().unwrap().done);
                world.for_ms(100);
                let frames = |bytes: &[u8]| -> Vec<(usize, usize)> {
                    let runs = bytes.chunk_by(|one, next| one == next);
                    runs.map(|run| (usize::from(run[0]), run.len())).collect()
                };
                let all =
                    |at: std::ops::Range<usize>| -> Vec<_> { at.map(|at| (at, FRAME)).collect() };
                let live = frames(&live.lock().unwrap().bytes);
                assert_eq!(live, all(FRAMES..FRAMES + OWN), "held {holds}");
                assert_eq!(frames(&asked.lock().unwrap().bytes), all(0..FRAMES));
                z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                peer.finish(&world);
                world.close(asker);
            }
        }
    }

    /// What is put while one peer reads nothing goes at once to the other, the call waiting for no
    /// link, and to the one that stopped once it reads again, each frame once and in order: behind
    /// the whole answer where the sends are held. The CONTROL is that nothing reached it meanwhile.
    /// Turned red by a put that is held for every link or waits for the stopped one, or by a frame it
    /// never has, has twice, or has before the replay that precedes it.
    #[test]
    fn what_is_put_while_a_peer_reads_nothing_goes_to_the_others_at_once() {
        let _program = crate::programs::admit();
        // SAFETY: fresh sessions and handles, let go of before the test ends.
        unsafe {
            each(|stopped| {
                stopped.put(0..PUT);
                let all: Vec<_> = (0..PUT).collect();
                stopped.pair.world.for_ms(100);
                assert_eq!(stopped.live_frames(1), all, "at once");
                assert!(stopped.live_frames(0).is_empty(), "CONTROL");
                stopped.goes_on();
                assert_eq!(stopped.live_frames(0), all);
                assert_eq!(stopped.live_frames(1), all, "and once");
                stopped.is_whole_first();
                assert_eq!(stopped.given_up(), 0);
                stopped.finish();
            });
        }
    }

    /// A put after the link was sent all it was owed goes there by itself again, once and behind the
    /// rest. Turned red by a link passed over for good, or one sent a frame both ways.
    #[test]
    fn a_link_that_caught_up_is_put_to_as_any_other() {
        let _program = crate::programs::admit();
        // SAFETY: as the test above.
        unsafe {
            each(|mut stopped| {
                stopped.put(0..PUT);
                stopped.goes_on();
                stopped.holds = false;
                stopped.put(PUT..PUT + 2);
                stopped.pair.world.for_ms(100);
                let all: Vec<_> = (0..PUT + 2).collect();
                assert_eq!(stopped.live_frames(0), all);
                assert_eq!(stopped.live_frames(1), all);
                assert_eq!(stopped.pair.phase(), ZEXT_REPLAY_SERVING_IDLE);
                stopped.finish();
            });
        }
    }

    /// Two answers the stopped peer asked for are both whole once it reads again, and it has what was
    /// put meanwhile once and in order, none before the end of the last answer where the sends are held.
    /// Turned red by a frame that goes between the two, by one the second answer has that its subscriber
    /// never hears, or by one that goes behind each.
    #[test]
    fn a_peer_with_two_answers_has_what_was_put_once() {
        let _program = crate::programs::admit();
        // SAFETY: as the test above.
        unsafe {
            each(|stopped| {
                stopped.put(0..2);
                let second = ask(&stopped.pair.asker);
                stopped.live[0].lock().unwrap().asked = Some(Arc::clone(&second));
                stopped.put(2..PUT);
                stopped.goes_on();
                stopped
                    .pair
                    .world
                    .until("the second answer", || second.lock().unwrap().done);
                stopped.pair.until_over();
                stopped.pair.world.for_ms(100);
                let second = second.lock().unwrap();
                assert_eq!(second.errors, 0);
                assert!(
                    second.bytes == joined(PUT..PUT + FRAMES),
                    "{:?}",
                    frames_in(&second.bytes)
                );
                drop(second);
                let live = stopped.live_frames(0);
                assert_eq!(live, (0..PUT).collect::<Vec<_>>());
                stopped.is_whole_first();
                stopped.finish();
            });
        }
    }

    /// A link that has no room for longer than any send waits for some has its whole answer and then each
    /// frame that was put, once it has room. Turned red by either given up at a send's deadline.
    #[test]
    fn what_a_link_is_owed_outlasts_every_wait_of_a_send() {
        let _program = crate::programs::admit();
        // SAFETY: as the test above.
        unsafe {
            each(|stopped| {
                stopped.put(0..PUT);
                stopped.pair.world.for_ms(FULL_MS);
                assert!(!stopped.asked.lock().unwrap().done, "CONTROL");
                stopped.goes_on();
                let all: Vec<_> = (0..PUT).collect();
                assert_eq!(stopped.live_frames(0), all);
                stopped.is_whole_first();
                assert_eq!(stopped.given_up(), 0);
                stopped.finish();
            });
        }
    }

    /// More is put than is held for the stopped link, or than the storage keeps where the sends are not
    /// held: the oldest are given up and counted, the rest reach it in order, and its answer is whole. The CONTROL is that some were given up.
    /// Turned red by an answer cut for frames put after it, or by a frame neither sent nor counted.
    #[test]
    fn frames_the_storage_has_no_place_for_are_counted_and_the_answer_is_whole() {
        const MANY: usize = 3 * FRAMES;
        let _program = crate::programs::admit();
        // SAFETY: as the test above.
        unsafe {
            each(|stopped| {
                stopped.put(0..MANY);
                stopped.goes_on();
                let live = stopped.live_frames(0);
                let lost = stopped.given_up();
                assert!(lost > 0 && live.is_sorted(), "CONTROL");
                assert_eq!(live.len() + lost, MANY);
                if stopped.holds {
                    assert_eq!(live, (MANY - HELD..MANY).collect::<Vec<_>>());
                }
                let last = MANY - HELD..MANY;
                assert!(last.clone().all(|at| live.contains(&at)), "{live:?}");
                stopped.is_whole_first();
                assert_eq!(stopped.live_frames(1), (0..MANY).collect::<Vec<_>>());
                stopped.finish();
            });
        }
    }

    /// The link lost while it is owed frames has each of them counted, whether it is dialled again or
    /// not, and a put from then on is held for none. Turned red by a frame neither sent nor counted.
    #[test]
    fn what_a_lost_link_was_owed_is_counted() {
        let _program = crate::programs::admit();
        // SAFETY: as the test above.
        unsafe {
            each(|mut stopped| {
                stopped.put(0..PUT);
                stopped.pair.world.for_ms(100);
                stopped.pair.lose_the_links();
                assert_eq!(stopped.given_up(), PUT, "held {}", stopped.holds);
                assert_eq!(stopped.pair.counts().answers_short, 1);
                stopped.holds = false;
                stopped.put(PUT..PUT + 1);
                stopped.pair.world.for_ms(100);
                assert_eq!(stopped.live_frames(0), [PUT]);
                assert_eq!(stopped.live_frames(1), (0..=PUT).collect::<Vec<_>>());
                stopped.finish();
            });
        }
    }

    /// A session closed while a link is owed frames counts each, and the cache says so after the
    /// close. Turned red by a frame lost as its session closes with nothing told of it.
    #[test]
    fn what_a_link_was_owed_is_counted_as_the_session_closes() {
        let _program = crate::programs::admit();
        // SAFETY: as the test above; the cache is dropped before the session it was made on.
        unsafe {
            each(|mut stopped| {
                stopped.put(0..PUT);
                let pair = &mut stopped.pair;
                assert_eq!(pair.world.close_keeping(&mut pair.peer.session), Z_OK);
                assert_eq!(pair.phase(), ZEXT_REPLAY_SERVING_IDLE);
                assert_eq!(stopped.given_up(), PUT);
                let Stopped {
                    pair,
                    mut subscribers,
                    ..
                } = stopped;
                for subscriber in &mut subscribers {
                    z_undeclare_subscriber(z_subscriber_move(subscriber));
                }
                let mut peer = pair.peer;
                zext_replay_publisher_drop(zext_replay_publisher_move(&mut peer.cache));
                z_undeclare_publisher(z_publisher_move(&mut peer.publisher));
                World::release(peer.session);
                pair.world.close(pair.asker);
                pair.world.close(pair.other);
            });
        }
    }

    /// A cache dropped while a link is owed frames lets go of that link, its answer under way or over
    /// and a frame of it half sent, and reads nothing more of the program's storage, which the test
    /// writes over, nor puts on its publisher, which is undeclared next: the peer has whole frames
    /// alone, in order, and the end of its get. The CONTROL is that the other has every one. Turned
    /// red by a run that finds the storage or the publisher after the drop.
    #[test]
    fn a_cache_dropped_while_a_link_is_owed_frames_lets_go_of_it() {
        let _program = crate::programs::admit();
        // SAFETY: as the test above; the storage is the program's once the cache is dropped.
        unsafe {
            for over in [false, true] {
                each(|mut stopped| {
                    stopped.put(0..PUT);
                    let pair = &mut stopped.pair;
                    if over {
                        pair.stops_reading(false);
                        pair.world.until("the answer to end", || {
                            let releasing = pair.phase() == ZEXT_REPLAY_SERVING_RELEASING;
                            pair.streams
                                .give_room(pair.answers, Some(usize::from(!releasing)));
                            releasing || pair.phase() == ZEXT_REPLAY_SERVING_IDLE
                        });
                    }
                    zext_replay_publisher_drop(zext_replay_publisher_move(&mut pair.peer.cache));
                    pair.peer._storage.fill(0xee);
                    z_undeclare_publisher(z_publisher_move(&mut pair.peer.publisher));
                    pair.stops_reading(false);
                    pair.streams.give_room(pair.answers, None);
                    let asked = &stopped.asked;
                    pair.world
                        .until("the get to end", || asked.lock().unwrap().done);
                    pair.world.for_ms(100);
                    let live = stopped.live[0].lock().unwrap();
                    let (whole, _) = live
                        .bytes
                        .split_at(live.bytes.len() / FRAME_BYTES * FRAME_BYTES);
                    assert!(joined(FRAMES..FRAMES + PUT).starts_with(whole));
                    drop(live);
                    assert_eq!(stopped.live_frames(1), (0..PUT).collect::<Vec<_>>());
                    stopped.finish();
                });
            }
        }
    }

    /// A cache dropped by the thread that drives its session, its answer under way and the peer reading
    /// again, sends that what was put for it, each frame once and in order: the drop looks at the link
    /// while it waits, as no other does, and reads nothing, so no callback is made in it for what a peer
    /// sent, which the step after it hands on. Turned red by a drop that waits for a look none makes, or
    /// by one that steps the session.
    #[test]
    fn a_dropped_cache_looks_at_its_links_and_reads_none() {
        const SAID: &CStr = c"demo/said";
        let _program = crate::programs::admit();
        // SAFETY: as the test above.
        unsafe {
            each(|mut stopped| {
                let (mut hears, heard) = subscribe_to(&stopped.pair.peer.session, SAID);
                stopped.pair.world.for_ms(100);
                stopped.put(0..3);
                let pair = &mut stopped.pair;
                let bytes = vec![0u8; header() + 1];
                let mut payload = std::mem::zeroed();
                let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
                assert_eq!(copied, Z_OK);
                let said = z_put(
                    z_session_loan(&*pair.other),
                    z_view_keyexpr_loan(&view(SAID)),
                    z_bytes_move(&mut payload),
                    std::ptr::null(),
                );
                assert_eq!(said, Z_OK);
                // The stack of a peer that reads takes what comes, which is not stepped in the drop.
                pair.streams.keep_refused(1 << 20);
                pair.stops_reading(false);
                zext_replay_publisher_drop(zext_replay_publisher_move(&mut pair.peer.cache));
                assert_eq!(
                    heard.lock().unwrap().bytes.len(),
                    0,
                    "a callback in the drop"
                );
                let asked = &stopped.asked;
                pair.world
                    .until("the get to end", || asked.lock().unwrap().done);
                pair.world.for_ms(100);
                assert_eq!(heard.lock().unwrap().bytes.len(), 1, "CONTROL: it was sent");
                assert_eq!(
                    [0, 1].map(|whose| stopped.live_frames(whose)),
                    [[0, 1, 2]; 2]
                );
                z_undeclare_subscriber(z_subscriber_move(&mut hears));
                stopped.finish();
            });
        }
    }

    /// What a callback that drops a cache is handed: the cache, and the link its asker reads again.
    struct Drops {
        cache: *mut zext_owned_replay_publisher_t,
        streams: Arc<Streams>,
        link: (usize, usize),
        calls: std::cell::Cell<usize>,
    }

    /// Have the asker's link take what comes from here on, and drop the cache.
    unsafe extern "C" fn on_said(_: *const z_loaned_sample_t, context: *mut c_void) {
        let drops = &*context.cast_const().cast::<Drops>();
        drops
            .streams
            .stop_reading(drops.link.0, drops.link.1, false);
        zext_replay_publisher_drop(zext_replay_publisher_move(drops.cache));
        drops.calls.set(drops.calls.get() + 1);
    }

    /// A cache dropped inside a callback of its session, on the thread that reads the session, sends a
    /// link that has room what was put for it, each frame once and in order: nothing else looks at the
    /// link while the callback runs. The CONTROL is that nothing of it went before. Turned red by a drop
    /// that leaves the look to the step the callback holds up, and counts the frames as lost.
    #[test]
    fn a_cache_dropped_in_a_callback_looks_at_its_links() {
        const SAID: &CStr = c"demo/said";
        let _program = crate::programs::admit();
        // SAFETY: as the test above; what the callback reads outlives its subscriber.
        unsafe {
            each(|mut stopped| {
                let drops = Drops {
                    cache: &raw mut stopped.pair.peer.cache,
                    streams: Arc::clone(&stopped.pair.streams),
                    link: (stopped.pair.answers, stopped.pair.asks),
                    calls: Default::default(),
                };
                let mut said = std::mem::zeroed();
                let context = std::ptr::from_ref(&drops).cast_mut().cast();
                let made = z_closure_sample(&mut said, Some(on_said), None, context);
                assert_eq!(made, Z_OK);
                let mut hears: z_owned_subscriber_t = std::mem::zeroed();
                let declared = z_declare_subscriber(
                    z_session_loan(&*stopped.pair.peer.session),
                    &mut hears,
                    z_view_keyexpr_loan(&view(SAID)),
                    z_closure_sample_move(&mut said),
                    std::ptr::null(),
                );
                assert_eq!(declared, Z_OK);
                stopped.pair.world.for_ms(100);
                stopped.put(0..3);
                assert_eq!(stopped.live_frames(0), [0usize; 0], "CONTROL");
                let pair = &stopped.pair;
                let mut payload = std::mem::zeroed();
                let copied = z_bytes_copy_from_buf(&mut payload, [1].as_ptr(), 1);
                assert_eq!(copied, Z_OK);
                // The stack of a peer that reads takes what comes, which is not stepped in the drop.
                pair.streams.keep_refused(1 << 20);
                let put = z_put(
                    z_session_loan(&*pair.other),
                    z_view_keyexpr_loan(&view(SAID)),
                    z_bytes_move(&mut payload),
                    std::ptr::null(),
                );
                assert_eq!(put, Z_OK);
                pair.world
                    .until("the callback to end", || drops.calls.get() == 1);
                let asked = &stopped.asked;
                pair.world
                    .until("the get to end", || asked.lock().unwrap().done);
                pair.world.for_ms(100);
                assert_eq!(
                    [0, 1].map(|whose| stopped.live_frames(whose)),
                    [[0, 1, 2]; 2]
                );
                z_undeclare_subscriber(z_subscriber_move(&mut hears));
                stopped.finish();
            });
        }
    }

    /// The links a cache of the smallest shape keeps apart, each by an answer.
    const APART: usize = 4;
    /// Of frames this short, more of which would keep more links apart.
    const FRAME: usize = 8;

    /// A cache, and how often its session's own subscriber was handed a frame of it.
    #[cfg(feature = "local-subscriber")]
    struct Own {
        cache: *mut zext_owned_replay_publisher_t,
        heard: std::cell::Cell<usize>,
    }

    /// Drop the cache once more, in the drop that hands this the frame.
    #[cfg(feature = "local-subscriber")]
    unsafe extern "C" fn on_own_live(_: *const z_loaned_sample_t, context: *mut c_void) {
        let own = &*context.cast_const().cast::<Own>();
        own.heard.set(own.heard.get() + 1);
        assert!(!zext_internal_replay_publisher_check(own.cache));
        zext_replay_publisher_drop(zext_replay_publisher_move(own.cache));
    }

    /// A cache dropped again by the callback its drop makes, of a subscriber of its own session that is
    /// handed what it held, is dropped once: the second finds it null and does nothing. A frame is held
    /// for every link, and so sent by an ordinary put, while a link past those the cache keeps apart is
    /// answered. Turned red by a drop that leaves its handle in place until it is
    /// through, which is then let go of twice.
    #[cfg(feature = "local-subscriber")]
    #[test]
    fn a_cache_dropped_again_in_its_own_drop_is_dropped_once() {
        let _program = crate::programs::admit();
        // SAFETY: as the test above; what the callback reads outlives the session.
        unsafe {
            let own = [
                (c"replay-serve-holds-sends", c"on"),
                (c"local-subscriber", c"on"),
            ];
            let mut cfg = config_under(&own)
                .expect("a test build's domain holds the sends and delivers to its own");
            let world = World::new();
            let streams = Streams::new();
            let answers = streams.next_session();
            let serving = streams.open_listening(&world, &mut cfg);
            let dials = [
                (Z_CONFIG_MODE_KEY, c"client"),
                (Z_CONFIG_CONNECT_KEY, Streams::LOCATOR),
            ];
            let nodes = [(); APART + 2].map(|()| {
                let at = streams.next_session();
                let node = streams.open_with(&world, &mut config(), &dials);
                (at, node.expect("a peer opens"))
            });
            world.until("the links to come up", || {
                world.faces_up(&serving) as usize == nodes.len()
            });
            let mut peer = Peer::shaped(serving, DEPTH, 1, FRAME);
            let own = Own {
                cache: &mut peer.cache,
                heard: Default::default(),
            };
            let cache = zext_replay_publisher_loan(own.cache);
            // More of an answer than a link keeps that takes nothing.
            for _ in 0..2 {
                let bytes = [1; FRAME];
                let recorded = zext_replay_publisher_record(cache, 0, 1, bytes.as_ptr(), FRAME);
                assert_eq!(recorded, Z_OK);
            }
            assert_eq!(peer.serve_as(SUFFIX, LONG_SEGMENTS, FRAME), Z_OK);
            let mut live = std::mem::zeroed();
            let context = std::ptr::from_ref(&own).cast_mut().cast();
            let made = z_closure_sample(&mut live, Some(on_own_live), None, context);
            assert_eq!(made, Z_OK);
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            let declared = z_declare_subscriber(
                z_session_loan(&*peer.session),
                &mut subscriber,
                z_view_keyexpr_loan(&view(KEY)),
                z_closure_sample_move(&mut live),
                std::ptr::null(),
            );
            assert_eq!(declared, Z_OK);
            world.for_ms(100);
            // The last reads on, so there is one a frame goes to.
            let [asks @ .., _] = &nodes;
            let gets = asks.each_ref().map(|(at, node)| {
                streams.stop_reading(answers, *at, true);
                ask(node)
            });
            world.for_ms(100);
            let over = gets.iter().filter(|asked| asked.lock().unwrap().done);
            assert_eq!(over.count(), 0, "CONTROL: each link is answered");
            let put = zext_replay_publisher_put(
                cache,
                0,
                2,
                [2; FRAME].as_ptr(),
                FRAME,
                ZEXT_REPLAY_SEND_EVENT,
                std::ptr::null_mut(),
            );
            assert_eq!((put, own.heard.get()), (Z_OK, 0), "CONTROL: it is held");
            zext_replay_publisher_drop(zext_replay_publisher_move(own.cache));
            assert_eq!(own.heard.get(), 1, "handed it by the drop");
            for (at, _) in asks {
                streams.stop_reading(answers, *at, false);
            }
            world.until("the gets to end", || {
                gets.iter().all(|asked| asked.lock().unwrap().done)
            });
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            peer.finish(&world);
            for (_, node) in nodes {
                world.close(node);
            }
        }
    }

    /// A cache dropped while a peer reads nothing more waits no longer than the room it allows a link,
    /// and what the link was owed is that link's loss, one each, though the peer reads again later. So is
    /// the reply the drop cut the answer at, which the link had no room for or took a part of: counted
    /// as the answer ends, when it can be made again no more. The CONTROLS are that nothing was lost
    /// before the drop and that the other peer has every frame. Turned red by a frame given up that no
    /// count tells of, or told twice, or by the cut reply told before its answer ended, twice or never.
    #[cfg(feature = "link-facts")]
    #[test]
    fn what_a_dropped_cache_gives_up_is_its_links_loss() {
        use wz_capi_pico::link_facts::{zext_session_get_links, zext_session_links_t};
        let _program = crate::programs::admit();
        // SAFETY: as the test above.
        unsafe {
            let once = |mut stopped: Stopped, begun: bool| {
                let lost = |pair: &Pair| {
                    let mut links = zext_session_links_t::default();
                    let session = z_session_loan(&*pair.peer.session);
                    assert_eq!(zext_session_get_links(session, &mut links), Z_OK);
                    links.counts.messages_lost_this_life
                };
                if begun {
                    let pair = &stopped.pair;
                    pair.streams.give_room(pair.answers, Some(1));
                    pair.stops_reading(false);
                    pair.world.for_ms(10);
                    pair.stops_reading(true);
                    pair.streams.give_room(pair.answers, None);
                }
                stopped.put(0..3);
                let pair = &mut stopped.pair;
                assert_eq!(lost(pair), 0, "CONTROL: they are to come");
                zext_replay_publisher_drop(zext_replay_publisher_move(&mut pair.peer.cache));
                assert_eq!(lost(pair), 3, "one for each frame the link was owed");
                pair.world.for_ms(2_000);
                pair.stops_reading(false);
                pair.streams.give_room(pair.answers, None);
                let asked = &stopped.asked;
                pair.world
                    .until("the get to end", || asked.lock().unwrap().done);
                pair.world.for_ms(100);
                assert_eq!(lost(pair), 3 + 1, "once each, and the cut reply");
                assert_eq!(stopped.live_frames(0), Vec::<usize>::new());
                assert_eq!(stopped.live_frames(1), [0, 1, 2], "CONTROL");
                stopped.finish();
            };
            for begun in [false, true] {
                each(|stopped| once(stopped, begun));
            }
        }
    }

    /// A cache dropped while a frame every link is owed waits for one of them alone sends it to none
    /// that has it, and the frames behind it to each that has room, once. The CONTROL is that the frame
    /// went to the other link before the drop. Turned red by a drop that puts it on every link again, or
    /// that sends nothing past it.
    #[test]
    fn a_dropped_cache_sends_no_link_what_it_has() {
        /// The key of what fills a link, the shortest of it last, as a session holds back for one that
        /// takes nothing what still fits.
        const FILLS: &CStr = c"demo/replay/fills";
        let _program = crate::programs::admit();
        let shape = SessionPolicy::from_build().replay_reply_shape();
        // The bytes a sample of a frame carries: the whole of it, or a piece.
        let samples: &[usize] = match shape {
            ReplayReplyShape::FramePerSample => &[FRAME],
            ReplayReplyShape::Segmented => &[FRAME, FRAME / 2],
        };
        // SAFETY: fresh sessions and handles, let go of before the test ends.
        for &sample in samples {
            unsafe {
                let mut cfg = holding(true).expect("a test build's domain holds the sends");
                let world = World::new();
                let streams = Streams::new();
                let answers = streams.next_session();
                let serving = streams.open_listening(&world, &mut cfg);
                let dials = [
                    (Z_CONFIG_MODE_KEY, c"client"),
                    (Z_CONFIG_CONNECT_KEY, Streams::LOCATOR),
                ];
                let nodes = [(); APART + 2].map(|()| {
                    let at = streams.next_session();
                    let node = streams.open_with(&world, &mut config(), &dials);
                    (at, node.expect("a peer opens"))
                });
                world.until("the links to come up", || {
                    world.faces_up(&serving) as usize == APART + 2
                });
                let mut peer = Peer::shaped(serving, DEPTH, 1, FRAME);
                let cache = zext_replay_publisher_loan(&peer.cache);
                let put = |at: u8| {
                    let bytes = [at; FRAME];
                    let kind = ZEXT_REPLAY_SEND_EVENT;
                    let (bytes, len) = (bytes.as_ptr(), bytes.len());
                    let null = std::ptr::null_mut();
                    zext_replay_publisher_put(cache, 0, at.into(), bytes, len, kind, null)
                };
                // More of an answer than a link keeps that takes nothing.
                for _ in 0..2 {
                    let bytes = [0u8; FRAME];
                    let recorded = zext_replay_publisher_record(cache, 0, 0, bytes.as_ptr(), FRAME);
                    assert_eq!(recorded, Z_OK);
                }
                assert_eq!(peer.serve_as(SUFFIX, LONG_SEGMENTS, sample), Z_OK);
                let [apart @ .., (last, asker), (full, beside)] = &nodes;
                let mut heard = [(asker, KEY), (beside, KEY), (beside, FILLS)]
                    .map(|(node, key)| subscribe_to(node, key));
                world.for_ms(100);
                let stops = |at: usize, stopped| streams.stop_reading(answers, at, stopped);
                stops(*full, true);
                for len in [FRAME_BYTES, 1_000, 100, 10, 1] {
                    for _ in 0..32 {
                        let bytes = vec![0u8; PIECE_HEADER + len];
                        let mut payload = std::mem::zeroed();
                        let (from, len) = (bytes.as_ptr(), bytes.len());
                        assert_eq!(z_bytes_copy_from_buf(&mut payload, from, len), Z_OK);
                        // Dropped where the link has no room for it, whatever this is told.
                        let _ = z_put(
                            z_session_loan(&*peer.session),
                            z_view_keyexpr_loan(&view(FILLS)),
                            z_bytes_move(&mut payload),
                            std::ptr::null(),
                        );
                    }
                }
                let gets = apart.each_ref().map(|(at, node)| {
                    stops(*at, true);
                    ask(node)
                });
                stops(*last, true);
                let past = ask(asker);
                world.for_ms(100);
                assert_eq!([1, 2, 3].map(put), [Z_OK; 3]);
                stops(*last, false);
                world.until("the answer to end", || past.lock().unwrap().done);
                world.for_ms(100);
                // Each frame and how many bytes of it came.
                let frames = |of: usize| -> Vec<(u8, usize)> {
                    let live = heard[of].1.lock().unwrap();
                    let runs = live.bytes.chunk_by(|one, next| one == next);
                    runs.map(|run| (run[0], run.len())).collect()
                };
                assert_eq!(
                    (frames(0), frames(1)),
                    (vec![(1, sample)], vec![]),
                    "CONTROL: one sample went"
                );
                zext_replay_publisher_drop(zext_replay_publisher_move(&mut peer.cache));
                stops(*full, false);
                for (at, _) in apart {
                    stops(*at, false);
                }
                world.until("the gets to end", || {
                    gets.iter().all(|get| get.lock().unwrap().done)
                });
                world.for_ms(100);
                assert_eq!(frames(0), [1, 2, 3].map(|at| (at, FRAME)), "each once");
                for (subscriber, _) in &mut heard {
                    z_undeclare_subscriber(z_subscriber_move(subscriber));
                }
                peer.finish(&world);
                for (_, node) in nodes {
                    world.close(node);
                }
            }
        }
    }
}
