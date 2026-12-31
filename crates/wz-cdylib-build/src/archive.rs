// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a static library defines, read from its own index, so a build script can hold the C library
//! it just built to what it asked of it on any target, with no tool of the target.

/// The first bytes of an archive, and the length of a member's header after them.
pub(crate) const MAGIC: &[u8] = b"!<arch>\n";
pub(crate) const HEADER: usize = 60;

/// Whether an object of the static library `archive` defines the C function or object `symbol`.
///
/// The archive's first member is its index, which names every symbol its objects define and none they
/// only use. GNU `ar`, LLVM's and MSVC's `lib` write it alike, the names last and each ended by a
/// zero; Apple's has the same table of names. A name may stand behind the underscore the target's C
/// puts before it (32-bit Windows, Apple). An archive with no index defines nothing it can say.
pub fn archive_defines(archive: &[u8], symbol: &str) -> bool {
    let Some(index) = first_member(archive) else {
        return false;
    };
    index.split(|byte| *byte == 0).any(|name| {
        name.strip_prefix(b"_").unwrap_or(name) == symbol.as_bytes() || name == symbol.as_bytes()
    })
}

/// The data of the first member of `archive` when that member is the index.
fn first_member(archive: &[u8]) -> Option<&[u8]> {
    let member = archive.strip_prefix(MAGIC)?;
    let (header, data) = member.split_at_checked(HEADER)?;
    let name = header.get(..16)?;
    let is_index =
        name.starts_with(b"/ ") || name.starts_with(b"__.SYMDEF") || name.starts_with(b"#1/");
    let size: usize = core::str::from_utf8(header.get(48..58)?)
        .ok()?
        .trim()
        .parse()
        .ok()?;
    is_index.then(|| data.get(..size)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{import_library, Import, Machine};

    /// An archive of an index of `names` and one object that holds the bytes `object`.
    fn archive(names: &[&str], object: &[u8]) -> Vec<u8> {
        let mut index = u32::try_from(names.len())
            .expect("a few names")
            .to_be_bytes()
            .to_vec();
        index.extend(names.iter().flat_map(|_| [0u8; 4]));
        for name in names {
            index.extend_from_slice(name.as_bytes());
            index.push(0);
        }
        let mut out = MAGIC.to_vec();
        for (name, data) in [("/", index.as_slice()), ("aes.o/", object)] {
            out.extend_from_slice(
                format!(
                    "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                    0,
                    0,
                    0,
                    644,
                    data.len()
                )
                .as_bytes(),
            );
            out.extend_from_slice(data);
            if data.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }

    /// A function the index names is defined, by its C name or behind a target's underscore; one
    /// that is only a part of a name, or that an object merely uses, is not. Turned red by a reader of
    /// the whole file, which finds the name an object calls.
    #[test]
    fn a_library_defines_what_its_index_names() {
        let built = archive(&["aes_setkey", "_aes_crypt"], b"\0aes_hardware\0");
        assert!(archive_defines(&built, "aes_setkey"));
        assert!(archive_defines(&built, "aes_crypt"));
        assert!(archive_defines(&built, "_aes_crypt"));
        assert!(!archive_defines(&built, "aes_set"));
        assert!(
            !archive_defines(&built, "aes_hardware"),
            "used, not defined"
        );
    }

    /// The index of an MSVC library is the same form, `import_library`'s among them; a 32-bit one's
    /// names carry the underscore.
    #[test]
    fn a_windows_library_is_read_alike() {
        for machine in [Machine::X64, Machine::X86] {
            let built = import_library(machine, "some.dll", &[Import::c("strcmp")]);
            assert!(archive_defines(&built, "strcmp"), "{machine:?}");
            assert!(!archive_defines(&built, "strncmp"), "{machine:?}");
        }
    }

    /// A file that is no archive, one cut short, and one whose first member is an object define
    /// nothing, rather than end the build script that asks.
    #[test]
    fn what_has_no_index_defines_nothing() {
        let built = archive(&["aes_setkey"], b"");
        assert!(!archive_defines(b"", "aes_setkey"));
        assert!(!archive_defines(b"\x7fELF", "aes_setkey"));
        assert!(!archive_defines(&built[..70], "aes_setkey"));
        let mut unindexed = built.clone();
        unindexed[8..24].copy_from_slice(b"aes.o/          ");
        assert!(!archive_defines(&unindexed, "aes_setkey"));
    }
}
