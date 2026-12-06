// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The link-state route cores the region-hat forwarder
//! ([`RouterForwarder`](crate::router_forward)) is built from, and what that forwarder and the
//! code around it read without owning a forwarder's state:
//!
//! - the pure ROUTE CORES over one link-state net and its interest tables and the SYNTHESIS of the
//!   messages a reaped or drained query owes its querier, which are the router core's
//!   ([`wz_router_core::linkstate_routes`], docs/design/t5-router-on-coop.md, step R2) and are
//!   named here at the paths the forwarder reads them by;
//! - the read-only handles to a graph (`NetHandle`, `LinkstateNetView`), the router core's, and
//!   the tokio locks' reading of one;
//! - the helpers the forwarder reads per message (the interceptor drop charge, the interest
//!   replies of a CURRENT dump, and the peer identity readers), also the router core's;
//! - the keyexpr readers of the interceptors, at the names the forwarder imports.
//!
//! Crate-private, because nothing outside this crate names a route core. The graph view a host
//! renders is public as `router_forward::LinkstateNetView`, beside the forwarder methods that
//! hand it out. The types a deploy states its routing policy and configuration in are the public
//! module `routing_policy`.
//!
//! Those two concerns shared one module, named for the single-net peer forwarder it held until
//! open-debt item 751 step 7 (`docs/peer-region-hats.md`) made a peer node the region-hat
//! forwarder at node mode Peer. That forwarder no longer exists, and what was left was a public
//! surface a deploy names and route cores the crate keeps to itself under a name that said
//! neither, so each has its own module, named for what it holds and carrying the visibility its
//! users need.
//!
//! `routing-router-hat`-gated: the cores have no caller without the forwarder.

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

pub(crate) use wz_router_core::linkstate_routes::*;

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
pub use wz_router_core::net_handle::NetHandle;

/// Public as `router_forward::LinkstateNetView`, the one path a host names it by.
#[cfg(feature = "adminspace-router-linkstate")]
pub use wz_router_core::net_handle::LinkstateNetView;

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

/// R2702 — the governed-keyexpr resolver and the `Declare` keyexpr
/// readers MOVED to [`crate::interceptor::keyexpr`], and this re-export is how
/// every caller keeps its unqualified name. They were the only thing tying the
/// §5.16 seam to a routing build: nothing else under `interceptor/` names a
/// routing type, but its enforcer's resolver lived HERE, so `pub mod
/// interceptor` had to be `routing-peer`-gated. A forwarder is a CONSUMER of
/// that seam, so importing from it adds no edge — the old direction pointed from
/// the seam INTO one of its consumers.
pub(crate) use crate::interceptor::keyexpr::{
    declare_queryable_wireexpr, declare_subscriber_wireexpr, resolve_governed_keyexpr,
};
