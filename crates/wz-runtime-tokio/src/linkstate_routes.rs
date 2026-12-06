// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tokio locks' reading of a link-state graph: one more holder a graph is read through, under
//! the router core's read-only handle (`NetHandle`, `wz_router_core::net_handle`). The route
//! cores, the graph view a host renders and the keyexpr readers the forwarder imports are the
//! router core's, named there.
//!
//! `routing-router-hat`-gated, with the forwarder whose graphs it reads.

// The graph handles' (`NetHandle`), gated as they are.
#[cfg(any(
    feature = "adminspace-router-linkstate",
    all(
        feature = "session-close-ingress",
        feature = "routing-peer",
        feature = "routing-accept",
        feature = "router-connect-reconcile",
        feature = "transport-link-tcp",
        feature = "transport-unicast"
    )
))]
use wz_routing_graph::LinkstateNetwork;

/// The graph handles are the router core's (`wz_router_core::net_handle`); the tokio locks are
/// one more holder a graph is read through.
#[cfg(any(
    feature = "adminspace-router-linkstate",
    all(
        feature = "session-close-ingress",
        feature = "routing-peer",
        feature = "routing-accept",
        feature = "router-connect-reconcile",
        feature = "transport-link-tcp",
        feature = "transport-unicast"
    )
))]
pub(crate) use wz_router_core::net_handle::NetHandle;

#[cfg(any(
    feature = "adminspace-router-linkstate",
    all(
        feature = "session-close-ingress",
        feature = "routing-peer",
        feature = "routing-accept",
        feature = "router-connect-reconcile",
        feature = "transport-link-tcp",
        feature = "transport-unicast"
    )
))]
impl NetHandle for crate::sync::PlainRwLock<LinkstateNetwork> {
    fn with_net(&self, f: &mut dyn FnMut(&LinkstateNetwork)) {
        f(&self.read())
    }
}
