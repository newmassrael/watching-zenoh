// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The link-state route cores a region-hat forwarder is built from: the pure ROUTE CORES over one
//! link-state net and its interest tables (the source resolution, the data route and the client
//! leg of it, the query route and its target selection, the re-forward and the originate cores,
//! the tree re-advertise), which take the net and the tables as arguments and answer a route, so
//! that a hat of any region computes with them what a mesh node computes; and the SYNTHESIS of the
//! messages a reaped or drained query owes its querier.
//!
//! Each route memo they serve from is a [`RouteCache`] over the engine's locks (`L`). What reads a
//! face or the engine's own state (the graph handles, the interceptor drop charge, the peer
//! identity readers) stays with the engine that holds the forwarder.

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use sce_forge_runtime::codec::CodecError;
use wz_routing_graph::{LinkId, LinkstateNetwork, WhatAmI, Zid};
use wz_session_core::declare_routing_context::set_declare_source;
use wz_session_core::keyexpr_canon::keyexpr_includes_as_canon;
use wz_session_core::keyexpr_match::keyexpr_intersects;
use wz_session_core::lent_control::LentDeclaration;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::plane_lock::RwLockFamily;
use wz_session_core::queryable_info::QueryableInfo;
use wz_session_core::routed_push::RoutedPush;
use wz_session_core::transport_profile::owned::DeclareOwned;

use crate::client_store::{ClientStore, Held};
use crate::face::{zid_of_wire, FaceId};
use crate::face_io::FaceIo;
use crate::key_tree::{HeldKey, KeyTree};
use crate::linkstate_interest::LinkstatepeerInterest;
use crate::linkstate_pending::{ExpiredQuery, QueryReturn};
use crate::route_cache::{RouteCache, RouteInputs};

/// Resolve a sourced message's routing-context `node_id` against `net` to the
/// (source zid, this node's out-psid for it) pair — the SSOT for
/// `RouterForwarder`'s per-tier resolution (R311y109).
/// The resolution reads ONLY the net (no faces / interest tables), so it is a
/// free fn over `&LinkstateNetwork` rather than a method.
/// `node_id == 0` means the inbound neighbour itself originated it; a non-zero id
/// is the source's psid in the inbound link's space. Returns `None` to DROP: an
/// unknown source (no inbound zid / no link / unmapped psid), the source
/// resolving to SELF (a looped-back message — self's local psid 0 is the
/// self-originated sentinel), or a local psid past the u16 routing-context range.
pub fn resolve_source_in(
    net: &LinkstateNetwork,
    inbound_zid: Option<Zid>,
    inbound_link: Option<LinkId>,
    node_id: u16,
) -> Option<(Zid, u16)> {
    let source_zid = resolve_source_zid_in(net, inbound_zid, inbound_link, node_id)?;
    let out_node_id = u16::try_from(net.local_psid_of(&source_zid)?).ok()?;
    Some((source_zid, out_node_id))
}

/// R2893 (open-debt item 751, rule 8d) — the SOURCE half of
/// [`resolve_source_in`] alone: who originated a message, which the pin reads
/// off the inbound link without consulting its graph
/// (`zenoh/src/net/routing/hat/peer/mod.rs` @ `fn remote_node_id_to_zid`).
/// The psid [`resolve_source_in`] adds is what self stamps when it RELAYS
/// the message, and a single-hop gossip `Network` holds no node for a
/// neighbour until that neighbour announces itself, so asking for both would
/// drop a peer's first declaration in a region that never relays it anyway.
pub fn resolve_source_zid_in(
    net: &LinkstateNetwork,
    inbound_zid: Option<Zid>,
    inbound_link: Option<LinkId>,
    node_id: u16,
) -> Option<Zid> {
    let source_zid: Zid = match node_id {
        0 => inbound_zid?,
        nid => match inbound_link
            .and_then(|l| net.get_link(l))
            .and_then(|l| l.get_zid(nid as u64))
        {
            Some(zid) => *zid,
            // The message names a source psid the inbound link never mapped
            // (an out-of-order flood, or a link that dropped the mapping): the
            // message is dropped. Surface it (E2) so a non-forwarding route is
            // diagnosable.
            None => {
                wz_session_core::diag_debug!(
                    "dropping a sourced message: unresolvable source psid {nid} \
                     on the inbound link"
                );
                return None;
            }
        },
    };
    if source_zid == *net.self_zid() {
        return None;
    }
    Some(source_zid)
}

/// R2908 — the data-route cache of one (graph, subscription table) pair: per
/// keyexpr and source, this node's tree children toward the remote
/// subscribers. Each hat keeps one per mesh it routes over.
pub type DataRoutes<L> = RouteCache<Arc<[Zid]>, Zid, L>;

/// A data forward: the carrier to send and the tree children to send it to,
/// the second a route [`DataRoutes`] may be serving.
pub type DataForward<C> = (C, Arc<[Zid]>);

/// R2910 — a route cache together with the node's test of whether a keyexpr
/// names a routing resource: what every cached route is asked through.
///
/// Upstream keeps ONE resource tree per node, and every hat's route cache
/// hangs off it, so a keyexpr declared in any region is a resource for every
/// hat (`zenoh/src/net/routing/dispatcher/resource.rs` @
/// `pub(crate) hats: RegionMap<HatResourceContext>,`).
/// R2908 asked each table alone, which a router measured wrong at once: a
/// keyexpr only the peer mesh declared was recomputed on every query in the
/// router mesh. So the test is the FORWARDER's, over all of its tables, and a
/// cache cannot be reached without it.
#[derive(Clone, Copy)]
pub struct Cached<'a, R> {
    /// The cache routes are served from and kept in.
    pub routes: &'a R,
    /// Whether a keyexpr is declared anywhere on this node.
    pub names_a_resource: &'a dyn Fn(&str) -> bool,
}

