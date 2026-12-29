// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An answer of an advanced publisher's cache longer than its link takes while the query's callback
//! runs. The link to the asker takes as many writes as the test gives it room for
//! (`Streams::give_room`), so where the answer stands is the test's, on every host.

use std::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use wz_capi_pico::advanced::*;
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_move, z_bytes_to_slice, z_closure_reply, z_closure_reply_move,
    z_closure_sample, z_closure_sample_move, z_get, z_get_options_default, z_get_options_t,
    z_loaned_reply_t, z_loaned_sample_t, z_owned_slice_t, z_query_consolidation_none,
    z_reply_is_ok, z_reply_ok, z_sample_payload, z_session_loan, z_slice_data, z_slice_drop,
    z_slice_len, z_slice_loan, z_slice_move, z_view_keyexpr_loan, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};

use super::{config, view};
use crate::streams::Streams;
use crate::world::{Node, World};

const PUBLISHED: &CStr = c"demo/adv/long";
/// Every cache of a publisher on [`PUBLISHED`].
const CACHES: &CStr = c"demo/adv/long/@adv/**";

/// The bytes of a sample that crosses in fragments, no more than an asker rejoins, and of one that does
/// not.
const LONG: usize = {
    let rejoined = wz_session_core::caps::PICO_FRAG_MAX_BYTES - 1_000;
    if rejoined < 16_000 {
        rejoined
    } else {
        16_000
    }
};
const SHORT: usize = 1_000;
/// The samples kept, more than a session holds the replies of for a link, in either length.
const KEPT: usize = 40;

/// The `at`th sample's payload.
fn sample(at: usize, bytes: usize) -> Vec<u8> {
    let mut payload = vec![at as u8 ^ 0x5c; bytes];
    payload[..8].copy_from_slice(&(at as u64).to_le_bytes());
    payload
}

/// What a get or a subscriber was handed.
#[derive(Default)]
struct Handed {
    /// Which samples, by the count each begins with, in the order they came.
    samples: Vec<usize>,
    /// Samples that are not as they were put.
    broken: usize,
    errors: usize,
    /// Replies that came behind an error.
    past_error: usize,
    done: bool,
}

impl Handed {
    unsafe fn take(&mut self, handed: *const z_loaned_sample_t) {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        assert_eq!(z_bytes_to_slice(z_sample_payload(handed), &mut slice), Z_OK);
        let loan = z_slice_loan(&slice);
        let bytes = std::slice::from_raw_parts(z_slice_data(loan), z_slice_len(loan));
        let at = u64::from_le_bytes(bytes[..8].try_into().expect("8 bytes")) as usize;
        self.broken += usize::from(bytes != sample(at, bytes.len()));
        self.samples.push(at);
        z_slice_drop(z_slice_move(&mut slice));
    }

    /// Whether every sample came, each once, as it was put and in order.
    fn whole(&self) -> bool {
        self.broken == 0 && self.samples.iter().copied().eq(0..KEPT)
    }
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    let handed = &*context.cast_const().cast::<Mutex<Handed>>();
    let mut handed = handed.lock().unwrap();
    if !z_reply_is_ok(reply) {
        handed.errors += 1;
        return;
    }
    handed.past_error += usize::from(handed.errors > 0);
    handed.take(z_reply_ok(reply));
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let handed = &*context.cast_const().cast::<Mutex<Handed>>();
    handed.lock().unwrap().take(sample);
}

unsafe extern "C" fn on_done(context: *mut c_void) {
    let handed = Arc::from_raw(context.cast_const().cast::<Mutex<Handed>>());
    handed.lock().unwrap().done = true;
}

/// Ask every cache of the publisher from `session`, for longer than every wait below: a get that ends
/// ends by its final.
unsafe fn ask(session: &Node) -> Arc<Mutex<Handed>> {
    let handed: Arc<Mutex<Handed>> = Arc::default();
    let mut closure = std::mem::zeroed();
    let context = Arc::into_raw(Arc::clone(&handed)).cast_mut().cast();
    let made = z_closure_reply(&mut closure, Some(on_reply), Some(on_done), context);
    assert_eq!(made, Z_OK);
    let key = view(CACHES);
    let mut options: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut options);
    options.timeout_ms = 600_000;
    options.consolidation = z_query_consolidation_none();
    // A cache replies on its publisher's key, which the asked one does not meet.
    options.accept_replies = 0;
    let asked = z_get(
        z_session_loan(&**session),
        z_view_keyexpr_loan(&key),
        std::ptr::null(),
        z_closure_reply_move(&mut closure),
        &mut options,
    );
    assert_eq!(asked, Z_OK);
    handed
}

