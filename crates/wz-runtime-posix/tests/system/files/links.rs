// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The links the host's sockets open: a dial by its locator, the ends it names.

use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::net::TcpListener;

use wz_runtime_coop::session_drive::{Locator, SessionLinks};
use wz_runtime_posix::host;
use wz_session_core::link::{BoxedLinkDriver, LinkEndsText};

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[test]
fn a_dial_names_the_link_it_opens_over_the_hosts_sockets() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
    let port = listener.local_addr().expect("its port").port();
    let links = host::Links::new(LOOPBACK, host::TcpDial::DEFAULT);
    let tcp = links
        .open_initiator(Locator::tcp(SocketAddr::new(LOOPBACK, port)))
        .expect("a connection")
        .into_sink();
    assert!(tcp.batch_length_prefixed());
    let ends = tcp.link_endpoints().expect("a connection knows both ends");
    assert_eq!(ends.dst.as_str(), format!("tcp/127.0.0.1:{port}"));

    let udp = links
        .open_initiator(Locator::udp(SocketAddr::new(LOOPBACK, port)))
        .expect("a datagram socket")
        .into_sink();
    assert!(!udp.batch_length_prefixed());
}

/// Links bound on the IPv4 address dial an IPv6 locator over sockets of its family, as the
/// stacks of the C ABIs bind every interface of one family and reach the other: the stream's
/// ends and the datagram link's peer are named in brackets. Needs the host's IPv6 loopback.
#[cfg(unix)]
#[test]
fn links_bound_on_ipv4_dial_an_ipv6_locator_over_its_family() {
    use core::net::Ipv6Addr;
    use std::net::UdpSocket;
    use wz_runtime_coop::udp_link::DatagramSocket;

    let listener = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).expect("an IPv6 listener");
    let port = listener.local_addr().expect("its port").port();
    let links = host::Links::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), host::TcpDial::DEFAULT);
    let tcp = links
        .open_initiator(Locator::tcp(SocketAddr::from((Ipv6Addr::LOCALHOST, port))))
        .expect("a connection")
        .into_sink();
    let ends = tcp.link_endpoints().expect("a connection knows both ends");
    assert_eq!(ends.dst.as_str(), format!("tcp/[::1]:{port}"));
    assert!(ends.src.as_str().starts_with("tcp/[::1]:"), "{}", ends.src);

    let peer = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).expect("an IPv6 datagram socket");
    let udp_port = peer.local_addr().expect("its port").port();
    let udp = links
        .open_initiator(Locator::udp(SocketAddr::from((
            Ipv6Addr::LOCALHOST,
            udp_port,
        ))))
        .expect("a datagram socket of the peer's family")
        .into_sink();
    let ends = udp
        .link_endpoints()
        .expect("a dialled link knows both ends");
    assert_eq!(ends.dst.as_str(), format!("udp/[::1]:{udp_port}"));
    // The address its datagrams leave from, where a dialled socket is connected or asks for it
    // (Windows); the unspecified one it was bound to elsewhere.
    let own = match <host::UdpSocket as DatagramSocket>::CONNECTS || cfg!(windows) {
        true => "udp/[::1]:",
        false => "udp/[::]:",
    };
    assert!(ends.src.as_str().starts_with(own), "{}", ends.src);
}

