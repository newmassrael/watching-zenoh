// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The digest of a replicated storage (`storage-replication`) on a session of the Rust API: the
//! publication of this replica's digest, and the reading of its peers'.
//!
//! What a digest is, the key it goes on and what a peer's says against this replica's are
//! [`wz_storage::replica_exchange`]'s; this is upstream's `spawn_digest_publisher` and
//! `spawn_digest_subscriber` (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
//! @ `pub(crate) fn spawn_digest_publisher(`) around them, on a thread of the host and a
//! subscriber of the session.
//!
//! A replica is named by its session's zid ([`session_zid`]), as upstream's is
//! (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
//! @ `zid = replication.zenoh_session.zid(),`), so the key a digest is published on and the
//! aligner a peer then asks are the session's own.

use std::io;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use zenoh::pubsub::Subscriber;
use zenoh::sample::{Locality, Sample};
use zenoh::{Session, Wait};

use wz_host_sync::{monotonic_ns, ThreadRole};
use wz_node_time::timestamp_source::{wall_clock_ntp64, wall_clock_unix_ms};
use wz_storage::replica_exchange::{
    digest_frame, digest_keyexpr_zid_hex, digest_subscribe_keyexpr, peer_divergence,
};
use wz_storage::storage_backend::StorageBackend;
use wz_storage::storage_replication::{DigestDiff, JitterSequence, ReplicationConfig};
use wz_storage::storage_service::{Lock, SharedState};
use wz_storage::storage_state::StorageState;

use crate::periodic::{Periodic, Sleeper};
use crate::session_zid;

/// The publication of a storage's digest every `interval` of its [`ReplicationConfig`], on a
/// thread of the host. Dropping it ends the publications.
pub struct DigestPublisher {
    _cycles: Periodic,
}

impl DigestPublisher {
    /// Publish the digest of the storage whose data is `state` (its
    /// [`shared_state`](wz_storage::storage_service::StorageService::shared_state)) on
    /// `session`, on upstream's schedule: the first cycle waits for the next interval boundary
    /// the fleet shares, read once from the wall clock; each cycle waits the propagation delay
    /// before it reads the storage, and the jitter before it puts; and the cycle's own length is
    /// taken from the sleep that closes it, so the period is the interval.
    ///
    /// The storage is held weakly, borrowed for the read that builds each digest; the first cycle
    /// that finds it dropped ends the thread.
    pub fn spawn<B>(
        session: &Session,
        state: SharedState<B>,
        config: ReplicationConfig,
    ) -> io::Result<Self>
    where
        B: StorageBackend + Send + 'static,
    {
        let session = session.clone();
        let storage = Arc::downgrade(&state);
        drop(state);
        static CYCLES: ThreadRole = ThreadRole::new("zext-digest");
        let cycles = Periodic::spawn(&CYCLES, move |sleeper| {
            publish_cycles(&session, &storage, &config, sleeper);
        })?;
        Ok(Self { _cycles: cycles })
    }
}

/// What the cycles of a [`DigestPublisher`] wait by, and the clock their length is read from.
trait Cadence {
    /// Sleep `ms` milliseconds: `true` when they passed, `false` when the publications are to end.
    fn sleep(&self, ms: u64) -> bool;

    /// The time of a clock that only goes forward, in nanoseconds.
    fn now_ns(&self) -> u64;
}

impl Cadence for Sleeper {
    fn sleep(&self, ms: u64) -> bool {
        Self::sleep(self, ms)
    }

    fn now_ns(&self) -> u64 {
        monotonic_ns()
    }
}

/// The cycles of a [`DigestPublisher`], one after another until a sleep of `cadence` says they are
/// to end or the storage is dropped.
fn publish_cycles<B: StorageBackend>(
    session: &Session,
    storage: &Weak<Lock<StorageState<B>>>,
    config: &ReplicationConfig,
    cadence: &impl Cadence,
) {
    let zid = session_zid(session);
    if !cadence.sleep(config.alignment_delay_ms(wall_clock_unix_ms())) {
        return;
    }
    let mut jitter = JitterSequence::for_replica(zid.as_slice());
    loop {
        let cycle_start_ns = cadence.now_ns();
        if !cadence.sleep(config.propagation_delay_ms()) {
            return;
        }
        let Some(state) = storage.upgrade() else {
            return;
        };
        let (keyexpr, digest) = digest_frame(&state, config, zid.as_slice(), wall_clock_ntp64());
        drop(state);
        // The jitter sits between the read and the put: it spreads when the fleet sends, while the
        // digest still describes the moment the propagation delay ended.
        let publication_delay = config.publication_delay_ms(jitter.next_draw());
        if !cadence.sleep(publication_delay) {
            return;
        }
        // A put the session refuses is lost: the next cycle publishes the whole digest again.
        let _ = session.put(keyexpr.as_str(), digest).wait();
        let elapsed_ms = cadence.now_ns().saturating_sub(cycle_start_ns) / 1_000_000;
        match config.post_publication_delay_ms(elapsed_ms) {
            Ok(rest) => {
                if !cadence.sleep(rest) {
                    return;
                }
            }
            // A cycle longer than the interval starts the next at once, as upstream's does; the
            // line is the one sign that the configuration defeats itself.
            Err(overrun) => log::warn!(
                "{overrun} (incl. delay: {} ms)",
                publication_delay.saturating_add(config.propagation_delay_ms())
            ),
        }
    }
}

/// The reading of the digests a storage's peers publish: a subscriber of the session that hands
/// what this replica lacks against a peer, with the peer's zid, to its caller. Dropping it
/// undeclares the subscriber.
///
/// Only a remote replica's digest is read, as upstream's subscriber is declared with
/// `allowed_origin(Locality::Remote)`
/// (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `.declare_subscriber(&digest_key_sub)`): a replica does not compare itself with itself.
pub struct DigestSubscriber {
    _subscriber: Subscriber<()>,
}

impl DigestSubscriber {
    /// Read the peers' digests for the storage whose data is `state`, and call `on_diff` with
    /// the peer's zid, as its digest's key spells it, and the [`DigestDiff`] for each digest this
    /// replica diverges from. The storage is held weakly.
    pub fn declare<B>(
        session: &Session,
        state: SharedState<B>,
        config: ReplicationConfig,
        on_diff: impl FnMut(&str, DigestDiff) + Send + 'static,
    ) -> zenoh::Result<Self>
    where
        B: StorageBackend + Send + 'static,
    {
        let storage = Arc::downgrade(&state);
        drop(state);
        let keyexpr = digest_subscribe_keyexpr(&config);
        let on_diff = Mutex::new(on_diff);
        let subscriber = session
            .declare_subscriber(keyexpr)
            .allowed_origin(Locality::Remote)
            .callback(move |sample: Sample| {
                // A digest carries no zid of its own; a key that names none is no digest.
                let Some(peer_zid_hex) = digest_keyexpr_zid_hex(sample.key_expr().as_str()) else {
                    return;
                };
                let Some(state) = storage.upgrade() else {
                    return;
                };
                let digest = sample.payload().to_bytes();
                let diff = peer_divergence(&state, &config, &digest, wall_clock_ntp64());
                drop(state);
                if let Some(diff) = diff {
                    let mut on_diff = on_diff.lock().unwrap_or_else(PoisonError::into_inner);
                    (*on_diff)(peer_zid_hex, diff);
                }
            })
            .wait()?;
        Ok(Self {
            _subscriber: subscriber,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
