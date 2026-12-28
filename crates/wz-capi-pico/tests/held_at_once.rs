// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a host's program holds at once in the build's own pools, at the limits' defaults: a thousand
//! samples of one session's subscriber, and a thousand replies of one get, each kept past its
//! callback as a channel keeps it and none let go before the last arrived. zenoh-pico keeps each on
//! its heap, bounded by no count.
//!
//! A process of its own, as the pools are the process's and no test of it states their counts. The
//! sessions are sessions of a simulated world (`world`) over streams of the program's transport
//! (`streams`): the pools are the subject, and no socket of the host is opened.

#![cfg(all(
    feature = "link-tcp",
    feature = "os-host",
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    any(unix, windows)
))]

use wz_test_panics as _;

#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_len, z_bytes_move, z_closure_query, z_closure_query_move,
    z_closure_reply, z_closure_reply_move, z_closure_sample, z_closure_sample_move,
    z_config_default, z_declare_queryable, z_declare_subscriber, z_get, z_get_options_default,
    z_get_options_t, z_loaned_query_t, z_loaned_reply_t, z_loaned_sample_t, z_owned_bytes_t,
    z_owned_config_t, z_owned_query_t, z_owned_queryable_t, z_owned_reply_t, z_owned_sample_t,
    z_owned_subscriber_t, z_put, z_query_consolidation_none, z_query_drop, z_query_loan,
    z_query_move, z_query_reply, z_query_take_from_loaned, z_queryable_move, z_reply_drop,
    z_reply_is_ok, z_reply_loan, z_reply_move, z_reply_ok, z_reply_take_from_loaned, z_sample_drop,
    z_sample_loan, z_sample_move, z_sample_payload, z_sample_take_from_loaned, z_session_loan,
    z_subscriber_move, z_undeclare_queryable, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
};
use wz_session_core::caps;

use streams::Streams;
use world::World;

/// How many a program holds at once here: past every count an image's pools hold, and past the bytes of
/// their arena.
const HELD: usize = 1_000;

/// The bytes each sample carries, under the largest message a session of the default build rejoins,
/// and each reply, under the largest one its session answers with (`MAX_REPLY_PAYLOAD_BYTES`).
const BYTES: usize = 3_000;
const REPLY_BYTES: usize = 1_000;

/// World time past a declaration by which the other session holds it: a few turns.
const DECLARED_MS: u64 = 100;

/// What the subscriber's callback and the get's kept.
#[derive(Default)]
struct Kept {
    samples: Mutex<Vec<z_owned_sample_t>>,
    replies: Mutex<Vec<z_owned_reply_t>>,
    query: Mutex<Option<z_owned_query_t>>,
    ended: AtomicBool,
}

unsafe extern "C" fn keep_sample(sample: *const z_loaned_sample_t, kept: *mut c_void) {
    // SAFETY: the context outlives the session, the sample is lent for the call.
    unsafe {
        let mut owned: z_owned_sample_t = std::mem::zeroed();
        assert_eq!(
            z_sample_take_from_loaned(&mut owned, sample.cast_mut()),
            Z_OK
        );
        (*kept.cast::<Kept>()).samples.lock().unwrap().push(owned);
    }
}

unsafe extern "C" fn keep_reply(reply: *mut z_loaned_reply_t, kept: *mut c_void) {
    // SAFETY: as `keep_sample`'s.
    unsafe {
        let mut owned: z_owned_reply_t = std::mem::zeroed();
        assert_eq!(z_reply_take_from_loaned(&mut owned, reply), Z_OK);
        (*kept.cast::<Kept>()).replies.lock().unwrap().push(owned);
    }
}

unsafe extern "C" fn keep_query(query: *const z_loaned_query_t, kept: *mut c_void) {
    // SAFETY: as `keep_sample`'s.
    unsafe {
        let mut owned: z_owned_query_t = std::mem::zeroed();
        assert_eq!(z_query_take_from_loaned(&mut owned, query.cast_mut()), Z_OK);
        *(*kept.cast::<Kept>()).query.lock().unwrap() = Some(owned);
    }
}

unsafe extern "C" fn get_ended(kept: *mut c_void) {
    // SAFETY: as `keep_sample`'s.
    unsafe { (*kept.cast::<Kept>()).ended.store(true, Ordering::SeqCst) };
}

/// A payload of `len` bytes, at most [`BYTES`].
unsafe fn payload(len: usize) -> z_owned_bytes_t {
    let source = [0x5a_u8; BYTES];
    assert!(len <= BYTES);
    // SAFETY: the output is a live local and the source holds its bytes.
    unsafe {
        let mut bytes: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut bytes, source.as_ptr(), len),
            Z_OK
        );
        bytes
    }
}

