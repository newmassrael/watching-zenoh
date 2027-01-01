// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The periodic jobs a program starts on the session (`SessionApi::start_ticker`): one runs
//! from the call that steps the session once its time has come and not before, a period after
//! its last run ended, never alongside itself, outside the session's lock, and ends when it says
//! so or is stopped.
//!
//! Each test but one runs in the simulated world (`tests::sim`): the session's clock moves only
//! when the test moves it, so a job comes due at the reading the script brings the clock to, and
//! the step that runs it is a step the script makes. The one that stops a job on another thread
//! while a step runs it opens on the host, because the simulated world is bound to the thread that
//! made it.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(feature = "push")]
use wz_capi_port::WireKey;
use wz_capi_port::{SessionDrive, Tick};
#[cfg(feature = "push")]
use wz_session_core::publish_options::PublishOptions;

use super::sim::Sim;
#[cfg(feature = "threads")]
use super::sim::SimEngine;
use super::CatchAll;
#[cfg(feature = "threads")]
use crate::ClockSource as _;
use crate::EngineHold;

/// The seed every test here runs on: the session's and the stand-in's entropy.
const SEED: u64 = 0x5eed_71c4;

/// The most steps a test makes on a clock it moves a millisecond a step: a bound against a job
/// that never comes due, which no run a test waits for comes near.
const MOST_STEPS: u64 = 1_000;

/// A job that counts its runs and goes on.
fn counting(runs: &Arc<AtomicUsize>) -> Tick {
    let runs = runs.clone();
    Tick::shared(move || {
        runs.fetch_add(1, Ordering::SeqCst);
        true
    })
}

/// A job does not run before its time and does not run unless the session is stepped: a read a
/// millisecond before its time runs nothing, the clock moved past its time with no step runs
/// nothing (the CONTROL), and the first read after that runs it once.
#[test]
fn a_job_runs_from_the_step_after_its_time_and_not_before() {
    const PERIOD_MS: u64 = 60;
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let runs = Arc::new(AtomicUsize::new(0));
    let id = engine
        .start_ticker(PERIOD_MS, counting(&runs))
        .expect("the engine runs periodic jobs");

    sim.advance_ms(PERIOD_MS - 1);
    SessionDrive::read(&*engine, false).expect("the session is open");
    assert_eq!(
        runs.load(Ordering::SeqCst),
        0,
        "a read a millisecond before its time runs nothing"
    );

    sim.advance_ms(PERIOD_MS);
    assert_eq!(
        runs.load(Ordering::SeqCst),
        0,
        "CONTROL: no step was made, so nothing ran, though its time had come"
    );
    SessionDrive::read(&*engine, false).expect("the session is open");
    assert_eq!(
        runs.load(Ordering::SeqCst),
        1,
        "the first read after its time runs it, once"
    );
    engine.stop_ticker(id);
}

/// A job's period is whole wherever in a millisecond of the clock the job started: a read a
/// microsecond short of it runs nothing, and one a millisecond later runs it. Turned red by a due
/// counted from the clock's millisecond reading, which a job started late in a millisecond meets
/// before its period has passed.
#[test]
fn a_job_started_inside_a_millisecond_waits_its_whole_period() {
    const PERIOD_MS: u64 = 5;
    const PLACES: u64 = 1_000;
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    for place in 0..PLACES {
        sim.advance_us(1_000 / PLACES);
        let runs = Arc::new(AtomicUsize::new(0));
        let id = engine
            .start_ticker(PERIOD_MS, counting(&runs))
            .expect("the engine runs periodic jobs");
        sim.advance_us(PERIOD_MS * 1_000 - 1);
        SessionDrive::read(&*engine, false).expect("the session is open");
        assert_eq!(
            runs.load(Ordering::SeqCst),
            0,
            "place {place}: a microsecond short of the period"
        );
        sim.advance_us(1_001);
        SessionDrive::read(&*engine, false).expect("the session is open");
        assert_eq!(runs.load(Ordering::SeqCst), 1, "place {place}: past it");
        engine.stop_ticker(id);
    }
}

/// A session whose reads wait at most `idle_wait_ms` for input, on a link that keeps silent for longer
/// than any job here waits, its world's clock spent by each wait nothing ends.
#[cfg(feature = "threads")]
fn quiet_session(sim: &Sim, idle_wait_ms: u32) -> EngineHold<SimEngine> {
    let mut config = sim.config();
    config.idle_wait_ms = idle_wait_ms;
    config.lease_ms = 60_000;
    let engine = sim.open(config);
    sim.rest(&engine);
    sim.spend_idle_waits();
    engine
}

