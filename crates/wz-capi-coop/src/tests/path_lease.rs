// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lease task of a path (`link-tasks`, `Session::path_lease_turn`): a turn with no read at
//! all sends the KeepAlive of each tick its path's link was silent in, once, and a turn of a path
//! with no link sends nothing; the session's task doors name the task after its path.

use core::ffi::CStr;
use std::sync::atomic::Ordering;

use wz_capi_port::SessionDrive;
use wz_session_core::link_settings::{LinkSettings, LinkStatements, PathTasks};

use super::sim::{each_seed, Sim, STAND_IN_AT};
use super::CatchAll;
use crate::CoopConfig;

/// The lease the session advertises, short so the ticks pass in a few moves of the clock.
const LEASE_MS: u64 = 600;

/// An endpoint the session names after the stand-in's, which the stand-in answers first, so no
/// link stands at it.
const UNDIALLED: &str = "udp/10.0.0.9:7447";

/// Turns of a path's keep-alives, each where the last said the next is owed, with no read between
/// them: a KeepAlive leaves on the path's link for each silent tick, and a second turn at the same
/// instant ends no tick again. The first tick may have spoken in the bring-up; the three after it
/// are silent. CONTROL: the turn of a path whose endpoint no link stands at, made at each of the
/// same instants, sends nothing, and owes its next within the tick. Turned red by a turn that
/// reaches no link of its path, one that reaches a link outside it (`PathTaskTable::of_row` in
/// `Session::path_lease_turn`), or a link placed with no path (`PathTaskTable::place`).
#[test]
fn path_lease_turn_sends_the_keep_alives_of_its_paths_link_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        // Bundled by the text the config writes, a key no link reads in it.
        let dialled = format!("udp/{STAND_IN_AT}#unheard=1");
        let lease = PathTasks {
            lease_apart: true,
            ..PathTasks::default()
        };
        let mut statements = LinkStatements::new();
        for (name, endpoint) in [("near", dialled.as_str()), ("far", UNDIALLED)] {
            statements
                .state_path(name, &[endpoint], LinkSettings::default(), lease)
                .expect("a path of one endpoint");
        }
        let config = sim
            .config()
            .with(|config| CoopConfig {
                lease_ms: LEASE_MS,
                ..config
            })
            .dial(vec![dialled.clone(), UNDIALLED.to_owned()]);
        let engine = sim.open_stating(config, statements);
        let door = |name: &CStr| {
            (0..engine.path_task_count())
                .find(|&door| engine.path_task_name(door) == Some(name))
                .expect("the path's lease task")
        };
        let (near, far) = (door(c"near/lease"), door(c"far/lease"));
        let keep_alives = || engine.takes.keep_alives.load(Ordering::SeqCst);
        let mut next_in_ms = engine
            .path_lease_turn_on(near)
            .expect("the session is open");
        let (mut sent, mut left) = (0, 0);
        for _ in 0..4 {
            assert!(
                (1..=LEASE_MS).contains(&next_in_ms),
                "the next turn is owed within the tick: {next_in_ms}"
            );
            sim.advance_ms(next_in_ms);
            let (before, counted) = (sim.addressed_to(STAND_IN_AT), keep_alives());
            let far_in_ms = engine.path_lease_turn_on(far).expect("the session is open");
            assert_eq!(
                (sim.addressed_to(STAND_IN_AT), keep_alives()),
                (before, counted),
                "CONTROL: a turn of a path no link stands at sends nothing"
            );
            assert!(
                (1..=LEASE_MS).contains(&far_in_ms),
                "CONTROL: a path with no link owes its next turn within the tick: {far_in_ms}"
            );
            next_in_ms = engine
                .path_lease_turn_on(near)
                .expect("the session is open");
            left += sim.addressed_to(STAND_IN_AT) - before;
            sent += keep_alives() - counted;
            let again = keep_alives();
            let _ = engine
                .path_lease_turn_on(near)
                .expect("the session is open");
            assert_eq!(keep_alives(), again, "a tick is ended once");
        }
        assert!(sent >= 3, "{sent} KeepAlives for four ticks with no read");
        assert!(
            left >= sent,
            "{sent} KeepAlives sent, {left} datagrams left"
        );
        SessionDrive::close(&*engine);
        assert_eq!(engine.path_lease_turn_on(near), None, "a closed session");
    });
}

