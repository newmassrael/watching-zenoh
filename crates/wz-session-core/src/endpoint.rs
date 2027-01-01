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

use crate::address_text::{cut_host_port, may_be_a_host, read_port};
use crate::locator_grammar::{
    endpoint_locator, shows_the_value_of, split_byte, split_once_byte, tail_of, LinkKey, LinkKeys,
    LinkWords, PairRule, KEY_SEPARATOR, PAIR_SEPARATOR, TLS_MATERIAL,
};
use crate::text_out::{show, socket_addr_text, PieceOut, Pieces, SOCKET_ADDR_TEXT_LEN};

/// The scheme an endpoint's text opens with, as a tag: the name is compared once, by
/// [`read_endpoint`], and every reader after it tests the tag. Whether a build carries a link of
/// the scheme is that build's reader's to answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    /// No scheme: the text holds no `/`, or opens with it.
    Unnamed,
    /// A scheme no link of wz or zenoh-pico is named by, among them the text before a `/` that
    /// only the metadata or the config holds, which zenoh-pico reads as the scheme too.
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

    /// Whether the scheme's link is sealed: its config states what the link's peer is checked by.
    pub const fn is_sealed(self) -> bool {
        match self {
            Scheme::Tls | Scheme::Quic => true,
            #[cfg(feature = "link-dtls")]
            Scheme::Dtls => true,
            #[cfg(feature = "link-quic-datagram")]
            Scheme::QuicDatagram => true,
            _ => false,
        }
    }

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
    /// `#define SERIAL_CONFIG_MAPPING_BUILD`), and the `tls/` link's material
    /// ([`TLS_MATERIAL`]). `None` for a scheme zenoh-pico has no link for, whose config a reader
    /// reads by its own keys.
    pub const fn pico_config_keys(self) -> Option<&'static [LinkKey]> {
        match self {
            // `tout` means what pico's means: the wake period of a blocking receive (its
            // `SO_RCVTIMEO`), not a connect timeout. A program that reads its session itself waits
            // that long in a read that finds nothing, which the zenoh-pico library keeps
            // (`wz-capi-pico`'s `endpoint::ReadWait`); a session read by a thread shows the
            // program nothing of it, and no peer sees it. A receive it ends is read again
            // (`vendor/zenoh-pico/src/transport/common/rx.c` @ `while (ret == Z_ETIMEDOUT) {`,
            // `vendor/zenoh-pico/src/transport/unicast/read.c` @
            // `return _Z_UNICAST_PEER_READ_STATUS_PENDING_DATA;`), and a peer gone silent is
            // closed by the lease.
            Scheme::Tcp => Some(&[LinkKey::Tout]),
            Scheme::Udp => Some(&[LinkKey::Iface, LinkKey::Tout, LinkKey::Join]),
            Scheme::Reth => Some(&[
                LinkKey::Iface,
                LinkKey::Ethtype,
                LinkKey::Mapping,
                LinkKey::Whitelist,
            ]),
            // pico's WebSocket link reads `tout` as its TCP link does
            // (`vendor/zenoh-pico/src/link/unicast/ws.c` @
            // `char *tout_as_str = _z_str_intmap_get(&zl->_endpoint._config, WS_CONFIG_TOUT_KEY);`).
            Scheme::Ws => Some(&[LinkKey::Tout]),
            Scheme::Serial => Some(&[LinkKey::Baudrate]),
            Scheme::Tls => Some(&TLS_MATERIAL),
            Scheme::Unnamed
            | Scheme::Other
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
    /// in the metadata or the config makes the text before it a scheme no link is named by, as
    /// zenoh-pico reads the scheme before the first `/` of the text.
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
    /// The host and the port of an address written `<host>:<port>`, cut as zenoh-pico's links cut
    /// it: at its last `:`, the host out of a `[` and a `]` around it and not empty
    /// (`vendor/zenoh-pico/src/link/endpoint.c` @ `char *_z_endpoint_parse_host(`), and the port
    /// decimal digits up to 65535. Under zenoh-pico's rule (`endpoint-pair-rule`) white space and a
    /// `+` before the digits are read past, as its `strtoul` reads them
    /// (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `unsigned long port_val = strtoul(port, &endptr, 10);`). A port of 0 is told where it is
    /// written in digits alone, for a listener whose port the system chooses: it names nothing a
    /// dial reaches. `None` for any other text, a host that is neither an address nor a name among them
    /// ([`may_be_a_host`]), which no resolver would ever find.
    ///
    /// The host and the port of [`Self::address_parts`], for the door that judges an endpoint and
    /// every reader that hands its host on.
    #[inline]
    pub fn host_port(&self) -> Option<(&'a str, u16)> {
        let (host, _, port) = self.address_parts()?;
        may_be_a_host(host.as_bytes()).then_some((host, port))
    }

    /// The host, whether it is written as an IPv6 address is, in brackets with a `:` in it, and the
    /// port of an address, read as [`Self::host_port`] says, the address left for its reader to
    /// judge: the one reading of an endpoint's host and port, for the door that
    /// judges an endpoint and for the engine's reader of the socket address it names, so the two
    /// take the same texts. An IPv4 address or a name in brackets is read as it is without them, as
    /// zenoh-pico takes them off. The host is cut from its port by the image's one cut
    /// ([`crate::address_text::cut_host_port`]).
    #[inline]
    pub fn address_parts(&self) -> Option<(&'a str, bool, u16)> {
        address_parts(self.address)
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

/// [`EndpointView::address_parts`] of `address`, for a reader that cut it out of its endpoint itself.
// Out of line, where inlined each reader carried the port's rule.
#[inline(never)]
pub fn address_parts(address: &str) -> Option<(&str, bool, u16)> {
    let (host, bracketed, written) = cut_host_port(address.as_bytes())?;
    // The host opens the address, or the byte after its bracket.
    let from = usize::from(bracketed);
    let host = address.get(from..from.wrapping_add(host.len()))?;
    let digits = if PairRule::OF_THE_BUILD.is_pico() {
        past_strtouls_lead(written)
    } else {
        written
    };
    let port = read_port(digits)?;
    let bracketed = bracketed && host.as_bytes().contains(&b':');
    (!host.is_empty() && (port != 0 || digits.len() == written.len()))
        .then_some((host, bracketed, port))
}

/// `written` past what `strtoul` reads before a number's digits: C's white space, then a `+`. A `-`
/// is left, which no port is read after.
fn past_strtouls_lead(written: &[u8]) -> &[u8] {
    let start = written
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t'..=b'\r'))
        .unwrap_or(written.len());
    let rest = written.get(start..).unwrap_or_default();
    rest.strip_prefix(b"+").unwrap_or(rest)
}

/// `endpoint` cut into its parts ([`EndpointView`]): the text is scanned once for the first
/// separator, and only the metadata a `?` opens is scanned again for the `#` after it; the scheme
/// is compared with the names of the links once, here. Out of line: every reader of an endpoint
/// calls it, and in line each would carry the scan and the comparisons of its own.
#[inline(never)]
pub fn read_endpoint(endpoint: &str) -> EndpointView<'_> {
    let locator = endpoint_locator(endpoint);
    let (scheme, address) = match split_once_byte(locator, b'/') {
        Some((name, address)) => (Scheme::named(name), address),
        None if endpoint.bytes().any(|byte| byte == b'/') => (Scheme::Other, locator),
        None => (Scheme::Unnamed, locator),
    };
    // Cut once the scheme is read, so the frame holds the parts of one of the two at a time.
    let (metadata, config) = tail_of(endpoint, locator);
    EndpointView {
        locator,
        scheme,
        address,
        metadata,
        config,
        tail: locator.len() != endpoint.len(),
    }
}

impl EndpointView<'_> {
    /// Whether zenoh-pico's reading refuses the metadata, which it reads of every endpoint, its
    /// scheme's link built or not, with no key and before the config: a span that holds no `=`
    /// (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `z_result_t _z_locator_metadata_from_string(`).
    pub fn metadata_unread(&self) -> bool {
        !self.metadata.is_empty() && split_once_byte(self.metadata, KEY_SEPARATOR).is_none()
    }

    /// Whether an open takes the endpoint for the keys of its config, where `read` answers whether
    /// a pair is one its link, or the host that makes the link, reads. A key the link does not read
    /// asks for something no link here gives. On a sealed link ([`Scheme::is_sealed`]) that may be a
    /// check of the peer, so the endpoint is refused, `false`; on any other it is passed over, as
    /// upstream's links pass it over. Each is named in the log, by its key alone: a value may be a
    /// secret. `known` are the keys such a link reads, by which a word is told to be none of them
    /// ([`named_key`]).
    // Out of line, as few endpoints state a config, and one body for every reader of keys.
    #[cold]
    #[inline(never)]
    pub fn admits_keys(&self, known: LinkKeys, read: &dyn Fn(&str) -> bool) -> bool {
        let locator = self.locator;
        for pair in split_byte(self.config, PAIR_SEPARATOR) {
            if pair.is_empty() || read(pair) {
                continue;
            }
            if self.scheme.is_sealed() {
                let key = key_of(pair, known.longest());
                crate::diag_warn!(
                    "the endpoint {locator} is refused: its link reads no key `{key}`"
                );
                return false;
            }
            self.tell_passed_over(key_of(pair, known.longest()));
        }
        true
    }

    /// Name in the log each key of the metadata, for a reader that reads none of them and passes the
    /// span over: a priority or a reliability the text asks for is one its link does not have, and
    /// nothing else says so. A sealed link's text is told of as any other's, as no key of a metadata
    /// is a check of the peer. A span the build's rule refuses is not told of: its open says so.
    pub fn tell_unread_metadata(&self) {
        if !cfg!(feature = "log") || (PairRule::OF_THE_BUILD.is_pico() && self.metadata_unread()) {
            return;
        }
        for pair in split_byte(self.metadata, PAIR_SEPARATOR) {
            if !pair.is_empty() {
                self.tell_passed_over(key_of(pair, LinkKey::LONGEST));
            }
        }
    }

    /// Name in the log `key`, which the endpoint states, or its session for its link, and which no
    /// reader reads: the key alone, as its value may be a secret.
    pub fn tell_passed_over(&self, key: &str) {
        let locator = self.locator;
        crate::diag_warn!("the endpoint {locator}: the key `{key}` is passed over, unread");
    }
}

