// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// R2072 (open-debt item 496) — `--check-topology` reaches the BINARY.
//
// ## Why a process test and not another unit test
//
// The unit witnesses in `args::stock_config_tests` judge `check_topology`, and
// they would all still pass if `main` never called it. That is precisely the
// class open-debt item 479 names — code that can answer a question while no
// shipping surface asks it — and item 496 was that class's newest instance:
// R2070b shipped `validate_topology` with no caller outside its own tests.
// Closing 496 with a function that only unit tests reach would re-open it one
// layer up, so the seam that must be witnessed is argv -> exit status, and only
// running the binary witnesses that.
//
// Deterministic by construction: two small files on disk, no socket and no
// clock, and the names they give their nodes are compared, never resolved. The
// verdict is a property of the documents, so this test reproduces on a machine
// with nothing listening.

#![cfg(feature = "zenoh-config")]

use crate::program::{run, Dir, Ran};

/// A router listening on a routable name, and a peer that dials exactly it.
const RTR: &str =
    r#"{ id: "rtr", mode: "router", listen: { endpoints: ["tcp/node9.invalid:7447"] } }"#;
const EDGE_TO_RTR: &str =
    r#"{ id: "edge", mode: "peer", connect: { endpoints: ["tcp/node9.invalid:7447"] } }"#;
/// The same peer, one digit off — nothing in the set answers it.
const EDGE_TO_NOWHERE: &str =
    r#"{ id: "edge", mode: "peer", connect: { endpoints: ["tcp/node8.invalid:7447"] } }"#;

/// The demo asked to check the deployment these documents are.
fn check(paths: &[&str]) -> Ran {
    check_with_external(paths, &[])
}

/// R2117 (open-debt item 498) — the same run, plus the listeners this
/// deployment does not manage.
fn check_with_external(paths: &[&str], external: &[&str]) -> Ran {
    let mut args = Vec::new();
    for path in paths {
        args.extend(["--check-topology", path]);
    }
    for endpoint in external {
        args.extend(["--check-topology-external", endpoint]);
    }
    run(&args)
}

/// The binary answers a deployment that can work with 0, and the one-digit
/// variant that cannot with 2.
///
/// The pair is the whole point, and it is stated in ONE test so neither half
/// can be read without the other: a wiring that always exited 0 would pass the
/// first assertion, and one that always exited 2 would pass the second.
#[test]
fn the_binary_answers_a_working_deployment_with_zero_and_a_broken_one_with_two() {
    let dir = Dir::new();
    let rtr = dir.write("rtr.json5", RTR);
    let good = dir.write("edge-good.json5", EDGE_TO_RTR);
    let bad = dir.write("edge-bad.json5", EDGE_TO_NOWHERE);

    let Ran { code, stderr, .. } = check(&[&rtr, &good]);
    assert_eq!(
        code,
        Some(0),
        "a router and the peer that dials it is a deployment that works: {stderr}"
    );
    assert!(
        stderr.contains("2 node(s) can form the network they describe"),
        "{stderr}"
    );

    let Ran { code, stderr, .. } = check(&[&rtr, &bad]);
    assert_eq!(code, Some(2), "nothing here listens on node8: {stderr}");
    assert!(
        stderr.contains(r#"edge connects to "tcp/node8.invalid:7447""#),
        "{stderr}"
    );
    // And it started nothing on the way to saying so. A run that had opened a
    // session would have logged one, and the whole value of this flag is that
    // the answer costs no startup.
    assert!(!stderr.contains("Established"), "{stderr}");
}

/// A path the binary cannot open is named, and the remaining node is NOT judged
/// without it.
///
/// The absent file here is the router, so a binary that skipped it would report
/// a dangling dial about a deployment that is fine — three findings caused by a
/// typo in a path. The negative assertion is the one that carries this test.
#[test]
fn the_binary_names_a_file_it_cannot_open_rather_than_judging_the_rest() {
    let dir = Dir::new();
    let edge = dir.write("edge.json5", EDGE_TO_RTR);
    let absent = dir.path("rtr.json5");

    let Ran { code, stderr, .. } = check(&[&edge, &absent]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("cannot read"), "{stderr}");
    assert!(stderr.contains("rtr.json5"), "{stderr}");
    assert!(
        !stderr.contains("which no node here listens on"),
        "the set was judged without a file that could not be read: {stderr}"
    );
}

/// R2117 (open-debt item 498) — THE FRAGMENT REACHES THE BINARY, AND SO DOES
/// THE PRICE OF DECLARING ONE.
///
/// # Why this is a process test too
///
/// The unit witnesses in `zenoh_config` judge `validate_topology_with_external`
/// and would all still pass if `main`'s argv never carried the flag to it —
/// item 479's class, and the reason item 496 needed this file in the first
/// place. The seam is argv -> exit status.
///
/// # Why one test and not three
///
/// The three assertions are one claim: widening is USABLE and it is not FREE.
/// Split apart, a build that accepted the flag and ignored it would pass the
/// first, and one that reported every declaration would pass the third.
#[test]
fn the_binary_takes_a_declared_outside_listener_and_charges_for_a_stray_one() {
    let dir = Dir::new();
    // A peer dialling a router that is NOT among these files. Read as closed,
    // this is the state item 498 filed: a working deployment reported broken.
    let edge = dir.write("edge.json5", EDGE_TO_RTR);

    let Ran { code, stderr, .. } = check(&[&edge]);
    assert_eq!(
        code,
        Some(2),
        "the closed reading must still refuse a bare fragment: {stderr}"
    );

    // Declared, the same files are a deployment that works -- and the report
    // SAYS what it assumed rather than reading like a closed set.
    let Ran { code, stderr, .. } = check_with_external(&[&edge], &["tcp/node9.invalid:7447"]);
    assert_eq!(
        code,
        Some(0),
        "a declared outside listener answers this dial: {stderr}"
    );
    assert!(
        stderr.contains("EXTERNAL edge -> \"tcp/node9.invalid:7447\""),
        "a green verdict over a fragment must name its assumption: {stderr}"
    );

    // And a declaration nothing dials is charged for, so widening cannot
    // quietly silence the next typo.
    let Ran { code, stderr, .. } = check_with_external(
        &[&edge],
        &["tcp/node9.invalid:7447", "tcp/node7.invalid:7447"],
    );
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains(r#""tcp/node7.invalid:7447" was declared external"#),
        "the stray declaration must be named: {stderr}"
    );
}

/// R2117 (open-debt item 498) — the widening with no set to widen is refused
/// rather than ignored.
///
/// The rule this file's sibling flags already follow: an operator who typed a
/// flag and got the demo's ordinary startup instead has been told nothing.
#[test]
fn the_binary_refuses_a_declared_listener_with_no_deployment_to_check() {
    let Ran { code, stderr, .. } = check_with_external(&[], &["tcp/node9.invalid:7447"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains("there is no set"),
        "the refusal must say what is missing: {stderr}"
    );
    assert!(!stderr.contains("Established"), "{stderr}");
}
