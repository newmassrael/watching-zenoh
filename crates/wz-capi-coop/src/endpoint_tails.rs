// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's IP endpoints state in their `#` config, read at the open for the links of
//! this engine on a host: the text each endpoint is handed to the engine as, the keys the open
//! refuses, and the socket buffers an endpoint states for its own links ([`EndpointDials`]).
//!
//! Upstream's runtime reads the connection keys of every endpoint
//! (`commons/zenoh-config/src/connection_retry.rs` @ `if let Some(val) = config.get("exit_on_failure") {`),
//! and each link reads the keys of its own kind as it is made
//! (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @ `if let Some(size) = config.get(TCP_SO_RCV_BUF) {`).
//! The engine holds an endpoint's text in a row of fixed size and reads no `#` part of an IP
//! scheme's, so the open reads the config here and hands the engine the text before it
//! ([`engine_text`]): a key the engine acts on is read into the open's phases or into the dial
//! of the endpoint's links, a key upstream acts on and this engine does not refuses the open by
//! its name ([`uncarried_key`]), and a key no link of upstream's reads changes nothing, as
//! upstream's links pass it over.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::net::SocketAddr;

use wz_runtime_coop::locator_text::parse_listen_locator;
use wz_runtime_coop::session_drive::Locator;
use wz_runtime_coop::stream_link::{DialPeer, StreamDial, StreamListen};
use wz_session_core::locator::{config_span_keys, config_span_value};
use wz_session_core::transport_refusal::LinkOpenError;

/// What upstream does with a key of an IP endpoint's `#` config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reads {
    /// How the endpoint's dial or listen phase is judged and paced, read by the runtime for every
    /// endpoint.
    Connection,
    /// The kernel buffers of a stream link's socket.
    SocketBuffers,
    /// Where a link's socket is bound and how its packets are marked.
    SocketPlace,
    /// A secure link's certificate material and switches.
    Tls,
    /// The close of a secure link when its peer's chain expires.
    Expiry,
    /// How a QUIC connection sizes and sends its datagrams.
    QuicTuning,
}

impl Reads {
    /// Whether this engine's links act on the keys: the connection keys, read into the open's
    /// phases (`crate::open_plan::PlannedOpen::of`), and a stream's socket buffers, given to
    /// the dial and the listen of the endpoint that states them ([`EndpointDials`]).
    const fn acted_on(self) -> bool {
        matches!(self, Self::Connection | Self::SocketBuffers)
    }
}

/// Every IP scheme the engine's locator reader reads.
const IP: &[&str] = &["udp", "tcp", "tls", "ws", "quic", "quic-datagram"];
/// The schemes of a link over a TCP stream's socket.
const STREAM: &[&str] = &["tcp", "tls"];
/// The schemes of a link whose socket upstream binds by `iface` or `bind` and marks by `dscp`
/// (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `let iface = config.get(BIND_INTERFACE);`,
/// `io/zenoh-link-commons/src/quic/socket.rs` @ `dscp: parse_dscp(epconf)?,`).
const BOUND: &[&str] = &["udp", "tcp", "tls", "quic", "quic-datagram"];
/// The schemes of a link sealed by TLS.
const SECURE: &[&str] = &["tls", "quic", "quic-datagram"];

