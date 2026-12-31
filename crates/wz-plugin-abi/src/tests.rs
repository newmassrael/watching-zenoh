// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use core::ffi::c_char;
use core::mem::align_of;
use core::ptr;

use wz_library_abi::{Compatibility, Entry, ERR};

use super::*;

/// The table this ABI had before it had a first shape: five calls, and none of them a `Text`.
#[repr(C)]
struct TableOfBefore {
    id: unsafe extern "C" fn() -> *const c_char,
    name: unsafe extern "C" fn() -> *const c_char,
    version: unsafe extern "C" fn() -> *const c_char,
    start: unsafe extern "C" fn(*const c_char) -> c_int,
    stop: unsafe extern "C" fn() -> c_int,
}

/// The entry of that table, whose fields are where an `Entry` has them.
#[repr(C)]
struct EntryOfBefore {
    abi_major: u32,
    abi_minor: u32,
    vtable_size: u32,
    vtable_align: u32,
    vtable: *const TableOfBefore,
}

// Smaller than the first shape at either width, whichever this is built for.
const _: () = {
    assert!(size_of::<TableOfBefore>() == size_of::<[usize; 5]>());
    assert!(<PluginTable as Table>::FIRST_SIZE as usize == size_of::<[usize; 8]>());
    assert!(size_of::<TableOfBefore>() < <PluginTable as Table>::FIRST_SIZE as usize);
    assert!(size_of::<EntryOfBefore>() == size_of::<Entry<PluginTable>>());
    assert!(align_of::<EntryOfBefore>() == align_of::<Entry<PluginTable>>());
};

/// A library of before the first shape is refused by the size of its table, before the table is
/// looked at: the address it states is nobody's.
///
/// Turned red by a first size no larger than the old table's.
#[test]
fn a_library_of_before_the_first_shape_is_refused_by_its_size() {
    let before = EntryOfBefore {
        abi_major: 1,
        abi_minor: 0,
        vtable_size: size_of::<TableOfBefore>() as u32,
        vtable_align: align_of::<TableOfBefore>() as u32,
        vtable: ptr::without_provenance(1),
    };
    // SAFETY: the old entry has the size and alignment of the new, and every byte the new one takes
    // of it is an integer's or an address's.
    let entry = unsafe { &*ptr::from_ref(&before).cast::<Entry<PluginTable>>() };
    assert_eq!(
        entry.compatibility(),
        Compatibility::TableTooSmall {
            first: <PluginTable as Table>::FIRST_SIZE,
            library: before.vtable_size,
        }
    );
}

/// Turned red by an entry that states numbers its own gate refuses.
#[test]
fn a_matching_plugin_passes() {
    let entry = Entry::<PluginTable>::new(ptr::null());
    assert_eq!(entry.compatibility(), Compatibility::Ok);
    assert_eq!((entry.abi_major, entry.abi_minor), (ABI_MAJOR, ABI_MINOR));
}

unsafe extern "C" fn no_start(
    _host: *const HostTable,
    _config: Text,
    _why: Sink<Line>,
    _out: *mut Instance,
) -> c_int {
    ERR
}

unsafe extern "C" fn no_stop(_plugin: Instance) {}

/// Every field a host needs is named when the library leaves it none, and a table that has them all
/// is missing nothing, its long version being its own to state.
///
/// Turned red by a field `missing` does not look at.
#[test]
fn a_field_a_host_needs_is_named_when_it_is_none() {
    let whole = PluginTable {
        name: Text::from_static("name"),
        version: Text::from_static("1"),
        long_version: Text::NONE,
        start: Some(no_start),
        stop: Some(no_stop),
        status: None,
        config_check: None,
    };
    let garbled = Text {
        ptr: b"\xff".as_ptr(),
        len: 1,
    };
    let without = [
        (
            "name",
            PluginTable {
                name: Text::NONE,
                ..whole
            },
        ),
        (
            "version",
            PluginTable {
                version: garbled,
                ..whole
            },
        ),
        (
            "long_version",
            PluginTable {
                long_version: garbled,
                ..whole
            },
        ),
        (
            "start",
            PluginTable {
                start: None,
                ..whole
            },
        ),
        (
            "stop",
            PluginTable {
                stop: None,
                ..whole
            },
        ),
    ];
    // SAFETY: every text of these tables is `static`.
    unsafe {
        assert_eq!(whole.missing(), None);
        for (field, table) in without {
            assert_eq!(table.missing(), Some(field));
        }
    }
}
