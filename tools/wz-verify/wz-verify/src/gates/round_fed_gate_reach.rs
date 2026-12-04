// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `round-fed-gate-reach`: a gate fed by what a round changes (the atomic store or the tracked
//! corpus) must run where the round happens, in the pre-push hook, or say in `DEFERRED` why not.
//!
//! The port of `scripts/lib/round_fed_gate_reach.py`, whose docstring states the seed rules,
//! the closure and why each deferral is measured. `DEFERRED` is that script's table, row for
//! row.
//!
//! Differences:
//! 1. The gate population is the corpus's `scripts/lib/*.py`, where the script globs the
//!    directory: an ignored file there (none is a `.py`) would be read by the script only.
//! 2. The tracked paths and directories (`git ls-files`) are the corpus's entries, which add a
//!    work tree's untracked files git does not ignore; a path that `git ls-files` would quote
//!    (a control character or, under `core.quotePath`, a non-ASCII byte) is matched unquoted.
//! 3. A missing `.githooks/pre-push` is a one-line refusal (exit 1) where the script dies with a
//!    traceback (exit 1); a file that is not UTF-8 is read with its bad bytes replaced where
//!    the script dies.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::ast::{Tree, C, K};
use wz_corpus::py::{is_alnum, strip, strip_chars};
use wz_corpus::pyparse::parse;
use wz_corpus::pyre::{self, escape, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Report};
use crate::text::py_str_list;

const LIB_REL: &str = "scripts/lib";
const HOOK_REL: &str = ".githooks/pre-push";
const STORE_PATH: &str = "docs/.atomic/workspace.atomic.json";
const LS_FILES: &str = "ls-files";

/// The call spellings that run another gate.
const SUBPROCESS_CALLS: &[&str] = &["run", "call", "check_call", "check_output", "Popen"];

