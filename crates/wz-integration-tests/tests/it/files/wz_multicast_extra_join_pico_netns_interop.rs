// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2586 — the `#join=` multicast locator key, witnessed by a FOREIGN sender:
//! a zenoh-pico `z_pub -m peer` in its own network namespace publishes to a
//! group that is NOT the wz socket's own, and wz receives it only because
//! `#join=` installed that membership on the interface `#iface=` names.
//!
//! # Why every earlier witness of `join` was wz-only
//!
//! The atom's own reason recorded it: "no foreign witness exercises ttl or join".
//! On one host that is not an omission but a collapse. A foreign peer that
//! sends to a group has JOINED it, and with `IP_MULTICAST_ALL` (Linux default 1,
//! which neither wz nor zenoh's UDP link clears) a wildcard-bound wz socket on
//! the same device receives any group joined anywhere on that device. So wz
//! would receive the peer's group whether or not `#join=` did anything.
//!
//! A network namespace puts the peer's membership on ITS OWN device. Measured
//! before this file was written, with the same pico binary and the same veth
//! pair: a host socket bound to the port received nothing in 6s without the
//! membership, and pico's 25-byte datagram with it.
//!
//! # The arms, and what each one rules out
//!
//! Every arm binds wz for [`OWN_GROUP`] on one port while pico sends only to
//! [`EXTRA_GROUP`]. The two SILENT arms run first, so that no membership for the
//! extra group exists on the veth before the positive arm installs one:
//!
//! 1. NO `#join=`, `#iface=` pinned to the veth — must receive NOTHING. Without
//!    this arm a delivery would say nothing about `join`.
//! 2. `#join=` present, `#iface=` ABSENT — must receive NOTHING. An unpinned
//!    membership is installed on the kernel's default multicast device, which is
//!    not the veth, so this arm shows the interface the join is installed on is
//!    load-bearing. zenoh passes the resolved interface to every join in its
//!    loop, and so does wz.
//! 3. `#join=` present AND `#iface=` pinned — must decode pico's Push and admit
//!    its JOIN.
//!
//! Each arm is a wz session of the cooperative engine, a peer whose one listen endpoint is the
//! group, so a Push it decodes is one its group session admitted pico's JOIN for, and pico is
//! then one of its multicast transports.
//!
//! A silent arm can also be silent because pico never started. Arm 3 runs
//! against the SAME pico process, started once before arm 1, so a pico that
//! failed to publish reds arm 3 instead of greening arms 1 and 2.
//!
//! # What this does not witness
//!
//! `ttl`. A veth pair is one link, and a TTL of 1 and of 8 both arrive
//! (`scripts/lib/netns-topology.sh`'s header records that measurement).

use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use wz_integration_tests::common::{
    read_captured, zenoh_pico_cli_binary, ChildGuard, NetnsPair, PICO_BATCH_MULTICAST_SIZE,
};
use zenoh::{Config, Wait};

/// The wz socket's OWN group, which pico never sends to.
const OWN_GROUP: &str = "239.255.73.10";
/// The group pico sends to, reachable by wz only through `#join=`. Both groups
/// sit in the organization-local 239.0.0.0/8 scope, which no other test, lane or
/// zenoh default uses, so no stray membership can deliver them.
const EXTRA_GROUP: &str = "239.255.73.11";
/// A port no other multicast lane binds.
const PORT: u16 = 7474;
const KEY: &str = "demo/mc/extrajoin";
const VALUE: &str = "WZ-MCAST-EXTRA-JOIN-R2586";
const HOST_CIDR: &str = "10.251.8.1/30";
const PEER_CIDR: &str = "10.251.8.2/30";

/// Long enough for three of pico's JOIN beacons (`Z_JOIN_INTERVAL` 2500 ms in
/// `vendor/zenoh-pico/include/zenoh-pico/config.h.in`) and eight of its once-a-second
/// Puts, so a silent arm is silent across several chances, not one.
const SILENT_BUDGET: Duration = Duration::from_secs(8);
const DELIVERY_BUDGET: Duration = Duration::from_secs(15);

