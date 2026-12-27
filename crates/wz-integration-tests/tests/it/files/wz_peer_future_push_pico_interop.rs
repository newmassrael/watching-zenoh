// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put of a foreign publisher crosses two peers to a foreign subscriber that came after it:
//! zenoh-pico's `z_pub`, a client of one peer, publishes before anything subscribes, and pico
//! writes nothing while its peer has named no subscriber. The `z_sub` that comes later is a client
//! of the other peer, so what `z_pub` is told of it is told once it is declared, across the two.

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, read_captured, start_pico_client,
    wz_ap_demo_binary_with, MeshNode, MESH_NODE_FEATURES,
};

// wz-proves: routing-peer wz->pico partial
// wz-proves: pubsub-put pico->wz
// wz-proves: pubsub-put wz->pico
// wz-proves: codec-push pico->wz
// wz-proves: codec-push wz->pico
// wz-proves: declare-subscriber wz->pico partial
// wz-proves: declare-subscriber pico->wz partial
// wz-proves: codec-declare wz->pico partial
// wz-proves: codec-declare pico->wz partial
// wz-proves: keyexpr-wildcard-double pico->wz partial
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,engine-coop + zenoh-pico z_pub/z_sub); Layer E6 runs via --ignored"]
fn wz_peer_pushes_a_future_subscriber_and_reinjects_a_pico_publish_to_a_pico_sub() {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let log = || tempfile::tempfile().expect("a log file");
    let publishers = MeshNode::spawn(&demo, "the publisher's peer", &[], log());
    let _publisher = start_pico_client(
        "z_pub",
        publishers.port,
        &["-k", "demo/key", "-v", "across-two-peers"],
        "Putting Data",
        log(),
    );
    let subscribers = MeshNode::spawn(
        &demo,
        "the subscriber's peer",
        &["--connect", &publishers.addr()],
        log(),
    );
    // The value is the publisher's own, after the count pico puts before it.
    let (_subscriber, mut heard) = start_pico_client(
        "z_sub",
        subscribers.port,
        &["-k", "demo/**"],
        "across-two-peers",
        log(),
    );
    let heard = read_captured(&mut heard);
    assert!(
        heard.contains(">> [Subscriber] Received ('demo/key': '"),
        "{heard}"
    );
}
