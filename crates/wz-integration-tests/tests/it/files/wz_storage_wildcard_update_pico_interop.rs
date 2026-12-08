// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311wt (pico cross-impl leg) §5.24 storage — the storage WILDCARD-UPDATE
//! LIVE-path cross-impl e2e: a real zenoh-pico `z_put` on a WILDCARD keyexpr
//! (`demo/**`) drives a wildcard-update INTO an in-process wz `StorageService`
//! over a live unicast TCP link, and the wz storage detects the wildcard
//! (`StorageState::apply_sample` -> `is_wild` -> `materialize_wildcard`),
//! registers it, and materializes the override onto a pre-existing concrete key.
//!
//! ## What it proves (net-new over the unit + loopback coverage)
//!
//! A pico wildcard `z_put` is, on the wire, an ORDINARY Push of kind Put with a
//! wildcard keyexpr — NOT a special message (zenoh-pico `_z_write` ->
//! `_z_n_msg_make_push_put`, `vendor/zenoh-pico/src/net/primitives.c:176-186`;
//! the keyexpr is `z_declare_keyexpr`'d full-length,
//! `examples/unix/c11/z_put.c:52,57`). The slice-2 write-path override engine's
//! LIVE capture path (`apply_sample_wildcard_aware`) was previously exercised
//! ONLY by unit tests that call `apply_sample` on a HAND-BUILT `SampleRef`. This
//! leg closes the wire-to-`apply_sample` gap: a FOREIGN pico's DeclareKeyExpr +
//! wildcard Push crosses a real socket, wz's keyexpr resolver reconstructs
//! `demo/**`, the storage's capture subscriber fires on the wildcard-vs-wildcard
//! intersect, `is_wild` detects it, and the override MATERIALIZES over the
//! pre-seeded concrete key. No existing test covers this (the loopback unit test
//! `storage_service::tests::declared_storage_captures_a_loopback_publish_...` is
//! SessionLocal + concrete-key; `wz_reassembles_pico_fragment_tx.rs` is a real
//! pico Push but concrete + a plain observer, no storage/wildcard).
//!
//! ## The observable (registry AND materialized override, not registration alone)
//!
//! `wildcard_registry_lens() == (1, 0)` alone would pass on an EMPTY backend
//! WITHOUT exercising the override loop (`materialize_wildcard` registers, then
//! its scan of an empty store is a no-op — `apply_one_with_override` never runs).
//! To witness the "-update" semantics the feature exists for, the test pre-seeds
//! a concrete `demo/k1` (via the storage's `shared_state` + `process_put`, at a
//! deliberately-past NTP64 so newer-wins is unambiguous) BEFORE the pico wildcard
//! arrives, then asserts BOTH: (1) the wildcard PUT is registered
//! (`wildcard_registry_lens() == (1, 0)`), AND (2) `demo/k1`'s stored value is
//! the pico's wildcard payload (the override materialized through
//! `apply_one_with_override`). pico's `z_put` attaches no timestamp, so wz stamps
//! the inbound wildcard at receive (the session's clock, the storage host's stamper) —
//! strictly newer than the past-stamped seed, so the override wins deterministically.
//!
//! ## HONESTY — this is the LIVE-path leg; the ALIGN-path leg stays open
//!
//! zenoh runs wildcard-updates on TWO paths: the LIVE capture path (this test)
//! and the replication ALIGN path (`process_alignment_reply`). The
//! `storage_state.rs` module doc names a wz<->zenohd ALIGN-path wildcard e2e as a
//! separate cross-impl follow-up (a wz replica pulling + applying a wildcard
//! EVENT off a real zenohd's aligner) — that leg is NOT closed by this LIVE-path
//! proof and remains open. The two `storage-mgr-wildcard-updates` /
//! `storage-mgr-garbage-collection` inventory atoms are already `active` (they
//! flipped on the R311wt BUILD slices, not on this leg); this cross-impl e2e is a
//! confidence/parity proof of the LIVE path, not a state change for the track.
//!
//! ## Non-flaky by construction ([[feedback-no-flaky-ever]])
//!
//! The concrete seed is synchronous and lands before pico is started, so it is
//! always present when the wildcard materializes.
//! The test waits on the storage's own state until the pico Put has landed, and
//! reads the verdict after that wait; the Put lands once, so nothing changes
//! after it. The stall bound is a backstop, not a race.
//!
//! Requires the zenoh-pico CLI (`scripts/build-zenoh-pico-cli.sh` ->
//! `target/zenoh-pico-cli/z_put`). `#[ignore]` binary-dep e2e; run-ci Layer E
//! runs it via the `--ignored` sweep (the file name is not caught by any of the
//! lane's `--skip` substrings).

use std::thread::sleep;
use std::time::{Duration, Instant};

use wz_session_core::sample::TimestampHint;
use wz_storage::storage_config::StorageConfig;
use wz_storage_host::{session_zid, HostedStorage, SessionHost};

use super::coop_peer_to_pico::{listening_peer, pico_client_with};

