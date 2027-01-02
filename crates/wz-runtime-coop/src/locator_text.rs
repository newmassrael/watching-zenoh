// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An endpoint's text read into the [`Locator`] a link is opened towards, and why a text names
//! none.
//!
//! UDP, TCP and TLS over IPv4 or IPv6, by address (and `ws/`, at the same address, in a build with
//! WebSocket links, `ws`). A dial reads a host name too ([`read_dial_target`]), which the
//! network resolves as the dial begins; the readers of an address, [`parse_locator`] and
//! [`parse_listen_locator`], refuse a name as [`DialRefused::BadAddress`]. Another scheme, or a
//! `#config` part no link here reads, as [`DialRefused::Unsupported`]: a config key sets how a
//! link is made, and opening one without it would quietly drop what the writer asked for. A
//! dial of a `udp/` text, and a port to listen on, read the `iface` its socket is bound by
//! (`reads_config`), which the stack binds the socket by or refuses as the session's
//! `udp-interface-bind` says (`crate::udp_link::dial_socket`, `crate::udp_link::listen_socket`). A
//! `?metadata` span is read on every scheme as upstream's endpoint carries one, each key a
//! reader here knows read and every other key passed over (`metadata_part`), in a build that
//! reads one (`endpoint-metadata`), and refused as a part no link reads in one that does not. A build
//! with the QoS metadata of a link (`session-extqos`) reads an endpoint's `prio` and `rel`,
//! which its link offers in its handshake, and one with the buffers of a link's socket
//! (`stream-socket-buffers`) a `tcp/`, `tls/` or `udp/` endpoint's `#config` of `so_sndbuf` and
//! `so_rcvbuf`, which its dial or its listener applies. One that places a link's socket
//! (`link-socket-place`) reads `iface`, `bind` and `dscp` of the text of a `tcp/`, `tls/`, `udp/` or
//! `quic/` link to open (`crate::socket_place`). All are
//! permanent for the text. A build with serial links (`serial`) reads `serial/` too, with the
//! `#config` that is that link's own (`wz_session_core::locator_grammar`); without it the scheme
//! is one more this build does not carry; a build with unixpipe links (`unixpipe`) reads
//! `unixpipe/` with its `#file_mask` the same way. Whether a stack carries the protocol or the family is
//! the stack's to answer when it opens the link; a stack built without IPv6 reads its endpoints with
//! [`parse_locator_for`], so its image holds the IPv4 reader alone. A dial under the
//! `dial-address-reader` policy off, the only value of a build without that capability, hands a
//! resolving network's resolver every host it names, an address as well as a name, as zenoh-pico
//! does ([`read_dial_host`]), so a build without it links no reader of addresses for its dials;
//! [`dial_reader`] picks the reading.
//!
//! Written once for every engine over this runtime: the session shell's dialler and connection
//! manager, and a transport that dials and listens for a C ABI's session.

use core::net::SocketAddr;

#[cfg(feature = "vsock")]
use crate::session_drive::VsockLocator;
use crate::session_drive::{LinkProto, Locator};
#[cfg(feature = "serial")]
use crate::session_drive::{SerialLine, SerialLocator, SerialPath};
#[cfg(feature = "unixpipe")]
use crate::session_drive::{UnixpipeLocator, UnixpipePath};
#[cfg(feature = "unixsock-stream")]
use crate::session_drive::{UnixsockLocator, UnixsockPath};
use wz_session_core::address_text::{may_be_a_host, socket_addr_at, socket_addr_v4_at};
use wz_session_core::endpoint::{read_endpoint, EndpointView, Scheme};
#[cfg(feature = "quic")]
use wz_session_core::locator::{QuicCarriage, QuicStreams};
#[cfg(feature = "endpoint-metadata")]
use wz_session_core::locator_grammar::pairs;
#[cfg(feature = "quic")]
use wz_session_core::locator_grammar::QUIC_TUNING_KEYS;
use wz_session_core::locator_grammar::{
    config_extent, read_link_config, LinkConfigRead, LinkConfigRow, LinkKey, LinkKeys, PairRule,
    BATCH_KEYS, SOCKET_PLACE_KEYS, TLS_MATERIAL_KEYS, TLS_PSK_KEYS,
};
#[cfg(feature = "serial")]
use wz_session_core::locator_grammar::{
    read_serial_locator, SerialAddress, SerialTextError, ZENOH_SERIAL_KEYS,
};
#[cfg(feature = "unixpipe")]
use wz_session_core::locator_grammar::{read_unixpipe_locator, UnixpipeTextError};
use wz_session_core::transport_refusal::DialRefused;

/// The longest host name a dial reads, as written (RFC 1035 section 2.3.4's name without its
/// final dot): a resolver of the network is handed it in a buffer of this many bytes and its
/// terminator.
pub const HOST_NAME_MAX: usize = 253;

/// What a dial's endpoint text reaches ([`read_dial_target`]): the locator of an address, or a
/// host name the network resolves as the dial begins.
// A path's text is held in place up to MAX_LOCATOR_LEN, with a heap or without one, so the
// variants that name a path are as large as the bound; a value of this type is a step's, on the
// stack, never a table's row, and boxing the large ones would take the heap a fixed build has not.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialTarget<'a> {
    /// The address the text names.
    At(Locator),
    /// A host the text names, dialled at the addresses the network resolves it to.
    Named(NamedHost<'a>),
}

/// A host name, the port a dial of it reaches and the link it opens there: a `udp/`, `tcp/` or
/// `tls/` endpoint, or `ws/` in a build with WebSocket links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NamedHost<'a> {
    host: &'a str,
    port: u16,
    link: NamedLink,
}

/// The link a dial of a [`NamedHost`] opens at each address the host resolves to: what a dial
/// keeps of the host to pass to its next address when the network refuses one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedLink {
    /// A link of the IP scheme.
    Ip(LinkProto),
    /// A WebSocket link.
    #[cfg(feature = "ws")]
    Ws,
    /// A QUIC link that carries its frames so.
    #[cfg(feature = "quic")]
    Quic(QuicCarriage),
    /// A DTLS link.
    #[cfg(feature = "dtls")]
    Dtls,
}

impl NamedLink {
    /// The locator of this link at `at`.
    pub fn locator(self, at: SocketAddr) -> Locator {
        match self {
            NamedLink::Ip(proto) => Locator::ip(proto, at),
            #[cfg(feature = "ws")]
            NamedLink::Ws => Locator::ws(at),
            #[cfg(feature = "quic")]
            NamedLink::Quic(carriage) => Locator::quic_carrying(at, carriage),
            #[cfg(feature = "dtls")]
            NamedLink::Dtls => Locator::dtls(at),
        }
    }
}

impl<'a> NamedHost<'a> {
    /// The host as the dial's text wrote it: at most [`HOST_NAME_MAX`] bytes, no 0 byte; a name
    /// ([`Self::is_name`]) where the reader of addresses read the text first ([`read_dial_target`]),
    /// and an address as well where the resolver reads every host (`read_dial_host`).
    pub fn host(&self) -> &'a str {
        self.host
    }

    /// Whether the host is a name the resolver looks up in the system's host files and name
    /// servers, rather than an address it reads by the C library's grammar (`192.0.2.1`, `127.1`,
    /// an IPv6 address), which asks neither: told by the host's text, the same whichever reading
    /// handed the host on.
    pub fn is_name(&self) -> bool {
        is_host_name(self.host.as_bytes())
    }

    /// The port the dial reaches at every address of the host, never 0; or the port to listen on,
    /// 0 for one the stack chooses (`read_listen_host`).
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The locator a dial of the host opens at `at`, one of the addresses it resolved to.
    pub fn locator(&self, at: SocketAddr) -> Locator {
        self.link.locator(at)
    }

    /// The link a dial of the host opens at each of its addresses.
    pub fn link(&self) -> NamedLink {
        self.link
    }
}

/// Read a dial's endpoint text, for a network that `resolves` host names or not: the address
/// [`parse_locator`] reads, or, where that reader finds no address, a host name and a port,
/// `<scheme>/<host>:<port>` (zenoh-pico hands the same host to its resolver,
/// `vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `getaddrinfo(`). Every other refusal
/// is that reader's. The reading of a dial under the `dial-address-reader` policy on
/// ([`dial_reader`]).
///
/// The network's resolver is what decides whether a name names a host, so a name is refused here
/// only where handing it on would go wrong: past [`HOST_NAME_MAX`] bytes, which the resolver's
/// buffer does not hold with its terminator; with a 0 byte, at which a C resolver would read a
/// shorter name; and with a last label (before one final `.`) that does not open with a letter
/// (RFC 3696 section 2), which a C resolver reads as a number (`127.1`, `0x7f.1`), so a text the
/// address reader refused would reach an address after all: each is [`DialRefused::NoHost`]. A
/// label's length, its `-` and the
/// bytes it is made of are the resolver's to judge, as zenoh-pico leaves them.
///
/// A name read is refused before any resolver is asked on a platform without a resolver, where no
/// dial of it reaches the host written ([`DialRefused::NoResolver`]). A link that names its peer to
/// the server (a `tls/` or `quic/` handshake, a `ws/` request) is handed the endpoint it dials
/// (`crate::stream_link::DialPeer`) and names the host written, at whichever address the name
/// resolved to.
///
/// Without `dial-address-reader` a network that resolves is handed every host the text names,
/// as [`read_dial_host`] reads it, and the reader of addresses reads for a network without a
/// resolver alone.
pub fn read_dial_target(endpoint: &str, resolves: bool) -> Result<DialTarget<'_>, DialRefused> {
    #[cfg(not(feature = "dial-address-reader"))]
    if resolves {
        return read_dial_host(endpoint);
    }
    let (link, parts) = match reading(endpoint, true) {
        Reading::Read(read) => return read.map(DialTarget::At),
        Reading::Ip(link, parts, _) => (link, parts),
    };
    match socket_addr::<true>(&parts, false) {
        Ok(at) => Ok(DialTarget::At(link.locator(at))),
        Err(DialRefused::BadAddress) => match named_host(link, &parts) {
            None if resolves && states_a_host(&parts) => Err(no_host(link)),
            None => Err(DialRefused::BadAddress),
            Some(_) if !resolves => Err(DialRefused::NoResolver),
            Some(name) => Ok(DialTarget::Named(name)),
        },
        Err(refused) => Err(refused),
    }
}

/// A dial's endpoint text read for a network whose resolver reads every host a dial names, an
/// address as well as a name (the `dial-address-reader` policy off): the host is handed to the
/// resolver as written, as zenoh-pico hands each endpoint's host to `getaddrinfo`
/// (`vendor/zenoh-pico/src/link/endpoint.c` @ `char *_z_endpoint_parse_host(`), so an address is
/// read by the resolver's grammar and no reader of addresses is linked for the dial. The host is
/// the text before the last `:`, out of the brackets an IPv6 address is written in, and the port
/// the text after it, read as every reader here reads one.
///
/// Refused before the resolver: a scheme no link here carries and a `#config` part no link here
/// reads ([`DialRefused::Unsupported`]), as [`read_dial_target`] refuses them; no port, a port of
/// 0 or past 65535 and no host ([`DialRefused::BadAddress`]); and a host that is neither an address
/// nor a name (`wz_session_core::address_text::may_be_a_host`), or one past [`HOST_NAME_MAX`] bytes
/// or with a 0 byte, which the resolver's buffer would not hold or would read shorter
/// ([`DialRefused::NoHost`]). A host the
/// resolver answers no address for is the dial's refusal of a link the other end did not take, as a
/// name's is.
pub fn read_dial_host(endpoint: &str) -> Result<DialTarget<'_>, DialRefused> {
    read_host(endpoint, false)
}

/// The host `endpoint` names, handed to the resolver as written: a dial's ([`read_dial_host`]) and
/// a listener's ([`read_listen_target`]), whose port of 0 (`any_port`) is the stack's to choose.
fn read_host(endpoint: &str, any_port: bool) -> Result<DialTarget<'_>, DialRefused> {
    let (link, parts) = match reading(endpoint, true) {
        Reading::Read(read) => return read.map(DialTarget::At),
        Reading::Ip(link, parts, _) => (link, parts),
    };
    if parts.tail {
        return Err(DialRefused::Unsupported);
    }
    let Some((host, _, port)) = parts
        .address_parts()
        .filter(|(_, _, port)| *port != 0 || any_port)
    else {
        return Err(DialRefused::BadAddress);
    };
    if !may_be_a_host(host.as_bytes()) || host.len() > HOST_NAME_MAX || host.bytes().any(|b| b == 0)
    {
        return Err(no_host(link));
    }
    Ok(DialTarget::Named(NamedHost { host, port, link }))
}

/// The host name a dial's endpoint text names, read as [`read_dial_host`] hands a host to the
/// resolver, so every reading of a dial (with the reader of addresses or without it) names the
/// one host: `None` for a text that names an address ([`NamedHost::is_name`]) and for one no
/// dial reads. What a secure channel checks the server's certificate against at each address the
/// name resolved to (`crate::stream_link::DialPeer::host_name`).
pub fn dial_host_name(endpoint: &str) -> Option<&str> {
    match read_dial_host(endpoint) {
        Ok(DialTarget::Named(name)) if name.is_name() => Some(name.host()),
        _ => None,
    }
}

/// [`read_dial_target`] over a network without a resolver, under either value of the
/// `dial-address-reader` policy: an address read by the reader of addresses, and a name refused
/// as one no dial reaches ([`DialRefused::NoResolver`]).
pub fn read_dial_address(endpoint: &str) -> Result<DialTarget<'_>, DialRefused> {
    read_dial_target(endpoint, false)
}

/// [`read_dial_target`] over a network that resolves, under the `dial-address-reader` policy
/// on: an address read by the reader of addresses, and a name alone handed to the resolver.
#[cfg(feature = "dial-address-reader")]
pub fn read_dial_by_reader(endpoint: &str) -> Result<DialTarget<'_>, DialRefused> {
    read_dial_target(endpoint, true)
}

/// How a dial's endpoint text is read: the reader of one of a dial's texts.
pub type DialReader<'a> = fn(&'a str) -> Result<DialTarget<'a>, DialRefused>;

/// The reading of a dial over a network that `resolves` host names or not, under the
/// `dial-address-reader` policy `reads_addresses` (off, the only value a build without that
/// capability holds, where `reads_addresses` is not read): a network without a resolver reads an
/// address alone ([`read_dial_address`]); one that resolves is handed every host under the policy
/// off, as zenoh-pico hands it to `getaddrinfo` ([`read_dial_host`]), and a name alone under the
/// policy on ([`read_dial_target`]). The open's dial (`crate::dial`) and the config door read a
/// dial by what this picks, so the two never judge a text apart.
// Always inlined, so a stack's constant and a build's policy pick the reader where it is asked
// for, and a build links the readers its stacks read with and no other.
#[inline(always)]
pub fn dial_reader<'a>(resolves: bool, reads_addresses: bool) -> DialReader<'a> {
    if !resolves {
        return read_dial_address;
    }
    #[cfg(feature = "dial-address-reader")]
    if reads_addresses {
        let by_reader: DialReader<'a> = read_dial_by_reader;
        return by_reader;
    }
    #[cfg(not(feature = "dial-address-reader"))]
    let _ = reads_addresses;
    read_dial_host
}

/// Whether the text of a dial states a host and a port, whatever the host reads as.
fn states_a_host(parts: &EndpointView<'_>) -> bool {
    parts.address_parts().is_some_and(|(_, _, port)| port != 0)
}

/// The refusal of a host stated with its port that no resolver is handed, on `link`.
fn no_host(link: NamedLink) -> DialRefused {
    DialRefused::NoHost {
        as_it_opens: matches!(link, NamedLink::Ip(LinkProto::Tls)),
    }
}

/// The host name and port of an IP scheme's address, cut by the view's one cut of a host from its
/// port ([`EndpointView::host_port`]), or `None` for a text that names none and for a port of 0,
/// which no dial reaches.
fn named_host<'a>(link: NamedLink, parts: &EndpointView<'a>) -> Option<NamedHost<'a>> {
    let (host, port) = parts.host_port()?;
    (port != 0 && is_host_name(host.as_bytes())).then_some(NamedHost { host, port, link })
}

/// Whether `host` is handed to the network's resolver as a name ([`read_dial_target`]).
fn is_host_name(host: &[u8]) -> bool {
    if host.len() > HOST_NAME_MAX {
        return false;
    }
    // One walk over the bytes, as a slice search would bring in a search body of its own: a 0
    // byte refuses the name, and the first byte of each label is kept until the next dot, so the
    // one kept at the end opens the last label.
    let mut opening = None;
    let mut at_label = true;
    for &byte in host.strip_suffix(b".").unwrap_or(host) {
        match byte {
            // No byte of a name (RFC 1123 section 2.1); a C resolver reads a host that holds a
            // `:` as an IPv6 address, whose first digit may be a letter.
            0 | b':' => return false,
            b'.' => {
                at_label = true;
                opening = None;
            }
            _ if at_label => {
                at_label = false;
                opening = Some(byte);
            }
            _ => {}
        }
    }
    opening.is_some_and(|byte| byte.is_ascii_alphabetic())
}

/// Read `udp/<a.b.c.d>:<port>`, `tcp/[<ipv6>]:<port>`, `tls/...` into the locator it
/// names: an IPv4 address or a bracketed IPv6 one, as zenoh writes them. A port of 0 names
/// nothing to dial.
pub fn parse_locator(endpoint: &str) -> Result<Locator, DialRefused> {
    parse_endpoint::<true>(endpoint, false, false)
}

/// [`parse_locator`] for a stack that opens IPv6 links only when `ipv6` says so, its
/// `Bind::IPV6` or `SessionLinks::IPV6`. With `false` a bracketed address is refused as
/// [`DialRefused::Unsupported`], which is what the stack's socket would answer for the family,
/// whether or not the text is a well-formed IPv6 address; every other text reads as
/// [`parse_locator`] reads it. Always inlined, so that the stack's constant picks one reader where
/// it is called and an image of a stack without IPv6 links no reader of IPv6 text.
#[inline(always)]
pub fn parse_locator_for(endpoint: &str, ipv6: bool) -> Result<Locator, DialRefused> {
    if ipv6 {
        parse_endpoint::<true>(endpoint, false, false)
    } else {
        parse_endpoint::<false>(endpoint, false, false)
    }
}

/// Read the locator of a port to listen on: [`parse_locator`]'s text, where a port of 0 is
/// the stack's to choose and the locator it is bound to then names the port it chose.
pub fn parse_listen_locator(endpoint: &str) -> Result<Locator, DialRefused> {
    parse_endpoint::<true>(endpoint, true, true)
}

/// Whether the form of the endpoint `view` is the reading of is one the build's rule takes, its
/// metadata and its config: one it refuses names no link ([`DialRefused::BadAddress`]). The form of
/// a text whose link reads no key here ([`config_keys_of`]) is its reader's to judge.
pub fn is_well_formed(view: &EndpointView<'_>) -> bool {
    if !PairRule::OF_THE_BUILD.is_pico() || config_keys_of(view.scheme).is_none() {
        return true;
    }
    let read = config_extent(view.config, LinkKeys::NONE, PairRule::OF_THE_BUILD);
    !read.malformed && !metadata_malformed(view)
}

/// Whether an open takes `endpoint` for the keys of its config: a key no reader of the build reads
/// of its scheme refuses a sealed link's and is told of any other's
/// (`wz_session_core::endpoint::EndpointView::admits_keys`). The keys are those its link reads
/// ([`config_keys_of`]) and, of a `tls/` or a `dtls/` endpoint, those of the material the host
/// makes the link of. A build that honours no key of the metadata (no `endpoint-metadata`) and
/// passes the span over, as zenoh-pico's rule has it, tells of each key of it
/// (`EndpointView::tell_unread_metadata`). The open asks it once of each endpoint to dial and to
/// listen on, in one place for both.
pub fn admits_keys(endpoint: &str) -> bool {
    let view = read_endpoint(endpoint);
    #[cfg(not(feature = "endpoint-metadata"))]
    if PairRule::OF_THE_BUILD.is_pico() {
        view.tell_unread_metadata();
    }
    let read = match view.scheme {
        Scheme::Tls => tls_text_keys(),
        #[cfg(feature = "dtls")]
        Scheme::Dtls => dtls_text_keys(),
        #[cfg(feature = "quic")]
        Scheme::Quic => quic_keys(),
        #[cfg(feature = "quic-datagram")]
        Scheme::QuicDatagram => quic_keys(),
        // Its link reads one key by its own reader, which no set holds, beside its statement's.
        Scheme::Unixpipe => {
            use wz_session_core::locator_grammar::{split_once_byte, UNIXPIPE_FILE_MASK_KEY};
            return view.admits_keys(LinkKeys::BUILT, &|pair: &str| {
                split_once_byte(pair, b'=').is_some_and(|(key, _)| key == UNIXPIPE_FILE_MASK_KEY)
                    || statement_keys().reads(pair)
            });
        }
        scheme => match config_keys_of(scheme) {
            Some(read) => read,
            // No link of the build opens it.
            None => return true,
        },
    };
    #[cfg(feature = "dtls")]
    for key in dtls_leaves(&view).into_iter().flatten() {
        view.tell_passed_over(key.name());
    }
    view.admits_keys(read, &|pair: &str| read.reads(pair))
}