/// R2908 — the data route from `source` for `keyexpr`: this node's children
/// on `source`'s tree toward every REMOTE subscriber (self is the local sink,
/// never a mesh target), served from the cache while neither table changed
/// (upstream's `get_hat_data_route`,
/// `zenoh/src/net/routing/dispatcher/pubsub.rs` @ `fn get_hat_data_route(`).
///
/// `keys` is the tree the table stands on. A route is kept when the expression is a resource:
/// `wire` (the message named it by a declared id) or the node's own test. Anything else is
/// computed and not kept.
fn data_route<L: RwLockFamily>(
    net: &LinkstateNetwork,
    subs: &LinkstatepeerInterest<()>,
    keys: &KeyTree,
    cached: Cached<'_, DataRoutes<L>>,
    source: &Zid,
    keyexpr: &str,
    wire: bool,
) -> Arc<[Zid]> {
    let inputs = mesh_inputs(net, subs);
    let resource = || wire || (cached.names_a_resource)(keyexpr);
    cached
        .routes
        .get_or_compute(inputs, source, keyexpr, resource, || {
            let interested = subs.on(keys).interested_remote(keyexpr, net.self_zid());
            net.directions_toward(source, &interested).into()
        })
}

/// R2909 — the CLIENT faces a node holds, each with its subscribers by decl
/// id: the leaf-face store every broker hat keeps. Versioned for the reason the
/// mesh tables are, the client leg of a data route is cached against it, and
/// indexed and change-logged so that a change retires only the routes its key
/// reaches (see [`crate::client_store`]).
pub use crate::client_store::ClientSubStore;

/// R2909 — the client-leg route cache of one [`ClientSubStore`]: per keyexpr,
/// the client faces subscribing to it. Keyed by `()` rather than a source,
/// because every source reaches the same leaf faces; the inbound face is
/// excluded at send time, as upstream excludes the source face when it walks
/// a route rather than when it computes one.
///
/// A route names each face as `F`: by its id, or by what the router holds of
/// the face while it is up, as upstream's route holds each face's state
/// (`zenoh/src/net/routing/dispatcher/resource.rs` @ `pub(crate) dst_face: Arc<FaceState>,`).
pub type ClientRoutes<F, L> = RouteCache<Arc<[F]>, (), L>;

/// R2909 — the client leg of the data route for `keyexpr`: every held client
/// face with a subscriber whose keyexpr intersects it, in face order, served
/// from `routes` while the store is unchanged. `keys` is the tree the store stands on. Upstream computes the client
/// faces into the same route as the mesh directions
/// (`zenoh/src/net/routing/hat/router/pubsub.rs` @ `fn insert_faces_for_subs`
/// reads the resource's `session_ctxs`); wz keeps them as a second route
/// because they are sent a differently stamped carrier (source 0).
///
/// `held` gives the route's entry for a face of the store, read from the
/// tables the store belongs to; a face it gives nothing for is left out of the
/// route. `wire` and the resource test as `data_route` takes them.
pub fn client_route<F: Clone, L: RwLockFamily>(
    store: &ClientSubStore,
    keys: &KeyTree,
    cached: Cached<'_, ClientRoutes<F, L>>,
    keyexpr: &str,
    wire: bool,
    held: impl FnMut(FaceId) -> Option<F>,
) -> Arc<[F]> {
    // A store holding no client has no client leg; a router keeps one per
    // leaf region, most of them empty, and none of those is worth a route.
    if store.is_empty() {
        return Arc::from([]);
    }
    let resource = || wire || (cached.names_a_resource)(keyexpr);
    cached
        .routes
        .get_or_compute(client_inputs(store), &(), keyexpr, resource, || {
            store
                .on(keys)
                .faces_intersecting(keyexpr)
                .into_iter()
                .filter_map(held)
                .collect()
        })
}

/// The inputs of a mesh leg's routes: the graph and the hat's declaration table of the plane.
fn mesh_inputs<V>(net: &LinkstateNetwork, table: &LinkstatepeerInterest<V>) -> RouteInputs {
    RouteInputs {
        net: net.route_version(),
        table: table.version(),
    }
}

/// The inputs of a client leg's routes: the store alone, as no graph enters them.
pub fn client_inputs<V: Held>(store: &ClientStore<V>) -> RouteInputs {
    RouteInputs {
        net: 0,
        table: store.version(),
    }
}

/// Give a version of the tables the memo of a mesh leg, of the data plane or the query plane:
/// the one it shares with the version before while `net` and `table` are unchanged, and an empty
/// one once either moved ([`RouteCache::bring_to`]). Called by the writer before it publishes.
pub fn bring_mesh_routes<T: Clone, V, L: RwLockFamily>(
    routes: &mut Arc<RouteCache<T, Zid, L>>,
    net: &LinkstateNetwork,
    table: &LinkstatepeerInterest<V>,
) {
    RouteCache::bring_to(routes, mesh_inputs(net, table));
}

/// Give a version of the tables the memo of a client leg, of the data plane or the query plane
/// ([`RouteCache::bring_to_retiring`]): a change of the store leaves out the routes of the keys it
/// intersects and keeps the rest, instead of every route in the memo, so a client that joins or
/// leaves costs the keys it declares, not the keys in use. A query route is reached as a data
/// route is: a queryable's key can make a client a candidate, or complete, only for a query whose
/// keyexpr it intersects. The memos of the client legs are indexed, so the routes a changed key
/// may meet are found by the index and each is then asked the exact question, of the changed key
/// and the route's keyexpr, both as text (`docs/router-table-snapshots.md`, section 6.9).
/// Called by the writer before it publishes.
pub fn bring_client_routes<T: Clone, V: Held, L: RwLockFamily>(
    routes: &mut Arc<RouteCache<T, (), L>>,
    store: &ClientStore<V>,
) {
    RouteCache::bring_to_retiring(
        routes,
        client_inputs(store),
        |since, visit| store.changed_since(since, visit),
        keyexpr_intersects,
    );
}

