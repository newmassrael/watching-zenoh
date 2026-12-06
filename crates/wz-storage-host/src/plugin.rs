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

use std::sync::mpsc;
use std::thread::JoinHandle;

use wz_session_core::json5::{self, Json5Value};
use wz_storage::storage_plugin_config::{
    diffs, ConfigDiff, StoragePluginConfig, VolumeDecl, MEMORY_VOLUME, STORAGE_MANAGER_PLUGIN,
};
use wz_storage::storage_volume::{MemoryVolume, Volume};
use zenoh::internal::plugins::RunningPluginTrait;
use zenoh::session::WeakSession;
use zenoh::Session;
use zenoh_util::ffi::JsonKeyValueMap;

use crate::manager::HostedStorageManager;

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
}

impl StorageManagerPlugin {
    /// Start the storage manager on the node `session` runs on, as the plugin `storage_manager`.
    ///
    /// The manager `manager` makes, on the manager's own thread, is given the memory volume
    /// ([`MEMORY_VOLUME`]) when it has none of that id, then each volume the node's document
    /// declares, which `build_volume` builds, then each storage it declares. A step that fails is
    /// returned and the others still run, upstream's rule ("Failure of loading of one volume or
    /// storage should not affect others"), so the plugin runs whatever the list says. A document
    /// the manager cannot read refuses the start, as upstream's plugin refuses it.
    pub fn start<M, B>(
        session: &Session,
        manager: M,
        build_volume: B,
    ) -> zenoh::Result<Vec<StepError>>
    where
        M: FnOnce() -> HostedStorageManager + Send + 'static,
        B: FnMut(&VolumeDecl) -> Result<Box<dyn Volume>, String> + Send + 'static,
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
        let thread = std::thread::Builder::new()
            .name(String::from("storage-manager"))
            .spawn(move || {
                let mut host = Host {
                    manager: manager(),
                    session: weak,
                    build_volume,
                };
                if !host.manager.volumes().any(|(id, _)| id == MEMORY_VOLUME) {
                    host.manager
                        .register_volume(MEMORY_VOLUME, Box::new(MemoryVolume));
                }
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
                let _ = started.send(failures);
                for change in received {
                    let applied = diffs(&change.old, &change.new)
                        .iter()
                        .try_for_each(|step| host.apply(step));
                    let _ = change.applied.send(applied);
                }
            })?;
        let failures = failures
            .recv()
            .map_err(|_| "the storage manager's thread ended before the manager started")?;
        let plugin = StorageManagerPlugin {
            changes: Some(changes),
            manager: Some(thread),
        };
        session.start_plugin(STORAGE_MANAGER_PLUGIN, Box::new(plugin));
        Ok(failures)
    }
}

impl RunningPluginTrait for StorageManagerPlugin {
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
}

impl<B> Host<B>
where
    B: FnMut(&VolumeDecl) -> Result<Box<dyn Volume>, String>,
{
    /// One step of the document, upstream's `update` arms.
    fn apply(&mut self, step: &ConfigDiff) -> Result<(), StepError> {
        match step {
            // Upstream's `kill_volume`: the storages the volume made go with it.
            ConfigDiff::DeleteVolume(volume) => self
                .manager
                .remove_volume(&volume.name)
                .map(|_| ())
                .ok_or_else(|| StepError::UnknownVolume(volume.name.clone())),
            ConfigDiff::AddVolume(volume) => {
                let built = (self.build_volume)(volume).map_err(|reason| StepError::Volume {
                    volume: volume.name.clone(),
                    reason,
                })?;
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
