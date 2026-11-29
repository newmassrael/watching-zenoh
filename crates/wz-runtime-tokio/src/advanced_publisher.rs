// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y69 — `ext-pubsub-advanced-publisher` (§5.25): a publisher that
//! stamps a per-sample `SourceInfo` sequence number, retains its samples
//! in a `CacheStore` for recovery, and announces its existence with
//! an `@adv` liveliness token.
//!
//! An advanced publisher of a runtime `Session` is the session's plain publisher and
//! `wz-ext-pubsub`'s block beside it: what is refused before anything is declared
//! (`PublisherPlan`) and what every sample stamps and keeps and what a beacon says
//! (`PublisherBlock`) are that crate's, re-exported here at the paths they have always had. What
//! this module keeps is what only the tokio runtime can be: each entity as the session's own plain
//! declaration on its literal key, the timer a beacon runs on (`PeriodicTask`, a task of the
//! process's `net` runtime), and the shared-memory chunk this runtime maps.
//!
//! Composes on already-active wz primitives: the user `Session::publish`
//! (`pubsub-put`) carrying `source_info` (`pubsub-source-info`) +
//! `timestamp` (`pubsub-timestamp`), the cache `Queryable`
//! (`query-queryable`), and the `LivelinessToken` (`liveliness-token`).

use std::mem::ManuallyDrop;
use std::sync::Arc;

use wz_runtime_core::TimeSource;
use wz_session_core::link::SessionRuntime;

#[cfg(feature = "ext-pubsub-sample-miss-detection")]
use wz_ext_pubsub::advanced_publisher::heartbeat_publish_options;
#[cfg(feature = "transport-shm")]
pub use wz_ext_pubsub::advanced_publisher::ShmChunk;
pub use wz_ext_pubsub::advanced_publisher::{
    AdvancedPublisherError, AdvancedPublisherOptions, AdvancedPutOptions, MissDetectionConfig,
    PlaneError, PublisherBlock, PublisherPlan, Sequencing,
};

use crate::advanced_cache::CacheStore;
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
use crate::periodic::{spawn_periodic, PeriodicTask};
use crate::session::{
    LivelinessAliasError, LivelinessOptions, LivelinessToken, PublishError, Publisher, Queryable,
    QueryableError, QueryableOptions, Session, Unicast,
};
use crate::session_glue::SessionLinkActions;

impl From<QueryableError> for AdvancedPublisherError {
    fn from(e: QueryableError) -> Self {
        AdvancedPublisherError::Cache(PlaneError::new(e))
    }
}

impl From<LivelinessAliasError> for AdvancedPublisherError {
    fn from(e: LivelinessAliasError) -> Self {
        AdvancedPublisherError::Token(PlaneError::new(e))
    }
}

#[cfg(feature = "transport-shm")]
impl ShmChunk for crate::shm_buffer::IssuedBuffer {
    fn bytes(&self) -> &[u8] {
        crate::shm_buffer::IssuedBuffer::bytes(self)
    }

