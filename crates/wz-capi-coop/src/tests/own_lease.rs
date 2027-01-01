// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's own lease task (`lease-beside-read`, `Session::run_lease` over every link): the
//! keep-alives of a session whose policy asks it leave while its read is inside a callback of the
//! program, on every link, and the task starts, stops and ends with the read task. The read task's
//! body runs on the test's thread, whose world the links are, and the lease task on a thread of
//! the search's own.

use core::sync::atomic::{AtomicUsize, Ordering};
use std::net::SocketAddr;
use std::sync::Arc;

use wz_capi_port::{ListenerAsk, ReadTaskStartRefused, SessionDrive, SubscriberSink, WireKey};
use wz_host_sync::model::scope;
use wz_host_sync::{Mutex, Parker};
use wz_platform::os;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{KeepAlivePace, LeaseBesideRead};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

use super::sim::{
    addressed_beside, drawn_schedules, each_seed, every_schedule, turn_beside, SetClock, Sim,
    SimEngine, StandIn, STAND_IN_AT,
};
use super::{CatchAll, Stated};
use crate::engine::ReaderBody;
use crate::{CoopConfig, CoopLinks, DialSet, EngineHold, Session};

/// The lease the session and its peers advertise, short so the ticks pass in a few moves of the
/// clock.
pub(super) const LEASE_MS: u64 = 600;

/// The tick of that lease in which the session keeps a silent link alive (`KeepAliveConf::PICO`).
const TICK_MS: u64 = LEASE_MS / 3;

/// How many ticks a blocking callback of these tests holds the read for: past a lease of the
/// session's and one of a peer's whose last word came a tick before it, and with the tick it is
/// entered in twice the lease.
pub(super) const HELD_TICKS: usize = (LEASE_MS / TICK_MS + 2) as usize;

/// The reads a test makes in each tick, past what two links have to read and to end in one.
const READS_A_TICK: usize = 4;

/// A second node the session dials, a link of its own.
const OTHER_AT: SocketAddr = SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
    7447,
);

const KEY: &str = "demo/own/lease";

/// `config` with the lease of these tests.
fn leasing(config: Stated) -> Stated {
    config.with(|config| CoopConfig {
        lease_ms: LEASE_MS,
        ..config
    })
}

/// The session `config` opens, its `lease-beside-read` policy stated as `value`.
fn open(sim: &Sim, config: Stated, value: LeaseBesideRead) -> EngineHold<SimEngine> {
    open_paced(sim, config, value, KeepAlivePace::Tick)
}

/// [`open`], each link's keep-alives paced by `pace`.
fn open_paced(
    sim: &Sim,
    config: Stated,
    value: LeaseBesideRead,
    pace: KeepAlivePace,
) -> EngineHold<SimEngine> {
    let policy = policy_of(&config, value, pace);
    sim.open_under(config, policy)
}

/// The policies of the session `config` opens, two of them stated as `value` and `pace`.
fn policy_of(
    config: &Stated,
    value: LeaseBesideRead,
    pace: KeepAlivePace,
) -> wz_session_core::policy::SessionPolicy {
    let mut policy = crate::engine::resolve_policy(config);
    policy
        .select_lease_beside_read(value)
        .expect("the build's domain holds it");
    policy
        .select_keep_alive_pace(pace)
        .expect("the build's domain holds it");
    policy
}

/// Declare a subscriber of [`KEY`] on `engine` whose callback is `call`.
fn subscribe<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    call: impl Fn() + Send + Sync + 'static,
) {
    engine
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| call()),
            ),
        )
        .expect("the session declares the subscriber");
}

/// Start the read task of `engine` with no thread of its own reading: its thread returns at once,
/// so the lease task is all of the start that runs, and the test reads where it wants a read.
fn start_unread(engine: &SimEngine) -> Result<(), ReadTaskStartRefused> {
    engine.start_reader(false, |body| {
        os::spawn(move || drop(body)).map_err(|_| ReadTaskStartRefused::NoThread)
    })
}

/// Run the read task of `engine` on the calling thread, the world's, until `over` is told: a
/// thread beside it then stops the task as a program does. A team's other threads read nothing: a
/// world is its thread's own, and in theirs, whose waits do not block, a read would spin.
pub(super) fn read_until<L: CoopLinks + 'static>(engine: &Session<L, SetClock>, over: &Parker)
where
    Session<L, SetClock>: Sync,
{
    read_beside_until(engine, over, drop);
}

