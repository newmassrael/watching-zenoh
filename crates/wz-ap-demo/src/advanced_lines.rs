// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lines the single-session run prints for `--advanced-subscribe` and `--advanced-publish`,
//! one text for either engine, so a leg that reads them gives the same verdict on the tokio run
//! (`runner`, `tasks`) and on the cooperative one (`coop_demo`).

#[cfg(feature = "advanced")]
use std::fmt::Display;

use crate::args::AdvancedPublishSpec;

/// What `--advanced-subscribe` asked, as the run read it from the arguments.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SubscriberAsked {
    pub(crate) history_max: Option<usize>,
    pub(crate) history_max_age: Option<f64>,
    pub(crate) recovery: bool,
    pub(crate) recovery_heartbeat: bool,
    pub(crate) recovery_periodic_ms: Option<u64>,
}

impl SubscriberAsked {
    /// The asks, each as `name=value`, in the order both lines print them.
    fn fields(&self) -> String {
        format!(
            "history_max={:?} history_max_age={:?} recovery={} recovery_heartbeat={} \
             recovery_periodic_ms={:?}",
            self.history_max,
            self.history_max_age,
            self.recovery,
            self.recovery_heartbeat,
            self.recovery_periodic_ms,
        )
    }
}

/// The subscriber on `filter` stands. `heartbeat_channel_live` is what was built, where
/// `recovery_heartbeat` echoes what was asked, so it goes last and moves no other field.
#[cfg(feature = "advanced")]
pub(crate) fn subscriber_declared(
    filter: &str,
    asked: &SubscriberAsked,
    heartbeat_channel_live: bool,
) -> String {
    format!(
        "wz-ap-demo: DECLARED ADVANCED SUBSCRIBER keyexpr='{filter}' {} \
         heartbeat_channel_live={heartbeat_channel_live}",
        asked.fields()
    )
}

/// A sample the subscriber on `filter` delivered, its payload as text: the history a leg reads
/// is a claim about the very bytes a cache replayed.
#[cfg(feature = "advanced")]
pub(crate) fn sample(filter: &str, keyexpr: impl Display, payload: &[u8]) -> String {
    format!(
        "wz-ap-demo: ADVANCED SAMPLE filter='{filter}' keyexpr='{keyexpr}' payload='{}'",
        String::from_utf8_lossy(payload)
    )
}

/// The subscriber on `filter` was told of `missed` samples it will not deliver.
#[cfg(feature = "advanced")]
pub(crate) fn miss(filter: &str, missed: impl Display) -> String {
    format!("wz-ap-demo: ADVANCED MISS filter='{filter}' missed={missed}")
}

/// A build without `advanced` declares nothing for the flag, and says so with every ask it drops,
/// so a leg can tell a build without the feature from history that never came.
#[cfg(not(feature = "advanced"))]
pub(crate) fn subscriber_inert(filter: &str, asked: &SubscriberAsked) -> String {
    format!(
        "wz-ap-demo: --advanced-subscribe='{filter}' is INERT (built without \
         the `advanced` feature); no history GET will be issued (ignored: {})",
        asked.fields()
    )
}

/// The publisher of `spec` stands.
#[cfg(feature = "advanced")]
pub(crate) fn publisher_declared(spec: &AdvancedPublishSpec) -> String {
    format!(
        "wz-ap-demo: DECLARED ADVANCED PUBLISHER keyexpr='{}' cache_max={:?} count={} \
         heartbeat_ms={:?}",
        spec.keyexpr, spec.cache_max, spec.count, spec.heartbeat_ms,
    )
}

/// The payload of the burst's sample `idx`, in the shape upstream's `z_advanced_pub` gives its
/// own, so a leg reads the two publishers alike.
#[cfg(feature = "advanced")]
pub(crate) fn burst_payload(spec: &AdvancedPublishSpec, idx: usize) -> String {
    format!("[{idx:4}] {}", spec.value)
}

/// The publisher of `spec` put `payload`.
#[cfg(feature = "advanced")]
pub(crate) fn put(spec: &AdvancedPublishSpec, payload: &str) -> String {
    format!(
        "wz-ap-demo: ADVANCED PUT keyexpr='{}' payload='{payload}'",
        spec.keyexpr
    )
}

