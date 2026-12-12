// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The unwind tables of the C a library compiles: a library that never unwinds needs none, and
//! GCC and Clang give every function asynchronous ones by default on the hosts the Rust side
//! drops its own for, so a C library linked into it carried tables nothing reads.

/// The flags, one per line of the crate's `no-unwind.cflags`, which
/// `scripts/lib/capi_library_build.py` reads as well.
const NO_UNWIND_CFLAGS: &str = include_str!("../no-unwind.cflags");

/// The C compiler's flags that build a function with no unwind table.
pub fn no_unwind_c_flags() -> impl Iterator<Item = &'static str> {
    NO_UNWIND_CFLAGS
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// Whether the C compiled for a target is built with [`no_unwind_c_flags`]: where nothing unwinds
/// (`panic` is the target's `CARGO_CFG_PANIC`) on a POSIX host (`unix`, whether
/// `CARGO_CFG_UNIX` is set), the hosts `crates/.cargo/capi-nostd.toml` drops Rust's tables on. A
/// Windows build keeps them: the system's own exception handling reads them.
pub fn c_unwind_tables_dropped(panic: Option<&str>, unix: bool) -> bool {
    unix && panic == Some("abort")
}

/// [`c_unwind_tables_dropped`] for the target the running build script compiles for.
pub fn target_drops_c_unwind_tables() -> bool {
    let panic = std::env::var("CARGO_CFG_PANIC").ok();
    c_unwind_tables_dropped(
        panic.as_deref(),
        std::env::var_os("CARGO_CFG_UNIX").is_some(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_no_unwind_flags_are_the_two_the_file_names() {
        assert_eq!(
            no_unwind_c_flags().collect::<Vec<_>>(),
            ["-fno-asynchronous-unwind-tables", "-fno-unwind-tables"]
        );
    }

    #[test]
    fn c_tables_are_dropped_only_where_nothing_unwinds_on_a_posix_host() {
        assert!(c_unwind_tables_dropped(Some("abort"), true));
        assert!(!c_unwind_tables_dropped(Some("unwind"), true));
        assert!(!c_unwind_tables_dropped(Some("abort"), false));
        assert!(!c_unwind_tables_dropped(None, true));
    }
}
