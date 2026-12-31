// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The hold of every link's transmit admission the program keeps across its calls
//! (`SessionDrive::hold_transmit`): a session dialled to the host's stand-in router over
//! loopback, its hold taken and let go of on the test's thread and its sends made on another.

use wz_capi_port::{SessionDrive, TransmitHoldRefused};

use super::{open, CatchAll, Engine, Router};

fn hold(engine: &Engine, take: bool, most_ms: u32) -> Result<(), TransmitHoldRefused> {
    SessionDrive::hold_transmit(engine, take, most_ms)
}

/// A droppable put of another thread finds the held link and is dropped at once and told, as
/// pico's put fails when its try of the transmit lock finds it held; once the hold is let go of
/// the same put is sent and reaches the router, and the dropped one never does. CONTROL: before
/// the take the put is sent. Turned red by a take that keeps no place across the call
/// (`TransmitKept::try_keep`), or a let go that leaves one held.
#[cfg(all(feature = "push", wz_transmit_hold))]
#[test]
fn a_held_link_drops_another_threads_droppable_put_until_it_is_let_go() {
    use wz_capi_port::{FanoutError, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    let engine: &Engine = &engine;
    let put = |key: &str| {
        engine
            .publish_on_wire_all(
                key,
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Drop),
            )
            .map(|_| ())
    };
    let put_beside = |key: &str| {
        std::thread::scope(|scope| {
            scope
                .spawn(|| put(key))
                .join()
                .expect("the other thread put")
        })
    };
    assert_eq!(
        put_beside("demo/free"),
        Ok(()),
        "CONTROL: a free link sends"
    );
    assert_eq!(hold(engine, true, 0), Ok(()));
    assert_eq!(
        put_beside("demo/held"),
        Err(FanoutError::HeldConduit),
        "the put found its link held and was dropped at once"
    );
    assert_eq!(hold(engine, false, 0), Ok(()));
    assert_eq!(put_beside("demo/after"), Ok(()));
    super::until(
        engine,
        "the router to receive the put made after the let go",
        || router.seen(|seen| seen.samples.iter().any(|(key, _)| key == "demo/after")),
    );
    assert!(
        router.seen(|seen| !seen.samples.iter().any(|(key, _)| key == "demo/held")),
        "the dropped put was never sent"
    );
}

/// A take while a hold is held is refused, from the holding thread and from another; a let go
/// is refused with none held and from a thread that does not hold it; once let go of, another
/// thread takes the hold and lets go of it itself. Turned red by a claim that lets two takes
/// interleave or a let go that a thread other than the holder makes (`Session::let_go_transmit`).
#[cfg(wz_transmit_hold)]
#[test]
fn a_hold_is_one_threads_and_is_refused_to_every_other_use() {
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    let engine: &Engine = &engine;
    let beside = |take_then_let_go: bool| {
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    if take_then_let_go {
                        (hold(engine, true, 0), hold(engine, false, 0))
                    } else {
                        (hold(engine, false, 0), hold(engine, true, 0))
                    }
                })
                .join()
                .expect("the other thread asked")
        })
    };
    assert_eq!(hold(engine, false, 0), Err(TransmitHoldRefused::NoneHeld));
    assert_eq!(hold(engine, true, 0), Ok(()));
    assert_eq!(
        hold(engine, true, 0),
        Err(TransmitHoldRefused::AlreadyHeld),
        "a second take of the holding thread"
    );
    assert_eq!(
        beside(false),
        (
            Err(TransmitHoldRefused::OtherThread),
            Err(TransmitHoldRefused::AlreadyHeld)
        ),
        "another thread neither lets go of the hold nor takes it"
    );
    assert_eq!(hold(engine, false, 0), Ok(()));
    assert_eq!(hold(engine, false, 0), Err(TransmitHoldRefused::NoneHeld));
    assert_eq!(
        beside(true),
        (Ok(()), Ok(())),
        "another thread takes the hold let go of, and lets go of it"
    );
}

