// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// wz facade build.rs — R311az-3b-ii cfg propagation.
//
// The `runtime-coop` feature pulls lwip-sys as a direct optional dep
// so `DEP_LWIP_LWIP_REAL_BUILD` (re-exposed by lwip-sys's `links =
// "lwip"` metadata) lands here. Mirror the same conversion logic that
// wz-link-lwip uses: when lwip-sys emits `=1`, the facade flips
// `lwip_real_build` on so `pub use wz_link_lwip as link_lwip;` is
// gated on the exact same condition as the wz-link-lwip body — no
// drift between "namespace re-exported" and "namespace populated".
//
// Without the `runtime-coop` feature the env var is empty (no lwip-
// sys edge) and `lwip_real_build` stays off, which the link_lwip
// re-export's `cfg(feature = "runtime-coop", lwip_real_build)` short-
// circuits via the feature half. So the cfg is harmless on AP-only
// builds; it costs a single `#[cfg]` check at type-resolution time.

//
// The facade also states, to the crates that depend on it directly, the features its build holds
// and every feature it declares (`links = "wz-facade"`): `DEP_WZ_FACADE_FEATURES` and
// `DEP_WZ_FACADE_DECLARED`, comma separated. A dependent that reaches the facade's surface
// under the facade's own features (`wz-footprint-probe`) gates on them; features unified on by
// another dependent of the facade are in the list, as they are in the facade's build.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::Path;

/// The features declared for a capability wz has not built, each with what is missing. A build that
/// asks for one is refused rather than made without it.
const NOT_BUILT: [(&str, &str); 1] = [(
    "runtime-tokio-uring",
    "no engine of wz reads a link through io_uring",
)];

/// Every key of the manifest's `[features]` table, in declaration order: an unindented
/// `name = ...` line of that table. A key this misses is caught by the check in `main`.
fn feature_keys(manifest: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut in_features = false;
    for line in manifest.lines() {
        if line.starts_with('[') {
            in_features = line.trim_end().starts_with("[features]");
            continue;
        }
        if !in_features || line.starts_with(char::is_whitespace) {
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((name, _)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            keys.push(name.to_string());
        }
    }
    keys
}

/// The variable cargo sets for feature `key` when the build holds it.
fn env_name(key: &str) -> String {
    format!("CARGO_FEATURE_{}", key.to_uppercase().replace('-', "_"))
}

/// States the features this build holds and those the manifest declares, and refuses a build
/// holding a feature the scan of the manifest did not find, whose list would leave it out.
fn state_features() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let manifest_path = Path::new(&manifest_dir).join("Cargo.toml");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let manifest = fs::read_to_string(&manifest_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", manifest_path.display()));
    let keys = feature_keys(&manifest);
    assert!(
        !keys.is_empty(),
        "wz build.rs: found no [features] keys in {}",
        manifest_path.display()
    );
    let declared: BTreeSet<String> = keys.iter().map(|k| env_name(k)).collect();
    for (var, _) in env::vars() {
        if var.starts_with("CARGO_FEATURE_") && !declared.contains(&var) {
            panic!(
                "wz build.rs: cargo enabled `{var}`, but the [features] scan of {} found no key \
                 for it, so the features this build states would leave it out",
                manifest_path.display()
            );
        }
    }
    let on: Vec<&str> = keys
        .iter()
        .filter(|k| env::var_os(env_name(k)).is_some())
        .map(String::as_str)
        .collect();
    println!("cargo::metadata=features={}", on.join(","));
    println!("cargo::metadata=declared={}", keys.join(","));
}

/// Refuses a build that asks for a feature of [`NOT_BUILT`].
fn refuse_not_built() {
    for (key, missing) in NOT_BUILT {
        if env::var_os(env_name(key)).is_some() {
            panic!("wz: the feature `{key}` is not built: {missing}. Build without it.");
        }
    }
}

fn main() {
    refuse_not_built();
    state_features();
    println!("cargo:rustc-check-cfg=cfg(lwip_real_build)");

    let mode = env::var("DEP_LWIP_LWIP_REAL_BUILD").unwrap_or_default();
    if mode == "1" {
        println!("cargo:rustc-cfg=lwip_real_build");
    }

    println!("cargo:rerun-if-env-changed=DEP_LWIP_LWIP_REAL_BUILD");
}
