// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The shared memory of the process as a session engine sends and reads it, on a host with an
//! operating system: the seams of `wz_session_core::extshm` implemented over `zenoh-shm`, the one
//! implementation of upstream's segments, providers and reader in the process
//! (`docs/shm-transport.md`, section 6).
//!
//! - [`shm_buffer`]: the buffer a message is sent from, whoever holds it, the owner of a buffer a
//!   provider of the process issued, and the reactor that lets a kept provider go.
//! - [`shm_reader`]: the reader of the process over a client storage, as a session's resolver.
//! - `shm_auth_segment` (`session-extshm`): the segment the establishment's challenge is read
//!   from, and the counters each link's handoff leases from it.
//!
//! No engine is named here, so the tokio engine and the cooperative one share one system: a
//! buffer either sends is a buffer either reads. The session's half (the wire, the handshake's
//! states, the receive state) is the core's, and this crate is built on it and never named by it.

#[cfg(test)]
use wz_test_panics as _;

pub mod shm_buffer;
pub mod shm_reader;

#[cfg(feature = "session-extshm")]
pub mod shm_auth_segment;
