// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2590 — the transport a link creates, configured from the locator's
//! `#`-config tail: `iface`, `bind` and `dscp`, the three `zenoh-link-commons`
//! keys (`io/zenoh-link-commons/src/lib.rs` @ `pub const BIND_SOCKET: &str = "bind";`),
//! the two TCP socket buffers R2591 added, and the two quinn transport keys
//! R2598 added.
//!
//! # One resolution, keyed by scheme and side
//!
//! Upstream does not read these keys the same way in every link, and the
//! differences are observable, so [`crate::link_socket::LinkSocket::resolve`] is a table rather than
//! one rule. Each row below is what that link's own config reader does:
//!
//! | link | side | `iface` + `bind` | `bind` resolved | `bind` used | `dscp` | `so_sndbuf`, `so_rcvbuf` | `initial_mtu`, `mtu_discovery_interval_secs`, `segmentation_offload` |
//! |---|---|---|---|---|---|---|---|
//! | tcp | dial | refused | first non-multicast, else unbound | yes | yes | yes | no |
//! | tcp | listen | accepted | same, then ignored | no | yes | yes | no |
//! | tls | dial | refused | first, else an error | yes | yes | yes | no |
//! | tls | listen | accepted | same, then ignored | no | yes | yes | no |
//! | udp | dial | refused | first, else an error | yes | yes | no | no |
//! | udp | listen | accepted | not read | no | yes | no | no |
//! | quic, quic-datagram, udp `rel=1` | both | refused | first, else an error | dial only | yes | no | yes |
//! | ws | both | accepted | not read | no | no | no | no |
//!
//! R3976 put a third key in that column, `segmentation_offload`, which zenoh 1.10.2 added to the
//! same commons `quic` module and which follows the two exactly.
//!
//! R2598 added the last column, and it is the first one that is NOT a socket
//! option: `initial_mtu` and `mtu_discovery_interval_secs` configure quinn's
//! `TransportConfig` rather than the UDP socket beneath it
//! (`io/zenoh-link-commons/src/quic/utils.rs` @ `pub const QUIC_INITIAL_MTU: &str = "initial_mtu";`).
//! They are the QUIC family's alone because they are declared by the commons
//! `quic` module, which no other link's reader reaches. They also have no
//! per-link-kind layer under them, unlike every other column: upstream's config
//! file has `tcp` and `tls` sections and no `quic` one, so
//! [`crate::link_socket::LinkDefaults::for_proto`] answers `NONE` for them and
//! the locator is the
//! only source.
//!
//! R2591 added the buffer column. The two buffer keys are TCP's
//! (`io/zenoh-link-commons/src/lib.rs` @ `pub const TCP_SO_SND_BUF: &str = "so_sndbuf";`),
//! read by `TcpLinkConfig::new` on both sides and by both of tls's configs, and
//! applied to the socket in the same step as the device and the DSCP
//! (`io/zenoh-link-commons/src/tcp.rs` @ `socket.set_send_buffer_size(size)?;`).
//!
//! Sources, by row: tcp reads through `TcpLinkConfig::new`
//! (`io/zenoh-links/zenoh-link-tcp/src/utils.rs`
//! @ `bind_socket = get_tcp_addrs(Address::from(bind_socket_str)).await?.next();`)
//! on both sides, and refuses the pair only in `new_link`
//! (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @ `if let (Some(_), Some(_)) = (config.get(BIND_INTERFACE), config.get(BIND_SOCKET)) {`);
//! `get_tcp_addrs` drops multicast addresses, which is why an all-multicast `bind` dials
//! unbound there. tls builds both of its configs with `get_tls_addr`
//! (`io/zenoh-links/zenoh-link-tls/src/utils.rs`
//! @ `bind_socket = Some(get_tls_addr(&Address::from(bind_socket_str)).await?);`),
//! which fails on an empty lookup. udp reads `bind` only in `new_link_inner`
//! (`io/zenoh-links/zenoh-link-udp/src/unicast.rs`
//! @ `.ok_or_else(|| zerror!("No UDP socket addr found bound to {}", address))?`).
//! quic refuses the pair inside `QuicSocketConfig::new`, which its listener
//! calls too (`io/zenoh-link-commons/src/quic/socket.rs`
//! @ `pub async fn new(epconf: &Config<'a>) -> ZResult<Self> {`). ws reads none
//! of the three; wz honours `iface` on it as it did before R2590, and that is
//! a wz extension this table does not widen.
//!
//! # Applying the options
//!
//! `LinkSocket::configure` sets the device and the DSCP on a socket before it
//! binds or connects, for tokio's `TcpSocket` and `UdpSocket` alike, through
//! the crate-private `SocketOptionTarget` trait. The DSCP value is written as given to `IP_TOS` or
//! `IPV6_TCLASS`, chosen by the family of the address the socket was created
//! for, which is upstream's `set_dscp`
//! (`io/zenoh-link-commons/src/dscp.rs` @ `SocketAddr::V4(_) => socket.into().set_tos(dscp)?,`).
//! On a platform without the option upstream warns and continues, and so does
//! this.

use std::io;
use std::net::SocketAddr;

use wz_session_core::locator::{LinkSocketOptions, Proto};
use wz_session_core::policy::TcpKeepalive;
use wz_session_core::policy_binding::PolicyValue;

/// Which end of a link a socket is being built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkSide {
    /// A socket that connects to a peer.
    Dial,
    /// A socket that accepts peers.
    Listen,
}

/// R2592 — the per-link-kind configuration upstream merges UNDER every
/// endpoint of that kind: the base [`LinkSocket::resolve`] layers a locator's
/// own options over.
///
/// Upstream builds one parameter string per link kind from the zenoh config
/// file (`io/zenoh-link/src/lib.rs` @ `insert_config(LinkKind::Tcp, self.tcp_inspector.inspect_config(config));`)
/// and applies it to every dial and every listen of that kind, whichever path
/// produced the endpoint. wz had no such layer, so a node could set a socket
/// option per locator and never for a whole link kind.
///
/// The keys are exactly the ones upstream's inspectors put there, less the
/// certificate material: `so_rcvbuf` and `so_sndbuf` for tcp
/// (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @ `ps.push((TCP_SO_RCV_BUF, &rx_buffer_size));`)
/// and for tls, `close_link_on_expiration` for tls, quic and quic-datagram, each
/// of whose inspectors renders it from the one `transport/link/tls` section
/// (`io/zenoh-link-commons/src/quic/utils.rs` @ `true => ps.push((TLS_CLOSE_LINK_ON_EXPIRATION, "true")),`),
/// and `file_mask` for unixpipe
/// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/mod.rs` @ `properties.push((config::FILE_ACCESS_MASK, &file_access_mask_));`).
/// Any other key is refused by [`LinkDefaults::set`]: a key upstream never
/// renders into this layer would make the layer a wz-only capability. The tls
/// inspector also renders certificate keys, which reach wz through
/// `TlsDialConfig` / `TlsAcceptConfig` instead.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkDefaults {
    tcp: LinkSocketOptions,
    tls: LinkSocketOptions,
    /// `close_link_on_expiration` of the tls, quic and quic-datagram kinds, in
    /// that order: whether a link of the kind whose locator states none closes
    /// when its peer's certificate chain expires.
    close_link_on_expiration: [Option<bool>; 3],
    /// `file_mask` of the unixpipe kind: the FIFO creation mode of every
    /// unixpipe link whose locator states none.
    unixpipe_file_mask: Option<u32>,
}

