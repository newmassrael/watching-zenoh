// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The clock a session's scouting starts on is the session's own
//! (`scout::scouted::start_on_session_clock`): for a session on no time base, the host's clock the
//! session was opened on, so a scouting an ABI once timed by the host's clock reads the same time.

use std::sync::atomic::Ordering;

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
