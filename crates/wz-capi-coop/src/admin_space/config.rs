// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The configuration a session's admin space answers under, and the writes under the space's
//! `config/**` that change it, as upstream's runtime takes them
//! (`zenoh/src/net/runtime/adminspace.rs` @ `fn send_push_consume(`): under the write permission
//! the configuration states at each write, a put inserts its JSON5 value at the key that follows
//! `config/`, an array's item by a field filter among them
//! (`commons/zenoh-config/src/lib.rs` @ `pub fn try_insert_json5_array_item(`), and a delete
//! removes an array's items by such a filter.
//!
//! A session reads its configuration once, as it opens, but for the sections its admin space reads
//! at each query and each write (`READ_WHILE_OPEN`). A write anywhere else is refused: kept, the
//! space would answer a configuration the session does not run under. Upstream keeps such a write
//! and tells its writer nothing. A plugin's member, the one other removal upstream's configuration
//! takes, is among those refused, as a session of this engine hosts no plugin.
//!
//! Upstream's configuration is typed, and refuses an insert at a key it does not have or of a value
//! of another type. This one is the document the open read: a write to a section read here is taken
//! when the reader takes the document it makes ([`AdminSpaceStatement::of_written`]), so it is
//! refused exactly when the open would refuse what it wrote. An array the document does not state is
//! the empty one upstream's array keys default to.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_admin::adminspace::{AdminConfigWriteBody, AdminConfigWriteOutcome, AdminConfigWriteSpace};
use wz_open_plan::open_plan::AdminSpaceStatement;
use wz_session_core::json5::{self, Json5Value};
use wz_session_core::sink::SampleRef;

use super::{AdminSpace, AdminStated};

/// What one write under the space's `config/**` came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    /// The configuration holds the write, and the next query is answered under it.
    Applied,
    /// The key is not in this session's config space, or names no key under `config/`.
    NotOurs,
    /// The configuration grants no write (`adminspace/permissions/write`).
    Denied,
    /// The key puts a `**` where the space's zid or role stands, so the key it names under
    /// `config/` is not determined.
    AmbiguousSpaceAddress,
    /// The value is not UTF-8 text.
    NotUtf8,
    /// The write was refused, for the reason given; the configuration is as it was.
    Refused(String),
}

/// One session's configuration as its admin space answers under it, and the space its writes
/// arrive in.
#[derive(Clone, Debug)]
pub struct AdminConfig {
    space: AdminConfigWriteSpace,
    stated: Arc<AdminSpaceStatement>,
}

impl AdminConfig {
    /// The configuration of `space`, as its open stated it in `statement`.
    pub fn new(space: &AdminSpace, statement: AdminSpaceStatement) -> Self {
        Self {
            space: AdminConfigWriteSpace::new(&space.zid_hex, space.whatami.to_str()),
            stated: Arc::new(statement),
        }
    }

    /// The key the writes are subscribed on: `@/<zid>/<whatami>/config/**`, as upstream declares
    /// it (`zenoh/src/net/runtime/adminspace.rs` @ `wire_expr: [&root_key, "/config/**"]`).
    pub fn subscription_key(&self) -> &str {
        self.space.subscription_pattern()
    }

    /// What the configuration states of the space now, which a query is answered under
    /// ([`AdminStated::of`]). Shared, so a query takes it without holding the configuration.
    pub fn statement(&self) -> Arc<AdminSpaceStatement> {
        Arc::clone(&self.stated)
    }

    /// Take the put or delete `sample` the space's subscription was handed, as [`Self::write`]
    /// takes it.
    pub fn write_sample(&mut self, sample: &SampleRef<'_>) -> Written {
        self.write(sample.keyexpr, AdminConfigWriteBody::of_sample(sample))
    }

    /// Take the put or delete `body` on `keyexpr`, a key of the space's subscription, and report
    /// what it came to as upstream's runtime reports it.
    pub fn write(&mut self, keyexpr: &str, body: AdminConfigWriteBody<'_>) -> Written {
        let written = self.written(keyexpr, body);
        report(keyexpr, &written);
        written
    }

