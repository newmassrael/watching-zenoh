// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A chain a group member on the cooperative engine cuts because its group socket stays full, as
//! a stock zenohd on the same group reads it: the member ends the chain with the drop marker, and
//! zenohd drops what it had of the chain and delivers the next message.
//!
//! # Why a namespace and a shaped link
//!
//! The member cuts a chain only where its group socket refuses a datagram and stays full for the
//! whole of the put's wait (`multicast-send-hold`, with the stop fragment of
//! `tx-fragment-credit`; `wz-capi-coop/src/tests/group.rs` @ `mod cut {` holds the same path
//! over a socket a test fills by hand). Loopback drains a socket as fast as it is written, so
//! nothing fills it there. Here the member sends by the host end of a veth pair whose root qdisc
//! is a slow `tbf` (`NetnsPair::up_shaped`): the datagrams the qdisc holds are charged to the
//! member's socket until they leave, so a value several times the socket's send buffer fills it
//! from the link's own back-pressure, and the qdisc's limit is set past the value so the qdisc
//! itself drops nothing. zenohd and a reader of the group run in the namespace, behind the
//! shaped link, so both read what crossed it.
//!
//! # What adjudicates what
//!
//! The reader of the group is plain sockets and this crate's fragment parser, sharing nothing
//! with the member: it says the drop marker went on the wire (ext `0x3` of a `Fragment`,
//! `commons/zenoh-protocol/src/transport/fragment.rs` @ `pub type Drop = zextunit!(0x3, false);`).
//! zenohd says what the marker means: upstream's group receive clears the chain it was rejoining
//! when one arrives (`io/zenoh-transport/src/multicast/rx.rs` @ `if ext_drop.is_some() {`), and
//! forwards the next message to a client subscribed through it. The values are chains too, so
//! the one after the cut is delivered only where zenohd's buffer for the channel was clear.
//!
//! # The reader is this test binary, re-executed
//!
//! As in `wz_multicast_ttl_on_the_wire_netns_zenohd_interop.rs`: the witness re-runs itself
//! inside the namespace on [`group_cut_tap_entry_of_the_zenohd_leg`], the request in
//! [`TAP_ENV`]; without it, that entry calibrates the reader on `lo` with two datagrams it
//! writes itself, one carrying the marker and one not, so a reader that counts nothing or counts
//! everything cannot pass the witness.
//!
//! LINUX ONLY, by what it needs: a network namespace, `tc` and a qdisc.
#![cfg(target_os = "linux")]

use std::io::Write as _;
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream, UdpSocket};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, Socket, Type};
use wz_codecs::wire_const::{FLAG_T_FRAGMENT_M, T_MID_FRAGMENT};
use wz_host_test_support::free_port;
use wz_integration_tests::bounded::BoundedChild as _;
use wz_integration_tests::common::{read_captured, zenohd_binary, ChildGuard, NetnsPair};
use wz_integration_tests::fragment_ext::{fragment_ext_present, EXT_ID_DROP};
use zenoh::{Config, Session, Wait};

const TAP_ENV: &str = "WZ_GROUP_CUT_TAP";
const TAP_MARKER: &str = "<<<WZ-GROUP-CUT-TAP>>>";

const HOST_CIDR: &str = "10.251.11.1/30";
const PEER_CIDR: &str = "10.251.11.2/30";
const PEER_ADDR: Ipv4Addr = Ipv4Addr::new(10, 251, 11, 2);
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 73, 40);
const GROUP_PORT: u16 = 7490;

/// The key every value is put on.
const KEY: &str = "wz/group-cut/value";

/// The batch both members state on the group: zenohd admits a member whose JOIN states its own.
const GROUP_BATCH: usize = 2048;

/// How often both members beacon, in milliseconds.
const JOIN_INTERVAL_MS: u64 = 100;

/// The pace of the shaped link, in bytes a second: slow enough that one batch takes far longer to
/// leave than the put waits for room (zenoh's `wait_before_drop`, one millisecond), so a socket
/// that filled stays full for the whole wait.
const LINK_BYTES_PER_S: usize = 100_000;

/// The values before and after the cut: chains of several batches, each a byte of its own.
const CHAIN_LEN: usize = 3 * GROUP_BATCH;
const BEFORE: u8 = b'a';
const CUT: u8 = b'b';
const AFTER: u8 = b'c';

