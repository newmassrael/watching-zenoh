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

#[cfg(any(feature = "listen", feature = "group"))]
use std::sync::atomic::Ordering;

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
            sim.config().with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(REDIAL_MS),
                ..config
            }),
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

/// A read while a lost link waits to be dialled again waits no longer than the time left to that
/// dial: the face's next look, armed in its row by the look that met the refusal, is the wait's
/// bound, and the wait reads no face's life of its own. CONTROL: a read while the link is up
/// waits for the config's 100 ms, and the session is dialled once in the read. Turned red by a
/// face whose next look its row does not hold, whose read then waits the config's whole bound
/// past the time to dial again.
// The wait a read makes is recorded where the session's wake stands beside its links.
#[cfg(feature = "threads")]
#[test]
fn a_read_while_a_lost_link_waits_to_be_dialled_again_waits_no_longer_than_that() {
    const WAIT_MS: u64 = 40;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        let engine = sim.open_dialling(
            sim.config().with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(WAIT_MS),
                ..config
            }),
            &dials,
        );
        sim.rest(&engine);
        let _settling = sim.take_waits();
        let _ = SessionDrive::read(&*engine, false);
        let up = sim.take_waits();
        assert_eq!(
            up.iter().max(),
            Some(&100_000),
            "CONTROL: a read of the link that is up waits up to 100 ms: {up:?}"
        );

        dials.plan(DialPlan::HeldThenRefused(0));
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the lost link to be dialled again", || {
            dials.count() >= 1
        });
        let _dialled = sim.take_waits();
        let _ = SessionDrive::read(&*engine, false);
        let waits = sim.take_waits();
        assert_eq!(
            dials.count(),
            1,
            "CONTROL: one dial, the clock standing still"
        );
        assert!(
            !waits.is_empty() && waits.iter().all(|&us| us <= WAIT_MS * 1_000),
            "a read waits no longer than the time left to the next dial: {waits:?}"
        );
    });
}

/// While a lost link waits to be dialled again, a step bounded at nothing turns no row, looks at
/// no face's life and does not hold the session, however far the clock ran below the wait's end:
/// the row's next look is its life's time, which its due holds alone. The CONTROLs are the session
/// left down, and the dial the first steps past the wait's end make. Turned red by a row owed a
/// turn for holding no link (`Session::face_entries`), by the end of the lost link left standing
/// once a look read it (`Session::look`), and by a wait that puts the session's entries anew though
/// no dial is under way (`Session::seat_wait`).
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_step_before_the_time_to_dial_again_turns_no_row_and_holds_nothing() {
    const STEPS: u64 = 50;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        let engine = sim.open_dialling(
            sim.config().with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(REDIAL_MS),
                ..config
            }),
            &dials,
        );
        dials.plan(DialPlan::HeldThenRefused(0));
        router.send(Command::Close);
        drop(router);
        sim.steps_until(&engine, 0, "the lost link to be dialled again", || {
            dials.count() >= 1
        });
        sim.rest(&engine);
        let takes = &engine.takes;
        let counts = || {
            (
                takes.face_passes.load(Ordering::SeqCst),
                engine.link_polls(),
                takes.session_turns.load(Ordering::SeqCst),
                takes.core.load(Ordering::SeqCst),
            )
        };
        let dialled = dials.count();
        let before = counts();
        for _ in 0..STEPS {
            sim.advance_ms(1);
            SessionDrive::step_once(&*engine, 0).expect("a session its program steps");
        }
        let after = counts();
        assert_eq!(
            (
                after.0 - before.0,
                after.1 - before.1,
                after.2 - before.2,
                after.3 - before.3
            ),
            (0, 0, 0, 0),
            "the rows walked, looks at a life, turns of the session and holds of it in {STEPS} \
             steps before the time to dial"
        );
        assert_eq!(engine.faces_up(), 0, "CONTROL: the link is down");
        assert_eq!(dials.count(), dialled, "a dial before its time");
        sim.advance_ms(REDIAL_MS);
        sim.steps_until(&engine, 0, "a dial once its time came", || {
            dials.count() > dialled
        });
    });
}
