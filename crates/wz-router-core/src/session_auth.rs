// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The side of a handshake a session is opened on, and the node's authentication of a session,
//! which the router keeps for the engine that opens its links and hands it back for each one.
//!
//! The engine's accept loop opens the sessions; the router holds what the node was configured
//! with, as it holds the node's link admission, so that one value is installed on every link.

/// Which side of a handshake a session is opened on: the authentication a node holds is
/// different for the peers it accepts (it verifies their credentials) and for the peers it
/// dials (it presents its own).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthRole {
    /// The session was accepted: this node is the responder.
    Accept,
    /// The session was dialled: this node is the initiator.
    Dial,
}

/// How a node builds the authentication of one session: called for each session, on the side
/// ([`AuthRole`]) it is opened from, so every handshake starts from its own state. `None` is
/// "this node asks nothing of, and offers nothing to, a session opened on that side".
#[cfg(feature = "session-extauth")]
pub type SessionAuth = alloc::sync::Arc<
    dyn Fn(AuthRole) -> Option<wz_session_core::auth_dispatch::AuthDispatch> + Send + Sync,
>;
