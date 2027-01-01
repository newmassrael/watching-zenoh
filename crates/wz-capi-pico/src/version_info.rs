// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_library_get_version_info`: which library a program runs on (rule V4 of
//! `docs/design/zext-conventions.md`).
//!
//! The header a program compiled against says what it was built for (`ZEXT_ABI_MAJOR`,
//! `ZEXT_ABI_REVISION` and `ZEXT_LAYOUT` of `zext/version.h`); only a call says what it runs
//! on. Every build exports the door, whatever its capabilities, so a program can always ask before
//! its first sized call, where a library of another arm or an older revision would otherwise turn
//! the call into a crash. The capability ids `zext/version.h` declares are its own; with
//! `capability-query` they are answered by `crate::capability`.

use core::mem::size_of;

use crate::ffi::guarded;
use crate::result::{ZResult, Z_OK};
use crate::revision::{LAYOUT_SWITCHES, WZ_CAPI_PICO_ABI_MAJOR, WZ_CAPI_PICO_ABI_REVISION};
use crate::sized::Out;

/// The layout bits of a library: one per switch of `LAYOUT_SWITCHES`, and a 64-bit pointer.
pub type zext_layout_t = u32;
/// `multi-thread`: zenoh-pico's `Z_FEATURE_MULTI_THREAD`.
pub const ZEXT_LAYOUT_MULTI_THREAD: zext_layout_t = 1 << 0;
/// `unstable-api`: zenoh-pico's `Z_FEATURE_UNSTABLE_API`.
pub const ZEXT_LAYOUT_UNSTABLE_API: zext_layout_t = 1 << 1;
/// `locality-options-sub`: zenoh-pico's `Z_FEATURE_LOCAL_SUBSCRIBER`.
pub const ZEXT_LAYOUT_LOCAL_SUBSCRIBER: zext_layout_t = 1 << 2;
/// `locality-options-query`: zenoh-pico's `Z_FEATURE_LOCAL_QUERYABLE`.
pub const ZEXT_LAYOUT_LOCAL_QUERYABLE: zext_layout_t = 1 << 3;
/// `admin-space`: zenoh-pico's `Z_FEATURE_ADMIN_SPACE`.
pub const ZEXT_LAYOUT_ADMIN_SPACE: zext_layout_t = 1 << 4;
/// A target whose pointers are 64 bits wide.
pub const ZEXT_LAYOUT_POINTER_64: zext_layout_t = 1 << 5;

/// A capability's stable id, a `ZEXT_CAP_*` of `zext/version.h`; 0 is none.
pub type zext_capability_t = u32;

/// Which library this is. 24 bytes on a 64-bit target, 16 on a 32-bit one, with no padding.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_version_info_t {
    /// In: the size of this struct as the program was compiled with it. Out: the bytes written.
    pub struct_size: usize,
    /// The ABI major, which the library's file name carries.
    pub abi_major: u32,
    /// The revision, which every addition and change moves.
    pub revision: u32,
    /// The `ZEXT_LAYOUT_*` bits of the arm this library is.
    pub layout: zext_layout_t,
    /// Zero: the bytes a C compiler would pad a 64-bit target's struct with, named; none on a 32-bit one.
    pub reserved: [u8; core::mem::size_of::<usize>() - 4],
}

const _: () = assert!(size_of::<zext_version_info_t>() == 2 * size_of::<usize>() + 8);

// SAFETY: `#[repr(C)]`, and `struct_size: usize` is its first field.
crate::sized::sized_out!(unsafe zext_version_info_t);

/// `bit` when `on`, else none.
const fn bit_if(on: bool, bit: zext_layout_t) -> zext_layout_t {
    if on {
        bit
    } else {
        0
    }
}

/// The layout bits of this build: the stamp's switches, each at its index, and the pointer width.
pub const LAYOUT: zext_layout_t = bit_if(LAYOUT_SWITCHES[0].1, ZEXT_LAYOUT_MULTI_THREAD)
    | bit_if(LAYOUT_SWITCHES[1].1, ZEXT_LAYOUT_UNSTABLE_API)
    | bit_if(LAYOUT_SWITCHES[2].1, ZEXT_LAYOUT_LOCAL_SUBSCRIBER)
    | bit_if(LAYOUT_SWITCHES[3].1, ZEXT_LAYOUT_LOCAL_QUERYABLE)
    | bit_if(LAYOUT_SWITCHES[4].1, ZEXT_LAYOUT_ADMIN_SPACE)
    | bit_if(cfg!(target_pointer_width = "64"), ZEXT_LAYOUT_POINTER_64);

