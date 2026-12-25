// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cost of one reading of a program's time base, timed: the time the host takes for it is the
//! subject, so it runs only where a run has its machine alone (a measurement machine), in an
//! optimized build: `--release --test time_base_reading_cost -- --ignored --nocapture`.

#![cfg(feature = "time-base")]

use wz_test_panics as _;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use wz_node_time::time_base::{ProgramTime, TimeBaseHold};

/// The program's time as the measurement sets it: it stands, as a simulation's does between two
/// of its steps.
struct SetTime(Arc<AtomicU64>);

impl ProgramTime for SetTime {
    fn now_ns(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// One thread reading a time base, and four reading one time base at once. It prints the
/// nanoseconds of a reading of each round, and asserts only that every reading was the program's.
#[test]
#[ignore = "a measurement: run alone on a measurement machine, --release --ignored --nocapture"]
fn measure_the_cost_of_a_reading() {
    const READINGS: u64 = 10_000_000;
    const ROUNDS: usize = 7;
    let hold = TimeBaseHold::new(
        Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new())),
        Box::new(SetTime(Arc::new(AtomicU64::new(7)))),
    )
    .expect("a storage of its own");
    // SAFETY: `hold` stands until the end of the test, after every reader thread was joined.
    let time = unsafe { hold.time() };
    let read = || {
        (0..READINGS).fold(0u64, |sum, _| {
            sum.wrapping_add(core::hint::black_box(time).now_ns())
        })
    };
    for threads in [1usize, 4] {
        let mut picos: Vec<u128> = (0..ROUNDS)
            .map(|_| {
                let start = std::time::Instant::now();
                let sums: Vec<u64> = std::thread::scope(|scope| {
                    let readers: Vec<_> = (0..threads).map(|_| scope.spawn(read)).collect();
                    readers
                        .into_iter()
                        .map(|reader| reader.join().unwrap())
                        .collect()
                });
                let elapsed = start.elapsed();
                assert!(sums.iter().all(|&sum| sum == READINGS * 7));
                elapsed.as_nanos() * 1_000 / u128::from(READINGS)
            })
            .collect();
        picos.sort_unstable();
        let shown = |p: u128| format!("{}.{:03}", p / 1_000, p % 1_000);
        println!(
            "time base reading: {threads} thread(s) at once, {READINGS} readings each, \
             {ROUNDS} rounds: ns per reading (elapsed / readings of one thread) \
             min {} median {} max {}",
            shown(picos[0]),
            shown(picos[ROUNDS / 2]),
            shown(picos[ROUNDS - 1])
        );
    }
}
