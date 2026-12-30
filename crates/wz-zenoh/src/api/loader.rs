//
// Copyright (c) 2023 ZettaScale Technology
// Copyright (c) 2024 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, files
// src/api/loader.rs and src/net/runtime/adminspace.rs; and from zenoh-plugin-trait 1.10.2, file
// src/manager/dynamic_plugin.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2): the load and
// the start of each plugin the configuration names, the difference the admin space applies on a
// change of the `plugins` section, a library's by-path and by-name sources, and the words each step
// logs. A library is loaded through wz's plugin ABI (`wz-plugin-abi`), not upstream's.

//! The plugins a node loads from a library its configuration names, as upstream's plugins
//! manager loads them.
//!
//! The node declares, loads and starts each plugin the `plugins` section names when it opens
//! (`zenoh/src/api/loader.rs` @ `pub(crate) fn load_plugins(config: &Config) -> PluginsManager {`),
//! and after each change of the section it brings the plugins it runs to what the section names
//! (`zenoh/src/net/runtime/adminspace.rs` @ `let cfg_rx = admin.context.runtime.state.config.subscribe();`):
//! a running plugin the section no longer names is stopped, one whose `__path__` no longer names
//! the library it runs from is stopped and started again, and every other one is started.
//!
//! A plugin's library is found by its `__path__` (the first that loads) or, without one, by its name
//! in `plugins_loading/search_dirs` while `plugins_loading/enabled` is on; with the key off it is not
//! looked up, and stays declared, as upstream's empty library loader leaves it.
//!
//! A library is a wz plugin: its entry passes the ABI gate (`wz_plugin_abi::PluginEntry::compatibility`)
//! before the host reads its call table, so a shared object that is not one runs nothing beyond its
//! entry. The node holds each library it loaded until it lets go of its plugins: a stopped plugin's
//! library stays loaded, since a pointer into its mapping may outlive the stop, as upstream holds a
//! library for its manager's life.
//!
//! Where wz departs from upstream:
//! * a required plugin that fails when the node opens refuses the open, where upstream panics; one
//!   that fails at a later change is logged as required, the change having landed;
//! * a plugin the application runs (`Session::start_plugin`) and the storage manager, which wz
//!   composes into its program (`wz-storage-host`), are not looked up as libraries;
//! * the plugins it starts are recorded as running, where upstream's difference knows only those
//!   started before its loop began, and starts again at every change a plugin it started itself;
//! * a library has no `config_checker`, so a change below a running library plugin is refused, as
//!   upstream's default checker refuses it (`zenoh/src/api/plugins.rs` @
//!   `bail!("Runtime configuration change not supported");`);
//! * a library is searched for under wz's plugin prefix
//!   (`wz_open_plan::plugin_search_dirs::PLUGIN_LIBRARY_PREFIX`): a library built against upstream's
//!   plugin ABI would only fail the gate;
//! * a plugin whose paths all fail names why each of them failed, where upstream logs each at debug.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{CStr, CString},
    path::{Path, PathBuf},
};

use serde_json::Value;
use wz_admin::adminspace::{AdminPlugin, AdminPluginState, NOT_LOADED_PLUGIN_PATH};
use wz_open_plan::plugin_search_dirs::PLUGIN_LIBRARY_PREFIX;
use wz_plugin_abi::{
    Compatibility, EntryFn, LongVersionFn, PluginEntry, PluginVTable, ENTRY_SYMBOL,
    LONG_VERSION_SYMBOL, OK,
};
use wz_storage::storage_plugin_config::STORAGE_MANAGER_PLUGIN;
use zenoh_util::LibLoader;

use crate::api::plugin_control::PluginReport;

/// Why a library was refused or a plugin did not start or stop. Each one names its operand.
#[derive(Debug)]
pub(crate) enum PluginError {
    /// The library loaded but exports no `wz_plugin_entry`.
    NoEntrySymbol { path: PathBuf, source: String },
    /// The entry function returned null.
    NullEntry { path: PathBuf },
    /// The ABI gate refused the library's entry.
    Incompatible {
        path: PathBuf,
        verdict: Compatibility,
    },
    /// The entry carries a null call table.
    NullVTable { path: PathBuf },
    /// A metadata getter returned null or a string that is not UTF-8.
    BadMetadata { path: PathBuf, field: &'static str },
    /// `start` returned non-zero.
    StartRefused { id: String, code: i32 },
    /// `stop` returned non-zero.
    StopRefused { id: String, code: i32 },
}

impl std::fmt::Display for PluginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoEntrySymbol { path, source } => write!(
                f,
                "{} exports no `wz_plugin_entry`: {source} -- is it a wz plugin?",
                path.display()
            ),
            Self::NullEntry { path } => {
                write!(f, "{}'s wz_plugin_entry returned null", path.display())
            }
            Self::Incompatible { path, verdict } => write!(
                f,
                "{} failed the ABI gate: {verdict:?} -- rebuild it against this host's \
                 wz-plugin-abi",
                path.display()
            ),
            Self::NullVTable { path } => {
                write!(f, "{}'s entry carries a null vtable", path.display())
            }
            Self::BadMetadata { path, field } => {
                write!(f, "{}'s `{field}` is not valid UTF-8", path.display())
            }
            Self::StartRefused { id, code } => {
                write!(f, "plugin `{id}` refused to start (code {code})")
            }
            Self::StopRefused { id, code } => {
                write!(f, "plugin `{id}` refused to stop (code {code})")
            }
        }
    }
}

