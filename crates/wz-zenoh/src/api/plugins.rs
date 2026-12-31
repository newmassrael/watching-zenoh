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
// 1.10.2): the names and the signatures of `RunningPlugin`, `Response` and the
// `RunningPluginTrait` methods `config_checker` and `adminspace_getter`, the admin space's check of
// a plugin's configuration, which puts a change to the started plugin of that name, and its
// `plugins_status` handler, which asks each started plugin for its part of the space. The plugins
// manager and the loading and the starting of a plugin are not here.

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
//!
//! The admin space lists the started plugins and answers `status/plugins/<name>/**` with what the
//! plugin of that name answers ([`RunningPluginTrait::adminspace_getter`]), as upstream's handler
//! asks it at each query. A plugin that runs plugins of its own, as the storage manager runs its
//! volumes, states them ([`PluginControl::plugins_status`]), and the space lists each beside it.

#[cfg(wz_engine)]
use std::panic::AssertUnwindSafe;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[cfg(wz_engine)]
use wz_admin::adminspace::{AdminPlugin, AdminPluginState, AdminPluginStatusLeaf};
#[cfg(wz_engine)]
use zenoh_keyexpr::keyexpr;
use zenoh_result::{bail, ZResult};
use zenoh_util::ffi::{JsonKeyValueMap, JsonValue};

use crate::api::{key_expr::KeyExpr, plugin_control::PluginControl};

type Document = serde_json::Map<String, serde_json::Value>;

/// A started plugin.
pub type RunningPlugin = Box<dyn RunningPluginTrait + Send + Sync + 'static>;

/// A Response for the administration space.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct Response {
    /// The key the response is replied under.
    pub key: String,
    /// The value replied, as JSON.
    pub value: JsonValue,
}

impl Response {
    /// A response of `value` under `key`.
    pub fn new(key: String, value: serde_json::Value) -> Self {
        Self {
            key,
            value: value.into(),
        }
    }
}

/// What a started plugin answers. Of upstream's trait, the check of a change of the plugin's
/// configuration, its part of the admin space, and what it states of itself and of the plugins it
/// runs ([`PluginControl`], which upstream's trait asks for too and whose methods have defaults).
/// Its versions are the two methods upstream's trait does not have: upstream's plugins manager
/// reads them off the plugin's type (`Plugin::PLUGIN_VERSION`, `Plugin::PLUGIN_LONG_VERSION`), and
/// a plugin an application starts here states them itself.
pub trait RunningPluginTrait: Send + Sync + PluginControl {
    /// The plugin's version, which the admin space reports in the plugin's record, as upstream's
    /// reports a statically linked plugin's
    /// (`plugins/zenoh-plugin-trait/src/manager/static_plugin.rs` @ `Some(P::PLUGIN_VERSION)`).
    /// Upstream's plugins state the version of their crate
    /// (`plugins/zenoh-plugin-trait/src/plugin.rs` @ `env!("CARGO_PKG_VERSION")`).
    fn plugin_version(&self) -> &'static str;

    /// The plugin's long version, which the admin space reports in the plugin's record, as
    /// upstream's reports a statically linked plugin's
    /// (`plugins/zenoh-plugin-trait/src/manager/static_plugin.rs` @ `Some(P::PLUGIN_LONG_VERSION)`).
    /// Upstream's plugins state the git description of the build, `v` before it, and `v` before
    /// their crate's version when the build has no git (`plugins/zenoh-plugin-trait/src/plugin.rs`
    /// @ `git_version!(prefix = "v", cargo_prefix = "v")`); a plugin here states the same by
    /// calling that macro itself.
    fn plugin_long_version(&self) -> &'static str;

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
    /// Used to request the plugin's status for the administration space.
    /// Function called on any query on the admin space that matches this plugin's sub-part of the admin space.
    /// Thus the plugin can reply with its contribution to the global admin space of this zenohd.
    /// Parameters:
    /// * `key_expr`: the key_expr selector of the query. This key_expr is
    ///   exactly the same as it was requested by the user, for example "@/ROUTER_ID/router/plugins/PLUGIN_NAME/some/plugin/info" or "@/*/router/plugins/*/foo/bar".
    ///   But the plugin's [RunningPluginTrait::adminspace_getter] is called only if the key_expr matches the `plugin_status_key`
    /// * `plugin_status_key`: the actual path to the plugin's status in the admin space. For example "@/ROUTER_ID/router/plugins/PLUGIN_NAME"
    ///   Return value:
    /// * `Ok(Vec<Response>)`: the list of responses to the query. For example if plugins can return information on subkeys "foo", "bar", "foo/buzz" and "bar/buzz"
    ///   and it's requested with the query "@/ROUTER_ID/router/plugins/PLUGIN_NAME/*", it should return only information on "foo" and "bar" subkeys, but not on "foo/buzz" and "bar/buzz",
    ///   as they don't match the query.
    /// * `Err(ZError)`: A problem occurred when processing the query.
    ///
    /// If the plugin implements subplugins (as the storage plugin), then it should also reply with information about its subplugins with the same rules.
    ///
    /// A response whose key is not below `plugin_status_key` is not replied: the space answers a
    /// plugin's leaves below the plugin's own key.
    fn adminspace_getter<'a>(
        &'a self,
        _key_expr: &'a KeyExpr<'a>,
        _plugin_status_key: &str,
    ) -> ZResult<Vec<Response>> {
        Ok(Vec::new())
    }
}

