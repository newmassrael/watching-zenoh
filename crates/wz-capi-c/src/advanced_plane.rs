// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The zenoh-c C session, and a node, as the hosts of an advanced publisher.
//!
//! An advanced publisher is its host's plain publisher and a block beside it: what is refused
//! before anything is declared ([`PublisherPlan`]) and what every sample stamps and keeps and what
//! a beacon says ([`PublisherBlock`]) are `wz-ext-pubsub`'s, as the pico ABI's and the Rust API's
//! publishers read them. This file declares the entities the plan asks for on a zenoh-c session or
//! a node, and sends each sample through it.
//!
//! zenoh-c names every entity by its literal key, so each declaration on a session is the engine's
//! plain one with the literal wire form, made through the port whichever engine holds the session.
//! The engine fans a declaration out to every face the session has and replays it onto each face
//! that comes up, the session's own plane included, so ONE publisher (one cache ring, one token)
//! serves every peer.

use std::sync::Arc;

#[cfg(wz_tokio_node)]
use wz_capi_core::drive::PeriodicJob;
#[cfg(feature = "engine-tokio")]
use wz_capi_core::faces::SharedSession;
// The cooperative engine is its own type and answers the port's calls by the trait; the tokio
// engine is reached as the trait's object, whose calls need no import, but by a node.
#[cfg(any(wz_tokio_node, feature = "os-host"))]
use wz_capi_port::SessionApi;
use wz_capi_port::{
    EngineHolder, EntityRow, FilterId, FilterPlane, QueryRow, QueryableSink, Tick, Ticker, WireKey,
};
use wz_ext_pubsub::advanced_cache::CacheStore;
use wz_ext_pubsub::advanced_publisher::{
    heartbeat_publish_options, AdvancedPublisherError, AdvancedPublisherOptions,
    AdvancedPutOptions, PublisherBlock, PublisherPlan,
};
#[cfg(wz_tokio_node)]
use wz_node_time::node_clock::NodeHlc;
use wz_node_time::node_clock::NodeHlcRef;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::{PublishError, PublishOptions};
use wz_session_core::session_zid::SessionZid;

use crate::session::EngineHold;

/// One zenoh-c session, as its advanced publishers declare and send on it: every declaration and
/// every sample goes through the session's engine, the tokio engine's registry or the cooperative
/// engine, by the port.
pub(crate) struct CPlane {
    engine: EngineHold,
    /// The registry, whose node clock stamps the samples and whose own counter numbers the
    /// entities, and which sends a chunk of shared memory as its descriptor.
    #[cfg(feature = "engine-tokio")]
    shared: Arc<SharedSession>,
}

impl CPlane {
    /// The host of `shared`.
    #[cfg(feature = "engine-tokio")]
    pub(crate) fn new(shared: &Arc<SharedSession>) -> Self {
        Self {
            shared: Arc::clone(shared),
            engine: shared.as_engine(),
        }
    }

    /// The host of the session `engine` holds.
    #[cfg(feature = "os-host")]
    pub(crate) fn new(engine: EngineHold) -> Self {
        Self { engine }
    }

    /// What the session names a declaration the engine refused: the entity, under this ABI's
    /// generic refusal, as the engine gives no code of its own.
    fn refusal(entity: &'static str) -> AdvancedPublisherError {
        AdvancedPublisherError::Plane {
            entity,
            code: crate::result::Z_EGENERIC,
        }
    }

