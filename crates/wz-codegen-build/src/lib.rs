// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Shared build-script helper for watching-zenoh SCE codegen.
//!
//! R311in — one source for the two things every codegen build script
//! does: locate the vendored `sce-codegen` binary, and post-process its
//! emit so the generated file can be `include!`'d into a module scope.
//!
//! Three emit kinds:
//! - [`Codegen::emit_statechart`] — `sce:kind="statechart"` →
//!   `$OUT_DIR/{stem}_sm.rs`; strips the file-head `#![...]` inner
//!   attributes / `//!` inner doc comments (illegal mid-module; the
//!   consuming `pub mod` restores the lint allows as outer attributes).
//! - [`Codegen::emit_buffer_pool`] — `sce:kind="buffer-pool"` →
//!   `$OUT_DIR/{stem}.rs` (note: NOT `_sm.rs`); strips the inner
//!   attributes AND the trailing `#[cfg(test)] mod generated_tests`
//!   block (it constructs the pool inline — a multi-MiB stack allocation
//!   at large dims — and exercises SCE's §5.E DMA-pool API the wz
//!   dispatcher does not use; SCE's own CI covers those tests).
//! - [`Codegen::emit_algorithm`] — `sce:kind="algorithm"` →
//!   `$OUT_DIR/{stem}.rs`, the document's `name=` being its stem; strips
//!   the inner attributes. The output is one free function named by the
//!   document, so the consuming module re-exports it under the name its
//!   callers use.
//!
//! The strip transforms are byte-identical to the per-build-script logic
//! they replace, so regenerated emits are unchanged.

#[cfg(test)]
use wz_test_panics as _;

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

mod codec_set;
mod data;
mod fixture;
mod legs;
mod network;
mod oracle_store;
mod pico_oracle;
mod plugin_version;
mod scratch;
pub mod spawn;
mod zenohd_oracle;

pub use codec_set::CodecBuild;
pub use data::{data, data_dir, data_in, DataKind};
pub use fixture::{
    ensure_fixture, ensure_fixture_with, try_ensure_fixture, try_ensure_fixture_with,
    FIXTURES_PROGRAM,
};
pub use legs::{run_legs, Leg, LegOut};
pub use network::{
    enter_network, enter_network_on_a_clock, output_relaying_waits, NetworkRun, BASE_NETWORK,
    NETWORK_PROGRAM, NET_FIXTURE_ENV,
};

/// The name libtest knows test function `$test` of the calling file by, for a test binary that
/// runs one of its own tests again as a child (`<exe> --exact <name>`).
///
/// That name is the function's path below the crate root, so it moves when the file moves: a file
/// that is one of a merged executable is the module `files::<file>`, and the merge of the test
/// files made every bare name a child was started with match nothing. The child ran 0 tests,
/// exited 0, and a caller that counted `1 passed` failed (Layer Z, the namespaced zscout legs); one
/// that did not count would have been green over nothing. Spelling the name from the function and
/// `module_path!()` here keeps it right wherever the file goes, and naming the function makes a
/// rename a compile error instead of a child that runs nothing.
#[macro_export]
macro_rules! libtest_name {
    ($test:ident) => {{
        let _: fn() = $test;
        $crate::libtest_path(::core::module_path!(), ::core::stringify!($test))
    }};
}

/// [`libtest_name!`]'s rule: `module` (a `module_path!()`) less its first segment, the crate,
/// then `test`. A test at the crate root has no module below it, and its name is itself.
pub fn libtest_path(module: &str, test: &str) -> String {
    match module.split_once("::") {
        Some((_, below_root)) => format!("{below_root}::{test}"),
        None => test.to_string(),
    }
}
pub use oracle_store::{
    oracle_store_root, oracle_store_root_in, sce_codegen_store_entry, toolchain_channel,
    ORACLE_STORE_ENV, SCE_CODEGEN_RECIPE,
};
pub use pico_oracle::{
    assert_oracle_provenance, assert_zenoh_pico_oracle_fresh, mbedtls_prefix,
    zenoh_pico_build_root, ZENOH_PICO_FIXTURE,
};
pub use plugin_version::{emit_plugin_long_version, PLUGIN_LONG_VERSION_ENV};
pub use scratch::ScratchDir;
pub use spawn::{judge, SceCodegen, SceResources, SpawnRefusal, SCE_CODEGEN_FIXTURE};
pub use zenohd_oracle::{
    assert_zenohd_at_pin, zenohd_binary, zenohd_pin_in, zenohd_pin_verdict, zenohd_version_in,
    ZenohdPinVerdict, ZENOHD_BIN_ENV, ZENOHD_BUILD_SCRIPT, ZENOHD_FIXTURE,
};

/// The variable that moves every product of this checkout out of it -- the
/// Rust reading of the rule `scripts/lib/artifact-root.sh` states (and
/// `scripts/lib/artifact_root.py` reads for Python). Unset or empty: a product
/// of the tree path `<rel>` is at `<checkout>/<rel>`. Set: it is at
/// `$WZ_ARTIFACT_ROOT/<rel>`, the layout mirroring the tree.
pub const ARTIFACT_ROOT_ENV: &str = "WZ_ARTIFACT_ROOT";

