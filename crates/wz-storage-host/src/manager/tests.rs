// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use wz_session_core::json5::Json5Value;
use wz_storage::storage_volume::{Capability, MemoryVolume, VolumeError};
use zenoh::Wait;

use super::*;
use crate::tests::{answers, answers_once, open_peer};

/// A manager with the in-memory volume registered as `mem`.
fn manager() -> HostedStorageManager {
    let mut manager = HostedStorageManager::new();
    manager.register_volume("mem", Box::new(MemoryVolume));
    manager
}

/// The in-memory volume, which notes where it put a storage in the storage's config, as the
/// filesystem volume notes its directory.
struct NotingVolume;

impl Volume for NotingVolume {
    fn capability(&self) -> Capability {
        MemoryVolume.capability()
    }

    fn create_storage(
        &self,
        config: &mut StorageConfig,
    ) -> Result<Box<dyn StorageBackend + Send>, VolumeError> {
        config.volume_cfg.push((
            "placed".to_string(),
            Json5Value::String(format!("in memory, as {}", config.name)),
        ));
        MemoryVolume.create_storage(config)
    }
}

/// Turned red by a storage that is not declared on the session, or not on its config's key.
#[test]
fn an_added_storage_answers_what_is_put_under_its_key() {
    let session = open_peer();
    let mut manager = manager();
    manager
        .add_storage(&session, &StorageConfig::new("s", "demo/**", "mem"))
        .expect("the storage is hosted");
    session.put("demo/a", "1").wait().expect("puts");
    let got = answers_once(&session, "demo/**", |got| !got.is_empty());
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].key, "demo/a");
    assert_eq!(got[0].payload, b"1");
    assert!(manager.storage("s").is_some_and(ManagedStorage::is_bound));
}

/// Turned red by a storage hosted on a volume nobody registered.
#[test]
fn a_storage_on_an_unknown_volume_is_not_hosted() {
    let session = open_peer();
    let mut manager = manager();
    let refused = manager.add_storage(&session, &StorageConfig::new("s", "demo/**", "disk"));
    assert!(matches!(
        refused,
        Err(StorageManagerError::Volume(VolumeRegistryError::VolumeNotFound(volume))) if volume == "disk"
    ));
    assert!(manager.is_empty());
}

/// Turned red by a second storage that takes the name of the first, or a refusal that removes
/// the first.
#[test]
fn a_second_storage_of_a_name_is_refused() {
    let session = open_peer();
    let mut manager = manager();
    manager
        .add_storage(&session, &StorageConfig::new("s", "demo/**", "mem"))
        .expect("the first is hosted");
    let refused = manager.add_storage(&session, &StorageConfig::new("s", "other/**", "mem"));
    assert!(matches!(refused, Err(StorageManagerError::DuplicateStorage(name)) if name == "s"));
    assert_eq!(manager.len(), 1);
    let kept: Vec<_> = manager
        .storage_configs()
        .map(|(name, config)| (name.to_string(), config.key_expr.clone()))
        .collect();
    assert_eq!(kept, [("s".to_string(), "demo/**".to_string())]);
}

/// Turned red by a removal that leaves the storage declared.
#[test]
fn a_removed_storage_answers_no_more() {
    let session = open_peer();
    let mut manager = manager();
    manager
        .add_storage(&session, &StorageConfig::new("s", "demo/**", "mem"))
        .expect("the storage is hosted");
    session.put("demo/a", "1").wait().expect("puts");
    answers_once(&session, "demo/**", |got| !got.is_empty());
    assert!(manager.remove_storage("s"));
    assert!(!manager.remove_storage("s"));
    assert!(answers(&session, "demo/**").is_empty());
}