    /// The session's node clock, which stamps every sample, lent for one use.
    #[cfg(feature = "engine-tokio")]
    fn clock(&self) -> NodeHlcRef<'_> {
        self.shared.local_session().node_hlc().view()
    }

    /// The session's node clock, which stamps every sample, lent for one use: the one the engine's
    /// place holds, which stamps the session's own publications too.
    #[cfg(feature = "os-host")]
    fn clock(&self) -> NodeHlcRef<'_> {
        self.engine.node_clock().view()
    }

    /// The entity id of the `SourceInfo.eid` id space, one for the publisher and not one for each
    /// face: the token and every sample name this publisher with it. `None` once they are spent.
    #[cfg(feature = "engine-tokio")]
    fn next_entity_id(&self) -> Option<u32> {
        self.shared.local_session().actions().alloc_next_entity_id()
    }

    /// The entity id of the `SourceInfo.eid` id space: the engine's own, which its program's
    /// declarations take. `None` once they are spent.
    #[cfg(feature = "os-host")]
    fn next_entity_id(&self) -> Option<u32> {
        SessionApi::next_entity_id(&*self.engine)
    }

    /// The plain publisher on `keyexpr`, declared with `options`, and its entity id.
    fn declare_publisher(
        &self,
        keyexpr: &str,
        options: &PublishOptions<'_>,
    ) -> Result<(PublisherInterest, u32), AdvancedPublisherError> {
        let eid = self
            .next_entity_id()
            .ok_or(AdvancedPublisherError::EntityIdsExhausted)?;
        // Upstream's advanced publisher sends through a publisher it declares on the session
        // (`zenoh-ext/src/advanced_publisher.rs` @ `.declare_publisher(`), and that declaration
        // asks every face for the subscribers of the key, as `z_declare_publisher` does here.
        let id = if options.allowed_destination.allows_remote() {
            let asked = self
                .engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    keyexpr,
                    &WireKey::literal(),
                    Some(InterestAsk {
                        mapping_id: 0,
                        suffix: Some(keyexpr),
                        aggregate: false,
                    }),
                    options.allowed_destination.allows_local(),
                    None,
                )
                .map_err(|_| Self::refusal("publisher"))?
                .id;
            Some(asked)
        } else {
            None
        };
        Ok((
            PublisherInterest {
                engine: self.engine.clone(),
                id,
            },
            eid,
        ))
    }

    /// The cache's queryable on `keyexpr`, answering out of `store`.
    fn declare_cache_queryable(
        &self,
        keyexpr: &str,
        store: &CacheStore,
    ) -> Result<CacheQueryable, AdvancedPublisherError> {
        // One handler for the queryable, kept in its row: it needs no face's session, a reply
        // going out on the query's own, by the row of the call. The session is held weakly: the
        // queryable lives in it, and a strong hold would keep it standing through its own
        // declaration.
        let answer = store.query_handler(wz_node_time::timestamp_source::wall_clock_ntp64);
        let engine = EngineHolder::downgrade(&self.engine);
        let sink = QueryableSink::shared(
            move |query: &wz_session_core::query_sink::QueryRef<'_>, row: QueryRow| {
                // A session that is gone answers nothing.
                if let Some(engine) = <EngineHold as EngineHolder>::upgrade(&engine) {
                    let _ = engine.answer_query(row, query.keyexpr, &mut |out| answer(query, out));
                }
            },
        );
        // INCOMPLETE, which is upstream's default and the only honest answer a bounded ring can
        // give.
        let id = self
            .engine
            .declare_entity_on_wire(
                keyexpr,
                WireKey::literal(),
                None,
                // The cache's queryable: a row kept for history caches where the engine keeps any.
                wz_capi_port::EntityOrder::Queryable {
                    history: true,
                    complete: false,
                    allowed_origin: Locality::Any,
                    sink,
                },
            )
            .map_err(|_| Self::refusal("cache queryable"))?
            .id;
        Ok(CacheQueryable {
            engine: self.engine.clone(),
            id,
        })
    }

    /// The `@adv` liveliness token on `keyexpr`.
    fn declare_token(&self, keyexpr: &str) -> Result<Token, AdvancedPublisherError> {
        let id = self
            .engine
            .declare_entity_on_wire(
                keyexpr,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Token,
            )
            .map(|declared| declared.id)
            .map_err(|_| Self::refusal("liveliness token"))?;
        Ok(Token {
            engine: self.engine.clone(),
            id,
        })
    }

    /// The beacon's job, the engine's own periodic job; `None` from an engine that runs none,
    /// whose publisher sends no beacon.
    fn start_beacon(
        &self,
        period: std::time::Duration,
        tick: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Option<Ticker<EngineHold>> {
        let period_ms = u64::try_from(period.as_millis()).unwrap_or(u64::MAX);
        Ticker::start_on(self.engine.clone(), period_ms, Tick::Shared(tick)).ok()
    }

    /// Send one sample to every face and the session's own plane, so it reaches a subscriber of
    /// this very session as well as every peer: the publication `z_put` makes on a literal key.
    fn publish(
        &self,
        keyexpr: &str,
        payload: &[u8],
        options: &PublishOptions<'_>,
    ) -> Result<usize, PublishError> {
        self.engine
            .publish_on_wire_all(keyexpr, &WireKey::literal(), payload, options)
            .map_err(|_| PublishError::ExceedsCapacity)
    }

    /// Send a chunk of shared memory: the descriptor where a face negotiated shared memory, for a
    /// chunk this runtime mapped; any other chunk goes as its bytes. The tokio engine's registry
    /// sends it; the cooperative engine is asked through the port, as a put of a chunk is.
    #[cfg(feature = "zenoh-c-shared-memory")]
    fn publish_shm(
        &self,
        keyexpr: &str,
        payload: &Arc<dyn wz_ext_pubsub::advanced_publisher::ShmChunk>,
        options: &PublishOptions<'_>,
    ) -> Result<usize, PublishError> {
        match Arc::clone(payload)
            .into_any()
            .downcast::<wz_shm_host::shm_buffer::IssuedBuffer>()
        {
            #[cfg(feature = "engine-tokio")]
            Ok(chunk) => self
                .shared
                .publish_shm_all(keyexpr, chunk, options)
                .map_err(|_| PublishError::ExceedsCapacity),
            #[cfg(feature = "os-host")]
            Ok(chunk) => self
                .engine
                .publish_shm_on_wire_all(
                    keyexpr,
                    &WireKey::literal(),
                    wz_shm_host::shm_buffer::IssuedBuffer::into_send_handle(chunk),
                    options,
                )
                .map_err(|_| PublishError::ExceedsCapacity),
            Err(_) => self.publish(keyexpr, payload.bytes(), options),
        }
    }

    /// Send one beacon on the session's literal key, with no publisher of its own. A failure is
    /// not fatal: the next period sends it again.
    fn send_beacon(&self, keyexpr: &str, payload: &[u8], sporadic: bool) {
        let _ = self.publish(keyexpr, payload, &heartbeat_publish_options(sporadic));
    }
}