/// Module, and why the fast local hook does not run it. Every row is printed on every run.
pub const DEFERRED: &[(&str, &str)] = &[
    (
        "debt_plane_census.py",
        concat!(
            "R311y919 -- its input is the open-debt register, which lives in the agent ",
            "memory outside this repository (item 454, the debt the script itself names), so ",
            "a clone without that memory cannot grade it, and its exit code 3 is the normal ",
            "state of a standing claim, which a hook would have to read as a pass. 3.9s in ",
            "its default mode. It is an instrument a repayment loop measures itself with, ",
            "run by hand before a debt is chosen; Layer C0 runs its --selftest.",
        ),
    ),
    (
        "zephyr_cargo_lines.py",
        concat!(
            "R3439 -- configures every Zephyr image of the board table and the stacks its ",
            "overlays document with `west build --cmake-only`: 75.96s for fourteen images, ",
            "and it needs the Zephyr SDK and workspace, which the hook's machines are not ",
            "given. It is the instrument of moving the images onto the one declaration and ",
            "its generated Kconfig, run around a change to the images' Kconfig or CMake with ",
            "--capture before and --compare after; the build that change is pushed with is ",
            "Layer Qzb's, which builds every row.",
        ),
    ),
    (
        "image_top_report.py",
        concat!(
            "R3951 -- its subject is one BUILT ELF named on the command line, and a push has ",
            "none: the hook builds no Zephyr image. It reaches the round only through its ",
            "import of `stack_frame_gate.py`, whose frame reader it runs over the ",
            "disassembly. It is an instrument, run by hand on the images of the tree before ",
            "a change and the tree after (`diff` or a join on the symbol name), and it ",
            "grades nothing, so a round that moves its subject loses no verdict by not ",
            "running it.",
        ),
    ),
    (
        "sce_autoroll.py",
        concat!(
            "R4167 -- an instrument that plans the next landing of the vendor/sce pin and ",
            "changes nothing. It is round-fed only because it names wz's compile lock file ",
            "and the submodule, which tell it which SCE packages wz builds; its subject is ",
            "SCE's history AFTER the pin, read in the SCE checkout, and a push carries no ",
            "plan to grade: a round that edits the lock file changes the answer to a ",
            "question nobody has asked yet, and the plan is asked again when a pin move ",
            "starts. Its refusals (a pin off the target's first-parent line) are about SCE's ",
            "history, not this tree. Cost is not the reason (unmeasured: a git log and ",
            "ls-tree over the landings after the pin, no build). Run by hand before a pin ",
            "move; hosted Layer C0 runs its --selftest, over a history it makes in a scratch ",
            "directory.",
        ),
    ),
    (
        "rocksdb_engine.py",
        concat!(
            "R2806 -- verifies a provisioned native Linux engine. Measured --verify at 2.79s ",
            "warm; an absent cache fails, while provisioning downloads checksum-pinned ",
            "source and builds C++ with system codec libraries (minutes cold). The normal ",
            "hook requires neither that Linux artifact nor its CMake/codec packages. The ",
            "rocksdb-engine composite action owns it: every use checks the digest, version ",
            "and five-codec flush/reopen probe before exporting the link path, even on a ",
            "cache hit.",
        ),
    ),
    (
        "round_descriptor.py",
        concat!(
            "R4392 -- its subject is a round descriptor (docs/rounds/pending), and a ",
            "descriptor never reaches main: land.sh writes it through this module and ",
            "refuses one that is no round before the item is submitted, and the queue's ",
            "file-round action files it and deletes it on the candidate before the push to ",
            "main, so the hook would find nothing to read. `file-round.sh --check` is the ",
            "author's run before submitting, and hosted Layer C0i runs the selftest.",
        ),
    ),
    (
        "verdict_leg_mutation.py",
        concat!(
            "565.63s, more than SEVEN TIMES what the hook's whole 62-member block costs ",
            "(68.4-74.8s over six runs), and it MUTATES the working tree -- it damages each ",
            "verdict leg in place to prove the leg reds. A gate that edits tracked files ",
            "cannot run inside a push, where what is being sent has already been resolved ",
            "and an interrupt would leave the damage behind. Hosted Layer C0 owns it.",
        ),
    ),
    (
        "capi_abi_pin.py",
        concat!(
            "R2775 -- it JOINED this population in that round, which is why it has a row ",
            "now: it used to read only the BUILT `libwz_capi_dissect.so`, and R2775 made it ",
            "read the tracked header too, for the `WZ_DISSECT_ABI_REVISION` define it holds ",
            "equal to the library. Its subject is still the pair, and one half of the pair ",
            "is the release cdylib, which it refuses to grade without. The hook builds no ",
            "cdylib, so wiring it here would either red every push or grade whatever stale ",
            "artifact `crates/target` happened to hold -- the reason its sibling ",
            "`capi_c_abi_pin.py` is deferred below, and the failure ",
            "`binary_freshness_lint.py` exists to count. Hosted Layer C1bo owns it, and ",
            "builds the cdylib immediately before calling it.",
        ),
    ),
    (
        "capi_replay_abi_pin.py",
        concat!(
            "Round 3078 -- it JOINED this population in that round, the way ",
            "`capi_abi_pin.py` did in R2775: it used to read only the BUILT ",
            "`libwz_capi_replay.so`, and Round 3078 made it read the tracked header too, for ",
            "the `WZ_REPLAY_ABI_REVISION` define it holds equal to the library. Its subject ",
            "is the pair, and one half of the pair is the release cdylib, which it refuses ",
            "to grade without. The hook builds no cdylib, so wiring it here would either red ",
            "every push or grade whatever stale artifact `crates/target` happened to hold. ",
            "What the hook DOES run is the half that needs no artifact: ",
            "`capi_replay_vocabulary.py`, gate 2v, demands the macro's presence and that it ",
            "is the only define without a constant of its own, so a push cannot drop the ",
            "define. The number it holds equal to the library is graded by hosted Layer ",
            "C1cj, which builds the cdylib immediately before calling this and also compiles ",
            "a C consumer that compares the two.",
        ),
    ),
    (
        "capability_cost_gate.py",
        concat!(
            "it JOINED this population when it began reading `deploy/wz-config.toml` to ",
            "derive zenoh-pico's same-build reference for each pico case. It BUILDS its ",
            "subject: eight release builds of two cdylibs and a CMake build of zenoh-pico ",
            "per pico case, 201s on the build host with the pico builds cached. The hook ",
            "builds no cdylib. Hosted Layer C1cs owns the builds, and Layer C0 runs its ",
            "--selftest, which holds the derivation to the declaration without building ",
            "anything.",
        ),
    ),
    (
        "size_ledger_gate.py",
        concat!(
            "it JOINED this population by importing the cost gate, whose builds it reads. ",
            "Its subject is BUILT: the release case of `scripts/lib/capability_cost_gate.py` ",
            "and its zenoh-pico reference, whose bytes it reads by area, by the source file ",
            "the build's own line tables say each came from, and holds to ",
            "`deploy/size_ledger.json`. The hook builds no cdylib, so wiring it here would ",
            "either red every push or grade whatever stale artifact the target directory ",
            "happened to hold. Cost is not the reason (unmeasured): the reason is the build. ",
            "Hosted Layer C1cs runs it as the leg after the cost gate, which built the same ",
            "case, and Layer C0 runs its --selftest, which holds the readers, the rules and ",
            "the ratchet on synthetic input and the committed ledger to its own rules ",
            "without building anything.",
        ),
    ),
    (
        "inline_copies_gate.py",
        concat!(
            "it JOINED this population by importing the cost gate and the size ledger, whose ",
            "builds it reads through the frames record the size ledger writes of each case. ",
            "Its subject is BUILT: the cases of `scripts/lib/capability_cost_gate.py` it ",
            "names, read from the build that keeps its debug sections, per inlined function, ",
            "and held to `deploy/inline_copies.json`. The hook builds no cdylib, so wiring ",
            "it here would either red every push or grade whatever stale artifact the target ",
            "directory happened to hold. Cost is not the reason (unmeasured): the reason is ",
            "the build. Hosted Layer C1cs runs it as a leg beside the size ledger, after the ",
            "cost gate built the same cases, and Layer C0 runs its --selftest, which holds ",
            "the family names, the copy reader, the threshold and the ratchet on synthetic ",
            "frames and the committed table to its own rules without building anything.",
        ),
    ),
    (
        "capacity_text_gate.py",
        concat!(
            "it JOINED this population by importing the cost gate, whose cases and build ",
            "plan it reads. Its subject is BUILT: each case of `deploy/capacity_text.json`, ",
            "built twice with every bound limit at the build's defaults and at an MCU ",
            "image's values, read by its text symbols. The hook builds no cdylib, so wiring ",
            "it here would either red every push or grade whatever stale artifact the target ",
            "directory happened to hold. Cost is not the reason (unmeasured): the reason is ",
            "the build. Hosted Layer C1cs runs it as a leg beside the cost gate, and Layer ",
            "C0 runs its --selftest, which holds the symbol keys, the difference and the ",
            "ratchet on synthetic input and the committed table to its own rules without ",
            "building anything.",
        ),
    ),
    (
        "capi_c_abi_pin.py",
        concat!(
            "its subject is the BUILT `libwz_capi_c.so`, one per cargo profile, and it ",
            "refuses to grade without them (0.04s to say so). The hook builds neither, so ",
            "wiring it here would either red every push or grade whatever stale artifact ",
            "`crates/target` happened to hold -- the exact failure ",
            "`binary_freshness_lint.py` exists to count.",
        ),
    ),
    (
        "abi_stamp_gate.py",
        concat!(
            "Round 4479 -- it JOINED this population in that round, when its capi-c pin ",
            "became an import of `capi_c_abi_pin.EXPECTED_REVISION` instead of a second ",
            "literal; the import, not its own subject, is what makes it round-fed. Its ",
            "subject is the ELF note of BUILT artifacts -- the pico and zenoh-c C libraries, ",
            "the ap-demo and declared-node executables, each in debug and release, plus a ",
            "stripped copy -- and it loads the capi-c library to call its doors. The hook ",
            "builds none of them, so wiring it here would either red every push or grade ",
            "whatever stale artifact `crates/target` held, the reason `capi_c_abi_pin.py` is ",
            "deferred above. Hosted Layer C1st owns it: it runs the --selftest, builds every ",
            "artifact alone in both profiles, then calls this with --call-doors.",
        ),
    ),
    (
        "prose_named_identifier_gate.py",
        concat!(
            "16.49s in --check mode. R2576 recorded that as twice the whole rest of this ",
            "population; R2578's widening retired that comparison rather than leaving it to ",
            "rot, and the figure it is now worth is that one member would add more than a ",
            "fifth to a 62-member block costing 68.4-74.8s. Hosted Layer C0 runs it; the ",
            "hook's budget is why this does not.",
        ),
    ),
    (
        "upstream_release_distance.py",
        concat!(
            "reads the releases snapshot the tree carries, not the network (1.7s, ",
            "2026-11-07, mostly `git describe` on each submodule). It refuses only a pin ",
            "moved without refreshing the snapshot, which seldom happens. Hosted Layer U ",
            "owns it; the network half (`--watch`) runs on a schedule and grades no push.",
        ),
    ),
    (
        "cdylib_soname_gate.py",
        concat!(
            "R2653 -- it BUILDS its subject. The gate asks cargo which targets are cdylibs, ",
            "builds them, and reads the SONAME out of the linked `.so` with `readelf -d`, so ",
            "it cannot grade a tree it has not compiled. MEASURED at 18.55s WARM, which is ",
            "already more than the 16.49s that keeps `prose_named_identifier_gate.py` out of ",
            "a 68.4-74.8s block -- and warm is the figure that flatters it, because a cold ",
            "or differently-featured target directory makes the build unbounded. Hosted ",
            "Layer C1cf owns it.",
        ),
    ),
    (
        "session_slot_bytes.py",
        concat!(
            "R3312 -- it BUILDS its subject. The gate cross-builds each image that names its ",
            "slot type with the `slot-bytes-probe` feature and reads the size of one symbol ",
            "out of the linked ELF with `nm -S`, so it cannot grade a tree it has not ",
            "compiled. MEASURED at 51.1s for the first `--check` after a source change (two ",
            "cross builds, the thumbv7m and thumbv7em-hf images, with the build host's ",
            "dependency cache warm) and 0.46s when nothing changed: the first figure is the ",
            "one a push pays, and it would add about seven tenths to a 62-member block ",
            "costing 68.4-74.8s. Hosted Layer Q.0s owns it, in the job that already holds ",
            "the cross toolchains.",
        ),
    ),
    (
        "bump_sweep.py",
        concat!(
            "18.47s in --check mode, and it is an AGGREGATE: it sweeps a pin bump's whole ",
            "re-measurement surface, most of whose members this hook already grades one by ",
            "one. Running it here would pay that population twice and report it in a shape ",
            "nobody reads at push time.",
        ),
    ),
    (
        "reduced_docs_gate.py",
        concat!(
            "R3802 -- it BUILDS its subject. Layer C1bzr documents every crate in each ",
            "reduced configuration: 531 `cargo doc` runs, MEASURED at 3552s on the build ",
            "host with one free core, against a 62-member block costing 68.4-74.8s. Hosted ",
            "CI owns it as six shards and a settle job; it reads the source only at the ",
            "place rustc points to, to tell a `compile_error!` guard from a defect.",
        ),
    ),
    (
        "python_selftest_determinism.py",
        concat!(
            "runs each of the 222 Python selftests twice, under two hash seeds and two ",
            "temporary directories: 549s measured on 2026-11-28 at load 34-40, eight times ",
            "the whole round-fed block, so it would make every push wait on the slowest ",
            "selftest twice. What a round can make false without running the selftests, the ",
            "population's arms and the table's rows, is its --selftest. Hosted Layer C0 runs ",
            "both legs (run-ci.sh, python_selftest_determinism).",
        ),
    ),
    (
        "z8_upstream_suite.py",
        concat!(
            "R3866 -- it provisions the pinned upstream tree with a network clone and then ",
            "compiles and runs each of upstream's integration test files, on its own, ",
            "against the patched graph: a build of the whole family, which the hook does not ",
            "do, and a clone, which a gate on a developer's machine cannot depend on. No ",
            "hosted layer runs it today (docs/zenoh-api-on-the-engine.md, Z8a): it is run by ",
            "hand with `measure` after a change to the session surface, and its table is ",
            "read there. The cost of the row is that the commit that moves a test file's ",
            "outcome cannot see it; its --selftest, the parsers on text, is the part a layer ",
            "could carry.",
        ),
    ),
];

