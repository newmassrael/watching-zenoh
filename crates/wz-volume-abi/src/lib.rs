// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The C ABI of a storage volume a host loads as a library.
//!
//! `wz-library-abi` states what every loaded library shares: the entry, the gate, tables that grow at
//! their end, and the values that cross. This crate states what a volume is: its table
//! ([`VolumeTable`]) and the two records that cross with it ([`StoreConfig`], [`StoredEntry`]).
//!
//! # A volume and its stores
//!
//! The host opens a volume with its configuration ([`VolumeTable::open`]), has it make a store for
//! each storage mounted on it ([`VolumeTable::create_store`]), and closes it once the last of them
//! was dropped. One library may be open as several volumes at once, each with its own
//! configuration, so a volume keeps what it knows in its instance and not in a `static`.
//!
//! # Threads
//!
//! The volume and each of its stores is an instance. Calls on one instance never overlap, and come
//! from any thread. Calls on two may overlap, a volume and a store of it included.
//!
//! # Records
//!
//! A record says its size in its first field and is read as a table is, with
//! [`wz_library_abi::read_sized`]. What it points at is lent for the call it is handed in: neither
//! side frees the other's memory, and what a store holds it tells one record at a time.

#![no_std]

#[cfg(test)]
use wz_test_panics as _;

use core::ffi::c_int;
use core::mem::{offset_of, size_of};

use wz_library_abi::{Entry, HostTable, Instance, Line, Sink, Table, Text};

/// The symbol a volume's library exports, NUL-terminated for `dlsym`.
///
/// It is not the plugin's, so one library may be both, and neither host reads the other's table.
pub const ENTRY_SYMBOL: &[u8] = b"wz_volume_entry\0";

/// The major of this ABI ([`Table::MAJOR`]).
pub const ABI_MAJOR: u32 = 1;
/// The minor of this ABI ([`Table::MINOR`]).
pub const ABI_MINOR: u32 = 0;

/// The signature of [`ENTRY_SYMBOL`].
///
/// # Safety
/// It answers the address of an entry that lives as long as the library is loaded, whose table does
/// too, and does nothing else: the host calls it before the gate.
pub type EntryFn = unsafe extern "C" fn() -> *const Entry<VolumeTable>;

/// The key was not there and now is.
pub const INSERTED: c_int = 1;
/// The key was there and has the value now.
pub const REPLACED: c_int = 2;
/// The key is not there.
pub const DELETED: c_int = 3;

/// What is stored is gone with the process.
pub const PERSISTENCE_VOLATILE: u32 = 0;
/// What is stored survives a restart, its metadata with it.
pub const PERSISTENCE_DURABLE: u32 = 1;

/// One value for each key.
pub const HISTORY_LATEST: u32 = 0;
/// Every version of each key.
pub const HISTORY_ALL: u32 = 1;

/// What a volume promises of what it stores.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeCapability {
    /// [`PERSISTENCE_VOLATILE`] or [`PERSISTENCE_DURABLE`]. Any other is read as volatile: a host
    /// that trusts it wrongly loses data.
    pub persistence: u32,
    /// [`HISTORY_LATEST`] or [`HISTORY_ALL`]. Any other is read as the latest.
    pub history: u32,
}

/// What a store is made for.
///
/// The key expression and the prefix are there for a volume that lays its medium out by them. The
/// storage above the volume applies them: a key reaches the store with its prefix taken off.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct StoreConfig {
    /// The size of the record as its writer knows it.
    pub size: u32,
    /// The storage's name, of which its manager has one.
    pub name: Text,
    /// The key expression the storage is mounted on.
    pub key_expr: Text,
    /// The prefix taken off a key, not stated where there is none.
    pub strip_prefix: Text,
}

