// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a node of the `session-slot` profile opens a session on lwIP, dialled or accepted.
//!
//! The host itself, which claims a session slot, a pump cell and a task cell in that order and
//! refuses with a count and nothing taken when one has no room (fixed-memory step S6, exhaustion
//! cases R1 and R2), is written once for every stack in [`wz_session_mcu::slot_host`], and the
//! stack is the engine's own over lwIP's sockets ([`LwipIpStack`]), whose link is the one link
//! body every stack's session holds ([`LwipBody`]). This module is what lwIP adds to it: [`SessionHost`],
//! the host with the two ways a session reaches it that are lwIP's own, the listener's admission
//! ([`SessionHost::admit`]) and a dial out of the socket pool the stack binds from
//! ([`SessionHost::dial`]).
//!
//! The file is named for the host, not for the opening, because `session_open.rs` of
//! `wz-runtime-tokio` is cited by that name in the store's reasons, and a second file of that
//! name would make every one of those citations ambiguous.

use core::net::SocketAddr;
use core::ops::Deref;

use wz_link_lwip::{ipv4_octets, LwipLink};
use wz_runtime_coop::session_drive::{Locator, PumpSlots, SessionDriveConfig};
use wz_runtime_coop::session_runtime::SessionHandle;
use wz_runtime_coop::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime};
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::driver_loop::EventSink;
use wz_session_core::entropy::EntropySource;
use wz_session_core::session_init_params::SessionInitParams;
use wz_session_core::session_slot::SessionSlots;
use wz_session_mcu::slot_host::SessionHost as StackHost;

pub use wz_session_mcu::slot_host::{DialRefused, OpenRefused, OpenedSession};

use crate::datagram::{LwipBody, LwipIpStack, LwipPump};
use crate::listener::Admission;

/// Where a dial goes and the node it is made for: the peer's address, and the zid of the node the
/// dial is for or `None` for a dial made to the address alone (decision D4 of
/// `docs/session-lifecycle-intent.md`). A session dialled for a node closes at an InitAck from
/// another zid, before any OpenSyn, as the stack-neutral host's
/// [`dial`](wz_session_mcu::slot_host::SessionHost::dial) installs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialTarget {
    /// The peer's address.
    pub peer: SocketAddr,
    /// The node the dial is made for.
    pub expected_zid: Option<[u8; CREDENTIAL_ZID_BYTES]>,
}

impl DialTarget {
    /// A dial to `peer` that names no node: a configured endpoint's.
    pub fn address(peer: SocketAddr) -> Self {
        Self {
            peer,
            expected_zid: None,
        }
    }

    /// A dial to `peer` made for the node `zid` names.
    pub fn node(peer: SocketAddr, zid: [u8; CREDENTIAL_ZID_BYTES]) -> Self {
        Self {
            peer,
            expected_zid: Some(zid),
        }
    }
}

/// The tables a node opens sessions in, and the means to run what it opens, over lwIP. All are
/// `static`s the image declared, or handles to them, so the host is a few references and costs
/// the heap nothing; it is built once. `open` and the rest of the stack-neutral host are
/// reached through `Deref`.
pub struct SessionHost<C, L, E, const S: usize, const P: usize>
where
    C: ClockSource + 'static,
    L: Deref<Target = LwipLink> + Clone + 'static,
    E: EntropySource + Send + 'static,
{
    host: StackHost<C, LwipIpStack<L>, E, S, P>,
}

impl<C, L, E, const S: usize, const P: usize> Deref for SessionHost<C, L, E, S, P>
where
    C: ClockSource + 'static,
    L: Deref<Target = LwipLink> + Clone + 'static,
    E: EntropySource + Send + 'static,
{
    type Target = StackHost<C, LwipIpStack<L>, E, S, P>;

    fn deref(&self) -> &Self::Target {
        &self.host
    }
}

/// The host lists the tables its sessions live in, as the stack-neutral host it holds does
/// (`pool-monitor`).
impl<C, L, E, const S: usize, const P: usize> wz_session_core::pool_gauge::PoolList
    for SessionHost<C, L, E, S, P>
where
    C: ClockSource + 'static,
    L: Deref<Target = LwipLink> + Clone + 'static,
    E: EntropySource + Send + 'static,
{
    fn visit_pools(&self, visit: &mut dyn FnMut(wz_session_core::pool_gauge::PoolStat)) {
        wz_session_core::pool_gauge::PoolList::visit_pools(&self.host, visit);
    }
}

impl<C, L, E, const S: usize, const P: usize> SessionHost<C, L, E, S, P>
where
    C: ClockSource + 'static,
    L: Deref<Target = LwipLink> + Clone + 'static,
    E: EntropySource + Send + 'static,
{
    /// A host over `sessions` and `pumps`, running tasks on `local` and opening its links through
    /// `stack`: lwIP's sockets, out of the pool its links bind from, and the image's tables of
    /// frame buffers.
    pub fn new(
        local: CoopLocalSet<C>,
        sessions: &'static SessionSlots<
            CoopRuntime<C, LwipBody<L>>,
            CoopTime<C>,
            LwipBody<L>,
            E,
            S,
        >,
        pumps: &'static PumpSlots<C, LwipPump<L>, P, LwipBody<L>>,
        stack: LwipIpStack<L>,
    ) -> Self {
        Self {
            host: StackHost::new(local, sessions, pumps, stack),
        }
    }

    /// Admit the session an [`Admission`] asks for, as an acceptor: what the listener's
    /// `accept_pass` closure calls. The session's link reads the listener's socket for the
    /// admitted peer alone, and takes a frame buffer from the stack's table, whose having none
    /// free is [`DialRefused::Link`]; every other refusal is the table's that said no
    /// ([`DialRefused::Open`]). The session's pump holds the peer's lane, which is free again
    /// when the session's task ends or the open is refused.
    pub fn admit<F>(
        &self,
        admission: Admission,
        entropy: E,
        params: impl FnOnce() -> SessionInitParams,
        config: SessionDriveConfig,
        on_event: impl FnOnce(&SessionHandle<C, LwipBody<L>>) -> F,
    ) -> Result<OpenedSession<C, LwipBody<L>>, DialRefused>
    where
        F: EventSink + 'static,
    {
        let stack = self.host.stack();
        let (addr, port) = admission.peer();
        let peer = SocketAddr::from((ipv4_octets(addr), port));
        let (socket, lane) = admission.into_link(stack.net().link().clone());
        self.host.open_over(
            |out| stack.datagram_link_in(socket, peer, out),
            Some(lane),
            entropy,
            params,
            config,
            on_event,
        )
    }

    /// Dial `target`'s peer over UDP: bind a socket on a port the stack picks (out of the pool
    /// the image declared, so a full pool is [`DialRefused::Link`]), then open the session over
    /// it. The socket is bound only once the session table has a slot free, and is given back
    /// when a later table refuses; the `InitSyn` leaves only once the session's task first runs.
    pub fn dial<F>(
        &self,
        target: DialTarget,
        entropy: E,
        params: impl FnOnce() -> SessionInitParams,
        config: SessionDriveConfig,
        on_event: impl FnOnce(&SessionHandle<C, LwipBody<L>>) -> F,
    ) -> Result<OpenedSession<C, LwipBody<L>>, DialRefused>
    where
        F: EventSink + 'static,
    {
        let DialTarget { peer, expected_zid } = target;
        let stack = self.host.stack();
        self.host.dial(
            |out| stack.bind_initiator_in(Locator::udp(peer), out),
            expected_zid,
            entropy,
            params,
            config,
            on_event,
        )
    }
}
