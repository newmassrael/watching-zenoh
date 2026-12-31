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
// src/manager/dynamic_plugin.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2): the plugin a
// library runs, started, asked for its status and stopped. It is called through wz's plugin ABI
// (`wz-plugin-abi`), not upstream's.

//! A plugin that runs from a library, as the node asks it and stops it.
//!
//! The plugin's calls go through one lock, which also holds whether it still runs: the ABI has no two
//! calls on one instance overlap and none follow its stop. A question that comes after the stop finds
//! no instance and is answered with nothing, and the stop waits for one that came before it. No other
//! lock is taken under it.
//!
//! What a library says is not trusted: a line that is not as the question has it is left out and
//! logged, and the plugin's other lines stand.

use std::{
    ffi::c_int,
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde::de::DeserializeOwned;
#[cfg(any(wz_engine, test))]
use wz_library_abi::STATUS_SPACE;
use wz_library_abi::{Instance, Line, Sink, Text, STATUS_PLUGINS, STATUS_REPORT};
use wz_library_host::{Opened, Refused, Running, Said};
use wz_plugin_abi::PluginTable;
use zenoh_keyexpr::keyexpr;
use zenoh_result::{bail, ZResult};

use crate::api::plugin_control::{PluginControl, PluginReport, PluginStatusRec};
#[cfg(any(wz_engine, test))]
use crate::api::plugins::Response;

/// A plugin a library runs, by its key in the `plugins` section, until [`Self::stop`].
#[derive(Debug)]
pub(crate) struct LibraryPlugin {
    id: String,
    /// The call its table answers a question with, if it has one.
    status: Option<Status>,
    /// The call its table answers a change of its document with, if it has one.
    config_check: Option<ConfigCheck>,
    running: Mutex<Option<Running<PluginTable>>>,
}

type Status = unsafe extern "C" fn(Instance, u32, Text, Text, Sink<Line>) -> c_int;
type ConfigCheck = unsafe extern "C" fn(Instance, Text, Text, Text, Sink<Line>) -> c_int;

/// A plugin's document of the `plugins` section.
type Document = serde_json::Map<String, serde_json::Value>;

impl LibraryPlugin {
    /// The plugin `id` of `library`, started with `document`.
    pub(crate) fn start(
        library: &Opened<PluginTable>,
        id: &str,
        document: &str,
    ) -> Result<Self, Refused> {
        Ok(Self {
            id: id.to_owned(),
            status: library.table().status,
            config_check: library.table().config_check,
            running: Mutex::new(Some(library.begin(id, Some(document))?)),
        })
    }

    /// Stops the plugin, once the question it is being asked is answered.
    pub(crate) fn stop(&self) {
        *self.lock() = None;
    }

    /// The plugin's part of the admin space below `root` that `query` names.
    #[cfg(any(wz_engine, test))]
    pub(crate) fn space(&self, query: &keyexpr, root: &str) -> Vec<Response> {
        responses(&self.id, self.said(STATUS_SPACE, Some(query), Some(root)))
    }

    /// What the plugin answers a change of its document at `path` below it, `current` being the one
    /// before it and `new` the one after: upstream's three answers of a plugin's `config_checker`. One
    /// that stopped takes any, and one whose table has no such call takes none, as upstream's
    /// default checker does.
    pub(crate) fn config_check(
        &self,
        path: &str,
        current: &Document,
        new: &Document,
    ) -> ZResult<Option<Document>> {
        let running = self.lock();
        let Some(running) = &*running else {
            return Ok(None);
        };
        let Some(check) = self.config_check else {
            bail!("Runtime configuration change not supported");
        };
        let (current, new) = (serde_json::to_string(current)?, serde_json::to_string(new)?);
        let lines = Refused::unless_ok(|to| {
            // SAFETY: the library's call on the instance it began, which runs, with no other call on
            // it while the lock is held; the texts and the sink are lent for the call.
            unsafe {
                check(
                    running.instance(),
                    Text::lend(path),
                    Text::lend(&current),
                    Text::lend(&new),
                    to,
                )
            }
        })?;
        let Some(line) = lines.first() else {
            return Ok(None);
        };
        match value(&self.id, line) {
            Some(document) => Ok(Some(document)),
            None => bail!("Plugin `{}` would hold what is no document", self.id),
        }
    }

    /// What the plugin says to `of`: nothing of one that stopped, that states nothing of itself, or
    /// that refuses the question.
    fn said(&self, of: u32, query: Option<&keyexpr>, root: Option<&str>) -> Vec<Said> {
        let running = self.lock();
        let (Some(running), Some(status)) = (&*running, self.status) else {
            return Vec::new();
        };
        let text = |text: Option<&str>| text.map_or(Text::NONE, Text::lend);
        let answer = Refused::unless_ok(|to| {
            // SAFETY: the library's call on the instance it began, which runs, with no other call on
            // it while the lock is held; the texts and the sink are lent for the call.
            unsafe {
                status(
                    running.instance(),
                    of,
                    text(query.map(keyexpr::as_str)),
                    text(root),
                    to,
                )
            }
        });
        answer.unwrap_or_else(|refused| {
            tracing::debug!("Plugin `{}` refuses the status {of}: {refused}", self.id);
            Vec::new()
        })
    }

    fn lock(&self) -> MutexGuard<'_, Option<Running<PluginTable>>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl PluginControl for LibraryPlugin {
    fn report(&self) -> PluginReport {
        report(&self.id, self.said(STATUS_REPORT, None, None))
    }

    fn plugins_status(&self, names: &keyexpr) -> Vec<PluginStatusRec<'_>> {
        parts(&self.id, self.said(STATUS_PLUGINS, Some(names), None))
    }
}

