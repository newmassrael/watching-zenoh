// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `inventory_kinds.py`: what kind each inventory entry is (an atom, a `preset-` bundle or a
//! `debt-` item), and the tag an entry's `reason` carries in its head, defined once for every
//! consumer.
//!
//! The predicates over entries a caller holds are ported. Reading the entries is not: the
//! script asks `mnemosyne-cli query --list-inventory --json`, and no port has that view of the
//! store yet, so a caller passes the entries it read. The `--atoms` / `--debt` command line,
//! which prints the filtered list as JSON for the shell layers, is a tool and is not ported.
//!
//! Deliberate difference: an `id` that is not a string is passed over for `inventory_id`, and an
//! `inventory_id` that is not a string names no entry, where the script dies on the first string
//! method it calls on either.

use std::sync::LazyLock;

use serde_json::Value;
use wz_corpus::pyre::{self, Re};

pub const PRESET_PREFIX: &str = "preset-";
pub const DEBT_PREFIX: &str = "debt-";

/// The tag slot of a `reason` is its head token and nothing else.
static HEAD_TAG_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\s*([A-Za-z][A-Za-z0-9-]*)", pyre::NONE));

/// `entry.get("id") or entry.get("inventory_id")`, for a string.
pub fn entry_id(entry: &Value) -> Option<&str> {
    let id = entry
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    id.or_else(|| entry.get("inventory_id").and_then(Value::as_str))
}

/// The tag an inventory `reason` carries: its head token, upper-cased; none for an empty or
/// untagged reason.
pub fn reason_head_tag(reason: Option<&str>) -> Option<String> {
    HEAD_TAG_RE
        .match_(reason.unwrap_or_default())
        .map(|m| m.g(1).to_ascii_uppercase())
}

pub fn is_preset(eid: &str) -> bool {
    eid.starts_with(PRESET_PREFIX)
}

pub fn is_debt(eid: &str) -> bool {
    eid.starts_with(DEBT_PREFIX)
}

/// An atom is an entry that is neither a preset bundle nor a debt item.
pub fn is_atom(eid: &str) -> bool {
    !is_preset(eid) && !is_debt(eid)
}

/// `{id: entry}` of the entries whose id `keep` accepts, in the order a Python dict keeps them.
fn kind<'a>(entries: &'a [Value], keep: fn(&str) -> bool) -> Vec<(String, &'a Value)> {
    let mut out: Vec<(String, &Value)> = Vec::new();
    for entry in entries {
        let Some(eid) = entry_id(entry).filter(|eid| !eid.is_empty() && keep(eid)) else {
            continue;
        };
        match out.iter_mut().find(|(id, _)| id == eid) {
            Some(slot) => slot.1 = entry,
            None => out.push((eid.to_string(), entry)),
        }
    }
    out
}

/// `{id: entry}` for the atom kind only: the denominator the inventory layers report.
pub fn atoms(entries: &[Value]) -> Vec<(String, &Value)> {
    kind(entries, is_atom)
}

/// `{id: entry}` for registered debt items only.
pub fn debt(entries: &[Value]) -> Vec<(String, &Value)> {
    kind(entries, is_debt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inventory_kinds_reads_the_head_of_a_reason_as_its_tag() {
        assert_eq!(
            reason_head_tag(Some("UNBUILT: F=adapter")).as_deref(),
            Some("UNBUILT")
        );
        assert_eq!(
            reason_head_tag(Some("  closed R311Y725")).as_deref(),
            Some("CLOSED")
        );
        assert_eq!(
            reason_head_tag(Some("partial-x9 and prose")).as_deref(),
            Some("PARTIAL-X9")
        );
        assert_eq!(reason_head_tag(Some("(R1) UNBUILT")), None);
        assert_eq!(reason_head_tag(Some("")), None);
        assert_eq!(reason_head_tag(None), None);
    }

    #[test]
    fn inventory_kinds_names_each_kind_by_its_prefix() {
        assert!(is_preset("preset-ap-client") && !is_atom("preset-ap-client"));
        assert!(is_debt("debt-928") && !is_atom("debt-928"));
        assert!(is_atom("session-matching") && !is_debt("session-matching"));
    }

    #[test]
    fn inventory_kinds_filters_the_entries_a_caller_read() {
        let entries = vec![
            json!({"id": "query-get", "reason": "a"}),
            json!({"id": "preset-ap", "reason": "b"}),
            json!({"inventory_id": "debt-1", "reason": "c"}),
            json!({"id": "", "inventory_id": "debt-2"}),
            json!({"id": 7}),
            json!({"reason": "no id"}),
            json!({"id": "query-get", "reason": "d"}),
        ];
        let atoms = atoms(&entries);
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].0, "query-get");
        assert_eq!(atoms[0].1["reason"], "d");
        let debt: Vec<String> = debt(&entries).into_iter().map(|(id, _)| id).collect();
        assert_eq!(debt, ["debt-1", "debt-2"]);
    }
}
