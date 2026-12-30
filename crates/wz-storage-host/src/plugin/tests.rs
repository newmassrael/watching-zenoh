// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use wz_host_test_support::seeds::each_seed;
use zenoh::test_support::{Node, World};
use zenoh::Wait;

use super::*;
use crate::tests::{answers, world};

/// The volumes a test's documents declare: the memory backend, and no other.
fn memory_volumes(volume: &VolumeDecl) -> Result<Box<dyn Volume>, String> {
    match volume.backend() {
        "memory" => Ok(Box::new(MemoryVolume)),
        other => Err(format!(
            "no storage backend '{other}' is compiled into this build"
        )),
    }
}

/// A peer of `world` that listens on its first locator, whose admin space is on and grants the
/// write, opened with `plugin` as its storage manager's document when it names one.
fn admin_peer(world: &Arc<World>, plugin: Option<&str>) -> Node {
    let at = World::locator(0);
    let plugins = plugin
        .map(|document| format!("plugins: {{ storage_manager: {document} }},"))
        .unwrap_or_default();
    world.opened(
        &format!(
            r#"{{ mode: "peer", listen: {{ endpoints: ["{at}"] }}, {plugins}
                  adminspace: {{ enabled: true, permissions: {{ write: true }} }} }}"#
        ),
        "the node opens",
    )
}

/// A peer of `world` that dialled [`admin_peer`] and met it.
fn dialler(world: &Arc<World>) -> Node {
    let at = World::locator(0);
    let peer = world.opened(
        &format!(r#"{{ mode: "peer", connect: {{ endpoints: ["{at}"] }} }}"#),
        "the dialling peer opens",
    );
    world.turns_to_rest();
    peer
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
fn stored(world: &World, session: &Session, selector: &str) -> Vec<(String, Vec<u8>)> {
    answers(world, session, selector)
        .into_iter()
        .map(|answer| (answer.key, answer.payload))
        .collect()
}

/// Turned red by a check that does not apply the difference of the document (`config_checker`).
#[test]
fn a_storage_the_document_declares_is_hosted_and_let_go_of_with_it() {
    let world = world();
    let session = admin_peer(&world, None);
    assert_eq!(start(&session), Vec::new());
    session
        .config()
        .insert_json5(
            "plugins/storage_manager/storages/s",
            r#"{ key_expr: "demo/**", volume: "memory" }"#,
        )
        .expect("the manager hosts the storage");
    session.put("demo/a", "one").wait().expect("puts");
    let got = answers(&world, &session, "demo/**");
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].key, "demo/a");
    assert_eq!(got[0].payload, b"one");

    session
        .config()
        .insert_json5("plugins/storage_manager/storages", "{}")
        .expect("the manager lets the storage go");
    assert_eq!(stored(&world, &session, "demo/**"), Vec::new());
}

/// The document the node opened with is hosted when the manager starts, and a storage it cannot
/// host is returned while the others are hosted. Turned red by a start that hosts nothing, or one
/// that stops at the first failure.
#[test]
fn the_document_a_node_opens_with_is_hosted_when_the_manager_starts() {
    let world = world();
    let session = admin_peer(
        &world,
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
    let got = answers(&world, &session, "demo/**");
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].payload, b"one");
}

