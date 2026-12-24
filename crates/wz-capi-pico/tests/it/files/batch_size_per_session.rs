// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session's batch size is what its configuration document states, read at open, and the
//! frames on its link follow it; zenoh-pico fixes the same number when it is built
//! (`vendor/zenoh-pico/cmake/feature_config.cmake` @
//! `set(BATCH_UNICAST_SIZE 2048 CACHE STRING "Use this to override the maximum unicast batch size")`).
//!
//! Three pairs of sessions are open at once in one simulated world (`crate::world`), each a
//! listening session and a dialling one over streams of the program's transport: one pair states
//! `PICO_UNICAST_BATCH_BYTES` as `SMALL` in the `zext/limits` of both configs' documents, one as
//! `LARGE`, and one states nothing and runs at what a session opens at: zenoh-pico's CMake default,
//! 2048, or the build's value where that is less. What is read is the stream link's framing, two
//! little-endian length bytes before each batch, of the bytes the dialling session hands its
//! transport, and not a number a session reports about itself. Each dialling session opens a
//! batching window and puts a burst of small samples, many batches' worth: every batch it sends,
//! its length bytes counted, is at most the pair's size, the largest is within one message of
//! it, and its InitSyn advertised that size. The two sides take the smaller of their two
//! advertisements, so both sides of a pair state the same document.
//!
//! One library serves every batch up to its build's ceiling, the largest value the limit's domain
//! holds, and no more: a document states a batch above or below what a session opens at, never
//! past that. The ceiling is 65535 (the two bytes the InitSyn carries it in) where the engine sizes
//! a link's buffers from the session's value, the build's own value where the engine lends them
//! from the session's arena under it (the cooperative engine, `limits-lent-at-open`), and what a
//! session opens at alone in a build that keeps its defaults. A batch at or below the ceiling opens on both sides and frames its link
//! to that size; one above it is refused by the document door before any open, the reader it
//! judges with names the limit, and a config handed it opens as if it had not been: its InitSyn
//! advertises what a session opens at.
//!
//! zenoh-pico's half of the comparison, a library built once per size, is
//! `scripts/pico-compare.sh batch`, which measures both on the wire the same way.
#![cfg(all(feature = "link-tcp", feature = "config-document"))]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_pico::config_policy::zext_config_apply_document;
use wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move, z_config_default,
    z_config_drop, z_config_loan_mut, z_config_move, z_declare_subscriber, z_loaned_sample_t,
    z_owned_bytes_t, z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_put,
    z_session_loan, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_batch_start, zp_batch_stop, ZResult,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_session_core::caps::PICO_UNICAST_BATCH_BYTES;
use wz_session_core::json5;
use wz_session_core::limit_binding::{opening_value, LimitSpec};
use wz_session_core::limits::{PicoUnicastBatchBytes, SessionLimits};
use wz_session_core::policy::SessionPolicy;
use wz_session_core::policy_document::{self, Reason};

use crate::streams::Streams;
use crate::wire::{batch_size, batches, dialled, Handshake};
use crate::world::{Node, World};

/// The two sizes the documents state: one below pico's default and one above it, so that a
/// size the build fixed would fail one of the two pairs whichever it is.
const SMALL: usize = 512;
const LARGE: usize = 8192;
/// The puts of one burst: a few batches of the largest size, and many of the smallest.
const BURST: usize = 1200;
/// The bytes of a burst sample's payload (`sample-{n:08}`), less than what it takes of a batch.
const SAMPLE_PAYLOAD_BYTES: usize = 15;
/// How far below its size the largest batch of a burst may stay: a batch is sent when the next
/// message does not fit, so what is left unused is less than one message, and a message of the
/// burst (a frame's share of a short key and a fifteen-byte payload) is well inside this.
const ONE_MESSAGE_AT_MOST: usize = 128;
/// The bytes a stream link writes before each batch, which the batch size counts.
const LENGTH_BYTES: usize = 2;
/// The puts between two turns of the world, in which the listening session reads what came.
const PUTS_A_TURN: usize = 16;

