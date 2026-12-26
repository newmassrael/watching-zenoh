// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A sleep and a timed park last at least what they ask, by the host's clock.

use std::time::Duration;

use wz_host_sync::{sleep_ms, sleep_us, Parker};
use wz_host_test_support::stall::lasted_at_least;

/// What a wait of `asked` lasts at least by the clock the guard reads. A fiftieth less than asked:
/// that clock and the one the wait counts on may run at rates apart (Apple's raw uptime beside its
/// monotonic clock, which is slewed), by far less than this.
fn least(asked: Duration) -> Duration {
    asked - asked / 50
}

/// A timed park nothing wakes lasts its timeout. Turned red by one that reads its deadline against
/// another clock's epoch, or answers its timeout at once.
#[test]
fn a_timed_park_lasts_at_least_its_timeout() {
    let parker = Parker::new();
    let asked = Duration::from_millis(30);
    lasted_at_least("a park of 30 ms", least(asked), || {
        assert!(!parker.park_timeout_ns(30_000_000), "nothing woke it");
    });
}

/// A sleep in milliseconds and one in microseconds last what they ask, below a millisecond and past
/// one. Turned red by a sleep that reads its count in a finer unit, or drops the part below a
/// millisecond.
#[test]
fn a_sleep_lasts_at_least_what_it_asks() {
    lasted_at_least("a sleep of 30 ms", least(Duration::from_millis(30)), || {
        sleep_ms(30);
    });
    lasted_at_least(
        "a sleep of 700 us",
        least(Duration::from_micros(700)),
        || {
            sleep_us(700);
        },
    );
}
