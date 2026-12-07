//
// Copyright (c) 2023 ZettaScale Technology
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
// src/advanced_publisher.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of that file's names and
// of the behaviour it documents; none of them is upstream's.

//! An advanced publisher of this crate against a second session over a loopback link: what its
//! cache answers a get with, the token that says it is there, and the declarations it refuses.

#![cfg(feature = "unstable")]

use std::time::{Duration, Instant};

use wz_runtime_tokio_test_support::unbound_unautoselected;
use zenoh::{
    query::{ConsolidationMode, ReplyKeyExpr},
    sample::Sample,
    time::{Timestamp, TimestampId, NTP64},
    Config, Session, Wait,
};
use zenoh_ext::{AdvancedPublisherBuilderExt, CacheConfig, MissDetectionConfig};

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

/// The samples the cache of a publisher on `key` answers a get from `reader` with, in the order
/// they came.
fn cached(reader: &Session, key: &str) -> Vec<Sample> {
    reader
        .get(format!("{key}/@adv/**"))
        .consolidation(ConsolidationMode::None)
        .accept_replies(ReplyKeyExpr::Any)
        .timeout(Duration::from_secs(2))
        .wait()
        .expect("the get is sent")
        .iter()
        .filter_map(|reply| reply.into_result().ok())
        .collect()
}

fn payloads(samples: &[Sample]) -> Vec<String> {
    samples
        .iter()
        .map(|sample| sample.payload().try_to_string().expect("text").into_owned())
        .collect()
}

#[test]
fn the_cache_answers_a_get_with_its_last_samples_stamped_by_the_publisher() {
    let (writer, reader) = pair();
    let key = "zext/cache/depth";
    let publisher = writer
        .declare_publisher(key)
        .cache(CacheConfig::default().max_samples(3))
        .wait()
        .expect("a cache on a node that stamps is declared");
    for n in 0..4 {
        publisher.put(n.to_string()).wait().expect("put");
    }
    let samples = until("the cache's three samples", || {
        let samples = cached(&reader, key);
        (samples.len() == 3).then_some(samples)
    });
    assert_eq!(payloads(&samples), ["1", "2", "3"]);
    for sample in &samples {
        assert_eq!(sample.key_expr().as_str(), key);
        let stamp = sample.timestamp().expect("a cached sample is stamped");
        assert_eq!(stamp.get_id().to_le_bytes(), writer.zid().to_le_bytes());
    }
}

#[test]
fn a_numbered_publisher_numbers_what_it_caches_from_zero() {
    let (writer, reader) = pair();
    let key = "zext/cache/numbered";
    let publisher = writer
        .declare_publisher(key)
        .cache(CacheConfig::default().max_samples(3))
        .sample_miss_detection(MissDetectionConfig::default())
        .wait()
        .expect("a numbered publisher is declared");
    for n in 0..4 {
        publisher.put(n.to_string()).wait().expect("put");
    }
    let samples = until("the cache's three samples", || {
        let samples = cached(&reader, key);
        (samples.len() == 3).then_some(samples)
    });
    assert_eq!(payloads(&samples), ["1", "2", "3"]);
    let numbers: Vec<_> = samples
        .iter()
        .map(|sample| {
            let info = sample
                .source_info()
                .expect("a numbered sample says its source");
            assert_eq!(*info.source_id(), publisher.id());
            info.source_sn()
        })
        .collect();
    assert_eq!(numbers, [1, 2, 3]);
}

