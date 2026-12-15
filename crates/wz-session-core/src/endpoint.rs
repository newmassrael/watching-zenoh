// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An endpoint's text, `<scheme>/<address>[?<metadata>][#<config>]`, read once into views of it
//! and the tag of its scheme ([`read_endpoint`]): the one reading every reader of an endpoint
//! takes, the cooperative runtime's dial and listen, the scout's group and the pico ABI's reading
//! of a link's keys. zenoh-pico reads an endpoint the same way, once, into the value its links read
//! their fields from (`vendor/zenoh-pico/src/link/endpoint.c` @
//! `z_result_t _z_endpoint_from_string(`). And an endpoint's text written once, by one body for
//! every sink ([`EndpointText::write`]): a link's locator, an endpoint read and written back, and
//! the text zenoh-pico keeps of an endpoint with its link's keys.

use core::net::SocketAddr;

use crate::address_text::read_port;
use crate::locator_grammar::{split_once_byte, split_tail};
use crate::text_out::{socket_addr_text, PieceOut, SOCKET_ADDR_TEXT_LEN};

/// The scheme an endpoint's text opens with, as a tag: the name is compared once, by
/// [`read_endpoint`], and every reader after it tests the tag. Whether a build carries a link of
/// the scheme is that build's reader's to answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    /// No scheme: no `/` comes before the text's first `#`, or nothing before the first `/`.
    Unnamed,
    /// A scheme no link of wz or zenoh-pico is named by, among them the text before a `/` that
    /// only the metadata holds, which zenoh-pico reads as the scheme too.
    Other,
    /// `tcp/`.
    Tcp,
    /// `udp/`, unicast or a group.
    Udp,
    /// `tls/`.
    Tls,
    /// `dtls/`, a link of datagrams sealed by DTLS 1.2 (RFC 6347), wz's own beyond the links
    /// upstream names: named where a runtime of the build carries it (`link-dtls`), so a build
    /// without it reads the text as no link's.
    #[cfg(feature = "link-dtls")]
    Dtls,
    /// `quic/`.
    Quic,
    /// `quic-datagram/`, wz's own name of the link of QUIC datagrams alone, which upstream names
    /// `quic/...?rel=0`: named where a runtime of the build carries that link
    /// (`link-quic-datagram`), so a build without it reads the text as no link's.
    #[cfg(feature = "link-quic-datagram")]
    QuicDatagram,
    /// `ws/`.
    Ws,
    /// `serial/`.
    Serial,
    /// `unixpipe/`.
    Unixpipe,
    /// `unixsock-stream/`.
    UnixsockStream,
    /// `vsock/`.
    Vsock,
    /// `reth/`, zenoh-pico's raw Ethernet link.
    Reth,
}

/// How many rows the name of the link of QUIC datagrams adds to [`Scheme::NAMED`].
const QUIC_DATAGRAM_NAMED: usize = if cfg!(feature = "link-quic-datagram") {
    1
} else {
    0
};

/// How many rows the name of the DTLS link adds to [`Scheme::NAMED`].
const DTLS_NAMED: usize = if cfg!(feature = "link-dtls") { 1 } else { 0 };

impl Scheme {
    /// Every scheme a link is named by, in no order a reader depends on: the table
    /// [`Self::named`] reads a name by, so a name and its tag are one fact.
    pub const NAMED: [Scheme; 10 + QUIC_DATAGRAM_NAMED + DTLS_NAMED] = [
        Scheme::Tcp,
        Scheme::Udp,
        Scheme::Tls,
        #[cfg(feature = "link-dtls")]
        Scheme::Dtls,
        Scheme::Quic,
        #[cfg(feature = "link-quic-datagram")]
        Scheme::QuicDatagram,
        Scheme::Ws,
        Scheme::Serial,
        Scheme::Unixpipe,
        Scheme::UnixsockStream,
        Scheme::Vsock,
        Scheme::Reth,
    ];