/// A publisher on [`PUBLISHED`] of the session `serving`, whose cache is full of samples of `bytes` each.
unsafe fn publish(serving: &Node, bytes: usize) -> ze_owned_advanced_publisher_t {
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = KEPT;
    let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
    let key = view(PUBLISHED);
    let declared = ze_declare_advanced_publisher(
        z_session_loan(&**serving),
        &mut publisher,
        z_view_keyexpr_loan(&key),
        &options,
    );
    assert_eq!(declared, Z_OK);
    for at in 0..KEPT {
        let bytes = sample(at, bytes);
        let mut payload = std::mem::zeroed();
        let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
        assert_eq!(copied, Z_OK);
        // Made while no one subscribes, each answers that it was sent to none, and is kept.
        let _ = ze_advanced_publisher_put(
            ze_advanced_publisher_loan(&publisher),
            z_bytes_move(&mut payload),
            std::ptr::null_mut(),
        );
    }
    publisher
}

unsafe fn retract(publisher: &mut ze_owned_advanced_publisher_t) {
    let retracted = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(publisher));
    assert_eq!(retracted, Z_OK);
}

/// A publisher whose full cache answers, two sessions that may ask it, each over a link of its own, and
/// the index of the publisher's transport.
struct Pair {
    world: World,
    streams: Arc<Streams>,
    serving: Node,
    publisher: ze_owned_advanced_publisher_t,
    asker: Node,
    other: Node,
    answers: usize,
}

impl Pair {
    /// Every sample kept is `bytes` long.
    unsafe fn keeping(bytes: usize) -> Self {
        let world = World::new();
        let streams = Streams::new();
        let answers = streams.next_session();
        let serving = streams.open_listening(&world, &mut config());
        let publisher = publish(&serving, bytes);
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
        world.for_ms(100);
        Self {
            world,
            streams,
            serving,
            publisher,
            asker,
            other,
            answers,
        }
    }

    /// Have `asks` ask, the answers' link taking two writes more, until the answer filled it; what it
    /// answers is handed a part of the samples then.
    unsafe fn fill(&self, asks: impl FnOnce() -> Arc<Mutex<Handed>>) -> Arc<Mutex<Handed>> {
        self.streams.give_room(self.answers, Some(2));
        let refused = self.streams.refused_for_room();
        let handed = asks();
        self.world.for_ms(100);
        let refused = self.streams.refused_for_room() - refused;
        let told = handed.lock().unwrap();
        assert!(
            refused > 0 && told.samples.len() < KEPT && !told.done && told.errors == 0,
            "CONTROL: the answer filled its link: {refused} sends refused, {:?} handed, over {}",
            told.samples,
            told.done
        );
        drop(told);
        handed
    }

    /// Give the answers' link room for one write a turn until `done` holds.
    fn trickle(&self, what: &str, done: impl Fn() -> bool) {
        self.world.until(what, || {
            self.streams.give_room(self.answers, Some(1));
            done()
        });
        self.streams.give_room(self.answers, None);
    }

    /// Ask from `session` over links that have room, and read the whole answer.
    unsafe fn is_answered_whole(&self, session: &Node) {
        let handed = ask(session);
        self.world
            .until("the next answer", || handed.lock().unwrap().done);
        let handed = handed.lock().unwrap();
        assert!(handed.whole() && handed.errors == 0, "{:?}", handed.samples);
    }

    unsafe fn retract(&mut self) {
        retract(&mut self.publisher);
    }

    unsafe fn close(self) {
        for node in [self.asker, self.other, self.serving] {
            self.world.close(node);
        }
    }
}

/// An answer of more samples than its link and its session take in the callback reaches its asker whole
/// and in order, its final behind the last of them, whether each crosses in fragments or not, and what
/// another asks meanwhile is answered whole. Turned red by a cache that passes over the replies refused
/// for want of room, or one that goes on once and no more.
#[test]
fn a_caches_long_answer_goes_on_past_its_callback_and_its_final_comes_last() {
    let _program = crate::programs::admit();
    for bytes in [SHORT, LONG] {
        // SAFETY: fresh sessions and handles, let go of before the turn ends.
        unsafe {
            let mut pair = Pair::keeping(bytes);
            let handed = pair.fill(|| ask(&pair.asker));
            let second = ask(&pair.other);
            pair.trickle("both answers", || {
                [&handed, &second]
                    .iter()
                    .all(|asked| asked.lock().unwrap().done)
            });
            for handed in [handed, second] {
                let handed = handed.lock().unwrap();
                assert!(
                    handed.whole() && handed.errors == 0,
                    "{bytes}: every sample, in order: {:?}, {} broken, {} errors",
                    handed.samples,
                    handed.broken,
                    handed.errors
                );
            }
            pair.is_answered_whole(&pair.asker);
            pair.retract();
            pair.close();
        }
    }
}

/// Two that ask a cache late, both answers stopped for want of their links' room at once, are each told no
/// error, however many gets the one made before the other's first. Turned red by a refusal of one answer
/// remembered in a place the other's takes, whose whole answer then ends with an error.
#[test]
fn two_late_askers_of_a_cache_are_each_answered_whole() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let mut pair = Pair::keeping(LONG);
        for ahead in 0..5 {
            let first = pair.fill(|| ask(&pair.asker));
            let second = ask(&pair.other);
            pair.world.for_ms(50);
            pair.trickle("both answers", || {
                [&first, &second]
                    .iter()
                    .all(|asked| asked.lock().unwrap().done)
            });
            for handed in [first, second] {
                let handed = handed.lock().unwrap();
                assert_eq!(handed.errors, 0, "{ahead} gets ahead");
                assert!(handed.whole(), "{ahead}: {:?}", handed.samples);
            }
            // One get more of the one than of the other for the next turn.
            pair.is_answered_whole(&pair.other);
        }
        pair.retract();
        pair.close();
    }
}

