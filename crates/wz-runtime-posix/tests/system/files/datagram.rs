// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's datagram sockets as this crate binds, dials and reads them, each answer the kernel's.

#[cfg(unix)]
use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
#[cfg(unix)]
use core::time::Duration;

#[cfg(unix)]
use wz_runtime_coop::locator_text::{read_dial_target, DialTarget};
#[cfg(target_os = "linux")]
use wz_runtime_coop::udp_link::dial_socket;
#[cfg(unix)]
use wz_runtime_coop::udp_link::SERVICE_WAIT_MS;
use wz_runtime_coop::udp_link::{bind_refused, DatagramSocket, Received};
#[cfg(all(feature = "group-own-source-filter", target_os = "linux"))]
use wz_runtime_posix::group::{Hears, MulticastSocket};
use wz_runtime_posix::host;
#[cfg(target_os = "linux")]
use wz_session_core::policy::UdpInterfaceBind;
use wz_session_core::transport_refusal::LinkOpenError;

#[cfg(windows)]
use wz_host_test_support::stall::until;

use super::named::{codes, option, raw, sys};

/// The IPv4 loopback, on a port the kernel picks.
const LOOPBACK: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

/// The IPv6 loopback, on a port the kernel picks.
const LOOPBACK_V6: SocketAddr = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0);

fn pair() -> (host::UdpSocket, host::UdpSocket) {
    (
        host::UdpSocket::bind(LOOPBACK).expect("a first socket"),
        host::UdpSocket::bind(LOOPBACK).expect("a second socket"),
    )
}

/// The datagram `socket` has next, read into `buf`: one was sent to it before the call, which is
/// what ends the wait.
fn received(socket: &mut host::UdpSocket, buf: &mut [u8]) -> Received {
    socket.wait_readable(-1);
    socket
        .try_recv(buf)
        .expect("no error")
        .expect("the datagram sent")
}

/// How long the kernel holds a receive of `socket` that finds nothing.
#[cfg(unix)]
fn receive_timeout(socket: &host::UdpSocket) -> Duration {
    // SAFETY: every field of a `timeval` is an integer, of which zero is a value.
    let mut held: libc::timeval = unsafe { core::mem::zeroed() };
    let mut len = core::mem::size_of::<libc::timeval>() as libc::socklen_t;
    // SAFETY: `held` and `len` are live and writable, and `len` is `held`'s size.
    let rc = unsafe {
        libc::getsockopt(
            raw(socket.input_wait()),
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&mut held as *mut libc::timeval).cast(),
            &mut len,
        )
    };
    assert_eq!(rc, 0, "the kernel reports the timeout");
    Duration::from_secs(held.tv_sec as u64) + Duration::from_micros(held.tv_usec as u64)
}

/// A socket bound to the loopback address is on the host's loopback NIC: the host's list
/// names it and the answer is that the stack could say. Turned red by a socket that leaves
/// the question to the provided answer (undetermined), or a walk that names no interface of an
/// address one holds.
#[cfg(target_os = "linux")]
#[test]
fn a_loopback_socket_is_on_the_loopback_nic() {
    let socket = host::UdpSocket::bind(LOOPBACK).expect("a socket");
    let mut named = Vec::new();
    assert!(
        socket.interfaces_of(socket.local().ip(), &mut |name: &str| {
            named.push(String::from(name));
        }),
        "the host's list was read"
    );
    assert_eq!(named, ["lo"]);
}

/// A socket bound out of the loopback interface is bound to its address of the family asked
/// for, at the port the host chose for a dial, and one out of an interface the host has not, or of no name, is
/// refused before a socket is opened, where zenoh-pico's open fails. Turned red by a bind that
/// leaves the socket on the address it was handed, or binds one for an interface absent.
#[cfg(target_os = "linux")]
#[test]
fn a_socket_bound_out_of_an_interface_holds_its_address() {
    let at = SocketAddr::from(([0, 0, 0, 0], 0));
    let socket = host::UdpSocket::bind_on_interface(at, "lo").expect("the loopback's socket");
    assert_eq!(socket.local().ip(), IpAddr::from([127, 0, 0, 1]));
    assert_ne!(socket.local().port(), 0);
    let v6 = SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0));
    let socket = host::UdpSocket::bind_on_interface(v6, "lo").expect("its IPv6 socket");
    assert_eq!(socket.local().ip(), IpAddr::V6(Ipv6Addr::LOCALHOST));
    for absent in ["wz-no-such-if0", ""] {
        assert!(
            matches!(
                host::UdpSocket::bind_on_interface(at, absent),
                Err(host::NetError::NoInterface)
            ),
            "{absent:?}"
        );
    }
}

