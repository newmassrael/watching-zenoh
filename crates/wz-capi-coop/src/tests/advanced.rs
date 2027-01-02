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
#[cfg(all(
    feature = "advanced",
    feature = "std",
    feature = "push",
    feature = "declare"
))]
use wz_ext_pubsub::advanced_subscriber::{
    Callbacks, LentCore, Literal, OnSample, SubscriberCore, SubscriberHost,
};
#[cfg(feature = "advanced")]
use wz_ext_pubsub::advanced_subscriber::{HistoryConfig, RecoveryConfig};
#[cfg(feature = "advanced")]
use wz_runtime_coop::ClockSource as _;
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
            .push(sample.with_view(|view| view.payload[0]));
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

/// What a publisher that came back puts ahead of its token waits for what it put while it was away: its
/// cache is asked as its token would ask it, though nothing recovers a hole. The CONTROL is the history
/// its first token brings. Turned red by the sample handed on past the older one, which is then told lost.
#[cfg(all(feature = "advanced", feature = "push"))]
#[test]
fn what_a_publisher_that_came_back_puts_ahead_of_its_token_waits_for_its_history() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let options = AdvancedSubscriberOptions::default()
            .with_history(HistoryConfig::new().detect_late_publishers());
        let (_subscriber, delivered) = subscribe(&sim, &engine, &router, options);
        sim.reads_until(
            &engine,
            "the router to see the startup get and the Interest",
            || router.seen(|s| s.queries >= 1 && s.interests >= 1),
        );
        router.send(Command::HoldCache(&[0, 1]));
        sim.rest(&engine);
        router.send(Command::DeclareToken(1, "demo/data/@adv/pub/2/7/_"));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1]);
        router.send(Command::UndeclareToken(1));
        router.send(Command::HoldCache(&[2]));
        sim.rest(&engine);
        router.send(Command::PushSequenced("demo/data", &[3], 3));
        router.send(Command::DeclareToken(2, "demo/data/@adv/pub/2/7/_"));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1, 2, 3]);
        assert_eq!(
            router.seen(|s| s.queries),
            3,
            "the token asked nothing more"
        );
    });
}

/// A value asks for no history and goes on at once where one publisher of its node took its token back and
/// another's stands: the node is there, and a publisher it declares anew has its token told first. The
/// CONTROL is the node whose last token was taken back, whose value waits for its history. Turned red by a
/// node taken for gone with one of its publishers, whose others are then a round trip late.
#[cfg(all(feature = "advanced", feature = "push"))]
#[test]
fn a_value_beside_a_withdrawn_publisher_of_its_node_goes_on_at_once() {
    each_seed(|seed| {
        for (another, asked) in [(true, 0), (false, 1)] {
            let case = format!("seed {seed:#x}, another stands: {another}");
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let options = AdvancedSubscriberOptions::default()
                .with_history(HistoryConfig::new().detect_late_publishers());
            let (_subscriber, delivered) = subscribe(&sim, &engine, &router, options);
            sim.reads_until(
                &engine,
                "the router to see the startup get and the Interest",
                || router.seen(|s| s.queries >= 1 && s.interests >= 1),
            );
            router.send(Command::DeclareToken(1, "demo/data/@adv/pub/2/uhlc/_"));
            if another {
                router.send(Command::DeclareToken(2, "demo/data/@adv/pub/2/uhlc/b"));
            }
            sim.rest(&engine);
            router.send(Command::PushStampedBy("demo/data", &[1], 101, 2));
            router.send(Command::UndeclareToken(1));
            sim.rest(&engine);
            assert_eq!(*delivered.lock().unwrap(), [1], "CONTROL, {case}");
            let before = router.seen(|s| s.queries);
            router.send(Command::PushStampedBy("demo/data", &[2], 102, 2));
            sim.rest(&engine);
            assert_eq!(*delivered.lock().unwrap(), [1, 2], "{case}");
            assert_eq!(router.seen(|s| s.queries) - before, asked, "{case}");
        }
    });
}

/// Publishers that appear at once in a session with room for one get have their caches asked all the
/// same: the histories refused for want of a row are asked for by one get of every publisher's once
/// the first get is over, the one of a publisher that numbers nothing among them, and what the first
/// get recovered is not handed on again. The CONTROL is the caches before their tokens, which
/// nothing asks. Turned red by a refused history given up (`Session::tells_get_room` answering no).
#[cfg(feature = "advanced")]
#[test]
fn late_publishers_past_the_table_of_gets_have_every_cache_recovered() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let limits = super::entity_tables::lowered(|l| {
            l.select_max_pending_queries(wz_session_core::limit_binding::Quota::at_most(1))
        });
        let engine = sim.open_ip(sim.config().under(limits));
        let options = AdvancedSubscriberOptions::default()
            .with_recovery(RecoveryConfig::new())
            .with_history(HistoryConfig::new().detect_late_publishers());
        let (_subscriber, delivered) = subscribe(&sim, &engine, &router, options);
        sim.reads_until(
            &engine,
            "the router to see the startup get and the Interest",
            || router.seen(|s| s.queries >= 1 && s.interests >= 1),
        );
        router.send(Command::HoldCache(&[0, 1]));
        router.send(Command::HoldUnnumberedCache(
            "demo/data/@adv/pub/4/7/_",
            &[9],
        ));
        sim.rest(&engine);
        assert!(
            delivered.lock().unwrap().is_empty(),
            "CONTROL: a cache nobody has announced is not asked"
        );
        router.send(Command::DeclareToken(1, "demo/data/@adv/pub/2/7/_"));
        router.send(Command::DeclareToken(2, "demo/data/@adv/pub/3/7/_"));
        router.send(Command::DeclareToken(3, "demo/data/@adv/pub/4/7/_"));
        sim.rest(&engine);
        assert_eq!(
            *delivered.lock().unwrap(),
            [0, 1, 9],
            "the router was asked {:?}",
            router.seen(|s| s.selectors.clone())
        );
        assert_eq!(
            router.seen(|s| s.queries),
            3,
            "the startup get, the first publisher's and one for the rest"
        );
    });
}

/// Publishers whose tokens the session has no row for have their caches asked all the same, by one
/// get of every publisher's while another is out and one more after it, however many there are; a
/// liveliness subscriber of the program is told of the token held and of none of the rest. The
/// CONTROL is the caches before their tokens, which nothing asks. Turned red by a refused token told
/// to nobody (`TokenLent::News`), by one told to the program's subscriber
/// (`Session::tell_missed_token`), or by a get for each one missed.
#[cfg(feature = "advanced")]
#[test]
fn late_publishers_past_the_rows_of_tokens_have_every_cache_recovered() {
    use wz_session_core::declare::liveliness_sample::LivelinessSampleKind;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let limits = super::entity_tables::lowered(|l| {
            l.select_max_remote_decls(wz_session_core::limit_binding::Quota::at_most(1))
        });
        let engine = sim.open_ip(sim.config().under(limits));
        let (_, told) = super::liveliness::subscribe(&engine, "demo/data/@adv/pub/**", false);
        let options = AdvancedSubscriberOptions::default()
            .with_recovery(RecoveryConfig::new())
            .with_history(HistoryConfig::new().detect_late_publishers());
        let (_subscriber, delivered) = subscribe(&sim, &engine, &router, options);
        sim.reads_until(
            &engine,
            "the router to see the startup get and the Interest",
            || router.seen(|s| s.queries >= 1 && s.interests >= 2),
        );
        router.send(Command::HoldCache(&[0, 1]));
        router.send(Command::HoldUnnumberedCache(
            "demo/data/@adv/pub/4/7/_",
            &[9],
        ));
        sim.rest(&engine);
        assert!(
            delivered.lock().unwrap().is_empty(),
            "CONTROL: a cache nobody has announced is not asked"
        );
        router.send(Command::DeclareToken(1, "demo/data/@adv/pub/3/7/_"));
        sim.rest(&engine);
        for (id, key) in [
            (2, "demo/data/@adv/pub/2/7/_"),
            (3, "demo/data/@adv/pub/4/7/_"),
            (4, "demo/data/@adv/pub/5/7/_"),
            (5, "demo/data/@adv/pub/6/7/_"),
        ] {
            router.send(Command::DeclareToken(id, key));
        }
        sim.rest(&engine);
        assert_eq!(
            *delivered.lock().unwrap(),
            [0, 1, 9],
            "the router was asked {:?}",
            router.seen(|s| s.selectors.clone())
        );
        let queries = router.seen(|s| s.queries);
        assert!(
            (3..=4).contains(&queries),
            "the startup get, the held publisher's and at most two for the rest: {queries}"
        );
        assert_eq!(
            *told.lock(),
            [(
                LivelinessSampleKind::Put,
                "demo/data/@adv/pub/3/7/_".to_owned()
            )]
        );
    });
}

/// A sample the publisher deleted and the subscriber missed is handed on as the delete it is, in
/// its place among the puts around it. The CONTROL is the puts recovered beside it. Turned red by a
/// recovered reply taken as a put of nothing, or let go of for carrying no payload.
#[cfg(feature = "advanced")]
#[test]
fn a_recovered_delete_is_handed_on_as_a_delete_in_its_place() {
    use wz_session_core::sample::SampleKind;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        type Handed = Arc<Mutex<Vec<(SampleKind, Vec<u8>)>>>;
        let handed: Handed = Arc::default();
        let into = handed.clone();
        let before = router.seen(|s| s.declares);
        let _subscriber = EngineSubscriber::declare(
            &engine,
            "demo/data",
            AdvancedSubscriberOptions::default().with_recovery(RecoveryConfig::new()),
            move |sample| {
                into.lock()
                    .unwrap()
                    .push(sample.with_view(|view| (view.kind, view.payload.to_vec())));
            },
        )
        .expect("the subscriber declares on the cooperative engine");
        sim.reads_until(&engine, "the router to see the subscription", || {
            router.seen(|s| s.declares) > before
        });
        router.send(Command::HoldCacheDeleting(&[1, 2, 3], 2));
        router.send(Command::PushSequenced("demo/data", &[0], 0));
        router.send(Command::PushSequenced("demo/data", &[4], 4));
        sim.steps_with_time(&engine, 10, "the five samples", || {
            handed.lock().unwrap().len() >= 5
        });
        sim.rest(&engine);
        assert_eq!(
            *handed.lock().unwrap(),
            [
                (SampleKind::Put, vec![0]),
                (SampleKind::Put, vec![1]),
                (SampleKind::Del, vec![]),
                (SampleKind::Put, vec![3]),
                (SampleKind::Put, vec![4]),
            ],
            "the router was asked {:?}",
            router.seen(|s| s.selectors.clone())
        );
    });
}

/// A startup get nobody answers ends at its timeout on the session's clock and lets go of the live
/// sample held behind it, which is held until then. Turned red by a history whose get has no
/// deadline, or whose end by its deadline is not the end of the history: the sample is then
/// never handed on.
#[cfg(feature = "advanced")]
#[test]
fn a_history_nobody_answers_ends_at_its_timeout_and_hands_on_what_it_held() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        router.send(Command::Silence);
        sim.reads_until(&engine, "the router to fall silent", || {
            router.seen(|s| s.settled)
        });
        let (_subscriber, delivered) = subscribe(
            &sim,
            &engine,
            &router,
            AdvancedSubscriberOptions::default()
                .with_recovery(RecoveryConfig::new())
                .with_history(HistoryConfig::new())
                .with_query_timeout(Duration::from_millis(500)),
        );
        let asked_us = sim.clock().now_us();
        sim.reads_until(&engine, "the router to see the startup get", || {
            router.seen(|s| s.queries >= 1)
        });
        router.send(Command::PushSequenced("demo/data", &[0], 0));
        sim.rest(&engine);
        sim.advance_ms(400);
        sim.rest(&engine);
        assert!(
            delivered.lock().unwrap().is_empty(),
            "the live sample is held while the history is owed"
        );
        wait_for(&sim, &engine, &router, &delivered, &[0]);
        let waited_us = sim.clock().now_us() - asked_us;
        assert!(
            (500_000..=700_000).contains(&waited_us),
            "handed on at the get's timeout: {waited_us} us"
        );
    });
}