/// The key of a span's `pair` ([`named_key`]), where the longest of its link's is of `longest` bytes.
fn key_of(pair: &str, longest: usize) -> &str {
    let key = split_once_byte(pair, KEY_SEPARATOR).map_or("", |(key, _)| key);
    named_key(key, longest)
}

/// `key`, a text that stands where a key goes, as the log names it: the one judgement of every record
/// that names such a text. Its pair's value may be a secret, and so may what stands in a key's place, as
/// a secret ending in base64's `=` does. It is named only where it is written as the keys of the links
/// are, in small letters and `_` but for the `_base64` some end in, and where it is no longer than
/// `longest`, the bytes of the longest key it may be a misspelling of.
pub fn named_key(key: &str, longest: usize) -> &str {
    let name = key.strip_suffix("_base64").unwrap_or(key);
    let named = |byte: u8| byte.is_ascii_lowercase() || byte == b'_';
    if !name.is_empty() && key.len() <= longest && name.bytes().all(named) {
        key
    } else {
        "(a word)"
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
    /// The pairs `key=value` of the `keys` a reading took a word of, in the keys' order and
    /// joined by `;`, after `separator`; nothing when no key holds one. What zenoh-pico writes
    /// back of a config its link read with its keys, in the order of its link's mapping
    /// (`vendor/zenoh-pico/src/link/endpoint.c` @ `char *_z_endpoint_config_to_string(`), behind
    /// its own separator.
    Pairs {
        /// Written before the first pair.
        separator: &'a str,
        /// The keys, in the order their pairs are written.
        keys: &'a [LinkKey],
        /// The words the reading took.
        words: &'a LinkWords<'a>,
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

impl Pieces for EndpointText<'_> {
    fn put_to(&self, out: &mut dyn PieceOut) {
        self.write(out);
    }
}

/// The text as [`EndpointText::write`] puts it: what a log line names a link's end by.
impl core::fmt::Display for EndpointText<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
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
                words,
            } => {
                let mut before = separator;
                for &key in keys {
                    let Some(value) = words.get(key) else {
                        continue;
                    };
                    out.put(before);
                    out.put(key.written());
                    out.put("=");
                    out.put(value);
                    before = ";";
                }
            }
        }
    }
}

