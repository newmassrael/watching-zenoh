// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311wt slice 4 — the storage garbage-collection DRIVER (§5.24
//! `storage-mgr-garbage-collection`): the AP-side tokio binding that
//! periodically sweeps stale entries out of a storage's wildcard-update
//! registries.
//!
//! The no_std kernel
//! ([`StorageState::collect_garbage`](wz_storage::storage_state::StorageState::collect_garbage))
//! owns the age math (remove every registered wildcard Put / Delete older than
//! `now - lifespan`); this module is its tokio timer glue. A
//! [`GarbageCollector`] spawns a task that, every
//! `config.garbage_collection.period`, locks the shared
//! [`crate::storage_service::StorageService`] state (via
//! [`StorageService::shared_state`](crate::storage_service::StorageService::shared_state))
//! and calls `collect_garbage(wall_clock_ntp64(), lifespan)`. Dropping the
//! collector aborts the task (RAII teardown), so its lifetime is the handle's
//! lifetime — the caller MUST hold the returned handle for the storage's
//! lifetime (a dropped handle stops collecting). This mirrors the
//! [`DigestPublisher`](crate::storage_replication_service::DigestPublisher)
//! caller-driven periodic-driver pattern; the `StorageService` itself does
//! not own the timer.
//!
//! ## zenoh anchor
//!
//! Mirrors zenoh 1.5.0 `GarbageCollectionEvent`
//! (`plugins/zenoh-plugin-storage-manager/src/storages_mgt/service.rs:661-713`):
//! a `TimedEvent::periodic(config.period, ...)` that removes wildcard-registry
//! entries with `timestamp.get_time() < now - lifespan`.
//!
//! ## Clock split (deliberate, each correct for its role)
//!
//! - the PERIOD uses the session's monotonic-ms [`TimeSource::sleep`] — an
//!   interval must not wobble on an NTP step (same as `DigestPublisher`);
//! - the CUTOFF `now` uses the wall-clock NTP64 SSOT
//!   ([`wall_clock_ntp64`]) — a
//!   registry entry's age is measured against its wall-clock stamp, not a
//!   monotonic instant (whose epoch is unspecified). zenoh splits them the same
//!   way (`config.period` timer vs `SystemTime::now()` cutoff).
//!
//! ## A panic under the lock
//!
//! The storage's lock is recovered when a holder panicked
//! ([`wz_storage::storage_service::Lock`]): every closure the storage and its
//! drivers run under it leaves the state consistent before it can panic, so a
//! sweep after one runs over that state rather than skipping the tick.

use std::sync::Arc;

use wz_runtime_core::TimeSource;
use wz_session_core::link::SessionRuntime;
use wz_storage::storage_backend::StorageBackend;
use wz_storage::storage_config::GarbageCollectionConfig;
use wz_storage::storage_service::SharedState;

use crate::session::{Session, Unicast};
use crate::session_glue::SessionLinkActions;
use crate::timestamp_source::wall_clock_ntp64;

/// A running garbage collector bound to a [`Session`]: a spawned task that
/// sweeps this storage's wildcard-update registries every
/// `config.garbage_collection.period`. Dropping it aborts the task (RAII
/// teardown), so the collector's lifetime is the handle's lifetime — hold it
/// for as long as the storage should be GC'd.
pub struct GarbageCollector {
    task: tokio::task::JoinHandle<()>,
}

impl Drop for GarbageCollector {
    fn drop(&mut self) {
        // The spawned loop is detached; abort it so a dropped collector does not
        // keep sweeping a torn-down storage.
        self.task.abort();
    }
}