static GATE_LIST_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"[A-Za-z_][A-Za-z0-9_]*_gates=\(\s*$", pyre::NONE));
static GATE_LIST_MEMBER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#""([A-Za-z0-9_.-]+\.py)(?:\s[^"]*)?"\s*$"#, pyre::NONE));
static HOOK_SOURCE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^\s*(?:if\s+!\s+)?source\s+\"?(scripts/lib/[A-Za-z0-9_.-]+\.sh)\"?"#,
        pyre::NONE,
    )
});
static HOOK_RUN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\bbash\s+\"?(scripts/lib/[A-Za-z0-9_.-]+\.sh)\b"#,
        pyre::NONE,
    )
});
static OWN_DIR_BINDING: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r#"^\s*(?:local\s+|readonly\s+)?([A-Za-z_][A-Za-z0-9_]*)="#,
            r#"\"\$\((?:cd\s+\"\$\(dirname\s+\"\$(?:0|\{BASH_SOURCE\[0\]\})\"\)\"\s*&&\s*pwd"#,
            r#"|dirname\s+\"\$(?:0|\{BASH_SOURCE\[0\]\})\")\)\""#,
        ),
        pyre::M,
    )
});

/// The string of a `Constant` str node.
fn const_str(tree: &Tree, id: usize) -> Option<&str> {
    match tree.kind(id) {
        K::Constant(C::Str(s)) => Some(s),
        _ => None,
    }
}

