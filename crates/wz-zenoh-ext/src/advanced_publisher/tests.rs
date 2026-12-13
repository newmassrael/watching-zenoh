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

//! What a builder of an advanced publisher hands the host, as upstream's setters derive it: the
//! sequencing, the cache, the beacon, the token and its metadata; the refusals a declaration is
//! reported by; and what a put answers for each way its send went.

use std::time::Duration;

use wz_ext_pubsub::advanced_publisher::{
    AdvancedPublisherError, MissDetectionConfig as HostMissDetection, Sequencing as HostSequencing,
};
use wz_session_core::publish_options::PublishError;
use zenoh::key_expr::KeyExpr;

use super::{declaration_error, outcome, Asked, MissDetectionConfig};
use crate::advanced_cache::CacheConfig;

#[test]
fn a_publisher_that_asks_for_nothing_hands_the_host_nothing() {
    let options = Asked::default()
        .host_options(None)
        .expect("nothing is refused");
    assert_eq!(options.sequencing, HostSequencing::None);
    assert!(options.cache.is_none());
    assert!(!options.publisher_detection);
    assert_eq!(
        format!("{:?}", options.sample_miss_detection),
        format!("{:?}", HostMissDetection::default())
    );
    assert!(options.publisher_detection_metadata.is_none());
}

#[test]
fn a_cache_alone_sequences_by_timestamp_and_keeps_its_depth() {
    let mut asked = Asked::default();
    asked.cache(CacheConfig::default().max_samples(3));
    let options = asked.host_options(None).expect("a depth of three is kept");
    assert_eq!(options.sequencing, HostSequencing::Timestamp);
    assert_eq!(options.cache.map(|cache| cache.max_samples), Some(3));
}

#[test]
fn miss_detection_sequences_by_number_whichever_comes_first() {
    let mut before = Asked::default();
    before.sample_miss_detection(MissDetectionConfig::default());
    before.cache(CacheConfig::default());
    let mut after = Asked::default();
    after.cache(CacheConfig::default());
    after.sample_miss_detection(MissDetectionConfig::default());
    for asked in [before, after] {
        let options = asked.host_options(None).expect("nothing is refused");
        assert_eq!(options.sequencing, HostSequencing::SequenceNumber);
        assert!(options.cache.is_some());
    }
}

#[test]
fn a_cache_of_no_sample_is_refused_before_the_host_is_handed_anything() {
    let mut asked = Asked::default();
    asked.cache(CacheConfig::default().max_samples(0));
    let error = asked
        .host_options(None)
        .expect_err("a depth of zero is refused");
    assert!(
        error
            .to_string()
            .starts_with("max_samples must not be zero at "),
        "{error}"
    );
}

#[test]
fn the_token_and_its_metadata_reach_the_host() {
    let asked = Asked {
        liveliness: true,
        ..Asked::default()
    };
    let meta = KeyExpr::try_from("meta/one").expect("a key");
    let options = asked.host_options(Some(&meta)).expect("nothing is refused");
    assert!(options.publisher_detection);
    assert_eq!(
        options.publisher_detection_metadata.as_deref(),
        Some("meta/one")
    );
}

#[test]
fn the_beacon_reaches_the_host_in_the_arm_it_was_asked_in() {
    let period = Duration::from_millis(250);
    let cases = [
        (MissDetectionConfig::default(), HostMissDetection::default()),
        (
            MissDetectionConfig::default().heartbeat(period),
            HostMissDetection::default().heartbeat(period),
        ),
        (
            MissDetectionConfig::default().sporadic_heartbeat(period),
            HostMissDetection::default().sporadic_heartbeat(period),
        ),
        // The later setter wins, as upstream's do.
        (
            MissDetectionConfig::default()
                .heartbeat(period)
                .sporadic_heartbeat(period),
            HostMissDetection::default().sporadic_heartbeat(period),
        ),
    ];
    for (ours, host) in cases {
        assert_eq!(format!("{:?}", ours.host_config()), format!("{host:?}"));
    }
}

#[test]
fn a_timestamped_cache_on_a_node_that_does_not_stamp_is_refused_in_upstreams_words() {
    let key = KeyExpr::try_from("demo/adv").expect("a key");
    let message = declaration_error(&key, AdvancedPublisherError::TimestampingDisabled).to_string();
    assert!(
        message.starts_with(
            "Cannot create AdvancedPublisher demo/adv with Sequencing::Timestamp: the \
             'timestamping' setting must be enabled in the Zenoh configuration."
        ),
        "{message}"
    );
}

#[test]
fn an_entity_the_engine_refused_is_named_in_the_error() {
    let key = KeyExpr::try_from("demo/adv").expect("a key");
    let message = declaration_error(
        &key,
        AdvancedPublisherError::Plane {
            entity: "liveliness token",
            code: 0,
        },
    )
    .to_string();
    assert!(
        message.starts_with(
            "Cannot create AdvancedPublisher demo/adv: the session's engine refused its \
             liveliness token"
        ),
        "{message}"
    );
    let other = declaration_error(&key, AdvancedPublisherError::EntityIdsExhausted).to_string();
    assert!(
        other.starts_with("Cannot create AdvancedPublisher demo/adv: EntityIdsExhausted"),
        "{other}"
    );
}

