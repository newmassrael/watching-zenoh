// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's IP endpoints state in their `#` config, read at the open for the links of
//! this engine on a host: the text each endpoint is handed to the engine as, and the keys the open
//! refuses.
//!
//! Upstream's runtime reads the connection keys of every endpoint
//! (`commons/zenoh-config/src/connection_retry.rs` @ `if let Some(val) = config.get("exit_on_failure") {`),
//! and each link reads the keys of its own kind as it is made
//! (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @ `if let Some(size) = config.get(TCP_SO_RCV_BUF) {`).
//! The engine's locator reader reads of an IP scheme's `#` part the keys its dial or its listener
//! applies alone, a stream's socket buffers (`wz_runtime_coop::stream_link::endpoint_buffers`) and
//! where a link's socket is placed (`wz_runtime_coop::socket_place`) among them, so
//! the open reads the rest of the config here and hands the engine the text with those pairs alone
//! ([`engine_text`]): a key the open acts on is read into its phases, a key upstream acts on and
//! this engine does not refuses the open by its name ([`uncarried_key`]), and a key no link of
//! upstream's reads refuses the open of a sealed link ([`admits_keys`]) and is handed on of any
//! other's, for the engine's open to tell.

use alloc::borrow::Cow;
use alloc::string::String;

use wz_session_core::locator::config_span_keys;

/// What upstream does with a key of an IP endpoint's `#` config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reads {
    /// Whether the endpoint's dial or listen phase fails the open, read by the runtime for every
    /// endpoint.
    Connection,
    /// The waits between the tries of the endpoint, read by the runtime for every endpoint, and
    /// by the endpoint's own link here (`LinkSettings::read_endpoint_config`), each link its own,
    /// where the build states the times of a link (`link-times`).
    Retry,
    /// The times of the endpoint's link, keys of wz's own that no upstream reads: its dial after a
    /// loss, a message's total wait for room and its wait with no progress, read as
    /// [`Self::Retry`]'s are.
    LinkTimes,
    /// The kernel buffers of a stream link's socket, which the engine's locator reader reads.
    SocketBuffers,
    /// Where a link's socket is bound and how its packets are marked, which the engine's locator
    /// reader reads and its stack applies (`wz_runtime_coop::socket_place`) where the build places a
    /// link's socket (`link-socket-place`).
    SocketPlace,
    /// The interface a `udp/` link's socket is bound by whatever the build, which the engine's locator reader reads
    /// and its stack binds the socket by as the session's `udp-interface-bind` says
    /// (`wz_runtime_coop::udp_link::dial_socket`, `wz_runtime_coop::udp_link::listen_socket`).
    Interface,
    /// A secure link's certificate material and switches.
    Tls,
    /// The close of a secure link when its peer's chain expires.
    Expiry,
    /// How a QUIC connection sizes and sends its datagrams.
    QuicTuning,
    /// How the endpoint's links batch, keys of wz's own that no link of upstream's reads: their
    /// batch (`wz_session_core::locator_grammar::BATCH_SIZE_KEY`) and whether they batch at all
    /// (`wz_session_core::locator_grammar::BATCHING_KEY`). The engine states them for the
    /// endpoint's links where the build states links apart from the session (`link-settings`).
    LinkBatch,
}

impl Reads {
    /// Whether this engine's links of `scheme` act on the keys: the connection keys, read into the
    /// open's phases (`crate::open_plan::PlannedOpen::of`), a stream's socket buffers and a `udp/`
    /// socket's interface, which the engine reads itself ([`Self::handed`]), an endpoint's batch
    /// where the build states links apart from the session, its waits and its link's times where
    /// the build states those, and a `tls/` or a `quic/` endpoint's own material, which the open
    /// lays over the session's (`crate::secure_material::endpoint_tls`), where the build has the
    /// link, with its close at the peer's expiry where the build closes a link at it, how a
    /// `quic/` endpoint's connections size and send their datagrams, which its host reads off the
    /// text (`wz_link_quic::QuicTuning`), and where a link's socket is bound and how it is marked
    /// where the build places it. Any key of a build without its link is refused by its name.
    fn acted_on(self, scheme: &str) -> bool {
        match self {
            Self::Connection | Self::SocketBuffers | Self::Interface => true,
            Self::Retry | Self::LinkTimes => cfg!(feature = "link-times"),
            Self::LinkBatch => cfg!(feature = "link-settings"),
            Self::Tls | Self::QuicTuning => secure_link(scheme),
            Self::Expiry => {
                secure_link(scheme)
                    && cfg!(all(feature = "link-expiry", not(feature = "tls-mbedtls")))
            }
            Self::SocketPlace => cfg!(feature = "link-socket-place"),
        }
    }