/// Turned red by a volume whose removal leaves its storages hosted, takes another volume's, or
/// removes anything when no such volume is registered.
#[test]
fn removing_a_volume_removes_the_storages_on_it() {
    let session = open_peer();
    let mut manager = manager();
    manager.register_volume("other", Box::new(MemoryVolume));
    for (name, key, volume) in [
        ("a1", "a1/**", "mem"),
        ("b1", "b1/**", "other"),
        ("a2", "a2/**", "mem"),
    ] {
        manager
            .add_storage(&session, &StorageConfig::new(name, key, volume))
            .expect("hosted");
    }
    assert_eq!(manager.remove_volume("absent"), None);
    assert_eq!(manager.len(), 3);
    assert_eq!(
        manager.remove_volume("mem"),
        Some(vec!["a1".to_string(), "a2".to_string()])
    );
    let left: Vec<_> = manager.storage_configs().map(|(name, _)| name).collect();
    assert_eq!(left, ["b1"]);
    let volumes: Vec<_> = manager.volumes().map(|(id, _)| id).collect();
    assert_eq!(volumes, ["other"]);
    assert_eq!(manager.remove_volume("mem"), None);
}

/// Turned red by a manager that keeps the config it was handed rather than the one the volume
/// left.
#[test]
fn the_config_kept_is_the_one_the_volume_left() {
    let session = open_peer();
    let mut manager = HostedStorageManager::new();
    manager.register_volume("noting", Box::new(NotingVolume));
    manager
        .add_storage(&session, &StorageConfig::new("s", "demo/**", "noting"))
        .expect("hosted");
    let (_, config) = manager.storage_configs().next().expect("one storage");
    assert_eq!(
        config.volume_cfg,
        [(
            "placed".to_string(),
            Json5Value::String("in memory, as s".to_string())
        )]
    );
}

/// A storage on the filesystem volume, the volume a backend's name resolves to, keeps what was put
/// under its key past the manager that hosted it. Turned red by a volume built from the name that
/// is not the filesystem's, or a managed storage that does not write through its backend.
#[cfg(feature = "storage-backend-filesystem")]
#[test]
fn a_storage_on_the_filesystem_volume_outlives_its_manager() {
    use crate::volumes::volume_build::build_volume;

    let root = tempfile::tempdir().expect("a directory");
    let params = [(
        "root".to_string(),
        root.path().to_string_lossy().into_owned(),
    )];
    let mut config = StorageConfig::new("durable", "demo/**", "fs");
    config
        .volume_cfg
        .push(("dir".to_string(), Json5Value::String("durable".to_string())));

    let session = open_peer();
    let mut manager = HostedStorageManager::new();
    manager.register_volume(
        "fs",
        build_volume("fs", &params).expect("the volume builds"),
    );
    manager.add_storage(&session, &config).expect("hosted");
    session.put("demo/kept", "v").wait().expect("puts");
    answers_once(&session, "demo/kept", |got| got.len() == 1);
    drop(manager);
    assert!(
        answers(&session, "demo/kept").is_empty(),
        "nothing answers once it is gone"
    );

    let mut manager = HostedStorageManager::new();
    manager.register_volume(
        "fs",
        build_volume("fs", &params).expect("the volume builds"),
    );
    manager
        .add_storage(&session, &config)
        .expect("hosted again");
    let got = answers_once(&session, "demo/kept", |got| got.len() == 1);
    assert_eq!(got[0].payload, b"v");
}

/// Turned red by a managed storage whose wildcard updates nothing sweeps: the collector is
/// started with the storage, on the storage's own schedule.
#[cfg(feature = "storage-mgr-garbage-collection")]
#[test]
fn a_managed_storage_has_its_wildcard_updates_swept() {
    use std::time::{Duration, Instant};

    use wz_session_core::sample::{Sample, TimestampHint};

    let session = open_peer();
    let mut manager = manager();
    let mut config = StorageConfig::new("s", "demo/**", "mem");
    config.garbage_collection.period = Duration::from_millis(10);
    config.garbage_collection.lifespan = Duration::ZERO;
    manager.add_storage(&session, &config).expect("hosted");
    let state = manager.storage("s").expect("hosted").shared_state();
    state.with(|st| {
        st.apply_sample(
            &Sample::new_del("demo/**")
                .with_timestamp(TimestampHint::new(10u64 << 32, &[0x01]).expect("a one-byte id"))
                .record(),
            || unreachable!("the sample is stamped"),
        );
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.with(|st| st.wildcard_registry_lens()) != (0, 0) {
        assert!(Instant::now() < deadline, "the stale entry was never swept");
        std::thread::sleep(Duration::from_millis(5));
    }
}
