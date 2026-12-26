// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two nodes that each listen and each dial the other: how many links each keeps to the other,
//! and how many links either closes with `MAX_LINKS`. Measured on two zenohd first, the zenoh
//! preset's reference, and then on two wz peers, so that the difference between them is read
//! off one fixture and not argued.
//!
//! ## What upstream does
//!
//! Its transport counts only the INBOUND links of a transport against the peer
//! (`io/zenoh-transport/src/unicast/universal/transport.rs` @
//! `// Check if we can add more inbound links`), one without the multilink extension. Each
//! node's dial is the one inbound link at the other end, so both are admitted, and the second
//! link a node completes is added to the transport it already holds to the peer
//! (`io/zenoh-transport/src/unicast/manager.rs` @ `async fn init_existing_transport_unicast(`):
//! one session carrying two links at each end, and no Close on either.
//!
//! ## What wz does, the declared difference
//!
//! A wz node holds one face for each remote zid, so of two links to one node it keeps one, the
//! one `wz_session_core::link_admission` names, and refuses the other in its handshake with
//! `MAX_LINKS`. Each end then reports one session carrying one link, and the wire carries at
//! least one Close with `MAX_LINKS`. This is the zenoh preset's declared difference for two
//! crossed dials: the leg asserts it, so a change to either side of it is a red here and not a
//! drift.
//!
//! ## The instruments
//!
//! Each node's dial goes through a counting relay, which records every batch both ends of the
//! link wrote, so the Close is counted off the wire by a reader that is neither
//! implementation's. The links are read off each node's own adminspace with the parser built
//! for zenohd's (`parse_zenoh_admin_sessions`), asked by a separate querier, which reports
//! itself as a `client` session and is left out of the count. zenohd is asked as the multilink
//! leg asks it, and wz as the leg on its own adminspace asks it.
//!
//! The node started first dials before the other listens: its relay cannot reach the other
//! node's port, drops that connection, and the node dials again, as both implementations retry
//! an endpoint they could not open.
//!
//! Opt-in (run-ci Layer Z): zenohd is an external binary. Serialized with the other zenohd legs
//! (`--test-threads=1`).

use std::fs::File;
use std::time::{Duration, Instant};

use wz_codecs::wire_const::{T_MID_CLOSE, T_MID_OPEN};
use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, line_with, parse_zenoh_admin_sessions,
    spawn_counting_relay_to_a_later_upstream, spawn_on_ephemeral_port,
    spawn_zenohd_on_ephemeral_tcp_listeners, wait_for_substring, wz_ap_demo_binary, zenohd_binary,
    ChildGuard, CountingRelay, PortReservation, ZenohSession,
};
use wz_integration_tests::wire_tap::Side;
use wz_session_core::close_reason::CloseReason;

use super::wz_multilink_aggregation_zenohd_interop::zenohd_admin_report;
use super::wz_own_adminspace_reports_aggregated_links::query_wz_admin;

/// The bits of a transport header that name its message.
const MID_MASK: u8 = 0x1f;

/// How long a pair is given until each of its two dials has ended its handshake.
const SETTLE_BUDGET: Duration = Duration::from_secs(30);

/// How long the wire is watched once each dial has ended its handshake, for a Close that
/// follows it.
const QUIET: Duration = Duration::from_secs(2);

/// The zids the two wz peers are pinned to, as `--zid` reads them.
const WZ_PEER_ZIDS: [&str; 2] = ["70730011", "70730012"];

/// The zids of the queriers that ask each wz peer's adminspace: one each, as a wz peer's faces
/// are keyed by zid and a second querier of one zid may meet the first one's face still held.
const WZ_QUERIER_ZIDS: [&str; 2] = ["ad100011", "ad100012"];

/// The line a `--config-queryable` wz peer logs once its admin queryable is bound, carrying the
/// node's config key.
const ADMIN_KEY_NEEDLE: &str = "adminspace config GET at ";

/// The labels of the two zenohd.
const ZENOHD_LABELS: [&str; 2] = [
    "zenohd (crossed dial, first)",
    "zenohd (crossed dial, second)",
];

/// The message a batch, read off a relay's recording with its two-byte length prefix, opens with.
fn mid_of(batch: &[u8]) -> Option<u8> {
    batch.get(2).map(|header| header & MID_MASK)
}

/// Whether `batch` is a Close whose reason is `MAX_LINKS`.
fn closes_max_links(batch: &[u8]) -> bool {
    mid_of(batch) == Some(T_MID_CLOSE) && batch.get(3) == Some(&(CloseReason::MaxLinks as u8))
}