/// `path` with `.` and `..` folded away lexically. Symlinks are NOT resolved:
/// a checkout may hold `target` as a link to a machine cache, and that
/// path is still a product path of the checkout, to be mirrored.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(c);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// The checkout this crate was compiled from (`crates/wz-codegen-build/../..`).
pub fn checkout_root() -> PathBuf {
    lexical(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

/// The checkout `here` is in, at any depth: what a program that serves every checkout works on.
pub fn checkout_above(here: &Path) -> Option<PathBuf> {
    here.ancestors()
        .find(|at| at.join("xtask/Cargo.toml").is_file())
        .map(Path::to_path_buf)
}

/// The checkout that holds `sce_workspace` as its `vendor/sce`, which a program of the xtask is not
/// compiled from: one build of it serves every checkout. A workspace that lies elsewhere is judged by
/// the checkout this crate was compiled from.
fn checkout_of(sce_workspace: &Path) -> PathBuf {
    let workspace = lexical(sce_workspace);
    if workspace.is_absolute() && workspace.ends_with("vendor/sce") {
        lexical(&workspace.join("../.."))
    } else {
        checkout_root()
    }
}

/// [`artifact_dir`] with its inputs explicit: `root` is the variable's value
/// (`None` or empty = unset), `checkout` the checkout. A `path` outside the
/// checkout is returned unchanged -- it is not the checkout's to relocate.
pub fn artifact_dir_in(root: Option<&OsStr>, checkout: &Path, path: &Path) -> PathBuf {
    let path = lexical(path);
    let Some(root) = root.filter(|r| !r.is_empty()) else {
        return path;
    };
    let checkout = lexical(checkout);
    // Either spelling of the checkout: the one cargo handed this crate and
    // the one a caller reached through `canonicalize`.
    let mut bases = vec![checkout.clone()];
    if let Ok(physical) = checkout.canonicalize() {
        bases.push(physical);
    }
    for base in &bases {
        if let Ok(rel) = path.strip_prefix(base) {
            return lexical(&Path::new(root).join(rel));
        }
    }
    path
}

/// Where the product of the checkout path `path` (absolute) lives under the
/// rule [`ARTIFACT_ROOT_ENV`] states, read from this process's environment.
/// A build script that calls this through [`SceCodegen::locate`] is told to
/// rerun when the variable changes.
pub fn artifact_dir(path: &Path) -> PathBuf {
    artifact_dir_in(
        std::env::var_os(ARTIFACT_ROOT_ENV).as_deref(),
        &checkout_root(),
        path,
    )
}

/// The product location of the tree path `rel` (relative to the checkout).
pub fn artifact(rel: impl AsRef<Path>) -> PathBuf {
    artifact_dir(&checkout_root().join(rel))
}

/// Locate the vendored `sce-codegen` binary of `sce_workspace`, accounting for
/// the host executable suffix (`std::env::consts::EXE_SUFFIX` = `.exe` on
/// Windows, empty on Unix): the machine's oracle store's build of the
/// workspace's source state when it holds one, else
/// `<sce_workspace>/target/release/sce-codegen[.exe]` ([`sce_codegen_build`]).
/// Panics with the `build-sce.sh` directive if absent.
///
/// R311y20 — the SINGLE source of the sce-codegen binary path for EVERY wz
/// build script. The statechart [`Codegen::from_manifest`] AND the switchboard
/// `--emit-ast` build scripts (`wz-ap-demo-app`, `wz-switchboard-example`,
/// `deploy/mcu-noheap-probe`) all route through here, so the `EXE_SUFFIX` rule
/// — and any future path/lookup change — lives in one place rather than five
/// hand-copied blocks (R311y17 fixed only this crate's copy; the other three
/// still hardcoded the suffix-less path and would panic on Windows). Callers
/// emit their own `cargo:rerun-if-changed` on the returned path.
///
/// Crate-private: a caller that holds the binary's path can spawn it past the
/// door that names its resources, so the public entry is [`SceCodegen`].
pub(crate) fn locate_sce_codegen(sce_workspace: &Path) -> PathBuf {
    let build = sce_codegen_build(sce_workspace);
    if !build.binary.exists() {
        panic!(
            "sce-codegen binary not found at {}\n\
             run `scripts/build-sce.sh` from the wz workspace root to build it \
             (vendor pin: see vendor/sce HEAD).",
            build.binary.display()
        );
    }
    assert_sce_codegen_provenance(sce_workspace, &build);
    build.binary
}

/// Where the vendored `sce-codegen` a consumer of `sce_workspace` runs is,
/// built or not.
pub(crate) fn sce_codegen_binary(sce_workspace: &Path) -> PathBuf {
    sce_codegen_build(sce_workspace).binary
}

/// The name of the provenance stamp beside every built `sce-codegen`, in the
/// checkout and in the store alike.
const SCE_CODEGEN_STAMP_NAME: &str = ".sce-codegen.pin";

/// A built `sce-codegen`, wherever it is, and the provenance stamp beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceCodegenBuild {
    /// The binary, built or not.
    pub binary: PathBuf,
    /// Its provenance stamp, which `scripts/build-sce.sh` writes after a
    /// successful build.
    pub stamp: PathBuf,
}

impl SceCodegenBuild {
    /// The build `dir` holds or would hold: `sce-codegen[.exe]` and its stamp.
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            binary: dir.join(format!("sce-codegen{}", std::env::consts::EXE_SUFFIX)),
            stamp: dir.join(SCE_CODEGEN_STAMP_NAME),
        }
    }

    /// What this build was built from, relative to the `vendor/sce` state
    /// `sce_workspace` holds now (see [`sce_codegen_provenance`]).
    pub fn provenance(&self, sce_workspace: &Path) -> Provenance {
        let Some(want) = vendored_source_token(sce_workspace) else {
            return Provenance::Unverifiable;
        };
        let have = read_stamp(&self.stamp);
        if have.as_deref() == Some(want.as_str()) {
            Provenance::Matches
        } else {
            Provenance::Mismatch { have, want }
        }
    }

    /// The binary is there and its stamp names `want`. The store's publisher
    /// renames the stamp into place after the binary, so an entry it left
    /// half-written fails this.
    fn holds(&self, want: &str) -> bool {
        self.binary.is_file() && read_stamp(&self.stamp).as_deref() == Some(want)
    }
}