/// One value, or the key of one to delete, whichever way it crosses.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct StoredEntry {
    /// The size of the record as its writer knows it.
    pub size: u32,
    /// Whether the value has an encoding: 0 for none, which is not an encoding whose id is 0.
    pub has_encoding: c_int,
    /// The encoding's id and flag as they are packed on the wire.
    pub encoding_packed_id: u32,
    /// The time of the version's timestamp, in the 64 bits of NTP.
    pub ts_time: u64,
    /// The key in the store, not stated for the value of the storage's own prefix.
    pub key: Text,
    /// The first byte of the value. It may be null where `payload_len` is 0.
    pub payload: *const u8,
    /// How many bytes the value has.
    pub payload_len: usize,
    /// The encoding's schema, not stated where there is none. Its bytes are what the publisher sent
    /// and need not be UTF-8.
    pub encoding_schema: Text,
    /// The first byte of the id in the version's timestamp. It may be null where `ts_zid_len` is 0.
    pub ts_zid: *const u8,
    /// How many bytes the id has.
    pub ts_zid_len: usize,
}

/// A volume's calls. A host refuses a library that offers one of the first shape's null.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VolumeTable {
    /// The name a storage's configuration gives the volume it is to be mounted on.
    pub id: Text,
    /// The volume's name for a person.
    pub name: Text,
    /// The volume's version.
    pub version: Text,
    /// The version with the build it is of, not stated where the volume has none to tell.
    pub long_version: Text,
    /// Opens a volume with `config`, which is not stated where the operator gave none, and writes its
    /// instance to `out`. Any answer but `OK` refuses, with the reason said to `why`; there is then
    /// no instance, and nothing to close.
    ///
    /// `host` stands until [`Self::close`] of the instance has returned.
    pub open: Option<
        unsafe extern "C" fn(
            host: *const HostTable,
            config: Text,
            why: Sink<Line>,
            out: *mut Instance,
        ) -> c_int,
    >,
    /// Closes the volume. Called once for each that opened, after the last of its stores was dropped.
    pub close: Option<unsafe extern "C" fn(volume: Instance)>,
    /// What the open volume promises.
    pub capability: Option<unsafe extern "C" fn(volume: Instance) -> VolumeCapability>,
    /// Makes a store and writes its instance to `out`, or refuses as [`Self::open`] does.
    pub create_store: Option<
        unsafe extern "C" fn(
            volume: Instance,
            config: *const StoreConfig,
            why: Sink<Line>,
            out: *mut Instance,
        ) -> c_int,
    >,
    /// Stores the value and answers [`INSERTED`] or [`REPLACED`]. Any other answer says that nothing
    /// was stored.
    ///
    /// A volume compares no timestamps: the storage above it has already chosen the newer value.
    pub store_put:
        Option<unsafe extern "C" fn(store: Instance, entry: *const StoredEntry) -> c_int>,
    /// Deletes the key and answers [`DELETED`], for one that is not there too. Any other answer says
    /// that it is still there. Of the record, the key and the timestamp count.
    pub store_delete:
        Option<unsafe extern "C" fn(store: Instance, entry: *const StoredEntry) -> c_int>,
    /// Tells every value the store holds, and answers `OK` when it told them all. A host serves after
    /// a restart what is told here.
    pub store_entries:
        Option<unsafe extern "C" fn(store: Instance, to: Sink<StoredEntry>) -> c_int>,
    /// Drops the store, not what it holds. Called once for each that was made.
    pub store_drop: Option<unsafe extern "C" fn(store: Instance)>,
    /// Says to `to` what the volume states of itself, as `of` asks. A host asks `STATUS_SPACE` of
    /// `wz-library-abi`, of the volume's own key alone: `query` and `root` are not stated, and the
    /// answer is one line under no key, whose value is JSON. An answer other than `OK` says nothing,
    /// which is how a volume answers an `of` it does not know.
    ///
    /// Where it is none or says nothing, the space has what the volume promises
    /// ([`Self::capability`]). The first shape ends before it.
    pub status: Option<
        unsafe extern "C" fn(
            volume: Instance,
            of: u32,
            query: Text,
            root: Text,
            to: Sink<Line>,
        ) -> c_int,
    >,
}

// SAFETY: `repr(C)`, every field a `Text` or an `Option` of a function pointer, and the first shape
// ends with `store_drop`.
unsafe impl Table for VolumeTable {
    const MAJOR: u32 = ABI_MAJOR;
    const MINOR: u32 = ABI_MINOR;
    const FIRST_SIZE: u32 = (16 * WORD) as u32;