/// A started plugin, as the table of a node holds it.
type Shared = Arc<dyn RunningPluginTrait + Send + Sync>;

/// The plugins started on a node, by name, which every session of the node shares.
#[derive(Clone, Default)]
pub(crate) struct StartedPlugins(Arc<Started>);

#[derive(Default)]
struct Started {
    /// The plugins the application runs, by name.
    running: Mutex<BTreeMap<String, Shared>>,
    /// The plugins the node loaded from a library its configuration names.
    #[cfg(feature = "plugin-dynamic-loading")]
    libraries: Mutex<crate::api::loader::Libraries>,
}

impl StartedPlugins {
    /// Run `plugin` as the started plugin `name`, in place of one started under that name before,
    /// a library's among them.
    pub(crate) fn start(&self, name: &str, plugin: RunningPlugin) {
        #[cfg(feature = "plugin-dynamic-loading")]
        self.0.libraries().stop(name);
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
        #[cfg(feature = "plugin-dynamic-loading")]
        self.0.libraries().stop_all();
    }

    /// Load and start each plugin of a library the `plugins` section of `config` names, as
    /// upstream's node does when it opens, and bring them to each later change of the section
    /// (`crate::api::loader`). A required plugin that fails refuses the open, in the words of
    /// upstream's panic.
    #[cfg(feature = "plugin-dynamic-loading")]
    pub(crate) fn load_from(
        &self,
        config: &crate::api::config::Notifier<zenoh_config::ExpandedConfig>,
    ) -> ZResult<()> {
        let mut required = None;
        for failure in self.0.apply(config) {
            tracing::error!("Plugin load failure: {}", failure.message);
            if failure.required && required.is_none() {
                required = Some(failure.message);
            }
        }
        let started: std::sync::Weak<Started> = Arc::downgrade(&self.0);
        config.observe(started);
        match required {
            Some(message) => bail!("Plugin load failure: {}", message),
            None => Ok(()),
        }
    }

    /// Put every later change of a plugin's document in `config` to the plugin of that name. The
    /// configuration holds the check weakly; the node holds it for as long as it lives. A build
    /// with no engine opens no node to hang it on.
    #[cfg(any(wz_engine, test))]
    pub(crate) fn check_changes_of(
        &self,
        config: &crate::api::config::Notifier<zenoh_config::ExpandedConfig>,
    ) {
        config.lock().set_plugin_validator(Arc::downgrade(&self.0));
    }

    /// The plugins' part of the admin space of the node `zid` runs as `whatami`.
    #[cfg(wz_engine)]
    pub(crate) fn admin_status(&self, zid: &str, whatami: &str) -> PluginsStatus {
        PluginsStatus {
            plugins: self.clone(),
            root: format!("@/{zid}/{whatami}/status/plugins"),
            listed: format!("@/{zid}/{whatami}/plugins"),
        }
    }
}

/// The started plugins as a node's admin space lists them, the key their own parts hang off and the
/// key their records do.
/// The admin space is a node's, so a build with no engine has none.
#[cfg(wz_engine)]
#[derive(Clone)]
pub(crate) struct PluginsStatus {
    plugins: StartedPlugins,
    root: String,
    listed: String,
}

#[cfg(wz_engine)]
impl PluginsStatus {
    /// The record of each started plugin at a query of `query`, with the leaves of the plugin's own
    /// part of the space the plugin answers (upstream's `plugins_status`,
    /// `zenoh/src/net/runtime/adminspace.rs` @
    /// `plugin.instance().adminspace_getter(key_expr, plugin_key)`). A plugin's path is the one of
    /// a plugin built into the program, as the admin space reports every such plugin. A query that
    /// reaches below the records' key has each plugin's report and its sub-plugins' records too
    /// (upstream's `plugins_data`, the same file @
    /// `if let [names, ..] = query.key_expr().strip_prefix(prefix)[..] {`).
    pub(crate) fn records(&self, query: &str) -> Vec<AdminPlugin> {
        // Asked once the table is let go of, as a check is: a plugin may start or stop another.
        let started: Vec<(String, Shared)> = self
            .plugins
            .0
            .lock()
            .iter()
            .map(|(name, plugin)| (name.clone(), plugin.clone()))
            .collect();
        let query = KeyExpr::try_from(query).ok();
        let records = started
            .into_iter()
            .map(|(name, plugin)| {
                let record = AdminPlugin::wz_static(
                    &name,
                    &name,
                    Some(plugin.plugin_version()),
                    AdminPluginState::Started,
                )
                .with_long_version(plugin.plugin_long_version());
                self.told(record, plugin.as_ref(), query.as_ref(), |query, root| {
                    plugin.adminspace_getter(query, root)
                })
            })
            .collect();
        self.with_libraries(records, query.as_ref())
    }