    fn written(&mut self, keyexpr: &str, body: AdminConfigWriteBody<'_>) -> Written {
        // The permission is read before the key, as upstream reads it.
        if !self.stated.write {
            return Written::Denied;
        }
        let key = match self.space.subkey(keyexpr) {
            Ok(key) => key,
            Err(AdminConfigWriteOutcome::AmbiguousSpaceAddress) => {
                return Written::AmbiguousSpaceAddress
            }
            Err(_) => return Written::NotOurs,
        };
        if !read_while_open(key) {
            return Written::Refused(format!("nothing reads {key} while the session is open"));
        }
        let document = match body {
            AdminConfigWriteBody::Put(payload) => match core::str::from_utf8(payload) {
                Ok(text) => inserted(&self.stated.document, key, text),
                Err(_) => return Written::NotUtf8,
            },
            AdminConfigWriteBody::Del => removed(&self.stated.document, key),
        };
        let read = document.and_then(|document| {
            AdminSpaceStatement::of_written(document).map_err(|refused| refused.to_string())
        });
        match read {
            Ok(stated) => {
                self.stated = Arc::new(stated);
                Written::Applied
            }
            Err(why) => Written::Refused(why),
        }
    }
}

impl<'a> AdminStated<'a> {
    /// What `statement` states of the space, with no plugins: a session of this engine hosts none.
    pub fn of(statement: &'a AdminSpaceStatement) -> Self {
        Self {
            read: statement.read,
            metadata_json: &statement.metadata_json,
            config_json: &statement.config_json,
            plugins: &[],
        }
    }
}

/// The sections the space reads again while its session is open: the metadata its root reports, at
/// each query, and what permits a query and a write, at each.
const READ_WHILE_OPEN: [&str; 2] = ["metadata", "adminspace/permissions"];

