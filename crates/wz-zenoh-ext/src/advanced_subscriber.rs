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
// src/advanced_subscriber.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one. The builders, the subscriber, the miss and its listener keep
// upstream's items and documentation; the ordering, the history and the recovery are
// `wz-ext-pubsub`'s, declared on the session's engine by the host the C ABIs run, so their rules
// are written once (docs/design/zenoh-ext-on-the-session-engine.md, section 5.2). The subscriber's
// undeclaration is a type of this crate, as its plain subscriber is the host's.

use std::{
    fmt,
    future::{IntoFuture, Ready},
    time::Duration,
};

use wz_ext_pubsub::advanced_subscriber::{
    AdvancedSubscriberOptions, Delivery, EngineSubscriber, HistoryConfig as HostHistory, HostError,
    Miss as HostMiss, PeriodicJobs, RecoveryConfig as HostRecovery,
    SampleMissListener as HostMissListener, SubscriberDetection,
};
use zenoh::{
    handlers::{locked, Callback, CallbackParameter, DefaultHandler, IntoHandler},
    internal::{
        advanced_host::{engine_locality, entity_global_id, EngineHold, SessionHost},
        zerror,
    },
    key_expr::KeyExpr,
    liveliness::LivelinessSubscriberBuilder,
    pubsub::SubscriberBuilder,
    sample::{Locality, Sample},
    session::{EntityGlobalId, WeakSession},
    Resolvable, Result as ZResult, Session, Wait, KE_ADV_PREFIX, KE_PUB, KE_STARSTAR,
};

#[derive(Debug, Default, Clone)]
/// Configure query for historical data for [`history`](crate::AdvancedSubscriberBuilder::history) method.
#[zenoh_macros::unstable]
pub struct HistoryConfig {
    liveliness: bool,
    max_samples: Option<usize>,
    max_age: Option<f64>,
}

#[zenoh_macros::unstable]
impl HistoryConfig {
    /// Enable detection of late joiner publishers and query for their historical data.
    ///
    /// Late joiner detection can only be achieved for [`AdvancedPublishers`](crate::AdvancedPublisher) that enable publisher_detection.
    /// History can only be retransmitted by [`AdvancedPublishers`](crate::AdvancedPublisher) that enable [`cache`](crate::AdvancedPublisherBuilder::cache).
    #[inline]
    #[zenoh_macros::unstable]
    pub fn detect_late_publishers(mut self) -> Self {
        self.liveliness = true;
        self
    }

    /// Specify how many samples to query for each resource.
    ///
    /// Builder will fail if `max_samples` is set to zero.
    #[zenoh_macros::unstable]
    pub fn max_samples(mut self, depth: usize) -> Self {
        self.max_samples = Some(depth);
        self
    }

    /// Specify the maximum age of samples to query.
    ///
    /// Builder will fail if `max_age` is set to zero.
    #[zenoh_macros::unstable]
    pub fn max_age(mut self, seconds: f64) -> Self {
        self.max_age = Some(seconds);
        self
    }

    /// The bounds refused before anything is declared: a zero one, as upstream's builder refuses
    /// it, and an age that is not a number of seconds a window can start at, which upstream would
    /// write into its selector as it is.
    fn check(&self) -> ZResult<()> {
        if self.max_samples == Some(0) {
            return Err(zerror!("max_samples must not be zero").into());
        }
        match self.max_age {
            Some(age) if age == 0.0 => Err(zerror!("max_age must not be zero").into()),
            Some(age) if age.is_nan() || age < 0.0 => {
                Err(zerror!("max_age must be a positive number of seconds, not {}", age).into())
            }
            _ => Ok(()),
        }
    }

    /// The history in the terms of the host that asks for it, once [`Self::check`] passed.
    fn host_config(&self) -> HostHistory {
        let mut config = HostHistory::new();
        if let Some(depth) = self.max_samples {
            config = config.max_samples(depth);
        }
        if let Some(seconds) = self.max_age {
            config = config.max_age(seconds);
        }
        config.detect_late_publishers = self.liveliness;
        config
    }
}

#[derive(Debug, Default, Clone, Copy)]
/// Configure retransmission.
#[zenoh_macros::unstable]
pub struct RecoveryConfig<const CONFIGURED: bool = true> {
    periodic_queries: Option<Duration>,
    heartbeat: bool,
    retention_period: Option<Duration>,
}

