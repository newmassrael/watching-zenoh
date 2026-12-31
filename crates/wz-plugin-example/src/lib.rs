// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A real loadable plugin, written the way a third party would write one.
//!
//! Its whole dependency list is the ABI's two crates: `wz-library-abi`, which every loaded library
//! shares, and `wz-plugin-abi`. That is the demonstration: they are sufficient to author a plugin,
//! with no session, no runtime and no wz internals behind it. If this file ever needs another wz
//! crate to compile, the ABI has leaked and the leak is the bug.
//!
//! Its version and long version are the ones upstream's plugins state
//! (`plugins/zenoh-plugin-trait/src/plugin.rs` @ `macro_rules! plugin_version` and
//! `macro_rules! plugin_long_version`): the crate's version, and `v` with what `git describe` answers
//! of the build, which the build script asks.
//!
//! What it does is what a test can see: it says to the host's log that it started and that it stopped,
//! with the `greeting` its document states, and refuses a document that states `"refuse": true`, so
//! a host's way with a plugin that will not start is one a test can take.

#[cfg(test)]
use wz_test_panics as _;

use std::ffi::c_int;

use wz_library_abi::{
    read_sized, Entry, HostTable, Instance, Line, Sink, Text, ERR, LOG_INFO, LOG_WARN, OK,
};
use wz_plugin_abi::PluginTable;

/// One started plugin. The host may start several of one library, each with a document of its own.
struct Plugin {
    /// The host's table, which stands until the plugin is stopped.
    host: *const HostTable,
    greeting: String,
}

/// Writes one line to the host's log.
///
/// # Safety
/// `host` is the table the host hands `start`, of a plugin that is not stopped.
unsafe fn tell(host: *const HostTable, level: u32, line: &str) {
    // SAFETY: the caller's contract; a table says its size in its first field.
    let host = unsafe { read_sized(host, (&raw const (*host).size).read()) };
    if let Some(log) = host.log {
        // SAFETY: the host's, called while its table stands.
        unsafe { log(host.ctx, level, Text::lend(line)) };
    }
}

/// What `document` states as the text of `key`: enough of a reader for the one key this plugin has,
/// in a document its host writes with no space between them.
fn stated<'a>(document: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = document.split_once(&format!("\"{key}\":\""))?;
    rest.split_once('"').map(|(value, _)| value)
}

/// Starts a plugin with the document `config`.
unsafe extern "C" fn start(
    host: *const HostTable,
    config: Text,
    why: Sink<Line>,
    out: *mut Instance,
) -> c_int {
    // SAFETY: the host's text, of this call.
    let document = unsafe { config.as_str() }.unwrap_or_default();
    if document.contains("\"refuse\":true") {
        let reason = Line {
            size: size_of::<Line>() as u32,
            key: Text::NONE,
            value: Text::from_static("its document asks it to refuse"),
        };
        // SAFETY: this call's table and sink; the line outlives the call.
        unsafe {
            tell(host, LOG_WARN, "refused to start");
            (why.say)(why.ctx, &reason);
        }
        return ERR;
    }
    let greeting = stated(document, "greeting").unwrap_or("hello").to_owned();
    // SAFETY: the table of the plugin being started.
    unsafe { tell(host, LOG_INFO, &format!("started: {greeting}")) };
    let plugin = Box::new(Plugin { host, greeting });
    // SAFETY: `out` is the host's place for the instance.
    unsafe { out.write(Box::into_raw(plugin).cast()) };
    OK
}

/// Stops a plugin.
unsafe extern "C" fn stop(plugin: Instance) {
    // SAFETY: `start` made it of a `Box`, and the host stops it once.
    let plugin = unsafe { Box::from_raw(plugin.cast::<Plugin>()) };
    // SAFETY: the host's table stands until this call returns.
    unsafe {
        tell(
            plugin.host,
            LOG_INFO,
            &format!("stopped: {}", plugin.greeting),
        )
    };
}

static TABLE: PluginTable = PluginTable {
    name: Text::from_static("wz_example"),
    version: Text::from_static(env!("CARGO_PKG_VERSION")),
    long_version: Text::from_static(env!("WZ_PLUGIN_LONG_VERSION")),
    start: Some(start),
    stop: Some(stop),
};

static ENTRY: Entry<PluginTable> = Entry::new(&TABLE);

/// The one symbol the host resolves ([`wz_plugin_abi::ENTRY_SYMBOL`]).
#[no_mangle]
pub extern "C" fn wz_plugin_entry() -> *const Entry<PluginTable> {
    &ENTRY
}
