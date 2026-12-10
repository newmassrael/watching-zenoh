// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Round 311 A8c-2a/A8c-2b/A8c-2c — the storage-aligner DRIVER (§5.11 storage
//! domain, aligner): the AP-side tokio binding for the alignment exchange. The
//! ANSWER leg ([`AlignerService`]) answers a peer's alignment query with the
//! entries it needs; the ASK leg ([`query_replica_aligner`]) pulls a peer's
//! diverging entries until this replica converges; the WIRE seam
//! ([`spawn_digest_aligner`]) auto-triggers an ASK pull from the digest
//! subscriber's `on_diff` when a divergence is detected.
//!
//! The no_std kernel ([`wz_storage::storage_aligner`] +
//! [`StorageState::answer_alignment_query`](wz_storage::storage_state::StorageState::answer_alignment_query))
//! decodes nothing and emits nothing — it takes a typed
//! [`AlignmentQuery`] and
//! returns the full `Vec<AlignmentResponse>` to send back. This module is its
//! tokio binding: an [`AlignerService`] declares a [`Queryable`] on this
//! replica's aligner keyexpr (`@zid/<zid-hex>/<config-fp>/aligner`), and each
//! inbound query is decoded from its attachment
//! ([`decode_alignment_query`](wz_storage::storage_aligner::wire::decode_alignment_query)),
//! answered by the kernel, and every response emitted on the reply seam
//! ([`AnswerParts::keyed_attached`](wz_session_core::query_sink::AnswerParts::keyed_attached)):
//! the serialized
//! [`AlignmentReply`](wz_storage::storage_aligner::AlignmentReply) rides
//! the reply attachment, the retrieved value (if any) rides the payload. It
//! shares the live [`crate::storage_service::StorageService`] state (via
//! [`StorageService::shared_state`](crate::storage_service::StorageService::shared_state)),
//! so the answer reflects the actual stored data. Dropping the service
//! undeclares the queryable (RAII teardown).
//!
//! What each message says, which key it goes on and what the storage makes of it, and the pass
//! an alignment is asked as, are `wz_storage::replica_exchange`'s, which every host shares; this
//! module is the tokio session's declarations, queries and tasks around them.
//!
//! ## zenoh anchor
//!
//! Mirrors zenoh 1.5.0 `Replication::spawn_aligner_queryable` +
//! `Replication::aligner`
//! (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs:415-467`
//! and `core/aligner_query.rs:73-172`): the queryable is declared on the
//! `aligner_key_expr_formatter` `@zid/${zid:*}/${hash_configuration:*}/aligner`
//! (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
//! @ `pub aligner_key_expr_formatter:`) with `allowed_origin(Locality::Remote)`
//! (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
//! @ `.declare_queryable(&aligner_ke)`); a query with an empty attachment is skipped
//! (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
//! @ `if query.attachment().is_none() {`, aligner_query.rs:74-80); otherwise the attachment is
//! deserialized into an `AlignmentQuery` and the matching reply(s) are emitted via `reply_to_query`
//! (aligner_query.rs:340-362): `q.reply(q.key_expr(), value).encoding(enc)
//! .attachment(bincode(reply))` for a retrieval, or an empty-payload
//! `q.reply(q.key_expr(), ZBytes::new()).attachment(bincode(reply))` for a
//! metadata-only reply.
//!
//! ## Deliberate divergences (each documented)
//!
//! - **Callback-driven, not a `recv_async` loop with a task per query.** zenoh
//!   loops `while queryable.recv_async()` and spawns a fresh task per received
//!   query (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
//!   @ `tokio::task::spawn(async move { replication.aligner(query).await });`) because its answer
//!   awaits an async `RwLock` over the replication log / storage. wz's
//!   [`StorageState::answer_alignment_query`](wz_storage::storage_state::StorageState::answer_alignment_query)
//!   is synchronous and pure over the locked snapshot — it returns the full `Vec<AlignmentResponse>` in one shot with no awaits mid-answer — so the
//!   session's queryable registry fires the answer closure directly. There is
//!   no per-query task to spawn and nothing to block the drive loop.
//! - **No replication log.** zenoh reads `EventMetadata` and `Fingerprint`s out
//!   of its `LogLatest` (aligner_query.rs:106-264). wz has no log; the kernel
//!   recomputes interval / sub-interval buckets + `EventMetadata` from the
//!   `StorageState.latest` snapshot (the [`wz_storage::storage_aligner`]
//!   divergence note). This module is unaffected — it consumes the kernel's
//!   `Vec`, however the kernel produced it.
//!
//! ## ASK side (A8c-2b)
//!
//! [`query_replica_aligner`] is the dual: it spawns a task that pulls a peer's
//! diverging entries. It serializes an [`AlignmentQuery`] onto a query
//! attachment, GETs the peer's aligner keyexpr
//! ([`Session::query`](crate::session::Session::query)) with the right
//! consolidation (`consolidation_for`), decodes each reply
//! (`decode_reply`) into an [`AlignmentReply`](wz_storage::storage_aligner::AlignmentReply) (+ a Put `Retrieval`'s
//! value), and feeds it to the kernel
//! [`process_alignment_reply`](wz_storage::storage_state::StorageState::process_alignment_reply),
//! which returns an [`AlignmentFollowup`](wz_storage::storage_aligner::AlignmentFollowup) the driver follows
//! (`next_query`) — issuing the next, finer query until convergence. zenoh
//! `spawn_query_replica_aligner` + `process_alignment_reply`
//! (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
//! @ `pub(crate) fn spawn_query_replica_aligner(`, core/aligner_reply.rs:99-303): zenoh spawns a
//! fresh task per followup; wz drains a work queue (the same request tree, one task).
//!
//! ## Coverage + the remaining live leg
//!
//! A8c-2a (answer queryable), A8c-2b (the ASK pull loop), and A8c-2c (the
//! `on_diff` → [`spawn_digest_aligner`] auto-wiring + facade + run-ci) are all
//! here. The pure decode / consolidation / followup helpers are unit tested and
//! the answer→pull convergence is proven deterministically off the wire
//! (`tests`). The async transport itself — `issue_and_collect` /
//! `run_alignment` / the `on_diff`→pull spawn — is exercised only by the live
//! **two-replica** A11 e2e, because the answer queryable + digest subscriber are
//! both [`Locality::Remote`] and so cannot be driven by a single-session
//! loopback; that is the one remaining live leg.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use wz_runtime_core::TimeSource;
use wz_session_core::link::SessionRuntime;
use wz_session_core::locality::Locality;
use wz_session_core::query_mode::ConsolidationMode;
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_storage::replica_exchange::{
    aligner_keyexpr, aligner_keyexpr_for_hex, answer_alignment_into, decode_alignment_reply_parts,
    AlignmentPass, DecodedReply, ALIGNER_QUERY_TIMEOUT_MS,
};
use wz_storage::storage_aligner::AlignmentQuery;
use wz_storage::storage_backend::StorageBackend;
use wz_storage::storage_replication::{DigestDiff, ReplicationConfig};
use wz_storage::storage_service::SharedState;

