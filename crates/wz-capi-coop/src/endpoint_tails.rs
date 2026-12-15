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
//! The engine's locator reader reads of an IP scheme's `#` part a stream's socket buffers alone,
//! which its dial or its listener applies (`wz_runtime_coop::stream_link::endpoint_buffers`), so
//! the open reads the rest of the config here and hands the engine the text with those pairs alone
//! ([`engine_text`]): a key the open acts on is read into its phases, a key upstream acts on and
//! this engine does not refuses the open by its name ([`uncarried_key`]), and a key no link of
//! upstream's reads changes nothing, as upstream's links pass it over.

use alloc::borrow::Cow;
use alloc::string::String;

use wz_session_core::locator::config_span_keys;

/// What upstream does with a key of an IP endpoint's `#` config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reads {
    /// How the endpoint's dial or listen phase is judged and paced, read by the runtime for every
    /// endpoint.
    Connection,
    /// The kernel buffers of a stream link's socket, which the engine's locator reader reads.
    SocketBuffers,
    /// Where a link's socket is bound and how its packets are marked.
    SocketPlace,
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
    /// Whether this engine's links act on the keys: the connection keys, read into the open's
    /// phases (`crate::open_plan::PlannedOpen::of`), a stream's socket buffers, which the
    /// engine reads itself ([`Self::handed`]), and an endpoint's batch where the build states
    /// links apart from the session; one built without refuses the batch by its name.
    const fn acted_on(self) -> bool {
        match self {
            Self::Connection | Self::SocketBuffers => true,
            Self::LinkBatch => cfg!(feature = "link-settings"),
            Self::SocketPlace | Self::Tls | Self::Expiry | Self::QuicTuning => false,
        }
    }

    /// Whether the keys stay in the text the engine is handed, for its locator reader to read.
    const fn handed(self) -> bool {
        matches!(self, Self::SocketBuffers | Self::LinkBatch)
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
/// The schemes whose links the engine opens with the batch their endpoint states, as the pico ABI
/// reads the key on them.
const BATCHED: &[&str] = &["udp", "tcp"];

/// The keys of an IP endpoint's `#` config upstream acts on, what each asks for and the schemes
/// whose links read it. The TLS keys are those of `io/zenoh-link-commons/src/tls.rs` @
/// `pub const TLS_ROOT_CA_CERTIFICATE_FILE: &str = "root_ca_certificate_file";` and the
/// constants after it, the QUIC keys those of `io/zenoh-link-commons/src/quic/utils.rs` @
/// `pub const QUIC_INITIAL_MTU: &str = "initial_mtu";`.
const KEYS: &[(&str, Reads, &[&str])] = &[
    ("exit_on_failure", Reads::Connection, IP),
    ("retry_period_init_ms", Reads::Connection, IP),
    ("retry_period_max_ms", Reads::Connection, IP),
    ("retry_period_increase_factor", Reads::Connection, IP),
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

/// The text the engine is handed for `endpoint`: an IP endpoint's up to its `#` config, its `?`
/// metadata kept, and of the config the pairs the engine's reader reads for its scheme, in the
/// order written, the rest read apart by the open; any other as written. Upstream's config
/// starts at the first `#` (`commons/zenoh-protocol/src/core/endpoint.rs` @
/// `let cidx = s.find(CONFIG_SEPARATOR).unwrap_or(s.len());`). A pair with no `=` is kept by
/// its name, for the reader to refuse as upstream's link refuses a size it cannot read.
pub fn engine_text(endpoint: &str) -> Cow<'_, str> {
    let Some((scheme, head, config)) = ip_config(endpoint) else {
        return Cow::Borrowed(endpoint);
    };
    let mut text = String::from(head);
    let mut separator = '#';
    for pair in config.split(';').filter(|pair| {
        let key = pair.split_once('=').map_or(*pair, |(key, _)| key);
        KEYS.iter().any(|(name, reads, schemes)| {
            *name == key && reads.handed() && schemes.contains(&scheme)
        })
    }) {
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
            .filter(|(_, reads, _)| !reads.acted_on())
            .map(|(name, _, _)| *name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An IP endpoint is handed to the engine up to its `#` config, its `?` metadata kept, with
    /// the stream buffers of a `tcp/` or `tls/` config alone after it; the CONTROL is one with no
    /// config, handed as written, as is an empty config, which no reader takes, and an endpoint of
    /// another scheme, whose link reads its own config. Turned red by a text cut elsewhere than at
    /// the first `#`, a pair the engine's reader refuses handed to it, a buffer cut away from a
    /// stream's text, or a `serial/` config cut away.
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
        assert_eq!(
            engine_text(
                "tls/127.0.0.1:7447?prio=1#retry_period_init_ms=250;so_sndbuf=4096;so_rcvbuf"
            ),
            "tls/127.0.0.1:7447?prio=1#so_sndbuf=4096;so_rcvbuf"
        );
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447#retry_period_init_ms=250;exit_on_failure=true"),
            "tcp/127.0.0.1:7447"
        );
        assert_eq!(
            engine_text("udp/127.0.0.1:7447#so_rcvbuf=65536"),
            "udp/127.0.0.1:7447"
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

    /// An endpoint's batch is handed to the engine beside the stream's buffers, in the order
    /// written, on a `tcp/` and a `udp/` endpoint; it refuses the open by its name in a build that
    /// states no link apart from the session, and is no key of a `tls/`, `ws/` or `quic/` link.
    /// Turned red by a batch cut from the text the engine reads, or one let through a build that
    /// drops it.
    #[test]
    fn an_endpoints_batch_is_handed_where_the_engine_states_it_and_named_where_not() {
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447#so_rcvbuf=1;retry_period_init_ms=250;batch_size=1024"),
            "tcp/127.0.0.1:7447#so_rcvbuf=1;batch_size=1024"
        );
        let named = (!cfg!(feature = "link-settings")).then_some("batch_size");
        for endpoint in [
            "tcp/127.0.0.1:7447#batch_size=1024",
            "udp/127.0.0.1:7447#batch_size=1024",
        ] {
            assert_eq!(engine_text(endpoint), endpoint);
            assert_eq!(uncarried_key(endpoint), named, "{endpoint}");
        }
        for (endpoint, locator) in [
            ("tls/127.0.0.1:7447#batch_size=1024", "tls/127.0.0.1:7447"),
            ("ws/127.0.0.1:7447#batch_size=1024", "ws/127.0.0.1:7447"),
            ("quic/127.0.0.1:7447#batch_size=1024", "quic/127.0.0.1:7447"),
        ] {
            assert_eq!(engine_text(endpoint), locator, "no key of its link");
            assert_eq!(uncarried_key(endpoint), None, "{endpoint}");
        }
    }

    /// An endpoint's `batching=off` is handed to the engine as its batch is, beside it in the order
    /// written, on a `tcp/` and a `udp/` endpoint; it refuses the open by its name in a build that
    /// states no link apart from the session, and is no key of a `tls/` link. Turned red by the
    /// key left out of `KEYS`, or read as a key of another row.
    #[test]
    fn an_endpoints_batching_is_handed_as_its_batch_is() {
        assert_eq!(
            engine_text("tcp/127.0.0.1:7447#batching=off;retry_period_init_ms=250;batch_size=1024"),
            "tcp/127.0.0.1:7447#batching=off;batch_size=1024"
        );
        let named = (!cfg!(feature = "link-settings")).then_some("batching");
        for endpoint in [
            "tcp/127.0.0.1:7447#batching=off",
            "udp/127.0.0.1:7447#batching=off",
        ] {
            assert_eq!(engine_text(endpoint), endpoint);
            assert_eq!(uncarried_key(endpoint), named, "{endpoint}");
        }
        assert_eq!(
            engine_text("tls/127.0.0.1:7447#batching=off"),
            "tls/127.0.0.1:7447"
        );
        assert_eq!(uncarried_key("tls/127.0.0.1:7447#batching=off"), None);
    }
}
