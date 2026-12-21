// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two threads of the host step one session at once (`SessionDrive::step_once`): what the test
//! holds is a property of every interleaving the host's scheduler may choose, so it runs on the
//! host's threads and sockets, against the router stand-in on a thread of its own. A wait here
//! waits for its event; the wall clock bounds it only so that a session that never brings the
//! event about fails rather than hangs (`docs/deterministic-tests.md`, the system layer).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, StepRefused, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::{open, CatchAll, Command, Engine, Router};

/// How long a wait for an event may take before the test fails rather than hangs.
const STALL: Duration = Duration::from_secs(5);

/// The samples a subscriber was handed, each with the thread its callback ran on.
type Handed = Mutex<Vec<(std::thread::ThreadId, u8)>>;

/// One step of `engine` beside another thread's: it steps the session, or is told the other does
/// and hands out nothing.
fn step_beside(engine: &Engine, most_ms: u32, handed: &Handed) {
    let here = || {
        let own = std::thread::current().id();
        let handed = handed.lock().unwrap();
        handed.iter().filter(|(on, _)| *on == own).count()
    };
    let before = here();
    match SessionDrive::step_once(engine, most_ms) {
        Ok(()) => {}
        Err(StepRefused::ReadUnderWay) => {
            assert_eq!(here(), before, "a refused step handed a sample out")
        }
        Err(refused) => panic!("a session without its read task steps: {refused:?}"),
    }
}

/// Step `engine` with the bound `most_ms` until `done`.
fn steps_until(
    engine: &Engine,
    most_ms: u32,
    handed: &Handed,
    what: &str,
    mut done: impl FnMut() -> bool,
) {
    let deadline = Instant::now() + STALL;
    while !done() {
        assert!(Instant::now() < deadline, "stalled waiting for {what}");
        step_beside(engine, most_ms, handed);
    }
}

/// Two threads step one session at once while a batch of samples arrives: a step is refused for
/// the other's alone and hands out nothing then, and each sample of the batch is handed to the subscriber once.
#[test]
fn two_steps_at_once_hand_each_sample_out_once() {
    const SAMPLES: u8 = 20;
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let handed: Arc<Handed> = Arc::default();
    let into = handed.clone();
    let declares_before = router.seen(|s| s.declares);
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let on = std::thread::current().id();
                    let mut into = into.lock().unwrap();
                    into.extend(sample.payload.iter().map(|&byte| (on, byte)));
                }),
            ),
        )
        .expect("the session declares the subscriber");
    steps_until(
        &engine,
        0,
        &handed,
        "the router to see the subscriber",
        || router.seen(|s| s.declares) > declares_before,
    );

    let all = |handed: &Handed| handed.lock().unwrap().len() >= usize::from(SAMPLES);
    let other = engine.clone();
    let seen = handed.clone();
    let beside = std::thread::spawn(move || {
        let deadline = Instant::now() + STALL;
        while !all(&seen) && Instant::now() < deadline {
            step_beside(&other, 5, &seen);
        }
    });
    router.send(Command::PushBatch("demo/a", SAMPLES));
    steps_until(&engine, 5, &handed, "every sample of the batch", || {
        all(&handed)
    });
    beside.join().expect("the other thread's steps return");
    // What a step still reads after the batch is nothing more of it.
    SessionDrive::step_once(&*engine, 0).expect("the session steps");
    let mut handed: Vec<u8> = handed.lock().unwrap().iter().map(|&(_, s)| s).collect();
    handed.sort_unstable();
    assert_eq!(
        handed,
        (0..SAMPLES).collect::<Vec<u8>>(),
        "each sample once, whichever step read it"
    );
}
