// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a datagram was sent, as the host tells it with each one, and which of a group link's
//! datagrams it keeps by that.
//!
//! A group link's receiver binds its family's wildcard on the group's port, since not every host
//! binds a multicast address (Windows binds none). A host may then hand that socket the datagrams
//! of every group joined on the port (Linux does, `IP_MULTICAST_ALL`, on by default), so a link
//! that shares its port with another group would read that group's members as its own. Each
//! group link therefore asks the host, before it joins, for the destination and arrival interface
//! of every datagram ([`ask_destination`]), reads them with it ([`Receiver::recv`]), and keeps a
//! datagram sent to its own group alone ([`Destinations::keeps`]). On Linux and Android the ask
//! also turns `IP_MULTICAST_ALL` off, so the kernel copies no other group's datagram to the
//! socket at all: a second guard, never the basis.
//!
//! Both engines' group links read through this crate, so a link keeps the same datagrams
//! whichever engine runs it. So do both engines' scouting sockets on a host that binds no group
//! (Windows): bound to the wildcard, a scouting socket keeps the datagrams sent to its group by the
//! same rule, and hears what a socket bound to its group hears on every other host. The hosts that tell a destination are Linux, Android, macOS
//! (`IP_PKTINFO`, `IPV6_RECVPKTINFO`) and Windows (the same messages, read through `WSARecvMsg`,
//! an extension function `WSAIoctl` hands, so a library imports nothing more from `ws2_32`);
//! [`GIVES_DESTINATION`] says whether this build's host is one.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

use alloc::vec::Vec;
use core::net::{IpAddr, SocketAddr};

/// One datagram a group link's socket read, with what the host told of its arrival.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    /// How many bytes of the buffer the datagram holds.
    pub len: usize,
    /// Where it came from.
    pub from: SocketAddr,
    /// Whether the datagram was longer than the buffer, which the host cut it to: what the buffer
    /// holds is only its head, and a link reads none of it.
    pub cut: bool,
    /// The address it was sent to: `None` where the host gave none or cut its control messages
    /// short, which a group link reads as a datagram of no group of its own.
    pub to: Option<IpAddr>,
    /// The index of the interface it arrived on, `None` where the host gave none.
    pub interface: Option<u32>,
}

impl Arrival {
    /// A datagram of `len` bytes from `from`, cut to the buffer where `cut`, of which the host
    /// told nothing more.
    pub const fn untold(len: usize, from: SocketAddr, cut: bool) -> Self {
        Self {
            len,
            from,
            cut,
            to: None,
            interface: None,
        }
    }
}

/// The datagrams a group link keeps, by where each was sent: those sent to its group or one of its
/// `#join=` groups, and, for a link pinned to an interface, that arrived on it where the host says
/// which. A rule and nothing more: the link that reads by it counts what it drops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destinations {
    /// The addresses kept: the group's and its `#join=` groups'.
    kept: Vec<IpAddr>,
    /// The interface a datagram must have arrived on, where the link is pinned to one.
    interface: Option<u32>,
    /// Whether datagrams are judged at all: a reader over sockets that tell no destination keeps
    /// every one.
    judged: bool,
}

impl Destinations {
    /// Every datagram kept: the reader of sockets whose destinations are not read.
    pub fn unjudged() -> Self {
        Self {
            kept: Vec::new(),
            interface: None,
            judged: false,
        }
    }

    /// The datagrams sent to one of `kept` kept, and, with `interface`, only those that arrived on
    /// it where the host says which.
    pub fn of_groups(kept: impl IntoIterator<Item = IpAddr>, interface: Option<u32>) -> Self {
        Self {
            kept: kept.into_iter().collect(),
            interface,
            judged: true,
        }
    }

    /// Whether the datagram `arrival` tells of is this link's. A datagram whose destination the
    /// host did not tell is not: it may be any group's.
    pub fn keeps(&self, arrival: &Arrival) -> bool {
        if !self.judged {
            return true;
        }
        arrival.to.is_some_and(|to| self.kept.contains(&to))
            && match (self.interface, arrival.interface) {
                (Some(want), Some(came)) => want == came,
                _ => true,
            }
    }
}

