// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multicast sockets on the host's own kernel, each option read back from it, and the two waits
//! a runtime that polls asks it for. A test that joins on no interface enters a network of its own:
//! such a join takes the host's route to the group, which the network a lane runs its tests in has
//! none of.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
use wz_host_net::multicast::{
    bind_joined, bind_sender, raw_handle, wait_readable, wait_writable, RxBind, SocketConfig,
};

/// A group nothing else on this host is expected to use, so two cases in one test binary do not
/// collide on the membership.
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 91, 32);

/// A multicast datagram's reach is its TTL, and the OS default is 1 — one subnet. zenoh exposes
/// the knob as the locator config key `ttl`, set on the sending socket
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `ucast_sock.set_multicast_ttl_v4(ttl)`);
/// without it no deployment could reach past its own subnet by any route. Read back from the
/// kernel, in both arms.
#[test]
fn a_joined_socket_leaves_the_local_subnet_only_when_asked() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_joined_socket_leaves_the_local_subnet_only_when_asked),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let default = bind_joined(
        IpAddr::V4(GROUP),
        0,
        &SocketConfig::default(),
        RxBind::Wildcard,
    )
    .expect("bind the group");
    assert_eq!(
        default.socket.multicast_ttl_v4().expect("read ttl"),
        1,
        "the default is the single-subnet one, which is why the knob has to exist"
    );
    assert_eq!(
        default.peer.ip(),
        IpAddr::V4(GROUP),
        "datagrams go to the group"
    );

    let asked = bind_joined(
        IpAddr::V4(GROUP),
        0,
        &SocketConfig {
            ttl: Some(8),
            ..Default::default()
        },
        RxBind::Wildcard,
    )
    .expect("bind the group with a ttl");
    assert_eq!(
        asked.socket.multicast_ttl_v4().expect("read ttl"),
        8,
        "a requested ttl must reach the socket, or the config key is decoration"
    );
}

/// The send-only half carries the hop limit too: zenoh sets the TTL on its `ucast_sock`, the
/// SENDING socket, so a hop limit that only reached the bidirectional constructor would leave the
/// one path that exists to send unbounded by it.
#[test]
fn the_send_only_half_carries_the_hop_limit_too() {
    let sender = bind_sender(
        IpAddr::V4(GROUP),
        7446,
        &SocketConfig {
            ttl: Some(5),
            ..Default::default()
        },
        false,
    )
    .expect("bind a sender");
    assert_eq!(sender.socket.multicast_ttl_v4().expect("read ttl"), 5);
}

/// A scouting socket reads on the group address itself, where a socket may be bound to one (unix),
/// and a multicast link on the wildcard.
#[test]
#[cfg(unix)]
fn a_scouting_socket_binds_the_group_and_a_link_the_wildcard() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_scouting_socket_binds_the_group_and_a_link_the_wildcard),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let scouting = bind_joined(
        IpAddr::V4(GROUP),
        0,
        &SocketConfig::default(),
        RxBind::Group,
    )
    .expect("bind the group as a scout does");
    let local = scouting
        .socket
        .local_addr()
        .expect("addr")
        .as_socket()
        .expect("an IP socket");
    assert_eq!(local.ip(), IpAddr::V4(GROUP));

    let link = bind_joined(
        IpAddr::V4(GROUP),
        0,
        &SocketConfig::default(),
        RxBind::Wildcard,
    )
    .expect("bind the group as a link does");
    let local = link
        .socket
        .local_addr()
        .expect("addr")
        .as_socket()
        .expect("an IP socket");
    assert!(
        local.ip().is_unspecified(),
        "a link binds the wildcard: {local}"
    );
}

