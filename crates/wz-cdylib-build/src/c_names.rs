// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The directories of the build in the objects MSVC writes, named by their tokens.
//!
//! `cl` records in every object, debug information asked for or not, the object's own path
//! (`S_OBJNAME`), and with it the path of each source and header (the string table of the
//! `.debug$S` section, the `LF_STRING_ID` records of `.debug$T`), and `lib` names a member by the
//! path it was given. The linker copies them into the PDB, whose digest is the DLL's identity, so a
//! library built in another directory was another DLL. Its option that maps a path (`/pathmap`)
//! changed none of them, so they are renamed here, in the library the compiler wrote, and a
//! library that names a directory still is refused.
//!
//! The library keeps its length. A string of a table keeps its place there and ends sooner, since
//! what refers to it holds its offset and the linker copies the string. A record is written again as long as
//! its new name makes it, since the linker copies the record with its length: what follows it in
//! its section moves up, and with it the places its relocations name.

use std::ops::Range;

use crate::archive::{HEADER, MAGIC};
use crate::stable_link::Host;

/// The sizes of a COFF object's header, of a section's and of a relocation.
const OBJECT_HEADER: usize = 20;
const SECTION_HEADER: usize = 40;
const RELOCATION: usize = 10;
/// The section flag of more relocations than its header counts, the first of which holds the count.
const MANY_RELOCATIONS: u32 = 0x0100_0000;
/// The first four bytes of a `.debug$S` and a `.debug$T` section.
const CODEVIEW: u32 = 4;
/// The parts of a `.debug$S` section that hold symbols and strings, and the two records of a name.
const SYMBOLS: u32 = 0xF1;
const STRINGS: u32 = 0xF3;
const S_OBJNAME: u16 = 0x1101;
const LF_STRING_ID: u16 = 0x1605;

/// Names every directory of `maps` (FROM, TO) the static library `archive` of an MSVC build holds by
/// its TO, the last map of a path deciding as rustc's does. One that is no archive, whose objects
/// cannot be read, or that names one of the directories after it, is refused.
pub fn names_by_token(archive: &mut [u8], maps: &[(String, String)]) -> Result<(), String> {
    let maps = Maps::of(maps);
    for (names, place) in members(archive)? {
        if names {
            strings_by_token(&mut archive[place], &maps)?;
        } else {
            object_by_token(&mut archive[place], &maps)?;
        }
    }
    match (0..archive.len()).find(|at| maps.at(&archive[*at..]).is_some()) {
        Some(at) => {
            let end = archive[at..]
                .iter()
                .take(200)
                .take_while(|b| **b >= b' ')
                .count();
            Err(format!(
                "it names a directory of the build still: {}",
                String::from_utf8_lossy(&archive[at..at + end])
            ))
        }
        None => Ok(()),
    }
}

/// The directories to name, the one that decides first.
struct Maps<'a>(Vec<(&'a [u8], &'a [u8])>);

impl<'a> Maps<'a> {
    /// The maps of absolute directories, less a drive's root, which is no directory of a build.
    fn of(maps: &'a [(String, String)]) -> Self {
        let directory = |from: &'a str| {
            let from = from.strip_prefix(r"\\?\").unwrap_or(from);
            let from = from.trim_end_matches(['/', '\\']);
            (Host::Windows.is_absolute(from) && from.len() > 3).then_some(from.as_bytes())
        };
        Maps(
            maps.iter()
                .rev()
                .filter_map(|(from, to)| Some((directory(from)?, to.as_bytes())))
                .collect(),
        )
    }

