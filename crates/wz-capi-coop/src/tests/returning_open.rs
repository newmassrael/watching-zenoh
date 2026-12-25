// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose open returned before its links (`link-activation` `at-first-run`): its first
//! step begins them and the steps after it complete them, each waiting no longer than its caller
//! said; no other call opens one; the time the config gives the connection counts from the first
//! step; and links that do not come up end the session, why kept for the program.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list.

use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, StepRefused, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, Sim, SimEngine, STAND_IN_AT};
use super::CatchAll;
#[cfg(any(feature = "session-state", feature = "threads"))]
use crate::OpenError;
use crate::{CoopConfig, EngineHold, OpenPersistence, OpenRetry, OpenUntil};

/// The session `config` makes, its open returned before its links.
fn returned(sim: &Sim, config: super::Stated) -> EngineHold<SimEngine> {
    let engine = sim.assembled(config);
    engine.hold_links_to_first_step();
    engine
}

/// Declare a subscriber on `key` of `engine`.
fn subscribe(engine: &SimEngine, key: &str) {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("a row is free");
}

/// A session never stepped sends nothing, whatever time passes and whatever the program declares;
/// its first step, bounded at nothing, sends the dial's first message and returns before any
/// answer; the steps after it bring the link up, and its first replay carries what was declared
/// before it. Turned red by an open or a declaration that begins the links, or by a first step that
/// waits for the handshake.
#[test]
fn the_first_step_begins_the_links_and_no_other_call_does() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = returned(&sim, sim.config());
        subscribe(&engine, "demo/a");
        sim.advance_ms(600_000);
        for _ in 0..8 {
            sim.turn();
        }
        assert_eq!(
            sim.addressed_to(STAND_IN_AT),
            0,
            "seed {seed:#x}: a session never stepped sent something"
        );

        let from_us = sim.clock().now_us();
        SessionDrive::step_once(&*engine, 0).expect("the first step");
        assert!(
            sim.addressed_to(STAND_IN_AT) > 0,
            "seed {seed:#x}: the first step dialled nothing"
        );
        assert_eq!(
            sim.clock().now_us(),
            from_us,
            "seed {seed:#x}: the first step waited"
        );
        assert!(
            engine.peer_identities().is_empty(),
            "seed {seed:#x}: the first step returned with the handshake done"
        );
        sim.steps_until(&engine, 0, "the declaration to be carried", || {
            router.seen(|s| s.subscribers.len()) == 1
        });
        assert_eq!(engine.peer_identities().len(), 1, "seed {seed:#x}");
        SessionDrive::close(&*engine);
    });
}

/// A program that reads its session and makes no step of its own completes the opening by its
/// reads, as `zp_read` drives a session of a single-threaded build. Turned red by a read that
/// answers for want of a link before it opens one (`Session::read_took`).
#[test]
fn a_programs_reads_complete_the_opening() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = returned(&sim, sim.config());
        engine.driven_by_program();
        subscribe(&engine, "demo/a");
        assert!(
            SessionDrive::read(&*engine, true).is_ok(),
            "seed {seed:#x}: the read that begins the links"
        );
        sim.reads_until(&engine, "the declaration to be carried", || {
            router.seen(|s| s.subscribers.len()) == 1
        });
        SessionDrive::close(&*engine);
    });
}

/// The steps that open a session, the first and those that complete the handshake and the first
/// replay, take nothing of the heap but what a link takes whenever it comes up
/// (`listener_heap::link_blocks`: none, but in a build whose links' batches are its pipeline's).
/// Turned red by an opening that makes its memory at the step rather than at the open. The CONTROL
/// is the link those steps brought up.
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn the_steps_that_open_a_session_allocate_nothing_of_their_own() {
    use super::listener_heap::{link_blocks, FACES_LIE_IN_THE_OPENS_MEMORY};
    use super::redial_heap::counted;
    if !FACES_LIE_IN_THE_OPENS_MEMORY {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.assembled_ip(sim.config());
        engine.hold_links_to_first_step();
        let mut taken = counted(|| {
            let _ = SessionDrive::step_once(&*engine, 0);
        });
        for _ in 0..200 {
            sim.turn();
            taken += counted(|| {
                let _ = SessionDrive::step_once(&*engine, 0);
            });
        }
        assert_eq!(
            engine.peer_identities().len(),
            1,
            "CONTROL: seed {seed:#x}: the steps brought the link up"
        );
        assert_eq!(
            taken,
            link_blocks(false),
            "seed {seed:#x}: the opening's steps allocated"
        );
        SessionDrive::close(&*engine);
    });
}