/// A joined socket bound to the wildcard reads each datagram with its destination and keeps its
/// group's alone; one bound to its group reads none, the bind keeping it to the group: a link on
/// every host, a scouting socket on Windows, and not a scouting socket on unix. Turned red by a
/// scouting socket on Windows that keeps every datagram of its port (`told` `None`), a rule that
/// keeps a datagram sent to an address of the host or to another group, or a scouting socket on
/// unix that is asked for what its bind already says.
#[test]
#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    windows
))]
fn a_wildcard_bound_socket_keeps_its_group_by_destination() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_wildcard_bound_socket_keeps_its_group_by_destination),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    use wz_dgram_dest::Arrival;
    let to = |address: Ipv4Addr| Arrival {
        len: 1,
        from: SocketAddr::from((Ipv4Addr::LOCALHOST, 9)),
        cut: false,
        to: Some(IpAddr::V4(address)),
        interface: None,
    };
    let other = Ipv4Addr::new(239, 255, 91, 33);
    for rx_bind in [RxBind::Group, RxBind::Wildcard] {
        let bound = bind_joined(IpAddr::V4(GROUP), 0, &SocketConfig::default(), rx_bind)
            .expect("bind and join");
        let local = bound
            .socket
            .local_addr()
            .expect("addr")
            .as_socket()
            .expect("an IP socket");
        match (local.ip().is_unspecified(), &bound.told) {
            (true, Some((_, keeps))) => {
                assert!(keeps.keeps(&to(GROUP)), "{rx_bind:?}: its group");
                assert!(
                    !keeps.keeps(&to(Ipv4Addr::LOCALHOST)),
                    "{rx_bind:?}: an address of the host"
                );
                assert!(!keeps.keeps(&to(other)), "{rx_bind:?}: another group");
            }
            (false, None) => assert!(
                cfg!(unix) && rx_bind == RxBind::Group,
                "only a unix scouting socket is bound to its group: {local}"
            ),
            (bound_wildcard, told) => panic!(
                "{rx_bind:?} at {local} (wildcard: {bound_wildcard}) reads destinations: {}",
                told.is_some()
            ),
        }
    }
}

/// On the wire: a link socket with no `#iface=` leaves by the interface the choice names, read
/// back from the kernel -- the egress half. The expectation is derived the way the product
/// derives it, from the live list, so a host whose first interface is anything at all passes only
/// when the socket really took it. A sender that is not a link is left to the kernel.
#[test]
#[cfg(target_os = "linux")]
fn an_unpinned_link_leaves_by_the_chosen_interface_and_a_scout_does_not() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(an_unpinned_link_leaves_by_the_chosen_interface_and_a_scout_does_not),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let expected = wz_host_net::link_interfaces::unicast_addresses_of_multicast_interfaces()
        .and_then(|ips| {
            ips.into_iter().find_map(|ip| match ip {
                IpAddr::V4(a) if !a.is_loopback() => Some(a),
                _ => None,
            })
        })
        .unwrap_or(Ipv4Addr::UNSPECIFIED);

    let joined = bind_joined(
        IpAddr::V4(GROUP),
        0,
        &SocketConfig::default(),
        RxBind::Wildcard,
    )
    .expect("bind the link's receiving half");
    assert_eq!(
        joined
            .socket
            .multicast_if_v4()
            .expect("read IP_MULTICAST_IF"),
        expected
    );

    let link = bind_sender(IpAddr::V4(GROUP), 0, &SocketConfig::default(), true)
        .expect("bind the link's send half");
    assert_eq!(
        link.socket.multicast_if_v4().expect("read IP_MULTICAST_IF"),
        expected
    );

    let scout_like = bind_sender(IpAddr::V4(GROUP), 0, &SocketConfig::default(), false)
        .expect("bind a plain sender");
    assert_eq!(
        scout_like
            .socket
            .multicast_if_v4()
            .expect("read IP_MULTICAST_IF"),
        Ipv4Addr::UNSPECIFIED,
        "a sender that is not a link is left to the kernel"
    );
}

