// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The version resource of a Windows DLL (`VERSIONINFO`): what Explorer's Details tab, an
//! installer and `GetFileVersionInfo` read to tell which library a file is. It is written as a
//! compiled resource file (`.res`) the linker takes as an input, `lld-link` and Microsoft's
//! `link.exe` alike, so no resource compiler is needed on the build machine.

use std::path::Path;

/// Which build of a C library a DLL is: its library target name, the major of its ABI and the
/// revision of its contract within that major (`docs/design/zext-conventions.md`, V1, V4, V5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LibraryVersion<'a> {
    /// The library target name, the DLL's file name without the major and `.dll`.
    pub library: &'a str,
    /// The ABI major, which the shipped file name carries (`<library>-<major>.dll`).
    pub major: u32,
    /// The contract revision within the major.
    pub revision: u32,
    /// The copyright line the library's maker gives it, stated as the resource's `LegalCopyright`:
    /// `None` states none, as the core names no holder of its own.
    pub copyright: Option<&'a str>,
}

impl LibraryVersion<'_> {
    /// The file name the library ships under (V5).
    pub fn file_name(&self) -> String {
        format!("{}-{}.dll", self.library, self.major)
    }

    /// The version as the resource's fixed part states it: `major.revision.0.0`, as two words.
    fn words(&self) -> (u32, u32) {
        let high = (self.major.min(0xFFFF) << 16) | self.revision.min(0xFFFF);
        (high, 0)
    }
}

/// The value a constant of a Rust source states, `pub const <name>: u32 = <value>;`, when the
/// source states it exactly once.
pub fn stated_u32(source: &str, name: &str) -> Option<u32> {
    let prefix = format!("pub const {name}: u32 = ");
    let mut found = source
        .lines()
        .filter_map(|line| line.trim().strip_prefix(prefix.as_str()))
        .filter_map(|rest| rest.strip_suffix(';'))
        .map(|value| value.trim().replace('_', "").parse::<u32>());
    let first = found.next()?.ok()?;
    found.next().is_none().then_some(first)
}

/// Whether a target's DLL takes the resource: a Windows target linked by an MSVC-style linker,
/// which reads a `.res` file given among its inputs. A GNU-style Windows link reads none.
pub fn takes_version_resource(target_os: &str, target_env: &str) -> bool {
    target_os == "windows" && target_env == "msvc"
}

/// Little-endian UTF-16 of `text` and its terminating NUL.
fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn pad4(out: &mut Vec<u8>) {
    while out.len() & 3 != 0 {
        out.push(0);
    }
}

