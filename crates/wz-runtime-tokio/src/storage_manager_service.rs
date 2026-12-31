// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y62 — the storage MANAGER driver (§5.24): the AP tokio binding that
//! hosts N LIVE [`StorageService`]s over a volume registry, driven by
//! [`StorageConfig`]s.
//!
//! The kernel [`wz_storage::storage_manager::StorageManager`] (R311y57) is
//! the SYNC, runtime-agnostic registry: it resolves a config's `volume_id` to a
//! [`Volume`], creates a backend, and
//! holds the bare [`StorageBackend`] by name. It has no Session — it cannot
//! capture Put/Delete samples or answer queries. [`RuntimeStorageManager`] here
//! is its LIVE counterpart: per [`StorageConfig`] it resolves+creates the
//! backend via a shared
//! [`VolumeRegistry`](wz_storage::storage_manager::VolumeRegistry::create_backend),
//! then declares a live [`StorageService`] on a [`Session`] (a capture
//! subscriber + a queryable, with the config's `strip_prefix` / `complete`
//! applied) and holds it by name. Dropping the manager undeclares every hosted
//! storage (each [`StorageService`]'s RAII `Drop`).
//!
//! ## zenoh anchor
//!
//! Mirrors zenoh's `StorageRuntimeInner` (the `storages` map +
//! `spawn_storage`, `plugins/zenoh-plugin-storage-manager/src/lib.rs:100,263`):
//! `spawn_storage` resolves the volume then `create_and_start_storage` spawns
//! the async StorageService task and the runtime holds a stopper handle. wz's
//! [`RuntimeStorageManager::add_storage`](crate::storage_manager_service::RuntimeStorageManager::add_storage)
//! is the same shape — resolve (via the
//! shared [`VolumeRegistry`]) then declare a live [`StorageService`] — but the
//! service is its own RAII lifetime owner (no separate stopper / task handle),
//! and wz keys storages FLATLY by name (zenoh's outer `volume->name` double-map
//! is for plugin grouping; storage names are unique per manager).
//!
//! ## Lifetime contract: a storage belongs to the manager, not to a session
//!
//! A hosted storage exists from a successful
//! [`add_storage`](crate::storage_manager_service::RuntimeStorageManager::add_storage)
//! until the manager ends it
//! ([`remove_storage`](crate::storage_manager_service::RuntimeStorageManager::remove_storage),
//! [`remove_volume`](crate::storage_manager_service::RuntimeStorageManager::remove_volume)'s
//! cascade,
//! [`stop_plugin`](crate::storage_manager_service::RuntimeStorageManager::stop_plugin)
//! for the storages its
//! document declared) or the manager is dropped. The end of the session that
//! carried the request, or the retraction of the declarations made on it, is not
//! among those. What a session owns is the BINDING, the capture subscriber and
//! the answering queryable; the entry, its name and its data are the manager's.
//! A storage whose session is gone is hosted UNBOUND
//! ([`is_bound`](crate::storage_service::StorageService::is_bound)) until
//! [`rebind_all`](crate::storage_manager_service::RuntimeStorageManager::rebind_all)
//! binds it to a live one, and a refused binding changes nothing else about it.
//!
//! Upstream is the same shape for a stronger reason: its storages sit in the
//! plugin's own `storages` map (`plugins/zenoh-plugin-storage-manager/src/lib.rs`
//! @ `.insert(storage_name, stopper);`), are ended only by `kill_storage` /
//! `kill_volume` (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @
//! `fn kill_storage(&mut self, config: &StorageConfig) {`), and declare their
//! subscriber and queryable on the plugin's OWN session
//! (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @
//! `let session = Arc::new(zenoh::session::init(runtime.clone()).wait()?);`), so
//! no client's session can end one. Even a declaration that fails there leaves
//! the storage in the map: the spawned task that declares it logs
//! (`plugins/zenoh-plugin-storage-manager/src/storages_mgt/service.rs` @
//! `tracing::error!("Error starting storage '{}': {}", self.name, e);`) and
//! returns, while `spawn_storage` has already recorded the storage.
//!
//! wz is narrower on one point on purpose. Only the one rejection that says "the
//! wire was not reachable" (`TransportUnavailable`) leaves a storage hosted
//! unbound; a rejection that is a fact about the storage's own config (a
//! keyexpr the gate refuses, a capacity overflow) is still returned and hosts
//! nothing, because upstream's would be an inert storage no later session could
//! make live, and here the caller can be told at once.
//!
//! ## Why a shared volume registry
//!
//! [`RuntimeStorageManager`] holds a [`VolumeRegistry`] directly — the SAME
//! registry the kernel `StorageManager` composes — for volume registration,
//! `volume_id` resolution, and the resolve+create step
//! ([`register_volume`](RuntimeStorageManager::register_volume) +
//! [`VolumeRegistry::create_backend`](wz_storage::storage_manager::VolumeRegistry::create_backend)),
//! so the registry and its
//! [`VolumeNotFound`](wz_storage::storage_manager::VolumeRegistryError::VolumeNotFound)
//! /
//! [`VolumeCreate`](wz_storage::storage_manager::VolumeRegistryError::VolumeCreate)
//! errors are a single source of truth shared by both managers (no duplicated
//! registry). There is no embedded kernel `StorageManager` and so no dead
//! `storages` map: the kernel manager's hold-the-backend
//! [`add_storage`](wz_storage::storage_manager::StorageManager::add_storage)
//! is the no_std / MCU sync hosting path; here the LIVE services hold their
//! backends instead.

