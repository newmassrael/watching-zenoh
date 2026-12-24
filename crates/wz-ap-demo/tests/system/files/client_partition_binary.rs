// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `--gateway-south` on a one-shot client reaches the session it opens: the node at the other end
//! reads where the client's rules put it.
//!
//! What a partition decides of a remote is asked of the session core
//! (`wz_session_core::region_partition`, and the bundle's tests); here the client is the program,
//! and the node it dials is the test's.

#![cfg(feature = "zenoh-config")]

use wz::runtime_tokio::session_glue::WhatAmI;
use wz::runtime_tokio::session_open::OpenError;

use crate::met::Met;
use crate::program::{Demo, Running, Taken};

/// A client whose south is `south`, and its open with a node of the kind `whatami`.
fn client_met_by(whatami: WhatAmI, south: &[&str]) -> (Running, Result<Met, OpenError>) {
    let router = Taken::new();
    let locator = router.locator();
    let mut args = vec!["--connect", &locator, "--key", "demo/**"];
    args.extend(south);
    let mut client = Demo::new(&args).start();
    let link = client.owes("its dial", || router.dialled());
    let met = Met::taken_in(link, whatami);
    (client, met)
}

/// The bound a client whose south is `south` tells a peer.
fn told_to_a_peer(south: &[&str]) -> Option<u8> {
    let (_client, met) = client_met_by(WhatAmI::Peer, south);
    met.unwrap_or_else(|why| panic!("the session opens: {why:?}"))
        .told_bound()
}

/// With no partition stated, the preset `auto`, a client tells a peer nothing.
#[test]
fn a_client_told_no_partition_announces_no_bound() {
    assert_eq!(told_to_a_peer(&[]), None);
}

/// A subregion whose filter matches the peer puts it south (wire value 1).
#[test]
fn a_subregion_that_matches_the_remote_announces_it_south() {
    let south = r#"[{ filters: [{ modes: ["peer"] }] }]"#;
    assert_eq!(told_to_a_peer(&["--gateway-south", south]), Some(1));
}

/// A partition none of whose subregions matches the peer leaves it north (wire value 0), which is
/// still an announcement, unlike the preset.
#[test]
fn a_partition_that_matches_nothing_announces_the_remote_north() {
    let south = r#"[{ filters: [{ modes: ["router"] }] }]"#;
    assert_eq!(told_to_a_peer(&["--gateway-south", south]), Some(0));
}

/// A router the client's rules would make a subregion fails the open, as upstream's client refuses
/// a router region below a node that is no router, and the client exits with a fault.
#[test]
fn a_router_the_rules_would_place_south_refuses_the_open() {
    let (client, met) = client_met_by(WhatAmI::Router, &["--gateway-south", "[{}]"]);
    drop(met);
    let ran = client.ended();
    assert_eq!(ran.code, Some(1), "{}", ran.stderr);
    assert!(ran.stderr.contains("session open failed"), "{}", ran.stderr);
}