/// The build in the checkout: where `scripts/build-sce.sh`'s cargo puts it, at
/// the place [`artifact_dir_in`] gives the products of the checkout's workspace.
fn checkout_build(sce_workspace: &Path) -> SceCodegenBuild {
    let artifacts = artifact_dir_in(
        std::env::var_os(ARTIFACT_ROOT_ENV).as_deref(),
        &checkout_of(sce_workspace),
        sce_workspace,
    );
    SceCodegenBuild::in_dir(&artifacts.join("target/release"))
}

/// Which `sce-codegen` a consumer of `sce_workspace` runs, with the store and
/// the checkout whose recipe and toolchain name its entry explicit: the store's
/// entry for the workspace's source state when it holds a build of that state,
/// else the checkout's build. The shell door decides the same way
/// (`sce_codegen_binary` in `scripts/lib/sce-codegen-oracle.sh`).
pub fn sce_codegen_build_in(
    store: Option<&Path>,
    checkout: &Path,
    sce_workspace: &Path,
) -> SceCodegenBuild {
    store
        .and_then(|store| sce_codegen_store_entry(store, checkout, sce_workspace))
        .map(|entry| SceCodegenBuild::in_dir(&entry))
        .filter(|stored| {
            vendored_source_token(sce_workspace).is_some_and(|want| stored.holds(&want))
        })
        .unwrap_or_else(|| checkout_build(sce_workspace))
}

/// [`sce_codegen_build_in`] for this process's oracle store and the checkout
/// that holds `sce_workspace`: the build every consumer here runs.
pub fn sce_codegen_build(sce_workspace: &Path) -> SceCodegenBuild {
    sce_codegen_build_in(
        oracle_store_root().as_deref(),
        &checkout_of(sce_workspace),
        sce_workspace,
    )
}

/// Path of the provenance stamp `scripts/build-sce.sh` writes beside the
/// binary it builds in the checkout. Named here rather than inlined because
/// several callers read it; what a consumer grades is the stamp of the build it
/// runs ([`sce_codegen_build`]).
pub fn sce_codegen_stamp(sce_workspace: &Path) -> PathBuf {
    checkout_build(sce_workspace).stamp
}

/// The one stamp filename every foreign-oracle output root under this tree's
/// `target/` carries — the Rust reading of `WZ_ORACLE_STAMP_NAME` in
/// `scripts/lib/vendored-oracle.sh`.
///
/// `vendor/sce` is deliberately not one of them: its output lives outside
/// `target/` and keeps the older [`sce_codegen_stamp`] name, because renaming
/// it would invalidate every stamp already written for no gain.
pub const ORACLE_STAMP_NAME: &str = ".wz-oracle.pin";

/// Where the provenance stamp for a foreign-oracle output root lives.
pub fn oracle_stamp(root: &Path) -> PathBuf {
    root.join(ORACLE_STAMP_NAME)
}

/// R2326 (unregistered open-debt item 10) — what an oracle output root's stamp
/// says, relative to what this tree's source state produces.
///
/// Distinct from [`Provenance`], which folds "unstamped" into `Mismatch`
/// because for `sce-codegen` those really are one answer: every binary that
/// script produces has been stamped since R1994, so an unstamped one predates
/// the gate and is exactly what it exists to catch, and `sce_codegen_ensure`
/// repairs it before any consumer sees it.
///
/// The zenoh-pico and Mbed TLS oracles are in the opposite position. Their
/// roots are untracked build output that no host has ever stamped before this
/// round, there is no cheap `ensure` that rebuilds them (a cmake build of the
/// pico example set, and a release-tarball install), and they are resolved by
/// dozens of integration fixtures. Folding unstamped into stale there would
/// red every pico lane on every developer machine at once for a question the
/// tree could not yet answer — so it is its own verdict, refused where the
/// oracle is declared REQUIRED and reported as a warning elsewhere, while a
/// MISMATCHING stamp is refused unconditionally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StampVerdict {
    /// The root provably came from the source state this tree carries.
    Match,
    /// It carries a stamp naming a different source state.
    Stale {
        /// The token the root carries.
        have: String,
        /// The token this tree's source state produces.
        want: String,
    },
    /// The root carries no stamp: its origin is UNKNOWN, which is neither a
    /// match nor a proven mismatch.
    Unstamped {
        /// The token this tree's source state produces.
        want: String,
    },
    /// The wanted token cannot be computed here — no checkout, no git.
    /// A verdict that cannot be computed must not be invented in either
    /// direction.
    Unverifiable,
}

/// Grade one oracle output root against a source token.
///
/// `want` is `None` when the caller could not establish the source state,
/// which is [`StampVerdict::Unverifiable`] and not a failure by itself.
pub fn oracle_stamp_verdict(root: &Path, want: Option<&str>) -> StampVerdict {
    let Some(want) = want else {
        return StampVerdict::Unverifiable;
    };
    match read_stamp(&oracle_stamp(root)) {
        None => StampVerdict::Unstamped {
            want: want.to_owned(),
        },
        Some(have) if have == want => StampVerdict::Match,
        Some(have) => StampVerdict::Stale {
            have,
            want: want.to_owned(),
        },
    }
}

