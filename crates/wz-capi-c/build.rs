// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2103 (open-debt item 521) — this crate's `cdylib` gets a SONAME.
//!
//! Sharper here than anywhere else in the workspace: the whole claim of this
//! crate is that it is a BINARY DROP-IN for zenoh-c, and a library a consumer
//! cannot redistribute is not a drop-in for one it can. The reason and the
//! platform rule live in `wz_cdylib_build`.

fn main() {
    wz_cdylib_build::emit_soname("wz_capi_c");
    // The conformance digest of this build, read from the configuration it was built with, which
    // `wz_capi_c_conformance_digest` hands out (`src/conformance.rs`).
    wz_conformance_build::emit("c");
    // The tokio engine's node behind a session handle (`router-node` on `engine-tokio`), which the
    // doors reach apart from the registry of faces. On the cooperative engine the session itself
    // routes between its faces and the doors reach it as any session.
    println!("cargo:rustc-check-cfg=cfg(wz_tokio_node)");
    if std::env::var_os("CARGO_FEATURE_ROUTER_NODE").is_some()
        && std::env::var_os("CARGO_FEATURE_ENGINE_TOKIO").is_some()
    {
        println!("cargo:rustc-cfg=wz_tokio_node");
    }
}
