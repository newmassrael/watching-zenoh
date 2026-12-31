// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put past one frame made amid the declarations a link of the program's own transport is told as it
//! comes up is kept for their end (`Session::keep_put`), as over a socket: a stream and datagrams, in
//! a session the program steps, which waits for nothing.

use wz_session_core::qos::CongestionControl;
use wz_session_core::replay_pacing::ReplayPacing;

use super::*;
use crate::InitialFinal;

/// The subscribers the session declared, each told in a turn of its own.
const SUBSCRIBERS: u64 = 25;
/// The time between two of those turns.
const INTERVAL_MS: u64 = 10;
/// A payload of some frames.
const BIG: usize = 3_000;

/// Puts made amid the declarations, one of one frame between two longer ones, are answered as sent and
/// heard by nobody until the end of the declarations, then whole and in order, none counted lost. The
/// CONTROL is that the link came up before the last declaration was due. Turned red by a put refused
/// amid the declarations (`Session::leg_on_link`), or by the short one that leaves before the long one
/// (`Session::leg_behind_kept`).
#[test]
fn a_long_put_over_the_programs_transport_is_kept_for_the_end_of_the_declarations() {
    for at in ["tcp/192.0.2.9:7447", "udp/192.0.2.9:7447"] {
        #[cfg(not(feature = "udp-listen"))]
        if at.starts_with("udp") {
            continue;
        }
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let case = format!("{at}, {congestion:?}");
            let world = coming_up(at);
            let heard = lengths_heard(&world.peers[0].engine);
            world.settles("the peer's declaration to cross", |_| true);
            let puts = [vec![0; BIG], vec![1; 4], vec![2; BIG]];
            let options = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(congestion);
            for put in &puts {
                let engine = &world.subject.engine;
                let sent = engine.publish_on_wire_all(KEY, &WireKey::literal(), put, &options);
                assert!(sent.is_ok(), "{case}: {sent:?}");
            }
            world.settles("nothing of them to arrive", |_| true);
            let mut turns = 0;
            while heard.lock().unwrap().is_empty() {
                assert!(turns <= 2 * SUBSCRIBERS, "{case}: the puts never left");
                world.clock.advance_ms(INTERVAL_MS);
                world.settles("a turn of the declarations", |_| true);
                turns += 1;
            }
            assert!(turns + 2 >= SUBSCRIBERS, "{case}: heard at turn {turns}");
            world.settles("the puts to arrive", |_| true);
            let whole: Vec<_> = puts.iter().map(|put| (put[0], put.len())).collect();
            assert_eq!(*heard.lock().unwrap(), whole, "{case}");
            #[cfg(feature = "link-facts")]
            assert_eq!(
                world
                    .subject
                    .engine
                    .session_link_counts()
                    .messages_lost_this_life,
                0,
                "{case}"
            );
        }
    }
}

/// A session of [`SUBSCRIBERS`] subscribers that listens at `at` and tells a new peer link the end of
/// its declarations, one of them each [`INTERVAL_MS`], and one peer whose link just came up.
fn coming_up(at: &'static str) -> World {
    let sim = Sim::new(SEED);
    let net = Arc::new(Net::default());
    let peer_config = |zid| {
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                max_faces: 2,
                initial_final: InitialFinal::EVERY_PEER_LINK,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(zid),
                ..asks
            })
    };
    let open = |config| Driven::open(&net, &sim, config, SessionPolicy::defaults(), true);
    let subject = open(peer_config(0xa0).listen([at]));
    for n in 0..SUBSCRIBERS {
        let _ = subject
            .engine
            .declare_entity_on_wire(
                &format!("demo/s/{n}"),
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a session with ids left declares");
    }
    subject
        .engine
        .set_replay_pacing(ReplayPacing::new(1, INTERVAL_MS))
        .expect("CONTROL: a test build reaches a pace");
    let peer = open(peer_config(0xc1).dial([at]));
    let world = World {
        at,
        net,
        subject,
        peers: vec![peer],
        peer_limits: client_config().limits,
        clock: sim.clock(),
        sim,
    };
    world.settles("the peer's link to come up", |world| {
        world.subject.engine.faces_up() == 1
    });
    world
}

/// Subscribe `engine` to [`KEY`]: the first byte and the length of each sample it is handed, in the
/// order handed.
fn lengths_heard(engine: &Engine) -> Arc<Mutex<Vec<(u8, usize)>>> {
    let heard: Arc<Mutex<Vec<(u8, usize)>>> = Arc::default();
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let first = sample.payload.first().copied().unwrap_or(0);
                    into.lock().unwrap().push((first, sample.payload.len()));
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}
