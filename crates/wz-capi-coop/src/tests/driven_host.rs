// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A listening session read by a driver of the program's executor, turn by turn
//! (`driven-reader`, `Session::arm_driven_reader`), over loopback on the wall clock: the doors
//! that arm, turn and end the run and what each refuses, a put heard through the turns with no read
//! task of the engine's, and the stop and the close that wait for the driver to end its run, or
//! for nothing when made from a callback of a turn.
//!
//! The driver here is the least an executor's is: a thread that turns, polls what the turn named
//! for at most the turn's bound, and turns again. The peers are the engine itself in its client
//! role, each stepped by its read task.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wz_capi_port::{
    DriveHandle, DrivenRun, DrivenSession, DrivenTurn, FilterPlane, SessionDrive, StepRefused,
    SubscriberSink, WireKey,
};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

#[cfg(wz_owners)]
use super::open_with_under;
use super::{client_config, config_zid, open_with, Engine};
use crate::{CoopConfig, EngineHold, ProgramTaskRefused};

/// The key the tests' puts are made on, and the listener's subscriber's.
const KEY: &str = "demo/driven/x";

/// The longest a turn's wait is bounded at, the read task's own bound in these sessions.
const TURN_MOST_MS: u32 = 100;

/// How long a wait for an event of the sessions may take before the test calls the run stalled:
/// a guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// Wait until `done`, which the step before brought about; past [`STALL`] the run stalled.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let stalled = Instant::now() + STALL;
    while !done() {
        assert!(Instant::now() < stalled, "STALL: waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// What a driver saw of its run: the turns that left it a wait, the sockets they named, and
/// whether it came to end the run.
#[derive(Default)]
struct Seen {
    turns: AtomicUsize,
    sockets: AtomicUsize,
    ending: AtomicBool,
    /// Set by the test: the driver makes no turn until it is let go of, the run still armed.
    paused: AtomicBool,
    /// Set by the driver while it rests on `paused`.
    resting: AtomicBool,
}

/// A driver of `session`'s run `run` on a thread of its own: each turn, then a poll of the
/// handles it named for at most its bound (a millisecond beside a handle the host cannot name),
/// until a turn says the run is over, which the driver then ends. While the test pauses it, it
/// makes no turn and the run stays armed.
fn driver(session: EngineHold<Engine>, run: DrivenRun, seen: Arc<Seen>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut waits = Vec::new();
        let mut polled: Vec<libc::pollfd> = Vec::new();
        loop {
            while seen.paused.load(Ordering::SeqCst) {
                seen.resting.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(1));
            }
            seen.resting.store(false, Ordering::SeqCst);
            let DrivenTurn::Wait { ms } =
                DrivenSession::turn(&session, run, TURN_MOST_MS, &mut waits)
            else {
                break;
            };
            seen.turns.fetch_add(1, Ordering::SeqCst);
            let sockets = waits
                .iter()
                .filter(|wait| matches!(wait, DriveHandle::Socket { .. }))
                .count();
            seen.sockets.fetch_add(sockets, Ordering::SeqCst);
            poll_on(&waits, ms, &mut polled);
        }
        seen.ending.store(true, Ordering::SeqCst);
        DrivenSession::end(&session, run);
    })
}

/// Poll what a turn named for at most `ms` (a millisecond beside a handle the host cannot name),
/// `polled` the entries' room.
fn poll_on(waits: &[DriveHandle], ms: u32, polled: &mut Vec<libc::pollfd>) {
    polled.clear();
    let mut ms = ms;
    let input = |handle: usize| libc::pollfd {
        fd: libc::c_int::try_from(handle).expect("a descriptor"),
        events: libc::POLLIN,
        revents: 0,
    };
    for wait in waits {
        match *wait {
            DriveHandle::Socket { handle, room } => polled.push(libc::pollfd {
                events: if room {
                    libc::POLLIN | libc::POLLOUT
                } else {
                    libc::POLLIN
                },
                ..input(handle)
            }),
            DriveHandle::Room { handle } => polled.push(libc::pollfd {
                events: libc::POLLOUT,
                ..input(handle)
            }),
            DriveHandle::Wake { handle } | DriveHandle::Set { handle } => {
                polled.push(input(handle));
            }
            DriveHandle::Unnamed => ms = ms.min(1),
        }
    }
    let count = libc::nfds_t::try_from(polled.len()).expect("a count poll takes");
    let timeout = libc::c_int::try_from(ms).unwrap_or(libc::c_int::MAX);
    // SAFETY: `polled` holds `count` entries, each a descriptor the session or the pool holds
    // open until the turn after this poll, which its driver makes.
    unsafe { libc::poll(polled.as_mut_ptr(), count, timeout) };
}