/// A close made by the holding thread lets go of its hold first and returns, though the read task
/// steps the held link; the closed session then refuses a take and a let go as closed. Turned red
/// by a close that waits for its own thread's hold (the read task's stop waits on a read that
/// waits on the held place), or one that leaves the hold for a let go after it.
#[cfg(wz_transmit_hold)]
#[test]
fn the_holding_threads_close_lets_go_of_its_hold() {
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    let engine: &Engine = &engine;
    SessionDrive::start_read_task(engine).expect("the read task starts");
    // The read task holds the place only within a step: a second is waited past it.
    assert_eq!(hold(engine, true, 1_000), Ok(()));
    SessionDrive::close(engine);
    assert_eq!(hold(engine, false, 0), Err(TransmitHoldRefused::Closed));
    assert_eq!(hold(engine, true, 0), Err(TransmitHoldRefused::Closed));
}

/// A read or a step made by the thread that keeps the hold reads nothing and answers at once, as one
/// made inside a callback does, since what it wrote on a link would wait for that thread's own hold;
/// one made after the let go reads the session. The CONTROL is the step before the take. Turned red
/// by a read that sits in the reader's seat whoever keeps the hold (`Session::read_direct`).
#[cfg(wz_transmit_hold)]
#[test]
fn a_step_of_the_holding_thread_reads_nothing_until_it_lets_go() {
    use wz_capi_port::StepRefused;

    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    let engine: &Engine = &engine;
    let step = || SessionDrive::step_once(engine, 0);
    assert_eq!(step(), Ok(()), "CONTROL: a step with no hold kept");
    assert_eq!(hold(engine, true, 0), Ok(()));
    assert_eq!(step(), Err(StepRefused::ReadUnderWay));
    assert_eq!(SessionDrive::read(engine, false), Ok(()));
    let beside = std::thread::scope(|scope| scope.spawn(step).join().expect("the step's thread"));
    assert_eq!(beside, Ok(()), "a step of another thread is made");
    assert_eq!(hold(engine, false, 0), Ok(()));
    assert_eq!(step(), Ok(()), "a step after the let go");
}

/// A session of `sim` with a stand-in router, and a subscriber of its on `demo/in` whose callback
/// notes the payload's first byte in what this hands back and, at the first sample, runs `beside`
/// and takes the hold, which it keeps as it returns.
#[cfg(all(wz_transmit_hold, feature = "push"))]
fn keeping_at_its_first_sample(
    sim: &super::sim::Sim,
    lease_ms: u64,
    beside: impl Fn() + Send + Sync + 'static,
) -> (
    super::sim::StandIn,
    crate::EngineHold<super::sim::IpEngine>,
    std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
) {
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{ListenerAsk, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    use super::sim::STAND_IN_AT;

    let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
    let engine = sim.open_ip(
        sim.config()
            .with(|config| crate::CoopConfig { lease_ms, ..config })
            .asking(|asks| crate::OpenAsks {
                zid: super::config_zid(0xd5),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
    let declares_before = router.seen(|s| s.declares);
    let (session, into) = (crate::EngineHold::downgrade(&engine), heard.clone());
    engine
        .declare_entity_on_wire(
            "demo/in",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let first = {
                        let mut heard = into.lock().unwrap();
                        heard.push(sample.payload[0]);
                        heard.len() == 1
                    };
                    if let (true, Some(engine)) = (first, session.upgrade()) {
                        beside();
                        assert_eq!(SessionDrive::hold_transmit(&*engine, true, 0), Ok(()));
                    }
                }),
            ),
        )
        .expect("the session declares the subscriber");
    sim.steps_until(&engine, 0, "the router to see the subscriber", || {
        router.seen(|s| s.declares) > declares_before
    });
    sim.rest(&engine);
    (router, engine, heard)
}

/// Step `engine` until a step answers other than that it stepped, turning the world after each:
/// that answer.
#[cfg(all(wz_transmit_hold, any(feature = "push", feature = "queryable")))]
fn step_until_refused<L: crate::CoopLinks + 'static>(
    sim: &super::sim::Sim,
    engine: &crate::engine::Session<L, super::sim::SetClock>,
) -> wz_capi_port::StepRefused {
    for _ in 0..1_000 {
        if let Err(refused) = SessionDrive::step_once(engine, 0) {
            return refused;
        }
        sim.turn();
    }
    panic!("no step of a thousand kept the hold");
}

