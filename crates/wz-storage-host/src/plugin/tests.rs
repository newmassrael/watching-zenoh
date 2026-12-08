// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use std::time::{Duration, Instant};

use zenoh::{Config, Wait};

use super::*;
use crate::tests::{answers, answers_once};

/// The volumes a test's documents declare: the memory backend, and no other.
fn memory_volumes(volume: &VolumeDecl) -> Result<Box<dyn Volume>, String> {
    match volume.backend() {
        "memory" => Ok(Box::new(MemoryVolume)),
        other => Err(format!(
            "no storage backend '{other}' is compiled into this build"
        )),
    }
}

/// A port of the loopback no socket holds now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("the host lends a port")
        .port()
}

/// A peer listening on `port` whose admin space is on and grants the write, opened with `plugin`
/// as its storage manager's document when it names one.
fn admin_peer(port: u16, plugin: Option<&str>) -> Session {
    let mut config = Config::default();
    let mut entries = vec![
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ("scouting/multicast/enabled", "false".to_owned()),
        ("adminspace/enabled", "true".to_owned()),
        ("adminspace/permissions/write", "true".to_owned()),
    ];
    if let Some(plugin) = plugin {
        entries.push(("plugins/storage_manager", plugin.to_owned()));
    }
    for (key, value) in entries {
        config.insert_json5(key, &value).expect("a peer's key");
    }
    zenoh::open(config).wait().expect("the peer opens")
}

/// A peer that dials `port` and listens on nothing.
fn dialler(port: u16) -> Session {
    let mut config = Config::default();
    for (key, value) in [
        ("mode", "\"peer\"".to_owned()),
        ("connect/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ("scouting/multicast/enabled", "false".to_owned()),
    ] {
        config.insert_json5(key, &value).expect("a peer's key");
    }
    zenoh::open(config).wait().expect("the peer opens")
}

/// The manager started on `session` with no volume of its own; what failed of its document.
fn start(session: &Session) -> Vec<StepError> {
    StorageManagerPlugin::start(session, HostedStorageManager::new, memory_volumes)
        .expect("the manager starts")
}

/// The member `path` of the storage manager's document, as JSON, when the document holds it.
fn member(session: &Session, path: &str) -> Option<serde_json::Value> {
    let json = session
        .config()
        .get(&format!("plugins/storage_manager/{path}"))
        .ok()?;
    Some(serde_json::from_str(&json).expect("the configuration holds JSON"))
}

/// What `session`'s get of `selector` is answered, as keys and payloads.
fn stored(session: &Session, selector: &str) -> Vec<(String, Vec<u8>)> {
    answers(session, selector)
        .into_iter()
        .map(|answer| (answer.key, answer.payload))
        .collect()
}

/// Turned red by a check that does not apply the difference of the document (`config_checker`).
#[test]
fn a_storage_the_document_declares_is_hosted_and_let_go_of_with_it() {
    let session = admin_peer(free_port(), None);
    assert_eq!(start(&session), Vec::new());
    session
        .config()
        .insert_json5(
            "plugins/storage_manager/storages/s",
            r#"{ key_expr: "demo/**", volume: "memory" }"#,
        )
        .expect("the manager hosts the storage");
    session.put("demo/a", "one").wait().expect("puts");
    let got = answers_once(&session, "demo/**", |got| !got.is_empty());
    assert_eq!(got[0].key, "demo/a");
    assert_eq!(got[0].payload, b"one");

    session
        .config()
        .insert_json5("plugins/storage_manager/storages", "{}")
        .expect("the manager lets the storage go");
    assert_eq!(stored(&session, "demo/**"), Vec::new());
}

/// The document the node opened with is hosted when the manager starts, and a storage it cannot
/// host is returned while the others are hosted. Turned red by a start that hosts nothing, or one
/// that stops at the first failure.
#[test]
fn the_document_a_node_opens_with_is_hosted_when_the_manager_starts() {
    let session = admin_peer(
        free_port(),
        Some(
            r#"{ volumes: { v: { backend: "memory" } },
                 storages: { bad: { key_expr: "other/**", volume: "absent" },
                             s: { key_expr: "demo/**", volume: "v" } } }"#,
        ),
    );
    assert_eq!(
        start(&session),
        vec![StepError::Storage {
            storage: "bad".to_owned(),
            reason: "no registered volume 'absent' to back the storage".to_owned(),
        }]
    );
    session.put("demo/a", "one").wait().expect("puts");
    let got = answers_once(&session, "demo/**", |got| !got.is_empty());
    assert_eq!(got[0].payload, b"one");
}

