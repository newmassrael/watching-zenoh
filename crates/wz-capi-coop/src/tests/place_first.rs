// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A look takes its face's send place before the session's lock, waiting for a send that holds it,
//! in the one order of the session's locks (`wz_runtime_coop::sync::HoldRank`): the let go of a
//! lost link and the placing of the next link the look makes are made under the look's own hold,
//! and nothing is left owed to a later look.
//!
//! The test runs in the simulated world (`tests::sim`) under each seed of its list. The send is
//! the test's own thread holding the dial role's place (`holding_the_dial_send_place`), and the
//! read runs on a thread of its own, which waits for that hold at its look. The read tells the
//! test, through a hook the engine runs on the read's thread just before that wait
//! (`Takes::before_placing_wait`), that it reached the wait: the one interleaving the test is about
//! is the script's, and nothing is timed. A dial is made as it begins (`DialPlan::Made`), so the
//! lost link's redial and the next link's placement fall in the look that lost it.

use std::sync::mpsc;

use wz_capi_port::SessionDrive;
use wz_session_core::link_life::LinkPhase;

use super::sim::{each_seed, DialPlan, Dials, Sim};
use super::{CatchAll, Command};
use crate::CoopConfig;

/// The reads the read's thread makes at most to reach the redial.
const READS: usize = 4_096;

/// The session's wait between rounds of dials. Only its presence is read: a session with none
/// ends with its link, and the first round after a loss is dialled at once.
const REDIAL_MS: u64 = 50;

/// A link lost while a send holds the dial role's place: the read's look waits for the place
/// before it takes the session's lock, so the send takes that lock meanwhile, the read is not done,
/// and nothing is dialled yet. Once the send lets go, the look that took the place lets the lost
/// link go and places the link its dial made, on one dial, and that link comes up.
///
/// # Control
///
/// The same loss with the place free: the next link comes up on one dial.
///
/// Turned red by a look that takes the session's lock before the place (the send's take of that
/// lock never returns, or a debug build fails the wait on the place under it), one that tries the
/// place and leaves the placing to a later look (the dial made while the place is held), or a
/// placing that drops the made link (a second dial, or no link up).
#[test]
fn a_look_waits_for_its_place_before_the_sessions_lock_and_places_under_it() {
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
        let (reached, waited) = mpsc::channel();
        *engine
            .takes
            .before_placing_wait
            .lock()
            .expect("the hook's lock") = Some(Box::new(move || {
            let _ = reached.send(());
        }));
        // The read's thread is handed the engine and the dials by reference.
        let (session, made) = (&*engine, &dials);
        std::thread::scope(|scope| {
            let held = engine.holding_the_dial_send_place(|| {
                let read = scope.spawn(move || {
                    for _ in 0..READS {
                        if made.count() >= 1 {
                            break;
                        }
                        let _ = SessionDrive::read(session, false);
                    }
                });
                waited
                    .recv()
                    .expect("the read's look came to wait for the place");
                // The send that holds the place takes the session's lock here, as a send may: the
                // read waits for the place with that lock not taken.
                let phase = engine.dial_phase();
                assert!(phase.is_some(), "the session's lock taken by the send");
                assert_eq!(dials.count(), 0, "nothing dialled while the place is held");
                assert!(
                    !read.is_finished(),
                    "the read waits for the place the send holds"
                );
                read
            });
            let read = held.expect("the dial role's place holds the lost link's parts");
            read.join().expect("the read's thread");
        });
        sim.reads_until(&engine, "the link the dial made up", || {
            engine.dial_phase() == Some(LinkPhase::Up)
        });
        assert_eq!(
            dials.count(),
            1,
            "on the link the dial made: no second dial"
        );
    });
}
