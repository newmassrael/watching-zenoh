// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A program's wait until what it had its session send was written to the links' sockets
//! (`Session::send_wait`): it ends as the last link took its last byte, at the time it was given while
//! one did not, and at once where nothing is held, where the session closed and inside a callback of the
//! session's, whose thread writes what is waited for. The tests run in the simulated world
//! (`tests::sim`) under each seed of its list, so what a wait took is read off the world's clock.

use std::sync::Arc;

#[cfg(wz_behind_waiters)]
use wz_capi_port::StepRefused;
use wz_capi_port::{ListenerAsk, SessionDrive, SubscriberSink, WireKey};
use wz_host_sync::Mutex;
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{CatchAll, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

const KEY: &str = "demo/sent";
/// The time each wait is given, well past [`READS_AGAIN_US`] and within the peer's lease.
const GIVEN_MS: u32 = 500;
const GIVEN_US: u64 = GIVEN_MS as u64 * 1_000;
/// How long after a wait begins the peer reads again.
const READS_AGAIN_US: u64 = 20_000;
/// The most waits a wait asks for while nothing comes of what it waits for: a few for the room that came,
/// and one in each bound of a read's wait of the time given.
const MOST_WAITS: usize = 10;
/// Whether a link keeps what its stream did not take of a put, which is then waited for. Where none
/// does, a put is written whole in its own call.
const KEEPS_REST: bool = cfg!(wz_runtime_link_owes);

/// A session of the world that dialled the stand-in over TCP, at rest after its open, and the
/// stand-in. A lane of its links holds one batch, so each put is written behind the one before.
fn opened(sim: &Sim) -> (StandIn, EngineHold<IpEngine>) {
    opened_as(sim, WhatAmI::Peer, false)
}

/// Whether the reads of a scene's session lead and follow each other, each way a build has: what a step
/// writes is written in the reader's seat where they do not, and after the step stood up where they do.
const LEADS: &[bool] = if cfg!(wz_leaders) {
    &[false, true]
} else {
    &[false]
};

/// [`opened`], the session a `whatami` whose reads lead and follow each other where `leads`.
fn opened_as(sim: &Sim, whatami: WhatAmI, leads: bool) -> (StandIn, EngineHold<IpEngine>) {
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let config = sim
        .config()
        .with(|config| CoopConfig {
            whatami,
            tx_queue: TxQueueConf {
                sizes: [1; wz_session_core::qos::Priority::NUM],
                ..config.tx_queue
            },
            ..config
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")]);
    #[cfg(wz_leaders)]
    let engine = {
        use wz_session_core::policy::ConcurrentReads;
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_concurrent_reads(match leads {
                true => ConcurrentReads::On,
                false => ConcurrentReads::Off,
            })
            .expect("a build carrying concurrent-reads admits each way");
        sim.open_ip_under(config, policy)
    };
    #[cfg(not(wz_leaders))]
    let engine = {
        let _ = leads;
        sim.open_ip(config)
    };
    sim.rest(&engine);
    // A wait that finds nothing passes the time it was made for, as a host's does.
    sim.spend_idle_waits();
    (router, engine)
}

/// A put of [`KEY`] to the session's peers that may not be dropped.
fn put(engine: &IpEngine) {
    let opts = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block);
    engine
        .publish_on_wire_all(KEY, &WireKey::literal(), b"sent", &opts)
        .expect("the put is accepted");
}

/// The wait of `engine`, stepped by it as a program steps its session.
fn waited(engine: &IpEngine, given_ms: u32) -> Option<usize> {
    engine.send_wait(given_ms, &|step| engine.step_to_send(step))
}

/// The puts of [`KEY`] the stand-in read.
fn heard(router: &StandIn) -> usize {
    router.seen(|s| s.samples.iter().filter(|(key, _)| key == KEY).count())
}

/// A wait for a link that took all it was handed ends at once and leaves nobody. Turned red by a
/// wait that steps a session, or sleeps, before it looks.
#[test]
fn a_wait_with_nothing_held_ends_at_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim);
        put(&engine);
        let from_us = sim.clock().now_us();
        assert_eq!(waited(&engine, GIVEN_MS), Some(0), "seed {seed:#x}");
        assert_eq!(sim.clock().now_us(), from_us, "seed {seed:#x}");
        assert_eq!(engine.receivers_known(), Some(1), "seed {seed:#x}");
        SessionDrive::close(&*engine);
    });
}

