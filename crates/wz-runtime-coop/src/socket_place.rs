// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where an endpoint's `#config` places the socket of its link, and how it marks the link's
//! packets: `iface`, `bind` and `dscp`, read as upstream's links read them.
//!
//! Upstream's links read the three keys each its own way, and a session sees the differences:
//!
//! | link | side | `iface` beside `bind` | `bind` | `dscp` |
//! |---|---|---|---|---|
//! | tcp | dial | refused | the first address it resolves to that is no group's; none leaves the socket unbound | set |
//! | tcp | listen | taken | resolved, and not bound | set |
//! | tls | dial | refused | the first address it resolves to | set |
//! | tls | listen | taken | resolved, and not bound | set |
//! | udp | dial | refused | the first address it resolves to | set |
//! | udp | listen | taken | not read | set |
//! | quic | dial | refused | the first address it resolves to | set |
//! | quic | listen | refused | resolved, and not bound | set |
//!
//! Tcp drops a group's address (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @
//! `bind_socket = get_tcp_addrs(Address::from(bind_socket_str)).await?.next();`) and refuses the
//! pair at its dial alone (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @
//! `if let (Some(_), Some(_)) = (config.get(BIND_INTERFACE), config.get(BIND_SOCKET)) {`), where a
//! QUIC link refuses it at both ends (`io/zenoh-link-commons/src/quic/socket.rs` @
//! `pub async fn new(epconf: &Config<'a>) -> ZResult<Self> {`). No other link reads the keys, and an
//! endpoint of one that states them is refused by the reader of its text (`crate::locator_text`).
//!
//! [`SocketPlace`] is what a dial or a listener of a platform's sockets asks of an endpoint before
//! it binds, one type in every build: a build that places no socket (`link-socket-place` off)
//! reads nothing into it, and what a platform does with a place falls out of its image.

use core::net::SocketAddr;

use wz_session_core::transport_refusal::LinkOpenError;

use crate::locator_text::NamedHost;

/// How a platform answers a host name with the addresses it stands for, each at its port, written
/// to the front of the room, and how many (`crate::udp_link::DatagramSocket::resolve`).
pub type Resolver = fn(&NamedHost<'_>, &mut [SocketAddr]) -> usize;

/// Where one endpoint places its link's socket (see the module).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocketPlace<'a> {
    #[cfg(feature = "link-socket-place")]
    iface: Option<&'a str>,
    #[cfg(feature = "link-socket-place")]
    local: Option<SocketAddr>,
    #[cfg(feature = "link-socket-place")]
    mark: Option<u32>,
    #[cfg(not(feature = "link-socket-place"))]
    nothing: core::marker::PhantomData<&'a str>,
}

impl<'a> SocketPlace<'a> {
    /// The place of an endpoint that states none: the stack picks the device and the address, and
    /// the packets carry no mark.
    pub const NONE: Self = Self {
        #[cfg(feature = "link-socket-place")]
        iface: None,
        #[cfg(feature = "link-socket-place")]
        local: None,
        #[cfg(feature = "link-socket-place")]
        mark: None,
        #[cfg(not(feature = "link-socket-place"))]
        nothing: core::marker::PhantomData,
    };

