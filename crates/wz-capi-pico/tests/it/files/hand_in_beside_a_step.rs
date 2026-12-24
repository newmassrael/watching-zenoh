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
use std::sync::Arc;

use wz_capi_pico::session_step::zext_session_step;
use wz_capi_pico::{
    z_close, z_config_loan_mut, z_config_move, z_open, z_owned_session_t, z_session_drop,
    z_session_loan, z_session_loan_mut, z_session_move, zp_config_insert, Z_CONFIG_LISTEN_KEY,
    Z_OK,
};
use wz_host_sync::model::{check_with, now_ns, scope, Search, STUCK};

use crate::heard_publisher::config;
use crate::streams::Streams;

/// The bound the program gives a step: the session's own wait of a quiet link is the shorter.
const BOUND_MS: u32 = 60_000;

/// Every schedule that switches away from a thread that could go on at most once: a run opens and
/// closes a session, so a second switch is a search of many times the runs.
const SEARCH: Search = Search {
    preemptions: 1,
    runs: 100_000,
    stuck: STUCK,
    sampled: None,
    bounded: true,
};

/// A session that listens on the streams' locator and reads as the library drives it, which waits
/// in a step for a quiet link: one its application drives waits in none.
///
/// # Safety
/// `streams` outlives the session.
unsafe fn listening(streams: &Arc<Streams>) -> z_owned_session_t {
    // SAFETY: a config and a session of this frame, each written by a door before it is read.
    unsafe {
        let mut config = config();
        let listens = zp_config_insert(
            z_config_loan_mut(&mut config),
            Z_CONFIG_LISTEN_KEY,
            Streams::LOCATOR.as_ptr(),
        );
        assert_eq!(listens, Z_OK);
        streams.carry(&mut config);
        let mut session: z_owned_session_t = std::mem::zeroed();
        let opened = z_open(&mut session, z_config_move(&mut config), std::ptr::null());
        assert_eq!(opened, Z_OK, "the session opens");
        session
    }
}

/// The bytes another thread of the program hands its transport end the wait of a step, wherever in
/// the step the hand-in falls: the model's clock moves only while every thread sleeps, so it stands
/// where no wait outlasts the hand-in. Turned red by a wake of the link's waits, or a table of its
/// links, behind the build's own lock, a flag there, whose take fails while the other thread holds
/// it, and by a wake that passes the wait by.
#[test]
fn bytes_another_thread_hands_in_end_the_wait_of_a_step() {
    let _program = crate::programs::admit();
    check_with(SEARCH, || {
        let streams = Streams::new();
        // SAFETY: the streams outlive the session, closed below.
        let mut listener = unsafe { listening(&streams) };
        let handed = AtomicBool::new(false);
        let from_ns = now_ns();
        scope(|threads| {
            threads.spawn(|| {
                handed.store(true, Ordering::SeqCst);
                // The length of a frame whose bytes do not come: the link has read and waits on.
                streams.dial_bare(&[16, 0]);
            });
            while !handed.load(Ordering::SeqCst) {
                // SAFETY: an open session, which this thread alone calls the library for, and no
                // report.
                let stepped = unsafe {
                    zext_session_step(z_session_loan(&listener), BOUND_MS, std::ptr::null_mut())
                };
                assert_eq!(stepped, Z_OK, "a step that waits is ended by its input");
            }
        });
        assert_eq!(now_ns(), from_ns, "no wait outlasts the hand-in");
        // SAFETY: the open session, closed and let go of once.
        unsafe {
            z_close(z_session_loan_mut(&mut listener), std::ptr::null());
            z_session_drop(z_session_move(&mut listener));
        }
    });
}
