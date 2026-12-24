// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A startup phase of a `--peer` is the one its flags or its document state, and a phase that gave
//! up as it was told to ends the process with a status of its own.
//!
//! What a phase does with its budget and its schedule is asked of its code, on a clock the test
//! moves (`wz_runtime_tokio::startup_phase`, and the connect phase's watch in `runner.rs`). What
//! only the program shows is that the words of an operator reach it: the policy each run states on
//! its `STARTUP PHASE` lines, the exit status, and what it says of the addresses it did not get.
//!
//! Every run here ends by itself. A phase that is not to end the node is asked in a run whose other
//! phase does.

#![cfg(feature = "routing-peer")]

use crate::program::{giving_up_on, run, Ran, Taken, GAVE_UP};
use wz_runtime_tokio_test_support::refusing_port;

/// Run a peer that listens on `listen` and subscribes, since one that asks for no application work
/// is refused, with `more` arguments.
fn peer<A: AsRef<str>>(listen: &str, more: &[A]) -> Ran {
    let args: Vec<&str> = ["--peer", listen, "--subscribe", "demo/**"]
        .into_iter()
        .chain(more.iter().map(AsRef::as_ref))
        .collect();
    run(&args)
}

/// An address the host refuses beside one it grants.
fn one_taken_of_two(taken: &Taken) -> String {
    format!("{},tcp/127.0.0.1:0", taken.locator())
}

/// `--connect-timeout`, `--connect-exit-on-failure` and `--connect-retry` are the policy the
/// connect phase runs under, and a phase that reached nobody within it ends the node.
#[test]
fn a_bounded_connect_phase_ends_the_node_with_the_status_of_a_phase_that_gave_up() {
    let dead = refusing_port();
    let target = format!("tcp/{}", dead.addr());
    let Ran { code, stderr, .. } = peer(
        "tcp/127.0.0.1:0",
        &[
            "--connect",
            &target,
            "--connect-timeout",
            "40",
            "--connect-exit-on-failure",
            "true",
            "--connect-retry",
            "10,20,2",
        ],
    );
    assert_eq!(code, GAVE_UP, "{stderr}");
    for said in [
        "STARTUP PHASE CONNECT timeout_ms=40 exit_on_failure=true arm=RetryThenFail \
         retry=10ms/20ms/x2",
        "connect phase gave up and connect/exit_on_failure is true: no session established \
         within 40ms",
    ] {
        assert!(stderr.contains(said), "missing {said:?}\n{stderr}");
    }
}

/// With nothing stated, an address the host does not grant ends the node, and a peer nobody answers
/// is dialled for as long as the node runs: upstream's defaults for a peer.
#[test]
fn a_peer_told_nothing_ends_for_an_address_it_cannot_have_and_not_for_a_silent_peer() {
    let taken = Taken::new();
    let dead = refusing_port();
    let target = format!("tcp/{}", dead.addr());
    let Ran { code, stderr, .. } = peer(&one_taken_of_two(&taken), &["--connect", &target]);
    assert_eq!(code, GAVE_UP, "{stderr}");
    for said in [
        "STARTUP PHASE CONNECT timeout_ms=-1 exit_on_failure=false arm=RetryInBackground",
        "STARTUP PHASE LISTEN timeout_ms=0 exit_on_failure=true arm=OnceThenFail",
        "listen phase gave up and listen/exit_on_failure is true: ",
        &taken.refusal(),
    ] {
        assert!(stderr.contains(said), "missing {said:?}\n{stderr}");
    }
    assert!(!stderr.contains("came up on"), "{stderr}");
}