/// Under `device` a dial whose endpoint names the loopback binds its socket to that device
/// itself, which the kernel reads back by its name, at the address a dial that names none
/// binds; a device the host has not is refused, a refusal tried again; a dial that names none
/// (the CONTROL) is bound to no device. Turned red by a socket bound out of the device's
/// address, or bound to no device.
#[cfg(target_os = "linux")]
#[test]
fn a_device_dial_binds_its_socket_to_the_device_by_name() {
    let device_of = |socket: &host::UdpSocket| {
        let mut name = [0u8; libc::IFNAMSIZ];
        let mut len = name.len() as libc::socklen_t;
        // SAFETY: `name` holds `len` bytes, and `len` is live for the call.
        let rc = unsafe {
            libc::getsockopt(
                raw(socket.input_wait()),
                libc::SOL_SOCKET,
                libc::SO_BINDTODEVICE,
                name.as_mut_ptr().cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0);
        let end = name.iter().position(|b| *b == 0).unwrap_or(len as usize);
        String::from_utf8_lossy(&name[..end]).into_owned()
    };
    let node = IpAddr::from([0, 0, 0, 0]);
    let held = host::UdpSocket::bind(LOOPBACK).expect("the peer");
    let peer = held.local();
    let named = |name: &str| format!("udp/{peer}#iface={name}");
    let device = UdpInterfaceBind::Device;
    let on_lo =
        dial_socket::<host::UdpSocket>(&(), node, peer, &named("lo"), device).expect("bound to lo");
    assert_eq!(device_of(&on_lo), "lo");
    // Connected, the socket names the address it sends from; a connect to no family undoes
    // that and leaves the one it was bound to.
    // SAFETY: every field of a `sockaddr` is an integer, of which zero is a value.
    let mut nobody: libc::sockaddr = unsafe { core::mem::zeroed() };
    nobody.sa_family = libc::AF_UNSPEC as libc::sa_family_t;
    // SAFETY: `nobody` is a live socket address of the length passed.
    let rc = unsafe {
        libc::connect(
            raw(on_lo.input_wait()),
            &nobody,
            core::mem::size_of::<libc::sockaddr>() as libc::socklen_t,
        )
    };
    assert_eq!(rc, 0);
    assert_eq!(
        on_lo.local().ip(),
        node,
        "on the address a dial naming none binds"
    );
    let plain = dial_socket::<host::UdpSocket>(&(), node, peer, &format!("udp/{peer}"), device)
        .expect("CONTROL");
    assert_eq!(device_of(&plain), "", "CONTROL");
    assert_eq!(
        dial_socket::<host::UdpSocket>(&(), node, peer, &named("wz-no-such-if0"), device).err(),
        Some(LinkOpenError::Exhausted)
    );
    assert_eq!(
        plain.bind_to_device("wz-no-such-if0"),
        Err(host::NetError::BindDevice(libc::ENODEV))
    );
}

/// The socket of a datagram link is placed as its endpoint states, read back from the kernel: a
/// dial's bound to the address it binds by and a port's to the one listened on, each marked, and
/// a connection protocol's socket on the device it names besides, with the mark of its family's own
/// option. An endpoint that states none (the CONTROL) is marked with nothing. What no socket can be
/// placed at is refused. Turned red by a dial that binds where one that names none does, a mark left
/// out (`mark_socket`), or `placed_socket` binding no device.
#[cfg(all(feature = "link-socket-place", target_os = "linux"))]
#[test]
fn a_datagram_socket_is_placed_as_its_endpoint_states() {
    use wz_host_test_support::socket_place::of;
    use wz_runtime_coop::socket_place::SocketPlace;
    use wz_runtime_coop::udp_link::{listen_socket, placed_socket};

    let by = UdpInterfaceBind::Address;
    let port = listen_socket::<host::UdpSocket>(&(), LOOPBACK, "udp/127.0.0.1:0#dscp=0x28", by)
        .expect("a marked port");
    let held = of(raw(port.input_wait()));
    assert_eq!(
        (held.class, SocketAddr::V4(held.local)),
        (0x28, port.local())
    );
    let peer = port.local();
    let node = IpAddr::from([127, 0, 0, 1]);
    let dial = |config: &str| {
        dial_socket::<host::UdpSocket>(&(), node, peer, &format!("udp/{peer}{config}"), by)
    };
    let near = dial("#bind=127.0.0.2:0;dscp=0x50").expect("a dial from an address of its own");
    let held = of(raw(near.input_wait()));
    assert_eq!(
        (held.class, *held.local.ip()),
        (0x50, Ipv4Addr::new(127, 0, 0, 2))
    );
    let plain = of(raw(dial("").expect("CONTROL").input_wait()));
    assert_eq!(
        (plain.class, *plain.local.ip()),
        (0, Ipv4Addr::LOCALHOST),
        "CONTROL"
    );
    for refused in ["#iface=lo;bind=127.0.0.2:0", "#bind=[::1]:0"] {
        assert_eq!(
            dial(refused).err(),
            Some(LinkOpenError::Unsupported),
            "{refused}"
        );
    }

    // A connection protocol's socket, on either family, of the scheme every build here reads.
    let listened = |at, endpoint: &'static str| {
        let place = SocketPlace::listened(endpoint, <host::UdpSocket as DatagramSocket>::resolve);
        placed_socket::<host::UdpSocket>(&(), at, &place.expect("a place"))
    };
    let socket = listened(LOOPBACK, "udp/127.0.0.1:0#iface=lo;dscp=0x28").expect("placed");
    let held = of(raw(socket.input_wait()));
    assert_eq!((held.device.as_str(), held.class), ("lo", 0x28));
    let socket = listened(LOOPBACK_V6, "udp/[::1]:0#dscp=0x28").expect("placed");
    let class = option(
        raw(socket.input_wait()),
        sys::IPPROTO_IPV6,
        sys::IPV6_TCLASS,
    );
    assert_eq!(class, 0x28, "the IPv6 option");
    assert!(listened(LOOPBACK, "udp/127.0.0.1:0#iface=wz-no-such-if0").is_err());
}