/// A node that did not end its answer to a history get by the get's timeout is named in the log, once
/// for the get, and asked again by the next link it comes by, whose answer brings what it holds. Nothing is held for
/// it meanwhile: the live sample goes on at the timeout. The CONTROLs are the log of nothing before
/// the timeout and that nothing is asked again while the first link stands. Turned red by an end of the get
/// that names no node (`dropped::tell_unanswered`), or by a get that ran out of its time taken for
/// one answered.
#[cfg(feature = "advanced")]
#[test]
fn a_node_that_left_a_history_owing_is_named_and_asked_again_by_its_next_link() {
    use super::warnings;
    use wz_capi_port::PeerLists as _;
    each_seed(|seed| {
        warnings::keep();
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().with(|config| crate::CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            ..config
        }));
        router.send(Command::Silence);
        sim.reads_until(&engine, "the router to fall silent", || {
            router.seen(|s| s.settled)
        });
        let (_subscriber, delivered) = subscribe(
            &sim,
            &engine,
            &router,
            AdvancedSubscriberOptions::default()
                .with_recovery(RecoveryConfig::new())
                .with_history(HistoryConfig::new())
                .with_query_timeout(Duration::from_millis(500)),
        );
        sim.reads_until(&engine, "the router to see the startup get", || {
            router.seen(|s| s.queries >= 1)
        });
        router.send(Command::PushSequenced("demo/data", &[5], 5));
        sim.rest(&engine);
        let _ = warnings::take();
        sim.advance_ms(400);
        sim.rest(&engine);
        assert_eq!(warnings::take(), [""; 0], "CONTROL: within its time");
        wait_for(&sim, &engine, &router, &delivered, &[5]);
        let peers = engine.peer_identities();
        let node = wz_session_core::zid_hex::zid_to_le_array(&peers[0].0);
        let node = format!("node {:x} was not done", u128::from_le_bytes(node));
        let told = warnings::take();
        let lines = |of: &str| told.iter().filter(|line| line.contains(of)).count();
        assert_ne!(lines(&node), 0, "seed {seed:#x}: {told:?}");
        assert_eq!(
            lines(&node),
            lines("subscriber on demo/data: "),
            "seed {seed:#x}: once for each get that ran out: {told:?}"
        );
        let asked = router.seen(|s| s.queries);
        sim.advance_ms(2_000);
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.queries),
            asked,
            "CONTROL: a link that stands is asked no more"
        );
        assert_eq!(warnings::take(), [""; 0], "seed {seed:#x}: told once");

        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        let router = sim.stand_in(CatchAll::None);
        router.send(Command::HoldCache(&[3, 4]));
        sim.steps_with_time(&engine, 10, "the node to be asked again", || {
            router.seen(|s| s.queries >= 1)
        });
    });
}

/// What a history brought before its one link was lost goes on, and the history is counted as one that
/// came short: at once where the session has no way to another node, by a client whose session ends
/// with its link before that end is told, and else once the get would have waited no more on its last
/// answer, as the next node may be asked over. Of publishers that number their
/// samples and of ones that do not, asked by the subscriber's get alone and by its own of a late
/// publisher too, whose end is one more, in a peer and in a client. The CONTROL is the time before: what is
/// ordered by time is held, and nothing is counted. Turned red by a wait whose instant the second get's end
/// takes away with nothing to walk the subscriber after (`GetRoom::left`), which holds what came for
/// good, by a history cut from its node that is counted by none (`State::history_cut`), by a
/// session whose columns no walk reaches once a step ended it (`Session::walk_hold`), or by a holder
/// that reaches none such (`EngineHolder::upgrade`).
#[cfg(all(
    feature = "advanced",
    feature = "std",
    feature = "push",
    feature = "declare"
))]
#[test]
fn what_a_history_brought_goes_on_and_is_counted_once_the_last_link_is_lost() {
    use wz_session_core::WhatAmI;
    each_seed(|seed| {
        for whatami in [WhatAmI::Peer, WhatAmI::Client] {
            for (numbered, detects) in [(true, true), (true, false), (false, true), (false, false)]
            {
                // A client that dials no lost link again ends with it (`tests::ended_session`).
                for redials in [true, false] {
                    let what = format!(
                        "{seed:#x}: {whatami:?}, numbered {numbered}, detects {detects}, redials {redials}"
                    );
                    let cut = Cut {
                        whatami,
                        numbered,
                        detects,
                        redials,
                        #[cfg(feature = "local-queryable")]
                        keeps: false,
                    };
                    cut.under_each_holder(seed, &what);
                }
            }
        }
    });
}

/// What a history brought goes on, and the history is counted, once its get ends on a session the loss
/// of its one link ended before: a queryable of the session itself keeps the get's query past that
/// loss and lets go of it after. The CONTROL is the time before, in which what waits for the get's end
/// is held. Turned red by a get's end past the session's that tells its columns nothing after
/// (`Session::hand_ended_gets`).
#[cfg(all(
    feature = "advanced",
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "local-queryable"
))]
#[test]
fn what_a_history_brought_goes_on_once_its_get_ends_after_its_session() {
    each_seed(|seed| {
        for (numbered, detects) in [(true, true), (true, false), (false, true), (false, false)] {
            let what = format!("{seed:#x}: numbered {numbered}, detects {detects}");
            let cut = Cut {
                whatami: wz_session_core::WhatAmI::Client,
                numbered,
                detects,
                redials: false,
                keeps: true,
            };
            cut.under_each_holder(seed, &what);
        }
    });
}

/// A session closed answers that no node came since it was last asked, as one that reaches none does,
/// whatever came before: a machine told that one came asks of it, and one still walked as the session
/// closes would ask for good. The CONTROL is the node the open session came to. Turned red by a
/// closed session that answers that one came (`Session::awaits_node_after`).
#[cfg(all(feature = "advanced", feature = "query"))]
#[test]
fn no_node_comes_to_a_closed_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        assert!(!engine.awaits_node_after(0, None), "CONTROL: {seed:#x}");
        wz_capi_port::SessionDrive::close(&*engine);
        assert!(
            engine.awaits_node_after(engine.nodes_came(), None),
            "{seed:#x}"
        );
    });
}

/// A history cut from its one node: what publisher it is of and how it is asked, and by what session.
#[cfg(all(
    feature = "advanced",
    feature = "std",
    feature = "push",
    feature = "declare"
))]
struct Cut {
    whatami: wz_session_core::WhatAmI,
    numbered: bool,
    detects: bool,
    redials: bool,
    /// Whether a queryable of the session keeps the query of each get, let go of past the loss.
    #[cfg(feature = "local-queryable")]
    keeps: bool,
}

#[cfg(all(
    feature = "advanced",
    feature = "std",
    feature = "push",
    feature = "declare"
))]
impl Cut {
    /// How long a get waits on its last answer.
    const WAITS_MS: u64 = 500;

    /// The answers of the stand-in to every get it was asked, the end of none told.
    fn answers(&self, router: &StandIn) {
        use wz_session_core::network_message::NetworkMessage;
        use wz_session_core::response_build::ResponseReplyBuilder;
        use wz_session_core::sample::{SourceInfo, TimestampHint};
        for rid in router.seen(|s| s.request_ids.clone()) {
            for v in [1u8, 2, 3] {
                let key = wz_session_core::wire_key::WireKey::literal("demo/data");
                let reply = ResponseReplyBuilder::new(rid, key.expect("a literal key"), &[v])
                    .timestamp(&TimestampHint::new(100 + u64::from(v), &[0x02]).unwrap());
                let reply = if self.numbered {
                    reply.source_info(&SourceInfo::new(&[0x02], 7, u32::from(v)))
                } else {
                    reply
                };
                let reply = reply.build().expect("a reply of a few bytes");
                router.send(Command::Tell(NetworkMessage::Response(Box::new(reply))));
            }
        }
    }

    /// [`Self::run`] of a subscriber that counts its hold of the engine, and of one in its session's
    /// own place, which counts none.
    fn under_each_holder(&self, seed: u64, what: &str) {
        self.over(seed, what, EngineHold::clone);
        // SAFETY: the subscriber is let go of before the session, whose close lets go of its part.
        self.over(seed, &format!("{what}, uncounted"), |engine| unsafe {
            wz_own::Under::of(EngineHold::address(engine))
        });
    }

    fn over<E: SubscriberHost>(
        &self,
        seed: u64,
        what: &str,
        holds: impl FnOnce(&EngineHold<IpEngine>) -> E,
    ) {
        use core::sync::atomic::{AtomicU64, Ordering};
        let lost = AtomicU64::new(0);
        let mut core = SubscriberCore::vacant();
        // SAFETY: both places outlive the session, whose close lets go of the column that holds the
        // subscriber's part, and neither takes anything back.
        let lent = unsafe {
            LentCore::new((&mut core).into(), |_| {}, core::ptr::null_mut())
                .counting_losses_in((&lost).into())
        };
        self.run(&Sim::new(seed), lent, what, holds, &|| {
            lost.load(Ordering::SeqCst)
        });
    }

    fn run<E: SubscriberHost>(
        &self,
        sim: &Sim,
        lent: LentCore<E>,
        what: &str,
        holds: impl FnOnce(&EngineHold<IpEngine>) -> E,
        lost: &dyn Fn() -> u64,
    ) {
        use wz_capi_port::PeerLists as _;
        // The clock reads past its first instant, by which nothing is due.
        sim.advance_ms(1);
        let router = sim.stand_in(CatchAll::None);
        let config = sim.config().with(|config| crate::CoopConfig {
            whatami: self.whatami,
            redial_ms: core::num::NonZeroU64::new(50).filter(|_| self.redials),
            ..config
        });
        #[cfg(feature = "local-queryable")]
        let engine = if self.keeps {
            sim.open_delivering_on(super::sim::SESSION_HOST, config)
        } else {
            sim.open_ip(config)
        };
        #[cfg(not(feature = "local-queryable"))]
        let engine = sim.open_ip(config);
        #[cfg(feature = "local-queryable")]
        let kept = self.keeps.then(|| keeping_all(&engine));
        router.send(Command::Silence);
        sim.reads_until(&engine, "the router to fall silent", || {
            router.seen(|s| s.settled)
        });
        let history = HistoryConfig::new();
        let history = if self.detects {
            history.detect_late_publishers()
        } else {
            history
        };
        let options = AdvancedSubscriberOptions::default()
            .with_history(history)
            .with_query_timeout(Duration::from_millis(Self::WAITS_MS));
        let delivered = Delivered::default();
        let into = delivered.clone();
        let on_sample = move |sample: wz_ext_pubsub::advanced_subscriber::Delivery<'_>| {
            into.lock()
                .unwrap()
                .push(sample.with_view(|view| view.payload[0]));
        };
        let mut place = core::mem::MaybeUninit::uninit();
        EngineSubscriber::declare_in(
            &mut place,
            &holds(&engine),
            "demo/data",
            &options,
            &Literal,
            Callbacks {
                on_sample: OnSample::boxed(Box::new(on_sample)),
                scope: None,
            },
            lent,
        )
        .expect("the subscriber declares in the lent core");
        // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
        let _subscriber = unsafe { place.assume_init_read() };
        sim.reads_until(&engine, "the router to be asked", || {
            router.seen(|s| s.queries >= 1 && s.interests >= usize::from(self.detects))
        });
        if self.detects {
            router.send(Command::DeclareToken(
                1,
                if self.numbered {
                    "demo/data/@adv/pub/2/7/_"
                } else {
                    "demo/data/@adv/pub/2/uhlc/_"
                },
            ));
            sim.reads_until(&engine, "the publisher to be asked alone", || {
                router.seen(|s| s.queries >= 2)
            });
        }
        self.answers(&router);
        sim.rest(&engine);
        assert_eq!(lost(), 0, "CONTROL: {what}: it is being answered");
        #[cfg(feature = "connectivity")]
        let at_the_end = {
            use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
            let handed = Arc::new(Mutex::new(None));
            let (into, delivered) = (handed.clone(), delivered.clone());
            wz_capi_port::SessionApi::watch_faces(
                &*engine,
                FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                    if kind.of_face() && !kind.is_arrival() {
                        *into.lock().unwrap() = Some(delivered.lock().unwrap().clone());
                    }
                })),
            )
            .expect("an open session watches its faces");
            handed
        };
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        let ended = wz_capi_port::SessionDrive::is_closed(&*engine);
        // A session that ended takes no step.
        let rest = || {
            if !ended {
                sim.rest(&engine);
            }
        };
        // A get whose query is kept stands past the link.
        #[cfg(all(feature = "connectivity", feature = "local-queryable"))]
        let ends_with_the_link = !self.keeps;
        #[cfg(all(feature = "connectivity", not(feature = "local-queryable")))]
        let ends_with_the_link = true;
        #[cfg(feature = "connectivity")]
        if ended && ends_with_the_link {
            assert_eq!(
                *at_the_end.lock().unwrap(),
                Some(vec![1, 2, 3]),
                "{what}: before the link's end is told"
            );
        }
        rest();
        let so_far = || (delivered.lock().unwrap().clone(), lost());
        #[cfg(feature = "local-queryable")]
        if let Some(kept) = kept {
            assert_eq!(so_far(), (vec![], 0), "CONTROL: {what}: its gets stand");
            for query in core::mem::take(&mut *kept.lock().unwrap()) {
                engine.release_query(query);
            }
        }
        // A build's autoconnect may give a session that is no client's a node, though it dials none
        // again (`may_reach_a_node`).
        let finds =
            cfg!(feature = "scout-autoconnect") && self.whatami != wz_session_core::WhatAmI::Client;
        if self.redials || finds {
            sim.advance_ms(Self::WAITS_MS - 1);
            rest();
            // The numbers put in order what a node to come may bring yet, whoever is not asked alone.
            let goes_on = self.numbered && !self.detects;
            let held = if goes_on { vec![1, 2, 3] } else { Vec::new() };
            assert_eq!(so_far(), (held, 0), "CONTROL: {what}: a node may come");
            sim.advance_ms(1);
            rest();
        } else if !ended {
            // A get that ends beside another has the subscriber told of it first, and that nobody comes
            // at the step after, which waits for nothing before.
            sim.spend_idle_waits();
            let since_us = sim.clock().now_us();
            sim.reads_until(&engine, "what came before the loss", || so_far().1 != 0);
            assert_eq!(sim.clock().now_us(), since_us, "{what}: at once");
        }
        assert_eq!(so_far(), (vec![1, 2, 3], 1), "{what}");
        sim.advance_ms(4 * Self::WAITS_MS);
        rest();
        assert_eq!(so_far(), (vec![1, 2, 3], 1), "{what}: once");
    }
}

