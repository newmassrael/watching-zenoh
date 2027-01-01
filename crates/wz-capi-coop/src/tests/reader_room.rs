// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A send the session's reader makes, from a callback of what it read, waits for no room: a
//! blocking put whose link has none is refused to the callback at once (`FanoutError::NoRoom`),
//! and a droppable one is dropped and told at once under pico's queue (`FanoutError::HeldConduit`),
//! whatever the session's `tx-expiry-keeps-session` policy, and the session is kept, as the room
//! the link lacks is made by the reads of a peer that may be waiting for this reader's own. Every
//! put a callback was answered as sent reaches its peer, and no refused one does.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list: a peer that
//! stops reading is a stream whose room the world withholds, and a wait for that room spends its
//! whole bound of the session's clock, so a reader that waited would be read off the clock.

#[cfg(feature = "listen")]
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{FanoutError, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;
#[cfg(feature = "listen")]
use wz_session_core::WhatAmI;

#[cfg(feature = "listen")]
use super::client_config;
#[cfg(feature = "listen")]
use super::sim::SESSION_HOST;
use super::sim::{each_seed, IpEngine, Sim, STAND_IN_AT};
use super::{config_zid, CatchAll, Command, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// How long a blocking put waits for room in all, in microseconds: what a reader that waited
/// would spend of the clock.
const CLOSE_WAIT_US: u64 = 2_000_000;
/// The samples each test hands a session's callbacks while its link has no room.
const COUNT: u8 = 6;
/// How many times a sample of the two sessions' test is answered back and forth.
#[cfg(feature = "listen")]
const HOPS: u8 = 4;

/// A put under `congestion` that reaches the session's peers alone.
fn put(congestion: CongestionControl) -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(congestion)
}

/// A blocking put that reaches the session's peers alone.
fn blocking() -> PublishOptions<'static> {
    put(CongestionControl::Block)
}

/// pico's queue profile, as the package library opens its sessions, whose expiry keeps the
/// session when `keeps` and closes it otherwise, as upstream's does, the whole wait
/// [`CLOSE_WAIT_US`]. A lane holds one batch, as a link of the arena does whatever its queue says,
/// so the [`COUNT`] answers fill a link with lanes of its own (`link-pipeline`) too.
fn queue(keeps: bool) -> TxQueueConf {
    TxQueueConf {
        sizes: [1; wz_session_core::qos::Priority::NUM],
        wait_before_close_us: CLOSE_WAIT_US,
        expiry_keeps_session: keeps,
        ..TxQueueConf::pico_of_snapshot(
            &SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        )
    }
}

/// What a session's callbacks came to: every payload they were handed, and of the puts they made,
/// the payloads the session answered as sent and those it refused, with each refusal.
#[derive(Default)]
struct Answers {
    heard: Vec<Vec<u8>>,
    sent: Vec<Vec<u8>>,
    refused: Vec<(Vec<u8>, FanoutError)>,
}

type Shared = Arc<Mutex<Answers>>;

/// Declare on `engine` a subscriber of `key` whose callback answers each sample whose first byte
/// is under `hops` with a put on `to` under `congestion` of the same payload, its first byte one
/// more, and notes what the session answered.
fn answering(
    engine: &EngineHold<IpEngine>,
    key: &'static str,
    to: &'static str,
    hops: u8,
    congestion: CongestionControl,
) -> Shared {
    let answers: Shared = Arc::default();
    let session = EngineHold::downgrade(engine);
    let into = answers.clone();
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let mut next = sample.payload.to_vec();
                    into.lock().unwrap().heard.push(next.clone());
                    let Some(hop) = next.first_mut() else {
                        return;
                    };
                    if *hop >= hops {
                        return;
                    }
                    *hop += 1;
                    let Some(engine) = session.upgrade() else {
                        return;
                    };
                    let answer = engine.publish_on_wire_all(
                        to,
                        &WireKey::literal(),
                        &next,
                        &put(congestion),
                    );
                    let mut answers = into.lock().unwrap();
                    match answer {
                        Ok(_) => answers.sent.push(next),
                        Err(why) => answers.refused.push((next, why)),
                    }
                }),
            ),
        )
        .expect("the session declares the subscriber");
    answers
}

/// What every reader's callbacks hold once the link they put on had no room: each put was
/// answered as sent or refused as `told`, at least one was refused (the CONTROL that the link
/// filled), and what reached the peer, `arrived`, is exactly the puts answered as sent, in order.
fn assert_refused(answers: &Answers, told: FanoutError, arrived: &[Vec<u8>], who: &str) {
    assert!(
        !answers.refused.is_empty(),
        "CONTROL: {who}'s link filled and a callback's put found no room"
    );
    for (payload, why) in &answers.refused {
        assert_eq!(
            *why, told,
            "{who}'s callback was refused {payload:?} otherwise than for room"
        );
        assert!(
            !arrived.contains(payload),
            "{who}'s refused put {payload:?} reached the peer"
        );
    }
    assert_eq!(
        arrived, answers.sent,
        "the peer of {who} did not receive exactly the puts answered as sent"
    );
}

/// A client publisher whose expiry keeps its session when `keeps` brings its session up with the
/// stand-in, whose link then takes nothing more, and is handed [`COUNT`] samples in one frame,
/// each answered by its callback with a put under `congestion`: the session is kept and its reader
/// waits for nothing. Once the peer reads again the session rests, and what reached the peer is
/// exactly the puts answered as sent, every other told as `told` and, where it may be dropped, lost
/// on the link once, a callback's as the program's own after them.
fn callbacks_on_a_full_link(
    seed: u64,
    keeps: bool,
    congestion: CongestionControl,
    told: FanoutError,
) {
    let sim = Sim::new(seed);
    let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let publisher = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                tx_queue: queue(keeps),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xbd),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    let declares_before = peer.seen(|seen| seen.declares);
    let answers = answering(&publisher, "demo/ask", "demo/answer", u8::MAX, congestion);
    sim.reads_until(&publisher, "the peer to see the subscriber", || {
        peer.seen(|seen| seen.declares) > declares_before
    });
    sim.rest(&publisher);
    sim.withhold_room(STAND_IN_AT);
    let clock = sim.clock();
    let started = clock.now_us();
    peer.send(Command::PushBatch("demo/ask", COUNT));
    sim.reads_until(&publisher, "every sample handed to the callback", || {
        answers.lock().unwrap().heard.len() == usize::from(COUNT)
    });
    let took_us = clock.now_us() - started;
    assert!(
        !SessionDrive::is_closed(&*publisher),
        "a callback's put with no room closed the session (keeps {keeps})"
    );
    assert!(
        took_us < CLOSE_WAIT_US,
        "the reader waited {took_us} us for room (keeps {keeps})"
    );
    #[cfg(feature = "link-facts")]
    {
        let lost =
            || wz_capi_port::SessionApi::session_link_counts(&*publisher).messages_lost_this_life;
        let by_callbacks = answers.lock().unwrap().refused.len() as u64;
        let counted = match congestion {
            CongestionControl::Drop => by_callbacks,
            _ => 0,
        };
        assert_eq!(lost(), counted, "one its caller keeps is lost on no link");
        if congestion == CongestionControl::Drop {
            let own = publisher.publish_on_wire_all(
                "demo/own",
                &WireKey::literal(),
                &[0],
                &put(congestion),
            );
            assert_eq!(own, Err(told), "CONTROL: the program's own put finds none");
            assert_eq!(lost(), by_callbacks + 1, "the program's own put, once");
        }
    }
    sim.give_room(STAND_IN_AT);
    sim.rest(&publisher);
    let arrived: Vec<Vec<u8>> = peer.seen(|seen| {
        seen.samples
            .iter()
            .filter(|(key, _)| key == "demo/answer")
            .map(|(_, payload)| payload.clone())
            .collect()
    });
    let answers = answers.lock().unwrap();
    assert_eq!(
        answers.sent.len() + answers.refused.len(),
        usize::from(COUNT),
        "CONTROL: every sample's callback put once"
    );
    assert_refused(&answers, told, &arrived, "the publisher");
    assert!(!SessionDrive::is_closed(&*publisher), "the session is kept");
}

