// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How the C a library compiles calls an import: where the library is bound when it is loaded
//! (`-z now`, which `crates/.cargo/capi-bind-now.toml` gives a shared library on x86-64 Linux), its C
//! calls through the global offset table as its Rust does, so no import has a stub and a second
//! address beside its first. The binding is the Rust flags' one decision; the C follows it.

/// The C compiler's flag (GCC and Clang) that calls an import by its address in the global offset
/// table.
pub const NO_PLT_C_FLAG: &str = "-fno-plt";

/// The linker argument that binds every import of a library when it is loaded.
const BIND_NOW_LINK: &str = "link-arg=-Wl,-z,now";

/// Whether the rustc flags `encoded` (cargo's `CARGO_ENCODED_RUSTFLAGS`: the flags joined by 0x1F)
/// hand the linker `-z now`, by `-C link-arg=...` or `-Clink-arg=...`.
pub fn rust_binds_now(encoded: &str) -> bool {
    let mut flags = encoded.split('\x1f');
    while let Some(flag) = flags.next() {
        let option = match flag {
            "-C" | "--codegen" => flags.next(),
            _ => flag
                .strip_prefix("--codegen=")
                .or_else(|| flag.strip_prefix("-C")),
        };
        if option == Some(BIND_NOW_LINK) {
            return true;
        }
    }
    false
}

/// Whether the C compiled for a target of the architecture `arch` and the system `os` (cargo's
/// `CARGO_CFG_TARGET_ARCH` and `CARGO_CFG_TARGET_OS`) under the rustc flags `encoded` takes
/// [`NO_PLT_C_FLAG`]: on x86-64 Linux, whose linker makes a call to the library's own function
/// direct again, in a library bound when it is loaded.
pub fn c_no_plt(arch: &str, os: &str, encoded: &str) -> bool {
    arch == "x86_64" && os == "linux" && rust_binds_now(encoded)
}

/// [`c_no_plt`] for the target the running build script compiles for.
pub fn target_c_no_plt() -> bool {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    c_no_plt(
        &var("CARGO_CFG_TARGET_ARCH"),
        &var("CARGO_CFG_TARGET_OS"),
        &var("CARGO_ENCODED_RUSTFLAGS"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every spelling cargo can hand a build script of the argument is read, and no other linker
    /// argument is taken for it. Turned red by a reader that misses the split `-C` form or takes
    /// any `-z` option.
    #[test]
    fn binding_at_load_is_read_from_any_spelling_of_the_link_argument() {
        for on in [
            "-C\x1flink-arg=-Wl,-z,now",
            "-Clink-arg=-Wl,-z,now",
            "--codegen\x1flink-arg=-Wl,-z,now",
            "-C\x1fpanic=abort\x1f-C\x1flink-arg=-Wl,-z,now",
        ] {
            assert!(rust_binds_now(on), "{on:?}");
        }
        for off in [
            "",
            "-C\x1fpanic=abort",
            "-C\x1flink-arg=-Wl,-z,pack-relative-relocs",
            "link-arg=-Wl,-z,now",
        ] {
            assert!(!rust_binds_now(off), "{off:?}");
        }
    }

    /// The configuration that binds a library at load hands the argument read here. Turned red by a
    /// configuration that spells it otherwise, which would leave the C as it was and say nothing.
    #[test]
    fn the_configuration_hands_the_argument_the_c_follows() {
        let config = include_str!("../../.cargo/capi-bind-now.toml");
        let flags: Vec<&str> = config
            .lines()
            .filter(|line| line.starts_with("rustflags"))
            .collect();
        assert_eq!(
            flags,
            [format!("rustflags = [\"-C\", \"{BIND_NOW_LINK}\"]")]
        );
    }

    /// C calls through the table only on x86-64 Linux and only in a library bound at load.
    #[test]
    fn c_calls_through_the_table_only_where_the_linker_makes_its_own_calls_direct() {
        let bound = "-Clink-arg=-Wl,-z,now";
        assert!(c_no_plt("x86_64", "linux", bound));
        assert!(!c_no_plt("x86_64", "linux", ""));
        assert!(!c_no_plt("aarch64", "linux", bound));
        assert!(!c_no_plt("x86_64", "windows", bound));
    }
}
