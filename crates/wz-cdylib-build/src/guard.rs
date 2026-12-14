// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Control Flow Guard of the C a library compiles: where the library's Rust is compiled with the
//! guard's checks (`-C control-flow-guard`, which `crates/.cargo/capi-nostd.toml` gives a Windows
//! build), its C is compiled with them too, so a call through a pointer in that C is checked as the
//! Rust's is and the linker reads that C's address-taken functions from the compiler's own list
//! rather than from every symbol a relocation names. The image's guard is the Rust flags' one
//! decision; the C follows it.

/// The MSVC compiler's flag (`cl`, and `clang-cl`, which takes it as it is) that compiles C with
/// Control Flow Guard's checks and its list of the functions whose address is taken.
pub const CONTROL_FLOW_GUARD_C_FLAG: &str = "/guard:cf";

/// Whether the rustc flags `encoded` (cargo's `CARGO_ENCODED_RUSTFLAGS`: the flags joined by 0x1F)
/// compile with Control Flow Guard's checks: the last `control-flow-guard` codegen option they
/// give (`-C control-flow-guard`, `-Ccontrol-flow-guard=...`, `--codegen ...`), bare or
/// `checks` or a true value as rustc reads one. `nochecks`, which has rustc write the table and no
/// check, and a false value are no checks, and so is a list that gives none.
pub fn rust_control_flow_guard_checks(encoded: &str) -> bool {
    let mut flags = encoded.split('\x1f');
    let mut checks = false;
    while let Some(flag) = flags.next() {
        let option = match flag {
            "-C" | "--codegen" => flags.next(),
            _ => flag
                .strip_prefix("--codegen=")
                .or_else(|| flag.strip_prefix("-C")),
        };
        let Some(option) = option else { continue };
        let (name, value) = option
            .split_once('=')
            .map_or((option, None), |(name, value)| (name, Some(value)));
        if name == "control-flow-guard" {
            checks = matches!(value, None | Some("checks" | "y" | "yes" | "on" | "true"));
        }
    }
    checks
}

/// Whether the C compiled for a target of the environment `target_env` (cargo's
/// `CARGO_CFG_TARGET_ENV`) under the rustc flags `encoded` takes [`CONTROL_FLOW_GUARD_C_FLAG`]:
/// on an MSVC target whose Rust is compiled with the guard's checks.
pub fn c_control_flow_guard(target_env: &str, encoded: &str) -> bool {
    target_env == "msvc" && rust_control_flow_guard_checks(encoded)
}

/// [`c_control_flow_guard`] for the target the running build script compiles for.
pub fn target_c_control_flow_guard() -> bool {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    c_control_flow_guard(
        &var("CARGO_CFG_TARGET_ENV"),
        &var("CARGO_ENCODED_RUSTFLAGS"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every spelling cargo can hand a build script of the option, with its value, and the last one
    /// given decides. Turned red by a reader that misses the split `-C` form, reads `nochecks` or a
    /// false value as checks, or keeps the first of two.
    #[test]
    fn the_guard_is_read_from_the_last_option_of_any_spelling() {
        for on in [
            "-C\x1fcontrol-flow-guard=checks",
            "-Ccontrol-flow-guard=checks",
            "--codegen\x1fcontrol-flow-guard",
            "--codegen=control-flow-guard=yes",
            "-C\x1flinker-flavor=lld-link\x1f-C\x1fcontrol-flow-guard=on",
            "-Ccontrol-flow-guard=no\x1f-Ccontrol-flow-guard=true",
        ] {
            assert!(rust_control_flow_guard_checks(on), "{on:?}");
        }
        for off in [
            "",
            "-C\x1flinker-flavor=lld-link",
            "-Ccontrol-flow-guard=nochecks",
            "-Ccontrol-flow-guard=no",
            "-Ccontrol-flow-guard=checks\x1f-Ccontrol-flow-guard=off",
            "-C",
            "-Zsanitizer=address",
        ] {
            assert!(!rust_control_flow_guard_checks(off), "{off:?}");
        }
    }

    /// The C takes the flag on an MSVC target under the checks alone. Turned red by a decision that
    /// reads the target alone or the flags alone.
    #[test]
    fn the_c_follows_the_rust_on_an_msvc_target_alone() {
        let on = "-C\x1fcontrol-flow-guard=checks";
        assert!(c_control_flow_guard("msvc", on));
        assert!(!c_control_flow_guard("gnu", on));
        assert!(!c_control_flow_guard("", on));
        assert!(!c_control_flow_guard("msvc", ""));
        assert_eq!(CONTROL_FLOW_GUARD_C_FLAG, "/guard:cf");
    }
}
