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