    /// Whether the keys stay in the text the engine is handed, for its locator reader to read.
    const fn handed(self) -> bool {
        matches!(
            self,
            Self::SocketBuffers | Self::Interface | Self::LinkBatch | Self::QuicTuning
        ) || (cfg!(feature = "link-times") && matches!(self, Self::Retry | Self::LinkTimes))
            || (cfg!(feature = "link-socket-place") && matches!(self, Self::SocketPlace))
    }
}

/// Whether the build has the link of `scheme`, one of [`SECURE`].
fn secure_link(scheme: &str) -> bool {
    const BUILT: [(&str, bool); 3] = [
        (
            "tls",
            cfg!(any(feature = "tls-mbedtls", feature = "tls-rustls")),
        ),
        ("quic", cfg!(feature = "quic")),
        ("quic-datagram", cfg!(feature = "quic-datagram")),
    ];
    BUILT.contains(&(scheme, true))
}

/// Every IP scheme the engine's locator reader reads.
const IP: &[&str] = &["udp", "tcp", "tls", "ws", "quic", "quic-datagram"];
/// The schemes of a link over a TCP stream's socket.
const STREAM: &[&str] = &["tcp", "tls"];
/// The schemes of a link whose socket upstream binds by `iface` or `bind` and marks by `dscp`
/// (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `let iface = config.get(BIND_INTERFACE);`,
/// `io/zenoh-link-commons/src/quic/socket.rs` @ `dscp: parse_dscp(epconf)?,`).
const BOUND: &[&str] = &["udp", "tcp", "tls", "quic", "quic-datagram"];
/// The schemes of [`BOUND`] whose `iface` this engine binds a socket by in a build that places a
/// link's socket alone: every one but `udp`.
const BOUND_BUT_UDP: &[&str] = &["tcp", "tls", "quic", "quic-datagram"];
/// The schemes of a link sealed by TLS.
const SECURE: &[&str] = &["tls", "quic", "quic-datagram"];
/// The schemes whose links the engine opens with the batch their endpoint states and its batching:
/// every IP link.
const BATCHED: &[&str] = IP;

