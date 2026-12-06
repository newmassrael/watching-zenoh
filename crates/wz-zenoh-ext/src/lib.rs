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
// src/lib.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial derivative and
// a modified one. What is here is the crate's documentation and the advanced publisher's and
// subscriber's items; upstream's serialization, group and the entities upstream deprecates are not
// carried yet (docs/design/zenoh-ext-on-the-session-engine.md, section 5).

//! [Zenoh](https://zenoh.io) /zeno/ is a stack that unifies data in motion, data at
//! rest, and computations. It elegantly blends traditional pub/sub with geo-distributed
//! storage, queries, and computations, while retaining a level of time and space efficiency
//! that is well beyond any of the mainstream stacks.
//!
//! This crate provides components extending the core Zenoh functionalities.
//!
//! # Advanced Pub/Sub
//!
//! The `AdvancedPublisher` and `AdvancedSubscriber` provide advanced pub/sub
//! functionalities, including support for message history, recovery, and more.
#[cfg(feature = "unstable")]
mod advanced_cache;
#[cfg(feature = "unstable")]
mod advanced_publisher;
#[cfg(feature = "unstable")]
mod advanced_subscriber;
#[cfg(feature = "unstable")]
mod publisher_ext;
#[cfg(feature = "unstable")]
mod subscriber_ext;

#[cfg(feature = "unstable")]
pub use crate::{
    advanced_cache::{CacheConfig, RepliesConfig},
    advanced_publisher::{
        AdvancedPublicationBuilder, AdvancedPublisher, AdvancedPublisherBuilder,
        AdvancedPublisherDeleteBuilder, AdvancedPublisherPutBuilder, MissDetectionConfig,
    },
    advanced_subscriber::{
        AdvancedSubscriber, AdvancedSubscriberBuilder, AdvancedSubscriberUndeclaration,
        HistoryConfig, Miss, RecoveryConfig, SampleMissHandlerUndeclaration, SampleMissListener,
        SampleMissListenerBuilder,
    },
    publisher_ext::AdvancedPublisherBuilderExt,
    subscriber_ext::AdvancedSubscriberBuilderExt,
};
