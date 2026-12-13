// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `[[limit]]` rows of `deploy/wz-config.toml`, as far as the gates read them.
//!
//! `scripts/lib/wz_config.py` is the one reader of the declaration and the one validator of it.
//! A gate here reads only the fields it acts on (a limit's `id`, `storage` and `read`), with a
//! TOML parser, and leaves holding the declaration to its own shape to that reader's gate: the
//! same check run twice would be a second verdict on one input.

use std::collections::BTreeMap;

/// The declaration, relative to the root.
pub const DECL: &str = "deploy/wz-config.toml";

/// A limit as a gate reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LimitRow {
    pub id: String,
    /// `capacity`, `quota`, `both` or `build-constant`.
    pub storage: String,
    /// `snapshot` or `build`; a capacity alone or a constant of the build states none.
    pub read: Option<String>,
}

/// The `[[limit]]` rows of the declaration `text`.
pub fn limit_rows(text: &str) -> Result<Vec<LimitRow>, String> {
    let table: toml::Table = text.parse().map_err(|e| format!("{e}"))?;
    let Some(rows) = table.get("limit").and_then(toml::Value::as_array) else {
        return Err("the declaration has no `limit`".to_string());
    };
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let field = |key: &str| {
                row.get(key)
                    .and_then(toml::Value::as_str)
                    .map(str::to_string)
            };
            let id = field("id").ok_or_else(|| format!("limit {index} states no `id`"))?;
            let storage =
                field("storage").ok_or_else(|| format!("limit `{id}` states no `storage`"))?;
            Ok(LimitRow {
                read: field("read"),
                id,
                storage,
            })
        })
        .collect()
}

/// The storages only the build decides, which no snapshot holds and no `read` names.
const BUILD_ONLY: [&str; 2] = ["capacity", "build-constant"];

/// The limits a stage after the build may decide (every limit that is not a capacity alone or a
/// constant of the build) that are declared read from the build (`read = "build"`), each with
/// `reason`.
pub fn declared_pending(
    rows: &[LimitRow],
    reason: &str,
) -> Result<BTreeMap<String, String>, String> {
    let mut pending = BTreeMap::new();
    for row in rows
        .iter()
        .filter(|row| !BUILD_ONLY.contains(&row.storage.as_str()))
    {
        match row.read.as_deref() {
            Some("build") => {
                pending.insert(row.id.clone(), reason.to_string());
            }
            Some(_) => {}
            None => return Err(format!("limit `{}` states no `read`", row.id)),
        }
    }
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use super::{declared_pending, limit_rows, LimitRow};
    use std::collections::BTreeMap;

    #[test]
    fn the_pending_set_is_the_open_limits_declared_read_from_the_build() {
        let rows = limit_rows(
            "schema_version = 1\n\n[[limit]]\nid = \"A\"\nstorage = \"both\"\nread = \"snapshot\"\n\n\
             [[limit]]\nid = \"B\"\nstorage = \"quota\"\nread = \"build\"\n\n\
             [[limit]]\nid = \"C\"\nstorage = \"capacity\"\n\n\
             [[limit]]\nid = \"D\"\nstorage = \"build-constant\"\n",
        )
        .unwrap();
        assert_eq!(
            rows[2],
            LimitRow {
                id: "C".into(),
                storage: "capacity".into(),
                read: None
            }
        );
        assert_eq!(
            declared_pending(&rows, "why").unwrap(),
            BTreeMap::from([("B".to_string(), "why".to_string())])
        );
    }

    #[test]
    fn an_open_limit_that_states_no_read_is_refused() {
        let rows = [LimitRow {
            id: "Q".into(),
            storage: "quota".into(),
            read: None,
        }];
        assert_eq!(
            declared_pending(&rows, "why").unwrap_err(),
            "limit `Q` states no `read`"
        );
    }

    #[test]
    fn a_declaration_without_limits_is_refused() {
        assert!(limit_rows("x = 1\n").is_err());
    }
}