/// Modules a round's own changes feed: the seeds, plus whatever imports them.
pub fn round_fed(
    sources: &BTreeMap<String, String>,
    corpus_dirs: &BTreeSet<String>,
    corpus_files: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    let mut imports: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let stems: BTreeMap<&str, &str> = sources
        .keys()
        .filter_map(|name| name.strip_suffix(".py").map(|stem| (stem, name.as_str())))
        .collect();

    for (name, src) in sources {
        let Ok(tree) = parse(src) else {
            seeds.insert(name.clone());
            imports.insert(name, BTreeSet::new());
            continue;
        };
        let mut named: BTreeSet<String> = BTreeSet::new();
        let (mut names_corpus, mut globs) = (false, false);
        for id in tree.walk(tree.root) {
            match tree.kind(id) {
                K::Constant(C::Str(value)) => {
                    let trimmed = strip_chars(value, "/");
                    if value.contains(STORE_PATH) {
                        seeds.insert(name.clone());
                    }
                    if corpus_files.contains(trimmed) {
                        seeds.insert(name.clone());
                    }
                    if value == LS_FILES {
                        seeds.insert(name.clone());
                    }
                    if corpus_dirs.contains(trimmed.split('/').next().unwrap_or("")) {
                        names_corpus = true;
                    }
                }
                K::Import(aliases) => {
                    for alias in aliases {
                        if let K::Alias { name, .. } = tree.kind(*alias) {
                            named.insert(name.split('.').next().unwrap_or("").to_string());
                        }
                    }
                }
                K::ImportFrom {
                    module: Some(module),
                    level: 0,
                    ..
                } if !module.is_empty() => {
                    named.insert(module.split('.').next().unwrap_or("").to_string());
                }
                K::Call { func, .. } => {
                    if let K::Attribute { attr, .. } = tree.kind(*func) {
                        if attr == "glob" || attr == "rglob" {
                            globs = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if names_corpus && globs {
            seeds.insert(name.clone());
        }
        imports.insert(
            name,
            named
                .iter()
                .filter_map(|stem| stems.get(stem.as_str()).copied())
                .collect(),
        );
    }

    let mut population = seeds;
    let mut changed = true;
    while changed {
        changed = false;
        for (name, deps) in &imports {
            if !population.contains(*name) && deps.iter().any(|d| population.contains(*d)) {
                population.insert(name.to_string());
                changed = true;
            }
        }
    }
    population
}

/// Which `scripts/lib` modules the hook names: on an invocation line, or bare inside a
/// `*_gates=( .. )` list.
pub fn hook_invocations(hook_src: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let marker = format!("{LIB_REL}/");
    let mut in_list = false;
    for line in hook_src.split('\n') {
        let stripped = wz_corpus::py::lstrip(line);
        if stripped.starts_with('#') {
            continue;
        }
        if GATE_LIST_OPEN.match_(stripped).is_some() {
            in_list = true;
            continue;
        }
        if in_list {
            if stripped.starts_with(')') {
                in_list = false;
            } else {
                if let Some(member) = GATE_LIST_MEMBER.match_(stripped) {
                    out.insert(member.g(1).to_string());
                }
                continue;
            }
        }
        let mut start = 0;
        while let Some(found) = line[start..].find(&marker) {
            let at = start + found;
            let token: String = line[at + marker.len()..]
                .chars()
                .take_while(|&ch| is_alnum(ch) || "_.-".contains(ch))
                .collect();
            if token.ends_with(".py") {
                out.insert(token);
            }
            start = at + marker.len();
        }
    }
    out
}

/// The `scripts/lib` shell libraries the hook sources, in order.
pub fn hook_sourced(hook_src: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in hook_src.split('\n') {
        if wz_corpus::py::lstrip(line).starts_with('#') {
            continue;
        }
        if let Some(m) = HOOK_SOURCE.match_(line) {
            let rel = m.g(1).to_string();
            if !out.contains(&rel) {
                out.push(rel);
            }
        }
    }
    out
}

/// The `scripts/lib` shell libraries a text sources or runs with bash, in order.
pub fn hook_libraries(hook_src: &str) -> Vec<String> {
    let mut out = hook_sourced(hook_src);
    for line in hook_src.split('\n') {
        if wz_corpus::py::lstrip(line).starts_with('#') {
            continue;
        }
        for m in HOOK_RUN.finditer(line) {
            let rel = m.g(1).to_string();
            if !out.contains(&rel) {
                out.push(rel);
            }
        }
    }
    out
}

/// `lib_src` with each use of its own-directory variable spelled `scripts/lib/`.
pub fn own_dir_resolved(lib_src: &str) -> String {
    let mut names: Vec<String> = Vec::new();
    for name in OWN_DIR_BINDING.findall(lib_src) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let mut out = lib_src.to_string();
    for name in names {
        let name = escape(&name);
        let pattern = Re::new(&format!(r#"\"?\$(?:{name}|\{{{name}\}})/"#), pyre::NONE);
        out = pattern.sub_str(&out, &format!("{LIB_REL}/"));
    }
    out
}

/// The text of every library the hook reaches, and every library those reach.
pub fn library_closure(hook_src: &str, read: impl Fn(&str) -> Option<String>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut frontier = hook_libraries(hook_src);
    while !frontier.is_empty() {
        let rel = frontier.remove(0);
        if !seen.insert(rel.clone()) {
            continue;
        }
        let Some(src) = read(&rel) else {
            continue;
        };
        let src = own_dir_resolved(&src);
        frontier.extend(hook_libraries(&src));
        parts.push(src);
    }
    parts.join("\n")
}

/// The population modules a string under `id` names.
fn py_names(tree: &Tree, id: usize, population: &BTreeSet<String>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for sub in tree.walk(id) {
        if let Some(value) = const_str(tree, sub) {
            let stripped = strip(value);
            let name = stripped.rsplit('/').next().unwrap_or(stripped);
            if population.contains(name) {
                found.insert(name.to_string());
            }
        }
    }
    found
}

/// Which population modules this module runs: a string naming one that reaches the arguments
/// of a `subprocess` call, written there or bound to a name first.
pub fn module_invocations(src: &str, population: &BTreeSet<String>) -> BTreeSet<String> {
    let Ok(tree) = parse(src) else {
        return BTreeSet::new();
    };
    let mut bindings: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for id in tree.walk(tree.root) {
        match tree.kind(id) {
            K::Assign { targets, value } => {
                let found = py_names(&tree, *value, population);
                if !found.is_empty() {
                    for target in targets {
                        if let Some(name) = tree.name_id(*target) {
                            bindings
                                .entry(name.to_string())
                                .or_default()
                                .extend(found.iter().cloned());
                        }
                    }
                }
            }
            K::AnnAssign {
                target,
                value: Some(value),
                ..
            } => {
                let found = py_names(&tree, *value, population);
                if !found.is_empty() {
                    if let Some(name) = tree.name_id(*target) {
                        bindings.entry(name.to_string()).or_default().extend(found);
                    }
                }
            }
            _ => {}
        }
    }

    let mut out = BTreeSet::new();
    for id in tree.walk(tree.root) {
        let K::Call {
            func,
            args,
            keywords,
        } = tree.kind(id)
        else {
            continue;
        };
        let callee = match tree.kind(*func) {
            K::Attribute { attr, .. } => attr.as_str(),
            K::Name { id, .. } => id.as_str(),
            _ => "",
        };
        if !SUBPROCESS_CALLS.contains(&callee) {
            continue;
        }
        let values = keywords.iter().filter_map(|kw| match tree.kind(*kw) {
            K::Keyword { value, .. } => Some(*value),
            _ => None,
        });
        for arg in args.iter().copied().chain(values) {
            out.extend(py_names(&tree, arg, population));
            for sub in tree.walk(arg) {
                if let Some(bound) = tree.name_id(sub).and_then(|name| bindings.get(name)) {
                    out.extend(bound.iter().cloned());
                }
            }
        }
    }
    out
}

/// Every population gate a push runs, and those it reaches only through another.
pub fn reachable_from_hook(
    hook_src: &str,
    sources: &BTreeMap<String, String>,
    population: &BTreeSet<String>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let direct = hook_invocations(hook_src);
    let mut reachable = direct.clone();
    let mut frontier: Vec<String> = direct.iter().cloned().collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    while let Some(name) = frontier.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some(src) = sources.get(&name) else {
            continue;
        };
        for dep in module_invocations(src, population) {
            reachable.insert(dep.clone());
            if !seen.contains(&dep) {
                frontier.push(dep);
            }
        }
    }
    let indirect = reachable.difference(&direct).cloned().collect();
    (reachable, indirect)
}

/// The findings and the population's size.
pub fn findings_from(
    population: &BTreeSet<String>,
    invoked: &BTreeSet<String>,
    deferred: &[(&str, &str)],
) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    if population.is_empty() {
        out.push(
            "no module under scripts/lib reads the atomic store or enumerates the tracked \
             corpus. The derivation found nothing to grade, which reads exactly like a clean \
             surface and is not one -- a round in this workspace changes those subjects nearly \
             every time."
                .to_string(),
        );
        return (out, 0);
    }
    let deferred_names: BTreeSet<&str> = deferred.iter().map(|(name, _)| *name).collect();
    for name in population {
        if invoked.contains(name) || deferred_names.contains(name.as_str()) {
            continue;
        }
        out.push(format!(
            "`{name}` is fed by what a round changes -- the atomic store or the tracked corpus \
             -- and the pre-push hook does not run it, so the commit that moves its subject \
             cannot see what it moved. Run it in the hook, or add a DEFERRED row saying what \
             that costs."
        ));
    }
    for name in deferred_names {
        if !population.contains(name) {
            out.push(format!(
                "DEFERRED names `{name}`, which no longer reads either subject. A deferral for \
                 a gate that has left the population is a row nobody will ever re-read: drop it."
            ));
        } else if invoked.contains(name) {
            out.push(format!(
                "DEFERRED says the hook does not run `{name}` and the hook runs it. One of the \
                 two is stale, and a false deferral is worse than none: it claims a cost that is \
                 not being paid."
            ));
        }
    }
    (out, population.len())
}

/// What the run prints before its verdict.
fn report(
    out: &mut Report,
    population: &BTreeSet<String>,
    invoked: &BTreeSet<String>,
    deferred: &[(&str, &str)],
    indirect: &BTreeSet<String>,
) {
    let ran = population.iter().filter(|n| invoked.contains(*n)).count();
    let deferred_sorted: BTreeMap<&str, &str> = deferred.iter().copied().collect();
    out.out(format!(
        "round-fed-gate-reach: {} gate(s) are fed by what a round changes, {ran} run in \
         {HOOK_REL}, {} deferred",
        population.len(),
        deferred_sorted.len()
    ));
    let via: Vec<&str> = indirect
        .iter()
        .filter(|n| population.contains(*n))
        .map(String::as_str)
        .collect();
    if !via.is_empty() {
        out.out(format!(
            "  reached INDIRECTLY, by a gate the hook runs: {}",
            via.join(", ")
        ));
    }
    for (name, why) in deferred_sorted {
        out.out(format!("  deferred: {name} -- {why}"));
    }
}

/// `{filename: source}` of every Python gate directly under `scripts/lib`.
fn modules(corpus: &Corpus) -> BTreeMap<String, String> {
    let prefix = format!("{LIB_REL}/");
    corpus
        .files()
        .iter()
        .filter_map(|file| {
            let name = file.path().strip_prefix(&prefix)?;
            if name.contains('/') || !name.ends_with(".py") {
                return None;
            }
            let text = file.text().ok()?;
            Some((name.to_string(), text.to_string()))
        })
        .collect()
}

fn run(corpus: &Corpus) -> Report {
    let sources = modules(corpus);
    let corpus_files: BTreeSet<String> = corpus.entries().keys().cloned().collect();
    let corpus_dirs: BTreeSet<String> = corpus_files
        .iter()
        .filter_map(|p| p.split_once('/').map(|(top, _)| top.to_string()))
        .collect();
    if corpus_dirs.is_empty() {
        return Report::refused(
            "round-fed-gate-reach: FAIL -- `git ls-files` named no tracked directory, so seed \
             rule 2b graded nothing and the population below is narrower than the rule by an \
             amount nobody measured.",
        );
    }
    if corpus_files.is_empty() {
        return Report::refused(
            "round-fed-gate-reach: FAIL -- `git ls-files` named no tracked file, so seed rule 1 \
             graded nothing and the population below is narrower than the rule by an amount \
             nobody measured.",
        );
    }
    let population = round_fed(&sources, &corpus_dirs, &corpus_files);
    let mut hook_src = match corpus.text(HOOK_REL) {
        Ok(Some(text)) => text.to_string(),
        Ok(None) => {
            return Report::refused(format!(
                "round-fed-gate-reach: FAIL -- {HOOK_REL} is not there to read"
            ))
        }
        Err(e) => return Report::refused(format!("round-fed-gate-reach: FAIL -- {e}")),
    };
    let closure = library_closure(&hook_src, |rel| {
        corpus.text(rel).ok().flatten().map(str::to_string)
    });
    hook_src.push('\n');
    hook_src.push_str(&closure);
    let (invoked, indirect) = reachable_from_hook(&hook_src, &sources, &population);
    let (findings, size) = findings_from(&population, &invoked, DEFERRED);
    let mut out = Report::default();
    report(&mut out, &population, &invoked, DEFERRED, &indirect);
    if !findings.is_empty() {
        out.code = 1;
        out.err("round-fed-gate-reach: FAIL");
        for finding in findings {
            out.err(format!("  - {finding}"));
        }
        return out;
    }
    out.out(format!(
        "round-fed-gate-reach: OK -- {size} gate(s) accounted for"
    ));
    out
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn sources_of(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|(name, src)| (name.to_string(), src.to_string()))
        .collect()
}

fn sorted_repr(items: &BTreeSet<String>) -> String {
    py_str_list(&items.iter().collect::<Vec<_>>())
}

/// One arm of the selftest: its line and whether it held.
type Arm = (String, bool);

fn arm(kind: &str, name: &str, shown: String, ok: bool) -> Arm {
    (
        format!(
            "  [{}] {kind} -- {name}: {shown}",
            if ok { "ok" } else { "FAIL" }
        ),
        ok,
    )
}

const STORE_SEED: &str = "STORE = \"docs/.atomic/workspace.atomic.json\"\n";
const CORPUS_SEED: &str = "D = \"scripts/lib\"\nfor p in D.glob(\"*.py\"):\n    pass\n";

fn fixture_dirs() -> BTreeSet<String> {
    set(&["scripts", "crates", "docs"])
}

/// The closure arms: which modules a round feeds.
fn closure_arms() -> Vec<Arm> {
    let store_comment = format!("# {STORE_PATH}\nX = 1\n");
    let cases: Vec<(&str, Vec<(&str, &str)>, &[&str])> = vec![
        (
            "a module naming the store is a seed",
            vec![("a.py", STORE_SEED)],
            &["a.py"],
        ),
        (
            "a module naming the store in a COMMENT is not",
            vec![("a.py", store_comment.as_str())],
            &[],
        ),
        (
            "a module enumerating the gate corpus is a seed",
            vec![("a.py", CORPUS_SEED)],
            &["a.py"],
        ),
        (
            "naming the corpus WITHOUT globbing is not -- it opens one file",
            vec![("a.py", "D = \"scripts/lib\"\nopen(D)\n")],
            &[],
        ),
        (
            "globbing WITHOUT naming the corpus is not -- it globs elsewhere",
            vec![("a.py", "P.glob(\"*.py\")\n")],
            &[],
        ),
        (
            "`git ls-files` alone is a seed -- it IS the enumerator",
            vec![("a.py", "subprocess.run([\"git\", \"ls-files\"])\n")],
            &["a.py"],
        ),
        (
            "`ls-files` in a COMMENT is not, same as the store rule",
            vec![("a.py", "# git ls-files\nX = 1\n")],
            &[],
        ),
        (
            "a glob under ANOTHER tracked tree is a seed -- R2578's miss",
            vec![(
                "a.py",
                "D = \"crates\"\nfor p in D.rglob(\"*.rs\"):\n    pass\n",
            )],
            &["a.py"],
        ),
        (
            "a glob under a tracked SUBTREE is a seed -- its subject is narrower, not absent",
            vec![(
                "a.py",
                "D = \"crates/wz-capture/src\"\nfor p in D.glob(\"*.rs\"):\n    pass\n",
            )],
            &["a.py"],
        ),
        (
            "a glob under a name the tree does not track is NOT",
            vec![(
                "a.py",
                "D = \"target/debug\"\nfor p in D.glob(\"*.rs\"):\n    pass\n",
            )],
            &[],
        ),
        (
            "an importer of a seed is in the population",
            vec![("a.py", STORE_SEED), ("b.py", "import a\n")],
            &["a.py", "b.py"],
        ),
        (
            "the closure is transitive, not one hop",
            vec![
                ("a.py", STORE_SEED),
                ("b.py", "import a\n"),
                ("c.py", "from b import x\n"),
            ],
            &["a.py", "b.py", "c.py"],
        ),
        (
            "an unrelated module stays out",
            vec![("a.py", STORE_SEED), ("z.py", "import json\n")],
            &["a.py"],
        ),
        (
            "a module that does not parse is reported, never dropped",
            vec![("a.py", "def (\n")],
            &["a.py"],
        ),
        (
            "naming ONE tracked file is a seed -- R2652's miss",
            vec![("a.py", "HOOK = \".githooks/pre-push\"\nopen(HOOK)\n")],
            &["a.py"],
        ),
        (
            "and naming it in a COMMENT is not, as for every other rule",
            vec![("a.py", "# .githooks/pre-push\nX = 1\n")],
            &[],
        ),
        (
            "a path the tree does not track is NOT a seed, however file-shaped",
            vec![("a.py", "P = \"crates/target/debug/build.log\"\nopen(P)\n")],
            &[],
        ),
    ];
    let files = set(&[".githooks/pre-push", "scripts/run-ci.sh"]);
    cases
        .into_iter()
        .map(|(name, sources, want)| {
            let got = round_fed(&sources_of(&sources), &fixture_dirs(), &files);
            let ok = got == set(want);
            arm("closure", name, sorted_repr(&got), ok)
        })
        .collect()
}

/// The reach arms: a call is a call, a mention is not.
fn reach_arms() -> Vec<Arm> {
    let population = set(&["dep.py", "other.py"]);
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "a bare subprocess call naming a module is a CALL",
            "subprocess.run([sys.executable, \"scripts/lib/dep.py\"])\n",
            &["dep.py"],
        ),
        (
            "bound to a constant first, then called -- the real shape",
            "D = P / \"dep.py\"\nsubprocess.run([sys.executable, str(D), *a])\n",
            &["dep.py"],
        ),
        (
            "a MENTION is not a call -- the five false reaches this cost",
            "NAMES = [\"dep.py\", \"other.py\"]\nfor n in NAMES:\n    print(n)\n",
            &[],
        ),
        (
            "naming it in a DOCSTRING is not a call either",
            "\"\"\"This gate is what dep.py exists beside.\"\"\"\nX = 1\n",
            &[],
        ),
        (
            "a comment naming it is not, as for every other rule here",
            "# dep.py\nX = 1\n",
            &[],
        ),
        (
            "check_output counts -- the spelling, not just `run`",
            "subprocess.check_output([\"python3\", \"scripts/lib/other.py\"])\n",
            &["other.py"],
        ),
        (
            "a module outside the population is not reported, however called",
            "subprocess.run([sys.executable, \"scripts/lib/stranger.py\"])\n",
            &[],
        ),
        (
            "a file that does not parse contributes nothing, never a guess",
            "def (\n",
            &[],
        ),
    ];
    let mut arms: Vec<Arm> = cases
        .iter()
        .map(|(name, src, want)| {
            let got = module_invocations(src, &population);
            let ok = got == set(want);
            arm("reach", name, sorted_repr(&got), ok)
        })
        .collect();

    let hook_src = "python3 scripts/lib/a.py --check\n";
    let both = set(&["a.py", "dep.py"]);
    let wired = sources_of(&[
        (
            "a.py",
            "D = P / \"dep.py\"\nsubprocess.run([sys.executable, str(D)])\n",
        ),
        ("dep.py", "X = 1\n"),
    ]);
    let (reach, indirect) = reachable_from_hook(hook_src, &wired, &both);
    let ok = reach == both && indirect == set(&["dep.py"]);
    arms.push(arm(
        "reach",
        "closure marks the callee indirect",
        sorted_repr(&reach),
        ok,
    ));
    let cut = sources_of(&[
        ("a.py", "D = P / \"dep.py\"\nprint(D)\n"),
        ("dep.py", "X = 1\n"),
    ]);
    let (reach, _) = reachable_from_hook(hook_src, &cut, &both);
    let ok = reach == set(&["a.py"]);
    arms.push(arm(
        "reach",
        "ANTI-VACUITY, no call means unreached",
        sorted_repr(&reach),
        ok,
    ));
    arms
}

/// The two starved-input arms: an empty tracked-file or tracked-directory set drops a seed.
fn starved_arms() -> Vec<Arm> {
    let named_file = sources_of(&[("a.py", "HOOK = \".githooks/pre-push\"\nopen(HOOK)\n")]);
    let got = round_fed(&named_file, &fixture_dirs(), &BTreeSet::new());
    let ok = got.is_empty();
    let files = (
        format!(
            "  [{}] closure -- an EMPTY tracked-file set silently drops a named-file seed, which \
             is why `run` refuses it: {}",
            if ok { "ok" } else { "FAIL" },
            sorted_repr(&got)
        ),
        ok,
    );
    let got = round_fed(
        &sources_of(&[("a.py", CORPUS_SEED)]),
        &BTreeSet::new(),
        &BTreeSet::new(),
    );
    let ok = got.is_empty();
    let dirs = (
        format!(
            "  [{}] closure -- an EMPTY tracked-dir set silently drops a corpus seed, which is \
             why `run` refuses it: {}",
            if ok { "ok" } else { "FAIL" },
            sorted_repr(&got)
        ),
        ok,
    );
    vec![files, dirs]
}

/// The hook arms: what the hook's text names.
fn hook_arms() -> Vec<Arm> {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "an invocation is read",
            "if ! python3 scripts/lib/a_gate.py; then\n",
            &["a_gate.py"],
        ),
        (
            "arguments do not hide the name",
            "python3 scripts/lib/a_gate.py --check\n",
            &["a_gate.py"],
        ),
        (
            "a COMMENTED invocation does not count",
            "# python3 scripts/lib/a_gate.py\n",
            &[],
        ),
        (
            "two on one line are both read",
            "x=scripts/lib/a.py; y=scripts/lib/b.py\n",
            &["a.py", "b.py"],
        ),
        (
            "a BARE name inside a `*_gates=(` list is an invocation",
            "round_fed_gates=(\n    \"a.py\"\n    \"b.py --check\"\n)\n",
            &["a.py", "b.py"],
        ),
        (
            "the same bare name OUTSIDE such a list is not",
            "echo \"a.py\"\n",
            &[],
        ),
        (
            "the list ends at its closing paren",
            "x_gates=(\n    \"a.py\"\n)\necho \"b.py\"\n",
            &["a.py"],
        ),
        (
            "an array that is not a gate list opens nothing",
            "other=(\n    \"a.py\"\n)\n",
            &[],
        ),
    ];
    cases
        .iter()
        .map(|(name, src, want)| {
            let got = hook_invocations(src);
            let ok = got == set(want);
            arm("hook", name, sorted_repr(&got), ok)
        })
        .collect()
}

/// The source arms: which libraries the hook sources.
fn source_arms() -> Vec<Arm> {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "a sourced library is followed, in either spelling",
            "if ! source scripts/lib/a.sh; then\nsource \"scripts/lib/b.sh\"\n",
            &["scripts/lib/a.sh", "scripts/lib/b.sh"],
        ),
        (
            "a commented source is not",
            "# source scripts/lib/a.sh\n",
            &[],
        ),
        (
            "a source outside scripts/lib is not",
            "source ~/.bashrc\n",
            &[],
        ),
    ];
    cases
        .iter()
        .map(|(name, src, want)| {
            let got = hook_sourced(src);
            let ok = got == *want;
            arm("source", name, py_str_list(&got), ok)
        })
        .collect()
}

