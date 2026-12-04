// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose links share fewer outbound slots than they are (`TX_POOL_SLOTS`): a link whose
//! stream has not finished a frame holds a slot, and while every slot is so held a publish to
//! another link that may be dropped is dropped without a wait, and one that may not waits for a
//! slot with nothing of the session held, on the slow link's room for the rest of its
//! `wait_before_close` and not on a clock, and is sent, not lost, once the slow stream takes the
//! rest. That wait is the probe stage's, which a session runs only under its `tx-probe` policy:
//! the publisher here states it on, and a build whose policy has only off has no such publish to
//! try.
//!
//! The system layer (`docs/deterministic-tests.md` section 4): the kernel's stream buffers are the
//! subject, so the slow stream fills over the host's sockets. Every verdict is a state the sessions
//! hold, never a while of the wall clock: the slot is held once the slow link owes a frame with
//! nothing left to write it (the publisher's read task stopped), a publish waits once the engine
//! counts its wait (`Takes::slot_waits_begun`), and a sample was never delivered once a sample
//! sent after it on the same stream was. [`STALL`] only names a wait for the host that never ends.

use crate::EngineHold;
use core::ffi::c_int;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SessionEngine, SubscriberSink, WireKey};
use wz_runtime_coop::group_transport::NoGroups;
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::session_drive::LinkOpenError;
use wz_runtime_coop::stream_link::{NoDial, StreamDial};
use wz_runtime_posix::net::PosixUdpSocket;
use wz_runtime_posix::stream::{PosixTcpDial, PosixTcpSocket};
use wz_runtime_posix::{PosixClock, PosixEntropy};
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleView;
use wz_session_core::WhatAmI;

#[cfg(feature = "threads")]
use super::host_links;
#[cfg(not(feature = "threads"))]
use super::one_thread::OwnThread;
#[cfg(feature = "threads")]
use super::Engine;
use super::{client_config, config_zid, open_with, LOOPBACK};
use crate::{CoopConfig, CoopEngine};

/// What one droppable publish that fills the slow stream carries: many frames, so that a few of
/// them fill what the kernel holds for a peer that reads nothing, and one is taken in part.
const PAYLOAD: usize = 60 * 1024;
/// The most rounds of droppable publishes the slow stream is given to fill, over every try.
const FILL_AT_MOST: usize = 4_096;
/// The tries at a blocking publish that waits while the publisher's read task is stopped: a try
/// ends early only when the kernel gave the slow stream room while the publish waited.
#[cfg(feature = "threads")]
const TRIES: usize = 32;
/// How long a wait for an event of the host may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(10);
/// How long a droppable publish waits for a stream that takes nothing: zenoh's default
/// `wait_before_drop`, where the pico profile's waits as long as a blocking one.
const DROP_WAIT_US: u64 = 1_000;
/// What the slow peer's end of its stream holds for its reader. The kernel grows a loopback
/// stream's buffers to megabytes as it fills, and moves bytes on into them after a write was
/// refused, so a stream of the host's own sizes takes many publishes to fill; held to this, it is
/// full a few publishes after the peer stops reading.
const SLOW_RECEIVE_BYTES: c_int = 4096;

/// The host's dial, each stream it opens holding [`SLOW_RECEIVE_BYTES`] for its reader.
#[derive(Debug, Clone, Copy, Default)]
struct SlowReader;

impl StreamDial for SlowReader {
    type Stream = PosixTcpSocket;

    fn dial(&self, to: SocketAddr) -> Result<PosixTcpSocket, LinkOpenError> {
        let stream = PosixTcpDial.dial(to)?;
        stream
            .hold_receive_buffer(SLOW_RECEIVE_BYTES)
            .map_err(|_| LinkOpenError::Refused)?;
        Ok(stream)
    }
}

/// The slow peer's links: the host's, their streams dialled by [`SlowReader`], held as the engine's
/// form holds a link and waited for by their owner.
type SlowLinks = IpLinks<PosixUdpSocket, SlowReader, NoDial, NoGroups, crate::LinkCount>;

/// The slow peer: a client session of [`SlowLinks`] that dials `endpoint`.
fn open_slow(endpoint: String) -> EngineHold<CoopEngine<SlowLinks, PosixClock>> {
    CoopEngine::open(
        IpLinks::<PosixUdpSocket, SlowReader>::new(LOOPBACK, SlowReader)
            .counted_by::<crate::LinkCount>()
            .waited_by_owner(),
        PosixClock,
        PosixEntropy,
        CoopConfig {
            endpoints: vec![endpoint],
            zid: config_zid(0xc2),
            ..client_config()
        },
    )
    .expect("the slow peer's session opens")
}

