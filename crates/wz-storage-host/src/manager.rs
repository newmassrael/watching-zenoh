// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The storages a host keeps on sessions of the Rust API, by name, over a registry of named
//! volumes: upstream's storage manager (`plugins/zenoh-plugin-storage-manager/src/lib.rs`
//! @ `fn spawn_storage`), which resolves a storage's volume, has it create the storage's
//! backend, and starts the storage on its session.
//!
//! A storage belongs to the manager from [`HostedStorageManager::add_storage`] until the manager
//! removes it ([`HostedStorageManager::remove_storage`], or the cascade of
//! [`HostedStorageManager::remove_volume`]) or is dropped; dropping it undeclares the storage and
//! ends its drivers. The session holds its declarations for its whole life and declares them to
//! each peer as the peer comes, so a storage here needs no binding again; a host that serves one
//! client session after another is the tokio engine's, whose manager rebinds.
//!
//! The manager is not `Send`: a volume need not be (a loaded library's is not), so a host keeps
//! the manager on one thread and hands it what arrives on the session's callbacks.

use std::collections::BTreeMap;

use zenoh::Session;

use wz_storage::storage_backend::StorageBackend;
use wz_storage::storage_config::StorageConfig;
use wz_storage::storage_manager::{VolumeRegistry, VolumeRegistryError};
#[cfg(feature = "storage-mgr-garbage-collection")]
use wz_storage::storage_service::SharedState;
use wz_storage::storage_volume::Volume;

#[cfg(feature = "storage-mgr-garbage-collection")]
use crate::garbage_collector::GarbageCollector;
use crate::{session_zid, HostedStorage, HostedStorageError, SessionHost};

/// A storage the manager hosts: a backend its volume created, of whatever type the volume's.
pub type ManagedStorage = HostedStorage<Box<dyn StorageBackend + Send>>;

/// Why [`HostedStorageManager::add_storage`] hosted nothing.
#[derive(Debug)]
pub enum StorageManagerError {
    /// A storage of this name is hosted already; a name is one storage's.
    DuplicateStorage(String),
    /// The storage's volume is not registered, or could not create its backend.
    Volume(VolumeRegistryError),
    /// The session refused the storage's declarations.
    Service(HostedStorageError),
    /// The host could not start the thread that sweeps the storage's wildcard updates.
    #[cfg(feature = "storage-mgr-garbage-collection")]
    Collector(std::io::Error),
}

impl core::fmt::Display for StorageManagerError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::DuplicateStorage(name) => write!(f, "a storage named '{name}' is already hosted"),
            Self::Volume(error) => write!(f, "{error}"),
            // The service's error names the declaration it refused, and has no text of its own.
            Self::Service(error) => write!(f, "storage service declaration failed: {error:?}"),
            #[cfg(feature = "storage-mgr-garbage-collection")]
            Self::Collector(error) => {
                write!(f, "the storage's garbage collector did not start: {error}")
            }
        }
    }
}

impl std::error::Error for StorageManagerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        #[cfg(feature = "storage-mgr-garbage-collection")]
        if let Self::Collector(error) = self {
            return Some(error);
        }
        None
    }
}

/// One hosted storage: the storage, the config it was declared from as its volume left it, and
/// its drivers.
struct Entry {
    config: StorageConfig,
    storage: ManagedStorage,
    #[cfg(feature = "storage-mgr-garbage-collection")]
    _collector: GarbageCollector,
}

/// The sweep of the storage `config` describes, whose data is `state`, on the config's schedule.
#[cfg(feature = "storage-mgr-garbage-collection")]
fn collector_of<B>(
    state: SharedState<B>,
    config: &StorageConfig,
) -> std::io::Result<GarbageCollector>
where
    B: StorageBackend + Send + 'static,
{
    GarbageCollector::spawn(state, config.garbage_collection.clone(), &config.name)
}