use std::collections::BTreeMap;

use wz_runtime_core::TimeSource;
use wz_session_core::link::SessionRuntime;
use wz_session_core::session_zid::SessionZid;
use wz_storage::storage_backend::StorageBackend;
use wz_storage::storage_config::StorageConfig;
use wz_storage::storage_manager::{VolumeRegistry, VolumeRegistryError};
use wz_storage::storage_volume::Volume;

use crate::session::{Session, Unicast};
use crate::session_glue::SessionLinkActions;
use crate::storage_service::{StorageService, StorageServiceError};
#[cfg(feature = "adminspace-config-hotreload")]
use wz_session_core::json5::Json5Value;
#[cfg(feature = "adminspace-config-hotreload")]
use wz_storage::storage_plugin_config::{
    diffs, ConfigDiff, StoragePluginConfig, VolumeDecl, STORAGE_MANAGER_PLUGIN,
};

/// R2787 — the volume a started storage-manager plugin always has, upstream's
/// `MEMORY_BACKEND_NAME` volume: "The "memory" volume is always available",
/// in upstream's own reference config.
#[cfg(feature = "adminspace-config-hotreload")]
const PLUGIN_MEMORY_VOLUME: &str = "memory";

/// A storage hosted by [`RuntimeStorageManager`]: a live [`StorageService`]
/// over a volume-created backend. The backend is `Box<dyn StorageBackend +
/// Send>` (the [`Volume::create_storage`](wz_storage::storage_volume::Volume::create_storage)
/// output) so one manager hosts heterogeneous backends behind one type.
type HostedStorage<R, T> = StorageService<R, T, Box<dyn StorageBackend + Send>>;

/// R311y496 — one hosted storage: its live service and the [`StorageConfig`] it
/// was declared from.
///
/// The config is held rather than dropped after the declare because a storage
/// OUTLIVES the session its handles are bound to. Re-establishing that binding
/// ([`RuntimeStorageManager::rebind_all`]) needs the same `key_expr` and
/// `complete` the storage was mounted with, and taking them from a caller would
/// make it possible to silently re-mount a storage somewhere else while calling
/// it a rebind.
struct HostedEntry<R: SessionRuntime, T: TimeSource> {
    config: StorageConfig,
    service: HostedStorage<R, T>,
    /// R311y503 — this storage's periodic garbage collector, held for the
    /// storage's lifetime because [`GarbageCollector`] is RAII: dropping the
    /// handle aborts the sweep task, so `remove_storage` tears the collector down
    /// with the service it belongs to. This field IS the production spawn site
    /// the `storage-mgr-garbage-collection` atom was missing — before it, the
    /// collector existed and was unit-tested but nothing in the live storage
    /// lifecycle ever constructed one, so a deployed storage never GC'd its
    /// wildcard registries. zenoh registers its `GarbageCollectionEvent` at the
    /// same point: inside the storage's own start, next to the subscriber and
    /// queryable it declares (`storages_mgt/service.rs:117-137`).
    #[cfg(feature = "storage-mgr-garbage-collection")]
    _gc: crate::storage_gc_service::GarbageCollector,
}

/// Why [`RuntimeStorageManager::add_storage`] failed.
#[derive(Debug)]
pub enum RuntimeStorageManagerError {
    /// A storage with this name is already hosted (names are unique per
    /// manager) — the live-service counterpart of the kernel manager's
    /// [`DuplicateStorage`](wz_storage::storage_manager::StorageManagerError::DuplicateStorage).
    DuplicateStorage(String),
    /// The shared [`VolumeRegistry`] could not resolve the volume or create the
    /// backend (the propagated
    /// [`VolumeRegistryError`]:
    /// `VolumeNotFound` / `VolumeCreate`). Nothing is hosted.
    Volume(VolumeRegistryError),
    /// The live [`StorageService`] declaration was rejected (a bad keyexpr, a
    /// disabled queryable, …). Nothing is hosted.
    Service(StorageServiceError),
}