/// First non-empty line of a stamp file, or `None` when it is absent, empty or
/// unreadable — all of which mean the same thing: no record.
fn read_stamp(stamp: &Path) -> Option<String> {
    std::fs::read_to_string(stamp)
        .ok()
        .and_then(|s| s.lines().next().map(str::to_owned))
        .filter(|s| !s.is_empty())
}

/// What the built `sce-codegen` was built from, relative to what this tree
/// pins. Returned rather than asserted so each caller can apply its own
/// policy: a build script panics, a test that cannot rebuild refuses, and a
/// first-clone ergonomics path may skip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Provenance {
    /// The binary provably came from the pinned `vendor/sce` state.
    Matches,
    /// It came from something else — or carries no stamp at all, which is the
    /// same answer: its origin is not established.
    Mismatch {
        /// The token the binary carries, or `None` when it is unstamped.
        have: Option<String>,
        /// The token this tree's `vendor/sce` state produces.
        want: String,
    },
    /// git cannot answer here — a checkout with no `.git`, or no git on PATH.
    /// Not a failure by itself: a verdict that cannot be computed must not be
    /// invented in either direction.
    Unverifiable,
}

impl Provenance {
    /// The operator-facing account of a non-`Matches` verdict, worded once so
    /// every caller says the same thing and names the same remedy.
    pub fn explain(&self) -> String {
        match self {
            Self::Matches => "sce-codegen is the pinned build".to_owned(),
            Self::Unverifiable => {
                "sce-codegen provenance UNVERIFIABLE (no readable vendor/sce git checkout)"
                    .to_owned()
            }
            Self::Mismatch { have, want } => format!(
                "sce-codegen was built from a different vendor/sce state.\n\
                 \x20 built from: {}\n\
                 \x20 tree pins:  {want}\n\
                 run `scripts/build-sce.sh` from the wz workspace root.",
                have.as_deref()
                    .unwrap_or("<unstamped: predates the provenance gate>")
            ),
        }
    }
}

/// Grade the `sce-codegen` a consumer runs ([`sce_codegen_build`]: the oracle
/// store's or the checkout's) against the `vendor/sce` state this tree carries.
///
/// EXISTENCE IS NOT THE QUESTION. The binary is an untracked build product, so
/// it survives a pin bump, a branch switch and a rebase without changing, and
/// nothing about a stale one looks stale: it emits confidently from the
/// templates it was compiled against. MEASURED 2026-08-22 — a build host's
/// older binary met the templates of pin `6399fad49c` and reported
/// `unknown filter: filter host_invoker is unknown`, naming a template, a
/// filter and a line number, none of which was the defect. The sibling class is
/// R311y774/R311y776, where a feature was tested against a demo binary
/// predating it and the resulting red was attributed to a defect that did not
/// exist.
///
/// The token is recomputed with git alone so it is byte-identical to the shell
/// library's — see `scripts/lib/sce-codegen-oracle.sh` for the format and for
/// why the digest is a `git hash-object` rather than an md5.
pub fn sce_codegen_provenance(sce_workspace: &Path) -> Provenance {
    sce_codegen_build(sce_workspace).provenance(sce_workspace)
}

/// Refuse an `sce-codegen` that was built from a different `vendor/sce` state
/// than the one this tree carries.
///
/// EXISTENCE IS NOT THE QUESTION. The binary is an untracked build product, so
/// it survives a pin bump, a branch switch and a rebase without changing, and
/// nothing about a stale one looks stale: it emits confidently from the
/// templates it was compiled against. MEASURED 2026-08-22 — a build host's
/// older binary met the templates of pin `6399fad49c` and reported
/// `unknown filter: filter host_invoker is unknown`, naming a template, a
/// filter and a line number, none of which was the defect. The sibling class is
/// R311y774/R311y776, where a feature was tested against a demo binary
/// predating it and the resulting red was attributed to a defect that did not
/// exist.
///
/// This is the REFUSAL half of the gate, deliberately: it does not rebuild. A
/// build script that builds its own toolchain hides the cost inside an
/// unrelated `cargo build` and can recurse. The repair half lives in
/// `sce_codegen_ensure` (scripts/lib/sce-codegen-oracle.sh), which every wz
/// gate calls before reaching this path; what is left here is the last line of
/// defence for anything that arrives another way.
///
/// UNVERIFIABLE IS NOT A FAILURE by default: a checkout with no `.git` (a
/// source tarball) or a box with no `git` cannot be graded, so this warns and
/// proceeds rather than inventing a verdict. Set `WZ_SCE_ORACLE_REQUIRE=1` —
/// hosted CI does — to make that case a hard failure, where the submodule and
/// the toolchain are always present and their absence means a broken runner.
fn assert_sce_codegen_provenance(sce_workspace: &Path, build: &SceCodegenBuild) {
    // Emitted before the verdict, not after: a rebuild of sce-codegen rewrites
    // the stamp, and this is what makes cargo re-run the build script — and so
    // re-ask the question — instead of replaying a cached emit from the binary
    // that has just been replaced.
    println!("cargo:rerun-if-changed={}", build.stamp.display());

    match build.provenance(sce_workspace) {
        Provenance::Matches => {}
        Provenance::Unverifiable => {
            let msg = Provenance::Unverifiable.explain();
            assert!(
                std::env::var("WZ_SCE_ORACLE_REQUIRE").as_deref() != Ok("1"),
                "{msg} — WZ_SCE_ORACLE_REQUIRE=1 forbids proceeding"
            );
            println!("cargo:warning={msg}");
        }
        mismatch => panic!("{}", mismatch.explain()),
    }
}