/// A callback a step runs takes the hold and returns with it kept, with a keep-alive of the link
/// come due in the call: the step writes nothing more and ends there, answering as a step of the
/// holding thread does, and the keep-alive leaves in a step after the let go. The CONTROL is the
/// clock, moved past a keep-alive's pace in the call. Turned red by a step that writes what its
/// link owes after a callback kept the hold, which waits on its own thread.
#[cfg(all(wz_transmit_hold, feature = "push"))]
#[test]
fn a_step_whose_callback_keeps_the_hold_leaves_the_keep_alive_to_the_steps_after_the_let_go() {
    use std::sync::atomic::Ordering;

    use super::Command;

    const LEASE_MS: u64 = 4_000;
    // Past the units one read takes between two readings of its clock (`RUN_UNITS` of
    // `wz_session_core::face_read::walk`), so the read that made the call finds the keep-alive due.
    const PUSHES: usize = 80;
    super::sim::each_seed(|seed| {
        let sim = super::sim::Sim::new(seed);
        let clock = sim.clock();
        // Half a lease: past the pace of the keep-alives and within the lease.
        let beside = move || {
            clock.0.fetch_add(LEASE_MS * 500, Ordering::SeqCst);
        };
        let (router, engine, heard) = keeping_at_its_first_sample(&sim, LEASE_MS, beside);
        let sent = || engine.takes.keep_alives.load(Ordering::SeqCst);
        // The pace is asked whether the session sent anything since its last: a KeepAlive just
        // sent begins one in which it sends nothing else.
        let opened = sent();
        sim.steps_with_time(&engine, 10, "a keep-alive", || sent() > opened);
        let before = sent();
        for _ in 0..PUSHES {
            router.send(Command::Push("demo/in", b"v"));
            sim.turn();
        }
        assert_eq!(
            step_until_refused(&sim, &engine),
            wz_capi_port::StepRefused::ReadUnderWay
        );
        assert!(!heard.lock().unwrap().is_empty(), "the callback ran");
        assert_eq!(sent(), before, "nothing was written under the hold");
        assert_eq!(SessionDrive::hold_transmit(&*engine, false, 0), Ok(()));
        sim.steps_until(&engine, 0, "the keep-alive that came due", || {
            sent() > before
        });
        sim.steps_until(&engine, 0, "every sample", || {
            heard.lock().unwrap().len() == PUSHES
        });
        assert_eq!(engine.faces_up(), 1, "the link stays up");
    });
}

/// The samples of a frame whose first one's callback keeps the hold are each handed out once and in
/// order, whether the step that kept it or one after the let go hands the rest. Turned red by a
/// step that ends at the kept hold and loses what it had read.
#[cfg(all(wz_transmit_hold, feature = "push"))]
#[test]
fn a_frame_whose_first_sample_keeps_the_hold_is_handed_out_whole() {
    use super::Command;

    super::sim::each_seed(|seed| {
        let sim = super::sim::Sim::new(seed);
        let (router, engine, heard) = keeping_at_its_first_sample(&sim, 10_000, || {});
        router.send(Command::PushBatch("demo/in", 3));
        router.send(Command::Push("demo/in", &[3]));
        assert_eq!(
            step_until_refused(&sim, &engine),
            wz_capi_port::StepRefused::ReadUnderWay
        );
        assert_eq!(SessionDrive::hold_transmit(&*engine, false, 0), Ok(()));
        sim.steps_until(&engine, 0, "every sample", || {
            heard.lock().unwrap().len() >= 4
        });
        sim.rest(&engine);
        assert_eq!(*heard.lock().unwrap(), [0, 1, 2, 3]);
    });
}

