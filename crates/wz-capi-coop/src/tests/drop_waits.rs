// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Droppable puts to two peers, one of which reads slowly, stops, or stops for a while: a put waits
//! for that one once, within `wait_before_drop` in all, and loses its share alone; the puts behind it
//! wait for it again only once it took a message more. The session listens and both
//! peers dial it, in the simulated world, under each seed of its list. Its puts go on where the peer
//! that stopped is its one peer too, to its own subscribers.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
#[cfg(any(
    feature = "local-subscriber",
    all(wz_prepared_puts, wz_peer_puts_go_on)
))]
use std::sync::atomic::Ordering;
#[cfg(feature = "local-subscriber")]
use std::sync::{atomic::AtomicUsize, Arc};

use wz_capi_port::WireKey;
#[cfg(feature = "local-subscriber")]
use wz_capi_port::{FanoutError, SubscriberSink};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::HeldPublishDrop;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::{HeldDrop, TxQueueConf};
#[cfg(feature = "local-subscriber")]
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

#[cfg(all(feature = "local-subscriber", wz_peer_puts_go_on))]
use super::sim::STAND_IN_AT;
use super::sim::{each_seed, IpEngine, Sim, StandIn, SESSION_HOST};
#[cfg(all(feature = "local-subscriber", wz_peer_puts_go_on))]
use super::ROUTER_ZID;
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

/// Where the session listens.
const TO: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// A peer of the world that listens at [`TO`], whose put waits `wait_us` in all and, behind another
/// send's wait, is answered as `held_drop`. It keeps its own subscribers where the build does.
fn listening(sim: &Sim, wait_us: u64, held_drop: HeldDrop) -> EngineHold<IpEngine> {
    listening_told(sim, wait_us, held_drop, false)
}

/// [`listening`] under `peer-drop-told = told`.
fn listening_told(
    sim: &Sim,
    wait_us: u64,
    held_drop: HeldDrop,
    told: bool,
) -> EngineHold<IpEngine> {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            max_faces: 2,
            tx_queue: TxQueueConf {
                held_drop,
                wait_before_drop_us: wait_us,
                ..config.tx_queue
            },
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(vec![format!("tcp/{TO}")]);
    // A put behind a wait on one peer is judged on that peer's link alone.
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_held_publish_drop(HeldPublishDrop::HeldFaces)
        .expect("the test build's domain holds every value");
    policy
        .select_peer_drop_told(told.into())
        .expect("the test build's domain holds both values");
    #[cfg(feature = "local-subscriber")]
    policy
        .select_local_subscriber(true.into())
        .expect("the build keeps the session's own subscribers");
    sim.open_ip_keyed(SESSION_HOST, config, policy, OpenKeyIds::none())
        .expect("the session opens")
}

/// The peer `zid` of the host `last`, which dialled the session.
fn dialling(sim: &Sim, engine: &EngineHold<IpEngine>, last: u8, zid: u8) -> StandIn {
    let peer = sim.tcp_stand_in_dialling_with(host(last), TO, zid, WhatAmI::Peer, CatchAll::Held);
    let faces = engine.faces_up();
    sim.steps_until(engine, 0, "the peer's face", || {
        engine.faces_up() == faces + 1
    });
    peer
}

/// The address the peer of the host `last` dialled from.
fn dialled_from(sim: &Sim, last: u8) -> SocketAddr {
    sim.dialled_from(host(last), TO).expect("the peer dialled")
}

fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// The messages the links of `engine` lost.
fn lost_on(engine: &IpEngine) -> u64 {
    wz_capi_port::SessionApi::session_link_counts(engine).messages_lost_this_life
}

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
        let engine = listening(&sim, wait_us, held_drop);
        let slow = dialling(&sim, &engine, 3, 0xc1);
        let taking = dialling(&sim, &engine, 4, 0xc2);
        let slow_at = dialled_from(&sim, 3);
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
        lost_on(&self.engine)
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
/// reaches the other peer. The two are the values of the `tx-held-wait` policy (cell `z_put 0
/// scene-behind-a-send-that-waits`). Turned red by a put dropped behind a wait whatever its queue
/// states, or by a drop there that no link counts.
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

