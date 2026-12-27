// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(feature = "reassembly", not(feature = "fixed-memory")))]

//! Stage 5 (reassembly axis) — host integration of the MCU acceptor session
//! e2e driving a FRAGMENT CHAIN.
//!
//! Same handshake topology as `host_acceptor_e2e`, but post-`Established` the
//! reactive peer sends a two-fragment `T_MID_FRAGMENT` chain instead of one
//! whole `T_MID_FRAME`. The acceptor reads each fragment where the link
//! holds it, stages it in the `ReassemblyDispatcher` (the const-generic MCU
//! `CoopReassembly<4, 4096>`) wired into the swept
//! cooperative drive loop (`OwnedPump`), and on chain completion walks the
//! rejoined message's records in its slot and reports them at the final
//! fragment's SN — the steady-state data path of the session's receive. This is the live MCU consumer the
//! R311ir reassembly carry awaited, now exercised end-to-end (the auto-sweep
//! is wired in the same loop; this proves the ingest half on a real lwIP
//! loopback).
//!
//! A SEPARATE test binary from `host_acceptor_e2e` (not a second `#[test]`):
//! lwIP under NO_SYS=1 is a process-global single-init resource and each
//! cargo integration-test file is its own process, so each inits the
//! loopback netif exactly once (a second `#[test]` in one binary would abort
//! on the re-init — R71 / YAGNI, the per-file split is the harness).

use wz_test_panics as _;

use wz_mcu_session_acceptor::{
    run_acceptor_e2e, AcceptorE2eOutcome, ClockSource, DataMode, FixtureEntropy,
};

/// Frozen host clock — `now_us` is constant, so no handshake / lease deadline
/// ever elapses. The handshake + the fragment chain advance purely on
/// crafted-frame arrival, so the run is deterministic.
#[derive(Clone, Copy, Default)]
struct FrozenClock;

impl ClockSource for FrozenClock {
    fn now_us(&self) -> u64 {
        0
    }
}

#[test]
fn acceptor_reassembles_fragment_chain_and_dispatches_over_lwip() {
    // No-op fragment hook: the chain completes on a frozen clock, no advance.
    let report = run_acceptor_e2e(FrozenClock, FixtureEntropy, DataMode::FragmentChain, || {});
    assert_eq!(
        report.outcome,
        AcceptorE2eOutcome::EstablishedAndDispatched,
        "acceptor must reach Established (cookie round-trip) and dispatch the \
         REASSEMBLED two-fragment chain over lwIP loopback (ingest -> \
         ReassemblyDispatcher -> the lent walk of the rejoined bytes); \
         report = {report:#?}"
    );
    assert_eq!(
        report.data_dispatch_msg_count, 1,
        "the reassembled chain must lend exactly one record (its OAM) — this \
         asserts the fragment bodies concatenated into a record, not just \
         that the chain completed; report = {report:#?}"
    );
}
