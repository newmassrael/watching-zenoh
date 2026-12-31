// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The directories of the build in the libraries MSVC compiles, named by their tokens or refused.
//!
//! The linker copies into the PDB the path of each object, source and header the C's debug information
//! names and the path of each member of a library, and the PDB's digest is the DLL's identity, so a
//! library that names a directory of the build is another DLL in another directory.
//!
//! What `cl` writes it maps itself ([`msvc_path_map_flags`]). `lib` maps nothing: it names a member by the
//! path it was given, so those names are named again here, in the library it wrote, which keeps its
//! length. The rest of the library is held to name no directory of the build ([`names_by_token`]).
//!
//! A `cl` that knows neither option says so (warning D9002) and compiles, and its objects name the
//! build's directories, so its library is refused and the build stops: a DLL that depends on where it
//! was built is not made in silence. So is one whose debug information is kept apart in a program
//! database (`/Zi`): its objects name the database by the mapped path, where the linker finds none.

use std::ops::Range;

use crate::archive::{HEADER, MAGIC};
use crate::stable_link::Host;

/// The sizes of a COFF object's header and of a section's.
const OBJECT_HEADER: usize = 20;
const SECTION_HEADER: usize = 40;
/// The record a `.debug$T` section starts with, after its signature, where the types are in a program
/// database.
const LF_TYPESERVER2: usize = 0x1515;

/// The absolute directories of `maps` (FROM, TO), as `cl` is given a path, less a drive's root, which is
/// no directory of a build.
fn directories(maps: &[(String, String)]) -> Vec<(&str, &str)> {
    maps.iter()
        .filter_map(|(from, to)| {
            let from = from.strip_prefix(r"\\?\").unwrap_or(from);
            let from = from.trim_end_matches(['/', '\\']);
            (Host::Windows.is_absolute(from) && from.len() > 3).then_some((from, to.as_str()))
        })
        .collect()
}

/// What `inner` adds to `outer`, when it lies under it: from the separator on.
fn under<'a>(inner: &'a str, outer: &str) -> Option<&'a str> {
    Host::Windows
        .under(inner, outer)
        .filter(|rest| !rest.is_empty())
}

/// The options that have MSVC's `cl` name each directory of `maps` (FROM, TO) by its TO in all it records:
/// `/pathmap:FROM=TO` for each, and `/experimental:deterministic` before them, without which `cl` takes none
/// of them (warning D9007). None where there is no directory to map.
///
/// Which map `cl` takes for a path two of them hold is written nowhere, so a directory inside another
/// is given on both sides of it: the innermost is the first that holds the path and the last.
pub fn msvc_path_map_flags(maps: &[(String, String)]) -> Vec<String> {
    let mut directories = directories(maps);
    if directories.is_empty() {
        return Vec::new();
    }
    directories.sort_by_key(|(from, _)| core::cmp::Reverse(from.len()));
    let inner = |from: &str| {
        directories
            .iter()
            .any(|(outer, _)| under(from, outer).is_some())
    };
    let again = directories.iter().rev().filter(|(from, _)| inner(from));
    core::iter::once("/experimental:deterministic".to_string())
        .chain(
            directories
                .iter()
                .chain(again)
                .map(|(from, to)| format!("/pathmap:{from}={to}")),
        )
        .collect()
}

