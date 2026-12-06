//
// Copyright (c) 2023 ZettaScale Technology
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
// src/api/plugins.rs and src/net/runtime/adminspace.rs (https://github.com/eclipse-zenoh/zenoh, tag
// 1.10.2): the names and the signatures of `RunningPlugin` and `RunningPluginTrait::config_checker`,
// and the admin space's check of a plugin's configuration, which puts a change to the started
// plugin of that name. The plugins manager, the loading and the starting of a plugin and its part
// of the admin space are not here.

//! The plugins a node runs, as a change of the node's configuration reaches them.
//!
//! Upstream hot-reloads a plugin through its configuration: a write below `plugins/<name>`, by the
//! admin space's `config/**` or by the application, merges into the plugin's document, and the
//! document before and the one after are put to the started plugin `<name>`
//! ([`RunningPluginTrait::config_checker`]) before the write lands. The plugin applies the change
//! there (the storage manager adds and removes its storages), may answer with another document
//! to hold instead, or refuses, and a refused write leaves the configuration as it was. A plugin
//! that is not started accepts any document.
//!
//! The admin space hangs that check on the node's configuration when it starts
//! (`zenoh/src/net/runtime/adminspace.rs` @ `config.set_plugin_validator(Arc::downgrade(&admin));`),
//! and this crate's does the same, whichever engine the node runs on. What starts a plugin here is
//! the application, by [`Session::start_plugin`](crate::Session::start_plugin), where upstream's
//! plugins manager starts one from the configuration.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use zenoh_result::{bail, ZResult};
use zenoh_util::ffi::JsonKeyValueMap;

type Document = serde_json::Map<String, serde_json::Value>;

/// A started plugin.
pub type RunningPlugin = Box<dyn RunningPluginTrait + Send + Sync + 'static>;

/// What a started plugin answers. Of upstream's trait, the check of a change of the plugin's
/// configuration; its report and its part of the admin space arrive with the plugins manager.
pub trait RunningPluginTrait: Send + Sync {
    /// Function that will be called when the configuration relevant to the plugin is about to change.
    ///
    /// This function is called with 3 arguments:
    /// * `path`, the relative path from the plugin's configuration root to the changed value.
    /// * `current`, the current configuration of the plugin (from its root).
    /// * `new`, the proposed new configuration of the plugin.
    ///
    /// It may return one of 3 cases:
    /// * `Err` indicates that the plugin refuses this configuration change, cancelling it altogether.
    ///   Useful when the changes affect settings that aren't hot-configurable for your plugin.
    /// * `Ok(None)` indicates that the plugin has accepted the configuration change.
    /// * `Ok(Some(value))` indicates that the plugin would rather the new configuration be `value`.
    fn config_checker(
        &self,
        _path: &str,
        _current: &JsonKeyValueMap,
        _new: &JsonKeyValueMap,
    ) -> ZResult<Option<JsonKeyValueMap>> {
        bail!("Runtime configuration change not supported");
    }
}

/// A started plugin, as the table of a node holds it.
type Shared = Arc<dyn RunningPluginTrait + Send + Sync>;

/// The plugins started on a node, by name, which every session of the node shares.
#[derive(Clone, Default)]
pub(crate) struct StartedPlugins(Arc<Started>);

#[derive(Default)]
struct Started(Mutex<BTreeMap<String, Shared>>);

impl StartedPlugins {
    /// Run `plugin` as the started plugin `name`, in place of one started under that name before.
    pub(crate) fn start(&self, name: &str, plugin: RunningPlugin) {
        let replaced = self.0.lock().insert(name.to_owned(), Arc::from(plugin));
        // Dropped once the table is let go of: a plugin's drop undeclares what it declared on the
        // node, and may wait for a callback of its own that writes a plugin's configuration, which
        // asks this table.
        drop(replaced);
    }

    /// Stop the started plugin `name`; whether one was started.
    pub(crate) fn stop(&self, name: &str) -> bool {
        let stopped = self.0.lock().remove(name);
        stopped.is_some()
    }

    /// Stop every started plugin, as the node closes: a plugin holds entities of the node's
    /// sessions, which hold the node, so a plugin left in the table would keep the node alive.
    pub(crate) fn stop_all(&self) {
        let stopped = std::mem::take(&mut *self.0.lock());
        drop(stopped);
    }