/// A get that two caches answer, each stopped for want of the link's room and gone on with, is handed
/// every sample of both and told no error. The CONTROL is that both answered: each sample came twice.
/// Turned red by a refusal of the second cache's that its own sample, sent later, does not take back.
#[test]
fn a_get_of_two_caches_over_a_slow_link_is_answered_whole() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let mut pair = Pair::keeping(LONG);
        let mut beside = publish(&pair.serving, LONG);
        let handed = pair.fill(|| ask(&pair.asker));
        pair.trickle("the answer", || handed.lock().unwrap().done);
        {
            let mut handed = handed.lock().unwrap();
            assert_eq!((handed.errors, handed.broken), (0, 0));
            handed.samples.sort_unstable();
            let twice = (0..KEPT).flat_map(|at| [at, at]);
            assert!(
                handed.samples.iter().copied().eq(twice),
                "{:?}",
                handed.samples
            );
        }
        retract(&mut beside);
        pair.retract();
        pair.close();
    }
}

/// A subscriber that asks for the history of a publisher whose link takes a write a turn is handed all
/// of it, once and in order. Turned red as the test above is.
#[test]
fn a_subscribers_history_over_a_slow_link_is_whole() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let mut pair = Pair::keeping(LONG);
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        let handed = pair.fill(|| {
            let handed: Arc<Mutex<Handed>> = Arc::default();
            let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut options);
            options.history.is_enabled = true;
            let mut closure = std::mem::zeroed();
            let context = Arc::into_raw(Arc::clone(&handed)).cast_mut().cast();
            let made = z_closure_sample(&mut closure, Some(on_sample), Some(on_done), context);
            assert_eq!(made, Z_OK);
            let key = view(PUBLISHED);
            let declared = ze_declare_advanced_subscriber(
                z_session_loan(&*pair.asker),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                &mut options,
            );
            assert_eq!(declared, Z_OK);
            handed
        });
        pair.trickle("the newest sample", || {
            handed.lock().unwrap().samples.last() == Some(&(KEPT - 1))
        });
        pair.world.for_ms(100);
        let told = handed.lock().unwrap();
        assert!(told.whole(), "{:?}, {} broken", told.samples, told.broken);
        drop(told);
        let retracted =
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
        assert_eq!(retracted, Z_OK);
        pair.retract();
        pair.close();
    }
}

/// A publisher undeclared while its cache's answers to two askers go on tells both an error before
/// their finals. The CONTROL is what came before the error: the first samples of the answer and not all
/// of them. Turned red by a final alone behind a part of the answer, or a query its session keeps for
/// good.
#[test]
fn a_caches_answer_ends_with_an_error_once_its_publisher_is_undeclared() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let mut pair = Pair::keeping(LONG);
        let first = pair.fill(|| ask(&pair.asker));
        let second = ask(&pair.other);
        pair.world.for_ms(50);
        pair.retract();
        pair.trickle("both gets to end", || {
            [&first, &second]
                .iter()
                .all(|asked| asked.lock().unwrap().done)
        });
        for handed in [first, second] {
            let handed = handed.lock().unwrap();
            assert_eq!((handed.errors, handed.past_error, handed.broken), (1, 0, 0));
            let came = handed.samples.len();
            assert!(
                came < KEPT && handed.samples.iter().copied().eq(0..came),
                "CONTROL: a part of the answer: {:?}",
                handed.samples
            );
        }
        pair.close();
    }
}

/// An answer whose link is lost midway holds nothing back: the asker, its link up again, and another
/// are each answered whole, and the publisher ends as any does. Turned red by a cache that waits for the
/// room of a link that went, or a place of its answers that is never given back.
#[test]
fn a_caches_answer_whose_link_is_lost_leaves_the_next_whole() {
    let _program = crate::programs::admit();
    // SAFETY: as the test above.
    unsafe {
        let mut pair = Pair::keeping(LONG);
        for _ in 0..3 {
            let lost = pair.fill(|| ask(&pair.asker));
            pair.streams.lose();
            pair.streams.give_room(pair.answers, None);
            pair.world.until("the links to be up again", || {
                pair.world.faces_up(&pair.serving) == 2 && pair.world.faces_up(&pair.asker) == 1
            });
            pair.world
                .until("the lost get to end", || lost.lock().unwrap().done);
            pair.world.for_ms(100);
            pair.is_answered_whole(&pair.asker);
            pair.is_answered_whole(&pair.other);
        }
        pair.retract();
        pair.close();
    }
}
