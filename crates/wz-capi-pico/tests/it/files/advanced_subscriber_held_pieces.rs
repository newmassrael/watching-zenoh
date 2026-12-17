// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! An advanced subscriber that holds back history samples longer than one of its chunks and hands
//! them to the program from where they lie, across two sessions: a listener whose advanced
//! publisher keeps the samples in its cache, and a dialler whose subscriber asks for them.
//!
//! ## What is measured
//!
//! - Each sample the history gives is handed with every byte the publisher put, in the order put.
//! - Its payload is as the build's `held-payload-pieces` policy says: under `whole`, the default,
//!   one piece the contiguous view answers for; under `fragments`, the pieces the sample lies in
//!   across the subscriber's chunks, more than one, which the contiguous view refuses.
//!
//! ## What keeps it non-vacuous
//!
//! Each payload is several times a chunk's bytes, so a sample held back lies across several
//! chunks; and the subscriber is declared once the cache's declaration has crossed the link, its
//! history waited for, so the samples the assertions read came through the hold-back. The
//! `fragments` leg is the build with `WZ_POLICY_HELD_PAYLOAD_PIECES=fragments` in its environment.
//! A leg states the value it expects in `WZ_TEST_HELD_PAYLOAD_PIECES`, which the test holds the
//! build's value to, so a leg whose build did not take its policy fails rather than repeating
//! the other; each sample's pieces are written to the test's output for the leg's report.

#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "advanced-lent-storage",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_pico::abi::z_view_slice_t;
use wz_capi_pico::advanced::{
    ze_advanced_publisher_loan, ze_advanced_publisher_move, ze_advanced_publisher_options_default,
    ze_advanced_publisher_options_t, ze_advanced_publisher_put, ze_advanced_subscriber_move,
    ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
    ze_declare_advanced_publisher, ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
    ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
};
use wz_capi_pico::history_storage::{
    zext_advanced_subscriber_options_t, zext_advanced_subscriber_storage_size,
    zext_declare_advanced_subscriber, zext_history_storage_t, ZEXT_HISTORY_EVICT_OLDEST,
};
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_get_contiguous_view, z_bytes_get_slice_iterator, z_bytes_move,
    z_bytes_slice_iterator_next, z_closure_sample, z_closure_sample_move, z_config_default,
    z_loaned_sample_t, z_owned_config_t, z_owned_session_t, z_sample_payload, z_session_loan,
    z_slice_data, z_slice_len, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    z_view_slice_loan, Z_OK,
};
use wz_session_core::policy::{HeldPayloadPieces, Original, SessionPolicy};

use crate::streams::Streams;
use crate::world::{Node, World};

/// How a payload was handed: its pieces, whether the contiguous view answered for it, and its
/// bytes read piece by piece.
type Handed = (usize, bool, Vec<u8>);

/// What the subscriber was handed.
type Delivered = Arc<Mutex<Vec<Handed>>>;

/// How many samples the publisher's cache keeps before the subscriber asks.
const SAMPLES: u8 = 3;

/// Each sample's payload: several times a chunk's bytes, so a held sample lies across chunks.
const PAYLOAD_BYTES: usize = 300;

/// The bytes a lent hold-back is sized for per sample: the payload, its key and room to spare.
const SAMPLE_BYTES: usize = 384;

/// World time past a publisher's declaration by which the dialler holds it: a few turns.
const CACHE_DECLARED_MS: u64 = 100;

/// The build's `held-payload-pieces`: the value a session of the pico ABI opens at, which the
/// build alone chooses.
fn held_pieces() -> HeldPayloadPieces {
    SessionPolicy::of_original(Original::ZenohPico).held_payload_pieces()
}

/// The payload of sample `n`: bytes no two samples share at any offset.
fn payload(n: u8) -> Vec<u8> {
    (0..PAYLOAD_BYTES)
        .map(|at| (at % 251) as u8 ^ n.wrapping_mul(0x5b))
        .collect()
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let delivered = &*(ctx as *const Mutex<Vec<Handed>>);
    let bytes = z_sample_payload(sample);
    let mut view: z_view_slice_t = std::mem::zeroed();
    let contiguous = z_bytes_get_contiguous_view(bytes, &mut view) == Z_OK;
    let mut pieces = 0usize;
    let mut read = Vec::new();
    let mut walk = z_bytes_get_slice_iterator(bytes);
    let mut piece: z_view_slice_t = std::mem::zeroed();
    while z_bytes_slice_iterator_next(&mut walk, &mut piece) {
        let loaned = z_view_slice_loan(&piece);
        let (data, len) = (z_slice_data(loaned), z_slice_len(loaned));
        if len != 0 {
            read.extend_from_slice(std::slice::from_raw_parts(data, len));
        }
        pieces += 1;
    }
    delivered.lock().unwrap().push((pieces, contiguous, read));
}