/// How long the member's route through zenohd is given to carry the value before the cut, and the
/// subscriber to be given the value after it.
const DELIVERY_WAIT: Duration = Duration::from_secs(20);

/// What the reader of the group counted: every `Fragment` and those that carry the drop marker.
#[derive(Debug, Default, PartialEq, Eq)]
struct TapCount {
    fragments: usize,
    drop_marked: usize,
}

/// Read the group `group:port` on the interface holding `iface` until `done` holds of what was
/// counted, or `stop` does, or `budget` passed.
fn tap(
    group: Ipv4Addr,
    port: u16,
    iface: Ipv4Addr,
    budget: Duration,
    done: impl Fn(&TapCount) -> bool,
    stop: impl Fn() -> bool,
) -> TapCount {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).expect("a socket");
    socket.set_reuse_address(true).expect("SO_REUSEADDR");
    socket
        .bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())
        .expect("bind the group's port");
    socket
        .join_multicast_v4(&group, &iface)
        .expect("join the group");
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .expect("a read timeout");
    let socket: UdpSocket = socket.into();
    let mut count = TapCount::default();
    let mut datagram = vec![0u8; 65_536];
    let until = Instant::now() + budget;
    while !done(&count) && !stop() && Instant::now() < until {
        let Ok(len) = socket.recv(&mut datagram) else {
            continue;
        };
        let datagram = &datagram[..len];
        if datagram.first().is_some_and(|h| h & 0x1F == T_MID_FRAGMENT) {
            count.fragments += 1;
            if fragment_ext_present(datagram, T_MID_FRAGMENT, EXT_ID_DROP) {
                count.drop_marked += 1;
            }
        }
    }
    count
}

// wz-proves: none -- harness entry; calibrates the group reader on two datagrams it writes itself,
// one with the drop marker and one without, and is the re-exec target that reads the group inside
// the namespace. It witnesses no atom.
#[test]
#[ignore = "real multicast on lo plus the re-exec half of the group cut witness; Layer M runs \
            via --ignored"]
fn group_cut_tap_entry_of_the_zenohd_leg() {
    if let Ok(request) = std::env::var(TAP_ENV) {
        let parts: Vec<&str> = request.split_whitespace().collect();
        let [group, port, iface, stop, budget_ms] = parts[..] else {
            panic!("tap request `{request}` is not `<group> <port> <iface> <stop> <ms>`");
        };
        let stop = Path::new(stop);
        let count = tap(
            group.parse().expect("group"),
            port.parse().expect("port"),
            iface.parse().expect("iface address"),
            Duration::from_millis(budget_ms.parse().expect("budget")),
            |_| false,
            || stop.exists(),
        );
        print!("{TAP_MARKER}{} {}", count.fragments, count.drop_marked);
        std::io::stdout().flush().ok();
        std::process::exit(0);
    }

    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(group_cut_tap_entry_of_the_zenohd_leg),
        &[],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }

    // CALIBRATION: a fragment that carries the drop marker and one that does not, looped back on
    // `lo`: one fragment of each must be counted, and only the first as marked.
    const CALIBRATION_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 73, 41);
    const CALIBRATION_PORT: u16 = 7491;
    let marked = [
        T_MID_FRAGMENT | FLAG_T_FRAGMENT_M | 0x80,
        0x01,
        EXT_ID_DROP,
        0xAA,
    ];
    let plain = [T_MID_FRAGMENT, 0x02, 0xBB];
    let reader = std::thread::spawn(|| {
        tap(
            CALIBRATION_GROUP,
            CALIBRATION_PORT,
            Ipv4Addr::LOCALHOST,
            Duration::from_secs(3),
            |count| count.fragments >= 2,
            || false,
        )
    });
    sleep(Duration::from_millis(300));
    let tx = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind a sender on lo");
    tx.set_multicast_loop_v4(true).expect("loop back");
    for datagram in [&marked[..], &plain[..]] {
        tx.send_to(datagram, (CALIBRATION_GROUP, CALIBRATION_PORT))
            .expect("send");
        sleep(Duration::from_millis(50));
    }
    assert_eq!(
        reader.join().expect("reader thread"),
        TapCount {
            fragments: 2,
            drop_marked: 1
        },
        "the reader counts each fragment, and the marked one alone as marked"
    );
}