/// Start a job of `period_ms` on `engine` while a read of its waits, as another thread's start
/// lands: when it was started, when that read returned, and the times the job ran since, on the
/// world's clock in microseconds.
#[cfg(feature = "threads")]
fn started_beside_a_waiting_read(
    sim: &Sim,
    engine: &EngineHold<SimEngine>,
    period_ms: u64,
) -> (u64, u64, Arc<Mutex<Vec<u64>>>) {
    let started = Arc::new(Mutex::new(None));
    let ran = Arc::new(Mutex::new(Vec::new()));
    let (starting, at, clock, runs) = (engine.clone(), started.clone(), sim.clock(), ran.clone());
    sim.beside_idle_wait(
        || true,
        move || {
            let read = clock.clone();
            let job = Tick::shared(move || {
                runs.lock().unwrap().push(read.now_us());
                true
            });
            starting
                .start_ticker(period_ms, job)
                .expect("the engine runs periodic jobs");
            *at.lock().unwrap() = Some(clock.now_us());
        },
    );
    let mut reads = 0;
    loop {
        SessionDrive::read(&**engine, false).expect("the session is open");
        if let Some(started_us) = *started.lock().unwrap() {
            return (started_us, sim.clock().now_us(), ran);
        }
        reads += 1;
        assert!(reads < MOST_STEPS, "CONTROL: a read that waits");
    }
}

/// A job started while a read of another thread's sleeps runs a period on, though that read waited
/// by the dues it had read before the job stood and nothing arrives: the start wakes it. CONTROL:
/// the read slept, and the job ran no earlier than its period. Turned red by a start that wakes no
/// read (`Session::start_ticker`), whose job runs once the wait's bound of 10 s is over.
#[cfg(feature = "threads")]
#[test]
fn a_job_started_beside_a_sleeping_read_runs_at_its_time() {
    const PERIOD_MS: u64 = 20;
    let sim = Sim::new(SEED);
    let _router = sim.stand_in_leasing(60_000, CatchAll::None);
    let engine = quiet_session(&sim, 10_000);
    let (started_us, _, ran) = started_beside_a_waiting_read(&sim, &engine, PERIOD_MS);
    let mut reads = 0;
    while ran.lock().unwrap().is_empty() {
        assert!(reads < MOST_STEPS, "the job ran");
        SessionDrive::read(&*engine, false).expect("the session is open");
        reads += 1;
    }
    let first_us = ran.lock().unwrap()[0] - started_us;
    assert!(first_us >= PERIOD_MS * 1_000, "CONTROL: {first_us} us");
    assert!(
        first_us <= (PERIOD_MS + 1) * 1_000,
        "the job of {PERIOD_MS} ms ran {first_us} us after its start"
    );
}

/// A job that ends no wait of the read's before the read wakes of itself wakes nothing: one due past
/// the wait's own bound, and one due after a job that stood when the read went to sleep. CONTROL: a
/// job due before either ends the wait where it stands. Turned red by a start that wakes the read
/// whatever the job's due (`Session::job_due_in_a_wait`, the dues that stood unread).
#[cfg(feature = "threads")]
#[test]
fn a_job_due_after_the_sleeping_read_wakes_ends_no_wait() {
    const BOUND_MS: u32 = 100;
    let sim = Sim::new(SEED);
    let _router = sim.stand_in_leasing(60_000, CatchAll::None);
    let engine = quiet_session(&sim, BOUND_MS);
    let slept = |period_ms| {
        let (started_us, returned_us, _) = started_beside_a_waiting_read(&sim, &engine, period_ms);
        returned_us - started_us
    };
    for read in ["the first read", "a read after it"] {
        let past_the_bound = slept(u64::from(BOUND_MS) * 100);
        assert!(
            past_the_bound > 0,
            "{read}: a job due past the wait's bound"
        );
    }
    assert_eq!(slept(60), 0, "CONTROL: a job due within the wait");
    let behind_another = slept(80);
    assert!(behind_another > 0, "a job due after one that stood");
}

