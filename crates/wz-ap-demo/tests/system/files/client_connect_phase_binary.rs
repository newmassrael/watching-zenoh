// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A one-shot `--connect` client runs the connect phase its flags or its document state: with a
//! budget it dials again until it is spent, and with none it dials once, upstream's default for a
//! client.
//!
//! How the phase spends its budget is asked of its code, on a clock the test moves
//! (`wz_runtime_tokio::startup_phase`, and the client's phase in `runner.rs`). What the program
//! shows is that the operator's words reach it. The one a client is given here is without end, as a
//! node started beside its router is told, so the second dial comes however long the host takes.

use wz_runtime_tokio_test_support::refusing_port;

use crate::program::{run, Demo, Ran, Taken};

/// The client of `args` dials `router` again once its first link was let go.
fn dials_again(args: &[&str], router: &Taken) {
    let mut client = Demo::new(args).start();
    for owed in ["its first dial", "a dial after its first link was let go"] {
        drop(client.owes(owed, || router.dialled()));
    }
}

#[test]
fn a_typed_connect_budget_makes_a_client_dial_again() {
    let router = Taken::new();
    dials_again(
        &[
            "--connect",
            &router.locator(),
            "--connect-timeout",
            "-1",
            "--connect-retry",
            "10,20,2",
            "--key",
            "demo/**",
        ],
        &router,
    );
}

/// The same from a document, which here asks for no application work and is a whole node still, as
/// zenohd runs one: the refusal of a command line that names no action is not for it.
#[cfg(feature = "zenoh-config")]
#[test]
fn a_client_document_with_a_connect_budget_and_no_action_dials_again() {
    let (dir, router) = (crate::program::Dir::new(), Taken::new());
    let doc = dir.write(
        "client.json5",
        &format!(
            r#"{{ mode: "client",
                  connect: {{ endpoints: ["{}"], timeout_ms: -1,
                              retry: {{ period_init_ms: 10, period_max_ms: 20 }} }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#,
            router.locator()
        ),
    );
    dials_again(&["--config", &doc], &router);
}

/// With no budget a client that is refused fails its open, exits 1, and does not dial again.
#[test]
fn a_client_without_a_connect_budget_dials_once() {
    let dead = refusing_port();
    let target = format!("tcp/{}", dead.addr());
    let Ran { code, stderr, .. } = run(&["--connect", &target, "--key", "demo/**"]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("unable to connect to"), "{stderr}");
    assert!(!stderr.contains("connect attempt "), "{stderr}");
}
