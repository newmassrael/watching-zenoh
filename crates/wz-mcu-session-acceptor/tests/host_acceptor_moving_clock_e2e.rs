// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The acceptor session e2e of `host_acceptor_e2e`, on a clock that MOVES.
//!
//! `host_acceptor_e2e` freezes its clock so no deadline ever elapses, which is what
//! makes it deterministic and also what it cannot see: a deadline the scenario itself
//! sets too short. The QEMU images run the same scenario on a board's clock, and the
//! Zephyr one closed its session with `Close(EXPIRED)` right after its `OpenAck`,
//! because the reactive peer stated a lease of 0 ms. Here every read of the clock
//! moves it a millisecond on, so a lease the peer states too short for the run expires
//! it as the board did, and the run still has to reach `Established` and dispatch.
//!
//! An executable of its own: lwIP comes up once per process (`Cargo.toml`).
#![cfg(not(feature = "fixed-memory"))]

use wz_test_panics as _;

use core::sync::atomic::{AtomicU64, Ordering};

use wz_mcu_session_acceptor::{
    run_acceptor_e2e_with_progress, AcceptorE2eOutcome, ClockSource, DataMode, FixtureEntropy,
    LEASE_MS,
};

/// How far one read moves the clock, in microseconds.
const STEP_US: u64 = 1_000;

/// The microseconds the clock has read so far.
static NOW_US: AtomicU64 = AtomicU64::new(0);

/// A clock every read of which is a millisecond later than the one before.
#[derive(Clone, Copy, Default)]
struct MovingClock;

impl ClockSource for MovingClock {
    fn now_us(&self) -> u64 {
        NOW_US.fetch_add(STEP_US, Ordering::Relaxed) + STEP_US
    }
}

#[test]
fn the_acceptor_e2e_establishes_and_dispatches_while_its_clock_moves() {
    let report = run_acceptor_e2e_with_progress(
        MovingClock,
        FixtureEntropy,
        DataMode::WholeFrame,
        || {},
        |_| {},
    );
    let elapsed_ms = NOW_US.load(Ordering::Relaxed) / 1_000;
    // The run has to have moved the clock, or this is the frozen test again.
    assert!(elapsed_ms > 0, "the run never read its clock");
    assert!(
        elapsed_ms < u64::from(LEASE_MS),
        "the run read its clock past the lease the two ends state ({elapsed_ms} ms of \
         {LEASE_MS} ms): a longer run expires the peer for a reason this test is not about"
    );
    assert_eq!(
        report.outcome,
        AcceptorE2eOutcome::EstablishedAndDispatched,
        "on a clock that moved {elapsed_ms} ms the acceptor must still reach Established \
         and dispatch the Frame: a peer whose stated lease ran out is closed as expired; \
         report = {report:#?}"
    );
}
