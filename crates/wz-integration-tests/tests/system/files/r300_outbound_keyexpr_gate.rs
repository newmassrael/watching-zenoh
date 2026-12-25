// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Layer E — the form of a key the demo makes of an argv text.
//!
//! The demo judges the keys of its declaring flags as it reads them, so a text
//! that is no key expression ends it with exit code 2 and a line naming the flag
//! and the text, before it connects. The judgement itself is unit-tested beside
//! `validate_keyexpr`; this fixture pins the plumbing from argv to the exit code.

use std::process::{Command, Stdio};

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::wz_ap_demo_binary_with;

/// Run wz-ap-demo with `flags` and a `--connect` target nothing can listen at, which a
/// demo that judges its keys first never dials.
fn run_demo(flags: &[&str]) -> (Option<i32>, String) {
    let demo = wz_ap_demo_binary_with(&["engine-coop"]);
    let output = Command::new(&demo)
        .args(["--connect", "127.0.0.1:0"])
        .args(flags)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output_bounded()
        .expect("spawn wz-ap-demo");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Every declaring flag refuses a malformed text and one a canonizer would
/// rewrite. `--queryable` needs its `--reply`, which the demo asks for first.
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo argv-only); Layer E runs via --ignored"]
fn a_flag_whose_text_is_no_key_expression_ends_the_demo_before_it_connects() {
    for text in ["home//temp", "home/**/*"] {
        for flags in [
            &["--key", text][..],
            &["--queryable", text, "--reply", "x"][..],
            &["--declare-token", text][..],
        ] {
            let (exit, stderr) = run_demo(flags);
            assert_eq!(exit, Some(2), "{flags:?}\n--- stderr ---\n{stderr}");
            assert!(
                stderr.contains(&format!("{}={text:?} is no key expression", flags[0])),
                "{flags:?}\n--- stderr ---\n{stderr}"
            );
        }
    }
}