/// The peer's Close read behind the sample whose callback keeps the hold stays with the link: the
/// step ends before it, and a step after the let go takes it and ends the session. Turned red by a
/// step that reads on past the call, whose answer to the Close waits on its own thread's hold.
#[cfg(all(wz_transmit_hold, feature = "push"))]
#[test]
fn a_close_read_behind_the_sample_that_keeps_the_hold_waits_for_the_let_go() {
    use super::Command;

    super::sim::each_seed(|seed| {
        let sim = super::sim::Sim::new(seed);
        let (router, engine, heard) = keeping_at_its_first_sample(&sim, 10_000, || {});
        router.send(Command::Push("demo/in", b"v"));
        router.send(Command::Close);
        sim.turn();
        assert_eq!(
            step_until_refused(&sim, &engine),
            wz_capi_port::StepRefused::ReadUnderWay
        );
        assert_eq!(*heard.lock().unwrap(), b"v");
        assert_eq!(engine.faces_up(), 1, "the Close is not taken yet");
        assert_eq!(SessionDrive::hold_transmit(&*engine, false, 0), Ok(()));
        // The one link of a session that dials no other ends it.
        assert_eq!(
            step_until_refused(&sim, &engine),
            wz_capi_port::StepRefused::Closed
        );
        assert_eq!(engine.faces_up(), 0);
    });
}

/// The peer's Close read behind the declaration whose matching listener keeps the hold stays with
/// the link too: the listener is told as its declaration ends, before the step asks whether it reads
/// on. The CONTROL is the listener told nothing before the peer declares. Turned red by a
/// status left untold until the hold of the declarations is let go of, which for a Close is as its
/// answer is written.
#[cfg(all(wz_transmit_hold, feature = "push", feature = "key-matching-listener"))]
#[test]
fn a_close_read_behind_the_declaration_whose_listener_keeps_the_hold_waits_for_the_let_go() {
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{FilterPlane, MatchingSink};

    use super::sim::STAND_IN_AT;
    use super::Command;

    super::sim::each_seed(|seed| {
        let sim = super::sim::Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        let told: Arc<Mutex<Vec<bool>>> = Arc::default();
        let (session, into) = (crate::EngineHold::downgrade(&engine), told.clone());
        engine
            .declare_matching_listener(
                FilterPlane::Subscribers,
                "demo/in",
                MatchingSink::shared(move |matching: bool| {
                    into.lock().unwrap().push(matching);
                    if let (true, Some(engine)) = (matching, session.upgrade()) {
                        assert_eq!(SessionDrive::hold_transmit(&*engine, true, 0), Ok(()));
                    }
                }),
                false,
            )
            .expect("a row is free");
        sim.rest(&engine);
        assert!(told.lock().unwrap().is_empty(), "CONTROL: no peer matches");
        router.send(Command::DeclareSubscriber(1, "demo/in"));
        router.send(Command::Close);
        sim.turn();
        assert_eq!(
            step_until_refused(&sim, &engine),
            wz_capi_port::StepRefused::ReadUnderWay
        );
        assert_eq!(*told.lock().unwrap(), [true]);
        assert_eq!(engine.faces_up(), 1, "the Close is not taken yet");
        assert_eq!(SessionDrive::hold_transmit(&*engine, false, 0), Ok(()));
        // The one link of a session that dials no other ends it.
        assert_eq!(
            step_until_refused(&sim, &engine),
            wz_capi_port::StepRefused::Closed
        );
        assert_eq!(engine.faces_up(), 0);
    });
}

