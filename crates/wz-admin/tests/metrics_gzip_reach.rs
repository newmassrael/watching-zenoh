// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The compressor of the metrics leg (`metrics-gzip`) is the zenoh preset's alone: the owner's
//! decision of 2026-12-09 takes it there and keeps every byte of it out of a build of an MCU, of
//! lwIP and of the pico ABI. Each build is asked of cargo, by `cargo tree` of the crate with every
//! feature it has, so a feature line added anywhere that reaches the compressor from one of them
//! is found whatever the feature is called.

use wz_test_panics as _;

use std::process::{Command, Stdio};

/// The package that carries the compressor.
const COMPRESSOR: &str = "flate2";

/// The crates of the builds that carry none of it, each with every feature it has: the MCU session
/// and stack, the lwIP session and link, and the pico ABI with its library and extension.
const WITHOUT: [&str; 7] = [
    "wz-session-mcu",
    "wz-mcu-stack",
    "wz-session-lwip",
    "wz-link-lwip",
    "wz-capi-pico",
    "wz-capi-pico-lib",
    "wz-capi-pico-ext",
];

/// The pico ABI's library without `std` in the arm of its admin space, the one the release
/// package carries (`configs/profiles/host-peer-ext-admin.conf`): an admin space of a preset
/// upstream does not compress.
const PICO_ADMIN_ARM: [&str; 3] = [
    "--no-default-features",
    "--features",
    "abi/default,abi/admin-space",
];

/// The builds of the presets upstream compresses in: zenoh's, by default and on the cooperative
/// engine alone, and zenoh-c's on the cooperative engine with its admin space (`queryable`), as
/// zenoh-c links zenoh's metrics leg.
const WITH: [(&str, &[&str]); 3] = [
    ("zenoh", &[]),
    (
        "zenoh",
        &["--no-default-features", "--features", "engine-coop"],
    ),
    (
        "wz-capi-c",
        &["--no-default-features", "--features", "os-host,queryable"],
    ),
];

/// The packages of the normal and build graph of `package` under `features`, one `name vX.Y.Z` a
/// line. Pinned to the committed lockfile and taking no build lock, as the demo's graph is read
/// (`wz-integration-tests`, `cargo_tree_of_demo`).
fn graph(package: &str, features: &[&str]) -> String {
    // The graph is read from every manifest of the workspace and its lockfile.
    let crates = wz_codegen_build::data_dir("crates");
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
/// its crate on, nor the pico library without `std` in the arm of its admin space. CONTROL first:
/// the builds of the presets upstream compresses in name it, so a probe that could not see the
/// package would not pass the claim. Turned red by a feature of one of those crates that turns
/// `metrics-gzip` on, or by a preset that stops carrying it.
#[test]
fn the_metrics_compressor_reaches_no_build_of_an_mcu_lwip_or_the_pico_abi() {
    for (package, features) in WITH {
        assert!(
            names(&graph(package, features), COMPRESSOR),
            "CONTROL: {package} {features:?} carries {COMPRESSOR}"
        );
    }
    let mut reached: Vec<String> = WITHOUT
        .into_iter()
        .filter(|package| names(&graph(package, &["--all-features"]), COMPRESSOR))
        .map(str::to_owned)
        .collect();
    if names(&graph("wz-capi-pico-lib", &PICO_ADMIN_ARM), COMPRESSOR) {
        reached.push(format!("wz-capi-pico-lib {PICO_ADMIN_ARM:?}"));
    }
    assert!(
        reached.is_empty(),
        "{COMPRESSOR} reaches the builds of {reached:?}, which carry none of the compressor"
    );
}
