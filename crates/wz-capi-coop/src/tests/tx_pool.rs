// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose links each encode into a transmit ring of their own: a link whose stream has not
//! finished a frame keeps the rest in its own ring, which no other link writes from, so while it
//! owes, a publish reaches the other links at once, whether it may be dropped or not.
//! On the slow link a publish that may be dropped is dropped once its `wait_before_drop` is spent,
//! as upstream's queue drops one only past that deadline, and one that may not
//! waits with nothing of the session held, on the slow link's room for the rest of its
//! `wait_before_close` and not on a clock, and is sent, not lost, once the slow stream takes the
//! rest.
//!
//! The system layer (`docs/deterministic-tests.md` section 4): the kernel's stream buffers are the
//! subject, so the slow stream fills over the host's sockets. Every verdict is a state the sessions
//! hold, never a while of the wall clock: the slow link owes once it owes a frame with nothing
//! left to write it (the publisher's read task stopped), a publish waits once the engine
//! counts its wait (`Takes::slot_waits_begun`), and the good peer heard a publish while the slow
//! peer still read nothing. [`STALL`] only names a wait for the host that never ends.

use crate::EngineHold;
use core::ffi::c_int;
use std::net::SocketAddr;
#[cfg(any(not(feature = "threads"), wz_send_waits))]
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::group_transport::NoGroups;
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::stream_link::{NoDial, StreamDial};
use wz_runtime_posix::host;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;
use wz_session_core::transport_refusal::LinkOpenError;
#[cfg(all(feature = "threads", wz_send_waits))]
use wz_session_core::tx_deadline::PushDeadline;
use wz_session_core::WhatAmI;

#[cfg(feature = "threads")]
use super::host_links;
#[cfg(not(feature = "threads"))]
use super::one_thread::OwnThread;
#[cfg(feature = "threads")]
use super::Engine;
use super::{client_config, config_zid, open_with, LOOPBACK};
use crate::{CoopConfig, Session};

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
    type Stream = host::TcpSocket;
    type Listener = wz_runtime_coop::stream_link::NoListen<host::TcpSocket>;

    fn dial(&self, to: SocketAddr) -> Result<host::TcpSocket, LinkOpenError> {
        let stream = host::TcpDial::DEFAULT.dial(to)?;
        stream
            .hold_receive_buffer(SLOW_RECEIVE_BYTES)
            .map_err(|_| LinkOpenError::Refused)?;
        Ok(stream)
    }
}

/// The slow peer's links: the host's, their streams dialled by [`SlowReader`], held as the engine's
/// form holds a link, read as the one type it composes of them and waited for by their owner.
type SlowLinks = <<IpLinks<host::UdpSocket, SlowReader, NoDial, NoGroups, crate::LinkCount> as crate::ComposedLinks>::Closed as crate::ComposedLinks>::Drawing<host::Entropy>;

/// The slow peer: a client session of [`SlowLinks`] that dials `endpoint`.
fn open_slow(endpoint: String) -> EngineHold<Session<SlowLinks, host::Clock>> {
    Session::open_stated(
        IpLinks::<host::UdpSocket, SlowReader>::new(LOOPBACK, SlowReader)
            .counted_by::<crate::LinkCount>()
            .waited_by_owner()
            .closed()
            .drawing(),
        host::Clock,
        host::Entropy,
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(0xc2),
                ..config
            })
            .dial(vec![endpoint]),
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
fn stepped(config: crate::tests::Stated) -> EngineHold<Engine> {
    let engine = open_with(config);
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    engine
}