/// A client of nobody that is given `within_ms` to connect.
fn unanswered(sim: &Sim, within_ms: u64) -> super::Stated {
    sim.config().with(|config| CoopConfig {
        open_timeout_ms: 100,
        persistence: OpenPersistence {
            connect: OpenRetry::For { ms: within_ms },
            ..config.persistence
        },
        ..config
    })
}

/// The time the config gives the connection counts from the first step, however long the program
/// waited before it, and is the time an open that waits is given: the CONTROL is that open, which
/// counts from its call, its call and its first step being one. Either fails as unreachable. Turned
/// red by a retry whose time counts from the open that returned, which the first step would find
/// over.
#[cfg(any(feature = "session-state", feature = "threads"))]
#[test]
fn the_time_of_the_connection_counts_from_the_first_step() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.spend_idle_waits();
        let engine = sim.assembled(unanswered(&sim, 1_000));
        let from_us = sim.clock().now_us();
        let waited = engine.open_links_until(OpenUntil::LinkUp);
        let given_us = sim.clock().now_us() - from_us;
        assert!(
            matches!(waited, Err(OpenError::Unreachable(_))) && given_us >= 1_000_000,
            "CONTROL: seed {seed:#x}: {waited:?} after {given_us} us"
        );

        let sim = Sim::new(seed);
        sim.spend_idle_waits();
        let engine = returned(&sim, unanswered(&sim, 1_000));
        sim.advance_ms(600_000);
        let from_us = sim.clock().now_us();
        sim.reads_until(&engine, "the session to be given up", || {
            SessionDrive::is_closed(&*engine)
        });
        assert_eq!(
            sim.clock().now_us() - from_us,
            given_us,
            "seed {seed:#x}: another time than the open that waits is given"
        );
        assert_eq!(
            engine.opening_failed(),
            waited.err(),
            "seed {seed:#x}: another refusal than the open that waits answers"
        );
    });
}

/// Links that do not come up end the session: the step that finds it answers closed, as every one
/// after it does, what the open would have answered is kept, and the close of the ended session
/// keeps it no more than the program's reading of it. The CONTROLs are a session still opening and
/// one whose links came up, neither failed. Turned red by a failure of the steps' opening kept
/// nowhere, or by one told of a session that did open.
#[cfg(any(feature = "session-state", feature = "threads"))]
#[test]
fn links_that_do_not_come_up_end_the_session_and_say_why() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = returned(&sim, unanswered(&sim, 200));
        assert_eq!(
            engine.opening_failed(),
            None,
            "CONTROL: seed {seed:#x}: not stepped yet"
        );
        SessionDrive::step_once(&*engine, 0).expect("the first step");
        assert_eq!(
            engine.opening_failed(),
            None,
            "CONTROL: seed {seed:#x}: still opening"
        );
        let mut answered = Ok(());
        for _ in 0..1_000 {
            sim.advance_ms(10);
            answered = SessionDrive::step_once(&*engine, 0);
            if answered.is_err() {
                break;
            }
        }
        assert_eq!(answered, Err(StepRefused::Closed), "seed {seed:#x}");
        assert!(SessionDrive::is_closed(&*engine), "seed {seed:#x}");
        assert!(
            matches!(engine.opening_failed(), Some(OpenError::Unreachable(_))),
            "seed {seed:#x}: {:?}",
            engine.opening_failed()
        );
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "seed {seed:#x}: and every step after"
        );
        SessionDrive::close(&*engine);

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = returned(&sim, sim.config());
        sim.steps_until(&engine, 0, "the link", || {
            !engine.peer_identities().is_empty()
        });
        router.send(super::Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link's end to end the session", || {
            SessionDrive::is_closed(&*engine)
        });
        assert_eq!(
            engine.opening_failed(),
            None,
            "CONTROL: seed {seed:#x}: ended after its links came up"
        );
        SessionDrive::close(&*engine);
    });
}

