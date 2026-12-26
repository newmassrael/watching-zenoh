// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A router's multicast group lives in its SOUTH PEER REGION, and a Put that
//! arrives on the group is a Put FROM that region. This file adjudicates
//! what follows from it against the pinned reference router, on the wire.
//!
//! ## The rule, read at the pin
//!
//! A router puts its multicast transport in the default south PEER region
//! (`zenoh/src/net/runtime/region.rs`
//! @ `WhatAmI::Router => Ok(Region::default_south(WhatAmI::Peer)),`), and a
//! unicast peer attached to that router lands in the same region
//! (`zenoh/src/net/runtime/region.rs`
//! @ `(WhatAmI::Router, WhatAmI::Peer | WhatAmI::Client) | (WhatAmI::Peer, WhatAmI::Client) => {`).
//! The hat that serves that region relays to its own faces only what came from
//! ANOTHER region (`zenoh/src/net/routing/hat/peer/pubsub.rs`
//! @ `if ctx.subs.is_some() && self.region() != *src_region {`). So a Put a
//! group member publishes is NOT relayed by the router to a unicast peer that
//! subscribed to it: the two are peers of one region and reach each other
//! over their own links, which is what the group is. A client of the router
//! sits in a different region, and receives it.
//!
//! Until this round wz routed a group Put as if a CLIENT had sent it, which
//! re-injected it into the router's peer region too, so a unicast peer
//! received a Put that the reference router withholds.
//!
//! ## Topology
//!
//! ```text
//!   pico z_pub -m peer ──(udp multicast group)──► ROUTER ◄── pico z_sub -m client   (C)
//!                                                    ▲
//!                                                    └────── wz peer session          (P)
//! ```
//!
//! ROUTER is zenohd in the calibration leg and a wz `--router-hat` in the claim
//! leg, with the same group on the same interface and the same two
//! subscribers. P is a unicast peer that is NOT on the group.
//!
//! ## Why the absence is not a timing guess
//!
//! P's subscription is proved live BEFORE the group publisher starts: the router is
//! asked for a key only P reads, and then a client publishes the shared key and P must
//! receive it (a client region differs from P's, so the router relays it). After that the
//! group publisher runs, and the leg waits for C to RECEIVE two group Puts: the
//! router takes one group's Puts in turn, so it is done with the first when it relays the
//! second. Then the client publishes once more, and what P was handed before that Put
//! arrives must hold none of the group's. A wz router that re-injects into the peer region
//! puts the group's Put in front of it on P's link.
//!
//! The calibration leg runs the same code against zenohd. If zenohd moved P's
//! count the claim leg would be asserting something the reference does not
//! do, and that leg would be wrong rather than the router.
//!
//! ## Environment (`#[ignore]`, Layer M)
//!
//! Multicast routing is environment dependent, so this is opt-in like the
//! sibling multicast lanes. Needs `zenohd`, the zenoh-pico CLI and a
//! `wz-ap-demo` built with `router-multicast-faces`.

use std::net::Ipv4Addr;
use std::process::{Command, Stdio};
use std::time::Duration;

use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, graceful_terminate, group_route_iface, read_captured,
    spawn_on_ephemeral_port, spawn_subscribed_zsub, wait_for_substring, wait_for_tcp_accept_alive,
    wait_for_zenohd_handshake_ready, wz_ap_demo_binary_with, zenoh_pico_cli_binary, zenohd_binary,
    ChildGuard, PortReservation, ZENOHD_TCP_ACCEPT_BUDGET,
};
use zenoh::{Config, Wait};

use super::router_events::{all_run, client_of, until_subscribed};

/// The `wz-ap-demo` features this file's node needs, the form of its test fixture it asks for.
const DEMO_FEATURES: &[&str] = &["router-multicast-faces", "locator-iface"];

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 231);
const KEY: &str = "demo/mc/region";
/// What P subscribes to, and a key of it that C does not read.
const PEER_READS: &str = "demo/mc/**";
const ONLY_THE_PEER: &str = "demo/mc/peer";
const CONTROL_VALUE: &str = "FROM-A-UNICAST-CLIENT";
const LATER_VALUE: &str = "FROM-A-UNICAST-CLIENT-LATER";
const GROUP_VALUE: &str = "FROM-THE-MULTICAST-GROUP";

fn tempfile() -> std::fs::File {
    tempfile::tempfile().expect("tempfile for child capture")
}

