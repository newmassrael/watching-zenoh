// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The directories of the build in the C a library compiles: the Rust of the library is compiled
//! with its paths remapped (`--remap-path-prefix`, in its flags or in an argument file they name, as
//! the packaging rule of `scripts/lib/build_normalization.py` writes it), and its C is mapped by the
//! directories of that map, so the C's debug information, which the linker copies into the library's
//! symbols, names them by the tokens the Rust's does. The map is the Rust flags' one decision; the C
//! follows it by the C compiler's own options ([`target_c_path_map_flags`]), and what MSVC's librarian,
//! which has none, writes is named after it ([`crate::names_by_token`]).

use std::path::{Path, PathBuf};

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

/// The C compiler's flags that map each directory of `maps`, in their order:
/// `-ffile-prefix-map=FROM=TO`, the map of the file macro and of the debug information in one.
pub fn c_path_map_flags(maps: &[(String, String)]) -> Vec<String> {
    maps.iter()
        .map(|(from, to)| format!("-ffile-prefix-map={from}={to}"))
        .collect()
}

/// The maps of directories of the rustc flags cargo hands the running build script
/// (`CARGO_ENCODED_RUSTFLAGS`); a file's map is the Rust compiler's alone.
fn target_directory_maps() -> Vec<(String, String)> {
    let flags = std::env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
    let mut maps = rust_path_remaps(&flags, |file| std::fs::read_to_string(file).ok());
    maps.retain(|(from, _)| Path::new(from).is_dir());
    maps
}

fn target_is_msvc() -> bool {
    std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
}

/// The flags that map the directories for the C compiler of the target the running build script compiles
/// for ([`c_path_map_flags`], and [`crate::msvc_path_map_flags`] for an MSVC target), which reruns on
/// the flags it reads (`CARGO_ENCODED_RUSTFLAGS`). `trees` are the source trees the C is compiled from,
/// absolute, the directory its compiler runs in among them.
pub fn target_c_path_map_flags(trees: &[&Path]) -> Vec<String> {
    let maps = target_directory_maps();
    if target_is_msvc() {
        let trees: Vec<&str> = trees.iter().filter_map(|tree| tree.to_str()).collect();
        crate::msvc_path_map_flags(&maps, &trees)
    } else {
        c_path_map_flags(&maps)
    }
}

/// Holds the static libraries `archives` the running build script has MSVC compile, before the
/// library's link reads them, to name no directory of the build, the names of their members named by
/// token ([`crate::names_by_token`]). On another target, or where the Rust is mapped by nothing, they
/// are not opened. A library that names one still, or cannot be read, stops the build.
pub fn target_c_names_by_token(archives: &[PathBuf]) {
    let maps = target_directory_maps();
    if !target_is_msvc() || maps.is_empty() {
        return;
    }
    for path in archives {
        let named = std::fs::read(path)
            .map_err(|err| err.to_string())
            .and_then(|mut library| {
                crate::names_by_token(&mut library, &maps)?;
                std::fs::write(path, library).map_err(|err| err.to_string())
            });
        if let Err(why) = named {
            panic!("{}: {why}", path.display());
        }
    }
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

    /// Turned red by flags that reorder the maps: the compiler takes the last that holds a path.
    #[test]
    fn the_c_maps_the_directories_in_their_order() {
        let maps = [pair("/w", "_checkout"), pair("/w/target", "_target")];
        assert_eq!(
            c_path_map_flags(&maps),
            [
                "-ffile-prefix-map=/w=_checkout",
                "-ffile-prefix-map=/w/target=_target"
            ]
        );
    }

    /// Turned red by a word that quotes every flag or leaves a blank in one unquoted.
    #[test]
    fn a_cmake_word_with_a_blank_is_quoted() {
        let flag = |from: &str| format!("-ffile-prefix-map={from}=_x");
        assert_eq!(cmake_flags_word(&flag("/w")), flag("/w"));
        assert_eq!(
            cmake_flags_word(&flag("/a b")),
            "\"-ffile-prefix-map=/a b=_x\""
        );
    }
}
