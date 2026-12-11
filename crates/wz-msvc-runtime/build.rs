// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The C runtime a library that links this crate takes (`src/c_runtime.rs`): on an MSVC target
//! under a sanitizer, the toolset's, each of its libraries named for the linker and this crate's
//! labels left undefined (`toolset_c_runtime`); anywhere else this crate's own, which names none.

include!("src/c_runtime.rs");

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/c_runtime.rs");
    println!("cargo:rustc-check-cfg=cfg({TOOLSET_C_RUNTIME_CFG})");
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    if links_toolset_c_runtime(&var("CARGO_CFG_TARGET_ENV"), &var("CARGO_CFG_SANITIZE")) {
        println!("cargo:rustc-cfg={TOOLSET_C_RUNTIME_CFG}");
        for library in TOOLSET_C_RUNTIME_LIBRARIES {
            println!("cargo:rustc-link-lib=dylib={library}");
        }
    }
}
