// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the control plane writes to a link, as one value.

use crate::change::Change;
use wz_session_core::named_key::NamedKey;

/// One message of the control plane as a link is written it: a change of the session's
/// declarations with its texts borrowed, the bytes of a link-state list a peer's gossip sends, or
/// a keep-alive. One value for every kind, so an engine writes all of them by one body, whatever
/// link it writes them to.
#[derive(Clone, Copy, Debug)]
pub enum ControlMsg<'m> {
    /// A change of the session's declarations ([`Change`]).
    Change(&'m Change<&'m str, NamedKey<'m>>),
    /// The bytes of an encoded link-state list, sent as the reliable OAM that carries it.
    LinkState(&'m [u8]),
    /// A keep-alive.
    KeepAlive,
}
