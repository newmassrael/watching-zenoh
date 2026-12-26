// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session a driver role plays on, as far as two engines carry it the same way.
//!
//! The tokio engine's session (`TokioSession`) plays every role. The zenoh API's session over the
//! cooperative engine (`engine-coop`, `--coop-engine` beside a document flag) plays the roles
//! written over [`DriverSession`] alone: one body for both engines, instantiated once for each
//! (`super::Plays`).
//!
//! The advanced entities and the group are the tokio engine's own on that engine and zenoh-ext's
//! over the zenoh API on the cooperative one (`wz::zenoh_family::zenoh_ext`): a role reads its keys
//! into one ask (`PublisherAsk`, `SubscriberAsk`, `GroupMemberAsk`), which each engine maps onto its
//! options.

use std::any::Any;
#[cfg(any(feature = "scouting-active", feature = "group"))]
use std::future::Future;

use wz::runtime_tokio::declare::LivelinessSampleKind;
use wz::runtime_tokio::query_sink::AnswerParts;
use wz::runtime_tokio::reply_sink::ReplyKind;
use wz::runtime_tokio::runtime_impl::{TokioRuntime, TokioTime};
use wz::runtime_tokio::sample::SampleKind;
use wz::runtime_tokio::session::{
    BufferedDrainStage, LivelinessGetOptions, LivelinessOptions, LivelinessSubscriberOptions,
    PublishOptions, Querier, QueryOptions, QueryableOptions, SubscribeOptions, TokioSession,
};
use wz::runtime_tokio::sink::SampleRef;
use wz::runtime_tokio::Reliability;

#[cfg(feature = "advanced")]
use super::roles::advanced_publish::PublisherAsk;
#[cfg(feature = "advanced")]
use super::roles::advanced_subscribe::{Recovery, SubscriberAsk};
#[cfg(feature = "group")]
use super::roles::group_member::GroupMemberAsk;
#[cfg(feature = "scouting-active")]
use super::survey::{Heard, SurveyAsk, Surveyed};
use super::{Ctx, Play, RoleDef};

/// The functions of a role written over [`DriverSession`] alone, `Plays` that play it on
/// every engine the build carries: `both_engines!(run)` for a generic
/// `async fn run<S>(ctx: Ctx<S>)`.
macro_rules! both_engines {
    ($run:path) => {{
        fn on_tokio(ctx: $crate::sessions_driver::Ctx) -> $crate::sessions_driver::Play {
            Box::pin($run(ctx))
        }
        #[cfg(feature = "engine-coop")]
        fn on_coop(
            ctx: $crate::sessions_driver::Ctx<$crate::sessions_driver::CoopSession>,
        ) -> $crate::sessions_driver::Play {
            Box::pin($run(ctx))
        }
        $crate::sessions_driver::Plays {
            tokio: on_tokio,
            #[cfg(feature = "engine-coop")]
            coop: on_coop,
        }
    }};
}
pub(crate) use both_engines;

/// The zenoh API's session, which the cooperative engine runs in a build with `engine-coop`.
#[cfg(feature = "engine-coop")]
pub(crate) type CoopSession = wz::zenoh_family::zenoh::Session;

/// A sample or a reply as a role prints or forwards it.
pub(crate) struct Seen<'a> {
    pub(crate) key: &'a str,
    pub(crate) kind: SeenKind,
    pub(crate) payload: &'a [u8],
}

/// What a sample or a reply carries. Its `Debug` is the word a role's line prints, the one the
/// tokio engine's kinds have always printed, so a line reads the same on either engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SeenKind {
    Put,
    Del,
    /// A reply that carries an error.
    Err,
}

/// What a declaration hands back: the role keeps it for as long as it is to stand.
pub(crate) type Held = Box<dyn Any>;

/// An advanced subscriber a role holds, and whether its heartbeat channel stands: what was built,
/// not what was asked.
#[cfg(feature = "advanced")]
pub(crate) struct AdvancedHeld {
    pub(crate) held: Held,
    pub(crate) heartbeat_channel_live: bool,
}

