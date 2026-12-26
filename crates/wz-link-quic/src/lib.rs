// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-link-quic` -- the host's QUIC connections over quinn-proto, for the cooperative runtime's
//! `quic/` links.
//!
//! The links, their dial and their listener are `wz_runtime_coop::quic_link`'s, written once for
//! every QUIC stack. This crate gives what they run over: [`QuicHost`], the stack's
//! [`QuicOpen`], which binds the host's datagram sockets ([`DatagramSocket`]) and runs each
//! connection's state machine in quinn-proto, sans-I/O, its TLS 1.3 handshake made by rustls from
//! the trust of [`QuicTls`], and [`QuicConnection`], one connection read and written as the one
//! stream the link reads.
//!
//! A connection carries upstream's streams as upstream's QUIC link opens them
//! (`io/zenoh-link-commons/src/quic/unicast.rs` @ `struct UniStreams(Vec<quinn::SendStream>);`):
//! the dialer's bidirectional stream carries `Control` and, when the handshake negotiated a stream
//! per priority (`zenoh-ms`), each priority above it has a unidirectional stream of its own, opened
//! in priority order so the peer reads a stream's priority off its index. A read takes each frame
//! whole, behind its length, from one stream before another's, so the link reads every stream as
//! one. A connection that agreed on the datagram companion (`zenoh-mr`, `zenoh-ms-mr`) carries the
//! link's best-effort batches on its datagrams, one batch to each with no length before it, and a
//! read gives each such datagram as a frame behind the length it came without. A connection of
//! datagrams alone (`QuicCarriage::Datagrams`) opens no stream and carries every batch so, as
//! upstream's link of QUIC datagrams does.
//!
//! Every call into a connection or a listener drives its endpoint first: the datagrams the socket
//! holds are handed to quinn-proto, the timers that came due are run, and what the connections
//! have to send is sent. A link's owner reads it in its own loop, so the timers run as often as
//! that loop reads.
//!
//! [`QuicOpen`]: wz_runtime_coop::quic_link::QuicOpen
//! [`DatagramSocket`]: wz_runtime_coop::udp_link::DatagramSocket

#[cfg(test)]
use wz_test_panics as _;

mod tuning;
mod wire;

pub use tuning::QuicTuning;
pub use wire::{QuicConnection, QuicError, QuicListener};
pub use wz_tls_rustls::QuicTls;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::task::Waker;

use quinn_proto::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use quinn_proto::{ClientConfig, ServerConfig, TransportConfig, VarInt};
use wz_runtime_coop::quic_link::QuicOpen;
use wz_runtime_coop::socket_place::SocketPlace;
use wz_runtime_coop::stream_link::{DialPeer, WallClock};
use wz_runtime_coop::udp_link::{placed_socket, DatagramSocket};
use wz_session_core::locator::{QuicCarriage, QuicStreamChoice};
use wz_session_core::qos::Priority;
use wz_session_core::transport_refusal::LinkOpenError;

/// The longest best-effort batch a connection that agreed on the datagram companion puts on a
/// datagram, as upstream's companion link sizes its batches
/// (`io/zenoh-links/zenoh-link-quic_datagram/src/unicast.rs` @
/// `const MIXED_RELIABILITY_MTU: BatchSize = 1_150;`): fixed rather than read off the path, so both
/// ends batch alike whatever each one's path discovery found.
pub const MIXED_RELIABILITY_MTU: usize = 1_150;

/// How many priorities have a unidirectional stream of their own on a connection that carries a
/// stream per priority: every priority but `Control`, which the bidirectional stream carries.
const UNI_STREAMS: u8 = Priority::Background as u8;