/// The library arms: what the libraries the hook runs or sources reach.
fn library_arms() -> Vec<Arm> {
    let libs: BTreeMap<&str, &str> = [
        (
            "scripts/lib/g.sh",
            "lib_dir=\"$(cd \"$(dirname \"$0\")\" && pwd)\" || exit 1\npython3 \"$lib_dir/r.py\" check\n",
        ),
        (
            "scripts/lib/n.sh",
            "here=\"$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)\"\nsource \"$here/s.sh\"\nm=\"$(bash \"$here/t.sh\" --list)\"\n",
        ),
        ("scripts/lib/s.sh", "python3 scripts/lib/u.py\n"),
        ("scripts/lib/t.sh", "python3 scripts/lib/v.py\n"),
        (
            "scripts/lib/w.sh",
            "root=\"$(cd \"$(dirname \"$0\")/../..\" && pwd)\"\npython3 \"$root/x.py\"\n",
        ),
    ]
    .into_iter()
    .collect();
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "a library the hook RUNS is followed, and its own-directory variable read",
            "if ! bash scripts/lib/g.sh \"$range\"; then\n",
            &["r.py"],
        ),
        (
            "a library a library sources or runs is followed too",
            "nd=(bash scripts/lib/n.sh)\n",
            &["u.py", "v.py"],
        ),
        ("a COMMENTED run is not", "# bash scripts/lib/g.sh\n", &[]),
        (
            "a variable that walks out of the directory is not the directory",
            "bash scripts/lib/w.sh\n",
            &[],
        ),
        (
            "a library the tree lacks reaches nothing",
            "bash scripts/lib/gone.sh\n",
            &[],
        ),
    ];
    cases
        .iter()
        .map(|(name, src, want)| {
            let closure = library_closure(src, |rel| libs.get(rel).map(|s| s.to_string()));
            let got = hook_invocations(&format!("{src}\n{closure}"));
            let ok = got == set(want);
            arm("library", name, sorted_repr(&got), ok)
        })
        .collect()
}

