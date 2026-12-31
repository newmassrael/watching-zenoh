// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2103 (open-debt item 521) — give a `cdylib` target its SONAME.
//!
//! # The defect this closes
//!
//! Cargo emits a `cdylib` with no `DT_SONAME`. The ELF rule is then that the
//! linker records, in the CONSUMER's `DT_NEEDED`, whatever string it used to
//! find the library — and when the consumer links by PATH, that string is the
//! path. Measured on this tree before the fix:
//!
//! ```text
//! $ cc probe.c /home/…/target/release/libwz_capi_dissect.so -o probe
//! $ readelf -d probe | grep NEEDED
//!   (NEEDED)  Shared library: [/home/…/target/release/libwz_capi_dissect.so]
//! ```
//!
//! That program runs only where it was built. An absolute `DT_NEEDED` is not a
//! search key: the dynamic linker OPENS it, so `RPATH`, `$ORIGIN` and
//! `LD_LIBRARY_PATH` are never consulted, and the binary runs only on a machine
//! that has this build tree at this path. Linking by path is not an exotic
//! consumer either — it is what `target_link_libraries(app /abs/path/lib.so)`
//! generates, which is the ordinary CMake way to consume a prebuilt `.so`.
//!
//! With a SONAME the linker records the SONAME instead, and every one of those
//! search mechanisms works again.
//!
//! # Why this is a crate and not five copies of [`emit_soname`]
//!
//! Five crates in this workspace emit a `cdylib`. The only judgement in the
//! whole helper is [`SONAME_TARGET_OS`] — which platforms take `-soname` — and
//! a judgement duplicated five times is one that will be corrected in fewer
//! than five places. `wz-codegen-build` is the same shape and was created for
//! the same reason, out of three build scripts rather than five.
//!
//! # What is NOT checked here
//!
//! A build script cannot see whether the name it was handed is the name cargo
//! will actually give the artifact: there is no environment variable for the
//! lib TARGET name, only [`CARGO_PKG_NAME`]. So the name is an explicit
//! argument, deliberately, and the agreement between it and the file on disk is
//! `scripts/lib/cdylib_soname_gate.py`'s job — that gate derives the cdylib
//! crates from cargo metadata and reads the SONAME back out of the linked
//! artifact with `readelf`. A helper that guessed and a gate that read the
//! guess would be one statement checked against itself.
//!
//! [`CARGO_PKG_NAME`]: https://doc.rust-lang.org/cargo/reference/environment-variables.html
//!
//! # A C library stays loaded
//!
//! [`emit_c_library`] is what each C library's build script calls: the SONAME, and on an ELF target
//! the link argument that keeps the library loaded past its last `dlclose`.
//!
//! # The link of a Windows DLL without an SDK
//!
//! [`emit_link_without_sdk`] writes the import libraries of the system DLLs a crate of the
//! library's graph names by `#[link(name = ...)]`, where the link is the toolchain's own linker and
//! no Windows SDK is there to give them (`import_library`).
//!
//! # The build script of a pico C library
//!
//! [`emit_pico_library`] is the whole build script of a pico C library, wz's own and a pinning
//! repository's alike.
//!
//! # The version resource of a Windows DLL
//!
//! [`emit_version_resource`] hands the link of a DLL on an MSVC target its `VERSIONINFO`: the ABI
//! major and revision, the product version the package gives it, and the file name the library
//! is packaged under.
//!
//! # The unwind tables of the C a library compiles
//!
//! [`no_unwind_c_flags`] are the C compiler's flags a build script compiles C into a library that
//! never unwinds with, where [`target_drops_c_unwind_tables`] says the target drops Rust's own.
//!
//! # Control Flow Guard of the C a library compiles
//!
//! [`target_c_control_flow_guard`] says whether a build script compiles its C with
//! [`CONTROL_FLOW_GUARD_C_FLAG`]: on an MSVC target whose Rust is compiled with the guard's checks.
//!
//! # How the C a library compiles calls an import
//!
//! [`target_c_no_plt`] says whether a build script compiles its C with [`NO_PLT_C_FLAG`]: in a
//! shared library of x86-64 Linux that is bound when it is loaded.
//!
//! # What the C a library compiles lets others name
//!
//! [`target_c_hides_its_symbols`] says whether a build script compiles its C with
//! [`HIDDEN_C_FLAG`]: on a Unix, whose shared libraries export every function that is not hidden.
//!
//! # What a static library defines
//!
//! [`archive_defines`] reads the index of a static library a build script made, so the script can
//! refuse one that lacks what it asked for.
//!
//! # The file name of a Windows DLL
//!
//! [`dll_file_name`] is the one rule a DLL's file name follows, from the version it is named by
//! ([`ProductVersion`]): `<library>-<major>.dll` from 1.0 on, `<library>-0_<minor>.dll` before it.
//!
//! # The directories of the build in the C a library compiles
//!
//! [`target_c_path_map_flags`] are the C compiler's maps of the directories the library's Rust is
//! remapped from, so the C's debug information names them as the Rust's does. MSVC's librarian maps
//! none, so the members of the libraries it wrote are named after it ([`target_c_names_by_token`]),
//! and a library that names a directory of the build still stops the build.
//!
//! # A link that names no directory of the build
//!
//! [`stable_link`] is the program `wz-stable-link`'s rules: a DLL linked by `lld-link` through it
//! records each directory it read by a token, so two links of the same inputs write the same image
//! and the same symbols wherever they ran.

