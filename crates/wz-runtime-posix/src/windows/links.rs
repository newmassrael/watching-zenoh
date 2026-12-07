// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host's sockets as the session shell's links on the heap profile.
//!
//! [`WindowsLinks`] is `wz_runtime_coop::ip_stack`'s `IpLinks` at [`WindowsUdpSocket`] and
//! [`WindowsTcpDial`], as the POSIX half's `PosixLinks` is at its sockets: a dial to `udp/...`
//! opens the datagram link, a dial to `tcp/...` the stream link over a
//! [`WindowsTcpSocket`](super::stream::WindowsTcpSocket), and a
//! `tcp/` listener takes connections as faces. What a program with an allocator (the pico C ABI
//! over the cooperative engine) gives the session shell on Windows.

use wz_runtime_coop::group_transport::NoGroups;
use wz_runtime_coop::link_cells::OneTask;
use wz_runtime_coop::stream_link::NoDial;

use super::net::WindowsUdpSocket;
use super::stream::WindowsTcpDial;

/// The host's sockets as the session shell's links, on the heap profile, made with
/// `WindowsLinks::new(local, WindowsTcpDial)`; `D` is the dial of its `tcp/` streams, the
/// host's own or one that wraps it.
pub type WindowsLinks<N = OneTask, D = WindowsTcpDial> =
    wz_runtime_coop::ip_stack::IpLinks<WindowsUdpSocket, D, NoDial, NoGroups, N>;

/// [`WindowsLinks`] in a build that links no datagram link: `tcp/` as there, every `udp/` dial
/// and listener refused as unsupported, and no link over a [`WindowsUdpSocket`] made.
pub type WindowsStreamLinks<N = OneTask, D = WindowsTcpDial> = wz_runtime_coop::ip_stack::IpLinks<
    wz_runtime_coop::udp_link::NoDatagramOf<WindowsUdpSocket>,
    D,
    NoDial,
    NoGroups,
    N,
>;

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::net::TcpListener;

    use wz_runtime_coop::session_drive::{Locator, SessionDatagramLink, SessionLinks};
    use wz_session_core::link::{BoxedLinkDriver, LinkEndsText};

    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    #[test]
    fn a_dial_names_the_link_it_opens_over_the_hosts_sockets() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let port = listener.local_addr().expect("its port").port();
        let links = WindowsLinks::new(LOOPBACK, WindowsTcpDial::DEFAULT);
        let tcp = links
            .open_initiator(Locator::tcp(SocketAddr::new(LOOPBACK, port)))
            .expect("a connection")
            .into_sink();
        assert!(tcp.batch_length_prefixed());
        let ends = tcp.link_endpoints().expect("a connection knows both ends");
        assert_eq!(ends.dst.as_str(), std::format!("tcp/127.0.0.1:{port}"));

        let udp = links
            .open_initiator(Locator::udp(SocketAddr::new(LOOPBACK, port)))
            .expect("a datagram socket")
            .into_sink();
        assert!(!udp.batch_length_prefixed());
    }

    /// Links whose owner waits on them hand the owner a wait on each socket: the cooperative
    /// engine of the pico C ABI waits outside its lock on what these give.
    #[test]
    fn links_waited_by_their_owner_give_a_wait_on_each_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let port = listener.local_addr().expect("its port").port();
        let links = WindowsLinks::new(LOOPBACK, WindowsTcpDial::DEFAULT).waited_by_owner();
        // Each opened link is held whole: its sink owns the cell the pump reads through, so a
        // pump kept without its sink reads a link that is gone.
        let tcp = links
            .open_initiator(Locator::tcp(SocketAddr::new(LOOPBACK, port)))
            .expect("a connection");
        let on = tcp
            .pump()
            .input_wait()
            .expect("a stream gives its owner a wait");
        assert!(
            matches!(on, wz_runtime_coop::session_drive::WaitOn::Socket(_)),
            "the wait names the socket, whose receive completes on the session's port"
        );
        // Nothing has been sent: the wait runs out.
        wz_runtime_coop::session_drive::LinkWaits::wait(
            &links.waits(),
            &[wz_runtime_coop::session_drive::LinkWait::input(on)],
            10,
        );

        let udp = links
            .open_initiator(Locator::udp(SocketAddr::new(LOOPBACK, port)))
            .expect("a datagram socket");
        assert!(
            udp.pump().input_wait().is_some(),
            "a datagram socket gives one too"
        );
    }
}