/// A session that listens on a loopback port the kernel picks and dials nothing, with no read
/// task, and the endpoint it is bound to.
fn listening() -> (EngineHold<Engine>, String) {
    bound(open_with(listener_config()))
}

/// [`listening`], under the policies whose reads lead and follow each other (`concurrent-reads`
/// on, which upstream leaves off): an owner reads a face beside the seat, which a session that has
/// one reader does not admit (`Session::give_owner`).
#[cfg(wz_owners)]
fn listening_to_own() -> (EngineHold<Engine>, String) {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_concurrent_reads(wz_session_core::policy::ConcurrentReads::On)
        .expect("a build carrying concurrent-reads admits it on");
    bound(open_with_under(listener_config(), policy))
}

/// The config of [`listening`]'s session.
fn listener_config() -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa7),
            ..config
        })
        .listen(vec!["tcp/127.0.0.1:0".to_owned()])
}

/// The listening `engine` with the endpoint it is bound to.
fn bound(engine: EngineHold<Engine>) -> (EngineHold<Engine>, String) {
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    (engine, endpoint)
}

/// A client session that dials `endpoint`, stepped by its read task: the listener must be read
/// already, its open's handshake answered by the listener's reads.
fn client(endpoint: &str, id: u8) -> EngineHold<Engine> {
    let engine = open_with(
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(id),
                ..config
            })
            .dial(vec![endpoint.to_owned()]),
    );
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    engine
}

/// Declare on `session` a subscriber of [`KEY`] that runs `call` for each sample.
fn subscribe(session: &Engine, call: impl Fn() + Send + Sync + 'static) {
    session
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| call()),
            ),
        )
        .expect("the session declares the subscriber");
}

/// Wait until `peer` knows a subscriber across its link on [`KEY`], then put on it once: a write
/// filter of the peer's on the key opens once the subscriber's declaration has reached it.
fn put_once_known(peer: &Engine) {
    known(peer);
    put(peer, b"d");
}

/// Put `payload` on [`KEY`] from `peer` across its link.
fn put(peer: &Engine, payload: &[u8]) {
    peer.publish_on_wire_all(
        KEY,
        &WireKey::literal(),
        payload,
        &PublishOptions::put().with_locality(Locality::Remote),
    )
    .expect("a put the link carries");
}