    /// The name a locator writes before its `/`; empty for [`Self::Unnamed`] and
    /// [`Self::Other`], which no one name stands for.
    pub const fn as_str(self) -> &'static str {
        match self {
            Scheme::Unnamed | Scheme::Other => "",
            Scheme::Tcp => "tcp",
            Scheme::Udp => "udp",
            Scheme::Tls => "tls",
            #[cfg(feature = "link-dtls")]
            Scheme::Dtls => "dtls",
            Scheme::Quic => "quic",
            #[cfg(feature = "link-quic-datagram")]
            Scheme::QuicDatagram => "quic-datagram",
            Scheme::Ws => "ws",
            Scheme::Serial => "serial",
            Scheme::Unixpipe => "unixpipe",
            Scheme::UnixsockStream => "unixsock-stream",
            Scheme::Vsock => "vsock",
            Scheme::Reth => "reth",
        }
    }

    /// The scheme `name` names: [`Self::Unnamed`] for an empty one, [`Self::Other`] for one no
    /// link is named by.
    pub fn named(name: &str) -> Scheme {
        if name.is_empty() {
            return Scheme::Unnamed;
        }
        Self::NAMED
            .iter()
            .copied()
            .find(|scheme| scheme.as_str() == name)
            .unwrap_or(Scheme::Other)
    }

    /// The config keys zenoh-pico's link of the scheme reads, in the order its mapping lists them:
    /// TCP's (`vendor/zenoh-pico/include/zenoh-pico/link/config/tcp.h` @
    /// `#define TCP_CONFIG_MAPPING_BUILD`), UDP's, unicast and group alike
    /// (`vendor/zenoh-pico/include/zenoh-pico/link/config/udp.h` @ `#define UDP_CONFIG_MAPPING_BUILD`),
    /// the raweth link's (`vendor/zenoh-pico/src/transport/raweth/link.c` @
    /// `#define RAWETH_CONFIG_MAPPING_BUILD`), the WebSocket link's
    /// (`vendor/zenoh-pico/include/zenoh-pico/link/config/ws.h` @ `#define WS_CONFIG_MAPPING_BUILD`)
    /// and the serial link's (`vendor/zenoh-pico/include/zenoh-pico/link/config/serial.h` @
    /// `#define SERIAL_CONFIG_MAPPING_BUILD`). `None` for a scheme whose config the pico preset
    /// does not read, which a reader of it keeps as it was written.
    pub const fn pico_config_keys(self) -> Option<&'static [&'static str]> {
        match self {
            // `tout` means what pico's means: the wake period of a blocking receive (its
            // `SO_RCVTIMEO`), not a connect timeout, and nothing in a runtime that never blocks
            // to receive. A receive it ends is read again
            // (`vendor/zenoh-pico/src/transport/common/rx.c` @ `while (ret == Z_ETIMEDOUT) {`,
            // `vendor/zenoh-pico/src/transport/unicast/read.c` @
            // `return _Z_UNICAST_PEER_READ_STATUS_PENDING_DATA;`), and a peer gone silent is
            // closed by the lease, so ignoring it changes nothing a peer can observe.
            Scheme::Tcp => Some(&[crate::locator_grammar::TOUT_KEY]),
            Scheme::Udp => Some(&["iface", crate::locator_grammar::TOUT_KEY, "join"]),
            Scheme::Reth => Some(&["iface", "ethtype", "mapping", "whitelist"]),
            // pico's WebSocket link reads `tout` as its TCP link does
            // (`vendor/zenoh-pico/src/link/unicast/ws.c` @
            // `char *tout_as_str = _z_str_intmap_get(&zl->_endpoint._config, WS_CONFIG_TOUT_KEY);`).
            Scheme::Ws => Some(&[crate::locator_grammar::TOUT_KEY]),
            Scheme::Serial => Some(&["baudrate"]),
            Scheme::Unnamed
            | Scheme::Other
            | Scheme::Tls
            | Scheme::Quic
            | Scheme::Unixpipe
            | Scheme::UnixsockStream
            | Scheme::Vsock => None,
            #[cfg(feature = "link-quic-datagram")]
            Scheme::QuicDatagram => None,
            // zenoh-pico has no DTLS link; its keys are read by the reader of the link's material.
            #[cfg(feature = "link-dtls")]
            Scheme::Dtls => None,
        }
    }
}

/// An endpoint's text cut into the parts of zenoh's grammar,
/// `<scheme>/<address>[?<metadata>][#<config>]` (`commons/zenoh-protocol/src/core/endpoint.rs`
/// @ `string is hence in the form of`), as views into the text, with its scheme read into a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointView<'a> {
    /// `<scheme>/<address>`, the text before its first `?` or `#`, as zenoh-pico's link names
    /// the locator it opens.
    pub locator: &'a str,
    /// The locator's scheme, the text before its first `/`; where the locator holds none, a `/`
    /// in the metadata makes the text before it a scheme no link is named by, as zenoh-pico reads
    /// the scheme before the first `/` of the text ahead of its config.
    pub scheme: Scheme,
    /// The locator after its first `/`; the whole locator when it names no scheme.
    pub address: &'a str,
    /// Between a `?` that comes before every `#` and the first `#`, zenoh's `metadata()`
    /// (endpoint.rs:39-47); empty without one.
    pub metadata: &'a str,
    /// Everything after the first `#`, zenoh's `config()` (endpoint.rs:49-54); empty without one.
    pub config: &'a str,
    /// Whether the text goes on past its locator, a `?` or a `#` part, empty or not.
    pub tail: bool,
}

impl<'a> EndpointView<'a> {
    /// The host and the port of an address written `<host>:<port>`, cut at its last `:` as
    /// zenoh-pico's link cuts it (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `char *_z_endpoint_parse_host(` and `char *_z_endpoint_parse_port(`), the host as written,
    /// brackets and all; `None` with no `:`, a port that is no decimal `u16`, or a port of 0,
    /// which names nothing a dial reaches. The one cut of a host from its port, for every reader
    /// that hands a host on: out of line, where inlined each carried the cut and the port's reader.
    #[inline(never)]
    pub fn host_port(&self) -> Option<(&'a str, u16)> {
        let address = self.address;
        let colon = address.bytes().rposition(|byte| byte == b':')?;
        let host = address.get(..colon)?;
        let port = read_port(address.as_bytes().get(colon.wrapping_add(1)..)?)?;
        (port != 0).then_some((host, port))
    }

    /// How zenoh-pico's validators of its `tcp/`, `tls/`, `ws/` and `udp/` links read the address
    /// ([`PicoAddress`]): cut at its last `:`, a host that is not empty once a `[` and a `]` around
    /// it are taken off (`vendor/zenoh-pico/src/link/endpoint.c` @ `char *_z_endpoint_parse_host(`)
    /// and a port read as `strtoul` reads it in base 10, the whole of it, from 1 to 65535
    /// (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `unsigned long port_val = strtoul(port, &endptr, 10);`).
    pub fn pico_address(&self) -> PicoAddress {
        let Some(colon) = self.address.bytes().rposition(|byte| byte == b':') else {
            return PicoAddress::Refused;
        };
        let (host, port) = self.address.as_bytes().split_at(colon);
        let host = match host {
            [b'[', inner @ .., b']'] => inner,
            host => host,
        };
        if host.is_empty() {
            return PicoAddress::Refused;
        }
        pico_port(port.get(1..).unwrap_or_default())
    }

    /// The text the endpoint read is written back as: its locator, its metadata after a `?` and
    /// its config after a `#`, each as it was written; a `?` or a `#` with nothing after it is
    /// left out, as one names nothing.
    pub const fn text(&self) -> EndpointText<'a> {
        EndpointText {
            scheme: "",
            address: AddressText::Text(self.locator),
            metadata: self.metadata,
            config: ConfigText::Span(self.config),
        }
    }
}