/// A wait for a link whose stream has no room ends once the peer reads again, with the put written,
/// and not before. The CONTROLs are the look that finds the put held and the peer, which heard none.
/// Turned red by a wait that reads what the session keeps and not what the link's stack left, which
/// ends before the peer reads.
#[test]
fn a_wait_ends_as_the_link_took_what_it_was_handed() {
    if !KEEPS_REST {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        sim.withhold_room(STAND_IN_AT);
        put(&engine);
        let from_us = sim.clock().now_us();
        assert_eq!(
            waited(&engine, 0),
            Some(1),
            "CONTROL seed {seed:#x}: the link holds the put"
        );
        assert_eq!(
            sim.clock().now_us(),
            from_us,
            "seed {seed:#x}: a look waits for nothing"
        );
        assert_eq!(heard(&router), 0, "CONTROL seed {seed:#x}");
        sim.room_again_at(STAND_IN_AT, from_us + READS_AGAIN_US);
        assert_eq!(waited(&engine, GIVEN_MS), Some(0), "seed {seed:#x}");
        let took_us = sim.clock().now_us() - from_us;
        assert!(
            (READS_AGAIN_US..GIVEN_US).contains(&took_us),
            "seed {seed:#x}: ended after {took_us} us"
        );
        assert!(!engine.owes_write(), "seed {seed:#x}: the stream took it");
        assert_eq!(engine.messages_lost(), Some(0), "seed {seed:#x}");
        sim.turns_to_rest();
        assert_eq!(heard(&router), 1, "seed {seed:#x}");
        SessionDrive::close(&*engine);
    });
}

/// A wait for a link whose stream has no room sleeps until something comes, and asks the session's links
/// and the world no more often for a peer that reads again after twice as long. The CONTROL is the put,
/// heard. Turned red by a wait that looks at the link again each millisecond.
#[test]
fn a_wait_makes_no_look_between_its_beginning_and_the_room() {
    if !KEEPS_REST {
        return;
    }
    each_seed(|seed| {
        for reads_again_us in [READS_AGAIN_US, 2 * READS_AGAIN_US] {
            let case = format!("seed {seed:#x}, read again after {reads_again_us} us");
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            sim.withhold_room(STAND_IN_AT);
            put(&engine);
            sim.room_again_at(STAND_IN_AT, sim.clock().now_us() + reads_again_us);
            let _ = sim.take_waits();
            assert_eq!(waited(&engine, GIVEN_MS), Some(0), "{case}");
            let asked = sim.take_waits();
            assert!(
                asked.len() <= MOST_WAITS,
                "{case}: waits asked for {asked:?} us"
            );
            sim.turns_to_rest();
            assert_eq!(heard(&router), 1, "CONTROL {case}");
            SessionDrive::close(&*engine);
        }
    });
}

/// A wait beside another thread that reads the session ends as that thread's pass wrote what it waits for,
/// and no later than one that steps the session itself: nothing else tells it. The CONTROL is the put,
/// heard. Turned red by a reader's pass that rings no wait as it ends (`LinkRooms::pass_ended`).
#[cfg(wz_behind_waiters)]
#[test]
fn a_wait_beside_a_reader_ends_with_the_pass_that_wrote_what_it_waits_for() {
    each_seed(|seed| {
        let itself = took_us(seed, |engine| waited(engine, GIVEN_MS));
        let beside = took_us(seed, |engine| {
            engine.send_wait(GIVEN_MS, &|_| {
                // The pass the other thread makes while this one sleeps.
                engine.read_as_its_own(GIVEN_MS)?;
                Err(StepRefused::ReadTaskRuns)
            })
        });
        assert!(
            beside <= itself,
            "seed {seed:#x}: {beside} past {itself} us"
        );
    });
}