/// Start the reader of the group inside the namespace; it ends once `stop` exists.
fn spawn_tap(netns: &NetnsPair, stop: &Path) -> std::process::Child {
    let request = format!(
        "{GROUP} {GROUP_PORT} {PEER_ADDR} {} {}",
        stop.display(),
        Duration::from_secs(300).as_millis()
    );
    let entry = wz_integration_tests::libtest_name!(group_cut_tap_entry_of_the_zenohd_leg);
    netns
        .test_inside(&entry, &[(TAP_ENV, request.as_str())])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the group reader inside the namespace")
}

/// What the reader counted, once it ended.
fn tap_result(reader: std::process::Child) -> TapCount {
    let out = reader
        .wait_with_output_bounded()
        .expect("wait for the group reader");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let counts = stdout
        .split_once(TAP_MARKER)
        .map(|(_, tail)| tail.trim().to_owned())
        .unwrap_or_else(|| {
            panic!(
                "the group reader printed no count (status {:?})\n--- stdout ---\n{stdout}\n\
                 --- stderr ---\n{}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            )
        });
    let mut words = counts
        .split_whitespace()
        .map(|word| word.parse().expect("the reader prints two counts"));
    TapCount {
        fragments: words.next().expect("the fragment count"),
        drop_marked: words.next().expect("the marked count"),
    }
}

/// The send buffer a socket of this host is given, in bytes: what the cut value is sized past.
/// Asked of a socket: the `net.core` sysctl that states it is not in a network namespace's own.
fn send_buffer_bytes() -> usize {
    Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
        .and_then(|socket| socket.send_buffer_size())
        .expect("the send buffer of a new socket")
}

/// A session of the zenoh API on the cooperative engine opened on `config`.
fn open(config: &str) -> Session {
    zenoh::open(Config::from_json5(config).expect("a configuration zenoh reads"))
        .wait()
        .expect("the wz session opens")
}

/// Wait until `what` holds or `stall` passed, saying whether it held.
fn held_within(stall: Duration, what: impl Fn() -> bool) -> bool {
    let until = Instant::now() + stall;
    while !what() {
        if Instant::now() >= until {
            return false;
        }
        sleep(Duration::from_millis(20));
    }
    true
}

// wz-proves: transport-fragmentation wz->zenohd
#[test]
#[ignore = "binary-dep multicast e2e (zenohd and a group reader inside a network namespace \
            behind a shaped veth, in a stack of its own); Layer M runs via --ignored"]