/// [`read_until`], each of a team's other threads running `member` of its body.
fn read_beside_until<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    over: &Parker,
    member: impl Fn(ReaderBody<L, SetClock>) + Clone + Send + 'static,
) where
    Session<L, SetClock>: Sync,
{
    let made = Mutex::new(None);
    let ended = Arc::<Parker>::default();
    engine
        .start_reader(false, |body| {
            let mut first = made.lock();
            if first.is_some() {
                let member = member.clone();
                return os::spawn(move || member(body)).map_err(|_| ReadTaskStartRefused::NoThread);
            }
            *first = Some(body);
            let ended = ended.clone();
            os::spawn(move || ended.park()).map_err(|_| ReadTaskStartRefused::NoThread)
        })
        .expect("the read task starts");
    let body = made.lock().take().expect("the start gave its body");
    scope(|threads| {
        let stopping = threads.spawn(|| {
            over.park();
            let _ = SessionDrive::stop_read_task(engine);
        });
        body.run();
        ended.unpark();
        stopping.join();
    });
}

/// One tick of the session's keep-alives passes, on its clock and then on the one the lease task
/// waits on. The task's wait is a tick at most, so a turn of its begins inside two of them whichever
/// thread runs first at an instant both wake at, and the model's clock moves only once every other
/// thread of the run sleeps: the turn the tick owes is made when this returns.
pub(super) fn a_tick_passes(clock: &SetClock) {
    clock.advance_ms(TICK_MS);
    others_run_for(2 * TICK_MS);
}

/// Let `ms` pass on the clock the threads of the run wait on, which moves only once every other of
/// them sleeps: what each was woken to do before the call is done when this returns, whatever the
/// host's load, and the clock of the session's passes stands still.
pub(super) fn others_run_for(ms: u64) {
    wz_host_sync::sleep_ms(ms);
}

/// How many datagrams were sent to each of the two nodes so far.
fn heard() -> [usize; 2] {
    [addressed_beside(STAND_IN_AT), addressed_beside(OTHER_AT)]
}

/// The two nodes a session of these tests dials, each a link of its own.
fn two_nodes(sim: &Sim) -> [StandIn; 2] {
    [
        sim.stand_in_leasing(LEASE_MS, CatchAll::None),
        sim.stand_in_as(OTHER_AT, 0x5a, CatchAll::Held),
    ]
}

/// The config of a session that dials both of [`two_nodes`], each a peer of its own.
fn dialling_both(sim: &Sim) -> Stated {
    leasing(sim.config())
        .with(|config| CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            dial_set: DialSet::Every,
            ..asks
        })
        .dial(vec![
            format!("udp/{STAND_IN_AT}"),
            format!("udp/{OTHER_AT}"),
        ])
}