/// How zenoh-pico's validators take an address ([`EndpointView::pico_address`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PicoAddress {
    /// A host and a port they take.
    Taken,
    /// A host and a port written as digits alone whose value is 0: refused, where zenoh binds a
    /// port the system chooses for a listener.
    PortZero,
    /// Refused for another reason.
    Refused,
}

/// The port text after an address's last `:` as `strtoul` reads it in base 10 for zenoh-pico: a
/// run of white space and a sign before at least one digit and nothing after the digits, a `-`
/// turning every value but 0 past the largest port, and a value past it read as one too.
fn pico_port(port: &[u8]) -> PicoAddress {
    let start = port
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r'))
        .unwrap_or(port.len());
    let (signed, digits) = match port.get(start..).unwrap_or_default() {
        [sign @ (b'+' | b'-'), digits @ ..] => (Some(*sign), digits),
        digits => (None, digits),
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return PicoAddress::Refused;
    }
    let value = digits.iter().fold(0u32, |value, digit| {
        value
            .saturating_mul(10)
            .saturating_add(char::from(*digit).to_digit(10).unwrap_or_default())
    });
    match value {
        0 if start == 0 && signed.is_none() => PicoAddress::PortZero,
        0 => PicoAddress::Refused,
        _ if signed == Some(b'-') || value > u32::from(u16::MAX) => PicoAddress::Refused,
        _ => PicoAddress::Taken,
    }
}

/// `endpoint` cut into its parts ([`EndpointView`]): the text is scanned once for the first
/// separator, and only the metadata a `?` opens is scanned again for the `#` after it; the scheme
/// is compared with the names of the links once, here. Out of line: every reader of an endpoint
/// calls it, and in line each would carry the scan and the comparisons of its own.
#[inline(never)]
pub fn read_endpoint(endpoint: &str) -> EndpointView<'_> {
    let (locator, metadata, config, tail) = split_tail(endpoint);
    let (scheme, address) = match split_once_byte(locator, b'/') {
        Some((name, address)) => (Scheme::named(name), address),
        None if metadata.bytes().any(|byte| byte == b'/') => (Scheme::Other, locator),
        None => (Scheme::Unnamed, locator),
    };
    EndpointView {
        locator,
        scheme,
        address,
        metadata,
        config,
        tail,
    }
}

/// The most config keys a link reads: the raweth link's four of zenoh-pico
/// ([`Scheme::pico_config_keys`]), with `link-settings` the five a `tcp/` or a `udp/` link
/// reads with the keys of the endpoint's links (`link_settings`), and with
/// `multicast-locator-keys` the three a group's endpoint reads past those (`ttl`, `bind`,
/// `dscp`).
pub const LINK_CONFIG_KEYS: usize = {
    let unicast = if cfg!(feature = "link-settings") {
        5
    } else {
        4
    };
    if cfg!(feature = "multicast-locator-keys") {
        unicast + 3
    } else {
        unicast
    }
};

/// The keys of zenoh-pico's `tls/` link, in the order its mapping lists them
/// (`vendor/zenoh-pico/include/zenoh-pico/link/config/tls.h` @ `#define TLS_CONFIG_MAPPING_BUILD`),
/// read as every link's are (`vendor/zenoh-pico/src/link/config/tls.c` @
/// `return _z_str_intmap_from_strn(strint, s, TLS_CONFIG_ARGC, args, n);`). Not among
/// [`Scheme::pico_config_keys`]: they are the link's TLS material, which the session's material is
/// laid under where the link is made, so the edge that holds the session's keys reads them
/// ([`EndpointView::link_config_in`]) and no link is handed them.
pub const PICO_TLS_KEYS: [&str; 12] = [
    "root_ca_certificate",
    "root_ca_certificate_base64",
    "listen_private_key",
    "listen_private_key_base64",
    "listen_certificate",
    "listen_certificate_base64",
    "enable_mtls",
    "connect_private_key",
    "connect_private_key_base64",
    "connect_certificate",
    "connect_certificate_base64",
    "verify_name_on_connect",
];

/// An endpoint's config as zenoh-pico's link reads it with the keys the link declares
/// ([`Scheme::pico_config_keys`]): views into the endpoint's own text. pico takes the config after
/// the first `#` (`vendor/zenoh-pico/src/link/endpoint.c` @
/// `char *p_start = (char *)memchr(_z_string_data(str), ENDPOINT_CONFIG_SEPARATOR, _z_string_len(str));`)
/// and reads it up to the first key its link does not know, the last value of a key given twice
/// standing (`vendor/zenoh-pico/src/protocol/config.c` @
/// `z_result_t _z_str_intmap_from_strn(`). Its key runs to the next `=` of the rest of the
/// config, past a `;` (`p_key_end = memchr(p_key_start, INT_STR_MAP_KEYVALUE_SEPARATOR, curr_len)`),
/// so an empty pair or a pair with no `=` before a later pair reads as a key no link knows, and
/// a rest with no `=` at all is refused. It declares no metadata key, so the metadata is read
/// and kept by no link.
///
/// `N` is the room for the values: [`LINK_CONFIG_KEYS`] for the links of [`Scheme::pico_config_keys`],
/// more for a reader of a link with more keys ([`PICO_TLS_KEYS`]), so no other reading carries
/// that room on its stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkConfig<'a, const N: usize = LINK_CONFIG_KEYS> {
    /// `<protocol>/<address>`, the metadata left out.
    pub locator: &'a str,
    keys: &'static [&'static str],
    /// The value kept of each of `keys`, in their order.
    values: [Option<&'a str>; N],
    /// What the reading stopped at before the config's end, `None` where it read all of it:
    /// `Ok` the first key the link does not know, `Err` the rest of the config, or the
    /// metadata, which holds no `=`, for which pico refuses the endpoint.
    stopped: Option<Result<&'a str, &'a str>>,
}