    fn send_handle(self: Arc<Self>) -> wz_session_core::extshm::ShmSendHandle {
        crate::shm_buffer::IssuedBuffer::send_handle(&self)
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}

/// An advanced publisher on a runtime [`Session`]: the session's plain publisher, its `@adv`
/// entities on their literal keys, and the block its samples are stamped and kept by.
pub struct AdvancedPublisher<R, T>
where
    R: SessionRuntime + 'static,
    T: TimeSource + Send + Sync + 'static,
    <R as SessionRuntime>::LinkSink: Send + Sync,
    SessionLinkActions<R, T>: Send + Sync + 'static,
    Session<R, T, Unicast>: Send + Sync + 'static,
{
    /// The plain publisher: declaring it is what asks the neighbour for the subscribers its
    /// matching reads (R2577), so the matching surface delegates to it. Taken out once, by the
    /// drop.
    publisher: ManuallyDrop<Publisher<R, T>>,
    token: Option<LivelinessToken<R, T>>,
    #[cfg(feature = "ext-pubsub-sample-miss-detection")]
    beacon: Option<PeriodicTask>,
    queryable: Option<Queryable<R, T>>,
    block: PublisherBlock,
    /// The session the samples and the beacon go out on, which the beacon's job reaches weakly: a
    /// job still running as the publisher goes sends nothing after it.
    session: Arc<Session<R, T, Unicast>>,
}

impl<R, T> AdvancedPublisher<R, T>
where
    R: SessionRuntime + 'static,
    T: TimeSource + Send + Sync + 'static,
    <R as SessionRuntime>::LinkSink: Send + Sync,
    SessionLinkActions<R, T>: Send + Sync + 'static,
    Session<R, T, Unicast>: Send + Sync + 'static,
{
    /// Declare an advanced publisher on `keyexpr`. The session's zid
    /// ([`Session::zid`]) is this publisher's source identity, stamped into
    /// every sample's `SourceInfo` and rendered into the `@adv` KE, as
    /// upstream's publisher takes its id from its session. Allocates the
    /// publisher entity id from the session counter, then (per `options`)
    /// declares the cache queryable + the liveliness token on
    /// `<keyexpr>/@adv/pub/<zid>/<eid|uhlc>/_`.
    pub fn declare(
        session: &Session<R, T, Unicast>,
        keyexpr: impl Into<String>,
        options: AdvancedPublisherOptions,
    ) -> Result<Self, AdvancedPublisherError> {
        let plan = PublisherPlan::check(
            keyexpr,
            options,
            session.zid(),
            session.node_hlc().is_stamping(),
        )?;
        let cache = plan.cache().map(CacheStore::new);
        // The publisher's entity id, from the session's own counter of the `SourceInfo.eid` id
        // space, refused once spent rather than wrapped.
        let eid = session
            .actions()
            .alloc_next_entity_id()
            .ok_or(AdvancedPublisherError::EntityIdsExhausted)?;
        let publisher =
            session.declare_publisher(plan.keyexpr().to_owned(), plan.publisher_options());
        let adv_keyexpr = plan.adv_keyexpr(eid);
        // From here a refusal retracts what stands in the order the drop retracts it.
        let queryable = match &cache {
            // R2556 — INCOMPLETE, which is upstream's default: see
            // [`crate::advanced_cache::AdvancedCache::declare`], whose declaration this is.
            Some(store) => match session.declare_queryable(
                adv_keyexpr.clone(),
                QueryableOptions::default(),
                store.query_handler(crate::timestamp_source::wall_clock_ntp64),
            ) {
                Ok(queryable) => Some(queryable),
                Err(refused) => {
                    drop(publisher);
                    return Err(refused.into());
                }
            },
            None => None,
        };
        let token = if plan.detection() {
            match session.declare_token(adv_keyexpr, LivelinessOptions::default()) {
                Ok(token) => Some(token),
                Err(refused) => {
                    drop(publisher);
                    drop(queryable);
                    return Err(refused.into());
                }
            }
        } else {
            None
        };
        let block = plan.into_block(eid, cache);
        let session = Arc::new(session.clone());
        // The beacon goes on the session itself, with no publisher of its own.
        #[cfg(feature = "ext-pubsub-sample-miss-detection")]
        let beacon = block
            .beacon_tick(&session, Self::send_beacon)
            .map(|(period, tick)| spawn_periodic(Arc::clone(session.clock()), period, tick));
        Ok(Self {
            publisher: ManuallyDrop::new(publisher),
            token,
            #[cfg(feature = "ext-pubsub-sample-miss-detection")]
            beacon,
            queryable,
            block,
            session,
        })
    }

    /// Send one beacon on `session`, with the options of its arm. A failure is not fatal: the next
    /// period sends it again.
    #[cfg(feature = "ext-pubsub-sample-miss-detection")]
    fn send_beacon(
        session: &Session<R, T, Unicast>,
        keyexpr: &str,
        payload: &[u8],
        sporadic: bool,
    ) {
        let _ = session.publish(keyexpr, payload, heartbeat_publish_options(sporadic));
    }

    /// Publish `payload` with no value metadata: [`Self::put_with`] under the default options.
    pub fn put(&self, payload: &[u8]) -> Result<usize, PublishError> {
        self.put_with(payload, AdvancedPutOptions::default())
    }

    /// R311y562 — publish `payload` with the encoding and attachment `options` carry, stamped and
    /// kept by the block ([`PublisherBlock::put_with`]). Returns the session's byte count.
    pub fn put_with(
        &self,
        payload: &[u8],
        options: AdvancedPutOptions<'_>,
    ) -> Result<usize, PublishError> {
        self.block.put_with(
            self.session.node_hlc(),
            payload,
            options,
            |payload, publish| self.session.publish(self.block.keyexpr(), payload, publish),
        )
    }

    /// [`Self::put_with`] for a chunk this runtime mapped: the same stamps and number, sent as the
    /// descriptor to a face that negotiated shared memory and kept as the chunk.
    #[cfg(feature = "transport-shm")]
    pub fn put_shm_with(
        &self,
        payload: &Arc<crate::shm_buffer::IssuedBuffer>,
        options: AdvancedPutOptions<'_>,
    ) -> Result<usize, PublishError> {
        let chunk: Arc<dyn ShmChunk> = Arc::clone(payload) as Arc<dyn ShmChunk>;
        self.block
            .put_shm_with(self.session.node_hlc(), &chunk, options, |publish| {
                self.session
                    .publish_shm(self.block.keyexpr(), payload, publish)
            })
    }

    /// Publish a Del on the publisher's key, numbered by the same counter as the puts and kept
    /// beside them ([`PublisherBlock::delete`]).
    pub fn delete(&self) -> Result<usize, PublishError> {
        self.block
            .delete(self.session.node_hlc(), |payload, publish| {
                self.session.publish(self.block.keyexpr(), payload, publish)
            })
    }

    /// The publisher's entity id.
    pub fn eid(&self) -> u32 {
        self.block.eid()
    }

    /// The publisher's global identity, `(zid, eid)`.
    pub fn id(&self) -> (&[u8], u32) {
        self.block.id()
    }

    /// The publisher's key.
    pub fn keyexpr(&self) -> &str {
        self.block.keyexpr()
    }

    /// The cache's samples, if the publisher keeps a cache (test / recovery seam).
    pub fn cache(&self) -> Option<&CacheStore> {
        self.block.cache()
    }

    /// Send one beacon now, the last published sequence number on the `@adv` key: whether one was
    /// sent ([`PublisherBlock::emit_heartbeat_once`]).
    #[cfg(feature = "ext-pubsub-sample-miss-detection")]
    pub fn emit_heartbeat_once(&self) -> bool {
        self.block
            .emit_heartbeat_once(|keyexpr, payload, sporadic| {
                Self::send_beacon(&self.session, keyexpr, payload, sporadic)
            })
    }

    /// R2619 — undeclare this publisher, upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `pub fn undeclare(self) -> PublisherUndeclaration<'a> {`:
    /// consuming, so a later put is a type error, and the drop retracts every entity in the
    /// reference library's order.
    pub fn undeclare(self) {
        drop(self);
    }
}

/// The entities go in the reference library's order of retraction
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `z_result_t _ze_undeclare_advanced_publisher_clear(_ze_advanced_publisher_t *pub) {`): the
/// publisher, the token, the beacon's job, the cache's queryable, and then the block, whose cache
/// holds the samples, and the session.
impl<R, T> Drop for AdvancedPublisher<R, T>
where
    R: SessionRuntime + 'static,
    T: TimeSource + Send + Sync + 'static,
    <R as SessionRuntime>::LinkSink: Send + Sync,
    SessionLinkActions<R, T>: Send + Sync + 'static,
    Session<R, T, Unicast>: Send + Sync + 'static,
{
    fn drop(&mut self) {
        // SAFETY: the publisher is taken out once, here, and nothing reads it after.
        drop(unsafe { ManuallyDrop::take(&mut self.publisher) });
        drop(self.token.take());
        #[cfg(feature = "ext-pubsub-sample-miss-detection")]
        drop(self.beacon.take());
        drop(self.queryable.take());
    }
}

