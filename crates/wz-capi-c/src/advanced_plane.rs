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

use core::cell::Cell;
#[cfg(feature = "zenoh-c-shared-memory")]
use std::sync::Arc;

use wz_capi_port::SessionApi;
use wz_capi_port::{FanoutError, FilterId, FilterPlane, WireKey};
#[cfg(all(
    test,
    feature = "timestamping",
    feature = "peer",
    feature = "listen-in-background"
))]
use wz_ext_pubsub::advanced_cache::CacheStore;
use wz_ext_pubsub::advanced_publisher::host::PublisherEntities;
use wz_ext_pubsub::advanced_publisher::{
    AdvancedPublisherError, AdvancedPublisherOptions, AdvancedPutOptions, PublisherBlock,
    PublisherPlan,
};
use wz_node_time::node_clock::NodeHlcRef;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::publish_options::{PublishError, PublishOptions};
use wz_session_core::sample::{EncodingHint, TimestampHint};
use wz_session_core::session_zid::SessionZid;

use crate::session::EngineHold;

/// One zenoh-c session, as its advanced publishers declare and send on it: every declaration and
/// every sample goes through the session's engine, by the port.
pub(crate) struct CPlane {
    engine: EngineHold,
}

impl CPlane {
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

    /// The session's node clock, which stamps every sample, lent for one use: the one the engine's
    /// place holds, which stamps the session's own publications too.
    #[cfg(feature = "os-host")]
    fn clock(&self) -> NodeHlcRef<'_> {
        self.engine.node_clock().view()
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
                    options.allowed_destination,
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

    /// Send one sample to every face and the session's own plane, so it reaches a subscriber of
    /// this very session as well as every peer: the publication `z_put` makes on a literal key.
    fn publish(
        &self,
        keyexpr: &str,
        payload: &[u8],
        options: &PublishOptions<'_>,
    ) -> Result<usize, FanoutError> {
        self.engine
            .publish_on_wire_all(keyexpr, &WireKey::literal(), payload, options)
    }

    /// Send a chunk of shared memory: the descriptor where a face negotiated shared memory, for a
    /// chunk this runtime mapped; any other chunk goes as its bytes. The engine is asked through
    /// the port, as a put of a chunk is.
    #[cfg(feature = "zenoh-c-shared-memory")]
    fn publish_shm(
        &self,
        keyexpr: &str,
        payload: &Arc<dyn wz_ext_pubsub::advanced_publisher::ShmChunk>,
        options: &PublishOptions<'_>,
    ) -> Result<usize, FanoutError> {
        match Arc::clone(payload)
            .into_any()
            .downcast::<wz_shm_host::shm_buffer::IssuedBuffer>()
        {
            #[cfg(feature = "os-host")]
            Ok(chunk) => self.engine.publish_shm_on_wire_all(
                keyexpr,
                &WireKey::literal(),
                wz_shm_host::shm_buffer::IssuedBuffer::into_send_handle(chunk),
                options,
            ),
            Err(_) => self.publish(keyexpr, payload.bytes(), options),
        }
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

/// Why a sample of an advanced publisher was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleRefused {
    /// The publisher made none: its session has no time to stamp one with, or its cache no room.
    Unmade,
    /// It was made, and the session's engine refused it, as it refuses a put of the session's own.
    Unsent(FanoutError),
}

/// What a publisher's block makes of a sample that `make` hands it, with the engine's own refusal
/// of the sample, which the block's answer has no words for, read from where `make` had it kept
/// ([`keeping`]).
fn told(
    make: impl FnOnce(&Cell<Option<FanoutError>>) -> Result<usize, PublishError>,
) -> Result<usize, SampleRefused> {
    let refused = Cell::new(None);
    make(&refused).map_err(|_| {
        refused
            .get()
            .map_or(SampleRefused::Unmade, SampleRefused::Unsent)
    })
}

/// What the engine made of a sample, as the block that sent it is told, its refusal kept in
/// `refused`.
fn keeping(
    refused: &Cell<Option<FanoutError>>,
    sent: Result<usize, FanoutError>,
) -> Result<usize, PublishError> {
    sent.map_err(|why| {
        refused.set(Some(why));
        PublishError::TransportUnavailable
    })
}

/// An advanced publisher of a zenoh-c session: the question its plain publisher asks, its `@adv`
/// entities and the beacon's job (`wz-ext-pubsub`'s host of them on the session's engine), and the
/// block its samples are stamped and kept by.
pub(crate) struct SessionPublisher {
    /// The plain publisher, retracted first; `Some` until the drop.
    publisher: Option<PublisherInterest>,
    /// The token, the beacon's job and the cache's queryable; `Some` until the drop.
    entities: Option<PublisherEntities<EngineHold>>,
    block: PublisherBlock,
    /// Where the publisher sends, which its matching counts.
    #[cfg(feature = "os-host")]
    destination: wz_session_core::locality::Locality,
    /// The encoding the declaration stated, which a put that states none carries.
    encoding: Option<EncodingHint>,
    plane: CPlane,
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
        let plan = PublisherPlan::check(keyexpr, options, zid, plane.clock().is_stamping())?;
        let stated = plan.publisher_options();
        let (publisher, eid) = plane.declare_publisher(plan.keyexpr(), &stated)?;
        // A refusal retracts what the host declared, then the plain publisher, as upstream's
        // declaration lets go of what it made.
        let (block, entities) =
            PublisherEntities::declare(&plane.engine, plan, eid, publisher.id, CPlane::refusal)?;
        Ok(Self {
            publisher: Some(publisher),
            entities: Some(entities),
            block,
            #[cfg(feature = "os-host")]
            destination: stated.allowed_destination,
            encoding: None,
            plane,
        })
    }

