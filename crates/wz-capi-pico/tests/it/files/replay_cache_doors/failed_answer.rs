// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a replay subscriber tells its program of a publisher whose answer ends with an error: the
//! publisher here is a queryable of the test's own on the asked key, which answers a part of its
//! history and an error, or the whole.

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_move, z_closure_query, z_closure_query_move, z_config_loan_mut,
    z_declare_queryable, z_loaned_query_t, z_owned_bytes_t, z_owned_closure_query_t,
    z_owned_queryable_t, z_query_keyexpr, z_query_reply, z_query_reply_err, z_queryable_move,
    z_undeclare_queryable, zp_config_insert, Z_CONFIG_MODE_KEY,
};
use wz_session_core::policy::ReplayReplyShape;

use super::*;

/// [`super::KEY`] followed by [`super::SUFFIX`].
const ASKED: &CStr = c"demo/replay/one/replay-ask";
/// The counters of the whole history, and how many of them an answer that fails brings.
const WHOLE: u64 = 5;
const PART: u64 = 3;

/// How the store answers, and how often it was asked.
#[derive(Default)]
struct Store {
    fails: AtomicBool,
    asked: AtomicUsize,
}

/// The counters a store answers: none in a build whose replies are pieces, which this store does not
/// cut.
fn answered(most: u64) -> Vec<u64> {
    match SessionPolicy::from_build().replay_reply_shape() {
        ReplayReplyShape::FramePerSample => (1..=most).collect(),
        ReplayReplyShape::Segmented => Vec::new(),
    }
}

unsafe fn payload(bytes: &[u8]) -> z_owned_bytes_t {
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len()),
        Z_OK
    );
    payload
}

unsafe extern "C" fn on_query(query: *const z_loaned_query_t, context: *mut c_void) {
    let store = &*context.cast_const().cast::<Store>();
    store.asked.fetch_add(1, Ordering::SeqCst);
    let fails = store.fails.load(Ordering::SeqCst);
    for counter in answered(if fails { PART } else { WHOLE }) {
        let mut value = payload(&frame(counter));
        let key = z_query_keyexpr(query);
        assert_eq!(
            z_query_reply(query, key, z_bytes_move(&mut value), std::ptr::null()),
            Z_OK
        );
    }
    if fails {
        let mut why = payload(b"no more");
        assert_eq!(
            z_query_reply_err(query, z_bytes_move(&mut why), std::ptr::null()),
            Z_OK
        );
    }
}

unsafe extern "C" fn on_query_drop(context: *mut c_void) {
    drop(Arc::from_raw(context.cast_const().cast::<Store>()));
}

/// A round whose answer ends with an error is abandoned and counted, once for each time its publisher
/// came, and never said to be live; the publisher is asked once each time it comes, not again and
/// again; and the round of its whole answer is live, each value handed on once. The CONTROLS are what
/// the failed answers brought and that last round. Turned red by an error read as the end of a whole
/// answer (`on_reply`), by an ask the subscriber makes of itself after one, or by a round counted
/// twice.
#[test]
fn an_answer_that_ends_with_an_error_abandons_its_round() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs, sessions and handles, let go of before the test ends; the store's share
    // is freed once by its queryable's drop.
    unsafe {
        let node = streams.open_listening(&world, &mut config());
        let store = Arc::new(Store::default());
        store.fails.store(true, Ordering::SeqCst);
        let mut closure: z_owned_closure_query_t = std::mem::zeroed();
        let context = Arc::into_raw(Arc::clone(&store))
            .cast_mut()
            .cast::<c_void>();
        assert_eq!(
            z_closure_query(&mut closure, Some(on_query), Some(on_query_drop), context),
            Z_OK
        );
        let key = view(ASKED);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*node),
                &mut queryable,
                z_view_keyexpr_loan(&key),
                z_closure_query_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        // A client dials its node again once the link to it is lost.
        let mut cfg = config();
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                c"client".as_ptr()
            ),
            Z_OK
        );
        let listener = Listener::on(streams.open_dialling(&world, &mut cfg));
        for failed in 1..=2_u64 {
            listener.wait(&world, "the round of a failed answer to end", |_| {
                assert_ne!(listener.phase(), ZEXT_REPLAY_ROUND_LIVE);
                listener.counts().abandoned == failed
            });
            assert_eq!(listener.phase(), ZEXT_REPLAY_ROUND_ABANDONED);
            // Turns enough for an ask the subscriber would make of itself.
            for _ in 0..20 {
                world.for_ms(50);
                listener.wait(&world, "a turn", |_| true);
            }
            assert_eq!(store.asked.load(Ordering::SeqCst) as u64, failed);
            assert_eq!(listener.counts().abandoned, failed);
            assert_eq!(listener.phase(), ZEXT_REPLAY_ROUND_ABANDONED);
            assert_eq!(replays(&listener.seen.lock().unwrap()), answered(PART));
            store.fails.store(failed < 2, Ordering::SeqCst);
            streams.lose();
            world.until("the store's session to see its link go", || {
                world.faces_up(&node) == 0
            });
        }
        let got = listener.wait(&world, "the round of the whole answer to end", |_| {
            listener.phase() == ZEXT_REPLAY_ROUND_LIVE
        });
        assert_eq!(replays(&got), answered(WHOLE), "each once");
        assert_eq!(got.len(), answered(WHOLE).len());
        assert_eq!(listener.counts().abandoned, 2);
        assert_eq!(store.asked.load(Ordering::SeqCst), 3);
        listener.finish(&world);
        z_undeclare_queryable(z_queryable_move(&mut queryable));
        world.close(node);
    }
}
