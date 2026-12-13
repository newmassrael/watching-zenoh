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
//! 3. The script's `--selftest` reads the real workspaces and is no CI leg; it is not a cargo
//!    test, which reads no work tree.

use std::sync::Arc;

use serde_json::Value;
use wz_corpus::{CargoMetadata, Corpus};

use super::cargo_activation;

/// name -> manifest, relative to the root. The one place the list is written.
pub const MANIFESTS: [(&str, &str); 2] = [
    // The wz stack: its packages are under `crates/`, its manifest is the root's.
    ("crates", "Cargo.toml"),
    ("xtask", "xtask/Cargo.toml"),
];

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
        let meta = run.json()?;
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
