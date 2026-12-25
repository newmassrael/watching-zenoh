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
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/net/runtime/adminspace.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). The runtime's
// admin space of a session: `@/<zid>/<whatami>/**` and its `config/**` writes, started when the
// configuration enables it, in every mode and whatever the features, as upstream's runtime starts
// it. The answers are the `wz-admin` answerer's over views of the engine the session runs on,
// where upstream's handlers read its runtime, and the started plugins' (`plugins`); the handler
// table is not here.

use zenoh_keyexpr::{keyexpr, OwnedKeyExpr};

use crate::api::{
    handlers::Callback,
    key_expr::KeyExpr,
    sample::{Locality, Sample, SampleKind},
    session::WeakSession,
};

/// What the admin space answers one query under, read from the configuration the session holds
/// when the query arrives, as upstream reads its runtime's at each GET
/// (`zenoh/src/net/runtime/adminspace.rs` @ `if !conf.adminspace.permissions().read {`): a
/// write through `config/**` is seen by the next query. The `config` leg is the whole document
/// with its private fields sifted out, the session's own rendering of its configuration, and
/// without what else of it is a secret: upstream answers no query with its configuration.
pub(crate) struct QueryStatement {
    pub(crate) read: bool,
    pub(crate) config_json: String,
    pub(crate) metadata_json: String,
}

pub(crate) fn statement_of(
    config: &crate::api::config::Notifier<zenoh_config::ExpandedConfig>,
) -> QueryStatement {
    let config = config.lock();
    QueryStatement {
        read: config.adminspace.permissions().read,
        config_json: wz_session_core::json5::parse(&config.to_string()).map_or_else(
            |_| "{}".to_owned(),
            |document| wz_open_plan::secret_text::shown_document(&document).to_json_text(),
        ),
        metadata_json: config
            .get_json("metadata")
            .unwrap_or_else(|_| "null".to_owned()),
    }
}

/// Start the runtime's admin space of `session` when its configuration enables it
/// (`zenoh/src/net/runtime/mod.rs` @ `let start_admin_space = *config.adminspace.enabled();`),
/// rooted at the session's mode (`zenoh/src/net/runtime/adminspace.rs` @
/// `let whatami_str = runtime.state.whatami.to_str();`): the subscriber that writes the
/// configuration, whichever engine the session runs on, and the queryables of the rest, which
/// each engine answers from what it holds.
pub(crate) fn start(session: &WeakSession) {
    let config = session.config_notifier();
    let (admin_enabled, whatami) = {
        let config = config.lock();
        (*config.adminspace.enabled(), config.mode())
    };
    if !admin_enabled {
        return;
    }
    // A change of a plugin's document is put to the plugin first, as upstream's admin space
    // checks it (`zenoh/src/net/runtime/adminspace.rs` @
    // `config.set_plugin_validator(Arc::downgrade(&admin));`): how a running plugin is reloaded.
    #[cfg(feature = "plugins")]
    session.started_plugins().check_changes_of(&config);
    let own_zid = session.zid().into_keyexpr();
    let own_config: OwnedKeyExpr = format!("@/{own_zid}/{whatami}/config/**")
        .try_into()
        .expect("the config space of a node is a key");
    let subscribed = session.declare_subscriber_inner(
        &KeyExpr::from(own_config.clone()),
        Locality::Any,
        Callback::from({
            let session = session.clone();
            move |sample: Sample| on_config_write(&session, &own_config, sample)
        }),
        None,
    );
    if let Err(e) = subscribed {
        tracing::error!("Unable to serve the config space of the admin space: {}", e);
    }

    // The cooperative engine answers the whole space, its `linkstate` leg among the rest, from the
    // one queryable the engine's own space declares, under what the configuration states at each
    // query, so a write the subscriber above applies is what the next answer reports.
    #[cfg(feature = "engine-coop")]
    session.host_engine_admin_space();
}

