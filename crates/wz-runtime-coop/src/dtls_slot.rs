// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The DTLS links of the slot profile: [`DtlsStack`], the stack of the session host whose `dtls/`
//! dials begin a session with their peer over a socket of the host's ([`DtlsOpen::dial`]) and
//! hold that sealed socket in the session's slot, beside the stack's own sockets
//! ([`SlotSockets`](crate::ip_stack::SlotSockets)). A link is the
//! [`LinkBody`](crate::link_body::LinkBody) the stack's other links are, so a session slot
//! holds one type for every protocol and the session host runs it unchanged; its buffers are
//! claimed from the image's byte tables, as a `udp/` link's are.
//!
//! A peer a listener admitted on the port the opener listens with ([`DtlsOpen::listen`]) is the
//! same link over its lane of that port ([`DtlsStack::dtls_link_in`]), so the slot holds one
//! socket type for both ([`DtlsSocketOf`]).
//!
//! The link is made at once, before its handshake is done: the session opening over it waits in
//! its link's opening until the socket says it is sealed, and gives it up at that opening's bound
//! (`DatagramSocket::sealed`, `session_drive`), as the heap profile's `dtls/` links are.

use core::mem::MaybeUninit;
use core::net::SocketAddr;

use wz_session_core::session_slot::SlotDriver;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::dtls_open::DtlsOpen;
use crate::ip_stack::{opens_ipv6, IpStack, SlotBody};
use crate::session_drive::{Bind, DriverPump, Locator, SlotStack};
use crate::stream_link::{DialPeer, StreamDial};
use crate::udp_lanes::LaneSocket;
use crate::udp_link::DatagramSocket;

/// The sealed socket of a `dtls/` link of the slot profile: a dial's session of its own
/// ([`DtlsOpen::dial`]), or its peer's lane of the port `O` listens with
/// ([`DtlsOpen::listen`], read by a listener's lanes, `crate::udp_lanes::SharedPort`), over one
/// socket below, so the two fail alike.
pub type DtlsSocketOf<O> = LaneSocket<<O as DtlsOpen>::Port, <O as DtlsOpen>::Session>;

/// The link of a [`DtlsStack`] over the datagram sockets `U`, the streams `D` dials, the secure
/// channels `L` dials and the sealed sockets of `O`, a value in a session slot.
pub type DtlsDriverOf<U, D, L, O> =
    SlotBody<U, <D as StreamDial>::Stream, <L as StreamDial>::Stream, DtlsSocketOf<O>>;

/// An [`IpStack`] whose `dtls/` links run over the sessions `O` begins: made by
/// [`IpStack::with_dtls`]. Every other locator is the stack's own.
pub struct DtlsStack<U: DatagramSocket, D, L, O, H = core::convert::Infallible> {
    ip: IpStack<U, D, L, H>,
    opener: O,
}

impl<U: DatagramSocket<Net: Copy>, D: Copy, L: Copy, O: Copy, H> Clone
    for DtlsStack<U, D, L, O, H>
{
    fn clone(&self) -> Self {
        *self
    }
}

// A slot node hands its stack by value to the host and the dialler, as it does an `IpStack`.
impl<U: DatagramSocket<Net: Copy>, D: Copy, L: Copy, O: Copy, H> Copy for DtlsStack<U, D, L, O, H> {}

impl<U, D, L, H> IpStack<U, D, L, H>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
{
    /// The same stack with `dtls/` links over the sessions `opener` begins.
    pub fn with_dtls<O: DtlsOpen>(self, opener: O) -> DtlsStack<U, D, L, O, H> {
        DtlsStack { ip: self, opener }
    }
}

