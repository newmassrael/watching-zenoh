// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Open-debt item 902 -- an interface that goes away takes its datagram link with
//! it, and the link says so, instead of leaving the session to its lease.
//!
//! # The premise, measured here rather than recited
//!
//! A datagram socket has no connection to lose. Remove the device a UDP link
//! runs over and the kernel gives the READ half nothing: `recvfrom` just does not
//! return. It is the WRITE half that fails, with `ENODEV` or `ENETUNREACH`, or
//! another code of a source address the host no longer holds. The link's loss used to be reported only from the read half, so neither the
//! multicast group link nor a unicast UDP link ever reported an interface loss:
//! the group session kept its peers until their leases expired and a unicast
//! session ran on to its own lease, with the writer task logging a failure that
//! nothing listened to. Upstream ends the transport at the first failed write as
//! it does at the first failed read (`io/zenoh-transport/src/multicast/link.rs`
//! @ `tracing::debug!("TX task failed: {}", e);`).
//!
//! Each leg asserts the premise first, in the same run: after the device is
//! removed the read half stays silent. A leg that skipped that would pass for a
//! stack whose `recvfrom` DOES fail, which is not the case this repairs.
//!
//! Both legs run the cooperative engine's own pieces over the host's sockets: the
//! group leg a group's transport as a session's group face holds it, whose carrier
//! is what the group drive reads to end the link; the dial leg the host's datagram
//! socket a UDP link sends through, and the one table of refused datagram sends the
//! link reads its refusal by, where `None` ends the link's writer.
//!
//! The two answer the loss apart. A group's membership is the interface's: it goes with
//! it, and the joined socket hears nothing even of the one made in its place, so once the
//! address is back there a half that is told no group to lay the link by, as here, loses it
//! and the group is joined again; until then there is nowhere to join. A session's half is
//! told its group and lays the link again (`GroupReceive::look_at_interface`). A dialled link's socket is bound to no interface:
//! it sends again as soon as a route is back, so the refused datagram alone is lost, and
//! a peer that stays away is the lease's to end.
//!
//! # What this does not witness
//!
//! The re-join that follows a lost group link is witnessed by its own tests and,
//! in a process over a removed and re-attached interface, by
//! `wz_ap_demo_group_rejoin_netns`; this leg ends where the group's carrier is
//! down, which the group drive reads as the end of the link.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::thread;
use std::time::{Duration, Instant};

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{netns_privileged, NetnsPair};
use wz_runtime_coop::datagram_loss::DatagramLoss;
use wz_runtime_coop::group_transport::{
    GroupHalves, GroupReceive, GroupRx, GroupSend, GroupTransport, InterfaceLook, LookedAt,
};
use wz_runtime_coop::udp_link::{DatagramSocket, UDP_RX_CAPACITY};
use wz_runtime_posix::host::UdpSocket;
use wz_runtime_posix::multicast::{bind_link, HostGroupTransport, Loopback, SocketConfig};

/// An organization-local group no other lane, test or zenoh default binds.
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 73, 41);
/// A port no other multicast lane binds.
const GROUP_PORT: u16 = 17492;

const GROUP_HOST_CIDR: &str = "10.251.14.1/30";
const GROUP_PEER_CIDR: &str = "10.251.14.2/30";
const GROUP_HOST_ADDR: &str = "10.251.14.1";

const DIAL_HOST_CIDR: &str = "10.251.15.1/30";
const DIAL_PEER_CIDR: &str = "10.251.15.2/30";
const DIAL_PEER_ADDR: Ipv4Addr = Ipv4Addr::new(10, 251, 15, 2);

/// How long a silent half is watched to be sure it is silent.
const SILENT_FOR: Duration = Duration::from_millis(600);
/// How long a member is given to read a datagram another member sent over the veth.
const ARRIVES_WITHIN: Duration = Duration::from_secs(5);

/// A member of [`GROUP`] on the veth host end, as a session's group face holds one. The
/// datagram one member sends loops back to the other, wherever the operating system's own
/// setting would not.
fn member() -> GroupHalves<HostGroupTransport<UdpSocket>> {
    let link = bind_link::<UdpSocket>(
        IpAddr::V4(GROUP),
        GROUP_PORT,
        &SocketConfig {
            iface: Some(GROUP_HOST_ADDR),
            loopback: Loopback::On,
            ..SocketConfig::default()
        },
    )
    .expect("join the group on the veth host end");
    let rx = GroupRx::lent_or_own(None, || vec![0; UDP_RX_CAPACITY]);
    let mut halves =
        HostGroupTransport::halves(link.read, link.write, link.group, rx, 1, link.destinations)
            .expect("the heap has room");
    halves.receive.stand_on(link.stands);
    halves
}

/// The next datagram `joined` reads within `within`, or `None`.
fn read(joined: &mut impl GroupReceive, within: Duration) -> Option<Vec<u8>> {
    let deadline = Instant::now() + within;
    let mut got = None;
    while Instant::now() < deadline {
        if joined.recv_with(&mut |bytes, _| got = Some(bytes.to_vec())) {
            return got;
        }
        thread::sleep(Duration::from_millis(10));
    }
    None
}

