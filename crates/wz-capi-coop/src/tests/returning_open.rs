// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose open returned before its links (`link-activation` `at-first-run`): its first
//! step begins them and the steps after it complete them, each waiting no longer than its caller
//! said; no other call opens one; the time the config gives the connection counts from the first
//! step; endpoints tried once that do not come up end the session, why kept for the program; and
//! endpoints dialled again are given the time the config states, past which a session that needs its
//! link ends and one that does not dials on.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list.

use wz_capi_port::StepRefused;
use wz_capi_port::{ListenerAsk, PeerLists, SessionApi, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, Sim, SimEngine, STAND_IN_AT};
use super::CatchAll;
use crate::{CoopConfig, OpenPersistence, OpenRetry};
use crate::{CoopLinks, EngineHold, Session};
use crate::{OpenError, OpenUntil};

/// The session `config` makes, its open returned before its links.
fn returned(sim: &Sim, config: super::Stated) -> EngineHold<SimEngine> {
    let engine = sim.assembled(config);
    engine.hold_links_to_first_step();
    engine
}

/// Declare a subscriber on `key` of `engine`.
fn subscribe<L: CoopLinks + 'static>(engine: &Session<L, super::sim::SetClock>, key: &str) {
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

/// The keys the replay tests declare subscribers on: `count` of them, each `padding` bytes past its
/// number.
fn keys(count: usize, padding: usize) -> Vec<String> {
    let tail = "k".repeat(padding);
    (0..count).map(|n| format!("demo/{n}/{tail}")).collect()
}

/// What a router was told of a session's declarations: the kind of each, the key expressions' and
/// the subscribers' ids and how each subscriber named its key, all in the order they arrived.
type Told = (
    Vec<&'static str>,
    Vec<u64>,
    Vec<u64>,
    Vec<(u16, Option<String>)>,
);

/// What `router` was told ([`Told`]).
fn told(router: &super::sim::StandIn) -> Told {
    router.seen(|s| {
        (
            s.declared_kinds.clone(),
            s.keyexprs.clone(),
            s.subscribers.clone(),
            s.subscriber_names.clone(),
        )
    })
}

/// Declare a key expression and a subscriber on each of `keys` of `engine`.
fn declare_all(engine: &SimEngine, keys: &[String]) -> wz_capi_port::KeyHold {
    let hold = SessionApi::acquire_keyexpr(engine, "demo/named").expect("a row is free");
    for key in keys {
        subscribe(engine, key);
    }
    hold
}

/// A session that declares before its links are up tells its router the declarations one that
/// declares after them tells it, each once: what the open that waits and the open that returns
/// first differ in is when they leave. The CONTROL is that the router was told every one of them.
/// Turned red by a replay that leaves a declaration out, tells one twice or tells it another way.
#[test]
fn both_opens_tell_the_router_the_same_declarations() {
    each_seed(|seed| {
        let keys = keys(4, 4);
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let _hold = declare_all(&engine, &keys);
        sim.steps_until(&engine, 0, "the declarations", || {
            router.seen(|s| s.subscribers.len()) == keys.len()
        });
        sim.rest(&engine);
        let waited = told(&router);
        assert_eq!(
            (waited.1.len(), waited.2.len()),
            (1, keys.len()),
            "CONTROL: seed {seed:#x}: {waited:?}"
        );
        SessionDrive::close(&*engine);

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = returned(&sim, sim.config());
        let _hold = declare_all(&engine, &keys);
        sim.steps_until(&engine, 0, "the declarations", || {
            router.seen(|s| s.subscribers.len()) == keys.len()
        });
        sim.rest(&engine);
        assert_eq!(told(&router), waited, "seed {seed:#x}");
        SessionDrive::close(&*engine);
    });
}

/// How many datagrams the open that returned sent its router by the time `keys` were told and the
/// session was at rest, and what the router was told.
#[cfg(not(wz_told_at_once))]
fn replayed(seed: u64, keys: &[String]) -> (usize, Told) {
    let sim = Sim::new(seed);
    let router = sim.stand_in(CatchAll::None);
    let engine = returned(&sim, sim.config());
    let _hold = (!keys.is_empty()).then(|| declare_all(&engine, keys));
    sim.steps_until(&engine, 0, "the link and its declarations", || {
        !engine.peer_identities().is_empty() && router.seen(|s| s.subscribers.len()) == keys.len()
    });
    sim.rest(&engine);
    let sent = sim.addressed_to(STAND_IN_AT);
    let told = told(&router);
    SessionDrive::close(&*engine);
    (sent, told)
}

/// The declarations made before the link is up leave in one frame once it is. Those one batch does
/// not hold leave in as many as hold them, in the order they were made. The CONTROL is the session
/// that declared nothing, whose datagrams are the handshake's. Turned red by a replay that sends a
/// frame a declaration, or by one that loses or reorders what passes the end of a batch.
#[cfg(not(wz_told_at_once))]
#[test]
fn the_declarations_of_an_open_that_returned_leave_together() {
    each_seed(|seed| {
        let (handshake, nothing) = replayed(seed, &[]);
        assert!(nothing.0.is_empty(), "CONTROL: seed {seed:#x}: {nothing:?}");

        let (sent, told) = replayed(seed, &keys(4, 4));
        assert_eq!(told.2.len(), 4, "seed {seed:#x}");
        assert_eq!(sent - handshake, 1, "seed {seed:#x}: one frame");

        // The router's batch is 1,024 bytes.
        let long = keys(8, 200);
        let (sent, told) = replayed(seed, &long);
        let named: Vec<_> = told.3.into_iter().filter_map(|(_, rest)| rest).collect();
        assert_eq!(named, long, "seed {seed:#x}: every one, in its order");
        assert_eq!(sent - handshake, 2, "seed {seed:#x}: two batches of keys");
    });
}

/// The frame of a replay its datagram link lost is no declaration told, and no end of the link: the
/// link stands, and its peer is told them all on it once the socket takes a datagram again, each
/// once. The one frame is lost as the stack refuses it, whatever its code, once the
/// router opened the link and before the session read that it did, so the declarations were each
/// answered as taken before it left. A frame refused for want of room is lost only in a build whose
/// links keep none (`SESSION_KEEPS_REFUSED`): another keeps it, and the link's next step sends it.
/// The CONTROLs are the link not up when the refusal is set, the refusal met by the replay, and the
/// router told nothing by a frame that was lost. Turned red by a replay that counts
/// what a lost frame held as told (`Reach::scatter`), or by one that reads the loss as its link's
/// refusal (`lost_alone`).
#[cfg(all(
    feature = "query",
    feature = "declaration-refusal-excludes",
    not(wz_told_at_once)
))]
#[test]
fn a_replay_whose_datagram_is_lost_is_told_again_on_its_link() {
    use super::sim::SESSION_HOST;
    use wz_session_core::link::SESSION_KEEPS_REFUSED;
    /// ENOBUFS, as Linux numbers it: the one of the refusals that is a want of room.
    const NO_ROOM: i32 = 105;
    /// It, EMSGSIZE and EPERM.
    const REFUSALS: [i32; 3] = [NO_ROOM, 90, 1];
    for errno in REFUSALS {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.assembled_ip(sim.config());
            engine.hold_links_to_first_step();
            for key in keys(3, 4) {
                subscribe(&engine, &key);
            }
            sim.steps_with_time(&engine, 10, "the router to open the link", || {
                router.establishes_unread()
            });
            assert_eq!(
                engine.faces_up(),
                0,
                "CONTROL: seed {seed:#x}: the session has not read it"
            );
            // Past a keep-alive, one byte long, which may leave before the replay.
            sim.refuse_next_datagram_of(SESSION_HOST, 1, errno);
            sim.reads_until(&engine, "the link to come up", || engine.faces_up() == 1);
            assert!(
                !sim.owes_a_refusal(SESSION_HOST),
                "CONTROL: seed {seed:#x}: the replay met the refusal"
            );
            // The router reads only as it is asked what it was told.
            let told_of = || {
                let _ = router.establishes_unread();
                told(&router).2.len()
            };
            if !(SESSION_KEEPS_REFUSED && errno == NO_ROOM) {
                assert_eq!(told_of(), 0, "CONTROL: seed {seed:#x}: the replay was lost");
            }
            sim.steps_with_time(&engine, 1, "the router to be told", || told_of() == 3);
            assert_eq!(
                (engine.faces_up(), engine.excluded_faces()),
                (1, 0),
                "seed {seed:#x}: errno {errno}: the link that lost the replay stands"
            );
            for _ in 0..20 {
                sim.advance_ms(1);
                let _ = SessionDrive::step_once(&*engine, 0);
            }
            assert_eq!(told_of(), 3, "seed {seed:#x}: errno {errno}: each once");
            SessionDrive::close(&*engine);
        });
    }
}

/// The steps that open a session that declared nothing, the first and those that complete the
/// handshake and the replay of nothing, take nothing of the heap but what a link takes whenever it comes up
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
        let router = sim.stand_in(CatchAll::None);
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
            router.seen(|s| s.declared_kinds.len()),
            0,
            "CONTROL: seed {seed:#x}: the router was told a declaration"
        );
        assert_eq!(
            taken,
            link_blocks(false),
            "seed {seed:#x}: the opening's steps allocated"
        );
        SessionDrive::close(&*engine);
    });
}

