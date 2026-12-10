// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What every front end of the host's fixed-memory node shares.
//!
//! The node has two front ends over one mechanism (`wz_session_mcu::slot_node`): `host-slot-node`
//! reads its router and its documents from the command line, and `declared-node` has them from a
//! declaration (`deploy/nodes/*.toml`, turned into constants by `scripts/lib/wz_node.py`). Each
//! front end owns what only it can state: the `static` tables, whose sizes are const generics it
//! chooses, and the way its input becomes a [`wz_session_mcu::slot_node::ClientNode`]. This crate
//! is the rest, written once for both: the numbers a link is tuned with ([`tuning`]), the host's
//! console and sleep as the node's port ([`HostPort`]), the identity a node starts with
//! ([`fresh_identity`]), and the secure channel (`tls`).
//!
//! It is `#![no_std]` and links no allocator, as the nodes do.
#![no_std]

use core::marker::PhantomData;

use wz_runtime_posix::glue::{log_parts, yield_us};
use wz_runtime_posix::PosixEntropy;
use wz_session_core::entropy::EntropySource;
use wz_session_core::limits::SessionLimits;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::text_out::LogPart;
use wz_session_mcu::slot_node::{NodePort, SIGNING_KEY_BYTES, ZID_MAX};

#[cfg(feature = "control")]
pub mod control;
#[cfg(feature = "tls")]
pub mod tls;

/// The numbers a node's link and session are tuned with. They are the same for every front end: a
/// declaration states what a node answers and dials, not how its link is tuned.
pub mod tuning {
    /// Sessions the node holds at most: the one it dials.
    pub const SESSIONS: usize = 1;
    /// The runtime's task table: a pump task per session, and nothing else runs as a task.
    pub const TASKS: usize = SESSIONS;
    /// Bytes of the arena the loop's own state is built in (the host, the factory and the node of
    /// the session it dials). The loop checks the number when it is compiled, and a build that
    /// grows past it stops, so the number is the measured need and not a guess.
    ///
    /// Measured on 2026-10-29 by building the node over the secure channel (the largest, which
    /// holds the channel in the node and the host each carry) with each size: the build stops at
    /// 2,816 bytes and holds at 3,072. The arena is the next step up with about a sixth to spare.
    /// The kit's is 1,792 for the same node (`fixed_client.rs`), its pointers being half the size;
    /// the default of the loop, 1,024, is the answering kit node's. It is `.bss`, so what the nodes
    /// without the channel do not need costs no flash.
    pub const RUN: usize = 3584;
    /// The same arena of a node that publishes and asks on its own (a declared node), whose node
    /// holds the schedules and the publications of its publishers and queriers. Measured the same
    /// day the same way, in the debug build the lanes make of it: the build stops at 2,560 bytes
    /// and holds at 3,072, so it is given the next step up, as the arena above is.
    pub const RUN_ACTIVE: usize = 3584;
    /// Timers the runtime holds: the handshake and lease deadlines of the session.
    pub const TIMERS: usize = 4;
    /// The batch the node advertises: an Ethernet frame less the IPv4 and UDP headers, as the kit's.
    pub const BATCH_SIZE: u16 = (1500 - 20 - 8) as u16;
    /// Extra bytes a link's receive buffer holds beyond one batch, so a datagram that carries a
    /// batch and a transport header is not truncated.
    pub const RX_SLACK: usize = 64;
    /// The receive buffer of the session's driver.
    pub const RX: usize = BATCH_SIZE as usize + RX_SLACK;
    /// The storage the session's frames are encoded into: the largest frame it sends is one batch.
    pub const TX: usize = BATCH_SIZE as usize;
    /// How long the loop sleeps between two dials of a router that is not up: it holds no socket
    /// then, and would otherwise spin.
    pub const IDLE_SLEEP_US: u32 = 1_000;
    /// The most the node's link waits for a datagram when its session has nothing due sooner. The
    /// node has ONE session ([`SESSIONS`]) and its loop waits on nothing else, so the link may
    /// sleep until the session's next deadline (the lease, the keep-alive) instead of waking every
    /// millisecond; with more sessions this would leave the others' sockets unread. The link wakes
    /// for a datagram at once, and arms its timeout at a power of two not above the deadline, so no
    /// deadline is late.
    pub const IDLE_WAIT_MS: u32 = 1_000;
    /// The longest document a queryable may answer with: the pool every document is a prefix of.
    pub const DOC_MAX: usize = 4096;
    /// The longest zenoh id: 16 bytes.
    pub const ZID_LEN: usize = super::ZID_MAX;
}

/// The name a node's console lines carry ("host-slot-node: session established").
pub trait ConsoleName {
    /// The name.
    const NAME: &'static str;
}

/// The host's console and its sleep: what the node's loop cannot know
/// (`wz_session_mcu::slot_node::NodePort`), under the name `N` gives.
pub struct HostPort<N: ConsoleName>(PhantomData<N>);

