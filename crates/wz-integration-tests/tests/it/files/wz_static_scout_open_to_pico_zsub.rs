// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `scouting-static`, witnessed by a real zenoh-pico peer: a configured list of endpoints, tried in
//! order, the first that opens holding the session.
//!
//! The wz end is a client of the zenoh API on the cooperative engine. Its open plan holds a
//! client's endpoints as alternatives (`crates/wz-capi-coop/src/open_plan.rs` @
//! `fn dial_set(role: WhatAmI) -> DialSet {`, `DialSet::FirstAnswering`): the dial role's link is
//! the first that answers, as zenoh-pico's client walks its connect list
//! (`vendor/zenoh-pico/src/net/session.c` @
//! `z_result_t _z_open_locators_client(_z_session_rc_t *zn, const _z_string_svec_t *connect_locators, const _z_id_t *zid,`).
//!
//! ## What is asserted, and why it cannot be vacuous
//!
//! The list is `[dead, pico]` and the dead entry is FIRST. A single endpoint could not tell the
//! walk from a dial of one locator; a list whose first entry refuses can. So the leg fails in both
//! directions that matter: drop the walk and only the dead endpoint is tried, and the open fails;
//! take the pico listener away and no endpoint opens, and the open fails too. The twin below pins
//! that the dead endpoint refuses, so the first entry is never the one that opened.
//!
//! ## What makes pico the witness, and the bound
//!
//! The session the client holds is a transport to a peer, and the only peer it can reach is a
//! real zenoh-pico `z_sub -m peer -l tcp/...` on its accept loop: a foreign implementation took
//! wz's InitSyn and answered it, and wz agreed. This proves which endpoint gets opened, not a data
//! plane on top of it.

use zenoh::config::WhatAmI;
use zenoh::{Config, Session, Wait};

use wz_host_test_support::{refusing_port, RefusingPort};
use wz_integration_tests::common::{Door, PortReservation};

use super::coop_peer_to_pico::{pico_program, DECLARED};

/// A client of the zenoh API on the cooperative engine that dials `connect` in order and looks
/// for nobody by scouting.
fn client_dialling(connect: &[String]) -> zenoh::Result<Session> {
    let endpoints = connect
        .iter()
        .map(|endpoint| format!("{endpoint:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let config = Config::from_json5(&format!(
        r#"{{ mode: "client",
              connect: {{ endpoints: [{endpoints}] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    zenoh::open(config).wait()
}

/// A loopback endpoint whose dial the host refuses for as long as the guard is held.
fn refused_endpoint() -> (RefusingPort, String) {
    let held = refusing_port();
    let endpoint = format!("tcp/{}", held.addr());
    (held, endpoint)
}

// wz-proves: scouting-static wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico z_sub CLI, peer-listen); Layer E runs via --ignored"]
fn static_scout_dead_first_list_establishes_on_pico_z_sub_peer_listen() {
    let reservation = PortReservation::pick();
    let pico_endpoint = format!("tcp/127.0.0.1:{}", reservation.port());
    // Ready only once pico is parked on its accept loop: a refused second entry would otherwise
    // read as a walk that found nothing.
    let _pico = pico_program(
        "z_sub",
        &["-m", "peer", "-l", &pico_endpoint, "-k", "demo/**"],
        Door::ItsOwn,
        DECLARED,
    );
    drop(reservation);

    let (_dead_guard, dead) = refused_endpoint();
    let client = client_dialling(&[dead.clone(), pico_endpoint.clone()]).unwrap_or_else(|e| {
        panic!(
            "the client did not open over [{dead} (refused), {pico_endpoint} (pico z_sub)]: the \
             walk did not pass the dead entry, or pico refused wz's InitSyn: {e}"
        )
    });
    let transports: Vec<(WhatAmI, bool)> = client
        .info()
        .transports()
        .wait()
        .map(|transport| (transport.whatami(), transport.is_multicast()))
        .collect();
    assert_eq!(
        transports,
        [(WhatAmI::Peer, false)],
        "the client holds one unicast transport, to pico's peer"
    );
    client.close().wait().expect("the client closes");
}

/// The anti-vacuity twin: the dead endpoint alone fails the client's open. The leg above asserts
/// that SOME entry of `[dead, pico]` opened, which is the walk only while the first cannot.
/// It is `#[ignore]`d to run where its sibling runs, Layer C0 holding the `#[ignore]` discipline
/// per file.
// wz-proves: none -- anti-vacuity guard for the sibling above; it pins that
// `refusing_port` still refuses, and witnesses no atom of its own.
#[test]
#[ignore = "rides Layer E with the sibling whose precondition it guards; Layer C0 scopes the #[ignore] discipline to the file"]
fn static_scout_dead_only_list_is_no_reachable() {
    let (_dead_guard, dead) = refused_endpoint();
    assert!(
        client_dialling(std::slice::from_ref(&dead)).is_err(),
        "{dead} was to refuse every dial, and a client opened on it alone: the sibling's \
         dead-first list would open at its first entry and never walk"
    );
}