/// A socket on every address, once asked, tells with each datagram the address of the host it was
/// sent to, in either family, whatever address the host would answer from; before it is asked it
/// tells none (the CONTROL). Turned red by a receive that passes over what the host's control
/// messages say, or an ask of another family's option. Needs the host's IPv6 loopback.
#[cfg(all(
    feature = "host-multicast",
    not(feature = "session-slot"),
    any(target_os = "linux", windows)
))]
#[test]
fn a_socket_on_every_address_tells_where_each_datagram_was_sent() {
    let v4 = |last| IpAddr::V4(Ipv4Addr::new(127, 0, 0, last));
    let v6 = IpAddr::V6(Ipv6Addr::LOCALHOST);
    let everywhere_v4 = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    let everywhere_v6 = IpAddr::V6(Ipv6Addr::UNSPECIFIED);
    for (everywhere, near, reached) in [
        (everywhere_v4, LOOPBACK, vec![v4(1), v4(2)]),
        (everywhere_v6, LOOPBACK_V6, vec![v6]),
    ] {
        let mut port = host::UdpSocket::bind(SocketAddr::new(everywhere, 0)).expect("a port");
        let near = host::UdpSocket::bind(near).expect("a sender");
        let told = |port: &mut host::UdpSocket, to: IpAddr| {
            let to = SocketAddr::new(to, port.local().port());
            near.send_to(to, b"x").expect("the loopback takes it");
            let got = received(port, &mut [0u8; 8]);
            assert_eq!((got.len, got.from), (1, near.local()));
            got.to.address()
        };
        assert_eq!(told(&mut port, reached[0]), None, "CONTROL: before it asks");
        port.tell_destinations();
        for to in reached {
            assert_eq!(told(&mut port, to), Some(to));
        }
    }
}

