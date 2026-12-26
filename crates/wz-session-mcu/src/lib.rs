// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![no_std]

//! wz-session-mcu — the MCU session shell, written once for every network stack.
//!
//! The tier above the cooperative runtime ([`wz_runtime_coop`]) and the
//! runtime-agnostic session SSOT ([`wz_session_core`]), below whichever network
//! stack a board has. It holds what a node does with sessions that is not about
//! the wire under them:
//!
//! - [`app_layer`] — the application layer a session is driven with: the
//!   `on_event` that dispatches to an `ApplicationLayerObserver` and drains its
//!   staged output through the session's own send path.
//! - `admin_host` (`adminspace-write`) — the node hosts upstream's
//!   `connect/endpoints` config write.
//! - `admin_status` (`adminspace-core`) — the node answers upstream's admin GET.
//! - `admin_fixed` (`adminspace-core` and `session-slot`) — the same admin GET with
//!   no allocator: the node's state in fixed rows, its reply built in a bounded
//!   arena.
//! - `connect_manager` (`dial`, which `adminspace-write` takes) — the node holds a
//!   session with every endpoint its control names and re-dials the ones that drop.
//! - `dial` (`adminspace-write`) — the dialer that opens a written
//!   `udp/<ipv4>:<port>` as an initiator session. Under `session-slot` only the
//!   endpoint parser is here: the dialer that opens the link is the stack's
//!   (`wz-session-lwip`'s `slot_node`), over the tables the image declared.
//! - `admin_node` (both, absent under `session-slot`) — those pieces as one
//!   thing a firmware ticks, and
//!   the acceptor session a host reaches the node on. Its slot-profile form is
//!   `wz-session-lwip`'s `slot_node`.
//!
//! ## Why a crate of its own, and what it is generic over
//!
//! These modules were `wz-session-lwip`'s. They name no lwIP type but four lines
//! that open a socket, and a board whose network is Zephyr's own sockets (the
//! profile zenoh-pico's Zephyr port takes) cannot carry the lwIP crate, whose
//! build compiles lwIP's C sources, to run an admin node. So the four lines
//! became `wz_runtime_coop::session_drive::SessionLinks` — a link that accepts
//! on a port, a link that dials an address — and the shell is generic over it.
//! lwIP supplies its links from `wz-session-lwip`, Zephyr from
//! `wz-runtime-zephyr`, and the shell's own tests from `memory`, which is
//! neither.
//!
//! The crate depends on no link crate, for the reason the runtime tier does not:
//! a shell that named a stack would be that stack's shell.

// Total functions in release code (docs/c-abi-architecture.md, P6): no panic is reachable from
// input. A module not yet converted is allowed by name with its row of the totality debt register
// (section 7 of that document), which scripts/lib/totality_debt_gate.py holds to these attributes.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::arithmetic_side_effects
    )
)]

#[cfg(test)]
use wz_test_panics as _;

// Fixed-memory step S9c -- under `session-slot` the crate does not link `alloc` at
// all, so a use that creeps back into the slot profile is a compile error and not a
// silent allocation (the rule `wz-link-lwip` keeps under `static-link-storage`). The
// tests keep it: their sessions, sinks and fixtures are host code. A build that names `alloc`
// itself (`transport-stats` does) links it beside the slot profile, as it asked.
#[cfg(any(not(feature = "session-slot"), feature = "alloc", test))]
extern crate alloc;

// Host tests: the shell's critical sections are the runtime's (`wz_runtime_coop::cs`),
// which a test build without `single-context` enters through `critical-section`, whose
// std implementation the dev-dependency supplies. A production `#![no_std]` build
// never pulls std.
#[cfg(test)]
extern crate std;

// The unit tests' allocator, which refuses on a thread that asks it to. Only the in-memory
// network's tests ask it, so it is built where they are.
#[cfg(all(test, not(feature = "session-slot")))]
mod test_heap;