/// A pass whose first face hands the sample that keeps the hold turns no face after it: the Close
/// of the second face's peer, there to be read in the same pass, is taken once the hold is let go
/// of. Turned red by a pass that goes on past the call, whose turn of the second face waits on the
/// hold its own thread keeps.
#[cfg(all(wz_transmit_hold, feature = "push", feature = "listen"))]
#[test]
fn a_pass_whose_callback_keeps_the_hold_turns_no_face_after_it() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{ListenerAsk, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    use super::sim::STAND_IN_AT;
    use super::Command;

    super::sim::each_seed(|seed| {
        let sim = super::sim::Sim::new(seed);
        let mut second = STAND_IN_AT;
        second.set_port(STAND_IN_AT.port() + 1);
        let first = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
        let other = sim.tcp_stand_in(second, super::ROUTER_ZID + 1, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xd5),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        engine
            .attach_face(&format!("tcp/{second}"))
            .expect("a free face is dialled");
        sim.steps_until(&engine, 0, "both faces to be up", || engine.faces_up() == 2);
        let kept = Arc::new(AtomicBool::new(false));
        let (session, keeps) = (crate::EngineHold::downgrade(&engine), kept.clone());
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let engine = session.upgrade().expect("the session of its callback");
                        assert_eq!(SessionDrive::hold_transmit(&*engine, true, 0), Ok(()));
                        keeps.store(true, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.rest(&engine);
        first.send(Command::Push("demo/in", b"v"));
        other.send(Command::Close);
        sim.turn();
        assert_eq!(
            step_until_refused(&sim, &engine),
            wz_capi_port::StepRefused::ReadUnderWay
        );
        assert!(kept.load(Ordering::SeqCst), "the callback ran");
        assert_eq!(engine.faces_up(), 2, "the second face is not turned");
        assert_eq!(SessionDrive::hold_transmit(&*engine, false, 0), Ok(()));
        sim.steps_until(&engine, 0, "the second face to end", || {
            engine.faces_up() == 1
        });
    });
}

/// A watcher told a link that came back keeps the hold: what the link's arrival owes the peer, the
/// session's declarations again, is written by the steps after the let go and none of it under the
/// hold. Turned red by a look that writes past the call (`Session::look`), which waits on its own
/// thread's hold, or one that leaves nothing to the row's next look (`LookLeft`).
#[cfg(all(wz_transmit_hold, feature = "push", feature = "connectivity"))]
#[test]
fn a_watcher_that_keeps_the_hold_at_a_links_arrival_leaves_its_declarations_to_be_written() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{ListenerAsk, SessionApi, SubscriberSink, WireKey};
    use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    use super::Command;

    super::sim::each_seed(|seed| {
        let sim = super::sim::Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| crate::CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("the session declares the subscriber");
        sim.steps_until(&engine, 0, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > 0
        });
        sim.rest(&engine);
        let kept = Arc::new(AtomicBool::new(false));
        let (session, keeps) = (crate::EngineHold::downgrade(&engine), kept.clone());
        SessionApi::watch_faces(
            &*engine,
            FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                if matches!(kind, FaceEventKind::Up) && !keeps.swap(true, Ordering::SeqCst) {
                    let engine = session.upgrade().expect("the session of its watcher");
                    assert_eq!(SessionDrive::hold_transmit(&*engine, true, 0), Ok(()));
                }
            })),
        )
        .expect("an open session watches its faces");
        assert!(!kept.load(Ordering::SeqCst), "CONTROL: told of no arrival");
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || engine.faces_up() == 0);
        let router = sim.stand_in(CatchAll::None);
        let refused = (0..1_000)
            .find_map(|_| {
                sim.advance_ms(10);
                sim.turn();
                SessionDrive::step_once(&*engine, 0).err()
            })
            .expect("a step told the arrival");
        assert_eq!(refused, wz_capi_port::StepRefused::ReadUnderWay);
        assert!(kept.load(Ordering::SeqCst), "the watcher was told");
        sim.turn();
        assert_eq!(router.seen(|s| s.declares), 0, "none under the hold");
        assert_eq!(SessionDrive::hold_transmit(&*engine, false, 0), Ok(()));
        sim.steps_until(&engine, 0, "the subscriber declared again", || {
            router.seen(|s| s.declares) > 0
        });
        assert_eq!(engine.faces_up(), 1, "the link stays up");
    });
}

