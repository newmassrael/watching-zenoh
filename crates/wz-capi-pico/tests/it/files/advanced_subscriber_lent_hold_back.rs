// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! An advanced subscriber that holds the samples its history waits for in bytes the program lends
//! it (`zext_declare_advanced_subscriber`), across two sessions: a listener whose
//! advanced publisher keeps four samples in its cache, and a dialler whose subscriber asks for
//! them.
//!
//! ## What is measured
//!
//! - Bytes sized for the whole history (`zext_advanced_subscriber_storage_size(4, ..)`) under
//!   `ZEXT_HISTORY_EVICT_OLDEST` deliver the four samples in the order they were put.
//! - Bytes sized for one sample under `ZEXT_HISTORY_REFUSE_NEW` hold the first history sample and
//!   refuse the rest: the get's end delivers that one alone, and a put after it is delivered live
//!   past the hole the refused ones left.
//! - The same bytes under `ZEXT_HISTORY_REFUSE_NEW`, for a publisher that stamps its samples with
//!   a time and no sequence number, deliver the four in order: what had no room is asked for again
//!   until it is in, and none is counted lost (`zext_advanced_subscriber_get_losses`).
//! - The samples held back are written in the lent bytes, which start zeroed: a hold-back in the
//!   subscriber's own place would leave them so.
//! - The bytes are released once per declaration, at its undeclare, and not before.
//!
//! ## What keeps it non-vacuous
//!
//! A history get asked before the publisher's cache was declared to the dialler ends with nothing,
//! so the subscriber is declared once the cache's declaration has crossed the link, and its
//! history is waited for: the assertions read a history that came through the lent bytes.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "advanced-lent-storage",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_pico::advanced::{
    ze_advanced_publisher_loan, ze_advanced_publisher_move, ze_advanced_publisher_options_default,
    ze_advanced_publisher_options_t, ze_advanced_publisher_put, ze_advanced_subscriber_loan,
    ze_advanced_subscriber_move, ze_advanced_subscriber_options_default,
    ze_advanced_subscriber_options_t, ze_declare_advanced_publisher, ze_owned_advanced_publisher_t,
    ze_owned_advanced_subscriber_t, ze_undeclare_advanced_publisher,
    ze_undeclare_advanced_subscriber, zext_advanced_subscriber_get_losses,
    zext_advanced_subscriber_losses_t,
};
use wz_capi_pico::history_storage::{
    zext_advanced_subscriber_options_t, zext_advanced_subscriber_storage_size,
    zext_declare_advanced_subscriber, zext_history_overflow_t, zext_history_storage_t,
    ZEXT_HISTORY_EVICT_OLDEST, ZEXT_HISTORY_REFUSE_NEW,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_closure_sample, z_closure_sample_move,
    z_config_default, z_loaned_sample_t, z_owned_config_t, z_owned_session_t, z_owned_slice_t,
    z_sample_payload, z_session_loan, z_slice_data, z_slice_drop, z_slice_len, z_slice_loan,
    z_slice_move, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// What the subscriber was delivered, the word of each payload.
type Delivered = Arc<Mutex<Vec<String>>>;

/// The four samples the publisher's cache keeps before the subscriber asks.
const HISTORY: [&str; 4] = ["one", "two", "three", "four"];

/// The bytes of every payload put here: its word, then dots. The library sizes lent bytes for a
/// sample that has every part one may have, and these have few, so only a payload longer than all
/// a record keeps beside it is sure to find no room next to another in bytes sized for one.
const PAYLOAD_BYTES: usize = 480;

/// The longest sample any test here puts: its key and payload together, with room to spare.
const SAMPLE_BYTES: usize = PAYLOAD_BYTES + 32;

/// World time past a publisher's declaration by which the dialler holds it: a few turns.
const CACHE_DECLARED_MS: u64 = 100;

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let delivered = &*(ctx as *const Mutex<Vec<String>>);
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if z_bytes_to_slice(z_sample_payload(sample), &mut slice) != Z_OK {
        return;
    }
    let loaned = z_slice_loan(&slice);
    let (data, len) = (z_slice_data(loaned), z_slice_len(loaned));
    if !data.is_null() {
        let bytes = std::slice::from_raw_parts(data, len);
        delivered.lock().unwrap().push(
            String::from_utf8_lossy(bytes)
                .trim_end_matches('.')
                .to_owned(),
        );
    }
    z_slice_drop(z_slice_move(&mut slice));
}

