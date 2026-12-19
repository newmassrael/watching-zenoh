// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read never waits for a send: a dial whose link is written in the face's row is begun only
//! once the parts of the row's last link went, and a begin that finds them held by a send leaves
//! the face's send place a tell and the life its dial owed; the look the place's holder wakes the
//! read for, once it lets go, begins the dial (`Session::dial_left`).
//!
//! The test runs in the simulated world (`tests::sim`) under each seed of its list. The send is
//! the test's own thread holding the dial role's place (`holding_the_dial_send_place`), and the
//! read runs on a thread of its own, which returns from every read while the place is held. A dial
//! is made as it begins (`DialPlan::Made`), so it writes the row's place for its link as it is
//! begun, in the look that lost the last link. Who wakes the read once the place is let go of,
//! whatever the place holds then, is the runtime's search (`faces::tests::searches`); here the
//! reads are made by the test.

use wz_capi_port::SessionDrive;
use wz_session_core::link_life::LinkPhase;

use super::sim::{each_seed, DialPlan, Dials, Sim};
use super::{CatchAll, Command};
use crate::CoopConfig;
use core::sync::atomic::Ordering;

/// The reads the read's thread makes at most to reach the dial it leaves owed.
const READS: usize = 4_096;

/// The session's wait between rounds of dials. Only its presence is read: a session with none
/// ends with its link, and the first round after a loss is dialled at once.
const REDIAL_MS: u64 = 50;

/// A link lost while a send holds the dial role's place: the read's look lets the lost link go,
/// whose parts the send still holds, and the dial that would write the next link in the row finds
/// them held, so it is not begun: the life owes it. Every read returns while the send holds the
/// place, the send takes the session's lock meanwhile, and nothing is dialled. Once the send lets
/// go, the reads begin the owed dial once, and its link comes up.
///
/// # Control
///
/// The same loss with the place free: the next link comes up on one dial, none left owed.
///
/// Turned red by a look that waits for the place (the read's thread never returns while the send
/// holds it), a dial begun while the last link's parts are held (a dial counted while it is held),
/// an owed dial never begun once the place is free (no link up), or one begun twice (a second
/// dial).
#[test]
fn a_dial_that_finds_the_last_links_parts_held_is_owed_and_begun_once_they_went() {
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

        // CONTROL: a loss with the place free.
        let left = engine.takes.dials_left.load(Ordering::SeqCst);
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
        assert_eq!(
            engine.takes.dials_left.load(Ordering::SeqCst),
            left,
            "CONTROL: no dial left owed"
        );

        // The loss again, a send holding the place.
        router.send(Command::Close);
        drop(router);
        let _router = sim.stand_in(CatchAll::None);
        dials.plan(DialPlan::Made);
        // The read's thread is handed the engine by reference.
        let session = &*engine;
        std::thread::scope(|scope| {
            let held = engine.holding_the_dial_send_place(|| {
                scope
                    .spawn(move || {
                        for _ in 0..READS {
                            if session.dial_owed().is_some() {
                                break;
                            }
                            let _ = SessionDrive::read(session, false);
                        }
                    })
                    .join()
                    .expect("the read's thread returns while the place is held");
                // The send that holds the place takes the session's lock here, as a send may.
                assert!(engine.dial_owed().is_some(), "the life owes its dial");
                assert_eq!(dials.count(), 0, "nothing dialled while the parts are held");
                assert_ne!(
                    engine.dial_phase(),
                    Some(LinkPhase::Up),
                    "no link up while the place is held"
                );
            });
            held.expect("the dial role's place holds the lost link's parts");
        });
        sim.reads_until(&engine, "the owed dial's link up", || {
            engine.dial_phase() == Some(LinkPhase::Up)
        });
        assert_eq!(dials.count(), 1, "the owed dial begun once");
        assert!(
            engine.takes.dials_left.load(Ordering::SeqCst) > left,
            "the owed dial begun by a look, not by the life's own dial"
        );
    });
}
