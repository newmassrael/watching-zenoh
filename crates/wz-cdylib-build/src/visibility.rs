// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the C a library compiles lets others name. No program calls it, only the library's own Rust
//! and C, so its functions are hidden: a shared library then holds no entry of its global offset
//! table for a function of its own, which the loader would write, and calls it directly, whatever
//! the link of the library keeps as an export.

/// The C compiler's flag (GCC and Clang) that hides every function and object the C defines.
pub const HIDDEN_C_FLAG: &str = "-fvisibility=hidden";

/// Whether the C compiled for a target of the family `family` (cargo's
/// `CARGO_CFG_TARGET_FAMILY`, names joined by commas) takes [`HIDDEN_C_FLAG`]: a Unix, whose
/// shared libraries export every function that is not hidden. A DLL exports what it lists, and an
/// image without a system has no loader.
pub fn c_hides_its_symbols(family: &str) -> bool {
    family.split(',').any(|name| name == "unix")
}

/// [`c_hides_its_symbols`] for the target the running build script compiles for.
pub fn target_c_hides_its_symbols() -> bool {
    c_hides_its_symbols(&std::env::var("CARGO_CFG_TARGET_FAMILY").unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The C is hidden on a Unix, alone or beside another family, and nowhere else. Turned red by a
    /// family read whole, and by the flag handed to a compiler of a DLL or of an image.
    #[test]
    fn the_c_is_hidden_on_a_unix_alone() {
        assert!(c_hides_its_symbols("unix"));
        assert!(c_hides_its_symbols("wasm,unix"));
        for other in ["windows", "wasm", "", "unixlike"] {
            assert!(!c_hides_its_symbols(other), "{other:?}");
        }
    }
}
