// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The send-lock form (`wz_send_lock`): a read task steps the faces under the face's locks and every
//! face shares one send place, so each send made under the session's lock takes the session's send
//! lock before it, as zenoh-pico's sends take their transport's transmit lock, and the session's
//! lock is a lock of its own beside it.

use std::sync::atomic::{AtomicBool, Ordering};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
#[cfg(all(
    feature = "push",
    any(feature = "listen", all(feature = "group", feature = "app-transport"))
))]
use wz_host_test_support::stall::until as eventually;
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::{open, until, CatchAll, Router};

/// A subscriber whose callback does nothing.
fn quiet() -> wz_capi_port::ListenerAsk<wz_capi_port::OrderCallback> {
    wz_capi_port::ListenerAsk::subscriber(
        Locality::Any,
        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
    )
}

/// A read that finds the session's send lock held does not wait for it: it leaves the lock's holder
/// a tell and returns, and the holder takes the tell as it lets go, which wakes the session's
/// reader (I15). The CONTROL is a read that finds the lock free: it takes it and leaves no tell,
/// so its own let go takes none. Turned red by a let go that reads no tell (`SendTell` left out of
/// `SendHeld`), or a read that leaves none (`Session::try_send_for_read`); a read that waits for
/// the lock never returns, its holder being the test's own thread.
#[cfg(all(feature = "std", not(wz_in_place)))]
#[test]
fn a_read_that_finds_the_send_lock_held_is_told_by_its_holder_as_it_lets_go() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    assert_eq!(
        engine.read_beside_the_send_lock(false),
        (true, 0),
        "CONTROL: a read takes the free lock and leaves no tell"
    );
    assert_eq!(
        engine.read_beside_the_send_lock(true),
        (false, 1),
        "the holder takes the tell of the read that found the lock held"
    );
    assert_eq!(
        engine.read_beside_the_send_lock(false),
        (true, 0),
        "no tell is left after it"
    );
}

/// A look at the KeepAlives a read makes between two callbacks, while a send holds the lock the faces
/// share, waits for no send and is made again at once. The CONTROL is a look that finds the lock free,
/// whose next is due with a link's own tick. Turned red by a look that waits for the lock, which never
/// returns, its holder being the test's own thread, or by one put off as if it had looked
/// (`Session::send_keep_alives_due`).
#[cfg(all(feature = "std", wz_keeps_between, wz_send_waits))]
#[test]
fn a_look_at_the_keep_alives_that_finds_the_send_lock_held_is_made_again_at_once() {
    /// About a millisecond, the least a look lies ahead.
    const AT_ONCE_US: u64 = 1_024;
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    assert!(
        engine.keeps_beside_the_send_lock(false) > AT_ONCE_US,
        "CONTROL"
    );
    assert_eq!(engine.keeps_beside_the_send_lock(true), AT_ONCE_US);
    assert!(engine.keeps_beside_the_send_lock(false) > AT_ONCE_US);
}

/// A declaration made on another thread while the test's thread holds the session's send lock
/// waits for it, and the session's own lock is free meanwhile: the holder takes it and lets it go.
/// The test sees the declaring thread stand behind the lock (`is_awaited`) and finds nothing
/// declared. Once the send lock is let go the declaration is made and the router sees it, the
/// CONTROL that the waiting thread was the declaration's. An operation that does not take the send
/// lock before the session's (`Session::live_to_send`) leaves no thread behind the lock, and the
/// wait for one stalls; a send lock that is the session's lock hangs it, the holder's take never
/// made.
#[test]
fn an_operation_waits_for_the_send_lock_and_the_session_lock_stays_free() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    engine
        .declare_entity_on_wire("demo/first", WireKey::literal(), None, quiet())
        .expect("the session declares the first subscriber");
    until(&engine, "the router to see the first subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    SessionDrive::start_read_task(&*engine).expect("a read task");
    let session = &*engine;
    let declared = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let declaring = session.holding_the_send_lock_awaited(|awaited| {
            let declaring = scope.spawn(|| {
                let made = session
                    .declare_entity_on_wire("demo/second", WireKey::literal(), None, quiet())
                    .is_ok();
                declared.store(true, Ordering::SeqCst);
                made
            });
            wz_host_test_support::stall::until(
                "the declaration to wait for the send lock",
                awaited,
            );
            assert!(
                !declared.load(Ordering::SeqCst),
                "the declaration waits for the send lock"
            );
            // The session's lock is taken under the send lock: a send lock that were the
            // session's lock would never let this return.
            let _ = session.services();
            declaring
        });
        assert!(
            declaring.join().expect("the declaring thread ends"),
            "the declaration is made once the send lock is let go"
        );
    });
    wz_host_test_support::stall::until("CONTROL: the router to see the second subscriber", || {
        router.seen(|s| s.declares >= 2)
    });
    SessionDrive::close(&*engine);
}

/// A close made on another thread while a read's step holds the session's send lock, as the read
/// holds it for its KeepAlive where every send ends in its call, waits for the lock before it writes
/// a link's Close: the close and the read's own writes share that lock, and no Close is written
/// beside the read's. The test sees the closing thread stand behind the lock (`is_awaited`) and
/// finds the close not ended; once the lock is let go the close ends, the CONTROL that the waiting
/// thread was the close's. No read task runs: the close would wait for it to stop instead. Turned
/// red by a close that does not take the send lock before the session's (`Session::close`): no
/// thread stands behind the lock, and the wait for one stalls.
#[cfg(all(
    wz_in_place,
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_close_on_another_thread_waits_for_the_send_lock_a_reads_step_holds() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let session = &*engine;
    let closed = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let closing = session.holding_the_send_lock_awaited(|awaited| {
            let closing = scope.spawn(|| {
                SessionDrive::close(session);
                closed.store(true, Ordering::SeqCst);
            });
            wz_host_test_support::stall::until("the close to wait for the send lock", awaited);
            assert!(
                !closed.load(Ordering::SeqCst),
                "the close waits for the send lock a read's step holds"
            );
            closing
        });
        closing.join().expect("the closing thread ends");
    });
    assert!(
        closed.load(Ordering::SeqCst),
        "CONTROL: the close ends once the send lock is let go"
    );
}

/// A read that finds the session ended by its links lets go of the links left standing, and a turn
/// of that walk writes on a link and ends it: it waits for the send lock, which a program's put or
/// its close on another thread may be writing on the same link under, the link keeping no hold of
/// its own in this form. The CONTROL is the walk's end once the lock is let go. Turned red by a walk
/// whose turn does not take the send lock (`Session::read_out_turn`): no thread stands behind the
/// lock, and the wait for one stalls.
#[cfg(all(
    wz_in_place,
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn the_walk_of_the_links_an_ended_session_left_waits_for_the_send_lock() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let session = &*engine;
    let walked = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let walking = session.holding_the_send_lock_awaited(|awaited| {
            let walking = scope.spawn(|| {
                session.end_with_links_and_walk_them();
                walked.store(true, Ordering::SeqCst);
            });
            wz_host_test_support::stall::until("the walk to wait for the send lock", awaited);
            assert!(
                !walked.load(Ordering::SeqCst),
                "the walk waits for the lock a send on the link holds"
            );
            walking
        });
        walking.join().expect("the walking thread ends");
    });
    assert!(
        walked.load(Ordering::SeqCst),
        "CONTROL: the walk ends once the send lock is let go"
    );
}

/// The session's send lock comes before every face's place (`HoldRank::SendLock`): the send lock
/// waited for under a hold of a place fails a debug build's check of the order at once, before
/// the wait, as a send that held a place and waited for the send lock would wait for a holder of
/// that lock that waits for the place. The CONTROL is the same wait under no place, which passes.
/// Turned red by a send lock marked at the rank of the places or at none.
#[cfg(all(debug_assertions, feature = "std"))]
#[test]
#[should_panic(expected = "a lock is waited on under a lock of a later rank")]
fn the_send_lock_waited_for_under_a_faces_place_fails_the_order_check() {
    use wz_runtime_coop::sync::{HoldRank, RankHeld};
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    engine.holding_the_send_lock_awaited(|_| {});
    let place = 0_u8;
    let _place = RankHeld::waited(HoldRank::SendPlace, &place);
    engine.holding_the_send_lock_awaited(|_| {});
}