/// A client of nobody that tries it once, given `within_ms` to answer.
fn tried_once(sim: &Sim, within_ms: u64) -> super::Stated {
    sim.config().with(|config| CoopConfig {
        open_timeout_ms: within_ms,
        persistence: OpenPersistence {
            connect: OpenRetry::Once,
            ..config.persistence
        },
        ..config
    })
}

/// A client of nobody that is given `within_ms` to connect.
#[cfg(all(feature = "query", feature = "push", feature = "listen"))]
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

/// The time the config gives the connection's try counts from the first step, however long the program
/// waited before it, and is the time an open that waits is given: the CONTROL is that open, which
/// counts from its call, its call and its first step being one. Either fails as unreachable. Turned
/// red by a try whose time counts from the open that returned, which the first step would find
/// over. An open that leaves its dials alone to that step (`OpenUntil::PortsStand`) gives the same.
#[test]
fn the_time_of_the_connection_counts_from_the_first_step() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.spend_idle_waits();
        let engine = sim.assembled(tried_once(&sim, 100));
        let from_us = sim.clock().now_us();
        let waited = engine.open_links_until(OpenUntil::LinkUp);
        let given_us = sim.clock().now_us() - from_us;
        assert!(
            matches!(waited, Err(OpenError::Unreachable(_))) && given_us >= 100_000,
            "CONTROL: seed {seed:#x}: {waited:?} after {given_us} us"
        );

        for ports_stand in [false, true] {
            let sim = Sim::new(seed);
            sim.spend_idle_waits();
            let engine = if ports_stand {
                let engine = sim.assembled(tried_once(&sim, 100));
                assert_eq!(engine.open_links_until(OpenUntil::PortsStand), Ok(()));
                engine
            } else {
                returned(&sim, tried_once(&sim, 100))
            };
            sim.advance_ms(600_000);
            let from_us = sim.clock().now_us();
            sim.reads_until(&engine, "the session to be given up", || {
                SessionDrive::is_closed(&*engine)
            });
            assert_eq!(
                sim.clock().now_us() - from_us,
                given_us,
                "seed {seed:#x}: another time than the open that waits is given ({ports_stand})"
            );
            assert_eq!(
                engine.opening_failed().as_ref(),
                waited.as_ref().err(),
                "seed {seed:#x}: another refusal than the open that waits answers ({ports_stand})"
            );
        }
    });
}

/// Links tried once that do not come up end the session: the step that finds it answers closed, as every one
/// after it does, what the open would have answered is kept, and the close of the ended session
/// keeps it no more than the program's reading of it. The CONTROLs are a session still opening and
/// one whose links came up, neither failed. Turned red by a failure of the steps' opening kept
/// nowhere, or by one told of a session that did open.
#[test]
fn links_that_do_not_come_up_end_the_session_and_say_why() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = returned(&sim, tried_once(&sim, 200));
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