/// What only a publisher on a runtime [`Session`] can do: ask its wrapped
/// publisher about matching, which is the plain publisher's own state.
#[cfg(feature = "session-matching")]
impl<R, T> AdvancedPublisher<R, T>
where
    R: SessionRuntime + 'static,
    T: TimeSource + Send + Sync + 'static,
    <R as SessionRuntime>::LinkSink: Send + Sync,
    SessionLinkActions<R, T>: Send + Sync + 'static,
    Session<R, T, Unicast>: Send + Sync + 'static,
{
    /// R2619 — the matching status of this publisher, upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `pub fn matching_status(&self) -> impl Resolve<ZResult<zenoh::matching::MatchingStatus>> + '_ {`,
    /// which delegates exactly as this does.
    ///
    /// The delegation is the whole point rather than a shortcut: the answer is
    /// only meaningful because declaring the wrapped publisher ASKED the
    /// neighbour for the matching subscriber declarations (R2577). A method
    /// re-implemented here would have read the same registry without anyone
    /// having filled it.
    pub fn get_matching_status(&self) -> crate::session::MatchingStatus {
        self.publisher.get_matching_status()
    }

    /// R2619 — the listener sibling of [`Self::get_matching_status`], upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `pub fn matching_listener(`,
    /// whose body is `self.publisher.matching_listener()` — the same
    /// delegation this one is.
    pub fn declare_matching_listener(
        &self,
        callback: impl FnMut(crate::session::MatchingStatus) + Send + 'static,
    ) -> Result<crate::session::MatchingListener<R, T>, crate::session::MatchingListenerError> {
        self.publisher.declare_matching_listener(callback)
    }
}

#[cfg(test)]
mod tests;
