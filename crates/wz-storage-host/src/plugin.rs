// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The storage manager as a plugin of the node a session runs on.
//!
//! Upstream's storage manager is a plugin of its node. It hosts the storages its document,
//! `plugins/storage_manager`, declares, and a later write of that document reaches it as the
//! difference between the document before and after, which it applies, refusing the write when a
//! step fails (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @
//! `let diffs = ConfigDiff::diffs(old, new);`). [`StorageManagerPlugin::start`] is that plugin
//! over a [`HostedStorageManager`]: started on a session's node (`Session::start_plugin`), it
//! hosts the document the node holds, and the node's admin space puts every later change of the
//! document to it, wz's storage intents (`storage-add` and the others) among them, which the admin
//! space writes as the document they leave.
//!
//! The manager is not `Send` (a volume need not be), and a change is checked on whichever thread
//! writes the configuration, a callback of the session's among them. So the manager lives on a
//! thread of its own, from the start of the plugin to its stop, and a change is handed to it and
//! answered from there.
//!
//! The plugin answers its part of the node's admin space, `status/plugins/storage_manager`, as
//! upstream's does (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @
//! `fn adminspace_getter<'a>(`): its version, each registered volume's path and body, and each
//! hosted storage's config. The volumes are the plugins the manager runs, so the space lists each
//! one's record beside the manager's (the same file @ `fn plugins_status(`). A query of the space is answered on the thread that reads it, so the
//! manager's thread leaves what the space reports after every step it applies, and the answer
//! reads that rather than waiting on the manager.

use std::collections::BTreeMap;
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use wz_admin::adminspace::{NOT_LOADED_PLUGIN_PATH, WZ_STATIC_PLUGIN_PATH};
use wz_host_sync::ThreadRole;
use wz_session_core::json5::{self, Json5Value};
use wz_storage::storage_plugin_config::{
    diffs, ConfigDiff, StoragePluginConfig, VolumeDecl, MEMORY_VOLUME, STORAGE_MANAGER_PLUGIN,
};
use wz_storage::storage_volume::{MemoryVolume, Volume};
use zenoh::internal::plugins::{
    PluginControl, PluginReport, PluginState, PluginStatusRec, Response, RunningPluginTrait,
};
use zenoh::key_expr::{keyexpr, KeyExpr};
use zenoh::session::WeakSession;
use zenoh::Session;
use zenoh_util::ffi::JsonKeyValueMap;

use crate::manager::HostedStorageManager;
use crate::volumes::volume_build::{DeclaredVolumeError, VolumeBuildError};

/// Why one step of the storage manager's document could not be applied. The texts are upstream's
/// log lines for the same failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepError {
    /// The document no longer declares a volume the manager does not have.
    UnknownVolume(String),
    /// A declared volume could not be built.
    Volume {
        /// The volume.
        volume: String,
        /// Why.
        reason: String,
    },
    /// A declared storage could not be hosted.
    Storage {
        /// The storage.
        storage: String,
        /// Why.
        reason: String,
    },
}

impl std::fmt::Display for StepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StepError::UnknownVolume(volume) => {
                write!(f, "Cannot find volume '{volume}' to stop it")
            }
            StepError::Volume { volume, reason } => {
                write!(f, "Cannot spawn volume '{volume}': {reason}")
            }
            StepError::Storage { storage, reason } => {
                write!(f, "Cannot spawn storage '{storage}': {reason}")
            }
        }
    }
}

impl std::error::Error for StepError {}

/// The storage manager's version, which its part of the admin space reports and which a volume
/// built into the program reports as its own.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The storage manager's long version, made as upstream's storage manager makes its own
/// (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @ `plugin_long_version!()`, which is
/// `plugins/zenoh-plugin-trait/src/plugin.rs` @ `git_version!(prefix = "v", cargo_prefix = "v")`):
/// `v` and `git describe --always --dirty=-modified` of the crate's tree, or `v` and the crate's
/// version when the build has no git, as the build script asks it.
const LONG_VERSION: &str = env!("WZ_PLUGIN_LONG_VERSION");

/// What the admin space reports of the manager, as its thread left it after the last step.
#[derive(Default)]
struct Status {
    /// Each volume the manager ever had or was asked for, by id.
    volumes: BTreeMap<String, VolumeStatus>,
    /// Each hosted storage's name and the body of its config.
    storages: Vec<(String, serde_json::Value)>,
}