/// A periodic job that keeps the hold is the last its step runs: another due in the same step runs
/// in a step after the let go, once. Turned red by a step that runs the next job under the hold
/// (`Session::run_due_tickers`).
#[cfg(all(wz_transmit_hold, feature = "ticker"))]
#[test]
fn a_job_that_keeps_the_hold_leaves_the_next_to_the_steps_after_the_let_go() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::Tick;

    const PERIOD_MS: u64 = 60;
    let sim = super::sim::Sim::new(0x5eed_71c5);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let runs = Arc::new(AtomicUsize::new(0));
    for _ in 0..2 {
        let (session, runs) = (crate::EngineHold::downgrade(&engine), runs.clone());
        engine
            .start_ticker(
                PERIOD_MS,
                Tick::shared(move || {
                    runs.fetch_add(1, Ordering::SeqCst);
                    let engine = session.upgrade().expect("the session of its job");
                    assert_eq!(SessionDrive::hold_transmit(&*engine, true, 0), Ok(()));
                    false
                }),
            )
            .expect("the engine runs periodic jobs");
    }
    sim.advance_ms(PERIOD_MS + 1);
    for ran in 1..=2 {
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(wz_capi_port::StepRefused::ReadUnderWay)
        );
        assert_eq!(runs.load(Ordering::SeqCst), ran, "one job a step");
        assert_eq!(SessionDrive::hold_transmit(&*engine, false, 0), Ok(()));
    }
    assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
    assert_eq!(runs.load(Ordering::SeqCst), 2, "each job ran once");
}

/// A callback the read task runs keeps the hold: the task reads nothing more, and the session's
/// close ends it, whose thread lets go of its hold as it goes, so the close writes its last on the
/// link. Turned red by a task that ends with its hold kept (`ReaderBody::run`): the close then
/// waits for a hold nothing lets go of.
#[cfg(all(wz_transmit_hold, feature = "push"))]
#[test]
fn a_read_task_that_keeps_the_hold_lets_go_of_it_as_it_ends() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{ListenerAsk, SubscriberSink, WireKey};
    use wz_host_test_support::stall;
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    use super::Command;

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let heard = Arc::new(AtomicUsize::new(0));
    let (session, count) = (crate::EngineHold::downgrade(&engine), heard.clone());
    engine
        .declare_entity_on_wire(
            "demo/in",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    let engine = session.upgrade().expect("the session of its callback");
                    assert_eq!(SessionDrive::hold_transmit(&*engine, true, 1_000), Ok(()));
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    stall::until("the router to see the subscriber", || {
        SessionDrive::step_once(&*engine, 0).expect("the session steps");
        router.seen(|s| s.declares) > 0
    });
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    router.send(Command::Push("demo/in", b"v"));
    stall::until("the read task to keep the hold", || {
        heard.load(Ordering::SeqCst) == 1
    });
    assert_eq!(
        hold(&engine, false, 0),
        Err(TransmitHoldRefused::OtherThread),
        "the read task's thread keeps it"
    );
    SessionDrive::close(&*engine);
    assert_eq!(hold(&engine, true, 0), Err(TransmitHoldRefused::Closed));
    assert_eq!(heard.load(Ordering::SeqCst), 1);
}