#[zenoh_macros::unstable]
impl RecoveryConfig<false> {
    /// Enable periodic queries for not yet received Samples and specify their period.
    ///
    /// This allows retrieving the last Sample(s) if the last Sample(s) is/are lost.
    /// So it is useful for sporadic publications but useless for periodic publications
    /// with a period smaller or equal to this period.
    /// Retransmission can only be achieved by [`AdvancedPublishers`](crate::AdvancedPublisher)
    /// that enable [`cache`](crate::AdvancedPublisherBuilder::cache) and
    /// [`sample_miss_detection`](crate::AdvancedPublisherBuilder::sample_miss_detection).
    #[zenoh_macros::unstable]
    #[inline]
    pub fn periodic_queries(self, period: Duration) -> RecoveryConfig<true> {
        RecoveryConfig {
            periodic_queries: Some(period),
            heartbeat: false,
            retention_period: self.retention_period,
        }
    }

    /// Subscribe to heartbeats of [`AdvancedPublishers`](crate::AdvancedPublisher).
    ///
    /// This allows receiving the last published Sample's sequence number and check for misses.
    /// Heartbeat subscriber must be paired with [`AdvancedPublishers`](crate::AdvancedPublisher)
    /// that enable [`cache`](crate::AdvancedPublisherBuilder::cache) and
    /// [`sample_miss_detection`](crate::AdvancedPublisherBuilder::sample_miss_detection) with
    /// [`heartbeat`](crate::MissDetectionConfig::heartbeat) or
    /// [`sporadic_heartbeat`](crate::MissDetectionConfig::sporadic_heartbeat).
    #[zenoh_macros::unstable]
    #[inline]
    pub fn heartbeat(self) -> RecoveryConfig<true> {
        RecoveryConfig {
            periodic_queries: None,
            heartbeat: true,
            retention_period: self.retention_period,
        }
    }
}

#[zenoh_macros::unstable]
impl<const CONFIGURED: bool> RecoveryConfig<CONFIGURED> {
    /// Set the retention period of publishers last Sample state (default to 1h).
    #[zenoh_macros::unstable]
    #[inline]
    pub fn retention_period(mut self, period: Duration) -> RecoveryConfig<CONFIGURED> {
        self.retention_period = Some(period);
        self
    }

    /// The retransmission in the terms of the host that asks for it: the one trigger chosen and
    /// the retention period, the host's default where none was given.
    fn host_config(&self) -> HostRecovery {
        let config = match (self.periodic_queries, self.heartbeat) {
            (Some(period), _) => HostRecovery::<false>::new().with_periodic_queries(period),
            (None, true) => HostRecovery::<false>::new().with_heartbeat(),
            (None, false) => HostRecovery::<true>::new(),
        };
        match self.retention_period {
            Some(period) => config.with_retention_period(period),
            None => config,
        }
    }
}

/// What a builder of an advanced subscriber was asked for beyond its plain subscriber, as
/// upstream's setters record it. Its query target is upstream's `All`, which the host sends on
/// every get and upstream's builder offers no setter of.
#[derive(Debug, Clone)]
struct Asked {
    origin: Locality,
    retransmission: Option<RecoveryConfig>,
    query_timeout: Duration,
    history: Option<HistoryConfig>,
    liveliness: bool,
}

impl Default for Asked {
    fn default() -> Self {
        Self {
            origin: Locality::default(),
            retransmission: None,
            query_timeout: Duration::from_secs(10),
            history: None,
            liveliness: false,
        }
    }
}

impl Asked {
    /// The options the host is handed, with `meta` the detection metadata; refused as upstream's
    /// builder refuses a zero bound of the history, before anything is declared. The periodic gets
    /// run one job for each source, as upstream's do.
    fn host_options(&self, meta: Option<&KeyExpr<'_>>) -> ZResult<AdvancedSubscriberOptions> {
        if let Some(history) = &self.history {
            history.check()?;
        }
        let mut options =
            AdvancedSubscriberOptions::default().with_periodic_jobs(PeriodicJobs::PerSource);
        options.allowed_origin = engine_locality(self.origin);
        options.recovery = self
            .retransmission
            .as_ref()
            .map(RecoveryConfig::host_config);
        options.history = self.history.as_ref().map(HistoryConfig::host_config);
        options.query_timeout = self.query_timeout;
        if self.liveliness {
            let detection = SubscriberDetection::new();
            options.subscriber_detection = Some(match meta {
                Some(meta) => detection.with_metadata(meta.as_str()),
                None => detection,
            });
        }
        Ok(options)
    }
}