impl<U, D, L, O, H> DtlsStack<U, D, L, O, H>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
    O: DtlsOpen,
    O::Session: DatagramSocket<
        Error = <O::Port as DatagramSocket>::Error,
        Net = <O::Port as DatagramSocket>::Net,
    >,
{
    /// The stack the `dtls/` links stand beside.
    pub fn ip(&self) -> &IpStack<U, D, L, H> {
        &self.ip
    }

    /// The link of a dial of `peer`'s endpoint to `to`, one of its addresses, written into `out`,
    /// the place the driver is kept: `out` is written exactly when `Ok` is answered. A `dtls/`
    /// locator begins a session with the keys of `peer`'s endpoint, its link made at once; any
    /// other is the stack's (`IpStack::bind_initiator_in_for`). What the opener refuses
    /// ([`DtlsOpen::dial`]: no keys, no socket) is the dial's refusal, before any buffer is
    /// claimed; a table with no buffer free is [`LinkOpenError::Exhausted`], and the session
    /// begun goes with the refusal.
    pub fn bind_initiator_in_for(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        out: &mut MaybeUninit<DtlsDriverOf<U, D, L, O>>,
    ) -> Result<(), LinkOpenError> {
        match to.as_dtls() {
            Some(dtls) => self.dial_dtls_in(dtls.at, peer, out),
            None => self.ip.bind_in_place(to, peer, out),
        }
    }

    /// The `dtls/` dial of [`Self::bind_initiator_in_for`].
    fn dial_dtls_in(
        &self,
        at: SocketAddr,
        peer: DialPeer<'_>,
        out: &mut MaybeUninit<DtlsDriverOf<U, D, L, O>>,
    ) -> Result<(), LinkOpenError> {
        let session = self.opener.dial(at, peer)?;
        self.ip
            .datagram_link_in_place(DtlsSocketOf::<O>::Own(session), at, out)
    }

    /// The link of the peer at `peer` that a listener admitted on the port this stack's opener
    /// listens with, reading through `socket`, its lane of that port (`LaneOf::beside`), written
    /// into `out` as [`Self::bind_initiator_in_for`] writes a dial's. The port lends a lane only
    /// what its peer's session opened once it was sealed, so the link is open from the start; a
    /// table with no buffer free is [`LinkOpenError::Exhausted`].
    ///
    /// [`LaneOf::beside`]: crate::udp_lanes::LaneOf::beside
    pub fn dtls_link_in(
        &self,
        socket: DtlsSocketOf<O>,
        peer: SocketAddr,
        out: &mut MaybeUninit<DtlsDriverOf<U, D, L, O>>,
    ) -> Result<(), LinkOpenError> {
        self.ip.datagram_link_in_place(socket, peer, out)
    }
}

impl<U, D, L, O, H> Bind<DtlsDriverOf<U, D, L, O>> for DtlsStack<U, D, L, O, H>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
    O: DtlsOpen,
    O::Session: DatagramSocket<
        Error = <O::Port as DatagramSocket>::Error,
        Net = <O::Port as DatagramSocket>::Net,
    >,
{
    const IPV6: bool = opens_ipv6::<U, D, L>() || <O::Session as DatagramSocket>::IPV6;

    fn bind(&mut self, to: Locator) -> Result<DtlsDriverOf<U, D, L, O>, LinkOpenError> {
        let mut out = MaybeUninit::uninit();
        self.bind_initiator_in_for(to, DialPeer::NONE, &mut out)?;
        // SAFETY: `bind_initiator_in_for` answered `Ok`, so it wrote `out`.
        Ok(unsafe { out.assume_init() })
    }

    fn bind_in(
        &mut self,
        to: Locator,
        out: &mut MaybeUninit<DtlsDriverOf<U, D, L, O>>,
    ) -> Result<(), LinkOpenError> {
        self.bind_initiator_in_for(to, DialPeer::NONE, out)
    }

    fn bind_in_for(
        &mut self,
        to: Locator,
        peer: DialPeer<'_>,
        out: &mut MaybeUninit<DtlsDriverOf<U, D, L, O>>,
    ) -> Result<(), LinkOpenError> {
        self.bind_initiator_in_for(to, peer, out)
    }

    fn hold_dials_to(&mut self, wait_ms: u64) {
        self.ip.hold_dials_to(wait_ms);
    }
}

impl<U, D, L, O, H> SlotStack for DtlsStack<U, D, L, O, H>
where
    U: DatagramSocket + 'static,
    D: StreamDial + 'static,
    D::Stream: 'static,
    L: StreamDial + 'static,
    L::Stream: 'static,
    O: DtlsOpen + 'static,
    O::Session: DatagramSocket<
        Error = <O::Port as DatagramSocket>::Error,
        Net = <O::Port as DatagramSocket>::Net,
    >,
    H: 'static,
{
    type Driver = DtlsDriverOf<U, D, L, O>;
    type Pump = DriverPump<DtlsDriverOf<U, D, L, O>, H>;
    type Lane = H;

    fn pump(&self, driver: SlotDriver<DtlsDriverOf<U, D, L, O>>, lane: Option<H>) -> Self::Pump {
        DriverPump(driver, lane)
    }
}

#[cfg(test)]
mod tests;
