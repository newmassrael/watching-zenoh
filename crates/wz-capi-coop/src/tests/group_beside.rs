// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The callbacks a read makes keep no group silent: a group's JOIN and KeepAlive leave between two
//! of them (`Session::keep_groups`), and while one of them blocks where the session's own lease task
//! runs beside the read. The step of the group that sends them otherwise waits behind the callbacks,
//! those of the group's own members and those of a link the same read reads alike. The sessions run
//! in the simulated world (`tests::sim`), read on the test's own thread; the other member of the
//! group is a session the world turns inside the callbacks, and judges the lease itself.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[cfg(wz_keeps_between)]
use wz_capi_port::BatchStep;
use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

#[cfg(wz_keeps_between)]
use super::sim::each_seed;
use super::sim::{turn_beside, Sim, StandIn, SESSION_HOST};
use super::world_group::{open_member_under, MemberEngine};
use crate::EngineHold;

/// The key the callbacks hear.
const KEY: &str = "demo/beside/in";

/// The key the session under test puts on once its callbacks are over.
const OUT: &str = "demo/beside/out";

/// The number of the session under test, and of the member that hears it.
const OWN: u8 = 0xb2;
const OTHER: u8 = 0xa1;

/// What the callbacks of the session under test are called by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Caller {
    /// The other member of its group.
    Group,
    /// A peer on a link of its own, which the same read reads.
    Link,
}

/// The host `10.0.0.{last}` of the world, beside the session's.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// A member of the world's group whose terms are a lease of `lease_ms` and a JOIN no test reaches
/// the next of, so what keeps it a member is its KeepAlives, or a JOIN each `join_ms`.
fn member(
    sim: &Sim,
    last: u8,
    id: u8,
    (lease_ms, join_ms): (u64, u64),
    select: impl FnOnce(&mut SessionPolicy),
) -> EngineHold<MemberEngine> {
    let at = if id == OWN { SESSION_HOST } else { host(last) };
    open_member_under(
        sim,
        at,
        id,
        |config| {
            config.groups[0].profile.lease_ms = lease_ms;
            config.groups[0].profile.join_interval_ms = join_ms;
            if id == OWN {
                config.lease_ms = lease_ms;
                config.max_faces = 1;
                #[cfg(wz_owes_answers)]
                {
                    config.tx_queue = super::one_batch_a_lane(config.tx_queue);
                }
                config.set_listen(vec![format!("tcp/{SESSION_HOST}:7447")]);
            }
        },
        select,
    )
}

/// Whether `heard_by` holds the session under test as a member of its group.
fn holds_it(heard_by: &MemberEngine) -> bool {
    heard_by.group_member_zids() == [vec![OWN; 4]]
}

/// The session under test, the other member of its group, handed to the world, and a peer on a link
/// of its own: each knows the session and it knows them.
struct Scene {
    own: EngineHold<MemberEngine>,
    other: EngineHold<MemberEngine>,
    peer: StandIn,
    _handed: super::sim::Beside,
}

impl Scene {
    fn made(sim: &Sim, terms: (u64, u64), select: impl FnOnce(&mut SessionPolicy)) -> Self {
        let own = member(sim, 2, OWN, terms, select);
        let other = member(sim, 4, OTHER, terms, |_| {});
        let handed = sim.beside(&other);
        let peer = sim.tcp_stand_in_dialling(
            host(3),
            SocketAddr::new(SESSION_HOST, 7447),
            0xc1,
            WhatAmI::Client,
        );
        sim.reads_until(&own, "the members and the peer to know each other", || {
            holds_it(&other)
                && own.group_member_zids() == [vec![OTHER; 4]]
                && own.faces_up() == 1
                && peer.established()
        });
        Self {
            own,
            other,
            peer,
            _handed: handed,
        }
    }

    /// Have the session called `count` times by `from`, each of a value sent at once.
    fn calls(&self, from: Caller, count: usize) {
        for _ in 0..count {
            match from {
                Caller::Group => put(&self.other, KEY),
                Caller::Link => self.peer.push(KEY, b"1"),
            }
        }
    }
}

/// Put a value on `key` from `engine`, for its peers alone.
fn put(engine: &MemberEngine, key: &str) {
    engine
        .publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"1",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the group carries");
}

/// Declare a subscriber of `key` on `engine` whose callback is `call`, given which call it is.
fn subscribe(engine: &MemberEngine, key: &str, call: impl Fn(usize) + Send + Sync + 'static) {
    let calls = AtomicUsize::new(0);
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    call(calls.fetch_add(1, Ordering::SeqCst));
                }),
            ),
        )
        .expect("the session declares the subscriber");
}

/// The policy of a session no task sends the keep-alives of beside its read.
#[cfg(wz_keeps_between)]
fn read_alone(policy: &mut SessionPolicy) {
    #[cfg(feature = "lease-beside-read")]
    policy
        .select_lease_beside_read(wz_session_core::policy::LeaseBesideRead::Off)
        .expect("the build's domain holds it");
    #[cfg(not(feature = "lease-beside-read"))]
    let _ = policy;
}