impl std::error::Error for PluginError {}

/// A library loaded for a plugin, whose entry passed the ABI gate.
///
/// `_library` is declared last so that it is dropped last, after every field that could refer
/// into its mapping. None does: every string the plugin hands over is copied when it loads.
pub(crate) struct Library {
    name: String,
    version: String,
    long_version: Option<String>,
    path: PathBuf,
    vtable: *const PluginVTable,
    _library: libloading::Library,
}

// SAFETY: `vtable` is an address into the mapping `_library` owns, valid for as long as the
// value lives. The host calls through it one call at a time, under the lock of the node's
// plugins, and the ABI's functions are C functions over the plugin's own statics, which belong to
// no thread; moving the value to another thread moves nothing the plugin holds.
unsafe impl Send for Library {}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("name", &self.name)
            .field("version", &self.version)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// Copy a NUL-terminated string out of a plugin's getter.
///
/// # Safety
/// `ptr` is null or a NUL-terminated string valid for the duration of the call.
unsafe fn copy_cstr(
    ptr: *const std::ffi::c_char,
    path: &Path,
    field: &'static str,
) -> Result<String, PluginError> {
    if ptr.is_null() {
        return Err(PluginError::BadMetadata {
            path: path.to_path_buf(),
            field,
        });
    }
    // SAFETY: the caller's contract, and the ABI's: a NUL-terminated string valid for the
    // library's lifetime, copied out at once.
    let raw = unsafe { CStr::from_ptr(ptr) };
    raw.to_str()
        .map(str::to_owned)
        .map_err(|_| PluginError::BadMetadata {
            path: path.to_path_buf(),
            field,
        })
}

/// The long version a plugin states through the ABI's optional symbol, or `None` for a library
/// that exports none, which a plugin built before the symbol is. Asked only after the entry
/// passed the gate, so that a library that is no plugin runs nothing beyond its entry.
fn stated_long_version(
    library: &libloading::Library,
    path: &Path,
) -> Result<Option<String>, PluginError> {
    // SAFETY: the symbol's type is the ABI's `LongVersionFn`, the trust the entry symbol is
    // resolved under.
    let Ok(getter) = (unsafe { library.get::<LongVersionFn>(LONG_VERSION_SYMBOL) }) else {
        return Ok(None);
    };
    // SAFETY: a NUL-terminated UTF-8 string valid for the library's lifetime, copied at once.
    unsafe { copy_cstr(getter(), path, "long_version") }.map(Some)
}

impl Library {
    /// The library at `path`, one of a plugin's `__path__`, as upstream's by-path source opens it
    /// (`commons/zenoh-util/src/lib_loader.rs` @ `pub unsafe fn load_file(path: &str)`): the
    /// canonical path of a file that exists.
    fn open(path: &str) -> Result<Self, String> {
        // SAFETY: opening a library runs its initialisers, code from a file the configuration
        // named. That is the trust a plugin's `__path__` states, and nothing of the library runs
        // after it until the gate below has passed.
        let (library, path) = unsafe { LibLoader::load_file(path) }.map_err(|e| e.to_string())?;
        Self::gated(library, path).map_err(|e| e.to_string())
    }

