// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The process's clock, entropy and date, as the host tells them.

use wz_host_test_support::stall::until;
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::{PosixClock, PosixEntropy, PosixEpoch};
use wz_session_core::entropy::EntropySource;
use wz_session_core::epoch::EpochSource;

/// The clock is the host's monotonic one in microseconds: each reading lies between two of
/// `wz_host_sync`'s made around it, none is below the last, and it moves. Turned red by another
/// clock, or another unit.
#[test]
fn the_clock_is_the_hosts_monotonic_one_and_moves() {
    let hosts = || wz_host_sync::monotonic_ns() / 1_000;
    let first = PosixClock.now_us();
    let mut last = first;
    for _ in 0..1000 {
        let before = hosts();
        let now = PosixClock.now_us();
        let after = hosts();
        assert!((before..=after).contains(&now), "{before} {now} {after}");
        assert!(now >= last, "a monotonic clock does not step back");
        last = now;
    }
    until("the clock moves", || PosixClock.now_us() > first);
}

#[test]
fn entropy_fills_the_whole_buffer_and_differs_between_draws() {
    let mut entropy = PosixEntropy;
    let mut a = [0u8; 64];
    let mut b = [0u8; 64];
    entropy.try_fill_bytes(&mut a).expect("getrandom works");
    entropy.try_fill_bytes(&mut b).expect("getrandom works");
    assert_ne!(a, [0u8; 64], "64 zero bytes from a CSPRNG is not a draw");
    assert_ne!(a, b, "two draws of 64 bytes are not the same");
    // More than one call gives (`getrandom` on a small-limit kernel, `getentropy`'s 256 bytes
    // on macOS) still fills whole.
    let mut big = [0u8; 4096];
    entropy.try_fill_bytes(&mut big).expect("a large fill");
    assert_ne!(&big[..64], &[0u8; 64][..]);
}

#[test]
fn the_wall_clock_is_after_2020() {
    let now = PosixEpoch.try_since_epoch().expect("a date");
    assert!(now.secs > 1_577_836_800, "the host's date is after 2020");
    assert!(now.nanos < 1_000_000_000);
}