#[test]
fn a_detectable_publisher_holds_its_token_until_it_goes() {
    let (writer, reader) = pair();
    let key = "zext/token";
    let publisher = writer
        .declare_publisher(key)
        .sample_miss_detection(MissDetectionConfig::default())
        .publisher_detection()
        .wait()
        .expect("a detectable publisher is declared");
    let expected = format!("{key}/@adv/pub/{}/{}/_", writer.zid(), publisher.id().eid());
    let tokens = || -> Vec<String> {
        reader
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
    let found = until("the publisher's token", || {
        let found = tokens();
        (!found.is_empty()).then_some(found)
    });
    assert_eq!(found, [expected]);
    publisher.undeclare().wait().expect("undeclare");
    until("the token's retraction", || {
        tokens().is_empty().then_some(())
    });
}

/// A timestamp set on a put's builder is the one the sample arrives with and the cache keeps, as
/// upstream's builder replaces the publisher's stamp with it; the put that sets none arrives with
/// the publisher's stamp. One set to none leaves the publisher unstamped and the cache, whose every
/// sample is stamped, keeps the publisher's stamp; what it arrives with is the node's, which
/// stamps unstamped data where its role stamps (upstream's `treat_timestamp!`), so it is not read.
#[test]
fn a_timestamp_set_on_a_put_is_the_one_it_arrives_and_is_kept_with() {
    let (writer, reader) = pair();
    let key = "zext/given";
    let subscriber = reader.declare_subscriber(key).wait().expect("subscribe");
    // The subscription has reached the writer once a plain put of it arrives.
    until("the subscription", || {
        writer.put(key, "probe").wait().expect("put");
        subscriber
            .recv_timeout(Duration::from_millis(100))
            .expect("the subscriber stands")
    });
    while subscriber
        .try_recv()
        .expect("the subscriber stands")
        .is_some()
    {}
    let publisher = writer
        .declare_publisher(key)
        .cache(CacheConfig::default().max_samples(3))
        .wait()
        .expect("a cache on a node that stamps is declared");
    let id = TimestampId::try_from(&[0x07u8][..]).expect("an id");
    let given = Timestamp::new(NTP64(42 << 32), id);
    publisher.put("given").timestamp(given).wait().expect("put");
    publisher.put("stamped").wait().expect("put");
    publisher
        .put("unstamped")
        .timestamp(None)
        .wait()
        .expect("put");
    let arrived: Vec<Sample> = (0..3)
        .map(|_| {
            subscriber
                .recv_timeout(Duration::from_secs(5))
                .expect("the subscriber stands")
                .expect("each put arrives")
        })
        .collect();
    assert_eq!(payloads(&arrived), ["given", "stamped", "unstamped"]);
    assert_eq!(arrived[0].timestamp(), Some(&given));
    let stamped = arrived[1].timestamp().expect("the publisher's stamp");
    assert_eq!(stamped.get_id().to_le_bytes(), writer.zid().to_le_bytes());
    let kept = until("the cache's three samples", || {
        let samples = cached(&reader, key);
        (samples.len() == 3).then_some(samples)
    });
    assert_eq!(payloads(&kept), ["given", "stamped", "unstamped"]);
    assert_eq!(kept[0].timestamp(), Some(&given));
    assert_eq!(kept[1].timestamp(), Some(stamped));
    let restamped = kept[2].timestamp().expect("the cache keeps a stamp");
    assert_eq!(restamped.get_id().to_le_bytes(), writer.zid().to_le_bytes());
}

#[test]
fn a_timestamped_cache_on_a_node_that_does_not_stamp_is_refused() {
    // A session of the cooperative engine opens with an endpoint, so a lone one listens.
    let session = peer(Some(0), None, false);
    let error = session
        .declare_publisher("zext/refused")
        .cache(CacheConfig::default())
        .wait()
        .expect_err("a node without a clock refuses timestamp sequencing");
    assert!(
        error
            .to_string()
            .starts_with("Cannot create AdvancedPublisher zext/refused with Sequencing::Timestamp"),
        "{error}"
    );
    // A numbered cache needs no clock.
    session
        .declare_publisher("zext/refused")
        .cache(CacheConfig::default())
        .sample_miss_detection(MissDetectionConfig::default())
        .wait()
        .expect("a numbered cache is declared on a node without a clock");
}

#[test]
fn a_cache_of_no_sample_and_a_closed_session_are_refused() {
    let session = peer(Some(0), None, true);
    let error = session
        .declare_publisher("zext/zero")
        .cache(CacheConfig::default().max_samples(0))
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
        .declare_publisher("zext/closed")
        .advanced()
        .wait()
        .is_err());
}