    fn begin(
        &self,
    ) -> Option<
        unsafe extern "C" fn(
            host: *const HostTable,
            config: Text,
            why: Sink<Line>,
            out: *mut Instance,
        ) -> c_int,
    > {
        self.open
    }

    fn end(&self) -> Option<unsafe extern "C" fn(instance: Instance)> {
        self.close
    }

    unsafe fn missing(&self) -> Option<&'static str> {
        // SAFETY: the caller's contract, of the table's own texts.
        let unread = |text: Text| unsafe { text.as_str() }.is_none();
        [
            ("id", unread(self.id)),
            ("name", unread(self.name)),
            ("version", unread(self.version)),
            (
                "long_version",
                !self.long_version.ptr.is_null() && unread(self.long_version),
            ),
            ("open", self.open.is_none()),
            ("close", self.close.is_none()),
            ("capability", self.capability.is_none()),
            ("create_store", self.create_store.is_none()),
            ("store_put", self.store_put.is_none()),
            ("store_delete", self.store_delete.is_none()),
            ("store_entries", self.store_entries.is_none()),
            ("store_drop", self.store_drop.is_none()),
        ]
        .into_iter()
        .find_map(|(field, missing)| missing.then_some(field))
    }
}

/// The width of a pointer, of which the table is made.
const WORD: usize = size_of::<usize>();

// The places both sides count on. They hold for as long as the major does: a field is added behind
// the last.
const _: () = {
    assert!(offset_of!(VolumeTable, id) == 0);
    assert!(offset_of!(VolumeTable, name) == 2 * WORD);
    assert!(offset_of!(VolumeTable, version) == 4 * WORD);
    assert!(offset_of!(VolumeTable, long_version) == 6 * WORD);
    assert!(offset_of!(VolumeTable, open) == 8 * WORD);
    assert!(offset_of!(VolumeTable, close) == 9 * WORD);
    assert!(offset_of!(VolumeTable, capability) == 10 * WORD);
    assert!(offset_of!(VolumeTable, create_store) == 11 * WORD);
    assert!(offset_of!(VolumeTable, store_put) == 12 * WORD);
    assert!(offset_of!(VolumeTable, store_delete) == 13 * WORD);
    assert!(offset_of!(VolumeTable, store_entries) == 14 * WORD);
    assert!(offset_of!(VolumeTable, store_drop) == 15 * WORD);
    assert!(offset_of!(VolumeTable, status) == 16 * WORD);
    assert!(size_of::<VolumeTable>() == 17 * WORD);

    assert!(offset_of!(StoreConfig, size) == 0);
    assert!(offset_of!(StoreConfig, name) == WORD);
    assert!(offset_of!(StoreConfig, key_expr) == 3 * WORD);
    assert!(offset_of!(StoreConfig, strip_prefix) == 5 * WORD);
    assert!(size_of::<StoreConfig>() == 7 * WORD);

    assert!(offset_of!(StoredEntry, size) == 0);
    assert!(offset_of!(StoredEntry, has_encoding) == 4);
    assert!(offset_of!(StoredEntry, encoding_packed_id) == 8);
    // The pointers follow, wherever this target aligns 64 bits, with no padding behind them.
    let pointers = offset_of!(StoredEntry, ts_time) + 8;
    assert!(offset_of!(StoredEntry, key) == pointers);
    assert!(offset_of!(StoredEntry, payload) == pointers + 2 * WORD);
    assert!(offset_of!(StoredEntry, payload_len) == pointers + 3 * WORD);
    assert!(offset_of!(StoredEntry, encoding_schema) == pointers + 4 * WORD);
    assert!(offset_of!(StoredEntry, ts_zid) == pointers + 6 * WORD);
    assert!(offset_of!(StoredEntry, ts_zid_len) == pointers + 7 * WORD);
    assert!(size_of::<StoredEntry>() == pointers + 8 * WORD);
};

#[cfg(test)]
mod tests;
