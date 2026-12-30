// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router's tables, sans-I/O: what a routing node keeps about its faces' declarations and
//! interests, and the tables a routed query's replies and a propagated interest's answer are routed
//! back through. An engine calls them and holds them under its own lock; none of them reads a
//! socket, runs a task or waits.
//!
//! The crate is `no_std`. Without `routing-peer` it holds the face ids alone ([`face`]). The
//! tables come with `routing-peer` and need an allocator: their maps hash a key a remote chooses
//! under keys the router holds and a key this node assigns with a fixed hasher (`hash`), and the
//! caller tells them the time as a reading of its own monotonic clock (`tick`). The gossip of a
//! peer comes with `gossip`, which needs an allocator too.
//!
//! The interceptors a router runs at its faces' boundary come with `interceptors`: the chain a
//! message passes only when every enforcer admits it, each enforcer with its own `access-*`
//! feature, read through a context the engine answers for each face, the time included. The rules
//! they enforce come alone with `interceptor-rules`, for the reader of a node's document, which
//! compiles the document into them.

#![cfg_attr(not(any(test, feature = "std")), no_std)]

#[cfg(test)]
use wz_test_panics as _;

#[cfg(any(
    feature = "routing-peer",
    feature = "routing-regions",
    feature = "gossip",
    feature = "interceptor-rules"
))]
extern crate alloc;

pub mod face;

// The atomics threads share with no lock held: the host's own, which are the model checker's in a
// run of a test that searches its threads' schedules, and the core's where there is no host.
#[cfg(feature = "access-downsampling")]
mod atomic {
    #[cfg(not(any(test, feature = "std")))]
    pub(crate) use core::sync::atomic::*;
    #[cfg(any(test, feature = "std"))]
    pub(crate) use wz_host_sync::atomic::*;
}

// The spans of upstream's routing, which the router opens round what it registers and a session
// that is no node round what its link declares, on either engine; empty without `tracing-spans`.
pub mod routing_spans;

// The regions a node serves and the hat of each, and which messages cross between them: the
// structure every routing table is keyed by.
#[cfg(feature = "routing-regions")]
pub mod routing_region;
#[cfg(feature = "routing-regions")]
pub mod session_auth;

// The gossip of a peer: what a new link is told, what a received list changes and passes on, the
// nodes worth dialling, and the policy a configuration's `scouting/gossip` keys resolve to.
#[cfg(feature = "gossip")]
pub mod gossip;

// The allocator of the unit-test binary, which refuses a thread's allocations while a test asks it
// to: what the gossip rows and the rows of pending queries are held to taking nothing of the heap
// by; and counts what a call of the router keeps of it.
#[cfg(all(test, any(feature = "gossip", feature = "routing-peer")))]
mod test_heap;

// The order in which a peer hands over from the gateways it is linked to to a new one.
#[cfg(any(feature = "gossip", feature = "routing-peer"))]
pub mod gateway_handover;

// The publications a peer heard of late, by which it knows one that comes again by another link.
#[cfg(any(feature = "gossip", feature = "routing-peer"))]
pub mod heard_again;

// The hashers of the tables, by who chooses the keys they hash.
#[cfg(feature = "routing-peer")]
pub mod hash;

// The time the tables are told, as the caller's monotonic clock reads it.
#[cfg(feature = "routing-peer")]
pub mod tick;

// A face as the router reads and writes it: the session at its other end, as a type the router is
// generic over, so the tables name no engine.
#[cfg(feature = "routing-peer")]
pub mod face_io;

// The router's witnesses and the route memo's: counts that rise and are read from any thread,
// each an atomic with `Relaxed` ordering (`docs/router-task-per-face.md`, phase 1). The type is the
// session core's, which its codec counts with too.
#[cfg(feature = "routing-peer")]
pub use wz_session_core::counter;

// A persistent hash map (a hash array mapped trie with path copying), so that a copy of the
// router's tables shares its stores and a write copies only the path it changes
// (`docs/router-table-snapshots.md`, phase 6).
#[cfg(feature = "routing-peer")]
pub mod persistent_map;

// Rows named by their places, in leaves the versions of the tables share: what the declarations and
// the index of their keys lie in.
#[cfg(feature = "routing-peer")]
pub(crate) mod rows;

// The keys declarations stand on, as a tree of their chunks over those rows.
#[cfg(feature = "routing-peer")]
pub mod key_tree;