    /// `record` with what the plugin it is of states of itself to `query`: what `space` answers of
    /// its part of the space and, for a query that reaches the records, its report and the records of
    /// the plugins it runs.
    fn told(
        &self,
        record: AdminPlugin,
        plugin: &dyn PluginControl,
        query: Option<&KeyExpr<'_>>,
        space: impl FnOnce(&KeyExpr<'_>, &str) -> ZResult<Vec<Response>>,
    ) -> AdminPlugin {
        let Some(query) = query else { return record };
        let leaves = self.leaves(&record.id, query, |root| space(query, root));
        let Some(names) = self.names_in(query) else {
            return record.with_status_leaves(leaves);
        };
        let subplugins = subplugins(&record.id, plugin, names);
        let report = reported(&record.id, plugin, names);
        AdminPlugin {
            report,
            ..record
                .with_status_leaves(leaves)
                .with_subplugins(subplugins)
        }
    }

    /// What `query` asks of the records' names: nothing for one that reaches no record.
    fn names_in<'q>(&self, query: &'q keyexpr) -> Option<&'q keyexpr> {
        let listed = keyexpr::new(self.listed.as_str()).ok()?;
        query.strip_prefix(listed).first().copied()
    }

    /// `records` with the record of each plugin the node loaded from a library beside them, in
    /// key order; a plugin the application runs under the same key is its own record. One that runs
    /// is asked as the application's are, its table let go of.
    #[cfg(feature = "plugin-dynamic-loading")]
    fn with_libraries(
        &self,
        mut records: Vec<AdminPlugin>,
        query: Option<&KeyExpr<'_>>,
    ) -> Vec<AdminPlugin> {
        let libraries = self.plugins.0.libraries().records();
        let application: Vec<String> = records.iter().map(|record| record.id.clone()).collect();
        records.extend(
            libraries
                .into_iter()
                .filter(|(library, _)| !application.contains(&library.id))
                .map(|(record, running)| match running {
                    Some(plugin) => self.told(record, &*plugin, query, |query, root| {
                        Ok(plugin.space(query, root))
                    }),
                    None => record,
                }),
        );
        records.sort_by(|a, b| a.id.cmp(&b.id));
        records
    }

    /// `records`: a build that loads no library has no other plugin to report.
    #[cfg(not(feature = "plugin-dynamic-loading"))]
    fn with_libraries(
        &self,
        records: Vec<AdminPlugin>,
        _query: Option<&KeyExpr<'_>>,
    ) -> Vec<AdminPlugin> {
        records
    }

    /// What the plugin `name` answers of its part of the space to `query`, asked by `space` with the
    /// key that part hangs off: nothing for a query that does not reach into it, for a plugin that
    /// fails or panics, and for a response under a key outside it or that is no key.
    fn leaves(
        &self,
        name: &str,
        query: &KeyExpr<'_>,
        space: impl FnOnce(&str) -> ZResult<Vec<Response>>,
    ) -> Vec<AdminPluginStatusLeaf> {
        let plugin_key = format!("{}/{name}", self.root);
        let reached =
            keyexpr::new(&format!("{plugin_key}/**")).is_ok_and(|space| query.intersects(space));
        if !reached {
            return Vec::new();
        }
        let responses = match asked(name, query, || space(&plugin_key)) {
            Some(Ok(responses)) => responses,
            Some(Err(e)) => {
                tracing::error!("Plugin {} bailed from responding to {}: {}", name, query, e);
                return Vec::new();
            }
            None => return Vec::new(),
        };
        responses
            .into_iter()
            .filter_map(|response| {
                let suffix = response
                    .key
                    .strip_prefix(plugin_key.as_str())
                    .and_then(|rest| rest.strip_prefix('/'))
                    .filter(|_| keyexpr::new(response.key.as_str()).is_ok());
                let Some(suffix) = suffix else {
                    tracing::error!("Error: plugin {} replied with an invalid key", plugin_key);
                    return None;
                };
                let body = serde_json::Value::from(response.value).to_string();
                Some(AdminPluginStatusLeaf::new(suffix, body))
            })
            .collect()
    }
}

