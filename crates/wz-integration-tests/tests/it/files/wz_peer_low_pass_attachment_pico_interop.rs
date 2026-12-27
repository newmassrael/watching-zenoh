// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's payload budget counts the attachment, seen by a foreign client: zenoh-pico's
//! `z_pub_attachment` publishes a put whose payload alone fills the budget exactly, so the bytes
//! of its attachment are what puts it over (upstream `net/routing/interceptor/low_pass.rs`), and a
//! plain `z_put` inside the budget is let through.

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, run_pico_client, wz_ap_demo_binary_with, MeshNode,
    MESH_NODE_FEATURES,
};

/// The value `z_pub_attachment` is given.
const ATT_VALUE: &str = "att-put";

/// What it prepends to the value on its first put
/// (`vendor/zenoh-pico/examples/unix/c11/z_pub_attachment.c` @
/// `snprintf(buf, sizeof(buf), "[%4d] %s", idx, value);`).
const PICO_PUB_PREFIX: &str = "[   0] ";

// wz-proves: access-quota pico->wz
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,engine-coop + zenoh-pico z_put/z_pub_attachment CLIs); Layer E6 runs via --ignored"]
fn wz_peer_low_pass_counts_a_pico_attachment_toward_the_budget() {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let budget = PICO_PUB_PREFIX.len() + ATT_VALUE.len();
    let mut peer = MeshNode::spawn(
        &demo,
        "low-pass-peer",
        &["--subscribe", "**", "--max-payload", &budget.to_string()],
        tempfile::tempfile().expect("a log file"),
    );
    run_pico_client("z_put", peer.port, &["-k", "demo/ctl", "-v", "ctl"]);
    peer.says("peer: face 0 DOWN");
    run_pico_client(
        "z_pub_attachment",
        peer.port,
        &["-k", "demo/att", "-v", ATT_VALUE, "-n", "1"],
    );
    peer.says("peer: face 1 DOWN");
    let said = peer.finish();
    assert!(
        said.contains("; 1 data push(es) received"),
        "the put inside the {budget} B budget alone reaches the subscriber\n{said}"
    );
}