/// A write of the document with a step the manager cannot apply is refused and does not land.
/// Turned red by a step whose failure the check does not return.
#[test]
fn a_write_with_a_step_the_manager_cannot_apply_does_not_land() {
    let world = world();
    let session = admin_peer(&world, None);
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

/// The steps a refused write applied before the one that failed stay applied, and the document keeps
/// what it said: a storage whose key moved is let go of and hosted again under its name, on the new
/// key, and the one after it, on a volume no one declared, refuses the write. Turned red by a change
/// that is undone where a step of it fails, or one whose steps are not run in their order.
#[test]
fn a_refused_write_leaves_the_steps_before_the_failure_applied() {
    let world = world();
    let session = admin_peer(
        &world,
        Some(r#"{ storages: { s: { key_expr: "old/**", volume: "memory" } } }"#),
    );
    assert_eq!(start(&session), Vec::new());
    assert!(session
        .config()
        .insert_json5(
            "plugins/storage_manager/storages",
            r#"{ s: { key_expr: "new/**", volume: "memory" },
                 z: { key_expr: "z/**", volume: "absent" } }"#
        )
        .is_err());
    assert_eq!(
        member(&session, "storages"),
        Some(serde_json::json!({ "s": { "key_expr": "old/**", "volume": "memory" } }))
    );
    for key in ["old/a", "new/a", "z/a"] {
        session.put(key, "one").wait().expect("puts");
    }
    assert_eq!(
        stored(&world, &session, "**"),
        [("new/a".to_owned(), b"one".to_vec())]
    );
}

/// A storage intent a peer writes to the node's admin space is hosted, and answers that peer; its
/// removal lets the storage go. The write arrives on the thread that reads the peer's face, and
/// the manager declares the storage from its own: turned red by a check that applies nothing, or
/// one that waits for the thread it runs on.
#[test]
fn a_storage_intent_a_peer_writes_is_hosted_and_answers_it() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let node = admin_peer(&world, None);
        start(&node);
        let peer = dialler(&world);
        let intent = |key: &str, payload: &str| {
            peer.put(
                format!("@/{}/peer/config/{key}", node.zid()),
                payload.to_owned(),
            )
            .wait()
            .expect("puts");
            world.turns_to_rest();
        };

        intent("storage-add", "s1:demo/**");
        assert_eq!(
            member(&node, "storages/s1"),
            Some(serde_json::json!({ "key_expr": "demo/**", "volume": "memory" }))
        );
        peer.put("demo/a", "one").wait().expect("puts");
        assert_eq!(
            stored(&world, &peer, "demo/**"),
            [("demo/a".to_owned(), b"one".to_vec())]
        );

        intent("storage-del", "s1");
        assert_eq!(member(&node, "storages/s1"), None);
        assert_eq!(stored(&world, &node, "demo/**"), Vec::new());
    });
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
    let world = world();
    let node = admin_peer(&world, None);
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
    let peer = dialler(&world);

    peer.put(
        format!("@/{}/peer/config/storage-add", node.zid()),
        "s1:demo/**",
    )
    .wait()
    .expect("puts");
    world.turns_to_rest();
    assert_eq!(
        member(&node, "storages/s1"),
        Some(serde_json::json!({ "key_expr": "demo/**", "volume": { "id": "fs", "dir": "s1" } }))
    );
    peer.put("demo/a", "one").wait().expect("puts");
    let got = answers(&world, &peer, "demo/**");
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].payload, b"one");
    assert!(root.path().join("s1").is_dir(), "the storage's directory");
}

