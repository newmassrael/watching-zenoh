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
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one. What is here is the handle (`Session`, its clone, equality and
// drop), its opening from a configuration, `close`, `is_closed`, `zid`, `id` and `info`, the error
// of a closed session, the declaration of a key expression and `undeclare` with the traits that
// say what can be undeclared, and the size of the channel that data is received on, which the
// default handlers read. The session of upstream is a table of declarations over a runtime of its
// own; this one is a handle over an engine (docs/zenoh-api-on-the-engine.md, decisions D1 and D3),
// so the tables are not copied, and the entities that read them (publishers, subscribers, queries,
// liveliness and matching) arrive with slices Z2 to Z6, and the three other channel sizes with Z3.

use std::{
    fmt,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

use async_trait::async_trait;
use zenoh_config::qos::PublisherQoSConfig;
#[cfg(feature = "unstable")]
use zenoh_config::wrappers::EntityGlobalId;
use zenoh_config::wrappers::ZenohId;
use zenoh_core::{Resolve, ResolveClosure, Wait};
#[cfg(any(feature = "unstable", feature = "internal"))]
use zenoh_protocol::core::Locator;
#[cfg(feature = "unstable")]
use zenoh_protocol::core::Reliability;
use zenoh_protocol::core::{CongestionControl, EntityId, ExprId, Parameters, Timestamp};
use zenoh_protocol::network::request::{self, ext::QueryTarget};
#[cfg(feature = "unstable")]
use zenoh_protocol::network::timestamp_stack::interception_point;
use zenoh_result::ZResult;
use zenoh_runtime::ZRuntime;

#[cfg(feature = "unstable")]
use crate::api::cancellation::CancellationToken;
#[cfg(feature = "declaration-watch")]
use crate::api::declaration_watch::{DeclarationEvent, DeclarationKind, DeclarationWatchBuilder};
#[cfg(feature = "unstable")]
use crate::api::info::{Face, FaceSink, Link, LinkEvent, Transport, TransportEvent};
#[cfg(feature = "unstable")]
use crate::api::sample::SourceInfo;
#[cfg(feature = "unstable")]
use crate::api::selector::ZenohParameters;
#[cfg(feature = "unstable")]
use crate::api::timestamp_stack::{
    GetTimestampCallback, TimestampInstrumentation, TimestampSource,
};
use crate::api::{
    builders::{
        close::{CloseBuilder, Closeable, Closee},
        publisher::{
            PublicationBuilderDelete, PublicationBuilderPut, PublisherBuilder,
            SessionDeleteBuilder, SessionPutBuilder,
        },
        querier::QuerierBuilder,
        query::SessionGetBuilder,
        queryable::QueryableBuilder,
        session::OpenBuilder,
        subscriber::SubscriberBuilder,
    },
    bytes::ZBytes,
    cancellation::{SyncGroup, SyncGroupNotifier},
    config::Config,
    encoding::Encoding,
    handlers::{Callback, DefaultHandler},
    info::SessionInfo,
    key_expr::{KeyExpr, KeyExprUndeclaration, PrefixHold, SessionAnchor, WireAnchor},
    liveliness::Liveliness,
    matching::{MatchingStatus, MatchingStatusType},
    publisher::Priority,
    query::{ConsolidationMode, QueryConsolidation, Reply, ReplyKeyExpr},
    queryable::Query,
    sample::{
        admit_links, admit_target, Atomic, LinkTerms, Links, Locality, Policy, QoS, Retry, Sample,
        SampleKind, TargetPeer, TimedWrites, ANY_LINKS, NO_PEER,
    },
    selector::Selector,
    subscriber::SubscriberKind,
    Id,
};

zconfigurable! {
    pub(crate) static ref API_DATA_RECEPTION_CHANNEL_SIZE: usize = 256;
}

/// The callback of a listener with the notifier that is let go with it: what the sink the engine
/// holds for the listener keeps, so that the notifier goes when the engine lets go of the sink and
/// the last call under way has returned.
#[cfg(feature = "unstable")]
struct Delivery<T> {
    callback: Callback<T>,
    _notifier: Option<SyncGroupNotifier>,
}

/// What a put or a delete asks of the engine, in the types of this crate: the key as the wire
/// names it, the payload and the settings of the publication. It is the one value the engines are
/// handed, so what they convert to their own types is the whole of their part of a publication.
// A build with no engine has nothing that reads the fields.
#[cfg_attr(not(wz_engine), allow(dead_code))]
pub(crate) struct Publication<'a> {
    /// The key expression the data is for.
    pub(crate) key: &'a str,
    /// The declaration of a prefix of the key that the wire names it by, `0` when it names none.
    pub(crate) scope: ExprId,
    /// What follows the declared prefix, `None` when the declaration covers the whole key.
    pub(crate) suffix: Option<String>,
    pub(crate) payload: ZBytes,
    pub(crate) kind: SampleKind,
    pub(crate) encoding: Encoding,
    pub(crate) congestion_control: CongestionControl,
    pub(crate) priority: Priority,
    pub(crate) is_express: bool,
    pub(crate) destination: Locality,
    /// The links the publication may be sent on.
    pub(crate) links: Links,
    /// The retry the publication states for the case where no link had room.
    pub(crate) retry: Retry,
    /// Whether the publication states that it reaches every link it may use or none.
    pub(crate) atomic: Atomic,
    /// The publisher the publication is made through, whose gate on each link it goes by; `None`
    /// for a publication of the session itself.
    #[cfg(feature = "link-history-gate")]
    pub(crate) publisher: Option<Id>,
    #[cfg(feature = "unstable")]
    pub(crate) reliability: Reliability,
    pub(crate) timestamp: Option<uhlc::Timestamp>,
    #[cfg(feature = "unstable")]
    pub(crate) source_info: Option<SourceInfo>,
    pub(crate) attachment: Option<ZBytes>,
    /// The timestamp stack of the message for the session's own subscribers, when the publication
    /// asks for its instrumentation: the points to record at, and what this node recorded at the
    /// send.
    #[cfg(feature = "unstable")]
    pub(crate) ts_stack: Option<zenoh_protocol::network::timestamp_stack::TimestampStack>,
    /// The stack of the message as it leaves the node: the one above with what the node records
    /// on a message it routes out.
    #[cfg(feature = "unstable")]
    pub(crate) wire_ts_stack: Option<zenoh_protocol::network::timestamp_stack::TimestampStack>,
    /// What copies a large payload into shared memory for a peer that could read it, when the
    /// configuration asks for the optimisation.
    #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
    pub(crate) shm_promoter: Option<&'a crate::api::shm::transport::Promoter>,
}

/// What a subscription asks of the engine, in the types of this crate: the key as the wire names
/// it, who it takes samples from, and what a sample is handed to.
// A build with no engine has nothing that reads the fields.
#[cfg_attr(not(wz_engine), allow(dead_code))]
pub(crate) struct Subscription<'a> {
    /// The key expression the samples are wanted for.
    pub(crate) key: &'a str,
    /// The declaration of a prefix of the key that the wire names it by, `0` when it names none.
    pub(crate) scope: ExprId,
    /// What follows the declared prefix, `None` when the declaration covers the whole key.
    pub(crate) suffix: Option<String>,
    pub(crate) origin: Locality,
    /// The links the subscription is declared to.
    pub(crate) links: Links,
    pub(crate) callback: Callback<Sample>,
    /// Held until the callback can be called no more: a wait on its group ends then.
    pub(crate) notifier: Option<SyncGroupNotifier>,
    /// What the node records on an instrumented sample it delivers to the callback.
    #[cfg(feature = "unstable")]
    pub(crate) timestamps: Arc<TimestampSource>,
}

/// What the declaration of a publisher asks of the engine, in the types of this crate: the key as
/// the wire names it and who the publisher writes to.
// A build with no engine has nothing that reads the fields.
#[cfg_attr(not(wz_engine), allow(dead_code))]
pub(crate) struct PublisherDeclaration<'a> {
    /// The key expression the publisher writes to.
    pub(crate) key: &'a str,
    /// The declaration of a prefix of the key that the wire names it by, `0` when it names none.
    pub(crate) scope: ExprId,
    /// What follows the declared prefix, `None` when the declaration covers the whole key.
    pub(crate) suffix: Option<String>,
    pub(crate) destination: Locality,
    /// The links the publisher's data may be sent on, which only an engine that reads a set of
    /// links takes a declaration to refuse.
    pub(crate) links: Links,
}

/// What the declaration of a queryable asks of the engine, in the types of this crate: the key as
/// the wire names it, who it answers, and what a query is handed to.
// A build with no engine has nothing that reads the fields.
#[cfg_attr(not(wz_engine), allow(dead_code))]
pub(crate) struct QueryableDeclaration<'a> {
    /// The key expression the queryable answers on.
    pub(crate) key: &'a str,
    /// The declaration of a prefix of the key that the wire names it by, `0` when it names none.
    pub(crate) scope: ExprId,
    /// What follows the declared prefix, `None` when the declaration covers the whole key.
    pub(crate) suffix: Option<String>,
    pub(crate) complete: bool,
    pub(crate) origin: Locality,
    /// The links the queryable is declared to.
    pub(crate) links: Links,
    pub(crate) callback: Callback<Query>,
    /// Held until the callback can be called no more: a wait on its group ends then.
    pub(crate) notifier: Option<SyncGroupNotifier>,
    /// The id of the session, which the replies say they come from.
    pub(crate) zid: ZenohId,
    /// What records on the timestamp stack of a query it receives and of the replies it sends.
    #[cfg(feature = "unstable")]
    pub(crate) timestamps: Arc<TimestampSource>,
    /// What copies a large reply into shared memory for a peer that could read it, when the
    /// configuration asks for the optimisation. Held for as long as the queryable is.
    #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
    pub(crate) shm_promoter: Option<Arc<crate::api::shm::transport::Promoter>>,
}

/// What a get asks of the engine, in the types of this crate: the key as the wire names it, the
/// settings of the query and what the replies are handed to.
// A build with no engine has nothing that reads the fields.
#[cfg_attr(not(wz_engine), allow(dead_code))]
pub(crate) struct QueryRequest<'a> {
    /// The key expression the query is for.
    pub(crate) key: &'a str,
    /// The declaration of a prefix of the key that the wire names it by, `0` when it names none.
    pub(crate) scope: ExprId,
    /// What follows the declared prefix, `None` when the declaration covers the whole key.
    pub(crate) suffix: Option<String>,
    /// The parameters of the selector, as the text they are sent in.
    pub(crate) parameters: &'a str,
    pub(crate) target: QueryTarget,
    /// The consolidation, with `Auto` resolved as the session resolves it.
    pub(crate) consolidation: ConsolidationMode,
    pub(crate) qos: QoS,
    pub(crate) destination: Locality,
    /// The links the query may be sent on.
    pub(crate) links: Links,
    /// The one node the query is addressed to, when it is.
    pub(crate) peer: TargetPeer,
    pub(crate) timeout: Duration,
    pub(crate) value: Option<(ZBytes, Encoding)>,
    pub(crate) attachment: Option<ZBytes>,
    #[cfg(feature = "unstable")]
    pub(crate) source_info: Option<SourceInfo>,
    /// The stack of a query that asks for its instrumentation: the points to record at, and what
    /// this node recorded at the send.
    #[cfg(feature = "unstable")]
    pub(crate) ts_stack: Option<zenoh_protocol::network::timestamp_stack::TimestampStack>,
    /// The stack of the query as it leaves the node: the one above with what the node records on
    /// a message it routes out.
    #[cfg(feature = "unstable")]
    pub(crate) wire_ts_stack: Option<zenoh_protocol::network::timestamp_stack::TimestampStack>,
    /// What records on the stack of each reply the query is given.
    #[cfg(feature = "unstable")]
    pub(crate) timestamps: Arc<TimestampSource>,
    /// What each reply is handed to; it is dropped when the last reply has been, which ends the
    /// channel of a handler.
    pub(crate) callback: Callback<Reply>,
    #[cfg(feature = "unstable")]
    pub(crate) cancellation_token: Option<CancellationToken>,
    /// The session or the querier that asks, whose close or undeclaration ends the query.
    pub(crate) owner: GetsOwner,
    /// Held until the callback can be called no more: the wait of a querier's undeclaration on its
    /// callbacks ends then.
    pub(crate) querier_notifier: Option<SyncGroupNotifier>,
    /// What copies a large value into shared memory for a peer that could read it, when the
    /// configuration asks for the optimisation.
    #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
    pub(crate) shm_promoter: Option<&'a crate::api::shm::transport::Promoter>,
}

/// What a liveliness query asks of the engine, in the types of this crate: the key as the wire
/// names it, how long to wait, and what the tokens that are alive are handed to.
// A build with no engine has nothing that reads the fields.
#[cfg_attr(not(wz_engine), allow(dead_code))]
pub(crate) struct LivelinessRequest<'a> {
    /// The key expression the tokens are asked for.
    pub(crate) key: &'a str,
    /// The declaration of a prefix of the key that the wire names it by, `0` when it names none.
    pub(crate) scope: ExprId,
    /// What follows the declared prefix, `None` when the declaration covers the whole key.
    pub(crate) suffix: Option<String>,
    pub(crate) timeout: Duration,
    /// The links the query is asked on, as the links of a query are.
    pub(crate) links: Links,
    /// What each token that is alive is handed to, as a reply; it is dropped when the query is
    /// over, which ends the channel of a handler.
    pub(crate) callback: Callback<Reply>,
    #[cfg(feature = "unstable")]
    pub(crate) cancellation_token: Option<CancellationToken>,
    /// Held until the callback is dropped, so that a close of the session that waits for
    /// callbacks waits for this query's as well: they run on a task of their own.
    pub(crate) notifier: Option<SyncGroupNotifier>,
}

/// What the declaration of a liveliness subscription asks of the engine, in the types of this
/// crate: the key as the wire names it, whether the tokens already alive are delivered first, and
/// what the changes are handed to.
// A build with no engine has nothing that reads the fields.
#[cfg_attr(not(wz_engine), allow(dead_code))]
pub(crate) struct LivelinessSubscription<'a> {
    /// The key expression the changes are wanted for.
    pub(crate) key: &'a str,
    /// The declaration of a prefix of the key that the wire names it by, `0` when it names none.
    pub(crate) scope: ExprId,
    /// What follows the declared prefix, `None` when the declaration covers the whole key.
    pub(crate) suffix: Option<String>,
    pub(crate) history: bool,
    /// The links the subscription asks, as the links of a subscription are.
    pub(crate) links: Links,
    pub(crate) callback: Callback<Sample>,
    /// Held until the callback can be called no more: a wait on its group ends then.
    pub(crate) notifier: Option<SyncGroupNotifier>,
}

/// What the engine finds the gets of a session or of one of its queriers by, and ends them by at
/// the session's close or the querier's undeclaration (`wz_capi_port::SessionApi::cancel_gets_of`): the
/// name of the session's state or of the querier's place, each standing while its gets can.
#[cfg(wz_engine)]
pub(crate) use wz_capi_port::GetsOwner;

/// A build with no engine asks no get, so no owner's name is read: the name is empty.
#[cfg(not(wz_engine))]
#[derive(Clone, Copy)]
pub(crate) struct GetsOwner;

#[cfg(not(wz_engine))]
impl GetsOwner {
    fn of_place<T: ?Sized>(_place: *const T) -> Self {
        Self
    }

    fn of_querier<T: ?Sized>(_place: *const T) -> Self {
        Self
    }
}

/// What the declaration of a querier asks of the engine, in the types of this crate: the key as
/// the wire names it and who the querier asks.
// A build with no engine has nothing that reads the fields.
#[cfg_attr(not(wz_engine), allow(dead_code))]
pub(crate) struct QuerierDeclaration<'a> {
    /// The key expression the querier asks on.
    pub(crate) key: &'a str,
    /// The declaration of a prefix of the key that the wire names it by, `0` when it names none.
    pub(crate) scope: ExprId,
    /// What follows the declared prefix, `None` when the declaration covers the whole key.
    pub(crate) suffix: Option<String>,
    pub(crate) destination: Locality,
    /// The links the querier's queries may be sent on, which only an engine that reads a set of
    /// links takes a declaration to refuse.
    pub(crate) links: Links,
}

/// Who reads a session once its open returns.
#[cfg(feature = "program-driver")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TurnedBy {
    /// The library: the tasks the engine's open starts.
    Library,
    /// A driver of the program's, which the open hands the session to as it returns.
    Driver,
}

/// The driver's end of a session opened for a driver of the program's
/// ([`OpenBuilder::for_driver`](crate::session::OpenBuilder::for_driver)): the session as a
/// [`DrivenSession`](wz_capi_port::DrivenSession) armed for that driver, which makes the turns the
/// library's own tasks would make (docs/design/tokio-engine-exit.md section 2.3). A clone is the
/// same driver's end.
///
/// One thing turns the session, and it is this: while no turn is made nothing is read, no
/// callback is called, no timeout is judged and no keep-alive is sent. A callback is called
/// inside the turn that read what it is handed, so a wait that blocks inside one is refused by
/// name. A close of the session waits for the run to end, which it does when a turn finds the
/// session closed and the driver ends it, or when the last clone of this goes.
#[cfg(feature = "program-driver")]
#[derive(Clone)]
pub struct SessionDriver(Arc<coop_engine::Driver>);

#[cfg(feature = "program-driver")]
impl std::fmt::Debug for SessionDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionDriver").finish_non_exhaustive()
    }
}

#[cfg(feature = "program-driver")]
impl SessionDriver {
    /// The run the driver's turns name ([`DrivenSession::turn`](wz_capi_port::DrivenSession::turn)).
    pub fn run(&self) -> wz_capi_port::DrivenRun {
        self.0.run()
    }

    /// Turn the session on the tokio runtime that polls the future: its read's turns, each waiting
    /// by the reactor's readiness on the handles the turn named, and its keep-alives' turns beside
    /// them, until the session is closed (`wz_driver_tokio`). The run ends when the future
    /// completes or is dropped.
    #[cfg(unix)]
    pub fn drive(self) -> impl std::future::Future<Output = ()> + Send + 'static {
        let run = self.0.run();
        let lease = wz_driver_tokio::lease_turns(self.clone());
        let read = wz_driver_tokio::read_turns(self, run, coop_engine::READ_WAIT_MS);
        async move {
            let ((), ()) = tokio::join!(read, lease);
        }
    }
}

#[cfg(feature = "program-driver")]
impl wz_capi_port::DrivenSession for SessionDriver {
    fn turn(
        &self,
        run: wz_capi_port::DrivenRun,
        most_ms: u32,
        waits: &mut Vec<wz_capi_port::DriveHandle>,
    ) -> wz_capi_port::DrivenTurn {
        self.0.turn(run, most_ms, waits)
    }

    fn lease_turn(&self) -> Option<u64> {
        self.0.lease_turn()
    }

    fn pace_batches(&self, wake: Arc<dyn Fn() + Send + Sync>) -> Option<u64> {
        self.0.pace_batches(wake)
    }

    fn batch_turn(&self) -> bool {
        self.0.batch_turn()
    }

    fn end_paced_batches(&self) {
        self.0.end_paced_batches();
    }

    fn watch_lease(&self, lease: std::task::Waker) {
        self.0.watch_lease(lease);
    }

    fn end(&self, run: wz_capi_port::DrivenRun) {
        self.0.end(run);
    }
}

/// What a session is run by: the engine that holds its faces, its declarations and its clock.
///
/// The engine is selected by a feature of the build (decision D5): the cooperative one. A build
/// that selects none has no engine to open a session on, and its [`Session::open`] says so; the
/// type is then empty.
enum Engine {
    /// A session on the cooperative engine. Boxed: the enum is one pointer whatever the session
    /// holds.
    #[cfg(feature = "engine-coop")]
    Coop(Box<coop_engine::CoopSession>),
}

#[cfg(not(wz_engine))]
impl Engine {
    fn open(
        _config: &Config,
        #[cfg(feature = "shared-memory")] _shm_clients: Option<
            Arc<zenoh_shm::api::client_storage::ShmClientStorage>,
        >,
    ) -> ZResult<(Engine, ZenohId)> {
        bail!("this build of zenoh selects no engine: enable the feature `engine-coop`")
    }

    fn is_closed(&self) -> bool {
        match *self {}
    }

    fn session_policy(&self) -> &Policy {
        match *self {}
    }

    fn publisher_qos_overwrite(&self, _key_expr: &str) -> PublisherQoSConfig {
        match *self {}
    }

    fn close(&self) {
        match *self {}
    }

    fn acquire_keyexpr(&self, _keyexpr: &str) -> ZResult<Option<PrefixHold>> {
        match *self {}
    }

    fn release_keyexpr(&self, _hold: PrefixHold) {
        match *self {}
    }

    fn next_entity_id(&self) -> Option<Id> {
        match *self {}
    }

    fn peer_identities(&self) -> Vec<(Vec<u8>, u8)> {
        match *self {}
    }

    #[cfg(feature = "unstable")]
    fn faces(&self) -> Vec<Face> {
        match *self {}
    }

    fn node_timestamp(&self) -> Option<uhlc::Timestamp> {
        match *self {}
    }

    fn wall_time(&self) -> Option<uhlc::NTP64> {
        match *self {}
    }

    #[cfg(feature = "internal")]
    fn node_hlc(&self) -> Option<NodeHlc> {
        match *self {}
    }

    #[cfg(feature = "unstable")]
    fn records_routing(&self) -> bool {
        match *self {}
    }

    #[cfg(feature = "unstable")]
    fn install_interception_source(&self, _timestamps: &Arc<TimestampSource>) {
        match *self {}
    }

    #[cfg(feature = "unstable")]
    fn node_clock(&self) -> Box<dyn Fn() -> Option<uhlc::Timestamp> + Send + Sync> {
        match *self {}
    }

    #[cfg(any(feature = "unstable", feature = "internal"))]
    fn listen_locators(&self) -> Vec<String> {
        match *self {}
    }

    #[cfg(feature = "unstable")]
    fn watch_faces(&self, _sink: FaceSink, _history: bool) -> ZResult<u64> {
        match *self {}
    }

    #[cfg(feature = "unstable")]
    fn unwatch_faces(&self, _id: u64) {
        match *self {}
    }

    fn publish(&self, _publication: Publication<'_>) -> ZResult<()> {
        match *self {}
    }

    fn declare_subscriber(&self, _subscription: Subscription<'_>) -> ZResult<Id> {
        match *self {}
    }

    fn undeclare_subscriber(&self, _id: Id) {
        match *self {}
    }

    fn declare_publisher(&self, _publisher: PublisherDeclaration<'_>) -> ZResult<Id> {
        match *self {}
    }

    fn undeclare_publisher(&self, _id: Id) {
        match *self {}
    }

    fn declare_queryable(&self, _queryable: QueryableDeclaration<'_>) -> ZResult<Id> {
        match *self {}
    }

    fn undeclare_queryable(&self, _id: Id) {
        match *self {}
    }

    fn query(&self, _request: QueryRequest<'_>) -> ZResult<()> {
        match *self {}
    }

    fn cancel_gets_of(&self, _owner: GetsOwner) {
        match *self {}
    }

    fn declare_querier(&self, _querier: QuerierDeclaration<'_>) -> ZResult<Id> {
        match *self {}
    }

    fn undeclare_querier(&self, _id: Id) {
        match *self {}
    }

    fn declare_matching_listener(
        &self,
        _kind: MatchingStatusType,
        _key: &str,
        _destination: Locality,
        _callback: Callback<MatchingStatus>,
        _notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        match *self {}
    }

    fn undeclare_matching_listener(&self, _id: Id) {
        match *self {}
    }

    #[cfg(feature = "declaration-watch")]
    fn declare_decl_watch(
        &self,
        _kind: DeclarationKind,
        _key: Option<&str>,
        _callback: Callback<DeclarationEvent>,
        _notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<u64> {
        match *self {}
    }

    #[cfg(feature = "declaration-watch")]
    fn undeclare_decl_watch(&self, _row: u64) {
        match *self {}
    }

    #[cfg(feature = "session-lifecycle")]
    fn host_session_lifecycle(
        &self,
        _policy: crate::api::session_lifecycle::LifecyclePolicy,
    ) -> ZResult<crate::api::session_lifecycle::HostedLifecycle> {
        match *self {}
    }

    fn declare_liveliness_token(
        &self,
        _key: &str,
        _scope: ExprId,
        _suffix: Option<String>,
        _links: Links,
    ) -> ZResult<Id> {
        match *self {}
    }

    fn undeclare_liveliness_token(&self, _id: Id) {
        match *self {}
    }

    fn declare_liveliness_subscriber(
        &self,
        _subscription: LivelinessSubscription<'_>,
    ) -> ZResult<Id> {
        match *self {}
    }

    fn liveliness_query(&self, _request: LivelinessRequest<'_>) -> ZResult<()> {
        match *self {}
    }

    fn matching_status(
        &self,
        _kind: MatchingStatusType,
        _key: &str,
        _destination: Locality,
    ) -> ZResult<bool> {
        match *self {}
    }
}

/// The cooperative engine (`engine-coop`):
/// each operation it does not carry for this crate is refused by name, and one that holds nothing
/// to refuse (an undeclaration of what was never declared) does nothing.
#[cfg(feature = "engine-coop")]
impl Engine {
    /// Open a session on this engine, from the document the configuration is, under `snapshot`,
    /// the policies and the limits the open resolved (`Config::resolve_policies`).
    fn open(
        config: &Config,
        snapshot: wz_session_core::policy_document::Resolved,
        #[cfg(feature = "shared-memory")] shm_clients: Option<
            Arc<zenoh_shm::api::client_storage::ShmClientStorage>,
        >,
        #[cfg(feature = "program-driver")] turned_by: TurnedBy,
    ) -> ZResult<(Engine, ZenohId)> {
        let (session, zid) = coop_engine::CoopSession::open(
            config,
            snapshot,
            #[cfg(feature = "shared-memory")]
            shm_clients,
            #[cfg(feature = "program-driver")]
            turned_by,
        )?;
        Ok((Engine::Coop(Box::new(session)), zid))
    }

    /// Hand the session to the driver its open was for (`coop_engine::CoopSession::hand_to_driver`).
    #[cfg(feature = "program-driver")]
    fn hand_to_driver(&self) -> ZResult<SessionDriver> {
        self.coop()
            .hand_to_driver()
            .map(|driver| SessionDriver(Arc::new(driver)))
    }

    /// Which large payloads the session copies into its provider, as the open compiled it.
    #[cfg(all(feature = "unstable", feature = "shared-memory"))]
    fn shm_promotion(&self) -> wz_open_plan::session_defaults::ShmPromotion {
        self.coop().shm_promotion()
    }

    /// Admit a peer key on the session's links (`coop_engine::CoopSession::add_pubkey`).
    #[cfg(feature = "internal")]
    fn add_pubkey(&self, public_key_pem: &str) -> ZResult<()> {
        self.coop().add_pubkey(public_key_pem)
    }

    /// The axes each face's handshake settled (`coop_engine::CoopSession::negotiated_axes`).
    #[cfg(feature = "internal")]
    fn negotiated_axes(
        &self,
    ) -> ZResult<Vec<(ZenohId, wz_session_core::handshake_axes::NegotiatedAxes)>> {
        Ok(self.coop().negotiated_axes())
    }

    /// The session the engine is: the one variant a build that selects this engine alone has.
    fn coop(&self) -> &coop_engine::CoopSession {
        let Engine::Coop(coop) = self;
        coop
    }

    fn is_closed(&self) -> bool {
        self.coop().is_closed()
    }

    /// `coop_engine::CoopSession::is_in_program_call`.
    #[cfg(feature = "app-transport")]
    fn is_in_program_call(&self) -> bool {
        self.coop().is_in_program_call()
    }

    fn session_policy(&self) -> &Policy {
        self.coop().policy()
    }

    fn publisher_qos_overwrite(&self, key_expr: &str) -> PublisherQoSConfig {
        self.coop().publisher_qos_overwrite(key_expr)
    }

    fn close(&self) {
        self.coop().close()
    }

    fn acquire_keyexpr(&self, keyexpr: &str) -> ZResult<Option<PrefixHold>> {
        self.coop().acquire_keyexpr(keyexpr)
    }

    /// The key expression declarations the engine holds, `(id, key)` in declaration order.
    #[cfg(test)]
    fn keyexpr_declarations(&self) -> Vec<(ExprId, String)> {
        self.coop().keyexpr_declarations()
    }

    /// Whether the engine holds the write filter `id`, through the port.
    #[cfg(test)]
    fn write_filter_active(&self, id: Id) -> bool {
        self.coop().write_filter_active(id)
    }

    /// Ask the get `order` names of the engine through the port.
    #[cfg(test)]
    fn port_get(
        &self,
        order: &wz_capi_port::GetOrder<'_>,
        callback: wz_capi_port::ReplyCallback,
    ) -> Result<usize, wz_capi_port::Refusal> {
        self.coop().port_get(order, callback)
    }

    fn release_keyexpr(&self, hold: PrefixHold) {
        self.coop().release_keyexpr(hold)
    }

    fn next_entity_id(&self) -> Option<Id> {
        self.coop().next_entity_id()
    }

    fn peer_identities(&self) -> Vec<(Vec<u8>, u8)> {
        self.coop().peer_identities()
    }

    /// The transport of every established peer with the links under it, through the engine's
    /// connectivity.
    #[cfg(feature = "unstable")]
    fn faces(&self) -> Vec<Face> {
        self.coop().faces()
    }

    fn node_timestamp(&self) -> Option<uhlc::Timestamp> {
        self.coop().node_timestamp()
    }

    /// The wall clock's time the session's own clock tells (`SessionApi::wall_ntp64`).
    fn wall_time(&self) -> Option<uhlc::NTP64> {
        self.coop().wall_time()
    }

    /// The engine's node clock, lent while the engine stands ([`NodeHlc::over_coop`]); `None`
    /// for a session whose role does not stamp, as upstream's runtime holds none.
    #[cfg(feature = "internal")]
    fn node_hlc(&self) -> Option<NodeHlc> {
        NodeHlc::over_coop(self.coop())
    }

    /// The engine runs one session and routes for it alone, so the session records the routing
    /// of what it sends on its own stack.
    #[cfg(feature = "unstable")]
    fn records_routing(&self) -> bool {
        false
    }

    /// No node beside the session records an interception: the session records its own with
    /// its callback where it has one.
    #[cfg(feature = "unstable")]
    fn install_interception_source(&self, _timestamps: &Arc<TimestampSource>) {}

    /// The engine's node clock as a function, which reaches the engine for each read and keeps
    /// it standing no longer than its session does: `None` from a node whose role does not stamp
    /// and once the engine is gone.
    #[cfg(feature = "unstable")]
    fn node_clock(&self) -> Box<dyn Fn() -> Option<uhlc::Timestamp> + Send + Sync> {
        let clock = self.coop().clock();
        Box::new(move || clock.timestamp())
    }

    #[cfg(any(feature = "unstable", feature = "internal"))]
    fn listen_locators(&self) -> Vec<String> {
        self.coop().listen_locators()
    }

    #[cfg(feature = "unstable")]
    fn watch_faces(&self, sink: FaceSink, history: bool) -> ZResult<u64> {
        self.coop().watch_faces(sink, history)
    }

    #[cfg(feature = "unstable")]
    fn unwatch_faces(&self, id: u64) {
        self.coop().unwatch_faces(id)
    }

    fn publish(&self, publication: Publication<'_>) -> ZResult<()> {
        self.coop().publish(publication)
    }

    fn declare_subscriber(&self, subscription: Subscription<'_>) -> ZResult<Id> {
        self.coop().declare_subscriber(subscription)
    }

    fn undeclare_subscriber(&self, id: Id) {
        self.coop().undeclare_subscriber(id)
    }

    fn declare_publisher(&self, publisher: PublisherDeclaration<'_>) -> ZResult<Id> {
        self.coop().declare_publisher(publisher)
    }

    fn undeclare_publisher(&self, id: Id) {
        self.coop().undeclare_publisher(id)
    }

    fn declare_queryable(&self, queryable: QueryableDeclaration<'_>) -> ZResult<Id> {
        self.coop().declare_queryable(queryable)
    }

    fn undeclare_queryable(&self, id: Id) {
        self.coop().undeclare_queryable(id)
    }

    fn query(&self, request: QueryRequest<'_>) -> ZResult<()> {
        self.coop().query(request)
    }

    fn cancel_gets_of(&self, owner: GetsOwner) {
        self.coop().cancel_gets_of(owner)
    }

    fn declare_querier(&self, querier: QuerierDeclaration<'_>) -> ZResult<Id> {
        self.coop().declare_querier(querier)
    }

    fn undeclare_querier(&self, id: Id) {
        self.coop().undeclare_querier(id)
    }

    fn declare_matching_listener(
        &self,
        kind: MatchingStatusType,
        key: &str,
        destination: Locality,
        callback: Callback<MatchingStatus>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        self.coop()
            .declare_matching_listener(kind, key, destination, callback, notifier)
    }

    fn undeclare_matching_listener(&self, id: Id) {
        self.coop().undeclare_matching_listener(id)
    }

    #[cfg(feature = "declaration-watch")]
    fn declare_decl_watch(
        &self,
        kind: DeclarationKind,
        key: Option<&str>,
        callback: Callback<DeclarationEvent>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<u64> {
        self.coop()
            .declare_decl_watch(kind, key, callback, notifier)
    }

    #[cfg(feature = "declaration-watch")]
    fn undeclare_decl_watch(&self, row: u64) {
        self.coop().undeclare_decl_watch(row)
    }

    #[cfg(feature = "session-lifecycle")]
    fn host_session_lifecycle(
        &self,
        policy: crate::api::session_lifecycle::LifecyclePolicy,
    ) -> ZResult<crate::api::session_lifecycle::HostedLifecycle> {
        self.coop().host_session_lifecycle(policy)
    }

    fn declare_liveliness_token(
        &self,
        key: &str,
        scope: ExprId,
        suffix: Option<String>,
        links: Links,
    ) -> ZResult<Id> {
        self.coop()
            .declare_liveliness_token(key, scope, suffix, links)
    }

    fn undeclare_liveliness_token(&self, id: Id) {
        self.coop().undeclare_liveliness_token(id)
    }

    fn declare_liveliness_subscriber(
        &self,
        subscription: LivelinessSubscription<'_>,
    ) -> ZResult<Id> {
        self.coop().declare_liveliness_subscriber(subscription)
    }

    fn liveliness_query(&self, request: LivelinessRequest<'_>) -> ZResult<()> {
        self.coop().liveliness_query(request)
    }

    fn matching_status(
        &self,
        kind: MatchingStatusType,
        key: &str,
        destination: Locality,
    ) -> ZResult<bool> {
        self.coop().matching_status(kind, key, destination)
    }
}

/// What the plan of an open reads from the configuration, and the refusals an open makes of it
/// before any engine is asked: the same for every engine a build selects.
#[cfg(wz_engine)]
mod open_document {
    use wz_open_plan::open_plan::{key_state, EngineBuild, KeyState, OpenRefusal, SessionReach};
    use wz_open_plan::zenoh_config::SESSION_HONOURED_KEYS;
    use wz_session_core::endpoint::ShownEndpoint;
    use wz_session_core::WhatAmI as EngineWhatAmI;
    use zenoh_config::{wrappers::ZenohId, ExpandedConfig, ModeDependent};
    use zenoh_protocol::core::{EndPoints, WhatAmI};
    use zenoh_result::ZResult;

    /// The role of the engine that is the mode of the configuration.
    pub(super) fn role_of(mode: WhatAmI) -> EngineWhatAmI {
        match mode {
            WhatAmI::Router => EngineWhatAmI::Router,
            WhatAmI::Peer => EngineWhatAmI::Peer,
            WhatAmI::Client => EngineWhatAmI::Client,
        }
    }

    /// The words upstream's link says when it cannot bind the listener of `endpoint`, for the
    /// links whose words were read off the pinned source (`io/zenoh-links/`): they differ per
    /// protocol in what they call the protocol and in saying `bound to` or `on`. `None` for a
    /// protocol this does not know, which keeps the generic words and does not guess.
    pub(super) fn listener_failure(endpoint: &str) -> Option<String> {
        let (scheme, rest) = endpoint.split_once('/')?;
        let address = rest.split('#').next().unwrap_or(rest);
        match scheme {
            "tcp" => Some(format!(
                "Can not create a new TCP listener bound to {address}: the address cannot be bound"
            )),
            "quic" => Some(format!(
                "Can not create a new QUIC listener on {address}: the address cannot be bound"
            )),
            _ => None,
        }
    }

    /// The endpoints the configuration says to connect to as `mode`, each one dialled on its own.
    ///
    /// An entry that names a strategy over a group of locators is refused, by the key: the engine
    /// dials the endpoints it is told of and has no choice among a group of them to make.
    pub(super) fn connect_endpoints(
        config: &ExpandedConfig,
        mode: WhatAmI,
    ) -> ZResult<Vec<String>> {
        let mut endpoints = Vec::new();
        for entry in config.connect.endpoints.get(mode).into_iter().flatten() {
            match entry {
                EndPoints::Single(endpoint) => endpoints.push(endpoint.to_string()),
                EndPoints::Locators(_) => bail!(
                    "this engine cannot open a configuration whose `connect/endpoints` names a \
                     strategy over a group of locators"
                ),
            }
        }
        Ok(endpoints)
    }

    /// The document the plan reads: the whole configuration as JSON, with the mode and the id the
    /// session stands on stated, so that what the engine reads is what the session reports.
    ///
    /// The sections `INERT_SECTIONS` names are left out: upstream built so never reads them, and
    /// the engine's reader, which refuses an instruction to a part it was built without, would
    /// refuse an open upstream's would make.
    pub(super) fn document_of(
        config: &ExpandedConfig,
        role: EngineWhatAmI,
        zid: &ZenohId,
    ) -> ZResult<serde_json::Value> {
        let mut document = rendered(config)?; // `config` derefs to the configuration it expands
        let object = document
            .as_object_mut()
            .ok_or_else(|| zerror!("the configuration is not an object"))?;
        object.retain(|section, _| !INERT_SECTIONS.contains(&section.as_str()));
        object.insert("mode".to_owned(), role.to_str().into());
        object.insert("id".to_owned(), zid.to_string().into());
        Ok(document)
    }

    /// The configuration as the document an operator would have written it.
    ///
    /// Serialising the configuration states every optional field, as `null` where it is absent
    /// (`id`, `interfaces`, `link_protocols` and `flows` of a low pass filter, the same of an
    /// access rule, a downsampling item). The reader of the plan is written for an operator's
    /// document, which leaves a field out to mean its default, and refuses a `null` where it
    /// expects a string or a list, as upstream's own reader would a `null` it has no `Option` for.
    /// So a member that is `null` is left out, which says the same thing.
    pub(super) fn rendered(config: &zenoh_config::Config) -> ZResult<serde_json::Value> {
        fn without_nulls(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(members) => {
                    members.retain(|_, member| !member.is_null());
                    for member in members.values_mut() {
                        without_nulls(member);
                    }
                    // A section that held nothing but absent fields is absent itself: the reader
                    // takes an empty object for a value of its own, and `gateway: {}` is not a key.
                    members.retain(|_, member| !member.as_object().is_some_and(|m| m.is_empty()));
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(without_nulls),
                _ => {}
            }
        }
        let mut document = serde_json::to_value(config)?;
        without_nulls(&mut document);
        Ok(document)
    }

    /// The refusal of a configuration whose entries of one list share an `id`, in the words
    /// upstream refuses it in when it builds the interceptors of a session
    /// (`zenoh/src/net/routing/interceptor/`: one check per list, each with its own opening).
    ///
    /// Upstream makes the check when the session opens, over the list it was given, and the open
    /// fails with it; so does this one. The lists are the interceptors' (downsampling, the low
    /// pass filter, the QoS overwrite of the network) and, when the access control is enabled,
    /// its rules, subjects and policies, which upstream builds only then.
    pub(super) fn refuse_repeated_ids(document: &serde_json::Value) -> ZResult<()> {
        fn repeated(entries: Option<&serde_json::Value>) -> Option<&str> {
            let mut seen = std::collections::HashSet::new();
            entries?
                .as_array()?
                .iter()
                .filter_map(|entry| entry.get("id")?.as_str())
                .find(|id| !seen.insert(*id))
        }
        if let Some(id) = repeated(document.get("downsampling")) {
            bail!("Invalid Downsampling config: id '{id}' is repeated");
        }
        if let Some(id) = repeated(document.get("low_pass_filter")) {
            bail!("Invalid low-pass filter config: id '{id}' is repeated");
        }
        if let Some(id) = repeated(document.pointer("/qos/network")) {
            bail!("Invalid Qos Overwrite config: id '{id}' is repeated");
        }
        if let Some(acl) = document
            .get("access_control")
            .filter(|acl| acl.get("enabled").and_then(serde_json::Value::as_bool) == Some(true))
        {
            refuse_malformed_access_control(acl)?;
        }
        Ok(())
    }

    /// The checks upstream makes of an enabled access control when it builds its policy, in the
    /// order it makes them and in its words
    /// (`zenoh/src/net/routing/interceptor/authorization.rs` @ `fn policy_information_point(`
    /// and the loop over the lists before it): the three lists come together, an empty one leaves
    /// the policy empty and is judged no further, then the ids, the subjects' values and what each
    /// policy names.
    fn refuse_malformed_access_control(acl: &serde_json::Value) -> ZResult<()> {
        use std::collections::HashSet;

        use serde_json::Value;

        let list = |name: &str| acl.get(name).and_then(Value::as_array);
        let (Some(rules), Some(subjects), Some(policies)) =
            (list("rules"), list("subjects"), list("policies"))
        else {
            bail!("All ACL rules/subjects/policies config lists must be provided");
        };
        if rules.is_empty() || subjects.is_empty() || policies.is_empty() {
            return Ok(());
        }
        let text = |entry: &'_ Value, key: &str| {
            entry
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let blank = |value: &str| value.trim().is_empty();
        if rules.iter().any(|rule| blank(&text(rule, "id"))) {
            bail!("Found empty rule id in rules list");
        }
        if subjects.iter().any(|subject| blank(&text(subject, "id"))) {
            bail!("Found empty subject id in subjects list");
        }
        let mut rule_ids = HashSet::new();
        for rule in rules {
            let id = text(rule, "id");
            if !rule_ids.insert(id.clone()) {
                bail!("Rule id must be unique: id '{id}' is repeated");
            }
        }
        let mut subject_ids = HashSet::new();
        for subject in subjects {
            let id = text(subject, "id");
            if subject_ids.contains(&id) {
                bail!("Subject id must be unique: id '{id}' is repeated");
            }
            for (key, what) in [
                ("interfaces", "interface"),
                ("cert_common_names", "cert_common_name"),
                ("usernames", "username"),
            ] {
                let any_blank = subject
                    .get(key)
                    .and_then(Value::as_array)
                    .is_some_and(|values| {
                        values
                            .iter()
                            .any(|value| blank(value.as_str().unwrap_or_default()))
                    });
                if any_blank {
                    bail!("Found empty {what} value in subject '{id}'");
                }
            }
            subject_ids.insert(id);
        }
        let mut policy_ids = HashSet::new();
        for (number, policy) in policies.iter().enumerate() {
            if let Some(id) = policy.get("id").and_then(Value::as_str) {
                if !policy_ids.insert(id.to_owned()) {
                    bail!("Policy id must be unique: id '{id}' is repeated");
                }
            }
            let named = |key: &str| {
                policy
                    .get(key)
                    .and_then(Value::as_array)
                    .map(|values| {
                        values
                            .iter()
                            .map(|value| value.as_str().unwrap_or_default().to_owned())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            };
            let (policy_rules, policy_subjects) = (named("rules"), named("subjects"));
            if policy_rules.is_empty() || policy_subjects.is_empty() {
                bail!("Policy #{number} is malformed: empty subjects or rules list");
            }
            for subject in &policy_subjects {
                if blank(subject) {
                    bail!("Found empty subject id in policy #{number}");
                }
                if !subject_ids.contains(subject) {
                    bail!(
                        "Subject '{subject}' in policy #{number} does not exist in subjects list"
                    );
                }
            }
            for rule in &policy_rules {
                if blank(rule) {
                    bail!("Found empty rule id in policy #{number}");
                }
                if !rule_ids.contains(rule) {
                    bail!("Rule '{rule}' in policy #{number} does not exist in rules list");
                }
            }
        }
        Ok(())
    }

    /// Decision D6: refuse, by name, the keys of `document` the engine does not act on for this
    /// crate's session, that upstream acts on, and whose value is not the default's.
    ///
    /// They are the keys `ignored` lists, every leaf the document carries that the engine `E` does
    /// not act on, and the keys only a session applies that this crate's session does not on it
    /// (`reach`); the document is the whole configuration, so most of them hold the default. A key that upstream itself does nothing with ([`KeyState::Inert`]) is accepted
    /// whatever its value, and a key no list knows ([`None`]) is refused as the unmapped ones are.
    pub(super) fn refuse_unmapped<E: EngineBuild>(
        ignored: &[String],
        document: &serde_json::Value,
        reach: SessionReach,
    ) -> ZResult<()> {
        // The default in the shape the document has, nulls left out, or a key whose default is
        // `null` would differ from the document that states nothing.
        let default = rendered(&zenoh_config::Config::default())?;
        let unmapped: Vec<String> = ignored
            .iter()
            .map(String::as_str)
            .chain(SESSION_HONOURED_KEYS.iter().copied())
            .filter(|key| {
                !matches!(
                    key_state::<E>(key, reach),
                    Some(KeyState::Inert | KeyState::Mapped)
                )
            })
            .filter(|key| !inert_in_this_build(key))
            .filter(|key| {
                let pointer = format!("/{key}");
                document.pointer(&pointer) != default.pointer(&pointer)
            })
            .map(|key| match document.pointer(&format!("/{key}")) {
                Some(value) => format!("`{key}` = {value}"),
                None => format!("`{key}`"),
            })
            .collect();
        if unmapped.is_empty() {
            Ok(())
        } else {
            bail!(
                "this engine does not act on the configuration it is given: {}",
                unmapped.join(", ")
            )
        }
    }

    /// Whether a key does nothing in this build, as it does nothing in upstream's built without
    /// the same feature: the plugins are loaded by a runtime built with `plugins`
    /// (`zenoh/Cargo.toml` @ `plugins = []`), and without it `plugins_loading/*` and `plugins/*`
    /// are read into the configuration and no plugin is loaded or configured. A build with the
    /// feature is another matter, and a plugin it was asked for is not silently left unloaded.
    fn inert_in_this_build(key: &str) -> bool {
        key.split('/')
            .next()
            .is_some_and(|section| INERT_SECTIONS.contains(&section))
    }

    /// The top-level sections that do nothing in this build, as `inert_in_this_build` says.
    #[cfg(not(feature = "plugins"))]
    const INERT_SECTIONS: &[&str] = &["plugins", "plugins_loading"];
    #[cfg(feature = "plugins")]
    const INERT_SECTIONS: &[&str] = &[];

    /// An open the plan refuses, in the words upstream refuses it in where it does, and by the key
    /// the refusal is about where it does not.
    pub(super) fn refusal_error(refusal: OpenRefusal) -> zenoh_result::Error {
        match refusal {
            OpenRefusal::NothingToDial => {
                zerror!("No peer specified and multicast scouting deactivated!").into()
            }
            OpenRefusal::GroupInConnect => {
                zerror!("Forbidden multicast endpoint in connect list!").into()
            }
            OpenRefusal::QosWithLowlatency => {
                zerror!("'qos' and 'lowlatency' options are incompatible").into()
            }
            OpenRefusal::GossipTarget => {
                zerror!("\"client\" is not allowed as gossip target").into()
            }
            other => zerror!(
                "this configuration cannot be opened ({:?}, key: {})",
                other,
                other.key()
            )
            .into(),
        }
    }

    /// The error of a deadline that passed, which is what upstream's `tokio::time::timeout`
    /// answers: the same words when it is shown (`deadline has elapsed`) and the same shape when
    /// it is debugged (`Elapsed(())`), which is how a program that unwraps an open reads it.
    #[derive(Debug)]
    struct Elapsed(());

    impl std::fmt::Display for Elapsed {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("deadline has elapsed")
        }
    }

    impl std::error::Error for Elapsed {}

    /// An open that could not bind its listener on `endpoint`, as upstream's fails it: with the
    /// deadline's own error when the bind phase had one (`listen/timeout_ms` above zero), which
    /// upstream arms as a `tokio::time::timeout` around the whole phase, and in the words of the
    /// endpoint's link when it had none. `None` for a link whose words were not read.
    pub(super) fn listener_error(
        endpoint: &str,
        listen_deadline: bool,
    ) -> Option<zenoh_result::Error> {
        let words = listener_failure(endpoint)?;
        Some(if listen_deadline {
            Box::new(Elapsed(())) as zenoh_result::Error
        } else {
            zerror!("{words}").into()
        })
    }

    /// The endpoints the configuration says to connect to as `mode`, as upstream writes them when it
    /// says which it could not connect to, but for the keys their configs state, which are not
    /// written.
    pub(super) fn peers_text(config: &ExpandedConfig, mode: WhatAmI) -> String {
        config.connect.endpoints.get(mode).map_or_else(
            || "[]".to_owned(),
            |peers| {
                let shown: Vec<String> = peers
                    .iter()
                    .map(|peer| ShownEndpoint(&format!("{peer:?}")).to_string())
                    .collect();
                format!("[{}]", shown.join(", "))
            },
        )
    }
}

// The cooperative engine's session.
#[cfg(feature = "engine-coop")]
mod coop_engine;
// What the engine is handed and hands back through the port.
#[cfg(feature = "engine-coop")]
mod port_glue;
// The engine and the readings zenoh-ext hosts its advanced entities through
// (`zenoh::internal::advanced_host`).
#[cfg(feature = "advanced-host")]
pub(crate) mod advanced_host;
#[cfg(feature = "engine-coop")]
mod query_glue;

/// A querier of a session: its id, which is the engine's for its interest, and the place that
/// owns the gets it asks ([`GetsOwner`]).
struct QuerierEntry {
    id: Id,
    owner: Arc<OwnerPlace>,
}

/// The place a querier's gets are owned by. A query being asked holds it, so its address names no
/// other querier's until the query has looked at `ended`, which the undeclaration sets before it
/// ends the querier's gets: a query its end did not find is ended by the query itself.
struct OwnerPlace {
    ended: AtomicBool,
}

impl OwnerPlace {
    fn owner(&self) -> GetsOwner {
        GetsOwner::of_querier(self)
    }
}

/// The state of a session. A handle ([`Session`]) is one more reference to it, and the entities a
/// session declares hold it by [`WeakSession`], so that dropping the last handle closes it.
#[allow(dead_code)] // to allow using `id` with `unstable` feature
pub(crate) struct SessionInner {
    /// See [`WeakSession`] doc
    strong_counter: AtomicUsize,
    /// The node the session runs on, which a runtime of the application can share with other
    /// sessions ([`Runtime`](crate::api::runtime::Runtime)).
    engine: Arc<Engine>,
    /// Whether this session closes the node when it closes: the session `open` makes does, and
    /// one that `init` makes on a runtime does not (the runtime does, by its own close).
    owns_engine: bool,
    /// Set by the close of a session that does not own its node, which the node cannot say.
    closed: AtomicBool,
    id: EntityId,
    zid: ZenohId,
    /// The group every entity of the session counts its callback in, until the callback is dropped:
    /// a close that is to wait for the callbacks waits for it ([`Closee::close_inner`]). The groups
    /// of the entities are its children ([`WeakSession::callback_group`]).
    callbacks_drop_sync_group: SyncGroup,
    /// How long a query waits for its replies when it does not say, from the configuration.
    queries_default_timeout: Duration,
    /// The policies the node was opened under, with the layer each value came from
    /// ([`Session::resolved_policies`]).
    #[cfg(feature = "open-policies")]
    policies: wz_session_core::policy_document::Resolved,
    /// The configuration the session was opened with, as the application reads it
    /// ([`Session::config`]), and as the runtime admin space reads and writes it, which every
    /// build on the engine hosts ([`WeakSession::config_notifier`]).
    #[cfg(any(feature = "unstable", wz_engine))]
    config: crate::api::config::Notifier<zenoh_config::ExpandedConfig>,
    /// What a node records on a message it intercepts: its role, the callback of the user if the
    /// session was opened with one, and the clock of a node that holds none.
    #[cfg(feature = "unstable")]
    timestamps: Arc<TimestampSource>,
    /// The plugins started on the node ([`Session::start_plugin`]).
    #[cfg(feature = "plugins")]
    plugins: crate::api::plugins::StartedPlugins,
    /// Where the node places a storage added without a volume
    /// ([`Session::place_unnamed_storages`]).
    #[cfg(feature = "storage-placement")]
    unnamed_storages: crate::api::plugins::UnnamedStorages,
    /// The node's clock as the session lends it ([`Session::hlc`]), `None` for a node that holds
    /// none.
    #[cfg(feature = "internal")]
    hlc: Option<NodeHlc>,
    /// The provider of shared memory the configuration asks the session to have, made when it is
    /// first asked for ([`Session::get_shm_provider`]); `None` when it asks for none.
    #[cfg(all(feature = "unstable", feature = "shared-memory"))]
    shm_provider: Option<Arc<crate::api::shm::LazyShmProvider>>,
    /// What copies a large put, query value or reply into the provider for a peer that could read
    /// it, when the configuration asks for the optimisation (`transport_optimization`).
    #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
    shm_promoter: Option<Arc<crate::api::shm::transport::Promoter>>,
    /// The clients of shared memory segments the application opened the session with
    /// ([`OpenBuilder::with_shm_clients`](crate::session::OpenBuilder::with_shm_clients)). The
    /// engine's reader of received descriptors was made over them as the session opened
    /// (`api::shm::transport::resolver_factory`); the session keeps them for as long as it lives.
    #[cfg(feature = "shared-memory")]
    #[allow(dead_code)]
    shm_clients: Option<Arc<zenoh_shm::api::client_storage::ShmClientStorage>>,
    /// The subscriptions declared on the session and not undeclared, which a close lets go of.
    subscriptions: std::sync::Mutex<Vec<Id>>,
    /// The publishers declared on the session and not undeclared, which a close lets go of.
    publishers: std::sync::Mutex<Vec<Id>>,
    /// The queryables declared on the session and not undeclared, by the one id the engine
    /// declared each under, which a close lets go of.
    queryables: std::sync::Mutex<Vec<Id>>,
    /// The queriers declared on the session and not undeclared, which a close lets go of, each
    /// with the queries it has asked that may still be under way.
    queriers: std::sync::Mutex<Vec<QuerierEntry>>,
    /// The matching listeners declared on the session and not undeclared, which a close lets go
    /// of.
    matching_listeners: std::sync::Mutex<Vec<Id>>,
    /// The liveliness tokens declared on the session and not undeclared, which a close retracts.
    tokens: std::sync::Mutex<Vec<Id>>,
    /// The watches of the engine's faces that the transport events listeners declared on the
    /// session hold, not yet undeclared, which a close lets go of.
    #[cfg(feature = "unstable")]
    transport_listeners: std::sync::Mutex<Vec<Id>>,
    /// The same for the link events listeners.
    #[cfg(feature = "unstable")]
    link_listeners: std::sync::Mutex<Vec<Id>>,
}

impl SessionInner {
    /// Whether the session is closed: its own close ran, or the node it runs on was closed (by the
    /// close of the session that owns it, or by the runtime).
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.engine.is_closed()
    }

    /// Whether a wait for the session here is a wait for the calling thread: inside a call the
    /// session makes into the program's transport.
    fn waits_on_itself(&self) -> bool {
        #[cfg(feature = "app-transport")]
        {
            self.engine.is_in_program_call()
        }
        #[cfg(not(feature = "app-transport"))]
        {
            false
        }
    }

    fn tokens(&self) -> std::sync::MutexGuard<'_, Vec<Id>> {
        self.tokens
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Retract every liveliness token that is left: those of a session that has closed.
    fn release_tokens(&self) {
        let left = std::mem::take(&mut *self.tokens());
        for id in left {
            self.engine.undeclare_liveliness_token(id);
        }
    }

    /// Declare a liveliness token on `key_expr` on the engine and record it, so that a close
    /// retracts it.
    fn declare_liveliness_inner(self: &Arc<Self>, key_expr: &KeyExpr, links: Links) -> ZResult<Id> {
        tracing::trace!("declare_liveliness({:?})", key_expr);
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        admit_links(links, self.engine.session_policy())?;
        let anchor: SessionAnchor = self.clone();
        let wire = key_expr.to_wire(&anchor);
        let suffix = (!wire.suffix.is_empty()).then(|| wire.suffix.to_string());
        let id =
            self.engine
                .declare_liveliness_token(key_expr.as_str(), wire.scope, suffix, links)?;
        self.tokens().push(id);
        // A close that ran between the check and the record has not seen this token.
        if self.is_closed() {
            self.release_tokens();
            return Err(SessionClosedError.into());
        }
        Ok(id)
    }

    /// Retract the liveliness token `id`. A closed session has none, and retracting on it is no
    /// error; the retraction of one the session does not hold is none either, as upstream's.
    fn undeclare_liveliness_inner(&self, id: Id) -> ZResult<()> {
        if self.is_closed() {
            return Ok(());
        }
        let known = {
            let mut tokens = self.tokens();
            let before = tokens.len();
            tokens.retain(|held| *held != id);
            before != tokens.len()
        };
        if known {
            self.engine.undeclare_liveliness_token(id);
        }
        Ok(())
    }

    /// Declare a liveliness subscription on the engine and record it with the subscriptions, so
    /// that a close lets go of it and it is undeclared as a subscriber is.
    fn declare_liveliness_subscriber_inner(
        self: &Arc<Self>,
        key_expr: &KeyExpr,
        links: Links,
        history: bool,
        callback: Callback<Sample>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        tracing::trace!("declare_liveliness_subscriber({:?})", key_expr);
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        admit_links(links, self.engine.session_policy())?;
        let anchor: SessionAnchor = self.clone();
        let wire = key_expr.to_wire(&anchor);
        let suffix = (!wire.suffix.is_empty()).then(|| wire.suffix.to_string());
        let id = self
            .engine
            .declare_liveliness_subscriber(LivelinessSubscription {
                key: key_expr.as_str(),
                scope: wire.scope,
                suffix,
                history,
                links,
                callback,
                notifier,
            })?;
        self.subscriptions().push(id);
        // A close that ran between the check and the record has not seen this subscription.
        if self.is_closed() {
            self.release_subscriptions();
            return Err(SessionClosedError.into());
        }
        Ok(id)
    }

    /// Ask which liveliness tokens are alive on `key_expr`, with each one handed to `callback` as
    /// a reply.
    fn liveliness_query(
        self: &Arc<Self>,
        key_expr: &KeyExpr,
        timeout: Duration,
        links: Links,
        callback: Callback<Reply>,
        #[cfg(feature = "unstable")] cancellation_token: Option<CancellationToken>,
    ) -> ZResult<()> {
        tracing::trace!("liveliness.get({}, {:?})", key_expr, timeout);
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        admit_links(links, self.engine.session_policy())?;
        let anchor: SessionAnchor = self.clone();
        let wire = key_expr.to_wire(&anchor);
        let suffix = (!wire.suffix.is_empty()).then(|| wire.suffix.to_string());
        self.engine.liveliness_query(LivelinessRequest {
            key: key_expr.as_str(),
            scope: wire.scope,
            suffix,
            timeout,
            links,
            callback,
            #[cfg(feature = "unstable")]
            cancellation_token,
            notifier: self.callbacks_drop_sync_group.notifier(),
        })
    }

    fn matching_listeners(&self) -> std::sync::MutexGuard<'_, Vec<Id>> {
        self.matching_listeners
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Undeclare every matching listener that is left: those of a session that has closed.
    fn release_matching_listeners(&self) {
        let left = std::mem::take(&mut *self.matching_listeners());
        for id in left {
            self.engine.undeclare_matching_listener(id);
        }
    }

    /// Declare a matching listener on the engine and record it, so that a close lets go of it. A
    /// status that already matches is given to the callback before this returns, as upstream's
    /// declaration does.
    fn declare_matches_listener_inner(
        &self,
        key_expr: &KeyExpr,
        destination: Locality,
        kind: MatchingStatusType,
        callback: Callback<MatchingStatus>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        tracing::trace!("declare_matches_listener({kind:?}: {key_expr:?})");
        let id = self.engine.declare_matching_listener(
            kind,
            key_expr.as_str(),
            destination,
            callback,
            notifier,
        )?;
        self.matching_listeners().push(id);
        // A close that ran between the check and the record has not seen this listener.
        if self.is_closed() {
            self.release_matching_listeners();
            return Err(SessionClosedError.into());
        }
        Ok(id)
    }

    /// Undeclare the matching listener `id`: a closed session has none, and undeclaring on it is
    /// no error; an id the session does not hold is one.
    fn undeclare_matches_listener_inner(&self, id: Id) -> ZResult<()> {
        if self.is_closed() {
            return Ok(());
        }
        let known = {
            let mut listeners = self.matching_listeners();
            let before = listeners.len();
            listeners.retain(|held| *held != id);
            before != listeners.len()
        };
        if !known {
            return Err(zerror!("Unable to find MatchingListener").into());
        }
        self.engine.undeclare_matching_listener(id);
        Ok(())
    }

    /// Declare a declaration watch on the engine, which lets go of it at its undeclaration or at
    /// the close of the session, so the session keeps no record of it. The engine's word for it.
    #[cfg(feature = "declaration-watch")]
    fn declare_decl_watch_inner(
        &self,
        kind: DeclarationKind,
        key_expr: Option<&KeyExpr>,
        callback: Callback<DeclarationEvent>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<u64> {
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        tracing::trace!("declare_declaration_watch({kind:?}: {key_expr:?})");
        self.engine.declare_decl_watch(
            kind,
            key_expr.map(|key_expr| key_expr.as_str()),
            callback,
            notifier,
        )
    }

    /// Undeclare the declaration watch the engine named `row`. A close has let go of every watch,
    /// so undeclaring on a closed session is no error.
    #[cfg(feature = "declaration-watch")]
    fn undeclare_decl_watch_inner(&self, row: u64) -> ZResult<()> {
        if self.is_closed() {
            return Ok(());
        }
        self.engine.undeclare_decl_watch(row);
        Ok(())
    }

    #[cfg(feature = "unstable")]
    fn transport_listeners(&self) -> std::sync::MutexGuard<'_, Vec<Id>> {
        self.transport_listeners
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[cfg(feature = "unstable")]
    fn link_listeners(&self) -> std::sync::MutexGuard<'_, Vec<Id>> {
        self.link_listeners
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Let go of every transport and link events listener that is left: those of a session that
    /// closes. It is run before the engine closes, which tells the faces it drops to the
    /// listeners it still has.
    #[cfg(feature = "unstable")]
    fn release_connectivity_listeners(&self) {
        let transports = std::mem::take(&mut *self.transport_listeners());
        let links = std::mem::take(&mut *self.link_listeners());
        for id in transports.into_iter().chain(links) {
            self.engine.unwatch_faces(u64::from(id));
        }
    }

    /// Watch the faces of the engine for a listener, and record the watch so that a close lets go
    /// of it. `sink` is told of the faces from now on, and with `history` first of those that stand;
    /// the id is of the watch.
    #[cfg(feature = "unstable")]
    fn watch_faces_for(
        &self,
        listeners: &std::sync::Mutex<Vec<Id>>,
        sink: FaceSink,
        history: bool,
    ) -> ZResult<Id> {
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        let watch = self.engine.watch_faces(sink, history)?;
        let Ok(id) = Id::try_from(watch) else {
            self.engine.unwatch_faces(watch);
            return Err(zerror!(
                "the engine numbered a face watch {watch}, which is more than an id holds"
            )
            .into());
        };
        listeners
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(id);
        // A close that ran between the check and the record has not seen this listener.
        if self.is_closed() {
            self.release_connectivity_listeners();
            return Err(SessionClosedError.into());
        }
        Ok(id)
    }

    /// Declare a transport events listener, whose callback is told each time a transport opens or
    /// closes, and first of the transports that are open when `history` asks for them, as
    /// upstream's declaration does.
    #[cfg(feature = "unstable")]
    fn declare_transport_events_listener_inner(
        &self,
        callback: Callback<TransportEvent>,
        history: bool,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        let delivery = Arc::new(Delivery {
            callback,
            _notifier: notifier,
        });
        let id = self.watch_faces_for(
            &self.transport_listeners,
            Arc::new(move |kind, of_face, face| {
                if of_face {
                    delivery.callback.call(TransportEvent {
                        kind,
                        transport: face.transport.clone(),
                    })
                }
            }),
            history,
        )?;
        tracing::trace!("declare_transport_events_listener_inner() => {id}");
        Ok(id)
    }

    /// Declare a link events listener, whose callback is told each time a link is added or
    /// removed, those of `transport` only when it is given, and first of the links that exist when
    /// `history` asks for them.
    #[cfg(feature = "unstable")]
    fn declare_link_events_listener_inner(
        &self,
        callback: Callback<LinkEvent>,
        history: bool,
        transport: Option<Transport>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        let delivery = Arc::new(Delivery {
            callback,
            _notifier: notifier,
        });
        let id = self.watch_faces_for(
            &self.link_listeners,
            Arc::new(move |kind, _, face| {
                if transport.as_ref().is_some_and(|t| !face.is_the_face_of(t)) {
                    return;
                }
                for link in &face.links {
                    delivery.callback.call(LinkEvent {
                        kind,
                        link: link.clone(),
                    });
                }
            }),
            history,
        )?;
        tracing::trace!("declare_link_events_listener_inner() => {id}");
        Ok(id)
    }

    /// Stop the watch `id` of `listeners`: a closed session has none, and undeclaring on it is no
    /// error; an id the session does not hold is one, named `what`.
    #[cfg(feature = "unstable")]
    fn undeclare_face_watch(
        &self,
        listeners: &std::sync::Mutex<Vec<Id>>,
        id: Id,
        what: &str,
    ) -> ZResult<()> {
        if self.is_closed() {
            return Ok(());
        }
        let known = {
            let mut listeners = listeners
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let before = listeners.len();
            listeners.retain(|held| *held != id);
            before != listeners.len()
        };
        if !known {
            return Err(zerror!("Unable to find {what}").into());
        }
        self.engine.unwatch_faces(u64::from(id));
        Ok(())
    }

    /// The links of the established transports, those of `transport` only when it is given. A
    /// closed session has none: its engine has let go of every face.
    #[cfg(feature = "unstable")]
    fn links(&self, transport: Option<&Transport>) -> Box<dyn Iterator<Item = Link> + Send + Sync> {
        let transport = transport.cloned();
        Box::new(
            self.engine
                .faces()
                .into_iter()
                .filter(move |face| transport.as_ref().is_none_or(|t| face.is_the_face_of(t)))
                .flat_map(|face| face.links),
        )
    }

    fn subscriptions(&self) -> std::sync::MutexGuard<'_, Vec<Id>> {
        self.subscriptions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn publishers(&self) -> std::sync::MutexGuard<'_, Vec<Id>> {
        self.publishers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn queryables(&self) -> std::sync::MutexGuard<'_, Vec<Id>> {
        self.queryables
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Undeclare every queryable that is left: those of a session that has closed.
    fn release_queryables(&self) {
        let left = std::mem::take(&mut *self.queryables());
        for id in left {
            self.engine.undeclare_queryable(id);
        }
    }

    fn queriers(&self) -> std::sync::MutexGuard<'_, Vec<QuerierEntry>> {
        self.queriers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// What owns the gets the session asks itself ([`GetsOwner`]): its state's place.
    fn gets_owner(&self) -> GetsOwner {
        GetsOwner::of_place(self)
    }

    /// Stop every query the session itself asked that is under way, as upstream's close drops the
    /// state of every query it holds, so that the channel of a `get` that has not been answered
    /// ends with its session and does not wait for its timeout: the callback of each is let go of
    /// and its channel ends. The queries of its queriers end with the queriers.
    fn release_queries(&self) {
        self.engine.cancel_gets_of(self.gets_owner());
    }

    /// Undeclare every querier that is left: those of a session that has closed.
    fn release_queriers(&self) {
        let left = std::mem::take(&mut *self.queriers());
        for entry in left {
            self.end_querier(entry);
        }
    }

    /// Let go of a querier: its interest goes, and so do the queries it has under way, whose
    /// callbacks are dropped and whose channels end, as upstream's undeclaration removes them.
    fn end_querier(&self, entry: QuerierEntry) {
        self.engine.undeclare_querier(entry.id);
        entry.owner.ended.store(true, Ordering::Release);
        self.engine.cancel_gets_of(entry.owner.owner());
    }

    /// Declare a querier for `key_expr` on the engine and record it, so that a close lets go of it.
    fn declare_querier_inner(
        self: &Arc<Self>,
        key_expr: &KeyExpr,
        destination: Locality,
        links: Links,
        peer: TargetPeer,
    ) -> ZResult<Id> {
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        admit_links(links, self.engine.session_policy())?;
        admit_target(peer, self.engine.session_policy())?;
        tracing::trace!("declare_querier({:?})", key_expr);
        let anchor: SessionAnchor = self.clone();
        let wire = key_expr.to_wire(&anchor);
        let suffix = (!wire.suffix.is_empty()).then(|| wire.suffix.to_string());
        let id = self.engine.declare_querier(QuerierDeclaration {
            key: key_expr.as_str(),
            scope: wire.scope,
            suffix,
            destination,
            links,
        })?;
        self.queriers().push(QuerierEntry {
            id,
            owner: Arc::new(OwnerPlace {
                ended: AtomicBool::new(false),
            }),
        });
        // A close that ran between the check and the record has not seen this querier.
        if self.is_closed() {
            self.release_queriers();
            return Err(SessionClosedError.into());
        }
        Ok(id)
    }

    /// Undeclare the querier `id`: a closed session has none, and undeclaring on it is no error;
    /// an id the session does not hold is one.
    fn undeclare_querier_inner(&self, id: Id) -> ZResult<()> {
        if self.is_closed() {
            return Ok(());
        }
        let entry = {
            let mut queriers = self.queriers();
            let position = queriers.iter().position(|entry| entry.id == id);
            position.map(|at| queriers.remove(at))
        };
        match entry {
            Some(entry) => {
                self.end_querier(entry);
                Ok(())
            }
            None => Err(zerror!("Unable to find querier").into()),
        }
    }

    /// Declare a queryable on the engine and record it, so that a close lets go of it. The entity
    /// id it answers as is taken first, since the replies of the first query name it.
    fn declare_queryable_inner(
        self: &Arc<Self>,
        key_expr: &KeyExpr,
        complete: bool,
        origin: Locality,
        links: Links,
        callback: Callback<Query>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        admit_links(links, self.engine.session_policy())?;
        tracing::trace!("declare_queryable({:?})", key_expr);
        let anchor: SessionAnchor = self.clone();
        let wire = key_expr.to_wire(&anchor);
        let suffix = (!wire.suffix.is_empty()).then(|| wire.suffix.to_string());
        // The engine numbers the queryable, and that one id is what the wire declares, what the
        // API names it by and what its replies say they come from, as upstream's session takes
        // one `runtime.next_id()` for all three (`zenoh/src/api/session.rs` @
        // `let qable_state = Arc::new(QueryableState {`).
        let id = self.engine.declare_queryable(QueryableDeclaration {
            key: key_expr.as_str(),
            scope: wire.scope,
            suffix,
            complete,
            origin,
            links,
            callback,
            notifier,
            zid: self.zid,
            #[cfg(feature = "unstable")]
            timestamps: Arc::clone(&self.timestamps),
            #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
            shm_promoter: self.shm_promoter.clone(),
        })?;
        self.queryables().push(id);
        // A close that ran between the check and the record has not seen this queryable.
        if self.is_closed() {
            self.release_queryables();
            return Err(SessionClosedError.into());
        }
        Ok(id)
    }

    /// Undeclare every subscription that is left: those of a session that has closed.
    fn release_subscriptions(&self) {
        let left = std::mem::take(&mut *self.subscriptions());
        for id in left {
            self.engine.undeclare_subscriber(id);
        }
    }

    /// Undeclare every publisher that is left: those of a session that has closed.
    fn release_publishers(&self) {
        let left = std::mem::take(&mut *self.publishers());
        for id in left {
            self.engine.undeclare_publisher(id);
        }
    }

    /// Declare a publisher for `key_expr` on the engine and record it, so that a close lets go of it.
    fn declare_publisher_inner(
        self: &Arc<Self>,
        key_expr: &KeyExpr,
        destination: Locality,
        terms: LinkTerms,
    ) -> ZResult<Id> {
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        let LinkTerms { links, .. } = terms.admitted(self.engine.session_policy())?;
        tracing::trace!("declare_publisher({:?})", key_expr);
        let anchor: SessionAnchor = self.clone();
        let wire = key_expr.to_wire(&anchor);
        let suffix = (!wire.suffix.is_empty()).then(|| wire.suffix.to_string());
        let id = self.engine.declare_publisher(PublisherDeclaration {
            key: key_expr.as_str(),
            scope: wire.scope,
            suffix,
            destination,
            links,
        })?;
        self.publishers().push(id);
        // A close that ran between the check and the record has not seen this publisher.
        if self.is_closed() {
            self.release_publishers();
            return Err(SessionClosedError.into());
        }
        Ok(id)
    }

    /// Hand a publication to the engine. The session behind `self` is the anchor the key is named
    /// by.
    #[allow(clippy::too_many_arguments)] // the arguments of upstream's function, kept as they are
    fn resolve_put(
        self: &Arc<Self>,
        key_expr: &KeyExpr,
        payload: ZBytes,
        kind: SampleKind,
        encoding: Encoding,
        congestion_control: CongestionControl,
        priority: Priority,
        is_express: bool,
        destination: Locality,
        terms: LinkTerms,
        #[cfg(feature = "link-history-gate")] publisher: Option<Id>,
        #[cfg(feature = "unstable")] reliability: Reliability,
        timestamp: Option<uhlc::Timestamp>,
        #[cfg(feature = "unstable")] source_info: Option<SourceInfo>,
        attachment: Option<ZBytes>,
        #[cfg(feature = "unstable")] timestamp_instrumentation: Option<TimestampInstrumentation>,
    ) -> ZResult<()> {
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        let LinkTerms {
            links,
            retry,
            atomic,
        } = terms.admitted(self.engine.session_policy())?;
        // A publication that asks for its instrumentation starts the stack the nodes it crosses
        // record on, with what this node records at the send, and the one that leaves the node
        // has what it records on routing the message out as well.
        #[cfg(feature = "unstable")]
        let ts_stack = timestamp_instrumentation.map(|instrumentation| {
            self.timestamps
                .start(instrumentation, interception_point::SEND)
        });
        #[cfg(feature = "unstable")]
        let wire_ts_stack = ts_stack.clone().map(|mut stack| {
            self.timestamps
                .record(&mut stack, interception_point::ROUTE);
            stack
        });
        let anchor: SessionAnchor = self.clone();
        let wire = key_expr.to_wire(&anchor);
        let suffix = (!wire.suffix.is_empty()).then(|| wire.suffix.to_string());
        self.engine.publish(Publication {
            key: key_expr.as_str(),
            scope: wire.scope,
            suffix,
            payload,
            kind,
            encoding,
            congestion_control,
            priority,
            is_express,
            destination,
            links,
            retry,
            atomic,
            #[cfg(feature = "link-history-gate")]
            publisher,
            #[cfg(feature = "unstable")]
            reliability,
            timestamp,
            #[cfg(feature = "unstable")]
            source_info,
            attachment,
            #[cfg(feature = "unstable")]
            ts_stack,
            #[cfg(feature = "unstable")]
            wire_ts_stack,
            #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
            shm_promoter: self.shm_promoter.as_deref(),
        })
    }

    /// Hand a query to the engine. The session behind `self` is the anchor the key is named by.
    #[allow(clippy::too_many_arguments)] // the arguments of upstream's function, kept as they are
    fn query(
        self: &Arc<Self>,
        key_expr: &KeyExpr<'_>,
        parameters: &Parameters<'_>,
        target: QueryTarget,
        consolidation: QueryConsolidation,
        qos: QoS,
        destination: Locality,
        links: Links,
        peer: TargetPeer,
        timeout: Duration,
        value: Option<(ZBytes, Encoding)>,
        attachment: Option<ZBytes>,
        #[cfg(feature = "unstable")] source_info: Option<SourceInfo>,
        callback: Callback<Reply>,
        #[cfg(feature = "unstable")] cancellation_token: Option<CancellationToken>,
        querier_id: Option<Id>,
        querier_notifier: Option<SyncGroupNotifier>,
        #[cfg(feature = "unstable")] timestamp_instrumentation: Option<TimestampInstrumentation>,
    ) -> ZResult<()> {
        tracing::trace!(
            "get({}, {:?}, {:?})",
            Selector::borrowed(key_expr, parameters),
            target,
            consolidation
        );
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        admit_links(links, self.engine.session_policy())?;
        admit_target(peer, self.engine.session_policy())?;
        // A query of a querier counts in the querier's group, which is the session's child. A
        // query of the session's own counts in the session's: a close that waits for callbacks
        // waits for the reply callback of a get as well.
        let querier_notifier =
            querier_notifier.or_else(|| self.callbacks_drop_sync_group.notifier());
        // A query that asks for its instrumentation starts the stack the nodes it crosses record
        // on, with what this node records at the send, and the one that leaves the node has what
        // it records on routing the message out as well (as for a publication, `resolve_put`).
        #[cfg(feature = "unstable")]
        let ts_stack = timestamp_instrumentation.map(|instrumentation| {
            self.timestamps
                .start(instrumentation, interception_point::SEND)
        });
        #[cfg(feature = "unstable")]
        let wire_ts_stack = ts_stack.clone().map(|mut stack| {
            self.timestamps
                .record(&mut stack, interception_point::ROUTE);
            stack
        });
        // `Auto` is resolved here, once, as upstream's session does: to `Latest`, or to `None` for
        // a query that asks for a time range, whose replies are not versions of one value.
        let consolidation = match consolidation.mode {
            #[cfg(feature = "unstable")]
            ConsolidationMode::Auto if parameters.time_range().is_some() => ConsolidationMode::None,
            ConsolidationMode::Auto => ConsolidationMode::Latest,
            mode => mode,
        };
        // The query is the querier's that asks it, or the session's own: the querier's
        // undeclaration or the session's close ends it, by its owner.
        let querier = match querier_id {
            Some(id) => {
                let queriers = self.queriers();
                let Some(entry) = queriers.iter().find(|entry| entry.id == id) else {
                    bail!("Unable to find querier");
                };
                Some(Arc::clone(&entry.owner))
            }
            None => None,
        };
        let owner = querier
            .as_deref()
            .map_or_else(|| self.gets_owner(), OwnerPlace::owner);
        let anchor: SessionAnchor = self.clone();
        let wire = key_expr.to_wire(&anchor);
        let suffix = (!wire.suffix.is_empty()).then(|| wire.suffix.to_string());
        let asked = self.engine.query(QueryRequest {
            key: key_expr.as_str(),
            scope: wire.scope,
            suffix,
            parameters: parameters.as_str(),
            target,
            consolidation,
            qos,
            destination,
            links,
            peer,
            timeout,
            value,
            attachment,
            #[cfg(feature = "unstable")]
            source_info,
            #[cfg(feature = "unstable")]
            ts_stack,
            #[cfg(feature = "unstable")]
            wire_ts_stack,
            #[cfg(feature = "unstable")]
            timestamps: Arc::clone(&self.timestamps),
            callback,
            #[cfg(feature = "unstable")]
            cancellation_token,
            owner,
            querier_notifier,
            #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
            shm_promoter: self.shm_promoter.as_deref(),
        });
        // A close or an undeclaration that ran while the query was being asked may have looked
        // for its gets before the engine held this one: it is ended here then.
        let ended = match &querier {
            Some(place) => place.ended.load(Ordering::Acquire),
            None => self.is_closed(),
        };
        if ended {
            self.engine.cancel_gets_of(owner);
        }
        asked
    }
}

impl fmt::Debug for SessionInner {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Session").field("id", &self.zid).finish()
    }
}

/// The [`Session`] is the main component of Zenoh. It holds the zenoh runtime object,
/// which maintains the state of the connection of the node to the Zenoh network.
///
/// The session allows declaring other zenoh entities like publishers, subscribers, queriers, queryables, etc.
/// and keeps them functioning. Closing the session will close all associated entities.
///
/// The session is cloneable so it's easy to share it between tasks and threads. Each clone of the
/// session is an `Arc` to the internal session object, so cloning is cheap and fast.
///
/// A Zenoh session is instantiated using [`zenoh::open`](crate::open)
/// with parameters specified in the [`Config`] object.
///
/// Objects created by the session ([`Publisher`](crate::pubsub::Publisher),
/// [`Subscriber`](crate::pubsub::Subscriber), [`Querier`](crate::query::Querier), etc.),
/// have lifetimes independent of the session, but they stop functioning if all clones of the session
/// object are dropped or the session is closed with the [`close`](crate::session::Session::close) method.
///
/// ### Background entities
///
/// Sometimes it is inconvenient to keep a reference to an object (for example,
/// a [`Queryable`](crate::query::Queryable)) solely to keep it alive. There is a way to
/// avoid keeping this reference and keep the object alive until the session is closed.
/// To do this, call the [`background`](crate::query::QueryableBuilder::background) method on the
/// corresponding builder. This causes the builder to return `()` instead of the object instance and
/// keeps the instance alive while the session is alive.
///
/// ### Difference between session and runtime
/// The session object holds all declared zenoh entities (publishers, subscribers, etc.) and
/// a shared reference to the runtime object which maintains the state of the zenoh node.
/// Closing the session will close all associated entities and drop the reference to the runtime.
///
/// Typically each session has its own runtime, but in some cases
/// the session may share the runtime with other sessions. This is the case for the plugins
/// where each plugin has its own session but all plugins share the same `zenohd` runtime
/// for efficiency.
/// In this case, all these sessions will have the same network identity
/// [`Session::zid`](crate::session::Session::zid).
///
/// # Examples
/// ```
/// # #[tokio::main]
/// # async fn main() {
/// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
/// session.put("key/expression", "value").await.unwrap();
/// # }
/// ```
#[derive(Debug)]
#[repr(transparent)]
pub struct Session(Arc<SessionInner>);

impl Session {
    /// A reference to the session that does not keep it open: what the entities of a session hold,
    /// and what a close is run through.
    #[cfg(not(feature = "internal"))]
    pub(crate) fn downgrade(&self) -> WeakSession {
        WeakSession {
            inner: std::mem::ManuallyDrop::new(Session(self.0.clone())),
        }
    }

    /// A reference to the session that does not keep it open: what the entities of a session hold,
    /// and what a close is run through. Public with `internal`, as upstream's is, for the crates
    /// that hold a session's entities beside it (`zenoh-ext`).
    #[zenoh_macros::internal]
    pub fn downgrade(&self) -> WeakSession {
        WeakSession {
            inner: std::mem::ManuallyDrop::new(Session(self.0.clone())),
        }
    }

    /// Admit the peer whose RSA public key is `public_key_pem` (PKCS#1 PEM) on the links the
    /// session takes, from the next handshake on: the set of peer keys its public-key
    /// authentication (`transport/auth/pubkey`) admits, which its configuration cannot name, as
    /// upstream reads no `known_keys_file`. Upstream adds to that set only through its transport's
    /// test door (`AuthPubKey::add_pubkey` under its `test` feature); this is the same door, and
    /// a build without `internal` has none. An error for a session whose configuration names no
    /// identity, which runs no public-key authentication, and for text that is no such key.
    #[zenoh_macros::internal]
    #[cfg(feature = "engine-coop")]
    pub fn add_pubkey(&self, public_key_pem: &str) -> ZResult<()> {
        self.0.engine.add_pubkey(public_key_pem)
    }

    /// The axes the handshake of each peer the session holds a link to settled with it, beside
    /// the peer's zid: the size parameters, the ring its frames are numbered on, the patch level
    /// and whether QoS was negotiated, each copied off the link once its handshake completed. A
    /// member of a group the session joined came up by no handshake and is not listed, nor is a
    /// peer once its link is lost. What a test measures a negotiation against a foreign peer by,
    /// as upstream's tests read a transport's configuration through its manager; a build without
    /// `internal` has no such door.
    #[zenoh_macros::internal]
    #[cfg(feature = "engine-coop")]
    pub fn negotiated_axes(
        &self,
    ) -> ZResult<Vec<(ZenohId, wz_session_core::handshake_axes::NegotiatedAxes)>> {
        self.0.engine.negotiated_axes()
    }

    /// A group for the callback of one entity of the session ([`WeakSession::callback_group`]).
    pub(crate) fn callback_group(&self) -> SyncGroup {
        SyncGroup::child_of(&self.0.callbacks_drop_sync_group)
    }

    /// The handle by which a key expression is declared on this session.
    pub(crate) fn anchor(&self) -> SessionAnchor {
        self.0.clone()
    }

    /// Open a session on the selected engine, from `config`, read once its open returns by
    /// what `turned_by` names.
    pub(crate) fn open(
        config: Config,
        #[cfg(feature = "unstable")] timestamp_callback: Option<GetTimestampCallback>,
        #[cfg(feature = "shared-memory")] shm_clients: Option<
            Arc<zenoh_shm::api::client_storage::ShmClientStorage>,
        >,
        #[cfg(feature = "program-driver")] turned_by: TurnedBy,
    ) -> ZResult<Session> {
        let core = RuntimeCore::open(
            &config,
            #[cfg(feature = "unstable")]
            timestamp_callback,
            #[cfg(feature = "shared-memory")]
            shm_clients,
            #[cfg(feature = "program-driver")]
            turned_by,
        )?;
        let session = Session::on(core, true)?;
        // The session owns the node it made, so it stands for the node: the node's own space first,
        // as upstream's runtime starts it before the session's own is declared.
        session.start_node()?;
        session.start_own_admin();
        Ok(session)
    }

    /// Open a session for a driver of the program's, from `config`: the session and the driver's
    /// end of it. The open makes the session as [`Self::open`] does and hands it over last, armed
    /// for the driver where that open would start the library's tasks.
    #[cfg(feature = "program-driver")]
    pub(crate) fn open_for_driver(
        config: Config,
        #[cfg(feature = "unstable")] timestamp_callback: Option<GetTimestampCallback>,
        #[cfg(feature = "shared-memory")] shm_clients: Option<
            Arc<zenoh_shm::api::client_storage::ShmClientStorage>,
        >,
    ) -> ZResult<(Session, SessionDriver)> {
        let session = Session::open(
            config,
            #[cfg(feature = "unstable")]
            timestamp_callback,
            #[cfg(feature = "shared-memory")]
            shm_clients,
            TurnedBy::Driver,
        )?;
        let driver = session.0.engine.hand_to_driver()?;
        Ok((session, driver))
    }

    /// Start what a node runs for itself once it is open, on `self`, a session that stands for the
    /// node for as long as the node lives: the runtime's admin space, when the configuration
    /// enables it, and with it the check a started plugin makes of a change of its configuration
    /// (`zenoh/src/net/runtime/mod.rs` @ `let start_admin_space = *config.adminspace.enabled();`).
    /// Both ways a node is opened come here once: [`Session::open`], whose session owns the node,
    /// and `Runtime::start`, which keeps a session of its own for it, as upstream's runtime
    /// declares its admin space on a face of its own. Then the plugins of a library the
    /// configuration names, as upstream's runtime loads and starts them
    /// (`zenoh/src/net/runtime/mod.rs` @ `start_plugins(&runtime);`): a required one that fails
    /// refuses the open.
    pub(crate) fn start_node(&self) -> ZResult<()> {
        #[cfg(wz_engine)]
        crate::api::runtime_admin::start(&self.downgrade());
        #[cfg(feature = "plugin-dynamic-loading")]
        self.0.plugins.load_from(&self.0.config)?;
        Ok(())
    }

    /// Start the session's own part of the admin space, which every session the application is
    /// handed declares, whether `open` made its node or it was made on a runtime
    /// (`zenoh/src/api/session.rs` @ `admin::init(session.downgrade());`).
    pub(crate) fn start_own_admin(&self) {
        #[cfg(feature = "unstable")]
        crate::api::admin::init(self.downgrade());
    }

    /// A session on the node `core` holds. One that `owns_engine` closes the node when it closes.
    /// Its entities, its callbacks and its closing are its own: what several sessions of a node
    /// share is the node, the identity, the configuration and the clocks.
    ///
    /// A node that has handed out every entity id refuses the session, as it refuses any other
    /// entity, rather than give it an id another entity of the node holds.
    pub(crate) fn on(core: RuntimeCore, owns_engine: bool) -> ZResult<Session> {
        let id = session_entity_id(core.engine.next_entity_id())?;
        #[cfg(feature = "internal")]
        let hlc = core.engine.node_hlc();
        Ok(Session(Arc::new(SessionInner {
            strong_counter: AtomicUsize::new(1),
            engine: core.engine,
            owns_engine,
            closed: AtomicBool::new(false),
            id,
            zid: core.zid,
            callbacks_drop_sync_group: SyncGroup::default(),
            queries_default_timeout: core.queries_default_timeout,
            #[cfg(feature = "open-policies")]
            policies: core.policies,
            #[cfg(any(feature = "unstable", wz_engine))]
            config: core.config,
            #[cfg(feature = "unstable")]
            timestamps: core.timestamps,
            #[cfg(feature = "plugins")]
            plugins: core.plugins,
            #[cfg(feature = "storage-placement")]
            unnamed_storages: core.unnamed_storages,
            #[cfg(feature = "internal")]
            hlc,
            #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
            shm_promoter: core.shm_promoter,
            #[cfg(all(feature = "unstable", feature = "shared-memory"))]
            shm_provider: core.shm_provider,
            #[cfg(feature = "shared-memory")]
            shm_clients: core.shm_clients,
            subscriptions: std::sync::Mutex::new(vec![]),
            publishers: std::sync::Mutex::new(vec![]),
            queryables: std::sync::Mutex::new(vec![]),
            queriers: std::sync::Mutex::new(vec![]),
            matching_listeners: std::sync::Mutex::new(vec![]),
            tokens: std::sync::Mutex::new(vec![]),
            #[cfg(feature = "unstable")]
            transport_listeners: std::sync::Mutex::new(vec![]),
            #[cfg(feature = "unstable")]
            link_listeners: std::sync::Mutex::new(vec![]),
        })))
    }
}

/// The entity id a session on a node takes: the node's next one, or a refusal once the node has
/// handed out every one.
fn session_entity_id(next: Option<Id>) -> ZResult<Id> {
    next.ok_or_else(|| zerror!("the engine has no entity id left for a session").into())
}

/// What a node and the sessions on it share: the engine, the identity, the configuration, the
/// clocks and the shared memory. Made once by [`RuntimeCore::open`]; a session takes a clone
/// ([`Session::on`]), so that two sessions of a node hold the same node and nothing else.
#[derive(Clone)]
pub(crate) struct RuntimeCore {
    engine: Arc<Engine>,
    zid: ZenohId,
    queries_default_timeout: Duration,
    /// The policies the node was opened under, with the layer each value came from.
    #[cfg(feature = "open-policies")]
    policies: wz_session_core::policy_document::Resolved,
    #[cfg(any(feature = "unstable", wz_engine))]
    config: crate::api::config::Notifier<zenoh_config::ExpandedConfig>,
    #[cfg(feature = "unstable")]
    timestamps: Arc<TimestampSource>,
    #[cfg(feature = "plugins")]
    plugins: crate::api::plugins::StartedPlugins,
    #[cfg(feature = "storage-placement")]
    unnamed_storages: crate::api::plugins::UnnamedStorages,
    #[cfg(all(feature = "unstable", feature = "shared-memory"))]
    shm_provider: Option<Arc<crate::api::shm::LazyShmProvider>>,
    #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
    shm_promoter: Option<Arc<crate::api::shm::transport::Promoter>>,
    #[cfg(feature = "shared-memory")]
    shm_clients: Option<Arc<zenoh_shm::api::client_storage::ShmClientStorage>>,
}

#[cfg(feature = "internal")]
impl RuntimeCore {
    /// The locators the node listens on, as upstream's runtime lists them
    /// (`get_locators_noloopback`). A locator the Rust API cannot hold is left out and said.
    pub(crate) fn locators(&self) -> Vec<Locator> {
        self.engine
            .listen_locators()
            .iter()
            .filter_map(|text| match Locator::try_from(text.as_str()) {
                Ok(locator) => Some(locator),
                Err(error) => {
                    tracing::warn!("the engine listens on {text:?}, which is no locator: {error}");
                    None
                }
            })
            .collect()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.engine.is_closed()
    }

    /// Close the node: its faces end, and every session on it is closed with it.
    pub(crate) fn close(&self) {
        self.engine.close();
        #[cfg(feature = "plugins")]
        self.plugins.stop_all();
    }
}

impl RuntimeCore {
    /// Open the node `config` describes on the selected engine.
    pub(crate) fn open(
        config: &Config,
        #[cfg(feature = "unstable")] timestamp_callback: Option<GetTimestampCallback>,
        #[cfg(feature = "shared-memory")] shm_clients: Option<
            Arc<zenoh_shm::api::client_storage::ShmClientStorage>,
        >,
        #[cfg(feature = "program-driver")] turned_by: TurnedBy,
    ) -> ZResult<RuntimeCore> {
        // The one place an open of this crate decides its policies; a refusal opens nothing.
        #[cfg(wz_engine)]
        let policies = config.resolve_policies()?;
        let (engine, zid) = Engine::open(
            config,
            #[cfg(wz_engine)]
            policies,
            #[cfg(feature = "shared-memory")]
            shm_clients.clone(),
            #[cfg(feature = "program-driver")]
            turned_by,
        )?;
        #[cfg(feature = "shared-memory")]
        let expanded = config.0.clone().expanded();
        #[cfg(feature = "shared-memory")]
        crate::api::shm::init_if_asked(&expanded);
        #[cfg(feature = "unstable")]
        let whatami = config.0.clone().expanded().mode();
        #[cfg(feature = "unstable")]
        let node_clock = engine.node_clock();
        #[cfg(feature = "unstable")]
        let engine_routes = engine.records_routing();
        let queries_default_timeout = Duration::from_millis(
            config
                .0
                .queries_default_timeout()
                .unwrap_or(zenoh_config::defaults::queries_default_timeout),
        );
        #[cfg(all(feature = "unstable", feature = "shared-memory"))]
        let shm_provider = crate::api::shm::provider_of(&expanded);
        #[cfg(feature = "unstable")]
        let timestamps = Arc::new(TimestampSource::new(
            zid,
            whatami,
            timestamp_callback,
            node_clock,
            engine_routes,
        ));
        // The clock of the node stamps what it intercepts, whichever session the message is of.
        #[cfg(feature = "unstable")]
        engine.install_interception_source(&timestamps);
        // The copy of a large message decides by what the engine's open compiled, the decision the
        // C ABI takes as well, and copies into this crate's provider.
        #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
        let shm_promoter = crate::api::shm::transport::Promoter::new(
            engine.shm_promotion(),
            shm_provider.as_ref(),
        )
        .map(Arc::new);
        Ok(RuntimeCore {
            engine: Arc::new(engine),
            zid,
            queries_default_timeout,
            #[cfg(feature = "open-policies")]
            policies,
            #[cfg(any(feature = "unstable", wz_engine))]
            config: crate::api::config::Notifier::new(config.0.clone().expanded()),
            #[cfg(feature = "unstable")]
            timestamps,
            #[cfg(feature = "plugins")]
            plugins: Default::default(),
            #[cfg(feature = "storage-placement")]
            unnamed_storages: Default::default(),
            #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
            shm_promoter,
            #[cfg(all(feature = "unstable", feature = "shared-memory"))]
            shm_provider,
            #[cfg(feature = "shared-memory")]
            shm_clients,
        })
    }
}

/// The door to the plugins a node runs. Upstream's plugins manager starts a plugin from the
/// configuration; here the application starts one, and the node puts every later change of the
/// plugin's configuration to it ([`RunningPluginTrait::config_checker`]), whether it comes by the
/// admin space's `config/**` or from the application.
///
/// [`RunningPluginTrait::config_checker`]: crate::internal::plugins::RunningPluginTrait::config_checker
#[cfg(feature = "plugins")]
impl Session {
    /// Run `plugin` as the plugin `name` of the session's node, in place of one started under that
    /// name before. A change under `plugins/<name>` is checked by it from then on, on a node
    /// whose configuration enables the admin space, as upstream's admin space checks one.
    pub fn start_plugin(&self, name: &str, plugin: crate::api::plugins::RunningPlugin) {
        self.0.plugins.start(name, plugin);
    }

    /// Stop the plugin `name` of the session's node: a change of its configuration is then
    /// accepted as written, as one of a plugin that is not started is. Whether one was started.
    pub fn stop_plugin(&self, name: &str) -> bool {
        self.0.plugins.stop(name)
    }
}

/// The door to where the node places the storages it hosts, wz's beyond upstream's surface.
#[cfg(feature = "storage-placement")]
impl Session {
    /// Place each storage that a later `storage-add` of the node's admin space adds without
    /// naming a volume as `placement` says, in place of the in-memory volume it is on by
    /// default. On a filesystem volume a storage is in the directory of its name, and a name that
    /// cannot be one is refused. The storage manager's document records the placed storage in
    /// upstream's form (`volume: { id, dir }`); a storage whose add names a volume keeps it.
    pub fn place_unnamed_storages(&self, placement: crate::api::plugins::UnnamedStorageVolume) {
        self.0.unnamed_storages.set(placement);
    }
}

/// The door to the policies of an open, wz's beyond upstream's surface.
#[cfg(feature = "open-policies")]
impl Session {
    /// The policies the session's node was opened under, and the layer each value came from: the
    /// build defaults, a profile, the configuration's `zext` member or the open's own statements
    /// ([`Config::state_policy`](crate::config::Config::state_policy)).
    pub fn resolved_policies(&self) -> crate::config::Resolved {
        self.0.policies
    }
}

/// The door to what the peers of the session's links declare and retract, wz's beyond upstream's
/// surface (`crate::declaration_watch`).
#[cfg(feature = "declaration-watch")]
impl Session {
    /// A watch of the declarations of `kind` that the peers of the session's links make and
    /// retract, each told with the id it was declared under, its key and the peer: first what the
    /// peers hold now, then what they declare and retract from here on.
    pub fn declare_declaration_watch(
        &self,
        kind: DeclarationKind,
    ) -> DeclarationWatchBuilder<'_, '_, DefaultHandler> {
        DeclarationWatchBuilder {
            session: self,
            kind,
            key_expr: None,
            handler: DefaultHandler::default(),
        }
    }
}

/// The door to the lifecycle queries of the session's node, wz's beyond upstream's surface
/// (`crate::session_lifecycle`).
#[cfg(feature = "session-lifecycle")]
impl Session {
    /// Answer, for as long as the node lives, the queries by which a commander `policy` grants
    /// closes or resets the sessions the node has with a peer and reads what it holds with one
    /// (`@/<zid>/<whatami>/session/**`). A close ends the links the peer has now and dials it no
    /// more, whatever endpoint of the node's reached it; a peer that dials the node again is taken
    /// again. A router also takes an `open`: it dials the peer a zid names where the routers and
    /// peers it knows say the peer listens, or waits for the peer's own session in the passive
    /// form, and does so again after each loss until a close. Refused where the node hosts them
    /// already, and where the host gives no entropy, in place of a node a peer could crowd or
    /// replay to.
    pub fn host_session_lifecycle(
        &self,
        policy: crate::api::session_lifecycle::LifecyclePolicy,
    ) -> ZResult<crate::api::session_lifecycle::HostedLifecycle> {
        self.0.engine.host_session_lifecycle(policy)
    }
}

impl Clone for Session {
    fn clone(&self) -> Self {
        self.0.strong_counter.fetch_add(1, Ordering::Relaxed);
        Self(self.0.clone())
    }
}

#[cfg(test)]
thread_local! {
    /// The close left to another thread by the last session let go of on this one inside a call of
    /// its own, for the test that ends it.
    static CLOSE_LEFT: std::cell::RefCell<Option<tokio::task::JoinHandle<()>>> =
        const { std::cell::RefCell::new(None) };
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.0.strong_counter.fetch_sub(1, Ordering::Relaxed) == 1 {
            // The last instance let go of inside a call the session makes into the program's
            // transport: closed on another thread once that call returned, which waits here for
            // nothing.
            if self.0.waits_on_itself() {
                let session = self.downgrade();
                let closing = ZRuntime::Net
                    .spawn(async move { session.close_inner(SessionCloseArgs::default()).await });
                #[cfg(test)]
                CLOSE_LEFT.with(|left| left.replace(Some(closing)));
                #[cfg(not(test))]
                drop(closing);
                return;
            }
            if let Err(error) = self.close().wait() {
                tracing::error!(error)
            }
        }
    }
}

/// The clock of the node a session is on, as the session lends it ([`Session::hlc`]): the node's
/// own, the one every session and entity of the node stamps with, with the public methods of
/// upstream's `uhlc::HLC` under the same signatures and with the same meaning.
///
/// It is not a `uhlc::HLC` because the node's clock is not one. The engine keeps `uhlc`'s
/// arithmetic in one atomic word, held to `uhlc` by a differential test over random clock traces
/// (`wz-node-time`), because a `uhlc::HLC` holds its last stamp behind a lock and takes its
/// physical clock as a `fn` with no state; a `uhlc::HLC` beside the node's clock, with the same
/// identity and a last stamp of its own, would be the second clock of one identity that breaks the
/// uniqueness of the stamps both make. `Default`, which makes a clock of its own, has no
/// counterpart: this clock is the node's, and a session lends it.
#[zenoh_macros::internal]
pub struct NodeHlc {
    clock: Box<dyn EngineClock>,
    id: uhlc::ID,
    delta: uhlc::NTP64,
}

/// What the lent clock asks of the engine's: a stamp and an absorption, as time words.
#[cfg(feature = "internal")]
trait EngineClock: Send + Sync {
    fn stamp_word(&self) -> u64;
    fn absorb(&self, remote: u64) -> bool;
}

#[cfg(all(feature = "internal", feature = "engine-coop"))]
impl EngineClock for coop_engine::CoopClock {
    fn stamp_word(&self) -> u64 {
        // The lent clock is made only over a node that holds a clock (`NodeHlc::over_coop`); a
        // read once the engine is gone reads the word of no time.
        self.next_word().unwrap_or_default()
    }

    fn absorb(&self, remote: u64) -> bool {
        self.absorb_word(remote).unwrap_or(false)
    }
}

#[cfg(feature = "internal")]
impl NodeHlc {
    /// The lent clock over the cooperative engine's, which the engine keeps in its own place and
    /// the lent clock reaches for each use (`coop_engine::CoopClock`), or `None` for a node
    /// whose role does not stamp, as upstream's runtime holds `None` for it.
    #[cfg(feature = "engine-coop")]
    fn over_coop(session: &coop_engine::CoopSession) -> Option<Self> {
        let (clock, id, delta) = session.lent_clock()?;
        Some(Self {
            clock: Box::new(clock),
            id,
            delta,
        })
    }

    /// Generate a new timestamp, unique in the system and above every timestamp this clock made
    /// and every one it was updated with: `uhlc::HLC::new_timestamp`.
    pub fn new_timestamp(&self) -> uhlc::Timestamp {
        uhlc::Timestamp::new(uhlc::NTP64(self.clock.stamp_word()), self.id)
    }

    /// The identity of the clock, which is the node's: `uhlc::HLC::get_id`.
    pub fn get_id(&self) -> &uhlc::ID {
        &self.id
    }

    /// How far ahead of the clock a timestamp it is updated with may be: `uhlc::HLC::get_delta`.
    pub fn get_delta(&self) -> &uhlc::NTP64 {
        &self.delta
    }

    /// Update the clock with a timestamp another clock made, so that its next timestamp is above
    /// it; refused with the reason, and the clock unchanged, when the timestamp is more than
    /// [`get_delta`](Self::get_delta) ahead of the clock: `uhlc::HLC::update_with_timestamp`.
    pub fn update_with_timestamp(&self, timestamp: &uhlc::Timestamp) -> Result<(), String> {
        if self.clock.absorb(timestamp.get_time().as_u64()) {
            return Ok(());
        }
        let reason = format!(
            "incoming timestamp from {} exceeding delta {}ms is rejected: {:#}",
            timestamp.get_id(),
            self.delta.to_duration().as_millis(),
            timestamp.get_time(),
        );
        tracing::warn!("{reason}");
        Err(reason)
    }
}

#[cfg(feature = "internal")]
impl fmt::Debug for NodeHlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeHlc")
            .field("id", &self.id)
            .field("delta", &self.delta)
            .finish_non_exhaustive()
    }
}

/// A reference to the session that does not keep it open.
///
/// It is not a `Weak` of the `Arc`: the entities of a session hold it, so a session that closed
/// itself when its handles were counted by the `Arc` would never close while one of them lived.
/// The handles count themselves (`SessionInner::strong_counter`, private) and the last one to be dropped
/// closes the session, whatever references remain.
///
/// It holds a [`Session`] that is never dropped as one, so that it dereferences to the session as
/// upstream's does (the same `ManuallyDrop` and the same drop of the `Arc` alone): a crate that holds a session's entities beside it calls the
/// session's methods through it. The fields of the session are reached through that dereference
/// too, which is how `self.0` below is the session's `Arc`.
#[derive(Debug)]
pub struct WeakSession {
    inner: std::mem::ManuallyDrop<Session>,
}

impl Clone for WeakSession {
    fn clone(&self) -> Self {
        self.inner.downgrade()
    }
}

impl Drop for WeakSession {
    fn drop(&mut self) {
        // SAFETY: the `Session` is never dropped as one, so its `Drop`, which counts the handles
        // and closes the session at the last, does not run for a reference that is no handle. Its
        // one field is the `Arc`, dropped here in place once, and `inner` is not used after.
        unsafe { std::ptr::drop_in_place(&mut self.inner.0 as *mut Arc<SessionInner>) };
    }
}

impl std::ops::Deref for WeakSession {
    type Target = Session;

    fn deref(&self) -> &Session {
        &self.inner
    }
}

impl WeakSession {
    /// The id the session stands on.
    pub(crate) fn zid(&self) -> ZenohId {
        self.0.zid
    }

    /// The configuration the session was opened with, as the session itself reads and writes it,
    /// which the admin space reads the permissions from and applies the writes to.
    #[cfg(wz_engine)]
    pub(crate) fn config_notifier(
        &self,
    ) -> crate::api::config::Notifier<zenoh_config::ExpandedConfig> {
        self.0.config.clone()
    }

    /// Where the session's node places a storage added without a volume, which the admin space
    /// writes in the storage manager's document.
    #[cfg(all(feature = "storage-placement", wz_engine))]
    pub(crate) fn unnamed_storage_volume(&self) -> wz_admin::adminspace::UnnamedStorageVolume {
        self.0.unnamed_storages.get()
    }

    /// The plugins started on the session's node, which the admin space puts a change of their
    /// configuration to.
    #[cfg(all(feature = "plugins", wz_engine))]
    pub(crate) fn started_plugins(&self) -> &crate::api::plugins::StartedPlugins {
        &self.0.plugins
    }

    /// A group for the callback of one entity of the session, which the session's close can wait
    /// for as it waits for the callbacks of all of them.
    pub(crate) fn callback_group(&self) -> SyncGroup {
        SyncGroup::child_of(&self.0.callbacks_drop_sync_group)
    }

    /// Stop the delivery to the subscriber `sid`. A closed session has none to stop, and
    /// undeclaring on it is no error.
    pub(crate) fn undeclare_subscriber_inner(&self, sid: Id, kind: SubscriberKind) -> ZResult<()> {
        match kind {
            // The two kinds are subscribers of the engine, listed together.
            SubscriberKind::Subscriber | SubscriberKind::LivelinessSubscriber => {
                let known = {
                    let mut subscriptions = self.0.subscriptions();
                    let before = subscriptions.len();
                    subscriptions.retain(|id| *id != sid);
                    before != subscriptions.len()
                };
                if known {
                    self.0.engine.undeclare_subscriber(sid);
                }
                Ok(())
            }
        }
    }

    /// Retract the publisher `pid`. A closed session has none, and undeclaring on it is no error;
    /// an id the session does not hold is one.
    pub(crate) fn undeclare_publisher_inner(&self, pid: Id) -> ZResult<()> {
        if self.0.is_closed() {
            return Ok(());
        }
        let known = {
            let mut publishers = self.0.publishers();
            let before = publishers.len();
            publishers.retain(|id| *id != pid);
            before != publishers.len()
        };
        if !known {
            return Err(zerror!("Unable to find publisher").into());
        }
        self.0.engine.undeclare_publisher(pid);
        Ok(())
    }

    /// Stop the queries to the queryable `qid`. A closed session has none to stop, and undeclaring
    /// on it is no error; an id the session does not hold is one.
    pub(crate) fn close_queryable(&self, qid: Id) -> ZResult<()> {
        if self.0.is_closed() {
            return Ok(());
        }
        let held = {
            let mut queryables = self.0.queryables();
            let position = queryables.iter().position(|id| *id == qid);
            position.map(|at| queryables.remove(at))
        };
        match held {
            Some(id) => {
                self.0.engine.undeclare_queryable(id);
                Ok(())
            }
            None => Err(zerror!("Unable to find queryable").into()),
        }
    }

    /// Whether anything `kind` counts matches `key_expr` among the declarations `destination`
    /// admits: the session's own, the peers', or either.
    pub(crate) fn matching_status(
        &self,
        key_expr: &KeyExpr,
        destination: Locality,
        kind: MatchingStatusType,
    ) -> ZResult<MatchingStatus> {
        self.0
            .engine
            .matching_status(kind, key_expr.as_str(), destination)
            .map(|matching| MatchingStatus { matching })
    }

    /// Declare a matching listener, whose callback is given the status each time it changes. The
    /// id of the engine's listener, released at undeclare or at close.
    pub(crate) fn declare_matches_listener_inner(
        &self,
        key_expr: &KeyExpr,
        destination: Locality,
        kind: MatchingStatusType,
        callback: Callback<MatchingStatus>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        self.0
            .declare_matches_listener_inner(key_expr, destination, kind, callback, notifier)
    }

    /// Undeclare the matching listener `id`. A closed session has none, and undeclaring on it is
    /// no error; an id the session does not hold is one.
    pub(crate) fn undeclare_matches_listener_inner(&self, id: Id) -> ZResult<()> {
        self.0.undeclare_matches_listener_inner(id)
    }

    /// Declare a declaration watch ([`SessionInner::declare_decl_watch_inner`]).
    #[cfg(feature = "declaration-watch")]
    pub(crate) fn declare_decl_watch_inner(
        &self,
        kind: DeclarationKind,
        key_expr: Option<&KeyExpr>,
        callback: Callback<DeclarationEvent>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<u64> {
        self.0
            .declare_decl_watch_inner(kind, key_expr, callback, notifier)
    }

    /// Undeclare a declaration watch ([`SessionInner::undeclare_decl_watch_inner`]).
    #[cfg(feature = "declaration-watch")]
    pub(crate) fn undeclare_decl_watch_inner(&self, row: u64) -> ZResult<()> {
        self.0.undeclare_decl_watch_inner(row)
    }

    /// The locators on which the session listens, without the loopback ones, as upstream's runtime
    /// lists them (`get_locators_noloopback`). A locator the Rust API cannot hold is left out and
    /// said.
    #[cfg(feature = "unstable")]
    pub(crate) fn locators(&self) -> Vec<Locator> {
        self.0
            .engine
            .listen_locators()
            .iter()
            .filter_map(|text| match Locator::try_from(text.as_str()) {
                Ok(locator) => Some(locator),
                Err(error) => {
                    tracing::warn!("the engine listens on {text:?}, which is no locator: {error}");
                    None
                }
            })
            .collect()
    }

    /// The established transports, as upstream's runtime lists them: a closed session has none,
    /// its engine has let go of every face.
    #[cfg(feature = "unstable")]
    pub(crate) fn transports(&self) -> Box<dyn Iterator<Item = Transport> + Send + Sync> {
        Box::new(self.0.engine.faces().into_iter().map(|face| face.transport))
    }

    /// The links of the established transports, those of `transport` only when it is given.
    #[cfg(feature = "unstable")]
    pub(crate) fn links(
        &self,
        transport: Option<&Transport>,
    ) -> Box<dyn Iterator<Item = Link> + Send + Sync> {
        self.0.links(transport)
    }

    /// Declare the admin space the cooperative engine's open enabled, answering each query under
    /// what the session's configuration states at that query.
    #[cfg(feature = "engine-coop")]
    pub(crate) fn host_engine_admin_space(&self) {
        let config = self.config_notifier();
        #[cfg(feature = "plugins")]
        {
            let whatami = config.lock().mode();
            let plugins = self
                .started_plugins()
                .admin_status(&self.zid().to_string(), whatami.to_str());
            self.0.engine.coop().host_admin_space(config, plugins);
        }
        #[cfg(not(feature = "plugins"))]
        self.0.engine.coop().host_admin_space(config);
    }

    /// Declare a transport events listener. The id of the engine's watch, released at undeclare or
    /// at close.
    #[cfg(feature = "unstable")]
    pub(crate) fn declare_transport_events_listener_inner(
        &self,
        callback: Callback<TransportEvent>,
        history: bool,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        self.0
            .declare_transport_events_listener_inner(callback, history, notifier)
    }

    /// Take the samples for `key_expr` into `callback` as [`Session::declare_subscriber_inner`]
    /// does, for an entity of the session that holds it by this reference.
    #[cfg(wz_engine)]
    pub(crate) fn declare_subscriber_inner(
        &self,
        key_expr: &KeyExpr,
        origin: Locality,
        callback: Callback<Sample>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        if self.0.is_closed() {
            return Err(SessionClosedError.into());
        }
        let anchor: SessionAnchor = self.0.clone();
        let wire = key_expr.to_wire(&anchor);
        let suffix = (!wire.suffix.is_empty()).then(|| wire.suffix.to_string());
        let id = self.0.engine.declare_subscriber(Subscription {
            key: key_expr.as_str(),
            scope: wire.scope,
            suffix,
            origin,
            // The session's own entities are not limited to some links.
            links: ANY_LINKS,
            callback,
            notifier,
            #[cfg(feature = "unstable")]
            timestamps: self.0.timestamps.clone(),
        })?;
        self.0.subscriptions().push(id);
        // A close that ran between the check and the record has not seen this subscription.
        if self.0.is_closed() {
            self.0.release_subscriptions();
            return Err(SessionClosedError.into());
        }
        Ok(id)
    }

    /// Answer the queries for `key_expr` into `callback` as [`Session::declare_queryable_inner`]
    /// does, for an entity of the session that holds it by this reference.
    #[cfg(feature = "unstable")]
    pub(crate) fn declare_queryable_inner(
        &self,
        key_expr: &KeyExpr,
        complete: bool,
        origin: Locality,
        callback: Callback<Query>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        // The session's own entities are not limited to some links.
        self.0
            .declare_queryable_inner(key_expr, complete, origin, ANY_LINKS, callback, notifier)
    }

    /// Undeclare the transport events listener `id`. A closed session has none, and undeclaring on
    /// it is no error; an id the session does not hold is one.
    #[cfg(feature = "unstable")]
    pub(crate) fn undeclare_transport_events_listener_inner(&self, id: Id) -> ZResult<()> {
        self.0
            .undeclare_face_watch(&self.0.transport_listeners, id, "TransportEventsListener")
    }

    /// Declare a link events listener. The id of the engine's watch, released at undeclare or at
    /// close.
    #[cfg(feature = "unstable")]
    pub(crate) fn declare_link_events_listener_inner(
        &self,
        callback: Callback<LinkEvent>,
        history: bool,
        transport: Option<Transport>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        self.0
            .declare_link_events_listener_inner(callback, history, transport, notifier)
    }

    /// Undeclare the link events listener `id`, with the same answers as for a transport events
    /// listener.
    #[cfg(feature = "unstable")]
    pub(crate) fn undeclare_link_events_listener_inner(&self, id: Id) -> ZResult<()> {
        self.0
            .undeclare_face_watch(&self.0.link_listeners, id, "LinkEventsListener")
    }

    /// Retract the liveliness token `tid`. A closed session has none, and retracting on it is no
    /// error.
    pub(crate) fn undeclare_liveliness(&self, tid: Id) -> ZResult<()> {
        self.0.undeclare_liveliness_inner(tid)
    }

    /// Undeclare the querier `qid` with the queries it has under way. A closed session has none,
    /// and undeclaring on it is no error; an id the session does not hold is one.
    pub(crate) fn undeclare_querier_inner(&self, qid: Id) -> ZResult<()> {
        self.0.undeclare_querier_inner(qid)
    }

    /// What [`Session::query`] is, for an entity that holds the session by this reference.
    #[allow(clippy::too_many_arguments)] // the arguments of upstream's function, kept as they are
    pub(crate) fn query(
        &self,
        key_expr: &KeyExpr<'_>,
        parameters: &Parameters<'_>,
        target: QueryTarget,
        consolidation: QueryConsolidation,
        qos: QoS,
        destination: Locality,
        links: Links,
        peer: TargetPeer,
        timeout: Duration,
        value: Option<(ZBytes, Encoding)>,
        attachment: Option<ZBytes>,
        #[cfg(feature = "unstable")] source_info: Option<SourceInfo>,
        callback: Callback<Reply>,
        #[cfg(feature = "unstable")] cancellation_token: Option<CancellationToken>,
        querier_id: Option<Id>,
        querier_notifier: Option<SyncGroupNotifier>,
        #[cfg(feature = "unstable")] timestamp_instrumentation: Option<TimestampInstrumentation>,
    ) -> ZResult<()> {
        self.0.query(
            key_expr,
            parameters,
            target,
            consolidation,
            qos,
            destination,
            links,
            peer,
            timeout,
            value,
            attachment,
            #[cfg(feature = "unstable")]
            source_info,
            callback,
            #[cfg(feature = "unstable")]
            cancellation_token,
            querier_id,
            querier_notifier,
            #[cfg(feature = "unstable")]
            timestamp_instrumentation,
        )
    }

    /// What [`Session::resolve_put`] is, for an entity that holds the session by this reference.
    #[allow(clippy::too_many_arguments)] // the arguments of upstream's function, kept as they are
    pub(crate) fn resolve_put(
        &self,
        key_expr: &KeyExpr,
        payload: ZBytes,
        kind: SampleKind,
        encoding: Encoding,
        congestion_control: CongestionControl,
        priority: Priority,
        is_express: bool,
        destination: Locality,
        terms: LinkTerms,
        #[cfg(feature = "link-history-gate")] publisher: Option<Id>,
        #[cfg(feature = "unstable")] reliability: Reliability,
        timestamp: Option<uhlc::Timestamp>,
        #[cfg(feature = "unstable")] source_info: Option<SourceInfo>,
        attachment: Option<ZBytes>,
        #[cfg(feature = "unstable")] timestamp_instrumentation: Option<TimestampInstrumentation>,
    ) -> ZResult<()> {
        self.0.resolve_put(
            key_expr,
            payload,
            kind,
            encoding,
            congestion_control,
            priority,
            is_express,
            destination,
            terms,
            #[cfg(feature = "link-history-gate")]
            publisher,
            #[cfg(feature = "unstable")]
            reliability,
            timestamp,
            #[cfg(feature = "unstable")]
            source_info,
            attachment,
            #[cfg(feature = "unstable")]
            timestamp_instrumentation,
        )
    }

    /// The ids of the nodes this session is connected to that play the role `whatami`.
    ///
    /// The registry lists the established peers and what each announced; a link whose handshake has
    /// not completed is not listed, and a closed session has none, as upstream's has no transport
    /// left.
    pub(crate) fn zids(
        &self,
        whatami: zenoh_protocol::core::WhatAmI,
    ) -> Box<dyn Iterator<Item = ZenohId> + Send + Sync> {
        // The wire form of a role: 0 router, 1 peer, 2 client.
        let wire = match whatami {
            zenoh_protocol::core::WhatAmI::Router => 0u8,
            zenoh_protocol::core::WhatAmI::Peer => 1,
            zenoh_protocol::core::WhatAmI::Client => 2,
        };
        Box::new(
            self.0
                .engine
                .peer_identities()
                .into_iter()
                .filter(move |(_, role)| *role == wire)
                .filter_map(|(zid, _)| ZenohId::try_from(zid.as_slice()).ok()),
        )
    }
}

impl PartialEq for Session {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl PartialEq<Session> for WeakSession {
    fn eq(&self, other: &Session) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Error indicating the operation cannot proceed because the session is closed.
///
/// It may be returned by operations like [`Session::get`] or [`Publisher::put`](crate::api::publisher::Publisher::put) when
/// [`Session::close`] has been called before.
#[derive(Debug)]
pub struct SessionClosedError;

impl fmt::Display for SessionClosedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "session closed")
    }
}

impl std::error::Error for SessionClosedError {}

/// A trait implemented by types that can be undeclared.
pub trait UndeclarableSealed<S> {
    type Undeclaration: Resolve<ZResult<()>> + Send;
    fn undeclare_inner(self, session: S) -> Self::Undeclaration;
}

impl<'a, T> UndeclarableSealed<&'a Session> for T
where
    T: UndeclarableSealed<()>,
{
    type Undeclaration = <T as UndeclarableSealed<()>>::Undeclaration;

    fn undeclare_inner(self, _session: &'a Session) -> Self::Undeclaration {
        self.undeclare_inner(())
    }
}

// NOTE: `UndeclarableInner` is only pub(crate) to hide the `undeclare_inner` method. So we don't
// care about the `private_bounds` lint in this particular case.
#[allow(private_bounds)]
/// A trait implemented by types that can be undeclared.
pub trait Undeclarable<S = ()>: UndeclarableSealed<S> {}

impl<T, S> Undeclarable<S> for T where T: UndeclarableSealed<S> {}

impl<'a> UndeclarableSealed<&'a Session> for KeyExpr<'a> {
    type Undeclaration = KeyExprUndeclaration<'a>;

    fn undeclare_inner(self, session: &'a Session) -> Self::Undeclaration {
        KeyExprUndeclaration::new(&session.anchor(), self)
    }
}

impl Session {
    /// Returns the identifier of the current session. `zid()` is a convenient shortcut.
    /// See [`Session::info()`](`Session::info()`) and [`SessionInfo::zid()`](`SessionInfo::zid()`) for more details.
    pub fn zid(&self) -> ZenohId {
        self.0.zid
    }

    /// Get the current configuration of the zenoh [`Session`](Session).
    ///
    /// The returned configuration [`Notifier`](crate::config::Notifier) can be used to read the current
    /// zenoh configuration through the `get` function or
    /// modify the zenoh configuration through the `insert`
    /// or `insert_json5` function.
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let peers = session.config().get("connect/endpoints").unwrap();
    /// # }
    /// ```
    #[zenoh_macros::unstable]
    pub fn config(&self) -> zenoh_config::GenericConfig {
        zenoh_config::GenericConfig::new(Arc::new(self.0.config.clone()))
    }

    /// Returns the [`ShmProviderState`](ShmProviderState) associated with the current [`Session`](Session).
    ///
    /// Each session may create its own provider to manage internal optimizations.
    /// This method exposes that provider so it can also be accessed at the application level.
    ///
    /// Note that the provider may not be immediately available or may be disabled via configuration.
    /// Provider initialization is concurrent and triggered by access events.
    ///
    /// To use this provider, both *shared_memory* and *transport_optimization* config sections
    /// must be enabled.
    ///
    /// This provider is not the one the transport of this crate allocates from: the engine keeps
    /// shared memory of its own, so a large payload is not put into this provider implicitly as
    /// upstream's transport does (see slice Z7 of `docs/zenoh-api-on-the-engine.md`).
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let shm_provider = session.get_shm_provider();
    /// assert!(shm_provider.into_option().is_none());
    /// std::thread::sleep(std::time::Duration::from_millis(100));
    /// let shm_provider = session.get_shm_provider();
    /// assert!(shm_provider.into_option().is_some());
    /// # }
    /// ```
    #[cfg(feature = "shared-memory")]
    #[zenoh_macros::unstable]
    pub fn get_shm_provider(&self) -> crate::net::runtime::ShmProviderState {
        match &self.0.shm_provider {
            Some(provider) => provider.state(),
            None => crate::net::runtime::ShmProviderState::Disabled,
        }
    }

    /// Get a new Timestamp from a Zenoh [`Session`].
    ///
    /// The returned timestamp has the current time, with the Session's runtime [`ZenohId`].
    ///
    /// # Examples
    /// ### Get a new timestamp
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let timestamp = session.new_timestamp();
    /// # }
    /// ```
    pub fn new_timestamp(&self) -> Timestamp {
        match self.0.engine.node_timestamp() {
            Some(timestamp) => timestamp,
            None => {
                // The node holds no clock: the time of the system, with the id of the session. A
                // session of a simulated world has that world's in its place.
                let now = self.0.engine.wall_time().unwrap_or_else(|| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .into()
                });
                Timestamp::new(now, self.zid().into())
            }
        }
    }

    /// The clock of the node this session is on, the one its timestamps come from, or `None` when
    /// the node's role does not timestamp (`timestamping/enabled`): upstream's `Session::hlc`.
    /// The clock is lent as a [`NodeHlc`], which has every public method of `uhlc::HLC`; it is not
    /// that type because the node's clock is not one (see [`NodeHlc`]). A router node lends the
    /// clock its data plane stamps with, which timestamps by default, as upstream's router does.
    #[zenoh_macros::internal]
    pub fn hlc(&self) -> Option<&NodeHlc> {
        self.0.hlc.as_ref()
    }

    /// Returns the [`EntityGlobalId`] of this Session.
    #[zenoh_macros::unstable]
    pub fn id(&self) -> EntityGlobalId {
        zenoh_protocol::core::EntityGlobalIdProto {
            zid: self.zid().into(),
            eid: self.0.id,
        }
        .into()
    }

    /// Close the zenoh [`Session`](Session).
    ///
    /// Every subscriber and queryable declared will stop receiving data, and further attempts to
    /// publish or query with the session or publishers will result in an error. Undeclaring an
    /// entity after session closing is a no-op. Session state can be checked with
    /// [`Session::is_closed`].
    ///
    /// Sessions are automatically closed when all their instances are dropped, same as `Arc`.
    /// You may still want to use this function to handle errors or close the session
    /// explicitly.
    /// # Examples
    /// ```no_run
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let subscriber = session
    ///     .declare_subscriber("key/expression")
    ///     .await
    ///     .unwrap();
    /// let subscriber_task = tokio::spawn(async move {
    ///     while let Ok(sample) = subscriber.recv_async().await {
    ///         println!("Received: {} {:?}", sample.key_expr(), sample.payload());
    ///     }
    /// });
    /// session.close().await.unwrap();
    /// // subscriber task will end as `subscriber.recv_async()` will return `Err`
    /// // subscriber undeclaration has not been sent over the wire
    /// subscriber_task.await.unwrap();
    /// # }
    /// ```
    pub fn close(&self) -> CloseBuilder<Self> {
        CloseBuilder::new(self)
    }

    /// Get information about the zenoh [`Session`](Session).
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let info = session.info();
    /// # }
    /// ```
    pub fn info(&self) -> SessionInfo {
        SessionInfo {
            session: self.downgrade(),
        }
    }

    /// Undeclare a zenoh entity declared by the session.
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let keyexpr = session.declare_keyexpr("key/expression").await.unwrap();
    /// let subscriber = session
    ///     .declare_subscriber(&keyexpr)
    ///     .await
    ///     .unwrap();
    /// session.undeclare(subscriber).await.unwrap();
    /// session.undeclare(keyexpr).await.unwrap();
    /// # }
    /// ```
    pub fn undeclare<'a, T>(&'a self, decl: T) -> impl Resolve<ZResult<()>> + 'a
    where
        T: Undeclarable<&'a Session> + 'a,
    {
        UndeclarableSealed::undeclare_inner(decl, self)
    }

    /// Informs Zenoh that you intend to use `key_expr` multiple times and that it should optimize its transmission.
    ///
    /// The returned `KeyExpr`'s internal structure may differ from what you would have obtained through a simple
    /// `key_expr.try_into()`, to save time on detecting the optimizations that have been associated with it.
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let key_expr = session.declare_keyexpr("key/expression").await.unwrap();
    /// # }
    /// ```
    pub fn declare_keyexpr<'a, 'b: 'a, TryIntoKeyExpr>(
        &'a self,
        key_expr: TryIntoKeyExpr,
    ) -> impl Resolve<ZResult<KeyExpr<'b>>> + 'a
    where
        TryIntoKeyExpr: TryInto<KeyExpr<'b>>,
        <TryIntoKeyExpr as TryInto<KeyExpr<'b>>>::Error: Into<zenoh_result::Error>,
    {
        let key_expr: ZResult<KeyExpr> = key_expr.try_into().map_err(Into::into);
        ResolveClosure::new(move || key_expr?.declare(&self.anchor(), true))
    }

    /// Create a [`Subscriber`](crate::pubsub::Subscriber) for the given key expression.
    ///
    /// # Arguments
    ///
    /// * `key_expr` - The key expression to subscribe to
    ///
    /// # Examples
    /// ```no_run
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let subscriber = session.declare_subscriber("key/expression")
    ///     .await
    ///     .unwrap();
    /// tokio::task::spawn(async move {
    ///     while let Ok(sample) = subscriber.recv_async().await {
    ///         println!("Received: {:?}", sample);
    ///     }
    /// }).await;
    /// # }
    /// ```
    pub fn declare_subscriber<'b, TryIntoKeyExpr>(
        &self,
        key_expr: TryIntoKeyExpr,
    ) -> SubscriberBuilder<'_, 'b, DefaultHandler>
    where
        TryIntoKeyExpr: TryInto<KeyExpr<'b>>,
        <TryIntoKeyExpr as TryInto<KeyExpr<'b>>>::Error: Into<zenoh_result::Error>,
    {
        SubscriberBuilder {
            session: self,
            key_expr: TryIntoKeyExpr::try_into(key_expr).map_err(Into::into),
            origin: Locality::default(),
            links: ANY_LINKS,
            handler: DefaultHandler::default(),
        }
    }

    /// Declare the longest prefix of `key_expr` that has no wildcard, so that the wire names the key
    /// by it.
    pub(crate) fn declare_nonwild_prefix<'a>(&self, key_expr: KeyExpr<'a>) -> ZResult<KeyExpr<'a>> {
        key_expr.declare_nonwild_prefix(&self.anchor(), false)
    }

    /// Take samples for `key_expr` into `callback`, until the subscription is undeclared with the
    /// id returned. `notifier` is let go with the callback.
    pub(crate) fn declare_subscriber_inner(
        &self,
        key_expr: &KeyExpr,
        origin: Locality,
        links: Links,
        callback: Callback<Sample>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        tracing::trace!("declare_subscriber({:?})", key_expr);
        if self.0.is_closed() {
            return Err(SessionClosedError.into());
        }
        admit_links(links, self.0.engine.session_policy())?;
        let wire = key_expr.to_wire(&self.anchor());
        let suffix = (!wire.suffix.is_empty()).then(|| wire.suffix.to_string());
        let id = self.0.engine.declare_subscriber(Subscription {
            key: key_expr.as_str(),
            scope: wire.scope,
            suffix,
            origin,
            links,
            callback,
            notifier,
            #[cfg(feature = "unstable")]
            timestamps: self.0.timestamps.clone(),
        })?;
        self.0.subscriptions().push(id);
        // A close that ran between the check and the record has not seen this subscription.
        if self.0.is_closed() {
            self.0.release_subscriptions();
            return Err(SessionClosedError.into());
        }
        Ok(id)
    }

    /// Create a [`Queryable`](crate::query::Queryable) for the given key expression.
    ///
    /// # Arguments
    ///
    /// * `key_expr` - The key expression matching the queries the
    ///   [`Queryable`](crate::query::Queryable) will reply to
    ///
    /// # Examples
    /// ```no_run
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let queryable = session.declare_queryable("key/expression")
    ///     .await
    ///     .unwrap();
    /// tokio::task::spawn(async move {
    ///     while let Ok(query) = queryable.recv_async().await {
    ///         query.reply("key/expression", "value").await.unwrap();
    ///     }
    /// }).await.unwrap();
    /// # }
    /// ```
    pub fn declare_queryable<'b, TryIntoKeyExpr>(
        &self,
        key_expr: TryIntoKeyExpr,
    ) -> QueryableBuilder<'_, 'b, DefaultHandler>
    where
        TryIntoKeyExpr: TryInto<KeyExpr<'b>>,
        <TryIntoKeyExpr as TryInto<KeyExpr<'b>>>::Error: Into<zenoh_result::Error>,
    {
        QueryableBuilder {
            session: self,
            key_expr: key_expr.try_into().map_err(Into::into),
            complete: false,
            origin: Locality::default(),
            links: ANY_LINKS,
            handler: DefaultHandler::default(),
        }
    }

    /// Answer the queries for `key_expr` into `callback`, until the queryable is undeclared with
    /// the id returned. `notifier` is let go with the callback.
    pub(crate) fn declare_queryable_inner(
        &self,
        key_expr: &KeyExpr,
        complete: bool,
        origin: Locality,
        links: Links,
        callback: Callback<Query>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        self.0
            .declare_queryable_inner(key_expr, complete, origin, links, callback, notifier)
    }

    /// Declare the publisher `key_expr` was declared for: the interest in the subscribers matching
    /// it that the peers are asked for, unless the destination is the session itself. The id of
    /// the engine's declaration, released at undeclare or at close.
    pub(crate) fn declare_publisher_inner(
        &self,
        key_expr: &KeyExpr,
        destination: Locality,
        terms: LinkTerms,
    ) -> ZResult<Id> {
        self.0.declare_publisher_inner(key_expr, destination, terms)
    }

    /// What becomes of the timed writes of a publisher declared here, and not to stamp.
    pub(crate) fn timed_writes(&self) -> TimedWrites {
        TimedWrites::unasked(self.0.engine.session_policy())
    }

    /// Obtain a [`Liveliness`] struct tied to this Zenoh [`Session`].
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let liveliness = session
    ///     .liveliness()
    ///     .declare_token("key/expression")
    ///     .await
    ///     .unwrap();
    /// # }
    /// ```
    pub fn liveliness(&self) -> Liveliness<'_> {
        Liveliness { session: self }
    }

    /// Declare a liveliness token on `key_expr`, retracted by a close.
    pub(crate) fn declare_liveliness_inner(&self, key_expr: &KeyExpr, links: Links) -> ZResult<Id> {
        self.0.declare_liveliness_inner(key_expr, links)
    }

    /// Take the changes of the liveliness tokens of the peers on `key_expr` into `callback`, with
    /// the tokens already alive first when `history` says so, until the subscription is
    /// undeclared with the id returned. `notifier` is let go with the callback. Only the
    /// declarations of other nodes are tokens that change: the origin is the default one.
    pub(crate) fn declare_liveliness_subscriber_inner(
        &self,
        key_expr: &KeyExpr,
        _origin: Locality,
        links: Links,
        history: bool,
        callback: Callback<Sample>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        self.0
            .declare_liveliness_subscriber_inner(key_expr, links, history, callback, notifier)
    }

    /// Ask which liveliness tokens are alive on `key_expr`.
    pub(crate) fn liveliness_query(
        &self,
        key_expr: &KeyExpr,
        timeout: Duration,
        links: Links,
        callback: Callback<Reply>,
        #[cfg(feature = "unstable")] cancellation_token: Option<CancellationToken>,
    ) -> ZResult<()> {
        self.0.liveliness_query(
            key_expr,
            timeout,
            links,
            callback,
            #[cfg(feature = "unstable")]
            cancellation_token,
        )
    }

    /// Create a [`Querier`](crate::query::Querier) for the given key expression.
    ///
    /// # Arguments
    ///
    /// * `key_expr` - The key expression matching resources to query
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let querier = session.declare_querier("key/expression")
    ///     .await
    ///     .unwrap();
    /// let replies = querier.get().await.unwrap();
    /// # }
    /// ```
    pub fn declare_querier<'b, TryIntoKeyExpr>(
        &self,
        key_expr: TryIntoKeyExpr,
    ) -> QuerierBuilder<'_, 'b>
    where
        TryIntoKeyExpr: TryInto<KeyExpr<'b>>,
        <TryIntoKeyExpr as TryInto<KeyExpr<'b>>>::Error: Into<zenoh_result::Error>,
    {
        let qos: QoS = request::ext::QoSType::REQUEST.into();
        QuerierBuilder {
            session: self,
            key_expr: key_expr.try_into().map_err(Into::into),
            qos: qos.into(),
            destination: Locality::default(),
            links: ANY_LINKS,
            peer: NO_PEER,
            target: QueryTarget::default(),
            consolidation: QueryConsolidation::default(),
            timeout: self.queries_default_timeout(),
            accept_replies: ReplyKeyExpr::default(),
        }
    }

    /// Declare the querier `key_expr` was declared for: the interest in the queryables matching it
    /// that the peers are asked for, unless the destination is the session itself. The id of the
    /// engine's declaration, released at undeclare or at close.
    pub(crate) fn declare_querier_inner(
        &self,
        key_expr: KeyExpr,
        destination: Locality,
        links: Links,
        peer: TargetPeer,
    ) -> ZResult<Id> {
        self.0
            .declare_querier_inner(&key_expr, destination, links, peer)
    }

    /// Create a [`Publisher`](crate::pubsub::Publisher) for the given key expression.
    ///
    /// # Arguments
    ///
    /// * `key_expr` - The key expression matching resources to write
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let publisher = session.declare_publisher("key/expression")
    ///     .await
    ///     .unwrap();
    /// publisher.put("value").await.unwrap();
    /// # }
    /// ```
    pub fn declare_publisher<'b, TryIntoKeyExpr>(
        &self,
        key_expr: TryIntoKeyExpr,
    ) -> PublisherBuilder<'_, 'b>
    where
        TryIntoKeyExpr: TryInto<KeyExpr<'b>>,
        <TryIntoKeyExpr as TryInto<KeyExpr<'b>>>::Error: Into<zenoh_result::Error>,
    {
        PublisherBuilder {
            session: self,
            key_expr: key_expr.try_into().map_err(Into::into),
            encoding: Encoding::default(),
            congestion_control: CongestionControl::DEFAULT,
            priority: Priority::DEFAULT,
            is_express: false,
            #[cfg(feature = "unstable")]
            reliability: Reliability::DEFAULT,
            destination: Locality::default(),
            terms: LinkTerms::UNSTATED,
        }
    }

    /// Publish [`SampleKind::Put`] sample directly from the session. This is a shortcut for declaring
    /// a [`Publisher`](crate::pubsub::Publisher) and calling [`put`](crate::api::publisher::Publisher::put)
    /// on it.
    ///
    /// # Arguments
    ///
    /// * `key_expr` - Key expression matching the resources to put
    /// * `payload` - The payload to put
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    /// use zenoh::bytes::Encoding;
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// session
    ///     .put("key/expression", "payload")
    ///     .encoding(Encoding::TEXT_PLAIN)
    ///     .await
    ///     .unwrap();
    /// # }
    /// ```
    #[inline]
    pub fn put<'a, 'b: 'a, TryIntoKeyExpr, IntoZBytes>(
        &'a self,
        key_expr: TryIntoKeyExpr,
        payload: IntoZBytes,
    ) -> SessionPutBuilder<'a, 'b>
    where
        TryIntoKeyExpr: TryInto<KeyExpr<'b>>,
        <TryIntoKeyExpr as TryInto<KeyExpr<'b>>>::Error: Into<zenoh_result::Error>,
        IntoZBytes: Into<ZBytes>,
    {
        SessionPutBuilder {
            publisher: self.declare_publisher(key_expr),
            kind: PublicationBuilderPut {
                payload: payload.into(),
                encoding: Encoding::default(),
            },
            timestamp: None,
            attachment: None,
            #[cfg(feature = "unstable")]
            source_info: None,
            #[cfg(feature = "unstable")]
            timestamp_instrumentation: None,
        }
    }

    /// Publish a [`SampleKind::Delete`] sample directly from the session. This is a shortcut for declaring
    /// a [`Publisher`](crate::pubsub::Publisher) and calling [`delete`](crate::api::publisher::Publisher::delete) on it.
    ///
    /// # Arguments
    ///
    /// * `key_expr` - Key expression matching the resources to delete
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// session.delete("key/expression").await.unwrap();
    /// # }
    /// ```
    #[inline]
    pub fn delete<'a, 'b: 'a, TryIntoKeyExpr>(
        &'a self,
        key_expr: TryIntoKeyExpr,
    ) -> SessionDeleteBuilder<'a, 'b>
    where
        TryIntoKeyExpr: TryInto<KeyExpr<'b>>,
        <TryIntoKeyExpr as TryInto<KeyExpr<'b>>>::Error: Into<zenoh_result::Error>,
    {
        SessionDeleteBuilder {
            publisher: self.declare_publisher(key_expr),
            kind: PublicationBuilderDelete,
            timestamp: None,
            attachment: None,
            #[cfg(feature = "unstable")]
            source_info: None,
            #[cfg(feature = "unstable")]
            timestamp_instrumentation: None,
        }
    }

    /// Query data from the matching queryables in the system. This is a shortcut for declaring
    /// a [`Querier`](crate::query::Querier) and calling `get` on it.
    ///
    /// Unless explicitly requested via [`accept_replies`](crate::session::SessionGetBuilder::accept_replies),
    /// replies are guaranteed to have
    /// key expressions that match the requested `selector`.
    ///
    /// # Arguments
    ///
    /// * `selector` - The selection of resources to query
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// let replies = session.get("key/expression").await.unwrap();
    /// while let Ok(reply) = replies.recv_async().await {
    ///     println!(">> Received {:?}", reply.result());
    /// }
    /// # }
    /// ```
    pub fn get<'a, 'b: 'a, TryIntoSelector>(
        &'a self,
        selector: TryIntoSelector,
    ) -> SessionGetBuilder<'a, 'b, DefaultHandler>
    where
        TryIntoSelector: TryInto<Selector<'b>>,
        <TryIntoSelector as TryInto<Selector<'b>>>::Error: Into<zenoh_result::Error>,
    {
        let selector = selector.try_into().map_err(Into::into);
        let qos: QoS = request::ext::QoSType::REQUEST.into();
        SessionGetBuilder {
            session: self,
            selector,
            target: QueryTarget::DEFAULT,
            consolidation: QueryConsolidation::DEFAULT,
            qos: qos.into(),
            destination: Locality::default(),
            links: ANY_LINKS,
            peer: NO_PEER,
            timeout: self.queries_default_timeout(),
            value: None,
            attachment: None,
            handler: DefaultHandler::default(),
            #[cfg(feature = "unstable")]
            source_info: None,
            #[cfg(feature = "unstable")]
            cancellation_token: None,
            #[cfg(feature = "unstable")]
            timestamp_instrumentation: None,
        }
    }

    /// How long a query waits for its replies when it does not say, as the configuration states.
    pub(crate) fn queries_default_timeout(&self) -> Duration {
        self.0.queries_default_timeout
    }

    /// The quality of service `qos/publication` sets for a publication on `key_expr`, from the
    /// rules the engine's open compiled for the session, which the C ABI applies as well: the
    /// settings of the first rule written whose key expression includes it, or none set.
    pub(crate) fn get_publisher_qos_overwrite(
        &self,
        key_expr: &zenoh_keyexpr::keyexpr,
    ) -> PublisherQoSConfig {
        self.0.engine.publisher_qos_overwrite(key_expr.as_str())
    }

    /// Hand a query to the engine, with its replies going to `callback`.
    #[allow(clippy::too_many_arguments)] // the arguments of upstream's function, kept as they are
    pub(crate) fn query(
        &self,
        key_expr: &KeyExpr<'_>,
        parameters: &Parameters<'_>,
        target: QueryTarget,
        consolidation: QueryConsolidation,
        qos: QoS,
        destination: Locality,
        links: Links,
        peer: TargetPeer,
        timeout: Duration,
        value: Option<(ZBytes, Encoding)>,
        attachment: Option<ZBytes>,
        #[cfg(feature = "unstable")] source_info: Option<SourceInfo>,
        callback: Callback<Reply>,
        #[cfg(feature = "unstable")] cancellation_token: Option<CancellationToken>,
        querier_id: Option<Id>,
        querier_notifier: Option<SyncGroupNotifier>,
        #[cfg(feature = "unstable")] timestamp_instrumentation: Option<TimestampInstrumentation>,
    ) -> ZResult<()> {
        self.0.query(
            key_expr,
            parameters,
            target,
            consolidation,
            qos,
            destination,
            links,
            peer,
            timeout,
            value,
            attachment,
            #[cfg(feature = "unstable")]
            source_info,
            callback,
            #[cfg(feature = "unstable")]
            cancellation_token,
            querier_id,
            querier_notifier,
            #[cfg(feature = "unstable")]
            timestamp_instrumentation,
        )
    }

    #[allow(clippy::too_many_arguments)] // the arguments of upstream's function, kept as they are
    pub(crate) fn resolve_put(
        &self,
        key_expr: &KeyExpr,
        payload: ZBytes,
        kind: SampleKind,
        encoding: Encoding,
        congestion_control: CongestionControl,
        priority: Priority,
        is_express: bool,
        destination: Locality,
        terms: LinkTerms,
        #[cfg(feature = "link-history-gate")] publisher: Option<Id>,
        #[cfg(feature = "unstable")] reliability: Reliability,
        timestamp: Option<uhlc::Timestamp>,
        #[cfg(feature = "unstable")] source_info: Option<SourceInfo>,
        attachment: Option<ZBytes>,
        #[cfg(feature = "unstable")] timestamp_instrumentation: Option<TimestampInstrumentation>,
    ) -> ZResult<()> {
        self.0.resolve_put(
            key_expr,
            payload,
            kind,
            encoding,
            congestion_control,
            priority,
            is_express,
            destination,
            terms,
            #[cfg(feature = "link-history-gate")]
            publisher,
            #[cfg(feature = "unstable")]
            reliability,
            timestamp,
            #[cfg(feature = "unstable")]
            source_info,
            attachment,
            #[cfg(feature = "unstable")]
            timestamp_instrumentation,
        )
    }

    /// Check if the session has been closed.
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    ///
    /// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
    /// assert!(!session.is_closed());
    /// session.close().await.unwrap();
    /// assert!(session.is_closed());
    /// # }
    /// ```
    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }
}

impl WireAnchor for SessionInner {
    fn declare_prefix(&self, prefix: &str, _force: bool) -> ZResult<Option<PrefixHold>> {
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        // The engine holds a declaration once and counts the holders, so a prefix that is already
        // declared is held again and a forced declaration is the same call.
        // `None` once the engine's id space, the wire's `ExprId`, is spent: the key is then used
        // whole, as one that is not worth a declaration is.
        self.engine.acquire_keyexpr(prefix)
    }

    fn undeclare_prefix(&self, hold: PrefixHold) -> ZResult<()> {
        if self.is_closed() {
            return Err(SessionClosedError.into());
        }
        self.engine.release_keyexpr(hold);
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct SessionCloseArgs {
    /// Whether the caller asked to wait for the callbacks. This engine's close always does, so
    /// the request changes nothing and is only recorded.
    #[allow(dead_code)]
    pub(crate) wait_callbacks: bool,
}

#[async_trait]
impl Closee for WeakSession {
    type CloseArgs = SessionCloseArgs;

    fn may_wait(&self) -> ZResult<()> {
        if self.0.waits_on_itself() {
            bail!(
                "a session is not closed inside a call it makes into the program's transport, \
                 which its close would wait for: close it once the call returned"
            );
        }
        Ok(())
    }

    // This engine's close joins the threads of its faces, so a callback that runs on one has
    // returned when it is done. A callback that runs on the thread of the caller of a put or a
    // query (a delivery the session makes to itself) is no thread of the engine's, and neither is
    // the drop of a callback that was being called when the session let go of it: those are what
    // `wait_callbacks` waits for, in the group every entity's callback is counted in.
    #[allow(unused_variables)]
    async fn close_inner(&self, close_args: SessionCloseArgs) {
        let session = self.0.clone();
        // A close joins the engine's threads, so it is run where blocking is allowed and not on the
        // executor of the caller, which may be the very thread a callback is about to be run on.
        let close = move |wait_callbacks: bool| {
            // Before the engine closes, so that the faces that go down with the session tell
            // the listeners of their events of nothing.
            // The listeners of faces are let go of before the engine closes: the faces that
            // go down with it, those the session dialled at least, would tell them, where
            // upstream's close lets go of them before its transports are closed.
            #[cfg(feature = "unstable")]
            session.release_connectivity_listeners();
            if session.owns_engine {
                // Upstream's record of the close of a session that owns its node
                // (`zenoh/src/api/session.rs` @ `info!(zid = %self.zid(), "close session");`).
                tracing::info!(zid = %session.zid, "close session");
                session.engine.close();
                #[cfg(feature = "plugins")]
                session.plugins.stop_all();
            } else {
                // The node goes on, and the session is closed without it: what it declared is
                // let go of just below, and nothing is declared on it afresh.
                session.closed.store(true, Ordering::Release);
            }
            // A closed session takes nothing more, and lets go of the callbacks it was to
            // call: the channel of a subscriber ends with its session, as upstream's does.
            session.release_subscriptions();
            session.release_publishers();
            session.release_queryables();
            session.release_queriers();
            session.release_queries();
            session.release_matching_listeners();
            session.release_tokens();
            // After the callbacks were let go of, so that none is called afresh: the wait ends
            // when the last one that was being called has returned and been dropped.
            if wait_callbacks {
                session.callbacks_drop_sync_group.wait();
            }
        };
        // A close from inside a callback of the engine runs on that thread: moved to another, it
        // would join the thread it was called on, which waits in the callback for it, as upstream's
        // link task spawns its close to keep from waiting for itself
        // (`io/zenoh-transport/src/unicast/universal/link.rs` @
        // `// Spawn a task to avoid a deadlock waiting for this same task`). The engine's close
        // stops no thread there and leaves each to see the session closed. The callbacks are not
        // waited for: the one that closes is among them, and would wait for itself.
        if crate::api::handlers::inside_a_callback() {
            close(false);
            return;
        }
        let wait_callbacks = close_args.wait_callbacks;
        // Upstream closes inside the caller's future, which its close builder hands to the
        // runtime with the caller's span carried (`zenoh/src/api/builders/close.rs` @
        // `ZRuntime::Net.block_in_place(self.into_future())`): the thread the close is moved to
        // here enters that span again, so the engine's close happens in it as upstream's does.
        let caller = wz_platform::caller_span::CallerSpan::current();
        let _ = ZRuntime::Net
            .spawn_blocking(move || caller.in_scope(|| close(wait_callbacks)))
            .await;
    }
}

impl Closeable for Session {
    type TClosee = WeakSession;

    fn get_closee(&self) -> Self::TClosee {
        self.downgrade()
    }
}

/// Open a zenoh [`Session`].
///
/// # Arguments
///
/// * `config` - The [`Config`] for the zenoh session
///
/// # Examples
/// ```
/// # #[tokio::main]
/// # async fn main() {
///
/// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
/// # }
/// ```
///
/// ```
/// # #[tokio::main]
/// # async fn main() {
/// use std::str::FromStr;
/// use zenoh::session::ZenohId;
///
/// let mut config = zenoh::Config::default();
/// config.set_id(Some(ZenohId::from_str("221b72df20924c15b8794c6bdb471150").unwrap()));
/// config.connect.endpoints.set(
///     ["tcp/10.10.10.10:7447", "tcp/11.11.11.11:7447"].iter().map(|s|s.parse().unwrap()).collect());
///
/// let session = zenoh::open(config).await.unwrap();
/// # }
/// ```
pub fn open<TryIntoConfig>(config: TryIntoConfig) -> OpenBuilder<TryIntoConfig>
where
    TryIntoConfig: std::convert::TryInto<crate::config::Config> + Send + 'static,
    <TryIntoConfig as std::convert::TryInto<crate::config::Config>>::Error: std::fmt::Debug,
{
    OpenBuilder::new(config)
}

/// Start a scout on the cooperative engine, as [`start_scout`] does on the tokio one.
#[cfg(feature = "engine-coop")]
pub(crate) fn start_scout(
    what: zenoh_protocol::core::WhatAmIMatcher,
    config: &crate::api::config::Config,
    callback: Callback<zenoh_config::wrappers::Hello>,
) -> ZResult<Box<dyn Send>> {
    coop_engine::start_scout(what, config, callback)
}

/// A build that selects no engine has none to scout with, and says so as its open does.
#[cfg(not(wz_engine))]
pub(crate) fn start_scout(
    _what: zenoh_protocol::core::WhatAmIMatcher,
    _config: &crate::api::config::Config,
    _callback: Callback<zenoh_config::wrappers::Hello>,
) -> ZResult<Box<dyn Send>> {
    bail!("this build selects no engine to scout with")
}

#[cfg(all(test, feature = "engine-coop"))]
mod record_tests {
    use super::port_glue::sample_of;
    use super::query_glue::reply_of;
    use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
    use wz_session_core::reply_stage::TimestampParts;
    use wz_session_core::sample::SampleKind as EngineSampleKind;
    use wz_session_core::sink::SampleRef;

    /// `text/plain` with the schema `utf8`, as its packed id and its schema's bytes.
    const TEXT_UTF8: (u32, Option<&[u8]>) = ((4 << 1) | 1, Some(b"utf8"));

    /// A sample that holds its timestamp and its encoding only where they lie, with no hint
    /// built over them, is given to the application with both.
    #[test]
    fn a_sample_holding_its_timestamp_and_encoding_as_parts_is_given_both() {
        let mut view = SampleRef::new(
            "demo/k",
            b"v",
            EngineSampleKind::Put,
            wz_session_core::reliability::Reliability::Reliable,
        );
        view.timestamp = Some((0x1234, &[1, 2, 3][..]));
        view.encoding = Some(TEXT_UTF8);
        view.attachment = Some(b"a");

        let sample = sample_of(
            &view,
            #[cfg(feature = "unstable")]
            None,
        )
        .expect("the key is one");

        assert_eq!(sample.key_expr().as_str(), "demo/k");
        assert_eq!(sample.payload().to_bytes().as_ref(), b"v");
        assert_eq!(sample.encoding().to_string(), "text/plain;utf8");
        let stamp = sample.timestamp().expect("the timestamp it holds as parts");
        assert_eq!(stamp.get_time().as_u64(), 0x1234);
        assert_eq!(
            sample.attachment().map(|a| a.to_bytes().into_owned()),
            Some(b"a".to_vec())
        );
    }

    /// A reply whose timestamp lies only as parts, its encoding on the arm its kind is.
    fn parts_reply(kind: ReplyKind) -> ReplyRef<'static> {
        ReplyRef {
            encoding: (kind != ReplyKind::Del)
                .then_some(TEXT_UTF8)
                .map(|(id, schema)| (id, schema.map(wz_session_core::byte_run::ReplyRun::of))),
            timestamp: Some(TimestampParts {
                time: 0x99,
                zid: &[5, 6],
            }),
            ..ReplyRef::new(1, "demo/r", kind, b"body")
        }
    }

    /// A Put reply's sample carries the value's encoding and the timestamp it holds as parts.
    #[test]
    fn a_put_replys_sample_carries_its_encoding_and_timestamp() {
        let reply = reply_of(&parts_reply(ReplyKind::Put)).expect("the key is one");
        let sample = reply.result().expect("a Put is a sample");
        assert_eq!(sample.encoding().to_string(), "text/plain;utf8");
        assert_eq!(
            sample.timestamp().map(|stamp| stamp.get_time().as_u64()),
            Some(0x99)
        );
    }

    /// An Err reply is an error with the error's encoding.
    #[test]
    fn an_err_reply_is_an_error_with_its_encoding() {
        let reply = reply_of(&parts_reply(ReplyKind::Err)).expect("an error needs no key");
        let error = reply.result().expect_err("an Err is an error");
        assert_eq!(error.encoding().to_string(), "text/plain;utf8");
        assert_eq!(error.payload().to_bytes().as_ref(), b"body");
    }
}

#[cfg(all(test, feature = "engine-coop"))]
mod encoding_tests {
    use super::port_glue::{encoding_hint_of, encoding_of_parts};
    use crate::api::encoding::Encoding;

    /// A schema that is not UTF-8 crosses from this API into the engine and
    /// back as its bytes, and the API shows it as zenoh 1.10.2 does
    /// (`zenoh/src/api/encoding.rs` @ `std::str::from_utf8(schema).unwrap_or("unknown(non-utf8)")`).
    #[test]
    fn a_schema_that_is_not_utf8_crosses_into_the_engine_and_back_as_its_bytes() {
        let raw = vec![0xFFu8, 0xFE, b'x'];
        let api = Encoding::from(zenoh_protocol::core::Encoding {
            id: 4,
            schema: Some(zenoh_buffers::ZSlice::from(raw.clone())),
        });
        let hint = encoding_hint_of(&api).expect("not the default encoding");
        assert_eq!(hint.schema.as_deref(), Some(raw.as_slice()));
        let back = encoding_of_parts(Some((hint.packed_id, hint.schema.as_deref())));
        assert_eq!(back.to_string(), "text/plain;unknown(non-utf8)");
        let wire: zenoh_protocol::core::Encoding = back.into();
        assert_eq!(wire.schema.map(|s| s.as_slice().to_vec()), Some(raw));
    }
}

#[cfg(all(test, wz_engine))]
mod tests {
    use std::str::FromStr;

    use zenoh_core::Wait;

    use super::*;
    use crate::api::sample::{admit_atomic, admit_retry, NOT_ATOMIC, NO_RETRY};

    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod admin_bytes;
    #[cfg(feature = "declaration-watch")]
    mod declaration_watch;

    /// A peer that listens on a port of its own, says who it is, and looks for nobody.
    fn peer(id: &str) -> Config {
        Config::from_json5(&format!(
            r#"{{ id: "{id}", mode: "peer",
                  listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads")
    }

    #[test]
    fn a_session_reports_the_id_its_configuration_states() {
        let session = open(peer("a1b2c3")).wait().expect("a peer opens alone");
        assert_eq!(session.zid(), ZenohId::from_str("a1b2c3").expect("an id"));
        assert!(!session.is_closed());
    }

    /// An open that cannot bind the listener it was told of fails in the words of upstream's
    /// link, which name the address. The address is one a listener of the test holds, so no host
    /// lets the session bind it. Turned red by an engine whose failure reaches the program as its
    /// own refusal.
    #[test]
    fn an_open_that_cannot_bind_its_listener_names_it_in_the_words_of_its_link() {
        let held = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let address = held.local_addr().expect("the port the stack gave");
        let config = Config::from_json5(&format!(
            r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/{address}"] }},
                  scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads");
        let Err(error) = open(config).wait() else {
            panic!("a peer opened listening on {address}, which a listener of the test holds");
        };
        let error = error.to_string();
        assert!(
            error.starts_with(&format!(
                "Can not create a new TCP listener bound to {address}"
            )),
            "{error}"
        );
        drop(held);
    }

    /// Set on a child process of this test binary that the clock-bound test starts: the child
    /// opens and prints what came of it.
    const CLOCK_BOUND_CHILD: &str = "WZ_ZENOH_CLOCK_BOUND_CHILD";

    /// An open whose node is to have a clock fails, under a `UHLC_MAX_DELTA_MS` its clock does
    /// not honour, with the clock's own reason, which names the variable and the value stated;
    /// under the build's own bound it opens. Each open runs in a process of its own because the
    /// variable is the process's: set in this one, it would refuse the clock of every test
    /// running beside it.
    #[test]
    fn an_open_whose_stated_clock_bound_is_refused_fails_with_the_clocks_reason() {
        const NAME: &str =
            "api::session::tests::an_open_whose_stated_clock_bound_is_refused_fails_with_the_clocks_reason";
        if std::env::var_os(CLOCK_BOUND_CHILD).is_some() {
            let stamping = Config::from_json5(
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                     scouting: { multicast: { enabled: false } }, timestamping: { enabled: true } }"#,
            )
            .expect("a configuration zenoh reads");
            match open(stamping).wait() {
                Ok(session) => {
                    session.close().wait().expect("closes");
                    std::println!("CLOCK-BOUND-OPEN opened");
                }
                Err(error) => std::println!("CLOCK-BOUND-OPEN refused {error}"),
            }
            return;
        }
        let under = |stated: &str| -> String {
            let output =
                std::process::Command::new(std::env::current_exe().expect("this test binary"))
                    .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
                    .env(CLOCK_BOUND_CHILD, "1")
                    .env("UHLC_MAX_DELTA_MS", stated)
                    .stdin(std::process::Stdio::null())
                    .output()
                    .expect("run the open in a process of its own");
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            assert!(
                output.status.success(),
                "the child under `{stated}` failed:\n{stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            // The test harness prints the child's line after the test's own name on the same
            // line, so the mark is looked for anywhere in a line.
            stdout
                .lines()
                .find_map(|line| {
                    line.split_once("CLOCK-BOUND-OPEN ")
                        .map(|(_, verdict)| verdict)
                })
                .map(str::to_owned)
                .unwrap_or_else(|| panic!("the child under `{stated}` ran no open:\n{stdout}"))
        };
        let refused = under("soon");
        assert!(
            refused.starts_with("refused ")
                && refused.contains("UHLC_MAX_DELTA_MS")
                && refused.contains("soon"),
            "{refused}"
        );
        assert_eq!(
            under(&wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS.to_string()),
            "opened",
            "the control: the build's own bound"
        );
    }

    /// A value of `subscriber-overload` other than the build's default that the build allows:
    /// what a configuration can state and a session be seen to run under.
    ///
    /// This crate builds for hosted targets only, and a hosted build allows every value of a
    /// policy unless `WZ_POLICY_DOMAINS=defaults` narrows it to the default
    /// (`wz_session_core::policy::policy_defaults_only`). The tests that read this value are about
    /// a stated value taking effect, so a build narrowed that way fails them here, by name, rather
    /// than passing them without running their subject.
    fn another_overload() -> &'static str {
        let entry = wz_session_core::policy::POLICIES
            .iter()
            .find(|entry| entry.id() == "subscriber-overload")
            .expect("`subscriber-overload` is a policy of the build");
        let held = entry.value_in(&wz_session_core::policy::SessionPolicy::defaults());
        entry
            .values()
            .iter()
            .find(|value| *value != held && entry.domain().contains(value))
            .expect(
                "a hosted build allows a second value of `subscriber-overload`; \
                 WZ_POLICY_DOMAINS=defaults narrows it, and these tests need it wide",
            )
    }

    /// The peer `peer` makes, with a `zext` member that states `subscriber-overload`.
    fn peer_stating_overload(id: &str, value: &str) -> Config {
        Config::from_json5(&format!(
            r#"{{ id: "{id}", mode: "peer",
                  listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
                  scouting: {{ multicast: {{ enabled: false }} }},
                  zext: {{ policies: {{ "subscriber-overload": "{value}" }} }} }}"#
        ))
        .expect("the member is held beside zenoh's configuration")
    }

    /// The `zext` member of the configuration is what the session runs under, and a configuration
    /// with none runs as zenoh does.
    #[test]
    fn a_session_runs_under_the_policies_its_wz_member_states() {
        let value = another_overload();
        let session = open(peer_stating_overload("c8a1a1", value))
            .wait()
            .expect("the member resolves");
        assert_eq!(
            session.0.engine.session_policy().subscriber_overload().id(),
            value
        );
        #[cfg(feature = "open-policies")]
        assert_eq!(
            session
                .resolved_policies()
                .provenance
                .origin("subscriber-overload"),
            Some(crate::config::Origin::Document)
        );
        let plain = open(peer("c8a1a2")).wait().expect("opens");
        assert_eq!(
            *plain.0.engine.session_policy(),
            wz_session_core::policy::SessionPolicy::of_original(crate::api::config::STANDS_IN_FOR)
        );
    }

    /// A member the build refuses fails the open with every refusal named, and opens nothing.
    #[test]
    fn a_refused_wz_member_fails_the_open_naming_each_refusal() {
        let config = Config::from_json5(
            r#"{ id: "c8a1b1", mode: "peer",
                 listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 scouting: { multicast: { enabled: false } },
                 zext: { profile: "no-such-profile", policies: { "key-set": "ajar" } } }"#,
        )
        .expect("the member is judged at the open, not when it is read");
        let error = open(config).wait().map(|_| ()).unwrap_err().to_string();
        assert!(error.contains("the `zext` member is refused"), "{error}");
        assert!(
            error.contains("names the profile `no-such-profile`"),
            "{error}"
        );
        assert!(error.contains("`key-set` has no value `ajar`"), "{error}");
    }

    /// What the open states over the document wins, and the session says which layer each value
    /// came from.
    #[cfg(feature = "open-policies")]
    #[test]
    fn the_opens_own_statement_wins_over_the_document_and_says_so() {
        use crate::config::Origin;

        let value = another_overload();
        let default = wz_session_core::policy::SessionPolicy::defaults()
            .subscriber_overload()
            .id();
        let mut config = peer_stating_overload("c8a1c1", value);
        config
            .state_policy("subscriber-overload", default)
            .expect("the build's own value");
        let session = open(config).wait().expect("opens");
        let resolved = session.resolved_policies();
        assert_eq!(resolved.policy.subscriber_overload().id(), default);
        assert_eq!(resolved.policy, *session.0.engine.session_policy());
        assert_eq!(
            resolved.provenance.origin("subscriber-overload"),
            Some(Origin::Api)
        );
        assert_eq!(
            resolved.provenance.origin("key-set"),
            Some(Origin::BuildDefault)
        );
    }

    /// The profile the open names is the layer below the document's own policies.
    #[cfg(feature = "open-policies")]
    #[test]
    fn the_profile_the_open_names_is_read_below_the_document() {
        use crate::config::Origin;

        let value = another_overload();
        let mut config = peer_stating_overload("c8a1d1", value);
        config.state_profile("standard").expect(
            "a hosted build allows every value the `standard` profile states (see `another_overload`)",
        );
        let session = open(config).wait().expect("opens");
        let resolved = session.resolved_policies();
        assert_eq!(
            resolved.provenance.origin("subscriber-overload"),
            Some(Origin::Document)
        );
        assert_eq!(
            resolved.provenance.origin("key-set"),
            Some(Origin::Profile("standard"))
        );
    }

    /// A session takes the node's next entity id, and a node with none left refuses the session
    /// rather than hand it `u32::MAX`, which an entity of the node may already hold.
    #[test]
    fn a_session_is_refused_when_its_node_has_no_entity_id_left() {
        assert_eq!(session_entity_id(Some(7)).ok(), Some(7));
        assert_eq!(session_entity_id(Some(u32::MAX)).ok(), Some(u32::MAX));
        assert!(session_entity_id(None).is_err());
    }

    /// Upstream built without `plugins` never reads `plugins_loading` or `plugins`
    /// (`zenoh/src/net/runtime/mod.rs` @ `.unwrap_or_else(|| load_plugins(&config));`, under
    /// `#[cfg(feature = "plugins")]`), so its adminspace test opens a configuration that turns
    /// the lookup on and names a required plugin. This build opens the same configuration.
    #[cfg(not(feature = "plugins"))]
    #[test]
    fn a_build_without_plugins_opens_a_configuration_that_asks_for_them() {
        let mut config = peer("a1b2d7");
        config
            .insert_json5("plugins_loading/enabled", "true")
            .expect("a key");
        config
            .insert_json5("plugins/rest/__required__", "true")
            .expect("a key");
        let session = open(config)
            .wait()
            .expect("the plugin sections do nothing in this build");
        assert!(!session.is_closed());
    }

    /// The document the engine reads carries the plugin sections exactly where the build loads
    /// plugins, and every other section whatever the build.
    #[test]
    fn the_document_carries_the_plugin_sections_only_where_plugins_are_built() {
        let mut config = Config::default();
        config
            .insert_json5("plugins_loading/enabled", "true")
            .expect("a key");
        config
            .insert_json5("plugins/rest/http_port", "\"8080\"")
            .expect("a key");
        config
            .insert_json5("scouting/multicast/enabled", "false")
            .expect("a key");
        let expanded = config.0.clone().expanded();
        let zid = expanded.id();
        let role = open_document::role_of(expanded.mode());
        let document = open_document::document_of(&expanded, role, &zid).expect("a document");
        let built = cfg!(feature = "plugins");
        assert_eq!(
            document.pointer("/plugins_loading/enabled").is_some(),
            built
        );
        assert_eq!(document.pointer("/plugins/rest/http_port").is_some(), built);
        // CONTROL: a section every build reads is carried.
        assert_eq!(
            document.pointer("/scouting/multicast/enabled"),
            Some(&serde_json::Value::Bool(false))
        );
    }

    /// Where a plugin named without a path is looked up is acted on by a build that loads the
    /// plugins of a library, and refused by its name by one that only hosts plugins, which would
    /// look nothing up. Turned red by `SessionReach::plugin_loader` not following the build.
    #[cfg(feature = "plugins")]
    #[test]
    fn the_search_dirs_are_acted_on_where_the_build_loads_libraries() {
        let mut config = peer("a1b2d8");
        config
            .insert_json5("plugins_loading/search_dirs", r#"["/nonexistent/wz"]"#)
            .expect("a key");
        let opened = open(config).wait();
        if cfg!(feature = "plugin-dynamic-loading") {
            assert!(opened.is_ok(), "{:?}", opened.err());
        } else {
            let refused = opened.expect_err("refused").to_string();
            assert!(refused.contains("plugins_loading/search_dirs"), "{refused}");
        }
    }

    /// A node loads the plugins of a library its configuration names as it opens: a required one
    /// that does not load refuses the open in upstream's words, and one that is not required is
    /// left declared. Turned red by an open that does not load them, or that opens past a
    /// required failure.
    #[cfg(feature = "plugin-dynamic-loading")]
    #[test]
    fn a_required_plugin_that_does_not_load_refuses_the_open() {
        let stated = |required: bool| {
            let mut config = peer("a1b2d9");
            config
                .insert_json5(
                    "plugins/absent",
                    &format!(
                        r#"{{ __path__: "/nonexistent/wz-no-plugin.so", __required__: {required} }}"#
                    ),
                )
                .expect("a key");
            config
        };
        let refused = open(stated(true)).wait().expect_err("refused").to_string();
        assert!(
            refused.contains("Plugin load failure")
                && refused.contains("/nonexistent/wz-no-plugin.so"),
            "{refused}"
        );
        let session = open(stated(false)).wait().expect("opens");
        assert!(!session.is_closed());
    }

    #[test]
    fn a_session_without_an_id_in_its_configuration_stands_on_a_fresh_one() {
        let config = Config::from_json5(
            r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 scouting: { multicast: { enabled: false } } }"#,
        )
        .expect("a configuration zenoh reads");
        let first = open(config.clone()).wait().expect("opens");
        let second = open(config).wait().expect("opens");
        assert_ne!(first.zid(), second.zid());
    }

    #[test]
    fn closing_a_session_closes_every_clone_of_it_and_a_second_close_does_nothing() {
        let session = open(peer("a1b2c4")).wait().expect("opens");
        let clone = session.clone();
        assert_eq!(session, clone);
        session.close().wait().expect("closes");
        assert!(session.is_closed() && clone.is_closed());
        session
            .close()
            .wait()
            .expect("closing a closed session is not an error");
    }

    #[test]
    fn two_sessions_are_not_equal_and_a_clone_is() {
        let one = open(peer("a1b2c5")).wait().expect("opens");
        let two = open(peer("a1b2c6")).wait().expect("opens");
        assert_ne!(one, two);
        assert_eq!(one, one.clone());
        // Equality is of the session and not of the id it stands on: a second session that states
        // the same id is another session.
        let same_id = open(peer("a1b2c5")).wait().expect("opens");
        assert_eq!(one.zid(), same_id.zid());
        assert_ne!(one, same_id);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_closes_from_an_async_context() {
        let session = open(peer("a1b2c7")).await.expect("opens");
        session.close().await.expect("closes");
        assert!(session.is_closed());
    }

    #[test]
    fn the_last_handle_dropped_closes_the_session_the_others_hold() {
        let session = open(peer("a1b2c8")).wait().expect("opens");
        let weak = session.downgrade();
        let clone = session.clone();
        drop(session);
        assert!(!weak.0.is_closed(), "a handle is still held");
        drop(clone);
        assert!(weak.0.is_closed(), "the last handle closed it");
    }

    #[cfg(feature = "internal")]
    #[test]
    fn the_clock_a_session_lends_is_the_one_its_timestamps_come_from() {
        let stamping = Config::from_json5(
            r#"{ id: "a1b2d2", mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 scouting: { multicast: { enabled: false } }, timestamping: { enabled: true } }"#,
        )
        .expect("a configuration zenoh reads");
        let session = open(stamping).wait().expect("opens");
        let hlc = session
            .hlc()
            .expect("a node that timestamps lends its clock");
        // One clock: the session's stamps and the lent clock's interleave strictly.
        let before = session.new_timestamp();
        let lent = hlc.new_timestamp();
        let after = session.new_timestamp();
        assert!(before < lent && lent < after, "{before} {lent} {after}");
        assert_eq!(hlc.get_id(), before.get_id());
        assert_eq!(lent.get_id(), before.get_id());
        let other = uhlc::ID::try_from(&[7u8][..]).expect("an id");
        // A remote stamp within the bound is taken, and the next stamp is above it.
        let near = uhlc::Timestamp::new(*after.get_time() + 1_000_000u64, other);
        assert!(hlc.update_with_timestamp(&near).is_ok());
        assert!(hlc.new_timestamp() > near);
        // One past the bound is refused, and moves nothing.
        let far = uhlc::Timestamp::new(*after.get_time() + hlc.get_delta().as_u64() * 4, other);
        assert!(hlc.update_with_timestamp(&far).is_err());
        assert!(hlc.new_timestamp() < far);
        assert!(session.new_timestamp() < far);
    }

    #[cfg(feature = "internal")]
    #[test]
    fn a_node_whose_role_does_not_timestamp_lends_no_clock() {
        let session = open(peer("a1b2d3")).wait().expect("opens");
        assert!(session.hlc().is_none());
    }

    #[test]
    fn a_weak_reference_dereferences_to_its_session_and_is_no_handle_of_it() {
        let session = open(peer("a1b2d1")).wait().expect("opens");
        let weak = session.downgrade();
        let copy = weak.clone();
        assert_eq!(*copy, session);
        assert_eq!(weak, session);
        drop(weak);
        drop(copy);
        // A reference that is dropped is no handle that was released: the session stays open.
        assert!(!session.is_closed());
        let weak = session.downgrade();
        drop(session);
        // The session's own method, reached through the dereference, sees the close.
        assert!(weak.is_closed(), "the last handle closed it");
    }

    #[test]
    fn the_anchor_of_a_session_declares_and_undeclares_a_prefix_until_it_is_closed() {
        let session = open(peer("a1b2c9")).wait().expect("opens");
        let anchor = session.anchor();
        let hold = |what: &str| {
            anchor
                .declare_prefix("demo/prefix", false)
                .expect(what)
                .expect("and gives an id")
        };
        let first = hold("an open session declares");
        // The same prefix is held again, under the same id, and once more for after the close.
        let second = hold("held again");
        let third = hold("held a third time");
        assert_eq!(
            (second.expr_id, second.row),
            (first.expr_id, first.row),
            "the same declaration, in the same row"
        );
        assert_eq!(third.expr_id, first.expr_id);
        anchor.undeclare_prefix(first).expect("one hold released");
        anchor.undeclare_prefix(second).expect("another released");
        session.close().wait().expect("closes");
        assert!(anchor.declare_prefix("demo/prefix", false).is_err());
        assert!(anchor.undeclare_prefix(third).is_err());
    }

    #[test]
    fn a_client_with_nothing_to_dial_and_no_scouting_is_refused_in_upstreams_words() {
        let config = Config::from_json5(
            r#"{ mode: "client", scouting: { multicast: { enabled: false } } }"#,
        )
        .expect("a configuration zenoh reads");
        let error = open(config).wait().expect_err("nothing to dial");
        // The text is upstream's; the position it is reported at is each crate's own.
        assert!(
            error
                .to_string()
                .starts_with("No peer specified and multicast scouting deactivated!"),
            "{error}"
        );
    }

    /// Decision D6: every key of the default configuration is in a state, so a key that a bump of
    /// the pinned upstream adds fails here until it is given one.
    #[test]
    fn every_key_of_the_default_configuration_has_a_state() {
        #[cfg(feature = "engine-coop")]
        every_key_has_a_state::<wz_capi_coop::open_plan::CoopBuild>(coop_engine::SESSION_REACH);
    }

    /// [`every_key_of_the_default_configuration_has_a_state`] for the engine `E`, whose session
    /// applies `reach` itself.
    fn every_key_has_a_state<E: wz_open_plan::open_plan::EngineBuild>(
        reach: wz_open_plan::open_plan::SessionReach,
    ) {
        use wz_open_plan::open_plan::{is_section_of_keys_with_a_state, key_state, KeyState};

        let all: Vec<String> = Config::default().0.keys().collect();
        // The configuration lists its sections beside its leaves; a section has no state of its
        // own, its leaves do.
        let keys: Vec<String> = all
            .iter()
            .filter(|key| {
                !all.iter()
                    .any(|other| other.starts_with(&format!("{key}/")))
            })
            .cloned()
            .collect();
        assert!(keys.len() > 100, "{} keys", keys.len());
        let state = |key: &str| key_state::<E>(key, reach);
        let stateless: Vec<&String> = keys
            .iter()
            .filter(|key| state(key.as_str()).is_none() && !is_section_of_keys_with_a_state(key))
            .collect();
        assert!(stateless.is_empty(), "keys with no state: {stateless:#?}");
        let count = |wanted| {
            keys.iter()
                .filter(|key| state(key.as_str()) == Some(wanted))
                .count()
        };
        // The three states are all in use: a table whose refused state is empty refuses nothing.
        assert!(count(KeyState::Mapped) > 0);
        assert!(count(KeyState::Inert) > 0);
        assert!(count(KeyState::Unmapped) > 0);
    }

    /// `qos/publication` on this crate: every case the surfaces of the key are held to (the C ABI
    /// runs the same ones), through a publisher declared with nothing of its own. A setting the case
    /// leaves unset is the builder's own.
    #[test]
    fn a_publisher_is_given_what_its_key_is_configured_with() {
        use wz_open_plan::session_defaults::PUBLICATION_QOS_CASES;
        use wz_session_core::qos::{CongestionControl as Wire, Priority as Band};

        let band = |band: Band| band as u8;
        let congestion = |wire: Wire| match wire {
            Wire::Drop => CongestionControl::Drop,
            Wire::Block => CongestionControl::Block,
            #[cfg(feature = "unstable")]
            Wire::BlockFirst => CongestionControl::BlockFirst,
            #[cfg(not(feature = "unstable"))]
            Wire::BlockFirst => unreachable!("no case states it"),
        };
        for case in PUBLICATION_QOS_CASES {
            if case.unstable && !cfg!(feature = "unstable") {
                continue;
            }
            let label = format!("{} on {}", case.rules, case.key);
            let session = open(peer_with("qos/publication", case.rules))
                .wait()
                .unwrap_or_else(|error| panic!("{label}: {error}"));
            let publisher = session
                .declare_publisher(case.key)
                .wait()
                .unwrap_or_else(|error| panic!("{label}: {error}"));
            let expected = &case.expected;
            assert_eq!(
                publisher.priority as u8,
                expected.priority.map_or(Priority::DEFAULT as u8, band),
                "{label}"
            );
            assert_eq!(
                publisher.congestion_control,
                expected
                    .congestion_control
                    .map_or(CongestionControl::DEFAULT, congestion),
                "{label}"
            );
            assert_eq!(
                publisher.is_express,
                expected.express.unwrap_or(false),
                "{label}"
            );
            #[cfg(feature = "unstable")]
            {
                use wz_session_core::locality::Locality as Reach;
                use wz_session_core::reliability::Reliability as Kind;
                assert_eq!(
                    publisher.reliability,
                    match expected.reliability {
                        Some(Kind::BestEffort) => Reliability::BestEffort,
                        Some(Kind::Reliable) | None => Reliability::Reliable,
                    },
                    "{label}"
                );
                assert_eq!(
                    publisher.destination,
                    match expected.allowed_destination {
                        Some(Reach::SessionLocal) => Locality::SessionLocal,
                        Some(Reach::Remote) => Locality::Remote,
                        Some(Reach::Any) | None => Locality::Any,
                    },
                    "{label}"
                );
            }
            drop(publisher);
            session.close().wait().expect("closes");
        }
    }

    /// A configuration with `key` set to the json5 `value` and a peer that listens on the loopback.
    fn peer_with(key: &str, value: &str) -> Config {
        let mut config = peer("a1b2ca");
        config.insert_json5(key, value).expect("a key zenoh reads");
        config
    }

    #[test]
    fn a_key_the_engine_does_not_act_on_is_refused_by_its_name_unless_it_is_the_default() {
        // `transport/link/tx/threads` is upstream's and this engine does not read it: stating
        // another value asks for what will not happen. (The key is one the engine does not act
        // on; the example moves to the next one when the engine comes to act on this one, as it
        // did for `accept_timeout` and `open_timeout`.)
        let error = open(peer_with("transport/link/tx/threads", "1234"))
            .wait()
            .expect_err("an unmapped key with a value of its own");
        let text = error.to_string();
        assert!(
            text.contains("`transport/link/tx/threads` = 1234"),
            "{text}"
        );
        // CONTROL: the same key at its default is no instruction, and the session opens.
        let default = Config::default()
            .get_json("transport/link/tx/threads")
            .expect("a default");
        open(peer_with("transport/link/tx/threads", &default))
            .wait()
            .expect("the default of an unmapped key opens");
    }

    /// A peer that names its region opens (a key of upstream's regions tests).
    #[test]
    fn a_peer_that_names_its_region_opens() {
        open(peer_with("region_name", r#""main""#))
            .wait()
            .expect("a region name");
    }

    /// A client that keeps its south apart and is told no router fits no node (it scouts for the
    /// router it dials, which no node carries), and the registry of faces it would be opened as
    /// has no south to partition: the open is refused by the key, and does not run as a client
    /// that holds a partition it never applies.
    #[test]
    fn a_client_that_partitions_its_south_and_is_told_no_router_is_refused_by_the_key() {
        let client = Config::from_json5(
            r#"{ id: "a1b2cb", mode: "client",
                 gateway: { south: [{filters:[{modes:["peer"]}]}] } }"#,
        )
        .expect("a configuration zenoh reads");
        let refusal = match open(client).wait() {
            Ok(_) => panic!("a partition no node carries opened"),
            Err(refusal) => refusal.to_string(),
        };
        assert!(refusal.contains("gateway/south"), "{refusal}");
    }

    #[test]
    fn a_mapped_key_with_a_value_of_its_own_opens_and_an_inert_one_does_too() {
        // `connect/timeout_ms` is read by the engine (the dial phase).
        open(peer_with("connect/timeout_ms", "500"))
            .wait()
            .expect("a mapped key");
        // `transport/auth/pubkey/key_size` is declared and serialised upstream and read by nothing.
        open(peer_with("transport/auth/pubkey/key_size", "4096"))
            .wait()
            .expect("an inert key");
    }

    /// The shared memory provider of a session: what the configuration decides, and that it is
    /// made when it is first asked for.
    #[cfg(all(feature = "shared-memory", feature = "unstable"))]
    mod shm_provider {
        use std::time::{Duration, Instant};

        use super::*;
        use crate::shm::ShmProviderState;

        #[test]
        fn a_session_with_the_default_configuration_has_a_provider_that_is_there_a_moment_later() {
            let session = open(peer("a1b2e0")).wait().expect("opens");
            let first = session.get_shm_provider();
            assert!(
                matches!(first, ShmProviderState::Initializing(_)),
                "{first:?}"
            );
            assert!(first.into_option().is_none(), "it is not made yet");
            // A provider that could not be made is told apart from one still being made: its pool
            // is `mlock`ed whole, so an `RLIMIT_MEMLOCK` below the pool size refuses it at once.
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match session.get_shm_provider() {
                    ShmProviderState::Ready(_) => break,
                    ShmProviderState::Initializing(_) => {}
                    other => panic!(
                        "the provider could not be made ({other:?}); a memlock limit below the \
                         pool size refuses it"
                    ),
                }
                assert!(Instant::now() < deadline, "the provider was never made");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        #[test]
        fn a_session_that_is_configured_with_no_provider_has_none() {
            for (key, value) in [
                ("transport/shared_memory/enabled", "false"),
                (
                    "transport/shared_memory/transport_optimization/enabled",
                    "false",
                ),
            ] {
                let session = open(peer_with(key, value)).wait().expect("opens");
                let state = session.get_shm_provider();
                assert!(
                    matches!(state, ShmProviderState::Disabled),
                    "{key}: {state:?}"
                );
                assert!(state.wait().is_none());
            }
        }

        #[test]
        fn the_init_mode_is_acted_on_and_not_refused() {
            open(peer_with("transport/shared_memory/mode", "\"init\""))
                .wait()
                .expect("a key the session acts on itself opens");
        }

        #[test]
        fn a_session_opens_with_the_clients_of_the_application() {
            let clients = Arc::new(
                zenoh_shm::api::client_storage::ShmClientStorage::builder()
                    .with_default_client_set()
                    .build(),
            );
            let session = open(peer("a1b2e1"))
                .with_shm_clients(clients)
                .wait()
                .expect("opens");
            assert!(matches!(
                session.get_shm_provider(),
                ShmProviderState::Initializing(_)
            ));
        }
    }

    /// The ids a session sees as routers and as peers, once it sees `expected` of them or after
    /// five seconds.
    fn connected(session: &Session, expected: usize) -> (Vec<String>, Vec<String>) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let info = session.info();
            let mut routers: Vec<String> = info
                .routers_zid()
                .wait()
                .map(|zid| zid.to_string())
                .collect();
            let mut peers: Vec<String> =
                info.peers_zid().wait().map(|zid| zid.to_string()).collect();
            routers.sort();
            peers.sort();
            if routers.len() + peers.len() >= expected || std::time::Instant::now() > deadline {
                return (routers, peers);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// A loopback port that nothing holds and that the kernel never picks for a socket that binds
    /// port 0: below every platform's ephemeral range, so a session of this process that listens on
    /// `tcp/[::]:0` cannot be handed it between the choice and the use. Chosen by trying numbers
    /// from one that depends on the process, and not read back from a socket that is dropped. A
    /// number is handed out once: the tests of a process run side by side, and a port that is free
    /// when one of them tries it is still free for another until the session of the first listens.
    fn unautoselected_port() -> u16 {
        let held = unautoselected_listener();
        held.local_addr().expect("a bound socket's address").port()
    }

    /// The socket that holds such a port, for a test that is the one to hold it: a port let go of and
    /// bound again may be held by another in between.
    fn unautoselected_listener() -> std::net::TcpListener {
        use std::sync::atomic::{AtomicU16, Ordering};

        static HANDED_OUT: AtomicU16 = AtomicU16::new(0);
        let start = 20_000 + (std::process::id() % 8_000) as u16;
        (0..2_000)
            .map(|_| start + HANDED_OUT.fetch_add(1, Ordering::Relaxed) % 2_000)
            .find_map(|port| std::net::TcpListener::bind(("127.0.0.1", port)).ok())
            .expect("a free port below the ephemeral range")
    }

    /// What a listener that holds no dictionary hears of a dialler's puts on `lab/rig/alpha`,
    /// `lab/rig/gamma` and `lab/mark`, in that order, when the dialler's `zext/key-ids` holds a
    /// dictionary that covers the first two and states `form` for the endpoint it dials, and whether
    /// the second key crossed the link as its text: no entry of the dictionary, so no declaration
    /// says it whole. Read once the last key is heard, which the link carries after the two put
    /// before it.
    #[cfg(feature = "shared-key-ids")]
    fn heard_under_key_ids(form: &str) -> (std::collections::BTreeSet<String>, bool) {
        const KEYS: [&str; 3] = ["lab/rig/alpha", "lab/rig/gamma", "lab/mark"];
        let upstream = format!("127.0.0.1:{}", unautoselected_port());
        let (endpoint, crossed) = recording_relay(upstream.clone());
        let listener = open(
            Config::from_json5(&format!(
                r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/{upstream}"] }},
                      scouting: {{ multicast: {{ enabled: false }} }} }}"#
            ))
            .expect("a configuration zenoh reads"),
        )
        .wait()
        .expect("the listening peer opens");
        let heard = Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new()));
        let (told, marked) = std::sync::mpsc::channel();
        let told = std::sync::Mutex::new(told);
        let keeping = heard.clone();
        let subscriber = listener
            .declare_subscriber("lab/**")
            .callback(move |sample| {
                let key = sample.key_expr().as_str().to_owned();
                let last = key == KEYS[2];
                keeping.lock().unwrap().insert(key);
                if last {
                    let _ = told.lock().unwrap().send(());
                }
            })
            .wait()
            .expect("declares");
        let dialler = open(
            Config::from_json5(&format!(
                r#"{{ mode: "peer", listen: {{ endpoints: [] }},
                      connect: {{ endpoints: ["{endpoint}"] }},
                      scouting: {{ multicast: {{ enabled: false }} }},
                      zext: {{ "key-ids": {{
                          dictionary: [ {{ id: 40, key: "lab/rig" }}, {{ id: 41, key: "lab/rig/alpha" }} ],
                          links: [ {{ locator: "{endpoint}", form: "{form}" }} ] }} }} }}"#
            ))
            .expect("a configuration zenoh reads"),
        )
        .wait()
        .expect("the dialling peer opens");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            for key in KEYS {
                dialler.put(key, "x").wait().expect("puts");
            }
            if marked
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_ok()
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{} never heard under {form}",
                KEYS[2]
            );
        }
        subscriber.undeclare().wait().expect("undeclares");
        let whole = crossed
            .lock()
            .unwrap()
            .windows(KEYS[1].len())
            .any(|bytes| bytes == KEYS[1].as_bytes());
        let heard = heard.lock().unwrap().clone();
        (heard, whole)
    }

    /// An endpoint whose one link is carried on to `upstream`, and what its dialler wrote on it, each
    /// byte noted before it is carried.
    #[cfg(feature = "shared-key-ids")]
    fn recording_relay(upstream: String) -> (String, Arc<std::sync::Mutex<Vec<u8>>>) {
        use std::io::{Read, Write};

        let held = unautoselected_listener();
        let endpoint = format!(
            "tcp/{}",
            held.local_addr().expect("a bound socket's address")
        );
        let crossed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let noted = crossed.clone();
        std::thread::spawn(move || {
            let (mut dialler, _) = held.accept().expect("the dialler's link");
            let mut listener = std::net::TcpStream::connect(upstream).expect("the listener's end");
            let mut answers = listener.try_clone().expect("the listener's other half");
            let mut answered = dialler.try_clone().expect("the dialler's other half");
            std::thread::spawn(move || std::io::copy(&mut answers, &mut answered));
            let mut bytes = [0; 4096];
            while let Ok(read @ 1..) = dialler.read(&mut bytes) {
                noted.lock().unwrap().extend_from_slice(&bytes[..read]);
                if listener.write_all(&bytes[..read]).is_err() {
                    break;
                }
            }
            let _ = listener.shutdown(std::net::Shutdown::Both);
        });
        (endpoint, crossed)
    }

    /// All three keys, as the set a listener that heard each holds.
    #[cfg(feature = "shared-key-ids")]
    fn all_three_keys() -> std::collections::BTreeSet<String> {
        ["lab/mark", "lab/rig/alpha", "lab/rig/gamma"]
            .map(str::to_owned)
            .into()
    }

    /// Under `shared` the dialler names the two keys its member's dictionary covers by their ids,
    /// each entry declared to the listener that announced no dictionary, so it hears them, and the
    /// key below an entry crosses the link as an id and the rest of it. Turned red by an open that
    /// does not hand the session the member's key ids, whose links then name every key by its text.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn the_members_key_ids_name_a_covered_key_by_its_id_on_a_shared_link() {
        assert_eq!(
            heard_under_key_ids("shared"),
            (all_three_keys(), false),
            "the covered keys went by their ids"
        );
    }

    /// CONTROL: under `literal` every key goes as its text, which crosses the link whole, so its
    /// absence above is the form's.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn the_members_literal_form_names_every_key_by_its_text() {
        assert_eq!(heard_under_key_ids("literal"), (all_three_keys(), true));
    }

    /// A node with no clock still gives a timestamp: the time of the system with the id of the
    /// session. A node that holds one gives the next of its clock, and no two are the same.
    #[test]
    fn a_new_timestamp_carries_the_id_of_the_session_and_is_not_repeated_by_a_clock() {
        let open_with = |id: &str, timestamping: bool| {
            open(
                Config::from_json5(&format!(
                    r#"{{ id: "{id}", mode: "peer", timestamping: {{ enabled: {timestamping} }},
                          scouting: {{ multicast: {{ enabled: false }} }} }}"#
                ))
                .expect("a configuration zenoh reads"),
            )
            .wait()
            .expect("opens")
        };
        let plain = open_with("a1b2f5", false);
        let before = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        let stamp = plain.new_timestamp();
        assert_eq!(*stamp.get_id(), plain.zid().into());
        let taken = stamp.get_time().to_duration();
        assert!(
            taken >= before && taken < before + Duration::from_secs(5),
            "the time of the system: {taken:?} after {before:?}"
        );

        let clocked = open_with("a1b2f6", true);
        let stamps: Vec<_> = (0..1000).map(|_| clocked.new_timestamp()).collect();
        assert!(stamps.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(stamps.iter().all(|s| *s.get_id() == clocked.zid().into()));
    }

    #[test]
    fn the_info_of_a_session_says_its_id_and_the_peers_it_is_connected_to() {
        let port = unautoselected_port();
        let listener = open(
            Config::from_json5(&format!(
                r#"{{ id: "a1b2d1", mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
                      scouting: {{ multicast: {{ enabled: false }} }} }}"#
            ))
            .expect("a configuration zenoh reads"),
        )
        .wait()
        .expect("opens");
        // A session alone is connected to no one, and its id by `info` is its id.
        assert_eq!(listener.info().zid().wait(), listener.zid());
        assert_eq!(listener.info().routers_zid().wait().count(), 0);
        assert_eq!(listener.info().peers_zid().wait().count(), 0);
        let dialler = open(
            Config::from_json5(&format!(
                r#"{{ id: "a1b2d2", mode: "peer", listen: {{ endpoints: [] }},
                      connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
                      scouting: {{ multicast: {{ enabled: false }} }} }}"#
            ))
            .expect("a configuration zenoh reads"),
        )
        .wait()
        .expect("opens");
        // Each sees the other as a peer, and neither as a router.
        assert_eq!(connected(&dialler, 1), (vec![], vec!["a1b2d1".to_owned()]));
        assert_eq!(connected(&listener, 1), (vec![], vec!["a1b2d2".to_owned()]));
        // A closed session is connected to no one.
        dialler.close().wait().expect("closes");
        assert_eq!(dialler.info().peers_zid().wait().count(), 0);
    }

    /// The keys the engine of `session` holds a declaration of.
    fn declared(session: &Session) -> Vec<String> {
        session
            .0
            .engine
            .keyexpr_declarations()
            .into_iter()
            .map(|(_, key)| key)
            .collect()
    }

    #[test]
    fn a_declared_key_is_held_by_the_engine_until_it_is_dropped() {
        let session = open(peer("a1b2e1")).wait().expect("opens");
        assert!(declared(&session).is_empty());
        let key = session
            .declare_keyexpr("demo/declared")
            .wait()
            .expect("an open session declares");
        assert_eq!(key.as_str(), "demo/declared");
        assert_eq!(declared(&session), ["demo/declared"]);
        drop(key);
        assert!(
            declared(&session).is_empty(),
            "the last hold let go retracts it"
        );
    }

    #[test]
    fn a_declared_key_is_held_once_per_holder_and_retracted_with_the_last() {
        let session = open(peer("a1b2e2")).wait().expect("opens");
        let first = session
            .declare_keyexpr("demo/twice")
            .wait()
            .expect("declares");
        // The second declaration of the same key is the same declaration, held again.
        let second = session
            .declare_keyexpr("demo/twice")
            .wait()
            .expect("declares");
        assert_eq!(declared(&session), ["demo/twice"]);
        drop(first);
        assert_eq!(declared(&session), ["demo/twice"], "one holder is left");
        drop(second);
        assert!(declared(&session).is_empty());
    }

    #[test]
    fn undeclaring_the_only_holder_of_a_key_retracts_it_at_once() {
        let session = open(peer("a1b2e3")).wait().expect("opens");
        let key = session
            .declare_keyexpr("demo/undeclared")
            .wait()
            .expect("declares");
        session.undeclare(key).wait().expect("undeclares");
        assert!(declared(&session).is_empty());
    }

    #[test]
    fn undeclaring_a_key_that_has_a_clone_leaves_the_declaration_to_the_last_clone() {
        // Upstream retracts only when the caller holds the one reference: a clone keeps the
        // declaration, and it goes with the clone.
        let session = open(peer("a1b2e8")).wait().expect("opens");
        let key = session
            .declare_keyexpr("demo/cloned")
            .wait()
            .expect("declares");
        let clone = key.clone();
        session.undeclare(key).wait().expect("undeclares");
        assert_eq!(declared(&session), ["demo/cloned"]);
        drop(clone);
        assert!(declared(&session).is_empty());
    }

    #[test]
    fn a_key_declared_by_another_session_is_refused_by_undeclare() {
        let one = open(peer("a1b2e4")).wait().expect("opens");
        let two = open(peer("a1b2e5")).wait().expect("opens");
        let key = one.declare_keyexpr("demo/other").wait().expect("declares");
        assert!(two.undeclare(key.clone()).wait().is_err());
        assert_eq!(
            declared(&one),
            ["demo/other"],
            "the refusal changed nothing"
        );
        one.undeclare(key)
            .wait()
            .expect("its own session undeclares it");
    }

    #[test]
    fn a_closed_session_declares_nothing() {
        let session = open(peer("a1b2e6")).wait().expect("opens");
        session.close().wait().expect("closes");
        let error = session
            .declare_keyexpr("demo/closed")
            .wait()
            .expect_err("a closed session");
        assert!(error.to_string().starts_with("session closed"), "{error}");
    }

    #[test]
    fn a_key_that_is_not_a_key_expression_is_refused_and_a_wild_one_is_declared() {
        let session = open(peer("a1b2e7")).wait().expect("opens");
        assert!(session.declare_keyexpr("demo//double").wait().is_err());
        let wild = session
            .declare_keyexpr("demo/*/wild")
            .wait()
            .expect("wild is a key");
        assert_eq!(wild.as_str(), "demo/*/wild");
    }

    #[test]
    fn an_endpoint_group_with_a_strategy_is_refused_by_its_key() {
        let config = Config::from_json5(
            r#"{ mode: "client", scouting: { multicast: { enabled: false } },
                 connect: { endpoints: [ { strategy: "oneOf",
                                           locators: ["tcp/127.0.0.1:1"] } ] } }"#,
        )
        .expect("a configuration zenoh reads");
        let error = open(config)
            .wait()
            .expect_err("a strategy has no place here");
        assert!(error.to_string().contains("connect/endpoints"), "{error}");
    }

    /// A publication that states every setting, for the tests of what the engine is asked.
    fn stated_publication(kind: SampleKind) -> Publication<'static> {
        let id = uhlc::ID::try_from(&[0xab_u8, 0xcd][..]).expect("an id");
        Publication {
            key: "demo/stated",
            scope: 0,
            suffix: None,
            payload: ZBytes::from("v"),
            kind,
            encoding: Encoding::APPLICATION_JSON.with_schema("v1"),
            congestion_control: CongestionControl::Block,
            priority: Priority::Background,
            is_express: true,
            destination: Locality::Remote,
            links: ANY_LINKS,
            retry: NO_RETRY,
            atomic: NOT_ATOMIC,
            #[cfg(feature = "link-history-gate")]
            publisher: None,
            #[cfg(feature = "unstable")]
            reliability: Reliability::BestEffort,
            timestamp: Some(uhlc::Timestamp::new(uhlc::NTP64(0x1234_5678_9abc_def0), id)),
            #[cfg(feature = "unstable")]
            source_info: None,
            attachment: Some(ZBytes::from("attached")),
            #[cfg(feature = "unstable")]
            ts_stack: None,
            #[cfg(feature = "unstable")]
            wire_ts_stack: None,
            #[cfg(all(feature = "unstable", feature = "shared-memory", wz_engine))]
            shm_promoter: None,
        }
    }

    /// Each refusal an engine gives a publication is worded for it, naming its key: the size, a
    /// statement the engine does not carry out, named, and an engine built without the Push.
    #[test]
    fn each_refusal_of_a_publication_names_it() {
        use wz_capi_port::{FanoutError, StatementNotHonoured};
        let publication = stated_publication(SampleKind::Put);
        let too_large = port_glue::publish_error(FanoutError::ExceedsCapacity, &publication);
        let too_large = too_large.to_string();
        assert!(too_large.contains("demo/stated"), "{too_large}");
        assert!(too_large.contains("larger than"), "{too_large}");
        let refused = port_glue::publish_error(
            FanoutError::NotHonoured(StatementNotHonoured::AtomicTx),
            &publication,
        );
        let refused = refused.to_string();
        assert!(refused.contains("demo/stated"), "{refused}");
        assert!(refused.contains("nothing was sent"), "{refused}");
        assert!(refused.contains("multi-route-atomic-tx"), "{refused}");
        let no_push = port_glue::publish_error(FanoutError::NoPush, &publication).to_string();
        assert!(no_push.contains("demo/stated"), "{no_push}");
        assert!(no_push.contains("without the Push"), "{no_push}");
    }

    /// A publication whose link was lost answers its caller as sent under
    /// `send-without-link = accept`, as upstream's put is told nothing of a link that failed under
    /// its transports, and as the failure it is under `refuse`, while any other refusal is the error
    /// under either. So is one that another link took. Turned red by `port_glue::publish_answer`
    /// answering `FanoutError::LinkLost` or `FanoutError::LostInPart` alike under both.
    #[test]
    fn a_publication_on_a_lost_link_answers_its_caller_as_the_session_states() {
        use wz_capi_port::FanoutError;
        use wz_session_core::policy::SendWithoutLink::{self, Accept, Refuse};
        let publication = stated_publication(SampleKind::Put);
        let answered =
            |answer, unsent| port_glue::publish_answer(answer, unsent, &publication).is_ok();
        for lost in [FanoutError::LinkLost, FanoutError::LostInPart] {
            assert!(answered(Err(lost), Accept), "{lost:?}");
            assert_eq!(
                answered(Err(lost), Refuse),
                !SendWithoutLink::MAY_REFUSE_UNLINKED,
                "{lost:?}: a build whose domain leaves `refuse` out has no such session"
            );
        }
        for unsent in [Accept, Refuse] {
            assert!(
                answered(Err(FanoutError::RetrySpent), unsent),
                "a retry no link had room for is a congestion drop, which upstream's put does not \
                 tell"
            );
            assert!(answered(Ok(0), unsent));
            assert!(
                !answered(Err(FanoutError::ExceedsCapacity), unsent),
                "CONTROL: a refusal is still told"
            );
        }
    }

    #[test]
    fn a_publication_asks_the_engine_for_each_setting_it_states() {
        use wz_session_core::{
            locality::Locality as EngineLocality,
            qos::{CongestionControl as EngineCongestion, Priority as EnginePriority},
            sample::{QosLevel, SampleKind as EngineSampleKind},
        };

        let publication = stated_publication(SampleKind::Put);
        let attachment = port_glue::attachment_bytes(&publication);
        let options = port_glue::publish_options(&publication, attachment.as_deref());
        assert_eq!(options.allowed_destination, EngineLocality::Remote);
        assert_eq!(
            options.qos,
            Some(
                QosLevel::DEFAULT
                    .with_priority(EnginePriority::Background)
                    .with_congestion(EngineCongestion::Block)
                    .with_express(true)
            )
        );
        let carried = options
            .encoding
            .expect("an encoding that is not the default");
        let encoding = carried.view();
        let stated: zenoh_protocol::core::Encoding =
            Encoding::APPLICATION_JSON.with_schema("v1").into();
        assert_eq!(encoding.packed_id, (u32::from(stated.id) << 1) | 1);
        assert_eq!(encoding.schema, Some(&b"v1"[..]));
        let stamp = options.timestamp.expect("the time that was stated");
        assert_eq!(stamp.time, 0x1234_5678_9abc_def0);
        assert_eq!(
            stamp.zid,
            vec![0xab, 0xcd],
            "the id as many bytes as it has"
        );
        assert_eq!(options.attachment, Some(&b"attached"[..]));
        assert_eq!(options.kind, EngineSampleKind::Put);
    }

    #[test]
    fn a_publication_that_states_no_encoding_or_time_leaves_both_to_the_engine() {
        let mut publication = stated_publication(SampleKind::Put);
        publication.encoding = Encoding::default();
        publication.timestamp = None;
        publication.attachment = None;
        let options = port_glue::publish_options(&publication, None);
        assert!(
            options.encoding.is_none(),
            "the default is the absence of one"
        );
        assert!(
            options.timestamp.is_none(),
            "the engine stamps it, or does not"
        );
        assert!(options.attachment.is_none());
    }

    #[test]
    fn a_delete_carries_no_encoding() {
        let options = port_glue::publish_options(&stated_publication(SampleKind::Delete), None);
        assert!(options.encoding.is_none());
        assert_eq!(options.kind, wz_session_core::sample::SampleKind::Del);
    }

    /// Whether this build's `entity-link-restriction` policy lets an entity state a set of links.
    fn links_policy_on() -> bool {
        wz_session_core::policy::SessionPolicy::from_build().entity_link_restriction()
    }

    /// A set that names two links.
    fn some_links() -> Links {
        Links::only([1, 3]).expect("two slots")
    }

    /// The answer to a call that stated `some_links()`: taken when the build's policy is on, and
    /// refused in the policy's own words when it is off.
    fn assert_policy_decides<T>(what: &str, result: ZResult<T>) {
        match result {
            Ok(_) => assert!(
                links_policy_on(),
                "{what}: a build without the policy took a set of links"
            ),
            Err(error) => {
                assert!(
                    !links_policy_on(),
                    "{what}: refused with the policy on: {error}"
                );
                let text = error.to_string();
                assert!(
                    text.contains("policy entity-link-restriction is off"),
                    "{what}: {text}"
                );
            }
        }
    }

    #[test]
    fn a_publication_asks_the_engine_for_the_links_it_states() {
        let mut publication = stated_publication(SampleKind::Put);
        assert_eq!(
            port_glue::publish_options(&publication, None).links,
            Links::Any
        );
        publication.links = some_links();
        assert_eq!(
            port_glue::publish_options(&publication, None).links,
            some_links()
        );
    }

    #[test]
    fn a_builder_states_no_links_until_it_is_told() {
        let session = open(peer("a1b2a1")).wait().expect("opens");
        assert_eq!(session.declare_subscriber("demo/links/a").links, Links::Any);
        assert_eq!(session.declare_queryable("demo/links/a").links, Links::Any);
        assert_eq!(
            session.declare_publisher("demo/links/a").terms.links,
            Links::Any
        );
        assert_eq!(session.declare_querier("demo/links/a").links, Links::Any);
        assert_eq!(session.get("demo/links/a").links, Links::Any);
        assert_eq!(session.liveliness().get("demo/links/a").links, Links::Any);
        assert_eq!(
            session.liveliness().declare_token("demo/links/a").links,
            Links::Any
        );
        assert_eq!(
            session
                .liveliness()
                .declare_subscriber("demo/links/a")
                .links,
            Links::Any
        );
        assert_eq!(
            session.put("demo/links/a", "v").publisher.terms.links,
            Links::Any
        );
        assert_eq!(
            session.delete("demo/links/a").publisher.terms.links,
            Links::Any
        );
    }

    #[test]
    fn an_entity_that_states_no_links_is_not_touched_by_the_policy() {
        let session = open(peer("a1b2a2")).wait().expect("opens");
        let _subscriber = session
            .declare_subscriber("demo/links/b")
            .wait()
            .expect("declares");
        let _queryable = session
            .declare_queryable("demo/links/b")
            .wait()
            .expect("declares");
        let publisher = session
            .declare_publisher("demo/links/b")
            .wait()
            .expect("declares");
        let querier = session
            .declare_querier("demo/links/b")
            .wait()
            .expect("declares");
        let _token = session
            .liveliness()
            .declare_token("demo/links/b")
            .wait()
            .expect("declares");
        let _live = session
            .liveliness()
            .declare_subscriber("demo/links/b")
            .wait()
            .expect("declares");
        publisher.put("v").wait().expect("puts");
        publisher.delete().wait().expect("deletes");
        querier.get().wait().expect("asks");
        session.put("demo/links/b", "v").wait().expect("puts");
        session.delete("demo/links/b").wait().expect("deletes");
        session.get("demo/links/b").wait().expect("asks");
    }

    #[test]
    fn an_entity_limited_to_some_links_is_declared_only_when_the_policy_is_on() {
        let session = open(peer("a1b2a3")).wait().expect("opens");
        let mut subscriber = session.declare_subscriber("demo/links/c");
        subscriber.links = some_links();
        assert_policy_decides("subscriber", subscriber.wait());
        let mut queryable = session.declare_queryable("demo/links/c");
        queryable.links = some_links();
        assert_policy_decides("queryable", queryable.wait());
        let mut publisher = session.declare_publisher("demo/links/c");
        publisher.terms.links = some_links();
        assert_policy_decides("publisher", publisher.wait());
        let mut querier = session.declare_querier("demo/links/c");
        querier.links = some_links();
        assert_policy_decides("querier", querier.wait());
    }

    #[test]
    fn a_put_a_delete_and_a_get_limited_to_some_links_are_made_only_when_the_policy_is_on() {
        let session = open(peer("a1b2a4")).wait().expect("opens");
        let mut put = session.put("demo/links/d", "v");
        put.publisher.terms.links = some_links();
        assert_policy_decides("put", put.wait());
        let mut delete = session.delete("demo/links/d");
        delete.publisher.terms.links = some_links();
        assert_policy_decides("delete", delete.wait());
        let mut get = session.get("demo/links/d");
        get.links = some_links();
        assert_policy_decides("get", get.wait());
    }

    #[test]
    fn a_publisher_and_a_querier_make_every_operation_with_the_links_they_were_declared_with() {
        let session = open(peer("a1b2a5")).wait().expect("opens");
        let mut publisher = session
            .declare_publisher("demo/links/e")
            .wait()
            .expect("declares");
        publisher.terms.links = some_links();
        assert_policy_decides("publisher put", publisher.put("v").wait());
        assert_policy_decides("publisher delete", publisher.delete().wait());
        let mut querier = session
            .declare_querier("demo/links/e")
            .wait()
            .expect("declares");
        querier.links = some_links();
        assert_policy_decides("querier get", querier.get().wait());
    }

    #[test]
    fn a_refused_set_of_links_declares_nothing() {
        let session = open(peer("a1b2a6")).wait().expect("opens");
        let before = session.0.subscriptions().len();
        let mut subscriber = session.declare_subscriber("demo/links/f");
        subscriber.links = some_links();
        let result = subscriber.wait();
        assert_eq!(
            session.0.subscriptions().len(),
            before + usize::from(result.is_ok()),
            "the session holds the subscription of a declaration that was taken, and no other"
        );
    }

    #[cfg(feature = "link-restriction")]
    #[test]
    fn allowed_links_states_the_set_on_each_builder() {
        let session = open(peer("a1b2a8")).wait().expect("opens");
        let links = some_links();
        assert_eq!(
            session
                .declare_subscriber("demo/links/h")
                .allowed_links(links)
                .links,
            links
        );
        assert_eq!(
            session
                .declare_queryable("demo/links/h")
                .allowed_links(links)
                .links,
            links
        );
        assert_eq!(
            session
                .declare_publisher("demo/links/h")
                .allowed_links(links)
                .terms
                .links,
            links
        );
        assert_eq!(
            session
                .declare_querier("demo/links/h")
                .allowed_links(links)
                .links,
            links
        );
        assert_eq!(
            session.get("demo/links/h").allowed_links(links).links,
            links
        );
        assert_eq!(
            session
                .liveliness()
                .declare_token("demo/links/h")
                .allowed_links(links)
                .links,
            links
        );
        assert_eq!(
            session
                .liveliness()
                .declare_subscriber("demo/links/h")
                .allowed_links(links)
                .links,
            links
        );
        assert_eq!(
            session
                .liveliness()
                .get("demo/links/h")
                .allowed_links(links)
                .links,
            links
        );
        assert_eq!(
            session
                .put("demo/links/h", "v")
                .allowed_links(links)
                .publisher
                .terms
                .links,
            links
        );
        assert_eq!(
            session
                .delete("demo/links/h")
                .allowed_links(links)
                .publisher
                .terms
                .links,
            links
        );
    }

    #[cfg(feature = "link-restriction")]
    #[test]
    fn a_set_stated_with_allowed_links_is_refused_by_a_build_without_the_policy() {
        let session = open(peer("a1b2a9")).wait().expect("opens");
        let links = some_links();
        assert_policy_decides(
            "subscriber",
            session
                .declare_subscriber("demo/links/i")
                .allowed_links(links)
                .wait(),
        );
        assert_policy_decides(
            "put",
            session.put("demo/links/i", "v").allowed_links(links).wait(),
        );
        assert_policy_decides(
            "get",
            session.get("demo/links/i").allowed_links(links).wait(),
        );
        assert_policy_decides(
            "liveliness token",
            session
                .liveliness()
                .declare_token("demo/links/i")
                .allowed_links(links)
                .wait(),
        );
        assert_policy_decides(
            "liveliness subscriber",
            session
                .liveliness()
                .declare_subscriber("demo/links/i")
                .allowed_links(links)
                .wait(),
        );
        assert_policy_decides(
            "liveliness get",
            session
                .liveliness()
                .get("demo/links/i")
                .allowed_links(links)
                .wait(),
        );
    }

    /// Whether this build's `targeted-query` policy lets a query name a node.
    fn target_policy_on() -> bool {
        wz_session_core::policy::SessionPolicy::from_build().targeted_query()
    }

    /// Whether this build's `publisher-admission-retry` policy lets a publish state a retry.
    fn retry_policy_on() -> bool {
        wz_session_core::policy::SessionPolicy::from_build().publisher_admission_retry()
    }

    /// Whether this build's `multi-route-atomic-tx` policy lets a publish state all-or-none.
    fn atomic_policy_on() -> bool {
        wz_session_core::policy::SessionPolicy::from_build().multi_route_atomic_tx()
    }

    /// A node to address a query to.
    fn some_peer() -> ZenohId {
        ZenohId::from_str("c7d1a1").expect("an id")
    }

    /// A retry the policy accepts.
    fn some_retry() -> wz_session_core::admission_retry::AdmissionRetry {
        wz_session_core::admission_retry::AdmissionRetry::new(2, 5_000).expect("a retry")
    }

    /// The answer to a call that stated what the policy `policy` governs: taken when the policy
    /// is `on`, and refused in the policy's own words when it is off.
    fn assert_word_policy_decides<T>(on: bool, policy: &str, what: &str, result: ZResult<T>) {
        match result {
            Ok(_) => assert!(on, "{what}: a build without {policy} took what it states"),
            Err(error) => {
                assert!(!on, "{what}: refused with {policy} on: {error}");
                let text = error.to_string();
                assert!(
                    text.contains(&format!("policy {policy} is off")),
                    "{what}: {text}"
                );
            }
        }
    }

    /// [`assert_word_policy_decides`] for a call that named `some_peer()`.
    fn assert_target_decides<T>(what: &str, result: ZResult<T>) {
        assert_word_policy_decides(target_policy_on(), "targeted-query", what, result);
    }

    /// [`assert_word_policy_decides`] for a call that stated `some_retry()`.
    fn assert_retry_decides<T>(what: &str, result: ZResult<T>) {
        assert_word_policy_decides(retry_policy_on(), "publisher-admission-retry", what, result);
    }

    /// [`assert_word_policy_decides`] for a call that stated all-or-none.
    fn assert_atomic_decides<T>(what: &str, result: ZResult<T>) {
        assert_word_policy_decides(atomic_policy_on(), "multi-route-atomic-tx", what, result);
    }

    #[test]
    fn a_publication_asks_the_engine_for_the_all_or_none_form_it_states() {
        let mut publication = stated_publication(SampleKind::Put);
        assert!(!port_glue::publish_options(&publication, None).atomic_tx);
        publication.atomic = true;
        assert!(port_glue::publish_options(&publication, None).atomic_tx);
        publication.kind = SampleKind::Delete;
        assert!(
            port_glue::publish_options(&publication, None).atomic_tx,
            "a delete states all-or-none as a put does"
        );
    }

    #[test]
    fn a_publication_stating_a_retry_and_all_or_none_passes_both_to_the_engine() {
        let mut publication = stated_publication(SampleKind::Put);
        publication.retry = Some(some_retry());
        publication.atomic = true;
        let options = port_glue::publish_options(&publication, None);
        assert_eq!(options.admission_retry, Some(some_retry()));
        assert!(options.atomic_tx);
        // Each is read on its own: stating one does not state the other.
        publication.atomic = false;
        let options = port_glue::publish_options(&publication, None);
        assert_eq!(options.admission_retry, Some(some_retry()));
        assert!(!options.atomic_tx);
        publication.atomic = true;
        publication.retry = NO_RETRY;
        let options = port_glue::publish_options(&publication, None);
        assert_eq!(options.admission_retry, None);
        assert!(options.atomic_tx);
    }

    #[test]
    fn a_publication_asks_the_engine_for_the_retry_it_states() {
        let mut publication = stated_publication(SampleKind::Put);
        assert_eq!(
            port_glue::publish_options(&publication, None).admission_retry,
            None
        );
        publication.retry = Some(some_retry());
        assert_eq!(
            port_glue::publish_options(&publication, None).admission_retry,
            Some(some_retry())
        );
        publication.kind = SampleKind::Delete;
        assert_eq!(
            port_glue::publish_options(&publication, None).admission_retry,
            Some(some_retry()),
            "a delete states a retry as a put does"
        );
    }

    #[test]
    fn a_query_asks_the_engine_for_the_node_it_names() {
        use wz_session_core::query_options::QueryOptions;

        let unaddressed = query_glue::with_peer(QueryOptions::get(), NO_PEER);
        assert_eq!(unaddressed.target_peer, None);
        let addressed = query_glue::with_peer(QueryOptions::get(), Some(some_peer()));
        let bytes = addressed.target_peer.expect("the node that was named");
        assert_eq!(bytes.len(), 3, "the identity as many bytes as it has");
        assert_eq!(ZenohId::try_from(bytes.as_slice()).ok(), Some(some_peer()));
    }

    #[test]
    fn a_builder_states_no_peer_and_no_retry_until_it_is_told() {
        let session = open(peer("c7d1b1")).wait().expect("opens");
        assert_eq!(session.get("demo/reach/a").peer, None);
        assert_eq!(session.declare_querier("demo/reach/a").peer, None);
        assert_eq!(session.declare_publisher("demo/reach/a").terms.retry, None);
        assert_eq!(session.put("demo/reach/a", "v").publisher.terms.retry, None);
        assert_eq!(session.delete("demo/reach/a").publisher.terms.retry, None);
    }

    #[test]
    fn a_builder_states_no_all_or_none_until_it_is_told() {
        let session = open(peer("c7d1c1")).wait().expect("opens");
        assert!(!session.declare_publisher("demo/reach/a2").terms.atomic);
        assert!(!session.put("demo/reach/a2", "v").publisher.terms.atomic);
        assert!(!session.delete("demo/reach/a2").publisher.terms.atomic);
    }

    /// The snapshot of a session opened with no document: zenoh's own values, which is what
    /// `open` resolves until a run-time document is read.
    fn build_policy() -> Policy {
        wz_session_core::policy::SessionPolicy::of_original(crate::api::config::STANDS_IN_FOR)
    }

    #[test]
    fn nothing_stated_is_admitted_whatever_the_policy() {
        assert!(admit_target(NO_PEER, &build_policy()).is_ok());
        assert!(admit_retry(NO_RETRY, &build_policy()).is_ok());
        assert!(admit_atomic(NOT_ATOMIC, &build_policy()).is_ok());
        assert!(admit_links(ANY_LINKS, &build_policy()).is_ok());
    }

    #[test]
    fn all_or_none_stated_is_admitted_only_when_the_policy_is_on() {
        assert_atomic_decides("admit_atomic", admit_atomic(true, &build_policy()));
    }

    /// What an entity states is admitted by the snapshot of the session it is declared on, not by
    /// the build: each policy is selected on and off in a snapshot of its own, and the statement
    /// is taken under the one and refused, in the policy's words, under the other.
    #[test]
    fn a_statement_is_admitted_by_the_snapshot_of_its_session() {
        use wz_session_core::{
            policy::{
                EntityLinkRestriction, MultiRouteAtomicTx, PublisherAdmissionRetry, TargetedQuery,
            },
            policy_binding::PolicyValue,
        };
        fn refused_by(result: ZResult<()>, policy: &str) -> bool {
            result.is_err_and(|error| {
                error
                    .to_string()
                    .contains(&format!("policy {policy} is off"))
            })
        }
        if !EntityLinkRestriction::DOMAIN.is_singleton() {
            let (mut on, mut off) = (build_policy(), build_policy());
            on.select_entity_link_restriction(EntityLinkRestriction::On)
                .expect("the domain holds both values");
            off.select_entity_link_restriction(EntityLinkRestriction::Off)
                .expect("the domain holds both values");
            assert!(admit_links(some_links(), &on).is_ok());
            assert!(refused_by(
                admit_links(some_links(), &off),
                "entity-link-restriction"
            ));
        }
        if !TargetedQuery::DOMAIN.is_singleton() {
            let (mut on, mut off) = (build_policy(), build_policy());
            on.select_targeted_query(TargetedQuery::On)
                .expect("the domain holds both values");
            off.select_targeted_query(TargetedQuery::Off)
                .expect("the domain holds both values");
            assert!(admit_target(Some(some_peer()), &on).is_ok());
            assert!(refused_by(
                admit_target(Some(some_peer()), &off),
                "targeted-query"
            ));
        }
        if !PublisherAdmissionRetry::DOMAIN.is_singleton() {
            let (mut on, mut off) = (build_policy(), build_policy());
            on.select_publisher_admission_retry(PublisherAdmissionRetry::On)
                .expect("the domain holds both values");
            off.select_publisher_admission_retry(PublisherAdmissionRetry::Off)
                .expect("the domain holds both values");
            assert!(admit_retry(Some(some_retry()), &on).is_ok());
            assert!(refused_by(
                admit_retry(Some(some_retry()), &off),
                "publisher-admission-retry"
            ));
        }
        if !MultiRouteAtomicTx::DOMAIN.is_singleton() {
            let (mut on, mut off) = (build_policy(), build_policy());
            on.select_multi_route_atomic_tx(MultiRouteAtomicTx::On)
                .expect("the domain holds both values");
            off.select_multi_route_atomic_tx(MultiRouteAtomicTx::Off)
                .expect("the domain holds both values");
            assert!(admit_atomic(true, &on).is_ok());
            assert!(refused_by(
                admit_atomic(true, &off),
                "multi-route-atomic-tx"
            ));
        }
    }

    #[test]
    fn a_publish_stating_all_or_none_is_made_only_when_the_policy_is_on() {
        let session = open(peer("c7d1c2")).wait().expect("opens");
        let mut put = session.put("demo/reach/k", "v");
        put.publisher.terms.atomic = true;
        assert_atomic_decides("put", put.wait());
        let mut delete = session.delete("demo/reach/k");
        delete.publisher.terms.atomic = true;
        assert_atomic_decides("delete", delete.wait());
        let mut publisher = session.declare_publisher("demo/reach/k");
        publisher.terms.atomic = true;
        assert_atomic_decides("publisher", publisher.wait());
    }

    #[test]
    fn a_publisher_makes_every_operation_with_the_all_or_none_it_was_declared_with() {
        let session = open(peer("c7d1c3")).wait().expect("opens");
        let mut publisher = session
            .declare_publisher("demo/reach/l")
            .wait()
            .expect("declares");
        publisher.terms.atomic = true;
        assert_atomic_decides("publisher put", publisher.put("v").wait());
        assert_atomic_decides("publisher delete", publisher.delete().wait());
    }

    #[test]
    fn a_publish_stating_a_retry_and_all_or_none_names_the_policy_that_is_off() {
        let session = open(peer("c7d1c4")).wait().expect("opens");
        let mut put = session.put("demo/reach/m", "v");
        put.publisher.terms.retry = Some(some_retry());
        put.publisher.terms.atomic = true;
        let both_on = retry_policy_on() && atomic_policy_on();
        match put.wait() {
            Ok(()) => assert!(both_on, "a build without a policy took what it states"),
            Err(error) => {
                assert!(!both_on, "refused with both policies on: {error}");
                let text = error.to_string();
                assert!(
                    text.contains("policy publisher-admission-retry is off")
                        || text.contains("policy multi-route-atomic-tx is off"),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn a_node_named_is_admitted_only_when_the_policy_is_on() {
        assert_target_decides(
            "admit_target",
            admit_target(Some(some_peer()), &build_policy()),
        );
    }

    #[test]
    fn a_retry_stated_is_admitted_only_when_the_policy_is_on() {
        assert_retry_decides(
            "admit_retry",
            admit_retry(Some(some_retry()), &build_policy()),
        );
        // One that waits no time gives the processor up between its passes: a retry like another.
        let at_once = wz_session_core::admission_retry::AdmissionRetry::new(1, 0).ok();
        assert_retry_decides(
            "admit_retry of no delay",
            admit_retry(at_once, &build_policy()),
        );
    }

    #[test]
    fn a_query_naming_a_node_is_made_only_when_the_policy_is_on() {
        let session = open(peer("c7d1b2")).wait().expect("opens");
        let mut get = session.get("demo/reach/b");
        get.peer = Some(some_peer());
        assert_target_decides("get", get.wait());
        let mut querier = session.declare_querier("demo/reach/b");
        querier.peer = Some(some_peer());
        assert_target_decides("querier", querier.wait());
    }

    #[test]
    fn a_querier_makes_every_query_with_the_node_it_was_declared_with() {
        let session = open(peer("c7d1b3")).wait().expect("opens");
        let mut querier = session
            .declare_querier("demo/reach/c")
            .wait()
            .expect("declares");
        querier.peer = Some(some_peer());
        assert_target_decides("querier get", querier.get().wait());
    }

    #[test]
    fn a_publish_stating_a_retry_is_made_only_when_the_policy_is_on() {
        let session = open(peer("c7d1b4")).wait().expect("opens");
        let mut put = session.put("demo/reach/d", "v");
        put.publisher.terms.retry = Some(some_retry());
        assert_retry_decides("put", put.wait());
        let mut delete = session.delete("demo/reach/d");
        delete.publisher.terms.retry = Some(some_retry());
        assert_retry_decides("delete", delete.wait());
        let mut publisher = session.declare_publisher("demo/reach/d");
        publisher.terms.retry = Some(some_retry());
        assert_retry_decides("publisher", publisher.wait());
    }

    #[test]
    fn a_publisher_makes_every_operation_with_the_retry_it_was_declared_with() {
        let session = open(peer("c7d1b5")).wait().expect("opens");
        let mut publisher = session
            .declare_publisher("demo/reach/e")
            .wait()
            .expect("declares");
        publisher.terms.retry = Some(some_retry());
        assert_retry_decides("publisher put", publisher.put("v").wait());
        assert_retry_decides("publisher delete", publisher.delete().wait());
    }

    #[cfg(feature = "targeted-query")]
    #[test]
    fn target_peer_names_the_node_on_each_builder() {
        let session = open(peer("c7d1b7")).wait().expect("opens");
        let zid = some_peer();
        assert_eq!(session.get("demo/reach/g").target_peer(zid).peer, Some(zid));
        assert_eq!(
            session
                .declare_querier("demo/reach/g")
                .target_peer(zid)
                .peer,
            Some(zid)
        );
    }

    #[cfg(feature = "targeted-query")]
    #[test]
    fn a_node_named_with_target_peer_is_refused_by_a_build_without_the_policy() {
        let session = open(peer("c7d1b8")).wait().expect("opens");
        let zid = some_peer();
        assert_target_decides("get", session.get("demo/reach/h").target_peer(zid).wait());
        assert_target_decides(
            "querier",
            session
                .declare_querier("demo/reach/h")
                .target_peer(zid)
                .wait(),
        );
    }

    #[cfg(feature = "admission-retry")]
    #[test]
    fn admission_retry_states_the_retry_on_each_builder() {
        let session = open(peer("c7d1b9")).wait().expect("opens");
        let retry = some_retry();
        assert_eq!(
            session
                .declare_publisher("demo/reach/i")
                .admission_retry(retry)
                .terms
                .retry,
            Some(retry)
        );
        assert_eq!(
            session
                .put("demo/reach/i", "v")
                .admission_retry(retry)
                .publisher
                .terms
                .retry,
            Some(retry)
        );
        assert_eq!(
            session
                .delete("demo/reach/i")
                .admission_retry(retry)
                .publisher
                .terms
                .retry,
            Some(retry)
        );
    }

    #[cfg(feature = "admission-retry")]
    #[test]
    fn a_retry_stated_with_admission_retry_is_refused_by_a_build_without_the_policy() {
        let session = open(peer("c7d1ba")).wait().expect("opens");
        let retry = some_retry();
        assert_retry_decides(
            "publisher",
            session
                .declare_publisher("demo/reach/j")
                .admission_retry(retry)
                .wait(),
        );
        assert_retry_decides(
            "put",
            session
                .put("demo/reach/j", "v")
                .admission_retry(retry)
                .wait(),
        );
    }

    #[cfg(feature = "atomic-publish")]
    #[test]
    fn all_links_or_none_states_it_on_each_builder() {
        let session = open(peer("c7d1c6")).wait().expect("opens");
        assert!(
            session
                .declare_publisher("demo/reach/o")
                .all_links_or_none()
                .terms
                .atomic
        );
        assert!(
            session
                .put("demo/reach/o", "v")
                .all_links_or_none()
                .publisher
                .terms
                .atomic
        );
        assert!(
            session
                .delete("demo/reach/o")
                .all_links_or_none()
                .publisher
                .terms
                .atomic
        );
    }

    #[cfg(feature = "atomic-publish")]
    #[test]
    fn all_or_none_stated_with_all_links_or_none_is_refused_by_a_build_without_the_policy() {
        let session = open(peer("c7d1c7")).wait().expect("opens");
        assert_atomic_decides(
            "publisher",
            session
                .declare_publisher("demo/reach/p")
                .all_links_or_none()
                .wait(),
        );
        assert_atomic_decides(
            "put",
            session.put("demo/reach/p", "v").all_links_or_none().wait(),
        );
        assert_atomic_decides(
            "delete",
            session.delete("demo/reach/p").all_links_or_none().wait(),
        );
    }

    #[cfg(all(feature = "atomic-publish", feature = "admission-retry"))]
    #[test]
    fn a_publisher_states_a_retry_and_all_or_none_together() {
        let session = open(peer("c7d1c8")).wait().expect("opens");
        let retry = some_retry();
        let publisher = session
            .declare_publisher("demo/reach/q")
            .admission_retry(retry)
            .all_links_or_none();
        assert_eq!(publisher.terms.retry, Some(retry));
        assert!(publisher.terms.atomic);
        let put = session
            .put("demo/reach/q", "v")
            .admission_retry(retry)
            .all_links_or_none();
        assert_eq!(put.publisher.terms.retry, Some(retry));
        assert!(put.publisher.terms.atomic);
    }

    #[test]
    fn the_wire_names_a_key_by_its_declaration_only_when_it_has_one() {
        let mut publication = stated_publication(SampleKind::Put);
        assert!(port_glue::wire_key(&publication).is_literal());
        publication.scope = 3;
        publication.suffix = Some("/leaf".to_owned());
        let wire = port_glue::wire_key(&publication);
        assert!(!wire.is_literal());
        assert_eq!(wire.names_in("demo/leaf"), (3, Some("/leaf")));
    }

    #[test]
    fn a_session_publishes_and_deletes_until_it_is_closed() {
        let session = open(peer("a1b2d2")).wait().expect("opens");
        session
            .put("demo/put", "v")
            .wait()
            .expect("an open session puts");
        session.delete("demo/put").wait().expect("and deletes");
        let declared = session
            .declare_keyexpr("demo/declared")
            .wait()
            .expect("declares");
        session
            .put(&declared, "v")
            .wait()
            .expect("puts on a declared key");
        session
            .put(declared.join("leaf").expect("a key"), "v")
            .wait()
            .expect("and under it");
        session.close().wait().expect("closes");
        for error in [
            session.put("demo/put", "v").wait().expect_err("closed"),
            session.delete("demo/put").wait().expect_err("closed"),
        ] {
            assert_eq!(error.to_string(), SessionClosedError.to_string());
        }
    }

    #[test]
    fn a_put_on_a_key_that_is_not_one_is_refused_before_anything_is_sent() {
        let session = open(peer("a1b2d3")).wait().expect("opens");
        let error = session.put("demo//bad", "v").wait().expect_err("not a key");
        assert!(error.to_string().contains("demo//bad"), "{error}");
    }

    mod subscribing {
        use std::{sync::mpsc, time::Duration};

        use super::*;
        use crate::api::handlers::{FifoChannel, RingChannel};

        const WAIT: Duration = Duration::from_secs(5);

        fn text(sample: &Sample) -> String {
            sample
                .payload()
                .try_to_string()
                .expect("a text")
                .into_owned()
        }

        /// A function that counts the samples it is given.
        fn counting(count: &Arc<AtomicUsize>) -> impl Fn(Sample) + Send + Sync + 'static {
            let count = Arc::clone(count);
            move |_| {
                count.fetch_add(1, Ordering::SeqCst);
            }
        }

        #[test]
        fn a_subscriber_takes_what_its_own_session_publishes_as_it_was_published() {
            let session = open(peer("a1b2e0")).wait().expect("opens");
            let subscriber = session
                .declare_subscriber("demo/**")
                .wait()
                .expect("declares");
            assert_eq!(subscriber.key_expr().as_str(), "demo/**");
            session
                .put("demo/one", "v")
                .encoding(Encoding::TEXT_PLAIN)
                .attachment("a")
                .priority(Priority::Background)
                .express(true)
                .wait()
                .expect("puts");
            let sample = subscriber
                .recv_timeout(WAIT)
                .expect("a channel")
                .expect("a sample");
            assert_eq!(sample.key_expr().as_str(), "demo/one");
            assert_eq!(text(&sample), "v");
            assert_eq!(sample.kind(), SampleKind::Put);
            assert_eq!(sample.encoding(), &Encoding::TEXT_PLAIN);
            assert_eq!(
                sample
                    .attachment()
                    .map(|bytes| bytes.try_to_string().unwrap().into_owned()),
                Some("a".to_owned())
            );
            assert_eq!(sample.priority(), Priority::Background);
            assert!(sample.express());
            session.delete("demo/one").wait().expect("deletes");
            let sample = subscriber
                .recv_timeout(WAIT)
                .expect("a channel")
                .expect("a sample");
            assert_eq!(sample.kind(), SampleKind::Delete);
            assert!(sample.payload().is_empty());
        }

        #[test]
        fn the_origin_of_a_subscriber_says_whose_publications_it_takes() {
            let session = open(peer("a1b2e1")).wait().expect("opens");
            let (local, remote, any) = (
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
            );
            let _local = session
                .declare_subscriber("demo/origin")
                .allowed_origin(Locality::SessionLocal)
                .callback(counting(&local))
                .wait()
                .expect("declares");
            let _remote = session
                .declare_subscriber("demo/origin")
                .allowed_origin(Locality::Remote)
                .callback(counting(&remote))
                .wait()
                .expect("declares");
            let _any = session
                .declare_subscriber("demo/origin")
                .callback(counting(&any))
                .wait()
                .expect("declares");
            session.put("demo/origin", "v").wait().expect("puts");
            assert_eq!(local.load(Ordering::SeqCst), 1);
            assert_eq!(remote.load(Ordering::SeqCst), 0, "its own is not remote");
            assert_eq!(any.load(Ordering::SeqCst), 1);
        }

        #[test]
        fn every_kind_of_handler_takes_the_samples() {
            let session = open(peer("a1b2e2")).wait().expect("opens");
            let kept = Arc::new(std::sync::Mutex::new(vec![]));
            let called = Arc::new(AtomicUsize::new(0));
            let _callback = session
                .declare_subscriber("demo/h")
                .callback(counting(&called))
                .wait()
                .expect("declares");
            let mut total = 0;
            let sink = Arc::clone(&kept);
            let _callback_mut = session
                .declare_subscriber("demo/h")
                .callback_mut(move |sample| {
                    total += 1;
                    sink.lock().unwrap().push((total, text(&sample)));
                })
                .wait()
                .expect("declares");
            let default = session
                .declare_subscriber("demo/h")
                .wait()
                .expect("declares");
            let fifo = session
                .declare_subscriber("demo/h")
                .with(FifoChannel::new(8))
                .wait()
                .expect("declares");
            let ring = session
                .declare_subscriber("demo/h")
                .with(RingChannel::new(2))
                .wait()
                .expect("declares");
            for value in ["a", "b", "c"] {
                session.put("demo/h", value).wait().expect("puts");
            }
            assert_eq!(called.load(Ordering::SeqCst), 3);
            assert_eq!(
                *kept.lock().unwrap(),
                vec![
                    (1, "a".to_owned()),
                    (2, "b".to_owned()),
                    (3, "c".to_owned())
                ]
            );
            for channel in [default.handler().len(), fifo.handler().len()] {
                assert_eq!(channel, 3);
            }
            let ring: Vec<String> = (0..2)
                .map(|_| text(&ring.recv().expect("a sample")))
                .collect();
            assert_eq!(ring, ["b", "c"], "a ring that is full drops the oldest");
        }

        #[test]
        fn a_subscriber_takes_nothing_once_it_is_undeclared_or_dropped() {
            let session = open(peer("a1b2e3")).wait().expect("opens");
            let (undeclared, dropped) =
                (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
            let first = session
                .declare_subscriber("demo/gone")
                .callback(counting(&undeclared))
                .wait()
                .expect("declares");
            let second = session
                .declare_subscriber("demo/gone")
                .callback(counting(&dropped))
                .wait()
                .expect("declares");
            session.put("demo/gone", "v").wait().expect("puts");
            first.undeclare().wait().expect("undeclares");
            drop(second);
            session.put("demo/gone", "v").wait().expect("puts");
            assert_eq!(undeclared.load(Ordering::SeqCst), 1);
            assert_eq!(dropped.load(Ordering::SeqCst), 1);
        }

        #[test]
        fn a_background_subscriber_outlives_its_builder_until_the_session_closes() {
            let session = open(peer("a1b2e4")).wait().expect("opens");
            let count = Arc::new(AtomicUsize::new(0));
            session
                .declare_subscriber("demo/back")
                .callback(counting(&count))
                .background()
                .wait()
                .expect("declares");
            session.put("demo/back", "v").wait().expect("puts");
            assert_eq!(count.load(Ordering::SeqCst), 1);
            session.close().wait().expect("closes");
            assert!(session.put("demo/back", "v").wait().is_err());
            assert_eq!(count.load(Ordering::SeqCst), 1);
        }

        #[test]
        fn what_a_closed_session_does_with_a_subscriber_is_what_upstreams_does() {
            let session = open(peer("a1b2e5")).wait().expect("opens");
            let subscriber = session
                .declare_subscriber("demo/closed")
                .wait()
                .expect("declares");
            session.close().wait().expect("closes");
            let error = session
                .declare_subscriber("demo/closed")
                .wait()
                .expect_err("closed");
            assert_eq!(error.to_string(), SessionClosedError.to_string());
            assert!(
                subscriber.recv_timeout(WAIT).is_err(),
                "the channel of a subscriber ends with its session"
            );
            subscriber
                .undeclare()
                .wait()
                .expect("undeclaring after a close is no error");
        }

        #[test]
        fn the_prefix_a_subscriber_is_named_by_is_declared_for_as_long_as_it_is() {
            let session = open(peer("a1b2e6")).wait().expect("opens");
            let declared = |session: &Session| {
                session
                    .0
                    .engine
                    .keyexpr_declarations()
                    .into_iter()
                    .map(|(_, key)| key)
                    .collect::<Vec<_>>()
            };
            assert!(declared(&session).is_empty());
            let subscriber = session
                .declare_subscriber("demo/prefix/**")
                .wait()
                .expect("declares");
            assert_eq!(declared(&session), ["demo/prefix"]);
            subscriber.undeclare().wait().expect("undeclares");
            assert!(
                declared(&session).is_empty(),
                "the declaration went with it"
            );
            session
                .declare_subscriber("demo/prefix/**")
                .callback(|_| {})
                .background()
                .wait()
                .expect("declares");
            assert_eq!(
                declared(&session),
                ["demo/prefix"],
                "a background one keeps it too"
            );
        }

        #[test]
        fn the_callback_is_released_when_the_subscriber_is() {
            let session = open(peer("a1b2e7")).wait().expect("opens");
            let token = Arc::new(());
            let held = Arc::clone(&token);
            let subscriber = session
                .declare_subscriber("demo/release")
                .callback(move |_| {
                    let _ = &held;
                })
                .wait()
                .expect("declares");
            assert_eq!(Arc::strong_count(&token), 2);
            drop(subscriber);
            assert_eq!(Arc::strong_count(&token), 1);
        }

        #[cfg(feature = "unstable")]
        #[test]
        fn an_undeclaration_can_wait_for_the_callbacks_that_are_running() {
            let session = open(peer("a1b2e8")).wait().expect("opens");
            let (entered_tx, entered) = mpsc::sync_channel::<()>(1);
            let (release, released) = mpsc::channel::<()>();
            let released = std::sync::Mutex::new(released);
            let subscriber = session
                .declare_subscriber("demo/wait")
                .callback(move |_| {
                    entered_tx.send(()).expect("the test is listening");
                    released.lock().unwrap().recv().expect("released");
                })
                .wait()
                .expect("declares");
            let publisher = session.clone();
            let put = std::thread::spawn(move || publisher.put("demo/wait", "v").wait());
            entered.recv_timeout(WAIT).expect("the callback runs");
            let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = Arc::clone(&finished);
            let undeclare = std::thread::spawn(move || {
                let result = subscriber.undeclare().wait_callbacks().wait();
                flag.store(true, Ordering::SeqCst);
                result
            });
            std::thread::sleep(Duration::from_millis(300));
            assert!(
                !finished.load(Ordering::SeqCst),
                "a callback is still running"
            );
            release.send(()).expect("the callback waits");
            undeclare.join().expect("no panic").expect("undeclares");
            put.join().expect("no panic").expect("puts");
        }

        /// An undeclaration that is not asked to wait returns while a callback still runs, as
        /// upstream's does (`wait_callbacks: false` by default): the engine's own undeclare does
        /// not wait for it. Red when the engine's undeclare waits for the calls in flight.
        #[test]
        fn an_undeclaration_that_does_not_wait_returns_while_a_callback_runs() {
            let session = open(peer("a1b2f1")).wait().expect("opens");
            let (entered_tx, entered) = mpsc::sync_channel::<()>(1);
            let (release, released) = mpsc::channel::<()>();
            let released = std::sync::Mutex::new(released);
            let subscriber = session
                .declare_subscriber("demo/nowait")
                .callback(move |_| {
                    entered_tx.send(()).expect("the test is listening");
                    released.lock().unwrap().recv().expect("released");
                })
                .wait()
                .expect("declares");
            let publisher = session.clone();
            let put = std::thread::spawn(move || publisher.put("demo/nowait", "v").wait());
            entered.recv_timeout(WAIT).expect("the callback runs");
            let (undeclared_tx, undeclared) = mpsc::channel::<()>();
            let undeclare = std::thread::spawn(move || {
                let result = subscriber.undeclare().wait();
                undeclared_tx.send(()).expect("the test is listening");
                result
            });
            let returned = undeclared.recv_timeout(WAIT);
            release.send(()).expect("the callback waits");
            returned.expect("the undeclaration returned while the callback ran");
            undeclare.join().expect("no panic").expect("undeclares");
            put.join().expect("no panic").expect("puts");
        }

        /// Decision D4: a callback may declare, publish and undeclare on the session that is
        /// calling it, and nothing it does waits for the thread it is on.
        #[test]
        fn a_callback_may_use_the_session_that_calls_it() {
            let session = open(peer("a1b2e9")).wait().expect("opens");
            let inner_count = Arc::new(AtomicUsize::new(0));
            let (done_tx, done) = mpsc::channel::<ZResult<()>>();
            let in_callback = session.clone();
            let counted = Arc::clone(&inner_count);
            let _outer = session
                .declare_subscriber("demo/outer")
                .callback(move |_| {
                    let outcome = (|| -> ZResult<()> {
                        let key = in_callback.declare_keyexpr("demo/reenter/key").wait()?;
                        let inner = in_callback
                            .declare_subscriber("demo/reenter/**")
                            .callback(counting(&counted))
                            .wait()?;
                        in_callback.put(&key, "v").wait()?;
                        in_callback.put("demo/reenter/other", "v").wait()?;
                        inner.undeclare().wait()?;
                        in_callback.put(&key, "v").wait()?;
                        let publisher = in_callback.declare_publisher("demo/reenter/pub").wait()?;
                        publisher.put("v").wait()?;
                        publisher.undeclare().wait()?;
                        in_callback.undeclare(key).wait()
                    })();
                    done_tx.send(outcome).expect("the test is listening");
                })
                .wait()
                .expect("declares");
            let publisher = session.clone();
            std::thread::spawn(move || publisher.put("demo/outer", "v").wait());
            done.recv_timeout(WAIT)
                .expect("the callback used the session and came back")
                .expect("each thing it did worked");
            assert_eq!(inner_count.load(Ordering::SeqCst), 2);
        }
    }

    mod querying {
        use std::{sync::mpsc, time::Duration};

        use wz_capi_port::WireKey;
        use wz_session_core::{
            query_mode::{ConsolidationMode, QueryTarget},
            query_options::QueryOptions,
            reply_sink::ReplyRef,
        };

        use super::*;
        use crate::api::query::ReplyKeyExpr;

        const WAIT: Duration = Duration::from_secs(5);

        /// One reply, as a line.
        fn line(view: &ReplyRef<'_>) -> String {
            format!(
                "{} {:?} {}",
                view.keyexpr,
                view.kind,
                String::from_utf8_lossy(&view.payload.as_cow())
            )
        }

        /// Ask `options` of `key` on the session's engine, the way a get does, and say what came
        /// back once every leg has ended: the replies, as lines, in the order they arrived.
        fn ask(session: &Session, key: &str, options: QueryOptions) -> Vec<String> {
            let lines = Arc::new(std::sync::Mutex::new(vec![]));
            let (ended, over) = mpsc::channel::<()>();
            let (into, guard) = (Arc::clone(&lines), ended.clone());
            let callback = wz_capi_port::ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                let _ = &guard;
                into.lock().unwrap().push(line(view));
            });
            let issued = session.0.engine.port_get(
                &wz_capi_port::GetOrder::plain(
                    key,
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(options.ask()),
                ),
                callback,
            );
            assert!(issued.is_ok(), "the engine asks queries");
            drop(ended);
            // The get's callback drops once its last leg ended, which closes the channel.
            assert_eq!(
                over.recv_timeout(WAIT),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            // The order replies of different kinds arrive in is not part of what a query promises.
            let mut lines = lines.lock().unwrap().clone();
            lines.sort();
            lines
        }

        fn local() -> QueryOptions {
            QueryOptions::default()
        }

        /// A query that goes to every queryable that matches, and not only to the best one.
        fn everyone() -> QueryOptions {
            local().with_target(QueryTarget::All)
        }

        #[test]
        fn a_queryable_answers_the_queries_of_its_own_session_as_they_were_asked() {
            let session = open(peer("a1b2c0")).wait().expect("opens");
            let seen = Arc::new(std::sync::Mutex::new(vec![]));
            let record = Arc::clone(&seen);
            let _queryable = session
                .declare_queryable("demo/q/**")
                .callback(move |query| {
                    record.lock().unwrap().push(format!(
                        "{} | {} | {:?} | {} | {:?}",
                        query.selector(),
                        query.key_expr(),
                        query
                            .payload()
                            .map(|p| p.try_to_string().unwrap().into_owned()),
                        query.encoding() == Some(&Encoding::default()),
                        query
                            .attachment()
                            .map(|a| a.try_to_string().unwrap().into_owned()),
                    ));
                    query.reply("demo/q/a", "one").wait().expect("replies");
                    query
                        .reply("demo/q/b", "two")
                        .encoding(Encoding::TEXT_PLAIN)
                        .attachment("x")
                        .express(true)
                        .wait()
                        .expect("replies");
                    query.reply_del("demo/q/c").wait().expect("replies");
                    query
                        .reply_err("broken")
                        .encoding(Encoding::TEXT_PLAIN)
                        .wait()
                        .expect("replies");
                })
                .wait()
                .expect("declares");
            let replies = ask(
                &session,
                "demo/q/**",
                local()
                    .with_parameters(b"x=1;y=2".to_vec())
                    .with_payload(b"body".to_vec())
                    .with_attachment(b"att".to_vec()),
            );
            assert_eq!(
                replies,
                [
                    "demo/q/** Err broken",
                    "demo/q/a Put one",
                    "demo/q/b Put two",
                    "demo/q/c Del "
                ]
            );
            assert_eq!(
                *seen.lock().unwrap(),
                ["demo/q/**?x=1;y=2 | demo/q/** | Some(\"body\") | true | Some(\"att\")"]
            );
        }

        #[test]
        fn a_reply_on_a_key_that_does_not_meet_the_query_is_refused_unless_the_query_accepts_any() {
            let session = open(peer("a1b2c1")).wait().expect("opens");
            let outcomes = Arc::new(std::sync::Mutex::new(vec![]));
            let record = Arc::clone(&outcomes);
            let _queryable = session
                .declare_queryable("demo/disjoint/**")
                .callback(move |query| {
                    let outcome = query.reply("demo/other/key", "v").wait();
                    record.lock().unwrap().push((
                        query.accepts_replies(),
                        outcome.map_err(|error| error.to_string()),
                    ));
                })
                .wait()
                .expect("declares");
            assert!(ask(&session, "demo/disjoint/a", local()).is_empty());
            let replies = ask(
                &session,
                "demo/disjoint/a",
                local().with_parameters(b"_anyke".to_vec()),
            );
            assert_eq!(replies, ["demo/other/key Put v"]);
            let outcomes = outcomes.lock().unwrap();
            assert_eq!(outcomes.len(), 2);
            assert_eq!(outcomes[0].0, ReplyKeyExpr::MatchingQuery);
            let refusal = outcomes[0].1.as_ref().expect_err("refused");
            assert!(
                refusal.contains("`demo/other/key`") && refusal.contains("`demo/disjoint/a`"),
                "{refusal}"
            );
            assert_eq!(outcomes[1].0, ReplyKeyExpr::Any);
            assert!(outcomes[1].1.is_ok());
        }

        #[test]
        fn a_query_is_answered_after_the_callback_has_returned_and_ends_with_its_last_copy() {
            let session = open(peer("a1b2c2")).wait().expect("opens");
            let (keep, kept) = mpsc::channel::<Query>();
            let _queryable = session
                .declare_queryable("demo/held")
                .callback(move |query| keep.send(query).expect("the test is listening"))
                .wait()
                .expect("declares");
            let asking = session.clone();
            let asked = std::thread::spawn(move || ask(&asking, "demo/held", local()));
            let query = kept.recv_timeout(WAIT).expect("the callback ran");
            std::thread::sleep(Duration::from_millis(200));
            assert!(!asked.is_finished(), "a held query is not over");
            let copy = query.clone();
            std::thread::spawn(move || copy.reply("demo/held", "late").wait().expect("replies"))
                .join()
                .expect("no panic");
            std::thread::sleep(Duration::from_millis(200));
            assert!(!asked.is_finished(), "a copy of the query is still held");
            drop(query);
            assert_eq!(
                asked.join().expect("no panic"),
                ["demo/held Put late"],
                "it is over with the last copy"
            );
        }

        #[test]
        fn an_undeclared_queryable_answers_nothing_and_a_stranger_is_refused() {
            let session = open(peer("a1b2c3")).wait().expect("opens");
            // The queryables of the session's own admin space are there from the open.
            let own = session.0.queryables().len();
            let answering = |key: &str| {
                let key = key.to_owned();
                move |query: Query| query.reply(key.clone(), "v").wait().expect("replies")
            };
            let first = session
                .declare_queryable("demo/undeclare/a")
                .callback(answering("demo/undeclare/a"))
                .wait()
                .expect("declares");
            let second = session
                .declare_queryable("demo/undeclare/b")
                .callback(answering("demo/undeclare/b"))
                .wait()
                .expect("declares");
            assert_eq!(session.0.queryables().len(), own + 2);
            assert_eq!(ask(&session, "demo/undeclare/*", everyone()).len(), 2);
            first.undeclare().wait().expect("undeclares");
            assert_eq!(session.0.queryables().len(), own + 1);
            assert_eq!(
                ask(&session, "demo/undeclare/*", everyone()),
                ["demo/undeclare/b Put v"]
            );
            drop(second);
            assert_eq!(session.0.queryables().len(), own);
            assert!(ask(&session, "demo/undeclare/*", everyone()).is_empty());
            let error = session
                .downgrade()
                .close_queryable(Id::MAX)
                .expect_err("not a queryable of the session");
            assert!(
                error.to_string().contains("Unable to find queryable"),
                "{error}"
            );
        }

        /// An undeclaration of a queryable returns while a query's callback still runs, as
        /// upstream's does when it is not asked to wait. Red when the engine's undeclare of a
        /// queryable waits for the calls in flight.
        #[test]
        fn an_undeclaration_of_a_queryable_returns_while_a_query_is_handed_to_it() {
            let session = open(peer("a1b2c8")).wait().expect("opens");
            let (entered_tx, entered) = mpsc::sync_channel::<()>(1);
            let (release, released) = mpsc::channel::<()>();
            let released = std::sync::Mutex::new(released);
            let queryable = session
                .declare_queryable("demo/q/nowait")
                .callback(move |_query| {
                    entered_tx.send(()).expect("the test is listening");
                    released.lock().unwrap().recv().expect("released");
                })
                .wait()
                .expect("declares");
            let asking = session.clone();
            let asked = std::thread::spawn(move || ask(&asking, "demo/q/nowait", everyone()));
            entered
                .recv_timeout(WAIT)
                .expect("the query is handed over");
            let (undeclared_tx, undeclared) = mpsc::channel::<()>();
            let undeclare = std::thread::spawn(move || {
                let result = queryable.undeclare().wait();
                undeclared_tx.send(()).expect("the test is listening");
                result
            });
            let returned = undeclared.recv_timeout(WAIT);
            release.send(()).expect("the callback waits");
            returned.expect("the undeclaration returned while the callback ran");
            undeclare.join().expect("no panic").expect("undeclares");
            assert!(
                asked.join().expect("no panic").is_empty(),
                "the callback replied nothing"
            );
        }

        #[test]
        fn a_query_is_handed_to_every_queryable_it_meets_and_the_replies_are_consolidated() {
            let session = open(peer("a1b2c6")).wait().expect("opens");
            let handed = Arc::new(AtomicUsize::new(0));
            let queryables: Vec<_> = (0..2)
                .map(|_| {
                    let handed = Arc::clone(&handed);
                    session
                        .declare_queryable("demo/shared")
                        .callback(move |query| {
                            handed.fetch_add(1, Ordering::SeqCst);
                            query.reply("demo/shared", "same").wait().expect("replies");
                        })
                        .wait()
                        .expect("declares")
                })
                .collect();
            // Upstream hands a query to every queryable of the session whose key meets it, with
            // whatever the target is (the target chooses among peers, not among one's own).
            let consolidated = ask(&session, "demo/shared", local());
            assert_eq!(handed.load(Ordering::SeqCst), 2);
            // Two replies on one key are one after the consolidation a get has by default.
            assert_eq!(consolidated, ["demo/shared Put same"]);
            let unconsolidated = ask(
                &session,
                "demo/shared",
                local().with_consolidation(ConsolidationMode::None),
            );
            assert_eq!(handed.load(Ordering::SeqCst), 4);
            assert_eq!(
                unconsolidated,
                ["demo/shared Put same", "demo/shared Put same"]
            );
            drop(queryables);
        }

        #[test]
        fn a_closed_session_declares_nothing_and_lets_its_queryables_go() {
            let session = open(peer("a1b2c4")).wait().expect("opens");
            let own = session.0.queryables().len();
            let queryable = session
                .declare_queryable("demo/closed")
                .wait()
                .expect("declares");
            assert_eq!(session.0.queryables().len(), own + 1);
            session.close().wait().expect("closes");
            assert_eq!(session.0.queryables().len(), 0);
            let error = session
                .declare_queryable("demo/closed")
                .wait()
                .expect_err("a closed session");
            assert!(error.downcast_ref::<SessionClosedError>().is_some());
            assert!(
                queryable.recv_timeout(WAIT).is_err(),
                "the channel of a queryable ends with its session"
            );
            queryable
                .undeclare()
                .wait()
                .expect("no error on a closed session");
        }

        /// A query its callback keeps is answered from this thread after the callback has
        /// returned, and the get ends only once the last copy of the query is dropped: the copies
        /// share one keep of the session's, released with the last.
        #[test]
        fn a_kept_query_is_answered_later_and_its_get_ends_with_its_last_copy() {
            let session = open(peer("a1b2c7d1")).wait().expect("opens");
            let kept = Arc::new(std::sync::Mutex::new(Vec::new()));
            let keeper = Arc::clone(&kept);
            let _queryable = session
                .declare_queryable("demo/kept")
                .callback(move |query| keeper.lock().unwrap().push(query))
                .wait()
                .expect("declares");
            let replies = session
                .get("demo/kept")
                .timeout(Duration::from_secs(30))
                .wait()
                .expect("asks");
            let deadline = std::time::Instant::now() + WAIT;
            let query = loop {
                if let Some(query) = kept.lock().unwrap().pop() {
                    break query;
                }
                assert!(std::time::Instant::now() < deadline, "the query arrives");
                std::thread::sleep(Duration::from_millis(20));
            };
            query
                .reply("demo/kept", "later")
                .wait()
                .expect("replies after the callback returned");
            let copy = query.clone();
            drop(query);
            std::thread::sleep(Duration::from_millis(300));
            assert!(
                !replies.is_disconnected(),
                "the get ended while a copy of its query was kept"
            );
            drop(copy);
            let told: Vec<String> = replies
                .into_iter()
                .filter_map(|reply| {
                    reply
                        .into_result()
                        .ok()
                        .map(|sample| sample.payload().try_to_string().unwrap().into_owned())
                })
                .collect();
            assert_eq!(told, ["later"]);
        }

        #[test]
        fn every_kind_of_handler_takes_the_queries_and_the_origin_says_whose() {
            let session = open(peer("a1b2c5")).wait().expect("opens");
            let channel = session
                .declare_queryable("demo/handlers")
                .wait()
                .expect("declares");
            let fifo = session
                .declare_queryable("demo/handlers")
                .with(crate::api::handlers::FifoChannel::new(8))
                .wait()
                .expect("declares");
            let called = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&called);
            let _mutable = session
                .declare_queryable("demo/handlers")
                .callback_mut(move |_| {
                    counted.fetch_add(1, Ordering::SeqCst);
                })
                .wait()
                .expect("declares");
            let background = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&background);
            session
                .declare_queryable("demo/handlers")
                .callback(move |_| {
                    counted.fetch_add(1, Ordering::SeqCst);
                })
                .background()
                .wait()
                .expect("declares");
            let remote = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&remote);
            let _remote = session
                .declare_queryable("demo/handlers")
                .allowed_origin(Locality::Remote)
                .callback(move |_| {
                    counted.fetch_add(1, Ordering::SeqCst);
                })
                .wait()
                .expect("declares");
            // A query is over when every copy of it has been dropped, so the two handlers that
            // keep theirs hold the asker until the test has taken them.
            let asking = session.clone();
            let asked = std::thread::spawn(move || ask(&asking, "demo/handlers", everyone()));
            let from_channel = channel.recv_timeout(WAIT).expect("a channel");
            let from_fifo = fifo.recv_timeout(WAIT).expect("a channel");
            assert!(from_channel.is_some() && from_fifo.is_some());
            drop((from_channel, from_fifo));
            assert!(asked.join().expect("no panic").is_empty());
            assert_eq!(called.load(Ordering::SeqCst), 1);
            assert_eq!(background.load(Ordering::SeqCst), 1);
            assert_eq!(remote.load(Ordering::SeqCst), 0, "its own is not remote");
            assert_eq!(channel.key_expr().as_str(), "demo/handlers");
        }
    }

    /// The get of a session: what it asks, what it is answered with, and how it ends.
    mod getting {
        use std::{sync::mpsc, time::Duration};

        use super::*;
        use crate::api::{
            handlers::{FifoChannel, FifoChannelHandler},
            query::{ConsolidationMode, QueryTarget, Reply, ReplyKeyExpr},
        };

        const WAIT: Duration = Duration::from_secs(5);

        /// Everything a get is answered with, until it ends: the channel of its handler closes
        /// with the last reply, and a get that does not end is a failure.
        fn answers(replies: &FifoChannelHandler<Reply>) -> Vec<Reply> {
            let mut all = vec![];
            loop {
                match replies.recv_timeout(WAIT) {
                    Ok(Some(reply)) => all.push(reply),
                    Ok(None) => panic!("the get did not end"),
                    Err(_) => return all,
                }
            }
        }

        /// One reply, as a line.
        fn describe(reply: &Reply) -> String {
            match reply.result() {
                Ok(sample) => format!(
                    "{} {:?} {} {} {:?} {:?} {:?} {}",
                    sample.key_expr(),
                    sample.kind(),
                    sample.payload().try_to_string().expect("a text"),
                    sample.encoding(),
                    sample
                        .attachment()
                        .map(|a| a.try_to_string().unwrap().into_owned()),
                    sample.priority(),
                    sample.congestion_control(),
                    sample.express(),
                ),
                Err(error) => format!(
                    "Err {} {}",
                    error.payload().try_to_string().expect("a text"),
                    error.encoding()
                ),
            }
        }

        fn lines(replies: &[Reply]) -> Vec<String> {
            let mut lines: Vec<_> = replies.iter().map(describe).collect();
            lines.sort();
            lines
        }

        #[test]
        fn a_get_is_answered_as_the_queryables_of_its_session_reply_and_ends_with_the_last_reply() {
            let session = open(peer("a1b2d0")).wait().expect("opens");
            let seen = Arc::new(std::sync::Mutex::new(vec![]));
            let record = Arc::clone(&seen);
            let queryable = session
                .declare_queryable("demo/g/**")
                .callback(move |query| {
                    record.lock().unwrap().push(format!(
                        "{} | {:?} | {:?}",
                        query.selector(),
                        query
                            .payload()
                            .map(|p| p.try_to_string().unwrap().into_owned()),
                        query
                            .attachment()
                            .map(|a| a.try_to_string().unwrap().into_owned()),
                    ));
                    query.reply("demo/g/a", "one").wait().expect("replies");
                    query
                        .reply("demo/g/b", "two")
                        .encoding(Encoding::TEXT_PLAIN)
                        .attachment("x")
                        .express(true)
                        .wait()
                        .expect("replies");
                    query.reply_del("demo/g/c").wait().expect("replies");
                    query
                        .reply_err("broken")
                        .encoding(Encoding::TEXT_PLAIN)
                        .wait()
                        .expect("replies");
                })
                .wait()
                .expect("declares");
            let replies = session
                .get("demo/g/**?x=1")
                .payload("body")
                .attachment("att")
                .wait()
                .expect("asks");
            let all = answers(&replies);
            assert_eq!(
                lines(&all),
                [
                    "Err broken text/plain",
                    "demo/g/a Put one zenoh/bytes None Data Block false",
                    "demo/g/b Put two text/plain Some(\"x\") Data Block true",
                    "demo/g/c Delete  zenoh/bytes None Data Block false",
                ]
            );
            assert_eq!(
                *seen.lock().unwrap(),
                ["demo/g/**?x=1 | Some(\"body\") | Some(\"att\")"]
            );
            #[cfg(feature = "unstable")]
            for reply in &all {
                assert_eq!(reply.replier_id(), Some(queryable.id()));
            }
            drop(queryable);
        }

        #[test]
        fn the_replies_of_two_queryables_on_one_key_are_one_unless_the_get_asks_for_none() {
            let session = open(peer("a1b2d1")).wait().expect("opens");
            let _queryables: Vec<_> = (0..2)
                .map(|_| {
                    session
                        .declare_queryable("demo/shared")
                        .callback(|query| {
                            query.reply("demo/shared", "same").wait().expect("replies");
                        })
                        .wait()
                        .expect("declares")
                })
                .collect();
            let consolidated = session.get("demo/shared").wait().expect("asks");
            assert_eq!(
                lines(&answers(&consolidated)),
                ["demo/shared Put same zenoh/bytes None Data Block false"]
            );
            let unconsolidated = session
                .get("demo/shared")
                .consolidation(ConsolidationMode::None)
                .wait()
                .expect("asks");
            assert_eq!(answers(&unconsolidated).len(), 2);
        }

        #[test]
        fn a_target_of_all_complete_leaves_out_the_queryables_that_are_not() {
            let session = open(peer("a1b2d2")).wait().expect("opens");
            let handed = |complete: bool| {
                let count = Arc::new(AtomicUsize::new(0));
                let counted = Arc::clone(&count);
                let queryable = session
                    .declare_queryable("demo/t")
                    .complete(complete)
                    .callback(move |query| {
                        counted.fetch_add(1, Ordering::SeqCst);
                        query.reply("demo/t", "v").wait().expect("replies");
                    })
                    .wait()
                    .expect("declares");
                (count, queryable)
            };
            let (complete, _complete) = handed(true);
            let (partial, _partial) = handed(false);
            for target in [
                QueryTarget::AllComplete,
                QueryTarget::All,
                QueryTarget::BestMatching,
            ] {
                let replies = session
                    .get("demo/t")
                    .target(target)
                    .consolidation(ConsolidationMode::None)
                    .wait()
                    .expect("asks");
                answers(&replies);
            }
            // Upstream hands a query to every queryable of the session whose key meets it, and
            // the target takes out those that are not complete only for `AllComplete`.
            assert_eq!(complete.load(Ordering::SeqCst), 3);
            assert_eq!(partial.load(Ordering::SeqCst), 2);
        }

        #[test]
        fn a_get_that_is_not_answered_in_time_ends_with_a_timeout_reply() {
            let session = open(peer("a1b2d3")).wait().expect("opens");
            let held = Arc::new(std::sync::Mutex::new(vec![]));
            let keep = Arc::clone(&held);
            let _queryable = session
                .declare_queryable("demo/slow")
                .callback(move |query| keep.lock().unwrap().push(query))
                .wait()
                .expect("declares");
            let replies = session
                .get("demo/slow")
                .timeout(Duration::from_millis(200))
                .wait()
                .expect("asks");
            let timeout = replies
                .recv_timeout(WAIT)
                .expect("the get is open")
                .expect("the get timed out with a reply");
            assert_eq!(describe(&timeout), "Err Timeout zenoh/string");
            // The get is over with its timeout, although the queryable still holds the query: a
            // reply to it now has nowhere to go.
            assert!(answers(&replies).is_empty());
            assert_eq!(held.lock().unwrap().len(), 1);
        }

        /// The same, with the queryable on another node: it is the face to that node that waits
        /// for the answer, and expires it.
        #[test]
        fn a_get_that_a_remote_queryable_does_not_answer_ends_with_a_timeout_reply() {
            let port = unautoselected_port();
            let on = |id: &str, listen: &str, connect: &str| {
                open(
                    Config::from_json5(&format!(
                        r#"{{ id: "{id}", mode: "peer",
                              listen: {{ endpoints: [{listen}] }},
                              connect: {{ endpoints: [{connect}] }},
                              scouting: {{ multicast: {{ enabled: false }} }} }}"#
                    ))
                    .expect("a configuration zenoh reads"),
                )
                .wait()
                .expect("opens")
            };
            let getter = on("a1b2e0", &format!(r#""tcp/127.0.0.1:{port}""#), "");
            let answerer = on("a1b2e1", "", &format!(r#""tcp/127.0.0.1:{port}""#));
            let held = Arc::new(std::sync::Mutex::new(vec![]));
            let keep = Arc::clone(&held);
            let _queryable = answerer
                .declare_queryable("demo/remote/**")
                .callback(move |query| {
                    if query.key_expr().as_str() == "demo/remote/ready" {
                        query
                            .reply("demo/remote/ready", "ready")
                            .wait()
                            .expect("replies");
                    } else {
                        keep.lock().unwrap().push(query);
                    }
                })
                .wait()
                .expect("declares");
            let deadline = std::time::Instant::now() + WAIT;
            while answers(&getter.get("demo/remote/ready").wait().expect("asks")).is_empty() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the link carries queries"
                );
            }
            let replies = getter
                .get("demo/remote/silent")
                .timeout(Duration::from_millis(300))
                .wait()
                .expect("asks");
            let timeout = replies
                .recv_timeout(WAIT)
                .expect("the get is open")
                .expect("the get timed out with a reply");
            assert!(timeout.result().is_err(), "{timeout:?}");
            assert!(answers(&replies).is_empty());
            assert_eq!(held.lock().unwrap().len(), 1);
        }

        #[test]
        fn a_reply_on_another_key_reaches_a_get_only_when_it_accepts_any() {
            let session = open(peer("a1b2d4")).wait().expect("opens");
            let outcomes = Arc::new(std::sync::Mutex::new(vec![]));
            let record = Arc::clone(&outcomes);
            let _queryable = session
                .declare_queryable("demo/disjoint/**")
                .callback(move |query| {
                    let outcome = query.reply("demo/other/key", "v").wait();
                    record
                        .lock()
                        .unwrap()
                        .push((query.accepts_replies(), outcome.is_ok()));
                })
                .wait()
                .expect("declares");
            let refused = session.get("demo/disjoint/**").wait().expect("asks");
            assert!(answers(&refused).is_empty());
            let accepted = session
                .get("demo/disjoint/**")
                .accept_replies(ReplyKeyExpr::Any)
                .wait()
                .expect("asks");
            assert_eq!(
                lines(&answers(&accepted)),
                ["demo/other/key Put v zenoh/bytes None Data Block false"]
            );
            assert_eq!(
                *outcomes.lock().unwrap(),
                [
                    (ReplyKeyExpr::MatchingQuery, false),
                    (ReplyKeyExpr::Any, true)
                ]
            );
        }

        #[test]
        fn every_kind_of_handler_and_callback_takes_the_replies_of_a_get() {
            let session = open(peer("a1b2d5")).wait().expect("opens");
            let _queryable = session
                .declare_queryable("demo/h")
                .callback(|query| query.reply("demo/h", "v").wait().expect("replies"))
                .wait()
                .expect("declares");
            let fifo = session
                .get("demo/h")
                .with(FifoChannel::new(4))
                .wait()
                .expect("asks");
            assert_eq!(answers(&fifo).len(), 1);
            let (sender, received) = mpsc::channel();
            session
                .get("demo/h")
                .callback(move |reply| sender.send(describe(&reply)).expect("listening"))
                .wait()
                .expect("asks");
            // The channel of a callback ends with the get: its sender is dropped with the callback.
            assert_eq!(
                received.recv_timeout(WAIT),
                Ok("demo/h Put v zenoh/bytes None Data Block false".to_owned())
            );
            assert_eq!(
                received.recv_timeout(WAIT),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            let (sender, counted) = mpsc::channel();
            session
                .get("demo/h")
                .callback_mut(move |_| sender.send(()).expect("listening"))
                .wait()
                .expect("asks");
            assert_eq!(counted.recv_timeout(WAIT), Ok(()));
            assert_eq!(
                counted.recv_timeout(WAIT),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
        }

        #[test]
        fn a_closed_session_asks_nothing() {
            let session = open(peer("a1b2d6")).wait().expect("opens");
            session.close().wait().expect("closes");
            let error = session
                .get("demo/closed")
                .wait()
                .expect_err("a closed session");
            assert!(error.downcast_ref::<SessionClosedError>().is_some());
        }

        #[cfg(feature = "unstable")]
        #[test]
        fn cancelling_a_token_ends_the_gets_made_with_it_and_a_cancelled_token_refuses_new_ones() {
            use crate::api::cancellation::CancellationToken;

            let session = open(peer("a1b2d7")).wait().expect("opens");
            let (asked_tx, asked) = mpsc::channel();
            let held = Arc::new(std::sync::Mutex::new(vec![]));
            let keep = Arc::clone(&held);
            let _queryable = session
                .declare_queryable("demo/cancel")
                .callback(move |query| {
                    keep.lock().unwrap().push(query);
                    let _ = asked_tx.send(());
                })
                .wait()
                .expect("declares");
            let token = CancellationToken::default();
            let replies = session
                .get("demo/cancel")
                .cancellation_token(token.clone())
                .wait()
                .expect("asks");
            asked
                .recv_timeout(WAIT)
                .expect("the queryable has the query");
            // The cancellation waits for the callback of the get to be let go of, so it is run
            // where a failure to return is a failure of the test and not a hang.
            let cancelling = token.clone();
            let (cancelled_tx, cancelled) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = cancelled_tx.send(cancelling.cancel().wait());
            });
            cancelled
                .recv_timeout(WAIT)
                .expect("the cancellation returned")
                .expect("cancels");
            assert!(token.is_cancelled());
            assert!(
                answers(&replies).is_empty(),
                "a cancelled get ends unanswered"
            );
            let error = session
                .get("demo/cancel")
                .cancellation_token(token)
                .wait()
                .expect_err("a cancelled token");
            assert!(error.to_string().contains("Query was cancelled"));
        }

        /// Decision D4, the half that waits for a get: a callback may ask a get and wait for its
        /// replies, in a subscriber's, in a queryable's and in the callback of a get.
        #[test]
        fn a_callback_may_ask_a_get_and_wait_for_its_replies() {
            let session = open(peer("a1b2d8")).wait().expect("opens");
            let _deep = session
                .declare_queryable("demo/d4/deep")
                .callback(|query| query.reply("demo/d4/deep", "deep").wait().expect("replies"))
                .wait()
                .expect("declares");
            let in_queryable = session.clone();
            let _middle = session
                .declare_queryable("demo/d4/middle")
                .callback(move |query| {
                    let replies = in_queryable.get("demo/d4/deep").wait().expect("asks");
                    for reply in answers(&replies) {
                        let sample = reply.into_result().expect("a sample");
                        query
                            .reply("demo/d4/middle", sample.payload().clone())
                            .wait()
                            .expect("replies");
                    }
                })
                .wait()
                .expect("declares");
            let (done_tx, done) = mpsc::channel::<ZResult<Vec<String>>>();
            let in_subscriber = session.clone();
            let _outer = session
                .declare_subscriber("demo/d4/trigger")
                .callback(move |_| {
                    let outcome = (|| -> ZResult<Vec<String>> {
                        let replies = in_subscriber.get("demo/d4/middle").wait()?;
                        Ok(lines(&answers(&replies)))
                    })();
                    done_tx.send(outcome).expect("the test is listening");
                })
                .wait()
                .expect("declares");
            let publisher = session.clone();
            std::thread::spawn(move || publisher.put("demo/d4/trigger", "v").wait());
            let from_subscriber = done
                .recv_timeout(WAIT)
                .expect("the callback asked and came back")
                .expect("the get worked");
            assert_eq!(
                from_subscriber,
                ["demo/d4/middle Put deep zenoh/bytes None Data Block false"]
            );
            // The callback of a get asks another get and waits for it.
            let in_reply = session.clone();
            let (nested_tx, nested) = mpsc::channel::<usize>();
            session
                .get("demo/d4/deep")
                .callback(move |_| {
                    let replies = in_reply.get("demo/d4/middle").wait().expect("asks");
                    nested_tx.send(answers(&replies).len()).expect("listening");
                })
                .wait()
                .expect("asks");
            assert_eq!(nested.recv_timeout(WAIT), Ok(1));
        }

        #[test]
        fn a_querier_asks_with_the_settings_it_was_declared_with_and_says_them() {
            let session = open(peer("a1b2e3")).wait().expect("opens");
            let seen = Arc::new(std::sync::Mutex::new(vec![]));
            let record = Arc::clone(&seen);
            let _queryable = session
                .declare_queryable("demo/q/**")
                .callback(move |query| {
                    // The quality of service of a query is read in the unstable arm.
                    #[cfg(feature = "unstable")]
                    let qos = format!("{:?}", (query.priority(), query.express()));
                    #[cfg(not(feature = "unstable"))]
                    let qos = String::new();
                    record.lock().unwrap().push(format!(
                        "{} | {:?} | {:?} | {qos}",
                        query.selector(),
                        query
                            .payload()
                            .map(|p| p.try_to_string().unwrap().into_owned()),
                        query
                            .attachment()
                            .map(|a| a.try_to_string().unwrap().into_owned()),
                    ));
                    query.reply("demo/q/a", "one").wait().expect("replies");
                    let _ = query.reply("demo/other", "far").wait();
                })
                .wait()
                .expect("declares");
            let querier = session
                .declare_querier("demo/q/**")
                .target(QueryTarget::All)
                .consolidation(ConsolidationMode::None)
                .accept_replies(ReplyKeyExpr::Any)
                .timeout(Duration::from_secs(3))
                .priority(Priority::RealTime)
                .express(true)
                .congestion_control(CongestionControl::Block)
                .wait()
                .expect("declares");
            assert_eq!(querier.key_expr().as_str(), "demo/q/**");
            assert_eq!(querier.priority(), Priority::RealTime);
            assert_eq!(querier.congestion_control(), CongestionControl::Block);
            assert_eq!(querier.accept_replies(), ReplyKeyExpr::Any);
            // Each get of a querier is asked as the querier was declared, and is its own query.
            for _ in 0..2 {
                let replies = querier
                    .get()
                    .parameters("x=1")
                    .payload("body")
                    .attachment("att")
                    .wait()
                    .expect("asks");
                assert_eq!(
                    lines(&answers(&replies)),
                    [
                        "demo/other Put far zenoh/bytes None RealTime Block true",
                        "demo/q/a Put one zenoh/bytes None RealTime Block true",
                    ]
                );
            }
            let seen = seen.lock().unwrap().clone();
            assert_eq!(seen.len(), 2);
            #[cfg(feature = "unstable")]
            let qos = "(RealTime, true)";
            #[cfg(not(feature = "unstable"))]
            let qos = "";
            for line in seen {
                assert_eq!(
                    line,
                    format!("demo/q/**?x=1;_anyke | Some(\"body\") | Some(\"att\") | {qos}")
                );
            }
        }

        #[test]
        fn undeclaring_a_querier_ends_the_queries_it_has_under_way_and_lets_go_of_it() {
            let session = open(peer("a1b2e4")).wait().expect("opens");
            let (asked_tx, asked) = mpsc::channel();
            let held_queries = Arc::new(std::sync::Mutex::new(vec![]));
            let keep = Arc::clone(&held_queries);
            let _queryable = session
                .declare_queryable("demo/under")
                .callback(move |query| {
                    keep.lock().unwrap().push(query);
                    let _ = asked_tx.send(());
                })
                .wait()
                .expect("declares");
            let querier = session
                .declare_querier("demo/under")
                .wait()
                .expect("declares");
            let id = querier.id;
            assert!(session.0.queriers().iter().any(|entry| entry.id == id));
            // A querier on a key nobody answers on is one the engine holds, and says so.
            let lonely = session
                .declare_querier("demo/lonely")
                .wait()
                .expect("declares");
            let replies = querier.get().wait().expect("asks");
            asked
                .recv_timeout(WAIT)
                .expect("the queryable has the query");
            querier.undeclare().wait().expect("undeclares");
            // The query is over with the querier, though the queryable still holds it.
            assert!(answers(&replies).is_empty());
            assert_eq!(session.0.queriers().len(), 1);
            lonely.undeclare().wait().expect("undeclares");
            assert!(session.0.queriers().is_empty());
            assert_eq!(held_queries.lock().unwrap().len(), 1);
        }

        #[test]
        fn a_querier_that_is_dropped_or_whose_session_closes_is_let_go_of() {
            let session = open(peer("a1b2e5")).wait().expect("opens");
            let dropped = session
                .declare_querier("demo/drop")
                .wait()
                .expect("declares");
            let closed = session
                .declare_querier("demo/close")
                .wait()
                .expect("declares");
            assert_eq!(session.0.queriers().len(), 2);
            drop(dropped);
            assert_eq!(session.0.queriers().len(), 1);
            session.close().wait().expect("closes");
            assert_eq!(session.0.queriers().len(), 0);
            let error = closed
                .get()
                .wait()
                .expect_err("a querier of a closed session asks nothing");
            assert!(error.downcast_ref::<SessionClosedError>().is_some());
            closed
                .undeclare()
                .wait()
                .expect("no error on a closed session");
            let error = session
                .declare_querier("demo/after")
                .wait()
                .expect_err("a closed session");
            assert!(error.downcast_ref::<SessionClosedError>().is_some());
        }

        #[test]
        fn a_querier_refuses_an_id_it_does_not_hold() {
            let session = open(peer("a1b2e6")).wait().expect("opens");
            let error = session
                .downgrade()
                .undeclare_querier_inner(Id::MAX)
                .expect_err("no such querier");
            assert!(
                error.to_string().contains("Unable to find querier"),
                "{error}"
            );
        }

        #[cfg(feature = "unstable")]
        #[test]
        fn undeclaring_a_querier_can_wait_for_the_callbacks_of_its_queries() {
            let session = open(peer("a1b2e7")).wait().expect("opens");
            let (asked_tx, asked) = mpsc::channel();
            let held_queries = Arc::new(std::sync::Mutex::new(vec![]));
            let keep = Arc::clone(&held_queries);
            let _queryable = session
                .declare_queryable("demo/wait")
                .callback(move |query| {
                    keep.lock().unwrap().push(query);
                    let _ = asked_tx.send(());
                })
                .wait()
                .expect("declares");
            let querier = session
                .declare_querier("demo/wait")
                .wait()
                .expect("declares");
            let (replied_tx, replied) = mpsc::channel();
            querier
                .get()
                .callback(move |reply| {
                    let _ = replied_tx.send(reply.result().is_err());
                })
                .wait()
                .expect("asks");
            asked
                .recv_timeout(WAIT)
                .expect("the queryable has the query");
            // The wait ends when the callback of the query has been let go of, which the
            // undeclaration itself does, so it returns although the queryable holds the query.
            let (done_tx, done) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = done_tx.send(querier.undeclare().wait_callbacks().wait());
            });
            done.recv_timeout(WAIT)
                .expect("the undeclaration returned")
                .expect("undeclares");
            assert_eq!(
                replied.recv_timeout(WAIT),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
        }

        #[cfg(feature = "unstable")]
        #[test]
        fn the_wait_of_an_undeclaration_holds_for_a_callback_that_is_running() {
            let session = open(peer("a1b2e8")).wait().expect("opens");
            let _queryable = session
                .declare_queryable("demo/running")
                .callback(|query| {
                    // Answered from another thread, so that the get has returned and the callback
                    // of its replies runs on that one.
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(50));
                        query.reply("demo/running", "v").wait().expect("replies");
                    });
                })
                .wait()
                .expect("declares");
            let querier = session
                .declare_querier("demo/running")
                .wait()
                .expect("declares");
            let (inside_tx, inside) = mpsc::channel();
            let (release_tx, release) = mpsc::channel::<()>();
            let release = std::sync::Mutex::new(release);
            querier
                .get()
                .callback(move |_| {
                    let _ = inside_tx.send(());
                    let _ = release.lock().unwrap().recv_timeout(WAIT);
                })
                .wait()
                .expect("asks");
            inside.recv_timeout(WAIT).expect("the callback is running");
            let (done_tx, done) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = done_tx.send(querier.undeclare().wait_callbacks().wait());
            });
            assert!(
                done.recv_timeout(Duration::from_millis(300)).is_err(),
                "the undeclaration returned while a callback was running"
            );
            release_tx.send(()).expect("the callback is waiting");
            done.recv_timeout(WAIT)
                .expect("the undeclaration returned once the callback had")
                .expect("undeclares");
        }
    }

    /// What a publisher and a querier say of the subscribers and the queryables that match them.
    mod matching {
        use std::{sync::mpsc, time::Duration};

        use super::*;
        use crate::api::query::QueryTarget;

        const WAIT: Duration = Duration::from_secs(5);

        /// Every status a listener is told of, in the order it is told them.
        fn statuses() -> (
            impl Fn(MatchingStatus) + Send + Sync + 'static,
            mpsc::Receiver<bool>,
        ) {
            let (sender, received) = mpsc::channel();
            let sender = std::sync::Mutex::new(sender);
            (
                move |status: MatchingStatus| {
                    let _ = sender.lock().unwrap().send(status.matching());
                },
                received,
            )
        }

        fn status_of(publisher: &crate::api::publisher::Publisher<'_>) -> bool {
            publisher
                .matching_status()
                .wait()
                .expect("a status")
                .matching()
        }

        #[test]
        fn a_publisher_matches_the_subscribers_of_its_own_session_and_says_when_they_go() {
            let session = open(peer("a1b2f1")).wait().expect("opens");
            let publisher = session
                .declare_publisher("demo/m/p")
                .wait()
                .expect("declares");
            assert!(!status_of(&publisher));
            let subscriber = session
                .declare_subscriber("demo/m/*")
                .wait()
                .expect("declares");
            assert!(status_of(&publisher));
            // A subscriber on a key that does not meet the publisher's does not match it.
            let apart = session
                .declare_subscriber("demo/other")
                .wait()
                .expect("declares");
            subscriber.undeclare().wait().expect("undeclares");
            assert!(!status_of(&publisher));
            drop(apart);
        }

        #[test]
        fn the_destination_of_a_publisher_says_whose_subscribers_match_it() {
            let session = open(peer("a1b2f2")).wait().expect("opens");
            let local = session
                .declare_publisher("demo/m/d")
                .allowed_destination(Locality::SessionLocal)
                .wait()
                .expect("declares");
            let remote = session
                .declare_publisher("demo/m/d")
                .allowed_destination(Locality::Remote)
                .wait()
                .expect("declares");
            let _subscriber = session
                .declare_subscriber("demo/m/d")
                .wait()
                .expect("declares");
            assert!(status_of(&local));
            assert!(
                !status_of(&remote),
                "a subscriber of the session is not a remote one"
            );
        }

        #[test]
        fn a_listener_is_told_each_change_and_what_already_matches_at_its_declaration() {
            let session = open(peer("a1b2f3")).wait().expect("opens");
            let publisher = session
                .declare_publisher("demo/m/l")
                .wait()
                .expect("declares");
            let (callback, told) = statuses();
            let listener = publisher
                .matching_listener()
                .callback(callback)
                .wait()
                .expect("declares");
            // Nothing matches, and nothing is said of it.
            assert_eq!(
                told.recv_timeout(Duration::from_millis(200)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            let first = session
                .declare_subscriber("demo/m/l")
                .wait()
                .expect("declares");
            assert_eq!(told.recv_timeout(WAIT), Ok(true));
            // A second subscriber changes nothing, and the loss of the first one nothing either.
            let second = session
                .declare_subscriber("demo/m/**")
                .wait()
                .expect("declares");
            first.undeclare().wait().expect("undeclares");
            second.undeclare().wait().expect("undeclares");
            assert_eq!(told.recv_timeout(WAIT), Ok(false));
            assert_eq!(
                told.recv_timeout(Duration::from_millis(200)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            // A listener declared on what already matches is told so before it returns.
            let _kept = session
                .declare_subscriber("demo/m/l")
                .wait()
                .expect("declares");
            let (late_callback, late) = statuses();
            let _late_listener = publisher
                .matching_listener()
                .callback(late_callback)
                .wait()
                .expect("declares");
            assert_eq!(late.try_recv(), Ok(true));
            listener.undeclare().wait().expect("undeclares");
        }

        #[test]
        fn a_listener_ends_with_its_publisher_its_undeclaration_and_its_session() {
            let session = open(peer("a1b2f4")).wait().expect("opens");
            let publisher = session
                .declare_publisher("demo/m/e")
                .wait()
                .expect("declares");
            let channel = publisher.matching_listener().wait().expect("declares");
            let (callback, _told) = statuses();
            publisher
                .matching_listener()
                .callback(callback)
                .background()
                .wait()
                .expect("declares");
            assert_eq!(session.0.matching_listeners().len(), 2);
            // The channel of a listener ends when the publisher that holds it is undeclared.
            publisher.undeclare().wait().expect("undeclares");
            assert_eq!(session.0.matching_listeners().len(), 0);
            assert!(channel.recv_timeout(WAIT).is_err());
            // And a session that closes lets go of what is left.
            let other = session
                .declare_publisher("demo/m/e2")
                .wait()
                .expect("declares");
            let held = other.matching_listener().wait().expect("declares");
            session.close().wait().expect("closes");
            assert_eq!(session.0.matching_listeners().len(), 0);
            assert!(held.recv_timeout(WAIT).is_err());
            let error = other
                .matching_listener()
                .wait()
                .expect_err("a closed session");
            assert!(error.downcast_ref::<SessionClosedError>().is_some());
            held.undeclare()
                .wait()
                .expect("no error on a closed session");
        }

        #[test]
        fn a_querier_matches_the_queryables_of_its_target() {
            let session = open(peer("a1b2f5")).wait().expect("opens");
            let any = session
                .declare_querier("demo/m/q/**")
                .wait()
                .expect("declares");
            let complete = session
                .declare_querier("demo/m/q/**")
                .target(QueryTarget::AllComplete)
                .wait()
                .expect("declares");
            let status = |querier: &crate::api::querier::Querier<'_>| {
                querier
                    .matching_status()
                    .wait()
                    .expect("a status")
                    .matching()
            };
            assert!(!status(&any) && !status(&complete));
            // A queryable that meets the key matches a querier that takes any, and one that does
            // not say it is complete matches no querier that asks for the complete ones.
            let partial = session
                .declare_queryable("demo/m/q/a")
                .wait()
                .expect("declares");
            assert!(status(&any));
            assert!(!status(&complete));
            // A complete queryable counts for the complete ones only when its key includes the
            // querier's, which a narrower one does not.
            let narrow = session
                .declare_queryable("demo/m/q/a")
                .complete(true)
                .wait()
                .expect("declares");
            assert!(!status(&complete));
            let wide = session
                .declare_queryable("demo/m/**")
                .complete(true)
                .wait()
                .expect("declares");
            assert!(status(&complete));
            drop((partial, narrow, wide));
            assert!(!status(&any) && !status(&complete));
        }

        #[test]
        fn a_listener_of_a_querier_is_told_when_a_queryable_comes_and_goes() {
            let session = open(peer("a1b2f6")).wait().expect("opens");
            let querier = session
                .declare_querier("demo/m/ql")
                .wait()
                .expect("declares");
            let (callback, told) = statuses();
            let _listener = querier
                .matching_listener()
                .callback(callback)
                .wait()
                .expect("declares");
            let queryable = session
                .declare_queryable("demo/m/ql")
                .wait()
                .expect("declares");
            assert_eq!(told.recv_timeout(WAIT), Ok(true));
            queryable.undeclare().wait().expect("undeclares");
            assert_eq!(told.recv_timeout(WAIT), Ok(false));
        }

        #[test]
        fn a_subscriber_of_another_node_matches_a_publisher_that_admits_remote_ones() {
            let port = unautoselected_port();
            let on = |id: &str, listen: &str, connect: &str| {
                open(
                    Config::from_json5(&format!(
                        r#"{{ id: "{id}", mode: "peer",
                              listen: {{ endpoints: [{listen}] }},
                              connect: {{ endpoints: [{connect}] }},
                              scouting: {{ multicast: {{ enabled: false }} }} }}"#
                    ))
                    .expect("a configuration zenoh reads"),
                )
                .wait()
                .expect("opens")
            };
            let writer = on("a1b2f7", &format!(r#""tcp/127.0.0.1:{port}""#), "");
            let reader = on("a1b2f8", "", &format!(r#""tcp/127.0.0.1:{port}""#));
            let any = writer
                .declare_publisher("demo/m/r")
                .wait()
                .expect("declares");
            let local = writer
                .declare_publisher("demo/m/r")
                .allowed_destination(Locality::SessionLocal)
                .wait()
                .expect("declares");
            let remote = writer
                .declare_publisher("demo/m/r")
                .allowed_destination(Locality::Remote)
                .wait()
                .expect("declares");
            let (callback, told) = statuses();
            let _listener = any
                .matching_listener()
                .callback(callback)
                .wait()
                .expect("declares");
            // A publisher that writes to the session itself is told of nothing another node does.
            let (local_callback, local_told) = statuses();
            let _local_listener = local
                .matching_listener()
                .callback(local_callback)
                .wait()
                .expect("declares");
            let subscriber = reader
                .declare_subscriber("demo/m/r")
                .wait()
                .expect("declares");
            assert_eq!(told.recv_timeout(WAIT), Ok(true));
            assert_eq!(
                local_told.try_recv(),
                Err(mpsc::TryRecvError::Empty),
                "a listener of the session's own entities was told of a peer's"
            );
            assert!(status_of(&any) && status_of(&remote));
            assert!(
                !status_of(&local),
                "a subscriber of another node is not the session's own"
            );
            subscriber.undeclare().wait().expect("undeclares");
            assert_eq!(told.recv_timeout(WAIT), Ok(false));
            assert!(!status_of(&any) && !status_of(&remote));
            // With a peer connected, a listener of remote subscribers alone is still not told of
            // one of the session's own, which the publisher that admits both is.
            let (remote_callback, remote_told) = statuses();
            let _remote_listener = remote
                .matching_listener()
                .callback(remote_callback)
                .wait()
                .expect("declares");
            let own = writer
                .declare_subscriber("demo/m/r")
                .wait()
                .expect("declares");
            assert_eq!(told.recv_timeout(WAIT), Ok(true));
            assert_eq!(
                remote_told.recv_timeout(Duration::from_millis(300)),
                Err(mpsc::RecvTimeoutError::Timeout),
                "a listener of remote subscribers was told of a local one"
            );
            drop(own);
            assert_eq!(told.recv_timeout(WAIT), Ok(false));
        }

        #[test]
        fn a_publisher_counts_the_subscribers_of_its_session_by_whatever_origin_they_take() {
            let session = open(peer("a1b2fa")).wait().expect("opens");
            let publisher = session
                .declare_publisher("demo/m/o")
                .wait()
                .expect("declares");
            let remote_only = session
                .declare_publisher("demo/m/o")
                .allowed_destination(Locality::Remote)
                .wait()
                .expect("declares");
            let (callback, told) = statuses();
            let _listener = remote_only
                .matching_listener()
                .callback(callback)
                .wait()
                .expect("declares");
            let (any_callback, any_told) = statuses();
            let _any_listener = publisher
                .matching_listener()
                .callback(any_callback)
                .wait()
                .expect("declares");
            let subscriber = session
                .declare_subscriber("demo/m/o")
                .allowed_origin(Locality::Remote)
                .wait()
                .expect("declares");
            // Upstream counts a subscriber of the session whatever origin it takes, and a
            // publisher that asks for remote ones alone is not told of it.
            assert!(status_of(&publisher));
            assert!(!status_of(&remote_only));
            assert_eq!(any_told.recv_timeout(WAIT), Ok(true));
            assert_eq!(
                told.recv_timeout(Duration::from_millis(300)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            drop(subscriber);
            assert_eq!(any_told.recv_timeout(WAIT), Ok(false));
            assert!(!status_of(&publisher));
        }

        #[test]
        fn a_queryable_of_another_node_matches_a_querier_only_when_its_key_includes_the_queriers() {
            let port = unautoselected_port();
            let on = |id: &str, listen: &str, connect: &str| {
                open(
                    Config::from_json5(&format!(
                        r#"{{ id: "{id}", mode: "peer",
                              listen: {{ endpoints: [{listen}] }},
                              connect: {{ endpoints: [{connect}] }},
                              scouting: {{ multicast: {{ enabled: false }} }} }}"#
                    ))
                    .expect("a configuration zenoh reads"),
                )
                .wait()
                .expect("opens")
            };
            let asker = on("a1b2fb", &format!(r#""tcp/127.0.0.1:{port}""#), "");
            let answerer = on("a1b2fc", "", &format!(r#""tcp/127.0.0.1:{port}""#));
            let querier = asker
                .declare_querier("demo/m/k/**")
                .wait()
                .expect("declares");
            let settled = |expected: bool| {
                let deadline = std::time::Instant::now() + WAIT;
                loop {
                    let matching = querier
                        .matching_status()
                        .wait()
                        .expect("a status")
                        .matching();
                    if matching == expected || std::time::Instant::now() > deadline {
                        return matching;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            };
            let (callback, told) = statuses();
            let _listener = querier
                .matching_listener()
                .callback(callback)
                .wait()
                .expect("declares");
            // A queryable that answers a narrower key meets the querier's, and does not match it:
            // a router's tables count the queryables of a peer by the inclusion of the key.
            let narrow = answerer
                .declare_queryable("demo/m/k/a")
                .wait()
                .expect("declares");
            std::thread::sleep(Duration::from_millis(400));
            assert!(!settled(false), "a queryable that is narrower than the key");
            assert_eq!(
                told.try_recv(),
                Err(mpsc::TryRecvError::Empty),
                "a listener was told of a queryable that is narrower than the key"
            );
            let wide = answerer
                .declare_queryable("demo/m/**")
                .wait()
                .expect("declares");
            assert!(settled(true), "a queryable that includes the key");
            assert_eq!(told.recv_timeout(WAIT), Ok(true));
            drop((narrow, wide));
            assert!(!settled(false));
        }

        /// A listener declared before a peer is connected is installed on the face when it comes up:
        /// a listener of remote subscribers hears the peer, one of the session's own does not.
        #[test]
        fn a_peer_that_connects_after_the_listeners_is_counted_by_the_remote_ones_only() {
            let port = unautoselected_port();
            let on = |id: &str, listen: &str, connect: &str| {
                open(
                    Config::from_json5(&format!(
                        r#"{{ id: "{id}", mode: "peer",
                              listen: {{ endpoints: [{listen}] }},
                              connect: {{ endpoints: [{connect}] }},
                              scouting: {{ multicast: {{ enabled: false }} }} }}"#
                    ))
                    .expect("a configuration zenoh reads"),
                )
                .wait()
                .expect("opens")
            };
            let writer = on("a1b2fd", &format!(r#""tcp/127.0.0.1:{port}""#), "");
            let remote = writer
                .declare_publisher("demo/m/late")
                .allowed_destination(Locality::Remote)
                .wait()
                .expect("declares");
            let local = writer
                .declare_publisher("demo/m/late")
                .allowed_destination(Locality::SessionLocal)
                .wait()
                .expect("declares");
            let (remote_callback, remote_told) = statuses();
            let _remote_listener = remote
                .matching_listener()
                .callback(remote_callback)
                .wait()
                .expect("declares");
            let (local_callback, local_told) = statuses();
            let _local_listener = local
                .matching_listener()
                .callback(local_callback)
                .wait()
                .expect("declares");
            let reader = on("a1b2fe", "", &format!(r#""tcp/127.0.0.1:{port}""#));
            let _subscriber = reader
                .declare_subscriber("demo/m/late")
                .wait()
                .expect("declares");
            assert_eq!(remote_told.recv_timeout(WAIT), Ok(true));
            assert_eq!(
                local_told.recv_timeout(Duration::from_millis(300)),
                Err(mpsc::RecvTimeoutError::Timeout),
                "a listener of the session's own entities was told of a peer's"
            );
        }

        #[cfg(feature = "unstable")]
        #[test]
        fn the_wait_of_a_listener_undeclaration_holds_for_a_callback_that_is_running() {
            let session = open(peer("a1b2f9")).wait().expect("opens");
            let publisher = session
                .declare_publisher("demo/m/w")
                .wait()
                .expect("declares");
            let (inside_tx, inside) = mpsc::channel();
            let (release_tx, release) = mpsc::channel::<()>();
            let release = std::sync::Mutex::new(release);
            let listener = publisher
                .matching_listener()
                .callback(move |_| {
                    let _ = inside_tx.send(());
                    let _ = release.lock().unwrap().recv_timeout(WAIT);
                })
                .wait()
                .expect("declares");
            // The status is told on the thread that declares the subscriber, which blocks, so it
            // is declared on one of its own.
            let declaring = session.clone();
            std::thread::spawn(move || {
                let _ = declaring.declare_subscriber("demo/m/w").wait();
            });
            inside.recv_timeout(WAIT).expect("the callback is running");
            let (done_tx, done) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = done_tx.send(listener.undeclare().wait_callbacks().wait());
            });
            assert!(
                done.recv_timeout(Duration::from_millis(300)).is_err(),
                "the undeclaration returned while a callback was running"
            );
            release_tx.send(()).expect("the callback is waiting");
            done.recv_timeout(WAIT)
                .expect("the undeclaration returned once the callback had")
                .expect("undeclares");
        }
    }

    /// What a subscriber's undeclaration waits for. Upstream's test of it (`callback_drop_on_undeclare`)
    /// gives the callback a call that takes a while and a drop that takes a while and then states
    /// that it ran, and asks that `wait_callbacks` return after both, whichever thread the sample
    /// was delivered on. `wait_callbacks` is the API of the `unstable` and `internal` builds.
    #[cfg(any(feature = "unstable", feature = "internal"))]
    mod subscriber_undeclaration {
        use std::{
            sync::{
                atomic::{AtomicBool, Ordering},
                Arc,
            },
            time::Duration,
        };

        use super::*;

        const WORK: Duration = Duration::from_millis(400);

        struct Slow {
            dropped: Arc<AtomicBool>,
        }

        impl Drop for Slow {
            fn drop(&mut self) {
                std::thread::sleep(WORK);
                self.dropped.store(true, Ordering::SeqCst);
            }
        }

        fn slow_callback() -> (impl Fn(Sample) + Send + Sync + 'static, Arc<AtomicBool>) {
            let dropped = Arc::new(AtomicBool::new(false));
            let slow = Slow {
                dropped: dropped.clone(),
            };
            (
                move |_sample: Sample| {
                    let _ = &slow;
                    std::thread::sleep(WORK);
                },
                dropped,
            )
        }

        /// A sample the session sends to itself from another thread is being delivered while
        /// the subscriber is undeclared: the wait returns after the call and the drop.
        #[test]
        fn the_wait_holds_for_the_call_and_the_drop_of_a_sample_the_session_sent_itself() {
            let session = open(peer("a1b2fa")).wait().expect("opens");
            let (callback, dropped) = slow_callback();
            let subscriber = session
                .declare_subscriber("demo/u/local")
                .callback(callback)
                .wait()
                .expect("declares");
            let putting = session.clone();
            std::thread::spawn(move || {
                putting.put("demo/u/local", "x").wait().expect("puts");
            });
            std::thread::sleep(Duration::from_millis(100));
            subscriber
                .undeclare()
                .wait_callbacks()
                .wait()
                .expect("undeclares");
            assert!(
                dropped.load(Ordering::SeqCst),
                "the undeclaration returned before the callback had been dropped"
            );
        }

        /// The same for the close of the session, which waits for the callbacks of every entity it
        /// has, a subscriber that runs in the background among them.
        #[test]
        fn the_wait_of_a_close_holds_for_the_callback_of_a_background_subscriber() {
            let session = open(peer("a1b2fb")).wait().expect("opens");
            let (callback, dropped) = slow_callback();
            session
                .declare_subscriber("demo/u/background")
                .callback(callback)
                .background()
                .wait()
                .expect("declares");
            let putting = session.clone();
            std::thread::spawn(move || {
                putting.put("demo/u/background", "x").wait().expect("puts");
            });
            std::thread::sleep(Duration::from_millis(100));
            session.close().wait_callbacks().wait().expect("closes");
            assert!(
                dropped.load(Ordering::SeqCst),
                "the close returned before the callback had been dropped"
            );
        }
    }

    /// A query nobody has answered ends with the session that asked it: the channel of its replies
    /// is disconnected when the session closes, and does not wait for the timeout of the query.
    mod unanswered_queries {
        use std::time::Duration;

        use super::*;

        #[test]
        fn the_channel_of_a_get_that_is_not_answered_ends_with_the_session() {
            let session = open(peer("a1b2fc")).wait().expect("opens");
            // Declared and never replied to, on the same session: the get stays under way.
            let _queryable = session
                .declare_queryable("demo/q/open")
                .wait()
                .expect("declares");
            let replies = session
                .get("demo/q/open")
                .timeout(Duration::from_secs(30))
                .wait()
                .expect("asks");
            assert!(!replies.is_disconnected(), "the query is under way");
            session.close().wait().expect("closes");
            assert!(
                replies.is_disconnected(),
                "the channel of a query that was not answered outlived its session"
            );
        }

        /// The undeclaration of a querier ends the gets the querier asked and none of the
        /// session's own, and the close of the session ends those. Turned red by a get of the
        /// session's asked for its querier's owner (`SessionInner::query`'s `owner`), or the
        /// other way round, which the undeclaration ends or leaves.
        #[test]
        fn a_querier_ends_only_its_own_gets_and_the_close_ends_the_sessions() {
            let session = open(peer("d3b0a5")).wait().expect("opens");
            let _queryable = session
                .declare_queryable("demo/q/owned")
                .wait()
                .expect("declares");
            let querier = session
                .declare_querier("demo/q/owned")
                .timeout(Duration::from_secs(30))
                .wait()
                .expect("declares");
            let of_querier = querier.get().wait().expect("asks");
            let of_session = session
                .get("demo/q/owned")
                .timeout(Duration::from_secs(30))
                .wait()
                .expect("asks");
            assert!(!of_querier.is_disconnected(), "CONTROL: under way");
            querier.undeclare().wait().expect("undeclares");
            assert!(of_querier.is_disconnected(), "the querier's get ended");
            assert!(
                !of_session.is_disconnected(),
                "the session's own get is still under way"
            );
            session.close().wait().expect("closes");
            assert!(of_session.is_disconnected(), "the session's get ended");
        }
    }

    /// The transports and the links a node holds, and the events of their opening and closing.
    #[cfg(feature = "unstable")]
    mod connectivity {
        use std::{sync::mpsc, time::Duration};

        use zenoh_protocol::core::{Reliability, WhatAmI};

        use super::*;

        /// How long a wait for what must come runs before the test fails as stalled: a guard
        /// against a hang, by which no outcome is judged.
        const WAIT: Duration = Duration::from_secs(5);

        pub(super) fn on(id: &str, listen: &str, connect: &str) -> Session {
            open(
                Config::from_json5(&format!(
                    r#"{{ id: "{id}", mode: "peer",
                          listen: {{ endpoints: [{listen}] }},
                          connect: {{ endpoints: [{connect}] }},
                          scouting: {{ multicast: {{ enabled: false }} }} }}"#
                ))
                .expect("a configuration zenoh reads"),
            )
            .wait()
            .expect("opens")
        }

        /// The node that listens, and the endpoint it listens on.
        pub(super) fn listening(id: &str) -> (Session, String) {
            let port = unautoselected_port();
            let endpoint = format!("tcp/127.0.0.1:{port}");
            (on(id, &format!(r#""{endpoint}""#), ""), endpoint)
        }

        pub(super) fn dialling(id: &str, endpoint: &str) -> Session {
            on(id, "", &format!(r#""{endpoint}""#))
        }

        /// `locator` as a group endpoint on the host's loopback interface. A group left to the
        /// default interface loops its members' datagrams back through a NIC, where a host
        /// firewall that drops inbound multicast never delivers them; on the loopback they stay
        /// on the host, as the crate's other group tests keep theirs.
        fn on_the_loopback(locator: &str) -> String {
            format!("{locator}#iface=lo")
        }

        fn transports(session: &Session) -> Vec<Transport> {
            session.info().transports().wait().collect()
        }

        fn links(session: &Session) -> Vec<Link> {
            session.info().links().wait().collect()
        }

        /// Every event of a transport listener as `Put|Delete zid`.
        fn transport_events() -> (
            impl Fn(TransportEvent) + Send + Sync + 'static,
            mpsc::Receiver<String>,
        ) {
            let (sender, received) = mpsc::channel();
            let sender = std::sync::Mutex::new(sender);
            (
                move |event: TransportEvent| {
                    let _ = sender.lock().unwrap().send(format!(
                        "{:?} {}",
                        event.kind(),
                        event.transport().zid()
                    ));
                },
                received,
            )
        }

        /// Every event of a link listener as `Put|Delete src dst`.
        fn link_events() -> (
            impl Fn(LinkEvent) + Send + Sync + 'static,
            mpsc::Receiver<String>,
        ) {
            let (sender, received) = mpsc::channel();
            let sender = std::sync::Mutex::new(sender);
            (
                move |event: LinkEvent| {
                    let _ = sender.lock().unwrap().send(format!(
                        "{:?} {} {}",
                        event.kind(),
                        event.link().src(),
                        event.link().dst()
                    ));
                },
                received,
            )
        }

        /// Everything a listener was told, read once its channel has ended: once the session has
        /// let go of its callback, as an undeclaration and a close do, after which it can be told
        /// nothing more. A callback never let go of fails the test as stalled.
        fn everything_told(told: &mpsc::Receiver<String>) -> Vec<String> {
            let mut all = Vec::new();
            loop {
                match told.recv_timeout(WAIT) {
                    Ok(event) => all.push(event),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return all,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        panic!("stalled: the listener's callback was never let go of: {all:?}")
                    }
                }
            }
        }

        /// Return once `session` holds a transport to the node `zid`, as a listener that asks for
        /// the history is told: by the history when the transport is open as it is declared, by
        /// the event of its opening when it opens after. What the session is told from then on
        /// is what a listener declared then is told.
        fn holding(session: &Session, zid: &str) {
            let (callback, told) = transport_events();
            let listener = session
                .info()
                .transport_events_listener()
                .history(true)
                .callback(callback)
                .wait()
                .expect("declares");
            let held = format!("Put {zid}");
            loop {
                let event = told
                    .recv_timeout(WAIT)
                    .unwrap_or_else(|_| panic!("stalled: no transport to {zid}"));
                if event == held {
                    break;
                }
            }
            listener.undeclare().wait().expect("undeclares");
        }

        #[test]
        fn a_session_lists_the_transport_and_the_link_it_holds_to_a_peer() {
            let (writer, endpoint) = listening("a1b2d0");
            let reader = dialling("a1b2d1", &endpoint);
            assert_eq!(connected(&reader, 1).1.len(), 1, "the nodes are linked");
            assert_eq!(connected(&writer, 1).1.len(), 1, "the nodes are linked");

            let held = transports(&reader);
            assert_eq!(held.len(), 1);
            let transport = &held[0];
            assert_eq!(transport.zid().to_string(), "a1b2d0");
            assert_eq!(transport.whatami(), WhatAmI::Peer);
            assert!(transport.is_qos(), "a session offers QoS");
            assert!(!transport.is_multicast());

            let held = links(&reader);
            assert_eq!(held.len(), 1);
            let link = &held[0];
            assert_eq!(link.zid().to_string(), "a1b2d0");
            assert_eq!(link.dst().to_string(), endpoint);
            assert!(link.src().to_string().starts_with("tcp/127.0.0.1:"));
            assert_ne!(link.src(), link.dst());
            assert_eq!(link.group(), None);
            assert!(link.mtu() > 0);
            assert!(link.is_streamed(), "tcp carries a stream");
            assert_eq!(link.auth_identifier(), None);
            // A transport that negotiated QoS reports all the priorities and the reliability of
            // its links.
            assert_eq!(link.priorities(), Some((0, 7)));
            assert_eq!(link.reliability(), Some(Reliability::Reliable));

            // The listening side holds the same link from the other end.
            let accepted = links(&writer);
            assert_eq!(accepted.len(), 1);
            assert_eq!(accepted[0].zid().to_string(), "a1b2d1");
            assert_eq!(accepted[0].src(), link.dst());
            assert_eq!(accepted[0].dst(), link.src());
        }

        /// A link of the engine's model, from the words of its ends.
        fn snapshot_link(
            src: &str,
            dst: &str,
            kind: Option<wz_session_core::link::LinkKind>,
        ) -> wz_session_core::face::LinkSnapshot {
            wz_session_core::face::LinkSnapshot {
                src: src.try_into().expect("a locator"),
                dst: dst.try_into().expect("a locator"),
                kind,
                interfaces: wz_session_core::link::InterfaceNames::listed(
                    wz_session_core::link::InterfaceBounds::BUILD,
                    ["eth0", "eth1"],
                ),
                mtu: 1200,
                group: None,
                cert_common_name: wz_session_core::credential_identity::held_common_name("alice")
                    .ok(),
                priorities: None,
                reliable: None,
                cause: wz_session_core::link::LinkCause::UNSTATED,
            }
        }

        fn snapshot_face(
            whatami: u8,
            is_qos: bool,
            links: Vec<wz_session_core::face::LinkSnapshot>,
        ) -> wz_session_core::face::FaceSnapshot {
            let mut zid = [0u8; 16];
            zid[..3].copy_from_slice(&[0xa1, 0xb2, 0xc3]);
            let mut held = wz_session_core::face::FaceLinks::new();
            for link in links {
                assert!(held.push(link), "a test face within the build's links");
            }
            wz_session_core::face::FaceSnapshot {
                zid,
                whatami,
                is_qos,
                is_multicast: false,
                is_shm: false,
                links: held,
                closed_whole: false,
            }
        }

        #[test]
        fn a_face_of_the_engine_is_the_transport_and_the_links_it_says() {
            use wz_session_core::link::LinkKind;

            let face = port_glue::face_of(&snapshot_face(
                2,
                true,
                vec![
                    snapshot_link(
                        "tls/10.0.0.1:7447",
                        "tls/10.0.0.2:5000",
                        Some(LinkKind::Tls),
                    ),
                    snapshot_link(
                        "quic/10.0.0.1:7447",
                        "quic/10.0.0.2:5000",
                        Some(LinkKind::QuicDatagram),
                    ),
                    snapshot_link("tcp/10.0.0.1:7447", "tcp/10.0.0.2:5000", None),
                ],
            ))
            .expect("a face");
            let transport = &face.transport;
            assert_eq!(
                *transport.zid(),
                ZenohId::try_from([0xa1, 0xb2, 0xc3].as_slice()).unwrap()
            );
            assert_eq!(transport.whatami(), WhatAmI::Client);
            assert!(transport.is_qos() && !transport.is_multicast());

            let [tls, datagram, unnamed] = face.links.as_slice() else {
                panic!("three links: {:?}", face.links);
            };
            // Every link carries the zid of its transport.
            assert!(face.links.iter().all(|link| link.zid() == transport.zid()));
            assert_eq!(tls.src().to_string(), "tls/10.0.0.1:7447");
            assert_eq!(tls.dst().to_string(), "tls/10.0.0.2:5000");
            assert_eq!(tls.mtu(), 1200);
            assert_eq!(tls.interfaces(), ["eth0", "eth1"]);
            assert!(tls.is_streamed());
            assert_eq!(tls.auth_identifier(), Some("alice"));
            assert_eq!(tls.reliability(), Some(Reliability::Reliable));
            assert_eq!(tls.priorities(), Some((0, 7)));
            // A datagram link neither streams nor delivers reliably, and a QUIC link is named by
            // the certificate of its peer as a TLS link is.
            assert!(!datagram.is_streamed());
            assert_eq!(datagram.auth_identifier(), Some("alice"));
            assert_eq!(datagram.reliability(), Some(Reliability::BestEffort));
            // A link whose driver cannot name its kind is none of that.
            assert!(!unnamed.is_streamed());
            assert_eq!(unnamed.auth_identifier(), None);
            assert_eq!(unnamed.reliability(), Some(Reliability::BestEffort));
        }

        #[test]
        fn a_face_without_qos_reports_neither_priorities_nor_reliability() {
            use wz_session_core::link::LinkKind;

            let face = port_glue::face_of(&snapshot_face(
                1,
                false,
                vec![snapshot_link(
                    "tcp/10.0.0.1:7447",
                    "tcp/10.0.0.2:5000",
                    Some(LinkKind::Tcp),
                )],
            ))
            .expect("a face");
            assert_eq!(face.transport.whatami(), WhatAmI::Peer);
            assert!(!face.transport.is_qos());
            assert_eq!(face.links.len(), 1);
            assert_eq!(face.links[0].priorities(), None);
            assert_eq!(face.links[0].reliability(), None);
            assert_eq!(
                face.links[0].auth_identifier(),
                None,
                "tcp presents no certificate"
            );
        }

        #[test]
        fn the_link_of_a_group_member_names_the_group_and_a_failed_lookup_is_no_interface() {
            use wz_session_core::face::GroupLink;
            use wz_session_core::link::LinkKind;

            let mut member = snapshot_link(
                "udp/10.0.0.1:7447",
                "udp/10.0.0.2:5000",
                Some(LinkKind::Udp),
            );
            member.group = Some(GroupLink::of_endpoint("udp/224.0.0.224:7446#iface=lo"));
            member.interfaces = None;
            let mut snapshot = snapshot_face(0, false, vec![member]);
            snapshot.is_multicast = true;
            let face = port_glue::face_of(&snapshot).expect("a face");
            assert_eq!(face.transport.whatami(), WhatAmI::Router);
            assert!(face.transport.is_multicast());
            let link = &face.links[0];
            assert_eq!(
                link.group().map(|group| group.to_string()),
                Some("udp/224.0.0.224:7446".to_owned())
            );
            assert!(
                link.interfaces().is_empty(),
                "upstream reads a failed lookup as no interface"
            );
        }

        #[test]
        fn what_the_api_cannot_hold_is_left_out_and_not_made_up() {
            use wz_session_core::link::LinkKind;

            // A role the wire form does not name is no transport.
            assert!(port_glue::face_of(&snapshot_face(3, true, vec![])).is_none());
            // A link whose locator is no locator is left out, the others stay.
            let face = port_glue::face_of(&snapshot_face(
                1,
                true,
                vec![
                    snapshot_link("not a locator", "tcp/10.0.0.2:5000", Some(LinkKind::Tcp)),
                    snapshot_link(
                        "tcp/10.0.0.1:7447",
                        "tcp/10.0.0.2:5000",
                        Some(LinkKind::Tcp),
                    ),
                ],
            ))
            .expect("a face");
            assert_eq!(face.links.len(), 1);
            assert_eq!(face.links[0].src().to_string(), "tcp/10.0.0.1:7447");
        }

        #[test]
        fn a_session_says_the_locators_it_listens_on() {
            let (listening, endpoint) = listening("a1b2e7");
            let said: Vec<String> = listening
                .info()
                .locators()
                .wait()
                .iter()
                .map(|locator| locator.to_string())
                .collect();
            assert_eq!(said, [endpoint]);
            // A port of 0 is the port the kernel gave, and a node that listens on nothing says none.
            let kernel_picked = on("a1b2e8", r#""tcp/127.0.0.1:0""#, "");
            let said = kernel_picked.info().locators().wait();
            assert_eq!(said.len(), 1);
            let text = said[0].to_string();
            assert!(
                text.starts_with("tcp/127.0.0.1:") && !text.ends_with(":0"),
                "{text}"
            );
            let alone = on("a1b2e9", "", "");
            assert!(alone.info().locators().wait().is_empty());
        }

        /// A listener that binds after the open returned is one the session listens on from then
        /// on, as the endpoint taken at the open and let go of later.
        #[test]
        fn a_listener_that_binds_late_is_listened_on_from_then() {
            let taken = unautoselected_listener();
            let port = taken.local_addr().expect("a bound socket's address").port();
            let session = open(
                Config::from_json5(&format!(
                    r#"{{ id: "a1b2ea", mode: "peer",
                          listen: {{ endpoints: ["tcp/127.0.0.1:{port}"], exit_on_failure: false,
                                     timeout_ms: -1,
                                     retry: {{ period_init_ms: 100, period_max_ms: 200,
                                              period_increase_factor: 2 }} }},
                          scouting: {{ multicast: {{ enabled: false }} }} }}"#
                ))
                .expect("a configuration zenoh reads"),
            )
            .wait()
            .expect("opens");
            assert!(
                session.info().locators().wait().is_empty(),
                "nothing is bound while the port is taken"
            );
            drop(taken);
            let deadline = std::time::Instant::now() + WAIT;
            let said = loop {
                let said: Vec<String> = session
                    .info()
                    .locators()
                    .wait()
                    .iter()
                    .map(|locator| locator.to_string())
                    .collect();
                if !said.is_empty() || std::time::Instant::now() > deadline {
                    break said;
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            assert_eq!(said, [format!("tcp/127.0.0.1:{port}")]);
        }

        #[test]
        fn a_session_with_no_peer_holds_no_transport_and_no_link() {
            let session = on("a1b2d2", "", "");
            assert!(transports(&session).is_empty());
            assert!(links(&session).is_empty());
        }

        #[test]
        fn the_links_of_a_transport_are_those_of_its_peer_and_its_kind() {
            let (hub, endpoint) = listening("a1b2d3");
            let first = dialling("a1b2d4", &endpoint);
            let second = dialling("a1b2d5", &endpoint);
            assert_eq!(connected(&hub, 2).1.len(), 2, "the nodes are linked");
            assert_eq!(links(&hub).len(), 2);

            let held = transports(&hub);
            assert_eq!(held.len(), 2);
            let of_first = held
                .iter()
                .find(|t| t.zid().to_string() == "a1b2d4")
                .expect("a transport to the first")
                .clone();
            let only: Vec<Link> = hub
                .info()
                .links()
                .transport(of_first.clone())
                .wait()
                .collect();
            assert_eq!(only.len(), 1);
            assert_eq!(only[0].zid().to_string(), "a1b2d4");

            // The same node as a multicast transport is another transport, and has no link here.
            let mut multicast = of_first;
            multicast.is_multicast = true;
            assert_eq!(
                hub.info().links().transport(multicast).wait().count(),
                0,
                "a multicast transport to the node is not the unicast one"
            );
            drop((first, second));
        }

        /// Two peers that listen on one multicast group are linked by it
        /// (`zenoh-test` @ `open_pairs_multicast`): the first is given the port by the system and
        /// lists the group's locator with it, the second listens on that locator, and what one
        /// publishes the other hears.
        #[test]
        fn peers_that_listen_on_one_multicast_group_hear_each_other() {
            let group = |id: &str, endpoint: &str| on(id, &format!(r#""{endpoint}""#), "");
            let first = group("a1b2e1", &on_the_loopback("udp/224.0.0.1:0"));
            let locator = first
                .info()
                .locators()
                .wait()
                .into_iter()
                .find(|locator| locator.protocol().as_str() == "udp")
                .expect("the group is listed among the locators of the node")
                .to_string();
            let second = group("a1b2e2", &on_the_loopback(&locator));
            let (sender, heard) = mpsc::channel();
            let sender = std::sync::Mutex::new(sender);
            let _subscriber = second
                .declare_subscriber("demo/multicast")
                .callback(move |sample| {
                    let _ = sender.lock().unwrap().send(
                        sample
                            .payload()
                            .try_to_string()
                            .expect("a text")
                            .into_owned(),
                    );
                })
                .wait()
                .expect("declares");
            // The members learn of each other by their beacons, and a publication before that
            // reaches nobody: it is made until one is heard.
            let deadline = std::time::Instant::now() + WAIT * 2;
            let told = loop {
                first.put("demo/multicast", "hello").wait().expect("puts");
                if let Ok(told) = heard.recv_timeout(Duration::from_millis(200)) {
                    break told;
                }
                assert!(std::time::Instant::now() < deadline, "the group is heard");
            };
            assert_eq!(told, "hello");
        }

        /// A peer on a multicast group lists each member of the group in the `sessions` of its
        /// admin space, after its unicast transports, as upstream does
        /// (`zenoh/src/net/runtime/adminspace.rs` @ `let transport_multicast_peer_to_json =`): the
        /// member's zid and role, the group, and one link, with none of the fields of a unicast
        /// row. The peer asks its own key, so the answer is also made inside the dispatch of its
        /// local plane.
        #[test]
        fn a_peer_on_a_group_lists_its_members_in_its_admin_space() {
            let member = |id: &str, endpoint: &str| {
                open(
                    Config::from_json5(&format!(
                        r#"{{ id: "{id}", mode: "peer",
                              listen: {{ endpoints: ["{endpoint}"] }},
                              scouting: {{ multicast: {{ enabled: false }} }},
                              adminspace: {{ enabled: true }} }}"#
                    ))
                    .expect("a configuration zenoh reads"),
                )
                .wait()
                .expect("opens")
            };
            let first = member("a1b2f1", &on_the_loopback("udp/224.0.0.1:0"));
            let locator = first
                .info()
                .locators()
                .wait()
                .into_iter()
                .find(|locator| locator.protocol().as_str() == "udp")
                .expect("the group is listed among the locators of the node")
                .to_string();
            let second = member("a1b2f2", &on_the_loopback(&locator));
            let second_zid = serde_json::json!(second.zid().to_string());
            let root = format!("@/{}/peer", first.zid());
            let sessions_of_first = || -> Vec<serde_json::Value> {
                let replies = first.get(root.as_str()).wait().expect("asks");
                let mut body = None;
                while let Ok(Some(reply)) = replies.recv_timeout(Duration::from_secs(2)) {
                    if let Ok(sample) = reply.result() {
                        body = Some(
                            sample
                                .payload()
                                .try_to_string()
                                .expect("a text")
                                .into_owned(),
                        );
                    }
                }
                let document: serde_json::Value =
                    serde_json::from_str(&body.expect("the root answers"))
                        .expect("a JSON document");
                document["sessions"].as_array().cloned().unwrap_or_default()
            };
            // The members learn of each other by their beacons: ask until the second is listed.
            let deadline = std::time::Instant::now() + WAIT * 2;
            let mut sessions = sessions_of_first();
            while !sessions.iter().any(|row| row["peer"] == second_zid)
                && std::time::Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(200));
                sessions = sessions_of_first();
            }
            let row = sessions
                .iter()
                .find(|row| row["peer"] == second_zid)
                .unwrap_or_else(|| panic!("the member is not listed: {sessions:?}"));
            assert_eq!(row["whatami"], serde_json::json!("peer"), "{row}");
            assert!(
                row["group"]
                    .as_str()
                    .is_some_and(|group| group.starts_with("udp/224.0.0.1:")),
                "the row names its group: {row}"
            );
            assert_eq!(row["links"].as_array().map(Vec::len), Some(1), "{row}");
            assert!(
                row.get("region").is_none() && row.get("shm").is_none(),
                "a member's row is not a unicast row: {row}"
            );
        }

        #[test]
        fn a_transport_listener_is_told_a_peer_opening_and_closing() {
            let (writer, endpoint) = listening("a1b2d6");
            let (callback, told) = transport_events();
            let _listener = writer
                .info()
                .transport_events_listener()
                .callback(callback)
                .wait()
                .expect("declares");
            let reader = dialling("a1b2d7", &endpoint);
            assert_eq!(told.recv_timeout(WAIT), Ok("Put a1b2d7".to_owned()));
            reader.close().wait().expect("closes");
            assert_eq!(told.recv_timeout(WAIT), Ok("Delete a1b2d7".to_owned()));
            // Nothing more up to the writer's close, which lets go of its listeners first.
            writer.close().wait().expect("closes");
            let more = everything_told(&told);
            assert!(more.is_empty(), "told after the peer left: {more:?}");
        }

        #[test]
        fn a_link_listener_is_told_a_link_added_before_the_transport_it_belongs_to_is_gone() {
            let (writer, endpoint) = listening("a1b2d8");
            let (link_callback, linked) = link_events();
            let _links = writer
                .info()
                .link_events_listener()
                .callback(link_callback)
                .wait()
                .expect("declares");
            let (transport_callback, transported) = transport_events();
            let _transports = writer
                .info()
                .transport_events_listener()
                .callback(transport_callback)
                .wait()
                .expect("declares");
            let reader = dialling("a1b2d9", &endpoint);
            let added = linked.recv_timeout(WAIT).expect("a link event");
            assert!(added.starts_with(&format!("Put {endpoint} tcp/127.0.0.1:")));
            assert_eq!(transported.recv_timeout(WAIT), Ok("Put a1b2d9".to_owned()));
            reader.close().wait().expect("closes");
            let removed = linked.recv_timeout(WAIT).expect("a link event");
            assert!(removed.starts_with(&format!("Delete {endpoint} tcp/127.0.0.1:")));
            assert_eq!(
                transported.recv_timeout(WAIT),
                Ok("Delete a1b2d9".to_owned())
            );
        }

        #[test]
        fn the_history_is_what_is_open_when_the_listener_is_declared() {
            let (writer, endpoint) = listening("a1b2da");
            let reader = dialling("a1b2db", &endpoint);
            holding(&writer, "a1b2db");
            let (transport_callback, transported) = transport_events();
            let (link_callback, linked) = link_events();
            let _transports = writer
                .info()
                .transport_events_listener()
                .history(true)
                .callback(transport_callback)
                .wait()
                .expect("declares");
            let _links = writer
                .info()
                .link_events_listener()
                .history(true)
                .callback(link_callback)
                .wait()
                .expect("declares");
            // The history is given before the declaration returns.
            assert_eq!(
                transported.try_recv(),
                Ok("Put a1b2db".to_owned()),
                "the transport that is open"
            );
            let link = linked.try_recv().expect("the link that is open");
            assert!(link.starts_with(&format!("Put {endpoint} tcp/127.0.0.1:")));

            // A listener without the history is told of what is open only when it changes, and
            // nothing changes up to the writer's close, which lets go of its listeners first.
            let (quiet_callback, quiet) = transport_events();
            let _quiet = writer
                .info()
                .transport_events_listener()
                .callback(quiet_callback)
                .wait()
                .expect("declares");
            writer.close().wait().expect("closes");
            let quiet = everything_told(&quiet);
            assert!(
                quiet.is_empty(),
                "a listener without the history was told {quiet:?}"
            );
            assert_eq!(
                (everything_told(&transported), everything_told(&linked)),
                (vec![], vec![]),
                "the history is told once"
            );
            drop(reader);
        }

        #[test]
        fn a_link_listener_for_a_transport_is_told_of_the_links_of_that_peer_only() {
            let (hub, endpoint) = listening("a1b2dc");
            let first = dialling("a1b2dd", &endpoint);
            holding(&hub, "a1b2dd");
            let of_first = transports(&hub).pop().expect("a transport to the first");
            let (callback, told) = link_events();
            let _listener = hub
                .info()
                .link_events_listener()
                .transport(of_first)
                .callback(callback)
                .wait()
                .expect("declares");
            // A listener of every link, declared before the second peer dials: what it is told
            // says that the hub has told its listeners of the second peer's link, and then of
            // the first's going.
            let (every_callback, every) = link_events();
            let _every = hub
                .info()
                .link_events_listener()
                .callback(every_callback)
                .wait()
                .expect("declares");
            let second = dialling("a1b2de", &endpoint);
            let added = every
                .recv_timeout(WAIT)
                .expect("the link of the second peer");
            assert!(added.starts_with(&format!("Put {endpoint} ")), "{added}");
            first.close().wait().expect("closes");
            let removed = every
                .recv_timeout(WAIT)
                .expect("the link of the first peer");
            assert!(
                removed.starts_with(&format!("Delete {endpoint} ")),
                "{removed}"
            );
            // The hub lets go of its listeners as it closes: what the first's listener was told
            // by then is everything it is told.
            hub.close().wait().expect("closes");
            assert_eq!(
                everything_told(&told),
                [removed],
                "the link of the second peer is not the first's"
            );
            drop(second);
        }

        #[test]
        fn an_undeclared_listener_is_told_nothing_and_cannot_be_undeclared_twice() {
            let (writer, endpoint) = listening("a1b2df");
            let (callback, told) = transport_events();
            let listener = writer
                .info()
                .transport_events_listener()
                .callback(callback)
                .wait()
                .expect("declares");
            let id = listener.inner.id;
            listener.undeclare().wait().expect("undeclares");
            let reader = dialling("a1b2e0", &endpoint);
            holding(&writer, "a1b2e0");
            // The undeclaration let go of the callback, so nothing is told it from then on.
            let heard = everything_told(&told);
            assert!(
                heard.is_empty(),
                "an undeclared listener was told {heard:?}"
            );
            let again = writer
                .downgrade()
                .undeclare_transport_events_listener_inner(id);
            assert!(
                again
                    .expect_err("a listener that is gone")
                    .to_string()
                    .starts_with("Unable to find TransportEventsListener"),
                "an id the session does not hold is named"
            );
            drop(reader);
        }

        #[test]
        fn an_undeclaration_that_waits_for_the_callbacks_returns_once_the_engine_has_let_go() {
            let (writer, _endpoint) = listening("a1b2e6");
            let (transport_callback, _transported) = transport_events();
            let (link_callback, _linked) = link_events();
            let transports = writer
                .info()
                .transport_events_listener()
                .callback(transport_callback)
                .wait()
                .expect("declares");
            let links = writer
                .info()
                .link_events_listener()
                .callback(link_callback)
                .wait()
                .expect("declares");
            // On a thread of its own, so that an undeclaration that never returns fails here and
            // does not hang the run.
            let (done, returned) = mpsc::channel();
            std::thread::spawn(move || {
                let transports = transports.undeclare().wait_callbacks().wait();
                let links = links.undeclare().wait_callbacks().wait();
                let _ = done.send((transports.is_ok(), links.is_ok()));
            });
            assert_eq!(returned.recv_timeout(WAIT), Ok((true, true)));
        }

        /// Two connected nodes, one of which closes with a listener of each kind declared on it in
        /// the background once it holds the link: everything its listeners are told, up to the
        /// close that lets go of them.
        fn told_while_closing(
            closing_the_dialler: bool,
            ids: (&str, &str),
        ) -> (Vec<String>, Vec<String>) {
            let (writer, endpoint) = listening(ids.0);
            let reader = dialling(ids.1, &endpoint);
            holding(&writer, ids.1);
            holding(&reader, ids.0);
            let session = if closing_the_dialler {
                &reader
            } else {
                &writer
            };
            let (transport_callback, transported) = transport_events();
            let (link_callback, linked) = link_events();
            session
                .info()
                .transport_events_listener()
                .callback(transport_callback)
                .background()
                .wait()
                .expect("declares");
            session
                .info()
                .link_events_listener()
                .callback(link_callback)
                .background()
                .wait()
                .expect("declares");
            session.close().wait().expect("closes");
            (everything_told(&transported), everything_told(&linked))
        }

        /// A listener declared once the session holds the link it accepted is told nothing of the
        /// link's arrival, which came before it, nor of its closing: an arrival is told to the
        /// listeners declared by the time the session lists the link, and not to one declared
        /// between that and the telling.
        #[test]
        fn a_listener_of_the_session_that_accepted_a_link_is_told_nothing_of_its_closing() {
            let told = told_while_closing(false, ("a1b2e1", "a1b2e2"));
            assert_eq!(told, (vec![], vec![]));
        }

        /// The engine tells a closing session of the faces it dialled, and the listeners are let
        /// go of before it does.
        #[test]
        fn a_listener_of_the_session_that_dialled_a_link_is_told_nothing_of_its_closing() {
            let told = told_while_closing(true, ("a1b2f1", "a1b2f2"));
            assert_eq!(told, (vec![], vec![]));
        }

        #[test]
        fn the_channel_of_a_listener_ends_with_its_session() {
            let (session, _endpoint) = listening("a1b2e5");
            let transports = session
                .info()
                .transport_events_listener()
                .with(flume::unbounded())
                .wait()
                .expect("declares");
            let links = session
                .info()
                .link_events_listener()
                .with(flume::unbounded())
                .wait()
                .expect("declares");
            session.close().wait().expect("closes");
            assert_eq!(
                transports.recv_timeout(WAIT),
                Err(flume::RecvTimeoutError::Disconnected),
                "the callback of a transport listener is let go with the session"
            );
            assert_eq!(
                links.recv_timeout(WAIT),
                Err(flume::RecvTimeoutError::Disconnected),
                "the callback of a link listener is let go with the session"
            );
        }

        #[test]
        fn a_closed_session_holds_nothing_and_takes_no_listener() {
            let (writer, endpoint) = listening("a1b2e3");
            let reader = dialling("a1b2e4", &endpoint);
            assert_eq!(connected(&reader, 1).1.len(), 1, "the nodes are linked");
            reader.close().wait().expect("closes");
            assert!(transports(&reader).is_empty());
            assert!(links(&reader).is_empty());
            let (callback, _told) = transport_events();
            let declared = reader
                .info()
                .transport_events_listener()
                .callback(callback)
                .wait();
            assert!(declared.is_err(), "a closed session takes no listener");
            drop(writer);
        }
    }

    /// What a session says of its configuration, and the version the crate names itself with.
    #[cfg(feature = "unstable")]
    mod configuration {
        use super::connectivity::on;

        /// A listener that cannot be bound is named in the words of upstream's link for the
        /// protocols whose words were read, without the metadata of the endpoint, and an unknown
        /// protocol keeps the generic words and does not borrow another's.
        #[test]
        fn a_listener_that_cannot_be_bound_is_named_in_the_words_of_its_link() {
            use super::super::open_document::listener_failure;
            assert!(listener_failure("tcp/8.8.8.8:8")
                .expect("tcp")
                .starts_with("Can not create a new TCP listener bound to 8.8.8.8:8"));
            assert!(listener_failure("quic/127.0.0.1:7447#iface=lo")
                .expect("quic")
                .starts_with("Can not create a new QUIC listener on 127.0.0.1:7447:"));
            assert_eq!(listener_failure("udp/127.0.0.1:7447"), None);
            assert_eq!(listener_failure("no-scheme"), None);
        }

        /// A list of an interceptor whose entries share an `id` fails the open with the words of
        /// upstream's check of that list, and a list whose ids differ, or whose entries state none,
        /// does not; the access control is judged only when it is enabled.
        #[test]
        fn a_repeated_id_in_an_interceptor_list_is_refused_in_upstreams_words() {
            fn refusal(key: &str, value: &str, extra: Option<(&str, &str)>) -> Option<String> {
                let mut config = crate::Config::default();
                config.insert_json5(key, value).expect("a key");
                if let Some((key, value)) = extra {
                    config.insert_json5(key, value).expect("a key");
                }
                let expanded = config.0.clone().expanded();
                let zid = expanded.id();
                let role = super::super::open_document::role_of(expanded.mode());
                let document = super::super::open_document::document_of(&expanded, role, &zid)
                    .expect("a document");
                // The error says where it was raised after its words (`... at file:line.`);
                // upstream's tests look for the words as a part of the message, so the words are
                // what is compared here.
                super::super::open_document::refuse_repeated_ids(&document)
                    .err()
                    .map(|error| {
                        let text = error.to_string();
                        text.split(" at ").next().unwrap_or(&text).to_owned()
                    })
            }
            let entry = |id: &str| {
                format!(
                    r#"{{ id: "{id}", flows: ["egress"], messages: ["put"], key_exprs: ["t/**"], size_limit: 10 }}"#
                )
            };
            let low_pass = |a: &str, b: &str| format!("[{}, {}]", entry(a), entry(b));
            assert_eq!(
                refusal("low_pass_filter", &low_pass("same", "same"), None).as_deref(),
                Some("Invalid low-pass filter config: id 'same' is repeated")
            );
            assert_eq!(refusal("low_pass_filter", &low_pass("a", "b"), None), None);
            let downsampling = |a: &str, b: &str| {
                format!(
                    r#"[{{ id: "{a}", flows: ["egress"], messages: ["put"], rules: [{{ key_expr: "t/**", freq: 1.0 }}] }},
                        {{ id: "{b}", flows: ["egress"], messages: ["put"], rules: [{{ key_expr: "t/**", freq: 1.0 }}] }}]"#
                )
            };
            assert_eq!(
                refusal("downsampling", &downsampling("same", "same"), None).as_deref(),
                Some("Invalid Downsampling config: id 'same' is repeated")
            );
            assert_eq!(refusal("downsampling", &downsampling("a", "b"), None), None);
            let rules = r#"[{ id: "r", key_exprs: ["t/**"], messages: ["put"], permission: "allow" },
                            { id: "r", key_exprs: ["u/**"], messages: ["put"], permission: "allow" }]"#;
            let access_control = |rules: &str, lists: &str| {
                format!(
                    r#"{{ enabled: true, default_permission: "deny", rules: {rules}, {lists} }}"#
                )
            };
            let others = r#"subjects: [{ id: "s", interfaces: ["lo"] }],
                            policies: [{ rules: ["r"], subjects: ["s"] }]"#;
            assert_eq!(
                refusal("access_control", &access_control(rules, others), None).as_deref(),
                Some("Rule id must be unique: id 'r' is repeated")
            );
            assert_eq!(
                refusal("access_control/rules", rules, None),
                None,
                "an access control that is not enabled is not built, and is not judged"
            );
            let one_rule =
                r#"[{ id: "r", key_exprs: ["t/**"], messages: ["put"], permission: "allow" }]"#;
            let policy = |policy: &str| {
                access_control(
                    one_rule,
                    &format!(r#"subjects: [{{ id: "s" }}], policies: [{policy}]"#),
                )
            };
            for (policy_text, words) in [
                (
                    r#"{ rules: ["missing"], subjects: ["s"] }"#,
                    "Rule 'missing' in policy #0 does not exist in rules list",
                ),
                (
                    r#"{ rules: ["r"], subjects: ["none"] }"#,
                    "Subject 'none' in policy #0 does not exist in subjects list",
                ),
                (
                    r#"{ rules: [], subjects: ["s"] }"#,
                    "Policy #0 is malformed: empty subjects or rules list",
                ),
                (
                    r#"{ rules: ["r"], subjects: [" "] }"#,
                    "Found empty subject id in policy #0",
                ),
            ] {
                assert_eq!(
                    refusal("access_control", &policy(policy_text), None).as_deref(),
                    Some(words)
                );
            }
            assert_eq!(
                refusal(
                    "access_control",
                    &policy(r#"{ rules: ["r"], subjects: ["s"] }"#),
                    None
                ),
                None,
                "a policy that names a rule and a subject that exist"
            );
            assert_eq!(
                refusal("access_control", &access_control("[]", others), None),
                None,
                "an empty list leaves the policy empty, which is no refusal"
            );
            // The three lists come together or the access control is no configuration, and that
            // is said before an id is looked at.
            assert_eq!(
                refusal("access_control", &access_control(rules, ""), None).as_deref(),
                Some("All ACL rules/subjects/policies config lists must be provided")
            );
            assert_eq!(
                refusal(
                    "access_control",
                    r#"{ enabled: true, default_permission: "deny" }"#,
                    None
                )
                .as_deref(),
                Some("All ACL rules/subjects/policies config lists must be provided")
            );
        }

        /// The document an open hands the plan is the whole configuration rendered, so every
        /// section a program sets has to come back out of the reader: a section it cannot read
        /// makes the open fail as "unreadable" with no key named. Upstream's own tests set the
        /// low pass filter, the access control, the downsampling and the authentication this way.
        /// A build made without a section's reader refuses it by that key, which is not that
        /// failure.
        #[test]
        fn the_document_of_a_section_a_program_sets_is_one_the_reader_accepts() {
            use wz_open_plan::zenoh_config::{
                config_key_in_build, ConfigIngestError, ZenohNodeConfig,
            };

            for (key, value) in [
                (
                    "low_pass_filter",
                    r#"[{ id: "a", flows: ["egress"], messages: ["put"], key_exprs: ["t/**"], size_limit: 10 }]"#,
                ),
                (
                    "downsampling",
                    r#"[{ id: "a", flows: ["egress"], messages: ["put"], rules: [{ key_expr: "t/**", freq: 1.0 }] }]"#,
                ),
                (
                    "access_control",
                    r#"{ enabled: false, default_permission: "allow" }"#,
                ),
                ("transport/auth/usrpwd", r#"{ user: "u", password: "p" }"#),
            ] {
                let mut config = crate::Config::default();
                config
                    .insert_json5(key, value)
                    .unwrap_or_else(|e| panic!("`{key}` is not a key of the configuration: {e}"));
                let expanded = config.0.clone().expanded();
                let zid = expanded.id();
                let role = super::super::open_document::role_of(expanded.mode());
                let document = super::super::open_document::document_of(&expanded, role, &zid)
                    .expect("a document");
                match ZenohNodeConfig::from_json5(&document.to_string()) {
                    Ok(_) => {}
                    // A section whose reader the build was made without is refused by its name,
                    // as the open refuses it: the cooperative engine's build reads no traffic
                    // policy yet (docs/design/tokio-engine-exit.md, 3.8 row 19).
                    Err(ConfigIngestError::NotInBuild { path, .. })
                        if path.starts_with(key) && !config_key_in_build(path) => {}
                    Err(error) => {
                        panic!("the document of `{key}` is refused by the reader: {error:?}")
                    }
                }
            }
        }

        /// A session reads the configuration it was opened with, by key and as a whole, as the
        /// values of its own and not of the default one.
        #[test]
        fn a_session_reads_the_configuration_it_was_opened_with() {
            let session = on("a1b2e0", "", "");
            let config = session.config();
            assert_eq!(config.get("id").expect("a key"), r#""a1b2e0""#);
            assert_eq!(config.get("mode").expect("a key"), r#""peer""#);
            assert_eq!(
                config.get_typed::<String>("mode").expect("a typed key"),
                "peer"
            );
            assert!(
                config.get_typed::<u64>("mode").is_err(),
                "a string is no number"
            );
            assert!(config.get("no/such/key").is_err());
            assert_eq!(config.queries_default_timeout_ms(), 10_000);
            assert!(config.to_json().contains(r#""mode":"peer""#));
            assert_eq!(config.to_string(), config.to_json());
        }

        /// A key of a plugin is written, and every handle of the session sees it; a key that is not
        /// a plugin's is refused and stays as it was.
        #[test]
        fn a_plugin_key_is_written_for_every_handle_and_another_key_is_refused() {
            let session = on("a1b2e1", "", "");
            let config = session.config();
            config
                .insert_json5("plugins/demo", "{ answer: 42 }")
                .expect("a plugin's key");
            assert_eq!(
                session.config().get("plugins/demo").expect("the write"),
                r#"{"answer":42}"#
            );
            assert_eq!(
                config.get_plugin_config("demo").expect("the plugin"),
                serde_json::json!({ "answer": 42 })
            );
            let refused = config.insert_json5("mode", r#""client""#).unwrap_err();
            assert!(refused
                .to_string()
                .contains("keys starting with `plugins/`"));
            assert_eq!(config.get("mode").expect("a key"), r#""peer""#);
        }

        /// Another session has a configuration of its own.
        #[test]
        fn each_session_has_its_own_configuration() {
            let (first, second) = (on("a1b2e2", "", ""), on("a1b2e3", "", ""));
            first
                .config()
                .insert_json5("plugins/only-first", "1")
                .expect("a plugin's key");
            assert!(first.config().get("plugins/only-first").is_ok());
            assert!(second.config().get("plugins/only-first").is_err());
            assert_eq!(second.config().get("id").expect("a key"), r#""a1b2e3""#);
        }

        /// The version is upstream's composition: `v`, the version of the crate, `-` and a commit of
        /// 40 digits (with `-modified` for a tree with changes), or `release`.
        #[test]
        fn the_version_names_the_crate_and_the_commit() {
            let rest = crate::GIT_VERSION
                .strip_prefix(concat!("v", env!("CARGO_PKG_VERSION"), "-"))
                .expect("the version of the crate");
            let digits = rest.strip_suffix("-modified").unwrap_or(rest);
            assert!(
                rest == "release"
                    || (digits.len() == 40 && digits.bytes().all(|b| b.is_ascii_hexdigit())),
                "{rest}"
            );
        }
    }

    /// The timestamp stack of a message: what the nodes record on it as it is published, routed and
    /// delivered.
    #[cfg(feature = "unstable")]
    mod instrumentation {
        use std::{sync::mpsc, time::Duration};

        use zenoh_protocol::core::WhatAmI;

        use super::{
            connectivity::{dialling, listening, on},
            *,
        };
        use crate::api::timestamp_stack::{
            InstrumentationTimestamp, InterceptionPoint, TimestampInstrumentation,
            TimestampInstrumentationBuilder, TimestampStack,
        };

        const WAIT: Duration = Duration::from_secs(5);

        fn at(points: &str) -> TimestampInstrumentation {
            TimestampInstrumentationBuilder::new()
                .set_send(points.contains('S'))
                .set_route(points.contains('R'))
                .set_receive(points.contains('E'))
                .build()
                .expect("a point to instrument")
        }

        /// A stack as the points it was recorded at and by whom: the id of the node for a UHLC
        /// timestamp and the text for a custom one.
        fn records(stack: &TimestampStack) -> Vec<String> {
            stack
                .records()
                .iter()
                .map(|record| match record.timestamp() {
                    InstrumentationTimestamp::UHLC(ts) => {
                        format!("{:?}:uhlc:{}", record.point(), ts.get_id())
                    }
                    InstrumentationTimestamp::Custom(bytes) => {
                        format!(
                            "{:?}:custom:{}",
                            record.point(),
                            String::from_utf8_lossy(bytes)
                        )
                    }
                })
                .collect()
        }

        /// The sender of a stack records on the samples a subscriber of the other node takes.
        fn taking(session: &Session) -> mpsc::Receiver<Sample> {
            let (sender, received) = mpsc::channel();
            let sender = std::sync::Mutex::new(sender);
            let subscriber = session
                .declare_subscriber("demo/**")
                .callback(move |sample| {
                    let _ = sender.lock().unwrap().send(sample);
                })
                .wait()
                .expect("declares");
            std::mem::forget(subscriber);
            received
        }

        fn stack_of(received: &mpsc::Receiver<Sample>) -> Option<Vec<String>> {
            let sample = received.recv_timeout(WAIT).expect("a sample");
            sample.timestamp_stack().map(records)
        }

        /// Two connected nodes, the second of which takes samples.
        fn pair(ids: (&str, &str)) -> (Session, Session, mpsc::Receiver<Sample>) {
            // The one that listens is the node that others route through.
            let (first, endpoint) = listening(ids.0);
            let second = dialling(ids.1, &endpoint);
            assert_eq!(connected(&first, 1).1.len(), 1, "the nodes are linked");
            let received = taking(&second);
            // The subscription of the second node reaches the first.
            std::thread::sleep(Duration::from_millis(500));
            (first, second, received)
        }

        #[test]
        fn a_message_that_is_not_instrumented_carries_no_stack() {
            let (first, _second, received) = pair(("a1b2c0", "a1b2c1"));
            first.put("demo/x", "v").wait().expect("puts");
            assert_eq!(stack_of(&received), None);
        }

        #[test]
        fn what_the_nodes_record_on_a_message_is_the_send_and_the_receive() {
            let (first, _second, received) = pair(("a1b2c2", "a1b2c3"));
            first
                .put("demo/x", "v")
                .timestamp_instrumentation(at("SE"))
                .wait()
                .expect("puts");
            assert_eq!(
                stack_of(&received),
                Some(vec![
                    "Send:uhlc:a1b2c2".to_owned(),
                    "Receive:uhlc:a1b2c3".to_owned()
                ])
            );
            // A point that is not asked for is not recorded.
            first
                .put("demo/x", "v")
                .timestamp_instrumentation(at("S"))
                .wait()
                .expect("puts");
            assert_eq!(
                stack_of(&received),
                Some(vec!["Send:uhlc:a1b2c2".to_owned()])
            );
            first
                .put("demo/x", "v")
                .timestamp_instrumentation(at("E"))
                .wait()
                .expect("puts");
            assert_eq!(
                stack_of(&received),
                Some(vec!["Receive:uhlc:a1b2c3".to_owned()])
            );
        }

        #[test]
        fn each_node_that_routes_a_message_records_it() {
            let (first, _second, received) = pair(("a1b2c4", "a1b2c5"));
            first
                .put("demo/x", "v")
                .timestamp_instrumentation(at("SRE"))
                .wait()
                .expect("puts");
            assert_eq!(
                stack_of(&received),
                Some(vec![
                    "Send:uhlc:a1b2c4".to_owned(),
                    "Route:uhlc:a1b2c4".to_owned(),
                    "Route:uhlc:a1b2c5".to_owned(),
                    "Receive:uhlc:a1b2c5".to_owned(),
                ])
            );
        }

        #[test]
        fn a_delete_carries_its_stack_as_a_put_does() {
            let (first, _second, received) = pair(("a1b2c6", "a1b2c7"));
            first
                .delete("demo/x")
                .timestamp_instrumentation(at("SE"))
                .wait()
                .expect("deletes");
            let sample = received.recv_timeout(WAIT).expect("a sample");
            assert_eq!(sample.kind(), SampleKind::Delete);
            assert_eq!(
                sample.timestamp_stack().map(records),
                Some(vec![
                    "Send:uhlc:a1b2c6".to_owned(),
                    "Receive:uhlc:a1b2c7".to_owned()
                ])
            );
        }

        /// The session's own subscribers are not reached through its routing: no route is recorded
        /// for them, where the message that leaves the node has one.
        #[test]
        fn the_session_own_subscriber_is_given_a_stack_with_no_route() {
            let session = on("a1b2c8", "", "");
            let received = taking(&session);
            session
                .put("demo/x", "v")
                .timestamp_instrumentation(at("SRE"))
                .wait()
                .expect("puts");
            assert_eq!(
                stack_of(&received),
                Some(vec![
                    "Send:uhlc:a1b2c8".to_owned(),
                    "Receive:uhlc:a1b2c8".to_owned()
                ])
            );
        }

        #[test]
        fn a_callback_gives_the_timestamps_the_nodes_record() {
            let open_with = |id: &str, text: &'static str, connect: &str| {
                let config = Config::from_json5(&format!(
                    r#"{{ id: "{id}", mode: "peer",
                          listen: {{ endpoints: [{}] }},
                          connect: {{ endpoints: [{connect}] }},
                          scouting: {{ multicast: {{ enabled: false }} }} }}"#,
                    if connect.is_empty() {
                        r#""tcp/127.0.0.1:0""#
                    } else {
                        ""
                    }
                ))
                .expect("a configuration zenoh reads");
                open(config)
                    .with_timestamp_callback(move |context| {
                        assert_eq!(context.whatami, WhatAmI::Peer);
                        format!("{text}@{}", context.zid).into_bytes()
                    })
                    .wait()
                    .expect("opens")
            };
            let (first, endpoint) = {
                let port = unautoselected_port();
                let endpoint = format!("tcp/127.0.0.1:{port}");
                let config = Config::from_json5(&format!(
                    r#"{{ id: "a1b2c9", mode: "peer", listen: {{ endpoints: ["{endpoint}"] }},
                          scouting: {{ multicast: {{ enabled: false }} }} }}"#
                ))
                .expect("a configuration zenoh reads");
                let session = open(config)
                    .with_timestamp_callback(|context| {
                        format!("first@{}", context.zid).into_bytes()
                    })
                    .wait()
                    .expect("opens");
                (session, endpoint)
            };
            let second = open_with("a1b2ca", "second", &format!(r#""{endpoint}""#));
            assert_eq!(connected(&second, 1).1.len(), 1, "the nodes are linked");
            let received = taking(&second);
            std::thread::sleep(Duration::from_millis(500));
            first
                .put("demo/x", "v")
                .timestamp_instrumentation(at("SE"))
                .wait()
                .expect("puts");
            assert_eq!(
                stack_of(&received),
                Some(vec![
                    "Send:custom:first@a1b2c9".to_owned(),
                    "Receive:custom:second@a1b2ca".to_owned()
                ])
            );
        }

        /// A queryable of `demo/q/**` that sends the stack of each query it is given, and answers
        /// it with a reply, or with an error on a key that ends in `err`.
        fn answering(session: &Session) -> mpsc::Receiver<Option<Vec<String>>> {
            let (sender, received) = mpsc::channel();
            let sender = std::sync::Mutex::new(sender);
            let queryable = session
                .declare_queryable("demo/q/**")
                .callback(move |query| {
                    let _ = sender
                        .lock()
                        .unwrap()
                        .send(query.timestamp_stack().map(records));
                    if query.key_expr().as_str().ends_with("err") {
                        query.reply_err("e").wait().expect("replies");
                    } else {
                        query
                            .reply(query.key_expr().clone(), "v")
                            .wait()
                            .expect("replies");
                    }
                })
                .wait()
                .expect("declares");
            std::mem::forget(queryable);
            received
        }

        /// The stack of each reply to a get on `key` instrumented at `points` (none for no
        /// point), and whether the reply is an error.
        fn asked(session: &Session, key: &str, points: &str) -> Vec<(bool, Option<Vec<String>>)> {
            let instrumentation = (!points.is_empty()).then(|| at(points));
            session
                .get(key)
                .timestamp_instrumentation(instrumentation)
                .timeout(WAIT)
                .wait()
                .expect("asks")
                .iter()
                .map(|reply| match reply.result() {
                    Ok(sample) => (false, sample.timestamp_stack().map(records)),
                    Err(error) => (true, error.timestamp_stack().map(records)),
                })
                .collect()
        }

        /// Two connected nodes, the second of which answers `demo/q/**`.
        fn answering_pair(
            ids: (&str, &str),
        ) -> (Session, Session, mpsc::Receiver<Option<Vec<String>>>) {
            let (first, endpoint) = listening(ids.0);
            let second = dialling(ids.1, &endpoint);
            assert_eq!(connected(&first, 1).1.len(), 1, "the nodes are linked");
            let received = answering(&second);
            // The queryable of the second node reaches the first.
            std::thread::sleep(Duration::from_millis(500));
            (first, second, received)
        }

        fn of(points: &[&str]) -> Option<Vec<String>> {
            Some(points.iter().map(|point| (*point).to_owned()).collect())
        }

        #[test]
        fn a_query_that_is_not_instrumented_nor_its_reply_carries_a_stack() {
            let (first, _second, queried) = answering_pair(("a1b2d0", "a1b2d1"));
            assert_eq!(asked(&first, "demo/q/x", ""), vec![(false, None)]);
            assert_eq!(queried.recv_timeout(WAIT).expect("a query"), None);
        }

        /// The queryable is given the stack of the get, with the receive of its node; the reply
        /// starts from it, records its send, and is given to the getter with its receive.
        #[test]
        fn a_query_and_its_reply_are_recorded_by_the_nodes_they_cross() {
            let (first, _second, queried) = answering_pair(("a1b2d2", "a1b2d3"));
            assert_eq!(
                asked(&first, "demo/q/x", "SE"),
                vec![(
                    false,
                    of(&[
                        "Send:uhlc:a1b2d2",
                        "Receive:uhlc:a1b2d3",
                        "Send:uhlc:a1b2d3",
                        "Receive:uhlc:a1b2d2",
                    ])
                )]
            );
            assert_eq!(
                queried.recv_timeout(WAIT).expect("a query"),
                of(&["Send:uhlc:a1b2d2", "Receive:uhlc:a1b2d3"])
            );
        }

        #[test]
        fn each_node_that_routes_a_query_and_its_reply_records_it() {
            let (first, _second, queried) = answering_pair(("a1b2d4", "a1b2d5"));
            assert_eq!(
                asked(&first, "demo/q/x", "SRE"),
                vec![(
                    false,
                    of(&[
                        "Send:uhlc:a1b2d4",
                        "Route:uhlc:a1b2d4",
                        "Route:uhlc:a1b2d5",
                        "Receive:uhlc:a1b2d5",
                        "Send:uhlc:a1b2d5",
                        "Route:uhlc:a1b2d5",
                        "Route:uhlc:a1b2d4",
                        "Receive:uhlc:a1b2d4",
                    ])
                )]
            );
            assert_eq!(
                queried.recv_timeout(WAIT).expect("a query"),
                of(&[
                    "Send:uhlc:a1b2d4",
                    "Route:uhlc:a1b2d4",
                    "Route:uhlc:a1b2d5",
                    "Receive:uhlc:a1b2d5",
                ])
            );
        }

        #[test]
        fn an_error_reply_carries_the_stack_as_a_reply_does() {
            let (first, _second, queried) = answering_pair(("a1b2d6", "a1b2d7"));
            assert_eq!(
                asked(&first, "demo/q/err", "SE"),
                vec![(
                    true,
                    of(&[
                        "Send:uhlc:a1b2d6",
                        "Receive:uhlc:a1b2d7",
                        "Send:uhlc:a1b2d7",
                        "Receive:uhlc:a1b2d6",
                    ])
                )]
            );
            assert!(queried.recv_timeout(WAIT).expect("a query").is_some());
        }

        /// A query of the session's own queryable is not routed, and neither is its reply.
        #[test]
        fn a_query_of_the_session_own_queryable_has_no_route() {
            let session = on("a1b2d8", "", "");
            let queried = answering(&session);
            assert_eq!(
                asked(&session, "demo/q/x", "SRE"),
                vec![(
                    false,
                    of(&[
                        "Send:uhlc:a1b2d8",
                        "Receive:uhlc:a1b2d8",
                        "Send:uhlc:a1b2d8",
                        "Receive:uhlc:a1b2d8",
                    ])
                )]
            );
            assert_eq!(
                queried.recv_timeout(WAIT).expect("a query"),
                of(&["Send:uhlc:a1b2d8", "Receive:uhlc:a1b2d8"])
            );
        }

        #[test]
        fn a_callback_gives_the_timestamps_of_a_query_and_its_reply() {
            let open_with = |id: &str, text: &'static str, listen: &str, connect: &str| {
                let config = Config::from_json5(&format!(
                    r#"{{ id: "{id}", mode: "peer",
                          listen: {{ endpoints: [{listen}] }},
                          connect: {{ endpoints: [{connect}] }},
                          scouting: {{ multicast: {{ enabled: false }} }} }}"#
                ))
                .expect("a configuration zenoh reads");
                open(config)
                    .with_timestamp_callback(move |context| {
                        format!("{text}@{}", context.zid).into_bytes()
                    })
                    .wait()
                    .expect("opens")
            };
            let port = unautoselected_port();
            let endpoint = format!(r#""tcp/127.0.0.1:{port}""#);
            let first = open_with("a1b2d9", "first", &endpoint, "");
            let second = open_with("a1b2da", "second", r#""tcp/127.0.0.1:0""#, &endpoint);
            assert_eq!(connected(&first, 1).1.len(), 1, "the nodes are linked");
            let queried = answering(&second);
            std::thread::sleep(Duration::from_millis(500));
            assert_eq!(
                asked(&first, "demo/q/x", "SE"),
                vec![(
                    false,
                    of(&[
                        "Send:custom:first@a1b2d9",
                        "Receive:custom:second@a1b2da",
                        "Send:custom:second@a1b2da",
                        "Receive:custom:first@a1b2d9",
                    ])
                )]
            );
            assert_eq!(
                queried.recv_timeout(WAIT).expect("a query"),
                of(&["Send:custom:first@a1b2d9", "Receive:custom:second@a1b2da"])
            );
        }

        /// A reply is received when it arrives, and not when the final lets a `Latest` query go
        /// of it: upstream records the receive at the top of `send_response`, ahead of the
        /// consolidation. The callback numbers every record the node makes, so the receive of
        /// the first reply is before the send of the second only when it was recorded on arrival.
        #[test]
        fn a_reply_a_latest_query_holds_back_is_received_when_it_arrives() {
            use std::sync::{
                atomic::{AtomicU64, Ordering},
                Arc,
            };

            let clock = Arc::new(AtomicU64::new(0));
            let session = open(
                Config::from_json5(
                    r#"{ id: "a1b2db", mode: "peer", scouting: { multicast: { enabled: false } } }"#,
                )
                .expect("a configuration zenoh reads"),
            )
            .with_timestamp_callback({
                let clock = Arc::clone(&clock);
                move |_| clock.fetch_add(1, Ordering::SeqCst).to_string().into_bytes()
            })
            .wait()
            .expect("opens");
            let queryable = session
                .declare_queryable("demo/q/**")
                .callback(|query| {
                    for key in ["demo/q/a", "demo/q/b"] {
                        query.reply(key, "v").wait().expect("replies");
                    }
                })
                .wait()
                .expect("declares");
            let replies = session
                .get("demo/q/*")
                .consolidation(ConsolidationMode::Latest)
                .timestamp_instrumentation(at("SE"))
                .timeout(WAIT)
                .wait()
                .expect("asks");
            let replies: Vec<_> = replies.iter().collect();
            // The point and the tick of each record of the reply on `key`.
            let ticks = |key: &str| -> Vec<(String, u64)> {
                let sample = replies
                    .iter()
                    .filter_map(|reply| reply.result().ok())
                    .find(|sample| sample.key_expr().as_str() == key)
                    .expect("a reply on the key");
                sample
                    .timestamp_stack()
                    .map(records)
                    .expect("a reply with a stack")
                    .iter()
                    .map(|record| {
                        let (point, tick) = record.rsplit_once(':').expect("a custom record");
                        (point.to_owned(), tick.parse().expect("a tick"))
                    })
                    .collect()
            };
            let (first, second) = (ticks("demo/q/a"), ticks("demo/q/b"));
            for stack in [&first, &second] {
                assert_eq!(
                    stack
                        .iter()
                        .map(|(point, _)| point.as_str())
                        .collect::<Vec<_>>(),
                    [
                        "Send:custom",
                        "Receive:custom",
                        "Send:custom",
                        "Receive:custom"
                    ],
                    "the query's send and receive, then the reply's"
                );
            }
            assert!(
                first[3].1 < second[2].1,
                "the first reply was received at tick {} but the second was sent at tick {}: \
                 the receive was recorded after the replies were released",
                first[3].1,
                second[2].1
            );
            assert!(second[3].1 > second[2].1);
            drop(queryable);
        }

        #[test]
        fn a_callback_that_gives_nothing_records_nothing() {
            let config = Config::from_json5(
                r#"{ id: "a1b2cb", mode: "peer", scouting: { multicast: { enabled: false } } }"#,
            )
            .expect("a configuration zenoh reads");
            let session = open(config)
                .with_timestamp_callback(|_| Vec::new())
                .wait()
                .expect("opens");
            let received = taking(&session);
            session
                .put("demo/x", "v")
                .timestamp_instrumentation(at("SE"))
                .wait()
                .expect("puts");
            assert_eq!(stack_of(&received), Some(Vec::<String>::new()));
        }

        #[test]
        fn the_points_asked_for_are_those_of_the_stack() {
            let session = on("a1b2cc", "", "");
            let received = taking(&session);
            session
                .put("demo/x", "v")
                .timestamp_instrumentation(at("SE"))
                .wait()
                .expect("puts");
            let sample = received.recv_timeout(WAIT).expect("a sample");
            let instrumentation = sample.timestamp_stack().expect("a stack").instrumentation();
            assert!(instrumentation.is_instrumented(InterceptionPoint::Send));
            assert!(!instrumentation.is_instrumented(InterceptionPoint::Route));
            assert!(instrumentation.is_instrumented(InterceptionPoint::Receive));
        }
    }

    /// The liveliness of the tokens a node declares, as another node reads it.
    mod liveliness {
        use std::{sync::mpsc, time::Duration};

        use super::*;

        const WAIT: Duration = Duration::from_secs(5);

        /// Two connected nodes: the one that declares tokens and the one that watches them.
        fn pair(ids: (&str, &str)) -> (Session, Session) {
            let (writer, reader, ()) = pair_after(ids, |_| {});
            (writer, reader)
        }

        /// [`pair`], with `before_dial` given the listening node before the other one dials it; what
        /// it returns is kept by the caller for as long as it wants the node to hold it.
        fn pair_after<T>(
            ids: (&str, &str),
            before_dial: impl FnOnce(&Session) -> T,
        ) -> (Session, Session, T) {
            let port = unautoselected_port();
            let on = |id: &str, listen: &str, connect: &str| {
                open(
                    Config::from_json5(&format!(
                        r#"{{ id: "{id}", mode: "peer",
                              listen: {{ endpoints: [{listen}] }},
                              connect: {{ endpoints: [{connect}] }},
                              scouting: {{ multicast: {{ enabled: false }} }} }}"#
                    ))
                    .expect("a configuration zenoh reads"),
                )
                .wait()
                .expect("opens")
            };
            let writer = on(ids.0, &format!(r#""tcp/127.0.0.1:{port}""#), "");
            let kept = before_dial(&writer);
            let reader = on(ids.1, "", &format!(r#""tcp/127.0.0.1:{port}""#));
            assert_eq!(connected(&reader, 1).1.len(), 1, "the nodes are linked");
            (writer, reader, kept)
        }

        /// Every change a liveliness subscriber is told of, as `key kind`.
        fn changes() -> (
            impl Fn(Sample) + Send + Sync + 'static,
            mpsc::Receiver<String>,
        ) {
            let (sender, received) = mpsc::channel();
            let sender = std::sync::Mutex::new(sender);
            (
                move |sample: Sample| {
                    let _ = sender.lock().unwrap().send(format!(
                        "{} {:?} {}",
                        sample.key_expr(),
                        sample.kind(),
                        sample.payload().len()
                    ));
                },
                received,
            )
        }

        #[test]
        fn a_token_of_another_node_is_told_alive_and_gone_to_a_liveliness_subscriber() {
            let (writer, reader) = pair(("a1b2c9", "a1b2ca"));
            let (callback, told) = changes();
            let _subscriber = reader
                .liveliness()
                .declare_subscriber("demo/l/**")
                .callback(callback)
                .wait()
                .expect("declares");
            let token = writer
                .liveliness()
                .declare_token("demo/l/a")
                .wait()
                .expect("declares");
            assert_eq!(told.recv_timeout(WAIT), Ok("demo/l/a Put 0".to_owned()));
            // A token that does not meet the key of the subscriber is not told.
            let _apart = writer
                .liveliness()
                .declare_token("demo/other")
                .wait()
                .expect("declares");
            token.undeclare().wait().expect("undeclares");
            assert_eq!(told.recv_timeout(WAIT), Ok("demo/l/a Delete 0".to_owned()));
            assert_eq!(
                told.recv_timeout(Duration::from_millis(200)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
        }

        /// Two tokens of another node on one key are one key alive to a liveliness subscriber of
        /// the registry: told alive with the first and gone with the last, as upstream's routing
        /// tables tell a session of a key once however many tokens sit on it. The subscriber's
        /// callback is minted for the face's leg once and keeps what it was told there. Turned red
        /// by a leg minted afresh for each change.
        #[test]
        fn two_tokens_of_another_node_on_one_key_are_told_as_one() {
            let (writer, reader) = pair(("a1b2d8", "a1b2d9"));
            let (callback, told) = changes();
            let _subscriber = reader
                .liveliness()
                .declare_subscriber("demo/l/t")
                .callback(callback)
                .wait()
                .expect("declares");
            let first = writer
                .liveliness()
                .declare_token("demo/l/t")
                .wait()
                .expect("declares");
            assert_eq!(told.recv_timeout(WAIT), Ok("demo/l/t Put 0".to_owned()));
            let second = writer
                .liveliness()
                .declare_token("demo/l/t")
                .wait()
                .expect("declares");
            first.undeclare().wait().expect("undeclares");
            assert_eq!(
                told.recv_timeout(Duration::from_millis(300)),
                Err(mpsc::RecvTimeoutError::Timeout),
                "CONTROL: the key is still alive with the second token"
            );
            second.undeclare().wait().expect("undeclares");
            assert_eq!(told.recv_timeout(WAIT), Ok("demo/l/t Delete 0".to_owned()));
        }

        #[test]
        fn the_history_of_a_liveliness_subscriber_is_the_tokens_already_alive() {
            let (writer, reader) = pair(("a1b2cb", "a1b2cc"));
            let _first = writer
                .liveliness()
                .declare_token("demo/l/h1")
                .wait()
                .expect("declares");
            let _second = writer
                .liveliness()
                .declare_token("demo/l/h2")
                .wait()
                .expect("declares");
            std::thread::sleep(Duration::from_millis(300));
            let (with, with_told) = changes();
            let _with = reader
                .liveliness()
                .declare_subscriber("demo/l/*")
                .history(true)
                .callback(with)
                .wait()
                .expect("declares");
            let mut seen = vec![
                with_told.recv_timeout(WAIT).expect("a token"),
                with_told.recv_timeout(WAIT).expect("a token"),
            ];
            seen.sort();
            assert_eq!(seen, ["demo/l/h1 Put 0", "demo/l/h2 Put 0"]);
            let (without, without_told) = changes();
            let _without = reader
                .liveliness()
                .declare_subscriber("demo/l/*")
                .callback(without)
                .wait()
                .expect("declares");
            assert_eq!(
                without_told.recv_timeout(Duration::from_millis(300)),
                Err(mpsc::RecvTimeoutError::Timeout),
                "without history only what changes is told"
            );
        }

        #[test]
        fn a_token_dropped_or_of_a_session_that_closes_is_told_gone() {
            let (writer, reader) = pair(("a1b2cd", "a1b2ce"));
            let (callback, told) = changes();
            let _subscriber = reader
                .liveliness()
                .declare_subscriber("demo/l/d/**")
                .callback(callback)
                .wait()
                .expect("declares");
            let dropped = writer
                .liveliness()
                .declare_token("demo/l/d/1")
                .wait()
                .expect("declares");
            let closed = writer
                .liveliness()
                .declare_token("demo/l/d/2")
                .wait()
                .expect("declares");
            let mut alive = vec![
                told.recv_timeout(WAIT).expect("a token"),
                told.recv_timeout(WAIT).expect("a token"),
            ];
            alive.sort();
            assert_eq!(alive, ["demo/l/d/1 Put 0", "demo/l/d/2 Put 0"]);
            drop(dropped);
            assert_eq!(
                told.recv_timeout(WAIT),
                Ok("demo/l/d/1 Delete 0".to_owned())
            );
            assert_eq!(writer.0.tokens().len(), 1);
            writer.close().wait().expect("closes");
            assert_eq!(writer.0.tokens().len(), 0);
            assert_eq!(
                told.recv_timeout(WAIT),
                Ok("demo/l/d/2 Delete 0".to_owned())
            );
            closed
                .undeclare()
                .wait()
                .expect("no error on a closed session");
            let error = writer
                .liveliness()
                .declare_token("demo/l/d/3")
                .wait()
                .expect_err("a closed session");
            assert!(error.downcast_ref::<SessionClosedError>().is_some());
        }

        #[test]
        fn a_get_is_answered_with_the_tokens_that_are_alive_and_ends() {
            let (writer, reader) = pair(("a1b2cf", "a1b2d0"));
            let first = writer
                .liveliness()
                .declare_token("demo/l/g/1")
                .wait()
                .expect("declares");
            let _second = writer
                .liveliness()
                .declare_token("demo/l/g/2")
                .wait()
                .expect("declares");
            let _apart = writer
                .liveliness()
                .declare_token("demo/other")
                .wait()
                .expect("declares");
            std::thread::sleep(Duration::from_millis(300));
            let keys = |replies: crate::api::handlers::FifoChannelHandler<Reply>| {
                let mut keys: Vec<String> = replies
                    .iter()
                    .map(|reply| {
                        let sample = reply.into_result().expect("a sample");
                        format!("{} {:?}", sample.key_expr(), sample.kind())
                    })
                    .collect();
                keys.sort();
                keys
            };
            assert_eq!(
                keys(reader.liveliness().get("demo/l/g/*").wait().expect("asks")),
                ["demo/l/g/1 Put", "demo/l/g/2 Put"]
            );
            first.undeclare().wait().expect("undeclares");
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(
                keys(reader.liveliness().get("demo/l/g/*").wait().expect("asks")),
                ["demo/l/g/2 Put"]
            );
            assert!(keys(
                reader
                    .liveliness()
                    .get("demo/none/**")
                    .wait()
                    .expect("asks")
            )
            .is_empty());
        }

        /// A get that its peer does not end is ended by its timeout, as upstream ends one
        /// (`zenoh/src/api/session.rs` @ `Timeout on liveliness query {}! Send error and close.`):
        /// with an error reply `Timeout` encoded as a string, after which the channel of the
        /// handler closes. The peer is kept from ending it by holding the thread that reads its
        /// link inside a transport listener's callback (the callback of a subscriber runs on a task
        /// of its own, off that thread), so the interest of the get waits unread; a timeout of
        /// nothing is an instant one, and ends the same way.
        #[cfg(feature = "unstable")]
        #[test]
        fn a_get_that_a_peer_does_not_end_is_ended_by_its_timeout_with_an_error_reply() {
            let (entered_tx, entered) = mpsc::channel();
            let entered_tx = std::sync::Mutex::new(entered_tx);
            let (release_tx, release) = mpsc::channel::<()>();
            let release = std::sync::Mutex::new(release);
            let (_held, asker, _holder) = pair_after(("a1b2d7", "a1b2d8"), |held| {
                held.info()
                    .transport_events_listener()
                    .history(false)
                    .callback(move |_| {
                        let _ = entered_tx.lock().unwrap().send(());
                        // Returns at once when the test lets go of the sender.
                        let _ = release.lock().unwrap().recv();
                    })
                    .wait()
                    .expect("declares")
            });
            entered
                .recv_timeout(WAIT)
                .expect("the thread that reads the link is held");
            // The peer is listed once its INIT is read, before the transport is open and a get can
            // be sent over it: a get asked until then has no peer to wait for, and its channel
            // closes at once with no reply. It is asked again until the peer holds it.
            let deadline = std::time::Instant::now() + WAIT;
            let timeout_of = |timeout: Duration| loop {
                let started = std::time::Instant::now();
                let replies = asker
                    .liveliness()
                    .get("demo/l/**")
                    .timeout(timeout)
                    .wait()
                    .expect("asks");
                let reply = match replies.recv_timeout(WAIT) {
                    Ok(Some(reply)) => reply,
                    Ok(None) => panic!("the get timed out with a reply"),
                    // The channel closed with no reply.
                    Err(_) => {
                        assert!(
                            std::time::Instant::now() < deadline,
                            "a get reaches the peer"
                        );
                        std::thread::sleep(Duration::from_millis(20));
                        continue;
                    }
                };
                let waited = started.elapsed();
                let told = match reply.result() {
                    Err(error) => format!(
                        "Err {} {}",
                        error.payload().try_to_string().expect("a text"),
                        error.encoding()
                    ),
                    Ok(sample) => panic!("a token answered a get nobody reads: {sample:?}"),
                };
                assert!(
                    replies.recv_timeout(WAIT).is_err(),
                    "the channel closes with the timeout reply"
                );
                break (told, waited);
            };
            let (told, waited) = timeout_of(Duration::from_millis(400));
            assert_eq!(told, "Err Timeout zenoh/string");
            assert!(
                waited >= Duration::from_millis(350) && waited < WAIT,
                "ended by its timeout, not before it and not by the wait: {waited:?}"
            );
            let (told, waited) = timeout_of(Duration::ZERO);
            assert_eq!(told, "Err Timeout zenoh/string");
            assert!(waited < Duration::from_millis(350), "instant: {waited:?}");
            drop(release_tx);
        }

        #[test]
        fn the_tokens_of_a_session_are_told_to_its_own_subscribers_and_found_by_its_own_get() {
            let (node, _peer) = pair(("a1b2d5", "a1b2d6"));
            let (live, live_told) = changes();
            let _live = node
                .liveliness()
                .declare_subscriber("demo/l/o/**")
                .callback(live)
                .wait()
                .expect("declares");
            let first = node
                .liveliness()
                .declare_token("demo/l/o/1")
                .wait()
                .expect("declares");
            let _apart = node
                .liveliness()
                .declare_token("demo/other")
                .wait()
                .expect("declares");
            assert_eq!(
                live_told.recv_timeout(WAIT),
                Ok("demo/l/o/1 Put 0".to_owned())
            );
            // The history of a subscriber declared later lists the token; one without it does not.
            let (with, with_told) = changes();
            let _with = node
                .liveliness()
                .declare_subscriber("demo/l/o/*")
                .history(true)
                .callback(with)
                .wait()
                .expect("declares");
            assert_eq!(
                with_told.recv_timeout(WAIT),
                Ok("demo/l/o/1 Put 0".to_owned())
            );
            // The get finds it and ends.
            let found: Vec<String> = node
                .liveliness()
                .get("demo/l/o/*")
                .wait()
                .expect("asks")
                .iter()
                .map(|reply| {
                    reply
                        .into_result()
                        .expect("a sample")
                        .key_expr()
                        .to_string()
                })
                .collect();
            assert_eq!(found, ["demo/l/o/1"]);
            first.undeclare().wait().expect("undeclares");
            assert_eq!(
                live_told.recv_timeout(WAIT),
                Ok("demo/l/o/1 Delete 0".to_owned())
            );
            assert_eq!(
                with_told.recv_timeout(WAIT),
                Ok("demo/l/o/1 Delete 0".to_owned())
            );
            assert_eq!(
                live_told.recv_timeout(Duration::from_millis(200)),
                Err(mpsc::RecvTimeoutError::Timeout),
                "a token that does not meet the key is not told"
            );
            assert!(node
                .liveliness()
                .get("demo/l/o/*")
                .wait()
                .expect("asks")
                .iter()
                .next()
                .is_none());
        }

        #[test]
        fn a_liveliness_subscriber_is_undeclared_as_a_subscriber_is_and_ends_with_its_session() {
            let (_writer, reader) = pair(("a1b2d1", "a1b2d2"));
            let channel = reader
                .liveliness()
                .declare_subscriber("demo/l/s")
                .wait()
                .expect("declares");
            let (callback, _told) = changes();
            reader
                .liveliness()
                .declare_subscriber("demo/l/s")
                .callback(callback)
                .background()
                .wait()
                .expect("declares");
            assert_eq!(reader.0.subscriptions().len(), 2);
            channel.undeclare().wait().expect("undeclares");
            assert_eq!(reader.0.subscriptions().len(), 1);
            let kept = reader
                .liveliness()
                .declare_subscriber("demo/l/s2")
                .wait()
                .expect("declares");
            reader.close().wait().expect("closes");
            assert_eq!(reader.0.subscriptions().len(), 0);
            assert!(kept.recv_timeout(WAIT).is_err());
            let error = reader
                .liveliness()
                .get("demo/l/**")
                .wait()
                .expect_err("a closed session");
            assert!(error.downcast_ref::<SessionClosedError>().is_some());
        }

        #[cfg(feature = "unstable")]
        #[test]
        fn a_cancelled_token_refuses_a_liveliness_get() {
            use crate::api::cancellation::CancellationToken;

            let (_writer, reader) = pair(("a1b2d3", "a1b2d4"));
            let token = CancellationToken::default();
            token.cancel().wait().expect("cancels");
            let error = reader
                .liveliness()
                .get("demo/l/c")
                .cancellation_token(token)
                .wait()
                .expect_err("a cancelled token");
            assert!(error.to_string().contains("Query was cancelled"));
        }
    }

    mod publishing {
        use std::time::Duration;

        use futures::SinkExt;

        use super::*;

        const WAIT: Duration = Duration::from_secs(5);

        /// Whether the engine still holds the publisher `id`: a filter it holds says nothing
        /// matches when no subscriber does, and one it does not hold says nothing.
        fn held(session: &Session, id: Id) -> bool {
            session.0.engine.write_filter_active(id)
        }

        #[test]
        fn a_publisher_says_the_settings_it_was_declared_with() {
            let session = open(peer("a1b2f0")).wait().expect("opens");
            let publisher = session
                .declare_publisher("demo/settings")
                .encoding(Encoding::TEXT_PLAIN)
                .congestion_control(CongestionControl::Block)
                .priority(Priority::RealTime)
                .express(true)
                .wait()
                .expect("declares");
            assert_eq!(publisher.key_expr().as_str(), "demo/settings");
            assert_eq!(publisher.encoding(), &Encoding::TEXT_PLAIN);
            assert_eq!(publisher.congestion_control(), CongestionControl::Block);
            assert_eq!(publisher.priority(), Priority::RealTime);
            let plain = session
                .declare_publisher("demo/plain")
                .wait()
                .expect("declares");
            assert_eq!(plain.encoding(), &Encoding::default());
            assert_eq!(plain.congestion_control(), CongestionControl::DEFAULT);
            assert_eq!(plain.priority(), Priority::DEFAULT);
        }

        #[test]
        fn a_publication_of_a_publisher_carries_its_settings_and_what_it_overrides() {
            let session = open(peer("a1b2f1")).wait().expect("opens");
            let subscriber = session
                .declare_subscriber("demo/**")
                .wait()
                .expect("declares");
            let publisher = session
                .declare_publisher("demo/p")
                .encoding(Encoding::TEXT_PLAIN)
                .priority(Priority::DataHigh)
                .express(true)
                .wait()
                .expect("declares");
            publisher.put("v").attachment("a").wait().expect("puts");
            let sample = subscriber
                .recv_timeout(WAIT)
                .expect("a channel")
                .expect("a sample");
            assert_eq!(sample.key_expr().as_str(), "demo/p");
            assert_eq!(sample.kind(), SampleKind::Put);
            assert_eq!(sample.encoding(), &Encoding::TEXT_PLAIN);
            assert_eq!(sample.priority(), Priority::DataHigh);
            assert!(sample.express());
            assert!(sample.attachment().is_some());
            publisher
                .put("w")
                .encoding(Encoding::APPLICATION_JSON)
                .wait()
                .expect("puts");
            let sample = subscriber
                .recv_timeout(WAIT)
                .expect("a channel")
                .expect("a sample");
            assert_eq!(sample.encoding(), &Encoding::APPLICATION_JSON);
            publisher.delete().wait().expect("deletes");
            let sample = subscriber
                .recv_timeout(WAIT)
                .expect("a channel")
                .expect("a sample");
            assert_eq!(sample.kind(), SampleKind::Delete);
            assert_eq!(sample.priority(), Priority::DataHigh);
        }

        #[test]
        fn the_destination_of_a_publisher_says_whose_subscribers_it_reaches() {
            let session = open(peer("a1b2f2")).wait().expect("opens");
            let seen = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&seen);
            let _subscriber = session
                .declare_subscriber("demo/destination")
                .callback(move |_| {
                    counted.fetch_add(1, Ordering::SeqCst);
                })
                .wait()
                .expect("declares");
            let remote = session
                .declare_publisher("demo/destination")
                .allowed_destination(Locality::Remote)
                .wait()
                .expect("declares");
            // A delivery is complete when its callback has run, which the drive task can be in the
            // middle of when the put returns, so the count is waited for. The remote put's skip is
            // read from the order: had it been delivered, the count would pass the one the next
            // put brings.
            let reaches = |count: usize| {
                let deadline = std::time::Instant::now() + WAIT;
                while seen.load(Ordering::SeqCst) < count && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert_eq!(seen.load(Ordering::SeqCst), count);
            };
            remote.put("v").wait().expect("puts");
            let local = session
                .declare_publisher("demo/destination")
                .allowed_destination(Locality::SessionLocal)
                .wait()
                .expect("declares");
            local.put("v").wait().expect("puts");
            reaches(1);
            let any = session
                .declare_publisher("demo/destination")
                .wait()
                .expect("declares");
            any.put("v").wait().expect("puts");
            reaches(2);
        }

        #[test]
        fn a_publisher_is_a_sink_of_samples() {
            let session = open(peer("a1b2f3")).wait().expect("opens");
            let subscriber = session
                .declare_subscriber("demo/sink/**")
                .wait()
                .expect("declares");
            let mut publisher = session
                .declare_publisher("demo/sink/out")
                .priority(Priority::DataLow)
                .wait()
                .expect("declares");
            let source = session
                .declare_subscriber("demo/sink/in")
                .wait()
                .expect("declares");
            session
                .put("demo/sink/in", "one")
                .encoding(Encoding::TEXT_PLAIN)
                .attachment("a")
                .wait()
                .expect("puts");
            let sample = source
                .recv_timeout(WAIT)
                .expect("a channel")
                .expect("a sample");
            futures::executor::block_on(publisher.send(sample)).expect("sends");
            // The subscriber sees what the session put on `in` and what the sink put on `out`.
            let mut seen = vec![];
            for _ in 0..2 {
                let sample = subscriber
                    .recv_timeout(WAIT)
                    .expect("a channel")
                    .expect("a sample");
                seen.push((
                    sample.key_expr().as_str().to_owned(),
                    sample.priority(),
                    sample.encoding().clone(),
                    sample.attachment().is_some(),
                ));
            }
            seen.sort_by(|a, b| a.0.cmp(&b.0));
            assert_eq!(
                seen,
                vec![
                    (
                        "demo/sink/in".to_owned(),
                        Priority::Data,
                        Encoding::TEXT_PLAIN,
                        true
                    ),
                    (
                        "demo/sink/out".to_owned(),
                        Priority::DataLow,
                        Encoding::TEXT_PLAIN,
                        true
                    ),
                ]
            );
        }

        #[test]
        fn undeclaring_and_dropping_a_publisher_let_go_of_it_and_a_stranger_is_refused() {
            let session = open(peer("a1b2f4")).wait().expect("opens");
            assert_eq!(session.0.publishers().len(), 0);
            let first = session
                .declare_publisher("demo/undeclare")
                .wait()
                .expect("declares");
            let second = session
                .declare_publisher("demo/undeclare")
                .wait()
                .expect("declares");
            assert_eq!(session.0.publishers().len(), 2);
            let (first_id, second_id) = (first.id, second.id);
            assert!(held(&session, first_id) && held(&session, second_id));
            first.undeclare().wait().expect("undeclares");
            assert_eq!(session.0.publishers().len(), 1);
            assert!(!held(&session, first_id), "the engine let go of it");
            assert!(held(&session, second_id), "and of no other");
            drop(second);
            assert_eq!(session.0.publishers().len(), 0);
            assert!(!held(&session, second_id), "a drop undeclares");
            let error = session
                .downgrade()
                .undeclare_publisher_inner(Id::MAX)
                .expect_err("not a publisher of the session");
            assert!(
                error.to_string().contains("Unable to find publisher"),
                "{error}"
            );
        }

        #[test]
        fn a_closed_session_declares_and_publishes_nothing_and_lets_its_publishers_go() {
            let session = open(peer("a1b2f5")).wait().expect("opens");
            let publisher = session
                .declare_publisher("demo/closed")
                .wait()
                .expect("declares");
            let id = publisher.id;
            assert!(held(&session, id));
            session.close().wait().expect("closes");
            assert_eq!(session.0.publishers().len(), 0);
            let matched = publisher.matching_status().wait().expect("answers");
            assert!(!matched.matching(), "a closed session matches nothing");
            let error = publisher.put("v").wait().expect_err("a closed session");
            assert!(error.downcast_ref::<SessionClosedError>().is_some());
            let error = session
                .declare_publisher("demo/closed")
                .wait()
                .expect_err("a closed session");
            assert!(error.downcast_ref::<SessionClosedError>().is_some());
            publisher
                .undeclare()
                .wait()
                .expect("no error on a closed session");
        }

        #[test]
        fn a_publisher_is_refused_for_a_key_that_is_not_one() {
            let session = open(peer("a1b2f6")).wait().expect("opens");
            let error = session
                .declare_publisher("demo//bad")
                .wait()
                .expect_err("not a key");
            assert!(error.to_string().contains("demo//bad"), "{error}");
        }

        #[test]
        fn a_publisher_declares_its_key_on_the_session_until_it_is_dropped() {
            let session = open(peer("a1b2f8")).wait().expect("opens");
            let declared = |session: &Session| -> Vec<String> {
                session
                    .0
                    .engine
                    .keyexpr_declarations()
                    .into_iter()
                    .map(|(_, key)| key)
                    .collect()
            };
            assert!(declared(&session).is_empty());
            let publisher = session
                .declare_publisher("demo/declared/by/publisher")
                .wait()
                .expect("declares");
            assert_eq!(declared(&session), ["demo/declared/by/publisher"]);
            drop(publisher);
            assert!(declared(&session).is_empty());
        }

        #[test]
        fn a_publisher_keeps_the_declaration_of_its_key_until_it_is_undeclared() {
            let session = open(peer("a1b2f7")).wait().expect("opens");
            let key = session
                .declare_keyexpr("demo/held")
                .wait()
                .expect("declares");
            let publisher = session
                .declare_publisher(key.clone())
                .wait()
                .expect("declares");
            let before = session.0.engine.keyexpr_declarations().len();
            drop(key);
            assert_eq!(
                session.0.engine.keyexpr_declarations().len(),
                before,
                "the publisher still holds the key"
            );
            publisher.undeclare().wait().expect("undeclares");
            assert_eq!(session.0.engine.keyexpr_declarations().len(), before - 1);
        }
    }

    /// The matching of a publisher or a querier between two nodes of which one or both hold a
    /// namespace: what the other node declares is matched under the prefix, and its retraction
    /// ends the match, as without one.
    mod namespaced_matching {
        use std::time::Duration;

        use super::*;

        const SETTLE: Duration = Duration::from_millis(1500);

        /// A listening peer holding `listener_ns` and a client holding `client_ns`.
        fn pair(
            ids: (&str, &str),
            listener_ns: Option<&str>,
            client_ns: Option<&str>,
        ) -> (Session, Session) {
            let port = unautoselected_port();
            let ns = |namespace: Option<&str>| {
                namespace.map_or(String::new(), |ns| format!(r#"namespace: "{ns}","#))
            };
            let open_one = |text: String| {
                open(Config::from_json5(&text).expect("a configuration zenoh reads"))
                    .wait()
                    .expect("opens")
            };
            let listener = open_one(format!(
                r#"{{ id: "{}", mode: "peer", {}
                     listen: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
                     scouting: {{ multicast: {{ enabled: false }} }} }}"#,
                ids.0,
                ns(listener_ns),
            ));
            let client = open_one(format!(
                r#"{{ id: "{}", mode: "client", {}
                     connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
                     scouting: {{ multicast: {{ enabled: false }} }} }}"#,
                ids.1,
                ns(client_ns),
            ));
            assert_eq!(connected(&client, 1).1.len(), 1, "the nodes are linked");
            (listener, client)
        }

        fn publisher_follows_subscriber(
            ids: (&str, &str),
            namespaces: (Option<&str>, Option<&str>),
            publishes: &str,
            subscribes: &str,
        ) {
            let (listener, client) = pair(ids, namespaces.0, namespaces.1);
            let publisher = listener
                .declare_publisher(publishes.to_owned())
                .wait()
                .expect("declares");
            let subscriber = client
                .declare_subscriber(subscribes.to_owned())
                .wait()
                .expect("declares");
            std::thread::sleep(SETTLE);
            assert!(
                publisher.matching_status().wait().expect("asks").matching(),
                "a subscriber matches"
            );
            subscriber.undeclare().wait().expect("undeclares");
            std::thread::sleep(SETTLE);
            assert!(
                !publisher.matching_status().wait().expect("asks").matching(),
                "the retraction ends the match"
            );
        }

        #[test]
        fn a_namespace_of_the_publishing_node_ends_the_match_with_the_retraction() {
            publisher_follows_subscriber(
                ("a1b2d1", "a1b2d2"),
                (Some("ns1"), None),
                "zenoh/pub",
                "ns1/zenoh/pub",
            );
        }

        #[test]
        fn the_same_namespace_on_both_nodes_ends_the_match_with_the_retraction() {
            publisher_follows_subscriber(
                ("a1b2d3", "a1b2d4"),
                (Some("ns2"), Some("ns2")),
                "zenoh/pub",
                "zenoh/pub",
            );
        }

        #[test]
        fn a_namespace_of_the_subscribing_node_ends_the_match_with_the_retraction() {
            publisher_follows_subscriber(
                ("a1b2d5", "a1b2d6"),
                (None, Some("ns3")),
                "ns3/zenoh/pub",
                "zenoh/pub",
            );
        }

        #[test]
        fn a_queryable_under_the_same_namespace_matches_a_querier_and_its_retraction_ends_it() {
            let (listener, client) = pair(("a1b2d9", "a1b2da"), Some("ns5"), Some("ns5"));
            let querier = listener
                .declare_querier("zenoh/qry".to_owned())
                .wait()
                .expect("declares");
            let queryable = client
                .declare_queryable("zenoh/qry".to_owned())
                .wait()
                .expect("declares");
            std::thread::sleep(SETTLE);
            assert!(
                querier.matching_status().wait().expect("asks").matching(),
                "a queryable matches"
            );
            queryable.undeclare().wait().expect("undeclares");
            std::thread::sleep(SETTLE);
            assert!(
                !querier.matching_status().wait().expect("asks").matching(),
                "the retraction ends the match"
            );
        }

        #[test]
        fn no_namespace_ends_the_match_with_the_retraction() {
            publisher_follows_subscriber(
                ("a1b2d7", "a1b2d8"),
                (None, None),
                "zenoh/pub",
                "zenoh/pub",
            );
        }
    }
}