/// [`stepped`] over links its owner waits on, whose blocking publish to a full ring probes the
/// faces and waits for its room with nothing of the session held.
#[cfg(feature = "threads")]
fn stepped_probing(config: crate::tests::Stated) -> EngineHold<Engine> {
    let policy = crate::engine::resolve_policy(&config);
    let engine = Engine::open_stated_under(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
    .expect("the session opens");
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    engine
}

/// A listener holds two faces, each link writing from a ring of its own: a good peer, which came
/// first, and a slow one that stops reading. The slow peer's stream is filled until its link owes a frame it
/// has not finished, and the publisher's read task is stopped there, so nothing but a publish
/// writes what the slow link owes. The rest waits in the slow link's own ring, so a droppable
/// publish is sent to the good peer, which hears it, and dropped on the slow face once it waited
/// no longer than its `wait_before_drop` for the slow link's room. A
/// blocking one is sent to the good peer, which hears it while the slow peer still reads nothing,
/// and waits for the slow link's room without holding the session, for the rest of its
/// `wait_before_close`, while the session answers. Once the slow peer reads again it is sent.
/// Turned red by links that share a transmit buffer (`LinkTables::claim`), by a blocking
/// publish that waits with the session held (`Session::until_room`), and by a droppable one that
/// waits past its own deadline or returns still counted as waiting.
#[cfg(feature = "threads")]
#[test]
#[cfg_attr(miri, ignore = "the interpreter has no host sockets")]
fn a_slow_link_fills_its_own_ring_and_a_publish_reaches_the_good_peer_at_once() {
    // A droppable publish waits a millisecond for the slow peer's own stream, extended by no more
    // than the fragments' cap; a blocking one waits long past the test's steps. A lane holds one
    // batch, as a link of the arena does whatever its queue says, so the frame the slow link owes
    // leaves no room where a link has lanes of its own (`link-pipeline`) too.
    let tx_queue = TxQueueConf {
        sizes: [1; wz_session_core::qos::Priority::NUM],
        wait_before_drop_us: DROP_WAIT_US,
        wait_before_close_us: 30_000_000,
        ..client_config().tx_queue
    };
    #[cfg(wz_send_waits)]
    let drop_wait_ms = PushDeadline::drop_wait_us(&tx_queue, usize::MAX).div_ceil(1_000);
    let publisher = stepped_probing(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa1),
                tx_queue,
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
    );
    let endpoint = crate::tests::listened(&publisher)
        .pop()
        .expect("one port is bound");

    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let good = stepped(
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(0xc1),
                ..config
            })
            .dial(vec![endpoint.clone()]),
    );
    let into = heard.clone();
    good.declare_entity_on_wire(
        "demo/pool/**",
        WireKey::literal(),
        None,
        wz_capi_port::EntityOrder::subscriber(
            Locality::Any,
            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                if sample.payload.len() < PAYLOAD {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }
            }),
        ),
    )
    .expect("the good peer declares its subscriber");
    eventually("the good peer's face", || publisher.faces_up() == 1);
    let slow = open_slow(endpoint);
    SessionDrive::start_read_task(&*slow).expect("the slow peer's read task starts");
    eventually("the slow peer's face", || publisher.faces_up() == 2);
    SessionDrive::stop_read_task(&*slow).expect("the slow peer's read task stops");

    #[cfg(wz_send_waits)]
    let takes = &publisher.takes;
    let payload = vec![0x5a; PAYLOAD];
    // How many rounds filled the stream, how many had the slow peer read, and how many tries the
    // kernel ended by giving the slow stream room before the blocking publish waited.
    let (mut rounds, mut nudged, mut lost) = (0usize, 0usize, 0usize);
    let mut sent = Vec::new();
    let mut held = None;
    for attempt in 0..TRIES {
        // The stream is filled until the slow link owes a frame, then the publisher's read task
        // is stopped: once it is, nothing but a publish writes what the link owes, so a link that
        // still owes then owes until a publish writes the rest. A link the read task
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
            "both faces stand once the slow link owes"
        );

        // Nothing writes the rest of the slow link's frame, which waits in the link's own ring,
        // so a droppable publish finds the good face's ring free, and is sent there, and on the
        // slow face waits for room within its own deadline and is dropped once it is spent.
        let dropped = format!("dropped-{attempt}").into_bytes();
        #[cfg(wz_send_waits)]
        let (begun, ended) = (
            takes.slot_waits_begun.load(Ordering::Relaxed),
            takes.slot_waits_ended.load(Ordering::Relaxed),
        );
        #[cfg(wz_send_waits)]
        let made = takes.slot_waits_made.load(Ordering::Acquire);
        let _ = publisher.publish_on_wire_all(
            "demo/pool/dropped",
            &WireKey::literal(),
            &dropped,
            &publish(CongestionControl::Drop),
        );
        #[cfg(wz_send_waits)]
        {
            let waits = takes.slot_waits_begun.load(Ordering::Relaxed) - begun;
            assert!(
                waits <= 1,
                "a droppable publish waits once at most, not {waits} times"
            );
            assert_eq!(
                takes.slot_waits_ended.load(Ordering::Relaxed) - ended,
                waits,
                "a droppable publish returns with its wait ended"
            );
            if takes.slot_waits_made.load(Ordering::Acquire) > made {
                let bound = takes.slot_wait_bound_ms.load(Ordering::Relaxed);
                assert!(
                    u64::try_from(bound).is_ok_and(|bound| bound <= drop_wait_ms),
                    "a droppable publish waits within its wait_before_drop, not {bound} ms"
                );
            }
        }
        sent.push(dropped);
        if publisher.links_owing() == 0 {
            // Its send on the slow face wrote the rest of the frame first, into room the kernel
            // gave the stream meanwhile: the ring is free, and the stream is filled again.
            lost += 1;
            SessionDrive::start_read_task(&*publisher).expect("the publisher's read task starts");
            continue;
        }

        // A blocking publish is sent on the good face too, and waits for the slow link's room.
        let kept = format!("kept-{attempt}").into_bytes();
        #[cfg(wz_send_waits)]
        let begun = takes.slot_waits_begun.load(Ordering::Relaxed);
        #[cfg(wz_send_waits)]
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
        #[cfg(wz_send_waits)]
        {
            eventually("the blocking publish to wait for a slot, or to end", || {
                takes.slot_waits_made.load(Ordering::Acquire) > made || blocking.is_finished()
            });
            assert!(
                takes.slot_waits_made.load(Ordering::Acquire) > made,
                "the blocking publish waits for the slow link's room"
            );
            assert_eq!(
                takes.slot_waits_begun.load(Ordering::Relaxed),
                begun + 1,
                "one publish began to wait"
            );
            // It waits on the slow link's room for what is left of its `wait_before_close`: only the
            // room, or input, ends it before then, and not a clock it looks at. Where droppable sends
            // of other threads would take the room it waits for, it looks at the links itself each
            // tick, since a stack takes bytes long before it reports the room.
            assert!(
                takes.slot_wait_on.load(Ordering::Relaxed) >= 1,
                "the blocking publish waits on the slow link"
            );
            let bound = takes.slot_wait_bound_ms.load(Ordering::Relaxed);
            #[cfg(not(wz_behind_waiters))]
            assert!(
                bound > 1_000,
                "the blocking publish waits for the rest of its wait_before_close, not {bound} ms"
            );
            #[cfg(wz_behind_waiters)]
            assert_eq!(
                u64::try_from(bound).ok(),
                Some(crate::engine::ROOM_LOOK_MS),
                "the blocking publish looks at its links each tick"
            );
        }
        // Where the send waits in its call, the good face was sent the publish before the slow
        // one is asked for room, so its hearing it is the witness that the wait began. Each look of
        // that wait writes what the link owes as far as the stream takes it, which is sooner than
        // the stack reports room: a send whose frame fits in the ring behind the rest is answered
        // while the link still owes, and the stream is filled again.
        #[cfg(not(wz_send_waits))]
        eventually(
            "the good peer to hear the blocking publish, or it to end",
            || holds(&heard, &kept) || blocking.is_finished(),
        );

        // The session answers while the publish waits.
        let up = publisher.faces_up();
        #[cfg(wz_send_waits)]
        assert_eq!(
            takes.slot_waits_begun.load(Ordering::Relaxed)
                - takes.slot_waits_ended.load(Ordering::Relaxed),
            1,
            "the blocking publish still waits once the session answered"
        );
        // One that has not ended by now waited while the session answered.
        #[cfg(not(wz_send_waits))]
        if blocking.is_finished() {
            assert_eq!(
                blocking.join().expect("the blocking publisher"),
                Ok(0),
                "a blocking publish that ended was sent"
            );
            sent.push(kept);
            lost += 1;
            SessionDrive::start_read_task(&*publisher).expect("the publisher's read task starts");
            continue;
        }
        assert_eq!(up, 2, "the session answers while a publish waits");
        held = Some((kept, blocking));
        break;
    }
    let Some((kept, blocking)) = held else {
        panic!(
            "every one of {TRIES} tries ended with the kernel giving the slow stream room while \
             the slow link was judged ({lost} lost)"
        );
    };

    // The slow peer has read nothing since the blocking publish was made, so the good peer hears
    // it, and every one made before it, through the good link's own ring.
    eventually("the good peer to hear the blocking publish", || {
        holds(&heard, &kept)
    });
    for earlier in &sent {
        eventually("the good peer to hear a publish made before it", || {
            holds(&heard, earlier)
        });
    }
    SessionDrive::start_read_task(&*publisher).expect("the publisher's read task starts");
    SessionDrive::start_read_task(&*slow).expect("the slow peer reads again");
    assert_eq!(
        blocking.join().expect("the blocking publisher"),
        Ok(0),
        "the blocking publish is sent"
    );
    SessionDrive::close(&*slow);
    SessionDrive::close(&*good);
    SessionDrive::close(&*publisher);
}

