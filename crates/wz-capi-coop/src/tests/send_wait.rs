// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A program's wait until what it had its session send was written to the links' sockets
//! (`Session::send_wait`): it ends as the last link took its last byte, at the time it was given while
//! one did not, and at once where nothing is held, where the session closed and inside a callback of the
//! session's, whose thread writes what is waited for. The tests run in the simulated world
//! (`tests::sim`) under each seed of its list, so what a wait took is read off the world's clock.

use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, SessionDrive, SubscriberSink, WireKey};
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
/// Whether a link keeps what its stream did not take of a put, which is then waited for. Where none
/// does, a put is written whole in its own call.
const KEEPS_REST: bool = cfg!(wz_runtime_link_owes);

/// A session of the world that dialled the stand-in over TCP, at rest after its open, and the
/// stand-in. A lane of its links holds one batch, so each put is written behind the one before.
fn opened(sim: &Sim) -> (StandIn, EngineHold<IpEngine>) {
    opened_as(sim, WhatAmI::Peer)
}

/// [`opened`], the session a `whatami`.
fn opened_as(sim: &Sim, whatami: WhatAmI) -> (StandIn, EngineHold<IpEngine>) {
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let engine = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                whatami,
                tx_queue: TxQueueConf {
                    sizes: [1; wz_session_core::qos::Priority::NUM],
                    ..config.tx_queue
                },
                ..config
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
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
    engine.send_wait(given_ms, &|| {
        let _ = SessionDrive::step_once(engine, 0);
    })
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
                        at.lock().unwrap().push((left, clock.now_us() - from_us));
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
            *found.lock().unwrap(),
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
            let (router, engine) = opened_as(&sim, WhatAmI::Client);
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
                            at.lock().unwrap().push((written, clock.now_us() - from_us));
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
            assert_eq!(*found.lock().unwrap(), [(true, 0)], "{case}");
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