/// What one run of the topology measured.
struct Outcome {
    /// What P was handed after the control and before the client's later Put, which the router
    /// routed after a group Put.
    peer_heard: Vec<String>,
    /// Every capture, for the failure message.
    diagnostics: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Router {
    Zenohd,
    Wz,
}

/// What `samples` holds up to `last`, which it waits for while the router runs.
fn heard_up_to(
    samples: &zenoh::pubsub::Subscriber<zenoh::handlers::FifoChannelHandler<zenoh::sample::Sample>>,
    last: &str,
    router: &mut ChildGuard,
) -> Vec<String> {
    let mut heard = Vec::new();
    let what = format!("the peer was handed {last:?}");
    until(&what, || {
        all_run(&mut [&mut *router], &what);
        while let Some(sample) = samples
            .try_recv()
            .expect("the subscriber's channel is open")
        {
            let value = String::from_utf8_lossy(&sample.payload().to_bytes()).into_owned();
            if value == last {
                return true;
            }
            heard.push(value);
        }
        false
    });
    heard
}

fn run_topology(router: Router, port: u16) -> Outcome {
    let z_sub = zenoh_pico_cli_binary("z_sub");
    let z_pub = zenoh_pico_cli_binary("z_pub");
    let iface = group_route_iface(GROUP);
    let locator = format!("udp/{GROUP}:{port}#iface={iface}");

    // ── ROUTER, with the group attached. ──
    let tcp_reservation = PortReservation::pick();
    let (mut router_guard, mut router_reader, endpoint): (
        ChildGuard,
        Option<std::fs::File>,
        String,
    ) = match router {
        Router::Zenohd => {
            let tcp_port = tcp_reservation.port();
            let mut guard = ChildGuard::wrap(
                "zenohd (reference router)",
                Command::new(zenohd_binary())
                    .args(["-l", &format!("tcp/127.0.0.1:{tcp_port}"), "-l", &locator])
                    .args(["--no-multicast-scouting", "--rest-http-port", "none"])
                    // A multicast member is admitted only when its Join names the
                    // batch size this node expects, and zenohd expects the UDP
                    // link's 8192 while the pico CLI announces its own multicast
                    // batch of 2048 (`BATCH_MULTICAST_SIZE` in the vendored build
                    // config). zenohd logs `Ignoring Join ... Unsupported Batch
                    // Size: 2048. Expected: 8192.` and routes nothing. The wz
                    // router takes whatever the Join says, so this is set on
                    // zenohd only, to make the pico publisher a member of ITS group.
                    .args(["--cfg", "transport/link/tx/batch_size:2048"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("spawn zenohd"),
            );
            if let Err(e) =
                wait_for_tcp_accept_alive(guard.child_mut(), tcp_port, ZENOHD_TCP_ACCEPT_BUDGET)
            {
                panic!("zenohd (reference router): {e}");
            }
            wait_for_zenohd_handshake_ready(&format!("127.0.0.1:{tcp_port}"), tempfile);
            (guard, None, format!("tcp/127.0.0.1:{tcp_port}"))
        }
        Router::Wz => {
            let demo = wz_ap_demo_binary_with(DEMO_FEATURES);
            assert_demo_binary_newer_than_sources(&demo);
            let (mut guard, mut reader, tcp_port) = spawn_on_ephemeral_port(
                &demo,
                &[
                    "--router-hat",
                    "127.0.0.1:0",
                    "--multicast-locator",
                    &locator,
                ],
                "router-hat: listening on 127.0.0.1:",
                "router-hat",
                tempfile(),
            );
            let joined = format!("multicast group {GROUP}:{port} joined");
            if let Err(c) = wait_for_substring(&mut reader, &joined, Duration::from_secs(5)) {
                let _ = guard.child_mut().kill();
                let _ = guard.child_mut().wait();
                panic!(
                    "the wz router never joined the group within 5s -- the demo was \
                         likely built without `router-multicast-faces`\n--- stderr ---\n{c}"
                );
            }
            (guard, Some(reader), format!("tcp/127.0.0.1:{tcp_port}"))
        }
    };
    drop(tcp_reservation);

    // ── C: a client subscriber (a different region from the group's). ──
    let (mut c_guard, mut c_reader) =
        spawn_subscribed_zsub(&z_sub, KEY, &endpoint, "the router", tempfile);

    // ── P: a unicast PEER subscriber that is not on the group. ──
    let peer = zenoh::open(
        Config::from_json5(&format!(
            r#"{{ mode: "peer",
                  connect: {{ endpoints: ["{endpoint}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration the preset reads"),
    )
    .wait()
    .expect("a peer opens a session to the router");
    let samples = peer
        .declare_subscriber(PEER_READS)
        .wait()
        .expect("the peer declares its subscriber");
    until_subscribed(&endpoint, ONLY_THE_PEER, &mut [&mut router_guard]);

    // ── Control: P's subscription is live, proved by a client's Put. ──
    let client = client_of(&endpoint);
    client
        .put(KEY, CONTROL_VALUE)
        .wait()
        .expect("the client puts");
    let before = heard_up_to(&samples, CONTROL_VALUE, &mut router_guard);
    assert!(before.is_empty(), "nobody else had put yet: {before:?}");

    // ── The group publisher: a foreign multicast member (whatami peer). ──
    let group_capture = tempfile();
    let group_out = group_capture.try_clone().expect("dup z_pub stdout");
    let group_err = group_capture.try_clone().expect("dup z_pub stderr");
    let mut group_reader = group_capture;
    let mut group_pub = ChildGuard::wrap(
        "z_pub multicast peer (zenoh-pico)",
        Command::new("stdbuf")
            .args(["-oL", "-eL"])
            .arg(&z_pub)
            .args([
                "-k",
                KEY,
                "-v",
                GROUP_VALUE,
                "-l",
                &locator,
                "-m",
                "peer",
                "-n",
                "40",
            ])
            .stdout(Stdio::from(group_out))
            .stderr(Stdio::from(group_err))
            .spawn()
            .expect("spawn the group z_pub via stdbuf"),
    );

    // pico prints the value after a `[   n] ` counter, so match the value alone.
    let what = "the client subscriber printed two Puts of the group";
    until(what, || {
        all_run(&mut [&mut router_guard, &mut c_guard, &mut group_pub], what);
        read_captured(&mut c_reader).matches(GROUP_VALUE).count() >= 2
    });
    client
        .put(KEY, LATER_VALUE)
        .wait()
        .expect("the client puts");
    let peer_heard = heard_up_to(&samples, LATER_VALUE, &mut router_guard);

    drop(group_pub);
    client.close().wait().expect("the client closes");
    peer.close().wait().expect("the peer closes");
    drop(c_guard);
    graceful_terminate(router_guard.child_mut(), Duration::from_secs(5));

    let mut diagnostics = String::new();
    if let Some(r) = router_reader.as_mut() {
        diagnostics.push_str(&format!("--- router stderr ---\n{}\n", read_captured(r)));
    }
    diagnostics.push_str(&format!(
        "--- client z_sub ---\n{}\n--- group z_pub ---\n{}\n",
        read_captured(&mut c_reader),
        read_captured(&mut group_reader),
    ));
    Outcome {
        peer_heard,
        diagnostics,
    }
}

fn assert_group_put_stays_out_of_the_peer_region(who: &str, o: &Outcome) {
    assert!(
        !o.peer_heard.iter().any(|value| value.contains(GROUP_VALUE)),
        "{who}: a unicast peer in the router's peer region received a Put that came from \
         the router's multicast group ({:?}); the router withholds it, because the group and \
         the peer are one region\n{}",
        o.peer_heard,
        o.diagnostics
    );
}

/// The calibration: the reference router withholds the group Put from P.
// wz-proves: none -- harness entry; calibrates the leg below against zenohd, which
// is the adjudicator of what a router does with a group Put and a unicast peer.
#[test]
#[ignore = "binary-dep multicast e2e (zenohd + zenoh-pico + wz-ap-demo); Layer M runs via --ignored"]
fn zenohd_router_keeps_a_multicast_put_out_of_its_peer_region_multicast() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(zenohd_router_keeps_a_multicast_put_out_of_its_peer_region_multicast),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_codegen_build::ZENOHD_FIXTURE,
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let outcome = run_topology(Router::Zenohd, 17761);
    assert_group_put_stays_out_of_the_peer_region("zenohd", &outcome);
}

/// The claim: a wz router does the same.
// wz-proves: router-multicast-faces zenohd->wz partial
#[test]
#[ignore = "binary-dep multicast e2e (zenohd + zenoh-pico + wz-ap-demo --features router-multicast-faces); Layer M runs via --ignored"]
fn wz_router_hat_keeps_a_multicast_put_out_of_its_peer_region_multicast() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(wz_router_hat_keeps_a_multicast_put_out_of_its_peer_region_multicast),
        &[
            wz_codegen_build::ZENOH_PICO_FIXTURE,
            wz_codegen_build::ZENOHD_FIXTURE,
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let outcome = run_topology(Router::Wz, 17762);
    assert_group_put_stays_out_of_the_peer_region("wz router-hat", &outcome);
}