/// The storages a host keeps, by name, over a registry of named volumes. Empty at first: register
/// the volumes, then add the storages their configs describe.
#[derive(Default)]
pub struct HostedStorageManager {
    registry: VolumeRegistry,
    storages: BTreeMap<String, Entry>,
}

impl HostedStorageManager {
    /// A manager with no volume and no storage.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register `volume` as `volume_id`, for the storages added from here on; one registered
    /// under the id before goes on backing the storages it created.
    pub fn register_volume(&mut self, volume_id: impl Into<String>, volume: Box<dyn Volume>) {
        self.registry.register_volume(volume_id, volume);
    }

    /// The registered volumes, by id.
    pub fn volumes(&self) -> impl Iterator<Item = (&str, &dyn Volume)> {
        self.registry.volumes()
    }

    /// Host on `session` the storage `config` describes: its volume creates its backend, the
    /// storage declares its capture and its answer, and with `storage-mgr-garbage-collection`
    /// its wildcard updates are swept on its config's schedule. The storage stamps with the
    /// session's zid ([`session_zid`]). Nothing is hosted when any step fails.
    ///
    /// The config kept is the one the volume left: a volume may amend it, as upstream's keeps the
    /// config its volume handed back.
    pub fn add_storage(
        &mut self,
        session: &Session,
        config: &StorageConfig,
    ) -> Result<(), StorageManagerError> {
        if self.storages.contains_key(&config.name) {
            return Err(StorageManagerError::DuplicateStorage(config.name.clone()));
        }
        let mut config = config.clone();
        let backend = self
            .registry
            .create_backend(&mut config)
            .map_err(StorageManagerError::Volume)?;
        let storage = ManagedStorage::declare_with_backend(
            &SessionHost::new(session),
            &config,
            session_zid(session),
            backend,
        )
        .map_err(StorageManagerError::Service)?;
        #[cfg(feature = "storage-mgr-garbage-collection")]
        let collector = collector_of(storage.shared_state(), &config)
            .map_err(StorageManagerError::Collector)?;
        self.storages.insert(
            config.name.clone(),
            Entry {
                config,
                storage,
                #[cfg(feature = "storage-mgr-garbage-collection")]
                _collector: collector,
            },
        );
        Ok(())
    }

    /// Remove the storage named `name`, undeclaring it and ending its drivers; whether one was
    /// hosted. Upstream's `kill_storage`.
    pub fn remove_storage(&mut self, name: &str) -> bool {
        self.storages.remove(name).is_some()
    }

    /// Unregister the volume `volume_id` and remove every storage on it, upstream's
    /// `kill_volume` (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @ `fn kill_volume`):
    /// a storage does not outlive the volume it was created from. The names of the storages
    /// removed, in name order, or `None`, removing nothing, when no such volume is registered.
    pub fn remove_volume(&mut self, volume_id: &str) -> Option<Vec<String>> {
        if !self.registry.remove_volume(volume_id) {
            return None;
        }
        let on_volume: Vec<String> = self
            .storages
            .iter()
            .filter(|(_, entry)| entry.config.volume_id == volume_id)
            .map(|(name, _)| name.clone())
            .collect();
        for name in &on_volume {
            self.storages.remove(name);
        }
        Some(on_volume)
    }

    /// The storage named `name`.
    pub fn storage(&self, name: &str) -> Option<&ManagedStorage> {
        self.storages.get(name).map(|entry| &entry.storage)
    }

    /// The hosted storages' names and configs, in name order: what an admin space reports of
    /// each.
    pub fn storage_configs(&self) -> impl Iterator<Item = (&str, &StorageConfig)> {
        self.storages
            .iter()
            .map(|(name, entry)| (name.as_str(), &entry.config))
    }

    /// The number of hosted storages.
    pub fn len(&self) -> usize {
        self.storages.len()
    }

    /// Whether no storage is hosted.
    pub fn is_empty(&self) -> bool {
        self.storages.is_empty()
    }
}

#[cfg(test)]
mod tests;