/// The length of a datagram `socket` reads within [`SILENT_FOR`], or `None`. A failed read
/// breaks the premise these legs rest on, that the read half has nothing to say.
fn read_within_silent_for(socket: &mut UdpSocket) -> Option<usize> {
    let mut buf = [0u8; 64];
    let deadline = Instant::now() + SILENT_FOR;
    while Instant::now() < deadline {
        socket.wait_readable(50);
        match socket.try_recv(&mut buf) {
            Ok(Some(got)) => return Some(got.len),
            Ok(None) => {}
            Err(e) => panic!("the read half reported {e:?}; the premise is that it stays silent"),
        }
    }
    None
}

#[test]
#[ignore = "builds a network namespace in a stack of its own; Layer M runs via --ignored"]
fn in_a_netns_a_group_link_waits_out_its_interface_and_is_lost_once_another_took_its_place() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            in_a_netns_a_group_link_waits_out_its_interface_and_is_lost_once_another_took_its_place
        ),
        &[],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let ns = NetnsPair::up("grplost", GROUP_HOST_CIDR, GROUP_PEER_CIDR);
    let GroupHalves {
        transport: mut watched,
        receive: mut joined,
    } = member();
    let mut other = member();
    assert!(
        watched.open() && other.transport.open(),
        "both members hold their sockets"
    );

    // Up: a write works, and another member reads it, so the link demonstrably
    // carries data before anything is removed.
    assert_eq!(
        other.transport.try_send_to_group(b"before"),
        GroupSend::Sent
    );
    assert_eq!(
        read(&mut joined, ARRIVES_WITHIN).as_deref(),
        Some(&b"before"[..]),
        "the link carries a member's group datagram while up"
    );

    ns.detach();

    // The premise: the read half has nothing to say about a removed interface,
    // and the carrier is still up for it.
    assert_eq!(
        read(&mut joined, SILENT_FOR),
        None,
        "removal must leave the read half silent (that is why the writer is the \
         source of this loss)"
    );
    assert!(
        watched.carrier_up(),
        "nothing ended the link before its next write"
    );

    // The write fails, which loses the datagram and has the interface asked for: it is on no
    // interface of the host, so there is nowhere to join and the link is kept.
    assert_eq!(watched.try_send_to_group(b"after"), GroupSend::Failed);
    let look = InterfaceLook {
        group: None,
        refused: true,
        lays_again: true,
    };
    assert_eq!(
        joined.look_at_interface(look),
        LookedAt::Away,
        "the interface is away"
    );
    assert!(
        watched.carrier_up(),
        "a link whose interface is away is kept for its return"
    );

    // The address is back on another interface, which the link's membership is not of: the link is
    // lost, and a group joined anew carries, while a socket joined before hears none of it: the
    // other member's, whose own link met no refused send, so nothing but its membership keeps it
    // silent.
    ns.reattach();
    assert_eq!(
        joined.look_at_interface(look),
        LookedAt::Stands,
        "it is not away, and no group was named to lay it by"
    );
    assert!(
        !watched.carrier_up(),
        "a group link whose interface another took the place of must be lost"
    );
    let mut anew = member();
    let mut beside = member().transport;
    assert_eq!(beside.try_send_to_group(b"back"), GroupSend::Sent);
    assert_eq!(
        read(&mut anew.receive, ARRIVES_WITHIN).as_deref(),
        Some(&b"back"[..]),
        "CONTROL: a group joined again hears the interface put back"
    );
    assert_eq!(
        read(&mut other.receive, SILENT_FOR),
        None,
        "the membership went with the interface"
    );
}

#[test]
#[ignore = "builds a network namespace in a stack of its own; Layer M runs via --ignored"]
fn in_a_netns_a_dial_link_whose_route_is_removed_loses_that_write_alone_and_sends_once_it_is_back()
{
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            in_a_netns_a_dial_link_whose_route_is_removed_loses_that_write_alone_and_sends_once_it_is_back
        ),
        &[],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    // The claim is about a peer only the veth reaches. The stack is this test's own, made for
    // this run, so the premise is set here: no default route that would carry the write past
    // the removal to a gateway, as the stack's host-shaped default route would.
    let flushed = netns_privileged("ip")
        .args(["-4", "route", "flush", "exact", "0.0.0.0/0"])
        .output_bounded()
        .expect("run ip route flush");
    assert!(
        flushed.status.success(),
        "the stack's default route would not go: {}",
        String::from_utf8_lossy(&flushed.stderr)
    );
    let ns = NetnsPair::up("diallost", DIAL_HOST_CIDR, DIAL_PEER_CIDR);
    let peer = SocketAddr::from((DIAL_PEER_ADDR, 9));
    let mut socket = UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
        .expect("a socket to dial across the veth from");

    // While the route stands a write goes, and nothing comes back: the link is quiet.
    socket
        .send_to(peer, b"before")
        .expect("a write across the veth goes while the route stands");
    assert_eq!(
        read_within_silent_for(&mut socket),
        None,
        "a link nobody answers is quiet"
    );

    ns.detach();

    // The premise, again: the read half stays silent for the removal itself.
    assert_eq!(
        read_within_silent_for(&mut socket),
        None,
        "removal must leave the read half silent"
    );

    // The write is refused by the kernel, and the table reads the refusal as that
    // datagram's loss alone: the same socket sends once the route is back.
    let refused = socket
        .send_to(peer, b"after")
        .expect_err("a write must be refused once its route is gone");
    assert_eq!(
        UdpSocket::lost_datagram(&refused),
        Some(DatagramLoss::Refused),
        "a write refused for want of a route loses its datagram alone: {refused:?}"
    );
    ns.reattach();
    socket
        .send_to(peer, b"back")
        .expect("the same socket sends once its route is back");
}