/// However long a run of callbacks shorter than what the lease leaves past a KeepAlive lasts, the
/// group's other member holds the session through it, and hears what it puts after: by the
/// KeepAlives of a group whose next JOIN is far, and by the JOINs of one whose JOINs are its
/// speech. The callbacks are of the group's own member, or of a peer on a link the same read reads.
/// CONTROL: one callback longer than the lease, which no read can speak in, loses it. Turned red by
/// a read that speaks for its links alone between two callbacks (`Session::send_keep_alives_due`).
#[cfg(wz_keeps_between)]
#[test]
fn a_run_of_callbacks_leaves_the_session_a_member_of_its_group() {
    const LEASE_MS: u64 = 1_000;
    each_seed(|seed| {
        for (count, callback_ms, join_ms) in [
            (5, 400, 600_000),
            (40, 100, 600_000),
            (40, 100, 300),
            (1, 1_500, 600_000),
        ] {
            for from in [Caller::Group, Caller::Link] {
                let sim = Sim::new(seed);
                let scene = Scene::made(&sim, (LEASE_MS, join_ms), read_alone);
                let (called, held) = (Arc::<AtomicUsize>::default(), Arc::<AtomicUsize>::default());
                {
                    let (clock, other) = (sim.clock(), scene.other.clone());
                    let (called, held) = (called.clone(), held.clone());
                    subscribe(&scene.own, KEY, move |_| {
                        // What left before the call is heard before its time passes.
                        turn_beside();
                        clock.advance_ms(callback_ms);
                        turn_beside();
                        held.fetch_add(usize::from(holds_it(&other)), Ordering::SeqCst);
                        called.fetch_add(1, Ordering::SeqCst);
                    });
                }
                scene.calls(from, count);
                sim.reads_until(&scene.own, "every call", || {
                    called.load(Ordering::SeqCst) == count
                });
                let shape = format!(
                    "{count} of {callback_ms} ms by {from:?}, a JOIN each {join_ms} ms (seed \
                     {seed:#x})"
                );
                let kept = if callback_ms > LEASE_MS { 0 } else { count };
                assert_eq!(held.load(Ordering::SeqCst), kept, "{shape}");
                if kept == count {
                    let heard = Arc::<AtomicUsize>::default();
                    let into = heard.clone();
                    subscribe(&scene.other, OUT, move |_| {
                        into.fetch_add(1, Ordering::SeqCst);
                    });
                    put(&scene.own, OUT);
                    sim.reads_until(&scene.own, "the put after the calls", || {
                        heard.load(Ordering::SeqCst) == 1
                    });
                }
                SessionDrive::close(&*scene.own);
            }
        }
    });
}

/// What a group's member and a link's peer put is each heard within a round of the calls the other's
/// values make, however many of those wait, in one datagram or each in its own, and long as each takes,
/// and every one of those is handed. A read makes passes over the rows while they hold more, and each
/// pass is no longer. Turned red by a step of either that reads on past a call that took
/// long (`Session::step_ends`), and by a group's datagram left at such a call and read again by no later
/// step.
#[cfg(wz_keeps_between)]
#[test]
fn a_group_and_a_link_each_wait_for_one_call_of_the_others_values() {
    use wz_runtime_coop::ClockSource;
    const CALLS: usize = 100;
    const LASTS_MS: u64 = 12;
    each_seed(|seed| {
        for (from, together) in [
            (Caller::Group, false),
            (Caller::Group, true),
            (Caller::Link, false),
        ] {
            let sim = Sim::new(seed);
            let scene = Scene::made(&sim, (60_000, 600_000), read_alone);
            let (called, heard) = (Arc::<AtomicUsize>::default(), Arc::<AtomicUsize>::default());
            let late_us = Arc::<std::sync::Mutex<Vec<u64>>>::default();
            let (into, clock) = (called.clone(), sim.clock());
            subscribe(&scene.own, KEY, move |_| {
                clock.advance_ms(LASTS_MS);
                into.fetch_add(1, Ordering::SeqCst);
            });
            let (into, at, clock) = (heard.clone(), late_us.clone(), sim.clock());
            subscribe(&scene.own, OUT, move |_| {
                at.lock().unwrap().push(clock.now_us());
                into.fetch_add(1, Ordering::SeqCst);
            });
            sim.rest(&scene.own);
            if together {
                scene.other.batch_all(BatchStep::Start);
            }
            scene.calls(from, CALLS);
            if together {
                scene.other.batch_all(BatchStep::Stop);
            }
            let clock = sim.clock();
            let mut puts = Vec::new();
            // Each pass turns the group's row once.
            let passes = || scene.own.takes.group_row_turns.load(Ordering::Relaxed) as u64;
            let (mut read_at, mut passed, mut longest_us) = (clock.now_us(), passes(), 0);
            sim.reads_until(&scene.own, "every call", || {
                let made = (passes() - passed).max(1);
                longest_us = longest_us.max((clock.now_us() - read_at) / made);
                (read_at, passed) = (clock.now_us(), passes());
                let all = heard.load(Ordering::SeqCst) == puts.len();
                if called.load(Ordering::SeqCst) == CALLS {
                    return all;
                }
                if all {
                    puts.push(clock.now_us());
                    match from {
                        Caller::Group => scene.peer.push(OUT, b"1"),
                        Caller::Link => put(&scene.other, OUT),
                    }
                }
                false
            });
            // What came as the step began waits for all of it, whichever row is read first.
            assert!(
                longest_us <= 2 * LASTS_MS * 1_000,
                "a pass of {longest_us} us under the calls of {from:?}, in one datagram: {together} \
                 (seed {seed:#x})"
            );
            let at = late_us.lock().unwrap();
            let late = at.iter().zip(&puts).map(|(at, put)| (at - put) / 1_000);
            let late = late.max().expect("the other put");
            assert!(
                late <= 2 * LASTS_MS,
                "{late} ms behind the calls of {from:?}, in one datagram: {together} (seed {seed:#x})"
            );
            SessionDrive::close(&*scene.own);
        }
    });
}

