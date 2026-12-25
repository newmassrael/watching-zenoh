// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The process's clock, entropy and date, as the host tells them.

use wz_host_test_support::stall::until;
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::host::{Clock, Entropy, Epoch};
use wz_session_core::entropy::EntropySource;
use wz_session_core::epoch::EpochSource;

/// Turned red by a clock that stands, or one that steps back between two readings.
#[test]
fn the_clock_does_not_step_back_and_moves() {
    let first = Clock.now_us();
    let mut last = first;
    for _ in 0..1000 {
        let now = Clock.now_us();
        assert!(now >= last, "a monotonic clock does not step back");
        last = now;
    }
    until("the clock moves", || Clock.now_us() > first);
}

#[test]
fn entropy_fills_the_whole_buffer_and_differs_between_draws() {
    let mut entropy = Entropy;
    let mut a = [0u8; 64];
    let mut b = [0u8; 64];
    entropy
        .try_fill_bytes(&mut a)
        .expect("the system generator");
    entropy
        .try_fill_bytes(&mut b)
        .expect("the system generator");
    assert_ne!(a, [0u8; 64], "64 zero bytes from a CSPRNG is not a draw");
    assert_ne!(a, b, "two draws of 64 bytes are not the same");
    // More than one call gives (`getrandom` on a small-limit kernel, `getentropy`'s 256 bytes
    // on macOS) still fills whole.
    let mut big = [0u8; 4096];
    entropy.try_fill_bytes(&mut big).expect("a large fill");
    assert_ne!(&big[..64], &[0u8; 64][..]);
    assert_ne!(
        &big[4032..],
        &[0u8; 64][..],
        "the end of a large fill is drawn too"
    );
}

/// The date counts from the Unix epoch. Turned red by one that counts from another (Windows' own is
/// 369 years before it) or from the host's start.
#[test]
fn the_wall_clock_is_a_date_of_this_century() {
    let now = Epoch.try_since_epoch().expect("a date");
    // 2020-01-01 and 2100-01-01.
    let century = 1_577_836_800..4_102_444_800;
    assert!(century.contains(&now.secs), "{} s", now.secs);
    assert!(now.nanos < 1_000_000_000);
}
