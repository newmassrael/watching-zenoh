// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The send-lock form (`wz_send_lock`): a read task steps the faces under the face's locks and every
//! face shares one send place, so each send made under the session's lock takes the session's send
//! lock before it, as zenoh-pico's sends take their transport's transmit lock, and the session's
//! lock is a lock of its own beside it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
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

/// A declaration made on another thread while the test's thread holds the session's send lock
/// waits for it, and the session's own lock is free meanwhile: the holder takes it and lets it go.
/// Once the send lock is let go the declaration is made and the router sees it, the CONTROL that
/// the waiting thread was the declaration's. Turned red by an operation that does not take the
/// send lock before the session's (`Session::live_to_send`), whose declaration is made while the
/// lock is held; a send lock that is the session's lock hangs it, the holder's take never made.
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
        let declaring = session.holding_the_send_lock(|| {
            let declaring = scope.spawn(|| {
                let made = session
                    .declare_entity_on_wire("demo/second", WireKey::literal(), None, quiet())
                    .is_ok();
                declared.store(true, Ordering::SeqCst);
                made
            });
            std::thread::sleep(Duration::from_millis(300));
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
    let deadline = Instant::now() + Duration::from_secs(5);
    while !router.seen(|s| s.declares >= 2) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for CONTROL: the router to see the second subscriber"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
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
    engine.holding_the_send_lock(|| {});
    let _place = RankHeld::waited(HoldRank::SendPlace);
    engine.holding_the_send_lock(|| {});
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

/// How long a scenario of the send-lock form may run before the test calls it stalled: a guard
/// against a send lock taken again on its own thread or never let go, never a verdict of speed.
#[cfg(all(
    feature = "push",
    any(feature = "listen", all(feature = "group", feature = "app-transport"))
))]
const STALL: Duration = Duration::from_secs(30);

/// Run `scenario` on a thread of its own and wait for it at most [`STALL`]: a scenario that a
/// send lock held for ever stops fails the test by name rather than hanging it. A panic in the
/// scenario is the test's.
#[cfg(all(
    feature = "push",
    any(feature = "listen", all(feature = "group", feature = "app-transport"))
))]
fn within(what: &str, scenario: impl FnOnce() + Send + 'static) {
    use std::sync::mpsc::RecvTimeoutError;

    let (done, ended) = std::sync::mpsc::channel();
    let runner = std::thread::spawn(move || {
        scenario();
        let _ = done.send(());
    });
    match ended.recv_timeout(STALL) {
        Ok(()) => runner.join().expect("the scenario ends"),
        Err(RecvTimeoutError::Disconnected) => {
            if let Err(panic) = runner.join() {
                std::panic::resume_unwind(panic);
            }
        }
        Err(RecvTimeoutError::Timeout) => panic!("STALL: {what} did not end within {STALL:?}"),
    }
}