/// Apply a put or a delete under `@/<zid>/<whatami>/config/**` to the configuration of the
/// session, when the configuration grants the write permission (read at each write, as upstream
/// reads it, so a permission changed at run time reaches the next write). The zid and the role of
/// the key may be wildcards: the key is the session's when it intersects its own config space,
/// and the path it writes is what follows `config/`. A value that is an array item by id is
/// inserted as one (`zenoh/src/net/runtime/adminspace.rs` @ `try_insert_json5_array_item`).
fn on_config_write(session: &WeakSession, own_config: &keyexpr, sample: Sample) {
    let config = session.config_notifier();
    if !config.lock().adminspace.permissions().write {
        tracing::error!(
            "Received PUT on '{}' but adminspace.permissions.write=false in configuration",
            sample.key_expr()
        );
        return;
    }
    let key_expr = sample.key_expr();
    if !own_config.intersects(key_expr) {
        return;
    }
    // `@/<zid>/<whatami>/config/<key>`: the path is what follows the fourth segment.
    let mut parts = key_expr.as_str().splitn(5, '/');
    let path = match (parts.next(), parts.nth(2), parts.next()) {
        (Some("@"), Some("config"), Some(path)) if !path.is_empty() => path,
        _ => {
            tracing::error!(
                "Failed to extract non-empty config key suffix from {}",
                key_expr
            );
            return;
        }
    };
    #[cfg(feature = "plugins")]
    if write_storage_intent(session, &config, &sample) {
        return;
    }
    match sample.kind() {
        SampleKind::Put => match std::str::from_utf8(&sample.payload().to_bytes()) {
            Ok(json) => {
                tracing::trace!("Insert conf value {} : {}", key_expr, json);
                if let Err(e) = config
                    .try_insert_json5_array_item(path, json)
                    .and_then(|applied| {
                        if applied {
                            Ok(())
                        } else {
                            config.insert_json5(path, json)
                        }
                    })
                {
                    tracing::error!("Error inserting conf value {} : {} - {}", key_expr, json, e);
                }
            }
            Err(e) => tracing::error!("Received non utf8 conf value on {} : {}", key_expr, e),
        },
        SampleKind::Delete => {
            tracing::trace!("Deleting conf value {}", key_expr);
            if let Err(e) = config
                .try_remove_json5_array_item(path)
                .and_then(|applied| if applied { Ok(()) } else { config.remove(path) })
            {
                tracing::error!("Error deleting conf value {} : {}", key_expr, e);
            }
        }
    }
}

/// Write wz's storage intent `sample` carries (`storage-add`, `storage-del`, `volume-add`,
/// `volume-del` below the config space) as the storage manager's document it leaves,
/// `plugins/storage_manager`, which the started storage manager checks and applies as any write
/// of its document; whether `sample` was one. The intent is decoded as every wz host decodes it,
/// and read and rewritten under one hold of the configuration, so two intents do not lose each
/// other's change. Any other key is the configuration's, written as upstream writes it.
#[cfg(feature = "plugins")]
fn write_storage_intent(
    session: &WeakSession,
    config: &crate::api::config::Notifier<zenoh_config::ExpandedConfig>,
    sample: &Sample,
) -> bool {
    use wz_admin::adminspace::{
        parse_admin_config_write, AdminConfigWrite, AdminConfigWriteBody, AdminConfigWriteOutcome,
        AdminConfigWriteSpace,
    };
    use wz_session_core::json5::Json5Value;

    let payload = sample.payload().to_bytes();
    let body = match sample.kind() {
        SampleKind::Put => AdminConfigWriteBody::Put(&payload[..]),
        SampleKind::Delete => AdminConfigWriteBody::Del,
    };
    let space =
        AdminConfigWriteSpace::new(&session.zid().to_string(), config.lock().mode().to_str());
    // The permission was read before; a key that is no intent decodes as one of the configuration's.
    let AdminConfigWriteOutcome::Apply(intent) =
        parse_admin_config_write(&space, sample.key_expr().as_str(), body, true, &|_| true)
    else {
        return false;
    };
    if !matches!(
        intent,
        AdminConfigWrite::AddStorage { .. }
            | AdminConfigWrite::RemoveStorage(_)
            | AdminConfigWrite::AddVolume { .. }
            | AdminConfigWrite::RemoveVolume(_)
    ) {
        return false;
    }
    let key = format!(
        "plugins/{}",
        wz_storage::storage_plugin_config::STORAGE_MANAGER_PLUGIN
    );
    // Where the node places a storage the intent adds without a volume.
    #[cfg(feature = "storage-placement")]
    let unnamed = session.unnamed_storage_volume();
    #[cfg(not(feature = "storage-placement"))]
    let unnamed = wz_admin::adminspace::UnnamedStorageVolume::Memory;
    let written = {
        let mut held = config.lock();
        let current = match held.get_json(&key) {
            Ok(json) => wz_session_core::json5::parse(&json)
                .map_err(|e| format!("{key} is no JSON5 document: {e}")),
            Err(_) => Ok(Json5Value::Object(Vec::new())),
        };
        current
            .and_then(|current| {
                intent
                    .storage_manager_document(current, &unnamed)
                    .expect("a storage intent leaves a document or a refusal")
                    .map_err(|refusal| refusal.to_string())
            })
            .and_then(|document| {
                held.insert_json5(&key, &document.to_json5_text())
                    .map_err(|e| e.to_string())
            })
    };
    match written {
        Ok(()) => config.notify(&key),
        Err(e) => tracing::error!("Error applying {}: {}", sample.key_expr(), e),
    }
    true
}