    /// Put every later change of a plugin's document in `config` to the plugin of that name. The
    /// configuration holds the check weakly; the node holds it for as long as it lives.
    pub(crate) fn check_changes_of(
        &self,
        config: &crate::api::config::Notifier<zenoh_config::ExpandedConfig>,
    ) {
        config.lock().set_plugin_validator(Arc::downgrade(&self.0));
    }
}

impl Started {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Shared>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Upstream's `impl ConfigValidator for AdminSpace`: the started plugin of the name checks the
/// change, and one that is not started accepts it.
impl zenoh_config::ConfigValidator for Started {
    fn check_config(
        &self,
        name: &str,
        path: &str,
        current: &Document,
        new: &Document,
    ) -> ZResult<Option<Document>> {
        // The plugin is taken out of the table before it is asked, so a plugin that starts or
        // stops another one while it checks does not wait on itself.
        let Some(plugin) = self.lock().get(name).cloned() else {
            tracing::warn!("Plugin `{}` is not started", name);
            return Ok(None);
        };
        plugin
            .config_checker(path, &current.into(), &new.into())
            .map(|answer| answer.map(Into::into))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use zenoh_result::{bail, ZResult};
    use zenoh_util::ffi::JsonKeyValueMap;

    use super::{RunningPluginTrait, StartedPlugins};
    use crate::api::config::Notifier;

    /// What a plugin is asked, and how it answers.
    struct Checker {
        asked: Arc<Mutex<Vec<(String, serde_json::Value, serde_json::Value)>>>,
        answer: fn(&JsonKeyValueMap) -> ZResult<Option<JsonKeyValueMap>>,
    }

    impl RunningPluginTrait for Checker {
        fn config_checker(
            &self,
            path: &str,
            current: &JsonKeyValueMap,
            new: &JsonKeyValueMap,
        ) -> ZResult<Option<JsonKeyValueMap>> {
            self.asked.lock().unwrap().push((
                path.to_owned(),
                serde_json::Value::Object(current.into()),
                serde_json::Value::Object(new.into()),
            ));
            (self.answer)(new)
        }
    }

    struct Silent;
    impl RunningPluginTrait for Silent {}

    fn node() -> (Notifier<zenoh_config::ExpandedConfig>, StartedPlugins) {
        let config = Notifier::new(zenoh_config::Config::default().expanded());
        let plugins = StartedPlugins::default();
        plugins.check_changes_of(&config);
        (config, plugins)
    }

    /// A change of a started plugin's document is put to it with the document before and after
    /// and the path below the plugin, and lands as it answers: as written, as the document it
    /// would rather hold, or not at all. Turned red by a check that does not reach the plugin of
    /// the name, by a refusal that still lands, or by an answer that is not what lands.
    #[test]
    fn a_change_of_a_started_plugin_lands_as_the_plugin_answers() {
        let (config, plugins) = node();
        let asked = Arc::new(Mutex::new(Vec::new()));
        plugins.start(
            "probe",
            Box::new(Checker {
                asked: asked.clone(),
                answer: |new| {
                    let new: serde_json::Map<String, serde_json::Value> = new.into();
                    match new.get("mode").and_then(serde_json::Value::as_str) {
                        Some("refuse") => bail!("not this one"),
                        Some("swap") => Ok(Some(
                            serde_json::json!({ "mode": "swapped" })
                                .as_object()
                                .expect("an object")
                                .into(),
                        )),
                        _ => Ok(None),
                    }
                },
            }),
        );

        config
            .insert_json5("plugins/probe/mode", r#""kept""#)
            .expect("accepted");
        assert_eq!(
            config.lock().get_json("plugins/probe/mode").expect("held"),
            r#""kept""#
        );
        assert!(config
            .insert_json5("plugins/probe/mode", r#""refuse""#)
            .is_err());
        assert_eq!(
            config.lock().get_json("plugins/probe/mode").expect("held"),
            r#""kept""#,
            "a refused change does not land"
        );
        config
            .insert_json5("plugins/probe/mode", r#""swap""#)
            .expect("accepted");
        assert_eq!(
            config.lock().get_json("plugins/probe/mode").expect("held"),
            r#""swapped""#
        );
        config.remove("plugins/probe/mode").expect("accepted");

        let asked = asked.lock().unwrap();
        let paths: Vec<&str> = asked.iter().map(|(path, _, _)| path.as_str()).collect();
        assert_eq!(paths, ["mode", "mode", "mode", "mode"]);
        assert_eq!(asked[0].1, serde_json::json!({}));
        assert_eq!(asked[0].2, serde_json::json!({ "mode": "kept" }));
        assert_eq!(asked[2].1, serde_json::json!({ "mode": "kept" }));
        assert_eq!(asked[3].1, serde_json::json!({ "mode": "swapped" }));
        assert_eq!(asked[3].2, serde_json::json!({}));
    }

    /// A plugin that is not started, or no longer, accepts any document, and one whose check is
    /// upstream's default refuses every change. Turned red by a check put to a plugin of another
    /// name, by a stopped plugin still asked, or by a default that accepts.
    #[test]
    fn a_change_of_a_plugin_not_started_lands_as_written() {
        let (config, plugins) = node();
        config
            .insert_json5("plugins/other/a", "1")
            .expect("nobody checks it");
        plugins.start("other", Box::new(Silent));
        assert!(config.insert_json5("plugins/other/a", "2").is_err());
        assert_eq!(
            config.lock().get_json("plugins/other/a").expect("held"),
            "1"
        );
        assert!(plugins.stop("other"));
        assert!(!plugins.stop("other"));
        config
            .insert_json5("plugins/other/a", "3")
            .expect("nobody checks it");
        assert_eq!(
            config.lock().get_json("plugins/other/a").expect("held"),
            "3"
        );
    }
    /// A plugin started on a node a runtime opened checks each write of its configuration that
    /// comes by the admin space, as one on a node `open` made does: the runtime starts the space
    /// for its node on a session of its own, and the write of another session of the node reaches
    /// it. Turned red by a runtime that starts no admin space for its node.
    #[cfg(wz_engine)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_started_plugin_of_a_runtime_checks_the_writes_of_its_admin_space() {
        use std::time::{Duration, Instant};

        use zenoh_core::Wait;

        use crate::api::runtime::{init, RuntimeBuilder};

        let config: zenoh_config::Config = crate::config::Config::from_json5(
            r#"{ mode: "peer",
                 listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 scouting: { multicast: { enabled: false } },
                 adminspace: { enabled: true, permissions: { read: true, write: true } } }"#,
        )
        .expect("a configuration zenoh reads")
        .into();
        let mut runtime = RuntimeBuilder::new(config).build().await.expect("builds");
        runtime.start().await.expect("starts");
        let session = init(runtime.clone().into()).await.expect("a session");
        let asked = Arc::new(Mutex::new(Vec::new()));
        session.start_plugin(
            "volumes",
            Box::new(Checker {
                asked: asked.clone(),
                answer: |_| Ok(None),
            }),
        );
        let zid = session.zid();
        session
            .put(
                format!("@/{zid}/peer/config/plugins/volumes/volume"),
                r#""mem""#,
            )
            .wait()
            .expect("puts");
        let deadline = Instant::now() + Duration::from_secs(5);
        while asked.lock().unwrap().is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        {
            let asked = asked.lock().unwrap();
            let [(path, current, new)] = asked.as_slice() else {
                panic!("the plugin is asked once: {asked:?}");
            };
            assert_eq!(path, "volume");
            assert_eq!(current, &serde_json::json!({}));
            assert_eq!(new, &serde_json::json!({ "volume": "mem" }));
        }
        assert_eq!(
            session
                .config()
                .get("plugins/volumes/volume")
                .expect("the write landed"),
            r#""mem""#
        );
        runtime.close().await.expect("closes");
    }

    /// A storage intent written to the admin space reaches the storage manager as the write of its
    /// document it leaves: an add declares the storage, a removal leaves it out, and an add of a
    /// storage the document declares writes nothing. Turned red by an admin space that writes the
    /// intent as a key of the configuration (`write_storage_intent` in `on_config_write`).
    #[cfg(wz_engine)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_storage_intent_of_the_admin_space_is_a_write_of_the_managers_document() {
        use std::time::{Duration, Instant};

        use zenoh_core::Wait;

        let config = crate::config::Config::from_json5(
            r#"{ mode: "peer",
                 scouting: { multicast: { enabled: false } },
                 adminspace: { enabled: true, permissions: { read: true, write: true } } }"#,
        )
        .expect("a configuration zenoh reads");
        let session = crate::open(config).await.expect("opens");
        let asked = Arc::new(Mutex::new(Vec::new()));
        session.start_plugin(
            "storage_manager",
            Box::new(Checker {
                asked: asked.clone(),
                answer: |_| Ok(None),
            }),
        );
        let zid = session.zid();
        let act = |key: &str, payload: &str| {
            session
                .put(format!("@/{zid}/peer/config/{key}"), payload.to_owned())
                .wait()
                .expect("puts");
        };
        let asked_times = |times: usize| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while asked.lock().unwrap().len() < times && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            asked.lock().unwrap().len()
        };