const KEYS: &CStr = c"batch/size/*";
const PROBE_KEY: &CStr = c"batch/size/probe";
const BURST_KEY: &CStr = c"batch/size/burst";

/// The batch a session opens at where nothing states one: zenoh-pico's CMake default
/// (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(BATCH_UNICAST_SIZE 2048`), or the
/// build's value, the bound, where that is less.
fn opened() -> usize {
    opening_value(2048, PICO_UNICAST_BATCH_BYTES)
}

/// The document whose `zext/limits` states `batch` as the session's batch size.
fn document(batch: usize) -> CString {
    CString::new(format!(
        r#"{{"zext": {{"limits": {{"PICO_UNICAST_BATCH_BYTES": {batch}}}}}}}"#
    ))
    .expect("a document with no NUL")
}

/// Whether the build lets a later stage state `batch` as the session's batch size: a build that
/// keeps its defaults alone (`WZ_LIMIT_DOMAINS`) admits only its own value.
fn admits(batch: usize) -> bool {
    let mut limits = SessionLimits::defaults();
    limits.select_pico_unicast_batch_bytes(batch).is_ok()
}

/// The largest batch a document may state in this build: the top of the limit's domain.
fn ceiling() -> usize {
    PicoUnicastBatchBytes::DOMAIN
        .integers()
        .expect("the batch size is a parameter with whole values")
        .1
}

/// What the document door answers `config` handed a document that states `batch`.
fn apply(config: &mut z_owned_config_t, batch: usize) -> ZResult {
    let text = document(batch);
    // SAFETY: a live config and a C string.
    unsafe { zext_config_apply_document(z_config_loan_mut(config), text.as_ptr()) }
}

/// A config handed the document that states `stated` when there is one.
fn config(stated: Option<usize>) -> z_owned_config_t {
    // SAFETY: a zeroed owned config is the gravestone, which the door overwrites.
    let mut cfg = unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        cfg
    };
    if let Some(batch) = stated {
        assert_eq!(
            apply(&mut cfg, batch),
            Z_OK,
            "the document door takes a batch size of {batch}"
        );
    }
    cfg
}

/// The payload bytes of the samples a subscriber heard, by key: the probes and the burst's.
#[derive(Default)]
struct Heard {
    probes: AtomicUsize,
    burst: AtomicUsize,
}

unsafe extern "C" fn count_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    use wz_capi_pico::{z_bytes_len, z_sample_payload};
    // SAFETY: a loan of the sample and the counter the subscriber holds.
    let (heard, bytes) = unsafe {
        let heard = &*ctx.cast_const().cast::<Heard>();
        (heard, z_bytes_len(z_sample_payload(sample)))
    };
    if bytes == SAMPLE_PAYLOAD_BYTES {
        heard.burst.fetch_add(1, Ordering::SeqCst);
    } else {
        heard.probes.fetch_add(1, Ordering::SeqCst);
    }
}

unsafe extern "C" fn release_counter(ctx: *mut c_void) {
    // SAFETY: the reference the subscriber was handed, let go of once.
    drop(unsafe { Arc::from_raw(ctx.cast_const().cast::<Heard>()) });
}

fn put(session: &z_owned_session_t, key: &CStr, text: &CStr) -> ZResult {
    // SAFETY: a live session, C strings, and handles of this frame.
    unsafe {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut payload),
            std::ptr::null(),
        )
    }
}

fn subscribe(session: &z_owned_session_t, heard: &Arc<Heard>) -> z_owned_subscriber_t {
    // SAFETY: a live session, a C string, handles of this frame, and a counter whose reference
    // the closure owns.
    unsafe {
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(count_sample),
                Some(release_counter),
                Arc::into_raw(heard.clone()) as *mut c_void,
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, KEYS.as_ptr()), Z_OK);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(session),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        subscriber
    }
}