    /// The plugin `library`, opened from `path`: its entry resolved, the ABI gate passed, and its
    /// metadata copied out. Nothing of it is started.
    fn gated(library: libloading::Library, path: PathBuf) -> Result<Self, PluginError> {
        // SAFETY: the symbol's type is the ABI's `EntryFn`; were the library to export something
        // else under that name, the gate below is what stands before it, which is why an entry
        // does nothing but return a pointer.
        let entry_fn = unsafe { library.get::<EntryFn>(ENTRY_SYMBOL) }.map_err(|e| {
            PluginError::NoEntrySymbol {
                path: path.clone(),
                source: e.to_string(),
            }
        })?;
        // SAFETY: the entry's contract is to return a pointer to a `static` and run nothing else.
        let entry: *const PluginEntry = unsafe { entry_fn() };
        if entry.is_null() {
            return Err(PluginError::NullEntry { path });
        }
        // SAFETY: non-null and valid for the library's lifetime; only its plain fields are read
        // before the gate passes.
        let entry_ref = unsafe { &*entry };
        let verdict = entry_ref.compatibility();
        if !verdict.is_ok() {
            return Err(PluginError::Incompatible { path, verdict });
        }
        let vtable = entry_ref.vtable;
        if vtable.is_null() {
            return Err(PluginError::NullVTable { path });
        }
        // SAFETY: the gate passed, so the host's call table and the plugin's agree on ABI, size
        // and alignment; non-null and valid for the library's lifetime.
        let vt = unsafe { &*vtable };
        // SAFETY (x2): the gated table's getters, whose contract is a NUL-terminated UTF-8 string
        // valid for the library's lifetime, copied at once.
        let name = unsafe { copy_cstr((vt.name)(), &path, "name") }?;
        let version = unsafe { copy_cstr((vt.version)(), &path, "version") }?;
        let long_version = stated_long_version(&library, &path)?;
        Ok(Self {
            name,
            version,
            long_version,
            path,
            vtable,
            _library: library,
        })
    }

    /// Start the plugin `id` with its document `config` (JSON).
    fn start(&self, id: &str, config: &str) -> Result<(), PluginError> {
        let config = CString::new(config).unwrap_or_default();
        // SAFETY: the gated table's `start`, handed a NUL-terminated string that outlives the call.
        let code = unsafe { ((*self.vtable).start)(config.as_ptr()) };
        if code == OK {
            Ok(())
        } else {
            Err(PluginError::StartRefused {
                id: id.to_owned(),
                code,
            })
        }
    }

    /// Stop the plugin `id`, which a `start` that returned OK started.
    fn stop(&self, id: &str) -> Result<(), PluginError> {
        // SAFETY: the gated table's `stop`, called only after a `start` that returned OK, as the
        // ABI asks.
        let code = unsafe { ((*self.vtable).stop)() };
        if code == OK {
            Ok(())
        } else {
            Err(PluginError::StopRefused {
                id: id.to_owned(),
                code,
            })
        }
    }

    /// Whether the library was loaded from one of `paths`: the same file, however it is named.
    fn loaded_from_one_of(&self, paths: &[String]) -> bool {
        paths.iter().any(|path| {
            Path::new(path)
                .canonicalize()
                .is_ok_and(|named| named == self.path)
        })
    }
}

/// What the `plugins` section asks of one plugin: upstream's `PluginLoad`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoadRequest {
    /// The plugin's key in the section.
    id: String,
    /// `__plugin__`, else the key: the name a library is looked up by.
    name: String,
    /// `__path__`: the files to load it from, the first that loads.
    paths: Option<Vec<String>>,
    /// `__required__`.
    required: bool,
}