/// The rule arms, with the findings of an arm that fails.
fn rule_arms() -> Vec<(Arm, Vec<String>)> {
    let cases: &[(&str, &[&str], &[&str], &[(&str, &str)], usize)] = &[
        ("every member runs -> clean", &["a.py"], &["a.py"], &[], 0),
        (
            "a member the hook does not run -> the R2572 shape",
            &["a.py"],
            &[],
            &[],
            1,
        ),
        (
            "a member with a deferral -> silent",
            &["a.py"],
            &[],
            &[("a.py", "slow")],
            0,
        ),
        (
            "a deferral outside the population -> stale row",
            &["a.py"],
            &["a.py"],
            &[("b.py", "slow")],
            1,
        ),
        (
            "a deferral the hook actually runs -> false deferral",
            &["a.py"],
            &["a.py"],
            &[("a.py", "slow")],
            1,
        ),
        (
            "an EMPTY population FAILS rather than passing",
            &[],
            &[],
            &[],
            1,
        ),
    ];
    cases
        .iter()
        .map(|(name, population, invoked, deferred, want)| {
            let (got, _) = findings_from(&set(population), &set(invoked), deferred);
            let ok = got.len() == *want;
            (
                (
                    format!(
                        "  [{}] rule -- {name}: {}, want {want}",
                        if ok { "ok" } else { "FAIL" },
                        got.len()
                    ),
                    ok,
                ),
                got,
            )
        })
        .collect()
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failed = 0;
    let closure = closure_arms();
    let reach = reach_arms();
    let starved = starved_arms();
    let hook = hook_arms();
    let source = source_arms();
    let library = library_arms();
    let rule = rule_arms();
    let total = closure.len() + hook.len() + source.len() + library.len() + rule.len() + 1;
    let plain = closure
        .iter()
        .chain(&reach)
        .chain(&starved)
        .chain(&hook)
        .chain(&source)
        .chain(&library);
    for (line, ok) in plain {
        report.out(line);
        if !ok {
            failed += 1;
        }
    }
    for ((line, ok), got) in &rule {
        report.out(line);
        if !ok {
            failed += 1;
            for finding in got {
                report.out(format!("        {finding}"));
            }
        }
    }
    if failed > 0 {
        report.code = 1;
        report.out(format!(
            "round-fed-gate-reach selftest: {failed} of {total} arm(s) FAILED"
        ));
    } else {
        report.out(format!(
            "round-fed-gate-reach selftest: {total}/{total} arm(s) pass"
        ));
    }
    report
}

