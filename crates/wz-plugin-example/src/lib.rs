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
//! and appends the same to the file its document names as `journal`. It refuses a document that states
//! `"refuse": true`, so a host's way with a plugin that will not start is one a test can take. Asked
//! what it states of itself, it has a report, one plugin of its own and one key of the admin space. It
//! takes a change of its document while it runs, but keeps the journal it has.

#[cfg(test)]
use wz_test_panics as _;

use std::ffi::c_int;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};

use wz_library_abi::{
    read_sized, Entry, HostTable, Instance, Line, Sink, Text, ERR, LOG_INFO, LOG_WARN, OK,
    STATUS_PLUGINS, STATUS_REPORT, STATUS_SPACE,
};
use wz_plugin_abi::PluginTable;

/// What a document that asks the plugin to refuse has in it, and what the plugin then says.
const REFUSE: &str = "\"refuse\":true";
const REFUSAL: &str = "its document asks it to refuse";

/// One started plugin. The host may start several of one library, each with a document of its own.
struct Plugin {
    /// The host's table, which stands until the plugin is stopped.
    host: *const HostTable,
    /// The file its document names, open for as long as it runs.
    journal: Option<File>,
    /// How many lines it wrote.
    lines: u32,
}

impl Plugin {
    /// Writes one line to the host's log and to the journal, a line the journal does not take being
    /// told to the log.
    ///
    /// # Safety
    /// The host has not stopped the plugin, or is in the call that does.
    unsafe fn say(&mut self, level: u32, line: &str) {
        // SAFETY: the caller's contract.
        unsafe { tell(self.host, level, line) };
        self.lines += 1;
        let written = self.journal.as_mut().map(|file| writeln!(file, "{line}"));
        if let Some(Err(e)) = written {
            // SAFETY: the caller's contract.
            unsafe {
                tell(
                    self.host,
                    LOG_WARN,
                    &format!("the journal took no line: {e}"),
                )
            };
        }
    }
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
/// in a document its host writes with no space between them. An escape in it stays as written.
fn stated<'a>(document: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = document.split_once(&format!("\"{key}\":\""))?;
    rest.split_once('"').map(|(value, _)| value)
}

/// The journal `document` names, if it names one.
fn journal(document: &str) -> io::Result<Option<File>> {
    stated(document, "journal")
        .map(|path| OpenOptions::new().create(true).append(true).open(path))
        .transpose()
}

/// Hands `reason` to the host as why the plugin does not start.
///
/// # Safety
/// `why` is the sink of the call being answered.
unsafe fn refuse(why: Sink<Line>, reason: &str) -> c_int {
    let line = Line {
        size: size_of::<Line>() as u32,
        key: Text::NONE,
        value: Text::lend(reason),
    };
    // SAFETY: the caller's contract; the line outlives the call.
    unsafe { (why.say)(why.ctx, &line) };
    ERR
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
    let journal = match journal(document) {
        Ok(journal) => journal,
        // SAFETY: this call's sink.
        Err(e) => return unsafe { refuse(why, &format!("its journal does not open: {e}")) },
    };
    let mut plugin = Plugin {
        host,
        journal,
        lines: 0,
    };
    if document.contains(REFUSE) {
        // SAFETY: this call's table and sink.
        return unsafe {
            plugin.say(LOG_WARN, "refused to start");
            refuse(why, REFUSAL)
        };
    }
    // SAFETY: the table of the plugin being started.
    unsafe { plugin.say(LOG_INFO, "started") };
    // SAFETY: `out` is the host's place for the instance.
    unsafe { out.write(Box::into_raw(Box::new(plugin)).cast()) };
    OK
}

/// Stops a plugin.
unsafe extern "C" fn stop(plugin: Instance) {
    // SAFETY: `start` made it of a `Box`, and the host stops it once.
    let mut plugin = unsafe { Box::from_raw(plugin.cast::<Plugin>()) };
    // SAFETY: the host's table stands until this call returns.
    unsafe { plugin.say(LOG_INFO, "stopped") };
}

/// Says what the plugin states of itself. A question it does not know it answers with `ERR`.
unsafe extern "C" fn status(
    plugin: Instance,
    of: u32,
    _query: Text,
    root: Text,
    to: Sink<Line>,
) -> c_int {
    // SAFETY: `start` made it of a `Box`, it is not stopped, and no other call on it runs.
    let plugin = unsafe { &*plugin.cast::<Plugin>() };
    let (key, value) = match of {
        STATUS_REPORT => {
            let value = r#"{"level":"Info","messages":["an example"]}"#;
            (String::new(), String::from(value))
        }
        STATUS_PLUGINS => {
            let value = r#"{"name":"part","id":"part","long_version":null,"path":"__static_lib__","state":"Started","report":{"level":"Info"}}"#;
            (String::from("part"), String::from(value))
        }
        STATUS_SPACE => {
            // SAFETY: the host's text, of this call.
            let root = unsafe { root.as_str() }.unwrap_or_default();
            (format!("{root}/lines"), plugin.lines.to_string())
        }
        _ => return ERR,
    };
    let line = Line {
        size: size_of::<Line>() as u32,
        key: Text::lend(&key),
        value: Text::lend(&value),
    };
    // SAFETY: the host's sink, of this call; the line outlives it.
    unsafe { (to.say)(to.ctx, &line) }
}

/// Takes a change of the document, refuses one that asks the plugin to refuse, and answers one of the
/// journal with the document it has: the journal is open.
unsafe extern "C" fn config_check(
    _plugin: Instance,
    _path: Text,
    current: Text,
    new: Text,
    to: Sink<Line>,
) -> c_int {
    // SAFETY: the host's texts, of this call.
    let (current, new) = unsafe {
        (
            current.as_str().unwrap_or_default(),
            new.as_str().unwrap_or_default(),
        )
    };
    if new.contains(REFUSE) {
        // SAFETY: this call's sink.
        return unsafe { refuse(to, REFUSAL) };
    }
    if stated(current, "journal") == stated(new, "journal") {
        return OK;
    }
    let line = Line {
        size: size_of::<Line>() as u32,
        key: Text::NONE,
        value: Text::lend(current),
    };
    // SAFETY: the host's sink, of this call; the line outlives it.
    unsafe { (to.say)(to.ctx, &line) }
}

static TABLE: PluginTable = PluginTable {
    name: Text::from_static("wz_example"),
    version: Text::from_static(env!("CARGO_PKG_VERSION")),
    long_version: Text::from_static(env!("WZ_PLUGIN_LONG_VERSION")),
    start: Some(start),
    stop: Some(stop),
    status: Some(status),
    config_check: Some(config_check),
};

static ENTRY: Entry<PluginTable> = Entry::new(&TABLE);

/// The one symbol the host resolves ([`wz_plugin_abi::ENTRY_SYMBOL`]).
#[no_mangle]
pub extern "C" fn wz_plugin_entry() -> *const Entry<PluginTable> {
    &ENTRY
}
