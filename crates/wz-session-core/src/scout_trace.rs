// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311ep — scouting script-action dispatch trace counters.
//!
//! Pure no_std + no_alloc value type (a bag of four `u32` counters, all
//! `Copy`), the scouting-side sibling of [`crate::action_trace::ActionTrace`]
//! — it sits on the runtime-agnostic side alongside [`crate::qos`] /
//! [`crate::close_reason`]. The struct records how many times each native
//! scouting script action fired; integration + unit tests read these
//! counters via `ScoutWindow::trace` to verify the SCXML-driven dispatch
//! reached this side.
//!
//! Only the trace state lives here. The live counts are the window's
//! actions' (`crate::scouting_host::window::ScoutWindow`), which hand out a
//! copy ([`ScoutTrace::clone_via_copy`]).
//!
//! Kept deliberately separate from `ActionTrace` rather than folded into
//! it: scouting is a pre-session, untrusted-link subsystem with its own
//! FSM (`scouting.scxml`), so its dispatch counters do not belong in the
//! session handshake trace.

/// Counters the scouting tests inspect to verify each scouting script
/// action fired the expected number of times.
#[derive(Debug, Default)]
pub struct ScoutTrace {
    /// Incremented on `scout_emit()` dispatch (Sending.onentry): one
    /// Scout frame was encoded and staged for multicast transmission.
    pub scout_emit: u32,
    /// Incremented on `record_hello_and_emit()` dispatch
    /// (AwaitingHello -> Idle on `hello.received`): one Hello frame was
    /// decoded and its first locator captured.
    pub record_hello: u32,
    /// Incremented on `emit_scout_timeout()` dispatch (AwaitingHello ->
    /// Idle on `scout.timer.elapsed`): the scouting window expired with
    /// no Hello observed.
    pub scout_timeout: u32,
    /// Incremented on `diag_scout_tx_failed()` dispatch (Sending -> Idle
    /// on `link.tx_failed`): the multicast Scout transmit errored.
    pub tx_failed: u32,
}

impl ScoutTrace {
    /// Field-by-field `Copy` snapshot: what `ScoutWindow::trace` hands
    /// out of the window's actions.
    pub fn clone_via_copy(&self) -> Self {
        Self {
            scout_emit: self.scout_emit,
            record_hello: self.record_hello,
            scout_timeout: self.scout_timeout,
            tx_failed: self.tx_failed,
        }
    }
}