/// A cache queryable the engine holds, retracted when this is dropped.
pub(crate) struct CacheQueryable {
    engine: EngineHold,
    id: EntityRow,
}

impl Drop for CacheQueryable {
    fn drop(&mut self) {
        self.engine.undeclare_entity(self.id);
    }
}

/// A liveliness token the engine holds, retracted when this is dropped.
pub(crate) struct Token {
    engine: EngineHold,
    id: EntityRow,
}

impl Drop for Token {
    fn drop(&mut self) {
        self.engine.undeclare_entity(self.id);
    }
}

/// The question an advanced publisher asks every face for the subscribers of its key, held for
/// its life and retracted when this is dropped; `None` for one that writes to its own session
/// alone and asks nobody.
pub(crate) struct PublisherInterest {
    engine: EngineHold,
    id: Option<FilterId>,
}

impl Drop for PublisherInterest {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            self.engine.undeclare_write_filter(id);
        }
    }
}

/// An advanced publisher of a zenoh-c session: the question its plain publisher asks, its `@adv`
/// entities, the beacon's job, and the block its samples are stamped and kept by.
pub(crate) struct SessionPublisher {
    /// The plain publisher, retracted first; `Some` until the drop.
    publisher: Option<PublisherInterest>,
    token: Option<Token>,
    beacon: Option<Ticker<EngineHold>>,
    queryable: Option<CacheQueryable>,
    block: PublisherBlock,
    /// The session, which the beacon's job reaches weakly, so a run under way as the publisher
    /// goes sends nothing after.
    plane: Arc<CPlane>,
}

impl SessionPublisher {
    /// Declare an advanced publisher on `keyexpr` of the session `plane` hosts, whose zid `zid`
    /// is the publisher's source identity, in the reference library's order; a refusal retracts
    /// what stood.
    pub(crate) fn declare(
        plane: CPlane,
        keyexpr: String,
        options: AdvancedPublisherOptions,
        zid: SessionZid,
    ) -> Result<Self, AdvancedPublisherError> {
        let plane = Arc::new(plane);
        let plan = PublisherPlan::check(keyexpr, options, zid, plane.clock().is_stamping())?;
        let cache = plan.cache().map(CacheStore::new);
        let (publisher, eid) =
            plane.declare_publisher(plan.keyexpr(), &plan.publisher_options())?;
        let adv_keyexpr = plan.adv_keyexpr(eid);
        let queryable = match &cache {
            Some(store) => match plane.declare_cache_queryable(&adv_keyexpr, store) {
                Ok(queryable) => Some(queryable),
                Err(refused) => {
                    drop(publisher);
                    return Err(refused);
                }
            },
            None => None,
        };
        let token = if plan.detection() {
            match plane.declare_token(&adv_keyexpr) {
                Ok(token) => Some(token),
                Err(refused) => {
                    drop(publisher);
                    drop(queryable);
                    return Err(refused);
                }
            }
        } else {
            None
        };
        let block = plan.into_block(eid, cache);
        let beacon = block
            .beacon_tick(&plane, CPlane::send_beacon)
            .and_then(|(period, tick)| plane.start_beacon(period, tick));
        Ok(Self {
            publisher: Some(publisher),
            token,
            beacon,
            queryable,
            block,
            plane,
        })
    }