/// The builder of an [`AdvancedSubscriber`], allowing to configure it.
#[zenoh_macros::unstable]
pub struct AdvancedSubscriberBuilder<'a, 'b, 'c, Handler, const BACKGROUND: bool = false> {
    session: &'a Session,
    key_expr: ZResult<KeyExpr<'b>>,
    meta_key_expr: Option<ZResult<KeyExpr<'c>>>,
    asked: Asked,
    handler: Handler,
}

#[zenoh_macros::unstable]
impl<Handler, const BACKGROUND: bool> fmt::Debug
    for AdvancedSubscriberBuilder<'_, '_, '_, Handler, BACKGROUND>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdvancedSubscriberBuilder")
            .field("session", &"..")
            .field("key_expr", &self.key_expr)
            .field("origin", &self.asked.origin)
            .field("retransmission", &self.asked.retransmission)
            .field("query_timeout", &self.asked.query_timeout)
            .field("history", &self.asked.history)
            .field("liveliness", &self.asked.liveliness)
            .field("meta_key_expr", &self.meta_key_expr)
            .field("handler", &"..")
            .field("background", &BACKGROUND)
            .finish()
    }
}

#[zenoh_macros::unstable]
impl<'a, 'b, Handler> AdvancedSubscriberBuilder<'a, 'b, '_, Handler> {
    #[zenoh_macros::unstable]
    pub(crate) fn new(builder: SubscriberBuilder<'a, 'b, Handler>) -> Self {
        AdvancedSubscriberBuilder {
            session: builder.session,
            key_expr: builder.key_expr,
            meta_key_expr: None,
            asked: Asked {
                origin: builder.origin,
                ..Asked::default()
            },
            handler: builder.handler,
        }
    }
}

#[zenoh_macros::unstable]
impl<'a, 'b, 'c> AdvancedSubscriberBuilder<'a, 'b, 'c, DefaultHandler> {
    /// Add callback to AdvancedSubscriber.
    #[inline]
    #[zenoh_macros::unstable]
    pub fn callback<F>(self, callback: F) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Callback<Sample>>
    where
        F: Fn(Sample) + Send + Sync + 'static,
    {
        self.with(Callback::from(callback))
    }

    /// Add callback to `AdvancedSubscriber`.
    ///
    /// Using this guarantees that your callback will never be called concurrently.
    /// If your callback is also accepted by the [`callback`](AdvancedSubscriberBuilder::callback) method, we suggest you use it instead of `callback_mut`
    #[inline]
    #[zenoh_macros::unstable]
    pub fn callback_mut<F>(
        self,
        callback: F,
    ) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Callback<Sample>>
    where
        F: FnMut(Sample) + Send + Sync + 'static,
    {
        self.callback(locked(callback))
    }

    /// Make the built AdvancedSubscriber an [`AdvancedSubscriber`](AdvancedSubscriber).
    #[inline]
    #[zenoh_macros::unstable]
    pub fn with<Handler>(self, handler: Handler) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Handler>
    where
        Handler: IntoHandler<Sample>,
    {
        AdvancedSubscriberBuilder {
            session: self.session,
            key_expr: self.key_expr,
            meta_key_expr: self.meta_key_expr,
            asked: self.asked,
            handler,
        }
    }
}

#[zenoh_macros::unstable]
impl<'a, 'b, 'c> AdvancedSubscriberBuilder<'a, 'b, 'c, Callback<Sample>> {
    /// Make the subscriber run in background until the session is closed.
    ///
    /// Background builder doesn't return a `AdvancedSubscriber` object anymore.
    pub fn background(self) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Callback<Sample>, true> {
        AdvancedSubscriberBuilder {
            session: self.session,
            key_expr: self.key_expr,
            meta_key_expr: self.meta_key_expr,
            asked: self.asked,
            handler: self.handler,
        }
    }
}