/// R2911 — the CLIENT faces a node holds, each with its queryables by decl id
/// and the `QueryableInfo` each declared: the query twin of [`ClientSubStore`],
/// the same store with the info held beside each id (see [`crate::client_store`]).
pub use crate::client_store::ClientQablStore;

/// R2911 — one client face that can answer a query: the leaf twin of
/// [`QueryCandidate`]. A client is directly attached, so there is no hop and
/// its distance is the pin's constant 1
/// (`zenoh/src/net/routing/hat/router/queries.rs` @ `fn compute_query_route`,
/// block 3); what varies is whether it is complete for the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientQueryable {
    /// The client face.
    pub face: FaceId,
    /// Some queryable of the face is declared complete AND its keyexpr
    /// includes the whole queried keyexpr.
    pub complete: bool,
}

/// R2911 — the client-leg query-route cache of one [`ClientQablStore`], per
/// keyexpr, keyed by `()` for the reason [`ClientRoutes`] is.
pub type ClientQueryRoutes<L> = RouteCache<Arc<[ClientQueryable]>, (), L>;

/// R2911 — the client faces able to answer a query for `keyexpr`: every held
/// client with a queryable intersecting it, in face order, served while the
/// store is unchanged. The querier's own face and the query target are
/// applied by the caller, as upstream applies both to a cached route per
/// query. `wire` and the resource test as `data_route` takes them.
pub fn client_query_route<L: RwLockFamily>(
    store: &ClientQablStore,
    keys: &KeyTree,
    cached: Cached<'_, ClientQueryRoutes<L>>,
    keyexpr: &str,
    wire: bool,
) -> Arc<[ClientQueryable]> {
    if store.is_empty() {
        return Arc::from([]);
    }
    let resource = || wire || (cached.names_a_resource)(keyexpr);
    cached
        .routes
        .get_or_compute(client_inputs(store), &(), keyexpr, resource, || {
            // The keys the query meets, from the store's index; a face is complete for the query
            // when one of its complete queryables is on a key that includes the whole of it, read on
            // the key's canon form: a declaration is held as it came (`router-declared-key`).
            let mut faces: BTreeMap<FaceId, bool> = BTreeMap::new();
            for (key, holders) in store.on(keys).keys_intersecting(keyexpr) {
                let includes = keyexpr_includes_as_canon(key, keyexpr);
                for (face, info) in holders.declarations() {
                    *faces.entry(face).or_default() |= includes && info.complete;
                }
            }
            faces
                .into_iter()
                .map(|(face, complete)| ClientQueryable { face, complete })
                .collect()
        })
}

/// `stamp`, told to the log when it failed. A forwarder's stamp fails on a chain at
/// its bound with no room for the entry, and the edit has by then taken the chain
/// out of the message, so the message goes no further on this path: it must not go
/// on unstamped, and its encode refused it before the bound was a type. `what` names
/// the message in the log.
pub fn stamped(stamp: Result<(), CodecError>, what: &str) -> Result<(), CodecError> {
    if let Err(err) = &stamp {
        wz_session_core::diag_debug!(
            "forward: DROP {what}, its extension chain has no room: {err:?}"
        );
    }
    stamp
}

/// Compute the data-`Push` re-forward for ONE link-state mesh: given the tier's
/// `net` + subscription `subs` and a Push already resolved against the inbound
/// link's alias table (`keyexpr`), return the re-stamped carrier + the
/// interested tree children to fan it out to — or `None` to DROP. The pure route
/// CORE of `RouterForwarder`'s per-tier data route (each
/// of its nets), so the loop-freedom bound (the hop-limit) + the literal normalize
/// live in ONE place (R311y112).
///
/// Reads ONLY `net` + `subs` — no faces, no fan-out: the caller resolves the
/// inbound face in its own borrow and fans the returned `(carrier, children)` out
/// through its tier-appropriate seam, exactly as [`resolve_source_in`] splits the
/// net-only resolution from the face-owning caller. Drops (→ `None`) on an
/// unresolvable source, a keyexpr no remote peer subscribes to (the self-excluded
/// [`PeerInterest::interested_remote`](crate::linkstate_interest::PeerInterest::interested_remote) view — the self-bubble is the
/// local sink, never a data forward target), an empty tree direction, an
/// exhausted hop budget (`hop <= 1`), or a carrier `carried` does not make.
///
/// The route is computed on `push` as it arrived; the carrier is what `carried`
/// makes of the source this node names for the Push's origin and the hops left
/// ([`Rewrite::transit`](wz_session_core::encoded_push::Rewrite::transit)): the
/// keyexpr NORMALIZED to a literal (a downstream child does not share this
/// inbound link's alias table, so an aliased id would be unresolvable there; wz
/// keeps no outbound alias table, so it always emits id == 0). It is asked only
/// once the children are known and the budget allows a hop, and `None` from it
/// drops the Push. That is where the forward-path stamp is taken
/// (`ForwardStamp`), which must not be taken
/// for a Push routed nowhere.
#[allow(clippy::too_many_arguments)]
pub fn compute_push_forward<C, L: RwLockFamily>(
    net: &LinkstateNetwork,
    subs: &LinkstatepeerInterest<()>,
    keys: &KeyTree,
    cached: Cached<'_, DataRoutes<L>>,
    inbound_zid: Option<Zid>,
    inbound_link: Option<LinkId>,
    push: RoutedPush<'_, '_>,
    keyexpr: &str,
    carried: impl FnOnce(wz_session_core::encoded_push::Rewrite) -> Option<C>,
) -> Option<DataForward<C>> {
    // The source and the hop budget, read in one walk of the chain.
    let (source, hop) = push.source_and_hoplimit();
    // Resolve the source (tree root) + this node's psid for it — the same seam a
    // sourced Declare uses; both flood along the source's tree.
    let (source_zid, out_node_id) = resolve_source_in(net, inbound_zid, inbound_link, source)?;
    // R2908 — the route from this source, served from the cache while neither
    // table it reads has changed (upstream's `get_data_route`).
    let wire = push.names_a_declaration();
    let children = data_route(net, subs, keys, cached, &source_zid, keyexpr, wire);
    if children.is_empty() {
        return None;
    }
    // Hop-limit (c3c-3 D1): a Push that has exhausted its forward budget is NOT
    // re-forwarded — the by-construction transient-convergence loop bound. Absent
    // = an un-stamped Push from a non-stamping origin; treat it as a fresh budget
    // (this node's node_count). `hop <= 1` = the last unit arrived here: the node
    // still received + locally delivered the data, it just stops the onward flood.
    let budget = net.node_count() as u16;
    let hop = hop.unwrap_or(budget);
    if hop <= 1 {
        return None;
    }
    // Re-stamp the source psid + decrement the budget, and normalize the keyexpr.
    let carrier = carried(wz_session_core::encoded_push::Rewrite::transit(
        out_node_id,
        hop.saturating_sub(1),
    ))?;
    Some((carrier, children))
}