    /// The publisher's entity id.
    pub(crate) fn eid(&self) -> u32 {
        self.block.eid()
    }

    /// What the publisher's matching is read from: the registry's sessions on the tokio engine.
    #[cfg(feature = "engine-tokio")]
    pub(crate) fn match_host(&self) -> crate::advanced::AdvMatchHost {
        crate::advanced::AdvMatchHost::Registry {
            shared: Arc::clone(&self.plane.shared),
            keyexpr: self.block.keyexpr().to_owned(),
        }
    }

    /// What the publisher's matching is read from: the write filter of the plain publisher it
    /// sends through, on the session's engine.
    #[cfg(feature = "os-host")]
    pub(crate) fn match_host(&self) -> crate::advanced::AdvMatchHost {
        crate::advanced::AdvMatchHost::Session {
            engine: self.plane.engine.clone(),
            keyexpr: self.block.keyexpr().to_owned(),
            filter: self.publisher.as_ref().and_then(|publisher| publisher.id),
        }
    }

    /// Publish `payload`; what the session answered.
    pub(crate) fn put(&self, payload: &[u8]) -> Result<usize, PublishError> {
        self.block.put_with(
            self.plane.clock(),
            payload,
            AdvancedPutOptions::default(),
            |payload, options| self.plane.publish(self.block.keyexpr(), payload, &options),
        )
    }

    /// Publish a chunk of shared memory, kept as the chunk.
    #[cfg(feature = "zenoh-c-shared-memory")]
    pub(crate) fn put_shm_with(
        &self,
        chunk: &Arc<dyn wz_ext_pubsub::advanced_publisher::ShmChunk>,
        options: AdvancedPutOptions<'_>,
    ) -> Result<usize, PublishError> {
        self.block
            .put_shm_with(self.plane.clock(), chunk, options, |publish| {
                self.plane
                    .publish_shm(self.block.keyexpr(), chunk, &publish)
            })
    }

    /// Publish a Del on the publisher's key.
    pub(crate) fn delete(&self) -> Result<usize, PublishError> {
        self.block.delete(self.plane.clock(), |payload, options| {
            self.plane.publish(self.block.keyexpr(), payload, &options)
        })
    }

    /// The cache's samples, if the publisher keeps a cache.
    #[cfg(all(
        test,
        feature = "timestamping",
        any(feature = "engine-tokio", feature = "peer")
    ))]
    fn cache(&self) -> Option<&CacheStore> {
        self.block.cache()
    }
}

/// The entities go in the reference library's order of retraction
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `z_result_t _ze_undeclare_advanced_publisher_clear(_ze_advanced_publisher_t *pub) {`): the
/// publisher, the token, the beacon's job, the cache's queryable, and then the block, whose cache
/// holds the samples.
impl Drop for SessionPublisher {
    fn drop(&mut self) {
        drop(self.publisher.take());
        drop(self.token.take());
        drop(self.beacon.take());
        drop(self.queryable.take());
    }
}

/// A node, as the host of an advanced publisher: its declarations are the router data plane's
/// own, so the cache's queryable is hosted on it (the queries of its faces and of its session
/// reach the ring), the token is its own liveliness token, and a put is the node's publication,
/// stamped by the node's one clock.
#[cfg(wz_tokio_node)]
pub(crate) struct NodePlane {
    node: Arc<wz_capi_core::drive::RouterState>,
    /// The node's clock, shared with the node (never a second clock of the same identity).
    hlc: NodeHlc,
}