/// A callback that blocks past the lease leaves both peers hearing the session: a KeepAlive reaches
/// each link in every tick of it, the peers' own signals wait unread in the sockets meanwhile, and
/// neither link is ended for them once the callback has returned. A put the callback makes last,
/// answered as sent, reaches the peer that subscribes to it. CONTROL: with the policy off no tick
/// of the same callback is heard, on either link. So with a keep-alive an interval after a link's
/// last send as with one at a tick's end, and so in a session that states no policy at all. Turned red
/// by a start that makes no lease task (`Session::start_path_tasks`), a task that reaches one link of
/// the two (`PathTaskTable::leases_row`), or a `lease-beside-read` that defaults to `off`.
#[test]
fn a_callback_that_blocks_past_the_lease_leaves_every_peer_hearing_the_session() {
    let ways = [
        None,
        Some((LeaseBesideRead::On, KeepAlivePace::Tick)),
        #[cfg(feature = "keep-alive-after-send")]
        Some((LeaseBesideRead::On, KeepAlivePace::AfterLastSend)),
        Some((LeaseBesideRead::Off, KeepAlivePace::Tick)),
    ];
    for stated in ways {
        let value = stated.map_or(LeaseBesideRead::On, |(value, _)| value);
        drawn_schedules(move |sim| {
            let nodes = two_nodes(sim);
            let engine = match stated {
                Some((value, pace)) => open_paced(sim, dialling_both(sim), value, pace),
                None => sim.open(dialling_both(sim)),
            };
            assert_eq!(engine.faces_up(), 2);
            sim.waits_sleep();
            let over = Arc::<Parker>::default();
            let ticks = Arc::<AtomicUsize>::default();
            {
                let (session, clock) = (EngineHold::downgrade(&engine), sim.clock());
                let (over, ticks) = (over.clone(), ticks.clone());
                subscribe(&engine, move || {
                    // The tick the callback is entered in may have spoken already.
                    a_tick_passes(&clock);
                    for _ in 0..HELD_TICKS {
                        let before = heard();
                        a_tick_passes(&clock);
                        // The peers go on: what they say waits in the sockets the read left.
                        turn_beside();
                        let after = heard();
                        ticks.fetch_add(
                            usize::from(after[0] > before[0] && after[1] > before[1]),
                            Ordering::SeqCst,
                        );
                        assert!(
                            value == LeaseBesideRead::On || after == before,
                            "CONTROL: {before:?} then {after:?}"
                        );
                    }
                    if value == LeaseBesideRead::On {
                        let engine = session.upgrade().expect("the session that calls back");
                        engine
                            .publish_on_wire_all(
                                "demo/out",
                                &WireKey::literal(),
                                b"out",
                                &PublishOptions::put().with_locality(Locality::Remote),
                            )
                            .expect("a put of a callback is answered as sent");
                    }
                    over.unpark();
                });
            }
            nodes[0].push(KEY, b"1");
            read_until(&engine, &over);
            if value == LeaseBesideRead::Off {
                assert_eq!(ticks.load(Ordering::SeqCst), 0);
                return;
            }
            assert_eq!(
                ticks.load(Ordering::SeqCst),
                HELD_TICKS,
                "every tick was heard on both links"
            );
            sim.turns_to_rest();
            assert!(nodes.iter().all(|node| !node.ended()), "both peers hold it");
            let _ = SessionDrive::read(&*engine, false);
            assert_eq!(engine.faces_up(), 2, "no lease of a peer's ran out");
            assert!(
                nodes[1].seen(|seen| seen.samples.iter().any(|put| put.0 == "demo/out")),
                "the put reached the peer"
            );
            SessionDrive::close(&*engine);
        });
    }
}

/// So in a session no owner of the process's pool serves, as where every one serves another: its callback
/// runs in the read of its own seat, and a KeepAlive reaches each peer in every tick of it. The pool's one
/// owner serves a session the world turns. CONTROL: the session gave no face to an owner, and the other's
/// is one's. Turned red by a lease task made for a session with owners alone, or by one that waits for the
/// seat (`Session::keep_alive_at`).
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "std"
))]
#[test]
fn a_session_no_owner_serves_is_heard_through_its_callback() {
    use super::listen::{host, world_client, world_listener_under};
    use wz_session_core::policy::ConcurrentReads;

    drawn_schedules(|sim| {
        let (served, at) = world_listener_under(
            sim,
            host(8),
            |config| config.lease_ms = 600_000,
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_concurrent_reads(ConcurrentReads::On)
                    .expect("the build's domain holds it");
                policy
            },
        );
        let served = sim.hand_team(served, 1);
        let _client = world_client(sim, &at, 9, 0xd9);
        let owned = |takes: &crate::engine::Takes| takes.faces_owned.load(Ordering::SeqCst);
        sim.turns_until("CONTROL: the pool's owner serves a session", || {
            owned(&served.takes) == 1
        });
        let nodes = two_nodes(sim);
        let config = dialling_both(sim);
        let mut policy = policy_of(&config, LeaseBesideRead::On, KeepAlivePace::Tick);
        policy
            .select_concurrent_reads(ConcurrentReads::On)
            .expect("the build's domain holds it");
        let engine = sim.open_under(config, policy);
        engine.use_pool(served.pool());
        assert_eq!(engine.faces_up(), 2);
        sim.waits_sleep();
        let over = Arc::<Parker>::default();
        let ticks = Arc::<AtomicUsize>::default();
        {
            let clock = sim.clock();
            let (over, ticks) = (over.clone(), ticks.clone());
            subscribe(&engine, move || {
                a_tick_passes(&clock);
                for _ in 0..HELD_TICKS {
                    let before = heard();
                    a_tick_passes(&clock);
                    turn_beside();
                    let after = heard();
                    let both = after[0] > before[0] && after[1] > before[1];
                    ticks.fetch_add(usize::from(both), Ordering::SeqCst);
                }
                over.unpark();
            });
        }
        nodes[0].push(KEY, b"1");
        read_until(&engine, &over);
        assert_eq!(ticks.load(Ordering::SeqCst), HELD_TICKS);
        assert_eq!(owned(&engine.takes), 0, "CONTROL: read by its seat");
        SessionDrive::close(&*engine);
    });
}

