// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that denies reading its admin space answers a foreign client with the final alone:
//! zenoh-pico's `z_get` asks for everything under the node's root, is told the query ended, and
//! decodes no reply before it. The same get of a peer that grants it is
//! `wz_peer_adminspace_decoded_by_pico_z_get`.

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, run_pico_client, wz_ap_demo_binary_with, MeshNode,
    MESH_NODE_FEATURES,
};

// wz-proves: adminspace-read wz->pico
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,adminspace-read,engine-coop + zenoh-pico z_get CLI); Layer E6g runs via --ignored"]
fn wz_peer_adminspace_read_deny_seen_by_pico_z_get() {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let mut peer = MeshNode::spawn(
        &demo,
        "denying-peer",
        &["--config-queryable", "--no-admin-read"],
        tempfile::tempfile().expect("a log file"),
    );
    let root = peer.admin_root();
    let answer = run_pico_client("z_get", peer.port, &["-k", &format!("{root}/**")]);
    assert!(
        answer.contains("Received query final notification"),
        "{answer}"
    );
    assert!(!answer.contains(&format!("('{root}")), "{answer}");
}
