// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A droppable put to two peers, one of which reads slowly, stops, or stops for a while: the put
//! waits for that one for as long as it goes on taking what it was sent, and loses its share alone
//! once it rested as long as the session states (`DropRest`). The session listens and both peers
//! dial it, in the simulated world, under each seed of its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::WireKey;
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::HeldPublishDrop;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::{HeldDrop, TxQueueConf};
use wz_session_core::WhatAmI;

use super::sim::{each_seed, IpEngine, Sim, StandIn, SESSION_HOST};
use super::{client_config, config_zid, CatchAll};
use crate::{CoopConfig, DropRest, EngineHold, OpenKeyIds};

/// How long a peer may rest, in microseconds.
const REST_US: u64 = 100_000;

/// The bytes of each put.
const PUT: usize = 512;

/// More puts than a link holds of its own before one waits.
const MOST: usize = 4_096;

/// The puts each test makes once the link of the peer is full, or beside it.
const PUTS: usize = 40;

struct World {
    sim: Sim,
    engine: EngineHold<IpEngine>,
    /// The peer whose stack is full, and the one that takes everything at once.
    slow: StandIn,
    slow_at: SocketAddr,
    taking: StandIn,
}

impl World {
    fn new(seed: u64, rest_us: u64) -> Self {
        let sim = Sim::new(seed);
        let to = SocketAddr::new(SESSION_HOST, 7447);
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa1),
                max_faces: 2,
                drop_rest: DropRest::of_us(rest_us),
                tx_queue: TxQueueConf {
                    held_drop: HeldDrop::WaitThenTell,
                    ..config.tx_queue
                },
                ..config
            })
            .listen(vec![format!("tcp/{to}")]);
        // A put behind a wait on one peer is judged on that peer's link alone.
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_held_publish_drop(HeldPublishDrop::HeldFaces)
            .expect("the test build's domain holds every value");
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, OpenKeyIds::none())
            .expect("the session opens");
        let host = |last| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
        let [slow, taking] = [(3, 0xc1), (4, 0xc2)].map(|(last, zid)| {
            let peer =
                sim.tcp_stand_in_dialling_with(host(last), to, zid, WhatAmI::Peer, CatchAll::Held);
            let faces = engine.faces_up();
            sim.steps_until(&engine, 0, "the peer's face", || {
                engine.faces_up() == faces + 1
            });
            peer
        });
        let slow_at = sim.dialled_from(host(3), to).expect("the peer dialled");
        sim.rest(&engine);
        sim.spend_idle_waits();
        Self {
            sim,
            engine,
            slow,
            slow_at,
            taking,
        }
    }

    /// Put once, droppable, to the peers alone, answered as sent: the peer that takes everything
    /// took it.
    fn put(&self) {
        let sent = self.engine.publish_on_wire_all(
            "demo/rests",
            &WireKey::literal(),
            &[0x5a; PUT],
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop),
        );
        assert_eq!(sent, Ok(0));
    }

    /// Put until one is lost: how many were, that one among them.
    fn put_until_lost(&self) -> usize {
        (1..=MOST)
            .find(|_| {
                self.put();
                self.lost() != 0
            })
            .expect("CONTROL: the full link loses one")
    }

    fn lost(&self) -> u64 {
        wz_capi_port::SessionApi::session_link_counts(&*self.engine).messages_lost_this_life
    }

    fn now_us(&self) -> u64 {
        self.sim.clock().now_us()
    }

    /// Step the session, the clock moving, until `peer` heard `puts` of them, and on for what would
    /// come behind them: no rest of the world, which a peer that takes nothing keeps from it.
    fn heard(&self, peer: &StandIn, puts: usize) {
        self.sim
            .steps_with_time(&self.engine, 5, "the puts to be heard", || {
                peer.seen(|seen| seen.samples.len()) >= puts
            });
        let mut on = 0;
        self.sim
            .steps_with_time(&self.engine, 5, "what comes behind them", || {
                on += 1;
                on == 20
            });
        assert_eq!(peer.seen(|seen| seen.samples.len()), puts);
    }
}

/// A peer that takes nothing holds the caller for its rest once, whatever is put after: each later
/// put is lost on its link at once, counted there, and reaches the other peer. Once it takes what
/// it was sent again it is waited for again, and hears the puts from then on. Turned red by a wait
/// of each put's own, by a put dropped for both peers, or by a peer never waited for again.
#[test]
fn a_peer_that_stopped_holds_the_caller_once_and_loses_its_own_share() {
    each_seed(|seed| {
        let world = World::new(seed, REST_US);
        world.sim.fill_stack_of(world.slow_at, None);
        let from_us = world.now_us();
        let first = world.put_until_lost();
        (0..PUTS).for_each(|_| world.put());
        let held_us = world.now_us() - from_us;
        assert!(
            (REST_US..=2 * REST_US).contains(&held_us),
            "seed {seed:#x}: held {held_us} us"
        );
        assert_eq!(world.lost(), 1 + PUTS as u64, "seed {seed:#x}");
        world.heard(&world.taking, first + PUTS);

        world.sim.read_full_stack_at(Some(1));
        world.heard(&world.slow, first - 1);
        (0..PUTS).for_each(|_| world.put());
        world.heard(&world.slow, first - 1 + PUTS);
        assert_eq!(world.lost(), 1 + PUTS as u64, "seed {seed:#x}");
        assert_eq!(world.engine.faces_up(), 2, "seed {seed:#x}");
    });
}