#[zenoh_macros::unstable]
impl<'a, 'c, Handler, const BACKGROUND: bool>
    AdvancedSubscriberBuilder<'a, '_, 'c, Handler, BACKGROUND>
{
    /// Restrict the matching publications that will be received by this [`Subscriber`](zenoh::pubsub::Subscriber) to the ones that have the given [`Locality`](zenoh::sample::Locality).
    #[zenoh_macros::unstable]
    #[inline]
    pub fn allowed_origin(mut self, origin: Locality) -> Self {
        self.asked.origin = origin;
        self
    }

    /// Ask for retransmission of detected lost Samples.
    ///
    /// Retransmission can only be achieved by [`AdvancedPublishers`](crate::AdvancedPublisher)
    /// that enable [`cache`](crate::AdvancedPublisherBuilder::cache) and
    /// [`sample_miss_detection`](crate::AdvancedPublisherBuilder::sample_miss_detection).
    #[zenoh_macros::unstable]
    #[inline]
    pub fn recovery(mut self, conf: RecoveryConfig) -> Self {
        self.asked.retransmission = Some(conf);
        self
    }

    /// Change the timeout to be used for queries (history, retransmission).
    #[zenoh_macros::unstable]
    #[inline]
    pub fn query_timeout(mut self, query_timeout: Duration) -> Self {
        self.asked.query_timeout = query_timeout;
        self
    }

    /// Enable query for historical data.
    ///
    /// History can only be retransmitted by [`AdvancedPublishers`](crate::AdvancedPublisher) that enable [`cache`](crate::AdvancedPublisherBuilder::cache).
    #[zenoh_macros::unstable]
    #[inline]
    pub fn history(mut self, config: HistoryConfig) -> Self {
        self.asked.history = Some(config);
        self
    }

    /// Allow this subscriber to be detected through liveliness.
    #[zenoh_macros::unstable]
    pub fn subscriber_detection(mut self) -> Self {
        self.asked.liveliness = true;
        self
    }

    /// A key expression added to the liveliness token key expression.
    ///
    /// It can be used to convey metadata.
    #[zenoh_macros::unstable]
    pub fn subscriber_detection_metadata<TryIntoKeyExpr>(mut self, meta: TryIntoKeyExpr) -> Self
    where
        TryIntoKeyExpr: TryInto<KeyExpr<'c>>,
        <TryIntoKeyExpr as TryInto<KeyExpr<'c>>>::Error: Into<zenoh::Error>,
    {
        self.meta_key_expr = Some(meta.try_into().map_err(Into::into));
        self
    }
}

#[zenoh_macros::unstable]
impl<Handler> Resolvable for AdvancedSubscriberBuilder<'_, '_, '_, Handler>
where
    Handler: IntoHandler<Sample>,
    Handler::Handler: Send,
{
    type To = ZResult<AdvancedSubscriber<Handler::Handler>>;
}

#[zenoh_macros::unstable]
impl<Handler> Wait for AdvancedSubscriberBuilder<'_, '_, '_, Handler>
where
    Handler: IntoHandler<Sample> + Send,
    Handler::Handler: Send,
{
    #[zenoh_macros::unstable]
    fn wait(self) -> <Self as Resolvable>::To {
        AdvancedSubscriber::new(self)
    }
}

#[zenoh_macros::unstable]
impl<Handler> IntoFuture for AdvancedSubscriberBuilder<'_, '_, '_, Handler>
where
    Handler: IntoHandler<Sample> + Send,
    Handler::Handler: Send,
{
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    #[zenoh_macros::unstable]
    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.wait())
    }
}

#[zenoh_macros::unstable]
impl Resolvable for AdvancedSubscriberBuilder<'_, '_, '_, Callback<Sample>, true> {
    type To = ZResult<()>;
}

#[zenoh_macros::unstable]
impl Wait for AdvancedSubscriberBuilder<'_, '_, '_, Callback<Sample>, true> {
    #[zenoh_macros::unstable]
    fn wait(self) -> <Self as Resolvable>::To {
        let mut subscriber = AdvancedSubscriber::new(self)?;
        subscriber.set_background_impl(true);
        Ok(())
    }
}

#[zenoh_macros::unstable]
impl IntoFuture for AdvancedSubscriberBuilder<'_, '_, '_, Callback<Sample>, true> {
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    #[zenoh_macros::unstable]
    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.wait())
    }
}

/// [`Subscriber`](zenoh::pubsub::Subscriber) wrapper that provides advanced functionalities.
///
/// It is handed the history of the publishers' caches, detects and recovers the samples it
/// missed, and can be detected through liveliness.
///
/// It is declared on the session's engine, and dropped it retracts what it declared there, unless
/// it runs in the background.
#[zenoh_macros::unstable]
pub struct AdvancedSubscriber<Receiver> {
    // `None` once undeclared; in the background, let stand when dropped.
    subscriber: Option<EngineSubscriber<EngineHold>>,
    id: EntityGlobalId,
    key_expr: KeyExpr<'static>,
    session: WeakSession,
    receiver: Receiver,
    background: bool,
}