/// A scouting socket goes on past an IPv4 membership the kernel refuses, as upstream's does, and a
/// multicast link does not.
///
/// The refusal is made by asking for more memberships than one socket may hold: Linux refuses the
/// ones past `net.ipv4.igmp_max_memberships` (20 by default) with `ENOBUFS`. It is a refusal of
/// the same call a host with no default route meets with `ENODEV` when the join is made on
/// `INADDR_ANY`. Before the skip a scout and a responder on such a host failed their whole bind,
/// and the real pico and zenoh found routers where wz found none.
///
/// Linux only, because the limit is: macOS grows a socket's membership table to 4095, so the
/// premise would not be made there. The count is read from the host's own sysctl, so a tuned host
/// is crowded past its limit too.
#[test]
#[cfg(target_os = "linux")]
fn a_scouting_socket_goes_on_past_a_membership_the_kernel_refuses() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_scouting_socket_goes_on_past_a_membership_the_kernel_refuses),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let limit: usize = std::fs::read_to_string("/proc/sys/net/ipv4/igmp_max_memberships")
        .expect("the host's IPv4 membership limit")
        .trim()
        .parse()
        .expect("the limit is a number");
    // The group itself and one more than the limit: past it by two.
    let first = u32::from(Ipv4Addr::new(239, 1, 0, 1));
    let extra: Vec<IpAddr> = (0..=limit)
        .map(|n| IpAddr::V4(Ipv4Addr::from(first + n as u32)))
        .collect();
    let crowded = SocketConfig {
        extra_joins: &extra,
        ..Default::default()
    };
    assert!(
        bind_joined(IpAddr::V4(GROUP), 0, &crowded, RxBind::Wildcard).is_err(),
        "the premise: the kernel refuses a membership past its limit, and a multicast LINK keeps \
         that refusal"
    );
    bind_joined(IpAddr::V4(GROUP), 0, &crowded, RxBind::Group)
        .expect("a scouting socket binds and joins what it can, as upstream's does");
}

/// On the sockets: with the policy on a link's two halves are refused when the locator chose no
/// interface, scouting sockets are not links and are not refused, and with the policy off the same
/// link opens as it always did. A link that chose an interface opens in both arms, so the refusal
/// is the missing choice and not the policy refusing every link.
#[test]
fn a_link_with_no_interface_is_refused_when_the_policy_asks_and_scouting_is_not() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(
            a_link_with_no_interface_is_refused_when_the_policy_asks_and_scouting_is_not
        ),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let on = SocketConfig {
        link_requires_iface: true,
        ..Default::default()
    };
    let group = IpAddr::V4(GROUP);

    let err = bind_joined(group, 0, &on, RxBind::Wildcard)
        .expect_err("the receiving half of a link with no interface is refused");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");
    let err = bind_sender(group, 0, &on, true)
        .expect_err("the send half of a link with no interface is refused");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");

    bind_joined(group, 0, &on, RxBind::Group).expect("a scouting socket is not a link");
    bind_sender(group, 0, &on, false).expect("a plain sender is not a link");

    bind_joined(group, 0, &SocketConfig::default(), RxBind::Wildcard)
        .expect("with the policy off the link opens on upstream's interface");
    bind_sender(group, 0, &SocketConfig::default(), true)
        .expect("with the policy off the send half opens on upstream's interface");
}

/// The other half of the refusal: a link whose locator chose an interface opens with the policy
/// on. The interface is an address of the network the test enters, read live.
#[test]
#[cfg(all(target_os = "linux", feature = "locator-iface"))]
fn a_link_that_chose_an_interface_opens_with_the_policy_on() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_link_that_chose_an_interface_opens_with_the_policy_on),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let own = wz_host_net::link_interfaces::unicast_addresses_of_multicast_interfaces()
        .and_then(|ips| {
            ips.into_iter().find_map(|ip| match ip {
                IpAddr::V4(a) if !a.is_loopback() => Some(a),
                _ => None,
            })
        })
        .expect("the network has an interface that carries multicast");
    let named = own.to_string();
    let on = SocketConfig {
        iface: Some(&named),
        link_requires_iface: true,
        ..Default::default()
    };
    let joined = bind_joined(IpAddr::V4(GROUP), 0, &on, RxBind::Wildcard)
        .expect("a link that named its interface is not refused");
    assert_eq!(
        joined
            .socket
            .multicast_if_v4()
            .expect("read IP_MULTICAST_IF"),
        own
    );
    let sender = bind_sender(IpAddr::V4(GROUP), 0, &on, true)
        .expect("the send half of a link that named its interface is not refused");
    assert_eq!(
        sender
            .socket
            .multicast_if_v4()
            .expect("read IP_MULTICAST_IF"),
        own
    );
}

