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
// src/subscriber_ext.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative: it keeps the extension of the plain subscriber's builder to an advanced one, and
// leaves out the forwarding of a subscriber and the querying and fetching subscribers, which
// upstream deprecates for the advanced subscriber; its links name the modules of this family's
// zenoh.

use zenoh::pubsub::SubscriberBuilder;

use crate::{advanced_subscriber::HistoryConfig, AdvancedSubscriberBuilder, RecoveryConfig};

/// Some extensions to the [`zenoh::pubsub::SubscriberBuilder`](zenoh::pubsub::SubscriberBuilder)
#[zenoh_macros::unstable]
pub trait AdvancedSubscriberBuilderExt<'a, 'b, 'c, Handler> {
    /// Enable query for historical data.
    ///
    /// History can only be retransmitted by [`AdvancedPublishers`](crate::AdvancedPublisher) that enable [`cache`](crate::AdvancedPublisherBuilder::cache).
    #[zenoh_macros::unstable]
    fn history(self, config: HistoryConfig) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Handler>;

    /// Ask for retransmission of detected lost Samples.
    ///
    /// Retransmission can only be achieved by [`AdvancedPublishers`](crate::AdvancedPublisher)
    /// that enable [`cache`](crate::AdvancedPublisherBuilder::cache) and
    /// [`sample_miss_detection`](crate::AdvancedPublisherBuilder::sample_miss_detection).
    #[zenoh_macros::unstable]
    fn recovery(self, conf: RecoveryConfig) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Handler>;

    /// Allow this subscriber to be detected through liveliness.
    #[zenoh_macros::unstable]
    fn subscriber_detection(self) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Handler>;

    /// Turn this [`Subscriber`](zenoh::pubsub::Subscriber) into an [`AdvancedSubscriber`](crate::AdvancedSubscriber).
    #[zenoh_macros::unstable]
    fn advanced(self) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Handler>;
}

#[zenoh_macros::unstable]
impl<'a, 'b, 'c, Handler> AdvancedSubscriberBuilderExt<'a, 'b, 'c, Handler>
    for SubscriberBuilder<'a, 'b, Handler>
{
    /// Enable query for historical data.
    ///
    /// History can only be retransmitted by [`AdvancedPublishers`](crate::AdvancedPublisher) that enable [`cache`](crate::AdvancedPublisherBuilder::cache).
    #[zenoh_macros::unstable]
    fn history(self, config: HistoryConfig) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Handler> {
        AdvancedSubscriberBuilder::new(self).history(config)
    }

    /// Ask for retransmission of detected lost Samples.
    ///
    /// Retransmission can only be achieved by [`AdvancedPublishers`](crate::AdvancedPublisher)
    /// that enable [`cache`](crate::AdvancedPublisherBuilder::cache) and
    /// [`sample_miss_detection`](crate::AdvancedPublisherBuilder::sample_miss_detection).
    #[zenoh_macros::unstable]
    fn recovery(self, conf: RecoveryConfig) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Handler> {
        AdvancedSubscriberBuilder::new(self).recovery(conf)
    }

    /// Allow this subscriber to be detected through liveliness.
    #[zenoh_macros::unstable]
    fn subscriber_detection(self) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Handler> {
        AdvancedSubscriberBuilder::new(self).subscriber_detection()
    }

    /// Turn this [`Subscriber`](zenoh::pubsub::Subscriber) into an [`AdvancedSubscriber`](crate::AdvancedSubscriber).
    #[zenoh_macros::unstable]
    fn advanced(self) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Handler> {
        AdvancedSubscriberBuilder::new(self)
    }
}
