// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2612 — the ask-side fan-out REACHES an interface the kernel's default route
//! does not, and the single socket it replaced does not.
//!
//! # What was missing, and why the other arms could not supply it
//!
//! R2611 built the fan-out and witnessed it two ways that hold on any host: the
//! set is one socket per offered address, and each socket's egress is the
//! address it was given, read back from `IP_MULTICAST_IF` rather than from the
//! call that set it. Neither says a DATAGRAM leaves by a second interface. That
//! needs a second interface, and a one-NIC runner has none — which is the whole
//! reason this leg lives behind a namespace rather than in the library lane.
//!
//! # Why a veth pair is enough, measured before this file was written
//!
//! `scripts/lib/netns-topology.sh` leaves the HOST end of the pair in this
//! namespace, so the root namespace gains a second `MULTICAST,UP` interface with
//! an address of its own — and it is not the default multicast route. Measured
//! on this tree with plain sockets: a datagram sent with egress pinned to the
//! veth address ARRIVES at a receiver joined for the group via that address, and
//! the identical datagram sent unpinned DOES NOT. So the discrimination this leg
//! needs is a property of the topology, not of anything wz does, and no peer
//! process inside the namespace is required.
//!
//! That is also why the CONTROL is the pre-R2611 behaviour rather than a damaged
//! build: a single group socket on the default route is exactly what wz had, and
//! it must fail to reach the receiver here.
//!
//! The fan-out is the cooperative engine's scouting window over the host's
//! sockets (`wz_runtime_posix::scouting::ScoutMembers`), opened over the
//! interfaces the host lists as the engine's window opens it, and the receiver a
//! group link's joined socket pinned to the veth.
//!
//! # The order of the arms
//!
//! The control runs FIRST. If it ran second, a positive arm that had already put
//! a datagram on the group could not be told from a control that leaked one, and
//! the silence being asserted would be silence after the fact.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use wz_integration_tests::common::NetnsPair;
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_runtime_posix::host::UdpSocket;
use wz_runtime_posix::interfaces::{walk_multicast_interfaces, MulticastInterface};
use wz_runtime_posix::multicast::{bind_link, Loopback, SocketConfig};
use wz_runtime_posix::scouting::ScoutMembers;

/// An organization-local group no other lane, test or zenoh default binds.
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 73, 12);
/// A port no other multicast lane binds.
const PORT: u16 = 7475;
const HOST_CIDR: &str = "10.251.9.1/30";
const PEER_CIDR: &str = "10.251.9.2/30";
/// The host end's address, which is the interface the receiver joins on.
const HOST_ADDR: Ipv4Addr = Ipv4Addr::new(10, 251, 9, 1);

/// What the control sends, and what the fan-out sends. Distinct so a receiver
/// cannot pass an arm on the other arm's datagram.
const CONTROL_BYTES: &[u8] = b"WZ-SCOUT-CONTROL-R2612";
const FANOUT_BYTES: &[u8] = b"WZ-SCOUT-FANOUT-R2612";

/// Long enough that a silent arm is silent for a reason, short enough that the
/// leg does not dominate its lane. The positive arm is on the same host over a
/// veth: it arrives in microseconds or not at all.
const SILENT_BUDGET: Duration = Duration::from_millis(800);
const DELIVERY_BUDGET: Duration = Duration::from_secs(2);

/// The next datagram to arrive at `rx` within `budget`, or `None`.
fn arrives(rx: &mut UdpSocket, budget: Duration) -> Option<Vec<u8>> {
    let mut buf = [0u8; 256];
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        rx.wait_readable(50);
        match rx.try_recv(&mut buf) {
            Ok(Some(got)) => return Some(buf[..got.len].to_vec()),
            Ok(None) => {}
            Err(e) => panic!("the receiver failed a read: {e:?}"),
        }
    }
    None
}

#[test]
#[ignore = "builds a network namespace in a stack of its own; Layer M runs via --ignored"]
fn in_a_netns_the_fan_out_reaches_an_interface_the_default_route_does_not() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            in_a_netns_the_fan_out_reaches_an_interface_the_default_route_does_not
        ),
        &[],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let _ns = NetnsPair::up("scoutfan", HOST_CIDR, PEER_CIDR);

    // The receiver joins the group ONLY through the veth host address, so it
    // hears a datagram only if that datagram left by the veth.
    let host_addr = HOST_ADDR.to_string();
    let mut rx = bind_link::<UdpSocket>(
        IpAddr::V4(GROUP),
        PORT,
        &SocketConfig {
            iface: Some(&host_addr),
            loopback: Loopback::On,
            ..SocketConfig::default()
        },
    )
    .expect("bind the receiver on the veth interface")
    .read;

    // CONTROL, and it is the pre-R2611 product: one group socket, egress by the
    // kernel's default route.
    let single = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .expect("bind the single-socket control");
    single
        .send_to(CONTROL_BYTES, SocketAddr::from((GROUP, PORT)))
        .expect("the control sends");
    assert!(
        arrives(&mut rx, SILENT_BUDGET).is_none(),
        "a Scout on the default route must NOT reach a peer that only the veth \
         can hear — if it does, this host's default multicast route IS the veth \
         and the leg cannot discriminate"
    );

    // POSITIVE: the production enumeration, which now includes the veth.
    let mut locals: Vec<MulticastInterface> = Vec::new();
    assert!(
        walk_multicast_interfaces(false, &mut |local| locals.push(local)),
        "this host lists its interfaces"
    );
    assert!(
        locals.iter().any(|local| local.address == HOST_ADDR),
        "the veth must be IN the enumeration or this leg is not testing the \
         fan-out; got {locals:?}"
    );
    let fan =
        ScoutMembers::<UdpSocket>::open(IpAddr::V4(GROUP), PORT, locals.iter().copied(), false);
    assert_eq!(
        fan.askers(),
        locals.len(),
        "the fan-out must ask on every interface the host lists, the veth among them, \
         not fall back to the group: left out {}",
        fan.left_out()
    );
    assert!(fan.send(FANOUT_BYTES), "the fan-out sends");

    assert_eq!(
        arrives(&mut rx, DELIVERY_BUDGET).as_deref(),
        Some(FANOUT_BYTES),
        "the fan-out's Scout must reach the peer the default route cannot"
    );
}
