// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The programs of this repository as products bx makes and lays ("The products" in
//! `scripts/lib/sce-codegen-oracle.sh`), and the derives of a landing that run on them: the scripts
//! themselves, in a fixture checkout, over a `cargo` that writes a program and keeps a log of its
//! calls. A derive compiles nothing, so in one of them that log stays empty; the derives that take no
//! program are run over a `cargo` of the same kind by `scripts/lib/derive_rehearsal.py`. The scripts
//! use GNU coreutils and util-linux, which is where bx runs them.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::SystemTime;

use wz_codegen_build::{checkout_root, sce_codegen_store_entry};

use super::provenance::{git, init_sce_fixture};

const SCRIPTS: [&str; 15] = [
    "scripts/build-sce.sh",
    "scripts/build-xtask.sh",
    "scripts/regen-codegen.sh",
    "scripts/wz-verify.sh",
    "scripts/formal/regen-transport-models.sh",
    "scripts/formal/formal-units.sh",
    "scripts/lib/artifact-root.sh",
    "scripts/lib/build-evidence.sh",
    "scripts/lib/git_scratch.py",
    "scripts/lib/git_tree.py",
    "scripts/lib/tool_budgets.toml",
    "scripts/lib/tool_memory.py",
    "scripts/lib/sce-codegen-oracle.sh",
    "scripts/lib/sce-codegen-store.sh",
    "scripts/lib/vendored-oracle.sh",
];

/// What build-xtask.sh digests beside itself, and what wz-verify.sh does.
const SOURCES: [&str; 16] = [
    "Cargo.toml",
    "xtask/Cargo.toml",
    "xtask/Cargo.lock",
    "xtask/src/main.rs",
    "xtask/src/lib.rs",
    "xtask/src/codec_set.rs",
    "xtask/src/forge.rs",
    "xtask/src/bin/codec_gen.rs",
    "crates/wz-codegen-build/Cargo.toml",
    "crates/wz-codegen-build/src/lib.rs",
    "crates/wz-switchboard-codegen/Cargo.toml",
    "crates/wz-switchboard-codegen/src/lib.rs",
    "crates/wz-switchboard-schema/Cargo.toml",
    "crates/wz-switchboard-schema/src/lib.rs",
    "crates/wz-session-core/src/keyexpr_canon/pass.rs",
    "tools/wz-verify/Cargo.toml",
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

/// Builds the program its arguments name and says each call in `$CARGO_LOG`. A program says each run of
/// its own in `$RUN_LOG`; the gates binary says what it was made of when asked, as the real one does.
const CARGO: &str = r#"#!/usr/bin/env bash
set -eu
target=target
program=""
[[ "$1" == build ]] || { echo "cargo stand-in: no such call: $*" >&2; exit 9; }
while (($#)); do
    case "$1" in
        --target-dir) target="$2" ;;
        --bin) program="$2" ;;
        -p) program="${program:-$2}" ;;
    esac
    shift
done
echo "build $program" >>"$CARGO_LOG"
made="$target/release/$program"
mkdir -p "$(dirname "$made")"
if [[ "$program" == wz-verify ]]; then
    printf '#!/bin/sh\n[ "$1" != sources ] || { echo %s; exit; }\n' "$WZ_VERIFY_SOURCES" >"$made"
else
    printf '#!/bin/sh\necho a program\n' >"$made"
fi
printf 'echo "%s $* store=$WZ_ORACLE_STORE codec-gen=$WZ_CODEC_GEN" >>"$RUN_LOG"\n' "$program" >>"$made"
chmod 0755 "$made"
"#;