/// What `engine`'s own subscriber of `demo/**` heard, counted from here on.
#[cfg(feature = "local-subscriber")]
fn own_subscriber(engine: &IpEngine) -> Arc<AtomicUsize> {
    let heard = Arc::new(AtomicUsize::new(0));
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    into.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// Put once, droppable, to every peer and to the session's own subscribers.
#[cfg(feature = "local-subscriber")]
fn put_to_all(engine: &IpEngine) -> Result<usize, FanoutError> {
    engine.publish_on_wire_all(
        "demo/rests",
        &WireKey::literal(),
        &[0x5a; PUT],
        &PublishOptions::put()
            .with_locality(Locality::Any)
            .with_congestion_control(CongestionControl::Drop),
    )
}

/// The puts of a session whose one peer stopped, under each value of `peer-drop-told`. Off, each goes
/// on: answered as sent and heard by the session's own subscriber, as zenoh-pico's peer answers a put
/// none of its peers took and hands it on (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (ret == _Z_RES_OK && _z_locality_allows_local(allowed_destination)) {`). On, each its link had
/// no room for is told dropped and heard by nobody. Either way the caller is held for one put's wait in
/// all, and the link, which stands, counts each it lost. CONTROL: a client is told of each its one link
/// has no room for whatever the policy says, and its own subscriber hears none of those. Turned red by
/// a peer's put answered by the other value (`Session::past_its_drop`), or by a client's that is not
/// told.
#[cfg(all(feature = "local-subscriber", wz_peer_puts_go_on))]
#[test]
fn the_puts_of_a_session_whose_one_peer_stopped_answer_as_its_policy_says() {
    for told in [false, true] {
        each_seed(|seed| {
            let case = format!("told {told}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let engine = listening_told(&sim, WAIT_US, HeldDrop::WaitThenTell, told);
            let _stopped = dialling(&sim, &engine, 3, 0xc1);
            let own = own_subscriber(&engine);
            sim.rest(&engine);
            sim.spend_idle_waits();
            sim.fill_stack_of(dialled_from(&sim, 3), None);
            // The thread keeps why the last write refused on it was, the CONTROL's below among them.
            #[cfg(feature = "call-cause")]
            wz_session_core::write_failure::forget();
            let from_us = sim.clock().now_us();
            // How many its own subscriber is to have heard.
            let mut goes_on = 0;
            // Put once: whether its link lost it.
            let mut put = || {
                let before = lost_on(&engine);
                let answer = put_to_all(&engine);
                let lost = lost_on(&engine) != before;
                let due = if lost && told {
                    Err(FanoutError::HeldConduit)
                } else {
                    goes_on += 1;
                    Ok(1)
                };
                assert_eq!(answer, due, "{case}");
                assert_eq!(own.load(Ordering::SeqCst), goes_on, "{case}");
                #[cfg(feature = "call-cause")]
                assert_eq!(
                    wz_session_core::write_failure::take().is_some(),
                    due.is_err(),
                    "{case}"
                );
                lost
            };
            assert!(
                (1..=MOST).any(|_| put()),
                "CONTROL: the full link loses one"
            );
            assert!((0..PUTS).all(|_| put()), "{case}: the link took one more");
            let held_us = sim.clock().now_us() - from_us;
            assert!(
                (WAIT_US..=WAIT_US + LOOK_US).contains(&held_us),
                "{case}: held {held_us} us"
            );
            assert_eq!(lost_on(&engine), 1 + PUTS as u64, "{case}");
            assert_eq!(engine.faces_up(), 1, "{case}");
        });
        each_seed(|seed| {
            let case = format!("CONTROL: a client, told {told}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let _stopped = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let config = sim
                .config()
                .with(|config| CoopConfig {
                    tx_queue: TxQueueConf {
                        held_drop: HeldDrop::WaitThenTell,
                        wait_before_drop_us: WAIT_US,
                        ..config.tx_queue
                    },
                    ..config
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_local_subscriber(true.into())
                .expect("the build keeps the session's own subscribers");
            policy
                .select_peer_drop_told(told.into())
                .expect("the test build's domain holds both values");
            // Under the other value a put a link failed is handed on.
            policy
                .select_send_without_link(wz_session_core::policy::SendWithoutLink::Refuse)
                .expect("the test build's domain holds every value");
            let engine = sim.open_ip_under(config, policy);
            let own = own_subscriber(&engine);
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            let sent = (0..MOST)
                .position(|_| match put_to_all(&engine) {
                    Ok(_) => false,
                    Err(refused) => {
                        assert_eq!(refused, FanoutError::HeldConduit, "{case}");
                        true
                    }
                })
                .expect("the client's full link refuses one");
            assert_eq!(own.load(Ordering::SeqCst), sent, "{case}");
            assert_eq!(lost_on(&engine), 1, "{case}");
        });
    }
}

/// The puts of a session one of whose two peers stopped reach the other and the session's own
/// subscriber, every one, the caller held for one put's wait in all: the peer that stopped costs the
/// others nothing. Its link counts what it lost. Turned red by a put dropped for all of them where one
/// link had no room, or by a wait of each put's own.
#[cfg(feature = "local-subscriber")]
#[test]
fn a_peer_that_stopped_costs_the_other_and_the_own_subscriber_no_put() {
    each_seed(|seed| {
        let world = World::new(seed, WAIT_US);
        let own = own_subscriber(&world.engine);
        world.sim.rest(&world.engine);
        world.sim.fill_stack_of(world.slow_at, None);
        let from_us = world.now_us();
        let put = || assert_eq!(put_to_all(&world.engine), Ok(1), "seed {seed:#x}");
        let first = (1..=MOST)
            .find(|_| {
                put();
                world.lost() != 0
            })
            .expect("CONTROL: the full link loses one");
        (0..PUTS).for_each(|_| put());
        let held_us = world.now_us() - from_us;
        assert!(
            (WAIT_US..=WAIT_US + LOOK_US).contains(&held_us),
            "seed {seed:#x}: held {held_us} us"
        );
        assert_eq!(world.lost(), 1 + PUTS as u64, "seed {seed:#x}");
        assert_eq!(own.load(Ordering::SeqCst), first + PUTS, "seed {seed:#x}");
        world.heard(&world.taking, first + PUTS);
        assert_eq!(world.engine.faces_up(), 2, "seed {seed:#x}");
    });
}

/// The bare puts of a declared publisher whose one peer stopped, sent as its plan prepared them or by a
/// take, answer as any put does under each value of `peer-drop-told`: as sent, or dropped where the
/// link lost it, which counts each. The CONTROL is that they were sent as prepared. Turned red by a
/// prepared put answered by the other value (`Session::send_prepared`, `Session::put_prepared`).
#[cfg(all(wz_prepared_puts, wz_peer_puts_go_on))]
#[test]
fn the_prepared_puts_of_a_session_whose_one_peer_stopped_answer_as_its_policy_says() {
    use super::DoorPut;
    use wz_capi_port::{FilterPlane, FilteredPut, FilteredWrite, SessionApi as _};
    use wz_session_core::publish_options::{QosLevels, WriteOwn};

    const KEY: &str = "demo/rests";
    let under = |told: bool, seed: u64| {
        let sim = Sim::new(seed);
        let engine = listening_told(&sim, WAIT_US, HeldDrop::WaitThenTell, told);
        let stopped = dialling(&sim, &engine, 3, 0xc1);
        let hold = engine
            .acquire_keyexpr(KEY)
            .expect("a session with ids left declares");
        let wire = WireKey::aliased(super::held_mapping(&hold), None).at_row(hold.row());
        let filter = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &wire,
                Some(wz_session_core::declare_form::InterestAsk {
                    mapping_id: 0,
                    suffix: Some(KEY),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        stopped.send(super::Command::DeclareSubscriber(1, "demo/**"));
        sim.steps_until(
            &engine,
            0,
            "the peer's subscriber to open the filter",
            || !engine.write_filter_active(filter),
        );
        let params = PublishOptions::put()
            .with_congestion_control(CongestionControl::Drop)
            .plain_put_params()
            .expect("a plain put");
        let levels = QosLevels::of_plain(&params);
        engine.keep_write_filter_plain(filter, Some((levels, wire.declared())));
        sim.rest(&engine);
        sim.spend_idle_waits();
        sim.fill_stack_of(dialled_from(&sim, 3), None);
        let bare = FilteredWrite::Bare(super::facts_of(levels), WriteOwn::NONE);
        // Put once: whether its link lost it.
        let put = || {
            let before = lost_on(&engine);
            let answer = engine.put_as_door(filter, &[0x5a; PUT], bare);
            let lost = lost_on(&engine) != before;
            let due = if lost && told {
                Err(wz_capi_port::FanoutError::HeldConduit)
            } else {
                Ok(0)
            };
            assert_eq!(
                answer,
                FilteredPut::Sent(due),
                "told {told}, seed {seed:#x}"
            );
            lost
        };
        assert!(
            (1..=MOST).any(|_| put()),
            "CONTROL: the full link loses one"
        );
        let ready = engine.takes.prepared.load(Ordering::SeqCst);
        assert!((0..PUTS).all(|_| put()), "told {told}, seed {seed:#x}");
        assert_eq!(
            engine.takes.prepared.load(Ordering::SeqCst) - ready,
            PUTS,
            "CONTROL: told {told}, seed {seed:#x}: sent as prepared"
        );
        assert_eq!(engine.faces_up(), 1, "told {told}, seed {seed:#x}");
    };
    each_seed(|seed| under(false, seed));
    each_seed(|seed| under(true, seed));
}