/// `--listen-exit-on-failure false` brings the node up on the addresses it got, and it says which
/// it did not get.
#[test]
fn a_listen_phase_that_may_fail_brings_the_node_up_on_what_it_got() {
    let taken = Taken::new();
    let dead = refusing_port();
    let mut more = giving_up_on(&dead);
    more.extend(["--listen-exit-on-failure", "false"].map(String::from));
    let Ran { code, stderr, .. } = peer(&one_taken_of_two(&taken), &more);
    assert_eq!(code, GAVE_UP, "{stderr}");
    let short = format!(
        "came up on 1 of 2 listen endpoint(s); NOT bound: {}",
        taken.locator()
    );
    for said in [
        "STARTUP PHASE LISTEN timeout_ms=0 exit_on_failure=false arm=OnceThenSkip",
        &short,
        "ADVERTISED SELF LOCATOR",
        // The connect phase is what ended it.
        "connect phase gave up",
    ] {
        assert!(stderr.contains(said), "missing {said:?}\n{stderr}");
    }
}

/// `--listen-timeout` and `--listen-retry` are the policy the listen phase runs under.
#[test]
fn a_bounded_listen_phase_is_paced_by_its_own_schedule() {
    let taken = Taken::new();
    let Ran { code, stderr, .. } = peer(
        &taken.locator(),
        &["--listen-timeout", "40", "--listen-retry", "10,20,2"],
    );
    assert_eq!(code, GAVE_UP, "{stderr}");
    for said in [
        "STARTUP PHASE LISTEN timeout_ms=40 exit_on_failure=true arm=RetryThenFail \
         retry=10ms/20ms/x2",
        "listen phase gave up",
    ] {
        assert!(stderr.contains(said), "missing {said:?}\n{stderr}");
    }
}

/// The same policy written in a document, `connect/{timeout_ms,exit_on_failure,retry}`, is the one
/// the node runs under, and the run reports the keys applied.
#[cfg(feature = "zenoh-config")]
#[test]
fn a_document_that_bounds_the_connect_phase_ends_the_node() {
    let dir = crate::program::Dir::new();
    let dead = refusing_port();
    let doc = dir.write(
        "bounded.json5",
        &format!(
            r#"{{ mode: "peer",
                  listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
                  connect: {{ endpoints: ["tcp/{}"], timeout_ms: 40, exit_on_failure: true,
                              retry: {{ period_init_ms: 10, period_max_ms: 20,
                                        period_increase_factor: 2 }} }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#,
            dead.addr()
        ),
    );
    let Ran { code, stderr, .. } = run(&["--config", &doc, "--subscribe", "demo/**"]);
    assert_eq!(code, GAVE_UP, "{stderr}");
    let said = "STARTUP PHASE CONNECT timeout_ms=40 exit_on_failure=true arm=RetryThenFail \
                retry=10ms/20ms/x2";
    assert!(stderr.contains(said), "missing {said:?}\n{stderr}");
    let applied = stderr
        .lines()
        .find(|l| l.contains("APPLIED [") && !l.contains("NOT APPLIED"))
        .unwrap_or_else(|| panic!("the run says what it applied\n{stderr}"));
    for key in ["connect/timeout_ms", "connect/exit_on_failure"] {
        assert!(applied.contains(key), "{key} is applied: {applied}");
    }
}

/// The document without the clause states nothing of the connect phase, which stays upstream's
/// default. The run ends for an address it cannot have.
#[cfg(feature = "zenoh-config")]
#[test]
fn a_document_that_states_no_bound_leaves_the_connect_phase_unbounded() {
    let dir = crate::program::Dir::new();
    let dead = refusing_port();
    let taken = Taken::new();
    let doc = dir.write(
        "unbounded.json5",
        &format!(
            r#"{{ mode: "peer",
                  listen: {{ endpoints: ["{}"] }},
                  connect: {{ endpoints: ["tcp/{}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#,
            taken.locator(),
            dead.addr()
        ),
    );
    let Ran { code, stderr, .. } = run(&["--config", &doc, "--subscribe", "demo/**"]);
    assert_eq!(code, GAVE_UP, "{stderr}");
    let said = "STARTUP PHASE CONNECT timeout_ms=-1 exit_on_failure=false arm=RetryInBackground";
    assert!(stderr.contains(said), "missing {said:?}\n{stderr}");
}