/// An endpoint's text as a log line, an error or a `Debug` form shows it: as it is written, but for
/// the value of each `name=value` whose name the build does not know to hold no secret
/// (`shows_the_value_of`), which is replaced by its length in bytes, its name shown where a key could
/// be so written ([`named_key`]), and for each piece of no name that is not itself a name the build knows, which may be a key written bare. A
/// piece is looked for after any of the text's separators and not after its `#` alone, since the
/// texts most often shown are the ones no reader could cut, and a pair at the start of a text that
/// names no address too.
#[derive(Clone, Copy)]
pub struct ShownEndpoint<'a>(pub &'a str);

/// Whether `name`, which the build does not know, is written as no key is ([`named_key`]).
fn is_no_key(name: &str) -> bool {
    !name.is_empty() && named_key(name, LinkKey::LONGEST) != name
}

/// One stretch of an endpoint's text, through the separator that ends it.
struct ShownPiece<'a> {
    /// What stands before the part not shown, empty where nothing does.
    name: &'a str,
    /// The part not shown, none in a stretch shown whole.
    hidden: Option<&'a str>,
    /// What is shown after it, the separator among it.
    after: &'a str,
}

impl<'a> ShownEndpoint<'a> {
    /// Each value the text hides, in its order: what a holder of the text must treat as a secret.
    pub fn hidden_values(self) -> impl Iterator<Item = &'a str> {
        self.pieces().filter_map(|piece| piece.hidden)
    }

    /// The text cut into its stretches: the one reading of which part of an endpoint is a secret.
    fn pieces(self) -> ShownPieces<'a> {
        ShownPieces {
            left: Some(self.0),
            first: true,
        }
    }
}

/// The stretches of an endpoint's text not read yet.
struct ShownPieces<'a> {
    left: Option<&'a str>,
    /// Whether the next is the text's first.
    first: bool,
}

impl<'a> Iterator for ShownPieces<'a> {
    type Item = ShownPiece<'a>;