/// A volume as upstream's plugins manager keeps one: declared by the step that asks for it, loaded
/// once its backend was found, started while the manager has it, and never forgotten.
#[derive(Clone)]
struct VolumeStatus {
    /// The backend the document names for it, the name upstream's record of a volume carries, and
    /// the id of a volume the program registered itself.
    name: String,
    /// Where its implementation came from; [`NOT_LOADED_PLUGIN_PATH`] of one never found.
    path: String,
    state: PluginState,
    /// Why it did not come up, since it was last let go of.
    report: PluginReport,
    /// Its own body while it runs, when that is JSON: upstream's space replies only what
    /// serializes.
    body: Option<serde_json::Value>,
}

impl VolumeStatus {
    /// The running `volume`, named `name`.
    fn started(name: &str, volume: &dyn Volume) -> Self {
        VolumeStatus {
            name: name.to_owned(),
            path: volume
                .admin_path()
                .unwrap_or_else(|| WZ_STATIC_PLUGIN_PATH.to_owned()),
            state: PluginState::Started,
            report: PluginReport::new(),
            body: serde_json::from_str(&volume.admin_status(VERSION)).ok(),
        }
    }
}

/// A change of the document, and where its outcome goes.
struct Change {
    old: StoragePluginConfig,
    new: StoragePluginConfig,
    applied: mpsc::SyncSender<Result<(), StepError>>,
}

/// The storage manager started on a session's node. Stopping the plugin (`Session::stop_plugin`,
/// or the close of the node) ends the manager's thread, and with it every storage it hosts, before
/// the stop returns.
pub struct StorageManagerPlugin {
    changes: Option<mpsc::Sender<Change>>,
    manager: Option<JoinHandle<()>>,
    status: Arc<Mutex<Status>>,
}

impl StorageManagerPlugin {
    /// Start the storage manager on the node `session` runs on, as the plugin `storage_manager`.
    ///
    /// The manager `manager` makes, on the manager's own thread, is given the memory volume
    /// ([`MEMORY_VOLUME`]) when it has none of that id, then each volume the node's document
    /// declares, which `build_volume` builds (this crate's own builder is
    /// [`build_declared_volume`](crate::volumes::volume_build::build_declared_volume)), then each
    /// storage it declares. A step that fails is returned and the others still run, upstream's rule
    /// ("Failure of loading of one volume or storage should not affect others"), so the plugin runs
    /// whatever the list says. A document the manager cannot read refuses the start, as upstream's
    /// plugin refuses it.
    pub fn start<M, B>(
        session: &Session,
        manager: M,
        build_volume: B,
    ) -> zenoh::Result<Vec<StepError>>
    where
        M: FnOnce() -> HostedStorageManager + Send + 'static,
        B: FnMut(&VolumeDecl) -> Result<Box<dyn Volume>, DeclaredVolumeError> + Send + 'static,
    {
        let document = match session
            .config()
            .get(&format!("plugins/{STORAGE_MANAGER_PLUGIN}"))
        {
            Ok(json) => read_document(&json)?,
            Err(_) => StoragePluginConfig::empty(STORAGE_MANAGER_PLUGIN),
        };
        let (changes, received) = mpsc::channel::<Change>();
        let (started, failures) = mpsc::sync_channel(1);
        let weak = session.downgrade();
        let status = Arc::new(Mutex::new(Status::default()));
        let reported = status.clone();
        static MANAGER: ThreadRole = ThreadRole::new("zext-storage");
        let thread = MANAGER.builder().spawn(move || {
            let mut host = Host {
                manager: manager(),
                session: weak,
                build_volume,
                volumes: BTreeMap::new(),
                status: reported,
            };
            if !host.manager.volumes().any(|(id, _)| id == MEMORY_VOLUME) {
                host.manager
                    .register_volume(MEMORY_VOLUME, Box::new(MemoryVolume));
            }
            host.volumes = host
                .manager
                .volumes()
                .map(|(id, volume)| (id.to_owned(), VolumeStatus::started(id, volume)))
                .collect();
            let failures: Vec<StepError> = document
                .volumes
                .iter()
                .cloned()
                .map(ConfigDiff::AddVolume)
                .chain(
                    document
                        .storages
                        .iter()
                        .cloned()
                        .map(ConfigDiff::AddStorage),
                )
                .filter_map(|step| host.apply(&step).err())
                .collect();
            host.report();
            let _ = started.send(failures);
            for change in received {
                let applied = diffs(&change.old, &change.new)
                    .iter()
                    .try_for_each(|step| host.apply(step));
                // What was applied before a failure stays applied, so it is reported either
                // way.
                host.report();
                let _ = change.applied.send(applied);
            }
        })?;
        let failures = failures
            .recv()
            .map_err(|_| "the storage manager's thread ended before the manager started")?;
        let plugin = StorageManagerPlugin {
            changes: Some(changes),
            manager: Some(thread),
            status,
        };
        session.start_plugin(STORAGE_MANAGER_PLUGIN, Box::new(plugin));
        Ok(failures)
    }
}