#[cfg(wz_tokio_node)]
impl NodePlane {
    /// The host of `node`.
    fn new(node: &Arc<wz_capi_core::drive::RouterState>) -> Self {
        Self {
            node: Arc::clone(node),
            hlc: node.forwarder().node_hlc(),
        }
    }

    /// The cache's queryable on `keyexpr`, hosted on the node and answering out of `store`.
    fn declare_cache_queryable(&self, keyexpr: &str, store: &CacheStore) -> NodeCacheQueryable {
        // INCOMPLETE, as a session's is: the only honest answer a bounded ring can give.
        let id = self.node.forwarder().host_queryable_from(
            keyexpr,
            false,
            Locality::Any,
            Box::new(store.query_handler(wz_node_time::timestamp_source::wall_clock_ntp64)),
        );
        NodeCacheQueryable {
            forwarder: self.node.shared_forwarder(),
            id,
        }
    }

    /// The node's publication: its own subscribers and every face whose subscription matches.
    fn publish(
        &self,
        keyexpr: &str,
        payload: &[u8],
        options: &PublishOptions<'_>,
    ) -> Result<usize, PublishError> {
        self.node
            .forwarder()
            .publish_with(keyexpr, payload, options)
            .map(|()| payload.len())
            .map_err(|_| PublishError::ExceedsCapacity)
    }

    /// The node's publication of a chunk of shared memory, the descriptor for a chunk this runtime
    /// mapped and the bytes of any other.
    #[cfg(feature = "zenoh-c-shared-memory")]
    fn publish_shm(
        &self,
        keyexpr: &str,
        payload: &Arc<dyn wz_ext_pubsub::advanced_publisher::ShmChunk>,
        options: &PublishOptions<'_>,
    ) -> Result<usize, PublishError> {
        match Arc::clone(payload)
            .into_any()
            .downcast::<wz_shm_host::shm_buffer::IssuedBuffer>()
        {
            Ok(chunk) => self
                .node
                .publish_shm(keyexpr, chunk.send_handle(), options)
                .map(|()| payload.bytes().len())
                .map_err(|_| PublishError::ExceedsCapacity),
            Err(_) => self.publish(keyexpr, payload.bytes(), options),
        }
    }

    /// Send one beacon on the node's literal key. A failure is not fatal: the next period sends it
    /// again.
    fn send_beacon(&self, keyexpr: &str, payload: &[u8], sporadic: bool) {
        let _ = self.node.forwarder().publish_with(
            keyexpr,
            payload,
            &heartbeat_publish_options(sporadic),
        );
    }
}

/// A cache queryable the node hosts, retracted when this is dropped.
#[cfg(wz_tokio_node)]
pub(crate) struct NodeCacheQueryable {
    forwarder: wz_runtime_tokio::router_forward::RouterForwarder,
    id: u64,
}

#[cfg(wz_tokio_node)]
impl Drop for NodeCacheQueryable {
    fn drop(&mut self) {
        self.forwarder.unhost_queryable(self.id);
    }
}

/// A liveliness token the node declared, retracted when this is dropped.
#[cfg(wz_tokio_node)]
pub(crate) struct NodeToken {
    node: Arc<wz_capi_core::drive::RouterState>,
    id: u64,
}

#[cfg(wz_tokio_node)]
impl Drop for NodeToken {
    fn drop(&mut self) {
        self.node.undeclare_token(self.id);
    }
}

/// An advanced publisher of a node: its `@adv` entities on the node's data plane, the beacon's
/// job, and the block its samples are stamped and kept by. Its plain publisher is the node's
/// publication itself, which declares nothing.
#[cfg(wz_tokio_node)]
pub(crate) struct NodePublisher {
    token: Option<NodeToken>,
    beacon: Option<PeriodicJob>,
    queryable: Option<NodeCacheQueryable>,
    block: PublisherBlock,
    /// The node, which the beacon's job reaches weakly.
    plane: Arc<NodePlane>,
}