/// The endpoints of an open that waits for no link are dialled on past the connect timeout it states
/// where its session goes on without them, a peer not told to fail on them: the second, which answers, though the first was silent all of that time
/// and longer, and each again where nobody answered in many times it, so a node that comes later is
/// linked. An open left to the first step, one that stands its ports, and one that returns with its
/// dial begun. The CONTROL is the open that waits for its links, which fails with nobody there once
/// its time is over. Turned red by a retry that keeps its time behind the open
/// (`UnicastLink::dial_behind`), or a round cut at that time (`UnicastLink::walk`). What a session
/// that needs its link does is
/// [`a_session_that_needs_its_link_ends_with_its_first_walk_whoever_waits`]'s.
#[cfg(feature = "listen")]
#[test]
fn a_dial_behind_an_open_goes_on_past_the_connect_timeout() {
    use crate::DialSet;
    use wz_session_core::WhatAmI;
    let ways = [
        None,
        Some(OpenUntil::PortsStand),
        Some(OpenUntil::DialBegun),
    ];
    let (dial_set, whatami) = (DialSet::Every, WhatAmI::Peer);
    each_seed(|seed| {
        let config = |sim: &Sim| {
            sim.config()
                .with(|config| CoopConfig {
                    whatami,
                    open_timeout_ms: 300,
                    persistence: OpenPersistence {
                        connect: OpenRetry::For { ms: 100 },
                        ..config.persistence
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks { dial_set, ..asks })
                .dial(vec![
                    "udp/10.0.0.77:7447".to_owned(),
                    format!("udp/{STAND_IN_AT}"),
                ])
        };
        let sim = Sim::new(seed);
        sim.spend_idle_waits();
        let engine = sim.assembled(config(&sim));
        let waited = engine.open_links_until(OpenUntil::LinkUp);
        assert!(
            matches!(waited, Err(OpenError::Unreachable(_))),
            "CONTROL: seed {seed:#x}: {whatami:?}: {waited:?}"
        );

        for until in ways {
            for late in [false, true] {
                let told = format!("seed {seed:#x}: {whatami:?}, {until:?}, late {late}");
                let sim = Sim::new(seed);
                sim.spend_idle_waits();
                let _early = (!late).then(|| sim.stand_in(CatchAll::None));
                let engine = sim.assembled(config(&sim));
                match until {
                    None => engine.hold_links_to_first_step(),
                    Some(until) => assert_eq!(engine.open_links_until(until), Ok(())),
                }
                if late {
                    for _ in 0..500 {
                        SessionDrive::step_once(&*engine, 0).expect("the session is open");
                        sim.turn();
                        sim.advance_ms(10);
                    }
                    assert_eq!(engine.faces_up(), 0, "{told}");
                }
                let _late = late.then(|| sim.stand_in(CatchAll::None));
                sim.steps_with_time(&engine, 10, &told, || engine.faces_up() == 1);
                SessionDrive::close(&*engine);
            }
        }
    });
}

/// The connect timeouts the sessions of [`dialling_past`] state, each less than the time their
/// handshake has.
#[cfg(all(feature = "push", feature = "listen"))]
const STATED_MS: [u64; 2] = [1_000, 5_000];

/// Endpoints that answer nothing.
#[cfg(all(feature = "push", feature = "listen"))]
const SILENT: [&str; 2] = ["udp/10.0.0.77:7447", "udp/10.0.0.78:7447"];

/// Who dials: a client, a peer told to fail on its endpoints, and one that goes on without them.
#[cfg(all(feature = "push", feature = "listen"))]
const DIALLERS: [(wz_session_core::WhatAmI, bool); 3] = [
    (wz_session_core::WhatAmI::Client, false),
    (wz_session_core::WhatAmI::Peer, true),
    (wz_session_core::WhatAmI::Peer, false),
];

/// Every way an open leaves its dials to be answered: to the first step, whole or the dials alone,
/// and to the steps after an open that began them. The open that waits for its links is
/// [`OpenUntil::LinkUp`], no step's.
#[cfg(all(feature = "push", feature = "listen"))]
const LEAVING: [Option<OpenUntil>; 3] = [
    None,
    Some(OpenUntil::PortsStand),
    Some(OpenUntil::DialBegun),
];

/// A session of `role` in zenoh-pico's dialect that states `stated_ms` and dials `before` in their
/// order, then the stand-in's address where `there`.
#[cfg(all(feature = "push", feature = "listen"))]
fn dialling_past(
    sim: &Sim,
    (whatami, connect_required): (wz_session_core::WhatAmI, bool),
    stated_ms: u64,
    before: &[&str],
    there: bool,
) -> super::Stated {
    use wz_session_core::wire_dialect::WireDialect;
    let last = there.then(|| format!("tcp/{STAND_IN_AT}"));
    let before = before.iter().map(|&endpoint| endpoint.to_owned());
    sim.config()
        .with(|config| CoopConfig {
            whatami,
            wire_dialect: WireDialect::Pico,
            open_timeout_ms: 10_000,
            persistence: OpenPersistence {
                connect: OpenRetry::For { ms: stated_ms },
                connect_required,
                ..config.persistence
            },
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            dial_set: if whatami == wz_session_core::WhatAmI::Client {
                crate::DialSet::FirstAnswering
            } else {
                crate::DialSet::Every
            },
            ..asks
        })
        .dial(before.chain(last))
}

/// Step `config`'s session, whose open left its dials as `until` says, a millisecond apart until
/// `done` or `most_ms` passed since its first dial, and how long that took.
#[cfg(all(feature = "push", feature = "listen"))]
fn stepped_ms(
    sim: &Sim,
    config: super::Stated,
    until: Option<OpenUntil>,
    most_ms: u64,
    mut done: impl FnMut(&super::sim::IpEngine) -> bool,
) -> (EngineHold<super::sim::IpEngine>, u64) {
    let engine = sim.assembled_ip(config);
    let from_us = sim.clock().now_us();
    match until {
        None => engine.hold_links_to_first_step(),
        Some(until) => assert_eq!(engine.open_links_until(until), Ok(())),
    }
    loop {
        let _ = SessionDrive::step_once(&*engine, 0);
        let took_ms = (sim.clock().now_us() - from_us) / 1000;
        if done(&engine) || took_ms >= most_ms {
            return (engine, took_ms);
        }
        sim.turn();
        sim.advance_ms(1);
    }
}

/// A session that needs its link, a client or a peer told to fail on its endpoints, ends once each
/// of them had the connect timeout it states and none answered, though its open answered before the
/// dials: one silent endpoint at that time, two at twice it, and one that refuses each try at it, as
/// the open that waits for its links fails. Why is kept as that open's answer where the steps
/// opened. The CONTROL is the peer not told so, which is open past them all. Turned red by a retry that loses its time behind
/// the open (`UnicastLink::dial_behind`), which gives each endpoint the handshake's own time and
/// tries them without end.
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_session_that_needs_its_link_ends_with_its_first_walk_whoever_waits() {
    let nobody: [(&[&str], u64); 3] = [
        (&SILENT[..1], 1),
        (&SILENT, 2),
        (&["tcp/10.0.0.77:7447"], 1),
    ];
    let scenes = STATED_MS
        .into_iter()
        .flat_map(|stated_ms| nobody.map(|(nobody, times)| (stated_ms, nobody, times * stated_ms)));
    let wrong = std::cell::RefCell::new(Vec::<String>::new());
    each_seed(|seed| {
        for role in DIALLERS {
            let needs = role != DIALLERS[2];
            for (stated_ms, nobody, over_ms) in scenes.clone() {
                let told = format!("seed {seed:#x}: {role:?}, {stated_ms} ms, {nobody:?}");
                let sim = Sim::new(seed);
                sim.spend_idle_waits();
                let engine = sim.assembled_ip(dialling_past(&sim, role, stated_ms, nobody, false));
                let from_us = sim.clock().now_us();
                let waited = engine.open_links_until(OpenUntil::LinkUp);
                let took_ms = (sim.clock().now_us() - from_us) / 1000;
                assert!(
                    matches!(waited, Err(OpenError::Unreachable(_)))
                        && (over_ms..=over_ms + 4).contains(&took_ms),
                    "CONTROL: {told}: {waited:?} at {took_ms} ms"
                );

                for until in LEAVING {
                    let sim = Sim::new(seed);
                    let config = dialling_past(&sim, role, stated_ms, nobody, false);
                    let (engine, took_ms) =
                        stepped_ms(&sim, config, until, 3 * stated_ms, |engine| {
                            SessionDrive::is_closed(engine)
                        });
                    // An open that began the dial answered for itself (`Session::opening_failed`).
                    let why = match engine.opening_failed() {
                        None => until == Some(OpenUntil::DialBegun),
                        Some(why) => matches!(why, OpenError::Unreachable(_)),
                    };
                    let closed = SessionDrive::is_closed(&*engine);
                    let in_time = (over_ms..=over_ms + 4).contains(&took_ms);
                    if closed != needs || needs && !(in_time && why) {
                        wrong.borrow_mut().push(format!(
                            "{told}, {until:?}: closed {closed} at {took_ms} ms, {:?}",
                            engine.opening_failed()
                        ));
                    }
                    SessionDrive::close(&*engine);
                }
            }
        }
    });
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// An endpoint that answers is dialled once each silent one stated before it had the connect timeout
/// the session states, whoever dials and however the open left its dials: past one at that time, past
/// two at twice it. The CONTROL is the open that waits for its links, a client's, which returns with
/// the first; a peer's waits for the silent ones once more. Turned red by a dial given the handshake's own time where no open waits for it
/// (`UnicastLink::dial_behind`).
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn an_endpoint_that_answers_waits_out_the_stated_time_of_each_before_it_alone() {
    let wrong = std::cell::RefCell::new(Vec::<String>::new());
    each_seed(|seed| {
        for role in DIALLERS {
            for (stated_ms, silent) in STATED_MS.into_iter().flat_map(|ms| [(ms, 1), (ms, 2)]) {
                let at_ms = silent as u64 * stated_ms;
                let told = format!("seed {seed:#x}: {role:?}, {stated_ms} ms, past {silent}");
                if role == DIALLERS[0] {
                    let sim = Sim::new(seed);
                    sim.spend_idle_waits();
                    let _there = sim.tcp_stand_in(STAND_IN_AT, 0x0b, CatchAll::None);
                    let config = dialling_past(&sim, role, stated_ms, &SILENT[..silent], true);
                    let engine = sim.assembled_ip(config);
                    let from_us = sim.clock().now_us();
                    assert_eq!(engine.open_links_until(OpenUntil::LinkUp), Ok(()), "{told}");
                    let took_ms = (sim.clock().now_us() - from_us) / 1000;
                    if !(at_ms..=at_ms + 20).contains(&took_ms) {
                        wrong
                            .borrow_mut()
                            .push(format!("CONTROL: {told}: {took_ms} ms"));
                    }
                    SessionDrive::close(&*engine);
                }
                for until in LEAVING {
                    let sim = Sim::new(seed);
                    let _there = sim.tcp_stand_in(STAND_IN_AT, 0x0b, CatchAll::None);
                    let config = dialling_past(&sim, role, stated_ms, &SILENT[..silent], true);
                    let (engine, took_ms) =
                        stepped_ms(&sim, config, until, 4 * stated_ms, |engine| {
                            engine.faces_up() == 1
                        });
                    if !(at_ms..=at_ms + 20).contains(&took_ms) || engine.faces_up() != 1 {
                        wrong.borrow_mut().push(format!(
                            "{told}, {until:?}: {} up at {took_ms} ms",
                            engine.faces_up()
                        ));
                    }
                    SessionDrive::close(&*engine);
                }
            }
        }
    });
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A peer that goes on without its endpoints gives a silent one the connect timeout it states at each
/// round of dials and not the first alone, so an endpoint that comes later is linked within one walk
/// of the silent ones stated before it and one wait of the retry, however the open left its dials.
/// One over datagrams is silent until it comes, so the first round has its time too. Turned red by a
/// round after the first whose dials have the handshake's own time (`LinkData::dial_end`).
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn an_endpoint_that_comes_later_waits_out_the_stated_time_of_each_before_it() {
    let longest_wait_ms = u64::from(wz_session_core::link_life::RetryPace::MOST_MS);
    let wrong = std::cell::RefCell::new(Vec::<String>::new());
    each_seed(|seed| {
        for (stated_ms, silent) in STATED_MS.into_iter().flat_map(|ms| [(ms, 1), (ms, 2)]) {
            let walk_ms = silent as u64 * stated_ms;
            // Past the first round, within the silent dials of the second.
            let comes_ms = walk_ms + 500;
            let by_ms = comes_ms + walk_ms + longest_wait_ms;
            for until in LEAVING {
                let sim = Sim::new(seed);
                let config = dialling_past(&sim, DIALLERS[2], stated_ms, &SILENT[..silent], true);
                let from_us = sim.clock().now_us();
                let mut there = None;
                let (engine, took_ms) = stepped_ms(&sim, config, until, 40_000, |engine| {
                    if there.is_none() && (sim.clock().now_us() - from_us) / 1000 >= comes_ms {
                        assert_eq!(engine.faces_up(), 0, "CONTROL: nobody is there yet");
                        there = Some(sim.tcp_stand_in(STAND_IN_AT, 0x0b, CatchAll::None));
                    }
                    engine.faces_up() == 1
                });
                if took_ms > by_ms || engine.faces_up() != 1 {
                    wrong.borrow_mut().push(format!(
                        "seed {seed:#x}: {stated_ms} ms, past {silent}, {until:?}: {} up at \
                         {took_ms} ms, due by {by_ms}",
                        engine.faces_up()
                    ));
                }
                SessionDrive::close(&*engine);

                // Over datagrams: it comes half a second before the second round dials it, a
                // stand-in waiting no longer than two for its first message.
                let sim = Sim::new(seed);
                let last = format!("udp/{STAND_IN_AT}");
                let endpoints: Vec<&str> = SILENT[..silent]
                    .iter()
                    .copied()
                    .chain([last.as_str()])
                    .collect();
                let config = dialling_past(&sim, DIALLERS[2], stated_ms, &endpoints, false);
                let dialled_ms = 2 * walk_ms + stated_ms;
                let from_us = sim.clock().now_us();
                let mut there = None;
                let (engine, took_ms) = stepped_ms(&sim, config, until, 40_000, |engine| {
                    let at_ms = (sim.clock().now_us() - from_us) / 1000;
                    if there.is_none() && at_ms >= dialled_ms - 500 {
                        assert_eq!(engine.faces_up(), 0, "CONTROL: nobody is there yet");
                        there = Some(sim.stand_in(CatchAll::None));
                    }
                    engine.faces_up() == 1
                });
                if took_ms > dialled_ms + longest_wait_ms || engine.faces_up() != 1 {
                    wrong.borrow_mut().push(format!(
                        "seed {seed:#x}: {stated_ms} ms, past {silent}, {until:?}, udp: {} up at \
                         {took_ms} ms, dialled at {dialled_ms}",
                        engine.faces_up()
                    ));
                }
                SessionDrive::close(&*engine);
            }
        }
    });
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A session that lost its one link dials its endpoints again with the connect timeout it states for
/// each, as it dialled them first: the node that is back is linked once the silent endpoints stated
/// before it had that time, a client's as a peer's and over a stream as over datagrams. The CONTROL
/// is the first link, up at that time. Turned red by a dial after a loss given the handshake's own
/// time (`LinkData::dial_end`).
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_node_that_is_back_waits_out_the_stated_time_of_each_before_it() {
    const WAIT_MS: u64 = 50;
    let wrong = std::cell::RefCell::new(Vec::<String>::new());
    each_seed(|seed| {
        for (stated_ms, silent) in STATED_MS.into_iter().flat_map(|ms| [(ms, 1), (ms, 2)]) {
            let walk_ms = silent as u64 * stated_ms;
            for (role, scheme) in [DIALLERS[0], DIALLERS[2]]
                .into_iter()
                .flat_map(|role| [(role, "tcp"), (role, "udp")])
            {
                let told = format!("seed {seed:#x}: {role:?}, {stated_ms} ms, {silent}, {scheme}");
                let sim = Sim::new(seed);
                let node = || match scheme {
                    "tcp" => sim.tcp_stand_in(STAND_IN_AT, 0x0b, CatchAll::None),
                    _ => sim.stand_in(CatchAll::None),
                };
                let last = format!("{scheme}/{STAND_IN_AT}");
                let endpoints: Vec<&str> = SILENT[..silent]
                    .iter()
                    .copied()
                    .chain([last.as_str()])
                    .collect();
                let config =
                    dialling_past(&sim, role, stated_ms, &endpoints, false).with(|config| {
                        CoopConfig {
                            redial_ms: core::num::NonZeroU64::new(WAIT_MS),
                            ..config
                        }
                    });
                // Each comes half a second before it is dialled.
                let comes_ms = walk_ms - 500;
                let from_us = sim.clock().now_us();
                let mut there = None;
                let (engine, took_ms) = stepped_ms(&sim, config, None, 40_000, |engine| {
                    if there.is_none() && (sim.clock().now_us() - from_us) / 1000 >= comes_ms {
                        there = Some(node());
                    }
                    engine.faces_up() == 1
                });
                assert_eq!(engine.faces_up(), 1, "CONTROL: {told}");
                assert!(took_ms <= walk_ms + 20, "CONTROL: {told}: {took_ms} ms");

                let first = there.take().expect("the node was there");
                first.send(crate::tests::Command::Close);
                drop(first);
                sim.reads_until(&engine, "the loss of the link", || engine.faces_up() == 0);
                let lost_us = sim.clock().now_us();
                let since_ms = || (sim.clock().now_us() - lost_us) / 1000;
                while engine.faces_up() == 0 && since_ms() < 40_000 {
                    let _ = SessionDrive::step_once(&*engine, 0);
                    if there.is_none() && since_ms() >= comes_ms {
                        there = Some(node());
                    }
                    sim.turn();
                    sim.advance_ms(1);
                }
                // A client's walk is one round. A peer's silent endpoints have faces of their own, so
                // it dials the node alone, once in each stated time, with a wait after each.
                let due_ms = walk_ms + (silent as u64 + 1) * WAIT_MS + 20;
                if engine.faces_up() != 1 || since_ms() > due_ms {
                    wrong.borrow_mut().push(format!(
                        "{told}: {} up again {} ms after the loss, due by {due_ms}",
                        engine.faces_up(),
                        since_ms()
                    ));
                }
                SessionDrive::close(&*engine);
            }
        }
    });
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A session told to fail on an endpoint it does not reach is ended by its steps with an open's
/// partial connectivity where one dialled besides the dial role's answers nobody, its first link
/// up; the CONTROL is not told so and stays open. Turned red by an opening the steps call done once
/// the dial role's link is up (`Session::settle_opening`).
#[cfg(feature = "listen")]
#[test]
fn a_required_endpoint_the_steps_do_not_reach_is_partial_connectivity() {
    each_seed(|seed| {
        for required in [false, true] {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let config = sim
                .config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    open_timeout_ms: 300,
                    persistence: OpenPersistence {
                        connect: OpenRetry::Once,
                        connect_required: required,
                        ..config.persistence
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    dial_set: crate::DialSet::Every,
                    ..asks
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
            let failed = engine.opening_failed();
            assert!(
                matches!(
                    (required, &failed),
                    (true, Some(OpenError::PartialConnectivity(_))) | (false, None)
                ),
                "seed {seed:#x}: required: {required}: {failed:?}"
            );
            assert_eq!(
                SessionDrive::is_closed(&*engine),
                required,
                "seed {seed:#x}"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// The nodes of a session's opening are told by their coming while an endpoint's first dial has no
/// result, whether its steps open it or its open began the dial; once each has one the opening is
/// over, as it is for an open that waited, and a node that came in it is told still. Turned red by
/// an opening that ends with the first link (`Session::look_held`), or by a node told by no number.
#[cfg(all(feature = "advanced", feature = "query", feature = "listen"))]
#[test]
fn a_node_that_comes_while_an_endpoint_is_dialled_is_of_the_opening() {
    use wz_capi_port::{Comers, NextNode};
    each_seed(|seed| {
        for by_steps in [false, true] {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let config = sim
                .config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    open_timeout_ms: 300,
                    persistence: OpenPersistence {
                        connect: OpenRetry::Once,
                        ..config.persistence
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    dial_set: crate::DialSet::Every,
                    ..asks
                })
                .dial(vec![
                    format!("udp/{STAND_IN_AT}"),
                    "udp/10.0.0.77:7447".to_owned(),
                ]);
            let engine = if by_steps {
                returned(&sim, config)
            } else {
                sim.open_begun(config)
            };
            let come = |after: u32| match SessionApi::node_after(&*engine, after, Comers::Opening) {
                NextNode::Came { count, .. } => Some(count),
                _ => None,
            };
            let told = |after: u32| SessionApi::node_after(&*engine, after, Comers::Opening);
            assert_eq!(told(0), NextNode::Awaited, "seed {seed:#x}: {by_steps}");
            sim.reads_until(&engine, "the first link", || {
                !engine.peer_identities().is_empty()
            });
            assert_eq!(come(0), Some(1), "seed {seed:#x}: {by_steps}");
            assert_eq!(told(1), NextNode::Awaited, "seed {seed:#x}: {by_steps}");
            for _ in 0..200 {
                SessionDrive::step_once(&*engine, 0).expect("the session goes on");
                sim.turn();
                sim.advance_ms(10);
            }
            assert_eq!(told(1), NextNode::Over, "seed {seed:#x}: {by_steps}");
            assert_eq!(come(0), Some(1), "seed {seed:#x}: {by_steps}");
            // One that comes later is waited for whether or not the opening is over.
            let later = SessionApi::node_after(&*engine, 1, Comers::Later);
            assert_eq!(later, NextNode::Awaited, "seed {seed:#x}: {by_steps}");
            SessionDrive::close(&*engine);
            assert_eq!(told(0), NextNode::Over, "seed {seed:#x}: closed");
        }
    });
}

/// Each endpoint of an open that waits for no link is dialled on past a refusal, one dialled besides
/// the first as that one: an open left to the first step, one that stands its ports, and one that
/// returns with its dial begun. The CONTROL is the open that waits for its links. Turned red by a
/// face dialled besides the dial role's that is not told so (`Session::seat_besides`).
#[cfg(feature = "listen")]
#[test]
fn every_endpoint_of_an_open_that_waits_for_none_is_dialled_past_a_refusal() {
    each_seed(|seed| {
        for until in [
            None,
            Some(OpenUntil::PortsStand),
            Some(OpenUntil::DialBegun),
            Some(OpenUntil::LinkUp),
        ] {
            let sim = Sim::new(seed);
            sim.spend_idle_waits();
            let _router = sim.stand_in(CatchAll::None);
            let config = sim
                .config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    persistence: OpenPersistence {
                        connect: OpenRetry::For { ms: 200 },
                        ..config.persistence
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    dial_set: crate::DialSet::Every,
                    ..asks
                })
                .dial(vec![
                    format!("udp/{STAND_IN_AT}"),
                    "udp/10.0.0.77:7447".to_owned(),
                ]);
            let engine = sim.assembled(config);
            match until {
                None => engine.hold_links_to_first_step(),
                Some(until) => assert_eq!(engine.open_links_until(until), Ok(())),
            }
            if until == Some(OpenUntil::LinkUp) {
                let first = engine.face_dials_behind(0);
                assert_eq!(first, Some(false), "CONTROL: seed {seed:#x}");
                SessionDrive::close(&*engine);
                continue;
            }
            for _ in 0..200 {
                if engine.face_dials_behind(1).is_some() {
                    break;
                }
                SessionDrive::step_once(&*engine, 0).expect("the session is open");
                sim.turn();
            }
            assert_eq!(
                (engine.face_dials_behind(0), engine.face_dials_behind(1)),
                (Some(true), Some(true)),
                "seed {seed:#x}: {until:?}"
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
#[cfg(feature = "push")]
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
/// nobody. The CONTROL is the put once the link is up, which reaches the router alone. Turned red
/// by a put that begins the links, or by one kept for a link that comes up later.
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
        });
    }
}

/// What a get's callback saw: the text of each error reply, and whether it ended.
#[cfg(feature = "query")]
type GetSaw = (Vec<Vec<u8>>, bool);

/// A get of `engine` that asks its peers alone, a query's or, where `tokens`, a liveliness get's:
/// what its call answered, and what its callback saw within it.
#[cfg(feature = "query")]
fn asked<L: CoopLinks + 'static>(
    engine: &Session<L, super::sim::SetClock>,
    tokens: bool,
) -> (Result<usize, wz_capi_port::Refusal>, GetSaw) {
    #[cfg(feature = "liveliness-get")]
    if tokens {
        let (answered, leg) = super::snapshot::ask(engine, "demo/g/**", 0, None);
        let leg = leg.lock();
        return (answered, (errors(&leg.replies), leg.ended));
    }
    let _ = tokens;
    let (answered, leg) = super::get::ask(engine, "demo/g/a", &super::get::remote_get(), None);
    let leg = leg.lock().unwrap();
    (answered, (errors(&leg.replies), leg.ended))
}

/// The texts of a get's `replies`, each of which the session made.
#[cfg(feature = "query")]
fn errors(replies: &[(wz_session_core::reply_sink::ReplyKind, String, Vec<u8>)]) -> Vec<Vec<u8>> {
    let (before, said) = super::get::errors_after(replies);
    assert_eq!(before, 0, "a reply of a node nobody asked");
    said.into_iter().map(<[u8]>::to_vec).collect()
}

/// What the callback of a get that asked nobody saw, told that the links were still to be opened.
#[cfg(feature = "query")]
fn told_not_linked() -> GetSaw {
    (vec![b"Not linked yet".to_vec()], true)
}

/// A get before the session is open asks nobody and is over within its call, its callback told by
/// one error reply that the links were still to be opened, then let go: a liveliness get's alike,
/// whoever drives the session. One of a session that tells no cut get is let go alone, and one on
/// the session a failed opening ended is refused as closed. The CONTROL is the get once the link is
/// up, asked of the router and told nothing. Turned red by a get kept for a link that comes up
/// later, by one that begins the links, or by one whose end alone says it was never asked
/// (`Session::tells_links_ahead`).
#[cfg(feature = "query")]
#[test]
fn a_get_before_the_links_are_up_asks_nobody() {
    let holds = |seed: u64, driven: bool, tokens: bool| {
        let case = format!("seed {seed:#x}: driven {driven}, tokens {tokens}");
        let returned = |sim: &Sim, config: super::Stated, tells: bool| {
            let policy = if tells {
                crate::engine::resolve_policy(&config)
            } else {
                super::get::telling_no_cut(&config)
            };
            let engine = sim.assembled_under(config, policy);
            engine.hold_links_to_first_step();
            if driven {
                engine.driven_by_program();
            }
            engine
        };
        for (tells, told) in [(true, told_not_linked()), (false, (Vec::new(), true))] {
            let case = format!("{case}, tells {tells}");
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = returned(&sim, sim.config(), tells);
            assert_eq!(
                asked(&engine, tokens),
                (Ok(0), told.clone()),
                "{case}: not stepped yet"
            );
            assert_eq!(sim.addressed_to(STAND_IN_AT), 0, "{case}");
            SessionDrive::step_once(&*engine, 0).expect("the first step");
            assert_eq!(
                asked(&engine, tokens),
                (Ok(0), told),
                "{case}: still opening"
            );
            sim.steps_until(&engine, 0, "the link", || {
                !engine.peer_identities().is_empty()
            });
            assert_eq!(
                asked(&engine, tokens),
                (Ok(1), (Vec::new(), false)),
                "CONTROL: {case}"
            );
            SessionDrive::close(&*engine);
        }

        let sim = Sim::new(seed);
        let engine = returned(&sim, tried_once(&sim, 200), true);
        while SessionDrive::step_once(&*engine, 0).is_ok() {
            sim.advance_ms(10);
        }
        assert_eq!(
            asked(&engine, tokens),
            (Err(wz_capi_port::Refusal::Closed), (Vec::new(), true)),
            "{case}: a get on the session its opening ended"
        );
        SessionDrive::close(&*engine);
    };
    each_seed(move |seed| {
        for driven in [false, true] {
            for tokens in [false, cfg!(feature = "liveliness-get")] {
                holds(seed, driven, tokens);
            }
        }
    });
}

/// A get made while one endpoint of the session is up and another still dialled is asked of the
/// first. One the first answers is that reply alone, and one it ends with no reply is told at its end
/// that the links were not all opened; once the other was given up neither is told. The CONTROL is the
/// get after that, and, in a build that addresses a get to one node, one asked of the node that is up
/// while the other is still dialled. Turned red by an opening read as over once the dial role's link
/// is up (`Session::links_ahead`), by the word told beside an answer (`GetRow::answered`), or by one
/// told of a get that lacks no node.
#[cfg(all(feature = "query", feature = "listen"))]
#[test]
fn a_get_nobody_answers_while_an_endpoint_is_still_dialled_is_told_so() {
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyKind;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let config = sim
            .config()
            .with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                open_timeout_ms: 300,
                persistence: OpenPersistence {
                    connect: OpenRetry::Once,
                    connect_required: false,
                    ..config.persistence
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: crate::DialSet::Every,
                ..asks
            })
            .dial(vec![
                format!("udp/{STAND_IN_AT}"),
                "udp/10.0.0.77:7447".to_owned(),
            ]);
        let engine = returned(&sim, config);
        sim.steps_until(&engine, 0, "the first link", || {
            !engine.peer_identities().is_empty()
        });
        let answers = super::Command::Answer("demo/g/**", b"r");
        super::get::settle(&sim, &router, &engine, answers);
        let get = |key: &str, opts: &QueryOptions, what: &str| {
            let (answered, leg) = super::get::ask(&engine, key, opts, None);
            assert_eq!(answered, Ok(1), "seed {seed:#x}: {what}");
            sim.steps_until(&engine, 0, what, || leg.lock().unwrap().ended);
            let replies = core::mem::take(&mut leg.lock().unwrap().replies);
            replies
        };
        let reply = (ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec());
        let opts = super::get::remote_get();
        assert!(
            engine.opens_by_steps(),
            "seed {seed:#x}: one is still dialled"
        );
        assert_eq!(
            get("demo/g/a", &opts, "the get beside a dial"),
            core::slice::from_ref(&reply),
            "seed {seed:#x}: answered"
        );
        assert_eq!(
            get("demo/other", &opts, "the get nobody answers beside a dial"),
            [(ReplyKind::Err, String::new(), b"Not linked yet".to_vec())],
            "seed {seed:#x}: nobody answered"
        );
        #[cfg(feature = "get-to-peer")]
        assert_eq!(
            get(
                "demo/other",
                &super::get::remote_get().with_target_peer([super::ROUTER_ZID; 4]),
                "the get of the node that is up"
            ),
            [],
            "CONTROL: seed {seed:#x}"
        );
        assert!(engine.opens_by_steps(), "seed {seed:#x}: and still is");
        sim.steps_with_time(&engine, 10, "the other to be given up", || {
            !engine.opens_by_steps()
        });
        assert_eq!(
            get("demo/g/a", &opts, "the get past the opening"),
            [reply],
            "CONTROL: seed {seed:#x}"
        );
        assert_eq!(
            get("demo/other", &opts, "the get nobody answers past it"),
            [],
            "CONTROL: seed {seed:#x}"
        );
        SessionDrive::close(&*engine);
    });
}

/// A session that listens on a port of its host and dials `dial`, its links not begun: a peer whose
/// program drives it, which refuses a write for want of a link.
#[cfg(all(feature = "push", feature = "listen"))]
fn listening_not_begun(sim: &Sim, dial: Vec<String>) -> EngineHold<super::sim::IpEngine> {
    use super::sim::SESSION_HOST;
    use wz_session_core::policy::SendWithoutLink;

    let config = super::client_config()
        .with(|config| CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: super::config_zid(0xa1),
            ..asks
        })
        .listen(vec![format!("tcp/{SESSION_HOST}:0")])
        .dial(dial);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_send_without_link(SendWithoutLink::Refuse)
        .expect("the test build's domain holds every value");
    let engine = sim.assembled_ip_under(config, policy);
    engine.hold_links_to_first_step();
    engine.driven_by_program();
    engine
}

/// A put or a delete to the links of `engine` alone, and how many the session counted refused for
/// want of a link.
#[cfg(all(feature = "push", feature = "listen"))]
fn written(
    engine: &super::sim::IpEngine,
    opts: wz_session_core::publish_options::PublishOptions<'_>,
) -> (Result<usize, wz_capi_port::FanoutError>, u32) {
    let answered = engine.publish_on_wire_all(
        "demo/a",
        &WireKey::literal(),
        b"v",
        &opts.with_locality(Locality::Remote),
    );
    (answered, engine.take_writes_not_sent())
}

/// A session that dials nothing answers its writes before its port listens as after, when no peer
/// is there either: a put and a delete are taken and reach nobody, a batch window opens and closes,
/// a write filter holds back what no peer asked for, and a subscriber is declared. The CONTROL is a
/// session that dials too, which refuses a write while its dial is not begun, and that none of it
/// begins the links. Turned red by a session whose port does not listen yet taken for one with no
/// link (`LinksSoFar::PortsAlone` not written at the assembly, or not read by `transport_under`).
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_session_that_only_listens_writes_before_its_port_listens_as_after() {
    use wz_capi_port::{BatchStep, FanoutError, FilterPlane};
    use wz_session_core::publish_options::PublishOptions;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = listening_not_begun(&sim, Vec::new());
        subscribe(&engine, "demo/heard");
        let filter = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/a",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a row is free")
            .id;
        let answers = |at: &str| {
            for (write, opts) in [
                ("put", PublishOptions::put()),
                ("delete", PublishOptions::del()),
            ] {
                assert_eq!(
                    written(&engine, opts),
                    (Ok(0), 0),
                    "seed {seed:#x}: a {write} {at}"
                );
            }
            for step in [BatchStep::Start, BatchStep::Stop] {
                assert_eq!(
                    engine.batch_door(step),
                    Ok(true),
                    "seed {seed:#x}: {step:?} {at}"
                );
            }
            assert!(
                engine.write_filter_holds_back(filter),
                "seed {seed:#x}: no peer asked for it {at}"
            );
        };
        answers("before the first step");
        assert!(
            super::listened(&engine).is_empty(),
            "CONTROL: seed {seed:#x}: no write begins the links"
        );
        SessionDrive::step_once(&*engine, 0).expect("the first step");
        assert_eq!(super::listened(&engine).len(), 1, "seed {seed:#x}");
        answers("once the port listens");
        SessionDrive::close(&*engine);
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = listening_not_begun(&sim, vec!["tcp/10.0.0.9:7447".to_owned()]);
        assert_eq!(
            written(&engine, PublishOptions::put()),
            (Err(FanoutError::LinkLost), 1),
            "CONTROL: seed {seed:#x}: a link it dials is ahead"
        );
        SessionDrive::close(&*engine);
    });
}

/// The session `config` makes as a peer that refuses a write for want of a link, listening on a port
/// of its host where `listens`: its open, or its start where `started`, returned with its ports
/// standing and its dials left to its first step.
#[cfg(all(feature = "push", feature = "listen"))]
fn ports_standing(
    sim: &Sim,
    config: super::Stated,
    listens: bool,
    started: bool,
) -> EngineHold<super::sim::IpEngine> {
    use super::sim::SESSION_HOST;

    let mut config = config
        .with(|config| CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: super::config_zid(0xa1),
            ..asks
        });
    if listens {
        config = config.listen(vec![format!("tcp/{SESSION_HOST}:0")]);
    }
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_send_without_link(wz_session_core::policy::SendWithoutLink::Refuse)
        .expect("the test build's domain holds every value");
    let engine = sim.assembled_ip_under(config, policy);
    engine.driven_by_program();
    if started {
        engine.hold_links_to_start(crate::AfterStart::Open(OpenUntil::PortsStand));
        assert_eq!(engine.start_held_links(), Ok(()), "the ports are free");
    } else {
        assert_eq!(engine.open_links_until(OpenUntil::PortsStand), Ok(()));
    }
    engine
}

/// A get of a session that has a dial ahead is told so whether or not its port listens and takes its
/// writes, before the first step and after it; one of a session with a port and nothing to dial is
/// let go alone before its port listens as after, as that session waits for no node. Turned red by a
/// get told by the transport a put
/// is judged by (`transport_under`), or by one that reads the hold and not what is ahead
/// (`Session::links_ahead`).
#[cfg(all(feature = "query", feature = "push", feature = "listen"))]
#[test]
fn a_get_is_told_of_the_links_ahead_only_while_one_is() {
    each_seed(|seed| {
        let nobody = (Ok(0), (Vec::new(), true));
        let told = (Ok(0), told_not_linked());
        let sim = Sim::new(seed);
        for (dial, answer) in [
            (Vec::new(), &nobody),
            (vec![format!("udp/{STAND_IN_AT}")], &told),
        ] {
            let engine = listening_not_begun(&sim, dial);
            assert_eq!(&asked(&engine, false), answer, "seed {seed:#x}: not begun");
            SessionDrive::close(&*engine);
        }

        for started in [false, true] {
            let case = format!("seed {seed:#x}: started {started}");
            let sim = Sim::new(seed);
            let engine = ports_standing(&sim, unanswered(&sim, 200), true, started);
            assert_eq!(asked(&engine, false), told, "{case}: the ports stand");
            SessionDrive::step_once(&*engine, 0).expect("the first step");
            assert_eq!(asked(&engine, false), told, "{case}: still dialling");
            SessionDrive::close(&*engine);
        }
    });
}

/// A get of a session its program drives, whose open began its dial and returned before the link
/// (`link-activation` `at-open`), is told that its links are still to be opened, a liveliness get
/// alike, whether the open or a start opened them, and a querier's is held back by no filter. It is
/// asked of the link once that is up, and let go alone once the link is lost. A write is refused
/// and counted throughout as before. The CONTROL is the session its program drives that dials
/// nothing, let go alone. Turned red by an open or a start that leaves no word of its dial
/// (`Session::opening_over`, `Session::start_held_links`), and by a session with ports alone told of
/// a node it does not dial.
#[cfg(all(feature = "query", feature = "push", feature = "listen"))]
#[test]
fn a_driven_sessions_get_is_told_while_its_dial_was_never_up() {
    each_seed(|seed| {
        let nobody = (Ok(0), (Vec::new(), true));
        let told = (Ok(0), told_not_linked());
        let sim = Sim::new(seed);
        let engine = listening_not_begun(&sim, Vec::new());
        engine.hold_links_to_start(crate::AfterStart::Open(OpenUntil::DialBegun));
        assert_eq!(engine.start_held_links(), Ok(()), "the port is free");
        assert_eq!(asked(&engine, false), nobody, "CONTROL: seed {seed:#x}");
        SessionDrive::close(&*engine);

        for started in [false, true] {
            let case = format!("seed {seed:#x}: started {started}");
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let config = sim.config().with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                ..config
            });
            let engine = if started {
                let engine = sim.assembled(config);
                engine.hold_links_to_start(crate::AfterStart::Open(OpenUntil::DialBegun));
                assert_eq!(engine.start_held_links(), Ok(()), "{case}");
                engine
            } else {
                sim.open_begun(config)
            };
            for tokens in [false, cfg!(feature = "liveliness-get")] {
                assert_eq!(asked(&engine, tokens), told, "{case}, tokens {tokens}");
            }
            let querier = engine
                .declare_write_filter(
                    wz_capi_port::FilterPlane::Queryables {
                        complete_required: false,
                    },
                    "demo/g/a",
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a row is free")
                .id;
            assert!(!engine.write_filter_holds_back(querier), "{case}");
            let _ = engine.take_writes_not_sent();
            assert!(engine.write_unlinked(), "{case}: a write is refused");
            assert_eq!(engine.take_writes_not_sent(), 1, "{case}: and counted");
            sim.steps_until(&engine, 0, "the link", || engine.faces_up() == 1);
            let opts = super::get::remote_get();
            let (answered, leg) = super::get::ask(&engine, "demo/g/a", &opts, None);
            assert_eq!(answered, Ok(1), "{case}: asked of the link");
            router.send(super::Command::Close);
            sim.steps_until(&engine, 0, "the link to be lost", || engine.faces_up() == 0);
            assert!(leg.lock().unwrap().ended, "{case}: its get");
            assert_eq!(asked(&engine, false), nobody, "{case}: it was up");
            SessionDrive::close(&*engine);
        }

        // A dial given up, of a session that goes on by its port.
        let sim = Sim::new(seed);
        let config = tried_once(&sim, 100)
            .with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: super::config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{}:0", super::sim::SESSION_HOST)]);
        let engine = sim.assembled_ip(config);
        assert_eq!(engine.open_links_until(OpenUntil::DialBegun), Ok(()));
        assert_eq!(asked(&engine, false), told, "seed {seed:#x}: dialled");
        sim.steps_with_time(&engine, 10, "the dial to be given up", || {
            asked(&engine, false) != told
        });
        assert_eq!(asked(&engine, false), nobody, "seed {seed:#x}: given up");
        assert!(!SessionDrive::is_closed(&*engine), "seed {seed:#x}");
        SessionDrive::close(&*engine);
    });
}

/// A querier's get is held back by no filter while a get of the session would be told that a node is
/// ahead, on a session that listens too, whose transport stands with no peer in it: during the
/// opening, and past it while a dial never up is tried again. The filter holds it back past the
/// opening where the dial was tried once and given up. The CONTROL is a publisher's filter, which holds its puts back throughout, as nobody
/// asked for them. Turned red by a filter with no peer to judge by that ends a querier's get with
/// nothing said (`Session::write_filter_holds_back`).
#[cfg(all(feature = "query", feature = "push", feature = "listen"))]
#[test]
fn a_filter_holds_no_queriers_get_back_while_a_node_is_ahead() {
    use wz_capi_port::FilterPlane;

    each_seed(|seed| {
        for given_up in [false, true] {
            let case = format!("seed {seed:#x}: given up {given_up}");
            let sim = Sim::new(seed);
            let config = if given_up {
                tried_once(&sim, 100)
            } else {
                unanswered(&sim, 1_000)
            };
            let engine = ports_standing(&sim, config, true, false);
            let filter = |plane| {
                let key = WireKey::literal();
                engine
                    .declare_write_filter(plane, "demo/g/a", &key, None, Locality::Remote, None)
                    .expect("a row is free")
                    .id
            };
            let puts = filter(FilterPlane::Subscribers);
            let gets = filter(FilterPlane::Queryables {
                complete_required: false,
            });
            let held = |when: &str| {
                assert!(
                    engine.write_filter_holds_back(puts),
                    "CONTROL: {case}: {when}"
                );
                engine.write_filter_holds_back(gets)
            };
            assert!(!held("not begun"), "{case}: not begun");
            SessionDrive::step_once(&*engine, 0).expect("the first step");
            assert!(!held("dialling"), "{case}: dialling");
            sim.steps_with_time(&engine, 10, "the first dials to be over", || {
                !engine.opens_by_steps()
            });
            assert_eq!(held("past the opening"), given_up, "{case}");
            SessionDrive::close(&*engine);
        }
    });
}

/// Past the opening, a get of a session with no link, which listens and so goes on without its dial,
/// is told that its links are still to be opened for as long as it tries a dial that never came up
/// again, past the connect timeout too: the node dialled may start any moment, and nobody was asked. It
/// is let go alone once a dial tried once is given up, and where the link was up and is dialled
/// again, as then the session's links were opened. The CONTROLs are the get asked of the
/// node once it started, and the session whose open waited for its first dials, told nothing. Turned
/// red by a get told only until the first dial is refused, which the program cannot tell from one
/// nobody answers (`Session::opening_over`), by one told of a dial given up or of one that came up
/// (`UnicastLink::is_ahead`), and by one told whoever opened the links.
#[cfg(all(feature = "query", feature = "push", feature = "listen"))]
#[test]
fn a_get_with_no_link_is_told_while_a_dial_never_up_is_tried_again() {
    const TOKENS: &[bool] = if cfg!(feature = "liveliness-get") {
        &[false, true]
    } else {
        &[false]
    };
    each_seed(|seed| {
        let nobody = (Ok(0), (Vec::new(), true));
        let told = (Ok(0), told_not_linked());
        let past_the_opening = |sim: &Sim, engine: &EngineHold<super::sim::IpEngine>| {
            sim.steps_with_time(engine, 10, "the first dials to be over", || {
                !engine.opens_by_steps()
            });
            assert!(!SessionDrive::is_closed(&**engine), "seed {seed:#x}");
        };
        for started in [false, true] {
            let case = format!("seed {seed:#x}: started {started}");
            let sim = Sim::new(seed);
            let engine = ports_standing(&sim, unanswered(&sim, 1_000), true, started);
            past_the_opening(&sim, &engine);
            for tokens in TOKENS {
                for _ in 0..2 {
                    let answered = asked(&engine, *tokens);
                    assert_eq!(answered, told, "{case}, tokens {tokens}: tried again");
                }
            }
            let from_us = sim.clock().now_us();
            sim.steps_with_time(&engine, 10, "more than an open's time", || {
                sim.clock().now_us() - from_us > 5_000_000
            });
            let answered = asked(&engine, false);
            assert_eq!(answered, told, "{case}: past the connect timeout");
            SessionDrive::close(&*engine);

            let sim = Sim::new(seed);
            let engine = ports_standing(&sim, tried_once(&sim, 100), true, started);
            past_the_opening(&sim, &engine);
            for tokens in TOKENS {
                let answered = asked(&engine, *tokens);
                assert_eq!(answered, nobody, "{case}, tokens {tokens}: given up");
            }
            SessionDrive::close(&*engine);

            // Its node starts late, and leaves.
            let sim = Sim::new(seed);
            let late = unanswered(&sim, 60_000).with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                ..config
            });
            let engine = ports_standing(&sim, late, true, started);
            past_the_opening(&sim, &engine);
            assert_eq!(asked(&engine, false), told, "{case}: not started");
            let router = sim.stand_in(CatchAll::None);
            sim.steps_with_time(&engine, 10, "the node that started", || {
                engine.faces_up() == 1
            });
            let opts = super::get::remote_get();
            let (answered, leg) = super::get::ask(&engine, "demo/g/a", &opts, None);
            assert_eq!(answered, Ok(1), "CONTROL: {case}");
            router.send(super::Command::Close);
            sim.steps_until(&engine, 0, "the link to be lost", || engine.faces_up() == 0);
            assert!(
                leg.lock().unwrap().ended,
                "{case}: the get of the lost link"
            );
            assert_eq!(asked(&engine, false), nobody, "{case}: it was opened");
            SessionDrive::close(&*engine);
        }

        // An open that waited for its first dials goes on without the node.
        let sim = Sim::new(seed);
        sim.spend_idle_waits();
        let config = unanswered(&sim, 60_000)
            .with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: super::config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{}:0", super::sim::SESSION_HOST)]);
        let engine = sim.assembled_ip(config);
        assert_eq!(engine.open_links_until(OpenUntil::LinkUp), Ok(()));
        assert_eq!(
            asked(&engine, false),
            nobody,
            "CONTROL: seed {seed:#x}: its open waited"
        );
        SessionDrive::close(&*engine);
    });
}