/// A reply that waits for its link's room in the callback of the thread that reads the session's group
/// waits as beside another link: what the group's member sends meanwhile is taken off the group's socket
/// and handed over once the callback returned, in the order it was sent, before what the socket holds
/// then. A session of one reader and one whose reads lead and follow do so alike. The CONTROLS are that
/// the callback waited and that the member's datagrams had come. Turned red by a reply refused beside a
/// joined group, by one whose wait leaves the group's socket unread (`Session::read_group_on`), or by a
/// step that reads the socket before what was kept of it (`parked::KeptDatagrams`).
#[cfg(all(wz_reads_on, wz_keeps_between))]
#[test]
fn a_reply_waiting_in_a_callback_reads_the_group_on() {
    use super::queryable::{declare, heard_of, reply_own};
    use super::sim::{beside_the_next_withheld_room, datagrams_waiting_at, room_again};
    use wz_session_core::policy::ConcurrentReads;
    /// More than the link's batches and what the session holds of replies this long.
    const REPLIES: usize = 48;
    const LONG: usize = 3_500;
    const ASKED: &str = "demo/asked/x";
    const RID: u32 = 21;
    const PUTS: usize = 3;
    let reads = [ConcurrentReads::Off, ConcurrentReads::On];
    let carried = if cfg!(wz_leaders) { 2 } else { 1 };
    for reads in reads.into_iter().take(carried) {
        each_seed(|seed| {
            let shape = format!("{reads:?} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let scene = Scene::made(&sim, (60_000, 600_000), |policy| {
                read_alone(policy);
                policy
                    .select_concurrent_reads(reads)
                    .expect("the build's domain holds it");
            });
            let heard = Arc::<std::sync::Mutex<Vec<Vec<u8>>>>::default();
            let into = heard.clone();
            scene
                .own
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().unwrap().push(sample.payload.to_vec());
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            let told = Arc::<std::sync::Mutex<Vec<bool>>>::default();
            let into = told.clone();
            declare(&scene.own, ASKED, move |engine, query, row| {
                for _ in 0..REPLIES {
                    let went = reply_own(engine, query, row, &[0x5a; LONG]).is_ok();
                    into.lock().unwrap().push(went);
                }
            });
            sim.rest(&scene.own);
            let peer_at = sim
                .dialled_from(host(3), SocketAddr::new(SESSION_HOST, 7447))
                .expect("CONTROL: the peer dialled the session");
            sim.withhold_room(peer_at);
            let send = |by: &MemberEngine, number: u8| {
                let put = PublishOptions::put().with_locality(Locality::Remote);
                by.publish_on_wire_all(KEY, &WireKey::literal(), &[number], &put)
                    .expect("a put the group carries");
            };
            let found = std::rc::Rc::new(std::cell::Cell::new(None));
            let (finds, member, hears) = (found.clone(), scene.other.clone(), heard.clone());
            sim.beside_withheld_room(move || {
                for number in 0..PUTS {
                    send(&member, number as u8);
                }
                let came = datagrams_waiting_at(SESSION_HOST);
                beside_the_next_withheld_room(move || {
                    let left = datagrams_waiting_at(SESSION_HOST);
                    finds.set(Some((came, left, hears.lock().unwrap().len())));
                    send(&member, PUTS as u8);
                    room_again(peer_at);
                });
            });
            sim.reads_for_itself(true);
            scene.peer.send(super::Command::Query(RID, ASKED));
            sim.steps_until(&scene.own, 0, "the callback to return", || {
                told.lock().unwrap().len() == REPLIES
            });
            assert!(told.lock().unwrap().iter().all(|went| *went), "{shape}");
            let (came, left, inside) = found.get().expect("CONTROL: a wait was made");
            assert!(came >= PUTS, "CONTROL: {came} came, {shape}");
            assert_eq!((left, inside), (0, 0), "read, handed to nobody, {shape}");
            sim.give_room(peer_at);
            sim.steps_until(&scene.own, 0, "every put and the get's end", || {
                heard.lock().unwrap().len() > PUTS && heard_of(&scene.peer, RID).2 == 1
            });
            let sent: Vec<Vec<u8>> = (0..=PUTS).map(|number| vec![number as u8]).collect();
            assert_eq!(*heard.lock().unwrap(), sent, "{shape}");
            SessionDrive::close(&*scene.own);
        });
    }
}

/// The group's socket, which a reply that waits for its link's room in a callback sleeps on, is closed by
/// no close of the session made meanwhile: the group is left at once and the socket goes as the wait lets
/// go of it. The close is made on the test's thread, where another thread's would come between. A value closed under a wait is given to the next socket the program opens,
/// and the wait would sleep on that one. The CONTROLS are that the wait was made and that the close
/// returned inside it. Turned red by a wait that names the group's socket and holds nothing of it
/// (`Session::read_on_by`), or by a hold that outlasts the wait (`Session::let_go_read`).
#[cfg(all(wz_reads_on, wz_keeps_between, wz_leaders))]
#[test]
fn a_groups_socket_a_waiting_reply_sleeps_on_is_open_until_the_wait_ends() {
    use super::queryable::{declare, reply_own};
    use super::sim::{datagram_sockets_at, names_closed};
    use wz_session_core::policy::ConcurrentReads;
    /// More than the link's batches and what the session holds of replies this long.
    const REPLIES: usize = 48;
    const LONG: usize = 3_500;
    const ASKED: &str = "demo/asked/x";
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let scene = Scene::made(&sim, (60_000, 600_000), |policy| {
            read_alone(policy);
            policy
                .select_concurrent_reads(ConcurrentReads::On)
                .expect("the build's domain holds it");
        });
        let told = Arc::<AtomicUsize>::default();
        let into = told.clone();
        declare(&scene.own, ASKED, move |engine, query, row| {
            for _ in 0..REPLIES {
                let _ = reply_own(engine, query, row, &[0x5a; LONG]);
                into.fetch_add(1, Ordering::SeqCst);
            }
        });
        sim.rest(&scene.own);
        let peer_at = sim
            .dialled_from(host(3), SocketAddr::new(SESSION_HOST, 7447))
            .expect("CONTROL: the peer dialled the session");
        sim.withhold_room(peer_at);
        let found = std::rc::Rc::new(std::cell::Cell::new(None));
        let (finds, closes, inside) = (found.clone(), scene.own.clone(), told.clone());
        sim.beside_withheld_room(move || {
            SessionDrive::close(&*closes);
            finds.set(Some((
                inside.load(Ordering::SeqCst) < REPLIES,
                datagram_sockets_at(SESSION_HOST),
            )));
        });
        sim.reads_for_itself(true);
        scene.peer.send(super::Command::Query(21, ASKED));
        sim.steps_until(&scene.own, 0, "the callback to return", || {
            told.load(Ordering::SeqCst) == REPLIES
        });
        assert_eq!(names_closed(), 0, "a name closed in a wait, seed {seed:#x}");
        assert_eq!(
            found.get(),
            Some((true, 1)),
            "the callback under way as the close returned, and the group's socket open, seed {seed:#x}"
        );
        assert_eq!(datagram_sockets_at(SESSION_HOST), 0, "seed {seed:#x}");
    });
}

