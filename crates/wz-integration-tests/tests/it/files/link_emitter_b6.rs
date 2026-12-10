// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// R63 — SCE B6 link-kind C11 emitter audit. Replaces the SCE B6
// validation that the deleted `wz-runtime-coop` crate's compile-
// time codegen step performed, but reframes it as a focused Layer 3
// emit-output check instead of a host-build skeleton crate.
//
// R311ah — extends the audit to the session-layer sibling
// (sources/links/lwip_udp_session.scxml). Phase W landing of
// wz-runtime-coop will compile both wrappers; this Layer 3 gate
// pins the codegen contract for both SCXMLs ahead of that landing.
//
// What this test proves:
//
//   1. `sce-codegen generate --language c11` against a `link`-kind
//      SCXML emits a single .h output file (the per-link wrapper
//      header).
//   2. The emit contains the load-bearing tokens from the B6
//      contract:
//        - the `#include "sce/forge/link.h"` pull-in of the
//          forge-runtime C contract
//        - the `<name>_link_t` typedef composing a `sce_forge_link_t`
//          driver handle
//        - the LINK_CLASS / FRAMER_REF / BACKPRESSURE macros
//          round-tripping the SCXML's <sce:link-class> /
//          <sce:framer ref="..."/> / <sce:backpressure> bodies.
//
// What this test does NOT prove (vs. the deleted wz-runtime-coop
// crate):
//
//   - The emit does NOT compile into a real lwIP runtime here.
//     The host-build skeleton in wz-runtime-coop was likewise NOP
//     (no actual `udp_recv` / `udp_sendto` wired), so removing
//     the cc-compile step loses no production-grade behaviour —
//     only an audit artefact. Phase W's MCU cross-compile will
//     re-introduce a compiled lwIP runtime crate with real
//     driver code, and this Layer 3 test stays as the
//     codegen-side gate next to it.
//
// Where it runs. R63 kept these two tests in the always-run set on the
// sentence "CI runs the bootstrap before `cargo test`". That was a
// sentence, not a mechanism: the job that runs Layer C1 (`cargo test
// --workspace`) builds no sce-codegen, so there they printed a skip and
// passed, and no lane named them -- they have not run in any hosted job
// since the jobs were split. They are `#[ignore]`d now and owned by Layer
// B, which runs in the job that builds `vendor/sce/target/release/sce-codegen`.
// `scripts/run-ci.sh` selects
// them with `--ignored` and a count guard, and Layer E's sweep skips them by
// the `sce_b6` token in their names (they need no pico CLI and no demo).
//
// The binary is the `sce-codegen` test fixture (`scripts/lib/fixtures.toml`),
// which each test asks for, so a run by name builds it or takes the machine's
// stored build; one that cannot be made, or whose provenance cannot be read,
// fails the test rather than passing it unjudged.

use std::ffi::OsStr;
use std::path::PathBuf;

use wz_integration_tests::bounded::BoundedOutput as _;

fn sce_workspace() -> PathBuf {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    PathBuf::from(manifest).join("../../vendor/sce")
}

fn link_scxml(name: &str) -> PathBuf {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    PathBuf::from(manifest).join(format!("../../sources/links/{name}.scxml"))
}