use crate::session::{
    QueryOptions, Queryable, QueryableError, QueryableOptions, Session, SubscribeError, Unicast,
};
use crate::session_glue::SessionLinkActions;
use crate::storage_replication_service::DigestSubscriber;
use crate::timestamp_source::wall_clock_ntp64;

/// How long past the query's own timeout ([`ALIGNER_QUERY_TIMEOUT_MS`]) `issue_and_collect` waits
/// for its `on_final`. The reply-timeout sweep that ends a silent query with Err and Final is a
/// task of its own, not part of `drive_session_until_terminal`, so a session driven without it
/// would never end the query; the backstop bounds the wait either way, and a session that runs
/// the sweep ends the query first.
const ALIGNER_BACKSTOP_SLACK_MS: u64 = 1_000;

/// A live aligner answer service bound to a [`Session`]: a [`Queryable`] on
/// this replica's aligner keyexpr (`@zid/<zid-hex>/<config-fp>/aligner`) that
/// answers a peer's [`AlignmentQuery`]
/// with the entries it needs to converge. Dropping it undeclares the queryable
/// (RAII teardown), so the service's lifetime is the handle's lifetime.
///
/// The queryable uses [`Locality::Remote`] so a replica does not answer its
/// OWN alignment queries (zenoh `allowed_origin(Locality::Remote)`,
/// `plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `.declare_queryable(&aligner_ke)`), and is left INCOMPLETE (zenoh declares the aligner
/// queryable without `.complete(..)`,
/// `plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `.declare_queryable(&aligner_ke)`): an asker targets a specific replica's fully-qualified
/// aligner keyexpr, so the BestMatching completeness signal is irrelevant here.
pub struct AlignerService<R: SessionRuntime, T: TimeSource> {
    _queryable: Queryable<R, T>,
}

