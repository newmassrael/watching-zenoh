// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The acceptor of the `session-slot` profile on lwIP: the stack-neutral listener
//! ([`wz_session_mcu::slot_listener`]) over lwIP's UDP socket ([`LwipDatagram`]). ONE listening
//! socket holds up to `LANES` accepted sessions and claims what a session needs BEFORE it answers
//! the peer that asked for it (fixed-memory step S6, exhaustion case R1); why, and what it does
//! with each datagram, is that module's.
//!
//! What is lwIP's here is the socket. lwIP will not bind a second socket to a port, so the
//! listener's is bound once, on every address of the node
//! (`crate::links::LwipLinks::bind_listener`), and every session the listener admitted reads it
//! through its peer's lane (`wz_runtime_coop::udp_lanes`): its link's socket is the listener's,
//! lent only that peer's datagrams, and names its end by the address lwIP routes that peer from.
//! That keeps the in-place receive (a datagram is read where the socket's queue holds it, and a
//! frame a MAC lent is read where the controller wrote it) for accepted sessions too, at one cost
//! the image should know: the queue is one session's size, not `LANES` of them, so a peer that
//! sends faster than its session reads can crowd the others' datagrams out, which the socket drops
//! and counts ([`LwipDatagram::rx_drop_count`] of the listener's socket). A session whose task has
//! ended gives its lane back, so its peer's datagrams are strays from then on and cannot hold the
//! queue.
//!
//! A pass of the listener polls lwIP's input path once ([`LwipDatagram`]'s wait), as a session's
//! link does, so an image need not poll it beforehand.

use crate::datagram::LwipDatagram;
use crate::links::StackHandle;

pub use wz_session_mcu::slot_listener::{AcceptPass, ListenerCounts};

/// The listener an image declares on lwIP: one socket, up to `LANES` accepted sessions, `L` the
/// handle lwIP is polled through.
///
/// ```ignore
/// static LISTENER: SessionListener<3> = SessionListener::new();
/// LISTENER.listen(links.bind_listener(7447)?)?;
/// // once per executor pass, from a task or the firmware's tick:
/// LISTENER.accept_pass(&mut |admission| host.admit(admission, ..).map(drop));
/// ```
pub type SessionListener<const LANES: usize, L = StackHandle> =
    wz_session_mcu::slot_listener::SessionListener<LwipDatagram<L>, LANES>;

/// What the image is given for an `InitSyn` it may admit (`crate::session_host::SessionHost::admit`).
pub type Admission<L = StackHandle> = wz_session_mcu::slot_listener::Admission<LwipDatagram<L>>;
