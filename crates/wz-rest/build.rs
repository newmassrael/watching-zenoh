// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bridge's long version, which its admin record states (`src/admin.rs`); asked only of a
//! build that has the record, so that no other build is made again when the tree's history moves.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_ADMINSPACE_PLUGINS_HANDLERS").is_some() {
        wz_codegen_build::emit_plugin_long_version();
    }
}
