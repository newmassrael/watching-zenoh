// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// `--client-node` at the binary: a client that listens as well as it dials, as upstream's client
// binds its listen endpoints before it connects to its router (`zenoh/src/net/runtime/
// orchestrator.rs` @ `async fn start_client(&self) -> ZResult<()> {`).
//
// The run mode is chosen in `main`, so only argv -> process witnesses it. The refusals are read
// while the arguments are, so they open no socket. The bind arm names an address the test holds,
// so the node that binds it is refused by the host and says so.

#![cfg(feature = "routing-peer")]

use wz_runtime_tokio_test_support::refusing_port;

use crate::program::{run, Ran, Taken};

/// A client node with no router to dial is refused, by name: upstream's client with nothing to
/// dial and no scouting does not start.
#[test]
fn a_client_node_without_a_router_to_dial_is_refused() {
    let taken = Taken::new();
    let Ran { code, stderr, .. } = run(&["--client-node", &taken.locator()]);
    assert_eq!(code, Some(2), "--- stderr ---\n{stderr}");
    assert!(
        stderr.contains("--client-node dials its router; name it with --connect"),
        "--- stderr ---\n{stderr}"
    );
}

/// One node holds one role: a peer and a client node at once is refused, by name.
#[test]
fn a_peer_and_a_client_node_at_once_are_refused() {
    let (taken, dead) = (Taken::new(), refusing_port());
    let Ran { code, stderr, .. } = run(&[
        "--peer",
        &taken.locator(),
        "--client-node",
        &taken.locator(),
        "--connect",
        &format!("tcp/{}", dead.addr()),
    ]);
    assert_eq!(code, Some(2), "--- stderr ---\n{stderr}");
    assert!(
        stderr.contains("--peer and --client-node are two roles of one node"),
        "--- stderr ---\n{stderr}"
    );
}

/// A client node binds its listen endpoint as well as dialling its router: the run mode that a
/// client document naming both selects, where the one-shot client bound nothing. The one-shot
/// client beside it, given the same router, is the control: it ends on its dial alone.
#[test]
fn a_client_node_binds_its_listen_endpoint() {
    let (taken, dead) = (Taken::new(), refusing_port());
    let router = format!("tcp/{}", dead.addr());
    let bound = run(&["--client-node", &taken.locator(), "--connect", &router]);
    assert_eq!(bound.code, Some(3), "--- stderr ---\n{}", bound.stderr);
    assert!(
        bound.stderr.contains(&format!("{}: ", taken.locator()))
            && bound.stderr.contains(&taken.refusal()),
        "the client node binds its listen endpoint\n{}",
        bound.stderr
    );
    let dialled = run(&["--connect", &router, "--key", "demo/**"]);
    assert_eq!(dialled.code, Some(1), "--- stderr ---\n{}", dialled.stderr);
    assert!(!dialled.stderr.contains(&taken.refusal()));
}