/// A read with no job due takes the session's lock only as its form's pass takes it, the jobs
/// taking none of their own: the step looks for a due job under the take that serves the session's
/// own entry, by its own reading of the clock. Where the session keeps its own entries in the
/// reader's seat (`listen` or `group`: `Session::seat_wait`), a read on a quiet world waits on
/// the seat and takes nothing (`SessionWaits::KEPT`); elsewhere its wait takes one and its step
/// one. The CONTROL is a read that runs a due job: two takes more than the pass that found it due, one to take the
/// job and one to put it back and look for the next. On the seat that pass takes one,
/// its entry's: the job's start moved the session's due and nothing its wait names, so the wait is
/// put as the one before left it.
#[test]
fn a_read_with_no_job_due_takes_the_session_for_its_wait_and_its_step_alone() {
    let waits_on_seat = cfg!(any(feature = "listen", feature = "group"));
    let (quiet, found_due) = if waits_on_seat { (0, 1) } else { (2, 2) };
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    sim.rest(&engine);
    let takes = || engine.takes.core.load(Ordering::SeqCst);
    let before = takes();
    SessionDrive::read(&*engine, false).expect("the session is open");
    assert_eq!(takes() - before, quiet, "the wait and the step");

    let runs = Arc::new(AtomicUsize::new(0));
    let id = engine
        .start_ticker(20, counting(&runs))
        .expect("the engine runs periodic jobs");
    sim.advance_ms(40);
    let before = takes();
    SessionDrive::read(&*engine, false).expect("the session is open");
    assert_eq!(runs.load(Ordering::SeqCst), 1, "the job was due and ran");
    assert_eq!(
        takes() - before,
        found_due + 2,
        "CONTROL: the run takes the job in one take, puts it back and looks for the next in one more"
    );
    engine.stop_ticker(id);
}

/// A job's time bounds what a read waits for, read with the session's own due (`Timing::own_timers_us`):
/// a job started ends the session's dues at its time, the clock moved on brings that time nearer,
/// and a job stopped bounds them no longer. CONTROL: before any job nothing is due as soon. Turned
/// red by dues that leave the jobs out (`Timing::own_timers_us`: the wait runs past the job's
/// time), or that hold a job's time past its stop.
#[test]
fn the_sessions_dues_end_at_the_next_jobs_time() {
    const PERIOD_MS: u32 = 50;
    const MOVED_MS: u32 = 20;
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    sim.rest(&engine);
    let before = engine.dues_left_ms();
    assert!(
        before > PERIOD_MS,
        "CONTROL: nothing due as soon as the job: {before} ms"
    );
    let runs = Arc::new(AtomicUsize::new(0));
    let id = engine
        .start_ticker(u64::from(PERIOD_MS), counting(&runs))
        .expect("the engine runs periodic jobs");
    let started = engine.dues_left_ms();
    assert!(
        (PERIOD_MS..=PERIOD_MS + 1).contains(&started),
        "the dues end at the job's time: {started} ms"
    );
    sim.advance_ms(u64::from(MOVED_MS));
    let moved = engine.dues_left_ms();
    assert!(
        (PERIOD_MS - MOVED_MS..=PERIOD_MS - MOVED_MS + 1).contains(&moved),
        "the job's time nearer by the clock: {moved} ms"
    );
    engine.stop_ticker(id);
    let stopped = engine.dues_left_ms();
    assert!(
        stopped > PERIOD_MS,
        "a stopped job bounds the dues no longer: {stopped} ms"
    );
    assert_eq!(runs.load(Ordering::SeqCst), 0, "no run was due");
}

/// A run is due a period after the PREVIOUS run ended, so a job is not run again to catch up,
/// and the gaps between runs are no shorter than the period. Each run records the reading of the
/// clock it ran at, kept beside the clock by the test that moves it.
#[test]
fn a_job_is_due_a_period_after_its_last_run_ended() {
    const PERIOD_MS: u64 = 25;
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let now_ms = Arc::new(AtomicU64::new(0));
    let at = Arc::new(Mutex::new(Vec::<u64>::new()));
    let (log, clock) = (at.clone(), now_ms.clone());
    let id = engine
        .start_ticker(
            PERIOD_MS,
            Tick::shared(move || {
                log.lock().unwrap().push(clock.load(Ordering::SeqCst));
                true
            }),
        )
        .expect("the engine runs periodic jobs");

    while at.lock().unwrap().len() < 4 {
        assert!(
            now_ms.load(Ordering::SeqCst) < MOST_STEPS,
            "four runs did not come within {MOST_STEPS} ms of the session's clock"
        );
        SessionDrive::read(&*engine, false).expect("the session is open");
        sim.advance_ms(1);
        now_ms.fetch_add(1, Ordering::SeqCst);
    }
    engine.stop_ticker(id);

    let at = at.lock().unwrap();
    assert!(at[0] >= PERIOD_MS, "the first run came at {} ms", at[0]);
    for pair in at.windows(2) {
        assert!(
            pair[1] - pair[0] >= PERIOD_MS,
            "two runs {} ms apart, under the {PERIOD_MS} ms period",
            pair[1] - pair[0]
        );
    }
}