impl core::fmt::Display for RuntimeStorageManagerError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RuntimeStorageManagerError::DuplicateStorage(n) => {
                write!(f, "a storage named '{n}' is already hosted")
            }
            RuntimeStorageManagerError::Volume(e) => write!(f, "{e}"),
            // StorageServiceError is Debug-only (it wraps Subscribe / Queryable
            // declaration errors), so render it via Debug.
            RuntimeStorageManagerError::Service(e) => {
                write!(f, "storage service declaration failed: {e:?}")
            }
        }
    }
}

/// R2787 — why one step of the storage manager's document could not be applied.
///
/// The `Display` texts are upstream's own log lines where it has one
/// ("Cannot spawn volume", "Cannot find volume … to stop it"), because an
/// operator moving a deployment reads the same log for the same failure.
#[cfg(feature = "adminspace-config-hotreload")]
#[derive(Debug)]
pub enum PluginApplyError {
    /// A `DeleteVolume` named a volume this manager does not have.
    UnknownVolume(String),
    /// A declared volume could not be built from this build's backends.
    Volume {
        /// The volume.
        volume: String,
        /// Why.
        error: wz_storage_volumes::volume_build::VolumeBuildError,
    },
    /// A declared volume names libraries (`__path__`) and none could serve it.
    DynamicVolume {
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
        error: RuntimeStorageManagerError,
    },
}

#[cfg(feature = "adminspace-config-hotreload")]
impl core::fmt::Display for PluginApplyError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PluginApplyError::UnknownVolume(v) => write!(f, "Cannot find volume '{v}' to stop it"),
            PluginApplyError::Volume { volume, error } => {
                write!(f, "Cannot spawn volume '{volume}': {error}")
            }
            PluginApplyError::DynamicVolume { volume, reason } => {
                write!(f, "Cannot spawn volume '{volume}': {reason}")
            }
            PluginApplyError::Storage { storage, error } => {
                write!(f, "Cannot spawn storage '{storage}': {error}")
            }
        }
    }
}

/// The volume a DOCUMENT declared, through the builder every engine's host resolves volumes
/// with ([`build_declared_volume`](wz_storage_volumes::volume_build::build_declared_volume)),
/// its refusal named as upstream's log names it.
#[cfg(feature = "adminspace-config-hotreload")]
fn build_declared_volume(volume: &VolumeDecl) -> Result<Box<dyn Volume>, PluginApplyError> {
    use wz_storage_volumes::volume_build::DeclaredVolumeError;
    wz_storage_volumes::volume_build::build_declared_volume(volume).map_err(|error| match error {
        DeclaredVolumeError::Backend(error) => PluginApplyError::Volume {
            volume: volume.name.clone(),
            error,
        },
        refused
        @ (DeclaredVolumeError::Library(_) | DeclaredVolumeError::LibraryRefused { .. }) => {
            PluginApplyError::DynamicVolume {
                volume: volume.name.clone(),
                reason: refused.to_string(),
            }
        }
    })
}

/// Hosts N live [`StorageService`]s over a volume registry — the AP runtime
/// counterpart of the sync kernel `StorageManager`. Empty by default;
/// register volumes, then add storages from their [`StorageConfig`]s.
pub struct RuntimeStorageManager<R: SessionRuntime, T: TimeSource> {
    /// The shared volume registry — registration + the resolve/create step. No
    /// dead host map (see the module note).
    registry: VolumeRegistry,
    /// The live services and their configs, keyed by storage name (sorted,
    /// BTreeMap order).
    services: BTreeMap<String, HostedEntry<R, T>>,
    /// R2787 — the document the storage-manager PLUGIN is running with, or
    /// `None` when it is not running. Upstream's plugin is a thing that is
    /// started and stopped as its `plugins/storage_manager` document appears
    /// and goes; this is that state, held here because this is the manager it
    /// drives. The storages and volumes a client adds through the intent verbs
    /// are not the plugin's and are not recorded in it.
    #[cfg(feature = "adminspace-config-hotreload")]
    plugin: Option<StoragePluginConfig>,
}

impl<R: SessionRuntime, T: TimeSource> RuntimeStorageManager<R, T> {
    /// An empty manager — no volumes, no storages.
    pub fn new() -> Self {
        Self {
            registry: VolumeRegistry::new(),
            services: BTreeMap::new(),
            #[cfg(feature = "adminspace-config-hotreload")]
            plugin: None,
        }
    }