/// A step of the program's that reads once rings a wait beside it once, as its reader stands up. Turned
/// red by a pass that rings beside the stand-up (`Session::pump`), which each step then pays, and by a
/// stand-up that rings none (`seat::Seated`).
#[cfg(wz_behind_waiters)]
#[test]
fn a_step_rings_the_waits_beside_it_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        router.push(KEY, b"read");
        sim.turns_to_rest();
        let rings = engine.rings_beside(|| {
            SessionDrive::step_once(&*engine, 0).expect("nobody else steps it");
        });
        assert_eq!(rings, 1, "seed {seed:#x}");
        SessionDrive::close(&*engine);
    });
}

/// A wait sleeps in no step of its own once another thread's pass wrote what it waits for between the
/// look and the step: the link has room from the first, so none of the world's time passes. The CONTROL is
/// the put, heard. Turned red by a step that waits by what was read before it sat in the reader's seat.
#[test]
fn a_wait_sleeps_in_no_step_once_another_pass_wrote_what_it_waits_for() {
    if !KEEPS_REST {
        return;
    }
    each_seed(|seed| {
        for &leads in LEADS {
            let case = format!("seed {seed:#x}, leading reads {leads}");
            let sim = Sim::new(seed);
            let (router, engine) = opened_as(&sim, WhatAmI::Peer, leads);
            sim.withhold_room(STAND_IN_AT);
            put(&engine);
            sim.give_room(STAND_IN_AT);
            let began_us = sim.clock().now_us();
            let waited = engine.send_wait(GIVEN_MS, &|step| {
                SessionDrive::step_once(&*engine, 0).expect("the pass of another thread");
                // With something left to turn in the world, a wait of it ends at once whatever it is for.
                sim.turns_to_rest();
                engine.step_to_send(step)
            });
            assert_eq!(waited, Some(0), "{case}");
            let took_us = sim.clock().now_us() - began_us;
            sim.turns_to_rest();
            assert_eq!(heard(&router), 1, "CONTROL {case}");
            assert_eq!(took_us, 0, "{case}: asleep with nothing left to write");
            SessionDrive::close(&*engine);
        }
    });
}

/// A wait whose steps a read task refused steps the session itself once the task's run is over, with no
/// pass to tell it. The CONTROL is the put, heard. Turned red by a run that ends and rings no wait
/// (`Session::run_ended`).
#[cfg(wz_behind_waiters)]
#[test]
fn a_wait_steps_the_session_as_the_run_of_its_read_task_ends() {
    each_seed(|seed| {
        let itself = took_us(seed, |engine| waited(engine, GIVEN_MS));
        let beside = took_us(seed, |engine| {
            engine.arm_program_reader().expect("no task runs");
            engine.send_wait(GIVEN_MS, &|step| {
                let stepped = engine.step_to_send(step);
                if stepped == Err(StepRefused::ReadTaskRuns) {
                    engine.cancel_program_reader().expect("it was armed");
                }
                stepped
            })
        });
        assert!(
            beside <= itself,
            "seed {seed:#x}: {beside} past {itself} us"
        );
    });
}

/// How long `waits` took, of the world's clock, to find a put written whose peer reads again after
/// [`READS_AGAIN_US`]: nothing in a build whose links keep none of it.
#[cfg(wz_behind_waiters)]
fn took_us(seed: u64, waits: impl Fn(&IpEngine) -> Option<usize>) -> u64 {
    let sim = Sim::new(seed);
    let (router, engine) = opened(&sim);
    if KEEPS_REST {
        sim.withhold_room(STAND_IN_AT);
    }
    put(&engine);
    let began_us = sim.clock().now_us();
    sim.room_again_at(STAND_IN_AT, began_us + READS_AGAIN_US);
    assert_eq!(waits(&engine), Some(0), "seed {seed:#x}");
    let took_us = sim.clock().now_us() - began_us;
    sim.turns_to_rest();
    assert_eq!(heard(&router), 1, "CONTROL seed {seed:#x}");
    SessionDrive::close(&*engine);
    took_us
}