/// Open a wz peer whose one listen endpoint is `group`, a locator of [`OWN_GROUP`], subscribe
/// to [`KEY`], and report after up to `budget` `(pushes decoded, multicast transports)`. The
/// session's batch is pico's multicast batch, as a member of pico's group sizes its own.
fn receive(group: &str, budget: Duration) -> (usize, usize) {
    let config = format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{group:?}] }},
              scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }},
              transport: {{ multicast: {{ join_interval: 50 }},
                            link: {{ tx: {{ batch_size: {PICO_BATCH_MULTICAST_SIZE} }} }} }} }}"#
    );
    let session = zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads"))
        .wait()
        .unwrap_or_else(|e| panic!("the wz peer does not join {group}: {e:?}"));
    let fired = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&fired);
    let _subscriber = session
        .declare_subscriber(KEY)
        .callback(move |sample| {
            assert!(
                String::from_utf8_lossy(&sample.payload().to_bytes()).ends_with(VALUE),
                "a decoded Push carries pico's value"
            );
            counted.fetch_add(1, Ordering::SeqCst);
        })
        .wait()
        .expect("the subscriber is declared");
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline && fired.load(Ordering::SeqCst) == 0 {
        thread::sleep(Duration::from_millis(100));
    }
    let admitted = session
        .info()
        .transports()
        .wait()
        .filter(|transport| transport.is_multicast())
        .count();
    session.close().wait().expect("the wz peer closes");
    (fired.load(Ordering::SeqCst), admitted)
}

// The group link here is the cooperative engine's, which compiles without `transport-link-udp`
// (that atom gates the tokio engine's link), so the delivery it shows is credited to no atom.
// wz-proves: none -- the coop group link is not the code the UDP link atom gates
#[test]
#[ignore = "binary-dep multicast e2e (zenoh-pico CLI z_pub) inside a network namespace \
            (sudo); Layer M runs via --ignored"]
fn multicast_extra_join_is_what_delivers_a_foreign_group_across_a_namespace() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            multicast_extra_join_is_what_delivers_a_foreign_group_across_a_namespace
        ),
        &[wz_codegen_build::ZENOH_PICO_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let z_pub = zenoh_pico_cli_binary("z_pub");
    // Declared BEFORE the pico child, so it drops AFTER it: its drop kills
    // whatever the child left in the namespace, then deletes the namespace.
    let netns = NetnsPair::up("xjoin", HOST_CIDR, PEER_CIDR);
    let host_iface = netns.host_iface();
    let locator = format!("udp/{EXTRA_GROUP}:{PORT}#iface={}", netns.peer_iface());

    let capture = tempfile::tempfile().expect("tempfile for the z_pub capture");
    let mut reader = capture.try_clone().expect("dup the capture handle");
    let _z_pub = ChildGuard::wrap(
        "z_pub multicast peer (zenoh-pico) in a namespace",
        netns
            .command(std::path::Path::new("stdbuf"))
            .args(["-oL", "-eL"])
            .arg(&z_pub)
            .args([
                "-k", KEY, "-v", VALUE, "-l", &locator, "-m", "peer", "-n", "60",
            ])
            .stdout(Stdio::from(capture.try_clone().expect("dup stdout")))
            .stderr(Stdio::from(capture))
            .spawn()
            .expect("spawn z_pub inside the namespace"),
    );

    let (unjoined, _) = receive(
        &format!("udp/{OWN_GROUP}:{PORT}#iface={host_iface}"),
        SILENT_BUDGET,
    );
    assert_eq!(
        unjoined, 0,
        "a wz socket with NO #join= decoded pico's Push for {EXTRA_GROUP}; something \
         other than the join delivers that group, so the positive arm proves nothing"
    );

    let (unpinned, _) = receive(
        &format!("udp/{OWN_GROUP}:{PORT}#join={EXTRA_GROUP}"),
        SILENT_BUDGET,
    );
    assert_eq!(
        unpinned, 0,
        "#join= WITHOUT #iface= still delivered pico's group from the veth; the join's \
         interface is then not what decides delivery, and the positive arm cannot say \
         the pin took effect"
    );

    let (joined, admitted) = receive(
        &format!("udp/{OWN_GROUP}:{PORT}#iface={host_iface};join={EXTRA_GROUP}"),
        DELIVERY_BUDGET,
    );
    assert!(
        joined >= 1,
        "wz given #join={EXTRA_GROUP} and #iface={host_iface} decoded no pico Push in \
         {DELIVERY_BUDGET:?} on {locator}\n--- captured z_pub ---\n{}",
        read_captured(&mut reader)
    );
    assert_eq!(
        admitted, 1,
        "the foreign peer reached wz's group session through the extra group's JOIN"
    );
}