/// A job that answers `false` is over: no later step runs it. The control is the job that
/// answers `true` beside it, which keeps running while the first one is silent.
#[test]
fn a_job_that_answers_false_is_ended() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let once = Arc::new(AtomicUsize::new(0));
    let goes_on = Arc::new(AtomicUsize::new(0));
    let ones = once.clone();
    engine
        .start_ticker(
            10,
            Tick::shared(move || {
                ones.fetch_add(1, Ordering::SeqCst);
                false
            }),
        )
        .expect("the engine runs periodic jobs");
    let control = engine
        .start_ticker(10, counting(&goes_on))
        .expect("the engine runs periodic jobs");

    sim.steps_with_time(&engine, 1, "the control to run five times", || {
        goes_on.load(Ordering::SeqCst) >= 5
    });
    assert_eq!(once.load(Ordering::SeqCst), 1, "it ran once and no more");
    engine.stop_ticker(control);
}

/// A stopped job does not run again, and stopping one that is already stopped, or never was
/// started, changes nothing. The CONTROL is a job started beside it, which the same steps run.
#[test]
fn a_stopped_job_does_not_run_again() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let runs = Arc::new(AtomicUsize::new(0));
    let beside = Arc::new(AtomicUsize::new(0));
    let id = engine
        .start_ticker(10, counting(&runs))
        .expect("the engine runs periodic jobs");
    let control = engine
        .start_ticker(10, counting(&beside))
        .expect("the engine runs periodic jobs");
    sim.steps_with_time(&engine, 1, "the first run", || {
        runs.load(Ordering::SeqCst) >= 1
    });

    engine.stop_ticker(id);
    engine.stop_ticker(id);
    engine.stop_ticker(u64::MAX);
    let after = runs.load(Ordering::SeqCst);
    let beside_after = beside.load(Ordering::SeqCst);
    for _ in 0..80 {
        SessionDrive::read(&*engine, false).expect("the session is open");
        sim.advance_ms(1);
    }
    assert_eq!(
        runs.load(Ordering::SeqCst),
        after,
        "eight periods of steps ran nothing"
    );
    assert!(
        beside.load(Ordering::SeqCst) > beside_after,
        "CONTROL: the same steps ran the job beside it"
    );
    engine.stop_ticker(control);
}

/// A job runs outside the session's lock: what it does, a publish here, takes that lock and
/// goes out on the link.
#[test]
#[cfg(feature = "push")]
fn a_job_may_publish_on_the_session_it_runs_on() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config());
    let on = EngineHold::downgrade(&engine);
    let id = engine
        .start_ticker(
            10,
            Tick::shared(move || {
                let Some(engine) = on.upgrade() else {
                    return false;
                };
                engine
                    .publish_on_wire_all(
                        "demo/tick",
                        &WireKey::literal(),
                        b"t",
                        &PublishOptions::put(),
                    )
                    .is_ok()
            }),
        )
        .expect("the engine runs periodic jobs");

    sim.steps_with_time(&engine, 1, "the stand-in to hear a tick", || {
        router.seen(|seen| seen.samples.iter().any(|(key, _)| key == "demo/tick"))
    });
    engine.stop_ticker(id);
}

/// A job slower than its period runs once for each step that finds it due, and does not hold the
/// caller to run again until it has caught up: one step, one run. Each run takes ten of the
/// session's milliseconds, five periods.
#[test]
fn a_job_slower_than_its_period_runs_once_a_step() {
    let sim = Arc::new(Sim::new(SEED));
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let runs = Arc::new(AtomicUsize::new(0));
    let (count, world) = (runs.clone(), sim.clone());
    let id = engine
        .start_ticker(
            2,
            Tick::shared(move || {
                count.fetch_add(1, Ordering::SeqCst);
                world.advance_ms(10);
                true
            }),
        )
        .expect("the engine runs periodic jobs");

    sim.steps_with_time(&engine, 1, "the first run", || {
        runs.load(Ordering::SeqCst) >= 1
    });
    sim.advance_ms(20);
    let before = runs.load(Ordering::SeqCst);
    SessionDrive::read(&*engine, false).expect("the session is open");
    assert_eq!(
        runs.load(Ordering::SeqCst),
        before + 1,
        "a step found the job due once, and ran it once"
    );
    engine.stop_ticker(id);
}

/// A closed session starts no job.
#[test]
fn a_closed_session_starts_no_job() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    SessionDrive::close(&*engine);
    assert_eq!(
        engine.start_ticker(10, Tick::shared(|| true)),
        Err(wz_capi_port::Refusal::Closed),
        "there is no session to step a job from"
    );
}

