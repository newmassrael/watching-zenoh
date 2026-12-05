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

use crate::router_locks::RouterLocks;

/// The engine a router's forwarder runs on: its locks ([`RouterLocks`]) and the three hooks below.
pub trait RouterEngine: RouterLocks {
    /// What the forwarder wakes: a face's read held behind its gate, and the engine's loop when a
    /// link the router holds messages for has room. Shared with the waiter, which waits on it.
    type Wake: Send + Sync + 'static;

    /// Where the nodes the forwarder names to dial go, drained by the engine at its step.
    type DialQueue: Send + 'static;

    /// Why a send handed to [`offload`](Self::offload) could not be started.
    type OffloadRefused: fmt::Display;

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

    /// A wake no one has been woken by yet.
    fn wake_new() -> Self::Wake;

    /// Wake the one that waits on `wake`, or, when none waits now, the next to wait: a wake is
    /// kept until it is taken, and two wakes before a wait are taken by it as one.
    fn wake(wake: &Self::Wake);

    /// Queue a node to dial: its zid as the wire carried it and the locators it advertised.
    /// `false` when the engine no longer drains the queue, and the node is not dialled.
    fn dial(queue: &Self::DialQueue, zid: Vec<u8>, locators: Vec<String>) -> bool;

    /// Run `send` where it may wait for a link's room without holding the routing thread, or on
    /// this thread when the engine has nowhere else to run it. An error is a send never started:
    /// `send` is dropped without running.
    fn offload(send: impl FnOnce() + Send + 'static) -> Result<(), Self::OffloadRefused>;
}