/// A queryable where the caches of `demo/data` answer that keeps each query it is handed in what is
/// returned.
#[cfg(all(
    feature = "advanced",
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "local-queryable"
))]
fn keeping_all<L: crate::CoopLinks + 'static>(
    engine: &EngineHold<crate::Session<L, super::sim::SetClock>>,
) -> Arc<Mutex<Vec<wz_capi_port::QueryRow>>> {
    use wz_session_core::locality::Locality;
    let kept: Arc<Mutex<Vec<_>>> = Arc::default();
    let into = kept.clone();
    let session = EngineHold::downgrade(engine);
    let keep = wz_capi_port::QueryableSink::shared(move |_, row, _| {
        let engine = session.upgrade().expect("the session stands");
        let row = engine.keep_query(row).expect("room to keep the query");
        into.lock().unwrap().extend(row);
    });
    engine
        .declare_entity_on_wire(
            "demo/data/@adv/**",
            wz_capi_port::WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(Locality::Any, false, false, keep),
        )
        .expect("the session declares the queryable");
    kept
}

/// A publisher that appears late and that the subscriber cannot name, its token's zid being no
/// zid, still has its cache asked: by a get of the whole history, as upstream's subscriber
/// falls back to (`zenoh-ext/src/advanced_subscriber.rs` @
/// `} else if s.kind() == SampleKind::Put {`). The CONTROL is the cache held before the token,
/// which nothing asks. Turned red by a token that names nobody taken for no token.
#[cfg(feature = "advanced")]
#[test]
fn a_late_publisher_of_no_name_has_its_cache_recovered_by_the_whole_history() {
    const UNNAMED: &str = "demo/data/@adv/pub/zz/7/_";
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let options = AdvancedSubscriberOptions::default()
            .with_history(HistoryConfig::new().detect_late_publishers());
        let (_subscriber, delivered) = subscribe(&sim, &engine, &router, options);
        sim.reads_until(
            &engine,
            "the router to see the startup get and the Interest",
            || router.seen(|s| s.queries >= 1 && s.interests >= 1),
        );
        router.send(Command::HoldUnnumberedCache(UNNAMED, &[0, 1, 2]));
        sim.rest(&engine);
        assert!(
            delivered.lock().unwrap().is_empty(),
            "CONTROL: a cache nobody has announced is not asked"
        );
        router.send(Command::DeclareToken(1, UNNAMED));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1, 2]);
    });
}

/// A publisher of another key that appears late is not this subscriber's: its token starts no
/// get, though it differs from this key's publisher's in the key alone. The CONTROL is that
/// publisher's token, told after it, which has its cache asked. Turned red by an Interest on every
/// key's advanced publishers, or by a token taken without its key read.
#[cfg(feature = "advanced")]
#[test]
fn a_late_publisher_of_another_key_is_asked_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let options = AdvancedSubscriberOptions::default()
            .with_recovery(RecoveryConfig::new())
            .with_history(HistoryConfig::new().detect_late_publishers());
        let (_subscriber, delivered) = subscribe(&sim, &engine, &router, options);
        sim.reads_until(
            &engine,
            "the router to see the startup get and the Interest",
            || router.seen(|s| s.queries >= 1 && s.interests >= 1),
        );
        router.send(Command::HoldCache(&[0, 1]));
        sim.rest(&engine);
        let asked = router.seen(|s| s.queries);
        router.send(Command::DeclareToken(1, "demo/other/@adv/pub/2/7/_"));
        sim.rest(&engine);
        assert_eq!(
            (router.seen(|s| s.queries), delivered.lock().unwrap().len()),
            (asked, 0),
            "another key's publisher is asked nothing"
        );
        router.send(Command::DeclareToken(2, "demo/data/@adv/pub/2/7/_"));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1]);
    });
}

/// Samples that carry a time and no number are told apart by the clock that stamped them: one no
/// newer than the last its own clock stamped is dropped, whether the same or an older, and one of
/// another clock is handed on however old it is beside the first's. Turned red by a repeat handed
/// on, by one told by its equality alone, which hands on the older, or by one newest time held for
/// every clock.
#[cfg(all(feature = "advanced", feature = "push"))]
#[test]
fn timestamped_samples_are_kept_in_the_order_of_their_own_clock() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_subscriber, delivered) =
            subscribe(&sim, &engine, &router, AdvancedSubscriberOptions::default());
        for (payload, time, clock) in [
            (&[0xA0][..], 100, 0xC3),
            (&[0xA1], 200, 0xC3),
            (&[0xA2], 200, 0xC3),
            (&[0xA3], 150, 0xC3),
            (&[0xB0], 50, 0xD4),
        ] {
            router.send(Command::PushStampedBy("demo/data", payload, time, clock));
        }
        sim.reads_until(&engine, "the other clock's sample", || {
            delivered.lock().unwrap().contains(&0xB0)
        });
        assert_eq!(*delivered.lock().unwrap(), [0xA0, 0xA1, 0xB0]);
    });
}

/// A subscriber left to run in the background goes on as it was: it drops a repeat of a number its
/// handle saw, hands on what follows in order, and reports a hole to its miss listener, and
/// letting its handle go sends the router nothing. Turned red by a handle whose letting go
/// retracts, or by a subscription that outlives the state that orders it.
#[cfg(feature = "advanced")]
#[test]
fn a_background_subscriber_orders_and_reports_after_its_handle_is_gone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (subscriber, delivered) =
            subscribe(&sim, &engine, &router, AdvancedSubscriberOptions::default());
        let missed: Arc<Mutex<Vec<u32>>> = Arc::default();
        let into = missed.clone();
        subscriber
            .sample_miss_listener(move |miss| into.lock().unwrap().push(miss.nb()))
            .background();
        router.send(Command::PushSequenced("demo/data", &[0], 0));
        router.send(Command::PushSequenced("demo/data", &[1], 1));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1]);
        sim.rest(&engine);
        let addressed = sim.addressed_to(super::sim::STAND_IN_AT);
        subscriber.background();
        sim.rest(&engine);
        assert_eq!(
            sim.addressed_to(super::sim::STAND_IN_AT),
            addressed,
            "letting the handle go sends nothing"
        );
        router.send(Command::PushSequenced("demo/data", &[1], 1));
        router.send(Command::PushSequenced("demo/data", &[2], 2));
        router.send(Command::PushSequenced("demo/data", &[5], 5));
        wait_for(&sim, &engine, &router, &delivered, &[0, 1, 2, 5]);
        assert_eq!(*missed.lock().unwrap(), [2], "numbers 3 and 4 were missed");
    });
}

/// A subscriber told to admit remote samples alone is handed none the session puts itself, and
/// goes on being handed the router's. The CONTROL is the same subscriber told nothing, which is
/// handed both. Turned red by a declaration that leaves the origin out.
#[cfg(all(feature = "advanced", feature = "push", feature = "local-subscriber"))]
#[test]
fn a_subscriber_of_remote_samples_alone_is_handed_none_of_the_sessions_own() {
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;

    each_seed(|seed| {
        let handed = |options: AdvancedSubscriberOptions| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering();
            let (_subscriber, delivered) = subscribe(&sim, &engine, &router, options);
            engine
                .publish_on_wire_all(
                    "demo/data",
                    &WireKey::literal(),
                    &[0xEE],
                    &PublishOptions::put().with_locality(Locality::SessionLocal),
                )
                .expect("the publish is accepted");
            router.send(Command::PushSequenced("demo/data", &[0], 0));
            sim.reads_until(&engine, "the router's sample", || {
                delivered.lock().unwrap().contains(&0)
            });
            sim.rest(&engine);
            let handed = delivered.lock().unwrap().clone();
            handed
        };
        assert_eq!(
            handed(AdvancedSubscriberOptions::default().with_allowed_origin(Locality::Remote)),
            [0]
        );
        assert_eq!(
            handed(AdvancedSubscriberOptions::default()),
            [0xEE, 0],
            "CONTROL: an origin of any admits both"
        );
    });
}

/// The startup get asks every matching queryable, as upstream's does
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `query_target: QueryTarget::All,`): a cache is one of
/// many, and a get of the default target is answered by one. The Request says so where the
/// session's `request-target` carries a target, and says nothing where it omits one. Turned red
/// by a get whose target is left to the default.
#[cfg(all(feature = "advanced", any(feature = "push", feature = "link-sets")))]
#[test]
fn the_startup_get_names_every_cache_as_its_target() {
    use wz_session_core::policy::RequestTarget;
    use wz_session_core::query_mode::QueryTarget;

    let held = [RequestTarget::Omit, RequestTarget::Carry]
        .into_iter()
        .filter(|value| {
            wz_session_core::policy::SessionPolicy::defaults()
                .select_request_target(*value)
                .is_ok()
        });
    let mut ran = 0;
    for value in held {
        ran += 1;
        let expected = match value {
            RequestTarget::Omit => None,
            RequestTarget::Carry => Some(QueryTarget::All),
        };
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let config = sim.config();
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_request_target(value)
                .expect("the build holds the value");
            let engine = sim.open_ip_under(config, policy);
            let (_subscriber, _delivered) = subscribe(
                &sim,
                &engine,
                &router,
                AdvancedSubscriberOptions::default().with_history(HistoryConfig::new()),
            );
            sim.rest(&engine);
            assert_eq!(router.seen(|s| s.request_targets.clone()), [expected]);
        });
    }
    assert!(ran > 0, "the build holds a value of the policy");
}