        act("storage-add", "s1:demo/**");
        assert_eq!(asked_times(1), 1);
        act("storage-add", "s1:other/**");
        act("storage-del", "s1");
        assert_eq!(
            asked_times(2),
            2,
            "an add of a declared storage writes nothing"
        );

        let declared = serde_json::json!({
            "storages": { "s1": { "key_expr": "demo/**", "volume": "memory" } }
        });
        let asked = asked.lock().unwrap();
        assert_eq!(
            asked[0],
            (String::new(), serde_json::json!({}), declared.clone())
        );
        assert_eq!(
            asked[1],
            (
                String::new(),
                declared,
                serde_json::json!({ "storages": {} })
            )
        );
        assert_eq!(
            session
                .config()
                .get("plugins/storage_manager")
                .expect("the document is held"),
            r#"{"storages":{}}"#
        );
        drop(asked);
        session.close().await.expect("closes");
    }

    /// A plugin that says when it is dropped.
    struct Dropped(Arc<std::sync::atomic::AtomicBool>);

    impl RunningPluginTrait for Dropped {}

    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn dropped() -> (Dropped, Arc<std::sync::atomic::AtomicBool>) {
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        (Dropped(flag.clone()), flag)
    }

    /// Stopping every plugin drops each one and leaves none to check a change. Turned red by a
    /// stop that leaves a plugin in the table.
    #[test]
    fn stopping_every_plugin_drops_each_one() {
        let (config, plugins) = node();
        let (first, first_dropped) = dropped();
        let (second, second_dropped) = dropped();
        plugins.start("first", Box::new(first));
        plugins.start("second", Box::new(second));
        plugins.stop_all();
        assert!(first_dropped.load(std::sync::atomic::Ordering::SeqCst));
        assert!(second_dropped.load(std::sync::atomic::Ordering::SeqCst));
        assert!(!plugins.stop("first"), "no plugin is left started");
        config
            .insert_json5("plugins/first/a", "1")
            .expect("nobody checks it");
    }

