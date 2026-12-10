// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `transport/multicast/compression/enabled`, against a stock zenohd at the pinned release.
//!
//! zenoh 1.10.2 reads the key into its multicast manager; 1.10.1 never did. A group whose
//! members state it carries every datagram as a batch: the one-byte `BatchHeader` in front,
//! the payload lz4-compressed when that is smaller. Multicast has no handshake to settle the
//! wrap, so the only evidence that wz reads and writes the same wire is a stock node on the
//! same group. Five witnesses:
//!
//! 1. what a compressing zenohd broadcasts is a batch wz unwraps into a JOIN
//!    (`a_stock_zenohd_beacons_a_compressing_group_as_batches`);
//! 2. the same zenohd without the key broadcasts the bare JOIN, so the key is what changed the
//!    wire and the first witness is not satisfied by a router that always wraps
//!    (`a_stock_zenohd_beacons_a_plain_group_as_bare_joins`);
//! 3. what a compressing wz member beacons is a batch zenohd unwraps: zenohd lists it as a
//!    member of the group, in its admin space
//!    (`a_stock_zenohd_admits_a_compressing_wz_member_and_not_a_plain_one`, whose second half
//!    is that a plain wz member that starts beside it is not listed);
//! 4. the converse, a compressing wz member of a group that does not compress is not listed
//!    (`a_stock_zenohd_of_a_plain_group_does_not_admit_a_compressing_wz_member`);
//! 5. the control, without which the two "not listed" above could be a harness that lists
//!    nobody: plain wz members of a plain group are listed
//!    (`a_stock_zenohd_admits_plain_wz_members_of_a_plain_group`).
//!
//! Each wz member is a zenoh session of the cooperative engine that joins the group as an
//! application joins one, from a configuration that states the key or not. It joins on
//! loopback, because a member that sends over the host's default interface is heard by no
//! zenohd that joined on `lo`; and its batch is zenoh's multicast one, because a JOIN whose
//! batch size is not the link's is dropped by zenohd whatever else it says.
//!
//! Opt-in (`#[ignore]`, run-ci Layer Ewirez): it needs a zenohd built at the pin, and a host
//! that delivers multicast on loopback. The test names carry `zenohd` because Layer C0's skip
//! rule reads the function name.

use std::net::{Ipv4Addr, UdpSocket};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use wz_integration_tests::common::{
    spawn_zenohd_dialer_on_ephemeral_tcp_with_cfgs, zenohd_binary, ChildGuard, PortReservation,
};
use wz_session_core::compression::decompress_batch;
use wz_session_core::multicast_join::decode_join;
use zenoh::{Config, Session, Wait};

/// The group zenoh's own multicast transport defaults to.
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 224);

/// How many beacons are enough, and how long zenohd is given to send them.
const WANT_DATAGRAMS: usize = 3;
const RECV_BUDGET: Duration = Duration::from_secs(20);

/// The largest batch zenoh puts on a multicast link, which bounds what a batch unwraps to.
const MULTICAST_BATCH: usize = 8_192;

const ADMIN_SELECTOR: &str = "@/*/router";

/// Spawn a stock zenohd that beacons on a multicast group, with or without
/// `transport/multicast/compression/enabled`.
///
/// Both `--cfg`s that are not the key under test are load-bearing: without the multicast LISTEN
/// endpoint there is no multicast transport and no JOIN at all, and the interval is short so
/// that three beacons are a second or two of wire.
fn spawn_beaconing_zenohd(port: u16, compression: bool) -> ChildGuard {
    let mut command = Command::new(zenohd_binary());
    command
        .arg("-l")
        .arg(format!("udp/{GROUP}:{port}#iface=lo"))
        .arg("--rest-http-port")
        .arg("none")
        .arg("--no-multicast-scouting")
        .arg("--cfg")
        .arg("transport/multicast/join_interval:500");
    if compression {
        command
            .arg("--cfg")
            .arg("transport/multicast/compression/enabled:true");
    }
    command.stdout(Stdio::null()).stderr(Stdio::null());
    ChildGuard::wrap(
        "zenohd (multicast JOIN broadcaster)",
        command
            .spawn()
            .expect("spawn zenohd on a multicast endpoint"),
    )
}