/// A listening session and a dialling one, both handed the same document.
struct Pair {
    /// The batch size the documents state, or `None` for configs handed no document.
    stated: Option<usize>,
    listener: Node,
    dialler: Node,
    subscriber: z_owned_subscriber_t,
    heard: Arc<Heard>,
    /// The dialling session's index among those of the streams.
    session: usize,
}

impl Pair {
    fn open(world: &World, streams: &Arc<Streams>, port: u16, stated: Option<usize>) -> Self {
        let at = Streams::at(port);
        // SAFETY: fresh configs, which the opens consume.
        let listener =
            unsafe { streams.open_with(world, &mut config(stated), &[(Z_CONFIG_LISTEN_KEY, &at)]) }
                .expect("the listening session opens");
        let heard = Arc::new(Heard::default());
        let subscriber = subscribe(&listener, &heard);
        let session = streams.next_session();
        streams.record_next();
        // SAFETY: as above.
        let dialler = unsafe {
            streams.open_with(world, &mut config(stated), &[(Z_CONFIG_CONNECT_KEY, &at)])
        }
        .expect("the dialling session opens");
        Self {
            stated,
            listener,
            dialler,
            subscriber,
            heard,
            session,
        }
    }

    /// The batch size both sides advertise, which is the one they take.
    fn batch(&self) -> usize {
        self.stated.unwrap_or_else(opened)
    }

    /// The puts of this pair's burst: [`BURST`], or as many as two of its batches hold of their
    /// payloads alone where that is more, so a burst fills a batch of the pair's size whatever the
    /// build's is (a host profile states 65535, past what [`BURST`] samples fill).
    fn burst_len(&self) -> usize {
        BURST.max(2 * self.batch() / SAMPLE_PAYLOAD_BYTES)
    }

    /// Puts until the listening session hears one, then a burst inside a batching window, every
    /// sample of which arrives.
    fn burst(&self, world: &World) {
        world.until("the dialler's link to come up", || {
            world.faces_up(&self.dialler) > 0
        });
        world.every_until(
            "a probe to cross the link",
            25,
            || assert_eq!(put(&self.dialler, PROBE_KEY, c"probe"), Z_OK),
            || self.heard.probes.load(Ordering::SeqCst) > 0,
        );
        // SAFETY: a live session.
        let session = unsafe { z_session_loan(&*self.dialler) };
        // SAFETY: as above.
        assert_eq!(unsafe { zp_batch_start(session) }, Z_OK);
        let burst = self.burst_len();
        for n in 0..burst {
            let text = CString::new(format!("sample-{n:08}")).expect("a payload");
            assert_eq!(put(&self.dialler, BURST_KEY, &text), Z_OK);
            if n % PUTS_A_TURN == 0 {
                world.turn();
            }
        }
        // SAFETY: as above.
        assert_eq!(unsafe { zp_batch_stop(session) }, Z_OK);
        world.until("every sample of the burst to arrive", || {
            self.heard.burst.load(Ordering::SeqCst) == burst
        });
    }

    /// The batches the dialling session sent are held to the pair's size.
    fn check(&self, streams: &Streams) {
        let batch = self.batch();
        let sent = streams.sent_by(self.session).concat();
        let handshake = Handshake::read(&sent).expect("a whole handshake");
        assert_eq!(
            usize::from(batch_size(&handshake.init)),
            batch,
            "the dialling session stating {:?} advertises {batch} in its InitSyn",
            self.stated
        );
        let sizes = batches(&sent);
        let sizes: Vec<usize> = sizes
            .iter()
            .map(|bytes| bytes.len() + LENGTH_BYTES)
            .collect();
        let largest = sizes.iter().copied().max().unwrap_or(0);
        assert!(
            (batch - ONE_MESSAGE_AT_MOST..=batch).contains(&largest),
            "the largest of the {} batches of the pair stating {:?}, under a burst of {}, is \
             {largest} bytes: past {batch}, or more than one message short of it",
            sizes.len(),
            self.stated,
            self.burst_len()
        );
    }