    /// This, its declaration having stated `encoding`.
    pub(crate) fn carrying(mut self, encoding: Option<EncodingHint>) -> Self {
        self.encoding = encoding;
        self
    }

    /// What one put is made with: what it `stated`, and the publisher's encoding where it stated
    /// none.
    fn put_options<'a>(&'a self, stated: AdvancedPutOptions<'a>) -> AdvancedPutOptions<'a> {
        match &self.encoding {
            Some(encoding) if stated.encoding.is_none() => {
                stated.with_encoding_ref(encoding.view())
            }
            _ => stated,
        }
    }

    /// The publisher's entity id.
    pub(crate) fn eid(&self) -> u32 {
        self.block.eid()
    }

    /// The publisher's key, where its block keeps it.
    pub(crate) fn keyexpr(&self) -> &str {
        self.block.keyexpr()
    }

    /// What the publisher's matching is read from: the write filter of the plain publisher it
    /// sends through, on the session's engine.
    #[cfg(feature = "os-host")]
    pub(crate) fn match_host(&self) -> crate::advanced::AdvMatchHost {
        crate::advanced::AdvMatchHost {
            engine: self.plane.engine.clone(),
            keyexpr: self.block.keyexpr().to_owned(),
            destination: self.destination,
            filter: self.publisher.as_ref().and_then(|publisher| publisher.id),
        }
    }

    /// `options` of one of the publisher's own samples, made through its plain publisher: a link
    /// its gate is closed on is sent none (`link-history-gate`).
    fn through<'o>(&self, options: PublishOptions<'o>) -> PublishOptions<'o> {
        #[cfg(feature = "link-history-gate")]
        if let Some(filter) = self.publisher.as_ref().and_then(|publisher| publisher.id) {
            return options.with_publisher(filter);
        }
        options
    }

    /// Publish `payload` with what `options` state; what the session answered.
    pub(crate) fn put_with(
        &self,
        payload: &[u8],
        options: AdvancedPutOptions<'_>,
    ) -> Result<usize, SampleRefused> {
        let options = self.put_options(options);
        told(|refused| {
            self.block
                .put_with(self.plane.clock(), payload, options, |payload, options| {
                    keeping(
                        refused,
                        self.plane
                            .publish(self.block.keyexpr(), payload, &self.through(options)),
                    )
                })
        })
    }

    /// Publish a chunk of shared memory, kept as the chunk.
    #[cfg(feature = "zenoh-c-shared-memory")]
    pub(crate) fn put_shm_with(
        &self,
        chunk: &Arc<dyn wz_ext_pubsub::advanced_publisher::ShmChunk>,
        options: AdvancedPutOptions<'_>,
    ) -> Result<usize, SampleRefused> {
        let options = self.put_options(options);
        told(|refused| {
            self.block
                .put_shm_with(self.plane.clock(), chunk, options, |publish| {
                    keeping(
                        refused,
                        self.plane
                            .publish_shm(self.block.keyexpr(), chunk, &self.through(publish)),
                    )
                })
        })
    }

    /// Publish a Del on the publisher's key, with `timestamp` where the caller states one and the
    /// publisher's stamp where it does not.
    pub(crate) fn delete_at(
        &self,
        timestamp: Option<&TimestampHint>,
    ) -> Result<usize, SampleRefused> {
        told(|refused| {
            self.block
                .delete_at(self.plane.clock(), timestamp, |payload, options| {
                    keeping(
                        refused,
                        self.plane
                            .publish(self.block.keyexpr(), payload, &self.through(options)),
                    )
                })
        })
    }

    /// The cache's samples, if the publisher keeps a cache.
    #[cfg(all(
        test,
        feature = "timestamping",
        feature = "peer",
        feature = "listen-in-background"
    ))]
    fn cache(&self) -> Option<&CacheStore> {
        self.block.cache()
    }
}

