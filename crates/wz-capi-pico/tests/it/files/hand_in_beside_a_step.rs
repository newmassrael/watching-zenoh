// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Bytes a program's own thread hands its transport in a build of one thread
//! (`single-thread`), while the thread that calls the library waits in a step: the library's calls
//! come from one thread at a time there, and what arrives comes when it comes. The two threads, the
//! locks between them and the wait are the model checker's (`wz_host_sync::model`).

// The session is driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "single-thread",
    feature = "model"
))]

use std::sync::atomic::{AtomicBool, Ordering};

use wz_capi_pico::session_step::zext_session_step;
use wz_capi_pico::{z_session_loan, Z_OK};
use wz_host_sync::model::{check_with, scope, Search};

use crate::heard_publisher::{config, step};
use crate::streams::Streams;
use crate::world::World;

/// The most a step waits, on the program's time, which stands: no bound but the bytes ends it.
const BOUND_MS: u32 = 60_000;

/// The passes after which a session that just opened has nothing left to do.
const SETTLED: usize = 8;

/// Every schedule that switches away from a thread that could go on at most once: a run opens and
/// closes a session, so a second switch is a search of many times the runs.
const SEARCH: Search = Search {
    preemptions: 1,
    runs: 100_000,
    stuck: wz_host_sync::model::STUCK,
    sampled: None,
    bounded: true,
};

/// A step that waits is ended by the bytes another thread of the program hands its transport,
/// wherever in the step the hand-in falls. Turned red by a wake of the link's waits, or a table of
/// its links, behind the build's own lock, a flag there: a take of it while the other thread holds
/// it fails the run, and a wait nothing ends is a deadlock the model reports.
#[test]
fn bytes_another_thread_hands_in_end_the_wait_of_a_step() {
    let _program = crate::programs::admit();
    check_with(SEARCH, || {
        let world = World::new();
        let streams = Streams::new();
        // SAFETY: a config of this frame, which the open consumes.
        let listener = unsafe { streams.open_listening(&world, &mut config()) };
        for _ in 0..SETTLED {
            step(&listener);
        }
        let handed = AtomicBool::new(false);
        scope(|threads| {
            threads.spawn(|| {
                handed.store(true, Ordering::SeqCst);
                // The length of a frame whose bytes do not come: the link has read and waits on.
                streams.dial_bare(&[16, 0]);
            });
            while !handed.load(Ordering::SeqCst) {
                // SAFETY: a session of the world, on its drive thread, and no report.
                let stepped = unsafe {
                    zext_session_step(z_session_loan(&*listener), BOUND_MS, std::ptr::null_mut())
                };
                assert_eq!(stepped, Z_OK, "a step that waits is ended by its input");
            }
        });
        world.close(listener);
    });
}