unsafe extern "C" fn on_drop(ctx: *mut c_void) {
    drop(Arc::from_raw(ctx as *const Mutex<Vec<String>>));
}

/// Counts the releases of lent bytes whose context is an `AtomicUsize`.
unsafe extern "C" fn count_release(_bytes: *mut c_void, context: *mut c_void) {
    (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// A config whose session is delivered what it puts and answers what it asks, where the build can.
unsafe fn answering_itself() -> z_owned_config_t {
    #[allow(unused_mut)]
    let mut cfg = config();
    #[cfg(all(
        feature = "config-policy",
        feature = "local-queryable",
        feature = "local-subscriber"
    ))]
    for policy in [c"local-subscriber", c"local-queryable"] {
        assert_eq!(
            wz_capi_pico::config_policy::zext_config_set_policy(
                wz_capi_pico::z_config_loan_mut(&mut cfg),
                policy.as_ptr(),
                c"on".as_ptr(),
            ),
            Z_OK
        );
    }
    cfg
}

/// Two sessions of `world`: a listener and a dialler, each with its link up.
unsafe fn connected_pair(world: &World, streams: &Arc<Streams>) -> (Node, Node) {
    let listener = streams.open_listening(world, &mut answering_itself());
    let dialler = streams.open_dialling(world, &mut config());
    world.until("both links to come up", || {
        world.faces_up(&listener) > 0 && world.faces_up(&dialler) > 0
    });
    (listener, dialler)
}

/// An advanced publisher on `key` of `session` with a cache of eight samples, which has put
/// [`HISTORY`]: with sequence numbers when `sequenced`, else stamped with a time alone, as a cache
/// with no miss detection is.
unsafe fn publisher_with_history(
    session: &z_owned_session_t,
    key: &z_view_keyexpr_t,
    sequenced: bool,
) -> ze_owned_advanced_publisher_t {
    let publisher = cached_publisher(session, key, sequenced);
    for word in HISTORY {
        put(&publisher, word);
    }
    publisher
}

/// [`publisher_with_history`]'s publisher, which has put nothing.
unsafe fn cached_publisher(
    session: &z_owned_session_t,
    key: &z_view_keyexpr_t,
    sequenced: bool,
) -> ze_owned_advanced_publisher_t {
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = 8;
    options.sample_miss_detection.is_enabled = sequenced;
    let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
    assert_eq!(
        ze_declare_advanced_publisher(
            z_session_loan(session),
            &mut publisher,
            z_view_keyexpr_loan(key),
            &options,
        ),
        Z_OK
    );
    publisher
}

/// The samples `subscriber` lost that no miss listener is told of.
unsafe fn unattributed_losses(subscriber: &ze_owned_advanced_subscriber_t) -> u64 {
    let mut losses = zext_advanced_subscriber_losses_t {
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        struct_size: std::mem::size_of::<zext_advanced_subscriber_losses_t>(),
        unattributed: u64::MAX,
    };
    assert_eq!(
        zext_advanced_subscriber_get_losses(ze_advanced_subscriber_loan(subscriber), &mut losses),
        Z_OK
    );
    assert_eq!(
        losses.struct_size,
        std::mem::size_of::<zext_advanced_subscriber_losses_t>()
    );
    losses.unattributed
}

