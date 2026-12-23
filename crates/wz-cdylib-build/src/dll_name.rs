// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The file name a Windows DLL of a C library takes, from the version it is named by: the
//! product's, `major.minor.patch`, which the package that carries the library gives, or, where it
//! gives none, the ABI's. The Windows package script (`scripts/lib/pico_windows_package.py`,
//! `dll_file`) names the file it links and packages by the same rule, and holds the DLL's
//! `OriginalFilename` to the name it is packaged under.

use std::fmt;

/// The largest number one part of a version may be: the fixed part of a version resource states
/// each in 16 bits.
pub const VERSION_PART_MAX: u32 = 0xFFFF;

/// A version a DLL is named and versioned by, `major.minor.patch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductVersion {
    /// The major; 0 while the library is before its 1.0.
    pub major: u32,
    /// The minor.
    pub minor: u32,
    /// The patch.
    pub patch: u32,
}

impl ProductVersion {
    /// The version `text` states, `major.minor.patch`: three decimal numbers, each without a
    /// leading zero and at most [`VERSION_PART_MAX`]. `None` for any other text, a pre-release or
    /// build suffix among them, which a version resource has no place for.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            if !digits || (part.len() > 1 && part.starts_with('0')) {
                return None;
            }
            part.parse::<u32>()
                .ok()
                .filter(|value| *value <= VERSION_PART_MAX)
        });
        let version = Self {
            major: parts.next()??,
            minor: parts.next()??,
            patch: parts.next()??,
        };
        parts.next().is_none().then_some(version)
    }

    /// The part of the DLL's file name the version gives: the major from 1.0 on, and `0_<minor>`
    /// before it, since before 1.0 every minor may break the one before and so must be a file of
    /// its own. It holds no `.`: `LoadLibrary` reads what follows a name's last dot as its
    /// extension and appends `.dll` only to a name that has none.
    pub fn file_tag(&self) -> String {
        if self.major == 0 {
            format!("0_{}", self.minor)
        } else {
            self.major.to_string()
        }
    }
}

impl fmt::Display for ProductVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The file name the DLL of `library` is packaged under when named by `version`:
/// `<library>-<tag>.dll` ([`ProductVersion::file_tag`]).
pub fn dll_file_name(library: &str, version: &ProductVersion) -> String {
    format!("{library}-{}.dll", version.file_tag())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(text: &str) -> String {
        dll_file_name(
            "x",
            &ProductVersion::parse(text).expect("a product version"),
        )
    }

    /// Before 1.0 the minor names the file, from 1.0 on the major alone. Turned red by a rule that
    /// names a 0.x library by its major, or a 1.x one by its minor.
    #[test]
    fn the_file_is_named_by_the_minor_before_one_and_the_major_after() {
        assert_eq!(named("0.1.0"), "x-0_1.dll");
        assert_eq!(named("0.2.3"), "x-0_2.dll");
        assert_eq!(named("0.10.0"), "x-0_10.dll");
        assert_eq!(named("1.0.0"), "x-1.dll");
        assert_eq!(named("1.2.3"), "x-1.dll");
        assert_eq!(named("2.0.7"), "x-2.dll");
    }

    /// The name's one dot is its extension's, so a program that loads it by its stem gets this
    /// file. Turned red by a tag written with a dot (`x-0.1.dll`).
    #[test]
    fn the_name_holds_no_dot_but_its_extension() {
        for text in [
            "0.0.0",
            "0.1.0",
            "0.2.3",
            "0.65535.1",
            "1.0.0",
            "1.2.3",
            "65535.0.0",
        ] {
            let name = named(text);
            assert_eq!(name.matches('.').count(), 1, "{name}");
            assert!(name.ends_with(".dll"), "{name}");
        }
    }

    #[test]
    fn a_version_reads_back_as_it_was_written() {
        let version = ProductVersion::parse("0.12.3").expect("a product version");
        assert_eq!(
            version,
            ProductVersion {
                major: 0,
                minor: 12,
                patch: 3
            }
        );
        assert_eq!(version.to_string(), "0.12.3");
        assert_eq!(
            ProductVersion::parse("65535.65535.65535").map(|v| v.to_string()),
            Some("65535.65535.65535".to_owned())
        );
    }

    /// Turned red by a reader that takes a version of two or four parts, a suffix, a sign, a
    /// leading zero or a part a version resource cannot state.
    #[test]
    fn a_text_that_is_no_product_version_is_refused() {
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.",
            ".1.2",
            "1..2",
            "01.2.3",
            "1.02.3",
            "1.2.03",
            "1.2.3-rc1",
            "1.2.3+b",
            "v1.2.3",
            "-1.2.3",
            "+1.2.3",
            " 1.2.3",
            "1.2.3 ",
            "a.b.c",
            "65536.0.0",
            "0.65536.0",
            "0.0.65536",
            "4294967296.0.0",
            "\u{661}.0.0",
        ] {
            assert_eq!(
                ProductVersion::parse(bad),
                None,
                "{bad:?} should be refused"
            );
        }
    }
}
