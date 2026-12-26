// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A test link's place in one test environment, as the environment's PIXIT states it
//! (`conformance/suite/pixit.toml`).
//!
//! A locator is read the way a zenoh locator is written, `tcp/<address>:<port>`, with an IPv4
//! address, or an IPv6 address in brackets whose scope id, for a link-local address, is the
//! interface's index after `%` (`tcp/[fe80::1%2]:7447`). Only the numeric forms are read, so
//! the same text names the same end on every host: a host name, an interface name in place of a
//! scope id, and a locator's metadata or configuration are refused.
//!
//! The lower tester binds its end of a link it accepts to the address of `X-LT-LOCATORS`, and
//! dials the address of `X-IUT-LOCATORS` from the source address it is given, if any, which
//! chooses the route. `X-TEST-LINK-INTERFACE` names the implementation's interface: the lower
//! tester binds nothing to it and carries it as the link's label to a tap ([`crate::tap`]).
//!
//! The locator of a multicast group, `X-GROUP-LOCATOR`, is `udp/<address>:<port>`. It is the text
//! the implementation is handed too, so what follows its address, the metadata (`?`) and the
//! configuration (`#`), is the implementation's: the lower tester takes its own interface from
//! `X-LT-GROUP-INTERFACE`.

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::str::FromStr;

/// The PIXIT item of the lower tester's locator.
pub const LT_LOCATORS: &str = "X-LT-LOCATORS";
/// The PIXIT item of the implementation's locator.
pub const IUT_LOCATORS: &str = "X-IUT-LOCATORS";
/// The PIXIT item of the locator of the multicast group both ends join.
pub const GROUP_LOCATOR: &str = "X-GROUP-LOCATOR";
/// The PIXIT item of the lower tester's interface to the multicast group.
pub const GROUP_INTERFACE: &str = "X-LT-GROUP-INTERFACE";
/// The PIXIT item of the implementation's interface on the test link.
pub const TEST_LINK_INTERFACE: &str = "X-TEST-LINK-INTERFACE";

/// Which end of a link a lower tester component takes (`end` in `configurations.toml`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentEnd {
    /// The implementation dials the lower tester (`accepts`).
    Accepts,
    /// The implementation dials the lower tester, on a link that little fills (`accepts-narrow`).
    AcceptsNarrow,
    /// The lower tester dials the implementation (`dials`).
    Dials,
    /// The lower tester and the implementation are members of one multicast group (`group`).
    Group,
}

impl FromStr for ComponentEnd {
    type Err = String;

    /// Refused: any other word.
    fn from_str(end: &str) -> Result<Self, String> {
        match end {
            "accepts" => Ok(ComponentEnd::Accepts),
            "accepts-narrow" => Ok(ComponentEnd::AcceptsNarrow),
            "dials" => Ok(ComponentEnd::Dials),
            "group" => Ok(ComponentEnd::Group),
            other => Err(format!(
                "{other:?} is no end of a lower tester component: accepts, accepts-narrow, dials or \
                 group"
            )),
        }
    }
}

/// How a multicast link names the interface it sends on and joins its group on: by the
/// interface's index or by one of its addresses, the forms every host's sockets take
/// (`IP_MULTICAST_IF`, `IPV6_MULTICAST_IF`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterfaceRef {
    /// The interface's index, never 0.
    Index(u32),
    /// One of the interface's addresses.
    Address(IpAddr),
}

impl FromStr for InterfaceRef {
    type Err = String;

    /// Refused: index 0, which names no interface, and an interface's name.
    fn from_str(text: &str) -> Result<Self, String> {
        if let Ok(index) = text.parse::<u32>() {
            return match index {
                0 => Err("interface index 0 names no interface".to_string()),
                index => Ok(InterfaceRef::Index(index)),
            };
        }
        text.parse::<IpAddr>()
            .map(InterfaceRef::Address)
            .map_err(|_| {
                format!("{text:?} is neither an interface's index nor one of its addresses")
            })
    }
}

/// A multicast group, and the interface the lower tester sends to it and joins it on, in the form
/// the sockets of the group's family take it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// An IPv4 group, on the interface that has the address.
    V4 {
        /// The group's address and port.
        group: SocketAddrV4,
        /// One of the interface's addresses.
        interface: Ipv4Addr,
    },
    /// An IPv6 group, on the interface of the index.
    V6 {
        /// The group's address and port.
        group: SocketAddrV6,
        /// The interface's index.
        interface: u32,
    },
}