#[zenoh_macros::unstable]
impl<Receiver> fmt::Debug for AdvancedSubscriber<Receiver> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdvancedSubscriber")
            .field("id", &self.id)
            .field("key_expr", &self.key_expr)
            .field("receiver", &"..")
            .field("background", &self.background)
            .finish()
    }
}

#[zenoh_macros::unstable]
impl<Receiver> std::ops::Deref for AdvancedSubscriber<Receiver> {
    type Target = Receiver;
    fn deref(&self) -> &Self::Target {
        &self.receiver
    }
}

#[zenoh_macros::unstable]
impl<Receiver> std::ops::DerefMut for AdvancedSubscriber<Receiver> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.receiver
    }
}

#[zenoh_macros::unstable]
impl<Handler> AdvancedSubscriber<Handler> {
    fn new<H, const BACKGROUND: bool>(
        conf: AdvancedSubscriberBuilder<'_, '_, '_, H, BACKGROUND>,
    ) -> ZResult<Self>
    where
        H: IntoHandler<Sample, Handler = Handler> + Send,
    {
        let key_expr = conf.key_expr?.into_owned();
        let meta = match conf.meta_key_expr {
            Some(meta) => Some(meta?),
            None => None,
        };
        let options = conf.asked.host_options(meta.as_ref())?;
        let heartbeat = options
            .recovery
            .as_ref()
            .is_some_and(|recovery| recovery.heartbeat());
        let host = SessionHost::of(conf.session)?;
        let (callback, receiver) = conf.handler.into_handler();
        let reader = host.sample_reader();
        // The engine hands each sample in its own view, read into this crate's as the session's
        // own subscribers read theirs.
        let subscriber = EngineSubscriber::declare(
            host.engine(),
            key_expr.as_str(),
            options,
            move |delivery: Delivery<'_>| match reader.sample_of(&delivery.view()) {
                Ok(sample) => callback.call(sample),
                Err(error) => tracing::error!("a sample could not be delivered: {error}"),
            },
        )
        .map_err(|refused| declaration_error(&key_expr, refused))?;
        if let Err(refused) =
            heartbeat_refusal(heartbeat, subscriber.heartbeat_channel_is_live(), &key_expr)
        {
            let _ = subscriber.undeclare();
            return Err(refused);
        }
        let id = entity_global_id(&subscriber.id())?;
        Ok(AdvancedSubscriber {
            subscriber: Some(subscriber),
            id,
            key_expr,
            session: conf.session.downgrade(),
            receiver,
            background: false,
        })
    }

    /// Returns the [`EntityGlobalId`] of this AdvancedSubscriber.
    #[zenoh_macros::unstable]
    pub fn id(&self) -> EntityGlobalId {
        self.id
    }

    /// Returns the [`KeyExpr`] this subscriber subscribes to.
    #[zenoh_macros::unstable]
    pub fn key_expr(&self) -> &KeyExpr<'static> {
        &self.key_expr
    }

    /// Returns a reference to this subscriber's handler.
    ///
    /// An handler is anything that implements [`zenoh::handlers::IntoHandler`].
    /// The default handler is [`zenoh::handlers::DefaultHandler`].
    #[zenoh_macros::unstable]
    pub fn handler(&self) -> &Handler {
        &self.receiver
    }

    /// Returns a mutable reference to this subscriber's handler.
    ///
    /// An handler is anything that implements [`zenoh::handlers::IntoHandler`].
    /// The default handler is [`zenoh::handlers::DefaultHandler`].
    #[zenoh_macros::unstable]
    pub fn handler_mut(&mut self) -> &mut Handler {
        &mut self.receiver
    }

    /// Declares a listener to detect missed samples.
    ///
    /// Missed samples can only be detected from [`AdvancedPublisher`](crate::AdvancedPublisher) that
    /// enable [`sample_miss_detection`](crate::AdvancedPublisherBuilder::sample_miss_detection).
    #[zenoh_macros::unstable]
    pub fn sample_miss_listener(&self) -> SampleMissListenerBuilder<'_, DefaultHandler> {
        SampleMissListenerBuilder {
            subscriber: self.subscriber.as_ref(),
            handler: DefaultHandler::default(),
        }
    }

    /// Declares a listener to detect matching publishers.
    ///
    /// Only [`AdvancedPublisher`](crate::AdvancedPublisher) that enable
    /// [`publisher_detection`](crate::AdvancedPublisherBuilder::publisher_detection) can be detected.
    #[zenoh_macros::unstable]
    pub fn detect_publishers(&self) -> LivelinessSubscriberBuilder<'_, '_, DefaultHandler> {
        self.session
            .liveliness()
            .declare_subscriber(&self.key_expr / KE_ADV_PREFIX / KE_PUB / KE_STARSTAR)
    }

    /// Undeclares this AdvancedSubscriber
    #[inline]
    #[zenoh_macros::unstable]
    pub fn undeclare(mut self) -> AdvancedSubscriberUndeclaration {
        AdvancedSubscriberUndeclaration {
            subscriber: self.subscriber.take(),
        }
    }

    fn set_background_impl(&mut self, background: bool) {
        self.background = background;
    }

    #[zenoh_macros::internal]
    pub fn set_background(&mut self, background: bool) {
        self.set_background_impl(background)
    }
}