#[cfg(test)]
use wz_test_panics as _;

mod archive;
mod bind;
mod c_names;
mod c_paths;
mod dll_name;
mod guard;
mod import_library;
mod pico;
pub mod stable_link;
mod unwind;
mod version_resource;
mod visibility;

pub use archive::archive_defines;
pub use bind::{c_no_plt, rust_binds_now, target_c_no_plt, NO_PLT_C_FLAG};
pub use c_names::{msvc_path_map_flags, names_by_token};
pub use c_paths::{
    c_path_map_flags, cmake_flags_word, rust_path_remaps, target_c_names_by_token,
    target_c_path_map_flags,
};
pub use dll_name::{dll_file_name, ProductVersion, VERSION_PART_MAX};
pub use guard::{
    c_control_flow_guard, rust_control_flow_guard_checks, target_c_control_flow_guard,
    CONTROL_FLOW_GUARD_C_FLAG,
};
pub use import_library::{
    emit_link_without_sdk, import_library, links_without_sdk, Convention, Import, Machine,
    SystemLibrary,
};
pub use pico::{
    emit_pico_ext_library, emit_pico_library, pico_copyright, pico_core_imports,
    pico_library_version, pico_product_version, PICO_COPYRIGHT_ENV, PICO_CORE_NAME_ENV,
    PICO_DEFAULT_CORE, PICO_EXT_NAME_ENV, PICO_LINK_SCRIPTS, PICO_NAMED_SYSTEM_LIBRARIES,
    PICO_PRODUCT_VERSION_ENV, PICO_REVISION_SOURCE,
};
pub use unwind::{c_unwind_tables_dropped, no_unwind_c_flags, target_drops_c_unwind_tables};
pub use version_resource::{
    emit_version_resource, stated_u32, takes_version_resource, version_info, version_resource,
    LibraryVersion,
};
pub use visibility::{c_hides_its_symbols, target_c_hides_its_symbols, HIDDEN_C_FLAG};

/// The target operating systems whose linker takes `-Wl,-soname` — i.e. the
/// ones whose shared objects are ELF.
///
/// Anything else is a silent no-op rather than a failure. A `cdylib` crate that
/// is cross-compiled to a platform with a different shared-object format has no
/// defect to fix here, and passing `-soname` to a linker that does not know it
/// turns a supported build into a link error. Mach-O's `-install_name` is the
/// nearest equivalent and is deliberately NOT emitted: nothing in this
/// workspace builds for it, and an untested link argument is a liability rather
/// than a courtesy.
pub const SONAME_TARGET_OS: &[&str] = &[
    "android",
    "dragonfly",
    "freebsd",
    "fuchsia",
    "haiku",
    "illumos",
    "linux",
    "netbsd",
    "openbsd",
    "redox",
    "solaris",
];

/// Emit the link argument that gives this crate's `cdylib` a SONAME of
/// `lib<lib_name>.so`.
///
/// `lib_name` is the crate's LIB TARGET name (the `[lib] name` key, or the
/// package name with `-` replaced by `_` when that key is absent) — i.e. the
/// stem cargo will use for the artifact, without the `lib` prefix or the `.so`
/// suffix. Call it from the `fn main` of the crate's `build.rs`:
///
/// ```no_run
/// wz_cdylib_build::emit_soname("wz_capi_dissect");
/// ```
///
/// (The `fn main` wrapper is left out because clippy's `needless_doctest_main`
/// reds on it and rustdoc supplies one anyway — the five real callers in this
/// workspace are what show the whole file.)
///
/// `cargo:rustc-cdylib-link-arg` is used rather than `rustc-link-arg` because
/// it applies to the `cdylib` target ALONE. Three of the five callers also
/// build an `rlib`, and every one of them is compiled into Rust test binaries
/// and into the `wz` facade; a link argument that reached those would be
/// putting a shared-object name on an executable.
///
/// # Panics
///
/// If `lib_name` is empty, or contains a path separator, `"lib"`-prefix or
/// `.so` suffix that says the caller passed a FILE NAME rather than a target
/// name. A SONAME is baked into every program that links the artifact, so a
/// malformed one is worth failing the build over rather than packaging.
pub fn emit_soname(lib_name: &str) {
    assert!(!lib_name.is_empty(), "wz-cdylib-build: empty lib name");
    assert!(
        !lib_name.contains('/') && !lib_name.contains('\\'),
        "wz-cdylib-build: `{lib_name}` looks like a path; pass the lib TARGET name",
    );
    assert!(
        !lib_name.starts_with("lib") && !lib_name.ends_with(".so"),
        "wz-cdylib-build: `{lib_name}` looks like a file name; pass the lib TARGET \
         name, without the `lib` prefix and the `.so` suffix this adds",
    );

    // The caller's build.rs is the only input; without this, cargo re-runs the
    // script whenever any file in the package changes, which is the default and
    // is more than this needs.
    println!("cargo:rerun-if-changed=build.rs");

    // The TARGET os, not the host: a build script is compiled for the host, so
    // `cfg!(target_os = ..)` here would answer about the wrong machine.
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if SONAME_TARGET_OS.contains(&target_os.as_str()) {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-soname,lib{lib_name}.so");
    }
}