/// A reply that waits for its link's room in the callback of the thread that reads the session's group
/// sleeps until the room comes, and looks at the clock for no group: the group's socket ends the sleep as a
/// link's does, so what the member sends meanwhile is taken off it as it comes. The CONTROLS are that the
/// wait lasted until the room came, and that the member's value was heard after the callback alone. Turned
/// red by a wait that looks at the group every so often (`GroupPump::read_ahead` naming nothing): a
/// thousand looks for each second of it.
#[cfg(all(wz_reads_on, wz_keeps_between))]
#[test]
fn a_reply_waiting_beside_a_group_looks_at_no_clock() {
    use super::queryable::{declare, reply_own};
    use super::sim::datagrams_waiting_at;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::policy::ConcurrentReads;
    /// More than the link's batches and what the session holds of replies this long.
    const REPLIES: usize = 48;
    const LONG: usize = 3_500;
    const ASKED: &str = "demo/asked/x";
    const ROOM_US: u64 = 500_000;
    /// One for each reply at most, and those the member's value and the KeepAlives end.
    const LOOKS: usize = REPLIES + 8;
    let reads = [ConcurrentReads::Off, ConcurrentReads::On];
    let carried = if cfg!(wz_leaders) { 2 } else { 1 };
    for reads in reads.into_iter().take(carried) {
        each_seed(|seed| {
            let shape = format!("{reads:?} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let scene = Scene::made(&sim, (60_000, 600_000), |policy| {
                read_alone(policy);
                policy
                    .select_concurrent_reads(reads)
                    .expect("the build's domain holds it");
            });
            // The member says nothing of itself in the wait but what the test has it put: the
            // JOINs close behind its first are said by now.
            sim.opening_passes(|| sim.turns_to_rest());
            let heard = Arc::new(AtomicUsize::new(0));
            let into = heard.clone();
            subscribe(&scene.own, KEY, move |_| {
                into.fetch_add(1, Ordering::SeqCst);
            });
            let told = Arc::<std::sync::Mutex<Vec<(bool, usize)>>>::default();
            let (into, values) = (told.clone(), heard.clone());
            declare(&scene.own, ASKED, move |engine, query, row| {
                for _ in 0..REPLIES {
                    let went = reply_own(engine, query, row, &[0x5a; LONG]).is_ok();
                    let heard = values.load(Ordering::SeqCst);
                    into.lock().unwrap().push((went, heard));
                }
            });
            sim.rest(&scene.own);
            let peer_at = sim
                .dialled_from(host(3), SocketAddr::new(SESSION_HOST, 7447))
                .expect("CONTROL: the peer dialled the session");
            sim.withhold_room(peer_at);
            let member = scene.other.clone();
            sim.beside_withheld_room(move || put(&member, KEY));
            sim.reads_for_itself(true);
            let from_us = sim.clock().now_us();
            sim.room_again_at(peer_at, from_us + ROOM_US);
            let looks = || scene.own.takes.slot_waits_made.load(Ordering::SeqCst);
            let before = looks();
            scene.peer.send(super::Command::Query(21, ASKED));
            sim.steps_until(&scene.own, 0, "the callback to return", || {
                told.lock().unwrap().len() == REPLIES
            });
            let (made, took_us) = (looks() - before, sim.clock().now_us() - from_us);
            assert!(took_us >= ROOM_US, "CONTROL: {took_us} us, {shape}");
            assert!(made <= LOOKS, "{made} looks in {took_us} us, {shape}");
            assert!(
                told.lock().unwrap().iter().all(|told| *told == (true, 0)),
                "{shape}"
            );
            assert_eq!(datagrams_waiting_at(SESSION_HOST), 0, "{shape}");
            sim.steps_until(&scene.own, 0, "the member's value", || {
                heard.load(Ordering::SeqCst) == 1
            });
            SessionDrive::close(&*scene.own);
        });
    }
}