/// A callback's blocking put that finds its link with no room is refused for room at once, the
/// session kept, whether its expiry policy keeps the session or closes it as upstream's does, and
/// every put answered as sent arrives. Turned red by a reader that waits for room (the clock
/// moves by the whole wait), a want of room the expiry settles (the session closes under
/// upstream's policy, or the refusal is `Expired`), a refused put the link sends after all, or one
/// counted lost on it.
#[test]
fn a_callbacks_blocking_put_on_a_full_link_is_refused_for_room_and_the_session_kept() {
    let (block, told) = (CongestionControl::Block, FanoutError::NoRoom);
    each_seed(|seed| {
        callbacks_on_a_full_link(seed, true, block, told);
        callbacks_on_a_full_link(seed, false, block, told);
    });
}

/// A callback's droppable put that finds its link with no room is dropped at once and its caller
/// told, as pico's queue tells of a drop, and every put answered as sent arrives. Turned red by a
/// drop on the session's reader answered as sent, or by one its link does not count lost.
#[test]
fn a_callbacks_droppable_put_on_a_full_link_is_dropped_and_told_at_once() {
    each_seed(|seed| {
        callbacks_on_a_full_link(
            seed,
            false,
            CongestionControl::Drop,
            FanoutError::HeldConduit,
        );
    });
}

