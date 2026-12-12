// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link placed while a send holds the face's send place waits for the read's next look: a look
//! holds the session's lock, which a send that holds the place may wait for, so the look lets the
//! last link's parts go by leaving that to the send, as it lets go, and tries the place for the
//! placing; a try that finds it held leaves the placing owed. The made link waits in the face's
//! record with its handshake owed, the life is told nothing, and the read's next look takes the
//! place before the session's lock, waiting for the send, and places the link under it.
//!
//! The test runs in the simulated world (`tests::sim`) under each seed of its list. The send is
//! the test's own thread holding the dial role's place (`holding_the_dial_send_place`), and the
//! read runs on a thread of its own, which waits for that hold at its next look. The read tells the
//! test, through a hook the engine runs on the read's thread just before that wait
//! (`Takes::before_placing_wait`), that it reached the wait: the one interleaving the test is about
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

/// What the read's thread tells the test's: that its look is about to wait for the place for an
/// owed placing (`Wait`), or that its reads ended, whether the handshake was owed by then
/// (`Done`).
#[derive(Debug, PartialEq, Eq)]
enum Reached {
    Wait,
    Done(bool),
}

/// A link lost while a send holds the dial role's place is dialled again at once and made, and
/// its placement waits: with the place held, the read owes the handshake (one owed, none begun),
/// the dial was made once, the life still dials, and the read's next look waits for the place.
/// The send that holds the place meanwhile takes the session's lock and is not held up by the
/// read, which waits for the place with the session's lock let go of. Once the hold goes, letting
/// the last link's parts go as it does, the read's look places the made link under the place and
/// begins the owed handshake, once, on the link the dial made (no second dial), and the link's
/// first write, its handshake, brings it up.
///
/// # Control
///
/// The same loss with the place free places the next link at once: no handshake is owed, and the
/// link comes up on one dial.
///
/// Turned red by a placement that puts the next link's parts in a place a send holds (no handshake
/// owed while the place is held), a placing left owed and never made, or made twice (none or two
/// begun, the life left dialling), one that answers the life a refusal or drops the made link (a
/// second dial, or no link up), and a look that waits for the place under the session's lock (the
/// send's take of that lock never returns).
#[test]
fn a_link_placed_while_a_send_holds_the_place_waits_for_the_reads_next_look() {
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
        let at_wait = reached.clone();
        *engine
            .takes
            .before_placing_wait
            .lock()
            .expect("the hook's lock") = Some(Box::new(move || {
            let _ = at_wait.send(Reached::Wait);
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
                    let was_owed = owed() >= 1;
                    // The read after the look that owed the placing waits for the place.
                    if was_owed {
                        let _ = SessionDrive::read(session, false);
                    }
                    let _ = reached.send(Reached::Done(was_owed));
                });
                // The first word is the read's: its wait reached, or its reads over without one.
                assert_eq!(
                    signals.recv().expect("the read's thread tells the test"),
                    Reached::Wait,
                    "the read's look came to wait for the place it owes a placing"
                );
                assert_eq!(owed(), 1, "the placement found the place held and waits");
                assert_eq!(begun(), 0, "nothing begun while the place is held");
                assert_eq!(dials.count(), 1, "the lost link was dialled again, once");
                // The send that holds the place takes the session's lock here, as a send may: the
                // read waits for the place with that lock let go of.
                assert!(
                    matches!(engine.dial_phase(), Some(LinkPhase::Dialing { .. })),
                    "the life still dials, its handshake not told begun: {:?}",
                    engine.dial_phase()
                );
                assert!(
                    !read.is_finished(),
                    "the read waits for the place the send holds"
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
        assert_eq!(
            begun(),
            1,
            "the read's look that waited for the place began the owed handshake"
        );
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
