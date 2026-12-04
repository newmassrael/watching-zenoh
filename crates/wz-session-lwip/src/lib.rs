// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![no_std]
// The whole crate is gated on `lwip_real_build` (set by build.rs from the
// lwip-sys `DEP_LWIP_LWIP_REAL_BUILD` metadata). Without it — a cross build
// with no `WZ_LWIP_PORT` — `wz-link-lwip` is an empty crate, so the
// `LwipUdpSocket` this crate binds does not exist; the gate collapses the
// body to nothing rather than failing to resolve the type. Mirrors the
// identical crate-level gate in `wz-link-lwip`.
#![cfg(lwip_real_build)]

//! wz-session-lwip — Phase W MCU session shell (Stage 4b).
//!
//! The integration tier above the §5.P runtime ([`wz_runtime_coop`]) and
//! the §5.C link ([`wz_link_lwip`]) tiers, binding them to the
//! runtime-agnostic session SSOT ([`wz_session_core`]). The MCU analog of
//! `wz_runtime_tokio::session_glue`'s drive loop + link-driver adapter:
//!
//! - [`driver::LwipUdpDriver`] — the MCU [`wz_session_core::link::BoxedLinkDriver`]
//!   adapter over a shared [`wz_link_lwip::LwipUdpSocket`]. The genuinely
//!   MCU-specific piece (the AP `TokioLinkDriverAdapter` is async).
//! - `session_drive::run_session` — the synchronous, `tokio::select!`-free
//!   drive loop. Loop STRUCTURE only: every drive-loop primitive
//!   (`unicast_transport::UnicastTransport` / `drive::dispatch_datagram` /
//!   `check_lease_deadline` / `new_session_engine` / `HandshakeDeadlineTracker`)
//!   is shared with the AP loop in [`wz_session_core`], so there is no logic
//!   duplication across the AP / MCU profiles.
//!
//! ## Why a dedicated crate (not in wz-runtime-coop)
//!
//! The §5.P runtime tier ([`wz_runtime_coop`]) is deliberately link-agnostic
//! (its Cargo manifest documents this). Housing the drive loop there would
//! make the runtime tier depend on the link tier, regressing the MCU
//! runtime/link split. The AP `wz-runtime-tokio` bundles runtime + link +
//! session-drive only because tokio provides both the runtime and the async
//! socket I/O — a co-location of convenience, not the tier-correct shape.
//! This crate is what that session-drive layer is when the tiers are kept
//! clean; the end-state is a symmetric future `wz-session-tokio`.

// Fixed-memory step S9c -- under `session-slot` the crate does not link `alloc` at
// all, so a use that creeps back into the slot profile is a compile error and not a
// silent allocation (the rule `wz-link-lwip` keeps under `static-link-storage`). The
// tests keep it: their MAC and cable doubles and their counting allocators are host
// code.
#[cfg(any(not(feature = "session-slot"), test))]
extern crate alloc;

// lwIP under NO_SYS=1 keeps process-global state and `lwip_init` is not
// re-entrant; the host test harness serializes against it. Production
// `#![no_std]` builds never pull std (cfg(test)-only).
#[cfg(test)]
extern crate std;

