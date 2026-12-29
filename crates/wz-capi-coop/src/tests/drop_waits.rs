// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Droppable puts to two peers, one of which reads slowly, stops, or stops for a while: a put waits
//! for that one once, within `wait_before_drop` in all, and loses its share alone; the puts behind it
//! wait for it again only once it took a message more. The session listens and both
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

/// The bytes of a put of several frames.
const LONG: usize = 100_000;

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
        self.put_of(PUT);
    }

    /// [`Self::put`] of `size` bytes.
    fn put_of(&self, size: usize) {
        let sent = self.engine.publish_on_wire_all(
            "demo/rests",
            &WireKey::literal(),
            &vec![0x5a; size],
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
    #[cfg(wz_behind_waiters)]
    fn held_us(&self) -> u64 {
        self.held_us_of(PUT)
    }

    /// [`Self::held_us`] by a put of `size` bytes.
    fn held_us_of(&self, size: usize) -> u64 {
        let from_us = self.now_us();
        self.put_of(size);
        self.now_us() - from_us
    }

    /// Move the clock on by `us` and step the session.
    fn for_us(&self, us: u64) {
        self.sim.advance_us(us);
        let mut steps = 0;
        self.sim.steps_until(&self.engine, 0, "a step", || {
            steps += 1;
            steps == 2
        });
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

/// The puts to a peer that takes nothing are held for one put's whole wait by the first that is lost,
/// be they of one frame or of several and whatever a put behind another send's wait is answered.
/// Turned red by a put refused before any waited, or by a wait of each of two.
#[test]
fn a_put_is_lost_on_a_peer_that_stopped_only_once_one_waited_its_whole_wait() {
    each_seed(|seed| {
        for held_drop in [HeldDrop::WaitThenTell, HeldDrop::DropAtOnce] {
            for size in [PUT, LONG] {
                let case = format!("seed {seed:#x}, {size} bytes, {held_drop:?}");
                let world = World::under(seed, WAIT_US, held_drop);
                world.sim.fill_stack_of(world.slow_at, None);
                let from_us = world.now_us();
                (1..=MOST)
                    .find(|_| {
                        world.put_of(size);
                        world.lost() != 0
                    })
                    .expect("CONTROL: the full link loses one");
                let held_us = world.now_us() - from_us;
                assert!(
                    (WAIT_US..=WAIT_US + LOOK_US).contains(&held_us),
                    "{case}: held {held_us} us"
                );
            }
        }
    });
}

/// A peer that reads slower than it is put to, 100 kB in each second, and whose host tells of room as
/// it read a lump, is waited for once for each message it reads: from a put given up on it to the next
/// that waits for it the peer reads as many bytes as the longest of the messages put to it, be they of
/// one frame, of several, or of both in turn, so all the puts are held no longer than their wait for
/// each message it read. What comes meanwhile is sent where its link has room and lost there at once
/// where it has none, the other peer hearing all. Turned red by a wait at each want of room, by a wait
/// made whole again as the peer goes on taking, by one made again as it took a short message of a long
/// one, or by a peer waited for once and never again.
#[test]
fn a_slow_peer_is_waited_for_once_for_each_message_it_reads() {
    each_seed(|seed| {
        const US_A_BYTE: u64 = 10;
        for (sizes, on_us, every_us) in [
            (&[PUT][..], 2_000_000, 1_000),
            (&[LONG], 8_000_000, 10_000),
            (&[LONG, PUT], 8_000_000, 10_000),
        ] {
            let case = format!("seed {seed:#x}, {sizes:?}");
            let world = World::new(seed, WAIT_US);
            world
                .sim
                .fill_stack_in_lumps_of(world.slow_at, Some(US_A_BYTE));
            let from_us = world.now_us();
            let (mut puts, mut vain) = (0, Vec::new());
            let mut held_in_all_us = 0;
            while world.now_us() - from_us < on_us {
                let (at_us, lost) = (world.now_us(), world.lost());
                world.put_of(sizes[puts % sizes.len()]);
                let held_us = world.now_us() - at_us;
                puts += 1;
                held_in_all_us += held_us;
                assert!(
                    held_us <= WAIT_US + LOOK_US,
                    "{case}: put {puts} held {held_us} us"
                );
                if held_us != 0 && world.lost() != lost {
                    vain.push((at_us, world.now_us()));
                }
                world.for_us(every_us);
            }
            assert!(vain.len() >= 2, "{case}: waited in vain {vain:?}");
            let message = *sizes.iter().max().expect("a size") as u64;
            for pair in vain.windows(2) {
                assert!(
                    pair[1].0 - pair[0].1 >= message * US_A_BYTE,
                    "{case}: waited in vain {vain:?}"
                );
            }
            let read = (world.now_us() - from_us) / US_A_BYTE / message;
            assert!(
                held_in_all_us <= (read + 1) * (WAIT_US + LOOK_US),
                "{case}: held {held_in_all_us} us for {read} messages"
            );
            let lost = world.lost() as usize;
            assert!(lost > vain.len(), "CONTROL: {case}: {lost} lost");
            // The stand-ins read the messages of one frame.
            if message == PUT as u64 {
                world.heard(&world.taking, puts);
                world.heard(&world.slow, puts - lost);
            }
        }
    });
}

/// A peer that takes nothing for a little longer than a put waits, and then reads as fast as before,
/// loses only what was put to it until it took one message more, be the messages of one frame or of
/// several: each put after that waits for its room again and is sent, though the peer has still to
/// take most of what it was behind with. Turned red by a peer behind until it took all of that.
#[test]
fn a_peer_that_stopped_for_a_moment_is_waited_for_again_after_one_message() {
    /// Longer than the peer takes to read what makes room for a message of either size.
    const WAIT_US: u64 = 5 * super::drop_waits::WAIT_US;
    /// How long the peer rests past the wait.
    const PAST_US: u64 = 20_000;
    /// How long the caller goes on putting once the peer reads.
    const ON_US: u64 = 1_000_000;
    each_seed(|seed| {
        for size in [PUT, LONG] {
            let case = format!("seed {seed:#x}, {size} bytes");
            let world = World::new(seed, WAIT_US);
            world.sim.fill_stack_of(world.slow_at, Some(1));
            world.sim.rest_full_stack_for(WAIT_US + PAST_US);
            let reads_us = world.now_us() + WAIT_US + PAST_US;
            let mut puts = 0;
            while world.held_us_of(size) == 0 {
                puts += 1;
                assert!(puts < MOST, "CONTROL: {case}: a put waits for the peer");
            }
            puts += 1;
            assert_eq!(world.lost(), 1, "CONTROL: {case}: the put that waited");
            // A message, and what it is carried in, which is taken for no more than a part of it.
            let took_one_us = reads_us + (size + size / 8 + 256) as u64;
            let mut last_us = 0;
            while world.now_us() < reads_us + ON_US {
                let lost = world.lost();
                world.put_of(size);
                puts += 1;
                if world.lost() != lost {
                    last_us = world.now_us();
                }
                world.for_us(100);
            }
            assert!(
                last_us <= took_one_us,
                "{case}: lost one {} us after the peer read on",
                last_us.saturating_sub(reads_us)
            );
            // The stand-ins read the messages of one frame.
            if size == PUT {
                world.heard(&world.slow, puts - world.lost() as usize);
                world.heard(&world.taking, puts);
            }
        }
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
#[cfg(all(wz_behind_waiters, wz_held_waits))]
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
            // A build without the wait behind another send drops there at once, whatever is stated.
            let lost = if held_drop.waits() && cfg!(wz_held_waits) {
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
#[cfg(all(wz_behind_waiters, wz_held_waits))]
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