/// The entities go in the reference library's order of retraction
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `z_result_t _ze_undeclare_advanced_publisher_clear(_ze_advanced_publisher_t *pub) {`): the
/// publisher, then the token, the beacon's job and the cache's queryable, which the host retracts
/// in that order, and then the block, whose cache holds the samples.
impl Drop for SessionPublisher {
    fn drop(&mut self) {
        drop(self.publisher.take());
        drop(self.entities.take());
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
    feature = "peer",
    feature = "listen-in-background"
))]
mod tests {
    use super::*;

    use std::time::Duration;

    use wz_ext_pubsub::advanced_cache::CacheConfig;
    use wz_ext_pubsub::advanced_publisher::{MissDetectionConfig, Sequencing};

    use crate::abi::z_owned_session_t;
    #[cfg(feature = "os-host")]
    use crate::session::quiet_peer::engine_of;
    use crate::session::quiet_peer::{close, open_stating};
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
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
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
            publisher
                .put_with(b"x", AdvancedPutOptions::default())
                .expect("the put is accepted");
            assert_eq!(
                publisher.cache().map(CacheStore::len),
                Some(1),
                "the publisher holds the sample it put, so it was declared and is live"
            );
            drop(publisher);
            close(clocked);
        }
    }

    /// A subscriber hears a publisher of its own session only where the build carries local
    /// delivery (`local-subscriber`); without it the same session's puts reach none of these. The
    /// session is the simulated world's (`crate::sim_world`): its beacon and its periodic query run
    /// on the world's time, by the test's turns.
    #[cfg(all(
        feature = "local-subscriber",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step",
        feature = "time-base"
    ))]
    mod same_session {
        use super::*;

        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        use wz_ext_pubsub::advanced_subscriber::{
            AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig, RecoveryConfig,
        };

        use crate::sim_world::World;

        /// The world's time a session is run for before its callback's count is read: past two of
        /// the longest period of these tests, the periodic query's.
        const SETTLED_MS: u64 = 1_100;

        /// A publisher with a cache and miss detection on a session that holds a clock, and a
        /// subscriber of the SAME session built with `subscriber`, and three puts. Returns how many
        /// the subscriber's callback ran for once the session has settled ([`SETTLED_MS`]).
        ///
        /// The session settles once the subscriber is declared, so its startup get, which nothing
        /// answers yet, is over before the publisher puts, as it is on the library this was measured
        /// against. A get still out would hold the puts, and the subscriber asks the publisher's cache
        /// of one sample for them, as both upstreams' subscribers ask: the newest is then delivered
        /// first and the two before it are late.
        fn same_session_received(subscriber: AdvancedSubscriberOptions) -> usize {
            let seen = Arc::new(AtomicUsize::new(0));
            let counter = seen.clone();
            let world = World::new();
            let session = world.opened(
                &[
                    ("mode", "\"peer\"".to_owned()),
                    ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
                    ("timestamping/enabled", "true".to_owned()),
                ],
                "the peer opens",
            );
            // SAFETY: a session this test opens and lets go of, the engine, the subscriber and the
            // publisher dropped first.
            unsafe {
                let engine = engine_of(&session);
                let subscriber =
                    EngineSubscriber::declare(&engine, "wz/adv/same", subscriber, move |_sample| {
                        counter.fetch_add(1, Ordering::SeqCst);
                    })
                    .expect("the subscriber declares on the session's engine");
                world.run_ms(SETTLED_MS);
                let mut options = AdvancedPublisherOptions::default();
                options.sequencing = Sequencing::SequenceNumber;
                options.cache = Some(CacheConfig::default());
                options.sample_miss_detection =
                    MissDetectionConfig::default().heartbeat(Duration::from_millis(50));
                let publisher = declare(&session, "wz/adv/same", options)
                    .unwrap_or_else(|_| panic!("a clocked session accepts it"));
                for _ in 0..3 {
                    publisher
                        .put_with(b"x", AdvancedPutOptions::default())
                        .expect("the put is accepted");
                }
                world.run_ms(SETTLED_MS);
                drop(publisher);
                drop(subscriber);
            }
            world.end([session]);
            seen.load(Ordering::SeqCst)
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
            let periodic = AdvancedSubscriberOptions::default().with_recovery(
                RecoveryConfig::new().with_periodic_queries(Duration::from_millis(500)),
            );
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
                .with_recovery(
                    RecoveryConfig::new().with_periodic_queries(Duration::from_millis(500)),
                );
            assert_eq!(same_session_received(all), 3);
        }
    }

    /// THE PLANE ACCEPTS A HEARTBEAT FROM THE CALLING THREAD. This `#[test]` runs on a thread that is
    /// inside no runtime, as a C application thread is; the beacon is the engine's job and asks the
    /// thread for none. The count is what separates a plane that holds the publisher from one that
    /// does not.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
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
                .put_with(b"x", AdvancedPutOptions::default())
                .expect("the plane holds the publisher that was declared on it");
            drop(publisher);
            close(session);
        }
    }
}