/// The keys of an IP endpoint's `#` config upstream acts on, what each asks for and the schemes
/// whose links read it. The TLS keys are those of `io/zenoh-link-commons/src/tls.rs` @
/// `pub const TLS_ROOT_CA_CERTIFICATE_FILE: &str = "root_ca_certificate_file";` and the
/// constants after it, the QUIC keys those of `io/zenoh-link-commons/src/quic/utils.rs` @
/// `pub const QUIC_INITIAL_MTU: &str = "initial_mtu";`.
const KEYS: &[(&str, Reads, &[&str])] = &[
    ("exit_on_failure", Reads::Connection, IP),
    ("retry_period_init_ms", Reads::Retry, IP),
    ("retry_period_max_ms", Reads::Retry, IP),
    ("retry_period_increase_factor", Reads::Retry, IP),
    (
        wz_session_core::locator_grammar::RECONNECT_ATTEMPT_TIMEOUT_KEY,
        Reads::LinkTimes,
        IP,
    ),
    (
        wz_session_core::locator_grammar::WAIT_BEFORE_CLOSE_KEY,
        Reads::LinkTimes,
        IP,
    ),
    (
        wz_session_core::locator_grammar::TX_NO_PROGRESS_WINDOW_KEY,
        Reads::LinkTimes,
        IP,
    ),
    (
        wz_session_core::locator_grammar::BATCH_SIZE_KEY,
        Reads::LinkBatch,
        BATCHED,
    ),
    (
        wz_session_core::locator_grammar::BATCHING_KEY,
        Reads::LinkBatch,
        BATCHED,
    ),
    ("so_rcvbuf", Reads::SocketBuffers, STREAM),
    ("so_sndbuf", Reads::SocketBuffers, STREAM),
    ("iface", Reads::Interface, &["udp"]),
    ("iface", Reads::SocketPlace, BOUND_BUT_UDP),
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

/// The text the engine is handed for `endpoint`: an IP endpoint's up to its `#` config, its `?`
/// metadata kept, and of the config the pairs the engine's reader reads for its scheme and those of
/// a key no reader knows, in the order written, the rest read apart by the open; any other as
/// written. A key no reader knows is the engine's open's to tell, as every ABI's is
/// (`crate::open_source::OpenEndpoints::judge`), and refuses a sealed link ([`admits_keys`]). Upstream's config
/// starts at the first `#` (`commons/zenoh-protocol/src/core/endpoint.rs` @
/// `let cidx = s.find(CONFIG_SEPARATOR).unwrap_or(s.len());`). A pair with no `=` is kept by
/// its name, for the reader to refuse as upstream's link refuses a size it cannot read.
pub fn engine_text(endpoint: &str) -> Cow<'_, str> {
    let Some((scheme, head, config)) = ip_config(endpoint) else {
        return Cow::Borrowed(endpoint);
    };
    let mut text = String::from(head);
    let mut separator = '#';
    for pair in config
        .split(';')
        .filter(|pair| !pair.is_empty())
        .filter(|pair| {
            let key = pair.split_once('=').map_or(*pair, |(key, _)| key);
            KEYS.iter()
                .find(|(name, _, schemes)| *name == key && schemes.contains(&scheme))
                .is_none_or(|(_, reads, _)| reads.handed())
        })
    {
        text.push(separator);
        text.push_str(pair);
        separator = ';';
    }
    Cow::Owned(text)
}

/// The first key of `endpoint`'s `#` config that upstream's link of its scheme, or its runtime,
/// acts on and this engine's links do not, by upstream's name of it: `None` where every key is
/// one the engine acts on or one upstream's link of the scheme reads nowhere either.
pub fn uncarried_key(endpoint: &str) -> Option<&'static str> {
    let (scheme, _, config) = ip_config(endpoint)?;
    config_span_keys(config).find_map(|key| {
        KEYS.iter()
            .find(|(name, _, schemes)| *name == key && schemes.contains(&scheme))
            .filter(|(_, reads, _)| !reads.acted_on(scheme))
            .map(|(name, _, _)| *name)
    })
}