/// What the links of the session counted is read with the session's send lock held, so no send that
/// holds it finds a face's place held by the reading. The test's thread holds that lock already, and
/// a debug build names the reading's take of it. Turned red by a reading that lends the links with
/// the lock left out (`Session::under_places`), which returns. A session that joins groups takes the
/// lock for their counts as well, so its build shows nothing here.
#[cfg(all(
    debug_assertions,
    feature = "std",
    feature = "transport-stats",
    not(feature = "group")
))]
#[test]
#[should_panic(expected = "the session's send lock is taken again on the thread that holds it")]
fn what_the_links_counted_is_read_under_the_send_lock() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let _control = engine.transport_stats();
    engine.holding_the_send_lock_awaited(|_| engine.transport_stats());
}

/// The links to a peer are counted for a lifecycle query under the send lock, as
/// [`what_the_links_counted_is_read_under_the_send_lock`] has it of their counters, and turned red as
/// it is.
#[cfg(all(debug_assertions, feature = "std", feature = "session-close-ingress"))]
#[test]
#[should_panic(expected = "the session's send lock is taken again on the thread that holds it")]
fn the_links_to_a_peer_are_counted_under_the_send_lock() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let _control = engine.links_with(&[0x0a]);
    engine.holding_the_send_lock_awaited(|_| engine.links_with(&[0x0a]));
}

/// A read stands in the send lock's line for the session's own `PICO_SOCKET_TIMEOUT_MS`, not the
/// build's. The CONTROL is a session that states none, which holds the build's. Turned red by a
/// wait read off the build.
#[cfg(all(feature = "std", wz_in_place))]
#[test]
fn a_reads_turn_at_the_send_lock_is_bounded_by_the_sessions_own_value() {
    use wz_session_core::limits::SessionLimits;
    const NS_PER_MS: u64 = 1_000_000;
    let bounded = |limits: SessionLimits| {
        let sim = super::sim::Sim::new(1);
        let _router = sim.stand_in(CatchAll::None);
        sim.open(sim.config().under(limits)).send_lock_wait_ns()
    };
    let build = SessionLimits::BUILD.pico_socket_timeout_ms();
    assert_eq!(
        bounded(SessionLimits::BUILD),
        build as u64 * NS_PER_MS,
        "CONTROL: a session that states none"
    );
    let mut stated = SessionLimits::BUILD;
    if stated.select_pico_socket_timeout_ms(build + 1).is_err() {
        // A build whose limits are fixed holds its one value.
        return;
    }
    assert_eq!(bounded(stated), (build as u64 + 1) * NS_PER_MS);
}

/// Run `scenario` on a thread of its own to its end: one that a send lock taken again on its own
/// thread, or never let go of, stops is named by the wait (`stall::until`). A panic in the scenario
/// is the test's.
#[cfg(all(
    feature = "push",
    any(feature = "listen", all(feature = "group", feature = "app-transport"))
))]
fn to_its_end(what: &str, scenario: impl FnOnce() + Send + 'static) {
    let runner = std::thread::spawn(scenario);
    eventually(what, || runner.is_finished());
    if let Err(panic) = runner.join() {
        std::panic::resume_unwind(panic);
    }
}

/// Wait for `count`, which the sessions' read tasks raise, to reach `want`, and no more.
#[cfg(all(feature = "push", feature = "listen"))]
fn arrives(what: &str, want: usize, mut count: impl FnMut() -> usize) {
    let came = eventually(what, || Some(count()).filter(|seen| *seen >= want));
    assert_eq!(came, want, "{what}: no more than were sent");
}

/// A client's config (`tests::client_config`) whose lease, whose open and whose puts' wait for room
/// no run outlasts: a host that runs one end late ends no link and drops no put, so what a test of
/// the host's threads counts is what its sessions did. A put's wait is bounded by the lease too.
#[cfg(all(feature = "push", feature = "listen"))]
fn unhurried() -> super::Stated {
    /// An hour: longer than any bound a run of the tests is held to.
    const NO_RUN_MS: u64 = 3_600_000;
    super::client_config().with(|config| {
        let mut config = crate::CoopConfig {
            lease_ms: NO_RUN_MS,
            open_timeout_ms: NO_RUN_MS,
            ..config
        };
        config.tx_queue.wait_before_close_us = NO_RUN_MS * 1_000;
        config
    })
}

/// A listener's read and its program's puts in the send-lock form, over loopback.
#[cfg(all(feature = "push", feature = "listen"))]
mod listener {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;

    use super::super::{config_zid, open_with, Engine};
    use super::{eventually, to_its_end, unhurried};
    use crate::CoopConfig;

    /// How many samples `engine`'s subscriber on `key` heard.
    pub(super) fn counting(engine: &Engine, key: &str) -> Arc<AtomicUsize> {
        let heard = Arc::new(AtomicUsize::new(0));
        let into = heard.clone();
        engine
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        into.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        heard
    }

    /// One put on `key` to the links' peers alone, whatever its outcome.
    fn put(engine: &Engine, key: &str) {
        let _ = engine.publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"v",
            &PublishOptions::put().with_locality(Locality::Remote),
        );
    }

    /// A listener whose program puts without pause takes a peer that dials it, sends that peer its
    /// declarations and the puts, and hears the peer's: the look that places the link the read took
    /// (`begin_handshake`) and the replay a later look carries out each take the
    /// send lock, beside the program's sends that take it before the session's lock. The CONTROL
    /// is each side hearing the other. Turned red, or stopped at its wait, by a path that takes
    /// the send lock again on the thread that holds it (`look` keeping it across the replay's turn it carries out),
    /// or by a hold of it never let go.
    #[test]
    fn a_listener_takes_and_answers_a_peer_while_its_program_puts() {
        to_its_end("a listener taking a peer while its program puts", || {
            let listener = open_with(
                unhurried()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xb1),
                        ..asks
                    })
                    .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
            );
            let endpoint = crate::tests::listened(&listener)
                .pop()
                .expect("one port is bound");
            let heard_by_listener = counting(&listener, "demo/up/**");
            SessionDrive::start_read_task(&*listener).expect("the listener's read task");
            let stop = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !stop.load(Ordering::SeqCst) {
                        put(&listener, "demo/down/a");
                        std::thread::yield_now();
                    }
                });
                let client = open_with(
                    unhurried()
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xb2),
                            ..asks
                        })
                        .dial(vec![endpoint]),
                );
                let heard_by_client = counting(&client, "demo/down/**");
                SessionDrive::start_read_task(&*client).expect("the client's read task");
                eventually("the listener's puts to reach the client", || {
                    heard_by_client.load(Ordering::SeqCst) > 0
                });
                eventually("CONTROL: the client's put to reach the listener", || {
                    put(&client, "demo/up/a");
                    heard_by_listener.load(Ordering::SeqCst) > 0
                });
                stop.store(true, Ordering::SeqCst);
                SessionDrive::close(&*client);
            });
            SessionDrive::close(&*listener);
        });
    }
}

/// The one writer of each link: the program's threads, the read's KeepAlives and its handshakes send
/// on a link under the session's send lock, over loopback. A debug build checks beside what the peer
/// hears that each of them reached the link's transmit state under that one lock
/// (`wz_runtime_coop`'s lockset), whatever order the threads ran in.
#[cfg(all(feature = "push", feature = "listen"))]
mod one_writer {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::KeepAliveConf;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;

    use super::super::{config_zid, open_with, Engine};
    use super::{arrives, eventually, to_its_end, unhurried};
    use crate::CoopConfig;
    use crate::EngineHold;

    /// How often the listener's read owes a silent link a KeepAlive, in milliseconds: how soon one
    /// follows a put, and no bound of a wait.
    const KEEP_ALIVE_MS: u64 = 50;
    /// The bytes of a put: more than one batch, so each leaves as a chain of fragments, whose
    /// numbers follow each other, and no more than the peer puts back together.
    const PAYLOAD: usize = wz_session_core::caps::PICO_FRAG_MAX_BYTES - 1_000;

    /// The payload of put `n` of thread `by`: named in its first bytes and differing from every
    /// other put's throughout, so one mixed with another matches none.
    fn payload(by: u8, n: u8) -> Vec<u8> {
        let seed = usize::from(by) * 31 + usize::from(n) * 7;
        let mut bytes: Vec<u8> = (0..PAYLOAD)
            .map(|at| u8::try_from((at + seed) % 251).unwrap_or(0))
            .collect();
        bytes[0] = by;
        bytes[1] = n;
        bytes
    }

