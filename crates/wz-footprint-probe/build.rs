// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! States the facade's features to the probe as `wz_feature = "<name>"` cfgs, read from the
//! facade's build (`DEP_WZ_FACADE_FEATURES`), and names every feature the facade declares as a
//! value of that cfg (`DEP_WZ_FACADE_DECLARED`), so a gate on a name the facade does not declare
//! is a warning, which the lanes refuse.

use std::env;

/// The comma-separated names of `var`, which the facade's build states.
fn names(var: &str) -> Vec<String> {
    println!("cargo::rerun-if-env-changed={var}");
    env::var(var)
        .unwrap_or_default()
        .split(',')
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

fn main() {
    let declared = names("DEP_WZ_FACADE_DECLARED");
    assert!(
        !declared.is_empty(),
        "wz-footprint-probe build.rs: the wz facade stated no features; its build script states \
         them under `links = \"wz-facade\"`"
    );
    let values: Vec<String> = declared.iter().map(|name| format!("{name:?}")).collect();
    println!(
        "cargo::rustc-check-cfg=cfg(wz_feature, values({}))",
        values.join(", ")
    );
    for name in names("DEP_WZ_FACADE_FEATURES") {
        println!("cargo::rustc-cfg=wz_feature={name:?}");
    }
}
