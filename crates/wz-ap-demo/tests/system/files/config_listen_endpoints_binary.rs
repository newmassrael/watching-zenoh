// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node handed a document whose `listen/endpoints` names two addresses binds both of them, in
//! each run mode that binds: `mode: "peer"` and `mode: "router"` reach different hosts, and one
//! that bound the first member alone once reported the whole key applied.
//!
//! That the expansion carries both members to the command line is asked of it in the crate's own
//! tests; that the run binds them is the program's to show. Both addresses are `:0`, so the host
//! chooses each port and the run says which it got. That it takes sessions in on both is asked over
//! two unix sockets, whose names the test knows: a dial is completed by the host for a listener
//! nobody accepts on, and a session is not.

#![cfg(all(
    feature = "zenoh-config",
    feature = "routing-peer",
    feature = "router-hat-router",
))]

use crate::program::{run, Dir, Ran, GAVE_UP};
use wz_runtime_tokio_test_support::refusing_port;

/// The run of a node of `mode` that lists two addresses binds both, each once, and reports the key
/// applied.
fn binds_every_endpoint_it_lists(mode: &str) {
    let dir = Dir::new();
    let dead = refusing_port();
    let doc = dir.write(
        "node.json5",
        &format!(
            r#"{{ mode: "{mode}",
                  listen: {{ endpoints: ["tcp/127.0.0.1:0", "tcp/127.0.0.2:0"] }},
                  connect: {{ endpoints: ["tcp/{}"], timeout_ms: 1, exit_on_failure: true }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#,
            dead.addr()
        ),
    );
    let Ran { code, stderr, .. } = run(&["--config", &doc]);
    assert_eq!(code, GAVE_UP, "{stderr}");
    let bound: Vec<&str> = stderr
        .lines()
        .filter_map(|line| line.split_once("BOUND LISTEN ENDPOINT "))
        .map(|(_, what)| what)
        .collect();
    assert_eq!(bound.len(), 2, "{stderr}");
    for (line, (nth, host)) in bound
        .iter()
        .zip([("1/2", "127.0.0.1"), ("2/2", "127.0.0.2")])
    {
        let mut words = line.split(' ');
        assert_eq!(words.next(), Some(nth), "{line}");
        let at: std::net::SocketAddr = words
            .next()
            .and_then(|at| at.parse().ok())
            .unwrap_or_else(|| panic!("the line names the address it got: {line}"));
        assert!(at.ip().to_string() == host && at.port() != 0, "{line}");
    }
    let applied = stderr
        .lines()
        .find(|l| l.contains("APPLIED [") && !l.contains("NOT APPLIED"))
        .unwrap_or_else(|| panic!("the run says what it applied\n{stderr}"));
    assert!(applied.contains("listen/endpoints"), "{applied}");
}

#[test]
fn a_peer_binds_every_endpoint_its_document_lists() {
    binds_every_endpoint_it_lists("peer");
}

#[test]
fn a_router_binds_every_endpoint_its_document_lists() {
    binds_every_endpoint_it_lists("router");
}

/// A node of `mode` that lists two addresses opens a session on each of them, the last first: a run
/// that accepted on the first alone would pass a dial of that one.
#[cfg(all(unix, feature = "unixsock"))]
fn takes_sessions_in_on_every_endpoint(mode: &str) {
    use crate::met::Met;
    use crate::program::Demo;

    let dir = Dir::new();
    let sockets = [dir.path("first"), dir.path("last")];
    let doc = dir.write(
        "node.json5",
        &format!(
            r#"{{ mode: "{mode}",
                  listen: {{ endpoints: ["unixsock-stream/{}", "unixsock-stream/{}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#,
            sockets[0], sockets[1]
        ),
    );
    let mut node = Demo::new(&["--config", &doc]).start();
    let mut open = Vec::new();
    for (zid, socket) in [0xc1, 0xc2].into_iter().zip(sockets.iter().rev()) {
        let link = node.owes("a listener on the socket", || {
            std::os::unix::net::UnixStream::connect(socket).ok()
        });
        open.push(Met::opened_over(link, zid));
    }
}

#[cfg(all(unix, feature = "unixsock"))]
#[test]
fn a_peer_takes_sessions_in_on_every_endpoint_its_document_lists() {
    takes_sessions_in_on_every_endpoint("peer");
}

#[cfg(all(unix, feature = "unixsock"))]
#[test]
fn a_router_takes_sessions_in_on_every_endpoint_its_document_lists() {
    takes_sessions_in_on_every_endpoint("router");
}
