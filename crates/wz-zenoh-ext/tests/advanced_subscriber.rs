//
// Copyright (c) 2022 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-ext 1.10.2, file
// src/advanced_subscriber.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a
// partial derivative and a modified one: what is here are this crate's own tests of that file's
// names and of the behaviour it documents; none of them is upstream's.

//! An advanced subscriber of this crate against a second session over a loopback link: the
//! history it is handed late, a gap in a source's numbers told to its miss listener or recovered
//! from the publisher's cache, the publishers it detects, its own token, and the declarations it
//! refuses. A gap is made by plain puts that carry a source's numbers, as a lost sample leaves one.

#![cfg(feature = "unstable")]

use std::time::{Duration, Instant};

use wz_runtime_tokio_test_support::unbound_unautoselected;
use zenoh::{
    handlers::FifoChannelHandler,
    pubsub::SubscriberUndeclaration,
    query::{ConsolidationMode, ReplyKeyExpr},
    sample::{Sample, SourceInfo},
    session::EntityGlobalId,
    Config, Session, Wait,
};
use zenoh_ext::{
    AdvancedPublisherBuilderExt, AdvancedSubscriberBuilderExt, CacheConfig, HistoryConfig,
    MissDetectionConfig, RecoveryConfig,
};

/// A peer that looks for nobody, listening on `listen` or dialling `connect`, with a node clock
/// when `stamping` says so.
fn peer(listen: Option<u16>, connect: Option<u16>, stamping: bool) -> Session {
    let endpoints = |port: Option<u16>| {
        port.map(|port| format!("\"tcp/127.0.0.1:{port}\""))
            .unwrap_or_default()
    };
    let config = Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{}] }},
              connect: {{ endpoints: [{}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              timestamping: {{ enabled: {stamping} }} }}"#,
        endpoints(listen),
        endpoints(connect),
    ))
    .expect("a configuration zenoh reads");
    zenoh::open(config).wait().expect("the peer opens")
}

/// Two peers on one link: the first stamps and listens, the second dials it.
fn pair() -> (Session, Session) {
    let port = unbound_unautoselected();
    let writer = peer(Some(port), None, true);
    let reader = peer(None, Some(port), false);
    (writer, reader)
}

/// What `probe` answers once it answers `Some`, asked until it does or ten seconds passed: the
/// link and the declarations reach the other side in their own time.
fn until<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(Instant::now() < deadline, "{what} never came");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn text(sample: &Sample) -> String {
    sample.payload().try_to_string().expect("text").into_owned()
}

/// The next sample `samples` is handed, within five seconds.
fn next(samples: &FifoChannelHandler<Sample>) -> Sample {
    samples
        .recv_timeout(Duration::from_secs(5))
        .expect("the subscriber stands")
        .expect("a sample arrives")
}

/// A plain put of `payload` on `key` from `writer` that carries number `sn` of `source`, as a
/// numbered publisher's sample does.
fn numbered(writer: &Session, key: &str, source: EntityGlobalId, sn: u32, payload: &str) {
    writer
        .put(key, payload)
        .source_info(SourceInfo::new(source, sn))
        .wait()
        .expect("put");
}

/// Number 0 of `source`, put until `samples` is handed it: the subscription reaches the writer in
/// its own time, and the copies of a number already handed on are dropped.
fn first_of(
    writer: &Session,
    key: &str,
    source: EntityGlobalId,
    samples: &FifoChannelHandler<Sample>,
) {
    until("the first sample of the source", || {
        numbered(writer, key, source, 0, "0");
        samples
            .recv_timeout(Duration::from_millis(100))
            .expect("the subscriber stands")
    });
}

/// The samples the cache of a publisher on `key` answers a get from `reader` with.
fn cached(reader: &Session, key: &str) -> usize {
    reader
        .get(format!("{key}/@adv/**"))
        .consolidation(ConsolidationMode::None)
        .accept_replies(ReplyKeyExpr::Any)
        .timeout(Duration::from_secs(2))
        .wait()
        .expect("the get is sent")
        .iter()
        .filter(|reply| reply.result().is_ok())
        .count()
}