impl<R, T> AlignerService<R, T>
where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    /// Declare the aligner answer queryable. `state` is shared with the
    /// [`StorageService`](crate::storage_service::StorageService) (pass its
    /// `shared_state()`), so each answer reflects the live stored data.
    /// `config` + `local_zid` fix the queryable keyexpr (this replica's
    /// [`aligner_keyexpr`]) and the `AlignmentReply::Discovery` identity; both
    /// must match what this replica publishes on its digest keyexpr so an asker
    /// reaches the right queryable.
    pub fn declare<B>(
        session: &Session<R, T, Unicast>,
        state: SharedState<B>,
        config: ReplicationConfig,
        local_zid: wz_session_core::session_zid::SessionZid,
    ) -> Result<Self, QueryableError>
    where
        B: StorageBackend + Send + 'static,
    {
        let keyexpr = aligner_keyexpr(&config, &local_zid);
        let queryable = session.declare_queryable(
            keyexpr,
            QueryableOptions::default().with_allowed_origin(Locality::Remote),
            move |view: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                // `now` is read at answer time for the Hot-era upper bound a
                // `Diff` answer needs; the pure core is tested with a fixed one.
                answer_alignment_into(&state, &config, &local_zid, view, out, wall_clock_ntp64());
            },
        )?;
        Ok(Self {
            _queryable: queryable,
        })
    }
}

// ============================================================================
// ASK side (A8c-2b) — the pull loop.
// ============================================================================

/// The aligner reply `view` carries, read off the reply record: the encoding a Put names, never
/// an error's.
fn decode_reply(view: &ReplyRef<'_>) -> Option<DecodedReply> {
    let encoding = view.encoding.filter(|_| view.kind == ReplyKind::Put);
    let schema = encoding
        .and_then(|(_, schema)| schema)
        .map(|schema| schema.as_cow());
    decode_alignment_reply_parts(
        view.attachment
            .map(|attachment| attachment.as_cow())
            .as_deref(),
        &view.payload.as_cow(),
        encoding.map(|(packed_id, _)| (packed_id, schema.as_deref())),
    )
}

