// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `dtls/` link of the cooperative engine on a host: DTLS 1.2 sessions (RFC 6347) over the
//! host's datagram sockets, sealed by Mbed TLS with the pre-shared key (RFC 4279) the endpoint's
//! own locator states, on the one suite a `tls/` link of such a key runs
//! ([`super::HostChannel::psk`]).
//!
//! A dial binds a socket of its own and begins its session's handshake there; the stack steps it
//! between its turns and makes the link once it is done (`wz_runtime_coop::dtls_link`). A listen
//! binds the socket of a port whose peers each hold a session of their own
//! ([`DtlsPort`]), each begun only by a client hello that carries the cookie the port made for
//! its address, so a hello from a forged address holds nothing.
//!
//! The keys are the endpoint's alone: a dial finds them by the row and the text of the endpoint
//! it dials, a listen by the address it binds. A `dtls/` endpoint the config gave no keys, a
//! listen of a host name, and a peer the session found rather than was told are refused as
//! [`LinkOpenError::Unsupported`], never carried in the clear.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::net::{IpAddr, SocketAddr};

use wz_platform::tls_material::{SessionTls, TlsPsk, TlsRole};
use wz_runtime_coop::dtls_link::{DtlsLinks, DtlsOpen};
use wz_runtime_coop::erased_socket::{OneDatagram, OneOf};
use wz_runtime_coop::link_cells::CountKind;
use wz_runtime_coop::locator_text::parse_listen_locator;
use wz_runtime_coop::stream_link::DialPeer;
use wz_runtime_coop::udp_link::{bind_refused, dial_bind, DatagramSocket, LinkSocket};
use wz_runtime_coop::ClockSource;
use wz_session_core::endpoint::{read_endpoint, Scheme};
use wz_session_core::transport_refusal::LinkOpenError;
use wz_tls_mbedtls::channel::{Psk, TlsError};
pub use wz_tls_mbedtls::datagram::{DtlsPort, DtlsSocket, PortMemory};

use super::{HostChannel, HostTlsError, MbedTls};

/// How many peers' sessions a host's port holds at once, their handshakes done or under way: past
/// it the session heard from longest ago gives way to a new peer's ([`DtlsPort`]).
pub const PORT_SESSIONS: usize = 32;

/// The socket of a host's `dtls/` port over the datagram sockets `U`, whose memory is a box of
/// the host's heap.
pub type HostPort<U, C> = DtlsPort<U, C, PORT_SESSIONS, Box<PortMemory<U, C, PORT_SESSIONS>>>;

/// What a `dtls/` link of these holds in the place of the links it wraps: a dial's sealed socket,
/// or a port's peer's share of the port's socket.
pub type DtlsSockets<U, C> = OneOf<
    OneDatagram<DtlsSocket<U, C>>,
    OneDatagram<
        LinkSocket<
            HostPort<U, C>,
            <crate::LinkCount as CountKind>::Shared,
            <crate::LinkCount as CountKind>::Ports,
        >,
    >,
>;

/// The sockets a `dtls/` link over the host's datagram sockets `U` holds in the place of the links
/// it wraps ([`DtlsSockets`]): a dial's sealed socket and a port's peer's share of the port's
/// socket.
pub fn held<U, C>() -> [crate::held_sockets::Held; 2]
where
    U: DatagramSocket + 'static,
    C: ClockSource + 'static,
{
    use crate::held_sockets::{Flow, Held};
    type PortShare<U, C> = LinkSocket<
        HostPort<U, C>,
        <crate::LinkCount as CountKind>::Shared,
        <crate::LinkCount as CountKind>::Ports,
    >;
    [
        Held::of::<DtlsSocket<U, C>>("a dtls/ dial's sealed socket", Flow::Datagram),
        Held::of::<PortShare<U, C>>("a dtls/ port's peer's socket", Flow::Datagram),
    ]
}

/// The links `S` with `dtls/` links over the host's datagram sockets `U` beside them, counted as
/// the engine's sessions count the parts of a link ([`with_dtls`]).
pub type WithDtls<S, U, C> = DtlsLinks<S, HostDtls<U, C>, crate::LinkCount>;

/// `links`, and `dtls/` links over the sessions `dtls` opens beside them. Each is placed by
/// `links` as its own datagram link, so `links` hold their sockets in a place that holds the
/// [`DtlsSockets`] of `U` too.
pub fn with_dtls<S, U, C>(links: S, dtls: HostDtls<U, C>) -> WithDtls<S, U, C>
where
    U: DatagramSocket + 'static,
    C: ClockSource + Clone + 'static,
{
    DtlsLinks::new((), dtls).counted_by::<crate::LinkCount, S>(links)
}