/// The host of the second session of the two sessions' test.
#[cfg(feature = "listen")]
const CLIENT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// Two sessions each send the other [`COUNT`] samples, and then each link takes nothing more in
/// either direction: each session's reader reads the other's samples and its callbacks answer
/// each with a blocking put back, which finds no room, as two peers whose readers each wait for
/// the other's would. Once the links take bytes again the samples go back and forth up to
/// [`HOPS`] times and the sessions rest.
#[cfg(feature = "listen")]
fn mutual_fill(seed: u64, keeps: bool) {
    let sim = Sim::new(seed);
    let at = SocketAddr::new(SESSION_HOST, 7447);
    let open = |host: IpAddr, config: crate::tests::Stated| sim.open_ip_on(host, config);
    let listener = open(
        SESSION_HOST,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                tx_queue: queue(keeps),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{at}")]),
    );
    let to_listener = answering(
        &listener,
        "demo/fill/l",
        "demo/fill/c",
        HOPS,
        CongestionControl::Block,
    );
    let client = {
        let _listener_turned = sim.beside(&listener);
        open(
            CLIENT_HOST,
            client_config()
                .with(|config| CoopConfig {
                    tx_queue: queue(keeps),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![format!("tcp/{at}")]),
        )
    };
    let to_client = answering(
        &client,
        "demo/fill/c",
        "demo/fill/l",
        HOPS,
        CongestionControl::Block,
    );
    let _client_turned = sim.beside(&client);
    sim.steps_until(
        &listener,
        0,
        "the listener to hold the client's face",
        || listener.faces_up() == 1,
    );
    sim.rest(&listener);
    let client_at = sim
        .dialled_from(CLIENT_HOST, at)
        .expect("CONTROL: the client dialled the listener");
    for n in 0..COUNT {
        listener
            .publish_on_wire_all("demo/fill/c", &WireKey::literal(), &[0, 0, n], &blocking())
            .expect("CONTROL: a put on a link with room is sent");
        client
            .publish_on_wire_all("demo/fill/l", &WireKey::literal(), &[0, 1, n], &blocking())
            .expect("CONTROL: a put on a link with room is sent");
    }
    sim.withhold_room(at);
    sim.withhold_room(client_at);
    let clock = sim.clock();
    let started = clock.now_us();
    sim.steps_until(
        &listener,
        0,
        "each session's reader to read the other's samples",
        || {
            to_listener.lock().unwrap().heard.len() >= usize::from(COUNT)
                && to_client.lock().unwrap().heard.len() >= usize::from(COUNT)
        },
    );
    let took_us = clock.now_us() - started;
    assert!(
        took_us < CLOSE_WAIT_US,
        "a reader waited {took_us} us for room (keeps {keeps})"
    );
    assert!(
        !SessionDrive::is_closed(&*listener) && !SessionDrive::is_closed(&*client),
        "a callback's put with no room closed a session (keeps {keeps})"
    );
    sim.give_room(at);
    sim.give_room(client_at);
    sim.rest(&listener);
    let (to_listener, to_client) = (to_listener.lock().unwrap(), to_client.lock().unwrap());
    // What each session heard of the other's callbacks: every sample past its first send.
    let answered = |answers: &Answers| -> Vec<Vec<u8>> {
        answers
            .heard
            .iter()
            .filter(|payload| payload.first().is_some_and(|hop| *hop > 0))
            .cloned()
            .collect()
    };
    let told = FanoutError::NoRoom;
    assert_refused(&to_listener, told, &answered(&to_client), "the listener");
    assert_refused(&to_client, told, &answered(&to_listener), "the client");
    assert!(
        !SessionDrive::is_closed(&*listener) && !SessionDrive::is_closed(&*client),
        "the sessions are kept"
    );
}

/// Two sessions whose readers each answer the other's samples with blocking puts, every link
/// full in both directions, are each refused for room and kept, under either expiry policy, and
/// each receives exactly the puts the other was answered as sent. Turned red by a reader that
/// waits for the room the other's reader would make (the clock moves by the whole wait), a want
/// of room the expiry settles (a session closes under upstream's policy, or the refusal is
/// `Expired`), or a refused put the link sends after all.
#[cfg(feature = "listen")]
#[test]
fn two_sessions_whose_readers_fill_each_others_links_are_each_refused_for_room() {
    each_seed(|seed| {
        mutual_fill(seed, true);
        mutual_fill(seed, false);
    });
}

/// A callback's blocking put on a face where a send of the program's thread waits in line behind
/// another is not held back by the line: the reader stands in no line and is passed over on no
/// face, so the put is sent as it is with no send waiting and reaches the peer. The program's
/// send stays behind the line until the send ahead of it has gone, and is sent then. The wait is
/// long and the link has room throughout, so only the line holds the program's send. CONTROL: the
/// program's send stood back in the generation after the one ahead. Turned red by a reader passed
/// over for the line (`Session::passes_over`: the callback's put refused for room on a link
/// that has it), or a program's send that leaves the line before the send ahead of it.
#[cfg(wz_behind_waiters)]
#[test]
fn a_callbacks_blocking_put_is_not_held_back_by_a_faces_line() {
    use std::time::{Duration, Instant};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let publisher = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    lease_ms: 60_000,
                    tx_queue: TxQueueConf {
                        wait_before_close_us: 30_000_000,
                        ..queue(true)
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xbe),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let declares_before = peer.seen(|seen| seen.declares);
        let answers = answering(
            &publisher,
            "demo/ask",
            "demo/answer",
            u8::MAX,
            CongestionControl::Block,
        );
        sim.reads_until(&publisher, "the peer to see the subscriber", || {
            peer.seen(|seen| seen.declares) > declares_before
        });
        sim.rest(&publisher);
        // A sleep in the line ends with the next look at the KeepAlives where a send makes them
        // (`Session::keep_in_wait`), and at the clock's first instant that look is due at once.
        sim.clock().advance_ms(5);
        let ahead = publisher.waits_in_line(0);
        let app = {
            let behind = EngineHold::clone(&publisher);
            std::thread::spawn(move || {
                behind.publish_on_wire_all("demo/app", &WireKey::literal(), b"app", &blocking())
            })
        };
        let bound = Instant::now() + Duration::from_secs(30);
        // Passed over on its one face, it sleeps for what is left of its wait, or until the next look at
        // the KeepAlives, a quarter of a second away, and not for a look at its link's room.
        const PAST_A_LOOK_US: u64 = 100_000;
        let sleep_us = || publisher.last_sleep_us();
        while !app.is_finished() && sleep_us() <= PAST_A_LOOK_US && Instant::now() < bound {
            std::thread::yield_now();
        }
        assert!(
            sleep_us() > PAST_A_LOOK_US,
            "a send passed over sleeps until the line moves, not {} us",
            sleep_us()
        );
        assert_eq!(
            publisher.line_of(0),
            (1, 1, false),
            "CONTROL: the program's send stands in the generation after the one ahead"
        );
        peer.send(Command::PushBatch("demo/ask", 1));
        sim.reads_until(&publisher, "the sample handed to the callback", || {
            answers.lock().unwrap().heard.len() == 1
        });
        let still_behind = !app.is_finished();
        drop(ahead);
        while !app.is_finished() && Instant::now() < bound {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            app.is_finished(),
            "the program's send returned once the line moved"
        );
        let app_answer = app.join().expect("the program's thread ends");
        sim.rest(&publisher);
        let heard = |key: &str| -> Vec<Vec<u8>> {
            peer.seen(|seen| {
                seen.samples
                    .iter()
                    .filter(|(heard, _)| heard == key)
                    .map(|(_, payload)| payload.clone())
                    .collect()
            })
        };
        let answers = answers.lock().unwrap();
        assert!(
            answers.refused.is_empty(),
            "the callback's put was refused beside the line: {:?}",
            answers.refused
        );
        assert_eq!(
            answers.sent,
            vec![vec![1]],
            "the callback's put was answered as sent"
        );
        assert_eq!(
            heard("demo/answer"),
            answers.sent,
            "the callback's put reached the peer"
        );
        assert!(
            still_behind,
            "the program's send left the line before the send ahead of it"
        );
        assert!(
            app_answer.is_ok(),
            "the program's send failed once served: {app_answer:?}"
        );
        assert_eq!(
            heard("demo/app"),
            vec![b"app".to_vec()],
            "the program's send reached the peer once"
        );
        let (first, second, _) = publisher.line_of(0);
        assert_eq!((first, second), (0, 0), "no send is left in the line");
    });
}

/// A subscriber on `key` declared on the wire whose callback hears nothing the test reads.
#[cfg(not(wz_told_at_once))]
fn silent_subscriber(engine: &EngineHold<IpEngine>, key: &str) -> wz_capi_port::EntityRow {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the session declares the subscriber")
        .id
}

/// A callback that retracts a subscriber once its own blocking put found no room has the
/// retraction reach the peer once the link has room again: a retraction is told to its face or
/// owed to it, never counted as told when its send found no room. CONTROL: a put of the callback
/// was refused for room before the retraction was made, and the retraction is answered as made.
/// Turned red by a retraction whose send found no room and was taken as sent
/// (`replay::send_change`), which the peer never hears. A session that keeps nothing of what its
/// link was told ends the link instead (the tests of `wz_told_at_once` below).
#[cfg(not(wz_told_at_once))]
#[test]
fn a_callbacks_retraction_on_a_full_link_reaches_the_peer_once_it_has_room() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let session = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    tx_queue: queue(true),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc0),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let told_before = peer.seen(|seen| seen.subscribers.len());
        let victim = silent_subscriber(&session, "demo/victim");
        sim.reads_until(&session, "the peer to see the victim", || {
            peer.seen(|seen| seen.subscribers.len()) > told_before
        });
        let victim_id = peer.seen(|seen| seen.subscribers[told_before]);
        let held = Arc::new(Mutex::new(Some(victim)));
        let retracted: Arc<Mutex<Option<wz_capi_port::Retraction>>> = Arc::default();
        let refused = Arc::new(Mutex::new(0usize));
        let heard = Arc::new(Mutex::new(0u8));
        let weak = EngineHold::downgrade(&session);
        let (into_held, into_retracted, into_refused, into_heard) = (
            held.clone(),
            retracted.clone(),
            refused.clone(),
            heard.clone(),
        );
        session
            .declare_entity_on_wire(
                "demo/ask",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        *into_heard.lock().unwrap() += 1;
                        let Some(engine) = weak.upgrade() else {
                            return;
                        };
                        let put = engine.publish_on_wire_all(
                            "demo/answer",
                            &WireKey::literal(),
                            sample.payload,
                            &blocking(),
                        );
                        if !matches!(put, Err(FanoutError::NoRoom)) {
                            return;
                        }
                        *into_refused.lock().unwrap() += 1;
                        if let Some(row) = into_held.lock().unwrap().take() {
                            *into_retracted.lock().unwrap() = Some(engine.undeclare_entity(row));
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&session, "the peer to see the asking subscriber", || {
            peer.seen(|seen| seen.subscribers.len()) > told_before + 1
        });
        sim.rest(&session);
        sim.withhold_room(STAND_IN_AT);
        peer.send(Command::PushBatch("demo/ask", COUNT));
        sim.reads_until(&session, "every sample handed to the callback", || {
            *heard.lock().unwrap() == COUNT
        });
        assert!(
            *refused.lock().unwrap() > 0,
            "CONTROL: a put of the callback found no room (seed {seed:#x})"
        );
        assert_eq!(
            *retracted.lock().unwrap(),
            Some(wz_capi_port::Retraction::Retracted),
            "CONTROL: the retraction is made with no room (seed {seed:#x})"
        );
        sim.give_room(STAND_IN_AT);
        sim.rest(&session);
        assert_eq!(
            peer.seen(|seen| seen.undeclared_subscribers.clone()),
            vec![victim_id],
            "the retraction reaches the peer once the link has room (seed {seed:#x})"
        );
        assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    });
}