/// Over a group, whose members the world's turns step in a build with a read task and in one
/// without: the answer to a hole's get lost whole, its Final with it, is asked for once more as the
/// member falls silent for the session's keep-alive interval, a piece of the get's own time: the
/// lost value goes on in its place and what waited behind it after it. The CONTROLs are the
/// instants before. Turned red by a session in a group whose answers never fall silent
/// (`Session::silence_ms`), or by one that tells no column of the instant
/// (`Session::tells_by`).
#[cfg(all(
    feature = "advanced",
    feature = "queryable",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_members_lost_answer_is_asked_for_again_once_it_falls_silent() {
    use super::group_stack::{member_config, Network, Turns, GROUP};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use wz_capi_port::{PeerLists, SessionDrive, WireKey};
    use wz_ext_pubsub::advanced_contract::AdvancedContract;
    use wz_ext_pubsub::advanced_ke::publisher_adv_ke;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::query_sink::{AnswerParts, ReplyMeta};
    use wz_session_core::sample::SourceInfo;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let joins = |id| {
            turns
                .open(&network, id, member_config(id, GROUP))
                .expect("the member joins")
        };
        let (first, second) = (joins(1), joins(2));
        turns.until("each member to list the other", || {
            first.group_member_zids() == [vec![2u8; 4]]
                && second.group_member_zids() == [vec![1u8; 4]]
        });
        let heard: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let into = heard.clone();
        let options = AdvancedSubscriberOptions::default()
            .with_recovery(RecoveryConfig::new())
            .with_history(HistoryConfig::new());
        let timeout_ms = options.query_timeout.as_millis();
        let _subscriber = EngineSubscriber::declare(&second, "demo/data", options, move |sample| {
            into.lock()
                .unwrap()
                .push(sample.with_view(|view| view.payload.to_vec()));
        })
        .expect("the subscriber declares on the cooperative engine");
        turns.for_ms(200);

        let mut node = String::new();
        AdvancedContract::default().write_zid(&[1; 4], &mut node);
        let cache = publisher_adv_ke("demo/data", &node, "7", None);
        let asked = Arc::new(AtomicUsize::new(0));
        let (count, answers) = (asked.clone(), network.clone());
        first
            .declare_entity_on_wire(
                &cache,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&first, move |_query, out| {
                        if count.fetch_add(1, SeqCst) == 0 {
                            answers.unheard.lock().unwrap().push((1, 2));
                        }
                        let source = SourceInfo::new(&[1; 4], 7, 1);
                        out.send(AnswerParts::keyed_meta(
                            "demo/data",
                            b"lost",
                            ReplyMeta::new().with_source_info(Some(&source)),
                        ))
                        .expect("a reply the query accepts");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        turns.for_ms(200);
        for (number, payload) in [(0, b"first"), (2, b"third")] {
            let options = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_source_info(SourceInfo::new(&[1; 4], 7, number));
            first
                .publish_on_wire_all("demo/data", &WireKey::literal(), payload, &options)
                .expect("a put the group carries");
        }
        turns.until("the hole to be asked for", || asked.load(SeqCst) == 1);
        turns.for_ms(50);
        network.unheard.lock().unwrap().clear();
        let silence_ms = u64::from(second.silence_ms());
        assert!(
            (500..=timeout_ms as u64 / 2).contains(&silence_ms),
            "a piece of the get's own time: {silence_ms}"
        );
        turns.for_ms(silence_ms - 300);
        assert_eq!(asked.load(SeqCst), 1, "CONTROL: it may answer still");
        assert_eq!(*heard.lock().unwrap(), [b"first".to_vec()], "CONTROL: held");
        turns.for_ms(500);
        assert_eq!(asked.load(SeqCst), 2, "asked again once");
        assert_eq!(
            *heard.lock().unwrap(),
            [b"first".to_vec(), b"lost".to_vec(), b"third".to_vec()]
        );
        for member in [&first, &second] {
            SessionDrive::close(&**member);
        }
    });
}

/// A member of a group that publishes on `demo/data` and keeps what it puts, numbered from 0, in the
/// cache its queryable answers a history from.
#[cfg(all(
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
struct CachingMember {
    session: EngineHold<super::group_stack::WorldMember>,
    store: wz_ext_pubsub::advanced_cache::CacheStore,
    /// How many times its cache was asked.
    asked: Arc<std::sync::atomic::AtomicUsize>,
}

#[cfg(all(
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
impl CachingMember {
    const ZID: [u8; 4] = [1; 4];

    /// `session`, the member 1 of its group, its cache holding the `held` first values.
    fn new(session: &EngineHold<super::group_stack::WorldMember>, held: u32) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use wz_ext_pubsub::advanced_cache::{CacheConfig, CacheStore};
        let mut node = String::new();
        wz_ext_pubsub::advanced_contract::AdvancedContract::default()
            .write_zid(&Self::ZID, &mut node);
        let cache = wz_ext_pubsub::advanced_ke::publisher_adv_ke("demo/data", &node, "7", None);
        let member = Self {
            session: session.clone(),
            store: CacheStore::new(CacheConfig {
                max_samples: 100,
                ..CacheConfig::default()
            }),
            asked: Arc::new(AtomicUsize::new(0)),
        };
        for number in 0..held {
            member.retains(number);
        }
        let (count, answers) = (member.asked.clone(), member.store.query_handler(|| 0));
        let answers = crate::tests::answering(session, move |query, out| {
            count.fetch_add(1, SeqCst);
            answers(query, out)
        });
        session
            .declare_entity_on_wire(
                &cache,
                wz_capi_port::WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    wz_session_core::locality::Locality::Remote,
                    false,
                    false,
                    answers,
                ),
            )
            .expect("the engine has queryables in this build");
        member
    }

    fn retains(&self, number: u32) -> wz_session_core::sample::SourceInfo {
        use wz_session_core::sample::{SampleKind, SourceInfo, TimestampHint};
        let source = SourceInfo::new(&Self::ZID, 7, number);
        self.store.retain(
            wz_ext_pubsub::advanced_cache::SampleBody::of(
                "demo/data",
                &number.to_le_bytes(),
                SampleKind::Put,
            ),
            Some(source.view()),
            &TimestampHint::new(100 + u64::from(number), &Self::ZID).unwrap(),
        );
        source
    }

    /// Put the value `number`, and keep it.
    fn puts(&self, number: u32) {
        let options = wz_session_core::publish_options::PublishOptions::put()
            .with_locality(wz_session_core::locality::Locality::Remote)
            .with_source_info(self.retains(number));
        let payload = number.to_le_bytes();
        self.session
            .publish_on_wire_all(
                "demo/data",
                &wz_capi_port::WireKey::literal(),
                &payload,
                &options,
            )
            .expect("a put the group carries");
    }

    fn times_asked(&self) -> usize {
        self.asked.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// A subscriber of `session` on `demo/data` with a history, and the numbers it hears.
#[cfg(all(
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[allow(clippy::type_complexity)]
fn hears_numbers(
    session: &EngineHold<super::group_stack::WorldMember>,
) -> (
    EngineSubscriber<EngineHold<super::group_stack::WorldMember>>,
    Arc<Mutex<Vec<u32>>>,
) {
    let heard: Arc<Mutex<Vec<u32>>> = Arc::default();
    let into = heard.clone();
    let subscriber = EngineSubscriber::declare(
        session,
        "demo/data",
        AdvancedSubscriberOptions::default().with_history(HistoryConfig::new()),
        move |sample| {
            let number =
                sample.with_view(|view| u32::from_le_bytes(view.payload[..4].try_into().unwrap()));
            into.lock().unwrap().push(number);
        },
    )
    .expect("the subscriber declares on the cooperative engine");
    (subscriber, heard)
}

/// In a group with a member that stopped, what another member's cache answered for its history is handed
/// on as that member's Final comes, and each value it puts from then on as it is put, the history
/// asked for once more meanwhile or not: the get is out still, as the member that stopped owes its
/// Final, and holds back nothing but what that one would say. The CONTROLs are the get, out as each
/// value is handed on, and the member that stopped, which the group lists still. Turned red by a
/// member's Final that tells the subscriber nothing (`ControlParts::end_get_leg`), or by an engine that
/// says of no member that it answered (`Session::node_answered`).
#[cfg(all(
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_member_that_stopped_holds_back_nothing_of_another() {
    use super::group_stack::{member_config, Network, Turns, GROUP};
    use wz_capi_port::{PeerLists, SessionDrive};
    /// The values the cache holds as it is asked.
    const HELD: u32 = 3;
    /// A question and its answer in the world, well under the time an answer falls silent at.
    const ANSWERS_MS: u64 = 60;
    /// The member that stops, by the order the members open in.
    const STOPS: usize = 2;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let members = [1u8, 2, 3].map(|id| {
            turns
                .open(&network, id, member_config(id, GROUP))
                .expect("the member joins")
        });
        turns.until("each member to list the others", || {
            members.iter().all(|m| m.group_member_zids().len() == 2)
        });
        let publisher = CachingMember::new(&members[0], HELD);
        turns.for_ms(200);
        let (_subscriber, heard) = hears_numbers(&members[1]);
        let heard_to = |number: u32, asked: usize| {
            assert_eq!(publisher.times_asked(), asked, "CONTROL: {number}");
            let listed = members[1].group_member_zids().len();
            assert_eq!(listed, 2, "CONTROL: it is a member still, {number}");
            let settled = members[1].is_settled();
            assert!(!settled, "CONTROL: the get is out, {number}");
            assert_eq!(*heard.lock().unwrap(), (0..=number).collect::<Vec<_>>());
        };
        turns.for_ms_without(STOPS, ANSWERS_MS);
        heard_to(HELD - 1, 1);
        publisher.puts(HELD);
        turns.for_ms_without(STOPS, ANSWERS_MS);
        heard_to(HELD, 1);
        let silence_ms = u64::from(members[1].silence_ms());
        turns.for_ms_without(STOPS, silence_ms);
        heard_to(HELD, 2);
        publisher.puts(HELD + 1);
        turns.for_ms_without(STOPS, ANSWERS_MS);
        heard_to(HELD + 1, 2);
        turns.for_ms_without(STOPS, 20_000);
        let each_once: Vec<u32> = (0..HELD + 2).collect();
        assert_eq!(*heard.lock().unwrap(), each_once);
        for member in &members {
            SessionDrive::close(&**member);
        }
    });
}

/// A member that came to the group after its history was asked for is not taken to have answered what it
/// was not asked: the value it puts waits for the history asked for once more, whose values are handed on
/// before it. The CONTROL is the value, held until then. Turned red by a member that owes a get nothing,
/// as it came after it, taken as one that gave all of its answer (`Session::node_answered`).
#[cfg(all(
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_member_that_came_after_the_question_is_not_taken_as_heard() {
    use super::group_stack::{member_config, Network, Turns, GROUP};
    use wz_capi_port::{PeerLists, SessionDrive};
    const HELD: u32 = 3;
    const ANSWERS_MS: u64 = 60;
    /// The member that stops, by the order the members open in.
    const STOPS: usize = 1;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let joins = |id: u8| {
            turns
                .open(&network, id, member_config(id, GROUP))
                .expect("the member joins")
        };
        let (second, stopped) = (joins(2), joins(3));
        turns.until("each member to list the other", || {
            second.group_member_zids().len() == 1 && stopped.group_member_zids().len() == 1
        });
        let (_subscriber, heard) = hears_numbers(&second);
        turns.for_ms_without(STOPS, ANSWERS_MS);
        let first = joins(1);
        let publisher = CachingMember::new(&first, HELD);
        turns.for_ms_without(STOPS, 300);
        assert_eq!(second.group_member_zids().len(), 2, "CONTROL: it came");
        publisher.puts(HELD);
        turns.for_ms_without(STOPS, ANSWERS_MS);
        assert_eq!(publisher.times_asked(), 0, "CONTROL: it came later");
        assert_eq!(*heard.lock().unwrap(), [] as [u32; 0], "CONTROL: held");
        turns.for_ms_without(STOPS, u64::from(second.silence_ms()));
        assert_eq!(publisher.times_asked(), 1);
        let in_order: Vec<u32> = (0..=HELD).collect();
        assert_eq!(*heard.lock().unwrap(), in_order);
        for member in [&first, &second, &stopped] {
            SessionDrive::close(&**member);
        }
    });
}