/// What the plugin `name` answers when it is asked for `of`: nothing for one that panics, which must
/// not end the thread that asks, the session's own.
#[cfg(wz_engine)]
fn asked<T>(name: &str, of: &keyexpr, ask: impl FnOnce() -> T) -> Option<T> {
    let panic = match std::panic::catch_unwind(AssertUnwindSafe(ask)) {
        Ok(answer) => return Some(answer),
        Err(panic) => panic,
    };
    match panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
    {
        Some(e) => tracing::error!("Plugin {} panicked while responding to {}: {}", name, of, e),
        None => tracing::error!(
            "Plugin {} panicked while responding to {}. The panic message couldn't be recovered.",
            name,
            of
        ),
    }
    None
}

/// The report of the plugin `name`, as the JSON its record carries.
#[cfg(wz_engine)]
fn reported(name: &str, plugin: &dyn PluginControl, names: &keyexpr) -> Option<String> {
    let report = asked(name, names, || plugin.report())?;
    serde_json::to_string(&report).ok()
}

/// The record of each plugin the plugin `name` runs that `names` reaches below it, each at its id
/// and named below `name` (`plugins/zenoh-plugin-trait/src/manager.rs` @
/// `// for running plugins append their subplugins prepended with the running plugin name`). One
/// whose id is no key has no place in the space and is left out.
#[cfg(wz_engine)]
fn subplugins(
    name: &str,
    plugin: &dyn PluginControl,
    names: &keyexpr,
) -> Vec<AdminPluginStatusLeaf> {
    let below = keyexpr::new(name)
        .ok()
        .and_then(|id| names.strip_prefix(id).first().copied());
    let Some(below) = below else {
        return Vec::new();
    };
    asked(name, names, || plugin.plugins_status(below))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|status| {
            if keyexpr::new(&*status.id).is_err() {
                tracing::error!(
                    "Error: plugin {} runs one with an invalid id {}",
                    name,
                    status.id
                );
                return None;
            }
            let id = status.id.to_string();
            let body = serde_json::to_string(&status.prepend_name(name)).ok()?;
            Some(AdminPluginStatusLeaf::new(id, body))
        })
        .collect()
}

/// Where the storage a node hosts is placed when its add named no volume (wz's
/// `storage-placement` door), which every session of the node shares.
#[cfg(feature = "storage-placement")]
pub use wz_admin::adminspace::UnnamedStorageVolume;

/// The node's placement of a storage added without a volume, shared by its sessions as the
/// started plugins are.
#[cfg(feature = "storage-placement")]
#[derive(Clone, Default)]
pub(crate) struct UnnamedStorages(Arc<Mutex<UnnamedStorageVolume>>);

