// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which dependencies a build activates, read off `cargo metadata`: the port of
//! `scripts/lib/cargo_activation.py`.
//!
//! The `resolve` graph of `cargo metadata --all-features` carries an edge to an optional
//! dependency whenever a feature so much as mentions it, a weak `dep?/feat` included, though the
//! build compiles that dependency only when something turns it on. An edge to a non-optional
//! dependency is active; an edge to an optional one is active when an enabled feature of the
//! package (the resolve node's `features`, already closed) is the dependency's implicit feature
//! or names `dep:<name>`, `<name>` or `<name>/<feat>`, the name as the manifest spells it (its
//! `rename` when it has one).
//!
//! Difference: a document missing a field the Python indexes (`packages`, `resolve.nodes`, a
//! node's `deps`, a package's `dependencies`, a dependency's package) is an error naming the
//! field, where the Python raises `KeyError` or `TypeError`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// `_activates`: whether one feature's definition turns the optional dependency on.
fn activates(definition: &[Value], name: &str) -> bool {
    let dep = format!("dep:{name}");
    let sub = format!("{name}/");
    definition
        .iter()
        .filter_map(Value::as_str)
        .any(|entry| entry == dep || entry == name || entry.starts_with(&sub))
}

/// `_edge_is_active`: whether `pkg`, with `enabled` features, activates its dependency on the
/// package named `dep_name` (the package's name, not the rename).
fn edge_is_active(pkg: &Value, enabled: &BTreeSet<&str>, dep_name: &str) -> Result<bool, String> {
    let decls: Vec<&Value> = field(pkg, "dependencies")?
        .as_array()
        .ok_or("a package's dependencies are no list")?
        .iter()
        .filter(|d| d.get("name").and_then(Value::as_str) == Some(dep_name))
        .collect();
    // An edge the lock knows and the manifest does not declare: nothing here can say it is
    // inactive, and dropping it would shrink a population on a guess.
    if decls.is_empty() {
        return Ok(true);
    }
    for decl in decls {
        if !decl.get("optional").is_some_and(truthy) {
            return Ok(true);
        }
        let spelled = decl
            .get("rename")
            .filter(|r| truthy(r))
            .or_else(|| decl.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if enabled.contains(spelled) {
            return Ok(true);
        }
        let features = pkg.get("features").and_then(Value::as_object);
        let on = enabled.iter().any(|f| {
            features
                .and_then(|fs| fs.get(*f))
                .and_then(Value::as_array)
                .is_some_and(|definition| activates(definition, spelled))
        });
        if on {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Python's truth of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn field<'v>(value: &'v Value, key: &str) -> Result<&'v Value, String> {
    value.get(key).ok_or_else(|| format!("KeyError: '{key}'"))
}

fn list<'v>(value: &'v Value, key: &str) -> Result<&'v [Value], String> {
    field(value, key)?
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("'{key}' is no list"))
}

fn text<'v>(value: &'v Value, key: &str) -> Result<&'v str, String> {
    field(value, key)?
        .as_str()
        .ok_or_else(|| format!("'{key}' is no string"))
}

/// The package of an id the resolve graph names.
fn package<'v>(by_id: &BTreeMap<&str, &'v Value>, id: &str) -> Result<&'v Value, String> {
    by_id
        .get(id)
        .copied()
        .ok_or_else(|| format!("KeyError: '{id}'"))
}

/// `activated_edges`: package id -> the ids of the dependencies its build activates.
pub fn activated_edges(meta: &Value) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let mut by_id: BTreeMap<&str, &Value> = BTreeMap::new();
    for pkg in list(meta, "packages")? {
        by_id.insert(text(pkg, "id")?, pkg);
    }
    let mut out = BTreeMap::new();
    for node in list(field(meta, "resolve")?, "nodes")? {
        let id = text(node, "id")?;
        let pkg = package(&by_id, id)?;
        let enabled: BTreeSet<&str> = match node.get("features") {
            Some(Value::Array(features)) => features.iter().filter_map(Value::as_str).collect(),
            _ => BTreeSet::new(),
        };
        let mut active = BTreeSet::new();
        for dep in list(node, "deps")? {
            let dep_id = text(dep, "pkg")?;
            if edge_is_active(pkg, &enabled, text(package(&by_id, dep_id)?, "name")?)? {
                active.insert(dep_id.to_string());
            }
        }
        out.insert(id.to_string(), active);
    }
    Ok(out)
}