/// The subscriber of a group whose network loses a datagram in a hundred, and hands another on behind
/// the next, hears every value once and in order, and each soon after it was put: what the answer to
/// its history lost, or a live value did, is asked for again a second after the last word of it, not
/// once the get's time is over. Turned red by a history with a hole that is left to a get out beside
/// it, whose answer is lost (`State::takes_end`), or by a hole asked for after the get's own time
/// (`Session::silence_ms`).
#[cfg(all(
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_lossy_groups_subscriber_hears_each_value_soon_after_it_was_put() {
    use super::group_stack::{member_config, Fate, Network, Turns, GROUP};
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, WireKey};
    use wz_ext_pubsub::advanced_cache::{CacheConfig, CacheStore, SampleBody};
    use wz_ext_pubsub::advanced_contract::AdvancedContract;
    use wz_ext_pubsub::advanced_ke::publisher_adv_ke;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sample::{SampleKind, SourceInfo, TimestampHint};
    const VALUES: u32 = 300;
    const EVERY_MS: u64 = 10;
    /// The longest a value comes after it was put: under a third of a get's time.
    const SOON_MS: u64 = 3_000;
    for seed in 60u64..76 {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        network.keeps.store(true, SeqCst);
        let members = [1u8, 2, 3, 4].map(|id| {
            turns
                .open(&network, id, member_config(id, GROUP))
                .expect("the member joins")
        });
        turns.until("each member to list the others", || {
            members.iter().all(|m| m.group_member_zids().len() == 3)
        });
        let mut state = seed ^ 0x5eed;
        *network.fate.lock().unwrap() = Some(Box::new(move |_, _| {
            match wz_host_test_support::seeds::splitmix(&mut state) % 100 {
                0 => Fate::Lost,
                1 => Fate::Late,
                _ => Fate::Carried,
            }
        }));
        let mut node = String::new();
        AdvancedContract::default().write_zid(&[1; 4], &mut node);
        let cache = publisher_adv_ke("demo/data", &node, "7", None);
        let store = CacheStore::new(CacheConfig {
            max_samples: VALUES as usize,
            ..CacheConfig::default()
        });
        let answers = store.query_handler(|| 0);
        let answers = crate::tests::answering(&members[0], move |query, out| answers(query, out));
        for ask in [
            ListenerAsk::queryable(Locality::Remote, false, false, answers),
            ListenerAsk::token(()),
        ] {
            members[0]
                .declare_entity_on_wire(&cache, WireKey::literal(), None, ask)
                .expect("the publisher declares its cache and its token");
        }
        turns.for_ms(500);
        let clock = Arc::new(AtomicU64::new(0));
        let heard: Arc<Mutex<Vec<(u64, u32)>>> = Arc::default();
        let missed = Arc::new(AtomicU64::new(0));
        let (at, into, lost) = (clock.clone(), heard.clone(), missed.clone());
        let options = AdvancedSubscriberOptions::default()
            .with_recovery(RecoveryConfig::new().with_heartbeat())
            .with_history(HistoryConfig::new().detect_late_publishers());
        let _subscriber = EngineSubscriber::declare_with_miss_listener(
            &members[1],
            "demo/data",
            options,
            move |sample| {
                let number = sample
                    .with_view(|view| u32::from_le_bytes(view.payload[..4].try_into().unwrap()));
                into.lock().unwrap().push((at.load(SeqCst), number));
            },
            move |miss| {
                lost.fetch_add(u64::from(miss.nb()), SeqCst);
            },
        )
        .expect("the subscriber declares on the cooperative engine");
        turns.for_ms(200);
        let options = PublishOptions::put().with_locality(Locality::Remote);
        let beats = |number: u32| {
            let beat = number.to_le_bytes();
            let _ = members[0].publish_on_wire_all(&cache, &WireKey::literal(), &beat, &options);
        };
        let starts = turns.now_us() / 1_000;
        let passes = |ms: u64| {
            for _ in 0..ms / 5 {
                clock.store(turns.now_us() / 1_000 - starts, SeqCst);
                turns.turn();
            }
        };
        let mut put_at = Vec::new();
        for number in 0..VALUES {
            let source = SourceInfo::new(&[1; 4], 7, number);
            let mut payload = [0u8; 100];
            payload[..4].copy_from_slice(&number.to_le_bytes());
            store.retain(
                SampleBody::of("demo/data", &payload, SampleKind::Put),
                Some(source.view()),
                &TimestampHint::new(100 + u64::from(number), &[1; 4]).unwrap(),
            );
            put_at.push(turns.now_us() / 1_000 - starts);
            let options = options.clone().with_source_info(source);
            members[0]
                .publish_on_wire_all("demo/data", &WireKey::literal(), &payload, &options)
                .expect("a put the group carries");
            if number % 20 == 0 {
                beats(number);
            }
            passes(EVERY_MS);
        }
        for _ in 0..2 * SOON_MS / 200 {
            beats(VALUES - 1);
            passes(200);
        }
        let heard = heard.lock().unwrap();
        let numbers: Vec<u32> = heard.iter().map(|&(_, number)| number).collect();
        assert_eq!(numbers, (0..VALUES).collect::<Vec<_>>(), "seed {seed}");
        assert_eq!(missed.load(SeqCst), 0, "seed {seed}");
        let latest = heard
            .iter()
            .map(|&(at, number)| at.saturating_sub(put_at[number as usize]))
            .max();
        assert!(latest < Some(SOON_MS), "seed {seed}: {latest:?} ms late");
        for member in &members {
            SessionDrive::close(&**member);
        }
    }
}

/// A subscriber of `session` on `demo/data` with `options` in `core`, the numbers it hears, and in
/// `lost` what it counts of a history that came short.
///
/// # Safety
/// `core` and `lost` outlive `session`, whose close lets go of the column that holds the subscriber's
/// part.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[allow(clippy::type_complexity)]
unsafe fn hears_counted(
    session: &EngineHold<super::group_stack::WorldMember>,
    options: &AdvancedSubscriberOptions,
    core: &mut SubscriberCore<EngineHold<super::group_stack::WorldMember>>,
    lost: &std::sync::atomic::AtomicU64,
) -> (
    EngineSubscriber<EngineHold<super::group_stack::WorldMember>>,
    Arc<Mutex<Vec<u32>>>,
) {
    // SAFETY: the caller's, and neither place takes anything back.
    let lent = unsafe {
        LentCore::new(core.into(), |_| {}, core::ptr::null_mut()).counting_losses_in(lost.into())
    };
    let heard: Arc<Mutex<Vec<u32>>> = Arc::default();
    let into = heard.clone();
    let on_sample = move |sample: wz_ext_pubsub::advanced_subscriber::Delivery<'_>| {
        let number =
            sample.with_view(|view| u32::from_le_bytes(view.payload[..4].try_into().unwrap()));
        into.lock().unwrap().push(number);
    };
    let mut place = core::mem::MaybeUninit::uninit();
    EngineSubscriber::declare_in(
        &mut place,
        session,
        "demo/data",
        options,
        &Literal,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(on_sample)),
            scope: None,
        },
        lent,
    )
    .expect("the subscriber declares in the lent core");
    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    (unsafe { place.assume_init_read() }, heard)
}

/// How a subscriber comes to ask for the history of a publisher of a group ([`hears_a_slow_cache`]).
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "local-queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Every,
    FirstUnanswered,
    Late,
}

/// A publisher of a group whose cache gives a value of its history each so often, and its subscriber
/// ([`hears_a_slow_cache`]).
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "local-queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[derive(Clone, Copy, Debug)]
struct SlowCache {
    lease_ms: u64,
    /// The time of a get.
    timeout_ms: u64,
    /// How far apart an answer's values are, and the live ones.
    apart_ms: u64,
    /// How long of it the subscriber's process is stopped.
    late_ms: u64,
    numbered: bool,
    asked: Asked,
    recovers: bool,
    /// An answer gives the values over and over, and never ends.
    endless: bool,
    /// The cache goes on with its answer to the newest question alone.
    newest_alone: bool,
    /// The first value of an answer comes no sooner after its question than the next one after it.
    begins_late: bool,
    live: u32,
    /// The number of the first value there is, which a publisher that numbers from elsewhere than zero
    /// leaves nothing to tell by.
    first: u32,
}

/// How many values the cache of a [`SlowCache`] gives.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "local-queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
const KEPT: u32 = 10;

/// What the subscriber of `scene` hears, what it counts, as the cache stops, after it said nothing for
/// long and once one more live value came, and how often the cache was asked. Every question is answered from the first
/// value on, one asked again beside the one before it.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "local-queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
fn hears_a_slow_cache(scene: SlowCache) -> (Vec<u32>, [u64; 3], usize) {
    use super::group_stack::{member_config, Network, Turns, GROUP};
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, WireKey};
    use wz_ext_pubsub::advanced_contract::AdvancedContract;
    use wz_ext_pubsub::advanced_ke::publisher_adv_ke;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::query_sink::{AnswerParts, ReplyFrom, ReplyMeta};
    use wz_session_core::sample::{SourceInfo, TimestampHint};
    let SlowCache {
        lease_ms,
        timeout_ms,
        apart_ms,
        late_ms,
        numbered,
        asked,
        recovers,
        endless,
        newest_alone,
        begins_late,
        live,
        first,
    } = scene;
    let turns = Turns::new(60);
    let network = Arc::new(Network::default());
    network.keeps.store(true, SeqCst);
    let members = [1u8, 2].map(|id| {
        let config =
            member_config(id, GROUP).with(|config| crate::CoopConfig { lease_ms, ..config });
        turns.open(&network, id, config).expect("the member joins")
    });
    turns.until("each member to list the other", || {
        members.iter().all(|m| m.group_member_zids().len() == 1)
    });
    let kept = keeping_all(&members[0]);
    turns.for_ms(200);
    let lost = AtomicU64::new(0);
    let mut core = SubscriberCore::vacant();
    let options = AdvancedSubscriberOptions::default()
        .with_history(HistoryConfig::new().detect_late_publishers())
        .with_query_timeout(Duration::from_millis(timeout_ms));
    let options = if recovers {
        options.with_recovery(RecoveryConfig::new())
    } else {
        options
    };
    // SAFETY: both places outlive the session, closed below.
    let (subscriber, heard) = unsafe { hears_counted(&members[1], &options, &mut core, &lost) };
    turns.until("the cache to be asked", || !kept.lock().unwrap().is_empty());
    if asked == Asked::Late {
        let first = kept.lock().unwrap()[0];
        members[0].release_query(first);
        turns.for_ms(200);
        let mut node = String::new();
        AdvancedContract::default().write_zid(&[1; 4], &mut node);
        let entity = if numbered { "7" } else { "uhlc" };
        let token = publisher_adv_ke("demo/data", &node, entity, None);
        members[0]
            .declare_entity_on_wire(&token, WireKey::literal(), None, ListenerAsk::token(()))
            .expect("the publisher declares its token");
        turns.until("the late one to be asked", || {
            kept.lock().unwrap().len() > 1
        });
    }
    let stamp = |number| TimestampHint::new(100 + u64::from(number), &[1; 4]).unwrap();
    let puts = |number: u32| {
        let mut options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_timestamp(stamp(number));
        if numbered {
            options = options.with_source_info(SourceInfo::new(&[1; 4], 7, number + first));
        }
        let payload = number.to_le_bytes();
        members[0]
            .publish_on_wire_all("demo/data", &WireKey::literal(), &payload, &options)
            .expect("a put the group carries");
    };
    let mut gives = Vec::new();
    for round in 0..2 * (KEPT + live) {
        let rows = kept.lock().unwrap().clone();
        let met = gives.len();
        gives.resize(rows.len(), 0);
        let from = match rows.len() {
            asks if newest_alone => asks - 1,
            _ => usize::from(asked != Asked::Every),
        };
        // Those asked since the last round wait for the next one.
        let met = if begins_late { met } else { rows.len() };
        let answered = rows[..met].iter().zip(&mut gives).skip(from);
        for (&row, given) in answered {
            if endless || *given < KEPT {
                let number = *given % KEPT;
                let source = SourceInfo::new(&[1; 4], 7, number + first);
                let stamp = stamp(number);
                let meta = ReplyMeta::new()
                    .with_timestamp(Some(&stamp))
                    .with_source_info(numbered.then_some(&source));
                let payload = number.to_le_bytes();
                let answer = AnswerParts::keyed_meta("demo/data", &payload, meta);
                members[0]
                    .reply_query(row, "demo/data", &(&answer).into(), ReplyFrom::default())
                    .expect("a reply the group carries");
            } else if *given == KEPT {
                members[0].release_query(row);
            }
            *given += 1;
        }
        if round < live {
            puts(KEPT + round);
        }
        if late_ms != 0 {
            turns.for_ms_without(1, late_ms);
        }
        turns.for_ms(apart_ms - late_ms);
    }
    let (heard, stops) = (heard.lock().unwrap().clone(), lost.load(SeqCst));
    turns.for_ms(15 * timeout_ms);
    let silent = lost.load(SeqCst);
    puts(KEPT + live);
    turns.for_ms(200);
    let came = (heard, [stops, silent, lost.load(SeqCst)], gives.len());
    drop(subscriber);
    for member in &members {
        SessionDrive::close(&**member);
    }
    came
}

