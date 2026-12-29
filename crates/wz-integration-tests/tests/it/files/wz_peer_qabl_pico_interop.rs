// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A query of a foreign client crosses two peers to a foreign queryable and its reply comes back:
//! zenoh-pico's `z_queryable` is a client of one peer and its `z_querier` a client of the other.

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, read_captured, start_pico_client,
    wz_ap_demo_binary_with, MeshNode, MESH_NODE_FEATURES,
};

// wz-proves: routing-peer wz->pico partial
// wz-proves: codec-request pico->wz
// wz-proves: codec-request wz->pico
// wz-proves: codec-response pico->wz
// wz-proves: codec-response wz->pico
// wz-proves: declare-queryable pico->wz partial
// wz-proves: codec-declare pico->wz partial
// wz-proves: keyexpr-wildcard-double pico->wz partial
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,engine-coop + zenoh-pico z_queryable/z_querier); Layer E6 runs via --ignored"]
fn wz_peer_hosts_a_pico_client_queryable_across_the_mesh() {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let log = || tempfile::tempfile().expect("a log file");
    let answering = MeshNode::spawn(&demo, "the queryable's peer", &[], log());
    let asking = MeshNode::spawn(
        &demo,
        "the querier's peer",
        &["--connect", &answering.addr()],
        log(),
    );
    let (_queryable, mut asked) = start_pico_client(
        "z_queryable",
        answering.port,
        &["-k", "demo/**", "-v", "from-the-other-peer"],
        "Press CTRL-C",
        log(),
    );
    // The querier asks again each second, so it is answered once the queryable is known to its peer.
    let _querier = start_pico_client(
        "z_querier",
        asking.port,
        &["-s", "demo/key"],
        ">> Received ('demo/key': 'from-the-other-peer')",
        log(),
    );
    let asked = read_captured(&mut asked);
    assert!(
        asked.contains("[Queryable handler] Received Query 'demo/key"),
        "{asked}"
    );
}