/// A query whose callback keeps the hold has its Final once, from a step after the let go, and the
/// query read behind it is handed and answered as well. Turned red by a Final written as the call
/// returns, which waits on its own thread's hold, or one lost with the step that ended.
#[cfg(all(wz_transmit_hold, feature = "queryable"))]
#[test]
fn a_query_whose_callback_keeps_the_hold_is_ended_after_the_let_go() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::Command;

    super::sim::each_seed(|seed| {
        let sim = super::sim::Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let asked = Arc::new(AtomicUsize::new(0));
        let declares_before = router.seen(|s| s.declares);
        let count = asked.clone();
        super::queryable::declare(&engine, "demo/kept/**", move |engine, _query, _row| {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                assert_eq!(SessionDrive::hold_transmit(&**engine, true, 0), Ok(()));
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) > declares_before
        });
        router.send(Command::QueryBatch(5, 2, "demo/kept/a"));
        assert_eq!(
            step_until_refused(&sim, &engine),
            wz_capi_port::StepRefused::ReadUnderWay
        );
        sim.turn();
        assert_eq!(
            router.seen(|s| s.answers.len()),
            0,
            "no Final leaves under the hold"
        );
        assert_eq!(SessionDrive::hold_transmit(&*engine, false, 0), Ok(()));
        sim.steps_until(&engine, 0, "both queries' finals", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.answer_ids.clone()), [5, 6]);
        assert_eq!(asked.load(Ordering::SeqCst), 2, "each query is asked once");
    });
}

/// A take that finds a link's place held by another send is refused as busy, at once with no wait
/// and after the wait it was given, and holds nothing: the take after the send let go is the
/// thread's to make. CONTROL: the take that waits sleeps out its milliseconds. The place is held
/// by the test's own thread, as a send holds it, and the take is made on another inside that
/// hold. Compiled where the holder of the dial role's place is (a debug build on `std`'s locks
/// with the dial role's face alone). Turned red by a take that waits for the place
/// (`TransmitKept::try_keep`), or a refused take that leaves its claim or a place held.
#[cfg(all(
    wz_transmit_hold,
    feature = "std",
    debug_assertions,
    not(feature = "host-sys"),
    wz_dial_alone
))]
#[test]
fn a_take_that_finds_a_link_held_by_a_send_is_busy_and_holds_nothing() {
    use std::time::{Duration, Instant};

    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    let engine: &Engine = &engine;
    let tried = engine
        .holding_the_dial_send_place(|| {
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        let at_once = hold(engine, true, 0);
                        let started = Instant::now();
                        let waited = hold(engine, true, 5);
                        (at_once, waited, started.elapsed())
                    })
                    .join()
                    .expect("the other thread tried")
            })
        })
        .expect("the dial role's place holds the link");
    let (at_once, waited, took) = tried;
    assert_eq!(at_once, Err(TransmitHoldRefused::Busy));
    assert_eq!(waited, Err(TransmitHoldRefused::Busy));
    assert!(
        took >= Duration::from_millis(5),
        "CONTROL: the take slept out its wait, {took:?}"
    );
    assert_eq!(
        hold(engine, true, 0),
        Ok(()),
        "the refused takes held nothing"
    );
    assert_eq!(hold(engine, false, 0), Ok(()));
}

/// A build that keeps no hold across the program's calls refuses a take and a let go as
/// unsupported, and as closed once the session is. Turned red by a drive that answers the door in
/// a build whose sends keep no place of their own to hold.
#[cfg(not(wz_transmit_hold))]
#[test]
fn a_build_without_the_hold_refuses_it() {
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    let engine: &Engine = &engine;
    assert_eq!(hold(engine, true, 0), Err(TransmitHoldRefused::Unsupported));
    assert_eq!(
        hold(engine, false, 0),
        Err(TransmitHoldRefused::Unsupported)
    );
    SessionDrive::close(engine);
    assert_eq!(hold(engine, true, 0), Err(TransmitHoldRefused::Closed));
}