/// A cache of a group that gives a value of its history each so often, well within the time a get waits
/// for its next answer and longer than an answer is silent for before it is asked again, gives all of
/// it: each value is handed on once and in order, what is live after them, and nothing is counted.
/// Every question is answered from the first value on, one asked again beside the one before it, or the
/// first is not answered at all, or the publisher is a late one and is asked alone. Of a publisher that
/// numbers its values and of one that gives them a time alone. The CONTROL is that the answers were
/// asked for again. Turned red by an answer asked again that is waited on for no longer than one falls
/// silent in, of every publisher's history or of the late one's (`State::brought_new`).
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "local-queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_cache_that_answers_slower_than_a_silence_is_heard_to_its_end() {
    // The session's lease, the time of a get, and how far apart an answer's values are.
    let paces = [
        (10_000, 3_000, 1_200),
        (10_000, 3_000, 2_500),
        (1_000, 1_000, 400),
        (1_000, 1_000, 900),
    ];
    let ways = [Asked::Every, Asked::FirstUnanswered, Asked::Late];
    let cases = [true, false].map(|numbered| ways.map(|way| (numbered, way)));
    let mut short = Vec::new();
    for ((lease_ms, timeout_ms, apart_ms), (numbered, asked)) in paces
        .into_iter()
        .flat_map(|pace| cases.into_iter().flatten().map(move |case| (pace, case)))
    {
        let scene = SlowCache {
            lease_ms,
            timeout_ms,
            apart_ms,
            late_ms: 0,
            numbered,
            asked,
            recovers: false,
            endless: false,
            newest_alone: false,
            begins_late: false,
            live: 12,
            first: 0,
        };
        let (heard, counted, times) = hears_a_slow_cache(scene);
        let least = if asked == Asked::Late { 2 } else { 1 };
        assert!(times > least, "CONTROL: {scene:?}: asked again");
        if heard != (0..KEPT + 12).collect::<Vec<u32>>() || counted != [0; 3] {
            short.push(format!(
                "{scene:?}: asked {times}, counted {counted:?}: {heard:?}"
            ));
        }
    }
    assert!(short.is_empty(), "{}", short.join("\n"));
}

/// A cache that answers its newest question alone, from the first value on, gives all of its history,
/// however far apart its values are within a get's time, and so does one that gives the same values over
/// and over and never ends, the subscriber's process on time or late: each is heard, and what is live.
/// Nothing is counted where the answer ends, nor where it does not and the numbers of the values heard tell
/// that none is missing; where nothing numbers them the history counts one. The CONTROL is in
/// [`a_history_whose_end_was_lost_is_asked_for_again_within_its_time`], of a get as short. Turned red by
/// an answer taken for silent before a second (`State::note_asking`), or for silent again though it
/// was heard slower than that (`Silence::of_word`), each of which asks such a cache for its first value
/// again and again, by a get over while the answer asked again last has its time (`speaks_until`), by a
/// history counted of a node that owes it nothing (`FaceHeard::Untold`), and by one counted until the
/// next live value though those before it told all (`State::count_owed`).
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "local-queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_cache_that_gives_over_and_over_is_heard_whole_within_a_gets_short_time() {
    let mut short = Vec::new();
    // The time of a get, how far apart the values are, how late the subscriber runs, and the scenes of it.
    for (timeout_ms, apart_ms, late_ms, scenes, live) in [
        (1_000, 400, 0, 0..32, 24),
        (1_000, 400, 350, 0..32, 24),
        (2_000, 400, 0, 0..32, 24),
        (3_000, 1_200, 0, 0..32, 24),
        (3_000, 1_200, 1_100, 0..8, 4),
        (3_000, 2_900, 0, 0..8, 4),
        (3_000, 2_900, 0, 16..24, 4),
        (10_000, 3_000, 0, 0..8, 4),
        (10_000, 9_000, 0, 0..4, 4),
        (10_000, 9_000, 0, 16..20, 4),
    ] {
        for at in scenes.flat_map(|at| [at, at | 64, at | 128, at | 192]) {
            let is = |mark: usize| at & mark != 0;
            // One asked again before its first value comes, and that forgets what it was asked before,
            // is told from one the question was lost to by nothing: it has what is left of a get's time.
            if is(64) && !is(16) && apart_ms > 1_000 || is(128) && is(1) {
                continue;
            }
            let scene = SlowCache {
                lease_ms: 10_000,
                timeout_ms,
                apart_ms,
                late_ms,
                numbered: !is(1),
                asked: if is(2) { Asked::Late } else { Asked::Every },
                recovers: is(4),
                endless: is(8),
                newest_alone: !is(16),
                begins_late: is(64),
                live,
                first: if is(128) { 5 } else { 0 },
            };
            let (heard, counted, times) = hears_a_slow_cache(scene);
            let whole = heard == (0..KEPT + live).collect::<Vec<u32>>();
            // Nothing tells the values of a publisher that numbers none to be all there are.
            let short_by = u64::from(scene.endless && !scene.numbered);
            if !whole || counted != [0, short_by, short_by] {
                short.push(format!(
                    "{scene:?}: asked {times}, counted {counted:?}: {heard:?}"
                ));
            }
        }
    }
    assert!(short.is_empty(), "{}", short.join("\n"));
}

/// What a history of the four hundred values a publisher that numbers nothing keeps brings over a group,
/// and what is counted as lost of it: the values handed on, the count, and how often it was asked for.
/// `loses` says of each datagram sent from the subscriber's declaration on whether none hears it, and
/// `detects` whether the subscriber looks for late publishers.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
fn history_over_a_lossy_group(
    seed: u64,
    loses: impl FnMut(&[u8]) -> bool + Send + 'static,
    detects: bool,
) -> (Vec<u32>, u64, usize) {
    histories_over_a_lossy_group(seed, loses, detects, &[1], (Puts::None, GET_MS))
}

/// What a publisher of a history puts once it is asked for ([`histories_over_a_lossy_group`]).
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
enum Puts {
    None,
    /// As many values as its cache keeps, by the time it is asked again: none of those it was asked for
    /// first are kept then.
    PastItsRoom,
    /// Thirty, live and into its cache, as each of the twelve asks after the first reaches it, before it
    /// answers that.
    BeforeEach,
    /// Two hundred, live and into its cache, one each ten milliseconds from when it was asked first.
    Live,
    /// One, live and into its cache, ten milliseconds after it was asked first.
    Once,
}

/// How long a get of a history waits on its last answer, where nothing else is said of it.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
const GET_MS: u64 = 10_000;

/// [`history_over_a_lossy_group`] of a publisher in each member of `publishers`, the values of the one at
/// the place `p` numbered from `1000 * p`, and what each `puts` meanwhile.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
fn histories_over_a_lossy_group(
    seed: u64,
    mut loses: impl FnMut(&[u8]) -> bool + Send + 'static,
    detects: bool,
    publishers: &[u8],
    (puts, limit_ms): (Puts, u64),
) -> (Vec<u32>, u64, usize) {
    use super::group_stack::{member_config, Fate, Network, Turns, GROUP};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
    use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, WireKey};
    use wz_ext_pubsub::advanced_cache::{CacheConfig, CacheStore, SampleBody};
    use wz_ext_pubsub::advanced_contract::AdvancedContract;
    use wz_ext_pubsub::advanced_ke::publisher_adv_ke;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sample::{SampleKind, TimestampHint};
    let turns = Turns::new(seed);
    let network = Arc::new(Network::default());
    network.keeps.store(true, SeqCst);
    const SUBSCRIBER: u8 = 2;
    let ids = publishers.iter().copied().chain([SUBSCRIBER]);
    let members: Vec<_> = ids
        .map(|id| {
            turns
                .open(&network, id, member_config(id, GROUP))
                .expect("the member joins")
        })
        .collect();
    turns.until("each member to list the others", || {
        (members.iter()).all(|m| m.group_member_zids().len() == publishers.len())
    });
    let stamp = |id: [u8; 4], number: u32| {
        TimestampHint::new(100 + u64::from(number % 1000), &id).expect("an id of a node")
    };
    let payload = |number: u32| {
        let mut payload = [0u8; 100];
        payload[..4].copy_from_slice(&number.to_le_bytes());
        payload
    };
    let keep = move |store: &CacheStore, id, number| {
        let payload = payload(number);
        let body = SampleBody::of("demo/data", &payload, SampleKind::Put);
        store.retain(body, None, &stamp(id, number));
    };
    let put = move |its: &EngineHold<super::group_stack::WorldMember>, store: &_, id, number| {
        keep(store, id, number);
        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_timestamp(stamp(id, number));
        its.publish_on_wire_all("demo/data", &WireKey::literal(), &payload(number), &options)
            .expect("the value is put");
    };
    let asked = Arc::new(AtomicUsize::new(0));
    let mut stores = Vec::new();
    for (place, id) in publishers.iter().enumerate() {
        let id = [*id; 4];
        let mut node = String::new();
        AdvancedContract::default().write_zid(&id, &mut node);
        let cache = publisher_adv_ke("demo/data", &node, "uhlc", None);
        let store = Arc::new(CacheStore::new(CacheConfig {
            max_samples: match puts {
                Puts::BeforeEach | Puts::Live | Puts::Once => 1000,
                Puts::None | Puts::PastItsRoom => 400,
            },
            ..CacheConfig::default()
        }));
        let (kept, first) = (store.clone(), 1000 * place as u32);
        (0..400).for_each(|number| keep(&store, id, first + number));
        stores.push(store.clone());
        let (count, answers) = (asked.clone(), store.query_handler(|| 0));
        let again = std::sync::atomic::AtomicBool::new(false);
        let its = crate::EngineHold::downgrade(&members[place]);
        let answers = crate::tests::answering(&members[place], move |query, out| {
            let before = count.fetch_add(1, SeqCst) as u32;
            if again.swap(true, SeqCst) && puts == Puts::PastItsRoom {
                (400..800).for_each(|number| keep(&kept, id, first + number));
            }
            if puts == Puts::BeforeEach && (1..=12).contains(&before) {
                let its = its.upgrade().expect("the member is open");
                for number in (370 + 30 * before..).take(30) {
                    put(&its, &kept, id, number);
                }
            }
            answers(query, out)
        });
        for ask in [
            ListenerAsk::queryable(Locality::Remote, false, false, answers),
            ListenerAsk::token(()),
        ] {
            members[place]
                .declare_entity_on_wire(&cache, WireKey::literal(), None, ask)
                .expect("the publisher declares its cache and its token");
        }
    }
    turns.for_ms(500);
    *network.fate.lock().unwrap() = Some(Box::new(move |_, datagram| {
        if loses(datagram) {
            Fate::Lost
        } else {
            Fate::Carried
        }
    }));
    let lost = AtomicU64::new(0);
    let mut core = SubscriberCore::vacant();
    let history = HistoryConfig::new();
    let options = AdvancedSubscriberOptions::default().with_history(if detects {
        history.detect_late_publishers()
    } else {
        history
    });
    let options = options.with_query_timeout(std::time::Duration::from_millis(limit_ms));
    // SAFETY: both places outlive the session, closed below.
    let (subscriber, heard) =
        unsafe { hears_counted(&members[publishers.len()], &options, &mut core, &lost) };
    let live = match puts {
        Puts::Live => 400..600,
        Puts::Once => 400..401,
        Puts::None | Puts::PastItsRoom | Puts::BeforeEach => 400..400,
    };
    for number in live {
        turns.for_ms(10);
        put(&members[0], &stores[0], [publishers[0]; 4], number);
    }
    turns.for_ms(40_000);
    drop(subscriber);
    for member in &members {
        SessionDrive::close(&**member);
    }
    let heard = heard.lock().unwrap().clone();
    (heard, lost.load(SeqCst), asked.load(SeqCst))
}

