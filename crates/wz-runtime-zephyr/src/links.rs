// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Zephyr's side of the session shell's `SessionLinks` seam: `wz_runtime_coop::ip_stack`'s
//! `IpLinks` over Zephyr's BSD sockets, each link the one link body every stack opens.
//!
//! The shell (`wz-session-mcu`) opens two kinds of link and names no stack: one
//! that accepts on a port, one that dials an address. On Zephyr's sockets each is a
//! socket bound on the node's own address and the given port for an acceptor, on a
//! port the stack chooses for an initiator, held by the link the session sends
//! through and its pump reads.
//!
//! The local address is the node's, as its interface holds it. It is a
//! parameter, never a constant here: the node advertises it as its locator, a
//! dialled link names it as its source, and on a board it comes from DHCP,
//! autoconfiguration or Kconfig through [`board_ip`](crate::net::board_ip), of the
//! family the image's Kconfig chose.

use wz_runtime_coop::group_transport::NoGroups;
use wz_runtime_coop::link_cells::OneTask;
use wz_runtime_coop::stream_link::NoDial;

use crate::net::ZephyrUdpSocket;
use crate::stream::ZephyrTcpDial;

/// Zephyr's sockets as the session shell's links on the heap profile, `udp/` and `tcp/` alike:
/// `wz_runtime_coop::ip_stack`'s `IpLinks` at [`ZephyrUdpSocket`] and [`ZephyrTcpDial`], made
/// with `ZephyrIpLinks::new(local, ZephyrTcpDial::DEFAULT)`, or a dial kept alive as the
/// session's `tcp-keepalive` states (`ZephyrTcpDial::keeping_alive`). A dial opens the link of
/// the protocol its locator names, a `tcp/` listener takes connections off its port, and each
/// link allocates its buffers when it opens. The twin of `wz-runtime-posix`'s `PosixLinks`, and what a program with an
/// allocator on Zephyr (the pico C ABI over the cooperative engine) gives the session shell.
pub type ZephyrIpLinks<N = OneTask> =
    wz_runtime_coop::ip_stack::IpLinks<ZephyrUdpSocket, ZephyrTcpDial, NoDial, NoGroups, N>;

/// [`ZephyrIpLinks`] in a build that links no datagram link: `tcp/` as there, every `udp/` dial
/// and listener refused as unsupported, and no link over a [`ZephyrUdpSocket`] made.
pub type ZephyrStreamLinks<N = OneTask> = wz_runtime_coop::ip_stack::IpLinks<
    wz_runtime_coop::udp_link::NoDatagramOf<ZephyrUdpSocket>,
    ZephyrTcpDial,
    NoDial,
    NoGroups,
    N,
>;

/// [`ZephyrIpLinks`] with no stream dial, made with `ZephyrLinks::new(local, NoDial)`: Zephyr's
/// datagram sockets alone, an accepting link and a dialling one, every `tcp/` and `tls/` dial and
/// listener refused as unsupported before a socket is made. What a heap image that carries `udp/`
/// alone (the admin node) gives the session shell.
pub type ZephyrLinks<N = OneTask> =
    wz_runtime_coop::ip_stack::IpLinks<ZephyrUdpSocket, NoDial, NoDial, NoGroups, N>;

#[cfg(test)]
mod tests {
    use super::*;

    use core::net::{IpAddr, Ipv4Addr};
    use wz_runtime_coop::session_drive::SessionLinks;

    /// What the session shell holds of a stack: its links, each the heap stack's one type, held by
    /// its session's sink.
    fn shell_links<L, P: wz_runtime_coop::erased_socket::PlacedSockets>(_: &L)
    where
        L: SessionLinks<Pump = wz_runtime_coop::ip_stack::IpPump<OneTask, P>>,
    {
    }

    /// Zephyr's two sockets meet every bound the heap profile's stack asks of a platform's, so the
    /// session shell takes them as it takes the host's: the stack is made without opening a
    /// socket, and its links are the heap profile's.
    #[test]
    fn zephyrs_sockets_are_the_shells_links_on_the_heap_profile() {
        let links = ZephyrIpLinks::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), ZephyrTcpDial::DEFAULT)
            .waited_by_owner()
            .with_tx_buffers(2, 2048);
        shell_links(&links);
    }

    /// The datagram-only links are the same stack and the same link type as the heap profile's,
    /// made without opening a socket: no dial is made here, because a host test binary cannot link
    /// the kernel's socket calls a dial reaches. Turned red by a `ZephyrLinks` whose links are
    /// another type than the heap stack's one link body.
    #[test]
    fn zephyrs_datagram_links_are_the_one_stack() {
        let links = ZephyrLinks::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), NoDial)
            .with_rx_capacity(1024)
            .with_tx_buffers(2, 1024);
        shell_links(&links);
        assert_eq!(links.datagram_rx_capacity(), 1024);
    }
}
