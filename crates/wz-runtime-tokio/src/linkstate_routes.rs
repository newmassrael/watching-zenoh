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
//! - the helpers the forwarder reads per message: the interceptor drop charge, the interest
//!   replies of a CURRENT dump, and the peer identity readers.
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

use wz_session_core::network_message::NetworkMessage;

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
use wz_routing_graph::Zid;

use crate::interceptor::{InterceptorFlow, InterceptorKind};
use wz_router_core::face_io::FaceIo;

pub(crate) use wz_router_core::linkstate_routes::*;

/// The routing identity of the peer of `face`: the zid its handshake named, through the one
/// session-to-routing conversion every reader of it goes through
/// ([`crate::peer_identity::zid_of_wire`]).
pub(crate) fn peer_zid_routing<F: FaceIo>(face: &F) -> Option<Zid> {
    crate::peer_identity::zid_of_wire(face.peer_zid())
}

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

/// R2371 (`transport-stats`) — charge ONE interceptor drop to the face's own
/// session counters, on the counter upstream puts that reason on.
///
/// # The mapping is upstream's, and it is not onto
///
/// `commons/zenoh-stats/src/stats.rs` @ `ReasonLabel::Downsampling` is the whole
/// set of interceptor reasons upstream counts: downsampling (messages) and
/// low-pass (messages AND bytes). An ACL denial has no counter there, so
/// [`InterceptorKind::AccessControl`] charges nothing here. That asymmetry is
/// deliberate — inventing a `wz_acl_dropped` counter would export a number no
/// zenoh dashboard reads, and folding an ACL denial into the downsampler's
/// counter would make a rate-limit graph move on a policy change. The forwarder's
/// own `interceptor_dropped` witness still counts every drop including this one,
/// which is where an ACL denial remains visible.
///
/// # Why the message is re-classified here
///
/// The byte figure `low_pass_dropped_bytes` wants is the PAYLOAD size, which is
/// exactly what [`wz_session_core::network_message::stats_class`] already
/// derives for the network counters. Deriving it once, in one place, is what
/// keeps a dropped Put's bytes measured the same way as a delivered Put's.
#[cfg(feature = "transport-stats")]
pub(crate) fn charge_interceptor_drop<F: FaceIo>(
    face: &F,
    msg: &NetworkMessage,
    kind: InterceptorKind,
    flow: InterceptorFlow,
) {
    use wz_session_core::stats::StatDrop;
    let reason = match kind {
        InterceptorKind::Downsampling => StatDrop::Downsampling,
        InterceptorKind::LowPass => StatDrop::LowPass,
        // No upstream counter; see this function's docs. The QoS overwrite drops nothing, so
        // no verdict names it; it is here because the match is exhaustive.
        InterceptorKind::AccessControl | InterceptorKind::QosOverwrite => return,
    };
    // The peer's alias space is not reachable from here either (the face table
    // holds it, but a dropped message's SPACE moves no counter this function
    // charges — only the kind and the byte count do), so the resolver is empty
    // for the same stated reason the RX walk's is.
    let class = wz_session_core::network_message::stats_class(msg, |_id| None);
    let pl_bytes = class.payload.map_or(0, |p| p.pl_bytes);
    match flow {
        InterceptorFlow::Ingress => face.transport_stats().inc_rx_drop(reason, 1, pl_bytes),
        InterceptorFlow::Egress => face.transport_stats().inc_tx_drop(reason, 1, pl_bytes),
    }
}

/// The `transport-stats`-off twin: an interceptor drop still moves the
/// forwarder's own witness, and nothing else. Kept as a real function rather
/// than a `cfg` at each of the two call sites so the two flows cannot drift.
#[cfg(not(feature = "transport-stats"))]
pub(crate) fn charge_interceptor_drop<F: FaceIo>(
    _face: &F,
    _msg: &NetworkMessage,
    _kind: InterceptorKind,
    _flow: InterceptorFlow,
) {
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