/// Names every directory of `maps` (FROM, TO) the names of the members of the static library `archive` of
/// an MSVC build hold by its TO, the last map of a path deciding as rustc's does. A library that is no
/// archive, one that names one of the directories anywhere else, by itself or as what the token of a
/// directory around it leaves of it, and one whose debug information is kept apart are refused.
pub fn names_by_token(archive: &mut [u8], maps: &[(String, String)]) -> Result<(), String> {
    let maps = Maps::of(maps);
    for (names, place) in members(archive)? {
        if names {
            strings_by_token(&mut archive[place], &maps)?;
        } else if debug_information_apart(&archive[place])? {
            return Err(
                "its debug information is in a program database, which its objects name by a \
                 mapped path the linker finds no file at: compile it into the objects (/Z7)"
                    .into(),
            );
        }
    }
    let named = |at: &usize| {
        maps.at(&archive[*at..]).is_some()
            || maps.left.iter().any(|left| starts(&archive[*at..], left))
    };
    match (0..archive.len()).find(named) {
        Some(at) => {
            let end = archive[at..]
                .iter()
                .take(200)
                .take_while(|b| **b >= b' ')
                .count();
            Err(format!(
                "it names a directory of the build still, so its compiler did not take \
                 /experimental:deterministic and /pathmap for each of them: {}",
                String::from_utf8_lossy(&archive[at..at + end])
            ))
        }
        None => Ok(()),
    }
}

/// Whether `text` starts with the directory `from`, in any case and by either separator, whole.
fn starts(text: &[u8], from: &[u8]) -> bool {
    let same = |a: u8, b: u8| {
        a.eq_ignore_ascii_case(&b) || (matches!(a, b'/' | b'\\') && matches!(b, b'/' | b'\\'))
    };
    let ends = matches!(
        text.get(from.len()),
        None | Some(0..=0x1F | b'/' | b'\\' | b'"')
    );
    ends && text
        .get(..from.len())
        .is_some_and(|head| head.iter().zip(from).all(|(a, b)| same(*a, *b)))
}

struct Maps<'a> {
    /// The directories to name and their tokens, the one that decides first.
    tokens: Vec<(&'a [u8], &'a [u8])>,
    /// What a directory inside another reads as where the outer's token was taken for it, which still
    /// names it.
    left: Vec<Vec<u8>>,
}

impl<'a> Maps<'a> {
    fn of(maps: &'a [(String, String)]) -> Self {
        let directories = directories(maps);
        let left = directories.iter().flat_map(|(outer, token)| {
            directories
                .iter()
                .filter_map(move |(inner, _)| under(inner, outer))
                .map(move |rest| format!("{token}{rest}").into_bytes())
        });
        Maps {
            left: left.collect(),
            tokens: directories
                .iter()
                .rev()
                .map(|(from, to)| (from.as_bytes(), to.as_bytes()))
                .collect(),
        }
    }

    /// The length of the directory `text` starts with, and its token.
    fn at(&self, text: &[u8]) -> Option<(usize, &'a [u8])> {
        self.tokens
            .iter()
            .find(|(from, _)| starts(text, from))
            .map(|(from, to)| (from.len(), *to))
    }

    /// `text` with each directory in it named by its token; None where it names none.
    fn named(&self, text: &[u8]) -> Option<Vec<u8>> {
        let (mut out, mut at, mut any) = (Vec::with_capacity(text.len()), 0, false);
        while at < text.len() {
            if let Some((length, token)) = self.at(&text[at..]) {
                out.extend_from_slice(token);
                at += length;
                any = true;
            } else {
                out.push(text[at]);
                at += 1;
            }
        }
        any.then_some(out)
    }
}