#[cfg(wz_tokio_node)]
impl NodePublisher {
    /// Declare an advanced publisher on `keyexpr` of `node`, whose zid `zid` is the publisher's
    /// source identity: where the node's role does not stamp, a cache with no miss detection is
    /// refused, as upstream's node that holds no clock refuses it.
    pub(crate) fn declare(
        node: &Arc<wz_capi_core::drive::RouterState>,
        keyexpr: String,
        options: AdvancedPublisherOptions,
        zid: SessionZid,
    ) -> Result<Self, AdvancedPublisherError> {
        let plane = Arc::new(NodePlane::new(node));
        let plan = PublisherPlan::check(keyexpr, options, zid, plane.hlc.is_stamping())?;
        let cache = plan.cache().map(CacheStore::new);
        // The node's own entity id space, the one its program's declarations take, as upstream's
        // publisher takes its runtime's (`zenoh/src/api/session.rs` @
        // `let id = self.0.runtime.next_id();`); refused once spent, never wrapped.
        let eid = SessionApi::next_entity_id(&*plane.node)
            .ok_or(AdvancedPublisherError::EntityIdsExhausted)?;
        let adv_keyexpr = plan.adv_keyexpr(eid);
        let queryable = cache
            .as_ref()
            .map(|store| plane.declare_cache_queryable(&adv_keyexpr, store));
        let token = plan.detection().then(|| NodeToken {
            node: Arc::clone(&plane.node),
            id: plane.node.declare_token(&adv_keyexpr),
        });
        let block = plan.into_block(eid, cache);
        let beacon = block
            .beacon_tick(&plane, NodePlane::send_beacon)
            .and_then(|(period, tick)| PeriodicJob::start(period, tick));
        Ok(Self {
            token,
            beacon,
            queryable,
            block,
            plane,
        })
    }

    /// The publisher's entity id.
    pub(crate) fn eid(&self) -> u32 {
        self.block.eid()
    }

    /// Publish `payload`; what the node answered.
    pub(crate) fn put(&self, payload: &[u8]) -> Result<usize, PublishError> {
        self.block.put_with(
            self.plane.hlc.view(),
            payload,
            AdvancedPutOptions::default(),
            |payload, options| self.plane.publish(self.block.keyexpr(), payload, &options),
        )
    }

    /// Publish a chunk of shared memory, kept as the chunk.
    #[cfg(feature = "zenoh-c-shared-memory")]
    pub(crate) fn put_shm_with(
        &self,
        chunk: &Arc<dyn wz_ext_pubsub::advanced_publisher::ShmChunk>,
        options: AdvancedPutOptions<'_>,
    ) -> Result<usize, PublishError> {
        self.block
            .put_shm_with(self.plane.hlc.view(), chunk, options, |publish| {
                self.plane
                    .publish_shm(self.block.keyexpr(), chunk, &publish)
            })
    }

    /// Publish a Del on the publisher's key.
    pub(crate) fn delete(&self) -> Result<usize, PublishError> {
        self.block
            .delete(self.plane.hlc.view(), |payload, options| {
                self.plane.publish(self.block.keyexpr(), payload, &options)
            })
    }
}

/// The entities go in the reference library's order of retraction, as a session's do: the token,
/// the beacon's job, the cache's queryable, and then the block.
#[cfg(wz_tokio_node)]
impl Drop for NodePublisher {
    fn drop(&mut self) {
        drop(self.token.take());
        drop(self.beacon.take());
        drop(self.queryable.take());
    }
}

/// What a C advanced publisher's declaration answers, and whether a subscriber of the SAME session
/// hears it, with no peer: every delivery here is the session's own.
/// The differential (`zenoh_c_advanced_publisher_declare_twice_and_diff`) is the proof against the
/// real library; these are the cases that need no oracle. They stood on the registry's own advanced
/// publisher and subscriber until those were retired, and are the same cases on the hosts that
/// replaced them.
// The tests open a peer that listens and states its clock, which the cooperative engine's build
// does with `peer` and `timestamping`.
#[cfg(all(
    test,
    feature = "timestamping",
    any(feature = "engine-tokio", feature = "peer")
))]
mod tests {
    use super::*;

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use wz_ext_pubsub::advanced_cache::CacheConfig;
    use wz_ext_pubsub::advanced_publisher::{MissDetectionConfig, Sequencing};
    use wz_ext_pubsub::advanced_subscriber::{
        AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig, RecoveryConfig,
    };

    use crate::abi::z_owned_session_t;
    use crate::session::quiet_peer::{close, engine_of, open_stating};
    use crate::session::{session_handle, z_session_loan};