#[test]
fn a_late_subscriber_is_handed_the_publishers_history_in_order() {
    let (writer, reader) = pair();
    let key = "zext/sub/history";
    let publisher = writer
        .declare_publisher(key)
        .cache(CacheConfig::default().max_samples(3))
        .sample_miss_detection(MissDetectionConfig::default())
        .wait()
        .expect("a numbered publisher with a cache is declared");
    for n in 0..4 {
        publisher.put(n.to_string()).wait().expect("put");
    }
    // The cache answers the reader once the link and the queryable reached it.
    until("the cache's three samples", || {
        (cached(&reader, key) == 3).then_some(())
    });
    let subscriber = reader
        .declare_subscriber(key)
        .history(HistoryConfig::default())
        .wait()
        .expect("a subscriber with history is declared");
    let handed: Vec<String> = (0..3).map(|_| text(&next(&subscriber))).collect();
    assert_eq!(handed, ["1", "2", "3"]);
    assert_eq!(subscriber.id().zid(), reader.zid());
    assert_eq!(subscriber.key_expr().as_str(), key);
}

#[test]
fn a_gap_in_a_sources_numbers_is_told_to_the_miss_listener() {
    let (writer, reader) = pair();
    let key = "zext/sub/miss";
    let subscriber = reader
        .declare_subscriber(key)
        .advanced()
        .wait()
        .expect("an advanced subscriber is declared");
    let misses = subscriber
        .sample_miss_listener()
        .wait()
        .expect("a miss listener is declared");
    let source = EntityGlobalId::new(writer.zid(), 7);
    first_of(&writer, key, source, &subscriber);
    while subscriber
        .try_recv()
        .expect("the subscriber stands")
        .is_some()
    {}
    numbered(&writer, key, source, 2, "2");
    assert_eq!(
        text(&next(&subscriber)),
        "2",
        "a subscriber that does not recover hands on past the hole"
    );
    let miss = misses
        .recv_timeout(Duration::from_secs(5))
        .expect("the listener stands")
        .expect("the miss is told");
    assert_eq!(miss.source(), source);
    assert_eq!(miss.nb(), 1);
    misses
        .undeclare()
        .wait()
        .expect("the listener is undeclared");
}

#[test]
fn a_gap_is_recovered_from_the_publishers_cache_and_handed_on_in_order() {
    let (writer, reader) = pair();
    let key = "zext/sub/recovered";
    let publisher = writer
        .declare_publisher(key)
        .cache(CacheConfig::default().max_samples(10))
        .sample_miss_detection(MissDetectionConfig::default())
        .wait()
        .expect("a numbered publisher with a cache is declared");
    for n in 0..3 {
        publisher.put(n.to_string()).wait().expect("put");
    }
    until("the cache's three samples", || {
        (cached(&reader, key) == 3).then_some(())
    });
    let subscriber = reader
        .declare_subscriber(key)
        .recovery(RecoveryConfig::default())
        .query_timeout(Duration::from_secs(2))
        .wait()
        .expect("a recovering subscriber is declared");
    let misses = subscriber
        .sample_miss_listener()
        .wait()
        .expect("a miss listener is declared");
    first_of(&writer, key, publisher.id(), &subscriber);
    while subscriber
        .try_recv()
        .expect("the subscriber stands")
        .is_some()
    {}
    numbered(&writer, key, publisher.id(), 2, "2");
    let handed: Vec<String> = (0..2).map(|_| text(&next(&subscriber))).collect();
    assert_eq!(
        handed,
        ["1", "2"],
        "the hole is filled from the cache before what followed it"
    );
    assert!(
        misses.try_recv().expect("the listener stands").is_none(),
        "a recovered hole is no miss"
    );
}

#[test]
fn a_detectable_publisher_is_seen_by_the_subscribers_detection() {
    let (writer, reader) = pair();
    let key = "zext/sub/detect";
    let publisher = writer
        .declare_publisher(key)
        .sample_miss_detection(MissDetectionConfig::default())
        .publisher_detection()
        .wait()
        .expect("a detectable publisher is declared");
    let subscriber = reader
        .declare_subscriber(key)
        .advanced()
        .wait()
        .expect("an advanced subscriber is declared");
    let detected = subscriber
        .detect_publishers()
        .history(true)
        .wait()
        .expect("the detection is declared");
    let token = detected
        .recv_timeout(Duration::from_secs(10))
        .expect("the detection stands")
        .expect("the publisher's token is told");
    assert_eq!(
        token.key_expr().as_str(),
        format!("{key}/@adv/pub/{}/{}/_", writer.zid(), publisher.id().eid())
    );
}