/// Wait until `done`, which the sessions' read tasks bring about, for at most ten seconds.
#[cfg(all(
    feature = "push",
    any(feature = "listen", all(feature = "group", feature = "app-transport"))
))]
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Wait for `count`, which the sessions' read tasks raise, to reach `want`, for at most ten
/// seconds. One that falls short names how far it came and how long before the deadline it last
/// moved, so a wait whose count stopped early (a send stalled in the session) is told apart from
/// one still rising when the deadline came (a slow host).
#[cfg(all(feature = "push", feature = "listen"))]
fn arrives(what: &str, want: usize, mut count: impl FnMut() -> usize) {
    let start = Instant::now();
    let (mut last, mut moved) = (count(), start);
    while last < want {
        let now = Instant::now();
        assert!(
            now < start + Duration::from_secs(10),
            "timed out waiting for {what}: {last} of {want}, none more in the last {} ms",
            now.duration_since(moved).as_millis()
        );
        std::thread::sleep(Duration::from_millis(1));
        let seen = count();
        if seen != last {
            (last, moved) = (seen, Instant::now());
        }
    }
    assert_eq!(last, want, "{what}: no more than were sent");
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

    use super::super::{client_config, config_zid, open_with, Engine};
    use super::{eventually, within};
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
    /// is each side hearing the other. Turned red, by name within the stall, by a path that takes
    /// the send lock again on the thread that holds it (`look` keeping it across the replay's turn it carries out),
    /// or by a hold of it never let go.
    #[test]
    fn a_listener_takes_and_answers_a_peer_while_its_program_puts() {
        within("a listener taking a peer while its program puts", || {
            let listener = open_with(
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        zid: config_zid(0xb1),
                        ..config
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
                    client_config()
                        .with(|config| CoopConfig {
                            zid: config_zid(0xb2),
                            ..config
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
    use std::time::Duration;

    use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;

    use super::super::{client_config, config_zid, open_with, Engine};
    use super::{arrives, eventually, within};
    use crate::CoopConfig;
    use crate::EngineHold;

    /// The lease both ends open with, in milliseconds: the interval of a KeepAlive is a third.
    const LEASE_MS: u64 = 2_000;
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

    /// A listener of [`LEASE_MS`] with its read task, and the endpoint it took.
    fn listener() -> (EngineHold<Engine>, String) {
        let listener = open_with(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xe1),
                    lease_ms: LEASE_MS,
                    ..config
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
            client_config()
                .with(|config| CoopConfig {
                    zid: config_zid(zid),
                    lease_ms: LEASE_MS,
                    ..config
                })
                .dial(vec![endpoint.to_owned()]),
        );
        let heard = hearing(&client);
        SessionDrive::start_read_task(&*client).expect("the client's read task");
        (client, heard)
    }

    /// The puts of several threads and the read's KeepAlives on one link reach the peer whole, each
    /// thread's in its order. The CONTROL is a silence longer than the lease between two rounds of
    /// the puts, through which the read's KeepAlives alone keep the link. Turned red by a read that
    /// sends its KeepAlive under no lock the puts hold (`DirectSink::sends`): the lockset check
    /// fails the first KeepAlive after a put.
    #[test]
    fn the_puts_of_several_threads_and_the_reads_keep_alives_reach_the_peer_whole() {
        const THREADS: u8 = 3;
        const PUTS: u8 = 20;
        within("puts of several threads beside keep-alives", || {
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
                    std::thread::sleep(Duration::from_millis(LEASE_MS + LEASE_MS / 10));
                    assert!(
                        !SessionDrive::is_closed(&*client),
                        "CONTROL: the read's KeepAlives kept the link through a silence longer \
                         than the lease"
                    );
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
        within("a client's answer to its peer's Close", || {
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
        within("clients taken while the program puts", || {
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

/// The KeepAlive of a listener whose send lock its program's sends hold, over loopback.
#[cfg(all(feature = "push", feature = "listen", wz_in_place))]
mod keep_alive {
    use std::time::Duration;

    use wz_capi_port::SessionDrive;
    use wz_session_core::WhatAmI;

    use super::super::{client_config, config_zid, open_with, Engine};
    use super::{eventually, within};
    use crate::CoopConfig;
    use crate::EngineHold;

    /// The lease both ends open with, in milliseconds: the interval of a KeepAlive is a third.
    const LEASE_MS: u64 = 2_000;
    /// What one stalled send holds the lock for: within the lease by more than the two intervals
    /// a line may be silent before its KeepAlive is due.
    const STALL_MS: u64 = 500;
    const _: () = assert!(STALL_MS + 2 * (LEASE_MS / 3) < LEASE_MS);

    /// A listener and the client that dialled it, each with its read task, of [`LEASE_MS`].
    fn pair() -> (EngineHold<Engine>, EngineHold<Engine>) {
        let listener = open_with(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xd1),
                    lease_ms: LEASE_MS,
                    ..config
                })
                .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        );
        let endpoint = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound");
        SessionDrive::start_read_task(&*listener).expect("the listener's read task");
        let client = open_with(
            client_config()
                .with(|config| CoopConfig {
                    zid: config_zid(0xd2),
                    lease_ms: LEASE_MS,
                    ..config
                })
                .dial(vec![endpoint]),
        );
        SessionDrive::start_read_task(&*client).expect("the client's read task");
        (listener, client)
    }

    /// Sends that hold the send lock one after another with no gap between them, as a program that
    /// puts faster than one slow peer reads, leave the session's idle peer its KeepAlives: the read
    /// is in the lock's line and has it after the send it came behind. CONTROL: the sends held the
    /// lock for longer than the lease in all. Turned red by a read that only tries the lock, which
    /// finds it held each time.
    #[test]
    fn sends_with_no_gap_between_them_leave_the_idle_peer_its_keep_alives() {
        within("a keep-alive among sends with no gap", || {
            let (listener, client) = pair();
            let from = std::time::Instant::now();
            for _ in 0..2 * LEASE_MS / STALL_MS {
                listener.holding_the_send_lock(|| {
                    std::thread::sleep(Duration::from_millis(STALL_MS));
                });
            }
            assert!(
                from.elapsed() > Duration::from_millis(LEASE_MS),
                "CONTROL: the sends outlast the lease"
            );
            assert!(
                !SessionDrive::is_closed(&*client),
                "the peer heard the listener within its lease"
            );
            SessionDrive::close(&*client);
            SessionDrive::close(&*listener);
        });
    }

    /// Sends that stall one after another, each for less than what the lease leaves past two of
    /// its KeepAlive intervals, hold the send lock for longer than the lease in all, and the peer
    /// keeps the link: the read's KeepAlive takes the lock between them. The CONTROL is a send
    /// that holds it past the lease, whose peer finds the link silent and ends it: the KeepAlive
    /// waits for the lock. Turned red by a KeepAlive sent beside the hold (`DirectSink::sends`
    /// not taking the lock), whose CONTROL stands, or by one that never takes its turn.
    #[test]
    fn a_keep_alive_behind_a_stalled_send_stays_within_the_peers_lease() {
        within("a keep-alive behind stalled sends", || {
            let (listener, client) = pair();
            for _ in 0..2 * LEASE_MS / STALL_MS {
                listener.holding_the_send_lock(|| {
                    std::thread::sleep(Duration::from_millis(STALL_MS));
                });
                // As long as a program is between two puts: the read's take finds the lock free.
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(
                !SessionDrive::is_closed(&*client),
                "the peer heard the listener within its lease"
            );
            listener.holding_the_send_lock(|| {
                eventually(
                    "CONTROL: the peer to end a link silent past its lease",
                    || SessionDrive::is_closed(&*client),
                );
            });
            SessionDrive::close(&*client);
            SessionDrive::close(&*listener);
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
    use crate::CoopConfig;

    /// A KeepAlive that falls due while the program's put waits for a peer's room is not sent beside
    /// that put, which holds the send lock, and the read it is due in goes on; it leaves once the put
    /// lets go, and the session's other peer hears from the session within its lease. CONTROL: the put
    /// waited its whole bound. Turned red by a read that waits for the put (`DirectSink::sends`
    /// waiting where it is asked to try), by a KeepAlive written beside it (`sends` taking no lock),
    /// or by one refused the lock and not owed.
    #[cfg(all(wz_send_lock, feature = "listen", not(wz_runtime_link_owes)))]
    #[test]
    fn a_keep_alive_pushed_back_by_a_put_that_waits_reaches_the_other_peer_within_the_lease() {
        use super::super::sim::{Sim, SESSION_HOST};
        use std::time::{Duration, Instant};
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
        /// How long a read that waits for no send is given to return in, of the host's time.
        const STALL: Duration = Duration::from_secs(2);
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
                        zid: config_zid(0xc2),
                        whatami: wz_session_core::WhatAmI::Peer,
                        dial_set: crate::DialSet::Every,
                        ..config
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
            let went_on = Rc::new(Cell::new(false));
            let in_wait = Rc::new(Cell::new(None));
            let (returned, read, seen) =
                (Rc::clone(&went_on), session.clone(), Rc::clone(&in_wait));
            sim.beside_withheld_room(move || {
                let thread = std::thread::spawn(move || {
                    SessionDrive::step_once(&*read, 0).expect("the session stands");
                });
                let deadline = Instant::now() + STALL;
                while Instant::now() < deadline && !thread.is_finished() {
                    std::thread::yield_now();
                }
                returned.set(thread.is_finished());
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
            assert!(
                went_on.get(),
                "the read returns while the put waits (seed {seed:#x})"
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
    /// room, the clock stood, and each KeepAlive reaches its peer once the puts are made. Turned red by a
    /// read that waits for the send lock to send its KeepAlive: each read stands behind its own
    /// session's put, which stands for the other's read.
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
        use std::time::{Duration, Instant};
        use wz_capi_port::{FilterPlane, SubscriberSink, WireKey};
        use wz_session_core::declare_form::InterestAsk;
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::sink::SampleRef;
        use wz_session_core::WhatAmI;
        /// The most a stream end holds unread, less than a put and more than half of one.
        const WINDOW: usize = 2_048;
        const PAYLOAD: usize = 3_000;
        /// How long a read that waits for no send is given to return in, of the host's time.
        const STALL: Duration = Duration::from_secs(2);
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
                            .with(|config| CoopConfig {
                                whatami,
                                zid: config_zid(id),
                                dial_set: crate::DialSet::Every,
                                ..config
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

            let stalled = Arc::new(Mutex::new(None));
            let others = Arc::new(AtomicBool::new(false));
            let (begun, sent) = (Arc::clone(&stalled), Arc::clone(&others));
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
                        let deadline = Instant::now() + STALL;
                        while Instant::now() < deadline
                            && reads.iter().any(|read| !read.is_finished())
                        {
                            std::thread::yield_now();
                        }
                        let stood = reads.iter().filter(|read| !read.is_finished()).count();
                        // The stand-ins are sent the puts too and read nothing while a put
                        // waits: their streams take the rest once the two reads are judged.
                        if stood == 0 {
                            unbound_streams();
                        }
                        *begun.lock().unwrap() = Some(stood);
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
            (*stalled.lock().unwrap(), waited_us),
            (Some(0), 0),
            "the reads that stood behind their session's put, and what the puts waited of their \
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
    use super::{eventually, within};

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
    /// other. Turned red, by name within the stall, by a path that takes the send lock again on
    /// the thread that holds it, or by a hold of it never let go.
    #[test]
    fn a_member_answers_a_joining_member_while_its_program_puts() {
        within("a member answering a join while its program puts", || {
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
    use std::time::{Duration, Instant};

    use wz_capi_port::{
        FilterId, FilteredPut, FilteredWrite, KeyHold, SessionDrive, SubscriberSink, WireKey,
    };
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::{PlainPutParams, PublishOptions};
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::sink::SampleRef;

    use wz_session_core::WhatAmI;

    use super::super::plain_put::{prepared, way_with};
    use super::super::DoorPut;
    use super::super::{
        client_config, config_zid, open, open_with, until, way_on_host, CatchAll, Engine, Router,
    };
    use super::listener::counting;
    use super::{arrives, eventually, quiet, within};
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
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xc1),
                    ..config
                })
                .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        );
        let endpoint = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound");
        let heard = counting(&listener, "demo/**");
        SessionDrive::start_read_task(&*listener).expect("the listener's read task");
        let engine = open_with(
            client_config()
                .with(|config| CoopConfig {
                    zid: config_zid(0xc2),
                    ..config
                })
                .dial(vec![endpoint]),
        );
        (listener, heard, engine)
    }

    /// The bare puts of two publishers, each publisher's on a thread of its own, all reach the
    /// peer, and some of them as their take prepared them: a prepared put and a take beside it
    /// hold the send lock in turn. Turned red, by name within the stall, by a prepared put that
    /// sends with no hold of the send lock while another send holds it (a push lost or a link's
    /// frame broken), by one that keeps the lock, or by none sent as prepared.
    #[test]
    fn the_bare_puts_of_two_publishers_on_two_threads_each_reach_the_peer() {
        within("two publishers putting on two threads", || {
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

    /// The bytes of each put of `chains_cut_on_a_full_link_go_on_under_their_name`: over three
    /// batches of the test's links (`client_config`'s `batch_size`), so every put is a chain of
    /// fragments.
    const CHAIN_BYTES: usize = 3000;

    /// How many chains each thread of that test puts: more than the loopback's buffers hold while
    /// the peer reads nothing, so the link is full with chains cut on it.
    const CHAINS: usize = 5000;

    /// Bare puts whose payloads are chains of fragments, from two publishers on two threads, to a
    /// peer that reads nothing until the session's link is full and then reads again: each put
    /// finds room within its wait (`wait_before_close`) and every put reaches the peer. A prepared
    /// put's first pass (`Session::put_by_passes`) cuts its chain on the full link, which keeps it
    /// for the name that pass sent under, and the take's passes after it go on with the chain under
    /// that name. The CONTROL is the link having been full before every put was made, and puts sent
    /// as prepared. Turned red by those passes naming a
    /// sender of their own (`Session::fan_out_unheld`): the link refuses every sender behind a
    /// chain kept for a name no send brings back, so each put waits its whole `wait_before_close`.
    #[test]
    fn chains_cut_on_a_full_link_go_on_under_their_name() {
        within("chains cut on a full link", || {
            let gate = Arc::new(AtomicBool::new(true));
            let listener = open_with(
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        zid: config_zid(0xc3),
                        ..config
                    })
                    .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
            );
            let endpoint = crate::tests::listened(&listener)
                .pop()
                .expect("one port is bound");
            let heard = Arc::new(AtomicUsize::new(0));
            let (into, held) = (heard.clone(), gate.clone());
            listener
                .declare_entity_on_wire(
                    "demo/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            // The peer's read stops here while the gate is shut.
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(1));
                            }
                            into.fetch_add(1, Ordering::SeqCst);
                        }),
                    ),
                )
                .expect("the peer declares the subscriber");
            SessionDrive::start_read_task(&*listener).expect("the peer's read task");
            let engine = open_with(
                client_config()
                    .with(|config| CoopConfig {
                        zid: config_zid(0xc4),
                        ..config
                    })
                    .dial(vec![endpoint]),
            );
            // The wait a put that blocks spends before it expires (`wait_within_lease_us`, within the
            // lease, which is longer).
            let wait_before_close =
                Duration::from_micros(client_config().tx_queue.wait_before_close_us);
            let params = blocking();
            let (_first_hold, first) = another_way(&engine, "demo/a", params);
            let (_second_hold, second) = another_way(&engine, "demo/b", params);
            SessionDrive::start_read_task(&*engine).expect("a read task");
            let ready = prepared(&engine);
            let payload = [0x5a_u8; CHAIN_BYTES];
            let made = AtomicUsize::new(0);
            let longest = std::thread::scope(|scope| {
                let putters: Vec<_> = [first, second]
                    .into_iter()
                    .map(|filter| {
                        let (engine, payload, made) = (&engine, &payload, &made);
                        scope.spawn(move || {
                            let mut longest = Duration::ZERO;
                            for _ in 0..CHAINS {
                                let start = Instant::now();
                                assert_eq!(
                                    engine.put_as_door(filter, payload, bare(&params)),
                                    FilteredPut::Sent(Ok(0))
                                );
                                longest = longest.max(start.elapsed());
                                made.fetch_add(1, Ordering::SeqCst);
                            }
                            longest
                        })
                    })
                    .collect();
                // The link is full once the puts stop being made.
                let mut last = (made.load(Ordering::SeqCst), Instant::now());
                while last.1.elapsed() < Duration::from_millis(200) {
                    std::thread::sleep(Duration::from_millis(5));
                    let now = made.load(Ordering::SeqCst);
                    if now != last.0 {
                        last = (now, Instant::now());
                    }
                }
                assert!(
                    last.0 < 2 * CHAINS,
                    "CONTROL: the link was full before every put was made"
                );
                gate.store(false, Ordering::SeqCst);
                putters
                    .into_iter()
                    .map(|putter| putter.join().expect("a putter ends"))
                    .max()
                    .unwrap_or_default()
            });
            assert!(
                longest < wait_before_close,
                "each put finds room within {wait_before_close:?}; the longest took {longest:?}"
            );
            arrives("every chain to reach the peer", 2 * CHAINS, || {
                heard.load(Ordering::SeqCst)
            });
            assert!(
                prepared(&engine) > ready,
                "CONTROL: puts are sent as prepared"
            );
            SessionDrive::close(&*engine);
            SessionDrive::close(&*listener);
        });
    }

    /// A publisher's bare puts, while another thread declares and undeclares a subscriber on
    /// another key, all reach the peer: each of those holds moves the session's subscribers a
    /// plan stands on and forgets what was prepared, under the send lock, so a put is sent as
    /// prepared before such a hold or by a take after it. The CONTROL is the other thread having
    /// declared while the puts were made. Turned red, by name within the stall, by a prepared put
    /// read while such a hold writes its slot and sent from words of two takes (a push lost or
    /// malformed).
    #[test]
    fn the_bare_puts_beside_declarations_that_move_their_plan_each_reach_the_peer() {
        within("puts beside declarations that move their plan", || {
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
    /// red, by name within the stall, by a prepared put that holds the send lock across the close
    /// or sends on a link the close ended, or by a put of a closed session that reports a send.
    #[test]
    fn a_close_beside_bare_puts_sent_as_prepared_ends_them() {
        within("a close beside prepared puts", || {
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
                        zid: config_zid(0xba),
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
    #[cfg(wz_push_runs)]
    use std::time::{Duration, Instant};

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

    use super::super::{client_config, config_zid, open_with, Engine};
    use super::listener::counting;
    use super::{arrives, eventually, within};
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
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xd1),
                    ..config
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
            client_config()
                .with(|config| CoopConfig {
                    zid: config_zid(0xd2),
                    ..config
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
        within("a batch of one publisher's puts", || {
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
        within("an undeclaration beside a run's open call", || {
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
                        let deadline = Instant::now() + Duration::from_secs(10);
                        while gate.load(Ordering::SeqCst) && Instant::now() < deadline {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                })
            };
            let ended = counting(&listener, "demo/end");
            let client = client_of(&listener);
            batch(&client, "demo/run", PUTS);
            eventually("the call the callback holds open", || {
                inside.load(Ordering::SeqCst)
            });
            assert!(
                a_run.load(Ordering::SeqCst),
                "CONTROL: the call held open is a run's"
            );
            let returned = AtomicBool::new(false);
            std::thread::scope(|scope| {
                let undeclaring = scope.spawn(|| {
                    let _ = listener.undeclare_entity(id);
                    returned.store(true, Ordering::SeqCst);
                });
                std::thread::sleep(Duration::from_millis(300));
                assert!(
                    !returned.load(Ordering::SeqCst),
                    "the undeclaration waits for the run's open call"
                );
                put(&listener, "demo/back");
                let _ = listener.services();
                gate.store(false, Ordering::SeqCst);
                undeclaring.join().expect("the undeclaring thread ends");
            });
            assert!(returned.load(Ordering::SeqCst), "the undeclaration returns");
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
        within("a put from a run's call", || {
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