/// Whether every key the config of a sealed link's endpoint, read as `view`, states is one a link of
/// its protocol has: asked by whoever makes the link's material, before it, so that a key misspelled
/// is refused as one and not as the material it left out. A `dtls/` endpoint is asked of the
/// `tls/` link's keys, as a certificate beside its pre-shared key is refused by the material's own
/// judgement; the open asks [`admits_keys`] of each endpoint after.
pub fn has_sealed_keys_alone(view: &EndpointView<'_>) -> bool {
    let read = match view.scheme {
        #[cfg(feature = "quic")]
        Scheme::Quic => quic_keys(),
        #[cfg(feature = "quic-datagram")]
        Scheme::QuicDatagram => quic_keys(),
        _ => tls_text_keys(),
    };
    let known = match view.scheme {
        #[cfg(feature = "dtls")]
        Scheme::Dtls => dtls_text_keys(),
        _ => read,
    };
    view.admits_keys(known, &|pair: &str| read.reads(pair))
}

/// The keys the `tls/` endpoint of the `dtls` transport `view` is the reading of states that its
/// `dtls/` link has no reader of: those of the socket of a stream. None of any other endpoint.
#[cfg(feature = "dtls")]
fn dtls_leaves(view: &EndpointView<'_>) -> [Option<LinkKey>; 5] {
    let left = if tls_names_dtls(view) {
        keys_off_the_row(view).without(MATERIAL_KEYS)
    } else {
        LinkKeys::NONE
    };
    let words = read_link_config(view.config, left, PairRule::OF_THE_BUILD).words;
    [
        LinkKey::SoSndbuf,
        LinkKey::SoRcvbuf,
        LinkKey::Iface,
        LinkKey::Bind,
        LinkKey::Dscp,
    ]
    .map(|key| words.get(key).map(|_| key))
}

/// The keys of a sealed link's endpoint its host makes the link of: a certificate's and a pre-shared
/// key's.
const MATERIAL_KEYS: LinkKeys = TLS_MATERIAL_KEYS.and(TLS_PSK_KEYS);

/// The keys of the `tls/` or the `dtls/` endpoint `view` is the reading of that the text its row
/// holds leaves out: those of its material, which may be a secret or name a file by a path of any
/// length and are no part of where the link goes, and of a `tls/` endpoint of the `dtls` transport
/// every key of a `tls/` link its `dtls/` link has no reader of ([`tls_names_dtls`]).
pub fn keys_off_the_row(view: &EndpointView<'_>) -> LinkKeys {
    #[cfg(feature = "dtls")]
    if tls_names_dtls(view) {
        return tls_text_keys().without(link_keys(NamedLink::Dtls));
    }
    #[cfg(not(feature = "dtls"))]
    let _ = view;
    MATERIAL_KEYS
}

/// The keys of a `tls/` endpoint's config that a reader of the build reads: its link's and those
/// of the material the link is made of.
pub fn tls_text_keys() -> LinkKeys {
    link_keys(NamedLink::Ip(LinkProto::Tls)).and(MATERIAL_KEYS)
}

/// The keys of a `dtls/` endpoint's config that a reader of the build reads: its link's and those of
/// the pre-shared key the link is made of.
#[cfg(feature = "dtls")]
fn dtls_text_keys() -> LinkKeys {
    link_keys(NamedLink::Dtls).and(TLS_PSK_KEYS)
}

/// Whether `view` is a `tls/` endpoint whose transport is `dtls`
/// (`wz_session_core::locator_grammar::TRANSPORT_KEY`): the link it names is the `dtls/` one of its
/// address, whose text the engine keeps in place of the `tls/` one, so the endpoint's key is found
/// by it. Its config is read as a `tls/` link's material is, by the build's rule.
#[cfg(feature = "dtls")]
pub fn tls_names_dtls(view: &EndpointView<'_>) -> bool {
    view.scheme == Scheme::Tls && {
        let read = read_link_config(view.config, tls_text_keys(), PairRule::OF_THE_BUILD);
        read.words.get(LinkKey::Transport) == Some("dtls")
    }
}

/// The keys of a `#config` span the one reading of an endpoint of `scheme` reads by the build's
/// rule (`link_keys`, `serial_keys`), for another reader of the same span; `None` for a scheme whose link reads no key by them here.
pub fn config_keys_of(scheme: Scheme) -> Option<LinkKeys> {
    Some(match scheme {
        Scheme::Udp => link_keys(NamedLink::Ip(LinkProto::Udp)),
        Scheme::Tcp => link_keys(NamedLink::Ip(LinkProto::Tcp)),
        Scheme::Tls => link_keys(NamedLink::Ip(LinkProto::Tls)),
        #[cfg(feature = "ws")]
        Scheme::Ws => link_keys(NamedLink::Ws),
        #[cfg(feature = "dtls")]
        Scheme::Dtls => link_keys(NamedLink::Dtls),
        #[cfg(feature = "serial")]
        Scheme::Serial => serial_keys(),
        #[cfg(feature = "unixsock-stream")]
        Scheme::UnixsockStream => statement_keys(),
        #[cfg(feature = "vsock")]
        Scheme::Vsock => statement_keys(),
        _ => return None,
    })
}

/// Whether an endpoint's `?metadata` span is refused by its form alone, in a build that honours no
/// key of it (no `endpoint-metadata`) and reads by zenoh-pico's rule: pico reads the span of every
/// endpoint with no key and refuses it where it holds no `=`
/// (`vendor/zenoh-pico/src/link/endpoint.c` @ `z_result_t _z_locator_metadata_from_string(`). A
/// build that honours a key of it judges the span by its pairs whatever the rule
/// (`metadata_part`), and one of zenoh's rule that honours none refuses a span it holds.
fn metadata_malformed(view: &EndpointView<'_>) -> bool {
    !cfg!(feature = "endpoint-metadata")
        && PairRule::OF_THE_BUILD.is_pico()
        && view.metadata_unread()
}

/// What the text of a port to listen on names over a network that `resolves` host names or not.
/// Over one that does, in a build that listens on names (`listen-host-names`), every host is handed
/// to the resolver as a dial's is ([`read_dial_host`]), an address as well as a name and a port of 0
/// with it: zenoh-pico's listen hands each to `getaddrinfo`
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `if (getaddrinfo(s_address, s_port, &hints, &ep->_iptcp) != 0) {`), and zenoh's to its own
/// resolver (`io/zenoh-link-commons/src/lib.rs` @ `pub async fn get_ip_addrs(`), so the listener
/// links no reader of addresses. Otherwise the text names an address alone
/// ([`parse_listen_locator`]). The listener and the door that says what a config asks of a device
/// read a text by this one, so neither takes what the other refuses.
// Always inlined, so a stack's constant picks the reader, as [`dial_reader`]'s callers pick one.
#[inline(always)]
pub fn read_listen_target(endpoint: &str, resolves: bool) -> Result<DialTarget<'_>, DialRefused> {
    if cfg!(feature = "listen-host-names") && resolves {
        read_host(endpoint, true)
    } else {
        parse_listen_locator(endpoint).map(DialTarget::At)
    }
}

/// An endpoint's text, read for a stack that opens IPv6 links when `IPV6` is true; `opens` for
/// the text of a port to listen on, whose config keys are a link's to open ([`reads_config`]).
fn parse_endpoint<const IPV6: bool>(
    endpoint: &str,
    any_port: bool,
    opens: bool,
) -> Result<Locator, DialRefused> {
    match reading(endpoint, opens) {
        Reading::Read(read) => read,
        Reading::Ip(link, parts, _) => {
            socket_addr::<IPV6>(&parts, any_port).map(|at| link.locator(at))
        }
    }
}

/// What an endpoint's text names to this runtime: a link reached at a socket address and the view
/// of the text ([`Reading::Ip`]), or the reading of a link of another kind, or the refusal of a
/// scheme no link here carries ([`Reading::Read`]).
// A path's text is held in place up to MAX_LOCATOR_LEN, with a heap or without one, so the
// variants that name a path are as large as the bound; a value of this type is a step's, on the
// stack, never a table's row, and boxing the large ones would take the heap a fixed build has not.
#[allow(clippy::large_enum_variant)]
enum Reading<'a> {
    Ip(NamedLink, EndpointView<'a>, LinkConfigRow),
    Read(Result<Locator, DialRefused>),
}

/// The one reading of an endpoint's text, for the reader of an address and the reader of a dial's
/// text alike: the text read by the grammar's one reader of an endpoint, and its scheme's tag
/// matched once; `opens` for the reading of the text of a link to open, a dial's or a port's to
/// listen on, whose config keys are a link's to open ([`reads_config`]). Out of line: in line,
/// each reader carried the comparison of the scheme of its own.
#[inline(never)]
fn reading(endpoint: &str, opens: bool) -> Reading<'_> {
    let mut view = read_endpoint(endpoint);
    let link = match view.scheme {
        Scheme::Udp => NamedLink::Ip(LinkProto::Udp),
        Scheme::Tcp => NamedLink::Ip(LinkProto::Tcp),
        Scheme::Tls => NamedLink::Ip(LinkProto::Tls),
        // A WebSocket link is reached at a socket address as a TCP one is
        // (`io/zenoh-links/zenoh-link-ws/src/lib.rs` @ `pub async fn get_ws_addr(`), so its text is
        // read by the same reader. Upstream's link reads no config key and this engine's takes
        // the batch of its links alone (`link-settings`), so any other `#` part is refused
        // (`link_keys`).
        #[cfg(feature = "ws")]
        Scheme::Ws => NamedLink::Ws,
        // A DTLS link is reached at a socket address as a UDP one is. Its pre-shared key is read by
        // the host that opens its sessions and taken off the text this reader is handed, so one
        // left in it is a key no link reads.
        #[cfg(feature = "dtls")]
        Scheme::Dtls => NamedLink::Dtls,
        #[cfg(feature = "serial")]
        Scheme::Serial => return Reading::Read(serial_endpoint(endpoint)),
        #[cfg(feature = "unixpipe")]
        Scheme::Unixpipe => return Reading::Read(unixpipe_endpoint(endpoint)),
        #[cfg(feature = "unixsock-stream")]
        Scheme::UnixsockStream => return Reading::Read(unixsock_endpoint(&view)),
        #[cfg(feature = "vsock")]
        Scheme::Vsock => return Reading::Read(vsock_endpoint(&view)),
        // A QUIC link is reached at a socket address as a TCP one is; its `?metadata` keys are
        // read here and the address behind them by the IP reader, which refuses any part left.
        #[cfg(feature = "quic")]
        Scheme::Quic => return quic_reading(view, false, opens),
        #[cfg(feature = "quic-datagram")]
        Scheme::QuicDatagram => return quic_reading(view, true, opens),
        _ => return Reading::Read(Err(DialRefused::Unsupported)),
    };
    // Neither rule reads or refuses anything of a text that ends with its address, as most do.
    let mut row = LinkConfigRow::default();
    if view.tail {
        if let Err(refused) = take_parts(&mut view, &mut row, link, opens) {
            return Reading::Read(Err(refused));
        }
    }
    Reading::Ip(link, view, row)
}

/// What the link `endpoint` names reads of its `#config` span, as the one reading of the text
/// read it (`reading`): the values the dial or the listener of the link applies, read with the
/// rest of the text and not again apart from it. A link of another kind, a text of no link here
/// (a dial of no endpoint among them) and one no link here opens state none; a value its key's row refuses is that reading's refusal,
/// [`DialRefused::BadValue`], as an address it does not read is.
pub fn link_config(endpoint: &str) -> Result<LinkConfigRow, DialRefused> {
    match reading(endpoint, true) {
        Reading::Ip(_, _, row) => Ok(row),
        Reading::Read(Err(why @ (DialRefused::BadAddress | DialRefused::BadValue))) => Err(why),
        Reading::Read(_) => Ok(LinkConfigRow::default()),
    }
}

/// Take off the view of an IP scheme's text the parts this build reads, into the `row` of the
/// values its link reads of it: its `?metadata` span, read on every scheme ([`metadata_part`]) or,
/// in a build that honours no key of it, by its form as the build's rule judges it
/// ([`metadata_malformed`]), and a `#config` span, read in one walk
/// (`wz_session_core::locator_grammar::read_link_config`). A span the rule refuses names no link
/// ([`DialRefused::BadAddress`]), and a value a key's row refuses opens none
/// ([`DialRefused::BadValue`]). A key the link does not read
/// ([`link_keys`]) is passed over, which the open tells ([`admits_keys`]), but on a sealed link,
/// where it is [`DialRefused::Unsupported`]: the open refuses such a text before it is read here,
/// and a text learned from a node is read here first. A key that places a socket is read where the
/// text is a link's to open (`opens`), and is [`DialRefused::Unsupported`] on an address read
/// alone, as nothing binds a socket for it.
// Out of line: most texts end with their address, and the reading of one lies under all an open reads
// of it.
#[inline(never)]
fn take_parts(
    view: &mut EndpointView<'_>,
    row: &mut LinkConfigRow,
    link: NamedLink,
    opens: bool,
) -> Result<(), DialRefused> {
    // zenoh's endpoint has no empty part, and a build of its rule that honours no metadata reads
    // none: what is left of the text is the IP reader's to refuse.
    if !PairRule::OF_THE_BUILD.is_pico() {
        let honoured = cfg!(feature = "endpoint-metadata") || view.metadata.is_empty();
        if !honoured || (view.metadata.is_empty() && view.config.is_empty()) {
            return Ok(());
        }
    }
    let read = read_link_config(view.config, link_keys(link), PairRule::OF_THE_BUILD);
    if read.malformed || metadata_malformed(view) {
        return Err(DialRefused::BadAddress);
    }
    #[cfg(feature = "endpoint-metadata")]
    if !view.metadata.is_empty() {
        metadata_part(view.metadata, metadata_reader(link))?;
    }
    if read.bad.is_some() || bad_mark(&read) {
        return Err(DialRefused::BadValue);
    }
    let placed = read.words.get(LinkKey::Iface).is_some() || states_a_place(&read);
    if (read.left && view.scheme.is_sealed()) || (placed && !opens) {
        return Err(DialRefused::Unsupported);
    }
    view.tail = false;
    *row = read.row;
    Ok(())
}

/// Whether `read` holds a `dscp` its links refuse as no mark, in a build that marks a link's packets
/// (`link-socket-place`): the text opens no link then, as a buffer its row refuses opens none.
fn bad_mark(read: &LinkConfigRead<'_>) -> bool {
    cfg!(feature = "link-socket-place")
        && read.words.get(LinkKey::Dscp).is_some_and(|written| {
            wz_session_core::locator_grammar::parse_dscp_value(written).is_none()
        })
}

/// Whether `read` holds a key that places a socket beside its NIC, in a build whose links read it
/// (`link-socket-place`).
fn states_a_place(read: &LinkConfigRead<'_>) -> bool {
    cfg!(feature = "link-socket-place")
        && (read.words.get(LinkKey::Bind).is_some() || read.words.get(LinkKey::Dscp).is_some())
}

/// What the text of a link to open says of the place of its socket (`crate::socket_place`), each
/// value as written.
#[cfg(feature = "link-socket-place")]
pub(crate) struct PlaceWords<'a> {
    pub(crate) scheme: Scheme,
    pub(crate) iface: Option<&'a str>,
    pub(crate) bind: Option<&'a str>,
    pub(crate) dscp: Option<&'a str>,
}

#[cfg(feature = "link-socket-place")]
impl PlaceWords<'_> {
    /// Whether the text says anything of it.
    pub(crate) fn any(&self) -> bool {
        self.iface.is_some() || self.bind.is_some() || self.dscp.is_some()
    }
}

/// The [`PlaceWords`] of `endpoint`, by the walk and the keys the reading of its text reads it by;
/// none of a scheme whose link reads no such key.
#[cfg(feature = "link-socket-place")]
pub(crate) fn place_words(endpoint: &str) -> PlaceWords<'_> {
    let view = read_endpoint(endpoint);
    let keys = match view.scheme {
        Scheme::Tcp | Scheme::Tls | Scheme::Udp => config_keys_of(view.scheme),
        #[cfg(feature = "quic")]
        Scheme::Quic => Some(quic_keys()),
        #[cfg(feature = "quic-datagram")]
        Scheme::QuicDatagram => Some(quic_keys()),
        _ => None,
    };
    let read = read_link_config(
        view.config,
        keys.unwrap_or(LinkKeys::NONE),
        PairRule::OF_THE_BUILD,
    );
    PlaceWords {
        scheme: view.scheme,
        iface: read.words.get(LinkKey::Iface),
        bind: read.words.get(LinkKey::Bind),
        dscp: read.words.get(LinkKey::Dscp),
    }
}

/// The host and the port `written` names, `<host>:<port>` with a port of 0 the stack's to choose,
/// for the resolver: an address a config value names, cut and bounded as an endpoint's own is
/// ([`read_dial_host`]). `None` for a text the resolver would not read whole.
#[cfg(feature = "link-socket-place")]
pub(crate) fn address_host(written: &str) -> Option<NamedHost<'_>> {
    let (host, port) = EndpointView {
        locator: written,
        scheme: Scheme::Tcp,
        address: written,
        metadata: "",
        config: "",
        tail: false,
    }
    .host_port()?;
    (host.len() <= HOST_NAME_MAX && !host.bytes().any(|b| b == 0)).then_some(NamedHost {
        host,
        port,
        link: NamedLink::Ip(LinkProto::Tcp),
    })
}

/// The keys that place the socket of a link to open (`opens`), in a build whose links read them
/// (`link-socket-place`). An address read alone refuses them ([`take_parts`]).
fn place_keys() -> LinkKeys {
    if cfg!(feature = "link-socket-place") {
        SOCKET_PLACE_KEYS
    } else {
        LinkKeys::NONE
    }
}

/// The keys of a `#config` span this build reads on `link`: zenoh-pico's link timeout on a `tcp/`,
/// a `udp/` or a `ws/` link, which both presets open with whatever its value
/// (`wz_session_core::locator_grammar::TOUT_KEY`), and with `stream-socket-buffers` the two
/// buffers of the socket of a `tcp/` or a `tls/` link, as upstream's links of those schemes read
/// them, and of a `udp/` one, whose datagrams no peer sends again,
/// with `link-settings` the batch of the endpoint's links and whether they batch at all on
/// every link here but a QUIC one, whose reader takes its own (`quic_keys`). The batch
/// is judged by the open before a link reads its text, and read by the link's statement
/// (`LinkSettings::read_endpoint_config`). Under zenoh-pico's
/// rule the keys of pico's own links too: a
/// `udp/` link's groups, and a `tls/` link's material and pre-shared key, read with
/// the session's apart from the text (`wz_session_core::endpoint::Scheme::pico_config_keys`).
/// The text of a `udp/` link to open (`opens`), a dial's or a port's to listen on, reads the
/// interface its socket is bound by too (`iface`), as zenoh-pico's unicast UDP open does
/// (`vendor/zenoh-pico/src/link/unicast/udp.c` @
/// `const char *iface = _z_str_intmap_get(&self->_endpoint._config, UDP_CONFIG_IFACE_KEY);`) and
/// zenoh's dial and listener do (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @
/// `let iface = config.get(BIND_INTERFACE);`), which the stack binds the socket by as the session's
/// `udp-interface-bind` says (`crate::udp_link::dial_socket`, `crate::udp_link::listen_socket`);
/// an address read alone refuses the key, as nothing binds a socket for it. With
/// `link-socket-place` such a text of a `tcp/` or a `tls/` link reads it too, and each of the three
/// the address its socket is bound to and the mark of its packets ([`place_keys`]).
fn link_keys(link: NamedLink) -> LinkKeys {
    let pico = PairRule::OF_THE_BUILD.is_pico();
    let tout = LinkKeys::NONE.with(LinkKey::Tout);
    let buffers = if cfg!(feature = "stream-socket-buffers") {
        LinkKeys::NONE
            .with(LinkKey::SoSndbuf)
            .with(LinkKey::SoRcvbuf)
    } else {
        LinkKeys::NONE
    };
    let batches = statement_keys();
    let place = place_keys();
    match link {
        NamedLink::Ip(LinkProto::Tcp) => tout.and(buffers).and(batches).and(place),
        NamedLink::Ip(LinkProto::Udp) if pico => tout
            .with(LinkKey::Iface)
            .with(LinkKey::Join)
            .and(buffers)
            .and(batches)
            .and(place),
        NamedLink::Ip(LinkProto::Udp) => tout
            .with(LinkKey::Iface)
            .and(buffers)
            .and(batches)
            .and(place),
        NamedLink::Ip(LinkProto::Tls) if pico => buffers
            .and(batches)
            .and(TLS_MATERIAL_KEYS)
            .and(TLS_PSK_KEYS)
            .and(place),
        NamedLink::Ip(LinkProto::Tls) => buffers.and(batches).and(place),
        #[cfg(feature = "ws")]
        NamedLink::Ws => tout.and(batches),
        #[cfg(feature = "quic")]
        NamedLink::Quic(_) => LinkKeys::NONE,
        #[cfg(feature = "dtls")]
        NamedLink::Dtls => batches,
    }
}