/// A value the program puts in the run of a periodic job of the session's, as a callback that run hands a
/// sample may, is a value as any other: it goes on a link that has room, though a heartbeat of another job
/// is owed that link and its turn there comes first. The CONTROLS are that the heartbeat was passed over
/// while the link held a value still to write, and that it is told once the link has room. Turned red by
/// a link passed over by every put of a run, which a heartbeat alone gives way to: a value is not made
/// again.
#[cfg(all(wz_beats_wait, feature = "push"))]
#[test]
fn a_value_put_in_a_jobs_run_waits_for_no_heartbeats_turn() {
    use super::sim::STAND_IN_AT;

    const BEAT_MS: u64 = 60;
    const VALUE_MS: u64 = 100;
    let sim = Sim::new(SEED);
    let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::Held);
    let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
    sim.rest(&engine);
    let values = PublishOptions::put();
    let put = |engine: &super::sim::IpEngine, value: &[u8], options: &PublishOptions<'_>| {
        engine
            .publish_on_wire_all("demo/value", &WireKey::literal(), value, options)
            .map(|_| ())
    };
    let job = |period_ms: u64, value: &'static [u8], options: PublishOptions<'static>| {
        let told = Arc::new(Mutex::new(Vec::new()));
        let (session, slot) = (EngineHold::downgrade(&engine), told.clone());
        engine
            .start_ticker(
                period_ms,
                Tick::shared(move || {
                    let engine = session.upgrade().expect("the session of its job");
                    slot.lock().unwrap().push(put(&engine, value, &options));
                    true
                }),
            )
            .expect("the engine runs periodic jobs");
        told
    };
    let mut beats = values.clone();
    beats.restates = true;
    let beaten = job(BEAT_MS, b"beat", beats);
    let told = job(VALUE_MS, b"value", values.clone());

    sim.withhold_room(STAND_IN_AT);
    assert_eq!(
        put(&engine, b"held", &values),
        Ok(()),
        "CONTROL: the link keeps one"
    );
    sim.advance_ms(BEAT_MS + 1);
    SessionDrive::read(&*engine, false).expect("the session is open");
    assert_eq!(
        *beaten.lock().unwrap(),
        [Err(wz_capi_port::FanoutError::NoRoom)],
        "CONTROL: owed"
    );
    // The value's job is due before the link has room, which has the one owed run at once.
    sim.advance_ms(VALUE_MS - BEAT_MS + 5);
    sim.give_room(STAND_IN_AT);
    sim.rest(&engine);
    assert_eq!(*told.lock().unwrap(), [Ok(())], "the value");
    assert_eq!(
        beaten.lock().unwrap().last(),
        Some(&Ok(())),
        "CONTROL: told once there was room"
    );
    assert_eq!(router.seen(|s| s.pushes), 3, "the one held and both");
}

/// In one run a heartbeat and the values a callback puts each go by their own rule, whichever is put
/// first: the values on a link that has room, the heartbeat not before the one of another job that is owed
/// the link, whose turn the link's room brings. Each beat is told once and no value twice. Turned red by a
/// run weighed as one, whose values then wait with its heartbeat, or whose heartbeat goes with its values.
#[cfg(all(wz_beats_wait, feature = "push"))]
#[test]
fn a_heartbeat_and_the_values_of_its_run_each_go_by_their_own_rule() {
    use super::sim::STAND_IN_AT;
    use wz_capi_port::FanoutError::NoRoom;

    const OWED_MS: u64 = 60;
    const MIXED_MS: u64 = 100;
    let sim = Sim::new(SEED);
    let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::Held);
    let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
    sim.rest(&engine);
    let values = PublishOptions::put();
    let mut beats = values.clone();
    beats.restates = true;
    let put = |engine: &super::sim::IpEngine, value: &[u8], options: &PublishOptions<'_>| {
        engine
            .publish_on_wire_all("demo/value", &WireKey::literal(), value, options)
            .map(|_| ())
    };
    let owed = Arc::new(Mutex::new(Vec::new()));
    let (session, slot, of_owed) = (EngineHold::downgrade(&engine), owed.clone(), beats.clone());
    engine
        .start_ticker(
            OWED_MS,
            Tick::shared(move || {
                let engine = session.upgrade().expect("the session of its job");
                slot.lock().unwrap().push(put(&engine, b"owed", &of_owed));
                true
            }),
        )
        .expect("the engine runs periodic jobs");
    // Each run's puts, in order; the values are the callback's, handed one sample.
    let mixed = Arc::new(Mutex::new(Vec::new()));
    let (session, slot, of_values) = (
        EngineHold::downgrade(&engine),
        mixed.clone(),
        values.clone(),
    );
    engine
        .start_ticker(
            MIXED_MS,
            Tick::shared(move || {
                let engine = session.upgrade().expect("the session of its job");
                let first = slot.lock().unwrap().is_empty();
                let mut run = Vec::new();
                if first {
                    run.push(put(&engine, b"before", &of_values));
                }
                run.push(put(&engine, b"beat", &beats));
                if first {
                    run.push(put(&engine, b"after", &of_values));
                }
                slot.lock().unwrap().push(run);
                true
            }),
        )
        .expect("the engine runs periodic jobs");

    sim.withhold_room(STAND_IN_AT);
    assert_eq!(put(&engine, b"held", &values), Ok(()), "CONTROL: one kept");
    sim.advance_ms(OWED_MS + 1);
    SessionDrive::read(&*engine, false).expect("the session is open");
    assert_eq!(*owed.lock().unwrap(), [Err(NoRoom)], "CONTROL: owed");
    sim.advance_ms(MIXED_MS - OWED_MS + 5);
    sim.give_room(STAND_IN_AT);
    sim.rest(&engine);
    assert_eq!(*owed.lock().unwrap(), [Err(NoRoom), Ok(())]);
    assert_eq!(
        *mixed.lock().unwrap(),
        [vec![Ok(()), Err(NoRoom), Ok(())], vec![Ok(())]]
    );
    assert_eq!(
        router.seen(|s| s.pushes),
        5,
        "the one held, two values, two beats"
    );
}