/// A peer that takes what it was sent, slower than the puts are made, loses none of them, though
/// they wait for it far longer than it may rest. Turned red by a bound of the whole wait.
#[test]
fn a_slow_peer_that_goes_on_taking_loses_nothing() {
    each_seed(|seed| {
        let world = World::new(seed, REST_US);
        world.sim.fill_stack_of(world.slow_at, Some(20));
        let from_us = world.now_us();
        let mut puts = 0;
        while world.now_us() - from_us < 10 * REST_US {
            world.put();
            puts += 1;
            assert!(puts < MOST, "CONTROL: seed {seed:#x}: a put waits for it");
        }
        (0..PUTS).for_each(|_| world.put());
        assert_eq!(world.lost(), 0, "seed {seed:#x}");
        world.heard(&world.slow, puts + PUTS);
        world.heard(&world.taking, puts + PUTS);
    });
}

/// The session closes behind puts that found a slow peer's link full: every one of them reaches it.
/// Turned red by a put that does not wait for a peer that goes on taking.
#[test]
fn puts_a_slow_peer_is_behind_with_outlive_the_close() {
    each_seed(|seed| {
        let world = World::new(seed, REST_US);
        world.sim.fill_stack_of(world.slow_at, Some(5));
        let from_us = world.now_us();
        let mut puts = 0;
        while world.now_us() == from_us {
            world.put();
            puts += 1;
            assert!(puts < MOST, "CONTROL: seed {seed:#x}: a put waits for it");
        }
        let closed_us = world.now_us();
        world.engine.close();
        let close_took_us = world.now_us() - closed_us;
        let mut turns = 0;
        world.sim.turns_with_time(20, "the puts to be heard", || {
            turns += 1;
            turns > 1_000 || world.slow.seen(|seen| seen.samples.len()) >= puts
        });
        assert_eq!(
            world.slow.seen(|seen| seen.samples.len()),
            puts,
            "seed {seed:#x}: the close took {close_took_us} us"
        );
    });
}

/// A peer that takes nothing for 300 ms and then goes on loses none of the puts where it may rest
/// for 500 ms. CONTROL: under a rest of 100 ms it loses some. Turned red by a rest that is not the
/// one the config states.
#[test]
fn a_peer_that_goes_on_within_its_rest_loses_nothing() {
    each_seed(|seed| {
        for rest_us in [5 * REST_US, REST_US] {
            let case = format!("seed {seed:#x}, rest {rest_us} us");
            let world = World::new(seed, rest_us);
            world.sim.fill_stack_of(world.slow_at, Some(1));
            world.sim.rest_full_stack_for(3 * REST_US);
            let from_us = world.now_us();
            let mut puts = 0;
            while world.now_us() - from_us < 3 * REST_US && world.lost() == 0 {
                world.put();
                puts += 1;
                assert!(puts < MOST, "CONTROL: {case}: a put waits for it");
            }
            (0..PUTS).for_each(|_| world.put());
            if rest_us == REST_US {
                assert_ne!(world.lost(), 0, "CONTROL: {case}");
                continue;
            }
            assert_eq!(world.lost(), 0, "{case}");
            world.heard(&world.slow, puts + PUTS);
        }
    });
}

/// A put behind another send's wait for the room of the peer that takes nothing waits for that
/// peer's rest once, whatever is put after, and each is lost on that link, counted there, and
/// reaches the other peer. Turned red by a wait of each put's own behind the line, or by a drop
/// there that no link counts.
#[cfg(wz_behind_waiters)]
#[test]
fn a_put_behind_a_wait_on_a_peer_that_stopped_is_lost_there_alone_and_counted() {
    each_seed(|seed| {
        let world = World::new(seed, REST_US);
        world.sim.fill_stack_of(world.slow_at, None);
        let place = (0..)
            .find(|&at| world.engine.face_link_facts_at(at).is_some())
            .expect("the first peer's face");
        let ahead = world.engine.waits_in_line(place);
        let from_us = world.now_us();
        (0..PUTS).for_each(|_| world.put());
        let held_us = world.now_us() - from_us;
        drop(ahead);
        assert!(
            (REST_US..=2 * REST_US).contains(&held_us),
            "seed {seed:#x}: held {held_us} us"
        );
        assert_eq!(world.lost(), PUTS as u64, "seed {seed:#x}");
        world.heard(&world.taking, PUTS);
        assert_eq!(world.slow.seen(|seen| seen.samples.len()), 0);
    });
}
