// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y358 (pico cross-impl leg) §5.24 storage — the `storage-mgr-strip-prefix`
//! CAPTURE-side witness: a real zenoh-pico `z_put home/kitchen/temp` crosses a
//! live unicast TCP link into an in-process wz storage configured with
//! `strip_prefix = Some("home/kitchen")`, and the sample is stored under the
//! STRIPPED key `temp` — NOT verbatim.
//!
//! ## What it proves (net-new over the in-crate unit test)
//!
//! `storage-mgr-strip-prefix` is the mount-relative key transform: strip the
//! configured prefix on store, re-prepend on read (zenoh storage-manager
//! `strip_prefix`/`prefix`). wz wires it into the LIVE capture path —
//! `declare_with_backend` -> `StorageState::with_strip_prefix`, applied in
//! `apply_sample` -> `stored_key_for` -> `storage_strip_prefix::strip_prefix`
//! (gated `storage-mgr-strip-prefix`). The existing coverage is an IN-CRATE unit
//! test that hand-builds the config and drives `apply_sample` on a synthesized
//! `SampleRef` (`storage_service.rs` tests). This leg closes the wire-to-strip
//! gap: a FOREIGN pico's DeclareKeyExpr + concrete Push crosses a real socket,
//! wz's keyexpr resolver reconstructs `home/kitchen/temp`, and the capture strip
//! maps it to the stored key `temp`.
//!
//! ## The observable (stripped key present AND verbatim key absent)
//!
//! Two assertions, together anti-vacuous:
//!  1. `st.get(Some("temp"))` is `Some` carrying the pico payload — the sample
//!     was captured AND its key was stripped to the mount-relative form.
//!  2. `st.get(Some("home/kitchen/temp"))` is `None` — the full published key
//!     was NOT stored verbatim. This is what separates strip from the plain
//!     storage-backend capture (which stores verbatim): a build WITHOUT the
//!     strip wiring stores under `home/kitchen/temp`, failing assertion #1.
//!
//! ## Why the witness is IN-PROCESS
//!
//! `storage-mgr-strip-prefix` has TWO halves: strip-on-store (capture) and
//! restore-on-read (the query answer re-prepends the prefix). This leg proves
//! the CAPTURE half by reading the stored key in-process (the same shape
//! `wz_storage_wildcard_update_pico_interop.rs` uses — foreign pico DRIVE,
//! in-process state READ). The restore-on-read half — a foreign `z_get` seeing
//! the full `home/kitchen/temp` re-prepended in the reply — is a NAMED
//! follow-up: it needs the storage query-answer path exercised against a foreign
//! getter, which the in-process harness does not drive here. Hence `partial`.
//!
//! ## Non-flaky by construction ([[feedback-no-flaky-ever]])
//!
//! The strip is pure logic applied synchronously on capture — no timing.
//! The test waits on the storage's own state until the pico Put has landed, and
//! reads the verdict after that wait; the Put lands once, so nothing changes
//! after it. The stall bound is a backstop, not a race.
//!
//! Requires the zenoh-pico CLI (`scripts/build-zenoh-pico-cli.sh` ->
//! `target/zenoh-pico-cli/z_put`). `#[ignore]` binary-dep e2e; run-ci Layer E
//! runs it via the `--ignored` sweep (the file name is caught by none of the
//! lane's `--skip` substrings, and it needs no zenohd — a wz+pico in-process leg).

use std::thread::sleep;
use std::time::{Duration, Instant};

use wz_storage::storage_config::StorageConfig;
use wz_storage_host::{session_zid, HostedStorage, SessionHost};

use super::coop_peer_to_pico::{listening_peer, pico_client_with};

/// The mount keyexpr the wz storage captures on. The pico put's
/// `home/kitchen/temp` intersects it, so the capture subscriber delivers it.
const STORAGE_KEYEXPR: &str = "home/kitchen/**";
/// The configured mount prefix stripped on store.
const STRIP_PREFIX: &str = "home/kitchen";
/// The concrete keyexpr the pico publishes on (`<prefix>/<rest>`).
const PUT_KEY: &str = "home/kitchen/temp";
/// The mount-relative key the sample MUST be stored under after the strip.
const STRIPPED_KEY: &str = "temp";
/// The pico PUT payload (`z_put -v` sends it verbatim).
const PUT_VALUE: &str = "strip-me-from-pico";
/// The line `z_put.c` prints once its session opened and it puts.
const PUTTING: &str = "Putting Data";
/// How long a wait for the pico put may run before the test names it stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

/// A real zenoh-pico `z_put -k home/kitchen/temp -v <V> -m client` PUT is
/// captured by an in-process wz `StorageService` whose `strip_prefix` is
/// `home/kitchen`, and stored under the STRIPPED key `temp` (not verbatim) — the
/// §5.24 capture-side cross-impl witness of `storage-mgr-strip-prefix`.
// wz-proves: storage-mgr-strip-prefix pico->wz partial
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_put); Layer E runs via --ignored"]
fn wz_storage_strips_the_mount_prefix_from_a_pico_put() {
    let (peer, endpoint) = listening_peer();
    // A storage on home/kitchen/** whose strip_prefix is home/kitchen, declared before pico puts.
    let mut config = StorageConfig::new("kitchen-store", STORAGE_KEYEXPR, "mem");
    config.strip_prefix = Some(STRIP_PREFIX.to_string());
    let storage = HostedStorage::declare(&SessionHost::new(&peer), &config, session_zid(&peer))
        .expect("declare the wz strip-prefix storage on home/kitchen/**");

    // Foreign initiator: zenoh-pico z_put in client mode on the FULL mount key.
    let _z_put = pico_client_with("z_put", PUT_KEY, &endpoint, &["-v", PUT_VALUE], PUTTING);

    // Either key is where a captured sample lands, stripped or not; the verdict below reads which.
    let until = Instant::now() + STALL;
    while storage.with_state(|st| {
        st.get_newest(Some(STRIPPED_KEY)).unwrap().is_none()
            && st.get_newest(Some(PUT_KEY)).unwrap().is_none()
    }) {
        assert!(
            Instant::now() < until,
            "the pico put `{PUT_KEY}` never reached the storage within {STALL:?} (the Push \
             did not cross the wire to the storage subscriber)"
        );
        sleep(Duration::from_millis(10));
    }

    storage.with_state(|st| {
        // Assert #1: the sample was captured AND stored under the STRIPPED key.
        assert_eq!(
            st.get_newest(Some(STRIPPED_KEY))
                .unwrap()
                .map(|d| d.payload),
            Some(PUT_VALUE.as_bytes().to_vec()),
            "the pico put `{PUT_KEY}` was not stored under the stripped key \
             `{STRIPPED_KEY}` — the capture strip did not map the mount prefix \
             (or the Push did not cross the wire to the storage subscriber)"
        );
        // Assert #2 (anti-vacuity): the verbatim full key was NOT used, proving
        // the strip actually stripped — a plain storage-backend capture (no
        // strip) would store here and fail assert #1.
        assert!(
            st.get_newest(Some(PUT_KEY)).unwrap().is_none(),
            "the full published key `{PUT_KEY}` must NOT be stored verbatim under \
             a strip_prefix mount — the strip did not apply on the capture path"
        );
    });
}