#[cfg(feature = "storage-placement")]
impl UnnamedStorages {
    pub(crate) fn set(&self, placement: UnnamedStorageVolume) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = placement;
    }

    #[cfg(wz_engine)]
    pub(crate) fn get(&self) -> UnnamedStorageVolume {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl Started {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Shared>> {
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(feature = "plugin-dynamic-loading")]
    fn libraries(&self) -> std::sync::MutexGuard<'_, crate::api::loader::Libraries> {
        self.libraries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Bring the plugins of a library to the `plugins` section `config` holds now, read with the
    /// node's library loader (`plugins_loading`) and taken out of the configuration's lock before
    /// a library is touched; the plugins the application runs are not looked up.
    #[cfg(feature = "plugin-dynamic-loading")]
    fn apply(
        &self,
        config: &crate::api::config::Notifier<zenoh_config::ExpandedConfig>,
    ) -> Vec<crate::api::loader::Failure> {
        let (section, loader) = {
            let config = config.lock();
            let section = config
                .get_json("plugins")
                .map_err(|e| e.to_string())
                .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
            (section, config.libloader())
        };
        let section = match section {
            Ok(section) => section,
            Err(e) => {
                tracing::error!("the `plugins` section cannot be read: {e}");
                return Vec::new();
            }
        };
        let application: std::collections::BTreeSet<String> = self.lock().keys().cloned().collect();
        self.libraries().apply(&section, &loader, &application)
    }

    /// The plugin `name` a change to `new` of its document is put to, of those the application does
    /// not run: one that runs from a library, or none. The change is refused where upstream's reader
    /// of the document panics.
    #[cfg(feature = "plugin-dynamic-loading")]
    fn library_plugin(
        &self,
        name: &str,
        new: &Document,
    ) -> ZResult<Option<Arc<crate::api::library_plugin::LibraryPlugin>>> {
        if crate::api::loader::composed(name) {
            return Ok(None);
        }
        if let Err(e) =
            crate::api::loader::LoadRequest::of(name, &serde_json::Value::Object(new.clone()))
        {
            bail!("{e}");
        }
        Ok(self.libraries().plugin(name))
    }
}

/// After a change below `plugins` has landed, the plugins of a library are brought to the
/// section, as upstream's admin space brings them on each change it is told of; the plugins that
/// then run are logged in upstream's words.
#[cfg(feature = "plugin-dynamic-loading")]
impl crate::api::config::Observer for Started {
    fn changed(
        &self,
        config: &crate::api::config::Notifier<zenoh_config::ExpandedConfig>,
        key: &str,
    ) {
        let key = key.strip_prefix('/').unwrap_or(key);
        if !key.starts_with("plugins") {
            return;
        }
        for failure in self.apply(config) {
            let required = if failure.required { "required " } else { "" };
            tracing::error!(
                "Failed to load {required}plugin `{}`: {}",
                failure.plugin,
                failure.message
            );
        }
        let running: Vec<String> = self.libraries().running().map(str::to_owned).collect();
        tracing::info!("Running plugins: {:?}", running);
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
            #[cfg(feature = "plugin-dynamic-loading")]
            if let Some(plugin) = self.library_plugin(name, new)? {
                return plugin.config_check(path, current, new);
            }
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

    use super::{PluginControl, RunningPluginTrait, StartedPlugins};
    use crate::api::config::Notifier;
    #[cfg(wz_engine)]
    use crate::api::plugin_control::{PluginReport, PluginState, PluginStatusRec};

    /// What a plugin is asked, and how it answers.
    struct Checker {
        asked: Arc<Mutex<Vec<(String, serde_json::Value, serde_json::Value)>>>,
        answer: fn(&JsonKeyValueMap) -> ZResult<Option<JsonKeyValueMap>>,
    }

    impl PluginControl for Checker {}

    impl RunningPluginTrait for Checker {
        fn plugin_version(&self) -> &'static str {
            "0.0.1"
        }

        fn plugin_long_version(&self) -> &'static str {
            "v0.0.1"
        }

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

    impl PluginControl for Silent {}

    impl RunningPluginTrait for Silent {
        fn plugin_version(&self) -> &'static str {
            "0.0.1"
        }

        fn plugin_long_version(&self) -> &'static str {
            "v0.0.1"
        }
    }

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
        // A put is handed to its own session's subscribers before it returns, on every engine.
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
        // A put is handed to its own session's subscribers before it returns, on every engine.
        let asked_times = || asked.lock().unwrap().len();

        act("storage-add", "s1:demo/**");
        assert_eq!(asked_times(), 1);
        act("storage-add", "s1:other/**");
        assert_eq!(
            asked_times(),
            1,
            "an add of a declared storage writes nothing"
        );
        act("storage-del", "s1");
        assert_eq!(asked_times(), 2);

        let declared = serde_json::json!({
            "storages": { "s1": { "key_expr": "demo/**", "volume": "memory" } }
        });
        {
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
        }
        assert_eq!(
            session
                .config()
                .get("plugins/storage_manager")
                .expect("the document is held"),
            r#"{"storages":{}}"#
        );
        session.close().await.expect("closes");
    }

    /// A storage intent that names no volume is written where the node places such storages: on
    /// its filesystem volume, in the directory of the storage's name in upstream's object form,
    /// and a name that cannot be a directory writes nothing. Turned red by an admin space that
    /// does not read the node's placement (`Session::place_unnamed_storages`).
    #[cfg(all(feature = "storage-placement", wz_engine))]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_storage_intent_naming_no_volume_is_written_where_the_node_places_it() {
        use zenoh_core::Wait;

        use super::UnnamedStorageVolume;

        let config = crate::config::Config::from_json5(
            r#"{ mode: "peer",
                 scouting: { multicast: { enabled: false } },
                 adminspace: { enabled: true, permissions: { read: true, write: true } } }"#,
        )
        .expect("a configuration zenoh reads");
        let session = crate::open(config).await.expect("opens");
        session.place_unnamed_storages(UnnamedStorageVolume::Filesystem("fs".to_owned()));
        let zid = session.zid();
        let act = |payload: &str| {
            session
                .put(
                    format!("@/{zid}/peer/config/storage-add"),
                    payload.to_owned(),
                )
                .wait()
                .expect("puts");
        };
        let document = || session.config().get("plugins/storage_manager").ok();

        // A put is handed to its own session's subscribers before it returns, on every engine.
        act("a/b:refused/**");
        assert_eq!(document(), None, "a refused name writes nothing");
        act("s1:demo/**");
        let written: serde_json::Value =
            serde_json::from_str(&document().expect("the document is held")).expect("JSON");
        assert_eq!(
            written,
            serde_json::json!({
                "storages": { "s1": { "key_expr": "demo/**", "volume": { "id": "fs", "dir": "s1" } } }
            })
        );
        session.close().await.expect("closes");
    }

    /// A plugin that says when it is dropped.
    struct Dropped(Arc<std::sync::atomic::AtomicBool>);

    impl PluginControl for Dropped {}

    impl RunningPluginTrait for Dropped {
        fn plugin_version(&self) -> &'static str {
            "0.0.1"
        }

        fn plugin_long_version(&self) -> &'static str {
            "v0.0.1"
        }
    }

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

    /// A plugin that answers its part of the admin space: two leaves of its own, each only to a
    /// query it reaches, and always one under a key beside its own; it counts the queries it is
    /// asked.
    #[cfg(wz_engine)]
    struct Reporter(Arc<std::sync::atomic::AtomicUsize>);

    #[cfg(wz_engine)]
    impl PluginControl for Reporter {}

    #[cfg(wz_engine)]
    impl RunningPluginTrait for Reporter {
        fn plugin_version(&self) -> &'static str {
            "1.2.3"
        }

        fn plugin_long_version(&self) -> &'static str {
            "v1.2.3-4-g0123abc"
        }

        fn adminspace_getter<'a>(
            &'a self,
            key_expr: &'a crate::api::key_expr::KeyExpr<'a>,
            plugin_status_key: &str,
        ) -> ZResult<Vec<super::Response>> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let responses = [
                super::Response::new(
                    format!("{plugin_status_key}/version"),
                    serde_json::json!("1.2.3"),
                ),
                super::Response::new(
                    format!("{plugin_status_key}/stores/a"),
                    serde_json::json!({ "count": 1 }),
                ),
            ];
            let mut reached: Vec<super::Response> = responses
                .into_iter()
                .filter(|response| {
                    zenoh_keyexpr::keyexpr::new(&response.key)
                        .expect("a key")
                        .intersects(key_expr)
                })
                .collect();
            reached.push(super::Response::new(
                format!("{plugin_status_key}-beside/leaf"),
                serde_json::json!(0),
            ));
            Ok(reached)
        }
    }

    /// A plugin whose part of the admin space fails.
    #[cfg(wz_engine)]
    struct Bailing;

    #[cfg(wz_engine)]
    impl PluginControl for Bailing {}

    #[cfg(wz_engine)]
    impl RunningPluginTrait for Bailing {
        fn plugin_version(&self) -> &'static str {
            "0.0.1"
        }

        fn plugin_long_version(&self) -> &'static str {
            "v0.0.1"
        }

        fn adminspace_getter<'a>(
            &'a self,
            _key_expr: &'a crate::api::key_expr::KeyExpr<'a>,
            _plugin_status_key: &str,
        ) -> ZResult<Vec<super::Response>> {
            bail!("no status")
        }
    }

    /// The admin space lists the started plugins and answers each one's part of it with what the
    /// plugin answers: its path, and the leaves below its own key that the query reaches. A
    /// plugin is not asked by a query that does not reach its part, a failing one answers its path
    /// alone, and a stopped one is not listed; its record carries the version it states and
    /// upstream's path of a statically linked plugin. Turned red by an admin space that hosts no
    /// plugin (`plugins: &[]` in the engine's host), by a leaf replied outside the plugin's
    /// key, by a plugin asked for a query of another part, by a record with no version
    /// (`Some(plugin.plugin_version())` in `records`), or by a path other than upstream's.
    #[cfg(wz_engine)]
    #[test]
    fn the_admin_space_answers_each_started_plugin_with_what_it_answers() {
        use zenoh_core::Wait;

        let session = crate::open(
            crate::config::Config::from_json5(
                r#"{ mode: "peer",
                     scouting: { multicast: { enabled: false } },
                     adminspace: { enabled: true } }"#,
            )
            .expect("a configuration zenoh reads"),
        )
        .wait()
        .expect("opens");
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        session.start_plugin("reporter", Box::new(Reporter(asked.clone())));
        session.start_plugin("bailing", Box::new(Bailing));
        let root = format!("@/{}/peer", session.zid());
        let answers = |selector: &str| -> Vec<(String, String)> {
            let replies = session.get(selector).wait().expect("asks");
            let mut got = Vec::new();
            for reply in replies {
                let sample = reply.result().expect("a sample");
                got.push((
                    sample.key_expr().as_str().to_owned(),
                    sample
                        .payload()
                        .try_to_string()
                        .expect("a text")
                        .into_owned(),
                ));
            }
            got.sort();
            got
        };
        let status = format!("{root}/status/plugins");

        assert_eq!(
            answers(&format!("{status}/**")),
            [
                (
                    format!("{status}/bailing/__path__"),
                    "__static_lib__".to_owned()
                ),
                (
                    format!("{status}/reporter/__path__"),
                    "__static_lib__".to_owned()
                ),
                (
                    format!("{status}/reporter/stores/a"),
                    r#"{"count":1}"#.to_owned()
                ),
                (
                    format!("{status}/reporter/version"),
                    r#""1.2.3""#.to_owned()
                ),
            ]
        );
        assert_eq!(
            answers(&format!("{status}/reporter/stores/*")),
            [(
                format!("{status}/reporter/stores/a"),
                r#"{"count":1}"#.to_owned()
            )]
        );
        let asked_before = asked.load(std::sync::atomic::Ordering::SeqCst);
        let [(_, document)]: [(String, String); 1] =
            answers(&root).try_into().expect("one root document");
        let document: serde_json::Value = serde_json::from_str(&document).expect("JSON");
        assert_eq!(
            document["plugins"],
            serde_json::json!({
                "bailing": { "name": "bailing", "path": "__static_lib__" },
                "reporter": { "name": "reporter", "path": "__static_lib__" },
            })
        );
        assert_eq!(
            asked.load(std::sync::atomic::Ordering::SeqCst),
            asked_before,
            "a query of the root does not reach a plugin's part"
        );
        // The record of a plugin linked into the program carries the version the plugin states
        // and upstream's path of a statically linked plugin.
        let [(_, record)]: [(String, String); 1] = answers(&format!("{root}/plugins/reporter"))
            .try_into()
            .expect("one record");
        let record: serde_json::Value = serde_json::from_str(&record).expect("JSON");
        assert_eq!(record["id"], "reporter");
        assert_eq!(record["version"], "1.2.3");
        assert_eq!(record["long_version"], "v1.2.3-4-g0123abc");
        assert_eq!(record["path"], "__static_lib__");
        assert_eq!(record["state"], "Started");

        assert!(session.stop_plugin("reporter"));
        assert_eq!(
            answers(&format!("{status}/**")),
            [(
                format!("{status}/bailing/__path__"),
                "__static_lib__".to_owned()
            )]
        );
        session.close().wait().expect("closes");
    }

    /// A plugin that runs three of its own, one of an id that is no key, and reports a warning; it
    /// keeps the names it was asked for.
    #[cfg(wz_engine)]
    struct Nesting(Arc<Mutex<Vec<String>>>);

    #[cfg(wz_engine)]
    impl PluginControl for Nesting {
        fn report(&self) -> PluginReport {
            let mut report = PluginReport::new();
            report.add_warning("slow");
            report.add_info("two run");
            report
        }

        fn plugins_status(&self, names: &zenoh_keyexpr::keyexpr) -> Vec<PluginStatusRec<'_>> {
            self.0.lock().unwrap().push(names.to_string());
            ["one", "two", "/no/key"]
                .into_iter()
                .map(|id| PluginStatusRec {
                    name: "inner".into(),
                    id: id.into(),
                    version: None,
                    long_version: None,
                    path: "__static_lib__".into(),
                    state: PluginState::Started,
                    report: PluginReport::default(),
                })
                .collect()
        }
    }

    #[cfg(wz_engine)]
    impl RunningPluginTrait for Nesting {
        fn plugin_version(&self) -> &'static str {
            "0.0.1"
        }

        fn plugin_long_version(&self) -> &'static str {
            "v0.0.1"
        }
    }

    /// A plugin that panics when it is asked what it states of itself.
    #[cfg(wz_engine)]
    struct Panicking;

    #[cfg(wz_engine)]
    impl PluginControl for Panicking {
        fn report(&self) -> PluginReport {
            panic!("no report")
        }

        fn plugins_status(&self, _names: &zenoh_keyexpr::keyexpr) -> Vec<PluginStatusRec<'_>> {
            panic!("no sub-plugins")
        }
    }

    #[cfg(wz_engine)]
    impl RunningPluginTrait for Panicking {
        fn plugin_version(&self) -> &'static str {
            "0.0.1"
        }

        fn plugin_long_version(&self) -> &'static str {
            "v0.0.1"
        }
    }

    /// A change below a plugin of a library lands as the plugin answers it: as written, as the document
    /// it would rather hold, or not at all, and it goes on running as it is. Turned red by a change that
    /// does not reach the plugin, or by one it took that starts it again.
    #[cfg(feature = "plugin-dynamic-loading")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_change_below_a_plugin_of_a_library_lands_as_the_plugin_answers() {
        let (config, plugins) = node();
        let so = crate::api::loader::tests::example_plugin();
        let document = serde_json::json!({ "__path__": so.display().to_string() });
        config
            .insert_json5("plugins/wz_example", &document.to_string())
            .expect("nobody checks it");
        plugins.load_from(&config).expect("it loads");
        let runs = || plugins.0.libraries().plugin("wz_example").expect("it runs");
        let first = runs();
        let held = || {
            let text = config.lock().get_json("plugins/wz_example").expect("held");
            serde_json::from_str::<serde_json::Value>(&text).expect("JSON")
        };

        config
            .insert_json5("plugins/wz_example/a", "1")
            .expect("taken");
        let mut taken = document;
        taken["a"] = serde_json::json!(1);
        assert_eq!(held(), taken);
        assert!(config
            .insert_json5("plugins/wz_example/refuse", "true")
            .is_err());
        assert_eq!(held(), taken);
        config
            .insert_json5("plugins/wz_example/journal", r#""elsewhere""#)
            .expect("answered with another document");
        assert_eq!(held(), taken);
        assert!(Arc::ptr_eq(&first, &runs()));
        plugins.stop_all();
    }

    /// A started plugin's report stands in its record and each plugin it runs is listed at its own
    /// id, named below it. The plugin is asked for the names the query has below its own id, as
    /// upstream's plugins manager asks it, and by no query that reaches none; one whose id is no
    /// key is left out, and a plugin that panics is listed with neither. Turned red by a query
    /// put to the plugin whole, by a name without the plugin's before it, by a plugin asked for a
    /// query of another part, or by a panic that is not caught.
    #[cfg(wz_engine)]
    #[test]
    fn a_started_plugin_states_its_report_and_the_plugins_it_runs() {
        let plugins = StartedPlugins::default();
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        plugins.start("nesting", Box::new(Nesting(asked.clone())));
        plugins.start("panicking", Box::new(Panicking));
        let status = plugins.admin_status("0102", "peer");
        let sub = |id: &str| {
            wz_admin::adminspace::AdminPluginStatusLeaf::new(
                id,
                format!(
                    r#"{{"name":"nesting/inner","id":"{id}","long_version":null,"path":"__static_lib__","state":"Started","report":{{"level":"Info"}}}}"#
                ),
            )
        };

        let records = status.records("@/0102/peer/plugins/**");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].id, "nesting");
        assert_eq!(
            records[0].report.as_deref(),
            Some(r#"{"level":"Warning","messages":["slow","two run"]}"#)
        );
        assert_eq!(records[0].subplugins, [sub("one"), sub("two")]);
        assert_eq!(records[1].id, "panicking");
        assert_eq!(records[1].report, None);
        assert!(records[1].subplugins.is_empty());
        assert_eq!(*asked.lock().unwrap(), ["**"]);

        status.records("@/0102/peer/plugins/nesting/t$*");
        assert_eq!(*asked.lock().unwrap(), ["**", "t$*"]);
        for other in [
            "@/0102/peer/plugins/*",
            "@/0102/peer/plugins/other/**",
            "@/0102/peer/status/plugins/**",
            "@/0102/peer",
        ] {
            let records = status.records(other);
            assert!(records[0].subplugins.is_empty(), "{other}");
        }
        assert_eq!(asked.lock().unwrap().len(), 2);
    }

    /// A plugin of a library states itself where one the application runs does: its report and the
    /// plugin it runs beside its record, and its key in its own part of the space. A query of another
    /// part asks it nothing. Turned red by a record of a library's plugin that is not completed.
    #[cfg(all(feature = "plugin-dynamic-loading", wz_engine))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_plugin_of_a_library_states_itself_as_the_applications_do() {
        let (config, plugins) = node();
        let so = crate::api::loader::tests::example_plugin();
        let document = serde_json::json!({ "__path__": so.display().to_string() });
        config
            .insert_json5("plugins/wz_example", &document.to_string())
            .expect("nobody checks it");
        plugins.load_from(&config).expect("it loads");
        let status = plugins.admin_status("0102", "peer");

        let records = status.records("@/0102/peer/plugins/**");
        let [record] = records.as_slice() else {
            panic!("one plugin: {records:?}");
        };
        assert_eq!(
            record.report.as_deref(),
            Some(r#"{"level":"Info","messages":["an example"]}"#)
        );
        let [part] = record.subplugins.as_slice() else {
            panic!("one part: {record:?}");
        };
        assert_eq!(part.suffix, "part");
        assert!(part.json_body.contains(r#""name":"wz_example/part""#));
        assert!(record.status_leaves.is_empty());

        let records = status.records("@/0102/peer/status/plugins/wz_example/**");
        assert_eq!(
            records[0].status_leaves,
            [wz_admin::adminspace::AdminPluginStatusLeaf::new(
                "lines", "1"
            )]
        );
        assert_eq!(records[0].report, None);
        assert!(records[0].subplugins.is_empty());

        plugins.stop_all();
        let records = status.records("@/0102/peer/**");
        assert!(records[0].status_leaves.is_empty(), "{records:?}");
    }
}