/// A peer that died while the session's callback blocked is let go once the callback has returned,
/// within one lease of it. CONTROL: the other peer, which spoke meanwhile, keeps its link, as what
/// it said waits in the socket the read left. Turned red by a lease that starts over at the
/// callback's return, or one judged before what waits in the socket is read (`Session::walk`).
#[test]
fn a_peer_that_died_in_a_callback_is_let_go_and_one_that_spoke_is_not() {
    wz_host_sync::model::simulate(|| {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let nodes = two_nodes(&sim);
            let engine = open(&sim, dialling_both(&sim), LeaseBesideRead::On);
            assert_eq!(engine.faces_up(), 2);
            let returned = Arc::<AtomicUsize>::default();
            {
                let (clock, returned) = (sim.clock(), returned.clone());
                subscribe(&engine, move || {
                    for _ in 0..HELD_TICKS {
                        clock.advance_ms(TICK_MS);
                        turn_beside();
                    }
                    returned.fetch_add(1, Ordering::SeqCst);
                });
            }
            sim.turns_to_rest();
            nodes[0].freeze();
            nodes[1].push(KEY, b"1");
            sim.reads_until(&engine, "the callback to return", || {
                returned.load(Ordering::SeqCst) == 1
            });
            let mut passed_ms = 0;
            while engine.faces_up() == 2 && passed_ms <= LEASE_MS {
                let _ = SessionDrive::read(&*engine, false);
                sim.advance_ms(TICK_MS);
                passed_ms += TICK_MS;
            }
            assert_eq!(
                engine.faces_up(),
                1,
                "seed {seed:#x}: the dead peer's link ended within {passed_ms} ms, the other's not"
            );
            SessionDrive::close(&*engine);
        });
    });
}

/// Two threads that read one session (`concurrent-reads`): while a callback of one blocks past the
/// lease the other reads on, so a peer that died is let go before the callback returns and the one
/// that spoke is kept. CONTROL: a session with one reader has both links still as its callback
/// returns. Each wait of either thread sleeps its bound on the search's clock, so a pass that went
/// round without one would reach the most points a run may (`wz_host_sync::model`). Turned red by a
/// team whose second thread reads nothing, or by a seat held through a callback
/// (`Session::lead_read`).
#[cfg(feature = "read-team")]
#[test]
fn a_team_reads_on_beside_a_callback_past_the_lease() {
    use super::sim::WorldOnThread;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::policy::ConcurrentReads;

    for (reads, up) in [(ConcurrentReads::On, 1), (ConcurrentReads::Off, 2)] {
        drawn_schedules(move |sim| {
            let nodes = two_nodes(sim);
            let config = dialling_both(sim);
            let mut policy = policy_of(&config, LeaseBesideRead::On, KeepAlivePace::Tick);
            policy
                .select_concurrent_reads(reads)
                .expect("the build's domain holds it");
            let engine = sim.open_under(config, policy);
            assert_eq!(engine.faces_up(), 2);
            sim.waits_sleep();
            let over = Arc::<Parker>::default();
            let stood = Arc::<AtomicUsize>::default();
            {
                let (session, clock) = (EngineHold::downgrade(&engine), sim.clock());
                let (over, stood) = (over.clone(), stood.clone());
                subscribe(&engine, move || {
                    for _ in 0..HELD_TICKS {
                        let by = clock.now_us() + TICK_MS * 1_000;
                        others_run_for(TICK_MS);
                        clock.reach_us(by);
                        turn_beside();
                    }
                    let engine = session.upgrade().expect("the session that calls back");
                    stood.store(engine.faces_up(), Ordering::SeqCst);
                    over.unpark();
                });
            }
            sim.turns_to_rest();
            nodes[0].freeze();
            nodes[1].push(KEY, b"1");
            let net = sim.world_net();
            read_beside_until(&engine, &over, move |body| {
                let _world = WorldOnThread::reading(net.clone());
                body.run();
            });
            assert_eq!(
                stood.load(Ordering::SeqCst),
                up,
                "the links up as the callback returned, {reads:?}"
            );
            assert!(!nodes[1].ended(), "the peer that spoke keeps its link");
            SessionDrive::close(&*engine);
        });
    }
}