/// A write of the document with a step the manager cannot apply is refused and does not land.
/// Turned red by a step whose failure the check does not return.
#[test]
fn a_write_with_a_step_the_manager_cannot_apply_does_not_land() {
    let session = admin_peer(free_port(), None);
    start(&session);
    let config = session.config();
    assert!(config
        .insert_json5(
            "plugins/storage_manager/volumes/v",
            r#"{ backend: "rocksdb" }"#
        )
        .is_err());
    assert_eq!(member(&session, "volumes/v"), None);
    assert!(config
        .insert_json5(
            "plugins/storage_manager/storages/s",
            r#"{ key_expr: "demo/**", volume: "absent" }"#
        )
        .is_err());
    assert_eq!(member(&session, "storages/s"), None);
}

/// A storage intent a peer writes to the node's admin space is hosted, and answers that peer; its
/// removal lets the storage go. The write arrives on the thread that reads the peer's face, and
/// the manager declares the storage from its own: turned red by a check that applies nothing, or
/// one that waits for the thread it runs on.
#[test]
fn a_storage_intent_a_peer_writes_is_hosted_and_answers_it() {
    let port = free_port();
    let node = admin_peer(port, None);
    start(&node);
    let peer = dialler(port);
    let intent = |key: &str, payload: &str| {
        peer.put(
            format!("@/{}/peer/config/{key}", node.zid()),
            payload.to_owned(),
        )
        .wait()
        .expect("puts");
    };

    // The first writes may go before the peers have met.
    let deadline = Instant::now() + Duration::from_secs(10);
    while member(&node, "storages/s1").is_none() {
        assert!(Instant::now() < deadline, "storage-add was never applied");
        intent("storage-add", "s1:demo/**");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        member(&node, "storages/s1"),
        Some(serde_json::json!({ "key_expr": "demo/**", "volume": "memory" }))
    );
    peer.put("demo/a", "one").wait().expect("puts");
    let got = answers_once(&peer, "demo/**", |got| !got.is_empty());
    assert_eq!(got[0].key, "demo/a");
    assert_eq!(got[0].payload, b"one");

    intent("storage-del", "s1");
    let deadline = Instant::now() + Duration::from_secs(10);
    while member(&node, "storages/s1").is_some() {
        assert!(Instant::now() < deadline, "storage-del was never applied");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(stored(&node, "demo/**"), Vec::new());
}

/// A storage a peer adds without naming a volume is placed where the node places such storages:
/// on its filesystem volume, in the directory of the storage's name, recorded in the document in
/// upstream's form, and what is put under its key is answered from there. Turned red by a write
/// of the intent that does not read the node's placement, or a placement without `dir`.
#[cfg(all(feature = "storage-placement", feature = "storage-backend-filesystem"))]
#[test]
fn a_storage_added_without_a_volume_is_placed_on_the_node_s_filesystem_volume() {
    use zenoh::internal::plugins::UnnamedStorageVolume;

    let root = tempfile::tempdir().expect("a directory");
    let root_text = serde_json::to_string(&root.path().to_string_lossy()).expect("a path as JSON");
    let port = free_port();
    let node = admin_peer(port, None);
    let failed = StorageManagerPlugin::start(&node, HostedStorageManager::new, |volume| {
        crate::volumes::volume_build::build_declared_volume(volume).map_err(|e| e.to_string())
    })
    .expect("the manager starts");
    assert_eq!(failed, Vec::new());
    node.config()
        .insert_json5(
            "plugins/storage_manager/volumes/fs",
            &format!("{{ root: {root_text} }}"),
        )
        .expect("the manager hosts the filesystem volume");
    node.place_unnamed_storages(UnnamedStorageVolume::Filesystem("fs".to_owned()));
    let peer = dialler(port);

    // The first writes may go before the peers have met.
    let deadline = Instant::now() + Duration::from_secs(10);
    while member(&node, "storages/s1").is_none() {
        assert!(Instant::now() < deadline, "storage-add was never applied");
        peer.put(
            format!("@/{}/peer/config/storage-add", node.zid()),
            "s1:demo/**",
        )
        .wait()
        .expect("puts");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        member(&node, "storages/s1"),
        Some(serde_json::json!({ "key_expr": "demo/**", "volume": { "id": "fs", "dir": "s1" } }))
    );
    peer.put("demo/a", "one").wait().expect("puts");
    let got = answers_once(&peer, "demo/**", |got| !got.is_empty());
    assert_eq!(got[0].payload, b"one");
    assert!(root.path().join("s1").is_dir(), "the storage's directory");
}

/// A stopped manager has let go of its storages when the stop returns. Turned red by a stop that
/// leaves the manager's thread, and its storages, running.
#[test]
fn a_stopped_manager_lets_go_of_its_storages() {
    let session = admin_peer(
        free_port(),
        Some(r#"{ storages: { s: { key_expr: "demo/**", volume: "memory" } } }"#),
    );
    assert_eq!(start(&session), Vec::new());
    session.put("demo/a", "one").wait().expect("puts");
    answers_once(&session, "demo/**", |got| !got.is_empty());
    assert!(session.stop_plugin(STORAGE_MANAGER_PLUGIN));
    assert_eq!(stored(&session, "demo/**"), Vec::new());
}

/// What the node's admin space answers of `selector`: each key, and its payload read as JSON, or
/// as a JSON string when it is text that is no JSON (a path's leaf is `text/plain`).
fn admin(session: &Session, selector: &str) -> Vec<(String, serde_json::Value)> {
    answers(session, selector)
        .into_iter()
        .map(|answer| {
            let text = String::from_utf8(answer.payload).expect("a text");
            let value = serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text));
            (answer.key, value)
        })
        .collect()
}