/// A link kind upstream gives a configuration of its own, rendered from the
/// config file and merged under every endpoint of that kind
/// (`io/zenoh-link/src/lib.rs` @ `insert_config(LinkKind::Tcp, self.tcp_inspector.inspect_config(config));`).
///
/// Named by the scheme of the kind's endpoints. The kinds upstream renders
/// nothing for (udp, ws and the rest) are not here, so a layer for one of them
/// cannot be asked for at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// `tcp/...`.
    Tcp,
    /// `tls/...`.
    Tls,
    /// `quic/...`.
    Quic,
    /// `quic-datagram/...`, which upstream selects on the `quic` scheme with
    /// `rel=0` and renders a configuration of its own for
    /// (`io/zenoh-link/src/lib.rs` @ `LinkKind::QuicDatagram,`).
    QuicDatagram,
    /// `unixpipe/...`.
    Unixpipe,
}

impl LinkKind {
    /// Every kind, in declaration order.
    pub const ALL: [LinkKind; 5] = [
        LinkKind::Tcp,
        LinkKind::Tls,
        LinkKind::Quic,
        LinkKind::QuicDatagram,
        LinkKind::Unixpipe,
    ];

    /// The kind whose endpoints carry `scheme`, or `None` for a scheme
    /// upstream renders no configuration for.
    pub fn from_scheme(scheme: &str) -> Option<LinkKind> {
        Self::ALL.into_iter().find(|kind| kind.scheme() == scheme)
    }

    /// The scheme of the kind's endpoints.
    pub fn scheme(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Tls => "tls",
            Self::Quic => "quic",
            Self::QuicDatagram => "quic-datagram",
            Self::Unixpipe => "unixpipe",
        }
    }

    /// The keys this kind's layer carries.
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Tcp => &["so_rcvbuf", "so_sndbuf"],
            Self::Tls => &["so_rcvbuf", "so_sndbuf", "close_link_on_expiration"],
            Self::Quic | Self::QuicDatagram => &["close_link_on_expiration"],
            Self::Unixpipe => &["file_mask"],
        }
    }

    /// Where this kind's `close_link_on_expiration` sits in
    /// [`LinkDefaults`]'s table; `None` for a kind without the key.
    fn expiry_slot(self) -> Option<usize> {
        match self {
            Self::Tls => Some(0),
            Self::Quic => Some(1),
            Self::QuicDatagram => Some(2),
            Self::Tcp | Self::Unixpipe => None,
        }
    }

    /// The kind a `proto` endpoint is, when upstream renders a configuration
    /// for it.
    pub fn of_proto(proto: Proto) -> Option<LinkKind> {
        match proto {
            Proto::Tcp => Some(Self::Tcp),
            Proto::Tls => Some(Self::Tls),
            Proto::Quic => Some(Self::Quic),
            Proto::QuicDatagram => Some(Self::QuicDatagram),
            Proto::Udp | Proto::Ws | Proto::UdpReliable => None,
        }
    }
}

impl core::fmt::Display for LinkKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.scheme())
    }
}

/// Why [`LinkDefaults::set`] refused a span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkDefaultsError {
    /// Upstream's inspector for this kind never renders this key.
    KeyNotInLayer {
        /// The link kind named.
        kind: LinkKind,
        /// The key it was given.
        key: String,
    },
    /// A socket key in the layer with an unusable value.
    BadValue(wz_session_core::locator::LocatorParseError),
    /// A unixpipe `file_mask` that is not a `u32`.
    BadFileMask(wz_session_core::locator::UnixpipeLocatorError),
}

impl core::fmt::Display for LinkDefaultsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::KeyNotInLayer { kind, key } => write!(
                f,
                "`{key}` is not a key zenoh's {kind} link configuration carries \
                 (it carries {})",
                kind.keys().join(", ")
            ),
            Self::BadValue(e) => write!(f, "{e:?}"),
            Self::BadFileMask(e) => write!(f, "{e:?}"),
        }
    }
}

impl std::error::Error for LinkDefaultsError {}

impl LinkDefaults {
    /// Layer the `key=value;...` span onto `kind`'s defaults. A key the span
    /// names replaces the one already held; the rest are kept, and a refused
    /// span changes nothing.
    pub fn set(&mut self, kind: LinkKind, span: &str) -> Result<(), LinkDefaultsError> {
        if let Some(key) =
            wz_session_core::locator::config_span_keys(span).find(|k| !kind.keys().contains(k))
        {
            return Err(LinkDefaultsError::KeyNotInLayer {
                kind,
                key: key.to_string(),
            });
        }
        // Every value is read before any is kept, so a span refused for one key keeps none.
        let expiry = kind
            .expiry_slot()
            .map(|slot| {
                wz_session_core::locator::LinkTlsMaterial::from_config_span(span)
                    .map(|material| (slot, material.close_link_on_expiration))
            })
            .transpose()
            .map_err(LinkDefaultsError::BadValue)?;
        match kind {
            LinkKind::Tcp => Self::layer_buffers(&mut self.tcp, span)?,
            LinkKind::Tls => Self::layer_buffers(&mut self.tls, span)?,
            LinkKind::Quic | LinkKind::QuicDatagram => {}
            LinkKind::Unixpipe => {
                let named =
                    wz_session_core::locator::UnixpipeEndpoint::file_mask_from_config_span(span)
                        .map_err(LinkDefaultsError::BadFileMask)?;
                self.unixpipe_file_mask = named.or(self.unixpipe_file_mask);
            }
        }
        if let Some((slot, named)) = expiry {
            self.close_link_on_expiration[slot] = named.or(self.close_link_on_expiration[slot]);
        }
        Ok(())
    }