#[zenoh_macros::unstable]
impl<Handler> Drop for AdvancedSubscriber<Handler> {
    fn drop(&mut self) {
        // Dropped, the host's subscriber retracts what it declared; in the background it is let
        // stand until the session closes.
        if self.background {
            if let Some(subscriber) = self.subscriber.take() {
                subscriber.background();
            }
        }
    }
}

/// A [`Resolvable`] returned by [`AdvancedSubscriber::undeclare`].
///
/// What the subscriber declared is retracted, and the callbacks it made have returned, once it
/// resolves.
#[zenoh_macros::unstable]
pub struct AdvancedSubscriberUndeclaration {
    subscriber: Option<EngineSubscriber<EngineHold>>,
}

#[zenoh_macros::unstable]
impl fmt::Debug for AdvancedSubscriberUndeclaration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdvancedSubscriberUndeclaration")
            .finish_non_exhaustive()
    }
}

#[zenoh_macros::unstable]
impl AdvancedSubscriberUndeclaration {
    /// Block in undeclare operation until all currently running instances of subscriber callbacks (if any) return.
    ///
    /// The host's undeclaration returns once its callbacks have, so this asks nothing more.
    pub fn wait_callbacks(self) -> Self {
        self
    }
}

#[zenoh_macros::unstable]
impl Resolvable for AdvancedSubscriberUndeclaration {
    type To = ZResult<()>;
}

#[zenoh_macros::unstable]
impl Wait for AdvancedSubscriberUndeclaration {
    fn wait(mut self) -> <Self as Resolvable>::To {
        if let Some(subscriber) = self.subscriber.take() {
            // A close of the session had already retracted it, which is no error, as upstream's
            // undeclaration of a subscriber of a closed session is none.
            let _ = subscriber.undeclare();
        }
        Ok(())
    }
}

#[zenoh_macros::unstable]
impl IntoFuture for AdvancedSubscriberUndeclaration {
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.wait())
    }
}

/// A heartbeat asked for and not subscribed refuses the subscriber, as upstream's declaration
/// fails with the declaration of its heartbeat subscriber: the host leaves the channel out where
/// the key it derives is one it does not send, and a subscriber that stood without it would read
/// as recovering by heartbeat.
fn heartbeat_refusal(asked: bool, subscribed: bool, key_expr: &KeyExpr<'_>) -> ZResult<()> {
    if asked && !subscribed {
        return Err(zerror!(
            "the heartbeat of the advanced subscriber on '{}' could not be subscribed",
            key_expr
        )
        .into());
    }
    Ok(())
}

/// The error a declaration on `key_expr` the host refused with `refused` is reported by.
fn declaration_error(key_expr: &KeyExpr<'_>, refused: HostError) -> zenoh::Error {
    match refused {
        HostError::HistoryBoundZero { knob } => zerror!("{} must not be zero", knob).into(),
        refused => zerror!("Cannot create AdvancedSubscriber {}: {}", key_expr, refused).into(),
    }
}

/// A struct that represent missed samples.
#[zenoh_macros::unstable]
#[derive(Debug, Clone)]
pub struct Miss {
    source: EntityGlobalId,
    nb: u32,
}

