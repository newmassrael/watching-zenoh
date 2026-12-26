// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The clock a session's scouting starts on is the session's own
//! (`scout::scouted::start_on_session_clock`): for a session on no time base, the host's clock the
//! session was opened on, so a scouting an ABI once timed by the host's clock reads the same time.
//! The window its open is held for is measured on that clock too, and is held by stepping the
//! session where nobody reads it yet (`start_window`).

use std::sync::atomic::Ordering;
use std::time::Duration;

#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
use wz_capi_port::DrivenTurn;
use wz_session_core::link_settings::LinkStatements;
use wz_session_core::policy::Original;

#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
use super::sim::counting_subscriber;
use super::sim::{each_seed, DialEngine, DialPlan, Dials, SetClock, Sim};
use super::CatchAll;
use crate::open_plan::CoopBuild;
use crate::start_window::StartWindow;
use crate::{ClockSource, CoopConfig, CoopLinks, EngineHold, OpenPersistence, OpenRetry, Session};

/// The window the opens here are held for, and its length in milliseconds.
const WINDOW: Duration = Duration::from_millis(WINDOW_MS);
const WINDOW_MS: u64 = 200;

/// How many milliseconds of the session's clock `window` holds the open of `engine`.
fn held_ms<L: CoopLinks + 'static>(
    sim: &Sim,
    engine: &Session<L, SetClock>,
    window: &StartWindow,
) -> u64 {
    let from_ms = sim.clock().now_us() / 1_000;
    window.hold(engine).expect("no bound of its phase");
    sim.clock().now_us() / 1_000 - from_ms
}

/// The clock the scouting is handed reads the time of the clock the session was opened on, and
/// moves as it does. Turned red by a scouting clock that is not the session's.
#[test]
fn a_sessions_scouting_reads_the_clock_the_session_was_opened_on() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let host = sim.clock();
        let scouting = engine.clock_copy();
        assert_eq!(
            scouting.now_us(),
            host.now_us(),
            "the clock the session was opened on"
        );
        host.0.fetch_add(5_000, Ordering::SeqCst);
        assert_eq!(
            scouting.now_us(),
            host.now_us(),
            "and it moves as that clock does"
        );
    });
}

/// A router's open is held for the whole `scouting/delay` its document states, on the session's
/// clock, whatever it found, and not at all where that is zero (the CONTROL of an open slow for
/// another reason). The hold of a session nobody reads yet steps it, and the world's waits spend that
/// clock, so the window passes with no wall time. Turned red by a window that does not take the plan's
/// delay, a hold measured on another clock, or one that ends at the link that is up already.
#[test]
fn a_routers_open_is_held_until_the_sessions_clock_passes_its_window() {
    use wz_open_plan::open_plan::{dial_role, OpenPlan, StatedEndpoints};

    for delay_ms in [0, WINDOW_MS] {
        let document = format!(
            r#"{{ mode: "router", listen: {{ endpoints: ["tcp/127.0.0.1:7447"] }},
                  timestamping: {{ enabled: false }},
                  scouting: {{ delay: {delay_ms}, multicast: {{ enabled: false }} }} }}"#
        );
        let plan = OpenPlan::resolve::<CoopBuild>(
            dial_role::<CoopBuild>(Some("router")),
            StatedEndpoints::default(),
            Some(&document),
            Original::ZenohC,
        )
        .expect("a document this engine reads");
        let window = StartWindow::of(&plan);
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config());
            assert_eq!(engine.faces_up(), 1, "CONTROL: the link is up");
            sim.spend_idle_waits();
            assert_eq!(held_ms(&sim, &engine, &window), delay_ms);
        });
    }
}

/// A session that dialled behind its open and that nobody reads yet, as one its open leaves to a
/// driver of the program's.
fn dialled_behind(sim: &Sim, plan: DialPlan) -> EngineHold<DialEngine> {
    let dials = Dials::new();
    dials.plan(plan);
    let config = sim.config().with(|config| CoopConfig {
        persistence: OpenPersistence {
            connect: OpenRetry::Behind,
            ..config.persistence
        },
        ..config
    });
    sim.spend_idle_waits();
    let engine = sim
        .open_dialling_stating(config, LinkStatements::new(), &dials)
        .expect("an open that waits for no link");
    assert_eq!(engine.faces_up(), 0, "CONTROL: no link as the engine opens");
    engine
}

/// The open of a session nobody reads yet brings its link up itself while its window holds it, and
/// ends with the link, not with the window: a dial answered after 20 ms of the session's clock is
/// up when the hold returns, long before the window's end. Turned red by a hold that waits for a
/// link without stepping the session, which nothing then brings up.
#[test]
fn an_open_nobody_reads_yet_brings_its_link_up_within_its_window() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = dialled_behind(&sim, DialPlan::MadeAfter(20));
        let held = held_ms(&sim, &engine, &StartWindow::first_endpoint_within(WINDOW));
        assert_eq!(engine.faces_up(), 1, "the open returns with its link up");
        assert!((20..WINDOW_MS).contains(&held), "held {held} ms");
    });
}

/// The window of an open whose endpoint nobody answers ends at its time on the session's clock, and
/// the open returns with no link. Turned red by a hold that ends at a step that found nothing, or
/// that waits past its window.
#[test]
fn a_window_whose_endpoint_nobody_answers_ends_at_its_time() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = dialled_behind(&sim, DialPlan::Unanswered);
        let held = held_ms(&sim, &engine, &StartWindow::first_endpoint_within(WINDOW));
        assert_eq!(held, WINDOW_MS);
        assert_eq!(engine.faces_up(), 0);
    });
}

/// What reaches a session between the last step of its open's hold and the first turn of the
/// driver it is handed to is not lost to it: a put sent in between is heard by a subscriber
/// declared in between, the driver turning again only where a wait it was told of is ready and
/// the clock standing still. CONTROL: nothing is heard before the first turn. Turned red by a
/// hand-over that leaves the driver waiting on what the hold's last step waited on, or on nothing
/// of the link.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_put_that_comes_before_the_drivers_first_turn_is_heard() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = dialled_behind(&sim, DialPlan::Made);
        StartWindow::first_endpoint_within(WINDOW)
            .hold(&engine)
            .expect("no bound of its phase");
        assert_eq!(engine.faces_up(), 1, "CONTROL: the open returns linked");
        let heard = counting_subscriber(&engine);
        router.push("demo/window", b"early");
        sim.turns_to_rest();
        let from_us = sim.clock().now_us();
        assert_eq!(heard.load(Ordering::SeqCst), 0, "CONTROL: nobody read yet");
        let run = engine.arm_driven_reader().expect("no read runs yet");
        let mut waits = Vec::new();
        let mut turned = engine.driven_turn(run, u32::MAX, &mut waits);
        while heard.load(Ordering::SeqCst) == 0
            && matches!(turned, DrivenTurn::Wait { .. })
            && sim.ends_a_drivers_wait(&waits)
        {
            turned = engine.driven_turn(run, u32::MAX, &mut waits);
        }
        // Ended before anything is judged: a session let go of waits for its driver.
        engine.end_driven_reader(run);
        assert_eq!(
            heard.load(Ordering::SeqCst),
            1,
            "the driver was left to {turned:?} on {waits:?}"
        );
        assert_eq!(sim.clock().now_us(), from_us);
    });
}