// The session shell that is written once for every network stack — the
// application layer (R2827), the connect-endpoints host (R2828), the connection
// manager (R2830), the dialer (R2831), the admin GET answerer (R2829) and the
// admin node (R2837) — lives in `wz-session-mcu` and is re-exported here under
// the paths it always had, so a firmware that names `wz_session_lwip::admin_node`
// still does. Only the lwIP half stays in this crate: the driver, the links that
// open it, the multicast drive loop.
// The growable dialer and admin node are not on the `session-slot` profile: its
// admin node is `slot_node` below, over the fixed rows of `admin_fixed`, and its dialer
// is the one of that module (see `wz-session-mcu`'s `session-slot`).
#[cfg(all(feature = "adminspace-fixed", feature = "session-slot"))]
pub use wz_session_mcu::admin_fixed;
#[cfg(all(
    feature = "adminspace-core",
    feature = "adminspace-write",
    not(feature = "session-slot")
))]
pub use wz_session_mcu::admin_node;
#[cfg(feature = "adminspace-fixed")]
pub use wz_session_mcu::admin_status;
pub use wz_session_mcu::app_layer;
#[cfg(all(feature = "adminspace-write", not(feature = "session-slot")))]
pub use wz_session_mcu::dial;
#[cfg(feature = "adminspace-write")]
pub use wz_session_mcu::{admin_host, connect_manager};
// The record of a node's lifecycle decisions, for an image that sizes or measures its rings.
pub use wz_session_mcu::decision_log;
pub mod driver;
// lwIP's UDP socket as the engine's datagram socket, and the engine's stacks over it: the slot
// profile's `IpStack` and the heap profile's `IpLinks`, whose link every session holds.
pub mod datagram;
// The lwIP stack a node's session sockets are bound in: a socket bound on a port for an
// acceptor, on a free port for an initiator.
pub mod links;
// A link over lwIP's driver that one owner holds, for a test that drives a session over the
// driver.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub mod owned_links;
// R311lt — the MCU multicast drive loop (no_std mirror of the AP
// wz-runtime-tokio multicast_glue), gated on the transport-multicast capability.
#[cfg(feature = "transport-multicast")]
pub mod multicast_drive;
pub mod session_drive;
// The cooperative engine's TCP stream over lwIP (`tcp`): the `StreamSocket` and `StreamDial` the
// stream link of `wz-runtime-coop` runs over, polling lwIP where the contract blocks.
#[cfg(feature = "tcp")]
pub mod stream;
// Fixed-memory step S6 (exhaustion cases R1 and R2) -- the node of the `session-slot`
// profile: a listener that holds up to N accepted sessions on one socket and claims
// what each needs before it is answered, and the host that opens a session, dialled
// or accepted, out of the tables the image declared. Both read an InitSyn off the
// wire, which the accept half of the handshake compiles in.
#[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
pub mod listener;
#[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
pub mod session_host;
// Fixed-memory step S9c -- the admin node of the slot profile: the connect manager's
// dialler over the session host, and the node that listens, dials, declares and
// reports out of storage the image declared. It needs the admin surface on both of
// its halves, beside the listener and host it is written over.
#[cfg(all(
    feature = "session-slot",
    feature = "session-unicast-accept",
    feature = "adminspace-fixed",
    feature = "adminspace-write"
))]
pub mod slot_node;
// Open-debt item 900 — one program, two sessions: the fault-isolation baseline
// (a client session to a router and a group session on one local set). It needs
// both handshake halves, the multicast loop and a payload to carry.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "transport-multicast",
    feature = "session-unicast-open",
    feature = "session-unicast-accept",
    feature = "codec-push",
    not(feature = "session-slot")
))]
mod two_session_tests;
// ARCHITECTURE section 9.1 — which frames of an established session leave from a
// transmit pool slot: the handshake and the keep-alive cadence, over the real
// lwIP loopback, counted by the pool against the sessions' own traces.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "transport-keepalive",
    feature = "session-unicast-open",
    feature = "session-unicast-accept",
    not(feature = "session-slot")
))]
mod tx_pool_session_tests;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub use datagram::{lwip_ip_links, LwipIpLink, LwipIpLinks};
pub use driver::LwipUdpDriver;
pub use links::LwipLinks;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub use links::{LwipLinkParts, LwipPump};
#[cfg(not(all(feature = "session-slot", feature = "reassembly")))]
pub use session_drive::run_session;
#[cfg(feature = "session-slot")]
pub use session_drive::PumpSlots;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub use session_drive::{session_actions, spawn_session};
pub use session_drive::{LwipSessionLink, SessionDriveConfig, SessionPump, SessionRole};