/// Two peers whose only word is one sample each, both taken in one read, the callback of the first
/// blocking for longer than their lease. The peer read behind that callback is heard when its sample
/// is read: its link stands for a lease from then. CONTROL: the other, heard before the callback and
/// silent since, is let go at the first look after it, and the one read behind it once its own lease
/// passed in silence. Turned red by a face read behind a callback at the clock read before it
/// (`Session::step_on`), which lets go of both at that look.
#[test]
fn a_peer_heard_by_data_alone_behind_a_long_callback_keeps_its_link() {
    wz_host_sync::model::simulate(|| {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let nodes = [
                sim.stand_in_leasing(LEASE_MS, CatchAll::None),
                sim.stand_in_leasing_as(OTHER_AT, 0x5a, LEASE_MS, CatchAll::Held),
            ];
            let engine = open(&sim, dialling_both(&sim), LeaseBesideRead::On);
            assert_eq!(engine.faces_up(), 2);
            let calls = Arc::<AtomicUsize>::default();
            {
                let (clock, calls) = (sim.clock(), calls.clone());
                subscribe(&engine, move || {
                    if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                        clock.advance_ms(HELD_TICKS as u64 * TICK_MS);
                    }
                });
            }
            sim.turns_to_rest();
            for node in &nodes {
                node.push(KEY, b"1");
            }
            sim.turns_to_rest();
            for node in &nodes {
                node.freeze();
            }
            sim.reads_until(&engine, "both samples to be handed", || {
                calls.load(Ordering::SeqCst) == 2
            });
            // The links that stand after each tick, read until the read has nothing left to do in it.
            let stand = [(); 5].map(|()| {
                sim.advance_ms(TICK_MS);
                for _ in 0..READS_A_TICK {
                    let _ = SessionDrive::read(&*engine, false);
                }
                engine.faces_up()
            });
            assert_eq!(
                stand,
                [1, 1, 1, 0, 0],
                "seed {seed:#x}: the lease counts from the read of its data"
            );
            SessionDrive::close(&*engine);
        });
    });
}

/// A link another thread writes on keeps the lease task from no other: while a send holds the send
/// place of one link through a whole tick, the other peer hears the session in it, and a stop of the
/// task returns. CONTROL: the held link is silent meanwhile, and both speak once it is let go of.
/// Turned red by a turn that waits for a link's send place (`Session::keep_alive_at`), as one written
/// from a plan does: the stop then waits for the send, which the model tells as a deadlock. Where the
/// faces share the session's send lock its holder has every link's place.
#[cfg(all(debug_assertions, wz_face_places))]
#[test]
fn a_link_that_is_held_delays_no_other_keep_alive_and_no_stop() {
    drawn_schedules(|sim| {
        let _nodes = two_nodes(sim);
        let engine = open(sim, dialling_both(sim), LeaseBesideRead::On);
        assert_eq!(engine.faces_up(), 2);
        let clock = sim.clock();
        start_unread(&engine).expect("the read task starts");
        a_tick_passes(&clock);
        let spoke = |tick: &dyn Fn()| {
            let before = heard();
            tick();
            let after = heard();
            (0..2).filter(|&at| after[at] > before[at]).count()
        };
        let held = engine.holding_the_send_place_of(0, || {
            let spoke = spoke(&|| a_tick_passes(&clock));
            engine.stop_own_lease();
            spoke
        });
        assert_eq!(
            held,
            Some(1),
            "the link that is not held, and not the other"
        );
        assert_eq!(engine.start_own_lease(), Ok(()));
        assert_eq!(spoke(&|| a_tick_passes(&clock)), 2);
        SessionDrive::close(&*engine);
    });
}

/// A lease task that lets go of the session after everyone else ends by itself: the session is
/// closed inside a callback, which waits for no task, and the program's hold goes before the task has
/// ended. Turned red, as a deadlock, by a close that joins the thread it runs on
/// (`Session::stop_path_tasks`).
#[test]
fn the_lease_task_that_holds_the_session_last_ends() {
    drawn_schedules(|sim| {
        let router = sim.stand_in(CatchAll::None);
        let engine = open(sim, leasing(sim.config()), LeaseBesideRead::On);
        let closed = Arc::<AtomicUsize>::default();
        {
            let (session, closed) = (EngineHold::downgrade(&engine), closed.clone());
            subscribe(&engine, move || {
                let engine = session.upgrade().expect("the session that calls back");
                SessionDrive::close(&*engine);
                closed.fetch_add(1, Ordering::SeqCst);
            });
        }
        start_unread(&engine).expect("the read task starts");
        router.push(KEY, b"1");
        sim.reads_until(&engine, "the callback to close the session", || {
            closed.load(Ordering::SeqCst) == 1
        });
        let session = EngineHold::downgrade(&engine);
        drop(engine);
        others_run_for(2 * TICK_MS);
        assert!(session.upgrade().is_none(), "the task let go of it");
    });
}

