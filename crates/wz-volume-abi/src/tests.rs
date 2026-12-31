// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use core::ffi::{c_char, c_int, c_void};
use core::mem::{align_of, size_of};
use core::ptr;

use wz_library_abi::{Compatibility, Entry, ERR, OK};

use super::*;

/// The table this ABI had before it had a first shape: ten calls, and none of them a `Text`.
#[repr(C)]
struct TableOfBefore {
    id: unsafe extern "C" fn() -> *const c_char,
    name: unsafe extern "C" fn() -> *const c_char,
    version: unsafe extern "C" fn() -> *const c_char,
    capability: unsafe extern "C" fn() -> VolumeCapability,
    configure: unsafe extern "C" fn(*const c_char) -> c_int,
    create_store: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    store_put: unsafe extern "C" fn(*mut c_void, *const c_void) -> c_int,
    store_delete: unsafe extern "C" fn(*mut c_void, *const c_void) -> c_int,
    store_entries: unsafe extern "C" fn(*mut c_void, *const c_void, *mut c_void) -> c_int,
    store_drop: unsafe extern "C" fn(*mut c_void),
}

/// The entry of that table, whose first four fields are where an `Entry` has them.
#[repr(C)]
struct EntryOfBefore {
    abi_major: u32,
    abi_minor: u32,
    vtable_size: u32,
    vtable_align: u32,
    entry_size: u32,
    entry_align: u32,
    vtable: *const TableOfBefore,
}

// Smaller than the first shape at either width, whichever this is built for.
const _: () = {
    assert!(size_of::<TableOfBefore>() == size_of::<[usize; 10]>());
    assert!(<VolumeTable as Table>::FIRST_SIZE as usize == size_of::<[usize; 16]>());
    assert!(size_of::<TableOfBefore>() < <VolumeTable as Table>::FIRST_SIZE as usize);
    assert!(size_of::<EntryOfBefore>() >= size_of::<Entry<VolumeTable>>());
    assert!(align_of::<EntryOfBefore>() >= align_of::<Entry<VolumeTable>>());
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
        entry_size: 72,
        entry_align: 8,
        vtable: ptr::without_provenance(1),
    };
    // SAFETY: the old entry is at least as large and as aligned as the new, and every byte the new
    // one takes of it is an integer's or an address's.
    let entry = unsafe { &*ptr::from_ref(&before).cast::<Entry<VolumeTable>>() };
    assert_eq!(
        entry.compatibility(),
        Compatibility::TableTooSmall {
            first: <VolumeTable as Table>::FIRST_SIZE,
            library: before.vtable_size,
        }
    );
}

/// Turned red by an entry that states numbers its own gate refuses.
#[test]
fn a_matching_volume_passes() {
    let entry = Entry::<VolumeTable>::new(ptr::null());
    assert_eq!(entry.compatibility(), Compatibility::Ok);
    assert_eq!((entry.abi_major, entry.abi_minor), (ABI_MAJOR, ABI_MINOR));
}

/// Turned red by the plugin's symbol, which would have one library's table read as the other's, or by
/// one `dlsym` cannot take.
#[test]
fn the_entry_symbol_differs_from_the_plugin_abis() {
    assert_ne!(ENTRY_SYMBOL, b"wz_plugin_entry\0");
    assert_eq!(ENTRY_SYMBOL.last(), Some(&0));
}

/// Turned red by an answer to a write that a host could take for another, or for a refusal.
#[test]
fn the_insertion_result_codes_are_distinct_and_non_error() {
    let codes = [OK, ERR, INSERTED, REPLACED, DELETED];
    for (at, code) in codes.iter().enumerate() {
        assert!(!codes[at + 1..].contains(code), "{code} is said twice");
    }
}
unsafe extern "C" fn no_open(
    _host: *const HostTable,
    _config: Text,
    _why: Sink<Line>,
    _out: *mut Instance,
) -> c_int {
    ERR
}

unsafe extern "C" fn no_store(
    _volume: Instance,
    _config: *const StoreConfig,
    _why: Sink<Line>,
    _out: *mut Instance,
) -> c_int {
    ERR
}

unsafe extern "C" fn no_capability(_volume: Instance) -> VolumeCapability {
    VolumeCapability {
        persistence: PERSISTENCE_VOLATILE,
        history: HISTORY_LATEST,
    }
}

unsafe extern "C" fn no_write(_store: Instance, _entry: *const StoredEntry) -> c_int {
    ERR
}

unsafe extern "C" fn no_entries(_store: Instance, _to: Sink<StoredEntry>) -> c_int {
    ERR
}

unsafe extern "C" fn no_end(_instance: Instance) {}

/// Every field a host needs is named when the library leaves it none, and a table that has them all
/// is missing nothing, its long version being its own to state.
///
/// Turned red by a field `missing` does not look at.
#[test]
fn a_field_a_host_needs_is_named_when_it_is_none() {
    let whole = VolumeTable {
        id: Text::from_static("id"),
        name: Text::from_static("name"),
        version: Text::from_static("1"),
        long_version: Text::NONE,
        open: Some(no_open),
        close: Some(no_end),
        capability: Some(no_capability),
        create_store: Some(no_store),
        store_put: Some(no_write),
        store_delete: Some(no_write),
        store_entries: Some(no_entries),
        store_drop: Some(no_end),
        status: None,
    };
    let without = [
        (
            "id",
            VolumeTable {
                id: Text::NONE,
                ..whole
            },
        ),
        (
            "name",
            VolumeTable {
                name: Text::NONE,
                ..whole
            },
        ),
        (
            "version",
            VolumeTable {
                version: Text::NONE,
                ..whole
            },
        ),
        (
            "open",
            VolumeTable {
                open: None,
                ..whole
            },
        ),
        (
            "close",
            VolumeTable {
                close: None,
                ..whole
            },
        ),
        (
            "capability",
            VolumeTable {
                capability: None,
                ..whole
            },
        ),
        (
            "create_store",
            VolumeTable {
                create_store: None,
                ..whole
            },
        ),
        (
            "store_put",
            VolumeTable {
                store_put: None,
                ..whole
            },
        ),
        (
            "store_delete",
            VolumeTable {
                store_delete: None,
                ..whole
            },
        ),
        (
            "store_entries",
            VolumeTable {
                store_entries: None,
                ..whole
            },
        ),
        (
            "store_drop",
            VolumeTable {
                store_drop: None,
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
        let garbled = Text {
            ptr: b"\xff".as_ptr(),
            len: 1,
        };
        let garbled = VolumeTable {
            long_version: garbled,
            ..whole
        };
        assert_eq!(garbled.missing(), Some("long_version"));
    }
}