unsafe extern "C" fn on_drop(ctx: *mut c_void) {
    drop(Arc::from_raw(ctx as *const Mutex<Vec<Handed>>));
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

/// Two sessions of `world`: a listener and a dialler, each with its link up.
unsafe fn connected_pair(world: &World, streams: &Arc<Streams>) -> (Node, Node) {
    let listener = streams.open_listening(world, &mut config());
    let dialler = streams.open_dialling(world, &mut config());
    world.until("both links to come up", || {
        world.faces_up(&listener) > 0 && world.faces_up(&dialler) > 0
    });
    (listener, dialler)
}

/// An advanced publisher on `key` of `session` with a cache of eight samples, numbered, which has
/// put [`SAMPLES`] samples of [`payload`].
unsafe fn publisher_with_history(
    session: &z_owned_session_t,
    key: &z_view_keyexpr_t,
) -> ze_owned_advanced_publisher_t {
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = 8;
    options.sample_miss_detection.is_enabled = true;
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
    for n in 0..SAMPLES {
        let bytes_of = payload(n);
        let mut bytes = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut bytes, bytes_of.as_ptr(), bytes_of.len()),
            Z_OK
        );
        assert_eq!(
            ze_advanced_publisher_put(
                ze_advanced_publisher_loan(&publisher),
                z_bytes_move(&mut bytes),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
    }
    publisher
}

#[test]
fn held_samples_across_chunks_are_handed_whole_or_in_pieces_as_the_policy_says() {
    let _program = crate::programs::admit();
    unsafe {
        let world = World::new();
        let streams = Streams::new();
        let (listener, dialler) = connected_pair(&world, &streams);
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/held/pieces".as_ptr()),
            Z_OK
        );
        let mut publisher = publisher_with_history(&listener, &key);
        // The cache's declaration crosses the link in the turns that follow its put; a get asked
        // before it has arrived ends with nothing.
        world.for_ms(CACHE_DECLARED_MS);
        let mut sized = 0usize;
        assert_eq!(
            zext_advanced_subscriber_storage_size(usize::from(SAMPLES), SAMPLE_BYTES, &mut sized),
            Z_OK
        );
        let mut words = vec![0u64; sized.div_ceil(8)];
        let released = AtomicUsize::new(0);
        let ext = zext_advanced_subscriber_options_t {
            storage: zext_history_storage_t {
                bytes: words.as_mut_ptr().cast(),
                len: std::mem::size_of_val(words.as_slice()),
                release: Some(count_release),
                release_context: &released as *const AtomicUsize as *mut c_void,
                overflow: ZEXT_HISTORY_EVICT_OLDEST,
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
                z_session_loan(&*dialler),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                &mut options,
                &ext,
            ),
            Z_OK
        );
        world.until("the subscriber's history to arrive", || {
            delivered.lock().unwrap().len() >= usize::from(SAMPLES)
        });
        let handed = delivered.lock().unwrap().clone();
        let bytes: Vec<&[u8]> = handed
            .iter()
            .map(|(_, _, bytes)| bytes.as_slice())
            .collect();
        let put: Vec<Vec<u8>> = (0..SAMPLES).map(payload).collect();
        assert_eq!(bytes, put, "every byte put, in the order put");
        let policy = held_pieces();
        if let Ok(expected) = std::env::var("WZ_TEST_HELD_PAYLOAD_PIECES") {
            assert_eq!(policy.id(), expected, "the build took the leg's policy");
        }
        let pieces: Vec<usize> = handed.iter().map(|(pieces, _, _)| *pieces).collect();
        eprintln!("held-payload-pieces {}: pieces {pieces:?}", policy.id());
        for (pieces, contiguous, _) in &handed {
            if policy == HeldPayloadPieces::Fragments {
                assert!(*pieces > 1, "lent in the pieces it lies in: {pieces}");
                assert!(
                    !contiguous,
                    "the contiguous view refuses a payload of pieces"
                );
            } else {
                assert_eq!(*pieces, 1, "laid whole in one piece");
                assert!(*contiguous, "the contiguous view answers for one piece");
            }
        }
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(
            released.load(Ordering::SeqCst),
            1,
            "released by its undeclare"
        );
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
        world.close(dialler);
        world.close(listener);
    }
}