/// Compute the self-ORIGINATED data-`Push` forward for ONE link-state mesh:
/// treat SELF as the tree root (a node PUBLISHING its own data — or, for the
/// router, a leaf CLIENT's data re-injected as self-sourced) and return the
/// self-sourced carrier + the interested tree children to fan it out to, or
/// `Ok(None)` to send nowhere. The ORIGINATE twin of [`compute_push_forward`]
/// (the transit RE-forward core): there the source is a resolved REMOTE node and
/// the hop budget is DECREMENTED; here the source is SELF (`node_id 0` —
/// `set_push_source(_, 0)` REMOVES the ext, zenoh's omit-on-DEFAULT) with a
/// FRESH budget (`node_count`). Genuinely distinct route semantics (originate vs
/// re-forward), kept as TWO cores.
///
/// Used by `RouterForwarder`'s cross-mesh bridge and
/// client->mesh re-injection, whose carrier is the RECEIVED sample relayed as it
/// came (encoding/attachment/timestamp/qos survive), so the two drift-prone
/// invariants (the `node_count` loop budget + the `node_id 0` self-stamp) live in
/// ONE place, not a per-caller copy (R311y112 core-extract discipline). Reads
/// ONLY `net` + `subs` (no faces, no fan-out): the caller fans the returned
/// `(carrier, children)` through its own tier-appropriate egress seam. Drops (→
/// `Ok(None)`) on a keyexpr no remote peer subscribes to (the self-excluded
/// [`PeerInterest::interested_remote`](crate::linkstate_interest::PeerInterest::interested_remote) view — the self-bubble is the
/// local sink, never a data forward target) or an empty tree direction; a `build`
/// codec failure propagates as `Err`.
///
/// `build` is handed the self-sourced stamps ([`Rewrite::originated`](wz_session_core::encoded_push::Rewrite::originated):
/// no source, a fresh budget of `node_count` hops) and makes the carrier of them.
/// It is called only once the route has a destination, and `Ok(None)` from
/// it is a Push the node does not send (the forward-path stamp's drop verdict,
/// `ForwardStamp`, which is taken there and
/// must not be taken for a Push routed nowhere): this returns `Ok(None)` too.
///
/// R2901 (open-debt item 828) — unless `to_gateways`: then a keyexpr no remote
/// peer subscribes to still yields the carrier, with an empty child set,
/// because the caller owes it to its gateway faces whatever the subscription
/// table says. The router passes `false` and keeps the contract above unchanged.
#[allow(clippy::too_many_arguments)]
pub fn compute_self_publish_forward<C, L: RwLockFamily>(
    net: &LinkstateNetwork,
    subs: &LinkstatepeerInterest<()>,
    keys: &KeyTree,
    cached: Cached<'_, DataRoutes<L>>,
    keyexpr: &str,
    wire: bool,
    to_gateways: bool,
    build: impl FnOnce(wz_session_core::encoded_push::Rewrite) -> Result<Option<C>, CodecError>,
) -> Result<Option<DataForward<C>>, CodecError> {
    let self_zid = *net.self_zid();
    // R2236 (open-debt item 588) found that a gossip subsystem's edgeless graph
    // gave every self-originated Push zero directions, and answered it HERE.
    // R2811 moved that answer into the graph (`LinkstateNetwork::next_hop`),
    // because the query plane asked the same graph and kept the defect: in
    // gossip mode a direct neighbour is self's own next hop, so this is now the
    // one call for both modes.
    // R2908 — self is the source here, so this is the transit route's cache
    // keyed at self's own zid.
    let children = data_route(net, subs, keys, cached, &self_zid, keyexpr, wire);
    if children.is_empty() && !to_gateways {
        return Ok(None);
    }
    // Self-originated: node_id 0 removes the ext_nodeid, so a downstream hop
    // resolves the source to THIS node (its inbound neighbour) and floods along
    // self's tree. Fresh hop budget = node_count (the by-construction
    // transient-loop bound), the same stamp `compute_push_forward` decrements.
    let Some(carrier) = build(wz_session_core::encoded_push::Rewrite::originated(
        net.node_count() as u16,
    ))?
    else {
        return Ok(None);
    };
    Ok(Some((carrier, children)))
}