    /// A blocking put of `payload` to the session's peers alone.
    fn put(engine: &Engine, payload: &[u8]) {
        let _ = engine.publish_on_wire_all(
            "demo/one/a",
            &WireKey::literal(),
            payload,
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
    }

    /// The payloads a subscriber heard, in the order it heard them.
    type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

    /// Every payload `engine`'s subscriber heard, in the order it heard them.
    fn hearing(engine: &Engine) -> Heard {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let into = heard.clone();
        engine
            .declare_entity_on_wire(
                "demo/one/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload.to_vec());
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        heard
    }

    /// A listener with its read task, which owes a silent link a KeepAlive every
    /// [`KEEP_ALIVE_MS`], and the endpoint it took.
    fn listener() -> (EngineHold<Engine>, String) {
        let listener = open_with(
            unhurried()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    keep_alive: KeepAliveConf::new(
                        u32::try_from(config.lease_ms / KEEP_ALIVE_MS).unwrap_or(u32::MAX),
                    ),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xe1),
                    ..asks
                })
                .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        );
        let endpoint = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound");
        SessionDrive::start_read_task(&*listener).expect("the listener's read task");
        (listener, endpoint)
    }

    /// The client `zid` that dialled `endpoint`, hearing what is put, with its read task.
    fn client(zid: u8, endpoint: &str) -> (EngineHold<Engine>, Heard) {
        let client = open_with(
            unhurried()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(zid),
                    ..asks
                })
                .dial(vec![endpoint.to_owned()]),
        );
        let heard = hearing(&client);
        SessionDrive::start_read_task(&*client).expect("the client's read task");
        (client, heard)
    }

    /// The puts of several threads and the read's KeepAlives on one link reach the peer whole, each
    /// thread's in its order. The CONTROL is a silence between two rounds of the puts that lasts until
    /// the read has sent KeepAlives after the first. Turned red by a read that sends its KeepAlive
    /// under no lock the puts hold (`DirectSink::sends`): the lockset check fails the first KeepAlive
    /// after a put.
    #[test]
    fn the_puts_of_several_threads_and_the_reads_keep_alives_reach_the_peer_whole() {
        const THREADS: u8 = 3;
        const PUTS: u8 = 20;
        to_its_end("puts of several threads beside keep-alives", || {
            let (listener, endpoint) = listener();
            let (client, heard) = client(0xe2, &endpoint);
            eventually("the listener to hear the client's subscriber", || {
                put(&listener, &payload(0, 0));
                !heard.lock().unwrap().is_empty()
            });
            // Those first puts are thread zero's, and may still arrive among the others.
            let counted = |heard: &[Vec<u8>]| heard.iter().filter(|bytes| bytes[0] != 0).count();
            for round in 0..2 {
                std::thread::scope(|scope| {
                    for by in 1..=THREADS {
                        let listener = &listener;
                        scope.spawn(move || {
                            for n in 0..PUTS {
                                put(listener, &payload(by, round * PUTS + n));
                            }
                        });
                    }
                });
                if round == 0 {
                    let sent = || listener.takes.keep_alives.load(Ordering::SeqCst);
                    let before = sent();
                    // Two: the first may be one the read had begun before the last put.
                    eventually("CONTROL: the read's KeepAlives after the puts", || {
                        sent() >= before + 2
                    });
                }
            }
            let want = 2 * usize::from(THREADS) * usize::from(PUTS);
            arrives("the puts of every thread", want, || {
                counted(&heard.lock().unwrap())
            });
            let heard = heard.lock().unwrap();
            for by in 1..=THREADS {
                let of: Vec<&Vec<u8>> = heard.iter().filter(|bytes| bytes[0] == by).collect();
                let made: Vec<Vec<u8>> = (0..2 * PUTS).map(|n| payload(by, n)).collect();
                assert!(
                    of.iter().copied().eq(made.iter()),
                    "thread {by}'s puts whole and in order, heard {:?}",
                    of.iter().map(|bytes| bytes[1]).collect::<Vec<_>>()
                );
            }
            SessionDrive::close(&*client);
            SessionDrive::close(&*listener);
        });
    }

    /// A client whose peer closes answers with a Close of its own (`loss-close`), which its read
    /// writes on the link its program's puts write on: under the send lock those hold. CONTROL: the
    /// program's put reached the peer, and the client's session ended by the peer's Close. Turned
    /// red by an answer written outside `EventSink::sends`: the lockset check fails it.
    #[test]
    fn the_answer_to_a_peers_close_is_sent_as_the_programs_puts_are() {
        to_its_end("a client's answer to its peer's Close", || {
            let (listener, endpoint) = listener();
            let heard = hearing(&listener);
            let (client, _) = client(0xe3, &endpoint);
            eventually("CONTROL: the peer to hear the client's put", || {
                put(&client, &payload(1, 0));
                !heard.lock().unwrap().is_empty()
            });
            SessionDrive::close(&*listener);
            eventually("CONTROL: the client to read its peer's Close", || {
                SessionDrive::is_closed(&*client)
            });
            SessionDrive::close(&*client);
        });
    }

    /// A link's numbers start where its handshake says, whatever the program puts meanwhile: each
    /// of several clients that dial a listener whose program puts without pause hears the puts from
    /// its first on with none left out, as a frame numbered before the handshake's word, or the word
    /// written over a put's number, is one the client's order drops. CONTROL: each client heard
    /// many. Turned red by a handshake that numbers the link under no lock the puts hold
    /// (`SessionLinkActions::reseed_tx_sn` outside `EventSink::sends`): the lockset check fails the
    /// first put on the link.
    #[test]
    fn a_handshake_numbers_its_link_apart_from_the_puts_beside_it() {
        const CLIENTS: u8 = 4;
        const HEARD: usize = 50;
        to_its_end("clients taken while the program puts", || {
            let (listener, endpoint) = listener();
            let stop = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let mut n = 0_u32;
                    while !stop.load(Ordering::SeqCst) {
                        put(&listener, &n.to_le_bytes());
                        n = n.wrapping_add(1);
                        std::thread::yield_now();
                    }
                });
                for at in 0..CLIENTS {
                    let (client, heard) = client(0xe4 + at, &endpoint);
                    eventually("CONTROL: the client to hear many puts", || {
                        heard.lock().unwrap().len() >= HEARD
                    });
                    let numbers: Vec<u32> = heard
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|bytes| u32::from_le_bytes(bytes[..].try_into().unwrap()))
                        .collect();
                    assert!(
                        numbers
                            .windows(2)
                            .all(|two| two[1] == two[0].wrapping_add(1)),
                        "client {at} heard {numbers:?}"
                    );
                    SessionDrive::close(&*client);
                }
                stop.store(true, Ordering::SeqCst);
            });
            SessionDrive::close(&*listener);
        });
    }
}

/// The KeepAlive of a session whose send lock its program's sends hold, the read task stood for by
/// a thread of the test over the simulated world's links: the lease is counted on the world's
/// clock, and the lock the read waits for is the host's.
#[cfg(all(feature = "push", feature = "listen", wz_in_place))]
mod keep_alive {
    use wz_capi_port::SessionDrive;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::limits::SessionLimits;

    use super::super::sim::{each_seed, Sim, SESSION_HOST};
    use super::eventually;