/// A publisher's heartbeat on two links, the world changing between the look that gives the links to it
/// and its first leg (`Takes::beat_given`): `change` is made there, once, of the run the first period
/// brings, the room of the second link withheld before it where `full`. What each run was told, how
/// many puts each peer had once `undo` was made and the session came to rest, and how many the second had
/// before that.
#[cfg(all(wz_beats_wait, wz_face_places, feature = "listen", feature = "push"))]
fn beaten_as_the_world_changes(
    blocks: bool,
    full: bool,
    change: impl FnOnce(&EngineHold<super::sim::IpEngine>) + Send + 'static,
    undo: impl FnOnce(),
) -> (
    Vec<Result<(), wz_capi_port::FanoutError>>,
    [usize; 2],
    usize,
) {
    use super::sim::STAND_IN_AT;

    const PERIOD_MS: u64 = 60;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    let sim = Sim::new(SEED);
    let first = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::Held);
    let second = sim.tcp_stand_in(beside, 0xc9, CatchAll::Held);
    let config = sim
        .config()
        .with(|config| crate::CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            dial_set: crate::DialSet::Every,
            ..asks
        })
        .dial([STAND_IN_AT, beside].map(|at| format!("tcp/{at}")));
    let engine = sim.open_ip(config);
    sim.rest(&engine);
    assert_eq!(engine.faces_up(), 2, "CONTROL");
    let mut options = PublishOptions::put();
    if blocks {
        options = options.with_congestion_control(wz_session_core::qos::CongestionControl::Block);
    }
    options.restates = true;
    let told = Arc::new(Mutex::new(Vec::new()));
    let (session, slot) = (EngineHold::downgrade(&engine), told.clone());
    engine
        .start_ticker(
            PERIOD_MS,
            Tick::shared(move || {
                let engine = session.upgrade().expect("the session of its job");
                let sent =
                    engine.publish_on_wire_all("demo/beat", &WireKey::literal(), b"beat", &options);
                slot.lock().unwrap().push(sent.map(|_| ()));
                true
            }),
        )
        .expect("the engine runs periodic jobs");
    if full {
        sim.withhold_room(beside);
    }
    let session = EngineHold::downgrade(&engine);
    engine.takes.beat_given.set(Box::new(move || {
        change(&session.upgrade().expect("the session that beats"));
    }));
    sim.advance_ms(PERIOD_MS + 1);
    SessionDrive::read(&*engine, false).expect("the session is open");
    assert!(
        engine.takes.beat_given.take().is_none(),
        "CONTROL: the world changed in the run"
    );
    let before = second.seen(|s| s.pushes);
    undo();
    if full {
        sim.give_room(beside);
    }
    sim.rest(&engine);
    let told = told.lock().unwrap().clone();
    let heard = [first.seen(|s| s.pushes), second.seen(|s| s.pushes)];
    (told, heard, before)
}