/// The keys of a `#config` span every link's statement reads of its endpoint, whatever its scheme:
/// with `link-settings` the batch of the endpoint's links and whether they batch at all, and with
/// `link-times` the waits and times of its links (`LinkSettings::read_endpoint_config`).
fn statement_keys() -> LinkKeys {
    let batches = if cfg!(feature = "link-settings") {
        BATCH_KEYS
    } else {
        LinkKeys::NONE
    };
    if cfg!(feature = "link-times") {
        batches
            .and(wz_session_core::locator_grammar::RETRY_KEYS)
            .and(wz_session_core::locator_grammar::LINK_TIME_KEYS)
    } else {
        batches
    }
}

/// The keys a `serial/` link reads by the build's rule, beside its statement's
/// ([`statement_keys`]): zenoh-pico's link reads its rate alone
/// (`vendor/zenoh-pico/include/zenoh-pico/link/config/serial.h` @
/// `#define SERIAL_CONFIG_BAUDRATE_STR "baudrate"`), zenoh's its four ([`ZENOH_SERIAL_KEYS`]).
#[cfg(feature = "serial")]
fn serial_keys() -> LinkKeys {
    let link = if PairRule::OF_THE_BUILD.is_pico() {
        LinkKeys::NONE.with(LinkKey::Baudrate)
    } else {
        ZENOH_SERIAL_KEYS
    };
    link.and(statement_keys())
}

/// How the link an endpoint names reads its `?metadata` span beside the keys every link here reads.
#[cfg(feature = "endpoint-metadata")]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MetadataReader {
    /// A link that reads none of the span's keys itself: what it offers is the QoS band and
    /// class alone, read by the transport whatever the protocol.
    Link,
    /// A `udp/` or a `dtls/` link, which carries no reliable class (upstream's reliable UDP link).
    Udp,
    /// A `quic/` link, which reads the class (`rel`) and how it carries its frames
    /// (`multistream`, `mixed_rel`) itself (`quic_carriage`).
    #[cfg(feature = "quic")]
    Quic,
}

/// The reader of the `?metadata` span of an IP scheme's text on `link`.
#[cfg(feature = "endpoint-metadata")]
fn metadata_reader(link: NamedLink) -> MetadataReader {
    match link {
        NamedLink::Ip(LinkProto::Udp) => MetadataReader::Udp,
        #[cfg(feature = "dtls")]
        NamedLink::Dtls => MetadataReader::Udp,
        _ => MetadataReader::Link,
    }
}

#[cfg(feature = "endpoint-metadata")]
impl MetadataReader {
    /// The reader here that takes `key`: the link of this kind for the keys it reads itself, and
    /// the transport for the QoS band and class on every other.
    fn taker(self, key: &str) -> KeyTaker {
        match key {
            #[cfg(feature = "quic")]
            "rel" | "multistream" | "mixed_rel" if self == Self::Quic => KeyTaker::Link,
            "prio" | "rel" => KeyTaker::Transport,
            _ => KeyTaker::None,
        }
    }
}

/// Which reader takes a key of a `?metadata` span ([`MetadataReader::taker`]).
#[cfg(feature = "endpoint-metadata")]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum KeyTaker {
    /// The link, for how it carries its frames.
    #[cfg(feature = "quic")]
    Link,
    /// The transport, for the band and the class of the link, which a build without the QoS
    /// metadata of a link reads by no reader.
    Transport,
    /// No reader here: the key is passed over.
    None,
}

/// An endpoint's `?metadata` span read as every link here reads it, whatever its scheme. Upstream's
/// endpoint carries a span of any keys and each of its links and its transport read the keys they
/// know of it (`commons/zenoh-protocol/src/core/endpoint.rs` @ `pub fn metadata(&self) -> Metadata<'_> {`),
/// so a key no reader here knows is passed over, as upstream passes it over, and told once to the
/// process's diagnostics (`tell_passed_over`); a span upstream does not read as `key=value`
/// pairs, no pair or a pair with no key, names no endpoint ([`DialRefused::BadAddress`]). The
/// keys known are the QoS band and class, `prio` and `rel`, which upstream's transport reads into
/// the link's `QoSLink` state whatever the protocol
/// (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs` @ `let metadata = endpoint.metadata();`),
/// and the keys the link itself reads (`MetadataReader`). A build with the QoS metadata of a
/// link (`session-extqos`) reads the band and the class as the session core reads them
/// (`wz_session_core::extqos::qos_link_from_metadata`): a value upstream refuses is
/// [`DialRefused::BadValue`]; `rel=1` on `udp/`, which names upstream's reliable UDP link,
/// which this engine does not carry, is [`DialRefused::Unsupported`]. A build without it refuses a
/// span that states a band, or a class a link does not read itself, as
/// [`DialRefused::Unsupported`]: its link would offer another band or class than the one the text
/// asked for.
#[cfg(feature = "endpoint-metadata")]
fn metadata_part(metadata: &str, reader: MetadataReader) -> Result<(), DialRefused> {
    // One walk over the span's pairs reads its form, the band or class a build without the QoS
    // metadata refuses, and the first key no reader knows, so the span is cut once, by the
    // grammar's one walk of a span's pairs (`pairs`), which cuts at the bytes: a cut at the
    // character searches the text through `core`'s char searcher, whose slicing keeps a panic in
    // the image.
    let mut formed = false;
    #[cfg(not(feature = "session-extqos"))]
    let mut states_qos = false;
    let mut passed_over = None;
    for pair in pairs(metadata) {
        formed = true;
        // A pair with no `=` names no key; one whose `=` opens it names an empty one, which
        // upstream refuses (`commons/zenoh-protocol/src/core/parameters.rs` @
        // `pub fn is_well_formed(s: &str) -> bool {`).
        let Ok((key, _)) = pair else {
            continue;
        };
        if key.is_empty() {
            return Err(DialRefused::BadAddress);
        }
        match reader.taker(key) {
            #[cfg(feature = "quic")]
            KeyTaker::Link => {}
            KeyTaker::Transport => {
                #[cfg(not(feature = "session-extqos"))]
                {
                    states_qos = true;
                }
            }
            KeyTaker::None => passed_over = passed_over.or(Some(key)),
        }
    }
    if !formed {
        return Err(DialRefused::BadAddress);
    }
    #[cfg(feature = "session-extqos")]
    {
        use wz_session_core::reliability::Reliability;
        let stated = wz_session_core::extqos::qos_link_from_metadata(metadata)
            .map_err(|_| DialRefused::BadValue)?;
        if reader == MetadataReader::Udp
            && stated.and_then(|stated| stated.reliability) == Some(Reliability::Reliable)
        {
            return Err(DialRefused::Unsupported);
        }
    }
    #[cfg(not(feature = "session-extqos"))]
    if states_qos {
        return Err(DialRefused::Unsupported);
    }
    if let Some(key) = passed_over {
        tell_passed_over(key);
    }
    Ok(())
}

/// Whether a key passed over has been told: the first one is, once for the process, as a dial
/// reads its endpoint again at each attempt and a reader is called more than once for one text.
#[cfg(feature = "endpoint-metadata")]
static PASSED_OVER_TOLD: crate::atomic::AtomicBool = crate::atomic::AtomicBool::new(false);