impl Miss {
    /// The source of missed samples.
    pub fn source(&self) -> EntityGlobalId {
        self.source
    }

    /// The number of missed samples.
    pub fn nb(&self) -> u32 {
        self.nb
    }

    /// The miss the host told, `None` for a source no session has.
    fn of(miss: &HostMiss) -> Option<Self> {
        Some(Self {
            source: entity_global_id(&miss.source()).ok()?,
            nb: miss.nb(),
        })
    }
}

impl CallbackParameter for Miss {
    type Message<'a> = Self;

    fn from_message(msg: Self::Message<'_>) -> Self {
        msg
    }
}

/// A listener to detect missed samples.
///
/// Missed samples can only be detected from [`AdvancedPublisher`](crate::AdvancedPublisher) that
/// enable [`sample_miss_detection`](crate::AdvancedPublisherBuilder::sample_miss_detection).
#[zenoh_macros::unstable]
pub struct SampleMissListener<Handler> {
    // `None` once undeclared; in the background, let stand when dropped.
    listener: Option<HostMissListener>,
    handler: Handler,
    background: bool,
}

#[zenoh_macros::unstable]
impl<Handler> fmt::Debug for SampleMissListener<Handler> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SampleMissListener")
            .field("handler", &"..")
            .field("background", &self.background)
            .finish()
    }
}

#[zenoh_macros::unstable]
impl<Handler> SampleMissListener<Handler> {
    #[inline]
    pub fn undeclare(mut self) -> SampleMissHandlerUndeclaration<Handler>
    where
        Handler: Send,
    {
        SampleMissHandlerUndeclaration {
            listener: self.listener.take(),
            _handler: std::marker::PhantomData,
        }
    }

    #[zenoh_macros::internal]
    pub fn set_background(&mut self, background: bool) {
        self.background = background;
    }
}

#[zenoh_macros::unstable]
impl<Handler> Drop for SampleMissListener<Handler> {
    fn drop(&mut self) {
        if self.background {
            if let Some(listener) = self.listener.take() {
                listener.background();
            }
        }
    }
}

#[zenoh_macros::unstable]
impl<Handler> std::ops::Deref for SampleMissListener<Handler> {
    type Target = Handler;

    fn deref(&self) -> &Self::Target {
        &self.handler
    }
}
#[zenoh_macros::unstable]
impl<Handler> std::ops::DerefMut for SampleMissListener<Handler> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.handler
    }
}

/// A [`Resolvable`] returned by [`SampleMissListener::undeclare`]
#[zenoh_macros::unstable]
pub struct SampleMissHandlerUndeclaration<Handler> {
    listener: Option<HostMissListener>,
    _handler: std::marker::PhantomData<fn() -> Handler>,
}

#[zenoh_macros::unstable]
impl<Handler> fmt::Debug for SampleMissHandlerUndeclaration<Handler> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SampleMissHandlerUndeclaration")
            .finish_non_exhaustive()
    }
}

impl<Handler> SampleMissHandlerUndeclaration<Handler> {
    /// Block in undeclare operation until all currently running instances of sample miss listener callback (if any) return.
    pub fn wait_callbacks(self) -> Self {
        // The host's retraction of a listener waits for a call of it in flight.
        self
    }
}

#[zenoh_macros::unstable]
impl<Handler> Resolvable for SampleMissHandlerUndeclaration<Handler> {
    type To = ZResult<()>;
}

#[zenoh_macros::unstable]
impl<Handler> Wait for SampleMissHandlerUndeclaration<Handler> {
    fn wait(mut self) -> <Self as Resolvable>::To {
        if let Some(listener) = self.listener.take() {
            listener.undeclare();
        }
        Ok(())
    }
}

#[zenoh_macros::unstable]
impl<Handler> IntoFuture for SampleMissHandlerUndeclaration<Handler> {
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.wait())
    }
}

/// A builder for initializing a [`SampleMissListener`].
#[zenoh_macros::unstable]
pub struct SampleMissListenerBuilder<'a, Handler, const BACKGROUND: bool = false> {
    subscriber: Option<&'a EngineSubscriber<EngineHold>>,
    handler: Handler,
}