/// A get another thread makes once the first dial was refused, or its time ran out, and before the
/// step that found it notes the opening over is told as one made before it and after it is: the
/// endpoint never came up and is dialled again. A liveliness get alike. Turned red by a get that reads the first dials answered as no link ahead
/// (`Session::links_ahead`), where the noting waits for the session's lock behind such gets.
#[cfg(all(feature = "query", feature = "push", feature = "listen"))]
#[test]
fn a_get_between_the_first_dials_refusal_and_the_openings_end_is_told_so() {
    let holds = |seed: u64, over: &str, tokens: bool| {
        let case = format!("seed {seed:#x}: {over}, tokens {tokens}");
        let told = (Ok(0), told_not_linked());
        let sim = Sim::new(seed);
        let config = unanswered(&sim, 60_000).dial(vec![format!("{over}/{STAND_IN_AT}")]);
        let engine = ports_standing(&sim, config, true, false);
        assert_eq!(asked(&engine, tokens), told, "{case}: not begun");
        let between = std::sync::Arc::new(wz_host_sync::Mutex::new(None));
        let (into, session) = (between.clone(), EngineHold::downgrade(&engine));
        engine.takes.opening_settles.set(Box::new(move || {
            let engine = session.upgrade().expect("the session is stepped");
            let opens = engine.opens_by_steps();
            *into.lock() = Some((opens, asked(&engine, tokens)));
        }));
        sim.steps_with_time(&engine, 10, "the first dial to be over", || {
            !engine.opens_by_steps()
        });
        let between = between.lock().take();
        let between = between.expect("CONTROL: the look noted the opening over");
        assert_eq!(between, (true, told.clone()), "{case}: between the two");
        assert_eq!(asked(&engine, tokens), told, "{case}: tried again");
        SessionDrive::close(&*engine);
    };
    each_seed(|seed| {
        for over in ["tcp", "udp"] {
            for tokens in [false, cfg!(feature = "liveliness-get")] {
                holds(seed, over, tokens);
            }
        }
    });
}