/// Whether this build's host tells, with each datagram, the address it was sent to: what lets
/// several group links share a port, each keeping its own group's datagrams.
pub const GIVES_DESTINATION: bool = cfg!(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    windows
));

/// A socket as the host names it.
#[cfg(unix)]
pub type RawSocket = libc::c_int;
/// A socket as the host names it.
#[cfg(windows)]
pub type RawSocket = windows_sys::Win32::Networking::WinSock::SOCKET;

/// The words of a receive's control buffer: room for one destination message of either family,
/// the IPv6 one being the larger, with its header and alignment, and to spare.
pub const CONTROL_WORDS: usize = 16;

#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
mod posix;
#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
pub use posix::{ask_destination, Receiver};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{ask_destination, Receiver};

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::Ipv4Addr;

    const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const GROUP: IpAddr = IpAddr::V4(Ipv4Addr::new(239, 255, 77, 40));

    fn arrival(to: Option<IpAddr>, interface: Option<u32>) -> Arrival {
        Arrival {
            len: 1,
            from: SocketAddr::new(HERE, 9),
            cut: false,
            to,
            interface,
        }
    }

    /// A link keeps a datagram sent to its group or a `#join=` group, on its interface where it
    /// is pinned to one and the host tells, and no other: not one sent elsewhere, one whose
    /// destination the host did not tell, or one that arrived on another interface. Red when the
    /// rule keeps what it should drop or drops what it should keep.
    #[test]
    fn a_link_keeps_its_own_groups_datagrams_alone() {
        let other = IpAddr::V4(Ipv4Addr::new(239, 255, 77, 41));
        let joined = IpAddr::V4(Ipv4Addr::new(239, 255, 77, 42));
        let link = Destinations::of_groups([GROUP, joined], Some(3));
        assert!(link.keeps(&arrival(Some(GROUP), Some(3))));
        assert!(link.keeps(&arrival(Some(joined), Some(3))));
        assert!(
            link.keeps(&arrival(Some(GROUP), None)),
            "the host told no interface"
        );
        assert!(!link.keeps(&arrival(Some(other), Some(3))));
        assert!(!link.keeps(&arrival(None, Some(3))));
        assert!(!link.keeps(&arrival(Some(GROUP), Some(4))));
        let unpinned = Destinations::of_groups([GROUP], None);
        assert!(
            unpinned.keeps(&arrival(Some(GROUP), Some(4))),
            "any interface"
        );
        let unjudged = Destinations::unjudged();
        assert!(unjudged.keeps(&arrival(None, None)), "CONTROL: everything");
    }

    /// A datagram is read with the address it was sent to and the interface it arrived on; a
    /// control buffer too small for that message has the host cut the messages short, and the
    /// destination is then none, never a part of one. Over the loopback address, which needs no
    /// multicast route. Red when a receive reads a destination out of messages the host cut short,
    /// or reads none from whole ones.
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
    #[test]
    fn a_datagram_is_read_with_its_destination_and_a_cut_message_gives_none() {
        use std::os::fd::AsRawFd;
        let read = std::net::UdpSocket::bind("127.0.0.1:0").expect("a reading socket");
        read.set_nonblocking(true).expect("non-blocking");
        let receiver = ask_destination(read.as_raw_fd(), false).expect("the destination asked");
        let write = std::net::UdpSocket::bind("127.0.0.1:0").expect("a sending socket");
        let to = read.local_addr().expect("its address");
        let mut buf = [0u8; 16];
        let mut take = |control: &mut [u64]| {
            write.send_to(b"where", to).expect("sent");
            for _ in 0..200 {
                if let Some(got) = receiver
                    .recv_within(read.as_raw_fd(), &mut buf, false, control)
                    .expect("a receive")
                {
                    return got;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the datagram never arrived");
        };
        let whole = take(&mut [0u64; CONTROL_WORDS]);
        assert_eq!(whole.len, 5);
        assert_eq!(whole.from, write.local_addr().expect("its address"));
        assert_eq!(whole.to, Some(HERE));
        assert!(whole.interface.is_some(), "the interface it arrived on");
        let cut = take(&mut [0u64; 1]);
        assert_eq!(cut.len, 5, "the bytes are whole");
        assert_eq!((cut.to, cut.interface), (None, None), "no destination");
    }
}