    /// R2787 — whether the storage-manager plugin is running.
    #[cfg(feature = "adminspace-config-hotreload")]
    pub fn plugin_running(&self) -> bool {
        self.plugin.is_some()
    }

    /// R2787 — stop the storage-manager plugin: every storage and volume its
    /// document declared, then the `memory` volume its start registered. A
    /// plugin that is not running is left alone.
    ///
    /// Upstream stops a plugin by dropping it, and with it everything it
    /// spawned; this is the same set, named, because here the plugin shares its
    /// manager with the intent verbs and must not take their storages with it.
    #[cfg(feature = "adminspace-config-hotreload")]
    pub fn stop_plugin(&mut self) {
        let Some(config) = self.plugin.take() else {
            return;
        };
        for storage in &config.storages {
            self.remove_storage(&storage.name);
        }
        for volume in &config.volumes {
            self.remove_volume(&volume.name);
        }
        self.remove_volume(PLUGIN_MEMORY_VOLUME);
    }

    /// Register `volume` under `volume_id` so a [`StorageConfig`] naming it can
    /// be hosted. Re-registering an id replaces the prior volume for FUTURE
    /// [`add_storage`](Self::add_storage) calls (delegates to the shared
    /// [`VolumeRegistry`]).
    pub fn register_volume(&mut self, volume_id: impl Into<String>, volume: Box<dyn Volume>) {
        self.registry.register_volume(volume_id, volume);
    }

    /// The live storage named `name`, if any — the inspection / query handle
    /// (e.g. [`StorageService::with_state`]).
    pub fn storage(&self, name: &str) -> Option<&HostedStorage<R, T>> {
        self.services.get(name).map(|e| &e.service)
    }

    /// The names of the hosted storages, sorted (BTreeMap order).
    pub fn storage_names(&self) -> impl Iterator<Item = &str> {
        self.services.keys().map(|k| k.as_str())
    }

    /// The number of hosted storages.
    pub fn len(&self) -> usize {
        self.services.len()
    }

    /// Whether no storage is hosted.
    pub fn is_empty(&self) -> bool {
        self.services.is_empty()
    }

    /// Remove and tear down the live storage named `name`, returning whether
    /// one was hosted. Dropping the held [`StorageService`] undeclares its
    /// capture subscriber + queryable (RAII) — the live-service analogue of
    /// zenoh's `StorageMessage::Stop` (`kill_storage`,
    /// `plugin-storage-manager/src/lib.rs:248`). After removal the name is free
    /// to re-add; the add-it counterpart is [`add_storage`](Self::add_storage).
    pub fn remove_storage(&mut self, name: &str) -> bool {
        self.services.remove(name).is_some()
    }

    /// R2696 — unregister the volume named `volume_id` AND tear down every live
    /// storage hosted on it, returning those storages' names in hosted order, or
    /// `None` when no such volume was registered.
    ///
    /// The wz counterpart of upstream's `kill_volume`
    /// (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @ `fn kill_volume`),
    /// and the CASCADE is the whole of it: upstream stops every storage in the
    /// volume's own `storages` map before stopping the volume, because a storage
    /// outliving its volume answers queries out of a backend nothing can
    /// re-create. wz holds no volume-keyed storage map — the ownership is
    /// recorded the other way round, in each hosted
    /// [`StorageConfig::volume_id`](wz_storage::storage_config::StorageConfig)
    /// — so the set is derived here rather than looked up, which is also why this
    /// cannot live on [`VolumeRegistry`]: the registry holds volumes and cannot
    /// see who resolved through it. This is the one layer holding both maps.
    /// (The target is left implicit because the type is already in scope here;
    /// spelling it out is what rustdoc calls a redundant explicit link target,
    /// and Layer C1bz counts one of those exactly as it counts an unresolved
    /// link.)
    ///
    /// An unknown name is refused with no side effect: the hosted set is
    /// computed without mutating, the volume is removed, and the storages go
    /// last. A refusal that has already destroyed live state is not a refusal.
    ///
    /// ⚠ THAT ORDERING IS DEFENSIVE, NOT AN OBSERVABLE DIVERGENCE, and the
    /// distinction was MEASURED rather than assumed — an earlier draft of this
    /// comment claimed the stronger thing and a control proved it empty. The
    /// hosted set is DERIVED from the volume id, so for a volume that is not
    /// registered it is always empty and the two orderings cannot be told apart.
    /// Upstream is the same shape for the same reason (`self.storages.remove(name)`
    /// on an unknown name yields nothing before its `ok_or` refuses), so the
    /// difference in statement order between the two functions has no consequence
    /// either way. What IS observable, and what the witness holds, is that a
    /// refusal is distinguishable from a successful removal of nothing.
    ///
    /// Dropping each [`StorageService`] undeclares its capture subscriber and
    /// queryable (RAII), exactly as [`remove_storage`](Self::remove_storage)
    /// documents — this is that operation over a derived set, not a second
    /// teardown path.
    pub fn remove_volume(&mut self, volume_id: &str) -> Option<Vec<String>> {
        let hosted: Vec<String> = self
            .services
            .iter()
            .filter(|(_, entry)| entry.config.volume_id == volume_id)
            .map(|(name, _)| name.clone())
            .collect();
        if !self.registry.remove_volume(volume_id) {
            return None;
        }
        for name in &hosted {
            self.services.remove(name);
        }
        Some(hosted)
    }

