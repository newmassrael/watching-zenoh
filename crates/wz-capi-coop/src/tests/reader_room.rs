// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A send the session's reader makes, from a callback of what it read, waits for no room: a
//! blocking put whose link has none is refused to the callback at once (`FanoutError::NoRoom`),
//! whatever the session's `tx-expiry-keeps-session` policy, and the session is kept, as the room
//! the link lacks is made by the reads of a peer that may be waiting for this reader's own. Every
//! put a callback was answered as sent reaches its peer, and no refused one does.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list: a peer that
//! stops reading is a stream whose room the world withholds, and a wait for that room spends its
//! whole bound of the session's clock, so a reader that waited would be read off the clock. The
//! sessions open with their stream links keeping what their streams did not take
//! (`each_owing_seed`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{FanoutError, SessionDrive, SessionEngine, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleView;
use wz_session_core::WhatAmI;

use super::sim::{each_owing_seed, owing, IpEngine, Sim, SESSION_HOST, STAND_IN_AT};
use super::{client_config, config_zid, CatchAll, Command, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// How long a blocking put waits for room in all, in microseconds: what a reader that waited
/// would spend of the clock.
const CLOSE_WAIT_US: u64 = 2_000_000;
/// The samples each test hands a session's callbacks while its link has no room.
const COUNT: u8 = 6;
/// How many times a sample of the two sessions' test is answered back and forth.
const HOPS: u8 = 4;

/// A blocking put that reaches the session's peers alone.
fn blocking() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block)
}

/// pico's queue profile, as the release library opens its sessions, whose expiry keeps the
/// session when `keeps` and closes it otherwise, as upstream's does, the whole wait
/// [`CLOSE_WAIT_US`].
fn queue(keeps: bool) -> TxQueueConf {
    TxQueueConf {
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
/// is under `hops` with a blocking put on `to` of the same payload, its first byte one more,
/// and notes what the session answered.
fn answering(
    engine: &EngineHold<IpEngine>,
    key: &'static str,
    to: &'static str,
    hops: u8,
) -> Shared {
    let answers: Shared = Arc::default();
    let session = EngineHold::downgrade(engine);
    let into = answers.clone();
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &dyn SampleView| {
                    let mut next = sample.payload().to_vec();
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
                    let answer =
                        engine.publish_on_wire_all(to, &WireKey::literal(), &next, &blocking());
                    let mut answers = into.lock().unwrap();
                    match answer {
                        Ok(_) => answers.sent.push(next),
                        Err(why) => answers.refused.push((next, why)),
                    }
                }),
            },
        )
        .expect("the session declares the subscriber");
    answers
}

/// What every reader's callbacks hold once the link they put on had no room: each put was
/// answered as sent or refused for room, at least one was refused (the CONTROL that the link
/// filled), and what reached the peer, `arrived`, is exactly the puts answered as sent, in order.
fn assert_refused_for_room(answers: &Answers, arrived: &[Vec<u8>], who: &str) {
    assert!(
        !answers.refused.is_empty(),
        "CONTROL: {who}'s link filled and a callback's put found no room"
    );
    for (payload, why) in &answers.refused {
        assert_eq!(
            *why,
            FanoutError::NoRoom,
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
/// each answered by its callback with a blocking put: the session is kept and its reader waits for
/// nothing. Once the peer reads again the session rests, and what reached the peer is exactly the
/// puts answered as sent.
fn callbacks_on_a_full_link(seed: u64, keeps: bool) {
    let sim = Sim::new(seed);
    let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let publisher = sim.open_ip_owing(CoopConfig {
        zid: config_zid(0xbd),
        tx_queue: queue(keeps),
        endpoints: vec![format!("tcp/{STAND_IN_AT}")],
        ..sim.config()
    });
    let declares_before = peer.seen(|seen| seen.declares);
    let answers = answering(&publisher, "demo/ask", "demo/answer", u8::MAX);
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
    assert_refused_for_room(&answers, &arrived, "the publisher");
    assert!(!SessionDrive::is_closed(&*publisher), "the session is kept");
}

/// A callback's blocking put that finds its link with no room is refused for room at once, the
/// session kept, whether its expiry policy keeps the session or closes it as upstream's does, and
/// every put answered as sent arrives. Turned red by a reader that waits for room (the clock
/// moves by the whole wait), a want of room the expiry settles (the session closes under
/// upstream's policy, or the refusal is `Expired`), or a refused put the link sends after all.
#[test]
fn a_callbacks_blocking_put_on_a_full_link_is_refused_for_room_and_the_session_kept() {
    each_owing_seed(|seed| {
        callbacks_on_a_full_link(seed, true);
        callbacks_on_a_full_link(seed, false);
    });
}

/// The host of the second session of the two sessions' test.
const CLIENT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// Two sessions each send the other [`COUNT`] samples, and then each link takes nothing more in
/// either direction: each session's reader reads the other's samples and its callbacks answer
/// each with a blocking put back, which finds no room, as two peers whose readers each wait for
/// the other's would. Once the links take bytes again the samples go back and forth up to
/// [`HOPS`] times and the sessions rest.
fn mutual_fill(seed: u64, keeps: bool) {
    let sim = Sim::new(seed);
    let at = SocketAddr::new(SESSION_HOST, 7447);
    let open = |host: IpAddr, config: CoopConfig| {
        let policy = owing(crate::engine::resolve_policy(&config))
            .expect("the build selects tx-stream-owed on, as each_owing_seed found");
        sim.open_ip_keyed(host, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens")
    };
    let listener = open(
        SESSION_HOST,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec![format!("tcp/{at}")],
            tx_queue: queue(keeps),
            ..client_config()
        },
    );
    let to_listener = answering(&listener, "demo/fill/l", "demo/fill/c", HOPS);
    let client = {
        let _listener_turned = sim.beside(&listener);
        open(
            CLIENT_HOST,
            CoopConfig {
                endpoints: vec![format!("tcp/{at}")],
                zid: config_zid(0xc1),
                tx_queue: queue(keeps),
                ..client_config()
            },
        )
    };
    let to_client = answering(&client, "demo/fill/c", "demo/fill/l", HOPS);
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
    assert_refused_for_room(&to_listener, &answered(&*to_client), "the listener");
    assert_refused_for_room(&to_client, &answered(&*to_listener), "the client");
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
#[test]
fn two_sessions_whose_readers_fill_each_others_links_are_each_refused_for_room() {
    each_owing_seed(|seed| {
        mutual_fill(seed, true);
        mutual_fill(seed, false);
    });
}