/// Put `word`, filled to [`PAYLOAD_BYTES`].
unsafe fn put(publisher: &ze_owned_advanced_publisher_t, word: &str) {
    let payload = CString::new(format!("{word:.<PAYLOAD_BYTES$}")).expect("a word has no nul");
    let mut bytes = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, payload.as_ptr()), Z_OK);
    assert_eq!(
        ze_advanced_publisher_put(
            ze_advanced_publisher_loan(publisher),
            z_bytes_move(&mut bytes),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
}

/// A subscriber of `session` on `key` asking for its history, declared over `words` lent
/// with `overflow`, once the publisher's cache has been declared to `session`, and turned until
/// the history's first `first` samples arrive. The subscriber and what it was delivered.
unsafe fn subscribed_with_history(
    world: &World,
    session: &z_owned_session_t,
    key: &z_view_keyexpr_t,
    words: &mut [u64],
    overflow: zext_history_overflow_t,
    released: &AtomicUsize,
    first: usize,
) -> (ze_owned_advanced_subscriber_t, Delivered) {
    // The cache's declaration crosses the link in the turns that follow its put; a get asked
    // before it has arrived ends with nothing.
    world.for_ms(CACHE_DECLARED_MS);
    let ext = zext_advanced_subscriber_options_t {
        storage: zext_history_storage_t {
            bytes: words.as_mut_ptr().cast(),
            len: std::mem::size_of_val(words),
            release: Some(count_release),
            release_context: released as *const AtomicUsize as *mut c_void,
            overflow,
            reserved: [0; 7],
        },
        ..zext_advanced_subscriber_options_t::DEFAULT
    };
    let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    options.history.max_samples = 8;
    options.recovery.is_enabled = false;
    let delivered: Delivered = Arc::new(Mutex::new(Vec::new()));
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(on_sample),
            Some(on_drop),
            Arc::into_raw(delivered.clone()) as *mut c_void,
        ),
        Z_OK
    );
    let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
    assert_eq!(
        zext_declare_advanced_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(key),
            z_closure_sample_move(&mut closure),
            &mut options,
            &ext,
        ),
        Z_OK
    );
    assert_eq!(released.load(Ordering::SeqCst), 0, "held while declared");
    world.until("the subscriber's history to arrive", || {
        delivered.lock().unwrap().len() >= first
    });
    (subscriber, delivered)
}

/// Lent bytes sized for `samples` samples of [`SAMPLE_BYTES`], as words.
fn lent_words(samples: usize) -> Vec<u64> {
    let mut bytes = 0;
    // SAFETY: `bytes` is a live local.
    let sized = unsafe { zext_advanced_subscriber_storage_size(samples, SAMPLE_BYTES, &mut bytes) };
    assert_eq!(sized, Z_OK, "a hold-back of {samples} samples fits");
    assert!(bytes > 0);
    vec![0; bytes.div_ceil(8)]
}

#[test]
fn lent_bytes_sized_for_the_history_deliver_it_whole_and_in_order() {
    let _program = crate::programs::admit();
    unsafe {
        let world = World::new();
        let streams = Streams::new();
        let (listener, dialler) = connected_pair(&world, &streams);
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/lent/whole".as_ptr()),
            Z_OK
        );
        let mut publisher = publisher_with_history(&listener, &key, true);
        let released = AtomicUsize::new(0);
        let mut words = lent_words(HISTORY.len());
        let (mut subscriber, delivered) = subscribed_with_history(
            &world,
            &dialler,
            &key,
            &mut words,
            ZEXT_HISTORY_EVICT_OLDEST,
            &released,
            HISTORY.len(),
        );
        assert_eq!(
            *delivered.lock().unwrap(),
            ["one", "two", "three", "four"],
            "the history the cache gave, whole and in the order it was put"
        );
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(
            released.load(Ordering::SeqCst),
            1,
            "released once, by its undeclare"
        );
        assert!(
            words.iter().any(|&word| word != 0),
            "the history was held back in the lent bytes"
        );
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
        world.close(dialler);
        world.close(listener);
    }
}

#[test]
fn lent_bytes_that_refuse_new_keep_the_first_and_go_on_live_past_the_rest() {
    let _program = crate::programs::admit();
    unsafe {
        let world = World::new();
        let streams = Streams::new();
        let (listener, dialler) = connected_pair(&world, &streams);
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/lent/refuse".as_ptr()),
            Z_OK
        );
        let mut publisher = publisher_with_history(&listener, &key, true);
        let released = AtomicUsize::new(0);
        let mut words = lent_words(1);
        let (mut subscriber, delivered) = subscribed_with_history(
            &world,
            &dialler,
            &key,
            &mut words,
            ZEXT_HISTORY_REFUSE_NEW,
            &released,
            1,
        );
        // Whatever else the get's end would deliver has arrived by now.
        world.for_ms(300);
        assert_eq!(
            *delivered.lock().unwrap(),
            ["one"],
            "the bytes held the first sample and refused the rest"
        );
        put(&publisher, "five");
        world.until("the live put to arrive", || {
            delivered.lock().unwrap().len() >= 2
        });
        assert_eq!(
            *delivered.lock().unwrap(),
            ["one", "five"],
            "a live sample goes on past the hole the refused ones left"
        );
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(released.load(Ordering::SeqCst), 1);
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
        world.close(dialler);
        world.close(listener);
    }
}