    /// The length of the directory `text` starts with, component by component, and its token.
    fn at(&self, text: &[u8]) -> Option<(usize, &'a [u8])> {
        let same = |a: u8, b: u8| {
            a.eq_ignore_ascii_case(&b) || (matches!(a, b'/' | b'\\') && matches!(b, b'/' | b'\\'))
        };
        self.0.iter().find_map(|&(from, to)| {
            let head = text.get(..from.len())?;
            let ends = matches!(
                text.get(from.len()),
                None | Some(0..=0x1F | b'/' | b'\\' | b'"')
            );
            (ends && head.iter().zip(from).all(|(a, b)| same(*a, *b))).then_some((from.len(), to))
        })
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

fn u32_at(data: &[u8], at: usize) -> Result<u32, String> {
    let bytes = data.get(at..at + 4).ok_or("it is cut short")?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn place_at(data: &[u8], at: usize) -> Result<usize, String> {
    usize::try_from(u32_at(data, at)?).map_err(|err| err.to_string())
}

fn word(value: usize) -> Result<[u8; 4], String> {
    u32::try_from(value)
        .map(u32::to_le_bytes)
        .map_err(|err| err.to_string())
}

/// The length of a record's header holds: of what follows it.
fn record_length(following: usize) -> Result<[u8; 2], String> {
    u16::try_from(following)
        .map(u16::to_le_bytes)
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

/// The strings of `table`, each ended by a zero, named by their tokens where they stand.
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

/// Where the parts of a section that was written again went: (from, to) of each start of a run.
struct Moved(Vec<(usize, usize)>);

impl Moved {
    fn start(&mut self, from: usize, to: usize) {
        self.0.push((from, to));
    }

    fn now(&self, at: usize) -> usize {
        let run = self.0.partition_point(|(from, _)| *from <= at);
        run.checked_sub(1)
            .map_or(at, |run| at - self.0[run].0 + self.0[run].1)
    }
}

fn object_by_token(object: &mut [u8], maps: &Maps<'_>) -> Result<(), String> {
    // An import's stub, and an object of a form without COFF's plain header, whose names the reader
    // after this finds.
    if u32_at(object, 0)? == 0xFFFF_0000 {
        return Ok(());
    }
    let sections = OBJECT_HEADER + u16_at(object, 16)?;
    for section in 0..u16_at(object, 2)? {
        let header = sections + section * SECTION_HEADER;
        let name = object.get(header..header + 8).ok_or("it is cut short")?;
        let again = match name {
            b".debug$S" => symbols_by_token,
            b".debug$T" => types_by_token,
            _ => continue,
        };
        let (size, at) = (
            place_at(object, header + 16)?,
            place_at(object, header + 20)?,
        );
        let raw = object.get(at..at + size).ok_or("a section is cut short")?;
        if size == 0 {
            continue;
        }
        if u32_at(raw, 0)? != CODEVIEW {
            return Err("its debug information is of a form this cannot read".into());
        }
        let (written, moved) = again(raw, maps)?;
        if written.len() > size {
            return Err("a token is longer than the directory it stands for".into());
        }
        object[header + 16..header + 20].copy_from_slice(&word(written.len())?);
        object[at..at + size].fill(0);
        object[at..at + written.len()].copy_from_slice(&written);
        let first = place_at(object, header + 24)?;
        let mut relocations = 0..u16_at(object, header + 32)?;
        if relocations.end == 0xFFFF && u32_at(object, header + 36)? & MANY_RELOCATIONS != 0 {
            relocations = 1..place_at(object, first)?;
        }
        for relocation in relocations {
            let place = first + relocation * RELOCATION;
            let now = word(moved.now(place_at(object, place)?))?;
            object[place..place + 4].copy_from_slice(&now);
        }
    }
    Ok(())
}

/// The `.debug$S` section `raw` with its object's path and its strings named by token.
fn symbols_by_token(raw: &[u8], maps: &Maps<'_>) -> Result<(Vec<u8>, Moved), String> {
    let (mut out, mut moved, mut at) = (raw[..4].to_vec(), Moved(Vec::new()), 4);
    while at < raw.len() {
        let (kind, size) = (u32_at(raw, at)?, place_at(raw, at + 4)?);
        let body = raw
            .get(at + 8..at + 8 + size)
            .ok_or("a part is cut short")?;
        moved.start(at, out.len());
        out.extend_from_slice(&raw[at..at + 8]);
        let start = out.len();
        match kind {
            SYMBOLS => {
                let mut record = 0;
                while record < body.len() {
                    let end = record + 2 + u16_at(body, record)?;
                    let whole = body.get(record..end).ok_or("a symbol is cut short")?;
                    moved.start(at + 8 + record, out.len());
                    if u16_at(whole, 2)? == usize::from(S_OBJNAME) {
                        // The signature, then the path, ended by a zero.
                        let path = whole.get(8..).ok_or("an object's name is cut short")?;
                        let path = path.split(|byte| *byte == 0).next().unwrap_or(path);
                        let path = maps.named(path).unwrap_or_else(|| path.to_vec());
                        out.extend_from_slice(&record_length(2 + 4 + path.len() + 1)?);
                        out.extend_from_slice(&whole[2..8]);
                        out.extend_from_slice(&path);
                        out.push(0);
                    } else {
                        out.extend_from_slice(whole);
                    }
                    record = end;
                }
            }
            STRINGS => {
                out.extend_from_slice(body);
                strings_by_token(&mut out[start..], maps)?;
            }
            _ => out.extend_from_slice(body),
        }
        let written = word(out.len() - start)?;
        out[start - 4..start].copy_from_slice(&written);
        // Each part starts on a multiple of four, from the section's start.
        at += 8 + size;
        if at < raw.len() {
            at = at.next_multiple_of(4);
            out.resize(out.len().next_multiple_of(4), 0);
        }
    }
    Ok((out, moved))
}

/// The `.debug$T` section `raw` with the strings among its records named by token.
fn types_by_token(raw: &[u8], maps: &Maps<'_>) -> Result<(Vec<u8>, Moved), String> {
    let (mut out, mut moved, mut at) = (raw[..4].to_vec(), Moved(Vec::new()), 4);
    while at < raw.len() {
        let end = at + 2 + u16_at(raw, at)?;
        let whole = raw.get(at..end).ok_or("a type is cut short")?;
        moved.start(at, out.len());
        let string = (u16_at(whole, 2)? == usize::from(LF_STRING_ID))
            .then(|| whole.get(8..))
            .flatten()
            .and_then(|text| text.split(|byte| *byte == 0).next())
            .and_then(|text| maps.named(text));
        match string {
            Some(string) => {
                // A record is a multiple of four long, each byte of its end the count to it.
                let used = 8 + string.len() + 1;
                let whole_length = used.next_multiple_of(4);
                out.extend_from_slice(&record_length(whole_length - 2)?);
                out.extend_from_slice(&whole[2..8]);
                out.extend_from_slice(&string);
                out.push(0);
                out.extend((used..whole_length).map(|at| match whole_length - at {
                    3 => 0xF3,
                    2 => 0xF2,
                    _ => 0xF1,
                }));
            }
            None => out.extend_from_slice(whole),
        }
        at = end;
    }
    Ok((out, moved))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKENS: [&str; 2] = ["_checkout", "_target"];

    fn maps(checkout: &str) -> Vec<(String, String)> {
        vec![
            (checkout.to_string(), TOKENS[0].to_string()),
            (format!("{checkout}\\target"), TOKENS[1].to_string()),
            ("C:\\".to_string(), "_drive".to_string()),
            ("src".to_string(), "_relative".to_string()),
        ]
    }

    fn number(value: usize) -> [u8; 4] {
        word(value).expect("a small number")
    }

    fn record(kind: u16, body: &[u8]) -> Vec<u8> {
        let mut out = record_length(2 + body.len())
            .expect("a small record")
            .to_vec();
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn part(kind: u32, body: &[u8]) -> Vec<u8> {
        let mut out = kind.to_le_bytes().to_vec();
        out.extend_from_slice(&number(body.len()));
        out.extend_from_slice(body);
        out.resize(out.len().next_multiple_of(4), 0);
        out
    }

    /// The object `cl` writes of `checkout`\csrc\a.c in the directory `checkout`\target\out: its path, a
    /// function's record with a relocation in it, a checksum's part with one more, the two files'
    /// names, and the types' strings.
    fn object(checkout: &str) -> Vec<u8> {
        let name = format!("\0\0\0\0{checkout}\\target\\out\\a.obj\0");
        let mut first = record(S_OBJNAME, name.as_bytes());
        let function = first.len();
        first.extend(record(0x1110, b"the function: PLCE"));
        let mut symbols = CODEVIEW.to_le_bytes().to_vec();
        let in_symbols = symbols.len() + 8 + function + 4 + 14;
        symbols.extend(part(SYMBOLS, &first));
        let in_lines = symbols.len() + 8;
        symbols.extend(part(0xF2, b"LINE"));
        let files = format!(
            "\0{checkout}\\csrc\\a.c\0{}/TARGET/include/a.h\0",
            checkout.to_lowercase()
        );
        symbols.extend(part(STRINGS, files.as_bytes()));
        let mut types = CODEVIEW.to_le_bytes().to_vec();
        types.extend(record(0x1201, b"\x01\0\0\0\x03\0\0\0"));
        let mut source = format!("\0\0\0\0{checkout}\\csrc\\a.c\0").into_bytes();
        while (source.len() + 4) % 4 != 0 {
            source.push(0xF1);
        }
        types.extend(record(LF_STRING_ID, &source));
        types.extend(record(0x1201, b"last"));

        let relocations = [in_symbols, in_lines];
        let data = OBJECT_HEADER + 2 * SECTION_HEADER;
        let mut out = vec![0x64, 0x86, 2, 0];
        out.resize(OBJECT_HEADER, 0);
        let relocated = data + symbols.len() + types.len();
        for (name, at, size, count) in [
            (b".debug$S", data, symbols.len(), relocations.len()),
            (b".debug$T", data + symbols.len(), types.len(), 0),
        ] {
            let mut header = name.to_vec();
            header.resize(16, 0);
            for value in [size, at, relocated, 0, count, 0] {
                header.extend_from_slice(&number(value));
            }
            out.extend(header);
        }
        out.extend(symbols);
        out.extend(types);
        for place in relocations {
            out.extend_from_slice(&number(place));
            out.extend_from_slice(&[0; 6]);
        }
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

    /// The library `lib` makes of that object, given by its path, beside an import's stub.
    fn library(checkout: &str) -> Vec<u8> {
        let long = format!("{checkout}\\target\\out\\a.obj\0kept.obj\0");
        archive(&[
            ("/", b"\0\0\0\x01an index of odd length".to_vec()),
            ("//", long.into_bytes()),
            ("/0", object(checkout)),
            ("some.dll/", b"\0\0\xFF\xFF\0\0a stub".to_vec()),
        ])
    }

    /// What a linker copies of the library: the first long name, the two sections as their headers
    /// bound them with the strings of the table apart, and what stands at each relocation.
    fn copied(library: &[u8]) -> (Vec<u8>, Vec<Vec<u8>>, Vec<Vec<u8>>) {
        let found = members(library).expect("an archive");
        let word_of = |data: &[u8], at: usize| place_at(data, at).expect("in the object");
        let name = library[found[0].1.clone()]
            .split(|b| *b == 0)
            .next()
            .expect("one")
            .to_vec();
        let object = &library[found[1].1.clone()];
        let section = |n: usize| {
            let header = OBJECT_HEADER + n * SECTION_HEADER;
            let at = word_of(object, header + 20);
            &object[at..at + word_of(object, header + 16)]
        };
        let symbols = section(0);
        let table = symbols
            .windows(4)
            .position(|kind| kind == STRINGS.to_le_bytes())
            .expect("a table of strings");
        let strings = symbols[table + 8..]
            .split(|b| *b == 0)
            .filter(|text| !text.is_empty())
            .map(<[u8]>::to_vec);
        let relocated = word_of(object, OBJECT_HEADER + 24);
        let at_relocations = (0..2)
            .map(|n| word_of(object, relocated + n * RELOCATION))
            .map(|at| symbols[at..at + 4].to_vec());
        let mut parts = vec![symbols[..table].to_vec(), section(1).to_vec()];
        parts.extend(strings);
        (name, parts, at_relocations.collect())
    }

    /// Two places of names of other lengths give one library to the linker, its relocations where
    /// they were. Turned red by a record that keeps its length, a relocation that keeps its
    /// place, the first map that holds a path deciding, or a name compared by case or separator.
    #[test]
    fn a_library_of_another_place_is_the_same_to_the_linker() {
        let places = [
            r"C:\wz\tree",
            r"C:\Users\some one\checkouts\0",
            r"D:\a\bc\def",
        ];
        let read = places.map(|place| {
            let mut library = library(place);
            let length = library.len();
            names_by_token(&mut library, &maps(place)).expect("named");
            assert_eq!(library.len(), length, "{place}");
            copied(&library)
        });
        let (name, parts, at_relocations) = &read[1];
        assert_eq!(name, br"_target\out\a.obj");
        assert!(parts[0]
            .windows(18)
            .any(|at| at == b"_target\\out\\a.obj\0"));
        assert!(parts[1].windows(18).any(|at| at == b"_checkout\\csrc\\a.c"));
        assert!(parts[1].ends_with(b"last"));
        assert_eq!(
            parts[2..],
            [
                br"_checkout\csrc\a.c".to_vec(),
                b"_target/include/a.h".to_vec()
            ]
        );
        assert_eq!(at_relocations, &[b"PLCE".to_vec(), b"LINE".to_vec()]);
        assert_eq!(read[0], read[1]);
        assert_eq!(read[2], read[1]);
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

    /// Turned red by a library let through with a directory in a place this renames nothing of.
    #[test]
    fn a_library_that_names_a_directory_still_is_refused() {
        let mut stub = archive(&[("a.dll/", b"\0\0\xFF\xFF C:/W/target/x.c\0".to_vec())]);
        let refused = names_by_token(&mut stub, &maps(r"C:\w")).expect_err("named still");
        assert!(refused.ends_with("C:/W/target/x.c"), "{refused}");
    }

    /// Turned red by one of these taken for a library with nothing to name.
    #[test]
    fn what_cannot_be_read_is_refused() {
        let whole = library(r"C:\w");
        let mut unknown = whole.clone();
        let at = unknown
            .windows(5)
            .position(|b| b == b"\x04\0\0\0\xF1")
            .expect("its debug form");
        unknown[at] = 5;
        for (mut bytes, why) in [
            (b"\x7fELF".to_vec(), "no archive"),
            (whole[..whole.len() - 20].to_vec(), "cut short"),
            (unknown, "of a form this cannot read"),
        ] {
            let refused = names_by_token(&mut bytes, &maps(r"C:\w")).expect_err("refused");
            assert!(refused.contains(why), "{refused}");
        }
        let longer = [(r"C:\w".to_string(), "_a-token-longer".to_string())];
        let refused = names_by_token(&mut library(r"C:\w"), &longer).expect_err("refused");
        assert!(refused.contains("longer"), "{refused}");
    }
}