/// A peer of `sim` that dials its stand-in and an endpoint that never answers, the opening its steps
/// made over: the stand-in linked and told to answer gets, the other endpoint dialled still.
#[cfg(all(feature = "query", feature = "listen"))]
fn one_endpoint_of_two_linked(sim: &Sim) -> (super::sim::StandIn, EngineHold<SimEngine>) {
    let router = sim.stand_in(CatchAll::None);
    let config = sim
        .config()
        .with(|config| CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            open_timeout_ms: 300,
            persistence: OpenPersistence {
                connect: OpenRetry::For { ms: 60_000 },
                connect_required: false,
                ..config.persistence
            },
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            dial_set: crate::DialSet::Every,
            ..asks
        })
        .dial(vec![
            format!("udp/{STAND_IN_AT}"),
            "udp/10.0.0.77:7447".to_owned(),
        ]);
    let engine = returned(sim, config);
    sim.steps_with_time(&engine, 10, "the opening to be over", || {
        !engine.opens_by_steps()
    });
    assert_eq!(engine.faces_up(), 1, "one endpoint answered");
    let answers = super::Command::Answer("demo/g/**", b"r");
    super::get::settle(sim, &router, &engine, answers);
    (router, engine)
}

/// Past the opening, a get asked of a link is its replies alone, though another endpoint of the
/// session never answers and is still dialled: a program that names a spare node it leaves switched
/// off hears no error at the end of every get. Turned red by a get that reads the dials ahead and
/// not whether it had a link to ask (`Session::tells_links_ahead`).
#[cfg(all(feature = "query", feature = "listen"))]
#[test]
fn a_get_asked_of_a_link_is_told_of_no_dial_never_up() {
    use wz_session_core::reply_sink::ReplyKind;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = one_endpoint_of_two_linked(&sim);
        for _ in 0..2 {
            let opts = super::get::remote_get();
            let (answered, leg) = super::get::ask(&engine, "demo/g/a", &opts, None);
            assert_eq!(answered, Ok(1), "seed {seed:#x}");
            sim.steps_until(&engine, 0, "the get", || leg.lock().unwrap().ended);
            assert_eq!(
                leg.lock().unwrap().replies,
                [(ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec())],
                "seed {seed:#x}"
            );
        }
        SessionDrive::close(&*engine);
    });
}