impl PluginControl for StorageManagerPlugin {
    /// The record of each volume `names` reaches, those that did not come up and those let go of
    /// among them. A volume built into the program carries the manager's versions, as upstream's
    /// memory backend does; one of a library, and one that was never found, states none.
    fn plugins_status(&self, names: &keyexpr) -> Vec<PluginStatusRec<'_>> {
        let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        status
            .volumes
            .iter()
            .filter(|(id, _)| keyexpr::new(*id).is_ok_and(|id| names.includes(id)))
            .map(|(id, volume)| {
                let built_in = volume.path == WZ_STATIC_PLUGIN_PATH;
                PluginStatusRec {
                    name: volume.name.clone().into(),
                    id: id.clone().into(),
                    version: built_in.then(|| VERSION.into()),
                    long_version: built_in.then(|| LONG_VERSION.into()),
                    path: volume.path.clone().into(),
                    state: volume.state,
                    report: volume.report.clone(),
                }
            })
            .collect()
    }
}

impl RunningPluginTrait for StorageManagerPlugin {
    /// The version of this crate, as upstream's storage manager states its crate's
    /// (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @
    /// `const PLUGIN_VERSION: &'static str = plugin_version!();`).
    fn plugin_version(&self) -> &'static str {
        VERSION
    }

    fn plugin_long_version(&self) -> &'static str {
        LONG_VERSION
    }

    /// Apply the difference between the document before and after, in upstream's order, stopping
    /// at the first step that fails and refusing the write (`plugins/zenoh-plugin-storage-manager/src/lib.rs`
    /// @ `fn update`). What was applied before the failure stays applied, as upstream's does: a
    /// torn-down memory storage cannot be made again with its data. The document then keeps its
    /// old value, and the next write is diffed against it.
    fn config_checker(
        &self,
        _path: &str,
        current: &JsonKeyValueMap,
        new: &JsonKeyValueMap,
    ) -> zenoh::Result<Option<JsonKeyValueMap>> {
        let (applied, outcome) = mpsc::sync_channel(1);
        let change = Change {
            old: document_of(current)?,
            new: document_of(new)?,
            applied,
        };
        self.changes
            .as_ref()
            .and_then(|changes| changes.send(change).ok())
            .ok_or("the storage manager is stopped")?;
        outcome
            .recv()
            .map_err(|_| "the storage manager stopped before it applied the change")??;
        Ok(None)
    }

    /// The manager's version, each running volume's path and body and each hosted storage's
    /// config, under `plugin_status_key`, those the query reaches.
    fn adminspace_getter<'a>(
        &'a self,
        key_expr: &'a KeyExpr<'a>,
        plugin_status_key: &str,
    ) -> zenoh::Result<Vec<Response>> {
        let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        let mut leaves = vec![(
            format!("{plugin_status_key}/version"),
            serde_json::Value::from(VERSION),
        )];
        for (id, volume) in &status.volumes {
            if volume.state != PluginState::Started {
                continue;
            }
            leaves.push((
                format!("{plugin_status_key}/volumes/{id}/__path__"),
                serde_json::Value::from(volume.path.as_str()),
            ));
            if let Some(body) = &volume.body {
                leaves.push((format!("{plugin_status_key}/volumes/{id}"), body.clone()));
            }
        }
        for (name, body) in &status.storages {
            leaves.push((format!("{plugin_status_key}/storages/{name}"), body.clone()));
        }
        Ok(leaves
            .into_iter()
            .filter(|(key, _)| keyexpr::new(key).is_ok_and(|key| key.intersects(key_expr)))
            .map(|(key, value)| Response::new(key, value))
            .collect())
    }
}

impl Drop for StorageManagerPlugin {
    fn drop(&mut self) {
        // The manager's thread ends once no change can come, and drops the manager there.
        self.changes.take();
        if let Some(manager) = self.manager.take() {
            let _ = manager.join();
        }
    }
}

/// The manager on its thread, the session it hosts on and the builder of the volumes the document
/// declares.
struct Host<B> {
    manager: HostedStorageManager,
    // Weak, so that the manager, which the node holds through its plugin, does not hold the node.
    session: WeakSession,
    build_volume: B,
    /// Each volume the manager has, had or was asked for, by id, as the last step left it.
    volumes: BTreeMap<String, VolumeStatus>,
    status: Arc<Mutex<Status>>,
}