/// Synthesize the querier-ward TIMEOUT messages for a reaped pending sweep —
/// the shared per-branch core a forwarder's `reap_timed_out_queries` calls
/// with its own single-target send seam, so the zenoh `QueryCleanup::run`
/// semantics (`dispatcher/queries.rs:305-349`) live ONCE: an `Err("Timeout")`
/// reply per reaped BRANCH (zenoh runs one cleanup task per branch, each
/// sending an Err; a build error skips the Err — the final is the load-bearing
/// part) and the closing `ResponseFinal` only for a `last` branch (the fan's
/// last-out gate, zenoh `finalize_pending_query`'s `Arc::into_inner`). Both
/// carry the recorded upstream rid toward the recorded inbound face.
///
/// Multi-hop note: an intermediate wz relay PASSES the empty-keyexpr Err
/// through unresolved (`forward_response`'s `wireexpr_is_empty` arm, matching
/// zenoh `route_send_response`'s no-resolution forward), so the explicit Err
/// reaches the querier across relays, as does the final.
pub fn synthesize_expired_query_returns(
    reaped: &[ExpiredQuery],
    zid_of: impl Fn(FaceId) -> Option<Zid>,
    mut send: impl FnMut(FaceId, NetworkMessage),
) {
    for eq in reaped {
        // R2906 — the timeout Err goes back through the SAME relay step as any
        // answerer's reply, as upstream's `QueryCleanup::run` hands its Err to
        // `route_send_response`: the step is what stamps the querier's rid and
        // QoS, so the Err is built at the branch's own qid and relayed.
        // R2912 — naming the face that never answered as its responder, as
        // upstream does. Upstream sends no Err at all once that face is gone
        // (`if let Some(mut face) = self.face.upgrade()`); a departed face's
        // branches are drained at its deregister, so an unnamed face here is
        // that same case and gets no Err, while a LAST branch still closes the
        // querier below rather than leaving it waiting.
        let err_msg = zid_of(eq.out_face).and_then(|zid| {
            wz_session_core::response_build::build_response_timeout_err(eq.qid, zid.as_ref())
                .and_then(|err| {
                    wz_session_core::response_build::relay_response(
                        &err, eq.to.rid, eq.to.qos, None,
                    )
                })
                .ok()
        });
        if let Some(err_msg) = err_msg {
            send(eq.to.face, NetworkMessage::Response(Box::new(err_msg)));
        }
        if !eq.last {
            continue;
        }
        let final_msg =
            wz_session_core::response_final_build::build_response_final(eq.to.rid, eq.to.qos);
        send(eq.to.face, NetworkMessage::ResponseFinal(final_msg));
    }
}

/// Synthesize the closing `ResponseFinal` for each fan a face-down DRAINED —
/// the shared core a forwarder's `deregister` calls after
/// [`PendingQueries::remove_face`](crate::linkstate_pending::PendingQueries::remove_face),
/// so the zenoh `finalize_pending_queries` semantics (face teardown drains
/// through the last-out gate, FINAL only — no Err) live ONCE. A drained fan whose
/// querier IS the `departed` face has nobody left to notify (skipped); the others
/// get the final that terminates their `get()` instead of waiting out their own
/// timeout.
pub fn synthesize_drained_fan_finals(
    drained: &[QueryReturn],
    departed: FaceId,
    mut send: impl FnMut(FaceId, NetworkMessage),
) {
    for to in drained {
        if to.face == departed {
            continue;
        }
        let final_msg = wz_session_core::response_final_build::build_response_final(to.rid, to.qos);
        send(to.face, NetworkMessage::ResponseFinal(final_msg));
    }
}

/// R2910 — one mesh queryable a query from some source can reach: the
/// neighbour on the source's tree toward it, its graph distance from THIS node
/// (`None` when unreachable by distance), and whether it is complete for the
/// queried keyexpr. The wz form of upstream's `QueryTargetQabl`
/// (`zenoh/src/net/routing/dispatcher/resource.rs` @ `pub(crate) struct QueryTargetQabl {`),
/// narrowed to what a mesh leg needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QueryCandidate {
    /// The queryable's node.
    pub peer: Zid,
    /// The next hop toward it on the source's tree.
    pub hop: Zid,
    /// Its graph distance from this node.
    pub distance: Option<f64>,
    /// Declared complete AND its declaration includes the whole queried keyexpr.
    pub complete: bool,
}

/// R2910 — the query-route cache of one (graph, queryable table) pair: per
/// keyexpr and source, the [`QueryCandidate`]s, in peer order. The target is
/// applied per query to what this serves, as upstream caches a
/// `QueryTargetQablSet` and runs `compute_final_route` on it each time.
pub type QueryRoutes<L> = RouteCache<Arc<[QueryCandidate]>, Zid, L>;

/// R2910 — the mesh queryables a query from `source` for `keyexpr` can reach,
/// served from `routes` while neither table changed (upstream's
/// `zenoh/src/net/routing/dispatcher/queries.rs` @ `fn get_query_route(`).
/// Self is excluded (its own queryables answer through the local path), and a
/// peer with no next hop on the source's tree is left out, as
/// `directions_toward` left it out. `wire` and the resource test as
/// `data_route` takes them.
pub fn query_candidates<L: RwLockFamily>(
    net: &LinkstateNetwork,
    qabls: &LinkstatepeerInterest<QueryableInfo>,
    keys: &KeyTree,
    cached: Cached<'_, QueryRoutes<L>>,
    source: &Zid,
    keyexpr: &str,
    wire: bool,
) -> Arc<[QueryCandidate]> {
    let inputs = mesh_inputs(net, qabls);
    let resource = || wire || (cached.names_a_resource)(keyexpr);
    cached
        .routes
        .get_or_compute(inputs, source, keyexpr, resource, || {
            let self_zid = net.self_zid();
            let mut complete: BTreeSet<Zid> = BTreeSet::new();
            let qabls = qabls.on(keys);
            for (decl, peer, info) in qabls.matching_entries(keyexpr, Some(self_zid)) {
                if info.complete && keyexpr_includes_as_canon(decl, keyexpr) {
                    complete.insert(peer);
                }
            }
            let mut peers = qabls.interested_remote(keyexpr, self_zid);
            peers.sort_unstable();
            peers
                .into_iter()
                .filter_map(|peer| {
                    Some(QueryCandidate {
                        peer,
                        hop: net.next_hop(source, &peer)?,
                        distance: net.distance_to(&peer),
                        complete: complete.contains(&peer),
                    })
                })
                .collect()
        })
}