/// A wait for a link whose stream never has room ends at the time it was given and says one link
/// holds some of it still. Turned red by a wait that ends early, or that counts none.
#[test]
fn a_wait_ends_at_its_time_while_the_link_holds_the_put() {
    if !KEEPS_REST {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        sim.withhold_room(STAND_IN_AT);
        put(&engine);
        let from_us = sim.clock().now_us();
        assert_eq!(waited(&engine, GIVEN_MS), Some(1), "seed {seed:#x}");
        let took_us = sim.clock().now_us() - from_us;
        // A wait of the world that has something to turn ends with the clock standing, and is counted
        // as the time it was made for.
        assert!(
            (GIVEN_US - READS_AGAIN_US..GIVEN_US + READS_AGAIN_US).contains(&took_us),
            "seed {seed:#x}: ended after {took_us} us"
        );
        assert_eq!(heard(&router), 0, "seed {seed:#x}");
        SessionDrive::close(&*engine);
    });
}

/// A link that ends with a put it did not write is waited for no longer, and the put is counted lost
/// by the time the wait answers. The CONTROL is the put, held. Turned red by a wait that passes an
/// ended link before the session let go of it, which reads the count without the put.
#[cfg(feature = "listen")]
#[test]
fn a_put_its_link_lost_is_counted_as_the_wait_ends() {
    if !KEEPS_REST {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim);
        sim.withhold_room(STAND_IN_AT);
        put(&engine);
        assert_eq!(waited(&engine, 0), Some(1), "CONTROL seed {seed:#x}");
        let lost = engine.messages_lost().expect("no call is under way");
        sim.end_stream_at(STAND_IN_AT);
        assert_eq!(waited(&engine, GIVEN_MS), Some(0), "seed {seed:#x}");
        assert_eq!(engine.messages_lost(), Some(lost + 1), "seed {seed:#x}");
        assert_eq!(engine.receivers_known(), Some(0), "seed {seed:#x}");
        SessionDrive::close(&*engine);
    });
}

/// A wait of a closed session answers that it is closed, and the count of what it lost is read still.
/// Turned red by a count read off an open session alone.
#[test]
fn a_closed_session_is_waited_for_no_more() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim);
        SessionDrive::close(&*engine);
        assert_eq!(waited(&engine, GIVEN_MS), None, "seed {seed:#x}");
        assert_eq!(engine.receivers_known(), None, "seed {seed:#x}");
        assert_eq!(engine.messages_lost(), Some(0), "seed {seed:#x}");
    });
}

/// A wait inside a callback of the session's looks once: the thread it would hold is the one that
/// writes what the link holds. The CONTROL is the call, which found the put held. Turned red by a
/// callback that waits, which spends the whole time it was given.
#[test]
fn a_wait_inside_a_callback_looks_once() {
    if !KEEPS_REST {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let found = Arc::new(Mutex::new(Vec::new()));
        let (session, clock, at) = (
            EngineHold::downgrade(&engine),
            sim.clock(),
            Arc::clone(&found),
        );
        engine
            .declare_entity_on_wire(
                "demo/call",
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let engine = session.upgrade().expect("the session calling back");
                        let from_us = clock.now_us();
                        let left = waited(&engine, GIVEN_MS);
                        at.lock().push((left, clock.now_us() - from_us));
                    }),
                ),
            )
            .expect("an open session declares a subscriber");
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        put(&engine);
        router.push("demo/call", b"call");
        sim.turn();
        SessionDrive::step_once(&*engine, 0).expect("the session is stepped");
        assert_eq!(
            *found.lock(),
            [(Some(1), 0)],
            "seed {seed:#x}: one look, which waited for nothing"
        );
        SessionDrive::close(&*engine);
    });
}

