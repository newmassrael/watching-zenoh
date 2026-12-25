// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The two generators as products bx makes and lays ("The products" in
//! `scripts/lib/sce-codegen-oracle.sh`), and the regeneration that runs on them: the scripts
//! themselves, in a fixture checkout, over a `cargo` that writes a program and keeps a log of its
//! calls. The scripts use GNU coreutils and util-linux, which is where bx runs them.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::SystemTime;

use wz_codegen_build::{checkout_root, sce_codegen_store_entry};

use super::provenance::{git, init_sce_fixture};

const SCRIPTS: [&str; 9] = [
    "scripts/build-sce.sh",
    "scripts/build-codec-gen.sh",
    "scripts/regen-codegen.sh",
    "scripts/formal/regen-transport-models.sh",
    "scripts/formal/formal-units.sh",
    "scripts/lib/artifact-root.sh",
    "scripts/lib/build-evidence.sh",
    "scripts/lib/sce-codegen-oracle.sh",
    "scripts/lib/vendored-oracle.sh",
];

/// What build-codec-gen.sh digests beside itself.
const XTASK: [&str; 6] = [
    "xtask/Cargo.toml",
    "xtask/Cargo.lock",
    "xtask/src/lib.rs",
    "xtask/src/codec_set.rs",
    "xtask/src/forge.rs",
    "xtask/src/bin/codec_gen.rs",
];

/// What the scripts of docs/formal read of the tree: the feature model the chart's selection is taken
/// from, with every feature they name, and the reader of the judge's list, which here says the judge.
const FORMAL: [(&str, &str); 2] = [
    (
        "sources/features/wz-session-core.scxml",
        r#"<features xmlns="http://sce.dev/ext">
<feature name="face-departures"/><feature name="lease-expiry-close"/><feature name="rx-control"/>
<feature name="rx-push"/><feature name="rx-response"/><feature name="session-multicast"/>
<feature name="session-unicast-accept"/><feature name="transport-keepalive"/>
</features>"#,
    ),
    (
        "scripts/lib/formal_units.py",
        "import sys\nat = sys.argv.index\nopen(sys.argv[at('--out') + 1], 'w').write(sys.argv[at('--bin') + 1])\n",
    ),
];

/// What a spawn of the generator names of the submodule.
const SCE: [&str; 2] = ["schemas/sce-forge.xsd", "tools/codegen/templates/a.jinja2"];

/// Builds the program its arguments name, runs none, and says each call in `$CARGO_LOG`.
const CARGO: &str = r#"#!/usr/bin/env bash
set -eu
case "$*" in
    *"--bin sce-codegen"*) made=target/release/sce-codegen; said="build sce-codegen" ;;
    *"--bin codec-gen"*)
        target=""
        while (($#)); do
            [[ "$1" != --target-dir ]] || target="$2"
            shift
        done
        made="$target/release/codec-gen"
        said="build codec-gen"
        ;;
    *"-- regen") made=""; said="regen store=$WZ_ORACLE_STORE codec-gen=$WZ_CODEC_GEN" ;;
    *) echo "cargo stand-in: no such call: $*" >&2; exit 9 ;;
esac
echo "$said" >>"$CARGO_LOG"
[[ -n "$made" ]] || exit 0
mkdir -p "$(dirname "$made")"
printf '#!/bin/sh\necho a program\n' >"$made"
chmod 0755 "$made"
"#;

struct Checkout {
    dir: tempfile::TempDir,
}