impl Group {
    /// The group at `group`, joined on `interface`.
    ///
    /// Refused: an interface in the form of the other family.
    pub fn on(group: SocketAddr, interface: InterfaceRef) -> Result<Self, String> {
        match (group, interface) {
            (SocketAddr::V4(group), InterfaceRef::Address(IpAddr::V4(interface))) => {
                Ok(Group::V4 { group, interface })
            }
            (SocketAddr::V6(group), InterfaceRef::Index(interface)) => {
                Ok(Group::V6 { group, interface })
            }
            (SocketAddr::V4(_), _) => {
                Err("an IPv4 group is joined on one of the interface's IPv4 addresses".to_string())
            }
            (SocketAddr::V6(_), _) => {
                Err("an IPv6 group is joined on the interface's index".to_string())
            }
        }
    }

    /// The group's address and port.
    pub fn address(&self) -> SocketAddr {
        match self {
            Group::V4 { group, .. } => SocketAddr::V4(*group),
            Group::V6 { group, .. } => SocketAddr::V6(*group),
        }
    }
}

/// What one test environment's PIXIT states about a test link.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestLinkPixit {
    /// The lower tester's locator (`X-LT-LOCATORS`): the address a link it accepts is bound to.
    pub lt_locator: Option<String>,
    /// The implementation's locator (`X-IUT-LOCATORS`): the address a link the lower tester
    /// dials goes to.
    pub iut_locator: Option<String>,
    /// The implementation's interface (`X-TEST-LINK-INTERFACE`), a label for a tap.
    pub interface: Option<String>,
    /// The address a link the lower tester dials leaves from; none leaves the choice to the host.
    pub source: Option<SocketAddr>,
    /// The locator of the multicast group both ends join (`X-GROUP-LOCATOR`).
    pub group_locator: Option<String>,
    /// The interface the lower tester sends to the group and joins it on
    /// (`X-LT-GROUP-INTERFACE`), in a form [`InterfaceRef`] reads.
    pub group_interface: Option<String>,
}

impl TestLinkPixit {
    /// The items of `pixit`, by PIXIT item id, that place a test link. An item stated empty is
    /// not stated, as the abstract test suite's module parameters default to the empty text.
    pub fn from_items(pixit: &BTreeMap<String, String>) -> Self {
        let item = |id: &str| pixit.get(id).filter(|value| !value.is_empty()).cloned();
        TestLinkPixit {
            lt_locator: item(LT_LOCATORS),
            iut_locator: item(IUT_LOCATORS),
            interface: item(TEST_LINK_INTERFACE),
            source: None,
            group_locator: item(GROUP_LOCATOR),
            group_interface: item(GROUP_INTERFACE),
        }
    }

    /// The address the lower tester's end of the link is at: the lower tester's locator for a
    /// link it accepts, the implementation's for one it dials, the group's for one that is a
    /// member's.
    ///
    /// Refused: the locator the end needs not stated, and a locator [`tcp_address`], or
    /// [`group_address`] for the group's, refuses.
    pub fn address(&self, end: ComponentEnd) -> io::Result<SocketAddr> {
        match end {
            ComponentEnd::Accepts | ComponentEnd::AcceptsNarrow => {
                tcp_address(stated(LT_LOCATORS, &self.lt_locator)?)
            }
            ComponentEnd::Dials => tcp_address(stated(IUT_LOCATORS, &self.iut_locator)?),
            ComponentEnd::Group => group_address(stated(GROUP_LOCATOR, &self.group_locator)?),
        }
    }

    /// The multicast group, and the interface the lower tester joins it on.
    ///
    /// Refused: what [`Self::address`] refuses of the group, and an interface not stated, not
    /// read ([`InterfaceRef`]) or not in the form of the group's family ([`Group::on`]).
    pub fn group(&self) -> io::Result<Group> {
        let group = self.address(ComponentEnd::Group)?;
        let interface = stated(GROUP_INTERFACE, &self.group_interface)?;
        interface
            .parse::<InterfaceRef>()
            .and_then(|interface| Group::on(group, interface))
            .map_err(|why| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{GROUP_INTERFACE} {interface:?}: {why}"),
                )
            })
    }
}

/// The `value` of the PIXIT item `id`.
fn stated<'a>(id: &str, value: &'a Option<String>) -> io::Result<&'a str> {
    value.as_deref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("the test environment states no {id}"),
        )
    })
}

/// A refusal of `locator` for `why`.
fn refused(locator: &str, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("locator {locator:?}: {why}"),
    )
}

/// The protocol of `locator`, and what follows it.
fn parts(locator: &str) -> io::Result<(&str, &str)> {
    locator
        .split_once('/')
        .ok_or_else(|| refused(locator, "is not <protocol>/<address>"))
}