/// A flush and a stop inside a callback of the session's wait for no stream that is full either: what
/// the link keeps of the window is late, so the call answers at once and as sent, and the peer hears the
/// put once it reads again. The CONTROL is the put, kept by the link as the callback returns. Turned red
/// by a step that waits there for its link's write, or that answers what its link kept as not written.
#[test]
fn a_window_a_callback_hands_a_full_stream_is_late_and_not_lost() {
    use wz_capi_port::BatchStep;
    if !KEEPS_REST {
        return;
    }
    for step in [BatchStep::Flush, BatchStep::Stop] {
        each_seed(|seed| {
            let case = format!("{step:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let (router, engine) = opened_as(&sim, WhatAmI::Client, false);
            let found = Arc::new(Mutex::new(Vec::new()));
            let (session, clock, at) = (
                EngineHold::downgrade(&engine),
                sim.clock(),
                Arc::clone(&found),
            );
            engine
                .declare_entity_on_wire(
                    "demo/call",
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            let engine = session.upgrade().expect("the session calling back");
                            let from_us = clock.now_us();
                            let written = engine.batch_step(step).written;
                            at.lock().push((written, clock.now_us() - from_us));
                        }),
                    ),
                )
                .expect("an open session declares a subscriber");
            sim.rest(&engine);
            assert_eq!(engine.batch_all(BatchStep::Start), 1, "{case}");
            put(&engine);
            sim.withhold_room(STAND_IN_AT);
            router.push("demo/call", b"call");
            sim.turn();
            SessionDrive::step_once(&*engine, 0).expect("the session is stepped");
            assert_eq!(*found.lock(), [(true, 0)], "{case}");
            assert_eq!(heard(&router), 0, "CONTROL: {case}");
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            assert_eq!(heard(&router), 1, "{case}");
            SessionDrive::close(&*engine);
        });
    }
}

/// A wait writes what the program's open batch holds and leaves the batch open: the put made before it
/// is heard, and the one after it waits for the batch's next write. The CONTROL is the batch, which
/// held the first put. Turned red by a wait that leaves the batch as it is, or that closes it.
#[test]
fn a_wait_writes_the_open_batch_and_leaves_it_open() {
    use wz_capi_port::BatchStep;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        assert_eq!(engine.batch_all(BatchStep::Start), 1, "seed {seed:#x}");
        put(&engine);
        sim.turns_to_rest();
        assert_eq!(heard(&router), 0, "CONTROL seed {seed:#x}: batched");
        assert_eq!(waited(&engine, GIVEN_MS), Some(0), "seed {seed:#x}");
        sim.turns_to_rest();
        assert_eq!(heard(&router), 1, "seed {seed:#x}: written");
        put(&engine);
        sim.turns_to_rest();
        assert_eq!(heard(&router), 1, "seed {seed:#x}: the batch is open");
        assert_eq!(engine.batch_all(BatchStep::Stop), 1, "seed {seed:#x}");
        sim.turns_to_rest();
        assert_eq!(heard(&router), 2, "seed {seed:#x}");
        SessionDrive::close(&*engine);
    });
}

/// The waits beside a read task of the program's that another thread stops.
#[cfg(all(
    wz_behind_waiters,
    wz_runtime_link_owes,
    feature = "lease-beside-read",
    feature = "model"
))]
mod searches {
    use super::*;
    use crate::tests::sim::every_schedule;
    use wz_host_sync::model::{now_ns, scope};

    /// Past every wait of the scene but the one told of nothing.
    const MINUTE_NS: u64 = 60_000_000_000;

    /// A wait beside the session's read task, which keeps the reader's seat from one read to the next where
    /// the session has one reader, ends as the pass that found the link's room again wrote what it waits
    /// for: the wait is given the longest there is, and the task is stopped by what comes after it. Turned
    /// red by a read of a task that rings no wait as it ends (`Session::read_on_task`).
    #[test]
    fn a_wait_ends_with_the_pass_of_a_read_task_that_reads_on() {
        for &leads in LEADS {
            every_schedule(move |sim| {
                let (_router, engine) = opened_as(sim, WhatAmI::Peer, leads);
                sim.withhold_room(STAND_IN_AT);
                put(&engine);
                sim.waits_sleep();
                engine.arm_program_reader().expect("no task runs");
                sim.room_again_at(STAND_IN_AT, sim.clock().now_us() + READS_AGAIN_US);
                let began = now_ns();
                scope(|threads| {
                    threads.spawn(|| {
                        assert_eq!(waited(&engine, u32::MAX), Some(0));
                        SessionDrive::stop_read_task(&*engine).expect("no callback calls it");
                    });
                    engine.run_program_reader().expect("the task was armed");
                });
                assert!(now_ns() - began < MINUTE_NS, "asleep past the task's write");
                SessionDrive::close(&*engine);
            });
        }
    }