    /// The NIC the socket is bound to, by its name.
    #[inline]
    pub fn iface(&self) -> Option<&'a str> {
        #[cfg(feature = "link-socket-place")]
        return self.iface;
        #[cfg(not(feature = "link-socket-place"))]
        None
    }

    /// The address a dial's socket is bound to before it connects; none of a listener's.
    #[inline]
    pub fn local(&self) -> Option<SocketAddr> {
        #[cfg(feature = "link-socket-place")]
        return self.local;
        #[cfg(not(feature = "link-socket-place"))]
        None
    }

    /// The traffic class the socket's packets carry, as written: the whole octet of `IP_TOS` or
    /// `IPV6_TCLASS`, not shifted into its upper six bits, as upstream writes it
    /// (`io/zenoh-link-commons/src/dscp.rs` @ `SocketAddr::V4(_) => socket.into().set_tos(dscp)?,`).
    #[inline]
    pub fn mark(&self) -> Option<u32> {
        #[cfg(feature = "link-socket-place")]
        return self.mark;
        #[cfg(not(feature = "link-socket-place"))]
        None
    }

    /// The place `endpoint` states for the socket of a dial to `to`, a name it binds by answered
    /// by `resolve`. Refused where it states what no try of it can bind: a NIC and an address both,
    /// a value that names no address or no mark, or an address of the other family than `to`'s
    /// ([`LinkOpenError::Unsupported`]); and where its name stands for no address now
    /// ([`LinkOpenError::Refused`]), which a later try may find.
    #[cfg(feature = "link-socket-place")]
    pub fn dialled(
        endpoint: &'a str,
        to: SocketAddr,
        resolve: Resolver,
    ) -> Result<Self, LinkOpenError> {
        let place = Self::read(endpoint, Side::Dial, resolve)?;
        match place.local {
            Some(local) if local.is_ipv4() != to.is_ipv4() => Err(LinkOpenError::Unsupported),
            _ => Ok(place),
        }
    }

    /// See the form of this function with `link-socket-place`: a build that places no socket reads
    /// nothing of the endpoint.
    #[cfg(not(feature = "link-socket-place"))]
    #[inline(always)]
    pub fn dialled(
        endpoint: &'a str,
        to: SocketAddr,
        resolve: Resolver,
    ) -> Result<Self, LinkOpenError> {
        let _ = (endpoint, to, resolve);
        Ok(Self::NONE)
    }

    /// The place `endpoint` states for the socket of a port listened on: its NIC and its mark. An
    /// address it states is resolved where the link's listener resolves it, and binds nothing; the
    /// refusals are [`Self::dialled`]'s.
    #[cfg(feature = "link-socket-place")]
    pub fn listened(endpoint: &'a str, resolve: Resolver) -> Result<Self, LinkOpenError> {
        Self::read(endpoint, Side::Listen, resolve)
    }

    /// See the form of this function with `link-socket-place`.
    #[cfg(not(feature = "link-socket-place"))]
    #[inline(always)]
    pub fn listened(endpoint: &'a str, resolve: Resolver) -> Result<Self, LinkOpenError> {
        let _ = (endpoint, resolve);
        Ok(Self::NONE)
    }

    #[cfg(feature = "link-socket-place")]
    fn read(endpoint: &'a str, side: Side, resolve: Resolver) -> Result<Self, LinkOpenError> {
        use wz_session_core::endpoint::Scheme;
        use wz_session_core::locator_grammar::parse_dscp_value;

        let words = crate::locator_text::place_words(endpoint);
        let dials = side == Side::Dial;
        // A QUIC link has a scheme of its own per carriage; every other link that reads the keys has
        // one.
        let quic = !matches!(words.scheme, Scheme::Tcp | Scheme::Tls | Scheme::Udp);
        let mark = words
            .dscp
            .map(|written| parse_dscp_value(written).ok_or(LinkOpenError::Unsupported))
            .transpose()?;
        let local = match words.bind {
            None => None,
            Some(_) if words.iface.is_some() && (dials || quic) => {
                return Err(LinkOpenError::Unsupported)
            }
            Some(_) if words.scheme == Scheme::Udp && !dials => None,
            Some(written) => {
                let found = address_of(written, words.scheme == Scheme::Tcp, resolve)?;
                found.filter(|_| dials)
            }
        };
        Ok(Self {
            iface: words.iface,
            local,
            mark,
        })
    }
}

/// Which end of a link a socket is placed for.
#[cfg(feature = "link-socket-place")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// A socket that connects to a peer.
    Dial,
    /// A socket that accepts peers.
    Listen,
}

/// How many of the addresses a name stands for are looked at for the one a socket is bound to: as
/// many as a dial of a name keeps (`crate::dial`).
#[cfg(feature = "link-socket-place")]
const ADDRESSES: usize = 4;