    fn close(mut self, world: &World) {
        // SAFETY: a live subscriber, undeclared once.
        unsafe { z_undeclare_subscriber(z_subscriber_move(&mut self.subscriber)) };
        world.close(self.dialler);
        world.close(self.listener);
    }
}

/// Turned red by a session that frames its link to its build's number, or to another session's of
/// the same process.
#[test]
fn each_session_frames_its_link_to_the_batch_its_document_states() {
    let _program = crate::programs::admit();
    let ceiling = ceiling();
    let singleton = PicoUnicastBatchBytes::DOMAIN.is_singleton();
    let (taken, refused): (Vec<usize>, Vec<usize>) =
        [SMALL, LARGE].into_iter().partition(|&batch| admits(batch));
    // Where a session may choose, what it may choose is every batch up to the ceiling.
    if !singleton {
        for batch in [SMALL, LARGE] {
            assert_eq!(
                admits(batch),
                batch <= ceiling,
                "a batch of {batch} against a ceiling of {ceiling}"
            );
        }
    }
    // A batch the build does not admit is refused by the document door, before any open.
    for batch in refused {
        let mut cfg = config(None);
        assert_eq!(
            apply(&mut cfg, batch),
            Z_ERR_CONFIG_INVALID_VALUE,
            "the document door refuses a batch of {batch} against a ceiling of {ceiling}"
        );
        // SAFETY: a live config, dropped once.
        unsafe { z_config_drop(z_config_move(&mut cfg)) };
    }
    // Every pair is open before the first burst, so each size is a session's and not the
    // process's. The pair that states nothing runs at what a session opens at, under the
    // ceiling the engine lends the buffers under.
    let world = World::new();
    let streams = Streams::new();
    let pairs: Vec<Pair> = (7447..)
        .zip(taken.into_iter().map(Some).chain([None]))
        .map(|(port, stated)| Pair::open(&world, &streams, port, stated))
        .collect();
    for pair in &pairs {
        pair.burst(&world);
    }
    for pair in &pairs {
        pair.check(&streams);
    }
    for pair in pairs {
        pair.close(&world);
    }
}

/// The reader the document door judges with names the limit it refuses, and the door leaves the
/// config as it was, so the session it opens advertises the batch a session opens at. Turned red
/// by a door that takes the document, or keeps a part of one it refused.
#[test]
fn a_document_stating_a_batch_past_the_builds_ceiling_is_refused_by_name() {
    let _program = crate::programs::admit();
    let past = ceiling() + 1;
    let text = document(past);

    let tree = json5::parse(text.to_str().expect("text")).expect("the document is JSON5");
    let refusals = match policy_document::resolve_document(SessionPolicy::from_build(), &tree) {
        Ok(_) => panic!("a batch size of {past} past the ceiling is taken"),
        Err(refusals) => refusals,
    };
    assert!(
        refusals.iter().any(|refusal| matches!(
            refusal.reason,
            Reason::LimitOutsideDomain {
                limit: "PICO_UNICAST_BATCH_BYTES",
                ..
            }
        )),
        "the refusal names the batch size: {refusals}"
    );
    assert!(
        refusals.to_string().contains("PICO_UNICAST_BATCH_BYTES"),
        "{refusals}"
    );

    let handshake = dialled(|config| {
        assert_eq!(
            apply(config, past),
            Z_ERR_CONFIG_INVALID_VALUE,
            "the document door refuses a batch size past the ceiling"
        );
    });
    assert_eq!(
        usize::from(batch_size(&handshake.init)),
        opened(),
        "a config whose document was refused opens at the batch a session opens at"
    );
}