/// Every sample of a thousand puts and every reply of a thousand answers is held whole at once. Turned red
/// by the pools of a host kept at an image's counts, whose nineteenth take is refused.
#[test]
fn a_program_holds_a_thousand_samples_and_a_thousand_replies_at_once() {
    for (id, count, least) in [
        ("HELD_SAMPLES", caps::HELD_SAMPLES, HELD),
        ("HELD_REPLIES", caps::HELD_REPLIES, HELD),
        (
            "HELD_PAYLOAD_BYTES",
            caps::HELD_PAYLOAD_BYTES,
            HELD * (BYTES + REPLY_BYTES + 1_024),
        ),
    ] {
        assert!(count >= least, "the build states {id} at {count}");
    }
    let kept = Kept::default();
    let context = std::ptr::from_ref(&kept).cast_mut().cast::<c_void>();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: every owned value is made and dropped or moved through its own doors, once; the context
    // outlives the sessions, closed below.
    unsafe {
        let config = || {
            let mut config: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            config
        };
        let far = streams.open_listening(&world, &mut config());
        let near = streams.open_dialling(&world, &mut config());
        world.until("the dialer's link to come up", || world.faces_up(&near) > 0);
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"held/a".as_ptr()), Z_OK);
        let key = z_view_keyexpr_loan(&key);

        let mut on_sample = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut on_sample, Some(keep_sample), None, context),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*near),
                &mut subscriber,
                key,
                z_closure_sample_move(&mut on_sample),
                std::ptr::null(),
            ),
            Z_OK
        );
        let mut on_query = std::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut on_query, Some(keep_query), None, context),
            Z_OK
        );
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*far),
                &mut queryable,
                key,
                z_closure_query_move(&mut on_query),
                std::ptr::null(),
            ),
            Z_OK
        );
        world.for_ms(DECLARED_MS);

        for sent in 1..=HELD {
            let mut bytes = payload(BYTES);
            assert_eq!(
                z_put(
                    z_session_loan(&*far),
                    key,
                    z_bytes_move(&mut bytes),
                    std::ptr::null()
                ),
                Z_OK
            );
            world.until("the put to arrive", || {
                kept.samples.lock().unwrap().len() == sent
            });
        }

        let mut on_reply = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(&mut on_reply, Some(keep_reply), Some(get_ended), context),
            Z_OK
        );
        let mut options: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut options);
        options.timeout_ms = 600_000;
        // The replies are of one key, of which any other consolidation hands over the last alone.
        options.consolidation = z_query_consolidation_none();
        assert_eq!(
            z_get(
                z_session_loan(&*near),
                key,
                std::ptr::null(),
                z_closure_reply_move(&mut on_reply),
                &mut options,
            ),
            Z_OK
        );
        world.until("the query to arrive", || {
            kept.query.lock().unwrap().is_some()
        });
        let mut query = kept.query.lock().unwrap().take().expect("the query kept");
        for sent in 1..=HELD {
            let mut bytes = payload(REPLY_BYTES);
            assert_eq!(
                z_query_reply(
                    z_query_loan(&query),
                    key,
                    z_bytes_move(&mut bytes),
                    std::ptr::null()
                ),
                Z_OK
            );
            world.until("the reply to arrive", || {
                kept.replies.lock().unwrap().len() == sent
            });
        }
        z_query_drop(z_query_move(&mut query));
        world.until("the get to end", || kept.ended.load(Ordering::SeqCst));

        let mut samples = std::mem::take(&mut *kept.samples.lock().unwrap());
        let mut replies = std::mem::take(&mut *kept.replies.lock().unwrap());
        assert_eq!((samples.len(), replies.len()), (HELD, HELD));
        for sample in &samples {
            assert_eq!(z_bytes_len(z_sample_payload(z_sample_loan(sample))), BYTES);
        }
        for reply in &replies {
            let reply = z_reply_loan(reply);
            assert!(z_reply_is_ok(reply));
            assert_eq!(
                z_bytes_len(z_sample_payload(z_reply_ok(reply))),
                REPLY_BYTES
            );
        }
        for sample in &mut samples {
            z_sample_drop(z_sample_move(sample));
        }
        for reply in &mut replies {
            z_reply_drop(z_reply_move(reply));
        }
        assert_eq!(
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(
            z_undeclare_queryable(z_queryable_move(&mut queryable)),
            Z_OK
        );
        world.close(near);
        world.close(far);
    }
}
