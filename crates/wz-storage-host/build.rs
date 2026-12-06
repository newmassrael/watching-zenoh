// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The storage manager's long version, which the plugin states (`src/plugin.rs`); asked only of a
//! build that has the plugin, so that no other build is made again when the tree's history moves.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_PLUGINS").is_some() {
        wz_codegen_build::emit_plugin_long_version();
    }
}
