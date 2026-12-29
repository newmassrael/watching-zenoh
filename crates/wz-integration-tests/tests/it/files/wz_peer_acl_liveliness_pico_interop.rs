// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's access control on liveliness, seen by foreign clients: a zenoh-pico program subscribes
//! to every token of a peer that denies `secret/**`, and hears of the token another holds on an
//! allowed key, and nothing of the one a third held on a denied key. That the peer also refuses the
//! question itself on a denied key is held by `a_liveliness_get_on_a_denied_keyexpr_is_dropped` of
//! `wz-router-core`, as a client whose question is dropped is told nothing.

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, run_pico_client, start_pico_client,
    wz_ap_demo_binary_with, MeshNode, MESH_NODE_FEATURES,
};

use super::router_events::until_a_later_token;

// wz-proves: access-acl pico->wz
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,engine-coop + zenoh-pico z_liveliness / z_sub_liveliness CLIs); Layer E6 runs via --ignored"]
fn wz_peer_acl_denies_pico_liveliness_token() {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let mut peer = MeshNode::spawn(
        &demo,
        "acl-liveliness-peer",
        &["--acl-deny", "secret/**"],
        tempfile::tempfile().expect("a log file"),
    );
    let _held = start_pico_client(
        "z_liveliness",
        peer.port,
        &["-k", "public/alive"],
        "Press CTRL-C",
        tempfile::tempfile().expect("a log file"),
    );
    // Heard, so the peer holds the subscription.
    let (mut hearer, mut output) = start_pico_client(
        "z_sub_liveliness",
        peer.port,
        &["-k", "**", "-h"],
        "New alive token ('public/alive')",
        tempfile::tempfile().expect("a log file"),
    );
    // Its declaration comes before the end of its session on its link, so the peer that says the
    // face is down has judged it.
    run_pico_client(
        "z_liveliness",
        peer.port,
        &["-k", "secret/alive", "-t", "1"],
    );
    peer.says("face 2 DOWN");
    let heard = until_a_later_token(
        &format!("tcp/{}", peer.addr()),
        "public/later",
        &mut hearer,
        &mut output,
        "New alive token ('public/later')",
    );
    let said = peer.finish();
    assert!(!heard.contains("secret/alive"), "{heard}\n{said}");
}