/// A path's lease task, on a session whose program supplies its time, sends the keep-alives of the
/// path's link as that time passes and not as the host's does: the program moves its time some
/// leases on while the host's moves a few milliseconds, and the peer hears the session in each tick
/// of it, in every schedule of the program's words beside the task's turns and waits.
/// Turned red by a task that waits for the host's clock alone (the watch of
/// `Session::run_lease` left out).
#[cfg(all(feature = "time-base", feature = "model", feature = "threads"))]
#[test]
fn a_paths_lease_task_keeps_the_programs_time() {
    super::sim::every_schedule(|sim| {
        let _router = sim.stand_in(CatchAll::None);
        let dialled = format!("udp/{STAND_IN_AT}");
        let lease = PathTasks {
            lease_apart: true,
            ..PathTasks::default()
        };
        let mut statements = LinkStatements::new();
        statements
            .state_path("near", &[dialled.as_str()], LinkSettings::default(), lease)
            .expect("a path of one endpoint");
        let time = sim.program_time();
        let config = sim
            .config()
            .with(|config| CoopConfig {
                lease_ms: LEASE_MS,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                clock_moves: Some(time.clone()),
                ..asks
            })
            .dial(vec![dialled]);
        let engine = sim.open_stating(config, statements);
        let door = (0..engine.path_task_count())
            .find(|&door| engine.path_task_name(door) == Some(c"near/lease"))
            .expect("the path's lease task");
        wz_host_sync::model::scope(|threads| {
            let tick_ms = engine
                .path_lease_turn_on(door)
                .expect("the session is open");
            let task = threads.spawn(|| engine.run_lease_on(door));
            sim.heard_in_program_time(&time, tick_ms);
            SessionDrive::close(&*engine);
            task.join();
        });
    });
}

/// A path's task the program armed on a session that ended before its run began runs nothing and
/// says so: with no read task, neither the end of its links nor a close moves the run the task was
/// armed in. The CONTROL is that the task was still the program's to run, as one run already is not
/// armed. Turned red by a run that asks for the run alone and not for the session
/// (`Session::runs_in` in `Session::run_path_task`).
#[test]
fn a_path_task_run_on_a_session_that_ended_since_its_arm_is_refused() {
    use crate::ProgramTaskRefused;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let dialled = format!("udp/{STAND_IN_AT}");
        let lease = PathTasks {
            lease_apart: true,
            ..PathTasks::default()
        };
        let mut statements = LinkStatements::new();
        statements
            .state_path("near", &[dialled.as_str()], LinkSettings::default(), lease)
            .expect("a path of one endpoint");
        let engine = sim.open_stating(sim.config().dial(vec![dialled]), statements);
        engine.arm_path_task(0).expect("no task of the path runs");
        router.send(super::Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link's end to end the session", || {
            SessionDrive::is_closed(&*engine)
        });
        assert_eq!(
            engine.run_path_task(0),
            Err(ProgramTaskRefused::Stopped),
            "seed {seed:#x}: the session ended before the run began"
        );
        assert_eq!(
            engine.run_path_task(0),
            Err(ProgramTaskRefused::NotArmed),
            "CONTROL: seed {seed:#x}: the refused run took the arm"
        );
        SessionDrive::close(&*engine);
    });
}