/// Whether the text `endpoint` names a `dtls/` link: its material is a `dtls/` link's alone,
/// and never a `tls/` link's of the same address.
pub(crate) fn is_dtls(endpoint: &str) -> bool {
    read_endpoint(endpoint).scheme == Scheme::Dtls
}

/// The key of one endpoint the session dials, by its row among those and its text.
#[derive(Clone)]
struct DialKey {
    row: usize,
    endpoint: String,
    psk: TlsPsk,
}

/// The DTLS sessions of a host's `dtls/` links: their keys, each its endpoint's, and how a
/// session is opened over the datagram sockets `U` binds in their network, on the clock `C` its
/// retransmissions are timed by.
pub struct HostDtls<U: DatagramSocket, C> {
    net: U::Net,
    local: IpAddr,
    clock: C,
    dials: Vec<DialKey>,
    listens: Vec<(SocketAddr, TlsPsk)>,
}

impl<U: DatagramSocket, C: ClockSource + Clone> HostDtls<U, C> {
    /// The sessions of the `dtls/` endpoints of `tls` that state a key: a dial bound at `local`
    /// (of the peer's family, `wz_runtime_coop::udp_link::dial_bind`) in `net`, its handshake's
    /// flights timed on `clock` and bounded by the session that opens over its link. The library
    /// is started for the first key; a key it refuses refuses the value, as a `tls/` link's
    /// material does.
    pub fn from_session(
        net: U::Net,
        local: IpAddr,
        tls: &SessionTls,
        clock: C,
    ) -> Result<Self, HostTlsError<TlsError>> {
        let mut made = Self {
            net,
            local,
            clock,
            dials: Vec::new(),
            listens: Vec::new(),
        };
        for own in tls.endpoints.iter().filter(|own| is_dtls(&own.endpoint)) {
            let Some(psk) = own.tls.psk.get() else {
                continue;
            };
            MbedTls::start()?;
            Psk::new(&psk.key, &psk.identity)?;
            match own.role {
                TlsRole::Dial => made.dials.push(DialKey {
                    row: own.row,
                    endpoint: own.endpoint.clone(),
                    psk: psk.clone(),
                }),
                TlsRole::Listen => {
                    if let Some(at) = parse_listen_locator(&own.endpoint)
                        .ok()
                        .and_then(|locator| locator.as_dtls().map(|dtls| dtls.at))
                    {
                        made.listens.push((at, psk.clone()));
                    }
                }
            }
        }
        Ok(made)
    }

    /// Whether any `dtls/` endpoint stated a key, so a link of this value is ever made.
    pub fn carries_any(&self) -> bool {
        !self.dials.is_empty() || !self.listens.is_empty()
    }

    /// The key of the dial of `peer`: its row's, by the text the row holds.
    fn dial_key(&self, peer: DialPeer<'_>) -> Option<&TlsPsk> {
        self.dials
            .iter()
            .find(|own| peer.row() == Some(own.row) && peer.endpoint() == own.endpoint)
            .map(|own| &own.psk)
    }

    /// The key of the port bound at `at`.
    fn listen_key(&self, at: SocketAddr) -> Option<&TlsPsk> {
        self.listens
            .iter()
            .find(|(bound, _)| *bound == at)
            .map(|(_, psk)| psk)
    }
}

/// The channel's key of `psk`: none for one the channel does not hold, which [`HostDtls`] refused
/// when it was made.
fn channel_key(psk: &TlsPsk) -> Result<Psk, LinkOpenError> {
    Psk::new(&psk.key, &psk.identity).map_err(|_| LinkOpenError::Unsupported)
}

impl<U, C> DtlsOpen for HostDtls<U, C>
where
    U: DatagramSocket + 'static,
    C: ClockSource + Clone + 'static,
{
    type Session = DtlsSocket<U, C>;

    type Port = HostPort<U, C>;

    fn dial(&self, at: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Session, LinkOpenError> {
        let psk = channel_key(self.dial_key(peer).ok_or(LinkOpenError::Unsupported)?)?;
        let socket = U::bind(&self.net, dial_bind(self.local, at)).map_err(bind_refused::<U>)?;
        DtlsSocket::begin_dial(socket, at, &psk, self.clock.clone())
    }

    fn listen(&self, at: SocketAddr) -> Result<Self::Port, LinkOpenError> {
        let psk = channel_key(self.listen_key(at).ok_or(LinkOpenError::Unsupported)?)?;
        let socket = U::bind(&self.net, at).map_err(bind_refused::<U>)?;
        let memory = Box::new(PortMemory::new(socket, psk, self.clock.clone()));
        // A key store with no room for the port's cookie key is worth a later try.
        DtlsPort::new(memory).map_err(|_| LinkOpenError::Exhausted)
    }
}