/// Where the implementation of a volume that `error` kept from being built came from: nothing of
/// one that was not found, which is what tells a volume declared from one loaded.
fn found_at(error: &DeclaredVolumeError) -> Option<&str> {
    match error {
        DeclaredVolumeError::Backend(VolumeBuildError::UnknownBackend(_))
        | DeclaredVolumeError::Library(_) => None,
        DeclaredVolumeError::Backend(
            VolumeBuildError::Unavailable { .. } | VolumeBuildError::UnknownParameters { .. },
        ) => Some(WZ_STATIC_PLUGIN_PATH),
        DeclaredVolumeError::LibraryRefused { path, .. } => Some(path),
    }
}

impl<B> Host<B>
where
    B: FnMut(&VolumeDecl) -> Result<Box<dyn Volume>, DeclaredVolumeError>,
{
    /// One step of the document, upstream's `update` arms.
    fn apply(&mut self, step: &ConfigDiff) -> Result<(), StepError> {
        match step {
            // Upstream's `kill_volume`: the storages the volume made go with it.
            ConfigDiff::DeleteVolume(volume) => {
                self.manager
                    .remove_volume(&volume.name)
                    .ok_or_else(|| StepError::UnknownVolume(volume.name.clone()))?;
                if let Some(stopped) = self.volumes.get_mut(&volume.name) {
                    stopped.state = PluginState::Loaded;
                    stopped.report.clear();
                    stopped.body = None;
                }
                Ok(())
            }
            ConfigDiff::AddVolume(volume) => {
                let built = match (self.build_volume)(volume) {
                    Ok(built) => built,
                    Err(error) => {
                        let reason = error.to_string();
                        let asked = self.volumes.entry(volume.name.clone()).or_insert_with(|| {
                            VolumeStatus {
                                name: volume.backend().to_owned(),
                                path: NOT_LOADED_PLUGIN_PATH.to_owned(),
                                state: PluginState::Declared,
                                report: PluginReport::new(),
                                body: None,
                            }
                        });
                        // The volume of that id goes on running where there is one.
                        if asked.state != PluginState::Started {
                            if let Some(path) = found_at(&error) {
                                asked.name = volume.backend().to_owned();
                                asked.path = path.to_owned();
                                asked.state = PluginState::Loaded;
                            }
                            asked.report.add_error(reason.clone());
                        }
                        return Err(StepError::Volume {
                            volume: volume.name.clone(),
                            reason,
                        });
                    }
                };
                self.volumes.insert(
                    volume.name.clone(),
                    VolumeStatus::started(volume.backend(), built.as_ref()),
                );
                self.manager.register_volume(volume.name.clone(), built);
                Ok(())
            }
            // Upstream's `kill_storage` stops a storage it finds and says nothing of one it does
            // not.
            ConfigDiff::DeleteStorage(storage) => {
                self.manager.remove_storage(&storage.name);
                Ok(())
            }
            ConfigDiff::AddStorage(storage) => self
                .manager
                .add_storage(&self.session, &storage.to_storage_config())
                .map_err(|error| StepError::Storage {
                    storage: storage.name.clone(),
                    reason: error.to_string(),
                }),
        }
    }

    /// Leave what the admin space reports of the manager as it stands. The body of a storage that
    /// is no JSON is left out, as upstream's space replies only what serializes.
    fn report(&self) {
        let volumes = self.volumes.clone();
        let storages = self
            .manager
            .storage_configs()
            .filter_map(|(name, config)| {
                let body = serde_json::from_str(&config.to_admin_json()).ok()?;
                Some((name.to_owned(), body))
            })
            .collect();
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = Status { volumes, storages };
    }
}

/// The storage manager's document its JSON text holds.
fn read_document(json: &str) -> zenoh::Result<StoragePluginConfig> {
    let value: Json5Value = json5::parse(json).map_err(|error| {
        format!("plugins/{STORAGE_MANAGER_PLUGIN} is no JSON5 document: {error}")
    })?;
    StoragePluginConfig::from_json5(STORAGE_MANAGER_PLUGIN, &value).map_err(Into::into)
}

/// The storage manager's document a plugin's check is handed.
fn document_of(map: &JsonKeyValueMap) -> zenoh::Result<StoragePluginConfig> {
    read_document(&serde_json::Value::Object(map.into_serde_map()).to_string())
}

#[cfg(test)]
mod tests;