fn emit_link_c11(scxml_name: &str) -> String {
    wz_codegen_build::ensure_fixture("sce-codegen");
    let codegen = wz_codegen_build::SceCodegen::find(&sce_workspace()).unwrap_or_else(|bin| {
        panic!(
            "sce-codegen is absent at {} although the sce-codegen fixture \
             (scripts/lib/fixtures.toml) was made",
            bin.display()
        )
    });

    // PRESENT is not PINNED: the existence test above cannot tell them apart. A binary built from
    // another vendor/sce revision emits confidently from that revision's
    // templates, so this test would compare wz's link SCXML against an SCE it
    // is not pinned to and report the difference as a wz defect — the shape
    // R311y774 walked into with a stale demo binary and R311y776 had to
    // retract. Refuse, and name the one command that repairs it: a test cannot
    // rebuild the toolchain it is testing with.
    // A provenance that cannot be read (a tree without vendor/sce's history)
    // is no evidence of a foreign binary and none of the pinned one either, so
    // the test cannot judge and fails with that reason.
    match wz_codegen_build::sce_codegen_provenance(&sce_workspace()) {
        wz_codegen_build::Provenance::Matches => {}
        v => panic!("{}", v.explain()),
    }

    let out_dir = tempfile::tempdir().expect("create tempdir");
    let scxml = link_scxml(scxml_name);
    let args = [
        OsStr::new("generate"),
        OsStr::new("--language"),
        OsStr::new("c11"),
        OsStr::new("--output-dir"),
        out_dir.path().as_os_str(),
        scxml.as_os_str(),
    ];
    if let Err(refusal) = codegen.run_with(args, |cmd| cmd.output_bounded()) {
        panic!("sce-codegen for {scxml_name}: {refusal}");
    }

    let entries: Vec<_> = std::fs::read_dir(out_dir.path())
        .expect("read_dir tempdir")
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("h"))
        .collect();
    assert_eq!(
        entries.len(),
        1,
        "expected exactly one .h emit for {scxml_name}"
    );

    std::fs::read_to_string(entries[0].path()).expect("read emit")
}

fn assert_b6_tokens(emit: &str, tokens: &[&str]) {
    for token in tokens {
        assert!(
            emit.contains(token),
            "B6 emit missing load-bearing token `{token}`; full emit:\n{emit}"
        );
    }
}

#[test]
#[ignore = "builds or takes the sce-codegen fixture, minutes on a cold machine; Layer B runs via --ignored"]
fn r63_sce_b6_link_emitter_emits_expected_c11_shape() {
    let emit = emit_link_c11("lwip_udp_scout");

    let must_contain = [
        // pulls in the forge-runtime C contract
        r#"#include "sce/forge/link.h""#,
        // per-deploy wrapper composes the driver handle
        "lwip_udp_scout_link_t",
        "sce_forge_link_t driver;",
        // round-tripped SCXML body values
        r#"#define LWIP_UDP_SCOUT_LINK_CLASS "udp""#,
        r#"#define LWIP_UDP_SCOUT_LINK_FRAMER_REF "frame""#,
        r#"#define LWIP_UDP_SCOUT_LINK_BACKPRESSURE "drop""#,
        // 4 inline fns the wrapper exposes
        "lwip_udp_scout_link_init",
        "lwip_udp_scout_link_rx",
        "lwip_udp_scout_link_tx",
        "lwip_udp_scout_link_poll",
    ];
    assert_b6_tokens(&emit, &must_contain);
}

// R311ah — mirror gate for the session-layer link. Same B6-α
// contract, different SCXML body values: session uses `block`
// backpressure (reliability-bearing per session-fsm sec 6
// Reliability::Reliable baseline) where scout uses `drop`
// (best-effort scouting). Framer ref is `frame` (the zenoh
// transport frame codec wrapping session-fsm sec 6 outbound 3:
// init / open / close bodies) where scout uses `scout`.
#[test]
#[ignore = "builds or takes the sce-codegen fixture, minutes on a cold machine; Layer B runs via --ignored"]
fn r311ah_sce_b6_link_emitter_emits_expected_session_c11_shape() {
    let emit = emit_link_c11("lwip_udp_session");

    let must_contain = [
        r#"#include "sce/forge/link.h""#,
        "lwip_udp_session_link_t",
        "sce_forge_link_t driver;",
        r#"#define LWIP_UDP_SESSION_LINK_CLASS "udp""#,
        r#"#define LWIP_UDP_SESSION_LINK_FRAMER_REF "frame""#,
        r#"#define LWIP_UDP_SESSION_LINK_BACKPRESSURE "block""#,
        "lwip_udp_session_link_init",
        "lwip_udp_session_link_rx",
        "lwip_udp_session_link_tx",
        "lwip_udp_session_link_poll",
    ];
    assert_b6_tokens(&emit, &must_contain);
}