/// The lease task starts with the read task and with nothing else, once however often a start is
/// asked; a stop of it alone leaves the read task running and the ticks silent, and its start makes
/// it again beside the read task; the stop of the read task and the close end it. Turned red by a
/// second thread (`Session::start_task`), a stop that leaves the first sending
/// (`Session::halt_own_lease`), or a stop of the read task that does not wait for it.
#[test]
fn the_lease_task_starts_and_ends_with_the_read_task() {
    drawn_schedules(|sim| {
        let _router = sim.stand_in(CatchAll::None);
        let engine = open(sim, leasing(sim.config()), LeaseBesideRead::On);
        let clock = sim.clock();
        let speaks = || {
            a_tick_passes(&clock);
            let before = sim.addressed_to(STAND_IN_AT);
            a_tick_passes(&clock);
            sim.addressed_to(STAND_IN_AT) - before
        };
        assert_eq!(engine.path_task_count(), 1);
        assert_eq!(engine.path_task_name(0), Some(c"lease"));
        assert_eq!(engine.start_own_lease(), Ok(()));
        assert_eq!(engine.own_lease_runs(), Some(false), "no read task runs");
        assert_eq!(speaks(), 0);

        start_unread(&engine).expect("the read task starts");
        assert_eq!(engine.own_lease_runs(), Some(true));
        start_unread(&engine).expect("the read task runs already");
        assert_eq!(engine.start_own_lease(), Ok(()));
        assert_eq!(speaks(), 1, "one task sends one KeepAlive a tick");
        // The word is a hint read with no order of its own: this look, under the task's lock, is
        // ordered behind the task's last turn.
        assert_eq!(engine.own_lease_runs(), Some(true));
        #[cfg(wz_keeps_between)]
        assert!(!engine.keeps_between_callbacks(), "the task sends them");

        engine.stop_own_lease();
        assert_eq!(engine.own_lease_runs(), Some(false));
        #[cfg(wz_keeps_between)]
        assert!(engine.keeps_between_callbacks(), "no task sends them");
        engine.stop_own_lease();
        assert_eq!(speaks(), 0);
        assert_eq!(engine.start_own_lease(), Ok(()));
        assert_eq!(speaks(), 1);

        SessionDrive::stop_read_task(&*engine).expect("no callback calls it");
        assert_eq!(engine.own_lease_runs(), Some(false));
        assert_eq!(speaks(), 0);
        start_unread(&engine).expect("the read task starts again");
        assert_eq!(speaks(), 1);

        SessionDrive::close(&*engine);
        assert_eq!(engine.own_lease_runs(), Some(false));
        assert_eq!(
            engine.start_own_lease(),
            Err(ReadTaskStartRefused::Closed),
            "a closed session"
        );
        engine.stop_own_lease();
    });
}

/// A session whose policy is off has no lease task, whatever the build carries: the count, the start
/// and the stop are those of a build without it. Turned red by a table that makes the task's place
/// unasked (`PathTaskTable::of`).
#[test]
fn a_session_whose_policy_is_off_has_no_lease_task() {
    drawn_schedules(|sim| {
        let _router = sim.stand_in(CatchAll::None);
        let engine = open(sim, leasing(sim.config()), LeaseBesideRead::Off);
        start_unread(&engine).expect("the read task starts");
        assert_eq!(engine.path_task_count(), 0);
        assert_eq!(engine.own_lease_runs(), None);
        assert_eq!(engine.start_own_lease(), Ok(()));
        engine.stop_own_lease();
        assert_eq!(engine.own_lease_runs(), None);
        SessionDrive::close(&*engine);
    });
}

/// A close, and a stop of the lease task alone, made inside a callback return while the lease task
/// runs, in every schedule of its turns beside them: the close waits for no task there, the task
/// ends by itself, and the stop waits for a task that waits for no callback. CONTROL: the callback
/// ran once. Turned red, as a deadlock, by a close inside a callback that joins the task, or by a
/// turn of the task that waits for the callback.
#[test]
fn a_close_and_a_stop_inside_a_callback_return_beside_the_lease_task() {
    for closes in [true, false] {
        drawn_schedules(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = open(sim, leasing(sim.config()), LeaseBesideRead::On);
            sim.waits_block();
            let over = Arc::<Parker>::default();
            let calls = Arc::<AtomicUsize>::default();
            {
                let (session, clock) = (EngineHold::downgrade(&engine), sim.clock());
                let (over, calls) = (over.clone(), calls.clone());
                subscribe(&engine, move || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    let engine = session.upgrade().expect("the session that calls back");
                    clock.advance_ms(TICK_MS);
                    if closes {
                        SessionDrive::close(&*engine);
                    } else {
                        engine.stop_own_lease();
                        assert_eq!(engine.own_lease_runs(), Some(false));
                    }
                    over.unpark();
                });
            }
            router.push(KEY, b"1");
            read_until(&engine, &over);
            assert_eq!(calls.load(Ordering::SeqCst), 1, "CONTROL: called once");
            assert_eq!(SessionDrive::is_closed(&*engine), closes);
            SessionDrive::close(&*engine);
        });
    }
}