/// The keys of an IP endpoint's `#` config upstream acts on, what each asks for and the schemes
/// whose links read it. The TLS keys are `io/zenoh-link-commons/src/tls.rs`'s
/// (@ `pub const TLS_ROOT_CA_CERTIFICATE_FILE: &str = "root_ca_certificate_file";` and the
/// constants after it), the QUIC keys `io/zenoh-link-commons/src/quic/utils.rs`'s
/// (@ `pub const QUIC_INITIAL_MTU: &str = "initial_mtu";`).
const KEYS: &[(&str, Reads, &[&str])] = &[
    ("exit_on_failure", Reads::Connection, IP),
    ("retry_period_init_ms", Reads::Connection, IP),
    ("retry_period_max_ms", Reads::Connection, IP),
    ("retry_period_increase_factor", Reads::Connection, IP),
    ("so_rcvbuf", Reads::SocketBuffers, STREAM),
    ("so_sndbuf", Reads::SocketBuffers, STREAM),
    ("iface", Reads::SocketPlace, BOUND),
    ("bind", Reads::SocketPlace, BOUND),
    ("dscp", Reads::SocketPlace, BOUND),
    ("root_ca_certificate_file", Reads::Tls, SECURE),
    ("root_ca_certificate_raw", Reads::Tls, SECURE),
    ("root_ca_certificate_base64", Reads::Tls, SECURE),
    ("listen_private_key_file", Reads::Tls, SECURE),
    ("listen_private_key_raw", Reads::Tls, SECURE),
    ("listen_private_key_base64", Reads::Tls, SECURE),
    ("listen_certificate_file", Reads::Tls, SECURE),
    ("listen_certificate_raw", Reads::Tls, SECURE),
    ("listen_certificate_base64", Reads::Tls, SECURE),
    ("connect_private_key_file", Reads::Tls, SECURE),
    ("connect_private_key_raw", Reads::Tls, SECURE),
    ("connect_private_key_base64", Reads::Tls, SECURE),
    ("connect_certificate_file", Reads::Tls, SECURE),
    ("connect_certificate_raw", Reads::Tls, SECURE),
    ("connect_certificate_base64", Reads::Tls, SECURE),
    ("enable_mtls", Reads::Tls, SECURE),
    ("verify_name_on_connect", Reads::Tls, SECURE),
    // Read by the `tls/` listener alone
    // (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @ `.get(config::TLS_HANDSHAKE_TIMEOUT_MS)`).
    ("tls_handshake_timeout_ms", Reads::Tls, &["tls"]),
    ("close_link_on_expiration", Reads::Expiry, SECURE),
    ("initial_mtu", Reads::QuicTuning, &["quic", "quic-datagram"]),
    (
        "mtu_discovery_interval_secs",
        Reads::QuicTuning,
        &["quic", "quic-datagram"],
    ),
    (
        "segmentation_offload",
        Reads::QuicTuning,
        &["quic", "quic-datagram"],
    ),
];

/// The scheme of `endpoint` when it is one of the IP schemes the engine's locator reader reads.
fn ip_scheme(endpoint: &str) -> Option<&str> {
    let (scheme, _) = endpoint.split_once('/')?;
    IP.contains(&scheme).then_some(scheme)
}

/// An IP endpoint cut at its `#` config: its scheme, the text before the config and the config.
/// `None` for an endpoint of another scheme, whose link reads its own config, and for one with no
/// config or an empty one, which upstream's reader refuses as no endpoint
/// (`commons/zenoh-protocol/src/core/endpoint.rs` @
/// `"Endpoints must be of the form <protocol>/<address>[?<metadata>][#<config>]";`) and the
/// engine's reader refuses too.
fn ip_config(endpoint: &str) -> Option<(&str, &str, &str)> {
    let scheme = ip_scheme(endpoint)?;
    let (head, config) = endpoint.split_once('#')?;
    (!config.is_empty()).then_some((scheme, head, config))
}

/// The text the engine is handed for `endpoint`: an IP endpoint's up to its `#` config, which
/// the open reads apart, its `?` metadata kept for the engine's reader; any other as written.
/// Upstream's config starts at the first `#` (`commons/zenoh-protocol/src/core/endpoint.rs` @
/// `let cidx = s.find(CONFIG_SEPARATOR).unwrap_or(s.len());`).
pub fn engine_text(endpoint: &str) -> &str {
    ip_config(endpoint).map_or(endpoint, |(_, head, _)| head)
}