#[zenoh_macros::unstable]
impl<Handler, const BACKGROUND: bool> fmt::Debug
    for SampleMissListenerBuilder<'_, Handler, BACKGROUND>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SampleMissListenerBuilder")
            .field("subscriber", &"..")
            .field("handler", &"..")
            .field("background", &BACKGROUND)
            .finish()
    }
}

#[zenoh_macros::unstable]
impl<'a> SampleMissListenerBuilder<'a, DefaultHandler> {
    /// Receive the sample miss notification with a callback.
    #[inline]
    #[zenoh_macros::unstable]
    pub fn callback<F>(self, callback: F) -> SampleMissListenerBuilder<'a, Callback<Miss>>
    where
        F: Fn(Miss) + Send + Sync + 'static,
    {
        self.with(Callback::from(callback))
    }

    /// Receive the sample miss notification with a mutable callback.
    #[inline]
    #[zenoh_macros::unstable]
    pub fn callback_mut<F>(self, callback: F) -> SampleMissListenerBuilder<'a, Callback<Miss>>
    where
        F: FnMut(Miss) + Send + Sync + 'static,
    {
        self.callback(locked(callback))
    }

    /// Receive the sample miss notification with a [`Handler`](IntoHandler).
    #[inline]
    #[zenoh_macros::unstable]
    pub fn with<Handler>(self, handler: Handler) -> SampleMissListenerBuilder<'a, Handler>
    where
        Handler: IntoHandler<Miss>,
    {
        SampleMissListenerBuilder {
            subscriber: self.subscriber,
            handler,
        }
    }
}

#[zenoh_macros::unstable]
impl<'a> SampleMissListenerBuilder<'a, Callback<Miss>> {
    /// Make the sample miss notification run in the background until the advanced subscriber is undeclared.
    ///
    /// Background builder doesn't return a `SampleMissHandler` object anymore.
    #[zenoh_macros::unstable]
    pub fn background(self) -> SampleMissListenerBuilder<'a, Callback<Miss>, true> {
        SampleMissListenerBuilder {
            subscriber: self.subscriber,
            handler: self.handler,
        }
    }
}

/// The listener of the host's subscriber `subscriber` that hands each miss to `callback`.
fn host_listener(
    subscriber: Option<&EngineSubscriber<EngineHold>>,
    callback: Callback<Miss>,
) -> ZResult<HostMissListener> {
    let subscriber = subscriber.ok_or_else(|| zerror!("the advanced subscriber is undeclared"))?;
    Ok(subscriber.sample_miss_listener(move |miss: HostMiss| {
        if let Some(miss) = Miss::of(&miss) {
            callback.call(miss);
        }
    }))
}

#[zenoh_macros::unstable]
impl<Handler> Resolvable for SampleMissListenerBuilder<'_, Handler>
where
    Handler: IntoHandler<Miss> + Send,
    Handler::Handler: Send,
{
    type To = ZResult<SampleMissListener<Handler::Handler>>;
}

#[zenoh_macros::unstable]
impl<Handler> Wait for SampleMissListenerBuilder<'_, Handler>
where
    Handler: IntoHandler<Miss> + Send,
    Handler::Handler: Send,
{
    #[zenoh_macros::unstable]
    fn wait(self) -> <Self as Resolvable>::To {
        let (callback, handler) = self.handler.into_handler();
        Ok(SampleMissListener {
            listener: Some(host_listener(self.subscriber, callback)?),
            handler,
            background: false,
        })
    }
}

#[zenoh_macros::unstable]
impl<Handler> IntoFuture for SampleMissListenerBuilder<'_, Handler>
where
    Handler: IntoHandler<Miss> + Send,
    Handler::Handler: Send,
{
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    #[zenoh_macros::unstable]
    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.wait())
    }
}

#[zenoh_macros::unstable]
impl Resolvable for SampleMissListenerBuilder<'_, Callback<Miss>, true> {
    type To = ZResult<()>;
}

#[zenoh_macros::unstable]
impl Wait for SampleMissListenerBuilder<'_, Callback<Miss>, true> {
    #[zenoh_macros::unstable]
    fn wait(self) -> <Self as Resolvable>::To {
        let (callback, _) = self.handler.into_handler();
        host_listener(self.subscriber, callback)?.background();
        Ok(())
    }
}

#[zenoh_macros::unstable]
impl IntoFuture for SampleMissListenerBuilder<'_, Callback<Miss>, true> {
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    #[zenoh_macros::unstable]
    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.wait())
    }
}

#[cfg(test)]
mod tests;
