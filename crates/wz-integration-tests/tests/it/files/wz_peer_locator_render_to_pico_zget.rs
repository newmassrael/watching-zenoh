// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer names where it is reached as upstream writes a locator, seen by a foreign client: the
//! node is told to listen on an address without a scheme, and zenoh-pico's `z_get` reads
//! `tcp/<address>` in its admin space, so the scheme is not what the node was given.

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, run_pico_client, wz_ap_demo_binary_with, MeshNode,
    MESH_NODE_FEATURES,
};

// wz-proves: locator-tcp wz->pico
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,adminspace-introspection-handlers,engine-coop + zenoh-pico z_get CLI); Layer E6b runs via --ignored"]
fn wz_peer_locator_render_decoded_by_pico_z_get() {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let mut peer = MeshNode::spawn(
        &demo,
        "locator-peer",
        &["--config-queryable"],
        tempfile::tempfile().expect("a log file"),
    );
    let root = peer.admin_root();
    let answer = run_pico_client("z_get", peer.port, &["-k", &root]);
    let locators = format!(r#""locators":["tcp/{}"]"#, peer.addr());
    assert!(answer.contains(&locators), "{locators} in\n{answer}");
}
