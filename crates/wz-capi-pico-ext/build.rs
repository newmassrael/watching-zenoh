// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The library's SONAME, the core library it imports from, where the link finds that core, and
//! on an MSVC target linked by the toolchain's own linker the link without Visual Studio's
//! libraries, as the core's library has it (`wz_cdylib_build::emit_pico_ext_library`).
//!
//! The SONAME is the name the package that ships the library gives it (`WZ_CAPI_PICO_EXT_NAME`),
//! its target's (`zext_pico`) when it gives none, since a package renames the file it ships and a
//! program records the SONAME. The core is named by its library name (`WZ_CAPI_PICO_CORE_NAME`, `wz_capi_pico` when the build
//! names none), which the package that ships the two gives it, so the additional library of a
//! renamed core imports that core. `wz_cdylib_build::emit_pico_ext_library` writes the macro every
//! block of imports is written in (`src/core_view.rs`): on Windows it names the core's DLL itself
//! (`raw-dylib`), and nothing more is needed here. Elsewhere the core is a cdylib of another crate,
//! which cargo cannot name as a dependency of this one, so the build that makes the two names the
//! directory of the core it built: `WZ_CAPI_PICO_CORE_DIR`, the directory holding `lib<core>.so`
//! (`.dylib` on Apple targets). This library then records the core as a library it needs, so the
//! system loads the core with it and refuses it over a core without the functions it imports.
//!
//! Without the directory the imports stay for the program's own link of both libraries to resolve,
//! which is how a workspace build compiles this crate: an ELF shared object may leave them, and an
//! Apple one is told to (`-undefined dynamic_lookup`).

fn main() {
    // The core's features the transfer endpoint's binding to a session is compiled under
    // (`crates/wz-capi-pico/src/transfer_endpoint.rs`), which this library does not offer: the
    // binding calls doors of the core this library's view does not import and keeps the core's
    // time base by its Rust type, so its doors are the core library's alone. Named here so the
    // shared file's `cfg` reads as off, not as a name nothing declares.
    println!(
        "cargo:rustc-check-cfg=cfg(feature, values(\"publication-options\", \"link-peer\", \"connectivity\"))"
    );
    // The `cfg` of a core whose additional doors are this library: `door_reads.rs`, which both
    // compile, leaves out under it what only a door of the core's own calls.
    println!("cargo:rustc-check-cfg=cfg(wz_additional_apart)");
    // The `cfg`s the core's build states which of its doors read a sized struct by
    // (`sized_in.rs`): this library compiles that file for the additional features' doors alone,
    // each of which does. They are this library's own doors, which `wz_additional_apart` does not
    // take out, and the split form gives that `cfg` to every crate of the target, this one too: so
    // the read is stated as an own door's (`wz_reads_sized`), not as an additional door's of a
    // core, which that `cfg` leaves out.
    println!("cargo:rustc-check-cfg=cfg(wz_reads_sized)");
    println!("cargo:rustc-check-cfg=cfg(wz_additional_reads_sized)");
    println!("cargo:rustc-cfg=wz_reads_sized");
    let core = wz_cdylib_build::emit_pico_ext_library("zext_pico");
    println!("cargo:rerun-if-env-changed=WZ_CAPI_PICO_CORE_DIR");
    // The target's, not this build script's host: a cross build reads the target's environment.
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        return;
    }
    let apple = std::env::var("CARGO_CFG_TARGET_VENDOR").as_deref() == Ok("apple");
    match std::env::var("WZ_CAPI_PICO_CORE_DIR") {
        Ok(dir) if !dir.is_empty() => {
            println!("cargo:rustc-link-search=native={dir}");
            println!("cargo:rustc-link-lib=dylib={core}");
        }
        _ if apple => println!("cargo:rustc-cdylib-link-arg=-Wl,-undefined,dynamic_lookup"),
        _ => {}
    }
}
