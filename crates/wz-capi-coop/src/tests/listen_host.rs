// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a listening session's read task does on a thread of its own: the quiet read it enters
//! once every face it turns was found quiet, which waits on every face's link and the port at
//! once until the looks' deadline, the keep-alives that read sends on time, and the gets whose
//! answers it reads and whose deadlines bound its waits. The read task and
//! the host's wait that ends it are the subject, which the simulated world, whose sessions are
//! stepped on the test's thread, does not run (`tests::listen` holds every other test of the
//! listener). The peers are the engine itself in its client role over loopback, each stepped by
//! its read task.
//!
//! Every verdict is read off what the read task counts of itself (`Takes`): the waits its quiet
//! read began and the bound of each, how each quiet read ended, the KeepAlives its faces sent,
//! the faces it turned and the takes of its pump. A wait is for the event the step before brought
//! about (a peer's write filter opened by the listener's subscriber, a put heard, a quiet wait
//! begun, a KeepAlive sent), and [`STALL`] only names one that never comes.

use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_capi_port::{
    FilterPlane, QueryHolder, QueryableSink, SessionDrive, SessionEngine, SubscriberSink, WireKey,
};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::query_sink::{QueryView, ReplyOut};
use wz_session_core::sink::SampleView;
use wz_session_core::WhatAmI;

use super::get::{ask, remote_get};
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

/// How long a wait for an event of the read tasks may take before the test calls the run
/// stalled: a guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// Wait until `done`, which the step before brought about; past [`STALL`] the run stalled. Every
/// session is stepped by its own thread, so the test only looks.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let stalled = Instant::now() + STALL;
    while !done() {
        assert!(Instant::now() < stalled, "STALL: waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The key the listeners' subscribers hear and the clients put on.
const QUIET: &str = "demo/quiet/x";

/// Wait until `peer` knows the listener's subscriber on [`QUIET`]: a write filter of the peer's on
/// the key opens once the subscriber's declaration has reached it, so a put made after is sent.
fn until_known(peer: &Engine) {
    let filter = peer
        .declare_write_filter(
            FilterPlane::Subscribers,
            QUIET,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(QUIET),
                aggregate: false,
            }),
            false,
        )
        .expect("the peer declares a write filter")
        .id;
    until("the peer to know the listener's subscriber", || {
        !peer.write_filter_active(filter)
    });
    peer.undeclare_write_filter(filter);
}

/// One put on [`QUIET`] from `peer`.
fn put(peer: &Engine) {
    peer.publish_on_wire_all(
        QUIET,
        &WireKey::literal(),
        b"q",
        &PublishOptions::put().with_locality(Locality::Remote),
    )
    .expect("a put the link carries");
}

/// Whether the read task of `session` waits in a quiet read now.
fn in_quiet_wait(session: &Engine) -> bool {
    // The begun ones read first: a wait counted in them and not yet in the ended ones read after
    // was still under way when those were read.
    let begun = session.takes.quiet_waits_begun.load(Ordering::Acquire);
    begun > session.takes.quiet_waits_ended.load(Ordering::Acquire)
}