/// The `<rev>-<digest>` token identifying the source state a build from a
/// vendored git checkout would consume. `None` when git cannot answer.
///
/// Byte-for-byte the shell library's construction (`vendored_oracle_git_token`
/// in `scripts/lib/vendored-oracle.sh`): `git status --porcelain` sorted
/// bytewise (what `LC_ALL=C sort` does), then `git diff HEAD` appended raw, the
/// pair fed to `git hash-object --stdin`. The two streams are both needed — a
/// status listing cannot see an edit that leaves the path list unchanged, and a
/// diff cannot see a new untracked source file.
///
/// `target/` is excluded from both, for the reason spelled out in the shell
/// library: a checkout's `target/` holds build output and, for an oracle whose
/// stamp lands inside the checkout, counting it would make the record change
/// the thing it records so no stamp could ever match.
///
/// R2326 generalised this from `sce_source_token`: `vendor/zenoh-pico` needs
/// the identical string, and it is already one of exactly two implementations
/// (this one and the shell's) by necessity rather than accident — the two
/// languages must agree, so neither can be derived from the other. A third for
/// a second submodule would be the open-debt item 47 shape.
pub fn vendored_source_token(checkout: &Path) -> Option<String> {
    if !checkout.join(".git").exists() {
        return None;
    }

    let rev_out = git_stdout(checkout, &["rev-parse", "HEAD"])?;
    let rev = String::from_utf8(rev_out).ok()?.trim().to_owned();
    if rev.is_empty() {
        return None;
    }

    let status = git_stdout(
        checkout,
        &["status", "--porcelain", "--", ".", ":(exclude)target"],
    )?;
    let mut lines: Vec<&[u8]> = status
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .collect();
    lines.sort_unstable();

    let mut input: Vec<u8> = Vec::new();
    for line in lines {
        input.extend_from_slice(line);
        input.push(b'\n');
    }
    input.extend_from_slice(&git_stdout(
        checkout,
        &["diff", "HEAD", "--", ".", ":(exclude)target"],
    )?);

    let digest = git_hash_object(checkout, &input)?;
    Some(format!("{rev}-{digest}"))
}

/// `<checkout token>-<recipe digest>` — what an oracle built by a PATCHING
/// provisioner was made from. `None` when either half cannot be computed.
///
/// Byte-for-byte `vendored_oracle_recipe_token` in
/// `scripts/lib/vendored-oracle.sh`: the checkout token from
/// [`vendored_source_token`], then `git hash-object --stdin` over the recipe
/// files' bytes concatenated in the order given.
///
/// R2326 — why the recipe is in the token at all, which is not obvious and was
/// paid for. `scripts/build-zenoh-pico-cli.sh` PATCHES four vendored examples
/// in place, builds, and reverts them in an `EXIT` trap, so the checkout's
/// state during the build is not its state before or after. A token folding
/// those patches in can never be matched afterwards (measured: a correct,
/// fresh oracle read STALE); a token ignoring the recipe entirely would let an
/// EDITED patch produce different binaries under an unchanged token, which is
/// the very class this whole mechanism exists for. So the source state of such
/// an oracle is the checkout AS COMMITTED plus the recipe that transforms it,
/// and both halves are here.
pub fn vendored_recipe_token(checkout: &Path, recipes: &[PathBuf]) -> Option<String> {
    let base = vendored_source_token(checkout)?;
    if recipes.is_empty() {
        return None;
    }
    let mut bytes: Vec<u8> = Vec::new();
    for recipe in recipes {
        bytes.extend_from_slice(&std::fs::read(recipe).ok()?);
    }
    let digest = git_hash_object(checkout, &bytes)?;
    Some(format!("{base}-{digest}"))
}

