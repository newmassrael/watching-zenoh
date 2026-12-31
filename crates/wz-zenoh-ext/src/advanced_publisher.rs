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
// derivative and a modified one. The builders and the publisher keep upstream's items and
// documentation; what the publisher adds to its plain publisher (the cache and its queryable, the
// `@adv` token, the beacon, the stamps of every sample) is `wz-ext-pubsub`'s, declared on the
// session's engine by the host the C ABIs run, so its rules are written once
// (docs/design/zenoh-ext-on-the-session-engine.md, section 5.1).

use std::{
    fmt,
    future::{IntoFuture, Ready},
    time::Duration,
};

use wz_ext_pubsub::advanced_publisher::{
    clock_proposal, host::PublisherEntities, AdvancedPublisherError, AdvancedPublisherOptions,
    AdvancedPutOptions, MissDetectionConfig as HostMissDetection, ProposesStamp, PublisherBlock,
    PublisherPlan, Sequencing as HostSequencing,
};
use wz_session_core::publish_options::{PublishError, PublishOptions};
use zenoh::{
    bytes::{Encoding, OptionZBytes, ZBytes},
    internal::{
        advanced_host::{
            declare_stamping, encoding_hint, stamps_of, timestamp_hint, EngineHold, SessionHost,
        },
        traits::{
            EncodingBuilderTrait, QoSBuilderTrait, SampleBuilderTrait, TimestampBuilderTrait,
            TimestampInstrumentationBuilderTrait,
        },
        zerror,
    },
    key_expr::KeyExpr,
    pubsub::{
        PublicationBuilder, PublicationBuilderDelete, PublicationBuilderPut, Publisher,
        PublisherBuilder, PublisherUndeclaration,
    },
    qos::{CongestionControl, Priority, Reliability},
    sample::{Locality, Sample},
    session::EntityGlobalId,
    time::Timestamp,
    Resolvable, Resolve, Result as ZResult, Session, Wait,
};

use crate::advanced_cache::CacheConfig;

#[derive(Debug, Default, PartialEq)]
#[zenoh_macros::unstable]
pub(crate) enum Sequencing {
    #[default]
    None,
    Timestamp,
    SequenceNumber,
}

/// Configuration for sample miss detection
///
/// Enabling [`sample_miss_detection`](crate::AdvancedPublisherBuilder::sample_miss_detection) in [`AdvancedPublisher`](crate::AdvancedPublisher)
/// allows [`AdvancedSubscribers`](crate::AdvancedSubscriber) to detect missed samples
/// through [`sample_miss_listener`](crate::AdvancedSubscriber::sample_miss_listener)
/// and to recover missed samples through [`recovery`](crate::AdvancedSubscriberBuilder::recovery).
#[zenoh_macros::unstable]
#[derive(Debug, Default, Clone)]
pub struct MissDetectionConfig {
    pub(crate) state_publisher: Option<(Duration, bool)>,
}

#[zenoh_macros::unstable]
impl MissDetectionConfig {
    /// Allow last sample miss detection through periodic heartbeat.
    ///
    /// Periodically send the last published sample's sequence number to allow last sample recovery.
    ///
    /// [`heartbeat`](MissDetectionConfig::heartbeat) and [`sporadic_heartbeat`](MissDetectionConfig::sporadic_heartbeat)
    /// are mutually exclusive. Enabling one will disable the other.
    ///
    /// [`AdvancedSubscribers`](crate::AdvancedSubscriber) can recover last sample with the
    /// [`heartbeat`](crate::RecoveryConfig::heartbeat) option.
    #[zenoh_macros::unstable]
    pub fn heartbeat(mut self, period: Duration) -> Self {
        self.state_publisher = Some((period, false));
        self
    }

    /// Allow last sample miss detection through sporadic heartbeat.
    ///
    /// Each period, the last published sample's sequence number is sent with [`CongestionControl::Block`]
    /// but only if it changed since the last period.
    ///
    /// [`heartbeat`](MissDetectionConfig::heartbeat) and [`sporadic_heartbeat`](MissDetectionConfig::sporadic_heartbeat)
    /// are mutually exclusive. Enabling one will disable the other.
    ///
    /// [`AdvancedSubscribers`](crate::AdvancedSubscriber) can recover last sample with the
    /// [`heartbeat`](crate::RecoveryConfig::heartbeat) option.
    #[zenoh_macros::unstable]
    pub fn sporadic_heartbeat(mut self, period: Duration) -> Self {
        self.state_publisher = Some((period, true));
        self
    }