/// The programs of the xtask workspace, each the product of the action of its name.
const PROGRAMS: [&str; 2] = ["codec-gen", "xtask"];
const ALL_BUILT: [&str; 3] = ["build sce-codegen", "build codec-gen", "build xtask"];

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
        for file in SOURCES {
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

    /// Where a program of the xtask workspace is laid.
    fn product(&self, program: &str) -> PathBuf {
        self.root().join("products").join(program)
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
            .env("RUN_LOG", self.host().join("run.log"))
            .env("WZ_VERIFY_STORE", self.host().join("gates"))
            .env("WZ_ORACLE_STORE", self.store())
            .env("RUNCI_LOG_DIR", self.host().join("logs"))
            .env_remove("WZ_ARTIFACT_ROOT")
            .env_remove("WZ_SCE_ORACLE_REQUIRE")
            .env_remove("WZ_CODEC_GEN")
            .env_remove("WZ_TOOL_BUILD")
            .env_remove("WZ_VERIFY_AS_OF")
            .env_remove("WZ_VERIFY_ASK_IN")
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

    /// Make `program` of the xtask workspace as the action of its name does.
    fn make(&self, program: &str) -> Output {
        let at = format!("products/{program}");
        self.run(
            Some(program),
            "scripts/build-xtask.sh",
            &[program, "--product", &at],
        )
    }

    fn make_all(&self) {
        passed(&self.make_sce_codegen());
        for program in PROGRAMS {
            passed(&self.make(program));
        }
        assert_eq!(self.cargo_calls(), ALL_BUILT);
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
        self.take("cargo.log")
    }

    /// The runs of `program` since the runs were last asked for. A maker runs what it made too, for the
    /// version it reports.
    fn runs(&self, program: &str) -> Vec<String> {
        let mut runs = self.take("run.log");
        runs.retain(|run| run.split(' ').next() == Some(program));
        runs
    }

    fn take(&self, log: &str) -> Vec<String> {
        let log = self.host().join(log);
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

/// The action's regeneration runs the laid programs, compiles nothing, and leaves the products and the
/// machine's store as they were.
#[test]
fn a_regeneration_runs_the_laid_programs_and_builds_none() {
    let checkout = Checkout::new();
    checkout.make_all();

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
    assert_eq!(checkout.cargo_calls(), [""; 0]);
    let codec_gen = laid
        .iter()
        .map(|(path, _)| path)
        .find(|path| path.is_file() && path.ends_with("codec-gen"))
        .expect("the codec generator");
    assert!(codec_gen.starts_with(checkout.product("codec-gen")));
    assert_eq!(
        checkout.runs("xtask"),
        [format!(
            "xtask regen store={} codec-gen={}",
            checkout.sce_product().display(),
            codec_gen.display()
        )]
    );
    assert_eq!(tree(&products), laid, "a reader wrote into a laid product");
    assert!(
        !checkout.store().exists(),
        "an action wrote the machine's store"
    );
}

/// The action holds the memory of a generation alone, so with any program missing, or made of what the
/// tree no longer holds, it stops before any compile.
#[test]
fn the_action_refuses_where_a_program_of_this_tree_is_not_laid() {
    let none_laid = "holds no build of this tree's pin";
    let checkout = Checkout::new();
    let regenerate = || checkout.regenerate(Some("regen-codegen"));
    refused(&regenerate(), none_laid);
    checkout.make_all();
    passed(&regenerate());

    std::fs::remove_dir_all(checkout.sce_product()).expect("take the product away");
    refused(&regenerate(), none_laid);
    passed(&checkout.make_sce_codegen());
    // The checkout keeps the program of its own build, which is no product.
    for program in PROGRAMS {
        std::fs::remove_dir_all(checkout.product(program)).expect("take the product away");
        refused(&regenerate(), &format!("products/{program} {none_laid}"));
        passed(&checkout.make(program));
    }
    passed(&regenerate());
    checkout.cargo_calls();

    // A crate the xtask links, which the codec generator is not kept by.
    let linked = checkout
        .root()
        .join("crates/wz-switchboard-codegen/src/lib.rs");
    std::fs::write(&linked, b"another source\n").expect("edit");
    refused(&regenerate(), &format!("products/xtask {none_laid}"));
    passed(&checkout.make("xtask"));
    passed(&regenerate());
    checkout.cargo_calls();

    std::fs::write(checkout.sce().join("README"), b"another revision\n").expect("edit");
    checkout.commit_sce();
    refused(&regenerate(), none_laid);
    assert_eq!(checkout.cargo_calls(), [""; 0]);
}

/// Outside the action a checkout with no product builds each program once and keeps it in the
/// machine's store, which the next regeneration takes.
#[test]
fn a_regeneration_by_hand_builds_what_is_not_laid_and_keeps_it() {
    let checkout = Checkout::new();
    passed(&checkout.regenerate(None));
    assert_eq!(checkout.cargo_calls(), ALL_BUILT);
    let first = checkout.runs("xtask");
    let in_store = format!("codec-gen={}/", checkout.store().display());
    assert!(
        first.len() == 1 && first[0].contains(&in_store),
        "{first:?}"
    );

    passed(&checkout.regenerate(None));
    assert_eq!(checkout.cargo_calls(), [""; 0]);
    assert_eq!(checkout.runs("xtask"), first);
    assert!(!checkout.root().join("products").exists());
}

/// A gate asked inside an action, as the filing of a round asks one, is judged by the laid binary; where
/// none is laid it is not judged, and nothing is compiled.
#[test]
fn a_gate_asked_in_an_action_runs_the_laid_binary_and_builds_none() {
    let checkout = Checkout::new();
    let ask = || checkout.run(Some("file-round"), "scripts/wz-verify.sh", &["a_gate"]);
    let unasked = ask();
    assert_eq!(unasked.status.code(), Some(2), "{}", said(&unasked));
    assert!(
        said(&unasked).contains("`a_gate` was not asked"),
        "{}",
        said(&unasked)
    );
    assert_eq!(checkout.cargo_calls(), [""; 0]);

    passed(&checkout.run(
        Some("wz-verify"),
        "scripts/wz-verify.sh",
        &["--product", "products/wz-verify"],
    ));
    assert_eq!(checkout.cargo_calls(), ["build wz-verify"]);
    passed(&ask());
    assert_eq!(checkout.cargo_calls(), [""; 0]);
    let runs = checkout.runs("wz-verify");
    assert!(runs.len() == 1 && runs[0].contains(" a_gate "), "{runs:?}");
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
    refused(&checkout.make("codec-gen"), no_product);
    assert_eq!(checkout.cargo_calls(), [""; 0]);
    // The xtask is made of no source of the submodule's.
    passed(&checkout.make("xtask"));
}
