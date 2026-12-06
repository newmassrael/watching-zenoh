// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tokio engine's session as the host of a storage (§5.11, §5.24): the
//! [`StorageHost`] of this engine's [`Session`], over which
//! [`wz_storage::storage_service::StorageService`] declares its capture
//! [`Subscriber`] and its answering [`Queryable`].
//!
//! The service itself (the binding, the shared data, the reading of a refusal)
//! is the storage plane's, written once for every host; what this module adds
//! is what only this session knows: how it declares the two, which of its
//! refusals say that nothing reached the wire, the clock an unstamped sample is
//! stamped with, and the `storage-mgr-complete-flag` gate on the answer's
//! COMPLETE bit.
//!
//! ## Fallback timestamp (the §5.18 seam)
//!
//! zenoh stamps an un-timestamped sample with the session HLC
//! (`sample.timestamp().cloned().unwrap_or(session.new_timestamp())`,
//! `plugins/zenoh-plugin-storage-manager/src/storages_mgt/service.rs`). This
//! host routes the same fallback through the §5.18 timestamp-source seam
//! ([`crate::timestamp_source::FallbackStamp`]) over the storage's
//! `local_zid` and the session's node clock, so a fallback stamp is the same
//! NTP64 word shape a real publisher's timestamp carries and competes with it
//! by time. Without `time-hlc` the source is the bare
//! [`wall_clock_ntp64`](crate::timestamp_source::wall_clock_ntp64), which is
//! not monotonic across NTP adjustments and lets two un-timestamped Puts within
//! one fraction-tick collide; with `time-hlc` the node's `uhlc::HLC` removes
//! both limits. A sample that carries a timestamp always uses it.

use wz_runtime_core::TimeSource;
use wz_session_core::link::SessionRuntime;
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::sample::TimestampHint;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;
use wz_storage::storage_backend::MemoryStorage;
pub use wz_storage::storage_service::{SharedState, StorageHost};

use crate::session::{
    Queryable, QueryableError, QueryableOptions, Session, SubscribeError, SubscribeOptions,
    Subscriber, Unicast,
};
use crate::session_glue::SessionLinkActions;

/// A storage hosted on this engine's unicast [`Session`], over a backend `B`
/// (the in-memory `History::Latest` [`MemoryStorage`] by default).
pub type StorageService<R, T, B = MemoryStorage> =
    wz_storage::storage_service::StorageService<Subscriber<R>, Queryable<R, T>, B>;

/// Why a storage could not be hosted on this engine's session.
pub type StorageServiceError =
    wz_storage::storage_service::StorageServiceError<SubscribeError, QueryableError>;

/// R311y59 (§5.24 `storage-mgr-complete-flag`) — resolve the storage queryable's
/// COMPLETE bit. Under the cfg the configured value drives it (a storage may be
/// declared partial / non-authoritative); with the gate compiled out the queryable
/// is always COMPLETE (a storage is the authoritative answerer for its keyexpr).
#[cfg(feature = "storage-mgr-complete-flag")]
fn storage_queryable_complete(configured: bool) -> bool {
    configured
}
#[cfg(not(feature = "storage-mgr-complete-flag"))]
fn storage_queryable_complete(configured: bool) -> bool {
    let _ = configured;
    true
}