#[cfg(test)]
mod tests {
    /// A session hosts no runtime admin space unless its configuration enables one, and one it
    /// enables answers a read and refuses a write: upstream's defaults
    /// (`commons/zenoh-config/src/lib.rs` @ `impl Default for PermissionsConf {`, and the
    /// `enabled` field's `#[serde(default = "set_false")]`), for a configuration built in code and
    /// for one read from a document that names none of the three keys.
    /// A query is answered under the configuration the session holds when it arrives, the
    /// `config` leg being the whole document. Turned red by a `config` leg read through a key
    /// path the configuration has no entry for (an empty one answers nothing but `{}`), or by a
    /// document read before the write.
    #[test]
    fn a_query_is_answered_under_the_document_the_session_holds_then() {
        let config = crate::api::config::Notifier::new(zenoh_config::Config::default().expanded());
        config
            .insert_json5("plugins/admin_probe/value", "1")
            .expect("a plugin key is writable");
        let statement = super::statement_of(&config);
        assert!(statement.read);
        let document: serde_json::Value =
            serde_json::from_str(&statement.config_json).expect("the config leg is JSON");
        assert_eq!(document["plugins"]["admin_probe"]["value"], 1);
        assert!(document.get("adminspace").is_some(), "{document}");
        assert_eq!(statement.metadata_json, "null");
    }

    /// A query is answered with no secret of the configuration, which the configuration keeps.
    /// Turned red by a `config` leg that is the configuration's own rendering.
    #[test]
    fn a_query_is_answered_with_no_secret_of_the_configuration() {
        let config = crate::api::config::Notifier::new(
            crate::config::Config::from_json5(
                r#"{ connect: { endpoints: ["tls/h:1#connect_private_key_raw=0badc0de"] },
                     transport: { auth: { usrpwd: { user: "u", password: "0badc0de" } } } }"#,
            )
            .expect("a document")
            .0
            .expanded(),
        );
        assert!(
            config.lock().to_string().contains("0badc0de"),
            "CONTROL: the configuration's own rendering states both"
        );
        let stated = super::statement_of(&config).config_json;
        assert!(!stated.contains("0badc0de"), "{stated}");
        assert!(
            stated.contains(r#""tls/h:1#connect_private_key_raw=<8 bytes>""#)
                && stated.contains(r#""user":"u""#),
            "{stated}"
        );
    }

    #[test]
    fn the_admin_space_is_off_and_read_only_by_default() {
        for config in [
            zenoh_config::Config::default(),
            crate::config::Config::from_json5("{ mode: \"client\" }")
                .expect("a document")
                .0,
        ] {
            assert!(!*config.adminspace.enabled());
            assert!(config.adminspace.permissions().read);
            assert!(!config.adminspace.permissions().write);
        }
    }

    /// The space reads the permission, the `metadata` and the whole document the configuration
    /// holds at the call, a write made since among them. Turned red by a document read by a key
    /// that names no value, which answers an empty object, or one kept from an earlier call.
    #[test]
    fn the_space_reads_what_the_configuration_states_now() {
        let config = crate::api::config::Notifier::new(
            crate::config::Config::from_json5(
                r#"{ mode: "peer", metadata: { name: "m" },
                     adminspace: { permissions: { read: false } } }"#,
            )
            .expect("a document")
            .0
            .expanded(),
        );
        let stated = super::statement_of(&config);
        assert!(!stated.read);
        assert_eq!(stated.metadata_json, r#"{"name":"m"}"#);
        assert!(
            stated.config_json.contains(r#""mode":"peer""#),
            "{}",
            stated.config_json
        );
        assert!(!stated.config_json.contains(r#""probe":42"#));
        config
            .insert_json5("plugins/probe", "42")
            .expect("a plugin's key");
        let stated = super::statement_of(&config);
        assert!(
            stated.config_json.contains(r#""probe":42"#),
            "{}",
            stated.config_json
        );
    }
}
