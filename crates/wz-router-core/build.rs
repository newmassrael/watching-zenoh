// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which items of `wz_session_core::link::SessionRuntime` the session core of this build
//! declares, as the cfgs the router's own tests read: their runtime (`router_forward/test_session.rs`)
//! implements what the session core declares.
//!
//! Cargo unifies the session core's features across the graph, so a feature of this crate cannot
//! say whether the items are declared; the session core's build script says it
//! (`links = "wz_session_core"`), and Cargo hands what it says to this direct dependent as
//! `DEP_WZ_SESSION_CORE_<KEY>`.
//!
//! The other way round, it states which of its own features an item an engine implements is
//! under (a method of `face_io::FaceIo`, an item of `router_engine::RouterEngine`), as the
//! metadata of `links = "wz_router_core"` (`1` declared, `0` not): the engine's own features
//! cannot say it for the same reason, and a direct dependent reads each as
//! `DEP_WZ_ROUTER_CORE_<KEY>`.

/// The session core's metadata variable for each fact, and the cfg this crate reads it as.
const FACTS: [(&str, &str); 2] = [
    // `SessionRuntime::EntropyDraw` and `SessionRuntime::ActionsHandle`.
    (
        "DEP_WZ_SESSION_CORE_UNICAST_RUNTIME_ITEMS",
        "wz_unicast_runtime_items",
    ),
    // `WrapsActions`.
    ("DEP_WZ_SESSION_CORE_WRAP_ACTIONS", "wz_wrap_actions"),
];

/// The features of this crate an item an engine implements is under, and the metadata key each is
/// stated as.
const IMPLEMENTED_ITEMS: [(&str, &str); 7] = [
    ("CARGO_FEATURE_TRANSPORT_STATS", "transport_stats"),
    ("CARGO_FEATURE_RESOURCE_SNAPSHOT", "resource_snapshot"),
    ("CARGO_FEATURE_TRANSPORT_SHM", "transport_shm"),
    ("CARGO_FEATURE_SESSION_EXTSHM", "session_extshm"),
    (
        "CARGO_FEATURE_SESSION_CLOSE_INGRESS",
        "session_close_ingress",
    ),
    ("CARGO_FEATURE_ADMINSPACE_CORE", "adminspace_core"),
    (
        "CARGO_FEATURE_ROUTER_MULTICAST_FACES",
        "router_multicast_faces",
    ),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for (feature, key) in IMPLEMENTED_ITEMS {
        println!(
            "cargo:{key}={}",
            u8::from(std::env::var_os(feature).is_some())
        );
    }
    for (var, cfg) in FACTS {
        println!("cargo:rustc-check-cfg=cfg({cfg})");
        println!("cargo:rerun-if-env-changed={var}");
        if std::env::var(var).is_ok_and(|declared| declared == "1") {
            println!("cargo:rustc-cfg={cfg}");
        }
    }
}