/// The first of `lines` that is a report, or the report of a plugin that has nothing to say.
fn report(id: &str, lines: Vec<Said>) -> PluginReport {
    lines
        .iter()
        .find_map(|line| value(id, line))
        .unwrap_or_default()
}

/// The records `lines` state, each under its own id.
fn parts(id: &str, lines: Vec<Said>) -> Vec<PluginStatusRec<'static>> {
    let mut parts = Vec::new();
    for line in &lines {
        let (Some(key), Some(part)) = (key(id, line), value::<PluginStatusRec<'static>>(id, line))
        else {
            continue;
        };
        if part.id != key {
            tracing::error!("Plugin `{id}` states the plugin {} under {key}", part.id);
            continue;
        }
        parts.push(part);
    }
    parts
}

/// The answers `lines` state, each under the key it is said under.
#[cfg(any(wz_engine, test))]
fn responses(id: &str, lines: Vec<Said>) -> Vec<Response> {
    lines
        .iter()
        .filter_map(|line| Some(Response::new(key(id, line)?.to_owned(), value(id, line)?)))
        .collect()
}

/// The key of `line`, or nothing, said to the log, of one that has none.
fn key<'a>(id: &str, line: &'a Said) -> Option<&'a str> {
    let key = line
        .key
        .as_deref()
        .and_then(|key| std::str::from_utf8(key).ok());
    if key.is_none() {
        tracing::error!("Plugin `{id}` states {line:?} under no key");
    }
    key
}

/// The value of `line` read as JSON, or nothing, said to the log, of one that is not a `T`.
fn value<T: DeserializeOwned>(id: &str, line: &Said) -> Option<T> {
    serde_json::from_slice(line.value.as_deref().unwrap_or_default())
        .inspect_err(|e| tracing::error!("Plugin `{id}` states {line:?}: {e}"))
        .ok()
}

#[cfg(test)]
mod tests {
    use std::ffi::c_int;

    use wz_library_abi::{Instance, Line, Sink, Text};
    use wz_library_host::{Opened, Said};
    use wz_plugin_abi::ENTRY_SYMBOL;
    use zenoh_keyexpr::keyexpr;

    use super::{parts, report, responses, Document, LibraryPlugin};
    use crate::api::{
        loader::tests::example_plugin,
        plugin_control::{PluginControl, PluginReport, PluginReportLevel},
    };