impl LoadRequest {
    /// The request of the plugin `id` whose document is `document`, read as upstream's reader
    /// reads it (`commons/zenoh-config/src/lib.rs` @ `pub fn load_requests(`), and refused in the
    /// words that reader panics in.
    pub(crate) fn of(id: &str, document: &Value) -> Result<Self, String> {
        let Value::Object(document) = document else {
            return Err(format!(
                "Plugin '{id}' has an invalid configuration (plugin configurations must be objects)"
            ));
        };
        let required = match document.get("__required__") {
            None => false,
            Some(Value::Bool(required)) => *required,
            Some(_) => {
                return Err(format!(
                    "Plugin '{id}' has an invalid '__required__' configuration property (must be \
                     a boolean)"
                ))
            }
        };
        let name = match document.get("__plugin__") {
            Some(Value::String(name)) => name.clone(),
            _ => id.to_owned(),
        };
        let invalid_path = || {
            format!(
                "Plugin '{id}' has an invalid '__path__' configuration property (must be either \
                 string or array of strings)"
            )
        };
        let paths = match document.get("__path__") {
            None => None,
            Some(Value::String(path)) => Some(vec![path.clone()]),
            Some(Value::Array(paths)) => Some(
                paths
                    .iter()
                    .map(|path| match path {
                        Value::String(path) => Ok(path.clone()),
                        _ => Err(invalid_path()),
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            Some(_) => return Err(invalid_path()),
        };
        Ok(Self {
            id: id.to_owned(),
            name,
            paths,
            required,
        })
    }
}

/// Whether the plugin `id` is one wz composes into its program, which no library stands for.
pub(crate) fn composed(id: &str) -> bool {
    id == STORAGE_MANAGER_PLUGIN
}

/// Something a step did not do, which refuses nothing: upstream logs it, and an open fails on a
/// required one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    /// The plugin, by its key in the section.
    pub(crate) plugin: String,
    /// `__required__`.
    pub(crate) required: bool,
    /// What failed, in words a log line carries.
    pub(crate) message: String,
}

/// One plugin the section named, by its key. `report` is what kept it from running, each reason
/// after the last until it is stopped, as upstream's plugins manager keeps it.
#[derive(Debug)]
enum Slot {
    /// Named, with no library loaded for it: not found, refused, or not looked up.
    Declared { name: String, report: PluginReport },
    /// A library loaded for it; `started` from a start that returned OK to the next stop.
    Live {
        library: Library,
        started: bool,
        report: PluginReport,
    },
}

/// The plugins a node loaded from libraries, by their keys in the `plugins` section.
#[derive(Debug, Default)]
pub(crate) struct Libraries {
    slots: BTreeMap<String, Slot>,
}

impl Libraries {
    /// Bring the plugins running from libraries to what `section` names, in upstream's order:
    /// every stop, then every start. `loader` is the node's library loader
    /// (`plugins_loading`); `application` names the plugins the application runs, which are not
    /// looked up. What a step could not do is returned.
    pub(crate) fn apply(
        &mut self,
        section: &Value,
        loader: &LibLoader,
        application: &BTreeSet<String>,
    ) -> Vec<Failure> {
        let mut failures = Vec::new();
        let mut requests = Vec::new();
        if let Value::Object(plugins) = section {
            for (id, document) in plugins {
                if composed(id) || application.contains(id) {
                    continue;
                }
                match LoadRequest::of(id, document) {
                    Ok(request) => requests.push((request, document)),
                    Err(message) => failures.push(Failure {
                        plugin: id.clone(),
                        required: false,
                        message,
                    }),
                }
            }
        }

        let mut stops: Vec<String> = self
            .running()
            .filter(|id| !requests.iter().any(|(request, _)| request.id == *id))
            .map(str::to_owned)
            .collect();
        let mut starts = Vec::new();
        for (request, document) in requests {
            if let Some(Slot::Live {
                library,
                started: true,
                ..
            }) = self.slots.get(&request.id)
            {
                let unchanged = request
                    .paths
                    .as_ref()
                    .is_none_or(|paths| library.loaded_from_one_of(paths));
                if unchanged {
                    continue;
                }
                stops.push(request.id.clone());
            }
            starts.push((request, document));
        }
        for id in stops {
            if let Err(e) = self.stop(&id) {
                failures.push(Failure {
                    plugin: id,
                    required: false,
                    message: e.to_string(),
                });
            }
        }
        for (request, document) in starts {
            if let Err(message) = self.start(&request, document, loader) {
                failures.push(Failure {
                    plugin: request.id.clone(),
                    required: request.required,
                    message,
                });
            }
        }
        failures
    }

    /// Upstream's `start_plugin`: declare, load and start, keeping what an earlier start left.
    fn start(
        &mut self,
        request: &LoadRequest,
        document: &Value,
        loader: &LibLoader,
    ) -> Result<(), String> {
        if !matches!(self.slots.get(&request.id), Some(Slot::Live { .. })) {
            let opened = match &request.paths {
                Some(paths) => Self::open_first(paths).map(Some),
                None => Self::search(loader, &request.name),
            };
            let library = match opened {
                Ok(Some(library)) => library,
                Ok(None) => {
                    tracing::warn!(
                        "Plugin `{}` will not be loaded as plugin loading is disabled",
                        request.name
                    );
                    self.declare(request);
                    return Ok(());
                }
                Err(message) => {
                    self.declare(request).add_error(message.clone());
                    return Err(message);
                }
            };
            tracing::debug!(
                "Plugin {} loaded from {}",
                request.id,
                library.path.display()
            );
            let report = std::mem::take(self.declare(request));
            self.slots.insert(
                request.id.clone(),
                Slot::Live {
                    library,
                    started: false,
                    report,
                },
            );
        }
        let Some(Slot::Live {
            library,
            started,
            report,
        }) = self.slots.get_mut(&request.id)
        else {
            return Ok(());
        };
        if *started {
            tracing::warn!("Plugin `{}` already started", request.id);
            return Ok(());
        }
        if let Some(paths) = &request.paths {
            if !library.loaded_from_one_of(paths) {
                tracing::warn!(
                    "Plugin `{}`: `__path__` names {paths:?}, but a loaded library is not \
                     replaced while the node lives; starting the one loaded from {}",
                    request.id,
                    library.path.display()
                );
            }
        }
        library
            .start(&request.id, &document.to_string())
            .map_err(|e| {
                report.add_error(e.to_string());
                format!("Plugin \"{}\" failed to start: {e}", request.id)
            })?;
        *started = true;
        tracing::info!(
            "Successfully started plugin {} from {:?}",
            request.id,
            library.path
        );
        Ok(())
    }

    /// The first of `paths` that loads, upstream's `ByPaths` source; none loading is one error
    /// naming each path and why it failed.
    fn open_first(paths: &[String]) -> Result<Library, String> {
        let mut tried = Vec::new();
        for path in paths {
            match Library::open(path) {
                Ok(library) => return Ok(library),
                Err(e) => {
                    tracing::debug!("Attempt to load {} failed: {}", path, e);
                    tried.push(format!("{path}: {e}"));
                }
            }
        }
        Err(format!(
            "Plugin not found in {paths:?} ({})",
            tried.join("; ")
        ))
    }

    /// The library of the plugin `name` in the loader's directories, upstream's `ByName` source:
    /// `None` for a loader that searches nowhere, which `plugins_loading/enabled` off makes.
    fn search(loader: &LibLoader, name: &str) -> Result<Option<Library>, String> {
        // SAFETY: as `Library::open`, for the file the configuration's search names.
        let found = unsafe { loader.search_and_load(&format!("{PLUGIN_LIBRARY_PREFIX}{name}")) }
            .map_err(|e| e.to_string())?;
        found
            .map(|(library, path)| Library::gated(library, path).map_err(|e| e.to_string()))
            .transpose()
    }

    /// Record `request` as declared with no library, unless a library is loaded for it, and hand
    /// back its report.
    fn declare(&mut self, request: &LoadRequest) -> &mut PluginReport {
        let slot = self
            .slots
            .entry(request.id.clone())
            .or_insert_with(|| Slot::Declared {
                name: String::new(),
                report: PluginReport::new(),
            });
        match slot {
            Slot::Declared { name, report } => {
                name.clone_from(&request.name);
                report
            }
            Slot::Live { report, .. } => report,
        }
    }

    /// Stop the plugin `id` when it runs; its library stays loaded.
    pub(crate) fn stop(&mut self, id: &str) -> Result<(), PluginError> {
        if let Some(Slot::Live {
            library,
            started,
            report,
        }) = self.slots.get_mut(id)
        {
            if *started {
                *started = false;
                report.clear();
                library.stop(id)?;
                tracing::debug!("Plugin `{}` stopped", id);
            }
        }
        Ok(())
    }

    /// Stop every plugin that runs, as the node closes.
    pub(crate) fn stop_all(&mut self) {
        let running: Vec<String> = self.running().map(str::to_owned).collect();
        for id in running {
            if let Err(e) = self.stop(&id) {
                tracing::error!("{e}");
            }
        }
    }

    /// The keys of the plugins that run, in key order.
    pub(crate) fn running(&self) -> impl Iterator<Item = &str> {
        self.slots.iter().filter_map(|(id, slot)| {
            matches!(slot, Slot::Live { started: true, .. }).then_some(id.as_str())
        })
    }

    /// Whether the plugin `id` runs from a library.
    pub(crate) fn runs(&self, id: &str) -> bool {
        matches!(self.slots.get(id), Some(Slot::Live { started: true, .. }))
    }

    /// The admin space's record of each plugin the section named, in key order: the library's
    /// path, versions and state for one loaded, and upstream's record of one not loaded, which
    /// states no version since no library yielded one. One that does not run states what kept it
    /// from running.
    pub(crate) fn records(&self) -> Vec<AdminPlugin> {
        self.slots
            .iter()
            .map(|(id, slot)| match slot {
                Slot::Declared { name, report } => AdminPlugin {
                    id: id.clone(),
                    name: name.clone(),
                    version: None,
                    long_version: None,
                    path: String::from(NOT_LOADED_PLUGIN_PATH),
                    state: AdminPluginState::Declared,
                    report: serde_json::to_string(report).ok(),
                    status_leaves: Vec::new(),
                    subplugins: Vec::new(),
                },
                Slot::Live {
                    library,
                    started,
                    report,
                } => AdminPlugin {
                    id: id.clone(),
                    name: library.name.clone(),
                    version: Some(library.version.clone()),
                    long_version: library.long_version.clone(),
                    path: library.path.display().to_string(),
                    state: if *started {
                        AdminPluginState::Started
                    } else {
                        AdminPluginState::Loaded
                    },
                    // The ABI carries no getter of a running plugin's report, of its own part of
                    // the space or of its sub-plugins.
                    report: if *started {
                        None
                    } else {
                        serde_json::to_string(report).ok()
                    },
                    status_leaves: Vec::new(),
                    subplugins: Vec::new(),
                },
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use serde_json::{json, Value};
    use wz_admin::adminspace::{AdminPlugin, AdminPluginState};
    use wz_open_plan::plugin_search_dirs::plugin_library_file_name;
    use zenoh_util::{LibLoader, LibSearchDirs};

    use super::{Libraries, LoadRequest, NOT_LOADED_PLUGIN_PATH};

    /// The example plugin's library, the test fixture of that name. Nothing links it, so what it is
    /// built from is in no dep-info: its sources and its build script's are declared beside it.
    fn example_plugin() -> PathBuf {
        wz_codegen_build::data_dir("crates/wz-plugin-example");
        wz_codegen_build::data_dir("crates/wz-cdylib-build");
        wz_codegen_build::ensure_fixture("wz-plugin-example")
    }

    fn none() -> BTreeSet<String> {
        BTreeSet::new()
    }

    fn record<'a>(records: &'a [AdminPlugin], id: &str) -> &'a AdminPlugin {
        records
            .iter()
            .find(|record| record.id == id)
            .unwrap_or_else(|| panic!("no record of {id}: {records:?}"))
    }

    /// What `record` reports, as the space states it: nothing said, of one that carries no report.
    fn told(record: &AdminPlugin) -> Value {
        record.report.as_deref().map_or_else(
            || json!({ "level": "Info" }),
            |report| serde_json::from_str(report).expect("a report is JSON"),
        )
    }

    fn the_example(so: &Path) -> Value {
        json!({ "wz_example": { "__path__": so.display().to_string() } })
    }

    fn canonical(so: &Path) -> String {
        so.canonicalize()
            .expect("the example exists")
            .display()
            .to_string()
    }

    /// Turned red by a reader that takes the library's name from anything but `__plugin__` and
    /// the key, or that reads one path and a list of them differently from upstream's.
    #[test]
    fn a_request_reads_its_paths_its_name_and_whether_it_is_required() {
        assert_eq!(
            LoadRequest::of("rest", &json!({})),
            Ok(LoadRequest {
                id: String::from("rest"),
                name: String::from("rest"),
                paths: None,
                required: false,
            })
        );
        let named = LoadRequest::of(
            "a",
            &json!({ "__path__": "/x.so", "__plugin__": "b", "__required__": true }),
        )
        .expect("a request");
        assert_eq!(named.name, "b");
        assert_eq!(named.paths, Some(vec![String::from("/x.so")]));
        assert!(named.required);
        let listed = LoadRequest::of(
            "a",
            &json!({ "__path__": ["/x.so", "/y.so"], "__plugin__": 7 }),
        )
        .expect("a request");
        assert_eq!(
            listed.paths,
            Some(vec![String::from("/x.so"), String::from("/y.so")])
        );
        assert_eq!(
            listed.name, "a",
            "a `__plugin__` that is no string names nothing"
        );
    }

    /// Turned red by a reader that accepts what upstream's panics on, or refuses it without
    /// naming the plugin and the property.
    #[test]
    fn a_request_upstreams_reader_panics_on_is_refused_by_its_property() {
        for (document, property) in [
            (json!({ "__required__": "yes" }), "'__required__'"),
            (json!({ "__path__": 7 }), "'__path__'"),
            (json!({ "__path__": ["/x.so", 7] }), "'__path__'"),
            (json!("no object"), "must be objects"),
        ] {
            let refused = LoadRequest::of("p", &document).expect_err("refused");
            assert!(
                refused.contains(property) && refused.contains("'p'"),
                "{refused}"
            );
        }
    }

    /// Turned red by a failed load that leaves no record, a record that claims a version or a
    /// path no library yielded or does not say why nothing loaded, or a failure that does not name
    /// the path or the requirement.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_plugin_whose_path_does_not_open_stays_declared() {
        let mut libraries = Libraries::default();
        let failures = libraries.apply(
            &json!({ "absent": { "__path__": "/nonexistent/wz-no-plugin.so", "__required__": true } }),
            &LibLoader::empty(),
            &none(),
        );
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(failures[0].required, "{failures:?}");
        assert_eq!(failures[0].plugin, "absent");
        assert!(
            failures[0].message.contains("/nonexistent/wz-no-plugin.so"),
            "{failures:?}"
        );
        let records = libraries.records();
        let declared = record(&records, "absent");
        assert_eq!(declared.state, AdminPluginState::Declared);
        assert_eq!(declared.path, NOT_LOADED_PLUGIN_PATH);
        assert_eq!(declared.version, None);
        assert_eq!(
            told(declared),
            json!({ "level": "Error", "messages": [failures[0].message] })
        );
        assert_eq!(libraries.running().count(), 0);
    }

    /// Turned red by a lookup by name while `plugins_loading/enabled` is off, or by its skip
    /// failing a required plugin, which upstream's empty loader does not.
    #[test]
    fn a_plugin_named_without_a_path_is_not_looked_up_while_loading_is_off() {
        let mut libraries = Libraries::default();
        let failures = libraries.apply(
            &json!({ "wzwit": { "__required__": true } }),
            &LibLoader::empty(),
            &none(),
        );
        assert!(failures.is_empty(), "{failures:?}");
        let records = libraries.records();
        let declared = record(&records, "wzwit");
        assert_eq!(declared.state, AdminPluginState::Declared);
        assert_eq!(told(declared), json!({ "level": "Info" }));
    }

    /// Turned red by a lookup under any other file name than wz's prefix gives, or by one that
    /// leaves no record.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which \
                  the interpreter keeps from its run"
    )]
    fn a_plugin_looked_up_and_not_found_names_the_file_it_looked_for() {
        let mut libraries = Libraries::default();
        // A directory of the test's own, empty, so the lookup reads nothing of the checkout.
        let empty = std::env::temp_dir().join(format!("wz-loader-nowhere-{}", std::process::id()));
        std::fs::create_dir_all(&empty).expect("the temporary directory takes a directory");
        let nowhere = LibLoader::new(LibSearchDirs::from_paths(&[empty.display().to_string()]));
        let failures = libraries.apply(&json!({ "wzwit": {} }), &nowhere, &none());
        let _ = std::fs::remove_dir(&empty);
        let file = plugin_library_file_name("wzwit");
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0]
                .message
                .contains(&format!("Library file '{file}' not found")),
            "{failures:?}"
        );
        assert_eq!(
            record(&libraries.records(), "wzwit").state,
            AdminPluginState::Declared
        );
    }

    /// Turned red by a lookup of the storage manager, which wz composes, or of a plugin the
    /// application runs.
    #[test]
    fn the_storage_manager_and_the_applications_plugins_are_not_looked_up() {
        let mut libraries = Libraries::default();
        let application = BTreeSet::from([String::from("rest")]);
        let failures = libraries.apply(
            &json!({
                "storage_manager": { "__path__": "/nonexistent/sm.so" },
                "rest": { "__path__": "/nonexistent/rest.so" },
            }),
            &LibLoader::empty(),
            &application,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert!(libraries.records().is_empty());
    }

    /// A shared object that is no wz plugin is refused at its entry, before any of its code but
    /// the entry runs. The object is this test program's own. Turned red by a gate that reads past
    /// a missing entry.
    #[cfg(unix)]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_shared_object_that_is_no_plugin_is_refused_at_its_entry() {
        let this: libloading::Library = libloading::os::unix::Library::this().into();
        let refused =
            super::Library::gated(this, PathBuf::from("this program")).expect_err("no entry");
        assert!(
            matches!(refused, super::PluginError::NoEntrySymbol { .. }),
            "{refused}"
        );
        assert!(refused.to_string().contains("wz_plugin_entry"), "{refused}");
    }

    /// A library that exports no long version states none, which is no refusal.
    #[cfg(unix)]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_library_without_the_long_version_symbol_states_none() {
        let this: libloading::Library = libloading::os::unix::Library::this().into();
        let stated = super::stated_long_version(&this, Path::new("this program"));
        assert!(matches!(stated, Ok(None)), "got {stated:?}");
    }

    /// Turned red by a plugin that does not start from the path its document names, a record that
    /// does not carry that path and the plugin's versions, a stop that unloads or forgets it, or
    /// a second start that loads it again.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_plugin_named_by_its_path_runs_until_the_section_drops_it() {
        let so = example_plugin();
        let mut libraries = Libraries::default();
        let failures = libraries.apply(&the_example(&so), &LibLoader::empty(), &none());
        assert!(failures.is_empty(), "{failures:?}");
        let records = libraries.records();
        let started = record(&records, "wz_example");
        assert_eq!(started.state, AdminPluginState::Started);
        assert_eq!(started.path, canonical(&so));
        assert_eq!(started.name, "wz_example");
        assert_eq!(started.version.as_deref(), Some("0.1.0"));
        assert!(
            started
                .long_version
                .as_deref()
                .is_some_and(|v| v.starts_with('v') && v.len() > 1),
            "{started:?}"
        );
        assert_eq!(libraries.running().collect::<Vec<_>>(), ["wz_example"]);
        assert!(libraries.runs("wz_example"));

        // The same section again changes nothing.
        let again = libraries.apply(&the_example(&so), &LibLoader::empty(), &none());
        assert!(again.is_empty(), "{again:?}");
        assert!(libraries.runs("wz_example"));

        // Dropped from the section: stopped, its library still loaded.
        let dropped = libraries.apply(&json!({}), &LibLoader::empty(), &none());
        assert!(dropped.is_empty(), "{dropped:?}");
        assert_eq!(
            record(&libraries.records(), "wz_example").state,
            AdminPluginState::Loaded
        );
        assert_eq!(libraries.running().count(), 0);

        // Named again: the library it loaded starts again.
        let named = libraries.apply(&the_example(&so), &LibLoader::empty(), &none());
        assert!(named.is_empty(), "{named:?}");
        assert_eq!(
            record(&libraries.records(), "wz_example").state,
            AdminPluginState::Started
        );
    }

    /// The plugin is handed its document: the example refuses one that says so. Turned red by a
    /// start that is not handed the document, or a refusal that leaves the plugin recorded as
    /// started or the failure not required.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_plugin_that_refuses_to_start_stays_loaded() {
        let so = example_plugin();
        let mut libraries = Libraries::default();
        let failures = libraries.apply(
            &json!({ "wz_example": {
                "__path__": so.display().to_string(),
                "__required__": true,
                "refuse": true,
            } }),
            &LibLoader::empty(),
            &none(),
        );
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(failures[0].required, "{failures:?}");
        assert!(
            failures[0].message.contains("failed to start"),
            "{failures:?}"
        );
        assert_eq!(
            record(&libraries.records(), "wz_example").state,
            AdminPluginState::Loaded
        );
        assert_eq!(libraries.running().count(), 0);
    }

    /// What kept a plugin from running stays in its record, each reason after the last, until it
    /// is stopped; one that runs says nothing of it, since the ABI carries no report of its own.
    /// Turned red by a library that loads and forgets why the paths before it did not, a refused
    /// start that leaves no reason, a running plugin that reports an old one, or a stop that keeps it.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn what_kept_a_plugin_from_running_is_reported_until_it_is_stopped() {
        let so = example_plugin();
        let mut libraries = Libraries::default();
        let missing = libraries.apply(
            &json!({ "wz_example": { "__path__": "/nonexistent/wz-no-plugin.so" } }),
            &LibLoader::empty(),
            &none(),
        );
        assert_eq!(missing.len(), 1, "{missing:?}");
        let refused = libraries.apply(
            &json!({ "wz_example": { "__path__": so.display().to_string(), "refuse": true } }),
            &LibLoader::empty(),
            &none(),
        );
        assert_eq!(refused.len(), 1, "{refused:?}");
        let records = libraries.records();
        let loaded = record(&records, "wz_example");
        assert_eq!(loaded.state, AdminPluginState::Loaded);
        assert_eq!(loaded.path, canonical(&so));
        let report = told(loaded);
        assert_eq!(report["level"], "Error");
        let messages = report["messages"].as_array().expect("the reasons");
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert_eq!(messages[0], missing[0].message.as_str());
        assert!(
            messages[1]
                .as_str()
                .is_some_and(|why| why.contains("refused to start")),
            "{messages:?}"
        );

        let started = libraries.apply(&the_example(&so), &LibLoader::empty(), &none());
        assert!(started.is_empty(), "{started:?}");
        let records = libraries.records();
        assert_eq!(
            told(record(&records, "wz_example")),
            json!({ "level": "Info" })
        );

        let stopped = libraries.apply(&json!({}), &LibLoader::empty(), &none());
        assert!(stopped.is_empty(), "{stopped:?}");
        let records = libraries.records();
        let loaded = record(&records, "wz_example");
        assert_eq!(loaded.state, AdminPluginState::Loaded);
        assert_eq!(told(loaded), json!({ "level": "Info" }));
    }

    /// Turned red by a lookup by name that does not search the listed directory under wz's
    /// prefix, or does not take `__plugin__` as the name.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_plugin_named_without_a_path_is_found_in_the_search_dirs() {
        let so = example_plugin();
        let dir = so
            .parent()
            .expect("the example is in a directory")
            .display()
            .to_string();
        let mut libraries = Libraries::default();
        let failures = libraries.apply(
            &json!({ "ex": { "__plugin__": "example" } }),
            &LibLoader::new(LibSearchDirs::from_paths(&[dir])),
            &none(),
        );
        assert!(failures.is_empty(), "{failures:?}");
        let records = libraries.records();
        let found = record(&records, "ex");
        assert_eq!(found.state, AdminPluginState::Started);
        assert!(
            found.path.ends_with(&plugin_library_file_name("example")),
            "{found:?}"
        );
    }

    /// Turned red by a restart while a path of the list still names the file the plugin runs
    /// from, or by a path that names another one not restarting the library it runs from.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_changed_path_restarts_the_library_the_plugin_runs_from() {
        let so = example_plugin();
        let mut libraries = Libraries::default();
        assert!(libraries
            .apply(&the_example(&so), &LibLoader::empty(), &none())
            .is_empty());
        let listed = json!({ "wz_example": {
            "__path__": ["/nonexistent/a.so", so.display().to_string()],
        } });
        assert!(libraries
            .apply(&listed, &LibLoader::empty(), &none())
            .is_empty());
        assert!(libraries.runs("wz_example"));
        let moved = json!({ "wz_example": { "__path__": "/nonexistent/b.so" } });
        let failures = libraries.apply(&moved, &LibLoader::empty(), &none());
        assert!(failures.is_empty(), "{failures:?}");
        let records = libraries.records();
        let restarted = record(&records, "wz_example");
        assert_eq!(restarted.state, AdminPluginState::Started);
        assert_eq!(restarted.path, canonical(&so));
    }
}
