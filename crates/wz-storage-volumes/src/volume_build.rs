// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The volume a name resolves to: a backend this build carries, named with its parameters
//! ([`build_volume`]), or a volume a storage manager's document declares
//! (`build_declared_volume`, with `adminspace-config-hotreload`), which may name the libraries to
//! load it from. Upstream resolves a backend's name to a plugin it loads
//! (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @ `fn spawn_volume`); wz composes its
//! backends, so a name resolves to a constructor and only a declaration that names a library
//! loads one.
//!
//! Every host of a storage manager resolves volumes here, whichever engine its session runs on.

use wz_storage::storage_volume::Volume;
#[cfg(feature = "adminspace-config-hotreload")]
use {wz_session_core::json5::Json5Value, wz_storage::storage_plugin_config::VolumeDecl};

/// Why a backend name and its parameters could not be turned into a [`Volume`].
///
/// The counterpart of upstream refusing to `declare_dynamic_plugin_by_name` for
/// a backend it cannot find (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @
/// `fn spawn_volume`). wz resolves COMPILED backends instead of `dlopen`ing one,
/// so "not found" here means "not in this build" — which is a different fact and
/// says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VolumeBuildError {
    /// No backend of this name is compiled into this build. It is NOT a claim
    /// that wz has no such backend: `fs` reads this way without
    /// `storage-backend-filesystem`.
    UnknownBackend(String),
    /// The backend was named and asked correctly, and could not be built — the
    /// filesystem volume cannot create or canonicalize its root.
    ///
    /// A volume that names no root is not refused: upstream roots it somewhere
    /// definite (`ZENOH_BACKEND_FS_ROOT`, else under the zenoh home), and a stock
    /// `volumes: { fs: { backend: "fs" } }` names no root and must build.
    Unavailable {
        /// The backend that was asked for.
        backend: String,
        /// Why it could not be built.
        reason: String,
    },
    /// The client sent parameters this backend does not read. Refused rather
    /// than ignored: a volume silently built from a config it did not honour is
    /// a volume the operator cannot reason about, and `?rooot=/srv` must not
    /// produce a volume rooted somewhere else.
    UnknownParameters {
        /// The backend that was asked for.
        backend: String,
        /// The keys it does not read, in the order the payload sent them.
        keys: Vec<String>,
    },
}

impl core::fmt::Display for VolumeBuildError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            VolumeBuildError::UnknownBackend(b) => {
                write!(f, "no storage backend '{b}' is compiled into this build")
            }
            VolumeBuildError::Unavailable { backend, reason } => {
                write!(
                    f,
                    "storage backend '{backend}' could not be built: {reason}"
                )
            }
            VolumeBuildError::UnknownParameters { backend, keys } => {
                write!(
                    f,
                    "storage backend '{backend}' does not read {}",
                    keys.join(", ")
                )
            }
        }
    }
}

impl std::error::Error for VolumeBuildError {}

/// Build the volume a backend name and its parameters name, from the COMPILED
/// backends this build carries.
///
/// The wz counterpart of upstream's `spawn_volume`
/// (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @ `fn spawn_volume`),
/// which resolves a backend name to a dynamic plugin and starts it. wz composes
/// its backends, so this resolves a NAME to a constructor and the refusal for an
/// unknown one names the build rather than a missing library.
///
/// The parameter vocabulary is each backend's own, and it is derived from the
/// constructor rather than invented: `fs` takes `root` because
/// `wz_storage_filesystem::FilesystemVolume::new`
/// takes a `root`. That name is wz's, not mirrored -- upstream's fs volume reads
/// no parameter at all and takes its root from the environment -- so it is
/// OPTIONAL: without it the volume is rooted exactly where upstream's
/// is (`FilesystemVolume::from_env`, which exists only in a build carrying the
/// backend).
///
/// ⚠ `mem` takes NO parameters and says so rather than ignoring them, for the
/// reason [`UnknownParameters`](VolumeBuildError::UnknownParameters) carries.
///
/// ⚠ The dlopen backend (`storage-mgr-dynamic-volume-loading`) is deliberately
/// not reachable from here — see
/// `wz_admin::adminspace::AdminConfigWrite::AddVolume` (a plain span: a build
/// without the admin space has no such item to link), which states why
/// upstream's `paths` field is not carried on the wire.
pub fn build_volume(
    backend: &str,
    volume_cfg: &[(String, String)],
) -> Result<Box<dyn Volume>, VolumeBuildError> {
    /// The keys a backend does not read, preserving the payload's order.
    fn unknown_keys(volume_cfg: &[(String, String)], known: &[&str]) -> Vec<String> {
        volume_cfg
            .iter()
            .map(|(k, _)| k)
            .filter(|k| !known.contains(&k.as_str()))
            .cloned()
            .collect()
    }

    match backend {
        // `memory` is upstream's name for the same backend
        // (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @ `const MEMORY_BACKEND_NAME: &str = "memory";`),
        // and a stock document names it: `volumes: { v: { backend: "memory" } }`.
        "mem" | "memory" => {
            let unknown = unknown_keys(volume_cfg, &[]);
            if !unknown.is_empty() {
                return Err(VolumeBuildError::UnknownParameters {
                    backend: String::from(backend),
                    keys: unknown,
                });
            }
            Ok(Box::new(wz_storage::storage_volume::MemoryVolume))
        }
        #[cfg(feature = "storage-backend-filesystem")]
        "fs" => {
            let unknown = unknown_keys(volume_cfg, &["root"]);
            if !unknown.is_empty() {
                return Err(VolumeBuildError::UnknownParameters {
                    backend: String::from(backend),
                    keys: unknown,
                });
            }
            // `root` is wz's, and optional: without it the volume is
            // rooted where upstream's plugin roots it (see `from_env`).
            let Some(root) = volume_cfg
                .iter()
                .find(|(k, _)| k == "root")
                .map(|(_, v)| v.as_str())
            else {
                return wz_storage_filesystem::FilesystemVolume::from_env()
                    .map(|v| Box::new(v) as Box<dyn Volume>)
                    .map_err(|e| VolumeBuildError::Unavailable {
                        backend: String::from(backend),
                        reason: e.to_string(),
                    });
            };
            Ok(Box::new(wz_storage_filesystem::FilesystemVolume::new(root)))
        }
        other => Err(VolumeBuildError::UnknownBackend(String::from(other))),
    }
}