/// Values a member puts while the callbacks run leave the session no longer silent in its group than
/// the interval of its KeepAlives and one callback: a KeepAlive that came due in a callback leaves
/// before the next begins, whether the next value came with the last one, waits in the group's
/// socket or comes as the callback ends, and whether the read takes what the socket holds or waits
/// in the group's receive before each datagram (`Read::Run`). The session sends two KeepAlives in a
/// lease, each paced after its last send, and hears a value each `gap_ms`, the first at any place in
/// the interval. CONTROL: the values wait behind one another where they come faster than their
/// callbacks run, and the group hears the session speak. Turned red by a callback begun with no look
/// at the group's KeepAlive (`Session::keep_groups`), by a run that reads on past a wait untold
/// (`wz_session_core::group_step::StepReads::take_run`), or by a look the session's lock held
/// again keeps from being made (`DirectSink::goes_on_held`).
#[cfg(all(wz_keeps_between, feature = "keep-alive-after-send"))]
#[test]
fn no_callback_begins_behind_a_groups_keep_alive_that_came_due() {
    use std::sync::Mutex;

    use super::sim::{addressed_beside, SetClock, SimUdpSocket};
    use super::world_group::GROUP_AT;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::policy::KeepAlivePace;

    const COUNT: usize = 24;
    const LEASE_MS: u64 = 1_000;
    const INTERVAL_MS: u64 = 500;

    /// How the test has the session read.
    #[derive(Clone, Copy, Debug)]
    enum Read {
        Step,
        All,
        One,
        /// One run of waits in the group's receive, as a host's read waits there.
        #[cfg(all(feature = "threads", feature = "app-transport"))]
        Run,
    }

    /// The other member, which puts the values as their time comes, and what the group heard of
    /// the session: how often it spoke, when last, and the longest silence at a callback's end.
    struct Watched {
        clock: SetClock,
        other: EngineHold<MemberEngine>,
        hears: SocketAddr,
        from_us: u64,
        gap_ms: u64,
        put: usize,
        /// The datagrams the group carried when the session's were last told from the others'.
        carried: usize,
        spoke: usize,
        spoke_us: u64,
        silent_us: u64,
        waited: usize,
    }

    impl Watched {
        /// What left since the group was last looked at, but for the other member, is the
        /// session's.
        fn notes_speech(&mut self) {
            let carried = addressed_beside(self.hears);
            if carried != self.carried {
                self.spoke += carried - self.carried;
                (self.carried, self.spoke_us) = (carried, self.clock.now_us());
            }
        }

        /// Turn the other member, which puts the values whose time came: how many it put so far.
        fn puts(&mut self) -> usize {
            self.notes_speech();
            let now_us = self.clock.now_us();
            while self.put < COUNT && self.from_us + self.put as u64 * self.gap_ms * 1_000 <= now_us
            {
                put(&self.other, KEY);
                self.put += 1;
            }
            turn_beside();
            self.carried = addressed_beside(self.hears);
            self.put
        }
    }

    let spoken =
        |seed, several: bool, (first_ms, callback_ms, gap_ms, by): (u64, u64, u64, Read)| {
            let sim = Sim::new(seed);
            let own = open_member_under(
                &sim,
                SESSION_HOST,
                OWN,
                |config| {
                    config.lease_ms = LEASE_MS;
                    config.groups[0].profile.lease_ms = LEASE_MS;
                    config.groups[0].profile.join_interval_ms = 600_000;
                    config
                        .limits
                        .select_pico_keepalives_per_lease(2)
                        .expect("a session states its own count");
                },
                |policy| {
                    read_alone(policy);
                    policy
                        .select_keep_alive_pace(KeepAlivePace::AfterLastSend)
                        .expect("a build of keep-alive-after-send holds after-last-send");
                    #[cfg(not(wz_leaders))]
                    let _ = several;
                    #[cfg(wz_leaders)]
                    policy
                        .select_concurrent_reads(if several {
                            wz_session_core::policy::ConcurrentReads::On
                        } else {
                            wz_session_core::policy::ConcurrentReads::Off
                        })
                        .expect("a build with concurrent reads admits either");
                },
            );
            let other = member(&sim, 4, OTHER, (60_000, 600_000), |_| {});
            let _handed = sim.beside(&other);
            sim.reads_until(&own, "the members to know each other", || {
                holds_it(&other) && own.group_member_zids() == [vec![OTHER; 4]]
            });
            // A host of the group that hears it and says nothing.
            let hears = SocketAddr::new(host(5), GROUP_AT.port());
            let hearer = SimUdpSocket::bind(hears).expect("a port nothing holds");
            hearer.receive_group(GROUP_AT);
            let clock = sim.clock();
            let watched = Arc::new(Mutex::new(Watched {
                clock: clock.clone(),
                other,
                hears,
                from_us: u64::MAX,
                gap_ms,
                put: 0,
                carried: 0,
                spoke: 0,
                spoke_us: 0,
                silent_us: 0,
                waited: 0,
            }));
            let called = Arc::<AtomicUsize>::default();
            {
                let (clock, watched, called) = (clock.clone(), watched.clone(), called.clone());
                subscribe(&own, KEY, move |_| {
                    let mut watched = watched.lock().unwrap();
                    watched.notes_speech();
                    clock.advance_ms(callback_ms);
                    let silent_us = clock.now_us() - watched.spoke_us;
                    watched.silent_us = watched.silent_us.max(silent_us);
                    let calls = called.fetch_add(1, Ordering::SeqCst) + 1;
                    let put = watched.puts();
                    watched.waited = watched.waited.max(put - calls);
                });
            }
            sim.rest(&own);
            {
                let mut watched = watched.lock().unwrap();
                watched.carried = addressed_beside(hears);
                watched.spoke_us = clock.now_us();
                watched.from_us = clock.now_us() + first_ms * 1_000;
            }
            while called.load(Ordering::SeqCst) < COUNT {
                if watched.lock().unwrap().puts() == called.load(Ordering::SeqCst) {
                    clock.advance_ms(1);
                }
                match by {
                    Read::Step => drop(SessionDrive::step_once(&*own, 0)),
                    Read::All => drop(SessionDrive::read(&*own, false)),
                    Read::One => drop(SessionDrive::read(&*own, true)),
                    #[cfg(all(feature = "threads", feature = "app-transport"))]
                    Read::Run => {
                        let (watched, called) = (watched.clone(), called.clone());
                        own.reading_a_group_run(move || {
                            watched.lock().unwrap().puts() > called.load(Ordering::SeqCst)
                        })
                        .expect("the member's group holds its session");
                    }
                }
                // What the read sent, it sent by now.
                watched.lock().unwrap().notes_speech();
            }
            SessionDrive::close(&*own);
            let watched = watched.lock().unwrap();
            (watched.spoke, watched.silent_us, watched.waited)
        };
    each_seed(|seed| {
        for several in [false, cfg!(wz_leaders)] {
            for (callback_ms, gap_ms) in [
                (200, 50),
                (300, 100),
                (400, 100),
                (450, 200),
                (300, 300),
                (400, 400),
            ] {
                for first_ms in [0, 100, 200, 300, 400] {
                    for by in [
                        Read::Step,
                        Read::All,
                        Read::One,
                        #[cfg(all(feature = "threads", feature = "app-transport"))]
                        Read::Run,
                    ] {
                        let scene = (first_ms, callback_ms, gap_ms, by);
                        let (spoke, silent_us, waited) = spoken(seed, several, scene);
                        let shape = format!(
                            "a callback of {callback_ms} ms, a value each {gap_ms} ms, the first \
                             {first_ms} ms after the group was heard, by {by:?}, read by several: \
                             {several} (seed {seed:#x})"
                        );
                        assert!(spoke >= 4, "CONTROL: spoke {spoke} times: {shape}");
                        assert!(gap_ms == callback_ms || waited > 3, "CONTROL: {shape}");
                        assert!(
                            silent_us <= (INTERVAL_MS + callback_ms + 2) * 1_000,
                            "silent for {silent_us} us: {shape}"
                        );
                    }
                }
            }
        }
    });
}