/// Once the one linked endpoint of a session is lost, a get asks nobody and is told that the links are
/// still to be opened, for the other endpoint, which never answered and is dialled still. Turned red
/// by a session that forgets the dial a link stood beside (`Session::links_ahead` clearing the hold
/// while a dial is ahead), or by one lost link that stands for every endpoint.
#[cfg(all(feature = "query", feature = "listen"))]
#[test]
fn a_get_is_told_of_a_dial_never_up_once_the_other_link_is_lost() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = one_endpoint_of_two_linked(&sim);
        router.send(super::Command::Close);
        sim.steps_until(&engine, 0, "the link to be lost", || engine.faces_up() == 0);
        for _ in 0..2 {
            assert_eq!(
                asked(&engine, false),
                (Ok(0), told_not_linked()),
                "seed {seed:#x}"
            );
        }
        SessionDrive::close(&*engine);
    });
}

/// An open that leaves its dials to the first step (`link-activation` `dials-at-first-run`) returns
/// with its port listening and nothing dialled, whatever time passes; the first step dials and binds
/// no port again, and the steps after it complete the opening. A write is taken from the open on, as
/// one of zenoh-pico's peer with no peer yet
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `} else if (!_z_transport_peer_unicast_slist_is_empty(zn->_tp._transport._unicast._peers)) {`),
/// where the session listens, and refused until its link is up where it only dials. One started
/// after its preparation does the same. Turned red by an open that dials, a first step that binds
/// the port once more or dials nothing (`OpenTurn`), or a start that lets go of the hold.
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn an_open_that_leaves_its_dials_stands_its_port_and_dials_at_the_first_step() {
    use wz_capi_port::FanoutError;
    use wz_runtime_coop::stream_link::StreamDial;
    use wz_session_core::publish_options::PublishOptions;

    each_seed(|seed| {
        for (listens, started) in [(true, false), (true, true), (false, false), (false, true)] {
            let case = format!("seed {seed:#x}: listens {listens}, started {started}");
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = ports_standing(&sim, sim.config(), listens, started);
            subscribe(&engine, "demo/a");
            sim.advance_ms(600_000);
            sim.turn();
            let ports = super::listened(&engine);
            assert_eq!(ports.len(), usize::from(listens), "{case}");
            assert_eq!(sim.addressed_to(STAND_IN_AT), 0, "{case}: the open dialled");
            assert!(engine.opens_by_steps(), "{case}: the dial is a step's");
            assert!(!engine.waits_for_start(), "{case}");
            let answered = if listens {
                (Ok(0), 0)
            } else {
                (Err(FanoutError::LinkLost), 1)
            };
            assert_eq!(written(&engine, PublishOptions::put()), answered, "{case}");

            SessionDrive::step_once(&*engine, 0).expect("the first step");
            assert!(sim.addressed_to(STAND_IN_AT) > 0, "{case}: no dial");
            assert_eq!(super::listened(&engine), ports, "{case}");
            assert_eq!(
                written(&engine, PublishOptions::put()),
                answered,
                "{case}: the link is still ahead"
            );
            sim.steps_until(&engine, 0, "the declaration to be carried", || {
                router.seen(|s| s.subscribers.len()) == 1
            });
            assert!(!engine.opens_by_steps(), "{case}: the opening is over");
            assert_eq!(engine.peer_identities().len(), 1, "{case}");
            SessionDrive::close(&*engine);
        }

        // One that dials nothing is open at its open.
        let sim = Sim::new(seed);
        let engine = ports_standing(&sim, sim.config().dial(Vec::<String>::new()), true, false);
        assert!(!engine.opens_by_steps(), "seed {seed:#x}: nothing is ahead");
        assert_eq!(
            written(&engine, PublishOptions::put()),
            (Ok(0), 0),
            "seed {seed:#x}"
        );
        SessionDrive::close(&*engine);

        // A port the open cannot have fails it there, and no step finds it.
        let sim = Sim::new(seed);
        let at = std::net::SocketAddr::new(super::sim::SESSION_HOST, 7447);
        let _holder = super::sim::SimTcpDial::on(super::sim::SESSION_HOST)
            .listen(at)
            .unwrap_or_else(|_| panic!("the port is free"));
        let engine = sim.assembled_ip(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{at}")]),
        );
        let refused = engine.open_links_until(OpenUntil::PortsStand);
        assert!(refused.is_err(), "seed {seed:#x}: the port is another's");
        assert_eq!(sim.addressed_to(STAND_IN_AT), 0, "seed {seed:#x}");
    });
}

