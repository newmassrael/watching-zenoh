// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a session's ports are reached: the locators a Hello names (`scout_answer`) and the ones
//! the admin space lists (`admin_space`), one reading of the ports for both, as upstream keeps one
//! list of its listeners' locators for its Hello and its admin space
//! (`zenoh/src/net/runtime/mod.rs` @ `fn get_locators_noloopback(&self) -> Vec<Locator> {`).

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::net::{IpAddr, SocketAddr};

use wz_runtime_coop::session_drive::Locator;

/// The locators a session's ports are reached at: by a node on this host and by one beside it,
/// which differ by the loopback addresses an unspecified port stands for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Advertised {
    /// What a node on this host is told.
    pub(crate) local: Vec<String>,
    /// What a node on another host is told, upstream's list without the loopback addresses.
    pub(crate) remote: Vec<String>,
}

impl Advertised {
    /// The locators of the ports `listening`, as bound. A port bound to the unspecified address
    /// stands for the host's addresses (`wz_host_net::link_interfaces::expand_unspecified`), and
    /// for none when they cannot be read; a locator two ports name is listed once.
    pub(crate) fn of(listening: impl Iterator<Item = Locator>) -> Self {
        let listening: Vec<Locator> = listening.collect();
        let local = if listening
            .iter()
            .any(|locator| end_of(*locator).is_some_and(|at| at.ip().is_unspecified()))
        {
            wz_host_net::link_interfaces::local_addresses().unwrap_or_default()
        } else {
            Vec::new()
        };
        Self::on(&listening, &local)
    }

    /// [`Self::of`] on a host whose addresses are `local`, so the reading is testable on any
    /// host.
    fn on(listening: &[Locator], local: &[IpAddr]) -> Self {
        let reached = |exclude_loopback: bool| {
            let mut texts: Vec<String> = Vec::new();
            for locator in listening {
                for text in expanded(*locator, local, exclude_loopback) {
                    if !texts.contains(&text) {
                        texts.push(text);
                    }
                }
            }
            texts
        };
        Self {
            local: reached(false),
            remote: reached(true),
        }
    }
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

/// A digest of the ports `listening`, as bound and in their order: what says whether the list
/// [`Advertised::of`] made of them last still stands, with no copy of them kept and nothing of the
/// heap taken.
#[cfg(feature = "router")]
pub(crate) fn digest_of(listening: impl Iterator<Item = Locator>) -> u64 {
    use core::fmt::Write;
    use core::hash::Hasher;

    struct Digest(std::hash::DefaultHasher);

    impl Write for Digest {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            self.0.write(text.as_bytes());
            Ok(())
        }
    }

    let mut digest = Digest(std::hash::DefaultHasher::new());
    for locator in listening {
        // A locator's text holds no line end, so no two lists run together. The writer above
        // refuses nothing.
        let _ = writeln!(digest, "{locator}");
    }
    digest.0.finish()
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

    /// A port bound to an address stands for that address, loopback or not, to a node on this
    /// host and one beside it. Turned red by an expansion that rewrites a bound address.
    #[test]
    fn a_port_bound_to_an_address_stands_for_itself() {
        let ports = [tcp("127.0.0.1:7447"), tcp("192.0.2.9:7448")];
        let reached = Advertised::on(&ports, &LOCAL);
        assert_eq!(reached.remote, ["tcp/127.0.0.1:7447", "tcp/192.0.2.9:7448"]);
        assert_eq!(reached.local, reached.remote);
    }

    /// An unspecified port stands for the host's addresses, the loopback ones left out for a node
    /// beside the host. Turned red by an unspecified text listed as it was bound, or a loopback
    /// address told to a node that cannot dial it.
    #[test]
    fn an_unspecified_port_stands_for_the_hosts_addresses() {
        let reached = Advertised::on(&[tcp("0.0.0.0:7447")], &LOCAL);
        assert_eq!(reached.remote, ["tcp/192.0.2.7:7447"]);
        assert_eq!(reached.local, ["tcp/127.0.0.1:7447", "tcp/192.0.2.7:7447"]);
    }

    /// The digest of a list of ports is another's where a port of it is bound again elsewhere, is
    /// gone or is moved in the list, and the same where nothing changed. Turned red by a digest
    /// that leaves a port out, or its end.
    #[cfg(feature = "router")]
    #[test]
    fn a_digest_is_of_every_port_where_it_is_bound() {
        let digest = |ports: &[&str]| digest_of(ports.iter().map(|at| tcp(at)));
        let two = ["192.0.2.7:7447", "192.0.2.7:7448"];
        assert_eq!(digest(&two), digest(&two), "CONTROL");
        for other in [
            &["192.0.2.7:7447", "192.0.2.7:7449"][..],
            &["192.0.2.7:7448", "192.0.2.7:7447"],
            &["192.0.2.7:7447"],
            &[],
        ] {
            assert_ne!(digest(&two), digest(other), "{other:?}");
        }
    }

    /// A text two ports expand to is listed once. Turned red by a list that appends each port's
    /// texts whole.
    #[test]
    fn a_text_two_ports_expand_to_is_listed_once() {
        let ports = [tcp("0.0.0.0:7447"), tcp("192.0.2.7:7447")];
        assert_eq!(
            Advertised::on(&ports, &LOCAL).remote,
            ["tcp/192.0.2.7:7447"]
        );
    }
}