impl<R, T> StorageHost for Session<R, T, Unicast>
where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    type Capture = Subscriber<R>;
    type Answer = Queryable<R, T>;
    type CaptureError = SubscribeError;
    type AnswerError = QueryableError;

    fn declare_capture<F>(
        &self,
        keyexpr: &str,
        on_sample: F,
    ) -> Result<Subscriber<R>, SubscribeError>
    where
        F: FnMut(&SampleRef<'_>) + Send + 'static,
    {
        self.declare_subscriber(keyexpr, SubscribeOptions::default(), on_sample)
    }

    fn declare_answer<F>(
        &self,
        keyexpr: &str,
        complete: bool,
        on_query: F,
    ) -> Result<Queryable<R, T>, QueryableError>
    where
        F: FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static,
    {
        self.declare_queryable(
            keyexpr,
            QueryableOptions::default().with_complete(storage_queryable_complete(complete)),
            on_query,
        )
    }

    // R311y450 — the clock is BORROWED from the session, not built here: a
    // second HLC over the same node zid (the advanced publisher holds the
    // other) would put two `uhlc::ID`s with separate `last_time` on one node.
    fn fallback_stamp(
        &self,
        local_zid: &SessionZid,
    ) -> impl FnMut() -> TimestampHint + Send + 'static {
        let stamper = crate::timestamp_source::FallbackStamp::new(
            local_zid.to_vec(),
            self.node_hlc().clone(),
        );
        move || stamper.stamp()
    }

    /// R2743 — only `TransportUnavailable` is "the wire was not reachable": its
    /// own documentation says the DECLARE was not emitted and prescribes
    /// re-declaring once the session re-establishes, which is what `rebind`
    /// does. `InvalidKeyexpr`, `ExceedsCapacity` and `FeatureDisabled` are
    /// properties of the storage's configuration or build and would fail on every
    /// later session.
    ///
    /// `FragmentChainAbandoned` is excluded although its doc also says
    /// re-declaring is the repair: it records that fragments MAY ALREADY BE ON THE
    /// WIRE, followed by a stop fragment, where `TransportUnavailable` guarantees
    /// nothing was emitted. What a peer believes after a partial declare is
    /// unmeasured, so it is not tolerated.
    fn capture_unreachable(error: &SubscribeError) -> bool {
        matches!(error, SubscribeError::TransportUnavailable)
    }

    /// [`Self::capture_unreachable`], for the queryable's twin variant.
    fn answer_unreachable(error: &QueryableError) -> bool {
        matches!(error, QueryableError::TransportUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queryable_complete_resolves_per_gate() {
        // R311y59 — the storage-mgr-complete-flag gate (the storage twin of the
        // adminspace admin_write_permit idiom): under the cfg the configured value
        // drives the queryable's COMPLETE bit; with the gate compiled out the
        // queryable is always complete (the pre-y59 authoritative behavior).
        #[cfg(feature = "storage-mgr-complete-flag")]
        {
            assert!(storage_queryable_complete(true));
            assert!(
                !storage_queryable_complete(false),
                "a PARTIAL storage is declarable under the gate"
            );
        }
        #[cfg(not(feature = "storage-mgr-complete-flag"))]
        {
            assert!(storage_queryable_complete(true));
            assert!(
                storage_queryable_complete(false),
                "gate elided -> always complete"
            );
        }
    }

    #[test]
    fn only_a_declaration_that_reached_no_wire_hosts_the_storage_unbound() {
        type Host = crate::session::TokioSession;
        assert!(<Host as StorageHost>::capture_unreachable(
            &SubscribeError::TransportUnavailable
        ));
        assert!(<Host as StorageHost>::answer_unreachable(
            &QueryableError::TransportUnavailable
        ));
        assert!(!<Host as StorageHost>::capture_unreachable(
            &SubscribeError::FeatureDisabled
        ));
        assert!(!<Host as StorageHost>::answer_unreachable(
            &QueryableError::FeatureDisabled
        ));
    }

    // A REAL live-session test of the driver wiring (not just the kernel
    // methods): build a session, declare an actual StorageService (the
    // routed declare_subscriber + complete queryable), then a loopback
    // publish must reach the capture subscriber and land in the store,
    // observed through `with_state`. Exercises StorageService::declare, the
    // shared state, the capture closure, and with_state — the
    // session-wiring the free-function tests above cannot cover. Mirrors
    // `session::tests::declared_subscriber_fires_on_loopback_publish`.
    #[cfg(all(feature = "declare-subscriber", feature = "pubsub-allow-loop"))]
    #[test]
    fn declared_storage_captures_a_loopback_publish_observed_via_with_state() {
        use crate::observer::ApplicationLayerObserver;
        use crate::runtime_impl::TokioTime;
        use crate::session::{PublishOptions, TokioSession};
        use std::sync::Arc;
        use wz_session_core::locality::Locality;
        use wz_storage::storage_config::StorageConfig;

        let (actions, _driver) = crate::test_fixtures::recording_actions();
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let clock = Arc::new(TokioTime::new());
        let session = TokioSession::new(actions, observer, clock);

        let storage = StorageService::declare(
            &session,
            &StorageConfig::new("demo", "demo/**", "mem"),
            [0x01].into(),
        )
        .expect("storage declare succeeds against the test link");

        let fired = session
            .publish(
                "demo/a",
                b"v1",
                PublishOptions::put().with_locality(Locality::SessionLocal),
            )
            .expect("loopback publish");
        assert_eq!(fired, 1, "the storage's capture subscriber fired once");

        storage.with_state(|st| {
            assert_eq!(
                st.get_newest(Some("demo/a"))
                    .unwrap()
                    .map(|d| d.payload.clone()),
                Some(b"v1".to_vec()),
                "the declared storage captured the loopback publish into the store"
            );
        });
    }

    // R311y61 — the §5.24 COMPOSITION proof: a strip-configured StorageConfig
    // drives a LIVE StorageService over a Volume-created backend, end to end. A
    // loopback publish UNDER the mount is captured into the backend under the
    // STRIPPED (relative) key, and a query RESTORES the full keyexpr on the
    // reply — proving Volume(create_storage) + StorageConfig(key_expr / complete
    // / strip_prefix) + the live capture/answer service COMPOSE (closing the
    // §5.24 "atoms built but unwired into a live storage path" gap). Gated on
    // `storage-mgr-strip-prefix`: without it `declare_with_backend` ignores the
    // prefix and the storage would hold the full key.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "pubsub-allow-loop",
        feature = "storage-mgr-strip-prefix"
    ))]
    #[test]
    fn strip_configured_storage_captures_stripped_and_restores_on_query() {
        use crate::observer::ApplicationLayerObserver;
        use crate::reply_sink::ReplyRef;
        use crate::runtime_impl::TokioTime;
        use crate::session::{PublishOptions, QueryOptions, TokioSession};
        use std::sync::{Arc, Mutex};
        use wz_session_core::locality::Locality;
        use wz_storage::storage_config::StorageConfig;
        use wz_storage::storage_volume::{MemoryVolume, Volume};

        let (actions, _driver) = crate::test_fixtures::recording_actions();
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let clock = Arc::new(TokioTime::new());
        let session = TokioSession::new(actions, observer, clock);

        // A storage mounted at home/kitchen, holding keys RELATIVE to it.
        let mut config = StorageConfig::new("kitchen", "home/kitchen/**", "mem");
        config.strip_prefix = Some("home/kitchen".into());

        // The backend comes from a Volume (create_storage), wiring the §5.24
        // factory into the live service.
        let backend = MemoryVolume
            .create_storage(&mut config)
            .expect("in-memory volume create");
        let storage =
            StorageService::declare_with_backend(&session, &config, [0x01].into(), backend)
                .expect("strip-configured storage declares against the test link");

        // A loopback publish UNDER the mount fires the capture subscriber.
        let fired = session
            .publish(
                "home/kitchen/temp",
                b"v1",
                PublishOptions::put().with_locality(Locality::SessionLocal),
            )
            .expect("loopback publish");
        assert_eq!(fired, 1, "the storage's capture subscriber fired once");

        // CAPTURE leg (kept): the value is stored under the RELATIVE (stripped)
        // key on the live path, never under the full keyexpr.
        storage.with_state(|st| {
            assert_eq!(
                st.get_newest(Some("temp")).unwrap().map(|d| d.payload),
                Some(b"v1".to_vec()),
                "the live capture stored the key RELATIVE to the mount"
            );
            assert!(
                st.get_newest(Some("home/kitchen/temp")).unwrap().is_none(),
                "the full keyexpr is not a stored key under strip"
            );
        });

        // RESTORE leg (over the LIVE path): a real loopback GET drives the
        // declared queryable's callback inline (SessionLocal locality), which
        // runs the gate's answer_into + strip restore. The recorded reply must
        // carry the RESTORED full keyexpr `home/kitchen/temp` with payload v1 —
        // proving the queryable -> answer_into -> restore wiring, not just the
        // kernel method. The recorder is Arc<Mutex<..>> because the on_reply
        // closure is `Send + 'static`.
        let replies = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
        let rec = Arc::clone(&replies);
        session
            .query(
                "home/kitchen/*",
                QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
                move |reply: &ReplyRef<'_>| {
                    rec.lock()
                        .expect("reply recorder poisoned")
                        .push((reply.keyexpr.to_string(), reply.payload.to_vec()));
                },
                |_rid| {},
            )
            .expect("loopback query fires the declared queryable inline");

        let got = replies.lock().expect("reply recorder poisoned").clone();
        assert_eq!(
            got,
            vec![(String::from("home/kitchen/temp"), b"v1".to_vec())],
            "the live loopback query restores the full keyexpr from the stored relative key"
        );
    }
}