fn u16_at(data: &[u8], at: usize) -> Result<usize, String> {
    let bytes = data.get(at..at + 2).ok_or("it is cut short")?;
    Ok(usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
}

fn u32_at(data: &[u8], at: usize) -> Result<usize, String> {
    let bytes = data.get(at..at + 4).ok_or("it is cut short")?;
    usize::try_from(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        .map_err(|err| err.to_string())
}

/// The places of an archive's long names (true) and of its objects (false), its indexes left out.
fn members(archive: &[u8]) -> Result<Vec<(bool, Range<usize>)>, String> {
    if !archive.starts_with(MAGIC) {
        return Err("it is no archive".into());
    }
    let (mut at, mut out) = (MAGIC.len(), Vec::new());
    while at < archive.len() {
        let header = archive
            .get(at..at + HEADER)
            .ok_or("a member is cut short")?;
        let size: usize = std::str::from_utf8(&header[48..58])
            .ok()
            .and_then(|size| size.trim().parse().ok())
            .ok_or("a member states no size")?;
        let place = at + HEADER..at + HEADER + size;
        if place.end > archive.len() {
            return Err("a member is cut short".into());
        }
        at = place.end + size % 2;
        if header.starts_with(b"// ") {
            out.push((true, place));
        } else if !header.starts_with(b"/ ") {
            out.push((false, place));
        }
    }
    Ok(out)
}

/// The strings of `table`, each ended by a zero, named by their tokens where they stand: what refers to
/// one holds its offset.
fn strings_by_token(table: &mut [u8], maps: &Maps<'_>) -> Result<(), String> {
    for text in table.split_mut(|byte| *byte == 0) {
        if let Some(named) = maps.named(text) {
            if named.len() > text.len() {
                return Err("a token is longer than the directory it stands for".into());
            }
            text.fill(0);
            text[..named.len()].copy_from_slice(&named);
        }
    }
    Ok(())
}

/// Whether the types of the object `object` are in a program database it names. An import's stub, and an
/// object of a form without COFF's plain header, has no such section to read.
fn debug_information_apart(object: &[u8]) -> Result<bool, String> {
    if u32_at(object, 0)? == 0xFFFF_0000 {
        return Ok(false);
    }
    let sections = OBJECT_HEADER + u16_at(object, 16)?;
    for section in 0..u16_at(object, 2)? {
        let header = sections + section * SECTION_HEADER;
        let name = object.get(header..header + 8).ok_or("it is cut short")?;
        if name == b".debug$T" && u32_at(object, header + 16)? > 0 {
            // The signature, then the first record: its length and what it is.
            let first = u32_at(object, header + 20)? + 4;
            if u16_at(object, first + 2)? == LF_TYPESERVER2 {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maps(checkout: &str) -> Vec<(String, String)> {
        [
            (checkout.to_string(), "_checkout"),
            (format!("{checkout}\\target"), "_target"),
            (r"\\?\D:\cargo\".to_string(), "_cargo-home"),
            ("C:\\".to_string(), "_drive"),
            ("src".to_string(), "_relative"),
        ]
        .map(|(from, to)| (from, to.to_string()))
        .to_vec()
    }

    /// An object of one section of types whose first record is `kind`, and `text` in another part of it.
    fn object(kind: usize, text: &str) -> Vec<u8> {
        let number = |value: usize| u32::try_from(value).expect("small").to_le_bytes();
        let mut types = number(4).to_vec();
        types.extend_from_slice(&[6, 0]);
        types.extend_from_slice(&number(kind)[..2]);
        types.extend_from_slice(b"type");
        let mut out = vec![0x64, 0x86, 1, 0];
        out.resize(OBJECT_HEADER, 0);
        out.extend_from_slice(b".debug$T");
        out.resize(OBJECT_HEADER + 16, 0);
        out.extend_from_slice(&number(types.len()));
        out.extend_from_slice(&number(OBJECT_HEADER + SECTION_HEADER));
        out.resize(OBJECT_HEADER + SECTION_HEADER, 0);
        out.extend(types);
        out.extend_from_slice(text.as_bytes());
        out.push(0);
        out
    }

    fn archive(members: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        for (name, data) in members {
            out.extend_from_slice(format!("{name:<48}{:<10}`\n", data.len()).as_bytes());
            out.extend_from_slice(data);
            out.resize(out.len().next_multiple_of(2), b'\n');
        }
        out
    }

    /// The library `lib` makes of an object whose compiler mapped its paths, given by its path in
    /// `checkout`\target\out, beside an import's stub.
    fn library(checkout: &str) -> Vec<u8> {
        let long = format!("{checkout}\\target\\out\\a.obj\0kept.obj\0");
        archive(&[
            ("/", b"\0\0\0\x01an index of odd length".to_vec()),
            ("//", long.into_bytes()),
            ("/0", object(0x1201, r"_target\out\a.obj")),
            ("some.dll/", b"\0\0\xFF\xFF\0\0a stub".to_vec()),
        ])
    }

    /// Turned red by maps without the option that has the compiler read them, by a directory inside
    /// another given on one side of it alone, and by a map of what is no directory of the build.
    #[test]
    fn the_compiler_maps_each_directory_and_an_inner_one_on_both_sides() {
        assert_eq!(
            msvc_path_map_flags(&maps(r"C:\wz")),
            [
                "/experimental:deterministic",
                r"/pathmap:C:\wz\target=_target",
                r"/pathmap:D:\cargo=_cargo-home",
                r"/pathmap:C:\wz=_checkout",
                r"/pathmap:C:\wz\target=_target",
            ]
        );
        assert!(msvc_path_map_flags(&maps(r"C:\wz")[3..]).is_empty());
    }

    /// Two places of names of other lengths give the linker one name of a member, and the rest of the
    /// library as the compiler wrote it. Turned red by a string that moves, or by the first map that
    /// holds a path deciding.
    #[test]
    fn a_member_is_named_by_token_where_its_name_stands() {
        for place in [r"C:\wz\tree", r"D:\a\bc\def"] {
            let written = library(place);
            let mut named = written.clone();
            names_by_token(&mut named, &maps(place)).expect("named");
            let table = members(&written).expect("an archive")[0].1.clone();
            let first = named[table.clone()].split(|b| *b == 0).next();
            assert_eq!(first, Some(&br"_target\out\a.obj"[..]), "{place}");
            assert!(named[table.clone()].ends_with(b"\0kept.obj\0"));
            assert_eq!(named[..table.start], written[..table.start]);
            assert_eq!(named[table.end..], written[table.end..]);
        }
    }

    /// A library of no mapped directory is the one the compiler wrote, a neighbour whose name starts
    /// with a mapped one's among them. Turned red by a map that takes a part of a name.
    #[test]
    fn a_library_of_no_directory_of_the_build_is_left_as_it_is() {
        for place in [r"C:\w", r"C:\work"] {
            let written = library(place);
            let mut library = written.clone();
            names_by_token(&mut library, &maps(r"C:\wor")).expect("nothing to name");
            assert_eq!(library, written, "{place}");
        }
    }

    /// Turned red by a library let through whose compiler mapped nothing, compared a path by its case or
    /// its separator, or took the outer directory's map for an inner one, which leaves the inner's name.
    #[test]
    fn an_object_that_names_a_directory_still_is_refused() {
        for left in [
            r"C:\w\csrc\a.c",
            "c:/W/target/include/a.h",
            r"_checkout\target\out\a.obj",
        ] {
            let mut library = archive(&[("a.obj/", object(0x1201, left))]);
            let refused = names_by_token(&mut library, &maps(r"C:\w")).expect_err("named still");
            assert!(refused.ends_with(left), "{refused}");
            assert!(refused.contains("/pathmap"), "{refused}");
        }
        let mut library = archive(&[("a.obj/", object(0x1201, r"_checkout\targets\a.c"))]);
        assert_eq!(names_by_token(&mut library, &maps(r"C:\w")), Ok(()));
    }

    /// Turned red by one of these taken for a library with nothing to name.
    #[test]
    fn what_cannot_be_read_or_is_kept_apart_is_refused() {
        let whole = library(r"C:\w");
        let apart = archive(&[("a.obj/", object(LF_TYPESERVER2, r"_target\a.pdb"))]);
        for (mut bytes, why) in [
            (b"\x7fELF".to_vec(), "no archive"),
            (whole[..whole.len() - 20].to_vec(), "cut short"),
            (apart, "/Z7"),
        ] {
            let refused = names_by_token(&mut bytes, &maps(r"C:\w")).expect_err("refused");
            assert!(refused.contains(why), "{refused}");
        }
        let longer = [(r"C:\w".to_string(), "_a-token-longer".to_string())];
        let refused = names_by_token(&mut library(r"C:\w"), &longer).expect_err("refused");
        assert!(refused.contains("longer"), "{refused}");
    }
}