    /// Sends that hold the send lock one after another with no gap between them, as a program that
    /// puts faster than one slow peer reads, leave the session's idle peer its KeepAlives: the read
    /// a KeepAlive is due in stands in the lock's line, writes nothing beside the send that holds
    /// it, and has it after that send, before the one that asks as it is let go. So a peer whose
    /// lease the sends outlast in all keeps the link. CONTROL: they outlast it. Turned red by a
    /// KeepAlive sent beside the hold (`DirectSink::sends` taking no lock) or by a lock let go of to
    /// whoever takes it next; a read that only tries the lock stands behind no send, and the wait
    /// for it stalls. A build whose limits are fixed bounds the read's stand in the line by a time
    /// of the host's (`Session::send_held_in_turn`), so it is judged where that bound can be stated
    /// past any run.
    #[test]
    fn sends_with_no_gap_between_them_leave_the_idle_peer_its_keep_alives() {
        /// How far the clock moves at a step.
        const STEP_MS: u32 = 100;
        /// An hour: longer than any bound a run of the tests is held to.
        const IN_LINE_MS: usize = 3_600_000;
        let mut limits = SessionLimits::BUILD;
        if limits.select_pico_socket_timeout_ms(IN_LINE_MS).is_err() {
            return;
        }
        let config = super::super::client_config();
        let lease_us = config.lease_ms * 1_000;
        let interval_ms = config.keep_alive.interval_ms(config.lease_ms);
        let sends = config.lease_ms / interval_ms + 1;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            sim.record_writes_from(SESSION_HOST);
            let router = sim.stream_stand_in();
            let session = sim.open_ip(sim.stream_config().under(limits));
            let written = || sim.recorded_writes()[0].len();
            sim.rest(&session);
            // A KeepAlive ends the tick before the first send: the next is due an interval on.
            let before = written();
            sim.steps_with_time(&session, STEP_MS, "a KeepAlive to the peer", || {
                written() > before
            });
            let from = sim.clock().now_us();
            for send in 0..sends {
                let before = written();
                let reading = session.holding_the_send_lock_awaited(|awaited| {
                    sim.advance_ms(interval_ms);
                    let read = session.clone();
                    let reading = std::thread::spawn(move || {
                        SessionDrive::step_once(&*read, 0).expect("the session stands");
                    });
                    eventually("the read to stand in the send lock's line", awaited);
                    assert_eq!(
                        written(),
                        before,
                        "nothing is written beside send {send} (seed {seed:#x})"
                    );
                    reading
                });
                session.holding_the_send_lock_awaited(|_| {
                    assert!(
                        written() > before,
                        "the read has the lock between two sends ({send}, seed {seed:#x})"
                    );
                });
                if let Err(panic) = reading.join() {
                    std::panic::resume_unwind(panic);
                }
                sim.turn();
            }
            assert!(
                sim.clock().now_us() - from > lease_us,
                "CONTROL: the sends outlast the lease (seed {seed:#x})"
            );
            assert!(
                !router.ended() && session.faces_up() == 1,
                "the peer heard the session within its lease (seed {seed:#x})"
            );
        });
    }
}

/// A read beside a put that holds the send lock, in the form whose every send waits in place:
/// the read task stood for by a thread of the test, over the simulated world's links, so the
/// clock that bounds a put's wait is the world's and the lock the read waits for is the host's.
#[cfg(all(
    feature = "queryable",
    feature = "push",
    feature = "listen",
    wz_in_place,
    not(wz_runtime_link_owes)
))]
mod read_beside_a_put {
    use std::cell::Cell;
    use std::rc::Rc;

    use wz_capi_port::SessionDrive;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::qos::CongestionControl;

    use super::super::sim::{each_seed, STAND_IN_AT};
    use super::super::{config_zid, CatchAll, ROUTER_ZID};
    use super::eventually;
    use crate::CoopConfig;

    /// A KeepAlive that falls due while the program's put waits for a peer's room is not sent beside
    /// that put, which holds the send lock, and the read it is due in goes on; it leaves once the put
    /// lets go, and the session's other peer hears from the session within its lease. CONTROL: the put
    /// waited its whole bound. Turned red by a KeepAlive written beside the put (`DirectSink::sends`
    /// taking no lock), or by one refused the lock and not owed; a read that waits for the put
    /// (`sends` waiting where it is asked to try) stalls the wait for its return.
    #[cfg(all(wz_send_lock, feature = "listen", not(wz_runtime_link_owes)))]
    #[test]
    fn a_keep_alive_pushed_back_by_a_put_that_waits_reaches_the_other_peer_within_the_lease() {
        use super::super::sim::{Sim, SESSION_HOST};
        use wz_capi_port::WireKey;
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        /// The peer beside the one at [`STAND_IN_AT`], which reads all along.
        const BESIDE_AT: std::net::SocketAddr = std::net::SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
            7447,
        );
        /// How far the clock moves at a step.
        const STEP_MS: u32 = 100;
        let config = super::super::client_config();
        let lease_us = config.lease_ms * 1_000;
        // The wait the put has on a link held for the session's lease
        // (`SessionLinkActions::blocking_wait_us`).
        let wait_us = config
            .tx_queue
            .wait_before_close_us
            .min(config.keep_alive.lease_left_us(
                config.lease_ms,
                crate::engine::resolve_policy(&config).keep_alive_pace(),
            ));
        each_seed(|seed| {
            let sim = Sim::new(seed);
            sim.record_writes_from(SESSION_HOST);
            let _full = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            // It subscribes to nothing, so the put is not for it and the KeepAlive is all it hears.
            let _beside = sim.tcp_stand_in(BESIDE_AT, 0xc8, CatchAll::None);
            let session = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig {
                        whatami: wz_session_core::WhatAmI::Peer,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xc2),
                        dial_set: crate::DialSet::Every,
                        ..asks
                    })
                    .dial([STAND_IN_AT, BESIDE_AT].map(|at| format!("tcp/{at}"))),
            );
            sim.steps_until(&session, 0, "both links to be up", || {
                session.faces_up() == 2
            });
            sim.rest(&session);
            let written_beside = || sim.recorded_writes()[1].len();
            // A KeepAlive ends the tick before the silence measured: the next is due an interval on.
            let written = written_beside();
            sim.steps_with_time(&session, STEP_MS, "a KeepAlive to the other peer", || {
                written_beside() > written
            });
            let (written, spoke_us) = (written_beside(), sim.clock().now_us());
            sim.advance_ms(lease_us / 3_000);
            sim.withhold_room(STAND_IN_AT);
            let in_wait = Rc::new(Cell::new(None));
            let (read, seen) = (session.clone(), Rc::clone(&in_wait));
            sim.beside_withheld_room(move || {
                let reading = std::thread::spawn(move || {
                    SessionDrive::step_once(&*read, 0).expect("the session stands");
                });
                eventually("the read to return while the put waits", || {
                    reading.is_finished()
                });
                if let Err(panic) = reading.join() {
                    std::panic::resume_unwind(panic);
                }
                seen.set(Some(super::super::sim::recorded_beside()[1].len()));
            });
            let from = sim.clock().now_us();
            let _ = session.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                b"blocking",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            );
            assert_eq!(
                in_wait.get(),
                Some(written),
                "nothing is written beside the put while it waits (seed {seed:#x})"
            );
            assert_eq!(
                sim.clock().now_us() - from,
                wait_us,
                "CONTROL: the put waited its whole bound"
            );
            SessionDrive::step_once(&*session, 0).expect("the session stands");
            assert!(
                written_beside() > written,
                "the other peer is spoken to once the put lets go (seed {seed:#x})"
            );
            let silent_us = sim.clock().now_us() - spoke_us;
            assert!(
                silent_us < lease_us,
                "the other peer heard nothing for {silent_us} us (seed {seed:#x})"
            );
        });
    }

    /// Two sessions whose puts fill each other's stream, each put holding its session's send lock for
    /// the room only the other's read makes, while each session's other peer is owed a KeepAlive: both
    /// reads go on, so each put has its room and neither waits its bound. CONTROL: each put waited for
    /// room, the clock stood, and each KeepAlive reaches its peer once the puts are made. A read that
    /// waits for the send lock to send its KeepAlive stands behind its own session's put, which stands
    /// for the other's read: the wait for the two reads stalls.
    #[cfg(all(
        wz_send_lock,
        feature = "push",
        feature = "listen",
        feature = "query",
        not(wz_runtime_link_owes)
    ))]
    #[test]
    fn two_sessions_whose_puts_fill_each_others_stream_both_go_on_reading_past_a_due_keep_alive() {
        use super::super::sim::IpEngine;
        use super::super::sim::{
            beside_the_next_withheld_room, unbound_streams, Sim, WorldOnThread,
        };
        use std::net::{IpAddr, Ipv4Addr};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        use wz_capi_port::{FilterPlane, SubscriberSink, WireKey};
        use wz_session_core::declare_form::InterestAsk;
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::sink::SampleRef;
        use wz_session_core::WhatAmI;
        /// The most a stream end holds unread, less than a put and more than half of one.
        const WINDOW: usize = 2_048;
        const PAYLOAD: usize = 3_000;
        /// The steps a read makes to empty what its stream holds.
        const STEPS: usize = 16;
        let host = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
        let put = |session: &IpEngine| {
            session.publish_on_wire_all(
                "demo/mutual",
                &WireKey::literal(),
                &[0x5a; PAYLOAD],
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            )
        };
        let interval_ms = super::super::client_config().lease_ms / 3;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            sim.bound_streams(WINDOW);
            sim.record_writes_from(host(2));
            let heard: [Arc<Mutex<Vec<usize>>>; 2] = Default::default();
            let open =
                |last: u8, id: u8, whatami, dial: Vec<String>, heard: &Arc<Mutex<Vec<usize>>>| {
                    let engine = sim.open_ip_on(
                        host(last),
                        super::super::client_config()
                            .with(|config| CoopConfig { whatami, ..config })
                            .asking(|asks| crate::OpenAsks {
                                zid: config_zid(id),
                                dial_set: crate::DialSet::Every,
                                ..asks
                            })
                            .dial(dial)
                            .listen(vec![format!("tcp/{}:0", host(last))]),
                    );
                    let heard = heard.clone();
                    engine
                        .declare_entity_on_wire(
                            "demo/mutual",
                            WireKey::literal(),
                            None,
                            wz_capi_port::ListenerAsk::subscriber(
                                Locality::Any,
                                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                                    heard.lock().unwrap().push(sample.payload.len());
                                }),
                            ),
                        )
                        .expect("the session declares its subscriber");
                    // A peer names its subscribers to one that asks, so a put is sent to the other session
                    // alone.
                    let filter = engine
                        .declare_write_filter(
                            FilterPlane::Subscribers,
                            "demo/mutual",
                            &WireKey::literal(),
                            Some(InterestAsk {
                                mapping_id: 0,
                                suffix: Some("demo/mutual"),
                                aggregate: false,
                            }),
                            Locality::Remote,
                            None,
                        )
                        .expect("the session asks for the subscribers")
                        .id;
                    (engine, filter)
                };
            let (a, a_filter) = open(2, 0xa1, WhatAmI::Peer, Vec::new(), &heard[0]);
            let a_at = crate::tests::listened(&a).pop().expect("one port is bound");
            let a_turned = sim.beside(&a);
            let _d = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let (b, b_filter) = open(
                3,
                0xb2,
                WhatAmI::Client,
                vec![a_at.clone(), format!("tcp/{STAND_IN_AT}")],
                &heard[1],
            );
            let b_turned = sim.beside(&b);
            sim.turns_until("the two to hold their face", || a.faces_up() == 1);
            let _c = sim.tcp_stand_in_dialling(
                host(9),
                a_at.trim_start_matches("tcp/").parse().expect("an address"),
                0xd4,
                WhatAmI::Client,
            );
            sim.turns_until("each to hold both of its faces", || {
                a.faces_up() == 2 && b.faces_up() == 2
            });
            // Past a tick no session spoke in, so the next tick of every link ends silent.
            let silent_at = sim.clock().now_us() + 3 * interval_ms * 1_000;
            sim.turns_with_time(100, "each link to be silent for a tick", || {
                sim.clock().now_us() >= silent_at
            });
            // Stepped from here on by the threads that stand for their read tasks alone.
            drop((a_turned, b_turned));
            sim.advance_ms(interval_ms);
            assert_eq!(
                [(&a, a_filter), (&b, b_filter)].map(|(session, filter)| (
                    session.faces_up(),
                    session.write_filter_active(filter)
                )),
                [(2, false); 2],
                "CONTROL: each holds both faces and knows the other's subscriber (seed {seed:#x})"
            );
            let written_beside = {
                let sim = &sim;
                move || sim.recorded_writes()[1].len()
            };
            let written = written_beside();

            let went_on = Arc::new(AtomicBool::new(false));
            let others = Arc::new(AtomicBool::new(false));
            let (returned, sent) = (Arc::clone(&went_on), Arc::clone(&others));
            let (read_a, read_b) = (a.clone(), b.clone());
            // On a thread of its own, joined before a's wait goes on, as a program's second thread
            // puts: b's put waits for its send lock under none of the locks a's put holds.
            let world = sim.world_net();
            sim.beside_withheld_room(move || {
                let second = std::thread::spawn(move || {
                    let _world = WorldOnThread::enter(world);
                    let putting = read_b.clone();
                    beside_the_next_withheld_room(move || {
                        let reads = [read_a, read_b].map(|session| {
                            std::thread::spawn(move || {
                                for _ in 0..STEPS {
                                    SessionDrive::step_once(&*session, 0)
                                        .expect("the session stands");
                                }
                            })
                        });
                        eventually("the two reads to return while the puts wait", || {
                            reads.iter().all(|read| read.is_finished())
                        });
                        for read in reads {
                            if let Err(panic) = read.join() {
                                std::panic::resume_unwind(panic);
                            }
                        }
                        // The stand-ins are sent the puts too and read nothing while a put
                        // waits: their streams take the rest once the two reads returned.
                        unbound_streams();
                        returned.store(true, Ordering::SeqCst);
                    });
                    sent.store(put(&putting).is_ok(), Ordering::SeqCst);
                });
                if let Err(panic) = second.join() {
                    std::panic::resume_unwind(panic);
                }
            });
            let from = sim.clock().now_us();
            let made = put(&a);
            let waited_us = sim.clock().now_us() - from;
            assert_eq!(
                (went_on.load(Ordering::SeqCst), waited_us),
                (true, 0),
                "whether the reads ran while both puts waited, and what the puts waited of their \
                 bound (seed {seed:#x})"
            );
            assert!(
                others.load(Ordering::SeqCst) && made.is_ok(),
                "each put is sent (seed {seed:#x})"
            );
            for _ in 0..STEPS {
                SessionDrive::step_once(&*a, 0).expect("a stands");
                SessionDrive::step_once(&*b, 0).expect("b stands");
            }
            for (at, heard) in heard.iter().enumerate() {
                assert_eq!(
                    *heard.lock().unwrap(),
                    [PAYLOAD],
                    "session {at} hears the other's put whole (seed {seed:#x})"
                );
            }
            assert!(
                written_beside() > written,
                "a's other peer is spoken to (seed {seed:#x})"
            );
        });
    }
}