/// A socket on every address sends from the address of the host it is told to, in either family,
/// also one the host's routes would not answer from; told none, its datagram leaves from the
/// route's (the CONTROL). One told to leave from an address the host does not hold is lost alone.
/// Turned red by a send that leaves the source to the routes, or states it in the other family's
/// message. Needs the host's IPv6 loopback.
#[cfg(all(
    feature = "host-multicast",
    not(feature = "session-slot"),
    any(target_os = "linux", windows)
))]
#[test]
fn a_socket_on_every_address_sends_from_the_one_it_is_told() {
    use wz_runtime_coop::datagram_loss::DatagramLoss;
    let v4 = |net, last| IpAddr::V4(Ipv4Addr::new(127, net, 0, last));
    let v6 = IpAddr::V6(Ipv6Addr::LOCALHOST);
    let elsewhere_v4 = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    let elsewhere_v6 = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1));
    let families = [
        (LOOPBACK, vec![v4(77, 5), v4(0, 1)], elsewhere_v4),
        (LOOPBACK_V6, vec![v6], elsewhere_v6),
    ];
    for (near, owns, elsewhere) in families {
        let everywhere = match near {
            SocketAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            SocketAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        };
        let port = host::UdpSocket::bind(SocketAddr::new(everywhere, 0)).expect("a port");
        let mut near = host::UdpSocket::bind(near).expect("a peer");
        let from = |own| SocketAddr::new(own, port.local().port());
        let to = near.local();
        port.send_to(to, b"x").expect("the loopback takes it");
        let routed = received(&mut near, &mut [0u8; 8]).from;
        assert_eq!(routed, from(to.ip()), "CONTROL: told no source");
        for own in owns {
            port.send_from(own, to, b"told")
                .expect("the loopback takes it");
            let got = received(&mut near, &mut [0u8; 8]);
            assert_eq!((got.len, got.from), (4, from(own)));
        }
        let refused = port
            .send_from(elsewhere, to, b"x")
            .expect_err("no address of the host");
        assert_eq!(
            host::UdpSocket::lost_datagram(&refused),
            Some(DatagramLoss::Refused),
            "{refused:?}"
        );
    }
}

/// A datagram sent to a broadcast address reached this host at its own address on that network,
/// which its answer leaves from. Turned red by a receive that tells the broadcast address, which
/// no datagram leaves from.
#[cfg(all(
    feature = "host-multicast",
    not(feature = "session-slot"),
    target_os = "linux"
))]
#[test]
fn a_broadcast_datagram_is_told_as_reaching_the_hosts_own_address() {
    let everywhere = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
    let mut port = host::UdpSocket::bind(everywhere).expect("a port");
    port.tell_destinations();
    let sender = std::net::UdpSocket::bind(LOOPBACK).expect("a sender");
    sender.set_broadcast(true).expect("the option");
    let everyone = (Ipv4Addr::new(127, 255, 255, 255), port.local().port());
    sender
        .send_to(b"x", everyone)
        .expect("the loopback takes it");
    let got = received(&mut port, &mut [0u8; 8]);
    assert_eq!(got.to.address(), Some(LOOPBACK.ip()));
}

/// A dial's socket, bound on every address of the host, names its end by the one its datagrams
/// leave from, which its peer sees them come from. Turned red by a dial that leaves it on every
/// address, or one that asks its host nothing where it does not connect. Needs the host's IPv6
/// loopback.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_dialled_socket_names_the_address_its_datagrams_leave_from() {
    use wz_runtime_coop::udp_link::dialled_socket;
    let everywhere = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    for at in [LOOPBACK, LOOPBACK_V6] {
        let mut peer = host::UdpSocket::bind(at).expect("a peer");
        let near =
            dialled_socket::<host::UdpSocket>(&(), everywhere, peer.local()).expect("a dial");
        near.send_to(peer.local(), b"x")
            .expect("the loopback takes it");
        let seen = received(&mut peer, &mut [0u8; 8]).from;
        assert_eq!(near.local_toward(peer.local()), seen);
        assert_eq!(seen.ip(), at.ip(), "CONTROL: the loopback");
    }
}