/// The TLS the connections of a host's QUIC stack are made with, each link's its endpoint's.
pub trait QuicMaterial {
    /// The TLS a dial of `peer` is made with; `None` for an endpoint whose own material makes none,
    /// whose dial is refused.
    fn of_dial(&self, peer: DialPeer<'_>) -> Option<&QuicTls>;

    /// The TLS the listener of `endpoint`, the text the session listens on in its row `row`, is
    /// made with, as [`Self::of_dial`] answers a dial's.
    fn of_listen(&self, endpoint: &str, row: Option<usize>) -> Option<&QuicTls>;
}

/// One TLS for every link of the stack.
impl QuicMaterial for QuicTls {
    fn of_dial(&self, _peer: DialPeer<'_>) -> Option<&QuicTls> {
        Some(self)
    }

    fn of_listen(&self, _endpoint: &str, _row: Option<usize>) -> Option<&QuicTls> {
        Some(self)
    }
}

/// The QUIC stack of a host: the network its datagram sockets `U` are bound in and the TLS each
/// handshake is made with. Each dial binds a socket of its own; each listener binds the address it
/// is asked for and accepts every connection made to it there.
pub struct QuicHost<U: DatagramSocket, M = QuicTls> {
    net: U::Net,
    tls: M,
    /// What each connection dialled from now on wakes when a call other than its read takes its
    /// input off its socket (`QuicOpen::wake_on_progress`).
    dial_waker: Option<Waker>,
}

impl<U: DatagramSocket, M: QuicMaterial> QuicHost<U, M> {
    /// The stack that binds its sockets in `net` and makes its handshakes with `tls`: a dial's
    /// with the client config of its endpoint's, a listener's with the server config of its own.
    pub fn new(net: U::Net, tls: M) -> Self {
        Self {
            net,
            tls,
            dial_waker: None,
        }
    }
}

/// The wall clock each connection made with `tls` reads its peer's expiry against, where it closes
/// its connections at it (`QuicTls::closing_at_expiry`).
fn expiry_clock(tls: &QuicTls) -> Option<WallClock> {
    tls.expiry_clock().map(|clock| clock.0)
}

impl<U: DatagramSocket + 'static, M: QuicMaterial> QuicOpen for QuicHost<U, M> {
    type Connection = QuicConnection<U>;
    type Listener = QuicListener<U>;

    // A dial without a client config is one the trust cannot make, for good; a socket the host has
    // none of now is worth a later try, as `bind_refused` reads it.
    fn dial(
        &self,
        at: SocketAddr,
        carriage: QuicCarriage,
        peer: DialPeer<'_>,
    ) -> Result<QuicConnection<U>, LinkOpenError> {
        let tls = self.tls.of_dial(peer).ok_or(LinkOpenError::Unsupported)?;
        let client = tls.client().ok_or(LinkOpenError::Unsupported)?;
        let config = client_config(client, transport(carriage, peer.endpoint())?, carriage)?;
        let place = SocketPlace::dialled(peer.endpoint(), at, U::resolve)?;
        let from = place.local().unwrap_or_else(|| unspecified(at));
        let socket = placed_socket::<U>(&self.net, from, &place)?;
        let name = server_name(at, peer);
        QuicConnection::dial(
            socket,
            config,
            at,
            &name,
            carriage.is_datagrams(),
            self.dial_waker.clone(),
            expiry_clock(tls),
        )
    }