/// Wait until `peer` knows a subscriber across its link on [`KEY`].
fn known(peer: &Engine) {
    let filter = peer
        .declare_write_filter(
            FilterPlane::Subscribers,
            KEY,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(KEY),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("the peer declares a write filter")
        .id;
    until("the peer to know the listener's subscriber", || {
        !peer.write_filter_active(filter)
    });
    peer.undeclare_write_filter(filter);
}

/// The driven read is armed only where no read task serves the session, once, and not on a closed
/// session. Turned red by an arm that does not look for a read task already there
/// (`Session::arm_driven_reader`'s `reader.is_some()`), or one that arms a closed session.
#[test]
fn a_driven_read_is_armed_alone_and_never_on_a_closed_session() {
    let (listener, _endpoint) = listening();
    SessionDrive::start_read_task(&*listener).expect("the read task starts");
    assert_eq!(
        listener.arm_driven_reader(),
        Err(ProgramTaskRefused::TaskRuns),
        "armed beside the library's read task"
    );
    SessionDrive::stop_read_task(&*listener).expect("stopped from the test's thread");
    let run = listener
        .arm_driven_reader()
        .expect("armed where no read task serves the session");
    assert_eq!(
        listener.arm_driven_reader(),
        Err(ProgramTaskRefused::TaskRuns),
        "armed twice"
    );
    listener.end_driven_reader(run);
    SessionDrive::close(&*listener);
    assert_eq!(
        listener.arm_driven_reader(),
        Err(ProgramTaskRefused::Closed),
        "armed on a closed session"
    );
}

/// A turn of a run that is not armed steps nothing and empties the handles; a turn of the armed run
/// names the listener's port and is bounded at most at the bound it was given; a program's step
/// beside the armed run is refused; a stop from another thread ends the run at the next turn and
/// returns once the driver ended it, after which a new run is armed under a new number. Turned red
/// by a turn that does not hold its run to the armed one (`Session::driven_on`), a turn that
/// hands over no handle (`Session::driven_waits`), a step not refused beside a driven read
/// (`ReadTask::Driven` in `read_task_is_running`), or a stop that moves no run past a driven one.
#[test]
fn a_driven_run_is_turned_alone_and_ended_by_a_stop() {
    let (listener, _endpoint) = listening();
    let mut waits = vec![DriveHandle::Unnamed];
    assert_eq!(
        listener.driven_turn(DrivenRun::of(7), TURN_MOST_MS, &mut waits),
        DrivenTurn::Stopped,
        "a turn with no run armed"
    );
    assert!(waits.is_empty(), "a refused turn left handles: {waits:?}");
    let run = listener.arm_driven_reader().expect("armed");
    let stale = DrivenRun::of(run.get().wrapping_add(1));
    assert_eq!(
        listener.driven_turn(stale, TURN_MOST_MS, &mut waits),
        DrivenTurn::Stopped,
        "a turn of a run that is not the one armed"
    );
    let DrivenTurn::Wait { ms } = listener.driven_turn(run, TURN_MOST_MS, &mut waits) else {
        panic!("the armed run was refused a turn");
    };
    assert!(ms <= TURN_MOST_MS, "a wait of {ms} ms past its bound");
    assert!(
        waits
            .iter()
            .any(|wait| matches!(wait, DriveHandle::Socket { .. })),
        "the turn named no socket of the listener's: {waits:?}"
    );
    assert_eq!(
        SessionDrive::step_once(&*listener, 0),
        Err(StepRefused::ReadTaskRuns),
        "a program's step beside the driven read"
    );
    let stopped = Arc::new(AtomicBool::new(false));
    let stopper = {
        let (listener, stopped) = (listener.clone(), stopped.clone());
        std::thread::spawn(move || {
            let stop = SessionDrive::stop_read_task(&*listener);
            stopped.store(true, Ordering::SeqCst);
            stop
        })
    };
    until("the stop to end the run", || {
        listener.driven_turn(run, TURN_MOST_MS, &mut waits) == DrivenTurn::Stopped
    });
    assert!(
        !stopped.load(Ordering::SeqCst),
        "the stop returned before the driver ended the run"
    );
    listener.end_driven_reader(run);
    stopper
        .join()
        .expect("the stopper ran")
        .expect("stopped from a thread that is not the driver's");
    let again = listener.arm_driven_reader().expect("armed after the stop");
    assert_ne!(again.get(), run.get(), "a new run under the old number");
    assert_eq!(
        listener.driven_turn(run, TURN_MOST_MS, &mut waits),
        DrivenTurn::Stopped,
        "a turn of the run the stop ended"
    );
    listener.end_driven_reader(again);
    SessionDrive::close(&*listener);
}

/// A put from a client is heard through the driver's turns, with no read task of the engine's on
/// the listener, the turns naming its sockets; a close from the test's thread returns only once
/// the driver came to end its run. Turned red by a turn that reads nothing
/// (`Session::driven_step`), handles a poll never finds ready, or a close that does not wait
/// for a driven run (`ReadTask::program_run` for `ReadTask::Driven`).
#[test]
fn a_put_is_heard_through_the_turns_and_a_close_waits_for_the_driver() {
    let (listener, endpoint) = listening();
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    subscribe(&listener, move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let run = listener.arm_driven_reader().expect("armed");
    let seen = Arc::new(Seen::default());
    let driving = driver(listener.clone(), run, seen.clone());
    let peer = client(&endpoint, 0xc7);
    put_once_known(&peer);
    until("the put heard through the turns", || {
        heard.load(Ordering::SeqCst) > 0
    });
    assert!(
        seen.sockets.load(Ordering::SeqCst) > 0,
        "the turns named no socket in {} turns",
        seen.turns.load(Ordering::SeqCst)
    );
    SessionDrive::close(&*peer);
    SessionDrive::close(&*listener);
    assert!(
        seen.ending.load(Ordering::SeqCst),
        "the close returned before the driver came to end its run"
    );
    driving.join().expect("the driver ran to its end");
}

/// A read of the program's beside the driven read reads nothing: a put that arrives while the
/// driver makes no turn is heard by none of the program's reads, and is heard at the driver's
/// next turn. Turned red by a read beside the driven one (`Session::read`'s
/// `driven_read_armed`), which could let a link go under the handle the driver waits on.
#[test]
fn a_read_of_the_programs_beside_the_driven_read_reads_nothing() {
    let (listener, endpoint) = listening();
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    subscribe(&listener, move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let run = listener.arm_driven_reader().expect("armed");
    let seen = Arc::new(Seen::default());
    let driving = driver(listener.clone(), run, seen.clone());
    let peer = client(&endpoint, 0xc9);
    put_once_known(&peer);
    until("the first put heard through the turns", || {
        heard.load(Ordering::SeqCst) == 1
    });
    seen.paused.store(true, Ordering::SeqCst);
    until("the driver to rest", || seen.resting.load(Ordering::SeqCst));
    put_once_known(&peer);
    let quiet = Instant::now() + Duration::from_millis(300);
    while Instant::now() < quiet {
        assert!(
            SessionDrive::read(&*listener, false).is_ok(),
            "a read of an open session beside the driven read"
        );
    }
    assert_eq!(
        heard.load(Ordering::SeqCst),
        1,
        "a read of the program's read beside the driven read"
    );
    seen.paused.store(false, Ordering::SeqCst);
    until("the put heard at the driver's next turn", || {
        heard.load(Ordering::SeqCst) == 2
    });
    SessionDrive::close(&*peer);
    SessionDrive::close(&*listener);
    driving.join().expect("the driver ran to its end");
}

/// A callback of a turn that closes its session waits for nothing: the close is made on the
/// turn's thread, which the stop knows for the read task's, the turn after it says the run is
/// over and the driver ends it. Turned red by a driven read that does not name the thread its turn
/// runs on (`ReadTask::thread_id` for `ReadTask::Driven`), whose close would wait for the very
/// turn it is made in.
#[test]
fn a_close_from_a_callback_of_a_turn_waits_for_nothing() {
    let (listener, endpoint) = listening();
    let session = EngineHold::downgrade(&listener);
    subscribe(&listener, move || {
        if let Some(engine) = session.upgrade() {
            SessionDrive::close(&*engine);
        }
    });
    let run = listener.arm_driven_reader().expect("armed");
    let seen = Arc::new(Seen::default());
    let driving = driver(listener.clone(), run, seen.clone());
    let peer = client(&endpoint, 0xc8);
    put_once_known(&peer);
    until("the driver to end its run", || {
        seen.ending.load(Ordering::SeqCst)
    });
    assert!(SessionDrive::is_closed(&*listener), "the callback's close");
    driving.join().expect("the driver ran to its end");
    SessionDrive::close(&*peer);
}

/// Run each owner `pool` hands its driver on a thread of the test's: each turn, then a poll of what
/// it named for at most its bound, as an executor's task awaits its set. Counts the owners handed
/// over.
#[cfg(wz_owners)]
fn driven_pool(pool: &'static crate::engine::owners::OwnerPool) -> Arc<AtomicUsize> {
    let started = Arc::new(AtomicUsize::new(0));
    let count = started.clone();
    assert!(pool.drive_owners(Box::new(
        move |mut owner: Box<dyn wz_capi_port::DrivenOwner>| {
            count.fetch_add(1, Ordering::SeqCst);
            std::thread::spawn(move || {
                let (mut waits, mut polled) = (Vec::new(), Vec::new());
                while let DrivenTurn::Wait { ms } = owner.turn(&mut waits) {
                    poll_on(&waits, ms, &mut polled);
                }
            });
        }
    )));
    started
}

/// What the callbacks of two peers' puts saw on a listener: the most inside at once, the threads
/// they ran on, and how many ran.
#[cfg(wz_owners)]
#[derive(Default)]
struct Meeting {
    inside: AtomicUsize,
    most: AtomicUsize,
    heard: AtomicUsize,
    threads: std::sync::Mutex<Vec<usize>>,
}

/// A listener read by a driven read armed by `arm`, its faces given to a pool of two owners its
/// driver turns, two peers that each put once, and their callbacks, each waiting until both are
/// inside or `bound` passes. Answers what the callbacks saw and how many owners the pool handed
/// its driver, once both puts are heard and the listener is closed.
#[cfg(wz_owners)]
fn meeting_on(
    arm: impl Fn(&Engine) -> Result<DrivenRun, ProgramTaskRefused>,
    bound: Duration,
) -> (Arc<Meeting>, usize) {
    let pool = {
        let pool = Box::leak(Box::new(crate::engine::owners::OwnerPool::new()));
        pool.name(core::num::NonZeroUsize::new(2))
            .expect("the build holds that many owners");
        &*pool
    };
    let started = driven_pool(pool);
    let (listener, endpoint) = listening_to_own();
    listener.use_pool(pool);
    let meeting = Arc::new(Meeting::default());
    let met = meeting.clone();
    listener
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    if sample.payload != b"m" {
                        return;
                    }
                    let now = met.inside.fetch_add(1, Ordering::SeqCst) + 1;
                    met.most.fetch_max(now, Ordering::SeqCst);
                    met.threads
                        .lock()
                        .unwrap()
                        .push(wz_platform::os::current_word());
                    let until = Instant::now() + bound;
                    while met.most.load(Ordering::SeqCst) < 2 && Instant::now() < until {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    met.inside.fetch_sub(1, Ordering::SeqCst);
                    met.heard.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    let run = arm(&listener).expect("armed");
    let seen = Arc::new(Seen::default());
    let driving = driver(listener.clone(), run, seen);
    let peers = [client(&endpoint, 0xd1), client(&endpoint, 0xd2)];
    for peer in &peers {
        known(peer);
    }
    for peer in &peers {
        put(peer, b"m");
    }
    until("both puts heard", || {
        meeting.heard.load(Ordering::SeqCst) == 2
    });
    SessionDrive::close(&*listener);
    driving.join().expect("the driver ran to its end");
    for peer in &peers {
        SessionDrive::close(&**peer);
    }
    (meeting, started.load(Ordering::SeqCst))
}

/// A driven read armed for the library's driver (`Session::arm_driven_team`) gives its faces
/// to the process's owners as the library's read task does, so the callbacks of two peers run at
/// once, each on the turn of an owner of its own, the owners turned by a driver as well: the pool
/// handed its driver one owner a face, as wide as named. CONTROL: both puts heard. Turned red by a
/// driven read whose faces stay with its seat (`ReadTask::gives_faces`), whose one driver then
/// turns the two faces in turn, the first callback waiting out its bound.
#[cfg(wz_owners)]
#[test]
fn a_driven_teams_owners_run_two_peers_callbacks_at_once() {
    let (meeting, started) = meeting_on(Engine::arm_driven_team, Duration::from_secs(5));
    assert_eq!(
        meeting.heard.load(Ordering::SeqCst),
        2,
        "CONTROL: both puts heard"
    );
    assert_eq!(started, 2, "an owner a face, each handed to the driver");
    assert_eq!(
        meeting.most.load(Ordering::SeqCst),
        2,
        "the two peers' callbacks ran at once"
    );
    let mut threads = meeting.threads.lock().unwrap().clone();
    threads.dedup();
    assert_eq!(threads.len(), 2, "each on a thread of its own");
}

/// A driven team of a session that stated attributes of its read task's threads gives no face to the
/// pool, whose owners have none of them: the program's driver reads every face, on its thread, which
/// is the program's to place. CONTROL: both puts heard. Turned red by a team armed with the pool's
/// owners whatever was stated (`Session::arm_driven`).
#[cfg(all(wz_owners, feature = "task-attributes"))]
#[test]
fn a_driven_team_of_stated_attributes_gives_no_face_to_the_owners() {
    let arm = |engine: &Engine| {
        engine
            .set_read_task_attributes(crate::ThreadAttributes {
                stack_bytes: 1 << 20,
                ..crate::ThreadAttributes::HOST
            })
            .expect("the host takes a stack of 1 MiB");
        engine.arm_driven_team()
    };
    let (meeting, started) = meeting_on(arm, Duration::from_millis(500));
    assert_eq!(
        meeting.heard.load(Ordering::SeqCst),
        2,
        "CONTROL: both puts heard"
    );
    assert_eq!(started, 0, "no owner made");
    assert_eq!(
        meeting.most.load(Ordering::SeqCst),
        1,
        "the callbacks ran in turn, on the driver's thread"
    );
}

/// A driven read armed for a driver of the program's (`Session::arm_driven_reader`) reads its
/// faces alone, as that driver's contract says: no face goes to the pool, no owner is made, and the
/// two peers' callbacks run in turn on the driver's thread. CONTROL: both puts heard. Turned red by
/// a read of the program's driver that gives its faces to the owners (`ReadTask::gives_faces`).
#[cfg(wz_owners)]
#[test]
fn a_driven_read_of_the_programs_gives_no_face_to_the_owners() {
    let (meeting, started) = meeting_on(Engine::arm_driven_reader, Duration::from_millis(500));
    assert_eq!(
        meeting.heard.load(Ordering::SeqCst),
        2,
        "CONTROL: both puts heard"
    );
    assert_eq!(started, 0, "no owner made");
    assert_eq!(
        meeting.most.load(Ordering::SeqCst),
        1,
        "the callbacks ran in turn"
    );
}