impl<'a> EndpointView<'a> {
    /// Whether zenoh-pico's reading refuses the metadata, which it reads of every endpoint, its
    /// scheme's link built or not, with no key and before the config: a span with no `=`
    /// (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `z_result_t _z_locator_metadata_from_string(`).
    pub fn metadata_unread(&self) -> bool {
        !self.metadata.is_empty() && !self.metadata.bytes().any(|byte| byte == b'=')
    }

    /// The config as the link of `keys` reads it ([`LinkConfig`]).
    pub fn link_config(&self, keys: &'static [&'static str]) -> LinkConfig<'a> {
        self.link_config_in(keys)
    }

    /// [`Self::link_config`] with room for `N` values: a key past the room is read as one the
    /// link does not know.
    pub fn link_config_in<const N: usize>(
        &self,
        keys: &'static [&'static str],
    ) -> LinkConfig<'a, N> {
        // Read into the value handed back, so no value is built apart and then moved in.
        let mut read = LinkConfig {
            locator: self.locator,
            keys,
            values: [None; N],
            stopped: None,
        };
        // Not the pairs of the span (`crate::locator_grammar::pairs`): pico cuts a key at the next
        // `=`, not at the pair's `;`, so the two read `;iface=lo` and `x;iface=lo` apart.
        if self.metadata_unread() {
            read.stopped = Some(Err(self.metadata));
            return read;
        }
        let mut rest = self.config;
        while !rest.is_empty() {
            let Some((key, after)) = split_once_byte(rest, b'=') else {
                read.stopped = Some(Err(rest));
                break;
            };
            // A key past the room the values have is read as one the link does not know.
            let Some(slot) = keys
                .iter()
                .position(|known| *known == key)
                .and_then(|slot| read.values.get_mut(slot))
            else {
                read.stopped = Some(Ok(key));
                break;
            };
            let (value, next) = split_once_byte(after, b';').unwrap_or((after, ""));
            *slot = Some(value);
            rest = next;
        }
        read
    }
}

impl<'a, const N: usize> LinkConfig<'a, N> {
    /// Whether pico refuses the endpoint for a malformed config.
    pub fn is_malformed(&self) -> bool {
        matches!(self.stopped, Some(Err(_)))
    }

    /// The value kept of `key`, `None` where the reading kept none: a key the link does not
    /// read, or one the config gives no value before the reading stopped.
    pub fn value(&self, key: &str) -> Option<&'a str> {
        let slot = self.keys.iter().position(|known| *known == key)?;
        self.values.get(slot).copied().flatten()
    }

    /// The text pico keeps of the endpoint (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `char *_z_endpoint_config_to_string(`): the locator, then, when a pair is kept,
    /// `separator` and the pairs, `key=value`, in the link's order of the keys, joined by `;`.
    pub fn text<'s>(&'s self, separator: &'s str) -> EndpointText<'s> {
        EndpointText {
            scheme: "",
            address: AddressText::Text(self.locator),
            metadata: "",
            config: ConfigText::Pairs {
                separator,
                keys: self.keys,
                values: &self.values,
            },
        }
    }
}

/// What a reading with the room of [`Scheme::pico_config_keys`]'s links answers past its values.
impl<'a> LinkConfig<'a> {
    /// The value kept of the first of the link's keys.
    #[cfg(all(
        feature = "scouting-active",
        feature = "alloc",
        feature = "codec-scout",
        feature = "codec-hello",
        target_has_atomic = "ptr"
    ))]
    pub(crate) fn first_value(&self) -> Option<&'a str> {
        let [first, ..] = self.values;
        first
    }

    /// What the reading stopped at: the first key the link does not know, or as `Err` a pair
    /// with no `=`; `None` where the whole config was read.
    #[cfg(all(
        feature = "scouting-active",
        feature = "alloc",
        feature = "codec-scout",
        feature = "codec-hello",
        target_has_atomic = "ptr"
    ))]
    pub(crate) fn stopped(&self) -> Option<Result<&'a str, &'a str>> {
        self.stopped
    }
}

/// The address an endpoint's text is written with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressText<'a> {
    /// A text as it is: an address after a scheme, or a whole locator.
    Text(&'a str),
    /// A socket's address, written as `{at}` prints it, with no `core::fmt`
    /// ([`crate::text_out::socket_addr_text`]).
    Socket(SocketAddr),
}

/// The config an endpoint's text is written with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigText<'a> {
    /// A config as it was written, after a `#`; nothing when it is empty.
    Span(&'a str),
    /// The pairs `key=value` of the `keys` that hold a value in `values` (the value of
    /// `keys[i]` is `values[i]`, a key past the values holds none), in the keys' order and joined
    /// by `;`, after `separator`; nothing when no key holds one. What zenoh-pico keeps of a config
    /// its link reads with its keys (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `char *_z_endpoint_config_to_string(`), behind its own separator.
    Pairs {
        /// Written before the first pair.
        separator: &'a str,
        /// The keys, in the order their pairs are written.
        keys: &'a [&'a str],
        /// The value each key holds, in the keys' order.
        values: &'a [Option<&'a str>],
    },
}

/// An endpoint's text as a writer puts it together,
/// `[<scheme>/]<address>[?<metadata>][#<config>]`: a link's locator from its kind and its end, an
/// endpoint read and written back ([`EndpointView::text`]), the text zenoh-pico keeps of one with
/// its link's keys. Written by one body for every sink ([`Self::write`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointText<'a> {
    /// The scheme's name, written with a `/` after it; nothing when it is empty, for an address
    /// that is a whole locator.
    pub scheme: &'a str,
    /// The address, or the whole locator.
    pub address: AddressText<'a>,
    /// The metadata, written after a `?`; nothing when it is empty.
    pub metadata: &'a str,
    /// The config.
    pub config: ConfigText<'a>,
}