#[test]
fn a_put_answers_its_sends_own_refusal_and_else_the_blocks() {
    assert!(outcome(Ok(0), None).is_ok());
    let sent: zenoh::Error = "the link went".into();
    let error = outcome(Err(PublishError::TransportUnavailable), Some(sent))
        .expect_err("a refused send is refused");
    assert_eq!(error.to_string(), "the link went");
    let error =
        outcome(Err(PublishError::ExceedsCapacity), None).expect_err("a refused put is refused");
    assert!(
        error
            .to_string()
            .starts_with("PublishError: payload or keyexpr exceeded the declared codec"),
        "{error}"
    );
}

/// The gate of each link an advanced publisher's puts go on (`link-history-gate`): the wait the
/// host is handed, and the words of a refusal.
#[cfg(feature = "link-history-gate")]
mod link_gates {
    use super::*;

    /// A link gate's wait reaches the host in milliseconds, and a wait under one millisecond or past
    /// what the engine counts is refused before the host is handed anything. Turned red by a wait not
    /// handed on (`host_options` leaving `link_history` out) or read without its range.
    #[test]
    fn a_link_gates_wait_reaches_the_host_in_milliseconds_and_is_refused_out_of_their_range() {
        let mut asked = Asked::default();
        asked.cache(CacheConfig::default());
        let options = asked.host_options(None).expect("no gate is admitted");
        assert_eq!(options.link_history, None, "no gate asked, none handed on");
        asked.link_history = Some(Duration::from_millis(1500));
        let options = asked
            .host_options(None)
            .expect("a wait of 1500 ms is admitted");
        assert_eq!(
            options.link_history.map(core::num::NonZeroU32::get),
            Some(1500)
        );
        for wait in [
            Duration::from_micros(999),
            Duration::from_millis(u64::from(u32::MAX) + 1),
        ] {
            asked.link_history = Some(wait);
            let error = asked
                .host_options(None)
                .expect_err("a wait out of range is refused");
            assert!(
                error.to_string().starts_with("a link gate's wait of "),
                "{error}"
            );
        }
    }

    /// A gate asked without a cache is reported in this crate's words. Turned red by the arm of
    /// `declaration_error` for it missing, which falls to the refusal's debug name.
    #[test]
    fn a_link_gate_without_a_cache_is_named_in_the_error() {
        let key = KeyExpr::try_from("demo/adv").expect("a key");
        let message =
            declaration_error(&key, AdvancedPublisherError::LinkGateWithoutCache).to_string();
        assert!(
            message.starts_with(
                "Cannot create AdvancedPublisher demo/adv: a link gate opens on the cache's answer"
            ),
            "{message}"
        );
    }

    /// A gate of each new link (`link-history-gate`) on the tokio engine, which keeps none: refused in
    /// that engine's words, after the cache's queryable was declared; a gate without a cache, or with
    /// a wait under a millisecond, is refused before anything is declared. CONTROL: the same publisher
    /// without the gate stands. Turned red by a gate the host does not hand the engine (the publisher
    /// would stand), or by the cache check or the wait's range missing.
    #[test]
    fn a_link_gate_is_refused_without_a_cache_out_of_range_and_by_an_engine_that_keeps_none() {
        use zenoh::Wait;

        use crate::AdvancedPublisherBuilderExt;

        let config = zenoh::Config::from_json5(
            r#"{ mode: "peer", scouting: { multicast: { enabled: false } }, timestamping: { enabled: true } }"#,
        )
        .expect("a configuration zenoh reads");
        let session = zenoh::open(config).wait().expect("the peer opens");
        let wait = Duration::from_millis(500);
        let refused = session
            .declare_publisher("wz/adv/gate")
            .cache(CacheConfig::default())
            .link_history(wait)
            .wait()
            .expect_err("the tokio engine keeps no gate")
            .to_string();
        assert!(
            refused.contains("the session's engine refused its link gate"),
            "{refused}"
        );
        let refused = session
            .declare_publisher("wz/adv/gate")
            .advanced()
            .link_history(wait)
            .wait()
            .expect_err("a gate needs the cache")
            .to_string();
        assert!(
            refused.contains("a link gate opens on the cache's answer"),
            "{refused}"
        );
        let refused = session
            .declare_publisher("wz/adv/gate")
            .cache(CacheConfig::default())
            .link_history(Duration::from_micros(500))
            .wait()
            .expect_err("a wait under a millisecond gates nothing")
            .to_string();
        assert!(refused.contains("a link gate's wait of "), "{refused}");
        let standing = session
            .declare_publisher("wz/adv/gate")
            .cache(CacheConfig::default())
            .wait()
            .expect("the same publisher without the gate stands");
        drop(standing);
        session.close().wait().expect("the session closes");
    }
}
