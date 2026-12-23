// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host's multicast group seam: [`WindowsGroupTransport`], the group transport of
//! [`crate::group`] over Winsock's sockets, the one the shared group drive loop runs on in a
//! Windows process, as the POSIX kernels' is on theirs.
//!
//! The receiver shares the group's port with the other members of this host through
//! `SO_REUSEADDR` alone: Windows has no `SO_REUSEPORT`, and its `SO_REUSEADDR` is both, as
//! zenoh-pico's Windows group listener sets it alone
//! (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_windows.c` @
//! `SOL_SOCKET, SO_REUSEADDR`). What a POSIX host does when its routing has no interface for the
//! group (it tries the first interface that can multicast) is not done here: Winsock is given the
//! unspecified interface and picks one itself.

use core::net::{IpAddr, SocketAddr};

#[cfg(feature = "host-multicast")]
use windows_sys::Win32::Networking::WinSock as ws;
use wz_runtime_coop::group_transport::GroupInterface;

use super::net::WindowsUdpSocket;
use super::WindowsNetError;
use crate::group::{GroupSockets, MulticastSocket};

/// Winsock's group transport.
pub type WindowsGroupTransport<const RX: usize> = GroupSockets<WindowsUdpSocket, RX>;

/// Winsock's socket as a group's member: IGMP (`IP_ADD_MEMBERSHIP`) and MLD
/// (`IPV6_ADD_MEMBERSHIP`) for the join.
impl MulticastSocket for WindowsUdpSocket {
    fn bind_shared(at: SocketAddr) -> Result<Self, WindowsNetError> {
        WindowsUdpSocket::bind_shared(at)
    }

    fn join_group(&self, group: IpAddr, interface: GroupInterface) -> Result<(), WindowsNetError> {
        WindowsUdpSocket::join_group(self, group, interface)
    }

    fn set_multicast_interface(&self, interface: GroupInterface) -> Result<(), WindowsNetError> {
        WindowsUdpSocket::set_multicast_interface(self, interface)
    }

    /// A Windows IPv4 socket that states no interface sends out of the loopback, so the routing's
    /// choice is stated.
    fn send_by_routing(&self) -> Result<(), WindowsNetError> {
        WindowsUdpSocket::set_multicast_interface(self, GroupInterface::Routing)
    }

    fn set_multicast_hops(&self, hops: u8) -> Result<(), WindowsNetError> {
        WindowsUdpSocket::set_multicast_hops(self, hops)
    }

    fn source_toward(&self, to: SocketAddr) -> Result<SocketAddr, WindowsNetError> {
        WindowsUdpSocket::source_toward(self, to)
    }

    fn interface_family() -> WindowsNetError {
        WindowsNetError::InterfaceFamily
    }

    #[cfg(feature = "host-multicast")]
    fn make_nonblocking(&self) -> Result<(), WindowsNetError> {
        WindowsUdpSocket::make_nonblocking(self)
    }

    #[cfg(feature = "host-multicast")]
    fn make_blocking(&self) -> Result<(), WindowsNetError> {
        WindowsUdpSocket::make_blocking(self)
    }

    #[cfg(feature = "host-multicast")]
    const GIVES_DESTINATION: bool = true;

    #[cfg(feature = "host-multicast")]
    fn receive_destination(&self) -> Result<(), WindowsNetError> {
        WindowsUdpSocket::receive_destination(self)
    }

    #[cfg(feature = "host-multicast")]
    fn try_recv_to(
        &mut self,
        buf: &mut [u8],
    ) -> Result<Option<crate::group::Arrival>, WindowsNetError> {
        // SAFETY: the socket is borrowed alone for the receive, so no other right reads it.
        let right = unsafe { wz_runtime_coop::read_right::ReadRight::of_one_socket() };
        self.receive_to(right, buf, false)
    }

    #[cfg(feature = "host-multicast")]
    fn recv_waiting_to(
        &mut self,
        buf: &mut [u8],
    ) -> Result<Option<crate::group::Arrival>, WindowsNetError> {
        // SAFETY: the socket is borrowed alone for the receive, so no other right reads it.
        let right = unsafe { wz_runtime_coop::read_right::ReadRight::of_one_socket() };
        self.receive_to(right, buf, true)
    }

    #[cfg(feature = "host-multicast")]
    fn set_multicast_loopback(&self, on: bool) -> Result<(), WindowsNetError> {
        WindowsUdpSocket::set_multicast_loopback(self, on)
    }

    #[cfg(feature = "host-multicast")]
    fn set_traffic_class(&self, class: u32) -> Result<bool, WindowsNetError> {
        WindowsUdpSocket::set_traffic_class(self, class)
    }