    /// The beacon in the terms of the host that sends it.
    fn host_config(&self) -> HostMissDetection {
        match self.state_publisher {
            Some((period, false)) => HostMissDetection::default().heartbeat(period),
            Some((period, true)) => HostMissDetection::default().sporadic_heartbeat(period),
            None => HostMissDetection::default(),
        }
    }
}

/// What a builder of an advanced publisher was asked for beyond its plain publisher, as upstream's
/// setters record it: the sequencing they derive, the cache, the beacon, the token.
#[derive(Debug, Default)]
struct Asked {
    sequencing: Sequencing,
    miss_config: Option<MissDetectionConfig>,
    liveliness: bool,
    history: Option<CacheConfig>,
    #[cfg(feature = "link-history-gate")]
    link_history: Option<Duration>,
}

impl Asked {
    fn sample_miss_detection(&mut self, config: MissDetectionConfig) {
        self.sequencing = Sequencing::SequenceNumber;
        self.miss_config = Some(config);
    }

    fn cache(&mut self, config: CacheConfig) {
        if self.sequencing == Sequencing::None {
            self.sequencing = Sequencing::Timestamp;
        }
        self.history = Some(config);
    }

    /// The options the host is handed, with `meta` the detection metadata; refused as upstream's
    /// builder refuses a cache of no sample, before anything is declared.
    fn host_options(&self, meta: Option<&KeyExpr<'_>>) -> ZResult<AdvancedPublisherOptions> {
        let mut options = AdvancedPublisherOptions::default();
        options.sequencing = match self.sequencing {
            Sequencing::None => HostSequencing::None,
            Sequencing::Timestamp => HostSequencing::Timestamp,
            Sequencing::SequenceNumber => HostSequencing::SequenceNumber,
        };
        options.cache = self
            .history
            .as_ref()
            .map(CacheConfig::host_config)
            .transpose()?;
        options.publisher_detection = self.liveliness;
        options.sample_miss_detection = self
            .miss_config
            .as_ref()
            .map(MissDetectionConfig::host_config)
            .unwrap_or_default();
        options.publisher_detection_metadata = meta.map(|meta| meta.as_str().to_owned());
        #[cfg(feature = "link-history-gate")]
        {
            options.link_history = self.link_history.map(link_wait_ms).transpose()?;
        }
        Ok(options)
    }
}

/// The milliseconds a new link waits for the cache, as the engine counts them: refused for a wait
/// under one millisecond, which would gate nothing, and for one past what the engine counts.
#[cfg(feature = "link-history-gate")]
fn link_wait_ms(wait: Duration) -> ZResult<core::num::NonZeroU32> {
    u32::try_from(wait.as_millis())
        .ok()
        .and_then(core::num::NonZeroU32::new)
        .ok_or_else(|| {
            zerror!(
                "a link gate's wait of {:?} is not 1 to {} milliseconds",
                wait,
                u32::MAX
            )
            .into()
        })
}

/// The builder of AdvancedPublisher, allowing to configure it.
#[must_use = "Resolvables do nothing unless you resolve them using the `res` method from either `SyncResolve` or `AsyncResolve`"]
#[zenoh_macros::unstable]
pub struct AdvancedPublisherBuilder<'a, 'b, 'c> {
    session: &'a Session,
    pub_key_expr: ZResult<KeyExpr<'b>>,
    encoding: Encoding,
    destination: Locality,
    reliability: Reliability,
    congestion_control: CongestionControl,
    priority: Priority,
    is_express: bool,
    meta_key_expr: Option<ZResult<KeyExpr<'c>>>,
    asked: Asked,
}

#[zenoh_macros::unstable]
impl fmt::Debug for AdvancedPublisherBuilder<'_, '_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdvancedPublisherBuilder")
            .field("session", &"..")
            .field("pub_key_expr", &self.pub_key_expr)
            .field("encoding", &self.encoding)
            .field("destination", &self.destination)
            .field("reliability", &self.reliability)
            .field("congestion_control", &self.congestion_control)
            .field("priority", &self.priority)
            .field("is_express", &self.is_express)
            .field("meta_key_expr", &self.meta_key_expr)
            .field("sequencing", &self.asked.sequencing)
            .field("miss_config", &self.asked.miss_config)
            .field("liveliness", &self.asked.liveliness)
            .field("history", &self.asked.history)
            .finish()
    }
}