    /// A session that holds a node clock (`timestamping/enabled`), or one that holds none.
    ///
    /// # Safety
    /// None of the caller's: the session is the caller's to close.
    unsafe fn session(clocked: bool) -> z_owned_session_t {
        let enabled = if clocked { "true" } else { "false" };
        // SAFETY: as above.
        unsafe { open_stating("peer", &[("timestamping/enabled", enabled)]) }
    }

    /// The host of the registry `session` holds.
    ///
    /// # Safety
    /// `session` is open and not let go of yet.
    #[cfg(feature = "engine-tokio")]
    unsafe fn plane_of(session: &z_owned_session_t) -> CPlane {
        // SAFETY: the caller's.
        match unsafe { session_handle(z_session_loan(session)) }.expect("an open session") {
            crate::session::SessionHandle::Registry(state) => CPlane::new(&state.shared),
            #[cfg(wz_tokio_node)]
            crate::session::SessionHandle::Node(_) => unreachable!("a peer is the registry"),
        }
    }

    /// The host of the engine `session` holds.
    ///
    /// # Safety
    /// `session` is open and not let go of yet.
    #[cfg(feature = "os-host")]
    unsafe fn plane_of(session: &z_owned_session_t) -> CPlane {
        // SAFETY: the caller's.
        CPlane::new(unsafe { engine_of(session) })
    }

    /// Declare an advanced publisher on `keyexpr` of `session`, its source identity the session's.
    ///
    /// # Safety
    /// `session` is open and not let go of yet.
    unsafe fn declare(
        session: &z_owned_session_t,
        keyexpr: &str,
        options: AdvancedPublisherOptions,
    ) -> Result<SessionPublisher, AdvancedPublisherError> {
        // SAFETY: the caller's.
        let (plane, zid) = unsafe {
            let held = session_handle(z_session_loan(session)).expect("an open session");
            (plane_of(session), SessionZid::from(held.zid()))
        };
        SessionPublisher::declare(plane, keyexpr.to_owned(), options, zid)
    }

    /// A cache with no miss detection: it sequences by timestamp, so it needs a node clock.
    fn cache_only() -> AdvancedPublisherOptions {
        // Assigned field by field and not written as a literal: the options are
        // `#[non_exhaustive]`, which is how the C ABI's own mapping fills them too.
        let mut options = AdvancedPublisherOptions::default();
        options.sequencing = Sequencing::Timestamp;
        options.cache = Some(CacheConfig::default());
        options
    }

    /// THE REFUSAL IS THE DECLARATION'S. A session that holds no clock refuses a publisher that
    /// sequences by timestamp, as upstream's does, and leaves nothing declared; a session that
    /// holds one accepts it, and the plane holds the publisher so a put has somewhere to go.
    #[test]
    fn a_cache_without_miss_detection_is_refused_on_a_node_with_no_clock_and_accepted_on_one_with()
    {
        // SAFETY: two sessions this test opens and closes, each publisher dropped first.
        unsafe {
            let bare = session(false);
            assert!(
                matches!(
                    declare(&bare, "wz/adv", cache_only()),
                    Err(AdvancedPublisherError::TimestampingDisabled)
                ),
                "a session with no clock must refuse a publisher that sequences by timestamp"
            );
            close(bare);

            let clocked = session(true);
            let publisher = declare(&clocked, "wz/adv", cache_only())
                .unwrap_or_else(|_| panic!("a session that holds a clock accepts it"));
            publisher.put(b"x").expect("the put is accepted");
            assert_eq!(
                publisher.cache().map(CacheStore::len),
                Some(1),
                "the publisher holds the sample it put, so it was declared and is live"
            );
            drop(publisher);
            close(clocked);
        }
    }