impl Checkout {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let made = Self { dir };
        let root = made.root();
        for script in SCRIPTS {
            put(
                &root.join(script),
                &std::fs::read(checkout_root().join(script)).expect(script),
            );
        }
        put(
            &root.join("rust-toolchain.toml"),
            b"[toolchain]\nchannel = \"1.0.0\"\n",
        );
        for file in XTASK {
            put(&root.join(file), file.as_bytes());
        }
        for (file, text) in FORMAL {
            put(&root.join(file), text.as_bytes());
        }
        git(&root, &["init", "--quiet"]);
        init_sce_fixture(&made.sce());
        for file in SCE {
            put(&made.sce().join(file), file.as_bytes());
        }
        made.commit_sce();
        let cargo = made.host().join("bin/cargo");
        put(&cargo, CARGO.as_bytes());
        std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        made
    }

    /// The checkout, as git spells it.
    fn root(&self) -> PathBuf {
        let root = self.host().join("checkout");
        std::fs::create_dir_all(&root).expect("mkdir checkout");
        root
    }

    fn host(&self) -> PathBuf {
        self.dir.path().canonicalize().expect("the fixture")
    }

    fn sce(&self) -> PathBuf {
        self.root().join("vendor/sce")
    }

    /// Commit what the submodule holds.
    fn commit_sce(&self) {
        git(&self.sce(), &["add", "--all"]);
        git(
            &self.sce(),
            &[
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "user.name=fixture",
                "commit",
                "--quiet",
                "-m",
                "move",
            ],
        );
    }

    /// The machine's own store, which no action reads or writes.
    fn store(&self) -> PathBuf {
        self.host().join("store")
    }

    fn sce_product(&self) -> PathBuf {
        self.root().join("products/sce-codegen")
    }

    fn codec_product(&self) -> PathBuf {
        self.root().join("products/codec-gen")
    }

    /// Run `script` of the checkout, as the bx action `action` where one is named.
    fn run(&self, action: Option<&str>, script: &str, args: &[&str]) -> Output {
        let path = std::env::join_paths(std::iter::once(self.host().join("bin")).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        ))
        .expect("a PATH");
        let mut cmd = Command::new("bash");
        cmd.arg(script)
            .args(args)
            .current_dir(self.root())
            .env("PATH", path)
            .env("CARGO_LOG", self.host().join("cargo.log"))
            .env("WZ_ORACLE_STORE", self.store())
            .env("RUNCI_LOG_DIR", self.host().join("logs"))
            .env_remove("WZ_ARTIFACT_ROOT")
            .env_remove("WZ_SCE_ORACLE_REQUIRE")
            .env_remove("WZ_CODEC_GEN")
            .env_remove("BX_ACTION");
        if let Some(action) = action {
            cmd.env("BX_ACTION", action);
        }
        cmd.output().expect("spawn bash")
    }

    fn make_sce_codegen(&self) -> Output {
        self.run(
            Some("sce-codegen"),
            "scripts/build-sce.sh",
            &["--product", "products/sce-codegen"],
        )
    }

    fn make_codec_gen(&self) -> Output {
        self.run(
            Some("codec-gen"),
            "scripts/build-codec-gen.sh",
            &["--product", "products/codec-gen"],
        )
    }

    fn write_models(&self, action: Option<&str>) -> Output {
        self.run(action, "scripts/formal/regen-transport-models.sh", &[])
    }

    fn list_units(&self, action: Option<&str>) -> Output {
        self.run(action, "scripts/formal/formal-units.sh", &["units.json"])
    }

    fn regenerate(&self, action: Option<&str>) -> Output {
        self.run(action, "scripts/regen-codegen.sh", &[])
    }

    /// The calls of `cargo` since the last time they were asked for.
    fn cargo_calls(&self) -> Vec<String> {
        let log = self.host().join("cargo.log");
        let said = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        said.lines().map(str::to_owned).collect()
    }
}

fn put(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    std::fs::write(path, bytes).expect("write");
}

/// Every path under `dir` with when it was last written, in order.
fn tree(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut found = Vec::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(at) = dirs.pop() {
        for entry in std::fs::read_dir(&at).expect("read a directory") {
            let entry = entry.expect("an entry");
            let meta = entry.metadata().expect("its metadata");
            found.push((entry.path(), meta.modified().expect("its time")));
            if meta.is_dir() {
                dirs.push(entry.path());
            }
        }
    }
    found.sort();
    found
}

fn passed(out: &Output) {
    assert!(out.status.success(), "{}", said(out));
}

fn refused(out: &Output, why: &str) {
    assert_eq!(out.status.code(), Some(1), "{}", said(out));
    assert!(said(out).contains(why), "no {why:?} in {}", said(out));
}