    fn listen(
        &self,
        at: SocketAddr,
        carriage: QuicCarriage,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<QuicListener<U>, LinkOpenError> {
        let tls = self
            .tls
            .of_listen(endpoint, row)
            .ok_or(LinkOpenError::Unsupported)?;
        let server = tls.server().ok_or(LinkOpenError::Unsupported)?;
        let config = server_config(server, transport(carriage, endpoint)?, carriage)?;
        let place = SocketPlace::listened(endpoint, U::resolve)?;
        let socket = placed_socket::<U>(&self.net, at, &place)?;
        Ok(QuicListener::new(
            socket,
            config,
            carriage.is_datagrams(),
            expiry_clock(tls),
        ))
    }

    fn wake_on_progress(&mut self, waker: &Waker) {
        self.dial_waker = Some(waker.clone());
    }
}

/// The address a dial of `at` whose endpoint names none binds its socket to: any of its family's,
/// at a port the host chooses.
fn unspecified(at: SocketAddr) -> SocketAddr {
    let any = match at {
        SocketAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        SocketAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    SocketAddr::new(any, 0)
}

/// The name a dial of `at` sends and checks the server's certificate by: the host name the
/// endpoint dialled names, or the address it connects to, as a `tls/` dial checks it.
fn server_name(at: SocketAddr, peer: DialPeer<'_>) -> String {
    match peer.host_name() {
        Some(host) => String::from(host),
        None => at.ip().to_string(),
    }
}

/// The application protocols a link of `carriage` offers, as their ALPN tokens, in upstream's
/// order of preference.
fn alpn(carriage: QuicCarriage) -> Vec<Vec<u8>> {
    carriage
        .offer()
        .into_iter()
        .map(|protocol| protocol.token().to_vec())
        .collect()
}

/// What a connection of `carriage` lets its peer open: on a streamed link the one bidirectional
/// stream, and a unidirectional stream per priority above `Control` unless a stream per priority is
/// off, as upstream sets both (`io/zenoh-link-commons/src/quic/unicast.rs` @
/// `quic_transport_conf.max_concurrent_bidi_streams(1u8.into());`); on a link of datagrams no
/// stream at all (`io/zenoh-link-commons/src/quic/utils.rs` @
/// `self.0.max_concurrent_bidi_streams(0u8.into());`); and what `endpoint`'s text states of its
/// datagrams ([`QuicTuning`]). A value of it no link reads makes none, for good.
fn transport(
    carriage: QuicCarriage,
    endpoint: &str,
) -> Result<Arc<TransportConfig>, LinkOpenError> {
    let (bidi, uni): (u8, u8) = match carriage {
        QuicCarriage::Streams(streams) => match streams.multistream {
            QuicStreamChoice::Disabled => (1, 0),
            QuicStreamChoice::Enabled | QuicStreamChoice::Auto => (1, UNI_STREAMS),
        },
        QuicCarriage::Datagrams => (0, 0),
    };
    let mut transport = TransportConfig::default();
    transport.max_concurrent_bidi_streams(VarInt::from(bidi));
    transport.max_concurrent_uni_streams(VarInt::from(uni));
    let tuning = QuicTuning::of(endpoint).map_err(|_| LinkOpenError::Unsupported)?;
    tuning.apply(&mut transport);
    Ok(Arc::new(transport))
}

/// A dial's quinn config over `transport`: `tls` offering the protocols of `carriage`. A config
/// quinn cannot run QUIC over (no TLS 1.3 suite) is one the trust cannot make.
fn client_config(
    tls: &rustls::ClientConfig,
    transport: Arc<TransportConfig>,
    carriage: QuicCarriage,
) -> Result<ClientConfig, LinkOpenError> {
    let mut tls = tls.clone();
    tls.alpn_protocols = alpn(carriage);
    let crypto = QuicClientConfig::try_from(tls).map_err(|_| LinkOpenError::Unsupported)?;
    let mut config = ClientConfig::new(Arc::new(crypto));
    config.transport_config(transport);
    Ok(config)
}

/// A listener's quinn config, as [`client_config`] makes a dial's.
fn server_config(
    tls: &rustls::ServerConfig,
    transport: Arc<TransportConfig>,
    carriage: QuicCarriage,
) -> Result<Arc<ServerConfig>, LinkOpenError> {
    let mut tls = tls.clone();
    tls.alpn_protocols = alpn(carriage);
    let crypto = QuicServerConfig::try_from(tls).map_err(|_| LinkOpenError::Unsupported)?;
    let mut config = ServerConfig::with_crypto(Arc::new(crypto));
    config.transport_config(transport);
    Ok(Arc::new(config))
}
