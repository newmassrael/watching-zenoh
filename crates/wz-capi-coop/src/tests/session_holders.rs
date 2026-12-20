// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's open writes beside its state and how the words of its life move: each value
//! the open copies beside the state reads as its source in the state does, and each word of the
//! session's life is written once by the open and moved one way after it, to the close. Each test
//! runs in the simulated world (`tests::sim`) under each seed of its list.

use wz_capi_port::SessionDrive;

use super::sim::{each_seed, Sim};
use super::CatchAll;
use crate::{AfterStart, OpenUntil};

/// Every value the open copies beside the session's state reads as its source in the state does:
/// the zid as the transport's, the queue's waits and drops as the config's queue, the reply and
/// wire dialects as the config's, the query form and the local deliveries as the policy's. The
/// CONTROL is the list itself, which names the copies the build holds. Turned red by an open that
/// copies a value from anything but its source, or a copy written after its source moved.
#[test]
fn each_copy_the_open_makes_beside_the_state_reads_as_its_source() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let copies = engine
            .copies_of_the_state()
            .expect("CONTROL: the open session's state is read");
        assert!(
            copies.iter().any(|(name, _)| *name == "zid"),
            "CONTROL: seed {seed:#x}: the zid is among the copies"
        );
        for (name, agrees) in copies {
            assert!(
                agrees,
                "seed {seed:#x}: the copy {name} reads as its source"
            );
        }
        SessionDrive::close(&*engine);
        assert!(
            engine.copies_of_the_state().is_none(),
            "seed {seed:#x}: a closed session's state is not read"
        );
    });
}

/// The words of a session's life from its open to its close: the open writes a session neither
/// linked, held, driven by its program nor closing; the hold to its start holds its links back;
/// the start lets the hold go, and a start that only begins the dial makes the session its
/// program's to drive; the close marks it closing and closed, and a second close moves no word.
/// The CONTROL is a session opened until its link is up, whose dial opened and which its program
/// does not drive. Turned red by an open that leaves a word of an earlier session, a start that
/// keeps the hold, or a close that leaves a word unmoved or moves one back.
#[test]
fn each_word_of_a_sessions_life_moves_one_way_from_its_open_to_its_close() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let linked = sim.open(sim.config());
        let words = linked.life_words();
        assert!(
            words.dial_opened && !words.program_drives && !words.links_held,
            "CONTROL: seed {seed:#x}: an open until the link is up: {words:?}"
        );
        assert!(
            !words.closed && !words.closing,
            "CONTROL: seed {seed:#x}: and open: {words:?}"
        );
        SessionDrive::close(&*linked);

        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.assembled(sim.config());
        let fresh = engine.life_words();
        assert!(
            !fresh.closed
                && !fresh.closing
                && !fresh.dial_opened
                && !fresh.links_held
                && !fresh.program_drives,
            "seed {seed:#x}: the open writes every word fresh: {fresh:?}"
        );
        engine.hold_links_to_start(AfterStart::Open(OpenUntil::DialBegun));
        let prepared = engine.life_words();
        assert!(
            prepared.links_held && !prepared.program_drives,
            "seed {seed:#x}: a prepared session holds its links back: {prepared:?}"
        );
        assert_eq!(engine.start_held_links(), Ok(()));
        let started = engine.life_words();
        assert!(
            !started.links_held && started.program_drives,
            "seed {seed:#x}: a start that begins the dial lets the hold go and is the program's to drive: {started:?}"
        );
        assert!(
            !started.closed && !started.closing,
            "seed {seed:#x}: and open: {started:?}"
        );
        SessionDrive::close(&*engine);
        let closed = engine.life_words();
        assert!(
            closed.closing && closed.closed,
            "seed {seed:#x}: the close marks the session closing and closed: {closed:?}"
        );
        assert!(
            closed.program_drives,
            "seed {seed:#x}: the close keeps who drove the session: {closed:?}"
        );
        SessionDrive::close(&*engine);
        assert_eq!(
            engine.life_words(),
            closed,
            "seed {seed:#x}: a second close moves no word"
        );
    });
}

/// A hold handed to a closure's let-go is one more count of the engine until the let-go runs
/// after the closure's C drop, which gives it back; it keeps the engine past its other holders'
/// going, closed as its last holder found it. The CONTROL is the count before the hand-out. Turned
/// red by a hand-out that gives its count back, a let-go that takes another, or one that gives none
/// back.
#[test]
fn a_hold_handed_to_a_let_go_counts_until_the_let_go_runs() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let weak = crate::EngineHold::weak(&engine);
        assert_eq!(
            crate::EngineHold::holders(&engine),
            1,
            "CONTROL: one holder"
        );
        let then = crate::EngineHold::into_let_go(engine.clone());
        assert_eq!(
            crate::EngineHold::holders(&engine),
            2,
            "seed {seed:#x}: the hand-out stays counted"
        );
        SessionDrive::close(&*engine);
        drop(engine);
        let standing = weak.hold();
        assert!(
            standing.as_ref().is_some_and(|engine| engine.is_closed()),
            "seed {seed:#x}: the let-go keeps the closed engine"
        );
        drop(standing);
        // SAFETY: the let-go handed out above, run once, with no C drop.
        unsafe { wz_capi_port::let_go_c(core::ptr::null_mut(), None, Some(then)) };
        assert!(
            weak.hold().is_none(),
            "seed {seed:#x}: the let-go gave the last count back"
        );
    });
}