/// Whether `key` is a section of [`READ_WHILE_OPEN`] or stands in one.
fn read_while_open(key: &str) -> bool {
    READ_WHILE_OPEN.iter().any(|section| {
        key.strip_prefix(section)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// Report `written` in the words upstream's runtime logs it with; a write applied, or one for
/// another space, is said nothing of.
fn report(keyexpr: &str, written: &Written) {
    match written {
        Written::Applied | Written::NotOurs => {}
        Written::Denied => wz_session_core::diag_error!(
            "Received PUT on '{}' but adminspace.permissions.write=false in configuration",
            keyexpr
        ),
        Written::AmbiguousSpaceAddress => wz_session_core::diag_error!(
            "Failed to extract the config key from {}: a '**' stands for the zid or the role",
            keyexpr
        ),
        Written::NotUtf8 => {
            wz_session_core::diag_error!("Received non utf8 conf value on {}", keyexpr)
        }
        Written::Refused(why) => {
            wz_session_core::diag_error!("Error writing conf value {} - {}", keyexpr, why)
        }
    }
}

/// `document` with the JSON5 `text` inserted at `key`, or why it is not.
fn inserted(document: &Json5Value, key: &str, text: &str) -> Result<Json5Value, String> {
    let value = json5::parse(text).map_err(|refused| refused.to_string())?;
    let mut document = document.clone();
    match key.split_once('=') {
        Some((prefix, wanted)) => {
            let (array_key, field) = filtered(prefix)?;
            if !names(&value, field, wanted) {
                return Err(format!(
                    "field filter mismatch: value must be an object containing {field}=\"{wanted}\""
                ));
            }
            let slot = slot_at(&mut document, array_key)?;
            if *slot == Json5Value::Null {
                *slot = Json5Value::Array(Vec::new());
            }
            let Json5Value::Array(items) = slot else {
                return Err(String::from("not an array"));
            };
            let mut at = None;
            for (index, item) in items.iter().enumerate() {
                if !matches!(item, Json5Value::Object(_)) {
                    return Err(String::from("array item is not an object"));
                }
                if names(item, field, wanted) {
                    at = Some(index);
                    break;
                }
            }
            match at.and_then(|index| items.get_mut(index)) {
                Some(item) => *item = value,
                None => items.push(value),
            }
        }
        None => *slot_at(&mut document, key)? = value,
    }
    Ok(document)
}

/// `document` without the items of an array that `key`, a field filter, names, or why it is not.
fn removed(document: &Json5Value, key: &str) -> Result<Json5Value, String> {
    let Some((prefix, wanted)) = key.split_once('=') else {
        return Err(String::from(
            "only an array's items can be deleted, named by a field filter",
        ));
    };
    let (array_key, field) = filtered(prefix)?;
    let mut document = document.clone();
    match existing(&mut document, array_key) {
        // An array the document does not state holds nothing to remove.
        None | Some(Json5Value::Null) => {}
        Some(Json5Value::Array(items)) => items.retain(|item| !names(item, field, wanted)),
        Some(_) => return Err(String::from("not an array")),
    }
    Ok(document)
}

/// The array key and the field name of a field filter's `prefix`, `<array-key>/<field-name>`.
fn filtered(prefix: &str) -> Result<(&str, &str), String> {
    prefix
        .rsplit_once('/')
        .ok_or_else(|| String::from("missing field filter"))
}

/// Whether `item` is an object whose `field` is the string `wanted`.
fn names(item: &Json5Value, field: &str, wanted: &str) -> bool {
    matches!(item, Json5Value::Object(_))
        && matches!(item.get(field), Some(Json5Value::String(text)) if text == wanted)
}

/// The member at the `/`-separated `path` of `value`, made `null` where the document states
/// none, under objects made where it states none or `null`.
fn slot_at<'v>(mut value: &'v mut Json5Value, path: &str) -> Result<&'v mut Json5Value, String> {
    let not_under = || format!("{path} is not under an object");
    let (parents, last) = path.rsplit_once('/').unwrap_or(("", path));
    for step in parents.split('/').filter(|step| !step.is_empty()) {
        let parent = member_at(value, step).ok_or_else(not_under)?;
        if *parent == Json5Value::Null {
            *parent = Json5Value::Object(Vec::new());
        }
        value = parent;
    }
    member_at(value, last).ok_or_else(not_under)
}

/// The member `name` of `value`, made `null` where the object states none; the last of a
/// duplicated name, as the reader resolves it. `None` when `value` is no object.
fn member_at<'v>(value: &'v mut Json5Value, name: &str) -> Option<&'v mut Json5Value> {
    let Json5Value::Object(members) = value else {
        return None;
    };
    if let Some(at) = members.iter().rposition(|(member, _)| member == name) {
        return members.get_mut(at).map(|(_, member)| member);
    }
    members.push((String::from(name), Json5Value::Null));
    members.last_mut().map(|(_, member)| member)
}