    /// R311y828 — this manager's live state as the admin sub-tree below
    /// `@/<zid>/<whatami>/status/plugins/storage_manager`, the wz analogue of
    /// `StoragesPlugin`'s `adminspace_getter`
    /// (`zenoh-plugin-storage-manager/src/lib.rs:336-389`). Feed the result to
    /// [`AdminPlugin::with_status_leaves`](wz_admin::adminspace::AdminPlugin::with_status_leaves)
    /// on the `storage_manager` record the admin handler builds, and the answerer
    /// serves it.
    ///
    /// The leaves, in upstream's own emission order:
    ///
    /// - `version` — the version this crate states in the `storage_manager`
    ///   record, as upstream states `StoragesPlugin::PLUGIN_VERSION` in both
    ///   (`:349-353`). Every registered volume's own body takes the same version.
    /// - `volumes/<id>/__path__` and `volumes/<id>` — one pair per REGISTERED
    ///   volume (`:353-368`). Registered, not merely used: upstream walks its
    ///   volume plugin manager, so a volume that currently backs no storage still
    ///   appears, and an operator can tell "no such volume" from "that volume has
    ///   no storages".
    /// - `storages/<name>` — one per HOSTED storage (`:370-388`), body the
    ///   storage's config, which is what upstream's `GetStatus` round-trip
    ///   ultimately answers with. wz reads it straight off the retained
    ///   `StorageConfig` instead of messaging the storage task: the config is
    ///   immutable for the storage's lifetime, so the message would be a slower
    ///   route to the same bytes — and upstream needs it only because its config
    ///   lives inside the task.
    ///
    /// Taking a snapshot is what lets an admin handler that cannot borrow the
    /// manager (`Send + 'static`) still report it; the caller refreshes the
    /// snapshot wherever it already reflects a storage add/remove, so the
    /// freshness contract is the one it already keeps for the `Started` bit.
    #[cfg(feature = "adminspace-plugins-handlers")]
    pub fn admin_status_leaves(&self) -> Vec<wz_admin::adminspace::AdminPluginStatusLeaf> {
        use wz_admin::adminspace::{AdminPluginStatusLeaf, WZ_STATIC_PLUGIN_PATH};

        let version = crate::PLUGIN_VERSION;
        let mut leaves = Vec::new();
        let mut version_json = String::new();
        wz_session_core::json::escape_into(version, &mut version_json);
        leaves.push(AdminPluginStatusLeaf::new("version", version_json));
        for (id, volume) in self.registry.volumes() {
            let path = volume
                .admin_path()
                .unwrap_or_else(|| String::from(WZ_STATIC_PLUGIN_PATH));
            let mut path_json = String::new();
            wz_session_core::json::escape_into(&path, &mut path_json);
            leaves.push(AdminPluginStatusLeaf::new(
                format!("volumes/{id}/__path__"),
                path_json,
            ));
            // R2804 — the volume's OWN body: the capability by default, and
            // what upstream's counterpart reports where the volume carries it
            // (`Volume::admin_status`).
            leaves.push(AdminPluginStatusLeaf::new(
                format!("volumes/{id}"),
                volume.admin_status(version),
            ));
        }
        for (name, entry) in &self.services {
            leaves.push(AdminPluginStatusLeaf::new(
                format!("storages/{name}"),
                entry.config.to_admin_json(),
            ));
        }
        leaves
    }
}

