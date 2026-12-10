// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The network a lane runs every test in, `isolated` (`lo` alone), and the way out of it a door
//! gives (docs/design/test-fixtures.md, "Network fixtures").
//!
//! A test that opens a group without entering a network of its own must fail there, at the call,
//! and not pass or fail by the host's routes: in the base stack no group has a route, and no
//! device but the loopback is listed. A test that does enter one gets a fresh stack of that
//! network from inside the base one, where every group loops back.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::process::{Command, Stdio};
use std::time::Duration;

use wz_integration_tests::bounded::BoundedOutput as _;

/// An organization-local group no other test binds.
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 73, 61);
/// A port no other test binds.
const GROUP_PORT: u16 = 17561;

/// The network devices this stack lists (`/sys/class/net`).
fn devices() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir("/sys/class/net")
        .expect("read /sys/class/net")
        .map(|entry| {
            entry
                .expect("a device entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// In the base stack a group is out of reach: no route carries a send to it, no device but the
/// loopback is there, and a join on the default interface finds none.
#[test]
#[ignore = "builds a network namespace in a stack of its own; Layer M runs via --ignored"]
fn the_base_network_reaches_no_group_and_lists_the_loopback_alone() {
    if wz_codegen_build::enter_network(
        wz_codegen_build::BASE_NETWORK,
        &wz_codegen_build::libtest_name!(
            the_base_network_reaches_no_group_and_lists_the_loopback_alone
        ),
        &[],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    assert_eq!(
        devices(),
        ["lo"],
        "the base stack lists a device besides the loopback"
    );
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("a socket");
    let sent = socket.send_to(b"x", SocketAddr::from((GROUP, GROUP_PORT)));
    assert!(
        sent.is_err(),
        "a send to a group left the base stack: {sent:?}"
    );
    let joined = socket.join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED);
    assert!(
        joined.is_err(),
        "a join on the default interface found one in the base stack"
    );
    // The loopback itself still carries a unicast round trip: the stack is a stack.
    let echo = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback socket");
    socket
        .send_to(b"lo", echo.local_addr().expect("its address"))
        .expect("a send over the loopback");
    echo.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("a read timeout");
    let mut buf = [0u8; 8];
    let (n, _) = echo.recv_from(&mut buf).expect("the loopback's datagram");
    assert_eq!(&buf[..n], b"lo");
}

/// In the multicast-loopback network a datagram sent to a group comes back to a member of it.
/// From the base stack this door is the way out; run alone it is the same network.
#[test]
#[ignore = "builds a network namespace in a stack of its own; Layer M runs via --ignored"]
fn a_group_loops_back_in_the_multicast_loopback_network() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(a_group_loops_back_in_the_multicast_loopback_network),
        &[],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let member = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, GROUP_PORT)).expect("a member socket");
    member
        .join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED)
        .expect("a join on the default interface");
    member
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("a read timeout");
    let sender = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("a sender socket");
    sender
        .send_to(b"group", SocketAddr::from((GROUP, GROUP_PORT)))
        .expect("a send to the group");
    let mut buf = [0u8; 8];
    let (n, _) = member.recv_from(&mut buf).expect("the group's datagram");
    assert_eq!(&buf[..n], b"group");
}

/// A test that runs in the base stack and enters a network leaves it for a fresh stack of that
/// network, as a lane runs it: the loopback test above, run from inside the base stack, passes.
///
/// # Control
///
/// The base-stack test above, in the same stack, reaches no group: what the loopback test reaches
/// is the fresh stack's.
#[test]
#[ignore = "builds a network namespace in a stack of its own; Layer M runs via --ignored"]
fn a_door_leaves_the_base_network_for_a_stack_of_its_own() {
    if wz_codegen_build::enter_network(
        wz_codegen_build::BASE_NETWORK,
        &wz_codegen_build::libtest_name!(a_door_leaves_the_base_network_for_a_stack_of_its_own),
        &[],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    for test in [
        wz_codegen_build::libtest_name!(
            the_base_network_reaches_no_group_and_lists_the_loopback_alone
        ),
        wz_codegen_build::libtest_name!(a_group_loops_back_in_the_multicast_loopback_network),
    ] {
        let out = Command::new(std::env::current_exe().expect("this test binary"))
            .args([
                "--exact",
                &test,
                "--include-ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .stdin(Stdio::null())
            .output_bounded()
            .expect("run the test in a child");
        let printed = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.status.success() && printed.contains("test result: ok. 1 passed;"),
            "{test}, run from the base stack, did not pass:\n{printed}"
        );
    }
}