/// `activated_packages`: the ids of every package a build of some workspace member compiles,
/// the members and everything they reach over active edges.
pub fn activated_packages(meta: &Value) -> Result<BTreeSet<String>, String> {
    let edges = activated_edges(meta)?;
    let mut seen = BTreeSet::new();
    for member in list(meta, "workspace_members")? {
        seen.insert(
            member
                .as_str()
                .ok_or("a workspace member is no string")?
                .to_string(),
        );
    }
    let mut stack: Vec<String> = seen.iter().cloned().collect();
    while let Some(id) = stack.pop() {
        for next in edges.get(&id).into_iter().flatten() {
            if seen.insert(next.clone()) {
                stack.push(next.clone());
            }
        }
    }
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `_fixture`: `app` depends on `lib`; `lib` has five optional dependencies and turns three
    /// of them on three different ways, names one only weakly and one not at all.
    fn fixture() -> Value {
        let pkg = |name: &str, deps: &[(&str, bool, Option<&str>)], features: Value| {
            json!({
                "id": format!("{name} 1.0"),
                "name": name,
                "dependencies": deps
                    .iter()
                    .map(|(d, opt, ren)| json!({"name": d, "optional": opt, "rename": ren}))
                    .collect::<Vec<_>>(),
                "features": features,
            })
        };
        let node = |name: &str, deps: &[&str], features: &[&str]| {
            json!({
                "id": format!("{name} 1.0"),
                "deps": deps.iter().map(|d| json!({"pkg": format!("{d} 1.0")})).collect::<Vec<_>>(),
                "features": features,
            })
        };
        json!({
            "packages": [
                pkg("app", &[("lib", false, None)], json!({})),
                pkg(
                    "lib",
                    &[
                        ("weak", true, None),
                        ("viadep", true, None),
                        ("implicit", true, None),
                        ("renamed-pkg", true, Some("alias")),
                        ("off", true, None),
                    ],
                    json!({
                        "static": ["weak?/static"],
                        "use-viadep": ["dep:viadep"],
                        "use-alias": ["alias/extra"],
                    }),
                ),
                pkg("weak", &[], json!({})),
                pkg("viadep", &[], json!({})),
                pkg("implicit", &[], json!({})),
                pkg("renamed-pkg", &[], json!({})),
                pkg("off", &[], json!({})),
            ],
            "workspace_members": ["app 1.0"],
            "resolve": {"nodes": [
                node("app", &["lib"], &[]),
                node(
                    "lib",
                    &["weak", "viadep", "implicit", "renamed-pkg", "off"],
                    &["static", "use-viadep", "implicit", "use-alias"],
                ),
                node("weak", &[], &[]),
                node("viadep", &[], &[]),
                node("implicit", &[], &[]),
                node("renamed-pkg", &[], &[]),
                node("off", &[], &[]),
            ]},
        })
    }

    #[test]
    fn cargo_activation_a_weak_feature_activates_nothing() {
        let got: BTreeSet<String> = activated_packages(&fixture())
            .expect("the fixture is whole")
            .iter()
            .map(|id| id.split(' ').next().unwrap_or_default().to_string())
            .collect();
        let want: BTreeSet<String> = ["app", "lib", "viadep", "implicit", "renamed-pkg"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn cargo_activation_an_undeclared_edge_stays_active() {
        let mut meta = fixture();
        meta["packages"][1]["dependencies"] = json!([]);
        let got = activated_packages(&meta).expect("the fixture is whole");
        assert!(got.contains("weak 1.0") && got.contains("off 1.0"));
    }

    #[test]
    fn cargo_activation_names_a_missing_field() {
        let mut meta = fixture();
        meta["resolve"] = Value::Null;
        assert_eq!(
            activated_packages(&meta).expect_err("no resolve"),
            "KeyError: 'nodes'"
        );
    }
}
