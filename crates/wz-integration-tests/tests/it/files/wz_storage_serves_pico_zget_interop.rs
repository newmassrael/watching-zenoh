// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y359 (pico cross-impl leg) §5.24 storage — the storage QUERY-SERVE
//! witness: a real zenoh-pico `z_get` queries an in-process wz `StorageService`
//! and gets back a value held in the MemoryStorage backend. This is the
//! wz->pico SERVE direction (the storage answers a foreign querier), the
//! complement of the capture legs (`wz_storage_wildcard_update_pico_interop.rs`
//! / `wz_storage_strip_prefix_pico_interop.rs`, both pico->wz), and it closes
//! the foreign-`z_get`-against-a-wz-storage e2e that `storage_service.rs` named
//! as a NON-goal follow-up ("the wz-e2e-queryable pattern").
//!
//! ## What binds the claim (`storage-backend-memory-volume`)
//!
//! `StorageService::declare` builds a `MemoryStorage` (the FOUNDATIONAL
//! `storage-backend-memory-volume`: `MemoryVolume` creates a fresh
//! `MemoryStorage`, capability {Volatile, Latest}) and a COMPLETE `Queryable`
//! whose handler is `StorageState::answer_into`. A pre-seeded value lives ONLY
//! in that MemoryStorage; a foreign `z_get` that gets it back therefore
//! exercises the memory backend's READ/serve path — the half no capture test
//! reaches (they read the stored state in-process; this drives the query-answer
//! over the wire to a foreign impl). Separable from the capture legs: the
//! capture proof reads state in-process and would still pass if the
//! query-answer path were broken; this fails then.
//!
//! ## The observable (a foreign reply carrying the stored value)
//!
//! pico `z_get`'s reply handler prints `>> Received PUT ('<key>': '<value>')`
//! for each ok reply (`vendor/zenoh-pico/examples/unix/c11/z_get.c`
//! `reply_handler`). The storage answers the query for `demo/k1` with the
//! seeded value, so the test asserts pico printed the reply AND that it carries
//! the exact seeded key and value. If the storage did not serve (no queryable,
//! or an empty answer), pico prints only its terminating `Received query final
//! notification` and no `>> Received` line -> the poll times out -> panic. So a
//! silent non-serve self-detects.
//!
//! ## Non-flaky by construction ([[feedback-no-flaky-ever]])
//!
//! The storage is declared and seeded on the wz peer before pico is started, and
//! pico's `z_get` queries once its session is open, so the query finds the
//! queryable and the value already there. Polling the captured stdout (which
//! persists after z_get exits) for the reply line is race-free; the stall bound
//! is a backstop, not a race.
//!
//! Requires the zenoh-pico CLI (`scripts/build-zenoh-pico-cli.sh` ->
//! `target/zenoh-pico-cli/z_get`). `#[ignore]` binary-dep e2e; run-ci Layer E
//! runs it via the `--ignored` sweep (the file name is caught by none of the
//! lane's `--skip` substrings, and it needs no zenohd — a wz+pico in-process leg).

use std::time::Duration;

use wz_session_core::sample::TimestampHint;
use wz_storage::storage_config::StorageConfig;
use wz_storage_host::{session_zid, HostedStorage, SessionHost};

use super::coop_peer_to_pico::{listening_peer, pico_client, QUERYING};

/// The storage keyexpr the wz storage captures + answers on.
const STORAGE_KEYEXPR: &str = "demo/**";
/// The concrete key pico `z_get`s (matched by `demo/**`).
const QUERY_KEY: &str = "demo/k1";
/// The value pre-seeded into the MemoryStorage and served back on the query.
const STORED_VALUE: &str = "served-from-wz-memory-storage";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

/// A real zenoh-pico `z_get -k demo/k1 -m client` retrieves a value held in an
/// in-process wz storage's MemoryStorage backend — the §5.24 wz->pico
/// SERVE-direction cross-impl witness of `storage-backend-memory-volume` (the
/// memory backend answering a foreign querier), and the foreign-`z_get`-against-
/// a-wz-storage harness the capture legs' NON-goal follow-up named.
// wz-proves: storage-backend-memory-volume wz->pico partial
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_get); Layer E runs via --ignored"]
fn wz_storage_serves_a_stored_value_to_a_pico_zget() {
    let (peer, endpoint) = listening_peer();
    // The storage's queryable and the stored value are both on the peer before pico asks.
    let storage = HostedStorage::declare(
        &SessionHost::new(&peer),
        &StorageConfig::new("demo", STORAGE_KEYEXPR, "mem"),
        session_zid(&peer),
    )
    .expect("declare the wz storage on demo/**");
    let _ = storage.shared_state().with(|st| {
        st.process_put(
            Some(QUERY_KEY),
            STORED_VALUE.as_bytes().to_vec(),
            None,
            TimestampHint::new(1, &[0x02]).unwrap(),
        )
    });

    let mut z_get = pico_client("z_get", QUERY_KEY, &endpoint, QUERYING);
    let received_witness = ">> Received";
    if let Err(msg) = z_get.printed(
        STALL,
        "to receive the stored value (a storage that did not serve prints only the \
         query-final line)",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(QUERY_KEY)
                && captured.contains(STORED_VALUE)
        },
    ) {
        panic!("wz->pico storage query-serve interop FAILED.\n{msg}");
    }
}
