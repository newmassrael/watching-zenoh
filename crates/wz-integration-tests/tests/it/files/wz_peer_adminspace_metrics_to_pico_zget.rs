// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's metrics, read by foreign clients. zenoh-pico's `z_get` states no parameter, so it is
//! sent the document compressed, as upstream sends it
//! (`zenoh/src/net/runtime/adminspace.rs` @
//! `if query.parameters().get("compression") != Some("false") {`), and its program prints a payload
//! up to its first NUL: the key and the gzip header are what it shows. Upstream's `z_get` asks for
//! it uncompressed and prints the OpenMetrics document whole.

use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput;
use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, run_pico_client, wz_ap_demo_binary_with,
    zenoh_core_example_binary, MeshNode, MESH_NODE_FEATURES,
};

// wz-proves: adminspace-metrics wz->pico
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,adminspace-metrics,engine-coop + zenoh-pico z_get CLI + zenoh z_get example); Layer E6f runs via --ignored"]
fn wz_peer_adminspace_metrics_decoded_by_pico_z_get() {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let mut peer = MeshNode::spawn(
        &demo,
        "metrics-peer",
        &["--config-queryable"],
        tempfile::tempfile().expect("a log file"),
    );
    let key = format!("{}/metrics", peer.admin_root());

    let shown = run_pico_client("z_get", peer.port, &["-k", &key]);
    assert_eq!(shown.matches(">> Received PUT").count(), 1, "{shown}");
    // RFC 1952: ID1 0x1f, ID2 0x8b, which the lossy capture reads as U+FFFD, and CM 8.
    let compressed = format!("('{key}': '\u{1f}\u{fffd}\u{8}");
    assert!(shown.contains(&compressed), "{shown}");

    let out = Command::new(zenoh_core_example_binary("z_get"))
        .args(["--mode", "client", "--no-multicast-scouting", "-e"])
        .arg(format!("tcp/{}", peer.addr()))
        .args(["-s", &format!("{key}?compression=false")])
        .output_bounded()
        .expect("start zenoh's z_get");
    let printed = String::from_utf8_lossy(&out.stdout);
    let document = printed
        .split_once(&format!(">> Received ('{key}': '"))
        .and_then(|(_, rest)| rest.split_once("')\n"))
        .unwrap_or_else(|| {
            let error = String::from_utf8_lossy(&out.stderr);
            panic!("no metrics document in\n{printed}\n{error}")
        })
        .0;
    for part in [
        "# TYPE zenoh_build info\n",
        "zenoh_build_info{local_id=\"",
        "local_whatami=\"peer\"",
    ] {
        assert!(document.contains(part), "{part} in\n{document}");
    }
    assert!(document.trim_end().ends_with("# EOF"), "{document}");
}