#[zenoh_macros::unstable]
impl<'a, 'b, 'c> AdvancedPublisherBuilder<'a, 'b, 'c> {
    #[zenoh_macros::unstable]
    pub(crate) fn new(builder: PublisherBuilder<'a, 'b>) -> AdvancedPublisherBuilder<'a, 'b, 'c> {
        AdvancedPublisherBuilder {
            session: builder.session,
            pub_key_expr: builder.key_expr,
            encoding: builder.encoding,
            destination: builder.destination,
            reliability: builder.reliability,
            congestion_control: builder.congestion_control,
            priority: builder.priority,
            is_express: builder.is_express,
            meta_key_expr: None,
            asked: Asked::default(),
        }
    }

    /// Changes the [`zenoh::sample::Locality`] applied when routing the data.
    ///
    /// This restricts the matching subscribers that will receive the published data to the ones
    /// that have the given [`zenoh::sample::Locality`].
    #[zenoh_macros::unstable]
    #[inline]
    pub fn allowed_destination(mut self, destination: Locality) -> Self {
        self.destination = destination;
        self
    }

    /// Changes the [`zenoh::qos::Reliability`] to apply when routing the data.
    ///
    /// **NOTE**: Currently `reliability` does not trigger any data retransmission on the wire. It
    ///   is rather used as a marker on the wire and it may be used to select the best link
    ///   available (e.g. TCP for reliable data and UDP for best effort data).
    #[zenoh_macros::unstable]
    #[inline]
    pub fn reliability(self, reliability: Reliability) -> Self {
        Self {
            reliability,
            ..self
        }
    }

    /// Allow matching [`AdvancedSubscribers`](crate::AdvancedSubscriber) to detect lost samples and optionally ask for retransmission.
    ///
    /// Retransmission can only be achieved if [`cache`](crate::AdvancedPublisherBuilder::cache) is enabled.
    #[zenoh_macros::unstable]
    pub fn sample_miss_detection(mut self, config: MissDetectionConfig) -> Self {
        self.asked.sample_miss_detection(config);
        self
    }

    /// Attach a cache to this [`AdvancedPublisher`].
    ///
    /// The cache can be used for history and/or recovery.
    #[zenoh_macros::unstable]
    pub fn cache(mut self, config: CacheConfig) -> Self {
        self.asked.cache(config);
        self
    }

    /// Allow this [`AdvancedPublisher`] to be detected by [`AdvancedSubscribers`](crate::AdvancedSubscriber).
    ///
    /// This allows [`AdvancedSubscribers`](crate::AdvancedSubscriber) to retrieve the local history.
    #[zenoh_macros::unstable]
    pub fn publisher_detection(mut self) -> Self {
        self.asked.liveliness = true;
        self
    }

    /// Gate each link that comes up after the declaration on this publisher's cache.
    ///
    /// A link that comes up takes none of the publisher's puts until the cache has answered a
    /// query that came over it, or `wait` has passed since it came up. The links that stand at
    /// the declaration are not gated. wz's own: upstream gates no link. Asks the
    /// [`cache`](crate::AdvancedPublisherBuilder::cache) and a session whose engine keeps such a
    /// gate, and a `wait` of 1 to `u32::MAX` milliseconds; the declaration is refused otherwise.
    #[zenoh_macros::unstable]
    #[cfg(feature = "link-history-gate")]
    pub fn link_history(mut self, wait: Duration) -> Self {
        self.asked.link_history = Some(wait);
        self
    }

    /// A key expression added to the liveliness token key expression and to the cache queryable key expression.
    ///
    /// It can be used to convey meta data.
    #[zenoh_macros::unstable]
    pub fn publisher_detection_metadata<TryIntoKeyExpr>(mut self, meta: TryIntoKeyExpr) -> Self
    where
        TryIntoKeyExpr: TryInto<KeyExpr<'c>>,
        <TryIntoKeyExpr as TryInto<KeyExpr<'c>>>::Error: Into<zenoh::Error>,
    {
        self.meta_key_expr = Some(meta.try_into().map_err(Into::into));
        self
    }
}

