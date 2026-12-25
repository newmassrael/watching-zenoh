// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cargo workspaces this repository builds, read as one document: the port of
//! `scripts/lib/cargo_workspaces.py`.
//!
//! [`MANIFESTS`] is the one list of them; [`merged_active`] is the packages every workspace's
//! build activates ([`super::cargo_activation`]), unioned by package id, and every workspace's
//! members. A gate whose question is what any build of the repository may demand reads that, so
//! a package only one workspace carries is not left out.
//!
//! Differences:
//! 1. `cargo metadata` runs through the corpus at the root with the manifest's path relative to
//!    it, where the Python hands cargo the absolute path; cargo answers both the same.
//! 2. A refused run is an error with the Python's `RuntimeError` text, which the caller prints;
//!    the Python raises it.
//! 3. [`metadata`] is the whole document, and [`merged_active`] cuts it to the package built
//!    ([`BUILT_PACKAGE`]), which is the only reader of a workspace so cut. The Python's cut drops the
//!    packages the built one does not reach too, which is what the activation leaves out here.
//! 4. The script's `--selftest` reads the real workspaces and is no CI leg; it is not a cargo
//!    test, which reads no work tree.

use std::sync::Arc;

use serde_json::Value;
use wz_corpus::{CargoMetadata, Corpus};

use super::cargo_activation;

/// name -> manifest, relative to the root. The one place the list is written.
pub const MANIFESTS: [(&str, &str); 3] = [
    // The wz stack: its packages are under `crates/`, its manifest is the root's.
    ("crates", "Cargo.toml"),
    ("xtask", "xtask/Cargo.toml"),
    ("sce", "vendor/sce/Cargo.toml"),
];

/// A workspace this repository builds one package of: its other members, and what only they
/// reach, are no build of this repository.
pub const BUILT_PACKAGE: [(&str, &str); 1] = [
    // `scripts/build-sce.sh`.
    ("sce", "sce-build"),
];

/// `built_part()`: `meta` with `package` as its one member, which is where
/// [`cargo_activation::activated_packages`] starts.
fn built_part(meta: &Value, package: &str) -> Result<Value, String> {
    let members = meta
        .get("workspace_members")
        .and_then(Value::as_array)
        .ok_or("KeyError: 'workspace_members'")?;
    let kept: Vec<Value> = meta
        .get("packages")
        .and_then(Value::as_array)
        .ok_or("KeyError: 'packages'")?
        .iter()
        .filter(|p| p.get("name").and_then(Value::as_str) == Some(package))
        .filter_map(|p| p.get("id"))
        .filter(|id| members.contains(id))
        .cloned()
        .collect();
    if kept.is_empty() {
        return Err(format!(
            "no member of the workspace is `{package}`, the package built from it"
        ));
    }
    let mut cut = meta.clone();
    cut["workspace_members"] = Value::Array(kept);
    Ok(cut)
}

/// `metadata(name)`: `cargo metadata --all-features` of one workspace.
pub fn metadata(corpus: &Corpus, name: &str) -> Result<Arc<CargoMetadata>, String> {
    let manifest = MANIFESTS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, m)| *m)
        .ok_or_else(|| format!("KeyError: '{name}'"))?;
    let run = corpus
        .cargo_metadata(
            "",
            &[
                "--all-features",
                "--format-version",
                "1",
                "--manifest-path",
                manifest,
            ],
        )
        .map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        let rc = run
            .code
            .map_or_else(|| "None".to_string(), |c| c.to_string());
        let said: String = run.stderr.chars().take(400).collect();
        return Err(format!(
            "`cargo metadata` failed for the `{name}` workspace (rc={rc}): {said}"
        ));
    }
    Ok(run)
}

/// What [`merged_active`] gives: the only two fields of the Python's merged document.
#[derive(Debug, Default)]
pub struct Merged {
    pub packages: Vec<Value>,
    pub workspace_members: Vec<String>,
}

/// `merged_active()`: the packages every workspace's build activates, unioned by package id (the
/// first workspace's copy kept), and every workspace's members, each once. The `resolve` section
/// is dropped: it is one workspace's feature unification, and a union of two describes no build.
pub fn merged_active(corpus: &Corpus) -> Result<Merged, String> {
    let mut merged = Merged::default();
    let mut ids: Vec<String> = Vec::new();
    for (name, _) in MANIFESTS {
        let run = metadata(corpus, name)?;
        let whole = run.json()?;
        let cut = match BUILT_PACKAGE.iter().find(|(n, _)| *n == name) {
            Some((_, package)) => Some(built_part(whole, package)?),
            None => None,
        };
        let meta = cut.as_ref().unwrap_or(whole);
        let active = cargo_activation::activated_packages(meta)?;
        for pkg in meta
            .get("packages")
            .and_then(Value::as_array)
            .ok_or("KeyError: 'packages'")?
        {
            let Some(id) = pkg.get("id").and_then(Value::as_str) else {
                continue;
            };
            if active.contains(id) && !ids.iter().any(|seen| seen == id) {
                ids.push(id.to_string());
                merged.packages.push(pkg.clone());
            }
        }
        for member in meta
            .get("workspace_members")
            .and_then(Value::as_array)
            .ok_or("KeyError: 'workspace_members'")?
        {
            let member = member.as_str().unwrap_or_default();
            if !merged.workspace_members.iter().any(|m| m == member) {
                merged.workspace_members.push(member.to_string());
            }
        }
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn whole() -> Value {
        json!({
            "packages": [
                {"id": "gen 1", "name": "gen"},
                {"id": "other 1", "name": "other"},
                {"id": "dep 1", "name": "dep"},
            ],
            "workspace_members": ["gen 1", "other 1"],
        })
    }

    #[test]
    fn cargo_workspaces_a_cut_workspace_holds_the_built_package_alone() {
        let cut = built_part(&whole(), "gen").expect("a member");
        assert_eq!(cut["workspace_members"], json!(["gen 1"]));
        assert_eq!(cut["packages"], whole()["packages"]);
    }

    #[test]
    fn cargo_workspaces_a_package_that_is_no_member_is_refused() {
        for absent in ["gone", "dep"] {
            let refusal = built_part(&whole(), absent).expect_err("no member");
            assert!(refusal.contains(&format!("`{absent}`")), "{refusal}");
        }
    }
}