    /// `seen` once it has stood unchanged for two looks in a row, with a bound so a plane that
    /// never settles fails the count and not the run: the session's own deliveries and the jobs of
    /// its engine (a beacon, a periodic query) run beside the calling thread.
    fn settled(seen: &AtomicUsize) -> usize {
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut last = seen.load(Ordering::SeqCst);
        let mut steady = 0;
        while steady < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
            let now = seen.load(Ordering::SeqCst);
            if now == last {
                steady += 1;
            } else {
                (last, steady) = (now, 0);
            }
        }
        last
    }

    /// A publisher with a cache and miss detection on a session that holds a clock, and a
    /// subscriber of the SAME session built with `subscriber`, and three puts. Returns how many
    /// the subscriber's callback ran for once the session has settled.
    ///
    /// The session settles once the subscriber is declared, so its startup get, which nothing
    /// answers yet, is over before the publisher puts, as it is on the library this was measured
    /// against. A get still out would hold the puts, and the subscriber asks the publisher's cache
    /// of one sample for them, as both upstreams' subscribers ask: the newest is then delivered
    /// first and the two before it are late.
    fn same_session_received(subscriber: AdvancedSubscriberOptions) -> usize {
        let seen = Arc::new(AtomicUsize::new(0));
        let counter = seen.clone();
        // SAFETY: a session this test opens and closes, the subscriber and the publisher dropped
        // first.
        unsafe {
            let session = session(true);
            let engine = engine_of(&session);
            let subscriber =
                EngineSubscriber::declare(&engine, "wz/adv/same", subscriber, move |_sample| {
                    counter.fetch_add(1, Ordering::SeqCst);
                })
                .expect("the subscriber declares on the session's engine");
            settled(&seen);
            let mut options = AdvancedPublisherOptions::default();
            options.sequencing = Sequencing::SequenceNumber;
            options.cache = Some(CacheConfig::default());
            options.sample_miss_detection =
                MissDetectionConfig::default().heartbeat(Duration::from_millis(50));
            let publisher = declare(&session, "wz/adv/same", options)
                .unwrap_or_else(|_| panic!("a clocked session accepts it"));
            for _ in 0..3 {
                let _ = publisher.put(b"x");
            }
            let received = settled(&seen);
            drop(publisher);
            drop(subscriber);
            drop(engine);
            close(session);
            received
        }
    }

    /// THE SUBSCRIBER'S OPTIONS DO NOT DECIDE WHETHER A SAME-SESSION PUBLISHER IS HEARD. MEASURED
    /// against the real library, all of these hear all three puts.
    #[test]
    fn a_history_subscriber_of_the_publishers_own_session_hears_it() {
        let history = AdvancedSubscriberOptions::default().with_history(HistoryConfig::new());
        assert_eq!(same_session_received(history), 3);
    }

    /// A subscriber with PERIODIC recovery: the job is the engine's, and not a task of a runtime the
    /// calling thread would have to be inside.
    #[test]
    fn a_periodic_recovery_subscriber_of_the_publishers_own_session_hears_it() {
        let periodic = AdvancedSubscriberOptions::default()
            .with_recovery(RecoveryConfig::new().with_periodic_queries(Duration::from_millis(500)));
        assert_eq!(same_session_received(periodic), 3);
    }

    /// Recovery driven by the publisher's HEARTBEAT, and recovery with history together.
    #[test]
    fn heartbeat_recovery_and_recovery_with_history_hear_the_publishers_own_session() {
        let heartbeat = AdvancedSubscriberOptions::default()
            .with_recovery(RecoveryConfig::new().with_heartbeat());
        assert_eq!(same_session_received(heartbeat), 3);
        let all = AdvancedSubscriberOptions::default()
            .with_history(HistoryConfig::new())
            .with_recovery(RecoveryConfig::new().with_periodic_queries(Duration::from_millis(500)));
        assert_eq!(same_session_received(all), 3);
    }

    /// THE PLANE ACCEPTS A HEARTBEAT FROM THE CALLING THREAD. This `#[test]` runs on a thread that is
    /// inside no runtime, as a C application thread is; the beacon is the engine's job and asks the
    /// thread for none. The count is what separates a plane that holds the publisher from one that
    /// does not.
    #[test]
    fn a_heartbeat_declares_on_the_plane_from_a_thread_that_is_inside_no_runtime() {
        // SAFETY: a session this test opens and closes, the publisher dropped first.
        unsafe {
            let session = session(false);
            let mut options = AdvancedPublisherOptions::default();
            options.sequencing = Sequencing::SequenceNumber;
            options.sample_miss_detection =
                MissDetectionConfig::default().heartbeat(Duration::from_millis(50));
            let publisher = declare(&session, "wz/adv", options)
                .unwrap_or_else(|_| panic!("a heartbeat asks the calling thread for no runtime"));
            publisher
                .put(b"x")
                .expect("the plane holds the publisher that was declared on it");
            drop(publisher);
            close(session);
        }
    }
}