/// The member at the `/`-separated `path` of `value` where the document states it.
fn existing<'v>(mut value: &'v mut Json5Value, path: &str) -> Option<&'v mut Json5Value> {
    for step in path.split('/') {
        let Json5Value::Object(members) = value else {
            return None;
        };
        value = members
            .iter_mut()
            .rev()
            .find(|(name, _)| name == step)
            .map(|(_, member)| member)?;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::WhatAmI;

    /// The configuration of a peer's space opened from `document`.
    fn config(document: &str) -> AdminConfig {
        let parsed = json5::parse(document).expect("json5");
        let statement = AdminSpaceStatement::of_written(parsed).expect("the reader takes it");
        let space = AdminSpace::new(
            [0x11; 16],
            WhatAmI::Peer,
            "v",
            true,
            "null",
            "{}",
            &wz_session_core::limits::RuntimeLimits::BUILD,
        );
        AdminConfig::new(&space, statement)
    }

    /// The key `sub` names under the space's `config/`.
    fn key(sub: &str) -> String {
        format!("@/{}/peer/config/{sub}", "11".repeat(16))
    }

    fn put(config: &mut AdminConfig, sub: &str, text: &str) -> Written {
        config.write(&key(sub), AdminConfigWriteBody::Put(text.as_bytes()))
    }

    fn del(config: &mut AdminConfig, sub: &str) -> Written {
        config.write(&key(sub), AdminConfigWriteBody::Del)
    }

    const WRITABLE: &str = "adminspace: { permissions: { write: true } }";

    /// A permitted put is what the next query is answered under: the metadata the root reports and
    /// the document the `config` leg reports. Turned red by a write that keeps the open's statement.
    #[test]
    fn a_permitted_put_is_what_the_admin_space_answers_next() {
        let mut config = config(&format!("{{ {WRITABLE}, metadata: {{ name: \"a\" }} }}"));
        assert_eq!(
            put(&mut config, "metadata", r#"{ name: "b" }"#),
            Written::Applied
        );
        let stated = config.statement();
        assert_eq!(stated.metadata_json, r#"{"name":"b"}"#);
        assert!(
            stated.config_json.contains(r#""metadata":{"name":"b"}"#),
            "{}",
            stated.config_json
        );
        assert_eq!(AdminStated::of(&stated).metadata_json, r#"{"name":"b"}"#);
    }

    /// The `config` leg reports the members the document states, in its order, and no other: a
    /// section it leaves out, a traffic rule or a limit the build runs or lacks among them, is not
    /// reported as an empty one. Turned red by a rendering that adds the build's defaults.
    #[test]
    fn the_config_reports_what_the_document_states_and_nothing_else() {
        let config =
            config(r#"{ mode: "peer", metadata: { name: "a" }, adminspace: { enabled: true } }"#);
        assert_eq!(
            config.statement().config_json,
            r#"{"mode":"peer","metadata":{"name":"a"},"adminspace":{"enabled":true}}"#
        );
    }

    /// A secret the document states is held through a write to another key and answered to no query.
    /// Turned red by a write that changes the document the queries are answered with.
    #[test]
    fn a_write_keeps_the_secret_no_query_is_answered_with() {
        const ENDPOINT: &str = "tls/h:1#psk=0badc0de";
        let mut config = config(&format!(
            "{{ {WRITABLE}, connect: {{ endpoints: [\"{ENDPOINT}\"] }} }}"
        ));
        assert_eq!(put(&mut config, "metadata", "1"), Written::Applied);
        let stated = config.statement();
        assert_eq!(
            stated.document.get("connect/endpoints"),
            Some(&Json5Value::Array(alloc::vec![Json5Value::String(
                ENDPOINT.to_string()
            )]))
        );
        assert!(
            stated.config_json.contains("tls/h:1#psk=<8 bytes>")
                && !stated.config_json.contains("0badc0de"),
            "{}",
            stated.config_json
        );
    }

    /// A put under sections the document does not state makes them. Turned red by a path walk that
    /// refuses a member the document leaves out.
    #[test]
    fn a_put_makes_the_sections_it_writes_under() {
        let mut config = config(&format!("{{ {WRITABLE} }}"));
        assert_eq!(
            put(&mut config, "metadata/site/rack", "7"),
            Written::Applied
        );
        assert_eq!(config.statement().metadata_json, r#"{"site":{"rack":7}}"#);
    }

    /// A write to a key the session read at its open and reads no more is refused with the key it
    /// named, put or delete, by its own path or a field filter's, over a value the document states
    /// or none, and the configuration is as it was; so is one that would replace the section above
    /// a read one, and one whose name only begins as a read one's. The CONTROLS are the sections
    /// read while the session is open. Turned red by a write kept wherever the reader takes the
    /// document it makes.
    #[test]
    fn a_write_nothing_reads_while_the_session_is_open_is_refused() {
        let mut config = config(&format!(
            "{{ {WRITABLE}, connect: {{ endpoints: [\"tcp/h:1\"] }}, plugins: {{ p: {{ a: 1 }} }} }}"
        ));
        let before = config.statement();
        let refused = |written: Written, sub: &str| match written {
            Written::Refused(why) => assert!(why.contains(sub), "{sub}: {why}"),
            other => panic!("{sub}: {other:?}"),
        };
        for (sub, text) in [
            ("connect/endpoints", r#"["tcp/h:2"]"#),
            ("scouting/multicast/enabled", "false"),
            (
                "routing/router/linkstate/transport_weights",
                r#"[{ dst_zid: "1", weight: 10 }]"#,
            ),
            ("plugins/p/a", "2"),
            ("adminspace", "{ permissions: { write: true } }"),
            ("adminspace/enabled", "false"),
            ("metadatas", "1"),
        ] {
            refused(put(&mut config, sub, text), sub);
            assert_eq!(*config.statement(), *before, "{sub}");
        }
        for sub in ["plugins/p", "plugins/gone", "access_control/rules/id=r"] {
            refused(del(&mut config, sub), sub);
            assert_eq!(*config.statement(), *before, "{sub}");
        }
        assert_eq!(put(&mut config, "metadata", "1"), Written::Applied);
        assert_eq!(
            put(&mut config, "adminspace/permissions", "{ write: false }"),
            Written::Applied
        );
        assert_eq!(put(&mut config, "metadata", "2"), Written::Denied);
    }

    /// A put the reader refuses, a key it does not know or a value that is no JSON5, leaves the
    /// configuration as it was. Turned red by a write that keeps its document before the reader's
    /// verdict.
    #[test]
    fn a_write_the_reader_refuses_leaves_the_configuration_as_it_was() {
        let mut config = config(&format!("{{ {WRITABLE}, metadata: {{ name: \"a\" }} }}"));
        let before = config.statement();
        assert!(matches!(
            put(&mut config, "no_such/key", "1"),
            Written::Refused(_)
        ));
        assert!(matches!(
            put(&mut config, "metadata", "{ name: "),
            Written::Refused(_)
        ));
        assert_eq!(*config.statement(), *before);
        // The control: a write the reader takes is applied after the refused ones.
        assert_eq!(put(&mut config, "metadata", "1"), Written::Applied);
        assert_eq!(config.statement().metadata_json, "1");
    }

    /// A write names one key and carries one value: a value that carries a second member, and a key
    /// segment that would close the name it stands in, are refused, and the member each would have
    /// written stays as it was. The CONTROL is the same key's plain value. Turned red by a value or
    /// a key placed in the document's text unread.
    #[test]
    fn a_write_that_smuggles_a_second_member_writes_nothing() {
        const READ: &str = "adminspace/permissions/read";
        let mut config = config(&format!("{{ {WRITABLE} }}"));
        let before = config.statement();
        for (sub, text) in [
            (READ, r#"true, "write": false"#),
            (READ, r#"true }, "mode": "client""#),
            (r#"adminspace/permissions/read": true, "write"#, "false"),
        ] {
            let written = put(&mut config, sub, text);
            assert!(
                matches!(written, Written::Refused(_)),
                "{sub} = {text}: {written:?}"
            );
            assert_eq!(*config.statement(), *before, "{sub} = {text}");
        }
        assert_eq!(put(&mut config, READ, "false"), Written::Applied);
        assert_eq!(put(&mut config, "metadata", "1"), Written::Applied);
    }

    /// Without the write permission nothing is written, and the permission is the one the
    /// configuration states at each write, so a write that takes it away refuses the next. Turned
    /// red by a gate read off the open's statement or not read at all.
    #[test]
    fn a_write_is_taken_only_under_the_permission_stated_at_it() {
        let mut closed = config("{ metadata: 1 }");
        assert_eq!(put(&mut closed, "metadata", "2"), Written::Denied);
        assert_eq!(closed.statement().metadata_json, "1");
        let mut config = config(&format!("{{ {WRITABLE} }}"));
        assert_eq!(
            put(&mut config, "adminspace/permissions/write", "false"),
            Written::Applied
        );
        assert_eq!(put(&mut config, "metadata", "2"), Written::Denied);
        assert_eq!(config.statement().metadata_json, "null");
    }

    /// A write is taken under its own space alone: another node's or another role's is not ours,
    /// a `**` for the zid is not determined, a `*` for it is ours, and a value that is no text is
    /// refused. Turned red by a gate that strips a literal prefix or decodes the bytes lossily.
    #[test]
    fn a_write_is_taken_under_its_own_space_alone() {
        let mut config = config(&format!("{{ {WRITABLE} }}"));
        let other = format!("@/{}/peer/config/metadata", "22".repeat(16));
        let client = format!("@/{}/client/config/metadata", "11".repeat(16));
        for (keyexpr, written) in [
            (other.as_str(), Written::NotOurs),
            (client.as_str(), Written::NotOurs),
            ("@/**/config/metadata", Written::AmbiguousSpaceAddress),
        ] {
            assert_eq!(
                config.write(keyexpr, AdminConfigWriteBody::Put(b"1")),
                written,
                "{keyexpr}"
            );
        }
        assert_eq!(
            config.write(&key("metadata"), AdminConfigWriteBody::Put(&[0xff])),
            Written::NotUtf8
        );
        assert_eq!(
            config.write("@/*/peer/config/metadata", AdminConfigWriteBody::Put(b"3")),
            Written::Applied
        );
        assert_eq!(config.statement().metadata_json, "3");
    }

    /// An array's item is written and deleted by its field filter: a put replaces the item the
    /// filter names or appends one, a value that does not carry the filter's field is refused, and
    /// a delete removes the items it names. Turned red by a filter read as a key of the document.
    #[test]
    fn an_array_item_is_written_and_deleted_by_its_field_filter() {
        let mut config = config(&format!(
            "{{ {WRITABLE}, metadata: {{ rules: [{{ id: \"r1\", v: 1 }}] }} }}"
        ));
        assert_eq!(
            put(&mut config, "metadata/rules/id=r1", r#"{ id: "r1", v: 2 }"#),
            Written::Applied
        );
        assert_eq!(
            put(&mut config, "metadata/rules/id=r2", r#"{ id: "r2" }"#),
            Written::Applied
        );
        assert!(matches!(
            put(&mut config, "metadata/rules/id=r3", r#"{ id: "r9" }"#),
            Written::Refused(_)
        ));
        assert_eq!(
            config.statement().metadata_json,
            r#"{"rules":[{"id":"r1","v":2},{"id":"r2"}]}"#
        );
        assert_eq!(del(&mut config, "metadata/rules/id=r1"), Written::Applied);
        assert_eq!(
            config.statement().metadata_json,
            r#"{"rules":[{"id":"r2"}]}"#
        );
    }

    /// Where several items carry the field's text, a put replaces the first and a delete removes
    /// every one, and an item whose field is a number is named by no filter, as upstream's
    /// (`commons/zenoh-config/src/lib.rs` @ `pub fn try_insert_json5_array_item(` and
    /// `pub fn try_remove_json5_array_item(`). Turned red by a put that writes each item it names,
    /// a delete that stops at the first, or a number compared by its text.
    #[test]
    fn a_filter_puts_over_the_first_it_names_and_deletes_every_one() {
        let mut config = config(&format!(
            "{{ {WRITABLE}, metadata: {{ rules: [{{ id: \"r\", v: 1 }}, {{ id: 7, v: 2 }}, \
             {{ id: \"r\", v: 3 }}] }} }}"
        ));
        assert_eq!(
            put(&mut config, "metadata/rules/id=r", r#"{ id: "r", v: 9 }"#),
            Written::Applied
        );
        assert_eq!(
            config.statement().metadata_json,
            r#"{"rules":[{"id":"r","v":9},{"id":7,"v":2},{"id":"r","v":3}]}"#
        );
        assert_eq!(del(&mut config, "metadata/rules/id=7"), Written::Applied);
        assert_eq!(del(&mut config, "metadata/rules/id=r"), Written::Applied);
        assert_eq!(
            config.statement().metadata_json,
            r#"{"rules":[{"id":7,"v":2}]}"#
        );
    }

    /// A delete takes a field filter alone: a section, or a member of one, named by its path is
    /// refused and stays. The CONTROL is a filter's delete in an array the document does not state,
    /// which removes nothing. Turned red by a delete that removes the key its path names.
    #[test]
    fn a_delete_removes_an_arrays_items_and_nothing_else() {
        let mut config = config(&format!("{{ {WRITABLE}, metadata: {{ name: \"a\" }} }}"));
        for sub in ["metadata", "metadata/name", "adminspace/permissions/write"] {
            assert!(
                matches!(del(&mut config, sub), Written::Refused(_)),
                "{sub}"
            );
            assert_eq!(config.statement().metadata_json, r#"{"name":"a"}"#, "{sub}");
        }
        assert_eq!(del(&mut config, "metadata/rules/id=r"), Written::Applied);
        assert_eq!(config.statement().metadata_json, r#"{"name":"a"}"#);
    }
}
