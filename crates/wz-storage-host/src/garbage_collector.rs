// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sweep of a storage's wildcard updates (`storage-mgr-garbage-collection`), on a thread of
//! the host.
//!
//! The age arithmetic is the storage's
//! ([`StorageState::collect_garbage`](wz_storage::storage_state::StorageState::collect_garbage):
//! every registered wildcard Put and Delete older than `now - lifespan` goes); this is the timer
//! around it, upstream's `GarbageCollectionEvent`
//! (`plugins/zenoh-plugin-storage-manager/src/storages_mgt/service.rs`
//! @ `struct GarbageCollectionEvent {`), a periodic event that removes the entries whose
//! timestamp is older than the system time less the lifespan.
//!
//! The period is kept on the monotonic clock, so a step of the wall clock does not stretch or
//! shorten it; the cutoff is read from the wall clock, the time the entries are stamped with.

use std::io;
use std::sync::Arc;

use wz_host_sync::ThreadRole;
use wz_node_time::timestamp_source::wall_clock_ntp64;
use wz_storage::storage_backend::StorageBackend;
use wz_storage::storage_config::GarbageCollectionConfig;
use wz_storage::storage_service::SharedState;

use crate::periodic::Periodic;

/// The sweep of one storage's wildcard updates, every `period` of its
/// [`GarbageCollectionConfig`]. Dropping it ends the sweeps.
pub struct GarbageCollector {
    _sweeps: Periodic,
}

impl GarbageCollector {
    /// Sweep the storage whose data is `state` (its
    /// [`shared_state`](wz_storage::storage_service::StorageService::shared_state)) every
    /// `gc.period` of the entries older than `gc.lifespan`. `storage_name` names the storage in
    /// the line a sweep that removed something logs, the one sign outside the process that the
    /// sweep runs: a swept registry looks like one that never held anything.
    ///
    /// The storage is held weakly: a sweep borrows it for its own length, and the first tick that
    /// finds it dropped ends the thread.
    pub fn spawn<B>(
        state: SharedState<B>,
        gc: GarbageCollectionConfig,
        storage_name: &str,
    ) -> io::Result<Self>
    where
        B: StorageBackend + Send + 'static,
    {
        // A period under a millisecond would never sleep and the thread would hold the storage's
        // lock in a loop.
        let period_ms = u64::try_from(gc.period.as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        let lifespan = gc.lifespan;
        let label = storage_name.to_string();
        let storage = Arc::downgrade(&state);
        drop(state);
        static SWEEPS: ThreadRole = ThreadRole::new("zext-sweep");
        let sweeps = Periodic::spawn(&SWEEPS, move |sleeper| {
            while sleeper.sleep(period_ms) {
                let Some(state) = storage.upgrade() else {
                    return;
                };
                let ((puts_before, dels_before), (puts_after, dels_after)) = state.with(|st| {
                    let before = st.wildcard_registry_lens();
                    st.collect_garbage(wall_clock_ntp64(), lifespan);
                    (before, st.wildcard_registry_lens())
                });
                drop(state);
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
        })?;
        Ok(Self { _sweeps: sweeps })
    }
}

/// The sweeps beside the storage's owner, under every schedule of the two.
#[cfg(all(test, feature = "model"))]
mod searches {
    use std::time::Duration;

    use wz_host_sync::{model, sleep_ms};
    use wz_session_core::sample::{Sample, TimestampHint};
    use wz_storage::storage_backend::MemoryStorage;
    use wz_storage::storage_service::Lock;
    use wz_storage::storage_state::StorageState;

    use super::*;

    fn storage() -> SharedState<MemoryStorage> {
        Arc::new(Lock::new(
            StorageState::new(MemoryStorage::new()).expect("an empty memory backend lists"),
        ))
    }

    /// The wildcard Puts and Deletes `state` keeps.
    fn kept(state: &SharedState<MemoryStorage>) -> (usize, usize) {
        state.with(|st| st.wildcard_registry_lens())
    }

    /// A wildcard Delete of `demo/**` stamped at the NTP64 `time`.
    fn register_wildcard_delete(state: &SharedState<MemoryStorage>, time: u64) {
        state.with(|st| {
            st.apply_sample(
                &Sample::new_del("demo/**")
                    .with_timestamp(TimestampHint::new(time, &[0x01]).expect("a one-byte id"))
                    .record(),
                || unreachable!("the sample is stamped"),
            );
        });
        assert_eq!(kept(state), (0, 1));
    }

    fn gc(period_ms: u64, lifespan: Duration) -> GarbageCollectionConfig {
        GarbageCollectionConfig {
            period: Duration::from_millis(period_ms),
            lifespan,
        }
    }

    /// Turned red by a sweep that never runs or runs before its period has passed, or reads its
    /// cutoff from anything but the wall clock (an entry ten seconds after the epoch is decades
    /// stale against it).
    #[test]
    fn a_stale_wildcard_update_is_swept_at_the_period() {
        model::check(|| {
            let state = storage();
            register_wildcard_delete(&state, 10u64 << 32);
            let _collector =
                GarbageCollector::spawn(Arc::clone(&state), gc(10, Duration::ZERO), "t")
                    .expect("the host starts a thread");
            sleep_ms(9);
            assert_eq!(kept(&state), (0, 1));
            sleep_ms(2);
            assert_eq!(kept(&state), (0, 0));
        });
    }

    /// Turned red by a sweep that does not pass the configured lifespan on: the sweeps of 10 and
    /// 20 ms find an entry younger than its 25 ms, and the one of 30 ms an older one.
    #[test]
    fn an_update_is_kept_within_its_lifespan_and_swept_past_it() {
        model::check(|| {
            let state = storage();
            register_wildcard_delete(&state, wall_clock_ntp64());
            let _collector =
                GarbageCollector::spawn(Arc::clone(&state), gc(10, Duration::from_millis(25)), "t")
                    .expect("the host starts a thread");
            sleep_ms(29);
            assert_eq!(kept(&state), (0, 1));
            sleep_ms(2);
            assert_eq!(kept(&state), (0, 0));
        });
    }

    /// Turned red by a collector whose drop leaves its sweeps running.
    #[test]
    fn a_dropped_collector_sweeps_no_more() {
        model::check(|| {
            let state = storage();
            drop(
                GarbageCollector::spawn(Arc::clone(&state), gc(10, Duration::ZERO), "t")
                    .expect("the host starts a thread"),
            );
            register_wildcard_delete(&state, 10u64 << 32);
            sleep_ms(31);
            assert_eq!(kept(&state), (0, 1));
        });
    }

    /// Turned red by a collector that holds its storage strongly: the storage would outlive its
    /// owner, and the thread would sweep on over it.
    #[test]
    fn a_live_collector_does_not_keep_its_storage() {
        model::check(|| {
            let state = storage();
            let observed = Arc::downgrade(&state);
            let collector = GarbageCollector::spawn(state, gc(20, Duration::ZERO), "t")
                .expect("the host starts a thread");
            assert!(
                observed.upgrade().is_none(),
                "the collector holds the storage"
            );
            sleep_ms(21);
            assert!(
                collector._sweeps.is_finished(),
                "the collector outlived its storage"
            );
        });
    }
}
