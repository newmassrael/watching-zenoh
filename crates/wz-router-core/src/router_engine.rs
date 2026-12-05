// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a router's forwarder asks of the engine that runs it besides its locks: a wake, a queue
//! for the nodes it names to dial, and a place to run a long send off the routing thread.
//!
//! Each is the engine's because each meets the engine's own scheduling: a face's read waits on the
//! wake, the engine's step dials what the queue holds, and whether a send may leave the routing
//! thread is the engine's to say. The forwarder only signals, pushes and hands over.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use core::time::Duration;

#[cfg(feature = "transport-shm")]
use alloc::sync::Arc;
#[cfg(feature = "transport-shm")]
use wz_session_core::extshm::{ShmRelayHolds, ShmResolver};

#[cfg(feature = "transport-shm")]
use crate::shm_relay::ShmRelay;

use crate::router_locks::RouterLocks;

/// The engine a router's forwarder runs on: its locks ([`RouterLocks`]) and the hooks below.
pub trait RouterEngine: RouterLocks {
    /// What the forwarder wakes: a face's read held behind its gate, and the engine's loop when a
    /// link the router holds messages for has room. Shared with the waiter, which waits on it.
    type Wake: Send + Sync + 'static;

    /// Where the nodes the forwarder names to dial go, drained by the engine at its step.
    type DialQueue: Send + 'static;

    /// The end of a dial queue the engine drains: what a node that turns autoconnect on is
    /// handed, to dial each node the router names.
    type DialDrain;

    /// Why a send handed to [`offload`](Self::offload) could not be started.
    type OffloadRefused: fmt::Display;

    /// What the router sends a multicast group's publications through: the producer of the
    /// group's pipeline, which the engine's group loop drains.
    #[cfg(feature = "router-multicast-faces")]
    type GroupTx: Send + 'static;

    /// The engine's runtime services, whose mutex the node's registry of links is kept under
    /// ([`LinkRegistry`](wz_session_core::link_admission::LinkRegistry)), as every loop of the
    /// node asks it.
    type Runtime: wz_runtime_core::Runtime;

    /// The longest message, in bytes, a receiver of this engine stages from a chain of fragments:
    /// the bound the node's own publications are held to before any face is sent them.
    /// `usize::MAX` declares none.
    const REASSEMBLY_CHAIN_CAP: usize;

    /// The time since an origin fixed for the process, monotonic: what every interceptor context
    /// of the router reads, so that a rate is measured on one clock however the chain is called.
    fn now() -> Duration;

    /// Put `send` on the group `tx` is the producer of. `true` when it is on the group's queue;
    /// `false` when it was dropped (no link attached, no room in its deadline, or refused).
    #[cfg(feature = "router-multicast-faces")]
    fn group_push(tx: &Self::GroupTx, send: wz_session_core::owned_send::OwnedSend) -> bool;

    /// Where the router's relay holds the chunk a shared-memory descriptor names while it routes
    /// the message ([`ShmRelay`](crate::shm_relay::ShmRelay)): the engine's reader of the
    /// process's segments.
    #[cfg(feature = "transport-shm")]
    fn shm_resolver() -> Arc<dyn ShmResolver + Send + Sync>;

    /// The relay as a face asks it for the chunks of the message it sends. The session core asks
    /// it from any thread a face sends on, so it is the relay shared among threads: an engine
    /// whose locks are `Send` and `Sync` hands back the relay itself, and one whose locks are
    /// not cannot relay a chunk at all.
    #[cfg(feature = "transport-shm")]
    fn relay_holds(relay: &ShmRelay<Self>) -> &dyn ShmRelayHolds;

    /// A wake no one has been woken by yet.
    fn wake_new() -> Self::Wake;

    /// Wake the one that waits on `wake`, or, when none waits now, the next to wait: a wake is
    /// kept until it is taken, and two wakes before a wait are taken by it as one.
    fn wake(wake: &Self::Wake);

    /// Queue a node to dial: its zid as the wire carried it and the locators it advertised.
    /// `false` when the engine no longer drains the queue, and the node is not dialled.
    fn dial(queue: &Self::DialQueue, zid: Vec<u8>, locators: Vec<String>) -> bool;

    /// A new dial queue and the end that drains it.
    fn dial_queue() -> (Self::DialQueue, Self::DialDrain);

    /// Run `send` where it may wait for a link's room without holding the routing thread, or on
    /// this thread when the engine has nowhere else to run it. An error is a send never started:
    /// `send` is dropped without running.
    fn offload(send: impl FnOnce() + Send + 'static) -> Result<(), Self::OffloadRefused>;
}