/// Run `git <args>` in `dir`, returning stdout on success. `None` on any
/// failure — a missing git, a non-repository, a non-zero exit — because every
/// one of them means the same thing here: the question cannot be answered.
fn git_stdout(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn git_hash_object(dir: &Path, input: &[u8]) -> Option<String> {
    use std::io::Write;

    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["hash-object", "--stdin"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(input).ok()?;
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    let digest = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (!digest.is_empty()).then_some(digest)
}

/// A located `sce-codegen` binary + its SCE workspace root, ready to
/// drive one or more emits into `$OUT_DIR`.
pub struct Codegen {
    codegen: SceCodegen,
}

impl Codegen {
    /// Locate the vendored `sce-codegen` from a crate's manifest dir
    /// (`<manifest>/../../vendor/sce`), as [`Self::at_sce_workspace`] does from the
    /// workspace. The manifest dir must exist for the path to resolve.
    pub fn from_manifest(manifest_dir: &Path) -> Self {
        Self::at_sce_workspace(&manifest_dir.join("../../vendor/sce"))
    }

    /// Locate the `sce-codegen` of the SCE workspace `sce_workspace`, panicking with
    /// the `build-sce.sh` directive if the binary is missing. Emits the binary's
    /// `rerun-if-changed` so a vendor/sce pin bump + rebuild re-triggers codegen even
    /// when the crate sources are unchanged.
    ///
    /// A caller that generates for a crate it does not read names the workspace itself:
    /// a tree that holds only what the generation reads (the landing's derivation of
    /// `out/**`) has no directory of that crate to resolve a path through.
    pub fn at_sce_workspace(sce_workspace: &Path) -> Self {
        let sce_workspace = sce_workspace.canonicalize().unwrap_or_else(|e| {
            panic!(
                "the SCE workspace {} cannot be resolved: {e}",
                sce_workspace.display()
            )
        });

        let codegen = SceCodegen::locate(&sce_workspace);
        println!("cargo:rerun-if-changed={}", codegen.binary().display());

        Self { codegen }
    }

    /// Codegen one `sce:kind="statechart"` document into
    /// `$OUT_DIR/{stem}_sm.rs`, stripping inner attributes / inner doc
    /// comments. `resource_dir` is the directory holding `{stem}.scxml`
    /// (plus any `<sce:import>` siblings sce-codegen resolves relatively).
    pub fn emit_statechart(&self, stem: &str, resource_dir: &Path, out_dir: &Path) {
        self.run_generate(stem, resource_dir, out_dir);
        let emit_path = out_dir.join(format!("{stem}_sm.rs"));
        let original = read(&emit_path);
        let stripped = strip_inner_attrs(original.lines());
        write(&emit_path, &stripped);
    }

    /// Codegen one `sce:kind="buffer-pool"` document into
    /// `$OUT_DIR/{stem}.rs`, stripping inner attributes AND the trailing
    /// `generated_tests` module (see the module docs for why).
    pub fn emit_buffer_pool(&self, stem: &str, resource_dir: &Path, out_dir: &Path) {
        self.run_generate(stem, resource_dir, out_dir);
        let emit_path = out_dir.join(format!("{stem}.rs"));
        let original = read(&emit_path);
        let lines: Vec<&str> = original.lines().collect();
        let end = cut_generated_tests(&lines);
        let stripped = strip_inner_attrs(lines[..end].iter().copied());
        write(&emit_path, &stripped);
    }

    /// Codegen one `sce:kind="algorithm"` document into `$OUT_DIR/{stem}.rs`,
    /// stripping inner attributes. The document's `name=` must be `stem`: the
    /// emit's file and its function are both named by it.
    pub fn emit_algorithm(&self, stem: &str, resource_dir: &Path, out_dir: &Path) {
        self.emit_unit(stem, resource_dir, out_dir);
    }

    /// Codegen the `sce:kind="algorithm"` documents `stems` of `resource_dir` as ONE set, with
    /// every document they import, as [`Self::emit_set`] writes a set.
    ///
    /// A set is what the generator reads the calls between documents from: an algorithm another
    /// document of the set calls is emitted without `#[inline]`, since its caller is in the same
    /// crate and the compiler inlines it or not by its own measure, and only the set's entry
    /// leaves keep the hint a caller in another crate needs. Emitted one by one, every leaf
    /// would carry it, and the hint on a leaf already inlined changes its caller's code (the
    /// keyexpr walk, +161 B in the pico library at SCE 7e81eea4a3c). The C11 lane emits the
    /// same documents as one set too (`scripts/c11-lane.sh`).
    pub fn emit_algorithm_set(&self, stems: &[&str], resource_dir: &Path, out_dir: &Path) {
        self.emit_set(stems, resource_dir, out_dir);
    }

    /// Codegen the documents `stems` of `resource_dir`, of any kinds, as ONE set, with every
    /// document they import (`sce-codegen generate --with-imports`), each into
    /// `$OUT_DIR/{stem}.rs` with its inner attributes stripped, and answer the names of the files
    /// written, so a directory that holds one set alone can drop what the set no longer makes.
    ///
    /// The generator writes into a directory of its own first, so every file it wrote, an
    /// imported document's included, is the listing of that directory and none is missed by
    /// the strip.
    pub fn emit_set(&self, stems: &[&str], resource_dir: &Path, out_dir: &Path) -> Vec<String> {
        let scratch = ScratchDir::new(&format!(
            "wz-codegen-set-{}",
            stems.first().copied().unwrap_or("empty")
        ));
        let staging = scratch.path();
        let documents: Vec<PathBuf> = stems
            .iter()
            .map(|stem| resource_dir.join(format!("{stem}.scxml")))
            .collect();
        let mut args: Vec<&OsStr> = vec![
            OsStr::new("generate"),
            OsStr::new("--language"),
            OsStr::new("rust"),
            OsStr::new("--no-std"),
            OsStr::new("--with-imports"),
            OsStr::new("--output-dir"),
            staging.as_os_str(),
        ];
        args.extend(documents.iter().map(|d| d.as_os_str()));
        if let Err(refusal) = self.codegen.run(args) {
            panic!("sce-codegen generate --with-imports for {stems:?}: {refusal}");
        }
        copy_stripped(staging, out_dir)
    }

    /// Codegen the instance of the generic `sce:kind="algorithm"` document `stem` of
    /// `resource_dir` at `type_args`, each `(parameter, type)` bound as the root's
    /// `--type-arg`, into `$OUT_DIR` with its inner attributes stripped.
    ///
    /// The generator names the unit by the generic and an encoding of its arguments (SCE ADR
    /// 0166, D6), so the file is read from the listing of a directory of its own, as
    /// [`Self::emit_algorithm_set`] reads a set's. One document per run: the generator refuses
    /// the flags on a set.
    pub fn emit_instance(
        &self,
        stem: &str,
        type_args: &[(&str, &str)],
        resource_dir: &Path,
        out_dir: &Path,
    ) {
        let scratch = ScratchDir::new(&format!("wz-codegen-instance-{stem}"));
        let staging = scratch.path();
        let document = resource_dir.join(format!("{stem}.scxml"));
        let flags = type_arg_flags(type_args);
        let mut args: Vec<&OsStr> = vec![
            OsStr::new("generate"),
            OsStr::new("--language"),
            OsStr::new("rust"),
            OsStr::new("--no-std"),
            OsStr::new("--output-dir"),
            staging.as_os_str(),
        ];
        args.extend(flags.iter().map(OsStr::new));
        args.push(document.as_os_str());
        if let Err(refusal) = self.codegen.run(args) {
            panic!("sce-codegen generate for {stem} at {type_args:?}: {refusal}");
        }
        copy_stripped(staging, out_dir);
    }

    /// Codegen one `sce:kind="event-schema"` document into `$OUT_DIR/{stem}.rs`, stripping
    /// inner attributes. An algorithm that takes or returns a `record:<alias>` names the
    /// schema's module as `super::{stem}`, so the consumer `include!`s the two as sibling
    /// modules and the schema is emitted beside the algorithm.
    pub fn emit_event_schema(&self, stem: &str, resource_dir: &Path, out_dir: &Path) {
        self.emit_unit(stem, resource_dir, out_dir);
    }

    /// Codegen one `sce:kind="enum"` document into `$OUT_DIR/{stem}.rs`, stripping inner
    /// attributes. An algorithm or a union that names an `enum:<alias>` names the enum's module
    /// as `super::{stem}`, as it does a schema's, so the enum is emitted beside it. That holds
    /// for an enum of SCE's standard library too (`sce:std/collection/put_outcome.scxml`, the
    /// answer of a map's put), whose `resource_dir` is that directory of the pinned checkout.
    pub fn emit_enum(&self, stem: &str, resource_dir: &Path, out_dir: &Path) {
        self.emit_unit(stem, resource_dir, out_dir);
    }

    /// Codegen one `sce:kind="union"` document into `$OUT_DIR/{stem}.rs`, stripping inner
    /// attributes. Named as `super::{stem}` by what takes or returns it, so emitted beside it.
    pub fn emit_union(&self, stem: &str, resource_dir: &Path, out_dir: &Path) {
        self.emit_unit(stem, resource_dir, out_dir);
    }

    /// Codegen one `sce:kind="codec"` document into `$OUT_DIR/{stem}.rs`, stripping inner
    /// attributes. A queue names its element's codec as `super::{stem}`, so the codec is emitted
    /// beside the queue.
    pub fn emit_codec(&self, stem: &str, resource_dir: &Path, out_dir: &Path) {
        self.emit_unit(stem, resource_dir, out_dir);
    }

    /// Codegen one `sce:kind="queue"` document into `$OUT_DIR/{stem}.rs`, stripping inner
    /// attributes: the queue type the selection table gives its contract, over its element codec.
    pub fn emit_queue(&self, stem: &str, resource_dir: &Path, out_dir: &Path) {
        self.emit_unit(stem, resource_dir, out_dir);
    }

    /// The emit of a unit that is one `{stem}.rs` and names its siblings as `super::<stem>`:
    /// an algorithm, an event schema, an enum or a union.
    fn emit_unit(&self, stem: &str, resource_dir: &Path, out_dir: &Path) {
        self.run_generate(stem, resource_dir, out_dir);
        strip_inner_attrs_file(&out_dir.join(format!("{stem}.rs")));
    }

    /// Allocator-free emit (`--no-std`): the buffer-pool / statechart
    /// templates use only `core::` types under this flag, so one emit
    /// serves both the std (AP) and heapless (MCU) runtimes.
    fn run_generate(&self, stem: &str, resource_dir: &Path, out_dir: &Path) {
        let scxml_path = resource_dir.join(format!("{stem}.scxml"));
        let args = [
            OsStr::new("generate"),
            OsStr::new("--language"),
            OsStr::new("rust"),
            OsStr::new("--no-std"),
            OsStr::new("--output-dir"),
            out_dir.as_os_str(),
            scxml_path.as_os_str(),
        ];
        if let Err(refusal) = self.codegen.run(args) {
            panic!("sce-codegen generate for {stem}: {refusal}");
        }
    }
}

/// Every `.rs` file the generator wrote into `staging`, its inner attributes stripped, copied
/// into `out_dir`, and the names of those files. The generator's side artifacts are left behind
/// (see the sourcemap note in xtask).
fn copy_stripped(staging: &Path, out_dir: &Path) -> Vec<String> {
    let written =
        std::fs::read_dir(staging).unwrap_or_else(|e| panic!("read {}: {e}", staging.display()));
    let mut names = Vec::new();
    for entry in written {
        let from = entry
            .unwrap_or_else(|e| panic!("read {}: {e}", staging.display()))
            .path();
        if from.extension().and_then(OsStr::to_str) != Some("rs") {
            continue;
        }
        strip_inner_attrs_file(&from);
        let name = from.file_name().expect("a generated file has a name");
        let to = out_dir.join(name);
        std::fs::copy(&from, &to)
            .unwrap_or_else(|e| panic!("copy {} to {}: {e}", from.display(), to.display()));
        names.push(name.to_string_lossy().into_owned());
    }
    names
}

/// The `--type-arg NAME=TYPE` flags that bind a root document's type parameters, one pair per
/// argument, in the order given.
fn type_arg_flags(type_args: &[(&str, &str)]) -> Vec<String> {
    type_args
        .iter()
        .flat_map(|(name, ty)| ["--type-arg".to_owned(), format!("{name}={ty}")])
        .collect()
}

/// Drop the trailing `#[cfg(test)] mod generated_tests { ... }` block —
/// returns the line index to truncate at (the block is the last in the
/// template, so this also drops everything after it). Cuts from the
/// leading `#[...]` attribute(s) above the `mod generated_tests` line.
fn cut_generated_tests(lines: &[&str]) -> usize {
    match lines
        .iter()
        .position(|l| l.trim_start().starts_with("mod generated_tests"))
    {
        Some(i) => {
            let mut start = i;
            while start > 0 && lines[start - 1].trim_start().starts_with("#[") {
                start -= 1;
            }
            start
        }
        None => lines.len(),
    }
}

/// Read a generated file, strip its file-head `#![...]` inner attributes +
/// `//!` inner doc comments (illegal once `include!`'d mid-module), and write
/// it back in place. R311y22e — the SINGLE shared strip for both the
/// statechart/pool emits in this crate AND the `xtask` switchboard `--emit-ast`
/// leg (the strip was duplicated in the xtask; the byte-faithfulness the
/// regen-diff gate relies on requires ONE strip predicate, not two that can
/// drift — the very shape R311y21 eliminated for the clock).
pub fn strip_inner_attrs_file(path: &Path) {
    let original = read(path);
    let stripped = strip_inner_attrs(original.lines());
    write(path, &stripped);
}

/// Strip file-head `#![...]` inner attributes and `//!` inner doc
/// comments — illegal once the emit is `include!`'d mid-module.
fn strip_inner_attrs<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    lines
        .filter(|line| {
            let t = line.trim_start();
            !t.starts_with("#![") && !t.starts_with("//!")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn write(path: &Path, contents: &str) {
    std::fs::write(path, contents).unwrap_or_else(|e| panic!("write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{checkout_above, checkout_of, checkout_root, copy_stripped, read, type_arg_flags};
    use super::{Codegen, Path};

    // Red when a program laid in another copy than the one that built it works on the copy it was
    // built in, or on the outer of two checkouts, one of which holds the other as a worktree.
    #[test]
    fn a_program_works_on_the_checkout_it_is_run_in() {
        let outer = tempfile::tempdir().expect("outer");
        let inner = outer.path().join("worktrees/one");
        assert_eq!(checkout_above(&inner), None);
        for at in [outer.path(), inner.as_path()] {
            std::fs::create_dir_all(at.join("xtask")).expect("create xtask");
            std::fs::create_dir_all(at.join("crates/a")).expect("create a crate");
            std::fs::write(at.join("xtask/Cargo.toml"), "").expect("write a manifest");
            assert_eq!(checkout_above(at).as_deref(), Some(at));
            assert_eq!(checkout_above(&at.join("crates/a")).as_deref(), Some(at));
        }
    }

    #[test]
    fn a_workspace_is_judged_by_the_checkout_that_holds_it() {
        let held = Path::new("/a/checkout/crates/one/../../vendor/sce");
        assert_eq!(checkout_of(held), Path::new("/a/checkout"));
        assert_eq!(checkout_of(Path::new("/elsewhere/sce")), checkout_root());
        assert_eq!(checkout_of(Path::new("vendor/sce")), checkout_root());
    }

    #[test]
    fn each_type_argument_binds_as_one_flag_in_the_order_given() {
        assert_eq!(
            type_arg_flags(&[("W", "uint16"), ("E", "string[32]")]),
            ["--type-arg", "W=uint16", "--type-arg", "E=string[32]"]
        );
    }

    #[test]
    fn no_type_argument_adds_no_flag() {
        assert!(type_arg_flags(&[]).is_empty());
    }

    /// A tree with the SCE workspace and no crate directory: the workspace resolves,
    /// and the locate goes on to the binary, which this tree lacks.
    #[test]
    #[should_panic(expected = "sce-codegen binary not found at")]
    fn a_workspace_named_directly_resolves_with_no_crate_directory() {
        let root = tempfile::tempdir().expect("root");
        let sce = root.path().join("vendor/sce");
        std::fs::create_dir_all(&sce).expect("create vendor/sce");
        let _ = Codegen::at_sce_workspace(&sce);
    }

    #[test]
    #[should_panic(expected = "the SCE workspace")]
    fn a_workspace_that_does_not_exist_is_refused_by_its_path() {
        let root = tempfile::tempdir().expect("root");
        let _ = Codegen::at_sce_workspace(&root.path().join("vendor/sce"));
    }

    #[test]
    fn a_set_copies_each_rust_file_stripped_and_names_it_alone() {
        let staging = tempfile::tempdir().expect("staging");
        let out = tempfile::tempdir().expect("out");
        std::fs::write(
            staging.path().join("a.rs"),
            "#![allow(dead_code)]\n//! head\npub struct A;",
        )
        .expect("write");
        std::fs::write(staging.path().join("sce_sourcemap.json"), "{}").expect("write");
        assert_eq!(copy_stripped(staging.path(), out.path()), ["a.rs"]);
        assert_eq!(read(&out.path().join("a.rs")), "pub struct A;");
        assert!(!out.path().join("sce_sourcemap.json").exists());
    }
}