/// zenoh `QueryTarget::BestMatching` (`dispatcher/queries.rs:243-266`): pick the
/// SINGLE nearest COMPLETE queryable for `keyexpr` and return `(graph distance,
/// tree direction)` — the next-hop neighbour toward it in the SOURCE's tree PLUS
/// the self-relative graph distance used to rank it — or `None` when no complete
/// queryable matches (the caller then falls back to `QueryTarget::All`).
/// "Nearest" is the GRAPH distance from THIS node to the queryable peer (zenoh's
/// `insert_target_for_qabls` reads `net.distances[qabl_idx]`, `queries.rs:1107`,
/// NOT the carried declaration distance). The inbound direction is excluded, and
/// an unreachable peer contributes nothing. A distance TIE breaks by candidate
/// order, which R2910 made the peer order of [`query_candidates`] (it was a
/// `HashMap` walk); every equal-distance complete queryable fully answers the
/// query, so only determinism rests on it.
///
/// The pin runs this once for each region's hat and merges the picks
/// (`zenoh/src/net/routing/dispatcher/queries.rs` @ `for dst in rtables.hats.regions() {`),
/// so the router calls it once for each mesh region.
pub fn select_best_matching(
    candidates: &[QueryCandidate],
    inbound_zid: Option<Zid>,
    admits: impl Fn(&Zid) -> bool,
) -> Option<(f64, Zid)> {
    candidates
        .iter()
        .filter(|c| c.complete)
        .filter_map(|c| {
            // Skip the inbound direction (no routing a Query back at its
            // source); an unreachable peer has no hop and is not a candidate.
            let hop = c.hop;
            if inbound_zid == Some(hop) {
                return None;
            }
            // R2880 (open-debt item 751, step 6) — and a direction the caller's
            // egress filter refuses, BEFORE the nearest is picked: the pin filters
            // the route and then takes its first complete queryable
            // (`zenoh/src/net/routing/dispatcher/queries.rs` @ `.resolve(tables)`),
            // so a refused nearest falls through to the next, not to nothing.
            if !admits(&hop) {
                return None;
            }
            Some((c.distance?, hop))
        })
        .min_by(|(a, _), (b, _)| a.total_cmp(b))
}

/// The distinct next hops of `candidates`, first-seen order: what
/// `directions_toward` returned for the same peers, one hop per subtree.
fn distinct_hops<'a>(candidates: impl Iterator<Item = &'a QueryCandidate>) -> Vec<Zid> {
    let mut hops: Vec<Zid> = Vec::new();
    for c in candidates {
        if !hops.contains(&c.hop) {
            hops.push(c.hop);
        }
    }
    hops
}

/// The tree directions (next-hop neighbours) toward EVERY queryable matching
/// the query — `QueryTarget::All` (`dispatcher/queries.rs:215`), and the
/// BestMatching fallback when no queryable is complete. One hop per subtree;
/// the inbound-face exclusion is the fan_out's `is_tree_forward_target`.
/// `pub(crate)` so the router composes it per-tier for its `QueryTarget::All`
/// route (C5b).
pub fn all_query_directions(candidates: &[QueryCandidate]) -> Vec<Zid> {
    distinct_hops(candidates.iter())
}

/// The tree directions toward every queryable COMPLETE for the query —
/// `QueryTarget::AllComplete` (`dispatcher/queries.rs:228`): declared complete
/// AND its declaration includes the whole queried keyexpr (zenoh's `complete
/// && qabl_info.complete`, `zenoh/src/net/routing/hat/peer/queries.rs`
/// @ `fn compute_query_route`), FANNED OUT rather than narrowed to the nearest
/// as BestMatching does. `pub(crate)` so the router composes it per-tier for
/// its `QueryTarget::AllComplete` route (C5b).
pub fn complete_query_directions(candidates: &[QueryCandidate]) -> Vec<Zid> {
    distinct_hops(candidates.iter().filter(|c| c.complete))
}

/// Re-advertise the interest in `table` to the NEW tree children a recompute
/// added, for ONE mesh — the tree-change re-flood CORE of
/// `RouterForwarder`'s per-tier tick (each of its
/// nets). BOTH the net and the flood are parameters, so the router stamps
/// `out_node_id` in the CORRECT tier's psid space (routers_net for
/// `router_subs`, linkstatepeers_net for `linkstatepeer_subs`) rather than
/// injecting a wrong-net psid, and floods via its tier-scoped fan-out (R311y112).
/// `build` mints the per-entry carrier from the literal keyexpr + value (`V = ()`
/// subs / `QueryableInfo` qabls); `flood(children, declare)` sends it to the delta
/// children. Outer over the new-children delta, inner over the declarations
/// sourced at that tree (`*src == tree_id`), each re-stamped for the source
/// (`local_psid_of(self) == 0` leaves a self-sourced declaration self-originated).
pub fn re_advertise_interest_into<V: Clone>(
    psid_of: impl Fn(&Zid) -> Option<u16>,
    pairs: Vec<(HeldKey, Zid, V)>,
    new_children: &[(Zid, Vec<Zid>)],
    build: impl Fn(&str, &V) -> Result<DeclareOwned, CodecError>,
    mut flood: impl FnMut(&[Zid], &DeclareOwned),
) {
    if new_children.is_empty() {
        return;
    }
    // `pairs` is the snapshot of the (keyexpr, source, value) entries and `psid_of` this node's
    // psid for a source: both are read by the caller, so that neither the table nor the graph is
    // held while `flood` runs.
    for (source_zid, delta_children) in new_children {
        // this node's psid for the source (the re-stamp value).
        let Some(out_node_id) = psid_of(source_zid) else {
            continue;
        };
        for (keyexpr, decl_source, value) in &pairs {
            if decl_source != source_zid {
                continue;
            }
            let Ok(mut declare) = build(keyexpr, value) else {
                continue;
            };
            if stamped(
                set_declare_source(&mut declare, out_node_id),
                "a re-advertised declaration",
            )
            .is_err()
            {
                continue;
            }
            flood(delta_children, &declare);
        }
    }
}