impl EndpointText<'_> {
    /// Put the text into `out`, a piece at a time. A sink that refuses a piece refuses what
    /// follows it as well and counts it (`crate::text_out::FixedText`), so a text past the
    /// sink's room is refused whole and the room it needs is known. Out of line and generic over
    /// no sink: every locator and endpoint a build writes is this body, where a writer generic
    /// over its sink was a copy of it, the socket's address text and all, per sink.
    #[inline(never)]
    pub fn write(&self, out: &mut dyn PieceOut) {
        if !self.scheme.is_empty() {
            out.put(self.scheme);
            out.put("/");
        }
        let mut text = [0u8; SOCKET_ADDR_TEXT_LEN];
        out.put(match self.address {
            AddressText::Text(address) => address,
            AddressText::Socket(at) => socket_addr_text(at, &mut text),
        });
        if !self.metadata.is_empty() {
            out.put("?");
            out.put(self.metadata);
        }
        match self.config {
            ConfigText::Span(config) => {
                if !config.is_empty() {
                    out.put("#");
                    out.put(config);
                }
            }
            ConfigText::Pairs {
                separator,
                keys,
                values,
            } => {
                let mut before = separator;
                for (&key, value) in keys.iter().zip(values) {
                    let Some(value) = *value else {
                        continue;
                    };
                    out.put(before);
                    out.put(key);
                    out.put("=");
                    out.put(value);
                    before = ";";
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        read_endpoint, AddressText, ConfigText, EndpointText, EndpointView, PicoAddress, Scheme,
        LINK_CONFIG_KEYS, PICO_TLS_KEYS,
    };
    use crate::locator_grammar::split_locator_parts;
    use crate::text_out::{FixedText, Overflow, SliceText};

    /// The text a link's reading of `written` keeps, behind `#`.
    fn kept(written: &str) -> alloc::string::String {
        let view = read_endpoint(written);
        let mut out: FixedText<64> = FixedText::new();
        view.link_config(view.scheme.pico_config_keys().unwrap_or_default())
            .text("#")
            .write(&mut out);
        alloc::string::String::from(out.finish().expect("64 bytes hold the text"))
    }

    /// A link reads its keys up to the first it does not know, the last value of a key given twice
    /// standing, and writes what it kept in its own order of the keys; an empty pair makes the key
    /// after it one no link knows, as pico's key runs to the next `=`; a rest with no `=` before
    /// the first unknown key is malformed, one after it is not read. zenoh-pico's own parser
    /// answers the same rows (`it_zenoh_pico_sys`'s `endpoint_link_table`). Turned red by a read
    /// that goes on past an unknown key, keeps a key's first value, writes the pairs in the order
    /// they came, passes over an empty pair, or reads a pair past the first unknown key.
    #[test]
    fn a_link_reads_its_keys_up_to_the_first_it_does_not_know() {
        for (written, expected) in [
            ("udp/a:1#tout=5;iface=lo", "udp/a:1#iface=lo;tout=5"),
            ("udp/a:1#tout=5;tout=6", "udp/a:1#tout=6"),
            ("udp/a:1#tout=5;;tout=6", "udp/a:1#tout=5"),
            ("udp/a:1#x;iface=lo", "udp/a:1"),
            ("udp/a:1#tout=5;rel=1;iface=lo", "udp/a:1#tout=5"),
            ("udp/a:1?rel=1#join=x", "udp/a:1#join=x"),
            ("tcp/a:1#iface=lo;tout=5", "tcp/a:1"),
            ("tcp/a:1", "tcp/a:1"),
            (
                "reth/eth0#whitelist=a;ethtype=8",
                "reth/eth0#ethtype=8;whitelist=a",
            ),
            ("ws/a:1#tout=5", "ws/a:1#tout=5"),
            ("ws/a:1#path=x;tout=5", "ws/a:1"),
            (
                "serial/s#baudrate=9600;exclusive=false",
                "serial/s#baudrate=9600",
            ),
        ] {
            assert_eq!(kept(written), expected, "{written}");
        }
        let keys = Scheme::Udp.pico_config_keys().unwrap();
        assert!(read_endpoint("udp/a:1#tout=5;iface")
            .link_config(keys)
            .is_malformed());
        assert!(!read_endpoint("udp/a:1#rel=1;iface")
            .link_config(keys)
            .is_malformed());
        assert!(!read_endpoint("udp/a:1").link_config(keys).is_malformed());
        assert!(read_endpoint("udp/a:1#;").link_config(keys).is_malformed());
        assert!(read_endpoint("udp/a:1?rel#iface=lo")
            .link_config(keys)
            .is_malformed());
        assert!(read_endpoint("vsock/2:7447?rel").metadata_unread());
        assert!(!read_endpoint("vsock/2:7447?rel=1#x").metadata_unread());
        assert!(!read_endpoint("vsock/2:7447#x").metadata_unread());
        assert!(!read_endpoint("udp/a:1?rel=1#iface=lo")
            .link_config(keys)
            .is_malformed());
        let read = read_endpoint("udp/a:1#tout=5;iface=lo;join=g").link_config(keys);
        assert_eq!(
            (read.value("iface"), read.value("join"), read.value("ttl")),
            (Some("lo"), Some("g"), None)
        );
    }

    /// Every link's keys have room among the values a reading keeps.
    #[test]
    fn every_links_keys_fit_the_values_kept() {
        for scheme in Scheme::NAMED {
            let keys = scheme.pico_config_keys().unwrap_or_default();
            assert!(keys.len() <= LINK_CONFIG_KEYS, "{scheme:?}");
        }
    }

    /// Each scheme a link is named by is read to its tag and written back by its name, and a name
    /// no link has, or none, is told apart from every named one. Turned red by a name in the table
    /// that differs from the one written, a tag left out of the table, or an empty name read as
    /// another scheme.
    #[test]
    fn a_scheme_is_read_to_its_tag_and_written_back_by_its_name() {
        for scheme in Scheme::NAMED {
            assert!(!scheme.as_str().is_empty(), "{scheme:?}");
            assert_eq!(Scheme::named(scheme.as_str()), scheme, "{scheme:?}");
            let text = alloc::format!("{}/x", scheme.as_str());
            assert_eq!(read_endpoint(&text).scheme, scheme, "{text}");
        }
        assert_eq!(Scheme::named(""), Scheme::Unnamed);
        for other in ["quicx", "TCP", "tc", "udp ", "quic-datagrams", "unixsock"] {
            assert_eq!(Scheme::named(other), Scheme::Other, "{other}");
        }
        // A build that carries no link of QUIC datagrams names none.
        #[cfg(not(feature = "link-quic-datagram"))]
        assert_eq!(Scheme::named("quic-datagram"), Scheme::Other);
        // Nor does a build that carries no DTLS link name `dtls`; one that carries it does.
        #[cfg(not(feature = "link-dtls"))]
        assert_eq!(Scheme::named("dtls"), Scheme::Other);
        #[cfg(feature = "link-dtls")]
        assert_eq!(Scheme::named("dtls"), Scheme::Dtls);
        // Every tag but the two no name stands for is in the table.
        for scheme in [
            Scheme::Tcp,
            Scheme::Udp,
            Scheme::Tls,
            #[cfg(feature = "link-dtls")]
            Scheme::Dtls,
            Scheme::Quic,
            #[cfg(feature = "link-quic-datagram")]
            Scheme::QuicDatagram,
            Scheme::Ws,
            Scheme::Serial,
            Scheme::Unixpipe,
            Scheme::UnixsockStream,
            Scheme::Vsock,
            Scheme::Reth,
        ] {
            assert!(Scheme::NAMED.contains(&scheme), "{scheme:?}");
        }
        assert_eq!(Scheme::Unnamed.as_str(), "");
        assert_eq!(Scheme::Other.as_str(), "");
    }

    /// An endpoint's locator ends at its first `?` or `#`, whichever comes first, and its config is
    /// all after its first `#`: what cutting the text at its first `#` and then its head at its first
    /// `?` reads. Turned red by a locator cut at a `?` past the first `#`, a `?` kept in the locator,
    /// or a config read from a later `#` or from the metadata.
    #[test]
    fn an_endpoint_is_cut_into_its_locator_and_config_as_two_cuts_read_it() {
        for text in [
            "",
            "#",
            "?",
            "?#",
            "#?",
            "tcp/127.0.0.1:7447",
            "tcp/127.0.0.1:7447?rel=1",
            "tcp/127.0.0.1:7447#tout=5",
            "tcp/127.0.0.1:7447?rel=1#tout=5",
            "tcp/127.0.0.1:7447#tout=5?x=1",
            "udp/a?rel=0#iface=lo#x",
            "serial/\u{e9}?\u{fc}=1#baudrate=9600",
        ] {
            let (head, config) = text.split_once('#').unwrap_or((text, ""));
            let locator = head.split_once('?').map_or(head, |(bare, _)| bare);
            let read = read_endpoint(text);
            assert_eq!((read.locator, read.config), (locator, config), "{text:?}");
            assert_eq!(read.tail, locator.len() != text.len(), "{text:?}");
        }
    }

    /// The parts of an endpoint every reader of one reads: the scheme before the locator's first
    /// `/`, the address after it, the metadata a `?` before every `#` opens, the config after the
    /// first `#`, and whether a tail, even an empty one, follows the locator; a locator's body is
    /// cut by the same tail. Turned red by a scheme read past a separator, an address that keeps a
    /// tail, metadata read out of the config, or an empty tail read as none.
    #[test]
    fn an_endpoint_is_read_into_the_parts_of_zenohs_grammar() {
        let view = |locator, scheme, address, metadata, config, tail| EndpointView {
            locator,
            scheme,
            address,
            metadata,
            config,
            tail,
        };
        for (text, expected) in [
            (
                "tcp/127.0.0.1:7447",
                view(
                    "tcp/127.0.0.1:7447",
                    Scheme::Tcp,
                    "127.0.0.1:7447",
                    "",
                    "",
                    false,
                ),
            ),
            (
                "udp/[fe80::1%3]:7447?rel=1#iface=lo;tout=",
                view(
                    "udp/[fe80::1%3]:7447",
                    Scheme::Udp,
                    "[fe80::1%3]:7447",
                    "rel=1",
                    "iface=lo;tout=",
                    true,
                ),
            ),
            (
                "tls/host.example:7447#",
                view(
                    "tls/host.example:7447",
                    Scheme::Tls,
                    "host.example:7447",
                    "",
                    "",
                    true,
                ),
            ),
            (
                "ws/10.0.0.1#tout=5?x=1",
                view(
                    "ws/10.0.0.1",
                    Scheme::Ws,
                    "10.0.0.1",
                    "",
                    "tout=5?x=1",
                    true,
                ),
            ),
            (
                "serial//dev/ttyS0#baudrate=9600",
                view(
                    "serial//dev/ttyS0",
                    Scheme::Serial,
                    "/dev/ttyS0",
                    "",
                    "baudrate=9600",
                    true,
                ),
            ),
            (
                "unixpipe//tmp/p?",
                view("unixpipe//tmp/p", Scheme::Unixpipe, "/tmp/p", "", "", true),
            ),
            (
                "reth/eth0#iface=eth0",
                view("reth/eth0", Scheme::Reth, "eth0", "", "iface=eth0", true),
            ),
            (
                "bt/00:11#x=1",
                view("bt/00:11", Scheme::Other, "00:11", "", "x=1", true),
            ),
            // A `/` in the metadata alone makes the text before it a scheme no link has; one in
            // the config names none.
            (
                "tcp?a/b",
                view("tcp", Scheme::Other, "tcp", "a/b", "", true),
            ),
            (
                "tcp#a/b",
                view("tcp", Scheme::Unnamed, "tcp", "", "a/b", true),
            ),
            ("/x", view("/x", Scheme::Unnamed, "x", "", "", false)),
            (
                "no-scheme",
                view("no-scheme", Scheme::Unnamed, "no-scheme", "", "", false),
            ),
            ("", view("", Scheme::Unnamed, "", "", "", false)),
        ] {
            assert_eq!(read_endpoint(text), expected, "{text:?}");
            let body = split_locator_parts(text);
            assert_eq!(
                (body.address, body.metadata, body.config),
                (expected.locator, expected.metadata, expected.config),
                "{text:?}"
            );
        }
    }

    /// The config keys of zenoh-pico's links are listed for the five schemes whose links read
    /// keys, in their mapping's order, and for no other. Turned red by a key moved, added or left
    /// out, or a scheme given keys its pico link does not read.
    #[test]
    fn the_pico_config_keys_are_those_of_picos_mappings() {
        assert_eq!(Scheme::Tcp.pico_config_keys(), Some(&["tout"][..]));
        assert_eq!(
            Scheme::Udp.pico_config_keys(),
            Some(&["iface", "tout", "join"][..])
        );
        assert_eq!(
            Scheme::Reth.pico_config_keys(),
            Some(&["iface", "ethtype", "mapping", "whitelist"][..])
        );
        assert_eq!(Scheme::Ws.pico_config_keys(), Some(&["tout"][..]));
        assert_eq!(Scheme::Serial.pico_config_keys(), Some(&["baudrate"][..]));
        for scheme in Scheme::NAMED
            .into_iter()
            .chain([Scheme::Unnamed, Scheme::Other])
            .filter(|scheme| {
                !matches!(
                    scheme,
                    Scheme::Tcp | Scheme::Udp | Scheme::Reth | Scheme::Ws | Scheme::Serial
                )
            })
        {
            assert_eq!(scheme.pico_config_keys(), None, "{scheme:?}");
        }
    }

    /// A host is cut from its port at the address's last `:`, brackets and all, and an address
    /// with no port a dial reaches names none. Turned red by a cut at the first `:`, brackets
    /// taken off the host, or a port of 0 or past 65535 read as one.
    #[test]
    fn a_host_is_cut_from_its_port_at_the_last_colon() {
        let host_port = |text| read_endpoint(text).host_port();
        assert_eq!(host_port("tcp/1.2.3.4:7447"), Some(("1.2.3.4", 7447)));
        assert_eq!(host_port("tcp/[::1]:7447"), Some(("[::1]", 7447)));
        assert_eq!(host_port("tcp/[fe80::1%3]:1"), Some(("[fe80::1%3]", 1)));
        assert_eq!(
            host_port("udp/host.example:65535"),
            Some(("host.example", 65535))
        );
        assert_eq!(host_port("tcp/:7447"), Some(("", 7447)));
        // The port is the address's: a tail is no part of it.
        assert_eq!(host_port("tcp/h:7447#tout=5"), Some(("h", 7447)));
        for none in [
            "tcp/host",
            "tcp/host:",
            "tcp/host:0",
            "tcp/host:65536",
            "tcp/host:7x",
            "tcp/host:-1",
            "tcp/[::1]",
            "no-scheme",
            "",
        ] {
            assert_eq!(host_port(none), None, "{none}");
        }
    }

    /// A `tls/` endpoint's config is read with zenoh-pico's `tls/` keys as every link's is, in a
    /// room of the caller's: up to the first key the link does not know, a key past the room read as
    /// one. Turned red by a room the reading does not take, or a key of the list left out.
    #[test]
    fn a_tls_config_is_read_with_picos_tls_keys_in_the_room_asked_for() {
        let view = read_endpoint(
            "tls/127.0.0.1:7447#enable_mtls=1;root_ca_certificate_base64=AA;verify_name_on_connect=0;iface=lo;listen_certificate=x",
        );
        let read = view.link_config_in::<{ PICO_TLS_KEYS.len() }>(&PICO_TLS_KEYS);
        assert!(!read.is_malformed());
        assert_eq!(read.value("enable_mtls"), Some("1"));
        assert_eq!(read.value("root_ca_certificate_base64"), Some("AA"));
        assert_eq!(read.value("verify_name_on_connect"), Some("0"));
        assert_eq!(
            read.value("listen_certificate"),
            None,
            "past an unknown key"
        );
        let mut out: FixedText<96> = FixedText::new();
        read.text("#").write(&mut out);
        assert_eq!(
            out.finish(),
            Ok("tls/127.0.0.1:7447#root_ca_certificate_base64=AA;enable_mtls=1;verify_name_on_connect=0")
        );
        // In a room of one, a key past it is one the link does not know.
        let narrow = view.link_config_in::<1>(&PICO_TLS_KEYS);
        assert!(!narrow.is_malformed());
        assert_eq!(narrow.value("enable_mtls"), None);
    }

    /// An address is taken as zenoh-pico's validators take it: a host not empty once its brackets
    /// are off and a port `strtoul` reads whole, from 1 to 65535, white space and a `+` before it
    /// read, a port of 0 written as digits alone told apart. Turned red by a host read with its
    /// brackets, a port read as wz's dial reads it, or a 0 written otherwise told as a port of 0.
    #[test]
    fn an_address_is_taken_as_zenoh_picos_validators_take_it() {
        let read = |text| read_endpoint(text).pico_address();
        for taken in [
            "tcp/127.0.0.1:7447",
            "tcp/[::1]:7447",
            "udp/h:65535",
            "tcp/h:1",
            "tcp/a:b:7447",
            "tcp/[:7447",
            "tcp/h: 7447",
            "tcp/h:\x0b7447",
            "tcp/h:+7447",
            "tcp/h:007447",
            "ws/h:7447#tout=5",
        ] {
            assert_eq!(read(taken), PicoAddress::Taken, "{taken}");
        }
        for zero in ["tcp/127.0.0.1:0", "udp/[::]:00"] {
            assert_eq!(read(zero), PicoAddress::PortZero, "{zero}");
        }
        for refused in [
            "tcp/h",
            "tcp/h:",
            "tcp/:7447",
            "tcp/[]:7447",
            "tcp/h:65536",
            "tcp/h:99999999999999999999",
            "tcp/h:7x",
            "tcp/h:7447 ",
            "tcp/h:-1",
            "tcp/h:-0",
            "tcp/h:+0",
            "tcp/h: 0",
            "tcp/h:+",
            "tcp/h: ",
            "no-scheme",
            "",
        ] {
            assert_eq!(read(refused), PicoAddress::Refused, "{refused}");
        }
    }

    /// An endpoint read is written back as it was written, into a growing sink and a fixed one
    /// alike, and a `?` or a `#` with nothing after it is left out. Turned red by a separator left
    /// out or written where its part is empty (`EndpointText::write`'s `out.put("?")` and
    /// `out.put("#")`), or by a metadata or a config written in the other's place.
    #[test]
    fn a_read_endpoint_is_written_back_as_it_was_written() {
        for written in [
            "tcp/127.0.0.1:7447",
            "udp/224.0.0.224:7447#iface=lo;join=239.0.0.1",
            "quic/[::1]:7447?rel=0",
            "tcp/a:1?m=1;n=2#c=2;d=3",
            "tcp/a:1#c?d",
            "serial/ttyUSB0#baudrate=115200",
            "quicx/x?y#z",
            "a-locator-with-no-scheme",
            "",
        ] {
            let text = read_endpoint(written).text();
            let mut bytes = [0u8; 64];
            let mut lent = SliceText::new(&mut bytes);
            text.write(&mut lent);
            assert_eq!(lent.finish(), Ok(written));
            let mut fixed: FixedText<64> = FixedText::new();
            text.write(&mut fixed);
            assert_eq!(fixed.finish(), Ok(written));
        }
        for (written, back) in [
            ("tcp/a:1?", "tcp/a:1"),
            ("tcp/a:1#", "tcp/a:1"),
            ("tcp/a:1?#c=2", "tcp/a:1#c=2"),
        ] {
            let mut fixed: FixedText<64> = FixedText::new();
            read_endpoint(written).text().write(&mut fixed);
            assert_eq!(fixed.finish(), Ok(back), "{written}");
        }
    }

    /// A text past its sink's room is refused whole: the sink answers the room the whole text
    /// needs and takes nothing past the first piece that did not fit, a fixed sink and a lent one
    /// alike, and a room of the text's length takes it. Turned red by a writer that writes the
    /// pieces that fit and passes over the one that did not, or that cuts its text to the room.
    #[test]
    fn a_text_past_its_room_is_refused_whole() {
        let written = "udp/224.0.0.224:7447#iface=lo";
        let text = read_endpoint(written).text();
        let mut short: FixedText<24> = FixedText::new();
        text.write(&mut short);
        assert_eq!(
            short.finish(),
            Err(Overflow {
                needed: written.len(),
                capacity: 24
            })
        );
        let mut bytes = [0u8; 64];
        let (exact, _) = bytes.split_at_mut(written.len());
        let mut lent = SliceText::new(exact);
        text.write(&mut lent);
        assert_eq!(lent.finish(), Ok(written));
        let mut bytes = [0u8; 64];
        let (one_short, _) = bytes.split_at_mut(written.len() - 1);
        let mut lent = SliceText::new(one_short);
        text.write(&mut lent);
        assert_eq!(
            lent.finish(),
            Err(Overflow {
                needed: written.len(),
                capacity: written.len() - 1
            })
        );
    }

    /// The pairs of a link's keys that hold a value are written in the keys' order after the
    /// separator, joined by `;`, a key with no value passed over, and with no key holding one the
    /// separator is not written: zenoh-pico's text of an endpoint, behind `#` or behind nothing.
    /// Turned red by a separator written before a later pair (`before = ";"` left out), a key
    /// with no value written, or a separator written with no pair after it.
    #[test]
    fn the_pairs_a_link_keeps_are_written_in_its_keys_order() {
        let keys = ["iface", "tout", "join"];
        let write = |separator: &str, values: &[Option<&str>]| {
            let mut out: FixedText<64> = FixedText::new();
            EndpointText {
                scheme: "",
                address: AddressText::Text("udp/224.0.0.224:7447"),
                metadata: "",
                config: ConfigText::Pairs {
                    separator,
                    keys: &keys,
                    values,
                },
            }
            .write(&mut out);
            alloc::string::String::from(out.finish().expect("64 bytes hold the text"))
        };
        let values = [Some("lo"), None, Some("239.0.0.1")];
        assert_eq!(
            write("#", &values),
            "udp/224.0.0.224:7447#iface=lo;join=239.0.0.1"
        );
        assert_eq!(
            write("", &values),
            "udp/224.0.0.224:7447iface=lo;join=239.0.0.1"
        );
        assert_eq!(
            write("#", &[None, Some("10")]),
            "udp/224.0.0.224:7447#tout=10"
        );
        assert_eq!(write("#", &[None, None, None]), "udp/224.0.0.224:7447");
        assert_eq!(write("#", &[]), "udp/224.0.0.224:7447");
    }

    /// A socket's address is written after its scheme as `Display` writes it, an IPv6 one with
    /// its scope, and the metadata after it. Turned red by `AddressText::Socket` written otherwise
    /// than `socket_addr_text` writes it, or a scheme written without its `/`.
    #[test]
    fn a_socket_address_is_written_after_its_scheme_as_display_writes_it() {
        use core::net::{Ipv6Addr, SocketAddr, SocketAddrV6};
        let v4 = SocketAddr::from(([192, 168, 1, 50], 7447));
        let v6 = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
            7446,
            0,
            3,
        ));
        for at in [v4, v6] {
            let mut out: FixedText<64> = FixedText::new();
            EndpointText {
                scheme: "udp",
                address: AddressText::Socket(at),
                metadata: "rel=1",
                config: ConfigText::Span(""),
            }
            .write(&mut out);
            assert_eq!(out.finish(), Ok(alloc::format!("udp/{at}?rel=1").as_str()));
        }
    }
}