/// Join the group on loopback and record datagrams until `want` have arrived.
///
/// `SO_REUSEADDR` is load-bearing and `std::net::UdpSocket` cannot set it: zenohd has bound the
/// port to receive the group, and without the option a second receiver gets nothing.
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
        .join_multicast_v4(&GROUP, &Ipv4Addr::LOCALHOST)
        .expect("join the group on loopback");
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .expect("set a read timeout so a silent wire cannot hang this test");
    let mut out = Vec::new();
    let mut buf = [0u8; 65_535];
    let deadline = Instant::now() + budget;
    while out.len() < want && Instant::now() < deadline {
        if let Ok((n, _)) = socket.recv_from(&mut buf) {
            if n > 0 {
                out.push(buf[..n].to_vec());
            }
        }
    }
    out
}

/// What zenohd beacons on a group it was given, killed once `WANT_DATAGRAMS` are recorded.
fn beacons_of(compression: bool) -> Vec<Vec<u8>> {
    // One reservation, and its port is the group's: see `zenoh_join_qos_foreign_witness`.
    let reservation = PortReservation::pick();
    let port = reservation.port();
    let mut zenohd = spawn_beaconing_zenohd(port, compression);
    let datagrams = record_group(port, WANT_DATAGRAMS, RECV_BUDGET);
    let _ = zenohd.child_mut().kill();
    let _ = zenohd.child_mut().wait();
    assert!(
        datagrams.len() >= WANT_DATAGRAMS,
        "the group carried {} datagram(s) and this test needs {WANT_DATAGRAMS}; an empty or \
         short capture satisfies every assertion that follows",
        datagrams.len()
    );
    datagrams
}

/// wz reads what a compressing zenohd beacons: each datagram is a batch, the header's bit says
/// whether the payload is compressed, and the batch holds a JOIN of one zenohd id.
// This grades wz's reading of foreign bytes: no wz producer runs, so no atom of this tree is
// compiled in to be proven.
// wz-proves: none -- grades wz's batch unwrap on foreign bytes; wz's multicast producer never runs
#[test]
#[ignore = "binary-dep e2e (zenohd on a multicast endpoint); Layer Ewirez runs via --ignored"]
fn a_stock_zenohd_beacons_a_compressing_group_as_batches() {
    let datagrams = beacons_of(true);
    let mut zids = Vec::new();
    for datagram in &datagrams {
        let batch = decompress_batch(datagram, MULTICAST_BATCH).unwrap_or_else(|| {
            panic!(
                "a datagram of a compressing group is not a batch wz can unwrap: {datagram:02x?}"
            )
        });
        let join = decode_join(&batch).unwrap_or_else(|| {
            panic!("the batch of a compressing group holds no JOIN: {batch:02x?}")
        });
        assert!(
            (1..=16).contains(&join.zid.len()),
            "a JOIN names a zenoh id of 1 to 16 bytes, got {}",
            join.zid.len()
        );
        zids.push(join.zid.to_vec());
    }
    assert!(
        zids.windows(2).all(|pair| pair[0] == pair[1]),
        "one zenohd is one announcer: {zids:02x?}"
    );
}

/// The same zenohd, without the key, beacons the bare JOIN: the key is what puts the header on
/// the wire, and a stock node that always wrapped would have satisfied the witness above.
// wz-proves: none -- grades wz's JOIN decode on foreign bytes; wz's multicast producer never runs
#[test]
#[ignore = "binary-dep e2e (zenohd on a multicast endpoint); Layer Ewirez runs via --ignored"]
fn a_stock_zenohd_beacons_a_plain_group_as_bare_joins() {
    let datagrams = beacons_of(false);
    for datagram in &datagrams {
        let join = decode_join(datagram).unwrap_or_else(|| {
            panic!("a datagram of a plain group is not a bare JOIN: {datagram:02x?}")
        });
        assert!((1..=16).contains(&join.zid.len()));
    }
}

