// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `join-sn-resolution` -- the sequence-number width a multicast Join states, read off the Joins a
//! stock zenohd broadcasts on a group configured with a width that is not the default, and held
//! against the Join wz writes for the same width under each original's policy. No width is
//! written here as the expected value: zenohd's Join is.
//!
//! zenoh states the default in every Join (`io/zenoh-transport/src/multicast/link.rs` @
//! `resolution: Resolution::default(),`); zenoh-pico states the width it runs at, which it builds
//! in, so its Join cannot be made to state another and only zenoh's half is measured. The
//! zenoh-pico value is graded against the same recording the other way: it is the value that
//! does not write zenohd's Join, which is what makes the row a row.
//!
//! The capture is the one `zenoh_join_qos_foreign_witness.rs` takes: zenohd listens on a group on
//! loopback and this test joins the group with a plain socket. Nothing relays.

use std::net::{Ipv4Addr, UdpSocket};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use wz_codecs::whatami::WhatAmI;
use wz_integration_tests::common::{zenohd_binary, ChildGuard, PortReservation};
use wz_session_core::join_decode::decode_join;
use wz_session_core::multicast_join::encode_join;
use wz_session_core::multicast_params::{
    unpack_res_cbyte, GroupJoinRule, MulticastParams, PROTOCOL_DEFAULT_BATCH_SIZE,
};
use wz_session_core::policy::{Original, SessionPolicy, SnResolution};
use wz_session_core::sn::MulticastTxConduits;

/// The group zenoh's multicast transport defaults to.
const GROUP: [u8; 4] = [224, 0, 0, 224];

/// The width the group is configured with: one that is not the default, so the two values of the
/// policy write different Joins.
const WIDTH: SnResolution = SnResolution::Bits16;

const WANT_DATAGRAMS: usize = 2;
const RECV_BUDGET: Duration = Duration::from_secs(20);

/// A stock zenohd broadcasting Joins on the group at `port`, its sequence numbers `WIDTH` wide.
fn spawn_multicast_zenohd(port: u16) -> ChildGuard {
    let group = Ipv4Addr::from(GROUP);
    let mut command = Command::new(zenohd_binary());
    command
        .arg("-l")
        .arg(format!("udp/{group}:{port}#iface=lo"))
        .arg("--rest-http-port")
        .arg("none")
        .arg("--no-multicast-scouting")
        .arg("--cfg")
        .arg(format!(
            "transport/link/tx/sequence_number_resolution:\"{}\"",
            WIDTH.zenoh_name()
        ))
        .arg("--cfg")
        .arg("transport/multicast/join_interval:500")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    ChildGuard::wrap(
        "zenohd (multicast Join broadcaster)",
        command
            .spawn()
            .expect("spawn zenohd on a multicast endpoint"),
    )
}

/// Join the group on loopback and record datagrams until `want` have arrived. `SO_REUSEADDR`, as
/// zenohd holds the port too.
fn record_group(port: u16, want: usize, budget: Duration) -> Vec<Vec<u8>> {
    let raw = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )
    .expect("open a UDP socket");
    raw.set_reuse_address(true)
        .expect("SO_REUSEADDR, or zenohd keeps the group to itself");
    raw.bind(&std::net::SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())
        .expect("bind the multicast port");
    let socket: UdpSocket = raw.into();
    socket
        .join_multicast_v4(&Ipv4Addr::from(GROUP), &Ipv4Addr::LOCALHOST)
        .expect("join the group on loopback");
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .expect("set a read timeout so a silent wire cannot hang this test");
    let mut out = Vec::new();
    let mut buf = [0u8; 65_535];
    let deadline = Instant::now() + budget;
    while out.len() < want && Instant::now() < deadline {
        match socket.recv_from(&mut buf) {
            Ok((n, _)) if n > 0 => out.push(buf[..n].to_vec()),
            _ => continue,
        }
    }
    out
}

/// What a Join says of the sizes: the width it states and its batch, `None` where it states
/// neither and so runs the protocol's defaults.
fn sizes(join: &[u8]) -> Option<(u8, u16)> {
    decode_join(join)
        .expect("a Join decodes")
        .s
        .map(|s| (unpack_res_cbyte(s.sn_res).0, s.batch_size))
}

/// The Join wz writes for a group of `WIDTH` and `batch_size` whose session opens at
/// `original`'s policy.
fn wz_join(original: Original, batch_size: u16) -> Vec<u8> {
    let policy = SessionPolicy::of_original(original);
    let seq_num_res = WIDTH.wire_code();
    let params = MulticastParams {
        whatami: WhatAmI::Peer,
        zid: [0x01, 0x02, 0x03].into(),
        lease_ms: 10_000,
        join_interval_ms: 500,
        seq_num_res,
        req_id_res: SnResolution::Bits32.wire_code(),
        batch_size,
        is_qos: false,
        compression: false,
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
            &policy,
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        join_rule: GroupJoinRule::Zenoh,
        max_sessions: None,
        policy,
        limits: wz_session_core::limits::SessionLimits::BUILD,
    };
    encode_join(
        &params,
        &MulticastTxConduits::new(wz_session_core::sn::mask_from_res(seq_num_res)),
    )
}

/// A group of a width that is not the default states in its Join what zenohd's states under
/// zenoh's value of `join-sn-resolution`, and what it runs at under zenoh-pico's, which is not
/// what zenohd states. Turned red by a Join that states the group's own width under `default`.
// wz-proves: none -- grades wz's Join encoder against a stock zenohd's beacon
#[test]
#[ignore = "binary-dep e2e (zenohd on a multicast endpoint); Layer Ewirez runs via --ignored"]
fn a_join_states_the_width_a_stock_zenohd_states_under_zenohs_policy() {
    let reservation = PortReservation::pick();
    let port = reservation.port();
    let mut zenohd = spawn_multicast_zenohd(port);
    let datagrams = record_group(port, WANT_DATAGRAMS, RECV_BUDGET);
    let _ = zenohd.child_mut().kill();
    let _ = zenohd.child_mut().wait();
    assert!(
        datagrams.len() >= WANT_DATAGRAMS,
        "the group carried {} datagram(s) and this test needs {WANT_DATAGRAMS}",
        datagrams.len()
    );
    let stock = sizes(&datagrams[0]);
    for other in &datagrams[1..] {
        assert_eq!(sizes(other), stock, "zenohd's Joins state one set of sizes");
    }
    let batch = stock.map_or(PROTOCOL_DEFAULT_BATCH_SIZE, |(_, batch)| batch);
    assert_eq!(
        sizes(&wz_join(Original::Zenoh, batch)),
        stock,
        "under zenoh's policy a wz group of {} states what zenohd's does",
        WIDTH.zenoh_name()
    );
    assert_ne!(
        sizes(&wz_join(Original::ZenohPico, batch)),
        stock,
        "under zenoh-pico's policy a wz group of {} states the width it runs at, which zenohd's \
         Join does not",
        WIDTH.zenoh_name()
    );
}
