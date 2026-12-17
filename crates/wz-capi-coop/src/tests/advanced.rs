// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The advanced subscriber's host on the cooperative engine, against a router stand-in that plays
//! the advanced publisher: it pushes sequenced samples, announces its heartbeat and its liveliness
//! token, and answers the subscriber's gets out of a real cache ring, as the publisher's own cache
//! queryable does. Each path of the host that the scripted-engine tests prove rule by rule is run
//! here on the engine it is for: the gap recovery, the heartbeat, the periodic re-ask and the
//! detection of a publisher that appears late. The engine reads nothing between two steps, so
//! what each test waits for is the host's own jobs run from the call that steps the session. Each
//! test runs in the simulated world (`tests::sim`) under each seed of its list, the router its
//! stand-in and the clock its own.
//!
//! The subscriber's machine is held as a column of its row, which only a build of the advanced
//! plane (`advanced`) keeps; a build without it refuses the subscriber by name.

#[cfg(feature = "advanced")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "advanced")]
use std::time::Duration;

#[cfg(not(feature = "advanced"))]
use wz_ext_pubsub::advanced_subscriber::HostError;
use wz_ext_pubsub::advanced_subscriber::{AdvancedSubscriberOptions, EngineSubscriber};
#[cfg(feature = "advanced")]
use wz_ext_pubsub::advanced_subscriber::{HistoryConfig, RecoveryConfig};
#[cfg(all(feature = "advanced", feature = "push"))]
use wz_session_core::serde_codec::z_serialize;

use super::sim::{each_seed, Sim};
#[cfg(feature = "advanced")]
use super::sim::{IpEngine, StandIn};
use super::{CatchAll, Command};
#[cfg(feature = "advanced")]
use crate::EngineHold;

/// The payloads the subscriber's callback was handed, in order.
#[cfg(feature = "advanced")]
type Delivered = Arc<Mutex<Vec<u8>>>;

/// A subscriber on `demo/data` of the engine, with `options`, and what it is handed.
#[cfg(feature = "advanced")]
fn subscribe(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    router: &StandIn,
    options: AdvancedSubscriberOptions,
) -> (EngineSubscriber<EngineHold<IpEngine>>, Delivered) {
    let delivered: Delivered = Arc::new(Mutex::new(Vec::new()));
    let into = delivered.clone();
    let declares_before = router.seen(|s| s.declares);
    let subscriber = EngineSubscriber::declare(engine, "demo/data", options, move |sample| {
        into.lock()
            .unwrap()
            .push(sample.with_view(|view| view.payload.to_vec()[0]));
    })
    .expect("the subscriber declares on the cooperative engine");
    sim.reads_until(engine, "the router to see the subscription", || {
        router.seen(|s| s.declares) > declares_before
    });
    (subscriber, delivered)
}

/// Step the engine, the clock moving on by ten milliseconds a step, until `expected` payloads were
/// delivered, and say what the router was asked when they are not the ones expected.
#[cfg(feature = "advanced")]
fn wait_for(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    router: &StandIn,
    delivered: &Delivered,
    expected: &[u8],
) {
    sim.steps_with_time(engine, 10, "the payloads expected", || {
        delivered.lock().unwrap().len() >= expected.len()
    });
    assert_eq!(
        *delivered.lock().unwrap(),
        expected,
        "the router was asked {:?}",
        router.seen(|s| s.selectors.clone())
    );
}

/// A get answered with several replies hands its leg every one of them, the first among them,
/// before it ends. The cache of the advanced publisher answers a range this way, so a recovery
/// that loses the first of its replies is a recovery that is short by one.
#[test]
fn a_get_answered_with_several_replies_hands_the_leg_all_of_them() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_session_core::query_mode::{ConsolidationMode, QueryTarget};
        use wz_session_core::query_options::QueryOptions;
        use wz_session_core::selector_params::ANYKE_PARAM;

        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        router.send(Command::HoldCache(&[1, 2, 3]));
        sim.reads_until(&engine, "the router to hold the cache", || {
            router.seen(|s| s.settled)
        });
        // The options of a recovery get: the replies answer on the samples' own key, which the
        // selector's `_anyke` admits, each once and with its timestamp.
        let mut options = QueryOptions::get()
            .with_expose_timestamp(true)
            .with_parameters(ANYKE_PARAM.as_bytes().to_vec())
            .with_target(QueryTarget::All)
            .with_consolidation(ConsolidationMode::None);
        // The publisher's cache is a peer's: the session's own queryables are not asked.
        options.allowed_destination = wz_session_core::locality::Locality::Remote;
        assert_eq!(
            options.resolved_consolidation(),
            ConsolidationMode::None,
            "the options ask for every reply"
        );
        let (issued, leg) = super::get::ask(&engine, "demo/data/@adv/**", &options, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the leg to end", || leg.lock().unwrap().ended);
        let payloads: Vec<Vec<u8>> = leg
            .lock()
            .unwrap()
            .replies
            .iter()
            .map(|(_, _, payload)| payload.clone())
            .collect();
        assert_eq!(payloads, vec![vec![1], vec![2], vec![3]]);
    });
}

