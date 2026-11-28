// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a listening session's read task does on a thread of its own: the quiet read it enters
//! once every face it turns was found quiet, which waits on every face's link and the port at
//! once until the looks' deadline, and the keep-alives that read sends on time. The read task, the
//! host's wait that ends it and the wall clock it is timed by are the subject, which the simulated
//! world, whose sessions are stepped on the test's thread, does not run (`tests::listen` holds
//! every other test of the listener). The peers are the engine itself in its client role over
//! loopback, each stepped by its read task.

use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleView;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, open_with, Engine};
use crate::{CoopConfig, EngineHold};

/// A session whose read task is running, closed when it is let go of: a test's session is stepped
/// by a thread of its own, and one never closed would keep its port and its task.
struct Stepped(EngineHold<Engine>);

impl Stepped {
    fn new(engine: EngineHold<Engine>) -> Self {
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self(engine)
    }
}

impl Deref for Stepped {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.0
    }
}

impl Drop for Stepped {
    fn drop(&mut self) {
        SessionDrive::close(&*self.0);
    }
}

/// Wait, for at most five seconds, until `done`: every session is stepped by its own thread, so
/// the test only looks.
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A session that listens on a loopback port the kernel picks and dials nothing, stepped by its
/// read task, with the endpoint it is bound to. `tune` states what a test changes.
fn listening(tune: impl FnOnce(&mut CoopConfig)) -> (Stepped, String) {
    let mut config = CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        ..client_config()
    };
    tune(&mut config);
    let engine = open_with(config);
    let endpoint = engine.listening().pop().expect("one port is bound");
    (Stepped::new(engine), endpoint)
}

/// A client session that dials `endpoint`, stepped by its read task.
fn client(endpoint: &str, id: u8) -> Stepped {
    Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.to_owned()],
        zid: config_zid(id),
        ..client_config()
    }))
}

/// A listener's read task reads its two quiet client faces in one run to the looks' deadline: puts
/// from each client in turn, each its own batch, are each read by a step of its own face in that
/// run, and cost the faces a few turns between them, not one a batch. The CONTROL is the takes,
/// one a put at least. Turned red by a run entered for one face alone (`CoopEngine::read_quiet`
/// returning where a second face does not rest), or a kept set that leaves a face's link out
/// (`LinkSupervisor::run_waits`), whose puts would then wait for the deadline.
#[test]
fn a_quiet_read_of_two_faces_turns_them_once_a_deadline_not_once_a_batch() {
    const PUTS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.max_faces = 2;
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_subscriber_on_wire("demo/quiet/**", WireKey::literal(), Locality::Any, None, {
            SubscriberSink::shared(move |_sample: &dyn SampleView| {
                count.fetch_add(1, Ordering::SeqCst);
            })
        })
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    let put = |peer: &Stepped| {
        peer.publish_on_wire_all(
            "demo/quiet/x",
            &WireKey::literal(),
            b"q",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    };
    for peer in &peers {
        let before = heard.load(Ordering::SeqCst);
        eventually("a put heard once the client knows the subscriber", || {
            put(peer);
            std::thread::sleep(Duration::from_millis(10));
            heard.load(Ordering::SeqCst) > before
        });
    }
    eventually("both faces found quiet", || listener.quiet_faces() == 2);
    let from = heard.load(Ordering::SeqCst);
    let (turns, takes) = (
        listener.takes.face_turns.load(Ordering::SeqCst),
        listener.takes.pump_reads.load(Ordering::SeqCst),
    );
    for n in 1..=PUTS {
        put(&peers[n % 2]);
        eventually("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
    }
    let turns = listener.takes.face_turns.load(Ordering::SeqCst) - turns;
    let takes = listener.takes.pump_reads.load(Ordering::SeqCst) - takes;
    assert!(takes >= PUTS, "CONTROL: one take a put at least, {takes}");
    assert!(
        turns * 4 < PUTS,
        "the faces were turned {turns} times for {PUTS} batches"
    );
}

/// A listener's read task reads its one quiet client face alone to the look's deadline: a run of
/// puts, each its own batch, each read in a take of its own, costs the face a few turns, not one
/// a batch. The CONTROL is the takes, one a put at least. Turned red by a read that never enters
/// the quiet read (`CoopEngine::read_quiet`), or a look that never marks its face quiet.
#[test]
fn a_quiet_read_turns_its_face_once_a_deadline_not_once_a_batch() {
    const PUTS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_subscriber_on_wire("demo/quiet/**", WireKey::literal(), Locality::Any, None, {
            SubscriberSink::shared(move |_sample: &dyn SampleView| {
                count.fetch_add(1, Ordering::SeqCst);
            })
        })
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc1);
    let put = || {
        peer.publish_on_wire_all(
            "demo/quiet/x",
            &WireKey::literal(),
            b"q",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    };
    eventually("a put heard once the client knows the subscriber", || {
        put();
        std::thread::sleep(Duration::from_millis(10));
        heard.load(Ordering::SeqCst) > 0
    });
    eventually("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let from = heard.load(Ordering::SeqCst);
    let (turns, takes) = (
        listener.takes.face_turns.load(Ordering::SeqCst),
        listener.takes.pump_reads.load(Ordering::SeqCst),
    );
    for n in 1..=PUTS {
        put();
        eventually("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
    }
    let turns = listener.takes.face_turns.load(Ordering::SeqCst) - turns;
    let takes = listener.takes.pump_reads.load(Ordering::SeqCst) - takes;
    assert!(takes >= PUTS, "CONTROL: one take a put at least, {takes}");
    assert!(
        turns * 4 < PUTS,
        "the face was turned {turns} times for {PUTS} batches"
    );
}

/// A connection that arrives while the listener reads its one face quietly ends that read at
/// once: the port is in what the quiet read waits on, so the connection is taken long before the
/// read's own deadline. The first client's lease is long, so the listener's keep-alive to it is
/// due past that deadline too, and the puts it makes are what the listener reads. CONTROL: the
/// first face was found quiet. Turned red by a quiet read that waits on its face's link alone
/// (`LinkSupervisor::run_waits` leaving the port out).
#[test]
fn a_connection_arriving_during_a_quiet_read_is_taken_at_once() {
    let (listener, endpoint) = listening(|config| {
        config.max_faces = 2;
        config.idle_wait_ms = 10_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_subscriber_on_wire("demo/quiet/**", WireKey::literal(), Locality::Any, None, {
            SubscriberSink::shared(move |_sample: &dyn SampleView| {
                count.fetch_add(1, Ordering::SeqCst);
            })
        })
        .expect("the listener declares the subscriber");
    let first = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.clone()],
        zid: config_zid(0xc1),
        lease_ms: 60_000,
        ..client_config()
    }));
    eventually("the first client's face", || listener.faces_up() == 1);
    eventually("a put heard once the client knows the subscriber", || {
        first
            .publish_on_wire_all(
                "demo/quiet/x",
                &WireKey::literal(),
                b"q",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(10));
        heard.load(Ordering::SeqCst) > 0
    });
    eventually("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    // The quiet read is under way once its pass has waited at least once.
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    let second = client(&endpoint, 0xc2);
    eventually("the second client's face", || listener.faces_up() == 2);
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(3),
        "the connection waited for the quiet read's deadline: {took:?}"
    );
    drop(second);
    drop(first);
}

/// The read task's stop ends a quiet read within one wait bound of the session: the read's
/// deadline is never past the look's reading and `idle_wait_ms`, however far the face's own due
/// lies. CONTROL: the face was found quiet. Turned red by a deadline without that bound
/// (`CoopEngine::quiet_until`), whose read would wait for the pump's keep-alive.
#[test]
fn the_read_tasks_stop_ends_a_quiet_read_within_one_wait_bound() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 300;
        config.lease_ms = 60_000;
    });
    let peer = client(&endpoint, 0xc1);
    eventually("the client's face", || listener.faces_up() == 1);
    eventually("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(2),
        "the stop waited past one wait bound: {took:?}"
    );
    drop(peer);
}