    /// The layer of the two stream kinds' buffers alone: `tcp` under every `tcp/` link and `tls`
    /// under every `tls/` link, as a document's `transport/link/tcp` and `transport/link/tls`
    /// state them, each buffer one an endpoint's own replaces.
    pub fn of_stream_buffers(
        tcp: wz_session_core::locator_grammar::StreamBuffers,
        tls: wz_session_core::locator_grammar::StreamBuffers,
    ) -> Self {
        let layer = |buffers: wz_session_core::locator_grammar::StreamBuffers| LinkSocketOptions {
            so_sndbuf: buffers.send,
            so_rcvbuf: buffers.receive,
            ..LinkSocketOptions::NONE
        };
        Self {
            tcp: layer(tcp),
            tls: layer(tls),
            ..Self::default()
        }
    }

    /// The `close_link_on_expiration` the layer of `proto`'s kind names, `None`
    /// when it names none or the kind has no such key.
    pub fn close_link_on_expiration(&self, proto: Proto) -> Option<bool> {
        LinkKind::of_proto(proto)
            .and_then(LinkKind::expiry_slot)
            .and_then(|slot| self.close_link_on_expiration[slot])
    }

    /// Whether a `proto` link whose locator tail carries `material` closes when
    /// its peer's certificate chain expires: the tail's own key over its kind's,
    /// as upstream merges an endpoint's parameters over its kind's configuration.
    pub fn closes_on_expiration(
        &self,
        proto: Proto,
        material: &wz_session_core::locator::LinkTlsMaterial,
    ) -> bool {
        material.closes_on_expiration_over(self.close_link_on_expiration(proto))
    }

    /// The two socket buffers of a span onto one kind's socket layer.
    fn layer_buffers(slot: &mut LinkSocketOptions, span: &str) -> Result<(), LinkDefaultsError> {
        let named =
            LinkSocketOptions::from_config_span(span).map_err(LinkDefaultsError::BadValue)?;
        slot.so_rcvbuf = named.so_rcvbuf.or(slot.so_rcvbuf);
        slot.so_sndbuf = named.so_sndbuf.or(slot.so_sndbuf);
        Ok(())
    }

    /// The FIFO creation mode the unixpipe kind's layer names, `None` when it
    /// names none. A locator's own `file_mask` is laid over it, as upstream
    /// merges an endpoint's parameters over its kind's.
    pub fn unixpipe_file_mask(&self) -> Option<u32> {
        self.unixpipe_file_mask
    }

    /// The defaults a `proto` endpoint is layered on; none for a kind without
    /// a layer.
    pub fn for_proto(&self, proto: Proto) -> &LinkSocketOptions {
        match proto {
            Proto::Tcp => &self.tcp,
            Proto::Tls => &self.tls,
            _ => &LinkSocketOptions::NONE,
        }
    }
}

/// The socket options a link applies, after its scheme's reader has run.
///
/// Built only by [`LinkSocket::resolve`] (or [`LinkSocket::NONE`]), so a value
/// in hand has already passed the scheme's refusals and carries a `bind` only
/// where that scheme dials from one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkSocket<'a> {
    iface: Option<&'a str>,
    bind: Option<SocketAddr>,
    dscp: Option<u32>,
    so_sndbuf: Option<u32>,
    so_rcvbuf: Option<u32>,
    initial_mtu: Option<u16>,
    mtu_discovery_interval_secs: Option<u64>,
    segmentation_offload: Option<bool>,
    /// Whether a stream socket is kept alive (`configure_stream`): the build's `tcp-keepalive`
    /// unless [`LinkSocket::keeping_alive`] states another.
    keepalive: TcpKeepalive,
}

/// How a scheme turns a `bind` string into an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BindLookup {
    /// The key is not read.
    NotRead,
    /// The first resolved address that is not multicast; none leaves the
    /// socket unbound (tcp).
    FirstNonMulticast,
    /// The first resolved address; none is an error naming the scheme.
    FirstOrError(&'static str),
}

/// One row of the table in the module documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SchemeReader {
    refuses_iface_with_bind: bool,
    bind: BindLookup,
    reads_dscp: bool,
    reads_buffers: bool,
    /// R2598 — whether this scheme reads the two quinn transport keys. Only the
    /// QUIC family does: they are declared by `zenoh-link-commons`'s `quic`
    /// module, which no other link's reader reaches.
    reads_quic_mtu: bool,
}

impl SchemeReader {
    fn of(proto: Proto, side: LinkSide) -> SchemeReader {
        let dial = side == LinkSide::Dial;
        match proto {
            Proto::Tcp => SchemeReader {
                refuses_iface_with_bind: dial,
                bind: BindLookup::FirstNonMulticast,
                reads_dscp: true,
                reads_buffers: true,
                reads_quic_mtu: false,
            },
            Proto::Tls => SchemeReader {
                refuses_iface_with_bind: dial,
                bind: BindLookup::FirstOrError("TLS"),
                reads_dscp: true,
                reads_buffers: true,
                reads_quic_mtu: false,
            },
            Proto::Udp => SchemeReader {
                refuses_iface_with_bind: dial,
                bind: if dial {
                    BindLookup::FirstOrError("UDP")
                } else {
                    BindLookup::NotRead
                },
                reads_dscp: true,
                reads_buffers: false,
                reads_quic_mtu: false,
            },
            // R2810 — reliable UDP is in this row because it is built by the same
            // QUIC builders, which read the endpoint through the same
            // `QuicSocketConfig::new`
            // (`io/zenoh-links/zenoh-link-udp/src/reliability.rs` @ `} = QuicClientBuilder::new(endpoint).security(false).await?;`).
            // That is also the ONLY route by which a `udp/` locator reaches the
            // two quinn transport keys: the udp crate itself never names them.
            Proto::Quic | Proto::QuicDatagram | Proto::UdpReliable => SchemeReader {
                refuses_iface_with_bind: true,
                bind: BindLookup::FirstOrError("QUIC"),
                reads_dscp: true,
                reads_buffers: false,
                reads_quic_mtu: true,
            },
            Proto::Ws => SchemeReader {
                refuses_iface_with_bind: false,
                bind: BindLookup::NotRead,
                reads_dscp: false,
                reads_buffers: false,
                reads_quic_mtu: false,
            },
        }
    }
}

