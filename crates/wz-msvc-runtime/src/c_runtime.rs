// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

// Which C runtime a library that links this crate takes: decided by the build script (`build.rs`,
// which includes this file) from the target and the sanitizers the build is under, and read by the
// tests. Plain comments: a file the build script includes carries no inner documentation.

/// The configuration the build script sets where the library takes the toolset's C runtime: this
/// crate then defines none of its labels (`symbols`), as that runtime defines each of them.
pub const TOOLSET_C_RUNTIME_CFG: &str = "toolset_c_runtime";

/// The toolset's C runtime as a DLL built with `/MD` links it, each by the name cargo hands the
/// linker: the static part, which holds the DLL's entry that starts the runtime, runs the image's
/// initializers and at the detach what they registered to run at the exit (`msvcrt`); the
/// compiler's runtime and the UCRT, whose DLLs that part calls (`vcruntime`, `ucrt`); and the
/// system's `kernel32`, which that part calls through its import library, where the library's own
/// system calls name their DLLs and no import library (`raw-dylib`). The link of the library under
/// AddressSanitizer that named none of them left that part's calls of the other three unresolved.
pub const TOOLSET_C_RUNTIME_LIBRARIES: &[&str] = &["msvcrt", "vcruntime", "ucrt", "kernel32"];

/// Whether a library built for a target of the environment `target_env` under the sanitizers
/// `sanitize` (cargo's `CARGO_CFG_SANITIZE`: their names joined by commas, empty under none)
/// takes the toolset's C runtime in this crate's place: on an MSVC target under a sanitizer. The
/// sanitizer's runtime there is the toolset's, built over that C runtime: its libraries bring the
/// runtime's static part onto the link, and its constructor registers what runs at the exit in a
/// table that only that runtime's entry sets up and runs. A build under no sanitizer, the release,
/// keeps this crate's.
pub fn links_toolset_c_runtime(target_env: &str, sanitize: &str) -> bool {
    target_env == "msvc" && sanitize.split(',').any(|name| !name.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An MSVC build under a sanitizer takes the toolset's C runtime; a build under none, or for
    /// another target, keeps this crate's. Turned red by a decision that reads the target alone,
    /// the sanitizers alone, or an empty list as a sanitizer.
    #[test]
    fn the_toolset_runtime_is_taken_on_msvc_under_a_sanitizer_alone() {
        assert!(links_toolset_c_runtime("msvc", "address"));
        assert!(links_toolset_c_runtime("msvc", "address,leak"));
        assert!(
            !links_toolset_c_runtime("msvc", ""),
            "no sanitizer: the release"
        );
        assert!(!links_toolset_c_runtime("msvc", " "), "no sanitizer named");
        assert!(
            !links_toolset_c_runtime("gnu", "address"),
            "a POSIX target's sanitizer"
        );
        assert!(
            !links_toolset_c_runtime("", "address"),
            "a target of no environment"
        );
    }

    /// The libraries are names cargo hands the linker as they are (`rustc-link-lib`), the part
    /// that holds the DLL's entry among them, and the configuration is a name the compiler takes.
    /// Turned red by a name with its extension or a path, or a list without the static part.
    #[test]
    fn the_toolset_runtime_is_named_by_bare_names_with_its_entry() {
        assert!(TOOLSET_C_RUNTIME_LIBRARIES.contains(&"msvcrt"));
        for name in TOOLSET_C_RUNTIME_LIBRARIES {
            assert!(
                !name.is_empty() && !name.contains(['.', '/', '\\']),
                "{name}"
            );
        }
        assert!(TOOLSET_C_RUNTIME_CFG
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_'));
    }
}