/// The address `written` names, `<host>:<port>`: the first the resolver answers, and with
/// `past_groups` the first that is no group's, `None` where each is one.
#[cfg(feature = "link-socket-place")]
fn address_of(
    written: &str,
    past_groups: bool,
    resolve: Resolver,
) -> Result<Option<SocketAddr>, LinkOpenError> {
    use core::net::Ipv4Addr;

    let mut room = [SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)); ADDRESSES];
    // An address is read without the resolver, so a stack that has none binds one all the same.
    let count = match wz_session_core::address_text::read_socket_addr(written.as_bytes()) {
        Some(at) => {
            room = [at; ADDRESSES];
            1
        }
        None => {
            let name =
                crate::locator_text::address_host(written).ok_or(LinkOpenError::Unsupported)?;
            resolve(&name, &mut room)
        }
    };
    let mut found = room.iter().take(count).copied().peekable();
    if found.peek().is_none() {
        return Err(LinkOpenError::Refused);
    }
    Ok(found.find(|at| !(past_groups && at.ip().is_multicast())))
}

/// Tell the process's diagnostics that a socket's packets go unmarked, on a platform whose sockets
/// of the family (`ipv4`, or IPv6) have no option for the mark, as upstream warns and goes on
/// (`io/zenoh-link-commons/src/dscp.rs` @ `"IPv6 DSCP is unsupported on platform {}",`).
pub fn tell_unmarked(ipv4: bool) {
    wz_session_core::diag_warn!(
        "{} DSCP is unsupported on this platform, the packets go unmarked",
        if ipv4 { "IPv4" } else { "IPv6" }
    );
}

/// Tell the process's diagnostics that a socket is bound to no NIC, on a platform that binds none
/// to one, as upstream warns and goes on (`commons/zenoh-util/src/net/mod.rs` @
/// `pub fn set_bind_to_device_tcp_socket(socket: &TcpSocket, iface: &str) -> ZResult<()> {`).
pub fn tell_unbound(iface: &str) {
    wz_session_core::diag_warn!(
        "a socket is bound to no interface on this platform, so `{iface}` places none"
    );
}

#[cfg(all(test, feature = "link-socket-place"))]
mod tests {
    extern crate std;

    use super::*;

    const V4: ([u8; 4], u16) = ([10, 0, 0, 1], 7447);