/// A link's `#bind=` address chooses its egress as well as its source, as upstream's `ucast_sock`
/// sets `IP_MULTICAST_IF` to the local address it binds
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `.set_multicast_if_v4(addr)`); the link
/// used to leave by the first interface address whatever `#bind=` named. Read back from the
/// kernel. Linux only, whose `IP_MULTICAST_IF` takes the loopback address.
#[test]
#[cfg(target_os = "linux")]
fn a_link_bound_by_bind_leaves_by_the_address_it_binds() {
    let cfg = SocketConfig {
        bind: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))),
        ..Default::default()
    };
    let link = bind_sender(IpAddr::V4(GROUP), 0, &cfg, true).expect("bind the link's send half");
    assert_eq!(
        link.socket.multicast_if_v4().expect("read IP_MULTICAST_IF"),
        Ipv4Addr::LOCALHOST
    );
    let bound = link
        .socket
        .local_addr()
        .expect("the bound address")
        .as_socket()
        .expect("an inet address");
    assert_eq!(bound.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));

    // CONTROL: a sender that is not a link keeps `#iface=` or the kernel's choice, whatever it
    // binds.
    let plain = bind_sender(IpAddr::V4(GROUP), 0, &cfg, false).expect("bind a plain sender");
    assert_eq!(
        plain
            .socket
            .multicast_if_v4()
            .expect("read IP_MULTICAST_IF"),
        Ipv4Addr::UNSPECIFIED
    );
}

/// `#dscp=` marks a socket in the option of the group's family, with the value as written: the
/// kernel reads back what was set, on an IPv4 socket as `IP_TOS` and on an IPv6 one as
/// `IPV6_TCLASS` (the IPv6 half only where the host opens an IPv6 socket at all).
#[cfg(target_os = "linux")]
#[test]
fn a_traffic_class_is_set_in_the_option_of_the_groups_family() {
    use socket2::{Domain, Protocol, Socket, Type};
    use std::net::Ipv6Addr;
    use wz_host_net::multicast::mark_traffic_class;

    let v4 = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).expect("an IPv4 socket");
    mark_traffic_class(&v4, &SocketAddr::from((GROUP, 0)), 0x28).expect("IP_TOS is set");
    assert_eq!(v4.tos_v4().expect("IP_TOS reads back"), 0x28);
    if let Ok(v6) = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP)) {
        let group = SocketAddr::from((Ipv6Addr::new(0xff05, 0, 0, 0, 0, 0, 0x7a, 0x7703), 0));
        mark_traffic_class(&v6, &group, 0x28).expect("IPV6_TCLASS is set");
        assert_eq!(v6.tclass_v6().expect("IPV6_TCLASS reads back"), 0x28);
    }
}

/// A datagram socket whose send buffer has room is writable: the wait answers `true`, where the end
/// of its time answers `false`. Turned red by a wait for another event of the socket.
#[test]
fn a_socket_with_room_is_writable_at_once() {
    // The wait ends: nothing was sent from the socket, so the kernel has room in it.
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a socket");
    assert!(wait_writable(&socket, 5_000_000), "a socket with room");
}

/// A wait for input over two sockets ends at its time while neither has a datagram, and with the
/// datagram once one of them has. A wait that asked for the first socket alone never ends.
#[cfg(any(unix, windows))]
#[test]
fn a_wait_for_input_returns_once_any_socket_has_a_datagram() {
    // The first wait ends at its millisecond, and the second, whose time is days, with the datagram
    // the kernel queued before it.
    let quiet = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a socket");
    let reader = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a socket");
    let handles = [
        raw_handle(&quiet).expect("a handle"),
        raw_handle(&reader).expect("a handle"),
    ];
    wait_readable(&handles, 1);
    quiet
        .send_to(b"datagram", reader.local_addr().expect("its address"))
        .expect("sent");
    wait_readable(&handles, u32::MAX);
    let mut read = [0; 16];
    let (len, from) = reader.recv_from(&mut read).expect("the datagram");
    assert_eq!(&read[..len], b"datagram");
    assert_eq!(from, quiet.local_addr().expect("its address"));
}
