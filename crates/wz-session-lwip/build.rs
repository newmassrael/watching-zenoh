// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// wz-session-lwip build.rs — lwip_real_build cfg relay (Stage 4b).
//
// Identical in shape to wz-link-lwip's build.rs. lwip-sys declares
// `links = "lwip"` and emits `cargo:lwip_real_build=<0|1>`; because
// lwip-sys is a DIRECT dependency of this crate, cargo re-exposes that
// metadata as the `DEP_LWIP_LWIP_REAL_BUILD` env var here. We convert it
// into `cargo:rustc-cfg=lwip_real_build`, which the crate-level
// `#![cfg(lwip_real_build)]` gate in src/lib.rs uses to collapse the
// whole crate to an empty body when no real lwIP build is present:
//
//   - host build:                lwip_real_build set      -> real body
//   - cross + WZ_LWIP_PORT set:   lwip_real_build set      -> real body
//   - cross + WZ_LWIP_PORT unset: lwip_real_build NOT set  -> empty crate
//
// The build-mode SSOT lives in lwip-sys's build.rs; this crate only
// relays the bit (no codegen — wz-session-lwip consumes the rx-pool
// SSOTs through wz-link-lwip's already-emitted socket aliases).
//
// It relays one statement of the runtime the same way: whether the runtime's
// datagram socket declares its waits (`DatagramSocket::Waits`, the heap form's),
// as the cfg `wz_runtime_heap_waits`. Cargo unifies the runtime's features across
// the graph, so this crate's `alloc` and `session-slot` cannot say it: another
// crate can give the runtime the heap while this one names neither form. The
// runtime states it (`links = "wz_runtime_coop"`) as `DEP_WZ_RUNTIME_COOP_HEAP_WAITS`.

const HEAP_WAITS: &str = "DEP_WZ_RUNTIME_COOP_HEAP_WAITS";

fn main() {
    println!("cargo:rustc-check-cfg=cfg(lwip_real_build)");
    println!("cargo:rerun-if-env-changed=DEP_LWIP_LWIP_REAL_BUILD");
    println!("cargo:rerun-if-changed=build.rs");

    let mode = std::env::var("DEP_LWIP_LWIP_REAL_BUILD").unwrap_or_default();
    if mode == "1" {
        println!("cargo:rustc-cfg=lwip_real_build");
    }

    println!("cargo:rustc-check-cfg=cfg(wz_runtime_heap_waits)");
    println!("cargo:rerun-if-env-changed={HEAP_WAITS}");
    if std::env::var(HEAP_WAITS).is_ok_and(|declared| declared == "1") {
        println!("cargo:rustc-cfg=wz_runtime_heap_waits");
    }
}