/// The histories of four publishers of one session, longer together than the bytes the subscriber was
/// lent, are each delivered whole and in order, once: over the link and within the session, whether
/// none of the four numbers its samples or one does, and two of them on one key. Turned red by a history handed on as the first
/// cache answers, which leaves the others' older samples behind.
///
/// Of a publisher whose cache answers as the link takes it, as an answer no link had room for is no
/// matter of the lent bytes'.
#[cfg(feature = "replay-cache")]
#[test]
fn four_histories_of_one_session_longer_than_the_lent_bytes_are_delivered_whole() {
    const KEYS: [&std::ffi::CStr; 4] = [
        c"demo/lent/four/a",
        c"demo/lent/four/b",
        c"demo/lent/four/c",
        c"demo/lent/four/c",
    ];
    let _program = crate::programs::admit();
    for (within, numbered) in [(false, 0), (true, 0), (false, 1), (true, 1)] {
        // A session's own cache answers it where the build answers a session itself.
        let answers_itself = cfg!(all(
            feature = "config-policy",
            feature = "local-queryable",
            feature = "local-subscriber"
        ));
        if within && !answers_itself {
            continue;
        }
        let named = format!("within {within}, {numbered} numbered");
        unsafe {
            let world = World::new();
            let streams = Streams::new();
            let (listener, dialler) = connected_pair(&world, &streams);
            let mut publishers: Vec<_> = (KEYS.iter().enumerate())
                .map(|(nth, text)| {
                    let mut key: z_view_keyexpr_t = std::mem::zeroed();
                    assert_eq!(z_view_keyexpr_from_str(&mut key, text.as_ptr()), Z_OK);
                    cached_publisher(&listener, &key, nth < numbered)
                })
                .collect();
            for word in HISTORY {
                for (nth, publisher) in publishers.iter().enumerate() {
                    put(publisher, &format!("{nth} {word}"));
                }
                // The transport takes each round before the next.
                world.for_ms(CACHE_DECLARED_MS);
            }
            let mut key: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/lent/four/*".as_ptr()),
                Z_OK
            );
            let released = AtomicUsize::new(0);
            let mut words = lent_words(3);
            let (mut subscriber, delivered) = subscribed_with_history(
                &world,
                if within { &listener } else { &dialler },
                &key,
                &mut words,
                ZEXT_HISTORY_EVICT_OLDEST,
                &released,
                1,
            );
            // All there is, and whatever comes twice, has arrived by now.
            world.for_ms(1000);
            let delivered = delivered.lock().unwrap().clone();
            assert_eq!(
                (delivered.len(), unattributed_losses(&subscriber)),
                (KEYS.len() * HISTORY.len(), 0),
                "{named}: {delivered:?}"
            );
            for nth in 0..KEYS.len() {
                let of = format!("{nth} ");
                let heard: Vec<_> = (delivered.iter())
                    .filter_map(|word| word.strip_prefix(&of))
                    .collect();
                assert_eq!(heard, HISTORY, "{named}: publisher {nth}");
            }
            assert_eq!(
                ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
                Z_OK
            );
            assert_eq!(released.load(Ordering::SeqCst), 1);
            for publisher in &mut publishers {
                assert_eq!(
                    ze_undeclare_advanced_publisher(ze_advanced_publisher_move(publisher)),
                    Z_OK
                );
            }
            world.close(dialler);
            world.close(listener);
        }
    }
}

#[test]
fn a_timestamped_history_longer_than_the_lent_bytes_is_delivered_whole() {
    let _program = crate::programs::admit();
    unsafe {
        let world = World::new();
        let streams = Streams::new();
        let (listener, dialler) = connected_pair(&world, &streams);
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/lent/stamped".as_ptr()),
            Z_OK
        );
        let mut publisher = publisher_with_history(&listener, &key, false);
        let released = AtomicUsize::new(0);
        let mut words = lent_words(1);
        let (mut subscriber, delivered) = subscribed_with_history(
            &world,
            &dialler,
            &key,
            &mut words,
            ZEXT_HISTORY_REFUSE_NEW,
            &released,
            HISTORY.len(),
        );
        assert_eq!(
            *delivered.lock().unwrap(),
            ["one", "two", "three", "four"],
            "what had no room was asked for again"
        );
        assert_eq!(
            unattributed_losses(&subscriber),
            0,
            "each sample of no sequence number came back"
        );
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(released.load(Ordering::SeqCst), 1);
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
        world.close(dialler);
        world.close(listener);
    }
}