/// The manager's part of the admin space reports its version, each registered volume's path and
/// body and each hosted storage's config, as the manager stands after the last change: a storage
/// the document removes is no longer reported. The plugin's record carries its version. Turned red
/// by a part that answers nothing (`adminspace_getter`), one not left again after a change
/// (`host.report()` in the loop), or a record with another version (`plugin_version`).
#[test]
fn the_admin_space_reports_the_managers_volumes_and_storages() {
    let document = r#"{ storages: { s1: { key_expr: "demo/**", volume: "memory" } } }"#;
    let session = admin_peer(free_port(), Some(document));
    assert_eq!(start(&session), Vec::new());
    let part = format!(
        "@/{}/peer/status/plugins/{STORAGE_MANAGER_PLUGIN}",
        session.zid()
    );
    let json = |text: &str| -> serde_json::Value { serde_json::from_str(text).expect("JSON") };
    let storage = read_document(document).expect("a document").storages[0]
        .to_storage_config()
        .to_admin_json();
    let volume = json(&MemoryVolume.admin_status(VERSION));
    // Upstream's path of a statically linked plugin, its memory backend among them, and the
    // version upstream's plugins state, their crate's.
    let path = serde_json::Value::from("__static_lib__");
    let version = serde_json::Value::from(env!("CARGO_PKG_VERSION"));
    assert_eq!(
        admin(&session, &format!("{part}/**")),
        [
            (format!("{part}/__path__"), path.clone()),
            (format!("{part}/storages/s1"), json(&storage)),
            (format!("{part}/version"), version.clone()),
            (format!("{part}/volumes/memory"), volume.clone()),
            (format!("{part}/volumes/memory/__path__"), path.clone()),
        ]
    );
    let [(_, record)]: [(String, serde_json::Value); 1] = admin(
        &session,
        &format!("@/{}/peer/plugins/{STORAGE_MANAGER_PLUGIN}", session.zid()),
    )
    .try_into()
    .expect("one record");
    assert_eq!(record["version"], version);
    // Upstream's long version of a plugin: the git description of the build, or the crate's
    // version when the build has no git, `v` before either.
    assert_eq!(record["long_version"], LONG_VERSION);
    assert!(LONG_VERSION.starts_with('v'), "{LONG_VERSION}");
    assert_eq!(record["path"], path);

    session
        .config()
        .insert_json5("plugins/storage_manager/storages", "{}")
        .expect("the manager lets the storage go");
    assert_eq!(admin(&session, &format!("{part}/storages/*")), Vec::new());
    assert_eq!(
        admin(&session, &format!("{part}/volumes/*")),
        [(format!("{part}/volumes/memory"), volume)]
    );
}
