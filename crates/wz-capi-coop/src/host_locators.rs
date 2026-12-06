// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the session's ports are reached, as a node of another host or of this one dials them:
//! each port as it was bound, a port the config named as 0 by the one the stack chose, and a port
//! bound to the unspecified address by the host's own addresses, read where the host's other
//! runtime reads them (`wz-host-net`), as upstream lists its listeners' locators after binding
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `fn print_locators(&self) {`, its
//! `get_locators_noloopback`). A Hello names them (`scout_answer`), and so does the session's
//! answer to where it listens (`wz_capi_port::SessionApi::listen_locators`).

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::net::{IpAddr, SocketAddr};

use wz_runtime_coop::session_drive::Locator;

/// The host's addresses an unspecified port among `listening` stands for, read only where one
/// is: none where no port is bound to the unspecified address, and none where the host's
/// addresses cannot be read.
pub(crate) fn host_addresses_for(listening: &[Locator]) -> Vec<IpAddr> {
    if listening
        .iter()
        .any(|locator| end_of(*locator).is_some_and(|at| at.ip().is_unspecified()))
    {
        wz_host_net::link_interfaces::local_addresses().unwrap_or_default()
    } else {
        Vec::new()
    }
}

/// The texts the ports `listening` are reached at from a host whose addresses are `local`,
/// without the loopback ones where `exclude_loopback`, in the order of the ports; a text two
/// ports expand to is listed once.
pub(crate) fn advertised_on(
    listening: &[Locator],
    local: &[IpAddr],
    exclude_loopback: bool,
) -> Vec<String> {
    let mut texts: Vec<String> = Vec::new();
    for locator in listening {
        for text in expanded(*locator, local, exclude_loopback) {
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
    }
    texts
}

/// Where a node beside this host dials the ports `listening`: [`advertised_on`] the host's
/// addresses, without the loopback ones, as upstream's `get_locators_noloopback` lists them.
pub(crate) fn reachable(listening: &[Locator]) -> Vec<String> {
    advertised_on(listening, &host_addresses_for(listening), true)
}

/// The socket address a locator of an IP end reaches, `None` for one of another kind.
fn end_of(locator: Locator) -> Option<SocketAddr> {
    if let Some(ip) = locator.as_ip() {
        return Some(ip.at);
    }
    #[cfg(feature = "quic")]
    if let Some(quic) = locator.as_quic() {
        return Some(quic.at);
    }
    None
}

/// The texts `locator` is reached at from a host whose addresses are `local`: one for each
/// address an unspecified end stands for, and the locator's own text otherwise.
fn expanded(locator: Locator, local: &[IpAddr], exclude_loopback: bool) -> Vec<String> {
    let Some(at) = end_of(locator).filter(|at| at.ip().is_unspecified()) else {
        return vec![locator.to_string()];
    };
    wz_host_net::link_interfaces::expand_unspecified(at, local, exclude_loopback)
        .into_iter()
        .map(|end| with_end(locator, end).to_string())
        .collect()
}

/// `locator` reaching `end` in place of its own end.
fn with_end(locator: Locator, end: SocketAddr) -> Locator {
    if let Some(ip) = locator.as_ip() {
        return Locator::Ip(wz_runtime_coop::session_drive::IpLocator { at: end, ..ip });
    }
    #[cfg(feature = "quic")]
    if let Some(quic) = locator.as_quic() {
        return Locator::Quic(wz_runtime_coop::session_drive::QuicLocator { at: end, ..quic });
    }
    locator
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::Ipv4Addr;
    use wz_runtime_coop::session_drive::LinkProto;

    fn tcp(at: &str) -> Locator {
        Locator::ip(LinkProto::Tcp, at.parse().expect("a socket address"))
    }

    const LOCAL: [IpAddr; 2] = [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7)),
    ];

    /// A port bound to an address stands for that address, loopback or not, and is never read
    /// against the host's addresses. Turned red by an expansion that rewrites a bound address.
    #[test]
    fn a_port_bound_to_an_address_stands_for_itself() {
        let ports = [tcp("127.0.0.1:7447"), tcp("192.0.2.9:7448")];
        assert!(host_addresses_for(&ports).is_empty());
        assert_eq!(
            advertised_on(&ports, &LOCAL, true),
            ["tcp/127.0.0.1:7447", "tcp/192.0.2.9:7448"]
        );
    }

    /// An unspecified port stands for the host's addresses, the loopback ones left out where a
    /// node beside the host asks. Turned red by an unspecified text listed as it was bound, or a
    /// loopback address told to a node that cannot dial it.
    #[test]
    fn an_unspecified_port_stands_for_the_hosts_addresses() {
        let ports = [tcp("0.0.0.0:7447")];
        assert_eq!(advertised_on(&ports, &LOCAL, true), ["tcp/192.0.2.7:7447"]);
        assert_eq!(
            advertised_on(&ports, &LOCAL, false),
            ["tcp/127.0.0.1:7447", "tcp/192.0.2.7:7447"]
        );
    }

    /// A text two ports expand to is listed once. Turned red by a list that appends each port's
    /// texts whole.
    #[test]
    fn a_text_two_ports_expand_to_is_listed_once() {
        let ports = [tcp("0.0.0.0:7447"), tcp("192.0.2.7:7447")];
        assert_eq!(advertised_on(&ports, &LOCAL, true), ["tcp/192.0.2.7:7447"]);
    }
}