    #[cfg(feature = "host-multicast")]
    fn found_no_room(error: &WindowsNetError) -> bool {
        matches!(error, WindowsNetError::Send(ws::SOCKET_ERROR, code)
            if matches!(*code, ws::WSAEWOULDBLOCK | ws::WSAEINTR))
    }

    #[cfg(feature = "host-multicast")]
    fn wait_writable(&self, timeout_us: u64) -> bool {
        WindowsUdpSocket::wait_writable(self, timeout_us)
    }

    wz_runtime_coop::with_heap_link_seams! {
        #[cfg(feature = "host-multicast")]
        fn room_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            WindowsUdpSocket::room_wait(self)
        }

    }
}

/// Winsock's socket in a scouting window's wait: a `WSAPOLLFD` of the set `WSAPoll` is handed.
#[cfg(feature = "host-multicast")]
impl crate::scouting::ReadableAmong for WindowsUdpSocket {
    type Entry = ws::WSAPOLLFD;

    fn readable_entry(&self) -> ws::WSAPOLLFD {
        WindowsUdpSocket::readable_entry(self)
    }

    fn wait_readable_among(set: &mut [ws::WSAPOLLFD], timeout_ms: core::ffi::c_int) {
        WindowsUdpSocket::wait_readable_among(set, timeout_ms)
    }

    fn ignore_entry(entry: &mut ws::WSAPOLLFD) {
        WindowsUdpSocket::ignore_entry(entry)
    }

    fn try_recv_told(
        &mut self,
        buf: &mut [u8],
    ) -> Result<Option<crate::group::Arrival>, WindowsNetError> {
        // SAFETY: the socket is borrowed alone for the receive, so no other right reads it.
        let right = unsafe { wz_runtime_coop::read_right::ReadRight::of_one_socket() };
        self.receive_to(right, buf, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::{Ipv4Addr, Ipv6Addr};
    use wz_runtime_coop::group_transport::GroupTransport;
    use wz_runtime_coop::udp_link::DatagramSocket;

    const GROUP: [u8; 4] = [239, 255, 77, 5];

    /// An IPv6 group of site-local scope, unassigned: one no test host uses for anything else.
    const GROUP_V6: Ipv6Addr = Ipv6Addr::new(0xff05, 0, 0, 0, 0, 0, 0x7a, 0x7705);

    /// An interface named in the other family than the group's is refused before a socket opens.
    #[test]
    fn a_group_given_an_interface_of_the_other_family_is_refused_before_any_socket() {
        let v6 = SocketAddr::from((GROUP_V6, 0));
        let v4 = SocketAddr::from((GROUP, 0));
        for (group, interface) in [
            (v6, GroupInterface::V4(Ipv4Addr::LOCALHOST)),
            (v4, GroupInterface::Index(1)),
        ] {
            assert!(matches!(
                WindowsGroupTransport::<64>::join(group, interface, None),
                Err(WindowsNetError::InterfaceFamily)
            ));
        }
    }

    /// A unicast address is no group: the system refuses the membership, and the transport does
    /// not come up half-made.
    #[test]
    fn a_group_that_is_not_one_is_not_joined() {
        let unicast = SocketAddr::from(([10, 0, 0, 1], 0));
        assert!(matches!(
            WindowsGroupTransport::<64>::join(unicast, GroupInterface::Routing, None),
            Err(WindowsNetError::Membership(_))
        ));
    }

    #[test]
    fn the_sender_has_a_port_of_its_own_on_either_family() {
        for group in [
            SocketAddr::from((GROUP, 0)),
            SocketAddr::from((GROUP_V6, 0)),
        ] {
            let a = WindowsGroupTransport::<64>::unjoined(group, Some(3)).expect("member a");
            let b = WindowsGroupTransport::<64>::unjoined(group, None).expect("member b");
            assert!(a.sender_port().is_some() && b.sender_port().is_some());
            assert_ne!(
                a.sender_port(),
                b.sender_port(),
                "two members of one host are told apart by their sender's port"
            );
            assert_ne!(
                a.sender_port(),
                Some(a.group().port()),
                "a member does not send from the group's port"
            );
            assert_eq!(a.group().is_ipv6(), group.is_ipv6());
        }
    }

    #[test]
    fn two_receivers_may_share_the_groups_port() {
        let any = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
        let first = WindowsUdpSocket::bind_shared(any).expect("a first receiver");
        let port = first.local().port();
        WindowsUdpSocket::bind_shared(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)))
            .expect("a second receiver on the same port");
    }

