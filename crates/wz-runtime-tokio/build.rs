// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which items of `wz_session_core::link::SessionRuntime` the session core of this build
//! declares, as the cfgs the AP profile's binding (`src/runtime_impl.rs`) and what it names read.
//!
//! The session core declares them on features of its own, and Cargo unifies those across the
//! graph: any crate in it (this crate's `transport-qos`, `adminspace-core` through the admin
//! crate, a consumer's own dependency line) can turn them on while this crate's
//! `transport-unicast` stays off. A feature of this crate therefore cannot say whether the
//! items are declared; the session core's build script says it (`links = "wz_session_core"`),
//! and Cargo hands what it says to this direct dependent as `DEP_WZ_SESSION_CORE_<KEY>`.
//!
//! It reads the router core's statement of the items its engine implements the same way
//! (`links = "wz_router_core"`, `src/router_forward/router_engine.rs`): the cooperative engine in
//! the same graph turns the router core's `transport-shm` on while this crate's stays off.
//!
//! It also hands rustc the long version the compiled plugin registry states
//! (`compiled_plugins`), in a build that has the registry alone, so that no other build is made
//! again when the tree's history moves.

// `wz_script_alone` is no build's: `scripts/lib/leg_forms.py` compiles this script with it, by rustc
// and without the build dependencies, to ask which cfgs a form sets. Only what needs a build
// dependency, and states no cfg, stands under its absence.
#![allow(unexpected_cfgs)]

/// The metadata variable of the session core or the router core for each fact, and the cfg this
/// crate reads it as.
const FACTS: [(&str, &str); 3] = [
    // `SessionRuntime::EntropyDraw` and `SessionRuntime::ActionsHandle`.
    (
        "DEP_WZ_SESSION_CORE_UNICAST_RUNTIME_ITEMS",
        "wz_unicast_runtime_items",
    ),
    // `WrapsActions`.
    ("DEP_WZ_SESSION_CORE_WRAP_ACTIONS", "wz_wrap_actions"),
    // `RouterEngine::shm_resolver` and `RouterEngine::relay_holds`.
    (
        "DEP_WZ_ROUTER_CORE_TRANSPORT_SHM",
        "wz_router_transport_shm",
    ),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for (var, cfg) in FACTS {
        println!("cargo:rustc-check-cfg=cfg({cfg})");
        println!("cargo:rerun-if-env-changed={var}");
        if std::env::var(var).is_ok_and(|declared| declared == "1") {
            println!("cargo:rustc-cfg={cfg}");
        }
    }
    #[cfg(not(wz_script_alone))]
    if std::env::var_os("CARGO_FEATURE_ADMINSPACE_PLUGINS_HANDLERS").is_some() {
        wz_codegen_build::emit_plugin_long_version();
    }
}
