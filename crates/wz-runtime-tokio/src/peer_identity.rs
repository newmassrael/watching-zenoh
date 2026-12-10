// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Who is on the other end of a link, as a client session's interceptor context reads it: the
//! validated routing identity of its peer, over this engine's session bundle.
//!
//! The conversion of the zid is the router core's
//! ([`zid_of_wire`](wz_router_core::face::zid_of_wire)), which every engine's faces are read
//! through, rather than session-core's, because [`SessionLinkActions`] is `#![no_std]` and
//! deliberately routing-agnostic: it holds the peer's zid as the verbatim wire bytes and knows
//! nothing of [`Zid`]. The authenticated name is the bundle's own reading
//! (`SessionLinkActions::peer_acl_username`).

use wz_router_core::face::zid_of_wire;
use wz_routing_graph::Zid;
use wz_runtime_core::TimeSource;
use wz_session_core::link::SessionRuntime;
use wz_session_core::session_actions::SessionLinkActions;

/// This face's remote peer zid as the routing [`Zid`] ([`zid_of_wire`]).
pub(crate) fn peer_zid_routing<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
) -> Option<Zid> {
    zid_of_wire(actions.peer_zid())
}