/// The address of the locator `tcp/<address>:<port>`.
///
/// Refused: another protocol, a locator with metadata (`?`) or configuration (`#`), a host
/// name, a scope id that is not a number, and a missing or malformed port.
pub fn tcp_address(locator: &str) -> io::Result<SocketAddr> {
    let (protocol, address) = parts(locator)?;
    if protocol != "tcp" {
        return Err(refused(
            locator,
            &format!("the lower tester's stream link is tcp, not {protocol}"),
        ));
    }
    if address.contains(['?', '#']) {
        return Err(refused(
            locator,
            "the lower tester reads no metadata or configuration of a locator",
        ));
    }
    numeric(locator, address)
}

/// The address of the multicast group the locator `udp/<address>:<port>` names. What follows it,
/// metadata (`?`) or configuration (`#`), is for the implementation and is not read.
///
/// Refused: another protocol, an address that is no group's, the port 0, and what
/// [`tcp_address`] refuses of an address.
pub fn group_address(locator: &str) -> io::Result<SocketAddr> {
    let (protocol, address) = parts(locator)?;
    if protocol != "udp" {
        return Err(refused(
            locator,
            &format!("the lower tester's group link is udp, not {protocol}"),
        ));
    }
    let end = address.find(['?', '#']).unwrap_or(address.len());
    let group = numeric(locator, &address[..end])?;
    if !group.ip().is_multicast() {
        return Err(refused(locator, "names no multicast group"));
    }
    if group.port() == 0 {
        return Err(refused(locator, "port 0 is no port of a group"));
    }
    Ok(group)
}