#[zenoh_macros::internal_trait]
#[zenoh_macros::unstable]
impl EncodingBuilderTrait for AdvancedPublisherBuilder<'_, '_, '_> {
    /// Set the [`Encoding`]
    #[zenoh_macros::unstable]
    fn encoding<T: Into<Encoding>>(self, encoding: T) -> Self {
        Self {
            encoding: encoding.into(),
            ..self
        }
    }
}

#[zenoh_macros::internal_trait]
#[zenoh_macros::unstable]
impl QoSBuilderTrait for AdvancedPublisherBuilder<'_, '_, '_> {
    /// Changes the [`CongestionControl`] to apply when routing the data.
    #[inline]
    #[zenoh_macros::unstable]
    fn congestion_control(self, congestion_control: CongestionControl) -> Self {
        Self {
            congestion_control,
            ..self
        }
    }

    /// Changes the [`Priority`] to apply when routing the data.
    #[inline]
    #[zenoh_macros::unstable]
    fn priority(self, priority: Priority) -> Self {
        Self { priority, ..self }
    }

    /// Changes the Express policy to apply when routing the data.
    ///
    /// When express is set to `true`, then the message will not be batched.
    /// This usually has a positive impact on latency but negative impact on throughput.
    #[inline]
    #[zenoh_macros::unstable]
    fn express(self, is_express: bool) -> Self {
        Self { is_express, ..self }
    }
}

#[zenoh_macros::unstable]
impl<'b> Resolvable for AdvancedPublisherBuilder<'_, 'b, '_> {
    type To = ZResult<AdvancedPublisher<'b>>;
}

#[zenoh_macros::unstable]
impl Wait for AdvancedPublisherBuilder<'_, '_, '_> {
    #[zenoh_macros::unstable]
    fn wait(self) -> <Self as Resolvable>::To {
        AdvancedPublisher::new(self)
    }
}

#[zenoh_macros::unstable]
impl IntoFuture for AdvancedPublisherBuilder<'_, '_, '_> {
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    #[zenoh_macros::unstable]
    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.wait())
    }
}

/// What stamps and keeps the samples of an advanced publisher: the block of its rules and the
/// session's engine and clock it stamps by.
struct Stamps {
    block: PublisherBlock,
    host: SessionHost,
}

/// The node's clock of the session a sample is put on, and where the node holds none the wall clock
/// the session reads.
struct SessionClock<'a>(&'a SessionHost);

impl ProposesStamp for SessionClock<'_> {
    fn proposed_stamp(self) -> Result<u64, PublishError> {
        Ok(clock_proposal(self.0.clock())?.unwrap_or_else(|| self.0.wall_ntp64()))
    }
}

/// The extension to a [`Publisher`](zenoh::pubsub::Publisher) providing advanced functionalities.
///
/// The `AdvancedPublisher` is constructed over a regular [`Publisher`](zenoh::pubsub::Publisher) through
/// [`advanced`](crate::AdvancedPublisherBuilderExt::advanced) method or by using
/// any other method of [`AdvancedPublisherBuilder`](crate::AdvancedPublisherBuilder).
///
/// The `AdvancedPublisher` works with [`AdvancedSubscriber`](crate::AdvancedSubscriber) to provide additional functionalities such as:
/// - [`cache`](crate::AdvancedPublisherBuilderExt::cache) last published samples to be retrieved by
///   [`AdvancedSubscriber`](crate::AdvancedSubscriber)'s [`history`](crate::AdvancedSubscriberBuilderExt::history) mechanism
/// - [`sample_miss_detection`](crate::AdvancedPublisherBuilderExt::sample_miss_detection) to allow detecting missed samples
///   using [`AdvancedSubscriber`](crate::AdvancedSubscriber)'s [`sample_miss_listener`](crate::AdvancedSubscriber::sample_miss_listener)
/// - [`publisher_detection`](crate::AdvancedPublisherBuilderExt::publisher_detection) to create a Liveliness token to assert its presence and
///   allow it to be requested for missed samples if [`detect_late_publishers`](crate::HistoryConfig::detect_late_publishers) is enabled
///
/// Each sample is stamped by the publisher's own time and, with sample miss detection, its next
/// sequence number, when it is put; a timestamp set on [`put`](AdvancedPublisher::put)'s builder
/// replaces the publisher's time, as upstream's does.
///
/// # Example
/// ```no_run
/// # #[tokio::main]
/// # async fn main() {
/// use zenoh_ext::{AdvancedPublisherBuilderExt, CacheConfig, MissDetectionConfig};
/// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
/// let publisher = session
///     .declare_publisher("key/expression")
///     .cache(CacheConfig::default().max_samples(10))
///     .sample_miss_detection(
///         MissDetectionConfig::default().heartbeat(std::time::Duration::from_secs(1))
///     )
///     .publisher_detection()
///     .await
///     .unwrap();
/// publisher.put("Value").await.unwrap();
/// # }
/// ```
#[zenoh_macros::unstable]
pub struct AdvancedPublisher<'a> {
    // Dropped in the order the reference library retracts them: the plain publisher, then the
    // token, the beacon's job and the cache's queryable, and last the cache with the samples.
    publisher: Publisher<'a>,
    _entities: PublisherEntities<EngineHold>,
    stamps: Stamps,
}

