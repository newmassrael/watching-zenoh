// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a cache's configuration is handed to the host that keeps it as: upstream's defaults, the
//! QoS of its replies in the engine's terms, and the depth of zero upstream's builder refuses.

use wz_ext_pubsub::advanced_cache as host;
use wz_session_core::qos::{CongestionControl as EngineCongestion, Priority as EnginePriority};
use zenoh::{
    internal::traits::QoSBuilderTrait,
    qos::{CongestionControl, Priority},
};

use super::{CacheConfig, RepliesConfig};

#[test]
fn the_default_cache_keeps_one_sample_and_replies_as_data_that_blocks() {
    let config = CacheConfig::default()
        .host_config()
        .expect("a depth of one is kept");
    assert_eq!(config.max_samples, 1);
    assert_eq!(config.replies_config, host::RepliesConfig::default());
    assert_eq!(config.replies_config.priority, EnginePriority::Data);
    assert_eq!(
        config.replies_config.congestion_control,
        EngineCongestion::Block
    );
    assert!(!config.replies_config.is_express);
}

#[test]
fn a_cache_of_no_sample_is_refused_with_upstreams_words() {
    let error = CacheConfig::default()
        .max_samples(0)
        .host_config()
        .expect_err("a depth of zero is refused");
    assert!(
        error
            .to_string()
            .starts_with("max_samples must not be zero at "),
        "{error}"
    );
}

#[test]
fn the_depth_and_the_qos_of_the_replies_reach_the_host_as_set() {
    let replies = RepliesConfig::default()
        .priority(Priority::RealTime)
        .congestion_control(CongestionControl::Drop)
        .express(true);
    let config = CacheConfig::default()
        .max_samples(7)
        .replies_config(replies)
        .host_config()
        .expect("a depth of seven is kept");
    assert_eq!(config.max_samples, 7);
    assert_eq!(
        config.replies_config,
        host::RepliesConfig {
            priority: EnginePriority::RealTime,
            congestion_control: EngineCongestion::Drop,
            is_express: true,
        }
    );
}