/// Group members' reads and their programs' puts in the send-lock form, over an in-memory group.
#[cfg(all(feature = "push", feature = "group", feature = "app-transport"))]
mod group {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;

    use super::super::group_stack::{member_config, open_member, Engine, Network, GROUP};
    use super::{eventually, to_its_end};

    /// How many samples `engine`'s subscriber on `key` heard.
    fn counting(engine: &Engine, key: &str) -> Arc<AtomicUsize> {
        let heard = Arc::new(AtomicUsize::new(0));
        let into = heard.clone();
        engine
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        into.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the member declares the subscriber");
        heard
    }

    /// One put on `key` to the group alone, whatever its outcome.
    fn put(engine: &Engine, key: &str) {
        let _ = engine.publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"v",
            &PublishOptions::put().with_locality(Locality::Remote),
        );
    }

    /// A member whose program puts without pause learns a member that joins after it, answers its
    /// JOIN and is heard by it, and hears it: the group's read (`Session::group_turn`), its answer to a
    /// member (`answer_member`) and every send on the group's row (`Session::group_row_place`)
    /// take the send lock beside the program's sends. The CONTROL is each member hearing the
    /// other. Turned red, or stopped at its wait, by a path that takes the send lock again on
    /// the thread that holds it, or by a hold of it never let go.
    #[test]
    fn a_member_answers_a_joining_member_while_its_program_puts() {
        to_its_end("a member answering a join while its program puts", || {
            let network = Arc::new(Network::default());
            let first = open_member(&network, 1, member_config(1, GROUP)).expect("the first joins");
            let heard_by_first = counting(&first, "demo/two/**");
            SessionDrive::start_read_task(&*first).expect("the first's read task");
            let stop = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !stop.load(Ordering::SeqCst) {
                        put(&first, "demo/one/a");
                        std::thread::yield_now();
                    }
                });
                let second =
                    open_member(&network, 2, member_config(2, GROUP)).expect("the second joins");
                let heard_by_second = counting(&second, "demo/one/**");
                SessionDrive::start_read_task(&*second).expect("the second's read task");
                eventually("the first's puts to reach the second", || {
                    heard_by_second.load(Ordering::SeqCst) > 0
                });
                eventually("CONTROL: the second's put to reach the first", || {
                    put(&second, "demo/two/a");
                    heard_by_first.load(Ordering::SeqCst) > 0
                });
                stop.store(true, Ordering::SeqCst);
                SessionDrive::close(&*second);
            });
            SessionDrive::close(&*first);
        });
    }
}

/// A publisher's bare puts sent as the take of its first kept them, with the send lock alone held
/// (`Session::put_on_faces`), beside what else takes that lock on other threads.
#[cfg(all(feature = "push", feature = "listen"))]
mod prepared {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{FilterId, FilteredPut, FilteredWrite, KeyHold, SessionDrive, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::publish_options::{PlainPutParams, PublishOptions};
    use wz_session_core::qos::CongestionControl;