/// A wz member of the group on `port`, named by `zid_byte` repeated, whose group compresses
/// or not as `compression` says.
///
/// It joins on loopback, because zenohd joined the group on `lo` alone (`#iface=lo`): a
/// datagram sent out of the host's default interface would be heard by nobody that is listening
/// on `lo`, and the member would never be listed whatever it said. Its batch is the group's,
/// which is zenoh's multicast one: a zenohd drops a JOIN whose batch size is not the link's
/// (`io/zenoh-transport/src/multicast/rx.rs` @ `Unsupported Batch Size`), and the engine bounds a
/// group's batch by that size whatever the document states.
fn member(port: u16, zid_byte: u8, compression: bool) -> Session {
    let id = format!("{zid_byte:02x}").repeat(4);
    let config = format!(
        r#"{{ id: "{id}", mode: "peer",
              listen: {{ endpoints: ["udp/{GROUP}:{port}#iface=127.0.0.1"] }},
              scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }},
              transport: {{ multicast: {{ join_interval: 100,
                                          compression: {{ enabled: {compression} }} }} }} }}"#
    );
    zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads"))
        .wait()
        .unwrap_or_else(|e| panic!("the wz member {id} does not join the group: {e:?}"))
}

/// The text of what zenohd's admin space says about the router, asked through `session`: its
/// reply is a JSON document that lists every session of the router, a multicast member among
/// them as `{"peer": "<zid>", "group": ...}`.
fn admin_text(session: &Session) -> String {
    let replies = session
        .get(ADMIN_SELECTOR)
        .wait()
        .expect("session A sends its admin query");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut text = String::new();
    // The channel closes once the query's last reply is handed out.
    while let Ok(Some(reply)) = replies.recv_deadline(deadline) {
        if let Ok(sample) = reply.result() {
            text.push_str(&String::from_utf8_lossy(&sample.payload().to_bytes()));
        }
    }
    text.to_ascii_lowercase()
}

/// The zenoh id the member of `byte` names, as zenohd's admin space prints it: a byte repeated,
/// so the id reads the same whichever end zenohd prints first.
fn listed_peer(byte: u8) -> String {
    format!("\"peer\":\"{}\"", format!("{byte:02x}").repeat(4))
}