/// A dialled socket is connected to its peer: it is handed the peer's datagram and not a
/// stranger's, which the kernel drops. A port unreachable the peer's host answers once the
/// peer takes no more is the end of that datagram alone: the receive that meets it reads nothing,
/// and the send that meets it, which the kernel took nothing of, is made again and reaches the peer
/// that is back. Turned red by a dial that leaves the socket unconnected (the stranger's datagram is
/// read), by a send that reports the refusal or answers it as sent (`host::UdpSocket::send_to`), or
/// by a receive that reads it as the socket's failure (`host::UdpSocket::recv_waiting`).
#[cfg(target_os = "linux")]
#[test]
fn a_dialled_socket_hears_its_peer_alone_and_reads_a_refusal_as_a_lost_datagram() {
    let mut peer = host::UdpSocket::bind(LOOPBACK).expect("the peer");
    let stranger = host::UdpSocket::bind(LOOPBACK).expect("a stranger");
    let node = IpAddr::from([127, 0, 0, 1]);
    let to = peer.local();
    let mut dialled = dial_socket::<host::UdpSocket>(
        &(),
        node,
        to,
        &format!("udp/{to}"),
        UdpInterfaceBind::Address,
    )
    .expect("dialled");
    let mut buf = [0u8; 16];
    stranger.send_to(dialled.local(), b"stray").expect("sent");
    peer.send_to(dialled.local(), b"peer").expect("sent");
    let got = received(&mut dialled, &mut buf);
    assert_eq!((&buf[..got.len], got.from), (&b"peer"[..], to));
    assert_eq!(
        dialled.try_recv(&mut buf).expect("a receive"),
        None,
        "the stranger's datagram never reached the socket"
    );

    // The peer keeps its port and hears the stranger alone from here, so the kernel answers what
    // the dialled socket sends there as a port nobody holds, and no other test is handed it.
    peer.connect(stranger.local()).expect("connected elsewhere");
    dialled.send_to(to, b"one").expect("the first send goes");
    // It ends: the refusal is an error of the socket, which a wait for input ends on.
    dialled.wait_readable(-1);
    assert_eq!(
        dialled
            .try_recv(&mut buf)
            .expect("a refusal the receive meets is no failure"),
        None
    );
    dialled.send_to(to, b"two").expect("the next send goes");
    dialled.wait_readable(-1);
    peer.connect(dialled.local()).expect("the peer is back");
    dialled
        .send_to(to, b"three")
        .expect("a refusal the send meets is no failure");
    assert_eq!(
        dialled.try_recv(&mut buf).expect("a receive"),
        None,
        "the send took the refusal"
    );
    let heard = peer
        .try_recv(&mut buf)
        .expect("a receive")
        .expect("the datagram whose send met the refusal is sent");
    assert_eq!(
        buf.get(..heard.len),
        Some(&b"three"[..]),
        "and the one before it is lost"
    );
}

/// The host's resolver answers `localhost` with its loopback addresses, each at the port the
/// name is dialled at, and the answer is cut at the room it is given; an answer given no room
/// is none. Turned red by an address answered at the wrong port or past the room, or by a
/// resolver not asked.
#[cfg(unix)]
#[test]
fn the_host_resolver_answers_a_name_with_its_addresses() {
    let held = host::UdpSocket::bind(LOOPBACK).expect("a port");
    let port = held.local().port();
    let dialled = format!("tcp/localhost:{port}");
    let Ok(DialTarget::Named(name)) = read_dial_target(&dialled, true) else {
        panic!("localhost names a host");
    };
    let unset = SocketAddr::from(([0, 0, 0, 0], 0));
    let mut found = [unset; 4];
    let count = host::UdpSocket::resolve(&name, &mut found);
    assert!(count >= 1, "localhost resolves");
    let answered = found.get(..count).expect("the count is within the room");
    for at in answered {
        assert!(at.ip().is_loopback(), "{at}");
        assert_eq!(at.port(), port, "{at}");
    }
    let mut one = [unset; 1];
    assert_eq!(host::UdpSocket::resolve(&name, &mut one), 1);
    assert_eq!(one.first().map(SocketAddr::port), Some(port));
    assert_eq!(host::UdpSocket::resolve(&name, &mut []), 0);
}