    /// A wait whose step another thread's step refused steps the session itself once that one is over,
    /// wherever the two meet. Turned red by a reader that stands up and rings no wait
    /// (`seat::Seated`).
    #[test]
    fn a_wait_steps_the_session_as_another_threads_step_ends() {
        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            sim.withhold_room(STAND_IN_AT);
            put(&engine);
            sim.waits_sleep();
            let began = now_ns();
            scope(|threads| {
                threads.spawn(|| {
                    // A step that waits sleeps on no thread but the world's, so this one does not.
                    let waited = engine.send_wait(u32::MAX, &|_| {
                        SessionDrive::step_once(&*engine, 0)?;
                        // The wait ends with the session.
                        SessionDrive::close(&*engine);
                        Ok(())
                    });
                    assert_eq!(waited, Some(0));
                });
                let _ = SessionDrive::step_once(&*engine, 5);
            });
            assert!(now_ns() - began < MINUTE_NS, "asleep past the other step");
        });
    }

    /// A wait ends as a step that wrote what it waits for gives its face back, though another reader sits in
    /// the reader's seat by then and stays there: the seat is let go of once the wait is over. The step is
    /// held inside a callback of its own until the wait looked, so nothing was written by then; the link's
    /// room comes after, and a put of the callback's writes what was held ahead of itself. Turned red by a face given back to a reader in the seat with no wait rung
    /// (`Session::lead_read`).
    #[cfg(wz_leaders)]
    #[test]
    fn a_wait_ends_as_a_step_gives_its_face_back_to_one_in_the_seat() {
        use wz_host_sync::Parker;
        every_schedule(|sim| {
            let (router, engine) = opened_as(sim, WhatAmI::Peer, true);
            let (in_call, let_on) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
            let (entered, goes_on) = (Arc::clone(&in_call), Arc::clone(&let_on));
            let session = EngineHold::downgrade(&engine);
            engine
                .declare_entity_on_wire(
                    "demo/call",
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            entered.unpark();
                            goes_on.park();
                            put(&session.upgrade().expect("the session calling back"));
                        }),
                    ),
                )
                .expect("an open session declares a subscriber");
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            put(&engine);
            router.push("demo/call", b"call");
            sim.turn();
            let (looks, looked, over) = (Parker::new(), Parker::new(), Parker::new());
            scope(|threads| {
                threads.spawn(|| {
                    SessionDrive::step_once(&*engine, 0).expect("nobody else steps it");
                });
                threads.spawn(|| {
                    looks.park();
                    let waited = engine.send_wait(u32::MAX, &|_| {
                        looked.unpark();
                        Err(StepRefused::ReadUnderWay)
                    });
                    assert_eq!(waited, Some(0), "asleep past the step's write");
                    over.unpark();
                });
                in_call.park();
                engine.sit_as_reader(|| {
                    looks.unpark();
                    looked.park();
                    sim.give_room(STAND_IN_AT);
                    let_on.unpark();
                    over.park();
                });
            });
            SessionDrive::close(&*engine);
        });
    }

    /// A wait whose steps the session's read task refuses steps the session itself once another thread
    /// stopped the task, wherever the stop found the task: the wait is given the longest there is, and
    /// sleeps none of it. Turned red by a stop that ends the run of a task between two reads and rings
    /// no wait (`Session::stop_told`).
    #[test]
    fn a_wait_steps_the_session_as_another_thread_stops_its_read_task() {
        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            sim.withhold_room(STAND_IN_AT);
            put(&engine);
            sim.waits_sleep();
            engine.arm_program_reader().expect("no task runs");
            let began = now_ns();
            scope(|threads| {
                threads.spawn(|| {
                    let waited = engine.send_wait(u32::MAX, &|_| {
                        if SessionDrive::read_task_is_running(&*engine) {
                            return Err(StepRefused::ReadTaskRuns);
                        }
                        // The wait ends with the session.
                        SessionDrive::close(&*engine);
                        Ok(())
                    });
                    assert_eq!(waited, Some(0));
                });
                threads.spawn(|| {
                    let _ = SessionDrive::stop_read_task(&*engine);
                });
                let _ = engine.run_program_reader();
            });
            assert!(now_ns() - began < MINUTE_NS, "asleep past the task's stop");
        });
    }
}