    use wz_session_core::WhatAmI;

    use super::super::plain_put::{prepared, way_sent_by, way_with};
    use super::super::sim::{each_seed, room_again, Sim, STAND_IN_AT};
    use super::super::DoorPut;
    use super::super::{config_zid, open, open_with, until, way_on_host, CatchAll, Engine, Router};
    use super::listener::counting;
    use super::{arrives, eventually, quiet, to_its_end, unhurried};
    use crate::{CoopConfig, EngineHold};

    /// How many bare puts each thread makes.
    const PUTS: usize = 300;

    /// A plain way that waits for room, so no put of a test is dropped for it.
    fn blocking() -> PlainPutParams {
        PublishOptions::put()
            .with_congestion_control(CongestionControl::Block)
            .plain_put_params()
            .expect("a plain put")
    }

    /// A bare write that rides as `params` say.
    fn bare(params: &PlainPutParams) -> FilteredWrite<'static> {
        FilteredWrite::Bare(
            crate::tests::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
                params,
            )),
            wz_session_core::publish_options::WriteOwn::NONE,
        )
    }

    /// A publisher's way on the declared key `key` under `demo/`, its filter opened by what the
    /// peer declares of itself: the declaration's hold and the filter.
    fn another_way(engine: &Engine, key: &str, params: PlainPutParams) -> (KeyHold, FilterId) {
        way_with(engine, key, params, |filter| {
            until(engine, "the peer's subscriber to open the filter", || {
                !engine.write_filter_active(filter)
            });
        })
    }

    /// A peer that listens on TCP loopback and counts what its subscriber on `demo/**` hears, and
    /// a client session that dials it: a stream link takes every byte the session hands it and
    /// loses none, so a put that never arrives was lost in the session. A datagram link loses
    /// what its receiver's socket has no room for (`tests::udp_loss`), which no count of the
    /// session's could tell from a put the session lost.
    fn over_tcp() -> (EngineHold<Engine>, Arc<AtomicUsize>, EngineHold<Engine>) {
        let listener = open_with(
            unhurried()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        );
        let endpoint = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound");
        let heard = counting(&listener, "demo/**");
        SessionDrive::start_read_task(&*listener).expect("the listener's read task");
        let engine = open_with(
            unhurried()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc2),
                    ..asks
                })
                .dial(vec![endpoint]),
        );
        (listener, heard, engine)
    }

    /// The bare puts of two publishers, each publisher's on a thread of its own, all reach the
    /// peer, and some of them as their take prepared them: a prepared put and a take beside it
    /// hold the send lock in turn. Turned red, or stopped at its wait, by a prepared put that
    /// sends with no hold of the send lock while another send holds it (a push lost or a link's
    /// frame broken), by one that keeps the lock, or by none sent as prepared.
    #[test]
    fn the_bare_puts_of_two_publishers_on_two_threads_each_reach_the_peer() {
        to_its_end("two publishers putting on two threads", || {
            let (listener, heard, engine) = over_tcp();
            let params = blocking();
            let (_first_hold, first) = another_way(&engine, "demo/a", params);
            let (_second_hold, second) = another_way(&engine, "demo/b", params);
            SessionDrive::start_read_task(&*engine).expect("a read task");
            let (before, ready) = (heard.load(Ordering::SeqCst), prepared(&engine));
            std::thread::scope(|scope| {
                for filter in [first, second] {
                    let engine = &engine;
                    scope.spawn(move || {
                        for _ in 0..PUTS {
                            assert_eq!(
                                engine.put_as_door(filter, b"v", bare(&params)),
                                FilteredPut::Sent(Ok(0))
                            );
                        }
                    });
                }
            });
            arrives("every put to reach the peer", before + 2 * PUTS, || {
                heard.load(Ordering::SeqCst)
            });
            assert!(
                prepared(&engine) > ready,
                "puts beside another publisher's are sent as prepared"
            );
            SessionDrive::close(&*engine);
            SessionDrive::close(&*listener);
        });
    }

    /// A bare put whose payload is a chain of fragments, sent as prepared, to a peer whose stream
    /// takes the chain's first batch and has no room for the rest until the put waits for it: the
    /// put goes on with its chain as soon as the peer reads again, spends none of its wait
    /// (`wait_before_close`), and the peer hears it whole. The put's first pass
    /// (`Session::put_by_passes`) cuts the chain on the full link, which keeps it for the name that
    /// pass sent under, and the passes after it go on with the chain under that name. The CONTROL is
    /// the one write cut short of the chain, and the put sent as prepared. Turned red by those passes
    /// naming a sender of their own (`Session::fan_out_unheld`): the link refuses every sender
    /// behind a chain kept for a name no send brings back, so the put waits its whole
    /// `wait_before_close`.
    #[test]
    fn a_chain_cut_on_a_full_link_goes_on_under_its_name() {
        /// Over three batches of the test's links (`client_config`'s `batch_size`).
        const CHAIN_BYTES: usize = 3000;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stream_stand_in();
            let engine = sim.open_ip(sim.stream_config());
            let params = blocking();
            let (_hold, filter) = way_sent_by(&sim, &engine, &router, "demo/a", params);
            let put = || engine.put_as_door(filter, &[0x5a; CHAIN_BYTES], bare(&params));
            // The first keeps those after it.
            for _ in 0..2 {
                assert_eq!(put(), FilteredPut::Sent(Ok(0)));
            }
            sim.reads_until(&engine, "the router to hear the first two puts", || {
                router.seen(|s| s.pushes) == 2
            });
            let ready = prepared(&engine);
            sim.cut_the_next_write(STAND_IN_AT, usize::MAX);
            sim.beside_withheld_room(|| room_again(STAND_IN_AT));
            let from = sim.clock().now_us();
            assert_eq!(put(), FilteredPut::Sent(Ok(0)));
            assert_eq!(
                sim.clock().now_us() - from,
                0,
                "what the put spent of its wait once its peer reads (seed {seed:#x})"
            );
            assert!(
                matches!(sim.cut_writes()[..], [(offered, took)] if offered == took && took < CHAIN_BYTES),
                "CONTROL: the link was full behind a part of the chain: {:?} (seed {seed:#x})",
                sim.cut_writes()
            );
            assert_eq!(
                prepared(&engine) - ready,
                1,
                "CONTROL: the put is sent as prepared (seed {seed:#x})"
            );
            sim.reads_until(&engine, "the router to hear the chain", || {
                router.seen(|s| s.pushes) == 3
            });
        });
    }

    /// A publisher's bare puts, while another thread declares and undeclares a subscriber on
    /// another key, all reach the peer: each of those holds moves the session's subscribers a
    /// plan stands on and forgets what was prepared, under the send lock, so a put is sent as
    /// prepared before such a hold or by a take after it. The CONTROL is the other thread having
    /// declared while the puts were made. Turned red, or stopped at its wait, by a prepared put
    /// read while such a hold writes its slot and sent from words of two takes (a push lost or
    /// malformed).
    #[test]
    fn the_bare_puts_beside_declarations_that_move_their_plan_each_reach_the_peer() {
        to_its_end("puts beside declarations that move their plan", || {
            let (listener, heard, engine) = over_tcp();
            let params = blocking();
            let (_hold, filter) = another_way(&engine, "demo/x", params);
            SessionDrive::start_read_task(&*engine).expect("a read task");
            let before = heard.load(Ordering::SeqCst);
            let (stop, declared) = (AtomicBool::new(false), AtomicUsize::new(0));
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !stop.load(Ordering::SeqCst) {
                        let id = engine
                            .declare_entity_on_wire("other/y", WireKey::literal(), None, quiet())
                            .expect("the session declares the subscriber")
                            .id;
                        engine.undeclare_entity(id);
                        declared.fetch_add(1, Ordering::SeqCst);
                    }
                });
                eventually("CONTROL: the other thread to declare", || {
                    declared.load(Ordering::SeqCst) > 0
                });
                for _ in 0..PUTS {
                    assert_eq!(
                        engine.put_as_door(filter, b"v", bare(&params)),
                        FilteredPut::Sent(Ok(0))
                    );
                }
                stop.store(true, Ordering::SeqCst);
            });
            arrives("every put to reach the peer", before + PUTS, || {
                heard.load(Ordering::SeqCst)
            });
            SessionDrive::close(&*engine);
            SessionDrive::close(&*listener);
        });
    }

    /// A close made while a publisher's bare puts are sent as prepared ends, and so does the
    /// thread that puts: a put after it is sent nowhere, answered as on a closed session. Turned
    /// red, or stopped at its wait, by a prepared put that holds the send lock across the close
    /// or sends on a link the close ended, or by a put of a closed session that reports a send.
    #[test]
    fn a_close_beside_bare_puts_sent_as_prepared_ends_them() {
        to_its_end("a close beside prepared puts", || {
            let router = Router::start(CatchAll::None);
            let engine = open(&router);
            let params = blocking();
            let (_hold, filter) = way_on_host(&engine, &router, "demo/x", params);
            SessionDrive::start_read_task(&*engine).expect("a read task");
            let ready = prepared(&engine);
            let closed = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !closed.load(Ordering::SeqCst) {
                        let _ = engine.put_as_door(filter, b"v", bare(&params));
                    }
                });
                eventually("puts to be sent as prepared", || prepared(&engine) > ready);
                SessionDrive::close(&*engine);
                closed.store(true, Ordering::SeqCst);
            });
            let after = prepared(&engine);
            assert!(
                !matches!(
                    engine.put_as_door(filter, b"v", bare(&params)),
                    FilteredPut::Sent(Ok(sent)) if sent > 0
                ),
                "a put of a closed session reaches no one"
            );
            assert_eq!(prepared(&engine), after, "and is not sent as prepared");
        });
    }
}

