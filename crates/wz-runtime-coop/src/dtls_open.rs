// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's seam of a `dtls/` link, the one both forms of the engine open their DTLS links
//! through: a [`DtlsOpen`] begins a session with a peer over a socket of the host's and binds the
//! socket a port listens on. The heap form's links over it are `crate::dtls_link::DtlsLinks`, the
//! slot form's `crate::dtls_slot::DtlsStack`.

use core::net::SocketAddr;

use wz_session_core::transport_refusal::LinkOpenError;

use crate::stream_link::DialPeer;
use crate::udp_link::DatagramSocket;

/// How a stack opens the DTLS sessions its `dtls/` links run over: a value the stack holds.
pub trait DtlsOpen {
    /// The socket of a dial: datagrams to and from one peer, each a record of one session with it,
    /// whose handshake its reads step until it says it is sealed (`DatagramSocket::sealed`).
    type Session: DatagramSocket + 'static;

    /// The socket a port listens on: the datagrams of every peer it holds a session with, each
    /// handed up opened, from the address it came from, and each sent sealed by the session of the
    /// address it goes to. A datagram of a handshake never reaches its reader.
    type Port: DatagramSocket + 'static;

    /// Begin a session with the peer at `at` under the keys of the endpoint `peer` names: the
    /// session, its handshake begun. [`LinkOpenError::Unsupported`] when the endpoint has no
    /// keys; [`LinkOpenError::Exhausted`] when the host had no socket or memory.
    fn dial(&self, at: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Session, LinkOpenError>;

    /// Bind the socket of a port at `at`, whose sessions prove the keys of the endpoint the session
    /// listens on in its row `row`, whose text is `endpoint`. [`LinkOpenError::AddressInUse`] when another socket holds the address;
    /// [`LinkOpenError::Unsupported`] when the endpoint has no keys.
    fn listen(
        &self,
        at: SocketAddr,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Port, LinkOpenError>;
}