/// What zenohd's admin space lists, once two wz members have beaconed on its group for a
/// while. Each member is `(zid byte, compression)`; the group compresses or not as zenohd is
/// told. The first member must be listed, or this panics: a harness that listed nobody would
/// leave every "is not listed" below to be satisfied by a wire nothing was heard on.
fn what_zenohd_lists(group_compresses: bool, first: (u8, bool), second: (u8, bool)) -> String {
    let reservation = PortReservation::pick();
    let group_port = reservation.port();
    let mut cfgs = vec!["transport/multicast/join_interval:200"];
    if group_compresses {
        cfgs.push("transport/multicast/compression/enabled:true");
    }
    let (mut zenohd, tcp_port) = spawn_zenohd_dialer_on_ephemeral_tcp_with_cfgs(
        &zenohd_binary(),
        "zenohd (multicast group)",
        None,
        &[format!("udp/{GROUP}:{group_port}#iface=lo")],
        None,
        &cfgs,
    );

    // Session A, a client dialled to the router, reads its admin space.
    let session_a = zenoh::open(
        Config::from_json5(&format!(
            r#"{{ mode: "client",
                  connect: {{ endpoints: ["tcp/127.0.0.1:{tcp_port}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads"),
    )
    .wait()
    .expect("session A opens against zenohd");

    let first_member = member(group_port, first.0, first.1);
    // zenohd lists the first member once it has read a beacon of it.
    let first_peer = listed_peer(first.0);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let text = admin_text(&session_a);
        if text.contains(&first_peer) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "zenohd never listed the wz member {first_peer} (compression {}) of a group that {} \
             compress; its admin space said: {text}",
            first.1,
            if group_compresses { "does" } else { "does not" }
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    // The second member joins once zenohd lists the first: from then on the group is known to
    // be heard, so what the second does not get is a reading of its beacon and not of a wire
    // nothing was listening on, and what it does to the group cannot reach the first's listing.
    // The order is load-bearing for a second reason: zenohd ends its whole multicast transport when
    // one datagram of the group does not decode (`io/zenoh-transport/src/multicast/rx.rs` @
    // `decoding error` is the error, and `io/zenoh-transport/src/multicast/link.rs` @
    // `RX task failed` the end of the receive task and the delete of the transport), so a member
    // that disagrees about the wrap, started with the first, took the first's listing with it.
    let second_member = member(group_port, second.0, second.1);
    // The second member beacons every 100 ms from now, and has a dozen beacons behind it by the
    // time zenohd is asked: if zenohd were going to read it, it would have.
    std::thread::sleep(Duration::from_millis(1_500));
    let text = admin_text(&session_a);
    for session in [second_member, first_member, session_a] {
        let _ = session.close().wait();
    }
    let _ = zenohd.child_mut().kill();
    let _ = zenohd.child_mut().wait();
    text
}

/// The control: on a group that does not compress, zenohd lists plain wz members. A harness
/// that could not get a wz member listed at all would make the two witnesses below say
/// nothing, so this is the one that fails first when a parameter of the member is wrong.
// wz-proves: none -- the subject is zenohd's reading of wz's beacon; the admin query only reads it
#[test]
#[ignore = "binary-dep e2e (zenohd on a multicast endpoint); Layer Ewirez runs via --ignored"]
fn a_stock_zenohd_admits_plain_wz_members_of_a_plain_group() {
    let text = what_zenohd_lists(false, (0xd1, false), (0xd2, false));
    assert!(
        text.contains(&listed_peer(0xd2)),
        "zenohd did not list the second plain member of a plain group: {text}"
    );
}

/// zenohd unwraps what a compressing wz member beacons: it lists that member in its admin
/// space, and does not list a plain wz member that beacons on the same group beside it. The
/// second half is what makes the first one a reading of the key and not of a router that
/// admits anything it hears: a plain JOIN is read behind a header it does not have, and is
/// dropped.
// wz-proves: none -- the subject is zenohd's reading of wz's beacon; the admin query only reads it
#[test]
#[ignore = "binary-dep e2e (zenohd on a multicast endpoint); Layer Ewirez runs via --ignored"]
fn a_stock_zenohd_admits_a_compressing_wz_member_and_not_a_plain_one() {
    // `what_zenohd_lists` returns only once zenohd has listed the compressing member, which is
    // the half of this witness that says zenohd reads wz's compressed beacon.
    let text = what_zenohd_lists(true, (0xd1, true), (0xd2, false));
    assert!(
        !text.contains(&listed_peer(0xd2)),
        "zenohd listed a plain wz member of a compressing group: {text}"
    );
}

/// The converse: on a group that does not compress, zenohd lists a plain wz member and not a
/// compressing one, whose JOIN it reads as a bare JOIN behind a header it did not expect.
// wz-proves: none -- the subject is zenohd's reading of wz's beacon; the admin query only reads it
#[test]
#[ignore = "binary-dep e2e (zenohd on a multicast endpoint); Layer Ewirez runs via --ignored"]
fn a_stock_zenohd_of_a_plain_group_does_not_admit_a_compressing_wz_member() {
    let text = what_zenohd_lists(false, (0xd1, false), (0xd2, true));
    assert!(
        !text.contains(&listed_peer(0xd2)),
        "zenohd listed a compressing wz member of a plain group: {text}"
    );
}