    /// The example plugin answers while it runs; one that stopped, one whose table has no such call
    /// and one that does not know the question answer nothing.
    ///
    /// Turned red by a call put to an instance that is no more, or by what a refusal said taken.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_plugin_is_asked_while_it_runs_and_not_after() {
        let library = Opened::open(example_plugin(), ENTRY_SYMBOL).unwrap();
        let start = || LibraryPlugin::start(&library, "p", "{}").unwrap();
        let all = keyexpr::new("**").unwrap();
        let answers = |plugin: &LibraryPlugin| {
            let messages = plugin.report().messages().len();
            let space = plugin.space(all, "r").len();
            (messages, plugin.plugins_status(all).len(), space)
        };
        let plugin = start();
        assert_eq!(answers(&plugin), (1, 1, 1));
        assert!(plugin.said(u32::MAX, None, None).is_empty());
        plugin.stop();
        assert_eq!(answers(&plugin), (0, 0, 0));
        plugin.stop();
        let silent = LibraryPlugin {
            status: None,
            ..start()
        };
        assert_eq!(answers(&silent), (0, 0, 0));
    }

    fn line(key: &[u8], value: &[u8]) -> Said {
        Said {
            key: Some(key.to_vec()),
            value: Some(value.to_vec()),
        }
    }

    fn nothing() -> Said {
        Said {
            key: None,
            value: None,
        }
    }

    /// A change of a running plugin's document is taken, refused for its reason, or answered with the
    /// document the plugin would rather hold. A plugin that stopped takes any, and one whose table has
    /// no such call takes none.
    ///
    /// Turned red by an answer taken for another, or by a stopped plugin asked.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn a_change_is_answered_as_the_plugin_answers_it() {
        let library = Opened::open(example_plugin(), ENTRY_SYMBOL).unwrap();
        let start = || LibraryPlugin::start(&library, "p", "{}").unwrap();
        let document = |value: serde_json::Value| value.as_object().unwrap().clone();
        let held = document(serde_json::json!({ "a": 1 }));
        let check = |plugin: &LibraryPlugin, new: serde_json::Value| {
            plugin
                .config_check("b", &held, &document(new))
                .map_err(|refused| refused.to_string())
        };
        let plugin = start();
        let taken = serde_json::json!({ "a": 1, "b": 2 });
        assert_eq!(check(&plugin, taken.clone()), Ok(None));
        let refused = check(&plugin, serde_json::json!({ "refuse": true })).unwrap_err();
        assert!(
            refused.contains("its document asks it to refuse"),
            "{refused}"
        );
        let moved = serde_json::json!({ "journal": "elsewhere" });
        assert_eq!(check(&plugin, moved), Ok(Some(held.clone())));
        plugin.stop();
        assert_eq!(
            check(&plugin, serde_json::json!({ "refuse": true })),
            Ok(None)
        );
        let fixed = LibraryPlugin {
            config_check: None,
            ..start()
        };
        let refused = check(&fixed, taken).unwrap_err();
        assert!(
            refused.contains("Runtime configuration change not supported"),
            "{refused}"
        );
    }

    /// An answer that is no document refuses the change: what lands is what the node holds.
    ///
    /// Turned red by an answer read as a change taken.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test hands a library to the host's dynamic loader, which the interpreter \
                  does not have"
    )]
    fn an_answer_that_is_no_document_refuses_the_change() {
        unsafe extern "C" fn listed(
            _plugin: Instance,
            _path: Text,
            _current: Text,
            _new: Text,
            to: Sink<Line>,
        ) -> c_int {
            let line = Line {
                size: size_of::<Line>() as u32,
                key: Text::NONE,
                value: Text::from_static("[1]"),
            };
            // SAFETY: the host's sink, of this call; the line outlives it.
            unsafe { (to.say)(to.ctx, &line) }
        }
        let library = Opened::open(example_plugin(), ENTRY_SYMBOL).unwrap();
        let plugin = LibraryPlugin {
            config_check: Some(listed),
            ..LibraryPlugin::start(&library, "p", "{}").unwrap()
        };
        let none = Document::new();
        let refused = plugin.config_check("", &none, &none).unwrap_err();
        assert!(refused.to_string().contains("no document"), "{refused}");
    }

    /// Turned red by a report taken of a line that is none, or by one that hides the next.
    #[test]
    fn a_report_is_the_first_line_that_is_one() {
        let slow = br#"{"level":"Warning","messages":["slow"]}"#;
        let lines = vec![
            nothing(),
            line(b"", b"\xff"),
            line(b"", br#"{"level":"Loud"}"#),
            line(b"", slow),
        ];
        let said = report("p", lines);
        assert_eq!(said.get_level(), PluginReportLevel::Warning);
        assert_eq!(said.messages(), ["slow"]);
        assert_eq!(report("p", vec![nothing()]), PluginReport::new());
    }

    /// Turned red by a record taken that is not whole or stands under another id, or by one line that
    /// is not a record taking the others with it.
    #[test]
    fn a_line_that_is_no_record_is_left_out_alone() {
        let record = |id: &str| {
            format!(
                r#"{{"name":"n","id":"{id}","long_version":null,"path":"p","state":"Started","report":{{"level":"Info"}}}}"#
            )
        };
        let lines = vec![
            line(b"one", record("one").as_bytes()),
            line(b"other", record("two").as_bytes()),
            line(b"\xff", record("three").as_bytes()),
            line(b"four", br#"{"id":"four"}"#),
            nothing(),
            line(b"five", record("five").as_bytes()),
        ];
        let parts = parts("p", lines);
        let ids: Vec<&str> = parts.iter().map(|part| &*part.id).collect();
        assert_eq!(ids, ["one", "five"]);
    }

    /// Turned red by a value that is no JSON, or a key that is no text, answered in the space.
    #[test]
    fn a_line_that_is_no_answer_is_left_out_alone() {
        let lines = vec![
            line(b"r/a", b"1"),
            line(b"r/b", b"1,2"),
            line(b"r/\xff", b"1"),
            nothing(),
            line(b"r/c", br#"{"d":[]}"#),
        ];
        let answers: Vec<(String, serde_json::Value)> = responses("p", lines)
            .into_iter()
            .map(|response| (response.key, response.value.into()))
            .collect();
        assert_eq!(
            answers,
            [
                (String::from("r/a"), serde_json::json!(1)),
                (String::from("r/c"), serde_json::json!({ "d": [] })),
            ]
        );
    }
}