fn zenohd_drops_the_chain_a_full_group_socket_cut() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(zenohd_drops_the_chain_a_full_group_socket_cut),
        &[wz_codegen_build::ZENOHD_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let zenohd = zenohd_binary();
    // The cut value fills the socket several times over, and the qdisc holds all of it, so the
    // socket is what refuses and the qdisc drops nothing.
    let cut_len = (4 * send_buffer_bytes()).max(1 << 20);
    let rate = format!("{}bit", LINK_BYTES_PER_S * 8);
    let limit = (2 * cut_len).to_string();
    let netns = NetnsPair::up_shaped(
        "gcut",
        HOST_CIDR,
        PEER_CIDR,
        &["tbf", "rate", &rate, "burst", "16kb", "limit", &limit],
    );
    // What the socket's buffer holds leaves the qdisc in this long, and a margin.
    let drain = Duration::from_millis((send_buffer_bytes() * 1000 / LINK_BYTES_PER_S) as u64)
        + Duration::from_secs(2);

    let stop_dir = tempfile::tempdir().expect("a directory for the reader's stop file");
    let stop = stop_dir.path().join("stop");
    let reader = spawn_tap(&netns, &stop);
    sleep(Duration::from_millis(800));

    let tcp_port = free_port();
    let capture = tempfile::tempfile().expect("tempfile for zenohd's output");
    let mut zenohd_log = capture.try_clone().expect("dup the capture handle");
    let group_iface = format!("udp/{GROUP}:{GROUP_PORT}#iface={}", netns.peer_iface());
    let tcp_listen = format!("tcp/{PEER_ADDR}:{tcp_port}");
    let batch_cfg = format!("transport/link/tx/batch_size:{GROUP_BATCH}");
    let join_cfg = format!("transport/multicast/join_interval:{JOIN_INTERVAL_MS}");
    let _zenohd = ChildGuard::wrap(
        "zenohd in the namespace",
        netns
            .command(&zenohd)
            .args([
                "--no-multicast-scouting",
                "-l",
                &group_iface,
                "-l",
                &tcp_listen,
            ])
            .args(["--cfg", &batch_cfg, "--cfg", &join_cfg])
            .stdout(Stdio::from(capture.try_clone().expect("dup stdout")))
            .stderr(Stdio::from(capture))
            .spawn()
            .expect("spawn zenohd in the namespace"),
    );
    assert!(
        held_within(Duration::from_secs(15), || {
            TcpStream::connect((PEER_ADDR, tcp_port)).is_ok()
        }),
        "zenohd never listened on {tcp_listen}\n--- zenohd ---\n{}",
        read_captured(&mut zenohd_log)
    );

    let member = open(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: ["udp/{GROUP}:{GROUP_PORT}#iface={}"] }},
              transport: {{
                  link: {{ tx: {{ batch_size: {GROUP_BATCH} }} }},
                  multicast: {{ join_interval: {JOIN_INTERVAL_MS} }} }},
              scouting: {{ multicast: {{ enabled: false }} }},
              zext: {{ policies: {{ "multicast-send-hold": "on", "tx-fragment-credit": "on" }} }} }}"#,
        netns.host_iface()
    ));
    let client = open(&format!(
        r#"{{ mode: "client",
              connect: {{ endpoints: ["{tcp_listen}"] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ));
    let delivered: Arc<Mutex<Vec<(usize, u8)>>> = Arc::default();
    let _subscriber = {
        let delivered = Arc::clone(&delivered);
        client
            .declare_subscriber(KEY)
            .callback(move |sample| {
                let payload = sample.payload().to_bytes();
                delivered
                    .lock()
                    .expect("delivered values")
                    .push((payload.len(), payload.first().copied().unwrap_or_default()));
            })
            .wait()
            .expect("the client subscribes through zenohd")
    };
    let delivered_of = |byte: u8| {
        delivered
            .lock()
            .expect("delivered values")
            .iter()
            .filter(|(_, first)| *first == byte)
            .count()
    };

    // CONTROL: a chain before the cut reaches the subscriber, so the route from the group through
    // zenohd carries chains; put again until it does, since the member is admitted at its JOIN.
    let routed = held_within(DELIVERY_WAIT, || {
        member
            .put(KEY, vec![BEFORE; CHAIN_LEN])
            .wait()
            .expect("the member puts");
        held_within(Duration::from_millis(300), || delivered_of(BEFORE) > 0)
    });
    assert!(
        routed,
        "CONTROL: no chain of the member reached the subscriber through zenohd\n--- zenohd ---\n{}",
        read_captured(&mut zenohd_log)
    );
    sleep(drain);

    member
        .put(KEY, vec![CUT; cut_len])
        .wait()
        .expect("a put the group drops succeeds, as zenoh's does");
    // The fragment the socket refused and the marker behind it leave once it has room.
    sleep(drain);
    member
        .put(KEY, vec![AFTER; CHAIN_LEN])
        .wait()
        .expect("the member puts after the cut");
    let after_delivered = held_within(DELIVERY_WAIT, || delivered_of(AFTER) > 0);
    // Room for a second delivery of it, which would be a defect of its own.
    sleep(Duration::from_secs(1));

    std::fs::write(&stop, b"").expect("write the reader's stop file");
    let tapped = tap_result(reader);
    let delivered = delivered.lock().expect("delivered values").clone();
    let zenohd_says = read_captured(&mut zenohd_log);

    assert!(
        tapped.drop_marked >= 1,
        "the member's socket stayed full under a {cut_len}-byte value, so its chain is cut and \
         ends with the drop marker on the wire; the reader counted {tapped:?}\n\
         --- zenohd ---\n{zenohd_says}"
    );
    assert!(
        delivered.iter().all(|(len, _)| *len != cut_len),
        "zenohd delivered the chain that was cut: {delivered:?}"
    );
    assert!(
        after_delivered,
        "zenohd never delivered the chain after the cut, as it would where the marker left its \
         buffer holding the cut chain: {delivered:?}\n--- zenohd ---\n{zenohd_says}"
    );
    assert_eq!(
        delivered
            .iter()
            .filter(|(_, first)| *first == AFTER)
            .collect::<Vec<_>>(),
        [&(CHAIN_LEN, AFTER)],
        "the chain after the cut is delivered once, whole"
    );
}