/// The first key of `endpoint`'s `#` config that upstream's link of its scheme, or its runtime,
/// acts on and this engine's links do not, by upstream's name of it: `None` where every key is
/// one the engine acts on or one upstream's link of the scheme reads nowhere either.
pub fn uncarried_key(endpoint: &str) -> Option<&'static str> {
    let (scheme, _, config) = ip_config(endpoint)?;
    config_span_keys(config).find_map(|key| {
        KEYS.iter()
            .find(|(name, _, schemes)| *name == key && schemes.contains(&scheme))
            .filter(|(_, reads, _)| !reads.acted_on())
            .map(|(name, _, _)| *name)
    })
}

/// The kernel buffers of a stream link's socket, in bytes, as a document or an endpoint states
/// them: `None` for a size not stated, which leaves the kernel's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SocketSizes {
    /// The send buffer, `so_sndbuf`.
    pub send: Option<u32>,
    /// The receive buffer, `so_rcvbuf`.
    pub receive: Option<u32>,
}

impl SocketSizes {
    /// These sizes with those `endpoint`'s `#` config states laid over them, as an endpoint's
    /// keys win over its kind's; `None` where it states neither. A size upstream's link cannot read
    /// refuses the link (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @
    /// `.map_err(|_| zerror!("Unknown TCP read buffer size argument: {}", size))?,`), so it is
    /// `Some(Err)` with the key.
    pub fn stated_by(self, endpoint: &str) -> Option<Result<Self, &'static str>> {
        let (_, _, config) = ip_config(endpoint)?;
        let size = |key: &'static str| {
            config_span_value(config, key).map(|value| value.parse::<u32>().map_err(|_| key))
        };
        let (receive, send) = (size("so_rcvbuf"), size("so_sndbuf"));
        if receive.is_none() && send.is_none() {
            return None;
        }
        Some(match (receive.transpose(), send.transpose()) {
            (Ok(receive), Ok(send)) => Ok(Self {
                send: send.or(self.send),
                receive: receive.or(self.receive),
            }),
            (Err(key), _) | (_, Err(key)) => Err(key),
        })
    }
}

/// A stream dial whose endpoints may state socket buffers of their own (`#so_rcvbuf`,
/// `#so_sndbuf`): the dial of such an endpoint, by its row and text, and the listen at its
/// address, go through a dial made with its sizes, and every other through the base dial, made with
/// those of the endpoint's kind. An endpoint whose size upstream's link cannot read has no dial,
/// so its link is refused as [`LinkOpenError::Unsupported`] when it is made, as upstream's link is
/// refused, and the session's other links are made.
///
/// A listen is told apart by the address it binds, which two listeners on one port never share;
/// two that ask the stack for a port (port 0) at one address take the first's sizes.
#[derive(Clone)]
pub struct EndpointDials<D> {
    base: D,
    dials: Vec<OwnDial<D>>,
    listens: Vec<(SocketAddr, Option<D>)>,
}

/// The dial of one endpoint the session dials that stated sizes of its own.
#[derive(Clone)]
struct OwnDial<D> {
    /// The endpoint's row among those the session dials.
    row: usize,
    /// The endpoint's text as the engine is handed it ([`engine_text`]).
    endpoint: String,
    /// The dial made with its sizes, `None` for sizes upstream's link cannot read.
    dial: Option<D>,
}

impl<D> EndpointDials<D> {
    /// `base` for every endpoint.
    pub fn new(base: D) -> Self {
        Self {
            base,
            dials: Vec::new(),
            listens: Vec::new(),
        }
    }