/// A callback that declares a subscriber once its own blocking put found no room has the
/// declaration reach the peer once the link has room again, in every form that keeps what its
/// link was told: a declaration whose send found no room stays owed to the face and is written by
/// the face's read, never taken as told. CONTROL: a put of the callback was refused for room before the declaration was made, and
/// the declaration is answered as made. Turned red by a declaration taken as told when its send
/// found no room (`TriedSend::answer`), or by a face left owing that no read writes
/// (`Session::note_owing`, `owed::OwesMark::tell_told`).
#[cfg(not(wz_told_at_once))]
#[test]
fn a_callbacks_declaration_on_a_full_link_reaches_the_peer_once_it_has_room() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let session = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    tx_queue: queue(true),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc2),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let told_before = peer.seen(|seen| seen.subscribers.len());
        let declared: Arc<Mutex<Option<bool>>> = Arc::default();
        let refused = Arc::new(Mutex::new(0usize));
        let heard = Arc::new(Mutex::new(0u8));
        let weak = EngineHold::downgrade(&session);
        let (into_declared, into_refused, into_heard) =
            (declared.clone(), refused.clone(), heard.clone());
        session
            .declare_entity_on_wire(
                "demo/ask",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        *into_heard.lock().unwrap() += 1;
                        let Some(engine) = weak.upgrade() else {
                            return;
                        };
                        let put = engine.publish_on_wire_all(
                            "demo/answer",
                            &WireKey::literal(),
                            sample.payload,
                            &blocking(),
                        );
                        if !matches!(put, Err(FanoutError::NoRoom)) {
                            return;
                        }
                        *into_refused.lock().unwrap() += 1;
                        let mut declared = into_declared.lock().unwrap();
                        if declared.is_none() {
                            let made = engine.declare_entity_on_wire(
                                "demo/late",
                                WireKey::literal(),
                                None,
                                wz_capi_port::ListenerAsk::subscriber(
                                    Locality::Any,
                                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                                ),
                            );
                            *declared = Some(made.is_ok());
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&session, "the peer to see the asking subscriber", || {
            peer.seen(|seen| seen.subscribers.len()) > told_before
        });
        sim.rest(&session);
        sim.withhold_room(STAND_IN_AT);
        peer.send(Command::PushBatch("demo/ask", COUNT));
        sim.reads_until(&session, "every sample handed to the callback", || {
            *heard.lock().unwrap() == COUNT
        });
        assert!(
            *refused.lock().unwrap() > 0,
            "CONTROL: a put of the callback found no room (seed {seed:#x})"
        );
        assert_eq!(
            *declared.lock().unwrap(),
            Some(true),
            "CONTROL: the declaration is made with no room (seed {seed:#x})"
        );
        sim.give_room(STAND_IN_AT);
        sim.rest(&session);
        assert_eq!(
            peer.seen(|seen| seen.subscribers.len()),
            told_before + 2,
            "the declaration reaches the peer once the link has room (seed {seed:#x})"
        );
        assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    });
}

/// A subscriber on `key` declared on the wire whose callback, handed each sample, makes a blocking
/// put on `demo/answer` and notes whether it was refused for room, then, on the first refusal,
/// runs `on_refused` once with the session.
#[cfg(wz_told_at_once)]
fn refusing_subscriber(
    engine: &EngineHold<IpEngine>,
    key: &str,
    refusals: Arc<Mutex<Vec<bool>>>,
    on_refused: impl Fn(&EngineHold<IpEngine>) + Send + Sync + 'static,
) {
    let weak = EngineHold::downgrade(engine);
    let once = Mutex::new(false);
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let Some(engine) = weak.upgrade() else {
                        return;
                    };
                    let put = engine.publish_on_wire_all(
                        "demo/answer",
                        &WireKey::literal(),
                        sample.payload,
                        &blocking(),
                    );
                    let refused = matches!(put, Err(FanoutError::NoRoom));
                    refusals.lock().unwrap().push(refused);
                    let mut ran = once.lock().unwrap();
                    if refused && !*ran {
                        *ran = true;
                        on_refused(&engine);
                    }
                }),
            ),
        )
        .expect("the session declares the subscriber");
}

/// A declaration of a silent subscriber on `key` made on `engine`: what the session answered.
#[cfg(wz_told_at_once)]
fn declare_silent(
    engine: &EngineHold<IpEngine>,
    key: &str,
) -> Result<wz_capi_port::EntityRow, wz_capi_port::Refusal> {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .map(|declared| declared.id)
}

