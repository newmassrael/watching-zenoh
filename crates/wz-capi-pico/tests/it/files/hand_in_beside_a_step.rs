// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Bytes a program's own thread hands its transport in a build of one thread
//! (`single-thread`), while the thread that calls the library waits in a step: the library's calls
//! come from one thread at a time there, and what arrives comes when it comes.
//!
//! A library of one thread is entered by one thread at a time, so this file holds one test.

// The session is driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "single-thread"
))]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use wz_capi_pico::session_step::zext_session_step;
use wz_capi_pico::{z_session_loan, Z_OK};

use crate::heard_publisher::{config, step};
use crate::streams::Streams;
use crate::world::World;

/// How long the step's wait stands before the bytes come, so that it is a wait they end.
const LATER: Duration = Duration::from_millis(50);

/// The most a step waits, on the program's time, which stands: no bound but the bytes ends it.
const BOUND_MS: u32 = 60_000;

/// How long a wait nothing ends is let stand before the process is ended: a stall guard alone.
const STALL: Duration = Duration::from_secs(20);

/// The passes after which a session that just opened has nothing left to do.
const SETTLED: usize = 8;

/// A step that waits is ended by the bytes another thread of the program hands its transport.
/// CONTROL: the step is not over before they come. Turned red by a wake of the link's waits, or a
/// table of its links, behind the build's own lock, a flag there, whose wait no thread ends: the
/// stall guard then ends the process.
#[test]
fn bytes_another_thread_hands_in_end_the_wait_of_a_step() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: a config of this frame, which the open consumes.
    let listener = unsafe { streams.open_listening(&world, &mut config()) };
    for _ in 0..SETTLED {
        step(&listener);
    }
    let handed = AtomicBool::new(false);
    let (ended, stalled) = mpsc::channel::<()>();
    std::thread::scope(|threads| {
        threads.spawn(move || {
            if stalled.recv_timeout(STALL) == Err(mpsc::RecvTimeoutError::Timeout) {
                eprintln!("a step waits past the bytes handed to its link");
                std::process::abort();
            }
        });
        threads.spawn(|| {
            std::thread::sleep(LATER);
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
        drop(ended);
    });
    world.close(listener);
}