/// The gate.
pub struct RoundFedGateReach;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RoundFedGateReach;

const USAGE: &str = "usage: round_fed_gate_reach.py [-h] [--selftest]";

impl Gate for RoundFedGateReach {
    fn python(&self) -> &'static str {
        "scripts/lib/round_fed_gate_reach.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus),
            Err(e) => Report::refused(format!("round-fed-gate-reach: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's argparse: `--selftest`, else the check.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let mut selftest = false;
        let mut unknown: Vec<&str> = Vec::new();
        for arg in argv {
            let (flag, value) = match arg.split_once('=') {
                Some((flag, value)) if arg.starts_with("--") => (flag, Some(value)),
                _ => (arg.as_str(), None),
            };
            let long = flag.len() > 2 && flag.starts_with("--");
            if flag == "-h" || (long && "--help".starts_with(flag)) {
                if value.is_none() {
                    let mut report = Report::default();
                    report.out(USAGE);
                    report.out("");
                    report
                        .out("a gate fed by what a round changes must run where the round happens");
                    report.out("");
                    report.out("options:");
                    report.out("  -h, --help  show this help message and exit");
                    report.out("  --selftest  drive the rule");
                    return report;
                }
                return Report::usage_error(
                    USAGE,
                    prog,
                    &format!(
                        "argument -h/--help: ignored explicit argument '{}'",
                        value.unwrap_or_default()
                    ),
                );
            }
            if long && "--selftest".starts_with(flag) {
                if let Some(value) = value {
                    return Report::usage_error(
                        USAGE,
                        prog,
                        &format!("argument --selftest: ignored explicit argument '{value}'"),
                    );
                }
                selftest = true;
                continue;
            }
            unknown.push(arg);
        }
        if !unknown.is_empty() {
            return Report::usage_error(
                USAGE,
                prog,
                &format!("unrecognized arguments: {}", unknown.join(" ")),
            );
        }
        if selftest {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(arms: Vec<Arm>) {
        let failed: Vec<String> = arms
            .into_iter()
            .filter(|(_, ok)| !ok)
            .map(|(l, _)| l)
            .collect();
        assert_eq!(failed, Vec::<String>::new());
    }

    #[test]
    fn round_fed_gate_reach_closure_arms_hold() {
        holds(closure_arms());
    }

    #[test]
    fn round_fed_gate_reach_reach_arms_hold() {
        holds(reach_arms());
    }

    #[test]
    fn round_fed_gate_reach_starved_inputs_drop_their_seeds() {
        holds(starved_arms());
    }

    #[test]
    fn round_fed_gate_reach_hook_arms_hold() {
        holds(hook_arms());
    }

    #[test]
    fn round_fed_gate_reach_source_arms_hold() {
        holds(source_arms());
    }

    #[test]
    fn round_fed_gate_reach_library_arms_hold() {
        holds(library_arms());
    }

    #[test]
    fn round_fed_gate_reach_rule_arms_hold() {
        holds(rule_arms().into_iter().map(|(arm, _)| arm).collect());
    }

    #[test]
    fn round_fed_gate_reach_selftest_passes_and_counts_its_arms() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .ends_with("round-fed-gate-reach selftest: 40/40 arm(s) pass\n"));
    }

    #[test]
    fn round_fed_gate_reach_deferred_rows_are_named_once() {
        let names: BTreeSet<&str> = DEFERRED.iter().map(|(name, _)| *name).collect();
        assert_eq!(names.len(), DEFERRED.len());
        assert!(DEFERRED
            .iter()
            .all(|(name, why)| name.ends_with(".py") && !why.is_empty()));
    }

    #[test]
    fn round_fed_gate_reach_runs_over_a_tree() {
        let corpus = Corpus::in_memory([
            (".githooks/pre-push", "python3 scripts/lib/a.py\n"),
            (
                "scripts/lib/a.py",
                "STORE = \"docs/.atomic/workspace.atomic.json\"\n",
            ),
            ("scripts/lib/b.py", "import a\n"),
        ]);
        let report = run(&corpus);
        assert_eq!(report.code, 1);
        assert!(report.stdout.starts_with(
            "round-fed-gate-reach: 2 gate(s) are fed by what a round changes, 1 run in .githooks/pre-push"
        ));
        assert!(report
            .stderr
            .contains("  - `b.py` is fed by what a round changes"));
        assert!(report
            .stderr
            .contains("DEFERRED names `debt_plane_census.py`"));
    }
}
