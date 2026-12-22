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

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::str::FromStr;

/// The PIXIT item of the lower tester's locator.
pub const LT_LOCATORS: &str = "X-LT-LOCATORS";
/// The PIXIT item of the implementation's locator.
pub const IUT_LOCATORS: &str = "X-IUT-LOCATORS";
/// The PIXIT item of the implementation's interface on the test link.
pub const TEST_LINK_INTERFACE: &str = "X-TEST-LINK-INTERFACE";

/// Which end of a link a lower tester component takes (`end` in `configurations.toml`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentEnd {
    /// The implementation dials the lower tester (`accepts`).
    Accepts,
    /// The lower tester dials the implementation (`dials`).
    Dials,
}

impl FromStr for ComponentEnd {
    type Err = String;

    /// Refused: `group`, whose multicast link the lower tester does not make, and any other word.
    fn from_str(end: &str) -> Result<Self, String> {
        match end {
            "accepts" => Ok(ComponentEnd::Accepts),
            "dials" => Ok(ComponentEnd::Dials),
            "group" => Err(
                "the end group is a multicast link's, which the lower tester does not make"
                    .to_string(),
            ),
            other => Err(format!(
                "{other:?} is no end of a lower tester component: accepts, dials or group"
            )),
        }
    }
}

/// How a multicast link names the interface it sends on and joins its group on: by the
/// interface's index or by one of its addresses, the forms every host's sockets take
/// (`IP_MULTICAST_IF`, `IPV6_MULTICAST_IF`).
///
/// The lower tester makes no multicast link yet; this is the form its PIXIT value is read in.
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
    /// The interface a multicast link sends on and joins its group on.
    pub multicast_interface: Option<InterfaceRef>,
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
            multicast_interface: None,
        }
    }

    /// The address the lower tester's end of the link is at: the lower tester's locator for a
    /// link it accepts, the implementation's for one it dials.
    ///
    /// Refused: the locator the end needs not stated, and a locator [`tcp_address`] refuses.
    pub fn address(&self, end: ComponentEnd) -> io::Result<SocketAddr> {
        let (id, locator) = match end {
            ComponentEnd::Accepts => (LT_LOCATORS, &self.lt_locator),
            ComponentEnd::Dials => (IUT_LOCATORS, &self.iut_locator),
        };
        let locator = locator.as_deref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("the test environment states no {id}"),
            )
        })?;
        tcp_address(locator)
    }
}

/// The address of the locator `tcp/<address>:<port>`.
///
/// Refused: another protocol, a locator with metadata (`?`) or configuration (`#`), a host
/// name, a scope id that is not a number, and a missing or malformed port.
pub fn tcp_address(locator: &str) -> io::Result<SocketAddr> {
    let refused = |why: &str| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("locator {locator:?}: {why}"),
        )
    };
    let (protocol, address) = locator
        .split_once('/')
        .ok_or_else(|| refused("is not <protocol>/<address>"))?;
    if protocol != "tcp" {
        return Err(refused(&format!(
            "the lower tester's stream link is tcp, not {protocol}"
        )));
    }
    if address.contains(['?', '#']) {
        return Err(refused(
            "the lower tester reads no metadata or configuration of a locator",
        ));
    }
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
        assert_eq!("dials".parse(), Ok(ComponentEnd::Dials));
        assert!("group"
            .parse::<ComponentEnd>()
            .unwrap_err()
            .contains("multicast link"));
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
    }
}