/// A datagram between two IPv6 sockets is taken with its source, and the source is the
/// sender's own end, as a link compares it. Needs the host's IPv6 loopback.
#[test]
fn an_ipv6_datagram_is_taken_with_its_source() {
    let a = host::UdpSocket::bind(LOOPBACK_V6).expect("an IPv6 socket");
    let mut b = host::UdpSocket::bind(LOOPBACK_V6).expect("a second IPv6 socket");
    assert_eq!(b.local().ip(), LOOPBACK_V6.ip());
    assert_ne!(b.local().port(), 0, "the locator must name a real port");
    a.send_to(b.local(), b"ping6").expect("a send");
    let mut buf = [0u8; 16];
    let Received { len, from: src, .. } = received(&mut b, &mut buf);
    assert_eq!(&buf[..len], b"ping6");
    assert_eq!(src, a.local(), "the source is the sender's end");
}

/// A bind of a port another socket holds is refused as that, kept apart from a stack with no
/// socket to give and from a family the kernel lacks. CONTROL: a descriptor the process has no
/// more of is `Exhausted`. Turned red by a refusal that names every failed bind one way.
#[test]
fn a_port_another_socket_holds_is_refused_as_in_use() {
    let first = host::UdpSocket::bind(LOOPBACK).expect("a socket");
    let taken = host::UdpSocket::bind(first.local())
        .err()
        .expect("the port is held");
    assert_eq!(
        bind_refused::<host::UdpSocket>(taken),
        LinkOpenError::AddressInUse
    );
    assert_eq!(
        bind_refused::<host::UdpSocket>(host::NetError::Socket(codes::NO_MORE_SOCKETS)),
        LinkOpenError::Exhausted,
        "CONTROL: no descriptor left"
    );
    assert_eq!(
        bind_refused::<host::UdpSocket>(host::NetError::Socket(codes::NO_FAMILY)),
        LinkOpenError::Unsupported
    );
}

/// The hop limit is set in the option of the socket's family, and read back from it.
#[test]
fn the_hop_limit_is_the_option_of_the_sockets_family() {
    let v4 = host::UdpSocket::bind(LOOPBACK).expect("an IPv4 socket");
    v4.set_multicast_hops(4).expect("a hop limit");
    assert_eq!(
        option(raw(v4.input_wait()), sys::IPPROTO_IP, sys::IP_MULTICAST_TTL),
        4
    );
    let v6 = host::UdpSocket::bind(LOOPBACK_V6).expect("an IPv6 socket");
    v6.set_multicast_hops(6).expect("a hop limit");
    assert_eq!(
        option(
            raw(v6.input_wait()),
            sys::IPPROTO_IPV6,
            sys::IPV6_MULTICAST_HOPS
        ),
        6
    );
}

#[test]
fn a_bind_on_port_zero_names_the_port_the_kernel_chose() {
    let socket = host::UdpSocket::bind(LOOPBACK).expect("a socket");
    assert_eq!(socket.local().ip(), LOOPBACK.ip());
    assert_ne!(
        socket.local().port(),
        0,
        "the locator must name a real port"
    );
}

/// Red when a socket keeps the address it was bound to: the unspecified one reaches no peer.
#[cfg(unix)]
#[test]
fn a_connected_socket_names_the_address_its_datagrams_leave_from() {
    let (far, _) = pair();
    let any = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    let near = host::UdpSocket::bind(any).expect("a socket");
    let bound = near.local();
    assert_eq!(bound.ip(), any.ip());
    near.connect(far.local()).expect("connected");
    assert_eq!(near.local(), SocketAddr::new(LOOPBACK.ip(), bound.port()));
}

#[test]
fn a_datagram_sent_to_a_socket_is_taken_with_its_source() {
    let (a, mut b) = pair();
    a.send_to(b.local(), b"ping").expect("a send");
    let mut buf = [0u8; 16];
    let Received { len, from: src, .. } = received(&mut b, &mut buf);
    assert_eq!(&buf[..len], b"ping");
    assert_eq!(
        src,
        a.local(),
        "the source is the sender's address and port"
    );
}

