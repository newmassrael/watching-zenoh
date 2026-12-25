// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two segment senders used at once, each by a thread of its own: what they share is the process's
//! pools, where a split joins each piece.

#![cfg(all(feature = "segment-sender", feature = "model"))]

use wz_capi_pico::result::Z_OK;
use wz_capi_pico::segment_sender::{zext_owned_segment_sender_t, ZEXT_SEGMENT_ROLLOVER_REFUSE};
use wz_host_sync::model::{check_with, scope, Search, STUCK};

use super::segment_sender_doors::{demo, expected_piece, message, release, split};

/// Two senders split a message each on a thread of its own, at once: every piece is joined whole
/// under its sender's number, in every schedule of the two that switches at most twice from a thread
/// that could go on. Each sender holds its own lock and joins its pieces in the process's pools, so
/// there the two meet. Turned red, in a build of one thread, by the pools' lock being the build's
/// own, a flag whose take fails while the other thread holds it.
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