// Members standing on keys of that tree, each with a value: what a mesh's nodes declared, and what
// an index of members by keyexpr holds.
#[cfg(feature = "routing-peer")]
pub(crate) mod member_rows;

// An index of members by keyexpr over that tree, so that a declaration finds the interests it
// meets without trying every face's (`docs/router-table-snapshots.md`, section 7).
#[cfg(feature = "routing-peer")]
pub mod keyexpr_index;

// What faces declared under ids of their own, as rows found by face, by id and by key: what the
// client stores and the ids of a mesh's faces are held in.
#[cfg(feature = "routing-peer")]
pub mod declared_rows;

// The client faces' declarations on one plane (subscribers, queryables, liveliness tokens), indexed
// by key and changed only through methods that record the key they moved, so a route cache can
// leave out a route and not the whole cache.
#[cfg(feature = "routing-peer")]
pub mod client_store;

// The peer interest table: which link-state peers are interested in which key expression, one
// generic type the forwarder instantiates per interest plane (subscriptions, queryables).
#[cfg(feature = "routing-peer")]
pub mod linkstate_interest;

// Which client faces declared a FUTURE interest, and which declarations were pushed back to them,
// so a matching declaration learned later is pushed as well.
#[cfg(feature = "routing-peer")]
pub mod future_interest;

// The pending-query return table: for each outbound face, the routed query's way back to the
// querier's face and request id.
#[cfg(feature = "routing-peer")]
pub mod linkstate_pending;

// The pending CURRENT interests a broker keeps while a client's interest is propagated upstream,
// and the sweep that answers the client when an upstream stays silent.
#[cfg(feature = "routing-peer")]
pub mod interest_broker;

// What a router's tables are held in and shared through, in the form the table-sharing policy
// names: the engine's, as publishing a version and freeing a replaced one are.
#[cfg(feature = "routing-peer")]
pub mod tables_hold;

// The locks a router's forwarder keeps its state under: a guard held across statements, a take that
// does not wait, and the engine's answers for a router under load, beyond a plane's closure.
#[cfg(feature = "routing-peer")]
pub mod router_locks;

#[cfg(feature = "routing-peer")]
pub mod router_engine;

// What outlives the read a face was found under: its gate's wake, its chains and its link's room.
#[cfg(feature = "routing-peer")]
pub mod face_marks;

#[cfg(feature = "routing-peer")]
pub mod router_inbound;
// A host's locks, wake and dial queue as a router's engine, which a host engine runs the router
// over, naming only what is its own.
#[cfg(all(feature = "std", feature = "routing-peer"))]
pub mod host_router;

// The router itself: its tables, its routes and its egress, over a face and locks an engine names.
// It needs `std` (its threads and clock), which the `router` feature turns on.
#[cfg(feature = "router")]
pub mod router_forward;

// The session as its router's local face: the rows the router fills for the session it speaks for,
// which an engine that runs the router for its session drives.
#[cfg(feature = "router")]
pub mod local_face;

// What the router holds for a group that another send has, for the engine's next holder of the group
// to send.
#[cfg(all(feature = "router", feature = "router-multicast-faces"))]
pub mod group_held;

// The route memo of a routing node: a route per (source, keyexpr), computed once and served until
// a table it was read from changes, upstream's `Routes<T>` on the routing `Resource`. Its locks
// are the engine's (`plane_lock::RwLockFamily`).
#[cfg(feature = "routing-peer")]
pub mod route_cache;
#[cfg(all(feature = "routing-peer", feature = "transport-shm"))]
pub mod shm_relay;

// The link-state route cores a region-hat forwarder computes its routes with, over one net and its
// interest tables, and the messages a reaped or drained query owes its querier.
#[cfg(feature = "routing-peer")]
pub mod linkstate_routes;

// A link-state graph read through whatever holds it, and a node's readers of its router's graphs.
#[cfg(feature = "routing-peer")]
pub mod net_handle;

// A session's link actions as the face a router holds, over any engine's runtime.
#[cfg(feature = "routing-peer")]
pub mod session_face;

// The interceptor chain, its contexts and its enforcers, which no engine owns.
#[cfg(feature = "interceptors")]
pub mod interceptor;
// The rules the interceptors enforce, as the document states them.
#[cfg(feature = "interceptor-rules")]
pub mod interceptor_rules;
