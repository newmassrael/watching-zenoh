// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which links a rule is about, seen by a foreign client: the same burst of zenoh-pico's `z_pub`
//! against two peers whose downsampling rule differs in the one word that narrows it, the link
//! protocol or the network interface. The rule that names what pico's link is lets the first put
//! through alone, the other is no rule of that link and lets every put through.

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, run_pico_client, wz_ap_demo_binary_with, MeshNode,
    MESH_NODE_FEATURES,
};

/// How many puts the burst is, one a second
/// (`vendor/zenoh-pico/examples/unix/c11/z_pub.c` @ `z_sleep_s(1);`).
const BURST: u32 = 3;

/// Assert that `admitted` puts of a burst reach the subscriber of a peer whose rule is narrowed by
/// `flag` to `name`.
fn assert_admitted(flag: &str, name: &str, admitted: u32) {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let hz = (1.0 / f64::from(10 * BURST)).to_string();
    let mut peer = MeshNode::spawn(
        &demo,
        &format!("peer {flag} {name}"),
        &[
            "--subscribe",
            "**",
            "--downsample",
            "demo/rate",
            "--downsample-freq",
            &hz,
            flag,
            name,
        ],
        tempfile::tempfile().expect("a log file"),
    );
    run_pico_client(
        "z_pub",
        peer.port,
        &["-k", "demo/rate", "-v", "burst", "-n", &BURST.to_string()],
    );
    peer.says("peer: face 0 DOWN");
    let said = peer.finish();
    assert!(
        said.contains(&format!("; {admitted} data push(es) received")),
        "{flag} {name}: {admitted} of {BURST} puts reach the subscriber\n{said}"
    );
}

// wz-proves: access-downsampling pico->wz
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,engine-coop + zenoh-pico z_pub CLI); Layer E6 runs via --ignored"]
fn wz_peer_link_protocol_scoped_rule_governs_only_the_protocol_pico_dials() {
    assert_admitted("--downsample-link-protocol", "tcp", 1);
    assert_admitted("--downsample-link-protocol", "vsock", BURST);
}

/// The interface is the one the operating system says the accepted link's address is on.
// wz-proves: access-downsampling pico->wz
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,engine-coop + zenoh-pico z_pub CLI); Layer E6 runs via --ignored"]
fn wz_peer_interface_scoped_rule_governs_only_the_nic_the_link_resolved_to() {
    assert_admitted("--downsample-interface", "lo", 1);
    assert_admitted("--downsample-interface", "zz-nonexistent0", BURST);
}
