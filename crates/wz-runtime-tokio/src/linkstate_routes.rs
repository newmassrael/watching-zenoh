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
//! - the read-only handle to a graph (`NetHandle`, `LinkstateNetView`);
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
use std::sync::Arc;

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

/// A read-only, `Rc`-backed handle to a link-state graph, exposing ONLY the
/// adminspace render seam (§5.23 `adminspace-router-linkstate`): the GraphViz
/// DOT and the `route_successors` enumeration, each zid rendered to the zenoh
/// `ZenohId` Display hex an admin client expects. Handed to an admin-queryable
/// handler so it renders LIVE per GET (no per-tick snapshot buffer) WITHOUT
/// leaking a `borrow_mut` handle that could mutate routing state.
///
/// Public as `router_forward::LinkstateNetView`, the one path a host names it by, beside the
/// forwarder methods that hand it out (`routers_net_view`, `peers_net_view`); it is defined
/// here, with the graph handle it reads through, and this module is crate-private.
///
/// Gated on `adminspace-router-linkstate` because that is what the seam IS —
/// the render half of the admin linkstate legs, with no other consumer. Left
/// ungated it goes dead in every build serving no adminspace, and
/// `pub(crate) fn new` then trips `-D dead-code`; the diagnostic axis found
/// exactly that while probing an unrelated feature. Making the constructor
/// `pub` would also have silenced it — `pub` items draw no dead-code warning —
/// and that is the wrong repair twice: it hides the fact, and it lets a
/// consumer mint a view over a graph it obtained some other way.
#[cfg(feature = "adminspace-router-linkstate")]
pub struct LinkstateNetView<N = Arc<dyn NetHandle + Send + Sync>>(N);

/// A topology graph, read through whatever holds it: a single-task `Rc<RefCell<_>>`, a
/// lock, or the router's tables, where the graph is a field of a hat and a handle names the
/// region. What a view or a node-locator reads a graph through, so that neither knows how it is
/// held. The method takes a closure and not a guard because a guard would have to name the
/// holder's lock type.
///
/// Declared `pub` in a crate-private module: it is in the signature of public items
/// (`LinkstateNetView`'s default parameter, `session_lifecycle_open::LinkstateOpener::new`), and
/// the private-interface check reads a trait's declared visibility. Nothing outside the crate
/// names it.
///
/// Gated as `read_net` is, on the two readers of a graph through a handle: the admin graph view
/// and the lifecycle open's node locators. A build with neither holds no handle.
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
pub trait NetHandle {
    /// Run `f` over the graph, holding it for as long as `f` runs.
    fn with_net(&self, f: &mut dyn FnMut(&LinkstateNetwork));
}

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
impl NetHandle for std::cell::RefCell<LinkstateNetwork> {
    fn with_net(&self, f: &mut dyn FnMut(&LinkstateNetwork)) {
        f(&self.borrow())
    }
}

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
impl<T: NetHandle + ?Sized> NetHandle for std::rc::Rc<T> {
    fn with_net(&self, f: &mut dyn FnMut(&LinkstateNetwork)) {
        (**self).with_net(f)
    }
}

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
impl<T: NetHandle + ?Sized> NetHandle for Arc<T> {
    fn with_net(&self, f: &mut dyn FnMut(&LinkstateNetwork)) {
        (**self).with_net(f)
    }
}

/// `f` over the graph `net` holds, answering what `f` answers.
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
pub(crate) fn read_net<R>(
    net: &(impl NetHandle + ?Sized),
    f: impl FnOnce(&LinkstateNetwork) -> R,
) -> R {
    let mut f = Some(f);
    let mut out = None;
    net.with_net(&mut |graph| {
        if let Some(f) = f.take() {
            out = Some(f(graph));
        }
    });
    out.expect("a graph handle runs the closure it is given")
}

#[cfg(feature = "adminspace-router-linkstate")]
impl<N: NetHandle> LinkstateNetView<N> {
    /// Wrap a shared graph in the render seam. `pub(crate)` rather than `pub`:
    /// the handle is a VIEW a forwarder hands out, never something a consumer
    /// mints over a graph it obtained some other way — which is the property
    /// that keeps the write lock from escaping.
    ///
    /// How the graph is held is the forwarder's: the router's is a [`NetHandle`] over its tables
    /// (the default).
    pub(crate) fn new(net: N) -> Self {
        Self(net)
    }

    /// The graph as GraphViz DOT with zenoh-hex node labels — the wz mirror of
    /// zenoh `info(..)` = `net.dot()` (`net/runtime/adminspace.rs:753,773`). The
    /// zid formatter is injected because `dot_with` (in the lower `wz-routing-
    /// graph` crate) cannot reach the `zid_to_zenoh_hex` SSOT itself.
    pub fn dot(&self) -> String {
        read_net(&self.0, |net| {
            net.dot_with(|z| wz_session_core::zid_hex::zid_to_zenoh_hex(z.as_slice()))
        })
    }

    /// Every `(source, destination, successor)` triple, each zid in zenoh-hex —
    /// the wz mirror of zenoh `route_successors()` (`net/protocol/network.rs:
    /// 1187`). Rendered from THIS net (the router adminspace uses `routers_net`
    /// for the `route/successor` legs, zenoh
    /// `zenoh/src/net/routing/hat/router/mod.rs` @ `fn route_successors`).
    pub fn route_successors_hex(&self) -> Vec<(String, String, String)> {
        read_net(&self.0, |net| {
            net.route_successors()
                .into_iter()
                .map(|(s, d, h)| {
                    (
                        wz_session_core::zid_hex::zid_to_zenoh_hex(s.as_slice()),
                        wz_session_core::zid_hex::zid_to_zenoh_hex(d.as_slice()),
                        wz_session_core::zid_hex::zid_to_zenoh_hex(h.as_slice()),
                    )
                })
                .collect()
        })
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