    /// The plugins of a node are stopped when the node closes, whether a session `open` made or
    /// the runtime closes it: a plugin holds entities of the node, which hold the node. Turned red
    /// by a close of either that leaves its plugins started (`close_inner` of the session that
    /// owns the engine, `RuntimeCore::close`).
    #[cfg(wz_engine)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_node_that_closes_stops_its_plugins() {
        use crate::api::runtime::{init, RuntimeBuilder};

        let peer = || {
            crate::config::Config::from_json5(
                r#"{ mode: "peer", scouting: { multicast: { enabled: false } } }"#,
            )
            .expect("a configuration zenoh reads")
        };

        let opened = crate::open(peer()).await.expect("opens");
        let (plugin, opened_dropped) = dropped();
        opened.start_plugin("probe", Box::new(plugin));
        opened.close().await.expect("closes");
        assert!(
            opened_dropped.load(std::sync::atomic::Ordering::SeqCst),
            "the close of an opened node stops its plugins"
        );

        let mut runtime = RuntimeBuilder::new(peer().into())
            .build()
            .await
            .expect("builds");
        runtime.start().await.expect("starts");
        let session = init(runtime.clone().into()).await.expect("a session");
        let (plugin, runtime_dropped) = dropped();
        session.start_plugin("probe", Box::new(plugin));
        runtime.close().await.expect("closes");
        assert!(
            runtime_dropped.load(std::sync::atomic::Ordering::SeqCst),
            "the close of a runtime stops the plugins of its node"
        );
    }
}