/// A history of a publisher that numbers nothing, over a group that loses datagrams, is counted as one
/// that came short only where a value of it did not come: not where an answer lost what another brought,
/// however often each lost some. One that no answer brings is counted once, and the history is not asked
/// for without end. Turned red by a count of an answer that brought nothing new though what each lost
/// came by another (`State::history_told`), or by one that lacks a value taken for whole.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_history_over_a_lossy_group_is_counted_short_only_where_a_value_did_not_come() {
    let whole: Vec<u32> = (0..400).collect();
    for detects in [false, true] {
        for of_a_thousand in [0u64, 5, 10, 20, 50] {
            let mut again = 0;
            for seed in 60u64..64 {
                let run = format!("detects {detects}, loses {of_a_thousand}, seed {seed}");
                let mut state = seed ^ 0x5eed;
                let loses = move |_: &[u8]| {
                    wz_host_test_support::seeds::splitmix(&mut state) % 1000 < of_a_thousand
                };
                let (heard, lost, asked) = history_over_a_lossy_group(seed, loses, detects);
                assert_eq!((heard == whole, lost), (true, 0), "{run}: asked {asked}");
                again += asked - 1;
            }
            assert_eq!(
                again != 0,
                of_a_thousand != 0,
                "CONTROL: an answer lacked some"
            );
        }
        // The value 200 and the padding behind it.
        let its = |sent: &[u8]| {
            sent.windows(12)
                .any(|at| at == [200, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
        };
        let (heard, lost, asked) = history_over_a_lossy_group(60, its, detects);
        assert!(
            !heard.contains(&200) && heard.len() > 300,
            "{} heard",
            heard.len()
        );
        assert_eq!(lost, 1, "detects {detects}: asked {asked}");
        assert!(asked < 10, "detects {detects}: asked {asked}");
    }
}

/// A socket that is full loses what it has no room for at the same place of each answer. What that
/// leaves out is asked for from there on, so a history that came whole in parts counts none: where one
/// value came once, behind what was lost, and each later answer loses that one, and where each loses all
/// that is past its first few datagrams but the end. Turned red by a history asked for again from its
/// first value each time (`State::asks_from`), which brings no more than the answer before did.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_history_is_asked_for_again_from_where_its_answers_lost_some() {
    let whole: Vec<u32> = (0..400).collect();
    let past_the_first: fn(usize, usize) -> bool = |_, place| place > 5;
    let one_and_then_the_next: fn(usize, usize) -> bool =
        |answer, place| place == if answer == 1 { 4 } else { 5 };
    for (scene, loses_at) in [
        ("the next each time", one_and_then_the_next),
        ("all past the first", past_the_first),
    ] {
        for detects in [false, true] {
            let (mut answer, mut place) = (0, 0);
            let loses = move |sent: &[u8]| {
                if sent.windows(6).any(|at| at == b"_anyke") {
                    (answer, place) = (answer + 1, 0);
                }
                // The end of an answer comes: a datagram of no value.
                if sent.len() < 100 {
                    return false;
                }
                place += 1;
                loses_at(answer, place)
            };
            let (heard, lost, asked) = history_over_a_lossy_group(60, loses, detects);
            assert_eq!(
                (heard == whole, lost),
                (true, 0),
                "{scene}, detects {detects}: {} heard, asked {asked}",
                heard.len()
            );
        }
    }
}

/// A history whose cache let go of what a first answer lost is counted as one that came short: what the
/// cache answers with begins past what came, joins nothing, and says nothing of what lay between. Turned
/// red by the first sample of an answer taken for the one behind the last that came.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_history_its_cache_let_go_of_before_it_was_asked_again_is_counted_short() {
    for detects in [false, true] {
        let (mut answer, mut place) = (0, 0);
        let loses = move |sent: &[u8]| {
            if sent.windows(6).any(|at| at == b"_anyke") {
                (answer, place) = (answer + 1, 0);
            }
            place += usize::from(sent.len() >= 100);
            answer == 1 && sent.len() >= 100 && place > 5
        };
        let (heard, lost, asked) =
            histories_over_a_lossy_group(60, loses, detects, &[1], (Puts::PastItsRoom, GET_MS));
        let first = heard.iter().take_while(|value| **value < 400).count();
        assert!(first < 400, "CONTROL: {first} of the first came");
        assert_eq!(heard[first..], (400..800).collect::<Vec<u32>>());
        assert_eq!(lost, 1, "detects {detects}: asked {asked}");
        assert!(asked < 10, "detects {detects}: asked {asked}");
    }
}

/// The number of the first value the frame `sent` carries of [`histories_over_a_lossy_group`]'s: behind the
/// length of its payload, with the padding after it.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
fn value_in(sent: &[u8]) -> Option<u32> {
    let at = sent
        .windows(13)
        .find(|at| at[0] == 100 && at[5..] == [0; 8])?;
    let number = u32::from_le_bytes(at[1..5].try_into().unwrap());
    (number < 2000).then_some(number)
}

/// What a socket loses that has room for the first `room` datagrams of each answer, and loses
/// `of_a_thousand` of a thousand past those.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
fn past_the_room(
    seed: u64,
    room: usize,
    of_a_thousand: u64,
) -> impl FnMut(&[u8]) -> bool + Send + 'static {
    let (mut state, mut place) = (seed ^ 0x5eed, 0);
    move |sent: &[u8]| {
        if sent.windows(6).any(|at| at == b"_anyke") {
            place = 0;
            return false;
        }
        place += 1;
        let lost = wz_host_test_support::seeds::splitmix(&mut state) % 1000 < of_a_thousand;
        place > room && lost
    }
}

/// A history whose first answer lost all past its first values, its end with them, comes whole before the
/// values put live since, and counts none: its publisher keeps it still, and it is asked for the rest once
/// the answer fell silent, a second after its last word, or as the get's time is over where that is no
/// longer. Turned red by a get given up as its time is over, after which what is live goes on and the rest
/// never comes.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_history_whose_end_was_lost_is_asked_for_again_within_its_time() {
    let all: Vec<u32> = (0..600).collect();
    for detects in [false, true] {
        let (mut answer, mut is_past_the_last) = (0, false);
        let loses = move |sent: &[u8]| {
            if sent.windows(6).any(|at| at == b"_anyke") {
                answer += 1;
                return false;
            }
            let value = value_in(sent);
            let ends = core::mem::replace(&mut is_past_the_last, value == Some(399));
            answer == 1 && (ends || value.is_some_and(|value| (184..400).contains(&value)))
        };
        let (heard, lost, asked) =
            histories_over_a_lossy_group(60, loses, detects, &[1], (Puts::Live, 1_000));
        let run = format!("detects {detects}: {} heard, asked {asked}", heard.len());
        assert_eq!((heard == all, lost), (true, 0), "{run}");
        assert_eq!(asked, 2, "{run}");
    }
}