/// Whether the link a relay carries has ended its handshake: the acceptor answered with its
/// OpenAck (the only Open an acceptor writes), or either end closed it with `MAX_LINKS`.
fn handshake_ended(relay: &CountingRelay) -> bool {
    relay.recording().iter().any(|(side, batch)| {
        (*side == Side::FromListener && mid_of(batch) == Some(T_MID_OPEN))
            || closes_max_links(batch)
    })
}

/// How many Close with `MAX_LINKS` the two relays carried, either way.
fn max_links_closes(relays: &[CountingRelay; 2]) -> usize {
    relays
        .iter()
        .flat_map(CountingRelay::recording)
        .filter(|(_, batch)| closes_max_links(batch))
        .count()
}

/// The MIDs each relay recorded, for a red to name what the wire carried.
fn wire_summary(relays: &[CountingRelay; 2]) -> Vec<Vec<(Side, Option<u8>)>> {
    relays
        .iter()
        .map(|relay| {
            relay
                .recording()
                .iter()
                .map(|(side, batch)| (*side, mid_of(batch)))
                .collect()
        })
        .collect()
}

/// Wait until each of the two dials has ended its handshake, then watch the wire for
/// [`QUIET`]. Panics, naming what the wire carried, when the budget runs out first.
fn settle(relays: &[CountingRelay; 2], pair: &str) {
    let deadline = Instant::now() + SETTLE_BUDGET;
    while !relays.iter().all(handshake_ended) {
        assert!(
            Instant::now() < deadline,
            "{pair}: the two crossed dials did not both end their handshakes within \
             {SETTLE_BUDGET:?}; the wire carried {:?}",
            wire_summary(relays)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(QUIET);
}

/// Two relays, each in front of one of the two reserved ports: `relays[at]` carries node
/// `at`'s dial to the OTHER node's port.
fn crossed_relays(ports: [u16; 2]) -> [CountingRelay; 2] {
    [
        spawn_counting_relay_to_a_later_upstream(ports[1], T_MID_CLOSE),
        spawn_counting_relay_to_a_later_upstream(ports[0], T_MID_CLOSE),
    ]
}

/// The ONE session `sessions` reports that is not a querier's, the other node of the pair.
fn the_other_node<'a>(sessions: &'a [ZenohSession], node: &str) -> &'a ZenohSession {
    let others: Vec<&ZenohSession> = sessions.iter().filter(|s| s.whatami != "client").collect();
    assert_eq!(
        others.len(),
        1,
        "{node} reports {} sessions to the other node of the pair, not one: {sessions:?}",
        others.len()
    );
    others[0]
}

/// What a pair of crossed dials left: the sessions each node reports, and how many Close with
/// `MAX_LINKS` the wire carried.
struct Crossed {
    sessions: [Vec<ZenohSession>; 2],
    max_links_closes: usize,
    wire: Vec<Vec<(Side, Option<u8>)>>,
}

/// Two zenohd, each listening on one reserved port and dialling the other's through a relay.
fn crossed_zenohd() -> Crossed {
    let reserved = PortReservation::pick();
    let ports = [reserved.port(), reserved.next_port()];
    let relays = crossed_relays(ports);
    let mut nodes: Vec<ChildGuard> = (0..2)
        .map(|at| {
            let (node, _) = spawn_zenohd_on_ephemeral_tcp_listeners(
                &zenohd_binary(),
                ZENOHD_LABELS[at],
                Some(&format!("tcp/127.0.0.1:{}", relays[at].port())),
                &[format!("tcp/127.0.0.1:{}", ports[at])],
                None,
                // No node is learned of but the one each is told to dial.
                &["scouting/gossip/enabled:false"],
                2,
            );
            node
        })
        .collect();
    drop(reserved);
    settle(&relays, "zenohd pair");
    let sessions = ports.map(|port| parse_zenoh_admin_sessions(&zenohd_admin_report(port)));
    for node in &mut nodes {
        let _ = node.child_mut().kill();
        let _ = node.child_mut().wait();
    }
    Crossed {
        sessions,
        max_links_closes: max_links_closes(&relays),
        wire: wire_summary(&relays),
    }
}