/// Every read of the peer's here follows a send the link answered `Sent`, whose datagram the
/// loopback has given the peer or is about to: that is what ends it.
///
/// A dialled `udp/` link loses the datagram its kernel has no room for and sends the next. The
/// kernel is brought to refuse by the sizes alone, and each time: an IPv6 datagram cut at
/// `IPV6_MTU` is laid out whole before it leaves, and one whose pieces pass twice the least send
/// buffer is refused with `ENOBUFS`. The CONTROL is the same datagram under the buffer the socket
/// was made with, which goes whole. Turned red by a socket or a link socket that tells the refusal
/// as the socket's end (`DatagramSocket::lost_datagram`). Needs the host's IPv6 loopback.
#[cfg(target_os = "linux")]
#[test]
fn a_datagram_the_kernel_has_no_room_for_is_lost_alone_and_the_dialled_link_stands() {
    use core::ffi::c_int;
    use core::net::Ipv6Addr;
    use std::net::UdpSocket;
    use wz_runtime_coop::session_drive::SessionDatagramLink;
    use wz_session_core::link::{LinkDropCause, LinkSendOutcome};
    use wz_session_core::reliability::Reliability;

    use super::named::{option, raw, Socket};

    fn set(socket: Socket, level: c_int, name: c_int, value: c_int) {
        // SAFETY: `value` is a live `c_int` and the length passed is its size.
        let rc = unsafe {
            libc::setsockopt(
                socket,
                level,
                name,
                (&value as *const c_int).cast(),
                core::mem::size_of::<c_int>() as libc::socklen_t,
            )
        };
        assert_eq!(rc, 0, "the kernel takes the option");
    }

    let peer = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).expect("an IPv6 datagram socket");
    let to = peer.local_addr().expect("its address");
    let links = host::Links::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), host::TcpDial::DEFAULT)
        .waited_by_owner();
    let link = links
        .open_initiator(Locator::udp(to))
        .expect("a datagram socket of the peer's family");
    let socket = raw(link.pump().input_wait());
    let send = |bytes: &[u8]| link.sink().send_blocking(bytes, Reliability::Reliable);
    let mut read = std::vec![0u8; 65_535];
    let mut heard = |bytes: &[u8]| {
        let (len, _) = peer.recv_from(&mut read).expect("the datagram sent");
        assert_eq!(&read[..len], bytes);
    };

    let long = [0x5a_u8; 32 * 1024];
    set(socket, libc::IPPROTO_IPV6, libc::IPV6_MTU, 1280);
    assert_eq!(send(&long), LinkSendOutcome::Sent, "CONTROL: it has room");
    heard(&long);

    let made_with = option(socket, libc::SOL_SOCKET, libc::SO_SNDBUF);
    set(socket, libc::SOL_SOCKET, libc::SO_SNDBUF, 1);
    let least = option(socket, libc::SOL_SOCKET, libc::SO_SNDBUF);
    assert!(
        2 * usize::try_from(least).expect("a size") < long.len(),
        "CONTROL: the pieces pass twice the least buffer, {least}"
    );
    for _ in 0..2 {
        assert_eq!(
            send(&long),
            LinkSendOutcome::Dropped(LinkDropCause::NoRoom),
            "a buffer of {least} where the socket was made with {made_with}"
        );
        assert_eq!(send(b"next"), LinkSendOutcome::Sent, "the link stands");
        heard(b"next");
    }
}

/// Links whose owner waits on them hand the owner a wait on each socket: the cooperative engine of
/// the pico C ABI waits outside its lock on what these give. Turned red by a link that names no
/// socket, whose wait stays in its own loop.
#[cfg(windows)]
#[test]
fn links_waited_by_their_owner_give_a_wait_on_each_socket() {
    use wz_runtime_coop::session_drive::{SessionDatagramLink, WaitOn};

    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
    let port = listener.local_addr().expect("its port").port();
    let links = host::Links::new(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner();
    // Each opened link is held whole: its sink owns the cell the pump reads through, so a pump
    // kept without its sink reads a link that is gone.
    let tcp = links
        .open_initiator(Locator::tcp(SocketAddr::new(LOOPBACK, port)))
        .expect("a connection");
    assert!(
        matches!(tcp.pump().input_wait(), Some(WaitOn::Socket(_))),
        "the wait names the socket, whose receive completes on the session's port"
    );
    let udp = links
        .open_initiator(Locator::udp(SocketAddr::new(LOOPBACK, port)))
        .expect("a datagram socket");
    assert!(
        matches!(udp.pump().input_wait(), Some(WaitOn::Socket(_))),
        "a datagram socket gives one too"
    );
}