#[zenoh_macros::unstable]
impl fmt::Debug for AdvancedPublisher<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdvancedPublisher")
            .field("publisher", &self.publisher)
            .field("cache", &self.stamps.block.cache().map(|_| ".."))
            .finish_non_exhaustive()
    }
}

#[zenoh_macros::unstable]
impl<'a> AdvancedPublisher<'a> {
    #[zenoh_macros::unstable]
    fn new(conf: AdvancedPublisherBuilder<'_, 'a, '_>) -> ZResult<Self> {
        let key_expr = conf.pub_key_expr?;
        let meta = match conf.meta_key_expr {
            Some(meta) => Some(meta?),
            None => None,
        };
        let options = conf.asked.host_options(meta.as_ref())?;
        let host = SessionHost::of(conf.session)?;
        // Refused before anything is declared.
        let plan = PublisherPlan::check(
            key_expr.as_str(),
            options,
            host.zid(),
            host.clock().is_stamping(),
        )
        .map_err(|error| declaration_error(&key_expr, error))?;
        let publisher = declare_stamping(
            conf.session
                .declare_publisher(key_expr.clone())
                .encoding(conf.encoding)
                .allowed_destination(conf.destination)
                .reliability(conf.reliability)
                .congestion_control(conf.congestion_control)
                .priority(conf.priority)
                .express(conf.is_express),
        )?;
        // A refusal retracts what the host declared, and the plain publisher with it. The plain
        // publisher's id is its write filter's on each engine that keeps a filter for it; a
        // router's engine keeps none and gates no link, so it refuses a gate whatever it is named.
        let eid = publisher.id().eid();
        let (block, entities) =
            PublisherEntities::declare(host.engine(), plan, eid, Some(eid), refused)
                .map_err(|error| declaration_error(&key_expr, error))?;
        Ok(AdvancedPublisher {
            publisher,
            _entities: entities,
            stamps: Stamps { block, host },
        })
    }

    /// Returns the [`EntityGlobalId`] of this Publisher.
    ///
    /// Wraps [`Publisher::id`](zenoh::pubsub::Publisher::id) method
    #[zenoh_macros::unstable]
    pub fn id(&self) -> EntityGlobalId {
        self.publisher.id()
    }

