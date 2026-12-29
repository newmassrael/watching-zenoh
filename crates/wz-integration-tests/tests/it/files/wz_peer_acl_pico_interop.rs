// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's access control, seen by a foreign client: zenoh-pico's `z_put` publishes to a peer
//! that denies `secret/**`, and the put on the denied key never reaches the peer's subscriber
//! while the one on another key does. The count of samples is read once the denied put's own
//! session has gone down, which the peer tells after everything that session sent.

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, run_pico_client, wz_ap_demo_binary_with, MeshNode,
    MESH_NODE_FEATURES,
};

// wz-proves: access-acl pico->wz
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,engine-coop + zenoh-pico z_put CLI); Layer E6 runs via --ignored"]
fn wz_peer_acl_denies_pico_zput_to_denied_keyexpr() {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let mut peer = MeshNode::spawn(
        &demo,
        "acl-peer",
        &["--subscribe", "**", "--acl-deny", "secret/**"],
        tempfile::tempfile().expect("a log file"),
    );
    for (face, key) in ["public/x", "secret/x"].into_iter().enumerate() {
        run_pico_client("z_put", peer.port, &["-k", key, "-v", "hello"]);
        peer.says(&format!("peer: face {face} DOWN"));
    }
    let said = peer.finish();
    assert!(
        said.contains("; 1 data push(es) received"),
        "the put on public/x alone reaches the subscriber\n{said}"
    );
}