/// What a callback's change of the declarations comes to where nothing is kept of what the one
/// link was told: the session, dialling the stand-in at `STAND_IN_AT` as `zid`, has `change`
/// made by a callback on the first sample whose put found no room, and the link is lost for it at
/// once, the reader having waited for no room; then a new stand-in takes the link the session
/// dials again. What it returns: the subscribers the first stand-in was told, those the session
/// told before the test's, the subscribers the second was told, and what `change` answered.
#[cfg(wz_told_at_once)]
fn resynced<T: Send + 'static>(
    seed: u64,
    zid: u8,
    change: impl Fn(&EngineHold<IpEngine>) -> T + Send + Sync + 'static,
) -> (usize, usize, usize, Option<T>) {
    let sim = Sim::new(seed);
    let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let session = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                tx_queue: queue(true),
                redial_ms: core::num::NonZeroU64::new(50),
                open_timeout_ms: 300,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(zid),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    #[cfg(feature = "connectivity")]
    let causes = super::sim::departure_causes(&session);
    let told_before = peer.seen(|seen| seen.subscribers.len());
    let refusals: Arc<Mutex<Vec<bool>>> = Arc::default();
    let made: Arc<Mutex<Option<T>>> = Arc::default();
    let into_made = made.clone();
    refusing_subscriber(&session, "demo/ask", refusals.clone(), move |engine| {
        *into_made.lock().unwrap() = Some(change(engine));
    });
    sim.reads_until(&session, "the peer to see the asking subscriber", || {
        peer.seen(|seen| seen.subscribers.len()) > told_before
    });
    sim.rest(&session);
    sim.withhold_room(STAND_IN_AT);
    let before_us = sim.clock().now_us();
    peer.send(Command::PushBatch("demo/ask", COUNT));
    sim.reads_until(&session, "the link to be lost for the change", || {
        session.faces_up() == 0
    });
    assert!(
        refusals.lock().unwrap().contains(&true),
        "CONTROL: a put of the callback found no room (seed {seed:#x})"
    );
    assert!(
        sim.clock().now_us().saturating_sub(before_us) < CLOSE_WAIT_US,
        "the reader waited for no room (seed {seed:#x})"
    );
    #[cfg(feature = "connectivity")]
    assert_eq!(
        *causes.lock().unwrap(),
        vec![wz_session_core::link::LinkCause::new(
            wz_session_core::link::LinkCauseKind::Resync,
            0
        )],
        "the link's departure tells why it was ended (seed {seed:#x})"
    );
    let first = peer.seen(|seen| seen.subscribers.len());
    drop(peer);
    sim.give_room(STAND_IN_AT);
    let next = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    sim.steps_with_time(&session, 10, "the link to be dialled again", || {
        session.faces_up() == 1
    });
    sim.rest(&session);
    assert!(
        next.seen(|seen| seen.undeclared_subscribers.is_empty()),
        "the next link's peer is told no retraction (seed {seed:#x})"
    );
    assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    let second = next.seen(|seen| seen.subscribers.len());
    let made = made.lock().unwrap().take();
    (first, told_before, second, made)
}

/// Where nothing is kept of what the one link was told, a callback's declaration the link has no
/// room for ends the link at once, the reader waiting for no room, and the link dialled next is
/// told it with every row that stands. CONTROL: the declaration is made, and the callback's put
/// found no room first. Turned red by a declaration that waits for the link's room on the reader
/// (`at_once::send` reading no reader in the seat), which spends the clock, by one that ends the
/// link with no cause or another, or by one refused to the program (`at_once::send` answering the
/// end as a refusal), which the next link is never told.
#[cfg(wz_told_at_once)]
#[test]
fn a_callbacks_declaration_with_no_room_is_told_over_the_next_link() {
    each_seed(|seed| {
        // Not the stand-in's (`ROUTER_ZID`): an Init of the node's own zid is refused.
        let (first, told_before, second, made) = resynced(seed, 0xc6, |engine| {
            declare_silent(engine, "demo/late").is_ok()
        });
        assert_eq!(
            made,
            Some(true),
            "CONTROL: the declaration is made (seed {seed:#x})"
        );
        assert_eq!(
            first,
            told_before + 1,
            "the link that had no room is told nothing of it (seed {seed:#x})"
        );
        assert_eq!(
            second,
            told_before + 2,
            "the next link is told it with the row that stood (seed {seed:#x})"
        );
    });
}

/// Where nothing is kept of what the one link was told, a callback that declares a subscriber its
/// link has no room for and retracts it has the link ended for the declaration, and the next link
/// is told neither. CONTROL: both are answered as made. Turned red by a retraction that tells the
/// next link's peer of a row it never held, or a declaration still told once retracted.
#[cfg(wz_told_at_once)]
#[test]
fn a_callbacks_declaration_retracted_after_its_link_ended_reaches_no_peer() {
    each_seed(|seed| {
        let (first, told_before, second, made) = resynced(seed, 0xc4, |engine| {
            let declared = declare_silent(engine, "demo/late");
            let made = declared.is_ok();
            (made, declared.ok().map(|row| engine.undeclare_entity(row)))
        });
        assert_eq!(
            made,
            Some((true, Some(wz_capi_port::Retraction::Retracted))),
            "CONTROL: the declaration and its retraction are made (seed {seed:#x})"
        );
        assert_eq!(
            first,
            told_before + 1,
            "the first link is told neither (seed {seed:#x})"
        );
        assert_eq!(
            second,
            told_before + 1,
            "the next link is told the row that stood alone (seed {seed:#x})"
        );
    });
}

/// A peer's Interest read while the link has no room for its answer is answered whole once the
/// link has room: each declaration it asks for and its `DeclareFinal`, none dropped for room. The
/// answer is past what the link keeps, so its sends find no room partway; over datagrams
/// one of few declarations, which one frame holds whole, is asked too. CONTROL: the same
/// Interest asked with room is answered whole. Turned red by an answer whose sends found no room
/// and were taken as sent (`DeclareReplySink` of the link's actions, which answered nothing), so
/// the peer waits for a Final that never comes, and by a frame of the answer let go as its window
/// closes (`SessionLinkActions::close_burst`), its sends taken as sent.
#[cfg(feature = "interest-answer")]
#[test]
fn a_peers_interest_read_on_a_full_link_is_answered_whole_once_it_has_room() {
    /// The Interest asked with room, and the one asked with none.
    const WITH_ROOM: u64 = 41;
    const WITHOUT_ROOM: u64 = 42;
    /// Subscribers on long keys: their answer is past one batch of the build.
    const SUBSCRIBERS: usize = 24;
    /// As many as one batch holds.
    const FEW: usize = 2;
    let answers = |seed: u64, datagrams: bool, subscribers: usize| {
        let case = format!("{subscribers} over datagrams: {datagrams}, seed {seed:#x}");
        let sim = Sim::new(seed);
        let client = wz_session_core::WhatAmI::Client;
        let (peer, scheme) = if datagrams {
            let peer = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, client, CatchAll::None);
            (peer, "udp")
        } else {
            let peer = sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, client, CatchAll::None);
            (peer, "tcp")
        };
        let config = sim
            .config()
            .with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                tx_queue: queue(true),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![format!("{scheme}/{STAND_IN_AT}")]);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
            .expect("a build carrying interest-answer admits it on");
        let session = sim
            .open_ip_keyed(
                super::sim::SESSION_HOST,
                config,
                policy,
                crate::OpenKeyIds::none(),
            )
            .expect("the session opens");
        let long = "k".repeat(200);
        for n in 0..subscribers {
            let _ = silent_subscriber(&session, &format!("demo/answered/{n:02}/{long}"));
        }
        sim.rest(&session);
        let answered = |interest: u64| {
            peer.seen(|seen| {
                let told = seen
                    .subscriber_answers
                    .iter()
                    .filter(|asked| **asked == interest)
                    .count();
                (told, seen.interest_finals.contains(&interest))
            })
        };
        peer.send(Command::AskSubscribers(WITH_ROOM, "demo/**"));
        sim.steps_until(&session, 0, "the Interest asked with room to end", || {
            answered(WITH_ROOM).1
        });
        sim.rest(&session);
        assert_eq!(
            answered(WITH_ROOM),
            (subscribers, true),
            "CONTROL: the Interest asked with room is answered whole ({case})"
        );
        if datagrams {
            sim.fill_datagrams_of(super::sim::SESSION_HOST);
        } else {
            sim.withhold_room(STAND_IN_AT);
        }
        peer.send(Command::AskSubscribers(WITHOUT_ROOM, "demo/**"));
        let mut steps = 0;
        sim.steps_until(&session, 0, "steps with the link taking no bytes", || {
            steps += 1;
            steps > 20
        });
        assert_ne!(
            answered(WITHOUT_ROOM),
            (subscribers, true),
            "CONTROL: the answer found no room ({case})"
        );
        if datagrams {
            sim.drain_datagrams_of(super::sim::SESSION_HOST);
        } else {
            sim.give_room(STAND_IN_AT);
        }
        sim.rest(&session);
        assert_eq!(
            answered(WITHOUT_ROOM),
            (subscribers, true),
            "the Interest read with no room is answered whole once the link has room ({case})"
        );
        assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    };
    for (datagrams, subscribers) in [(false, SUBSCRIBERS), (true, SUBSCRIBERS), (true, FEW)] {
        each_seed(|seed| answers(seed, datagrams, subscribers));
    }
}

