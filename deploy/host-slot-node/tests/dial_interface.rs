// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The fixed-memory node dials by address: an endpoint that names an interface is refused, so a
//! node of no group asks the host for no interface list, and its package's bound states none.
#![cfg(all(target_os = "linux", not(feature = "multicast")))]

use std::net::{IpAddr, SocketAddr};

use wz_runtime_coop::udp_link::dial_socket;
use wz_runtime_posix::net::PosixUdpSocket;
use wz_session_core::policy::UdpInterfaceBind;
use wz_session_core::transport_refusal::LinkOpenError;

/// Turned red by a slot-profile socket that binds a dial out of the interface it names. CONTROL:
/// the same dial naming none is bound.
#[test]
fn a_dial_that_names_an_interface_is_refused_as_a_link_the_node_does_not_carry() {
    let dial = |endpoint| {
        dial_socket::<PosixUdpSocket>(
            &(),
            IpAddr::from([0, 0, 0, 0]),
            SocketAddr::from(([127, 0, 0, 1], 7447)),
            endpoint,
            UdpInterfaceBind::Address,
        )
        .map(|_| ())
    };
    assert_eq!(
        dial("udp/127.0.0.1:7447#iface=lo"),
        Err(LinkOpenError::Unsupported)
    );
    assert_eq!(dial("udp/127.0.0.1:7447"), Ok(()), "CONTROL");
}

/// The names a file imports lie in its dynamic string table, each ended by a NUL. Turned red by a
/// call of the interface list reached from the node. CONTROL: a call the node makes is found so.
#[test]
fn the_node_imports_no_call_that_lists_interfaces() {
    let node = std::fs::read(env!("CARGO_BIN_EXE_host-slot-node")).expect("the node's file");
    let names = |call: &str| {
        let ended = format!("\0{call}\0");
        node.windows(ended.len()).any(|at| at == ended.as_bytes())
    };
    assert!(names("getrandom"), "CONTROL");
    for call in ["getifaddrs", "if_nametoindex"] {
        assert!(!names(call), "the node imports {call}");
    }
}