    fn next(&mut self) -> Option<ShownPiece<'a>> {
        let first = core::mem::replace(&mut self.first, false);
        let mut rest = self.left?;
        let piece = rest.find(['?', '#', ';']).unwrap_or(rest.len());
        let piece = &rest[..piece];
        // Where in `rest` what is not shown begins.
        let hidden = match piece.split_once('=') {
            // The address, whose `=` is its own.
            Some((name, _)) if first && name.contains('/') => None,
            Some((name, value)) => match shows_the_value_of(name.trim()) {
                Some(true) => None,
                // The `=` of a base64 text's padding names nothing.
                None if value.bytes().all(|byte| byte == b'=') => Some(0),
                None if is_no_key(name.trim()) => Some(0),
                Some(false) | None => Some(name.len().saturating_add(1)),
            },
            None if first || piece.is_empty() || shows_the_value_of(piece).is_some() => None,
            None => Some(0),
        };
        let mut name = "";
        let hidden = hidden.map(|from| {
            let (before, value) = rest.split_at(from);
            let (value, after) = value.split_at(value.find(';').unwrap_or(value.len()));
            name = before;
            rest = after;
            value
        });
        let after = match rest.find(['?', '#', ';']) {
            Some(at) => {
                let (shown, after) = rest.split_at(at.saturating_add(1));
                self.left = Some(after);
                shown
            }
            None => {
                self.left = None;
                rest
            }
        };
        Some(ShownPiece {
            name,
            hidden,
            after,
        })
    }
}

impl core::fmt::Display for ShownEndpoint<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for piece in self.pieces() {
            let ShownPiece {
                name,
                hidden,
                after,
            } = piece;
            if let Some(value) = hidden {
                let len = value.len();
                let unnamed = if name.is_empty() { "no name, " } else { "" };
                write!(f, "{name}<{unnamed}{len} bytes>")?;
            }
            f.write_str(after)?;
        }
        Ok(())
    }
}

/// Quoted and escaped as a `str`'s `Debug` is.
impl core::fmt::Debug for ShownEndpoint<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use core::fmt::Write as _;

        struct Escaped<'a, 'f>(&'a mut core::fmt::Formatter<'f>);
        impl core::fmt::Write for Escaped<'_, '_> {
            fn write_str(&mut self, text: &str) -> core::fmt::Result {
                text.chars().try_for_each(|c| match c {
                    '\'' => self.0.write_char(c),
                    c => write!(self.0, "{}", c.escape_debug()),
                })
            }
        }

        f.write_char('"')?;
        write!(Escaped(f), "{self}")?;
        f.write_char('"')
    }
}

#[cfg(test)]
mod tests {
    use super::{
        key_of, read_endpoint, AddressText, ConfigText, EndpointText, EndpointView, Scheme,
        ShownEndpoint,
    };
    use crate::locator_grammar::split_locator_parts;
    use crate::locator_grammar::{read_link_config, LinkConfigRead, LinkKey, LinkKeys, PairRule};
    use crate::text_out::{FixedText, Overflow, SliceText};