/// What the checker searches of a session's first steps beside another thread that holds the place
/// of the link they dial, as a put of the program's finds a link not up yet
/// (`wz_host_sync::model`).
#[cfg(all(
    feature = "interest-answer",
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "model",
    debug_assertions,
    wz_place_waits
))]
mod searches {
    use super::super::sim::{every_schedule, IpEngine};
    use super::*;
    use crate::EngineHold;
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_host_sync::{model::scope, Parker};

    /// Where the node the session dials listens.
    const NODE_AT: &str = "10.0.0.1:7447";

    /// More reads than the opening needs.
    const READS: usize = 256;

    /// A session that dials the node at [`NODE_AT`], its links left to its first step.
    fn dialling_not_begun(sim: &Sim) -> EngineHold<IpEngine> {
        listening_not_begun(sim, vec![format!("tcp/{NODE_AT}")])
    }

    /// Read `engine` until its link is up, the world's clock standing: a read that slept past the
    /// let go it waited for would spend its wait's bound of that clock.
    fn reads_until_up(sim: &Sim, engine: &IpEngine) {
        let from_us = sim.clock().now_us();
        let mut reads = 0;
        while engine.faces_up() == 0 {
            assert!(reads < READS, "the session's link comes up");
            let _ = SessionDrive::read(engine, false);
            reads += 1;
        }
        assert_eq!(
            sim.clock().now_us(),
            from_us,
            "the link comes up with no wait's bound spent"
        );
    }