/// A close made in a callback returns while a path's task the program armed is neither run nor
/// withdrawn: no task is waited for from inside a callback, as one may be in a callback that waits
/// for the close. The task is the program's still, and withdrawn after. CONTROL: the callback ran
/// once, and closed the session. Turned red, as a deadlock of the one thread, by a close that waits
/// for the paths' tasks there (`waits` in `Session::stop_path_tasks`).
#[cfg(all(feature = "push", feature = "model", feature = "threads"))]
#[test]
fn a_close_inside_a_callback_waits_for_no_path_task() {
    use std::sync::Arc;
    use wz_capi_port::{SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    super::sim::every_schedule(|sim| {
        let router = sim.stand_in(CatchAll::None);
        let dialled = format!("udp/{STAND_IN_AT}");
        let lease = PathTasks {
            lease_apart: true,
            ..PathTasks::default()
        };
        let mut statements = LinkStatements::new();
        statements
            .state_path("near", &[dialled.as_str()], LinkSettings::default(), lease)
            .expect("a path of one endpoint");
        let engine = sim.open_stating(sim.config().dial(vec![dialled]), statements);
        let calls = Arc::new(core::sync::atomic::AtomicUsize::new(0));
        let sink = {
            let (session, calls) = (crate::EngineHold::downgrade(&engine), calls.clone());
            SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                calls.fetch_add(1, Ordering::SeqCst);
                let engine = session.upgrade().expect("the test holds the session");
                SessionDrive::close(&*engine);
            })
        };
        engine
            .declare_entity_on_wire(
                "demo/path/a",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
            )
            .expect("declared");
        engine.arm_path_task(0).expect("no task of the path runs");
        router.send(super::Command::Push("demo/path/a", b"p"));
        sim.reads_until(&engine, "the callback", || {
            calls.load(Ordering::SeqCst) == 1
        });
        assert!(SessionDrive::is_closed(&*engine), "CONTROL: closed");
        engine
            .cancel_path_task(0)
            .expect("the task is armed still and not begun");
    });
}

/// A start refused for a thread the system did not give leaves the session's path tasks as it found
/// them: the one the program armed is armed still, and the one the library made a thread for has
/// none, which the program arms after. The start waits for neither a run of the program's nor a
/// turn of its own thread. CONTROL: the start asked a second thread for its team. Turned red, as a
/// deadlock of the one thread, by a refused start that stops the paths' tasks as a stop does, which
/// waits for the program's; and by one that leaves its thread to the path
/// (`Session::join_refused_paths`).
#[cfg(all(feature = "model", wz_leaders, not(wz_owners)))]
#[test]
fn a_start_refused_a_thread_leaves_the_path_tasks_as_it_found_them() {
    use wz_capi_port::ReadTaskStartRefused;
    use wz_session_core::policy::ConcurrentReads;

    super::sim::every_schedule(|sim| {
        let _router = sim.stand_in(CatchAll::None);
        let dialled = format!("udp/{STAND_IN_AT}");
        let lease = PathTasks {
            lease_apart: true,
            ..PathTasks::default()
        };
        let mut statements = LinkStatements::new();
        for (name, endpoint) in [("near", dialled.as_str()), ("far", UNDIALLED)] {
            statements
                .state_path(name, &[endpoint], LinkSettings::default(), lease)
                .expect("a path of one endpoint");
        }
        let config = sim
            .config()
            .dial(vec![dialled.clone(), UNDIALLED.to_owned()]);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_concurrent_reads(ConcurrentReads::On)
            .expect("a build with a team admits it on");
        let engine = sim.open_stating_under(config, statements, policy);
        engine.arm_path_task(0).expect("no task of the path runs");
        let mut asked = 0;
        let refused = engine.start_reader(false, |body| {
            asked += 1;
            if asked > 1 {
                return Err(ReadTaskStartRefused::NoThread);
            }
            wz_platform::os::spawn(move || body.run()).map_err(|_| ReadTaskStartRefused::NoThread)
        });
        assert_eq!(refused, Err(ReadTaskStartRefused::NoThread));
        assert_eq!(asked, 2, "CONTROL: the start asked a second thread");
        assert!(!SessionDrive::read_task_is_running(&*engine));
        engine
            .arm_path_task(1)
            .expect("the start left it no thread");
        for door in [0, 1] {
            engine
                .cancel_path_task(door)
                .expect("the task is armed and not begun");
        }
        SessionDrive::close(&*engine);
    });
}