/// Tell the process's diagnostics that a `?metadata` key no link here reads was passed over, the
/// first time one is: whether this call told it.
#[cfg(feature = "endpoint-metadata")]
fn tell_passed_over(key: &str) -> bool {
    if PASSED_OVER_TOLD.swap(true, core::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    wz_session_core::diag_warn!(
        "endpoint metadata key `{}` is read by no link here and is passed over, as upstream's \
         links pass over a key they do not read; later such keys are passed over untold",
        wz_session_core::endpoint::named_key(key, LinkKey::LONGEST)
    );
    true
}

/// Read what a link whose text names no socket address reads past its locator: its `?metadata` span
/// ([`metadata_part`]) and of its `#config` the keys of its statement ([`statement_keys`]), any
/// other key passed over, which the open tells ([`admits_keys`]). A bare `?` or `#` is
/// [`DialRefused::Unsupported`].
#[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
fn read_past_locator(view: &EndpointView<'_>) -> Result<(), DialRefused> {
    if !view.metadata.is_empty() {
        metadata_part(view.metadata, MetadataReader::Link)?;
    } else if view.tail && view.config.is_empty() {
        return Err(DialRefused::Unsupported);
    }
    let read = read_link_config(view.config, statement_keys(), PairRule::OF_THE_BUILD);
    if read.malformed {
        return Err(DialRefused::BadAddress);
    }
    if read.bad.is_some() {
        return Err(DialRefused::BadValue);
    }
    Ok(())
}

/// The reading of a QUIC endpoint's text, `datagrams` where its scheme names the link of
/// datagrams alone whatever its `rel` (`Scheme::QuicDatagram`).
#[cfg(feature = "quic")]
fn quic_reading(view: EndpointView<'_>, datagrams: bool, opens: bool) -> Reading<'_> {
    match quic_carriage(&view, datagrams, opens) {
        Ok(carriage) => Reading::Ip(
            NamedLink::Quic(carriage),
            EndpointView {
                tail: false,
                ..view
            },
            LinkConfigRow::default(),
        ),
        Err(refused) => Reading::Read(Err(refused)),
    }
}

/// The socket address an IP scheme's endpoint names, read for a stack that opens IPv6 links when
/// `IPV6` is true. A part of the text its reading left (`take_parts`), a `#config` part no link
/// here reads or an empty `?` or `#`, is refused as one no link here honours. A port of 0 is taken only where `any_port` says the stack chooses one. Out of
/// line, one body for each family set a stack reads, called by every reader of an address.
#[inline(never)]
fn socket_addr<const IPV6: bool>(
    parts: &EndpointView<'_>,
    any_port: bool,
) -> Result<SocketAddr, DialRefused> {
    if parts.tail {
        return Err(DialRefused::Unsupported);
    }
    // The address is a socket address's text, as zenoh resolves a locator's address
    // (`io/zenoh-link-commons/src/lib.rs` @ `pub async fn get_ip_addrs(`): `a.b.c.d:port`, or an
    // IPv6 address in brackets, `[x:y::z]:port` with a `%scope` inside them, a number or, where
    // the build reads the host's interfaces, a name, which is
    // the text zenoh-pico takes the host out of too (`vendor/zenoh-pico/src/link/endpoint.c` @
    // `char *_z_endpoint_parse_host(`). A name the node has no resolver for is refused.
    //
    // A socket address's text is IPv6's when it opens with a bracket and IPv4's otherwise, as
    // `SocketAddr`'s own reader tells them apart: the image's one reader of both reads it, and a
    // stack without IPv6 calls the IPv4 one alone, so it never reaches the bracketed form's.
    // Its host and port are the door's reading of them (`EndpointView::address_parts`), the port
    // read by the build's rule as zenoh-pico's links read it, for a dial and a listener alike
    // (`vendor/zenoh-pico/src/link/endpoint.c` @
    // `unsigned long port_val = strtoul(port, &endptr, 10);`).
    let (host, bracketed, port) = parts.address_parts().ok_or(DialRefused::BadAddress)?;
    if !IPV6 && bracketed {
        return Err(DialRefused::Unsupported);
    }
    let read = if IPV6 {
        socket_addr_at(host.as_bytes(), bracketed, port)
    } else {
        socket_addr_v4_at(host.as_bytes(), port).map(SocketAddr::V4)
    };
    let at = read.ok_or(DialRefused::BadAddress)?;
    if at.port() == 0 && !any_port {
        return Err(DialRefused::BadAddress);
    }
    Ok(at)
}

/// How a `quic/` endpoint's text asks its link to carry its frames, read off its `?metadata` span
/// as upstream's QUIC links read it. `rel=0` names upstream's link of QUIC datagrams alone
/// (`io/zenoh-link/src/lib.rs` @ `#[cfg(all(feature = "transport_quic", feature = "transport_quic_datagram"))]`),
/// as wz's own `quic-datagram/` scheme does whatever its `rel` (`datagrams`), as the session core
/// reads it (`Proto::QuicDatagram`): a link of datagrams, which reads no stream key, as
/// upstream's does not. Any other text names the streamed link, its `multistream` and `mixed_rel` keys, each `0`, `1`
/// or `auto`, read as upstream's streamed link reads them
/// (`io/zenoh-link-commons/src/quic/unicast.rs` @ `fn compute_alpn_protocols(`).
///
/// A build with the QoS metadata of a link (`session-extqos`) reads its `prio` too, the band its
/// link offers in its handshake whatever the protocol, as on an IP link; a build without it
/// refuses a span that states one, and a key no reader here knows is passed over, as on every
/// scheme here ([`metadata_part`]). A `#config` span of any key but the link's own
/// ([`quic_keys`]) is [`DialRefused::Unsupported`], its TLS material reaching the
/// dial apart from the text, as is a link of datagrams in a build without them
/// (`quic-datagram`), as upstream refuses `rel=0` without `transport_quic_datagram`. A value
/// upstream refuses is [`DialRefused::BadValue`], the text opening no link either reads.
#[cfg(feature = "quic")]
fn quic_carriage(
    view: &EndpointView<'_>,
    datagrams: bool,
    opens: bool,
) -> Result<QuicCarriage, DialRefused> {
    use wz_session_core::locator::config_span_value;
    if !view.config.is_empty() {
        let read = read_link_config(view.config, quic_keys(), PairRule::OF_THE_BUILD);
        let placed = read.words.get(LinkKey::Iface).is_some() || states_a_place(&read);
        if read.left || read.malformed || (placed && !opens) {
            return Err(DialRefused::Unsupported);
        }
        if bad_mark(&read) {
            return Err(DialRefused::BadValue);
        }
        if !opens && (read.words.get(LinkKey::Iface).is_some() || states_a_place(&read)) {
            return Err(DialRefused::Unsupported);
        }
    }
    if !view.metadata.is_empty() {
        metadata_part(view.metadata, MetadataReader::Quic)?;
    }
    // Upstream parses `rel` as a `u8` and compares it with its two classes
    // (`commons/zenoh-protocol/src/core/mod.rs` @ `impl FromStr for Reliability {`).
    let best_effort = match config_span_value(view.metadata, "rel").map(str::parse::<u8>) {
        None | Some(Ok(1)) => false,
        Some(Ok(0)) => true,
        Some(_) => return Err(DialRefused::BadValue),
    };
    if best_effort || datagrams {
        return quic_datagrams();
    }
    QuicStreams::from_metadata(view.metadata)
        .map(QuicCarriage::Streams)
        .map_err(|_| DialRefused::BadValue)
}

/// The keys of a `#config` span this build reads on a `quic/` text: those its link's statement
/// reads, as on every other link here ([`statement_keys`]), those the host reads its connections'
/// datagrams by ([`QUIC_TUNING_KEYS`]), and those that place its socket ([`place_keys`]), which an
/// address read alone refuses. No other key: the link's TLS material reaches the dial apart from the text.
#[cfg(feature = "quic")]
fn quic_keys() -> LinkKeys {
    statement_keys().and(QUIC_TUNING_KEYS).and(place_keys())
}

/// The carriage of a link of QUIC datagrams, in a build that carries one.
#[cfg(feature = "quic-datagram")]
fn quic_datagrams() -> Result<QuicCarriage, DialRefused> {
    Ok(QuicCarriage::Datagrams)
}

/// A build without links of QUIC datagrams refuses the text that names one.
#[cfg(all(feature = "quic", not(feature = "quic-datagram")))]
fn quic_datagrams() -> Result<QuicCarriage, DialRefused> {
    Err(DialRefused::Unsupported)
}

/// A `serial/` endpoint's text read into its locator, its `#config` by the build's rule with the
/// keys its link reads ([`serial_keys`]). A line that cannot be read, its rate with it as
/// zenoh-pico's validator reads both (`vendor/zenoh-pico/src/link/transport/upper/serial_protocol.c`
/// @ `z_result_t _z_serial_endpoint_valid(`), a span the rule refuses, or a
/// device path longer than a row of the build names ([`SerialPath`]), is
/// [`DialRefused::BadAddress`]; a `?metadata` span is read as on every scheme here
/// ([`metadata_part`]). A listener
/// reads the same text: a line has no port for the stack to choose. Handed only a text whose scheme
/// the reading's tag named `serial/`; another scheme would be one no link here carries.
#[cfg(feature = "serial")]
fn serial_endpoint(endpoint: &str) -> Result<Locator, DialRefused> {
    let read = read_serial_locator(endpoint, serial_keys(), PairRule::OF_THE_BUILD).map_err(
        |refused| match refused {
            SerialTextError::NotSerialScheme => DialRefused::Unsupported,
            SerialTextError::EmptyAddress | SerialTextError::BadNumber(_) => {
                DialRefused::BadAddress
            }
        },
    )?;
    if read.malformed {
        return Err(DialRefused::BadAddress);
    }
    if !read.metadata.is_empty() {
        metadata_part(read.metadata, MetadataReader::Link)?;
    }
    let line = match read.address {
        SerialAddress::Device(path) => {
            SerialLine::device(SerialPath::new(path).ok_or(DialRefused::BadAddress)?)
        }
        SerialAddress::Pins { tx, rx } => SerialLine::pins(tx, rx),
    };
    Ok(Locator::Serial(SerialLocator {
        line,
        baudrate: read.baudrate,
        options: read.options,
    }))
}

/// A `unixpipe/` endpoint's text read into its locator. An empty path, or a path longer than a row
/// of the build names with the suffix of a link's end ([`UnixpipePath`]), is
/// [`DialRefused::BadAddress`], and a `file_mask` that is no decimal `u32`
/// [`DialRefused::BadValue`]; a `?metadata` span is read as on every scheme
/// here ([`metadata_part`]). A listener reads the same text: a
/// path has no port for the stack to choose. Handed only a text whose scheme the reading's tag
/// named `unixpipe/`; another scheme would be one no link here carries.
#[cfg(feature = "unixpipe")]
fn unixpipe_endpoint(endpoint: &str) -> Result<Locator, DialRefused> {
    let read = read_unixpipe_locator(endpoint).map_err(|refused| match refused {
        UnixpipeTextError::NotUnixpipeScheme => DialRefused::Unsupported,
        UnixpipeTextError::EmptyPath => DialRefused::BadAddress,
        UnixpipeTextError::BadFileMask(_) => DialRefused::BadValue,
    })?;
    if !read.metadata.is_empty() {
        metadata_part(read.metadata, MetadataReader::Link)?;
    }
    let path = UnixpipePath::new(read.path).ok_or(DialRefused::BadAddress)?;
    Ok(Locator::Unixpipe(UnixpipeLocator {
        path,
        file_mask: read.file_mask,
    }))
}

/// A `unixsock-stream/` endpoint's text read into its locator: the path taken verbatim, as
/// upstream's link takes the address
/// (`io/zenoh-links/zenoh-link-unixsock_stream/src/lib.rs` @
/// `pub fn get_unix_path_as_string(address: Address<'_>) -> String {`). An empty path, or one
/// longer than a row of the build names after the scheme ([`UnixsockPath`]), is
/// [`DialRefused::BadAddress`]. What follows the path is read as of every link no socket address
/// names ([`read_past_locator`]). A listener reads the same text: a path has no port for the stack
/// to choose.
#[cfg(feature = "unixsock-stream")]
fn unixsock_endpoint(view: &EndpointView<'_>) -> Result<Locator, DialRefused> {
    read_past_locator(view)?;
    let path = UnixsockPath::new(view.address).ok_or(DialRefused::BadAddress)?;
    Ok(Locator::UnixsockStream(UnixsockLocator { path }))
}

/// A `vsock/` endpoint's text read into its locator: `<cid>:<port>`, cut at its one `:`, each a
/// number or one of the kernel's names for one, the names in any case and `-1` the same as the
/// wildcard, as upstream's link reads the address
/// (`io/zenoh-links/zenoh-link-vsock/src/unicast.rs` @
/// `pub fn get_vsock_addr(address: Address<'_>) -> ZResult<VsockAddr> {`). An address of any
/// other shape is [`DialRefused::BadAddress`]; what follows the address is read as of every link no
/// socket address names ([`read_past_locator`]). A listener reads the same text: a port of
/// `VMADDR_PORT_ANY` is the kernel's to choose.
#[cfg(feature = "vsock")]
fn vsock_endpoint(view: &EndpointView<'_>) -> Result<Locator, DialRefused> {
    use wz_session_core::locator::{
        VMADDR_CID_ANY, VMADDR_CID_HOST, VMADDR_CID_HYPERVISOR, VMADDR_CID_LOCAL, VMADDR_PORT_ANY,
    };
    read_past_locator(view)?;
    let (cid, port) = view
        .address
        .split_once(':')
        .ok_or(DialRefused::BadAddress)?;
    let number = |text: &str, names: &[(&str, u32)]| {
        names
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(text))
            .map(|(_, value)| *value)
            .or_else(|| wz_session_core::integer_text::read_u32(text))
    };
    let cid = number(
        cid,
        &[
            ("VMADDR_CID_HYPERVISOR", VMADDR_CID_HYPERVISOR),
            ("VMADDR_CID_HOST", VMADDR_CID_HOST),
            ("VMADDR_CID_LOCAL", VMADDR_CID_LOCAL),
            ("VMADDR_CID_ANY", VMADDR_CID_ANY),
            ("-1", VMADDR_CID_ANY),
        ],
    )
    .ok_or(DialRefused::BadAddress)?;
    let port = number(
        port,
        &[
            ("VMADDR_PORT_ANY", VMADDR_PORT_ANY),
            ("-1", VMADDR_PORT_ANY),
        ],
    )
    .ok_or(DialRefused::BadAddress)?;
    Ok(Locator::Vsock(VsockLocator { cid, port }))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    /// What the build's rule answers `text`, `read` being what it reads to for the parts its link
    /// reads: a key the link does not read is passed over, and refused on a sealed link; zenoh's
    /// rule refuses an empty part, and a metadata span in a build that honours none.
    fn answered<T>(text: &str, read: T) -> Result<T, DialRefused> {
        let view = read_endpoint(text);
        let empty = view.tail && view.config.is_empty() && view.metadata.is_empty();
        let unhonoured = !cfg!(feature = "endpoint-metadata") && !view.metadata.is_empty();
        let refused = !PairRule::OF_THE_BUILD.is_pico() && (empty || unhonoured);
        if refused || (view.scheme.is_sealed() && !view.config.is_empty()) {
            Err(DialRefused::Unsupported)
        } else {
            Ok(read)
        }
    }

    /// A word with no `=` is a malformed config under zenoh-pico's rule, before or after a pair, and
    /// a key of an empty value under zenoh's, which a link timeout takes and a number refuses. Turned
    /// red by a word passed over by pico's rule, or joined to the pair after it.
    #[test]
    fn a_word_with_no_value_is_malformed_by_picos_rule_alone() {
        let pico = PairRule::OF_THE_BUILD.is_pico();
        let at = Locator::tcp(SocketAddr::from(([127, 0, 0, 1], 7447)));
        for text in [
            "tcp/127.0.0.1:7447#tout",
            "tcp/127.0.0.1:7447#word",
            "tcp/127.0.0.1:7447#word;tout=5",
            "tcp/127.0.0.1:7447#tout=5;word",
        ] {
            let read = if pico {
                Err(DialRefused::BadAddress)
            } else {
                Ok(at)
            };
            std::assert_eq!(parse_locator(text), read, "{text}");
            std::assert_eq!(read_dial_host(text).map(|_| ()), read.map(|_| ()), "{text}");
        }
    }

    /// A key the link does not read refuses a sealed link's text wherever the key stands, and no
    /// other's; the open's judgement of the same text says the same, and takes the keys of the
    /// link's material, which no engine reads. Turned red by a reading that ends at such a key, or
    /// a scheme of a sealed link left out.
    #[test]
    fn a_key_no_link_reads_refuses_a_sealed_links_text_alone() {
        for (text, admitted) in [
            ("tcp/127.0.0.1:7447#tout=5", true),
            ("tcp/127.0.0.1:7447#other=1;tout=5", true),
            ("udp/127.0.0.1:7447#other=1", true),
            ("tls/127.0.0.1:7447", true),
            ("tls/127.0.0.1:7447#other=1", false),
            ("tls/127.0.0.1:7447#tout=5", false),
            ("tls/127.0.0.1:7447#verify_names_on_connect=true", false),
            #[cfg(feature = "quic")]
            ("quic/127.0.0.1:7447#other=1", false),
            #[cfg(feature = "dtls")]
            ("dtls/127.0.0.1:7447#other=1", false),
        ] {
            std::assert_eq!(admits_keys(text), admitted, "{text}");
            std::assert_eq!(read_dial_host(text).is_ok(), admitted, "{text}");
            std::assert_eq!(parse_listen_locator(text).is_ok(), admitted, "{text}");
        }
        #[cfg(feature = "dtls")]
        for (config, known) in [("enable_mtls=1", true), ("other=1", false)] {
            let text = std::format!("dtls/127.0.0.1:7447#{config}");
            std::assert!(!admits_keys(&text), "{text}");
            let known = known && LinkKey::EnableMtls.read_by_the_build();
            std::assert_eq!(
                has_sealed_keys_alone(&read_endpoint(&text)),
                known,
                "{text}"
            );
        }
        let checked = "tls/127.0.0.1:7447#root_ca_certificate=/ca.pem;verify_name_on_connect=true";
        let built = LinkKey::VerifyNameOnConnect.read_by_the_build();
        std::assert_eq!(admits_keys(checked), built);
        let late = "tls/127.0.0.1:7447#verify_name_on_connect=true;other=1";
        std::assert!(!admits_keys(late));
    }

    /// The waits between the tries of an endpoint are taken off the text of every link of the build,
    /// each reading to the link its bare text names, where the build states the times of a link:
    /// zenoh reads them off every endpoint
    /// (`commons/zenoh-config/src/connection_retry.rs` @ `if let Some(endpoint) = endpoint {`).
    /// Turned red by a link whose text refuses them.
    #[cfg(feature = "link-times")]
    #[test]
    fn the_waits_of_an_endpoint_are_taken_on_every_link() {
        for bare in [
            "udp/127.0.0.1:7447",
            "tcp/127.0.0.1:7447",
            "tls/127.0.0.1:7447",
            #[cfg(feature = "ws")]
            "ws/127.0.0.1:7447",
            #[cfg(feature = "dtls")]
            "dtls/127.0.0.1:7447",
            #[cfg(feature = "quic")]
            "quic/127.0.0.1:7447",
            #[cfg(feature = "serial")]
            "serial//dev/ttyS0",
            #[cfg(feature = "unixpipe")]
            "unixpipe//tmp/wz",
            #[cfg(feature = "unixsock-stream")]
            "unixsock-stream//tmp/wz.sock",
            #[cfg(feature = "vsock")]
            "vsock/3:7447",
        ] {
            let stated = std::format!("{bare}#retry_period_init_ms=250;retry_period_max_ms=4000");
            let read = parse_locator(bare);
            std::assert!(read.is_ok(), "CONTROL: {bare}");
            std::assert_eq!(parse_locator(&stated), read, "{stated}");
            std::assert_eq!(parse_listen_locator(&stated), read, "{stated}");
            std::assert!(admits_keys(&stated), "{stated}");
        }
    }

    /// A `tls/` endpoint whose transport is `dtls` names the `dtls/` link of its address, whatever
    /// key of its material or its pre-shared key stands before the transport; one whose transport
    /// is `tls` or none, and an endpoint of another scheme, name none. Turned red by a transport
    /// read off another scheme, or a reading that stops before the transport at a key of the
    /// link's material.
    #[cfg(feature = "dtls")]
    #[test]
    fn a_tls_endpoint_of_the_dtls_transport_names_the_dtls_link_of_its_address() {
        for (endpoint, named) in [
            (
                "tls/127.0.0.1:7448#psk=000102030405060708090a0b0c0d0e0f;psk_identity=n;transport=dtls",
                true,
            ),
            ("tls/[::1]:9000?rel=0#transport=dtls", true),
            ("tls/127.0.0.1:7448#transport=tls;psk_identity=n", false),
            ("tls/127.0.0.1:7448#psk_identity=n", false),
            ("dtls/127.0.0.1:7448#transport=dtls", false),
            ("udp/127.0.0.1:7448#transport=dtls", false),
        ] {
            std::assert_eq!(tls_names_dtls(&read_endpoint(endpoint)), named, "{endpoint}");
        }
    }

    /// A `tls/` endpoint of the `dtls` transport is told of each key it states of its socket that its
    /// link reads none of, and is taken all the same; the keys its link reads, one of the `tls`
    /// transport, whose stream reads them, one that states none and one of a `udp/` link are not
    /// told of. Turned red by a key of the socket left unsaid, or a wait told as one.
    #[cfg(feature = "dtls")]
    #[test]
    fn a_tls_endpoint_of_the_dtls_transport_is_told_of_the_keys_it_leaves() {
        const NONE: &[LinkKey] = &[];
        for (endpoint, left) in [
            #[cfg(feature = "stream-socket-buffers")]
            (
                "tls/127.0.0.1:7448#so_sndbuf=1;transport=dtls;so_rcvbuf=65536",
                &[LinkKey::SoSndbuf, LinkKey::SoRcvbuf][..],
            ),
            #[cfg(feature = "link-socket-place")]
            (
                "tls/127.0.0.1:7448#transport=dtls;iface=lo",
                &[LinkKey::Iface][..],
            ),
            #[cfg(feature = "link-times")]
            (
                "tls/127.0.0.1:7448#transport=dtls;retry_period_init_ms=250",
                NONE,
            ),
            ("tls/127.0.0.1:7448#transport=dtls", NONE),
            ("udp/127.0.0.1:7448", NONE),
            #[cfg(feature = "stream-socket-buffers")]
            ("tls/127.0.0.1:7448#transport=tls;so_rcvbuf=65536", NONE),
            #[cfg(feature = "stream-socket-buffers")]
            ("udp/127.0.0.1:7448#so_rcvbuf=65536", NONE),
        ] {
            let leaves = dtls_leaves(&read_endpoint(endpoint));
            std::assert!(leaves.iter().flatten().eq(left), "{endpoint}: {leaves:?}");
            std::assert!(admits_keys(endpoint), "{endpoint}");
        }
    }

    /// What a build without the QoS metadata of a link answers a text that states a band, `read`
    /// being what it reads to without the band: one that honours the span's keys refuses a band it
    /// cannot offer, and one that honours none reads the span as the build's rule does.
    #[cfg(not(feature = "session-extqos"))]
    fn band_stated<T>(text: &str, read: T) -> Result<T, DialRefused> {
        if cfg!(feature = "endpoint-metadata") {
            Err(DialRefused::Unsupported)
        } else {
            answered(text, read)
        }
    }

    /// A `?metadata` span is read as upstream's `is_well_formed` reads it, cut at each `;` as the
    /// character cut does: some pair that is not empty, and none whose key is empty, a span read
    /// otherwise naming no address. Each span below answers as the character cut answers it: the
    /// empty span, separators alone, an empty pair at either end and between two, a pair with no
    /// key, characters of several bytes, and a band stated before a pair with no key. Turned red by
    /// a cut that drops a piece or makes one up, or a walk that refuses the band before it judged
    /// the form of every pair.
    #[cfg(feature = "endpoint-metadata")]
    #[test]
    fn a_metadata_span_is_well_formed_by_its_pairs_cut_at_each_separator() {
        let by_char = |span: &str| {
            let mut pairs = span.split(';').filter(|pair| !pair.is_empty()).peekable();
            pairs.peek().is_some() && pairs.all(|pair| !pair.starts_with('='))
        };
        for (span, formed) in [
            ("", false),
            (";", false),
            (";;", false),
            ("=", false),
            ("=1", false),
            ("a", true),
            ("a=1", true),
            ("a=1;", true),
            (";a=1", true),
            ("a=1;;b=2", true),
            ("a=1;=2", false),
            ("=2;a=1", false),
            ("\u{e9}=\u{fc};\u{df}", true),
            ("\u{e9};=\u{fc}", false),
            ("prio=1;=2", false),
        ] {
            assert_eq!(
                by_char(span),
                formed,
                "CONTROL: the character cut, {span:?}"
            );
            assert_eq!(
                metadata_part(span, MetadataReader::Link) != Err(DialRefused::BadAddress),
                formed,
                "{span:?}"
            );
        }
    }

    /// A text to listen on hands the resolver the host it writes, an address as well as a name, at
    /// the port it states or at 0 for one the stack chooses; no port, no host, a host the resolver's
    /// buffer does not hold and a part no listener honours hand it nothing. Turned red by a reader
    /// that refuses port 0, as a dial's does, or by one that keeps `127.1` from the resolver.
    #[cfg(feature = "listen-host-names")]
    #[test]
    fn a_text_to_listen_on_names_its_host_at_any_port() {
        let named = |text| match read_listen_target(text, true) {
            Ok(DialTarget::Named(name)) => Some((name.host(), name.port())),
            _ => None,
        };
        assert_eq!(named("tcp/localhost:0"), Some(("localhost", 0)));
        assert_eq!(named("tls/node.lab:7447"), Some(("node.lab", 7447)));
        assert_eq!(named("tcp/127.1:0"), Some(("127.1", 0)));
        assert_eq!(named("tcp/127.0.0.1:0"), Some(("127.0.0.1", 0)));
        assert_eq!(named("tcp/[::1]:0"), Some(("::1", 0)));
        #[cfg(feature = "ws")]
        assert_eq!(named("ws/localhost:0"), Some(("localhost", 0)));
        // An empty part is one zenoh-pico's rule reads nothing of and zenoh's honours none of.
        let pico = PairRule::OF_THE_BUILD.is_pico();
        assert_eq!(named("tcp/localhost:0#"), pico.then_some(("localhost", 0)));
        let long = std::format!("tcp/{}:0", "h".repeat(HOST_NAME_MAX + 1));
        for none in [
            "tcp/localhost",
            "tcp/:0",
            "tcp/local\0host:0",
            "nolink/localhost:0",
            &long,
        ] {
            assert_eq!(named(none), None, "{none:?}");
        }
    }

    /// A listener's text over a network without a resolver, and in a build that listens on
    /// addresses alone, is read by the reader of addresses. Turned red by a name handed on where
    /// nothing answers one.
    #[test]
    fn a_host_to_listen_on_is_read_only_where_a_resolver_answers_it() {
        for name in ["tcp/localhost:7447", "udp/localhost:7447"] {
            std::assert_eq!(
                read_listen_target(name, false),
                Err(DialRefused::BadAddress),
                "{name}"
            );
            std::assert_eq!(
                read_listen_target(name, true).is_ok(),
                cfg!(feature = "listen-host-names"),
                "{name}"
            );
        }
        std::assert_eq!(
            read_listen_target("tcp/127.0.0.1:0", false),
            parse_listen_locator("tcp/127.0.0.1:0").map(DialTarget::At)
        );
        for resolves in [false, true] {
            std::assert_eq!(
                read_listen_target("nolink/localhost:0", resolves),
                Err(DialRefused::Unsupported)
            );
        }
    }

    /// Every reader of an IP scheme's text reads it through the grammar's one reader of an
    /// endpoint and answers as it did: a `?` or `#` part, empty or not, refused as one no link
    /// honours; a scheme that only opens with a link's name, or a text whose locator names none,
    /// refused as no link here; a missing port refused as no address; an address and a host name
    /// each read as before, the dial's reading of a name the same with and without the reader of
    /// addresses, and with zenoh-pico's link timeout taken off as without it. Turned red by a reader
    /// that keeps a tail in the address, takes an empty tail, or reads a scheme past the locator.
    #[test]
    fn the_readers_of_an_ip_text_answer_through_the_one_grammar() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        // An empty part, or a key pico's `udp/` link reads and this engine does not, ends
        // zenoh-pico's reading and is refused by zenoh's as one no link here honours.
        for (text, locator) in [
            ("tcp/127.0.0.1:7447#", Locator::tcp(at)),
            ("tcp/127.0.0.1:7447?", Locator::tcp(at)),
            ("udp/127.0.0.1:7447#join=1;tout=", Locator::udp(at)),
        ] {
            let read = answered(text, locator);
            std::assert_eq!(parse_locator(text), read, "{text}");
            std::assert_eq!(parse_listen_locator(text), read, "{text}");
            std::assert_eq!(
                read_dial_target(text, false),
                read.map(DialTarget::At),
                "{text}"
            );
            std::assert_eq!(
                read_dial_target(text, true).map(|_| ()),
                read.map(|_| ()),
                "{text}"
            );
        }
        for (text, why) in [
            ("tcpx/127.0.0.1:7447", DialRefused::Unsupported),
            ("tcp127.0.0.1:7447", DialRefused::Unsupported),
            ("tcp?/127.0.0.1:7447", DialRefused::Unsupported),
            ("udp/127.0.0.1", DialRefused::BadAddress),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
            std::assert_eq!(parse_listen_locator(text), Err(why), "{text}");
            std::assert_eq!(read_dial_target(text, true), Err(why), "{text}");
            std::assert_eq!(read_dial_target(text, false), Err(why), "{text}");
        }
        std::assert_eq!(parse_locator("tcp/127.0.0.1:7447"), Ok(Locator::tcp(at)));
        std::assert_eq!(
            read_dial_target("udp/127.0.0.1:7447", false),
            Ok(DialTarget::At(Locator::udp(at)))
        );
        let loopback = SocketAddr::from((core::net::Ipv6Addr::LOCALHOST, 7447));
        std::assert_eq!(parse_locator("tls/[::1]:7447"), Ok(Locator::tls(loopback)));
        // A host name with zenoh-pico's link timeout taken off reads as the text without it.
        for text in ["tcp/host.example:7447", "tcp/host.example:7447#tout=5"] {
            std::assert_eq!(parse_locator(text), Err(DialRefused::BadAddress), "{text}");
            std::assert_eq!(
                parse_listen_locator(text),
                Err(DialRefused::BadAddress),
                "{text}"
            );
            let Ok(DialTarget::Named(name)) = read_dial_target(text, true) else {
                panic!("a dial reads a host name: {text}");
            };
            std::assert_eq!((name.host(), name.port()), ("host.example", 7447), "{text}");
            std::assert_eq!(
                read_dial_target(text, false),
                Err(DialRefused::NoResolver),
                "{text}"
            );
        }
    }

    /// A dial's text is an address where the address reader reads one, and a host name and port
    /// where it reads none and the text is a name; the link and the port carry to every address the
    /// host resolves to, and a name the resolver judges (a label's bytes, its length, a final dot)
    /// is handed to it as written. Turned red by a name read as an address or refused here, by a
    /// numeric text a C resolver would read handed to it as a name, or by a name with a 0 byte or
    /// past the resolver's buffer handed on.
    #[cfg(feature = "dial-address-reader")]
    #[test]
    fn a_dial_reads_a_host_name_where_no_address_is_written() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        std::assert_eq!(
            read_dial_target("tcp/127.0.0.1:7447", true),
            Ok(DialTarget::At(Locator::tcp(at)))
        );
        for (text, host, port) in [
            ("tcp/localhost:7447", "localhost", 7447),
            ("udp/router.example:7447", "router.example", 7447),
            ("udp/a-1.b2.example:1", "a-1.b2.example", 1),
            ("tcp/ap-demo:00080", "ap-demo", 80),
            ("tcp/router_1:7447", "router_1", 7447),
            ("tcp/router-:7447", "router-", 7447),
            ("tcp/router..example:7447", "router..example", 7447),
            ("tcp/router.example.:7447", "router.example.", 7447),
        ] {
            let Ok(DialTarget::Named(name)) = read_dial_target(text, true) else {
                panic!("{text} names a host");
            };
            std::assert_eq!((name.host(), name.port()), (host, port), "{text}");
            let proto = if text.starts_with("udp/") {
                LinkProto::Udp
            } else {
                LinkProto::Tcp
            };
            std::assert_eq!(name.locator(at), Locator::ip(proto, at), "{text}");
        }
        for (text, why) in [
            ("tcp/localhost:0", DialRefused::BadAddress),
            ("tcp/localhost", DialRefused::BadAddress),
            ("tcp/localhost:-80", DialRefused::BadAddress),
            ("tcp/localhost:65536", DialRefused::BadAddress),
            ("tcp/:7447", DialRefused::BadAddress),
            ("tcp/.:7447", NO_HOST),
            ("tcp/router\u{0}.example:7447", NO_HOST),
            ("tcp/127.0.0.1.:7447", NO_HOST),
            ("tcp/127.1:7447", NO_HOST),
            ("tcp/0x7f.1:7447", NO_HOST),
            ("tcp/0x7f000001:7447", NO_HOST),
            ("tcp/127.0.0.256:7447", NO_HOST),
            ("tcp/localhost:7447?;", MALFORMED_METADATA),
            ("quicx/localhost:7447", DialRefused::Unsupported),
        ] {
            std::assert_eq!(read_dial_target(text, true), Err(why), "{text}");
        }
        let labels = std::vec!["a".repeat(63); 5].join(".");
        let longest = std::format!("tcp/{}:7447", &labels[..HOST_NAME_MAX]);
        std::assert!(read_dial_target(&longest, true).is_ok(), "{longest}");
        let past = std::format!("tcp/{labels}:7447");
        std::assert_eq!(read_dial_target(&past, true), Err(NO_HOST));
        let wide_label = std::format!("tcp/{}.example:7447", "a".repeat(64));
        std::assert!(read_dial_target(&wide_label, true).is_ok(), "{wide_label}");
    }

    /// A host name is refused before the resolver only where no dial of it reaches the host
    /// written, a host over a platform with no resolver; over one with a resolver it is read, a
    /// `tls/` host as a `udp/` or `tcp/` one, since its channel is handed the name. A text no
    /// name is read in is the address reader's refusal first, on every link. Turned red by a
    /// `tls/` host refused over a platform that resolves, by a name refused over a network that
    /// resolves or read over one that does not, or by a numeric text refused by its link's reason.
    #[cfg(feature = "dial-address-reader")]
    #[test]
    fn a_host_name_is_refused_where_no_dial_of_it_reaches_the_host() {
        for (resolves, why) in [
            (true, DialRefused::NoHost { as_it_opens: true }),
            (false, DialRefused::BadAddress),
        ] {
            std::assert_eq!(
                read_dial_target("tls/127.1:7447", resolves),
                Err(why),
                "resolves: {resolves}"
            );
            let at = SocketAddr::from(([127, 0, 0, 1], 7447));
            std::assert_eq!(
                read_dial_target("tls/127.0.0.1:7447", resolves),
                Ok(DialTarget::At(Locator::ip(LinkProto::Tls, at))),
                "an address is dialled over any network"
            );
        }
        for text in [
            "udp/router.example:7447",
            "tcp/router.example:7447",
            "tls/router.example:7447",
        ] {
            std::assert!(
                matches!(read_dial_target(text, true), Ok(DialTarget::Named(_))),
                "{text}"
            );
            std::assert_eq!(
                read_dial_target(text, false),
                Err(DialRefused::NoResolver),
                "{text}"
            );
        }
    }

    /// A WebSocket dial reads an address as the IP schemes do, and a host name as they do too, a
    /// `ws/` link opened at each address the resolver answers, as upstream's link takes a name
    /// (`io/zenoh-links/zenoh-link-ws/src/lib.rs` @ `match tokio::net::lookup_host(`). Turned red
    /// by a `ws/` name refused over a network that resolves, or a `ws/` end opened as another link.
    #[cfg(feature = "ws")]
    #[test]
    fn a_ws_dial_reads_an_address_and_a_host_name() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        std::assert_eq!(
            read_dial_address("ws/127.0.0.1:7447"),
            Ok(DialTarget::At(Locator::ws(at)))
        );
        std::assert_eq!(
            read_dial_address("ws/localhost:7447"),
            Err(DialRefused::NoResolver)
        );
        for reads_addresses in [true, false] {
            let read = dial_reader(true, reads_addresses);
            let Ok(DialTarget::Named(name)) = read("ws/localhost:7447") else {
                panic!("reads addresses {reads_addresses}: a ws host name is the resolver's");
            };
            std::assert_eq!((name.host(), name.port()), ("localhost", 7447));
            std::assert_eq!(name.locator(at), Locator::ws(at));
        }
        std::assert_eq!(dial_host_name("ws/localhost:7447"), Some("localhost"));
    }

    /// Why a `?metadata` span with no pair is refused: its form, in a build that reads one or reads
    /// by zenoh-pico's rule, which reads the span of every endpoint, and the span itself in one of
    /// zenoh's rule that reads none.
    const MALFORMED_METADATA: DialRefused =
        if cfg!(feature = "endpoint-metadata") || PairRule::OF_THE_BUILD.is_pico() {
            DialRefused::BadAddress
        } else {
            DialRefused::Unsupported
        };

    /// The refusal of a host stated with its port that no resolver is handed, on a link made over
    /// its address.
    const NO_HOST: DialRefused = DialRefused::NoHost { as_it_opens: false };

    /// Under the `dial-address-reader` policy off, as in a build without it, a dial over a network
    /// that resolves hands every host its text names to the resolver as written, an address as a
    /// name is, out of the brackets an IPv6 address is written in, with its port read as every
    /// reader here reads one; a text that names no host or port, or one the resolver's buffer
    /// cannot be handed, is refused before it; a `tls/` name is handed on as any other. Over a
    /// network without a resolver the reader of addresses reads as with it.
    /// Turned red by an address read here over a network that resolves (`DialTarget::At`), by
    /// brackets handed to the resolver, or by a refused text handed on.
    #[test]
    fn a_dial_without_its_address_reader_hands_every_host_to_the_resolver() {
        let hands_on = dial_reader(true, false);
        for (text, host, port) in [
            ("tcp/127.0.0.1:7447", "127.0.0.1", 7447),
            ("udp/127.1:7447", "127.1", 7447),
            ("tcp/[::1]:7447", "::1", 7447),
            ("tcp/[fe80::1%eth0]:7447", "fe80::1%eth0", 7447),
            ("tcp/localhost:00080", "localhost", 80),
            ("tcp/[localhost]:7447", "localhost", 7447),
            ("tcp/[127.0.0.1]:7447", "127.0.0.1", 7447),
            ("tls/127.0.0.1:7447", "127.0.0.1", 7447),
            ("tls/router.example:7447", "router.example", 7447),
        ] {
            let Ok(DialTarget::Named(name)) = hands_on(text) else {
                panic!("{text} is handed to the resolver");
            };
            std::assert_eq!((name.host(), name.port()), (host, port), "{text}");
        }
        for (text, why) in [
            ("tcp/localhost:0", DialRefused::BadAddress),
            ("tcp/localhost", DialRefused::BadAddress),
            ("tcp/localhost:65536", DialRefused::BadAddress),
            ("tcp/:7447", DialRefused::BadAddress),
            ("tcp/[]:7447", DialRefused::BadAddress),
            ("tcp/[::zz]:7447", NO_HOST),
            ("udp/[::zz]:7447", NO_HOST),
            ("tls/[::zz]:7447", DialRefused::NoHost { as_it_opens: true }),
            ("tcp/[::zz]:0", DialRefused::BadAddress),
            ("tcp/[::1:7447", NO_HOST),
            ("udp/127.0.0.256:7447", NO_HOST),
            ("tcp/router\u{0}.example:7447", NO_HOST),
            ("tcp/127.0.0.1:7447?;", MALFORMED_METADATA),
            ("quicx/127.0.0.1:7447", DialRefused::Unsupported),
        ] {
            std::assert_eq!(hands_on(text), Err(why), "{text}");
        }
        let past = std::format!("tcp/{}:7447", "a".repeat(HOST_NAME_MAX + 1));
        std::assert_eq!(hands_on(&past), Err(NO_HOST));
        for (resolves, why) in [(true, NO_HOST), (false, DialRefused::BadAddress)] {
            let listens = if cfg!(feature = "listen-host-names") {
                why
            } else {
                DialRefused::BadAddress
            };
            std::assert_eq!(
                read_listen_target("tcp/[::zz]:7447", resolves),
                Err(listens),
                "a port to listen on, {resolves}"
            );
            std::assert_eq!(
                read_dial_target("tcp/[::zz]:7447", resolves),
                Err(why),
                "a dial's text, {resolves}"
            );
        }
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        std::assert_eq!(
            dial_reader(false, false)("tcp/127.0.0.1:7447"),
            Ok(DialTarget::At(Locator::tcp(at))),
            "CONTROL: a network without a resolver reads the address"
        );
        std::assert_eq!(
            read_dial_address("tcp/router.example:7447"),
            Err(DialRefused::NoResolver)
        );
    }

    /// A port is read as the build's rule reads it: zenoh-pico's link hands its port to `strtoul`,
    /// which reads past white space and a `+` before the digits
    /// (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `unsigned long port_val = strtoul(port, &endptr, 10);`), so under its rule the dial the pico
    /// ABI's door takes is the dial the engine makes; under zenoh's a port is digits alone. Turned
    /// red by a dial that refuses a port its rule reads, or takes one it does not.
    #[test]
    fn a_dial_reads_its_port_as_the_builds_rule_reads_it() {
        let pico = PairRule::OF_THE_BUILD.is_pico();
        for text in [
            "tcp/localhost: 7447",
            "tcp/localhost:+7447",
            "udp/localhost:\t\x0b+7447",
        ] {
            let read = read_dial_host(text).map(|target| match target {
                DialTarget::Named(name) => (name.host(), name.port()),
                DialTarget::At(_) => panic!("{text} is handed to the resolver"),
            });
            let expected = if pico {
                Ok(("localhost", 7447))
            } else {
                Err(DialRefused::BadAddress)
            };
            std::assert_eq!(read, expected, "{text}");
        }
        for refused in [
            "tcp/localhost: 0",
            "tcp/localhost:+0",
            "tcp/localhost:-7447",
            "tcp/localhost:+ 7447",
            "tcp/localhost:7447 ",
            "tcp/localhost: ",
        ] {
            std::assert_eq!(
                read_dial_host(refused),
                Err(DialRefused::BadAddress),
                "{refused}"
            );
        }
    }

    /// The host name a dial's text names is the host the resolver is handed when it is a name, and
    /// none for an address, whether or not the reader of addresses reads it first, nor for a text
    /// no dial reads (a `quic/` one in a build without QUIC links). Turned red by an address taken
    /// for a name (a channel would check the certificate against the address's text as a name), by
    /// a name kept with its port, or by a QUIC dial whose handshake is handed no name.
    #[test]
    fn the_host_name_of_a_dial_is_the_name_its_text_writes() {
        for (text, name) in [
            ("tls/localhost:7447", Some("localhost")),
            ("tls/router.example.:7447", Some("router.example.")),
            ("tcp/router.example:7447", Some("router.example")),
            ("tls/127.0.0.1:7447", None),
            ("tls/[::1]:7447", None),
            ("tls/127.1:7447", None),
            ("tls/localhost", None),
            ("tls/localhost:7447?;", None),
            // A key with no value under zenoh's rule, which names the host where the link reads it.
            (
                "tls/localhost:7447#iface",
                (cfg!(feature = "link-socket-place") && !PairRule::OF_THE_BUILD.is_pico())
                    .then_some("localhost"),
            ),
            (
                "quic/localhost:7447",
                cfg!(feature = "quic").then_some("localhost"),
            ),
            ("", None),
        ] {
            std::assert_eq!(dial_host_name(text), name, "{text}");
        }
    }

    /// A host is a name the resolver looks up only by its text, whether or not the reader of
    /// addresses read it first: an address the C library's grammar reads (`192.0.2.1`, `127.1`, an
    /// IPv6 address whose first digit is a letter) is handed to the resolver as no name where every
    /// host is handed to it, and is read as an address or refused, never handed on, where the
    /// reader of addresses reads first. Turned red by a name told by the reading that handed the
    /// host on rather than by its text.
    #[test]
    fn a_host_is_a_name_by_its_text_whichever_reading_hands_it_on() {
        let named = |text: &str| match read_dial_target(text, true) {
            Ok(DialTarget::Named(name)) => Some(name.is_name()),
            _ => None,
        };
        std::assert_eq!(named("tcp/router.example:7447"), Some(true));
        let address = if cfg!(feature = "dial-address-reader") {
            None
        } else {
            Some(false)
        };
        for text in [
            "tcp/192.0.2.1:7447",
            "tcp/127.1:7447",
            "tcp/[fe80::1%eth0]:7447",
        ] {
            std::assert_eq!(named(text), address, "{text}");
        }
    }

    /// An IPv6 address is read in the brackets zenoh writes it in, with a numeric scope inside
    /// them, on every scheme; the same address without brackets, an empty pair, and a scope that
    /// names no interface of the host are not a socket address's text and are refused. An IPv4
    /// address in brackets is read as without them.
    #[test]
    fn udp_tcp_or_tls_to_a_bracketed_ipv6_address_is_dialable() {
        use core::net::{Ipv6Addr, SocketAddrV6};
        let loopback = SocketAddr::from((Ipv6Addr::LOCALHOST, 7447));
        std::assert_eq!(parse_locator("tcp/[::1]:7447"), Ok(Locator::tcp(loopback)));
        std::assert_eq!(parse_locator("tls/[::1]:7447"), Ok(Locator::tls(loopback)));
        std::assert_eq!(
            parse_locator("udp/[ff02::1]:7446"),
            Ok(Locator::udp(SocketAddr::from((
                Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1),
                7446
            ))))
        );
        std::assert_eq!(
            parse_locator("udp/[fe80::1%3]:7447"),
            Ok(Locator::udp(SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
                7447,
                0,
                3
            ))))
        );
        std::assert_eq!(
            parse_listen_locator("tcp/[::]:0"),
            Ok(Locator::tcp(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))))
        );
        std::assert_eq!(
            parse_locator("tcp/[127.0.0.1]:7447"),
            parse_locator("tcp/127.0.0.1:7447")
        );
        std::assert!(parse_locator("tcp/[127.0.0.1]:7447").is_ok());
        for (text, why) in [
            ("tcp/::1:7447", DialRefused::BadAddress),
            ("tcp/[]:7447", DialRefused::BadAddress),
            ("tcp/[::1]", DialRefused::BadAddress),
            ("tcp/[::1]:0", DialRefused::BadAddress),
            ("tcp/[fe80::1%wz-no-such-if0]:7447", DialRefused::BadAddress),
            ("tcp/[::1]:7447?;", MALFORMED_METADATA),
            ("udp/[::1]:7447#iface=eth0", DialRefused::Unsupported),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
        }
    }

    #[test]
    fn udp_tcp_or_tls_to_an_ipv4_address_is_dialable() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        std::assert_eq!(parse_locator("udp/127.0.0.1:7447"), Ok(Locator::udp(at)));
        std::assert_eq!(parse_locator("tcp/127.0.0.1:7447"), Ok(Locator::tcp(at)));
        // Whether a stack carries the secure channel is the stack's to say, not the parser's.
        std::assert_eq!(parse_locator("tls/127.0.0.1:7447"), Ok(Locator::tls(at)));
        for (text, why) in [
            ("quicx/127.0.0.1:7447", DialRefused::Unsupported),
            ("tlsx/127.0.0.1:7447", DialRefused::Unsupported),
            ("tls/127.0.0.1:7447?;", MALFORMED_METADATA),
            ("tcp/router.local:7447", DialRefused::BadAddress),
            ("udp/127.0.0.1:7447#iface=eth0", DialRefused::Unsupported),
            ("udp/127.0.0.1:7447?;", MALFORMED_METADATA),
            ("udp/router.local:7447", DialRefused::BadAddress),
            ("udp/127.0.0.1", DialRefused::BadAddress),
            ("udp/127.0.0.1:0", DialRefused::BadAddress),
            ("udp/127.0.0.256:7447", DialRefused::BadAddress),
            ("udp/127.0.0.1.5:7447", DialRefused::BadAddress),
            ("udp/127.0.0:7447", DialRefused::BadAddress),
            ("udp/127.0.0.:7447", DialRefused::BadAddress),
            ("udp/.127.0.0.1:7447", DialRefused::BadAddress),
            ("udp/127..0.1:7447", DialRefused::BadAddress),
            ("udp/127.0.0.1:", DialRefused::BadAddress),
            ("udp/:7447", DialRefused::BadAddress),
            ("udp/127.0.0.1:65536", DialRefused::BadAddress),
            (
                "udp/127.0.0.1:99999999999999999999",
                DialRefused::BadAddress,
            ),
            ("udp/127.0.0.1:-1", DialRefused::BadAddress),
            ("udp/+1.0.0.1:7447", DialRefused::BadAddress),
            ("udp/1.0.0.9999999999:7447", DialRefused::BadAddress),
            ("udp//127.0.0.1:7447", DialRefused::BadAddress),
            ("udp", DialRefused::Unsupported),
            ("", DialRefused::Unsupported),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
        }
    }

    /// The numbers the reader takes: the widest of each, and leading zeros in the port but not in
    /// an octet, as a socket address's text is read (and as the host's parser reads a locator,
    /// `wz_session_core::locator::parse_locator`): `010` is octal to C's `inet_aton`, so an
    /// octet written that way is one text two readers would take for different addresses.
    #[test]
    fn the_widest_numbers_and_a_ports_leading_zeros_are_read() {
        let at = |addr: [u8; 4], port| SocketAddr::from((addr, port));
        std::assert_eq!(
            parse_locator("udp/255.255.255.255:65535"),
            Ok(Locator::udp(at([255; 4], 65535)))
        );
        std::assert_eq!(
            parse_locator("udp/1.2.3.4:00080"),
            Ok(Locator::udp(at([1, 2, 3, 4], 80)))
        );
        std::assert_eq!(
            parse_locator("udp/001.002.003.004:80"),
            Err(DialRefused::BadAddress)
        );
        std::assert_eq!(
            parse_locator("tcp/0.0.0.0:1"),
            Ok(Locator::tcp(at([0; 4], 1)))
        );
        std::assert_eq!(
            parse_listen_locator("udp/10.0.0.1:0"),
            Ok(Locator::udp(at([10, 0, 0, 1], 0)))
        );
    }

    /// A port is read by the build's rule wherever an endpoint names a socket address, for a dial
    /// and a listener alike, as the door reads it (`EndpointView::host_port`): under zenoh-pico's
    /// rule white space and one `+` before the digits are read past, as its `strtoul` reads them,
    /// and a 0 so written is no port; under zenoh's the digits alone. Turned red by a socket
    /// address whose port is read apart from the door's reading (`socket_addr` without
    /// `EndpointView::address_parts`).
    #[test]
    fn a_port_is_read_by_the_builds_rule_for_a_dial_and_a_listener_alike() {
        let pico = PairRule::OF_THE_BUILD.is_pico();
        let by_rule = |at: SocketAddr| {
            if pico {
                Ok(Locator::tcp(at))
            } else {
                Err(DialRefused::BadAddress)
            }
        };
        let v4 = SocketAddr::from(([127, 0, 0, 1], 7447));
        for text in [
            "tcp/127.0.0.1: 7447",
            "tcp/127.0.0.1:+7447",
            "tcp/127.0.0.1:\t +7447",
        ] {
            std::assert_eq!(parse_locator(text), by_rule(v4), "{text:?}");
            std::assert_eq!(parse_listen_locator(text), by_rule(v4), "{text:?}");
            std::assert_eq!(read_endpoint(text).host_port().is_some(), pico, "{text:?}");
        }
        let v6 = SocketAddr::from(([0u16, 0, 0, 0, 0, 0, 0, 1], 7447));
        std::assert_eq!(parse_locator("tcp/[::1]:+7447"), by_rule(v6));
        for refused in [
            "tcp/127.0.0.1: 0",
            "tcp/127.0.0.1:+0",
            "tcp/127.0.0.1:++7447",
            "tcp/127.0.0.1:7447 ",
            "tcp/127.0.0.1:",
        ] {
            std::assert_eq!(
                parse_listen_locator(refused),
                Err(DialRefused::BadAddress),
                "{refused:?}"
            );
        }
        std::assert_eq!(
            parse_listen_locator("tcp/127.0.0.1:0"),
            Ok(Locator::tcp(SocketAddr::from(([127, 0, 0, 1], 0))))
        );
    }

    /// A stack without IPv6 reads an IPv4 endpoint as every stack does and refuses a bracketed
    /// address as one it never dials (`Unsupported`, the answer its socket gives the family),
    /// whether or not the text is a well-formed IPv6 address. A stack with IPv6 reads both as
    /// `parse_locator` reads them.
    #[test]
    fn a_stack_without_ipv6_refuses_a_bracketed_address_as_unsupported() {
        for text in [
            "udp/127.0.0.1:7447",
            "tcp/10.0.0.1:80",
            "tls/10.0.0.1:7447",
            "udp/127.0.0.1:0",
            "udp/router.local:7447",
            "udp/001.0.0.1:7447",
            "quic/1.2.3.4:5",
            "udp/1.2.3.4:5?prio=1",
            "tcp/[127.0.0.1]:7447",
            "tcp/[]:7447",
        ] {
            std::assert_eq!(
                parse_locator_for(text, false),
                parse_locator(text),
                "{text}"
            );
            std::assert_eq!(parse_locator_for(text, true), parse_locator(text), "{text}");
        }
        for text in [
            "tcp/[::1]:7447",
            "udp/[fe80::1%3]:7447",
            "tcp/[::zz]:7447",
            "tcp/[::1]:0",
        ] {
            std::assert_eq!(
                parse_locator_for(text, false),
                Err(DialRefused::Unsupported),
                "{text}"
            );
            std::assert_eq!(parse_locator_for(text, true), parse_locator(text), "{text}");
        }
        std::assert_eq!(
            parse_locator_for("tcp/[::1]:7447", true),
            Ok(Locator::tcp(SocketAddr::from((
                core::net::Ipv6Addr::LOCALHOST,
                7447
            ))))
        );
    }

    /// A locator read from its text writes that text back, through the one reader and the one
    /// writer, by either writer (`Locator::text` and `Display`), and its IP form builds the same
    /// locator again. Turned red by a writer or a reader that drifts from the other.
    #[test]
    fn an_ip_locator_is_written_as_it_was_read() {
        for text in ["udp/127.0.0.1:7447", "tcp/10.0.0.1:80", "tls/[::1]:7447"] {
            let read = parse_locator(text).expect("a dialable locator");
            std::assert_eq!(read.text().finish(), Ok(text), "{text}");
            std::assert_eq!(std::format!("{read}"), text);
            let ip = read.as_ip().expect("an IP locator");
            std::assert_eq!(Locator::ip(ip.proto, ip.at), read);
        }
    }

    /// A WebSocket locator is read at the address a TCP one is, written back under its own scheme
    /// by either writer, and is no IP locator; a port of 0 is a listener's alone, and a stack
    /// without IPv6 refuses a bracketed address. Turned red by a `ws/` text read as another kind,
    /// or by a writer that drifts from the reader.
    #[cfg(feature = "ws")]
    #[test]
    fn a_ws_locator_is_read_at_a_socket_address_and_written_back() {
        for text in ["ws/127.0.0.1:7447", "ws/[::1]:8080"] {
            let read = parse_locator(text).expect("a dialable ws locator");
            std::assert_eq!(read.text().finish(), Ok(text), "{text}");
            std::assert_eq!(std::format!("{read}"), text);
            std::assert_eq!(read.as_ip(), None, "{text}");
            std::assert_eq!(parse_listen_locator(text), Ok(read), "{text}");
        }
        std::assert_eq!(
            parse_locator("ws/10.0.0.1:7447").map(Locator::as_ws),
            Ok(Some(crate::session_drive::WsLocator {
                at: SocketAddr::from(([10, 0, 0, 1], 7447))
            }))
        );
        std::assert_eq!(
            parse_listen_locator("ws/0.0.0.0:0"),
            Ok(Locator::ws(SocketAddr::from(([0, 0, 0, 0], 0))))
        );
        std::assert_eq!(
            parse_locator_for("ws/[::1]:7447", false),
            Err(DialRefused::Unsupported)
        );
    }

    /// What upstream's WebSocket link does not read is refused: a port of 0 to dial, another scheme
    /// that starts with the same letters; a host name is no address, and the dial's reader alone
    /// reads it; a config or a metadata key no reader knows is passed over, as upstream's endpoint
    /// passes it. Turned red by a reader that opens another link than the text names.
    #[cfg(feature = "ws")]
    #[test]
    fn a_ws_text_upstream_would_not_read_is_refused() {
        std::assert_eq!(
            parse_locator("ws/127.0.0.1:7447#path=x"),
            Ok(Locator::ws(SocketAddr::from(([127, 0, 0, 1], 7447))))
        );
        for (text, why) in [
            ("ws/router.local:7447", DialRefused::BadAddress),
            ("ws/127.0.0.1:0", DialRefused::BadAddress),
            ("ws/", DialRefused::BadAddress),
            ("wss/127.0.0.1:7447", DialRefused::Unsupported),
            ("ws127.0.0.1:7447", DialRefused::Unsupported),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
        }
        std::assert_eq!(
            parse_locator("ws/127.0.0.1:7447?iface=eth0"),
            Ok(Locator::ws(SocketAddr::from(([127, 0, 0, 1], 7447))))
        );
    }

    /// A build with the QoS metadata of a link reads an IP endpoint's `prio` and `rel` and the
    /// address before them, for a dial, a host name handed on and a port to listen on alike; a
    /// value upstream refuses opens no link, `rel=1` on `udp/` names the reliable UDP link this
    /// engine does not carry, and an empty span or a config part is refused as before; a key no
    /// reader knows beside them is passed over. Turned red by a reader that refuses the band, or
    /// that takes a value upstream refuses, or a config key no link here honours beside it.
    #[cfg(feature = "session-extqos")]
    #[test]
    fn an_ip_text_reads_the_qos_band_and_class_its_endpoint_states() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        for (text, locator) in [
            ("tcp/127.0.0.1:7447?prio=1-3", Locator::tcp(at)),
            ("tls/127.0.0.1:7447?rel=1;prio=6", Locator::tls(at)),
            ("udp/127.0.0.1:7447?rel=0", Locator::udp(at)),
            ("udp/127.0.0.1:7447?prio=7", Locator::udp(at)),
            ("tcp/127.0.0.1:7447?prio=1;iface=eth0", Locator::tcp(at)),
        ] {
            std::assert_eq!(parse_locator(text), Ok(locator), "{text}");
            std::assert_eq!(
                read_dial_address(text),
                Ok(DialTarget::At(locator)),
                "{text}"
            );
        }
        std::assert_eq!(
            parse_listen_locator("tcp/0.0.0.0:0?prio=7"),
            Ok(Locator::tcp(SocketAddr::from(([0, 0, 0, 0], 0))))
        );
        std::assert_eq!(
            dial_host_name("tcp/router.example:7447?prio=2"),
            Some("router.example")
        );
        std::assert!(read_dial_host("tcp/127.0.0.1:7447?prio=2").is_ok());
        for (text, why) in [
            ("tcp/127.0.0.1:7447?prio=5-2", DialRefused::BadValue),
            ("tcp/127.0.0.1:7447?prio=8", DialRefused::BadValue),
            ("tcp/127.0.0.1:7447?rel=2", DialRefused::BadValue),
            ("udp/127.0.0.1:7447?rel=1", DialRefused::Unsupported),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
            std::assert_eq!(read_dial_host(text).map(|_| ()), Err(why), "{text}");
        }
        for text in ["tcp/127.0.0.1:7447?prio=1#other=1", "tcp/127.0.0.1:7447?"] {
            std::assert_eq!(
                parse_locator(text),
                answered(text, Locator::tcp(at)),
                "{text}"
            );
            std::assert_eq!(
                read_dial_host(text).map(|_| ()),
                answered(text, ()),
                "{text}"
            );
        }
        #[cfg(feature = "ws")]
        std::assert_eq!(
            parse_locator("ws/127.0.0.1:7447?prio=2"),
            Ok(Locator::ws(at))
        );
    }

    /// A build without the QoS metadata of a link refuses an endpoint that states a band or a
    /// class, as one no link here honours, rather than opening a link that drops it. Turned red by
    /// a reader that takes the keys where no link offers them.
    #[cfg(not(feature = "session-extqos"))]
    #[test]
    fn a_build_without_the_qos_metadata_refuses_an_endpoint_that_states_it() {
        for text in [
            "tcp/127.0.0.1:7447?prio=1",
            "tls/127.0.0.1:7447?prio=1-3",
            "udp/127.0.0.1:7447?rel=0",
        ] {
            std::assert_eq!(
                parse_locator(text).map(|_| ()),
                band_stated(text, ()),
                "{text}"
            );
            std::assert_eq!(
                read_dial_host(text).map(|_| ()),
                band_stated(text, ()),
                "{text}"
            );
        }
    }

    /// The batch of an endpoint's links (`BATCH_SIZE_KEY`) and whether they batch at all
    /// (`BATCHING_KEY`), which the open judged before a link reads its text, are taken beside the
    /// keys of a `tcp/`, a `udp/`, a `tls/` or a `ws/` link and alone; a pair the link does not
    /// read beside them, and a key with no `=`, are refused as before, and a value its row refuses
    /// opens no link, as a buffer's does. Turned red by a reader that refuses either key on any of
    /// those links (`link_keys`), takes another key because one of them is there, reads a
    /// refused value as none, or tells it as an address it cannot read.
    #[cfg(feature = "link-settings")]
    #[test]
    fn an_ip_text_takes_the_batch_of_its_endpoints_links() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        for (text, locator) in [
            ("tcp/127.0.0.1:7447#batch_size=2048", Locator::tcp(at)),
            (
                "tcp/127.0.0.1:7447#tout=5;batch_size=2048",
                Locator::tcp(at),
            ),
            ("udp/127.0.0.1:7447#batch_size=1024", Locator::udp(at)),
            ("tcp/127.0.0.1:7447#batching=off", Locator::tcp(at)),
            (
                "udp/127.0.0.1:7447#tout=5;batch_size=1024;batching=off",
                Locator::udp(at),
            ),
            ("tls/127.0.0.1:7447#batch_size=1024", Locator::tls(at)),
            #[cfg(feature = "ws")]
            ("ws/127.0.0.1:7447#batch_size=1024", Locator::ws(at)),
            ("tls/127.0.0.1:7447#batching=off", Locator::tls(at)),
            #[cfg(feature = "ws")]
            ("ws/127.0.0.1:7447#batching=off", Locator::ws(at)),
            #[cfg(feature = "ws")]
            ("ws/127.0.0.1:7447#batch_size=2048;tout=1", Locator::ws(at)),
        ] {
            std::assert_eq!(parse_locator(text), Ok(locator), "{text}");
        }
        std::assert_eq!(
            parse_listen_locator("tcp/0.0.0.0:0#batch_size=2048"),
            Ok(Locator::tcp(SocketAddr::from(([0, 0, 0, 0], 0))))
        );
        for text in [
            "tcp/127.0.0.1:7447#batch_size=2048;other=eth0",
            "tls/127.0.0.1:7447#batch_size=2048;tout=1",
            #[cfg(feature = "ws")]
            "ws/127.0.0.1:7447#batch_size=2048;path=x",
        ] {
            std::assert_eq!(
                parse_locator(text).map(|_| ()),
                answered(text, ()),
                "{text}"
            );
        }
        for (text, why) in [
            ("tcp/127.0.0.1:7447#batch_size", DialRefused::BadAddress),
            ("tcp/127.0.0.1:7447#batching", DialRefused::BadAddress),
            ("tcp/127.0.0.1:7447#batch_size=0", DialRefused::BadValue),
            ("udp/127.0.0.1:7447#batch_size=2k", DialRefused::BadValue),
            ("tls/127.0.0.1:7447#batching=on", DialRefused::BadValue),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
        }
    }

    /// zenoh-pico's link timeout on a `tcp/`, a `udp/` or a `ws/` endpoint is taken whatever its
    /// value (`vendor/zenoh-pico/src/link/unicast/ws.c` @
    /// `char *tout_as_str = _z_str_intmap_get(&zl->_endpoint._config, WS_CONFIG_TOUT_KEY);`),
    /// for an address, a dial's host and a port to listen on alike, as both presets open it; a part
    /// that holds another key beside it, the key with no `=`, or the key on a scheme neither
    /// preset's link reads it on here is refused as before. Turned red by a reader that refuses
    /// the key, judges its value, or takes it on `tls/`.
    #[test]
    fn an_ip_text_takes_picos_link_timeout_whatever_its_value() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        for (text, locator) in [
            ("tcp/127.0.0.1:7447#tout=1000", Locator::tcp(at)),
            ("tcp/127.0.0.1:7447#tout=", Locator::tcp(at)),
            ("tcp/127.0.0.1:7447#tout=5=6", Locator::tcp(at)),
            ("udp/127.0.0.1:7447#tout=5", Locator::udp(at)),
        ] {
            std::assert_eq!(parse_locator(text), Ok(locator), "{text}");
            std::assert_eq!(
                read_dial_address(text),
                Ok(DialTarget::At(locator)),
                "{text}"
            );
        }
        std::assert_eq!(
            parse_listen_locator("tcp/0.0.0.0:0#tout=1000"),
            Ok(Locator::tcp(SocketAddr::from(([0, 0, 0, 0], 0))))
        );
        std::assert_eq!(
            dial_host_name("tcp/router.example:7447#tout=1000"),
            Some("router.example")
        );
        std::assert!(read_dial_host("tcp/127.0.0.1:7447#tout=1000").is_ok());
        for (text, read) in [
            ("tcp/127.0.0.1:7447#tout=1;other=eth0", Ok(())),
            ("tls/127.0.0.1:7447#tout=1", Err(DialRefused::Unsupported)),
        ] {
            std::assert_eq!(parse_locator(text).map(|_| ()), read, "{text}");
            std::assert_eq!(read_dial_host(text).map(|_| ()), read, "{text}");
        }
        #[cfg(feature = "ws")]
        std::assert_eq!(
            parse_locator("ws/127.0.0.1:7447#tout=1"),
            Ok(Locator::ws(at))
        );
        // Beside a stream's buffers, each key is judged by its own reader.
        #[cfg(feature = "stream-socket-buffers")]
        {
            std::assert_eq!(
                parse_locator("tcp/127.0.0.1:7447#tout=5;so_rcvbuf=1"),
                Ok(Locator::tcp(at))
            );
            std::assert_eq!(
                parse_locator("tcp/127.0.0.1:7447#so_rcvbuf=x;tout=5"),
                Err(DialRefused::BadValue)
            );
            std::assert_eq!(
                parse_locator("tls/127.0.0.1:7447#tout=5;so_rcvbuf=1"),
                Err(DialRefused::Unsupported)
            );
        }
        #[cfg(not(feature = "stream-socket-buffers"))]
        std::assert_eq!(
            parse_locator("tcp/127.0.0.1:7447#tout=5;so_rcvbuf=1"),
            Ok(Locator::tcp(at))
        );
    }

    /// A dial of a `udp/` text reads the interface its socket is bound by, beside the link
    /// timeout, by every reader of a dial, as zenoh-pico's unicast UDP open reads it, and so does
    /// the reader of a port to listen on, as zenoh's listener reads it; an address read alone
    /// refuses the key, and a dial of a `tcp/` or `tls/` text answers it as a key past what its link
    /// reads in a build that places no socket of theirs (`link-socket-place`). Turned red by a
    /// dial's or a listener's reader that refuses `iface` on `udp/`, or the reader of an address
    /// that takes it.
    #[test]
    fn a_udp_dial_reads_the_interface_its_socket_is_bound_to() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        for text in [
            "udp/127.0.0.1:7447#iface=lo",
            "udp/127.0.0.1:7447#tout=1;iface=lo",
            "udp/127.0.0.1:7447#iface=",
        ] {
            let read = Ok(DialTarget::At(Locator::udp(at)));
            std::assert_eq!(read_dial_address(text), read, "{text}");
            std::assert_eq!(read_dial_target(text, false), read, "{text}");
            std::assert!(read_dial_host(text).is_ok(), "{text}");
            std::assert_eq!(parse_locator(text), Err(DialRefused::Unsupported), "{text}");
            std::assert_eq!(parse_listen_locator(text), Ok(Locator::udp(at)), "{text}");
        }
        // A key past what the link reads is the build's rule's to answer.
        let past: &[&str] = &[
            #[cfg(not(feature = "link-socket-place"))]
            "tcp/127.0.0.1:7447#iface=lo",
            #[cfg(not(feature = "link-socket-place"))]
            "tls/127.0.0.1:7447#iface=lo",
            #[cfg(not(feature = "link-socket-place"))]
            "udp/127.0.0.1:7447#dscp=8",
            #[cfg(not(feature = "link-socket-place"))]
            "udp/127.0.0.1:7447#bind=127.0.0.1:0",
            "udp/127.0.0.1:7447#iface=lo;join=239.1.1.1",
        ];
        for text in past {
            std::assert_eq!(
                read_dial_address(text).map(|_| ()),
                answered(text, ()),
                "{text}"
            );
            std::assert_eq!(
                read_dial_host(text).map(|_| ()),
                answered(text, ()),
                "{text}"
            );
        }
    }

    /// The text of a link to open, a dial's or a port's, reads where its socket is bound and how its
    /// packets are marked on each scheme whose upstream link does, alone and beside the scheme's
    /// other keys; an address read alone refuses them, a `dscp` that is no mark names no link, and a
    /// scheme whose link reads none answers each as a key past what it reads. Turned red by a scheme
    /// left out of the three (`link_keys`, `quic_keys`), a reader of an address that takes them, or a
    /// mark handed on unread.
    #[cfg(feature = "link-socket-place")]
    #[test]
    fn a_link_to_open_reads_where_its_socket_is_placed() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        let read = [
            ("tcp", Locator::tcp(at)),
            ("tls", Locator::tls(at)),
            ("udp", Locator::udp(at)),
            #[cfg(feature = "quic")]
            (
                "quic",
                Locator::quic_carrying(at, QuicStreams::DEFAULT.into()),
            ),
            #[cfg(feature = "quic-datagram")]
            (
                "quic-datagram",
                Locator::quic_carrying(at, QuicCarriage::Datagrams),
            ),
        ];
        for (scheme, locator) in read {
            for config in [
                "iface=lo",
                "bind=127.0.0.1:0",
                "bind=host.example:7000",
                "dscp=0x10|8",
                "dscp=8;iface=lo",
                #[cfg(feature = "link-settings")]
                "batch_size=2048;dscp=8;bind=127.0.0.1:0",
            ] {
                let text = std::format!("{scheme}/127.0.0.1:7447#{config}");
                std::assert_eq!(
                    read_dial_address(&text),
                    Ok(DialTarget::At(locator)),
                    "{text}"
                );
                std::assert!(read_dial_host(&text).is_ok(), "{text}");
                std::assert_eq!(parse_listen_locator(&text), Ok(locator), "{text}");
                std::assert_eq!(
                    parse_locator(&text),
                    Err(DialRefused::Unsupported),
                    "{text}"
                );
            }
            for config in ["dscp=", "dscp=high", "dscp=8|", "iface=lo;dscp=0xg"] {
                let text = std::format!("{scheme}/127.0.0.1:7447#{config}");
                std::assert_eq!(
                    read_dial_host(&text).map(|_| ()),
                    Err(DialRefused::BadValue),
                    "{text}"
                );
                std::assert_eq!(
                    parse_listen_locator(&text),
                    Err(DialRefused::BadValue),
                    "{text}"
                );
            }
        }
        #[cfg(feature = "ws")]
        for key in ["iface=lo", "bind=127.0.0.1:0", "dscp=8"] {
            let text = std::format!("ws/127.0.0.1:7447#{key}");
            std::assert_eq!(
                read_dial_address(&text).map(|_| ()),
                answered(&text, ()),
                "{text}"
            );
        }
    }

    /// The host a `bind` names is cut and bounded as an endpoint's own: a name, an address in its
    /// brackets and a port of 0, and nothing for a text with no port, no host, or a host past what the
    /// resolver is handed. Turned red by a cut that keeps the brackets, or a bound left out.
    #[cfg(feature = "link-socket-place")]
    #[test]
    fn the_host_a_config_value_names_is_cut_as_an_endpoints_is() {
        let cut = |written: &str| {
            address_host(written).map(|name| (std::string::String::from(name.host()), name.port()))
        };
        std::assert_eq!(cut("host.example:0"), Some(("host.example".into(), 0)));
        std::assert_eq!(cut("[::1%lo]:9"), Some(("::1%lo".into(), 9)));
        for none in ["host.example", ":7447", "host.example:x", "a\0b:1"] {
            std::assert_eq!(cut(none), None, "{none}");
        }
        let long = "h".repeat(HOST_NAME_MAX);
        std::assert!(cut(&std::format!("{long}:1")).is_some());
        std::assert_eq!(cut(&std::format!("{long}h:1")), None);
    }

    /// A build with the buffers of a stream socket reads a `tcp/` or `tls/` endpoint's `#config`
    /// of `so_sndbuf` and `so_rcvbuf` alone, for an address, a dial's host and a port to listen
    /// on alike; a value upstream refuses names no link; another key beside them, a pair with no
    /// `=`, the keys on a scheme whose upstream link reads none and an empty part are refused as
    /// before. Turned red by a reader that takes another key beside the buffers, or passes the
    /// buffers of a `udp/` text over.
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    fn a_stream_text_reads_the_two_buffers_its_endpoint_states() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        for (text, locator) in [
            ("tcp/127.0.0.1:7447#so_rcvbuf=4096", Locator::tcp(at)),
            (
                "tcp/127.0.0.1:7447#so_sndbuf=1;so_rcvbuf=2",
                Locator::tcp(at),
            ),
            ("tls/127.0.0.1:7447#so_sndbuf=65000", Locator::tls(at)),
            ("udp/127.0.0.1:7447#so_rcvbuf=65000", Locator::udp(at)),
        ] {
            std::assert_eq!(parse_locator(text), Ok(locator), "{text}");
            std::assert_eq!(
                read_dial_address(text),
                Ok(DialTarget::At(locator)),
                "{text}"
            );
        }
        std::assert_eq!(
            parse_listen_locator("tcp/0.0.0.0:0#so_rcvbuf=1"),
            Ok(Locator::tcp(SocketAddr::from(([0, 0, 0, 0], 0))))
        );
        std::assert_eq!(
            dial_host_name("tcp/router.example:7447#so_sndbuf=1"),
            Some("router.example")
        );
        std::assert!(read_dial_host("tcp/127.0.0.1:7447#so_rcvbuf=1").is_ok());
        for (text, why) in [
            ("tcp/127.0.0.1:7447#so_rcvbuf=big", DialRefused::BadValue),
            ("tcp/127.0.0.1:7447#so_sndbuf=", DialRefused::BadValue),
            (
                "tls/127.0.0.1:7447#so_rcvbuf=4294967296",
                DialRefused::BadValue,
            ),
            (
                "tcp/127.0.0.1:7447#so_rcvbuf",
                // A word alone is no pair to zenoh-pico's rule and a key with no value to zenoh's.
                if PairRule::OF_THE_BUILD.is_pico() {
                    DialRefused::BadAddress
                } else {
                    DialRefused::BadValue
                },
            ),
            ("udp/127.0.0.1:7447#so_rcvbuf=big", DialRefused::BadValue),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
            std::assert_eq!(read_dial_host(text).map(|_| ()), Err(why), "{text}");
        }
        for text in [
            "tcp/127.0.0.1:7447#so_rcvbuf=1;other=eth0",
            "tcp/127.0.0.1:7447#",
            #[cfg(feature = "ws")]
            "ws/127.0.0.1:7447#so_rcvbuf=1",
        ] {
            std::assert_eq!(
                parse_locator(text).map(|_| ()),
                answered(text, ()),
                "{text}"
            );
            std::assert_eq!(
                read_dial_host(text).map(|_| ()),
                answered(text, ()),
                "{text}"
            );
        }
        #[cfg(not(feature = "session-extqos"))]
        std::assert_eq!(
            parse_locator("tcp/127.0.0.1:7447?prio=1#so_rcvbuf=1"),
            band_stated("tcp/127.0.0.1:7447?prio=1#so_rcvbuf=1", Locator::tcp(at))
        );
    }

    /// The buffers a stream's text states come with the rest of its reading
    /// (`link_config`), the value of each key the build's `endpoint-pair-rule` takes, the first
    /// or the last, past a key its link does not read; a text of no link here, a dial of no endpoint
    /// and one of no config state none; a value its row refuses is the
    /// reading's refusal. Turned red by a link that reads its span apart from the reading, takes
    /// a value of a repeated key its rule does not, or reads a refused value as none.
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    fn a_stream_text_reads_its_buffers_into_its_links_config() {
        use wz_session_core::locator_grammar::{
            LinkConfigRow, PairRule, RepeatedKey, StreamBuffers,
        };
        // An empty pair is passed over.
        let opened = link_config("tcp/127.0.0.1:7447#;so_rcvbuf=1");
        let receive = |receive| LinkConfigRow {
            buffers: StreamBuffers {
                send: None,
                receive,
            },
            ..LinkConfigRow::default()
        };
        std::assert_eq!(opened, Ok(receive(Some(1))));
        // The pairs on either side of a key the link does not read are its own.
        for text in [
            "udp/127.0.0.1:7447#so_rcvbuf=1;other=eth0",
            "tcp/127.0.0.1:7447#so_rcvbuf=1;other=eth0",
            "tcp/127.0.0.1:7447#other=eth0;so_rcvbuf=1",
        ] {
            std::assert_eq!(link_config(text), Ok(receive(Some(1))), "{text}");
        }
        let send = match PairRule::OF_THE_BUILD.repeated {
            RepeatedKey::First => 1,
            RepeatedKey::Last => 9,
        };
        std::assert_eq!(
            link_config("tcp/127.0.0.1:7447#so_sndbuf=1;tout=5;so_sndbuf=9;so_rcvbuf=2"),
            Ok(LinkConfigRow {
                buffers: StreamBuffers {
                    send: Some(send),
                    receive: Some(2),
                },
                ..LinkConfigRow::default()
            })
        );
        for text in [
            "",
            "nolink/127.0.0.1:7447",
            "tcp/127.0.0.1:7447",
            #[cfg(feature = "ws")]
            "ws/127.0.0.1:7447#so_rcvbuf=1",
        ] {
            std::assert_eq!(link_config(text), Ok(LinkConfigRow::default()), "{text}");
        }
        for text in [
            "tcp/127.0.0.1:7447#so_rcvbuf=big",
            "tls/127.0.0.1:7447#so_sndbuf=4294967296",
            "udp/127.0.0.1:7447#so_rcvbuf=-1",
        ] {
            std::assert_eq!(link_config(text), Err(DialRefused::BadValue), "{text}");
        }
    }

    /// The form of an endpoint's text is taken whatever keys its link does not read, and refused by
    /// zenoh-pico's rule alone where a word of its config or its metadata has no `=`, on a link pico
    /// has none of as on its own. Turned red by a form refused for a key its link does not read, or
    /// a refused form taken.
    #[test]
    fn the_form_of_a_text_is_judged_whatever_keys_its_link_reads() {
        for text in [
            "tcp/127.0.0.1:7447#tout=5;other=eth0",
            "tcp/127.0.0.1:7447#other=eth0;tout=5",
            "tcp/127.0.0.1:7447?a=1#other=eth0",
            "tls/127.0.0.1:7447#other=lo;enable_mtls=1",
            "vsock/3:7447#x=1",
        ] {
            std::assert!(is_well_formed(&read_endpoint(text)), "{text}");
        }
        let pico = PairRule::OF_THE_BUILD.is_pico();
        for text in [
            "tcp/127.0.0.1:7447#tout",
            "tcp/127.0.0.1:7447#other=1;iface",
            #[cfg(not(feature = "endpoint-metadata"))]
            "tcp/127.0.0.1:7447?junk",
            #[cfg(feature = "dtls")]
            "dtls/127.0.0.1:7447#psk=00;garbage",
            #[cfg(feature = "unixsock-stream")]
            "unixsock-stream//tmp/wz.sock#mode",
            #[cfg(feature = "vsock")]
            "vsock/3:7447#x",
        ] {
            std::assert_eq!(is_well_formed(&read_endpoint(text)), !pico, "{text}");
        }
    }

    /// In a build that honours no metadata key, zenoh-pico's rule reads a text's metadata by its form
    /// alone, refused only where it holds no `=` (`vendor/zenoh-pico/src/link/endpoint.c` @
    /// `z_result_t _z_locator_metadata_from_string(`), and an empty part reads none. Turned red by a
    /// reader that reads a metadata key, or refuses an empty part.
    #[cfg(not(feature = "endpoint-metadata"))]
    #[test]
    fn under_picos_rule_a_metadata_span_is_read_by_its_form() {
        if !PairRule::OF_THE_BUILD.is_pico() {
            return;
        }
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        for (text, read) in [
            ("tcp/127.0.0.1:7447#", Ok(Locator::tcp(at))),
            ("tcp/127.0.0.1:7447?", Ok(Locator::tcp(at))),
            ("tcp/127.0.0.1:7447?prio=9", Ok(Locator::tcp(at))),
            ("tcp/127.0.0.1:7447?a=1;junk", Ok(Locator::tcp(at))),
            ("udp/127.0.0.1:7447?rel=1", Ok(Locator::udp(at))),
            ("tcp/127.0.0.1:7447?junk", Err(DialRefused::BadAddress)),
        ] {
            std::assert_eq!(parse_locator(text), read, "{text}");
        }
    }

    /// Under zenoh-pico's rule a `serial/` text is read as pico's serial link reads it: the baud
    /// rate alone (`vendor/zenoh-pico/include/zenoh-pico/link/config/serial.h` @
    /// `#define SERIAL_CONFIG_BAUDRATE_STR "baudrate"`), the last value of it written twice
    /// standing (`vendor/zenoh-pico/src/protocol/config.c` @ `_z_str_intmap_insert(strint, key, p_value);`)
    /// past any other key, so the options are upstream's defaults. Turned red by a reader that takes
    /// zenoh's options, or the first of two rates, under pico's rule.
    #[cfg(feature = "serial")]
    #[test]
    fn under_picos_rule_a_serial_text_reads_its_rate_alone() {
        use wz_session_core::locator_grammar::SerialOptions;
        if !PairRule::OF_THE_BUILD.is_pico() {
            return;
        }
        let read = |text| {
            parse_locator(text)
                .ok()
                .and_then(Locator::as_serial)
                .map(|serial| (serial.baudrate, serial.options))
        };
        std::assert_eq!(
            read("serial//dev/ttyS0#baudrate=9600;exclusive=false;baudrate=115200"),
            Some((115_200, SerialOptions::UPSTREAM))
        );
        std::assert_eq!(
            read("serial//dev/ttyS0#baudrate=1200;baudrate=115200"),
            Some((115_200, SerialOptions::UPSTREAM))
        );
    }

    /// A text that states a band and a stream's buffers is read when both parts are, each judged
    /// by its own reader, a metadata key no reader knows passed over, and refused as soon as its
    /// config part holds a key no reader takes. Turned red by a reader that refuses a config part
    /// beside a read metadata part, as the QoS reader alone did.
    #[cfg(all(feature = "stream-socket-buffers", feature = "session-extqos"))]
    #[test]
    fn a_stream_texts_band_and_buffers_are_read_together() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        for text in [
            "tcp/127.0.0.1:7447?prio=1#so_rcvbuf=1",
            "tcp/127.0.0.1:7447?prio=1;iface=eth0#so_rcvbuf=1",
        ] {
            std::assert_eq!(parse_locator(text), Ok(Locator::tcp(at)), "{text}");
        }
        std::assert_eq!(
            parse_locator("tcp/127.0.0.1:7447?prio=1#so_rcvbuf=1;other=lo"),
            Ok(Locator::tcp(at))
        );
        for (text, why) in [
            (
                "tcp/127.0.0.1:7447?prio=9#so_rcvbuf=1",
                DialRefused::BadValue,
            ),
            (
                "tcp/127.0.0.1:7447?prio=1#so_rcvbuf=x",
                DialRefused::BadValue,
            ),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
        }
    }

    /// A build without the buffers of a stream socket refuses an endpoint that states one, as one
    /// no link here honours, rather than opening a link that drops it. Turned red by a reader that
    /// takes the keys where no dial applies them.
    #[cfg(not(feature = "stream-socket-buffers"))]
    #[test]
    fn a_build_without_stream_buffers_refuses_an_endpoint_that_states_one() {
        for text in [
            "tcp/127.0.0.1:7447#so_rcvbuf=4096",
            "tls/127.0.0.1:7447#so_sndbuf=1;so_rcvbuf=2",
        ] {
            std::assert_eq!(
                parse_locator(text).map(|_| ()),
                answered(text, ()),
                "{text}"
            );
            std::assert_eq!(
                read_dial_host(text).map(|_| ()),
                answered(text, ()),
                "{text}"
            );
        }
        std::assert_eq!(
            parse_listen_locator("tcp/0.0.0.0:0#so_rcvbuf=1").map(|_| ()),
            Ok(())
        );
    }

    /// A `quic/` locator is read at a socket address with the streams its keys choose, writes
    /// back a text that reads to it again, and is no IP locator. Turned red by a key read apart
    /// from the session core's reader, by a writer that drops a key or writes a default, or by a
    /// `quic/` text read as another kind.
    #[cfg(feature = "quic")]
    #[test]
    fn a_quic_locator_is_read_with_its_streams_and_written_back() {
        use wz_session_core::locator::QuicStreamChoice::{Auto, Disabled, Enabled};
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        for (text, multistream, mixed_rel, written) in [
            ("quic/127.0.0.1:7447", Auto, Disabled, "quic/127.0.0.1:7447"),
            (
                "quic/127.0.0.1:7447?rel=1",
                Auto,
                Disabled,
                "quic/127.0.0.1:7447",
            ),
            (
                "quic/127.0.0.1:7447?multistream=auto;mixed_rel=0",
                Auto,
                Disabled,
                "quic/127.0.0.1:7447",
            ),
            (
                "quic/127.0.0.1:7447?mixed_rel=1;multistream=0",
                Disabled,
                Enabled,
                "quic/127.0.0.1:7447?multistream=0;mixed_rel=1",
            ),
            (
                "quic/127.0.0.1:7447?mixed_rel=auto",
                Auto,
                Auto,
                "quic/127.0.0.1:7447?mixed_rel=auto",
            ),
        ] {
            let streams = QuicStreams {
                multistream,
                mixed_rel,
            };
            std::assert_eq!(
                parse_locator(text),
                Ok(Locator::quic(at, streams)),
                "{text}"
            );
            let read = parse_locator(text).expect("a quic locator");
            std::assert_eq!(read.text().finish(), Ok(written), "{text}");
            std::assert_eq!(parse_locator(written), Ok(read), "{written}");
            std::assert_eq!(read.as_ip(), None, "{text}");
            std::assert_eq!(read.kind(), crate::session_drive::LocatorKind::Quic);
        }
        std::assert_eq!(
            parse_listen_locator("quic/[::1]:0"),
            Ok(Locator::quic(
                SocketAddr::from((core::net::Ipv6Addr::LOCALHOST, 0)),
                QuicStreams::DEFAULT
            ))
        );
        std::assert_eq!(
            parse_locator_for("quic/[::1]:7447", false),
            Err(DialRefused::Unsupported)
        );
    }

    /// A `quic/` text whose config states the batch of its links or that they do not batch is read
    /// as the same text without it, those keys being the link's statement's, read apart; a TLS key
    /// beside them still refuses it. Turned red by a reader that refuses either key on a QUIC link
    /// (`quic_keys`), or takes another key because one of them is there.
    #[cfg(all(feature = "quic", feature = "link-settings"))]
    #[test]
    fn a_quic_text_takes_the_keys_of_its_links_statement() {
        for (stated, bare) in [
            ("quic/127.0.0.1:7447#batch_size=1024", "quic/127.0.0.1:7447"),
            (
                "quic/127.0.0.1:7447?multistream=1#batching=off;batch_size=1024",
                "quic/127.0.0.1:7447?multistream=1",
            ),
        ] {
            std::assert_eq!(parse_locator(stated), parse_locator(bare), "{stated}");
            std::assert!(parse_locator(stated).is_ok(), "{stated}");
        }
        for text in [
            "quic/127.0.0.1:7447#batch_size=1024;root_ca_certificate=x",
            "quic/127.0.0.1:7447#batching",
        ] {
            std::assert_eq!(parse_locator(text), Err(DialRefused::Unsupported), "{text}");
        }
    }

    /// A `quic/` text whose config sizes its connections' datagrams, or states the waits between
    /// its dials where the build keeps a link's own, is read as the same text without it, those keys
    /// being the host's and the link's statement's, whatever their value; a build that keeps no
    /// link's waits refuses them. Turned red by either left out of `quic_keys`.
    #[cfg(feature = "quic")]
    #[test]
    fn a_quic_text_takes_the_keys_its_host_and_its_statement_read() {
        const BARE: &str = "quic/127.0.0.1:7447";
        for key in [
            "initial_mtu",
            "mtu_discovery_interval_secs",
            "segmentation_offload",
        ] {
            let stated = std::format!("{BARE}#{key}=x");
            std::assert_eq!(parse_locator(&stated), parse_locator(BARE), "{stated}");
        }
        std::assert!(parse_locator(BARE).is_ok(), "CONTROL");
        let waits = std::format!("{BARE}#initial_mtu=1400;retry_period_init_ms=10");
        std::assert_eq!(
            parse_locator(&waits).is_ok(),
            cfg!(feature = "link-times"),
            "{waits}"
        );
    }

    /// A `dtls/` locator is read at a socket address, writes back a text that reads to it again,
    /// and is no IP locator; its pre-shared key, which is the host's that opens the sessions and
    /// which it takes off before the engine reads the text, is refused here, as a dial to port 0
    /// is. Turned red by a `dtls/` text read as `udp/`, or by a reader that opens a link with a
    /// key it does not read.
    #[cfg(feature = "dtls")]
    #[test]
    fn a_dtls_locator_is_read_at_its_address_and_written_back() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        let read = parse_locator("dtls/127.0.0.1:7447");
        std::assert_eq!(read, Ok(Locator::dtls(at)));
        let read = read.expect("a dtls locator");
        std::assert_eq!(read.text().finish(), Ok("dtls/127.0.0.1:7447"));
        std::assert_eq!(read.as_ip(), None);
        std::assert_eq!(read.kind(), crate::session_drive::LocatorKind::Dtls);
        std::assert_eq!(
            parse_listen_locator("dtls/[::1]:0"),
            Ok(Locator::dtls(SocketAddr::from((
                core::net::Ipv6Addr::LOCALHOST,
                0
            ))))
        );
        for (text, why) in [
            ("dtls/127.0.0.1:7447#psk=00", DialRefused::Unsupported),
            ("dtls/127.0.0.1:0", DialRefused::BadAddress),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
        }
    }

    /// A `quic/` text that names what this engine's QUIC links do not carry is refused, never
    /// opened without it: a key no link here honours, a config part, and a value upstream
    /// refuses. Turned red by a reader that opens a link for any of them.
    #[cfg(feature = "quic")]
    #[test]
    fn a_quic_text_this_link_does_not_carry_is_refused() {
        for (text, why) in [
            (
                "quic/127.0.0.1:7447#root_ca_certificate=x",
                DialRefused::Unsupported,
            ),
            ("quic/127.0.0.1:7447?rel=2", DialRefused::BadValue),
            ("quic/127.0.0.1:7447?rel=yes", DialRefused::BadValue),
            ("quic/127.0.0.1:7447?multistream=yes", DialRefused::BadValue),
            ("quic/127.0.0.1:7447?mixed_rel=2", DialRefused::BadValue),
            ("quic/127.0.0.1:0", DialRefused::BadAddress),
            ("quic/router.local:7447", DialRefused::BadAddress),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
        }
    }

    /// A build without the QoS metadata of a link refuses a `quic/` text that states a band, as one
    /// no link here honours. Turned red by a reader that opens the link and drops the band.
    #[cfg(all(feature = "quic", not(feature = "session-extqos")))]
    #[test]
    fn a_quic_text_that_states_a_band_is_refused_without_the_qos_metadata() {
        for text in [
            "quic/127.0.0.1:7447?prio=1",
            "quic/127.0.0.1:7447?rel=0;prio=1",
            "quic/127.0.0.1:7447?rel=1;prio=1-5",
        ] {
            std::assert_eq!(parse_locator(text), Err(DialRefused::Unsupported), "{text}");
        }
    }

    /// A build with the QoS metadata of a link reads a `quic/` text's `prio` beside its stream
    /// keys: the link it names is the one the text names without it, a band upstream refuses
    /// names no link, and a key no reader knows beside it is passed over. Turned red by a reader
    /// that refuses the band on QUIC, takes a value upstream refuses, or lets the band change the
    /// link.
    #[cfg(all(feature = "quic", feature = "session-extqos"))]
    #[test]
    fn a_quic_text_reads_the_qos_band_its_endpoint_states() {
        for (text, without) in [
            ("quic/127.0.0.1:7447?prio=1", "quic/127.0.0.1:7447"),
            (
                "quic/127.0.0.1:7447?rel=1;prio=1-5",
                "quic/127.0.0.1:7447?rel=1",
            ),
            (
                "quic/127.0.0.1:7447?multistream=0;prio=6-7",
                "quic/127.0.0.1:7447?multistream=0",
            ),
            (
                "quic/127.0.0.1:7447?prio=1;iface=eth0",
                "quic/127.0.0.1:7447",
            ),
        ] {
            let read = parse_locator(text);
            std::assert!(read.is_ok(), "{text}: {read:?}");
            std::assert_eq!(read, parse_locator(without), "{text}");
        }
        for (text, why) in [
            ("quic/127.0.0.1:7447?prio=8", DialRefused::BadValue),
            ("quic/127.0.0.1:7447?prio=5-2", DialRefused::BadValue),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
        }
    }

    /// A `quic/` host name is read as a `tls/` one is, its handshake checking the name written,
    /// with the streams its keys choose; a refused key refuses the name before any resolver.
    #[cfg(all(feature = "quic", feature = "dial-address-reader"))]
    #[test]
    fn a_quic_host_name_is_handed_on_with_its_streams() {
        let Ok(DialTarget::Named(name)) =
            read_dial_target("quic/router.example:7447?multistream=0", true)
        else {
            panic!("a quic host name is handed to the resolver");
        };
        std::assert_eq!((name.host(), name.port()), ("router.example", 7447));
        let streams = QuicStreams {
            multistream: wz_session_core::locator::QuicStreamChoice::Disabled,
            ..QuicStreams::DEFAULT
        };
        std::assert_eq!(name.link(), NamedLink::Quic(streams.into()));
        #[cfg(not(feature = "quic-datagram"))]
        std::assert_eq!(
            read_dial_target("quic/router.example:7447?rel=0", true),
            Err(DialRefused::Unsupported)
        );
        #[cfg(feature = "quic-datagram")]
        {
            let Ok(DialTarget::Named(name)) =
                read_dial_target("quic/router.example:7447?rel=0", true)
            else {
                panic!("a host name of a link of datagrams is handed to the resolver");
            };
            std::assert_eq!(name.link(), NamedLink::Quic(QuicCarriage::Datagrams));
        }
        std::assert_eq!(
            read_dial_host("quic/router.example:7447?multistream=x"),
            Err(DialRefused::BadValue)
        );
    }

    /// A `quic/` text whose `rel` reads `0`, and wz's own `quic-datagram/` whatever its `rel`,
    /// name a link of datagrams alone: read at their socket address, the stream keys beside them
    /// not read, as upstream's link of datagrams reads none, and written back as upstream writes
    /// that link's locator, `rel=0` alone. A key no link honours is still refused, and a band is
    /// read only where the build reads a link's QoS metadata. Turned red by a
    /// reader that opens a streamed link for `rel=0`, refuses a stream key beside it, or writes
    /// the locator without its `rel=0`.
    #[cfg(feature = "quic-datagram")]
    #[test]
    fn a_quic_text_of_datagrams_is_read_as_a_link_of_datagrams() {
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        let datagrams = Locator::quic_carrying(at, QuicCarriage::Datagrams);
        for text in [
            "quic/127.0.0.1:7447?rel=0",
            "quic/127.0.0.1:7447?rel=0;multistream=1;mixed_rel=x",
            "quic-datagram/127.0.0.1:7447",
            "quic-datagram/127.0.0.1:7447?rel=1",
        ] {
            std::assert_eq!(parse_locator(text), Ok(datagrams), "{text}");
        }
        std::assert_eq!(datagrams.text().finish(), Ok("quic/127.0.0.1:7447?rel=0"));
        std::assert_eq!(
            parse_listen_locator("quic/127.0.0.1:0?rel=0"),
            Ok(Locator::quic_carrying(
                SocketAddr::from(([127, 0, 0, 1], 0)),
                QuicCarriage::Datagrams
            ))
        );
        std::assert_eq!(
            parse_locator("quic-datagram/127.0.0.1:7447#root_ca_certificate=x"),
            Err(DialRefused::Unsupported)
        );
        // A band the text states is the transport's key: a build with the QoS metadata of a link
        // reads it beside the link of datagrams, and one without it refuses the text
        // ([`metadata_part`]).
        std::assert_eq!(
            parse_locator("quic-datagram/127.0.0.1:7447?prio=1"),
            if cfg!(feature = "session-extqos") {
                Ok(datagrams)
            } else {
                Err(DialRefused::Unsupported)
            }
        );
        std::assert_eq!(
            parse_locator("quic/127.0.0.1:7447?rel=1"),
            Ok(Locator::quic(at, QuicStreams::DEFAULT)),
            "CONTROL: rel=1 names the streamed link"
        );
    }

    /// A build with QUIC links and none of QUIC datagrams refuses the texts that name one, as
    /// upstream refuses `rel=0` without `transport_quic_datagram`, and reads a streamed link's
    /// as before. Turned red by a reader that opens a streamed link for a text of datagrams.
    #[cfg(all(feature = "quic", not(feature = "quic-datagram")))]
    #[test]
    fn a_build_without_quic_datagrams_refuses_the_texts_that_name_them() {
        for text in ["quic/127.0.0.1:7447?rel=0", "quic-datagram/127.0.0.1:7447"] {
            std::assert_eq!(parse_locator(text), Err(DialRefused::Unsupported), "{text}");
        }
        std::assert_eq!(
            parse_locator("quic/127.0.0.1:7447"),
            Ok(Locator::quic(
                SocketAddr::from(([127, 0, 0, 1], 7447)),
                QuicStreams::DEFAULT
            )),
            "CONTROL: the streamed link"
        );
    }

    /// A build without QUIC links carries no `quic/` scheme. Turned red by a `quic` reader that
    /// escapes its feature.
    #[cfg(not(feature = "quic"))]
    #[test]
    fn a_build_without_quic_links_refuses_the_scheme() {
        std::assert_eq!(
            parse_locator("quic/127.0.0.1:7447"),
            Err(DialRefused::Unsupported)
        );
    }

    /// A build without WebSocket links carries no `ws/` scheme: the text is refused as one it
    /// does not carry, not read as another. Turned red by a `ws` reader that escapes its feature.
    #[cfg(not(feature = "ws"))]
    #[test]
    fn a_build_without_ws_links_refuses_the_scheme() {
        std::assert_eq!(
            parse_locator("ws/127.0.0.1:7447"),
            Err(DialRefused::Unsupported)
        );
    }

    /// A serial locator read from its text writes that text back by either writer, to dial and to
    /// listen on, and is no IP locator. Turned red by a reader or a writer of the serial grammar
    /// that drifts from the other, or by a serial text read as another kind.
    #[cfg(feature = "serial")]
    #[test]
    fn a_serial_locator_is_written_as_it_was_read() {
        for text in [
            "serial//dev/ttyUSB0#baudrate=115200",
            "serial/12.13#baudrate=9600",
            "serial//dev/ttyS1#baudrate=9600;exclusive=false;tout=1000;release_on_close=false",
        ] {
            // zenoh-pico's serial link reads the rate alone, so the options are not read back.
            if PairRule::OF_THE_BUILD.is_pico() && text.contains(';') {
                continue;
            }
            let read = parse_locator(text).expect("a dialable serial locator");
            std::assert_eq!(read.text().finish(), Ok(text), "{text}");
            std::assert_eq!(std::format!("{read}"), text);
            std::assert_eq!(read.as_ip(), None, "{text}");
            std::assert_eq!(parse_listen_locator(text), Ok(read), "{text}");
        }
    }

    /// What a serial locator names is read into its parts: the device, the baud rate (upstream's
    /// 9600 when none is written, and written back then) and the options. Turned red by a reader
    /// that loses the default or a key.
    #[cfg(feature = "serial")]
    #[test]
    fn a_serial_locator_is_read_into_its_line_and_rate() {
        use wz_session_core::locator_grammar::SerialOptions;
        let read = parse_locator("serial//dev/ttyACM0").expect("no config");
        let serial = read.as_serial().expect("a serial locator");
        std::assert_eq!(
            serial.line,
            SerialLine::device(SerialPath::new("/dev/ttyACM0").expect("short"))
        );
        std::assert_eq!(serial.baudrate, 9600);
        std::assert_eq!(serial.options, SerialOptions::UPSTREAM);
        std::assert_eq!(
            read.text().finish(),
            Ok("serial//dev/ttyACM0#baudrate=9600")
        );
        let pins = parse_locator("serial/3.4#baudrate=57600;tout=10")
            .ok()
            .and_then(Locator::as_serial);
        // zenoh-pico's serial link reads the rate alone.
        let timeout = if PairRule::OF_THE_BUILD.is_pico() {
            SerialOptions::UPSTREAM.timeout_us
        } else {
            10
        };
        std::assert_eq!(
            pins.map(|serial| (serial.line, serial.baudrate, serial.options.timeout_us)),
            Some((SerialLine::pins(3, 4), 57600, timeout))
        );
    }

    /// A serial text this engine cannot open a line from is refused for good, with the reason:
    /// no line, a number that is no positive `u32`, a path longer than a row names, and a
    /// `?metadata` span upstream does not read as pairs. Turned red by a reader that takes any of
    /// them.
    #[cfg(feature = "serial")]
    #[test]
    fn a_serial_text_that_names_no_line_is_refused() {
        use crate::session_drive::SERIAL_PATH_LEN;
        for (text, why) in [
            ("serial/#baudrate=9600", DialRefused::BadAddress),
            ("serial//dev/ttyUSB0#baudrate=0", DialRefused::BadAddress),
            ("serial//dev/ttyUSB0#baudrate=fast", DialRefused::BadAddress),
            ("serial/0.1#baudrate=9600", DialRefused::BadAddress),
            (
                "serial//dev/ttyUSB0?=x#baudrate=9600",
                DialRefused::BadAddress,
            ),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
        }
        // A word with no `=` is zenoh-pico's refusal of the span, and an empty rate zenoh's.
        std::assert_eq!(
            parse_locator("serial//dev/ttyUSB0#baudrate"),
            Err(DialRefused::BadAddress)
        );
        let longest = std::format!("serial//{}", "a".repeat(SERIAL_PATH_LEN - 1));
        std::assert!(parse_locator(&longest).is_ok(), "{longest}");
        let past = std::format!("serial//{}", "a".repeat(SERIAL_PATH_LEN));
        std::assert_eq!(parse_locator(&past), Err(DialRefused::BadAddress));
    }

    /// A build without serial links refuses a serial text as a scheme it does not carry. Turned
    /// red by a reader that takes it into another kind of locator.
    #[cfg(not(feature = "serial"))]
    #[test]
    fn a_build_without_serial_links_refuses_a_serial_text() {
        std::assert_eq!(
            parse_locator("serial//dev/ttyUSB0#baudrate=115200"),
            Err(DialRefused::Unsupported)
        );
    }

    /// A unixpipe locator read from its text writes that text back, to dial and to listen on, and
    /// is no IP locator. Turned red by a reader or a writer of the unixpipe grammar that drifts
    /// from the other, or by a unixpipe text read as another kind.
    #[cfg(feature = "unixpipe")]
    #[test]
    fn a_unixpipe_locator_is_written_as_it_was_read() {
        for text in [
            "unixpipe//tmp/wz.pipe",
            "unixpipe//tmp/wz.pipe#file_mask=438",
        ] {
            let read = parse_locator(text).expect("a dialable unixpipe locator");
            std::assert_eq!(read.text().finish(), Ok(text), "{text}");
            std::assert_eq!(std::format!("{read}"), text);
            std::assert_eq!(read.as_ip(), None, "{text}");
            std::assert_eq!(parse_listen_locator(text), Ok(read), "{text}");
        }
        let read = parse_locator("unixpipe//tmp/wz.pipe#file_mask=438").ok();
        std::assert_eq!(
            read.and_then(Locator::as_unixpipe),
            Some(UnixpipeLocator {
                path: UnixpipePath::new("/tmp/wz.pipe").expect("short"),
                file_mask: Some(438),
            })
        );
    }

    /// A unixpipe text this engine cannot open a link from is refused for good, with the reason:
    /// no path, a mask that is no decimal `u32`, a path a row cannot name with the suffix of an
    /// end, and a `?metadata` span upstream does not read as pairs. Turned red by a reader that
    /// takes any of them, or by a path bound that leaves no room for the suffix.
    #[cfg(feature = "unixpipe")]
    #[test]
    fn a_unixpipe_text_that_names_no_path_is_refused() {
        use crate::session_drive::UNIXPIPE_PATH_LEN;
        for (text, why) in [
            ("unixpipe/", DialRefused::BadAddress),
            ("unixpipe//tmp/p#file_mask=0o600", DialRefused::BadValue),
            ("unixpipe//tmp/p?=1", DialRefused::BadAddress),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
        }
        let longest = std::format!("unixpipe/{}", "a".repeat(UNIXPIPE_PATH_LEN));
        std::assert!(parse_locator(&longest).is_ok(), "{longest}");
        let past = std::format!("unixpipe/{}", "a".repeat(UNIXPIPE_PATH_LEN + 1));
        std::assert_eq!(parse_locator(&past), Err(DialRefused::BadAddress));
        let end = std::format!("{longest}_downlink4294967295");
        std::assert!(
            end.len() <= wz_session_core::caps::MAX_LOCATOR_LEN,
            "the end of a link over the longest path fits a row"
        );
    }

    /// A unixsock-stream locator read from its text writes that text back, to dial and to listen
    /// on, and is no IP locator. Turned red by a reader that drops the absolute path's own `/`, or
    /// reads the text as another kind.
    #[cfg(feature = "unixsock-stream")]
    #[test]
    fn a_unixsock_locator_is_written_as_it_was_read() {
        for text in ["unixsock-stream//tmp/wz.sock", "unixsock-stream/rel.sock"] {
            let read = parse_locator(text).expect("a dialable unixsock-stream locator");
            std::assert_eq!(read.text().finish(), Ok(text), "{text}");
            std::assert_eq!(read.as_ip(), None, "{text}");
            std::assert_eq!(parse_listen_locator(text), Ok(read), "{text}");
        }
        std::assert_eq!(
            parse_locator("unixsock-stream//tmp/wz.sock")
                .ok()
                .and_then(Locator::as_unixsock_stream),
            Some(UnixsockLocator {
                path: UnixsockPath::new("/tmp/wz.sock").expect("short"),
            })
        );
    }

    /// A unixsock-stream text this engine cannot open a link from is refused for good, with the
    /// reason: no path, or one past what a row names, and a metadata span upstream does not read
    /// as pairs, is a bad address; an empty config part is one no link here reads, and a key no link
    /// here reads is passed over. Turned red by a reader that takes a tail into the path, as
    /// upstream's grammar never does.
    #[cfg(feature = "unixsock-stream")]
    #[test]
    fn a_unixsock_text_that_names_no_path_or_a_tail_is_refused() {
        use crate::session_drive::UNIXSOCK_PATH_LEN;
        for (text, refused) in [
            ("unixsock-stream/", DialRefused::BadAddress),
            ("unixsock-stream//tmp/wz.sock?=1", DialRefused::BadAddress),
            ("unixsock-stream//tmp/wz.sock#", DialRefused::Unsupported),
        ] {
            std::assert_eq!(parse_locator(text), Err(refused), "{text}");
        }
        std::assert_eq!(
            parse_locator("unixsock-stream//tmp/wz.sock#mode=1"),
            parse_locator("unixsock-stream//tmp/wz.sock")
        );
        let longest = std::format!("unixsock-stream/{}", "a".repeat(UNIXSOCK_PATH_LEN));
        std::assert!(parse_locator(&longest).is_ok());
        let past = std::format!("unixsock-stream/{}", "a".repeat(UNIXSOCK_PATH_LEN + 1));
        std::assert_eq!(parse_locator(&past), Err(DialRefused::BadAddress));
    }

    /// A vsock text is read as upstream reads it: numbers, the kernel's names in any case and
    /// `-1` for a wildcard, written back as numbers, to dial and to listen on alike. Turned red by
    /// a reader that takes a name in one case alone, or writes a name where the number goes.
    #[cfg(feature = "vsock")]
    #[test]
    fn a_vsock_text_is_read_with_the_kernels_names_and_written_as_numbers() {
        for (text, written) in [
            ("vsock/3:7447", "vsock/3:7447"),
            ("vsock/VMADDR_CID_LOCAL:7447", "vsock/1:7447"),
            ("vsock/vmaddr_cid_host:1", "vsock/2:1"),
            ("vsock/VMADDR_CID_HYPERVISOR:0", "vsock/0:0"),
            (
                "vsock/VMADDR_CID_ANY:VMADDR_PORT_ANY",
                "vsock/4294967295:4294967295",
            ),
            ("vsock/-1:-1", "vsock/4294967295:4294967295"),
        ] {
            let read = parse_locator(text).expect("a dialable vsock locator");
            std::assert_eq!(read.text().finish(), Ok(written), "{text}");
            std::assert_eq!(read.as_ip(), None, "{text}");
            std::assert_eq!(parse_listen_locator(text), Ok(read), "{text}");
        }
    }

    /// A vsock text this engine opens no link from is refused for good, with the reason: an
    /// address that is not two parts about one `:`, or a part that is neither a number nor a
    /// name, or a metadata span upstream does not read as pairs, is a bad address; an empty config
    /// part one no link here reads, and a key no link here reads is passed over. Turned red by a reader that cuts at the last `:` and takes the
    /// rest as the context.
    #[cfg(feature = "vsock")]
    #[test]
    fn a_vsock_text_of_another_shape_is_refused() {
        for (text, refused) in [
            ("vsock/", DialRefused::BadAddress),
            ("vsock/3", DialRefused::BadAddress),
            ("vsock/3:4:5", DialRefused::BadAddress),
            ("vsock/three:4", DialRefused::BadAddress),
            ("vsock/3:-2", DialRefused::BadAddress),
            ("vsock/3:4294967296", DialRefused::BadAddress),
            ("vsock/3:7447?=1", DialRefused::BadAddress),
            ("vsock/3:7447#", DialRefused::Unsupported),
        ] {
            std::assert_eq!(parse_locator(text), Err(refused), "{text}");
        }
        std::assert_eq!(
            parse_locator("vsock/3:7447#x=1"),
            parse_locator("vsock/3:7447")
        );
    }

    /// A build without vsock links refuses a vsock text as a scheme it does not carry.
    #[cfg(not(feature = "vsock"))]
    #[test]
    fn a_build_without_vsock_links_refuses_a_vsock_text() {
        std::assert_eq!(parse_locator("vsock/3:7447"), Err(DialRefused::Unsupported));
    }

    /// A build without unixsock-stream links refuses a unixsock-stream text as a scheme it does
    /// not carry.
    #[cfg(not(feature = "unixsock-stream"))]
    #[test]
    fn a_build_without_unixsock_links_refuses_a_unixsock_text() {
        std::assert_eq!(
            parse_locator("unixsock-stream//tmp/wz.sock"),
            Err(DialRefused::Unsupported)
        );
    }

    /// A build without unixpipe links refuses a unixpipe text as a scheme it does not carry.
    /// Turned red by a reader that takes it into another kind of locator.
    #[cfg(not(feature = "unixpipe"))]
    #[test]
    fn a_build_without_unixpipe_links_refuses_a_unixpipe_text() {
        std::assert_eq!(
            parse_locator("unixpipe//tmp/wz.pipe"),
            Err(DialRefused::Unsupported)
        );
    }

    /// A `?metadata` key no reader here knows is passed over on every scheme, as upstream's
    /// endpoint carries it and its links read only the keys they know: the text names the locator
    /// the text without the span names, to dial, to dial by its host and to listen on. A config
    /// part no link here reads is refused beside it all the same, a span upstream does not read as
    /// pairs names no endpoint, and a build without the QoS metadata of a link refuses a band or a
    /// class it cannot offer. Turned red by a reader that refuses the unknown key, keeps it in the
    /// address, or drops the config part or the band with it.
    #[cfg(feature = "endpoint-metadata")]
    #[test]
    fn a_metadata_key_no_reader_knows_is_passed_over_on_every_scheme() {
        for (carried, text, without) in [
            (true, "tcp/127.0.0.1:7447?meta=x", "tcp/127.0.0.1:7447"),
            (true, "udp/127.0.0.1:7447?meta=x;b=2", "udp/127.0.0.1:7447"),
            (true, "tls/127.0.0.1:7447?meta", "tls/127.0.0.1:7447"),
            (
                cfg!(feature = "serial"),
                "serial//dev/ttyUSB0?meta=x#baudrate=9600",
                "serial//dev/ttyUSB0#baudrate=9600",
            ),
            (
                cfg!(feature = "unixpipe"),
                "unixpipe//tmp/wz.pipe?meta=x",
                "unixpipe//tmp/wz.pipe",
            ),
            (
                cfg!(feature = "unixsock-stream"),
                "unixsock-stream//tmp/wz.sock?meta=x",
                "unixsock-stream//tmp/wz.sock",
            ),
            (
                cfg!(feature = "vsock"),
                "vsock/3:7447?meta=x",
                "vsock/3:7447",
            ),
            (
                cfg!(feature = "quic"),
                "quic/127.0.0.1:7447?meta=x;multistream=0",
                "quic/127.0.0.1:7447?multistream=0",
            ),
        ] {
            if !carried {
                continue;
            }
            let read = parse_locator(without).expect("the text without its span names a locator");
            std::assert_eq!(parse_locator(text), Ok(read), "{text}");
            std::assert_eq!(
                parse_listen_locator(text),
                parse_listen_locator(without),
                "{text}"
            );
            std::assert_eq!(read_dial_address(text), Ok(DialTarget::At(read)), "{text}");
        }
        std::assert_eq!(
            parse_listen_locator("tcp/0.0.0.0:0?meta=x"),
            Ok(Locator::tcp(SocketAddr::from(([0, 0, 0, 0], 0))))
        );
        std::assert!(read_dial_host("tcp/127.0.0.1:7447?meta=x").is_ok());
        std::assert_eq!(
            dial_host_name("tcp/router.example:7447?meta=x"),
            Some("router.example")
        );
        std::assert_eq!(
            parse_locator("tcp/127.0.0.1:7447?meta=x#other=eth0").map(|_| ()),
            Ok(())
        );
        for (text, why) in [
            ("tcp/127.0.0.1:7447?=x", DialRefused::BadAddress),
            ("tcp/127.0.0.1:7447?meta=x;=y", DialRefused::BadAddress),
            ("tcp/127.0.0.1:7447?;", DialRefused::BadAddress),
        ] {
            std::assert_eq!(parse_locator(text), Err(why), "{text}");
            std::assert_eq!(read_dial_host(text).map(|_| ()), Err(why), "{text}");
        }
        #[cfg(not(feature = "session-extqos"))]
        {
            std::assert_eq!(
                parse_locator("tcp/127.0.0.1:7447?meta=x;prio=1"),
                Err(DialRefused::Unsupported)
            );
            #[cfg(feature = "serial")]
            std::assert_eq!(
                parse_locator("serial//dev/ttyUSB0?rel=1#baudrate=9600"),
                Err(DialRefused::Unsupported)
            );
        }
        #[cfg(feature = "session-extqos")]
        {
            std::assert_eq!(
                parse_locator("tcp/127.0.0.1:7447?meta=x;prio=1"),
                parse_locator("tcp/127.0.0.1:7447")
            );
            #[cfg(feature = "serial")]
            std::assert_eq!(
                parse_locator("serial//dev/ttyUSB0?rel=1#baudrate=9600"),
                parse_locator("serial//dev/ttyUSB0#baudrate=9600")
            );
        }
    }

    /// A build that reads no metadata span refuses, by zenoh's rule, an endpoint that states one, in
    /// every reader and beside a config part this build does read, rather than opening a link that
    /// drops it; by zenoh-pico's it reads the span with no key, as pico does. Turned red by a reader
    /// of zenoh's rule that passes the span over, or takes the config part and drops the span.
    #[cfg(not(feature = "endpoint-metadata"))]
    #[test]
    fn a_build_without_endpoint_metadata_refuses_an_endpoint_that_states_it() {
        for text in [
            "tcp/127.0.0.1:7447?meta=x",
            "udp/127.0.0.1:7447?rel=0",
            "tcp/127.0.0.1:7447?meta=x#so_rcvbuf=4096",
        ] {
            std::assert_eq!(
                parse_locator(text).map(|_| ()),
                answered(text, ()),
                "{text}"
            );
            std::assert_eq!(
                read_dial_host(text).map(|_| ()),
                answered(text, ()),
                "{text}"
            );
        }
        std::assert_eq!(
            parse_listen_locator("tcp/0.0.0.0:0?meta=x").map(|_| ()),
            answered("tcp/0.0.0.0:0?meta=x", ())
        );
    }

    /// The keys a reader takes: the QoS band and class on every link, and how a QUIC link carries
    /// its frames on that link alone, so the same key beside another scheme is passed over. Turned
    /// red by a reader that tells a key some link reads as passed over, or takes a QUIC key on
    /// another link.
    #[cfg(feature = "endpoint-metadata")]
    #[test]
    fn a_key_a_link_reads_itself_is_known_to_its_kind_alone() {
        for reader in [MetadataReader::Link, MetadataReader::Udp] {
            for (key, taker) in [
                ("prio", KeyTaker::Transport),
                ("rel", KeyTaker::Transport),
                ("meta", KeyTaker::None),
                ("multistream", KeyTaker::None),
            ] {
                std::assert_eq!(reader.taker(key), taker, "{reader:?} {key}");
            }
        }
        #[cfg(feature = "quic")]
        for (key, taker) in [
            ("prio", KeyTaker::Transport),
            ("rel", KeyTaker::Link),
            ("multistream", KeyTaker::Link),
            ("mixed_rel", KeyTaker::Link),
            ("meta", KeyTaker::None),
        ] {
            std::assert_eq!(MetadataReader::Quic.taker(key), taker, "{key}");
        }
    }

    /// A key passed over is told once for the process: once any reading has told one, a later one
    /// is passed over untold, however many dials read their text again. Turned red by a reader
    /// that tells each key it passes over, which a redial would repeat at each attempt.
    #[cfg(feature = "endpoint-metadata")]
    #[test]
    fn a_passed_over_key_is_told_once_for_the_process() {
        let _ = tell_passed_over("meta");
        std::assert!(!tell_passed_over("meta"));
        std::assert!(!tell_passed_over("another"));
        std::assert_eq!(
            parse_locator("tcp/127.0.0.1:7447?meta=x"),
            parse_locator("tcp/127.0.0.1:7447"),
            "a key told before is passed over all the same"
        );
    }
}