impl<R: SessionRuntime, T: TimeSource> Default for RuntimeStorageManager<R, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R, T> RuntimeStorageManager<R, T>
where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    /// Host a new live storage from `config` on `session`: resolve
    /// `config.volume_id` to a registered volume + create its backend (via the
    /// shared [`VolumeRegistry`]), then declare a live [`StorageService`] (capture
    /// subscriber + queryable, with the config's `key_expr` / `complete` /
    /// `strip_prefix` applied) and hold it by `config.name`. The live-service
    /// shape of zenoh `spawn_storage`. Errors — and hosts nothing — if the name
    /// is already hosted
    /// ([`DuplicateStorage`](RuntimeStorageManagerError::DuplicateStorage)), the
    /// volume is unresolved / fails
    /// ([`Volume`](RuntimeStorageManagerError::Volume)), or the service
    /// declaration is rejected for a reason about the storage's own config
    /// ([`Service`](RuntimeStorageManagerError::Service)). A declaration the
    /// `session` could not carry because its transport is gone is NOT an error:
    /// the storage is hosted unbound, per the module's lifetime contract, and
    /// [`rebind_all`](Self::rebind_all) binds it to the next live session.
    /// `local_zid` is the storage's fallback-stamp identity.
    /// R311y503 — the extra bounds sit on the METHOD, not on the impl block, so
    /// only the path that now spawns a task carries them: the collector is a
    /// `tokio::spawn`, which needs the session's runtime and clock to be `Send`
    /// and `'static`. Every production caller (the `TokioSession` storage host)
    /// already satisfies them.
    pub fn add_storage(
        &mut self,
        session: &Session<R, T, Unicast>,
        config: &StorageConfig,
        local_zid: SessionZid,
    ) -> Result<(), RuntimeStorageManagerError>
    where
        R: 'static,
        T: Send + Sync,
        Session<R, T, Unicast>: Clone + Send + 'static,
    {
        if self.services.contains_key(&config.name) {
            return Err(RuntimeStorageManagerError::DuplicateStorage(
                config.name.clone(),
            ));
        }
        // Resolve + create via the shared volume registry (the SSOT); the
        // backend is NOT held there — the live service owns it.
        //
        // R2802 — on a COPY the volume may amend, and it is the amended copy this
        // entry keeps: upstream's storage keeps the config its volume handed
        // back, and that is what its admin status reports (the fs backend's
        // `dir_full_path`).
        let mut config = config.clone();
        let backend = self
            .registry
            .create_backend(&mut config)
            .map_err(RuntimeStorageManagerError::Volume)?;
        let service = StorageService::declare_with_backend(session, &config, local_zid, backend)
            .map_err(RuntimeStorageManagerError::Service)?;
        // The storage's periodic GC, started WITH the storage and torn down with
        // it (the handle lives in the entry). zenoh does this inside the storage's
        // own start; wz's equivalent lifetime owner is this manager, which is what
        // `remove_storage` drops. Spawned AFTER the declaration succeeds, so a
        // rejected storage leaves no orphan task behind.
        #[cfg(feature = "storage-mgr-garbage-collection")]
        let gc = crate::storage_gc_service::GarbageCollector::spawn(
            session,
            service.shared_state(),
            config.garbage_collection.clone(),
            &config.name,
        );
        self.services.insert(
            config.name.clone(),
            HostedEntry {
                config,
                service,
                #[cfg(feature = "storage-mgr-garbage-collection")]
                _gc: gc,
            },
        );
        Ok(())
    }

    /// R311y496 — re-establish every hosted storage's declaration on `session`,
    /// keeping all stored data
    /// ([`StorageService::rebind`](crate::storage_service::StorageService::rebind)).
    ///
    /// A host that serves ONE client session at a time must call this on each
    /// accepted session. A storage is created on whichever session carried the
    /// request that created it, and its capture subscriber and answering
    /// queryable die with that session; without a rebinding, every later client
    /// reaches a storage that is hosted (`len() > 0`, so the admin plane reports
    /// it live) yet captures nothing and answers nothing. That divergence — the
    /// admin plane and the storage plane disagreeing about the same storage — is
    /// what R311y496 measured against a real zenoh-pico before fixing it.
    ///
    /// Applies to every hosted storage or to none: the first failure is
    /// returned, and the storages already rebound in this call keep their new
    /// binding (a partial rebinding is strictly better than none, and the caller
    /// that gets an `Err` is expected to drop the session rather than serve on
    /// it). Hosting nothing is a no-op success.
    pub fn rebind_all(
        &mut self,
        session: &Session<R, T, Unicast>,
        local_zid: SessionZid,
    ) -> Result<(), RuntimeStorageManagerError> {
        for entry in self.services.values_mut() {
            entry
                .service
                .rebind(session, &entry.config, local_zid)
                .map_err(RuntimeStorageManagerError::Service)?;
        }
        Ok(())
    }

    /// R2787 — start the storage-manager plugin with `config`, as upstream's
    /// `plugins/zenoh-plugin-storage-manager/src/lib.rs` @ `fn new(runtime: DynamicRuntime, config: PluginConfig) -> ZResult<Self> {`
    /// does: the `memory` volume, then every declared volume, then every
    /// declared storage. A step that fails is RETURNED and the rest still run —
    /// upstream's own words for it are "Failure of loading of one volume or
    /// storage should not affect others" — so the plugin is running afterwards
    /// whatever the list says, exactly as upstream's is.
    ///
    /// ⚠ UPSTREAM ALSO REFUSES TO START WITHOUT `timestamping`, and wz does not:
    /// the refusal exists because a stored sample must carry a timestamp and
    /// upstream's session can only mint one with an HLC. A wz storage stamps an
    /// unstamped sample itself (the `local_zid` it is given here is that
    /// stamp's identity), so the precondition holds by construction.
    #[cfg(feature = "adminspace-config-hotreload")]
    pub fn start_plugin(
        &mut self,
        session: &Session<R, T, Unicast>,
        config: StoragePluginConfig,
        local_zid: SessionZid,
    ) -> Vec<PluginApplyError>
    where
        R: 'static,
        T: Send + Sync,
        Session<R, T, Unicast>: Clone + Send + 'static,
    {
        self.register_volume(
            PLUGIN_MEMORY_VOLUME,
            Box::new(wz_storage::storage_volume::MemoryVolume),
        );
        let mut failures = Vec::new();
        let steps = config
            .volumes
            .iter()
            .cloned()
            .map(ConfigDiff::AddVolume)
            .chain(config.storages.iter().cloned().map(ConfigDiff::AddStorage));
        for step in steps {
            if let Err(e) = self.apply_plugin_step(session, &step, local_zid) {
                failures.push(e);
            }
        }
        self.plugin = Some(config);
        failures
    }

    /// R2787 — move the running plugin from `old` to `new`, as upstream's
    /// `plugins/zenoh-plugin-storage-manager/src/lib.rs` @ `fn update<I: IntoIterator<Item = ConfigDiff>>(&mut self, diffs: I) -> ZResult<()> {`
    /// does: the `diffs` in their order, STOPPING at the first that fails.
    ///
    /// ⚠ WHAT WAS APPLIED BEFORE THE FAILURE STAYS APPLIED, and that is
    /// upstream's shape, not an oversight here: its loop returns at the first
    /// `?`. A rollback would have to re-create a torn-down memory storage WITH
    /// its data, which nothing can, so offering one would be a pretence. The
    /// caller refuses the config write, so the section keeps `old`, and the
    /// next write is diffed against it — which re-attempts what did not land.
    ///
    /// ⚠ A CHANGED VOLUME TAKES ITS STORAGES WITH IT, also upstream's: the
    /// volume's delete is upstream's `kill_volume`, which stops every storage on
    /// it, and a storage whose OWN declaration did not change earns no add in
    /// the diff, so it is not re-created.
    #[cfg(feature = "adminspace-config-hotreload")]
    pub fn update_plugin(
        &mut self,
        session: &Session<R, T, Unicast>,
        old: &StoragePluginConfig,
        new: StoragePluginConfig,
        local_zid: SessionZid,
    ) -> Result<(), PluginApplyError>
    where
        R: 'static,
        T: Send + Sync,
        Session<R, T, Unicast>: Clone + Send + 'static,
    {
        for step in diffs(old, &new) {
            self.apply_plugin_step(session, &step, local_zid)?;
        }
        self.plugin = Some(new);
        Ok(())
    }

    /// One step of the plugin's document applied to this manager — upstream's
    /// `update` arms, each on the operation this manager already has.
    #[cfg(feature = "adminspace-config-hotreload")]
    fn apply_plugin_step(
        &mut self,
        session: &Session<R, T, Unicast>,
        step: &ConfigDiff,
        local_zid: SessionZid,
    ) -> Result<(), PluginApplyError>
    where
        R: 'static,
        T: Send + Sync,
        Session<R, T, Unicast>: Clone + Send + 'static,
    {
        match step {
            ConfigDiff::DeleteVolume(volume) => self
                .remove_volume(&volume.name)
                .map(|_| ())
                .ok_or_else(|| PluginApplyError::UnknownVolume(volume.name.clone())),
            ConfigDiff::AddVolume(volume) => {
                let built = build_declared_volume(volume)?;
                self.register_volume(volume.name.clone(), built);
                Ok(())
            }
            // Upstream's `kill_storage` stops a storage it finds and says
            // nothing about one it does not.
            ConfigDiff::DeleteStorage(storage) => {
                self.remove_storage(&storage.name);
                Ok(())
            }
            ConfigDiff::AddStorage(storage) => self
                .add_storage(session, &storage.to_storage_config(), local_zid)
                .map_err(|error| PluginApplyError::Storage {
                    storage: storage.name.clone(),
                    error,
                }),
        }
    }
}