/// Each answer of a history is lost past the room of a socket, now one end of them and now another: what
/// each brought has the rest asked for again, with the time a get has anew, and a silence is waited for no
/// longer for how often the history was asked and answered. Turned red by a history given up as its time
/// is over though its last answer brought some of it, and by a silence doubled for each answer heard.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_history_that_comes_on_is_asked_for_until_it_is_whole() {
    let whole: Vec<u32> = (0..400).collect();
    let mut wrong = Vec::new();
    for (limit_ms, room, seeds) in [
        (GET_MS, 40, [63u64, 79, 84, 88]),
        (1_000, 40, [60, 67, 68, 74]),
        (1_000, 92, [60, 61, 62, 63]),
    ] {
        for detects in [false, true] {
            for seed in seeds {
                let loses = past_the_room(seed, room, 250);
                let puts = (Puts::None, limit_ms);
                let (heard, lost, asked) =
                    histories_over_a_lossy_group(seed, loses, detects, &[1], puts);
                if (heard == whole, lost) != (true, 0) {
                    wrong.push(format!(
                        "{limit_ms} ms, room {room}, detects {detects}, seed {seed}: {} heard, {lost} counted, asked {asked}",
                        heard.len()
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A live value waits for all that was kept before it, however many answers that takes, as long as each
/// brings some of it: of each answer a socket has room for the first datagrams alone, so the last of it
/// comes long after ten gets' times, and none is counted. Turned red by a live value let go ahead of the
/// rest ten gets' times after it came (`SourceState::BRINGS_OLDER`).
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_live_value_waits_for_a_history_as_long_as_each_answer_brings_some_of_it() {
    const LIMIT_MS: u64 = 1_000;
    let whole: Vec<u32> = (0..=400).collect();
    for detects in [false, true] {
        for room in [14, 20, 26] {
            // Whether the one live value went by, which its socket has room for.
            let (mut place, mut is_past) = (0, false);
            let loses = move |sent: &[u8]| {
                if sent.windows(6).any(|at| at == b"_anyke") {
                    place = 0;
                    return false;
                }
                let is_live =
                    !is_past && sent.windows(8).any(|at| at == [144, 1, 0, 0, 0, 0, 0, 0]);
                is_past |= is_live;
                place += 1;
                place > room && !is_live
            };
            let puts = (Puts::Once, LIMIT_MS);
            let (heard, lost, asked) = histories_over_a_lossy_group(60, loses, detects, &[1], puts);
            let run = format!("room {room}, detects {detects}: asked {asked}");
            assert!(asked > 12, "CONTROL: {run}");
            assert_eq!((heard, lost), (whole.clone(), 0), "{run}");
        }
    }
}

/// Of a history over a group that loses one datagram in ten, or two or three, every value comes, and none
/// is counted: that nothing lies between two of them takes one answer that loses neither, which a few in
/// turn may not be. Turned red by a history given up at the third answer in turn that says nothing new.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_history_over_a_heavily_lossy_group_counts_none_that_came() {
    let whole: Vec<u32> = (0..400).collect();
    let mut wrong = Vec::new();
    for (of_a_thousand, seeds) in [
        (100, [64u64, 67, 68, 69]),
        (200, [82, 83, 84, 85]),
        (300, [73, 74, 78, 79]),
    ] {
        for detects in [false, true] {
            for seed in seeds {
                let loses = past_the_room(seed, 0, of_a_thousand);
                let (heard, lost, asked) = history_over_a_lossy_group(seed, loses, detects);
                if (heard == whole, lost) != (true, 0) {
                    wrong.push(format!(
                        "{of_a_thousand} of 1000, detects {detects}, seed {seed}: {} heard, {lost} counted, asked {asked}",
                        heard.len()
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Two publishers of one key, neither numbering its values: what a full socket lost of either's history is
/// asked for again until both came whole, and counts none. Where nothing of one's ever comes, one is
/// counted. Turned red by a history asked again from a sample of one publisher that another's cache leaves
/// its own out by, by one publisher's whole history taken for the other's, and by a publisher told gone as
/// its answer on every key ends ahead of the one on its own (`Groups::ask_returned`).
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn the_histories_of_two_publishers_of_one_key_come_whole_or_are_counted_short() {
    let of = |place: u32| (1000 * place..1000 * place + 400).collect::<Vec<u32>>();
    for detects in [false, true] {
        // Of the socket of the one that asks, or of each publisher's way to it.
        for shared in [true, false] {
            let mut places = [0; 2];
            let past_the_first = move |sent: &[u8]| {
                if sent.windows(6).any(|at| at == b"_anyke") {
                    places = [0; 2];
                }
                if sent.len() < 100 {
                    return false;
                }
                let of_the_other = value_in(sent).is_some_and(|number| number >= 1000);
                let place = &mut places[usize::from(of_the_other && !shared)];
                *place += 1;
                *place > 5
            };
            let (mut heard, lost, asked) = histories_over_a_lossy_group(
                60,
                past_the_first,
                detects,
                &[1, 3],
                (Puts::None, GET_MS),
            );
            heard.sort_unstable();
            let whole = heard == [of(0), of(1)].concat();
            let run = format!(
                "detects {detects}, shared {shared}: {} heard, asked {asked}",
                heard.len()
            );
            assert_eq!((whole, lost), (true, 0), "{run}");
        }
        for silent in [0u32, 1] {
            let its = move |sent: &[u8]| value_in(sent).is_some_and(|value| value / 1000 == silent);
            let (heard, lost, asked) =
                histories_over_a_lossy_group(60, its, detects, &[1, 3], (Puts::None, GET_MS));
            assert_eq!(heard, of(1 - silent), "detects {detects}, silent {silent}");
            assert_eq!(lost, 1, "detects {detects}, silent {silent}: asked {asked}");
        }
    }
}

/// The histories of several publishers of one key that number nothing, over a group that loses some of
/// every member's datagrams: what comes whole counts none, and what does not counts one. A loss of one
/// publisher's answer says nothing of another's, nor does one whose node answered whole at once leave the
/// others' in doubt. Turned red by a loss taken for every member's, after which the next value of each is
/// never known to be its neighbour's, or by what went on before the others taken for what is not known.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_loss_of_one_publishers_history_is_not_counted_of_anothers() {
    let mut wrong = Vec::new();
    // The seeds past the first are where one node's whole answer came before another's.
    let cells: [(&[u8], u64, &[u64]); 5] = [
        (&[1, 3], 5, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (&[1, 3], 10, &[0, 1, 2, 3, 4, 5, 6, 7, 21]),
        (&[1, 3, 4, 5], 1, &[15]),
        (&[1, 3, 4, 5], 5, &[0, 1, 2, 3, 4, 5, 6, 7, 12, 26]),
        (&[1, 3, 4, 5], 10, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23]),
    ];
    for (publishers, of_a_thousand, seeds) in cells {
        for &seed in seeds {
            let mut state = seed ^ 0x5eed;
            let loses = move |_: &[u8]| {
                wz_host_test_support::seeds::splitmix(&mut state) % 1000 < of_a_thousand
            };
            let (heard, lost, asked) =
                histories_over_a_lossy_group(seed, loses, false, publishers, (Puts::None, GET_MS));
            let whole = heard.len() == 400 * publishers.len();
            if lost != u64::from(!whole) {
                wrong.push(format!(
                    "{} publishers, {of_a_thousand} of 1000, seed {seed}: {} heard, {lost} counted, asked {asked}",
                    publishers.len(),
                    heard.len()
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// As many publishers of one key as a get names samples of, and more: each value that comes is handed on,
/// and none that does not come is silent, whether a group loses some of their answers or a full socket all
/// that is past its room. What a group lost is told of the publisher that sent it, so where all came none is
/// counted; one may be where the last answers of a full socket, or one of several histories out at once,
/// lost some again. Turned red by one of them left out of what is counted, by a value lost for one the get
/// has no room to name, or by a loss told of every publisher.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn the_histories_of_many_publishers_never_come_short_silently() {
    for detects in [false, true] {
        for publishers in [&[1u8, 3, 4, 5][..], &[1, 3, 4, 5, 6, 7]] {
            for full in [false, true] {
                let (mut state, mut place) = (0x5eed, 0);
                let loses = move |sent: &[u8]| {
                    if sent.windows(6).any(|at| at == b"_anyke") {
                        place = 0;
                    }
                    place += usize::from(sent.len() >= 100);
                    let chance = wz_host_test_support::seeds::splitmix(&mut state) % 1000 < 10;
                    if full {
                        sent.len() >= 100 && place > 30
                    } else {
                        chance
                    }
                };
                let (mut heard, lost, asked) = histories_over_a_lossy_group(
                    60,
                    loses,
                    detects,
                    publishers,
                    (Puts::None, GET_MS),
                );
                heard.sort_unstable();
                let all =
                    (0..publishers.len() as u32).flat_map(|place| 1000 * place..1000 * place + 400);
                let whole = heard.iter().copied().eq(all);
                let run = format!(
                    "detects {detects}, {} publishers, full {full}: {} heard, asked {asked}",
                    publishers.len(),
                    heard.len()
                );
                assert!(whole || full, "{run}");
                let estimates = full || detects;
                assert!(
                    lost == u64::from(!whole) || estimates && lost == 1,
                    "{run}: {lost}"
                );
            }
        }
    }
}

/// A publisher puts on while its history is asked for, and each answer of its cache comes in bursts whose
/// last value a socket has no room for: each answer from the start loses the same ones, one of them a
/// value that came live and so is held, and what follows that one comes behind a loss every time. All of
/// it is handed on and none is counted. Turned red by a history asked for again from its start, which
/// never says that the two are neighbours.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_history_put_on_to_while_it_is_asked_for_counts_none_that_came_live() {
    const BURST: usize = 25;
    for detects in [false, true] {
        let (mut answer, mut place) = (0, 0);
        let loses = move |sent: &[u8]| {
            if sent.windows(6).any(|at| at == b"_anyke") {
                (answer, place) = (answer + 1, 0);
            }
            // A value of an answer names the get, so it is longer than one put.
            let reply =
                sent.len() >= 100 && sent.get(sent_id_at(sent)).is_some_and(|id| id & 31 == 27);
            place += usize::from(reply);
            // Of the first four hundred each burst loses its last in one answer and not in the next.
            let spared = place <= 400 && (answer + place / BURST).is_multiple_of(2);
            reply && place % BURST == 0 && !spared
        };
        let (heard, lost, asked) =
            histories_over_a_lossy_group(60, loses, detects, &[1], (Puts::BeforeEach, GET_MS));
        let run = format!("detects {detects}: {} heard, asked {asked}", heard.len());
        assert!(asked > 1 && heard.len() > 425, "CONTROL: {run}");
        assert!(heard.iter().copied().eq(0..heard.len() as u32), "{run}");
        assert_eq!(lost, 0, "{run}");
    }
}

/// Where the header of the first message of the frame `sent` is, behind the frame's own and its number.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
fn sent_id_at(sent: &[u8]) -> usize {
    2 + (sent.iter().skip(1))
        .take_while(|byte| **byte & 0x80 != 0)
        .count()
}

/// A history that came whole in parts counts none though the last of its answers lost its end: an answer
/// before that was heard to its end, with nothing lost past the last value. Turned red by a get out of
/// its time counted whatever came (`CameOf::Whole`).
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "advanced",
    feature = "queryable",
    feature = "liveliness",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
#[test]
fn a_history_that_came_whole_counts_none_where_its_last_answer_lost_its_end() {
    let whole: Vec<u32> = (0..400).collect();
    for detects in [false, true] {
        for lost_first in [0usize, 4] {
            let (mut answer, mut place, mut ended) = (0, 0, false);
            let loses = move |sent: &[u8]| {
                if sent.windows(6).any(|at| at == b"_anyke") {
                    (answer, place, ended) = (answer + 1, 0, false);
                }
                if sent.len() >= 100 {
                    place += 1;
                    return answer == 1 && place == lost_first;
                }
                // The first datagram behind the values that is no longer than an end.
                let end = place != 0 && !ended && sent.len() < 24;
                ended |= end;
                end && (answer > 1 || lost_first == 0)
            };
            let (heard, lost, asked) = history_over_a_lossy_group(60, loses, detects);
            let run = format!("detects {detects}, lost first {lost_first}: asked {asked}");
            assert_eq!(heard.len(), whole.len(), "{run}");
            // Where no answer's end came nothing says that the last value is the last.
            assert_eq!(lost, u64::from(lost_first == 0), "{run}");
        }
    }
}

/// A value whose datagram its own sender's stack refuses is brought back to a subscriber of its
/// numbered publisher, in its place and once, whichever end of the `udp/` link sends, and the sender
/// counts one frame and one message lost for each: the frame took no number of the link's, so the
/// link's own numbers tell the peer of no gap, and the publisher's numbers alone do. The CONTROL is
/// that each refusal met a datagram. Turned red by a recovery that waits for the link to tell of the
/// gap, by a publisher's number given back with its frame's, or by a refused frame counted as it is
/// refused and again as its number is not taken (`PlaceState::left`).
#[cfg(all(
    feature = "advanced",
    feature = "listen",
    feature = "push",
    feature = "queryable",
    feature = "threads",
    feature = "udp-listen"
))]
#[test]
fn a_value_its_own_stack_refuses_is_brought_back_by_its_publishers_number() {
    use super::listen::{world_client, world_listening_on};
    use super::sim::{host, SESSION_HOST};
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    use wz_capi_port::{ListenerAsk, WireKey};
    use wz_ext_pubsub::advanced_cache::{CacheConfig, CacheStore, SampleBody};
    use wz_ext_pubsub::advanced_contract::AdvancedContract;
    use wz_ext_pubsub::advanced_ke::publisher_adv_ke;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sample::{SampleKind, SourceInfo, TimestampHint};
    const PUBLISHER: [u8; 4] = [7; 4];
    /// EPERM and EMSGSIZE, as Linux numbers them, by the value whose datagram meets each: a socket
    /// that says it has no room would have the put offer the datagram again within its wait.
    const REFUSED: [(u8, i32); 2] = [(1, 1), (3, 90)];
    const VALUES: [u8; 5] = [0, 1, 2, 3, 4];

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening_on(&sim, SESSION_HOST, |config| {
            config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
        });
        let client = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the listener to hold the face", || listener.faces_up() == 1);
        for (from, sender, hears) in [
            (host(3), &client, &listener),
            (SESSION_HOST, &listener, &client),
        ] {
            let store = CacheStore::new(CacheConfig {
                max_samples: VALUES.len(),
                ..CacheConfig::default()
            });
            let answers = store.query_handler(|| 0);
            let answers =
                crate::tests::answering(sender.holder(), move |query, out| answers(query, out));
            let mut node = String::new();
            AdvancedContract::default().write_zid(&PUBLISHER, &mut node);
            sender
                .declare_entity_on_wire(
                    &publisher_adv_ke("demo/data", &node, "7", None),
                    WireKey::literal(),
                    None,
                    ListenerAsk::queryable(Locality::Remote, false, false, answers),
                )
                .expect("the publisher declares its cache");
            let heard: Delivered = Arc::default();
            let missed = Arc::new(AtomicU32::new(0));
            let (into, lost) = (heard.clone(), missed.clone());
            let _subscriber = EngineSubscriber::declare_with_miss_listener(
                hears.holder(),
                "demo/data",
                AdvancedSubscriberOptions::default().with_recovery(RecoveryConfig::new()),
                move |sample| {
                    into.lock()
                        .unwrap()
                        .push(sample.with_view(|view| view.payload[0]));
                },
                move |miss| {
                    lost.fetch_add(miss.nb(), SeqCst);
                },
            )
            .expect("the subscriber declares on the cooperative engine");
            sim.turns_to_rest();
            for value in VALUES {
                let number = u32::from(value);
                let source = SourceInfo::new(&PUBLISHER, 7, number);
                store.retain(
                    SampleBody::of("demo/data", &[value], SampleKind::Put),
                    Some(source.view()),
                    &TimestampHint::new(100 + u64::from(number), &PUBLISHER).expect("a short zid"),
                );
                let refused = REFUSED.iter().find(|(at, _)| *at == value);
                if let Some((_, errno)) = refused {
                    sim.refuse_next_datagram_of(from, 0, *errno);
                }
                let options = PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_source_info(source);
                let told = sender.publish_on_wire_all(
                    "demo/data",
                    &WireKey::literal(),
                    &[value],
                    &options,
                );
                assert!(
                    refused.is_some() || told.is_ok(),
                    "seed {seed}: the put of {value}: {told:?}"
                );
                assert!(
                    !sim.owes_a_refusal(from),
                    "CONTROL: the put of {value} met the refusal"
                );
                let expected = if refused.is_some() { value } else { value + 1 };
                sim.turns_with_time(10, "each value put before to be heard", || {
                    heard.lock().unwrap().len() >= usize::from(expected)
                });
            }
            sim.turns_to_rest();
            assert_eq!(*heard.lock().unwrap(), VALUES, "seed {seed}: from {from}");
            assert_eq!(missed.load(SeqCst), 0, "seed {seed}: from {from}");
            #[cfg(feature = "link-facts")]
            assert_eq!(
                sender.face_link_facts_at(0).map(|(_, _, facts)| (
                    facts.frames_lost_this_life,
                    facts.messages_lost_this_life
                )),
                Some((Some(2), Some(2))),
                "seed {seed}: from {from}: each refused put is counted once"
            );
        }
        assert_eq!((client.faces_up(), listener.faces_up()), (1, 1));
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
                    "this build holds no advanced subscriber"
                ))
            ),
            "the declaration is refused by name: {:?}",
            declared.as_ref().err()
        );
    });
}