    /// Returns the [`KeyExpr`] of this Publisher.
    ///
    /// Wraps [`Publisher::key_expr`](zenoh::pubsub::Publisher::key_expr) method
    #[inline]
    #[zenoh_macros::unstable]
    pub fn key_expr(&self) -> &KeyExpr<'a> {
        self.publisher.key_expr()
    }

    /// Get the [`Encoding`] used when publishing data.
    ///
    /// Wraps [`Publisher::encoding`](zenoh::pubsub::Publisher::encoding) method
    #[inline]
    #[zenoh_macros::unstable]
    pub fn encoding(&self) -> &Encoding {
        self.publisher.encoding()
    }

    /// Get the `congestion_control` applied when routing the data.
    ///
    /// Wraps [`Publisher::congestion_control`](zenoh::pubsub::Publisher::congestion_control) method
    #[inline]
    #[zenoh_macros::unstable]
    pub fn congestion_control(&self) -> CongestionControl {
        self.publisher.congestion_control()
    }

    /// Get the priority of the written data.
    ///
    /// Wraps [`Publisher::priority`](zenoh::pubsub::Publisher::priority) method
    #[inline]
    #[zenoh_macros::unstable]
    pub fn priority(&self) -> Priority {
        self.publisher.priority()
    }

    /// Put data.
    ///
    /// Wraps [`Publisher::put`](zenoh::pubsub::Publisher::put) method
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    /// use zenoh_ext::AdvancedPublisherBuilderExt;
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let publisher = session.declare_publisher("key/expression").advanced().await.unwrap();
    /// publisher.put("value").await.unwrap();
    /// # }
    /// ```
    #[inline]
    #[zenoh_macros::unstable]
    pub fn put<IntoZBytes>(&self, payload: IntoZBytes) -> AdvancedPublisherPutBuilder<'_>
    where
        IntoZBytes: Into<ZBytes>,
    {
        AdvancedPublicationBuilder {
            builder: self.publisher.put(payload),
            stamps: &self.stamps,
            given: None,
        }
    }

    /// Delete data.
    ///
    /// Wraps [`Publisher::delete`](zenoh::pubsub::Publisher::delete) method
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    /// use zenoh_ext::AdvancedPublisherBuilderExt;
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let publisher = session.declare_publisher("key/expression").advanced().await.unwrap();
    /// publisher.delete().await.unwrap();
    /// # }
    /// ```
    #[zenoh_macros::unstable]
    pub fn delete(&self) -> AdvancedPublisherDeleteBuilder<'_> {
        AdvancedPublicationBuilder {
            builder: self.publisher.delete(),
            stamps: &self.stamps,
            given: None,
        }
    }

    /// Return the [`MatchingStatus`](zenoh::matching::MatchingStatus) of the publisher.
    ///
    /// Wraps [`Publisher::matching_status`](zenoh::pubsub::Publisher::matching_status) method.
    ///
    /// [`MatchingStatus::matching`](zenoh::matching::MatchingStatus::matching)
    /// will return true if there exist Subscribers matching the Publisher's key expression and false otherwise.
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    /// use zenoh_ext::AdvancedPublisherBuilderExt;
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let publisher = session.declare_publisher("key/expression").advanced().await.unwrap();
    /// let matching_subscribers: bool = publisher
    ///     .matching_status()
    ///     .await
    ///     .unwrap()
    ///     .matching();
    /// # }
    /// ```
    #[zenoh_macros::unstable]
    pub fn matching_status(&self) -> impl Resolve<ZResult<zenoh::matching::MatchingStatus>> + '_ {
        self.publisher.matching_status()
    }

    /// Return a [`MatchingListener`](zenoh::matching::MatchingStatus) for this Publisher.
    ///
    /// Wraps [`Publisher::matching_listener`](zenoh::pubsub::Publisher::matching_listener) method.
    ///
    /// The [`MatchingListener`](zenoh::matching::MatchingStatus) that will send a notification each time
    /// the [`MatchingStatus`](zenoh::matching::MatchingStatus) of the Publisher changes.
    ///
    /// # Examples
    /// ```no_run
    /// # #[tokio::main]
    /// # async fn main() {
    /// use zenoh_ext::AdvancedPublisherBuilderExt;
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let publisher = session.declare_publisher("key/expression").advanced().await.unwrap();
    /// let matching_listener = publisher.matching_listener().await.unwrap();
    /// while let Ok(matching_status) = matching_listener.recv_async().await {
    ///     if matching_status.matching() {
    ///         println!("Publisher has matching subscribers.");
    ///     } else {
    ///         println!("Publisher has NO MORE matching subscribers.");
    ///     }
    /// }
    /// # }
    /// ```
    #[zenoh_macros::unstable]
    pub fn matching_listener(
        &self,
    ) -> zenoh::matching::MatchingListenerBuilder<'_, zenoh::handlers::DefaultHandler> {
        self.publisher.matching_listener()
    }

    /// Undeclares the [`Publisher`], informing the network that it needn't optimize publications for its key expression anymore.
    ///
    /// Wraps [`Publisher::undeclare`](zenoh::pubsub::Publisher::undeclare) method
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    /// use zenoh_ext::AdvancedPublisherBuilderExt;
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let publisher = session.declare_publisher("key/expression").advanced().await.unwrap();
    /// publisher.undeclare().await.unwrap();
    /// # }
    /// ```
    #[zenoh_macros::unstable]
    pub fn undeclare(self) -> PublisherUndeclaration<'a> {
        self.publisher.undeclare()
    }
}

/// What a host names an entity the session's engine refused. The zenoh API reports no result code,
/// so the code is none and [`declaration_error`] reads the entity alone.
fn refused(entity: &'static str) -> AdvancedPublisherError {
    AdvancedPublisherError::Plane { entity, code: 0 }
}