/// The group's own sends made between two callbacks are those its step would have made: a group
/// whose callbacks take no time sends as many JOINs and KeepAlives in the same stretch as one read
/// with nothing to hear, neither fewer nor one twice. Turned red by a step that sends again what
/// left beside it (`RowSends::dues_beside`), or a sender beside that counts its next due from the
/// time it sent at (`GroupTx::keep_beside`).
#[cfg(wz_keeps_between)]
#[test]
fn what_leaves_between_two_callbacks_is_not_sent_again_by_the_step() {
    use super::sim::SimUdpSocket;
    use super::world_group::GROUP_AT;

    const LEASE_MS: u64 = 900;
    const TURN_MS: u64 = 50;
    const TURNS: usize = 60;
    each_seed(|seed| {
        for join_ms in [600_000, 200] {
            let sent = [false, true].map(|heard| {
                let sim = Sim::new(seed);
                let own = member(&sim, 2, OWN, (LEASE_MS, join_ms), read_alone);
                let peer = sim.tcp_stand_in_dialling(
                    host(3),
                    SocketAddr::new(SESSION_HOST, 7447),
                    0xc1,
                    WhatAmI::Client,
                );
                sim.reads_until(&own, "the peer's link", || {
                    own.faces_up() == 1 && peer.established()
                });
                let called = Arc::<AtomicUsize>::default();
                let into = called.clone();
                let clock = sim.clock();
                subscribe(&own, KEY, move |_| {
                    clock.advance_ms(TURN_MS);
                    into.fetch_add(1, Ordering::SeqCst);
                });
                // A host of the group that hears it and says nothing.
                let hears = SocketAddr::new(host(5), GROUP_AT.port());
                let hearer = SimUdpSocket::bind(hears).expect("a port nothing holds");
                hearer.receive_group(GROUP_AT);
                if heard {
                    for _ in 0..TURNS {
                        peer.push(KEY, b"1");
                    }
                    sim.reads_until(&own, "every call", || {
                        called.load(Ordering::SeqCst) == TURNS
                    });
                } else {
                    for _ in 0..TURNS {
                        sim.advance_ms(TURN_MS);
                        sim.rest(&own);
                    }
                }
                sim.rest(&own);
                let sent = sim.addressed_to(hears);
                SessionDrive::close(&*own);
                sent
            });
            assert!(
                sent[0] >= 9,
                "CONTROL: the quiet group spoke {} times",
                sent[0]
            );
            assert_eq!(
                sent[1], sent[0],
                "a JOIN each {join_ms} ms (seed {seed:#x})"
            );
        }
    });
}

/// A session no thread ran for longer than its lease is one its group let go of, and what it puts
/// next is heard all the same, the first put of all: a JOIN leaves ahead of it, or at the step it
/// makes before the put, whose KeepAlive alone would leave it unknown until its next beacon. The
/// CONTROL is the other member, which let go of it. Turned red by a put that reads no clock
/// (`GroupTx::join_if_awaited`), and by a step that ends its tick with a KeepAlive however late
/// (`GroupStep::own_sends`).
#[cfg(wz_keeps_between)]
#[test]
fn the_first_put_after_a_silence_past_the_lease_is_heard() {
    /// The lease, the time between two JOINs and the silence, in milliseconds: one just past a
    /// lease shorter than that time, whose next JOIN is far, and one past a lease of several such
    /// times, whose JOIN is due with the first put.
    const SILENCES: [((u64, u64), u64); 2] = [((1_000, 2_500), 1_100), ((10_000, 2_500), 11_000)];
    each_seed(|seed| {
        for ((terms, silent_ms), steps_first, after_last_send) in SILENCES
            .into_iter()
            .flat_map(|scene| [(scene, false), (scene, true)])
            .flat_map(|(scene, first)| [(scene, first, false), (scene, first, true)])
        {
            let sim = Sim::new(seed);
            let own = member(&sim, 2, OWN, terms, |policy| {
                read_alone(policy);
                #[cfg(feature = "keep-alive-after-send")]
                if after_last_send {
                    policy
                        .select_keep_alive_pace(
                            wz_session_core::policy::KeepAlivePace::AfterLastSend,
                        )
                        .expect("a build of keep-alive-after-send holds after-last-send");
                }
                #[cfg(not(feature = "keep-alive-after-send"))]
                let _ = after_last_send;
            });
            let other = member(&sim, 4, OTHER, terms, |_| {});
            let _handed = sim.beside(&other);
            sim.reads_until(&own, "the members to know each other", || {
                holds_it(&other) && own.group_member_zids() == [vec![OTHER; 4]]
            });
            let heard = Arc::<AtomicUsize>::default();
            let into = heard.clone();
            subscribe(&other, OUT, move |_| {
                into.fetch_add(1, Ordering::SeqCst);
            });
            sim.advance_ms(silent_ms);
            turn_beside();
            assert!(!holds_it(&other), "CONTROL: the lease ran out");
            if steps_first {
                sim.rest(&own);
                turn_beside();
                assert!(holds_it(&other), "met again by the step's JOIN");
            }
            put(&own, OUT);
            put(&own, OUT);
            sim.reads_until(&own, "both puts after the silence", || {
                heard.load(Ordering::SeqCst) == 2
            });
            SessionDrive::close(&*own);
        }
    });
}

