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
// src/advanced_cache.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one. What is here is the configuration of a cache (`CacheConfig`,
// `RepliesConfig`) and its builders; the cache itself and its queryable are `wz-ext-pubsub`'s,
// which the C ABIs run, and the configuration is handed to it in its own terms.

use wz_ext_pubsub::advanced_cache as host;
use zenoh::{
    internal::{
        advanced_host::{engine_congestion, engine_priority},
        bail,
        traits::QoSBuilderTrait,
    },
    qos::{CongestionControl, Priority},
    Result as ZResult,
};

#[zenoh_macros::unstable]
/// Configure replies.
#[derive(Clone, Debug)]
pub struct RepliesConfig {
    priority: Priority,
    congestion_control: CongestionControl,
    is_express: bool,
}

#[zenoh_macros::unstable]
impl Default for RepliesConfig {
    fn default() -> Self {
        Self {
            priority: Priority::Data,
            congestion_control: CongestionControl::Block,
            is_express: false,
        }
    }
}

#[zenoh_macros::internal_trait]
#[zenoh_macros::unstable]
impl QoSBuilderTrait for RepliesConfig {
    #[allow(unused_mut)]
    #[zenoh_macros::unstable]
    /// Changes the [`CongestionControl`] to apply when routing the data.
    fn congestion_control(mut self, congestion_control: CongestionControl) -> Self {
        self.congestion_control = congestion_control;
        self
    }

    #[allow(unused_mut)]
    #[zenoh_macros::unstable]
    /// Changes the [`Priority`] to apply when routing the data.
    fn priority(mut self, priority: Priority) -> Self {
        self.priority = priority;
        self
    }

    #[allow(unused_mut)]
    #[zenoh_macros::unstable]
    /// Changes the Express policy to apply when routing the data.
    ///
    /// When express is set to `true`, then the message will not be batched.
    /// This usually has a positive impact on latency but a negative impact on throughput.
    fn express(mut self, is_express: bool) -> Self {
        self.is_express = is_express;
        self
    }
}

impl RepliesConfig {
    /// The QoS of the cache's replies, in the terms of the cache that sends them.
    fn host_config(&self) -> host::RepliesConfig {
        host::RepliesConfig {
            priority: engine_priority(self.priority),
            congestion_control: engine_congestion(self.congestion_control),
            is_express: self.is_express,
        }
    }
}

#[derive(Debug, Clone)]
/// Configure an [`AdvancedPublisher`](crate::AdvancedPublisher) cache.
#[zenoh_macros::unstable]
pub struct CacheConfig {
    max_samples: usize,
    replies_config: RepliesConfig,
}

#[zenoh_macros::unstable]
impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            max_samples: 1,
            replies_config: RepliesConfig::default(),
        }
    }
}

#[zenoh_macros::unstable]
impl CacheConfig {
    /// Specify how many samples to keep for each resource.
    ///
    /// Builder will fail if `max_samples` is set to zero.
    #[zenoh_macros::unstable]
    pub fn max_samples(mut self, depth: usize) -> Self {
        self.max_samples = depth;
        self
    }

    /// The QoS to apply to replies.
    #[zenoh_macros::unstable]
    pub fn replies_config(mut self, qos: RepliesConfig) -> Self {
        self.replies_config = qos;
        self
    }

    /// The cache in the terms of the host that keeps it, refused for a depth of zero as
    /// upstream's builder refuses it (`zenoh-ext/src/advanced_cache.rs` @
    /// `.map_err(|_| zerror!("max_samples must not be zero"))?;`), before anything is declared.
    pub(crate) fn host_config(&self) -> ZResult<host::CacheConfig> {
        if self.max_samples == 0 {
            bail!("max_samples must not be zero");
        }
        Ok(host::CacheConfig {
            max_samples: self.max_samples,
            replies_config: self.replies_config.host_config(),
        })
    }
}

#[cfg(test)]
mod tests;