/// The error a declaration on `key_expr` refused with `error` is reported by.
fn declaration_error(key_expr: &KeyExpr<'_>, error: AdvancedPublisherError) -> zenoh::Error {
    match error {
        AdvancedPublisherError::TimestampingDisabled => zerror!(
            "Cannot create AdvancedPublisher {} with Sequencing::Timestamp: \
             the 'timestamping' setting must be enabled in the Zenoh configuration.",
            key_expr,
        )
        .into(),
        AdvancedPublisherError::Plane { entity, .. } => zerror!(
            "Cannot create AdvancedPublisher {}: the session's engine refused its {}",
            key_expr,
            entity,
        )
        .into(),
        #[cfg(feature = "link-history-gate")]
        AdvancedPublisherError::LinkGateWithoutCache => zerror!(
            "Cannot create AdvancedPublisher {}: a link gate opens on the cache's answer, and no \
             cache was asked",
            key_expr,
        )
        .into(),
        #[cfg(feature = "link-history-gate")]
        AdvancedPublisherError::LinkGate(refusal) => zerror!(
            "Cannot create AdvancedPublisher {}: the session's engine refused its link gate: {}",
            key_expr,
            refusal,
        )
        .into(),
        error => zerror!("Cannot create AdvancedPublisher {}: {:?}", key_expr, error).into(),
    }
}

/// Send one stamped sample through `builder`, its plain publisher's, with the stamps `wire`
/// carries, its timestamp the one the caller `given` the builder where it gave one; a refusal of
/// the send is kept in `failed`, for the put to report as it is.
fn send<B>(
    builder: B,
    wire: &PublishOptions<'_>,
    given: Option<Option<Timestamp>>,
    failed: &mut Option<zenoh::Error>,
) -> Result<usize, PublishError>
where
    B: TimestampBuilderTrait + SampleBuilderTrait + Wait<To = ZResult<()>>,
{
    let (stamped, source_info) = stamps_of(wire);
    let timestamp = given.unwrap_or(stamped);
    builder
        .timestamp(timestamp)
        .source_info(source_info)
        .wait()
        .map(|()| 0)
        .map_err(|error| {
            *failed = Some(error);
            PublishError::TransportUnavailable
        })
}

/// What a put answers: the refusal of its send as the plain publisher gave it, or the block's.
fn outcome(sent: Result<usize, PublishError>, failed: Option<zenoh::Error>) -> ZResult<()> {
    match (sent, failed) {
        (Ok(_), _) => Ok(()),
        (Err(_), Some(error)) => Err(error),
        (Err(error), None) => Err(zerror!("{}", error).into()),
    }
}

#[zenoh_macros::unstable]
pub type AdvancedPublisherPutBuilder<'a> = AdvancedPublicationBuilder<'a, PublicationBuilderPut>;
#[zenoh_macros::unstable]
pub type AdvancedPublisherDeleteBuilder<'a> =
    AdvancedPublicationBuilder<'a, PublicationBuilderDelete>;

#[must_use = "Resolvables do nothing unless you resolve them using `.await` or `zenoh::Wait::wait`"]
#[derive(Clone)]
#[zenoh_macros::unstable]
pub struct AdvancedPublicationBuilder<'a, P> {
    builder: PublicationBuilder<&'a Publisher<'a>, P>,
    stamps: &'a Stamps,
    /// The timestamp the caller set, `None` when it set none: upstream's publisher stamps the
    /// builder and a timestamp set on it after replaces the stamp, `None` included
    /// (`zenoh-ext/src/advanced_publisher.rs` @ `builder = builder.timestamp(hlc.new_timestamp());`).
    given: Option<Option<Timestamp>>,
}

#[zenoh_macros::unstable]
impl<P> fmt::Debug for AdvancedPublicationBuilder<'_, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdvancedPublicationBuilder")
            .field("builder", &"..")
            .field("has_cache", &self.stamps.block.cache().is_some())
            .finish()
    }
}

#[zenoh_macros::internal_trait]
#[zenoh_macros::unstable]
impl EncodingBuilderTrait for AdvancedPublicationBuilder<'_, PublicationBuilderPut> {
    /// Set the [`Encoding`]
    #[zenoh_macros::unstable]
    fn encoding<T: Into<Encoding>>(self, encoding: T) -> Self {
        Self {
            builder: self.builder.encoding(encoding),
            ..self
        }
    }
}

