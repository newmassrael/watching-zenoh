// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session a driver of the program's steps in its own reactor (form C, `handed-wait`): each
//! step is one read that hands the driver the wait it would have made and makes it as a look of
//! no time (docs/design/tokio-engine-exit.md 2.6). A driver and a read task exclude each other.
//!
//! Each test runs in the simulated world (`tests::sim`), which records every wait the session
//! asks of its links with its bound and the inputs it names.

use std::sync::atomic::Ordering;

use wz_capi_port::SessionDrive;
use wz_runtime_coop::session_drive::{HandedWait, WaitOn};

use super::sim::Sim;
use super::CatchAll;
use crate::ProgramTaskRefused;

/// The seed every test here runs on: the session's and the stand-in's entropy.
const SEED: u64 = 0x5eed_4a4d;

/// A handed step names the link's input and the session's wake, with the bound a read the program
/// bounds waits for, and asks its links for no wait with a bound: the wait is a look. The CONTROL
/// is a read of the program's, bounded past the configuration's, which waits for that bound.
/// Turned red by a pass that hands no entry, hands a bound of its own, or still waits.
#[test]
fn a_handed_step_hands_the_wait_a_read_makes_and_waits_for_none() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let config = sim.config();
    let bound = config.idle_wait_ms;
    let engine = sim.open(config);
    sim.rest(&engine);
    let _ = sim.take_asked_waits();
    SessionDrive::step_once(&*engine, bound.saturating_mul(5)).expect("a read of the program's");
    let control = sim.take_asked_waits();
    assert!(
        control.iter().any(|wait| wait.bound_ms == bound),
        "CONTROL: a read the program bounds past the configuration waits for its bound: {control:?}"
    );

    engine
        .arm_handed_driver()
        .expect("a session with no read task arms a driver");
    let mut hand = HandedWait::new();
    assert!(engine.step_handed(&mut hand), "an armed session steps");
    let asked = sim.take_asked_waits();
    assert!(
        asked.iter().all(|wait| wait.bound_ms == 0),
        "a handed step waits for nothing: {asked:?}"
    );
    assert_eq!(hand.ms, bound, "the bound the control waited for is handed");
    assert!(
        hand.on
            .iter()
            .any(|wait| matches!(wait.on, WaitOn::Socket(_))),
        "the link's input is handed: {hand:?}"
    );
    assert!(
        hand.on
            .iter()
            .any(|wait| matches!(wait.on, WaitOn::Wake(_))),
        "the session's wake is handed: {hand:?}"
    );
    assert!(
        asked.iter().any(|wait| wait.inputs == hand.on.len()),
        "the look names the entries handed: {asked:?} against {hand:?}"
    );
}

/// A pass that finds input held makes no wait, and hands no entry and no time, so its driver steps
/// again at once. The CONTROL is the step before the input is held, which hands a time. Turned red
/// by a pass that hands what an earlier pass gathered.
#[test]
fn a_handed_step_with_input_held_hands_no_entry_and_no_time() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    sim.rest(&engine);
    engine.arm_handed_driver().expect("armed");
    let mut hand = HandedWait::new();
    assert!(engine.step_handed(&mut hand));
    assert!(
        hand.ms > 0,
        "CONTROL: a quiet session hands a time: {hand:?}"
    );
    engine.takes.input_held.store(true, Ordering::SeqCst);
    let stepped = engine.step_handed(&mut hand);
    engine.takes.input_held.store(false, Ordering::SeqCst);
    assert!(stepped);
    assert_eq!(
        hand,
        HandedWait::new(),
        "input held hands nothing to wait for"
    );
}

/// A driver and a read task exclude each other: a driver is armed only while no read task serves
/// the session, a start beside a driver starts nothing, and a stop disarms the driver, whose next
/// step answers that it ends, as a step of a session armed for none and a closed session's do.
/// The CONTROL is the step of the armed driver, which goes on.
#[test]
fn a_driver_and_a_read_task_exclude_each_other() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let mut hand = HandedWait::new();
    hand.ms = 7;
    assert!(
        !engine.step_handed(&mut hand),
        "a session armed for no driver is not stepped by one"
    );
    assert_eq!(hand, HandedWait::new(), "and hands it nothing");

    SessionDrive::start_read_task(&*engine).expect("a read task");
    assert_eq!(
        engine.arm_handed_driver(),
        Err(ProgramTaskRefused::TaskRuns),
        "no driver beside the read task"
    );
    SessionDrive::stop_read_task(&*engine).expect("the task stops");

    engine
        .arm_handed_driver()
        .expect("armed once the task stopped");
    assert_eq!(
        engine.arm_handed_driver(),
        Err(ProgramTaskRefused::TaskRuns),
        "armed once"
    );
    assert!(
        SessionDrive::read_task_is_running(&*engine),
        "a driver serves the session"
    );
    assert_eq!(
        SessionDrive::start_read_task(&*engine),
        Ok(()),
        "a start beside the driver"
    );
    assert!(
        engine.step_handed(&mut hand),
        "CONTROL: the driver, not a read task, still steps the session"
    );

    SessionDrive::stop_read_task(&*engine).expect("a stop waits for no driver");
    assert!(!SessionDrive::read_task_is_running(&*engine));
    assert!(
        !engine.step_handed(&mut hand),
        "a step after the stop answers that the driver ends"
    );

    engine.arm_handed_driver().expect("armed again");
    SessionDrive::close(&*engine);
    assert!(
        !engine.step_handed(&mut hand),
        "a closed session's step answers that the driver ends"
    );
    assert_eq!(engine.arm_handed_driver(), Err(ProgramTaskRefused::Closed));
}
