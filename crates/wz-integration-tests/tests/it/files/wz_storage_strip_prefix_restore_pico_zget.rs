// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y360 (pico cross-impl leg) §5.24 storage — the `storage-mgr-strip-prefix`
//! RESTORE-on-read witness (the wz->pico half, complementing y358's capture
//! half): a value stored under the STRIPPED key `temp` in an in-process wz
//! `StorageService` (strip_prefix = `home/kitchen`) is served to a real
//! zenoh-pico `z_get home/kitchen/temp` under its RESTORED full key.
//!
//! ## What binds the claim, and why it is SEPARABLE
//!
//! `storage-mgr-strip-prefix` is strip-on-store + restore-on-read. y358 proved
//! the strip (a pico put lands under the stripped key, read in-process). This
//! proves the restore over the wire to a foreign impl: the value is seeded ONLY
//! under `temp` (the stripped form a capture would produce), and pico queries
//! the FULL key `home/kitchen/temp`. The storage's answer path
//! (`StorageState::matching_versions` -> `full_key_for`) re-prepends the prefix,
//! so the reply carries `home/kitchen/temp` and pico prints it. This is
//! SEPARABLE from a no-strip storage: without the strip wiring the stored key is
//! `temp` and a query for `home/kitchen/temp` matches nothing -> NO reply. So
//! the reply's presence AND its full restored key are both the strip's doing.
//! Together with y358 this is a both-directions cross-impl proof of the atom.
//!
//! ## The observable (a reply carrying the RESTORED full key)
//!
//! pico `z_get`'s reply handler prints `>> Received PUT ('<key>': '<value>')`
//! (`vendor/zenoh-pico/examples/unix/c11/z_get.c`). The test asserts pico
//! printed the reply carrying the FULL key `home/kitchen/temp` (the restore) and
//! the seeded value. A no-restore / no-strip storage yields no reply, and the
//! wait for that reply names the leg stalled when it never appears — so a silent
//! non-serve self-detects (no vacuous pass).
//!
//! ## Non-flaky by construction ([[feedback-no-flaky-ever]])
//!
//! The strip/restore is pure logic; the storage is declared and seeded on the wz
//! peer before pico is started, and pico's `z_get` queries once its session is
//! open, so the query finds both. Polling the captured stdout is race-free; the
//! stall bound is a backstop.
//!
//! Requires the zenoh-pico CLI + the `storage-mgr-strip-prefix` feature (pinned
//! on this crate's wz-storage dev-dep). `#[ignore]`
//! binary-dep e2e; run-ci Layer E runs it via the `--ignored` sweep (no --skip
//! match, no zenohd — a wz+pico in-process leg).

use std::time::Duration;

use wz_session_core::sample::TimestampHint;
use wz_storage::storage_config::StorageConfig;
use wz_storage_host::{session_zid, HostedStorage, SessionHost};

use super::coop_peer_to_pico::{listening_peer, pico_client, QUERYING};

/// The mount keyexpr the wz storage captures + answers on.
const STORAGE_KEYEXPR: &str = "home/kitchen/**";
/// The configured mount prefix (stripped on store, restored on read).
const STRIP_PREFIX: &str = "home/kitchen";
/// The mount-relative key the value is stored under (the stripped form).
const STRIPPED_KEY: &str = "temp";
/// The FULL key pico queries — and the key the reply must carry (restored).
const FULL_KEY: &str = "home/kitchen/temp";
/// The value served back under the restored full key.
const STORED_VALUE: &str = "restored-from-wz-strip-mount";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

/// A value stored under the STRIPPED key `temp` in a strip_prefix=`home/kitchen`
/// wz `StorageService` is served to a real zenoh-pico `z_get home/kitchen/temp`
/// under its RESTORED full key — the §5.24 wz->pico restore-on-read cross-impl
/// witness of `storage-mgr-strip-prefix` (the complement of y358's capture half).
// wz-proves: storage-mgr-strip-prefix wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_get); Layer E runs via --ignored"]
fn wz_storage_restores_the_mount_prefix_on_a_pico_zget() {
    let (peer, endpoint) = listening_peer();
    // A strip_prefix=home/kitchen storage on home/kitchen/**, the value seeded under the
    // STRIPPED key `temp` (the form a capture would produce), before pico asks.
    let mut config = StorageConfig::new("kitchen-store", STORAGE_KEYEXPR, "mem");
    config.strip_prefix = Some(STRIP_PREFIX.to_string());
    let storage = HostedStorage::declare(&SessionHost::new(&peer), &config, session_zid(&peer))
        .expect("declare the wz strip-prefix storage on home/kitchen/**");
    let _ = storage.shared_state().with(|st| {
        st.process_put(
            Some(STRIPPED_KEY),
            STORED_VALUE.as_bytes().to_vec(),
            None,
            TimestampHint::new(1, &[0x02]).unwrap(),
        )
    });

    let mut z_get = pico_client("z_get", FULL_KEY, &endpoint, QUERYING);
    let received_witness = ">> Received";
    // The reply must carry the RESTORED full key AND the value. The full key is the
    // restore's fingerprint: the value lives under `temp`, so only a re-prepend
    // produces `home/kitchen/temp` in the reply.
    if let Err(msg) = z_get.printed(
        STALL,
        "to receive the restored full key (a no-strip storage stores under the stripped \
         key and matches nothing for the full-key query, so it serves no reply)",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(FULL_KEY)
                && captured.contains(STORED_VALUE)
        },
    ) {
        panic!("wz->pico strip-prefix restore interop FAILED.\n{msg}");
    }
}