/// The link argument that keeps a shared library loaded past its last `dlclose`
/// (`DF_1_NODELETE`): a program that opens it again is given the same library, with what it kept.
const STAYS_LOADED_LINK_ARG: &str = "-Wl,-z,nodelete";

/// Whether `target_os`'s shared libraries are linked to stay loaded: every ELF one's
/// ([`SONAME_TARGET_OS`]). A Windows library gives back what it kept as it is unloaded.
fn stays_loaded(target_os: &str) -> bool {
    SONAME_TARGET_OS.contains(&target_os)
}

/// What the build script of a C library of wz's emits for its `cdylib`: its SONAME
/// ([`emit_soname`]) and, on an ELF target, the link argument that keeps it loaded past its last
/// `dlclose` (`-z nodelete`).
///
/// Such a library keeps memory past its sessions for the next one. An ELF image is not told
/// whether it is unloaded or its process ends, and as a process ends its other threads may still be
/// in the library, so the library cannot give that memory back then: it stays loaded, and a program
/// that opens and closes it again and again holds what one load holds. A plugin its host replaces
/// while it runs is no such library, and takes [`emit_soname`] alone.
///
/// # Panics
///
/// As [`emit_soname`] does.
pub fn emit_c_library(lib_name: &str) {
    emit_soname(lib_name);
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");
    if stays_loaded(&std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default()) {
        println!("cargo:rustc-cdylib-link-arg={STAYS_LOADED_LINK_ARG}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turned red by a target of no ELF library handed an argument its linker does not know, or by
    /// Linux or Android without it.
    #[test]
    fn an_elf_library_stays_loaded_and_no_other() {
        for elf in ["linux", "android"] {
            assert!(stays_loaded(elf), "{elf}");
        }
        for other in ["windows", "macos", "none", ""] {
            assert!(!stays_loaded(other), "{other}");
        }
    }

    /// The list is a JUDGEMENT, and the one thing a reader of a build script
    /// cannot check by running it. Pinned as a SET rather than a count: adding
    /// a platform is an edit here, and losing one silently is what this stops.
    #[test]
    fn the_elf_platforms_are_the_ones_named() {
        assert!(
            SONAME_TARGET_OS.contains(&"linux"),
            "linux is the whole point"
        );
        assert!(
            !SONAME_TARGET_OS.contains(&"macos") && !SONAME_TARGET_OS.contains(&"ios"),
            "Mach-O takes -install_name, not -soname; emitting -soname there is a link error",
        );
        assert!(
            !SONAME_TARGET_OS.contains(&"windows"),
            "PE has no SONAME; emitting one there is a link error",
        );
        let mut sorted = SONAME_TARGET_OS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            SONAME_TARGET_OS.len(),
            "the platform list has a duplicate",
        );
    }

    /// A file name where a target name belongs would produce
    /// `liblibwz_capi_c.so.so`, which links and is wrong — the failure mode
    /// worth a panic rather than a warning, because the string is copied into
    /// every consumer.
    #[test]
    fn a_file_name_is_refused_where_a_target_name_belongs() {
        for bad in ["libwz_capi_c", "wz_capi_c.so", "libwz_capi_c.so"] {
            let caught = std::panic::catch_unwind(|| emit_soname(bad));
            assert!(caught.is_err(), "`{bad}` should have been refused");
        }
        let caught = std::panic::catch_unwind(|| emit_soname("out/wz_capi_c"));
        assert!(caught.is_err(), "a path should have been refused");
        let caught = std::panic::catch_unwind(|| emit_soname(""));
        assert!(caught.is_err(), "an empty name should have been refused");
    }
}
