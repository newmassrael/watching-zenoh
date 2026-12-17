// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read never waits for a send: a placing of a link whose try finds the face's send place held
//! by a send is left to the place, and the look the place's holder wakes the read for, once it lets
//! go, places the link (`Session::leave_placing`).
//!
//! The test runs in the simulated world (`tests::sim`) under each seed of its list. The send is
//! the test's own thread holding the dial role's place (`holding_the_dial_send_place`), and the
//! read runs on a thread of its own, which returns from every read while the place is held. A dial
//! is made as it begins (`DialPlan::Made`), so the lost link's redial and the next link's placing
//! fall in the look that lost it. Who wakes the read once the place is let go of, whatever the
//! place holds then, is the runtime's search (`faces::tests::searches`); here the reads are made
//! by the test.

use wz_capi_port::SessionDrive;
use wz_session_core::link_life::LinkPhase;

use super::sim::{each_seed, DialPlan, Dials, Sim};
use super::{CatchAll, Command};
use crate::CoopConfig;
use core::sync::atomic::Ordering;

/// The reads the read's thread makes at most to reach the placing it leaves.
const READS: usize = 4_096;

/// The session's wait between rounds of dials. Only its presence is read: a session with none
/// ends with its link, and the first round after a loss is dialled at once.
const REDIAL_MS: u64 = 50;

/// A link lost while a send holds the dial role's place: the read's look lets the lost link go
/// and dials, and the placing of the link the dial made, whose try finds the place held, is left
/// to it. Every read returns while the send holds the place, the send takes the session's lock
/// meanwhile, and no link is placed. Once the send lets go, the reads place the link on that one
/// dial, and it comes up.
///
/// # Control
///
/// The same loss with the place free: the next link comes up on one dial.
///
/// Turned red by a look that waits for the place (the read's thread never returns while the send
/// holds it), a placing made on a held place (a link up while it is held), a placing never tried
/// again once the place is free (no link up), or one that drops the made link (a second dial).
#[test]
fn a_placing_that_finds_its_place_held_is_left_to_it_and_made_once_it_is_free() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        let engine = sim.open_dialling(
            CoopConfig {
                redial_ms: core::num::NonZeroU64::new(REDIAL_MS),
                ..sim.config()
            },
            &dials,
        );

        // CONTROL: a loss with the place free.
        router.send(Command::Close);
        drop(router);
        let router = sim.stand_in(CatchAll::None);
        dials.plan(DialPlan::Made);
        sim.reads_until(
            &engine,
            "CONTROL: the lost link to be dialled again",
            || dials.count() >= 1,
        );
        sim.reads_until(&engine, "CONTROL: the next link up", || {
            engine.dial_phase() == Some(LinkPhase::Up)
        });
        assert_eq!(dials.count(), 1, "CONTROL: one dial made the next link");

        // The loss again, a send holding the place.
        router.send(Command::Close);
        drop(router);
        let _router = sim.stand_in(CatchAll::None);
        dials.plan(DialPlan::Made);
        let left = engine.takes.placings_left.load(Ordering::SeqCst);
        // The read's thread is handed the engine and the dials by reference.
        let (session, made) = (&*engine, &dials);
        std::thread::scope(|scope| {
            let held = engine.holding_the_dial_send_place(|| {
                scope
                    .spawn(move || {
                        for _ in 0..READS {
                            if made.count() >= 1
                                && session.takes.placings_left.load(Ordering::SeqCst) > left
                            {
                                break;
                            }
                            let _ = SessionDrive::read(session, false);
                        }
                    })
                    .join()
                    .expect("the read's thread returns while the place is held");
                assert!(
                    engine.takes.placings_left.load(Ordering::SeqCst) > left,
                    "the placing left to the held place"
                );
                assert_eq!(dials.count(), 1, "the lost link dialled again");
                // The send that holds the place takes the session's lock here, as a send may.
                assert_ne!(
                    engine.dial_phase(),
                    Some(LinkPhase::Up),
                    "no link placed while the place is held"
                );
            });
            held.expect("the dial role's place holds the lost link's parts");
        });
        sim.reads_until(&engine, "the link the dial made up", || {
            engine.dial_phase() == Some(LinkPhase::Up)
        });
        assert_eq!(
            dials.count(),
            1,
            "placed on the link the dial made: no further dial"
        );
    });
}