/// Whether an open takes `endpoint` for the keys of its `#` config: an endpoint of a sealed link
/// that states a key this table does not hold for its scheme is refused
/// (`wz_session_core::endpoint::EndpointView::admits_keys`), a misspelled check of its peer among
/// them. Judged here and not by the engine's open alone, as the engine knows by zenoh-pico's names
/// keys of the link's material that no host of this table reads.
pub fn admits_keys(endpoint: &str) -> bool {
    let Some((scheme, _, _)) = ip_config(endpoint) else {
        return true;
    };
    !SECURE.contains(&scheme)
        || wz_session_core::endpoint::read_endpoint(endpoint).admits_keys(&|pair: &str| {
            let key = pair.split_once('=').map_or(pair, |(key, _)| key);
            KEYS.iter()
                .any(|(name, _, schemes)| *name == key && schemes.contains(&scheme))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An endpoint of a sealed link that states a key its table does not hold is refused, wherever
    /// the key stands beside its checks, a check misspelled and zenoh-pico's name of a root among
    /// them; the CONTROL states the keys themselves, and another link's endpoint is refused for
    /// none. Turned red by a sealed scheme left out, or a key another link reads taken for it.
    #[test]
    fn a_sealed_endpoint_that_states_a_key_no_link_reads_is_refused() {
        for scheme in SECURE {
            for config in [
                "none=lo;verify_name_on_connect=true",
                "verify_name_on_connect=true;none=lo",
                "none=lo;root_ca_certificate_file=ca.pem",
                "none=lo;enable_mtls=true",
                "verify_names_on_connect=true",
                "root_ca_certificate=ca.pem",
                "verify_names_on_connect",
            ] {
                let endpoint = alloc::format!("{scheme}/127.0.0.1:7447#{config}");
                assert!(!admits_keys(&endpoint), "{endpoint}");
            }
            let read = alloc::format!(
                "{scheme}/127.0.0.1:7447#verify_name_on_connect=true;enable_mtls=true;exit_on_failure=true"
            );
            assert!(admits_keys(&read), "CONTROL: {read}");
        }
        assert!(admits_keys("tcp/127.0.0.1:7447#none=lo"));
    }

    /// An IP endpoint is handed to the engine up to its `#` config, its `?` metadata kept, with
    /// the stream buffers of a `tcp/` or `tls/` config, the interface of a `udp/` one and the retry
    /// waits of any IP config after it, each link reading its own; the CONTROL is one with no
    /// config, handed as written, as is an empty config, which no reader takes, and an endpoint of
    /// another scheme, whose link reads its own config. Turned red by a text cut elsewhere than at
    /// the first `#`, a pair the engine's reader refuses handed to it, a buffer, an interface or a
    /// wait cut away from its link's text, or a `serial/` config cut away.
    #[test]
    fn an_ip_endpoint_is_handed_to_the_engine_with_the_pairs_its_reader_reads() {
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447"),
            "tcp/127.0.0.1:7447",
            "CONTROL"
        );
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447#so_rcvbuf=65536"),
            "tcp/127.0.0.1:7447#so_rcvbuf=65536"
        );
        // A build that carries a link's times hands an IP link its retry waits, each link reading
        // its own; one that does not leaves them to the open's phases.
        let retry = |handed: &'static str, cut: &'static str| {
            if cfg!(feature = "link-times") {
                handed
            } else {
                cut
            }
        };
        assert_eq!(
            engine_text(
                "tls/127.0.0.1:7447?prio=1#retry_period_init_ms=250;so_sndbuf=4096;so_rcvbuf"
            ),
            retry(
                "tls/127.0.0.1:7447?prio=1#retry_period_init_ms=250;so_sndbuf=4096;so_rcvbuf",
                "tls/127.0.0.1:7447?prio=1#so_sndbuf=4096;so_rcvbuf"
            )
        );
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447#retry_period_init_ms=250;exit_on_failure=true"),
            retry(
                "tcp/127.0.0.1:7447#retry_period_init_ms=250",
                "tcp/127.0.0.1:7447"
            )
        );
        // A key no reader of the scheme knows is the engine's open's to judge.
        for unknown in [
            "udp/127.0.0.1:7447#so_rcvbuf=65536",
            "tcp/127.0.0.1:7447#enable_mtls=true",
            "tls/127.0.0.1:7447#verify_names_on_connect=true",
        ] {
            assert_eq!(engine_text(unknown), unknown);
        }
        assert_eq!(
            engine_text("tls/127.0.0.1:7447#none=lo;verify_name_on_connect=true"),
            "tls/127.0.0.1:7447#none=lo"
        );
        assert_eq!(
            engine_text("udp/127.0.0.1:7447#retry_period_init_ms=250;iface=lo"),
            retry(
                "udp/127.0.0.1:7447#retry_period_init_ms=250;iface=lo",
                "udp/127.0.0.1:7447#iface=lo"
            )
        );
        assert_eq!(
            engine_text(
                "quic/127.0.0.1:7447?rel=0#initial_mtu=1300;enable_mtls=true;segmentation_offload=x"
            ),
            "quic/127.0.0.1:7447?rel=0#initial_mtu=1300;segmentation_offload=x"
        );
        assert_eq!(engine_text("tcp/127.0.0.1:7447#"), "tcp/127.0.0.1:7447#");
        assert_eq!(
            engine_text("serial/ttyUSB0#baudrate=115200"),
            "serial/ttyUSB0#baudrate=115200"
        );
    }

    /// The open passes every key its links act on in any build, and one no link of upstream's of
    /// the endpoint's scheme reads, as upstream passes it over; the keys a build may leave out are
    /// refused by their names in the tests below. Turned red by a key read for a scheme whose link
    /// does not read it, or one of the engine's own keys refused.
    #[test]
    fn a_key_the_links_act_on_or_no_upstream_link_reads_passes() {
        for carried in [
            "tcp/127.0.0.1:7447",
            "tcp/127.0.0.1:7447#so_rcvbuf=65536;so_sndbuf=65536",
            "tls/127.0.0.1:7447#so_rcvbuf=65536;exit_on_failure=true",
            "udp/127.0.0.1:7447#retry_period_init_ms=250;retry_period_max_ms=4000",
            "ws/127.0.0.1:7447#retry_period_increase_factor=2",
            "udp/127.0.0.1:7447#iface=lo",
        ] {
            assert_eq!(uncarried_key(carried), None, "{carried}");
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

    /// Where a link's socket is placed is handed to the engine beside the stream's buffers, in the
    /// order written, on every scheme whose upstream link reads it, in a build that places one; a
    /// build that does not refuses the open by the key's name, the `iface` of a `udp/` endpoint
    /// apart, which it binds. The CONTROL is a `ws/` endpoint's, which upstream's link passes over.
    /// Turned red by a key handed to a reader that refuses it (`Reads::handed`), or one let through
    /// a build that drops it (`Reads::acted_on`).
    #[test]
    fn where_a_socket_is_placed_is_handed_where_the_engine_places_it_and_named_where_not() {
        let places = cfg!(feature = "link-socket-place");
        for scheme in BOUND {
            for (key, config) in [
                ("iface", "iface=lo"),
                ("bind", "bind=127.0.0.1:0"),
                ("dscp", "dscp=0x10|8"),
            ] {
                let bare = alloc::format!("{scheme}/127.0.0.1:7447");
                let endpoint = alloc::format!("{bare}#{config};exit_on_failure=true");
                let carried = places || (*scheme, key) == ("udp", "iface");
                assert_eq!(
                    uncarried_key(&endpoint),
                    (!carried).then_some(key),
                    "{endpoint}"
                );
                let handed = alloc::format!("{bare}#{config}");
                assert_eq!(
                    engine_text(&endpoint),
                    if carried { handed } else { bare },
                    "{endpoint}"
                );
            }
        }
        assert_eq!(
            engine_text("ws/127.0.0.1:7447#iface=lo;dscp=8"),
            "ws/127.0.0.1:7447",
            "CONTROL"
        );
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447#so_rcvbuf=1;dscp=4;iface=lo"),
            if places {
                "tcp/127.0.0.1:7447#so_rcvbuf=1;dscp=4;iface=lo"
            } else {
                "tcp/127.0.0.1:7447#so_rcvbuf=1"
            }
        );
    }

    /// The TLS keys of an endpoint of a link sealed by TLS are the material its own link is made of
    /// where the build has that link (`crate::secure_material::endpoint_tls`), each of zenoh's
    /// spellings, as are the keys a QUIC link's datagrams are sized and sent by, and the close at
    /// its peer's expiry where the build closes a link at it; a build without either refuses the key
    /// by its name. Turned red by a key refused where the link reads
    /// it, or one passed where nothing does.
    #[test]
    fn a_secure_endpoints_own_keys_are_carried_where_the_build_has_the_link() {
        let tls = cfg!(any(feature = "tls-mbedtls", feature = "tls-rustls"));
        let quic = cfg!(feature = "quic");
        let datagrams = cfg!(feature = "quic-datagram");
        let expiry = cfg!(all(feature = "link-expiry", not(feature = "tls-mbedtls")));
        for (endpoint, key, carried) in [
            (
                "quic/127.0.0.1:7447#root_ca_certificate_base64=eA==;enable_mtls=true",
                "root_ca_certificate_base64",
                quic,
            ),
            (
                "quic/127.0.0.1:7447#listen_private_key_raw=x;listen_certificate_file=c.pem",
                "listen_private_key_raw",
                quic,
            ),
            (
                "quic/127.0.0.1:7447#verify_name_on_connect=false",
                "verify_name_on_connect",
                quic,
            ),
            ("quic/127.0.0.1:7447#initial_mtu=1300", "initial_mtu", quic),
            (
                "quic/127.0.0.1:7447#segmentation_offload=false",
                "segmentation_offload",
                quic,
            ),
            (
                "quic-datagram/127.0.0.1:7447#mtu_discovery_interval_secs=5",
                "mtu_discovery_interval_secs",
                datagrams,
            ),
            (
                "quic-datagram/127.0.0.1:7447#connect_private_key_file=k.pem",
                "connect_private_key_file",
                datagrams,
            ),
            (
                "quic/127.0.0.1:7447#close_link_on_expiration=true",
                "close_link_on_expiration",
                quic && expiry,
            ),
            (
                "quic-datagram/127.0.0.1:7447#close_link_on_expiration=true",
                "close_link_on_expiration",
                datagrams && expiry,
            ),
            (
                "tls/127.0.0.1:7447#root_ca_certificate_file=ca.pem",
                "root_ca_certificate_file",
                tls,
            ),
            (
                "tls/127.0.0.1:7447#listen_certificate_raw=x;listen_private_key_base64=eA==",
                "listen_certificate_raw",
                tls,
            ),
            (
                "tls/127.0.0.1:7447#connect_certificate_base64=eA==;enable_mtls=true",
                "connect_certificate_base64",
                tls,
            ),
            (
                "tls/127.0.0.1:7447#verify_name_on_connect=false",
                "verify_name_on_connect",
                tls,
            ),
            (
                "tls/127.0.0.1:7447#tls_handshake_timeout_ms=500",
                "tls_handshake_timeout_ms",
                tls,
            ),
            (
                "tls/127.0.0.1:7447#close_link_on_expiration=true",
                "close_link_on_expiration",
                tls && expiry,
            ),
        ] {
            assert_eq!(
                uncarried_key(endpoint),
                (!carried).then_some(key),
                "{endpoint}"
            );
        }
    }

    /// An endpoint's batch is handed to the engine beside the stream's buffers, in the order
    /// written, on every IP endpoint, a `quic/` one's TLS material left out of it; it refuses the
    /// open by its name in a build that states no link apart from the session. Turned red by a
    /// batch cut from the text the engine reads (`BATCHED`), or one let through a build that drops
    /// it.
    #[test]
    fn an_endpoints_batch_is_handed_where_the_engine_states_it_and_named_where_not() {
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447#so_rcvbuf=1;exit_on_failure=true;batch_size=1024"),
            "tcp/127.0.0.1:7447#so_rcvbuf=1;batch_size=1024"
        );
        let named = (!cfg!(feature = "link-settings")).then_some("batch_size");
        for endpoint in [
            "tcp/127.0.0.1:7447#batch_size=1024",
            "udp/127.0.0.1:7447#batch_size=1024",
            "tls/127.0.0.1:7447#batch_size=1024",
            "ws/127.0.0.1:7447#batch_size=1024",
            "quic/127.0.0.1:7447#batch_size=1024",
            "quic-datagram/127.0.0.1:7447#batch_size=1024",
        ] {
            assert_eq!(engine_text(endpoint), endpoint);
            assert_eq!(uncarried_key(endpoint), named, "{endpoint}");
        }
        assert_eq!(
            engine_text("quic/127.0.0.1:7447#root_ca_certificate_file=ca.pem;batch_size=1024"),
            "quic/127.0.0.1:7447#batch_size=1024",
            "the material reaches the dial apart"
        );
    }

    /// An endpoint's `batching=off` is handed to the engine as its batch is, beside it in the order
    /// written, on every IP endpoint; it refuses the open by its name in a build that states no
    /// link apart from the session. Turned red by the key left out of `KEYS`, or read as a key of
    /// another row.
    #[test]
    fn an_endpoints_batching_is_handed_as_its_batch_is() {
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447#batching=off;exit_on_failure=true;batch_size=1024"),
            "tcp/127.0.0.1:7447#batching=off;batch_size=1024"
        );
        let named = (!cfg!(feature = "link-settings")).then_some("batching");
        for endpoint in [
            "tcp/127.0.0.1:7447#batching=off",
            "udp/127.0.0.1:7447#batching=off",
            "tls/127.0.0.1:7447#batching=off",
            "ws/127.0.0.1:7447#batching=off",
            "quic/127.0.0.1:7447#batching=off",
            "quic-datagram/127.0.0.1:7447#batching=off",
        ] {
            assert_eq!(engine_text(endpoint), endpoint);
            assert_eq!(uncarried_key(endpoint), named, "{endpoint}");
        }
    }
}