/// A link whose replay is not paced, full while the session declares, gets room in the middle of
/// a read: the peer's Interest that read comes to next is answered after every declaration the peer
/// is owed, so the entity declared last, which the Interest asks for and a callback of the same read
/// takes back, has its end told. Of each kind an Interest asks for. CONTROL: the peer is told that
/// entity, the subscribers declared before it and the end of the answer. Turned red by an answer
/// written while the face is owed declarations (`DirectSink::tell_before_answer`): the tables hold
/// the entity told to nobody, so the peer keeps it for as long as the link stands.
#[cfg(all(
    feature = "listen",
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn a_short_answer_passes_no_declaration_its_link_had_no_room_for() {
    use super::link_interest::AskedKind;
    /// The Interest read once the link has room again.
    const ASKED: u64 = 71;
    /// Subscribers on long keys: their declarations are past what the link keeps.
    const SUBSCRIBERS: usize = 24;
    let asked_as_room_comes = |seed: u64, kind: AskedKind| {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in_announcing(
            STAND_IN_AT,
            ROUTER_ZID,
            wz_session_core::WhatAmI::Peer,
            CatchAll::None,
        );
        let config = sim
            .config()
            .with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                tx_queue: queue(true),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc6),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
            .expect("a build carrying interest-answer admits it on");
        let session = sim
            .open_ip_keyed(
                super::sim::SESSION_HOST,
                config,
                policy,
                crate::OpenKeyIds::none(),
            )
            .expect("the session opens");
        // What the callback takes back at the second sample it hears; at the first the link gets
        // its room.
        let held: Arc<Mutex<Option<wz_capi_port::EntityRow>>> = Arc::default();
        let into_held = held.clone();
        let heard = Arc::new(Mutex::new(0u8));
        let into_heard = heard.clone();
        let weak = EngineHold::downgrade(&session);
        session
            .declare_entity_on_wire(
                "demo/step",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let mut heard = into_heard.lock().unwrap();
                        *heard += 1;
                        if *heard == 1 {
                            super::sim::room_again(STAND_IN_AT);
                        } else if let (Some(engine), Some(row)) =
                            (weak.upgrade(), into_held.lock().unwrap().take())
                        {
                            let _ = engine.undeclare_entity(row);
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.rest(&session);
        sim.withhold_room(STAND_IN_AT);
        let long = "k".repeat(200);
        for n in 0..SUBSCRIBERS {
            let _ = silent_subscriber(&session, &format!("demo/owed/{n:02}/{long}"));
        }
        let last = kind.declare(&session, "live/a");
        let last_id = u64::from(session.entity_id_of(last).expect("the row stands"));
        *held.lock().unwrap() = Some(last);
        peer.send(Command::Push("demo/step", b"room"));
        peer.send(Command::Ask(ASKED, kind.ask(), "live/*"));
        peer.send(Command::Push("demo/step", b"take back"));
        sim.reads_until(&session, "both samples heard", || {
            *heard.lock().unwrap() == 2
        });
        sim.rest(&session);
        let owed = AskedKind::Subscriber
            .told(&peer)
            .into_iter()
            .filter(|(_, id)| *id != last_id)
            .count();
        assert_eq!(
            (
                owed,
                peer.seen(|seen| seen.interest_finals.contains(&ASKED))
            ),
            (SUBSCRIBERS + 1, true),
            "CONTROL: the declarations and the answer's end reach the peer (seed {seed:#x})"
        );
        assert!(
            kind.told(&peer).iter().any(|(_, id)| *id == last_id),
            "CONTROL: the {kind:?} declared last is named to the peer (seed {seed:#x})"
        );
        assert_eq!(
            kind.gone(&peer),
            [last_id],
            "the peer hears the end of a {kind:?} it was told of (seed {seed:#x})"
        );
        assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    };
    each_seed(|seed| {
        for kind in AskedKind::EACH {
            asked_as_room_comes(seed, kind);
        }
    });
}

/// Two Interests of a peer, each in a frame of its own and both in the stream when the link has no
/// room, are each answered whole once it has: the second, read while the rest of the first one's
/// answer is owed, is kept owed in the rows of the peer's side and answered once nothing of the
/// first is. CONTROL: neither answer ended while the link had no room. Turned red by a read that
/// answers the second while the first's is owed (`Engine::read_link_interest`), which takes the
/// place the rest was kept in.
#[cfg(feature = "interest-answer")]
#[test]
fn two_interests_in_two_frames_on_a_full_link_are_each_answered_whole() {
    /// An Interest asked on the full link, after [`STOPPED`].
    const SECOND: u64 = 62;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, session, _rows) = interests_stopped_for_room(&sim, seed, &[STOPPED, SECOND]);
        assert!(
            !stopped_answered(&peer, SECOND).1,
            "CONTROL: the second answer did not end (seed {seed:#x})"
        );
        sim.rest(&session);
        for interest in [STOPPED, SECOND] {
            assert_eq!(
                stopped_answered(&peer, interest),
                (STOPPED_SUBSCRIBERS, true),
                "Interest {interest} is answered whole (seed {seed:#x})"
            );
        }
        assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    });
}