/// A heartbeat given a link that other sends fill before its own is told by what its send came to: not
/// sent, and owed that link, which is told it once it has room, behind the values that filled it, and the
/// other link no second time. So of a periodic one, which may be dropped, and of a sporadic one, which
/// may not. Turned red by a heartbeat counted as told by the look before its send, whose drop on the
/// full link the job never hears of.
#[cfg(all(wz_beats_wait, wz_face_places, feature = "listen", feature = "push"))]
#[test]
fn a_heartbeat_whose_link_fills_before_its_send_is_owed_that_link() {
    for blocks in [false, true] {
        let values = Arc::new(AtomicUsize::new(0));
        let fills = values.clone();
        let (told, heard, before) = beaten_as_the_world_changes(
            blocks,
            true,
            move |engine| {
                let value = PublishOptions::put();
                while (0..2).all(|at| engine.has_room(at)) {
                    let put = engine.publish_on_wire_all(
                        "demo/value",
                        &WireKey::literal(),
                        b"value",
                        &value,
                    );
                    assert_eq!(
                        put.map(|_| ()),
                        Ok(()),
                        "CONTROL: each link takes the value"
                    );
                    fills.fetch_add(1, Ordering::Relaxed);
                }
            },
            || (),
        );
        let values = values.load(Ordering::Relaxed);
        assert!(values > 0, "CONTROL: the link had room at the look");
        assert_eq!(before, 0, "CONTROL: the second link wrote nothing");
        assert_eq!(
            told,
            [Err(wz_capi_port::FanoutError::NoRoom), Ok(())],
            "blocks: {blocks}"
        );
        assert_eq!(
            heard,
            [values + 1; 2],
            "the values and one beat each, blocks: {blocks}"
        );
    }
}

/// A heartbeat that finds each link's place taken by another thread since the look is dropped there and
/// owed to both, which are told it once the place is let go of. Turned red by a drop behind another
/// send counted as told, or by a debt nothing looks at once the holder lets go.
#[cfg(all(
    wz_beats_wait,
    wz_face_places,
    wz_transmit_hold,
    feature = "listen",
    feature = "push"
))]
#[test]
fn a_heartbeat_dropped_behind_another_send_is_owed_the_link() {
    use std::sync::mpsc;

    let (let_go, asked) = mpsc::channel::<()>();
    let holder = Arc::new(Mutex::new(None));
    let kept = holder.clone();
    let (told, heard, before) = beaten_as_the_world_changes(
        false,
        false,
        move |engine| {
            let (engine, (holds, held)) = (engine.clone(), mpsc::channel());
            *kept.lock().unwrap() = Some(std::thread::spawn(move || {
                holds
                    .send(SessionDrive::hold_transmit(&*engine, true, 0))
                    .expect("the run waits for it");
                asked.recv().expect("the test lets go");
                SessionDrive::hold_transmit(&*engine, false, 0)
            }));
            assert_eq!(held.recv().expect("the hold's answer"), Ok(()));
        },
        || {
            let_go.send(()).expect("the holder waits");
            let holder = holder.lock().unwrap().take().expect("the holder");
            assert_eq!(holder.join().expect("it let go"), Ok(()));
        },
    );
    assert_eq!(before, 0, "CONTROL: the link was held");
    assert_eq!(told, [Err(wz_capi_port::FanoutError::NoRoom), Ok(())]);
    assert_eq!(heard, [1, 1]);
}

/// A close lets go of each job waiting for its run, once, with the session's lock free, before it
/// returns: a job's drop, which a C program's `drop` is, may take the lock. The CONTROL is the
/// open session, which let go of none. Turned red by a close that lets a job go under the lock, or
/// leaves it held past the close.
#[test]
fn a_close_lets_go_of_each_waiting_job_once_with_the_lock_free() {
    /// Runs its body as it goes.
    struct OnDrop<F: FnMut()>(F);
    impl<F: FnMut()> Drop for OnDrop<F> {
        fn drop(&mut self) {
            (self.0)();
        }
    }
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let told: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    // Periods the script's clock never reaches: no job runs, each waits at the close.
    for period_ms in [10_000, 20_000] {
        // Held, not reached through the session's rows, which the close vacates first: the job
        // goes before the session does, so the hold it keeps ends with it.
        let (session, told) = (EngineHold::clone(&engine), told.clone());
        let gone = OnDrop(move || told.lock().unwrap().push(session.lock_is_free()));
        engine
            .start_ticker(
                period_ms,
                Tick::shared(move || {
                    let _ = &gone;
                    true
                }),
            )
            .expect("the engine runs periodic jobs");
    }
    assert!(
        told.lock().unwrap().is_empty(),
        "CONTROL: the open session let go of no job"
    );
    SessionDrive::close(&*engine);
    assert_eq!(
        *told.lock().unwrap(),
        [true, true],
        "each job went once at the close, the session's lock free"
    );
}