/// A face's own deadlines are served by its look and its step, not by the session's bookkeeping:
/// a listener whose one client holds it to a short lease sends that client a keep-alive at each
/// third of the lease, and runs its bookkeeping at none of them. CONTROL: the bookkeeping ran as
/// the client's face came up, and the client's link is still up after several of its leases.
/// Turned red by a ledger due by a face's own deadline (`Core::settle_ledger`), which the look
/// reads before its step moves it, or by a keep-alive's verdict dispatched to the face's tables
/// (`DirectSink`), which counts as a write of them: either has each keep-alive's look run the
/// bookkeeping.
#[test]
fn a_faces_keep_alive_runs_no_bookkeeping() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 10_000;
        config.lease_ms = 60_000;
    });
    let before_up = listener.services();
    let peer = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.clone()],
        zid: config_zid(0xc1),
        lease_ms: 900,
        ..client_config()
    }));
    eventually("the client's face", || {
        listener.faces_up() == 1 && peer.faces_up() == 1
    });
    assert!(
        listener.services() > before_up,
        "CONTROL: the bookkeeping ran as the face came up"
    );
    // Whatever the bring-up left owed is served by the looks right after it.
    std::thread::sleep(Duration::from_millis(500));
    let before = listener.services();
    std::thread::sleep(Duration::from_millis(2_700));
    assert_eq!(
        (listener.faces_up(), peer.faces_up()),
        (1, 1),
        "CONTROL: the client's lease of the listener ran out"
    );
    assert_eq!(
        listener.services() - before,
        0,
        "the bookkeeping ran at a face's keep-alive"
    );
}

/// A quiet read leaves at its pump's keep-alive, however long the session's wait bound: a listener
/// whose lease is short and whose wait bound is long keeps its one client's link up while
/// nothing but keep-alives crosses it. CONTROL: the face was found quiet. Turned red by a quiet
/// read whose deadline leaves out the pump's due (`CoopEngine::quiet_until`, or the run's own
/// after each step), which would wait past the lease the client holds the listener to.
#[test]
fn a_quiet_read_sends_the_keep_alive_on_time() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 10_000;
        config.lease_ms = 1_000;
    });
    let peer = client(&endpoint, 0xc1);
    eventually("the client's face", || {
        listener.faces_up() == 1 && peer.faces_up() == 1
    });
    eventually("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    std::thread::sleep(Duration::from_millis(3_000));
    assert_eq!(
        (listener.faces_up(), peer.faces_up()),
        (1, 1),
        "the link went while the listener read it quietly"
    );
}