    /// The first step begins the dial while another thread holds the place of its link, and the
    /// placing of that link meets the place held as well: the read leaves the placing to the holder,
    /// sleeps, and is woken by its let go, whenever that comes, so the link comes up with no
    /// wait's bound spent. CONTROL: a schedule in which the read slept behind the holder with the
    /// placing left. Turned red by a place told its reader at the first step, which finds it held
    /// (`Session::begin_links`), and not as the session is made (`Session::know_dial_reader`):
    /// the holder then has nobody to wake.
    #[test]
    fn a_link_dialled_at_the_first_step_beside_a_holder_of_its_place_comes_up() {
        let slept = Arc::new(AtomicUsize::new(0));
        let seen_slept = slept.clone();
        every_schedule(move |sim| {
            let _node =
                sim.tcp_stand_in(NODE_AT.parse().expect("an address"), 0xb1, CatchAll::None);
            let session = dialling_not_begun(sim);
            sim.spend_idle_waits();
            let engine: &IpEngine = &session;
            let (held, let_go, gone) = (Parker::new(), Parker::new(), Arc::new(Parker::new()));
            let rested = Arc::new(AtomicUsize::new(0));
            scope(|threads| {
                let holding = threads.spawn(|| {
                    engine
                        .holding_the_place_of(0, || {
                            held.unpark();
                            let_go.park();
                        })
                        .expect("the dial role's row is made");
                    gone.unpark();
                });
                held.park();
                SessionDrive::step_once(engine, 0).expect("the first step");
                let left = session.clone();
                let (came, resting) = (gone.clone(), rested.clone());
                sim.beside_idle_wait(
                    move || left.takes.placings_left.load(Ordering::SeqCst) > 0,
                    move || {
                        resting.fetch_add(1, Ordering::SeqCst);
                        came.park();
                    },
                );
                let_go.unpark();
                reads_until_up(sim, engine);
                holding.join();
            });
            seen_slept.fetch_add(rested.load(Ordering::SeqCst), Ordering::SeqCst);
            SessionDrive::close(engine);
        });
        assert!(
            slept.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the read slept behind the held place"
        );
    }

    /// A close of another thread, which holds the place of the link as it lets go of it, beside the
    /// session's first steps: the session is closed, in every order searched. Turned red, by the
    /// assertion of `FaceSite::know_reader`, by a place told its reader at the first step, where the
    /// close holds it.
    #[test]
    fn a_close_beside_the_first_step_ends_the_session() {
        every_schedule(|sim| {
            let _node =
                sim.tcp_stand_in(NODE_AT.parse().expect("an address"), 0xb1, CatchAll::None);
            let session = dialling_not_begun(sim);
            let engine: &IpEngine = &session;
            scope(|threads| {
                let closing = threads.spawn(|| SessionDrive::close(engine));
                for _ in 0..3 {
                    let _ = SessionDrive::read(engine, false);
                }
                closing.join();
            });
            assert!(Session::is_closed(engine), "the session is closed");
        });
    }
}
