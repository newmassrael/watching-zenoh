// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node's links to each remote node, from the moment the handshake names the remote until the
//! link is gone: the table behind [`wz_session_core::link_admission::LinkAdmission`], on this
//! runtime's lock.
//!
//! The table and its rule (an established link keeps its place; of two links still in their
//! handshake the one the lower zid dialled is kept) are `wz-session-core`'s
//! ([`wz_session_core::link_admission::LinkBook`]), written once so that the cooperative engine
//! asks the same table. What this runtime adds is the lock: the node's loops run on several
//! threads, and the table is taken under a `std::sync::Mutex`.

/// A node's link admission on the tokio runtime. One per node, shared by every loop that opens a
/// link of it.
pub type LinkRegistry =
    wz_session_core::link_admission::LinkRegistry<crate::runtime_impl::TokioRuntime>;
