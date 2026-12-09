// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y357 (pico cross-impl leg) §5.18 time — the `time-system-clock` witness:
//! a real zenoh-pico `z_put` sends an UN-TIMESTAMPED sample over a live unicast
//! TCP link; the in-process wz storage captures it and stamps it with the clock
//! of the session it is hosted on (`session.new_timestamp()`, whose time is the
//! wall-clock NTP64), and the
//! test asserts the stored stamp's wall-clock VALUE is the current unix time.
//!
//! ## What it proves, and why it is SEPARABLE from `time-hlc`
//!
//! `time-system-clock` (FOUNDATIONAL) is the wall-clock NTP64 source
//! (`wz_node_time::timestamp_source::wall_clock_ntp64`,
//! `(unix_seconds << 32) | fraction`). It is the PHYSICAL layer the `time-hlc`
//! HLC wraps, not an alternative to it. `time-hlc`'s foreign observable is
//! "successive stamps strictly INCREASE" (monotonicity, the logical layer) —
//! which a FAKE monotonic counter would satisfy WITHOUT reading the wall clock.
//! So monotonicity does not witness the wall-clock VALUE. This test names the
//! separable observable `time-system-clock` owns: the stamp's high 32 bits (the
//! NTP64 seconds field, produced only by `wall_clock_ntp64`'s
//! `SystemTime::now()` read) equal the current unix time. A fake counter — of
//! any magnitude — fails this while still passing `time-hlc`'s monotonicity
//! proof, so the witness is the atom's own (the y349 separability discriminator).
//!
//! ## Why the witness is IN-PROCESS (the foreign-readback route is dead)
//!
//! The fallback wall-clock stamp is applied at exactly ONE site — the storage
//! CAPTURE leg (`timestamp_source.rs`: "the only auto-stamp site in wz today").
//! It is NOT re-emitted to any foreign reader:
//!  - A foreign SUBSCRIBER sees the sample wz FORWARDS, which carries the
//!    publisher's original timestamp (here: none — pico `z_put` is
//!    un-timestamped); wz does not stamp on the forward path, only on capture.
//!    (`wz_timestamp_to_pico_zsub.rs` shows a pico subscriber reading a
//!    timestamp only because THAT wz publisher SET one explicitly.)
//!  - A foreign `z_get` reply carries the payload but NOT the stored version's
//!    timestamp — a documented NON-goal of `StorageState` ("the querier does
//!    not yet read a per-reply timestamp", `storage_service.rs`).
//!
//! So the applied wall-clock stamp lives only in wz's storage state, and the
//! only witness of its VALUE is an in-process read of that state — exactly the
//! shape `wz_storage_wildcard_update_pico_interop.rs` uses (foreign pico DRIVE,
//! in-process state READ). A fully foreign-observed wall-clock readback would
//! need wz's storage reply to carry the per-reply timestamp (the storage
//! NON-goal above); that is a separate follow-up, NAMED here so this witness is
//! not over-read.
//!
//! ## The observable is engineered so ONLY the wall-clock stamp produces it
//!
//! Two assertions, together anti-vacuous:
//!  1. the stored stamp's `zid` is the zid of the wz session the storage is
//!     hosted on, whose clock stamps an unstamped capture — NOT pico's zid. This proves
//!     the timestamp is wz's applied fallback stamp, not a value the pico Put
//!     carried across the wire.
//!  2. the stored stamp's seconds (`time >> 32`) fall within the test's own
//!     wall-clock window `[start, end]` (captured with `SystemTime` around the
//!     drive). The stamp is produced when wz captures the Put, strictly between
//!     those two reads, so the bound cannot flake — and a stub source (tiny
//!     counter, or a large constant) lands nowhere near the window.
//!
//! ## Non-flaky by construction ([[feedback-no-flaky-ever]])
//!
//! The test waits on the storage's own state until the pico Put has landed, and
//! reads the stamp after that wait; the Put lands once, so nothing changes after
//! it. The `[start, end]` window is derived from the same `SystemTime` clock the
//! stamp reads, so the containment is a tautology on a correct wall-clock source
//! and a loud failure on any other — no timing tolerance to tune. The stall bound
//! is a backstop, not a race.
//!
//! Requires the zenoh-pico CLI (`scripts/build-zenoh-pico-cli.sh` ->
//! `target/zenoh-pico-cli/z_put`). `#[ignore]` binary-dep e2e; run-ci Layer E
//! runs it via the `--ignored` sweep (the file name is caught by none of the
//! lane's `--skip` substrings, and it needs no zenohd — a wz+pico in-process leg).