/// What a role written for both engines asks of its session.
pub(crate) trait DriverSession: Clone + 'static {
    /// Whether the session has a node to play to: the tokio session is Established once its
    /// handshake is done, whatever the node it reached, and the zenoh session once it holds a
    /// transport to some node, a client that dialled a listening peer as much as a router.
    fn is_established(&self) -> bool;

    /// One reliable put or delete on `key`.
    fn emit(&self, key: &str, kind: SampleKind, payload: &[u8]) -> Result<(), String>;

    /// A subscriber on `key` that hands each sample to `on_sample`.
    fn subscribe(
        &self,
        key: &str,
        on_sample: impl Fn(Seen<'_>) + Send + Sync + 'static,
    ) -> Result<Held, String>;

    /// A queryable on `key` that answers every query with `reply` under the query's key and
    /// then hands that key to `on_query`.
    fn answer(
        &self,
        key: &str,
        reply: Vec<u8>,
        on_query: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<Held, String>;

    /// One get on `key` that waits at most `timeout_ms`: each reply to `on_reply`, and
    /// `on_final` once, when the session says no reply follows.
    fn ask(
        &self,
        key: &str,
        timeout_ms: u64,
        on_reply: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<Held, String>;

    /// A querier a role declared on this session.
    type Querier: DriverQuerier;

    /// A liveliness token on `key`, alive for as long as it is held.
    fn hold_token(&self, key: &str) -> Result<Held, String>;

    /// A liveliness subscriber on `key` that hands each token that appears (`Put`) or goes away
    /// (`Del`) to `on_change`, and first the tokens alive before it when `history` is on.
    fn watch_tokens(
        &self,
        key: &str,
        history: bool,
        on_change: impl Fn(&str, SeenKind) + Send + Sync + 'static,
    ) -> Result<Held, String>;

    /// One liveliness get on `key` that waits at most `timeout_ms`: the key of each token alive
    /// to `on_token`, and `on_final` once, when the session says no reply follows.
    fn ask_tokens(
        &self,
        key: &str,
        timeout_ms: u64,
        on_token: impl Fn(&str) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<Held, String>;

    /// A querier on `key` whose gets each wait at most `timeout_ms`.
    fn querier(&self, key: &str, timeout_ms: u64) -> Result<Self::Querier, String>;

    /// A subscriber that queues the samples on `key`.
    type Queue: DriverQueue;

    /// A subscriber on `key` whose samples wait in a queue of `capacity` until the role drains
    /// it. A full queue holds the session back until the role takes some out: it drops nothing.
    fn subscribe_queued(&self, key: &str, capacity: usize) -> Result<Self::Queue, String>;

    /// A survey of the scouting group `ask` names (`scout`): `on_started` once a Hello can be
    /// heard, each Hello to `on_hello` as it comes, until the window's time passes. `Err` when
    /// the engine has no socket to ask by.
    #[cfg(feature = "scouting-active")]
    fn survey(
        &self,
        ask: &SurveyAsk,
        on_started: impl FnOnce(),
        on_hello: impl Fn(Heard) + Send + Sync + 'static,
    ) -> impl Future<Output = Result<Surveyed, String>>;

    /// An advanced publisher a role declared on this session.
    #[cfg(feature = "advanced")]
    type AdvancedPublisher: DriverPublisher;

    /// An advanced publisher on `key` that numbers its samples and keeps the cache `ask` names,
    /// beaconing its last number every period `ask` names.
    #[cfg(feature = "advanced")]
    fn advanced_publisher(
        &self,
        key: &str,
        ask: PublisherAsk,
    ) -> Result<Self::AdvancedPublisher, String>;

    /// An advanced subscriber on `key` that asks for the history and the recovery `ask` names:
    /// each sample to `on_sample`, and the count of each miss it is told of to `on_miss`.
    #[cfg(feature = "advanced")]
    fn advanced_subscriber(
        &self,
        key: &str,
        ask: SubscriberAsk,
        on_sample: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_miss: impl Fn(u32) + Send + Sync + 'static,
    ) -> Result<AdvancedHeld, String>;

    /// A group a role joined on this session.
    #[cfg(feature = "group")]
    type Group: DriverGroup;

    /// Join the group `group` as the member `ask` names. Refused, in the engine's own words, for
    /// a group or a member id that is no plain key.
    #[cfg(feature = "group")]
    fn join_group(
        &self,
        group: &str,
        ask: &GroupMemberAsk,
    ) -> impl Future<Output = Result<Self::Group, String>> + Send;

    /// The function that plays `def` on this engine.
    fn play_of(def: &RoleDef) -> fn(Ctx<Self>) -> Play;
}

/// A group as a role written for both engines reads it; it is left as this is dropped.
///
/// Each call takes it alone: the tokio engine's group is not shared between threads.
#[cfg(feature = "group")]
pub(crate) trait DriverGroup: Send + 'static {
    /// The next change of the view, none once no other can come; a call given up before it is
    /// answered loses none, and one that came before the first call is told by it. The cooperative
    /// engine's group is watched once it is joined, as upstream's API watches it, so a change
    /// that came between the two is in the view and told by nobody.
    fn next(&mut self) -> impl Future<Output = Option<GroupNews>> + Send;

    /// The ids in the view now, the local member's among them, sorted.
    fn members(&mut self) -> impl Future<Output = Vec<String>> + Send;

    /// The id of the member the view elects.
    fn leader(&mut self) -> impl Future<Output = String> + Send;
}

/// One change of a group's view, as a line prints it.
#[cfg(feature = "group")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupNews {
    /// The name of the event, the one both engines' event types give it.
    pub(crate) kind: &'static str,
    /// The id of the member it is about.
    pub(crate) member: String,
}

/// An advanced publisher as a role written for both engines puts through it.
#[cfg(feature = "advanced")]
pub(crate) trait DriverPublisher: 'static {
    /// One put of `payload`, numbered, stamped and kept in the cache.
    fn put(&self, payload: &[u8]) -> Result<(), String>;
}

/// A querier as a role written for both engines asks through it: the key and the options are
/// fixed at its declaration.
pub(crate) trait DriverQuerier: 'static {
    /// One get: each reply to `on_reply`, and `on_final` once, when the session says no reply
    /// follows.
    fn ask(
        &self,
        on_reply: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<(), String>;
}

/// A sample a queue held, as a line prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Queued {
    pub(crate) key: String,
    pub(crate) kind: SeenKind,
    pub(crate) bytes: usize,
}

/// The queue of a subscriber a role drains at its own pace; the subscriber stands as long as it.
pub(crate) trait DriverQueue: 'static {
    /// The samples queued since the last drain, oldest first.
    fn drain(&mut self) -> Vec<Queued>;
}

fn seen_kind(kind: SampleKind) -> SeenKind {
    match kind {
        SampleKind::Put => SeenKind::Put,
        SampleKind::Del => SeenKind::Del,
    }
}

fn reply_kind(kind: ReplyKind) -> SeenKind {
    match kind {
        ReplyKind::Put => SeenKind::Put,
        ReplyKind::Del => SeenKind::Del,
        ReplyKind::Err => SeenKind::Err,
    }
}

/// A token that appears is said as a put and one that goes away as a delete, so a harness waits
/// on one vocabulary for samples and tokens.
fn liveliness_kind(kind: LivelinessSampleKind) -> SeenKind {
    match kind {
        LivelinessSampleKind::Put => SeenKind::Put,
        LivelinessSampleKind::Delete => SeenKind::Del,
    }
}