/// A session told to fail on an endpoint it does not reach is ended by its steps with an open's
/// partial connectivity where one dialled besides the dial role's answers nobody, its first link
/// up; the CONTROL is not told so and stays open. Turned red by an opening the steps call done once
/// the dial role's link is up (`Session::settle_opening`).
#[cfg(all(
    feature = "listen",
    any(feature = "session-state", feature = "threads")
))]
#[test]
fn a_required_endpoint_the_steps_do_not_reach_is_partial_connectivity() {
    each_seed(|seed| {
        for required in [false, true] {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let config = sim
                .config()
                .with(|config| CoopConfig {
                    dial_set: crate::DialSet::Every,
                    whatami: wz_session_core::WhatAmI::Peer,
                    open_timeout_ms: 300,
                    persistence: OpenPersistence {
                        connect: OpenRetry::Once,
                        connect_required: required,
                        ..config.persistence
                    },
                    ..config
                })
                .dial(vec![
                    format!("udp/{STAND_IN_AT}"),
                    "udp/10.0.0.77:7447".to_owned(),
                ]);
            let engine = returned(&sim, config);
            for _ in 0..200 {
                if SessionDrive::step_once(&*engine, 0).is_err() {
                    break;
                }
                sim.turn();
                sim.advance_ms(10);
            }
            assert_eq!(
                (SessionDrive::is_closed(&*engine), engine.opening_failed()),
                (required, required.then_some(OpenError::PartialConnectivity)),
                "seed {seed:#x}: required: {required}"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// A close before the first step ends a session that has no link: nothing is ever sent, and a step
/// after it answers closed. A close with the handshake under way lets the dial go and sends no
/// Close, as no link of it came up. Neither is a failed opening. The CONTROL is the close of the
/// session once open, whose router reads its Close. Turned red by a first step that opens links on
/// a closed session, or by a close that sends on a link still in its handshake.
#[cfg(all(feature = "push", any(feature = "session-state", feature = "threads")))]
#[test]
fn a_close_before_the_links_are_up_sends_no_close() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = returned(&sim, sim.config());
        SessionDrive::close(&*engine);
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "seed {seed:#x}"
        );
        assert_eq!(sim.addressed_to(STAND_IN_AT), 0, "seed {seed:#x}");
        assert_eq!(engine.opening_failed(), None, "seed {seed:#x}");

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = returned(&sim, sim.config());
        SessionDrive::step_once(&*engine, 0).expect("the first step");
        let sent = sim.addressed_to(STAND_IN_AT);
        SessionDrive::close(&*engine);
        assert_eq!(
            sim.addressed_to(STAND_IN_AT),
            sent,
            "seed {seed:#x}: a close with no link up sent something"
        );
        sim.turns_to_rest();
        assert!(!router.read_a_close(), "seed {seed:#x}");
        assert_eq!(engine.opening_failed(), None, "seed {seed:#x}");

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = returned(&sim, sim.config());
        sim.steps_until(&engine, 0, "the link", || {
            !engine.peer_identities().is_empty()
        });
        SessionDrive::close(&*engine);
        sim.turns_until("the router to read the Close", || router.read_a_close());
    });
}

/// A put before the session is open sends nothing and keeps nothing, answered as its policy says of
/// a session with no link (`send-without-link`): refused as its link lost or taken as sent to
/// nobody; on the session a failed opening ended it is refused either way. The CONTROL is the put
/// once the link is up, which reaches the router alone. Turned red by a put that begins the links,
/// or by one kept for a link that comes up later.
#[cfg(feature = "push")]
#[test]
fn a_put_before_the_links_are_up_is_answered_as_with_no_link() {
    use wz_capi_port::FanoutError;
    use wz_session_core::policy::SendWithoutLink;
    use wz_session_core::publish_options::PublishOptions;
    let put = |engine: &SimEngine| {
        engine.publish_on_wire_all(
            "demo/a",
            &WireKey::literal(),
            b"v",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
    };
    for (without_link, answered) in [
        (SendWithoutLink::Refuse, Err(FanoutError::LinkLost)),
        (SendWithoutLink::Accept, Ok(0)),
    ] {
        each_seed(|seed| {
            let under = |sim: &Sim, config: super::Stated| {
                let mut policy = crate::engine::resolve_policy(&config);
                policy
                    .select_send_without_link(without_link)
                    .expect("the test build's domain holds every value");
                let engine = sim.assembled_under(config, policy);
                engine.hold_links_to_first_step();
                engine
            };
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = under(&sim, sim.config());
            assert_eq!(put(&engine), answered, "seed {seed:#x}: not stepped yet");
            assert_eq!(sim.addressed_to(STAND_IN_AT), 0, "seed {seed:#x}");
            SessionDrive::step_once(&*engine, 0).expect("the first step");
            assert_eq!(put(&engine), answered, "seed {seed:#x}: still opening");
            sim.steps_until(&engine, 0, "the link", || {
                !engine.peer_identities().is_empty()
            });
            sim.rest(&engine);
            assert!(put(&engine).is_ok(), "CONTROL: seed {seed:#x}");
            sim.rest(&engine);
            assert_eq!(
                router.seen(|s| s.pushes),
                1,
                "seed {seed:#x}: the put made on the link alone"
            );
            SessionDrive::close(&*engine);

            let sim = Sim::new(seed);
            let engine = under(&sim, unanswered(&sim, 200));
            while SessionDrive::step_once(&*engine, 0).is_ok() {
                sim.advance_ms(10);
            }
            assert!(
                put(&engine).is_err(),
                "seed {seed:#x}: a put on the session its opening ended"
            );
            SessionDrive::close(&*engine);
        });
    }
}

/// A get before the session is open asks nobody and is over within its call, its callback let go;
/// on the session a failed opening ended it is refused as closed. The CONTROL is the get once the
/// link is up, asked of the router. Whoever drives the session. Turned red by a get kept for a link that comes up later, or one
/// that begins the links.
#[cfg(feature = "query")]
#[test]
fn a_get_before_the_links_are_up_asks_nobody() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{Refusal, ReplyCallback};
    use wz_session_core::reply_sink::ReplyRef;
    struct Dropped(Arc<AtomicUsize>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let holds = |seed: u64, driven: bool| {
        let returned = |sim: &Sim, config| {
            let engine = returned(sim, config);
            if driven {
                engine.driven_by_program();
            }
            engine
        };
        let drops = Arc::new(AtomicUsize::new(0));
        let get = |engine: &SimEngine| {
            let dropped = Dropped(Arc::clone(&drops));
            let opts = super::get::remote_get();
            let order = wz_capi_port::GetOrder {
                keyexpr: "demo/g/a",
                wire: &WireKey::literal(),
                of: wz_capi_port::GetOf::Query(opts.ask()),
                links: wz_session_core::link_restriction::LinkRestriction::Any,
                filter: None,
            };
            let callback = ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                let _ = &dropped;
            });
            engine.issue_get(&order, None, callback)
        };
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = returned(&sim, sim.config());
        assert_eq!(get(&engine), Ok(0), "seed {seed:#x}: not stepped yet");
        assert_eq!(drops.load(Ordering::SeqCst), 1, "seed {seed:#x}");
        assert_eq!(sim.addressed_to(STAND_IN_AT), 0, "seed {seed:#x}");
        SessionDrive::step_once(&*engine, 0).expect("the first step");
        assert_eq!(get(&engine), Ok(0), "seed {seed:#x}: still opening");
        assert_eq!(drops.load(Ordering::SeqCst), 2, "seed {seed:#x}");
        sim.steps_until(&engine, 0, "the link", || {
            !engine.peer_identities().is_empty()
        });
        assert_eq!(get(&engine), Ok(1), "CONTROL: seed {seed:#x}");
        SessionDrive::close(&*engine);

        let sim = Sim::new(seed);
        let engine = returned(&sim, unanswered(&sim, 200));
        while SessionDrive::step_once(&*engine, 0).is_ok() {
            sim.advance_ms(10);
        }
        assert_eq!(
            get(&engine),
            Err(Refusal::Closed),
            "seed {seed:#x}: a get on the session its opening ended"
        );
        SessionDrive::close(&*engine);
    };
    each_seed(move |seed| {
        for driven in [false, true] {
            holds(seed, driven);
        }
    });
}