/// The address and the port `address` writes in numbers, of the locator `locator`.
fn numeric(locator: &str, address: &str) -> io::Result<SocketAddr> {
    let refused = |why: &str| refused(locator, why);
    if let Some(bracketed) = address.strip_prefix('[') {
        let (host, port) = bracketed
            .split_once("]:")
            .ok_or_else(|| refused("an IPv6 address is written [<address>]:<port>"))?;
        let (ip, scope) = match host.split_once('%') {
            Some((ip, scope)) => {
                let scope = scope
                    .parse::<u32>()
                    .map_err(|_| refused("a scope id is the interface's index, a number"))?;
                (ip, scope)
            }
            None => (host, 0),
        };
        let ip = ip
            .parse::<Ipv6Addr>()
            .map_err(|_| refused("names no IPv6 address"))?;
        let port = port.parse::<u16>().map_err(|_| refused("names no port"))?;
        return Ok(SocketAddr::V6(SocketAddrV6::new(ip, port, 0, scope)));
    }
    let (host, port) = address
        .rsplit_once(':')
        .ok_or_else(|| refused("names no port"))?;
    let ip = host
        .parse::<Ipv4Addr>()
        .map_err(|_| refused("names no IPv4 address, and a host name is not resolved"))?;
    let port = port.parse::<u16>().map_err(|_| refused("names no port"))?;
    Ok(SocketAddr::from((ip, port)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(locator: &str) -> String {
        tcp_address(locator).expect_err("refused").to_string()
    }

    #[test]
    fn a_tcp_locator_is_its_address() {
        assert_eq!(
            tcp_address("tcp/127.0.0.1:7447").unwrap(),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 7447))
        );
        assert_eq!(
            tcp_address("tcp/[::1]:7448").unwrap(),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 7448))
        );
    }

    #[test]
    fn a_link_local_locator_keeps_its_scope_id() {
        let address = tcp_address("tcp/[fe80::1%3]:7447").unwrap();
        let SocketAddr::V6(v6) = address else {
            panic!("{address} is no IPv6 address");
        };
        assert_eq!(*v6.ip(), "fe80::1".parse::<Ipv6Addr>().unwrap());
        assert_eq!((v6.port(), v6.scope_id()), (7447, 3));
    }

    #[test]
    fn a_locator_the_lower_tester_cannot_place_is_refused() {
        assert_eq!(
            refusal("udp/127.0.0.1:7447"),
            "locator \"udp/127.0.0.1:7447\": the lower tester's stream link is tcp, not udp"
        );
        for locator in ["tcp/127.0.0.1:7447#iface=eth0", "tcp/127.0.0.1:7447?prio=1"] {
            assert!(
                refusal(locator).ends_with("reads no metadata or configuration of a locator"),
                "{locator}"
            );
        }
        assert!(refusal("tcp/localhost:7447").ends_with("a host name is not resolved"));
        assert!(refusal("tcp/[fe80::1%eth0]:7447").ends_with("the interface's index, a number"));
        assert!(refusal("tcp/127.0.0.1").ends_with("names no port"));
        assert!(refusal("tcp/127.0.0.1:port").ends_with("names no port"));
        assert!(refusal("tcp/[::1]7447").ends_with("is written [<address>]:<port>"));
        assert!(refusal("127.0.0.1:7447").ends_with("is not <protocol>/<address>"));
    }

    #[test]
    fn a_component_end_is_read_from_its_word() {
        assert_eq!("accepts".parse(), Ok(ComponentEnd::Accepts));
        assert_eq!("accepts-narrow".parse(), Ok(ComponentEnd::AcceptsNarrow));
        assert_eq!("dials".parse(), Ok(ComponentEnd::Dials));
        assert_eq!("group".parse(), Ok(ComponentEnd::Group));
        assert!("listens".parse::<ComponentEnd>().is_err());
    }

    #[test]
    fn a_multicast_interface_is_an_index_or_an_address() {
        assert_eq!("2".parse(), Ok(InterfaceRef::Index(2)));
        assert_eq!(
            "192.0.2.1".parse(),
            Ok(InterfaceRef::Address(IpAddr::from([192, 0, 2, 1])))
        );
        assert_eq!(
            "fe80::1".parse(),
            Ok(InterfaceRef::Address("fe80::1".parse().unwrap()))
        );
        assert!("0".parse::<InterfaceRef>().is_err());
        assert!("eth0".parse::<InterfaceRef>().is_err());
    }

    #[test]
    fn the_pixit_items_place_the_ends_and_an_empty_item_is_not_stated() {
        let items: BTreeMap<String, String> = [
            (LT_LOCATORS, "tcp/127.0.0.1:7447"),
            (IUT_LOCATORS, ""),
            (TEST_LINK_INTERFACE, "eth1"),
            ("X-TEST-METHOD", "coordinated"),
        ]
        .into_iter()
        .map(|(id, value)| (id.to_string(), value.to_string()))
        .collect();
        let pixit = TestLinkPixit::from_items(&items);
        assert_eq!(pixit.lt_locator.as_deref(), Some("tcp/127.0.0.1:7447"));
        assert_eq!(pixit.iut_locator, None);
        assert_eq!(pixit.interface.as_deref(), Some("eth1"));
        assert_eq!(
            pixit.address(ComponentEnd::Accepts).unwrap(),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 7447))
        );
        assert_eq!(
            pixit.address(ComponentEnd::Dials).unwrap_err().to_string(),
            "the test environment states no X-IUT-LOCATORS"
        );
        assert_eq!(
            pixit.group().unwrap_err().to_string(),
            "the test environment states no X-GROUP-LOCATOR"
        );
    }

    fn placed(locator: &str, interface: &str) -> Result<Group, String> {
        let items = [(GROUP_LOCATOR, locator), (GROUP_INTERFACE, interface)];
        let items = items.map(|(id, value)| (id.to_string(), value.to_string()));
        let pixit = TestLinkPixit::from_items(&BTreeMap::from(items));
        pixit.group().map_err(|error| error.to_string())
    }

    /// What follows the address of its locator is the implementation's, which joins on an interface
    /// of its own.
    #[test]
    fn a_group_is_its_locator_s_on_the_lower_tester_s_interface() {
        let on_v4 = placed("udp/224.0.0.224:7446#iface=lo", "127.0.0.1").unwrap();
        let group = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 224), 7446);
        let interface = Ipv4Addr::LOCALHOST;
        assert_eq!(on_v4, Group::V4 { group, interface });
        assert_eq!(on_v4.address(), SocketAddr::V4(group));
        let on_v6 = placed("udp/[ff02::224]:7446?rel=0", "2").unwrap();
        let group = SocketAddrV6::new("ff02::224".parse().unwrap(), 7446, 0, 0);
        assert_eq!(
            on_v6,
            Group::V6 {
                group,
                interface: 2
            }
        );
        assert_eq!(on_v6.address(), SocketAddr::V6(group));
    }

    #[test]
    fn a_group_the_lower_tester_cannot_join_is_refused() {
        for (locator, interface, why) in [
            ("tcp/224.0.0.224:7446", "127.0.0.1", "is udp, not tcp"),
            (
                "udp/127.0.0.1:7446",
                "127.0.0.1",
                "names no multicast group",
            ),
            ("udp/224.0.0.224:0", "127.0.0.1", "no port of a group"),
            ("udp/224.0.0.224", "127.0.0.1", "names no port"),
            ("udp/224.0.0.224:7446", "", "states no X-LT-GROUP-INTERFACE"),
            ("udp/224.0.0.224:7446", "lo", "neither an interface's index"),
            ("udp/224.0.0.224:7446", "1", "one of the interface's IPv4"),
            ("udp/224.0.0.224:7446", "::1", "one of the interface's IPv4"),
            ("udp/[ff02::224]:7446", "::1", "on the interface's index"),
        ] {
            let refused = placed(locator, interface).unwrap_err();
            assert!(refused.contains(why), "{locator} {interface}: {refused}");
        }
    }
}
