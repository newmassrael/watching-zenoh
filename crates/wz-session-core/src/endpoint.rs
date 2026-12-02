// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An endpoint's text, `<scheme>/<address>[?<metadata>][#<config>]`, read once into views of it
//! and the tag of its scheme ([`read_endpoint`]): the one reading every reader of an endpoint
//! takes, the cooperative runtime's dial and listen, the scout's group and the pico ABI's reading
//! of a link's keys. zenoh-pico reads an endpoint the same way, once, into the value its links read
//! their fields from (`vendor/zenoh-pico/src/link/endpoint.c` @
//! `z_result_t _z_endpoint_from_string(`).

use crate::address_text::read_port;
use crate::locator_grammar::{split_once_byte, split_tail};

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
    /// `quic/`.
    Quic,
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

impl Scheme {
    /// Every scheme a link is named by, in no order a reader depends on: the table
    /// [`Self::named`] reads a name by, so a name and its tag are one fact.
    pub const NAMED: [Scheme; 10] = [
        Scheme::Tcp,
        Scheme::Udp,
        Scheme::Tls,
        Scheme::Quic,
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
            Scheme::Quic => "quic",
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
            .into_iter()
            .find(|scheme| scheme.as_str() == name)
            .unwrap_or(Scheme::Other)
    }

    /// The config keys zenoh-pico's link of the scheme reads, in the order its mapping lists them:
    /// TCP's (`vendor/zenoh-pico/include/zenoh-pico/link/config/tcp.h` @
    /// `#define TCP_CONFIG_MAPPING_BUILD`), UDP's, unicast and group alike
    /// (`vendor/zenoh-pico/include/zenoh-pico/link/config/udp.h` @ `#define UDP_CONFIG_MAPPING_BUILD`),
    /// and the raweth link's (`vendor/zenoh-pico/src/transport/raweth/link.c` @
    /// `#define RAWETH_CONFIG_MAPPING_BUILD`). `None` for a scheme whose config the pico preset
    /// does not read, which a reader of it keeps as it was written.
    pub const fn pico_config_keys(self) -> Option<&'static [&'static str]> {
        match self {
            Scheme::Tcp => Some(&["tout"]),
            Scheme::Udp => Some(&["iface", "tout", "join"]),
            Scheme::Reth => Some(&["iface", "ethtype", "mapping", "whitelist"]),
            Scheme::Unnamed
            | Scheme::Other
            | Scheme::Tls
            | Scheme::Quic
            | Scheme::Ws
            | Scheme::Serial
            | Scheme::Unixpipe
            | Scheme::UnixsockStream
            | Scheme::Vsock => None,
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

#[cfg(test)]
mod tests {
    use super::{read_endpoint, EndpointView, Scheme};
    use crate::locator_grammar::split_locator_parts;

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
        for other in ["quicx", "TCP", "tc", "udp ", "quic-datagram", "unixsock"] {
            assert_eq!(Scheme::named(other), Scheme::Other, "{other}");
        }
        // Every tag but the two no name stands for is in the table.
        for scheme in [
            Scheme::Tcp,
            Scheme::Udp,
            Scheme::Tls,
            Scheme::Quic,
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

    /// The config keys of zenoh-pico's links are listed for the three schemes whose links read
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
        for scheme in Scheme::NAMED
            .into_iter()
            .chain([Scheme::Unnamed, Scheme::Other])
            .filter(|scheme| !matches!(scheme, Scheme::Tcp | Scheme::Udp | Scheme::Reth))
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
}