/// A socket with nothing queued answers so both ways, and the receive that waits does so for the
/// time the socket was bound with, the one a link's step waits, which the kernel reads back.
/// Turned red by a bind that leaves the receive with no timeout.
#[cfg(unix)]
#[test]
fn a_quiet_socket_answers_nothing_yet_both_ways_for_the_time_it_was_bound_with() {
    let mut socket = host::UdpSocket::bind(LOOPBACK).expect("a socket");
    let mut buf = [0u8; 16];
    assert_eq!(socket.try_recv(&mut buf), Ok(None));
    let asked = Duration::from_millis(SERVICE_WAIT_MS as u64);
    let held = receive_timeout(&socket);
    // The kernel holds it in ticks of its timer, of ten milliseconds at the longest.
    assert!(
        (asked..=asked + Duration::from_millis(10)).contains(&held),
        "the kernel holds {held:?} of {asked:?}"
    );
    assert_eq!(socket.recv_waiting(&mut buf), Ok(None));
}

#[test]
fn a_queued_datagram_is_taken_without_waiting() {
    let (a, mut b) = pair();
    a.send_to(b.local(), b"now").expect("a send");
    // It ends at the datagram sent; then ask without waiting.
    b.wait_readable(-1);
    let mut buf = [0u8; 16];
    let Received { len, .. } = b
        .try_recv(&mut buf)
        .expect("no error")
        .expect("a queued datagram");
    assert_eq!(&buf[..len], b"now");
    assert_eq!(b.try_recv(&mut buf), Ok(None), "and then nothing");
}

/// A longer receive timeout is the kernel's from then on, and a datagram ends the receive that
/// waits under it: the hour it was given is longer than this test. Turned red by a timeout set
/// in another unit, or not set.
#[cfg(unix)]
#[test]
fn a_longer_receive_timeout_is_taken_and_a_datagram_still_ends_the_wait() {
    const HOUR_MS: c_int = 3_600_000;
    let (a, mut b) = pair();
    assert!(b.set_receive_timeout(HOUR_MS), "the kernel takes an hour");
    assert_eq!(receive_timeout(&b).as_millis(), HOUR_MS as u128);
    // It ends: the datagram is sent before the receive is asked.
    a.send_to(b.local(), b"early").expect("a send");
    let mut buf = [0u8; 16];
    let Received { len, .. } = b
        .recv_waiting(&mut buf)
        .expect("no error")
        .expect("the datagram");
    assert_eq!(&buf[..len], b"early");
}

/// A socket that has the kernel drop what one socket sent never receives it, and still receives
/// what another socket sent: the member's datagram is the first its receive finds, with nothing
/// queued behind it. The CONTROL is the same two sends to a socket with no filter, whose first
/// datagram is the own one. Turned red by a filter the kernel refuses
/// (`host::UdpSocket::hear`), or one that drops the member's datagram too.
#[cfg(all(feature = "group-own-source-filter", target_os = "linux"))]
#[test]
fn the_kernel_drops_what_the_own_socket_sent_and_keeps_a_members() {
    let own = host::UdpSocket::bind(LOOPBACK_V6).expect("the own socket");
    let member = host::UdpSocket::bind(LOOPBACK_V6).expect("a member's socket");
    let mut plain = host::UdpSocket::bind(LOOPBACK_V6).expect("a socket with no filter");
    let mut filtered = host::UdpSocket::bind(LOOPBACK_V6).expect("a filtered socket");
    let hears = Hears {
        group: IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0x4321)),
        joins: &[],
        on: None,
        own: Some(own.local()),
    };
    assert!(
        MulticastSocket::hear(&filtered, &hears),
        "the kernel takes the filter"
    );
    for to in [plain.local(), filtered.local()] {
        own.send_to(to, b"own").expect("a send");
        member.send_to(to, b"member").expect("a send");
    }
    let mut buf = [0u8; 16];
    let Received { len, from, .. } = received(&mut plain, &mut buf);
    assert_eq!(
        (&buf[..len], from),
        (&b"own"[..], own.local()),
        "CONTROL: the own datagram comes first"
    );
    let Received { len, from, .. } = received(&mut filtered, &mut buf);
    assert_eq!(
        (&buf[..len], from),
        (&b"member"[..], member.local()),
        "the own datagram was dropped"
    );
    assert_eq!(
        filtered.try_recv(&mut buf),
        Ok(None),
        "and nothing is queued behind it"
    );
}

