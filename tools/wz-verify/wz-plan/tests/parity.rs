// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The port against the Python it ports on this repository's HEAD (`wz-plan parity`): the units
//! and the digest of each, which both read from every lane of the tree, so it runs by name in a
//! release build: `cargo test --release -p wz-plan --test parity -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use wz_plan::parity::DEFAULT_RUNS;

/// How long one run of both sides may take before it fails and is left running, so a run that
/// never ends cannot take the other's finding with it (`wz_corpus::hold`). In a release build each
/// of the two runs over 474 units took under 115 s, and twelve minutes is over six times that,
/// room for a machine shared with other runs. It is under the fifteen minutes a run on a machine
/// of the fleet may hold it alone (`alone_quiet_within` in bx.toml).
const RUN_LIMIT: Duration = Duration::from_secs(720);

/// The checkout this crate is in.
fn this_repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .expect("the checkout this crate is in")
}

#[test]
#[ignore = "reads every lane of this repository with both planners; run by name"]
fn the_port_lists_and_digests_this_repositorys_units_as_the_python_does() {
    let root = this_repository();
    let mut differ: Vec<String> = Vec::new();
    for run in DEFAULT_RUNS {
        let label = run.join(" ");
        let (root, args) = (root.clone(), run.to_vec());
        let done = wz_corpus::hold::within(RUN_LIMIT, move || {
            Command::new(env!("CARGO_BIN_EXE_wz-plan"))
                .arg("--root")
                .arg(&root)
                .arg("parity")
                .arg("--")
                .args(args)
                .output()
        });
        let (out, took) = match done {
            Ok((Ok(out), took)) => (out, took),
            Ok((Err(e), _)) => {
                wz_corpus::hold::failed("wz-plan", "parity", &format!("{label}: not started: {e}"))
            }
            Err(after) => wz_corpus::hold::failed(
                "wz-plan",
                "parity",
                &format!(
                    "{label} was still going after {:.1}s, past the limit of {RUN_LIMIT:?}; it is \
                     left running",
                    after.as_secs_f64()
                ),
            ),
        };
        let said = String::from_utf8_lossy(&out.stdout);
        wz_corpus::hold::note(&format!(
            "wz-plan hold parity {label}: exit {:?} in {:.1}s of a limit of {RUN_LIMIT:?}",
            out.status.code(),
            took.as_secs_f64()
        ));
        if !out.status.success() {
            let found = format!("{said}{}", String::from_utf8_lossy(&out.stderr));
            wz_corpus::hold::finding("wz-plan", "parity", &found);
            differ.push(found);
        }
    }
    // Red if the port lists another unit, or keys one by another digest, than the Python.
    assert!(differ.is_empty(), "{}", differ.join(""));
}
