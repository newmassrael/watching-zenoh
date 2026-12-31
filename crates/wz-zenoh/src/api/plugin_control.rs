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
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-plugin-trait 1.10.2, file
// src/plugin.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2): `PluginState`,
// `PluginReportLevel`, `PluginReport`, `PluginStatusRec` and `PluginControl`, with their names,
// their signatures and the JSON they are written as. `PluginStatus` and `PluginStatusRec::new`,
// which read a record off a plugin of the plugins manager, are not here, nor is the manager: a
// plugin fills the record's fields.

//! What a plugin states of itself and of the plugins it runs in turn, its sub-plugins.
//!
//! The admin space writes a started plugin's report into the plugin's record and lists each
//! sub-plugin beside it, under the sub-plugin's id
//! (`zenoh/src/net/runtime/adminspace.rs` @ `let statuses = guard.plugins_status(names);`).

use std::{borrow::Cow, ops::BitOrAssign};

use serde::{Deserialize, Serialize};
use zenoh_keyexpr::keyexpr;

/// The plugin can be in one of these states:
/// - Declared: the plugin is declared in the configuration file, but not loaded yet or failed to load
/// - Loaded: the plugin is loaded, but not started yet or failed to start
/// - Started: the plugin is started and running
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub enum PluginState {
    /// Declared in the configuration, and not loaded.
    Declared,
    /// Loaded, and not started.
    Loaded,
    /// Started and running.
    Started,
}

/// The severity level of the messages of a plugin's report.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize, PartialOrd, Ord)]
pub enum PluginReportLevel {
    /// The messages are just notifications.
    #[default]
    Info,
    /// At least one warning is reported.
    Warning,
    /// At least one error is reported.
    Error,
}

/// Allow using the `|=` operator to update the severity level of a report
impl BitOrAssign for PluginReportLevel {
    fn bitor_assign(&mut self, rhs: Self) {
        if *self < rhs {
            *self = rhs;
        }
    }
}

/// A plugin report contains a severity level and a list of messages
/// describing the plugin's situation (for the Declared state - dynamic library loading errors, for the Loaded state - plugin start errors, etc)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Default, Deserialize)]
pub struct PluginReport {
    level: PluginReportLevel,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    messages: Vec<Cow<'static, str>>,
}

impl PluginReport {
    /// A report with no message, of the level [`PluginReportLevel::Info`].
    pub fn new() -> Self {
        Self::default()
    }
    /// Forget every message and the level they raised.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    /// The highest level a message was added at.
    pub fn get_level(&self) -> PluginReportLevel {
        self.level
    }
    /// Add an error.
    pub fn add_error<S: Into<Cow<'static, str>>>(&mut self, error: S) {
        self.level |= PluginReportLevel::Error;
        self.messages.push(error.into());
    }
    /// Add a warning.
    pub fn add_warning<S: Into<Cow<'static, str>>>(&mut self, warning: S) {
        self.level |= PluginReportLevel::Warning;
        self.messages.push(warning.into());
    }
    /// Add a notification.
    pub fn add_info<S: Into<Cow<'static, str>>>(&mut self, message: S) {
        self.level |= PluginReportLevel::Info;
        self.messages.push(message.into());
    }
    /// The messages, in the order they were added.
    pub fn messages(&self) -> &[Cow<'static, str>] {
        &self.messages
    }
}

/// The structure which contains all information about the plugin status in a single cloneable structure
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginStatusRec<'a> {
    /// The name of the plugin; the admin space puts the names of the plugins that run it before it.
    pub name: Cow<'a, str>,
    /// The ID of the plugin, which its record in the admin space is keyed by.
    pub id: Cow<'a, str>,
    /// The version of the loaded plugin (usually the version of the plugin's crate)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<Cow<'a, str>>,
    /// The long version of the loaded plugin (usually the version of the plugin's crate + git commit hash)
    pub long_version: Option<Cow<'a, str>>,
    /// The path of the loaded plugin
    pub path: Cow<'a, str>,
    /// The plugin's state (Declared, Loaded, Started)
    pub state: PluginState,
    /// The plugin's current report: a list of messages and the severity level
    pub report: PluginReport,
}

impl PluginStatusRec<'_> {
    /// Convert the status structure to the owned version
    pub fn into_owned(self) -> PluginStatusRec<'static> {
        PluginStatusRec {
            name: Cow::Owned(self.name.into_owned()),
            id: Cow::Owned(self.id.into_owned()),
            version: self.version.map(|v| Cow::Owned(v.into_owned())),
            long_version: self.long_version.map(|v| Cow::Owned(v.into_owned())),
            path: Cow::Owned(self.path.into_owned()),
            state: self.state,
            report: self.report,
        }
    }

    #[cfg(wz_engine)]
    pub(crate) fn prepend_name(self, prefix: &str) -> Self {
        Self {
            name: Cow::Owned(format!("{}/{}", prefix, self.name)),
            ..self
        }
    }
}

/// This trait allows getting information about the plugin status and the status of its subplugins, if any.
pub trait PluginControl {
    /// Returns the current state of the running plugin. By default, the level is [`PluginReportLevel::Info`] and the list of messages is empty.
    /// This can be overridden by the plugin implementation if the plugin is able to report its status: no connection to the database, etc.
    fn report(&self) -> PluginReport {
        PluginReport::default()
    }
    /// Collects information of sub-plugins matching the `_names` key expression. The information is richer than the one returned by `report()`: it contains external information about the running plugin, such as its name, path on disk, load status, etc.
    /// Returns an empty list by default.
    fn plugins_status(&self, _names: &keyexpr) -> Vec<PluginStatusRec<'_>> {
        Vec::new()
    }
}