/// Record (or drop) a link-local keyexpr alias from a `DeclKexpr` / `UndeclKexpr`
/// into `table` — the SSOT shared by every forwarder's `absorb_keyexpr_declaration`
/// (R311y111). The declared base may reference an earlier alias on the same link,
/// so it is resolved against `table` before recording; an unknown-alias declare
/// is dropped. Link-local: each link negotiates its own aliases (not re-flooded).
/// Only the two keyexpr-declaration bodies reach here; a defensive no-op otherwise.
// R311y196 — the keyexpr-absorb SSOT moved to `wz-session-core` so the no_std
// multicast per-peer ingress plane (§5.21 router-multicast-faces I3a) and the
// unicast router faces share ONE definition. Re-exported here so every existing
// `absorb_keyexpr_into(..)` call site is unchanged.
pub use wz_session_core::wireexpr_resolve::absorb_keyexpr_into;

/// Whether `zid` is one of `children` — the tree next hops a fan-out targets.
/// The membership check [`is_tree_forward_target`] builds on.
fn is_child(children: &[Zid], zid: Zid) -> bool {
    children.contains(&zid)
}

/// Build a literal sourced `DeclareQueryable` CARRYING the `QueryableInfo` — the
/// SSOT carrier mint shared by BOTH queryable re-flood paths (the inbound
/// re-flood and the tree-change re-flood), so a queryable's completeness
/// propagates DOWNSTREAM identically on either path — what makes MULTI-HOP
/// BestMatching work (a relay N hops from the queryable learns its completeness,
/// then routes by the GRAPH distance to it). zenoh `propagate_sourced_queryable`
/// re-floods the registered `QueryableInfo` VERBATIM — NO per-hop distance
/// increment (BestMatching reads `net.distances`, not the carried distance).
/// DEFAULT / incomplete omits the ext (byte-identical to the prior clean re-flood). Written by
/// the session's one writer and read back as the owned record the egress carries.
pub fn build_declare_queryable_with_info(
    form: wz_session_core::policy::DeclareQosExt,
    keyexpr: &str,
    info: QueryableInfo,
) -> Result<DeclareOwned, CodecError> {
    LentDeclaration::Queryable {
        id: 0,
        mapping_id: 0,
        suffix: Some(keyexpr),
        info,
    }
    .written_as(form)
    .read_back()
}

/// Whether a face is a valid forward target when RE-FORWARDING along a source
/// tree: its `zid` is one of `children` (the next hops), it is NOT the inbound
/// face, and its zid is not the inbound neighbour's (a parallel link back
/// toward the source). The single selection predicate shared by every
/// tree-re-forward path (data, control and the query route) — only the carrier
/// each wraps differs, so the loop-exclusion mechanics live here once.
pub fn is_tree_forward_target(
    id: FaceId,
    zid: Option<Zid>,
    inbound: FaceId,
    inbound_zid: Option<Zid>,
    children: &[Zid],
) -> bool {
    let Some(zid) = zid else {
        return false;
    };
    id != inbound && inbound_zid != Some(zid) && is_child(children, zid)
}

/// Emit the CURRENT-mode interest reply set from a per-keyexpr candidate map —
/// the shared SSOT of the `dump_interest_{subs,qabls}` legs of every hat. The
/// caller GATHERS its plane-specific `per_ke` (each keyexpr already folded to ONE
/// value `V` — `()` for subs, a merged
/// [`QueryableInfo`] for qabls);
/// this fn owns only the aggregate-vs-explicit reply shape, identical for every
/// plane:
/// - AGGREGATE => ONE `Declare` keyed on the INTEREST keyexpr `target`, carrying
///   the `merge`-fold of every candidate value. pico matches an aggregate
///   interest's replies by keyexpr EQUALITY, so a concrete sub keyexpr would
///   silently fail to match — the reply MUST carry the interest keyexpr.
/// - explicit => one `Declare` per distinct candidate keyexpr, sorted for a
///   deterministic wire order, each carrying its own pre-folded value.
///
/// Empty `per_ke` => nothing sent (the caller's terminating `DeclareFinal` still
/// closes the interest; 0 matches keeps the soliciting peer's write-filter active
/// = "no subscriber yet", correct). `send` is the caller's single-message egress
/// (`send_one_to_face(inbound, _)`); a `build` error drops that ONE reply and
/// never panics. `V` is `Copy`-free — values move through `into_values` /
/// `into_iter`.
pub fn emit_current_interest_replies<V>(
    interest_id: u64,
    target: &str,
    aggregate: bool,
    per_ke: impl IntoIterator<Item = (String, V)>,
    merge: impl Fn(V, V) -> V,
    mut build: impl FnMut(u64, &str, V) -> Result<DeclareOwned, CodecError>,
    mut send: impl FnMut(NetworkMessage),
) {
    let mut entries: Vec<(String, V)> = per_ke.into_iter().collect();
    if aggregate {
        // No candidate, no reply: an empty fold has no value to declare.
        let Some(merged) = entries.into_iter().map(|(_, value)| value).reduce(merge) else {
            return;
        };
        if let Ok(decl) = build(interest_id, target, merged) {
            send(NetworkMessage::Declare(Box::new(decl)));
        }
    } else {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (ke, value) in entries {
            if let Ok(decl) = build(interest_id, &ke, value) {
                send(NetworkMessage::Declare(Box::new(decl)));
            }
        }
    }
}

/// The routing identity of the peer of `face`: the zid its handshake named, through the one
/// session-to-routing conversion every reader of it goes through ([`zid_of_wire`]).
pub fn peer_zid_routing<F: FaceIo>(face: &F) -> Option<Zid> {
    zid_of_wire(face.peer_zid())
}

/// The name the peer of `face` authenticated as ([`FaceIo::acl_username`]).
pub fn peer_acl_username<F: FaceIo>(face: &F) -> Option<String> {
    face.acl_username()
}