/// How many KeepAlives the faces of `session` sent.
fn keep_alives(session: &Engine) -> usize {
    session.takes.keep_alives.load(Ordering::SeqCst)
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
    for peer in &peers {
        until_known(peer);
        let before = heard.load(Ordering::SeqCst);
        put(peer);
        until("the put heard", || heard.load(Ordering::SeqCst) > before);
    }
    until("both faces found quiet", || listener.quiet_faces() == 2);
    let from = heard.load(Ordering::SeqCst);
    let (turns, takes) = (
        listener.takes.face_turns.load(Ordering::SeqCst),
        listener.takes.pump_reads.load(Ordering::SeqCst),
    );
    for n in 1..=PUTS {
        put(&peers[n % 2]);
        until("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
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
    until_known(&peer);
    put(&peer);
    until("the put heard", || heard.load(Ordering::SeqCst) > 0);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let from = heard.load(Ordering::SeqCst);
    let (turns, takes) = (
        listener.takes.face_turns.load(Ordering::SeqCst),
        listener.takes.pump_reads.load(Ordering::SeqCst),
    );
    for n in 1..=PUTS {
        put(&peer);
        until("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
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
/// once: the port is in what the quiet read waits on, so the quiet read under way when the client
/// dials ends at a wait that found the port ready, and none ends at its deadline before the
/// second face stands. The first client's lease is long, so the listener's keep-alive to it is
/// due past that deadline too. CONTROL: the first face was found quiet and its quiet read was
/// waiting. Turned red by a quiet read that waits on its face's link alone
/// (`LinkSupervisor::run_waits` leaving the port out), which takes the connection only at its
/// deadline.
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
    until("the first client's face", || listener.faces_up() == 1);
    until_known(&first);
    put(&first);
    until("the put heard", || heard.load(Ordering::SeqCst) > 0);
    until("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    until("CONTROL: the quiet read waiting", || {
        in_quiet_wait(&listener)
    });
    let ends = |count: &AtomicUsize| count.load(Ordering::SeqCst);
    let (ready, at_deadline) = (
        ends(&listener.takes.quiet_ends_ready),
        ends(&listener.takes.quiet_ends_at_deadline),
    );
    let second = client(&endpoint, 0xc2);
    until("the second client's face", || listener.faces_up() == 2);
    assert_eq!(
        ends(&listener.takes.quiet_ends_at_deadline),
        at_deadline,
        "a quiet read ran to its deadline before the connection was taken"
    );
    assert!(
        ends(&listener.takes.quiet_ends_ready) > ready,
        "the quiet read under way did not end at the port's readiness"
    );
    drop(second);
    drop(first);
}

/// The read task's stop ends a quiet read within one wait bound of the session: the read's
/// deadline is never past the look's reading and `idle_wait_ms`, however far the face's own due
/// lies, so the wait the stop finds under way was asked that bound at most, and has come back once
/// the stop returns. CONTROL: the face was found quiet and its quiet read was waiting. Turned red
/// by a deadline without that bound (`CoopEngine::quiet_until`), whose wait would be asked the
/// time to the pump's keep-alive.
#[test]
fn the_read_tasks_stop_ends_a_quiet_read_within_one_wait_bound() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 300;
        config.lease_ms = 60_000;
    });
    let peer = client(&endpoint, 0xc1);
    until("the client's face", || listener.faces_up() == 1);
    until("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    until("CONTROL: the quiet read waiting", || {
        in_quiet_wait(&listener)
    });
    let bound = listener.takes.quiet_wait_bound_ms.load(Ordering::SeqCst);
    assert!(
        bound <= 300,
        "the quiet read waits {bound} ms, past the session's wait bound of 300"
    );
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    assert!(
        !in_quiet_wait(&listener),
        "the read task's stop returned while its quiet read still waited"
    );
    drop(peer);
}

/// A face's own deadlines are served by its look and its step, not by the session's bookkeeping:
/// a listener whose one client holds it to a short lease sends that client a keep-alive at each
/// third of the lease, and runs its bookkeeping at none of the eight KeepAlives counted after the
/// bring-up's. CONTROL: the bookkeeping ran as the client's face came up, and the client's link
/// is still up after them.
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
    until("the client's face", || {
        listener.faces_up() == 1 && peer.faces_up() == 1
    });
    assert!(
        listener.services() > before_up,
        "CONTROL: the bookkeeping ran as the face came up"
    );
    // Whatever the bring-up left owed is served by the looks before the second KeepAlive, a
    // whole tick of the line after the first.
    let sent = keep_alives(&listener);
    until("two KeepAlives past the bring-up", || {
        keep_alives(&listener) >= sent + 2
    });
    let (before, sent) = (listener.services(), keep_alives(&listener));
    until("eight KeepAlives more, or a face lost", || {
        keep_alives(&listener) >= sent + 8 || listener.faces_up() != 1 || peer.faces_up() != 1
    });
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
/// whose lease is short and whose wait bound is long keeps its one client's link up across eight
/// KeepAlives while nothing but keep-alives crosses it. CONTROL: the face was found quiet, and
/// the listener waited in quiet reads meanwhile. Turned red by a quiet read whose deadline
/// leaves out the pump's due (`CoopEngine::quiet_until`, or the run's own after each step),
/// which would wait past the lease the client holds the listener to, and so lose the link before
/// the KeepAlives are sent.
#[test]
fn a_quiet_read_sends_the_keep_alive_on_time() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 10_000;
        config.lease_ms = 1_000;
    });
    let peer = client(&endpoint, 0xc1);
    until("the client's face", || {
        listener.faces_up() == 1 && peer.faces_up() == 1
    });
    until("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    let (sent, quiet) = (
        keep_alives(&listener),
        listener.takes.quiet_waits_begun.load(Ordering::SeqCst),
    );
    until("eight KeepAlives, or a face lost", || {
        keep_alives(&listener) >= sent + 8 || listener.faces_up() != 1 || peer.faces_up() != 1
    });
    assert_eq!(
        (listener.faces_up(), peer.faces_up()),
        (1, 1),
        "the link went while the listener read it quietly"
    );
    assert!(
        listener.takes.quiet_waits_begun.load(Ordering::SeqCst) > quiet,
        "CONTROL: the listener read quietly between the KeepAlives"
    );
}

