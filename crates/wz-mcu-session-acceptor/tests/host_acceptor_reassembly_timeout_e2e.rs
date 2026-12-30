// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(feature = "reassembly", not(feature = "fixed-memory")))]

//! Stage 5 (reassembly axis): the acceptor session rejoins a message whose sender stalled
//! between two of its fragments for longer than any reassembly window.
//!
//! The handshake is `host_acceptor_reassembly_e2e`'s. The reactive peer then sends the first
//! fragment of a chain, the test's clock moves on as the acceptor reads it, a whole iteration of
//! the acceptor's loop passes at the moved clock, and the last fragment follows. A reliable
//! fragment's sender was answered that its message left, so no time of the receiver's own ends the
//! chain: its last fragment, a gap in its sequence, its sender's stop or the link's end does.
//!
//! The clock that moves lives in this file alone, so the shared harness and the QEMU images keep a
//! clock nothing moves. A test binary of its own: lwIP's NO_SYS=1 init is once a process.

use wz_test_panics as _;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use wz_mcu_session_acceptor::{
    run_acceptor_e2e, AcceptorE2eOutcome, ClockSource, DataMode, FixtureEntropy, LEASE_MS,
};

/// How long the sender stalls, in milliseconds: past the pools' reassembly window
/// (`reassembly_timeout_ms`, 500) and inside the session's lease, which ends no session here.
const STALL_MS: u32 = 2_000;

const _: () = assert!(STALL_MS < LEASE_MS);

/// A clock at the millisecond its test last wrote.
#[derive(Clone, Default)]
struct MovedClock {
    at_ms: Arc<AtomicU32>,
}

impl ClockSource for MovedClock {
    fn now_us(&self) -> u64 {
        u64::from(self.at_ms.load(Ordering::Relaxed)).saturating_mul(1000)
    }
}

/// A message whose last fragment comes past the reassembly window is delivered whole, and no
/// chain is ended by time or dropped. CONTROL: the clock did move while the chain was open. Turned
/// red by a session whose receive ends an open reliable chain at a deadline.
#[test]
fn a_chain_whose_sender_stalled_past_the_window_is_rejoined_over_lwip() {
    let clock = MovedClock::default();
    let at_ms = Arc::clone(&clock.at_ms);
    let report = run_acceptor_e2e(
        clock,
        FixtureEntropy,
        DataMode::FragmentChainStalled,
        || at_ms.store(STALL_MS, Ordering::Relaxed),
    );
    assert_eq!(
        at_ms.load(Ordering::Relaxed),
        STALL_MS,
        "CONTROL: the first fragment was read; {report:#?}"
    );
    assert_eq!(
        (report.reassembly_timed_out, report.reassembly_dropped),
        (0, 0),
        "(chains ended by time, chains dropped); {report:#?}"
    );
    assert_eq!(
        (report.outcome, report.data_dispatch_msg_count),
        (AcceptorE2eOutcome::EstablishedAndDispatched, 1),
        "(verdict, records of the rejoined message); {report:#?}"
    );
}