impl<N: ConsoleName> HostPort<N> {
    /// The port.
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<N: ConsoleName> Default for HostPort<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<N: ConsoleName> NodePort for HostPort<N> {
    const NAME: &'static str = N::NAME;

    fn log(&mut self, line: &[LogPart<'_>]) {
        log_parts(line);
    }

    fn idle(&mut self, us: u32) {
        yield_us(us);
    }
}

/// The reason a host that cannot supply entropy stops the node, as the console line.
const NO_ENTROPY: &str = "wz: FAIL - getrandom could not fill the signing key";

/// The cookie-signing secret a node starts with.
///
/// The secret is a secret, so it comes from the kernel's entropy and a host that cannot supply it
/// stops the node: a predictable key is worse than no node. The reason is the console line.
pub fn fresh_signing_key() -> Result<[u8; SIGNING_KEY_BYTES], &'static str> {
    let mut key = [0u8; SIGNING_KEY_BYTES];
    PosixEntropy
        .try_fill_bytes(&mut key)
        .map_err(|_| NO_ENTROPY)?;
    Ok(key)
}

/// The snapshot of every session a node of this host opens, its group's among them. A node's
/// start is the creator of its sessions, and this is where it resolves the snapshot: the build
/// defaults until the node reads a run-time document.
pub fn resolve_policy() -> SessionPolicy {
    SessionPolicy::defaults()
}

/// The limits of every session a node of this host opens, which the node's observer and the peer
/// tables of each session's slot are held to. Resolved where the snapshot of the policies is: the
/// build's values until the node reads a run-time document.
pub fn resolve_limits() -> SessionLimits {
    SessionLimits::defaults()
}

/// How a node joins its multicast group on the host.
#[cfg(feature = "multicast")]
pub mod group {
    use wz_runtime_coop::udp_link::DatagramSocket;
    use wz_runtime_posix::group::GroupSockets;
    use wz_runtime_posix::multicast::{lay_link, MulticastError, SocketConfig};
    use wz_runtime_posix::net::{PosixNetError, PosixUdpSocket};
    use wz_session_core::transport_refusal::LinkOpenError;
    use wz_session_mcu::slot_group::{GroupBind, GROUP_BATCH_BYTES};

    use super::tuning::RX_SLACK;

    /// The receive buffer of the group's receiver: a batch the group's members agree on, and the
    /// slack a datagram carries beyond it.
    pub const GROUP_RX: usize = GROUP_BATCH_BYTES as usize + RX_SLACK;

    /// The transport of the group, as the host opens it.
    pub type HostGroupTransport = GroupSockets<PosixUdpSocket, GROUP_RX>;

    /// Joins `group` on `port` by the group link's one plan (`lay_link`): on the interface the
    /// host names first for the group's family, as zenoh's link joins and sends on the first
    /// unicast address of the multicast interfaces, both sockets standing on it as zenoh-pico's
    /// POSIX link stands on the one interface it names, sending with `ttl`.
    #[derive(Debug, Clone, Copy)]
    pub struct PosixGroupBind {
        /// The group's address, IPv4 or IPv6.
        pub group: core::net::IpAddr,
        /// The group's port.
        pub port: u16,
        /// The hop limit of what the node sends, or `None` for the kernel's own.
        pub ttl: Option<u8>,
    }

    impl GroupBind<HostGroupTransport> for PosixGroupBind {
        fn bind(&mut self) -> Result<HostGroupTransport, LinkOpenError> {
            let config = SocketConfig {
                ttl: self.ttl.map(u32::from),
                ..SocketConfig::default()
            };
            lay_link::<PosixUdpSocket>(self.group, self.port, &config)
                .map(GroupSockets::laid)
                .map_err(|e| match e {
                    // The host has no socket of the group's family: no retry gives it one.
                    MulticastError::Socket(e) if PosixUdpSocket::refuses_address(&e) => {
                        LinkOpenError::Unsupported
                    }
                    // The process has no descriptor left: worth a later try.
                    MulticastError::Socket(PosixNetError::Socket(_)) => LinkOpenError::Exhausted,
                    // The kernel would not bind the port or join the group, or the host's
                    // interfaces give the plan no address to send from.
                    MulticastError::Socket(_) | MulticastError::Plan(_) => LinkOpenError::Refused,
                })
        }
    }
}

/// A random zenoh id. Over the secure channel the node's id is the one its key names and this is not
/// asked for (`tls::identity`), so a build with `tls` does not call it.
pub fn fresh_zid() -> Result<[u8; ZID_MAX], &'static str> {
    let mut zid = [0u8; ZID_MAX];
    PosixEntropy
        .try_fill_bytes(&mut zid)
        .map_err(|_| NO_ENTROPY)?;
    Ok(zid)
}