/// A get's request that waits for its link's room in the send-lock form, in the simulated world.
#[cfg(all(feature = "listen", feature = "query"))]
mod request_room {
    use wz_runtime_coop::ClockSource;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::TxQueueConf;

    use super::super::get::{ask, remote_get};
    use super::super::sim::{each_seed, Sim, STAND_IN_AT};
    use super::super::{config_zid, CatchAll, ROUTER_ZID};
    use crate::CoopConfig;

    /// A blocking message's whole wait for room, in microseconds.
    const CLOSE_WAIT_US: u64 = 2_000_000;
    /// The window of a message nothing of which leaves, shorter than the whole wait.
    const NO_PROGRESS_US: u64 = 500_000;
    /// How far into the request's wait the peer reads one write: within the window.
    const READS_AT_US: u64 = 300_000;
    /// A value whose request leaves as a chain of fragments longer than a lane of two batches.
    static CHAIN: [u8; 8_000] = [b'c'; 8_000];

    /// A blocking get whose request leaves as a chain, its link's peer reading nothing but one
    /// write inside the no-progress window, is refused a whole window after that write and not
    /// before, and before its whole wait is spent: a fragment of it left, as a put's chain that
    /// goes on gives the put its window back. CONTROL: the peer read its write within the get's
    /// wait. Turned red by a request whose wait is not told what its face's link made of it
    /// (`SendWait::answered`, `Session::legs_after_take`), which ends at the window counted from
    /// its first wait.
    #[test]
    fn a_blocking_gets_chain_that_goes_on_is_refused_a_window_after_it() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let asker = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig {
                        tx_queue: TxQueueConf {
                            sizes: [2; wz_session_core::qos::Priority::NUM],
                            batching: false,
                            wait_before_close_us: CLOSE_WAIT_US,
                            no_progress_us: Some(NO_PROGRESS_US),
                            expiry_keeps_session: true,
                            ..TxQueueConf::pico_of_snapshot(
                                &SessionPolicy::defaults(),
                                &wz_session_core::limits::SessionLimits::BUILD,
                            )
                        },
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xba),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            sim.rest(&asker);
            sim.withhold_room(STAND_IN_AT);
            let clock = sim.clock();
            let started = clock.now_us();
            sim.room_for_one_write_at(STAND_IN_AT, started + READS_AT_US);
            let blocking = remote_get()
                .with_congestion_control(CongestionControl::Block)
                .with_payload_lent(&CHAIN);
            let (asked, leg) = ask(&asker, "demo/room/q", &blocking, None);
            let took_us = clock.now_us() - started;
            assert_eq!(
                sim.rooms_on_the_clock(),
                0,
                "CONTROL: the peer read a write within the get's wait (seed {seed:#x})"
            );
            assert!(
                asked.is_err(),
                "the get whose link had no room is refused: {asked:?} (seed {seed:#x})"
            );
            assert!(
                leg.lock().unwrap().ended,
                "the refused get ended before it returned (seed {seed:#x})"
            );
            assert!(
                took_us >= READS_AT_US + NO_PROGRESS_US,
                "refused after {took_us} us, less than a window after its chain went on at \
                 {READS_AT_US} us (seed {seed:#x})"
            );
            assert!(
                took_us < CLOSE_WAIT_US,
                "refused after {took_us} us, its whole wait (seed {seed:#x})"
            );
        });
    }
}

/// A peer's Pushes of one publisher read by the listener's read task beside its program's calls in
/// the send-lock form: handed as a run where the build names `push-runs` (`engine::push::repeats`),
/// each read alone where it does not.
#[cfg(all(feature = "push", feature = "listen"))]
mod runs {
    use std::sync::atomic::Ordering;
    #[cfg(wz_push_runs)]
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    #[cfg(wz_push_runs)]
    use std::sync::Arc;

    use wz_capi_port::{BatchStep, SessionDrive, WireKey};
    #[cfg(wz_push_runs)]
    use wz_capi_port::{EntityRow, ListenerAsk, SubscriberSink};
    #[cfg(wz_push_runs)]
    use wz_runtime_coop::sync::{HoldRank, RankHeld};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    #[cfg(wz_push_runs)]
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;

    use super::super::{config_zid, open_with, Engine};
    use super::listener::counting;
    use super::{arrives, eventually, to_its_end, unhurried};
    use crate::{CoopConfig, EngineHold};

    /// How many puts the client writes in one batch window: many frames of the test's links
    /// (`client_config`'s `batch_size`).
    const PUTS: usize = 600;

