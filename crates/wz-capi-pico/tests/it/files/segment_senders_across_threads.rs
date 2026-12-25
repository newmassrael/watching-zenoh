// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two segment senders used at once, each by a thread of its own: what they share is the process's
//! pools, where a split joins each piece, and in a build of one thread the lock their splits share.

#![cfg(all(feature = "segment-sender", feature = "model"))]

use std::ffi::c_void;

use wz_capi_pico::result::{ZResult, Z_OK};
use wz_capi_pico::segment_sender::{
    zext_owned_segment_sender_t, zext_segment_sender_loan, zext_segment_sender_split,
    ZEXT_SEGMENT_ROLLOVER_REFUSE,
};
use wz_host_sync::model::{check_with, scope, Search, STUCK};

use super::segment_sender_doors::{demo, expected_piece, message, release, split};

/// Two senders split a message each on a thread of its own, at once: every piece is joined whole
/// under its sender's number, in every schedule of the two that switches at most twice from a thread
/// that could go on. Each sender holds its own lock and joins its pieces in the process's pools, so
/// there the two meet. Turned red, in a build of one thread, by a join or a give-back outside the
/// lock the splits share: the pools' own is a flag there, whose take fails while the other thread
/// holds it.
#[test]
fn two_senders_split_at_once_on_threads_of_their_own() {
    let _program = crate::programs::admit();
    let search = Search {
        preemptions: 2,
        runs: 100_000,
        stuck: STUCK,
        sampled: None,
        bounded: true,
    };
    let runs = check_with(search, || {
        // SAFETY: each thread's sender is its own, made before the threads and dropped after them.
        unsafe {
            let mut senders = [1, 2].map(|first| demo(first, ZEXT_SEGMENT_ROLLOVER_REFUSE));
            scope(|threads| {
                for (sender, first) in senders.iter().zip([1_u8, 2]) {
                    let at = core::ptr::from_ref(sender) as usize;
                    threads.spawn(move || {
                        let msg = message(5);
                        let outcome = split(&*(at as *const zext_owned_segment_sender_t), &msg, 8);
                        assert_eq!(outcome.rc, Z_OK, "{}", outcome.refusal);
                        assert_eq!(outcome.pieces, [expected_piece(first, &msg, 8, 0)]);
                    });
                }
            });
            for sender in &mut senders {
                release(sender);
            }
        }
    });
    assert!(runs > 1, "CONTROL: more than one schedule was run");
}

/// What a callback that splits on another sender is given, and the pieces it saw.
struct Beside {
    sender: zext_owned_segment_sender_t,
    outer: Vec<Vec<u8>>,
    inner: Vec<Vec<u8>>,
}

/// Splits a message of its own on the sender beside, then keeps the piece it was handed.
unsafe extern "C" fn split_beside(piece: *const u8, len: usize, context: *mut c_void) -> ZResult {
    let beside = &mut *context.cast::<Beside>();
    let outcome = split(&beside.sender, &message(2), 8);
    beside.inner.extend(outcome.pieces);
    beside
        .outer
        .push(std::slice::from_raw_parts(piece, len).to_vec());
    outcome.rc
}

/// A callback splits on another sender: both messages come out whole, the piece the callback was
/// handed still there after the split inside it. Turned red, in a build of one thread, by the lock
/// the splits share being held while the callback runs, which waits on itself.
#[test]
fn a_callback_splits_on_another_sender() {
    let _program = crate::programs::admit();
    let search = Search {
        preemptions: 0,
        runs: 1,
        stuck: STUCK,
        sampled: None,
        bounded: true,
    };
    check_with(search, || {
        // SAFETY: both senders are made here and dropped before this returns, and the callback's
        // context outlives the split.
        unsafe {
            let mut sender = demo(1, ZEXT_SEGMENT_ROLLOVER_REFUSE);
            let mut beside = Beside {
                sender: demo(2, ZEXT_SEGMENT_ROLLOVER_REFUSE),
                outer: Vec::new(),
                inner: Vec::new(),
            };
            let msg = message(5);
            let rc = zext_segment_sender_split(
                zext_segment_sender_loan(&sender),
                msg.as_ptr(),
                msg.len(),
                8,
                Some(split_beside),
                (&raw mut beside).cast::<c_void>(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            assert_eq!(rc, Z_OK);
            assert_eq!(beside.outer, [expected_piece(1, &msg, 8, 0)]);
            assert_eq!(beside.inner, [expected_piece(2, &message(2), 8, 0)]);
            release(&mut beside.sender);
            release(&mut sender);
        }
    });
}
