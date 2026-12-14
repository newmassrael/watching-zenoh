// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The directories of the build in the C a library compiles: the Rust of the library is compiled
//! with its paths remapped (`--remap-path-prefix`, in its flags or in an argument file they name, as
//! the ship rule of `scripts/lib/build_normalization.py` writes it), and its C is compiled with the
//! directories of that map as the C compiler's own, so the C's debug information, which the linker
//! copies into the library's symbols, names them by the tokens the Rust's does. The map is the Rust
//! flags' one decision; the C follows it.

/// The remaps (FROM, TO) of the rustc flags `encoded` (cargo's `CARGO_ENCODED_RUSTFLAGS`: the flags
/// joined by 0x1F), in their order: `--remap-path-prefix=FROM=TO`, the option and its value as two
/// flags, and the lines of an argument file a flag names (`@FILE`, its text as `read` reads it; one it
/// cannot read gives none), each map split at its last `=` as rustc splits it.
pub fn rust_path_remaps(
    encoded: &str,
    read: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let mut args: Vec<String> = Vec::new();
    for flag in encoded.split('\x1f').filter(|flag| !flag.is_empty()) {
        match flag.strip_prefix('@') {
            Some(file) => args.extend(read(file).unwrap_or_default().lines().map(String::from)),
            None => args.push(flag.to_string()),
        }
    }
    let mut maps = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let map = if arg == "--remap-path-prefix" {
            args.next().map(String::as_str)
        } else {
            arg.strip_prefix("--remap-path-prefix=")
        };
        if let Some((from, to)) = map.and_then(|map| map.rsplit_once('=')) {
            maps.push((from.to_string(), to.to_string()));
        }
    }
    maps
}

/// The C compiler's flags that map each directory of `maps` (the maps whose FROM `is_dir` holds a
/// directory; a file's map is the Rust compiler's alone), in their order: MSVC's `/pathmap:FROM=TO`
/// on an MSVC target (`msvc`), which `clang-cl` takes as `-ffile-prefix-map`, and
/// `-ffile-prefix-map=FROM=TO` elsewhere, the map of the file macro and of the debug information in one.
pub fn c_path_map_flags(
    maps: &[(String, String)],
    msvc: bool,
    is_dir: impl Fn(&str) -> bool,
) -> Vec<String> {
    maps.iter()
        .filter(|(from, _)| is_dir(from))
        .map(|(from, to)| {
            if msvc {
                format!("/pathmap:{from}={to}")
            } else {
                format!("-ffile-prefix-map={from}={to}")
            }
        })
        .collect()
}

/// [`c_path_map_flags`] of the target the running build script compiles for, from the rustc flags
/// cargo hands it (`CARGO_ENCODED_RUSTFLAGS`, which a build script that calls this reruns on) and
/// the target's environment (`CARGO_CFG_TARGET_ENV`).
pub fn target_c_path_map_flags() -> Vec<String> {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    c_path_map_flags(
        &rust_path_remaps(&var("CARGO_ENCODED_RUSTFLAGS"), |file| {
            std::fs::read_to_string(file).ok()
        }),
        var("CARGO_CFG_TARGET_ENV") == "msvc",
        |dir| std::path::Path::new(dir).is_dir(),
    )
}

/// `flag` as one word of the flags string CMake is handed (`CMAKE_C_FLAGS`), which it splits where
/// a word is not quoted: a flag that holds a blank, a map of a directory whose name does, quoted.
pub fn cmake_flags_word(flag: &str) -> String {
    if flag.contains(char::is_whitespace) {
        format!("\"{flag}\"")
    } else {
        flag.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(from: &str, to: &str) -> (String, String) {
        (from.to_string(), to.to_string())
    }

    /// Every spelling of the option rustc reads, and the lines of an argument file named among the
    /// flags, in order. Turned red by a reader that misses the two-flag form or the argument file,
    /// splits a map at its first `=`, or takes another option's value.
    #[test]
    fn the_remaps_are_read_from_every_spelling_and_the_argument_file() {
        let read = |file: &str| {
            (file == "/t/ship.args").then(|| {
                "--remap-path-prefix=/w/target=_target\n--remap-path-prefix=/w/a.rs=_0123456789ab\n"
                    .to_string()
            })
        };
        let encoded = "-Copt-level=3\x1f--remap-path-prefix=/w=_checkout\x1f@/t/ship.args\x1f\
                       --remap-path-prefix\x1f/s=x=_sysroot\x1f-C\x1fremap=/no=_no\x1f@/t/none";
        assert_eq!(
            rust_path_remaps(encoded, read),
            [
                pair("/w", "_checkout"),
                pair("/w/target", "_target"),
                pair("/w/a.rs", "_0123456789ab"),
                pair("/s=x", "_sysroot"),
            ]
        );
        assert!(rust_path_remaps("", read).is_empty());
        assert!(rust_path_remaps("--remap-path-prefix", read).is_empty());
    }

    /// The directories alone, in the compiler's spelling. Turned red by flags that carry a file's
    /// map, reorder the maps, or spell MSVC's map as GCC's or the reverse.
    #[test]
    fn the_c_maps_the_directories_in_its_compilers_spelling() {
        let maps = [
            pair("/w", "_checkout"),
            pair("/w/a.rs", "_0123456789ab"),
            pair("C:\\w\\target", "_target"),
        ];
        let is_dir = |path: &str| !path.ends_with(".rs");
        assert_eq!(
            c_path_map_flags(&maps, true, is_dir),
            ["/pathmap:/w=_checkout", "/pathmap:C:\\w\\target=_target"]
        );
        assert_eq!(
            c_path_map_flags(&maps, false, is_dir),
            [
                "-ffile-prefix-map=/w=_checkout",
                "-ffile-prefix-map=C:\\w\\target=_target"
            ]
        );
        assert!(c_path_map_flags(&maps, true, |_| false).is_empty());
    }

    /// Turned red by a word that quotes every flag or leaves a blank in one unquoted.
    #[test]
    fn a_cmake_word_with_a_blank_is_quoted() {
        assert_eq!(cmake_flags_word("/pathmap:C:\\w=_x"), "/pathmap:C:\\w=_x");
        assert_eq!(
            cmake_flags_word("/pathmap:C:\\a b=_x"),
            "\"/pathmap:C:\\a b=_x\""
        );
    }
}
