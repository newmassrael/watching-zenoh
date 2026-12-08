// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A `z_open` that scouts for its node opens to the node that answered and to no other: each link
//! to the locators its Hello names is dialled for its zid, so a link another node answers at
//! closes at the InitAck, as zenoh opens a link to a node it found
//! (`zenoh/src/net/runtime/orchestrator.rs` @
//! `match manager.open_transport_unicast_with_zid(endpoint, zid).await {`).
//!
//! The Hello is the test's own, sent from a socket of the scouting group in answer to the open's
//! Scout, so it can name a node other than the one listening at its locator.
#![cfg(all(any(feature = "scout", feature = "scout-mcu"), feature = "peer"))]

use std::ffi::CString;
use std::net::{Ipv4Addr, UdpSocket};
use std::thread::JoinHandle;
use std::time::Duration;

use wz_capi_pico::scout::{Z_CONFIG_MULTICAST_LOCATOR_KEY, Z_CONFIG_SCOUTING_TIMEOUT_KEY};
use wz_capi_pico::zid::z_info_zid;
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan, z_session_move, zp_config_insert,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// The scouting group of the test, one no other test of the crate scouts on.
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 226);

/// A config of `entries`, opened: the session, or the code `z_open` returned.
unsafe fn open_with(entries: &[(u8, &str)]) -> Result<z_owned_session_t, i8> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        let value = CString::new(*value).unwrap();
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), *key, value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    match z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) {
        Z_OK => Ok(session),
        code => Err(code),
    }
}

/// A peer's Hello naming `zid` in its wire form and the one locator `locator`.
fn hello(zid: &[u8], locator: &str) -> Vec<u8> {
    const S_MID_HELLO: u8 = 0x02;
    const L_FLAG: u8 = 0x20;
    const PEER: u8 = 0b01;
    let zid_len = u8::try_from(zid.len() - 1).expect("a zid of at most sixteen bytes");
    let mut bytes = vec![S_MID_HELLO | L_FLAG, 0x09, PEER | (zid_len << 4)];
    bytes.extend_from_slice(zid);
    bytes.push(1);
    bytes.push(u8::try_from(locator.len()).expect("a short locator"));
    bytes.extend_from_slice(locator.as_bytes());
    bytes
}

/// A socket of the group at `port` that answers the first Scout it reads with `hello`, sent to
/// the socket that asked; whether one came.
fn answer_one_scout(port: u16, hello: Vec<u8>) -> JoinHandle<bool> {
    const S_MID_SCOUT: u8 = 0x01;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).expect("the group's port binds");
    socket
        .join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED)
        .expect("the group is joined");
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("a read timeout");
    std::thread::spawn(move || {
        let mut buffer = [0u8; 1024];
        while let Ok((read, asker)) = socket.recv_from(&mut buffer) {
            if read != 0 && buffer[0] & 0x1f == S_MID_SCOUT {
                return socket.send_to(&hello, asker).is_ok();
            }
        }
        false
    })
}

/// A client that scouts opens to the node whose Hello named the listener's locator, and not to
/// one whose Hello names another node there (the CONTROL, the right node, read first). Turned red
/// by a scouted node's zid left off its dial (`FirstHello::node` not read into `dial_for`).
#[test]
fn a_scouted_open_dials_the_node_that_answered_and_no_other() {
    let _program = crate::programs::admit();
    let listen = format!("tcp/127.0.0.1:{}", free_port());
    let port = free_port();
    let group = format!("udp/{GROUP}:{port}");
    unsafe {
        let mut listener =
            open_with(&[(Z_CONFIG_MODE_KEY, "peer"), (Z_CONFIG_LISTEN_KEY, &listen)])
                .expect("the listener opens");
        let id = z_info_zid(z_session_loan(&listener)).id;
        let wire = &id[..=id.iter().rposition(|byte| *byte != 0).unwrap_or(0)];
        let mut other = wire.to_vec();
        other[0] ^= 0xff;
        let looked_up = |node: &[u8]| {
            let answering = answer_one_scout(port, hello(node, &listen));
            let opened = open_with(&[
                (Z_CONFIG_MULTICAST_LOCATOR_KEY, &group),
                (Z_CONFIG_SCOUTING_TIMEOUT_KEY, "2000"),
            ]);
            assert!(
                answering.join().expect("the answer"),
                "a Scout was answered"
            );
            opened
        };
        let mut found = looked_up(wire).expect("CONTROL: the node that answered is opened to");
        z_session_drop(z_session_move(&mut found));
        assert!(
            looked_up(&other).is_err(),
            "a node other than the one listening there is not opened to"
        );
        z_session_drop(z_session_move(&mut listener));
    }
}
