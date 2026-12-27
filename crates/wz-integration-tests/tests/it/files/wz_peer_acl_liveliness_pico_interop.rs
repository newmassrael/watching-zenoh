// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's access control on liveliness, seen by foreign clients: two zenoh-pico programs hold a
//! token on a peer that denies `secret/**`, one of them on a denied key, and a third asks the peer
//! which tokens are alive. The answer ends by itself and names the allowed one alone. That the
//! peer also refuses the question itself on a denied key is held by
//! `a_liveliness_get_on_a_denied_keyexpr_is_dropped` of `wz-router-core`, as a client whose
//! question is dropped is told nothing.

use wz_integration_tests::common::{run_pico_client, start_pico_client, MeshNode};

// wz-proves: access-acl pico->wz
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features routing-peer,engine-coop + zenoh-pico z_liveliness / z_get_liveliness CLIs); Layer E6 runs via --ignored"]
fn wz_peer_acl_denies_pico_liveliness_token() {
    let peer = MeshNode::spawn(
        "acl-liveliness-peer",
        &["--acl-deny", "secret/**"],
        tempfile::tempfile().expect("a log file"),
    );
    // The word is said once the token is sent.
    let _held = ["secret/alive", "public/alive"].map(|key| {
        start_pico_client(
            "z_liveliness",
            peer.port,
            &["-k", key],
            "Press CTRL-C",
            tempfile::tempfile().expect("a log file"),
        )
    });
    let answer = run_pico_client("z_get_liveliness", peer.port, &["-k", "**"]);
    let said = peer.finish();
    let alive: Vec<_> = answer
        .lines()
        .filter(|line| line.starts_with(">> Alive token"))
        .collect();
    assert_eq!(
        alive,
        [">> Alive token ('public/alive')"],
        "{answer}\n{said}"
    );
}