#[zenoh_macros::unstable]
impl<P> AdvancedPublicationBuilder<'_, P> {
    /// Sets an optional attachment to be sent along with the publication.
    ///
    /// The argument is converted via [`OptionZBytes`], which supports both `T: Into<ZBytes>`
    /// and `Option<T>` where `T: Into<ZBytes>`.
    pub fn attachment<TA: Into<OptionZBytes>>(self, attachment: TA) -> Self {
        let attachment: OptionZBytes = attachment.into();
        Self {
            builder: self.builder.attachment(attachment),
            ..self
        }
    }
}

#[zenoh_macros::internal_trait]
#[zenoh_macros::unstable]
impl<P> TimestampBuilderTrait for AdvancedPublicationBuilder<'_, P> {
    /// Sets an optional timestamp to be sent along with the publication.
    #[zenoh_macros::unstable]
    fn timestamp<TS: Into<Option<Timestamp>>>(self, timestamp: TS) -> Self {
        let timestamp = timestamp.into();
        Self {
            builder: self.builder.timestamp(timestamp),
            given: Some(timestamp),
            ..self
        }
    }
}

#[zenoh_macros::internal_trait]
#[zenoh_macros::unstable]
impl<P> TimestampInstrumentationBuilderTrait for AdvancedPublicationBuilder<'_, P> {
    #[zenoh_macros::unstable]
    fn timestamp_instrumentation<
        TS: Into<Option<zenoh::timestamp_stack::TimestampInstrumentation>>,
    >(
        self,
        instrumentation: TS,
    ) -> Self {
        Self {
            builder: self.builder.timestamp_instrumentation(instrumentation),
            ..self
        }
    }
}

#[zenoh_macros::unstable]
impl<P> Resolvable for AdvancedPublicationBuilder<'_, P> {
    type To = ZResult<()>;
}

#[zenoh_macros::unstable]
impl Wait for AdvancedPublisherPutBuilder<'_> {
    #[inline]
    #[zenoh_macros::unstable]
    fn wait(self) -> <Self as Resolvable>::To {
        // What the cache keeps of the put: its payload, its encoding and its attachment.
        let sample = Sample::from(&self.builder);
        let payload = sample.payload().to_bytes();
        let attachment = sample.attachment().map(ZBytes::to_bytes);
        let (mut failed, given) = (None, self.given);
        let kept = given.flatten().as_ref().map(timestamp_hint);
        let mut options = AdvancedPutOptions::default();
        if let Some(encoding) = encoding_hint(sample.encoding()) {
            options = options.with_encoding(encoding);
        }
        if let Some(attachment) = &attachment {
            options = options.with_attachment_lent(attachment);
        }
        // The caller's timestamp is the one the cache keeps too, as upstream's cache keeps the
        // builder's sample. A timestamp set to none sends the sample unstamped, and the cache,
        // whose every sample is stamped, keeps it with the publisher's stamp.
        if let Some(kept) = &kept {
            options = options.with_timestamp(kept);
        }
        let builder = self.builder;
        let sent = self.stamps.block.put_with(
            SessionClock(&self.stamps.host),
            &payload,
            options,
            |_, wire| send(builder, &wire, given, &mut failed),
        );
        outcome(sent, failed)
    }
}

#[zenoh_macros::unstable]
impl Wait for AdvancedPublisherDeleteBuilder<'_> {
    #[inline]
    #[zenoh_macros::unstable]
    fn wait(self) -> <Self as Resolvable>::To {
        let (mut failed, given) = (None, self.given);
        let kept = given.flatten().as_ref().map(timestamp_hint);
        let builder = self.builder;
        let sent = self.stamps.block.delete_at(
            SessionClock(&self.stamps.host),
            kept.as_ref(),
            |_, wire| send(builder, &wire, given, &mut failed),
        );
        outcome(sent, failed)
    }
}

#[zenoh_macros::unstable]
impl IntoFuture for AdvancedPublisherPutBuilder<'_> {
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    #[zenoh_macros::unstable]
    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.wait())
    }
}

#[zenoh_macros::unstable]
impl IntoFuture for AdvancedPublisherDeleteBuilder<'_> {
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    #[zenoh_macros::unstable]
    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.wait())
    }
}

#[cfg(test)]
mod tests;