/// Hand `messages`, the records of a reliable frame at SN 0 a test wrote owned, to `on_event` as
/// the session's receive hands a frame: encoded, and each record lent where the frame lies
/// (`driver_loop::lend_batch`).
#[cfg(all(
    test,
    not(feature = "session-slot"),
    any(
        feature = "adminspace-fixed",
        feature = "adminspace-write",
        feature = "client-node",
        all(
            feature = "query-queryable",
            feature = "codec-response",
            feature = "pubsub-put"
        )
    )
))]
pub(crate) fn lend_frame(
    messages: &[wz_session_core::network_message::NetworkMessage],
    mut on_event: impl FnMut(wz_session_core::driver_loop::IterationEvent<'_, '_>),
) {
    use wz_session_core::driver_loop::IterationEvent;
    let batch: alloc::vec::Vec<u8> = messages
        .iter()
        .flat_map(|message| {
            message
                .encode_to_vec()
                .expect("a message a test writes encodes")
        })
        .collect();
    wz_session_core::driver_loop::lend_batch(
        wz_session_core::ext_admit::ChainRules::BUILD,
        &batch,
        true,
        0,
        wz_session_core::qos::Priority::DEFAULT,
        &mut |event: IterationEvent<'_, '_>| on_event(event),
    )
    .expect("the frame walks");
}