/// Why [`build_declared_volume`] built no volume.
#[cfg(feature = "adminspace-config-hotreload")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclaredVolumeError {
    /// The volume names one of this build's backends, which could not build it.
    Backend(VolumeBuildError),
    /// The volume names libraries (`__path__`), and none of them loaded; the reason names each
    /// library's refusal.
    Library(String),
    /// The volume names libraries (`__path__`), and the first that loaded refused the volume's
    /// configuration.
    LibraryRefused {
        /// The library.
        path: String,
        /// Why.
        reason: String,
    },
}

#[cfg(feature = "adminspace-config-hotreload")]
impl core::fmt::Display for DeclaredVolumeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Backend(error) => write!(f, "{error}"),
            Self::Library(reason) => f.write_str(reason),
            Self::LibraryRefused { path, reason } => {
                write!(f, "{path} refused its configuration: {reason}")
            }
        }
    }
}

#[cfg(feature = "adminspace-config-hotreload")]
impl std::error::Error for DeclaredVolumeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Backend(error) => Some(error),
            Self::Library(_) | Self::LibraryRefused { .. } => None,
        }
    }
}

/// Build the volume a storage manager's document declares, the declarative twin of
/// [`build_volume`].
///
/// A volume with no `__path__` is one of this build's backends, named by its `backend` or by its
/// own name (upstream's `VolumeConfig::backend`), with the parameters
/// [`declared_parameters`] reads from it.
///
/// A volume WITH `__path__` is loaded from the first path that loads, which is upstream's rule
/// for a plugin declared by paths, and is handed its whole `rest` as its configuration, as
/// upstream hands its `VolumeConfig` to the library. A build without
/// `storage-mgr-dynamic-volume-loading` refuses it by name.
#[cfg(feature = "adminspace-config-hotreload")]
pub fn build_declared_volume(volume: &VolumeDecl) -> Result<Box<dyn Volume>, DeclaredVolumeError> {
    let Some(paths) = &volume.paths else {
        return build_volume(volume.backend(), &declared_parameters(volume))
            .map_err(DeclaredVolumeError::Backend);
    };
    #[cfg(all(unix, feature = "storage-mgr-dynamic-volume-loading"))]
    {
        use crate::dynamic_volume::DynamicVolume;

        let config = (!volume.rest.is_empty())
            .then(|| Json5Value::Object(volume.rest.clone()).to_json5_text());
        let mut failures = Vec::with_capacity(paths.len());
        for path in paths {
            match crate::dynamic_volume::load(path) {
                Ok(opened) => {
                    return match DynamicVolume::open(opened, config.as_deref()) {
                        Ok(volume) => Ok(Box::new(volume)),
                        Err(refused) => Err(DeclaredVolumeError::LibraryRefused {
                            path: path.clone(),
                            reason: refused.reason,
                        }),
                    };
                }
                Err(e) => failures.push(format!("{path}: {e}")),
            }
        }
        Err(DeclaredVolumeError::Library(if failures.is_empty() {
            String::from("`__path__` names no library")
        } else {
            failures.join("; ")
        }))
    }
    #[cfg(not(all(unix, feature = "storage-mgr-dynamic-volume-loading")))]
    {
        let _ = paths;
        Err(DeclaredVolumeError::Library(String::from(
            "this build loads no volume from a library path (it lacks \
             `storage-mgr-dynamic-volume-loading`)",
        )))
    }
}

/// The parameters a declared volume hands one of this build's backends: its `rest` but
/// `backend`, which names the backend and is no parameter of it, in the declaration's order. A
/// value that is not a string reaches the backend as its JSON5 text.
#[cfg(feature = "adminspace-config-hotreload")]
pub fn declared_parameters(volume: &VolumeDecl) -> Vec<(String, String)> {
    volume
        .rest
        .iter()
        .filter(|(key, _)| key != "backend")
        .map(|(key, value)| {
            let text = match value {
                Json5Value::String(s) => s.clone(),
                other => other.to_json5_text(),
            };
            (key.clone(), text)
        })
        .collect()
}

#[cfg(test)]
mod tests;