    /// One put of eight bytes on `key` to the links' peers alone, waiting for room.
    fn put(engine: &Engine, key: &str) {
        let _ = engine.publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"12345678",
            &PublishOptions::put()
                .with_congestion_control(CongestionControl::Block)
                .with_locality(Locality::Remote),
        );
    }

    /// How many times `engine`'s session lock was taken since the open.
    fn takes(engine: &Engine) -> usize {
        engine.takes.core.load(Ordering::SeqCst)
    }

    /// A peer that listens on TCP loopback, its read task not yet started.
    fn listener() -> EngineHold<Engine> {
        open_with(
            unhurried()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xd1),
                    ..asks
                })
                .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        )
    }

    /// A client that dials `listener`, both read by their read tasks, once a put of the client's
    /// reached the listener: the declarations the listener made before are the client's by then.
    fn client_of(listener: &Engine) -> EngineHold<Engine> {
        let endpoint = crate::tests::listened(listener)
            .pop()
            .expect("one port is bound");
        let ready = counting(listener, "demo/ready");
        SessionDrive::start_read_task(listener).expect("the listener's read task");
        let client = open_with(
            unhurried()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xd2),
                    ..asks
                })
                .dial(vec![endpoint]),
        );
        SessionDrive::start_read_task(&*client).expect("the client's read task");
        eventually(
            "CONTROL: a put of the client's to reach the listener",
            || {
                put(&client, "demo/ready");
                ready.load(Ordering::SeqCst) > 0
            },
        );
        client
    }

    /// `puts` puts on `key` written in one batch window of `client`'s one link.
    fn batch(client: &Engine, key: &str, puts: usize) {
        assert_eq!(
            client.batch_all(BatchStep::Start),
            1,
            "CONTROL: the client's link opens a window"
        );
        for _ in 0..puts {
            put(client, key);
        }
        assert_eq!(
            client.batch_all(BatchStep::Stop),
            1,
            "CONTROL: the window is written as it closes"
        );
    }

    /// The puts of one publisher written in one batch window reach the listener's one subscriber.
    /// Where the build hands runs, its read takes the session's lock about once a frame, not once a
    /// put: each frame's Pushes after the first are the run of the one its read kept, begun once
    /// with no lock (`Session::begin_repeat`). Where it does not (no `push-runs`), each Push is
    /// pinned and called by a walk of its own (`Session::call_pinned`). The CONTROL is every put
    /// heard once. Turned red by a build that names `push-runs` and hands no run, whose read takes
    /// the lock for each Push, or by one that does not name it and hands a Push in a run.
    #[test]
    fn a_batch_of_one_publishers_puts_is_read_as_runs_where_the_build_names_them() {
        to_its_end("a batch of one publisher's puts", || {
            let listener = listener();
            let heard = counting(&listener, "demo/run");
            let client = client_of(&listener);
            let (before, took, walks) = (
                heard.load(Ordering::SeqCst),
                takes(&listener),
                listener.takes.hand_outs.load(Ordering::SeqCst),
            );
            batch(&client, "demo/run", PUTS);
            arrives("every put of the batch", before + PUTS, || {
                heard.load(Ordering::SeqCst)
            });
            let took = takes(&listener) - took;
            let walks = listener.takes.hand_outs.load(Ordering::SeqCst) - walks;
            if cfg!(wz_push_runs) {
                assert!(
                    took < PUTS / 4,
                    "the listener's read took the session's lock {took} times for {PUTS} puts"
                );
            } else {
                assert!(
                    walks >= PUTS,
                    "a build without runs walked {walks} times for {PUTS} puts"
                );
            }
            SessionDrive::close(&*client);
            SessionDrive::close(&*listener);
        });
    }

    /// Declare on `listener` a subscriber of `demo/run` whose callback is `call`.
    #[cfg(wz_push_runs)]
    fn declare_run(
        listener: &Engine,
        call: impl Fn(&SampleRef<'_>) + Send + Sync + 'static,
    ) -> EntityRow {
        listener
            .declare_entity_on_wire(
                "demo/run",
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(Locality::Any, SubscriberSink::shared(call)),
            )
            .expect("the listener declares the subscriber")
            .id
    }

    /// Whether the calling thread holds no lock past a face's read slot: neither the session's send
    /// lock nor its lock, which a callback's own put and undeclaration wait for.
    #[cfg(wz_push_runs)]
    fn holds_no_send_or_session_lock() -> bool {
        !RankHeld::later_held(HoldRank::ReadSlot)
    }

    /// An undeclaration made on another thread while a run's call of the subscriber is open waits
    /// for that call, with the session's send lock and its lock free meanwhile (a put by options,
    /// which takes both, and a take of the session's lock end), and once it returned the run calls
    /// the subscriber no more, though the rest of its Pushes arrive. The callback holds neither
    /// lock. The CONTROL is the call held open being a run's (the Pushes handed as repeats moved
    /// at it). Turned red by an undeclaration that returns while the call runs, by one that waits
    /// with a lock held (the put stalls), or by a run that calls a row after the count of the rows
    /// moved (`Session::begin_repeat`).
    #[cfg(wz_push_runs)]
    #[test]
    fn an_undeclaration_beside_a_runs_open_call_waits_with_both_locks_free() {
        /// The call the callback holds open.
        const AT: usize = 20;
        to_its_end("an undeclaration beside a run's open call", || {
            let listener = listener();
            let (calls, last_repeats) =
                (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
            let (inside, gate, gone) = (
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(true)),
                Arc::new(AtomicBool::new(false)),
            );
            let (late, unranked, a_run) = (
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(false)),
            );
            let session = EngineHold::downgrade(&listener);
            let id = {
                let (calls, last_repeats, inside, gate, gone, late, unranked, a_run) = (
                    calls.clone(),
                    last_repeats.clone(),
                    inside.clone(),
                    gate.clone(),
                    gone.clone(),
                    late.clone(),
                    unranked.clone(),
                    a_run.clone(),
                );
                declare_run(&listener, move |_: &SampleRef<'_>| {
                    if !holds_no_send_or_session_lock() {
                        unranked.store(true, Ordering::SeqCst);
                    }
                    if gone.load(Ordering::SeqCst) {
                        late.fetch_add(1, Ordering::SeqCst);
                    }
                    let Some(engine) = session.upgrade() else {
                        return;
                    };
                    let repeats = engine.takes.repeats.load(Ordering::SeqCst);
                    let before = last_repeats.swap(repeats, Ordering::SeqCst);
                    if calls.fetch_add(1, Ordering::SeqCst) + 1 == AT {
                        a_run.store(repeats > before, Ordering::SeqCst);
                        inside.store(true, Ordering::SeqCst);
                        eventually("the test to let the open call return", || {
                            !gate.load(Ordering::SeqCst)
                        });
                    }
                })
            };
            let ended = counting(&listener, "demo/end");
            let client = client_of(&listener);
            batch(&client, "demo/run", PUTS);
            eventually("the call the callback holds open", || {
                inside.load(Ordering::SeqCst)
            });
            let returned = AtomicBool::new(false);
            // Judged once the call returned: a verdict before it would leave the read in the call.
            let waited = std::thread::scope(|scope| {
                let undeclaring = scope.spawn(|| {
                    let _ = listener.undeclare_entity(id);
                    returned.store(true, Ordering::SeqCst);
                });
                eventually("the undeclaration to take the row out of its table", || {
                    listener.lets_a_row_go() || returned.load(Ordering::SeqCst)
                });
                put(&listener, "demo/back");
                let _ = listener.services();
                let waited = listener.lets_a_row_go() && !returned.load(Ordering::SeqCst);
                gate.store(false, Ordering::SeqCst);
                undeclaring.join().expect("the undeclaring thread ends");
                waited
            });
            assert!(
                a_run.load(Ordering::SeqCst),
                "CONTROL: the call held open is a run's"
            );
            assert!(waited, "the undeclaration waits for the run's open call");
            gone.store(true, Ordering::SeqCst);
            batch(&client, "demo/run", 20);
            put(&client, "demo/end");
            arrives("the put after the run's Pushes", 1, || {
                ended.load(Ordering::SeqCst)
            });
            assert_eq!(
                late.load(Ordering::SeqCst),
                0,
                "a call after the undeclaration returned"
            );
            assert!(
                !unranked.load(Ordering::SeqCst),
                "a run's callback holds no lock past its face's read slot"
            );
            SessionDrive::close(&*client);
            SessionDrive::close(&*listener);
        });
    }

    /// A put made by a run's callback, on the session that reads the run, takes the session's send
    /// lock and then its lock from under the face's read slot alone, in the order every send takes
    /// them, and reaches the peer, while the run goes on: every Push of the batch is heard. The
    /// CONTROL is the Pushes handed as repeats having moved, and the peer hearing the callbacks'
    /// puts. Turned red by a run's call held under the session's lock or its send lock: the
    /// callback finds a later lock held, and a debug build fails its put's wait at once
    /// (`RankHeld::waited`).
    #[cfg(wz_push_runs)]
    #[test]
    fn a_put_from_a_runs_call_takes_the_send_lock_under_the_read_slot_alone() {
        /// Every how many calls the callback puts.
        const EVERY: usize = 10;
        to_its_end("a put from a run's call", || {
            let listener = listener();
            let (calls, unranked) = (
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicBool::new(false)),
            );
            let session = EngineHold::downgrade(&listener);
            {
                let (calls, unranked) = (calls.clone(), unranked.clone());
                declare_run(&listener, move |_: &SampleRef<'_>| {
                    if !holds_no_send_or_session_lock() {
                        unranked.store(true, Ordering::SeqCst);
                    }
                    if (calls.fetch_add(1, Ordering::SeqCst) + 1) % EVERY == 0 {
                        if let Some(engine) = session.upgrade() {
                            put(&engine, "demo/back");
                        }
                    }
                });
            }
            let client = client_of(&listener);
            let back = counting(&client, "demo/back");
            eventually(
                "CONTROL: a put of the listener's to reach the client",
                || {
                    put(&listener, "demo/back");
                    back.load(Ordering::SeqCst) > 0
                },
            );
            let (before, heard_back) = (
                listener.takes.repeats.load(Ordering::SeqCst),
                back.load(Ordering::SeqCst),
            );
            batch(&client, "demo/run", PUTS);
            arrives("every put of the batch", PUTS, || {
                calls.load(Ordering::SeqCst)
            });
            eventually("CONTROL: the callbacks' puts to reach the client", || {
                back.load(Ordering::SeqCst) > heard_back
            });
            assert!(
                listener.takes.repeats.load(Ordering::SeqCst) > before,
                "CONTROL: the batch was handed as runs"
            );
            assert!(
                !unranked.load(Ordering::SeqCst),
                "a run's callback holds no lock past its face's read slot"
            );
            SessionDrive::close(&*client);
            SessionDrive::close(&*listener);
        });
    }
}