/// A wz peer listening on `port`, dialling `dial`, pinned to `zid` and hosting its own
/// adminspace, and the root key of that adminspace.
fn wz_peer(port: u16, dial: u16, zid: &str) -> (ChildGuard, String) {
    let demo = wz_ap_demo_binary();
    assert_demo_binary_newer_than_sources(&demo);
    let stderr = tempfile::tempfile().expect("tempfile for wz peer stderr");
    let (peer, mut reader, _port): (ChildGuard, File, u16) = spawn_on_ephemeral_port(
        &demo,
        &[
            "--peer",
            &format!("127.0.0.1:{port}"),
            "--connect",
            &format!("127.0.0.1:{dial}"),
            "--zid",
            zid,
            "--config-queryable",
        ],
        "peer: listening on 127.0.0.1:",
        "wz peer (crossed dial, --config-queryable)",
        stderr,
    );
    let config_key = wait_for_substring(&mut reader, ADMIN_KEY_NEEDLE, Duration::from_secs(20))
        .ok()
        .and_then(|captured| line_with(&captured, ADMIN_KEY_NEEDLE))
        .and_then(|line| {
            line.split(ADMIN_KEY_NEEDLE)
                .nth(1)
                .map(|key| key.trim().to_string())
        })
        .unwrap_or_else(|| panic!("the wz peer {zid} never logged its adminspace key"));
    // The root key, whose GET answers the node's `sessions[]`, is the config key without its
    // leaf.
    let root_key = config_key
        .strip_suffix("/config")
        .unwrap_or_else(|| panic!("the scraped admin key is not a .../config key: {config_key}"))
        .to_string();
    (peer, root_key)
}

/// Two wz peers, each listening on one reserved port and dialling the other's through a relay.
fn crossed_wz() -> Crossed {
    let reserved = PortReservation::pick();
    let ports = [reserved.port(), reserved.next_port()];
    let relays = crossed_relays(ports);
    let mut nodes: Vec<(ChildGuard, String)> = (0..2)
        .map(|at| wz_peer(ports[at], relays[at].port(), WZ_PEER_ZIDS[at]))
        .collect();
    drop(reserved);
    settle(&relays, "wz pair");
    let sessions = [0, 1].map(|at| {
        parse_zenoh_admin_sessions(&query_wz_admin(
            ports[at],
            &nodes[at].1,
            WZ_QUERIER_ZIDS[at],
        ))
    });
    for (node, _) in &mut nodes {
        let _ = node.child_mut().kill();
        let _ = node.child_mut().wait();
    }
    Crossed {
        sessions,
        max_links_closes: max_links_closes(&relays),
        wire: wire_summary(&relays),
    }
}

/// Two zenohd that dial each other keep both links, in one session at each end, and close
/// neither: the reference, asserted first. Two wz peers that dial each other keep one link at
/// each end and close the other with `MAX_LINKS`: the zenoh preset's declared difference for
/// crossed dials, asserted as it stands. Turned red by a zenohd that refuses a crossed link (the
/// reference would no longer differ from wz), by a wz node that keeps two faces to one node, or
/// by one that ends a crossed link without telling its peer why.
// wz-proves: none -- a declared difference from the zenoh preset, not a proof of parity; the
// zenohd pair is its reference and the wz pair the difference it names.
#[test]
#[ignore = "binary-dep e2e: needs zenohd + wz-ap-demo[+routing-peer,adminspace-core]; runs via --ignored"]
fn zenohd_keeps_both_crossed_dials_where_wz_keeps_one() {
    let reference = crossed_zenohd();
    for (at, sessions) in reference.sessions.iter().enumerate() {
        let other = the_other_node(sessions, ZENOHD_LABELS[at]);
        assert_eq!(
            other.links, 2,
            "{}: zenohd carries {} link(s) to the node it crossed dials with, not both in one \
             session; the reference this leg measures wz against moved (wire {:?})",
            ZENOHD_LABELS[at], other.links, reference.wire
        );
    }
    assert_eq!(
        reference.max_links_closes, 0,
        "two zenohd closed a crossed link with MAX_LINKS; the reference this leg measures wz \
         against moved (wire {:?})",
        reference.wire
    );

    let wz = crossed_wz();
    for (at, sessions) in wz.sessions.iter().enumerate() {
        let node = WZ_PEER_ZIDS[at];
        let other = the_other_node(sessions, node);
        assert_eq!(
            other.links, 1,
            "the wz peer {node} carries {} link(s) to the node it crossed dials with; the \
             declared difference is ONE (wire {:?})",
            other.links, wz.wire
        );
    }
    assert!(
        wz.max_links_closes >= 1,
        "two wz peers kept one link each but no Close with MAX_LINKS crossed the wire: the \
         link not kept ended without its peer told why (wire {:?})",
        wz.wire
    );
}