impl<'a> LinkSocket<'a> {
    /// A socket with no device, no local bind, no DSCP and the kernel's
    /// buffer sizes.
    pub const NONE: LinkSocket<'static> = LinkSocket {
        iface: None,
        bind: None,
        dscp: None,
        so_sndbuf: None,
        so_rcvbuf: None,
        initial_mtu: None,
        mtu_discovery_interval_secs: None,
        segmentation_offload: None,
        keepalive: TcpKeepalive::DEFAULT,
    };

    /// Run `proto`'s reader for `side` over the locator's `options` layered on
    /// `defaults`, this link kind's configured values: refuse what the reader
    /// refuses, resolve `bind` the way it does, and keep only what it applies.
    ///
    /// R2592 — the layering is upstream's, key by key: the per-link-kind
    /// configuration is the base and the endpoint's own parameters overwrite it
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `// Overwrite config with current endpoint parameters`),
    /// before the link's reader sees any of it. So a key the locator names wins,
    /// a key only the defaults name still applies, and every refusal below
    /// judges the merged set. Pass `&LinkSocketOptions::NONE` for no defaults.
    pub async fn resolve(
        options: &'a LinkSocketOptions,
        defaults: &'a LinkSocketOptions,
        proto: Proto,
        side: LinkSide,
    ) -> io::Result<LinkSocket<'a>> {
        let reader = SchemeReader::of(proto, side);
        let iface = options.iface.as_deref().or(defaults.iface.as_deref());
        let bind_key = options.bind.as_deref().or(defaults.bind.as_deref());
        if reader.refuses_iface_with_bind && iface.is_some() && bind_key.is_some() {
            // Upstream's text, formatted the way its `bail!` formats it.
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Using Config options `iface` and `bind` in conjunction is unsupported at this time iface \"bind\"",
            ));
        }
        let bind = match (reader.bind, bind_key) {
            (BindLookup::NotRead, _) | (_, None) => None,
            (BindLookup::FirstNonMulticast, Some(address)) => tokio::net::lookup_host(address)
                .await?
                .find(|addr| !addr.ip().is_multicast()),
            (BindLookup::FirstOrError(scheme), Some(address)) => Some(
                tokio::net::lookup_host(address)
                    .await?
                    .next()
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::AddrNotAvailable,
                            format!("Couldn't resolve {scheme} bind address: {address}"),
                        )
                    })?,
            ),
        };
        Ok(LinkSocket {
            iface,
            bind: if side == LinkSide::Dial { bind } else { None },
            dscp: options.dscp.or(defaults.dscp).filter(|_| reader.reads_dscp),
            so_sndbuf: options
                .so_sndbuf
                .or(defaults.so_sndbuf)
                .filter(|_| reader.reads_buffers),
            so_rcvbuf: options
                .so_rcvbuf
                .or(defaults.so_rcvbuf)
                .filter(|_| reader.reads_buffers),
            // R2598 — the locator ALONE, deliberately, where every key above
            // falls back to the per-link-kind layer. Upstream's config file has
            // `tcp` and `tls` sections and NO `quic` one, so there is no layer
            // for these two to be merged under; `LinkDefaults::for_proto`
            // already answers `NONE` for the QUIC family, so an `.or(defaults)`
            // here would read as a layering that exists and cannot fire.
            initial_mtu: options.initial_mtu.filter(|_| reader.reads_quic_mtu),
            mtu_discovery_interval_secs: options
                .mtu_discovery_interval_secs
                .filter(|_| reader.reads_quic_mtu),
            // R3976 — the same: the locator alone, and the QUIC family's alone, because the key
            // is declared by the commons `quic` module (see the table above).
            segmentation_offload: options
                .segmentation_offload
                .filter(|_| reader.reads_quic_mtu),
            keepalive: TcpKeepalive::DEFAULT,
        })
    }

    /// The device the socket is bound to, if any.
    pub fn iface(&self) -> Option<&'a str> {
        self.iface
    }

    /// The local address a dialing socket binds before it connects, if any.
    pub fn bind(&self) -> Option<SocketAddr> {
        self.bind
    }

    /// The value written to `IP_TOS` / `IPV6_TCLASS`, if any.
    pub fn dscp(&self) -> Option<u32> {
        self.dscp
    }

    /// The `SO_SNDBUF` a stream socket is given, if any.
    pub fn so_sndbuf(&self) -> Option<u32> {
        self.so_sndbuf
    }

    /// The `SO_RCVBUF` a stream socket is given, if any.
    pub fn so_rcvbuf(&self) -> Option<u32> {
        self.so_rcvbuf
    }

    /// R2598 — the maximum UDP payload quinn assumes before MTU discovery, if
    /// this scheme reads one.
    pub fn initial_mtu(&self) -> Option<u16> {
        self.initial_mtu
    }

    /// R2598 — the wait between completed MTU discovery runs, if this scheme
    /// reads one.
    pub fn mtu_discovery_interval_secs(&self) -> Option<u64> {
        self.mtu_discovery_interval_secs
    }

    /// R3976 — whether this side sends with UDP generic segmentation offload, if the locator
    /// said and this scheme reads the key.
    pub fn segmentation_offload(&self) -> Option<bool> {
        self.segmentation_offload
    }

    /// R2598 — write this locator's quinn transport keys onto `transport`, the
    /// SINGLE seam both QUIC endpoint constructors go through.
    ///
    /// Mirrors upstream's `QuicMtuConfig::apply_to_transport`
    /// (`io/zenoh-link-commons/src/quic/utils.rs` @ `fn apply_to_transport(&self, quic_transport_conf: &mut TransportConfig) {`)
    /// call for call, including that a present interval REPLACES the whole
    /// `MtuDiscoveryConfig` rather than editing quinn's default in place.
    ///
    /// ⚠ `mtu_discovery_interval_secs` HAS NO BEHAVIOURAL WITNESS and the
    /// residue is named rather than papered over. quinn exposes no getter for
    /// the discovery config, and the interval only schedules a RE-RUN
    /// (`quinn-proto` @ `let next_mtud_activation = now + self.config.interval;`)
    /// which issues no probes at all on a path already at its ceiling. Measured
    /// on loopback, four arms — default and 1s, with and without discovery
    /// headroom — every one sent exactly 4 probes. quinn tests its own
    /// reactivation against a SYNTHETIC path for the same reason. So this line
    /// is witnessed by construction: it is the only route from the parsed value
    /// to quinn, and deleting it fails to compile the caller rather than
    /// quietly passing a test. `initial_mtu` beside it IS witnessed on the
    /// wire, and on BOTH sides, since a client-only apply still moves the
    /// client's own `max_datagram_size` by the full amount.
    #[cfg(feature = "transport-link-quic")]
    pub(crate) fn apply_quic_transport(&self, transport: &mut quinn::TransportConfig) {
        if let Some(mtu) = self.initial_mtu {
            transport.initial_mtu(mtu);
        }
        if let Some(interval) = self.mtu_discovery_interval_secs {
            let mut discovery = quinn::MtuDiscoveryConfig::default();
            discovery.interval(std::time::Duration::from_secs(interval));
            transport.mtu_discovery_config(Some(discovery));
        }
        // R3976 — upstream applies it beside the MTU keys, on both builders
        // (`io/zenoh-link-commons/src/quic/utils.rs` @ `self.0.enable_segmentation_offload(enabled);`),
        // and only when the locator names it, so quinn's own default (on) stands otherwise.
        if let Some(enabled) = self.segmentation_offload {
            transport.enable_segmentation_offload(enabled);
        }
    }

    /// [`Self::configure`] plus the two buffer sizes, for the TCP socket under
    /// a tcp, tls or ws link. Only a stream socket takes them: the schemes
    /// whose reader keeps the buffers are exactly the ones that build one, so a
    /// datagram socket never needs a buffer setter.
    ///
    /// Gated on the two features whose TCP socket builders call it, the tcp
    /// connect and listen primitives and the ws dial.
    #[cfg(any(feature = "transport-link-tcp", feature = "transport-link-ws"))]
    pub(crate) fn configure_stream(
        &self,
        socket: &tokio::net::TcpSocket,
        family: SocketAddr,
    ) -> io::Result<()> {
        self.configure(socket, family)?;
        if let Some(size) = self.so_sndbuf {
            socket.set_send_buffer_size(size)?;
        }
        if let Some(size) = self.so_rcvbuf {
            socket.set_recv_buffer_size(size)?;
        }
        // As zenoh-pico sets SO_KEEPALIVE on the socket it dials and the one it listens on
        // (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
        // `if (setsockopt(con_socket, SOL_SOCKET, SO_KEEPALIVE, (void *)&flags, sizeof(flags)) < 0) {`);
        // a stream a listener accepts takes the listener's on Linux, the BSDs and Windows alike.
        if self.keepalive == TcpKeepalive::On {
            socket.set_keepalive(true)?;
        }
        Ok(())
    }

    /// The same options with a stream socket kept alive as `keepalive` says: the value of
    /// `tcp-keepalive` in the snapshot of the session that opens it.
    pub fn keeping_alive(mut self, keepalive: TcpKeepalive) -> Self {
        self.keepalive = keepalive;
        self
    }

    /// Set the device and the DSCP on `socket`, created for `family`'s address
    /// family, before it binds or connects.
    pub(crate) fn configure<S: SocketOptionTarget>(
        &self,
        socket: &S,
        family: SocketAddr,
    ) -> io::Result<()> {
        if let Some(iface) = self.iface {
            socket.bind_device(iface)?;
        }
        if let Some(dscp) = self.dscp {
            apply_dscp(socket, family, dscp)?;
        }
        Ok(())
    }

    /// The address a dialing UDP-family socket binds: `bind` when given, else
    /// the unspecified address of the peer's family with an ephemeral port, as
    /// upstream's udp and quic dials do. Gated on those two dialers, its only
    /// callers, so a tcp- or ws-only build carries no dead method.
    #[cfg(any(feature = "transport-link-udp", feature = "transport-link-quic"))]
    pub(crate) fn dial_local_addr(&self, peer: SocketAddr) -> SocketAddr {
        use std::net::{Ipv4Addr, Ipv6Addr};
        self.bind.unwrap_or(match peer {
            SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
        })
    }
}