/// Issue one alignment query on `peer_aligner_ke` carrying `query_bytes` and
/// collect every decoded reply, returning once the terminal `ResponseFinal`
/// fires. The query is fire-and-forget at the [`Session::query`] seam; the
/// session drive loop delivers replies through `on_reply` (decoded by
/// `decode_reply`) and the terminal `on_final`, which this awaits via a
/// oneshot. A rejected query (e.g. `query-get` disabled) yields no replies.
async fn issue_and_collect<R, T>(
    session: &Session<R, T, Unicast>,
    peer_aligner_ke: &str,
    query_bytes: Vec<u8>,
    consolidation: ConsolidationMode,
) -> Vec<DecodedReply>
where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let replies: Arc<Mutex<Vec<DecodedReply>>> = Arc::new(Mutex::new(Vec::new()));
    let replies_cb = Arc::clone(&replies);
    let (final_tx, final_rx) = tokio::sync::oneshot::channel::<()>();
    // `on_final` is `FnMut`; wrap the one-shot sender so the first fire sends
    // and any later fire is a no-op (take()).
    let final_tx = Arc::new(Mutex::new(Some(final_tx)));

    let issued = session.query(
        peer_aligner_ke,
        QueryOptions::get()
            .with_attachment(query_bytes)
            .with_consolidation(consolidation)
            .with_timeout_ms(ALIGNER_QUERY_TIMEOUT_MS),
        move |view: &ReplyRef<'_>| {
            if let Some(decoded) = decode_reply(view) {
                replies_cb
                    .lock()
                    .expect("aligner reply buffer poisoned")
                    .push(decoded);
            }
        },
        move |_rid: wz_session_core::wire_id::RequestId| {
            if let Some(tx) = final_tx
                .lock()
                .expect("aligner final oneshot poisoned")
                .take()
            {
                let _ = tx.send(());
            }
        },
    );

    // A rejected query yields nothing; never fatal to the alignment loop.
    if issued.is_err() {
        return Vec::new();
    }

    // Wait for the terminal `on_final` (the peer's ResponseFinal, or the
    // query-timeout sweep's Err+Final), BOUNDED by a backstop so a spawned
    // alignment task cannot hang on a peer that never answers AND a session that
    // is not running the reply-timeout sweep (the sweep is a separate task, not
    // part of `drive_session_until_terminal` -- R268). A sweep-equipped session
    // resolves on the real Err+Final well inside the backstop; otherwise the
    // backstop trips and we process whatever replies arrived. Self-bounded.
    let backstop =
        Duration::from_millis(u64::from(ALIGNER_QUERY_TIMEOUT_MS) + ALIGNER_BACKSTOP_SLACK_MS);
    let _ = tokio::time::timeout(backstop, final_rx).await;

    let mut guard = replies.lock().expect("aligner reply buffer poisoned");
    core::mem::take(&mut *guard)
}

/// Drive the alignment exchange against a peer to convergence: one [`AlignmentPass`], each of its
/// queries asked on the session and awaited before the next. The state lock is taken by the pass
/// for the replies alone, never across a query.
async fn run_alignment<R, T, B>(
    session: &Session<R, T, Unicast>,
    state: &SharedState<B>,
    config: &ReplicationConfig,
    peer_aligner_ke: String,
    initial_query: AlignmentQuery,
) where
    R: SessionRuntime,
    T: TimeSource + 'static,
    B: StorageBackend,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let mut pass = AlignmentPass::new(peer_aligner_ke, initial_query);
    while let Some(ask) = pass.next_ask() {
        let replies = issue_and_collect(
            session,
            &ask.keyexpr,
            ask.attachment.clone(),
            ask.consolidation,
        )
        .await;
        pass.answered(&ask, replies, state, config);
    }
}