/// A forward gap is buffered, the publisher's cache is asked for the range, and what it answers
/// is delivered in its place and in order, with the sample that arrived past the hole after it.
/// The selector the cache was asked names the hole.
#[cfg(feature = "advanced")]
#[test]
fn a_gap_is_filled_from_the_publishers_cache() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_subscriber, delivered) = subscribe(
            &sim,
            &engine,
            &router,
            AdvancedSubscriberOptions::default().with_recovery(RecoveryConfig::new()),
        );
        router.send(Command::HoldCache(&[1]));

        router.send(Command::PushSequenced("demo/data", &[0], 0));
        wait_for(&sim, &engine, &router, &delivered, &[0]);
        router.send(Command::PushSequenced("demo/data", &[2], 2));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1, 2]);
        assert!(
            router.seen(|s| s.selectors.iter().any(|p| p.contains("_sn=1.."))),
            "the cache was asked for the hole: {:?}",
            router.seen(|s| s.selectors.clone())
        );
    });
}

/// A heartbeat that announces a sequence number the subscriber has not reached asks the cache for
/// the range up to it, bounded, and what comes back is delivered in order.
#[cfg(all(feature = "push", feature = "advanced"))]
#[test]
fn a_heartbeat_ahead_of_the_stream_asks_the_cache_for_the_range() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_subscriber, delivered) = subscribe(
            &sim,
            &engine,
            &router,
            AdvancedSubscriberOptions::default()
                .with_recovery(RecoveryConfig::new().with_heartbeat()),
        );
        router.send(Command::HoldCache(&[2, 3]));

        router.send(Command::PushSequenced("demo/data", &[0], 0));
        router.send(Command::PushSequenced("demo/data", &[1], 1));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1]);

        // The publisher's last number is 3, which no sample has said: a beacon is a plain push of the
        // number in the serialization format, on the publisher's own key.
        assert_eq!(
            z_serialize::<u32>(&3).expect("a test runs under no serialization quota"),
            [3, 0, 0, 0]
        );
        router.send(Command::Push("demo/data/@adv/pub/2/7/_", &[3, 0, 0, 0]));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1, 2, 3]);
        assert!(
            router.seen(|s| s.selectors.iter().any(|p| p.contains("_sn=2..3"))),
            "the range asked was bounded by the beacon: {:?}",
            router.seen(|s| s.selectors.clone())
        );
    });
}

/// A periodic re-ask is a job of the engine, run from the step: with no gap and no beacon, a
/// subscriber that has heard the source once asks the cache from the next number on, on its own,
/// and what it is answered is delivered.
#[cfg(feature = "advanced")]
#[test]
fn a_periodic_query_asks_for_what_followed_the_last_sample() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_subscriber, delivered) = subscribe(
            &sim,
            &engine,
            &router,
            AdvancedSubscriberOptions::default().with_recovery(
                RecoveryConfig::new().with_periodic_queries(Duration::from_millis(100)),
            ),
        );
        router.send(Command::HoldCache(&[1, 2]));

        router.send(Command::PushSequenced("demo/data", &[0], 0));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1, 2]);
        assert!(
            router.seen(|s| s.selectors.iter().any(|p| p.contains("_sn=1.."))),
            "the cache was asked from the number after the last one heard: {:?}",
            router.seen(|s| s.selectors.clone())
        );
    });
}

/// A publisher that appears after the subscriber is detected through the liveliness token it
/// declares, and its cache is asked for what it holds. The control is the cache alone: it is held
/// before the token and the subscriber has not asked it.
#[cfg(feature = "advanced")]
#[test]
fn a_late_publisher_is_detected_and_its_cache_is_recovered() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let options = AdvancedSubscriberOptions::default()
            .with_recovery(RecoveryConfig::new())
            .with_history(HistoryConfig::new().detect_late_publishers());
        let (_subscriber, delivered) = subscribe(&sim, &engine, &router, options);
        // The host sends the startup get and the late-publisher Interest after the subscription, before
        // it returns; the cache is held only once the router has seen both, so what the control says
        // about a cache nobody announced is about the cache and not about which packet came first.
        sim.reads_until(
            &engine,
            "the router to see the startup get and the Interest",
            || router.seen(|s| s.queries >= 1 && s.interests >= 1),
        );
        router.send(Command::HoldCache(&[0, 1]));
        sim.rest(&engine);
        assert!(
            delivered.lock().unwrap().is_empty(),
            "CONTROL: a cache nobody has announced is not asked"
        );

        router.send(Command::DeclareToken(1, "demo/data/@adv/pub/2/7/_"));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1]);
    });
}

/// A build without the advanced plane keeps no column for a subscriber's machine, so the host's
/// declaration is refused by the name of what the engine lacks, and not taken as a subscriber that
/// would recover nothing. Turned red by an engine that accepts the column it cannot walk, or a host
/// that goes on without it.
#[cfg(not(feature = "advanced"))]
#[test]
fn a_build_without_the_advanced_plane_refuses_the_subscriber_by_name() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let declared = EngineSubscriber::declare(
            &engine,
            "demo/data",
            AdvancedSubscriberOptions::default(),
            |_sample| {},
        );
        assert!(
            matches!(
                declared,
                Err(HostError::Refused(
                    "the engine holds no subscriber's machine"
                ))
            ),
            "the declaration is refused by name: {:?}",
            declared.as_ref().err()
        );
    });
}