    #[test]
    fn a_released_transport_sends_and_receives_nothing_and_does_not_open_again() {
        let mut transport =
            WindowsGroupTransport::<64>::unjoined(SocketAddr::from((GROUP, 0)), None)
                .expect("a transport");
        assert!(transport.open());
        transport.close();
        assert!(!transport.open());
        assert_eq!(transport.sender_port(), None);
        transport.send_to_group(b"x");
        assert!(!transport.recv_with(&mut |_, _| panic!("a datagram from a closed group")));
        assert!(
            transport.carrier_up(),
            "a released link is not a failed one"
        );
        assert_eq!(transport.failure(), None);
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// A group's receive half on Winsock reads its joined socket through a receive posted into
        /// the half's buffer once a session's waits hold the socket: it does not wait in its
        /// receive, the wait over the session's port ends when a member's datagram completes, the
        /// half says it holds input then, and lends that datagram past the group's own. Turned red
        /// by a half that waits in its receive (`awaits_input`), a receive read in the call where
        /// the socket is held (`holds_input` stays false), or a buffer read before the receive
        /// posted into it completed.
        #[cfg(all(feature = "host-multicast", not(feature = "group-destinations")))]
        #[test]
        fn a_groups_receive_half_reads_through_a_receive_posted_into_its_buffer() {
            use crate::multicast::{Destinations, HostGroupTransport};
            use wz_runtime_coop::group_transport::{GroupHalves, GroupReceive, GroupRx};
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits};
            use wz_runtime_coop::udp_link::UDP_RX_CAPACITY;

            let waits = super::super::WindowsWaits::holding(8);
            let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
            let read = WindowsUdpSocket::bind(loopback).expect("a reading socket");
            read.make_nonblocking().expect("non-blocking, as a joined socket is made");
            let write = WindowsUdpSocket::bind(loopback).expect("a sending socket");
            let member = WindowsUdpSocket::bind(loopback).expect("a member's socket");
            let to = read.local();
            let rx = GroupRx::<alloc::vec::Vec<u8>>::lent_or_own(None, || alloc::vec![0; UDP_RX_CAPACITY]);
            let GroupHalves {
                transport: mut group,
                receive: mut half,
            } = HostGroupTransport::halves(read, write, to, rx, 1, Destinations::unjudged());
            assert!(!half.awaits_input(), "Winsock's joined socket waits on the port");
            let on = LinkWait::input(half.input_wait().expect("the joined socket"));
            waits.attach(on.on);
            assert!(
                !half.recv_with(&mut |_, _| panic!("nothing was sent")),
                "CONTROL: a receive posted, nothing completed"
            );
            assert!(!half.holds_input());
            group.send_to_group(b"own");
            member.send_to(to, b"member").expect("sent");
            let mut seen = None;
            for _ in 0..4 {
                assert_eq!(waits.wait_ready(&mut [on], 5_000_000), 1, "a datagram completed");
                if half.recv_with(&mut |bytes, from| seen = Some((bytes.to_vec(), from))) {
                    break;
                }
            }
            assert_eq!(
                seen,
                Some((b"member".to_vec(), member.local())),
                "the member's datagram, past the group's own"
            );
        }
    }

    /// Two members of a group on one port of this host, joined on its loopback adapter (found by
    /// its type, so the test does not depend on what the host routes): a datagram one sends reaches
    /// the other, from the port the sender sends from. Turned red by a member that sends from
    /// another port than its sender's, or that passes over another member's datagram as its own.
    #[test]
    fn a_datagram_one_member_sends_reaches_another_with_the_senders_own_port() {
        let loopback =
            GroupInterface::V4(super::super::loopback_v4().expect("the host's loopback adapter"));
        let probe = WindowsUdpSocket::bind_shared(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
            .expect("a port");
        let port = probe.local().port();
        let group = SocketAddr::from((GROUP, port));
        let mut a = WindowsGroupTransport::<256>::join(group, loopback, None).expect("member a");
        let mut b = WindowsGroupTransport::<256>::join(group, loopback, None).expect("member b");
        let a_port = a.sender_port().expect("a sender");
        a.send_to_group(b"hello group");
        let mut seen = None;
        for _ in 0..200 {
            b.service();
            if b.recv_with(&mut |bytes, src| seen = Some((bytes.to_vec(), src))) {
                break;
            }
        }
        let (bytes, src) = seen.expect("the datagram reached the other member");
        assert_eq!(bytes, b"hello group");
        assert_eq!(
            src.port(),
            a_port,
            "the source names the member that sent it"
        );
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// Two group links on one port of this Windows host, each joined to its own group, read their
        /// own group's datagram and never the other's: each keeps a datagram by the address it was
        /// sent to, which `WSARecvMsg` reads. Turned red by a reader that keeps a datagram whatever its
        /// destination, or that Winsock tells none.
        #[cfg(feature = "group-destinations")]
        #[test]
        #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
        fn two_group_links_on_one_port_read_their_own_groups_alone() {
            use crate::multicast::{free_udp_port, port_cross_talk, test_group_iface};
            let iface = test_group_iface();
            let talk = port_cross_talk::<WindowsUdpSocket>(
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 31)),
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 32)),
                free_udp_port(),
                iface.as_deref(),
                500,
                true,
            )
            .expect("two links join on one port");
            std::println!("two groups on one port, judged by destination: {talk:?}");
            assert!(
                talk.first_heard_its_own && talk.second_heard_its_own,
                "each link reads its own group: {talk:?}"
            );
            assert!(
                !talk.first_heard_the_other && !talk.second_heard_the_other,
                "no link reads the other group: {talk:?}"
            );
        }

        /// The CONTROL: the same links on this Windows host as they were before destinations were
        /// read. Reports whether Winsock hands a link the other group's datagram, and asserts only
        /// that each link reads its own, so it passes on either answer.
        #[cfg(feature = "group-destinations")]
        #[test]
        #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
        fn two_group_links_on_one_port_read_unjudged_report_the_hosts_crossing() {
            use crate::multicast::{free_udp_port, port_cross_talk, test_group_iface};
            let iface = test_group_iface();
            let talk = port_cross_talk::<WindowsUdpSocket>(
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 33)),
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 34)),
                free_udp_port(),
                iface.as_deref(),
                500,
                false,
            )
            .expect("two links join on one port");
            std::println!("two groups on one port, unjudged (CONTROL): {talk:?}");
            assert!(
                talk.first_heard_its_own && talk.second_heard_its_own,
                "CONTROL: each link reads its own group: {talk:?}"
            );
        }
    }

    /// A scouting window's group socket on this Windows host, bound to the wildcard since Windows
    /// binds no group, reads the datagram sent to its group and not one sent to the host's own
    /// address on its port, which the wildcard bind is handed: what a socket bound to its group
    /// reads on every other host. Turned red by a group socket read without each datagram's
    /// destination. CONTROL: the datagram sent to the group is read.
    #[cfg(all(feature = "host-multicast", feature = "scout-group-socket"))]
    #[test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    fn a_scouting_group_socket_reads_its_group_and_not_a_datagram_sent_to_the_host() {
        let probe = WindowsUdpSocket::bind_shared(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
            .expect("a port");
        let port = probe.local().port();
        drop(probe);
        let (to_host, to_group) = crate::scouting::group_socket_reads::<WindowsUdpSocket>(
            IpAddr::V4(Ipv4Addr::new(239, 255, 77, 40)),
            port,
            500,
        );
        assert!(to_group, "CONTROL: the datagram sent to the group is read");
        assert!(!to_host, "a datagram sent to the host's address is not");
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// A link on this Windows host whose joined socket also holds another group's membership on
        /// its port keeps its own group's datagram and drops the other's, counting it: Winsock hands a
        /// socket the datagrams of every group it joined, so the destination check meets a foreign one
        /// here. Turned red by a reader that keeps a datagram whatever its destination.
        #[cfg(feature = "group-destinations")]
        #[test]
        #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
        fn a_link_drops_the_datagrams_of_a_group_its_socket_also_joined() {
            use crate::multicast::{foreign_membership, free_udp_port, test_group_iface};
            let iface = test_group_iface();
            let read = foreign_membership::<WindowsUdpSocket>(
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 36)),
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 37)),
                free_udp_port(),
                iface.as_deref(),
                500,
                true,
            )
            .expect("the link joins both groups");
            std::println!("a link whose socket also joined another group, judged: {read:?}");
            assert!(read.heard_its_own, "its own group: {read:?}");
            assert!(!read.heard_the_other, "not the other group: {read:?}");
            assert!(
                read.dropped >= 1,
                "the other group's datagram counted: {read:?}"
            );
        }

        /// The CONTROL: the same socket on this Windows host read with no destination check reads both
        /// groups. Turned red by a host that does not deliver a membership's datagrams, which would
        /// leave the judged test proving nothing.
        #[cfg(feature = "group-destinations")]
        #[test]
        #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
        fn a_link_unjudged_reads_a_group_its_socket_also_joined() {
            use crate::multicast::{foreign_membership, free_udp_port, test_group_iface};
            let iface = test_group_iface();
            let read = foreign_membership::<WindowsUdpSocket>(
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 38)),
                IpAddr::V4(Ipv4Addr::new(239, 255, 77, 39)),
                free_udp_port(),
                iface.as_deref(),
                500,
                false,
            )
            .expect("the link joins both groups");
            std::println!(
                "a link whose socket also joined another group, unjudged (CONTROL): {read:?}"
            );
            assert!(
                read.heard_its_own && read.heard_the_other,
                "CONTROL: both groups reach the socket: {read:?}"
            );
        }
    }
}
