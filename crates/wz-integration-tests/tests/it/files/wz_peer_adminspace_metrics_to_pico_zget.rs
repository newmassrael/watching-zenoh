// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's metrics, read by a foreign client: zenoh-pico's `z_get` asks for the `metrics` leg of
//! the node's admin space and decodes one OpenMetrics document that names the build and ends at
//! its terminator, and no other leg.

use wz_integration_tests::common::{run_pico_client, MeshNode};

// wz-proves: adminspace-metrics wz->pico
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,adminspace-metrics,engine-coop + zenoh-pico z_get CLI); Layer E6f runs via --ignored"]
fn wz_peer_adminspace_metrics_decoded_by_pico_z_get() {
    let mut peer = MeshNode::spawn(
        "metrics-peer",
        &["--config-queryable"],
        tempfile::tempfile().expect("a log file"),
    );
    let root = peer.admin_root();
    let answer = run_pico_client("z_get", peer.port, &["-k", &format!("{root}/metrics")]);
    for part in [
        format!("('{root}/metrics': '"),
        "# TYPE zenoh_build info".to_owned(),
        "zenoh_build_info{local_id=\"".to_owned(),
        "local_whatami=\"peer\"".to_owned(),
        "# EOF".to_owned(),
    ] {
        assert!(answer.contains(&part), "{part} in\n{answer}");
    }
    assert_eq!(answer.matches(">> Received PUT").count(), 1, "{answer}");
}
