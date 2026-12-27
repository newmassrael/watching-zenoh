// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's admin space, read by a foreign client: zenoh-pico's `z_get` asks for everything under
//! the node's root and decodes the node's own document, the subscriber its session declared with
//! the nodes it comes from, and the document that lists what the space answers.

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, run_pico_client, wz_ap_demo_binary_with, MeshNode,
    MESH_NODE_FEATURES,
};

// wz-proves: adminspace-core wz->pico
// wz-proves: adminspace-introspection-handlers wz->pico
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,adminspace-introspection-handlers,engine-coop + zenoh-pico z_get CLI); Layer E6b runs via --ignored"]
fn wz_peer_adminspace_decoded_by_pico_z_get() {
    let demo = wz_ap_demo_binary_with(MESH_NODE_FEATURES);
    assert_demo_binary_newer_than_sources(&demo);
    let mut peer = MeshNode::spawn(
        &demo,
        "admin-peer",
        &["--config-queryable", "--subscribe", "demo/data"],
        tempfile::tempfile().expect("a log file"),
    );
    peer.says("peer: declared subscriber demo/data");
    let root = peer.admin_root();
    let zid = root.split('/').nth(1).expect("@/<zid>/peer").to_owned();
    let answer = run_pico_client("z_get", peer.port, &["-k", &format!("{root}/**")]);
    let document = |key: &str| {
        let named = format!("('{key}': '");
        answer
            .lines()
            .find(|line| line.contains(&named))
            .unwrap_or_else(|| panic!("no {key} in\n{answer}"))
    };

    let node = document(&root);
    for part in [
        format!(r#""zid":"{zid}""#),
        format!(r#""locators":["tcp/{}"]"#, peer.addr()),
        r#""version":"#.to_owned(),
        r#""sessions":"#.to_owned(),
    ] {
        assert!(node.contains(&part), "{part} in {node}");
    }
    // The session that declared it is a client of its own node, and upstream names the node itself
    // north of what its south declares (`zenoh/src/net/routing/dispatcher/tables.rs` @
    // `fn add_north_source(`).
    let sources = format!(r#"{{"routers":[],"peers":["{zid}"],"clients":["{zid}"]}}"#);
    let subscriber = document(&format!("{root}/subscriber/demo/data"));
    assert!(subscriber.contains(&sources), "{sources} in {subscriber}");

    let surface = document(&format!(
        "{root}/{}",
        wz_session_core::wz_root::ADMIN_SURFACE_LEG
    ));
    for part in [
        format!(r#""key":"{root}/subscriber/**""#),
        r#""unspoken":"#.to_owned(),
    ] {
        assert!(surface.contains(&part), "{part} in {surface}");
    }
}
