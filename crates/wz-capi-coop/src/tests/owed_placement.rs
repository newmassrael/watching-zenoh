// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link placed while the last link's parts are owed to the face's send place waits for the pay:
//! the face's row holds one link's actions, and a send on another thread that holds the place at
//! the instant its link is lost keeps the last actions until the read pays the place. The made
//! link waits in the read's slot with its handshake owed, the life is told nothing, and the read's
//! next look, after its pay, begins the handshake.
//!
//! The test runs in the simulated world (`tests::sim`) under each seed of its list. The send is
//! the test's own thread holding the dial role's place (`holding_the_dial_send_place`), and the
//! read runs on a thread of its own, which waits in its pay for that hold. The read tells the
//! test, through a hook the engine runs on the read's thread just before that pay
//! (`Takes::before_owed_pay`), that it reached the wait: the one interleaving the test is about
//! is the script's, and nothing is timed. A dial is made as it begins (`DialPlan::Made`), so the
//! lost link's redial and the next link's placement fall in the look that lost it.

use std::sync::atomic::Ordering;
use std::sync::mpsc;

use wz_capi_port::SessionDrive;
use wz_session_core::link_life::LinkPhase;

use super::sim::{each_seed, DialPlan, Dials, Sim};
use super::{CatchAll, Command};
use crate::CoopConfig;

/// The reads the read's thread makes at most to reach the owed handshake.
const READS: usize = 4_096;

/// The session's wait between rounds of dials. Only its presence is read: a session with none
/// ends with its link, and the first round after a loss is dialled at once.
const REDIAL_MS: u64 = 50;

/// What the read's thread tells the test's: that its turn is about to pay an owed change of the
/// place (`Pay`), or that its reads ended, whether the handshake was owed by then (`Done`).
#[derive(Debug, PartialEq, Eq)]
enum Reached {
    Pay,
    Done(bool),
}

/// A link lost while a send holds the dial role's place is dialled again at once and made, and
/// its placement waits: with the place held, the read owes the handshake (one owed, none begun),
/// the dial was made once, the life still dials, and the read waits in its pay. Once the hold
/// goes, the read's pay lets the last parts go and its next look begins the owed handshake, once,
/// on the link the dial made (no second dial), and the link comes up.
///
/// # Control
///
/// The same loss with the place free places the next link at once: no handshake is owed, and the
/// link comes up on one dial.
///
/// Turned red by a placement that writes the next link's actions into the row while the place is
/// owed (no handshake owed while the place is held), one that answers the life a refusal or
/// drops the made link (a second dial, or no link up), and a look that never begins an owed
/// handshake (none begun, the life left dialling).
#[test]
fn a_link_placed_while_the_last_parts_are_owed_waits_for_the_pay() {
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
        let owed = || engine.takes.handshakes_owed.load(Ordering::SeqCst);
        let begun = || engine.takes.owed_handshakes_begun.load(Ordering::SeqCst);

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
        assert_eq!(
            owed(),
            0,
            "CONTROL: with the place free no handshake is owed"
        );
        assert_eq!(begun(), 0, "CONTROL: none begun late");

        // The loss again, a send holding the place.
        router.send(Command::Close);
        drop(router);
        let _router = sim.stand_in(CatchAll::None);
        dials.plan(DialPlan::Made);
        let (reached, signals) = mpsc::channel();
        let at_pay = reached.clone();
        *engine
            .takes
            .before_owed_pay
            .lock()
            .expect("the hook's lock") = Some(Box::new(move || {
            let _ = at_pay.send(Reached::Pay);
        }));
        // The read's thread is handed the engine by reference, the channel's sender by value.
        let session = &*engine;
        std::thread::scope(|scope| {
            let held = engine.holding_the_dial_send_place(|| {
                let read = scope.spawn(move || {
                    for _ in 0..READS {
                        if owed() >= 1 {
                            break;
                        }
                        let _ = SessionDrive::read(session, false);
                    }
                    let _ = reached.send(Reached::Done(owed() >= 1));
                });
                // The first word is the read's: its pay reached, or its reads over without one.
                assert_eq!(
                    signals.recv().expect("the read's thread tells the test"),
                    Reached::Pay,
                    "the read's turn came to an owed pay while the place is held"
                );
                assert_eq!(owed(), 1, "the placement found the place owed and waits");
                assert_eq!(begun(), 0, "nothing begun while the place is held");
                assert_eq!(dials.count(), 1, "the lost link was dialled again, once");
                assert!(
                    matches!(engine.dial_phase(), Some(LinkPhase::Dialing { .. })),
                    "the life still dials, its handshake not told begun: {:?}",
                    engine.dial_phase()
                );
                assert!(
                    !read.is_finished(),
                    "the read waits in its pay for the hold"
                );
                read
            });
            let read = held.expect("the dial role's place holds the lost link's parts");
            read.join().expect("the read's thread");
            assert_eq!(
                signals
                    .recv()
                    .expect("the read's thread tells the test its end"),
                Reached::Done(true),
                "the read's reads ended with the handshake owed"
            );
        });
        sim.reads_until(&engine, "the owed handshake begun", || begun() >= 1);
        sim.reads_until(&engine, "the link the dial made up", || {
            engine.dial_phase() == Some(LinkPhase::Up)
        });
        assert_eq!(begun(), 1, "the owed handshake was begun once");
        assert_eq!(owed(), 1, "and owed once");
        assert_eq!(
            dials.count(),
            1,
            "on the link the dial made: no second dial"
        );
    });
}