/// Wherever the thread that makes a group's own sends, or a put, is kept from running for longer than
/// the lease, with the group's send place in its hands, what the session puts next is heard: at each
/// read it makes of the clock in turn, the other member letting go of it meanwhile. A put kept from
/// running inside its own send is the one that may be lost, not the one behind it. The CONTROL is that
/// the other member let go of the session each time. Turned red by a KeepAlive sent late, whose stamp
/// ends the silence for the sends behind it, judged by the time its step or its keeper read before
/// (`GroupTx::own_sends`).
#[cfg(all(wz_keeps_between, feature = "keep-alive-after-send"))]
#[test]
fn what_follows_a_send_kept_from_running_past_the_lease_is_heard() {
    use wz_session_core::policy::KeepAlivePace;

    /// The lease and the time between two JOINs, whose next is out of the test's reach.
    const TERMS: (u64, u64) = (1_000, 600_000);
    /// Until the session's KeepAlive is due and the lease has not run out.
    const QUIET_MS: u64 = 500;
    const KEPT_MS: u64 = 1_100;
    /// What is kept from running.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Kept {
        Step,
        Put,
    }

    each_seed(|seed| {
        for (kept, pace) in [
            (Kept::Step, KeepAlivePace::AfterLastSend),
            (Kept::Step, KeepAlivePace::Tick),
            (Kept::Put, KeepAlivePace::AfterLastSend),
        ] {
            for reads_before in 0.. {
                let sim = Sim::new(seed);
                let own = member(&sim, 2, OWN, TERMS, |policy| {
                    read_alone(policy);
                    policy
                        .select_keep_alive_pace(pace)
                        .expect("a build of keep-alive-after-send holds both");
                });
                let other = member(&sim, 4, OTHER, TERMS, |_| {});
                let _handed = sim.beside(&other);
                sim.reads_until(&own, "the members to know each other", || {
                    holds_it(&other) && own.group_member_zids() == [vec![OTHER; 4]]
                });
                let heard = Arc::<AtomicUsize>::default();
                let into = heard.clone();
                subscribe(&other, OUT, move |_| {
                    into.fetch_add(1, Ordering::SeqCst);
                });
                sim.rest(&own);
                if kept == Kept::Step {
                    sim.advance_ms(QUIET_MS);
                }
                let hears = EngineHold::downgrade(&other);
                sim.stall_at_read(reads_before, KEPT_MS, move || {
                    let hears = hears.upgrade().expect("the other member");
                    assert!(!holds_it(&hears), "CONTROL: the lease ran out");
                });
                match kept {
                    Kept::Step => sim.rest(&own),
                    Kept::Put => put(&own, KEY),
                }
                let stalled = sim.stalled();
                put(&own, OUT);
                put(&own, OUT);
                sim.reads_until(
                    &own,
                    &format!("the puts behind a {kept:?} kept at read {reads_before} ({pace:?})"),
                    || heard.load(Ordering::SeqCst) == 2,
                );
                SessionDrive::close(&*own);
                if !stalled {
                    assert_ne!(reads_before, 0, "CONTROL: the {kept:?} reads the clock");
                    break;
                }
            }
        }
    });
}

/// A session no thread ran for longer than its lease hears what its members sent meanwhile, each of
/// them, and holds them still: it reads what waits at its socket before it judges them silent.
/// Turned red by a step that judges its members after the first datagram, which lets go of every
/// member but the one that sent it and drops what they put (`StepReads::judge_owed`).
#[cfg(wz_keeps_between)]
#[test]
fn a_session_held_past_the_lease_hears_what_its_members_put_meanwhile() {
    const LEASE_MS: u64 = 1_000;
    const TICK_MS: u64 = 100;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let own = member(&sim, 2, OWN, (LEASE_MS, 600_000), read_alone);
        let others = [(4, OTHER), (5, 0xa2)]
            .map(|(last, id)| member(&sim, last, id, (LEASE_MS, 600_000), |_| {}));
        let _handed = others.each_ref().map(|other| sim.beside(other));
        sim.reads_until(&own, "the members to know each other", || {
            own.group_member_zids().len() == 2
                && (others.iter()).all(|other| other.group_member_zids().len() == 2)
        });
        let heard = Arc::<AtomicUsize>::default();
        let into = heard.clone();
        subscribe(&own, KEY, move |_| {
            into.fetch_add(1, Ordering::SeqCst);
        });
        sim.rest(&own);
        for _ in 0..2 * LEASE_MS / TICK_MS {
            sim.advance_ms(TICK_MS);
            turn_beside();
        }
        for other in &others {
            put(other, KEY);
        }
        turn_beside();
        sim.rest(&own);
        assert_eq!(heard.load(Ordering::SeqCst), 2, "a put of each member");
        assert_eq!(own.group_member_zids().len(), 2, "each a member still");
        SessionDrive::close(&*own);
    });
}

