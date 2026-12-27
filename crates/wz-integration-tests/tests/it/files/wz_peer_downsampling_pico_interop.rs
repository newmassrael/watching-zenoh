// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's downsampling rule, seen by a foreign client: zenoh-pico's `z_pub` publishes a burst
//! on the governed key and the peer lets through its first put alone, while a put on another key
//! is not the rule's.
//!
//! The rule's interval is ten times what the whole burst takes at `z_pub`'s own pace of one put a
//! second (`vendor/zenoh-pico/examples/unix/c11/z_pub.c` @ `z_sleep_s(1);`), so which puts are due
//! does not hang on how fast the machine is.

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, run_pico_client, wz_ap_demo_binary_with, MeshNode,
    MESH_NODE_FEATURES,
};

/// How many puts the burst is.
const BURST: u32 = 3;

// wz-proves: access-downsampling pico->wz
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,engine-coop + zenoh-pico z_put/z_pub CLIs); Layer E6 runs via --ignored"]
fn wz_peer_downsamples_a_pico_put_burst_to_the_rule_interval() {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let hz = (1.0 / f64::from(10 * BURST)).to_string();
    let mut peer = MeshNode::spawn(
        &demo,
        "downsample-peer",
        &[
            "--subscribe",
            "**",
            "--downsample",
            "demo/rate",
            "--downsample-freq",
            &hz,
        ],
        tempfile::tempfile().expect("a log file"),
    );
    run_pico_client("z_put", peer.port, &["-k", "demo/ctl", "-v", "ctl"]);
    peer.says("peer: face 0 DOWN");
    run_pico_client(
        "z_pub",
        peer.port,
        &["-k", "demo/rate", "-v", "burst", "-n", &BURST.to_string()],
    );
    peer.says("peer: face 1 DOWN");
    let said = peer.finish();
    assert!(
        said.contains("; 2 data push(es) received"),
        "the put no rule governs and the first of the burst reach the subscriber\n{said}"
    );
}