/// A start that gets no thread for the read is refused with no lease task left running, and the
/// next start makes both. Turned red by a refused start that leaves its lease task
/// (`Session::halt_own_lease` in `Session::start_reader`, `Session::join_refused_paths` where a
/// team reads).
#[test]
fn a_start_refused_a_thread_leaves_no_lease_task() {
    every_schedule(|sim| {
        let _router = sim.stand_in(CatchAll::None);
        let engine = open(sim, leasing(sim.config()), LeaseBesideRead::On);
        assert_eq!(
            engine.start_reader(false, |_| Err(ReadTaskStartRefused::NoThread)),
            Err(ReadTaskStartRefused::NoThread)
        );
        assert_eq!(engine.own_lease_runs(), Some(false));
        assert!(!SessionDrive::read_task_is_running(&*engine));
        start_unread(&engine).expect("the next start is given its threads");
        assert_eq!(engine.own_lease_runs(), Some(true));
        SessionDrive::close(&*engine);
    });
}

/// The task a thread of the program's runs (`Session::run_path_task`) is the session's one: the
/// start of the read task makes no other, a stop of it alone waits for that run to return, and the
/// close ends a run made again. Turned red by a start that makes a thread beside the program's
/// (`Session::start_task`), or a stop that returns with the run going on.
#[test]
fn the_programs_thread_runs_the_lease_task() {
    drawn_schedules(|sim| {
        let _router = sim.stand_in(CatchAll::None);
        let engine = open(sim, leasing(sim.config()), LeaseBesideRead::On);
        let clock = sim.clock();
        engine.arm_path_task(0).expect("the task is not armed yet");
        let returned = AtomicUsize::new(0);
        scope(|threads| {
            let run = threads.spawn(|| {
                assert_eq!(engine.run_path_task(0), Ok(()));
                returned.fetch_add(1, Ordering::SeqCst);
            });
            start_unread(&engine).expect("the read task starts");
            a_tick_passes(&clock);
            let before = sim.addressed_to(STAND_IN_AT);
            a_tick_passes(&clock);
            assert_eq!(sim.addressed_to(STAND_IN_AT) - before, 1);
            engine.stop_own_lease();
            assert_eq!(engine.own_lease_runs(), Some(false));
            run.join();
        });
        assert_eq!(returned.load(Ordering::SeqCst), 1);
        engine
            .arm_path_task(0)
            .expect("the stop left it to be armed");
        scope(|threads| {
            let run = threads.spawn(|| {
                let _ = engine.run_path_task(0);
            });
            SessionDrive::close(&*engine);
            run.join();
        });
    });
}

/// On a session whose program supplies its time the lease task keeps that time, as a path's does
/// (`super::path_lease`): the peer hears the session in each tick of it while the host's clock
/// stands. Turned red by a task that waits on the host's clock alone (the watch of
/// `Session::run_lease` left out).
#[cfg(feature = "time-base")]
#[test]
fn the_lease_task_keeps_the_programs_time() {
    drawn_schedules(|sim| {
        let _router = sim.stand_in(CatchAll::None);
        let time = sim.program_time();
        let engine = open(
            sim,
            leasing(sim.config()).asking(|asks| crate::OpenAsks {
                clock_moves: Some(time.clone()),
                ..asks
            }),
            LeaseBesideRead::On,
        );
        start_unread(&engine).expect("the read task starts");
        sim.heard_in_program_time(&time, TICK_MS);
        SessionDrive::close(&*engine);
    });
}