    /// `written`'s config read by zenoh-pico's rule with the keys of pico's link for its scheme.
    fn pico_read(written: &str) -> LinkConfigRead<'_> {
        let view = read_endpoint(written);
        let keys = view.scheme.pico_config_keys().unwrap_or_default();
        read_link_config(view.config, LinkKeys::of(keys), PairRule::PICO)
    }

    /// The text zenoh-pico writes back of `written`: its locator and the pairs its link read, in
    /// the order of the link's keys, behind `#`.
    fn kept(written: &str) -> alloc::string::String {
        let view = read_endpoint(written);
        let read = pico_read(written);
        let mut out: FixedText<256> = FixedText::new();
        EndpointText {
            scheme: "",
            address: AddressText::Text(view.locator),
            metadata: "",
            config: ConfigText::Pairs {
                separator: "#",
                keys: view.scheme.pico_config_keys().unwrap_or_default(),
                words: &read.words,
            },
        }
        .write(&mut out);
        alloc::string::String::from(out.finish().expect("256 bytes hold the text"))
    }

    /// Whether zenoh-pico's reading refuses `written`, its metadata or its config.
    fn malformed(written: &str) -> bool {
        read_endpoint(written).metadata_unread() || pico_read(written).malformed
    }

    /// A link reads its keys past any it does not know, the last value of a key given twice
    /// standing, and writes what it kept in its own order of the keys; an empty pair is passed
    /// over, and a word with no `=` is malformed. zenoh-pico's own parser answers the rows of keys
    /// its link knows alike and ends at any other (`it_zenoh_pico_sys`'s `endpoint_link_table`).
    /// Turned red by a read that ends at an unknown key or an empty pair, keeps a key's first value,
    /// or writes the pairs in the order they came.
    #[test]
    fn a_link_reads_its_keys_past_one_it_does_not_know() {
        // The keys of a `reth/` and a `serial/` link are read where the build has the link.
        let reth = if LinkKey::Ethtype.read_by_the_build() {
            "reth/eth0#ethtype=8;whitelist=a"
        } else {
            "reth/eth0"
        };
        let serial = if LinkKey::Baudrate.read_by_the_build() {
            "serial/s#baudrate=9600"
        } else {
            "serial/s"
        };
        for (written, expected) in [
            ("udp/a:1#tout=5;iface=lo", "udp/a:1#iface=lo;tout=5"),
            ("udp/a:1#tout=5;tout=6", "udp/a:1#tout=6"),
            ("udp/a:1#tout=5;;tout=6", "udp/a:1#tout=6"),
            ("udp/a:1#x=1;iface=lo", "udp/a:1#iface=lo"),
            ("udp/a:1#tout=5;rel=1;iface=lo", "udp/a:1#iface=lo;tout=5"),
            ("udp/a:1?rel=1#join=x", "udp/a:1#join=x"),
            ("tcp/a:1#iface=lo;tout=5", "tcp/a:1#tout=5"),
            ("tcp/a:1", "tcp/a:1"),
            ("reth/eth0#whitelist=a;ethtype=8", reth),
            ("ws/a:1#tout=5", "ws/a:1#tout=5"),
            ("ws/a:1#path=x;tout=5", "ws/a:1#tout=5"),
            ("serial/s#baudrate=9600;exclusive=false", serial),
        ] {
            assert_eq!(kept(written), expected, "{written}");
        }
        assert!(malformed("udp/a:1#tout=5;iface"));
        assert!(malformed("udp/a:1#rel=1;iface"));
        assert!(malformed("udp/a:1#x;iface=lo"));
        assert!(!malformed("udp/a:1"));
        assert!(malformed("udp/a:1#;"));
        assert!(malformed("udp/a:1?rel#iface=lo"));
        assert!(read_endpoint("vsock/2:7447?rel").metadata_unread());
        assert!(!read_endpoint("vsock/2:7447?rel=1#x").metadata_unread());
        assert!(!read_endpoint("vsock/2:7447#x").metadata_unread());
        assert!(!read_endpoint("vsock/2:7447?").metadata_unread());
        assert!(!malformed("udp/a:1?rel=1#iface=lo"));
        let read = pico_read("udp/a:1#tout=5;iface=lo;join=g");
        assert_eq!(
            (
                read.words.get(LinkKey::Iface),
                read.words.get(LinkKey::Join),
                read.words.get(LinkKey::Ttl)
            ),
            (Some("lo"), Some("g"), None)
        );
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
            // A `/` past the locator makes the text before it a scheme no link has, as pico cuts
            // the scheme at the text's first `/` (`vendor/zenoh-pico/src/link/endpoint.c` @
            // `static z_result_t _z_locator_protocol_from_string(`).
            (
                "tcp?a/b",
                view("tcp", Scheme::Other, "tcp", "a/b", "", true),
            ),
            (
                "tcp#a/b",
                view("tcp", Scheme::Other, "tcp", "", "a/b", true),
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

    /// The config keys of zenoh-pico's links are listed for the six schemes whose links read
    /// keys, in their mapping's order, and for no other. Turned red by a key moved, added or left
    /// out, or a scheme given keys its pico link does not read.
    #[test]
    fn the_pico_config_keys_are_those_of_picos_mappings() {
        let names = |scheme: Scheme| {
            scheme.pico_config_keys().map(|keys| {
                keys.iter()
                    .map(|key| key.name())
                    .collect::<alloc::vec::Vec<_>>()
            })
        };
        assert_eq!(names(Scheme::Tcp), Some(alloc::vec!["tout"]));
        assert_eq!(
            names(Scheme::Udp),
            Some(alloc::vec!["iface", "tout", "join"])
        );
        assert_eq!(
            names(Scheme::Reth),
            Some(alloc::vec!["iface", "ethtype", "mapping", "whitelist"])
        );
        assert_eq!(names(Scheme::Ws), Some(alloc::vec!["tout"]));
        assert_eq!(names(Scheme::Serial), Some(alloc::vec!["baudrate"]));
        assert_eq!(
            names(Scheme::Tls),
            Some(alloc::vec![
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
            ])
        );
        for scheme in Scheme::NAMED
            .into_iter()
            .chain([Scheme::Unnamed, Scheme::Other])
            .filter(|scheme| {
                !matches!(
                    scheme,
                    Scheme::Tcp
                        | Scheme::Udp
                        | Scheme::Reth
                        | Scheme::Ws
                        | Scheme::Serial
                        | Scheme::Tls
                )
            })
        {
            assert_eq!(scheme.pico_config_keys(), None, "{scheme:?}");
        }
    }

    /// A host is cut from its port at the address's last `:`, out of the brackets around it, a port
    /// of 0 told where it is written in digits alone, and an address with no host or no port names
    /// none, nor does a host that is neither an address nor a name. Turned red by a cut at the first
    /// `:`, brackets left on the host, a port past 65535 read as one, or a host taken unjudged.
    #[test]
    fn a_host_is_cut_from_its_port_at_the_last_colon() {
        let host_port = |text| read_endpoint(text).host_port();
        for (text, host, port) in [
            ("tcp/1.2.3.4:7447", "1.2.3.4", 7447),
            ("tcp/[::1]:7447", "::1", 7447),
            ("tcp/[fe80::1%3]:1", "fe80::1%3", 1),
            (
                "tcp/[fe80::1%wz-no-such-if0]:1",
                "fe80::1%wz-no-such-if0",
                1,
            ),
            ("tcp/[::ffff:127.0.0.1]:1", "::ffff:127.0.0.1", 1),
            ("tcp/[localhost]:7447", "localhost", 7447),
            ("tcp/[127.0.0.1]:7447", "127.0.0.1", 7447),
            ("udp/host.example:65535", "host.example", 65535),
            ("tcp/::1:7447", "::1", 7447),
            ("tcp/fe80::1%eth0:7447", "fe80::1%eth0", 7447),
            ("tcp/127.1:7447", "127.1", 7447),
            ("tcp/0x7f.1:7447", "0x7f.1", 7447),
            ("tcp/20261229001234:7447", "20261229001234", 7447),
            ("tcp/h:007447", "h", 7447),
            ("tcp/127.0.0.1:0", "127.0.0.1", 0),
            ("udp/[::]:00", "::", 0),
            // The port is the address's: a tail is no part of it.
            ("tcp/h:7447#tout=5", "h", 7447),
        ] {
            assert_eq!(host_port(text), Some((host, port)), "{text}");
        }
        for none in [
            "tcp/host",
            "tcp/host:",
            "tcp/:7447",
            "tcp/[]:7447",
            "tcp/host:65536",
            "tcp/host:99999999999999999999",
            "tcp/host:7x",
            "tcp/host:7447 ",
            "tcp/host:-1",
            "tcp/[::1]",
            "tcp/[::zz]:7447",
            "tcp/[1::2::3]:7447",
            "tcp/[router:1]:7447",
            "tcp/a:b:7447",
            "tcp/[::1:7447",
            "tcp/::1]:7447",
            "tcp/[:7447",
            "tcp/[[::1]]:7447",
            "tcp/[router:7447",
            "tcp/127.0.0.256:7447",
            "tcp/[127.0.0.256]:7447",
            "tcp/[fe80::1%]:7447",
            "tcp/a/b:7447",
            "no-scheme",
            "",
        ] {
            assert_eq!(host_port(none), None, "{none}");
        }
    }

    /// An address's parts tell whether its host was written in brackets, which the reader of a
    /// socket address tells the family by, and an IPv4 address or a name so written is read as it
    /// is without them. Turned red by a host whose brackets are told where they were not both
    /// written, or by an IPv4 address in brackets told as one of IPv6.
    #[test]
    fn an_addresses_parts_tell_a_host_written_in_brackets() {
        let parts = |text| read_endpoint(text).address_parts();
        assert_eq!(parts("tcp/[::1]:7447"), Some(("::1", true, 7447)));
        assert_eq!(parts("tcp/1.2.3.4:7447"), Some(("1.2.3.4", false, 7447)));
        assert_eq!(parts("tcp/[1.2.3.4]:7447"), parts("tcp/1.2.3.4:7447"));
        assert_eq!(parts("tcp/[router]:7447"), Some(("router", false, 7447)));
        assert_eq!(parts("tcp/[:7447"), Some(("[", false, 7447)));
        assert_eq!(parts("tcp/::1]:7447"), Some(("::1]", false, 7447)));
        assert_eq!(parts("tcp/[]:7447"), None);
    }

    /// Under zenoh-pico's rule a port is read as its `strtoul` reads it, white space and one `+`
    /// before the digits read past, and a 0 so written is no port the system chooses; under zenoh's
    /// it is digits alone. Turned red by a lead the build's rule does not read past, or by a 0
    /// behind one told as a port of 0.
    #[test]
    fn a_port_is_read_past_what_the_builds_rule_reads_past() {
        let host_port = |text| read_endpoint(text).host_port();
        let pico = PairRule::OF_THE_BUILD == PairRule::PICO;
        for text in [
            "tcp/h: 7447",
            "tcp/h:\x0b7447",
            "tcp/h:+7447",
            "tcp/h:\t +7447",
        ] {
            assert_eq!(host_port(text), pico.then_some(("h", 7447)), "{text}");
        }
        for none in [
            "tcp/h: 0",
            "tcp/h:+0",
            "tcp/h:-0",
            "tcp/h:+",
            "tcp/h: ",
            "tcp/h:+ 7447",
            "tcp/h:++7447",
        ] {
            assert_eq!(host_port(none), None, "{none}");
        }
    }

    /// A `tls/` endpoint's config is read with zenoh-pico's `tls/` keys as every link's is, past a
    /// key the link does not know, and written back in the order of its link's mapping. Turned red by
    /// a key of the list left out, or one lost behind a key the link does not know.
    #[test]
    #[cfg(feature = "carries-tls-material-at-link")]
    fn a_tls_config_is_read_with_picos_tls_keys() {
        let text = "tls/127.0.0.1:7447#enable_mtls=1;root_ca_certificate_base64=AA;verify_name_on_connect=0;iface=lo;listen_certificate=x";
        let read = pico_read(text);
        assert!(!read.malformed);
        assert_eq!(read.words.get(LinkKey::EnableMtls), Some("1"));
        assert_eq!(read.words.get(LinkKey::RootCaCertificateBase64), Some("AA"));
        assert_eq!(read.words.get(LinkKey::VerifyNameOnConnect), Some("0"));
        assert_eq!(read.words.get(LinkKey::ListenCertificate), Some("x"));
        assert_eq!(
            kept(text),
            "tls/127.0.0.1:7447#root_ca_certificate_base64=AA;listen_certificate=x;enable_mtls=1;verify_name_on_connect=0"
        );
    }

    /// An endpoint of a sealed link is refused for a key its link does not read, a word with no
    /// `=` among them, wherever it stands; an endpoint of any other link is taken with it, and so
    /// is a sealed one whose every key is read, an empty pair among them. Turned red by a sealed
    /// scheme left out of the answer, or a judgement that ends at the first key read.
    #[test]
    fn a_sealed_endpoint_is_refused_for_a_key_its_link_does_not_read() {
        let takes = |text: &str| {
            read_endpoint(text)
                .admits_keys(LinkKeys::BUILT, &|pair: &str| pair.starts_with("read="))
        };
        for scheme in ["tls", "quic", "tcp", "udp", "ws", "serial", "unixpipe"] {
            let sealed = matches!(scheme, "tls" | "quic");
            for config in ["other=1", "read=1;other=1", "other=1;read=1", "read=1;word"] {
                let text = alloc::format!("{scheme}/h:1?rel=1#{config}");
                assert_eq!(takes(&text), !sealed, "{text}");
            }
            for config in ["", "read=1", "read=1;;read=2;"] {
                let text = alloc::format!("{scheme}/h:1#{config}");
                assert!(takes(&text), "{text}");
            }
        }
    }

    /// The length a word is told to be no key by is the table's: the longest name of the set asked, no
    /// less than any of it, and no set's is past every key's. Turned red by a set's length read of
    /// another, or by a longest key left out of the count.
    #[test]
    fn the_longest_key_of_a_set_is_its_tables() {
        let tout = LinkKeys::NONE.with(LinkKey::Tout);
        assert_eq!(LinkKeys::NONE.longest(), 0);
        assert_eq!(tout.longest(), "tout".len());
        let both = tout.with(LinkKey::Join).with(LinkKey::Iface);
        assert_eq!(both.longest(), "iface".len());
        assert!(both.longest() <= LinkKeys::BUILT.longest());
        assert!(LinkKeys::BUILT.longest() <= LinkKey::LONGEST);
        for key in [
            LinkKey::ConnectCertificateBase64,
            LinkKey::RetryPeriodIncreaseFactor,
        ] {
            assert!(key.name().len() <= LinkKey::LONGEST, "{}", key.name());
        }
    }

    /// The log names a key written as the links' are, misspelled or not, and nothing that may be a
    /// secret written where a key goes: hex or base64, with its padding read for a pair's `=`, and a
    /// word that is no pair. Nor is a word of small letters, longer than the longest key it could be a
    /// misspelling of. Turned red by the text before a pair's `=` named whatever it is, or however long.
    #[test]
    fn a_text_in_a_keys_place_is_named_only_where_it_reads_as_a_key() {
        for named in ["none", "enable_mlts", "root_ca_certificat_base64"] {
            let pair = alloc::format!("{named}=1");
            assert_eq!(key_of(&pair, named.len()), named, "as long as the longest");
            assert_eq!(
                key_of(&pair, named.len() - 1),
                "(a word)",
                "longer: {named}"
            );
        }
        for hidden in [
            "a1b2c3d4e5f60718293a4b5c6d7e8f90==",
            "a1b2c3d4e5f60718293a4b5c6d7e8f90=n",
            "obLD1OX2BxgpOktcbX6PkA==",
            "obLD1OX2BxgpOktcbX6PkA",
            "word",
            "=1",
            "_base64=1",
        ] {
            assert_eq!(key_of(hidden, LinkKey::LONGEST), "(a word)", "{hidden}");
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
        let keys = [LinkKey::Iface, LinkKey::Tout, LinkKey::Join];
        let write = |separator: &str, config: &str| {
            let read = read_link_config(config, LinkKeys::of(&keys), PairRule::PICO);
            let mut out: FixedText<64> = FixedText::new();
            EndpointText {
                scheme: "",
                address: AddressText::Text("udp/224.0.0.224:7447"),
                metadata: "",
                config: ConfigText::Pairs {
                    separator,
                    keys: &keys,
                    words: &read.words,
                },
            }
            .write(&mut out);
            alloc::string::String::from(out.finish().expect("64 bytes hold the text"))
        };
        let config = "join=239.0.0.1;iface=lo";
        assert_eq!(
            write("#", config),
            "udp/224.0.0.224:7447#iface=lo;join=239.0.0.1"
        );
        assert_eq!(
            write("", config),
            "udp/224.0.0.224:7447iface=lo;join=239.0.0.1"
        );
        assert_eq!(write("#", "tout=10"), "udp/224.0.0.224:7447#tout=10");
        assert_eq!(write("#", "x=1"), "udp/224.0.0.224:7447");
        assert_eq!(write("#", ""), "udp/224.0.0.224:7447");
    }

    /// The value of each secret's name, and of each name no reader knows, a secret's own mistyped
    /// among them, is shown by its length alone, wherever in the text the name stands; the name
    /// and what follows the value are shown. Turned red by a value shown unless its name is known
    /// for a secret's, or by a walk that looks for a name after the `#` alone.
    #[test]
    fn a_shown_endpoint_holds_no_secret() {
        for key in [
            "listen_private_key_raw",
            "listen_private_key_base64",
            "connect_private_key_raw",
            "connect_private_key_base64",
            "psk",
            " psk ",
            "pks",
            "psk_key",
            "ifaces",
            "",
        ] {
            for (before, after) in [
                ("tls/h:7447#", ""),
                ("tls/h:7447#", ";iface=lo"),
                ("tls/h:7447#iface=lo;", ";tout=5"),
                ("tls/h:7447?rel=1#", ""),
                ("tls/h:7447?", "#iface=lo"),
                ("tls;", ""),
                ("", ""),
            ] {
                // A separator of another span inside the value is the value's.
                let text = alloc::format!("{before}{key}=SEC#R?ET={after}");
                let value = if after.starts_with('#') {
                    "SEC#R?ET=#iface=lo"
                } else {
                    "SEC#R?ET="
                };
                let kept = if after.starts_with('#') { "" } else { after };
                let shown = alloc::format!("{before}{key}=<{} bytes>{kept}", value.len());
                assert_eq!(alloc::format!("{}", ShownEndpoint(&text)), shown);
                assert_eq!(
                    alloc::format!("{:?}", ShownEndpoint(&text)),
                    alloc::format!("{shown:?}")
                );
            }
        }
    }

    /// A piece of no name is shown by its length alone, one whose only `=` are the padding of its
    /// base64 among them; a name the build knows, written with no value, is shown. Turned red by a
    /// piece shown for having no `=`, by a padded one taken for a name, or by a text no key could be
    /// shown for the `=` after it.
    #[test]
    fn a_shown_endpoint_holds_no_piece_of_no_name() {
        for (text, shown) in [
            ("tls/h:1#SECRET", "tls/h:1#<no name, 6 bytes>"),
            (
                "tls/h:1#iface=lo;SEC#R?ET;tout=5",
                "tls/h:1#iface=lo;<no name, 8 bytes>;tout=5",
            ),
            ("tls/h:1?SECRET", "tls/h:1?<no name, 6 bytes>"),
            ("tls/h:1;SECRET", "tls/h:1;<no name, 6 bytes>"),
            ("tls/h:1#SECRET=", "tls/h:1#<no name, 7 bytes>"),
            (
                "tls/h:1#SECRET==;tout=5",
                "tls/h:1#<no name, 8 bytes>;tout=5",
            ),
            ("tls/h:1#iface;tout", "tls/h:1#iface;tout"),
            ("tls/h:1#IFACE", "tls/h:1#<no name, 5 bytes>"),
            ("tls/h:1#iface=", "tls/h:1#iface="),
            ("tls/h:1#SECRET=n", "tls/h:1#<no name, 8 bytes>"),
            (
                "tcp/h#a_secret_of_small_letters_and_no_digit=1;tout=5",
                "tcp/h#<no name, 40 bytes>;tout=5",
            ),
        ] {
            assert_eq!(alloc::format!("{}", ShownEndpoint(text)), shown);
        }
    }

    /// Each value a shown text hides is handed out by itself and in its order, and none of a text that
    /// is shown whole. Turned red by a value handed out with its name or with what follows it.
    #[test]
    fn a_shown_endpoint_hands_out_each_value_it_hides() {
        // A name the build does not know, written with no value, may be a padded secret and is handed
        // out whole; one it knows is not.
        let empty_psk = if LinkKey::Psk.read_by_the_build() {
            ""
        } else {
            "psk="
        };
        for (text, hidden) in [
            ("tcp/h:1#iface=lo;tout=5", [].as_slice()),
            ("tls/h:1#psk=S#1;iface=lo", &["S#1"]),
            ("tls/h:1#iface=lo;SECRET;psk=", &["SECRET", empty_psk]),
            ("", &[]),
        ] {
            assert!(
                ShownEndpoint(text)
                    .hidden_values()
                    .eq(hidden.iter().copied()),
                "{text}"
            );
        }
    }

    /// A text of names known to hold no secret is shown as it is written, an address that holds a
    /// `=` among them, and its `Debug` is the text's own.
    #[test]
    fn a_shown_endpoint_with_no_secret_is_the_text() {
        for text in [
            "",
            "tcp/127.0.0.1:7447",
            "no-slash",
            "udp/224.0.0.224:7447?rel=0;prio=1-3#iface=lo;join=239.0.0.1",
            "unixsock-stream//tmp/a=b",
            "unixsock-stream//tmp/a=b#iface=lo",
            "tcp/h:1;;?#",
            "\"'\\\n\u{e9}",
        ] {
            assert_eq!(alloc::format!("{}", ShownEndpoint(text)), text);
            assert_eq!(
                alloc::format!("{:?}", ShownEndpoint(text)),
                alloc::format!("{text:?}")
            );
        }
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
            let text = EndpointText {
                scheme: "udp",
                address: AddressText::Socket(at),
                metadata: "rel=1",
                config: ConfigText::Span(""),
            };
            text.write(&mut out);
            let written = alloc::format!("udp/{at}?rel=1");
            assert_eq!(out.finish(), Ok(written.as_str()));
            assert_eq!(alloc::format!("{text}"), written, "as a log line writes it");
        }
    }
}