    /// A resolver of the names below: a group before an address, groups alone, and an IPv6 address.
    fn resolve(name: &NamedHost<'_>, found: &mut [SocketAddr]) -> usize {
        let group = SocketAddr::from(([239, 1, 1, 1], name.port()));
        let host = SocketAddr::from(([10, 0, 0, 9], name.port()));
        let v6 = SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], name.port()));
        let answers: &[SocketAddr] = match name.host() {
            "mixed" => &[group, host],
            "groups" => &[group],
            "six" => &[v6],
            _ => &[],
        };
        found[..answers.len()].copy_from_slice(answers);
        answers.len()
    }

    fn dialled(endpoint: &str) -> Result<SocketPlace<'_>, LinkOpenError> {
        SocketPlace::dialled(endpoint, SocketAddr::from(V4), resolve)
    }

    fn listened(endpoint: &str) -> Result<SocketPlace<'_>, LinkOpenError> {
        SocketPlace::listened(endpoint, resolve)
    }

    /// The schemes whose links read the three keys in this build.
    const SCHEMES: &[&str] = &[
        "tcp",
        "tls",
        "udp",
        #[cfg(feature = "quic")]
        "quic",
    ];

    /// Each scheme's dial and listener read the NIC and the mark as written, and an endpoint that
    /// states none, or of a scheme whose link reads none, has no place. Turned red by a scheme left
    /// out of `place_words`, or a mark shifted into a class's upper bits.
    #[test]
    fn a_nic_and_a_mark_are_read_at_both_ends() {
        for scheme in SCHEMES {
            let text = std::format!("{scheme}/10.0.0.1:7447#iface=eth0;dscp=0x10|0B1000");
            for place in [dialled(&text), listened(&text)] {
                let place = place.expect("a place");
                assert_eq!(place.iface(), Some("eth0"), "{text}");
                assert_eq!(place.mark(), Some(0x18), "{text}");
                assert_eq!(place.local(), None, "{text}");
            }
            let plain = std::format!("{scheme}/10.0.0.1:7447");
            assert_eq!(dialled(&plain), Ok(SocketPlace::NONE), "{plain}");
            assert_eq!(listened(&plain), Ok(SocketPlace::NONE), "{plain}");
        }
        for other in ["", "ws/10.0.0.1:7447#dscp=8", "serial//dev/tty#iface=a"] {
            assert_eq!(dialled(other), Ok(SocketPlace::NONE), "{other}");
        }
    }

    /// A dial is bound to the address its endpoint names: one written, or the first its name
    /// resolves to, which a `tcp/` dial takes past a group's and leaves unbound where every one is a
    /// group's. Turned red by a scheme that filters as another does.
    #[test]
    fn a_dial_is_bound_where_its_name_resolves_first() {
        let host = |port| Some(SocketAddr::from(([10, 0, 0, 9], port)));
        let group = Some(SocketAddr::from(([239, 1, 1, 1], 5)));
        for scheme in SCHEMES {
            let local = |bind: &str| {
                let text = std::format!("{scheme}/10.0.0.1:7447#bind={bind}");
                dialled(&text).expect("a place").local()
            };
            let tcp = *scheme == "tcp";
            assert_eq!(local("10.0.0.9:0"), host(0), "{scheme}");
            assert_eq!(local("mixed:5"), if tcp { host(5) } else { group });
            assert_eq!(local("groups:5"), if tcp { None } else { group });
            assert_eq!(local("239.1.1.1:5"), if tcp { None } else { group });
        }
    }

    /// A dial refuses for good a NIC beside an address, an address of the other family than its
    /// peer's and a text that names none, and a name that stands for none until it stands for one.
    /// A listener refuses the pair on `quic/` alone and binds to no address its endpoint names; a
    /// `udp/` one does not read it. Turned red by any refusal moved to the other end or to the
    /// other schemes.
    #[test]
    fn what_no_socket_can_be_bound_to_is_refused_as_each_link_refuses_it() {
        for scheme in SCHEMES {
            let at = |config: &str| std::format!("{scheme}/10.0.0.1:7447#{config}");
            for config in [
                "iface=eth0;bind=10.0.0.9:0",
                "bind=[::1]:0",
                "bind=six:0",
                "bind=10.0.0.9",
                "bind=",
                "dscp=high",
            ] {
                let text = at(config);
                assert_eq!(dialled(&text), Err(LinkOpenError::Unsupported), "{text}");
            }
            assert_eq!(dialled(&at("bind=nobody:0")), Err(LinkOpenError::Refused));

            let pair = at("iface=eth0;bind=10.0.0.9:0");
            let held = listened(&pair).map(|place| (place.iface(), place.local()));
            if *scheme == "quic" {
                assert_eq!(held, Err(LinkOpenError::Unsupported), "{pair}");
            } else {
                assert_eq!(held, Ok((Some("eth0"), None)), "{pair}");
            }
            let nobody = at("bind=nobody:0");
            let unread = listened(&nobody);
            if *scheme == "udp" {
                assert_eq!(unread, Ok(SocketPlace::NONE), "{nobody}");
            } else {
                assert_eq!(unread, Err(LinkOpenError::Refused), "{nobody}");
            }
            let other = at("bind=[::1]:0");
            assert_eq!(listened(&other), Ok(SocketPlace::NONE), "{other}");
        }
    }
}

#[cfg(all(test, not(feature = "link-socket-place")))]
mod unplaced_tests {
    use super::*;

    /// A build that places no socket reads nothing of an endpoint, and a place takes no memory of
    /// it. Turned red by a member, or a reading, outside the feature.
    #[test]
    fn a_build_that_places_no_socket_reads_no_place() {
        let resolve: Resolver = |_, _| unreachable!("nothing is resolved");
        let endpoint = "udp/10.0.0.1:7447#iface=lo;bind=host:0;dscp=x";
        let to = SocketAddr::from(([10, 0, 0, 1], 7447));
        let place = SocketPlace::dialled(endpoint, to, resolve);
        assert_eq!(place, Ok(SocketPlace::NONE));
        assert_eq!(SocketPlace::listened(endpoint, resolve), place);
        assert_eq!(core::mem::size_of::<SocketPlace<'_>>(), 0);
        assert_eq!(
            place.map(|place| (place.iface(), place.local(), place.mark())),
            Ok((None, None, None))
        );
    }
}