// R2827 — the application layer attached to the session drive.
pub mod app_layer;
// Decision D7's contract: a node is asked to hold a peer by its zid. The transports (the admin
// query, the control port, the declared peers) differ only in what feeds it.
pub mod node_opening;
// Its out-of-band transport: one line of a channel the node's host owns is one command.
pub mod control_port;
// The bounded record of a fixed node's lifecycle decisions (decision D16): the latest decisions of
// its reference monitor and the count of all of them.
pub mod decision_log;
// The table every transport of that contract is held to, for a test or a sibling crate's
// adapter (`test-support`); no production build names it.
#[cfg(any(test, feature = "test-support"))]
pub mod contract;
// Where an application that is not the session's event leaves a query to be asked.
#[cfg(feature = "query-get")]
pub mod get_mailbox;
// R311lt — the multicast group session's drive loop, pump and slot table, over
// whichever stack carries the group (`GroupTransport`). It was
// `wz-session-lwip`'s and named lwIP's types for what it needs of a stack.
#[cfg(feature = "transport-multicast")]
pub mod group_drive;
// A group's driver writes its batch on the heap or in a place the image declares; with neither
// it has nowhere to write one. The runtime's own pool may come from another crate's features, so
// its guard does not stand for this one.
#[cfg(all(
    feature = "transport-multicast",
    not(feature = "alloc"),
    not(feature = "session-slot")
))]
compile_error!(
    "wz-session-mcu: `transport-multicast` writes a group's batch on the heap or in a place the \
     image declares: `alloc` for the heap form, `session-slot` for the placed one"
);
// R2828 (§5.23 `adminspace-write`) — the node hosts upstream's
// `connect/endpoints` config write on that application layer.
#[cfg(feature = "adminspace-write")]
pub mod admin_host;
// How a node of the slot profile opens a session out of the tables its image declared,
// written once over whichever stack carries it (`SlotStack`). It was `wz-session-lwip`'s
// and named lwIP's driver, pump link and socket pool for what it needs of a stack.
#[cfg(feature = "session-slot")]
pub mod slot_host;
// The acceptor of the slot profile over that host: one socket, read by the sessions it admitted
// each through its peer's lane, and the claim made before an `InitSyn` is answered.
#[cfg(feature = "session-slot")]
pub mod slot_listener;
// The dialler of the slot profile, over that host: a written endpoint becomes an initiator session.
#[cfg(all(feature = "session-slot", feature = "dial"))]
pub mod slot_dial;
// Room in a `static` for the parts of a node's loop that live as long as it runs: the slot profile's,
// whichever node it is.
#[cfg(feature = "session-slot")]
pub mod run_arena;
// The admin node of the slot profile, over any stack: the connect manager, the admin space declared
// on each session and the report of what the node holds, around the links the stack hands it.
#[cfg(all(
    feature = "session-slot",
    feature = "dial",
    feature = "adminspace-write",
    feature = "adminspace-fixed"
))]
pub mod slot_admin;
// A client of a router that answers queries, on the slot profile: the dialler over a fixed list of
// endpoints, and the declarations sent on every session as it establishes.
#[cfg(all(feature = "session-slot", feature = "client-core"))]
pub mod slot_client;
// The latest sample of a subscription, in storage the image declared: what a node that
// subscribes keeps, and what a queryable that answers from it reads.
#[cfg(all(feature = "session-slot", feature = "client-core"))]
pub mod latest;
// The client node as a publisher: a stream of puts on a key, at the times of an arrival process, from
// the session's own application layer or the group's pump.
#[cfg(all(feature = "session-slot", feature = "client-core"))]
pub mod slot_publisher;
// The client node as a replayer: a recorded sequence of puts compiled into the image, paced and
// mutated as the replay tool does, played on each session from the session's application layer.
#[cfg(all(feature = "session-slot", feature = "client-core"))]
pub mod slot_replay;
// What the client node knows of a plane it holds beside its sessions (a group, today): two traits and
// the plane of a node that has none.
#[cfg(all(feature = "session-slot", feature = "client-core"))]
pub mod slot_plane;
// A multicast group the client node is a member of, beside its sessions: the group's pump in a cell of
// a table the image declared, its events fanned to the node's observer, its publishers put on it.
#[cfg(all(
    feature = "session-slot",
    feature = "client-core",
    feature = "transport-multicast",
    feature = "codec-push"
))]
pub mod slot_group;
// When a querier's gets are due, and the outcome of a send that a publisher's puts share.
#[cfg(all(feature = "session-slot", feature = "client-core"))]
pub mod slot_schedule;
// A querier of the client node: a query asked every period, whose latest reply the node keeps.
#[cfg(all(
    feature = "session-slot",
    feature = "client-core",
    feature = "query-get"
))]
pub mod slot_querier;
// The application layer of a node that publishes and asks on its own.
#[cfg(all(feature = "session-slot", feature = "client-core"))]
pub mod slot_active;
// The application of that client, written once for every platform: its storage, its factory and
// the loop that drives it. A platform is a `NodePort` and nothing of the loop.
#[cfg(all(feature = "session-slot", feature = "client-core"))]
pub mod slot_node;
// The same node as a getter: it asks one query again and again and keeps the round trips, for
// every platform. What the platform supplies is a clock, the table's sizes and where the figures go.
#[cfg(all(
    feature = "session-slot",
    feature = "client-core",
    feature = "query-get"
))]
pub mod slot_getter;
// R2830 — the node keeps a session with every endpoint the control names and
// re-dials on upstream's retry schedule; the dialling is behind a trait.
#[cfg(feature = "dial")]
pub mod connect_manager;
// R2831 — the dialer: a written `udp/<ipv4>:<port>` becomes an initiator
// session on the firmware's task set, over whichever stack opens the link.
#[cfg(feature = "dial")]
pub mod dial;
// A node that is a client of a router and answers queries: the dialer over a fixed list of
// endpoints, an observer for the application's queryables and subscribers, and their
// declarations sent on every session as it establishes.
#[cfg(all(feature = "client-node", not(feature = "session-slot")))]
pub mod client_node;
// R2829 (§5.23 `adminspace-core`) — the node answers upstream's admin GET
// through the shared answerer, on the same application layer.
#[cfg(feature = "adminspace-fixed")]
pub mod admin_status;
// S9b — the same admin GET with no allocator: the node's state in fixed rows, the
// reply built in a bounded arena and staged in the session's own stage.
#[cfg(all(feature = "adminspace-fixed", feature = "session-slot"))]
pub mod admin_fixed;
// R2837 — the node a host reaches and reconfigures at runtime: listen, the
// write subscriber, the status queryable and the dial manager, ticked as one.
#[cfg(all(
    feature = "adminspace-core",
    feature = "adminspace-write",
    feature = "held-sessions",
    not(feature = "session-slot")
))]
pub mod admin_node;
// An in-memory network for the shell's tests, and for a sibling crate's that
// wants a peer no stack owns.
#[cfg(all(any(test, feature = "test-support"), not(feature = "session-slot")))]
pub mod memory;
