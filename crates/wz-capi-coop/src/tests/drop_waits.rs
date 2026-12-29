// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Droppable puts to two peers, one of which reads slowly, stops, or stops for a while: a put waits
//! for that one once, within `wait_before_drop` in all, and loses its share alone; the puts behind it
//! wait for it again only once it took what it was behind with then. The session listens and both
//! peers dial it, in the simulated world, under each seed of its list.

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
use crate::{CoopConfig, EngineHold, OpenKeyIds};

/// How long a put waits in all, in microseconds.
const WAIT_US: u64 = 100_000;

/// What a put may take past its wait: a look at a link that owes bytes.
const LOOK_US: u64 = 1_000;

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
    fn new(seed: u64, wait_us: u64) -> Self {
        Self::under(seed, wait_us, HeldDrop::WaitThenTell)
    }

    /// [`Self::new`], a put behind another send's wait answered as `held_drop`.
    fn under(seed: u64, wait_us: u64, held_drop: HeldDrop) -> Self {
        let sim = Sim::new(seed);
        let to = SocketAddr::new(SESSION_HOST, 7447);
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa1),
                max_faces: 2,
                tx_queue: TxQueueConf {
                    held_drop,
                    wait_before_drop_us: wait_us,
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

    /// Put once: how long the caller was held.
    fn held_us(&self) -> u64 {
        let from_us = self.now_us();
        self.put();
        self.now_us() - from_us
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

/// A peer that takes nothing holds the caller for one put's wait once, whatever is put after: each
/// later put is lost on its link at once, counted there, and reaches the other peer. Once it takes
/// what it was sent again it hears the puts from then on. Turned red by a wait of each put's own, by
/// a put dropped for both peers, or by a peer lost for good.
#[test]
fn a_peer_that_stopped_holds_the_caller_once_and_loses_its_own_share() {
    each_seed(|seed| {
        let world = World::new(seed, WAIT_US);
        world.sim.fill_stack_of(world.slow_at, None);
        let from_us = world.now_us();
        let first = world.put_until_lost();
        (0..PUTS).for_each(|_| world.put());
        let held_us = world.now_us() - from_us;
        assert!(
            (WAIT_US..=WAIT_US + LOOK_US).contains(&held_us),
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

/// A peer that reads slower than it is put to, 100 kB in each second, and whose host tells of room as
/// it read a lump, is waited for once in the time it takes to read what it was behind with as a put
/// gave it up, and no put is held longer than its wait: what comes meanwhile is sent where its link
/// has room and lost there at once where it has none, the other peer hearing all. Turned red by a
/// wait at each want of room, by a wait made whole again as the peer goes on taking, or by a peer
/// waited for once and never again.
#[test]
fn a_slow_peer_is_waited_for_once_in_what_it_is_behind_with() {
    each_seed(|seed| {
        const US_A_BYTE: u64 = 10;
        /// The least the peer is behind with as its link has no room: what its stack holds, but for
        /// what a write past it may take (`FullStack::HOLDS`).
        const BEHIND_US: u64 = 250_000 * US_A_BYTE;
        let world = World::new(seed, WAIT_US);
        world
            .sim
            .fill_stack_in_lumps_of(world.slow_at, Some(US_A_BYTE));
        let from_us = world.now_us();
        let (mut puts, mut waits) = (0, Vec::new());
        while world.now_us() - from_us < 3 * BEHIND_US {
            let at_us = world.now_us();
            let held_us = world.held_us();
            puts += 1;
            assert!(
                held_us <= WAIT_US + LOOK_US,
                "seed {seed:#x}: put {puts} held {held_us} us"
            );
            if held_us != 0 {
                waits.push((at_us, held_us));
            }
            let next_us = world.now_us() + 1_000;
            world
                .sim
                .steps_with_time(&world.engine, 1, "the next put's time", || {
                    world.now_us() >= next_us
                });
        }
        // The puts that waited in vain, each a backlog of the peer's away from the one before.
        let vain: Vec<u64> = waits
            .iter()
            .filter(|(_, held_us)| *held_us >= WAIT_US)
            .map(|(at_us, _)| *at_us)
            .collect();
        assert!(vain.len() >= 2, "seed {seed:#x}: waited in vain {vain:?}");
        for pair in vain.windows(2) {
            assert!(
                pair[1] - pair[0] >= BEHIND_US,
                "seed {seed:#x}: waited in vain {vain:?}"
            );
        }
        let lost = world.lost() as usize;
        assert!(lost > vain.len(), "CONTROL: seed {seed:#x}: {lost} lost");
        world.heard(&world.taking, puts);
        world.heard(&world.slow, puts - lost);
    });
}

/// A peer that takes nothing for 300 ms and then goes on loses none of the puts where each waits 500
/// ms. CONTROL: where each waits 100 ms it loses some. Turned red by a wait that is not the one the
/// config states.
#[test]
fn a_peer_that_goes_on_within_the_wait_loses_nothing() {
    each_seed(|seed| {
        for wait_us in [5 * WAIT_US, WAIT_US] {
            let case = format!("seed {seed:#x}, wait {wait_us} us");
            let world = World::new(seed, wait_us);
            world.sim.fill_stack_of(world.slow_at, Some(1));
            world.sim.rest_full_stack_for(3 * WAIT_US);
            let from_us = world.now_us();
            let mut puts = 0;
            while world.now_us() - from_us < 3 * WAIT_US && world.lost() == 0 {
                world.put();
                puts += 1;
                assert!(puts < MOST, "CONTROL: {case}: a put waits for it");
            }
            (0..PUTS).for_each(|_| world.put());
            if wait_us == WAIT_US {
                assert_ne!(world.lost(), 0, "CONTROL: {case}");
                continue;
            }
            assert_eq!(world.lost(), 0, "{case}");
            world.heard(&world.slow, puts + PUTS);
        }
    });
}

/// Puts behind another send's wait for the room of the peer that takes nothing wait there once,
/// whatever is put after, and each is lost on that link, counted there, and reaches the other peer.
/// Turned red by a wait of each put's own behind the line, or by a drop there that no link counts.
#[cfg(wz_behind_waiters)]
#[test]
fn a_put_behind_a_wait_on_a_peer_that_stopped_is_lost_there_alone_and_counted() {
    each_seed(|seed| {
        let world = World::new(seed, WAIT_US);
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
            (WAIT_US..=WAIT_US + LOOK_US).contains(&held_us),
            "seed {seed:#x}: held {held_us} us"
        );
        assert_eq!(world.lost(), PUTS as u64, "seed {seed:#x}");
        world.heard(&world.taking, PUTS);
        assert_eq!(world.slow.seen(|seen| seen.samples.len()), 0);
    });
}

/// A put behind another send's wait for the room of a peer that rests for a moment and reads on is
/// sent where it waits behind it, within its one wait, and what is put after it too. CONTROL: where it
/// is dropped there at once its caller is not held, and it is lost on that link, counted there, and
/// reaches the other peer. Turned red by a put dropped behind a wait whatever its queue states, or by
/// a drop there that no link counts.
#[cfg(wz_behind_waiters)]
#[test]
fn a_put_behind_a_wait_on_a_peer_that_reads_on_is_lost_only_where_it_does_not_wait() {
    /// How long the peer rests.
    const REST_US: u64 = 10_000;
    /// Longer than the peer rests and then reads a lump of what its host held, which is when its
    /// link has room again.
    const WAIT_US: u64 = 5 * super::drop_waits::WAIT_US;
    each_seed(|seed| {
        for held_drop in [HeldDrop::WaitThenTell, HeldDrop::DropAtOnce] {
            let case = format!("seed {seed:#x}, {held_drop:?}");
            let world = World::under(seed, WAIT_US, held_drop);
            world.sim.fill_stack_of(world.slow_at, Some(1));
            world.sim.rest_full_stack_for(REST_US);
            let place = (0..)
                .find(|&at| world.engine.face_link_facts_at(at).is_some())
                .expect("the first peer's face");
            let ahead = world.engine.waits_in_line(place);
            let held_us = world.held_us();
            drop(ahead);
            (0..PUTS).for_each(|_| world.put());
            let lost = if held_drop.waits() {
                assert!(
                    (REST_US..=WAIT_US + LOOK_US).contains(&held_us),
                    "{case}: held {held_us} us"
                );
                0
            } else {
                assert_eq!(held_us, 0, "{case}");
                1
            };
            assert_eq!(world.lost(), lost as u64, "{case}");
            world.heard(&world.taking, 1 + PUTS);
            world.heard(&world.slow, 1 + PUTS - lost);
        }
    });
}

/// A put while another send waits in a link's line, the link having room by then, is sent there and
/// refused to no one. Turned red by a put dropped for a wait alone.
#[cfg(wz_behind_waiters)]
#[test]
fn a_put_beside_a_wait_on_a_link_that_has_room_is_sent_there() {
    each_seed(|seed| {
        let world = World::new(seed, WAIT_US);
        let place = (0..)
            .find(|&at| world.engine.face_link_facts_at(at).is_some())
            .expect("the first peer's face");
        let ahead = world.engine.waits_in_line(place);
        (0..PUTS).for_each(|_| world.put());
        drop(ahead);
        assert_eq!(world.lost(), 0, "seed {seed:#x}");
        world.heard(&world.slow, PUTS);
        world.heard(&world.taking, PUTS);
    });
}