impl GarbageCollector {
    /// Spawn the periodic garbage collector. `state` is shared with the
    /// `StorageService`(crate::storage_service::StorageService) (pass
    /// [`StorageService::shared_state`](crate::storage_service::StorageService::shared_state)),
    /// so the sweep acts on the live registries. The loop sleeps
    /// `gc.period` then sweeps entries older than `gc.lifespan`. The kernel
    /// [`StorageState::collect_garbage`](wz_storage::storage_state::StorageState::collect_garbage)
    /// is the deterministically tested body; this is the thin timer glue over it.
    ///
    /// The caller MUST keep the returned handle alive for the storage's lifetime
    /// — dropping it aborts the sweep task.
    pub fn spawn<R, T, B>(
        session: &Session<R, T, Unicast>,
        state: SharedState<B>,
        gc: GarbageCollectionConfig,
        storage_name: &str,
    ) -> Self
    where
        R: SessionRuntime + 'static,
        T: TimeSource + Send + Sync + 'static,
        B: StorageBackend + Send + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
        Session<R, T, Unicast>: Clone + Send + 'static,
    {
        let clock = Arc::clone(session.clock());
        // The period as whole ms, floored at 1ms. `as_millis()` truncates, so a
        // sub-millisecond period (or `Duration::ZERO`) would be `0` → `sleep(0)`
        // returns Ready without yielding → the loop hot-spins, starving the
        // runtime (a current_thread executor would hang) and hammering the state
        // lock. The `.max(1)` guarantees the loop yields every tick. `u128 -> u64`
        // narrowing saturates (impossible for any realistic period).
        let period_ms = u64::try_from(gc.period.as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        let lifespan = gc.lifespan;
        let label = storage_name.to_string();
        // The APPLICATION subsystem, as for the replication publisher and for
        // the same reason: upstream's storage plugin names none
        // (`plugins/zenoh-plugin-storage-manager`), so wz makes the inherited
        // tier explicit. zenoh's nearest named analogue is the ext GC loop,
        // `ZRuntime::Application.spawn(gc_task(..))`
        // (`zenoh-ext/src/advanced_subscriber.rs`
        // @ `ZRuntime::Application.spawn(gc_task(`), which is this same
        // shape — a periodic sweep over retained state.
        // R2801 — the task holds the storage WEAKLY. It observes the storage;
        // it does not own it. Holding the `Arc` made the task a co-owner of the
        // backend, and dropping this handle only ASKS the runtime to cancel the
        // task (`abort` is processed on the runtime's own thread, later), so the
        // backend outlived the storage's owner by an unbounded moment. Harmless
        // for a map; wrong for a backend that holds its medium exclusively --
        // the filesystem backend's sidecar lock refused the reopen that follows
        // a storage's removal. Now the storage's owner is the only owner, a
        // sweep borrows it for the length of one sweep, and a tick that finds it
        // gone ends the task on its own.
        let storage = Arc::downgrade(&state);
        drop(state);
        let task = crate::runtime_pool::WzRuntime::Application.spawn(async move {
            loop {
                // PERIOD: monotonic ms sleep (interval, held OUTSIDE the lock).
                clock.sleep(period_ms).await;
                let Some(state) = storage.upgrade() else {
                    return;
                };
                // CUTOFF: wall-clock NTP64 now (the entries' stamp basis).
                //
                // R311y503 — the sweep's POSITIVE EDGE is logged, and it is the
                // only thing outside this process that can tell a wired collector
                // from an unwired one. `collect_garbage` is a `retain`: it returns
                // nothing and a swept registry looks exactly like a registry that
                // never held anything. So the lens is read either side of the
                // sweep and a line is emitted only when entries were actually
                // REMOVED -- never per tick, which would fire on an idle storage
                // and witness the timer rather than the collection.
                let ((puts_before, dels_before), (puts_after, dels_after)) = state.with(|st| {
                    let before = st.wildcard_registry_lens();
                    st.collect_garbage(wall_clock_ntp64(), lifespan);
                    (before, st.wildcard_registry_lens())
                });
                let swept = (puts_before - puts_after) + (dels_before - dels_after);
                if swept > 0 {
                    log::info!(
                        "wz storage '{label}': garbage collected {swept} stale \
                         wildcard-update entr{} (puts {puts_before}->{puts_after}, \
                         deletes {dels_before}->{dels_after})",
                        if swept == 1 { "y" } else { "ies" }
                    );
                }
            }
        });
        Self { task }
    }
}
