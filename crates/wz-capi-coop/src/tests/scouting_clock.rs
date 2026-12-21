// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The clock a session's scouting starts on is the session's own
//! (`scout::scouted::start_on_session_clock`): for a session on no time base, the host's clock the
//! session was opened on, so a scouting an ABI once timed by the host's clock reads the same time.
//! The window its open is held for is measured on that clock too (`start_window`).

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::sim::{each_seed, Sim};
use super::CatchAll;
use crate::ClockSource;

/// The clock the scouting is handed reads the time of the clock the session was opened on, and
/// moves as it does. Turned red by a scouting clock that is not the session's.
#[test]
fn a_sessions_scouting_reads_the_clock_the_session_was_opened_on() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let host = sim.clock();
        let scouting = engine.clock_copy();
        assert_eq!(
            scouting.now_us(),
            host.now_us(),
            "the clock the session was opened on"
        );
        host.0.fetch_add(5_000, Ordering::SeqCst);
        assert_eq!(
            scouting.now_us(),
            host.now_us(),
            "and it moves as that clock does"
        );
    });
}

/// A router's open is held for its window of the session's clock, not of the wall clock: the hold
/// does not end while that clock stands still, nor one microsecond short of the window, and ends
/// once the clock passes it. Turned red by a hold measured on the wall clock, which ends after the
/// window's wall time whatever the session's clock reads.
#[test]
fn a_routers_open_is_held_until_the_sessions_clock_passes_its_window() {
    let sim = Sim::new(7);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let window = crate::start_window::StartWindow::router_held_for(Duration::from_millis(200));
    let clock = sim.clock();
    let session = &*engine;
    std::thread::scope(|scope| {
        let held = scope.spawn(|| window.hold(session));
        std::thread::sleep(Duration::from_millis(600));
        assert!(
            !held.is_finished(),
            "the wall clock ended a window the session's clock has not passed"
        );
        clock.0.fetch_add(199_000, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !held.is_finished(),
            "a window one millisecond short of its end"
        );
        clock.0.fetch_add(1_000, Ordering::SeqCst);
        let told = std::time::Instant::now();
        while !held.is_finished() {
            assert!(
                told.elapsed() < Duration::from_secs(5),
                "the hold did not end once the session's clock passed its window"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        held.join().expect("the hold");
    });
}