/// A datagram longer than the buffer is the buffer's length and told cut, in the one receive
/// that took it (`MSG_TRUNC` in the header's flags), and one that fits after it is whole, so a
/// link counts the first and reads none of it. Turned red by a receive that reads the cut from
/// anything but the kernel's flags, or that leaves it out.
#[test]
fn a_datagram_longer_than_the_buffer_is_told_cut_to_it() {
    let (a, mut b) = pair();
    a.send_to(b.local(), b"0123456789").expect("a send");
    a.send_to(b.local(), b"0123").expect("a send");
    let mut buf = [0u8; 4];
    assert_eq!(
        received(&mut b, &mut buf),
        Received::cut_to(4, a.local()),
        "the longer datagram, cut to the buffer"
    );
    assert_eq!(&buf, b"0123");
    assert_eq!(
        received(&mut b, &mut buf),
        Received::whole(4, a.local()),
        "one exactly as long as the buffer is whole"
    );
}

/// A datagram one byte past the zenoh preset's MTU, read into the buffer a link of that preset
/// receives into, is told cut, so the link refuses it, a handshake message as any other; one of
/// exactly the MTU is whole (the CONTROL). Linux alone: a macOS socket sends no datagram past
/// its `net.inet.udp.maxdgram` of 9,216 bytes. Turned red by a buffer other than the MTU, or
/// an MTU other than zenoh's.
#[cfg(target_os = "linux")]
#[test]
fn a_datagram_past_the_zenoh_mtu_is_told_cut_and_one_of_it_is_whole() {
    let mtu = usize::from(wz_session_core::link::UDP_MAX_MTU);
    let (a, mut b) = pair();
    let mut buf = vec![0u8; wz_runtime_coop::udp_link::UDP_RX_CAPACITY];
    a.send_to(b.local(), &vec![7u8; mtu + 1])
        .expect("a datagram an IPv4 socket carries");
    assert_eq!(
        received(&mut b, &mut buf),
        Received::cut_to(mtu, a.local()),
        "past the MTU"
    );
    a.send_to(b.local(), &vec![8u8; mtu])
        .expect("CONTROL: a datagram of the MTU");
    assert_eq!(
        received(&mut b, &mut buf),
        Received::whole(mtu, a.local()),
        "CONTROL: the MTU's own length"
    );
}

#[test]
fn binding_a_port_that_is_taken_is_a_bind_error() {
    let first = host::UdpSocket::bind(LOOPBACK).expect("a socket");
    match host::UdpSocket::bind(first.local()) {
        Err(host::NetError::Bind(e)) => assert_eq!(e, codes::IN_USE),
        Err(other) => panic!("a different error: {other:?}"),
        Ok(_) => panic!("a second bind on a taken port must fail"),
    }
}

/// A send to a port nobody holds brings back an unreachable report; with the report turned off, the
/// next receive of the sender takes the datagram queued behind it. CONTROL: a socket the report was
/// left on for, which sends to the port after this one, is told of it, so this one's came before.
#[cfg(windows)]
#[test]
fn an_unreachable_port_does_not_fail_the_senders_next_receive() {
    let (mut a, b) = pair();
    let told = std::net::UdpSocket::bind(LOOPBACK).expect("a socket the report is on for");
    told.set_nonblocking(true).expect("non-blocking");
    let mut buf = [0u8; 16];
    // Each round has a port of its own, so one that another process took costs a round.
    until("the closed port's report", || {
        let closed = host::UdpSocket::bind(LOOPBACK).expect("a socket to close");
        let gone = closed.local();
        drop(closed);
        a.send_to(gone, b"to nobody")
            .expect("a send to a closed port");
        told.send_to(b"to nobody", gone)
            .expect("CONTROL: a send to it");
        told.recv_from(&mut buf)
            .is_err_and(|error| error.raw_os_error() == Some(sys::WSAECONNRESET))
    });
    // It ends: the datagram is sent before the receive is asked.
    b.send_to(a.local(), b"after").expect("a send");
    assert_eq!(
        received(&mut a, &mut buf),
        Received::whole(5, b.local()),
        "the report of the closed port is not a failed read"
    );
    assert_eq!(buf.get(..5), Some(&b"after"[..]));
}
