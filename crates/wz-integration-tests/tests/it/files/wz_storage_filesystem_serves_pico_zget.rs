// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y361 (pico cross-impl leg) §5.24 storage — the `storage-backend-filesystem`
//! serve witness: a value written through to a durable FilesystemStorage (rooted
//! at a tempdir) in an in-process wz `StorageService` is served to a real
//! zenoh-pico `z_get`, and the on-disk file proves it is the FILESYSTEM backend,
//! not memory.
//!
//! ## What binds the claim, and why it is SEPARABLE from memory-volume
//!
//! `storage-backend-filesystem` (active, PARTIAL) is the durable
//! Volume/StorageBackend: `FilesystemVolume` opens a `FilesystemStorage` rooted
//! at `root/<dir>` (R2802: the storage's `dir` property, which this test sets to
//! the storage's name), whose directory tree mirrors the key space (R2801: each
//! value a raw file at its key's path, written durably, read from disk on every
//! get). This test declares a storage over a `FilesystemVolume` at a tempdir
//! (volume_id `fs`, via `HostedStorage::declare_with_backend`), seeds a value,
//! and asserts BOTH:
//!  1. the seed's bytes are the file at the key's path, `tempdir/demo/demo/k1`
//!     — what a MemoryStorage would NOT produce (the fs discriminator; separable
//!     from `storage-backend-memory-volume`, which y359 serves with no file), and
//!  2. a foreign pico `z_get demo/k1` gets the value back (`>> Received PUT
//!     ('demo/k1': '<value>')`) — the SERVE from the fs-backed storage.
//!
//! Together: a foreign querier retrieves a value that is durably persisted on
//! disk by wz's filesystem backend.
//!
//! ## The observable
//!
//! pico `z_get`'s reply handler prints `>> Received PUT ('<key>': '<value>')`
//! (`vendor/zenoh-pico/examples/unix/c11/z_get.c`). A storage that did not serve
//! yields no `>> Received` line and the wait for it names the leg stalled —
//! no vacuous pass. The `partial`
//! qualifier: the SERVE is fully foreign-observed; the fs-vs-memory
//! discrimination (the on-disk file) is asserted in-process.
//!
//! ## Non-flaky by construction ([[feedback-no-flaky-ever]])
//!
//! The write-through is synchronous (fsync before return), so the on-disk file
//! is present the instant the seed returns; the storage is declared and seeded
//! on the wz peer before pico is started, so pico's one-shot `z_get` query finds
//! both. The `TempDir` is held for the whole test
//! (dropped at the end, cleaning the dir). Polling the captured stdout is
//! race-free; the stall bound is a backstop.
//!
//! Requires the zenoh-pico CLI + the `storage-backend-filesystem` feature
//! (opt-in, pinned on this crate's wz-storage-volumes dev-dep).
//! `#[ignore]` binary-dep e2e; run-ci Layer E runs it via the `--ignored` sweep
//! (no --skip match, no zenohd — a wz+pico in-process leg).

use std::time::Duration;

use wz_session_core::json5::Json5Value;
use wz_session_core::sample::TimestampHint;
use wz_storage::storage_config::StorageConfig;
use wz_storage_host::{session_zid, HostedStorage, SessionHost};
use wz_storage_volumes::volume_build::build_volume;

use super::coop_peer_to_pico::{listening_peer, pico_client, QUERYING};

/// The storage keyexpr the wz storage captures + answers on.
const STORAGE_KEYEXPR: &str = "demo/**";
/// The storage NAME, and also its `dir` — FilesystemVolume roots this storage at
/// `<tempdir>/<dir>` (R2802), so the key's file sits at `<tempdir>/demo/<key>`.
const STORAGE_NAME: &str = "demo";
/// The concrete key pico `z_get`s (matched by `demo/**`).
const QUERY_KEY: &str = "demo/k1";
/// The value written through to disk and served back on the query.
const STORED_VALUE: &str = "durable-on-disk-served-to-pico";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

/// A value durably persisted by a wz storage over a `FilesystemVolume`
/// (rooted at a tempdir) is served to a real zenoh-pico `z_get`, with an on-disk
/// file proving the filesystem backend — the §5.24 wz->pico serve cross-impl
/// witness of `storage-backend-filesystem`, separable from memory-volume.
// wz-proves: storage-backend-filesystem wz->pico partial
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_get); Layer E runs via --ignored"]
fn wz_filesystem_storage_serves_a_durable_value_to_a_pico_zget() {
    let tmp = tempfile::tempdir().expect("tempdir for the fs volume root");
    let (peer, endpoint) = listening_peer();

    // Declare a storage over a FilesystemVolume rooted at the tempdir (volume_id
    // `fs`) and seed a value BEFORE pico asks. The write-through is fsync'd
    // before process_put returns, so the on-disk file is present immediately.
    // R2802 — the storage names its directory (`dir`), as upstream's fs volume
    // requires; it is the storage name, so the key's file stays where the
    // assertion below reads it.
    let mut config = StorageConfig::new(STORAGE_NAME, STORAGE_KEYEXPR, "fs");
    config.volume_cfg.push((
        String::from("dir"),
        Json5Value::String(String::from(STORAGE_NAME)),
    ));
    let root = tmp
        .path()
        .to_str()
        .expect("the temporary root is UTF-8")
        .to_owned();
    let backend = build_volume("fs", &[(String::from("root"), root)])
        .expect("the fs backend builds its volume")
        .create_storage(&mut config)
        .expect("filesystem volume creates the backend at the tempdir");
    let storage = HostedStorage::<_>::declare_with_backend(
        &SessionHost::new(&peer),
        &config,
        session_zid(&peer),
        backend,
    )
    .expect("declare the wz filesystem storage on demo/**");
    let _ = storage.shared_state().with(|st| {
        st.process_put(
            Some(QUERY_KEY),
            STORED_VALUE.as_bytes().to_vec(),
            None,
            TimestampHint::new(1, &[0x02]).unwrap(),
        )
    });

    // Assert #1 (the fs discriminator, in-process): the seed's bytes ARE the file
    // at the key's path. A MemoryStorage backend produces no file, so this
    // separates the claim from storage-backend-memory-volume (y359).
    //
    // R2801 — this used to count the storage directory's entries and require one.
    // Since the store keeps its `.zenoh_datainfo` sidecar in that directory from
    // the moment it OPENS, the count is non-zero before any put, so the old
    // assertion would have passed with the seed never written. It reads the
    // key's own file instead.
    let value_file = tmp.path().join(STORAGE_NAME).join(QUERY_KEY);
    assert_eq!(
        std::fs::read(&value_file).ok().as_deref(),
        Some(STORED_VALUE.as_bytes()),
        "the seed is not the file at {value_file:?} — the filesystem backend did \
         not persist it (a memory backend would leave no file)"
    );

    let mut z_get = pico_client("z_get", QUERY_KEY, &endpoint, QUERYING);
    let received_witness = ">> Received";
    if let Err(msg) = z_get.printed(
        STALL,
        "to receive the fs-backed value (a storage that did not serve prints only the \
         query-final line)",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(QUERY_KEY)
                && captured.contains(STORED_VALUE)
        },
    ) {
        panic!("wz->pico filesystem storage serve interop FAILED.\n{msg}");
    }
    // `tmp` is held to here so the fs volume root outlives the test.
    drop(tmp);
}