/// R2787 — the storage manager as a running plugin: the validator and the
/// notification plane a `plugins/storage_manager` write reaches
/// ([`crate::plugins_config::PluginsSink`]).
///
/// Built per write around the manager a host holds, because the manager is
/// task-local (the `Volume` trait carries no `Send`) and a sink only BORROWS
/// it for the one call. What a start could not do is not an error of the write
/// that triggered it — upstream logs it — so it is kept for the host to log
/// ([`Self::take_reports`]).
///
/// * Validator: a plugin other than `storage_manager` is not this host's to
///   check, and a storage manager that is not running has nothing to check —
///   both accept, as upstream accepts for a plugin it has not started. A
///   running one parses the old and the new document and applies the
///   difference; a document it cannot read, or a step it cannot apply,
///   refuses the write.
/// * Notification plane: the document appearing starts the plugin, and its
///   going stops it.
#[cfg(feature = "adminspace-config-hotreload")]
pub struct StorageManagerSink<'a, R: SessionRuntime, T: TimeSource> {
    manager: core::cell::RefCell<&'a mut RuntimeStorageManager<R, T>>,
    session: &'a Session<R, T, Unicast>,
    local_zid: SessionZid,
    reports: core::cell::RefCell<Vec<String>>,
}

#[cfg(feature = "adminspace-config-hotreload")]
impl<'a, R: SessionRuntime, T: TimeSource> StorageManagerSink<'a, R, T> {
    /// A sink over `manager`, hosting storages on `session` with `local_zid`
    /// as their stamping identity.
    pub fn new(
        manager: &'a mut RuntimeStorageManager<R, T>,
        session: &'a Session<R, T, Unicast>,
        local_zid: SessionZid,
    ) -> Self {
        Self {
            manager: core::cell::RefCell::new(manager),
            session,
            local_zid,
            reports: core::cell::RefCell::new(Vec::new()),
        }
    }