/// The Interest a client asks of [`interest_stopped_for_room`]: its subscribers on `demo/**`,
/// those it holds now and those it declares later.
#[cfg(feature = "interest-answer")]
const STOPPED: u64 = 61;
/// The subscribers of [`interest_stopped_for_room`], on long keys: their answer is past one batch
/// of the build.
#[cfg(feature = "interest-answer")]
const STOPPED_SUBSCRIBERS: usize = 24;

/// [`interests_stopped_for_room`] of the one Interest [`STOPPED`].
#[cfg(feature = "interest-answer")]
fn interest_stopped_for_room(
    sim: &Sim,
    seed: u64,
) -> (
    super::sim::StandIn,
    EngineHold<IpEngine>,
    Vec<wz_capi_port::EntityRow>,
) {
    interests_stopped_for_room(sim, seed, &[STOPPED])
}

/// A session holding [`STOPPED_SUBSCRIBERS`] subscribers, the first declared first, whose answer
/// to the first of `interests`, each asked by a client in a frame of its own, stopped for room
/// partway; room is given back and nothing more is stepped. The CONTROL is that answer's Final, not
/// told while the link had no room. The stand-in, the session and the subscribers' rows in the
/// order declared.
#[cfg(feature = "interest-answer")]
fn interests_stopped_for_room(
    sim: &Sim,
    seed: u64,
    interests: &[u64],
) -> (
    super::sim::StandIn,
    EngineHold<IpEngine>,
    Vec<wz_capi_port::EntityRow>,
) {
    let peer = sim.tcp_stand_in_announcing(
        STAND_IN_AT,
        ROUTER_ZID,
        wz_session_core::WhatAmI::Client,
        CatchAll::None,
    );
    let config = sim
        .config()
        .with(|config| CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            tx_queue: queue(true),
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xc4),
            ..asks
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")]);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    let session = sim
        .open_ip_keyed(
            super::sim::SESSION_HOST,
            config,
            policy,
            crate::OpenKeyIds::none(),
        )
        .expect("the session opens");
    let long = "k".repeat(200);
    let rows = (0..STOPPED_SUBSCRIBERS)
        .map(|n| silent_subscriber(&session, &format!("demo/answered/{n:02}/{long}")))
        .collect();
    sim.rest(&session);
    sim.withhold_room(STAND_IN_AT);
    for interest in interests {
        peer.send(Command::AskSubscribers(*interest, "demo/**"));
    }
    let mut steps = 0;
    sim.steps_until(&session, 0, "steps with the link taking no bytes", || {
        steps += 1;
        steps > 20
    });
    assert!(
        !stopped_answered(&peer, interests[0]).1,
        "CONTROL: the answer stopped for room (seed {seed:#x})"
    );
    sim.give_room(STAND_IN_AT);
    (peer, session, rows)
}

/// How many declarations answered `interest` and whether its Final came.
#[cfg(feature = "interest-answer")]
fn stopped_answered(peer: &super::sim::StandIn, interest: u64) -> (usize, bool) {
    peer.seen(|seen| {
        let told = seen
            .subscriber_answers
            .iter()
            .filter(|asked| **asked == interest)
            .count();
        (told, seen.interest_finals.contains(&interest))
    })
}

/// A subscriber declared while a client's Interest is answered and its answer waits for room is
/// told the client once, as the declaration it asked for later: the answer, going on, tells what
/// the session held when the Interest was read, as a whole answer does, and not the subscriber
/// made after it, which the answer's count of declarations shows too. CONTROL: the answer ends.
/// Turned red by an answer that goes on reading rows made after it stopped.
#[cfg(all(feature = "listen", feature = "interest-answer"))]
#[test]
fn a_subscriber_declared_while_an_answer_waits_for_room_is_told_once() {
    const LATE: &str = "demo/answered/late";
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, session, _rows) = interest_stopped_for_room(&sim, seed);
        let _late = silent_subscriber(&session, LATE);
        sim.rest(&session);
        let (answered, ended) = stopped_answered(&peer, STOPPED);
        assert!(ended, "CONTROL: the answer ends (seed {seed:#x})");
        let late = peer.seen(|seen| {
            seen.subscribers_told
                .iter()
                .filter(|(_, _, key)| key.as_deref() == Some(LATE))
                .map(|(answers, ..)| *answers)
                .collect::<Vec<_>>()
        });
        assert_eq!(
            late,
            [None],
            "told once, as a later declaration (seed {seed:#x})"
        );
        assert_eq!(
            answered, STOPPED_SUBSCRIBERS,
            "the answer tells the subscribers held at the read (seed {seed:#x})"
        );
        assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    });
}

/// A subscriber the answer told before it stopped for room, gone before it goes on, moves none of
/// the rest out of the answer: each subscriber held at the read is answered, the one gone among
/// those told before. Turned red by an answer that goes on at a count of rows, which the one gone
/// moved by one, so a subscriber is passed over.
#[cfg(feature = "interest-answer")]
#[test]
fn a_subscriber_gone_while_an_answer_waits_for_room_passes_none_over() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, session, mut rows) = interest_stopped_for_room(&sim, seed);
        let _ = session.undeclare_entity(rows.remove(0));
        sim.rest(&session);
        assert_eq!(
            stopped_answered(&peer, STOPPED),
            (STOPPED_SUBSCRIBERS, true),
            "every subscriber held at the read is answered once (seed {seed:#x})"
        );
        assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    });
}

/// The aggregate Interest of [`aggregate_stopped_for_room`], on the key [`AGGREGATED`].
#[cfg(all(feature = "listen", feature = "interest-answer"))]
const AGGREGATE: u64 = 52;
/// The key the aggregate Interest asks, under which its declaration is told.
#[cfg(all(feature = "listen", feature = "interest-answer"))]
const AGGREGATED: &str = "demo/agg/**";
/// The key of the plain Interests whose answers fill the link before the aggregate one is read.
#[cfg(all(feature = "listen", feature = "interest-answer"))]
const FILLED: &str = "demo/fill/**";