    /// `base` for every endpoint but those of `scheme` among `connect` and `listen` (the plan's
    /// endpoints, in the rows the engine holds them in) that state socket buffers of their own,
    /// whose dial `make` gives for `kind`'s sizes with theirs laid over. A listen whose text
    /// names no address is never asked for, and makes nothing.
    pub fn of(
        base: D,
        scheme: &str,
        kind: SocketSizes,
        connect: &[String],
        listen: &[String],
        make: impl Fn(SocketSizes) -> D,
    ) -> Self {
        let of_scheme = |endpoint: &&String| ip_scheme(endpoint) == Some(scheme);
        let own = |endpoint: &str| kind.stated_by(endpoint).map(|sizes| sizes.ok().map(&make));
        let dials = connect
            .iter()
            .enumerate()
            .filter(|(_, endpoint)| of_scheme(endpoint))
            .filter_map(|(row, endpoint)| {
                own(endpoint).map(|dial| OwnDial {
                    row,
                    endpoint: String::from(engine_text(endpoint)),
                    dial,
                })
            })
            .collect();
        let listens = listen
            .iter()
            .filter(of_scheme)
            .filter_map(|endpoint| {
                let dial = own(endpoint)?;
                match parse_listen_locator(engine_text(endpoint)) {
                    Ok(Locator::Ip(at)) => Some((at.at, dial)),
                    _ => None,
                }
            })
            .collect();
        Self {
            base,
            dials,
            listens,
        }
    }

    /// The dial of `peer`: the endpoint's own where it stated sizes, the base otherwise.
    fn dial_of(&self, peer: DialPeer<'_>) -> Result<&D, LinkOpenError> {
        match self
            .dials
            .iter()
            .find(|own| peer.row() == Some(own.row) && peer.endpoint() == own.endpoint)
        {
            Some(own) => own.dial.as_ref().ok_or(LinkOpenError::Unsupported),
            None => Ok(&self.base),
        }
    }

    /// The dial a listen at `at` binds with, as [`Self::dial_of`].
    fn listen_of(&self, at: SocketAddr) -> Result<&D, LinkOpenError> {
        match self.listens.iter().find(|(own, _)| *own == at) {
            Some((_, dial)) => dial.as_ref().ok_or(LinkOpenError::Unsupported),
            None => Ok(&self.base),
        }
    }
}