use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use wz_storage::storage_config::StorageConfig;
use wz_storage_host::{session_zid, HostedStorage, SessionHost};

use super::coop_peer_to_pico::{listening_peer_stating, pico_client_with};

/// The storage keyexpr the wz storage captures on; `demo/clock`
/// intersects it, so the capture subscriber delivers the pico Put.
const STORAGE_KEYEXPR: &str = "demo/**";
/// The concrete keyexpr the pico publishes on. With `strip_prefix = None`
/// (`StorageConfig::new`) the sample stores verbatim under this key.
const PUT_KEY: &str = "demo/clock";
/// The pico PUT payload (`z_put -v` sends it verbatim).
const PUT_VALUE: &str = "untimestamped-put-from-pico";
/// The zid of the wz session the storage is hosted on, and so of the clock that
/// stamps an unstamped capture. Its first byte is not zero, as zenoh requires.
const SESSION_ID: &str = "a1b2c3d4";
/// The line `z_put.c` prints once its session opened and it puts.
const PUTTING: &str = "Putting Data";
/// How long a wait for the pico put may run before the test names it stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

/// Current unix seconds via the same physical clock `wall_clock_ntp64` reads
/// (`SystemTime` since `UNIX_EPOCH`).
fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is post-epoch")
        .as_secs()
}

/// A real zenoh-pico `z_put -k demo/clock -v <V> -m client` UN-TIMESTAMPED PUT
/// is captured by an in-process wz storage and stamped with the
/// wall-clock NTP64 source; the stored stamp's seconds equal the current unix
/// time — the §5.18 cross-impl witness of `time-system-clock`, separable from
/// `time-hlc` (which only witnesses monotonicity).
// wz-proves: time-system-clock pico->wz partial
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_put); Layer E runs via --ignored"]
fn wz_storage_stamps_an_untimestamped_pico_put_with_the_wall_clock() {
    let (peer, endpoint) = listening_peer_stating(&format!(r#"id: "{SESSION_ID}","#));
    let storage = HostedStorage::declare(
        &SessionHost::new(&peer),
        &StorageConfig::new("demo", STORAGE_KEYEXPR, "mem"),
        session_zid(&peer),
    )
    .expect("declare the wz storage on demo/**");
    let stamper = session_zid(&peer);

    // The lower bound of the wall-clock window, read BEFORE the stamp can exist.
    let start_secs = unix_now_secs();

    // Foreign initiator: zenoh-pico z_put in client mode, UN-TIMESTAMPED (a
    // stock z_put attaches no body timestamp), on a concrete keyexpr.
    let _z_put = pico_client_with("z_put", PUT_KEY, &endpoint, &["-v", PUT_VALUE], PUTTING);

    let until = Instant::now() + STALL;
    while storage.with_state(|st| st.get_newest(Some(PUT_KEY)).unwrap().is_none()) {
        assert!(
            Instant::now() < until,
            "the pico un-timestamped PUT `{PUT_KEY}` was not captured within {STALL:?} — \
             the Push either did not cross the wire to the storage subscriber, or the \
             keyexpr did not resolve under `{STORAGE_KEYEXPR}`"
        );
        sleep(Duration::from_millis(10));
    }

    // The upper bound, read AFTER the stamp can no longer be produced.
    let end_secs = unix_now_secs();

    storage.with_state(|st| {
        let stored = st
            .get_newest(Some(PUT_KEY))
            .unwrap()
            .expect("the wait above saw the capture");

        // Assert #1 (anti-vacuity): the stamp is the wz session's, not a value
        // pico carried — its zid is the session's.
        assert_eq!(
            stored.timestamp.zid,
            stamper.as_slice(),
            "the stored stamp's zid must be the wz session's {:?} (proving wz \
             stamped the capture with its clock), not pico's zid — got {:?}",
            stamper.as_slice(),
            stored.timestamp.zid
        );

        // Assert #2 (the atom's observable): the stamp's NTP64 seconds field
        // (high 32 bits) is the current wall-clock time — inside the window the
        // stamp was necessarily produced in. This is what `time-system-clock`
        // (wall_clock_ntp64) uniquely produces; a monotonic-counter source
        // (which passes time-hlc's proof) lands outside the window.
        let stamp_secs = stored.timestamp.time >> 32;
        assert!(
            stamp_secs >= start_secs && stamp_secs <= end_secs,
            "the fallback stamp's wall-clock seconds {stamp_secs} must fall within the \
             test window [{start_secs}, {end_secs}] — a real `wall_clock_ntp64` read; \
             a value outside the window is not the system clock (raw ntp64={})",
            stored.timestamp.time
        );
    });
}