/// The session's own lease task beside the read.
#[cfg(all(feature = "lease-beside-read", feature = "model"))]
mod by_the_lease_task {
    use wz_host_sync::Parker;
    use wz_session_core::policy::LeaseBesideRead;

    use super::super::own_lease::{a_tick_passes, read_until, HELD_TICKS, LEASE_MS};
    use super::super::sim::drawn_schedules;
    use super::*;

    /// A group whose place another thread holds costs the lease task no turn while it is held, and
    /// what the group owes leaves as the place is let go of: the task is rung then, and sleeps
    /// until then. The holder stands for a send that waits for its socket. CONTROL: the group owed
    /// a KeepAlive in the hold, none of which left. Turned red by a task that looks at a held place
    /// again and again (`Session::keep_groups_beside`), and by a place whose holder rings nobody
    /// (`Session::lease_ringer`), whose group is kept at the task's next tick.
    #[cfg(all(wz_group_rings, feature = "app-transport"))]
    #[test]
    fn a_group_whose_place_is_held_is_kept_as_it_is_let_go_of() {
        use super::super::own_lease::others_run_for;
        use super::super::sim::addressed_beside;
        use super::super::world_group::GROUP_AT;

        /// The ticks of the hold, short of the lease.
        const TICKS: usize = 2;
        drawn_schedules(|sim| {
            let scene = Scene::made(sim, (LEASE_MS, 600_000), |policy| {
                policy
                    .select_lease_beside_read(LeaseBesideRead::On)
                    .expect("the build's domain holds it");
            });
            let other_at = SocketAddr::new(host(4), GROUP_AT.port());
            scene.calls(Caller::Link, 1);
            sim.turns_to_rest();
            sim.waits_block();
            let over = Arc::<Parker>::default();
            {
                let (session, clock) = (EngineHold::downgrade(&scene.own), sim.clock());
                let over = over.clone();
                subscribe(&scene.own, KEY, move |_| {
                    let own = session.upgrade().expect("the session that calls back");
                    let turns = || own.takes.lease_turns.load(Ordering::SeqCst);
                    // The hold begins with the task asleep.
                    a_tick_passes(&clock);
                    let (sent, turned) = own
                        .holding_the_group_place(|| {
                            let (sent, turned) = (addressed_beside(other_at), turns());
                            for _ in 0..TICKS {
                                a_tick_passes(&clock);
                            }
                            assert_eq!(addressed_beside(other_at), sent, "CONTROL: held");
                            (sent, turns() - turned)
                        })
                        .expect("the group's row holds its send part");
                    // `a_tick_passes` sleeps two ticks of the task's, each of which it turns in.
                    assert!(
                        (TICKS..=2 * TICKS + 1).contains(&turned),
                        "{turned} turns in {TICKS} ticks of a hold"
                    );
                    // Shorter than a tick: the task sends what it was rung for, and no tick is due.
                    others_run_for(1);
                    assert!(
                        addressed_beside(other_at) > sent,
                        "kept as it was let go of"
                    );
                    over.unpark();
                });
            }
            read_until(&scene.own, &over);
            SessionDrive::close(&*scene.own);
        });
    }

    /// A callback that blocks past the lease leaves the session a member of its group: the other
    /// member holds it at the end of every tick of the callback, and hears what the callback puts
    /// last. The callback is of the group's own member, or of a peer on a link the same read reads.
    /// CONTROL: with the policy off the other member has let go of it before the callback ends.
    /// Turned red by a lease task that reaches the session's links alone
    /// (`Session::path_lease_turn`), or that is not rung as the group is joined
    /// (`Session::group_input`).
    #[test]
    fn a_callback_that_blocks_past_the_lease_leaves_the_session_a_member() {
        for (value, from) in [
            (LeaseBesideRead::On, Caller::Group),
            (LeaseBesideRead::On, Caller::Link),
            (LeaseBesideRead::Off, Caller::Group),
        ] {
            drawn_schedules(move |sim| {
                let scene = Scene::made(sim, (LEASE_MS, 600_000), |policy| {
                    policy
                        .select_lease_beside_read(value)
                        .expect("the build's domain holds it");
                });
                let heard = Arc::<AtomicUsize>::default();
                let into = heard.clone();
                subscribe(&scene.other, OUT, move |_| {
                    into.fetch_add(1, Ordering::SeqCst);
                });
                scene.calls(from, 1);
                sim.turns_to_rest();
                sim.waits_block();
                let over = Arc::<Parker>::default();
                let held = Arc::<AtomicUsize>::default();
                {
                    let (session, clock) = (EngineHold::downgrade(&scene.own), sim.clock());
                    let (over, held) = (over.clone(), held.clone());
                    let other = scene.other.clone();
                    subscribe(&scene.own, KEY, move |_| {
                        for _ in 0..HELD_TICKS {
                            a_tick_passes(&clock);
                            turn_beside();
                            held.fetch_add(usize::from(holds_it(&other)), Ordering::SeqCst);
                        }
                        if value == LeaseBesideRead::Off {
                            assert!(!holds_it(&other), "CONTROL: the lease ran out");
                        }
                        put(
                            &session.upgrade().expect("the session that calls back"),
                            OUT,
                        );
                        over.unpark();
                    });
                }
                read_until(&scene.own, &over);
                if value == LeaseBesideRead::On {
                    assert_eq!(
                        held.load(Ordering::SeqCst),
                        HELD_TICKS,
                        "held through every tick of a callback by {from:?}"
                    );
                    sim.turns_to_rest();
                    assert_eq!(heard.load(Ordering::SeqCst), 1, "the callback's put");
                }
                SessionDrive::close(&*scene.own);
            });
        }
    }
}
