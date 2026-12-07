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

//! What a builder of an advanced subscriber hands the host, as upstream's setters record it: the
//! origin, the recovery and its trigger, the history and its bounds, the timeout of the gets and
//! the detection token; and the bounds refused before anything is declared.

use std::time::Duration;

use wz_ext_pubsub::advanced_subscriber::PeriodicJobs;
use wz_session_core::locality::Locality as EngineLocality;
use zenoh::{key_expr::KeyExpr, sample::Locality};

use super::{heartbeat_refusal, Asked, HistoryConfig, RecoveryConfig};

#[test]
fn a_subscriber_that_asks_for_nothing_hands_the_host_upstreams_defaults() {
    let options = Asked::default()
        .host_options(None)
        .expect("nothing is refused");
    assert!(options.recovery.is_none());
    assert!(options.history.is_none());
    assert_eq!(options.allowed_origin, EngineLocality::Any);
    assert_eq!(options.query_timeout, Duration::from_secs(10));
    assert!(options.subscriber_detection.is_none());
    assert_eq!(options.periodic_jobs, PeriodicJobs::PerSource);
}

#[test]
fn the_origin_and_the_timeout_reach_the_host() {
    let asked = Asked {
        origin: Locality::SessionLocal,
        query_timeout: Duration::from_millis(250),
        ..Asked::default()
    };
    let options = asked.host_options(None).expect("nothing is refused");
    assert_eq!(options.allowed_origin, EngineLocality::SessionLocal);
    assert_eq!(options.query_timeout, Duration::from_millis(250));
}

#[test]
fn each_trigger_of_the_recovery_is_the_hosts_and_the_retention_rides_with_it() {
    let recovery = |conf: RecoveryConfig| {
        Asked {
            retransmission: Some(conf),
            ..Asked::default()
        }
        .host_options(None)
        .expect("nothing is refused")
        .recovery
        .expect("the recovery is asked for")
    };
    let plain = recovery(RecoveryConfig::default());
    assert_eq!(plain.periodic_queries(), None);
    assert!(!plain.heartbeat());
    let periodic = recovery(RecoveryConfig::default().periodic_queries(Duration::from_secs(2)));
    assert_eq!(periodic.periodic_queries(), Some(Duration::from_secs(2)));
    assert!(!periodic.heartbeat());
    let heartbeat = recovery(
        RecoveryConfig::default()
            .retention_period(Duration::from_secs(7))
            .heartbeat(),
    );
    assert_eq!(heartbeat.periodic_queries(), None);
    assert!(heartbeat.heartbeat());
    assert_eq!(heartbeat.retention_period(), Duration::from_secs(7));
    assert_eq!(plain.retention_period(), Duration::from_secs(3600));
}

#[test]
fn the_history_bounds_and_the_late_publishers_reach_the_host() {
    let history = |conf: HistoryConfig| {
        Asked {
            history: Some(conf),
            ..Asked::default()
        }
        .host_options(None)
        .expect("a bound above zero is kept")
        .history
        .expect("the history is asked for")
    };
    let whole = history(HistoryConfig::default());
    assert_eq!(whole.sample_depth, None);
    assert_eq!(whole.max_age, None);
    assert!(!whole.detect_late_publishers);
    let bounded = history(
        HistoryConfig::default()
            .max_samples(4)
            .max_age(1.5)
            .detect_late_publishers(),
    );
    assert_eq!(bounded.sample_depth, Some(4));
    assert_eq!(bounded.max_age, Some(Duration::from_millis(1500)));
    assert!(bounded.detect_late_publishers);
}

#[test]
fn a_zero_bound_or_an_age_that_is_no_window_is_refused_before_anything_is_declared() {
    let refused = |conf: HistoryConfig| {
        Asked {
            history: Some(conf),
            ..Asked::default()
        }
        .host_options(None)
        .expect_err("refused")
        .to_string()
    };
    assert!(refused(HistoryConfig::default().max_samples(0))
        .starts_with("max_samples must not be zero"));
    assert!(refused(HistoryConfig::default().max_age(0.0)).starts_with("max_age must not be zero"));
    assert!(refused(HistoryConfig::default().max_age(-1.0))
        .starts_with("max_age must be a positive number of seconds"));
    assert!(refused(HistoryConfig::default().max_age(f64::NAN))
        .starts_with("max_age must be a positive number of seconds"));
}

#[test]
fn the_detection_token_carries_its_metadata_and_none_is_declared_unasked() {
    let meta = KeyExpr::try_from("meta/data").expect("a key");
    let unasked = Asked::default()
        .host_options(Some(&meta))
        .expect("nothing is refused");
    assert!(unasked.subscriber_detection.is_none());
    let asked = Asked {
        liveliness: true,
        ..Asked::default()
    };
    let bare = asked.host_options(None).expect("nothing is refused");
    assert_eq!(
        bare.subscriber_detection.expect("detectable").metadata,
        None
    );
    let named = asked.host_options(Some(&meta)).expect("nothing is refused");
    assert_eq!(
        named
            .subscriber_detection
            .expect("detectable")
            .metadata
            .as_deref(),
        Some("meta/data")
    );
}

/// A heartbeat asked for and left out by the host refuses the subscriber, naming its key; one
/// subscribed, or not asked for, refuses nothing. Turned red by the refusal's condition losing
/// either half.
#[test]
fn a_heartbeat_asked_for_and_not_subscribed_is_refused() {
    let key = KeyExpr::try_from("demo/hb").expect("a key");
    let refused = heartbeat_refusal(true, false, &key).expect_err("refused");
    assert!(
        refused
            .to_string()
            .starts_with("the heartbeat of the advanced subscriber on 'demo/hb' could not be"),
        "{refused}"
    );
    assert!(heartbeat_refusal(true, true, &key).is_ok());
    assert!(heartbeat_refusal(false, false, &key).is_ok());
}