/// The same rings in the form of one thread, each session opened, called and read on a thread of its
/// own ([`OwnThread`]): the slow peer's thread is held in a call, so its session reads nothing but
/// the one message it is told to read when its stream filled with nothing owed, and its stream is
/// filled, one call of the publisher's for each round and its reads between them, until its link
/// owes a frame it has not finished. Then, in the same call of the publisher's thread, a droppable
/// publish is made, waiting for the slow link's room once at most and within its own deadline, and
/// the good peer hears it while the slow peer still reads
/// nothing, as the rest waits in the slow link's own ring. Once the slow peer reads again and the
/// publisher's reads finish the frame, a blocking publish is sent, and the good peer hears it.
/// Turned red by links that share a transmit buffer (`LinkTables::claim`).
#[cfg(not(feature = "threads"))]
#[test]
#[cfg_attr(miri, ignore = "the interpreter has no host sockets")]
fn a_droppable_publish_of_one_thread_reaches_the_good_peer_while_a_slow_link_owes() {
    let publisher = OwnThread::open(move || {
        open_with(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xa1),
                    tx_queue: TxQueueConf {
                        wait_before_drop_us: DROP_WAIT_US,
                        wait_before_close_us: 30_000_000,
                        ..client_config().tx_queue
                    },
                    ..config
                })
                .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        )
    });
    let endpoint = publisher.call(|engine| {
        crate::tests::listened(engine)
            .pop()
            .expect("one port is bound")
    });
    let peer = |id: u8| {
        let endpoint = endpoint.clone();
        OwnThread::open(move || {
            open_with(
                client_config()
                    .with(|config| CoopConfig {
                        zid: config_zid(id),
                        ..config
                    })
                    .dial(vec![endpoint]),
            )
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
                wz_capi_port::EntityOrder::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        if sample.payload.len() < PAYLOAD {
                            into.lock().unwrap().push(sample.payload.to_vec());
                        }
                    }),
                ),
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
        // that owes at its look still owes when the droppable publish after it is made, for only
        // a send writes the rest of its frame and the good face is sent first.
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
            let (begun, ended) = (
                engine.takes.slot_waits_begun.load(Ordering::Relaxed),
                engine.takes.slot_waits_ended.load(Ordering::Relaxed),
            );
            let _ = engine.publish_on_wire_all(
                "demo/pool/dropped",
                &WireKey::literal(),
                b"dropped",
                &publish(CongestionControl::Drop),
            );
            Some((
                up,
                engine.takes.slot_waits_begun.load(Ordering::Relaxed) - begun,
                engine.takes.slot_waits_ended.load(Ordering::Relaxed) - ended,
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
    let (up, waited, ended) = held.unwrap_or_else(|| {
        panic!(
            "the slow peer's link never owed a frame its stream had not finished: {} faces up, \
             the slow peer told to read {nudged} times",
            publisher.call(|engine| engine.faces_up())
        )
    });
    assert_eq!(up, 2, "both faces stand once the slow stream is full");
    assert!(
        waited <= 1,
        "a droppable publish waits once at most, not {waited} times"
    );
    assert_eq!(
        ended, waited,
        "a droppable publish returns with its wait ended"
    );
    // The slow peer's thread still waits in its call, reading nothing.
    eventually("the good peer to hear the droppable publish", || {
        holds(&heard, b"dropped")
    });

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
}