/// Write which library this is into `out`, whose `struct_size` the program has set: the ABI
/// major, the revision and the layout bits, its reserved bytes zero. In every build.
///
/// Returns `Z_OK`; `Z_ERR_NULL` (`ZEXT_ERR_NULL`) for a null `out`; `Z_EINVAL` for a
/// `struct_size` short of the base, nothing written.
///
/// # Safety
/// `out` is null or valid and writable for `struct_size` bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_library_get_version_info(out: *mut zext_version_info_t) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's: `out` is null or a struct of `struct_size` writable bytes.
        let out = match unsafe { Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        out.put(&zext_version_info_t {
            struct_size: size_of::<zext_version_info_t>(),
            abi_major: WZ_CAPI_PICO_ABI_MAJOR,
            revision: WZ_CAPI_PICO_ABI_REVISION,
            layout: LAYOUT,
            reserved: [0; core::mem::size_of::<usize>() - 4],
        });
        Z_OK
    })
}

#[cfg(test)]
use crate::zext_headers::{REVISION_H, VERSION_H};

/// The value text of `#define NAME value` in `header`, the first such line.
#[cfg(test)]
pub(crate) fn defined<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.lines().find_map(|line| {
        let rest = line.strip_prefix("#define ")?.strip_prefix(name)?;
        rest.starts_with(' ').then(|| rest.trim())
    })
}

/// The number a typed constant of `zext/version.h` is defined to: `((type)N)` or
/// `((type)1u << N)`, the latter answered as the bit it makes.
#[cfg(test)]
pub(crate) fn typed_value(text: &str) -> u32 {
    let inner = text
        .strip_prefix("((")
        .and_then(|rest| rest.strip_suffix(')'))
        .and_then(|rest| rest.split_once(')'))
        .map(|(_, value)| value.trim())
        .unwrap_or_else(|| panic!("{text} is no typed constant"));
    match inner.split_once("<<") {
        Some((one, shift)) => {
            assert_eq!(one.trim(), "1u", "{text}");
            1 << shift.trim().parse::<u32>().expect("a shift count")
        }
        None => inner.parse().expect("a number"),
    }
}