/// The storage keyexpr the wz storage captures + answers on. A
/// multi-chunk `**` so the pico wildcard `demo/**` intersects it wildcard-to-wildcard.
const STORAGE_KEYEXPR: &str = "demo/**";
/// The pico publishes on this WILDCARD keyexpr — the wildcard-update under test.
const WILDCARD_KEYEXPR: &str = "demo/**";
/// The pre-seeded concrete key the pico wildcard must override. It is matched by
/// `demo/**`, so `materialize_wildcard` writes the wildcard value onto it.
const SEED_KEY: &str = "demo/k1";
/// The concrete value seeded BEFORE the pico wildcard (distinct from the wildcard
/// value so the override is unambiguous). Stamped at a past NTP64 so newer-wins
/// unambiguously prefers the pico wildcard.
const SEED_VALUE: &[u8] = b"seed-concrete-v1";
/// The pico wildcard PUT payload. pico `z_put -v` sends it VERBATIM (no counter
/// prefix), so the override read-back is byte-exact.
const WILDCARD_VALUE: &str = "wildcard-put-from-pico-over-the-wire";
/// The line `z_put.c` prints once its session opened and it puts.
const PUTTING: &str = "Putting Data";
/// How long a wait for the pico put may run before the test names it stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

/// A real zenoh-pico `z_put -k demo/** -v <V> -m client` wildcard PUT is received
/// by an in-process wz `StorageService`, registered in its wildcard-PUT registry,
/// and materialized over a pre-existing concrete key — the §5.24 LIVE-path
/// cross-impl proof of the R311wt write-path override engine (slice 2).
// wz-proves: storage-mgr-wildcard-updates pico->wz partial
// wz-proves: storage-backend pico->wz partial
// wz-proves: declare-keyexpr pico->wz partial
// wz-proves: keyexpr-wildcard-double pico->wz partial
// wz-proves: pubsub-put pico->wz
// wz-proves: codec-push pico->wz
// wz-proves: codec-declare pico->wz partial
// wz-proves: session-unicast-accept wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_put); Layer E runs via --ignored"]
fn wz_storage_applies_a_pico_wildcard_update_over_the_wire() {
    let (peer, endpoint) = listening_peer();
    let storage = HostedStorage::declare(
        &SessionHost::new(&peer),
        &StorageConfig::new("demo", STORAGE_KEYEXPR, "mem"),
        session_zid(&peer),
    )
    .expect("declare the wz storage on demo/**");

    // Pre-seed a concrete key at a deliberately-past NTP64 (time = 1) so the pico
    // wildcard (stamped at receive with the session's clock, >= 2^32) is strictly
    // newer and its override wins. `time = 1` is load-bearing: a wall-clock-magnitude
    // seed could TIE the wildcard's `time` word, and the newer-wins tiebreak then
    // compares zid, which would make the outcome a property of two ids rather than of
    // the override. `time = 1` never ties. The seed lands before pico is started.
    let _ = storage.shared_state().with(|st| {
        st.process_put(
            Some(SEED_KEY),
            SEED_VALUE.to_vec(),
            None,
            TimestampHint::new(1, &[0x02]).unwrap(),
        )
    });

    // Foreign initiator: zenoh-pico z_put in client mode on a WILDCARD keyexpr.
    // It declares `demo/**`, then Puts the payload as an ordinary wildcard Push.
    let _z_put = pico_client_with(
        "z_put",
        WILDCARD_KEYEXPR,
        &endpoint,
        &["-v", WILDCARD_VALUE],
        PUTTING,
    );

    // The registry gains the wildcard only when the Push reaches the storage.
    let until = Instant::now() + STALL;
    while storage.with_state(|st| st.wildcard_registry_lens()) == (0, 0) {
        assert!(
            Instant::now() < until,
            "the pico wildcard `{WILDCARD_KEYEXPR}` PUT never reached the storage within \
             {STALL:?}"
        );
        sleep(Duration::from_millis(10));
    }

    storage.with_state(|st| {
        // Assert #1 (registration): the foreign pico wildcard PUT crossed the wire,
        // fired the capture subscriber, was `is_wild`-detected, and registered as a
        // WildcardPut (one PUT, zero DELETEs). A fresh state is (0,0); the only path
        // to (1,0) is `apply_sample` firing on a delivered wildcard Push.
        assert_eq!(
            st.wildcard_registry_lens(),
            (1, 0),
            "the pico wildcard `demo/**` PUT was not registered on the LIVE capture \
             path — the wildcard Push either did not cross the wire to the storage \
             subscriber, or `is_wild` did not fire on the resolved keyexpr"
        );
        // Assert #2 (materialized override): the wildcard-update materialized over
        // the pre-seeded concrete key — `demo/k1` now holds the pico's wildcard
        // value, exercising `apply_one_with_override` (the "-update" semantics, not
        // just registration).
        assert_eq!(
            st.get_newest(Some(SEED_KEY)).unwrap().map(|d| d.payload),
            Some(WILDCARD_VALUE.as_bytes().to_vec()),
            "the pico wildcard PUT did not override the pre-seeded concrete key — \
             `demo/k1` should hold the wildcard value after materialization"
        );
    });
}