/// R2791 — write `dscp` to `socket`, on the option of `family`'s address family.
///
/// The ONE place a DSCP reaches a socket. `LinkSocket::configure` calls it for
/// the dial and listen paths, and the UDP multicast constructors call it for
/// their egress socket, which is a path `LinkSocket` cannot answer for: its
/// `LinkSide` is `Dial` or `Listen`, and a multicast link's sending half is
/// neither. Upstream marks exactly that half
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `set_dscp(&ucast_sock, *mcast_addr, dscp)?;`),
/// keying the option off the GROUP address rather than the local one, which is
/// why `family` is the caller's choice and not read back off the socket.
pub(crate) fn apply_dscp<S: SocketOptionTarget>(
    socket: &S,
    family: SocketAddr,
    dscp: u32,
) -> io::Result<()> {
    match family {
        SocketAddr::V4(_) => socket.set_dscp_v4(dscp),
        SocketAddr::V6(_) => socket.set_dscp_v6(dscp),
    }
}

/// A socket [`LinkSocket::configure`] can set options on.
pub(crate) trait SocketOptionTarget {
    fn bind_device(&self, iface: &str) -> io::Result<()>;
    fn set_dscp_v4(&self, dscp: u32) -> io::Result<()>;
    fn set_dscp_v6(&self, dscp: u32) -> io::Result<()>;
}

/// The platform set on which tokio offers `set_tos_v4`, and the warning
/// upstream gives outside it.
macro_rules! dscp_v4 {
    ($socket:expr, $dscp:expr) => {{
        #[cfg(not(any(
            target_os = "fuchsia",
            target_os = "redox",
            target_os = "solaris",
            target_os = "illumos",
            target_os = "haiku",
            target_os = "wasi",
        )))]
        {
            $socket.set_tos_v4($dscp)
        }
        #[cfg(any(
            target_os = "fuchsia",
            target_os = "redox",
            target_os = "solaris",
            target_os = "illumos",
            target_os = "haiku",
            target_os = "wasi",
        ))]
        {
            let _ = ($socket, $dscp);
            log::warn!(
                "IPv4 DSCP is unsupported on platform {}",
                std::env::consts::OS
            );
            Ok(())
        }
    }};
}

/// The platform set on which tokio offers `set_tclass_v6`, and the warning
/// upstream gives outside it.
macro_rules! dscp_v6 {
    ($socket:expr, $dscp:expr) => {{
        #[cfg(any(
            target_os = "android",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "fuchsia",
            target_os = "linux",
            target_os = "macos",
            target_os = "netbsd",
            target_os = "openbsd",
            target_os = "cygwin",
        ))]
        {
            $socket.set_tclass_v6($dscp)
        }
        #[cfg(not(any(
            target_os = "android",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "fuchsia",
            target_os = "linux",
            target_os = "macos",
            target_os = "netbsd",
            target_os = "openbsd",
            target_os = "cygwin",
        )))]
        {
            let _ = ($socket, $dscp);
            log::warn!(
                "IPv6 DSCP is unsupported on platform {}",
                std::env::consts::OS
            );
            Ok(())
        }
    }};
}

impl SocketOptionTarget for tokio::net::TcpSocket {
    fn bind_device(&self, iface: &str) -> io::Result<()> {
        crate::iface_bind::bind_socket_to_device(self, iface)
    }
    fn set_dscp_v4(&self, dscp: u32) -> io::Result<()> {
        dscp_v4!(self, dscp)
    }
    fn set_dscp_v6(&self, dscp: u32) -> io::Result<()> {
        dscp_v6!(self, dscp)
    }
}