/// A listener's read task reads the answers of a run of gets over its one quiet client face within
/// its quiet read: a get's leg held in the face's table of gets is no write of what the face's peer
/// declared, so neither the leg nor its answer owes the session's bookkeeping, which would end the
/// quiet read and turn the face once a get. The CONTROL is the gets, each answered. Turned red by a
/// leg held as a write of the face's tables (`Registry::gets_mut`).
#[test]
fn a_run_of_answered_gets_turns_its_face_once_a_deadline_not_once_a_get() {
    const GETS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let peer = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.clone()],
        zid: config_zid(0xc1),
        lease_ms: 60_000,
        ..client_config()
    }));
    peer.declare_queryable_on_wire(
        "demo/qg/**",
        WireKey::literal(),
        false,
        Locality::Any,
        None,
        QueryableSink::shared(
            |query: &dyn QueryView, out: &mut dyn ReplyOut, _holder: &dyn QueryHolder| {
                out.reply_keyed(query.keyexpr(), b"a")
                    .expect("a reply on the query's key");
            },
        ),
    )
    .expect("the engine has queryables in this build");
    until("the client's face", || listener.faces_up() == 1);
    let (issued, first) = ask(&listener, "demo/qg/x", &remote_get(), None, None);
    assert_eq!(issued, Ok(1), "CONTROL: one leg, the client's");
    until("the first get to end", || first.lock().unwrap().ended);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let turns = listener.takes.face_turns.load(Ordering::SeqCst);
    for n in 0..GETS {
        let (issued, leg) = ask(&listener, "demo/qg/x", &remote_get(), None, None);
        assert_eq!(issued, Ok(1), "get {n}: one leg");
        until("the get to end", || leg.lock().unwrap().ended);
        assert_eq!(
            leg.lock().unwrap().replies.len(),
            1,
            "CONTROL: get {n} answered"
        );
    }
    let turns = listener.takes.face_turns.load(Ordering::SeqCst) - turns;
    assert!(
        turns * 4 < GETS,
        "the face was turned {turns} times for {GETS} gets"
    );
}

/// A get asked while the listener's read task waits in a quiet read bounds the run's next wait by
/// its deadline, though the session's wait bound is long: the pass that the next batch makes reads
/// the bookkeeping's due the leg lowered, and the wait it begins after its step is asked no more
/// than the get's 300 ms. The client keeps the query and never answers, so the deadline is what
/// ends the get. CONTROL: the quiet read under way when the get is asked waits past that deadline.
/// Turned red by a run whose deadline stays the one its entry read (`CoopEngine::read_quiet`),
/// whose next wait is asked the time left of the session's wait bound.
#[test]
fn a_get_asked_during_a_quiet_read_bounds_its_next_wait_by_its_deadline() {
    let (listener, endpoint) = listening(|config| {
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
    let peer = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.clone()],
        zid: config_zid(0xc1),
        lease_ms: 60_000,
        ..client_config()
    }));
    peer.declare_queryable_on_wire(
        "demo/held/**",
        WireKey::literal(),
        false,
        Locality::Any,
        None,
        QueryableSink::shared(
            |query: &dyn QueryView, _out: &mut dyn ReplyOut, holder: &dyn QueryHolder| {
                let _kept = holder.keep_query(query).expect("room to keep the query");
            },
        ),
    )
    .expect("the engine has queryables in this build");
    until("the client's face", || listener.faces_up() == 1);
    until_known(&peer);
    put(&peer);
    until("the put heard", || heard.load(Ordering::SeqCst) > 0);
    until("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    until("CONTROL: the quiet read waiting", || {
        in_quiet_wait(&listener)
    });
    let begun = listener.takes.quiet_waits_begun.load(Ordering::Acquire);
    let before = listener.takes.quiet_wait_bound_ms.load(Ordering::Relaxed);
    assert!(
        before > 300,
        "CONTROL: the quiet read under way waits {before} ms, within the get's deadline"
    );
    let mut opts = remote_get();
    opts.timeout_ms = 300;
    let (issued, leg) = ask(&listener, "demo/held/x", &opts, None, None);
    assert_eq!(issued, Ok(1), "one leg, the client's");
    put(&peer);
    // A wait under way once the put is heard began after the step that handed it out.
    until("a wait of the run begun after the put's step", || {
        heard.load(Ordering::SeqCst) >= 2
            && in_quiet_wait(&listener)
            && listener.takes.quiet_waits_begun.load(Ordering::Acquire) > begun
    });
    let bound = listener.takes.quiet_wait_bound_ms.load(Ordering::Relaxed);
    assert!(
        bound <= 300,
        "the run waits {bound} ms past the get asked with 300 ms"
    );
    until("the get's deadline", || leg.lock().unwrap().ended);
    let replies = leg.lock().unwrap().replies.clone();
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(replies[0].2, b"Timeout");
}