#[test]
fn a_detectable_subscriber_holds_its_token_until_it_is_undeclared() {
    let (writer, reader) = pair();
    let key = "zext/sub/token";
    let subscriber = reader
        .declare_subscriber(key)
        .subscriber_detection()
        .wait()
        .expect("a detectable subscriber is declared");
    let expected = format!(
        "{key}/@adv/sub/{}/{}/_",
        reader.zid(),
        subscriber.id().eid()
    );
    let tokens = || -> Vec<String> {
        writer
            .liveliness()
            .get(format!("{key}/@adv/**"))
            .timeout(Duration::from_secs(2))
            .wait()
            .expect("the get is sent")
            .iter()
            .filter_map(|reply| reply.into_result().ok())
            .map(|sample| sample.key_expr().as_str().to_owned())
            .collect()
    };
    let found = until("the subscriber's token", || {
        let found = tokens();
        (!found.is_empty()).then_some(found)
    });
    assert_eq!(found, [expected]);
    // Upstream's type, the plain subscriber's undeclaration.
    let undeclaration: SubscriberUndeclaration<()> = subscriber.undeclare();
    undeclaration.wait_callbacks().wait().expect("undeclare");
    until("the token's retraction", || {
        tokens().is_empty().then_some(())
    });
}

/// How many `@adv` tokens under `key` a liveliness get of `session` is answered with.
fn tokens_under(session: &Session, key: &str) -> usize {
    session
        .liveliness()
        .get(format!("{key}/@adv/**"))
        .timeout(Duration::from_secs(2))
        .wait()
        .expect("the get is sent")
        .iter()
        .filter(|reply| reply.result().is_ok())
        .count()
}

#[test]
fn an_undeclaration_dropped_unresolved_still_retracts_the_subscriber() {
    let (writer, reader) = pair();
    let key = "zext/sub/dropped";
    let subscriber = reader
        .declare_subscriber(key)
        .subscriber_detection()
        .wait()
        .expect("a detectable subscriber is declared");
    until("the subscriber's token", || {
        (tokens_under(&writer, key) == 1).then_some(())
    });
    drop(subscriber.undeclare());
    until("the token's retraction", || {
        (tokens_under(&writer, key) == 0).then_some(())
    });
}

#[test]
fn a_dropped_subscriber_retracts_and_one_in_the_background_stands() {
    let (writer, reader) = pair();
    let dropped = "zext/sub/let-go";
    let subscriber = reader
        .declare_subscriber(dropped)
        .subscriber_detection()
        .wait()
        .expect("a detectable subscriber is declared");
    until("the subscriber's token", || {
        (tokens_under(&writer, dropped) == 1).then_some(())
    });
    drop(subscriber);
    until("the token's retraction", || {
        (tokens_under(&writer, dropped) == 0).then_some(())
    });

    let standing = "zext/sub/background";
    reader
        .declare_subscriber(standing)
        .subscriber_detection()
        .callback(|_| {})
        .background()
        .wait()
        .expect("a subscriber in the background is declared");
    until("the background subscriber's token", || {
        (tokens_under(&writer, standing) == 1).then_some(())
    });
    // Its handle went with the declaration; what it declared stands while the session does.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(tokens_under(&writer, standing), 1);
}

#[test]
fn a_zero_bound_and_a_closed_session_are_refused() {
    // A session of the cooperative engine opens with an endpoint, so a lone one listens.
    let session = peer(Some(0), None, false);
    let error = session
        .declare_subscriber("zext/sub/zero")
        .history(HistoryConfig::default().max_samples(0))
        .wait()
        .expect_err("a depth of zero is refused");
    assert!(
        error
            .to_string()
            .starts_with("max_samples must not be zero"),
        "{error}"
    );
    session.close().wait().expect("closes");
    assert!(session
        .declare_subscriber("zext/sub/closed")
        .advanced()
        .wait()
        .is_err());
}
