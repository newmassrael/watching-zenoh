// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The build script of a pico C library. wz's own (`wz-capi-pico-lib`) and a repository's that pins
//! wz and builds its own library over `wz-capi-pico` under its own name both call
//! [`emit_pico_library`] and nothing else, so what links the library has one definition.

use crate::{Import, SystemLibrary};

/// The system libraries a crate of the library's graph names by `#[link(name = ...)]` rather than
/// importing by DLL name, with what the graph calls of each: `getrandom` 0.2 (a dependency of the
/// SCE runtime, whose session id draws from it in a build with `std`, and of the ABI crate's tokio
/// engine) names `bcrypt` for `BCryptGenRandom` and `advapi32` for `SystemFunction036`
/// (`RtlGenRandom`) in its Windows source (`src/windows.rs`). The compiler hands the linker each
/// library a crate of the graph names, called or not, so both are written; a DLL imports a function
/// of one only where its code calls it, and the library's own entropy calls the process's generator
/// (`ProcessPrng`) by DLL name, so the cooperative library imports neither `bcrypt.dll` nor
/// these functions.
/// Every other system call of the graph names its DLL itself (`windows-sys`, `raw-dylib`), and the
/// package's check of the DLL's imports (`scripts/lib/pico_windows_package.py`) refuses a DLL this
/// list and those do not account for.
pub const PICO_NAMED_SYSTEM_LIBRARIES: &[SystemLibrary] = &[
    SystemLibrary {
        name: "bcrypt",
        dll: "bcrypt.dll",
        functions: &[Import {
            name: "BCryptGenRandom",
            stack_bytes: 16,
        }],
    },
    SystemLibrary {
        name: "advapi32",
        dll: "advapi32.dll",
        functions: &[Import {
            name: "SystemFunction036",
            stack_bytes: 8,
        }],
    },
];

/// The linker scripts a link of the library may read (`crates/.cargo/capi-discard-unwind-tables.toml`,
/// `crates/.cargo/capi-run-text.toml`), by their path in the checkout this crate is compiled from,
/// which holds the ABI crate they link: the compiler hands a script to the linker by its path and
/// cargo tracks no file it did not compile, so a script written again, a new run-text list, would
/// leave the library linked by the old one.
pub const PICO_LINK_SCRIPTS: &[&str] = &[
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../wz-capi-pico/link/discard-unwind-tables.ld"
    ),
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../wz-capi-pico/link/run-text.ld"
    ),
];

/// What the build script of a pico C library emits: the SONAME of `lib<lib_name>.so`
/// ([`crate::emit_soname`], `lib_name` the crate's library target name), on an MSVC target linked
/// by the toolchain's own linker the import libraries of [`PICO_NAMED_SYSTEM_LIBRARIES`]
/// ([`crate::emit_link_without_sdk`]), and a link again when a script of [`PICO_LINK_SCRIPTS`]
/// changes.
///
/// # Panics
///
/// As [`crate::emit_soname`] and [`crate::emit_link_without_sdk`] do.
pub fn emit_pico_library(lib_name: &str) {
    crate::emit_soname(lib_name);
    crate::emit_link_without_sdk(PICO_NAMED_SYSTEM_LIBRARIES);
    for script in PICO_LINK_SCRIPTS {
        println!("cargo:rerun-if-changed={script}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A script named by a path that is not there would be no input cargo watches, and the
    /// configuration that names it would stop the link; a script the ABI crate keeps beside them
    /// that the list leaves out would link the library by a copy cargo never sees change.
    #[test]
    fn the_link_scripts_are_the_abi_crates_scripts() {
        use std::path::Path;
        let link = Path::new(env!("CARGO_MANIFEST_DIR")).join("../wz-capi-pico/link");
        let mut kept: Vec<std::ffi::OsString> = std::fs::read_dir(&link)
            .expect("the ABI crate keeps its linker scripts")
            .map(|entry| entry.expect("a readable entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "ld"))
            .filter_map(|path| path.file_name().map(ToOwned::to_owned))
            .collect();
        let mut listed = Vec::new();
        for script in PICO_LINK_SCRIPTS {
            let path = Path::new(script);
            assert!(path.is_file(), "{script} is not a file");
            assert_eq!(
                path.parent().and_then(|dir| dir.canonicalize().ok()),
                link.canonicalize().ok(),
                "{script} is not in the ABI crate's link directory"
            );
            listed.extend(path.file_name().map(ToOwned::to_owned));
        }
        kept.sort();
        listed.sort();
        assert_eq!(listed, kept);
    }

    #[test]
    fn the_named_system_libraries_are_the_graphs_two() {
        let named: Vec<(&str, &str)> = PICO_NAMED_SYSTEM_LIBRARIES
            .iter()
            .map(|library| (library.name, library.dll))
            .collect();
        assert_eq!(
            named,
            [("bcrypt", "bcrypt.dll"), ("advapi32", "advapi32.dll")]
        );
        assert!(PICO_NAMED_SYSTEM_LIBRARIES
            .iter()
            .all(|library| library.functions.len() == 1));
    }

    #[test]
    fn a_file_name_is_refused_as_the_library_name() {
        let caught = std::panic::catch_unwind(|| emit_pico_library("libwz_capi_pico.so"));
        assert!(caught.is_err(), "a file name should have been refused");
    }
}