fn publish(congestion: CongestionControl) -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(congestion)
}

/// Wait until `done`, named stalled past [`STALL`].
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + STALL;
    while !done() {
        assert!(Instant::now() < deadline, "stalled waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Whether `heard` holds `payload`.
fn holds(heard: &Mutex<Vec<Vec<u8>>>, payload: &[u8]) -> bool {
    heard.lock().unwrap().iter().any(|p| p == payload)
}

/// A session stepped by its read task.
#[cfg(feature = "threads")]
fn stepped(config: CoopConfig) -> EngineHold<Engine> {
    let engine = open_with(config);
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    engine
}

/// [`stepped`] under the session's `tx-probe` policy on, whose blocking publish to a short pool
/// probes the faces and waits for a slot with nothing of the session held: `None` in a build
/// whose policy has only off (one that does not carry the capability, `carries-tx-probe`).
#[cfg(feature = "threads")]
fn stepped_probing(config: CoopConfig) -> Option<EngineHold<Engine>> {
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_tx_probe(wz_session_core::policy::TxProbe::On)
        .ok()?;
    let engine = Engine::open_with_policy(
        host_links(LOOPBACK, PosixTcpDial).waited_by_owner(),
        PosixClock,
        PosixEntropy,
        config,
        policy,
    )
    .expect("the session opens");
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    Some(engine)
}

/// A listener of one outbound slot holds two faces: a good peer, which came first, and a slow one
/// that stops reading. The slow peer's stream is filled until its link holds the slot for a frame
/// it has not finished, and the publisher's read task is stopped there, so nothing but a publish
/// writes what the slow link owes. Then a droppable publish is dropped on the good face without a
/// wait, and a blocking one waits for the slot without holding the session, on the slow link's
/// room for the rest of its `wait_before_close`, while the session answers. Once the slow peer
/// reads again the blocking publish is sent: the good peer hears it, and never the dropped one,
/// which was published before it on the same stream. Turned red by a publisher whose probe stage
/// is not turned on by its policy (`probes`).
#[cfg(feature = "threads")]
#[test]
#[cfg_attr(miri, ignore = "the interpreter has no host sockets")]
fn a_blocking_publish_waits_for_a_slot_a_slow_link_holds_and_a_droppable_one_does_not() {
    let mut limits = SessionLimits::defaults();
    if limits.select_tx_pool_slots(1).is_err() {
        // A build that keeps the build's value alone has no pool of one slot to try.
        return;
    }
    let Some(publisher) = stepped_probing(CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        limits,
        // A droppable publish waits at most a millisecond for the slow peer's own stream, which
        // the pool has nothing to do with; a blocking one waits long past the test's steps.
        tx_queue: TxQueueConf {
            wait_before_drop_us: DROP_WAIT_US,
            wait_before_close_us: 30_000_000,
            ..client_config().tx_queue
        },
        ..client_config()
    }) else {
        // A build that does not carry the probe stage's policy has no probing publisher to try.
        return;
    };
    let endpoint = publisher.listening().pop().expect("one port is bound");

    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let good = stepped(CoopConfig {
        endpoints: vec![endpoint.clone()],
        zid: config_zid(0xc1),
        ..client_config()
    });
    let into = heard.clone();
    good.declare_entity_on_wire(
        "demo/pool/**",
        WireKey::literal(),
        None,
        wz_capi_port::EntityOrder::Subscriber {
            allowed_origin: Locality::Any,
            sink: SubscriberSink::shared(move |sample: &dyn SampleView| {
                if sample.payload().len() < PAYLOAD {
                    into.lock().unwrap().push(sample.payload().to_vec());
                }
            }),
        },
    )
    .expect("the good peer declares its subscriber");
    eventually("the good peer's face", || publisher.faces_up() == 1);
    let slow = open_slow(endpoint);
    SessionDrive::start_read_task(&*slow).expect("the slow peer's read task starts");
    eventually("the slow peer's face", || publisher.faces_up() == 2);
    SessionDrive::stop_read_task(&*slow).expect("the slow peer's read task stops");

    let takes = &publisher.takes;
    let payload = vec![0x5a; PAYLOAD];
    // How many rounds filled the stream, how many had the slow peer read, and how many tries the
    // kernel ended by giving the slow stream room while a publish waited.
    let (mut rounds, mut nudged, mut lost) = (0usize, 0usize, 0usize);
    let mut drops = Vec::new();
    let mut held = None;
    for attempt in 0..TRIES {
        // The stream is filled until the slow link owes a frame, then the publisher's read task
        // is stopped: once it is, nothing but a publish writes what the link owes, so a link that
        // still owes then holds the slot until a publish writes the rest. A link the read task
        // finished meanwhile has its task started again and the stream filled on.
        //
        // A stream can also fill with nothing of it owed: the publisher's read task writes the
        // rest of the frame owed, and what room that leaves is under what the stack reports as
        // writable, so every droppable publish after it is refused before a byte of it is
        // written, and the stream stays so for as long as its peer reads nothing. Each round that
        // leaves nothing owed therefore has the slow peer read one message, which gives its
        // stream room again, and hands the stream two publishes, so a stream that took them fills
        // by at least one a round and one that took neither is moved on by the read.
        loop {
            assert!(
                rounds < FILL_AT_MOST,
                "the slow peer's link never owed a frame its stream had not finished: {} faces \
                 up, the slow peer told to read {nudged} times over {rounds} rounds",
                publisher.faces_up()
            );
            rounds += 1;
            for _ in 0..2 {
                let _ = publisher.publish_on_wire_all(
                    "demo/pool/fill",
                    &WireKey::literal(),
                    &payload,
                    &publish(CongestionControl::Drop),
                );
            }
            if publisher.links_owing() == 0 {
                SessionDrive::read(&*slow, true).expect("the slow peer's session is open");
                nudged += 1;
                continue;
            }
            SessionDrive::stop_read_task(&*publisher).expect("the publisher's read task stops");
            if publisher.links_owing() > 0 {
                break;
            }
            SessionDrive::start_read_task(&*publisher).expect("the publisher's read task starts");
        }
        assert_eq!(
            publisher.faces_up(),
            2,
            "both faces stand once the slow link holds the slot"
        );

        // The slot is held and nothing writes the rest of the slow link's frame, so a droppable
        // publish finds no slot on the good face, which comes first, and drops it without a wait.
        let dropped = format!("dropped-{attempt}").into_bytes();
        let begun = takes.slot_waits_begun.load(Ordering::Relaxed);
        let _ = publisher.publish_on_wire_all(
            "demo/pool/dropped",
            &WireKey::literal(),
            &dropped,
            &publish(CongestionControl::Drop),
        );
        assert_eq!(
            takes.slot_waits_begun.load(Ordering::Relaxed),
            begun,
            "a droppable publish waits for no slot"
        );
        drops.push(dropped);
        if publisher.links_owing() == 0 {
            // Its send on the slow face wrote the rest of the frame first, into room the kernel
            // gave the stream meanwhile: the slot is back, and the stream is filled again.
            lost += 1;
            SessionDrive::start_read_task(&*publisher).expect("the publisher's read task starts");
            continue;
        }

        // A blocking publish finds no slot on the good face either, and waits for one.
        let kept = format!("kept-{attempt}").into_bytes();
        let made = takes.slot_waits_made.load(Ordering::Acquire);
        let blocking = {
            let publisher = EngineHold::clone(&publisher);
            let kept = kept.clone();
            std::thread::spawn(move || {
                publisher.publish_on_wire_all(
                    "demo/pool/kept",
                    &WireKey::literal(),
                    &kept,
                    &publish(CongestionControl::Block),
                )
            })
        };
        eventually("the blocking publish to wait for a slot, or to end", || {
            takes.slot_waits_made.load(Ordering::Acquire) > made || blocking.is_finished()
        });
        assert!(
            takes.slot_waits_made.load(Ordering::Acquire) > made,
            "the blocking publish waits for the slot the slow link holds"
        );
        assert_eq!(
            takes.slot_waits_begun.load(Ordering::Relaxed),
            begun + 1,
            "one publish began to wait"
        );
        // It waits on the slow link's room for what is left of its `wait_before_close`: only the
        // room, or input, ends it before then, and not a clock it looks at. Where droppable sends
        // of other threads would take the slot it waits for, it waits for a slot given back, and
        // looks at the links itself each tick, since a stack takes bytes long before it reports
        // the room.
        assert!(
            takes.slot_wait_on.load(Ordering::Relaxed) >= 1,
            "the blocking publish waits on the slow link"
        );
        let bound = takes.slot_wait_bound_ms.load(Ordering::Relaxed);
        #[cfg(not(all(wz_plans, wz_behind_waiters)))]
        assert!(
            bound > 1_000,
            "the blocking publish waits for the rest of its wait_before_close, not {bound} ms"
        );
        #[cfg(all(wz_plans, wz_behind_waiters))]
        assert_eq!(
            u64::try_from(bound).ok(),
            Some(crate::engine::ROOM_LOOK_MS),
            "the blocking publish looks at its links each tick"
        );

        // The session answers while the publish waits.
        let wakes = takes.slot_wakes.load(Ordering::Relaxed);
        let up = publisher.faces_up();
        let waiting = takes.slot_waits_begun.load(Ordering::Relaxed)
            - takes.slot_waits_ended.load(Ordering::Relaxed);
        if takes.slot_wakes.load(Ordering::Relaxed) != wakes {
            // The kernel gave the slow stream room while the publish waited, and the publish
            // woke to it: whether the session answered while the publish waited is not told by
            // this try. The slow peer reads until the publish is sent, and the stream is filled
            // again.
            lost += 1;
            SessionDrive::start_read_task(&*slow).expect("the slow peer reads");
            let _ = blocking.join().expect("the blocking publisher");
            SessionDrive::stop_read_task(&*slow).expect("the slow peer's read task stops");
            SessionDrive::start_read_task(&*publisher).expect("the publisher's read task starts");
            continue;
        }
        assert_eq!(
            waiting, 1,
            "the blocking publish still waits once the session answered"
        );
        assert_eq!(up, 2, "the session answers while a publish waits");
        held = Some((kept, blocking));
        break;
    }
    let Some((kept, blocking)) = held else {
        panic!(
            "every one of {TRIES} tries ended with the kernel giving the slow stream room while \
             the slot was judged ({lost} lost)"
        );
    };

    SessionDrive::start_read_task(&*publisher).expect("the publisher's read task starts");
    SessionDrive::start_read_task(&*slow).expect("the slow peer reads again");
    assert_eq!(
        blocking.join().expect("the blocking publisher"),
        Ok(0),
        "the blocking publish is sent"
    );
    eventually("the good peer to hear the blocking publish", || {
        holds(&heard, &kept)
    });
    // Each droppable publish was made before the blocking one was sent, on the same stream to the
    // good peer: had one been sent, the good peer would have heard it first.
    for dropped in &drops {
        assert!(
            !holds(&heard, dropped),
            "the droppable publish {:?} was dropped on the good face",
            String::from_utf8_lossy(dropped)
        );
    }
    SessionDrive::close(&*slow);
    SessionDrive::close(&*good);
    SessionDrive::close(&*publisher);
}

/// The same pool in the form of one thread, each session opened, called and read on a thread of its
/// own ([`OwnThread`]): the slow peer's thread is held in a call, so its session reads nothing but
/// the one message it is told to read when its stream filled with nothing owed, and its stream is
/// filled, one call of the publisher's for each round and its reads between them, until its link
/// holds the one slot for a frame it has not finished.
/// Then, in the same call of the publisher's thread, a droppable publish is dropped without a
/// wait; once the slow peer reads again and the
/// publisher's reads finish the frame, a blocking publish is sent, and the good peer hears it and
/// never the dropped one.
#[cfg(not(feature = "threads"))]
#[test]
#[cfg_attr(miri, ignore = "the interpreter has no host sockets")]
fn a_droppable_publish_of_one_thread_is_dropped_while_a_slow_link_holds_the_slot() {
    let mut limits = SessionLimits::defaults();
    if limits.select_tx_pool_slots(1).is_err() {
        // A build that keeps the build's value alone has no pool of one slot to try.
        return;
    }
    let publisher = OwnThread::open(move || {
        open_with(CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec!["tcp/127.0.0.1:0".to_owned()],
            limits,
            tx_queue: TxQueueConf {
                wait_before_drop_us: DROP_WAIT_US,
                wait_before_close_us: 30_000_000,
                ..client_config().tx_queue
            },
            ..client_config()
        })
    });
    let endpoint = publisher.call(|engine| engine.listening().pop().expect("one port is bound"));
    let peer = |id: u8| {
        let endpoint = endpoint.clone();
        OwnThread::open(move || {
            open_with(CoopConfig {
                endpoints: vec![endpoint],
                zid: config_zid(id),
                ..client_config()
            })
        })
    };

    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let good = peer(0xc1);
    let into = heard.clone();
    good.call(move |engine| {
        engine
            .declare_entity_on_wire(
                "demo/pool/**",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Subscriber {
                    allowed_origin: Locality::Any,
                    sink: SubscriberSink::shared(move |sample: &dyn SampleView| {
                        if sample.payload().len() < PAYLOAD {
                            into.lock().unwrap().push(sample.payload().to_vec());
                        }
                    }),
                },
            )
            .expect("the good peer declares its subscriber");
    });
    let faces_up = || publisher.call(|engine| engine.faces_up());
    eventually("the good peer's face", || faces_up() == 1);
    let slow = OwnThread::open(move || open_slow(endpoint));
    eventually("the slow peer's face", || faces_up() == 2);
    // The slow peer's thread waits in a call, reading nothing but the one message it is told to.
    enum SlowStep {
        ReadOne,
        Resume,
    }
    let (steps, told) = std::sync::mpsc::channel::<SlowStep>();
    let (read, reads) = std::sync::mpsc::channel::<bool>();
    let paused = slow.hand(move |engine| {
        while let Ok(SlowStep::ReadOne) = told.recv() {
            let _ = read.send(SessionDrive::read(engine, true).is_ok());
        }
    });

    // Filled as the twin of `threads` fills it, each round a call of its own: between two calls
    // the publisher's thread reads, as a program of one thread reads between its calls, so its
    // session keeps its peers' leases and its own while the stream fills. A fill held in one call
    // steps nothing of the session for as long as it runs: no keepalive leaves and no input is
    // read, so one that runs past the lease loses the faces it kept silent, and the blocking
    // publish after it has no good face to reach.
    //
    // A stream can fill with nothing of it owed here too: a send's look for room writes the rest
    // of the frame owed first, and the room that leaves may be under what the stack reports as
    // writable, so every droppable publish after it is refused before a byte of it is written. A
    // round that leaves nothing owed has the slow peer read one message, as the twin's does.
    let payload: Arc<[u8]> = vec![0x5a; PAYLOAD].into();
    let mut nudged = 0usize;
    let mut held = None;
    for _ in 0..FILL_AT_MOST {
        let payload = Arc::clone(&payload);
        // One call of the publisher's thread, which nothing else steps the session on: a link
        // that owes at its look still owes, holding the slot, when the droppable publish after
        // it is made, for only a send writes the rest of its frame and the good face is sent
        // first.
        let judged = publisher.call(move |engine| {
            for _ in 0..2 {
                let _ = engine.publish_on_wire_all(
                    "demo/pool/fill",
                    &WireKey::literal(),
                    &payload,
                    &publish(CongestionControl::Drop),
                );
            }
            if engine.links_owing() == 0 {
                return None;
            }
            let up = engine.faces_up();
            let begun = engine.takes.slot_waits_begun.load(Ordering::Relaxed);
            let _ = engine.publish_on_wire_all(
                "demo/pool/dropped",
                &WireKey::literal(),
                b"dropped",
                &publish(CongestionControl::Drop),
            );
            Some((
                up,
                engine.takes.slot_waits_begun.load(Ordering::Relaxed) - begun,
            ))
        });
        if let Some(judged) = judged {
            held = Some(judged);
            break;
        }
        steps
            .send(SlowStep::ReadOne)
            .expect("the slow peer's thread waits in its call");
        assert!(
            reads.recv().expect("the slow peer's thread read"),
            "the slow peer's session is open"
        );
        nudged += 1;
    }
    let (up, waited) = held.unwrap_or_else(|| {
        panic!(
            "the slow peer's link never owed a frame its stream had not finished: {} faces up, \
             the slow peer told to read {nudged} times",
            publisher.call(|engine| engine.faces_up())
        )
    });
    assert_eq!(up, 2, "both faces stand once the slow stream is full");
    assert_eq!(waited, 0, "a droppable publish waits for no slot");

    steps
        .send(SlowStep::Resume)
        .expect("the slow peer's thread waits to read again");
    paused.recv().expect("the slow peer's thread reads again");
    eventually("the slow link to finish its frame", || {
        publisher.call(|engine| engine.links_owing()) == 0
    });
    // A good face lost by now would leave the blocking publish nothing to reach but the slow one,
    // and the wait below would name the wrong step.
    assert_eq!(
        faces_up(),
        2,
        "both faces stand once the slow link finished its frame"
    );
    let sent = publisher.call(|engine| {
        engine.publish_on_wire_all(
            "demo/pool/kept",
            &WireKey::literal(),
            b"kept",
            &publish(CongestionControl::Block),
        )
    });
    assert_eq!(sent, Ok(0), "the blocking publish is sent");
    eventually("the good peer to hear the blocking publish", || {
        holds(&heard, b"kept")
    });
    // The droppable publish was made before the blocking one, on the same stream to the good
    // peer: had it been sent, the good peer would have heard it first.
    assert!(
        !holds(&heard, b"dropped"),
        "the droppable publish was dropped on the good face"
    );
}
