// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The wait between two dials of a lost link is counted from the end of the dial that failed. A
//! dial runs in the read step, which holds the session, and a host may take a while to refuse one
//! (Windows retries a refused loopback connect for about two seconds); a wait counted from before
//! the dial would be over by then, and the read task would dial again at once, holding the session
//! through dial after dial so that no publish and no close could take it.
//!
//! The test runs in the simulated world (`tests::sim`) under each seed of its list. Once the test
//! says so, every dial of the session is refused after holding its caller for [`DIAL_MS`] of the
//! session's clock (`DialPlan::HeldThenRefused`), longer than the redial wait, as such a host's
//! would; nothing else moves the clock.

use wz_capi_port::{PeerLists, SessionDrive};

use super::sim::{each_seed, DialPlan, Dials, Sim};
use super::{CatchAll, Command};
use crate::CoopConfig;

/// The session's wait between two rounds of dials, in milliseconds.
const REDIAL_MS: u64 = 1_000;

/// How far the clock moves while one refused dial holds its caller: past the redial wait.
const DIAL_MS: u64 = 2_000;

/// A lost link whose dials are each refused after longer than the redial wait is dialled once and
/// then waited for: ten reads later, with the clock where the refusal left it, there has been one
/// dial. Once the clock has run the whole wait past the end of that dial, the next reads dial
/// again, so the wait is the session's and not a link that is never dialled. Turned red by a wait
/// counted from before the dial (a second dial within the ten reads).
#[test]
fn a_dial_slower_than_the_redial_wait_is_still_followed_by_the_wait() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        let engine = sim.open_dialling(
            CoopConfig {
                redial_ms: Some(REDIAL_MS),
                ..sim.config()
            },
            &dials,
        );

        dials.plan(DialPlan::HeldThenRefused(DIAL_MS));
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the lost link to be dialled again", || {
            dials.count() >= 1
        });
        assert!(engine.peer_identities().is_empty(), "the link is lost");

        for _ in 0..10 {
            let _ = SessionDrive::read(&*engine, false);
        }
        assert_eq!(
            dials.count(),
            1,
            "a refusal that took longer than the redial wait was dialled again without a wait"
        );
        assert!(
            !SessionDrive::is_closed(&*engine),
            "the session outlives its link"
        );

        sim.advance_ms(REDIAL_MS);
        sim.reads_until(
            &engine,
            "a dial once the wait past the end of the dial ran out",
            || dials.count() >= 2,
        );
    });
}