    /// What happened that the host should log and that refused nothing: a
    /// start's failed steps, or a document a start could not read.
    pub fn take_reports(&self) -> Vec<String> {
        core::mem::take(&mut *self.reports.borrow_mut())
    }
}

#[cfg(feature = "adminspace-config-hotreload")]
impl<R, T> crate::plugins_config::PluginsSink for StorageManagerSink<'_, R, T>
where
    R: SessionRuntime + 'static,
    T: TimeSource + Send + Sync + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
    Session<R, T, Unicast>: Clone + Send + 'static,
{
    fn check_config(
        &self,
        plugin: &str,
        _path: &str,
        current: &Json5Value,
        new: &Json5Value,
    ) -> Result<Option<Json5Value>, String> {
        if plugin != STORAGE_MANAGER_PLUGIN {
            return Ok(None);
        }
        let mut manager = self.manager.borrow_mut();
        if !manager.plugin_running() {
            return Ok(None);
        }
        let old = StoragePluginConfig::from_json5(plugin, current).map_err(|e| e.to_string())?;
        let new = StoragePluginConfig::from_json5(plugin, new).map_err(|e| e.to_string())?;
        manager
            .update_plugin(self.session, &old, new, self.local_zid)
            .map_err(|e| e.to_string())?;
        Ok(None)
    }

    fn plugins_changed(&self, plugins: &crate::plugins_config::PluginsConfig) {
        let mut manager = self.manager.borrow_mut();
        match (
            plugins.plugin(STORAGE_MANAGER_PLUGIN),
            manager.plugin_running(),
        ) {
            (Some(doc), false) => {
                match StoragePluginConfig::from_json5(STORAGE_MANAGER_PLUGIN, doc) {
                    Ok(config) => {
                        let failures = manager.start_plugin(self.session, config, self.local_zid);
                        self.reports
                            .borrow_mut()
                            .extend(failures.iter().map(ToString::to_string));
                    }
                    Err(e) => self.reports.borrow_mut().push(format!(
                        "Failed to load plugin `{STORAGE_MANAGER_PLUGIN}`: {e}"
                    )),
                }
            }
            (None, true) => manager.stop_plugin(),
            _ => {}
        }
    }
}
