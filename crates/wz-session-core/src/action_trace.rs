// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311ef — script-action dispatch trace counters lifted from
//! `wz-runtime-tokio::session_glue`.
//!
//! Pure no_std + no_alloc value type (a bag of `u32` counters, all
//! `Copy`), so it sits on the runtime-agnostic side alongside
//! [`crate::qos`] / [`crate::close_reason`] / [`crate::ext_chain_role`].
//! The struct records how many times each native script action fired; the
//! integration tests read these counters via
//! `SessionLinkActions::trace_snapshot` to verify the SCXML-driven
//! dispatch reached this side. A count records that an action ran; it is
//! never what the action does, and no session path reads one to decide
//! anything (the staged close reason, for one, is the link's
//! `close_reason`, read through `SessionLinkActions::close_reason`).
//!
//! The live trace slot (`SessionFacts::trace`, under the session's one lock) and the
//! snapshot accessor (`SessionLinkActions::trace_snapshot`, which reads the slot
//! under the runtime's mutex and copies it out with
//! [`ActionTrace::clone_via_copy`]) exist only with the `action-trace` feature,
//! which the test builds and the runners that report the counters name. A build
//! without it holds no slot, and an action that would count itself takes no lock
//! to do so: the counters are an instrument, and a library that ships carries
//! none of it. `wz-runtime-tokio`'s `session_glue.rs` keeps a `pub use`
//! re-export of this type.

/// Counters + last-wire-bytes snapshot the integration tests inspect
/// to verify the script-action dispatch reached this side AND the
/// codec produced the expected wire shape.
#[derive(Debug, Default)]
pub struct ActionTrace {
    pub link_driver_open: u32,
    pub send_init_syn: u32,
    pub send_open_syn: u32,
    pub send_init_ack_with_cookie: u32,
    pub send_open_ack: u32,
    pub send_close_frame_with_reason: u32,
    pub release_link: u32,
    pub enable_rx_tx_regions: u32,
    pub start_lease_monitor: u32,
    pub stop_lease_monitor: u32,
    pub start_keepalive_worker: u32,
    pub stop_keepalive_worker: u32,
    /// R311kx — incremented on every KeepAlive wire emit
    /// (`SessionLinkActions::send_keep_alive`, the cadence-driven
    /// liveness ping). Counts EMITS, not worker starts:
    /// `start_keepalive_worker` counts the starts, and what starts the
    /// worker is the link's `keepalive_armed`, not either counter.
    pub send_keep_alive: u32,
    pub free_pool_slots: u32,
    pub set_close_reason_count: u32,
    /// R84 — incremented on `record_established_at()` script dispatch
    /// (Established.onentry). Pairs 1:1 with the
    /// `SessionLinkActions::established_at` timestamp slot so tests
    /// can assert both the counter side-effect AND the slot
    /// population in one pass.
    pub record_established_at: u32,
    /// R89 — incremented on every `cookie_valid()` guard invocation
    /// (the admission of the SentInitAck -> Established transition).
    /// Tests assert this counter to confirm the dynamic guard fired
    /// instead of a constant-true fallback. The verdict itself is
    /// observed indirectly via FSM state after the transition: if
    /// guard returned true the FSM advances to Established, if
    /// false it does not, and `handshake-stray-message` decides
    /// whether the attempt ends or keeps waiting at SentInitAck.
    pub cookie_valid_check: u32,
    /// The pushes the session's namespace dropped on ingress, being under no
    /// namespace of its own (`session_actions::NamespaceAdmit`). A
    /// test reads it to know a put the namespace refuses has been read and
    /// refused, where no delivery and no answer can say so.
    pub namespace_dropped_pushes: u32,
}

impl ActionTrace {
    /// Field-by-field `Copy` snapshot. Used by
    /// `SessionLinkActions::trace_snapshot` to lift a value out from
    /// under the runtime mutex; `pub` because that accessor lives in
    /// the tokio crate while this type lives here.
    pub fn clone_via_copy(&self) -> Self {
        Self {
            link_driver_open: self.link_driver_open,
            send_init_syn: self.send_init_syn,
            send_open_syn: self.send_open_syn,
            send_init_ack_with_cookie: self.send_init_ack_with_cookie,
            send_open_ack: self.send_open_ack,
            send_close_frame_with_reason: self.send_close_frame_with_reason,
            release_link: self.release_link,
            enable_rx_tx_regions: self.enable_rx_tx_regions,
            start_lease_monitor: self.start_lease_monitor,
            stop_lease_monitor: self.stop_lease_monitor,
            start_keepalive_worker: self.start_keepalive_worker,
            stop_keepalive_worker: self.stop_keepalive_worker,
            send_keep_alive: self.send_keep_alive,
            free_pool_slots: self.free_pool_slots,
            set_close_reason_count: self.set_close_reason_count,
            record_established_at: self.record_established_at,
            cookie_valid_check: self.cookie_valid_check,
            namespace_dropped_pushes: self.namespace_dropped_pushes,
        }
    }
}