/// Spawn an alignment pull against a peer replica's aligner queryable: a
/// detached task that drives `run_alignment` to convergence and resolves its
/// [`JoinHandle`](tokio::task::JoinHandle). `state` is shared with the
/// [`StorageService`](crate::storage_service::StorageService) (pass its
/// `shared_state()`), so pulled entries land in the live store. `peer_aligner_ke`
/// is the targeted replica's aligner keyexpr ([`aligner_keyexpr`] for a
/// digest-driven `Diff` pull, or [`discovery_keyexpr`](wz_storage::replica_exchange::discovery_keyexpr) for an initial
/// `Discovery`); `initial_query` is what to ask first (`Diff(diff)` from the
/// digest subscriber's `on_diff`, or `Discovery`). zenoh
/// `spawn_query_replica_aligner` (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `pub(crate) fn spawn_query_replica_aligner(`).
pub fn query_replica_aligner<R, T, B>(
    session: &Session<R, T, Unicast>,
    state: SharedState<B>,
    config: ReplicationConfig,
    peer_aligner_ke: String,
    initial_query: AlignmentQuery,
) -> tokio::task::JoinHandle<()>
where
    R: SessionRuntime + 'static,
    T: TimeSource + Send + Sync + 'static,
    B: StorageBackend + Send + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
    Session<R, T, Unicast>: Clone + Send + 'static,
{
    let session = session.clone();
    // The APPLICATION subsystem — the third of this crate's storage services,
    // classified with its two siblings (see
    // [`DigestPublisher::spawn`](crate::storage_replication_service::DigestPublisher::spawn)
    // for why upstream naming none is not a reason for wz to name none).
    crate::runtime_pool::WzRuntime::Application.spawn(async move {
        run_alignment(&session, &state, &config, peer_aligner_ke, initial_query).await;
    })
}