/// The burst of `spec` is over; its cache answers from here on.
#[cfg(feature = "advanced")]
pub(crate) fn burst_complete(spec: &AdvancedPublishSpec) -> String {
    format!(
        "wz-ap-demo: ADVANCED BURST COMPLETE keyexpr='{}' count={}; cache now serving",
        spec.keyexpr, spec.count,
    )
}

/// A build without `advanced` declares no publisher for the flag, and says so with every field
/// it drops.
#[cfg(not(feature = "advanced"))]
pub(crate) fn publisher_inert(spec: &AdvancedPublishSpec) -> String {
    format!(
        "wz-ap-demo: --advanced-publish='{}' is INERT (built without the \
         `advanced` feature); no cache will be declared. Also ignored: \
         value='{}' count={} cache_max={:?} interval_ms={} heartbeat_ms={:?}",
        spec.keyexpr, spec.value, spec.count, spec.cache_max, spec.interval_ms, spec.heartbeat_ms,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked() -> SubscriberAsked {
        SubscriberAsked {
            history_max: Some(3),
            history_max_age: Some(1.5),
            recovery: true,
            recovery_heartbeat: false,
            recovery_periodic_ms: Some(250),
        }
    }

    fn spec() -> AdvancedPublishSpec {
        AdvancedPublishSpec {
            keyexpr: "demo/adv".to_owned(),
            value: "hi".to_owned(),
            count: 5,
            cache_max: Some(3),
            interval_ms: 200,
            heartbeat_ms: None,
        }
    }

    /// The subscriber's lines carry each ask in the order the legs read them, the built heartbeat
    /// channel last. Turned red by a field dropped, renamed or moved.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_subscriber_lines_carry_each_ask() {
        assert_eq!(
            subscriber_declared("demo/**", &asked(), true),
            "wz-ap-demo: DECLARED ADVANCED SUBSCRIBER keyexpr='demo/**' history_max=Some(3) \
             history_max_age=Some(1.5) recovery=true recovery_heartbeat=false \
             recovery_periodic_ms=Some(250) heartbeat_channel_live=true"
        );
        assert_eq!(
            sample("demo/**", "demo/adv", b"[   0] hi"),
            "wz-ap-demo: ADVANCED SAMPLE filter='demo/**' keyexpr='demo/adv' payload='[   0] hi'"
        );
        assert_eq!(
            miss("demo/**", 2u32),
            "wz-ap-demo: ADVANCED MISS filter='demo/**' missed=2"
        );
    }

    /// The publisher's lines name its key, its cache, its burst and its beacon, and each sample
    /// of the burst is numbered as upstream's example numbers it. Turned red by a field dropped or
    /// a payload shaped otherwise.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_publisher_lines_name_its_cache_and_its_burst() {
        let spec = spec();
        assert_eq!(
            publisher_declared(&spec),
            "wz-ap-demo: DECLARED ADVANCED PUBLISHER keyexpr='demo/adv' cache_max=Some(3) \
             count=5 heartbeat_ms=None"
        );
        assert_eq!(burst_payload(&spec, 0), "[   0] hi");
        assert_eq!(burst_payload(&spec, 12), "[  12] hi");
        assert_eq!(
            put(&spec, "[   0] hi"),
            "wz-ap-demo: ADVANCED PUT keyexpr='demo/adv' payload='[   0] hi'"
        );
        assert_eq!(
            burst_complete(&spec),
            "wz-ap-demo: ADVANCED BURST COMPLETE keyexpr='demo/adv' count=5; cache now serving"
        );
    }

    /// A build without the feature names each ask it drops. Turned red by one left out.
    #[cfg(not(feature = "advanced"))]
    #[test]
    fn a_build_without_the_feature_names_what_it_drops() {
        assert_eq!(
            subscriber_inert("demo/**", &asked()),
            "wz-ap-demo: --advanced-subscribe='demo/**' is INERT (built without the \
             `advanced` feature); no history GET will be issued (ignored: history_max=Some(3) \
             history_max_age=Some(1.5) recovery=true recovery_heartbeat=false \
             recovery_periodic_ms=Some(250))"
        );
        assert_eq!(
            publisher_inert(&spec()),
            "wz-ap-demo: --advanced-publish='demo/adv' is INERT (built without the \
             `advanced` feature); no cache will be declared. Also ignored: value='hi' count=5 \
             cache_max=Some(3) interval_ms=200 heartbeat_ms=None"
        );
    }
}