impl SocketOptionTarget for tokio::net::UdpSocket {
    fn bind_device(&self, iface: &str) -> io::Result<()> {
        crate::iface_bind::bind_socket_to_device(self, iface)
    }
    fn set_dscp_v4(&self, dscp: u32) -> io::Result<()> {
        dscp_v4!(self, dscp)
    }
    fn set_dscp_v6(&self, dscp: u32) -> io::Result<()> {
        dscp_v6!(self, dscp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(iface: Option<&str>, bind: Option<&str>, dscp: Option<u32>) -> LinkSocketOptions {
        LinkSocketOptions {
            iface: iface.map(str::to_string),
            bind: bind.map(str::to_string),
            dscp,
            ..LinkSocketOptions::NONE
        }
    }

    /// A locator's options resolved with no per-link-kind defaults under them.
    async fn resolve_alone(
        options: &LinkSocketOptions,
        proto: Proto,
        side: LinkSide,
    ) -> io::Result<LinkSocket<'_>> {
        LinkSocket::resolve(options, &LinkSocketOptions::NONE, proto, side).await
    }

    /// The layer of a document's two stream kinds is the layer their spans give, each pair under
    /// its own kind and nothing under another: the typed door and the span door cannot set a
    /// buffer apart. Turned red by a pair laid under the other kind, or by a send buffer read as a
    /// receive one.
    #[test]
    fn the_stream_kinds_buffers_are_the_layer_their_spans_give() {
        use wz_session_core::locator_grammar::StreamBuffers;

        let typed = LinkDefaults::of_stream_buffers(
            StreamBuffers {
                send: Some(8192),
                receive: Some(4096),
            },
            StreamBuffers {
                send: None,
                receive: Some(16384),
            },
        );
        let mut spans = LinkDefaults::default();
        spans
            .set(LinkKind::Tcp, "so_rcvbuf=4096;so_sndbuf=8192")
            .unwrap();
        spans.set(LinkKind::Tls, "so_rcvbuf=16384").unwrap();
        assert_eq!(typed, spans);
        assert_eq!(typed.for_proto(Proto::Udp), &LinkSocketOptions::NONE);
        assert_eq!(
            LinkDefaults::of_stream_buffers(StreamBuffers::NONE, StreamBuffers::NONE),
            LinkDefaults::default()
        );
    }

    /// R2592 — the defaults layer: a key only the defaults name applies, a key
    /// the locator names wins, keys merge one by one, and a kind's defaults
    /// reach only that kind. These are the four cases measured on zenohd with
    /// `--cfg transport/link/tcp/...` before the layer was built.
    #[tokio::test]
    async fn a_locator_key_wins_over_its_kinds_default_key_by_key() {
        let mut defaults = LinkDefaults::default();
        defaults
            .set(LinkKind::Tcp, "so_rcvbuf=4096;so_sndbuf=8192")
            .unwrap();
        let tcp = defaults.for_proto(Proto::Tcp);

        let silent = LinkSocketOptions::NONE;
        let alone = LinkSocket::resolve(&silent, tcp, Proto::Tcp, LinkSide::Dial)
            .await
            .unwrap();
        assert_eq!(
            (alone.so_rcvbuf(), alone.so_sndbuf()),
            (Some(4096), Some(8192))
        );

        let own = LinkSocketOptions {
            so_rcvbuf: Some(16384),
            ..LinkSocketOptions::NONE
        };
        let merged = LinkSocket::resolve(&own, tcp, Proto::Tcp, LinkSide::Listen)
            .await
            .unwrap();
        assert_eq!(
            (merged.so_rcvbuf(), merged.so_sndbuf()),
            (Some(16384), Some(8192))
        );

        assert_eq!(defaults.for_proto(Proto::Tls), &LinkSocketOptions::NONE);
        assert_eq!(defaults.for_proto(Proto::Udp), &LinkSocketOptions::NONE);
    }

    /// R2592 — the layer carries only what upstream's inspectors render into
    /// it, and only for the kinds that have one.
    #[test]
    fn the_defaults_layer_refuses_what_upstream_never_puts_there() {
        let mut defaults = LinkDefaults::default();
        assert_eq!(
            defaults.set(LinkKind::Tcp, "so_rcvbuf=4096;bind=127.0.0.1:0"),
            Err(LinkDefaultsError::KeyNotInLayer {
                kind: LinkKind::Tcp,
                key: "bind".to_string(),
            })
        );
        // A kind upstream renders nothing for has no layer to name.
        assert_eq!(LinkKind::from_scheme("udp"), None);
        assert_eq!(LinkKind::from_scheme("ws"), None);
        assert!(matches!(
            defaults.set(LinkKind::Tls, "so_sndbuf=lots"),
            Err(LinkDefaultsError::BadValue(_))
        ));
        // A socket key is not the unixpipe kind's, nor its key a tcp one.
        assert_eq!(
            defaults.set(LinkKind::Unixpipe, "so_rcvbuf=4096"),
            Err(LinkDefaultsError::KeyNotInLayer {
                kind: LinkKind::Unixpipe,
                key: "so_rcvbuf".to_string(),
            })
        );
        assert_eq!(
            defaults.set(LinkKind::Tcp, "file_mask=416"),
            Err(LinkDefaultsError::KeyNotInLayer {
                kind: LinkKind::Tcp,
                key: "file_mask".to_string(),
            })
        );
        assert!(matches!(
            defaults.set(LinkKind::Unixpipe, "file_mask=0o600"),
            Err(LinkDefaultsError::BadFileMask(_))
        ));
        assert_eq!(
            defaults,
            LinkDefaults::default(),
            "a refused span changes nothing"
        );
        // A second span layers over the first rather than replacing it.
        defaults.set(LinkKind::Tls, "so_sndbuf=8192").unwrap();
        defaults.set(LinkKind::Tls, "so_rcvbuf=4096").unwrap();
        assert_eq!(
            defaults.for_proto(Proto::Tls),
            &LinkSocketOptions {
                so_rcvbuf: Some(4096),
                so_sndbuf: Some(8192),
                ..LinkSocketOptions::NONE
            }
        );
    }

    /// The unixpipe kind's layer carries `file_mask`: absent until a span names
    /// it, the latest span's value once one does, and nothing on any other kind.
    #[test]
    fn the_unixpipe_layer_carries_the_file_mask() {
        let mut defaults = LinkDefaults::default();
        assert_eq!(defaults.unixpipe_file_mask(), None);
        defaults.set(LinkKind::Unixpipe, "file_mask=438").unwrap();
        assert_eq!(defaults.unixpipe_file_mask(), Some(438));
        // A span that does not name the key keeps the one held.
        defaults.set(LinkKind::Unixpipe, "").unwrap();
        assert_eq!(defaults.unixpipe_file_mask(), Some(438));
        defaults.set(LinkKind::Unixpipe, "file_mask=416").unwrap();
        assert_eq!(defaults.unixpipe_file_mask(), Some(416));
        assert_eq!(defaults.for_proto(Proto::Tcp), &LinkSocketOptions::NONE);
    }

    /// `close_link_on_expiration` is a layer of each certificate-bearing kind
    /// apart: a kind that names it arms its own links and no other kind's, the
    /// locator's own key wins over it either way, and a kind without the key
    /// refuses it.
    #[test]
    fn each_certificate_kind_carries_its_own_expiry_flag() {
        use wz_session_core::locator::LinkTlsMaterial;
        let silent = LinkTlsMaterial::NONE;
        let mut defaults = LinkDefaults::default();
        for proto in [Proto::Tls, Proto::Quic, Proto::QuicDatagram] {
            assert_eq!(defaults.close_link_on_expiration(proto), None);
            assert!(!defaults.closes_on_expiration(proto, &silent));
        }

        defaults
            .set(LinkKind::Quic, "close_link_on_expiration=true")
            .unwrap();
        assert!(defaults.closes_on_expiration(Proto::Quic, &silent));
        assert!(!defaults.closes_on_expiration(Proto::Tls, &silent));
        assert!(!defaults.closes_on_expiration(Proto::QuicDatagram, &silent));
        // The reliable udp link is quic underneath and upstream's reader of it
        // discards the key, so no kind's layer reaches it.
        assert!(!defaults.closes_on_expiration(Proto::UdpReliable, &silent));

        let own_off = LinkTlsMaterial {
            close_link_on_expiration: Some(false),
            ..LinkTlsMaterial::NONE
        };
        assert!(!defaults.closes_on_expiration(Proto::Quic, &own_off));
        let own_on = LinkTlsMaterial {
            close_link_on_expiration: Some(true),
            ..LinkTlsMaterial::NONE
        };
        assert!(defaults.closes_on_expiration(Proto::Tls, &own_on));

        // The tls kind carries the flag beside its buffers, in one span.
        defaults
            .set(
                LinkKind::Tls,
                "so_rcvbuf=4096;close_link_on_expiration=true",
            )
            .unwrap();
        assert!(defaults.closes_on_expiration(Proto::Tls, &silent));
        assert_eq!(defaults.for_proto(Proto::Tls).so_rcvbuf, Some(4096));

        let before = defaults.clone();
        assert!(matches!(
            defaults.set(LinkKind::QuicDatagram, "close_link_on_expiration=yes"),
            Err(LinkDefaultsError::BadValue(_))
        ));
        assert_eq!(
            defaults.set(LinkKind::Tcp, "close_link_on_expiration=true"),
            Err(LinkDefaultsError::KeyNotInLayer {
                kind: LinkKind::Tcp,
                key: "close_link_on_expiration".to_string(),
            })
        );
        // A tls span whose buffer is refused keeps its flag out too.
        assert!(defaults
            .set(
                LinkKind::Tls,
                "so_rcvbuf=big;close_link_on_expiration=false",
            )
            .is_err());
        assert_eq!(defaults, before, "a refused span changes nothing");
    }

    /// Every kind is named by its scheme and back, so a `--link-config` kind
    /// and the layer it reaches cannot disagree.
    #[test]
    fn every_link_kind_is_named_by_its_scheme() {
        for kind in LinkKind::ALL {
            assert_eq!(LinkKind::from_scheme(kind.scheme()), Some(kind));
            assert_eq!(kind.to_string(), kind.scheme());
            assert!(!kind.keys().is_empty(), "{kind} carries no key");
        }
    }

    const ALL: [Proto; 7] = [
        Proto::Tcp,
        Proto::Tls,
        Proto::Udp,
        Proto::Quic,
        Proto::QuicDatagram,
        Proto::UdpReliable,
        Proto::Ws,
    ];

    /// R2810 — `ALL` is every `Proto`, held by an exhaustive `match`: the
    /// sweeps below claim to cover every scheme, and a hand-written array
    /// only does so until the enum grows. It grew by one this round, and the
    /// array would have gone on sweeping six.
    #[test]
    fn all_is_every_proto() {
        fn _adding_a_proto_must_not_compile_until_all_is_updated(proto: Proto) {
            match proto {
                Proto::Tcp
                | Proto::Tls
                | Proto::Udp
                | Proto::Quic
                | Proto::QuicDatagram
                | Proto::UdpReliable
                | Proto::Ws => {}
            }
        }
        for (i, proto) in ALL.iter().enumerate() {
            assert!(!ALL[..i].contains(proto), "{proto:?} listed twice");
        }
    }

    /// The `iface` + `bind` refusal lands exactly on upstream's five rows:
    /// every unicast dial except ws, and the quic listeners.
    #[tokio::test]
    async fn iface_with_bind_is_refused_where_upstream_refuses_it() {
        let both = options(Some("lo"), Some("127.0.0.1:0"), None);
        for proto in ALL {
            for side in [LinkSide::Dial, LinkSide::Listen] {
                let refused = resolve_alone(&both, proto, side).await.is_err();
                let expected = match (proto, side) {
                    (Proto::Ws, _) => false,
                    (Proto::Quic | Proto::QuicDatagram | Proto::UdpReliable, _) => true,
                    (_, LinkSide::Dial) => true,
                    (_, LinkSide::Listen) => false,
                };
                assert_eq!(refused, expected, "{proto:?} {side:?}");
            }
        }
    }

    /// `bind` reaches only dials, and never ws; `dscp` reaches every side of
    /// every scheme but ws.
    #[tokio::test]
    async fn bind_reaches_dials_only_and_dscp_every_scheme_but_ws() {
        let opts = options(None, Some("127.0.0.1:4000"), Some(0x10));
        let local: SocketAddr = "127.0.0.1:4000".parse().unwrap();
        for proto in ALL {
            for side in [LinkSide::Dial, LinkSide::Listen] {
                let socket = resolve_alone(&opts, proto, side).await.unwrap();
                let bound = side == LinkSide::Dial && proto != Proto::Ws;
                assert_eq!(socket.bind(), bound.then_some(local), "{proto:?} {side:?}");
                let marked = proto != Proto::Ws;
                assert_eq!(socket.dscp(), marked.then_some(0x10), "{proto:?} {side:?}");
            }
        }
    }

    /// R2591 — the TCP buffer keys reach tcp and tls, on both sides, and no
    /// other scheme.
    #[tokio::test]
    async fn the_buffer_keys_reach_tcp_and_tls_on_both_sides_only() {
        let opts = LinkSocketOptions {
            so_sndbuf: Some(8192),
            so_rcvbuf: Some(4096),
            ..LinkSocketOptions::NONE
        };
        for proto in ALL {
            for side in [LinkSide::Dial, LinkSide::Listen] {
                let socket = resolve_alone(&opts, proto, side).await.unwrap();
                let stream = matches!(proto, Proto::Tcp | Proto::Tls);
                assert_eq!(
                    socket.so_sndbuf(),
                    stream.then_some(8192),
                    "{proto:?} {side:?}"
                );
                assert_eq!(
                    socket.so_rcvbuf(),
                    stream.then_some(4096),
                    "{proto:?} {side:?}"
                );
            }
        }
    }

    /// R2598 — the two quinn transport keys reach the QUIC family on both
    /// sides and NO other scheme, swept over every `Proto` rather than a list.
    ///
    /// Both sides matter and the asymmetry is why this asserts them separately:
    /// each endpoint's own `initial_mtu` governs what THAT endpoint may send,
    /// so a build applying it on the dial alone still moves the dialer's own
    /// `max_datagram_size` by the full amount — measured on loopback before
    /// this test was written, which is exactly the half-build a dial-only
    /// assertion would have waved through.
    #[tokio::test]
    async fn the_quic_transport_keys_reach_the_quic_family_on_both_sides_only() {
        let opts = LinkSocketOptions {
            initial_mtu: Some(1400),
            mtu_discovery_interval_secs: Some(30),
            // R3976 — the third key of the module rides with the two.
            segmentation_offload: Some(false),
            ..LinkSocketOptions::NONE
        };
        for proto in ALL {
            for side in [LinkSide::Dial, LinkSide::Listen] {
                let socket = resolve_alone(&opts, proto, side).await.unwrap();
                let quic = matches!(
                    proto,
                    Proto::Quic | Proto::QuicDatagram | Proto::UdpReliable
                );
                assert_eq!(
                    socket.initial_mtu(),
                    quic.then_some(1400),
                    "{proto:?} {side:?}"
                );
                assert_eq!(
                    socket.mtu_discovery_interval_secs(),
                    quic.then_some(30),
                    "{proto:?} {side:?}"
                );
                assert_eq!(
                    socket.segmentation_offload(),
                    quic.then_some(false),
                    "{proto:?} {side:?}"
                );
            }
        }
    }

    /// R2598 — these two keys have NO per-link-kind layer under them, unlike
    /// every other key this resolver carries.
    ///
    /// Upstream's config file has `tcp` and `tls` sections and no `quic` one,
    /// so there is nowhere for a default to come from. The assertion is that a
    /// silent locator stays silent even when a defaults value is handed in:
    /// were `resolve` to fall back the way it does for `dscp`, this reads the
    /// planted value back and fails.
    #[tokio::test]
    async fn the_quic_transport_keys_have_no_defaults_layer_to_fall_back_to() {
        let planted = LinkSocketOptions {
            initial_mtu: Some(9000),
            mtu_discovery_interval_secs: Some(7),
            segmentation_offload: Some(false),
            ..LinkSocketOptions::NONE
        };
        for proto in [Proto::Quic, Proto::QuicDatagram, Proto::UdpReliable] {
            let socket =
                LinkSocket::resolve(&LinkSocketOptions::NONE, &planted, proto, LinkSide::Dial)
                    .await
                    .unwrap();
            assert_eq!(socket.initial_mtu(), None, "{proto:?}");
            assert_eq!(socket.mtu_discovery_interval_secs(), None, "{proto:?}");
            assert_eq!(socket.segmentation_offload(), None, "{proto:?}");
        }
    }

    /// R2591 — the buffers land on the socket: the kernel reports back twice
    /// what was set, its documented doubling (`man 7 socket`, `SO_SNDBUF`),
    /// which is also what `ss` showed for zenohd's own socket.
    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn the_buffers_are_the_ones_the_kernel_reports_back() {
        let opts = LinkSocketOptions {
            so_sndbuf: Some(8192),
            so_rcvbuf: Some(4096),
            ..LinkSocketOptions::NONE
        };
        let socket = resolve_alone(&opts, Proto::Tcp, LinkSide::Dial)
            .await
            .unwrap();
        let tcp = tokio::net::TcpSocket::new_v4().unwrap();
        socket
            .configure_stream(&tcp, "127.0.0.1:1".parse().unwrap())
            .unwrap();
        assert_eq!(tcp.send_buffer_size().unwrap(), 2 * 8192);
        assert_eq!(tcp.recv_buffer_size().unwrap(), 2 * 4096);
    }

    /// tcp drops a multicast `bind` and dials unbound; tls keeps it, and the
    /// OS refuses it at bind time, as upstream's two readers do.
    #[tokio::test]
    async fn a_multicast_bind_is_dropped_by_tcp_only() {
        let opts = options(None, Some("224.0.0.1:0"), None);
        let tcp = resolve_alone(&opts, Proto::Tcp, LinkSide::Dial)
            .await
            .unwrap();
        assert_eq!(tcp.bind(), None);
        let tls = resolve_alone(&opts, Proto::Tls, LinkSide::Dial)
            .await
            .unwrap();
        assert_eq!(tls.bind(), Some("224.0.0.1:0".parse().unwrap()));
    }

    /// The listener side of udp does not look `bind` up, so an unresolvable
    /// one does not fail it; tcp's listener does look it up.
    #[tokio::test]
    async fn only_the_readers_that_look_bind_up_can_fail_on_it() {
        let opts = options(None, Some("no-such-host.invalid:0"), None);
        assert!(resolve_alone(&opts, Proto::Udp, LinkSide::Listen)
            .await
            .is_ok());
        assert!(resolve_alone(&opts, Proto::Ws, LinkSide::Dial)
            .await
            .is_ok());
        assert!(resolve_alone(&opts, Proto::Tcp, LinkSide::Listen)
            .await
            .is_err());
        assert!(resolve_alone(&opts, Proto::Udp, LinkSide::Dial)
            .await
            .is_err());
    }

    /// The DSCP a socket carries is the one the kernel reports back, on the
    /// option of the socket's own family.
    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn dscp_is_written_to_the_option_of_the_sockets_family() {
        let opts = options(None, None, Some(0x28));
        let socket = resolve_alone(&opts, Proto::Tcp, LinkSide::Dial)
            .await
            .unwrap();
        let v4 = tokio::net::TcpSocket::new_v4().unwrap();
        socket
            .configure(&v4, "127.0.0.1:1".parse().unwrap())
            .unwrap();
        assert_eq!(v4.tos_v4().unwrap(), 0x28);
        let v6 = tokio::net::UdpSocket::bind("[::1]:0").await.unwrap();
        socket.configure(&v6, "[::1]:1".parse().unwrap()).unwrap();
        assert_eq!(v6.tclass_v6().unwrap(), 0x28);
    }
}