/// `on_final` as the tokio engine's final callback, which may be called more than once in its
/// type, calls it: once.
fn once(on_final: impl FnOnce() + Send + 'static) -> impl FnMut() + Send + 'static {
    let mut on_final = Some(on_final);
    move || {
        if let Some(on_final) = on_final.take() {
            on_final();
        }
    }
}

impl DriverSession for TokioSession {
    fn is_established(&self) -> bool {
        self.actions().is_established()
    }

    fn emit(&self, key: &str, kind: SampleKind, payload: &[u8]) -> Result<(), String> {
        let mut options = PublishOptions::default().with_reliability(Reliability::Reliable);
        options.kind = kind;
        self.publish(key, payload, options)
            .map(drop)
            .map_err(|e| e.to_string())
    }

    fn subscribe(
        &self,
        key: &str,
        on_sample: impl Fn(Seen<'_>) + Send + Sync + 'static,
    ) -> Result<Held, String> {
        self.declare_subscriber(key, SubscribeOptions::default(), move |sample| {
            on_sample(Seen {
                key: sample.keyexpr,
                kind: seen_kind(sample.kind),
                payload: sample.payload,
            });
        })
        .map(|held| Box::new(held) as Held)
        .map_err(|e| e.to_string())
    }

    fn answer(
        &self,
        key: &str,
        reply: Vec<u8>,
        on_query: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<Held, String> {
        self.declare_queryable(key, QueryableOptions::default(), move |query, responder| {
            // A reply the session refuses is the asker's loss to see; the role says what it
            // answered either way, as it always has.
            let _ = responder.send(AnswerParts::put(reply.as_slice()));
            on_query(query.keyexpr);
        })
        .map(|held| Box::new(held) as Held)
        .map_err(|e| e.to_string())
    }

    fn ask(
        &self,
        key: &str,
        timeout_ms: u64,
        on_reply: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<Held, String> {
        let mut on_final = once(on_final);
        self.query(
            key,
            QueryOptions::default().with_timeout_ms(timeout_of(timeout_ms)),
            move |reply| {
                on_reply(Seen {
                    key: reply.keyexpr,
                    kind: reply_kind(reply.kind),
                    payload: &reply.payload.as_cow(),
                });
            },
            move |_rid| on_final(),
        )
        .map(|held| Box::new(held) as Held)
        .map_err(|e| e.to_string())
    }

    type Querier = Querier<TokioRuntime, TokioTime>;

    fn hold_token(&self, key: &str) -> Result<Held, String> {
        self.declare_token(key, LivelinessOptions::default())
            .map(|held| Box::new(held) as Held)
            .map_err(|e| e.to_string())
    }

    fn watch_tokens(
        &self,
        key: &str,
        history: bool,
        on_change: impl Fn(&str, SeenKind) + Send + Sync + 'static,
    ) -> Result<Held, String> {
        self.declare_liveliness_subscriber(
            key,
            LivelinessSubscriberOptions::default().with_history(history),
            move |sample| on_change(sample.keyexpr, liveliness_kind(sample.kind)),
        )
        .map(|held| Box::new(held) as Held)
        .map_err(|e| e.to_string())
    }

    fn ask_tokens(
        &self,
        key: &str,
        timeout_ms: u64,
        on_token: impl Fn(&str) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<Held, String> {
        let mut on_final = once(on_final);
        self.liveliness_get(
            key,
            LivelinessGetOptions::default().with_timeout_ms(timeout_of(timeout_ms)),
            move |reply| on_token(reply.keyexpr),
            move |_interest_id| on_final(),
        )
        .map(|held| Box::new(held) as Held)
        .map_err(|e| e.to_string())
    }

    fn querier(&self, key: &str, timeout_ms: u64) -> Result<Self::Querier, String> {
        Ok(self.declare_querier(
            key,
            QueryOptions::default().with_timeout_ms(timeout_of(timeout_ms)),
        ))
    }

    type Queue = TokioQueue;

    fn subscribe_queued(&self, key: &str, capacity: usize) -> Result<Self::Queue, String> {
        self.declare_subscriber_buffered(
            key,
            SubscribeOptions::default(),
            capacity,
            // Runs on the drive loop, so it keeps only what a line prints.
            |sample: &SampleRef<'_>| Queued {
                key: sample.keyexpr.to_string(),
                kind: seen_kind(sample.kind),
                bytes: sample.payload.len(),
            },
        )
        .map(|(subscriber, queue, stage)| TokioQueue {
            queue,
            _stage: stage,
            _subscriber: Box::new(subscriber),
        })
        .map_err(|e| e.to_string())
    }

    #[cfg(feature = "scouting-active")]
    async fn survey(
        &self,
        ask: &SurveyAsk,
        on_started: impl FnOnce(),
        on_hello: impl Fn(Heard) + Send + Sync + 'static,
    ) -> Result<Surveyed, String> {
        super::survey::on_tokio(self.zid(), ask, on_started, on_hello).await
    }

    #[cfg(feature = "advanced")]
    type AdvancedPublisher =
        wz::runtime_tokio::advanced_publisher::AdvancedPublisher<TokioRuntime, TokioTime>;

    #[cfg(feature = "advanced")]
    fn advanced_publisher(
        &self,
        key: &str,
        ask: PublisherAsk,
    ) -> Result<Self::AdvancedPublisher, String> {
        use wz::runtime_tokio::advanced_publisher::AdvancedPublisher;
        AdvancedPublisher::declare(self, key, tokio_publisher_options(ask))
            .map_err(|e| format!("{e:?}"))
    }

    #[cfg(feature = "advanced")]
    fn advanced_subscriber(
        &self,
        key: &str,
        ask: SubscriberAsk,
        on_sample: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_miss: impl Fn(u32) + Send + Sync + 'static,
    ) -> Result<AdvancedHeld, String> {
        use wz::runtime_tokio::advanced_subscriber::AdvancedSubscriber;
        AdvancedSubscriber::declare_with_options_and_miss_listener(
            self,
            key,
            tokio_subscriber_options(ask),
            move |sample| {
                on_sample(Seen {
                    key: &sample.keyexpr,
                    kind: seen_kind(sample.kind),
                    payload: sample.payload.as_ref(),
                });
            },
            move |miss| on_miss(miss.nb()),
        )
        .map(|subscriber| AdvancedHeld {
            heartbeat_channel_live: subscriber.heartbeat_channel_is_live(),
            held: Box::new(subscriber),
        })
        .map_err(|e| format!("{e:?}"))
    }

    #[cfg(feature = "group")]
    type Group = TokioGroup;

    #[cfg(feature = "group")]
    async fn join_group(&self, group: &str, ask: &GroupMemberAsk) -> Result<Self::Group, String> {
        use wz::runtime_tokio::group::{Group, GroupOptions, Member};
        let mut member = Member::new(ask.id.clone());
        if let Some(lease) = ask.lease {
            member = member.lease(lease);
        }
        Group::join_with_events(self, group, member, GroupOptions::default())
            .map(|(group, events)| TokioGroup { group, events })
            // The debug form names the variant, which tells a wildcard from a key that is none.
            .map_err(|e| format!("{e:?}"))
    }

    fn play_of(def: &RoleDef) -> fn(Ctx<Self>) -> Play {
        def.plays.tokio
    }
}

/// The tokio engine's group and the channel its changes come by.
#[cfg(feature = "group")]
pub(crate) struct TokioGroup {
    group: wz::runtime_tokio::group::Group<TokioRuntime, TokioTime>,
    events: tokio::sync::mpsc::UnboundedReceiver<wz::runtime_tokio::group::GroupEvent>,
}

#[cfg(feature = "group")]
impl DriverGroup for TokioGroup {
    async fn next(&mut self) -> Option<GroupNews> {
        self.events.recv().await.map(tokio_news)
    }

    async fn members(&mut self) -> Vec<String> {
        sorted(self.group.view().iter().map(|m| m.id().to_owned()))
    }

    async fn leader(&mut self) -> String {
        self.group.leader().id().to_owned()
    }
}

#[cfg(feature = "group")]
fn tokio_news(event: wz::runtime_tokio::group::GroupEvent) -> GroupNews {
    use wz::runtime_tokio::group::GroupEvent;
    let (kind, member) = match event {
        GroupEvent::Join(member) => ("Join", member.id().to_owned()),
        GroupEvent::Leave(id) => ("Leave", id),
        GroupEvent::LeaseExpired(id) => ("LeaseExpired", id),
        GroupEvent::NewLeader(id) => ("NewLeader", id),
    };
    GroupNews { kind, member }
}

/// The ids of a view, in the order the lines list them.
#[cfg(feature = "group")]
pub(crate) fn sorted(ids: impl Iterator<Item = String>) -> Vec<String> {
    let mut ids: Vec<String> = ids.collect();
    ids.sort();
    ids
}

/// The tokio engine's publisher options for `ask`: a cache `ask.cache` samples deep, and the
/// last-number beacon every `ask.heartbeat_ms` when one is asked for. The beacon needs the
/// default sequence-number tagging, which this leaves alone.
#[cfg(feature = "advanced")]
fn tokio_publisher_options(
    ask: PublisherAsk,
) -> wz::runtime_tokio::advanced_publisher::AdvancedPublisherOptions {
    use wz::runtime_tokio::advanced_cache::CacheConfig;
    use wz::runtime_tokio::advanced_publisher::{AdvancedPublisherOptions, MissDetectionConfig};
    let mut options = AdvancedPublisherOptions::default();
    if let Some(ms) = ask.heartbeat_ms {
        options.sample_miss_detection =
            MissDetectionConfig::default().heartbeat(std::time::Duration::from_millis(ms));
    }
    options.cache = Some(CacheConfig {
        max_samples: usize::try_from(ask.cache).unwrap_or(usize::MAX),
        ..CacheConfig::default()
    });
    options
}

/// The tokio engine's subscriber options for `ask`: history only when it names a bound, and the
/// recovery's trigger the one it names.
#[cfg(feature = "advanced")]
fn tokio_subscriber_options(
    ask: SubscriberAsk,
) -> wz::runtime_tokio::advanced_subscriber::AdvancedSubscriberOptions {
    use std::time::Duration;
    use wz::runtime_tokio::advanced_subscriber::{
        AdvancedSubscriberOptions, HistoryConfig, RecoveryConfig,
    };
    let mut options = AdvancedSubscriberOptions::new();
    if ask.history.is_some() || ask.history_age_ms.is_some() {
        let mut config = HistoryConfig::new();
        if let Some(n) = ask.history {
            config = config.max_samples(usize::try_from(n).unwrap_or(usize::MAX));
        }
        if let Some(ms) = ask.history_age_ms {
            config.max_age = Some(Duration::from_millis(ms));
        }
        options = options.with_history(config);
    }
    if let Some(recovery) = ask.recovery {
        options = options.with_recovery(match recovery {
            Recovery::Samples => RecoveryConfig::new(),
            Recovery::Periodic { period_ms } => {
                RecoveryConfig::new().with_periodic_queries(Duration::from_millis(period_ms))
            }
            Recovery::Heartbeat => RecoveryConfig::new().with_heartbeat(),
        });
    }
    options
}

#[cfg(feature = "advanced")]
impl DriverPublisher
    for wz::runtime_tokio::advanced_publisher::AdvancedPublisher<TokioRuntime, TokioTime>
{
    fn put(&self, payload: &[u8]) -> Result<(), String> {
        wz::runtime_tokio::advanced_publisher::AdvancedPublisher::put(self, payload)
            .map(drop)
            .map_err(|e| e.to_string())
    }
}

/// The tokio engine's buffered subscriber: its queue, and the stage and the subscriber that fill
/// it, held for as long as the queue.
pub(crate) struct TokioQueue {
    queue: tokio::sync::mpsc::Receiver<Queued>,
    _stage: BufferedDrainStage,
    _subscriber: Held,
}

impl DriverQueue for TokioQueue {
    fn drain(&mut self) -> Vec<Queued> {
        let mut drained = Vec::new();
        while let Ok(item) = self.queue.try_recv() {
            drained.push(item);
        }
        drained
    }
}

/// A wait of `timeout_ms` as the tokio engine's options hold it, the longest it holds past that.
fn timeout_of(timeout_ms: u64) -> u32 {
    u32::try_from(timeout_ms).unwrap_or(u32::MAX)
}

impl DriverQuerier for Querier<TokioRuntime, TokioTime> {
    fn ask(
        &self,
        on_reply: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<(), String> {
        let mut on_final = once(on_final);
        self.get(
            move |reply| {
                on_reply(Seen {
                    key: reply.keyexpr,
                    kind: reply_kind(reply.kind),
                    payload: &reply.payload.as_cow(),
                });
            },
            move |_rid| on_final(),
        )
        .map(drop)
        .map_err(|e| e.to_string())
    }
}

/// Calls its function once, when it is let go: the zenoh API ends a get by letting its callback
/// go, once the get is answered in full or its time is up.
#[cfg(feature = "engine-coop")]
struct AtTheEnd<F: FnOnce()>(Option<F>);

#[cfg(feature = "engine-coop")]
impl<F: FnOnce()> Drop for AtTheEnd<F> {
    fn drop(&mut self) {
        if let Some(end) = self.0.take() {
            end();
        }
    }
}

#[cfg(feature = "engine-coop")]
fn coop_seen_kind(kind: wz::zenoh_family::zenoh::sample::SampleKind) -> SeenKind {
    use wz::zenoh_family::zenoh::sample::SampleKind;
    match kind {
        SampleKind::Put => SeenKind::Put,
        SampleKind::Delete => SeenKind::Del,
    }
}

#[cfg(feature = "engine-coop")]
impl DriverSession for CoopSession {
    fn is_established(&self) -> bool {
        use wz::zenoh_family::zenoh::Wait;
        // The routers and the peers alone leave a client out, so a listening peer that only
        // clients reach would never play its roles.
        self.info().transports().wait().next().is_some()
    }

    fn emit(&self, key: &str, kind: SampleKind, payload: &[u8]) -> Result<(), String> {
        use wz::zenoh_family::zenoh::Wait;
        // The zenoh API's put is reliable unless it is told otherwise
        // (`zenoh-protocol` @ `pub const DEFAULT: Self = Self::Reliable;`).
        let emitted = match kind {
            SampleKind::Put => self.put(key, payload).wait(),
            SampleKind::Del => self.delete(key).wait(),
        };
        emitted.map_err(|e| e.to_string())
    }

    fn subscribe(
        &self,
        key: &str,
        on_sample: impl Fn(Seen<'_>) + Send + Sync + 'static,
    ) -> Result<Held, String> {
        use wz::zenoh_family::zenoh::{sample::Sample, Wait};
        self.declare_subscriber(key.to_owned())
            .callback(move |sample: Sample| {
                let payload = sample.payload().to_bytes();
                on_sample(Seen {
                    key: sample.key_expr().as_str(),
                    kind: coop_seen_kind(sample.kind()),
                    payload: &payload,
                });
            })
            .wait()
            .map(|held| Box::new(held) as Held)
            .map_err(|e| e.to_string())
    }

    fn answer(
        &self,
        key: &str,
        reply: Vec<u8>,
        on_query: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<Held, String> {
        use wz::zenoh_family::zenoh::{query::Query, Wait};
        self.declare_queryable(key.to_owned())
            .callback(move |query: Query| {
                // As the tokio engine's role: the answer is said whether or not the reply went.
                let _ = query
                    .reply(query.key_expr().clone(), reply.as_slice())
                    .wait();
                on_query(query.key_expr().as_str());
            })
            .wait()
            .map(|held| Box::new(held) as Held)
            .map_err(|e| e.to_string())
    }

    fn ask(
        &self,
        key: &str,
        timeout_ms: u64,
        on_reply: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<Held, String> {
        use wz::zenoh_family::zenoh::Wait;
        self.get(key)
            .timeout(std::time::Duration::from_millis(timeout_ms))
            .callback(coop_replies(on_reply, on_final))
            .wait()
            .map(|()| Box::new(()) as Held)
            .map_err(|e| e.to_string())
    }

    type Querier = wz::zenoh_family::zenoh::query::Querier<'static>;

    fn hold_token(&self, key: &str) -> Result<Held, String> {
        use wz::zenoh_family::zenoh::Wait;
        self.liveliness()
            .declare_token(key.to_owned())
            .wait()
            .map(|held| Box::new(held) as Held)
            .map_err(|e| e.to_string())
    }

    fn watch_tokens(
        &self,
        key: &str,
        history: bool,
        on_change: impl Fn(&str, SeenKind) + Send + Sync + 'static,
    ) -> Result<Held, String> {
        use wz::zenoh_family::zenoh::{sample::Sample, Wait};
        self.liveliness()
            .declare_subscriber(key.to_owned())
            .history(history)
            .callback(move |sample: Sample| {
                on_change(sample.key_expr().as_str(), coop_seen_kind(sample.kind()));
            })
            .wait()
            .map(|held| Box::new(held) as Held)
            .map_err(|e| e.to_string())
    }

    fn ask_tokens(
        &self,
        key: &str,
        timeout_ms: u64,
        on_token: impl Fn(&str) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<Held, String> {
        use wz::zenoh_family::zenoh::{query::Reply, Wait};
        let end = AtTheEnd(Some(on_final));
        self.liveliness()
            .get(key.to_owned())
            .timeout(std::time::Duration::from_millis(timeout_ms))
            .callback(move |reply: Reply| {
                // The callback owns the end, so the end is said when the session lets it go.
                let _ = &end;
                // A liveliness get is answered by the tokens alive, each a sample, and by
                // nothing else.
                if let Ok(sample) = reply.result() {
                    on_token(sample.key_expr().as_str());
                }
            })
            .wait()
            .map(|()| Box::new(()) as Held)
            .map_err(|e| e.to_string())
    }

    fn querier(&self, key: &str, timeout_ms: u64) -> Result<Self::Querier, String> {
        use wz::zenoh_family::zenoh::Wait;
        self.declare_querier(key.to_owned())
            .timeout(std::time::Duration::from_millis(timeout_ms))
            .wait()
            .map_err(|e| e.to_string())
    }

    type Queue = CoopQueue;

    fn subscribe_queued(&self, key: &str, capacity: usize) -> Result<Self::Queue, String> {
        use wz::zenoh_family::zenoh::{handlers::FifoChannel, Wait};
        // The zenoh API's FIFO holds its sender at a full queue, as the tokio engine's drain
        // does, where its ring would drop the oldest sample.
        self.declare_subscriber(key.to_owned())
            .with(FifoChannel::new(capacity))
            .wait()
            .map(CoopQueue)
            .map_err(|e| e.to_string())
    }

    #[cfg(feature = "scouting-active")]
    async fn survey(
        &self,
        ask: &SurveyAsk,
        on_started: impl FnOnce(),
        on_hello: impl Fn(Heard) + Send + Sync + 'static,
    ) -> Result<Surveyed, String> {
        super::survey::on_coop(ask, on_started, on_hello).await
    }

    #[cfg(feature = "advanced")]
    type AdvancedPublisher = wz::zenoh_family::zenoh_ext::AdvancedPublisher<'static>;

    #[cfg(feature = "advanced")]
    fn advanced_publisher(
        &self,
        key: &str,
        ask: PublisherAsk,
    ) -> Result<Self::AdvancedPublisher, String> {
        use wz::zenoh_family::{zenoh::Wait, zenoh_ext::AdvancedPublisherBuilderExt};
        let (cache, detection) = coop_publisher_configs(ask);
        // The token a subscriber finds the publisher by, which the tokio engine's publisher
        // declares unasked (`AdvancedPublisherOptions::default`) and zenoh-ext only when asked.
        self.declare_publisher(key.to_owned())
            .cache(cache)
            .sample_miss_detection(detection)
            .publisher_detection()
            .wait()
            .map_err(|e| e.to_string())
    }

    #[cfg(feature = "advanced")]
    fn advanced_subscriber(
        &self,
        key: &str,
        ask: SubscriberAsk,
        on_sample: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_miss: impl Fn(u32) + Send + Sync + 'static,
    ) -> Result<AdvancedHeld, String> {
        use wz::zenoh_family::{
            zenoh::{sample::Sample, Wait},
            zenoh_ext::{AdvancedSubscriberBuilderExt, Miss},
        };
        let mut builder = self.declare_subscriber(key.to_owned()).advanced();
        if let Some(history) = coop_history(ask) {
            builder = builder.history(history);
        }
        if let Some(recovery) = coop_recovery(ask) {
            builder = builder.recovery(recovery);
        }
        let subscriber = builder
            .callback(move |sample: Sample| {
                let payload = sample.payload().to_bytes();
                on_sample(Seen {
                    key: sample.key_expr().as_str(),
                    kind: coop_seen_kind(sample.kind()),
                    payload: &payload,
                });
            })
            .wait()
            .map_err(|e| e.to_string())?;
        let misses = subscriber
            .sample_miss_listener()
            .callback(move |miss: Miss| on_miss(miss.nb()))
            .wait()
            .map_err(|e| e.to_string())?;
        // zenoh-ext refuses a subscriber whose heartbeat it could not subscribe, so one that
        // stands has the channel its recovery asked for. The listener goes before the subscriber.
        Ok(AdvancedHeld {
            held: Box::new((misses, subscriber)),
            heartbeat_channel_live: matches!(ask.recovery, Some(Recovery::Heartbeat)),
        })
    }

    #[cfg(feature = "group")]
    type Group = CoopGroup;

    #[cfg(feature = "group")]
    async fn join_group(&self, group: &str, ask: &GroupMemberAsk) -> Result<Self::Group, String> {
        use wz::zenoh_family::zenoh_ext::group::{Group, Member};
        let mut member = Member::new(ask.id.clone()).map_err(|e| e.to_string())?;
        if let Some(lease) = ask.lease {
            member = member.lease(lease);
        }
        let group = Group::join(std::sync::Arc::new(self.clone()), group.to_owned(), member)
            .await
            .map_err(|e| e.to_string())?;
        let events = group.subscribe().await;
        Ok(CoopGroup {
            group,
            next: Box::new(move || {
                let events = events.clone();
                Box::pin(async move { events.recv_async().await.ok() })
            }),
        })
    }

    fn play_of(def: &RoleDef) -> fn(Ctx<Self>) -> Play {
        def.plays.coop
    }
}

/// zenoh-ext's group over the zenoh API's session, and the way its next change is read. The channel
/// it comes by is of a crate this one does not name, so it is held as the call that reads it.
#[cfg(all(feature = "engine-coop", feature = "group"))]
pub(crate) struct CoopGroup {
    group: wz::zenoh_family::zenoh_ext::group::Group,
    next: Box<dyn Fn() -> CoopGroupEvent + Send + Sync>,
}

#[cfg(all(feature = "engine-coop", feature = "group"))]
type CoopGroupEvent = std::pin::Pin<
    Box<dyn Future<Output = Option<wz::zenoh_family::zenoh_ext::group::GroupEvent>> + Send>,
>;

#[cfg(all(feature = "engine-coop", feature = "group"))]
impl DriverGroup for CoopGroup {
    async fn next(&mut self) -> Option<GroupNews> {
        (self.next)().await.map(coop_news)
    }

    async fn members(&mut self) -> Vec<String> {
        sorted(self.group.view().await.iter().map(|m| m.id().to_string()))
    }

    async fn leader(&mut self) -> String {
        self.group.leader().await.id().to_string()
    }
}

#[cfg(all(feature = "engine-coop", feature = "group"))]
fn coop_news(event: wz::zenoh_family::zenoh_ext::group::GroupEvent) -> GroupNews {
    use wz::zenoh_family::zenoh_ext::group::GroupEvent;
    let (kind, member) = match event {
        GroupEvent::Join(joined) => ("Join", joined.member.id().to_string()),
        GroupEvent::Leave(left) => ("Leave", left.mid.to_string()),
        GroupEvent::LeaseExpired(expired) => ("LeaseExpired", expired.mid.to_string()),
        GroupEvent::NewLeader(elected) => ("NewLeader", elected.mid.to_string()),
    };
    GroupNews { kind, member }
}

/// The cache and the miss detection zenoh-ext is asked for: a cache `ask.cache` samples deep,
/// and its samples numbered, as the tokio engine's publisher numbers them unasked, with the
/// beacon every `ask.heartbeat_ms` when one is asked for.
#[cfg(all(feature = "engine-coop", feature = "advanced"))]
fn coop_publisher_configs(
    ask: PublisherAsk,
) -> (
    wz::zenoh_family::zenoh_ext::CacheConfig,
    wz::zenoh_family::zenoh_ext::MissDetectionConfig,
) {
    use wz::zenoh_family::zenoh_ext::{CacheConfig, MissDetectionConfig};
    let cache =
        CacheConfig::default().max_samples(usize::try_from(ask.cache).unwrap_or(usize::MAX));
    let detection = match ask.heartbeat_ms {
        Some(ms) => MissDetectionConfig::default().heartbeat(std::time::Duration::from_millis(ms)),
        None => MissDetectionConfig::default(),
    };
    (cache, detection)
}

/// The history zenoh-ext is asked for: none unless `ask` names a bound.
#[cfg(all(feature = "engine-coop", feature = "advanced"))]
fn coop_history(ask: SubscriberAsk) -> Option<wz::zenoh_family::zenoh_ext::HistoryConfig> {
    use wz::zenoh_family::zenoh_ext::HistoryConfig;
    if ask.history.is_none() && ask.history_age_ms.is_none() {
        return None;
    }
    let mut history = HistoryConfig::default();
    if let Some(n) = ask.history {
        history = history.max_samples(usize::try_from(n).unwrap_or(usize::MAX));
    }
    if let Some(ms) = ask.history_age_ms {
        history = history.max_age(std::time::Duration::from_millis(ms).as_secs_f64());
    }
    Some(history)
}

/// The recovery zenoh-ext is asked for, its trigger the one `ask` names.
#[cfg(all(feature = "engine-coop", feature = "advanced"))]
fn coop_recovery(ask: SubscriberAsk) -> Option<wz::zenoh_family::zenoh_ext::RecoveryConfig> {
    use std::time::Duration;
    use wz::zenoh_family::zenoh_ext::RecoveryConfig;
    ask.recovery.map(|recovery| match recovery {
        Recovery::Samples => RecoveryConfig::<true>::default(),
        Recovery::Periodic { period_ms } => {
            RecoveryConfig::<false>::default().periodic_queries(Duration::from_millis(period_ms))
        }
        Recovery::Heartbeat => RecoveryConfig::<false>::default().heartbeat(),
    })
}

#[cfg(all(feature = "engine-coop", feature = "advanced"))]
impl DriverPublisher for wz::zenoh_family::zenoh_ext::AdvancedPublisher<'static> {
    fn put(&self, payload: &[u8]) -> Result<(), String> {
        use wz::zenoh_family::zenoh::Wait;
        wz::zenoh_family::zenoh_ext::AdvancedPublisher::put(self, payload)
            .wait()
            .map_err(|e| e.to_string())
    }
}

/// The zenoh API's subscriber whose samples wait in a FIFO of the role's capacity.
#[cfg(feature = "engine-coop")]
pub(crate) struct CoopQueue(
    wz::zenoh_family::zenoh::pubsub::Subscriber<
        wz::zenoh_family::zenoh::handlers::FifoChannelHandler<
            wz::zenoh_family::zenoh::sample::Sample,
        >,
    >,
);

#[cfg(feature = "engine-coop")]
impl DriverQueue for CoopQueue {
    fn drain(&mut self) -> Vec<Queued> {
        let mut drained = Vec::new();
        while let Ok(Some(sample)) = self.0.try_recv() {
            drained.push(Queued {
                key: sample.key_expr().as_str().to_owned(),
                kind: coop_seen_kind(sample.kind()),
                bytes: sample.payload().len(),
            });
        }
        drained
    }
}

/// The callback of a get of the zenoh API: each reply to `on_reply`, and `on_final` once the
/// session lets the callback go, which it does when the get is answered in full or its time is up.
#[cfg(feature = "engine-coop")]
fn coop_replies(
    on_reply: impl Fn(Seen<'_>) + Send + Sync + 'static,
    on_final: impl FnOnce() + Send + Sync + 'static,
) -> impl Fn(wz::zenoh_family::zenoh::query::Reply) + Send + Sync + 'static {
    let end = AtTheEnd(Some(on_final));
    move |reply| {
        // The callback owns the end, so the end is said when the session lets it go.
        let _ = &end;
        match reply.result() {
            Ok(sample) => {
                let payload = sample.payload().to_bytes();
                on_reply(Seen {
                    key: sample.key_expr().as_str(),
                    kind: coop_seen_kind(sample.kind()),
                    payload: &payload,
                });
            }
            Err(error) => {
                let payload = error.payload().to_bytes();
                on_reply(Seen {
                    key: "",
                    kind: SeenKind::Err,
                    payload: &payload,
                });
            }
        }
    }
}

#[cfg(feature = "engine-coop")]
impl DriverQuerier for wz::zenoh_family::zenoh::query::Querier<'static> {
    fn ask(
        &self,
        on_reply: impl Fn(Seen<'_>) + Send + Sync + 'static,
        on_final: impl FnOnce() + Send + Sync + 'static,
    ) -> Result<(), String> {
        use wz::zenoh_family::zenoh::Wait;
        self.get()
            .callback(coop_replies(on_reply, on_final))
            .wait()
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line prints the words the tokio engine's kinds have always printed. Turned red by a
    /// kind mapped to the other, or by a `Debug` that differs from the tokio kind's.
    #[test]
    fn a_seen_kind_prints_as_the_tokio_kind_it_came_from() {
        for kind in [SampleKind::Put, SampleKind::Del] {
            assert_eq!(format!("{:?}", seen_kind(kind)), format!("{kind:?}"));
        }
        for kind in [ReplyKind::Put, ReplyKind::Del, ReplyKind::Err] {
            assert_eq!(format!("{:?}", reply_kind(kind)), format!("{kind:?}"));
        }
    }

    /// A token that appears prints as a put and one that goes away as a delete, the words a
    /// sample's line prints. Turned red by the two mapped to each other, or by the tokio engine's
    /// own word (`Delete`) leaking into a line.
    #[test]
    fn a_token_prints_as_a_sample_does() {
        assert_eq!(
            format!("{:?}", liveliness_kind(LivelinessSampleKind::Put)),
            "Put"
        );
        assert_eq!(
            format!("{:?}", liveliness_kind(LivelinessSampleKind::Delete)),
            "Del"
        );
    }

    /// An event is named by its variant and says the member it is about, on either engine. Turned
    /// red by an event named as another.
    #[cfg(feature = "group")]
    #[test]
    fn a_change_of_a_group_is_named_as_its_event() {
        let news = |kind, member: &str| GroupNews {
            kind,
            member: member.to_owned(),
        };
        let expected = [
            news("Join", "a"),
            news("Leave", "b"),
            news("LeaseExpired", "c"),
            news("NewLeader", "d"),
        ];
        {
            use wz::runtime_tokio::group::{GroupEvent, Member};
            let told = [
                GroupEvent::Join(Member::new("a")),
                GroupEvent::Leave("b".to_owned()),
                GroupEvent::LeaseExpired("c".to_owned()),
                GroupEvent::NewLeader("d".to_owned()),
            ];
            assert_eq!(told.map(tokio_news), expected);
        }
        #[cfg(feature = "engine-coop")]
        {
            use wz::zenoh_family::zenoh::key_expr::OwnedKeyExpr;
            use wz::zenoh_family::zenoh_ext::group::{
                GroupEvent, JoinEvent, LeaseExpiredEvent, LeaveEvent, Member, NewLeaderEvent,
            };
            let mid = |id: &str| OwnedKeyExpr::try_from(id.to_owned()).expect("a key");
            let told = [
                GroupEvent::Join(JoinEvent {
                    member: Member::new(mid("a")).expect("a member"),
                }),
                GroupEvent::Leave(LeaveEvent { mid: mid("b") }),
                GroupEvent::LeaseExpired(LeaseExpiredEvent { mid: mid("c") }),
                GroupEvent::NewLeader(NewLeaderEvent { mid: mid("d") }),
            ];
            assert_eq!(told.map(coop_news), expected);
        }
    }

    /// The final of a get is said once, however often the engine calls its callback. Turned red
    /// by a final said at each call.
    #[test]
    fn a_final_is_said_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let said = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&said);
        let mut on_final = once(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        on_final();
        on_final();
        assert_eq!(said.load(Ordering::SeqCst), 1);
    }

    /// The cooperative engine's delete prints as the tokio engine's does. Turned red by the
    /// zenoh API's own word (`Delete`) leaking into a line.
    #[cfg(feature = "engine-coop")]
    #[test]
    fn the_cooperative_kinds_print_as_the_tokio_ones() {
        use wz::zenoh_family::zenoh::sample::SampleKind as Coop;
        assert_eq!(coop_seen_kind(Coop::Put), seen_kind(SampleKind::Put));
        assert_eq!(coop_seen_kind(Coop::Delete), seen_kind(SampleKind::Del));
    }

    /// The publisher's ask is the tokio engine's cache depth and beacon. Turned red by the depth
    /// or the period not carried, or a beacon armed unasked.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_tokio_publisher_carries_the_cache_depth_and_the_beacon() {
        let plain = tokio_publisher_options(PublisherAsk {
            cache: 3,
            heartbeat_ms: None,
        });
        assert_eq!(plain.cache.map(|c| c.max_samples), Some(3));
        assert!(
            format!("{:?}", plain.sample_miss_detection).contains("None"),
            "no beacon unless asked: {:?}",
            plain.sample_miss_detection
        );
        let beaconed = tokio_publisher_options(PublisherAsk {
            cache: 1,
            heartbeat_ms: Some(250),
        });
        assert_eq!(beaconed.cache.map(|c| c.max_samples), Some(1));
        assert!(
            format!("{:?}", beaconed.sample_miss_detection).contains("250ms"),
            "the beacon period: {:?}",
            beaconed.sample_miss_detection
        );
    }

    /// The subscriber's ask is the tokio engine's history and trigger: history only for a named
    /// bound, and each trigger the one asked for. Turned red by a history asked unasked, a bound
    /// lost, or one trigger taken for another.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_tokio_subscriber_carries_the_history_and_the_trigger() {
        use std::time::Duration;
        let none = SubscriberAsk {
            history: None,
            history_age_ms: None,
            recovery: None,
        };
        assert!(tokio_subscriber_options(none).history.is_none());
        assert!(tokio_subscriber_options(none).recovery.is_none());
        let counted = tokio_subscriber_options(SubscriberAsk {
            history: Some(3),
            ..none
        })
        .history
        .expect("a count asks for history");
        assert_eq!(counted.sample_depth, Some(3));
        assert_eq!(counted.max_age, None);
        let aged = tokio_subscriber_options(SubscriberAsk {
            history_age_ms: Some(1500),
            ..none
        })
        .history
        .expect("an age asks for history");
        assert_eq!(aged.sample_depth, None);
        assert_eq!(aged.max_age, Some(Duration::from_millis(1_500)));
        let recovery = |recovery| {
            tokio_subscriber_options(SubscriberAsk {
                recovery: Some(recovery),
                ..none
            })
            .recovery
            .expect("armed")
        };
        let samples = recovery(Recovery::Samples);
        assert!(!samples.heartbeat());
        assert_eq!(samples.periodic_queries(), None);
        let heartbeat = recovery(Recovery::Heartbeat);
        assert!(heartbeat.heartbeat());
        assert_eq!(heartbeat.periodic_queries(), None);
        let periodic = recovery(Recovery::Periodic { period_ms: 250 });
        assert!(!periodic.heartbeat());
        assert_eq!(
            periodic.periodic_queries(),
            Some(Duration::from_millis(250))
        );
    }

    /// The same asks are zenoh-ext's configs as upstream's builders write them: the cache's depth,
    /// the samples numbered with the beacon or without it, the history's bounds and the recovery's
    /// trigger. Turned red by a bound or a trigger not carried, or a history or a recovery asked
    /// for unasked.
    #[cfg(all(feature = "engine-coop", feature = "advanced"))]
    #[test]
    fn zenoh_ext_is_asked_what_the_tokio_engine_is() {
        use std::time::Duration;
        use wz::zenoh_family::zenoh_ext::{
            CacheConfig, HistoryConfig, MissDetectionConfig, RecoveryConfig,
        };
        fn shown(value: &dyn std::fmt::Debug) -> String {
            format!("{value:?}")
        }
        let (cache, detection) = coop_publisher_configs(PublisherAsk {
            cache: 3,
            heartbeat_ms: Some(250),
        });
        assert_eq!(shown(&cache), shown(&CacheConfig::default().max_samples(3)));
        assert_eq!(
            shown(&detection),
            shown(&MissDetectionConfig::default().heartbeat(Duration::from_millis(250)))
        );
        let (_, plain) = coop_publisher_configs(PublisherAsk {
            cache: 1,
            heartbeat_ms: None,
        });
        assert_eq!(shown(&plain), shown(&MissDetectionConfig::default()));
        let none = SubscriberAsk {
            history: None,
            history_age_ms: None,
            recovery: None,
        };
        assert!(coop_history(none).is_none());
        assert!(coop_recovery(none).is_none());
        let asked = SubscriberAsk {
            history: Some(3),
            history_age_ms: Some(1500),
            recovery: Some(Recovery::Periodic { period_ms: 200 }),
        };
        assert_eq!(
            shown(&coop_history(asked)),
            shown(&Some(HistoryConfig::default().max_samples(3).max_age(1.5)))
        );
        assert_eq!(
            shown(&coop_recovery(asked)),
            shown(&Some(
                RecoveryConfig::<false>::default().periodic_queries(Duration::from_millis(200))
            ))
        );
        let heartbeat = SubscriberAsk {
            recovery: Some(Recovery::Heartbeat),
            ..none
        };
        assert_eq!(
            shown(&coop_recovery(heartbeat)),
            shown(&Some(RecoveryConfig::<false>::default().heartbeat()))
        );
        let samples = SubscriberAsk {
            recovery: Some(Recovery::Samples),
            ..none
        };
        assert_eq!(
            shown(&coop_recovery(samples)),
            shown(&Some(RecoveryConfig::<true>::default()))
        );
    }
}