/// The value of a version block: none, text (its length counted in UTF-16 units with the NUL),
/// or binary (counted in bytes).
enum Value<'a> {
    None,
    Text(&'a str),
    Binary(&'a [u8]),
}

/// One block of the version tree: its length, its value's length, its type, its key, then its
/// value and its children, each started on a 32-bit boundary.
fn block(key: &str, value: Value<'_>, children: &[Vec<u8>]) -> Vec<u8> {
    let (value_length, kind, bytes) = match value {
        Value::None => (0, 1u16, Vec::new()),
        Value::Text(text) => {
            let bytes = utf16z(text);
            (bytes.len() / 2, 1, bytes)
        }
        Value::Binary(bytes) => (bytes.len(), 0, bytes.to_vec()),
    };
    let mut out = vec![0, 0];
    let value_length = u16::try_from(value_length).expect("a version value is small");
    out.extend_from_slice(&value_length.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&utf16z(key));
    pad4(&mut out);
    out.extend_from_slice(&bytes);
    for child in children {
        pad4(&mut out);
        out.extend_from_slice(child);
    }
    let length = u16::try_from(out.len()).expect("a version resource is small");
    out[..2].copy_from_slice(&length.to_le_bytes());
    out
}

/// The language and code page the strings are stated in: U.S. English, Unicode.
const LANGUAGE: u16 = 0x0409;
const CODE_PAGE: u16 = 0x04B0;

/// The `VS_VERSIONINFO` tree of a library: the fixed part (a DLL, of 32-bit Windows or later, its
/// file and product version `major.revision`) and the strings a reader of the file shows, its
/// `LegalCopyright` only where the library's maker gives one.
pub fn version_info(version: &LibraryVersion<'_>) -> Vec<u8> {
    let (high, low) = version.words();
    let mut fixed = Vec::with_capacity(52);
    for word in [
        0xFEEF_04BD, // the signature
        0x0001_0000, // the structure's version
        high,        // file version
        low,
        high, // product version
        low,
        0x3F,        // the flags the next word may set
        0,           // none set: a release build
        0x0004_0004, // VOS_NT_WINDOWS32
        2,           // VFT_DLL
        0,
        0, // no file date
        0,
    ] {
        fixed.extend_from_slice(&u32::to_le_bytes(word));
    }
    let text = format!("{}.{}", version.major, version.revision);
    let file_name = version.file_name();
    let description = format!(
        "{} C library, ABI major {} revision {}",
        version.library, version.major, version.revision
    );
    let strings: Vec<Vec<u8>> = [
        ("FileDescription", Some(description.as_str())),
        ("FileVersion", Some(text.as_str())),
        ("InternalName", Some(version.library)),
        ("LegalCopyright", version.copyright),
        ("OriginalFilename", Some(file_name.as_str())),
        ("ProductName", Some(version.library)),
        ("ProductVersion", Some(text.as_str())),
    ]
    .iter()
    .filter_map(|(key, value)| Some(block(key, Value::Text((*value)?), &[])))
    .collect();
    let table = block(
        &format!("{LANGUAGE:04X}{CODE_PAGE:04X}"),
        Value::None,
        &strings,
    );
    let string_info = block("StringFileInfo", Value::None, &[table]);
    let mut translation = LANGUAGE.to_le_bytes().to_vec();
    translation.extend_from_slice(&CODE_PAGE.to_le_bytes());
    let var = block("Translation", Value::Binary(&translation), &[]);
    let var_info = block("VarFileInfo", Value::None, &[var]);
    block(
        "VS_VERSION_INFO",
        Value::Binary(&fixed),
        &[string_info, var_info],
    )
}

/// One entry of a resource file: its data's size, its header's (32 bytes, the type and the name
/// stated as numbers), the type and name ids, the memory flags and the language, then its data.
fn resource_entry(kind: u16, name: u16, flags: u16, language: u16, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(32 + data.len() + 3);
    let size = u32::try_from(data.len()).expect("a resource is small");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    for id in [kind, name] {
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
        out.extend_from_slice(&id.to_le_bytes());
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // data version
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&language.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // version
    out.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    out.extend_from_slice(data);
    pad4(&mut out);
    out
}

/// The resource type of a version resource (`RT_VERSION`).
const RT_VERSION: u16 = 16;

/// A compiled resource file holding the library's version resource (`VS_VERSION_INFO`, id 1):
/// the empty entry every `.res` file begins with, then the one entry.
pub fn version_resource(version: &LibraryVersion<'_>) -> Vec<u8> {
    let mut out = resource_entry(0, 0, 0, 0, &[]);
    // MOVEABLE | PURE, as a resource compiler marks a version resource.
    out.extend(resource_entry(
        RT_VERSION,
        1,
        0x0030,
        LANGUAGE,
        &version_info(version),
    ));
    out
}

/// The library's version resource on a target that takes one ([`takes_version_resource`]):
/// written to the build's output directory and handed to the link of the `cdylib` alone. Nothing
/// is done for another target. Call it from the `fn main` of the DLL crate's `build.rs`.
///
/// # Panics
/// When the build's output directory cannot be written.
pub fn emit_version_resource(version: &LibraryVersion<'_>) {
    for var in ["CARGO_CFG_TARGET_OS", "CARGO_CFG_TARGET_ENV"] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if !takes_version_resource(&os, &env) {
        return;
    }
    let out_dir = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR for a build script");
    let path = Path::new(&out_dir).join(format!("{}-version.res", version.library));
    std::fs::write(&path, version_resource(version))
        .expect("the build's output directory is writable");
    println!("cargo:rustc-cdylib-link-arg={}", path.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICO: LibraryVersion<'static> = LibraryVersion {
        library: "wz_capi_pico",
        major: 1,
        revision: 10,
        copyright: None,
    };

    /// A library as a package names it, with its maker's copyright.
    const MADE: LibraryVersion<'static> = LibraryVersion {
        library: "made_pico",
        major: 1,
        revision: 10,
        copyright: Some("Copyright (c) 2026 a maker"),
    };

    fn word(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    fn dword(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    }

    fn align(at: usize) -> usize {
        (at + 3) & !3
    }

    /// One block read back: its key, its value's bytes and its children's bytes.
    fn read_block(bytes: &[u8]) -> (String, u16, Vec<u8>, Vec<Vec<u8>>) {
        let length = usize::from(word(bytes, 0));
        let value_length = usize::from(word(bytes, 2));
        let kind = word(bytes, 4);
        let mut at = 6;
        let mut key = Vec::new();
        while word(bytes, at) != 0 {
            key.push(word(bytes, at));
            at += 2;
        }
        at = align(at + 2);
        let value_bytes = if kind == 1 {
            value_length * 2
        } else {
            value_length
        };
        let value = bytes[at..at + value_bytes].to_vec();
        at += value_bytes;
        let mut children = Vec::new();
        while align(at) < length {
            at = align(at);
            let child_length = usize::from(word(bytes, at));
            assert!(child_length > 0, "a child of no length");
            children.push(bytes[at..at + child_length].to_vec());
            at += child_length;
        }
        assert_eq!(at, length, "the children end where the block's length says");
        (String::from_utf16(&key).unwrap(), kind, value, children)
    }

    /// The strings of the resource's one table, each key with its text.
    fn strings(version: &LibraryVersion<'_>) -> Vec<(String, String)> {
        let (_, _, _, children) = read_block(&version_info(version));
        let (_, _, _, tables) = read_block(&children[0]);
        let (_, _, _, strings) = read_block(&tables[0]);
        strings
            .iter()
            .map(|string| {
                let (key, kind, value, _) = read_block(string);
                assert_eq!(kind, 1, "a string is text");
                (key, text(&value))
            })
            .collect()
    }

    /// Whether `bytes` holds `text` as little-endian UTF-16.
    fn holds_utf16(bytes: &[u8], text: &str) -> bool {
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes
            .windows(wide.len())
            .any(|window| window == wide.as_slice())
    }

    /// A library its maker gives a copyright states it as its `LegalCopyright`, in UTF-16 in the
    /// resource file the link reads, beside the other strings; one given none has no such key at
    /// all, not an empty one. The CONTROL is the file name both state. Turned red by a copyright
    /// left out of the table, one stated under another key, or a key written for none.
    #[test]
    fn the_makers_copyright_is_stated_and_none_states_no_key() {
        let made = strings(&MADE);
        let get = |name: &str| {
            made.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(get("OriginalFilename"), Some("made_pico-1.dll"), "CONTROL");
        assert_eq!(get("LegalCopyright"), Some("Copyright (c) 2026 a maker"));
        assert!(holds_utf16(
            &version_resource(&MADE),
            "Copyright (c) 2026 a maker"
        ));
        let plain = strings(&PICO);
        assert!(
            plain.iter().any(|(key, _)| key == "OriginalFilename"),
            "CONTROL"
        );
        assert!(plain.iter().all(|(key, _)| key != "LegalCopyright"));
        assert!(!holds_utf16(&version_resource(&PICO), "LegalCopyright"));
        assert_eq!(
            plain.len() + 1,
            made.len(),
            "the copyright is the one string more"
        );
    }

    /// A library a package names holds no name of the core in its resource: every string is the
    /// package's library name, its version, its maker's copyright or the resource's own words.
    /// Turned red by a string that states the core, its crates or its repository by name.
    #[test]
    fn a_named_librarys_resource_names_nothing_of_the_core() {
        let resource = version_resource(&MADE);
        for word in ["wz", "WZ", "Wz", "zenoh", "watching"] {
            assert!(!holds_utf16(&resource, word), "the resource holds {word:?}");
        }
        for (key, value) in strings(&MADE) {
            assert!(!value.to_lowercase().contains("wz"), "{key}: {value}");
        }
    }

    fn text(value: &[u8]) -> String {
        let units: Vec<u16> = value
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|unit| *unit != 0)
            .collect();
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn the_resource_file_holds_the_empty_entry_then_the_version_entry() {
        let res = version_resource(&PICO);
        assert_eq!(&res[..8], &[0, 0, 0, 0, 32, 0, 0, 0]);
        assert_eq!(dword(&res, 8), 0x0000_FFFF);
        assert_eq!(dword(&res, 12), 0x0000_FFFF);
        let entry = &res[32..];
        let size = usize::try_from(dword(entry, 0)).unwrap();
        assert_eq!(dword(entry, 4), 32);
        assert_eq!((word(entry, 8), word(entry, 10)), (0xFFFF, RT_VERSION));
        assert_eq!((word(entry, 12), word(entry, 14)), (0xFFFF, 1));
        assert_eq!((word(entry, 20), word(entry, 22)), (0x0030, LANGUAGE));
        assert_eq!(&entry[32..32 + size], version_info(&PICO).as_slice());
        assert_eq!(res.len(), 32 + align(32 + size));
    }

    #[test]
    fn the_fixed_part_states_a_dll_of_the_major_and_revision() {
        let (key, kind, fixed, children) = read_block(&version_info(&PICO));
        assert_eq!(
            (key.as_str(), kind, fixed.len()),
            ("VS_VERSION_INFO", 0, 52)
        );
        assert_eq!(dword(&fixed, 0), 0xFEEF_04BD);
        assert_eq!(dword(&fixed, 8), (1 << 16) | 10, "file version 1.10");
        assert_eq!(dword(&fixed, 12), 0);
        assert_eq!(dword(&fixed, 16), (1 << 16) | 10, "product version 1.10");
        assert_eq!(dword(&fixed, 36), 2, "a DLL");
        assert_eq!(children.len(), 2);
    }

    #[test]
    fn the_strings_name_the_file_it_ships_as_and_its_version() {
        let (_, _, _, children) = read_block(&version_info(&PICO));
        let (key, _, _, tables) = read_block(&children[0]);
        assert_eq!(key, "StringFileInfo");
        let (language, _, _, strings) = read_block(&tables[0]);
        assert_eq!(language, "040904B0");
        let read: Vec<(String, String)> = strings
            .iter()
            .map(|string| {
                let (key, kind, value, _) = read_block(string);
                assert_eq!(kind, 1, "a string is text");
                (key, text(&value))
            })
            .collect();
        let get = |name: &str| {
            read.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(get("OriginalFilename"), Some("wz_capi_pico-1.dll"));
        assert_eq!(get("FileVersion"), Some("1.10"));
        assert_eq!(get("ProductVersion"), Some("1.10"));
        assert_eq!(get("InternalName"), Some("wz_capi_pico"));
        let (key, _, _, vars) = read_block(&children[1]);
        assert_eq!(key, "VarFileInfo");
        let (key, kind, value, _) = read_block(&vars[0]);
        assert_eq!((key.as_str(), kind), ("Translation", 0));
        assert_eq!(value, [0x09, 0x04, 0xB0, 0x04]);
    }

    #[test]
    fn only_an_msvc_windows_target_takes_the_resource() {
        assert!(takes_version_resource("windows", "msvc"));
        assert!(!takes_version_resource("windows", "gnu"));
        assert!(!takes_version_resource("linux", "gnu"));
        assert!(!takes_version_resource("none", ""));
    }

    #[test]
    fn a_constant_is_read_only_when_stated_once() {
        let source = "//! text\npub const A: u32 = 7;\npub const B: u32 = 1_000;\n";
        assert_eq!(stated_u32(source, "A"), Some(7));
        assert_eq!(stated_u32(source, "B"), Some(1000));
        assert_eq!(stated_u32(source, "C"), None);
        assert_eq!(
            stated_u32("pub const A: u32 = 1;\npub const A: u32 = 2;\n", "A"),
            None
        );
        assert_eq!(stated_u32("pub const A: u32 = x;\n", "A"), None);
    }
}