/// A stopped manager has let go of its storages when the stop returns. Turned red by a stop that
/// leaves the manager's thread, and its storages, running.
#[test]
fn a_stopped_manager_lets_go_of_its_storages() {
    let world = world();
    let session = admin_peer(
        &world,
        Some(r#"{ storages: { s: { key_expr: "demo/**", volume: "memory" } } }"#),
    );
    assert_eq!(start(&session), Vec::new());
    session.put("demo/a", "one").wait().expect("puts");
    assert_eq!(answers(&world, &session, "demo/**").len(), 1);
    assert!(session.stop_plugin(STORAGE_MANAGER_PLUGIN));
    assert_eq!(stored(&world, &session, "demo/**"), Vec::new());
}

/// What the node's admin space answers of `selector`: each key, and its payload read as JSON, or
/// as a JSON string when it is text that is no JSON (a path's leaf is `text/plain`).
fn admin(world: &World, session: &Session, selector: &str) -> Vec<(String, serde_json::Value)> {
    answers(world, session, selector)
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
    let world = world();
    let session = admin_peer(&world, Some(document));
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
        admin(&world, &session, &format!("{part}/**")),
        [
            (format!("{part}/__path__"), path.clone()),
            (format!("{part}/storages/s1"), json(&storage)),
            (format!("{part}/version"), version.clone()),
            (format!("{part}/volumes/memory"), volume.clone()),
            (format!("{part}/volumes/memory/__path__"), path.clone()),
        ]
    );
    let [(_, record)]: [(String, serde_json::Value); 1] = admin(
        &world,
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
    assert_eq!(
        admin(&world, &session, &format!("{part}/storages/*")),
        Vec::new()
    );
    assert_eq!(
        admin(&world, &session, &format!("{part}/volumes/*")),
        [(format!("{part}/volumes/memory"), volume)]
    );
}

/// The record of each volume the manager holds stands beside the manager's own, under the volume's
/// id, with the name of its backend below the manager's, as upstream's node lists the sub-plugins
/// of a plugin it runs; one the document lets go of stays listed as loaded and has no part of the
/// space any more, and a query of one chunk below `plugins` reaches no sub-plugin, as upstream's
/// does not. Turned red by a manager that states no volume (`plugins_status`), by a record under
/// the manager's key, by a name without the manager's before it, or by a volume forgotten when it
/// is let go of.
#[test]
fn the_admin_space_lists_the_managers_volumes_beside_it() {
    let world = world();
    let session = admin_peer(&world, Some(r#"{ volumes: { v: { backend: "memory" } } }"#));
    assert_eq!(start(&session), Vec::new());
    let records = format!("@/{}/peer/plugins", session.zid());
    let record = |name: &str, id: &str| {
        (
            format!("{records}/{id}"),
            serde_json::json!({
                "name": name,
                "id": id,
                "version": VERSION,
                "long_version": LONG_VERSION,
                "path": "__static_lib__",
                "state": "Started",
                "report": { "level": "Info" },
            }),
        )
    };
    let manager = record(STORAGE_MANAGER_PLUGIN, STORAGE_MANAGER_PLUGIN);
    let memory = record("storage_manager/memory", "memory");
    let every = format!("{records}/**");
    assert_eq!(
        admin(&world, &session, &every),
        [
            memory.clone(),
            manager.clone(),
            record("storage_manager/memory", "v"),
        ]
    );
    assert_eq!(
        admin(&world, &session, &format!("{records}/*")),
        [manager.clone()]
    );

    session
        .config()
        .insert_json5("plugins/storage_manager/volumes", "{}")
        .expect("the manager lets the volume go");
    let mut stopped = record("storage_manager/memory", "v");
    stopped.1["state"] = "Loaded".into();
    assert_eq!(admin(&world, &session, &every), [memory, manager, stopped]);
    let volumes = format!(
        "@/{}/peer/status/plugins/{STORAGE_MANAGER_PLUGIN}/volumes",
        session.zid()
    );
    assert_eq!(
        admin(&world, &session, &format!("{volumes}/v/**")),
        Vec::new()
    );
}

/// A volume that did not come up is listed as declared, with why in its report, as upstream's node
/// lists one whose library did not load; it has no part of the space. A volume let go of that does
/// not come up again stays loaded, and reports why, until it does: then it runs and reports nothing.
/// One that runs has nothing to report of a write that would have put another in its place. Turned
/// red by a failure that leaves no record, by a report without the reason, by a failure that makes a
/// loaded volume declared again, or by one written into the record of a volume that runs.
#[test]
fn a_volume_that_does_not_come_up_is_listed_with_why() {
    let why = "no storage backend 'absent' is compiled into this build";
    let world = world();
    let session = admin_peer(
        &world,
        Some(r#"{ volumes: { v: { backend: "memory" }, w: { backend: "absent" } } }"#),
    );
    assert_eq!(
        start(&session),
        [StepError::Volume {
            volume: "w".to_owned(),
            reason: why.to_owned()
        }]
    );
    let node = format!("@/{}/peer", session.zid());
    let one = |id: &str| -> serde_json::Value {
        let key = format!("{node}/plugins/{id}");
        admin(&world, &session, &format!("{node}/plugins/**"))
            .into_iter()
            .find(|(at, _)| *at == key)
            .expect("the volume is listed")
            .1
    };
    assert_eq!(
        one("w"),
        serde_json::json!({
            "name": "storage_manager/absent",
            "id": "w",
            "long_version": null,
            "path": "__not_loaded__",
            "state": "Declared",
            "report": { "level": "Error", "messages": [why] },
        })
    );
    assert_eq!(
        admin(
            &world,
            &session,
            &format!("{node}/status/plugins/{STORAGE_MANAGER_PLUGIN}/volumes/w/**")
        ),
        Vec::new()
    );

    let write = |path: &str, document: &str| {
        session
            .config()
            .insert_json5(&format!("plugins/storage_manager/{path}"), document)
    };
    write("volumes", r#"{ w: { backend: "absent" } }"#).expect("the volume is let go of");
    assert!(write("volumes/v", r#"{ backend: "absent" }"#).is_err());
    let loaded = one("v");
    assert_eq!(loaded["state"], "Loaded");
    assert_eq!(loaded["path"], "__static_lib__");
    assert_eq!(
        loaded["report"],
        serde_json::json!({ "level": "Error", "messages": [why] })
    );
    write("volumes/v", r#"{ backend: "memory" }"#).expect("the volume comes up");
    let running = one("v");
    assert_eq!(running["state"], "Started");
    assert_eq!(running["report"], serde_json::json!({ "level": "Info" }));
    assert!(write("volumes/memory", r#"{ backend: "absent" }"#).is_err());
    assert_eq!(one("memory")["state"], "Started");
    assert_eq!(
        one("memory")["report"],
        serde_json::json!({ "level": "Info" })
    );
}

/// A volume whose backend is there and refuses what the document asks of it is loaded, with why in
/// its report, as upstream's node lists one whose library loaded and did not start; it is listed
/// with the backend's path and versions, whether or not an earlier declaration of it found none.
/// Turned red by a refusal of the settings kept as one of a backend that is not there, by one that
/// leaves the earlier declaration's name, or by one that forgets what was reported before it.
#[test]
fn a_volume_whose_backend_refuses_its_settings_is_loaded() {
    let why = "storage backend 'memory' does not read size";
    let world = world();
    let session = admin_peer(
        &world,
        Some(r#"{ volumes: { m: { backend: "memory", size: 3 } } }"#),
    );
    let failed = StorageManagerPlugin::start(&session, HostedStorageManager::new, |volume| {
        crate::volumes::volume_build::build_declared_volume(volume).map_err(|e| e.to_string())
    })
    .expect("the manager starts");
    assert_eq!(
        failed,
        [StepError::Volume {
            volume: "m".to_owned(),
            reason: why.to_owned()
        }]
    );
    let node = format!("@/{}/peer", session.zid());
    let one = |id: &str| -> serde_json::Value {
        let key = format!("{node}/plugins/{id}");
        admin(&world, &session, &format!("{node}/plugins/**"))
            .into_iter()
            .find(|(at, _)| *at == key)
            .expect("the volume is listed")
            .1
    };
    let loaded = |id: &str, messages: &[&str]| {
        serde_json::json!({
            "name": "storage_manager/memory",
            "id": id,
            "version": VERSION,
            "long_version": LONG_VERSION,
            "path": "__static_lib__",
            "state": "Loaded",
            "report": { "level": "Error", "messages": messages },
        })
    };
    assert_eq!(one("m"), loaded("m", &[why]));

    let write = |document: &str| {
        session
            .config()
            .insert_json5("plugins/storage_manager/volumes/n", document)
    };
    assert!(write(r#"{ backend: "absent" }"#).is_err());
    assert_eq!(one("n")["state"], "Declared");
    assert!(write(r#"{ backend: "memory", size: 3 }"#).is_err());
    assert_eq!(
        one("n"),
        loaded(
            "n",
            &[
                "no storage backend 'absent' is compiled into this build",
                why
            ]
        )
    );
}