/// Wire the digest-divergence handoff to the aligner: declare a
/// [`DigestSubscriber`] whose `on_diff` spawns an alignment pull (`Diff`)
/// against the diverging peer. This is the seam (A8c-2c) that makes a detected
/// digest divergence automatically trigger a pull: the subscriber reports
/// `(peer_zid_hex, DigestDiff)` (R311wj), this rebuilds the peer's aligner
/// keyexpr ([`aligner_keyexpr_for_hex`]) and spawns [`query_replica_aligner`]
/// with `AlignmentQuery::Diff(diff)`. `state` is shared with the
/// [`StorageService`](crate::storage_service::StorageService) (pass its
/// `shared_state()`), so the digest the subscriber diffs AND the entries the
/// pull lands both reflect the one live store. Dropping the returned subscriber
/// undeclares it (RAII), so no further auto-pulls are spawned (an in-flight pull
/// runs to completion or its 10s timeout). zenoh `spawn_digest_subscriber` ->
/// `spawn_query_replica_aligner` (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `pub(crate) fn spawn_digest_subscriber(`, then
/// `plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `pub(crate) fn spawn_query_replica_aligner(`).
pub fn spawn_digest_aligner<R, T, B>(
    session: &Session<R, T, Unicast>,
    state: SharedState<B>,
    config: ReplicationConfig,
) -> Result<DigestSubscriber<R>, SubscribeError>
where
    R: SessionRuntime + 'static,
    T: TimeSource + Send + Sync + 'static,
    B: StorageBackend + Send + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
    Session<R, T, Unicast>: Clone + Send + 'static,
{
    let session_for_pull = session.clone();
    let state_for_declare = Arc::clone(&state);
    let config_for_declare = config.clone();
    DigestSubscriber::declare(
        session,
        state_for_declare,
        config_for_declare,
        move |peer_zid_hex: &str, diff: DigestDiff| {
            // Build the peer's aligner keyexpr synchronously: `peer_zid_hex` is
            // borrowed from the subscriber callback and is not valid past it, so
            // it must be resolved before the detached pull is spawned.
            let peer_aligner_ke = aligner_keyexpr_for_hex(&config, peer_zid_hex);
            // The JoinHandle is dropped -> the pull runs detached; the digest
            // subscriber's lifetime gates whether NEW pulls are spawned.
            query_replica_aligner(
                &session_for_pull,
                Arc::clone(&state),
                config.clone(),
                peer_aligner_ke,
                AlignmentQuery::Diff(diff),
            );
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_storage::storage_aligner::wire::encode_alignment_reply;
    use wz_storage::storage_aligner::AlignmentReply;
    use wz_storage::storage_backend::MemoryStorage;
    use wz_storage::storage_service::Lock;
    use wz_storage::storage_state::StorageState;

    fn cfg() -> ReplicationConfig {
        ReplicationConfig::new("demo/**", None, 20, 5, 6, 30, 250)
    }

    // A REAL live-session test: the aligner service declares its queryable on
    // the aligner keyexpr against a session. The cross-session answer (a remote
    // peer's AlignmentQuery -> reply) needs a TWO-INSTANCE e2e (the queryable is
    // Remote-only, so a single-session loopback cannot exercise it by
    // construction); that rides the storage-aligner track's live convergence
    // e2e. Here the decode / answer / emit core is covered by the unit tests
    // above; this asserts the declare wiring.
    #[test]
    fn aligner_service_declares_on_the_aligner_keyexpr() {
        use crate::observer::ApplicationLayerObserver;
        use crate::runtime_impl::TokioTime;
        use crate::session::TokioSession;

        let (actions, _driver) = crate::test_fixtures::recording_actions();
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let clock = Arc::new(TokioTime::new());
        let session = TokioSession::new(actions, observer, clock);

        let config = cfg();
        let state = Arc::new(Lock::new(StorageState::new(MemoryStorage::new()).unwrap()));
        let aligner = AlignerService::declare(&session, state, config, [0x01].into());
        assert!(
            aligner.is_ok(),
            "the aligner answer queryable declares on @zid/<zid>/<fp>/aligner"
        );
    }

    /// The value of a reply is read off its record, and the encoding only of a Put: an Err's
    /// encoding is the error's. Turned red by a reading that takes the encoding of any reply.
    #[test]
    fn a_reply_names_the_encoding_of_its_value_only_when_it_is_a_put() {
        use wz_session_core::sample::{EncodingHint, TimestampHint};
        let config = cfg();
        let mut source = StorageState::new(MemoryStorage::new()).unwrap();
        source
            .process_put(
                Some("demo/a"),
                vec![1],
                None,
                TimestampHint::new(wall_clock_ntp64(), &[0x01]).unwrap(),
            )
            .unwrap();
        let retrieval = source
            .answer_alignment_query(&config, &AlignmentQuery::All, &[0x01], wall_clock_ntp64())
            .into_iter()
            .find(|r| matches!(r.reply, AlignmentReply::Retrieval(_)))
            .expect("All yields a Retrieval")
            .reply;
        let attachment = encode_alignment_reply(&retrieval);
        let mut view = ReplyRef::new(1, "@zid/01/9/aligner", ReplyKind::Put, &[5, 6]);
        view.attachment = Some(attachment[..].into());
        view.encoding = Some((7, None));

        let (_, value) = decode_reply(&view).expect("a Put reply decodes");
        let value = value.expect("a Retrieval of a Put carries its value");
        assert_eq!(value.payload, vec![5, 6]);
        assert_eq!(
            value.encoding,
            Some(EncodingHint {
                packed_id: 7,
                schema: None
            })
        );

        view.kind = ReplyKind::Err;
        let (_, value) = decode_reply(&view).expect("the attachment still decodes");
        assert_eq!(value.expect("a value").encoding, None);
    }

    #[test]
    fn spawn_digest_aligner_declares_the_digest_subscriber() {
        use crate::observer::ApplicationLayerObserver;
        use crate::runtime_impl::TokioTime;
        use crate::session::TokioSession;

        let (actions, _driver) = crate::test_fixtures::recording_actions();
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let clock = Arc::new(TokioTime::new());
        let session = TokioSession::new(actions, observer, clock);

        let config = cfg();
        let state = Arc::new(Lock::new(StorageState::new(MemoryStorage::new()).unwrap()));
        // Wiring declares the digest subscriber; the on_diff -> pull spawn fires
        // only on a received divergent digest (a two-replica e2e, A11).
        let sub = spawn_digest_aligner(&session, state, config);
        assert!(
            sub.is_ok(),
            "the digest -> aligner wiring declares its peer-digest subscriber"
        );
    }
}