fn said(out: &Output) -> String {
    format!(
        "exit {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The action's regeneration runs both laid programs, compiles neither, and leaves the products and
/// the machine's store as they were.
#[test]
fn a_regeneration_runs_the_laid_generators_and_builds_none() {
    let checkout = Checkout::new();
    passed(&checkout.make_sce_codegen());
    passed(&checkout.make_codec_gen());
    assert_eq!(
        checkout.cargo_calls(),
        ["build sce-codegen", "build codec-gen"]
    );

    let entry = sce_codegen_store_entry(&checkout.sce_product(), &checkout.root(), &checkout.sce())
        .expect("an entry");
    assert!(entry.join("sce-codegen").is_file());
    let products = checkout.root().join("products");
    let laid = tree(&products);
    assert!(
        !laid
            .iter()
            .any(|(path, _)| path.extension().is_some_and(|e| e == "lock")),
        "a product carries the lock of its making: {laid:?}"
    );

    passed(&checkout.regenerate(Some("regen-codegen")));
    let calls = checkout.cargo_calls();
    let [call] = calls.as_slice() else {
        panic!("one call was wanted: {calls:?}");
    };
    let codec_gen = laid
        .iter()
        .map(|(path, _)| path)
        .find(|path| path.is_file() && path.ends_with("codec-gen"))
        .expect("the codec generator");
    assert!(codec_gen.starts_with(checkout.codec_product()));
    assert_eq!(
        *call,
        format!(
            "regen store={} codec-gen={}",
            checkout.sce_product().display(),
            codec_gen.display()
        )
    );
    assert_eq!(tree(&products), laid, "a reader wrote into a laid product");
    assert!(
        !checkout.store().exists(),
        "an action wrote the machine's store"
    );
}

/// The action holds the memory of a generation alone, so with either generator missing, or of
/// another pin, it stops before any compile.
#[test]
fn the_action_refuses_where_a_generator_of_this_pin_is_not_laid() {
    let none_laid = "holds no build of this tree's pin";
    let checkout = Checkout::new();
    refused(&checkout.regenerate(Some("regen-codegen")), none_laid);
    passed(&checkout.make_sce_codegen());
    refused(&checkout.regenerate(Some("regen-codegen")), none_laid);
    std::fs::remove_dir_all(checkout.sce_product()).expect("take the product away");
    passed(&checkout.make_codec_gen());
    refused(&checkout.regenerate(Some("regen-codegen")), none_laid);
    passed(&checkout.make_sce_codegen());
    passed(&checkout.regenerate(Some("regen-codegen")));
    checkout.cargo_calls();

    // The checkout keeps the program of its own build, which is no product.
    std::fs::remove_dir_all(checkout.codec_product()).expect("take the product away");
    refused(&checkout.regenerate(Some("regen-codegen")), none_laid);
    passed(&checkout.make_codec_gen());
    checkout.cargo_calls();

    std::fs::write(checkout.sce().join("README"), b"another revision\n").expect("edit");
    checkout.commit_sce();
    refused(&checkout.regenerate(Some("regen-codegen")), none_laid);
    assert_eq!(checkout.cargo_calls(), [""; 0]);
}

/// Outside the action a checkout with no product builds both once and keeps them in the machine's
/// store, which the next regeneration takes.
#[test]
fn a_regeneration_by_hand_builds_what_is_not_laid_and_keeps_it() {
    let checkout = Checkout::new();
    passed(&checkout.regenerate(None));
    let calls = checkout.cargo_calls();
    assert_eq!(calls[..2], ["build sce-codegen", "build codec-gen"]);
    assert_eq!(calls.len(), 3, "{calls:?}");
    let regen = &calls[2];
    let in_store = format!("codec-gen={}/", checkout.store().display());
    assert!(regen.contains(&in_store), "{regen}");

    passed(&checkout.regenerate(None));
    assert_eq!(checkout.cargo_calls(), calls[2..]);
    assert!(!checkout.root().join("products").exists());
}

/// The chart's models and the units of the lane that checks them are written by the laid generator as
/// well: their actions build none, and refuse where none is laid.
#[test]
fn the_models_and_the_units_take_the_laid_generator_and_build_none() {
    let checkout = Checkout::new();
    let (models, units) = (Some("formal-transport-models"), Some("formal-units"));
    let none_laid = "holds no build of this tree's pin";
    refused(&checkout.write_models(models), none_laid);
    refused(&checkout.list_units(units), none_laid);
    assert_eq!(checkout.cargo_calls(), [""; 0]);

    passed(&checkout.make_sce_codegen());
    checkout.cargo_calls();
    passed(&checkout.write_models(models));
    passed(&checkout.list_units(units));
    assert_eq!(checkout.cargo_calls(), [""; 0]);
    let written = tree(&checkout.root().join("docs/formal/transport"));
    assert_eq!(written.len(), 6, "{written:?}");
    for (module, _) in written {
        assert_eq!(
            std::fs::read_to_string(&module).expect("a module"),
            "a program\n"
        );
    }
    let judge =
        std::fs::read_to_string(checkout.root().join("units.json")).expect("the judge taken");
    assert!(Path::new(&judge).starts_with(checkout.sce_product()));

    std::fs::write(checkout.sce().join("README"), b"another revision\n").expect("edit");
    checkout.commit_sce();
    refused(&checkout.write_models(models), none_laid);
    refused(&checkout.list_units(units), none_laid);
    assert_eq!(checkout.cargo_calls(), [""; 0]);

    // By hand, one build serves both.
    passed(&checkout.write_models(None));
    passed(&checkout.list_units(None));
    assert_eq!(checkout.cargo_calls(), ["build sce-codegen"]);
}

/// A product is named by a revision, so a submodule with changes of its own makes none.
#[test]
fn an_edited_submodule_makes_no_product() {
    let checkout = Checkout::new();
    std::fs::write(
        checkout.sce().join("NEW_TEMPLATE"),
        b"nobody committed it\n",
    )
    .expect("write");
    let no_product = "there is no product to make";
    refused(&checkout.make_sce_codegen(), no_product);
    refused(&checkout.make_codec_gen(), no_product);
    assert_eq!(checkout.cargo_calls(), [""; 0]);
}