/// The neighbour's [`WhatAmI`] role for [`add_link`](LinkstateNetwork::add_link),
/// derived from the handshake (R311td "F1"). Mirrors the engine's reading of the peer's zid: the
/// raw wire datum lives in routing-agnostic session-core, and the routing
/// interpretation (the 2-bit wire role -> the typed role via
/// [`WhatAmI::from_wire`], the SSOT decode in `wz-codecs`) lives here at the
/// driver boundary. The two fall-back cases are kept DISTINCT (not collapsed
/// into one silent default):
/// - role ABSENT (`None`): a face registered before the INIT exchange populated
///   the slot — silently the peer-mesh default [`WhatAmI::Peer`] (legitimate).
/// - role NON-CONFORMING (the reserved wire pattern): a warning (`diag_warn!`), then the default
///   [`WhatAmI::Peer`], matching the ingest path's warn-on-invalid-whatami
///   (`wz-routing-graph` `process_linkstates`) so a protocol violation is logged
///   on both paths, not swallowed silently here.
///
/// An all-peer deployment hits neither branch (wire Peer -> Peer), so it is
/// behaviour-unchanged.
pub fn peer_whatami_routing<F: FaceIo>(face: &F) -> WhatAmI {
    match face.peer_whatami_wire() {
        None => WhatAmI::Peer,
        Some(wire) => WhatAmI::from_wire(wire).unwrap_or_else(|| {
            wz_session_core::diag_warn!(
                "face handshake whatami wire={wire} non-conforming; recording as peer"
            );
            WhatAmI::Peer
        }),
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
/// [`crate::interceptor::InterceptorKind::AccessControl`] charges nothing here. That asymmetry is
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
#[cfg(all(feature = "interceptors", feature = "transport-stats"))]
pub fn charge_interceptor_drop<F: FaceIo>(
    face: &F,
    msg: &NetworkMessage,
    kind: crate::interceptor::InterceptorKind,
    flow: crate::interceptor::InterceptorFlow,
) {
    use wz_session_core::stats::StatDrop;
    let reason = match kind {
        crate::interceptor::InterceptorKind::Downsampling => StatDrop::Downsampling,
        crate::interceptor::InterceptorKind::LowPass => StatDrop::LowPass,
        // No upstream counter; see this function's docs. The QoS overwrite drops nothing, so
        // no verdict names it; it is here because the match is exhaustive.
        crate::interceptor::InterceptorKind::AccessControl
        | crate::interceptor::InterceptorKind::QosOverwrite => return,
    };
    // The peer's alias space is not reachable from here either (the face table
    // holds it, but a dropped message's SPACE moves no counter this function
    // charges — only the kind and the byte count do), so the resolver is empty
    // for the same stated reason the RX walk's is.
    let class = wz_session_core::network_message::stats_class(msg, |_id| None);
    let pl_bytes = class.payload.map_or(0, |p| p.pl_bytes);
    match flow {
        crate::interceptor::InterceptorFlow::Ingress => {
            face.with_transport_stats(|stats| stats.inc_rx_drop(reason, 1, pl_bytes))
        }
        crate::interceptor::InterceptorFlow::Egress => {
            face.with_transport_stats(|stats| stats.inc_tx_drop(reason, 1, pl_bytes))
        }
    }
}

/// The `transport-stats`-off twin: an interceptor drop still moves the
/// forwarder's own witness, and nothing else. Kept as a real function rather
/// than a `cfg` at each of the two call sites so the two flows cannot drift.
#[cfg(all(feature = "interceptors", not(feature = "transport-stats")))]
pub fn charge_interceptor_drop<F: FaceIo>(
    _face: &F,
    _msg: &NetworkMessage,
    _kind: crate::interceptor::InterceptorKind,
    _flow: crate::interceptor::InterceptorFlow,
) {
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `emit_current_interest_replies` builds and sends for a candidate set: the key each
    /// reply is built on, with its value, and how many replies were sent.
    fn emitted(aggregate: bool, per_ke: &[(&str, u32)]) -> (Vec<(String, u32)>, usize) {
        let mut built = Vec::new();
        let mut sent = 0;
        emit_current_interest_replies(
            7,
            "demo/**",
            aggregate,
            per_ke.iter().map(|(ke, value)| (String::from(*ke), *value)),
            |a, b| a + b,
            |interest_id, ke, value| {
                assert_eq!(interest_id, 7, "each reply answers the interest");
                built.push((String::from(ke), value));
                wz_session_core::lent_control::LentDeclaration::Queryable {
                    id: 0,
                    mapping_id: 0,
                    suffix: Some(ke),
                    info: wz_session_core::queryable_info::QueryableInfo::DEFAULT,
                }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back()
            },
            |_| sent += 1,
        );
        (built, sent)
    }

    /// An aggregate interest is answered with one reply on the interest's own key, carrying the
    /// fold of every candidate. Turned red by a reply per candidate, or by a reply on a
    /// candidate's key.
    #[test]
    fn an_aggregate_interest_is_answered_once_on_its_key_with_the_fold() {
        let (built, sent) = emitted(true, &[("demo/b", 2), ("demo/a", 3)]);
        assert_eq!(built, vec![(String::from("demo/**"), 5)]);
        assert_eq!(sent, 1);
    }

    /// An explicit interest is answered with a reply per candidate, in the order of their keys,
    /// whatever order the candidates came in. Turned red by the arrival order.
    #[test]
    fn an_explicit_interest_is_answered_per_candidate_in_key_order() {
        let (built, sent) = emitted(false, &[("demo/b", 2), ("demo/a", 3)]);
        assert_eq!(
            built,
            vec![(String::from("demo/a"), 3), (String::from("demo/b"), 2)]
        );
        assert_eq!(sent, 2);
    }

    /// No candidate is no reply, aggregate or not. Turned red by an aggregate reply built from an
    /// empty fold.
    #[test]
    fn no_candidate_is_no_reply() {
        assert_eq!(emitted(true, &[]), (Vec::new(), 0));
        assert_eq!(emitted(false, &[]), (Vec::new(), 0));
    }
}