impl<D: StreamDial> StreamDial for EndpointDials<D>
where
    D::Stream: 'static,
{
    type Stream = D::Stream;

    const CARRIED: bool = D::CARRIED;

    const IPV6: bool = D::IPV6;

    fn dial(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.base.dial(to)
    }

    fn dial_started(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.base.dial_started(to)
    }

    fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Stream, LinkOpenError> {
        self.dial_of(peer)?.dial_for(to, peer)
    }

    fn dial_started_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
    ) -> Result<Self::Stream, LinkOpenError> {
        self.dial_of(peer)?.dial_started_for(to, peer)
    }

    fn listen(
        &self,
        at: SocketAddr,
    ) -> Result<Box<dyn StreamListen<Stream = Self::Stream>>, LinkOpenError> {
        self.listen_of(at)?.listen(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_runtime_coop::stream_link::NoStream;

    /// An IP endpoint is handed to the engine up to its `#` config, its `?` metadata kept; the
    /// CONTROL is one with no config, handed as written, as is an empty config, which no reader
    /// takes, and an endpoint of another scheme, whose link reads its own config. Turned red by a
    /// text cut elsewhere than at the first `#`, or a `serial/` config cut away.
    #[test]
    fn an_ip_endpoint_is_handed_to_the_engine_without_its_config() {
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447"),
            "tcp/127.0.0.1:7447",
            "CONTROL"
        );
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447#so_rcvbuf=65536"),
            "tcp/127.0.0.1:7447"
        );
        assert_eq!(
            engine_text("quic/127.0.0.1:7447?rel=0#initial_mtu=1300"),
            "quic/127.0.0.1:7447?rel=0"
        );
        assert_eq!(engine_text("tcp/127.0.0.1:7447#"), "tcp/127.0.0.1:7447#");
        assert_eq!(
            engine_text("serial/ttyUSB0#baudrate=115200"),
            "serial/ttyUSB0#baudrate=115200"
        );
    }

    /// The open refuses the first key upstream's link of the endpoint's scheme acts on and this
    /// engine's links do not, by its name; the CONTROL is the keys the engine acts on, and a key
    /// no link of upstream's of that scheme reads passes, as upstream passes it over. Turned red
    /// by a key read for a scheme whose link does not read it, or one of the engine's own keys
    /// refused.
    #[test]
    fn a_key_upstream_acts_on_and_this_engine_does_not_is_named() {
        for carried in [
            "tcp/127.0.0.1:7447",
            "tcp/127.0.0.1:7447#so_rcvbuf=65536;so_sndbuf=65536",
            "tls/127.0.0.1:7447#so_rcvbuf=65536;exit_on_failure=true",
            "udp/127.0.0.1:7447#retry_period_init_ms=250;retry_period_max_ms=4000",
            "ws/127.0.0.1:7447#retry_period_increase_factor=2",
        ] {
            assert_eq!(uncarried_key(carried), None, "CONTROL: {carried}");
        }
        for (endpoint, key) in [
            ("tcp/127.0.0.1:7447#iface=lo", "iface"),
            ("udp/127.0.0.1:7447#bind=127.0.0.1:0", "bind"),
            ("tcp/127.0.0.1:7447#so_rcvbuf=1;dscp=4;iface=lo", "dscp"),
            (
                "tls/127.0.0.1:7447#root_ca_certificate_file=ca.pem",
                "root_ca_certificate_file",
            ),
            (
                "tls/127.0.0.1:7447#tls_handshake_timeout_ms=500",
                "tls_handshake_timeout_ms",
            ),
            (
                "tls/127.0.0.1:7447#close_link_on_expiration=true",
                "close_link_on_expiration",
            ),
            ("quic/127.0.0.1:7447#enable_mtls=true", "enable_mtls"),
            ("quic/127.0.0.1:7447#initial_mtu=1300", "initial_mtu"),
        ] {
            assert_eq!(uncarried_key(endpoint), Some(key), "{endpoint}");
        }
        for passed in [
            "tcp/127.0.0.1:7447#root_ca_certificate_file=ca.pem",
            "udp/127.0.0.1:7447#so_rcvbuf=65536",
            "quic/127.0.0.1:7447#tls_handshake_timeout_ms=500",
            "ws/127.0.0.1:7447#iface=lo",
            "tcp/127.0.0.1:7447#tout=5",
        ] {
            assert_eq!(uncarried_key(passed), None, "{passed}");
        }
    }

    /// An endpoint's sizes are laid over its kind's, each one it states winning, and a size
    /// upstream's link cannot read is named; the CONTROL is an endpoint that states none, which
    /// has no sizes of its own. Turned red by the kind's sizes winning, or a bad size read as none.
    #[test]
    fn an_endpoints_socket_sizes_are_laid_over_its_kinds() {
        let kind = SocketSizes {
            send: Some(1024),
            receive: Some(2048),
        };
        assert_eq!(kind.stated_by("tcp/127.0.0.1:7447"), None, "CONTROL");
        assert_eq!(
            kind.stated_by("tcp/127.0.0.1:7447#exit_on_failure=true"),
            None
        );
        assert_eq!(
            kind.stated_by("tcp/127.0.0.1:7447#so_rcvbuf=8192"),
            Some(Ok(SocketSizes {
                send: Some(1024),
                receive: Some(8192),
            }))
        );
        assert_eq!(
            SocketSizes::default().stated_by("tls/127.0.0.1:7447#so_sndbuf=4096"),
            Some(Ok(SocketSizes {
                send: Some(4096),
                receive: None,
            }))
        );
        assert_eq!(
            kind.stated_by("tcp/127.0.0.1:7447#so_rcvbuf=8192;so_sndbuf=big"),
            Some(Err("so_sndbuf"))
        );
        assert_eq!(
            kind.stated_by("tcp/127.0.0.1:7447#so_rcvbuf=-1"),
            Some(Err("so_rcvbuf"))
        );
    }

    /// A dial that answers by the sizes it was made with: the base's refusal for none, the
    /// stack's exhaustion for a dial made with sizes of its own.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Marked(Option<SocketSizes>);

    impl Marked {
        fn answer(&self) -> LinkOpenError {
            match self.0 {
                Some(_) => LinkOpenError::Exhausted,
                None => LinkOpenError::Refused,
            }
        }
    }

    impl StreamDial for Marked {
        type Stream = NoStream;

        fn dial(&self, _to: SocketAddr) -> Result<NoStream, LinkOpenError> {
            Err(self.answer())
        }

        fn listen(
            &self,
            _at: SocketAddr,
        ) -> Result<Box<dyn StreamListen<Stream = NoStream>>, LinkOpenError> {
            Err(self.answer())
        }
    }

    /// The dial and the listen of an endpoint that states sizes go through the dial made with
    /// them, found by its row and its text or by its address; every other endpoint's, an endpoint
    /// of another scheme's and a dial no row holds go through the base (the CONTROL); an
    /// endpoint whose size upstream cannot read is refused as unsupported. Turned red by an
    /// endpoint found by its text alone, the base taken for an endpoint's own, or a bad size
    /// dialled with the kind's.
    #[test]
    fn an_endpoint_that_states_sizes_is_dialled_and_listened_on_with_them() {
        let to: SocketAddr = "127.0.0.1:7447".parse().expect("an address");
        let kind = SocketSizes {
            send: Some(1024),
            receive: None,
        };
        let connect = [
            "tcp/127.0.0.1:7447",
            "tcp/127.0.0.1:7447#so_rcvbuf=8192",
            "tls/127.0.0.1:7448#so_rcvbuf=4096",
            "tcp/127.0.0.1:7449#so_sndbuf=big",
        ]
        .map(String::from);
        let listen = ["tcp/127.0.0.1:7450#so_sndbuf=4096", "tcp/127.0.0.1:7451"].map(String::from);
        let dials = EndpointDials::of(Marked(None), "tcp", kind, &connect, &listen, |sizes| {
            Marked(Some(sizes))
        });
        assert_eq!(
            dials.dials[0].dial,
            Some(Marked(Some(SocketSizes {
                send: Some(1024),
                receive: Some(8192),
            })))
        );
        let dialled = |peer| dials.dial_for(to, peer).err();
        assert_eq!(
            dialled(DialPeer::in_row("tcp/127.0.0.1:7447", 0)),
            Some(LinkOpenError::Refused),
            "CONTROL: an endpoint that states none"
        );
        assert_eq!(
            dialled(DialPeer::in_row("tcp/127.0.0.1:7447", 1)),
            Some(LinkOpenError::Exhausted)
        );
        assert_eq!(
            dials
                .dial_started_for(to, DialPeer::in_row("tcp/127.0.0.1:7447", 1))
                .err(),
            Some(LinkOpenError::Exhausted)
        );
        assert_eq!(
            dialled(DialPeer::of("tcp/127.0.0.1:7447")),
            Some(LinkOpenError::Refused),
            "a dial no row holds"
        );
        assert_eq!(
            dialled(DialPeer::in_row("tls/127.0.0.1:7448", 2)),
            Some(LinkOpenError::Refused),
            "another scheme's endpoint"
        );
        assert_eq!(
            dialled(DialPeer::in_row("tcp/127.0.0.1:7449", 3)),
            Some(LinkOpenError::Unsupported)
        );
        let listened = |at: &str| dials.listen(at.parse().expect("an address")).err();
        assert_eq!(
            listened("127.0.0.1:7451"),
            Some(LinkOpenError::Refused),
            "CONTROL"
        );
        assert_eq!(listened("127.0.0.1:7450"), Some(LinkOpenError::Exhausted));
    }
}
