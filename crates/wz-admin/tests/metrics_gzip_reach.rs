// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The compressor of the metrics leg (`metrics-gzip`) is the zenoh preset's alone: the owner's
//! decision of 2026-12-09 takes it there and keeps every byte of it out of a build of an MCU, of
//! lwIP and of the pico ABI. Each build is asked of cargo, by `cargo tree` of the crate with every
//! feature it has, so a feature line added anywhere that reaches the compressor from one of them
//! is found whatever the feature is called.

use std::path::Path;
use std::process::{Command, Stdio};

/// The package that carries the compressor.
const COMPRESSOR: &str = "flate2";

/// The crates of the builds that carry none of it: the MCU session and stack, the lwIP session and
/// link, and the pico ABI with its library and extension.
const WITHOUT: [&str; 7] = [
    "wz-session-mcu",
    "wz-mcu-stack",
    "wz-session-lwip",
    "wz-link-lwip",
    "wz-capi-pico",
    "wz-capi-pico-lib",
    "wz-capi-pico-ext",
];

/// The packages of the normal and build graph of `package` under `features`, one `name vX.Y.Z` a
/// line. Pinned to the committed lockfile and taking no build lock, as the demo's graph is read
/// (`wz-integration-tests`, `cargo_tree_of_demo`).
fn graph(package: &str, features: &[&str]) -> String {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate lives in the workspace's directory");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = Command::new(cargo)
        .current_dir(crates)
        .args(["tree", "-p", package, "--edges", "normal,build"])
        .args(["--prefix", "none", "--format", "{p}", "--locked"])
        .args(features)
        .stdin(Stdio::null())
        .output()
        .expect("cargo runs");
    assert!(
        out.status.success(),
        "`cargo tree -p {package}` failed ({}): {}",
        out.status,
        String::from_utf8_lossy(&out.stderr).trim()
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Whether `graph` names `package`.
fn names(graph: &str, package: &str) -> bool {
    graph.lines().any(|line| {
        line.split_once(' ')
            .is_some_and(|(name, _)| name == package)
    })
}

/// No build of an MCU, of lwIP or of the pico ABI reaches the compressor, with every feature of
/// its crate on. CONTROL first: the zenoh preset's graph, by default and on the cooperative engine
/// alone, names it, so a probe that could not see the package would not pass the claim. Turned red
/// by a feature of one of those crates that turns `metrics-gzip` on, or by a preset that stops
/// carrying it.
#[test]
fn the_metrics_compressor_reaches_no_build_of_an_mcu_lwip_or_the_pico_abi() {
    assert!(
        names(&graph("zenoh", &[]), COMPRESSOR),
        "CONTROL: the zenoh preset carries {COMPRESSOR}"
    );
    assert!(
        names(
            &graph(
                "zenoh",
                &["--no-default-features", "--features", "engine-coop"]
            ),
            COMPRESSOR
        ),
        "CONTROL: the zenoh preset on the cooperative engine carries {COMPRESSOR}"
    );
    let reached: Vec<&str> = WITHOUT
        .into_iter()
        .filter(|package| names(&graph(package, &["--all-features"]), COMPRESSOR))
        .collect();
    assert!(
        reached.is_empty(),
        "{COMPRESSOR} reaches the builds of {reached:?}, which carry none of the compressor"
    );
}
