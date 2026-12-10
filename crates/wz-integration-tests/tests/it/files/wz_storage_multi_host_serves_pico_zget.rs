// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y362 (pico cross-impl leg) §5.24 storage — the `storage-mgr-multi-storage-host`
//! serve witness: a `HostedStorageManager` hosts TWO named storages on ONE
//! session, and a real zenoh-pico `z_get` gets a value back from BOTH.
//!
//! ## What binds the claim, and why it is SEPARABLE
//!
//! `storage-mgr-multi-storage-host` (active) is the StorageManager hosting N
//! named storages over a volume registry (`HostedStorageManager::add_storage`
//! resolves `volume_id` -> `Volume::create_storage` -> declares a live
//! `StorageService` -> holds it by name). This test registers a `mem` volume,
//! `add_storage`s TWO configs (`sa` on `a/**`, `sb` on `b/**`) onto one session,
//! seeds one key in each, and a foreign pico `z_get -k **` (matching both) gets
//! BOTH `a/k1` and `b/k1` back. SEPARABLE from a single storage: one host serves
//! one key; only the MANAGER hosting two makes both replies appear. Binds to the
//! manager's add_storage/hold-by-name (the atom), not a bare StorageService.
//!
//! ## The observable (a reply from EACH hosted storage)
//!
//! pico `z_get`'s reply handler prints `>> Received PUT ('<key>': '<value>')`
//! per reply. `a/k1` and `b/k1` are DISTINCT keys, so query consolidation does
//! not collapse them; the test asserts BOTH values arrive. A host serving only
//! one storage yields one, and the wait for both names the leg stalled — no
//! vacuous pass. `partial`: the two-host serve
//! happy path is foreign-observed; add/remove lifecycle + errors are not here.
//!
//! ## Non-flaky by construction ([[feedback-no-flaky-ever]])
//!
//! Both storages are hosted and seeded on the wz peer before pico is started, so
//! pico's one-shot `z_get` query finds both queryables. Polling the captured stdout for BOTH values is race-free (both
//! replies precede the query-final); the stall bound is a backstop.
//!
//! Requires the zenoh-pico CLI; the manager is the storage host's own, in every
//! build of it. `#[ignore]` binary-dep e2e; run-ci Layer E runs it via the `--ignored` sweep
//! (no --skip match, no zenohd — a wz+pico in-process leg).

use std::time::Duration;

use wz_session_core::sample::TimestampHint;
use wz_storage::storage_config::StorageConfig;
use wz_storage::storage_volume::MemoryVolume;
use wz_storage_host::manager::HostedStorageManager;

use super::coop_peer_to_pico::{listening_peer, pico_client, QUERYING};

/// pico queries this wildcard, which matches BOTH hosted storages' keyexprs.
const QUERY_KEY: &str = "**";
/// Storage A: name `sa`, mount `a/**`, holds `a/k1`.
const KEY_A: &str = "a/k1";
const VALUE_A: &str = "value-from-storage-a";
/// Storage B: name `sb`, mount `b/**`, holds `b/k1`.
const KEY_B: &str = "b/k1";
const VALUE_B: &str = "value-from-storage-b";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

/// A `HostedStorageManager` hosting TWO named storages on one session serves a
/// value from EACH to a real zenoh-pico `z_get -k **` — the §5.24 wz->pico serve
/// cross-impl witness of `storage-mgr-multi-storage-host`, separable from a
/// single-storage host by the presence of both keys' values in the replies.
// The manager here is the cooperative host's, which compiles without
// `storage-mgr-multi-storage-host` (that atom gates the tokio engine's kernel manager), so the
// serving it shows is credited to no atom.
// wz-proves: none -- the coop host's manager is not the code the multi-storage atom gates
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_get); Layer E runs via --ignored"]
fn wz_multi_storage_host_serves_both_storages_to_a_pico_zget() {
    let (peer, endpoint) = listening_peer();
    // Host TWO storages on one session via the manager and seed one key in each,
    // before pico asks.
    let mut mgr = HostedStorageManager::new();
    mgr.register_volume("mem", Box::new(MemoryVolume));
    mgr.add_storage(&peer, &StorageConfig::new("sa", "a/**", "mem"))
        .expect("host storage sa on a/**");
    mgr.add_storage(&peer, &StorageConfig::new("sb", "b/**", "mem"))
        .expect("host storage sb on b/**");
    for (name, key, value) in [("sa", KEY_A, VALUE_A), ("sb", KEY_B, VALUE_B)] {
        let hosted = mgr.storage(name).expect("storage hosted");
        let _ = hosted.shared_state().with(|st| {
            st.process_put(
                Some(key),
                value.as_bytes().to_vec(),
                None,
                TimestampHint::new(1, &[0x03]).unwrap(),
            )
        });
    }

    let mut z_get = pico_client("z_get", QUERY_KEY, &endpoint, QUERYING);
    let received_witness = ">> Received";
    // BOTH hosted storages must reply (distinct keys -> no consolidation collapse). A
    // single-storage host would deliver only one.
    if let Err(msg) = z_get.printed(
        STALL,
        "to receive a value from BOTH hosted storages (a single-storage host serves only one)",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(VALUE_A)
                && captured.contains(VALUE_B)
        },
    ) {
        panic!("wz->pico multi-storage-host serve interop FAILED.\n{msg}");
    }
}