/// A session let go of unclosed lets go of every job of a full table, and of the one the table
/// refused. Turned red by a drop of the session that leaves a row of its jobs undropped.
#[test]
fn a_session_let_go_of_unclosed_lets_go_of_a_full_table_of_jobs() {
    use wz_session_core::caps::MAX_TICKERS;

    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let held = Arc::new(());
    let start = || {
        let kept = held.clone();
        engine.start_ticker(
            10_000,
            Tick::shared(move || {
                let _ = &kept;
                true
            }),
        )
    };
    for _ in 0..MAX_TICKERS {
        assert!(start().is_ok(), "a row for each job of the build's");
    }
    assert!(start().is_err(), "CONTROL: the table is full");
    assert_eq!(
        Arc::strong_count(&held),
        MAX_TICKERS + 1,
        "CONTROL: each row holds its job, and the refused one is gone"
    );
    drop(engine);
    assert_eq!(Arc::strong_count(&held), 1, "every job was let go of");
}

/// A job that stops itself from inside its run runs no more and is let go of once the run is over:
/// the stop frees its row while its runner holds it, and the run's end hands it back to the runner,
/// which lets it go with no lock held. Turned red by a run's end that puts the job back into the
/// row it no longer has: it would run again, and stay held.
#[test]
fn a_job_that_stops_itself_inside_its_run_is_let_go_of_after_it() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let runs = Arc::new(AtomicUsize::new(0));
    let held = Arc::new(());
    let own: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let (count, kept, id_of) = (runs.clone(), held.clone(), own.clone());
    let on = EngineHold::downgrade(&engine);
    let id = engine
        .start_ticker(
            5,
            Tick::shared(move || {
                let _ = &kept;
                count.fetch_add(1, Ordering::SeqCst);
                let own_id = *id_of.lock().unwrap();
                if let (Some(engine), Some(id)) = (on.upgrade(), own_id) {
                    engine.stop_ticker(id);
                }
                true
            }),
        )
        .expect("the engine runs periodic jobs");
    *own.lock().unwrap() = Some(id);

    sim.steps_with_time(&engine, 1, "the first run", || {
        runs.load(Ordering::SeqCst) >= 1
    });
    assert_eq!(
        Arc::strong_count(&held),
        1,
        "the job was let go of once its run was over"
    );
    sim.advance_ms(50);
    SessionDrive::read(&*engine, false).expect("the session is open");
    assert_eq!(runs.load(Ordering::SeqCst), 1, "a stopped job runs no more");
}

/// A job stopped on a thread that no call of the session runs on, while a step runs it on another,
/// is joined: the stop returns after the run has ended and the job was let go of. The CONTROL is
/// the stop while the run is held inside: not returned, the job standing. Turned red by a stop that
/// returns while its job still runs, or before its runner let the job go.
#[cfg(feature = "threads")]
#[test]
fn a_stop_on_another_thread_returns_after_the_run_and_the_jobs_drop() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    let router = super::Router::start(CatchAll::None);
    let engine = super::open(&router);
    let held = Arc::new(());
    let entered = Arc::new(AtomicBool::new(false));
    let (release, released) = channel::<()>();
    let released = Mutex::new(released);
    let (kept, ran) = (held.clone(), entered.clone());
    let id = engine
        .start_ticker(
            1,
            Tick::shared(move || {
                let _ = &kept;
                ran.store(true, Ordering::SeqCst);
                let _ = released
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5));
                true
            }),
        )
        .expect("the engine runs periodic jobs");
    let stepping = {
        let (engine, entered) = (engine.clone(), entered.clone());
        std::thread::spawn(move || {
            while !entered.load(Ordering::SeqCst) {
                let _ = SessionDrive::read(&*engine, false);
            }
        })
    };
    while !entered.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
    let (returned, stopped) = channel::<usize>();
    let stopping = {
        let (engine, job) = (engine.clone(), Arc::downgrade(&held));
        std::thread::spawn(move || {
            engine.stop_ticker(id);
            let _ = returned.send(job.strong_count());
        })
    };
    assert_eq!(
        stopped.recv_timeout(Duration::from_millis(200)),
        Err(RecvTimeoutError::Timeout),
        "CONTROL: the stop waits while the job runs"
    );
    assert_eq!(Arc::strong_count(&held), 2, "CONTROL: the job stands");
    release.send(()).expect("the job waits for its release");
    assert_eq!(
        stopped
            .recv_timeout(Duration::from_secs(5))
            .expect("the run's end woke the stop"),
        1,
        "the job was let go of before the stop returned"
    );
    stopping.join().expect("the stop returns");
    stepping.join().expect("the step returns");
}
