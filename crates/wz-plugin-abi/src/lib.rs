// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The C ABI of a plugin a node loads as a library.
//!
//! `wz-library-abi` states what every loaded library shares: the entry, the gate, tables that grow at
//! their end, and the values that cross. This crate states what a plugin is: its table
//! ([`PluginTable`]).
//!
//! # A plugin and its instances
//!
//! The node starts the plugin with its document of the `plugins` section ([`PluginTable::start`]) and
//! stops it when the section names it no more or the node closes ([`PluginTable::stop`]). A library is
//! in a process once, however many nodes of it load it, so a plugin keeps what it knows in its
//! instance and not in a `static`.
//!
//! # Threads
//!
//! Calls on one instance never overlap, and come from any thread. Calls on two may overlap. A thread
//! the plugin starts of its own is over before `stop` returns: the host's table it would call goes
//! after that.

#![no_std]

#[cfg(test)]
use wz_test_panics as _;

use core::ffi::c_int;
use core::mem::{offset_of, size_of};

use wz_library_abi::{Entry, HostTable, Instance, Line, Sink, Table, Text};

/// The symbol a plugin's library exports, NUL-terminated for `dlsym`.
pub const ENTRY_SYMBOL: &[u8] = b"wz_plugin_entry\0";

/// The major of this ABI ([`Table::MAJOR`]).
pub const ABI_MAJOR: u32 = 1;
/// The minor of this ABI ([`Table::MINOR`]).
pub const ABI_MINOR: u32 = 0;

/// The signature of [`ENTRY_SYMBOL`].
///
/// # Safety
/// It answers the address of an entry that lives as long as the library is loaded, whose table does
/// too, and does nothing else: the host calls it before the gate.
pub type EntryFn = unsafe extern "C" fn() -> *const Entry<PluginTable>;

/// A plugin's names and calls. A host refuses a library that offers `start` or `stop` null.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PluginTable {
    /// The plugin's name. The key it is known by on a node is the one its section gives it.
    pub name: Text,
    /// The plugin's version.
    pub version: Text,
    /// The version with the build it is of, not stated where the plugin has none to tell. Upstream's
    /// plugins state `v` and the git description of their build
    /// (`plugins/zenoh-plugin-trait/src/vtable.rs` @ `pub plugin_long_version`).
    pub long_version: Text,
    /// Starts the plugin with `config`, its document of the `plugins` section as JSON, and writes its
    /// instance to `out`. Any answer but `OK` refuses, with the reason said to `why`; there is then
    /// no instance, and nothing to stop.
    ///
    /// `host` stands until [`Self::stop`] of the instance has returned.
    pub start: Option<
        unsafe extern "C" fn(
            host: *const HostTable,
            config: Text,
            why: Sink<Line>,
            out: *mut Instance,
        ) -> c_int,
    >,
    /// Stops the plugin. Called once for each that started.
    pub stop: Option<unsafe extern "C" fn(plugin: Instance)>,
    /// Says to `to` what the plugin states of itself, as `of` asks: `STATUS_REPORT`, `STATUS_PLUGINS`
    /// or `STATUS_SPACE` of `wz-library-abi`. Each value is JSON. `query` is the key expression that is
    /// asked, which spares a plugin what it does not name: the host leaves that out. `root` is the
    /// key the plugin's part of the space hangs off. Each is not stated where `of` has no use for it.
    ///
    /// An answer other than `OK` says nothing, which is how a plugin answers an `of` it does not
    /// know. The host leaves out a line that is not as `of` has it.
    ///
    /// None where the plugin states nothing of itself. The first shape ends before it.
    pub status: Option<
        unsafe extern "C" fn(
            plugin: Instance,
            of: u32,
            query: Text,
            root: Text,
            to: Sink<Line>,
        ) -> c_int,
    >,
    /// Asks the plugin whether it takes a change of its document while it runs, before the change
    /// lands. `path` is where below the document it is, and `current` and `new` are the document
    /// before it and after, as JSON.
    ///
    /// `OK` with nothing said takes it. `OK` with one line would rather hold the document that is the
    /// line's value, a JSON object. Any other answer refuses the change, which then does not land,
    /// with the reason said to `to`.
    ///
    /// None where the plugin takes no change while it runs: each is refused.
    pub config_check: Option<
        unsafe extern "C" fn(
            plugin: Instance,
            path: Text,
            current: Text,
            new: Text,
            to: Sink<Line>,
        ) -> c_int,
    >,
}

// SAFETY: `repr(C)`, every field a `Text` or an `Option` of a function pointer, and the first shape
// ends with `stop`.
unsafe impl Table for PluginTable {
    const MAJOR: u32 = ABI_MAJOR;
    const MINOR: u32 = ABI_MINOR;
    const FIRST_SIZE: u32 = (8 * WORD) as u32;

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
        self.start
    }

    fn end(&self) -> Option<unsafe extern "C" fn(instance: Instance)> {
        self.stop
    }

    unsafe fn missing(&self) -> Option<&'static str> {
        // SAFETY: the caller's contract, of the table's own texts.
        let unread = |text: Text| unsafe { text.as_str() }.is_none();
        [
            ("name", unread(self.name)),
            ("version", unread(self.version)),
            (
                "long_version",
                !self.long_version.ptr.is_null() && unread(self.long_version),
            ),
            ("start", self.start.is_none()),
            ("stop", self.stop.is_none()),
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
    assert!(offset_of!(PluginTable, name) == 0);
    assert!(offset_of!(PluginTable, version) == 2 * WORD);
    assert!(offset_of!(PluginTable, long_version) == 4 * WORD);
    assert!(offset_of!(PluginTable, start) == 6 * WORD);
    assert!(offset_of!(PluginTable, stop) == 7 * WORD);
    assert!(offset_of!(PluginTable, status) == 8 * WORD);
    assert!(offset_of!(PluginTable, config_check) == 9 * WORD);
    assert!(size_of::<PluginTable>() == 10 * WORD);
};

#[cfg(test)]
mod tests;
