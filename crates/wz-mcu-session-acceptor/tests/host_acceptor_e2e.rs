// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Stage 5 — host integration of the MCU acceptor session e2e.
//!
//! Runs the SAME [`run_acceptor_e2e`] scenario the QEMU bin
//! (`deploy/mcu-session-acceptor`, Layer Q.4) boots, but on the host's real
//! lwIP build with a frozen clock for full determinism. Proves the acceptor
//! half of the unicast handshake reaches `Established` (real cookie
//! round-trip) and dispatches a post-handshake application Frame, end-to-end
//! over a live lwIP loopback, driven by the cooperative drive loop (`OwnedPump`).
//!
//! lwIP under NO_SYS=1 is a process-global single-init resource, so the
//! scenario inits the loopback netif once; this single `#[test]` exercises
//! the whole handshake in one process (a second lwIP-touching test would
//! need an init-once harness — deferred until one exists, R71 / YAGNI).
//!
//! The heap form: the fixed-memory profile replaces it, and
//! `host_acceptor_fixed_e2e` runs the same scenario over statics.
#![cfg(not(feature = "fixed-memory"))]

use wz_test_panics as _;

use wz_mcu_session_acceptor::{
    run_acceptor_e2e_with_progress, AcceptorE2eOutcome, AcceptorStage, ClockSource, DataMode,
    FixtureEntropy,
};

/// Frozen host clock — `now_us` is constant, so no handshake / lease deadline
/// ever elapses. The handshake advances purely on crafted-frame arrival, so
/// the run is deterministic (the verdict is decided by the cookie round-trip
/// + Frame dispatch, never by a timing race).
#[derive(Clone, Copy, Default)]
struct FrozenClock;

impl ClockSource for FrozenClock {
    fn now_us(&self) -> u64 {
        0
    }
}

#[test]
fn acceptor_handshake_reaches_established_and_dispatches_frame_over_lwip() {
    // No-op fragment hook: WholeFrame sends no fragments, so it never fires.
    let mut stages: Vec<AcceptorStage> = Vec::new();
    let report = run_acceptor_e2e_with_progress(
        FrozenClock,
        FixtureEntropy,
        DataMode::WholeFrame,
        || {},
        |stage| stages.push(stage),
    );
    assert_eq!(
        report.outcome,
        AcceptorE2eOutcome::EstablishedAndDispatched,
        "acceptor must reach Established (InitSyn -> InitAck -> OpenSyn with \
         the real round-tripped cookie -> OpenAck) and dispatch the \
         post-handshake application Frame over lwIP loopback; report = {report:#?}"
    );
    // R3189 (open-debt item 815) -- the stage marker a hung QEMU boot prints.
    // Each stage is announced ONCE, on ENTERING it, in handshake order, so the
    // last line a stalled image printed names the stage it is stalled in.
    assert_eq!(
        stages,
        [
            AcceptorStage::AwaitInitAck,
            AcceptorStage::AwaitOpenAck,
            AcceptorStage::AwaitDispatch,
        ],
        "a clean WholeFrame run enters each peer stage once, in order"
    );
}