/// Each `ZEXT_CAP_*` of `zext/revision.h`: its name after the prefix and its id.
#[cfg(test)]
pub(crate) fn header_capabilities() -> Vec<(String, zext_capability_t)> {
    REVISION_H
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("#define ZEXT_CAP_")?;
            let (name, value) = rest.split_once(' ')?;
            Some((name.to_owned(), typed_value(value.trim())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::{Z_EINVAL, Z_ERR_NULL};

    fn macro_name(id: &str) -> String {
        id.to_uppercase().replace('-', "_")
    }

    /// The header's revision and major are this crate's. Turned red by a move of
    /// `WZ_CAPI_PICO_ABI_REVISION` without `ZEXT_ABI_REVISION`, or the other way round.
    #[test]
    fn the_header_states_this_crates_revision_and_major() {
        assert_eq!(
            defined(REVISION_H, "ZEXT_ABI_REVISION"),
            Some(WZ_CAPI_PICO_ABI_REVISION.to_string().as_str())
        );
        assert_eq!(
            defined(REVISION_H, "ZEXT_ABI_MAJOR"),
            Some(WZ_CAPI_PICO_ABI_MAJOR.to_string().as_str())
        );
    }

    /// The numbers are stated once, in the generated header, which `zext/version.h` includes.
    /// Turned red by a number written into `zext/version.h` again, or by its include dropped.
    #[test]
    fn the_numbers_are_stated_once_in_the_generated_header() {
        assert!(VERSION_H
            .lines()
            .any(|line| line == "#include \"revision.h\""));
        for name in ["ZEXT_ABI_MAJOR", "ZEXT_ABI_REVISION"] {
            assert_eq!(defined(VERSION_H, name), None, "{name}");
            assert!(defined(REVISION_H, name).is_some(), "{name}");
        }
        assert!(!VERSION_H.contains("#define ZEXT_CAP_"));
        assert!(REVISION_H.contains("#define ZEXT_CAP_"));
    }

    /// Each layout bit of the header is the stamp's switch at that index, the pointer the bit after
    /// them, and this crate's constant of the same name. Turned red by a reordered
    /// `LAYOUT_SWITCHES` or a header bit that names another switch.
    #[test]
    fn the_header_layout_bits_are_the_stamps_switches_in_order() {
        let ours = [
            ZEXT_LAYOUT_MULTI_THREAD,
            ZEXT_LAYOUT_UNSTABLE_API,
            ZEXT_LAYOUT_LOCAL_SUBSCRIBER,
            ZEXT_LAYOUT_LOCAL_QUERYABLE,
            ZEXT_LAYOUT_ADMIN_SPACE,
        ];
        for (index, ((key, _), bit)) in LAYOUT_SWITCHES.iter().zip(ours).enumerate() {
            let name = format!("ZEXT_LAYOUT_{}", key.to_uppercase());
            let stated = defined(VERSION_H, &name).unwrap_or_else(|| panic!("{name} is defined"));
            assert_eq!(typed_value(stated), 1 << index, "{name}");
            assert_eq!(bit, 1 << index, "{name}");
        }
        let pointer = defined(VERSION_H, "ZEXT_LAYOUT_POINTER_64").expect("the pointer bit");
        assert_eq!(typed_value(pointer), 1 << LAYOUT_SWITCHES.len());
        assert_eq!(ZEXT_LAYOUT_POINTER_64, 1 << LAYOUT_SWITCHES.len());
    }

    /// The header names no engine: the struct's last word is reserved, and no type or constant
    /// tells a program what runs its sessions. Turned red by an engine type, constant or member
    /// written into `zext/version.h` again.
    #[test]
    fn the_header_names_no_engine() {
        assert!(!VERSION_H.contains("zext_engine_t"));
        assert!(!VERSION_H.contains("ZEXT_ENGINE_"));
        let body = VERSION_H
            .split_once("typedef struct zext_version_info_t {")
            .and_then(|(_, rest)| rest.split_once("} zext_version_info_t;"))
            .map(|(body, _)| body)
            .expect("the struct's definition");
        let members: Vec<&str> = body
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        assert_eq!(
            members,
            [
                "size_t struct_size;",
                "uint32_t abi_major;",
                "uint32_t revision;",
                "zext_layout_t layout;",
                "uint8_t reserved[4]; /* zero */",
            ]
        );
    }

    /// The capabilities the tree's pending records add (`docs/abi/pending`), which the landing that
    /// files a record numbers: none of a source with no record pending, or without the directory.
    fn awaiting_a_number() -> Vec<String> {
        let pending = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/abi/pending");
        let records = std::fs::read_dir(pending).into_iter().flatten().flatten();
        let mut added = Vec::new();
        for record in records {
            let text = std::fs::read_to_string(record.path()).expect("a record is read");
            let adds = text.split_once("\nadds = [");
            let names = adds.and_then(|(_, rest)| rest.split_once(']'));
            let names = names.map_or("", |(names, _)| names).split('"');
            added.extend(names.skip(1).step_by(2).map(macro_name));
        }
        added
    }

    /// Every capability of the catalog the pico ABI exports has one id in the header, but one a
    /// pending record adds, and no id names anything else: the ids are unique and none is 0. Turned
    /// red by a capability added to `deploy/wz-config.toml` with neither its `ZEXT_CAP_*` nor a
    /// record that adds it, or an id given twice.
    #[test]
    fn every_pico_capability_of_the_catalog_has_one_id() {
        const ITEMS: &str = include_str!("../../wz-conformance-build/src/items_generated.rs");
        let table = ITEMS
            .split_once("pub const CAPABILITIES")
            .and_then(|(_, rest)| rest.split_once("];"))
            .map(|(table, _)| table)
            .expect("the catalog's table of capabilities");
        let mut catalog: Vec<String> = table
            .lines()
            .filter_map(|line| {
                let rest = line.trim().strip_prefix("(\"")?;
                let (id, abis) = rest.split_once('"')?;
                abis.contains("\"pico\"").then(|| macro_name(id))
            })
            .collect();
        let declared = header_capabilities();
        let mut names: Vec<String> = declared.iter().map(|(name, _)| name.clone()).collect();
        let mut ids: Vec<zext_capability_t> = declared.iter().map(|(_, id)| *id).collect();
        assert!(catalog.len() > 90, "the table was read: {}", catalog.len());
        let awaiting = awaiting_a_number();
        catalog.retain(|name| names.contains(name) || !awaiting.contains(name));
        catalog.sort();
        names.sort();
        assert_eq!(names, catalog);
        assert!(!ids.contains(&0), "0 is no capability");
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), declared.len(), "an id is given once");
    }

    /// A struct of this build's size is written whole and told so, its reserved bytes zero
    /// whatever the program left there. Turned red by a door that leaves the reserved bytes as they
    /// were or writes anything but zero into them.
    #[test]
    fn the_door_writes_which_library_this_is() {
        let mut info = zext_version_info_t {
            struct_size: size_of::<zext_version_info_t>(),
            abi_major: 0,
            revision: 0,
            layout: 0,
            reserved: [0xFF; core::mem::size_of::<usize>() - 4],
        };
        // SAFETY: `info` is a live struct of its stated size.
        assert_eq!(unsafe { zext_library_get_version_info(&mut info) }, Z_OK);
        assert_eq!(
            info,
            zext_version_info_t {
                struct_size: size_of::<zext_version_info_t>(),
                abi_major: WZ_CAPI_PICO_ABI_MAJOR,
                revision: WZ_CAPI_PICO_ABI_REVISION,
                layout: LAYOUT,
                reserved: [0; core::mem::size_of::<usize>() - 4],
            }
        );
    }

    /// The layout answered is the build's: each switch's bit set exactly when its feature is on,
    /// the pointer bit by the target. Turned red by a bit taken from the wrong switch.
    #[test]
    fn the_layout_is_this_builds() {
        let switches = [
            (ZEXT_LAYOUT_MULTI_THREAD, cfg!(feature = "multi-thread")),
            (ZEXT_LAYOUT_UNSTABLE_API, cfg!(feature = "unstable-api")),
            (
                ZEXT_LAYOUT_LOCAL_SUBSCRIBER,
                cfg!(feature = "locality-options-sub"),
            ),
            (
                ZEXT_LAYOUT_LOCAL_QUERYABLE,
                cfg!(feature = "locality-options-query"),
            ),
            (ZEXT_LAYOUT_ADMIN_SPACE, cfg!(feature = "admin-space")),
            (ZEXT_LAYOUT_POINTER_64, size_of::<usize>() == 8),
        ];
        for (bit, on) in switches {
            assert_eq!(LAYOUT & bit != 0, on, "bit {bit:#x}");
        }
        assert_eq!(LAYOUT & !0x3f, 0, "no bit beyond the six");
    }

    /// A program newer than this library hands a longer struct: this build's fields are written,
    /// `struct_size` says how many bytes, and the bytes past them stay the program's.
    #[test]
    fn a_longer_struct_keeps_its_tail() {
        #[repr(C)]
        struct Later {
            info: zext_version_info_t,
            later: u64,
        }
        let mut held = Later {
            info: zext_version_info_t {
                struct_size: size_of::<Later>(),
                abi_major: 0,
                revision: 0,
                layout: 0,
                reserved: [0; core::mem::size_of::<usize>() - 4],
            },
            later: 0xA5A5,
        };
        // SAFETY: `held` holds `struct_size` bytes from its first field on.
        let code = unsafe { zext_library_get_version_info(core::ptr::addr_of_mut!(held).cast()) };
        assert_eq!(code, Z_OK);
        assert_eq!(held.info.struct_size, size_of::<zext_version_info_t>());
        assert_eq!(held.info.revision, WZ_CAPI_PICO_ABI_REVISION);
        assert_eq!(held.later, 0xA5A5);
    }

    /// A struct a byte short is refused untouched, and a null one as null. Turned red by a door
    /// that writes before it reads the size.
    #[test]
    fn a_short_or_null_struct_is_refused() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_version_info_t, _>(
            |at| {
                // SAFETY: the helper hands a live struct of this build's size.
                unsafe { zext_library_get_version_info(at) }
            },
            Z_EINVAL,
        );
        // SAFETY: a null pointer is the case under test.
        assert_eq!(
            unsafe { zext_library_get_version_info(core::ptr::null_mut()) },
            Z_ERR_NULL
        );
    }
}