/// Under the policies a release library states together (a lease task beside the read, several
/// reads at once, a keep-alive after a link's last send), a peer whose stream took part of a frame
/// keeps its link through a callback longer than its lease, far past `wait_before_close`, and has
/// the frame whole once it reads again. Silent with another frame begun, it loses its link when its
/// lease ran out and not at that wait. CONTROLS: each frame went in part, and the peer had not heard
/// the first as the callback began. Turned red by a link that ends for the time its stream took
/// nothing, or by a rest let go (`StreamFlow::write_owed`).
#[cfg(all(
    wz_runtime_link_owes,
    feature = "keep-alive-after-send",
    feature = "concurrent-reads"
))]
#[test]
fn a_frame_begun_ends_no_link_in_a_long_callback_and_the_lease_alone_ends_one() {
    use wz_runtime_coop::ClockSource;
    use wz_session_core::policy::ConcurrentReads;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::TxQueueConf;

    /// Far under the peer's lease, as a node that gives a blocking put up early states it.
    const WAIT_MS: u64 = TICK_MS / 2;
    /// The lease the session says, past the whole callback, so its peer holds it.
    const OWN_LEASE_MS: u64 = 3 * LEASE_MS;
    drawn_schedules(|sim| {
        let peer =
            sim.tcp_stand_in_leasing(STAND_IN_AT, super::ROUTER_ZID, LEASE_MS, CatchAll::Held);
        let config = sim
            .config()
            .with(|config| CoopConfig {
                lease_ms: OWN_LEASE_MS,
                tx_queue: TxQueueConf {
                    wait_before_close_us: WAIT_MS * 1_000,
                    ..config.tx_queue
                },
                ..config
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let mut policy = policy_of(&config, LeaseBesideRead::On, KeepAlivePace::AfterLastSend);
        policy
            .select_concurrent_reads(ConcurrentReads::On)
            .expect("the build's domain holds it");
        let engine = sim.open_ip_under(config, policy);
        sim.turns_to_rest();
        assert_eq!(engine.faces_up(), 1);
        let put = |payload: &[u8]| {
            engine.publish_on_wire_all(
                "demo/out",
                &WireKey::literal(),
                payload,
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            )
        };
        let heard = || {
            peer.seen(|seen| {
                let puts = seen.samples.iter().filter(|put| put.0 == "demo/out");
                puts.map(|put| put.1.clone()).collect::<Vec<_>>()
            })
        };
        // Asleep on the search's clock: a wait that only gave way would pass the peer's lease on the
        // session's while the thread that stops the read is still to be run.
        sim.waits_sleep();
        let over = Arc::<Parker>::default();
        {
            let (clock, over) = (sim.clock(), over.clone());
            subscribe(&engine, move || {
                for tick in 1..=HELD_TICKS {
                    if tick == HELD_TICKS {
                        super::sim::room_again(STAND_IN_AT);
                    }
                    a_tick_passes(&clock);
                    super::sim::speak_beside(STAND_IN_AT);
                    turn_beside();
                }
                over.unpark();
            });
        }
        sim.turns_to_rest();
        sim.cut_the_next_write(STAND_IN_AT, 5);
        put(b"first").expect("a frame begun is answered as sent");
        assert_eq!(sim.cut_writes().len(), 1, "CONTROL: a part went first");
        assert!(heard().is_empty(), "CONTROL: the peer has a part");
        peer.push(KEY, b"1");
        read_until(&engine, &over);
        sim.turns_to_rest();
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(engine.faces_up(), 1, "the link stands past the callback");
        sim.turns_to_rest();
        assert_eq!(heard(), [b"first".to_vec()], "the frame is whole");

        // Heard now, and silent from here on. A read of a link that owes its stream waits for its
        // room too, so what passed is read off the clock.
        let clock = sim.clock();
        let heard_us = clock.now_us();
        super::sim::speak_beside(STAND_IN_AT);
        let _ = SessionDrive::read(&*engine, false);
        sim.cut_the_next_write(STAND_IN_AT, 5);
        put(b"second").expect("a frame begun is answered as sent");
        assert_eq!(sim.cut_writes().len(), 2, "CONTROL: a part went first");
        peer.freeze();
        let mut passed_us = 0;
        while engine.faces_up() == 1 && passed_us <= 2 * LEASE_MS * 1_000 {
            sim.advance_ms(TICK_MS);
            for _ in 0..READS_A_TICK {
                let _ = SessionDrive::read(&*engine, false);
            }
            passed_us = clock.now_us() - heard_us;
        }
        assert!(
            (LEASE_MS * 1_000..=(LEASE_MS + 2 * TICK_MS) * 1_000).contains(&passed_us),
            "let go {passed_us} us after its last word"
        );
        SessionDrive::close(&*engine);
    });
}