/// A session holding one subscriber the AGGREGATE Interest [`AGGREGATE`] of a client meets, whose
/// answer stopped for room: the link is full of what a plain FUTURE Interest of the client asks
/// before the aggregate one is read. With `behind`, a CURRENT Interest of that id on the plain
/// Interest's key is read first, whose answer stops for room, so the aggregate one is kept owed
/// behind it. Room is given back and nothing more is stepped. The CONTROL is the answers' Finals,
/// not told while the link had no room. The stand-in, the session and the subscriber's row.
#[cfg(all(feature = "listen", feature = "interest-answer"))]
fn aggregate_stopped_for_room(
    sim: &Sim,
    seed: u64,
    behind: Option<u64>,
) -> (
    super::sim::StandIn,
    EngineHold<IpEngine>,
    wz_capi_port::EntityRow,
) {
    use wz_session_core::interest_build::InterestKinds;
    use wz_session_core::session_actions::InterestAsk;
    /// The plain FUTURE Interest whose subscribers fill the link.
    const FILLING: u64 = 51;
    /// Subscribers on long keys the plain Interest asks for: past one batch of the build.
    const FILL: usize = 12;
    let peer = sim.tcp_stand_in_announcing(
        STAND_IN_AT,
        ROUTER_ZID,
        wz_session_core::WhatAmI::Client,
        CatchAll::None,
    );
    let config = sim
        .config()
        .with(|config| CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            tx_queue: queue(true),
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            // Not the stand-in's (`ROUTER_ZID`): an Init of the node's own zid is refused.
            zid: config_zid(0xc5),
            ..asks
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")]);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    let session = sim
        .open_ip_keyed(
            super::sim::SESSION_HOST,
            config,
            policy,
            crate::OpenKeyIds::none(),
        )
        .expect("the session opens");
    let met = silent_subscriber(&session, "demo/agg/a");
    sim.rest(&session);
    let ask = |aggregate: bool| InterestAsk {
        kinds: InterestKinds::SUBSCRIBERS,
        current: aggregate,
        future: true,
        aggregate,
    };
    peer.send(Command::Ask(FILLING, ask(false), FILLED));
    sim.rest(&session);
    sim.withhold_room(STAND_IN_AT);
    let long = "k".repeat(200);
    for n in 0..FILL {
        let _ = silent_subscriber(&session, &format!("demo/fill/{n:02}/{long}"));
    }
    if let Some(head) = behind {
        let current = InterestAsk {
            kinds: InterestKinds::SUBSCRIBERS,
            current: true,
            future: false,
            aggregate: false,
        };
        peer.send(Command::Ask(head, current, FILLED));
    }
    peer.send(Command::Ask(AGGREGATE, ask(true), AGGREGATED));
    let mut steps = 0;
    sim.steps_until(&session, 0, "steps with the link taking no bytes", || {
        steps += 1;
        steps > 20
    });
    assert!(
        !aggregate_ended(&peer),
        "CONTROL: the aggregate's answer stopped for room (seed {seed:#x})"
    );
    if let Some(head) = behind {
        assert!(
            !ended(&peer, head),
            "CONTROL: the answer the aggregate waits behind stopped for room (seed {seed:#x})"
        );
    }
    sim.give_room(STAND_IN_AT);
    (peer, session, met)
}

/// Whether `peer` was told the Final of [`AGGREGATE`].
#[cfg(all(feature = "listen", feature = "interest-answer"))]
fn aggregate_ended(peer: &super::sim::StandIn) -> bool {
    ended(peer, AGGREGATE)
}

/// Whether `peer` was told the Final of Interest `id`.
#[cfg(all(feature = "listen", feature = "interest-answer"))]
fn ended(peer: &super::sim::StandIn, id: u64) -> bool {
    peer.seen(|seen| seen.interest_finals.contains(&id))
}

/// How many times `peer` was told the declaration of [`AGGREGATED`].
#[cfg(all(feature = "listen", feature = "interest-answer"))]
fn aggregates_told(peer: &super::sim::StandIn) -> usize {
    peer.seen(|seen| {
        seen.subscribers_told
            .iter()
            .filter(|(_, _, key)| key.as_deref() == Some(AGGREGATED))
            .count()
    })
}

/// An AGGREGATE Interest whose answer stopped for room is told its declaration once, when a
/// subscriber it meets is declared before the answer goes on: the declaration tells the
/// aggregate by the Interest's kept row, and the answer, going on, does not tell it again; it
/// ends with the Interest's `DeclareFinal`. Turned red by an answer that goes on telling what the
/// kept row holds as told already (`resume_link_answer` reading no row).
#[cfg(all(feature = "listen", feature = "interest-answer"))]
#[test]
fn an_aggregate_told_while_its_answer_waits_for_room_is_told_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, session, _met) = aggregate_stopped_for_room(&sim, seed, None);
        let _late = silent_subscriber(&session, "demo/agg/b");
        sim.rest(&session);
        assert!(
            aggregate_ended(&peer),
            "the answer ends with its Final (seed {seed:#x})"
        );
        assert_eq!(
            aggregates_told(&peer),
            1,
            "the aggregate is told once, by the declaration or by the answer (seed {seed:#x})"
        );
        assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    });
}

/// An AGGREGATE Interest whose answer stopped for room, the one subscriber it met gone before the
/// answer goes on, is answered by its `DeclareFinal` alone: no declaration stands for a
/// subscriber the peer would never be told the retraction of. Turned red by an answer that goes
/// on telling the aggregate off what it met before it stopped.
#[cfg(all(feature = "listen", feature = "interest-answer"))]
#[test]
fn an_aggregate_whose_subscribers_went_while_its_answer_waits_is_not_told() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, session, met) = aggregate_stopped_for_room(&sim, seed, None);
        let _ = session.undeclare_entity(met);
        sim.rest(&session);
        assert!(
            aggregate_ended(&peer),
            "the answer ends with its Final (seed {seed:#x})"
        );
        assert_eq!(
            aggregates_told(&peer),
            0,
            "no aggregate stands for a subscriber gone (seed {seed:#x})"
        );
        assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    });
}

/// An AGGREGATE Interest kept owed behind another answer that stopped for room is told its
/// declaration once, when a subscriber it meets is declared before its answer is written: the
/// declaration tells the aggregate by the Interest's kept row, and the answer, written once the
/// one it waited behind ends, does not tell it again, though its walk meets the subscriber held
/// when it was read. CONTROL: the answer it waited behind ends. Turned red by an Interest taken
/// from the rows that keep it owed answered off what its walk meets alone, not what its kept row
/// holds as told (`InterestSide::answer_owed` handing its answer no word of the row's).
#[cfg(all(feature = "listen", feature = "interest-answer"))]
#[test]
fn an_aggregate_kept_owed_and_told_meanwhile_is_told_once() {
    /// The CURRENT Interest whose answer the aggregate one waits behind.
    const HEAD: u64 = 53;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, session, _met) = aggregate_stopped_for_room(&sim, seed, Some(HEAD));
        let _late = silent_subscriber(&session, "demo/agg/b");
        sim.rest(&session);
        assert!(
            ended(&peer, HEAD),
            "CONTROL: the answer the aggregate waited behind ends (seed {seed:#x})"
        );
        assert!(
            aggregate_ended(&peer),
            "the aggregate's answer ends with its Final (seed {seed:#x})"
        );
        assert_eq!(
            aggregates_told(&peer),
            1,
            "the aggregate is told once, by the declaration or by the answer (seed {seed:#x})"
        );
        assert!(!SessionDrive::is_closed(&*session), "the session is kept");
    });
}
